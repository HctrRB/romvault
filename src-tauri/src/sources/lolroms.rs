use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use scraper::{Html, Selector};
use serde_json::Value;

use crate::config::AppConfig;
use crate::consoles::parse_rom_filename;
use crate::metadata::libretro_thumbs::build_thumbnail_urls;
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::RomSource;

/// Scraper de `lolroms.com` con fallback automático a Wayback Machine.
pub struct LolRomsSource {
    client: Client,
    base_url: String,
    wayback_fallback: bool,
}

impl LolRomsSource {
    pub fn new(config: &AppConfig) -> Self {
        let client = Client::builder()
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) ROMVault/0.3")
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self::with_client(client, config)
    }

    pub fn with_client(client: Client, config: &AppConfig) -> Self {
        Self {
            client,
            base_url: config.sources.lolroms_base_url.trim_end_matches('/').to_string(),
            wayback_fallback: config.sources.wayback_fallback,
        }
    }

    fn console_slug(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("snes"),
            "n64" => Some("n64"),
            "gba" => Some("gba"),
            "gb" => Some("gb"),
            "gbc" => Some("gbc"),
            "ds" => Some("nds"),
            "3ds" => Some("3ds"),
            "ps1" => Some("psx"),
            "ps2" => Some("ps2"),
            "dreamcast" => Some("dreamcast"),
            _ => None,
        }
    }

    async fn fetch_wayback_snapshot(&self, target_url: &str) -> Option<String> {
        let api_url = format!(
            "https://archive.org/wayback/available?url={}",
            urlencoding::encode(target_url)
        );
        let resp = self.client.get(&api_url).send().await.ok()?;
        let json: Value = resp.json().await.ok()?;
        let snap_url = json
            .get("archived_snapshots")?
            .get("closest")?
            .get("url")?
            .as_str()?;
        let page = self.client.get(snap_url).send().await.ok()?;
        if page.status().is_success() {
            page.text().await.ok()
        } else {
            None
        }
    }

    fn parse_listing_html(&self, console: &str, html: &str, filter_text: &str, limit: usize) -> Vec<RemoteRom> {
        let doc = Html::parse_document(html);
        let Ok(sel) = Selector::parse("a[href]") else {
            return Vec::new();
        };
        let q_low = filter_text.to_lowercase();
        let mut out = Vec::new();

        for el in doc.select(&sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let title_text = el.text().collect::<String>().trim().to_string();
            if title_text.len() < 3 {
                continue;
            }
            let href_low = href.to_lowercase();
            let looks_like_rom = href_low.ends_with(".zip")
                || href_low.ends_with(".7z")
                || href_low.ends_with(".rar")
                || href_low.ends_with(".iso")
                || href_low.ends_with(".chd")
                || href_low.contains("/roms/");
            if !looks_like_rom {
                continue;
            }
            if !q_low.is_empty() && !title_text.to_lowercase().contains(&q_low) {
                continue;
            }

            let file_name = if href_low.ends_with(".zip") || href_low.ends_with(".7z") || href_low.ends_with(".chd") {
                href.rsplit('/').next().unwrap_or(&title_text).to_string()
            } else {
                format!("{title_text}.zip")
            };

            let full_url = if href.starts_with("http") {
                href.to_string()
            } else {
                format!("{}{}", self.base_url, href)
            };

            let parsed = parse_rom_filename(&title_text);
            let stem = title_text.rsplit_once('.').map(|(s, _)| s).unwrap_or(&title_text);
            let (boxart_url, screenshot_url) = build_thumbnail_urls(console, stem)
                .map(|(b, s)| (Some(b), Some(s)))
                .unwrap_or((None, None));

            out.push(RemoteRom {
                source: "lolroms".to_string(),
                source_id: "lolroms".to_string(),
                console: console.to_string(),
                title: title_text,
                clean_title: parsed.clean_title,
                file_name,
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
            if out.len() >= limit {
                break;
            }
        }

        out
    }
}

#[async_trait]
impl RomSource for LolRomsSource {
    fn id(&self) -> &'static str {
        "lolroms"
    }

    fn name(&self) -> &'static str {
        "LoLROMs (+ Wayback Machine)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let console = match query.console.as_deref() {
            Some(c) if c != "all" && !c.is_empty() => c,
            _ => return Ok(Vec::new()),
        };
        let Some(slug) = Self::console_slug(console) else {
            return Ok(Vec::new());
        };
        let limit = query.limit.unwrap_or(24);
        let url = format!("{}/roms/{slug}/", self.base_url);

        let html = match self.client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
            _ => None,
        };

        let html = match html {
            Some(h) => Some(h),
            None if self.wayback_fallback => self.fetch_wayback_snapshot(&url).await,
            None => None,
        };

        Ok(html
            .map(|h| self.parse_listing_html(console, &h, &query.text, limit))
            .unwrap_or_default())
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
        let start = Instant::now();
        let direct_ok = self
            .client
            .head(&self.base_url)
            .timeout(Duration::from_secs(6))
            .send()
            .await
            .map(|r| r.status().is_success() || r.status().is_redirection())
            .unwrap_or(false);
        let latency = start.elapsed().as_millis() as u64;

        let msg = if direct_ok {
            "Conexión directa disponible".to_string()
        } else if self.wayback_fallback {
            "Sitio directo no disponible; fallback Wayback Machine activo".to_string()
        } else {
            "No responde".to_string()
        };

        SourceHealth {
            id: self.id().to_string(),
            name: self.name().to_string(),
            available: direct_ok || self.wayback_fallback,
            latency_ms: Some(latency),
            message: msg,
        }
    }
}
