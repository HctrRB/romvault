use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use uuid::Uuid;

use crate::consoles::parse_disc_info;
use crate::metadata::libretro_thumbs::{normalize_match_key, strip_latin_diacritics};
use crate::models::{
    DiscOption, DownloadTask, LanguageOption, LibraryStats, PagedRomResults, RegionVariant,
    RemoteRom, RomEntry, SearchQuery,
};
use crate::sources::ranking::{friendly_source_name, SourceSpeedTracker};

/// Calcula la clave canónica de agrupación para un juego a partir de su título limpio.
/// Unifica artículos iniciales (`The 7th Saga` == `7th Saga`), posesivos (`A Bug s Life` == `A Bug's Life`),
/// palabras compuestas (`Air Force Delta` == `AirForce Delta`, `Fire Red` == `FireRed`),
/// sufijos basura (`ISO`, `ROM`, `v1.003`) y ediciones multi-idioma de Pokémon.
pub fn compute_game_key(clean_title: &str) -> String {
    let mut key = normalize_match_key(clean_title);
    if key.is_empty() {
        return clean_title.trim().to_lowercase();
    }
    // Equivalencias exactas conocidas entre catálogos (Vimm / Archive / WowROMs / FC2)
    key = match key.as_str() {
        "1080 teneighty snowboarding" => "1080 snowboarding".to_string(),
        "paper mario 64" => "paper mario".to_string(),
        "us shenmue" => "shenmue".to_string(),
        _ => key,
    };
    // Eliminar artículo inicial para evitar `the 7th saga` vs `7th saga`
    let without_art = key
        .strip_prefix("the ")
        .or_else(|| key.strip_prefix("a "))
        .or_else(|| key.strip_prefix("an "))
        .unwrap_or(&key);
    // Compactar espacios para fusionar palabras compuestas (`air force delta` == `airforce delta`)
    let compact: String = without_art
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if compact.len() >= 4 {
        compact
    } else {
        without_art.to_string()
    }
}

fn effective_game_key(rom: &RomEntry) -> String {
    if !rom.game_key.trim().is_empty() {
        rom.game_key.clone()
    } else {
        compute_game_key(&rom.clean_title)
    }
}

fn canonical_region(region: Option<&str>) -> String {
    match region.map(str::trim) {
        Some(r) if !r.is_empty() => r.to_string(),
        _ => "Global".to_string(),
    }
}

fn region_priority(region: &str) -> i32 {
    let low = region.to_lowercase();
    if low == "spain" || low.contains("spain") {
        100
    } else if low == "europe" {
        92
    } else if low == "usa, europe" || low == "europe, usa" {
        88
    } else if low.contains("europe") {
        85
    } else if low == "usa" {
        80
    } else if low == "world" {
        70
    } else if low == "japan" {
        50
    } else if low == "global" {
        40
    } else {
        20
    }
}

/// Lee un valor de `settings_kv`.
pub fn get_setting_kv(conn: &Connection, key: &str) -> Result<Option<String>> {
    let val = conn
        .query_row(
            "SELECT value FROM settings_kv WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(val)
}

/// Guarda o actualiza un valor en `settings_kv`.
pub fn set_setting_kv(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings_kv (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Rellena `game_key` en todas las filas existentes que aún no lo tienen.
pub fn backfill_game_keys(conn: &mut Connection) -> Result<usize> {
    let rows: Vec<(String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, clean_title FROM roms WHERE game_key IS NULL OR game_key = ''",
        )?;
        let iter = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        iter.collect::<rusqlite::Result<Vec<_>>>()?
    };
    if rows.is_empty() {
        return Ok(0);
    }

    let tx = conn.transaction()?;
    let count = rows.len();
    {
        let mut update = tx.prepare_cached("UPDATE roms SET game_key = ?2 WHERE id = ?1")?;
        for (id, clean_title) in rows {
            let key = compute_game_key(&clean_title);
            update.execute(params![id, key])?;
        }
    }
    tx.commit()?;
    Ok(count)
}

/// Limpia títulos truncados/sucios heredados (`v1.003`, `ISO`, `[E`, `(Clon`),
/// purga filas remotas no descargadas ni favoritas de colecciones deprecadas/basura
/// (`MySnesRoms`, `DreamcastSelfBoot`, `nds_apfix`, `3ds-cia-undatted-encrypted`, `Chd`, `Dc ...`)
/// y recalcula `game_key` en toda la tabla para fusionar todos los duplicados existentes.
pub fn recompute_all_game_keys(conn: &mut Connection) -> Result<usize> {
    use regex::Regex;
    use std::sync::OnceLock;

    static RE_VER: OnceLock<Regex> = OnceLock::new();
    static RE_TRAIL_FMT: OnceLock<Regex> = OnceLock::new();
    let re_ver = RE_VER.get_or_init(|| {
        Regex::new(r"(?i)\s+\b(?:v\d+(?:\.\d+)+\w*|rev\s*[a-z0-9]+)\b").unwrap()
    });
    let re_trail_fmt = RE_TRAIL_FMT.get_or_init(|| {
        Regex::new(r"(?i)\s+\b(?:ISO|ROM)\b$").unwrap()
    });

    // 1. Purgar filas remotas (NO locales y NO favoritas) de colecciones rotas/deprecadas y romsets basura
    let purged = conn.execute(
        "DELETE FROM roms
         WHERE (local_path IS NULL OR local_path = '')
           AND is_favorite = 0
           AND (
               source_id IN ('DreamcastSelfBoot', 'nds_apfix', '3ds-cia-undatted-encrypted', 'MySnesRoms')
               OR (source = 'json_feeds' AND (
                   source_id LIKE 'FC2 JSON%'
                   OR download_url LIKE '%fightcade.download%'
                   OR LOWER(clean_title) = 'chd'
                   OR LOWER(clean_title) LIKE '% chd'
                   OR LOWER(clean_title) LIKE 'dc %'
                   OR LOWER(clean_title) = 'gba pal'
                   OR LOWER(clean_title) LIKE 'unrenamed consoles%'
               ))
               OR (source = 'wowroms' AND (
                   clean_title LIKE '% :'
                   OR clean_title LIKE '%:'
                   OR clean_title LIKE '% -'
                   OR (LENGTH(clean_title) = 30 AND clean_title NOT LIKE '%)' AND clean_title LIKE '% %')
               ))
           )",
        [],
    )?;

    // Purgar cachés de colecciones deprecadas y feeds FC2 crípticos para que no se re-inyecten
    let _ = conn.execute(
        "DELETE FROM collection_cache
         WHERE cache_key LIKE '%DreamcastSelfBoot%'
            OR cache_key LIKE '%nds_apfix%'
            OR cache_key LIKE '%3ds-cia-undatted-encrypted%'
            OR cache_key LIKE '%MySnesRoms%'
            OR cache_key LIKE '%fabricioanciaes/fc2json%'",
        [],
    );

    let rows: Vec<(String, String, String)> = {
        let mut stmt = conn.prepare("SELECT id, clean_title, game_key FROM roms")?;
        let iter = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2).unwrap_or_default(),
            ))
        })?;
        iter.collect::<rusqlite::Result<Vec<_>>>()?
    };

    let mut updates: Vec<(String, String, String)> = Vec::new();
    for (id, clean_title, old_key) in rows {
        let mut fixed_title = clean_title.clone();
        for (open, close) in [('(', ')'), ('[', ']')] {
            if let (Some(oi), None) = (fixed_title.rfind(open), fixed_title.rfind(close)) {
                fixed_title = fixed_title[..oi].trim().to_string();
            } else if let (Some(oi), Some(ci)) = (fixed_title.rfind(open), fixed_title.rfind(close)) {
                if oi > ci {
                    fixed_title = fixed_title[..oi].trim().to_string();
                }
            }
        }
        let no_ver = re_ver.replace_all(&fixed_title, " ");
        let collapsed = no_ver.split_whitespace().collect::<Vec<_>>().join(" ");
        let cleaned = re_trail_fmt
            .replace(&collapsed, "")
            .trim_end_matches(|c: char| matches!(c, '-' | ':' | ' '))
            .trim()
            .to_string();
        if !cleaned.is_empty() {
            fixed_title = cleaned;
        }
        let new_key = compute_game_key(&fixed_title);
        if new_key != old_key || fixed_title != clean_title {
            updates.push((id, fixed_title, new_key));
        }
    }

    if updates.is_empty() {
        return Ok(purged);
    }

    let tx = conn.transaction()?;
    let count = updates.len() + purged;
    {
        let mut stmt =
            tx.prepare_cached("UPDATE roms SET clean_title = ?2, game_key = ?3 WHERE id = ?1")?;
        for (id, title, key) in updates {
            stmt.execute(params![id, title, key])?;
        }
    }
    tx.commit()?;
    Ok(count)
}

