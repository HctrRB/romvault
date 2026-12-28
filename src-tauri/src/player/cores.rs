use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

const LIBRETRO_BUILDBOT_BASE: &str =
    "https://buildbot.libretro.com/nightly/linux/x86_64/latest/";

/// Especificación de un núcleo Libretro nativo embebido en ROMVault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeCoreSpec {
    pub console: &'static str,
    pub core_id: &'static str,
    pub file_name: &'static str,
    pub engine_label: &'static str,
    pub uses_hle_fallback: bool,
}

/// Directorio autocontenido de núcleos Libretro nativos de ROMVault (`~/.local/share/romvault/cores`).
pub fn native_cores_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("ROMVAULT_CORES_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".local/share/romvault/cores")
}

/// Directorio de caché para imágenes de disco extraídas de `.zip`/`.7z` (`.gdi`, `.cue`, `.3ds`, `.iso`).
pub fn native_unpacked_cache_dir() -> PathBuf {
    native_cores_dir().join("unpacked")
}

/// Detecta si el usuario tiene un dump de BIOS de PS2 en `~/Games/BIOS/`.
pub fn has_ps2_bios(bios_dir: &Path) -> bool {
    let check_dir = |dir: &Path| -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let len = path.metadata().map(|m| m.len()).unwrap_or(0);
            // Las BIOS PS2 reales miden ~4 MB (4.194.304 B)
            if len < 2 * 1024 * 1024 {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let is_ps1 = name.starts_with("scph550")
                || name.starts_with("scph1001")
                || name.starts_with("scph7001")
                || name == "openbios.bin";
            if !is_ps1
                && (name.starts_with("scph") || name.starts_with("ps2") || name.contains("rom1"))
                && (name.ends_with(".bin") || name.ends_with(".rom"))
            {
                return true;
            }
        }
        false
    };
    check_dir(bios_dir) || check_dir(&bios_dir.join("pcsx2/bios"))
}

/// Detecta si el usuario tiene BIOS retail de Dreamcast (`dc_boot.bin`) en `~/Games/BIOS/dc/` o `~/Games/BIOS/`.
pub fn has_dc_bios(bios_dir: &Path) -> bool {
    bios_dir.join("dc/dc_boot.bin").exists() || bios_dir.join("dc_boot.bin").exists()
}

