use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use romvault_lib::config::AppConfig;
use romvault_lib::db::queries::{
    clear_finished_downloads, create_download_task, get_download_by_id, increment_download_retry,
    recover_orphaned_downloads, update_download_progress, upsert_remote_rom,
};
use romvault_lib::db::Database;
use romvault_lib::downloads::{execute_http_download_with_resume, looks_like_html_bytes};
use romvault_lib::emulators::playlists::{
    export_retroarch_playlists_to, import_retroarch_playlist,
};
use romvault_lib::models::RemoteRom;
use romvault_lib::sources::json_feed::JsonFeedSource;
use romvault_lib::sources::RomSource;
use romvault_lib::verify::hasher::compute_hashes;

#[test]
fn recupera_descargas_huerfanas_y_preserva_error_en_reintentos() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("test.db")).unwrap();

    let remote = RemoteRom {
        source: "archive_org".into(),
        source_id: "test".into(),
        console: "snes".into(),
        title: "Donkey Kong Country (USA).zip".into(),
        clean_title: "Donkey Kong Country".into(),
        file_name: "Donkey Kong Country (USA).zip".into(),
        file_size: 2544993,
        region: Some("USA".into()),
        language: Some("en".into()),
        year: None,
        genre: None,
        download_url: Some("https://archive.org/download/test/dkc.zip".into()),
        torrent_path: None,
        torrent_file_index: None,
        crc32: None,
        md5: None,
        sha1: None,
        boxart_url: None,
        screenshot_url: None,
    };

    let rom = db.with_conn(|c| upsert_remote_rom(c, &remote)).unwrap();
    let task = db
        .with_conn(|c| create_download_task(c, &rom, remote.download_url.as_deref().unwrap()))
        .unwrap();

    // Simular reintento: debe mantener status='downloading' y error_message
    db.with_conn(|c| {
        increment_download_retry(c, &task.id)?;
        update_download_progress(
            c,
            &task.id,
            100,
            2544993,
            0,
            None,
            "downloading",
            Some("Reintento 1/3: timeout"),
        )?;
        Ok(())
    })
    .unwrap();
    let after_retry = db.with_conn(|c| get_download_by_id(c, &task.id)).unwrap().unwrap();
    assert_eq!(after_retry.retries, 1);
    assert_eq!(after_retry.status, "downloading");
    assert_eq!(after_retry.error_message.as_deref(), Some("Reintento 1/3: timeout"));

    // Simular reinicio de app con descarga huérfana
    let recovered = db.with_conn(recover_orphaned_downloads).unwrap();
    assert_eq!(recovered, 1);
    let after_recover = db.with_conn(|c| get_download_by_id(c, &task.id)).unwrap().unwrap();
    assert_eq!(after_recover.status, "paused");
    assert!(after_recover.error_message.unwrap().contains("Reanudar"));

    // Simular error y limpieza de historial
    db.with_conn(|c| {
        update_download_progress(c, &task.id, 0, 100, 0, None, "error", Some("fallo"))
    })
    .unwrap();
    let cleared = db.with_conn(clear_finished_downloads).unwrap();
    assert_eq!(cleared, 1);

    // Validación de detección HTML anti-hotlink
    assert!(looks_like_html_bytes(b"<!DOCTYPE html><html><body>oops</body></html>"));
    assert!(looks_like_html_bytes(b"  <h1>:)</h1>"));
    assert!(!looks_like_html_bytes(b"PK\x03\x04binaryzip"));
}

