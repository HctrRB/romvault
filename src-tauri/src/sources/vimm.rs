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

const VIMM_CACHE_TTL: Duration = Duration::from_secs(300);

fn vimm_cache() -> &'static RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>> {
    static CACHE: OnceLock<RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Fuente **Vimm's Lair** (`vimm.net`): catálogo rápido, portadas/capturas reales y
/// descargas directas ZIP de alta fiabilidad vía `dl3.vimm.net/?mediaId=...`.
pub struct VimmSource {
    client: Client,
}

impl VimmSource {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub fn system_slug(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("SNES"),
            "n64" => Some("N64"),
            "gba" => Some("GBA"),
            "gb" => Some("GB"),
            "gbc" => Some("GBC"),
            "ds" => Some("DS"),
            "ps1" => Some("PS1"),
            "ps2" => Some("PS2"),
            "dreamcast" => Some("Dreamcast"),
            _ => None,
        }
    }

    pub fn parse_listing_html(console: &str, html: &str, limit: usize) -> Vec<RemoteRom> {
        static RE_ID: OnceLock<Regex> = OnceLock::new();
        static SEL_LINK: OnceLock<Option<Selector>> = OnceLock::new();
        let doc = Html::parse_document(html);
        let Some(link_sel) = SEL_LINK.get_or_init(|| Selector::parse("a[href^='/vault/']").ok()) else {
            return Vec::new();
        };
        let re_id = RE_ID.get_or_init(|| Regex::new(r"^/vault/(\d+)$").expect("regex vimm id válida"));
        let mut results = Vec::new();
        let mut seen = HashSet::new();

        for el in doc.select(link_sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let Some(cap) = re_id.captures(href.trim()) else {
                continue;
            };
            let vault_id = cap[1].to_string();
            if !seen.insert(vault_id.clone()) {
                continue;
            }
            let title_raw = el.text().collect::<String>().trim().to_string();
            if title_raw.is_empty() || title_raw.len() < 2 {
                continue;
            }
            let parsed = parse_rom_filename(&title_raw);
            let region = parsed.region.or_else(|| Some("USA".to_string()));
            let ext = match console {
                "snes" | "gba" | "gb" | "gbc" | "ds" => "zip",
                _ => "zip",
            };
            let file_name = format!("{} ({}).{}", parsed.clean_title, region.as_deref().unwrap_or("USA"), ext);

            results.push(RemoteRom {
                source: "vimm".to_string(),
                source_id: vault_id.clone(),
                console: console.to_string(),
                title: title_raw,
                clean_title: parsed.clean_title,
                file_name,
                file_size: 0,
                region,
                language: Some("En".to_string()),
                year: parsed.year,
                genre: None,
                download_url: Some(format!("vimm://vault/{vault_id}")),
                torrent_path: None,
                torrent_file_index: None,
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url: Some(format!("https://dl.vimm.net/image.php?type=box&id={vault_id}")),
                screenshot_url: Some(format!("https://dl.vimm.net/image.php?type=screen&id={vault_id}")),
            });

            if results.len() >= limit {
                break;
            }
        }

        results
    }

    /// Resuelve un identificador `vimm://vault/{id}` a `(url_descarga_directa, referer_obligatorio)`.
    pub async fn resolve_download(client: &Client, vault_id: &str) -> Result<(String, String)> {
        let page_url = format!("https://vimm.net/vault/{vault_id}");
        let html = client
            .get(&page_url)
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
            )
            .timeout(Duration::from_secs(12))
            .send()
            .await?
            .text()
            .await?;

        static RE_MEDIA: OnceLock<Regex> = OnceLock::new();
        let re_media = RE_MEDIA.get_or_init(|| {
            Regex::new(r#"name="mediaId"\s+value="(\d+)""#).expect("regex mediaId válida")
        });
        let media_id = re_media
            .captures(&html)
            .map(|c| c[1].to_string())
            .ok_or_else(|| anyhow!("No se encontró mediaId en Vimm's Lair para vault/{vault_id}"))?;

        let server = if html.contains("S2[y]?\"https://dl2.vimm.net/\"") && html.contains("\"dl2\"") {
            "https://dl2.vimm.net"
        } else {
            "https://dl3.vimm.net"
        };
        Ok((format!("{server}/?mediaId={media_id}"), page_url))
    }
    async fn search_single_console(&self, console: &str, text: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        let Some(sys) = Self::system_slug(console) else {
            return Ok(Vec::new());
        };
        let cache_key = format!("{console}|{}|{limit}", text.trim().to_lowercase());
        if let Ok(guard) = vimm_cache().read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < VIMM_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }

        let url = if text.trim().is_empty() {
            format!("https://vimm.net/vault/?p=list&system={sys}&section=number")
        } else {
            format!(
                "https://vimm.net/vault/?p=list&system={sys}&q={}",
                urlencoding::encode(text.trim())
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
            return Err(anyhow!("Vimm's Lair devolvió HTTP {}", resp.status()));
        }
        let html = resp.text().await?;
        let mut parsed = Self::parse_listing_html(console, &html, limit * 2);
        let q_tokens: Vec<String> = text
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
        if let Ok(mut guard) = vimm_cache().write() {
            if guard.len() > 96 {
                guard.retain(|_, (ts, _)| ts.elapsed() < VIMM_CACHE_TTL);
            }
            guard.insert(cache_key, (Instant::now(), parsed.clone()));
        }
        Ok(parsed)
    }
}

#[async_trait]
impl RomSource for VimmSource {
    fn id(&self) -> &'static str {
        "vimm"
    }

    fn name(&self) -> &'static str {
        "Vimm's Lair (ZIP directo)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(24).clamp(1, 80);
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
            .get("https://vimm.net/vault/SNES")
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
                "Catálogo y descarga directa ZIP operativos".to_string()
            } else {
                "No se pudo conectar con vimm.net".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_listado_vimm_con_boxart_y_screen() {
        let html = r#"
            <table>
              <tr><td><a href="/vault/1127">Chrono Trigger</a></td><td>USA</td></tr>
              <tr><td><a href="/vault/1625">Super Mario World</a></td><td>USA</td></tr>
              <tr><td><a href="/vault/?p=list&system=SNES">Ignorar</a></td></tr>
            </table>
        "#;
        let out = VimmSource::parse_listing_html("snes", html, 10);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].source_id, "1127");
        assert_eq!(out[0].download_url.as_deref(), Some("vimm://vault/1127"));
        assert_eq!(
            out[0].boxart_url.as_deref(),
            Some("https://dl.vimm.net/image.php?type=box&id=1127")
        );
    }
}
