pub mod aria2;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use reqwest::header::{CONTENT_RANGE, RANGE};
use reqwest::Client;
use tauri::{AppHandle, Emitter};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

use crate::config::AppConfig;
use crate::db::queries::{
    clear_finished_downloads, create_download_task, find_active_download_by_rom_id,
    get_download_by_id, get_ranked_mirrors_for_rom, get_rom_by_id, increment_download_retry,
    list_downloads, recover_orphaned_downloads, update_download_active_mirror,
    update_download_progress, update_rom_status,
};
use crate::db::Database;
use crate::metadata::enrich_rom_metadata_with_client;
use crate::models::DownloadTask;
use crate::sources::ranking::{friendly_source_name, SourceSpeedTracker};
use crate::verify::organizer::verify_and_organize_rom;

/// Tiempo máximo de espera hasta recibir cabeceras / primer byte cuando `downloaded == 0` (TTFB stall).
const TTFB_STALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Tiempo máximo de espera por chunk una vez que la descarga está fluyendo.
const STREAM_CHUNK_TIMEOUT: Duration = Duration::from_secs(55);

/// Crea un `reqwest::Client` dedicado exclusivamente a descargas de archivos grandes (ISOs, CHDs, 3DS, PS2):
/// SIN timeout global de petición (para no cortar jamás descargas de varios minutos),
/// con `connect_timeout(15s)`, `read_timeout(60s)` y `tcp_keepalive(30s)`.
pub fn build_download_http_client() -> Client {
    Client::builder()
        .user_agent("ROMVault/0.4.6 (Linux; Wayland)")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .pool_max_idle_per_host(8)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .unwrap_or_default()
}

/// Parsea `Content-Range: bytes <start>-<end>/<total>` devolviendo `(start, total_opt)`.
pub fn parse_content_range_header(val: &str) -> Option<(u64, Option<u64>)> {
    let rest = val.trim().strip_prefix("bytes ")?.trim();
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_str, _end_str) = range_part.split_once('-')?;
    let start = start_str.trim().parse::<u64>().ok()?;
    let total = if total_part.trim() == "*" {
        None
    } else {
        total_part.trim().parse::<u64>().ok()
    };
    Some((start, total))
}

/// Clasifica si un error de descarga es permanente (debe cambiar de espejo de inmediato)
/// frente a transitorio (corte de red, EOF, 429/503, timeout tras >0 bytes -> reanudar con `Range` en el mismo espejo).
pub fn is_permanent_download_error(err_msg: &str) -> bool {
    let low = err_msg.to_lowercase();
    low.contains("http 401")
        || low.contains("http 403")
        || low.contains("http 404")
        || low.contains("http 410")
        || low.contains("restringido")
        || low.contains("página html")
        || low.contains("pagina html")
        || low.contains("no se encontró espejo")
        || low.contains("no se encontró mediaid")
        || low.contains("no se encontró token")
        || low.contains("no se encontró url directa")
        || low.contains("url retrostic:// inválida")
        || low.contains("aria2c no está disponible")
        || low.contains("no se pudieron resolver metadatos")
        || low.contains("sin peers activos")
}

