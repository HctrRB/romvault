//! Consulta gratuita y sin cuenta a la API REST de Wikipedia (ES / EN)
//! para obtener sinopsis reales de videojuegos (especialmente Dreamcast, PS2, 3DS
//! y títulos no cubiertos por OpenVGDB).

use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::metadata::libretro_thumbs::normalize_match_key;
use crate::metadata::retroapi::GameMetadata;

const USER_AGENT: &str = "ROMVault/0.4.5 (https://github.com/HctrRB/romvault)";

fn console_hint_name(console: &str) -> &'static str {
    match console {
        "snes" => "Super Nintendo",
        "n64" => "Nintendo 64",
        "gba" => "Game Boy Advance",
        "gb" => "Game Boy",
        "gbc" => "Game Boy Color",
        "ds" => "Nintendo DS",
        "ps1" => "PlayStation",
        "dreamcast" => "Dreamcast",
        "ps2" => "PlayStation 2",
        "3ds" => "Nintendo 3DS",
        _ => "video game",
    }
}

fn looks_like_video_game(text: &str) -> bool {
    let low = text.to_lowercase();
    const KEYWORDS: &[&str] = &[
        "videojuego",
        "video game",
        "videogame",
        "desarrollado por",
        "developed by",
        "publicado por",
        "published by",
        "nintendo",
        "playstation",
        "dreamcast",
        "sega",
        "capcom",
        "konami",
        "square",
        "namco",
        "atlus",
        "game boy",
        "consola",
        "console",
        "arcade",
        "rpg",
        "plataformas",
        "platformer",
        "platform game",
        "action-adventure",
        "acción-aventura",
        "fighting game",
        "juego de lucha",
        "juego de rol",
        "racing game",
        "juego de carreras",
        "shooter",
        "puzzle game",
    ];
    KEYWORDS.iter().any(|k| low.contains(k))
}

fn title_matches_page(clean_title: &str, page_title: &str) -> bool {
    let q_norm = normalize_match_key(clean_title);
    let p_norm = normalize_match_key(page_title);
    if q_norm.is_empty() || p_norm.is_empty() {
        return false;
    }
    if p_norm == q_norm || p_norm.starts_with(&q_norm) || q_norm.starts_with(&p_norm) {
        return true;
    }
    let q_tokens: Vec<&str> = q_norm
        .split_whitespace()
        .filter(|w| w.len() >= 2 && !matches!(*w, "the" | "and" | "of" | "for" | "in"))
        .collect();
    if q_tokens.is_empty() {
        return false;
    }
    let p_tokens: Vec<&str> = p_norm.split_whitespace().collect();
    let hits = q_tokens
        .iter()
        .filter(|qt| p_tokens.iter().any(|pt| pt == *qt))
        .count();
    (hits as f32 / q_tokens.len() as f32) >= 0.65
}

fn clean_extract(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 40 {
        return None;
    }
    // Recortar a un máximo elegante (~600 caracteres terminando en punto)
    if trimmed.len() <= 620 {
        return Some(trimmed.to_string());
    }
    let slice = &trimmed[..trimmed.floor_char_boundary(620)];
    if let Some(pos) = slice.rfind(". ") {
        Some(format!("{}.", &slice[..pos]))
    } else {
        Some(format!("{}…", slice.trim_end()))
    }
}

fn extract_year_from_text(text: &str) -> Option<i32> {
    for tok in text.split(|c: char| !c.is_ascii_digit()) {
        if tok.len() == 4 {
            if let Ok(y) = tok.parse::<i32>() {
                if (1980..=2025).contains(&y) {
                    return Some(y);
                }
            }
        }
    }
    None
}