/// Devuelve el núcleo Libretro nativo x86_64 embebido óptimo para TODAS las 10 consolas
/// (JIT/dynarec real, multihilo y OpenGL 4.6 nativo; EmulatorJS WASM queda como respaldo).
pub fn native_core_for_console(
    console: &str,
    file_name: &str,
    bios_dir: &Path,
) -> Option<NativeCoreSpec> {
    let low = file_name.to_lowercase();
    match console {
        "snes" => Some(NativeCoreSpec {
            console: "snes",
            core_id: "snes9x",
            file_name: "snes9x_libretro.so",
            engine_label: "Snes9x Nativo (Integrado)",
            uses_hle_fallback: false,
        }),
        "n64" => Some(NativeCoreSpec {
            console: "n64",
            core_id: "mupen64plus_next",
            file_name: "mupen64plus_next_libretro.so",
            engine_label: "Mupen64Plus-Next GL (Integrado · JIT)",
            uses_hle_fallback: false,
        }),
        "gba" => Some(NativeCoreSpec {
            console: "gba",
            core_id: "mgba",
            file_name: "mgba_libretro.so",
            engine_label: "mGBA Nativo (Integrado)",
            uses_hle_fallback: false,
        }),
        "gb" => Some(NativeCoreSpec {
            console: "gb",
            core_id: "gambatte",
            file_name: "gambatte_libretro.so",
            engine_label: "Gambatte GB Nativo (Integrado)",
            uses_hle_fallback: false,
        }),
        "gbc" => Some(NativeCoreSpec {
            console: "gbc",
            core_id: "gambatte",
            file_name: "gambatte_libretro.so",
            engine_label: "Gambatte GBC Nativo (Integrado)",
            uses_hle_fallback: false,
        }),
        "ds" => {
            if crate::player::has_full_nds_bios(bios_dir) {
                Some(NativeCoreSpec {
                    console: "ds",
                    core_id: "melonds",
                    file_name: "melonds_libretro.so",
                    engine_label: "melonDS GL (Integrado · BIOS+JIT)",
                    uses_hle_fallback: false,
                })
            } else {
                Some(NativeCoreSpec {
                    console: "ds",
                    core_id: "desmume",
                    file_name: "desmume_libretro.so",
                    engine_label: "DeSmuME GL (Integrado · JIT)",
                    uses_hle_fallback: true,
                })
            }
        }
        "ps1" => {
            if !low.ends_with(".7z") && crate::player::find_retail_ps1_bios(bios_dir).is_some() {
                Some(NativeCoreSpec {
                    console: "ps1",
                    core_id: "swanstation",
                    file_name: "swanstation_libretro.so",
                    engine_label: "SwanStation GL (Integrado · PGXP+JIT)",
                    uses_hle_fallback: false,
                })
            } else {
                Some(NativeCoreSpec {
                    console: "ps1",
                    core_id: "pcsx_rearmed",
                    file_name: "pcsx_rearmed_libretro.so",
                    engine_label: "PCSX-ReARMed Nativo (Integrado · HLE+JIT)",
                    uses_hle_fallback: true,
                })
            }
        }
        "dreamcast" => Some(NativeCoreSpec {
            console: "dreamcast",
            core_id: "flycast",
            file_name: "flycast_libretro.so",
            engine_label: if has_dc_bios(bios_dir) {
                "Flycast GL (Integrado · BIOS)"
            } else {
                "Flycast GL (Integrado · HLE)"
            },
            uses_hle_fallback: !has_dc_bios(bios_dir),
        }),
        "3ds" => {
            if low.ends_with(".cia") {
                Some(NativeCoreSpec {
                    console: "3ds",
                    core_id: "citra",
                    file_name: "citra_libretro.so",
                    engine_label: "Citra 3DS GL (Integrado)",
                    uses_hle_fallback: true,
                })
            } else {
                Some(NativeCoreSpec {
                    console: "3ds",
                    core_id: "azahar",
                    file_name: "azahar_libretro.so",
                    engine_label: "Azahar 3DS GL (Integrado · JIT)",
                    uses_hle_fallback: true,
                })
            }
        }
        "ps2" => {
            if has_ps2_bios(bios_dir) {
                Some(NativeCoreSpec {
                    console: "ps2",
                    core_id: "pcsx2",
                    file_name: "pcsx2_libretro.so",
                    engine_label: "LRPS2 / PCSX2 GL (Integrado · BIOS)",
                    uses_hle_fallback: false,
                })
            } else {
                Some(NativeCoreSpec {
                    console: "ps2",
                    core_id: "play",
                    file_name: "play_libretro.so",
                    engine_label: "Play! PS2 GL (Integrado · HLE sin BIOS)",
                    uses_hle_fallback: true,
                })
            }
        }
        _ => None,
    }
}

/// Lista de todos los núcleos nativos embebidos que ROMVault gestiona offline para las 10 consolas.
pub const PRECACHE_NATIVE_CORES: &[&str] = &[
    "snes9x_libretro.so",
    "mupen64plus_next_libretro.so",
    "mgba_libretro.so",
    "gambatte_libretro.so",
    "desmume_libretro.so",
    "melonds_libretro.so",
    "pcsx_rearmed_libretro.so",
    "swanstation_libretro.so",
    "flycast_libretro.so",
    "azahar_libretro.so",
    "citra_libretro.so",
    "play_libretro.so",
    "pcsx2_libretro.so",
];

