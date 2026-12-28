pub mod gametdb;
pub mod igdb;
pub mod libretro_thumbs;
pub mod openvgdb;
pub mod retroapi;
pub mod screenscraper;
pub mod thegamesdb;
pub mod wikipedia;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::db::queries::{
    batch_update_cover_urls, get_rom_by_id, list_roms_for_cover_repair, set_rom_cover_urls,
    update_rom_metadata,
};
use crate::db::Database;
use crate::models::{RomEntry, SearchQuery};
use crate::sources::vimm::VimmSource;
use crate::sources::RomSource;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxartRepairResult {
    pub checked: usize,
    pub updated: usize,
    pub still_missing: usize,
    pub message: String,
}

fn strip_ext(file_name: &str) -> String {
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 5 => stem.to_string(),
        _ => file_name.to_string(),
    }
}

/// Descarga una imagen y la guarda en `~/.local/share/romvault/media/{console}/`.
async fn cache_image(
    client: &Client,
    media_dir: &Path,
    console: &str,
    rom_id: &str,
    kind: &str,
    url: &str,
) -> Option<String> {
    let target_dir = media_dir.join(console);
    std::fs::create_dir_all(&target_dir).ok()?;

    let ext = url
        .split('?')
        .next()
        .and_then(|u| u.rsplit_once('.'))
        .map(|(_, e)| e.to_lowercase())
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .unwrap_or_else(|| "png".to_string());

    let out_path: PathBuf = target_dir.join(format!("{rom_id}_{kind}.{ext}"));
    if out_path.exists() && std::fs::metadata(&out_path).map(|m| m.len() > 256).unwrap_or(false) {
        return Some(out_path.to_string_lossy().to_string());
    }

    let resp = client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() < 256 {
        return None;
    }
    std::fs::write(&out_path, &bytes).ok()?;
    Some(out_path.to_string_lossy().to_string())
}

/// Enriquece una ROM consultando OpenVGDB, RetroAPI, ScreenScraper, IGDB, TheGamesDB y Libretro Thumbnails,
/// cacheando las imágenes localmente en `~/.local/share/romvault/media/`.
pub async fn enrich_rom_metadata(db: &Database, config: &AppConfig, rom_id: &str) -> Result<RomEntry> {
    let client = Client::builder()
        .user_agent("ROMVault/0.3 (Linux; CachyOS)")
        .timeout(Duration::from_secs(12))
        .build()?;
    enrich_rom_metadata_with_client(&client, db, config, rom_id).await
}

