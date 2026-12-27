use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const PS1_DEBIAN_POOL_URL: &str = "https://deb.debian.org/debian/pool/main/p/pcsx-redux-mips/";
const PS1_OPENBIOS_SIZE: usize = 524_288;

const GBA_EMIBIOS_URL: &str =
    "https://github.com/coolbho3k/emibios/releases/download/0.2.2/gba_bios.bin";
const GBA_BIOS_SIZE: usize = 16_384;

const SAMEBOY_ZIP_URL: &str =
    "https://github.com/LIJI32/SameBoy/releases/download/v1.0.5/sameboy_winsdl_v1.0.5.zip";
const GB_BOOT_SIZE: usize = 256;
const GBC_BOOT_SIZE: usize = 2_304;

const MELONDS_FREEBIOS_DATA_URL: &str =
    "https://raw.githubusercontent.com/melonDS-emu/melonDS/master/src/FreeBIOS_Data.h";
const NDS_BIOS7_SIZE: usize = 16_384;
const NDS_BIOS9_SIZE: usize = 4_096;

/// Estado de BIOS / firmware para una consola concreta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosStatusEntry {
    pub console: String,
    pub console_name: String,
    pub required: bool,
    /// `"ready_bios"` | `"ready_hle"` | `"missing_proprietary"`
    pub status: String,
    pub installed_files: Vec<String>,
    pub expected_files: Vec<String>,
    pub source_label: String,
    pub notes: String,
}

/// Resultado de instalar / verificar las BIOS open-source legales.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosInstallResult {
    pub installed: Vec<String>,
    pub already_present: Vec<String>,
    pub failed: Vec<String>,
    pub message: String,
}

fn present_files(bios_dir: &Path, candidates: &[&str]) -> Vec<String> {
    candidates
        .iter()
        .filter(|name| {
            let p = bios_dir.join(name);
            p.exists() && std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false)
        })
        .map(|s| (*s).to_string())
        .collect()
}