/// Asegura que un núcleo `.so` de Libretro esté descargado en `~/.local/share/romvault/cores/`.
pub async fn ensure_native_core_file(client: &Client, core_file_name: &str) -> Result<PathBuf> {
    let dir = native_cores_dir();
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(core_file_name);
    if target.exists() && std::fs::metadata(&target).map(|m| m.len() > 100_000).unwrap_or(false) {
        return Ok(target);
    }

    let url = format!("{LIBRETRO_BUILDBOT_BASE}{core_file_name}.zip");
    tracing::info!("Descargando núcleo Libretro integrado: {url}");
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .with_context(|| format!("Error conectando con Libretro buildbot para {core_file_name}"))?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Libretro buildbot devolvió HTTP {} para {core_file_name}",
            resp.status()
        ));
    }
    let bytes = resp.bytes().await?;
    let tmp_path = dir.join(format!(".{core_file_name}.tmp_rv"));

    let target_clone = target.clone();
    let bytes_vec = bytes.to_vec();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes_vec))
            .context("Archivo ZIP de núcleo Libretro inválido")?;
        if archive.is_empty() {
            return Err(anyhow!("El ZIP del núcleo Libretro está vacío"));
        }
        let mut entry = archive.by_index(0)?;
        let mut out = std::fs::File::create(&tmp_path)?;
        std::io::copy(&mut entry, &mut out)?;
        drop(out);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&tmp_path, &target_clone)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("Error interno extrayendo núcleo: {e}"))??;

    Ok(target)
}

/// Pre-descarga todos los núcleos nativos embebidos para uso 100% offline.
pub async fn precache_all_native_cores(client: &Client) -> Result<String, String> {
    let mut downloaded = 0usize;
    let mut cached = 0usize;
    let mut failed = Vec::new();
    let dir = native_cores_dir();
    let _ = std::fs::create_dir_all(&dir);

    for core in PRECACHE_NATIVE_CORES {
        let p = dir.join(core);
        if p.exists() && std::fs::metadata(&p).map(|m| m.len() > 100_000).unwrap_or(false) {
            cached += 1;
            continue;
        }
        match ensure_native_core_file(client, core).await {
            Ok(_) => downloaded += 1,
            Err(e) => failed.push(format!("{core}: {e}")),
        }
    }

    if failed.is_empty() {
        Ok(format!(
            "Motores nativos listos offline: {downloaded} descargados, {cached} ya cacheados ({} núcleos).",
            PRECACHE_NATIVE_CORES.len()
        ))
    } else {
        Ok(format!(
            "Motores nativos parciales: {downloaded} descargados, {cached} ya cacheados, {} fallaron ({}).",
            failed.len(),
            failed.join(", ")
        ))
    }
}

/// Prepara los directorios BIOS que esperan núcleos nativos (p. ej. `pcsx2/bios` para LRPS2 y `dc/` para Flycast).
pub fn prepare_bios_layout_for_core(bios_dir: &Path, console: &str) {
    let _ = std::fs::create_dir_all(bios_dir);
    if console == "dreamcast" {
        let dc_dir = bios_dir.join("dc");
        let _ = std::fs::create_dir_all(&dc_dir);
        for fname in ["dc_boot.bin", "dc_flash.bin"] {
            let root_f = bios_dir.join(fname);
            let sub_f = dc_dir.join(fname);
            if root_f.exists() && !sub_f.exists() {
                let _ = std::fs::copy(&root_f, &sub_f);
            }
        }
    } else if console == "ps2" {
        let pcsx2_bios = bios_dir.join("pcsx2/bios");
        let _ = std::fs::create_dir_all(&pcsx2_bios);
        if let Ok(entries) = std::fs::read_dir(bios_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let len = p.metadata().map(|m| m.len()).unwrap_or(0);
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if len >= 2 * 1024 * 1024
                    && (name.starts_with("scph") || name.starts_with("ps2") || name.contains("rom1"))
                    && (name.ends_with(".bin") || name.ends_with(".rom"))
                {
                    let dst = pcsx2_bios.join(entry.file_name());
                    if !dst.exists() {
                        #[cfg(unix)]
                        let _ = std::os::unix::fs::symlink(&p, &dst);
                    }
                }
            }
        }
    }
}

