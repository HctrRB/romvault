use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{anyhow, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use regex::Regex;
use reqwest::Client;

use crate::consoles::{get_console, DatType};
use crate::db::queries::{replace_dat_entries, DatEntry};
use crate::db::Database;
use crate::models::DatSyncResult;

/// URLs primarias indicadas en la especificación + fallbacks oficiales de libretro-database.
pub fn candidate_dat_urls(console_id: &str) -> Vec<(String, &'static str)> {
    let Some(meta) = get_console(console_id) else {
        return Vec::new();
    };
    let enc_name = urlencoding::encode(meta.dat_file_name);
    let label = match meta.dat_type {
        DatType::NoIntro => "No-Intro",
        DatType::Redump => "Redump",
    };

    match meta.dat_type {
        DatType::NoIntro => vec![
            (
                format!("https://raw.githubusercontent.com/davkillz/no-intro/master/{enc_name}.dat"),
                "No-Intro",
            ),
            (
                format!("https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/no-intro/{enc_name}.dat"),
                "No-Intro",
            ),
            (
                format!("https://raw.githubusercontent.com/libretro/libretro-database/master/dat/{enc_name}.dat"),
                label,
            ),
        ],
        DatType::Redump => vec![
            (
                format!("https://raw.githubusercontent.com/davkillz/redump/master/{enc_name}.dat"),
                "Redump",
            ),
            (
                format!("https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/redump/{enc_name}.dat"),
                "Redump",
            ),
            (
                format!("https://raw.githubusercontent.com/libretro/libretro-database/master/dat/{enc_name}.dat"),
                label,
            ),
        ],
    }
}

/// Parsea un archivo DAT en formato Logiqx XML o clrmamepro texto.
pub fn parse_dat_content(console: &str, dat_source: &str, content: &str) -> Vec<DatEntry> {
    let trimmed = content.trim_start();
    if trimmed.starts_with('<') {
        let xml_entries = parse_logiqx_xml(console, dat_source, content);
        if !xml_entries.is_empty() {
            return xml_entries;
        }
    }
    parse_clrmamepro(console, dat_source, content)
}

fn parse_logiqx_xml(console: &str, dat_source: &str, content: &str) -> Vec<DatEntry> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);
    let mut entries = Vec::new();
    let mut current_game_name = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();
                if tag.as_ref() == b"game" || tag.as_ref() == b"machine" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"name" {
                            current_game_name = attr.unescape_value().unwrap_or_default().to_string();
                        }
                    }
                } else if tag.as_ref() == b"rom" && !current_game_name.is_empty() {
                    let mut rom_name = String::new();
                    let mut size = 0i64;
                    let mut crc32 = None;
                    let mut md5 = None;
                    let mut sha1 = None;

                    for attr in e.attributes().flatten() {
                        let val = attr.unescape_value().unwrap_or_default().to_string();
                        match attr.key.as_ref() {
                            b"name" => rom_name = val,
                            b"size" => size = val.parse().unwrap_or(0),
                            b"crc" => crc32 = Some(val.to_lowercase()),
                            b"md5" => md5 = Some(val.to_lowercase()),
                            b"sha1" => sha1 = Some(val.to_lowercase()),
                            _ => {}
                        }
                    }
                    if crc32.is_some() || md5.is_some() || sha1.is_some() {
                        entries.push(DatEntry {
                            console: console.to_string(),
                            dat_source: dat_source.to_string(),
                            game_name: current_game_name.clone(),
                            rom_name,
                            size,
                            crc32,
                            md5,
                            sha1,
                        });
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"game" || e.name().as_ref() == b"machine" {
                    current_game_name.clear();
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    entries
}

fn parse_clrmamepro(console: &str, dat_source: &str, content: &str) -> Vec<DatEntry> {
    static RE_GAME_NAME: OnceLock<Regex> = OnceLock::new();
    static RE_ROM: OnceLock<Regex> = OnceLock::new();
    static RE_CRC: OnceLock<Regex> = OnceLock::new();
    static RE_MD5: OnceLock<Regex> = OnceLock::new();
    static RE_SHA1: OnceLock<Regex> = OnceLock::new();
    static RE_SIZE: OnceLock<Regex> = OnceLock::new();

    let re_game_name = RE_GAME_NAME.get_or_init(|| Regex::new(r#"^\s*name\s+"([^"]+)""#).expect("regex game válida"));
    let re_rom = RE_ROM.get_or_init(|| {
        Regex::new(
            r#"rom\s*\(\s*name\s+"([^"]+)"(?:\s+size\s+(\d+))?(?:.*?\bcrc\s+([0-9A-Fa-f]{8}))?(?:.*?\bmd5\s+([0-9A-Fa-f]{32}))?(?:.*?\bsha1\s+([0-9A-Fa-f]{40}))?"#,
        )
        .expect("regex rom válida")
    });
    let re_crc = RE_CRC.get_or_init(|| Regex::new(r#"\bcrc\s+([0-9A-Fa-f]{8})\b"#).expect("regex crc válida"));
    let re_md5 = RE_MD5.get_or_init(|| Regex::new(r#"\bmd5\s+([0-9A-Fa-f]{32})\b"#).expect("regex md5 válida"));
    let re_sha1 = RE_SHA1.get_or_init(|| Regex::new(r#"\bsha1\s+([0-9A-Fa-f]{40})\b"#).expect("regex sha1 válida"));
    let re_size = RE_SIZE.get_or_init(|| Regex::new(r#"\bsize\s+(\d+)\b"#).expect("regex size válida"));

    let mut entries = Vec::new();
    let mut in_game = false;
    let mut current_game_name = String::new();

    for line in content.lines() {
        let t = line.trim();
        if t.starts_with("game (") || t.starts_with("game(") {
            in_game = true;
            current_game_name.clear();
            continue;
        }
        if !in_game {
            continue;
        }
        if t == ")" {
            in_game = false;
            current_game_name.clear();
            continue;
        }
        if current_game_name.is_empty() {
            if let Some(cap) = re_game_name.captures(t) {
                current_game_name = cap[1].to_string();
                continue;
            }
        }
        if t.starts_with("rom (") || t.starts_with("rom(") {
            let rom_name = re_rom
                .captures(t)
                .map(|c| c[1].to_string())
                .unwrap_or_else(|| current_game_name.clone());
            let size = re_size
                .captures(t)
                .and_then(|c| c[1].parse::<i64>().ok())
                .unwrap_or(0);
            let crc32 = re_crc.captures(t).map(|c| c[1].to_lowercase());
            let md5 = re_md5.captures(t).map(|c| c[1].to_lowercase());
            let sha1 = re_sha1.captures(t).map(|c| c[1].to_lowercase());

            if (crc32.is_some() || md5.is_some() || sha1.is_some()) && !current_game_name.is_empty() {
                entries.push(DatEntry {
                    console: console.to_string(),
                    dat_source: dat_source.to_string(),
                    game_name: current_game_name.clone(),
                    rom_name,
                    size,
                    crc32,
                    md5,
                    sha1,
                });
            }
        }
    }

    entries
}

/// Descarga el DAT para una consola (con fallback automático), lo guarda en caché y lo indexa en SQLite.
pub async fn sync_console_dat(
    db: &Database,
    dats_dir: &Path,
    console_id: &str,
) -> DatSyncResult {
    let client = match Client::builder()
        .user_agent("ROMVault/0.3 (Linux; CachyOS)")
        .timeout(Duration::from_secs(30))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return DatSyncResult {
                console: console_id.to_string(),
                source_url: String::new(),
                entries_loaded: 0,
                success: false,
                message: format!("Error creando cliente HTTP: {e}"),
            };
        }
    };
    sync_console_dat_with_client(&client, db, dats_dir, console_id).await
}

/// Variante que reutiliza un `reqwest::Client` compartido (pool HTTP/2).
pub async fn sync_console_dat_with_client(
    client: &Client,
    db: &Database,
    dats_dir: &Path,
    console_id: &str,
) -> DatSyncResult {

    let candidates = candidate_dat_urls(console_id);
    if candidates.is_empty() {
        return DatSyncResult {
            console: console_id.to_string(),
            source_url: String::new(),
            entries_loaded: 0,
            success: false,
            message: format!("Consola desconocida: {console_id}"),
        };
    }

    let _ = std::fs::create_dir_all(dats_dir);
    let mut last_err = String::new();

    for (url, label) in candidates {
        match client.get(&url).timeout(Duration::from_secs(25)).send().await {
            Ok(resp) if resp.status().is_success() => {
                match resp.text().await {
                    Ok(body) => {
                        let entries = parse_dat_content(console_id, label, &body);
                        if entries.is_empty() {
                            last_err = format!("DAT vacío o formato no reconocido en {url}");
                            continue;
                        }
                        let cache_file = dats_dir.join(format!("{console_id}.dat"));
                        let _ = std::fs::write(&cache_file, &body);

                        let count = db
                            .with_conn_mut(|conn| replace_dat_entries(conn, console_id, &entries))
                            .unwrap_or(0);

                        return DatSyncResult {
                            console: console_id.to_string(),
                            source_url: url,
                            entries_loaded: count,
                            success: true,
                            message: format!("{count} entradas {label} indexadas correctamente"),
                        };
                    }
                    Err(e) => last_err = format!("Error leyendo respuesta de {url}: {e}"),
                }
            }
            Ok(resp) => last_err = format!("HTTP {} en {}", resp.status(), url),
            Err(e) => last_err = format!("Error de red en {url}: {e}"),
        }
    }

    // Intentar cargar desde caché local si existe
    let cache_file = dats_dir.join(format!("{console_id}.dat"));
    if cache_file.exists() {
        if let Ok(content) = std::fs::read_to_string(&cache_file) {
            let meta_label = get_console(console_id)
                .map(|m| match m.dat_type {
                    DatType::NoIntro => "No-Intro",
                    DatType::Redump => "Redump",
                })
                .unwrap_or("DAT");
            let entries = parse_dat_content(console_id, meta_label, &content);
            if !entries.is_empty() {
                let count = db
                    .with_conn_mut(|conn| replace_dat_entries(conn, console_id, &entries))
                    .unwrap_or(0);
                return DatSyncResult {
                    console: console_id.to_string(),
                    source_url: cache_file.to_string_lossy().to_string(),
                    entries_loaded: count,
                    success: true,
                    message: format!("{count} entradas cargadas desde caché local"),
                };
            }
        }
    }

    DatSyncResult {
        console: console_id.to_string(),
        source_url: String::new(),
        entries_loaded: 0,
        success: false,
        message: format!("No se pudo descargar DAT para {console_id}: {last_err}"),
    }
}

/// Permite importar un archivo DAT local proporcionado por el usuario.
pub fn import_local_dat(db: &Database, console_id: &str, path: &Path) -> Result<usize> {
    let content = std::fs::read_to_string(path)?;
    let label = get_console(console_id)
        .map(|m| match m.dat_type {
            DatType::NoIntro => "No-Intro",
            DatType::Redump => "Redump",
        })
        .ok_or_else(|| anyhow!("Consola no válida: {console_id}"))?;
    let entries = parse_dat_content(console_id, label, &content);
    db.with_conn_mut(|conn| replace_dat_entries(conn, console_id, &entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_logiqx_xml() {
        let xml = r#"<?xml version="1.0"?>
        <datafile>
          <game name="Super Mario World (USA)">
            <rom name="Super Mario World (USA).sfc" size="524288" crc="b19ed489" md5="cdd3c8c37322978ca8669b34bc89c804" sha1="6b47bb75d16514b6a476aa0c73a683a2a4c18765"/>
          </game>
        </datafile>"#;
        let entries = parse_dat_content("snes", "No-Intro", xml);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].game_name, "Super Mario World (USA)");
        assert_eq!(entries[0].crc32.as_deref(), Some("b19ed489"));
    }

    #[test]
    fn parsea_clrmamepro_dat() {
        let txt = r#"
clrmamepro (
    name "Nintendo - Super Nintendo Entertainment System"
)
game (
    name "Chrono Trigger (USA)"
    rom ( name "Chrono Trigger (USA).sfc" size 4194304 crc 2D206BF7 md5 a2bc447961e52fd2227baed164f729dc sha1 de5e7b0e8b3a8b34e2a0c0916d3e7f8a1b2c3d4e )
)
"#;
        let entries = parse_dat_content("snes", "No-Intro", txt);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].game_name, "Chrono Trigger (USA)");
        assert_eq!(entries[0].crc32.as_deref(), Some("2d206bf7"));
        assert_eq!(entries[0].md5.as_deref(), Some("a2bc447961e52fd2227baed164f729dc"));
    }
}