/// Devuelve el estado detallado de BIOS para las 10 consolas soportadas en ROMVault.
pub fn list_bios_status(bios_dir: &Path) -> Vec<BiosStatusEntry> {
    let ps1_files = present_files(
        bios_dir,
        &["scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin", "openbios.bin"],
    );
    let gba_files = present_files(bios_dir, &["gba_bios.bin"]);
    let gb_files = present_files(bios_dir, &["gb_bios.bin", "dmg_boot.bin"]);
    let gbc_files = present_files(bios_dir, &["gbc_bios.bin", "cgb_boot.bin"]);
    let nds_files = present_files(bios_dir, &["bios7.bin", "bios9.bin", "firmware.bin"]);
    let nds_has_full = bios_dir.join("bios7.bin").exists()
        && bios_dir.join("bios9.bin").exists()
        && bios_dir.join("firmware.bin").exists();

    let dc_dir = bios_dir.join("dc");
    let mut dc_files = Vec::new();
    for name in ["dc_boot.bin", "dc_flash.bin"] {
        if bios_dir.join(name).exists() || dc_dir.join(name).exists() {
            dc_files.push(name.to_string());
        }
    }

    let ps2_files: Vec<String> = std::fs::read_dir(bios_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let low = n.to_lowercase();
            if low.starts_with("scph") && (low.ends_with(".bin") || low.ends_with(".rom")) && !low.starts_with("scph550") && !low.starts_with("scph1001") {
                Some(n)
            } else {
                None
            }
        })
        .collect();

    vec![
        BiosStatusEntry {
            console: "ps1".into(),
            console_name: "PlayStation (PS1)".into(),
            required: false,
            status: if ps1_files.is_empty() { "ready_hle" } else { "ready_bios" }.into(),
            installed_files: ps1_files.clone(),
            expected_files: vec!["scph5501.bin".into(), "scph5500.bin".into(), "scph5502.bin".into(), "openbios.bin".into()],
            source_label: "PCSX-ReARMed HLE integrado (+ BIOS retail opcional)".into(),
            notes: "Arranca al instante sin BIOS externa gracias al HLE integrado de PCSX-ReARMed (soporta .chd, .zip, .bin, .pbp y .7z).".into(),
        },
        BiosStatusEntry {
            console: "gba".into(),
            console_name: "Game Boy Advance".into(),
            required: false,
            status: if gba_files.is_empty() { "ready_hle" } else { "ready_bios" }.into(),
            installed_files: gba_files,
            expected_files: vec!["gba_bios.bin".into()],
            source_label: "emibios v0.2.2 (Open-Source)".into(),
            notes: "Opcional: mGBA incluye HLE integrado; con emibios mejora la compatibilidad de llamadas SWI.".into(),
        },
        BiosStatusEntry {
            console: "gb".into(),
            console_name: "Game Boy".into(),
            required: false,
            status: if gb_files.is_empty() { "ready_hle" } else { "ready_bios" }.into(),
            installed_files: gb_files,
            expected_files: vec!["gb_bios.bin".into()],
            source_label: "SameBoy v1.0.5 Boot ROM (MIT)".into(),
            notes: "Boot ROM open-source lista para Gambatte WASM.".into(),
        },
        BiosStatusEntry {
            console: "gbc".into(),
            console_name: "Game Boy Color".into(),
            required: false,
            status: if gbc_files.is_empty() { "ready_hle" } else { "ready_bios" }.into(),
            installed_files: gbc_files,
            expected_files: vec!["gbc_bios.bin".into()],
            source_label: "SameBoy v1.0.5 Boot ROM (MIT)".into(),
            notes: "Boot ROM open-source lista para Gambatte WASM.".into(),
        },
        BiosStatusEntry {
            console: "ds".into(),
            console_name: "Nintendo DS".into(),
            required: false,
            status: if nds_has_full { "ready_bios" } else { "ready_hle" }.into(),
            installed_files: nds_files,
            expected_files: vec!["bios7.bin".into(), "bios9.bin".into(), "firmware.bin".into()],
            source_label: "melonDS FreeBIOS (BSD-2-Clause) + DeSmuME".into(),
            notes: if nds_has_full {
                "BIOS completa detectada: melonDS WASM activo.".into()
            } else {
                "FreeBIOS ARM7/ARM9 instalada. DeSmuME arranca sin firmware.bin; añade tu dump firmware.bin para activar melonDS.".into()
            },
        },
        BiosStatusEntry {
            console: "snes".into(),
            console_name: "Super Nintendo".into(),
            required: false,
            status: "ready_hle".into(),
            installed_files: vec![],
            expected_files: vec![],
            source_label: "No requerida (Snes9x)".into(),
            notes: "Funciona al 100% sin archivos BIOS externos.".into(),
        },
        BiosStatusEntry {
            console: "n64".into(),
            console_name: "Nintendo 64".into(),
            required: false,
            status: "ready_hle".into(),
            installed_files: vec![],
            expected_files: vec![],
            source_label: "No requerida (Mupen64Plus-Next)".into(),
            notes: "Funciona al 100% sin archivos BIOS externos.".into(),
        },
        BiosStatusEntry {
            console: "dreamcast".into(),
            console_name: "Sega Dreamcast".into(),
            required: false,
            status: if dc_files.len() >= 2 { "ready_bios" } else { "ready_hle" }.into(),
            installed_files: dc_files,
            expected_files: vec!["dc/dc_boot.bin".into(), "dc/dc_flash.bin".into()],
            source_label: "Flycast HLE (motor integrado)".into(),
            notes: "Motor Flycast integrado con HLE BIOS activo por defecto. Opcional: añade tus dumps dc_boot.bin/dc_flash.bin en ~/Games/BIOS/dc/.".into(),
        },
        BiosStatusEntry {
            console: "ps2".into(),
            console_name: "PlayStation 2".into(),
            required: false,
            status: if ps2_files.is_empty() { "ready_hle" } else { "ready_bios" }.into(),
            installed_files: ps2_files,
            expected_files: vec!["scph39001.bin / ps2-0230a.bin".into()],
            source_label: "Play! HLE integrado (+ LRPS2 con dump propio)".into(),
            notes: "Arranca al instante con Play! PS2 HLE integrado sin BIOS. Si añades un dump BIOS PS2 de 4 MB en ~/Games/BIOS/, se activa automáticamente LRPS2/PCSX2.".into(),
        },
        BiosStatusEntry {
            console: "3ds".into(),
            console_name: "Nintendo 3DS".into(),
            required: false,
            status: "ready_hle".into(),
            installed_files: vec![],
            expected_files: vec![],
            source_label: "Azahar / Citra HLE (motor integrado)".into(),
            notes: "Motor 3DS integrado con HLE: ejecuta ROMs .3ds/.cci descifradas sin necesidad de BIOS externa.".into(),
        },
    ]
}

