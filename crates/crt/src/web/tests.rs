use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use crt_core::{Catalog, Point, Survivor};
use serde_json::{json, Value};

use super::{
    http::{self, Asset, StaticRoots, DEFAULT_TILESET, TILESETS},
    serve_on,
    ws::{self, Frame, ReadError, MAX_PAYLOAD},
    WebConfig,
};
use crate::{
    checkpoint::{Autosave, Slot},
    client::slots::Storage,
    controls::Session,
    mission::{CampaignRules, Start},
    translate::Languages,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-web-test-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn masked_frame(fin: bool, opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push((if fin { 0x80 } else { 0x00 }) | (opcode & 0x0f));
    let len = payload.len();
    if len <= 125 {
        out.push(0x80 | len as u8);
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, &byte) in payload.iter().enumerate() {
        out.push(byte ^ mask[i & 3]);
    }
    out
}

fn read_server_frame(reader: &mut impl Read) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(head[0] & 0x80, 0x80, "expected FIN");
    assert_eq!(head[1] & 0x80, 0, "server frames must be unmasked");
    let opcode = head[0] & 0x0f;
    let len7 = head[1] & 0x7f;
    let len = match len7 {
        0..=125 => usize::from(len7),
        126 => {
            let mut ext = [0u8; 2];
            reader.read_exact(&mut ext).unwrap();
            usize::from(u16::from_be_bytes(ext))
        }
        _ => {
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext).unwrap();
            usize::try_from(u64::from_be_bytes(ext)).unwrap()
        }
    };
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).unwrap();
    (opcode, payload)
}

fn read_http_response(stream: &mut TcpStream) -> (String, String, Vec<u8>) {
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    let mut headers = String::new();
    let mut content_len = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().ok();
            }
        }
        headers.push_str(&line);
    }
    let mut body = Vec::new();
    if let Some(len) = content_len {
        body.resize(len, 0);
        reader.read_exact(&mut body).unwrap();
    } else {
        reader.read_to_end(&mut body).unwrap();
    }
    (status, headers, body)
}

fn http_request(addr: std::net::SocketAddr, raw: &str) -> (String, String, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(raw.as_bytes()).unwrap();
    stream.flush().unwrap();
    read_http_response(&mut stream)
}

struct WsClient {
    stream: TcpStream,
}

impl WsClient {
    fn connect(addr: std::net::SocketAddr, path_and_query: &str) -> Result<Self, String> {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let req = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: http://{addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut buf).unwrap();
            head.push(buf[0]);
            assert!(head.len() < 4096);
        }
        let text = String::from_utf8(head).unwrap();
        if !text.starts_with("HTTP/1.1 101 ") {
            return Err(text);
        }
        assert!(text.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));
        Ok(Self { stream })
    }

    fn send_json(&mut self, value: &Value) {
        let payload = serde_json::to_vec(value).unwrap();
        let frame = masked_frame(true, 0x01, &payload, [0x37, 0xfa, 0x21, 0x3d]);
        self.stream.write_all(&frame).unwrap();
        self.stream.flush().unwrap();
    }

    fn send_ping(&mut self, payload: &[u8]) {
        let frame = masked_frame(true, 0x09, payload, [0x11, 0x22, 0x33, 0x44]);
        self.stream.write_all(&frame).unwrap();
        self.stream.flush().unwrap();
    }

    fn send_close(&mut self) {
        let frame = masked_frame(true, 0x08, &1000u16.to_be_bytes(), [0x55, 0x66, 0x77, 0x88]);
        let _ = self.stream.write_all(&frame);
        let _ = self.stream.flush();
    }

    fn recv_json(&mut self) -> Value {
        let (opcode, payload) = read_server_frame(&mut self.stream);
        assert_eq!(opcode, 0x01, "expected text frame, got opcode {opcode}");
        serde_json::from_slice(&payload).unwrap()
    }

    fn recv_raw(&mut self) -> (u8, Vec<u8>) {
        read_server_frame(&mut self.stream)
    }
}

struct DropShutdown(Arc<AtomicBool>);

