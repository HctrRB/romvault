use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::consoles::get_console;
use crate::metadata::retroapi::GameMetadata;

/// Fallback de metadatos y portadas usando TheGamesDB API v1.
pub async fn lookup_thegamesdb(
    client: &Client,
    api_key: &str,
    console: &str,
    clean_title: &str,
) -> Option<GameMetadata> {
    if api_key.trim().is_empty() || clean_title.trim().is_empty() {
        return None;
    }
    let meta = get_console(console)?;
    let resp = client
        .get("https://api.thegamesdb.net/v1/Games/ByGameName")
        .query(&[
            ("apikey", api_key),
            ("name", clean_title),
            ("filter[platform]", &meta.thegamesdb_id.to_string()),
            ("include", "boxart"),
        ])
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    parse_thegamesdb_json(&json)
}

pub fn parse_thegamesdb_json(json: &Value) -> Option<GameMetadata> {
    let game = json.get("data")?.get("games")?.as_array()?.first()?;
    let game_id = game.get("id")?.as_i64()?.to_string();

    let description = game
        .get("overview")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let year = game
        .get("release_date")
        .and_then(|v| v.as_str())
        .and_then(|s| s.chars().take(4).collect::<String>().parse::<i32>().ok());

    let mut boxart_url = None;
    if let Some(boxart) = json.get("include").and_then(|i| i.get("boxart")) {
        let base = boxart
            .get("base_url")
            .and_then(|b| b.get("thumb").or_else(|| b.get("original")))
            .and_then(|v| v.as_str())
            .unwrap_or("https://cdn.thegamesdb.net/images/thumb/");

        if let Some(arr) = boxart.get("data").and_then(|d| d.get(&game_id)).and_then(|v| v.as_array()) {
            let front = arr
                .iter()
                .find(|img| img.get("side").and_then(|s| s.as_str()) == Some("front"))
                .or_else(|| arr.first());
            if let Some(filename) = front.and_then(|img| img.get("filename")).and_then(|f| f.as_str()) {
                boxart_url = Some(format!("{base}{filename}"));
            }
        }
    }

    Some(GameMetadata {
        description,
        year,
        genre: None,
        developer: None,
        boxart_url,
        screenshot_url: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_respuesta_thegamesdb() {
        let sample = serde_json::json!({
            "data": {
                "games": [{
                    "id": 1234,
                    "game_title": "Metroid",
                    "release_date": "1986-08-15",
                    "overview": "Explora el planeta Zebes."
                }]
            },
            "include": {
                "boxart": {
                    "base_url": {
                        "original": "https://cdn.thegamesdb.net/images/original/",
                        "thumb": "https://cdn.thegamesdb.net/images/thumb/"
                    },
                    "data": {
                        "1234": [
                            {"side": "front", "filename": "boxart/front/1234-1.jpg"}
                        ]
                    }
                }
            }
        });
        let m = parse_thegamesdb_json(&sample).unwrap();
        assert_eq!(m.year, Some(1986));
        assert_eq!(m.description.as_deref(), Some("Explora el planeta Zebes."));
        assert_eq!(
            m.boxart_url.as_deref(),
            Some("https://cdn.thegamesdb.net/images/thumb/boxart/front/1234-1.jpg")
        );
    }
}
