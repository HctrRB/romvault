use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, EmulatorConfig};

/// Resultado de aplicar el perfil óptimo estilo EmuDeck.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmuDeckApplyResult {
    pub files_written: Vec<String>,
    pub directories_created: Vec<String>,
    pub flatpak_overrides_applied: Vec<String>,
    pub emulators_configured: usize,
    pub message: String,
}

/// Resultado de descargar los cores oficiales de Libretro.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreDownloadResult {
    pub downloaded: Vec<String>,
    pub failed: Vec<String>,
    pub target_dirs: Vec<String>,
    pub message: String,
}

const RETROARCH_CORES: &[&str] = &[
    "snes9x_libretro.so",
    "mgba_libretro.so",
    "gambatte_libretro.so",
    "melonds_libretro.so",
    "swanstation_libretro.so",
    "flycast_libretro.so",
];

fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn flatpak_installed(app_id: &str) -> bool {
    Command::new("flatpak")
        .args(["info", app_id])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Actualiza o añade claves `key = "value"` (estilo RetroArch `.cfg`) preservando el resto del archivo.
fn upsert_retroarch_cfg(path: &Path, entries: &[(&str, String)]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = if path.exists() {
        let backup = path.with_extension("cfg.bak");
        if !backup.exists() {
            let _ = std::fs::copy(path, backup);
        }
        std::fs::read_to_string(path).unwrap_or_default()
    } else {
        String::new()
    };

    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut lines: Vec<String> = Vec::new();
    let mut index_by_key: BTreeMap<String, usize> = BTreeMap::new();

    for line in existing.lines() {
        let trimmed = line.trim();
        if let Some((k, _)) = trimmed.split_once('=') {
            let key = k.trim().to_string();
            if !key.starts_with('#') && !key.is_empty() {
                index_by_key.insert(key, lines.len());
            }
        }
        lines.push(line.to_string());
    }

    for (k, v) in entries {
        let formatted = format!("{k} = \"{v}\"");
        map.insert((*k).to_string(), formatted.clone());
        if let Some(&idx) = index_by_key.get(*k) {
            lines[idx] = formatted;
        } else {
            lines.push(formatted);
        }
    }

    std::fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

/// Escribe o actualiza secciones INI estándar (DuckStation / PCSX2).
fn upsert_ini(path: &Path, sections: &[(&str, Vec<(&str, String)>)]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let backup = path.with_extension("ini.bak");
        if !backup.exists() {
            let _ = std::fs::copy(path, backup);
        }
    }

    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut parsed: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current_section = String::new();

    for line in existing.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            current_section = t[1..t.len() - 1].to_string();
            parsed.entry(current_section.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            parsed
                .entry(current_section.clone())
                .or_default()
                .insert(k.trim().to_string(), v.trim().to_string());
        }
    }

    for (sec, kv_list) in sections {
        let entry = parsed.entry((*sec).to_string()).or_default();
        for (k, v) in kv_list {
            entry.insert((*k).to_string(), v.clone());
        }
    }

    let mut out = String::new();
    for (sec, kvs) in parsed {
        if !sec.is_empty() {
            out.push_str(&format!("[{sec}]\n"));
        }
        for (k, v) in kvs {
            out.push_str(&format!("{k} = {v}\n"));
        }
        out.push('\n');
    }

    std::fs::write(path, out)?;
    Ok(())
}