/// Gestor de cola de descargas asíncrono con límite de concurrencia, resume HTTP `Range` real
/// sobre el mismo espejo, reintentos progresivos y soporte `aria2c` con fallback automático a HTTP.
#[derive(Clone)]
pub struct DownloadManager {
    db: Database,
    /// Cliente HTTP SIN timeout global, dedicado a streaming de archivos grandes.
    download_client: Client,
    /// Cliente HTTP corto (15s) para búsquedas de espejos y enriquecimiento de metadatos.
    meta_client: Client,
    semaphore: Arc<Semaphore>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl DownloadManager {
    pub fn new(db: Database, max_concurrent: usize) -> Self {
        let dl_client = build_download_http_client();
        let meta_client = Client::builder()
            .user_agent("ROMVault/0.4.6 (Linux; Wayland)")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .pool_max_idle_per_host(8)
            .build()
            .unwrap_or_default();
        Self::with_clients(db, dl_client, meta_client, max_concurrent)
    }

    pub fn with_client(db: Database, meta_client: Client, max_concurrent: usize) -> Self {
        Self::with_clients(db, build_download_http_client(), meta_client, max_concurrent)
    }

    pub fn with_clients(
        db: Database,
        download_client: Client,
        meta_client: Client,
        max_concurrent: usize,
    ) -> Self {
        let _ = db.with_conn(recover_orphaned_downloads);
        SourceSpeedTracker::load_from_db(&db);
        Self {
            db,
            download_client,
            meta_client,
            semaphore: Arc::new(Semaphore::new(max_concurrent.clamp(1, 6))),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Señaliza cancelación a todos los workers activos (p. ej. al cerrar ROMVault para no dejar `aria2c` huérfanos).
    pub fn cancel_all(&self) {
        if let Ok(map) = self.cancel_flags.lock() {
            for flag in map.values() {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn list(&self) -> Result<Vec<DownloadTask>> {
        self.db.with_conn(list_downloads)
    }

    pub fn clear_finished(&self) -> Result<usize> {
        self.db.with_conn(clear_finished_downloads)
    }

    fn has_active_worker(&self, download_id: &str) -> bool {
        self.cancel_flags
            .lock()
            .map(|m| m.contains_key(download_id))
            .unwrap_or(false)
    }

    pub fn enqueue(&self, app: AppHandle, config: AppConfig, rom_id: &str) -> Result<DownloadTask> {
        // Revisar si ya existe una descarga para esta ROM (consulta indexada O(1))
        let existing_opt = self
            .db
            .with_conn(|conn| find_active_download_by_rom_id(conn, rom_id))?;

        if let Some(existing) = existing_opt {
            if matches!(existing.status.as_str(), "queued" | "downloading" | "verifying")
                && self.has_active_worker(&existing.id)
            {
                return Ok(existing);
            }

            // Reutilizar tarea huérfana/pausada/fallida y arrancar un worker real
            let rom = self
                .db
                .with_conn(|conn| get_rom_by_id(conn, rom_id))?
                .ok_or_else(|| anyhow!("ROM no encontrada: {rom_id}"))?;

            let reset_bytes = if existing.status == "error" {
                0
            } else {
                existing.downloaded_bytes
            };

            self.db.with_conn(|conn| {
                update_download_progress(
                    conn,
                    &existing.id,
                    reset_bytes,
                    existing.total_bytes,
                    0,
                    None,
                    "queued",
                    None,
                )?;
                update_rom_status(conn, &rom.id, "queued")?;
                Ok(())
            })?;
            self.emit_task(&app, "download-progress", &existing.id);
            self.spawn_worker(
                app,
                config,
                existing.id.clone(),
                rom.torrent_path.clone(),
                rom.torrent_file_index,
            );
            return self
                .db
                .with_conn(|conn| get_download_by_id(conn, &existing.id))?
                .ok_or_else(|| anyhow!("No se pudo recuperar la descarga"));
        }

        let rom = self
            .db
            .with_conn(|conn| get_rom_by_id(conn, rom_id))?
            .ok_or_else(|| anyhow!("ROM no encontrada: {rom_id}"))?;

        let target_url = rom
            .download_url
            .clone()
            .or_else(|| rom.torrent_path.clone())
            .ok_or_else(|| anyhow!("Esta ROM no tiene URL de descarga ni archivo torrent asociado"))?;

        let task = self
            .db
            .with_conn(|conn| create_download_task(conn, &rom, &target_url))?;

        self.emit_task(&app, "download-progress", &task.id);
        self.spawn_worker(
            app,
            config,
            task.id.clone(),
            rom.torrent_path.clone(),
            rom.torrent_file_index,
        );
        Ok(task)
    }

    pub fn pause(&self, app: &AppHandle, download_id: &str) -> Result<()> {
        if let Some(flag) = self
            .cancel_flags
            .lock()
            .ok()
            .and_then(|m| m.get(download_id).cloned())
        {
            flag.store(true, Ordering::Relaxed);
        }
        self.db.with_conn(|conn| {
            if let Some(t) = get_download_by_id(conn, download_id)? {
                update_download_progress(
                    conn,
                    download_id,
                    t.downloaded_bytes,
                    t.total_bytes,
                    0,
                    None,
                    "paused",
                    None,
                )?;
                update_rom_status(conn, &t.rom_id, "paused")?;
            }
            Ok(())
        })?;
        self.emit_task(app, "download-progress", download_id);
        Ok(())
    }

    pub fn cancel(&self, app: &AppHandle, config: &AppConfig, download_id: &str) -> Result<()> {
        if let Some(flag) = self
            .cancel_flags
            .lock()
            .ok()
            .and_then(|m| m.get(download_id).cloned())
        {
            flag.store(true, Ordering::Relaxed);
        }
        let part_to_remove = self.db.with_conn(|conn| {
            if let Some(t) = get_download_by_id(conn, download_id)? {
                update_download_progress(
                    conn,
                    download_id,
                    0,
                    t.total_bytes,
                    0,
                    None,
                    "cancelled",
                    Some("Cancelada por el usuario"),
                )?;
                update_rom_status(conn, &t.rom_id, "remote")?;
                let safe_name = sanitize_dl_filename(&t.file_name);
                return Ok(Some(
                    AppConfig::expand_path(&config.paths.downloads_dir)
                        .join(&t.console)
                        .join(format!("{safe_name}.part")),
                ));
            }
            Ok(None)
        })?;
        if let Some(p) = part_to_remove {
            if p.exists() {
                let _ = std::fs::remove_file(&p);
            }
            if let Some(dir) = p.parent() {
                let _ = aria2::cleanup_aria2_control_files(dir);
            }
        }
        self.emit_task(app, "download-progress", download_id);
        Ok(())
    }

    pub fn resume(&self, app: AppHandle, config: AppConfig, download_id: &str) -> Result<DownloadTask> {
        let task = self
            .db
            .with_conn(|conn| get_download_by_id(conn, download_id))?
            .ok_or_else(|| anyhow!("Descarga no encontrada: {download_id}"))?;
        let rom = self
            .db
            .with_conn(|conn| get_rom_by_id(conn, &task.rom_id))?
            .ok_or_else(|| anyhow!("ROM asociada no encontrada"))?;

        self.db.with_conn(|conn| {
            update_download_progress(
                conn,
                download_id,
                task.downloaded_bytes,
                task.total_bytes,
                0,
                None,
                "queued",
                None,
            )?;
            update_rom_status(conn, &rom.id, "queued")?;
            Ok(())
        })?;

        self.spawn_worker(
            app,
            config,
            task.id.clone(),
            rom.torrent_path,
            rom.torrent_file_index,
        );
        self.db
            .with_conn(|conn| get_download_by_id(conn, download_id))?
            .ok_or_else(|| anyhow!("No se pudo recuperar la descarga"))
    }

    pub fn retry(&self, app: AppHandle, config: AppConfig, download_id: &str) -> Result<DownloadTask> {
        let task = self
            .db
            .with_conn(|conn| get_download_by_id(conn, download_id))?
            .ok_or_else(|| anyhow!("Descarga no encontrada: {download_id}"))?;
        let rom = self
            .db
            .with_conn(|conn| get_rom_by_id(conn, &task.rom_id))?
            .ok_or_else(|| anyhow!("ROM asociada no encontrada"))?;

        self.db.with_conn(|conn| {
            increment_download_retry(conn, download_id)?;
            update_download_progress(
                conn,
                download_id,
                0,
                task.total_bytes,
                0,
                None,
                "queued",
                None,
            )?;
            update_rom_status(conn, &rom.id, "queued")?;
            Ok(())
        })?;
        self.emit_task(&app, "download-progress", download_id);

        self.spawn_worker(
            app,
            config,
            task.id.clone(),
            rom.torrent_path,
            rom.torrent_file_index,
        );
        self.db
            .with_conn(|conn| get_download_by_id(conn, download_id))?
            .ok_or_else(|| anyhow!("No se pudo recuperar la descarga"))
    }

    fn emit_task(&self, app: &AppHandle, event: &str, download_id: &str) {
        if let Ok(Some(t)) = self.db.with_conn(|conn| get_download_by_id(conn, download_id)) {
            let _ = app.emit(event, &t);
        }
    }

    fn spawn_worker(
        &self,
        app: AppHandle,
        config: AppConfig,
        download_id: String,
        torrent_path: Option<String>,
        torrent_file_index: Option<i32>,
    ) {
        let manager = self.clone();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.cancel_flags.lock() {
            map.insert(download_id.clone(), cancel_flag.clone());
        }

        tauri::async_runtime::spawn(async move {
            let _permit = manager.semaphore.acquire().await.ok();
            if cancel_flag.load(Ordering::Relaxed) {
                if let Ok(mut map) = manager.cancel_flags.lock() {
                    map.remove(&download_id);
                }
                return;
            }

            let Ok(Some(task)) = manager
                .db
                .with_conn(|conn| get_download_by_id(conn, &download_id))
            else {
                if let Ok(mut map) = manager.cancel_flags.lock() {
                    map.remove(&download_id);
                }
                return;
            };

            let dl_dir = AppConfig::expand_path(&config.paths.downloads_dir).join(&task.console);
            let _ = std::fs::create_dir_all(&dl_dir);

            let has_ps1_bios = if task.console == "ps1" {
                let bios_dir = dirs::home_dir()
                    .unwrap_or_else(|| PathBuf::from("/tmp"))
                    .join("Games/BIOS");
                crate::player::find_bios_for_console(&bios_dir, "ps1").is_some()
            } else {
                false
            };

            struct MirrorCandidate {
                source: String,
                url: String,
                torrent_path: Option<String>,
                torrent_file_index: Option<i32>,
                file_name: String,
            }

            let db_mirrors = manager
                .db
                .with_conn(|conn| get_ranked_mirrors_for_rom(conn, &task.rom_id, has_ps1_bios))
                .unwrap_or_default();

            let mut queue: Vec<MirrorCandidate> = db_mirrors
                .into_iter()
                .filter_map(|m| {
                    let u = m.download_url.clone().or_else(|| m.torrent_path.clone())?;
                    Some(MirrorCandidate {
                        source: m.source,
                        url: u,
                        torrent_path: m.torrent_path,
                        torrent_file_index: m.torrent_file_index,
                        file_name: m.file_name,
                    })
                })
                .collect();

            // Si aria2c no está disponible, priorizar espejos HTTP directos antes de los torrent/magnet
            let has_aria2 = aria2::find_aria2c(&config.downloads.aria2_path).is_some();
            if !has_aria2 {
                queue.sort_by_key(|c| i32::from(c.torrent_path.is_some()));
            }

            if queue.is_empty() {
                queue.push(MirrorCandidate {
                    source: task.source.clone(),
                    url: task.url.clone(),
                    torrent_path: torrent_path.clone(),
                    torrent_file_index,
                    file_name: task.file_name.clone(),
                });
            }

            let mut tried_urls: HashSet<String> = HashSet::new();
            let mut tried_live_fallback = false;
            let mut last_error: Option<anyhow::Error> = None;
            let mut completed_ok = false;
            let mut active_part_path: Option<PathBuf> = None;

            while !completed_ok {
                let candidate = if !queue.is_empty() {
                    let c = queue.remove(0);
                    if !tried_urls.insert(c.url.clone()) {
                        continue;
                    }
                    // Si no hay aria2c instalado, saltar candidatos torrent/magnet y pasar a HTTP sin bloquear la cola
                    if c.torrent_path.is_some() && !has_aria2 {
                        last_error = Some(anyhow!(
                            "aria2c no está instalado; usando espejo HTTP alternativo"
                        ));
                        continue;
                    }
                    c
                } else if !tried_live_fallback {
                    tried_live_fallback = true;
                    let _ = manager.db.with_conn(|conn| {
                        let t = get_download_by_id(conn, &download_id)?;
                        let (dl_b, tot_b) =
                            t.map(|x| (x.downloaded_bytes, x.total_bytes)).unwrap_or((0, 0));
                        update_download_progress(
                            conn,
                            &download_id,
                            dl_b,
                            tot_b,
                            0,
                            None,
                            "downloading",
                            Some("Buscando espejo alternativo automático…"),
                        )?;
                        Ok(())
                    });
                    manager.emit_task(&app, "download-progress", &download_id);

                    let failed_ref = task.url.as_str();
                    if let Some((m_source, m_url, m_fname)) = manager
                        .find_mirror_url(&config, &task.console, &task.title, failed_ref, &tried_urls)
                        .await
                    {
                        tried_urls.insert(m_url.clone());
                        MirrorCandidate {
                            source: m_source,
                            url: m_url,
                            torrent_path: None,
                            torrent_file_index: None,
                            file_name: m_fname,
                        }
                    } else {
                        break;
                    }
                } else {
                    break;
                };

                let safe_name = sanitize_dl_filename(&candidate.file_name);
                let dest_path = dl_dir.join(&safe_name);
                let part_path = dl_dir.join(format!("{safe_name}.part"));

                // Al cambiar realmente a un espejo distinto, limpiar el .part anterior y resetear progreso
                let is_fallback = tried_urls.len() > 1;
                if is_fallback {
                    if let Some(prev) = active_part_path.take() {
                        let _ = std::fs::remove_file(prev);
                    }
                    let _ = std::fs::remove_file(&part_path);
                }
                active_part_path = Some(part_path.clone());

                let existing_on_disk = std::fs::metadata(&part_path).map(|m| m.len() as i64).unwrap_or(0);
                let friendly = friendly_source_name(&candidate.source);
                let status_msg = if is_fallback {
                    format!("Espejo alternativo: {friendly}…")
                } else if existing_on_disk > 0 {
                    format!("Reanudando en {friendly}…")
                } else {
                    format!("Conectando con {friendly}…")
                };

                let _ = manager.db.with_conn(|conn| {
                    update_download_active_mirror(conn, &download_id, &candidate.source, &candidate.url)?;
                    update_download_progress(
                        conn,
                        &download_id,
                        if is_fallback { 0 } else { existing_on_disk },
                        if is_fallback { 0 } else { task.total_bytes },
                        0,
                        None,
                        "downloading",
                        Some(&status_msg),
                    )?;
                    Ok(())
                });
                manager.emit_task(&app, "download-progress", &download_id);

                // Mínimo 4 reintentos con Range sobre el mismo espejo antes de considerar fallback
                let mirror_max_retries = (config.downloads.max_retries as usize).clamp(4, 8);
                let mut attempt = 0usize;
                let mut mirror_succeeded = false;

                while attempt < mirror_max_retries {
                    attempt += 1;
                    let started_at = Instant::now();
                    let res = if let Some(ref tpath) = candidate.torrent_path {
                        manager
                            .run_aria2_download(
                                &app,
                                &config,
                                &download_id,
                                tpath,
                                candidate.torrent_file_index.unwrap_or(1),
                                &dl_dir,
                                cancel_flag.clone(),
                            )
                            .await
                            .map(|_| {
                                find_downloaded_file(&dl_dir, &safe_name)
                                    .unwrap_or_else(|| dest_path.clone())
                            })
                    } else {
                        manager
                            .run_http_download(
                                &app,
                                &config,
                                &download_id,
                                &candidate.url,
                                &task.console,
                                &task.title,
                                &part_path,
                                &dest_path,
                                cancel_flag.clone(),
                            )
                            .await
                            .map(|_| dest_path.clone())
                    };

                    match res {
                        Ok(raw_final_file) => {
                            let console_norm = task.console.clone();
                            let rf_clone = raw_final_file.clone();
                            let final_file = tokio::task::spawn_blocking(move || {
                                crate::verify::organizer::normalize_rom_archive_on_disk(
                                    &console_norm,
                                    &rf_clone,
                                )
                            })
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .unwrap_or(raw_final_file);

                            let elapsed_ms = started_at.elapsed().as_millis().max(1) as u64;
                            let file_size = std::fs::metadata(&final_file)
                                .map(|m| m.len() as i64)
                                .unwrap_or(task.total_bytes);
                            let speed_bps = if file_size > 0 {
                                ((file_size as u128) * 1000 / (elapsed_ms as u128)) as u64
                            } else {
                                0
                            };
                            SourceSpeedTracker::record_success(
                                &manager.db,
                                &candidate.source,
                                speed_bps,
                                elapsed_ms.min(2000),
                            );

                            let _ = manager.db.with_conn(|conn| {
                                update_download_progress(
                                    conn,
                                    &download_id,
                                    file_size,
                                    file_size,
                                    0,
                                    Some(0),
                                    "verifying",
                                    None,
                                )?;
                                update_rom_status(conn, &task.rom_id, "verifying")?;
                                Ok(())
                            });
                            manager.emit_task(&app, "download-progress", &download_id);

                            // Verificación automática + renombrado + organización (+ .m3u multidisco si aplica)
                            let mut saved_path_str = final_file.to_string_lossy().to_string();
                            let mut verified_ok = false;
                            if config.downloads.verify_after_download {
                                match verify_and_organize_rom(
                                    &manager.db,
                                    &config,
                                    &task.rom_id,
                                    &final_file,
                                )
                                .await
                                {
                                    Ok(vr) => {
                                        verified_ok = true;
                                        if let Some(fp) = vr.final_path {
                                            saved_path_str = fp;
                                        }
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            "Error verificando ROM {}: {e}",
                                            task.rom_id
                                        );
                                    }
                                }
                            }

                            // Garantizar SIEMPRE que local_path y status='downloaded' queden guardados en SQLite
                            if !verified_ok {
                                let fname = final_file
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(&candidate.file_name)
                                    .to_string();
                                let _ = manager.db.with_conn(|conn| {
                                    conn.execute(
                                        "UPDATE roms SET local_path = ?2, file_name = ?3, file_size = CASE WHEN ?4 > 0 THEN ?4 ELSE file_size END, status = 'downloaded', updated_at = ?5 WHERE id = ?1",
                                        rusqlite::params![
                                            task.rom_id,
                                            saved_path_str,
                                            fname,
                                            file_size,
                                            chrono::Utc::now().to_rfc3339()
                                        ],
                                    )?;
                                    Ok(())
                                });
                            }

                            // Marcar y notificar descarga completada AL INSTANTE para que "Jugar 1-clic" arranque sin esperas
                            let _ = manager.db.with_conn(|conn| {
                                update_download_progress(
                                    conn,
                                    &download_id,
                                    file_size,
                                    file_size,
                                    0,
                                    Some(0),
                                    "completed",
                                    None,
                                )?;
                                update_rom_status(conn, &task.rom_id, "downloaded")?;
                                Ok(())
                            });
                            manager.emit_task(&app, "download-completed", &download_id);

                            // Enriquecer portada y metadatos en segundo plano sin bloquear el arranque del juego
                            let bg_meta_client = manager.meta_client.clone();
                            let bg_meta_db = manager.db.clone();
                            let bg_meta_cfg = config.clone();
                            let bg_rom_id = task.rom_id.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = enrich_rom_metadata_with_client(
                                    &bg_meta_client,
                                    &bg_meta_db,
                                    &bg_meta_cfg,
                                    &bg_rom_id,
                                )
                                .await;
                            });
                            mirror_succeeded = true;
                            completed_ok = true;
                            break;
                        }
                        Err(e) => {
                            if cancel_flag.load(Ordering::Relaxed) {
                                completed_ok = true;
                                break;
                            }
                            let err_str = e.to_string();
                            let is_permanent = is_permanent_download_error(&err_str);
                            let partial_bytes = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
                            let is_ttfb_stall = partial_bytes == 0
                                && (err_str.contains("TTFB")
                                    || err_str.contains("sin primer byte")
                                    || err_str.contains("timed out"));

                            last_error = Some(e);

                            // Solo reintentar en el mismo espejo si no es error permanente ni TTFB stall repetido al 0%
                            let should_retry_same_mirror = !is_permanent
                                && candidate.torrent_path.is_none()
                                && attempt < mirror_max_retries
                                && !(is_ttfb_stall && attempt >= 2);

                            if should_retry_same_mirror {
                                let backoff_secs = (1u64 << (attempt - 1).min(3)).min(8);
                                let _ = manager.db.with_conn(|conn| {
                                    increment_download_retry(conn, &download_id)?;
                                    let t = get_download_by_id(conn, &download_id)?;
                                    let (dl_b, tot_b) = t
                                        .map(|x| (x.downloaded_bytes.max(partial_bytes as i64), x.total_bytes))
                                        .unwrap_or((partial_bytes as i64, 0));
                                    let msg = if partial_bytes > 0 {
                                        format!(
                                            "Reanudando en {friendly} ({attempt}/{mirror_max_retries})…"
                                        )
                                    } else {
                                        format!(
                                            "Reintentando {friendly} ({attempt}/{mirror_max_retries})…"
                                        )
                                    };
                                    update_download_progress(
                                        conn,
                                        &download_id,
                                        dl_b,
                                        tot_b,
                                        0,
                                        None,
                                        "downloading",
                                        Some(&msg),
                                    )?;
                                    Ok(())
                                });
                                manager.emit_task(&app, "download-progress", &download_id);
                                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                                continue;
                            }
                            break;
                        }
                    }
                }

                if !mirror_succeeded && !cancel_flag.load(Ordering::Relaxed) {
                    SourceSpeedTracker::record_failure(&manager.db, &candidate.source);
                    let _ = std::fs::remove_file(&part_path);
                    let _ = aria2::cleanup_aria2_control_files(&dl_dir);
                }
            }

            if !completed_ok && !cancel_flag.load(Ordering::Relaxed) {
                let err_msg = last_error
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Ningún espejo respondió correctamente".to_string());
                let _ = manager.db.with_conn(|conn| {
                    let t = get_download_by_id(conn, &download_id)?;
                    let (dl_b, tot_b) =
                        t.map(|x| (x.downloaded_bytes, x.total_bytes)).unwrap_or((0, 0));
                    update_download_progress(
                        conn,
                        &download_id,
                        dl_b,
                        tot_b,
                        0,
                        None,
                        "error",
                        Some(&err_msg),
                    )?;
                    update_rom_status(conn, &task.rom_id, "error")?;
                    Ok(())
                });
                manager.emit_task(&app, "download-error", &download_id);
            }

            if let Ok(mut map) = manager.cancel_flags.lock() {
                map.remove(&download_id);
            }
        });
    }

    async fn run_aria2_download(
        &self,
        app: &AppHandle,
        config: &AppConfig,
        download_id: &str,
        torrent_path: &str,
        file_index: i32,
        out_dir: &PathBuf,
        cancel_flag: Arc<AtomicBool>,
    ) -> Result<()> {
        let db = self.db.clone();
        let app_clone = app.clone();
        let dl_id = download_id.to_string();
        let manager = self.clone();

        aria2::download_torrent_single_file(
            &config.downloads.aria2_path,
            torrent_path,
            file_index,
            out_dir,
            cancel_flag,
            move |p| {
                let eta = p.eta_seconds;
                let _ = db.with_conn(|conn| {
                    update_download_progress(
                        conn,
                        &dl_id,
                        p.downloaded_bytes as i64,
                        p.total_bytes as i64,
                        p.speed_bps,
                        eta,
                        "downloading",
                        None,
                    )
                });
                manager.emit_task(&app_clone, "download-progress", &dl_id);
            },
        )
        .await
    }

    /// Busca un espejo directo alternativo VERIFICADO (coincidencia exacta de consola + juego)
    /// en orden rápido: JSON Feeds (FC2) -> Retrostic CDN -> Vimm's Lair -> Archive.org.
    /// Nunca devuelve un juego distinto ni un recopilatorio/demo no solicitado.
    async fn find_mirror_url(
        &self,
        config: &AppConfig,
        console: &str,
        title: &str,
        failed_url: &str,
        skip_urls: &HashSet<String>,
    ) -> Option<(String, String, String)> {
        use crate::sources::RomSource;
        let q = crate::models::SearchQuery {
            text: title.to_string(),
            console: Some(console.to_string()),
            limit: Some(25),
            ..Default::default()
        };

        let pick_verified = |hits: Vec<crate::models::RemoteRom>, prefix: &str| -> Option<(String, String)> {
            hits.into_iter()
                .filter(|r| is_verified_mirror_match(console, title, r))
                .find_map(|r| {
                    let u = r.download_url?;
                    if u.starts_with(prefix) && u != failed_url && !skip_urls.contains(&u) {
                        Some((u, r.file_name))
                    } else {
                        None
                    }
                })
        };

        // 1. JSON Feeds (incluye fightcade.download desde FC2 JSON)
        let jf = crate::sources::json_feed::JsonFeedSource::with_client(
            self.meta_client.clone(),
            self.db.clone(),
            config,
        );
        if let Ok(Ok(hits)) = tokio::time::timeout(Duration::from_secs(6), jf.search(&q)).await {
            if let Some((u, fname)) = pick_verified(hits, "https://") {
                return Some(("json_feeds".to_string(), u, fname));
            }
        }

        // 2. Retrostic CDN (descarga directa ZIP/7z sin CAPTCHA)
        if config.sources.enable_retrostic {
            let retro = crate::sources::retrostic::RetrosticSource::new(self.meta_client.clone());
            if let Ok(Ok(hits)) = tokio::time::timeout(Duration::from_secs(6), retro.search(&q)).await {
                if let Some((ru, fname)) = pick_verified(hits, "retrostic://") {
                    return Some(("retrostic".to_string(), ru, fname));
                }
            }
        }

        // 3. Vimm's Lair
        if config.sources.enable_vimm {
            let vimm = crate::sources::vimm::VimmSource::new(self.meta_client.clone());
            if let Ok(Ok(hits)) = tokio::time::timeout(Duration::from_secs(6), vimm.search(&q)).await {
                if let Some((vid, fname)) = pick_verified(hits, "vimm://vault/") {
                    return Some(("vimm".to_string(), vid, fname));
                }
            }
        }

        // 4. Otra colección de Archive.org distinta a la URL fallida
        if config.sources.enable_archive_org {
            let ia = crate::sources::archive_org::ArchiveOrgSource::with_shared(
                self.meta_client.clone(),
                self.db.clone(),
                config,
                crate::sources::archive_org::new_memory_cache(),
            );
            if let Ok(Ok(hits)) = tokio::time::timeout(Duration::from_secs(6), ia.search(&q)).await {
                if let Some((u, fname)) = pick_verified(hits, "https://") {
                    return Some(("archive_org".to_string(), u, fname));
                }
            }
        }

        None
    }

    /// Descarga HTTP/S3 (con resolución automática para `retrostic://`, `vimm://`, `wowroms://`, `romsfun://` y `webretro://`)
    /// usando `download_client` (sin timeout total) y reanudación `Range`.
    #[allow(clippy::too_many_arguments)]
    async fn run_http_download(
        &self,
        app: &AppHandle,
        config: &AppConfig,
        download_id: &str,
        url: &str,
        console: &str,
        title: &str,
        part_path: &PathBuf,
        dest_path: &PathBuf,
        cancel_flag: Arc<AtomicBool>,
    ) -> Result<()> {
        let (resolved_url, referer): (String, Option<String>) =
            if let Some(rest) = url.strip_prefix("retrostic://") {
                let (slug, rom_slug) = rest
                    .split_once('/')
                    .ok_or_else(|| anyhow!("URL retrostic:// inválida: {url}"))?;
                let (u, ref_url) = crate::sources::retrostic::RetrosticSource::resolve_download(
                    &self.meta_client,
                    slug,
                    rom_slug,
                )
                .await?;
                (u, Some(ref_url))
            } else if let Some(vault_id) = url.strip_prefix("vimm://vault/") {
                let (u, ref_url) =
                    crate::sources::vimm::VimmSource::resolve_download(&self.meta_client, vault_id)
                        .await?;
                (u, Some(ref_url))
            } else if url.starts_with("wowroms://")
                || url.starts_with("webretro://")
                || url.starts_with("romsfun://")
            {
                let label = if url.starts_with("webretro://") {
                    "WebRetro"
                } else if url.starts_with("romsfun://") {
                    "RomsFun"
                } else {
                    "WowROMs"
                };
                let empty = HashSet::new();
                let (_, mirror, _) = self
                    .find_mirror_url(config, console, title, url, &empty)
                    .await
                    .ok_or_else(|| {
                        anyhow!("No se encontró espejo verificado para '{title}' desde {label}.")
                    })?;
                if let Some(rest) = mirror.strip_prefix("retrostic://") {
                    let (slug, rom_slug) = rest
                        .split_once('/')
                        .ok_or_else(|| anyhow!("URL retrostic:// inválida: {mirror}"))?;
                    let (u, ref_url) =
                        crate::sources::retrostic::RetrosticSource::resolve_download(
                            &self.meta_client,
                            slug,
                            rom_slug,
                        )
                        .await?;
                    (u, Some(ref_url))
                } else if let Some(vid) = mirror.strip_prefix("vimm://vault/") {
                    let (u, ref_url) =
                        crate::sources::vimm::VimmSource::resolve_download(&self.meta_client, vid)
                            .await?;
                    (u, Some(ref_url))
                } else {
                    (mirror, None)
                }
            } else {
                (url.to_string(), None)
            };

        self.execute_with_emit(
            app,
            download_id,
            &resolved_url,
            referer.as_deref(),
            part_path,
            dest_path,
            cancel_flag,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_with_emit(
        &self,
        app: &AppHandle,
        download_id: &str,
        url: &str,
        referer: Option<&str>,
        part_path: &PathBuf,
        dest_path: &PathBuf,
        cancel_flag: Arc<AtomicBool>,
    ) -> Result<()> {
        let db = self.db.clone();
        let app_clone = app.clone();
        let dl_id = download_id.to_string();
        let manager = self.clone();

        execute_http_download_with_resume_and_referer(
            &self.download_client,
            url,
            referer,
            part_path,
            dest_path,
            cancel_flag,
            move |downloaded, total, speed_bps, eta| {
                let _ = db.with_conn(|conn| {
                    update_download_progress(
                        conn,
                        &dl_id,
                        downloaded as i64,
                        total as i64,
                        speed_bps,
                        eta,
                        "downloading",
                        None,
                    )
                });
                manager.emit_task(&app_clone, "download-progress", &dl_id);
            },
        )
        .await
        .map(|_| ())
    }
}

/// Motor reutilizable de descarga HTTP/S3 con soporte real de `Range` (resume sobre `.part`).
pub async fn execute_http_download_with_resume<F>(
    client: &Client,
    url: &str,
    part_path: &PathBuf,
    dest_path: &PathBuf,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> Result<u64>
where
    F: FnMut(u64, u64, u64, Option<u64>) + Send,
{
    execute_http_download_with_resume_and_referer(
        client,
        url,
        None,
        part_path,
        dest_path,
        cancel_flag,
        on_progress,
    )
    .await
}

/// Igual que `execute_http_download_with_resume`, aceptando cabecera `Referer` opcional (para Vimm's Lair / Retrostic).
/// Valida `206 Partial Content` + `Content-Range`, aplica timeout TTFB (20s) al 0% y detecta EOF truncado
/// preservando `.part` para reanudar sin reiniciar desde 0%.
pub async fn execute_http_download_with_resume_and_referer<F>(
    client: &Client,
    url: &str,
    referer: Option<&str>,
    part_path: &PathBuf,
    dest_path: &PathBuf,
    cancel_flag: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<u64>
where
    F: FnMut(u64, u64, u64, Option<u64>) + Send,
{
    if let Some(parent) = part_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let existing_bytes = std::fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);

    let mut req = client.get(url);
    if let Some(r) = referer {
        req = req
            .header(reqwest::header::REFERER, r)
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
            );
    }
    if existing_bytes > 0 {
        req = req.header(RANGE, format!("bytes={existing_bytes}-"));
    }

    let resp = tokio::time::timeout(TTFB_STALL_TIMEOUT, req.send())
        .await
        .map_err(|_| anyhow!("TTFB agotado (20s sin respuesta inicial del servidor)"))??;

    let status = resp.status();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(anyhow!(
            "Archivo restringido por el servidor (HTTP {status}). Prueba otra colección o fuente."
        ));
    }
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        if existing_bytes > 0 {
            if std::fs::rename(part_path, dest_path).is_err() {
                std::fs::copy(part_path, dest_path)?;
                let _ = std::fs::remove_file(part_path);
            }
            on_progress(existing_bytes, existing_bytes, 0, Some(0));
            return Ok(existing_bytes);
        } else {
            let _ = std::fs::remove_file(part_path);
            return Err(anyhow!("Archivo temporal vacío rechazado por el servidor (HTTP 416)"));
        }
    }
    if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(anyhow!("Error HTTP {status} al descargar {url}"));
    }
    if content_type.contains("text/html") {
        let _ = std::fs::remove_file(part_path);
        return Err(anyhow!(
            "El servidor devolvió una página HTML en lugar de la ROM"
        ));
    }

    // Validar estrictamente 206 Partial Content y Content-Range antes de hacer append
    let content_range = resp
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_header);

    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT
        && existing_bytes > 0
        && content_range
            .map(|(start, _)| start == existing_bytes)
            .unwrap_or(true);

    let mut downloaded = if resumed { existing_bytes } else { 0u64 };

    let content_len = resp.content_length().unwrap_or(0);
    let total = if resumed {
        content_range
            .and_then(|(_, tot)| tot)
            .unwrap_or_else(|| {
                if content_len > 0 {
                    existing_bytes + content_len
                } else {
                    0
                }
            })
    } else {
        content_len
    };

    let raw_file = if resumed {
        OpenOptions::new().create(true).append(true).open(part_path).await?
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(part_path)
            .await?
    };
    let mut file = tokio::io::BufWriter::with_capacity(256 * 1024, raw_file);

    on_progress(downloaded, total, 0, None);

    let mut stream = resp.bytes_stream();
    let mut last_tick = Instant::now();
    let mut bytes_since_tick = 0u64;
    let mut smooth_speed = 0.0f64;
    let mut got_first_chunk = downloaded > 0;

    loop {
        let wait_limit = if got_first_chunk {
            STREAM_CHUNK_TIMEOUT
        } else {
            TTFB_STALL_TIMEOUT
        };

        let next_item = match tokio::time::timeout(wait_limit, stream.next()).await {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(_) => {
                let _ = file.flush().await;
                if !got_first_chunk {
                    return Err(anyhow!(
                        "TTFB agotado (20s sin primer byte de datos del servidor)"
                    ));
                }
                return Err(anyhow!(
                    "Pausa prolongada del servidor ({}s sin nuevos datos; progreso preservado en {} bytes)",
                    STREAM_CHUNK_TIMEOUT.as_secs(),
                    downloaded
                ));
            }
        };

        if cancel_flag.load(Ordering::Relaxed) {
            file.flush().await?;
            return Err(anyhow!("Descarga pausada o cancelada"));
        }

        let chunk = match next_item {
            Ok(c) => c,
            Err(e) => {
                let _ = file.flush().await;
                return Err(anyhow!(
                    "Corte de red durante la descarga en {downloaded} bytes: {e}"
                ));
            }
        };

        if downloaded == 0 && looks_like_html_bytes(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(part_path);
            return Err(anyhow!(
                "El servidor devolvió una página HTML en lugar de la ROM"
            ));
        }

        file.write_all(&chunk).await?;
        let len = chunk.len() as u64;
        if len > 0 {
            got_first_chunk = true;
        }
        downloaded += len;
        bytes_since_tick += len;

        let elapsed = last_tick.elapsed().as_secs_f64();
        if elapsed >= 0.35 {
            let inst_speed = bytes_since_tick as f64 / elapsed;
            smooth_speed = if smooth_speed == 0.0 {
                inst_speed
            } else {
                smooth_speed * 0.65 + inst_speed * 0.35
            };
            let speed_bps = smooth_speed as u64;
            let eta = if total > downloaded && speed_bps > 0 {
                Some((total - downloaded) / speed_bps)
            } else {
                None
            };

            on_progress(downloaded, total, speed_bps, eta);
            last_tick = Instant::now();
            bytes_since_tick = 0;
        }
    }

    file.flush().await?;
    drop(file);

    if downloaded == 0 {
        let _ = std::fs::remove_file(part_path);
        return Err(anyhow!("La descarga devolvió 0 bytes desde {url}"));
    }

    // Detectar EOF prematuro: NO borrar .part y devolver error transitorio para reanudar con Range
    if total > 0 && downloaded < total {
        on_progress(downloaded, total, 0, None);
        return Err(anyhow!(
            "EOF inesperado antes de completar ({downloaded}/{total} bytes); listo para reanudar con Range"
        ));
    }

    if std::fs::rename(part_path, dest_path).is_err() {
        std::fs::copy(part_path, dest_path)?;
        let _ = std::fs::remove_file(part_path);
    }

    on_progress(downloaded, total.max(downloaded), 0, Some(0));
    Ok(downloaded)
}

/// Helper reutilizable para descargar un archivo HTTP directo sin cola (usado en pruebas de integración).
pub async fn download_direct_to_path(client: &Client, url: &str, dest: &PathBuf) -> Result<u64> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {} en {url}", resp.status()));
    }
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(dest)
        .await?;
    let mut stream = resp.bytes_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let b = chunk?;
        file.write_all(&b).await?;
        total += b.len() as u64;
    }
    file.flush().await?;
    Ok(total)
}