/// Extensiones prioritarias de imagen jugable dentro de un archivo comprimido para núcleos nativos.
fn playable_priority(console: &str, name: &str) -> Option<u8> {
    let low = name.to_lowercase();
    if low.ends_with(".txt") || low.ends_with(".nfo") || low.ends_with(".md") || low.ends_with(".xml") {
        return None;
    }
    match console {
        "snes" => {
            if low.ends_with(".sfc") { Some(100) }
            else if low.ends_with(".smc") { Some(95) }
            else { None }
        }
        "n64" => {
            if low.ends_with(".z64") { Some(100) }
            else if low.ends_with(".n64") { Some(95) }
            else if low.ends_with(".v64") { Some(90) }
            else { None }
        }
        "gba" => {
            if low.ends_with(".gba") { Some(100) } else { None }
        }
        "gb" => {
            if low.ends_with(".gb") { Some(100) } else { None }
        }
        "gbc" => {
            if low.ends_with(".gbc") { Some(100) }
            else if low.ends_with(".gb") { Some(90) }
            else { None }
        }
        "ds" => {
            if low.ends_with(".nds") { Some(100) } else { None }
        }
        "dreamcast" => {
            if low.ends_with(".gdi") { Some(100) }
            else if low.ends_with(".chd") { Some(95) }
            else if low.ends_with(".cdi") { Some(90) }
            else if low.ends_with(".cue") { Some(85) }
            else if low.ends_with(".m3u") { Some(80) }
            else { None }
        }
        "3ds" => {
            if low.ends_with(".3ds") { Some(100) }
            else if low.ends_with(".cci") { Some(95) }
            else if low.ends_with(".cxi") { Some(90) }
            else if low.ends_with(".3dsx") { Some(85) }
            else if low.ends_with(".cia") { Some(80) }
            else { None }
        }
        "ps2" => {
            if low.ends_with(".chd") { Some(100) }
            else if low.ends_with(".iso") { Some(95) }
            else if low.ends_with(".cso") { Some(90) }
            else if low.ends_with(".cue") { Some(85) }
            else if low.ends_with(".elf") { Some(80) }
            else if low.ends_with(".bin") { Some(70) }
            else { None }
        }
        "ps1" => {
            if low.ends_with(".chd") { Some(100) }
            else if low.ends_with(".cue") { Some(95) }
            else if low.ends_with(".pbp") { Some(90) }
            else if low.ends_with(".iso") { Some(85) }
            else if low.ends_with(".bin") { Some(70) }
            else { None }
        }
        _ => None,
    }
}

/// Si la ROM está en `.zip` o `.7z` (p. ej. Dreamcast `.gdi` + pistas `.bin`/`.raw` en ZIP,
/// o PS2/3DS comprimidos), extrae su contenido a una carpeta de caché estable y devuelve
/// la ruta al descriptor jugable (`.gdi`, `.cue`, `.chd`, `.iso`, `.3ds`, `.cci`).
pub fn prepare_rom_for_native_core(console: &str, rom_path: &Path) -> Result<PathBuf> {
    prepare_rom_for_native_core_in(console, rom_path, &native_unpacked_cache_dir())
}

