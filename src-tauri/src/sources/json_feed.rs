use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use crate::config::{AppConfig, JsonFeedEntry};
use crate::consoles::{detect_console_from_extension, get_console, parse_rom_filename};
use crate::db::queries::{get_collection_cache, set_collection_cache};
use crate::db::Database;
use crate::metadata::libretro_thumbs::build_thumbnail_urls;
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::archive_org::ArchiveOrgSource;
use crate::sources::RomSource;

const FEED_CACHE_TTL_SECS: i64 = 60 * 60 * 12; // 12 horas
const BLOCKED_EXTENSIONS: &[&str] = &[
    ".exe", ".msi", ".bat", ".cmd", ".apk", ".sh", ".scr", ".dll", ".vbs", ".ps1", ".com", ".jar",
];
const ALLOWED_ROM_EXTENSIONS: &[&str] = &[
    ".sfc", ".smc", ".z64", ".n64", ".v64", ".gba", ".gb", ".gbc", ".nds", ".3ds", ".cci", ".cia",
    ".chd", ".iso", ".cdi", ".gdi", ".pbp", ".cue", ".bin", ".zip", ".7z",
];

type ParsedFeedCache = HashMap<String, Arc<(Vec<RemoteRom>, Vec<(String, String)>)>>;

fn global_parsed_feed_cache() -> &'static RwLock<ParsedFeedCache> {
    static CACHE: std::sync::OnceLock<RwLock<ParsedFeedCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Resultado resumido de validar una fuente JSON externa.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JsonFeedTestResult {
    pub url: String,
    pub format: String,
    pub valid_entries: usize,
    pub blocked_entries: usize,
    pub sample_titles: Vec<String>,
    pub message: String,
}

/// Fuente universal y segura para feeds JSON (compatible con Hydra Launcher, RomGoGetter y ROMVault JSON).
pub struct JsonFeedSource {
    client: Client,
    db: Database,
    feeds: Vec<JsonFeedEntry>,
}

impl JsonFeedSource {
    pub fn new(db: Database, config: &AppConfig) -> Self {
        let client = Client::builder()
            .user_agent("ROMVault/0.3 (Linux; CachyOS)")
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self::with_client(client, db, config)
    }

    pub fn with_client(client: Client, db: Database, config: &AppConfig) -> Self {
        Self {
            client,
            db,
            feeds: config.sources.json_feeds.clone(),
        }
    }

    /// Solo permite `https://` o `magnet:` y bloquea ejecutables peligrosos.
    pub fn is_safe_url(url: &str) -> bool {
        let low = url.trim().to_lowercase();
        let allowed_scheme = low.starts_with("https://") || low.starts_with("magnet:");
        if !allowed_scheme {
            return false;
        }
        let path_part = low.split('?').next().unwrap_or(&low);
        if BLOCKED_EXTENSIONS.iter().any(|ext| path_part.ends_with(ext)) {
            return false;
        }
        true
    }

    fn has_allowed_rom_ext(name_or_url: &str) -> bool {
        let low = name_or_url.split('?').next().unwrap_or(name_or_url).to_lowercase();
        if BLOCKED_EXTENSIONS.iter().any(|ext| low.ends_with(ext)) {
            return false;
        }
        ALLOWED_ROM_EXTENSIONS.iter().any(|ext| low.ends_with(ext))
    }

    fn parse_size_str(raw: &Value) -> i64 {
        if let Some(n) = raw.as_i64() {
            return n.max(0);
        }
        let Some(s) = raw.as_str() else {
            return 0;
        };
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.is_empty() {
            return 0;
        }
        let num = parts[0].replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let mult = match parts.get(1).map(|u| u.to_lowercase()).as_deref() {
            Some("kb") | Some("kib") => 1024.0,
            Some("mb") | Some("mib") => 1024.0 * 1024.0,
            Some("gb") | Some("gib") => 1024.0 * 1024.0 * 1024.0,
            _ => 1.0,
        };
        (num * mult) as i64
    }