fn canonical_lang_code(token: &str) -> Option<&'static str> {
    match token.trim().to_lowercase().as_str() {
        "es" | "esp" | "spa" | "spanish" | "espanol" | "español" | "t-es" | "t+es" => Some("Es"),
        "en" | "eng" | "english" | "english only" | "t-en" | "t+en" => Some("En"),
        "fr" | "fre" | "fra" | "french" | "français" | "t-fr" => Some("Fr"),
        "de" | "ger" | "deu" | "german" | "deutsch" | "t-de" => Some("De"),
        "it" | "ita" | "italian" | "italiano" | "t-it" | "t+it" => Some("It"),
        "ja" | "jp" | "jpn" | "japanese" | "jap" => Some("Ja"),
        "pt" | "por" | "portuguese" | "pt-br" | "t-pt" => Some("Pt"),
        "nl" | "dut" | "nld" | "dutch" => Some("Nl"),
        "sv" | "swe" | "swedish" => Some("Sv"),
        "zh" | "chi" | "zho" | "chinese" => Some("Zh"),
        "ko" | "kor" | "korean" => Some("Ko"),
        "ru" | "rus" | "russian" | "t-ru" => Some("Ru"),
        _ => None,
    }
}

pub fn language_display_name(code: &str) -> &'static str {
    match code {
        "Es" => "Español",
        "En" => "English",
        "Fr" => "Français",
        "De" => "Deutsch",
        "It" => "Italiano",
        "Ja" => "日本語",
        "Pt" => "Português",
        "Nl" => "Nederlands",
        "Sv" => "Svenska",
        "Zh" => "中文",
        "Ko" => "한국어",
        "Ru" => "Русский",
        _ => "Global",
    }
}

fn language_priority(code: &str) -> i32 {
    match code {
        "Es" => 100,
        "En" => 90,
        "Fr" => 70,
        "De" => 68,
        "It" => 66,
        "Pt" => 64,
        "Ja" => 50,
        _ => 30,
    }
}

/// Extrae y normaliza los códigos de idioma reales disponibles en una ROM
/// a partir de `language`, `title`, `file_name` y (como respaldo) su `region`.
pub fn extract_normalized_languages(
    language: Option<&str>,
    region: Option<&str>,
    title: &str,
    file_name: &str,
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    fn push_code(found: &mut Vec<String>, code: &str) {
        if !found.iter().any(|x| x == code) {
            found.push(code.to_string());
        }
    }

    if let Some(raw_lang) = language {
        for part in raw_lang.split(|c: char| matches!(c, ',' | '/' | ';' | '+' | '|')) {
            if let Some(code) = canonical_lang_code(part) {
                push_code(&mut found, code);
            }
        }
    }

    // Buscar etiquetas entre paréntesis/corchetes en title y file_name: (En,Fr,De,Es,It), [T-Es], [T-It ...]
    for hay in [title, file_name] {
        for seg in hay.split(|c: char| matches!(c, '(' | ')' | '[' | ']')) {
            let trimmed = seg.trim();
            if trimmed.is_empty() || trimmed.len() > 48 {
                continue;
            }
            let low = trimmed.to_lowercase();
            if low.starts_with("t-es") || low.starts_with("t+es") {
                push_code(&mut found, "Es");
                continue;
            }
            if low.starts_with("t-en") || low.starts_with("t+en") {
                push_code(&mut found, "En");
                continue;
            }
            if low.starts_with("t-it") || low.starts_with("t+it") {
                push_code(&mut found, "It");
                continue;
            }
            if low.starts_with("t-fr") || low.starts_with("t+fr") {
                push_code(&mut found, "Fr");
                continue;
            }
            if low.starts_with("t-pt") || low.starts_with("t+pt") {
                push_code(&mut found, "Pt");
                continue;
            }
            if trimmed.contains(',') {
                let parts: Vec<&str> = trimmed.split(',').collect();
                let mut codes = Vec::new();
                if parts.iter().all(|p| {
                    if let Some(c) = canonical_lang_code(p) {
                        codes.push(c);
                        true
                    } else {
                        false
                    }
                }) {
                    for c in codes {
                        push_code(&mut found, c);
                    }
                }
            } else if let Some(code) = canonical_lang_code(trimmed) {
                push_code(&mut found, code);
            }
        }
    }

    // Respaldo semántico por región si la fuente no incluyó etiqueta explícita de idioma
    if found.is_empty() {
        let reg = region.unwrap_or("").to_lowercase();
        if reg.contains("spain") {
            push_code(&mut found, "Es");
        } else if reg.contains("japan") {
            push_code(&mut found, "Ja");
        } else if reg.contains("france") {
            push_code(&mut found, "Fr");
        } else if reg.contains("germany") {
            push_code(&mut found, "De");
        } else if reg.contains("italy") {
            push_code(&mut found, "It");
        } else if reg.contains("brazil") || reg.contains("portugal") {
            push_code(&mut found, "Pt");
        } else if reg.contains("korea") {
            push_code(&mut found, "Ko");
        } else if reg.contains("china") || reg.contains("taiwan") {
            push_code(&mut found, "Zh");
        } else {
            // USA, Europe, World, UK, Australia, Global
            push_code(&mut found, "En");
        }
    }

    found.sort_by(|a, b| language_priority(b).cmp(&language_priority(a)).then_with(|| a.cmp(b)));
    found
}

/// Agrupa entradas por `(console, game_key)` devolviendo una sola ficha por juego con los
/// mejores metadatos fusionados, regiones disponibles y contador de espejos.
pub fn deduplicate_rom_entries(entries: Vec<RomEntry>) -> Vec<RomEntry> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: HashMap<(String, String), Vec<RomEntry>> = HashMap::new();

    for entry in entries {
        let gk = effective_game_key(&entry);
        let group_id = (entry.console.clone(), gk);
        if !groups.contains_key(&group_id) {
            order.push(group_id.clone());
        }
        groups.entry(group_id).or_default().push(entry);
    }

    let mut out = Vec::with_capacity(order.len());
    for group_id in order {
        let Some(members) = groups.remove(&group_id) else {
            continue;
        };
        let sources_count = members.len();
        let mut playable_disc_nums: Vec<u8> = Vec::new();
        let mut max_disc_total: usize = 0;

        // Precalcular metadatos de ordenación una sola vez por miembro (O(M) en vez de O(M log M))
        let is_clean_title_nice = |t: &str| -> bool {
            let mut letters = 0usize;
            let mut all_upper = true;
            for c in t.chars() {
                if c.is_alphabetic() {
                    letters += 1;
                    if !c.is_uppercase() {
                        all_upper = false;
                    }
                }
            }
            let is_screaming = letters >= 4 && all_upper;
            !t.contains('[') && !t.contains('(') && !is_screaming && !t.ends_with(':')
        };

        let mut scored: Vec<(RomEntry, (bool, bool, bool, bool, bool, bool, bool, bool, i32, i64))> =
            Vec::with_capacity(members.len());
        let mut available_regions: Vec<String> = Vec::new();

        for m in members {
            let di = parse_disc_info(&format!("{} {}", m.title, m.file_name));
            if !di.is_non_playable {
                if let Some(dn) = di.disc_number {
                    if !playable_disc_nums.contains(&dn) {
                        playable_disc_nums.push(dn);
                    }
                }
                if let Some(dt) = di.disc_total {
                    max_disc_total = max_disc_total.max(dt as usize);
                }
            }
            let reg = canonical_region(m.region.as_deref());
            let rprio = region_priority(&reg);
            if !available_regions.iter().any(|r| r.eq_ignore_ascii_case(&reg)) {
                available_regions.push(reg);
            }
            let key = (
                !di.is_non_playable,
                m.local_path.as_deref().is_some_and(|s| !s.is_empty()),
                di.disc_number.is_none() || di.disc_number == Some(1),
                m.is_favorite,
                is_clean_title_nice(&m.clean_title),
                m.boxart_local.as_deref().is_some_and(|s| !s.is_empty()),
                m.boxart_url
                    .as_deref()
                    .is_some_and(|s| !s.is_empty() && !s.contains("dl.vimm.net")),
                m.description.as_deref().is_some_and(|s| !s.is_empty()),
                rprio,
                SourceSpeedTracker::score_candidate(
                    &m.source,
                    m.download_url.as_deref(),
                    &m.console,
                    &m.file_name,
                    false,
                ),
            );
            scored.push((m, key));
        }

        let disc_count = playable_disc_nums.len().max(if playable_disc_nums.len() > 1 {
            max_disc_total
        } else if playable_disc_nums.len() == 1 && max_disc_total > 1 {
            max_disc_total
        } else {
            1
        });

        scored.sort_by(|a, b| b.1.cmp(&a.1));
        available_regions.sort_by(|a, b| region_priority(b).cmp(&region_priority(a)).then_with(|| a.cmp(b)));

        let mut iter = scored.into_iter().map(|(m, _)| m);
        let mut best = match iter.next() {
            Some(b) => b,
            None => continue,
        };
        for other in iter {
            if best.boxart_local.is_none() {
                best.boxart_local = other.boxart_local;
            }
            let best_url_weak = best
                .boxart_url
                .as_deref()
                .map(|u| u.is_empty() || u.contains("dl.vimm.net"))
                .unwrap_or(true);
            let other_url_good = other
                .boxart_url
                .as_deref()
                .map(|u| !u.is_empty() && !u.contains("dl.vimm.net"))
                .unwrap_or(false);
            if best_url_weak && other_url_good {
                best.boxart_url = other.boxart_url;
            } else if best.boxart_url.is_none() {
                best.boxart_url = other.boxart_url;
            }
            if best.screenshot_local.is_none() {
                best.screenshot_local = other.screenshot_local;
            }
            if best.screenshot_url.is_none() {
                best.screenshot_url = other.screenshot_url;
            }
            if best.description.is_none() {
                best.description = other.description;
            }
            if best.year.is_none() {
                best.year = other.year;
            }
            if best.genre.is_none() {
                best.genre = other.genre;
            }
            if best.developer.is_none() {
                best.developer = other.developer;
            }
            if best.file_size <= 0 && other.file_size > 0 {
                best.file_size = other.file_size;
            }
            if other.is_favorite {
                best.is_favorite = true;
            }
            if other.dat_verified && !best.dat_verified {
                best.dat_verified = true;
                best.dat_name = best.dat_name.or(other.dat_name);
                best.dat_official_name = best.dat_official_name.or(other.dat_official_name);
            }
        }
        best.game_key = group_id.1;
        best.available_regions = available_regions;
        best.sources_count = sources_count;
        best.disc_count = disc_count;
        out.push(best);
    }

    out
}

