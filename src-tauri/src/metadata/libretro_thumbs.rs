use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use serde_json::Value;

use crate::consoles::{get_console, sanitize_libretro_name};
use crate::db::queries::{get_collection_cache, set_collection_cache};
use crate::db::Database;

const INDEX_CACHE_TTL_SECS: i64 = 60 * 60 * 24 * 30; // 30 días

/// Índice real de portadas (`Named_Boxarts`) de `libretro-thumbnails` para una consola.
#[derive(Debug, Clone)]
pub struct BoxartIndex {
    pub console: String,
    pub repo: String,
    /// Conjunto exacto de nombres PNG sin extensión para comprobar validez O(1).
    pub exact_names: HashSet<String>,
    /// Clave normalizada -> lista de nombres reales ordenados por prioridad regional.
    pub by_key: HashMap<String, Vec<String>>,
    /// Conjunto ordenado de tokens (independiente del orden de palabras) -> nombres reales.
    pub by_sorted_tokens: HashMap<String, Vec<String>>,
    /// Índice invertido token -> índices en `entries` para búsqueda difusa en O(candidatos) en vez de O(N).
    pub by_token: HashMap<String, Vec<usize>>,
    /// Lista compacta `(clave_normalizada, tokens, nombre_real, region_score_precalculado)`.
    pub entries: Vec<(String, Vec<String>, String, i32)>,
}

fn global_boxart_indices() -> &'static RwLock<HashMap<String, Arc<BoxartIndex>>> {
    static CACHE: OnceLock<RwLock<HashMap<String, Arc<BoxartIndex>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn region_score(name: &str) -> i32 {
    let low = name.to_lowercase();
    let mut s = 0;
    if low.contains("(usa)") {
        s += 100;
    } else if low.contains("(usa, europe)") {
        s += 95;
    } else if low.contains("(europe)") {
        s += 90;
    } else if low.contains("(world)") {
        s += 85;
    } else if low.contains("(spain)") {
        s += 82;
    } else if low.contains("(japan)") {
        s += 70;
    }
    if low.contains("(beta") || low.contains("(proto") || low.contains("(demo") || low.contains("(sample") {
        s -= 80;
    }
    if low.contains("(disc 1)") {
        s += 10;
    } else if low.contains("(disc 2)") || low.contains("(disc 3)") || low.contains("(disc 4)") {
        s -= 5;
    }
    if low.contains("(rev") || low.contains("(v1.") || low.contains("(v2.") {
        s -= 4;
    }
    if name.contains('[') {
        // Evitar enlaces simbólicos de libretro-thumbnails tipo `[GBC][SGB]` que devuelven text/plain en raw.githubusercontent
        s -= 40;
    }
    s
}

/// Elimina tildes y diacríticos latinos frecuentes (`Pokémon` -> `Pokemon`, `Ōkami` -> `Okami`).
pub fn strip_latin_diacritics(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'ā' => 'a',
            'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' | 'Ā' => 'A',
            'é' | 'è' | 'ë' | 'ê' | 'ē' => 'e',
            'É' | 'È' | 'Ë' | 'Ê' | 'Ē' => 'E',
            'í' | 'ì' | 'ï' | 'î' | 'ī' => 'i',
            'Í' | 'Ì' | 'Ï' | 'Î' | 'Ī' => 'I',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' | 'ō' => 'o',
            'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' | 'Ø' | 'Ō' => 'O',
            'ú' | 'ù' | 'ü' | 'û' | 'ū' => 'u',
            'Ú' | 'Ù' | 'Ü' | 'Û' | 'Ū' => 'U',
            'ñ' => 'n',
            'Ñ' => 'N',
            'ç' => 'c',
            'Ç' => 'C',
            'ý' | 'ÿ' => 'y',
            'Ý' | 'Ÿ' => 'Y',
            other => other,
        };
        out.push(mapped);
    }
    out
}

