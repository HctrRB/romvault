use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use scraper::{Html, Selector};
use serde_json::Value;

use crate::config::AppConfig;
use crate::consoles::{detect_console_from_extension, get_console, parse_rom_filename};
use crate::metadata::libretro_thumbs::{best_cached_thumbnail_urls, build_thumbnail_urls};
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::RomSource;

const MINERVA_CACHE_TTL: Duration = Duration::from_secs(300);

fn minerva_api_cache() -> &'static RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>> {
    static CACHE: OnceLock<RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Entrada extraída de un archivo `.torrent` (compatible con Minerva Archive / Myrient packs).
#[derive(Debug, Clone)]
pub struct TorrentFileEntry {
    pub index: i32,
    pub path: String,
    pub name: String,
    pub size: i64,
}

/// Parser bencode minimalista en Rust puro para inspeccionar torrents sin descargarlos enteros.
#[derive(Debug, Clone)]
enum BValue {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<BValue>),
    Dict(Vec<(Vec<u8>, BValue)>),
}

fn decode_bencode(data: &[u8], pos: &mut usize) -> Option<BValue> {
    let b = *data.get(*pos)?;
    match b {
        b'i' => {
            *pos += 1;
            let start = *pos;
            while *pos < data.len() && data[*pos] != b'e' {
                *pos += 1;
            }
            let s = std::str::from_utf8(&data[start..*pos]).ok()?;
            *pos += 1; // 'e'
            Some(BValue::Int(s.parse().ok()?))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                items.push(decode_bencode(data, pos)?);
            }
            *pos += 1; // 'e'
            Some(BValue::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut pairs = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                let key = match decode_bencode(data, pos)? {
                    BValue::Bytes(k) => k,
                    _ => return None,
                };
                let val = decode_bencode(data, pos)?;
                pairs.push((key, val));
            }
            *pos += 1; // 'e'
            Some(BValue::Dict(pairs))
        }
        b'0'..=b'9' => {
            let start = *pos;
            while *pos < data.len() && data[*pos] != b':' {
                *pos += 1;
            }
            let len_str = std::str::from_utf8(&data[start..*pos]).ok()?;
            let len: usize = len_str.parse().ok()?;
            *pos += 1; // ':'
            let end = (*pos).checked_add(len)?;
            let slice = data.get(*pos..end)?.to_vec();
            *pos = end;
            Some(BValue::Bytes(slice))
        }
        _ => None,
    }
}

fn dict_get<'a>(pairs: &'a [(Vec<u8>, BValue)], key: &[u8]) -> Option<&'a BValue> {
    pairs.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v)
}

/// Parsea un archivo `.torrent` y devuelve la lista de archivos internos con índice 1-based para `aria2c --select-file`.
pub fn parse_torrent_files(torrent_bytes: &[u8]) -> Result<Vec<TorrentFileEntry>> {
    let mut pos = 0;
    let root = decode_bencode(torrent_bytes, &mut pos)
        .ok_or_else(|| anyhow!("El archivo .torrent no contiene bencode válido"))?;

    let root_dict = match root {
        BValue::Dict(d) => d,
        _ => return Err(anyhow!("La raíz del .torrent no es un diccionario")),
    };

    let info_dict = match dict_get(&root_dict, b"info") {
        Some(BValue::Dict(d)) => d,
        _ => return Err(anyhow!("Falta el diccionario 'info' en el .torrent")),
    };

    let mut entries = Vec::new();
    if let Some(BValue::List(files)) = dict_get(info_dict, b"files") {
        for (i, f) in files.iter().enumerate() {
            if let BValue::Dict(fd) = f {
                let size = match dict_get(fd, b"length") {
                    Some(BValue::Int(n)) => *n,
                    _ => 0,
                };
                let parts: Vec<String> = match dict_get(fd, b"path") {
                    Some(BValue::List(pl)) => pl
                        .iter()
                        .filter_map(|p| match p {
                            BValue::Bytes(b) => Some(String::from_utf8_lossy(b).to_string()),
                            _ => None,
                        })
                        .collect(),
                    _ => continue,
                };
                if parts.is_empty() {
                    continue;
                }
                let name = parts.last().cloned().unwrap_or_default();
                let rel_path = parts.join("/");
                entries.push(TorrentFileEntry {
                    index: (i + 1) as i32,
                    path: rel_path,
                    name,
                    size,
                });
            }
        }
    } else if let Some(BValue::Bytes(name_bytes)) = dict_get(info_dict, b"name") {
        let name = String::from_utf8_lossy(name_bytes).to_string();
        let size = match dict_get(info_dict, b"length") {
            Some(BValue::Int(n)) => *n,
            _ => 0,
        };
        entries.push(TorrentFileEntry {
            index: 1,
            path: name.clone(),
            name,
            size,
        });
    }

    Ok(entries)
}

