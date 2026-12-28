use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use chrono::Utc;
use reqwest::Client;

use crate::config::AppConfig;
use crate::consoles::{detect_console_from_extension, parse_rom_filename};
use crate::db::queries::{
    find_dat_match, find_duplicate_by_hash, get_rom_by_id, get_rom_by_local_path,
    prune_missing_local_files, update_rom_hashes_and_verification, upsert_local_rom,
};
use crate::db::Database;
use crate::models::{ImportLocalResult, RomEntry, ScanResult, VerificationResult};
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
                    use std::io::Write;
                    let mut entry = archive.by_index(idx)?;
                    let mut out = std::io::BufWriter::with_capacity(
                        512 * 1024,
                        std::fs::File::create(&tmp_path)?,
                    );
                    if let Err(e) = std::io::copy(&mut entry, &mut out).and_then(|_| out.flush()) {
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

    // Caso 2: 7z real -> si es consola de cartucho con 1 ROM jugable, extraer nativamente en Rust (sevenz-rust2)
    if head.len() >= 6 && head[..6] == [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] {
        if is_cartridge_console(console) {
            let parent = file_path.parent().unwrap_or_else(|| Path::new("."));
            let tmp_dir = parent.join(format!(".rv_7z_{}", uuid::Uuid::new_v4().simple()));
            if crate::player::cores::extract_7z_native_with_fallback(file_path, &tmp_dir).is_ok() {
                let mut found_roms = Vec::new();
                let mut stack = vec![tmp_dir.clone()];
                while let Some(d) = stack.pop() {
                    if let Ok(rd) = std::fs::read_dir(&d) {
                        for e in rd.flatten() {
                            let p = e.path();
                            if p.is_dir() {
                                stack.push(p);
                            } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                                if !is_archive_junk(name) && is_cartridge_rom_ext(name) {
                                    found_roms.push(p);
                                }
                            }
                        }
                    }
                }
                if found_roms.len() == 1 {
                    let extracted = found_roms.remove(0);
                    let fname = extracted
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("rom.bin");
                    let target_path = parent.join(sanitize_filename(fname));
                    if move_file_cross_fs(&extracted, &target_path).is_ok() {
                        let _ = std::fs::remove_dir_all(&tmp_dir);
                        if target_path != file_path {
                            let _ = std::fs::remove_file(file_path);
                        }
                        return Ok(target_path);
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
        }
        if ext_low != "7z" {
            let renamed = file_path.with_extension("7z");
            move_file_cross_fs(file_path, &renamed)?;
            return Ok(renamed);
        }
        return Ok(file_path.to_path_buf());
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

    // Generar/actualizar playlist .m3u automáticamente para juegos multidisco (PS1, Dreamcast, PS2)
    if matches!(rom.console.as_str(), "ps1" | "dreamcast" | "ps2") {
        let _ = generate_multidisc_m3u(db, rom_id);
    }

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
            disc_number: parsed.disc_number,
            disc_total: parsed.disc_total,
            disc_count: parsed.disc_total.map(|n| n as usize).unwrap_or(1),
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

/// Genera o actualiza automáticamente `<Juego>.m3u` en el directorio del juego multidisco
/// con las rutas relativas ordenadas de todos los discos jugables descargados (Disco 1 → Disco N).
pub fn generate_multidisc_m3u(db: &Database, rom_id: &str) -> Result<Option<PathBuf>> {
    let Some(target) = db.with_conn(|conn| get_rom_by_id(conn, rom_id))? else {
        return Ok(None);
    };
    if !matches!(target.console.as_str(), "ps1" | "dreamcast" | "ps2") {
        return Ok(None);
    }
    let Some(ref target_lp) = target.local_path else {
        return Ok(None);
    };
    let target_dir = match Path::new(target_lp).parent() {
        Some(p) if p.is_dir() => p.to_path_buf(),
        _ => return Ok(None),
    };

    let siblings = db.with_conn(|conn| crate::db::queries::get_group_siblings(conn, &target))?;
    let mut discs: Vec<(u8, String)> = Vec::new();
    let mut seen_disc_nums = std::collections::HashSet::new();

    for sib in siblings {
        let Some(ref lp) = sib.local_path else {
            continue;
        };
        let p = Path::new(lp);
        if !p.exists() || p.parent() != Some(target_dir.as_path()) {
            continue;
        }
        let di = crate::consoles::parse_disc_info(&format!("{} {}", sib.title, sib.file_name));
        if di.is_non_playable {
            continue;
        }
        let Some(dnum) = di.disc_number else {
            continue;
        };
        if seen_disc_nums.insert(dnum) {
            if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                discs.push((dnum, fname.to_string()));
            }
        }
    }

    if discs.len() < 2 {
        return Ok(None);
    }

    discs.sort_by_key(|(n, _)| *n);
    let m3u_name = format!("{}.m3u", sanitize_filename(&target.clean_title));
    let m3u_path = target_dir.join(&m3u_name);
    let content = discs
        .into_iter()
        .map(|(_, fname)| fname)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(&m3u_path, content)?;
    Ok(Some(m3u_path))
}

/// Extensiones aceptadas por el importador local de ROMs.
const IMPORTABLE_ROM_EXTS: &[&str] = &[
    "sfc", "smc", "z64", "n64", "v64", "gba", "gb", "gbc", "nds", "3ds", "cci", "cia", "chd",
    "cue", "bin", "gdi", "cdi", "iso", "pbp", "m3u", "zip", "7z",
];

fn console_from_folder_hint(name: &str) -> Option<&'static str> {
    let low = name.trim().to_lowercase();
    match low.as_str() {
        "snes" | "super nintendo" | "super_nintendo" | "sfc" | "super famicom" => Some("snes"),
        "n64" | "nintendo 64" | "nintendo_64" | "nintendo64" => Some("n64"),
        "gba" | "game boy advance" | "gameboy advance" | "game_boy_advance" => Some("gba"),
        "gbc" | "game boy color" | "gameboy color" | "game_boy_color" => Some("gbc"),
        "gb" | "game boy" | "gameboy" | "game_boy" => Some("gb"),
        "ds" | "nds" | "nintendo ds" | "nintendo_ds" => Some("ds"),
        "3ds" | "n3ds" | "nintendo 3ds" | "nintendo_3ds" => Some("3ds"),
        "ps1" | "psx" | "playstation" | "sony playstation" | "psone" => Some("ps1"),
        "ps2" | "playstation 2" | "playstation2" | "sony playstation 2" => Some("ps2"),
        "dreamcast" | "dc" | "sega dreamcast" | "sega_dreamcast" => Some("dreamcast"),
        _ => None,
    }
}

/// Detecta la consola de un archivo ROM por extensión, cabecera/magic bytes,
/// contenido interno de `.zip`/`.cue`/`.gdi`/`.m3u` y nombre de carpetas padre.
pub fn detect_console_smart(path: &Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // 1. Extensión inequívoca
    if let Some(c) = detect_console_from_extension(&ext) {
        return Some(c.to_string());
    }

    // 2. Si es .m3u, inspeccionar la primera línea válida
    if ext == "m3u" {
        if let Ok(content) = std::fs::read_to_string(path) {
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            for line in content.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                let p = if Path::new(line).is_absolute() {
                    PathBuf::from(line)
                } else {
                    parent.join(line)
                };
                if let Some(c) = detect_console_smart(&p) {
                    return Some(c);
                }
            }
        }
    }

    // 3. Si es .zip, inspeccionar las entradas internas
    if ext == "zip" {
        if let Ok(f) = std::fs::File::open(path) {
            if let Ok(mut archive) = zip::ZipArchive::new(f) {
                for i in 0..archive.len().min(16) {
                    if let Ok(entry) = archive.by_index(i) {
                        let ename = entry.name();
                        if is_archive_junk(ename) {
                            continue;
                        }
                        if let Some(inner_ext) = Path::new(ename).extension().and_then(|e| e.to_str()) {
                            if let Some(c) = detect_console_from_extension(inner_ext) {
                                return Some(c.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Inspeccionar magic bytes y cabeceras internas (hasta 64 KB)
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut buf = vec![0u8; 64 * 1024];
        if let Ok(n) = f.read(&mut buf) {
            let head = &buf[..n];
            // N64 (z64 / v64 / n64)
            if head.len() >= 4
                && matches!(
                    &head[..4],
                    [0x80, 0x37, 0x12, 0x40] | [0x37, 0x80, 0x40, 0x12] | [0x40, 0x12, 0x37, 0x80]
                )
            {
                return Some("n64".to_string());
            }
            // 3DS NCSD / NCCH en offset 0x100
            if head.len() >= 0x104 && (&head[0x100..0x104] == b"NCSD" || &head[0x100..0x104] == b"NCCH") {
                return Some("3ds".to_string());
            }
            // GBA Nintendo logo bytes en 0x04..0x0C
            if head.len() >= 0x0C && head[0x04..0x0C] == [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21] {
                return Some("gba".to_string());
            }
            // GB / GBC Nintendo logo en 0x104..0x10C
            if head.len() >= 0x144 && head[0x104..0x10C] == [0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B] {
                let cgb_flag = head[0x143];
                return Some(if cgb_flag == 0x80 || cgb_flag == 0xC0 {
                    "gbc".to_string()
                } else {
                    "gb".to_string()
                });
            }
            // Dreamcast / PS2 / PS1 firmas ASCII en cabecera de disco
            let hay = String::from_utf8_lossy(head);
            if hay.contains("SEGA SEGAKATANA") || hay.contains("SEGA DREAMCAST") {
                return Some("dreamcast".to_string());
            }
            if hay.contains("BOOT2 = cdrom0:") || hay.contains("PLAYSTATION2") {
                return Some("ps2".to_string());
            }
            if hay.contains("PLAYSTATION") || hay.contains("Licensed by Sony Computer Entertainment") {
                return Some("ps1".to_string());
            }
        }
    }

    // 5. Nombre de carpetas padre (hasta 3 niveles)
    let mut cur = path.parent();
    for _ in 0..3 {
        let Some(dir) = cur else { break };
        if let Some(fname) = dir.file_name().and_then(|n| n.to_str()) {
            if let Some(c) = console_from_folder_hint(fname) {
                return Some(c.to_string());
            }
        }
        cur = dir.parent();
    }

    // 6. Respaldo heurístico para .cue sin carpeta (suele ser PS1)
    if ext == "cue" {
        return Some("ps1".to_string());
    }

    None
}

/// Extrae las rutas de pistas referenciadas por un archivo `.cue`.
pub fn parse_cue_referenced_files(cue_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = std::fs::read_to_string(cue_path) else {
        return Vec::new();
    };
    let parent = cue_path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in content.lines() {
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();
        if !upper.starts_with("FILE ") {
            continue;
        }
        let rest = trimmed[5..].trim();
        let fname = if let Some(after_q) = rest.strip_prefix('"') {
            after_q.split('"').next().unwrap_or("")
        } else {
            rest.split_whitespace().next().unwrap_or("")
        };
        if fname.is_empty() {
            continue;
        }
        let p = parent.join(fname);
        if p.exists() && seen.insert(p.clone()) {
            out.push(p);
        }
    }
    out
}

/// Extrae las rutas de pistas referenciadas por un archivo `.gdi` de Dreamcast.
pub fn parse_gdi_referenced_files(gdi_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = std::fs::read_to_string(gdi_path) else {
        return Vec::new();
    };
    let parent = gdi_path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in content.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Formato GDI: `<track> <lba> <type> <sector_size> <filename or "filename"> <offset>`
        let fname = if let Some(q1) = trimmed.find('"') {
            trimmed[q1 + 1..].split('"').next().unwrap_or("")
        } else {
            trimmed.split_whitespace().nth(4).unwrap_or("")
        };
        if fname.is_empty() {
            continue;
        }
        let p = parent.join(fname);
        if p.exists() && seen.insert(p.clone()) {
            out.push(p);
        }
    }
    out
}

/// Extrae los discos (y recursivamente sus pistas `.cue`/`.gdi`) referenciados por un `.m3u`.
pub fn parse_m3u_referenced_files(m3u_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = std::fs::read_to_string(m3u_path) else {
        return Vec::new();
    };
    let parent = m3u_path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in content.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let p = if Path::new(line).is_absolute() {
            PathBuf::from(line)
        } else {
            parent.join(line)
        };
        if p.exists() && seen.insert(p.clone()) {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if ext == "cue" {
                for track in parse_cue_referenced_files(&p) {
                    if seen.insert(track.clone()) {
                        out.push(track);
                    }
                }
            } else if ext == "gdi" {
                for track in parse_gdi_referenced_files(&p) {
                    if seen.insert(track.clone()) {
                        out.push(track);
                    }
                }
            }
            out.push(p);
        }
    }
    out
}

fn companion_files_for_rom(path: &Path) -> Vec<PathBuf> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "cue" => parse_cue_referenced_files(path),
        "gdi" => parse_gdi_referenced_files(path),
        "m3u" => parse_m3u_referenced_files(path),
        _ => Vec::new(),
    }
}

/// Copia atómicamente `src` -> `dst` sin sobreescribir si `dst` ya existe.
/// Devuelve `Ok(true)` si copió el archivo, `Ok(false)` si ya existía en destino.
fn copy_file_atomic_no_overwrite(src: &Path, dst: &Path) -> Result<bool> {
    if src == dst || dst.exists() {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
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
    Ok(true)
}

fn collect_import_candidates_from_dir(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut local_files = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            collect_import_candidates_from_dir(&p, depth + 1, out);
        } else if p.is_file() {
            local_files.push(p);
        }
    }

    // Marcar pistas referenciadas por .cue / .gdi / .m3u en esta misma carpeta para no importarlas sueltas
    let mut referenced_tracks: HashSet<PathBuf> = HashSet::new();
    for f in &local_files {
        for comp in companion_files_for_rom(f) {
            referenced_tracks.insert(comp);
        }
    }

    for f in local_files {
        if referenced_tracks.contains(&f) {
            continue;
        }
        let ext = f
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if IMPORTABLE_ROM_EXTS.contains(&ext.as_str()) {
            out.push(f);
        }
    }
}

/// Importa archivos individuales y/o carpetas completas de ROMs locales:
/// autodetecta consola, copia atómicamente con pistas acompañantes (`.cue`/`.bin`, `.gdi`/pistas, `.m3u`),
/// calcula hashes (CRC32/MD5/SHA1), verifica contra DATs, detecta duplicados y enriquece portadas/descripciones.
pub async fn import_local_roms_with_client(
    client: &Client,
    db: &Database,
    config: &AppConfig,
    paths: Vec<String>,
    console_override: Option<String>,
    copy_to_library: bool,
) -> Result<ImportLocalResult> {
    let override_console = console_override
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty() && s != "auto" && crate::consoles::get_console(s).is_some());

    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut seen_candidates: HashSet<PathBuf> = HashSet::new();
    let mut result = ImportLocalResult::default();

    for raw in paths {
        let p = PathBuf::from(raw.trim());
        if !p.exists() {
            result.failed += 1;
            result.errors.push(format!("Ruta no encontrada: {}", p.display()));
            continue;
        }
        if p.is_dir() {
            let mut dir_files = Vec::new();
            collect_import_candidates_from_dir(&p, 0, &mut dir_files);
            for f in dir_files {
                if seen_candidates.insert(f.clone()) {
                    candidates.push(f);
                }
            }
        } else if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if IMPORTABLE_ROM_EXTS.contains(&ext.as_str()) {
                if seen_candidates.insert(p.clone()) {
                    candidates.push(p);
                }
            } else {
                result.failed += 1;
                result.errors.push(format!(
                    "Formato no soportado: {}",
                    p.file_name().and_then(|n| n.to_str()).unwrap_or("archivo")
                ));
            }
        }
    }

    // Si el usuario seleccionó un .cue/.gdi junto a sus .bin, filtrar los .bin acompañantes
    let mut companion_set: HashSet<PathBuf> = HashSet::new();
    for c in &candidates {
        for comp in companion_files_for_rom(c) {
            companion_set.insert(comp);
        }
    }
    candidates.retain(|c| !companion_set.contains(c));
    result.total_candidates = candidates.len();

    let roms_root = AppConfig::expand_path(&config.paths.roms_dir);
    let _ = std::fs::create_dir_all(&roms_root);

    for src_path in candidates {
        let Some(console) = override_console
            .clone()
            .or_else(|| detect_console_smart(&src_path))
        else {
            result.failed += 1;
            result.errors.push(format!(
                "No se pudo detectar la consola de {} (elige la consola manualmente)",
                src_path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo")
            ));
            continue;
        };

        let file_name = src_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("rom")
            .to_string();
        let parsed = parse_rom_filename(&file_name);

        let final_path = if copy_to_library {
            let region_folder = parsed
                .region
                .as_deref()
                .map(|r| sanitize_filename(r.split(',').next().unwrap_or("World").trim()))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "World".to_string());
            let target_dir = roms_root.join(&console).join(region_folder);
            let target_path = target_dir.join(sanitize_filename(&file_name));

            // Copiar pistas/discos acompañantes (.cue/.bin, .gdi+tracks, .m3u) atómicamente sin sobreescribir
            let companions = companion_files_for_rom(&src_path);
            let mut comp_err: Option<String> = None;
            for comp in &companions {
                if let Some(cname) = comp.file_name().and_then(|n| n.to_str()) {
                    let comp_dst = target_dir.join(cname);
                    if let Err(e) = copy_file_atomic_no_overwrite(comp, &comp_dst) {
                        comp_err = Some(format!("Error copiando pista {cname}: {e}"));
                        break;
                    }
                }
            }
            if let Some(err) = comp_err {
                result.failed += 1;
                result.errors.push(err);
                continue;
            }

            if target_path.exists() {
                // No sobreescribir archivo existente; comprobar si ya está indexado en BD
                let tp_str = target_path.to_string_lossy().to_string();
                if db
                    .with_conn(|conn| get_rom_by_local_path(conn, &tp_str))
                    .ok()
                    .flatten()
                    .is_some()
                {
                    result.skipped_existing += 1;
                    continue;
                }
                target_path
            } else {
                if let Err(e) = copy_file_atomic_no_overwrite(&src_path, &target_path) {
                    result.failed += 1;
                    result.errors.push(format!("Error copiando {file_name}: {e}"));
                    continue;
                }
                target_path
            }
        } else {
            src_path.clone()
        };

        let path_str = final_path.to_string_lossy().to_string();
        if db
            .with_conn(|conn| get_rom_by_local_path(conn, &path_str))
            .ok()
            .flatten()
            .is_some()
        {
            result.skipped_existing += 1;
            continue;
        }

        let file_size = std::fs::metadata(&final_path).map(|m| m.len() as i64).unwrap_or(0);
        let now = Utc::now().to_rfc3339();
        let id = crate::db::queries::stable_remote_id("local", &console, "import", &path_str);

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
            source_id: Some("import".to_string()),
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
            disc_number: parsed.disc_number,
            disc_total: parsed.disc_total,
            disc_count: parsed.disc_total.map(|n| n as usize).unwrap_or(1),
        };

        if let Err(e) = db.with_conn(|conn| upsert_local_rom(conn, &entry)) {
            result.failed += 1;
            result.errors.push(format!("{}: {e}", final_path.display()));
            continue;
        }

        // Hashear + verificar contra DAT + generar .m3u si es multidisco (sin mover de nuevo el archivo ya ubicado)
        let mut verify_cfg = config.clone();
        verify_cfg.downloads.auto_rename = false;
        verify_cfg.downloads.auto_organize = false;
        match verify_and_organize_rom(db, &verify_cfg, &id, &final_path).await {
            Ok(vr) => {
                if vr.verified {
                    result.verified += 1;
                }
                if vr.duplicate_of.is_some() {
                    result.duplicates += 1;
                }
            }
            Err(e) => {
                tracing::warn!("Error verificando ROM importada {id}: {e}");
            }
        }

        // Enriquecer portada, captura y sinopsis (timeout acotado por ROM)
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            crate::metadata::enrich_rom_metadata_with_client(client, db, config, &id),
        )
        .await;

        result.imported += 1;
        result.imported_rom_ids.push(id);
    }

    result.message = format!(
        "{} importadas · {} ya existían · {} con error",
        result.imported, result.skipped_existing, result.failed
    );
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

    #[test]
    fn genera_playlist_m3u_ordenada_y_excluye_passport() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::in_memory().unwrap();
        let d1 = dir.path().join("Shenmue (USA) (Disc 1 of 4).gdi");
        let d2 = dir.path().join("Shenmue (USA) (Disc 2 of 4).gdi");
        let d3 = dir.path().join("Shenmue (USA) (Disc 3 of 4).gdi");
        let pass = dir.path().join("Shenmue Passport (USA) (Disc 4 of 4).gdi");
        for p in [&d1, &d2, &d3, &pass] {
            std::fs::write(p, b"GDI").unwrap();
        }
        let now = Utc::now().to_rfc3339();
        let make = |id: &str, title: &str, fname: &str, lp: &Path| RomEntry {
            id: id.into(),
            title: title.into(),
            clean_title: "Shenmue".into(),
            console: "dreamcast".into(),
            region: Some("USA".into()),
            language: Some("En".into()),
            year: Some(2000),
            genre: None,
            developer: None,
            description: None,
            source: "archive_org".into(),
            source_id: Some("test".into()),
            file_name: fname.into(),
            file_size: 3,
            download_url: Some(format!("https://example.com/{fname}")),
            torrent_path: None,
            torrent_file_index: None,
            local_path: Some(lp.to_string_lossy().to_string()),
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
            status: "downloaded".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
            game_key: "shenmue".into(),
            available_regions: vec![],
            sources_count: 1,
            disc_number: None,
            disc_total: None,
            disc_count: 1,
        };
        db.with_conn(|c| {
            upsert_local_rom(c, &make("sh_d2", "Shenmue (USA) (Disc 2 of 4)", "Shenmue (USA) (Disc 2 of 4).gdi", &d2))?;
            upsert_local_rom(c, &make("sh_d1", "Shenmue (USA) (Disc 1 of 4)", "Shenmue (USA) (Disc 1 of 4).gdi", &d1))?;
            upsert_local_rom(c, &make("sh_d3", "Shenmue (USA) (Disc 3 of 4)", "Shenmue (USA) (Disc 3 of 4).gdi", &d3))?;
            upsert_local_rom(c, &make("sh_p", "Shenmue Passport (USA) (Disc 4 of 4)", "Shenmue Passport (USA) (Disc 4 of 4).gdi", &pass))?;
            Ok(())
        })
        .unwrap();

        let m3u = generate_multidisc_m3u(&db, "sh_d1").unwrap().unwrap();
        assert_eq!(m3u.file_name().and_then(|n| n.to_str()), Some("Shenmue.m3u"));
        let body = std::fs::read_to_string(&m3u).unwrap();
        let lines: Vec<&str> = body.lines().collect();
        assert_eq!(
            lines,
            vec![
                "Shenmue (USA) (Disc 1 of 4).gdi",
                "Shenmue (USA) (Disc 2 of 4).gdi",
                "Shenmue (USA) (Disc 3 of 4).gdi",
            ]
        );

        let variants = db
            .with_conn(|c| crate::db::queries::get_game_variants(c, "sh_d1", false))
            .unwrap();
        assert_eq!(variants.len(), 1);
        assert_eq!(variants[0].primary_rom_id, "sh_d1");
        assert_eq!(variants[0].discs.len(), 4);
        assert_eq!(variants[0].discs.iter().filter(|d| !d.is_bonus).count(), 3);
        assert!(variants[0].m3u_path.is_some());

        // Mirrors de Disc 2 nunca devuelven Disc 1 ni Passport
        let mirrors_d2 = db
            .with_conn(|c| crate::db::queries::get_ranked_mirrors_for_rom(c, "sh_d2", false))
            .unwrap();
        assert_eq!(mirrors_d2.len(), 1);
        assert_eq!(mirrors_d2[0].id, "sh_d2");
    }

    #[tokio::test]
    async fn importa_rom_individual_y_carpeta_con_cue_bin_atomico() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("drop_in");
        let ps1_sub = src_dir.join("ps1");
        std::fs::create_dir_all(&ps1_sub).unwrap();

        // 1. ROM individual SNES
        let snes_rom = src_dir.join("Chrono Trigger (USA).sfc");
        std::fs::write(&snes_rom, b"SNES-ROM-TEST-BYTES-123456").unwrap();

        // 2. Juego PS1 .cue + .bin en subcarpeta
        let bin_path = ps1_sub.join("Crash Bandicoot (USA) (Track 1).bin");
        std::fs::write(&bin_path, b"PLAYSTATION-CDROM-BINARY-DATA").unwrap();
        let cue_path = ps1_sub.join("Crash Bandicoot (USA).cue");
        std::fs::write(
            &cue_path,
            "FILE \"Crash Bandicoot (USA) (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n",
        )
        .unwrap();

        let lib_dir = dir.path().join("library_roms");
        let media_dir = dir.path().join("media");
        let mut cfg = AppConfig::default();
        cfg.paths.roms_dir = lib_dir.to_string_lossy().to_string();
        cfg.paths.media_dir = media_dir.to_string_lossy().to_string();
        cfg.metadata.use_openvgdb = false;
        cfg.metadata.use_libretro_thumbnails = false;

        let db = Database::in_memory().unwrap();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(200))
            .build()
            .unwrap();

        let res = import_local_roms_with_client(
            &client,
            &db,
            &cfg,
            vec![src_dir.to_string_lossy().to_string()],
            None,
            true,
        )
        .await
        .unwrap();

        // Solo 2 juegos (el .bin acompañante del .cue NO se importa como juego separado)
        assert_eq!(res.total_candidates, 2);
        assert_eq!(res.imported, 2);
        assert_eq!(res.failed, 0);
        // Verificar copia atómica del .cue + su pista .bin en library_roms/ps1/USA/
        assert!(lib_dir.join("snes/USA/Chrono Trigger (USA).sfc").exists());
        assert!(lib_dir.join("ps1/USA/Crash Bandicoot (USA).cue").exists());
        assert!(lib_dir.join("ps1/USA/Crash Bandicoot (USA) (Track 1).bin").exists());

        // Reimportar las mismas rutas no sobreescribe ni duplica
        let res2 = import_local_roms_with_client(
            &client,
            &db,
            &cfg,
            vec![src_dir.to_string_lossy().to_string()],
            None,
            true,
        )
        .await
        .unwrap();
        assert_eq!(res2.imported, 0);
        assert_eq!(res2.skipped_existing, 2);
    }
}
