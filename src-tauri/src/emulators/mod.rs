pub mod emudeck;
pub mod playlists;

use std::path::Path;
use std::process::Command;

use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};

use crate::config::AppConfig;
use crate::models::{DetectedEmulator, SaveStateInfo};

fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn flatpak_exists(app_id: &str) -> bool {
    Command::new("flatpak")
        .args(["info", app_id])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Detecta qué emuladores están instalados de forma nativa o vía Flatpak en Linux.
pub fn detect_installed_emulators() -> Vec<DetectedEmulator> {
    let presets: &[(&str, &str, &str, &str, &[&str])] = &[
        ("retroarch", "RetroArch", "retroarch", "org.libretro.RetroArch", &["snes", "n64", "gba", "gb", "gbc", "ds", "3ds", "ps1", "dreamcast"]),
        ("duckstation", "DuckStation (PS1)", "duckstation-qt", "org.duckstation.DuckStation", &["ps1"]),
        ("pcsx2", "PCSX2 (PS2)", "pcsx2-qt", "net.pcsx2.PCSX2", &["ps2"]),
        ("ppsspp", "PPSSPP (PSP)", "PPSSPPSDL", "org.ppsspp.PPSSPP", &[]),
        ("dolphin", "Dolphin (GC/Wii)", "dolphin-emu", "org.DolphinEmu.dolphin-emu", &[]),
        ("rpcs3", "RPCS3 (PS3)", "rpcs3", "net.rpcs3.RPCS3", &[]),
        ("azahar", "Azahar / Citra (3DS)", "azahar", "org.azahar_emu.Azahar", &["3ds"]),
    ];

    let mut out = Vec::new();
    for (id, name, native_bin, flatpak_id, consoles) in presets {
        let (installed, cmd, install_type) = if command_exists(native_bin) {
            (true, (*native_bin).to_string(), "nativo".to_string())
        } else if flatpak_exists(flatpak_id) {
            (true, format!("flatpak run {flatpak_id}"), "flatpak".to_string())
        } else {
            (false, (*native_bin).to_string(), "no instalado".to_string())
        };

        out.push(DetectedEmulator {
            id: (*id).to_string(),
            name: (*name).to_string(),
            command: cmd,
            installed,
            install_type,
            consoles: consoles.iter().map(|s| (*s).to_string()).collect(),
        });
    }
    out
}

/// Busca save states existentes para una ROM en su carpeta y directorios estándar de RetroArch/PCSX2/DuckStation.
pub fn list_save_states_for_rom(rom_path: &str) -> Vec<SaveStateInfo> {
    let p = Path::new(rom_path);
    let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };

    let mut dirs_to_scan = Vec::new();
    if let Some(parent) = p.parent() {
        dirs_to_scan.push(parent.to_path_buf());
    }
    if let Some(home) = dirs::home_dir() {
        dirs_to_scan.push(home.join(".config/retroarch/states"));
        dirs_to_scan.push(home.join(".local/share/duckstation/savestates"));
        dirs_to_scan.push(home.join(".config/PCSX2/sstates"));
        dirs_to_scan.push(home.join(".var/app/org.libretro.RetroArch/config/retroarch/states"));
    }

    let mut states = Vec::new();
    for dir in dirs_to_scan {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let low = fname.to_lowercase();
            let matches_stem = fname.starts_with(stem);
            let is_state = low.contains(".state")
                || low.ends_with(".sav")
                || low.ends_with(".p2s")
                || low.ends_with(".srm");
            if matches_stem && is_state && path.is_file() {
                if let Ok(meta) = entry.metadata() {
                    let modified_at = meta
                        .modified()
                        .ok()
                        .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
                        .unwrap_or_default();
                    states.push(SaveStateInfo {
                        path: path.to_string_lossy().to_string(),
                        name: fname.to_string(),
                        modified_at,
                        size_bytes: meta.len(),
                    });
                }
            }
        }
    }

    states.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    states
}

/// Lanza el emulador configurado para la consola con la ROM como argumento y save state opcional.
pub fn launch_emulator(
    config: &AppConfig,
    console: &str,
    rom_path: &str,
    save_state: Option<&str>,
) -> Result<String> {
    if !Path::new(rom_path).exists() {
        return Err(anyhow!("El archivo ROM no existe en disco: {rom_path}"));
    }

    let emu_cfg = config
        .emulators
        .get(console)
        .ok_or_else(|| anyhow!("No hay emulador configurado para la consola '{console}'"))?;

    let cmd_parts: Vec<&str> = emu_cfg.command.split_whitespace().collect();
    if cmd_parts.is_empty() {
        return Err(anyhow!("El comando del emulador para '{console}' está vacío"));
    }

    let mut cmd = Command::new(cmd_parts[0]);
    if cmd_parts.len() > 1 {
        cmd.args(&cmd_parts[1..]);
    }

    // Argumentos extra (ej: `-L /ruta/al/core.so` en RetroArch) con resolución automática de cores en Linux
    for arg in &emu_cfg.args {
        let expanded_path = AppConfig::expand_path(arg);
        let final_arg = if arg.ends_with(".so") && !expanded_path.exists() {
            if let Some(core_name) = expanded_path.file_name() {
                let mut candidates = vec![std::path::PathBuf::from("/usr/lib/libretro").join(core_name)];
                if let Some(home) = dirs::home_dir() {
                    candidates.insert(0, home.join(".config/retroarch/cores").join(core_name));
                    candidates.push(
                        home.join(".var/app/org.libretro.RetroArch/config/retroarch/cores")
                            .join(core_name),
                    );
                }
                candidates
                    .into_iter()
                    .find(|c| c.exists())
                    .unwrap_or(expanded_path)
                    .to_string_lossy()
                    .to_string()
            } else {
                expanded_path.to_string_lossy().to_string()
            }
        } else {
            expanded_path.to_string_lossy().to_string()
        };
        cmd.arg(final_arg);
    }

    // Save state opcional según soporte del emulador
    if let Some(state_path) = save_state.filter(|s| !s.is_empty()) {
        if emu_cfg.supports_save_states {
            let low_cmd = emu_cfg.command.to_lowercase();
            if low_cmd.contains("retroarch") {
                cmd.arg("--load-state").arg(state_path);
            } else if low_cmd.contains("pcsx2") {
                cmd.arg("-statefile").arg(state_path);
            } else if low_cmd.contains("duckstation") {
                cmd.arg("-state").arg(state_path);
            }
        }
    }

    cmd.arg(rom_path);
    cmd.spawn().map_err(|e| {
        anyhow!(
            "No se pudo lanzar '{}' ({e}). Verifica que el emulador esté instalado o ajústalo en Ajustes.",
            emu_cfg.name
        )
    })?;

    Ok(format!("Lanzando {} con {}", emu_cfg.name, Path::new(rom_path).file_name().unwrap_or_default().to_string_lossy()))
}
