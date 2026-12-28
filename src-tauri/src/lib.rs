pub mod config;
pub mod consoles;
pub mod db;
pub mod downloads;
pub mod emulators;
pub mod metadata;
pub mod models;
pub mod player;
pub mod sources;
pub mod verify;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::config::{AppConfig, EmulationConfig};
use crate::consoles::{all_consoles, ConsoleMeta};
use crate::db::queries::{
    clear_local_rom_file, deduplicate_rom_entries, enrich_rom_with_group, get_discs_for_rom,
    get_downloaded_roms, get_downloading_roms, get_favorite_roms,
    get_game_variants as db_get_game_variants, get_library_stats, get_recent_roms, get_rom_by_id,
    get_roms_by_console, get_setting_kv, optimize_database, paginate_rom_entries,
    prune_missing_local_files, purge_expired_caches, query_roms, query_roms_all, set_setting_kv,
    sort_rom_entries, toggle_favorite as db_toggle_favorite, upsert_remote_roms_batch,
    upsert_remote_roms_batch_count,
};
use crate::db::Database;
use crate::downloads::DownloadManager;
use crate::emulators::emudeck::{
    apply_emudeck_profile_to_home, download_retroarch_cores_to,
    install_emulator_flatpak as run_install_emulator_flatpak, CoreDownloadResult,
    EmuDeckApplyResult,
};
use crate::emulators::playlists::{
    export_retroarch_playlists as run_export_playlists,
    import_retroarch_playlist as run_import_playlist, PlaylistSyncResult,
};
use crate::emulators::{detect_installed_emulators, launch_emulator, list_save_states_for_rom};
use crate::metadata::openvgdb::sync_openvgdb as run_sync_openvgdb;
use crate::metadata::{
    enrich_rom_metadata_with_client, repair_all_boxarts as run_repair_all_boxarts,
    resolve_rom_cover as run_resolve_rom_cover, BoxartRepairResult,
};
use crate::models::{
    DatSyncResult, DetectedEmulator, DiscOption, DownloadTask, HomeShelf, ImportLocalResult,
    LibraryStats, PagedRomResults, RegionVariant, RomEntry, SaveStateInfo, ScanResult,
    SearchQuery, SourceHealth, VerificationResult,
};
use crate::player::bios::{
    install_open_source_bios as run_install_open_source_bios, list_bios_status, BiosInstallResult,
    BiosStatusEntry,
};
use crate::player::cores::{
    ensure_native_core_file, native_core_for_console, precache_all_native_cores,
};
use crate::player::native_host::{
    get_native_session_status, send_native_command, spawn_embedded_native_session,
    stop_native_session, NativeRunArgs, NativeSessionStatus,
};
use crate::player::presets::{
    all_emulation_presets, build_native_options, build_wasm_options, effective_volume,
    EmulationPresetMeta,
};
use crate::player::{
    build_player_info_for_rom_with_config, ejs_core_for_console_and_file, find_bios_for_console,
    has_full_nds_bios, precache_all_wasm_cores, start_player_server, PlayerInfo,
};
use crate::sources::archive_org::{new_memory_cache, ArchiveMemoryCache, ArchiveOrgSource};
use crate::sources::json_feed::{JsonFeedSource, JsonFeedTestResult};
use crate::sources::lolroms::LolRomsSource;
use crate::sources::minerva::{parse_torrent_files, MinervaSource};
use crate::sources::retrostic::RetrosticSource;
use crate::sources::romsfun::RomsFunSource;
use crate::sources::vimm::VimmSource;
use crate::sources::wowroms::WowRomsSource;
use crate::sources::RomSource;
use crate::verify::dat::{import_local_dat, sync_console_dat_with_client};
use crate::verify::organizer::{
    import_local_roms_with_client, scan_local_library, verify_and_organize_rom,
};

const SEARCH_CACHE_TTL: Duration = Duration::from_secs(180);

/// Estado de la precarga en segundo plano del catálogo al abrir ROMVault.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PreloadStatus {
    pub running: bool,
    pub done: bool,
    pub completed_steps: usize,
    pub total_steps: usize,
    pub indexed_roms: usize,
    pub message: String,
}

pub type SearchResultCache = Arc<RwLock<HashMap<String, (Instant, Vec<RomEntry>)>>>;

/// Estado global compartido entre comandos Tauri (con pool HTTP/2, caché RAM y servidor WASM local).
pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Database,
    pub downloads: DownloadManager,
    pub http_client: reqwest::Client,
    pub archive_cache: ArchiveMemoryCache,
    pub search_cache: SearchResultCache,
    pub preload_status: Arc<RwLock<PreloadStatus>>,
    pub player_port: u16,
}

fn build_search_cache_key(q: &SearchQuery) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        q.text.trim().to_lowercase(),
        q.console.as_deref().unwrap_or("all").to_lowercase(),
        q.region.as_deref().unwrap_or("all").to_lowercase(),
        q.language.as_deref().unwrap_or("all").to_lowercase(),
        q.year.map(|y| y.to_string()).unwrap_or_default(),
        q.genre.as_deref().unwrap_or("all").to_lowercase(),
        q.source.as_deref().unwrap_or("all").to_lowercase(),
        q.sort_by.as_deref().unwrap_or("title_asc").to_lowercase()
    )
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MyListData {
    pub continue_playing: Vec<RomEntry>,
    pub favorites: Vec<RomEntry>,
    pub downloaded: Vec<RomEntry>,
}

