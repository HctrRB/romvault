use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use romvault_lib::config::AppConfig;
use romvault_lib::consoles::all_consoles;
use romvault_lib::db::queries::{
    clear_local_rom_file, find_duplicate_by_hash, get_library_stats, get_recent_roms,
    toggle_favorite, upsert_remote_rom,
};
use romvault_lib::db::Database;
use romvault_lib::downloads::execute_http_download_with_resume;
use romvault_lib::emulators::emudeck::{apply_emudeck_profile_to_home, download_retroarch_cores_to};
use romvault_lib::metadata::enrich_rom_metadata;
use romvault_lib::models::SearchQuery;
use romvault_lib::sources::archive_org::ArchiveOrgSource;
use romvault_lib::sources::json_feed::JsonFeedSource;
use romvault_lib::sources::lolroms::LolRomsSource;
use romvault_lib::sources::minerva::MinervaSource;
use romvault_lib::sources::RomSource;
use romvault_lib::verify::dat::sync_console_dat;
use romvault_lib::verify::hasher::compute_hashes;
use romvault_lib::verify::organizer::{scan_local_library, verify_and_organize_rom};

/// Suite exhaustiva de TODAS las funciones de ROMVault con pruebas reales de red,
/// descarga con pausa/resume HTTP 206, DATs No-Intro/Redump, metadatos, EmuDeck y cores Libretro.
#[tokio::test]
#[ignore]
async fn prueba_total_funciones_y_emudeck() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("all_funcs.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.paths.roms_dir = tmp.path().join("Games/ROMs").to_string_lossy().to_string();
    cfg.paths.downloads_dir = tmp.path().join("downloads").to_string_lossy().to_string();
    cfg.paths.media_dir = tmp.path().join("media").to_string_lossy().to_string();
    cfg.paths.dats_dir = tmp.path().join("dats").to_string_lossy().to_string();
    cfg.ensure_dirs().unwrap();

    let client = reqwest::Client::builder()
        .user_agent("ROMVault-AllTests/0.1")
        .build()
        .unwrap();

    // 1. Todas las fuentes (Archive.org, JSON Feeds, Minerva, LoLROMs)
    let ia = ArchiveOrgSource::new(db.clone(), &cfg);
    let jf = JsonFeedSource::new(db.clone(), &cfg);
    let mv = MinervaSource::new(&cfg);
    let lr = LolRomsSource::new(&cfg);
    let (h_ia, h_jf, h_mv, h_lr) = tokio::join!(
        ia.health_check(),
        jf.health_check(),
        mv.health_check(),
        lr.health_check()
    );
    println!("[HEALTH] ia={} jf={} mv={} lr={}", h_ia.available, h_jf.available, h_mv.available, h_lr.available);
    assert!(h_ia.available && h_jf.available);

    let feed_res = jf
        .test_feed("https://raw.githubusercontent.com/shokoe/RomGoGetter/main/RomGoGetter_groups.json")
        .await
        .unwrap();
    println!("[JSON FEED] {} ({} valid)", feed_res.format, feed_res.valid_entries);
    assert!(feed_res.valid_entries > 0);

    // 2. Verificar catálogo real de las 9 consolas y recoger 3 ROMs pequeñas (snes, gba, gb)
    let mut picks = Vec::new();
    for meta in all_consoles() {
        let items = ia.browse_console(meta.id, 15).await.unwrap();
        assert!(!items.is_empty(), "Sin ROMs para {}", meta.id);
        for r in &items {
            db.with_conn(|c| upsert_remote_rom(c, r)).unwrap();
        }
        if matches!(meta.id, "snes" | "gba" | "gb") {
            if let Some(p) = items
                .into_iter()
                .find(|r| r.file_size > 10_000 && r.file_size < 16_000_000 && r.download_url.is_some())
            {
                picks.push(p);
            }
        }
    }
    assert_eq!(picks.len(), 3, "Deben seleccionarse ROMs de SNES, GBA y GB");

    // 3. Prueba de DESCARGA REAL + PAUSA + RESUME HTTP 206 (SHA1 idéntico)
    let resume_pick = &picks[0];
    let url = resume_pick.download_url.as_deref().unwrap();
    let full_dest = tmp.path().join("full_check.zip");
    let full_part = tmp.path().join("full_check.zip.part");
    let full_bytes = execute_http_download_with_resume(
        &client,
        url,
        &full_part,
        &full_dest,
        Arc::new(AtomicBool::new(false)),
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    let full_hash = compute_hashes(&full_dest).unwrap();

    // Descarga parcial simulando pausa (cortamos tras recibir primeros bytes)
    let r_dest = tmp.path().join("resumed_check.zip");
    let r_part = tmp.path().join("resumed_check.zip.part");
    let cancel_after_start = Arc::new(AtomicBool::new(false));
    let c_clone = cancel_after_start.clone();
    let _ = execute_http_download_with_resume(
        &client,
        url,
        &r_part,
        &r_dest,
        cancel_after_start,
        move |dl, _, _, _| {
            if dl > 0 {
                c_clone.store(true, Ordering::Relaxed);
            }
        },
    )
    .await;
    let partial_len = std::fs::metadata(&r_part).map(|m| m.len()).unwrap_or(0);
    println!("[RESUME] Parcial antes de reanudar: {partial_len} / {full_bytes} bytes");

    let resumed_bytes = execute_http_download_with_resume(
        &client,
        url,
        &r_part,
        &r_dest,
        Arc::new(AtomicBool::new(false)),
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    let resumed_hash = compute_hashes(&r_dest).unwrap();
    assert_eq!(resumed_bytes, full_bytes, "El tamaño tras reanudar debe coincidir");
    assert_eq!(resumed_hash.sha1, full_hash.sha1, "El SHA1 tras resume HTTP 206 debe ser idéntico");
    println!("[RESUME] OK — SHA1 idéntico: {}", resumed_hash.sha1);

    // 4. Descarga real + DAT + verificación + organización para SNES, GBA y GB
    let dats_dir = tmp.path().join("dats");
    for cid in ["snes", "gba", "gb", "gbc", "ps1"] {
        let dr = sync_console_dat(&db, &dats_dir, cid).await;
        println!("[DAT {cid}] ok={} entries={}", dr.success, dr.entries_loaded);
        assert!(dr.success && dr.entries_loaded > 50);
    }

    for p in &picks {
        let entry = db.with_conn(|c| upsert_remote_rom(c, p)).unwrap();
        let dest: PathBuf = tmp.path().join("downloads").join(&p.console).join(&p.file_name);
        let part: PathBuf = tmp.path().join("downloads").join(&p.console).join(format!("{}.part", p.file_name));
        let bytes = execute_http_download_with_resume(
            &client,
            p.download_url.as_deref().unwrap(),
            &part,
            &dest,
            Arc::new(AtomicBool::new(false)),
            |_, _, _, _| {},
        )
        .await
        .unwrap();
        let vr = verify_and_organize_rom(&db, &cfg, &entry.id, &dest).await.unwrap();
        println!(
            "[DL+VERIFY {}] {} ({} B) verified={} final={:?}",
            p.console.to_uppercase(),
            p.file_name,
            bytes,
            vr.verified,
            vr.final_path
        );
        assert!(vr.final_path.as_deref().map(|fp| std::path::Path::new(fp).exists()).unwrap_or(false));

        let dup = db
            .with_conn(|c| find_duplicate_by_hash(c, "other", Some(&vr.sha1), None, None))
            .unwrap();
        assert!(dup.is_some());

        let enr = enrich_rom_metadata(&db, &cfg, &entry.id).await.unwrap();
        println!("[META {}] box_local={:?}", p.console.to_uppercase(), enr.boxart_local);

        let fav = db.with_conn(|c| toggle_favorite(c, &entry.id)).unwrap();
        assert!(fav);
    }

    // 5. Biblioteca local, recientes, stats y limpieza
    let recents = db.with_conn(|c| get_recent_roms(c, 10)).unwrap();
    let stats = db.with_conn(get_library_stats).unwrap();
    println!("[STATS] indexed={} local={} verified={} favs={} dats={}", stats.total_indexed, stats.local_count, stats.verified_count, stats.favorites_count, stats.dat_entries_count);
    assert!(recents.len() >= 3 && stats.local_count >= 3 && stats.favorites_count >= 3);
    let scan = scan_local_library(&db, &cfg).await.unwrap();
    assert!(scan.files_found >= 3);

    // 6. Búsqueda por texto + región
    let found = ia
        .search(&SearchQuery {
            text: "Mario".into(),
            console: Some("snes".into()),
            region: Some("USA".into()),
            limit: Some(5),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(!found.is_empty());

    // 7. Perfil óptimo EmuDeck en home temporal
    let emu_res = apply_emudeck_profile_to_home(tmp.path(), &mut cfg, false).unwrap();
    println!("[EMUDECK] {}", emu_res.message);
    assert_eq!(emu_res.emulators_configured, 9);

    // 8. Descarga real de los 6 cores oficiales de Libretro y verificación ELF
    let core_dir = tmp.path().join("cores");
    let core_res = download_retroarch_cores_to(&[core_dir.clone()]).await.unwrap();
    println!("[CORES] {} | failed={:?}", core_res.message, core_res.failed);
    assert_eq!(core_res.downloaded.len(), 6, "Todos los cores de Libretro deben descargarse");
    for cfile in &core_res.downloaded {
        let data = std::fs::read(core_dir.join(cfile)).unwrap();
        assert!(data.starts_with(b"\x7fELF"), "Core {cfile} debe ser un binario ELF válido");
    }

    // Limpieza final de registro local
    let first_id = db.with_conn(|c| upsert_remote_rom(c, &picks[0])).unwrap().id;
    db.with_conn(|c| clear_local_rom_file(c, &first_id)).unwrap();
}