/// Variante parametrizada por directorio de caché (permite aislamiento completo en tests)
/// con extracción bufferizada (512 KB) y marcador atómico `.rv_complete`.
pub fn prepare_rom_for_native_core_in(
    console: &str,
    rom_path: &Path,
    cache_root: &Path,
) -> Result<PathBuf> {
    if !rom_path.exists() {
        return Err(anyhow!("Archivo ROM no encontrado: {}", rom_path.display()));
    }

    // Si es una playlist .m3u multidisco que referencia discos comprimidos (.zip/.7z),
    // descomprimir cada disco en la caché y generar un .m3u resuelto para cambio de disco nativo.
    if rom_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u"))
    {
        if let Ok(content) = std::fs::read_to_string(rom_path) {
            let base_dir = rom_path.parent().unwrap_or_else(|| Path::new("."));
            let lines: Vec<String> = content
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(String::from)
                .collect();
            let needs_unpack = lines.iter().any(|l| {
                let low = l.to_lowercase();
                low.ends_with(".zip") || low.ends_with(".7z")
            });
            if needs_unpack && !lines.is_empty() {
                let mut resolved_lines = Vec::with_capacity(lines.len());
                for rel in &lines {
                    let disc_path = if Path::new(rel).is_absolute() {
                        PathBuf::from(rel)
                    } else {
                        base_dir.join(rel)
                    };
                    if disc_path.exists() {
                        let unpacked = prepare_rom_for_native_core_in(console, &disc_path, cache_root)?;
                        resolved_lines.push(unpacked.to_string_lossy().to_string());
                    }
                }
                if !resolved_lines.is_empty() {
                    let mut h = Sha1::new();
                    h.update(rom_path.to_string_lossy().as_bytes());
                    for rl in &resolved_lines {
                        h.update(rl.as_bytes());
                    }
                    let key = hex::encode(h.finalize())[..16].to_string();
                    let m3u_cache_dir = cache_root.join("m3u");
                    std::fs::create_dir_all(&m3u_cache_dir)?;
                    let resolved_m3u = m3u_cache_dir.join(format!("{console}_{key}.m3u"));
                    std::fs::write(&resolved_m3u, resolved_lines.join("\n") + "\n")?;
                    return Ok(resolved_m3u);
                }
            }
        }
        return Ok(rom_path.to_path_buf());
    }

    let mut magic = [0u8; 6];
    let n = {
        let mut f = std::fs::File::open(rom_path)?;
        f.read(&mut magic)?
    };
    let is_zip = n >= 4 && magic[..4] == [b'P', b'K', 0x03, 0x04];
    let is_7z = n >= 6 && magic[..6] == [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C];

    if !is_zip && !is_7z {
        return Ok(rom_path.to_path_buf());
    }

    let meta = std::fs::metadata(rom_path)?;
    let mut h = Sha1::new();
    h.update(rom_path.to_string_lossy().as_bytes());
    h.update(meta.len().to_le_bytes());
    let key = hex::encode(h.finalize())[..16].to_string();

    let extract_dir = cache_root.join(format!("{console}_{key}"));
    let sentinel = extract_dir.join(".rv_complete");
    let find_best_in_dir = |dir: &Path| -> Option<PathBuf> {
        let mut best: Option<(u8, PathBuf)> = None;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if let Some(prio) = playable_priority(console, name) {
                        if best.as_ref().map(|(bp, _)| prio > *bp).unwrap_or(true) {
                            best = Some((prio, p));
                        }
                    }
                }
            }
        }
        best.map(|(_, p)| p)
    };

    if sentinel.exists() {
        if let Some(existing) = find_best_in_dir(&extract_dir) {
            return Ok(existing);
        }
    } else if extract_dir.exists() {
        // Extracción previa incompleta o interrumpida: limpiar antes de re-extraer
        let _ = std::fs::remove_dir_all(&extract_dir);
    }

    std::fs::create_dir_all(&extract_dir)?;

    if is_zip {
        use std::io::Write;
        let file = std::fs::File::open(rom_path)?;
        let mut archive = zip::ZipArchive::new(std::io::BufReader::with_capacity(512 * 1024, file))?;
        let mut copy_buf = vec![0u8; 512 * 1024];
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let out_path = extract_dir.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out_f = std::io::BufWriter::with_capacity(
                    512 * 1024,
                    std::fs::File::create(&out_path)?,
                );
                loop {
                    let read_n = entry.read(&mut copy_buf)?;
                    if read_n == 0 {
                        break;
                    }
                    out_f.write_all(&copy_buf[..read_n])?;
                }
                out_f.flush()?;
            }
        }
    } else if is_7z {
        extract_7z_native_with_fallback(rom_path, &extract_dir)?;
    }

    let best = find_best_in_dir(&extract_dir)
        .ok_or_else(|| anyhow!("No se encontró ninguna imagen jugable de {console} dentro del archivo"))?;
    let _ = std::fs::write(&sentinel, b"ok");
    Ok(best)
}