impl Drop for DropShutdown {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn new_campaign() -> (
    &'static Catalog,
    &'static crt_core::MapLibrary,
    Session<'static>,
) {
    let (data, maps) = crate::client::tests::checkout();
    let session = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    (data, maps, session)
}

fn assert_no_path_leak(value: &Value, secrets: &[&str]) {
    let text = value.to_string();
    for secret in secrets {
        assert!(!secret.is_empty());
        assert!(!text.contains(secret), "leaked {secret:?} in {text}");
    }
}

fn wait_for_file(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if path.is_file() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    path.is_file()
}

/// Checks RFC 6455 SHA-1, Base64, accept-key calculation, and HTTP upgrade
/// header validation including same-origin enforcement.
#[test]
fn ws_handshake_vectors_and_upgrade_checks() {
    let abc = ws::sha1(b"abc");
    let abc_hex: String = abc.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(abc_hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(ws::base64_encode(b""), "");
    assert_eq!(ws::base64_encode(b"f"), "Zg==");
    assert_eq!(ws::base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(
        ws::accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );

    let parse = |raw: &str| {
        let mut reader = BufReader::new(raw.as_bytes());
        http::parse_request(&mut reader).unwrap().unwrap()
    };
    let good = parse(
        "GET /ws?role=player HTTP/1.1\r\n\
         Host: 127.0.0.1:8080\r\n\
         Origin: http://127.0.0.1:8080\r\n\
         Upgrade: websocket\r\n\
         Connection: keep-alive, Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n",
    );
    assert_eq!(
        ws::validate_upgrade(&good).unwrap(),
        "dGhlIHNhbXBsZSBub25jZQ=="
    );

    let bad_origin = parse(
        "GET /ws HTTP/1.1\r\n\
         Host: 127.0.0.1:8080\r\n\
         Origin: http://evil.example\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n",
    );
    assert_eq!(ws::validate_upgrade(&bad_origin).unwrap_err().0, 403);

    let bad_version = parse(
        "GET /ws HTTP/1.1\r\n\
         Host: 127.0.0.1:8080\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 12\r\n\r\n",
    );
    assert_eq!(ws::validate_upgrade(&bad_version).unwrap_err().0, 400);
}

/// Checks masked/fragmented client decoding, payload caps, protocol errors,
/// and >64 KiB unmasked server frame round-tripping.
#[test]
fn ws_frame_codec_enforces_rfc6455_and_limits() {
    // Fragmented text with interleaved ping.
    let mut wire = Vec::new();
    wire.extend(masked_frame(false, 0x01, b"hel", [1, 2, 3, 4]));
    wire.extend(masked_frame(true, 0x09, b"ok", [5, 6, 7, 8]));
    wire.extend(masked_frame(true, 0x00, b"lo", [9, 10, 11, 12]));
    let mut cursor = &wire[..];
    let mut pending = None;
    assert_eq!(
        ws::read_frame(&mut cursor, &mut pending).unwrap(),
        Frame::Ping(b"ok".to_vec())
    );
    assert_eq!(
        ws::read_frame(&mut cursor, &mut pending).unwrap(),
        Frame::Text("hello".into())
    );
    assert!(matches!(
        ws::read_frame(&mut cursor, &mut pending),
        Err(ReadError::Eof)
    ));

    // Unmasked client frame must be rejected.
    let unmasked = [0x81u8, 0x01, b'a'];
    assert!(matches!(
        ws::read_frame(&mut &unmasked[..], &mut None),
        Err(ReadError::Protocol)
    ));

    // Oversized client payload (> 64 KiB) must be rejected before allocation.
    let mut too_big = vec![0x81u8, 0x80 | 127];
    too_big.extend_from_slice(&((MAX_PAYLOAD as u64 + 1).to_be_bytes()));
    assert!(matches!(
        ws::read_frame(&mut &too_big[..], &mut None),
        Err(ReadError::TooLarge)
    ));

    // Invalid UTF-8 rejected.
    let bad_utf8 = masked_frame(true, 0x01, &[0xff, 0xfe], [1, 1, 1, 1]);
    assert!(matches!(
        ws::read_frame(&mut &bad_utf8[..], &mut None),
        Err(ReadError::InvalidUtf8)
    ));

    // Outgoing snapshot frame > 64 KiB encodes and decodes intact.
    let big_text = "x".repeat(MAX_PAYLOAD + 1024);
    let mut out = Vec::new();
    ws::write_text(&mut out, &big_text).unwrap();
    let (opcode, payload) = read_server_frame(&mut &out[..]);
    assert_eq!(opcode, 0x01);
    assert_eq!(payload, big_text.as_bytes());
}

/// Checks HTTP allowlist, MIME types, literal `+` handling, and rejection of
/// traversal, bad tilesets, and symlinks escaping their root.
#[test]
fn http_rejects_traversal_bad_tilesets_and_symlink_escapes() {
    let dir = TempDir::new("http");
    let web = dir.path().join("web");
    let gfx = dir.path().join("gfx");
    let sound = dir.path().join("sound");
    let outside = dir.path().join("secret.txt");
    fs::create_dir_all(web.join("assets")).unwrap();
    fs::create_dir_all(gfx.join(DEFAULT_TILESET)).unwrap();
    fs::create_dir_all(gfx.join("UltimateCataclysm")).unwrap();
    fs::create_dir_all(gfx.join("EvilPack")).unwrap();
    fs::create_dir_all(sound.join("Basic")).unwrap();
    fs::write(web.join("index.html"), "<!doctype html>").unwrap();
    fs::write(web.join("app.js"), "export {}").unwrap();
    fs::write(web.join("mod.mjs"), "export {}").unwrap();
    fs::write(web.join("style.css"), "body{}").unwrap();
    fs::write(gfx.join(DEFAULT_TILESET).join("tile_config.json"), "{}").unwrap();
    fs::write(gfx.join("UltimateCataclysm").join("other.json"), "{}").unwrap();
    fs::write(gfx.join("EvilPack").join("bad.json"), "{}").unwrap();
    fs::write(sound.join("Basic").join("click.ogg"), "ogg").unwrap();
    fs::write(sound.join("Basic").join("ding.wav"), "wav").unwrap();
    fs::write(sound.join("Basic").join("readme.txt"), "hi").unwrap();
    fs::write(&outside, "top-secret").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside, web.join("escape.txt")).unwrap();
        symlink(&outside, gfx.join(DEFAULT_TILESET).join("escape.png")).unwrap();
        symlink(
            gfx.join("UltimateCataclysm").join("other.json"),
            gfx.join(DEFAULT_TILESET).join("cross_pack.json"),
        )
        .unwrap();
        symlink(&outside, sound.join("Basic").join("escape.ogg")).unwrap();
    }

    let roots = StaticRoots::new(Some(&web), Some(&gfx), Some(&sound));
    let expect_mime = |path: &str, expected: &str| match http::resolve(&roots, path) {
        Asset::File { mime, .. } => assert_eq!(mime, expected, "{path}"),
        other => panic!("{path}: {other:?}"),
    };
    let expect_err = |path: &str, expected: u16| match http::resolve(&roots, path) {
        Asset::Error(code, _) => assert_eq!(code, expected, "{path}"),
        other => panic!("{path}: {other:?}"),
    };

    expect_mime("/", "text/html; charset=utf-8");
    expect_mime("/app.js", "text/javascript; charset=utf-8");
    expect_mime("/mod.mjs", "text/javascript; charset=utf-8");
    expect_mime("/style.css", "text/css; charset=utf-8");
    expect_mime(
        "/gfx/MSX++UnDeadPeopleEdition/tile_config.json",
        "application/json; charset=utf-8",
    );
    expect_mime(
        "/gfx/MSX%2B%2BUnDeadPeopleEdition/tile_config.json",
        "application/json; charset=utf-8",
    );
    expect_mime("/sound/Basic/click.ogg", "audio/ogg");
    expect_mime("/sound/Basic/ding.wav", "audio/wav");
    expect_mime("/sound/Basic/readme.txt", "text/plain; charset=utf-8");

    expect_err("/../secret.txt", 403);
    expect_err("/%2e%2e/secret.txt", 403);
    expect_err("/gfx/EvilPack/bad.json", 403);
    expect_err("/gfx/MSX++UnDeadPeopleEdition/../../secret.txt", 403);
    expect_err(
        "/gfx/MSX++UnDeadPeopleEdition/%2e%2e/UltimateCataclysm/other.json",
        403,
    );
    expect_err("/gfx/MSX++UnDeadPeopleEdition/missing.png", 404);
    expect_err("/gfx", 403);
    expect_err("/sound", 403);
    expect_err("/sound/Basic/../secret.txt", 403);
    expect_err("/foo\\bar", 403);
    expect_err("/foo%00bar", 400);
    expect_err("/missing.js", 404);
    expect_err("/assets", 403);

    #[cfg(unix)]
    {
        expect_err("/escape.txt", 403);
        expect_err("/gfx/MSX++UnDeadPeopleEdition/escape.png", 403);
        expect_err("/gfx/MSX++UnDeadPeopleEdition/cross_pack.json", 403);
        expect_err("/sound/Basic/escape.ogg", 403);
    }
}

/// Checks that all 9 allowlisted BN tilesets exist on disk and that the real
/// `MSX++UnDeadPeopleEdition` `tile_config.json` and PNG sheets serve cleanly.
#[test]
fn serves_real_msx_undead_people_tileset_and_all_allowlisted_packs() {
    let root = repo_root();
    let gfx = root.join("gfx");
    for pack in TILESETS {
        assert!(gfx.join(pack).join("tile_config.json").is_file(), "{pack}");
    }
    #[cfg(feature = "graphics")]
    assert_eq!(TILESETS, crate::graphics::TILESETS);

    let roots = StaticRoots::new(None, Some(&gfx), None);
    let config_path = format!("/gfx/{DEFAULT_TILESET}/tile_config.json");
    let Asset::File { path, mime, .. } = http::resolve(&roots, &config_path) else {
        panic!("expected MSX++UnDeadPeopleEdition tile_config.json");
    };
    assert_eq!(mime, "application/json; charset=utf-8");
    let cfg: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let sheet = cfg["tiles-new"][0]["file"].as_str().unwrap();
    let sheet_url = format!("/gfx/{DEFAULT_TILESET}/{sheet}");
    let Asset::File {
        path: png, mime, ..
    } = http::resolve(&roots, &sheet_url)
    else {
        panic!("expected PNG sheet {sheet_url}");
    };
    assert_eq!(mime, "image/png");
    let bytes = fs::read(png).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
}

/// Exercises the live loopback server end-to-end: HTTP tileset & traversal
/// responses, single-player ownership (409), watcher broadcast & refusal,
/// per-viewer language, visibility-checked `inspect`, `Restart`/`Answer` modal,
/// no path/detail leaks, Ping/Pong, disconnect save flush, and `Quit` shutdown.
#[test]
fn live_loopback_ws_player_watcher_inspect_restart_and_saves() {
    let dir = TempDir::new("live");
    let manual_path = dir.path().join("manual.save");
    let auto_path = dir.path().join("auto.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps, mut game) = new_campaign();
    let player_start = game.mission.world.player();
    let hidden_pos = (0..game.mission.world.map().height())
        .flat_map(|y| (0..game.mission.world.map().width()).map(move |x| Point { x, y }))
        .find(|&at| {
            game.mission.world.senses_enabled()
                && !game.mission.world.can_see(at)
                && game.mission.world.remembered(at).is_none()
        })
        .or_else(|| {
            Some(Point {
                x: player_start.x.saturating_add(40),
                y: player_start.y.saturating_add(40),
            })
        })
        .unwrap();

    let manual = Slot {
        path: &manual_path,
        data_dir: &data_dir,
        data,
    };
    let mut autosave = Autosave::new(&manual, Some(&auto_path), None, &game).unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let config = WebConfig {
        roots: StaticRoots::from_data_dir(&data_dir),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: true,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let secret_dir = dir.path().to_str().unwrap();
    let secrets = [secret_dir, "manual.save", "auto.save"];

    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            serve_on(listener, &mut game, config, &mut storage, server_shutdown).unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        // HTTP static serving + traversal rejection + method check.
        let (status, headers, body) = http_request(
            addr,
            "GET /gfx/MSX++UnDeadPeopleEdition/tile_config.json HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );
        assert!(status.starts_with("HTTP/1.1 200 "), "{status}");
        assert!(headers.to_ascii_lowercase().contains("application/json"));
        let _: Value = serde_json::from_slice(&body).unwrap();

        let (status, _, body) = http_request(
            addr,
            "GET /gfx/MSX++UnDeadPeopleEdition/../../Cargo.toml HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );
        assert!(status.starts_with("HTTP/1.1 403 "), "{status}");
        assert!(!String::from_utf8_lossy(&body).contains(secret_dir));

        let (status, _, _) = http_request(addr, "POST / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(status.starts_with("HTTP/1.1 405 "), "{status}");

        // Player connects and gets welcome envelope.
        let mut player = WsClient::connect(addr, "/ws?role=player").unwrap();
        let welcome = player.recv_json();
        assert_eq!(welcome["type"], "welcome");
        assert_eq!(welcome["role"], "player");
        assert_eq!(welcome["default_tileset"], DEFAULT_TILESET);
        assert_eq!(welcome["tilesets"], json!(TILESETS));
        assert_no_path_leak(&welcome, &secrets);
        let start_action = welcome["snapshot"]["action"].as_u64().unwrap();

        // Second player is rejected with 409 Conflict.
        let err = WsClient::connect(addr, "/ws?role=player").err().unwrap();
        assert!(err.starts_with("HTTP/1.1 409 "), "{err}");

        // Two watchers connect concurrently.
        let mut watch1 = WsClient::connect(addr, "/ws?role=watch").unwrap();
        let mut watch2 = WsClient::connect(addr, "/ws?role=watch").unwrap();
        assert_eq!(watch1.recv_json()["role"], "watch");
        assert_eq!(watch2.recv_json()["role"], "watch");

        // Watcher command is refused without touching game state.
        watch1.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        let refused = watch1.recv_json();
        assert_eq!(refused["type"], "refused");
        assert_eq!(refused["code"], "not_now");
        assert_eq!(refused["snapshot"]["action"], start_action);
        assert_no_path_leak(&refused, &secrets);

        // Player wait command broadcasts to player and both watchers.
        player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        let p_msg = player.recv_json();
        let w1_msg = watch1.recv_json();
        let w2_msg = watch2.recv_json();
        assert_eq!(p_msg["type"], "snapshot");
        assert_eq!(p_msg["reply"], "done");
        assert_eq!(w1_msg["type"], "snapshot");
        assert_eq!(w2_msg["type"], "snapshot");
        let after_wait = p_msg["snapshot"]["action"].as_u64().unwrap();
        assert!(after_wait > start_action);
        assert_eq!(w1_msg["snapshot"]["action"], after_wait);
        assert_eq!(w2_msg["snapshot"]["action"], after_wait);
        assert_no_path_leak(&p_msg, &secrets);

        // Language switch is per-connection.
        player.send_json(&json!({"type": "language", "language": "en"}));
        let p_en = player.recv_json();
        assert_eq!(p_en["snapshot"]["language"], "en");
        watch1.send_json(&json!({"type": "language", "language": "ko"}));
        let w_ko = watch1.recv_json();
        assert_eq!(w_ko["snapshot"]["language"], "ko");

        // Inspect obeys visibility and leaks nothing.
        player.send_json(&json!({"type": "inspect", "x": hidden_pos.x, "y": hidden_pos.y}));
        let hidden_inspect = player.recv_json();
        assert_eq!(hidden_inspect["type"], "inspect");
        assert_no_path_leak(&hidden_inspect, &secrets);
        if hidden_pos.x < 1000 {
            let text = hidden_inspect["text"].as_str().unwrap();
            assert!(
                text == "Out of sight" || text.is_empty() || text.starts_with("Remembered terrain"),
                "unexpected hidden inspect: {text:?}"
            );
        }
        player.send_json(&json!({"type": "inspect", "x": player_start.x, "y": player_start.y}));
        let visible_inspect = player.recv_json();
        assert_eq!(visible_inspect["type"], "inspect");
        assert!(!visible_inspect["text"].as_str().unwrap().is_empty());

        // Refused raw 'r' leaks only code.
        player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "r"}}));
        let r_refused = player.recv_json();
        assert_eq!(r_refused["type"], "refused");
        assert_eq!(r_refused["code"], "not_now");
        assert!(r_refused.get("detail").is_none());
        let _ = watch1.recv_json();
        let _ = watch2.recv_json();

        // Ping/Pong works.
        player.send_ping(b"ping!");
        let (op, pong) = player.recv_raw();
        assert_eq!(op, 0x0a);
        assert_eq!(pong, b"ping!");

        // Restart opens modal question; No cancels; Yes restarts.
        player.send_json(&json!({"type": "command", "command": {"cmd": "restart"}}));
        let q_msg = player.recv_json();
        assert_eq!(q_msg["snapshot"]["question"]["id"], "restart");
        assert_eq!(watch1.recv_json()["snapshot"]["question"]["id"], "restart");
        assert_eq!(watch2.recv_json()["snapshot"]["question"]["id"], "restart");

        player.send_json(&json!({"type": "command", "command": {"cmd": "answer", "yes": false}}));
        let no_msg = player.recv_json();
        assert!(no_msg["snapshot"].get("question").is_none());
        assert!(watch1.recv_json()["snapshot"].get("question").is_none());
        assert!(watch2.recv_json()["snapshot"].get("question").is_none());

        player.send_json(&json!({"type": "command", "command": {"cmd": "restart"}}));
        let _ = player.recv_json();
        let _ = watch1.recv_json();
        let _ = watch2.recv_json();
        player.send_json(&json!({"type": "command", "command": {"cmd": "answer", "yes": true}}));
        let yes_msg = player.recv_json();
        assert!(yes_msg["snapshot"].get("question").is_none());
        assert!(yes_msg["snapshot"]["action"].as_u64().unwrap() >= after_wait);
        assert_eq!(
            yes_msg["snapshot"]["hud"]["clock"],
            welcome["snapshot"]["hud"]["clock"]
        );
        assert_eq!(
            yes_msg["snapshot"]["scene"]["player"]["at"],
            welcome["snapshot"]["scene"]["player"]["at"]
        );
        let _ = watch1.recv_json();
        let _ = watch2.recv_json();

        // Player disconnect flushes saves and frees the player slot.
        player.send_close();
        drop(player);
        assert!(wait_for_file(&manual_path));
        assert!(wait_for_file(&auto_path));

        // Reconnect as player and quit cleanly.
        let mut player2 = WsClient::connect(addr, "/ws?role=player").unwrap();
        assert_eq!(player2.recv_json()["role"], "player");
        player2.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let quit_p = player2.recv_json();
        let quit_w1 = watch1.recv_json();
        let quit_w2 = watch2.recv_json();
        assert_eq!(quit_p["reply"], "quit");
        assert_eq!(quit_w1["reply"], "quit");
        assert_eq!(quit_w2["reply"], "quit");

        server.join().unwrap();
    });
}