impl AppState {
    fn cfg(&self) -> AppConfig {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

async fn run_blocking<F, R>(f: F) -> Result<R, String>
where
    F: FnOnce() -> Result<R, String> + Send + 'static,
    R: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Error interno en tarea de fondo: {e}"))?
}

#[tauri::command]
fn get_consoles() -> Vec<ConsoleMeta> {
    all_consoles().to_vec()
}

#[tauri::command]
async fn get_stats(state: State<'_, AppState>) -> Result<LibraryStats, String> {
    let db = state.db.clone();
    run_blocking(move || db.with_read_conn(get_library_stats).map_err(|e| e.to_string())).await
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> AppConfig {
    state.cfg()
}

#[tauri::command]
fn get_emulation_presets() -> Vec<EmulationPresetMeta> {
    all_emulation_presets().to_vec()
}

#[tauri::command]
fn get_effective_core_options(
    state: State<'_, AppState>,
    console: String,
    preview_config: Option<EmulationConfig>,
) -> BTreeMap<String, String> {
    let emu_cfg = preview_config.unwrap_or_else(|| state.cfg().emulation);
    let bios_dir = dirs::home_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("Games/BIOS");
    let has_bios = if console == "ds" {
        has_full_nds_bios(&bios_dir)
    } else {
        find_bios_for_console(&bios_dir, &console).is_some()
    };

    if let Some(spec) = native_core_for_console(&console, "", &bios_dir) {
        return build_native_options(&console, spec.core_id, &bios_dir, &emu_cfg);
    }
    if let Some((wasm_core, _)) = ejs_core_for_console_and_file(&console, "", has_bios) {
        return build_wasm_options(&console, wasm_core, &emu_cfg);
    }
    BTreeMap::new()
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct StorageSummary {
    pub roms_bytes: u64,
    pub downloads_temp_bytes: u64,
    pub media_bytes: u64,
    pub ejs_cache_bytes: u64,
    pub bios_bytes: u64,
    pub db_bytes: u64,
    pub orphan_parts_count: usize,
    pub missing_local_roms: usize,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct StorageCleanupResult {
    pub freed_bytes: u64,
    pub orphan_parts_removed: usize,
    pub stale_paths_cleaned: usize,
    pub expired_caches_removed: usize,
    pub message: String,
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            total = total.saturating_add(dir_size_bytes(&p));
        } else if let Ok(meta) = p.metadata() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn collect_temp_download_files(dir: &Path, out: &mut Vec<(std::path::PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            collect_temp_download_files(&p, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if matches!(ext.to_lowercase().as_str(), "part" | "aria2" | "tmp_rv") {
                let sz = p.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((p, sz));
            }
        }
    }
}

fn format_bytes_short(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[tauri::command]
fn save_config(state: State<'_, AppState>, mut new_config: AppConfig) -> Result<String, String> {
    new_config.sanitize();
    new_config.save().map_err(|e| e.to_string())?;
    new_config.ensure_dirs().map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.config.write() {
        *guard = new_config;
    }
    Ok("Configuración guardada en ~/.config/romvault/config.toml".to_string())
}

/// Construye las filas del Home estilo Big Picture (Descargando, Recientes/Favoritos y las 10 consolas).
#[tauri::command]
async fn get_home_shelves(state: State<'_, AppState>) -> Result<Vec<HomeShelf>, String> {
    let cfg = state.cfg();
    let db = state.db.clone();

    // Un único lector WAL en hilo bloqueante para las 12 consultas iniciales (0 contención con escrituras)
    let (downloading, recents, mut cached_by_console) = run_blocking(move || {
        db.with_read_conn(|c| {
            let dl = get_downloading_roms(c, 20).unwrap_or_default();
            let rec = get_recent_roms(c, 20).unwrap_or_default();
            let mut by_c = Vec::with_capacity(all_consoles().len());
            for (idx, meta) in all_consoles().iter().enumerate() {
                let items = get_roms_by_console(c, meta.id, 18).unwrap_or_default();
                by_c.push((idx, meta, items));
            }
            Ok((dl, rec, by_c))
        })
        .map_err(|e| e.to_string())
    })
    .await?;

    let mut shelves = Vec::new();
    if !downloading.is_empty() {
        shelves.push(HomeShelf {
            id: "downloading".to_string(),
            title: "Descargando ahora".to_string(),
            subtitle: Some("Cola activa en tiempo real".to_string()),
            console: None,
            accent_color: "#00d4ff".to_string(),
            items: downloading,
        });
    }
    if !recents.is_empty() {
        shelves.push(HomeShelf {
            id: "recents".to_string(),
            title: "Recientes y Favoritos".to_string(),
            subtitle: Some("Tu biblioteca local y destacados".to_string()),
            console: None,
            accent_color: "#38bdf8".to_string(),
            items: recents,
        });
    }

    let missing_indices: Vec<usize> = cached_by_console
        .iter()
        .filter(|(_, _, items)| items.is_empty() && cfg.sources.enable_archive_org)
        .map(|(idx, _, _)| *idx)
        .collect();

    if !missing_indices.is_empty() {
        let ia = ArchiveOrgSource::with_shared(
            state.http_client.clone(),
            state.db.clone(),
            &cfg,
            state.archive_cache.clone(),
        );
        let futs = missing_indices.iter().map(|&idx| {
            let ia_ref = &ia;
            let cid = all_consoles()[idx].id;
            async move { (idx, ia_ref.browse_console(cid, 16).await) }
        });
        let fetched = futures_util::future::join_all(futs).await;
        for (idx, res) in fetched {
            if let Ok(remotes) = res {
                let db_w = state.db.clone();
                let inserted = run_blocking(move || {
                    db_w.with_conn_mut(|c| upsert_remote_roms_batch(c, &remotes))
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_default();
                if let Some(slot) = cached_by_console.iter_mut().find(|(i, _, _)| *i == idx) {
                    slot.2 = inserted;
                }
            }
        }
    }

    for (_, meta, items) in cached_by_console {
        shelves.push(HomeShelf {
            id: format!("console-{}", meta.id),
            title: meta.name.to_string(),
            subtitle: Some(format!("{} · {}", meta.manufacturer, meta.years)),
            console: Some(meta.id.to_string()),
            accent_color: meta.accent_color.to_string(),
            items,
        });
    }

    Ok(shelves)
}

#[tauri::command]
async fn browse_console_roms(
    state: State<'_, AppState>,
    console: String,
    limit: Option<usize>,
) -> Result<Vec<RomEntry>, String> {
    let lim = limit.unwrap_or(24);
    let cfg = state.cfg();
    let db_r = state.db.clone();
    let c_r = console.clone();
    let local_cached = run_blocking(move || {
        db_r.with_read_conn(|c| get_roms_by_console(c, &c_r, lim))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap_or_default();

    if local_cached.len() >= lim.min(12) {
        return Ok(local_cached);
    }

    if cfg.sources.enable_archive_org {
        let ia = ArchiveOrgSource::with_shared(
            state.http_client.clone(),
            state.db.clone(),
            &cfg,
            state.archive_cache.clone(),
        );
        if let Ok(remotes) = ia.browse_console(&console, lim).await {
            let db_w = state.db.clone();
            let _ = run_blocking(move || {
                db_w.with_conn_mut(|c| upsert_remote_roms_batch_count(c, &remotes))
                    .map_err(|e| e.to_string())
            })
            .await;
        }
    }

    let db_r2 = state.db.clone();
    run_blocking(move || {
        db_r2
            .with_read_conn(|c| get_roms_by_console(c, &console, lim))
            .map_err(|e| e.to_string())
    })
    .await
}

/// Búsqueda local instantánea paginada en SQLite + cachés RAM precargadas (sin tope de 60).
#[tauri::command]
async fn search_local_roms_paged(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> Result<PagedRomResults, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    let client = state.http_client.clone();
    let archive_cache = state.archive_cache.clone();

    run_blocking(move || {
        let mut results = db
            .with_read_conn(|c| query_roms_all(c, &query))
            .map_err(|e| e.to_string())?;

        let mut added_any = false;
        if !query.only_local && !query.only_favorites {
            let source_filter = query.source.as_deref().unwrap_or("all");
            let mut ram_hits = Vec::new();
            if source_filter == "all" || source_filter == "archive_org" {
                let ia = ArchiveOrgSource::with_shared(client.clone(), db.clone(), &cfg, archive_cache);
                ram_hits.extend(ia.search_memory_cache(&query));
            }
            if source_filter == "all" || source_filter == "json_feeds" {
                let jf = JsonFeedSource::with_client(client, db.clone(), &cfg);
                ram_hits.extend(jf.search_memory_cache(&query));
            }
            if !ram_hits.is_empty() {
                if let Ok(entries) = db.with_conn_mut(|c| upsert_remote_roms_batch(c, &ram_hits)) {
                    let existing_ids: std::collections::HashSet<String> =
                        results.iter().map(|x| x.id.clone()).collect();
                    for entry in entries {
                        if !existing_ids.contains(&entry.id) {
                            results.push(entry);
                            added_any = true;
                        }
                    }
                }
            }
        }

        // query_roms_all ya devuelve deduplicado y ordenado; evitar repetir el trabajo si no hubo nuevos hits
        let final_list = if added_any {
            let mut dedup = deduplicate_rom_entries(results);
            sort_rom_entries(&mut dedup, &query);
            dedup
        } else {
            results
        };
        let page = query.page.unwrap_or(1);
        let page_size = query.page_size.or(query.limit).unwrap_or(60);
        Ok(paginate_rom_entries(final_list, page, page_size))
    })
    .await
}

/// Búsqueda paginada combinando biblioteca local SQLite + caché RAM + fuentes remotas en paralelo.
#[tauri::command]
async fn search_roms_paged(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> Result<PagedRomResults, String> {
    let cfg = state.cfg();
    let page = query.page.unwrap_or(1);
    let page_size = query.page_size.or(query.limit).unwrap_or(60);

    if query.only_local || query.only_favorites {
        let db = state.db.clone();
        let q_clone = query.clone();
        let all = run_blocking(move || {
            db.with_read_conn(|c| query_roms_all(c, &q_clone))
                .map_err(|e| e.to_string())
        })
        .await?;
        return Ok(paginate_rom_entries(all, page, page_size));
    }

    let cache_key = build_search_cache_key(&query);
    if !query.text.trim().is_empty() {
        if let Ok(guard) = state.search_cache.read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(paginate_rom_entries(cached.clone(), page, page_size));
                }
            }
        }
    }

    let db_r = state.db.clone();
    let q_local = query.clone();
    let mut results = run_blocking(move || {
        db_r.with_read_conn(|c| query_roms_all(c, &q_local))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap_or_default();

    let source_filter = query.source.as_deref().unwrap_or("all");

    // Si no hay texto de búsqueda y ya tenemos catálogo local poblado, paginar al instante sin re-consultar redes
    if query.text.trim().is_empty() && source_filter == "all" && results.len() >= 24 {
        return Ok(paginate_rom_entries(results, page, page_size));
    }

    let run_ia = cfg.sources.enable_archive_org && (source_filter == "all" || source_filter == "archive_org");
    let run_retro = cfg.sources.enable_retrostic && (source_filter == "all" || source_filter == "retrostic");
    let run_rf = cfg.sources.enable_romsfun && (source_filter == "all" || source_filter == "romsfun");
    let run_vimm = cfg.sources.enable_vimm && (source_filter == "all" || source_filter == "vimm");
    let run_wow = cfg.sources.enable_wowroms && (source_filter == "all" || source_filter == "wowroms");
    let run_jf = source_filter == "all" || source_filter == "json_feeds";
    let run_mv = cfg.sources.enable_minerva && (source_filter == "all" || source_filter == "minerva");

    let ia = ArchiveOrgSource::with_shared(
        state.http_client.clone(),
        state.db.clone(),
        &cfg,
        state.archive_cache.clone(),
    );
    let retro = RetrosticSource::new(state.http_client.clone());
    let rf = RomsFunSource::new(state.http_client.clone());
    let vimm = VimmSource::new(state.http_client.clone());
    let wow = WowRomsSource::new(state.http_client.clone());
    let jf = JsonFeedSource::with_client(state.http_client.clone(), state.db.clone(), &cfg);
    let mv = MinervaSource::with_client(state.http_client.clone(), &cfg);

    let src_timeout = Duration::from_millis(3500);
    let (ia_res, retro_res, rf_res, vimm_res, wow_res, jf_res, mv_res) = tokio::join!(
        async {
            if run_ia {
                tokio::time::timeout(src_timeout, ia.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_retro {
                tokio::time::timeout(src_timeout, retro.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_rf {
                tokio::time::timeout(src_timeout, rf.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_vimm {
                tokio::time::timeout(src_timeout, vimm.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_wow {
                tokio::time::timeout(src_timeout, wow.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_jf {
                tokio::time::timeout(src_timeout, jf.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_mv {
                tokio::time::timeout(src_timeout, mv.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        }
    );

    let mut all_remotes = Vec::new();
    all_remotes.extend(jf_res);
    all_remotes.extend(retro_res);
    all_remotes.extend(ia_res);
    all_remotes.extend(vimm_res);
    all_remotes.extend(mv_res);
    all_remotes.extend(rf_res);
    all_remotes.extend(wow_res);

    if cfg.sources.enable_lolroms
        && (source_filter == "lolroms"
            || (source_filter == "all" && results.len() + all_remotes.len() < 12 && !query.text.trim().is_empty()))
    {
        let lr = LolRomsSource::with_client(state.http_client.clone(), &cfg);
        if let Ok(Ok(remotes)) = tokio::time::timeout(src_timeout, lr.search(&query)).await {
            all_remotes.extend(remotes);
        }
    }

    let mut added_any = false;
    if !all_remotes.is_empty() {
        let db_w = state.db.clone();
        if let Ok(entries) = run_blocking(move || {
            db_w.with_conn_mut(|c| upsert_remote_roms_batch(c, &all_remotes))
                .map_err(|e| e.to_string())
        })
        .await
        {
            let existing_ids: std::collections::HashSet<String> =
                results.iter().map(|x| x.id.clone()).collect();
            for entry in entries {
                if !existing_ids.contains(&entry.id) {
                    results.push(entry);
                    added_any = true;
                }
            }
        }
    }

    let dedup = if added_any {
        let mut d = deduplicate_rom_entries(results);
        sort_rom_entries(&mut d, &query);
        d
    } else {
        results
    };

    if !query.text.trim().is_empty() && !dedup.is_empty() {
        if let Ok(mut guard) = state.search_cache.write() {
            if guard.len() > 128 {
                guard.retain(|_, (ts, _)| ts.elapsed() < SEARCH_CACHE_TTL);
            }
            guard.insert(cache_key, (Instant::now(), dedup.clone()));
        }
    }

    Ok(paginate_rom_entries(dedup, page, page_size))
}

/// Búsqueda local instantánea en SQLite + cachés RAM precargadas (<10 ms, sin red).
#[tauri::command]
async fn search_local_roms(state: State<'_, AppState>, query: SearchQuery) -> Result<Vec<RomEntry>, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    let client = state.http_client.clone();
    let archive_cache = state.archive_cache.clone();

    run_blocking(move || {
        let mut results = db
            .with_read_conn(|c| query_roms(c, &query))
            .map_err(|e| e.to_string())?;

        if !query.only_local && !query.only_favorites {
            let source_filter = query.source.as_deref().unwrap_or("all");
            let mut ram_hits = Vec::new();
            if source_filter == "all" || source_filter == "archive_org" {
                let ia = ArchiveOrgSource::with_shared(client.clone(), db.clone(), &cfg, archive_cache);
                ram_hits.extend(ia.search_memory_cache(&query));
            }
            if source_filter == "all" || source_filter == "json_feeds" {
                let jf = JsonFeedSource::with_client(client, db.clone(), &cfg);
                ram_hits.extend(jf.search_memory_cache(&query));
            }
            if !ram_hits.is_empty() {
                if let Ok(entries) = db.with_conn_mut(|c| upsert_remote_roms_batch(c, &ram_hits)) {
                    for entry in entries {
                        if !results.iter().any(|x| x.id == entry.id) {
                            results.push(entry);
                        }
                    }
                }
            }
        }

        let limit = query.limit.unwrap_or(60).min(200);
        results = deduplicate_rom_entries(results);
        results.truncate(limit);
        Ok(results)
    })
    .await
}

#[tauri::command]
fn get_preload_status(state: State<'_, AppState>) -> PreloadStatus {
    state
        .preload_status
        .read()
        .map(|s| s.clone())
        .unwrap_or_default()
}

/// Busca ROMs combinando biblioteca local SQLite + caché RAM + fuentes remotas en paralelo (timeout 3.5s).
#[tauri::command]
async fn search_roms(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> Result<Vec<RomEntry>, String> {
    let cfg = state.cfg();

    if query.only_local || query.only_favorites {
        let db = state.db.clone();
        let q_clone = query.clone();
        return run_blocking(move || {
            db.with_read_conn(|c| query_roms(c, &q_clone))
                .map_err(|e| e.to_string())
        })
        .await;
    }

    let cache_key = build_search_cache_key(&query);
    if !query.text.trim().is_empty() {
        if let Ok(guard) = state.search_cache.read() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
    }

    let db_r = state.db.clone();
    let q_local = query.clone();
    let mut results = run_blocking(move || {
        db_r.with_read_conn(|c| query_roms(c, &q_local))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap_or_default();

    let source_filter = query.source.as_deref().unwrap_or("all");

    // Si no hay texto de búsqueda y ya tenemos >= 24 ROMs locales para el filtro, responder al instante
    if query.text.trim().is_empty() && source_filter == "all" && results.len() >= 24 {
        return Ok(results);
    }

    let run_ia = cfg.sources.enable_archive_org && (source_filter == "all" || source_filter == "archive_org");
    let run_retro = cfg.sources.enable_retrostic && (source_filter == "all" || source_filter == "retrostic");
    let run_rf = cfg.sources.enable_romsfun && (source_filter == "all" || source_filter == "romsfun");
    let run_vimm = cfg.sources.enable_vimm && (source_filter == "all" || source_filter == "vimm");
    let run_wow = cfg.sources.enable_wowroms && (source_filter == "all" || source_filter == "wowroms");
    let run_jf = source_filter == "all" || source_filter == "json_feeds";
    let run_mv = cfg.sources.enable_minerva && (source_filter == "all" || source_filter == "minerva");

    let ia = ArchiveOrgSource::with_shared(
        state.http_client.clone(),
        state.db.clone(),
        &cfg,
        state.archive_cache.clone(),
    );
    let retro = RetrosticSource::new(state.http_client.clone());
    let rf = RomsFunSource::new(state.http_client.clone());
    let vimm = VimmSource::new(state.http_client.clone());
    let wow = WowRomsSource::new(state.http_client.clone());
    let jf = JsonFeedSource::with_client(state.http_client.clone(), state.db.clone(), &cfg);
    let mv = MinervaSource::with_client(state.http_client.clone(), &cfg);

    // Timeout agresivo por fuente (3.5s) para respuestas rápidas sin quedar colgado por una sola fuente lenta
    let src_timeout = Duration::from_millis(3500);
    let (ia_res, retro_res, rf_res, vimm_res, wow_res, jf_res, mv_res) = tokio::join!(
        async {
            if run_ia {
                tokio::time::timeout(src_timeout, ia.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_retro {
                tokio::time::timeout(src_timeout, retro.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_rf {
                tokio::time::timeout(src_timeout, rf.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_vimm {
                tokio::time::timeout(src_timeout, vimm.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_wow {
                tokio::time::timeout(src_timeout, wow.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_jf {
                tokio::time::timeout(src_timeout, jf.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if run_mv {
                tokio::time::timeout(src_timeout, mv.search(&query))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        }
    );

    let mut all_remotes = Vec::new();
    all_remotes.extend(jf_res);
    all_remotes.extend(retro_res);
    all_remotes.extend(ia_res);
    all_remotes.extend(vimm_res);
    all_remotes.extend(mv_res);
    all_remotes.extend(rf_res);
    all_remotes.extend(wow_res);

    // Fallback adicional a LoLROMs cuando se pide explícitamente o faltan resultados
    if cfg.sources.enable_lolroms
        && (source_filter == "lolroms"
            || (source_filter == "all" && results.len() + all_remotes.len() < 12 && !query.text.trim().is_empty()))
    {
        let lr = LolRomsSource::with_client(state.http_client.clone(), &cfg);
        if let Ok(Ok(remotes)) = tokio::time::timeout(src_timeout, lr.search(&query)).await {
            all_remotes.extend(remotes);
        }
    }

    if !all_remotes.is_empty() {
        if let Ok(entries) = state
            .db
            .with_conn_mut(|c| upsert_remote_roms_batch(c, &all_remotes))
        {
            for entry in entries {
                if !results.iter().any(|x| x.id == entry.id) {
                    results.push(entry);
                }
            }
        }
    }

    let limit = query.limit.unwrap_or(60).min(200);
    results = deduplicate_rom_entries(results);
    results.truncate(limit);

    if !query.text.trim().is_empty() && !results.is_empty() {
        if let Ok(mut guard) = state.search_cache.write() {
            if guard.len() > 128 {
                guard.retain(|_, (ts, _)| ts.elapsed() < SEARCH_CACHE_TTL);
            }
            guard.insert(cache_key, (Instant::now(), results.clone()));
        }
    }
    Ok(results)
}

#[tauri::command]
async fn get_rom_detail(state: State<'_, AppState>, rom_id: String) -> Result<RomEntry, String> {
    let db = state.db.clone();
    run_blocking(move || {
        db.with_read_conn(|c| {
            let rom = get_rom_by_id(c, &rom_id)?
                .ok_or_else(|| anyhow::anyhow!("ROM no encontrada: {rom_id}"))?;
            enrich_rom_with_group(c, rom)
        })
        .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn get_game_variants(
    state: State<'_, AppState>,
    rom_id: String,
) -> Result<Vec<RegionVariant>, String> {
    let db = state.db.clone();
    run_blocking(move || {
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        let has_ps1_bios = find_bios_for_console(&bios_dir, "ps1").is_some();
        db.with_read_conn(|c| db_get_game_variants(c, &rom_id, has_ps1_bios))
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn get_rom_discs(
    state: State<'_, AppState>,
    rom_id: String,
) -> Result<Vec<DiscOption>, String> {
    let db = state.db.clone();
    run_blocking(move || {
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        let has_ps1_bios = find_bios_for_console(&bios_dir, "ps1").is_some();
        db.with_read_conn(|c| get_discs_for_rom(c, &rom_id, has_ps1_bios))
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn enqueue_all_discs(
    app: AppHandle,
    state: State<'_, AppState>,
    rom_id: String,
) -> Result<Vec<DownloadTask>, String> {
    let db = state.db.clone();
    let dl = state.downloads.clone();
    let cfg = state.cfg();
    run_blocking(move || {
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        let has_ps1_bios = find_bios_for_console(&bios_dir, "ps1").is_some();
        let discs = db
            .with_conn(|c| get_discs_for_rom(c, &rom_id, has_ps1_bios))
            .map_err(|e| e.to_string())?;
        let playable_ids: Vec<String> = discs
            .into_iter()
            .filter(|d| !d.is_bonus && !d.is_downloaded)
            .map(|d| d.rom_id)
            .collect();
        let targets = if playable_ids.is_empty() {
            vec![rom_id]
        } else {
            playable_ids
        };
        let mut tasks = Vec::with_capacity(targets.len());
        for id in targets {
            let t = dl.enqueue(app.clone(), cfg.clone(), &id).map_err(|e| e.to_string())?;
            tasks.push(t);
        }
        Ok(tasks)
    })
    .await
}

#[tauri::command]
async fn toggle_favorite(state: State<'_, AppState>, rom_id: String) -> Result<bool, String> {
    let db = state.db.clone();
    run_blocking(move || db.with_conn(|c| db_toggle_favorite(c, &rom_id)).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn delete_local_rom(state: State<'_, AppState>, rom_id: String) -> Result<String, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    run_blocking(move || {
        let rom = db
            .with_conn(|c| get_rom_by_id(c, &rom_id))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ROM no encontrada".to_string())?;

        let mut freed = 0u64;
        if let Some(ref lp) = rom.local_path {
            let p = Path::new(lp);
            if p.exists() {
                freed = freed.saturating_add(p.metadata().map(|m| m.len()).unwrap_or(0));
                std::fs::remove_file(p).map_err(|e| format!("No se pudo borrar el archivo: {e}"))?;
            }
        }

        // Limpiar también cualquier archivo temporal .part residual
        let part_path = AppConfig::expand_path(&cfg.paths.downloads_dir)
            .join(&rom.console)
            .join(format!("{}.part", rom.file_name));
        if part_path.exists() {
            freed = freed.saturating_add(part_path.metadata().map(|m| m.len()).unwrap_or(0));
            let _ = std::fs::remove_file(part_path);
        }

        db.with_conn(|c| clear_local_rom_file(c, &rom_id))
            .map_err(|e| e.to_string())?;

        Ok(format!(
            "Archivo local eliminado ({} liberados)",
            format_bytes_short(freed)
        ))
    })
    .await
}

#[tauri::command]
async fn enqueue_download(
    app: AppHandle,
    state: State<'_, AppState>,
    rom_id: String,
) -> Result<DownloadTask, String> {
    let dl = state.downloads.clone();
    let cfg = state.cfg();
    run_blocking(move || dl.enqueue(app, cfg, &rom_id).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn get_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadTask>, String> {
    let dl = state.downloads.clone();
    run_blocking(move || dl.list().map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn pause_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    let dl = state.downloads.clone();
    run_blocking(move || dl.pause(&app, &download_id).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadTask, String> {
    let dl = state.downloads.clone();
    let cfg = state.cfg();
    run_blocking(move || dl.resume(app, cfg, &download_id).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn cancel_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    let dl = state.downloads.clone();
    let cfg = state.cfg();
    run_blocking(move || dl.cancel(&app, &cfg, &download_id).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn retry_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadTask, String> {
    let dl = state.downloads.clone();
    let cfg = state.cfg();
    run_blocking(move || dl.retry(app, cfg, &download_id).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn clear_downloads(state: State<'_, AppState>) -> Result<usize, String> {
    let dl = state.downloads.clone();
    run_blocking(move || dl.clear_finished().map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn sync_openvgdb(state: State<'_, AppState>) -> Result<String, String> {
    let cfg = state.cfg();
    let msg = run_sync_openvgdb(&state.http_client, &cfg)
        .await
        .map_err(|e| e.to_string())?;
    let ov_path = crate::metadata::openvgdb::openvgdb_path(&cfg);
    let db = state.db.clone();
    let filled = run_blocking(move || {
        crate::metadata::openvgdb::backfill_metadata_from_openvgdb(&db, &ov_path)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap_or(0);
    Ok(format!("{msg} · {filled} juegos enriquecidos con descripción"))
}

#[tauri::command]
async fn export_retroarch_playlists(state: State<'_, AppState>) -> Result<PlaylistSyncResult, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    run_blocking(move || run_export_playlists(&db, &cfg).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn import_retroarch_playlist(state: State<'_, AppState>, file_path: String) -> Result<usize, String> {
    let db = state.db.clone();
    run_blocking(move || run_import_playlist(&db, Path::new(&file_path)).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn verify_rom(state: State<'_, AppState>, rom_id: String) -> Result<VerificationResult, String> {
    let rom = state
        .db
        .with_conn(|c| get_rom_by_id(c, &rom_id))
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "ROM no encontrada".to_string())?;
    let local_path = rom
        .local_path
        .ok_or_else(|| "Esta ROM aún no está descargada en local".to_string())?;
    verify_and_organize_rom(&state.db, &state.cfg(), &rom_id, Path::new(&local_path))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_dats(
    state: State<'_, AppState>,
    console: Option<String>,
) -> Result<Vec<DatSyncResult>, String> {
    let cfg = state.cfg();
    let dats_dir = AppConfig::expand_path(&cfg.paths.dats_dir);
    let targets: Vec<String> = match console {
        Some(c) if !c.is_empty() && c != "all" => vec![c],
        _ => all_consoles().iter().map(|m| m.id.to_string()).collect(),
    };

    let futs = targets.iter().map(|cid| {
        sync_console_dat_with_client(&state.http_client, &state.db, &dats_dir, cid)
    });
    Ok(futures_util::future::join_all(futs).await)
}

#[tauri::command]
async fn import_dat_file(
    state: State<'_, AppState>,
    console: String,
    file_path: String,
) -> Result<usize, String> {
    let db = state.db.clone();
    run_blocking(move || import_local_dat(&db, &console, Path::new(&file_path)).map_err(|e| e.to_string())).await
}

#[tauri::command]
async fn scan_library(state: State<'_, AppState>) -> Result<ScanResult, String> {
    scan_local_library(&state.db, &state.cfg())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_local_roms(
    state: State<'_, AppState>,
    paths: Vec<String>,
    console_override: Option<String>,
    copy_to_library: bool,
) -> Result<ImportLocalResult, String> {
    import_local_roms_with_client(
        &state.http_client,
        &state.db,
        &state.cfg(),
        paths,
        console_override,
        copy_to_library,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn fetch_rom_metadata(state: State<'_, AppState>, rom_id: String) -> Result<RomEntry, String> {
    enrich_rom_metadata_with_client(&state.http_client, &state.db, &state.cfg(), &rom_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn resolve_rom_cover(state: State<'_, AppState>, rom_id: String) -> Result<RomEntry, String> {
    run_resolve_rom_cover(&state.http_client, &state.db, &state.cfg(), &rom_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn repair_boxarts(state: State<'_, AppState>) -> Result<BoxartRepairResult, String> {
    run_repair_all_boxarts(&state.http_client, &state.db)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn launch_rom(
    state: State<'_, AppState>,
    rom_id: String,
    save_state: Option<String>,
) -> Result<String, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    run_blocking(move || {
        let rom = db
            .with_conn(|c| get_rom_by_id(c, &rom_id))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ROM no encontrada".to_string())?;
        let local_path = rom
            .local_path
            .ok_or_else(|| "Descarga la ROM antes de lanzarla".to_string())?;

        if cfg
            .emulators
            .get(&rom.console)
            .map(|e| e.command == "romvault-integrated")
            .unwrap_or(false)
        {
            return Ok(format!(
                "Motor integrado listo para {} — abre la vista de reproducción para jugar.",
                rom.clean_title
            ));
        }

        let msg = launch_emulator(&cfg, &rom.console, &local_path, save_state.as_deref())
            .map_err(|e| e.to_string())?;

        let _ = db.with_conn(|c| crate::db::queries::mark_rom_played(c, &rom_id));
        Ok(msg)
    })
    .await
}

#[tauri::command]
async fn list_save_states(state: State<'_, AppState>, rom_id: String) -> Result<Vec<SaveStateInfo>, String> {
    let db = state.db.clone();
    run_blocking(move || {
        let rom = db
            .with_conn(|c| get_rom_by_id(c, &rom_id))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ROM no encontrada".to_string())?;
        let Some(lp) = rom.local_path else {
            return Ok(Vec::new());
        };
        Ok(list_save_states_for_rom(&lp))
    })
    .await
}

#[tauri::command]
async fn detect_emulators() -> Result<Vec<DetectedEmulator>, String> {
    run_blocking(|| Ok(detect_installed_emulators())).await
}

#[tauri::command]
async fn apply_emudeck_profile(state: State<'_, AppState>) -> Result<EmuDeckApplyResult, String> {
    let cfg_arc = state.config.clone();
    let mut cfg = state.cfg();
    run_blocking(move || {
        let home = dirs::home_dir().ok_or_else(|| "No se pudo determinar $HOME".to_string())?;
        let res = apply_emudeck_profile_to_home(&home, &mut cfg, true).map_err(|e| e.to_string())?;
        cfg.save().map_err(|e| e.to_string())?;
        if let Ok(mut guard) = cfg_arc.write() {
            *guard = cfg;
        }
        Ok(res)
    })
    .await
}

#[tauri::command]
async fn download_retroarch_cores() -> Result<CoreDownloadResult, String> {
    let home = dirs::home_dir().ok_or_else(|| "No se pudo determinar $HOME".to_string())?;
    let target_dirs = vec![
        home.join(".config/retroarch/cores"),
        home.join(".var/app/org.libretro.RetroArch/config/retroarch/cores"),
    ];
    download_retroarch_cores_to(&target_dirs)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_emulator_flatpak(app_id: String) -> Result<String, String> {
    run_install_emulator_flatpak(&app_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_json_feed(
    state: State<'_, AppState>,
    url: String,
) -> Result<JsonFeedTestResult, String> {
    let jf = JsonFeedSource::with_client(state.http_client.clone(), state.db.clone(), &state.cfg());
    jf.test_feed(&url).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn get_player_port(state: State<'_, AppState>) -> u16 {
    state.player_port
}

#[tauri::command]
async fn precache_wasm_cores(state: State<'_, AppState>) -> Result<String, String> {
    let wasm_msg = precache_all_wasm_cores(&state.http_client, &state.cfg()).await?;
    let native_msg = precache_all_native_cores(&state.http_client).await?;
    Ok(format!("{wasm_msg} · {native_msg}"))
}

#[tauri::command]
async fn start_native_player(
    app: AppHandle,
    state: State<'_, AppState>,
    rom_id: String,
    save_state: Option<String>,
    fullscreen: Option<bool>,
) -> Result<NativeSessionStatus, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    let rom_id_q = rom_id.clone();
    let rom = run_blocking(move || {
        db.with_conn(|c| get_rom_by_id(c, &rom_id_q))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ROM no encontrada".to_string())
    })
    .await?;

    let local_path = rom
        .local_path
        .clone()
        .ok_or_else(|| "Descarga la ROM antes de iniciarla".to_string())?;
    let mut rom_path = std::path::PathBuf::from(&local_path);
    if !rom_path.exists() {
        return Err(format!("El archivo ROM no existe en disco: {local_path}"));
    }

    // Si el juego es multidisco y tiene >= 2 discos en disco, generar/usar su playlist .m3u
    // para que el núcleo Libretro exponga cambio de disco nativo (RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE)
    if matches!(rom.console.as_str(), "ps1" | "dreamcast" | "ps2") {
        if let Ok(Some(m3u)) = crate::verify::organizer::generate_multidisc_m3u(&state.db, &rom.id) {
            if m3u.exists() {
                rom_path = m3u;
            }
        }
    }

    let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    let bios_dir = home.join("Games/BIOS");
    let saves_dir = home.join("Games/Saves/romvault");
    let states_dir = home.join("Games/States/romvault");

    let spec = native_core_for_console(&rom.console, &rom.file_name, &bios_dir).ok_or_else(|| {
        format!(
            "No hay motor Libretro nativo asignado para {} ({})",
            rom.console, rom.file_name
        )
    })?;

    let _ = app.emit(
        "native-player-event",
        serde_json::json!({
            "rom_id": rom.id,
            "event": "downloading_core",
            "message": format!("Preparando motor integrado {}…", spec.engine_label)
        }),
    );

    let core_path = ensure_native_core_file(&state.http_client, spec.file_name)
        .await
        .map_err(|e| format!("No se pudo descargar el motor {}: {e}", spec.file_name))?;

    let run_args = NativeRunArgs {
        console: rom.console.clone(),
        core_id: spec.core_id.to_string(),
        core_path,
        rom_path,
        rom_id: rom.id.clone(),
        title: rom.clean_title.clone(),
        bios_dir,
        saves_dir,
        states_dir,
        load_state: save_state.filter(|s| !s.is_empty()).map(std::path::PathBuf::from),
        fullscreen: fullscreen.unwrap_or(cfg.general.fullscreen),
        embedded: true,
        frame_port: None,
        volume: effective_volume(&cfg.emulation),
        smoke_frames: None,
        dump_frame: None,
    };

    let status = spawn_embedded_native_session(Some(app), &run_args).map_err(|e| e.to_string())?;
    let _ = state
        .db
        .with_conn(|c| crate::db::queries::mark_rom_played(c, &rom.id));
    Ok(status)
}

#[tauri::command]
fn stop_native_player() -> Result<String, String> {
    stop_native_session().map_err(|e| e.to_string())
}

#[tauri::command]
fn native_player_command(command: String) -> Result<String, String> {
    let allowed = [
        "SAVE_STATE",
        "LOAD_STATE",
        "TOGGLE_FULLSCREEN",
        "QUIT",
        "DISK_NEXT",
        "DISK_PREV",
    ];
    let valid_vol = command
        .strip_prefix("VOLUME ")
        .and_then(|v| v.trim().parse::<u8>().ok())
        .is_some_and(|v| v <= 100);
    let valid_disk_set = command
        .strip_prefix("DISK_SET ")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .is_some_and(|v| v < 32);
    if !allowed.contains(&command.as_str()) && !valid_vol && !valid_disk_set {
        return Err(format!("Comando no permitido: {command}"));
    }
    send_native_command(&command).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_native_player_status() -> NativeSessionStatus {
    get_native_session_status()
}

#[tauri::command]
async fn get_storage_summary(state: State<'_, AppState>) -> Result<StorageSummary, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    run_blocking(move || {
        let roms_dir = AppConfig::expand_path(&cfg.paths.roms_dir);
        let dl_dir = AppConfig::expand_path(&cfg.paths.downloads_dir);
        let media_dir = AppConfig::expand_path(&cfg.paths.media_dir);
        let ejs_dir = AppConfig::expand_path(&cfg.paths.dats_dir)
            .parent()
            .map(|p| p.join("ejs-cache"))
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp/romvault/ejs-cache"));
        let native_cores_dir = crate::player::cores::native_cores_dir();
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        let db_path = AppConfig::expand_path(&cfg.paths.db_path);

        let mut temps = Vec::new();
        collect_temp_download_files(&dl_dir, &mut temps);
        let downloads_temp_bytes: u64 = temps.iter().map(|(_, s)| *s).sum();
        let orphan_parts_count = temps.len();

        let missing_local_roms = db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT local_path FROM roms WHERE local_path IS NOT NULL AND local_path != ''",
                )?;
                let mut missing = 0usize;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                for r in rows {
                    if let Ok(lp) = r {
                        if !Path::new(&lp).exists() {
                            missing += 1;
                        }
                    }
                }
                Ok(missing)
            })
            .unwrap_or(0);

        Ok(StorageSummary {
            roms_bytes: dir_size_bytes(&roms_dir),
            downloads_temp_bytes,
            media_bytes: dir_size_bytes(&media_dir),
            ejs_cache_bytes: dir_size_bytes(&ejs_dir).saturating_add(dir_size_bytes(&native_cores_dir)),
            bios_bytes: dir_size_bytes(&bios_dir),
            db_bytes: db_path.metadata().map(|m| m.len()).unwrap_or(0),
            orphan_parts_count,
            missing_local_roms,
        })
    })
    .await
}

#[tauri::command]
async fn cleanup_storage(state: State<'_, AppState>) -> Result<StorageCleanupResult, String> {
    let db = state.db.clone();
    let cfg = state.cfg();
    run_blocking(move || {
        let dl_dir = AppConfig::expand_path(&cfg.paths.downloads_dir);
        let mut temps = Vec::new();
        collect_temp_download_files(&dl_dir, &mut temps);

        let mut freed_bytes = 0u64;
        let mut orphan_parts_removed = 0usize;
        for (p, sz) in temps {
            if std::fs::remove_file(&p).is_ok() {
                freed_bytes = freed_bytes.saturating_add(sz);
                orphan_parts_removed += 1;
            }
        }

        let (stale_paths_cleaned, expired_caches_removed) = db
            .with_conn(|conn| {
                let stale = prune_missing_local_files(conn).unwrap_or(0);
                let exp = purge_expired_caches(conn, 60 * 60 * 24 * 30).unwrap_or(0);
                let _ = optimize_database(conn);
                Ok((stale, exp))
            })
            .unwrap_or((0, 0));

        let message = format!(
            "Limpieza completada: {} liberados ({} temporales, {} rutas huérfanas, {} cachés expiradas) y SQLite optimizado",
            format_bytes_short(freed_bytes),
            orphan_parts_removed,
            stale_paths_cleaned,
            expired_caches_removed
        );

        Ok(StorageCleanupResult {
            freed_bytes,
            orphan_parts_removed,
            stale_paths_cleaned,
            expired_caches_removed,
            message,
        })
    })
    .await
}

#[tauri::command]
async fn get_bios_status() -> Result<Vec<BiosStatusEntry>, String> {
    run_blocking(|| {
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        Ok(list_bios_status(&bios_dir))
    })
    .await
}

#[tauri::command]
async fn install_open_source_bios(state: State<'_, AppState>) -> Result<BiosInstallResult, String> {
    let bios_dir = dirs::home_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("Games/BIOS");
    run_install_open_source_bios(&state.http_client, &bios_dir)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_player_info(state: State<'_, AppState>, rom_id: String) -> Result<PlayerInfo, String> {
    let db = state.db.clone();
    let port = state.player_port;
    let emulation = state.cfg().emulation;
    run_blocking(move || {
        let rom = db
            .with_read_conn(|c| get_rom_by_id(c, &rom_id))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ROM no encontrada".to_string())?;
        let is_downloaded = rom
            .local_path
            .as_deref()
            .map(|p| Path::new(p).exists())
            .unwrap_or(false);
        let bios_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Games/BIOS");
        let has_bios = if rom.console == "ds" {
            has_full_nds_bios(&bios_dir)
        } else {
            find_bios_for_console(&bios_dir, &rom.console).is_some()
        };
        Ok(build_player_info_for_rom_with_config(
            port,
            &rom.id,
            &rom.console,
            &rom.file_name,
            is_downloaded,
            has_bios,
            &emulation,
        ))
    })
    .await
}

#[tauri::command]
async fn get_my_list(state: State<'_, AppState>) -> Result<MyListData, String> {
    let db = state.db.clone();
    run_blocking(move || {
        db.with_read_conn(|c| {
            let continue_playing = get_recent_roms(c, 30)?;
            let favorites = get_favorite_roms(c, 60)?;
            let downloaded = get_downloaded_roms(c, 60)?;
            Ok(MyListData {
                continue_playing,
                favorites,
                downloaded,
            })
        })
        .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn check_sources_health(state: State<'_, AppState>) -> Result<Vec<SourceHealth>, String> {
    let cfg = state.cfg();
    let ia = ArchiveOrgSource::with_shared(
        state.http_client.clone(),
        state.db.clone(),
        &cfg,
        state.archive_cache.clone(),
    );
    let retro = RetrosticSource::new(state.http_client.clone());
    let rf = RomsFunSource::new(state.http_client.clone());
    let vimm = VimmSource::new(state.http_client.clone());
    let wow = WowRomsSource::new(state.http_client.clone());
    let jf = JsonFeedSource::with_client(state.http_client.clone(), state.db.clone(), &cfg);
    let mv = MinervaSource::with_client(state.http_client.clone(), &cfg);
    let lr = LolRomsSource::with_client(state.http_client.clone(), &cfg);

    let timeout_dur = std::time::Duration::from_secs(4);
    let wrap = |id: &'static str, name: &'static str, res: Result<SourceHealth, tokio::time::error::Elapsed>| {
        res.unwrap_or_else(|_| SourceHealth {
            id: id.to_string(),
            name: name.to_string(),
            available: false,
            latency_ms: Some(4000),
            message: "Tiempo de espera agotado (>4s)".to_string(),
        })
    };

    let (ia_h, retro_h, rf_h, vimm_h, wow_h, jf_h, mv_h, lr_h) = tokio::join!(
        tokio::time::timeout(timeout_dur, ia.health_check()),
        tokio::time::timeout(timeout_dur, retro.health_check()),
        tokio::time::timeout(timeout_dur, rf.health_check()),
        tokio::time::timeout(timeout_dur, vimm.health_check()),
        tokio::time::timeout(timeout_dur, wow.health_check()),
        tokio::time::timeout(timeout_dur, jf.health_check()),
        tokio::time::timeout(timeout_dur, mv.health_check()),
        tokio::time::timeout(timeout_dur, lr.health_check())
    );
    Ok(vec![
        wrap(ia.id(), ia.name(), ia_h),
        wrap(retro.id(), retro.name(), retro_h),
        wrap(rf.id(), rf.name(), rf_h),
        wrap(vimm.id(), vimm.name(), vimm_h),
        wrap(wow.id(), wow.name(), wow_h),
        wrap(jf.id(), jf.name(), jf_h),
        wrap(mv.id(), mv.name(), mv_h),
        wrap(lr.id(), lr.name(), lr_h),
    ])
}

#[tauri::command]
async fn import_minerva_torrent(state: State<'_, AppState>, file_path: String) -> Result<String, String> {
    let cfg = state.cfg();
    run_blocking(move || {
        let src = Path::new(&file_path);
        if !src.exists() {
            return Err(format!("Archivo no encontrado: {file_path}"));
        }
        let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
        let files = parse_torrent_files(&bytes).map_err(|e| e.to_string())?;
        let torrents_dir = AppConfig::expand_path(&cfg.paths.dats_dir)
            .parent()
            .map(|p| p.join("torrents"))
            .ok_or_else(|| "Ruta de torrents inválida".to_string())?;
        std::fs::create_dir_all(&torrents_dir).map_err(|e| e.to_string())?;
        let fname = src
            .file_name()
            .ok_or_else(|| "Nombre de torrent inválido".to_string())?;
        std::fs::copy(src, torrents_dir.join(fname)).map_err(|e| e.to_string())?;
        Ok(format!(
            "Torrent importado ({} archivos listos para descargar selectivamente con aria2c)",
            files.len()
        ))
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt().try_init();

    let cfg = AppConfig::load_or_create().unwrap_or_default();
    let _ = cfg.ensure_dirs();
    let db_path = AppConfig::expand_path(&cfg.paths.db_path);
    let db = Database::open(&db_path).expect("No se pudo abrir la base de datos SQLite de ROMVault");
    let start_fullscreen = cfg.general.fullscreen;
    let http_client = reqwest::Client::builder()
        .user_agent("ROMVault/0.4.6 (Linux; Wayland)")
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(12)
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_default();
    let download_client = crate::downloads::build_download_http_client();
    let downloads = DownloadManager::with_clients(
        db.clone(),
        download_client.clone(),
        http_client.clone(),
        cfg.downloads.max_concurrent,
    );
    let downloads_for_exit = downloads.clone();
    let archive_cache = new_memory_cache();
    let search_cache: SearchResultCache = Arc::new(RwLock::new(HashMap::new()));
    let preload_status = Arc::new(RwLock::new(PreloadStatus {
        running: true,
        done: false,
        completed_steps: 0,
        total_steps: 3,
        indexed_roms: 0,
        message: "Iniciando precarga en segundo plano…".to_string(),
    }));
    let bg_cfg = cfg.clone();
    let config_arc = Arc::new(RwLock::new(cfg));
    let player_port = tauri::async_runtime::block_on(start_player_server(
        db.clone(),
        download_client.clone(),
        config_arc.clone(),
    ));

    let bg_db = db.clone();
    let bg_client = http_client.clone();
    let bg_dl_client = download_client.clone();
    let bg_archive_cache = archive_cache.clone();
    let bg_preload = preload_status.clone();

    let app_state = AppState {
        config: config_arc,
        db,
        downloads,
        http_client,
        archive_cache,
        search_cache,
        preload_status,
        player_port,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .setup(move |app| {
            if let Some(win) = app.get_webview_window("main") {
                if start_fullscreen {
                    let _ = win.set_fullscreen(true);
                }
                // Habilitar AutoplayPolicy::Allow y WebAudio sin gesto previo en WebKitGTK 4.1 (Linux)
                // para que los 7 cores WASM arranquen con AudioContext `running@44100` al instante.
                #[cfg(target_os = "linux")]
                {
                    let _ = win.with_webview(|wv| {
                        use gtk::gdk::{EventType, ModifierType};
                        use gtk::glib::Propagation;
                        use gtk::prelude::WidgetExt;
                        use webkit2gtk::{
                            AutoplayPolicy, PolicyDecisionExt, PolicyDecisionType, SettingsExt,
                            WebViewExt, WebsitePolicies,
                        };
                        let inner = wv.inner();
                        // Bloquear zoom nativo (pinch-to-zoom con dos dedos en touchpad Wayland o Ctrl+rueda)
                        inner.set_zoom_level(1.0);
                        inner.connect_zoom_level_notify(|view| {
                            if (view.zoom_level() - 1.0).abs() > 0.001 {
                                view.set_zoom_level(1.0);
                            }
                        });
                        inner.connect_event(|_widget, ev| {
                            match ev.event_type() {
                                EventType::TouchpadPinch => Propagation::Stop,
                                EventType::Scroll => {
                                    if ev
                                        .state()
                                        .map(|s| s.contains(ModifierType::CONTROL_MASK))
                                        .unwrap_or(false)
                                    {
                                        Propagation::Stop
                                    } else {
                                        Propagation::Proceed
                                    }
                                }
                                _ => Propagation::Proceed,
                            }
                        });
                        if let Some(settings) = WebViewExt::settings(&inner) {
                            settings.set_media_playback_requires_user_gesture(false);
                            settings.set_enable_webaudio(true);
                            settings.set_enable_webgl(true);
                        }
                        inner.connect_decide_policy(|_view, decision, decision_type| {
                            if decision_type == PolicyDecisionType::NavigationAction {
                                let policies = WebsitePolicies::builder()
                                    .autoplay(AutoplayPolicy::Allow)
                                    .build();
                                decision.use_with_policies(&policies);
                                return true;
                            }
                            false
                        });
                    });
                }
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                let emit_status = |st: &PreloadStatus| {
                    if let Ok(mut guard) = bg_preload.write() {
                        *guard = st.clone();
                    }
                    let _ = handle.emit("catalog-preload-progress", st);
                };

                let mut indexed = 0usize;

                // Mantenimiento ligero en hilo bloqueante (sin bloquear Tokio ni repetir recompute_all_game_keys)
                let db_maint = bg_db.clone();
                let (before_rows, last_repair_ts) = tokio::task::spawn_blocking(move || {
                    let _ = db_maint.with_conn(|c| {
                        let _ = prune_missing_local_files(c);
                        let _ = purge_expired_caches(c, 60 * 60 * 24 * 30);
                        Ok(())
                    });
                    db_maint
                        .with_read_conn(|c| {
                            let cnt: i64 = c
                                .query_row("SELECT COUNT(*) FROM roms", [], |r| r.get(0))
                                .unwrap_or(0);
                            let last_rep: i64 = get_setting_kv(c, "last_auto_boxart_repair_ts")
                                .ok()
                                .flatten()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                            Ok((cnt, last_rep))
                        })
                        .unwrap_or((0, 0))
                })
                .await
                .unwrap_or((0, 0));

                // Zero-setup en equipo limpio: asegurar BIOS open-source legales en segundo plano (no bloquea arranque)
                if let Some(home) = dirs::home_dir() {
                    let bios_dir = home.join("Games/BIOS");
                    let missing_oss_bios = ["openbios.bin", "gba_bios.bin", "gb_bios.bin", "gbc_bios.bin", "bios7.bin", "bios9.bin"]
                        .iter()
                        .any(|f| !bios_dir.join(f).exists());
                    if missing_oss_bios {
                        let bios_cli = bg_dl_client.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Ok(res) = run_install_open_source_bios(&bios_cli, &bios_dir).await {
                                tracing::info!("Zero-setup BIOS open-source: {}", res.message);
                            }
                        });
                    }
                }

                // Paso 1: Precargar índices de portadas Libretro PRIMERO en RAM (instantáneo desde SQLite)
                emit_status(&PreloadStatus {
                    running: true,
                    done: false,
                    completed_steps: 0,
                    total_steps: 3,
                    indexed_roms: 0,
                    message: "Cargando índices de portadas Libretro…".to_string(),
                });
                let cover_futs = all_consoles().iter().map(|meta| {
                    let cli = &bg_client;
                    let d = &bg_db;
                    let cid = meta.id;
                    async move {
                        let _ = crate::metadata::libretro_thumbs::ensure_console_index(cli, d, cid).await;
                    }
                });
                futures_util::future::join_all(cover_futs).await;

                // Paso 2: Precargar feeds JSON y colecciones Archive.org en paralelo con índices ya activos
                emit_status(&PreloadStatus {
                    running: true,
                    done: false,
                    completed_steps: 1,
                    total_steps: 3,
                    indexed_roms: 0,
                    message: "Precargando feeds JSON y colecciones Archive.org…".to_string(),
                });
                let jf = JsonFeedSource::with_client(bg_client.clone(), bg_db.clone(), &bg_cfg);
                let ia = ArchiveOrgSource::with_shared(
                    bg_client.clone(),
                    bg_db.clone(),
                    &bg_cfg,
                    bg_archive_cache,
                );
                let (jf_seed, ia_seed) = tokio::join!(
                    jf.warmup_all_feeds(35),
                    async {
                        if bg_cfg.sources.enable_archive_org {
                            ia.warmup_all_consoles(35).await
                        } else {
                            Vec::new()
                        }
                    }
                );
                let mut combined_seed = jf_seed;
                combined_seed.extend(ia_seed);
                if !combined_seed.is_empty() {
                    let db_seed = bg_db.clone();
                    if let Ok(Ok(n)) = tokio::task::spawn_blocking(move || {
                        db_seed.with_conn_mut(|c| upsert_remote_roms_batch_count(c, &combined_seed))
                    })
                    .await
                    {
                        indexed += n;
                    }
                }

                // Paso 3: Auditar portadas y OpenVGDB solo si entraron ROMs nuevas o pasaron >24h
                emit_status(&PreloadStatus {
                    running: true,
                    done: false,
                    completed_steps: 2,
                    total_steps: 3,
                    indexed_roms: indexed,
                    message: "Cargando descripciones y portadas…".to_string(),
                });

                let db_chk = bg_db.clone();
                let after_rows: i64 = tokio::task::spawn_blocking(move || {
                    db_chk
                        .with_read_conn(|c| {
                            Ok(c.query_row("SELECT COUNT(*) FROM roms", [], |r| r.get(0))
                                .unwrap_or(0))
                        })
                        .unwrap_or(0)
                })
                .await
                .unwrap_or(0);

                let now_ts = chrono::Utc::now().timestamp();
                let catalog_grew = after_rows > before_rows || before_rows == 0;
                if catalog_grew || now_ts - last_repair_ts > 60 * 60 * 24 {
                    let _ = run_repair_all_boxarts(&bg_client, &bg_db).await;
                    let db_ts = bg_db.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = db_ts.with_conn(|c| {
                            set_setting_kv(c, "last_auto_boxart_repair_ts", &now_ts.to_string())
                        });
                    })
                    .await;
                }

                if bg_cfg.metadata.use_openvgdb {
                    let ov_file = crate::metadata::openvgdb::openvgdb_path(&bg_cfg);
                    let just_downloaded = if !ov_file.exists() {
                        run_sync_openvgdb(&bg_client, &bg_cfg).await.is_ok()
                    } else {
                        false
                    };
                    let db_ov = bg_db.clone();
                    let last_ov_rows: i64 = tokio::task::spawn_blocking(move || {
                        db_ov
                            .with_read_conn(|c| {
                                Ok(get_setting_kv(c, "openvgdb_backfill_rows")
                                    .ok()
                                    .flatten()
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(-1))
                            })
                            .unwrap_or(-1)
                    })
                    .await
                    .unwrap_or(-1);

                    if just_downloaded || after_rows != last_ov_rows {
                        let db_bf = bg_db.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = crate::metadata::openvgdb::backfill_metadata_from_openvgdb(
                                &db_bf,
                                &ov_file,
                            );
                            let _ = db_bf.with_conn(|c| {
                                set_setting_kv(c, "openvgdb_backfill_rows", &after_rows.to_string())
                            });
                        })
                        .await;
                    }
                }

                emit_status(&PreloadStatus {
                    running: false,
                    done: true,
                    completed_steps: 3,
                    total_steps: 3,
                    indexed_roms: indexed,
                    message: format!("Catálogo precargado ({indexed} títulos listos)"),
                });
            });
            Ok(())
        })
        .on_window_event(move |_window, event| {
            if matches!(
                event,
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
            ) {
                downloads_for_exit.cancel_all();
                let _ = stop_native_session();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_consoles,
            get_stats,
            get_config,
            get_emulation_presets,
            get_effective_core_options,
            save_config,
            get_home_shelves,
            browse_console_roms,
            search_local_roms,
            search_local_roms_paged,
            search_roms,
            search_roms_paged,
            get_preload_status,
            get_rom_detail,
            get_game_variants,
            get_rom_discs,
            enqueue_all_discs,
            toggle_favorite,
            delete_local_rom,
            enqueue_download,
            get_downloads,
            pause_download,
            resume_download,
            cancel_download,
            retry_download,
            clear_downloads,
            verify_rom,
            sync_dats,
            import_dat_file,
            scan_library,
            import_local_roms,
            fetch_rom_metadata,
            resolve_rom_cover,
            repair_boxarts,
            sync_openvgdb,
            export_retroarch_playlists,
            import_retroarch_playlist,
            launch_rom,
            list_save_states,
            detect_emulators,
            apply_emudeck_profile,
            download_retroarch_cores,
            install_emulator_flatpak,
            get_player_port,
            precache_wasm_cores,
            start_native_player,
            stop_native_player,
            native_player_command,
            get_native_player_status,
            get_bios_status,
            install_open_source_bios,
            get_storage_summary,
            cleanup_storage,
            get_player_info,
            get_my_list,
            check_sources_health,
            test_json_feed,
            import_minerva_torrent,
        ])
        .run(tauri::generate_context!())
        .expect("Error ejecutando la aplicación ROMVault");
}
