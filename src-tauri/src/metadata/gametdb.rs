//! Fuente gratuita y sin API key para portadas de Nintendo 3DS: **GameTDB** (`3dstdb.txt` + `art.gametdb.com`).
//! Cachea el índice de títulos 3DS en SQLite (`collection_cache`, TTL 30 días) y en RAM,
//! y valida con `HEAD` (`200 OK` + `image/*`) antes de devolver cualquier URL de carátula.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use reqwest::Client;

use crate::db::queries::{get_collection_cache, set_collection_cache};
use crate::db::Database;
use crate::metadata::libretro_thumbs::normalize_match_key;

const GAMETDB_3DS_TXT_URL: &str = "https://www.gametdb.com/3dstdb.txt";
const GAMETDB_CACHE_KEY: &str = "gametdb_3ds_v1";
const GAMETDB_CACHE_TTL_SECS: i64 = 60 * 60 * 24 * 30; // 30 días
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";

#[derive(Debug, Clone)]
pub struct GameTdbEntry {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct GameTdb3dsIndex {
    pub by_key: HashMap<String, Vec<GameTdbEntry>>,
    pub by_sorted_tokens: HashMap<String, Vec<GameTdbEntry>>,
    pub entries: Vec<(String, Vec<String>, GameTdbEntry)>,
}

fn global_gametdb_index() -> &'static RwLock<Option<Arc<GameTdb3dsIndex>>> {
    static IDX: OnceLock<RwLock<Option<Arc<GameTdb3dsIndex>>>> = OnceLock::new();
    IDX.get_or_init(|| RwLock::new(None))
}

fn tokenize(norm: &str) -> Vec<String> {
    norm.split_whitespace()
        .filter(|w| !w.is_empty() && !matches!(*w, "the" | "and" | "of" | "a" | "an" | "for" | "nintendo" | "3ds"))
        .map(|s| s.to_string())
        .collect()
}

fn sorted_tokens(tokens: &[String]) -> String {
    let mut t: Vec<&str> = tokens.iter().map(|s| s.as_str()).collect();
    t.sort_unstable();
    t.join(" ")
}

/// Puntuación de prioridad regional del 4º carácter del GameID de Nintendo 3DS.
fn id_region_priority(id: &str, hint: &str) -> i32 {
    let reg_ch = id.chars().nth(3).unwrap_or('A').to_ascii_uppercase();
    let low_hint = hint.to_lowercase();
    let prefer_eu = low_hint.contains("(eu)") || low_hint.contains("(europe)") || low_hint.contains("(e)");
    let prefer_jp = low_hint.contains("(jp)") || low_hint.contains("(japan)") || low_hint.contains("(j)");
    let prefer_es = low_hint.contains("(spain)") || low_hint.contains("(es)");

    let mut score = match reg_ch {
        'E' => 95,
        'P' | 'Z' | 'Y' | 'X' => 90,
        'A' | 'W' => 85,
        'S' => 84,
        'J' => 70,
        _ => 60,
    };
    if prefer_es && reg_ch == 'S' {
        score += 30;
    } else if prefer_eu && matches!(reg_ch, 'P' | 'Z' | 'Y' | 'X' | 'S') {
        score += 25;
    } else if prefer_jp && reg_ch == 'J' {
        score += 35;
    }
    score
}

/// Carpetas de región de `art.gametdb.com/3ds/coverHQ/{REG}/{ID}.jpg` ordenadas según el GameID.
pub fn candidate_regions_for_id(id: &str, hint: &str) -> Vec<&'static str> {
    let reg_ch = id.chars().nth(3).unwrap_or('A').to_ascii_uppercase();
    let low_hint = hint.to_lowercase();
    let mut regs: Vec<&'static str> = match reg_ch {
        'E' => vec!["US", "EN"],
        'S' => vec!["ES", "EN", "US"],
        'F' => vec!["FR", "EN", "US"],
        'D' => vec!["DE", "EN", "US"],
        'I' => vec!["IT", "EN", "US"],
        'P' | 'Z' | 'Y' | 'X' | 'H' => {
            if low_hint.contains("(spain)") || low_hint.contains("(es)") {
                vec!["ES", "EN", "US"]
            } else {
                vec!["EN", "US", "ES"]
            }
        }
        'J' => vec!["JA", "EN", "US"],
        'K' => vec!["KO", "JA", "EN"],
        _ => vec!["US", "EN", "ES", "JA"],
    };
    for fb in ["EN", "US", "JA"] {
        if !regs.contains(&fb) {
            regs.push(fb);
        }
    }
    regs
}