/// Variante que reutiliza un `reqwest::Client` compartido (pool HTTP/2).
pub async fn enrich_rom_metadata_with_client(
    client: &Client,
    db: &Database,
    config: &AppConfig,
    rom_id: &str,
) -> Result<RomEntry> {
    let rom = db
        .with_conn(|conn| get_rom_by_id(conn, rom_id))?
        .ok_or_else(|| anyhow!("ROM no encontrada: {rom_id}"))?;

    let mut description = rom.description.clone();
    let mut year = rom.year;
    let mut genre = rom.genre.clone();
    let mut developer = rom.developer.clone();
    let mut boxart_url = rom.boxart_url.clone();
    let mut screenshot_url = rom.screenshot_url.clone();

    let merge = |dst: &mut Option<String>, src: Option<String>| {
        if dst.is_none() {
            *dst = src;
        }
    };

    // 0. OpenVGDB SQLite local offline (<2 ms si el usuario la sincronizó)
    if config.metadata.use_openvgdb {
        let ovgdb_file = openvgdb::openvgdb_path(config);
        if let Some(m) = openvgdb::lookup_openvgdb_for_console(
            &ovgdb_file,
            Some(&rom.console),
            rom.crc32.as_deref(),
            rom.md5.as_deref(),
            rom.sha1.as_deref(),
            &rom.clean_title,
        ) {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
            merge(&mut genre, m.genre);
            merge(&mut developer, m.developer);
            merge(&mut boxart_url, m.boxart_url);
            merge(&mut screenshot_url, m.screenshot_url);
        }
    }

    // 0b. Wikipedia REST API gratuita sin cuenta (ES/EN — cubre Dreamcast, PS2, 3DS y juegos faltantes)
    if description.is_none() {
        if let Ok(Some(m)) = tokio::time::timeout(
            Duration::from_secs(5),
            wikipedia::lookup_wikipedia(
                client,
                &config.general.language,
                &rom.console,
                &rom.clean_title,
            ),
        )
        .await
        {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
        }
    }

    let has_remote_creds = !config.metadata.screenscraper_dev_id.trim().is_empty()
        || !config.metadata.igdb_client_id.trim().is_empty()
        || !config.metadata.thegamesdb_api_key.trim().is_empty();

    // 1. RetroAPI (solo si faltan datos clave y timeout corto para no retrasar la ficha)
    if (description.is_none() || boxart_url.is_none()) && (!has_remote_creds || description.is_none()) {
        if let Ok(Some(m)) = tokio::time::timeout(
            Duration::from_secs(3),
            retroapi::lookup_retroapi(
                client,
                &config.metadata.retroapi_url,
                &rom.console,
                rom.sha1.as_deref().or(rom.md5.as_deref()).or(rom.crc32.as_deref()),
                &rom.clean_title,
            ),
        )
        .await
        {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
            merge(&mut genre, m.genre);
            merge(&mut developer, m.developer);
            merge(&mut boxart_url, m.boxart_url);
            merge(&mut screenshot_url, m.screenshot_url);
        }
    }

    // 2. ScreenScraper.fr (si el usuario configuró credenciales gratuitas)
    if description.is_none() || boxart_url.is_none() || developer.is_none() {
        if let Some(m) = screenscraper::lookup_screenscraper(
            client,
            &config.metadata,
            &rom.console,
            &rom.file_name,
            rom.file_size,
            rom.crc32.as_deref(),
            rom.md5.as_deref(),
            rom.sha1.as_deref(),
        )
        .await
        {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
            merge(&mut genre, m.genre);
            merge(&mut developer, m.developer);
            merge(&mut boxart_url, m.boxart_url);
            merge(&mut screenshot_url, m.screenshot_url);
        }
    }

    // 3. IGDB API v4 (si el usuario configuró Twitch Client ID / Secret)
    if description.is_none() || boxart_url.is_none() || developer.is_none() {
        if let Some(m) =
            igdb::lookup_igdb(client, &config.metadata, &rom.console, &rom.clean_title).await
        {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
            merge(&mut genre, m.genre);
            merge(&mut developer, m.developer);
            merge(&mut boxart_url, m.boxart_url);
            merge(&mut screenshot_url, m.screenshot_url);
        }
    }

    // 4. TheGamesDB fallback (si hay API key)
    if description.is_none() || boxart_url.is_none() {
        if let Some(m) = thegamesdb::lookup_thegamesdb(
            client,
            &config.metadata.thegamesdb_api_key,
            &rom.console,
            &rom.clean_title,
        )
        .await
        {
            merge(&mut description, m.description);
            if year.is_none() {
                year = m.year;
            }
            merge(&mut genre, m.genre);
            merge(&mut developer, m.developer);
            merge(&mut boxart_url, m.boxart_url);
            merge(&mut screenshot_url, m.screenshot_url);
        }
    }

    // 4. Libretro Thumbnails (gratuito, sin cuenta)
    if config.metadata.use_libretro_thumbnails && (boxart_url.is_none() || screenshot_url.is_none()) {
        let base_name = rom
            .dat_official_name
            .clone()
            .unwrap_or_else(|| strip_ext(&rom.file_name));
        let (lb_box, lb_snap) =
            libretro_thumbs::find_working_boxart(client, &rom.console, &base_name, &rom.clean_title)
                .await;
        merge(&mut boxart_url, lb_box);
        merge(&mut screenshot_url, lb_snap);
    }

    // 5. GameTDB 3DS + Virtual Console + Libretro Titles/Snaps + Wikipedia pageimages (sin cuenta)
    if boxart_url.is_none() && rom.console == "3ds" {
        if let Some(vc_console) = libretro_thumbs::detect_vc_original_console(&rom.file_name) {
            if let Some(vc_idx) = libretro_thumbs::ensure_console_index(client, db, vc_console).await {
                if let Some(matched) = vc_idx.find_best_match(&rom.file_name, &rom.clean_title) {
                    let (b, s) = vc_idx.urls_for_name(&matched);
                    merge(&mut boxart_url, Some(b));
                    merge(&mut screenshot_url, Some(s));
                }
            }
        }
        if boxart_url.is_none() {
            if let Some(gt_url) =
                gametdb::find_verified_3ds_cover(client, db, &rom.file_name, &rom.clean_title).await
            {
                merge(&mut boxart_url, Some(gt_url));
            }
        }
        if boxart_url.is_none() {
            if let Some(fb) = libretro_thumbs::find_libretro_title_or_snap_fallback(
                client,
                &rom.console,
                &rom.file_name,
                &rom.clean_title,
            )
            .await
            {
                merge(&mut boxart_url, Some(fb));
            }
        }
    }
    if boxart_url.is_none() {
        if let Some(wiki_img) =
            wikipedia::lookup_wikipedia_cover(client, &rom.console, &rom.clean_title).await
        {
            merge(&mut boxart_url, Some(wiki_img));
        }
    }

    // Cachear portadas y capturas localmente
    let media_dir = AppConfig::expand_path(&config.paths.media_dir);
    let mut boxart_local = rom.boxart_local.clone();
    if boxart_local.is_none() {
        if let Some(ref u) = boxart_url {
            boxart_local = cache_image(client, &media_dir, &rom.console, rom_id, "box", u).await;
        }
    }
    let mut screenshot_local = rom.screenshot_local.clone();
    if screenshot_local.is_none() {
        if let Some(ref u) = screenshot_url {
            screenshot_local =
                cache_image(client, &media_dir, &rom.console, rom_id, "snap", u).await;
        }
    }

    db.with_conn(|conn| {
        update_rom_metadata(
            conn,
            rom_id,
            description.as_deref(),
            year,
            genre.as_deref(),
            developer.as_deref(),
            boxart_url.as_deref(),
            boxart_local.as_deref(),
            screenshot_url.as_deref(),
            screenshot_local.as_deref(),
        )?;
        // Propagar sinopsis, año, género y desarrollador al resto de regiones/espejos del mismo juego
        if !rom.game_key.trim().is_empty()
            && (description.is_some() || year.is_some() || genre.is_some() || developer.is_some())
        {
            let _ = conn.execute(
                r#"
                UPDATE roms SET
                    description = COALESCE(NULLIF(TRIM(description), ''), ?3),
                    year = COALESCE(year, ?4),
                    genre = COALESCE(NULLIF(TRIM(genre), ''), ?5),
                    developer = COALESCE(NULLIF(TRIM(developer), ''), ?6)
                WHERE console = ?1 AND game_key = ?2
                "#,
                rusqlite::params![rom.console, rom.game_key, description, year, genre, developer],
            );
        }
        Ok(())
    })?;

    db.with_conn(|conn| get_rom_by_id(conn, rom_id))?
        .ok_or_else(|| anyhow!("No se pudo recuperar la ROM actualizada"))
}