/// Genera y aplica la configuración óptima estilo EmuDeck dentro de un `home_dir` dado
/// (permite tanto su uso real sobre `$HOME` como tests aislados en `tempfile`).
pub fn apply_emudeck_profile_to_home(
    home_dir: &Path,
    config: &mut AppConfig,
    run_flatpak_overrides: bool,
) -> Result<EmuDeckApplyResult> {
    let games_root = home_dir.join("Games");
    let bios_dir = games_root.join("BIOS");
    let dc_bios_dir = bios_dir.join("dc");
    let saves_ra = games_root.join("Saves/retroarch");
    let saves_ds = games_root.join("Saves/duckstation");
    let saves_ps2 = games_root.join("Saves/pcsx2");
    let saves_3ds = games_root.join("Saves/azahar");
    let states_ra = games_root.join("States/retroarch");
    let states_ds = games_root.join("States/duckstation");
    let states_ps2 = games_root.join("States/pcsx2");

    let dirs_list = [
        &bios_dir,
        &dc_bios_dir,
        &saves_ra,
        &saves_ds,
        &saves_ps2,
        &saves_3ds,
        &states_ra,
        &states_ds,
        &states_ps2,
    ];
    let mut directories_created = Vec::new();
    for d in dirs_list {
        std::fs::create_dir_all(d)?;
        directories_created.push(d.to_string_lossy().to_string());
    }

    // 1. RetroArch CFG (nativo + Flatpak) con parámetros y hotkeys estándar de EmuDeck
    let ra_entries: Vec<(&str, String)> = vec![
        ("video_driver", "vulkan".into()),
        ("menu_driver", "ozone".into()),
        ("video_fullscreen", "true".into()),
        ("video_vsync", "true".into()),
        ("video_threaded", "true".into()),
        ("input_autodetect_enable", "true".into()),
        ("savestate_auto_save", "true".into()),
        ("savestate_auto_load", "true".into()),
        ("rewind_enable", "true".into()),
        ("pause_nonactive", "true".into()),
        ("system_directory", bios_dir.to_string_lossy().to_string()),
        ("savefile_directory", saves_ra.to_string_lossy().to_string()),
        ("savestate_directory", states_ra.to_string_lossy().to_string()),
        // Hotkeys estándar EmuDeck (Select + combinación)
        ("input_enable_hotkey_btn", "6".into()),      // Select
        ("input_exit_emulator_btn", "7".into()),      // Start
        ("input_save_state_btn", "5".into()),         // R1
        ("input_load_state_btn", "4".into()),         // L1
        ("input_toggle_fast_forward_btn", "10".into()), // R2
        ("input_rewind_btn", "9".into()),             // L2
        ("input_menu_toggle_gamepad_combo", "4".into()), // L3+R3
    ];

    let mut files_written = Vec::new();
    let ra_paths = [
        home_dir.join(".config/retroarch/retroarch.cfg"),
        home_dir.join(".var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg"),
    ];
    for p in &ra_paths {
        upsert_retroarch_cfg(p, &ra_entries)?;
        files_written.push(p.to_string_lossy().to_string());
    }

    // 2. DuckStation (PS1) — Vulkan, upscaling 3x, PGXP, pantalla completa
    let ds_sections = vec![
        (
            "GPU",
            vec![
                ("Renderer", "Vulkan".into()),
                ("ResolutionScale", "3".into()),
                ("PGXPEnable", "true".into()),
                ("TrueColor", "true".into()),
            ],
        ),
        ("Display", vec![("StartFullscreen", "true".into())]),
        ("BIOS", vec![("SearchDirectory", bios_dir.to_string_lossy().to_string())]),
        (
            "Folders",
            vec![
                ("SaveStates", states_ds.to_string_lossy().to_string()),
                ("MemoryCards", saves_ds.to_string_lossy().to_string()),
            ],
        ),
    ];
    let ds_paths = [
        home_dir.join(".local/share/duckstation/settings.ini"),
        home_dir.join(".var/app/org.duckstation.DuckStation/config/duckstation/settings.ini"),
    ];
    for p in &ds_paths {
        upsert_ini(p, &ds_sections)?;
        files_written.push(p.to_string_lossy().to_string());
    }

    // 3. PCSX2 (PS2) — Vulkan (14), upscaling 3x, blending accurate, widescreen patches, fullscreen
    let pcsx2_sections = vec![
        (
            "EmuCore/GS",
            vec![
                ("Renderer", "14".into()),
                ("upscale_multiplier", "3".into()),
                ("accurate_blending_unit", "1".into()),
            ],
        ),
        ("EmuCore", vec![("EnableWideScreenPatches", "true".into())]),
        ("UI", vec![("StartFullscreen", "true".into())]),
        (
            "Folders",
            vec![
                ("Bios", bios_dir.to_string_lossy().to_string()),
                ("SaveStates", states_ps2.to_string_lossy().to_string()),
                ("MemoryCards", saves_ps2.to_string_lossy().to_string()),
            ],
        ),
    ];
    let pcsx2_paths = [
        home_dir.join(".config/PCSX2/inis/PCSX2.ini"),
        home_dir.join(".var/app/net.pcsx2.PCSX2/config/PCSX2/inis/PCSX2.ini"),
    ];
    for p in &pcsx2_paths {
        upsert_ini(p, &pcsx2_sections)?;
        files_written.push(p.to_string_lossy().to_string());
    }

    // 4. Permisos Flatpak para que los emuladores puedan leer ~/Games/{ROMs,BIOS,Saves,States}
    let mut flatpak_overrides_applied = Vec::new();
    let flatpak_ids = [
        "org.libretro.RetroArch",
        "org.duckstation.DuckStation",
        "net.pcsx2.PCSX2",
        "net.kuribo64.melonDS",
        "org.flycast.Flycast",
        "org.azahar_emu.Azahar",
    ];
    if run_flatpak_overrides && command_exists("flatpak") {
        let fs_arg = format!("--filesystem={}", games_root.to_string_lossy());
        for app_id in flatpak_ids {
            if flatpak_installed(app_id) {
                if let Ok(st) = Command::new("flatpak")
                    .args(["override", "--user", &fs_arg, app_id])
                    .status()
                {
                    if st.success() {
                        flatpak_overrides_applied.push(app_id.to_string());
                    }
                }
            }
        }
    }

    // 5. Auto-configurar los 9 emuladores en AppConfig con argumentos exactos estilo EmuDeck
    let (ra_cmd, ra_cores_dir) = if command_exists("retroarch") {
        ("retroarch".to_string(), "~/.config/retroarch/cores".to_string())
    } else if flatpak_installed("org.libretro.RetroArch") {
        (
            "flatpak run org.libretro.RetroArch".to_string(),
            "~/.var/app/org.libretro.RetroArch/config/retroarch/cores".to_string(),
        )
    } else {
        (
            "flatpak run org.libretro.RetroArch".to_string(),
            "~/.var/app/org.libretro.RetroArch/config/retroarch/cores".to_string(),
        )
    };

    let make_ra = |label: &str, core: &str| EmulatorConfig {
        name: label.into(),
        command: ra_cmd.clone(),
        args: vec!["-f".into(), "-L".into(), format!("{ra_cores_dir}/{core}")],
        supports_save_states: true,
    };

    config.emulators.insert("snes".into(), make_ra("RetroArch (Snes9x · EmuDeck)", "snes9x_libretro.so"));
    config.emulators.insert("gba".into(), make_ra("RetroArch (mGBA · EmuDeck)", "mgba_libretro.so"));
    config.emulators.insert("gb".into(), make_ra("RetroArch (Gambatte · EmuDeck)", "gambatte_libretro.so"));
    config.emulators.insert("gbc".into(), make_ra("RetroArch (Gambatte · EmuDeck)", "gambatte_libretro.so"));

    if command_exists("melonDS") {
        config.emulators.insert(
            "ds".into(),
            EmulatorConfig {
                name: "melonDS Standalone (EmuDeck)".into(),
                command: "melonDS".into(),
                args: vec![],
                supports_save_states: true,
            },
        );
    } else if flatpak_installed("net.kuribo64.melonDS") {
        config.emulators.insert(
            "ds".into(),
            EmulatorConfig {
                name: "melonDS Flatpak (EmuDeck)".into(),
                command: "flatpak run net.kuribo64.melonDS".into(),
                args: vec![],
                supports_save_states: true,
            },
        );
    } else {
        config.emulators.insert("ds".into(), make_ra("RetroArch (melonDS · EmuDeck)", "melonds_libretro.so"));
    }

    if command_exists("azahar") {
        config.emulators.insert(
            "3ds".into(),
            EmulatorConfig {
                name: "Azahar 3DS (EmuDeck)".into(),
                command: "azahar".into(),
                args: vec!["-f".into()],
                supports_save_states: true,
            },
        );
    } else if flatpak_installed("org.azahar_emu.Azahar") {
        config.emulators.insert(
            "3ds".into(),
            EmulatorConfig {
                name: "Azahar Flatpak (EmuDeck)".into(),
                command: "flatpak run org.azahar_emu.Azahar".into(),
                args: vec!["-f".into()],
                supports_save_states: true,
            },
        );
    } else {
        config.emulators.insert("3ds".into(), make_ra("RetroArch (Citra · EmuDeck)", "citra_libretro.so"));
    }

    if command_exists("duckstation-qt") {
        config.emulators.insert(
            "ps1".into(),
            EmulatorConfig {
                name: "DuckStation (EmuDeck)".into(),
                command: "duckstation-qt".into(),
                args: vec!["-batch".into(), "-fullscreen".into()],
                supports_save_states: true,
            },
        );
    } else if flatpak_installed("org.duckstation.DuckStation") {
        config.emulators.insert(
            "ps1".into(),
            EmulatorConfig {
                name: "DuckStation Flatpak (EmuDeck)".into(),
                command: "flatpak run org.duckstation.DuckStation".into(),
                args: vec!["-batch".into(), "-fullscreen".into()],
                supports_save_states: true,
            },
        );
    } else {
        config.emulators.insert("ps1".into(), make_ra("RetroArch (SwanStation · EmuDeck)", "swanstation_libretro.so"));
    }

    if command_exists("pcsx2-qt") {
        config.emulators.insert(
            "ps2".into(),
            EmulatorConfig {
                name: "PCSX2 (EmuDeck)".into(),
                command: "pcsx2-qt".into(),
                args: vec!["-batch".into(), "-fullscreen".into()],
                supports_save_states: true,
            },
        );
    } else {
        config.emulators.insert(
            "ps2".into(),
            EmulatorConfig {
                name: "PCSX2 Flatpak (EmuDeck)".into(),
                command: "flatpak run net.pcsx2.PCSX2".into(),
                args: vec!["-batch".into(), "-fullscreen".into()],
                supports_save_states: true,
            },
        );
    }

    if command_exists("flycast") {
        config.emulators.insert(
            "dreamcast".into(),
            EmulatorConfig {
                name: "Flycast Standalone (EmuDeck)".into(),
                command: "flycast".into(),
                args: vec![],
                supports_save_states: true,
            },
        );
    } else if flatpak_installed("org.flycast.Flycast") {
        config.emulators.insert(
            "dreamcast".into(),
            EmulatorConfig {
                name: "Flycast Flatpak (EmuDeck)".into(),
                command: "flatpak run org.flycast.Flycast".into(),
                args: vec![],
                supports_save_states: true,
            },
        );
    } else {
        config.emulators.insert("dreamcast".into(), make_ra("RetroArch (Flycast · EmuDeck)", "flycast_libretro.so"));
    }
    config.emulators.insert("n64".into(), make_ra("RetroArch (Mupen64Plus-Next · EmuDeck)", "mupen64plus_next_libretro.so"));

    let emulators_configured = config.emulators.len();
    Ok(EmuDeckApplyResult {
        files_written,
        directories_created,
        flatpak_overrides_applied,
        emulators_configured,
        message: format!(
            "Perfil EmuDeck aplicado: {emulators_configured} consolas, Vulkan/3x/PGXP/hotkeys configurados"
        ),
    })
}

