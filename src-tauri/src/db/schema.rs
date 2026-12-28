use rusqlite::Connection;
use anyhow::Result;

/// Inicializa el esquema SQLite de ROMVault de forma idempotente.
pub fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA busy_timeout = 5000;
        PRAGMA synchronous = NORMAL;
        PRAGMA cache_size = -32000;
        PRAGMA temp_store = MEMORY;
        PRAGMA mmap_size = 134217728;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS roms (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            clean_title TEXT NOT NULL,
            console TEXT NOT NULL,
            region TEXT,
            language TEXT,
            year INTEGER,
            genre TEXT,
            developer TEXT,
            description TEXT,
            source TEXT NOT NULL,
            source_id TEXT,
            file_name TEXT NOT NULL,
            file_size INTEGER NOT NULL DEFAULT 0,
            download_url TEXT,
            torrent_path TEXT,
            torrent_file_index INTEGER,
            local_path TEXT,
            crc32 TEXT,
            md5 TEXT,
            sha1 TEXT,
            dat_verified INTEGER NOT NULL DEFAULT 0,
            dat_name TEXT,
            dat_official_name TEXT,
            boxart_url TEXT,
            boxart_local TEXT,
            screenshot_url TEXT,
            screenshot_local TEXT,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            play_count INTEGER NOT NULL DEFAULT 0,
            last_played_at TEXT,
            status TEXT NOT NULL DEFAULT 'remote',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_roms_console ON roms(console);
        CREATE INDEX IF NOT EXISTS idx_roms_console_local_fav ON roms(console, local_path, is_favorite);
        CREATE INDEX IF NOT EXISTS idx_roms_local_path ON roms(local_path);
        CREATE INDEX IF NOT EXISTS idx_roms_updated_at ON roms(updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_roms_clean_title ON roms(clean_title);
        CREATE INDEX IF NOT EXISTS idx_roms_status ON roms(status);
        CREATE INDEX IF NOT EXISTS idx_roms_favorite ON roms(is_favorite);
        CREATE INDEX IF NOT EXISTS idx_roms_crc32 ON roms(crc32);
        CREATE INDEX IF NOT EXISTS idx_roms_md5 ON roms(md5);
        CREATE INDEX IF NOT EXISTS idx_roms_sha1 ON roms(sha1);

        CREATE TABLE IF NOT EXISTS downloads (
            id TEXT PRIMARY KEY,
            rom_id TEXT NOT NULL,
            title TEXT NOT NULL,
            console TEXT NOT NULL,
            source TEXT NOT NULL,
            url TEXT NOT NULL,
            file_name TEXT NOT NULL,
            total_bytes INTEGER NOT NULL DEFAULT 0,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            progress_pct REAL NOT NULL DEFAULT 0.0,
            speed_bps INTEGER NOT NULL DEFAULT 0,
            eta_seconds INTEGER,
            status TEXT NOT NULL DEFAULT 'queued',
            retries INTEGER NOT NULL DEFAULT 0,
            error_message TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            FOREIGN KEY(rom_id) REFERENCES roms(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_downloads_status ON downloads(status);
        CREATE INDEX IF NOT EXISTS idx_downloads_rom_id ON downloads(rom_id);

        CREATE TABLE IF NOT EXISTS dat_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            console TEXT NOT NULL,
            dat_source TEXT NOT NULL,
            game_name TEXT NOT NULL,
            rom_name TEXT NOT NULL,
            size INTEGER NOT NULL DEFAULT 0,
            crc32 TEXT,
            md5 TEXT,
            sha1 TEXT
        );

        CREATE INDEX IF NOT EXISTS idx_dat_console ON dat_entries(console);
        CREATE INDEX IF NOT EXISTS idx_dat_crc32 ON dat_entries(crc32);
        CREATE INDEX IF NOT EXISTS idx_dat_md5 ON dat_entries(md5);
        CREATE INDEX IF NOT EXISTS idx_dat_sha1 ON dat_entries(sha1);

        CREATE TABLE IF NOT EXISTS collection_cache (
            cache_key TEXT PRIMARY KEY,
            payload_json TEXT NOT NULL,
            fetched_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS settings_kv (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        "#,
    )?;

    ensure_game_key_column(conn)?;
    Ok(())
}

/// Añade la columna `game_key` e índices compuestos de forma idempotente en bases existentes.
fn ensure_game_key_column(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("PRAGMA table_info(roms)")?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    if !cols.iter().any(|c| c == "game_key") {
        conn.execute(
            "ALTER TABLE roms ADD COLUMN game_key TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }

    conn.execute_batch(
        r#"
        CREATE INDEX IF NOT EXISTS idx_roms_console_game_key ON roms(console, game_key);
        CREATE INDEX IF NOT EXISTS idx_roms_fav_console_game_key ON roms(is_favorite, console, game_key);
        CREATE INDEX IF NOT EXISTS idx_roms_console_shelf ON roms(console, is_favorite DESC, clean_title ASC);
        "#,
    )?;
    Ok(())
}

/// Elimina filas basura antiguas scrapeadas de barras laterales de WowROMs (sin archivo local).
pub fn purge_wowroms_junk(conn: &Connection) -> Result<()> {
    conn.execute(
        r#"
        DELETE FROM roms
        WHERE (local_path IS NULL OR local_path = '')
          AND source = 'wowroms'
          AND (
            LOWER(TRIM(clean_title)) LIKE 'file size%'
            OR LOWER(TRIM(title)) LIKE 'file size%'
            OR LOWER(TRIM(clean_title)) LIKE 'genre%'
            OR LENGTH(TRIM(clean_title)) <= 3
            OR (console = '3ds' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/nintendo-3ds/%')
            OR (console = 'dreamcast' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%dreamcast%')
            OR (console = 'ds' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/nintendo-ds/%')
            OR (console = 'snes' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/super-nintendo/%')
            OR (console = 'n64' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/nintendo-64/%')
            OR (console = 'gba' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/gameboy-advance/%')
            OR (console = 'gbc' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/gameboy-color/%')
            OR (console = 'gb' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%/gameboy/%')
            OR (console = 'ps1' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%playstation/%')
            OR (console = 'ps2' AND download_url IS NOT NULL AND LOWER(download_url) NOT LIKE '%playstation-2/%')
          )
        "#,
        [],
    )?;
    Ok(())
}
