use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::Client;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::config::AppConfig;
use crate::db::Database;
use crate::metadata::libretro_thumbs::normalize_match_key;
use crate::metadata::retroapi::GameMetadata;

pub const OPENVGDB_DOWNLOAD_URL: &str =
    "https://github.com/OpenVGDB/OpenVGDB/releases/download/v29.0/openvgdb.zip";

/// Mapea el ID de consola de ROMVault al `systemID` real dentro de `openvgdb.sqlite`.
pub fn openvgdb_system_id(console: &str) -> Option<i64> {
    match console {
        "gb" => Some(19),
        "gba" => Some(20),
        "gbc" => Some(21),
        "n64" => Some(23),
        "ds" => Some(24),
        "snes" => Some(26),
        "ps1" => Some(38),
        _ => None,
    }
}

fn stripped_article_key(norm_key: &str) -> &str {
    norm_key
        .strip_prefix("the ")
        .or_else(|| norm_key.strip_prefix("a "))
        .or_else(|| norm_key.strip_prefix("an "))
        .unwrap_or(norm_key)
}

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

/// Busca metadatos offline (<2 ms) en `openvgdb.sqlite` por SHA1, MD5, CRC32 (en MAYÚSCULAS) o título,
/// priorizando siempre entradas que tengan `releaseDescription` no vacía.
pub fn lookup_openvgdb(
    db_path: &Path,
    crc32: Option<&str>,
    md5: Option<&str>,
    sha1: Option<&str>,
    clean_title: &str,
) -> Option<GameMetadata> {
    lookup_openvgdb_for_console(db_path, None, crc32, md5, sha1, clean_title)
}

pub fn lookup_openvgdb_for_console(
    db_path: &Path,
    console: Option<&str>,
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
    const ORDER_PREFER_DESC: &str = r#"
        ORDER BY CASE WHEN rel.releaseDescription IS NOT NULL AND TRIM(rel.releaseDescription) != '' THEN 0 ELSE 1 END,
                 LENGTH(COALESCE(rel.releaseDescription, '')) DESC
        LIMIT 1
    "#;

    if let Some(s) = sha1.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashSHA1 = ?1 {ORDER_PREFER_DESC}");
        if let Some(hit) = query_by(&sql, &s.to_uppercase()) {
            return Some(hit);
        }
    }
    if let Some(m) = md5.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashMD5 = ?1 {ORDER_PREFER_DESC}");
        if let Some(hit) = query_by(&sql, &m.to_uppercase()) {
            return Some(hit);
        }
    }
    if let Some(c) = crc32.filter(|x| !x.is_empty()) {
        let sql = format!("{SELECT_BY_HASH} WHERE r.romHashCRC = ?1 {ORDER_PREFER_DESC}");
        if let Some(hit) = query_by(&sql, &c.to_uppercase()) {
            return Some(hit);
        }
    }

    if !clean_title.trim().is_empty() {
        let sys_id = console.and_then(openvgdb_system_id);
        let like = format!("%{}%", clean_title.trim());

        if let Some(sid) = sys_id {
            let sql = format!(
                "{SELECT_BY_HASH} WHERE r.systemID = ?2 AND rel.releaseTitleName LIKE ?1 {ORDER_PREFER_DESC}"
            );
            if let Ok(Some((desc, rd, genre, dev, cover))) = conn
                .query_row(&sql, params![like, sid], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                })
                .optional()
            {
                return Some(GameMetadata {
                    description: desc.filter(|s| !s.trim().is_empty()),
                    year: parse_year_opt(rd),
                    genre: genre.filter(|s| !s.trim().is_empty()),
                    developer: dev.filter(|s| !s.trim().is_empty()),
                    boxart_url: cover.filter(|s| s.starts_with("http")),
                    screenshot_url: None,
                });
            }
        }

        let sql = format!(
            "SELECT rel.releaseDescription, rel.releaseDate, rel.releaseGenre, rel.releaseDeveloper, rel.releaseCoverFront \
             FROM RELEASES rel WHERE rel.releaseTitleName LIKE ?1 {ORDER_PREFER_DESC}"
        );
        if let Some(hit) = query_by(&sql, &like) {
            return Some(hit);
        }
    }

    None
}