/// Extrae un array C de bytes (p. ej. `bios_ntr_arm7` o `bios_ntr_arm9`) desde `FreeBIOS_Data.h`.
pub fn parse_c_byte_array(source: &str, symbol: &str) -> Option<Vec<u8>> {
    let re_block = Regex::new(&format!(
        r"(?s){}\s*\[\s*[^\]]*\s*\]\s*=\s*\{{([^}}]+)\}}",
        regex::escape(symbol)
    ))
    .ok()?;
    let cap = re_block.captures(source)?;
    let re_num = Regex::new(r"0x[0-9a-fA-F]+|\d+").ok()?;
    let mut out = Vec::new();
    for m in re_num.find_iter(&cap[1]) {
        let tok = m.as_str();
        let val = if let Some(hex_s) = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")) {
            u32::from_str_radix(hex_s, 16).ok()?
        } else {
            tok.parse::<u32>().ok()?
        };
        if val <= 255 {
            out.push(val as u8);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Empaqueta múltiples archivos binarios en un ZIP en memoria sin compresión (`Stored`).
pub fn build_in_memory_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in entries {
            zw.start_file(*name, opts)?;
            zw.write_all(data)?;
        }
        zw.finish()?;
    }
    Ok(buf.into_inner())
}

/// Resuelve los bytes de un archivo BIOS PS1 concreto (`scph5500.bin`, `scph5501.bin`, `scph5502.bin` o `openbios.bin`).
/// Si el dump retail no está presente, devuelve `openbios.bin` como respaldo open-source.
pub fn resolve_ps1_bios_file(bios_dir: &Path, requested_name: &str) -> Option<Vec<u8>> {
    let allowed = ["scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin", "openbios.bin"];
    let low = requested_name.to_lowercase();
    let matched = allowed.iter().find(|n| **n == low)?;

    let exact = bios_dir.join(matched);
    if exact.exists() {
        return std::fs::read(exact).ok();
    }
    // Fallback al dump retail disponible o a OpenBIOS
    for fallback in ["scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin", "openbios.bin"] {
        let p = bios_dir.join(fallback);
        if p.exists() {
            return std::fs::read(p).ok();
        }
    }
    None
}

/// Construye un ZIP en memoria para EmulatorJS con `scph5501.bin`, `scph5500.bin`, `scph5502.bin` y `openbios.bin`.
pub fn build_ps1_bios_zip(bios_dir: &Path) -> Option<Vec<u8>> {
    let b5501 = resolve_ps1_bios_file(bios_dir, "scph5501.bin")?;
    let b5500 = resolve_ps1_bios_file(bios_dir, "scph5500.bin").unwrap_or_else(|| b5501.clone());
    let b5502 = resolve_ps1_bios_file(bios_dir, "scph5502.bin").unwrap_or_else(|| b5501.clone());
    let open = if bios_dir.join("openbios.bin").exists() {
        std::fs::read(bios_dir.join("openbios.bin")).unwrap_or_else(|_| b5501.clone())
    } else {
        b5501.clone()
    };

    build_in_memory_zip(&[
        ("scph5501.bin", &b5501),
        ("scph5500.bin", &b5500),
        ("scph5502.bin", &b5502),
        ("openbios.bin", &open),
    ])
    .ok()
}