/// Checks that an unseen monster or item behind thick smoke is absent from
/// both the WebSocket `welcome` snapshot JSON and `inspect` responses.
#[test]
fn ws_snapshot_and_inspect_hide_unseen_objects() {
    let dir = TempDir::new("hidden");
    let manual_path = dir.path().join("manual.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps, mut game) = new_campaign();
    let player_at = game.mission.world.player();
    let hidden_at = (0..game.mission.world.map().height())
        .flat_map(|y| (0..game.mission.world.map().width()).map(move |x| Point { x, y }))
        .find(|&at| at != player_at && at.x.abs_diff(player_at.x) == 2 && at.y == player_at.y)
        .expect("tile two steps east");
    for offset in [
        (-1i32, -1i32),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ] {
        let at = Point {
            x: (i32::from(player_at.x) + offset.0) as u16,
            y: (i32::from(player_at.y) + offset.1) as u16,
        };
        if game.mission.world.map().at(at).is_some() {
            game.mission
                .world
                .add_field(at, crt_core::FieldKind::Smoke, 3)
                .unwrap();
        }
    }
    game.mission
        .world
        .spawn_monster(hidden_at, "mon_zombie")
        .unwrap();
    assert!(
        !game.mission.world.can_see(hidden_at),
        "smoke must block sight to hidden_at"
    );

    let manual = Slot {
        path: &manual_path,
        data_dir: &data_dir,
        data,
    };
    let mut autosave = Autosave::new(&manual, None, None, &game).unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let config = WebConfig {
        roots: StaticRoots::new(None, None, None),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));

    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            serve_on(listener, &mut game, config, &mut storage, server_shutdown).unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));
        let mut player = WsClient::connect(addr, "/ws?role=player").unwrap();
        let welcome = player.recv_json();
        let monsters = welcome["snapshot"]["scene"]["monsters"].as_array().unwrap();
        assert!(
            monsters
                .iter()
                .all(|m| m["at"] != json!({"x": hidden_at.x, "y": hidden_at.y})),
            "hidden monster leaked in scene JSON: {monsters:?}"
        );
        player.send_json(&json!({"type": "inspect", "x": hidden_at.x, "y": hidden_at.y}));
        let insp = player.recv_json();
        let text = insp["text"].as_str().unwrap();
        assert!(
            !text.to_ascii_lowercase().contains("zombie") && !text.contains("좀비"),
            "hidden monster leaked in inspect text: {text:?}"
        );
        player.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player.recv_json();
        server.join().unwrap();
    });
}