/// Descarga y descomprime los cores oficiales de RetroArch desde el buildbot de Libretro.
pub async fn download_retroarch_cores_to(target_dirs: &[PathBuf]) -> Result<CoreDownloadResult> {
    for d in target_dirs {
        std::fs::create_dir_all(d)?;
    }

    let client = Client::builder()
        .user_agent("ROMVault/0.1 (Linux; CachyOS)")
        .timeout(Duration::from_secs(45))
        .build()?;

    let mut downloaded = Vec::new();
    let mut failed = Vec::new();

    for core in RETROARCH_CORES {
        let url = format!("https://buildbot.libretro.com/nightly/linux/x86_64/latest/{core}.zip");
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) => {
                    let cursor = Cursor::new(bytes.to_vec());
                    match zip::ZipArchive::new(cursor) {
                        Ok(mut archive) => {
                            let mut extracted = false;
                            if let Ok(mut entry) = archive.by_index(0) {
                                use std::io::Read;
                                let mut buf = Vec::new();
                                if entry.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                                    for d in target_dirs {
                                        let out = d.join(core);
                                        if std::fs::write(&out, &buf).is_ok() {
                                            extracted = true;
                                        }
                                    }
                                }
                            }
                            if extracted {
                                downloaded.push((*core).to_string());
                            } else {
                                failed.push(format!("{core}: fallo al extraer .so"));
                            }
                        }
                        Err(e) => failed.push(format!("{core}: zip inválido ({e})")),
                    }
                }
                Err(e) => failed.push(format!("{core}: error leyendo cuerpo ({e})")),
            },
            Ok(resp) => failed.push(format!("{core}: HTTP {}", resp.status())),
            Err(e) => failed.push(format!("{core}: {e}")),
        }
    }

    let message = format!(
        "Cores Libretro descargados: {}/{}",
        downloaded.len(),
        RETROARCH_CORES.len()
    );
    Ok(CoreDownloadResult {
        downloaded,
        failed,
        target_dirs: target_dirs.iter().map(|p| p.to_string_lossy().to_string()).collect(),
        message,
    })
}

