use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::consoles::parse_rom_filename;
use crate::metadata::libretro_thumbs::best_cached_thumbnail_urls;
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::RomSource;

const ROMSFUN_CACHE_TTL: Duration = Duration::from_secs(300);
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";

fn romsfun_cache() -> &'static RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>> {
    static CACHE: OnceLock<RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Fuente **RomsFun** (`romsfun.com`): catálogo rápido (~120 ms) con cobertura para las 10 consolas.
/// Al descargar, ROMVault resuelve automáticamente el espejo directo más rápido (CDN / Retrostic / Vimm / Archive.org).
pub struct RomsFunSource {
    client: Client,
}

impl RomsFunSource {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub fn console_slug(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("super-nintendo"),
            "n64" => Some("nintendo-64"),
            "gba" => Some("game-boy-advance"),
            "gb" => Some("game-boy"),
            "gbc" => Some("game-boy-color"),
            "ds" => Some("nintendo-ds"),
            "3ds" => Some("3ds"),
            "ps1" => Some("playstation"),
            "ps2" => Some("playstation-2"),
            "dreamcast" => Some("dreamcast"),
            _ => None,
        }
    }

    pub fn console_from_slug(slug: &str) -> Option<&'static str> {
        match slug.to_lowercase().as_str() {
            "super-nintendo" => Some("snes"),
            "nintendo-64" => Some("n64"),
            "game-boy-advance" => Some("gba"),
            "game-boy" => Some("gb"),
            "game-boy-color" => Some("gbc"),
            "nintendo-ds" => Some("ds"),
            "3ds" | "nintendo-3ds" => Some("3ds"),
            "playstation" => Some("ps1"),
            "playstation-2" => Some("ps2"),
            "dreamcast" => Some("dreamcast"),
            _ => None,
        }
    }

    pub fn parse_listing_html(
        console_filter: Option<&str>,
        html: &str,
        limit: usize,
    ) -> Vec<RemoteRom> {
        static SEL_LINK: OnceLock<Option<Selector>> = OnceLock::new();
        static SEL_IMG: OnceLock<Option<Selector>> = OnceLock::new();
        static RE_HREF: OnceLock<Regex> = OnceLock::new();

        let doc = Html::parse_document(html);
        let Some(link_sel) = SEL_LINK.get_or_init(|| Selector::parse("a[href*='/roms/']").ok()) else {
            return Vec::new();
        };
        let Some(img_sel) = SEL_IMG.get_or_init(|| Selector::parse("img").ok()) else {
            return Vec::new();
        };
        let re_href = RE_HREF.get_or_init(|| {
            Regex::new(r"^https://romsfun\.com/roms/([^/]+)/([^/]+)\.html$")
                .expect("regex romsfun válida")
        });

        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for el in doc.select(link_sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let Some(cap) = re_href.captures(href.trim()) else {
                continue;
            };
            let slug = &cap[1];
            let game_slug = &cap[2];
            let Some(console) = Self::console_from_slug(slug) else {
                continue;
            };
            if let Some(fc) = console_filter {
                if !fc.is_empty() && fc != "all" && fc != console {
                    continue;
                }
            }
            let dedup = format!("{console}|{game_slug}");
            if !seen.insert(dedup) {
                continue;
            }

            let mut title_text = el
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let mut boxart_url = None;
            if let Some(img) = el.select(img_sel).next() {
                if let Some(src) = img.value().attr("data-src").or_else(|| img.value().attr("src")) {
                    if src.starts_with("https://") {
                        boxart_url = Some(src.to_string());
                    }
                }
                if title_text.len() < 3 {
                    if let Some(alt) = img.value().attr("alt") {
                        title_text = alt.trim().to_string();
                    }
                }
            }
            if title_text.len() < 3 {
                title_text = game_slug.replace('-', " ");
            }
            let parsed = parse_rom_filename(&title_text);
            let region = parsed.region.or_else(|| {
                let low = game_slug.to_lowercase();
                if low.contains("europe") {
                    Some("Europe".into())
                } else if low.contains("japan") {
                    Some("Japan".into())
                } else if low.contains("spain") {
                    Some("Spain".into())
                } else {
                    Some("USA".into())
                }
            });
            let file_name = format!(
                "{} ({}).zip",
                parsed.clean_title,
                region.as_deref().unwrap_or("USA")
            );
            let (fb_box, screenshot_url) =
                best_cached_thumbnail_urls(console, &file_name, &parsed.clean_title)
                    .map(|(b, s)| (Some(b), Some(s)))
                    .unwrap_or((None, None));

            out.push(RemoteRom {
                source: "romsfun".to_string(),
                source_id: game_slug.to_string(),
                console: console.to_string(),
                title: title_text,
                clean_title: parsed.clean_title,
                file_name,
                file_size: 0,
                region,
                language: parsed.language.or_else(|| Some("En".to_string())),
                year: parsed.year,
                genre: None,
                download_url: Some(format!("romsfun://{}", href.trim())),
                torrent_path: None,
                torrent_file_index: None,
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url: boxart_url.or(fb_box),
                screenshot_url,
            });

            if out.len() >= limit {
                break;
            }
        }

        out
    }
}

