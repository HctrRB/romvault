use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

/// Metadatos normalizados devueltos por cualquier proveedor.
#[derive(Debug, Clone, Default)]
pub struct GameMetadata {
    pub description: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub developer: Option<String>,
    pub boxart_url: Option<String>,
    pub screenshot_url: Option<String>,
}

/// Consulta rápida a RetroAPI (`https://retroapi.konsumer.workers.dev/`) por hash o título.
pub async fn lookup_retroapi(
    client: &Client,
    base_url: &str,
    console: &str,
    hash: Option<&str>,
    title: &str,
) -> Option<GameMetadata> {
    let base = base_url.trim_end_matches('/');
    let url = if let Some(h) = hash.filter(|s| !s.is_empty()) {
        format!("{base}/api/lookup?hash={}&system={}", urlencoding::encode(h), urlencoding::encode(console))
    } else {
        format!("{base}/api/search?q={}&system={}", urlencoding::encode(title), urlencoding::encode(console))
    };

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    let item = if json.is_array() {
        json.as_array()?.first()?
    } else if let Some(arr) = json.get("results").and_then(|v| v.as_array()) {
        arr.first()?
    } else if let Some(obj) = json.get("game") {
        obj
    } else {
        &json
    };

    let description = item
        .get("description")
        .or_else(|| item.get("overview"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let year = item.get("year").and_then(|v| {
        v.as_i64()
            .map(|n| n as i32)
            .or_else(|| v.as_str().and_then(|s| s.chars().take(4).collect::<String>().parse().ok()))
    });

    let genre = item
        .get("genre")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let developer = item
        .get("developer")
        .or_else(|| item.get("publisher"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let boxart_url = item
        .get("boxart")
        .or_else(|| item.get("cover"))
        .or_else(|| item.get("image"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| s.starts_with("http"));

    let screenshot_url = item
        .get("screenshot")
        .or_else(|| item.get("snap"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| s.starts_with("http"));

    if description.is_none() && boxart_url.is_none() && year.is_none() && genre.is_none() {
        return None;
    }

    Some(GameMetadata {
        description,
        year,
        genre,
        developer,
        boxart_url,
        screenshot_url,
    })
}
