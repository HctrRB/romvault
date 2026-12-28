pub mod queries;
pub mod schema;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};

/// Versión actual de migraciones de mantenimiento one-shot (evita escanear toda la tabla en cada arranque).
const MAINTENANCE_VERSION: &str = "5";

/// Contenedor compartido y thread-safe de SQLite en modo WAL:
/// 1 conexión de escritura + pool de conexiones de solo lectura para que la UI jamás se bloquee
/// mientras el preload o el gestor de descargas escribe en segundo plano.
#[derive(Clone)]
pub struct Database {
    writer: Arc<Mutex<Connection>>,
    readers: Arc<Vec<Mutex<Connection>>>,
    reader_rr: Arc<AtomicUsize>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        schema::init_schema(&conn)?;

        // Ejecutar migraciones pesadas de limpieza/normalización solo una vez por versión de esquema
        let current_v = queries::get_setting_kv(&conn, "maintenance_version")
            .ok()
            .flatten();
        if current_v.as_deref() != Some(MAINTENANCE_VERSION) {
            let _ = schema::purge_wowroms_junk(&conn);
            let _ = queries::backfill_game_keys(&mut conn);
            let _ = queries::recompute_all_game_keys(&mut conn);
            let _ = queries::set_setting_kv(&conn, "maintenance_version", MAINTENANCE_VERSION);
        }

