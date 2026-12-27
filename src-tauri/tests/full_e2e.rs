use std::path::PathBuf;

use romvault_lib::config::AppConfig;
use romvault_lib::consoles::all_consoles;
use romvault_lib::db::queries::{
    clear_local_rom_file, find_duplicate_by_hash, toggle_favorite, upsert_remote_rom,
};
use romvault_lib::db::Database;
use romvault_lib::downloads::download_direct_to_path;
use romvault_lib::emulators::{detect_installed_emulators, list_save_states_for_rom};
use romvault_lib::metadata::enrich_rom_metadata;
use romvault_lib::models::SearchQuery;
use romvault_lib::sources::archive_org::ArchiveOrgSource;
use romvault_lib::sources::json_feed::JsonFeedSource;
use romvault_lib::sources::lolroms::LolRomsSource;
use romvault_lib::sources::minerva::MinervaSource;
use romvault_lib::sources::RomSource;
use romvault_lib::verify::dat::sync_console_dat;
use romvault_lib::verify::organizer::{scan_local_library, verify_and_organize_rom};

/// Suite E2E completa de ROMVault:
/// 1) Deserialización exacta del SearchQuery del frontend (sin `only_favorites`).
/// 2) Validación real del feed JSON comunitario RomGoGetter en GitHub.
/// 3) Salud de todas las fuentes (Archive.org, JSON Feeds, Minerva, LoLROMs).
/// 4) Búsqueda y catálogo real en las 9 consolas (snes, gba, ps1, ps2, dreamcast, ds, 3ds, gbc, gb).
/// 5) Ciclo completo de ROM real: descarga -> hashes -> DAT No-Intro -> organización -> duplicado -> portada en caché -> favorito -> save states -> escaneo -> borrado.
/// 6) Detección de emuladores instalados.
#[tokio::test]
#[ignore]
async fn prueba_e2e_completa_romvault() {
    // 1. Contrato JSON exacto enviado desde SearchPage (sin only_favorites)
    let frontend_json = r#"{
        "text": "Mario",
        "console": "snes",
        "region": "all",
        "language": "all",
        "year": null,
        "source": "all",
        "only_local": false,
        "limit": 10
    }"#;
    let parsed_q: SearchQuery = serde_json::from_str(frontend_json)
        .expect("SearchQuery debe aceptar JSON sin only_favorites");
    assert_eq!(parsed_q.text, "Mario");
    assert!(!parsed_q.only_favorites);

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("romvault_e2e.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.paths.roms_dir = tmp.path().join("ROMs").to_string_lossy().to_string();
    cfg.paths.downloads_dir = tmp.path().join("downloads").to_string_lossy().to_string();
    cfg.paths.media_dir = tmp.path().join("media").to_string_lossy().to_string();
    cfg.paths.dats_dir = tmp.path().join("dats").to_string_lossy().to_string();
    cfg.ensure_dirs().unwrap();

    // 2. Validar feed JSON comunitario en vivo (RomGoGetter en GitHub)
    let jf = JsonFeedSource::new(db.clone(), &cfg);
    let feed_url = "https://raw.githubusercontent.com/shokoe/RomGoGetter/main/RomGoGetter_groups.json";
    let test_res = jf.test_feed(feed_url).await.expect("El feed JSON real debe responder");
    println!("[JSON FEED] {} | valid={} | samples={:?}", test_res.message, test_res.valid_entries, test_res.sample_titles);
    assert!(test_res.valid_entries > 0, "El feed JSON debe detectar colecciones válidas");

    // 3. Salud de todas las fuentes
    let ia = ArchiveOrgSource::new(db.clone(), &cfg);
    let mv = MinervaSource::new(&cfg);
    let lr = LolRomsSource::new(&cfg);
    let (h_ia, h_jf, h_mv, h_lr) = tokio::join!(
        ia.health_check(),
        jf.health_check(),
        mv.health_check(),
        lr.health_check()
    );
    println!("[HEALTH] archive_org={} ({})", h_ia.available, h_ia.message);
    println!("[HEALTH] json_feeds={} ({})", h_jf.available, h_jf.message);
    println!("[HEALTH] minerva={} ({})", h_mv.available, h_mv.message);
    println!("[HEALTH] lolroms={} ({})", h_lr.available, h_lr.message);
    assert!(h_ia.available, "Archive.org debe estar disponible");
    assert!(h_jf.available, "JSON Feeds debe estar disponible");

    // 4. Búsqueda y catálogo real en las 9 consolas
    let mut small_rom = None;
    for meta in all_consoles() {
        let items = ia.browse_console(meta.id, 8).await.unwrap();
        println!(
            "[BROWSE {}] {} juegos | ejemplo: {:?}",
            meta.id.to_uppercase(),
            items.len(),
            items.first().map(|r| r.clean_title.as_str())
        );
        assert!(!items.is_empty(), "Faltan ROMs para {}", meta.id);
        for r in &items {
            db.with_conn(|c| upsert_remote_rom(c, r)).unwrap();
        }
        if meta.id == "snes" && small_rom.is_none() {
            small_rom = items
                .into_iter()
                .find(|r| r.file_size > 10_000 && r.file_size < 2_000_000 && r.download_url.is_some());
        }
    }

    // Búsqueda por texto en varias consolas
    for (console, text) in [
        ("snes", "Mario"),
        ("gba", "Advance"),
        ("ps2", "Dragon"),
        ("dreamcast", "Sonic"),
    ] {
        let found = ia
            .search(&SearchQuery {
                text: text.into(),
                console: Some(console.into()),
                limit: Some(5),
                ..Default::default()
            })
            .await
            .unwrap();
        println!("[SEARCH {console} '{text}'] {} resultados", found.len());
        assert!(!found.is_empty(), "Sin resultados para '{text}' en {console}");
    }

    // 5. Ciclo completo sobre una ROM real de SNES
    let pick = small_rom.expect("Debe haber una ROM SNES pequeña");
    let rom_entry = db.with_conn(|c| upsert_remote_rom(c, &pick)).unwrap();
    let dl_path: PathBuf = tmp.path().join("downloads").join(&pick.file_name);
    let client = reqwest::Client::builder()
        .user_agent("ROMVault-E2E/0.1")
        .build()
        .unwrap();
    let bytes = download_direct_to_path(&client, pick.download_url.as_deref().unwrap(), &dl_path)
        .await
        .unwrap();
    assert!(bytes > 10_000);
    println!("[DOWNLOAD] {} ({} bytes)", pick.file_name, bytes);

    // Sincronizar DAT SNES No-Intro
    let dat_res = sync_console_dat(&db, &tmp.path().join("dats"), "snes").await;
    println!("[DAT SNES] ok={} entries={} msg={}", dat_res.success, dat_res.entries_loaded, dat_res.message);
    assert!(dat_res.success && dat_res.entries_loaded > 100);

    // Verificar hashes y organizar en ROMs/snes/{region}/
    let vr = verify_and_organize_rom(&db, &cfg, &rom_entry.id, &dl_path)
        .await
        .unwrap();
    println!("[VERIFY] verified={} final={:?} msg={}", vr.verified, vr.final_path, vr.message);
    assert!(vr.final_path.as_deref().map(|p| std::path::Path::new(p).exists()).unwrap_or(false));

    // Detección de duplicados por hash
    let dup = db
        .with_conn(|c| find_duplicate_by_hash(c, "id_ficticio", Some(&vr.sha1), None, None))
        .unwrap();
    assert!(dup.is_some(), "Debe detectar duplicado por SHA1");

    // Enriquecimiento de metadatos y caché de imagen local
    let enriched = enrich_rom_metadata(&db, &cfg, &rom_entry.id).await.unwrap();
    println!("[METADATA] box_url={:?} box_local={:?}", enriched.boxart_url, enriched.boxart_local);

    // Favorito y save states
    let fav = db.with_conn(|c| toggle_favorite(c, &rom_entry.id)).unwrap();
    assert!(fav);
    let _states = list_save_states_for_rom(vr.final_path.as_deref().unwrap());

    // Escaneo de biblioteca local (re-verifica archivos existentes)
    let scan = scan_local_library(&db, &cfg).await.unwrap();
    println!("[SCAN] found={} imported={} verified={}", scan.files_found, scan.imported, scan.verified);
    assert!(scan.files_found >= 1);

    // Limpieza de registro local
    db.with_conn(|c| clear_local_rom_file(c, &rom_entry.id)).unwrap();

    // 6. Detección de emuladores
    let emus = detect_installed_emulators();
    println!("[EMULATORS] {} presets comprobados", emus.len());
    assert!(emus.len() >= 5);
}