/// Fuente Minerva Archive / Myrient (vía torrents individuales y `aria2c --select-file`).
pub struct MinervaSource {
    client: Client,
    base_url: String,
    torrents_dir: PathBuf,
}

impl MinervaSource {
    pub fn new(config: &AppConfig) -> Self {
        let client = Client::builder()
            .user_agent("ROMVault/0.3 (Linux; CachyOS)")
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self::with_client(client, config)
    }

    pub fn with_client(client: Client, config: &AppConfig) -> Self {
        let torrents_dir = AppConfig::expand_path(&config.paths.dats_dir)
            .parent()
            .map(|p| p.join("torrents"))
            .unwrap_or_else(|| PathBuf::from("/tmp/romvault/torrents"));
        Self {
            client,
            base_url: config.sources.minerva_base_url.trim_end_matches('/').to_string(),
            torrents_dir,
        }
    }

    fn guess_console(torrent_name: &str, file_path: &str) -> Option<String> {
        let combined = format!("{torrent_name} {file_path}").to_lowercase();
        let rules: &[(&str, &[&str])] = &[
            ("3ds", &["3ds", "nintendo 3ds"]),
            ("ds", &["nintendo ds", "nds"]),
            ("gba", &["game boy advance", "gba"]),
            ("gbc", &["game boy color", "gbc"]),
            ("gb", &["game boy", "- gb"]),
            ("snes", &["super nintendo", "snes", "super famicom"]),
            ("n64", &["nintendo 64", "n64"]),
            ("ps2", &["playstation 2", "ps2"]),
            ("ps1", &["playstation", "psx", "ps1"]),
            ("dreamcast", &["dreamcast"]),
        ];
        for (cid, patterns) in rules {
            if patterns.iter().any(|p| combined.contains(p)) {
                return Some((*cid).to_string());
            }
        }
        let ext = Path::new(file_path).extension().and_then(|e| e.to_str())?;
        detect_console_from_extension(ext).map(|s| s.to_string())
    }

    fn search_local_torrents(&self, query: &SearchQuery) -> Vec<RemoteRom> {
        let mut results = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.torrents_dir) else {
            return results;
        };
        let limit = query.limit.unwrap_or(40);
        let q_low = query.text.to_lowercase();

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("torrent") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(files) = parse_torrent_files(&bytes) else {
                continue;
            };
            let tname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("pack.torrent")
                .to_string();

