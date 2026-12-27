use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::config::MetadataConfig;
use crate::consoles::get_console;
use crate::metadata::retroapi::GameMetadata;

/// Cliente para ScreenScraper.fr API v2 (`jeuInfos.php`).
/// Requiere cuenta gratuita / credenciales de desarrollador configuradas en `config.toml`.
pub async fn lookup_screenscraper(
    client: &Client,
    cfg: &MetadataConfig,
    console: &str,
    rom_name: &str,
    file_size: i64,
    crc32: Option<&str>,
    md5: Option<&str>,
    sha1: Option<&str>,
) -> Option<GameMetadata> {
    if cfg.screenscraper_dev_id.trim().is_empty() || cfg.screenscraper_dev_password.trim().is_empty() {
        return None;
    }
    let meta = get_console(console)?;

    let mut params = vec![
        ("devid".to_string(), cfg.screenscraper_dev_id.clone()),
        ("devpassword".to_string(), cfg.screenscraper_dev_password.clone()),
        ("softname".to_string(), "ROMVault".to_string()),
        ("output".to_string(), "json".to_string()),
        ("systemeid".to_string(), meta.screenscraper_id.to_string()),
        ("romtype".to_string(), "rom".to_string()),
        ("romnom".to_string(), rom_name.to_string()),
    ];

    if !cfg.screenscraper_user_id.trim().is_empty() {
        params.push(("ssid".to_string(), cfg.screenscraper_user_id.clone()));
    }
    if !cfg.screenscraper_user_password.trim().is_empty() {
        params.push(("sspassword".to_string(), cfg.screenscraper_user_password.clone()));
    }
    if file_size > 0 {
        params.push(("romtaille".to_string(), file_size.to_string()));
    }
    if let Some(c) = crc32.filter(|s| !s.is_empty()) {
        params.push(("crc".to_string(), c.to_uppercase()));
    }
    if let Some(m) = md5.filter(|s| !s.is_empty()) {
        params.push(("md5".to_string(), m.to_uppercase()));
    }
    if let Some(s) = sha1.filter(|s| !s.is_empty()) {
        params.push(("sha1".to_string(), s.to_uppercase()));
    }

    let resp = client
        .get("https://api.screenscraper.fr/api2/jeuInfos.php")
        .query(&params)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    parse_screenscraper_json(&json)
}

pub fn parse_screenscraper_json(json: &Value) -> Option<GameMetadata> {
    let jeu = json.get("response")?.get("jeu")?;

    // Sinopsis: priorizar español ('es'), luego inglés ('en')
    let description = jeu.get("synopsis").and_then(|v| v.as_array()).and_then(|arr| {
        arr.iter()
            .find(|s| s.get("langue").and_then(|l| l.as_str()) == Some("es"))
            .or_else(|| arr.iter().find(|s| s.get("langue").and_then(|l| l.as_str()) == Some("en")))
            .or_else(|| arr.first())
            .and_then(|s| s.get("text").and_then(|t| t.as_str()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });

    // Año desde fecha de lanzamiento
    let year = jeu.get("dates").and_then(|v| v.as_array()).and_then(|arr| {
        arr.iter()
            .filter_map(|d| d.get("text").and_then(|t| t.as_str()))
            .find_map(|s| s.chars().take(4).collect::<String>().parse::<i32>().ok())
    });

    // Género en español o inglés
    let genre = jeu.get("genres").and_then(|v| v.as_array()).and_then(|arr| {
        arr.first().and_then(|g| {
            g.get("noms").and_then(|n| n.as_array()).and_then(|noms| {
                noms.iter()
                    .find(|n| n.get("langue").and_then(|l| l.as_str()) == Some("es"))
                    .or_else(|| noms.iter().find(|n| n.get("langue").and_then(|l| l.as_str()) == Some("en")))
                    .or_else(|| noms.first())
                    .and_then(|n| n.get("text").and_then(|t| t.as_str()))
                    .map(|s| s.to_string())
            })
        })
    });

    let developer = jeu
        .get("developpeur")
        .and_then(|d| d.get("text").and_then(|t| t.as_str()))
        .map(|s| s.to_string());

    // Medios: box-2D y captura (ss)
    let medias = jeu.get("medias").and_then(|v| v.as_array());
    let pick_media = |kind: &str| -> Option<String> {
        let arr = medias?;
        let prefs = ["es", "eu", "us", "wor", "ss", "jp"];
        for region in prefs {
            if let Some(u) = arr.iter().find_map(|m| {
                if m.get("type").and_then(|t| t.as_str()) == Some(kind)
                    && m.get("region").and_then(|r| r.as_str()) == Some(region)
                {
                    m.get("url").and_then(|u| u.as_str()).map(|s| s.to_string())
                } else {
                    None
                }
            }) {
                return Some(u);
            }
        }
        arr.iter().find_map(|m| {
            if m.get("type").and_then(|t| t.as_str()) == Some(kind) {
                m.get("url").and_then(|u| u.as_str()).map(|s| s.to_string())
            } else {
                None
            }
        })
    };

    Some(GameMetadata {
        description,
        year,
        genre,
        developer,
        boxart_url: pick_media("box-2D"),
        screenshot_url: pick_media("ss"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_respuesta_screenscraper() {
        let sample = serde_json::json!({
            "response": {
                "jeu": {
                    "synopsis": [
                        {"langue": "en", "text": "English text"},
                        {"langue": "es", "text": "Aventura clásica de Mario."}
                    ],
                    "dates": [{"region": "us", "text": "1991-08-23"}],
                    "genres": [{"noms": [{"langue": "es", "text": "Plataformas"}]}],
                    "developpeur": {"text": "Nintendo EAD"},
                    "medias": [
                        {"type": "box-2D", "region": "us", "url": "https://www.screenscraper.fr/box.png"},
                        {"type": "ss", "region": "wor", "url": "https://www.screenscraper.fr/ss.png"}
                    ]
                }
            }
        });
        let m = parse_screenscraper_json(&sample).unwrap();
        assert_eq!(m.description.as_deref(), Some("Aventura clásica de Mario."));
        assert_eq!(m.year, Some(1991));
        assert_eq!(m.genre.as_deref(), Some("Plataformas"));
        assert_eq!(m.developer.as_deref(), Some("Nintendo EAD"));
        assert_eq!(m.boxart_url.as_deref(), Some("https://www.screenscraper.fr/box.png"));
    }
}