/// Resuelve y sobrescribe la portada real de una ROM concreta usando:
/// 1) Índice real Libretro Thumbnails, 2) OpenVGDB offline, 3) Vimm's Lair boxart.
pub async fn resolve_rom_cover(
    client: &Client,
    db: &Database,
    config: &AppConfig,
    rom_id: &str,
) -> Result<RomEntry> {
    let rom = db
        .with_conn(|conn| get_rom_by_id(conn, rom_id))?
        .ok_or_else(|| anyhow!("ROM no encontrada: {rom_id}"))?;

    if rom
        .boxart_local
        .as_deref()
        .map(|p| !p.is_empty() && Path::new(p).exists())
        .unwrap_or(false)
    {
        return Ok(rom);
    }

    let mut found_box: Option<String> = None;
    let mut found_snap: Option<String> = None;

    // 1. Índice real cacheado de Libretro Thumbnails (exacto + difuso)
    if let Some(idx) = libretro_thumbs::ensure_console_index(client, db, &rom.console).await {
        if let Some(matched) = idx.find_best_match(&rom.file_name, &rom.clean_title) {
            let (b, s) = idx.urls_for_name(&matched);
            found_box = Some(b);
            found_snap = Some(s);
        }
    }

    // 1b. Para 3DS: Virtual Console (consola original) -> GameTDB 3DS -> Named_Titles/Named_Snaps
    if found_box.is_none() && rom.console == "3ds" {
        if let Some(vc_console) = libretro_thumbs::detect_vc_original_console(&rom.file_name) {
            if let Some(vc_idx) = libretro_thumbs::ensure_console_index(client, db, vc_console).await {
                if let Some(matched) = vc_idx.find_best_match(&rom.file_name, &rom.clean_title) {
                    let (b, s) = vc_idx.urls_for_name(&matched);
                    found_box = Some(b);
                    if found_snap.is_none() {
                        found_snap = Some(s);
                    }
                }
            }
        }
        if found_box.is_none() {
            found_box =
                gametdb::find_verified_3ds_cover(client, db, &rom.file_name, &rom.clean_title).await;
        }
        if found_box.is_none() {
            found_box = libretro_thumbs::find_libretro_title_or_snap_fallback(
                client,
                &rom.console,
                &rom.file_name,
                &rom.clean_title,
            )
            .await;
        }
    }

    // 2. OpenVGDB SQLite local offline si existe
    if found_box.is_none() && config.metadata.use_openvgdb {
        let ovgdb_file = openvgdb::openvgdb_path(config);
        if let Some(m) = openvgdb::lookup_openvgdb(
            &ovgdb_file,
            rom.crc32.as_deref(),
            rom.md5.as_deref(),
            rom.sha1.as_deref(),
            &rom.clean_title,
        ) {
            found_box = m.boxart_url;
        }
    }

    // 3. Wikipedia pageimages (verificado con HEAD 200 OK image/*)
    if found_box.is_none() {
        found_box = wikipedia::lookup_wikipedia_cover(client, &rom.console, &rom.clean_title).await;
    }

    // 4. Fallback real a portadas de Vimm's Lair
    if found_box.is_none() && config.sources.enable_vimm && VimmSource::system_slug(&rom.console).is_some() {
        let vimm = VimmSource::new(client.clone());
        let q = SearchQuery {
            text: rom.clean_title.clone(),
            console: Some(rom.console.clone()),
            limit: Some(3),
            ..Default::default()
        };
        if let Ok(Ok(hits)) = tokio::time::timeout(Duration::from_secs(5), vimm.search(&q)).await {
            if let Some(hit) = hits.into_iter().find(|h| h.boxart_url.is_some()) {
                found_box = hit.boxart_url;
                if found_snap.is_none() {
                    found_snap = hit.screenshot_url;
                }
            }
        }
    }

    if found_box.is_some() || found_snap.is_some() {
        db.with_conn(|conn| {
            set_rom_cover_urls(conn, rom_id, found_box.as_deref(), found_snap.as_deref())
        })?;
    }

    db.with_conn(|conn| get_rom_by_id(conn, rom_id))?
        .ok_or_else(|| anyhow!("No se pudo recuperar la ROM tras reparar portada"))
}

