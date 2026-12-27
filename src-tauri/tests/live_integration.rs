use std::path::PathBuf;

use romvault_lib::config::AppConfig;
use romvault_lib::consoles::all_consoles;
use romvault_lib::db::Database;
use romvault_lib::downloads::download_direct_to_path;
use romvault_lib::metadata::libretro_thumbs::find_working_boxart;
use romvault_lib::sources::archive_org::ArchiveOrgSource;
use romvault_lib::sources::RomSource;
use romvault_lib::verify::dat::sync_console_dat;
use romvault_lib::verify::hasher::compute_hashes;

/// Prueba de integración en vivo contra Archive.org para las 9 consolas,
/// descarga real de una ROM pequeña, cálculo de hashes, descarga DAT y portada Libretro.
/// Ejecutar con: `cargo test --test live_integration -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_archive_org_y_verificacion_completa() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("test.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.paths.dats_dir = tmp.path().join("dats").to_string_lossy().to_string();

    let ia = ArchiveOrgSource::new(db.clone(), &cfg);
    let mut small_gb_url: Option<(String, String)> = None;

    for meta in all_consoles() {
        let items = ia.browse_console(meta.id, 10).await.unwrap();
        println!(
            "[{}] {} ROMs encontradas (ej: {:?})",
            meta.id.to_uppercase(),
            items.len(),
            items.first().map(|r| r.clean_title.as_str())
        );
        assert!(
            !items.is_empty(),
            "Archive.org no devolvió resultados para {}",
            meta.id
        );

        if meta.id == "gb" || meta.id == "gbc" || meta.id == "snes" {
            if small_gb_url.is_none() {
                if let Some(pick) = items
                    .iter()
                    .find(|r| r.file_size > 10_000 && r.file_size < 2_000_000 && r.download_url.is_some())
                {
                    small_gb_url = Some((
                        pick.file_name.clone(),
                        pick.download_url.clone().unwrap(),
                    ));
                }
            }
        }
    }

    // Descargar una ROM pequeña real y calcular hashes CRC32/MD5/SHA1
    let (fname, url) = small_gb_url.expect("Debe existir una ROM pequeña para prueba de descarga");
    let client = reqwest::Client::builder()
        .user_agent("ROMVault-Test/0.1")
        .build()
        .unwrap();
    let dest: PathBuf = tmp.path().join(&fname);
    let downloaded = download_direct_to_path(&client, &url, &dest).await.unwrap();
    assert!(downloaded > 10_000, "Descarga demasiado pequeña");
    let hashes = compute_hashes(&dest).unwrap();
    println!(
        "Descarga real OK: {} ({} B) | CRC32={} | MD5={} | SHA1={}",
        fname, downloaded, hashes.crc32, hashes.md5, hashes.sha1
    );

    // Sincronizar un DAT real (SNES No-Intro / Libretro fallback)
    let dat_res = sync_console_dat(&db, &tmp.path().join("dats"), "snes").await;
    println!(
        "DAT SNES: success={} entries={} url={} msg={}",
        dat_res.success, dat_res.entries_loaded, dat_res.source_url, dat_res.message
    );
    assert!(dat_res.success && dat_res.entries_loaded > 100);

    // Verificar portada gratuita en libretro-thumbnails
    let (box_url, snap_url) = find_working_boxart(
        &client,
        "snes",
        "Super Mario World (USA)",
        "Super Mario World",
    )
    .await;
    println!("Boxart Libretro SNES: box={:?} snap={:?}", box_url, snap_url);
    assert!(box_url.is_some());
}