/// Normaliza un título o nombre de archivo para emparejamiento robusto:
/// elimina diacríticos, tags `(...)`, `[...]`, corchetes/paréntesis truncados sin cerrar,
/// versiones `v1.001`/`v0.2.2`/`Rev 1`, prefijos numéricos `6108 - `,
/// mueve artículos finales (`Title, The` -> `The Title`) y deja solo alfanuméricos en minúscula.
pub fn normalize_match_key(raw: &str) -> String {
    static RE_PARENS: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKETS: OnceLock<Regex> = OnceLock::new();
    static RE_VERSION: OnceLock<Regex> = OnceLock::new();
    static RE_DISC: OnceLock<Regex> = OnceLock::new();
    static RE_PREFIX_NUM: OnceLock<Regex> = OnceLock::new();
    static RE_EXT: OnceLock<Regex> = OnceLock::new();

    let re_ext = RE_EXT.get_or_init(|| {
        Regex::new(r"(?i)\.(sfc|smc|z64|n64|v64|gba|gb|gbc|nds|3ds|cci|cia|chd|iso|cdi|gdi|pbp|cue|bin|zip|7z|png)$")
            .expect("regex ext válida")
    });
    let re_parens = RE_PARENS.get_or_init(|| Regex::new(r"\([^)]*\)").expect("regex parens válida"));
    let re_brackets = RE_BRACKETS.get_or_init(|| Regex::new(r"\[[^\]]*\]").expect("regex brackets válida"));
    let re_version = RE_VERSION.get_or_init(|| {
        Regex::new(r"(?i)\b(?:v\d+(?:\.\d+)+\w*|rev\s*[a-z0-9]+)\b").expect("regex version válida")
    });
    let re_disc = RE_DISC.get_or_init(|| {
        Regex::new(r"(?i)\b(?:disc|disk|cd)\s*\d+\b").expect("regex disc válida")
    });
    let re_prefix_num = RE_PREFIX_NUM.get_or_init(|| {
        Regex::new(r"(?i)^(?:\d{4,5}\s*-\s*|[234]\s*in\s*1\s*-\s*)").expect("regex prefix válida")
    });

    let mut s = strip_latin_diacritics(raw.rsplit('/').next().unwrap_or(raw));
    s = re_ext.replace(&s, "").to_string();
    s = re_prefix_num.replace(&s, "").to_string();
    s = s
        .replace("_apfix", " ")
        .replace("(EU)", "(Europe)")
        .replace("(US)", "(USA)")
        .replace("(JP)", "(Japan)")
        .replace('\'', "")
        .replace('’', "");
    // Eliminar paréntesis o corchetes abiertos truncados al final (ej. "007: Tomorrow (Clon", "1080 [E")
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let (Some(open_idx), None) = (s.rfind(open), s.rfind(close)) {
            s.truncate(open_idx);
        } else if let (Some(open_idx), Some(close_idx)) = (s.rfind(open), s.rfind(close)) {
            if open_idx > close_idx {
                s.truncate(open_idx);
            }
        }
    }
    s = re_parens.replace_all(&s, " ").to_string();
    s = re_brackets.replace_all(&s, " ").to_string();
    s = re_version.replace_all(&s, " ").to_string();
    s = re_disc.replace_all(&s, " ").to_string();
    s = s.replace('_', " ").replace('&', " and ");

    // Normalizar artículos invertidos: "Legend of Zelda, The - Ocarina" -> "The Legend of Zelda - Ocarina"
    for art in [", The", ", An", ", A", ", the", ", an", ", a"] {
        if let Some(pos) = s.find(art) {
            let after = &s[pos + art.len()..];
            if after.is_empty() || after.starts_with(" -") || after.starts_with(':') {
                let prefix = s[..pos].trim();
                let article = art.trim_start_matches(", ").trim();
                s = format!("{article} {prefix}{after}");
                break;
            }
        }
    }

    let cleaned: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let mut tokens: Vec<String> = Vec::new();
    for raw_tok in cleaned.split_whitespace() {
        // Unificar posesivos rotos por espacio (`a bug s life` -> `a bugs life`, `conker s` -> `conkers`)
        if raw_tok == "s" {
            if let Some(prev) = tokens.last_mut() {
                if prev.len() >= 2 && prev.chars().all(|c| c.is_ascii_alphabetic()) {
                    prev.push('s');
                    continue;
                }
            }
        }
        let mapped = match raw_tok {
            "ii" => "2",
            "iii" => "3",
            "iv" => "4",
            "vi" => "6",
            "vii" => "7",
            "viii" => "8",
            "ix" => "9",
            other => other,
        };
        tokens.push(mapped.to_string());
    }
    // Quitar sufijos basura de formato al final (`iso`, `rom`, `chd`)
    while matches!(tokens.last().map(String::as_str), Some("iso" | "rom" | "chd")) && tokens.len() > 1 {
        tokens.pop();
    }
    // Normalizar `55 en 1` -> `55 in 1`
    for i in 1..tokens.len().saturating_sub(1) {
        if tokens[i] == "en"
            && tokens[i - 1].chars().all(|c| c.is_ascii_digit())
            && tokens[i + 1].chars().all(|c| c.is_ascii_digit())
        {
            tokens[i] = "in".to_string();
        }
    }
    // Unificar ediciones multi-idioma de Pokémon (`Version Rouge`, `Versione Rossa`, `Edicion Oro`, `Red Version` -> `pokemon red` / `pokemon gold`)
    if tokens.first().map(String::as_str) == Some("pokemon") {
        let mut pk: Vec<String> = Vec::with_capacity(tokens.len());
        for tok in tokens {
            match tok.as_str() {
                "version" | "versione" | "edicion" | "edition" | "ausgabe" => continue,
                "rouge" | "rossa" | "roja" | "rojo" | "rot" | "rote" => pk.push("red".into()),
                "bleue" | "blu" | "azul" | "blau" | "blaue" => pk.push("blue".into()),
                "jaune" | "gialla" | "amarilla" | "amarillo" | "gelb" | "gelbe" => pk.push("yellow".into()),
                "or" | "oro" | "goldene" => pk.push("gold".into()),
                "argent" | "argento" | "plata" | "silber" | "silberne" => pk.push("silver".into()),
                "cristal" | "cristallo" | "kristall" => pk.push("crystal".into()),
                "rubis" | "rubino" | "rubi" => pk.push("ruby".into()),
                "saphir" | "zaffiro" | "zafiro" => pk.push("sapphire".into()),
                "emeraude" | "smeraldo" | "esmeralda" | "smaragd" => pk.push("emerald".into()),
                "diamant" | "diamante" => pk.push("diamond".into()),
                "perle" | "perla" => pk.push("pearl".into()),
                "platine" | "platino" | "platin" => pk.push("platinum".into()),
                "noir" | "nero" | "negra" | "schwarze" => pk.push("black".into()),
                "blanc" | "bianco" | "blanca" | "weisse" => pk.push("white".into()),
                _ => pk.push(tok),
            }
        }
        tokens = pk;
    }
    tokens.join(" ")
}