/// Descomprime un archivo `.7z` de forma nativa en Rust puro (`sevenz-rust2`),
/// sin requerir que el usuario tenga `7z` instalado en el sistema (con respaldo opcional a `7z` solo si falla).
pub fn extract_7z_native_with_fallback(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dest_dir)?;
    match sevenz_rust2::decompress_file(archive_path, dest_dir) {
        Ok(()) => Ok(()),
        Err(native_err) => {
            tracing::warn!(
                "Descompresión .7z nativa falló ({native_err}), intentando respaldo con 7z del sistema"
            );
            let output = std::process::Command::new("7z")
                .args(["x", "-y", &format!("-o{}", dest_dir.display())])
                .arg(archive_path)
                .output()
                .with_context(|| {
                    format!(
                        "Error descomprimiendo .7z de forma nativa ({native_err}) y no se encontró 7z en PATH"
                    )
                })?;
            if !output.status.success() {
                return Err(anyhow!(
                    "Error extrayendo .7z: nativo=({native_err}); 7z=({})",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn selecciona_cores_nativos_optimos_con_y_sin_bios() {
        let dir = tempfile::tempdir().unwrap();
        let dc = native_core_for_console("dreamcast", "sonic.chd", dir.path()).unwrap();
        assert_eq!(dc.core_id, "flycast");
        assert!(dc.uses_hle_fallback);

        let ds3 = native_core_for_console("3ds", "mario.3ds", dir.path()).unwrap();
        assert_eq!(ds3.core_id, "azahar");

        let ds3_cia = native_core_for_console("3ds", "game.cia", dir.path()).unwrap();
        assert_eq!(ds3_cia.core_id, "citra");

        let ps2_hle = native_core_for_console("ps2", "cvs2.iso", dir.path()).unwrap();
        assert_eq!(ps2_hle.core_id, "play");
        assert!(ps2_hle.uses_hle_fallback);

        // Al añadir una BIOS PS2 real de 4 MB, cambia automáticamente a LRPS2/PCSX2
        std::fs::write(dir.path().join("scph39001.bin"), vec![0u8; 4 * 1024 * 1024]).unwrap();
        let ps2_bios = native_core_for_console("ps2", "cvs2.iso", dir.path()).unwrap();
        assert_eq!(ps2_bios.core_id, "pcsx2");
        assert!(!ps2_bios.uses_hle_fallback);
    }

    #[test]
    fn extrae_gdi_multitrack_de_zip_dreamcast() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("game_dc.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("game.gdi", opts).unwrap();
            zw.write_all(b"3\n1 0 4 2352 track01.bin 0\n").unwrap();
            zw.start_file("track01.bin", opts).unwrap();
            zw.write_all(b"DATA").unwrap();
            zw.finish().unwrap();
        }
        let cache_dir = dir.path().join("unpacked_cache");
        let out = prepare_rom_for_native_core_in("dreamcast", &zip_path, &cache_dir).unwrap();
        assert!(out.to_string_lossy().ends_with("game.gdi"));
        assert!(out.parent().unwrap().join("track01.bin").exists());
        assert!(out.parent().unwrap().join(".rv_complete").exists());
    }

    #[test]
    fn extrae_7z_nativo_en_rust_sin_binario_externo() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("game.iso"), b"ISO9660-TEST-PAYLOAD-1234567890").unwrap();
        let archive = dir.path().join("game.7z");
        sevenz_rust2::compress_to_path(&src_dir, &archive).unwrap();

        let cache_dir = dir.path().join("unpacked_cache");
        let out = prepare_rom_for_native_core_in("ps2", &archive, &cache_dir).unwrap();
        assert!(out.to_string_lossy().ends_with("game.iso"));
        assert_eq!(std::fs::read(&out).unwrap(), b"ISO9660-TEST-PAYLOAD-1234567890");
    }
}