/// Instala un emulador vía Flatpak en espacio de usuario (`--user`, sin `sudo`).
pub async fn install_emulator_flatpak(app_id: &str) -> Result<String> {
    if !command_exists("flatpak") {
        return Err(anyhow!("Flatpak no está instalado en el sistema"));
    }
    let allowed = [
        "org.libretro.RetroArch",
        "org.duckstation.DuckStation",
        "net.pcsx2.PCSX2",
        "net.kuribo64.melonDS",
        "org.flycast.Flycast",
        "org.azahar_emu.Azahar",
        "org.ppsspp.PPSSPP",
        "org.DolphinEmu.dolphin-emu",
        "net.rpcs3.RPCS3",
    ];
    if !allowed.contains(&app_id) {
        return Err(anyhow!("ID de Flatpak no permitido: {app_id}"));
    }

    let app_id_owned = app_id.to_string();
    tokio::task::spawn_blocking(move || {
        // Asegurar flathub en ámbito --user
        let _ = Command::new("flatpak")
            .args([
                "remote-add",
                "--user",
                "--if-not-exists",
                "flathub",
                "https://dl.flathub.org/repo/flathub.flatpakrepo",
            ])
            .status();

        let output = Command::new("flatpak")
            .args(["install", "--user", "-y", "flathub", &app_id_owned])
            .output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("Error instalando {app_id_owned}: {err}"));
        }
        Ok(format!("{app_id_owned} instalado correctamente (Flatpak --user)"))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genera_configuracion_emudeck_completa() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig::default();
        let res = apply_emudeck_profile_to_home(tmp.path(), &mut cfg, false).unwrap();

        assert_eq!(res.emulators_configured, 10);
        assert!(tmp.path().join("Games/BIOS").exists());
        assert!(tmp.path().join("Games/Saves/retroarch").exists());

        let ra_cfg =
            std::fs::read_to_string(tmp.path().join(".config/retroarch/retroarch.cfg")).unwrap();
        assert!(ra_cfg.contains("video_driver = \"vulkan\""));
        assert!(ra_cfg.contains("savestate_auto_save = \"true\""));
        assert!(ra_cfg.contains("rewind_enable = \"true\""));
        assert!(ra_cfg.contains("input_enable_hotkey_btn = \"6\""));

        let ds_ini =
            std::fs::read_to_string(tmp.path().join(".local/share/duckstation/settings.ini"))
                .unwrap();
        assert!(ds_ini.contains("Renderer = Vulkan"));
        assert!(ds_ini.contains("ResolutionScale = 3"));
        assert!(ds_ini.contains("PGXPEnable = true"));

        let pcsx2_ini =
            std::fs::read_to_string(tmp.path().join(".config/PCSX2/inis/PCSX2.ini")).unwrap();
        assert!(pcsx2_ini.contains("Renderer = 14"));
        assert!(pcsx2_ini.contains("upscale_multiplier = 3"));
        assert!(pcsx2_ini.contains("EnableWideScreenPatches = true"));
    }
}