#[tokio::test]
#[ignore]
async fn prueba_en_vivo_v3_descargas_y_nuevas_fuentes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("live.db")).unwrap();
    let cfg = AppConfig::default();

    let client = reqwest::Client::builder()
        .user_agent("ROMVault/0.3 (Linux; CachyOS)")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(35))
        .build()
        .unwrap();

    // 1. Descargar la URL exacta de Donkey Kong Country que estaba atascada en la DB del usuario
    let dkc_url = "https://archive.org/download/snesromsetcompleate/Donkey%20Kong%20Country%20%28USA%2C%20Europe%29%20%28Rev%202%29%20%28Virtual%20Console%2C%20Classic%20Mini%2C%20Switch%20Online%29.zip";
    let dkc_part = dir.path().join("dkc.zip.part");
    let dkc_dest = dir.path().join("dkc.zip");
    let dkc_bytes = execute_http_download_with_resume(
        &client,
        dkc_url,
        &dkc_part,
        &dkc_dest,
        Arc::new(AtomicBool::new(false)),
        |_, _, _, _| {},
    )
    .await
    .expect("DKC debe descargarse correctamente desde Archive.org");
    println!("DKC descargado: {} bytes", dkc_bytes);
    assert!(dkc_bytes > 2_000_000);
    let dkc_head = std::fs::read(&dkc_dest).unwrap();
    assert_eq!(&dkc_head[..2], b"PK", "DKC debe ser un ZIP válido");
    let hashes = compute_hashes(&dkc_dest).unwrap();
    println!("DKC hashes: crc32={} sha1={}", hashes.crc32, hashes.sha1);

    // 2. Probar FC2 JSON (fabricioanciaes/fc2json) y descarga real de fightcade.download
    let jf = JsonFeedSource::new(db.clone(), &cfg);
    let fc2_test = jf
        .test_feed("https://raw.githubusercontent.com/fabricioanciaes/fc2json/main/snes9x_roms.json")
        .await
        .expect("FC2 snes9x_roms.json debe responder");
    println!("FC2 test: {} ({} válidas)", fc2_test.format, fc2_test.valid_entries);
    assert_eq!(fc2_test.format, "Fightcade 2 JSON (FC2)");
    assert!(fc2_test.valid_entries > 100);

    let fc2_part = dir.path().join("7thsaga.zip.part");
    let fc2_dest = dir.path().join("7thsaga.zip");
    let fc2_bytes = execute_http_download_with_resume(
        &client,
        "https://fightcade.download/snes9x/7thsaga.zip",
        &fc2_part,
        &fc2_dest,
        Arc::new(AtomicBool::new(false)),
        |_, _, _, _| {},
    )
    .await
    .expect("7thsaga.zip debe descargarse desde fightcade.download");
    println!("FC2 7thsaga.zip descargado: {} bytes", fc2_bytes);
    assert!(fc2_bytes > 500_000);
    assert_eq!(&std::fs::read(&fc2_dest).unwrap()[..2], b"PK");

    // 3. Probar WebRetro JSON (gamesforsite/webretro/roms.json)
    let wr_test = jf
        .test_feed("https://raw.githubusercontent.com/gamesforsite/webretro/main/roms.json")
        .await
        .expect("WebRetro roms.json debe responder");
    println!("WebRetro test: {} ({} válidas)", wr_test.format, wr_test.valid_entries);
    assert_eq!(wr_test.format, "WebRetro JSON");
    assert!(wr_test.valid_entries > 0);

    // 4. Comprobar salud de JsonFeedSource completo
    let health = jf.health_check().await;
    println!("JsonFeed health: {} — {}", health.available, health.message);
    assert!(health.available);

    // 5. Comprobar export/import .lpl con DKC descargado
    let remote = RemoteRom {
        source: "archive_org".into(),
        source_id: "snesromsetcompleate".into(),
        console: "snes".into(),
        title: "Donkey Kong Country (USA, Europe).zip".into(),
        clean_title: "Donkey Kong Country".into(),
        file_name: "dkc.zip".into(),
        file_size: dkc_bytes as i64,
        region: Some("USA".into()),
        language: Some("en".into()),
        year: Some(1994),
        genre: None,
        download_url: Some(dkc_url.into()),
        torrent_path: None,
        torrent_file_index: None,
        crc32: Some(hashes.crc32.clone()),
        md5: Some(hashes.md5.clone()),
        sha1: Some(hashes.sha1.clone()),
        boxart_url: None,
        screenshot_url: None,
    };
    let entry = db.with_conn(|c| upsert_remote_rom(c, &remote)).unwrap();
    db.with_conn(|c| {
        Ok(c.execute(
            "UPDATE roms SET local_path = ?2, status = 'downloaded' WHERE id = ?1",
            rusqlite::params![entry.id, dkc_dest.to_string_lossy().to_string()],
        )?)
    })
    .unwrap();

    let pl_dir = dir.path().join("retroarch_playlists");
    let pl_res = export_retroarch_playlists_to(&db, &[pl_dir]).unwrap();
    assert_eq!(pl_res.total_items, 1);
    let db2 = Database::open(&dir.path().join("import.db")).unwrap();
    let imp = import_retroarch_playlist(&db2, std::path::Path::new(&pl_res.files_written[0])).unwrap();
    assert_eq!(imp, 1);
    println!("RetroArch .lpl export/import OK: {}", pl_res.files_written[0]);
}