    fn infer_console(hint: Option<&str>, title: &str, file_or_url: &str) -> Option<String> {
        let full_low = format!("{} {title} {file_or_url}", hint.unwrap_or("")).to_lowercase();
        // Descartar sistemas no soportados (PS3, PSP, Vita, Wii, GameCube, Xbox, Switch) y paquetes BIOS/inyectores
        if full_low.contains("playstation 3")
            || full_low.contains("playstation3")
            || full_low.contains("ps3")
            || full_low.contains("psp")
            || full_low.contains("psvita")
            || full_low.contains("gba-cia-3ds")
            || full_low.contains("(mgba).cia")
            || full_low.contains("bios-megadump")
            || full_low.contains("ps2_bios")
            || full_low.contains("ps2 bios")
        {
            return None;
        }
        if let Some(h) = hint {
            let low = h.trim().to_lowercase();
            if get_console(&low).is_some() {
                return Some(low);
            }
            if low.contains("3ds") {
                return Some("3ds".into());
            }
            if low.contains("nds") || low.contains("nintendo ds") {
                return Some("ds".into());
            }
            if low.contains("gba") || low.contains("game boy advance") {
                return Some("gba".into());
            }
            if low.contains("gbc") || low.contains("game boy color") {
                return Some("gbc".into());
            }
            if low.contains("game boy") || low == "gb" {
                return Some("gb".into());
            }
            if low.contains("snes") || low.contains("super nintendo") {
                return Some("snes".into());
            }
            if low.contains("n64") || low.contains("nintendo 64") {
                return Some("n64".into());
            }
            if low.contains("ps2") || low.contains("playstation 2") {
                return Some("ps2".into());
            }
            if low.contains("ps1") || low.contains("psx") || low.contains("playstation") {
                return Some("ps1".into());
            }
            if low.contains("dreamcast") {
                return Some("dreamcast".into());
            }
        }

        let hay = format!("{title} {file_or_url}").to_lowercase();
        for (cid, terms) in [
            ("3ds", &["3ds", "nintendo 3ds"][..]),
            ("ds", &["nds", "nintendo ds"][..]),
            ("gba", &["gba", "game boy advance"][..]),
            ("gbc", &["gbc", "game boy color"][..]),
            ("snes", &["snes", "super nintendo", "super famicom"][..]),
            ("n64", &["n64", "nintendo 64"][..]),
            ("ps2", &["ps2", "playstation 2"][..]),
            ("ps1", &["ps1", "psx", "playstation"][..]),
            ("dreamcast", &["dreamcast"][..]),
            ("gb", &["game boy"][..]),
        ] {
            if terms.iter().any(|t| hay.contains(t)) {
                return Some(cid.to_string());
            }
        }

        let ext = file_or_url
            .split('?')
            .next()
            .unwrap_or(file_or_url)
            .rsplit('.')
            .next()?;
        detect_console_from_extension(ext).map(|s| s.to_string())
    }

    fn make_remote(
        source_id: &str,
        console: String,
        title: String,
        url: String,
        size: i64,
        region_hint: Option<String>,
        crc32: Option<String>,
        boxart_override: Option<String>,
    ) -> RemoteRom {
        let parsed = parse_rom_filename(&title);
        let file_name = if url.starts_with("magnet:") {
            format!("{}.zip", parsed.clean_title)
        } else {
            let last = url
                .split('?')
                .next()
                .unwrap_or(&url)
                .rsplit('/')
                .next()
                .unwrap_or(&title);
            urlencoding::decode(last)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| last.to_string())
        };
        let stem = match file_name.rsplit_once('.') {
            Some((s, ext)) if ext.len() <= 5 => s,
            _ => &parsed.clean_title,
        };
        let (lb_box, lb_snap) = build_thumbnail_urls(&console, stem)
            .map(|(b, s)| (Some(b), Some(s)))
            .unwrap_or((None, None));