#[async_trait]
impl RomSource for RomsFunSource {
    fn id(&self) -> &'static str {
        "romsfun"
    }

    fn name(&self) -> &'static str {
        "RomsFun (Catálogo rápido + auto-espejo)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(24).clamp(1, 60);
        let q_text = query.text.trim();
        let c_filter = query
            .console
            .as_deref()
            .filter(|c| !c.is_empty() && *c != "all");
        let cache_key = format!("{}|{}|{limit}", c_filter.unwrap_or("all"), q_text.to_lowercase());
        if let Ok(guard) = romsfun_cache().read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < ROMSFUN_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }

        let url = if !q_text.is_empty() {
            format!("https://romsfun.com/?s={}", urlencoding::encode(q_text))
        } else {
            let slug = c_filter.and_then(Self::console_slug).unwrap_or("super-nintendo");
            format!("https://romsfun.com/roms/{slug}/")
        };

        let resp = self
            .client
            .get(&url)
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(6))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("RomsFun devolvió HTTP {}", resp.status()));
        }
        let html = resp.text().await?;
        let mut parsed = Self::parse_listing_html(c_filter, &html, limit * 2);
        let q_tokens: Vec<String> = q_text
            .split(|c: char| !c.is_alphanumeric())
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() >= 2)
            .collect();
        if !q_tokens.is_empty() {
            parsed.retain(|r| {
                let hay = format!("{} {} {}", r.clean_title, r.title, r.source_id).to_lowercase();
                q_tokens.iter().all(|tok| hay.contains(tok))
            });
        }
        parsed.truncate(limit);
        if let Ok(mut guard) = romsfun_cache().write() {
            if guard.len() > 96 {
                guard.retain(|_, (ts, _)| ts.elapsed() < ROMSFUN_CACHE_TTL);
            }
            guard.insert(cache_key, (Instant::now(), parsed.clone()));
        }
        Ok(parsed)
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
            .get("https://romsfun.com/roms/super-nintendo/")
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(5))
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
                "Catálogo RomsFun activo (auto-espejo rápido al descargar)".to_string()
            } else {
                "No se pudo conectar con romsfun.com".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_listado_romsfun_y_filtra_por_consola() {
        let html = r#"
          <a href="https://romsfun.com/roms/super-nintendo/super-mario-world.html">
            <img data-src="https://romsfun.com/wp-content/uploads/smw.webp" alt="Super Mario World" />
            Super Mario World
          </a>
          <a href="https://romsfun.com/roms/nintendo-64/super-mario-64.html">Super Mario 64</a>
          <a href="https://romsfun.com/roms/nes/ignored-nes-game.html">NES Game</a>
        "#;
        let out = RomsFunSource::parse_listing_html(Some("snes"), html, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].console, "snes");
        assert_eq!(out[0].clean_title, "Super Mario World");
        assert!(out[0].download_url.as_deref().unwrap().starts_with("romsfun://"));
    }
}
