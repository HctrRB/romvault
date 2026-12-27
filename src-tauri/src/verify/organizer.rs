use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use chrono::Utc;

use crate::config::AppConfig;
use crate::consoles::{detect_console_from_extension, parse_rom_filename};
use crate::db::queries::{
    find_dat_match, find_duplicate_by_hash, get_rom_by_id, get_rom_by_local_path,
    prune_missing_local_files, update_rom_hashes_and_verification, upsert_local_rom,
};
use crate::db::Database;
use crate::models::{RomEntry, ScanResult, VerificationResult};
use crate::verify::hasher::{compute_hashes, is_archive_junk};

fn is_cartridge_console(console: &str) -> bool {
    matches!(console, "snes" | "n64" | "gba" | "gb" | "gbc" | "ds")
}

fn is_cartridge_rom_ext(name: &str) -> bool {
    let low = name.to_lowercase();
    [".sfc", ".smc", ".z64", ".n64", ".v64", ".gba", ".gb", ".gbc", ".nds"]
        .iter()
        .any(|ext| low.ends_with(ext))
}

/// Inspecciona los bytes mágicos reales del archivo descargado:
/// - Si es ZIP (`PK\x03\x04`) de consola de cartucho con exactamente 1 ROM jugable (ignorando `.txt`/`.nfo`/etc.),
///   la extrae atómicamente con su nombre/extensión real y elimina el ZIP envoltorio.
/// - Si es ZIP multi-archivo, 7z (`7z\xbc\xaf\x27\x1c`) o CHD (`MComprHD`) con extensión errónea, corrige la extensión.
pub fn normalize_rom_archive_on_disk(console: &str, file_path: &Path) -> Result<PathBuf> {
    if !file_path.exists() {
        return Ok(file_path.to_path_buf());
    }
    let mut magic = [0u8; 8];
    let n = {
        let mut f = std::fs::File::open(file_path)?;
        f.read(&mut magic)?
    };
    let head = &magic[..n];
    let ext_low = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Caso 1: ZIP real (PK\x03\x04)
    if head.len() >= 4 && head[0] == b'P' && head[1] == b'K' && head[2] == 0x03 && head[3] == 0x04 {
        let parent = file_path.parent().unwrap_or_else(|| Path::new("."));
        let zip_file = std::fs::File::open(file_path)?;
        if let Ok(mut archive) = zip::ZipArchive::new(zip_file) {
            let mut candidates: Vec<(usize, String)> = Vec::new();
            for i in 0..archive.len() {
                if let Ok(entry) = archive.by_index(i) {
                    if entry.is_file() && !is_archive_junk(entry.name()) {
                        candidates.push((i, entry.name().to_string()));
                    }
                }
            }
            if is_cartridge_console(console)
                && candidates.len() == 1
                && is_cartridge_rom_ext(&candidates[0].1)
            {
                let (idx, inner_full) = candidates.remove(0);
                let inner_base = inner_full.rsplit('/').next().unwrap_or(&inner_full);
                let safe_inner = sanitize_filename(inner_base);
                let target_path = parent.join(&safe_inner);
                let tmp_path = parent.join(format!(".{safe_inner}.tmp_rv"));
                {
                    let mut entry = archive.by_index(idx)?;
                    let mut out = std::fs::File::create(&tmp_path)?;
                    if let Err(e) = std::io::copy(&mut entry, &mut out) {
                        drop(out);
                        let _ = std::fs::remove_file(&tmp_path);
                        return Err(e.into());
                    }
                }
                if let Err(e) = std::fs::rename(&tmp_path, &target_path) {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(e.into());
                }
                if target_path != file_path {
                    let _ = std::fs::remove_file(file_path);
                }
                return Ok(target_path);
            }
        }
        // ZIP multi-archivo o consola de disco: asegurar extensión .zip
        if ext_low != "zip" {
            let renamed = file_path.with_extension(format!(
                "{}.zip",
                if ext_low.is_empty() { "rom" } else { &ext_low }
            ));
            move_file_cross_fs(file_path, &renamed)?;
            return Ok(renamed);
        }
        return Ok(file_path.to_path_buf());
    }

    // Caso 2: 7z real
    if head.len() >= 6 && head[..6] == [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] && ext_low != "7z" {
        let renamed = file_path.with_extension("7z");
        move_file_cross_fs(file_path, &renamed)?;
        return Ok(renamed);
    }

    // Caso 3: CHD real
    if head.len() >= 8 && &head[..8] == b"MComprHD" && ext_low != "chd" {
        let renamed = file_path.with_extension("chd");
        move_file_cross_fs(file_path, &renamed)?;
        return Ok(renamed);
    }

    Ok(file_path.to_path_buf())
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn move_file_cross_fs(src: &Path, dst: &Path) -> Result<()> {
    if src == dst {
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(src, dst).is_err() {
        // Copia atómica vía archivo temporal en el mismo destino para evitar archivos truncados
        let tmp_dst = dst.with_file_name(format!(
            ".{}.tmp_rv",
            dst.file_name().and_then(|n| n.to_str()).unwrap_or("rom")
        ));
        if let Err(e) = std::fs::copy(src, &tmp_dst) {
            let _ = std::fs::remove_file(&tmp_dst);
            return Err(e.into());
        }
        if let Err(e) = std::fs::rename(&tmp_dst, dst) {
            let _ = std::fs::remove_file(&tmp_dst);
            return Err(e.into());
        }
        let _ = std::fs::remove_file(src);
    }
    Ok(())
}

/// Verifica una ROM descargada/local contra los DATs No-Intro/Redump, detecta duplicados,
/// renombra al formato oficial y organiza en `~/Games/ROMs/{console}/{region}/`.
pub async fn verify_and_organize_rom(
    db: &Database,
    config: &AppConfig,
    rom_id: &str,
    file_path: &Path,
) -> Result<VerificationResult> {
    if !file_path.exists() {
        return Err(anyhow!("El archivo no existe: {}", file_path.display()));
    }

    let rom = db
        .with_conn(|conn| get_rom_by_id(conn, rom_id))?
        .ok_or_else(|| anyhow!("ROM no encontrada en la base de datos: {rom_id}"))?;

    // Normalizar primero por magic bytes (auto-extrae ZIPs disfrazados de .z64/.sfc/.gba/etc.)
    let src_owned = file_path.to_path_buf();
    let console_owned = rom.console.clone();
    let normalized_path = tokio::task::spawn_blocking(move || {
        normalize_rom_archive_on_disk(&console_owned, &src_owned)
    })
    .await??;
    let file_path = normalized_path.as_path();

    let path_owned = file_path.to_path_buf();
    let hashes = tokio::task::spawn_blocking(move || compute_hashes(&path_owned)).await??;

    // Buscar coincidencia DAT primero con el hash interno (para .zip No-Intro) y luego con el archivo exterior.
    let dat_match = db.with_conn(|conn| {
        if let (Some(is1), Some(im5), Some(icrc)) = (
            hashes.inner_sha1.as_deref(),
            hashes.inner_md5.as_deref(),
            hashes.inner_crc32.as_deref(),
        ) {
            if let Some(found) = find_dat_match(conn, &rom.console, Some(is1), Some(im5), Some(icrc))? {
                return Ok(Some(found));
            }
        }
        find_dat_match(
            conn,
            &rom.console,
            Some(&hashes.sha1),
            Some(&hashes.md5),
            Some(&hashes.crc32),
        )
    })?;

    let (verified, dat_name, official_name) = match dat_match {
        Some((src, gname)) => (true, Some(src), Some(gname)),
        None => (false, None, None),
    };

    // Detectar duplicados por hash en biblioteca local
    let dup = db.with_conn(|conn| {
        let check_sha1 = hashes.inner_sha1.as_deref().unwrap_or(&hashes.sha1);
        let check_md5 = hashes.inner_md5.as_deref().unwrap_or(&hashes.md5);
        let check_crc = hashes.inner_crc32.as_deref().unwrap_or(&hashes.crc32);
        find_duplicate_by_hash(conn, rom_id, Some(check_sha1), Some(check_md5), Some(check_crc))
    })?;
    let duplicate_of = dup.map(|d| format!("{} ({})", d.title, d.console.to_uppercase()));

    // Renombrar y organizar en ~/Games/ROMs/{console}/{region}/
    let mut final_path = file_path.to_path_buf();
    let current_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&rom.file_name)
        .to_string();
    let mut final_file_name = current_name.clone();

    if config.downloads.auto_rename {
        if let Some(ref off) = official_name {
            let ext = file_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            final_file_name = format!("{}{}", sanitize_filename(off), ext);
        }
    }

    if config.downloads.auto_organize {
        let region_src = official_name.as_deref().unwrap_or(&final_file_name);
        let parsed = parse_rom_filename(region_src);
        let region_folder = parsed
            .region
            .or_else(|| rom.region.clone())
            .map(|r| sanitize_filename(&r.split(',').next().unwrap_or("World").trim()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "World".to_string());

        let roms_root = AppConfig::expand_path(&config.paths.roms_dir);
        let target_dir = roms_root.join(&rom.console).join(region_folder);
        let target_path = target_dir.join(&final_file_name);

        if target_path != *file_path {
            move_file_cross_fs(file_path, &target_path)?;
            final_path = target_path;
        }
    } else if final_file_name != current_name {
        if let Some(parent) = file_path.parent() {
            let target_path = parent.join(&final_file_name);
            move_file_cross_fs(file_path, &target_path)?;
            final_path = target_path;
        }
    }

    let final_path_str = final_path.to_string_lossy().to_string();
    let real_size = std::fs::metadata(&final_path).map(|m| m.len() as i64).ok();
    db.with_conn(|conn| {
        update_rom_hashes_and_verification(
            conn,
            rom_id,
            &hashes.crc32,
            &hashes.md5,
            &hashes.sha1,
            verified,
            dat_name.as_deref(),
            official_name.as_deref(),
            Some(&final_path_str),
            Some(&final_file_name),
            real_size,
        )
    })?;

    let message = if verified {
        let dn = dat_name.clone().unwrap_or_else(|| "DAT".to_string());
        let mut msg = format!("Verificada con {dn}: {}", official_name.clone().unwrap_or_default());
        if let Some(ref d) = duplicate_of {
            msg.push_str(&format!(" · Duplicado detectado de: {d}"));
        }
        msg
    } else if let Some(ref d) = duplicate_of {
        format!("Hashes calculados · Posible duplicado de: {d}")
    } else {
        "Hashes calculados y archivo organizado (sin coincidencia en DAT local)".to_string()
    };

    Ok(VerificationResult {
        rom_id: rom_id.to_string(),
        crc32: hashes.crc32,
        md5: hashes.md5,
        sha1: hashes.sha1,
        inner_crc32: hashes.inner_crc32,
        inner_md5: hashes.inner_md5,
        inner_sha1: hashes.inner_sha1,
        verified,
        dat_name,
        official_name,
        duplicate_of,
        final_path: Some(final_path_str),
        message,
    })
}

/// Escanea `~/Games/ROMs/` recursivamente para importar ROMs existentes, hashearlas y verificarlas.
pub async fn scan_local_library(db: &Database, config: &AppConfig) -> Result<ScanResult> {
    let roms_root = AppConfig::expand_path(&config.paths.roms_dir);
    let _ = std::fs::create_dir_all(&roms_root);
    let _ = db.with_conn(prune_missing_local_files);

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    collect_rom_files(&roms_root, &roms_root, 0, &mut files);

    let mut result = ScanResult {
        files_found: files.len(),
        imported: 0,
        verified: 0,
        duplicates: 0,
        errors: Vec::new(),
    };

    for (console, path) in files {
        let path_str = path.to_string_lossy().to_string();
        let existing = db.with_conn(|conn| get_rom_by_local_path(conn, &path_str)).ok().flatten();
        if existing.is_some() {
            continue;
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        let file_size = std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0);
        let parsed = parse_rom_filename(&file_name);
        let now = Utc::now().to_rfc3339();
        let id = crate::db::queries::stable_remote_id("local", &console, "disk", &path_str);

        let entry = RomEntry {
            id: id.clone(),
            title: file_name.clone(),
            clean_title: parsed.clean_title,
            console: console.clone(),
            region: parsed.region,
            language: parsed.language,
            year: parsed.year,
            genre: None,
            developer: None,
            description: None,
            source: "local".to_string(),
            source_id: Some("disk".to_string()),
            file_name,
            file_size,
            download_url: None,
            torrent_path: None,
            torrent_file_index: None,
            local_path: Some(path_str),
            crc32: None,
            md5: None,
            sha1: None,
            dat_verified: false,
            dat_name: None,
            dat_official_name: None,
            boxart_url: None,
            boxart_local: None,
            screenshot_url: None,
            screenshot_local: None,
            is_favorite: false,
            play_count: 0,
            last_played_at: None,
            status: "downloaded".to_string(),
            created_at: now.clone(),
            updated_at: now,
            game_key: String::new(),
            available_regions: vec![],
            sources_count: 1,
        };

        if let Err(e) = db.with_conn(|conn| {
            upsert_local_rom(conn, &entry)?;
            Ok(())
        }) {
            result.errors.push(format!("{}: {e}", path.display()));
            continue;
        }
        result.imported += 1;

        let mut scan_cfg = config.clone();
        // No mover archivos durante un escaneo inicial para respetar la organización del usuario
        scan_cfg.downloads.auto_rename = false;
        scan_cfg.downloads.auto_organize = false;
        match verify_and_organize_rom(db, &scan_cfg, &id, &path).await {
            Ok(vr) => {
                if vr.verified {
                    result.verified += 1;
                }
                if vr.duplicate_of.is_some() {
                    result.duplicates += 1;
                }
            }
            Err(e) => result.errors.push(format!("Verificación {}: {e}", path.display())),
        }
    }

    Ok(result)
}

fn collect_rom_files(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let valid_consoles = ["snes", "n64", "gba", "ps1", "ps2", "dreamcast", "ds", "3ds", "gbc", "gb"];

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            collect_rom_files(root, &path, depth + 1, out);
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let ext_low = ext.to_lowercase();
        if matches!(ext_low.as_str(), "part" | "aria2" | "txt" | "xml" | "json" | "png" | "jpg" | "srm" | "sav" | "state") {
            continue;
        }

        // Intentar deducir la consola desde la primera subcarpeta o extensión
        let rel = path.strip_prefix(root).ok();
        let folder_console = rel
            .and_then(|r| r.components().next())
            .and_then(|c| c.as_os_str().to_str())
            .map(|s| s.to_lowercase())
            .filter(|s| valid_consoles.contains(&s.as_str()));

        let console = folder_console.or_else(|| detect_console_from_extension(&ext_low).map(|s| s.to_string()));
        if let Some(c) = console {
            out.push((c, path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mueve_archivo_y_crea_directorios_destino() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("game.zip");
        let dst = dir.path().join("snes/USA/game.zip");
        std::fs::write(&src, b"rom-bytes").unwrap();
        move_file_cross_fs(&src, &dst).unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), b"rom-bytes");
    }

    #[test]
    fn extrae_zip_disfrazado_de_z64_ignorando_txt() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let fake_z64 = dir.path().join("mk64.z64");
        {
            let f = std::fs::File::create(&fake_z64).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Mario Kart 64 (Europe).z64", opts).unwrap();
            zw.write_all(b"\x80\x37\x12\x40real-n64").unwrap();
            zw.start_file("Vimm's Lair.txt", opts).unwrap();
            zw.write_all(b"readme").unwrap();
            zw.finish().unwrap();
        }
        let out = normalize_rom_archive_on_disk("n64", &fake_z64).unwrap();
        assert_eq!(out.file_name().and_then(|n| n.to_str()), Some("Mario Kart 64 (Europe).z64"));
        assert!(!fake_z64.exists());
        assert_eq!(std::fs::read(&out).unwrap(), b"\x80\x37\x12\x40real-n64");
    }
}