            for f in files {
                let Some(console) = Self::guess_console(&tname, &f.path) else {
                    continue;
                };
                if let Some(ref filter_c) = query.console {
                    if !filter_c.is_empty() && filter_c != "all" && filter_c != &console {
                        continue;
                    }
                }
                if !q_low.is_empty() && !f.name.to_lowercase().contains(&q_low) {
                    continue;
                }
                let parsed = parse_rom_filename(&f.name);
                if let Some(ref reg) = query.region {
                    if !reg.is_empty() && reg != "all" {
                        let matches_reg = parsed
                            .region
                            .as_deref()
                            .map(|r| r.to_lowercase().contains(&reg.to_lowercase()))
                            .unwrap_or(false);
                        if !matches_reg {
                            continue;
                        }
                    }
                }
                let stem = f
                    .name
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or(&f.name);
                let (boxart_url, screenshot_url) = build_thumbnail_urls(&console, stem)
                    .map(|(b, s)| (Some(b), Some(s)))
                    .unwrap_or((None, None));

                results.push(RemoteRom {
                    source: "minerva".to_string(),
                    source_id: tname.clone(),
                    console,
                    title: f.name.clone(),
                    clean_title: parsed.clean_title,
                    file_name: f.name,
                    file_size: f.size,
                    region: parsed.region,
                    language: parsed.language,
                    year: parsed.year,
                    genre: None,
                    download_url: None,
                    torrent_path: Some(path.to_string_lossy().to_string()),
                    torrent_file_index: Some(f.index),
                    crc32: None,
                    md5: None,
                    sha1: None,
                    boxart_url,
                    screenshot_url,
                });
                if results.len() >= limit {
                    return results;
                }
            }
        }
        results
    }

    fn minerva_console_name(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("Super Nintendo Entertainment System"),
            "n64" => Some("Nintendo 64"),
            "gba" => Some("Nintendo Game Boy Advance"),
            "gb" => Some("Nintendo Game Boy"),
            "gbc" => Some("Nintendo Game Boy Color"),
            "ds" => Some("Nintendo DS"),
            "3ds" => Some("Nintendo 3DS"),
            "ps1" => Some("Sony PlayStation"),
            "ps2" => Some("Sony PlayStation 2"),
            "dreamcast" => Some("Sega Dreamcast"),
            _ => None,
        }
    }

    /// Parsea la respuesta JSON de `https://minerva-archive.org/v1/api/rom/search`.
    pub fn parse_api_json(
        console_filter: Option<&str>,
        json: &Value,
        limit: usize,
    ) -> Vec<RemoteRom> {
        let Some(items) = json.as_array() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for item in items {
            let Some(full_path) = item.get("full_path").and_then(|v| v.as_str()) else {
                continue;
            };
            let low_path = full_path.to_lowercase();
            // Filtrar BIOS, DATs, textos y ejecutables
            if low_path.contains("bios")
                || low_path.contains("gameshark")
                || low_path.contains("disc keys")
                || low_path.contains("subchannels")
                || low_path.ends_with(".dat")
                || low_path.ends_with(".txt")
                || low_path.ends_with(".exe")
                || low_path.ends_with(".xml")
                || low_path.ends_with(".pdf")
            {
                continue;
            }
            let file_name = full_path
                .rsplit('/')
                .next()
                .unwrap_or(full_path)
                .trim()
                .to_string();
            if file_name.len() < 4 {
                continue;
            }
            let Some(console) = Self::guess_console(full_path, &file_name) else {
                continue;
            };
            if let Some(fc) = console_filter {
                if !fc.is_empty() && fc != "all" && fc != console {
                    continue;
                }
            }
            let magnet = item
                .get("magnet")
                .and_then(|v| v.as_str())
                .filter(|m| m.starts_with("magnet:"))
                .map(|m| m.to_string());
            let Some(magnet_url) = magnet else {
                continue;
            };
            let so_id = item.get("so_id").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as i32;
            let parsed = parse_rom_filename(&file_name);
            let disc_tag = parsed.disc_number.unwrap_or(0);
            let dedup = format!("{}|{}|d{disc_tag}", console, parsed.clean_title.to_lowercase());
            if !seen.insert(dedup) {
                continue;
            }
            let (boxart_url, screenshot_url) =
                best_cached_thumbnail_urls(&console, &file_name, &parsed.clean_title)
                    .map(|(b, s)| (Some(b), Some(s)))
                    .unwrap_or((None, None));
            let source_id = item
                .get("id")
                .and_then(|v| v.as_i64())
                .map(|n| n.to_string())
                .unwrap_or_else(|| "minerva-api".to_string());

            out.push(RemoteRom {
                source: "minerva".to_string(),
                source_id,
                console,
                title: file_name.clone(),
                clean_title: parsed.clean_title,
                file_name,
                file_size: 0,
                region: parsed.region,
                language: parsed.language,
                year: parsed.year,
                genre: None,
                download_url: None,
                torrent_path: Some(magnet_url),
                torrent_file_index: Some(so_id + 1),
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url,
                screenshot_url,
            });
            if out.len() >= limit {
                break;
            }
        }
        out
    }

    async fn search_minerva_api(&self, query: &SearchQuery, limit: usize) -> Vec<RemoteRom> {
        let q_text = query.text.trim();
        if q_text.len() < 3 {
            return Vec::new();
        }
        let c_filter = query
            .console
            .as_deref()
            .filter(|c| !c.is_empty() && *c != "all");
        let cache_key = format!("{}|{}|{limit}", c_filter.unwrap_or("all"), q_text.to_lowercase());
        if let Ok(guard) = minerva_api_cache().read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < MINERVA_CACHE_TTL {
                    return cached.clone();
                }
            }
        }

        let mut url = format!(
            "{}/v1/api/rom/search?query={}",
            self.base_url,
            urlencoding::encode(&q_text.to_lowercase())
        );
        if let Some(m_console) = c_filter.and_then(Self::minerva_console_name) {
            url.push_str("&console=");
            url.push_str(&urlencoding::encode(m_console));
        }

        let Ok(resp) = self
            .client
            .get(&url)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(json) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let parsed = Self::parse_api_json(c_filter, &json, limit);
        if !parsed.is_empty() {
            if let Ok(mut guard) = minerva_api_cache().write() {
                if guard.len() > 96 {
                    guard.retain(|_, (ts, _)| ts.elapsed() < MINERVA_CACHE_TTL);
                }
                guard.insert(cache_key, (Instant::now(), parsed.clone()));
            }
        }
        parsed
    }

    /// Intenta indexar enlaces `.torrent` o archivos publicados en `minerva-archive.org/browse/`.
    async fn scrape_minerva_index(&self, console: &str, text: &str, limit: usize) -> Vec<RemoteRom> {
        let Some(meta) = get_console(console) else {
            return Vec::new();
        };
        let sub = match meta.dat_type {
            crate::consoles::DatType::NoIntro => "No-Intro",
            crate::consoles::DatType::Redump => "Redump",
        };
        let browse_url = format!("{}/browse/{}/{}/", self.base_url, sub, urlencoding::encode(meta.dat_file_name));
        let Ok(resp) = self.client.get(&browse_url).send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(html) = resp.text().await else {
            return Vec::new();
        };

        let doc = Html::parse_document(&html);
        let Ok(sel) = Selector::parse("a[href]") else {
            return Vec::new();
        };
        let q_low = text.to_lowercase();
        let mut results = Vec::new();

        for el in doc.select(&sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let label = el.text().collect::<String>().trim().to_string();
            let low_href = href.to_lowercase();
            let is_rom = meta.extensions.iter().any(|e| low_href.ends_with(e))
                || low_href.ends_with(".zip")
                || low_href.ends_with(".7z");
            if !is_rom {
                continue;
            }
            if !q_low.is_empty() && !label.to_lowercase().contains(&q_low) {
                continue;
            }
            let full_url = if href.starts_with("http") {
                href.to_string()
            } else {
                format!("{}{}", self.base_url, href)
            };
            let parsed = parse_rom_filename(&label);
            let stem = label.rsplit_once('.').map(|(s, _)| s).unwrap_or(&label);
            let (boxart_url, screenshot_url) = build_thumbnail_urls(console, stem)
                .map(|(b, s)| (Some(b), Some(s)))
                .unwrap_or((None, None));

            results.push(RemoteRom {
                source: "minerva".to_string(),
                source_id: "minerva-web".to_string(),
                console: console.to_string(),
                title: label.clone(),
                clean_title: parsed.clean_title,
                file_name: label,
                file_size: 0,
                region: parsed.region,
                language: parsed.language,
                year: parsed.year,
                genre: None,
                download_url: Some(full_url),
                torrent_path: None,
                torrent_file_index: None,
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url,
                screenshot_url,
            });
            if results.len() >= limit {
                break;
            }
        }
        results
    }
}

