use std::time::Duration;

use romvault_lib::config::AppConfig;
use romvault_lib::db::Database;
use romvault_lib::player::{precache_all_wasm_cores, start_player_server, PRECACHE_EJS_FILES};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn http_req(port: u16, req: &str) -> (String, usize) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).await.unwrap();
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..sep]).to_string();
    let body_len = raw.len().saturating_sub(sep + 4);
    (head, body_len)
}

#[tokio::test]
#[ignore]
async fn precachea_7_cores_wasm_y_verifica_player_real() {
    let cfg = AppConfig::load_or_create().unwrap_or_default();
    let client = reqwest::Client::builder()
        .user_agent("ROMVault/0.4 (Linux; CachyOS)")
        .timeout(Duration::from_secs(120))
        .build()
        .unwrap();

    // 1. Pre-descargar todos los archivos base + 7 cores WASM reales a ~/.local/share/romvault/ejs-cache/
    let msg = precache_all_wasm_cores(&client, &cfg)
        .await
        .expect("precache_all_wasm_cores debe completarse");
    println!("PRECACHE: {msg}");
    assert!(!msg.contains("fallaron"), "Todos los archivos WASM deben cachearse: {msg}");

    let base_data = AppConfig::expand_path(&cfg.paths.dats_dir)
        .parent()
        .unwrap()
        .join("ejs-cache");
    for rel in PRECACHE_EJS_FILES {
        let p = base_data.join(rel);
        assert!(p.exists(), "Falta archivo cacheado: {}", p.display());
    }

    // 2. Arrancar PlayerServer real con copia de la DB real
    let db_path = AppConfig::expand_path(&cfg.paths.db_path);
    let tmp = tempfile::tempdir().unwrap();
    let copy_db_path = tmp.path().join("live_copy.db");
    std::fs::copy(&db_path, &copy_db_path).unwrap();
    let db = Database::open(&copy_db_path).unwrap();

    let port = start_player_server(
        db,
        client,
        std::sync::Arc::new(std::sync::RwLock::new(cfg.clone())),
    )
    .await;
    assert!(port > 0, "PlayerServer debe arrancar en un puerto válido");

    // 3. Verificar HEAD y player HTML sobre la ROM PS1 .chd real del usuario
    let (p_head, p_len) = http_req(
        port,
        "GET /player/rom_483ae6e13b9fd432 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    println!("GET /player/rom_483ae6e13b9fd432 => {} (body {} bytes)", p_head.lines().next().unwrap_or(""), p_len);
    assert!(p_head.starts_with("HTTP/1.1 200 OK"));
    assert!(!p_head.contains("Cross-Origin-Embedder-Policy"));

    let (r_head, r_body_len) = http_req(
        port,
        "HEAD /rom/rom_483ae6e13b9fd432/bof4.chd HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    println!("HEAD /rom/rom_483ae6e13b9fd432/bof4.chd => {} (body {} bytes)", r_head.lines().next().unwrap_or(""), r_body_len);
    assert!(r_head.starts_with("HTTP/1.1 200 OK"));
    assert_eq!(r_body_len, 0, "HEAD no debe devolver cuerpo");
    assert!(r_head.contains("Content-Length: 208263460"));

    // 4. Verificar que todos los 7 cores WASM se sirven en HEAD 200 OK desde caché local
    for core in [
        "snes9x",
        "mupen64plus_next",
        "mgba",
        "gambatte",
        "desmume",
        "pcsx_rearmed",
        "mednafen_psx_hw",
    ] {
        let req = format!("HEAD /ejs/cores/{core}-wasm.data HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        let (h, bl) = http_req(port, &req).await;
        println!("HEAD /ejs/cores/{core}-wasm.data => {} (body {bl})", h.lines().next().unwrap_or(""));
        assert!(h.starts_with("HTTP/1.1 200 OK"), "Core {core} debe responder 200 OK");
        assert_eq!(bl, 0);
    }

    // 5. Verificar /media/ local si existe
    let media_file = AppConfig::expand_path(&cfg.paths.media_dir)
        .join("ps1/rom_483ae6e13b9fd432_box.png");
    if media_file.exists() {
        let (mh, _) = http_req(
            port,
            "HEAD /media/ps1/rom_483ae6e13b9fd432_box.png HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await;
        println!("HEAD /media/ps1/rom_483ae6e13b9fd432_box.png => {}", mh.lines().next().unwrap_or(""));
        assert!(mh.starts_with("HTTP/1.1 200 OK"));
    }
}
