use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::AppConfig;
use crate::consoles::{get_console, parse_rom_filename};
use crate::db::queries::{get_collection_cache, set_collection_cache};
use crate::db::Database;
use crate::metadata::libretro_thumbs::best_cached_thumbnail_urls;
use crate::models::{RemoteRom, SearchQuery, SourceHealth};
use crate::sources::RomSource;

const CACHE_TTL_SECS: i64 = 60 * 60 * 24; // 24 horas

/// Registro ligero de archivo almacenado en la caché SQLite por colección de Archive.org.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedArchiveFile {
    identifier: String,
    name: String,
    size: i64,
    crc32: Option<String>,
    md5: Option<String>,
    sha1: Option<String>,
}

/// Caché compartida en memoria para listados de colecciones Archive.org (búsquedas <5 ms).
pub type ArchiveMemoryCache = Arc<RwLock<HashMap<String, Arc<Vec<CachedArchiveFile>>>>>;

pub fn new_memory_cache() -> ArchiveMemoryCache {
    Arc::new(RwLock::new(HashMap::new()))
}

/// Fuente principal: Archive.org (API Metadata + Advanced Search + descarga directa S3).
pub struct ArchiveOrgSource {
    client: Client,
    db: Database,
    collections: std::collections::BTreeMap<String, Vec<String>>,
    mem_cache: ArchiveMemoryCache,
}

impl ArchiveOrgSource {
    pub fn new(db: Database, config: &AppConfig) -> Self {
        let client = Client::builder()
            .user_agent("ROMVault/0.2 (Linux; CachyOS)")
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self {
            client,
            db,
            collections: config.sources.archive_org_collections.clone(),
            mem_cache: new_memory_cache(),
        }
    }

    pub fn with_shared(
        client: Client,
        db: Database,
        config: &AppConfig,
        mem_cache: ArchiveMemoryCache,
    ) -> Self {
        Self {
            client,
            db,
            collections: config.sources.archive_org_collections.clone(),
            mem_cache,
        }
    }

    fn is_valid_rom_file(console: &str, name: &str, size: i64, is_private: bool) -> bool {
        if is_private || size < 4096 {
            return false;
        }
        let low = name.to_lowercase();
        // Descartar metadatos y archivos auxiliares de Archive.org
        if low.ends_with(".xml")
            || low.ends_with(".sqlite")
            || low.ends_with(".torrent")
            || low.ends_with(".txt")
            || low.ends_with(".md5")
            || low.ends_with(".sha1")
            || low.ends_with(".jpg")
            || low.ends_with(".jpeg")
            || low.ends_with(".png")
            || low.ends_with(".gif")
            || low.ends_with(".json")
            || low.ends_with(".pdf")
            || low.ends_with(".m3u")
            || low.contains("__ia_thumb")
            || low.contains("_meta.")
            || low.contains("_files.")
            || low.contains("_reviews.")
        {
            return false;
        }
        let Some(meta) = get_console(console) else {
            return low.ends_with(".zip") || low.ends_with(".7z");
        };
        meta.extensions.iter().any(|ext| low.ends_with(ext))
    }

    pub(crate) fn build_download_url(identifier: &str, file_path: &str) -> String {
        let normalized = file_path.replace('\\', "/");
        let encoded_path = normalized
            .trim_start_matches('/')
            .split('/')
            .filter(|seg| !seg.is_empty())
            .map(|seg| urlencoding::encode(seg).into_owned())
            .collect::<Vec<_>>()
            .join("/");
        format!(
            "https://archive.org/download/{}/{encoded_path}",
            urlencoding::encode(identifier.trim())
        )
    }

    fn file_to_remote(console: &str, f: CachedArchiveFile) -> RemoteRom {
        let file_name = f
            .name
            .rsplit('/')
            .next()
            .unwrap_or(&f.name)
            .to_string();
        let parsed = parse_rom_filename(&file_name);
        let (boxart_url, screenshot_url) =
            best_cached_thumbnail_urls(console, &file_name, &parsed.clean_title)
                .map(|(b, s)| (Some(b), Some(s)))
                .unwrap_or((None, None));

        RemoteRom {
            source: "archive_org".to_string(),
            source_id: f.identifier.clone(),
            console: console.to_string(),
            title: file_name.clone(),
            clean_title: parsed.clean_title,
            file_name,
            file_size: f.size,
            region: parsed.region,
            language: parsed.language,
            year: parsed.year,
            genre: None,
            download_url: Some(Self::build_download_url(&f.identifier, &f.name)),
            torrent_path: None,
            torrent_file_index: None,
            crc32: f.crc32,
            md5: f.md5,
            sha1: f.sha1,
            boxart_url,
            screenshot_url,
        }
    }