/// Rellena en lote `description`, `year`, `genre` y `developer` en `romvault.db`
/// usando `openvgdb.sqlite` offline (emparejamiento normalizado sin tildes ni artículos).
/// Comprueba primero si hay ROMs sin sinopsis antes de cargar las 24k filas de OpenVGDB.
pub fn backfill_metadata_from_openvgdb(db: &Database, openvgdb_file: &Path) -> Result<usize> {
    if !openvgdb_file.exists() {
        return Ok(0);
    }

    let missing_rows: Vec<(String, String, String, String)> = db.with_read_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, console, clean_title, game_key FROM roms WHERE description IS NULL OR TRIM(description) = ''",
        )?;
        let iter = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3).unwrap_or_default(),
            ))
        })?;
        Ok(iter.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;

    if missing_rows.is_empty() {
        return Ok(0);
    }

    let ov = Connection::open_with_flags(openvgdb_file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut by_sys: HashMap<(i64, String), GameMetadata> = HashMap::with_capacity(24000);
    let mut by_global: HashMap<String, GameMetadata> = HashMap::with_capacity(24000);

    {
        let mut stmt = ov.prepare(
            r#"
            SELECT r.systemID, rel.releaseTitleName, rel.releaseDescription,
                   rel.releaseDate, rel.releaseGenre, rel.releaseDeveloper
            FROM RELEASES rel
            INNER JOIN ROMs r ON r.romID = rel.romID
            WHERE rel.releaseDescription IS NOT NULL AND TRIM(rel.releaseDescription) != ''
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;

        for row in rows.flatten() {
            let (sys_id, title_opt, desc_opt, date_opt, genre_opt, dev_opt) = row;
            let (Some(title), Some(desc)) = (title_opt, desc_opt) else {
                continue;
            };
            let desc_trimmed = desc.trim();
            if desc_trimmed.len() < 15 {
                continue;
            }
            let norm = normalize_match_key(&title);
            if norm.is_empty() {
                continue;
            }
            let stripped = stripped_article_key(&norm).to_string();
            let meta = GameMetadata {
                description: Some(desc_trimmed.to_string()),
                year: parse_year_opt(date_opt),
                genre: genre_opt.filter(|s| !s.trim().is_empty()),
                developer: dev_opt.filter(|s| !s.trim().is_empty()),
                boxart_url: None,
                screenshot_url: None,
            };

            let insert_best = |map: &mut HashMap<(i64, String), GameMetadata>, k: String, m: &GameMetadata| {
                let new_len = m.description.as_deref().map(str::len).unwrap_or(0);
                let replace = map
                    .get(&(sys_id, k.clone()))
                    .map(|cur| new_len > cur.description.as_deref().map(str::len).unwrap_or(0))
                    .unwrap_or(true);
                if replace {
                    map.insert((sys_id, k), m.clone());
                }
            };
            insert_best(&mut by_sys, norm.clone(), &meta);
            if stripped != norm {
                insert_best(&mut by_sys, stripped.clone(), &meta);
            }

            let new_len = desc_trimmed.len();
            if by_global
                .get(&norm)
                .map(|cur| new_len > cur.description.as_deref().map(str::len).unwrap_or(0))
                .unwrap_or(true)
            {
                by_global.insert(norm, meta.clone());
            }
            if by_global
                .get(&stripped)
                .map(|cur| new_len > cur.description.as_deref().map(str::len).unwrap_or(0))
                .unwrap_or(true)
            {
                by_global.insert(stripped, meta);
            }
        }
    }

    let mut updates: Vec<(String, GameMetadata)> = Vec::new();
    for (id, console, clean_title, game_key) in missing_rows {
        let k1 = if game_key.trim().is_empty() {
            normalize_match_key(&clean_title)
        } else {
            game_key
        };
        let k2 = stripped_article_key(&k1).to_string();

        let hit = if let Some(sid) = openvgdb_system_id(&console) {
            by_sys
                .get(&(sid, k1.clone()))
                .or_else(|| by_sys.get(&(sid, k2.clone())))
                .or_else(|| by_global.get(&k1))
                .or_else(|| by_global.get(&k2))
        } else {
            by_global.get(&k1).or_else(|| by_global.get(&k2))
        };

        if let Some(meta) = hit {
            updates.push((id, meta.clone()));
        }
    }

    if updates.is_empty() {
        return Ok(0);
    }

    let count = updates.len();
    db.with_conn_mut(|conn| {
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                r#"
                UPDATE roms SET
                    description = COALESCE(NULLIF(TRIM(description), ''), ?2),
                    year = COALESCE(year, ?3),
                    genre = COALESCE(NULLIF(TRIM(genre), ''), ?4),
                    developer = COALESCE(NULLIF(TRIM(developer), ''), ?5)
                WHERE id = ?1
                "#,
            )?;
            for (id, meta) in &updates {
                stmt.execute(params![
                    id,
                    meta.description,
                    meta.year,
                    meta.genre,
                    meta.developer,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    })?;

    Ok(count)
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