/// Checks that `read_frame_with` keeps partial header, mask, and payload bytes
/// across `TimedOut`/`WouldBlock` pauses, and that a live WebSocket command
/// split across pauses longer than `WS_READ_TIMEOUT` (200 ms) decodes intact.
#[test]
fn ws_frame_survives_mid_frame_timeouts_and_fragmentation() {
    struct ChunkedTimeoutReader<'a> {
        bytes: &'a [u8],
        pos: usize,
        timeout_next: bool,
    }

    impl Read for ChunkedTimeoutReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.bytes.len() {
                return Ok(0);
            }
            if self.timeout_next {
                self.timeout_next = false;
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "simulated pause",
                ));
            }
            self.timeout_next = true;
            buf[0] = self.bytes[self.pos];
            self.pos += 1;
            Ok(1)
        }
    }

    let wire = masked_frame(
        true,
        0x01,
        br#"{"type":"inspect","x":1,"y":2}"#,
        [9, 8, 7, 6],
    );
    let mut reader = ChunkedTimeoutReader {
        bytes: &wire,
        pos: 0,
        timeout_next: true,
    };
    let mut pending = None;
    assert_eq!(
        ws::read_frame_with(&mut reader, &mut pending, || false).unwrap(),
        Frame::Text(r#"{"type":"inspect","x":1,"y":2}"#.into())
    );

    // Live loopback test with real >200 ms pauses inside header, mask, payload,
    // and between fragments.
    let dir = TempDir::new("slow-frame");
    let manual_path = dir.path().join("manual.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps, mut game) = new_campaign();
    let manual = Slot {
        path: &manual_path,
        data_dir: &data_dir,
        data,
    };
    let mut autosave = Autosave::new(&manual, None, None, &game).unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let config = WebConfig {
        roots: StaticRoots::new(None, None, None),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            serve_on(listener, &mut game, config, &mut storage, server_shutdown).unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));
        let mut player = WsClient::connect(addr, "/ws?role=player").unwrap();
        let welcome = player.recv_json();
        let start_action = welcome["snapshot"]["action"].as_u64().unwrap();

        let payload = br#"{"type":"command","command":{"cmd":"key","key":"5"}}"#;
        let mid = payload.len() / 2;
        let frag1 = masked_frame(false, 0x01, &payload[..mid], [0x12, 0x34, 0x56, 0x78]);
        let frag2 = masked_frame(true, 0x00, &payload[mid..], [0x9a, 0xbc, 0xde, 0xf0]);
        let pause = Duration::from_millis(260);
        // Pause mid-header (after 1 byte), mid-mask (after 3 bytes), mid-payload, and between fragments.
        for chunk in [&frag1[..1], &frag1[1..3], &frag1[3..10], &frag1[10..]] {
            player.stream.write_all(chunk).unwrap();
            player.stream.flush().unwrap();
            thread::sleep(pause);
        }
        player.stream.write_all(&frag2[..2]).unwrap();
        player.stream.flush().unwrap();
        thread::sleep(pause);
        player.stream.write_all(&frag2[2..]).unwrap();
        player.stream.flush().unwrap();

        let reply = player.recv_json();
        assert_eq!(reply["type"], "snapshot");
        assert_eq!(reply["reply"], "done");
        assert!(reply["snapshot"]["action"].as_u64().unwrap() > start_action);

        player.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player.recv_json();
        server.join().unwrap();
    });
}