    /// Parsea la respuesta JSON de `https://archive.org/metadata/{identifier}`.
    pub(crate) fn parse_metadata_files(
        console: &str,
        identifier: &str,
        json: &Value,
    ) -> Vec<CachedArchiveFile> {
        if json.get("is_dark").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Vec::new();
        }
        let restricted = json
            .get("metadata")
            .and_then(|m| m.get("access-restricted-item"))
            .and_then(|v| v.as_str())
            == Some("true");
        if restricted {
            return Vec::new();
        }

        let Some(files) = json.get("files").and_then(|v| v.as_array()) else {
            return Vec::new();
        };

        let mut out = Vec::new();
        for f in files {
            let name = match f.get("name").and_then(|v| v.as_str()) {
                Some(n) => n.to_string(),
                None => continue,
            };
            let is_private = f.get("private").and_then(|v| v.as_str()) == Some("true")
                || f.get("private").and_then(|v| v.as_bool()) == Some(true);
            let source_tag = f.get("source").and_then(|v| v.as_str()).unwrap_or("");
            if source_tag == "metadata" {
                continue;
            }
            let size = f
                .get("size")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse::<i64>().ok())
                        .or_else(|| v.as_i64())
                })
                .unwrap_or(0);

            if !Self::is_valid_rom_file(console, &name, size, is_private) {
                continue;
            }

            out.push(CachedArchiveFile {
                identifier: identifier.to_string(),
                name,
                size,
                crc32: f.get("crc32").and_then(|v| v.as_str()).map(|s| s.to_lowercase()),
                md5: f.get("md5").and_then(|v| v.as_str()).map(|s| s.to_lowercase()),
                sha1: f.get("sha1").and_then(|v| v.as_str()).map(|s| s.to_lowercase()),
            });
        }

        out
    }

    /// Obtiene y cachea (memoria + SQLite) el listado ordenado de archivos de una colección de Archive.org.
    async fn fetch_collection_files(&self, console: &str, identifier: &str) -> Result<Arc<Vec<CachedArchiveFile>>> {
        let cache_key = format!("ia_meta:{console}:{identifier}");

        // 1. Caché RAM (<1 ms)
        if let Ok(guard) = self.mem_cache.read() {
            if let Some(hit) = guard.get(&cache_key) {
                return Ok(hit.clone());
            }
        }

        // 2. Caché SQLite persistente (TTL 24h)
        if let Ok(Some(cached_json)) = self.db.with_conn(|conn| get_collection_cache(conn, &cache_key, CACHE_TTL_SECS)) {
            if let Ok(mut files) = serde_json::from_str::<Vec<CachedArchiveFile>>(&cached_json) {
                if !files.is_empty() {
                    Self::prioritize_regions(&mut files);
                    let arc = Arc::new(files);
                    if let Ok(mut guard) = self.mem_cache.write() {
                        guard.insert(cache_key, arc.clone());
                    }
                    return Ok(arc);
                }
            }
        }

        // 3. Red HTTP/2
        let url = format!("https://archive.org/metadata/{}", urlencoding::encode(identifier));
        let resp = self.client.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Archive.org devolvió HTTP {} para '{identifier}'", resp.status()));
        }
        let json: Value = resp.json().await?;
        let mut files = Self::parse_metadata_files(console, identifier, &json);
        Self::prioritize_regions(&mut files);

        if !files.is_empty() {
            if let Ok(serialized) = serde_json::to_string(&files) {
                let _ = self.db.with_conn(|conn| set_collection_cache(conn, &cache_key, &serialized));
            }
        }

        let arc = Arc::new(files);
        if !arc.is_empty() {
            if let Ok(mut guard) = self.mem_cache.write() {
                guard.insert(cache_key, arc.clone());
            }
        }
        Ok(arc)
    }

    /// Filtra únicamente la caché en memoria RAM sin realizar peticiones de red (<2 ms).
    pub fn search_memory_cache(&self, query: &SearchQuery) -> Vec<RemoteRom> {
        let limit = query.limit.unwrap_or(60).clamp(1, 200);
        let console_filter = query
            .console
            .as_deref()
            .filter(|c| !c.is_empty() && *c != "all")
            .map(|c| c.to_lowercase());

        let snapshot: Vec<(String, Arc<Vec<CachedArchiveFile>>)> = match self.mem_cache.read() {
            Ok(guard) => guard
                .iter()
                .filter_map(|(key, val)| {
                    let rest = key.strip_prefix("ia_meta:")?;
                    let (console, _) = rest.split_once(':')?;
                    if let Some(ref fc) = console_filter {
                        if console != fc {
                            return None;
                        }
                    }
                    Some((console.to_string(), val.clone()))
                })
                .collect(),
            Err(_) => return Vec::new(),
        };

        let q_low = query.text.trim().to_lowercase();
        let q_tokens: Vec<&str> = q_low.split_whitespace().collect();

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (console, files) in snapshot {
            for f in files.iter() {
                // Pre-filtro rápido sobre f.name antes de parsear regexes y buscar portadas (400x más rápido)
                if !q_tokens.is_empty() {
                    let name_low = f.name.to_lowercase();
                    if !q_tokens.iter().all(|t| name_low.contains(t)) {
                        continue;
                    }
                }
                let remote = Self::file_to_remote(&console, f.clone());
                if !Self::matches_filters(&remote, query) {
                    continue;
                }
                let disc_tag = crate::consoles::parse_disc_info(&remote.file_name)
                    .disc_number
                    .unwrap_or(0);
                let dedup = format!("{}|{}|d{disc_tag}", console, remote.clean_title.to_lowercase());
                if seen.insert(dedup) {
                    out.push(remote);
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// Precarga en paralelo (máximo 4 colecciones simultáneas) todas las colecciones configuradas
    /// de las 10 consolas en RAM + caché SQLite y devuelve las mejores `per_console_seed` ROMs
    /// por consola para sembrar la tabla `roms`.
    pub async fn warmup_all_consoles(&self, per_console_seed: usize) -> Vec<RemoteRom> {
        let sem = Arc::new(tokio::sync::Semaphore::new(4));
        let mut tasks = Vec::new();

        for (console, idents) in &self.collections {
            for ident in idents {
                tasks.push((console.clone(), ident.clone()));
            }
        }

        let futs = tasks.into_iter().map(|(console, ident)| {
            let sem_c = sem.clone();
            async move {
                let _permit = sem_c.acquire().await.ok();
                let res = self.fetch_collection_files(&console, &ident).await;
                (console, res)
            }
        });

        let mut seeded_by_console: HashMap<String, Vec<RemoteRom>> = HashMap::new();
        let mut seen_by_console: HashMap<String, HashSet<String>> = HashMap::new();

        for (console, res) in futures_util::future::join_all(futs).await {
            let Ok(files) = res else {
                continue;
            };
            let bucket = seeded_by_console.entry(console.clone()).or_default();
            if bucket.len() >= per_console_seed {
                continue;
            }
            let seen = seen_by_console.entry(console.clone()).or_default();
            for f in files.iter() {
                if bucket.len() >= per_console_seed {
                    break;
                }
                let remote = Self::file_to_remote(&console, f.clone());
                let disc_tag = crate::consoles::parse_disc_info(&remote.file_name)
                    .disc_number
                    .unwrap_or(0);
                let key = format!("{}|d{disc_tag}", remote.clean_title.to_lowercase());
                if seen.insert(key) {
                    bucket.push(remote);
                }
            }
        }

        seeded_by_console.into_values().flatten().collect()
    }

    /// Búsqueda dinámica en `advancedsearch.php` para complementar las colecciones fijas.
    async fn dynamic_search_identifiers(&self, console: &str, text: &str, max_items: usize) -> Vec<String> {
        let console_terms = match console {
            "snes" => "(snes OR \"super nintendo\")",
            "n64" => "(n64 OR \"nintendo 64\")",
            "gba" => "(gba OR \"game boy advance\")",
            "gb" => "(\"game boy\" AND NOT color AND NOT advance)",
            "gbc" => "(\"game boy color\" OR gbc)",
            "ds" => "(nds OR \"nintendo ds\")",
            "3ds" => "(3ds OR \"nintendo 3ds\")",
            "ps1" => "(ps1 OR psx OR playstation)",
            "ps2" => "(ps2 OR \"playstation 2\")",
            "dreamcast" => "(dreamcast)",
            _ => "",
        };

        let escaped_text = text.replace('"', "").trim().to_string();
        let q = if escaped_text.is_empty() {
            format!("title:{console_terms} AND (roms OR chd OR collection) AND mediatype:software")
        } else {
            format!("({escaped_text}) AND {console_terms} AND mediatype:software")
        };

        let resp = self
            .client
            .get("https://archive.org/advancedsearch.php")
            .query(&[
                ("q", q.as_str()),
                ("fl[]", "identifier"),
                ("sort[]", "downloads desc"),
                ("rows", &max_items.to_string()),
                ("output", "json"),
            ])
            .send()
            .await;

        let Ok(resp) = resp else {
            return Vec::new();
        };
        let Ok(json) = resp.json::<Value>().await else {
            return Vec::new();
        };
        json.get("response")
            .and_then(|r| r.get("docs"))
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|doc| doc.get("identifier").and_then(|v| v.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn matches_filters(rom: &RemoteRom, query: &SearchQuery) -> bool {
        let q_low = query.text.trim().to_lowercase();
        if !q_low.is_empty() {
            let tokens: Vec<&str> = q_low.split_whitespace().collect();
            let hay = format!("{} {} {}", rom.title, rom.clean_title, rom.file_name).to_lowercase();
            if !tokens.iter().all(|t| hay.contains(t)) {
                return false;
            }
        }
        if let Some(ref reg) = query.region {
            if !reg.is_empty() && reg != "all" {
                let r_low = reg.to_lowercase();
                let matches = rom
                    .region
                    .as_deref()
                    .map(|x| x.to_lowercase().contains(&r_low))
                    .unwrap_or(false);
                if !matches {
                    return false;
                }
            }
        }
        if let Some(ref lang) = query.language {
            if !lang.is_empty() && lang != "all" {
                let l_low = lang.to_lowercase();
                let matches = rom
                    .language
                    .as_deref()
                    .map(|x| x.to_lowercase().contains(&l_low))
                    .unwrap_or(false);
                if !matches {
                    return false;
                }
            }
        }
        if let Some(year) = query.year {
            if rom.year != Some(year) {
                return false;
            }
        }
        true
    }

    fn prioritize_regions(files: &mut [CachedArchiveFile]) {
        // Priorizar versiones USA / Europe / World / Spain sobre prototipos, betas o demos
        // Precalculamos la puntuación 1 sola vez por archivo (O(N) en lugar de O(N log N) regex+allocs)
        let score = |name: &str| -> i32 {
            let low = name.to_lowercase();
            let mut s = 0;
            if low.contains("(usa)") || low.contains("(u)") || low.contains("(usa, europe)") {
                s += 100;
            } else if low.contains("(europe)") || low.contains("(e)") || low.contains("(spain)") {
                s += 90;
            } else if low.contains("(world)") || low.contains("(w)") {
                s += 85;
            } else if low.contains("(en") {
                s += 70;
            }
            if low.contains("beta") || low.contains("proto") || low.contains("demo") || low.contains("sample") {
                s -= 80;
            }
            let disc = crate::consoles::parse_disc_info(name);
            if disc.is_non_playable {
                s -= 140;
            } else if disc.disc_number == Some(1) {
                s += 15;
            } else if let Some(n) = disc.disc_number {
                s -= (n as i32).min(6);
            }
            if low.contains("aftermarket") || low.contains("(unl)") || low.contains("bios") {
                s -= 60;
            }
            if low.contains("[b") || low.contains("(rev") {
                s -= 10;
            }
            s
        };
        files.sort_by_cached_key(|f| (-score(&f.name), f.name.clone()));
    }
}

#[async_trait]
impl RomSource for ArchiveOrgSource {
    fn id(&self) -> &'static str {
        "archive_org"
    }

    fn name(&self) -> &'static str {
        "Archive.org (API S3 / Metadata)"
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<RemoteRom>> {
        let limit = query.limit.unwrap_or(40).clamp(1, 200);
        let consoles_to_search: Vec<String> = match query.console.as_deref() {
            Some(c) if !c.is_empty() && c != "all" => vec![c.to_lowercase()],
            _ => vec![
                "snes".into(),
                "n64".into(),
                "gba".into(),
                "ps1".into(),
                "ps2".into(),
                "dreamcast".into(),
                "ds".into(),
                "3ds".into(),
                "gbc".into(),
                "gb".into(),
            ],
        };

        let mut results = Vec::new();
        let mut seen = HashSet::new();
        let per_console = if consoles_to_search.len() == 1 {
            limit
        } else {
            (limit / consoles_to_search.len()).max(6)
        };

        let q_low = query.text.trim().to_lowercase();
        let q_tokens: Vec<String> = q_low.split_whitespace().map(String::from).collect();

        let futs = consoles_to_search.into_iter().map(|console| {
            let q_tokens_ref = &q_tokens;
            async move {
            let mut local_out = Vec::new();
            let mut local_seen = HashSet::new();
            let configured = self
                .collections
                .get(&console)
                .cloned()
                .unwrap_or_default();

            // 1. Buscar primero en las colecciones verificadas configuradas (cacheadas en RAM + SQLite)
            for ident in &configured {
                let Ok(files) = self.fetch_collection_files(&console, ident).await else {
                    continue;
                };
                for f in files.iter() {
                    if !q_tokens_ref.is_empty() {
                        let name_low = f.name.to_lowercase();
                        if !q_tokens_ref.iter().all(|t| name_low.contains(t.as_str())) {
                            continue;
                        }
                    }
                    let remote = Self::file_to_remote(&console, f.clone());
                    let disc_tag = crate::consoles::parse_disc_info(&remote.file_name)
                        .disc_number
                        .unwrap_or(0);
                    let dedup_key = format!("{}|{}|d{disc_tag}", console, remote.clean_title.to_lowercase());
                    if !Self::matches_filters(&remote, query) || !local_seen.insert(dedup_key) {
                        continue;
                    }
                    local_out.push(remote);
                    if local_out.len() >= per_console {
                        break;
                    }
                }
                if local_out.len() >= per_console {
                    break;
                }
            }

            // 2. Fallback dinámico en advancedsearch.php solo si hay texto o 0 resultados
            if local_out.len() < per_console && (!query.text.trim().is_empty() || local_out.is_empty()) {
                let dynamic_ids = self.dynamic_search_identifiers(&console, &query.text, 4).await;
                for ident in dynamic_ids {
                    if configured.contains(&ident) {
                        continue;
                    }
                    let Ok(files) = self.fetch_collection_files(&console, &ident).await else {
                        continue;
                    };
                    for f in files.iter() {
                        if !q_tokens_ref.is_empty() {
                            let name_low = f.name.to_lowercase();
                            if !q_tokens_ref.iter().all(|t| name_low.contains(t.as_str())) {
                                continue;
                            }
                        }
                        let remote = Self::file_to_remote(&console, f.clone());
                        let disc_tag = crate::consoles::parse_disc_info(&remote.file_name)
                            .disc_number
                            .unwrap_or(0);
                        let dedup_key = format!("{}|{}|d{disc_tag}", console, remote.clean_title.to_lowercase());
                        if !Self::matches_filters(&remote, query) || !local_seen.insert(dedup_key) {
                            continue;
                        }
                        local_out.push(remote);
                        if local_out.len() >= per_console {
                            break;
                        }
                    }
                    if local_out.len() >= per_console {
                        break;
                    }
                }
            }

            local_out
        }});

        for batch in futures_util::future::join_all(futs).await {
            for r in batch {
                let disc_tag = crate::consoles::parse_disc_info(&r.file_name)
                    .disc_number
                    .unwrap_or(0);
                let dedup_key = format!("{}|{}|d{disc_tag}", r.console, r.clean_title.to_lowercase());
                if seen.insert(dedup_key) {
                    results.push(r);
                    if results.len() >= limit {
                        return Ok(results);
                    }
                }
            }
        }

        Ok(results)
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
        let ok = self
            .client
            .get("https://archive.org/advancedsearch.php?q=snes&rows=1&output=json")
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
                "API de Archive.org operativa (descarga directa S3 activa)".to_string()
            } else {
                "No se pudo conectar con archive.org".to_string()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_metadata_archive_org_y_filtra_privados() {
        let sample = serde_json::json!({
            "files": [
                {"name": "Super Mario World (USA).zip", "size": "345678", "crc32": "b19ed489", "md5": "abc", "sha1": "def"},
                {"name": "Secret (USA).zip", "size": "345678", "private": "true"},
                {"name": "item_files.xml", "size": "12345", "source": "metadata"},
                {"name": "cover.png", "size": "50000"}
            ]
        });
        let files = ArchiveOrgSource::parse_metadata_files("snes", "test-col", &sample);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "Super Mario World (USA).zip");
        assert_eq!(files[0].crc32.as_deref(), Some("b19ed489"));
    }

    #[test]
    fn construye_url_descarga_s3_codificada() {
        let url = ArchiveOrgSource::build_download_url("roms_gba", "USA/Super Mario Advance (USA).zip");
        assert_eq!(
            url,
            "https://archive.org/download/roms_gba/USA/Super%20Mario%20Advance%20%28USA%29.zip"
        );
    }
}