fn map_rom_row(row: &Row<'_>) -> rusqlite::Result<RomEntry> {
    let game_key = row.get::<_, String>("game_key").unwrap_or_default();
    let title: String = row.get("title")?;
    let file_name: String = row.get("file_name")?;
    let di = parse_disc_info(&format!("{title} {file_name}"));
    Ok(RomEntry {
        id: row.get("id")?,
        title,
        clean_title: row.get("clean_title")?,
        console: row.get("console")?,
        region: row.get("region")?,
        language: row.get("language")?,
        year: row.get("year")?,
        genre: row.get("genre")?,
        developer: row.get("developer")?,
        description: row.get("description")?,
        source: row.get("source")?,
        source_id: row.get("source_id")?,
        file_name,
        file_size: row.get("file_size")?,
        download_url: row.get("download_url")?,
        torrent_path: row.get("torrent_path")?,
        torrent_file_index: row.get("torrent_file_index")?,
        local_path: row.get("local_path")?,
        crc32: row.get("crc32")?,
        md5: row.get("md5")?,
        sha1: row.get("sha1")?,
        dat_verified: row.get::<_, i32>("dat_verified")? != 0,
        dat_name: row.get("dat_name")?,
        dat_official_name: row.get("dat_official_name")?,
        boxart_url: row.get("boxart_url")?,
        boxart_local: row.get("boxart_local")?,
        screenshot_url: row.get("screenshot_url")?,
        screenshot_local: row.get("screenshot_local")?,
        is_favorite: row.get::<_, i32>("is_favorite")? != 0,
        play_count: row.get("play_count")?,
        last_played_at: row.get("last_played_at")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        game_key,
        available_regions: Vec::new(),
        sources_count: 1,
        disc_number: di.disc_number,
        disc_total: di.disc_total,
        disc_count: di.disc_total.map(|n| n as usize).unwrap_or(1),
    })
}