/// Detecta si un título 3DS corresponde a un juego de Virtual Console (GB/GBC/GBA/SNES)
/// para buscar también su portada oficial en el índice de la consola original.
pub fn detect_vc_original_console(file_name: &str) -> Option<&'static str> {
    let low = file_name.to_lowercase();
    if !low.contains("virtual console") {
        return None;
    }
    if low.contains("(gbc)") {
        Some("gbc")
    } else if low.contains("(gb)") {
        Some("gb")
    } else if low.contains("(gba)") {
        Some("gba")
    } else if low.contains("(snes)") {
        Some("snes")
    } else {
        None
    }
}

/// Comprueba `Named_Titles` y `Named_Snaps` en `libretro-thumbnails` como respaldo cuando falta `Named_Boxarts`.
pub async fn find_libretro_title_or_snap_fallback(
    client: &Client,
    console: &str,
    file_name: &str,
    clean_title: &str,
) -> Option<String> {
    let meta = get_console(console)?;
    let base = format!(
        "https://raw.githubusercontent.com/libretro-thumbnails/{}/master",
        meta.libretro_repo
    );
    let mut stems = vec![normalize_static_stem(file_name, clean_title)];
    for suf in ["(USA)", "(Europe)", "(Japan)", "(World)"] {
        let s = format!("{clean_title} {suf}");
        if !stems.contains(&s) {
            stems.push(s);
        }
    }
    for folder in ["Named_Titles", "Named_Snaps"] {
        for stem in &stems {
            let sanitized = sanitize_libretro_name(stem);
            let encoded = urlencoding::encode(&sanitized);
            let url = format!("{base}/{folder}/{encoded}.png");
            if crate::metadata::gametdb::verify_image_url_head(client, &url).await {
                return Some(url);
            }
        }
    }
    None
}