/// Audita todas las ROMs en SQLite y repara en lote las portadas faltantes o rotas (404)
/// usando el índice real cacheado de `libretro-thumbnails`.
pub async fn repair_all_boxarts(client: &Client, db: &Database) -> Result<BoxartRepairResult> {
    let rows = db.with_conn(list_roms_for_cover_repair)?;
    let checked = rows.len();
    let consoles: Vec<String> = rows
        .iter()
        .map(|(_, c, _, _, _)| c.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    // Asegurar en paralelo los índices reales (RAM -> SQLite 30d -> GitHub Tree API)
    let futs = consoles
        .iter()
        .map(|c| async move { (c.clone(), libretro_thumbs::ensure_console_index(client, db, c).await) });
    let mut indices = std::collections::HashMap::new();
    for (c, idx_opt) in futures_util::future::join_all(futs).await {
        if let Some(idx) = idx_opt {
            indices.insert(c, idx);
        }
    }

    let mut updates: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut pending_3ds_fallback: Vec<(String, String, String, bool)> = Vec::new();
    let mut still_missing = 0usize;
    let mut cleared_broken = 0usize;

    for (id, console, clean_title, file_name, current_url) in rows {
        let Some(idx) = indices.get(&console) else {
            if current_url.as_deref().unwrap_or("").is_empty() {
                still_missing += 1;
            }
            continue;
        };

        let cur = current_url.as_deref().unwrap_or("");
        let is_hotlink_blocked = cur.contains("dl.vimm.net");
        let is_symlink_bracket = cur.contains("libretro-thumbnails") && cur.contains("%5B");
        let is_broken_libretro = (cur.contains("libretro-thumbnails") && !idx.url_exists(cur)) || is_symlink_bracket;
        let needs_fix = cur.is_empty() || is_hotlink_blocked || is_broken_libretro;
        if !needs_fix {
            continue;
        }

        if let Some(matched) = idx.find_best_match(&file_name, &clean_title) {
            let (new_box, new_snap) = idx.urls_for_name(&matched);
            if new_box != cur {
                updates.push((id, Some(new_box), Some(new_snap)));
            }
        } else if console == "3ds" {
            // Intentar Virtual Console -> GameTDB 3DS -> Named_Titles/Snaps -> Wikipedia
            if let Some(vc_console) = libretro_thumbs::detect_vc_original_console(&file_name) {
                if let Some(vc_idx) = indices.get(vc_console) {
                    if let Some(matched) = vc_idx.find_best_match(&file_name, &clean_title) {
                        let (new_box, new_snap) = vc_idx.urls_for_name(&matched);
                        updates.push((id, Some(new_box), Some(new_snap)));
                        continue;
                    }
                }
            }
            pending_3ds_fallback.push((
                id,
                clean_title,
                file_name,
                is_broken_libretro || is_hotlink_blocked,
            ));
        } else {
            still_missing += 1;
            if is_broken_libretro || is_hotlink_blocked {
                updates.push((id, None, None));
                cleared_broken += 1;
            }
        }
    }

    // Resolver las portadas 3DS restantes con GameTDB + Libretro Titles/Snaps + Wikipedia (verificando HEAD 200 OK image/*)
    if !pending_3ds_fallback.is_empty() {
        let _ = gametdb::ensure_3ds_index(client, db).await;
        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
        let futs = pending_3ds_fallback
            .into_iter()
            .map(|(id, clean_title, file_name, was_broken)| {
                let sem_c = sem.clone();
                async move {
                    let _permit = sem_c.acquire().await.ok();
                    let mut found =
                        gametdb::find_verified_3ds_cover(client, db, &file_name, &clean_title).await;
                    if found.is_none() {
                        found = libretro_thumbs::find_libretro_title_or_snap_fallback(
                            client,
                            "3ds",
                            &file_name,
                            &clean_title,
                        )
                        .await;
                    }
                    if found.is_none() {
                        found = wikipedia::lookup_wikipedia_cover(client, "3ds", &clean_title).await;
                    }
                    (id, found, was_broken)
                }
            });

        for (id, found, was_broken) in futures_util::future::join_all(futs).await {
            if let Some(url) = found {
                updates.push((id, Some(url), None));
            } else {
                still_missing += 1;
                if was_broken {
                    updates.push((id, None, None));
                    cleared_broken += 1;
                }
            }
        }
    }

    let updated = db.with_conn_mut(|c| batch_update_cover_urls(c, &updates))?;
    let repaired = updated.saturating_sub(cleared_broken);
    let message = format!(
        "Portadas revisadas: {checked} · Reparadas: {repaired} · Enlaces 404 limpiados: {cleared_broken} · Sin portada en índice: {still_missing}"
    );
    Ok(BoxartRepairResult {
        checked,
        updated: repaired,
        still_missing,
        message,
    })
}
