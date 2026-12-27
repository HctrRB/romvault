use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::Client;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::config::AppConfig;
use crate::metadata::retroapi::GameMetadata;

pub const OPENVGDB_DOWNLOAD_URL: &str =
    "https://github.com/OpenVGDB/OpenVGDB/releases/download/v29.0/openvgdb.zip";

/// Ruta local del SQLite offline de OpenVGDB (`~/.local/share/romvault/openvgdb.sqlite`).
pub fn openvgdb_path(cfg: &AppConfig) -> PathBuf {
    AppConfig::expand_path(&cfg.paths.db_path)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("openvgdb.sqlite")
}

/// Descarga el último paquete oficial de OpenVGDB (9 MB) y extrae `openvgdb.sqlite`.
pub async fn sync_openvgdb(client: &Client, cfg: &AppConfig) -> Result<String> {
    let dest = openvgdb_path(cfg);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let resp = client
        .get(OPENVGDB_DOWNLOAD_URL)
        .timeout(Duration::from_secs(60))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "No se pudo descargar OpenVGDB (HTTP {})",
            resp.status()
        ));
    }

    let zip_bytes = resp.bytes().await?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| anyhow!("El archivo descargado de OpenVGDB no es un ZIP válido: {e}"))?;

    let mut extracted = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.name().to_lowercase().ends_with(".sqlite") {
            let mut out = std::fs::File::create(&dest)?;
            std::io::copy(&mut entry, &mut out)?;
            extracted = true;
            break;
        }
    }

    if !extracted {
        return Err(anyhow!(
            "No se encontró openvgdb.sqlite dentro del ZIP de OpenVGDB"
        ));
    }

    let count = Connection::open_with_flags(&dest, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|conn| {
            conn.query_row("SELECT COUNT(*) FROM ROMs", [], |r| r.get::<_, i64>(0))
                .ok()
        })
        .unwrap_or(0);

    Ok(format!(
        "OpenVGDB sincronizada correctamente ({count} ROMs offline listas en {})",
        dest.display()
    ))
}

fn parse_year_opt(raw: Option<String>) -> Option<i32> {
    let s = raw?;
    s.chars()
        .take(4)
        .collect::<String>()
        .parse::<i32>()
        .ok()
        .filter(|y| (1970..=2035).contains(y))
}

/// Busca metadatos offline (<2 ms) en `openvgdb.sqlite` por SHA1, MD5, CRC32 (en MAYÚSCULAS) o título.
pub fn lookup_openvgdb(
    db_path: &Path,
    crc32: Option<&str>,
    md5: Option<&str>,
    sha1: Option<&str>,
    clean_title: &str,
) -> Option<GameMetadata> {
    if !db_path.exists() {
        return None;
    }

    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;

    let query_by = |sql: &str, val: &str| -> Option<GameMetadata> {
        let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> = conn
            .query_row(sql, params![val], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()
            .ok()?;
        let (desc, release_date, genre, dev, cover) = row?;
        Some(GameMetadata {
            description: desc.filter(|s| !s.trim().is_empty()),
            year: parse_year_opt(release_date),
            genre: genre.filter(|s| !s.trim().is_empty()),
            developer: dev.filter(|s| !s.trim().is_empty()),
            boxart_url: cover.filter(|s| s.starts_with("http")),
            screenshot_url: None,
        })
    };

    const SELECT_BY_HASH: &str = r#"
        SELECT rel.releaseDescription, rel.releaseDate, rel.releaseGenre, rel.releaseDeveloper, rel.releaseCoverFront
        FROM ROMs r
        INNER JOIN RELEASES rel ON rel.romID = r.romID
    "#;

    if let Some(s) = sha1.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashSHA1 = ?1 LIMIT 1");
        if let Some(hit) = query_by(&sql, &s.to_uppercase()) {
            return Some(hit);
        }
    }
    if let Some(m) = md5.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashMD5 = ?1 LIMIT 1");
        if let Some(hit) = query_by(&sql, &m.to_uppercase()) {
            return Some(hit);
        }
    }
    if let Some(c) = crc32.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashCRC = ?1 LIMIT 1");
        if let Some(hit) = query_by(&sql, &c.to_uppercase()) {
            return Some(hit);
        }
    }

    if !clean_title.trim().is_empty() {
        let sql = r#"
            SELECT rel.releaseDescription, rel.releaseDate, rel.releaseGenre, rel.releaseDeveloper, rel.releaseCoverFront
            FROM RELEASES rel
            WHERE rel.releaseTitleName LIKE ?1
            LIMIT 1
        "#;
        let like = format!("%{}%", clean_title.trim());
        if let Some(hit) = query_by(sql, &like) {
            return Some(hit);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consulta_openvgdb_por_hash_en_mayusculas_y_titulo() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let conn = Connection::open(tmp.path()).unwrap();
        conn.execute_batch(
            "CREATE TABLE ROMs (romID INTEGER PRIMARY KEY, romHashCRC TEXT, romHashMD5 TEXT, romHashSHA1 TEXT);
             CREATE TABLE RELEASES (releaseID INTEGER PRIMARY KEY, romID INTEGER, releaseTitleName TEXT, releaseDescription TEXT, releaseDate TEXT, releaseGenre TEXT, releaseDeveloper TEXT, releaseCoverFront TEXT);
             INSERT INTO ROMs VALUES (1, 'B19ED489', 'ABCDEF012345', '999888777');
             INSERT INTO RELEASES VALUES (1, 1, 'Super Mario World', 'Aventura en Dinosaur Land', '1990-11-21', 'Platform', 'Nintendo', 'https://img.example/smw.png');",
        )
        .unwrap();
        drop(conn);

        let by_crc = lookup_openvgdb(tmp.path(), Some("b19ed489"), None, None, "").unwrap();
        assert_eq!(by_crc.year, Some(1990));
        assert_eq!(by_crc.developer.as_deref(), Some("Nintendo"));
        assert_eq!(by_crc.boxart_url.as_deref(), Some("https://img.example/smw.png"));

        let by_title = lookup_openvgdb(tmp.path(), None, None, None, "Mario World").unwrap();
        assert_eq!(by_title.genre.as_deref(), Some("Platform"));
    }
}
