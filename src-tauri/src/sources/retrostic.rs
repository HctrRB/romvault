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

const RETROSTIC_CACHE_TTL: Duration = Duration::from_secs(300);
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";

fn retrostic_cache() -> &'static RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>> {
    static CACHE: OnceLock<RwLock<HashMap<String, (Instant, Vec<RemoteRom>)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Fuente **Retrostic** (`retrostic.com`): catálogo popular sin CAPTCHA con descargas directas
/// `PK\x03\x04` desde `downloads.retrostic.com/roms/...`.
pub struct RetrosticSource {
    client: Client,
}

impl RetrosticSource {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub fn console_slug(console: &str) -> Option<&'static str> {
        match console {
            "snes" => Some("snes"),
            "n64" => Some("n64"),
            "gba" => Some("gba"),
            "gb" => Some("gb"),
            "gbc" => Some("gbc"),
            "ds" => Some("nds"),
            "ps1" => Some("ps-1"),
            "ps2" => Some("ps-2"),
            "dreamcast" => Some("dreamcast"),
            _ => None,
        }
    }

    pub fn console_from_slug(slug: &str) -> Option<&'static str> {
        match slug {
            "snes" => Some("snes"),
            "n64" => Some("n64"),
            "gba" => Some("gba"),
            "gb" => Some("gb"),
            "gbc" => Some("gbc"),
            "nds" => Some("ds"),
            "ps-1" => Some("ps1"),
            "ps-2" => Some("ps2"),
            "dreamcast" => Some("dreamcast"),
            _ => None,
        }
    }

    fn clean_retrostic_title(raw: &str) -> String {
        static RE_NOISE: OnceLock<Regex> = OnceLock::new();
        let re_noise = RE_NOISE.get_or_init(|| {
            Regex::new(r"(?i)\b(?:SCUS|SCES|SLUS|SLES|SLPS|SLPM|SCPS|PBPX|NTSC-U|NTSC-J|NTSC|PAL)[-\s]?\d*\b|\b(?:ISO|ROM)\b")
                .expect("regex retrostic noise válida")
        });
        let cleaned = re_noise.replace_all(raw, " ");
        cleaned
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_matches(|c: char| matches!(c, '-' | '_' | ' ' | '|'))
            .to_string()
    }

    pub fn parse_listing_html(console: &str, html: &str, limit: usize) -> Vec<RemoteRom> {
        Self::parse_listing_html_filtered(Some(console), html, "", limit)
    }

    pub fn parse_listing_html_filtered(
        console_filter: Option<&str>,
        html: &str,
        filter_text: &str,
        limit: usize,
    ) -> Vec<RemoteRom> {
        static SEL_LINK: OnceLock<Option<Selector>> = OnceLock::new();
        static SEL_IMG: OnceLock<Option<Selector>> = OnceLock::new();
        static RE_HREF: OnceLock<Regex> = OnceLock::new();

        let expected_slug = match console_filter {
            Some(c) if !c.is_empty() && c != "all" => match Self::console_slug(c) {
                Some(s) => Some(s),
                None => return Vec::new(),
            },
            _ => None,
        };

        let doc = Html::parse_document(html);
        let Some(link_sel) = SEL_LINK.get_or_init(|| Selector::parse("a[href^='/roms/']").ok()) else {
            return Vec::new();
        };
        let Some(img_sel) = SEL_IMG.get_or_init(|| Selector::parse("img").ok()) else {
            return Vec::new();
        };
        let re_href = RE_HREF.get_or_init(|| {
            Regex::new(r"^/roms/([^/]+)/([^/?#]+)$").expect("regex retrostic válida")
        });

        let q_tokens: Vec<String> = filter_text
            .split(|c: char| !c.is_alphanumeric())
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() >= 2)
            .collect();

        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for el in doc.select(link_sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let trimmed_href = href.trim().trim_end_matches('/');
            let Some(cap) = re_href.captures(trimmed_href) else {
                continue;
            };
            let slug = &cap[1];
            let rom_slug = &cap[2];
            if let Some(exp) = expected_slug {
                if slug != exp {
                    continue;
                }
            }
            let Some(console) = Self::console_from_slug(slug) else {
                continue;
            };
            if rom_slug == "download"
                || rom_slug == "page"
                || rom_slug.starts_with("page-")
            {
                continue;
            }
            let dedup_key = format!("{slug}/{rom_slug}");
            if !seen.insert(dedup_key) {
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
                if let Some(src) = img.value().attr("src").or_else(|| img.value().attr("data-src")) {
                    if src.starts_with("http") {
                        boxart_url = Some(src.to_string());
                    } else if src.starts_with('/') {
                        boxart_url = Some(format!("https://www.retrostic.com{src}"));
                    }
                }
                if title_text.len() < 3 {
                    if let Some(alt) = img.value().attr("alt") {
                        title_text = alt
                            .replace("ROM", "")
                            .replace("rom", "")
                            .trim()
                            .to_string();
                    }
                }
            }
            if title_text.len() < 3 {
                title_text = rom_slug.replace('-', " ");
            }
            let low_t = title_text.to_lowercase();
            if low_t.starts_with("download") || low_t == slug || low_t == "roms" {
                continue;
            }

            let parsed = parse_rom_filename(&title_text);
            let clean_title = Self::clean_retrostic_title(&parsed.clean_title);
            let clean_title = if clean_title.len() >= 2 {
                clean_title
            } else {
                parsed.clean_title
            };

            // Exigir coincidencia real con la consulta para que nunca se cuelen juegos populares laterales
            if !q_tokens.is_empty() {
                let hay = format!("{clean_title} {title_text} {}", rom_slug.replace('-', " "))
                    .to_lowercase();
                if !q_tokens.iter().all(|tok| hay.contains(tok)) {
                    continue;
                }
            }

            let region = parsed.region.or_else(|| {
                let rs = rom_slug.to_lowercase();
                if rs.contains("-europe") || rs.ends_with("-e") || rs.contains("-sces-") || rs.contains("-sles-") {
                    Some("Europe".into())
                } else if rs.contains("-japan") || rs.ends_with("-j") || rs.contains("-slpm-") || rs.contains("-slps-") {
                    Some("Japan".into())
                } else if rs.contains("-spain") {
                    Some("Spain".into())
                } else {
                    Some("USA".into())
                }
            });
            let file_name = format!(
                "{} ({}).zip",
                clean_title,
                region.as_deref().unwrap_or("USA")
            );
            let (fb_box, screenshot_url) =
                best_cached_thumbnail_urls(console, &file_name, &clean_title)
                    .map(|(b, s)| (Some(b), Some(s)))
                    .unwrap_or((None, None));

            out.push(RemoteRom {
                source: "retrostic".to_string(),
                source_id: rom_slug.to_string(),
                console: console.to_string(),
                title: title_text,
                clean_title,
                file_name,
                file_size: 0,
                region,
                language: parsed.language.or_else(|| Some("En".to_string())),
                year: parsed.year,
                genre: None,
                download_url: Some(format!("retrostic://{slug}/{rom_slug}")),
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

    /// Extrae el enlace directo `https://downloads.retrostic.com/...` del HTML de descarga.
    pub fn extract_download_location(html: &str) -> Option<String> {
        static RE_LOC: OnceLock<Regex> = OnceLock::new();
        let re = RE_LOC.get_or_init(|| {
            Regex::new(r#"window\.location(?:\.href)?\s*=\s*['"](https://[^'"]+)['"]"#)
                .expect("regex retrostic location válida")
        });
        let url = re.captures(html).map(|c| c[1].to_string())?;
        let low = url.to_lowercase();
        let path_part = low.split('?').next().unwrap_or(&low);
        if path_part.ends_with(".exe")
            || path_part.ends_with(".msi")
            || path_part.ends_with(".apk")
            || path_part.ends_with(".bat")
        {
            return None;
        }
        Some(url)
    }

    /// Resuelve `retrostic://{slug}/{rom_slug}` a `(url_zip_directa, referer_url)`.
    pub async fn resolve_download(
        client: &Client,
        slug: &str,
        rom_slug: &str,
    ) -> Result<(String, String)> {
        let detail_url = format!("https://www.retrostic.com/roms/{slug}/{rom_slug}");
        let html = client
            .get(&detail_url)
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        static RE_SESS: OnceLock<Regex> = OnceLock::new();
        let re_sess = RE_SESS.get_or_init(|| {
            Regex::new(r#"name="session"\s+value="([^"]+)""#).expect("regex session válida")
        });
        let session = re_sess
            .captures(&html)
            .map(|c| c[1].to_string())
            .ok_or_else(|| anyhow!("No se encontró token de sesión en Retrostic ({detail_url})"))?;

        let dl_post_url = format!("{detail_url}/download");
        let resp_html = client
            .post(&dl_post_url)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::REFERER, &detail_url)
            .form(&[
                ("rom_url", rom_slug),
                ("console_url", slug),
                ("session", session.as_str()),
            ])
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        let direct_url = Self::extract_download_location(&resp_html)
            .ok_or_else(|| anyhow!("No se encontró URL directa HTTPS en Retrostic ({dl_post_url})"))?;

        Ok((direct_url, dl_post_url))
    }

    async fn search_single_console(&self, console: &str, text: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        let Some(slug) = Self::console_slug(console) else {
            return Ok(Vec::new());
        };
        let q_trim = text.trim();
        let key = format!("{console}|{}|{limit}", q_trim.to_lowercase());
        if let Ok(guard) = retrostic_cache().read() {
            if let Some((ts, cached)) = guard.get(&key) {
                if ts.elapsed() < RETROSTIC_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }

        let url = if q_trim.is_empty() {
            format!("https://www.retrostic.com/roms/{slug}")
        } else {
            // Endpoint real de búsqueda de Retrostic (/roms/{slug}?search= ignora la consulta)
            format!(
                "https://www.retrostic.com/search?search_term_string={}",
                urlencoding::encode(q_trim)
            )
        };

        let resp = self
            .client
            .get(&url)
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(8))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Retrostic devolvió HTTP {}", resp.status()));
        }
        let html = resp.text().await?;
        let parsed = Self::parse_listing_html_filtered(Some(console), &html, q_trim, limit);
        if let Ok(mut guard) = retrostic_cache().write() {
            if guard.len() > 96 {
                guard.retain(|_, (ts, _)| ts.elapsed() < RETROSTIC_CACHE_TTL);
            }
            guard.insert(key, (Instant::now(), parsed.clone()));
        }
        Ok(parsed)
    }

    async fn search_all_consoles(&self, text: &str, limit: usize) -> Result<Vec<RemoteRom>> {
        let q_trim = text.trim();
        let key = format!("all|{}|{limit}", q_trim.to_lowercase());
        if let Ok(guard) = retrostic_cache().read() {
            if let Some((ts, cached)) = guard.get(&key) {
                if ts.elapsed() < RETROSTIC_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
        let url = format!(
            "https://www.retrostic.com/search?search_term_string={}",
            urlencoding::encode(q_trim)
        );
        let resp = self
            .client
            .get(&url)
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(8))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Retrostic devolvió HTTP {}", resp.status()));
        }
        let html = resp.text().await?;
        let parsed = Self::parse_listing_html_filtered(None, &html, q_trim, limit);
        if let Ok(mut guard) = retrostic_cache().write() {
            if guard.len() > 96 {
                guard.retain(|_, (ts, _)| ts.elapsed() < RETROSTIC_CACHE_TTL);
            }
            guard.insert(key, (Instant::now(), parsed.clone()));
        }
        Ok(parsed)
    }
}

#[async_trait]
impl RomSource for RetrosticSource {
    fn id(&self) -> &'static str {
        "retrostic"
    }

    fn name(&self) -> &'static str {
        "Retrostic (Descarga directa CDN)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(24).clamp(1, 60);
        let q_text = query.text.trim();
        match query.console.as_deref() {
            Some(c) if c != "all" && !c.is_empty() => {
                self.search_single_console(c, q_text, limit).await
            }
            _ if !q_text.is_empty() => self.search_all_consoles(q_text, limit).await,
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
            .get("https://www.retrostic.com/roms/snes")
            .header(reqwest::header::USER_AGENT, UA)
            .timeout(Duration::from_secs(6))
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
                "Catálogo Retrostic activo (descarga directa CDN ZIP sin CAPTCHA)".to_string()
            } else {
                "No se pudo conectar con retrostic.com".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_listado_retrostic_y_filtra_consolas() {
        let html = r#"
          <a href="/roms/snes/super-mario-kart-full-g-81982">
            <img src="https://www.retrostic.com/img/smk.png" alt="Super Mario Kart ROM" />
            Super Mario Kart
          </a>
          <a href="/roms/n64/mario-64-1234">Mario 64</a>
          <a href="/roms/snes/download">Download</a>
        "#;
        let out = RetrosticSource::parse_listing_html("snes", html, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_id, "super-mario-kart-full-g-81982");
        assert_eq!(out[0].clean_title, "Super Mario Kart");
        assert_eq!(
            out[0].download_url.as_deref(),
            Some("retrostic://snes/super-mario-kart-full-g-81982")
        );
    }

    #[test]
    fn filtra_resultados_retrostic_por_consulta_y_descarta_populares_cruzados() {
        let html = r#"
          <a href="/roms/ps-1/crash-bandicoot-u-iso-scus-94900-81197">Crash Bandicoot (U) ISO SCUS-94900</a>
          <a href="/roms/ps-1/spyro-year-of-the-dragon-iso-sces-02835-81645">Spyro - Year of the Dragon ISO SCES-02835</a>
          <a href="/roms/gba/spyro-season-of-ice-12989">Spyro Season of Ice</a>
        "#;
        let out = RetrosticSource::parse_listing_html_filtered(
            Some("ps1"),
            html,
            "Spyro - Year of the Dragon",
            10,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_id, "spyro-year-of-the-dragon-iso-sces-02835-81645");
        assert_eq!(out[0].clean_title, "Spyro - Year of the Dragon");
    }

    #[test]
    fn extrae_url_directa_retrostic_y_bloquea_exe() {
        let ok_html = r#"<script>window.location = 'https://downloads.retrostic.com/roms/Super%20Mario%20Kart.zip';</script>"#;
        assert_eq!(
            RetrosticSource::extract_download_location(ok_html).as_deref(),
            Some("https://downloads.retrostic.com/roms/Super%20Mario%20Kart.zip")
        );

        let bad_html = r#"<script>window.location = 'https://evil.example/setup.exe';</script>"#;
        assert!(RetrosticSource::extract_download_location(bad_html).is_none());
    }
}