/// Construye las URLs candidatas de portada GameTDB (HQ -> M -> PNG) para un GameID.
pub fn build_cover_candidates(id: &str, hint: &str) -> Vec<String> {
    let regs = candidate_regions_for_id(id, hint);
    let mut urls = Vec::new();
    for reg in &regs {
        urls.push(format!("https://art.gametdb.com/3ds/coverHQ/{reg}/{id}.jpg"));
    }
    for reg in &regs {
        urls.push(format!("https://art.gametdb.com/3ds/coverM/{reg}/{id}.jpg"));
    }
    for reg in regs.iter().take(2) {
        urls.push(format!("https://art.gametdb.com/3ds/cover/{reg}/{id}.png"));
    }
    urls
}

impl GameTdb3dsIndex {
    pub fn parse_txt(raw: &str) -> Self {
        let mut by_key: HashMap<String, Vec<GameTdbEntry>> = HashMap::new();
        let mut by_sorted_tokens: HashMap<String, Vec<GameTdbEntry>> = HashMap::new();
        let mut entries = Vec::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("TITLES") {
                continue;
            }
            let Some((id_raw, title_raw)) = trimmed.split_once('=') else {
                continue;
            };
            let id = id_raw.trim().to_string();
            let title = title_raw.trim().to_string();
            if id.len() < 4 || id.len() > 8 || title.is_empty() {
                continue;
            }
            let key = normalize_match_key(&title);
            if key.is_empty() {
                continue;
            }
            let tokens = tokenize(&key);
            let entry = GameTdbEntry { id, title };
            by_key.entry(key.clone()).or_default().push(entry.clone());
            if !tokens.is_empty() {
                by_sorted_tokens
                    .entry(sorted_tokens(&tokens))
                    .or_default()
                    .push(entry.clone());
            }
            entries.push((key, tokens, entry));
        }

        Self {
            by_key,
            by_sorted_tokens,
            entries,
        }
    }

    /// Devuelve hasta 3 GameIDs candidatos ordenados por calidad de coincidencia y prioridad regional.
    pub fn find_matching_ids(&self, file_name: &str, clean_title: &str) -> Vec<String> {
        let hint = format!("{file_name} {clean_title}");
        let mut keys = Vec::with_capacity(2);
        let k1 = normalize_match_key(clean_title);
        if !k1.is_empty() {
            keys.push(k1);
        }
        let k2 = normalize_match_key(file_name);
        if !k2.is_empty() && !keys.contains(&k2) {
            keys.push(k2);
        }

        let pick_ids = |cands: &[GameTdbEntry]| -> Vec<String> {
            let mut sorted: Vec<&GameTdbEntry> = cands.iter().collect();
            sorted.sort_by(|a, b| id_region_priority(&b.id, &hint).cmp(&id_region_priority(&a.id, &hint)));
            let mut out = Vec::new();
            for e in sorted {
                if !out.contains(&e.id) {
                    out.push(e.id.clone());
                    if out.len() >= 3 {
                        break;
                    }
                }
            }
            out
        };

        // 1. Coincidencia exacta
        for k in &keys {
            if let Some(cands) = self.by_key.get(k) {
                return pick_ids(cands);
            }
        }

        // 2. Coincidencia exacta independiente del orden de palabras
        for k in &keys {
            let toks = tokenize(k);
            if toks.is_empty() {
                continue;
            }
            let sk = sorted_tokens(&toks);
            if let Some(cands) = self.by_sorted_tokens.get(&sk) {
                return pick_ids(cands);
            }
        }

        // 3. Coincidencia difusa por Jaccard / prefijo
        let Some(primary_key) = keys.first() else {
            return Vec::new();
        };
        let q_tokens = tokenize(primary_key);
        if q_tokens.is_empty() {
            return Vec::new();
        }
        let q_set: HashSet<&str> = q_tokens.iter().map(|s| s.as_str()).collect();

        let mut scored: Vec<(f32, i32, &str)> = Vec::new();
        for (ek, e_tokens, entry) in &self.entries {
            if e_tokens.is_empty() {
                continue;
            }
            let inter = e_tokens.iter().filter(|t| q_set.contains(t.as_str())).count();
            if inter == 0 {
                continue;
            }
            let union = q_set.len() + e_tokens.len() - inter;
            let mut score = inter as f32 / union.max(1) as f32;
            if ek.starts_with(primary_key.as_str()) && primary_key.len() >= 8 {
                score = score.max(0.84);
            } else if primary_key.starts_with(ek.as_str()) && ek.len() >= 8 {
                score = score.max(0.78);
            }

            let min_ok = (inter >= 2 && score >= 0.65)
                || (inter == 1 && q_tokens.len() == 1 && q_tokens[0].len() >= 5 && score >= 0.72);
            if !min_ok {
                continue;
            }
            scored.push((score, id_region_priority(&entry.id, &hint), entry.id.as_str()));
        }

        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.cmp(&a.1))
        });

        let mut out = Vec::new();
        for (_, _, id) in scored {
            if !out.iter().any(|x| x == id) {
                out.push(id.to_string());
                if out.len() >= 3 {
                    break;
                }
            }
        }
        out
    }
}

