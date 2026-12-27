use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use romvault_lib::config::AppConfig;
use romvault_lib::db::queries::{upsert_remote_rom, upsert_remote_roms_batch};
use romvault_lib::db::Database;
use romvault_lib::downloads::execute_http_download_with_resume_and_referer;
use romvault_lib::models::SearchQuery;
use romvault_lib::player::start_player_server;
use romvault_lib::sources::archive_org::{new_memory_cache, ArchiveOrgSource};
use romvault_lib::sources::vimm::VimmSource;
use romvault_lib::sources::wowroms::WowRomsSource;
use romvault_lib::sources::RomSource;

#[tokio::test]
#[ignore]
async fn prueba_v2_vimm_wowroms_player_y_velocidad() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("v2.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.paths.dats_dir = tmp.path().join("dats").to_string_lossy().to_string();
    let client = reqwest::Client::builder()
        .user_agent("ROMVault/0.2 (Linux; CachyOS)")
        .pool_max_idle_per_host(8)
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap();

    // 1. Vimm's Lair: búsqueda real + descarga real ZIP con Referer
    let vimm = VimmSource::new(client.clone());
    let vh = vimm.health_check().await;
    println!("[VIMM HEALTH] ok={} ({} ms) {}", vh.available, vh.latency_ms.unwrap_or(0), vh.message);
    assert!(vh.available);
    let v_hits = vimm
        .search(&SearchQuery {
            text: "Chrono".into(),
            console: Some("snes".into()),
            limit: Some(5),
            ..Default::default()
        })
        .await
        .unwrap();
    println!("[VIMM SEARCH] {} resultados | ej: {:?}", v_hits.len(), v_hits.first().map(|r| &r.clean_title));
    assert!(!v_hits.is_empty());

    let vid = v_hits[0]
        .download_url
        .as_deref()
        .unwrap()
        .strip_prefix("vimm://vault/")
        .unwrap();
    let (dl_url, ref_url) = VimmSource::resolve_download(&client, vid).await.unwrap();
    let v_dest = tmp.path().join("vimm_chrono.zip");
    let v_part = tmp.path().join("vimm_chrono.zip.part");
    let bytes = execute_http_download_with_resume_and_referer(
        &client,
        &dl_url,
        Some(&ref_url),
        &v_part,
        &v_dest,
        Arc::new(AtomicBool::new(false)),
        |_, _, _, _| {},
    )
    .await
    .unwrap();
    let magic = std::fs::read(&v_dest).unwrap();
    assert!(bytes > 100_000 && &magic[..4] == b"PK\x03\x04", "Vimm ZIP debe ser válido");
    println!("[VIMM DOWNLOAD] OK {} bytes (magic=PK\\x03\\x04)", bytes);

    // 2. WowROMs: búsqueda real en SNES y GBA
    let wow = WowRomsSource::new(client.clone());
    let wh = wow.health_check().await;
    println!("[WOWROMS HEALTH] ok={} ({} ms) {}", wh.available, wh.latency_ms.unwrap_or(0), wh.message);
    assert!(wh.available);
    let w_hits = wow
        .search(&SearchQuery {
            text: "mario".into(),
            console: Some("snes".into()),
            limit: Some(8),
            ..Default::default()
        })
        .await
        .unwrap();
    println!(
        "[WOWROMS SEARCH] {} resultados | ej: {:?} | cover: {:?}",
        w_hits.len(),
        w_hits.first().map(|r| &r.clean_title),
        w_hits.first().and_then(|r| r.boxart_url.as_deref())
    );
    assert!(!w_hits.is_empty());

    // 3. Guardar ROM local y probar servidor integrado EmulatorJS WASM
    let mut entry = db.with_conn(|c| upsert_remote_rom(c, &v_hits[0])).unwrap();
    entry.local_path = Some(v_dest.to_string_lossy().to_string());
    db.with_conn(|c| {
        c.execute(
            "UPDATE roms SET local_path = ?2, status = 'downloaded' WHERE id = ?1",
            rusqlite::params![entry.id, v_dest.to_string_lossy().to_string()],
        )?;
        Ok(())
    })
    .unwrap();

    let port = start_player_server(
        db.clone(),
        client.clone(),
        std::sync::Arc::new(std::sync::RwLock::new(cfg.clone())),
    )
    .await;
    assert!(port > 0);
    let player_resp = client
        .get(format!("http://127.0.0.1:{port}/player/{}", entry.id))
        .send()
        .await
        .unwrap();
    assert_eq!(player_resp.status().as_u16(), 200);
    assert_eq!(
        player_resp.headers().get("cross-origin-opener-policy").and_then(|v| v.to_str().ok()),
        Some("same-origin")
    );
    assert_eq!(
        player_resp.headers().get("cross-origin-embedder-policy").and_then(|v| v.to_str().ok()),
        Some("require-corp")
    );
    let html = player_resp.text().await.unwrap();
    assert!(html.contains("window.EJS_core = 'snes9x'"));

    // Streaming Range de la ROM
    let rom_resp = client
        .get(format!("http://127.0.0.1:{port}/rom/{}", entry.id))
        .header("Range", "bytes=0-15")
        .send()
        .await
        .unwrap();
    assert_eq!(rom_resp.status().as_u16(), 206);
    assert_eq!(rom_resp.bytes().await.unwrap().len(), 16);

    // Caché local de EmulatorJS loader.js
    let ejs_resp = client
        .get(format!("http://127.0.0.1:{port}/ejs/loader.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(ejs_resp.status().as_u16(), 200);
    assert!(tmp.path().join("ejs-cache/loader.js").exists(), "loader.js debe cachearse offline");

    // Save state POST + GET
    let save_bytes = b"ROMVAULT_FAKE_STATE_PAYLOAD".to_vec();
    let post_st = client
        .post(format!("http://127.0.0.1:{port}/state/{}", entry.id))
        .body(save_bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(post_st.status().as_u16(), 200);
    let got_st = client
        .get(format!("http://127.0.0.1:{port}/state/{}", entry.id))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(got_st.as_ref(), save_bytes.as_slice());
    println!("[PLAYER SERVER] OK puerto={port} (COOP/COEP + Range 206 + ejs-cache + save state)");

    // 4. Velocidad de caché en memoria (<50ms) + inserción por lotes
    let mem_cache = new_memory_cache();
    let ia = ArchiveOrgSource::with_shared(client.clone(), db.clone(), &cfg, mem_cache);
    let _warm = ia.browse_console("snes", 16).await.unwrap();
    let t0 = Instant::now();
    let fast_hits = ia
        .search(&SearchQuery {
            text: "Mario".into(),
            console: Some("snes".into()),
            limit: Some(10),
            ..Default::default()
        })
        .await
        .unwrap();
    let elapsed_ms = t0.elapsed().as_millis();
    println!("[CACHE SPEED] {} resultados SNES 'Mario' en {} ms", fast_hits.len(), elapsed_ms);
    assert!(!fast_hits.is_empty());
    assert!(elapsed_ms < 50, "La búsqueda en memoria debe tardar <50ms");

    let inserted = db
        .with_conn_mut(|c| upsert_remote_roms_batch(c, &fast_hits))
        .unwrap();
    assert_eq!(inserted.len(), fast_hits.len());
}
