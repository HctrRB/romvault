use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, Result};
use regex::Regex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// Progreso parseado de la salida de `aria2c`.
#[derive(Debug, Clone)]
pub struct Aria2Progress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
}

/// Directorio local donde ROMVault busca un binario `aria2c` userspace si no existe en `PATH`.
pub fn local_aria2_bin_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".local/share/romvault/bin/aria2c"))
}

/// Comprueba si `aria2c` está disponible en el sistema o en `~/.local/share/romvault/bin/aria2c`.
pub fn find_aria2c(configured_path: &str) -> Option<PathBuf> {
    let trimmed = configured_path.trim();
    if !trimmed.is_empty() {
        let p = Path::new(trimmed);
        if p.is_absolute() && p.is_file() {
            return Some(p.to_path_buf());
        }
        if let Some(found) = find_in_path(trimmed) {
            return Some(found);
        }
    }
    if trimmed != "aria2c" {
        if let Some(found) = find_in_path("aria2c") {
            return Some(found);
        }
    }
    if let Some(local) = local_aria2_bin_path() {
        if local.is_file() {
            return Some(local);
        }
    }
    None
}

fn find_in_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn parse_size_unit(val: &str, unit: &str) -> u64 {
    let num: f64 = val.parse().unwrap_or(0.0);
    let mult: f64 = match unit {
        "B" => 1.0,
        "KiB" | "KB" => 1024.0,
        "MiB" | "MB" => 1024.0 * 1024.0,
        "GiB" | "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (num * mult) as u64
}

fn parse_eta(raw: &str) -> Option<u64> {
    static RE_ETA: OnceLock<Regex> = OnceLock::new();
    let re = RE_ETA.get_or_init(|| Regex::new(r"(\d+)([hms])").expect("regex ETA válida"));
    let mut total = 0u64;
    let mut matched = false;
    for cap in re.captures_iter(raw) {
        matched = true;
        let v: u64 = cap[1].parse().unwrap_or(0);
        match &cap[2] {
            "h" => total += v * 3600,
            "m" => total += v * 60,
            "s" => total += v,
            _ => {}
        }
    }
    if matched {
        Some(total)
    } else {
        None
    }
}

/// Parsea una línea de progreso estándar de `aria2c`:
/// Ej: `[#1a2b3c 12MiB/100MiB(12%) CN:4 SD:2 DL:3.2MiB ETA:27s]`
pub fn parse_aria2_line(line: &str) -> Option<Aria2Progress> {
    static RE_LINE: OnceLock<Regex> = OnceLock::new();
    let re = RE_LINE.get_or_init(|| {
        Regex::new(
            r"(\d+(?:\.\d+)?)(GiB|MiB|KiB|GB|MB|KB|B)/(\d+(?:\.\d+)?)(GiB|MiB|KiB|GB|MB|KB|B)(?:.*?DL:(\d+(?:\.\d+)?)(GiB|MiB|KiB|GB|MB|KB|B))?(?:.*?ETA:([0-9hms]+))?",
        )
        .expect("regex aria2 válida")
    });
    let cap = re.captures(line)?;
    let downloaded_bytes = parse_size_unit(&cap[1], &cap[2]);
    let total_bytes = parse_size_unit(&cap[3], &cap[4]);
    let speed_bps = match (cap.get(5), cap.get(6)) {
        (Some(v), Some(u)) => parse_size_unit(v.as_str(), u.as_str()),
        _ => 0,
    };
    let eta_seconds = cap.get(7).and_then(|m| parse_eta(m.as_str()));
    Some(Aria2Progress {
        downloaded_bytes,
        total_bytes,
        speed_bps,
        eta_seconds,
    })
}

/// Elimina archivos de control `.aria2` sobrantes en `dir` (no borra archivos completados).
pub fn cleanup_aria2_control_files(dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("aria2") {
            if std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Construye los argumentos limpios y sin conflictos para invocar `aria2c`.
pub fn build_aria2_download_args(
    torrent_or_magnet: &str,
    file_index: i32,
    out_dir: &Path,
) -> Vec<String> {
    let is_magnet = torrent_or_magnet.trim().starts_with("magnet:");
    let mut args = vec![
        "--summary-interval=1".to_string(),
        "--console-log-level=notice".to_string(),
        "--download-result=hide".to_string(),
        "--seed-time=0".to_string(),
        "--bt-stop-timeout=35".to_string(),
        "--bt-tracker-connect-timeout=15".to_string(),
        "--enable-dht=true".to_string(),
        "--allow-overwrite=true".to_string(),
        "--auto-file-renaming=false".to_string(),
        "--file-allocation=none".to_string(),
        "--continue=true".to_string(),
        "--max-connection-per-server=8".to_string(),
        "--split=4".to_string(),
        "--dir".to_string(),
        out_dir.to_string_lossy().to_string(),
    ];

    // Solo pasar --select-file sobre un .torrent resuelto (nunca sobre magnet: sin metadata)
    if !is_magnet && file_index > 0 {
        args.push(format!("--select-file={file_index}"));
        args.push("--bt-remove-unselected-file=true".to_string());
    }

    args.push(torrent_or_magnet.to_string());
    args
}

/// Construye argumentos para resolver únicamente los metadatos `.torrent` de un enlace `magnet:`.
pub fn build_aria2_metadata_args(magnet: &str, meta_dir: &Path) -> Vec<String> {
    vec![
        "--summary-interval=1".to_string(),
        "--console-log-level=notice".to_string(),
        "--download-result=hide".to_string(),
        "--seed-time=0".to_string(),
        "--enable-dht=true".to_string(),
        "--bt-metadata-only=true".to_string(),
        "--bt-save-metadata=true".to_string(),
        "--bt-stop-timeout=25".to_string(),
        "--bt-tracker-connect-timeout=12".to_string(),
        "--allow-overwrite=true".to_string(),
        "--dir".to_string(),
        meta_dir.to_string_lossy().to_string(),
        magnet.to_string(),
    ]
}

async fn run_aria2_process<F>(
    bin: &Path,
    args: &[String],
    cancel_flag: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(Aria2Progress) + Send,
{
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| anyhow!("No se pudo lanzar aria2c: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("No se pudo capturar stdout de aria2c"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("No se pudo capturar stderr de aria2c"))?;

    let mut out_lines = BufReader::new(stdout).lines();
    let mut err_lines = BufReader::new(stderr).lines();
    let mut out_closed = false;
    let mut err_closed = false;
    let mut recent_errors: Vec<String> = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(200));

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(anyhow!("Descarga cancelada o pausada por el usuario"));
        }
        if out_closed && err_closed {
            break;
        }

        tokio::select! {
            _ = tick.tick() => {
                if cancel_flag.load(Ordering::Relaxed) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(anyhow!("Descarga cancelada o pausada por el usuario"));
                }
            }
            res = out_lines.next_line(), if !out_closed => {
                match res {
                    Ok(Some(line)) => {
                        if let Some(p) = parse_aria2_line(&line) {
                            on_progress(p);
                        } else if line.contains("[ERROR]") || line.contains("errorCode=") {
                            if recent_errors.len() >= 6 {
                                recent_errors.remove(0);
                            }
                            recent_errors.push(line.trim().to_string());
                        }
                    }
                    Ok(None) | Err(_) => {
                        out_closed = true;
                    }
                }
            }
            res = err_lines.next_line(), if !err_closed => {
                match res {
                    Ok(Some(line)) => {
                        if let Some(p) = parse_aria2_line(&line) {
                            on_progress(p);
                        } else if !line.trim().is_empty() {
                            if recent_errors.len() >= 6 {
                                recent_errors.remove(0);
                            }
                            recent_errors.push(line.trim().to_string());
                        }
                    }
                    Ok(None) | Err(_) => {
                        err_closed = true;
                    }
                }
            }
        }
    }

    let status = child.wait().await?;
    if !status.success() {
        let detail = if recent_errors.is_empty() {
            format!("código de salida {:?}", status.code())
        } else {
            format!(
                "código {:?}: {}",
                status.code(),
                recent_errors.join(" | ")
            )
        };
        return Err(anyhow!("aria2c falló ({detail})"));
    }
    Ok(())
}

/// Descarga un único archivo seleccionado de un `.torrent` o enlace `magnet:` usando `aria2c`.
/// Para `magnet:` con `file_index > 0`, primero resuelve el `.torrent` de metadatos en un directorio
/// temporal y luego aplica `--select-file` de forma segura sin conflictos.
pub async fn download_torrent_single_file<F>(
    aria2_path: &str,
    torrent_or_magnet: &str,
    file_index: i32,
    out_dir: &Path,
    cancel_flag: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(Aria2Progress) + Send,
{
    let bin = find_aria2c(aria2_path).ok_or_else(|| {
        anyhow!(
            "aria2c no está disponible en el sistema (fallback automático a espejos HTTP directo)"
        )
    })?;

    std::fs::create_dir_all(out_dir)?;

    let trimmed_target = torrent_or_magnet.trim();
    let mut temp_meta_dir: Option<PathBuf> = None;
    let effective_target = if trimmed_target.starts_with("magnet:") && file_index > 0 {
        let mdir = out_dir.join(format!(".rv_meta_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&mdir)?;
        temp_meta_dir = Some(mdir.clone());

        let meta_args = build_aria2_metadata_args(trimmed_target, &mdir);
        let meta_res = run_aria2_process(&bin, &meta_args, cancel_flag.clone(), |_| {}).await;
        if let Err(e) = meta_res {
            let _ = std::fs::remove_dir_all(&mdir);
            return Err(anyhow!("No se pudieron resolver metadatos del magnet: {e}"));
        }

        let torrent_file = std::fs::read_dir(&mdir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("torrent"));

        match torrent_file {
            Some(tf) => tf.to_string_lossy().to_string(),
            None => {
                let _ = std::fs::remove_dir_all(&mdir);
                return Err(anyhow!(
                    "El enlace magnet no devolvió metadatos .torrent (sin peers activos)"
                ));
            }
        }
    } else {
        trimmed_target.to_string()
    };

    let dl_args = build_aria2_download_args(&effective_target, file_index, out_dir);
    let dl_res = run_aria2_process(&bin, &dl_args, cancel_flag, &mut on_progress).await;

    if let Some(mdir) = temp_meta_dir {
        let _ = std::fs::remove_dir_all(&mdir);
    }

    if dl_res.is_err() {
        let _ = cleanup_aria2_control_files(out_dir);
    }

    dl_res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_linea_progreso_aria2c() {
        let sample = "[#2089b0 12MiB/100MiB(12%) CN:4 SD:2 DL:2.5MiB ETA:35s]";
        let p = parse_aria2_line(sample).unwrap();
        assert_eq!(p.downloaded_bytes, 12 * 1024 * 1024);
        assert_eq!(p.total_bytes, 100 * 1024 * 1024);
        assert_eq!(p.speed_bps, (2.5 * 1024.0 * 1024.0) as u64);
        assert_eq!(p.eta_seconds, Some(35));
    }

    #[test]
    fn parsea_eta_horas_minutos() {
        assert_eq!(parse_eta("1h2m3s"), Some(3723));
        assert_eq!(parse_eta("4m10s"), Some(250));
    }

    #[test]
    fn flags_aria2_evitan_select_file_en_magnet_sin_metadata() {
        let out = Path::new("/tmp/rv_test");
        let mag_args = build_aria2_download_args("magnet:?xt=urn:btih:1234", 5, out);
        assert!(!mag_args.iter().any(|a| a.starts_with("--select-file=")));
        assert!(mag_args.iter().any(|a| a == "--enable-dht=true"));
        assert!(mag_args.iter().any(|a| a == "--seed-time=0"));
        assert!(mag_args.iter().any(|a| a == "--allow-overwrite=true"));
        assert!(mag_args.iter().any(|a| a == "--auto-file-renaming=false"));

        let tor_args = build_aria2_download_args("/tmp/pack.torrent", 5, out);
        assert!(tor_args.iter().any(|a| a == "--select-file=5"));
        assert!(tor_args.iter().any(|a| a == "--bt-remove-unselected-file=true"));
    }

    #[test]
    fn limpia_archivos_control_aria2_sin_tocar_roms() {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = dir.path().join("game.zip.aria2");
        let rom = dir.path().join("game.zip");
        std::fs::write(&ctrl, b"ctrl").unwrap();
        std::fs::write(&rom, b"rom").unwrap();
        let removed = cleanup_aria2_control_files(dir.path());
        assert_eq!(removed, 1);
        assert!(!ctrl.exists());
        assert!(rom.exists());
    }

    #[tokio::test]
    async fn cancelacion_limpia_proceso_hijo_sin_zombis() {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            cancel_clone.store(true, Ordering::Relaxed);
        });
        let res = run_aria2_process(
            Path::new("/bin/sleep"),
            &["10".to_string()],
            cancel,
            |_| {},
        )
        .await;
        assert!(res.is_err());
        assert!(res.unwrap_err().to_string().contains("cancelada"));
    }
}