        // Pool de 3 lectores concurrentes en WAL (si falla abrir en RO, cae limpiamente al writer)
        let mut readers_vec = Vec::with_capacity(3);
        let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        for _ in 0..3 {
            if let Ok(rconn) = Connection::open_with_flags(path, ro_flags) {
                let _ = rconn.execute_batch(
                    "PRAGMA busy_timeout = 5000;
                     PRAGMA query_only = ON;
                     PRAGMA cache_size = -16000;
                     PRAGMA temp_store = MEMORY;
                     PRAGMA mmap_size = 134217728;",
                );
                readers_vec.push(Mutex::new(rconn));
            }
        }

        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            readers: Arc::new(readers_vec),
            reader_rr: Arc::new(AtomicUsize::new(0)),
        })
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        schema::init_schema(&conn)?;
        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            readers: Arc::new(Vec::new()),
            reader_rr: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Ejecuta una consulta de solo lectura sin bloquearse contra escrituras concurrentes (WAL).
    pub fn with_read_conn<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&Connection) -> Result<R>,
    {
        if !self.readers.is_empty() {
            let len = self.readers.len();
            let start = self.reader_rr.fetch_add(1, Ordering::Relaxed) % len;
            // Intentar primero un lector libre sin esperar (lock-free fast path)
            for offset in 0..len {
                let idx = (start + offset) % len;
                if let Ok(guard) = self.readers[idx].try_lock() {
                    return f(&guard);
                }
            }
            let guard = self.readers[start]
                .lock()
                .map_err(|_| anyhow::anyhow!("Bloqueo de lector SQLite envenenado"))?;
            return f(&guard);
        }
        self.with_conn(f)
    }

    pub fn with_conn<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&Connection) -> Result<R>,
    {
        let guard = self
            .writer
            .lock()
            .map_err(|_| anyhow::anyhow!("Bloqueo de base de datos envenenado"))?;
        f(&guard)
    }

    pub fn with_conn_mut<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut Connection) -> Result<R>,
    {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| anyhow::anyhow!("Bloqueo de base de datos envenenado"))?;
        f(&mut guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{RemoteRom, SearchQuery};
    use queries::{
        find_dat_match, find_duplicate_by_hash, query_roms, replace_dat_entries,
        update_rom_hashes_and_verification, upsert_remote_rom, DatEntry,
    };

    #[test]
    fn prueba_crud_roms_dats_y_duplicados_sqlite() {
        let db = Database::in_memory().unwrap();
        let remote = RemoteRom {
            source: "archive_org".into(),
            source_id: "snesromsetcompleate".into(),
            console: "snes".into(),
            title: "Chrono Trigger (USA).zip".into(),
            clean_title: "Chrono Trigger".into(),
            file_name: "Chrono Trigger (USA).zip".into(),
            file_size: 4_000_000,
            region: Some("USA".into()),
            language: Some("En".into()),
            year: Some(1995),
            genre: Some("RPG".into()),
            download_url: Some("https://archive.org/download/snesromsetcompleate/Chrono.zip".into()),
            torrent_path: None,
            torrent_file_index: None,
            crc32: Some("2d206bf7".into()),
            md5: Some("a2bc447961e52fd2227baed164f729dc".into()),
            sha1: Some("de5e7b0e8b3a8b34e2a0c0916d3e7f8a1b2c3d4e".into()),
            boxart_url: None,
            screenshot_url: None,
        };

        let saved = db.with_conn(|c| upsert_remote_rom(c, &remote)).unwrap();
        assert_eq!(saved.clean_title, "Chrono Trigger");

        let found = db
            .with_conn(|c| {
                query_roms(
                    c,
                    &SearchQuery {
                        text: "Chrono".into(),
                        console: Some("snes".into()),
                        ..Default::default()
                    },
                )
            })
            .unwrap();
        assert_eq!(found.len(), 1);

        // Verificar DAT entries y búsqueda por hash
        let dat = vec![DatEntry {
            console: "snes".into(),
            dat_source: "No-Intro".into(),
            game_name: "Chrono Trigger (USA)".into(),
            rom_name: "Chrono Trigger (USA).sfc".into(),
            size: 4_194_304,
            crc32: Some("2d206bf7".into()),
            md5: Some("a2bc447961e52fd2227baed164f729dc".into()),
            sha1: Some("de5e7b0e8b3a8b34e2a0c0916d3e7f8a1b2c3d4e".into()),
        }];
        let loaded = db
            .with_conn_mut(|c| replace_dat_entries(c, "snes", &dat))
            .unwrap();
        assert_eq!(loaded, 1);

        let dat_match = db
            .with_conn(|c| find_dat_match(c, "snes", None, None, Some("2D206BF7")))
            .unwrap();
        assert_eq!(
            dat_match,
            Some(("No-Intro".to_string(), "Chrono Trigger (USA)".to_string()))
        );

        // Marcar ROM como local y verificar detección de duplicados por hash
        db.with_conn(|c| {
            update_rom_hashes_and_verification(
                c,
                &saved.id,
                "2d206bf7",
                "a2bc447961e52fd2227baed164f729dc",
                "de5e7b0e8b3a8b34e2a0c0916d3e7f8a1b2c3d4e",
                true,
                Some("No-Intro"),
                Some("Chrono Trigger (USA)"),
                Some("/tmp/Chrono Trigger (USA).sfc"),
                Some("Chrono Trigger (USA).sfc"),
                Some(4_194_304),
            )
        })
        .unwrap();

        let dup = db
            .with_conn(|c| {
                find_duplicate_by_hash(
                    c,
                    "otro_id",
                    Some("de5e7b0e8b3a8b34e2a0c0916d3e7f8a1b2c3d4e"),
                    None,
                    None,
                )
            })
            .unwrap();
        assert!(dup.is_some());
        assert_eq!(dup.unwrap().id, saved.id);
    }

    #[test]
    fn deduplica_por_juego_y_ordena_regiones_y_espejos() {
        let db = Database::in_memory().unwrap();
        crate::sources::ranking::SourceSpeedTracker::reset_for_tests();

        let make_remote = |source: &str, sid: &str, title: &str, region: &str, url: &str, boxart: Option<&str>| RemoteRom {
            source: source.into(),
            source_id: sid.into(),
            console: "snes".into(),
            title: title.into(),
            clean_title: "Super Mario World".into(),
            file_name: format!("{title}.zip"),
            file_size: 512_000,
            region: Some(region.into()),
            language: Some("En".into()),
            year: Some(1990),
            genre: Some("Platform".into()),
            download_url: Some(url.into()),
            torrent_path: None,
            torrent_file_index: None,
            crc32: None,
            md5: None,
            sha1: None,
            boxart_url: boxart.map(String::from),
            screenshot_url: None,
        };

        let r_wow = make_remote(
            "wowroms",
            "1",
            "Super Mario World (Europe)",
            "Europe",
            "wowroms://https://wowroms.com/en/roms/super-nintendo/smw/1.html",
            Some("https://example.com/smw.png"),
        );
        let r_vimm = make_remote(
            "vimm",
            "2",
            "Super Mario World (USA)",
            "USA",
            "vimm://vault/2",
            None,
        );
        let r_jf = make_remote(
            "json_feeds",
            "3",
            "Super Mario World (USA)",
            "USA",
            "https://fightcade.download/snes/smw.zip",
            None,
        );

        let e_wow = db.with_conn(|c| upsert_remote_rom(c, &r_wow)).unwrap();
        let _e_vimm = db.with_conn(|c| upsert_remote_rom(c, &r_vimm)).unwrap();
        let e_jf = db.with_conn(|c| upsert_remote_rom(c, &r_jf)).unwrap();

        // Consulta deduplicada debe devolver 1 sola ficha con 2 regiones y 3 espejos
        let list = db.with_conn(|c| queries::get_roms_by_console(c, "snes", 10)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].sources_count, 3);
        assert_eq!(list[0].available_regions, vec!["Europe".to_string(), "USA".to_string()]);
        assert_eq!(list[0].boxart_url.as_deref(), Some("https://example.com/smw.png"));

        // Variantes regionales: Europe primero, USA segundo (con CDN Rápido como fuente más rápida)
        let variants = db.with_conn(|c| queries::get_game_variants(c, &e_wow.id, false)).unwrap();
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].region, "Europe");
        assert_eq!(variants[1].region, "USA");
        assert_eq!(variants[1].sources_count, 2);
        assert_eq!(variants[1].fastest_source, "CDN Rápido");

        // Espejos ordenados para la variante USA: primero json_feeds, luego vimm, luego Europe (wowroms)
        let mirrors = db.with_conn(|c| queries::get_ranked_mirrors_for_rom(c, &e_jf.id, false)).unwrap();
        assert_eq!(mirrors.len(), 3);
        assert_eq!(mirrors[0].source, "json_feeds");
        assert_eq!(mirrors[1].source, "vimm");
        assert_eq!(mirrors[2].source, "wowroms");

        // Favorito se propaga a todo el grupo
        let fav = db.with_conn(|c| queries::toggle_favorite(c, &e_wow.id)).unwrap();
        assert!(fav);
        let sibling = db.with_conn(|c| queries::get_rom_by_id(c, &e_jf.id)).unwrap().unwrap();
        assert!(sibling.is_favorite);
    }

    #[test]
    fn no_colisiona_juegos_distintos_con_numeral_romano() {
        let k7 = queries::compute_game_key("Final Fantasy VII");
        let k8 = queries::compute_game_key("Final Fantasy VIII");
        assert_ne!(k7, k8);
    }

    #[test]
    fn stats_unicos_y_limpieza_de_rutas_huerfanas() {
        let db = Database::in_memory().unwrap();
        let make = |src: &str, sid: &str, region: &str| RemoteRom {
            source: src.into(),
            source_id: sid.into(),
            console: "snes".into(),
            title: format!("Chrono Trigger ({region})"),
            clean_title: "Chrono Trigger".into(),
            file_name: format!("Chrono Trigger ({region}).zip"),
            file_size: 4_000_000,
            region: Some(region.into()),
            language: Some("En".into()),
            year: Some(1995),
            genre: Some("RPG".into()),
            download_url: Some(format!("https://example.org/{sid}.zip")),
            torrent_path: None,
            torrent_file_index: None,
            crc32: None,
            md5: None,
            sha1: None,
            boxart_url: None,
            screenshot_url: None,
        };
        let a = db.with_conn(|c| upsert_remote_rom(c, &make("archive_org", "1", "USA"))).unwrap();
        let _b = db.with_conn(|c| upsert_remote_rom(c, &make("retrostic", "2", "Europe"))).unwrap();

        db.with_conn(|c| queries::toggle_favorite(c, &a.id)).unwrap();
        let stats = db.with_conn(queries::get_library_stats).unwrap();
        // 2 filas espejo pero 1 solo juego único y 1 solo favorito único
        assert_eq!(stats.total_indexed, 1);
        assert_eq!(stats.favorites_count, 1);

        // Simular archivo local borrado en disco
        db.with_conn(|c| {
            c.execute(
                "UPDATE roms SET local_path = '/tmp/romvault_no_existe_12345.sfc', status = 'downloaded' WHERE id = ?1",
                rusqlite::params![a.id],
            )?;
            Ok(())
        })
        .unwrap();

        let cleaned = db.with_conn(queries::prune_missing_local_files).unwrap();
        assert_eq!(cleaned, 1);
        let after = db.with_conn(|c| queries::get_rom_by_id(c, &a.id)).unwrap().unwrap();
        assert!(after.local_path.is_none());
        assert_eq!(after.status, "remote");
    }

    #[test]
    fn deduplica_acentos_corchetes_truncados_y_versiones() {
        assert_eq!(queries::compute_game_key("Pokémon Snap"), queries::compute_game_key("Pokemon Snap"));
        assert_eq!(
            queries::compute_game_key("1080 TenEighty Snowboarding [E"),
            queries::compute_game_key("1080 Snowboarding")
        );
        assert_eq!(
            queries::compute_game_key("Pokemon Halcyon Emerald v0.2.1"),
            queries::compute_game_key("Pokemon Halcyon Emerald v0.2.3")
        );
        assert_eq!(
            queries::compute_game_key("Crazy Taxi ISO"),
            queries::compute_game_key("Crazy Taxi")
        );
        assert_eq!(
            queries::compute_game_key("A Bug s Life"),
            queries::compute_game_key("A Bug's Life")
        );
        assert_eq!(
            queries::compute_game_key("Air Force Delta"),
            queries::compute_game_key("AirForce Delta")
        );
        assert_eq!(
            queries::compute_game_key("GOD OF WAR 2"),
            queries::compute_game_key("God of War II")
        );
        assert_eq!(
            queries::compute_game_key("Pokemon - Red Version"),
            queries::compute_game_key("Pokemon - Version Rouge")
        );
        assert_eq!(
            queries::compute_game_key("Pokemon - Edicion Oro"),
            queries::compute_game_key("Pokemon - Gold Version")
        );
        assert_eq!(
            queries::compute_game_key("7thSaga"),
            queries::compute_game_key("The 7th Saga")
        );
    }

    #[test]
    fn buscador_paginado_supera_60_y_ordena_alfabeticamente() {
        let db = Database::in_memory().unwrap();
        let remotes: Vec<RemoteRom> = (0..85)
            .rev()
            .map(|i| RemoteRom {
                source: "archive_org".into(),
                source_id: format!("g_{i:03}"),
                console: "snes".into(),
                title: format!("Game {:03} (USA)", i),
                clean_title: format!("Game {:03}", i),
                file_name: format!("Game {:03} (USA).sfc", i),
                file_size: 1_000_000,
                region: Some("USA".into()),
                language: Some("En".into()),
                year: Some(1994),
                genre: None,
                download_url: Some(format!("https://example.org/g_{i:03}.sfc")),
                torrent_path: None,
                torrent_file_index: None,
                crc32: None,
                md5: None,
                sha1: None,
                boxart_url: None,
                screenshot_url: None,
            })
            .collect();
        db.with_conn_mut(|c| queries::upsert_remote_roms_batch(c, &remotes))
            .unwrap();

        let q1 = SearchQuery {
            console: Some("snes".into()),
            page: Some(1),
            page_size: Some(60),
            sort_by: Some("title_asc".into()),
            ..Default::default()
        };
        let p1 = db.with_conn(|c| queries::query_roms_paged(c, &q1)).unwrap();
        assert_eq!(p1.total, 85);
        assert_eq!(p1.total_pages, 2);
        assert_eq!(p1.items.len(), 60);
        assert_eq!(p1.items[0].clean_title, "Game 000");
        assert_eq!(p1.items[59].clean_title, "Game 059");

        let q2 = SearchQuery {
            page: Some(2),
            ..q1
        };
        let p2 = db.with_conn(|c| queries::query_roms_paged(c, &q2)).unwrap();
        assert_eq!(p2.items.len(), 25);
        assert_eq!(p2.items[0].clean_title, "Game 060");
        assert_eq!(p2.items[24].clean_title, "Game 084");
    }

    #[test]
    fn variantes_exponen_region_e_idiomas_normalizados() {
        let db = Database::in_memory().unwrap();
        let make = |sid: &str, region: &str, lang: Option<&str>, fname: &str| RemoteRom {
            source: "archive_org".into(),
            source_id: sid.into(),
            console: "ds".into(),
            title: fname.into(),
            clean_title: "New Super Mario Bros".into(),
            file_name: fname.into(),
            file_size: 32_000_000,
            region: Some(region.into()),
            language: lang.map(String::from),
            year: Some(2006),
            genre: None,
            download_url: Some(format!("https://example.org/{sid}.nds")),
            torrent_path: None,
            torrent_file_index: None,
            crc32: None,
            md5: None,
            sha1: None,
            boxart_url: None,
            screenshot_url: None,
        };
        let eu = db
            .with_conn(|c| {
                upsert_remote_rom(
                    c,
                    &make("1", "Europe", Some("En,Fr,De,Es,It"), "New Super Mario Bros (Europe) (En,Fr,De,Es,It).nds"),
                )
            })
            .unwrap();
        let _us = db
            .with_conn(|c| upsert_remote_rom(c, &make("2", "USA", None, "New Super Mario Bros (USA).nds")))
            .unwrap();

        let variants = db.with_conn(|c| queries::get_game_variants(c, &eu.id, false)).unwrap();
        assert_eq!(variants.len(), 2);
        let v_eu = variants.iter().find(|v| v.region == "Europe").unwrap();
        assert!(v_eu.languages.contains(&"Es".to_string()));
        assert!(v_eu.languages.contains(&"En".to_string()));
        assert!(v_eu.language_options.iter().any(|o| o.code == "Es" && o.label == "Español"));

        let v_us = variants.iter().find(|v| v.region == "USA").unwrap();
        assert_eq!(v_us.languages, vec!["En".to_string()]);
    }
}