/// Descarga o carga desde caché SQLite/RAM el catálogo completo de GameTDB 3DS (`3dstdb.txt`).
pub async fn ensure_3ds_index(client: &Client, db: &Database) -> Option<Arc<GameTdb3dsIndex>> {
    if let Ok(guard) = global_gametdb_index().read() {
        if let Some(ref hit) = *guard {
            return Some(hit.clone());
        }
    }

    if let Ok(Some(cached_txt)) =
        db.with_conn(|c| get_collection_cache(c, GAMETDB_CACHE_KEY, GAMETDB_CACHE_TTL_SECS))
    {
        if cached_txt.len() > 1000 {
            let idx = Arc::new(GameTdb3dsIndex::parse_txt(&cached_txt));
            if !idx.entries.is_empty() {
                if let Ok(mut guard) = global_gametdb_index().write() {
                    *guard = Some(idx.clone());
                }
                return Some(idx);
            }
        }
    }

    let resp = client
        .get(GAMETDB_3DS_TXT_URL)
        .header(reqwest::header::USER_AGENT, UA)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    if body.len() < 1000 {
        return None;
    }
    let _ = db.with_conn(|c| set_collection_cache(c, GAMETDB_CACHE_KEY, &body));

    let idx = Arc::new(GameTdb3dsIndex::parse_txt(&body));
    if idx.entries.is_empty() {
        return None;
    }
    if let Ok(mut guard) = global_gametdb_index().write() {
        *guard = Some(idx.clone());
    }
    Some(idx)
}

/// Verifica con `HEAD` que una URL de imagen devuelve `200 OK` y `Content-Type: image/*`.
pub async fn verify_image_url_head(client: &Client, url: &str) -> bool {
    let Ok(resp) = client
        .head(url)
        .header(reqwest::header::USER_AGENT, UA)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    ct.starts_with("image/")
}

/// Busca una portada 3DS en GameTDB y verifica con `HEAD` que existe y es `image/*`.
pub async fn find_verified_3ds_cover(
    client: &Client,
    db: &Database,
    file_name: &str,
    clean_title: &str,
) -> Option<String> {
    let idx = ensure_3ds_index(client, db).await?;
    let ids = idx.find_matching_ids(file_name, clean_title);
    let hint = format!("{file_name} {clean_title}");

    for id in ids {
        let urls = build_cover_candidates(&id, &hint);
        // Probar los primeros 4 candidatos HQ/M en paralelo para mínima latencia
        let head_futs = urls.iter().take(4).map(|u| async move {
            if verify_image_url_head(client, u).await {
                Some(u.clone())
            } else {
                None
            }
        });
        for hit in futures_util::future::join_all(head_futs).await {
            if hit.is_some() {
                return hit;
            }
        }
        // Resto secuencialmente solo si fallaron los 4 primeros
        for u in urls.iter().skip(4) {
            if verify_image_url_head(client, u).await {
                return Some(u.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_3dstdb_y_empareja_titulos_eu_y_normalizados() {
        let sample = r#"
TITLES = https://www.gametdb.com (type: 3DS language: EN)
BBCE = BlazBlue: Continuum Shift II
BBCP = BlazBlue: Continuum Shift II
A2AE = Pokémon Ultra Sun
A2AP = Pokémon Ultra Sun
ABAP = Angler's Club: Ultimate Bass Fishing 3D
"#;
        let idx = GameTdb3dsIndex::parse_txt(sample);
        let ids_eu = idx.find_matching_ids("Pokemon Ultra Sun (EU).3ds", "Pokemon Ultra Sun");
        assert_eq!(ids_eu.first().map(|s| s.as_str()), Some("A2AP"));

        let ids_us = idx.find_matching_ids("Pokemon Ultra Sun (USA).3ds", "Pokemon Ultra Sun");
        assert_eq!(ids_us.first().map(|s| s.as_str()), Some("A2AE"));

        let ids_ang = idx.find_matching_ids(
            "Anglers Club - Ultimate Bass Fishing 3D (EU).3ds",
            "Anglers Club - Ultimate Bass Fishing 3D",
        );
        assert_eq!(ids_ang.first().map(|s| s.as_str()), Some("ABAP"));
    }

    #[test]
    fn genera_urls_coverhq_y_coverm_por_region_del_id() {
        let urls_jp = build_cover_candidates("A22J", "(Japan)");
        assert_eq!(urls_jp[0], "https://art.gametdb.com/3ds/coverHQ/JA/A22J.jpg");

        let urls_us = build_cover_candidates("A2AE", "(USA)");
        assert_eq!(urls_us[0], "https://art.gametdb.com/3ds/coverHQ/US/A2AE.jpg");
    }
}