async fn search_wiki_lang(
    client: &Client,
    lang: &str,
    console: &str,
    clean_title: &str,
) -> Option<GameMetadata> {
    let game_word = if lang == "es" { "videojuego" } else { "video game" };
    let queries = [
        format!("{clean_title} {} {game_word}", console_hint_name(console)),
        format!("{clean_title} {game_word}"),
    ];

    for q in queries {
        let search_url = format!(
            "https://{lang}.wikipedia.org/w/api.php?action=query&list=search&srlimit=3&utf8=1&format=json&srsearch={}",
            urlencoding::encode(&q)
        );
        let resp = match client
            .get(&search_url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let json: Value = match resp.json().await {
            Ok(v) => v,
            Err(_) => continue,
        };
        let Some(hits) = json
            .get("query")
            .and_then(|q| q.get("search"))
            .and_then(|s| s.as_array())
        else {
            continue;
        };

        for hit in hits {
            let Some(page_title) = hit.get("title").and_then(|t| t.as_str()) else {
                continue;
            };
            if !title_matches_page(clean_title, page_title) {
                continue;
            }
            let summary_url = format!(
                "https://{lang}.wikipedia.org/api/rest_v1/page/summary/{}",
                urlencoding::encode(page_title)
            );
            let sresp = match client
                .get(&summary_url)
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .timeout(Duration::from_secs(6))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                _ => continue,
            };
            let sjson: Value = match sresp.json().await {
                Ok(v) => v,
                Err(_) => continue,
            };
            if sjson.get("type").and_then(|t| t.as_str()) == Some("disambiguation") {
                continue;
            }
            let Some(extract) = sjson.get("extract").and_then(|e| e.as_str()) else {
                continue;
            };
            let desc_hint = sjson
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("");
            if !looks_like_video_game(extract) && !looks_like_video_game(desc_hint) {
                continue;
            }
            if let Some(description) = clean_extract(extract) {
                let year = extract_year_from_text(&description);
                return Some(GameMetadata {
                    description: Some(description),
                    year,
                    genre: None,
                    developer: None,
                    boxart_url: None,
                    screenshot_url: None,
                });
            }
        }
    }

    None
}

/// Consulta Wikipedia `pageimages` (EN/ES) para recuperar portada/imagen de respaldo gratuita (sin API key),
/// filtrando iconos `.svg` y devolviendo solo imágenes válidas (`jpg`/`png`/`webp`).
pub async fn lookup_wikipedia_cover(
    client: &Client,
    console: &str,
    clean_title: &str,
) -> Option<String> {
    if clean_title.trim().len() < 3 {
        return None;
    }
    let queries = [
        format!("{clean_title} {}", console_hint_name(console)),
        format!("{clean_title} video game"),
    ];
    for q in queries {
        let search_url = format!(
            "https://en.wikipedia.org/w/api.php?action=query&generator=search&gsrlimit=3&gsrsearch={}&prop=pageimages|extracts&exintro=1&explaintext=1&exchars=240&piprop=original|thumbnail&pithumbsize=500&format=json",
            urlencoding::encode(&q)
        );
        let resp = match client
            .get(&search_url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let json: Value = match resp.json().await {
            Ok(v) => v,
            Err(_) => continue,
        };
        let Some(pages) = json
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(|p| p.as_object())
        else {
            continue;
        };

        for page in pages.values() {
            let Some(page_title) = page.get("title").and_then(|t| t.as_str()) else {
                continue;
            };
            if !title_matches_page(clean_title, page_title) {
                continue;
            }
            let extract = page.get("extract").and_then(|e| e.as_str()).unwrap_or("");
            if !looks_like_video_game(extract) {
                continue;
            }
            let img_url = page
                .get("thumbnail")
                .and_then(|t| t.get("source"))
                .and_then(|s| s.as_str())
                .or_else(|| {
                    page.get("original")
                        .and_then(|o| o.get("source"))
                        .and_then(|s| s.as_str())
                });
            if let Some(url) = img_url {
                let low = url.to_lowercase();
                if low.ends_with(".svg") || low.ends_with(".svg.png") || low.contains("commons-logo") {
                    continue;
                }
                if crate::metadata::gametdb::verify_image_url_head(client, url).await {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

/// Consulta Wikipedia en el idioma preferido (`"es"` o `"en"`) con respaldo automático al otro.
pub async fn lookup_wikipedia(
    client: &Client,
    preferred_lang: &str,
    console: &str,
    clean_title: &str,
) -> Option<GameMetadata> {
    if clean_title.trim().len() < 3 {
        return None;
    }
    let langs: [&str; 2] = if preferred_lang.starts_with("en") {
        ["en", "es"]
    } else {
        ["es", "en"]
    };
    for lang in langs {
        if let Some(hit) = search_wiki_lang(client, lang, console, clean_title).await {
            return Some(hit);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_coincidencia_titulo_y_extracto_videojuego() {
        assert!(title_matches_page("Sonic Adventure", "Sonic Adventure"));
        assert!(title_matches_page("Chrono Trigger", "Chrono Trigger (video game)"));
        assert!(!title_matches_page("Sonic Adventure", "Sonic the Hedgehog (film)"));
        assert!(looks_like_video_game(
            "Sonic Adventure es un videojuego de plataformas desarrollado por Sonic Team para Dreamcast."
        ));
        assert!(!looks_like_video_game(
            "Barcelona es una ciudad española situada a orillas del mar Mediterráneo."
        ));
        assert_eq!(
            extract_year_from_text("Lanzado en 1998 para Sega Dreamcast."),
            Some(1998)
        );
    }
}
