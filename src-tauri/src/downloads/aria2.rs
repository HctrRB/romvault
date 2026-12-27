use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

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

/// Comprueba si `aria2c` está disponible en el sistema.
pub fn find_aria2c(configured_path: &str) -> Option<PathBuf> {
    let p = Path::new(configured_path);
    if p.is_absolute() && p.exists() {
        return Some(p.to_path_buf());
    }
    if let Ok(output) = std::process::Command::new("which").arg(configured_path).output() {
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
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

/// Descarga un único archivo seleccionado de un `.torrent` o magnet usando `aria2c --select-file`.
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
            "No se encontró '{}' en el sistema. Instálalo con: sudo pacman -S aria2 (o ejecuta ./install.sh)",
            aria2_path
        )
    })?;

    std::fs::create_dir_all(out_dir)?;

    let mut cmd = Command::new(bin);
    cmd.arg("--summary-interval=1")
        .arg("--console-log-level=notice")
        .arg("--download-result=hide")
        .arg("--seed-time=0")
        .arg("--bt-remove-unselected-file=true")
        .arg("--bt-stop-timeout=45")
        .arg("--bt-tracker-connect-timeout=15")
        .arg("--max-connection-per-server=8")
        .arg("--split=4")
        .arg("--file-allocation=none")
        .arg("--continue=true")
        .arg("--dir")
        .arg(out_dir);

    if file_index > 0 {
        cmd.arg(format!("--select-file={file_index}"));
    }

    cmd.arg(torrent_or_magnet)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("No se pudo capturar stdout de aria2c"))?;
    let mut lines = BufReader::new(stdout).lines();

    while let Some(line) = lines.next_line().await? {
        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            return Err(anyhow!("Descarga cancelada o pausada por el usuario"));
        }
        if let Some(p) = parse_aria2_line(&line) {
            on_progress(p);
        }
    }

    let status = child.wait().await?;
    if !status.success() {
        return Err(anyhow!("aria2c finalizó con código de salida {:?}", status.code()));
    }
    Ok(())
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
}