/// Construye un ZIP en memoria con `bios7.bin`, `bios9.bin` y `firmware.bin` para `melonDS`.
pub fn build_nds_bios_zip(bios_dir: &Path) -> Option<Vec<u8>> {
    let b7 = std::fs::read(bios_dir.join("bios7.bin")).ok()?;
    let b9 = std::fs::read(bios_dir.join("bios9.bin")).ok()?;
    let fw = std::fs::read(bios_dir.join("firmware.bin")).ok()?;
    build_in_memory_zip(&[("bios7.bin", &b7), ("bios9.bin", &b9), ("firmware.bin", &fw)]).ok()
}

async fn download_ps1_openbios(client: &Client, dest: &Path) -> Result<()> {
    let html = client
        .get(PS1_DEBIAN_POOL_URL)
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let re = Regex::new(r#"href="(pcsx-redux-openbios_[^"]+_all\.deb)""#)?;
    let mut debs: Vec<String> = re
        .captures_iter(&html)
        .map(|c| c[1].to_string())
        .collect();
    debs.sort();
    let deb_name = debs
        .pop()
        .ok_or_else(|| anyhow!("No se encontró paquete pcsx-redux-openbios en Debian"))?;

    let deb_url = format!("{PS1_DEBIAN_POOL_URL}{deb_name}");
    let deb_bytes = client
        .get(&deb_url)
        .timeout(Duration::from_secs(60))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let dest_buf = dest.to_path_buf();
    let bytes_vec = deb_bytes.to_vec();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let tmp_dir = std::env::temp_dir().join(format!("romvault_openbios_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).context("No se pudo crear directorio temporal")?;
        let res = (|| -> Result<()> {
            let deb_path = tmp_dir.join("openbios.deb");
            std::fs::write(&deb_path, &bytes_vec)?;

            let ar_status = std::process::Command::new("ar")
                .arg("x")
                .arg(&deb_path)
                .current_dir(&tmp_dir)
                .status()
                .context("Herramienta `ar` no disponible para extraer paquete Debian")?;
            if !ar_status.success() {
                return Err(anyhow!("`ar x` falló al extraer {deb_name}"));
            }

            let data_tar = std::fs::read_dir(&tmp_dir)?
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|s| s.starts_with("data.tar."))
                })
                .ok_or_else(|| anyhow!("No se encontró data.tar.* dentro del .deb"))?;

            let tar_status = std::process::Command::new("tar")
                .arg("-xf")
                .arg(&data_tar)
                .current_dir(&tmp_dir)
                .status()
                .context("Herramienta `tar` no disponible para extraer openbios.bin")?;
            if !tar_status.success() {
                return Err(anyhow!("`tar -xf` falló al extraer openbios.bin"));
            }

            let extracted = tmp_dir.join("usr/share/games/pcsx-redux/openbios.bin");
            let bin = std::fs::read(&extracted)
                .with_context(|| format!("No se encontró openbios.bin en {}", extracted.display()))?;
            if bin.len() != PS1_OPENBIOS_SIZE {
                return Err(anyhow!(
                    "Tamaño inválido de openbios.bin: {} bytes (esperados {PS1_OPENBIOS_SIZE})",
                    bin.len()
                ));
            }
            std::fs::write(&dest_buf, &bin)?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        res
    })
    .await
    .map_err(|e| anyhow!("Error interno extrayendo openbios.bin: {e}"))??;

    Ok(())
}