        RemoteRom {
            source: "json_feeds".to_string(),
            source_id: source_id.to_string(),
            console,
            title: title.clone(),
            clean_title: parsed.clean_title,
            file_name,
            file_size: size,
            region: region_hint.or(parsed.region),
            language: parsed.language,
            year: parsed.year,
            genre: None,
            download_url: if url.starts_with("https://") {
                Some(url.clone())
            } else {
                None
            },
            torrent_path: if url.starts_with("magnet:") {
                Some(url)
            } else {
                None
            },
            torrent_file_index: None,
            crc32: crc32.map(|c| c.to_lowercase()),
            md5: None,
            sha1: None,
            boxart_url: boxart_override.or(lb_box),
            screenshot_url: lb_snap,
        }
    }

    /// Parsea un payload JSON en cualquiera de los 5 formatos soportados:
    /// Hydra JSON, ROMVault JSON, WebRetro JSON, Fightcade 2 JSON (FC2) y RomGoGetter Groups JSON.
    /// Devuelve `(formato_detectado, roms_validas, entradas_bloqueadas, colecciones_archive_org)`.
    pub fn parse_json_payload(
        source_id: &str,
        default_console: Option<&str>,
        json: &Value,
    ) -> (&'static str, Vec<RemoteRom>, usize, Vec<(String, String)>) {
        Self::parse_json_payload_with_url(source_id, None, default_console, json)
    }

    pub fn parse_json_payload_with_url(
        source_id: &str,
        feed_url: Option<&str>,
        default_console: Option<&str>,
        json: &Value,
    ) -> (&'static str, Vec<RemoteRom>, usize, Vec<(String, String)>) {
        let mut roms = Vec::new();
        let mut blocked = 0usize;
        let mut ia_collections: Vec<(String, String)> = Vec::new();

        // 1. Formato Hydra Launcher: { "name": "...", "downloads": [{ "title", "uris", "fileSize" }] }
        if let Some(downloads) = json.get("downloads").and_then(|v| v.as_array()) {
            let feed_name = json
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(source_id);
            for item in downloads {
                let Some(title) = item.get("title").and_then(|v| v.as_str()) else {
                    continue;
                };
                let size = item
                    .get("fileSize")
                    .or_else(|| item.get("size"))
                    .map(Self::parse_size_str)
                    .unwrap_or(0);
                let Some(uris) = item.get("uris").and_then(|v| v.as_array()) else {
                    continue;
                };
                let Some(uri) = uris.iter().filter_map(|u| u.as_str()).find(|u| {
                    Self::is_safe_url(u)
                        && (u.starts_with("magnet:") || Self::has_allowed_rom_ext(u))
                }) else {
                    blocked += 1;
                    continue;
                };
                let Some(console) = Self::infer_console(default_console, title, uri) else {
                    continue;
                };
                roms.push(Self::make_remote(
                    feed_name,
                    console,
                    title.to_string(),
                    uri.to_string(),
                    size,
                    None,
                    None,
                    None,
                ));
            }
            return ("Hydra JSON", roms, blocked, ia_collections);
        }

        // 2. Formato WebRetro JSON (`gamesforsite/webretro/roms.json`): { "listing": [{ "title", "filename", "thumb", "system" }] }
        if let Some(listing) = json.get("listing").and_then(|v| v.as_array()) {
            let is_github_catalog = feed_url
                .map(|u| u.contains("raw.githubusercontent.com/gamesforsite/webretro/"))
                .unwrap_or(false);
            let base_url = feed_url.and_then(|u| u.rsplit_once('/').map(|(b, _)| b.to_string()));

            for item in listing {
                let Some(title) = item.get("title").and_then(|v| v.as_str()) else {
                    continue;
                };
                let system_hint = item
                    .get("system")
                    .or_else(|| item.get("console"))
                    .and_then(|v| v.as_str())
                    .or(default_console);
                let filename = item
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .unwrap_or(title);
                let Some(console) = Self::infer_console(system_hint, title, filename) else {
                    continue;
                };

                let thumb_url = item
                    .get("thumb")
                    .and_then(|v| v.as_str())
                    .and_then(|t| {
                        if t.starts_with("https://") {
                            Some(t.to_string())
                        } else {
                            base_url.as_ref().map(|b| format!("{b}/thumb/{}", urlencoding::encode(t)))
                        }
                    });

                if let Some(explicit_url) = item
                    .get("url")
                    .or_else(|| item.get("download_url"))
                    .and_then(|v| v.as_str())
                {
                    if !Self::is_safe_url(explicit_url)
                        || (!explicit_url.starts_with("magnet:") && !Self::has_allowed_rom_ext(explicit_url))
                    {
                        blocked += 1;
                        continue;
                    }
                    roms.push(Self::make_remote(
                        source_id,
                        console,
                        title.to_string(),
                        explicit_url.to_string(),
                        item.get("size").map(Self::parse_size_str).unwrap_or(0),
                        None,
                        None,
                        thumb_url,
                    ));
                    continue;
                }

                let mut remote = if is_github_catalog || base_url.is_none() {
                    let mirror_ref = format!("webretro://{console}/{}", urlencoding::encode(title));
                    let mut r = Self::make_remote(
                        source_id,
                        console.clone(),
                        title.to_string(),
                        mirror_ref.clone(),
                        0,
                        None,
                        None,
                        thumb_url,
                    );
                    r.download_url = Some(mirror_ref);
                    r.file_name = filename.to_string();
                    r
                } else {
                    let candidate = format!(
                        "{}/roms/{}",
                        base_url.as_deref().unwrap_or(""),
                        urlencoding::encode(filename)
                    );
                    if !Self::is_safe_url(&candidate) || !Self::has_allowed_rom_ext(&candidate) {
                        blocked += 1;
                        continue;
                    }
                    Self::make_remote(
                        source_id,
                        console,
                        title.to_string(),
                        candidate,
                        item.get("size").map(Self::parse_size_str).unwrap_or(0),
                        None,
                        None,
                        thumb_url,
                    )
                };
                if remote.clean_title.is_empty() {
                    remote.clean_title = title.to_string();
                }
                roms.push(remote);
            }
            return ("WebRetro JSON", roms, blocked, ia_collections);
        }

        // 3. Formato ROMVault JSON: { "roms": [...] } o array raíz [...]
        let rom_array = json
            .get("roms")
            .and_then(|v| v.as_array())
            .or_else(|| json.as_array());
        if let Some(arr) = rom_array {
            for item in arr {
                let Some(title) = item.get("title").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(url) = item
                    .get("url")
                    .or_else(|| item.get("download_url"))
                    .and_then(|v| v.as_str())
                else {
                    continue;
                };
                if !Self::is_safe_url(url)
                    || (!url.starts_with("magnet:") && !Self::has_allowed_rom_ext(url))
                {
                    blocked += 1;
                    continue;
                }
                let console_hint = item
                    .get("console")
                    .or_else(|| item.get("platform"))
                    .and_then(|v| v.as_str())
                    .or(default_console);
                let Some(console) = Self::infer_console(console_hint, title, url) else {
                    continue;
                };
                let size = item.get("size").map(Self::parse_size_str).unwrap_or(0);
                let region = item
                    .get("region")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let crc32 = item
                    .get("crc32")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let boxart = item
                    .get("boxart_url")
                    .and_then(|v| v.as_str())
                    .filter(|s| s.starts_with("https://"))
                    .map(|s| s.to_string());

                roms.push(Self::make_remote(
                    source_id,
                    console,
                    title.to_string(),
                    url.to_string(),
                    size,
                    region,
                    crc32,
                    boxart,
                ));
            }
            return ("ROMVault JSON", roms, blocked, ia_collections);
        }

        // 4. Formato Fightcade 2 JSON (`fabricioanciaes/fc2json` & FC2 JSON Pack lofi1048):
        //    { "snes_7thsaga": { "download": "https://fightcade.download/snes9x/7thsaga.zip" }, ... }
        if let Some(obj) = json.as_object() {
            let looks_like_fc2 = obj
                .values()
                .take(12)
                .any(|v| v.get("download").and_then(|d| d.as_str()).is_some());
            if looks_like_fc2 {
                for (key, val) in obj {
                    let key_low = key.to_lowercase();
                    // Filtrar BIOS, saves y romsets arcade/NAOMI crípticos de FightCade (`*_chd`, `flycast_dc_*`, `nulldc_*`)
                    if key_low.contains("_bios")
                        || key_low.starts_with("save_")
                        || key_low.ends_with("_chd")
                        || key_low == "chd"
                        || key_low.starts_with("flycast_dc_")
                        || key_low.starts_with("dc_")
                    {
                        continue;
                    }
                    let Some(dl_url) = val.get("download").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if dl_url.to_lowercase().ends_with(".lst") {
                        continue;
                    }
                    if !Self::is_safe_url(dl_url) || !Self::has_allowed_rom_ext(dl_url) {
                        blocked += 1;
                        continue;
                    }
                    let prefix_console = if key_low.starts_with("snes_") {
                        Some("snes")
                    } else if key_low.starts_with("n64_") {
                        Some("n64")
                    } else if key_low.starts_with("flycast_") || key_low.starts_with("nulldc_") {
                        Some("dreamcast")
                    } else if key_low.starts_with("gba_") {
                        Some("gba")
                    } else if key_low.starts_with("gbc_") {
                        Some("gbc")
                    } else if key_low.starts_with("gb_") {
                        Some("gb")
                    } else if key_low.starts_with("nds_") {
                        Some("ds")
                    } else if key_low.starts_with("psx_") || key_low.starts_with("ps1_") {
                        Some("ps1")
                    } else {
                        default_console
                    };
                    let Some(console) = Self::infer_console(prefix_console, key, dl_url) else {
                        continue;
                    };

                    let stripped = key
                        .split_once('_')
                        .map(|(_, rest)| rest)
                        .unwrap_or(key)
                        .replace('_', " ");
                    let readable_title = stripped
                        .split_whitespace()
                        .map(|w| {
                            let mut chars = w.chars();
                            match chars.next() {
                                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                                None => String::new(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");

                    roms.push(Self::make_remote(
                        source_id,
                        console,
                        readable_title,
                        dl_url.to_string(),
                        0,
                        None,
                        None,
                        None,
                    ));
                }
                if !roms.is_empty() || blocked > 0 {
                    return ("Fightcade 2 JSON (FC2)", roms, blocked, ia_collections);
                }
            }
        }

        // 5. Formato RomGoGetter Groups JSON: { "NDS Decrypted Archive": "https://archive.org/download/{id}\n..." }
        if let Some(obj) = json.as_object() {
            const DEPRECATED_IA: &[&str] = &[
                "DreamcastSelfBoot",
                "nds_apfix",
                "3ds-cia-undatted-encrypted",
                "MySnesRoms",
            ];
            let mut seen_ia = HashSet::new();
            for (group_name, val) in obj {
                let Some(text) = val.as_str() else {
                    continue;
                };
                let Some(console) = Self::infer_console(Some(group_name), group_name, text) else {
                    continue;
                };
                for line in text.lines() {
                    let u = line.trim();
                    if let Some(rest) = u.strip_prefix("https://archive.org/download/") {
                        let ident = rest.split('/').next().unwrap_or("").trim();
                        if !ident.is_empty()
                            && !DEPRECATED_IA.iter().any(|bad| ident.eq_ignore_ascii_case(bad))
                            && seen_ia.insert((console.clone(), ident.to_string()))
                        {
                            ia_collections.push((console.clone(), ident.to_string()));
                        }
                    }
                }
            }
            if !ia_collections.is_empty() {
                return ("RomGoGetter Groups JSON", roms, blocked, ia_collections);
            }
        }

        ("Desconocido", roms, blocked, ia_collections)
    }

    async fn fetch_and_parse_feed(
        &self,
        feed: &JsonFeedEntry,
    ) -> Result<Arc<(Vec<RemoteRom>, Vec<(String, String)>)>> {
        if let Ok(guard) = global_parsed_feed_cache().read() {
            if let Some(hit) = guard.get(&feed.url) {
                return Ok(hit.clone());
            }
        }
        let json = self.fetch_feed_json(&feed.url).await?;
        let (_, roms, _, ia_cols) = Self::parse_json_payload_with_url(
            &feed.name,
            Some(&feed.url),
            feed.default_console.as_deref(),
            &json,
        );
        let arc = Arc::new((roms, ia_cols));
        if let Ok(mut guard) = global_parsed_feed_cache().write() {
            guard.insert(feed.url.clone(), arc.clone());
        }
        Ok(arc)
    }

    /// Filtra únicamente los feeds JSON ya cacheados en memoria RAM (<1 ms, sin red).
    pub fn search_memory_cache(&self, query: &SearchQuery) -> Vec<RemoteRom> {
        let limit = query.limit.unwrap_or(60).clamp(1, 200);
        let q_low = query.text.trim().to_lowercase();
        let tokens: Vec<&str> = q_low.split_whitespace().collect();
        let console_filter = query
            .console
            .as_deref()
            .filter(|c| !c.is_empty() && *c != "all");

        let snapshots: Vec<Arc<(Vec<RemoteRom>, Vec<(String, String)>)>> =
            match global_parsed_feed_cache().read() {
                Ok(guard) => self
                    .feeds
                    .iter()
                    .filter(|f| f.enabled)
                    .filter_map(|f| guard.get(&f.url).cloned())
                    .collect(),
                Err(_) => return Vec::new(),
            };

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for parsed in snapshots {
            for r in &parsed.0 {
                if let Some(fc) = console_filter {
                    if r.console != fc {
                        continue;
                    }
                }
                if !tokens.is_empty() {
                    let hay = format!("{} {} {}", r.clean_title, r.title, r.file_name).to_lowercase();
                    if !tokens.iter().all(|t| hay.contains(t)) {
                        continue;
                    }
                }
                let dedup = format!("{}|{}", r.console, r.clean_title.to_lowercase());
                if seen.insert(dedup) {
                    out.push(r.clone());
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// Precarga en paralelo todos los feeds JSON habilitados en RAM + caché SQLite
    /// y devuelve una muestra inicial por feed para sembrar SQLite.
    pub async fn warmup_all_feeds(&self, per_feed_seed: usize) -> Vec<RemoteRom> {
        let enabled: Vec<JsonFeedEntry> = self
            .feeds
            .iter()
            .filter(|f| f.enabled)
            .cloned()
            .collect();
        let futs = enabled.iter().map(|f| self.fetch_and_parse_feed(f));
        let results = futures_util::future::join_all(futs).await;

        let mut seeded = Vec::new();
        let mut seen = HashSet::new();
        for res in results {
            let Ok(parsed) = res else {
                continue;
            };
            let mut added = 0usize;
            for r in &parsed.0 {
                if added >= per_feed_seed {
                    break;
                }
                let dedup = format!("{}|{}", r.console, r.clean_title.to_lowercase());
                if seen.insert(dedup) {
                    seeded.push(r.clone());
                    added += 1;
                }
            }
        }
        seeded
    }

    async fn fetch_feed_json(&self, url: &str) -> Result<Value> {
        if !url.starts_with("https://") {
            return Err(anyhow!("Por seguridad solo se permiten feeds JSON por HTTPS: {url}"));
        }
        let cache_key = format!("json_feed:{url}");
        if let Ok(Some(cached)) =
            self.db
                .with_conn(|c| get_collection_cache(c, &cache_key, FEED_CACHE_TTL_SECS))
        {
            if let Ok(v) = serde_json::from_str::<Value>(&cached) {
                return Ok(v);
            }
        }
        let resp = self.client.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("HTTP {} al descargar feed JSON {url}", resp.status()));
        }
        let text = resp.text().await?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| anyhow!("El archivo en {url} no es JSON válido: {e}"))?;
        let _ = self
            .db
            .with_conn(|c| set_collection_cache(c, &cache_key, &text));
        Ok(json)
    }

    /// Descarga, valida seguridad/formato y cuenta entradas válidas de una URL JSON.
    pub async fn test_feed(&self, url: &str) -> Result<JsonFeedTestResult> {
        if !url.starts_with("https://") {
            return Err(anyhow!("Solo se admiten URLs HTTPS por seguridad."));
        }
        let resp = self.client.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("El servidor respondió HTTP {}", resp.status()));
        }
        let json: Value = resp.json().await?;
        let (format, roms, blocked, ia_cols) =
            Self::parse_json_payload_with_url("test", Some(url), None, &json);
        let valid_entries = roms.len() + ia_cols.len();
        let sample_titles = if !roms.is_empty() {
            roms.iter().take(5).map(|r| r.clean_title.clone()).collect()
        } else {
            ia_cols
                .iter()
                .take(5)
                .map(|(c, id)| format!("[{}] archive.org/{id}", c.to_uppercase()))
                .collect()
        };
        let message = if !roms.is_empty() {
            format!("Formato {format}: {} ROMs seguras ({} bloqueadas)", roms.len(), blocked)
        } else if !ia_cols.is_empty() {
            format!("Formato {format}: {} colecciones Archive.org detectadas", ia_cols.len())
        } else {
            "JSON válido pero no contiene ROMs compatibles con las 9 consolas".to_string()
        };

        Ok(JsonFeedTestResult {
            url: url.to_string(),
            format: format.to_string(),
            valid_entries,
            blocked_entries: blocked,
            sample_titles,
            message,
        })
    }
}

#[async_trait]
impl RomSource for JsonFeedSource {
    fn id(&self) -> &'static str {
        "json_feeds"
    }

    fn name(&self) -> &'static str {
        "Fuentes JSON (Hydra / RomGoGetter / ROMVault)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(40).clamp(1, 200);
        let q_low = query.text.trim().to_lowercase();
        let mut results = Vec::new();
        let mut seen = HashSet::new();

        for feed in self.feeds.iter().filter(|f| f.enabled) {
            let Ok(parsed) = self.fetch_and_parse_feed(feed).await else {
                continue;
            };
            let (roms, ia_cols) = &*parsed;

            for r in roms {
                if let Some(ref fc) = query.console {
                    if !fc.is_empty() && fc != "all" && &r.console != fc {
                        continue;
                    }
                }
                if !q_low.is_empty()
                    && !r.clean_title.to_lowercase().contains(&q_low)
                    && !r.title.to_lowercase().contains(&q_low)
                    && !r.file_name.to_lowercase().contains(&q_low)
                {
                    continue;
                }
                let key = format!("{}|{}", r.console, r.clean_title.to_lowercase());
                if seen.insert(key) {
                    results.push(r.clone());
                    if results.len() >= limit {
                        return Ok(results);
                    }
                }
            }

            // Resolver ítems Archive.org referenciados por feeds estilo RomGoGetter
            if !ia_cols.is_empty() && results.len() < limit {
                let mut grouped: std::collections::BTreeMap<String, Vec<String>> =
                    std::collections::BTreeMap::new();
                for (cid, ident) in ia_cols {
                    if let Some(ref fc) = query.console {
                        if !fc.is_empty() && fc != "all" && cid != fc {
                            continue;
                        }
                    }
                    grouped.entry(cid.clone()).or_default().push(ident.clone());
                }
                if !grouped.is_empty() {
                    let mut tmp_cfg = AppConfig::default();
                    tmp_cfg.sources.archive_org_collections = grouped;
                    let ia = ArchiveOrgSource::new(self.db.clone(), &tmp_cfg);
                    let mut sub_q = query.clone();
                    sub_q.limit = Some(limit - results.len());
                    if let Ok(ia_roms) = ia.search(&sub_q).await {
                        for mut r in ia_roms {
                            r.source = "json_feeds".to_string();
                            let key = format!("{}|{}", r.console, r.clean_title.to_lowercase());
                            if seen.insert(key) {
                                results.push(r);
                                if results.len() >= limit {
                                    return Ok(results);
                                }
                            }
                        }
                    }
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
        let enabled: Vec<&JsonFeedEntry> = self.feeds.iter().filter(|f| f.enabled).collect();
        if enabled.is_empty() {
            return SourceHealth {
                id: self.id().to_string(),
                name: self.name().to_string(),
                available: false,
                latency_ms: Some(0),
                message: "No hay feeds JSON activos en Ajustes".to_string(),
            };
        }
        let start = Instant::now();
        let mut ok_count = 0usize;
        for f in &enabled {
            if self.fetch_feed_json(&f.url).await.is_ok() {
                ok_count += 1;
            }
        }
        let latency = start.elapsed().as_millis() as u64;
        SourceHealth {
            id: self.id().to_string(),
            name: self.name().to_string(),
            available: ok_count > 0,
            latency_ms: Some(latency),
            message: format!("{ok_count}/{} feeds JSON verificados y activos", enabled.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bloquea_urls_inseguras_y_ejecutables() {
        assert!(!JsonFeedSource::is_safe_url("http://insecure.example/game.zip"));
        assert!(!JsonFeedSource::is_safe_url("javascript:alert(1)"));
        assert!(!JsonFeedSource::is_safe_url("https://bad.example/setup.exe"));
        assert!(!JsonFeedSource::is_safe_url("https://bad.example/game.apk"));
        assert!(JsonFeedSource::is_safe_url("https://archive.org/download/col/game.zip"));
        assert!(JsonFeedSource::is_safe_url("magnet:?xt=urn:btih:123456"));
    }

    #[test]
    fn parsea_formato_hydra_y_bloquea_exe() {
        let sample = serde_json::json!({
            "name": "Retro Pack",
            "downloads": [
                {
                    "title": "Chrono Trigger (USA) SNES",
                    "fileSize": "4 MB",
                    "uris": ["https://example.org/roms/Chrono%20Trigger%20(USA).zip"]
                },
                {
                    "title": "Malware Game SNES",
                    "fileSize": "2 MB",
                    "uris": ["https://example.org/setup.exe"]
                }
            ]
        });
        let (fmt, roms, blocked, _) = JsonFeedSource::parse_json_payload("test", None, &sample);
        assert_eq!(fmt, "Hydra JSON");
        assert_eq!(roms.len(), 1);
        assert_eq!(blocked, 1);
        assert_eq!(roms[0].console, "snes");
        assert_eq!(roms[0].clean_title, "Chrono Trigger SNES");
    }

    #[test]
    fn parsea_formato_romvault_json() {
        let sample = serde_json::json!({
            "roms": [
                {
                    "title": "Metroid Fusion (USA).gba",
                    "console": "gba",
                    "url": "https://example.org/Metroid_Fusion.zip",
                    "region": "USA",
                    "size": 8388608,
                    "crc32": "6c75479c"
                }
            ]
        });
        let (fmt, roms, blocked, _) = JsonFeedSource::parse_json_payload("rv", None, &sample);
        assert_eq!(fmt, "ROMVault JSON");
        assert_eq!(blocked, 0);
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].console, "gba");
        assert_eq!(roms[0].crc32.as_deref(), Some("6c75479c"));
    }

    #[test]
    fn parsea_formato_fightcade_fc2_json() {
        let sample = serde_json::json!({
            "snes_7thsaga": {
                "download": "https://fightcade.download/snes9x/7thsaga.zip"
            },
            "flycast_18wheelr": {
                "download": "https://fightcade.download/flycast/18wheelr.zip",
                "require": ["flycast_naomi_bios"]
            },
            "flycast_naomi_bios": {
                "download": "https://fightcade.download/flycast/naomi.zip"
            },
            "flycast_ratio_lst": {
                "download": "https://fightcade.download/flycast/ratio.lst"
            }
        });
        let (fmt, roms, blocked, _) = JsonFeedSource::parse_json_payload("fc2", None, &sample);
        assert_eq!(fmt, "Fightcade 2 JSON (FC2)");
        assert_eq!(blocked, 0);
        assert_eq!(roms.len(), 2);
        assert!(roms.iter().any(|r| r.console == "snes" && r.file_name == "7thsaga.zip"));
        assert!(roms.iter().any(|r| r.console == "dreamcast" && r.file_name == "18wheelr.zip"));
    }

    #[test]
    fn parsea_formato_webretro_json() {
        let sample = serde_json::json!({
            "listing": [
                { "title": "Super Mario World", "filename": "world.smc", "thumb": "smw.jpg", "system": "snes" },
                { "title": "Super Mario Bros.", "filename": "mario.nes", "thumb": "mario.jpg", "system": "nes" }
            ]
        });
        let (fmt, roms, blocked, _) = JsonFeedSource::parse_json_payload_with_url(
            "webretro",
            Some("https://raw.githubusercontent.com/gamesforsite/webretro/main/roms.json"),
            None,
            &sample,
        );
        assert_eq!(fmt, "WebRetro JSON");
        assert_eq!(blocked, 0);
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].console, "snes");
        assert!(roms[0]
            .download_url
            .as_deref()
            .unwrap_or("")
            .starts_with("webretro://snes/"));
    }

    #[test]
    fn descarta_ps3_bios_e_inyectores_gba_cia() {
        assert!(JsonFeedSource::infer_console(
            Some("PlayStation 3"),
            "ABC Wipeout 2",
            "https://archive.org/download/sony_playstation3_a_part1/ABC.iso"
        )
        .is_none());
        assert!(JsonFeedSource::infer_console(
            Some("3DS"),
            "Bomberman (mGBA).cia",
            "https://archive.org/download/GBA-CIA-3DS/Bomberman.cia"
        )
        .is_none());
        assert!(JsonFeedSource::infer_console(
            Some("PS2"),
            "PS2 BIOS",
            "https://archive.org/download/ps2-bios-megadump/PS2_BIOS.zip"
        )
        .is_none());
    }
}