fn sorted_tokens_key(tokens: &[String]) -> String {
    let mut t: Vec<&str> = tokens.iter().map(|s| s.as_str()).collect();
    t.sort_unstable();
    t.join(" ")
}

fn tokenize_key(norm_key: &str) -> Vec<String> {
    norm_key
        .split_whitespace()
        .filter(|w| !w.is_empty() && !matches!(*w, "the" | "and" | "of" | "a" | "an"))
        .map(|s| s.to_string())
        .collect()
}

impl BoxartIndex {
    pub fn from_names(console: &str, repo: &str, mut names: Vec<String>) -> Self {
        names.sort_by_cached_key(|n| (-region_score(n), n.clone()));
        let mut exact_names = HashSet::with_capacity(names.len());
        let mut by_key: HashMap<String, Vec<String>> = HashMap::with_capacity(names.len());
        let mut by_sorted_tokens: HashMap<String, Vec<String>> = HashMap::with_capacity(names.len());
        let mut by_token: HashMap<String, Vec<usize>> = HashMap::with_capacity(names.len());
        let mut entries = Vec::with_capacity(names.len());

        for name in names {
            exact_names.insert(name.clone());
            let key = normalize_match_key(&name);
            if key.is_empty() {
                continue;
            }
            let tokens = tokenize_key(&key);
            let rscore = region_score(&name);
            by_key.entry(key.clone()).or_default().push(name.clone());
            if !tokens.is_empty() {
                let sk = sorted_tokens_key(&tokens);
                by_sorted_tokens.entry(sk).or_default().push(name.clone());
            }
            let entry_idx = entries.len();
            for tok in &tokens {
                let list = by_token.entry(tok.clone()).or_default();
                if list.last().copied() != Some(entry_idx) {
                    list.push(entry_idx);
                }
            }
            entries.push((key, tokens, name, rscore));
        }

        Self {
            console: console.to_string(),
            repo: repo.to_string(),
            exact_names,
            by_key,
            by_sorted_tokens,
            by_token,
            entries,
        }
    }