/// Detecta respuestas HTML de error/anti-hotlink disfrazadas de código HTTP 200.
pub fn looks_like_html_bytes(chunk: &[u8]) -> bool {
    let trimmed = chunk
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .copied()
        .collect::<Vec<u8>>();
    let head = String::from_utf8_lossy(&trimmed).to_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html") || head.starts_with("<h1>")
}

fn sanitize_dl_filename(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect::<String>()
}

fn find_downloaded_file(dir: &PathBuf, target_name: &str) -> Option<PathBuf> {
    find_downloaded_file_inner(dir, target_name, 0)
}

fn find_downloaded_file_inner(dir: &PathBuf, target_name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 5 {
        return None;
    }
    let direct = dir.join(target_name);
    if direct.exists() {
        return Some(direct);
    }
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_symlink() {
            continue;
        }
        if p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(target_name) {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(found) = find_downloaded_file_inner(&p, target_name, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Normaliza un título para verificación estricta de espejos:
/// elimina etiquetas de región/idioma, números de serie (SCUS/SCES/SLUS...), `ISO`/`ROM`,
/// acentos, puntuación, artículo inicial `"the "` y unifica números romanos (`ii` -> `2`, etc.).
pub fn canonical_mirror_key(title: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE_SERIAL: OnceLock<Regex> = OnceLock::new();
    let re_serial = RE_SERIAL.get_or_init(|| {
        Regex::new(r"(?i)\b(?:SCUS|SCES|SLUS|SLES|SLPS|SLPM|SCPS|PBPX|NTSC-U|NTSC-J|NTSC|PAL)[-\s]?\d*\b|\b(?:ISO|ROM|CHD)\b")
            .expect("regex mirror serial válida")
    });

    let parsed = crate::consoles::parse_rom_filename(title);
    let stripped = re_serial.replace_all(&parsed.clean_title, " ");
    let base = crate::metadata::libretro_thumbs::normalize_match_key(&stripped);
    let mut tokens: Vec<&str> = base.split_whitespace().collect();
    if tokens.first().copied() == Some("the") && tokens.len() > 1 {
        tokens.remove(0);
    }
    tokens
        .into_iter()
        .map(|tok| match tok {
            "ii" => "2",
            "iii" => "3",
            "iv" => "4",
            "vi" => "6",
            "vii" => "7",
            "viii" => "8",
            "ix" => "9",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn looks_like_bundle_or_demo(raw: &str) -> bool {
    let low = raw.to_lowercase();
    low.contains("demo")
        || low.contains("beta")
        || low.contains("proto")
        || low.contains("sample")
        || low.contains("2 in 1")
        || low.contains("2-in-1")
        || low.contains("2in1")
        || low.contains("superpack")
        || low.contains("double pack")
        || low.contains(" + ")
}

/// Verifica estrictamente que un espejo candidato corresponde EXACTAMENTE al juego y consola pedidos.
/// Evita cualquier descarga cruzada (p. ej. bajar Crash Bandicoot al pedir Spyro o un recopilatorio/secuela).
pub fn is_verified_mirror_match(
    target_console: &str,
    target_title: &str,
    candidate: &crate::models::RemoteRom,
) -> bool {
    if !candidate.console.eq_ignore_ascii_case(target_console) {
        return false;
    }

    let target_is_special = looks_like_bundle_or_demo(target_title) || target_title.contains('&');
    let cand_raw = format!("{} {}", candidate.clean_title, candidate.title);
    if !target_is_special
        && (looks_like_bundle_or_demo(&cand_raw) || candidate.clean_title.contains(" & "))
    {
        return false;
    }

    let target_key = canonical_mirror_key(target_title);
    if target_key.is_empty() {
        return false;
    }
    let cand_key = canonical_mirror_key(&candidate.clean_title);
    if cand_key == target_key {
        return true;
    }
    let cand_title_key = canonical_mirror_key(&candidate.title);
    cand_title_key == target_key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RemoteRom;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn fake_remote(console: &str, clean_title: &str, title: &str) -> RemoteRom {
        RemoteRom {
            source: "retrostic".into(),
            source_id: "id".into(),
            console: console.into(),
            title: title.into(),
            clean_title: clean_title.into(),
            file_name: format!("{clean_title}.zip"),
            file_size: 0,
            region: Some("USA".into()),
            language: Some("En".into()),
            year: None,
            genre: None,
            download_url: Some("retrostic://ps-1/test".into()),
            torrent_path: None,
            torrent_file_index: None,
            crc32: None,
            md5: None,
            sha1: None,
            boxart_url: None,
            screenshot_url: None,
        }
    }

    #[test]
    fn espejo_verificado_acepta_exacto_y_rechaza_juegos_cruzados() {
        let exact = fake_remote(
            "ps1",
            "Spyro: Year of the Dragon",
            "Spyro: Year of the Dragon (Europe) ISO SCES-02835",
        );
        assert!(is_verified_mirror_match("ps1", "Spyro - Year of the Dragon", &exact));

        let crash = fake_remote("ps1", "Crash Bandicoot", "Crash Bandicoot (U) ISO SCUS-94900");
        assert!(!is_verified_mirror_match("ps1", "Spyro - Year of the Dragon", &crash));

        let bundle = fake_remote(
            "ps1",
            "Crash Bash & Spyro: Year of the Dragon",
            "Crash Bash & Spyro: Year of the Dragon",
        );
        assert!(!is_verified_mirror_match("ps1", "Spyro - Year of the Dragon", &bundle));

        let sequel = fake_remote("ps1", "Spyro 2: Gateway to Glimmer", "Spyro 2: Gateway to Glimmer");
        assert!(!is_verified_mirror_match("ps1", "Spyro - Year of the Dragon", &sequel));

        let wrong_console = fake_remote("gba", "Spyro - Year of the Dragon", "Spyro - Year of the Dragon");
        assert!(!is_verified_mirror_match("ps1", "Spyro - Year of the Dragon", &wrong_console));

        let roman = fake_remote("ps1", "Resident Evil II", "Resident Evil II (USA)");
        assert!(is_verified_mirror_match("ps1", "Resident Evil 2", &roman));
    }

    #[test]
    fn parsea_content_range_y_clasifica_errores() {
        assert_eq!(
            parse_content_range_header("bytes 1024-4095/8192"),
            Some((1024, Some(8192)))
        );
        assert_eq!(parse_content_range_header("bytes 0-99/*"), Some((0, None)));
        assert!(is_permanent_download_error("Error HTTP 404 Not Found"));
        assert!(is_permanent_download_error("El servidor devolvió una página HTML"));
        assert!(!is_permanent_download_error(
            "EOF inesperado antes de completar (500/1000 bytes)"
        ));
    }

    #[tokio::test]
    async fn reanuda_descarga_cortada_con_http_range_sin_reiniciar_a_cero() {
        let payload: Vec<u8> = (0..16384u32).map(|i| (i % 251) as u8).collect();
        let payload_srv = payload.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        // Servidor mock: 1ª petición corta a la mitad (8192 bytes); 2ª petición responde 206 Partial Content
        let srv = tokio::spawn(async move {
            for req_idx in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if req_idx == 0 {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_srv.len()
                    );
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                    sock.write_all(&payload_srv[..8192]).await.unwrap();
                    sock.shutdown().await.unwrap();
                } else {
                    assert!(req_str.contains("range: bytes=8192-") || req_str.contains("Range: bytes=8192-"));
                    let rest = &payload_srv[8192..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes 8192-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_srv.len() - 1,
                        payload_srv.len(),
                        rest.len()
                    );
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                    sock.write_all(rest).await.unwrap();
                    sock.shutdown().await.unwrap();
                }
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("game.iso.part");
        let dest = dir.path().join("game.iso");
        let url = format!("http://127.0.0.1:{port}/game.iso");
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()
            .unwrap();
        let cancel = Arc::new(AtomicBool::new(false));

        // Primer intento se corta en 8192 bytes y preserva .part
        let err1 = execute_http_download_with_resume(&client, &url, &part, &dest, cancel.clone(), |_, _, _, _| {})
            .await
            .unwrap_err();
        assert!(!is_permanent_download_error(&err1.to_string()));
        assert!(part.exists());
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 8192);

        // Segundo intento reanuda desde 8192 con Range y completa los 16384 bytes exactos
        let mut saw_resume_progress = false;
        let final_bytes = execute_http_download_with_resume(
            &client,
            &url,
            &part,
            &dest,
            cancel,
            |dl, _tot, _, _| {
                if dl >= 8192 {
                    saw_resume_progress = true;
                }
            },
        )
        .await
        .unwrap();

        srv.await.unwrap();
        assert!(saw_resume_progress);
        assert_eq!(final_bytes, payload.len() as u64);
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }
}