#[async_trait]
impl RomSource for MinervaSource {
    fn id(&self) -> &'static str {
        "minerva"
    }

    fn name(&self) -> &'static str {
        "Minerva Archive / Myrient (aria2c)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let mut results = self.search_local_torrents(query);
        let limit = query.limit.unwrap_or(40).clamp(1, 100);
        if results.len() < limit && query.text.trim().len() >= 3 {
            let api_hits = self.search_minerva_api(query, limit - results.len()).await;
            results.extend(api_hits);
        }
        if results.len() < limit {
            if let Some(ref console) = query.console {
                if console != "all" {
                    let web = self.scrape_minerva_index(console, &query.text, limit - results.len()).await;
                    results.extend(web);
                }
            }
        }
        Ok(results)
    }

    async fn browse_console(&self, console: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        let q = SearchQuery {
            console: Some(console.to_string()),
            limit: Some(limit),
            ..Default::default()
        };
        self.search(&q).await
    }

    async fn health_check(&self) -> SourceHealth {
        let has_aria2 = crate::downloads::aria2::find_aria2c("aria2c").is_some();
        let local_torrents = std::fs::read_dir(&self.torrents_dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("torrent"))
                    .count()
            })
            .unwrap_or(0);

        let start = Instant::now();
        let filters_url = format!("{}/v1/api/rom/filters", self.base_url);
        let api_ok = self
            .client
            .get(&filters_url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        let latency = start.elapsed().as_millis() as u64;

        let msg = format!(
            "API REST: {} · {} torrents locales · aria2c: {}",
            if api_ok { "OK" } else { "sin respuesta" },
            local_torrents,
            if has_aria2 { "OK" } else { "falta instalar" },
        );

        SourceHealth {
            id: self.id().to_string(),
            name: self.name().to_string(),
            available: api_ok || (local_torrents > 0 && has_aria2),
            latency_ms: Some(latency),
            message: msg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_torrent_multifile_bencode() {
        // Diccionario bencode mínimo válido con 2 archivos
        let raw = b"d4:info\
d5:files\
ld6:lengthi1024e4:pathl20:Super Mario (US).zipee\
d6:lengthi2048e4:pathl15:Metroid (E).zipee\
e4:name4:SNESee";
        let files = parse_torrent_files(raw).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].index, 1);
        assert_eq!(files[0].name, "Super Mario (US).zip");
        assert_eq!(files[0].size, 1024);
        assert_eq!(files[1].index, 2);
        assert_eq!(files[1].size, 2048);
    }

    #[test]
    fn parsea_api_json_minerva() {
        let sample = serde_json::json!([
            {
                "id": 10,
                "full_path": "./No-Intro/Nintendo - Super Nintendo Entertainment System/Chrono Trigger (USA).zip",
                "magnet": "magnet:?xt=urn:btih:0123456789abcdef&dn=Minerva_Myrient",
                "so_id": 4
            },
            {
                "id": 11,
                "full_path": "./Redump/Sony PlayStation - BIOS Images/SCPH5501.zip",
                "magnet": "magnet:?xt=urn:btih:0123456789abcdef&dn=BIOS",
                "so_id": 1
            }
        ]);
        let out = MinervaSource::parse_api_json(Some("snes"), &sample, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].console, "snes");
        assert_eq!(out[0].clean_title, "Chrono Trigger");
        assert_eq!(out[0].torrent_file_index, Some(5));
        assert!(out[0].torrent_path.as_deref().unwrap().starts_with("magnet:"));
    }
}