    /// Comprueba si una URL `raw.githubusercontent.com/libretro-thumbnails/.../Named_Boxarts/...` apunta a un archivo real.
    pub fn url_exists(&self, url: &str) -> bool {
        let Some(after) = url.split("/Named_Boxarts/").nth(1) else {
            return true; // URL de otro origen (Vimm, WowROMs, OpenVGDB, IGDB, etc.)
        };
        let encoded_name = after.split('?').next().unwrap_or(after);
        let decoded = urlencoding::decode(encoded_name)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| encoded_name.to_string());
        let stem = decoded.strip_suffix(".png").unwrap_or(&decoded);
        self.exact_names.contains(stem)
    }

    fn pick_best_region<'a>(&self, candidates: &'a [String], hint: &str) -> Option<&'a str> {
        let low_hint = hint.to_lowercase();
        let prefer_eu = low_hint.contains("(eu)") || low_hint.contains("(europe)") || low_hint.contains("(e)");
        let prefer_jp = low_hint.contains("(jp)") || low_hint.contains("(japan)") || low_hint.contains("(j)");
        let prefer_es = low_hint.contains("(spain)") || low_hint.contains("(es)");

        let disc_hint = if low_hint.contains("disc 1") {
            Some("disc 1")
        } else if low_hint.contains("disc 2") {
            Some("disc 2")
        } else {
            None
        };

        candidates
            .iter()
            .max_by_key(|c| {
                let lc = c.to_lowercase();
                let mut sc = region_score(c);
                if prefer_es && lc.contains("spain") {
                    sc += 35;
                } else if prefer_eu && lc.contains("europe") {
                    sc += 25;
                } else if prefer_jp && lc.contains("japan") {
                    sc += 35;
                }
                if let Some(d) = disc_hint {
                    if lc.contains(d) {
                        sc += 20;
                    }
                }
                sc
            })
            .map(|s| s.as_str())
    }

    /// Encuentra el nombre real exacto en `Named_Boxarts` para un título/nombre de archivo dado.
    pub fn find_best_match(&self, file_name: &str, clean_title: &str) -> Option<String> {
        let hint = format!("{file_name} {clean_title}");
        let mut keys_to_try = Vec::with_capacity(2);
        let k1 = normalize_match_key(clean_title);
        if !k1.is_empty() {
            keys_to_try.push(k1);
        }
        let k2 = normalize_match_key(file_name);
        if !k2.is_empty() && !keys_to_try.contains(&k2) {
            keys_to_try.push(k2);
        }

        // 1. Coincidencia exacta por clave normalizada
        for k in &keys_to_try {
            if let Some(cands) = self.by_key.get(k) {
                if let Some(best) = self.pick_best_region(cands, &hint) {
                    return Some(best.to_string());
                }
            }
        }

        // 2. Coincidencia exacta independiente del orden de palabras (ej: "007 - GoldenEye" <-> "GoldenEye 007")
        for k in &keys_to_try {
            let tokens = tokenize_key(k);
            if tokens.is_empty() {
                continue;
            }
            let sk = sorted_tokens_key(&tokens);
            if let Some(cands) = self.by_sorted_tokens.get(&sk) {
                if let Some(best) = self.pick_best_region(cands, &hint) {
                    return Some(best.to_string());
                }
            }
        }

        // 3. Coincidencia difusa por Jaccard / prefijo acelerada con índice invertido de tokens
        let primary_key = keys_to_try.first()?;
        let q_tokens = tokenize_key(primary_key);
        if q_tokens.is_empty() {
            return None;
        }
        let q_set: HashSet<&str> = q_tokens.iter().map(|s| s.as_str()).collect();

        // Acumular únicamente candidatos que comparten al menos 1 token con la consulta (50-100x más rápido)
        let mut candidate_hits: HashMap<usize, usize> = HashMap::new();
        for tok in &q_set {
            if let Some(indices) = self.by_token.get(*tok) {
                for &idx in indices {
                    *candidate_hits.entry(idx).or_insert(0) += 1;
                }
            }
        }

        let mut best_entry: Option<(&str, f32, i32)> = None;
        for (idx, inter) in candidate_hits {
            let (ek, e_tokens, ename, rscore) = &self.entries[idx];
            if e_tokens.is_empty() {
                continue;
            }
            let union = q_set.len() + e_tokens.len() - inter;
            let mut score = inter as f32 / union.max(1) as f32;

            // Bonus para títulos truncados (ej. "007 tomorrow never dies")
            if ek.starts_with(primary_key.as_str()) && primary_key.len() >= 10 {
                score = score.max(0.82);
            } else if primary_key.starts_with(ek.as_str()) && ek.len() >= 8 {
                score = score.max(0.76);
            }

            let min_ok = (inter >= 2 && score >= 0.66)
                || (inter == 1 && q_tokens.len() == 1 && q_tokens[0].len() >= 5 && score >= 0.72);
            if !min_ok {
                continue;
            }

            let rscore = *rscore;
            let is_better = match best_entry {
                None => true,
                Some((_, bs, br)) => score > bs + 0.01 || ((score - bs).abs() <= 0.01 && rscore > br),
            };
            if is_better {
                best_entry = Some((ename.as_str(), score, rscore));
            }
        }

        best_entry.map(|(n, _, _)| n.to_string())
    }

    pub fn urls_for_name(&self, exact_name: &str) -> (String, String) {
        let encoded = urlencoding::encode(exact_name);
        let base = format!("https://raw.githubusercontent.com/libretro-thumbnails/{}/master", self.repo);
        (
            format!("{base}/Named_Boxarts/{encoded}.png"),
            format!("{base}/Named_Snaps/{encoded}.png"),
        )
    }
}

