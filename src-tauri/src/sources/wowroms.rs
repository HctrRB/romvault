use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures_util::future::join_all;
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::consoles::parse_rom_filename;
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::RomSource;

const WOWROMS_CACHE_TTL: Duration = Duration::from_secs(300);

fn wowroms_cache() -> &'static RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>> {
    static CACHE: OnceLock<RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Fuente **WowROMs** (`wowroms.com`): catálogo verificado HTTP 200 con portadas reales
/// (`wowroms-photos.com`) y gran cobertura de ediciones en **español**.
/// Al descargar, ROMVault resuelve automáticamente el espejo directo (Vimm's Lair / Archive.org).
pub struct WowRomsSource {
    client: Client,
}

impl WowRomsSource {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub fn console_slug(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("super+nintendo"),
            "n64" => Some("nintendo+64"),
            "gba" => Some("gameboy+advance"),
            "gbc" => Some("gameboy+color"),
            "gb" => Some("gameboy"),
            "ds" => Some("nintendo+ds"),
            "3ds" => Some("nintendo+3ds"),
            "ps1" => Some("playstation"),
            "ps2" => Some("playstation+2"),
            "dreamcast" => Some("sega+dreamcast"),
            _ => None,
        }
    }

    pub fn expected_href_console_slug(console: &str) -> &'static [&'static str] {
        match console {
            "snes" => &["super-nintendo"],
            "n64" => &["nintendo-64"],
            "gba" => &["gameboy-advance"],
            "gbc" => &["gameboy-color"],
            "gb" => &["gameboy"],
            "ds" => &["nintendo-ds"],
            "3ds" => &["nintendo-3ds"],
            "ps1" => &["playstation", "sony-playstation"],
            "ps2" => &["playstation-2", "sony-playstation-2"],
            "dreamcast" => &["sega-dreamcast", "dreamcast"],
            _ => &[],
        }
    }

    /// Filtra enlaces de barras laterales que pertenecen a otra consola (p.ej. MAME en 3DS/Dreamcast).
    pub fn href_matches_console(console: &str, href_slug: &str) -> bool {
        let allowed = Self::expected_href_console_slug(console);
        if allowed.is_empty() {
            return true;
        }
        let norm = href_slug.to_lowercase();
        allowed.iter().any(|s| *s == norm)
    }

    /// Descarta títulos basura provenientes de etiquetas HTML laterales (`File Size : 740,7 kb`, `Ele`, etc.).
    pub fn is_junk_title(title: &str) -> bool {
        let trimmed = title.trim();
        let low = trimmed.to_lowercase();
        if low.starts_with("file size")
            || low.starts_with("genre :")
            || low.starts_with("genre:")
            || low.contains("download")
            || low.contains(" kb")
            || low.contains(" mb")
            || low.contains(" gb")
            || low == "super nintendo"
            || low == "playstation"
            || low == "playstation 2"
            || low == "nintendo ds"
            || low == "nintendo 3ds"
            || low == "sega dreamcast"
        {
            return true;
        }
        let alnum_count = trimmed.chars().filter(|c| c.is_alphanumeric()).count();
        alnum_count < 3
    }

    pub fn parse_listing_html(console: &str, html: &str, limit: usize) -> Vec<RemoteRom> {
        static SEL_CARD: OnceLock<Option<Selector>> = OnceLock::new();
        static SEL_A: OnceLock<Option<Selector>> = OnceLock::new();
        static SEL_IMG: OnceLock<Option<Selector>> = OnceLock::new();
        static RE_ROM_HREF: OnceLock<Regex> = OnceLock::new();

        let doc = Html::parse_document(html);
        let Some(card_sel) = SEL_CARD.get_or_init(|| {
            Selector::parse("ul.row-container, div.product-container, li.items, div.product-item").ok()
        }) else {
            return Vec::new();
        };
        let Some(a_sel) = SEL_A.get_or_init(|| Selector::parse("a[href]").ok()) else {
            return Vec::new();
        };
        let Some(img_sel) = SEL_IMG.get_or_init(|| Selector::parse("img").ok()) else {
            return Vec::new();
        };
        let re_rom_href = RE_ROM_HREF.get_or_init(|| {
            Regex::new(r"^/en/(?:roms|isos)/([^/]+)/([^/]+)/(\d+)\.html$")
                .expect("regex wowroms href válida")
        });

        let mut results = Vec::new();
        let mut seen = HashSet::new();

        for card in doc.select(card_sel) {
            let mut matched_href = None;
            let mut rom_slug = None;
            let mut rom_id = None;
            let mut title_text = String::new();

            for a in card.select(a_sel) {
                let Some(href) = a.value().attr("href") else {
                    continue;
                };
                if href.contains("/download-") {
                    continue;
                }
                if let Some(cap) = re_rom_href.captures(href) {
                    if !Self::href_matches_console(console, &cap[1]) {
                        continue;
                    }
                    matched_href = Some(href.to_string());
                    rom_slug = Some(cap[2].to_string());
                    rom_id = Some(cap[3].to_string());
                    let txt = a.text().collect::<String>().trim().to_string();
                    if txt.len() > title_text.len() {
                        title_text = txt;
                    }
                }
            }

            let (Some(href), Some(id)) = (matched_href, rom_id) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }

            let mut boxart_url = None;
            let mut alt_title = String::new();
            if let Some(img) = card.select(img_sel).next() {
                if let Some(src) = img.value().attr("src").or_else(|| img.value().attr("data-src")) {
                    if src.starts_with("http") {
                        boxart_url = Some(src.replace("/152-152/", "/300-300/"));
                    }
                }
                if let Some(alt) = img.value().attr("alt") {
                    alt_title = alt
                        .replace("roms game emulator download", "")
                        .replace("rom download", "")
                        .trim()
                        .to_string();
                }
            }

            // WowROMs trunca el texto visible del enlace a ~30 caracteres (`Aidyn Chronicles - The First M`, `90 Minutes : European Prime Go`).
            // Si está cortado, reconstruir desde `img[alt]` o desde el slug completo del href.
            let looks_truncated = title_text.is_empty()
                || title_text.ends_with(':')
                || title_text.ends_with('-')
                || title_text.ends_with("...")
                || (title_text.chars().count() >= 27
                    && title_text.chars().count() <= 33
                    && rom_slug
                        .as_deref()
                        .is_some_and(|s| s.len() > title_text.len() + 2));

            if looks_truncated {
                if alt_title.len() > title_text.len() + 1 && !Self::is_junk_title(&alt_title) {
                    title_text = alt_title;
                } else if let Some(ref slug) = rom_slug {
                    let from_slug = slug
                        .split('-')
                        .filter(|w| !w.is_empty())
                        .map(|w| {
                            let mut chs = w.chars();
                            match chs.next() {
                                Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                                None => String::new(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    if from_slug.len() > title_text.len() {
                        title_text = from_slug;
                    }
                }
            }

            if title_text.len() < 2 || Self::is_junk_title(&title_text) {
                continue;
            }

            let parsed = parse_rom_filename(&title_text);
            let region = parsed.region.or_else(|| {
                let low = title_text.to_lowercase();
                if low.contains("[spain]") || low.contains("(spain)") {
                    Some("Spain".into())
                } else if low.contains("[europe]") || low.contains("(europe)") {
                    Some("Europe".into())
                } else if low.contains("[japan]") || low.contains("(japan)") {
                    Some("Japan".into())
                } else {
                    Some("USA".into())
                }
            });

            let full_page = format!("https://wowroms.com{href}");
            let file_name = format!(
                "{} ({}).zip",
                parsed.clean_title,
                region.as_deref().unwrap_or("USA")
            );

            results.push(RemoteRom {
                source: "wowroms".to_string(),
                source_id: id,
                console: console.to_string(),
                title: title_text,
                clean_title: parsed.clean_title,
                file_name,
                file_size: 0,
                region,
                language: if href.contains("spain") || href.contains("spanish") {
                    Some("Es".to_string())
                } else {
                    parsed.language.or_else(|| Some("En".to_string()))
                },
                year: parsed.year,
                genre: None,
                download_url: Some(format!("wowroms://{full_page}")),
                torrent_path: None,
                torrent_file_index: None,
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url,
                screenshot_url: None,
            });

            if results.len() >= limit {
                break;
            }
        }

        // Fallback directo por enlaces si la estructura de tarjetas varía en una subpágina
        if results.is_empty() {
            for a in doc.select(a_sel) {
                let Some(href) = a.value().attr("href") else {
                    continue;
                };
                if href.contains("/download-") {
                    continue;
                }
                let Some(cap) = re_rom_href.captures(href) else {
                    continue;
                };
                if !Self::href_matches_console(console, &cap[1]) {
                    continue;
                }
                let id = cap[3].to_string();
                let txt = a.text().collect::<String>().trim().to_string();
                if txt.len() < 3 || Self::is_junk_title(&txt) || !seen.insert(id.clone()) {
                    continue;
                }
                let parsed = parse_rom_filename(&txt);
                let region = parsed.region.or_else(|| Some("USA".into()));
                let file_name = format!("{} ({}).zip", parsed.clean_title, region.as_deref().unwrap_or("USA"));
                let (boxart_url, screenshot_url) = crate::metadata::libretro_thumbs::best_cached_thumbnail_urls(
                    console,
                    &file_name,
                    &parsed.clean_title,
                )
                .map(|(b, s)| (Some(b), Some(s)))
                .unwrap_or((None, None));
                results.push(RemoteRom {
                    source: "wowroms".to_string(),
                    source_id: id,
                    console: console.to_string(),
                    title: txt,
                    clean_title: parsed.clean_title,
                    file_name,
                    file_size: 0,
                    region,
                    language: Some("En".to_string()),
                    year: parsed.year,
                    genre: None,
                    download_url: Some(format!("wowroms://https://wowroms.com{href}")),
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
        }

        results
    }
    async fn search_single_console(&self, console: &str, text: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        let Some(slug) = Self::console_slug(console) else {
            return Ok(Vec::new());
        };
        let cache_key = format!("{console}|{}|{limit}", text.trim().to_lowercase());
        if let Ok(guard) = wowroms_cache().read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < WOWROMS_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }

        let q_trim = text.trim();
        let url = if q_trim.is_empty() {
            format!("https://wowroms.com/en/roms/list/{slug}")
        } else {
            // Endpoint real del formulario de búsqueda de WowROMs
            format!(
                "https://wowroms.com/en/roms/list?search={}",
                urlencoding::encode(q_trim)
            )
        };

        let resp = self
            .client
            .get(&url)
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
            )
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("WowROMs devolvió HTTP {}", resp.status()));
        }
        let html = resp.text().await?;
        let mut parsed = Self::parse_listing_html(console, &html, limit * 2);
        let q_tokens: Vec<String> = q_trim
            .split(|c: char| !c.is_alphanumeric())
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() >= 2)
            .collect();
        if !q_tokens.is_empty() {
            parsed.retain(|r| {
                let hay = format!("{} {}", r.clean_title, r.title).to_lowercase();
                q_tokens.iter().all(|tok| hay.contains(tok))
            });
        }
        parsed.truncate(limit);
        if let Ok(mut guard) = wowroms_cache().write() {
            if guard.len() > 96 {
                guard.retain(|_, (ts, _)| ts.elapsed() < WOWROMS_CACHE_TTL);
            }
            guard.insert(cache_key, (Instant::now(), parsed.clone()));
        }
        Ok(parsed)
    }
}