fn map_download_row(row: &Row<'_>) -> rusqlite::Result<DownloadTask> {
    Ok(DownloadTask {
        id: row.get("id")?,
        rom_id: row.get("rom_id")?,
        title: row.get("title")?,
        console: row.get("console")?,
        source: row.get("source")?,
        url: row.get("url")?,
        file_name: row.get("file_name")?,
        total_bytes: row.get("total_bytes")?,
        downloaded_bytes: row.get("downloaded_bytes")?,
        progress_pct: row.get("progress_pct")?,
        speed_bps: row.get::<_, i64>("speed_bps")?.max(0) as u64,
        eta_seconds: row.get::<_, Option<i64>>("eta_seconds")?.map(|v| v.max(0) as u64),
        status: row.get("status")?,
        retries: row.get("retries")?,
        error_message: row.get("error_message")?,
        boxart_url: row.get("boxart_url")?,
        boxart_local: row.get("boxart_local")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Genera un identificador determinista para ROMs remotas evitando duplicados al re-indexar.
pub fn stable_remote_id(source: &str, console: &str, source_id: &str, file_name: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(format!("{source}|{console}|{source_id}|{file_name}").as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("rom_{}", &digest[..16])
}

/// Inserta o actualiza una ROM remota en la base local preservando progreso local, favoritos y metadatos.
pub fn upsert_remote_rom(conn: &Connection, remote: &RemoteRom) -> Result<RomEntry> {
    let now = Utc::now().to_rfc3339();
    let id = stable_remote_id(&remote.source, &remote.console, &remote.source_id, &remote.file_name);
    let game_key = compute_game_key(&remote.clean_title);

    let existing = get_rom_by_id(conn, &id)?;
    if existing.is_some() {
        conn.execute(
            r#"
            UPDATE roms SET
                game_key = ?16,
                file_size = CASE WHEN ?2 > 0 THEN ?2 ELSE file_size END,
                download_url = COALESCE(?3, download_url),
                torrent_path = COALESCE(?4, torrent_path),
                torrent_file_index = COALESCE(?5, torrent_file_index),
                crc32 = COALESCE(crc32, ?6),
                md5 = COALESCE(md5, ?7),
                sha1 = COALESCE(sha1, ?8),
                boxart_url = COALESCE(boxart_url, ?9),
                screenshot_url = COALESCE(screenshot_url, ?10),
                region = COALESCE(region, ?11),
                language = COALESCE(language, ?12),
                year = COALESCE(year, ?13),
                genre = COALESCE(genre, ?14),
                updated_at = ?15
            WHERE id = ?1
            "#,
            params![
                id,
                remote.file_size,
                remote.download_url,
                remote.torrent_path,
                remote.torrent_file_index,
                remote.crc32.as_deref().map(|s| s.to_lowercase()),
                remote.md5.as_deref().map(|s| s.to_lowercase()),
                remote.sha1.as_deref().map(|s| s.to_lowercase()),
                remote.boxart_url,
                remote.screenshot_url,
                remote.region,
                remote.language,
                remote.year,
                remote.genre,
                now,
                game_key,
            ],
        )?;
    } else {
        conn.execute(
            r#"
            INSERT INTO roms (
                id, title, clean_title, game_key, console, region, language, year, genre,
                source, source_id, file_name, file_size, download_url,
                torrent_path, torrent_file_index, crc32, md5, sha1,
                boxart_url, screenshot_url, status, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?22, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18,
                ?19, ?20, 'remote', ?21, ?21
            )
            "#,
            params![
                id,
                remote.title,
                remote.clean_title,
                remote.console,
                remote.region,
                remote.language,
                remote.year,
                remote.genre,
                remote.source,
                remote.source_id,
                remote.file_name,
                remote.file_size,
                remote.download_url,
                remote.torrent_path,
                remote.torrent_file_index,
                remote.crc32.as_deref().map(|s| s.to_lowercase()),
                remote.md5.as_deref().map(|s| s.to_lowercase()),
                remote.sha1.as_deref().map(|s| s.to_lowercase()),
                remote.boxart_url,
                remote.screenshot_url,
                now,
                game_key,
            ],
        )?;
    }

    get_rom_by_id(conn, &id)?.ok_or_else(|| anyhow::anyhow!("La ROM recién insertada no se encontró"))
}

/// Inserta o actualiza un lote de ROMs remotas dentro de una única transacción SQLite (mucho más rápido).
pub fn upsert_remote_roms_batch(conn: &mut Connection, remotes: &[RemoteRom]) -> Result<Vec<RomEntry>> {
    if remotes.is_empty() {
        return Ok(Vec::new());
    }
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    let mut ids = Vec::with_capacity(remotes.len());

    {
        let mut insert_stmt = tx.prepare_cached(
            r#"
            INSERT INTO roms (
                id, title, clean_title, game_key, console, region, language, year, genre,
                source, source_id, file_name, file_size, download_url,
                torrent_path, torrent_file_index, crc32, md5, sha1,
                boxart_url, screenshot_url, status, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?22, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18,
                ?19, ?20, 'remote', ?21, ?21
            )
            ON CONFLICT(id) DO UPDATE SET
                game_key = excluded.game_key,
                file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE roms.file_size END,
                download_url = COALESCE(excluded.download_url, roms.download_url),
                torrent_path = COALESCE(excluded.torrent_path, roms.torrent_path),
                torrent_file_index = COALESCE(excluded.torrent_file_index, roms.torrent_file_index),
                crc32 = COALESCE(roms.crc32, excluded.crc32),
                md5 = COALESCE(roms.md5, excluded.md5),
                sha1 = COALESCE(roms.sha1, excluded.sha1),
                boxart_url = COALESCE(roms.boxart_url, excluded.boxart_url),
                screenshot_url = COALESCE(roms.screenshot_url, excluded.screenshot_url),
                region = COALESCE(roms.region, excluded.region),
                language = COALESCE(roms.language, excluded.language),
                year = COALESCE(roms.year, excluded.year),
                genre = COALESCE(roms.genre, excluded.genre),
                updated_at = excluded.updated_at
            "#,
        )?;

        for remote in remotes {
            let id = stable_remote_id(&remote.source, &remote.console, &remote.source_id, &remote.file_name);
            let game_key = compute_game_key(&remote.clean_title);
            insert_stmt.execute(params![
                id,
                remote.title,
                remote.clean_title,
                remote.console,
                remote.region,
                remote.language,
                remote.year,
                remote.genre,
                remote.source,
                remote.source_id,
                remote.file_name,
                remote.file_size,
                remote.download_url,
                remote.torrent_path,
                remote.torrent_file_index,
                remote.crc32.as_deref().map(|s| s.to_lowercase()),
                remote.md5.as_deref().map(|s| s.to_lowercase()),
                remote.sha1.as_deref().map(|s| s.to_lowercase()),
                remote.boxart_url,
                remote.screenshot_url,
                now,
                game_key,
            ])?;
            ids.push(id);
        }
    }

    tx.commit()?;
    let mut entries = Vec::with_capacity(ids.len());
    let mut select_stmt = conn.prepare_cached("SELECT * FROM roms WHERE id = ?1")?;
    for id in ids {
        if let Some(entry) = select_stmt.query_row(params![id], map_rom_row).optional()? {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Variante rápida para precarga en segundo plano: inserta/actualiza en 1 transacción sin hacer N SELECTs de vuelta.
pub fn upsert_remote_roms_batch_count(conn: &mut Connection, remotes: &[RemoteRom]) -> Result<usize> {
    if remotes.is_empty() {
        return Ok(0);
    }
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    {
        let mut insert_stmt = tx.prepare_cached(
            r#"
            INSERT INTO roms (
                id, title, clean_title, game_key, console, region, language, year, genre,
                source, source_id, file_name, file_size, download_url,
                torrent_path, torrent_file_index, crc32, md5, sha1,
                boxart_url, screenshot_url, status, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?22, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18,
                ?19, ?20, 'remote', ?21, ?21
            )
            ON CONFLICT(id) DO UPDATE SET
                game_key = excluded.game_key,
                file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE roms.file_size END,
                download_url = COALESCE(excluded.download_url, roms.download_url),
                torrent_path = COALESCE(excluded.torrent_path, roms.torrent_path),
                torrent_file_index = COALESCE(excluded.torrent_file_index, roms.torrent_file_index),
                crc32 = COALESCE(roms.crc32, excluded.crc32),
                md5 = COALESCE(roms.md5, excluded.md5),
                sha1 = COALESCE(roms.sha1, excluded.sha1),
                boxart_url = COALESCE(roms.boxart_url, excluded.boxart_url),
                screenshot_url = COALESCE(roms.screenshot_url, excluded.screenshot_url),
                region = COALESCE(roms.region, excluded.region),
                language = COALESCE(roms.language, excluded.language),
                year = COALESCE(roms.year, excluded.year),
                genre = COALESCE(roms.genre, excluded.genre),
                updated_at = excluded.updated_at
            "#,
        )?;

        for remote in remotes {
            let id = stable_remote_id(&remote.source, &remote.console, &remote.source_id, &remote.file_name);
            let game_key = compute_game_key(&remote.clean_title);
            insert_stmt.execute(params![
                id,
                remote.title,
                remote.clean_title,
                remote.console,
                remote.region,
                remote.language,
                remote.year,
                remote.genre,
                remote.source,
                remote.source_id,
                remote.file_name,
                remote.file_size,
                remote.download_url,
                remote.torrent_path,
                remote.torrent_file_index,
                remote.crc32.as_deref().map(|s| s.to_lowercase()),
                remote.md5.as_deref().map(|s| s.to_lowercase()),
                remote.sha1.as_deref().map(|s| s.to_lowercase()),
                remote.boxart_url,
                remote.screenshot_url,
                now,
                game_key,
            ])?;
        }
    }
    tx.commit()?;
    Ok(remotes.len())
}

pub fn get_favorite_roms(conn: &Connection, limit: usize) -> Result<Vec<RomEntry>> {
    let fetch_lim = (limit * 4).max(limit) as i64;
    let mut stmt = conn.prepare(
        "SELECT * FROM roms WHERE is_favorite = 1 ORDER BY updated_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![fetch_lim], map_rom_row)?;
    let mut dedup = deduplicate_rom_entries(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    dedup.truncate(limit);
    Ok(dedup)
}

pub fn get_downloaded_roms(conn: &Connection, limit: usize) -> Result<Vec<RomEntry>> {
    let fetch_lim = (limit * 4).max(limit) as i64;
    let mut stmt = conn.prepare(
        "SELECT * FROM roms WHERE local_path IS NOT NULL AND local_path != '' ORDER BY COALESCE(last_played_at, updated_at) DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![fetch_lim], map_rom_row)?;
    let mut dedup = deduplicate_rom_entries(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    dedup.truncate(limit);
    Ok(dedup)
}

/// Inserta o actualiza una ROM encontrada localmente en disco.
pub fn upsert_local_rom(conn: &Connection, rom: &RomEntry) -> Result<()> {
    let game_key = effective_game_key(rom);
    conn.execute(
        r#"
        INSERT INTO roms (
            id, title, clean_title, game_key, console, region, language, year, genre,
            developer, description, source, source_id, file_name, file_size,
            download_url, local_path, crc32, md5, sha1,
            dat_verified, dat_name, dat_official_name,
            boxart_url, boxart_local, screenshot_url, screenshot_local,
            is_favorite, play_count, last_played_at, status, created_at, updated_at
        ) VALUES (
            ?1, ?2, ?3, ?33, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18, ?19,
            ?20, ?21, ?22,
            ?23, ?24, ?25, ?26,
            ?27, ?28, ?29, ?30, ?31, ?32
        )
        ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            clean_title = excluded.clean_title,
            game_key = excluded.game_key,
            local_path = COALESCE(excluded.local_path, roms.local_path),
            file_name = excluded.file_name,
            file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE roms.file_size END,
            crc32 = COALESCE(excluded.crc32, roms.crc32),
            md5 = COALESCE(excluded.md5, roms.md5),
            sha1 = COALESCE(excluded.sha1, roms.sha1),
            dat_verified = CASE WHEN excluded.dat_verified != 0 THEN 1 ELSE roms.dat_verified END,
            dat_name = COALESCE(excluded.dat_name, roms.dat_name),
            dat_official_name = COALESCE(excluded.dat_official_name, roms.dat_official_name),
            status = excluded.status,
            updated_at = excluded.updated_at
        "#,
        params![
            rom.id,
            rom.title,
            rom.clean_title,
            rom.console,
            rom.region,
            rom.language,
            rom.year,
            rom.genre,
            rom.developer,
            rom.description,
            rom.source,
            rom.source_id,
            rom.file_name,
            rom.file_size,
            rom.download_url,
            rom.local_path,
            rom.crc32.as_deref().map(|s| s.to_lowercase()),
            rom.md5.as_deref().map(|s| s.to_lowercase()),
            rom.sha1.as_deref().map(|s| s.to_lowercase()),
            if rom.dat_verified { 1 } else { 0 },
            rom.dat_name,
            rom.dat_official_name,
            rom.boxart_url,
            rom.boxart_local,
            rom.screenshot_url,
            rom.screenshot_local,
            if rom.is_favorite { 1 } else { 0 },
            rom.play_count,
            rom.last_played_at,
            rom.status,
            rom.created_at,
            rom.updated_at,
            game_key,
        ],
    )?;
    Ok(())
}

pub fn get_rom_by_id(conn: &Connection, id: &str) -> Result<Option<RomEntry>> {
    let row = conn
        .query_row("SELECT * FROM roms WHERE id = ?1", params![id], map_rom_row)
        .optional()?;
    Ok(row)
}

pub fn get_rom_by_local_path(conn: &Connection, path: &str) -> Result<Option<RomEntry>> {
    let row = conn
        .query_row("SELECT * FROM roms WHERE local_path = ?1", params![path], map_rom_row)
        .optional()?;
    Ok(row)
}

/// Ordena una lista ya deduplicada según `sort_by` y la relevancia del texto buscado.
/// Precalcula las claves de ordenación 1 sola vez (O(N)) en lugar de asignar Strings en cada comparación (O(N log N)).
pub fn sort_rom_entries(entries: &mut [RomEntry], filter: &SearchQuery) {
    if entries.len() <= 1 {
        return;
    }
    let q_norm = strip_latin_diacritics(filter.text.trim()).to_lowercase();
    let sort_mode = filter.sort_by.as_deref().unwrap_or("title_asc");

    let keys: Vec<(u8, String)> = entries
        .iter()
        .map(|r| {
            let k = strip_latin_diacritics(&r.clean_title).to_lowercase();
            let rank = if q_norm.is_empty() {
                2u8
            } else if k == q_norm {
                0u8
            } else if k.starts_with(&q_norm) {
                1u8
            } else {
                2u8
            };
            (rank, k)
        })
        .collect();

    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&ia, &ib| {
        let (ra, ka) = &keys[ia];
        let (rb, kb) = &keys[ib];
        match sort_mode {
            "title_desc" => ra.cmp(rb).then_with(|| kb.cmp(ka)),
            "year_desc" => ra
                .cmp(rb)
                .then_with(|| entries[ib].year.unwrap_or(0).cmp(&entries[ia].year.unwrap_or(0)))
                .then_with(|| ka.cmp(kb)),
            "local_first" => {
                let al = entries[ia].local_path.as_deref().is_some_and(|s| !s.is_empty());
                let bl = entries[ib].local_path.as_deref().is_some_and(|s| !s.is_empty());
                bl.cmp(&al)
                    .then_with(|| entries[ib].is_favorite.cmp(&entries[ia].is_favorite))
                    .then_with(|| ra.cmp(rb))
                    .then_with(|| ka.cmp(kb))
            }
            _ => ra.cmp(rb).then_with(|| ka.cmp(kb)),
        }
    });

    // Aplicar permutación in-place en O(N) sin clonar entradas
    let mut placed = vec![false; entries.len()];
    for start in 0..entries.len() {
        if placed[start] || order[start] == start {
            placed[start] = true;
            continue;
        }
        let mut cur = start;
        loop {
            let next = order[cur];
            placed[cur] = true;
            if next == start {
                break;
            }
            entries.swap(cur, next);
            cur = next;
        }
    }
}

/// Pagina un vector ya deduplicado y ordenado sin perder el total real.
pub fn paginate_rom_entries(
    entries: Vec<RomEntry>,
    page: usize,
    page_size: usize,
) -> PagedRomResults {
    let ps = page_size.clamp(12, 120);
    let total = entries.len();
    let total_pages = if total == 0 { 1 } else { total.div_ceil(ps) };
    let current_page = page.max(1).min(total_pages);
    let start = (current_page - 1) * ps;
    let items = if start < total {
        entries.into_iter().skip(start).take(ps).collect()
    } else {
        Vec::new()
    };
    PagedRomResults {
        items,
        total,
        page: current_page,
        page_size: ps,
        total_pages,
    }
}

/// Busca TODAS las ROMs locales/cacheadas que cumplen los filtros (sin tope artificial de 60),
/// deduplicadas por juego único y ordenadas limpiamente.
pub fn query_roms_all(conn: &Connection, filter: &SearchQuery) -> Result<Vec<RomEntry>> {
    let mut sql = String::from("SELECT * FROM roms WHERE 1=1");
    let mut values: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

    if !filter.text.trim().is_empty() {
        let like = format!("%{}%", filter.text.trim());
        sql.push_str(" AND (title LIKE ? OR clean_title LIKE ? OR file_name LIKE ? OR game_key LIKE ?)");
        values.push(Box::new(like.clone()));
        values.push(Box::new(like.clone()));
        values.push(Box::new(like));
        let norm_like = format!("%{}%", normalize_match_key(&filter.text));
        values.push(Box::new(norm_like));
    }
    if let Some(ref c) = filter.console {
        if !c.is_empty() && c != "all" {
            sql.push_str(" AND console = ?");
            values.push(Box::new(c.to_lowercase()));
        }
    }
    if let Some(ref r) = filter.region {
        if !r.is_empty() && r != "all" {
            sql.push_str(" AND region LIKE ?");
            values.push(Box::new(format!("%{r}%")));
        }
    }
    if let Some(year) = filter.year {
        sql.push_str(" AND year = ?");
        values.push(Box::new(year));
    }
    if let Some(ref g) = filter.genre {
        if !g.is_empty() && g != "all" {
            sql.push_str(" AND genre LIKE ?");
            values.push(Box::new(format!("%{g}%")));
        }
    }
    if let Some(ref s) = filter.source {
        if !s.is_empty() && s != "all" {
            sql.push_str(" AND source = ?");
            values.push(Box::new(s.clone()));
        }
    }
    if filter.only_local {
        sql.push_str(" AND local_path IS NOT NULL AND local_path != ''");
    }
    if filter.only_favorites {
        sql.push_str(" AND is_favorite = 1");
    }

    let param_refs: Vec<&dyn rusqlite::ToSql> = values.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(param_refs.as_slice(), map_rom_row)?;
    let mut raw = Vec::new();
    for r in rows {
        let entry = r?;
        // Filtrado de idioma sobre códigos normalizados (soporta tags implícitos por región/archivo)
        if let Some(ref lang_filter) = filter.language {
            if !lang_filter.is_empty() && lang_filter != "all" {
                let langs = extract_normalized_languages(
                    entry.language.as_deref(),
                    entry.region.as_deref(),
                    &entry.title,
                    &entry.file_name,
                );
                if !langs.iter().any(|l| l.eq_ignore_ascii_case(lang_filter)) {
                    continue;
                }
            }
        }
        raw.push(entry);
    }

    let mut dedup = deduplicate_rom_entries(raw);
    sort_rom_entries(&mut dedup, filter);
    Ok(dedup)
}

/// Busca ROMs locales/cacheadas con filtros dinámicos y paginación real.
pub fn query_roms_paged(conn: &Connection, filter: &SearchQuery) -> Result<PagedRomResults> {
    let all = query_roms_all(conn, filter)?;
    let page = filter.page.unwrap_or(1);
    let page_size = filter.page_size.or(filter.limit).unwrap_or(60);
    Ok(paginate_rom_entries(all, page, page_size))
}

/// Busca ROMs locales/cacheadas con filtros dinámicos (wrapper compatible).
pub fn query_roms(conn: &Connection, filter: &SearchQuery) -> Result<Vec<RomEntry>> {
    let mut all = query_roms_all(conn, filter)?;
    let limit = filter.limit.unwrap_or(60).min(200);
    all.truncate(limit);
    Ok(all)
}

pub fn get_recent_roms(conn: &Connection, limit: usize) -> Result<Vec<RomEntry>> {
    let fetch_lim = (limit * 4).max(limit) as i64;
    let mut stmt = conn.prepare(
        "SELECT * FROM roms
         WHERE local_path IS NOT NULL OR is_favorite = 1 OR last_played_at IS NOT NULL
         ORDER BY COALESCE(last_played_at, updated_at) DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![fetch_lim], map_rom_row)?;
    let mut dedup = deduplicate_rom_entries(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    dedup.truncate(limit);
    Ok(dedup)
}

pub fn get_downloading_roms(conn: &Connection, limit: usize) -> Result<Vec<RomEntry>> {
    let mut stmt = conn.prepare(
        "SELECT r.* FROM roms r
         INNER JOIN downloads d ON d.rom_id = r.id
         WHERE d.status IN ('queued', 'downloading', 'paused', 'verifying')
         ORDER BY d.updated_at DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![(limit * 4).max(limit) as i64], map_rom_row)?;
    let mut dedup = deduplicate_rom_entries(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    dedup.truncate(limit);
    Ok(dedup)
}

pub fn get_roms_by_console(conn: &Connection, console: &str, limit: usize) -> Result<Vec<RomEntry>> {
    let fetch_lim = (limit * 10).max(200) as i64;
    let mut stmt = conn.prepare(
        "SELECT * FROM roms
         WHERE console = ?1
         ORDER BY CASE WHEN local_path IS NOT NULL THEN 0 ELSE 1 END,
                  is_favorite DESC,
                  CASE WHEN boxart_local IS NOT NULL OR boxart_url IS NOT NULL THEN 0 ELSE 1 END,
                  clean_title ASC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![console, fetch_lim], map_rom_row)?;
    let mut dedup = deduplicate_rom_entries(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    dedup.truncate(limit);
    Ok(dedup)
}

/// Obtiene todas las filas que pertenecen al mismo juego `(console, game_key)`.
pub fn get_group_siblings(conn: &Connection, rom: &RomEntry) -> Result<Vec<RomEntry>> {
    let gk = effective_game_key(rom);
    let mut stmt = conn.prepare(
        "SELECT * FROM roms WHERE console = ?1 AND game_key = ?2",
    )?;
    let rows = stmt.query_map(params![rom.console, gk], map_rom_row)?;
    let mut out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    if out.is_empty() {
        out.push(rom.clone());
    }
    Ok(out)
}

/// Enriquece una ficha `RomEntry` con las regiones disponibles, total de espejos y mejores
/// metadatos heredados de otras fuentes del mismo juego, preservando `id` y `region`.
pub fn enrich_rom_with_group(conn: &Connection, mut rom: RomEntry) -> Result<RomEntry> {
    let siblings = get_group_siblings(conn, &rom)?;
    let sources_count = siblings.len();
    let mut regions: Vec<String> = Vec::new();

    for sib in &siblings {
        let reg = canonical_region(sib.region.as_deref());
        if !regions.iter().any(|r| r.eq_ignore_ascii_case(&reg)) {
            regions.push(reg);
        }
        if rom.boxart_local.is_none() && sib.boxart_local.is_some() {
            rom.boxart_local = sib.boxart_local.clone();
        }
        if rom.boxart_url.is_none() && sib.boxart_url.is_some() {
            rom.boxart_url = sib.boxart_url.clone();
        }
        if rom.screenshot_local.is_none() && sib.screenshot_local.is_some() {
            rom.screenshot_local = sib.screenshot_local.clone();
        }
        if rom.screenshot_url.is_none() && sib.screenshot_url.is_some() {
            rom.screenshot_url = sib.screenshot_url.clone();
        }
        if rom.description.is_none() && sib.description.is_some() {
            rom.description = sib.description.clone();
        }
        if rom.year.is_none() && sib.year.is_some() {
            rom.year = sib.year;
        }
        if rom.genre.is_none() && sib.genre.is_some() {
            rom.genre = sib.genre.clone();
        }
        if rom.developer.is_none() && sib.developer.is_some() {
            rom.developer = sib.developer.clone();
        }
        if sib.is_favorite {
            rom.is_favorite = true;
        }
    }

    regions.sort_by(|a, b| region_priority(b).cmp(&region_priority(a)).then_with(|| a.cmp(b)));
    rom.game_key = effective_game_key(&rom);
    rom.available_regions = regions;
    rom.sources_count = sources_count;
    Ok(rom)
}

/// Devuelve las variantes regionales únicas de un juego con su espejo más rápido precalculado.
pub fn get_game_variants(
    conn: &Connection,
    rom_id: &str,
    has_ps1_bios: bool,
) -> Result<Vec<RegionVariant>> {
    let Some(target) = get_rom_by_id(conn, rom_id)? else {
        return Ok(Vec::new());
    };
    let siblings = get_group_siblings(conn, &target)?;

    let mut by_region: HashMap<String, Vec<RomEntry>> = HashMap::new();
    for s in siblings {
        let reg = canonical_region(s.region.as_deref());
        by_region.entry(reg).or_default().push(s);
    }

    let mut variants = Vec::with_capacity(by_region.len());
    for (region, mut entries) in by_region {
        let sources_count = entries.len();
        let any_downloaded = entries
            .iter()
            .any(|e| e.local_path.as_deref().is_some_and(|p| !p.is_empty()));
        let any_verified = entries.iter().any(|e| e.dat_verified);

        // Precalcular claves de ordenación 1 sola vez por candidato
        entries.sort_by_cached_key(|e| {
            let di = parse_disc_info(&format!("{} {}", e.title, e.file_name));
            let playable = !di.is_non_playable;
            let disc1 = di.disc_number.is_none() || di.disc_number == Some(1);
            let local = e.local_path.as_deref().is_some_and(|p| !p.is_empty());
            let score = SourceSpeedTracker::score_candidate(
                &e.source,
                e.download_url.as_deref(),
                &e.console,
                &e.file_name,
                has_ps1_bios,
            );
            (
                std::cmp::Reverse(playable),
                std::cmp::Reverse(disc1),
                std::cmp::Reverse(local),
                std::cmp::Reverse(score),
            )
        });

        // Agrupar discos reales (Disc 1..N) dentro de la región (PS1, Dreamcast, PS2)
        let mut discs_map: BTreeMap<(bool, u8), &RomEntry> = BTreeMap::new();
        let mut max_total_hint: Option<u8> = None;
        for e in &entries {
            let di = parse_disc_info(&format!("{} {}", e.title, e.file_name));
            if let Some(dnum) = di.disc_number {
                if !di.is_non_playable {
                    if let Some(dt) = di.disc_total {
                        max_total_hint = Some(max_total_hint.map(|m| m.max(dt)).unwrap_or(dt));
                    }
                }
                let key = (di.is_non_playable, dnum);
                discs_map
                    .entry(key)
                    .and_modify(|cur| {
                        let cur_local = cur.local_path.as_deref().is_some_and(|p| !p.is_empty());
                        let new_local = e.local_path.as_deref().is_some_and(|p| !p.is_empty());
                        let cur_score = SourceSpeedTracker::score_candidate(
                            &cur.source,
                            cur.download_url.as_deref(),
                            &cur.console,
                            &cur.file_name,
                            has_ps1_bios,
                        );
                        let new_score = SourceSpeedTracker::score_candidate(
                            &e.source,
                            e.download_url.as_deref(),
                            &e.console,
                            &e.file_name,
                            has_ps1_bios,
                        );
                        if (new_local && !cur_local) || (new_local == cur_local && new_score > cur_score) {
                            *cur = e;
                        }
                    })
                    .or_insert(e);
            }
        }

        let playable_disc_count = discs_map.keys().filter(|(bonus, _)| !*bonus).count();
        let discs: Vec<DiscOption> = if playable_disc_count >= 2
            || max_total_hint.is_some_and(|t| t >= 2)
        {
            discs_map
                .into_iter()
                .map(|((is_bonus, disc_number), entry)| DiscOption {
                    disc_number,
                    disc_total: max_total_hint.or(entry.disc_total),
                    rom_id: entry.id.clone(),
                    file_name: entry.file_name.clone(),
                    file_size: entry.file_size,
                    is_downloaded: entry
                        .local_path
                        .as_deref()
                        .is_some_and(|p| !p.is_empty() && std::path::Path::new(p).exists()),
                    local_path: entry.local_path.clone(),
                    is_bonus,
                    fastest_source: friendly_source_name(&entry.source).to_string(),
                })
                .collect()
        } else {
            Vec::new()
        };

        let disc_count = discs
            .iter()
            .filter(|d| !d.is_bonus)
            .count()
            .max(max_total_hint.unwrap_or(1) as usize);

        // Detectar playlist .m3u existente junto a los discos descargados
        let m3u_path = discs
            .iter()
            .filter(|d| !d.is_bonus)
            .find_map(|d| d.local_path.as_deref())
            .and_then(|lp| {
                let parent = std::path::Path::new(lp).parent()?;
                std::fs::read_dir(parent)
                    .ok()?
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("m3u"))
                            && p.file_stem()
                                .and_then(|s| s.to_str())
                                .is_some_and(|s| compute_game_key(s) == target.game_key)
                    })
                    .map(|p| p.to_string_lossy().to_string())
            });

        let best = &entries[0];
        let best_size = if best.file_size > 0 {
            best.file_size
        } else {
            entries.iter().map(|e| e.file_size).find(|&s| s > 0).unwrap_or(0)
        };

        // Construir mapa de idiomas disponibles en esta región -> mejor espejo para cada idioma
        let mut lang_map: BTreeMap<String, &RomEntry> = BTreeMap::new();
        for e in &entries {
            let codes = extract_normalized_languages(
                e.language.as_deref(),
                e.region.as_deref(),
                &e.title,
                &e.file_name,
            );
            for code in codes {
                // `entries` ya viene ordenado del mejor (local / más rápido) al peor
                lang_map.entry(code).or_insert(e);
            }
        }
        let mut languages: Vec<String> = lang_map.keys().cloned().collect();
        languages.sort_by(|a, b| language_priority(b).cmp(&language_priority(a)).then_with(|| a.cmp(b)));

        let language_options: Vec<LanguageOption> = languages
            .iter()
            .filter_map(|code| {
                let entry = lang_map.get(code)?;
                Some(LanguageOption {
                    code: code.clone(),
                    label: language_display_name(code).to_string(),
                    rom_id: entry.id.clone(),
                    file_name: entry.file_name.clone(),
                    file_size: if entry.file_size > 0 { entry.file_size } else { best_size },
                    is_downloaded: entry.local_path.as_deref().is_some_and(|p| !p.is_empty()),
                    fastest_source: friendly_source_name(&entry.source).to_string(),
                })
            })
            .collect();

        let best_lang = if languages.is_empty() {
            best.language.clone()
        } else {
            Some(languages.join(", "))
        };

        variants.push(RegionVariant {
            region,
            primary_rom_id: best.id.clone(),
            file_name: best.file_name.clone(),
            file_size: best_size,
            language: best_lang,
            languages,
            language_options,
            discs,
            disc_count,
            m3u_path,
            is_downloaded: any_downloaded,
            dat_verified: any_verified,
            sources_count,
            fastest_source: friendly_source_name(&best.source).to_string(),
        });
    }

    variants.sort_by(|a, b| {
        b.is_downloaded
            .cmp(&a.is_downloaded)
            .then_with(|| region_priority(&b.region).cmp(&region_priority(&a.region)))
            .then_with(|| a.region.cmp(&b.region))
    });
    Ok(variants)
}

/// Devuelve los discos de un juego para la región de `rom_id` (ordenados de Disco 1 a Disco N).
pub fn get_discs_for_rom(
    conn: &Connection,
    rom_id: &str,
    has_ps1_bios: bool,
) -> Result<Vec<DiscOption>> {
    let Some(target) = get_rom_by_id(conn, rom_id)? else {
        return Ok(Vec::new());
    };
    let target_region = canonical_region(target.region.as_deref());
    let variants = get_game_variants(conn, rom_id, has_ps1_bios)?;
    if let Some(v) = variants
        .iter()
        .find(|v| v.region.eq_ignore_ascii_case(&target_region))
        .or_else(|| variants.first())
    {
        return Ok(v.discs.clone());
    }
    Ok(Vec::new())
}

/// Devuelve todos los espejos descargables de un juego ordenados del más rápido al más lento:
/// primero los de la misma región que `rom_id`, luego los de otras regiones como fallback.
/// Respeta el `disc_number` exacto (nunca mezcla Disco 2 con Disco 1 ni sustituye por Passport/Bonus Disc).
pub fn get_ranked_mirrors_for_rom(
    conn: &Connection,
    rom_id: &str,
    has_ps1_bios: bool,
) -> Result<Vec<RomEntry>> {
    let Some(target) = get_rom_by_id(conn, rom_id)? else {
        return Ok(Vec::new());
    };
    let target_region = canonical_region(target.region.as_deref());
    let target_disc = parse_disc_info(&format!("{} {}", target.title, target.file_name));
    let siblings = get_group_siblings(conn, &target)?;

    let mut same_region = Vec::new();
    let mut other_regions = Vec::new();

    for entry in siblings {
        let has_target = entry.download_url.as_deref().is_some_and(|u| !u.is_empty())
            || entry.torrent_path.as_deref().is_some_and(|p| !p.is_empty());
        if !has_target {
            continue;
        }
        let ed = parse_disc_info(&format!("{} {}", entry.title, entry.file_name));
        // Nunca sustituir un disco jugable por un Passport/Bonus Disc
        if !target_disc.is_non_playable && ed.is_non_playable {
            continue;
        }
        // Si pedimos un disco concreto (ej. Disc 2), aceptar solo espejos del mismo disco
        if let Some(tnum) = target_disc.disc_number {
            if let Some(enum_d) = ed.disc_number {
                if enum_d != tnum {
                    continue;
                }
            } else if tnum > 1 {
                // Para Disc 2+, no caer a un archivo sin número de disco
                continue;
            }
        }
        let reg = canonical_region(entry.region.as_deref());
        if reg.eq_ignore_ascii_case(&target_region) {
            same_region.push(entry);
        } else {
            other_regions.push(entry);
        }
    }

    let score_key = |e: &RomEntry| {
        std::cmp::Reverse(SourceSpeedTracker::score_candidate(
            &e.source,
            e.download_url.as_deref(),
            &e.console,
            &e.file_name,
            has_ps1_bios,
        ))
    };

    same_region.sort_by_cached_key(score_key);
    other_regions.sort_by_cached_key(score_key);
    same_region.extend(other_regions);
    Ok(same_region)
}

/// Actualiza la fuente y URL activa de una tarea de descarga al cambiar de espejo en cascada.
pub fn update_download_active_mirror(
    conn: &Connection,
    id: &str,
    source: &str,
    url: &str,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE downloads SET source = ?2, url = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, source, url, now],
    )?;
    Ok(())
}

pub fn toggle_favorite(conn: &Connection, rom_id: &str) -> Result<bool> {
    let now = Utc::now().to_rfc3339();
    let (current, console, game_key): (i32, String, String) = conn.query_row(
        "SELECT is_favorite, console, game_key FROM roms WHERE id = ?1",
        params![rom_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2).unwrap_or_default())),
    )?;
    let next = if current == 0 { 1 } else { 0 };
    if !game_key.trim().is_empty() {
        conn.execute(
            "UPDATE roms SET is_favorite = ?1, updated_at = ?2 WHERE console = ?3 AND game_key = ?4",
            params![next, now, console, game_key],
        )?;
    } else {
        conn.execute(
            "UPDATE roms SET is_favorite = ?1, updated_at = ?2 WHERE id = ?3",
            params![next, now, rom_id],
        )?;
    }
    Ok(next != 0)
}

pub fn update_rom_status(conn: &Connection, rom_id: &str, status: &str) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE roms SET status = ?1, updated_at = ?2 WHERE id = ?3",
        params![status, now, rom_id],
    )?;
    Ok(())
}

pub fn clear_local_rom_file(conn: &Connection, rom_id: &str) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE roms SET local_path = NULL, status = CASE WHEN download_url IS NOT NULL OR torrent_path IS NOT NULL THEN 'remote' ELSE 'missing' END, updated_at = ?1 WHERE id = ?2",
        params![now, rom_id],
    )?;
    Ok(())
}

pub fn mark_rom_played(conn: &Connection, rom_id: &str) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE roms SET play_count = play_count + 1, last_played_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![now, rom_id],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn update_rom_hashes_and_verification(
    conn: &Connection,
    rom_id: &str,
    crc32: &str,
    md5: &str,
    sha1: &str,
    verified: bool,
    dat_name: Option<&str>,
    official_name: Option<&str>,
    local_path: Option<&str>,
    file_name: Option<&str>,
    file_size: Option<i64>,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        r#"
        UPDATE roms SET
            crc32 = ?2,
            md5 = ?3,
            sha1 = ?4,
            dat_verified = ?5,
            dat_name = COALESCE(?6, dat_name),
            dat_official_name = COALESCE(?7, dat_official_name),
            local_path = COALESCE(?8, local_path),
            file_name = COALESCE(?9, file_name),
            file_size = CASE WHEN ?11 IS NOT NULL AND ?11 > 0 THEN ?11 ELSE file_size END,
            status = CASE WHEN ?8 IS NOT NULL THEN 'downloaded' ELSE status END,
            updated_at = ?10
        WHERE id = ?1
        "#,
        params![
            rom_id,
            crc32.to_lowercase(),
            md5.to_lowercase(),
            sha1.to_lowercase(),
            if verified { 1 } else { 0 },
            dat_name,
            official_name,
            local_path,
            file_name,
            now,
            file_size,
        ],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn update_rom_metadata(
    conn: &Connection,
    rom_id: &str,
    description: Option<&str>,
    year: Option<i32>,
    genre: Option<&str>,
    developer: Option<&str>,
    boxart_url: Option<&str>,
    boxart_local: Option<&str>,
    screenshot_url: Option<&str>,
    screenshot_local: Option<&str>,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        r#"
        UPDATE roms SET
            description = COALESCE(?2, description),
            year = COALESCE(?3, year),
            genre = COALESCE(?4, genre),
            developer = COALESCE(?5, developer),
            boxart_url = COALESCE(?6, boxart_url),
            boxart_local = COALESCE(?7, boxart_local),
            screenshot_url = COALESCE(?8, screenshot_url),
            screenshot_local = COALESCE(?9, screenshot_local),
            updated_at = ?10
        WHERE id = ?1
        "#,
        params![
            rom_id,
            description,
            year,
            genre,
            developer,
            boxart_url,
            boxart_local,
            screenshot_url,
            screenshot_local,
            now,
        ],
    )?;
    Ok(())
}

/// Sobrescribe las URLs de portada/captura de una ROM (permite reemplazar enlaces 404 antiguos).
pub fn set_rom_cover_urls(
    conn: &Connection,
    rom_id: &str,
    boxart_url: Option<&str>,
    screenshot_url: Option<&str>,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE roms SET
            boxart_url = COALESCE(?2, boxart_url),
            screenshot_url = COALESCE(?3, screenshot_url),
            updated_at = ?4
         WHERE id = ?1",
        params![rom_id, boxart_url, screenshot_url, now],
    )?;
    Ok(())
}

/// Lista ROMs sin portada local para auditoría/reparación en lote.
pub fn list_roms_for_cover_repair(
    conn: &Connection,
) -> Result<Vec<(String, String, String, String, Option<String>)>> {
    let mut stmt = conn.prepare(
        "SELECT id, console, clean_title, file_name, boxart_url
         FROM roms
         WHERE boxart_local IS NULL OR boxart_local = ''",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Actualiza en una sola transacción SQLite las URLs de portada reparadas (o limpia 404 con `None`).
pub fn batch_update_cover_urls(
    conn: &mut Connection,
    updates: &[(String, Option<String>, Option<String>)],
) -> Result<usize> {
    if updates.is_empty() {
        return Ok(0);
    }
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached(
            "UPDATE roms SET boxart_url = ?2, screenshot_url = COALESCE(?3, screenshot_url), updated_at = ?4 WHERE id = ?1",
        )?;
        for (id, box_url, snap_url) in updates {
            stmt.execute(params![id, box_url, snap_url, now])?;
        }
    }
    tx.commit()?;
    Ok(updates.len())
}

/// Busca si ya existe otra ROM local con el mismo hash SHA1, MD5 o CRC32.
pub fn find_duplicate_by_hash(
    conn: &Connection,
    exclude_rom_id: &str,
    sha1: Option<&str>,
    md5: Option<&str>,
    crc32: Option<&str>,
) -> Result<Option<RomEntry>> {
    if let Some(s) = sha1.filter(|x| !x.is_empty()) {
        if let Some(r) = conn
            .query_row(
                "SELECT * FROM roms WHERE id != ?1 AND local_path IS NOT NULL AND LOWER(sha1) = LOWER(?2) LIMIT 1",
                params![exclude_rom_id, s],
                map_rom_row,
            )
            .optional()?
        {
            return Ok(Some(r));
        }
    }
    if let Some(m) = md5.filter(|x| !x.is_empty()) {
        if let Some(r) = conn
            .query_row(
                "SELECT * FROM roms WHERE id != ?1 AND local_path IS NOT NULL AND LOWER(md5) = LOWER(?2) LIMIT 1",
                params![exclude_rom_id, m],
                map_rom_row,
            )
            .optional()?
        {
            return Ok(Some(r));
        }
    }
    if let Some(c) = crc32.filter(|x| !x.is_empty()) {
        if let Some(r) = conn
            .query_row(
                "SELECT * FROM roms WHERE id != ?1 AND local_path IS NOT NULL AND LOWER(crc32) = LOWER(?2) LIMIT 1",
                params![exclude_rom_id, c],
                map_rom_row,
            )
            .optional()?
        {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

// --- Cola de descargas ---

pub fn create_download_task(
    conn: &Connection,
    rom: &RomEntry,
    url: &str,
) -> Result<DownloadTask> {
    let id = format!("dl_{}", &Uuid::new_v4().to_string().replace('-', "")[..12]);
    let now = Utc::now().to_rfc3339();
    conn.execute(
        r#"
        INSERT INTO downloads (
            id, rom_id, title, console, source, url, file_name,
            total_bytes, downloaded_bytes, progress_pct, speed_bps,
            status, retries, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 0.0, 0, 'queued', 0, ?9, ?9)
        "#,
        params![
            id,
            rom.id,
            rom.clean_title,
            rom.console,
            rom.source,
            url,
            rom.file_name,
            rom.file_size,
            now
        ],
    )?;
    update_rom_status(conn, &rom.id, "queued")?;
    get_download_by_id(conn, &id)?.ok_or_else(|| anyhow::anyhow!("La descarga recién creada no se encontró"))
}

/// Busca una descarga activa, en cola, pausada o fallida para una ROM concreta (consulta indexada O(1)).
pub fn find_active_download_by_rom_id(conn: &Connection, rom_id: &str) -> Result<Option<DownloadTask>> {
    let row = conn
        .query_row(
            "SELECT d.*, r.boxart_url, r.boxart_local
             FROM downloads d
             LEFT JOIN roms r ON r.id = d.rom_id
             WHERE d.rom_id = ?1
               AND d.status IN ('queued', 'downloading', 'verifying', 'paused', 'error')
             ORDER BY d.updated_at DESC
             LIMIT 1",
            params![rom_id],
            map_download_row,
        )
        .optional()?;
    Ok(row)
}

pub fn get_download_by_id(conn: &Connection, id: &str) -> Result<Option<DownloadTask>> {
    let row = conn
        .query_row(
            "SELECT d.*, r.boxart_url, r.boxart_local
             FROM downloads d
             LEFT JOIN roms r ON r.id = d.rom_id
             WHERE d.id = ?1",
            params![id],
            map_download_row,
        )
        .optional()?;
    Ok(row)
}

pub fn list_downloads(conn: &Connection) -> Result<Vec<DownloadTask>> {
    let mut stmt = conn.prepare(
        "SELECT d.*, r.boxart_url, r.boxart_local
         FROM downloads d
         LEFT JOIN roms r ON r.id = d.rom_id
         ORDER BY CASE d.status
             WHEN 'downloading' THEN 0
             WHEN 'verifying' THEN 1
             WHEN 'queued' THEN 2
             WHEN 'paused' THEN 3
             WHEN 'error' THEN 4
             WHEN 'completed' THEN 5
             ELSE 6
         END, d.updated_at DESC
         LIMIT 100",
    )?;
    let rows = stmt.query_map([], map_download_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn update_download_progress(
    conn: &Connection,
    id: &str,
    downloaded: i64,
    total: i64,
    speed_bps: u64,
    eta_seconds: Option<u64>,
    status: &str,
    error_message: Option<&str>,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    let pct = if total > 0 {
        ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
    } else if status == "completed" {
        100.0
    } else {
        0.0
    };
    conn.execute(
        r#"
        UPDATE downloads SET
            downloaded_bytes = ?2,
            total_bytes = CASE WHEN ?3 > 0 THEN ?3 ELSE total_bytes END,
            progress_pct = ?4,
            speed_bps = ?5,
            eta_seconds = ?6,
            status = ?7,
            error_message = ?8,
            updated_at = ?9
        WHERE id = ?1
        "#,
        params![
            id,
            downloaded,
            total,
            pct,
            speed_bps as i64,
            eta_seconds.map(|v| v as i64),
            status,
            error_message,
            now
        ],
    )?;
    Ok(())
}

pub fn increment_download_retry(conn: &Connection, id: &str) -> Result<i32> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE downloads SET retries = retries + 1, updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    let retries: i32 = conn.query_row(
        "SELECT retries FROM downloads WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    Ok(retries)
}

/// Recupera descargas huérfanas que quedaron activas o en cola tras un cierre inesperado.
pub fn recover_orphaned_downloads(conn: &Connection) -> Result<usize> {
    let now = Utc::now().to_rfc3339();
    let msg = "Interrumpida en una sesión anterior — pulsa Reanudar";
    conn.execute(
        "UPDATE roms SET status = 'paused', updated_at = ?1
         WHERE id IN (
             SELECT rom_id FROM downloads WHERE status IN ('queued', 'downloading', 'verifying')
         ) AND (local_path IS NULL OR local_path = '')",
        params![now],
    )?;
    let affected = conn.execute(
        "UPDATE downloads SET
            status = 'paused',
            speed_bps = 0,
            eta_seconds = NULL,
            error_message = ?1,
            updated_at = ?2
         WHERE status IN ('queued', 'downloading', 'verifying')",
        params![msg, now],
    )?;
    Ok(affected)
}

/// Elimina del historial las descargas completadas, fallidas o canceladas.
pub fn clear_finished_downloads(conn: &Connection) -> Result<usize> {
    let affected = conn.execute(
        "DELETE FROM downloads WHERE status IN ('completed', 'error', 'cancelled')",
        [],
    )?;
    Ok(affected)
}

// --- Caché de colecciones remotas ---

pub fn get_collection_cache(conn: &Connection, key: &str, max_age_secs: i64) -> Result<Option<String>> {
    let now_ts = Utc::now().timestamp();
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT payload_json, fetched_at FROM collection_cache WHERE cache_key = ?1",
            params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(json, ts)| {
        if now_ts - ts <= max_age_secs {
            Some(json)
        } else {
            None
        }
    }))
}

pub fn set_collection_cache(conn: &Connection, key: &str, payload_json: &str) -> Result<()> {
    let now_ts = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO collection_cache (cache_key, payload_json, fetched_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(cache_key) DO UPDATE SET payload_json = excluded.payload_json, fetched_at = excluded.fetched_at",
        params![key, payload_json, now_ts],
    )?;
    Ok(())
}

// --- Entradas DAT ---

#[derive(Debug, Clone)]
pub struct DatEntry {
    pub console: String,
    pub dat_source: String,
    pub game_name: String,
    pub rom_name: String,
    pub size: i64,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
}

pub fn replace_dat_entries(conn: &mut Connection, console: &str, entries: &[DatEntry]) -> Result<usize> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM dat_entries WHERE console = ?1", params![console])?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO dat_entries (console, dat_source, game_name, rom_name, size, crc32, md5, sha1)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for e in entries {
            stmt.execute(params![
                e.console,
                e.dat_source,
                e.game_name,
                e.rom_name,
                e.size,
                e.crc32.as_deref().map(|s| s.to_lowercase()),
                e.md5.as_deref().map(|s| s.to_lowercase()),
                e.sha1.as_deref().map(|s| s.to_lowercase()),
            ])?;
        }
    }
    tx.commit()?;
    Ok(entries.len())
}

pub fn find_dat_match(
    conn: &Connection,
    console: &str,
    sha1: Option<&str>,
    md5: Option<&str>,
    crc32: Option<&str>,
) -> Result<Option<(String, String)>> {
    if let Some(s) = sha1.filter(|x| !x.is_empty()) {
        if let Some(m) = conn
            .query_row(
                "SELECT dat_source, game_name FROM dat_entries WHERE console = ?1 AND sha1 = LOWER(?2) LIMIT 1",
                params![console, s],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        {
            return Ok(Some(m));
        }
    }
    if let Some(m_hash) = md5.filter(|x| !x.is_empty()) {
        if let Some(m) = conn
            .query_row(
                "SELECT dat_source, game_name FROM dat_entries WHERE console = ?1 AND md5 = LOWER(?2) LIMIT 1",
                params![console, m_hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        {
            return Ok(Some(m));
        }
    }
    if let Some(c) = crc32.filter(|x| !x.is_empty()) {
        if let Some(m) = conn
            .query_row(
                "SELECT dat_source, game_name FROM dat_entries WHERE console = ?1 AND crc32 = LOWER(?2) LIMIT 1",
                params![console, c],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        {
            return Ok(Some(m));
        }
    }
    Ok(None)
}

/// Limpia registros `local_path` cuyos archivos ya no existen en disco, restaurando su estado.
pub fn prune_missing_local_files(conn: &Connection) -> Result<usize> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, local_path, download_url, torrent_path FROM roms WHERE local_path IS NOT NULL AND local_path != ''",
        )?;
        let iter = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        iter.collect::<rusqlite::Result<Vec<_>>>()?
    };

    let now = Utc::now().to_rfc3339();
    let mut cleaned = 0usize;
    for (id, lp, dl_url, torrent) in rows {
        if !std::path::Path::new(&lp).exists() {
            let next_status = if dl_url.as_deref().is_some_and(|u| !u.is_empty())
                || torrent.as_deref().is_some_and(|t| !t.is_empty())
            {
                "remote"
            } else {
                "missing"
            };
            conn.execute(
                "UPDATE roms SET local_path = NULL, status = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, next_status, now],
            )?;
            cleaned += 1;
        }
    }
    Ok(cleaned)
}

/// Elimina entradas de `collection_cache` más antiguas que `max_age_secs`.
pub fn purge_expired_caches(conn: &Connection, max_age_secs: i64) -> Result<usize> {
    let cutoff = Utc::now().timestamp() - max_age_secs;
    let affected = conn.execute(
        "DELETE FROM collection_cache WHERE fetched_at < ?1",
        params![cutoff],
    )?;
    Ok(affected)
}

/// Ejecuta optimización de estadísticas y compactación del WAL de SQLite.
pub fn optimize_database(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}

pub fn get_library_stats(conn: &Connection) -> Result<LibraryStats> {
    // Usa el índice cubriente `idx_roms_console_game_key(console, game_key)` (index-only scan)
    let total_indexed: i64 = conn.query_row(
        "SELECT COUNT(*) FROM (SELECT 1 FROM roms GROUP BY console, game_key)",
        [],
        |r| r.get(0),
    )?;
    let local_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM roms WHERE local_path IS NOT NULL AND local_path != ''",
        [],
        |r| r.get(0),
    )?;
    let verified_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM roms WHERE dat_verified = 1",
        [],
        |r| r.get(0),
    )?;
    let favorites_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM (SELECT 1 FROM roms WHERE is_favorite = 1 GROUP BY console, game_key)",
        [],
        |r| r.get(0),
    )?;
    let dat_entries_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM dat_entries", [], |r| r.get(0))?;
    let active_downloads: i64 = conn.query_row(
        "SELECT COUNT(*) FROM downloads WHERE status IN ('queued', 'downloading', 'verifying')",
        [],
        |r| r.get(0),
    )?;

    Ok(LibraryStats {
        total_indexed,
        local_count,
        verified_count,
        favorites_count,
        dat_entries_count,
        active_downloads,
    })
}