/// Descarga (o carga desde SQLite/RAM) el índice real de `Named_Boxarts` de una consola.
pub async fn ensure_console_index(
    client: &Client,
    db: &Database,
    console: &str,
) -> Option<Arc<BoxartIndex>> {
    let meta = get_console(console)?;

    // 1. RAM (<0.05 ms)
    if let Ok(guard) = global_boxart_indices().read() {
        if let Some(hit) = guard.get(console) {
            return Some(hit.clone());
        }
    }

    let cache_key = format!("libretro_boxarts_v1:{console}");

    // 2. Caché persistente SQLite (TTL 30 días)
    if let Ok(Some(json_str)) = db.with_conn(|c| get_collection_cache(c, &cache_key, INDEX_CACHE_TTL_SECS)) {
        if let Ok(names) = serde_json::from_str::<Vec<String>>(&json_str) {
            if !names.is_empty() {
                let idx = Arc::new(BoxartIndex::from_names(console, meta.libretro_repo, names));
                if let Ok(mut guard) = global_boxart_indices().write() {
                    guard.insert(console.to_string(), idx.clone());
                }
                return Some(idx);
            }
        }
    }

    // 3. GitHub Trees API -> subárbol exacto de Named_Boxarts (nunca truncado)
    let root_url = format!(
        "https://api.github.com/repos/libretro-thumbnails/{}/git/trees/master",
        meta.libretro_repo
    );
    let root_resp = client
        .get(&root_url)
        .header(reqwest::header::USER_AGENT, "ROMVault/0.4 (Linux; CachyOS)")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !root_resp.status().is_success() {
        tracing::warn!("GitHub tree root HTTP {} para {}", root_resp.status(), meta.libretro_repo);
        return None;
    }
    let root_json: Value = root_resp.json().await.ok()?;
    let boxarts_sha = root_json
        .get("tree")?
        .as_array()?
        .iter()
        .find(|e| e.get("path").and_then(|p| p.as_str()) == Some("Named_Boxarts"))
        .and_then(|e| e.get("sha").and_then(|s| s.as_str()))?;

    let tree_url = format!(
        "https://api.github.com/repos/libretro-thumbnails/{}/git/trees/{boxarts_sha}",
        meta.libretro_repo
    );
    let tree_resp = client
        .get(&tree_url)
        .header(reqwest::header::USER_AGENT, "ROMVault/0.4 (Linux; CachyOS)")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .ok()?;
    if !tree_resp.status().is_success() {
        return None;
    }
    let tree_json: Value = tree_resp.json().await.ok()?;
    let names: Vec<String> = tree_json
        .get("tree")?
        .as_array()?
        .iter()
        .filter_map(|e| {
            let p = e.get("path")?.as_str()?;
            p.strip_suffix(".png").map(|s| s.to_string())
        })
        .collect();

    if names.is_empty() {
        return None;
    }

    if let Ok(serialized) = serde_json::to_string(&names) {
        let _ = db.with_conn(|c| set_collection_cache(c, &cache_key, &serialized));
    }

    let idx = Arc::new(BoxartIndex::from_names(console, meta.libretro_repo, names));
    if let Ok(mut guard) = global_boxart_indices().write() {
        guard.insert(console.to_string(), idx.clone());
    }
    Some(idx)
}