#[tokio::test]
#[ignore]
async fn prueba_en_vivo_n64_y_reparacion_portadas() {
    use romvault_lib::metadata::libretro_thumbs::ensure_console_index;
    use romvault_lib::metadata::repair_all_boxarts;
    use romvault_lib::sources::archive_org::ArchiveOrgSource;
    use romvault_lib::sources::vimm::VimmSource;

    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("n64_live.db")).unwrap();
    let cfg = AppConfig::default();
    let client = reqwest::Client::builder()
        .user_agent("ROMVault/0.4 (Linux; CachyOS)")
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap();

    // 1. N64 en Archive.org y Vimm's Lair
    let ia = ArchiveOrgSource::new(db.clone(), &cfg);
    let ia_n64 = ia.browse_console("n64", 12).await.expect("Archive.org N64 debe responder");
    println!("Archive.org N64 ROMs: {} (ejemplo: {:?})", ia_n64.len(), ia_n64.first().map(|r| &r.clean_title));
    assert!(ia_n64.len() >= 8);

    let vimm = VimmSource::new(client.clone());
    let vimm_n64 = vimm.browse_console("n64", 8).await.expect("Vimm N64 debe responder");
    println!("Vimm N64 ROMs: {} (ejemplo: {:?})", vimm_n64.len(), vimm_n64.first().map(|r| &r.clean_title));
    assert!(!vimm_n64.is_empty());

    // 2. Índices reales Named_Boxarts para N64, Dreamcast y 3DS + verificación HTTP 200
    let n64_idx = ensure_console_index(&client, &db, "n64").await.expect("índice N64");
    let dc_idx = ensure_console_index(&client, &db, "dreamcast").await.expect("índice Dreamcast");
    let tds_idx = ensure_console_index(&client, &db, "3ds").await.expect("índice 3DS");

    let cases = [
        (&n64_idx, "007 - GoldenEye.v64", "007 - GoldenEye"),
        (&dc_idx, "D2 v1.000 (2000)(Sega)(US)(Disc 1 of 4)[!][10S].zip", "D2 v1.000"),
        (&tds_idx, "Batman - Arkham Origins Blackgate (EU).3ds", "Batman - Arkham Origins Blackgate"),
    ];
    for (idx, fname, title) in cases {
        let matched = idx.find_best_match(fname, title).expect(&format!("debe encontrar portada para {title}"));
        let (box_url, _) = idx.urls_for_name(&matched);
        let resp = client.head(&box_url).send().await.unwrap();
        println!("Portada OK [{title}] -> {matched} (HTTP {})", resp.status());
        assert!(resp.status().is_success(), "URL debe devolver HTTP 200: {box_url}");
    }

    // 3. Simular reparación sobre una copia de la DB real del usuario si existe
    let live_db_path = dirs::home_dir().unwrap().join(".local/share/romvault/romvault.db");
    if live_db_path.exists() {
        let copy_path = dir.path().join("copy_romvault.db");
        std::fs::copy(&live_db_path, &copy_path).unwrap();
        let copy_db = Database::open(&copy_path).unwrap();
        let res = repair_all_boxarts(&client, &copy_db).await.unwrap();
        println!("REPAIR SIMULATION ON REAL DB: {}", res.message);
        assert!(res.updated > 0);
    }
}