/// Checks that `MAX_CONNS` counts upgraded WebSocket connections, rejects the
/// `(MAX_CONNS + 1)`-th request with `503 Service Unavailable`, and frees the
/// slot once a watcher disconnects.
#[test]
fn ws_max_conns_caps_upgraded_sockets_and_reclaims_closed_slots() {
    let dir = TempDir::new("max-conns");
    let manual_path = dir.path().join("manual.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps, mut game) = new_campaign();
    let manual = Slot {
        path: &manual_path,
        data_dir: &data_dir,
        data,
    };
    let mut autosave = Autosave::new(&manual, None, None, &game).unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let config = WebConfig {
        roots: StaticRoots::new(None, None, None),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            serve_on(listener, &mut game, config, &mut storage, server_shutdown).unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        let mut watchers = Vec::with_capacity(super::MAX_CONNS);
        for i in 0..super::MAX_CONNS {
            let mut client = WsClient::connect(addr, "/ws?role=watch")
                .unwrap_or_else(|err| panic!("watcher {i} failed: {err}"));
            assert_eq!(client.recv_json()["role"], "watch");
            watchers.push(client);
        }

        let err = WsClient::connect(addr, "/ws?role=watch").err().unwrap();
        assert!(err.starts_with("HTTP/1.1 503 "), "expected 503, got: {err}");
        let (status, _, _) = http_request(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(
            status.starts_with("HTTP/1.1 503 "),
            "expected 503, got: {status}"
        );

        let mut dropped = watchers.pop().unwrap();
        dropped.send_close();
        drop(dropped);

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut reclaimed = None;
        while Instant::now() < deadline {
            if let Ok(client) = WsClient::connect(addr, "/ws?role=watch") {
                reclaimed = Some(client);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let mut reclaimed = reclaimed.expect("closed watcher slot must be reclaimed");
        assert_eq!(reclaimed.recv_json()["role"], "watch");
        reclaimed.send_close();
        for mut w in watchers {
            w.send_close();
        }
        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// Guards the client boundary and determinism rules inside `crates/crt/src/web/`.
#[test]
fn web_module_respects_client_boundary_and_determinism() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/web");
    for name in ["mod.rs", "http.rs", "ws.rs"] {
        let src = fs::read_to_string(dir.join(name)).unwrap();
        for forbidden in [
            "HashMap",
            "HashSet",
            ".key(",
            ".cancel(",
            ".mission.world",
            "unsafe",
        ] {
            assert!(
                !src.contains(forbidden),
                "crates/crt/src/web/{name} contains forbidden {forbidden:?}"
            );
        }
        for (idx, _) in src.match_indices("println!(") {
            let prev = src[..idx].chars().next_back();
            assert_eq!(
                prev,
                Some('e'),
                "crates/crt/src/web/{name} calls println! instead of eprintln!"
            );
        }
    }
}
