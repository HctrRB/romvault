use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Client;
use serde_json::Value;

use crate::config::MetadataConfig;
use crate::metadata::retroapi::GameMetadata;

struct CachedToken {
    token: String,
    expires_at: Instant,
}

static TWITCH_TOKEN: OnceLock<Mutex<Option<CachedToken>>> = OnceLock::new();

/// Mapeo oficial de consolas de ROMVault a IDs de plataforma de IGDB API v4.
pub fn igdb_platform_id(console: &str) -> Option<i32> {
    match console {
        "snes" => Some(19),
        "n64" => Some(4),
        "gba" => Some(24),
        "gb" => Some(33),
        "gbc" => Some(22),
        "ds" => Some(20),
        "3ds" => Some(37),
        "ps1" => Some(7),
        "ps2" => Some(8),
        "dreamcast" => Some(23),
        _ => None,
    }
}

async fn get_twitch_token(client: &Client, client_id: &str, client_secret: &str) -> Option<String> {
    let lock = TWITCH_TOKEN.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some(ref cached) = *guard {
            if Instant::now() < cached.expires_at {
                return Some(cached.token.clone());
            }
        }
    }

    let resp = client
        .post("https://id.twitch.tv/oauth2/token")
        .query(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "client_credentials"),
        ])
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    let token = json.get("access_token")?.as_str()?.to_string();
    let expires_in = json.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(3600);
    let ttl = Duration::from_secs(expires_in.saturating_sub(120).max(60));

    if let Ok(mut guard) = lock.lock() {
        *guard = Some(CachedToken {
            token: token.clone(),
            expires_at: Instant::now() + ttl,
        });
    }
    Some(token)
}

/// Cliente para IGDB API v4 (`https://api.igdb.com/v4/games`) usando Twitch OAuth2.
pub async fn lookup_igdb(
    client: &Client,
    cfg: &MetadataConfig,
    console: &str,
    clean_title: &str,
) -> Option<GameMetadata> {
    let cid = cfg.igdb_client_id.trim();
    let secret = cfg.igdb_client_secret.trim();
    if cid.is_empty() || secret.is_empty() || clean_title.trim().is_empty() {
        return None;
    }

    let platform_id = igdb_platform_id(console)?;
    let token = get_twitch_token(client, cid, secret).await?;

    let escaped = clean_title.replace('"', "").replace('\\', "");
    let body = format!(
        "search \"{escaped}\"; fields name,summary,first_release_date,genres.name,involved_companies.company.name,cover.image_id,screenshots.image_id; where platforms = ({platform_id}); limit 3;"
    );

    let resp = client
        .post("https://api.igdb.com/v4/games")
        .header("Client-ID", cid)
        .header("Authorization", format!("Bearer {token}"))
        .body(body)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    parse_igdb_json(&json)
}

pub fn parse_igdb_json(json: &Value) -> Option<GameMetadata> {
    let game = json.as_array()?.first()?;

    let description = game
        .get("summary")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let year = game
        .get("first_release_date")
        .and_then(|v| v.as_i64())
        .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
        .map(|dt| chrono::Datelike::year(&dt));

    let genre = game
        .get("genres")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|g| g.get("name").and_then(|n| n.as_str()))
        .map(|s| s.to_string());

    let developer = game
        .get("involved_companies")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("company"))
        .and_then(|co| co.get("name").and_then(|n| n.as_str()))
        .map(|s| s.to_string());

    let boxart_url = game
        .get("cover")
        .and_then(|c| c.get("image_id").and_then(|i| i.as_str()))
        .map(|id| format!("https://images.igdb.com/igdb/image/upload/t_cover_big/{id}.jpg"));

    let screenshot_url = game
        .get("screenshots")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("image_id").and_then(|i| i.as_str()))
        .map(|id| format!("https://images.igdb.com/igdb/image/upload/t_screenshot_med/{id}.jpg"));

    Some(GameMetadata {
        description,
        year,
        genre,
        developer,
        boxart_url,
        screenshot_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_respuesta_igdb_v4() {
        let sample = serde_json::json!([
            {
                "name": "Chrono Trigger",
                "summary": "Un clásico RPG de viajes en el tiempo.",
                "first_release_date": 794880000,
                "genres": [{"name": "Role-playing (RPG)"}],
                "involved_companies": [{"company": {"name": "Square"}}],
                "cover": {"image_id": "co1abc"},
                "screenshots": [{"image_id": "sc1xyz"}]
            }
        ]);
        let m = parse_igdb_json(&sample).unwrap();
        assert_eq!(m.description.as_deref(), Some("Un clásico RPG de viajes en el tiempo."));
        assert_eq!(m.year, Some(1995));
        assert_eq!(m.genre.as_deref(), Some("Role-playing (RPG)"));
        assert_eq!(m.developer.as_deref(), Some("Square"));
        assert_eq!(
            m.boxart_url.as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_cover_big/co1abc.jpg")
        );
        assert_eq!(igdb_platform_id("snes"), Some(19));
        assert_eq!(igdb_platform_id("n64"), Some(4));
        assert_eq!(igdb_platform_id("dreamcast"), Some(23));
    }
}