/// Descarga y verifica todas las BIOS open-source legales en `bios_dir` sin sobrescribir dumps retail existentes.
pub async fn install_open_source_bios(client: &Client, bios_dir: &Path) -> Result<BiosInstallResult> {
    std::fs::create_dir_all(bios_dir)?;
    let mut installed = Vec::new();
    let mut already_present = Vec::new();
    let mut failed = Vec::new();

    // 1. PS1 — OpenBIOS (MIT, Debian pcsx-redux-openbios)
    let openbios_path = bios_dir.join("openbios.bin");
    if openbios_path.exists()
        && std::fs::metadata(&openbios_path)
            .map(|m| m.len() as usize == PS1_OPENBIOS_SIZE)
            .unwrap_or(false)
    {
        already_present.push("openbios.bin (PS1)".to_string());
    } else {
        match download_ps1_openbios(client, &openbios_path).await {
            Ok(()) => installed.push("openbios.bin (PS1)".to_string()),
            Err(e) => failed.push(format!("PS1 OpenBIOS: {e}")),
        }
    }

    // 2. GBA — emibios v0.2.2
    let gba_path = bios_dir.join("gba_bios.bin");
    if gba_path.exists()
        && std::fs::metadata(&gba_path)
            .map(|m| m.len() as usize == GBA_BIOS_SIZE)
            .unwrap_or(false)
    {
        already_present.push("gba_bios.bin (GBA)".to_string());
    } else {
        match client
            .get(GBA_EMIBIOS_URL)
            .timeout(Duration::from_secs(30))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) if b.len() == GBA_BIOS_SIZE => {
                    if let Err(e) = std::fs::write(&gba_path, &b) {
                        failed.push(format!("GBA emibios: {e}"));
                    } else {
                        installed.push("gba_bios.bin (GBA)".to_string());
                    }
                }
                Ok(b) => failed.push(format!("GBA emibios: tamaño inesperado {} bytes", b.len())),
                Err(e) => failed.push(format!("GBA emibios: {e}")),
            },
            Ok(resp) => failed.push(format!("GBA emibios: HTTP {}", resp.status())),
            Err(e) => failed.push(format!("GBA emibios: {e}")),
        }
    }

    // 3. GB y GBC — SameBoy v1.0.5 Boot ROMs (MIT)
    let gb_path = bios_dir.join("gb_bios.bin");
    let gbc_path = bios_dir.join("gbc_bios.bin");
    let need_gb = !(gb_path.exists()
        && std::fs::metadata(&gb_path)
            .map(|m| m.len() as usize == GB_BOOT_SIZE)
            .unwrap_or(false));
    let need_gbc = !(gbc_path.exists()
        && std::fs::metadata(&gbc_path)
            .map(|m| m.len() as usize == GBC_BOOT_SIZE)
            .unwrap_or(false));
    if !need_gb {
        already_present.push("gb_bios.bin (GB)".to_string());
    }
    if !need_gbc {
        already_present.push("gbc_bios.bin (GBC)".to_string());
    }
    if need_gb || need_gbc {
        match client
            .get(SAMEBOY_ZIP_URL)
            .timeout(Duration::from_secs(60))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(zb) => match ZipArchive::new(Cursor::new(zb)) {
                    Ok(mut archive) => {
                        for i in 0..archive.len() {
                            if let Ok(mut entry) = archive.by_index(i) {
                                let name = entry.name().to_lowercase();
                                if need_gb && name.ends_with("dmg_boot.bin") {
                                    let mut data = Vec::new();
                                    if entry.read_to_end(&mut data).is_ok() && data.len() == GB_BOOT_SIZE {
                                        if std::fs::write(&gb_path, &data).is_ok() {
                                            installed.push("gb_bios.bin (GB)".to_string());
                                        }
                                    }
                                } else if need_gbc && name.ends_with("cgb_boot.bin") {
                                    let mut data = Vec::new();
                                    if entry.read_to_end(&mut data).is_ok() && data.len() == GBC_BOOT_SIZE {
                                        if std::fs::write(&gbc_path, &data).is_ok() {
                                            installed.push("gbc_bios.bin (GBC)".to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => failed.push(format!("SameBoy zip inválido: {e}")),
                },
                Err(e) => failed.push(format!("SameBoy Boot ROMs: {e}")),
            },
            Ok(resp) => failed.push(format!("SameBoy Boot ROMs: HTTP {}", resp.status())),
            Err(e) => failed.push(format!("SameBoy Boot ROMs: {e}")),
        }
    }

    // 4. NDS — melonDS FreeBIOS (BSD-2-Clause)
    let b7_path = bios_dir.join("bios7.bin");
    let b9_path = bios_dir.join("bios9.bin");
    let need_b7 = !(b7_path.exists()
        && std::fs::metadata(&b7_path)
            .map(|m| m.len() as usize == NDS_BIOS7_SIZE)
            .unwrap_or(false));
    let need_b9 = !(b9_path.exists()
        && std::fs::metadata(&b9_path)
            .map(|m| m.len() as usize == NDS_BIOS9_SIZE)
            .unwrap_or(false));
    if !need_b7 {
        already_present.push("bios7.bin (NDS)".to_string());
    }
    if !need_b9 {
        already_present.push("bios9.bin (NDS)".to_string());
    }
    if need_b7 || need_b9 {
        match client
            .get(MELONDS_FREEBIOS_DATA_URL)
            .timeout(Duration::from_secs(30))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(src) => {
                    if need_b7 {
                        match parse_c_byte_array(&src, "bios_ntr_arm7") {
                            Some(mut raw) if !raw.is_empty() && raw.len() <= NDS_BIOS7_SIZE => {
                                raw.resize(NDS_BIOS7_SIZE, 0);
                                if std::fs::write(&b7_path, &raw).is_ok() {
                                    installed.push("bios7.bin (NDS)".to_string());
                                }
                            }
                            _ => failed.push("NDS FreeBIOS: no se pudo parsear bios_ntr_arm7".to_string()),
                        }
                    }
                    if need_b9 {
                        match parse_c_byte_array(&src, "bios_ntr_arm9") {
                            Some(mut raw) if !raw.is_empty() && raw.len() <= NDS_BIOS9_SIZE => {
                                raw.resize(NDS_BIOS9_SIZE, 0);
                                if std::fs::write(&b9_path, &raw).is_ok() {
                                    installed.push("bios9.bin (NDS)".to_string());
                                }
                            }
                            _ => failed.push("NDS FreeBIOS: no se pudo parsear bios_ntr_arm9".to_string()),
                        }
                    }
                }
                Err(e) => failed.push(format!("NDS FreeBIOS: {e}")),
            },
            Ok(resp) => failed.push(format!("NDS FreeBIOS: HTTP {}", resp.status())),
            Err(e) => failed.push(format!("NDS FreeBIOS: {e}")),
        }
    }

    let message = format!(
        "BIOS open-source listas: {} instaladas, {} ya presentes{}",
        installed.len(),
        already_present.len(),
        if failed.is_empty() {
            String::new()
        } else {
            format!(", {} errores", failed.len())
        }
    );

    Ok(BiosInstallResult {
        installed,
        already_present,
        failed,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_array_c_de_freebios() {
        let sample = r#"
            static constexpr u8 bios_ntr_arm9[4] = {
                0x00, 0x1A, 255, 0x0f,
            };
        "#;
        let bytes = parse_c_byte_array(sample, "bios_ntr_arm9").unwrap();
        assert_eq!(bytes, vec![0x00, 0x1A, 255, 0x0F]);
    }

    #[test]
    fn genera_pack_zip_ps1_desde_openbios() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("openbios.bin"), vec![0xAB; 64]).unwrap();
        let zip_bytes = build_ps1_bios_zip(dir.path()).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut names = Vec::new();
        for i in 0..archive.len() {
            names.push(archive.by_index(i).unwrap().name().to_string());
        }
        assert!(names.contains(&"scph5501.bin".to_string()));
        assert!(names.contains(&"scph5500.bin".to_string()));
        assert!(names.contains(&"scph5502.bin".to_string()));
        assert!(names.contains(&"openbios.bin".to_string()));
    }

    #[test]
    fn lista_estado_bios_para_las_10_consolas() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("openbios.bin"), vec![1u8; 512]).unwrap();
        std::fs::write(dir.path().join("gba_bios.bin"), vec![1u8; 64]).unwrap();
        let list = list_bios_status(dir.path());
        assert_eq!(list.len(), 10);
        let ps1 = list.iter().find(|e| e.console == "ps1").unwrap();
        assert_eq!(ps1.status, "ready_bios");
        let gba = list.iter().find(|e| e.console == "gba").unwrap();
        assert_eq!(gba.status, "ready_bios");
        let ps2 = list.iter().find(|e| e.console == "ps2").unwrap();
        assert_eq!(ps2.status, "ready_hle");
    }
}