/// Si el índice de esa consola ya está en RAM, devuelve la URL exacta verificada (O(1) sin red).
/// Si todavía no está cargado, devuelve la mejor estimación normalizada.
pub fn best_cached_thumbnail_urls(
    console: &str,
    file_name: &str,
    clean_title: &str,
) -> Option<(String, String)> {
    if let Ok(guard) = global_boxart_indices().read() {
        if let Some(idx) = guard.get(console) {
            if let Some(matched) = idx.find_best_match(file_name, clean_title) {
                return Some(idx.urls_for_name(&matched));
            }
        }
    }
    let normalized = normalize_static_stem(file_name, clean_title);
    build_thumbnail_urls(console, &normalized)
}

/// Limpia abreviaturas frecuentes de Archive.org / TOSEC / 3DS antes de construir una URL estimada.
pub fn normalize_static_stem(file_name: &str, clean_title: &str) -> String {
    static RE_VER: OnceLock<Regex> = OnceLock::new();
    static RE_BRK: OnceLock<Regex> = OnceLock::new();
    let re_ver = RE_VER.get_or_init(|| Regex::new(r"(?i)\s+v\d+\.\d+\w*").expect("regex ver válida"));
    let re_brk = RE_BRK.get_or_init(|| Regex::new(r"\[[^\]]*\]").expect("regex brk válida"));

    let stem = match file_name.rsplit_once('.') {
        Some((s, ext)) if ext.len() <= 5 && !ext.contains(' ') => s,
        _ => file_name,
    };
    let mut cleaned = re_brk.replace_all(stem, "").to_string();
    cleaned = re_ver.replace_all(&cleaned, "").to_string();
    cleaned = cleaned
        .replace("_apfix", "")
        .replace("(mGBA)", "")
        .replace("(SCZ)", "")
        .replace("(EU)", "(Europe)")
        .replace("(US)", "(USA)")
        .replace("(JP)", "(Japan)")
        .replace("(U)", "(USA)")
        .replace("(E)", "(Europe)")
        .replace("(J)", "(Japan)")
        .replace("(W)", "(World)")
        .replace("(S)", "(Spain)")
        .replace("(UE)", "(USA, Europe)");
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if !trimmed.contains('(') && !clean_title.is_empty() {
        format!("{clean_title} (USA)")
    } else {
        trimmed
    }
}

/// Construye URLs directas de `libretro-thumbnails` (gratuito y sin API key).
pub fn build_thumbnail_urls(console: &str, name_without_ext: &str) -> Option<(String, String)> {
    let meta = get_console(console)?;
    let sanitized = sanitize_libretro_name(name_without_ext);
    let encoded = urlencoding::encode(&sanitized);
    let base = format!(
        "https://raw.githubusercontent.com/libretro-thumbnails/{}/master",
        meta.libretro_repo
    );
    Some((
        format!("{base}/Named_Boxarts/{encoded}.png"),
        format!("{base}/Named_Snaps/{encoded}.png"),
    ))
}

