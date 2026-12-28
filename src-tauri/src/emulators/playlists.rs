use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::consoles::{detect_console_from_extension, get_console, parse_rom_filename};
use crate::db::queries::{get_downloaded_roms, stable_remote_id, upsert_local_rom};
use crate::db::Database;
use crate::models::RomEntry;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LplItem {
    pub path: String,
    pub label: String,
    pub core_path: String,
    pub core_name: String,
    pub crc32: String,
    pub db_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetroArchPlaylist {
    pub version: String,
    pub default_core_path: String,
    pub default_core_name: String,
    pub label_display_mode: u32,
    pub right_thumbnail_mode: u32,
    pub left_thumbnail_mode: u32,
    pub sort_mode: u32,
    pub items: Vec<LplItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSyncResult {
    pub files_written: Vec<String>,
    pub total_items: usize,
    pub message: String,
}

fn core_for_console(console: &str) -> (&'static str, &'static str) {
    match console {
        "snes" => ("snes9x_libretro.so", "Nintendo - SNES / SFC (Snes9x)"),
        "n64" => ("mupen64plus_next_libretro.so", "Nintendo - Nintendo 64 (Mupen64Plus-Next)"),
        "gba" => ("mgba_libretro.so", "Nintendo - Game Boy Advance (mGBA)"),
        "gb" => ("gambatte_libretro.so", "Nintendo - Game Boy / Color (Gambatte)"),
        "gbc" => ("gambatte_libretro.so", "Nintendo - Game Boy / Color (Gambatte)"),
        "ds" => ("melonds_libretro.so", "Nintendo - DS (melonDS)"),
        "3ds" => ("citra_libretro.so", "Nintendo - 3DS (Citra)"),
        "ps1" => ("swanstation_libretro.so", "Sony - PlayStation (SwanStation)"),
        "ps2" => ("pcsx2_libretro.so", "Sony - PlayStation 2 (LRPS2)"),
        "dreamcast" => ("flycast_libretro.so", "Sega - Dreamcast/NAOMI (Flycast)"),
        _ => ("DETECT", "DETECT"),
    }
}

fn infer_console_from_lpl(db_name: &str, core_name: &str, path: &str) -> Option<String> {
    let hay = format!("{db_name} {core_name}").to_lowercase();
    if hay.contains("3ds") || hay.contains("citra") {
        return Some("3ds".into());
    }
    if hay.contains("nintendo - ds") || hay.contains("melonds") || hay.contains("desmume") {
        return Some("ds".into());
    }
    if hay.contains("game boy advance") || hay.contains("mgba") {
        return Some("gba".into());
    }
    if hay.contains("game boy color") {
        return Some("gbc".into());
    }
    if hay.contains("game boy") {
        return Some("gb".into());
    }
    if hay.contains("super nintendo") || hay.contains("snes") {
        return Some("snes".into());
    }
    if hay.contains("nintendo 64") || hay.contains("n64") || hay.contains("mupen64") {
        return Some("n64".into());
    }
    if hay.contains("playstation 2") || hay.contains("pcsx2") || hay.contains("lrps2") {
        return Some("ps2".into());
    }
    if hay.contains("playstation") || hay.contains("psx") || hay.contains("swanstation") {
        return Some("ps1".into());
    }
    if hay.contains("dreamcast") || hay.contains("flycast") {
        return Some("dreamcast".into());
    }
    let ext = Path::new(path).extension().and_then(|e| e.to_str())?;
    detect_console_from_extension(ext).map(|s| s.to_string())
}

/// Exporta las ROMs locales descargadas en formato oficial RetroArch `.lpl` JSON.
pub fn export_retroarch_playlists(db: &Database, _cfg: &AppConfig) -> Result<PlaylistSyncResult> {
    let home = dirs::home_dir().ok_or_else(|| anyhow!("No se pudo determinar $HOME"))?;
    let target_dirs = vec![
        home.join(".config/retroarch/playlists"),
        home.join(".var/app/org.libretro.RetroArch/config/retroarch/playlists"),
    ];
    export_retroarch_playlists_to(db, &target_dirs)
}

pub fn export_retroarch_playlists_to(
    db: &Database,
    target_dirs: &[PathBuf],
) -> Result<PlaylistSyncResult> {
    let downloaded = db.with_conn(|c| get_downloaded_roms(c, 5000))?;
    let mut grouped: BTreeMap<String, Vec<RomEntry>> = BTreeMap::new();
    for rom in downloaded {
        if let Some(ref lp) = rom.local_path {
            if !lp.is_empty() {
                grouped.entry(rom.console.clone()).or_default().push(rom);
            }
        }
    }

    let mut files_written = Vec::new();
    let mut total_items = 0usize;

    for (console, roms) in grouped {
        let Some(meta) = get_console(&console) else {
            continue;
        };
        let db_name = format!("{}.lpl", meta.libretro_repo);
        let (core_file, core_label) = core_for_console(&console);
        let core_path = if core_file == "DETECT" {
            "DETECT".to_string()
        } else {
            format!("~/.config/retroarch/cores/{core_file}")
        };

        let items: Vec<LplItem> = roms
            .into_iter()
            .filter_map(|r| {
                let path = r.local_path?;
                let crc = match r.crc32 {
                    Some(c) if !c.is_empty() => format!("{}|crc", c.to_uppercase()),
                    _ => "00000000|crc".to_string(),
                };
                Some(LplItem {
                    path,
                    label: r.clean_title,
                    core_path: core_path.clone(),
                    core_name: core_label.to_string(),
                    crc32: crc,
                    db_name: db_name.clone(),
                })
            })
            .collect();

        if items.is_empty() {
            continue;
        }
        total_items += items.len();

        let playlist = RetroArchPlaylist {
            version: "1.5".to_string(),
            default_core_path: core_path,
            default_core_name: core_label.to_string(),
            label_display_mode: 0,
            right_thumbnail_mode: 0,
            left_thumbnail_mode: 0,
            sort_mode: 0,
            items,
        };
        let json = serde_json::to_string_pretty(&playlist)?;

        for dir in target_dirs {
            std::fs::create_dir_all(dir)?;
            let out_file = dir.join(&db_name);
            std::fs::write(&out_file, &json)?;
            files_written.push(out_file.to_string_lossy().to_string());
        }
    }

    let message = if total_items == 0 {
        "No hay ROMs descargadas localmente para exportar todavía.".to_string()
    } else {
        format!(
            "Exportadas playlists RetroArch (.lpl JSON): {total_items} juegos en {} archivos.",
            files_written.len()
        )
    };

    Ok(PlaylistSyncResult {
        files_written,
        total_items,
        message,
    })
}

/// Importa una playlist oficial RetroArch `.lpl` JSON a la base local de ROMVault.
pub fn import_retroarch_playlist(db: &Database, file_path: &Path) -> Result<usize> {
    if !file_path.exists() {
        return Err(anyhow!(
            "Archivo de playlist .lpl no encontrado: {}",
            file_path.display()
        ));
    }
    let text = std::fs::read_to_string(file_path)?;
    let playlist: RetroArchPlaylist = serde_json::from_str(&text)
        .map_err(|e| anyhow!("El archivo no es una playlist RetroArch .lpl JSON válida: {e}"))?;

    let now = Utc::now().to_rfc3339();
    let mut imported = 0usize;

    db.with_conn(|conn| {
        for item in playlist.items {
            let p = Path::new(&item.path);
            if !p.exists() {
                continue;
            }
            let Some(console) = infer_console_from_lpl(&item.db_name, &item.core_name, &item.path)
            else {
                continue;
            };
            let file_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&item.label)
                .to_string();
            let parsed = parse_rom_filename(&file_name);
            let file_size = std::fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0);
            let crc32 = item
                .crc32
                .split('|')
                .next()
                .filter(|c| !c.is_empty() && *c != "00000000" && *c != "DETECT")
                .map(|c| c.to_lowercase());
            let id = stable_remote_id("retroarch_lpl", &console, &item.db_name, &file_name);

            let entry = RomEntry {
                id,
                title: item.label.clone(),
                clean_title: if item.label.trim().is_empty() {
                    parsed.clean_title
                } else {
                    item.label
                },
                console,
                region: parsed.region,
                language: parsed.language,
                year: parsed.year,
                genre: None,
                developer: None,
                description: None,
                source: "retroarch_lpl".to_string(),
                source_id: Some(item.db_name),
                file_name,
                file_size,
                download_url: None,
                torrent_path: None,
                torrent_file_index: None,
                local_path: Some(item.path),
                crc32,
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
                updated_at: now.clone(),
                game_key: String::new(),
                available_regions: vec![],
                sources_count: 1,
                disc_number: parsed.disc_number,
                disc_total: parsed.disc_total,
                disc_count: parsed.disc_total.map(|n| n as usize).unwrap_or(1),
            };
            upsert_local_rom(conn, &entry)?;
            imported += 1;
        }
        Ok(())
    })?;

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exporta_e_importa_playlist_retroarch_lpl() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let rom_file = dir.path().join("Super Mario World (USA).sfc");
        std::fs::write(&rom_file, b"romdata").unwrap();
        let now = Utc::now().to_rfc3339();

        let entry = RomEntry {
            id: "rom_smw".into(),
            title: "Super Mario World (USA)".into(),
            clean_title: "Super Mario World".into(),
            console: "snes".into(),
            region: Some("USA".into()),
            language: Some("en".into()),
            year: Some(1990),
            genre: None,
            developer: None,
            description: None,
            source: "archive_org".into(),
            source_id: Some("test".into()),
            file_name: "Super Mario World (USA).sfc".into(),
            file_size: 7,
            download_url: None,
            torrent_path: None,
            torrent_file_index: None,
            local_path: Some(rom_file.to_string_lossy().to_string()),
            crc32: Some("b19ed489".into()),
            md5: None,
            sha1: None,
            dat_verified: true,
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
            updated_at: now,
            game_key: "super mario world".into(),
            available_regions: vec![],
            sources_count: 1,
            disc_number: None,
            disc_total: None,
            disc_count: 1,
        };
        db.with_conn(|c| upsert_local_rom(c, &entry)).unwrap();

        let out_dir = dir.path().join("playlists");
        let res = export_retroarch_playlists_to(&db, &[out_dir.clone()]).unwrap();
        assert_eq!(res.total_items, 1);
        assert_eq!(res.files_written.len(), 1);

        let lpl_path = PathBuf::from(&res.files_written[0]);
        let content = std::fs::read_to_string(&lpl_path).unwrap();
        assert!(content.contains("\"version\": \"1.5\""));
        assert!(content.contains("B19ED489|crc"));

        let db2 = Database::open(&dir.path().join("test2.db")).unwrap();
        let imported = import_retroarch_playlist(&db2, &lpl_path).unwrap();
        assert_eq!(imported, 1);
    }
}