#[async_trait]
impl RomSource for WowRomsSource {
    fn id(&self) -> &'static str {
        "wowroms"
    }

    fn name(&self) -> &'static str {
        "WowROMs (Catálogo + espejo directo)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(24).clamp(1, 60);
        let q_text = query.text.trim();
        match query.console.as_deref() {
            Some(c) if c != "all" && !c.is_empty() => {
                self.search_single_console(c, q_text, limit).await
            }
            _ if !q_text.is_empty() => {
                let consoles = ["snes", "n64", "gba", "ps1", "ds", "ps2", "dreamcast"];
                let per_c = (limit / consoles.len()).max(5);
                let futs = consoles
                    .iter()
                    .map(|c| self.search_single_console(c, q_text, per_c));
                let mut combined = Vec::new();
                for res in join_all(futs).await {
                    if let Ok(items) = res {
                        combined.extend(items);
                    }
                }
                combined.truncate(limit);
                Ok(combined)
            }
            _ => self.search_single_console("snes", q_text, limit).await,
        }
    }

    async fn browse_console(&self, console: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        self.search(&SearchQuery {
            console: Some(console.to_string()),
            limit: Some(limit),
            ..Default::default()
        })
        .await
    }

    async fn health_check(&self) -> SourceHealth {
        let start = Instant::now();
        let ok = self
            .client
            .get("https://wowroms.com/en/roms/list/super+nintendo")
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
            )
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        let latency = start.elapsed().as_millis() as u64;

        SourceHealth {
            id: self.id().to_string(),
            name: self.name().to_string(),
            available: ok,
            latency_ms: Some(latency),
            message: if ok {
                "Catálogo WowROMs activo (auto-espejo Vimm/Archive.org al descargar)".to_string()
            } else {
                "No se pudo conectar con wowroms.com".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_tarjeta_wowroms_con_portada() {
        let html = r#"
          <li class="items">
            <a href="/en/roms/super-nintendo/super-mario-world-usa/29592.html">
              <img src="https://wowroms-photos.com/emulators-roms-logo/48/29592/152-152/Super+Mario+World.jpg" alt="Super Mario World [USA]" />
            </a>
            <a class="title-5" href="/en/roms/super-nintendo/super-mario-world-usa/29592.html">Super Mario World [USA]</a>
          </li>
        "#;
        let out = WowRomsSource::parse_listing_html("snes", html, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_id, "29592");
        assert_eq!(out[0].clean_title, "Super Mario World");
        assert!(out[0].boxart_url.as_deref().unwrap().contains("300-300"));
        assert!(out[0].download_url.as_deref().unwrap().starts_with("wowroms://"));
    }

    #[test]
    fn filtra_basura_y_consolas_incorrectas_wowroms() {
        let html = r#"
          <li class="items">
            <a href="/en/roms/mame/99-the-last-war/991.html">'99: The Last War</a>
          </li>
          <li class="items">
            <a href="/en/roms/nintendo-3ds/junk/123.html">File Size : 740,7 kb</a>
          </li>
          <li class="items">
            <a href="/en/roms/nintendo-3ds/short/124.html">El</a>
          </li>
          <li class="items">
            <a href="/en/roms/nintendo-3ds/pokemon-x-europe/555.html">Pokemon X (Europe)</a>
          </li>
        "#;
        let out = WowRomsSource::parse_listing_html("3ds", html, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_id, "555");
        assert_eq!(out[0].clean_title, "Pokemon X");
    }
}