/// Busca una portada válida probando primero el índice real (si está en RAM) y luego variantes `HEAD` en paralelo.
pub async fn find_working_boxart(
    client: &Client,
    console: &str,
    full_name_without_ext: &str,
    clean_title: &str,
) -> (Option<String>, Option<String>) {
    if let Ok(guard) = global_boxart_indices().read() {
        if let Some(idx) = guard.get(console) {
            if let Some(matched) = idx.find_best_match(full_name_without_ext, clean_title) {
                let (b, s) = idx.urls_for_name(&matched);
                return (Some(b), Some(s));
            }
        }
    }

    let mut candidates = vec![full_name_without_ext.to_string()];
    let normalized = normalize_static_stem(full_name_without_ext, clean_title);
    if normalized != full_name_without_ext {
        candidates.push(normalized);
    }
    for suffix in ["(USA)", "(Europe)", "(USA, Europe)", "(World)", "(Japan)"] {
        let c = format!("{clean_title} {suffix}");
        if !candidates.contains(&c) {
            candidates.push(c);
        }
    }

    let checks = candidates
        .into_iter()
        .take(6)
        .filter_map(|cand| build_thumbnail_urls(console, &cand));
    let futs = checks.map(|(box_url, snap_url)| async move {
        let ok = client
            .head(&box_url)
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if ok {
            let snap_ok = client
                .head(&snap_url)
                .timeout(Duration::from_secs(3))
                .send()
                .await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            Some((box_url, if snap_ok { Some(snap_url) } else { None }))
        } else {
            None
        }
    });

    for result in futures_util::future::join_all(futs).await {
        if let Some((b, s)) = result {
            return (Some(b), s);
        }
    }

    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empareja_tosec_3ds_orden_palabras_y_truncados() {
        let dc_idx = BoxartIndex::from_names(
            "dreamcast",
            "Sega_-_Dreamcast",
            vec![
                "D2 (USA) (Disc 1)".into(),
                "D2 (USA) (Disc 2)".into(),
                "BANG! - Gunship Elite (USA)".into(),
            ],
        );
        assert_eq!(
            dc_idx.find_best_match("D2 v1.000 (2000)(Sega)(US)(Disc 1 of 4)[!][10S].zip", "D2 v1.000"),
            Some("D2 (USA) (Disc 1)".into())
        );
        assert_eq!(
            dc_idx.find_best_match("BANG! - Gunship Elite v1.003 (2000)(Red Storm)(US)[!].zip", "BANG! - Gunship Elite v1.003"),
            Some("BANG! - Gunship Elite (USA)".into())
        );

        let n64_idx = BoxartIndex::from_names(
            "n64",
            "Nintendo_-_Nintendo_64",
            vec![
                "GoldenEye 007 (USA)".into(),
                "Super Mario 64 (USA)".into(),
                "Legend of Zelda, The - Ocarina of Time (USA)".into(),
            ],
        );
        assert_eq!(
            n64_idx.find_best_match("007 - GoldenEye.v64", "007 - GoldenEye"),
            Some("GoldenEye 007 (USA)".into())
        );
        assert_eq!(
            n64_idx.find_best_match("The Legend of Zelda - Ocarina of Time (U).z64", "The Legend of Zelda - Ocarina of Time"),
            Some("Legend of Zelda, The - Ocarina of Time (USA)".into())
        );

        let ps1_idx = BoxartIndex::from_names(
            "ps1",
            "Sony_-_PlayStation",
            vec!["007 - Tomorrow Never Dies (USA)".into()],
        );
        assert_eq!(
            ps1_idx.find_best_match("007: Tomorrow Never Dies (Clon (USA).zip", "007: Tomorrow Never Dies (Clon"),
            Some("007 - Tomorrow Never Dies (USA)".into())
        );
    }

    #[test]
    fn detecta_urls_inexistentes_en_indice() {
        let idx = BoxartIndex::from_names(
            "3ds",
            "Nintendo_-_Nintendo_3DS",
            vec!["Batman - Arkham Origins Blackgate (Europe) (En,Fr,De,Es,It)".into()],
        );
        assert!(!idx.url_exists("https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Nintendo_3DS/master/Named_Boxarts/Batman%20-%20Arkham%20Origins%20Blackgate%20%28EU%29.png"));
        assert!(idx.url_exists("https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Nintendo_3DS/master/Named_Boxarts/Batman%20-%20Arkham%20Origins%20Blackgate%20%28Europe%29%20%28En%2CFr%2CDe%2CEs%2CIt%29.png"));
        assert!(idx.url_exists("https://dl.vimm.net/image.php?type=box&id=123"));
    }
}
