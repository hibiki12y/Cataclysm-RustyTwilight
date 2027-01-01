use std::{
    collections::BTreeSet,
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
    http::{self, AllowedHosts, Asset, StaticRoots, DEFAULT_TILESET, TILESETS},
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
        // No test waits for this limit. A busy computer needs more than 5 s.
        Self::connect_with_timeout(addr, path_and_query, Duration::from_secs(30))
    }

    fn connect_with_timeout(
        addr: std::net::SocketAddr,
        path_and_query: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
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

/// The game loop finishes the old player's flush before admitting another
/// player. Wait for that welcome instead of timing file publication on disk.
/// A 409 means the close event is still queued. Other failures are errors.
fn reconnect_player(addr: std::net::SocketAddr) -> WsClient {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "player slot did not reopen");
        match WsClient::connect_with_timeout(addr, "/ws?role=player", remaining) {
            Ok(mut player) => {
                let welcome = player.recv_json();
                assert_eq!(welcome["type"], "welcome");
                assert_eq!(welcome["role"], "player");
                return player;
            }
            Err(reply) => {
                assert!(
                    reply.starts_with("HTTP/1.1 409 "),
                    "unexpected upgrade reply"
                );
                thread::sleep(Duration::from_millis(15));
            }
        }
    }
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

    let addr: std::net::SocketAddr = "127.0.0.1:8080".parse().unwrap();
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
        ws::validate_upgrade(&good, addr).unwrap(),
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
    assert_eq!(ws::validate_upgrade(&bad_origin, addr).unwrap_err().0, 403);

    let bad_version = parse(
        "GET /ws HTTP/1.1\r\n\
         Host: 127.0.0.1:8080\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 12\r\n\r\n",
    );
    assert_eq!(ws::validate_upgrade(&bad_version, addr).unwrap_err().0, 400);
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

/// BN draws hair, vehicle parts and many monsters from `mod_tileset` records
/// in `data/json/external_tileset`. The server must list the records that name
/// the pack, in the order in which BN reads the files, and must serve their
/// sheets but nothing else of that folder.
#[test]
fn serves_the_tiles_that_the_game_data_adds_to_a_tileset() {
    let roots = StaticRoots::from_data_dir(&repo_root().join("data/json"));
    let url = |rest: &str| format!("/gfx/{DEFAULT_TILESET}/{rest}");
    let Asset::Made(body) = http::resolve(&roots, &url("mod_tilesets.json")) else {
        panic!("expected a list of records");
    };
    let records: Vec<Value> = serde_json::from_slice(&body).unwrap();
    let sheets: Vec<_> = records
        .iter()
        .flat_map(|record| record["tiles-new"].as_array().into_iter().flatten())
        .map(|sheet| sheet["file"].as_str().unwrap())
        .collect();
    let place = |name: &str| sheets.iter().position(|file| file.ends_with(name)).unwrap();
    assert!(place("/Aftershock_normal.png") < place("/vehicle_parts.png"));
    assert!(place("/vehicle_parts.png") < place("/rabbit_ears.png"));
    // BN picks this mod for every new world, and its tiles come last.
    assert!(place("/rabbit_ears.png") < place("mods/UDP_Redux/terrain.png"));
    assert!(!sheets.iter().any(|file| file.contains("MagicalNights")));
    for sheet in &sheets {
        assert!(
            matches!(
                http::resolve(&roots, &url(sheet)),
                Asset::File {
                    mime: "image/png",
                    ..
                }
            ),
            "{sheet}"
        );
    }

    // A world with other mods shows their tiles and not those of the default
    // list. Nothing that a browser names becomes a path.
    let query = "v=1&mods=bn,MagicalNights,MagicalNights,..%2F..%2Fgfx,UDP_Redux,%zz";
    let chosen = roots.with_mods_of(query);
    let Asset::Made(body) = http::resolve(&chosen, &url("mod_tilesets.json")) else {
        panic!("expected a list of records");
    };
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("mods/MagicalNights/"));
    assert!(text.contains("/vehicle_parts.png") && !text.contains("mods/UDP_Redux/"));
    let once: BTreeSet<_> = text.match_indices("mods/MagicalNights/").collect();
    let twice = roots.with_mods_of("mods=MagicalNights");
    let Asset::Made(body) = http::resolve(&twice, &url("mod_tilesets.json")) else {
        panic!("expected a list of records");
    };
    let text = String::from_utf8(body).unwrap();
    assert_eq!(text.matches("mods/MagicalNights/").count(), once.len());

    let Asset::Made(body) = http::resolve(&roots, "/gfx/HoderTileset/mod_tilesets.json") else {
        panic!("expected an empty list");
    };
    assert_eq!(body, b"[]");
    for blocked in [
        "external_tileset/armor.json",
        "external_tileset/README.md",
        "external_tileset/../achievements.json",
        "external_tileset",
        "mods/default.json",
        "mods/UDP_Redux/modinfo.json",
    ] {
        assert!(
            matches!(http::resolve(&roots, &url(blocked)), Asset::Error(403, _)),
            "{blocked}"
        );
    }
}

/// The browser starts a game before all pictures of a pack are there, so it
/// must know where each sprite lies from the sizes of the sheets alone. Compare
/// the list of the server with the header of every PNG file that it serves for
/// the pack, and check that a broken picture is left out.
#[test]
fn lists_the_sizes_of_the_sheets_of_a_tileset() {
    let roots = StaticRoots::from_data_dir(&repo_root().join("data/json"));
    let sizes = |roots: &StaticRoots, pack: &str| -> Value {
        let Asset::Made(body) = http::resolve(roots, &format!("/gfx/{pack}/sheet_sizes.json"))
        else {
            panic!("expected the sizes of {pack}");
        };
        serde_json::from_slice(&body).unwrap()
    };
    for pack in TILESETS {
        let listed = sizes(&roots, pack);
        let config = fs::read(repo_root().join("gfx").join(pack).join("tile_config.json"));
        let config: Value = serde_json::from_slice(&config.unwrap()).unwrap();
        for sheet in config["tiles-new"].as_array().unwrap() {
            let file = sheet["file"].as_str().unwrap();
            assert!(listed[file][0].as_u64() > Some(0), "{pack} {file}");
        }
        for (file, size) in listed.as_object().unwrap() {
            let Asset::File { path, .. } = http::resolve(&roots, &format!("/gfx/{pack}/{file}"))
            else {
                panic!("{pack} {file}");
            };
            let bytes = fs::read(path).unwrap();
            let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
            let numbers = serde_json::json!([number(16), number(20)]);
            assert_eq!(
                size.as_array().unwrap()[..2],
                numbers.as_array().unwrap()[..],
                "{file}"
            );
        }
    }
    let extra = sizes(&roots, DEFAULT_TILESET);
    assert!(extra["external_tileset/vehicle_parts.png"].is_array());

    let dir = TempDir::new("sheet-sizes");
    let pack = dir.path().join(DEFAULT_TILESET);
    std::fs::create_dir_all(&pack).unwrap();
    let config = br#"{"tiles-new":[{"file":"broken.png"},{"file":"../out.png"}]}"#;
    std::fs::write(pack.join("tile_config.json"), config).unwrap();
    std::fs::write(pack.join("broken.png"), b"png").unwrap();
    let roots = StaticRoots::new(None, Some(dir.path()), None);
    assert_eq!(sizes(&roots, DEFAULT_TILESET), serde_json::json!({}));
}

/// A cache in front of the server may keep a tile picture for a year, but only
/// under an address that names its content (#197). Otherwise a cache could show
/// old tiles after a release. Ask for a PNG and its WebP with the right version,
/// with a wrong one and with none, and change the picture.
#[test]
fn a_cache_keeps_a_tile_picture_for_good_under_its_version_only() {
    let dir = TempDir::new("versions");
    let pack = dir.path().join(DEFAULT_TILESET);
    std::fs::create_dir_all(&pack).unwrap();
    let config = br#"{"tiles-new":[{"file":"a.png"}]}"#;
    std::fs::write(pack.join("tile_config.json"), config).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x20\0\0\0\x40".to_vec();
    std::fs::write(pack.join("a.png"), &png).unwrap();
    let roots = StaticRoots::new(None, Some(dir.path()), None);
    let row = || -> Vec<Value> {
        let url = format!("/gfx/{DEFAULT_TILESET}/sheet_sizes.json");
        let Asset::Made(body) = http::resolve(&roots, &url) else {
            panic!("expected the sizes");
        };
        let sizes: Value = serde_json::from_slice(&body).unwrap();
        sizes["a.png"].as_array().unwrap().clone()
    };
    let head = |file: &str, query: &str| {
        let mut out = Vec::new();
        let url = format!("/gfx/{DEFAULT_TILESET}/{file}");
        http::serve_static(&mut out, "HEAD", (&url, query), &roots).unwrap();
        String::from_utf8(out).unwrap()
    };
    let good = "Cache-Control: public, max-age=31536000, immutable\r\n";
    let short = "Cache-Control: public, max-age=300\r\n";

    let plain = row();
    assert_eq!(
        (plain.len(), &plain[0], &plain[1]),
        (3, &32.into(), &64.into())
    );
    std::fs::write(pack.join("a.webp"), b"RIFF").unwrap();
    let both = row();
    assert_eq!((both.len(), &both[2]), (4, &plain[2]));
    let v = |at: usize| format!("v={}", both[at].as_str().unwrap());
    let webp = head("a.webp", &v(3));
    assert!(
        webp.contains(good) && webp.contains("Content-Type: image/webp\r\n"),
        "{webp}"
    );
    assert!(head("a.png", &v(2)).contains(good));
    assert!(head("a.png", &(v(2) + "&r=1")).contains(good));
    for query in ["", "v=", "r=1", &v(3)] {
        assert!(head("a.png", query).contains(short), "{query}");
    }
    assert!(head("tile_config.json", &v(2)).contains(short));

    png.push(0);
    std::fs::write(pack.join("a.png"), &png).unwrap();
    assert_ne!(row()[2], both[2]);
    assert!(
        head("a.png", &v(2)).contains(short),
        "an old address of a new picture"
    );
}

/// The private image holds the records of the game data without their pictures.
/// The browser refuses a pack when one sheet cannot be loaded, so the server
/// must leave out a record with a missing sheet and keep the others. Two
/// records, one of them without its picture, show it.
#[test]
fn a_record_of_extra_tiles_without_its_picture_is_left_out() {
    let dir = TempDir::new("extra-tiles");
    let root = dir.path();
    let extra = root.join("data/json/external_tileset");
    let pack = root.join("gfx").join(DEFAULT_TILESET);
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("tileset.txt"), "NAME: Pack\n").unwrap();
    for name in ["kept", "lost"] {
        let row = serde_json::json!([{ "type": "mod_tileset", "compatibility": ["Pack"],
            "tiles-new": [{ "file": format!("external_tileset/{name}.png"), "tiles": [] }] }]);
        std::fs::write(extra.join(format!("{name}.json")), row.to_string()).unwrap();
    }
    std::fs::write(extra.join("kept.png"), b"png").unwrap();
    let roots = StaticRoots::from_data_dir(&root.join("data/json"));
    let url = format!("/gfx/{DEFAULT_TILESET}/mod_tilesets.json");
    let Asset::Made(body) = http::resolve(&roots, &url) else {
        panic!("expected a list of records");
    };
    let records: Vec<Value> = serde_json::from_slice(&body).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0]["tiles-new"][0]["file"],
        "external_tileset/kept.png"
    );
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
        allowed_hosts: AllowedHosts::default(),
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
        assert_eq!(welcome["locales"].as_array().unwrap().len(), 13);
        let en_entry = welcome["locales"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == "en_US")
            .unwrap();
        assert_eq!(en_entry["available"], true);
        let (st_status, _, st_body) = http_request(
            addr,
            "GET /api/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(st_status.starts_with("HTTP/1.1 200 "), "{st_status}");
        let status_json: Value = serde_json::from_slice(&st_body).unwrap();
        assert_eq!(status_json["player_connected"], true);
        assert!(status_json["lang"].is_string());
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

        // Watcher command is refused with `read_only` without touching game state.
        watch1.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        let refused = watch1.recv_json();
        assert_eq!(refused["type"], "refused");
        assert_eq!(refused["code"], "read_only");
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

        // Language switch is per-connection and accepts all 13 BN locales.
        player.send_json(&json!({"type": "language", "language": "ja_JP"}));
        let p_ja = player.recv_json();
        assert_eq!(p_ja["snapshot"]["language"], "ja_JP");
        player.send_json(&json!({"type": "language", "language": "xx_INVALID"}));
        let p_bad_lang = player.recv_json();
        assert_eq!(p_bad_lang["type"], "refused");
        assert_eq!(p_bad_lang["code"], "not_now");
        assert_eq!(p_bad_lang["snapshot"]["language"], "ja_JP");
        player.send_json(&json!({"type": "language", "language": "en"}));
        let p_en = player.recv_json();
        assert_eq!(p_en["snapshot"]["language"], "en");
        watch1.send_json(&json!({"type": "language", "language": "ko_KR"}));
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
        let mut player2 = reconnect_player(addr);
        assert!(manual_path.is_file());
        assert!(auto_path.is_file());

        // Quit cleanly after checking the disconnect's two saves.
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
        allowed_hosts: AllowedHosts::default(),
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

/// A save of Bright Nights has no survivor of our creator, yet its names must
/// be Korean from the built-in table without translation files. The player
/// must find an item by the name on the screen, and the file that is saved
/// must keep the English names of the data.
#[test]
fn an_imported_world_is_korean_on_the_screen_only() {
    let (data, maps) = crate::client::tests::checkout();
    let (tmp, files) = (TempDir::new("imported"), TempDir::new("imported-data"));
    let source = tmp.path().join("test.sav");
    let player = json!({"turn": 43200, "player": {
        "name": "Kai", "abs_pos": [5, 5, 0], "stamina": 8000,
        "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
        "worn": [{"typeid": "backpack"}], "inv": [{"typeid": "flashlight"}]}});
    fs::write(&source, format!("# version 30\n{player}")).unwrap();
    let maps_dir = tmp.path().join("maps/0.0.0");
    fs::create_dir_all(&maps_dir).unwrap();
    let map = json!([{"version": 30, "coordinates": [0, 0, 0], "terrain": [["t_floor", 144]]}]);
    fs::write(maps_dir.join("0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&source, data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let manual_path = tmp.path().join("manual.json");
    let manual = Slot {
        path: &manual_path,
        data_dir: files.path(),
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(files.path(), None),
        locale: crate::translate::Locale::named("ko"),
        save_on_exit: true,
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
        player.recv_json();
        let mut shows = |command: Value, names: &str| {
            player.send_json(&json!({"type": "command", "command": command}));
            let answer = player.recv_json();
            let screen = answer["snapshot"].to_string();
            assert!(screen.contains(names), "{names}: {answer}");
        };
        shows(json!({"cmd": "panel", "id": "use-item"}), "손전등");
        shows(json!({"cmd": "key", "key": "/"}), "손전등");
        shows(json!({"cmd": "text", "text": "손전"}), "손전등");
        player.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player.recv_json();
        server.join().unwrap();
    });
    let saved = fs::read_to_string(&manual_path).unwrap();
    assert!(saved.contains("flashlight") && !saved.contains("손전등"));
}

/// Checks that `Snapshot.aim` never leaks unseen monster identity or HP behind
/// thick smoke, and that watcher encoding still redacts the RNG seed when
/// `grabbed`, `injuries_alert`, `aim`, and `guide` are serialized.
#[test]
fn aim_info_hides_unseen_monster_and_watcher_redacts_seed_with_new_fields() {
    let seed = 987_654_321_012_345u64;
    let seed_str = seed.to_string();
    let (data, maps) = crate::client::tests::checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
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
    assert!(!game.mission.world.can_see(hidden_at));

    game.mode = crate::controls::Mode::Aim;
    game.aim = Some(crate::controls::AimCursor {
        target: hidden_at,
        thrown: None,
        reach: false,
        offset: None,
    });
    let mut snap = crate::view::snapshot::Snapshot::new(
        &game,
        crate::client::status::Status::default(),
        crate::view::Language::En,
    );
    let aim = snap.aim.as_ref().expect("aim telemetry present");
    assert_eq!(aim.target_name.as_deref(), Some("Out of sight"));
    assert_eq!(aim.target_hp, None);

    snap.grabbed = Some("Grabbed! @ -> G break free".into());
    snap.injuries_alert = Some("Pain 10".into());
    snap.guide = Some("East exit (> walk)".into());
    let mut encoder = super::delta::SceneEncoder::new();
    let wire = encoder.encode_for_role(&snap, true);
    let wire_json = serde_json::to_value(&wire).unwrap();
    assert!(wire_json["hud"].get("seed").is_none());
    assert!(wire_json["aim"].is_object());
    assert_eq!(wire_json["aim"]["target_name"], "Out of sight");
    assert!(wire_json["grabbed"].is_string());
    assert!(wire_json["injuries_alert"].is_string());
    assert!(wire_json["guide"].is_string());
    assert!(!wire_json.to_string().contains(&seed_str));
}

/// What: a monster and a thing in a dark room are in no frame, for the player or
/// a watcher, until a lamp shows them. Why: by the rules of Bright Nights the
/// survivor sees two squares there, so more squares hide something than before.
/// How: at midnight, put both on squares that only the lamp shows, and look for
/// their names in the whole frame before and after the lamp goes on.
#[test]
fn a_dark_room_hides_its_monster_and_its_things_from_every_frame() {
    use crate::view::{snapshot::Snapshot, Language};
    let (data, maps) = crate::client::tests::checkout();
    let start = Start {
        campaign: true,
        seed: Some(42),
        clock: crate::mission::ClockStart {
            hour: Some(0),
            ..Default::default()
        },
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let dark = &game.mission.world;
    let mut lit = dark.clone();
    lit.apply(crt_core::Action::ToggleLight);
    let (width, height) = (dark.map().width(), dark.map().height());
    let hidden: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| Point { x, y }))
        .filter(|&p| dark.map().at(p).unwrap().terrain.id == "t_floor")
        .filter(|&p| dark.map().at(p).unwrap().furniture.is_none())
        .filter(|&p| lit.can_see(p) && !dark.can_see(p) && dark.npc_at(p).is_none())
        .collect();
    let [lair, spot, ..] = hidden[..] else {
        panic!("{hidden:?}");
    };
    let world = &mut game.mission.world;
    world.spawn_monster(lair, "mon_zombie_hulk").unwrap();
    world.place_item_by_id(spot, "anvil", 1).unwrap();
    let frames = |game: &Session| {
        let snap = Snapshot::new(game, Default::default(), Language::En);
        [false, true].map(|watcher| {
            let mut encoder = super::delta::SceneEncoder::new();
            let wire = encoder.encode_for_role(&snap, watcher);
            serde_json::to_string(&wire).unwrap()
        })
    };
    for frame in frames(&game) {
        assert!(!frame.contains("hulk") && !frame.contains("anvil"));
    }
    game.replay("^").unwrap();
    for frame in frames(&game) {
        assert!(frame.contains("hulk") && frame.contains("anvil"));
    }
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
        allowed_hosts: AllowedHosts::default(),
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

/// Checks that `MAX_WATCHERS` caps concurrent `?role=watch` spectators with
/// `503 Service Unavailable` while reserving connection slots for `GET /` and
/// `Role::Player`, and reclaims closed watcher slots promptly.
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
        roots: StaticRoots::from_data_dir(&data_dir),
        allowed_hosts: AllowedHosts::default(),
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

        let mut watchers = Vec::with_capacity(super::MAX_WATCHERS);
        for i in 0..super::MAX_WATCHERS {
            let mut client = WsClient::connect(addr, "/ws?role=watch")
                .unwrap_or_else(|err| panic!("watcher {i} failed: {err}"));
            assert_eq!(client.recv_json()["role"], "watch");
            watchers.push(client);
        }

        // Excess watcher is rejected with 503.
        let err = WsClient::connect(addr, "/ws?role=watch").err().unwrap();
        assert!(err.starts_with("HTTP/1.1 503 "), "expected 503, got: {err}");

        // Reserved headroom still serves GET / and admits Role::Player!
        let (status, _, _) = http_request(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(
            status.starts_with("HTTP/1.1 200 "),
            "watchers must not starve GET /, got: {status}"
        );
        let mut player = WsClient::connect(addr, "/ws?role=player")
            .expect("watchers must not starve Role::Player");
        assert_eq!(player.recv_json()["role"], "player");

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
        player.send_close();
        for mut w in watchers {
            w.send_close();
        }
        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// Exit must save the active slot even if the player was browsing a different
/// one. Select each alternate, leave a pending choice, then compare real files.
#[test]
fn web_flush_preserves_inactive_slots() {
    use crate::client::slots::{Action, Slots};

    let dir = TempDir::new("active-web-slot");
    let primary = dir.path().join("manual");
    let auto = dir.path().join("auto");
    let (data, maps, mut game) = new_campaign();
    let manual = Slot {
        path: &primary,
        data_dir: dir.path(),
        data,
    };
    manual.save(&game).unwrap();
    let initial = fs::read(&primary).unwrap();
    let mut autosave = Autosave::new(&manual, Some(&auto), None, &game).unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let mut slots = Slots::new(&primary);
    super::check_web_saves(&storage).unwrap();

    for index in 1..=3 {
        slots.select(Some(index));
        assert!(slots.apply(Action::Write, &mut game, &mut storage).unwrap());
        game.replay("5").unwrap();
        slots.select(Some(0));
        assert!(!slots.apply(Action::Write, &mut game, &mut storage).unwrap());
        super::flush_saves(&game, &slots, &storage, true).unwrap();
        let current = crate::checkpoint::encode(data, &game).unwrap();
        assert_ne!(current, initial);
        assert_eq!(fs::read(&slots.paths[index]).unwrap(), current);
        assert_eq!(fs::read(&auto).unwrap(), current);
        assert_eq!(fs::read(&primary).unwrap(), initial);
        assert!(!dir.path().join("manual.bak").exists());
    }
}

/// Save two distinct turns in slot one. While an autosave is active, a pending
/// choice must preserve both generations. Confirmation resumes normal rotation.
#[test]
fn web_autosave_resume_waits_for_manual_choice() {
    use crate::client::slots::{Action, Slots};

    let dir = TempDir::new("resume-web-auto");
    let primary = dir.path().join("manual");
    let auto = dir.path().join("auto");
    let load = dir.path().join(".").join("auto");
    let (data, maps, mut game) = new_campaign();
    let manual = Slot {
        path: &primary,
        data_dir: dir.path(),
        data,
    };
    let backup = dir.path().join("manual.bak");
    manual.save(&game).unwrap();
    let previous = fs::read(&primary).unwrap();
    game.replay("5").unwrap();
    manual.save(&game).unwrap();
    let initial = fs::read(&primary).unwrap();
    assert_ne!(previous, initial);
    assert_eq!(fs::read(&backup).unwrap(), previous);
    game.replay("5").unwrap();
    let mut autosave = Autosave::new(&manual, Some(&auto), Some(&load), &game).unwrap();
    autosave.save(&game).unwrap();
    // Simulate a host whose clock was set back after the latest autosave.
    // A subsequent turn must still resume ahead of the inactive manual slot.
    let future = std::time::SystemTime::now() + Duration::from_secs(3600);
    for (path, time) in [(&primary, future), (&auto, future + Duration::from_secs(5))] {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let latest = || {
        crate::checkpoint::latest_save(Some(&auto), Some(&primary))
            .unwrap()
            .0
    };
    assert_eq!(latest(), &auto);
    let resumed = fs::read(&auto).unwrap();
    game.replay("5").unwrap();
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: Some(&load),
    };
    let mut slots = Slots::new(&primary);
    slots.select(Some(0));
    assert!(!slots.apply(Action::Write, &mut game, &mut storage).unwrap());
    super::flush_saves(&game, &slots, &storage, true).unwrap();
    assert_eq!(latest(), &auto);
    assert_eq!(fs::read(dir.path().join("auto.bak")).unwrap(), resumed);
    assert_eq!(fs::read(&primary).unwrap(), initial);
    assert_eq!(fs::read(&backup).unwrap(), previous);
    assert_eq!(
        fs::read(&auto).unwrap(),
        crate::checkpoint::encode(data, &game).unwrap()
    );
    assert!(slots.apply(Action::Write, &mut game, &mut storage).unwrap());
    let chosen = fs::read(&primary).unwrap();
    assert_ne!(chosen, initial);
    assert_eq!(fs::read(&backup).unwrap(), initial);
    game.replay("5").unwrap();
    super::flush_saves(&game, &slots, &storage, true).unwrap();
    let current = crate::checkpoint::encode(data, &game).unwrap();
    assert_ne!(chosen, current);
    assert_eq!(fs::read(&primary).unwrap(), current);
    assert_eq!(fs::read(&backup).unwrap(), chosen);
    assert_eq!(fs::read(&auto).unwrap(), current);
}

/// An unavailable manual destination must fail the flush without losing the
/// independent autosave. Repair the fixture and check that a retry succeeds.
#[test]
fn web_exit_reports_write_failure_and_keeps_autosave() {
    use crate::client::slots::Slots;

    let dir = TempDir::new("web-write-failure");
    let primary = dir.path().join("manual");
    let auto = dir.path().join("auto");
    let (data, maps, mut game) = new_campaign();
    let manual = Slot {
        path: &primary,
        data_dir: dir.path(),
        data,
    };
    let mut autosave = Autosave::new(&manual, Some(&auto), None, &game).unwrap();
    let storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let slots = Slots::new(&primary);
    fs::create_dir(&primary).unwrap();
    let err = super::flush_saves(&game, &slots, &storage, true).unwrap_err();
    assert!(err.to_string().contains("saving active web slot"));
    let initial = fs::read(&auto).unwrap();
    assert_eq!(initial, crate::checkpoint::encode(data, &game).unwrap());
    fs::remove_dir(&primary).unwrap();
    super::flush_saves(&game, &slots, &storage, false).unwrap();
    assert!(!primary.exists());
    super::flush_saves(&game, &slots, &storage, true).unwrap();
    assert_eq!(fs::read(&primary).unwrap(), initial);
    game.mission.phase = crate::mission::Phase::Dead;
    super::flush_saves(&game, &slots, &storage, true).unwrap();
    assert_eq!(fs::read(&primary).unwrap(), initial);
    assert_eq!(fs::read(&auto).unwrap(), initial);
}

/// An autosave must not overwrite a manual checkpoint or one of its backups.
/// Resolve the parent directory before comparing the configured file names.
#[test]
fn web_rejects_autosave_aliases_for_all_slots() {
    let dir = TempDir::new("web-save-alias");
    let primary = dir.path().join("manual");
    let (data, maps, game) = new_campaign();
    let manual = Slot {
        path: &primary,
        data_dir: dir.path(),
        data,
    };
    for name in ["manual", "manual.slot2", "manual.slot3.bak", "manual.slot4"] {
        let auto = dir.path().join(".").join(name);
        let mut autosave = Autosave::new(&manual, Some(&auto), None, &game).unwrap();
        let storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: Some(maps),
            load: None,
        };
        let err = super::check_web_saves(&storage).unwrap_err();
        assert!(err.to_string().contains("separate manual and automatic"));
        assert!(!auto.exists());
    }
}

/// Guards the client boundary and determinism rules inside `crates/crt/src/web/`.
#[test]
fn web_module_respects_client_boundary_and_determinism() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/web");
    for name in ["mod.rs", "http.rs", "ws.rs", "delta.rs"] {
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

/// Give each square of a wire `scene` its own entry in `cells` and `mem`, as
/// the browser does with the entries that name many squares.
pub(super) fn spread(scene: &Value) -> Value {
    let width = scene["width"].as_i64().unwrap();
    let points = |squares: &Value| {
        let mut at = Vec::new();
        let mut index = 0;
        for n in squares.as_array().unwrap() {
            let n = n.as_i64().unwrap();
            let range = if n < 0 { 1..=-n } else { n..=n };
            let start = index;
            for on in range {
                index = start + on;
                at.push((index % width, index / width));
            }
        }
        at
    };
    let mut out = scene.clone();
    let cells = scene["cells"].as_array().unwrap().iter().flat_map(|cell| {
        let Some(squares) = cell.get("squares") else {
            return vec![cell.clone()];
        };
        let mut look = cell.clone();
        look.as_object_mut().unwrap().remove("squares");
        look["seen"] = json!("shown");
        points(squares)
            .into_iter()
            .map(|(x, y)| {
                let mut one = look.clone();
                one["at"] = json!({"x": x, "y": y});
                one
            })
            .collect()
    });
    out["cells"] = cells.collect();
    if let Some(mem) = scene.get("mem").and_then(Value::as_array) {
        let mem = mem
            .iter()
            .flat_map(|entry| match entry.as_array().unwrap().as_slice() {
                [glyph @ Value::String(_), squares, kind @ ..] => points(squares)
                    .into_iter()
                    .map(|(x, y)| {
                        let mut one = vec![json!(x), json!(y), glyph.clone()];
                        one.extend_from_slice(kind);
                        Value::Array(one)
                    })
                    .collect(),
                _ => vec![entry.clone()],
            });
        out["mem"] = mem.collect();
    }
    out
}

/// A cell for one entry of a spread `mem`.
pub(super) fn memory(entry: &Value) -> Value {
    let mut cell = json!({
        "seen": "memory", "at": {"x": entry[0], "y": entry[1]}, "glyph": entry[2]
    });
    for (name, at) in [("terrain", 3), ("furniture", 4)] {
        if let Some(sprite) = entry.get(at).filter(|sprite| !sprite.is_null()) {
            cell[name] = sprite.clone();
        }
    }
    cell
}

/// Reconstructs a wire `scene` (full or delta) into a canonical coordinate map
/// where every interned `id` index is resolved to its BN string name so tests
/// can assert exact cell-by-cell equivalence against a full `Snapshot`.
struct TestSceneState {
    zone: String,
    floor: i64,
    width: i64,
    height: i64,
    ids: Vec<String>,
    cells: std::collections::BTreeMap<(i64, i64), Value>,
}

impl TestSceneState {
    fn new() -> Self {
        Self {
            zone: String::new(),
            floor: 0,
            width: 0,
            height: 0,
            ids: Vec::new(),
            cells: std::collections::BTreeMap::new(),
        }
    }

    fn apply(&mut self, scene: &Value) {
        let scene = &spread(scene);
        let is_delta = scene.get("delta").and_then(Value::as_bool).unwrap_or(false);
        if !is_delta {
            self.zone = scene["zone"].as_str().unwrap().to_owned();
            self.floor = scene["floor"].as_i64().unwrap();
            self.width = scene["width"].as_i64().unwrap();
            self.height = scene["height"].as_i64().unwrap();
            self.ids = scene["ids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect();
            self.cells.clear();
            for cell in scene["cells"].as_array().unwrap() {
                let key = (
                    cell["at"]["y"].as_i64().unwrap(),
                    cell["at"]["x"].as_i64().unwrap(),
                );
                self.cells.insert(key, cell.clone());
            }
            return;
        }
        assert_eq!(scene["zone"].as_str().unwrap(), self.zone);
        assert_eq!(scene["floor"].as_i64().unwrap(), self.floor);
        assert_eq!(scene["width"].as_i64().unwrap(), self.width);
        assert_eq!(scene["height"].as_i64().unwrap(), self.height);
        if let Some(append) = scene.get("ids_append").and_then(Value::as_array) {
            for v in append {
                self.ids.push(v.as_str().unwrap().to_owned());
            }
        }
        if let Some(removed) = scene.get("removed").and_then(Value::as_array) {
            for pt in removed {
                let (x, y) = if let Some(pair) = pt.as_array() {
                    (pair[0].as_i64().unwrap(), pair[1].as_i64().unwrap())
                } else {
                    (pt["x"].as_i64().unwrap(), pt["y"].as_i64().unwrap())
                };
                self.cells.remove(&(y, x));
            }
        }
        if let Some(mem) = scene.get("mem").and_then(Value::as_array) {
            for entry in mem {
                let tup = entry.as_array().unwrap();
                let x = tup[0].as_i64().unwrap();
                let y = tup[1].as_i64().unwrap();
                let mut cell = memory(entry);
                if tup.get(3) == Some(&json!(0)) {
                    let old = &self.cells[&(y, x)];
                    for name in ["terrain", "furniture"] {
                        cell.as_object_mut().unwrap().remove(name);
                        if let Some(sprite) = old.get(name) {
                            cell[name] = sprite.clone();
                        }
                    }
                }
                self.cells.insert((y, x), cell);
            }
        }
        for cell in scene["cells"].as_array().unwrap() {
            let key = (
                cell["at"]["y"].as_i64().unwrap(),
                cell["at"]["x"].as_i64().unwrap(),
            );
            self.cells.insert(key, cell.clone());
        }
    }

    fn resolve_cell(ids: &[String], cell: &Value) -> Value {
        let mut out = cell.clone();
        let resolve_id = |val: &mut Value| {
            if let Some(idx) = val.as_u64() {
                *val = Value::String(ids[idx as usize].clone());
            }
        };
        if let Some(obj) = out.as_object_mut() {
            if let Some(t) = obj.get_mut("terrain").and_then(Value::as_object_mut) {
                if let Some(id) = t.get_mut("id") {
                    resolve_id(id);
                }
            }
            if let Some(f) = obj.get_mut("furniture").and_then(Value::as_object_mut) {
                if let Some(id) = f.get_mut("id") {
                    resolve_id(id);
                }
            }
            if let Some(c) = obj.get_mut("contents").and_then(Value::as_object_mut) {
                if let Some(id) = c.get_mut("item") {
                    resolve_id(id);
                }
                if let Some(trap) = c.get_mut("trap").and_then(Value::as_object_mut) {
                    if let Some(id) = trap.get_mut("id") {
                        resolve_id(id);
                    }
                }
                if let Some(field) = c.get_mut("field").and_then(Value::as_object_mut) {
                    if let Some(id) = field.get_mut("id") {
                        resolve_id(id);
                    }
                    if let Some(fb) = field.get_mut("fallback") {
                        resolve_id(fb);
                    }
                }
                if let Some(veh) = c.get_mut("vehicle").and_then(Value::as_object_mut) {
                    if let Some(parts) = veh.get_mut("parts").and_then(Value::as_array_mut) {
                        for part in parts {
                            if let Some(id) = part.get_mut("id") {
                                resolve_id(id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn resolved_cells(&self) -> std::collections::BTreeMap<(i64, i64), Value> {
        self.cells
            .iter()
            .map(|(&k, v)| (k, Self::resolve_cell(&self.ids, v)))
            .collect()
    }
}

/// Reconnect with a fully explored 240×240 window. The inner 121×121
/// squares have both furniture and a field. Sending the outer memories
/// verbatim used to exceed the browser's 4 Mi character frame cap.
#[test]
fn scenario_full_window_compacts_memories_and_keeps_the_delta_baseline() {
    use super::delta::SceneEncoder;
    use crate::{
        client::status::Status,
        view::{
            marks::Tone,
            scene::{Cell, Contents, Field, MapWindow},
            snapshot::Snapshot,
            Language,
        },
    };

    let (_, _, game) = new_campaign();
    let mut snapshot = Snapshot::new(&game, Status::default(), Language::En);
    let scene = &mut snapshot.scene;
    let floor = scene
        .cells
        .iter()
        .find_map(|cell| match cell {
            Cell::Shown { terrain, .. } => Some(*terrain),
            Cell::Memory { .. } => None,
        })
        .unwrap();
    scene.width = 240;
    scene.height = 240;
    scene.window = Some(MapWindow {
        origin: [-60, -60],
        padding: 60,
        look_dz: 0,
    });
    scene.cells.clear();
    for y in 0..scene.height {
        for x in 0..scene.width {
            let at = Point { x, y };
            let cell = if x.abs_diff(120) <= 60 && y.abs_diff(120) <= 60 {
                Cell::Shown {
                    at,
                    terrain: floor,
                    furniture: Some(floor),
                    contents: Some(Contents {
                        field: Some(Field {
                            id: floor.id,
                            fallback: Some(floor.id),
                            glyph: '4',
                            tone: Tone::Danger,
                            level: 2,
                            links: 15,
                            covers: false,
                        }),
                        ..Contents::default()
                    }),
                    dim: true,
                }
            } else {
                Cell::Memory {
                    at,
                    glyph: '#',
                    terrain: None,
                    furniture: None,
                    vehicle: None,
                }
            };
            scene.cells.push(cell);
        }
    }
    let limit = 4 * 1024 * 1024;
    let raw = serde_json::to_string(&snapshot)
        .unwrap()
        .encode_utf16()
        .count();
    let mut encoder = SceneEncoder::new();
    let full = serde_json::to_string(&encoder.encode(&snapshot)).unwrap();
    let size = full.encode_utf16().count();
    eprintln!("240x240 full window: {raw} -> {size} UTF-16 units");
    assert!(raw > limit && size < limit);
    let mut incoming: Value = serde_json::from_str(&full).unwrap();
    assert_eq!(incoming["scene"]["mem"].as_array().unwrap().len(), 1);
    incoming["scene"] = spread(&incoming["scene"]);
    assert_eq!(
        incoming["scene"]["cells"].as_array().unwrap().len(),
        121 * 121
    );
    assert_eq!(
        incoming["scene"]["mem"].as_array().unwrap().len(),
        240 * 240 - 121 * 121
    );
    assert_eq!(incoming["scene"]["mem"][0], json!([0, 0, "#"]));
    snapshot.scene.cells[0] = Cell::Memory {
        at: Point { x: 0, y: 0 },
        glyph: '木',
        terrain: None,
        furniture: None,
        vehicle: None,
    };
    snapshot.scene.cells.pop();
    let next = serde_json::to_value(encoder.encode(&snapshot)).unwrap();
    assert_eq!(next["scene"]["delta"], true);
    assert_eq!(next["scene"]["mem"], json!([[0, 0, "木"]]));
    assert_eq!(next["scene"]["removed"], json!([[239, 239]]));
    assert_eq!(next["scene"]["cells"], json!([]));

    // Ground that stays as it was sent comes as a 0, and a change in full.
    let forget = |cell: &mut Cell, links: u8, more: bool| {
        let (Cell::Shown { at, .. } | Cell::Memory { at, .. }) = *cell;
        *cell = Cell::Memory {
            at,
            glyph: '.',
            terrain: Some(crate::view::scene::Sprite { links, ..floor }),
            furniture: more.then_some(floor),
            vehicle: None,
        };
    };
    let row = 120 * 240 + 100;
    let index = json!(row);
    let mut step = |snapshot: &Snapshot| {
        serde_json::to_value(encoder.encode(snapshot)).unwrap()["scene"]["mem"].clone()
    };
    let cells = |snapshot: &mut Snapshot, links, more| {
        for cell in &mut snapshot.scene.cells[row..row + 3] {
            forget(cell, links, more);
        }
    };
    let ground = |links: u8| {
        let mut sprite = json!({"id": floor.id, "glyph": floor.glyph});
        if links != 0 {
            sprite["links"] = json!(links);
        }
        sprite
    };
    cells(&mut snapshot, floor.links, true);
    assert_eq!(step(&snapshot), json!([[".", [index, -2], 0]]));
    assert_eq!(step(&snapshot), Value::Null);
    let turned = floor.links ^ 1;
    cells(&mut snapshot, turned, false);
    assert_eq!(
        step(&snapshot),
        json!([[".", [index, -2], ground(turned), null]])
    );
}

/// Verifies that `SceneEncoder` produces full snapshots byte-equivalent to
/// `view::snapshot::Snapshot`, emits compact deltas for unchanged/incremental
/// turns, handles `ids` reordering without spurious diffs, and resets to a
/// full snapshot on zone/floor/size changes or large removals.
#[test]
fn scene_delta_encoder_matches_full_snapshot_and_handles_reordering_and_transitions() {
    use super::delta::{extract_id, SceneEncoder};
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
    };

    let (_, _, mut game) = new_campaign();
    let base = Snapshot::new(&game, Status::default(), Language::En);
    assert!(base.scene.cells.len() > 100);
    for cell in &base.scene.cells {
        if let crate::view::scene::Cell::Shown { terrain, .. } = cell {
            assert_eq!(
                base.scene.id(terrain.id),
                base.scene.ids[usize::from(extract_id(terrain.id))]
            );
        }
    }

    // 1. First encode produces a full snapshot identical to raw Snapshot JSON.
    let mut encoder = SceneEncoder::new();
    let full_json = serde_json::to_value(encoder.encode(&base)).unwrap();
    let raw_json = serde_json::to_value(&base).unwrap();
    assert_eq!(full_json, raw_json);
    assert!(full_json["scene"].get("delta").is_none());

    let mut client = TestSceneState::new();
    client.apply(&full_json["scene"]);
    // Stand-ins for missing tiles come with the ids that need them, once.
    let floor = full_json["scene"]["looks"].as_object().unwrap();
    assert!(!floor.is_empty());
    assert!(floor
        .keys()
        .all(|id| base.scene.ids.iter().any(|name| name == id)));
    // The browser lets no rain fall under a roof, so the ids say what has one.
    let roofed = |id: &str| floor.get(id).map(|look| look["roof"] == true);
    assert_eq!(roofed("t_floor"), Some(true));
    assert_eq!(roofed("t_grass"), Some(false));

    // 2. Identical next turn produces a minimal delta with 0 cells.
    let mut same = base.clone();
    same.action += 1;
    let same_wire = serde_json::to_string(&encoder.encode(&same)).unwrap();
    let full_wire = serde_json::to_string(&raw_json).unwrap();
    let same_val: Value = serde_json::from_str(&same_wire).unwrap();
    assert_eq!(same_val["scene"]["delta"], true);
    assert!(same_val["scene"]["cells"].as_array().unwrap().is_empty());
    assert!(same_val["scene"].get("ids").is_none());
    assert!(same_val["scene"].get("ids_append").is_none());
    assert!(same_val["scene"].get("looks").is_none());
    assert!(
        same_wire.len() * 4 < full_wire.len(),
        "expected >=4x smaller delta on unchanged turn: delta={} full={}",
        same_wire.len(),
        full_wire.len()
    );
    client.apply(&same_val["scene"]);

    // The unchanged buttons and overview map are named instead of repeated,
    // also for a second frame. Changed ones are sent, and so is all of it to
    // a new connection.
    let left_out = |frame: &Value| {
        ["actions", "overmap_mini"].map(|name| {
            let named = frame["same"]
                .as_array()
                .is_some_and(|same| same.contains(&json!(name)));
            assert!(!named || frame.get(name).is_none());
            named
        })
    };
    assert!(!base.actions.is_empty());
    let has_map = base.overmap_mini.is_some();
    assert_eq!(left_out(&same_val), [true, has_map]);
    let again = serde_json::to_value(encoder.encode(&same)).unwrap();
    assert_eq!(left_out(&again), [true, has_map]);
    let mut renamed = same.clone();
    renamed.actions[0].label.push('!');
    let changed = serde_json::to_value(encoder.encode(&renamed)).unwrap();
    assert_eq!(left_out(&changed), [false, has_map]);
    assert_eq!(
        changed["actions"],
        serde_json::to_value(&renamed.actions).unwrap()
    );
    renamed.actions.clear();
    let none = serde_json::to_value(encoder.encode(&renamed)).unwrap();
    assert_eq!(none["actions"], json!([]));
    let back = serde_json::to_value(encoder.encode(&same)).unwrap();
    assert_eq!(back["actions"], raw_json["actions"]);
    let fresh = serde_json::to_value(SceneEncoder::new().encode(&same)).unwrap();
    assert!(fresh.get("same").is_none());

    // 3. Adding a new field in an early visible row inserts a new BN id mid-table
    //    (shifting all subsequent raw `Id` indices in `Scene::new`), yet the
    //    encoder remaps cleanly into its append-only id table, emits zero
    //    spurious diffs for unchanged shifted-id cells, and reconstructs 100% identically.
    let first_shown_at = base
        .scene
        .cells
        .iter()
        .find_map(|c| match *c {
            crate::view::scene::Cell::Shown { at, .. } => Some(at),
            _ => None,
        })
        .expect("at least one shown cell");
    game.mission
        .world
        .add_field(first_shown_at, crt_core::FieldKind::Blood, 1)
        .unwrap();
    let mut reordered = Snapshot::new(&game, Status::default(), Language::En);
    reordered.action = same.action + 1;
    assert_ne!(
        reordered.scene.ids, base.scene.ids,
        "new field in first shown row should shift raw scene.ids"
    );
    let reordered_val = serde_json::to_value(encoder.encode(&reordered)).unwrap();
    assert_eq!(reordered_val["scene"]["delta"], true);
    assert_eq!(
        reordered_val["scene"]["cells"].as_array().unwrap().len(),
        1,
        "only the single blood-stained tile should be sent despite raw id shift"
    );
    assert!(reordered_val["scene"]["ids_append"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str().is_some_and(|s| s.contains("blood"))));
    client.apply(&reordered_val["scene"]);
    let mut expected_reordered = TestSceneState::new();
    expected_reordered.apply(&serde_json::to_value(&reordered).unwrap()["scene"]);
    assert_eq!(client.resolved_cells(), expected_reordered.resolved_cells());

    // 4. Small single-cell removal (<=64 -> delta with `removed`).
    let mut small_remove = reordered.clone();
    small_remove.action += 1;
    let removed_cell = small_remove.scene.cells.remove(0);
    let removed_at = removed_cell.at();
    let rem_val = serde_json::to_value(encoder.encode(&small_remove)).unwrap();
    assert_eq!(rem_val["scene"]["delta"], true);
    assert_eq!(
        rem_val["scene"]["removed"],
        json!([[removed_at.x, removed_at.y]])
    );
    client.apply(&rem_val["scene"]);
    let mut expected_small = TestSceneState::new();
    expected_small.apply(&serde_json::to_value(&small_remove).unwrap()["scene"]);
    assert_eq!(client.resolved_cells(), expected_small.resolved_cells());

    // 5. Large removal (>64 cells) resets cleanly to a full snapshot.
    let mut large_remove = small_remove.clone();
    large_remove.action += 1;
    large_remove.scene.cells.truncate(10);
    let reset_val = serde_json::to_value(encoder.encode(&large_remove)).unwrap();
    assert!(reset_val["scene"].get("delta").is_none());
    assert_eq!(reset_val["scene"]["cells"].as_array().unwrap().len(), 10);
    client.apply(&reset_val["scene"]);
    assert_eq!(client.cells.len(), 10);

    // 6. Zone and floor transitions always emit full snapshots.
    let mut next_floor = large_remove.clone();
    next_floor.action += 1;
    next_floor.scene.floor = -1;
    let floor_val = serde_json::to_value(encoder.encode(&next_floor)).unwrap();
    assert!(floor_val["scene"].get("delta").is_none());
    assert_eq!(floor_val["scene"]["floor"], -1);

    let mut next_zone = next_floor.clone();
    next_zone.action += 1;
    next_zone.scene.zone = "shelter".into();
    let zone_val = serde_json::to_value(encoder.encode(&next_zone)).unwrap();
    assert!(zone_val["scene"].get("delta").is_none());
    assert_eq!(zone_val["scene"]["zone"], "shelter");
}

/// What: a frame names the ground below only where it changed. Why: from the
/// air it is nine tenths of the frame, and the browser waits for each step.
/// How: put a row of ground below, repeat it, change one square, hide two
/// others and compare the entries.
#[test]
fn lower_floors_are_sent_once() {
    use super::delta::SceneEncoder;
    use crate::{
        client::status::Status,
        view::{
            scene::{Below, Cell},
            snapshot::Snapshot,
            Language,
        },
    };

    let (_, _, game) = new_campaign();
    let mut frame = Snapshot::new(&game, Status::default(), Language::En);
    let terrain = frame
        .scene
        .cells
        .iter()
        .find_map(|cell| match cell {
            Cell::Shown { terrain, .. } => Some(*terrain),
            Cell::Memory { .. } => None,
        })
        .expect("ground in sight");
    frame.scene.below = (0..6)
        .map(|x| Below {
            at: crt_core::Point { x, y: 1 },
            depth: 2,
            terrain,
            furniture: None,
            vehicle: None,
            item: None,
            more_items: false,
            body: None,
            npc: None,
            monster: None,
        })
        .collect();
    let width = i64::from(frame.scene.width);
    let mut encoder = SceneEncoder::new();
    let mut send = |frame: &mut Snapshot| {
        frame.action += 1;
        serde_json::to_value(encoder.encode(frame)).unwrap()["scene"].clone()
    };
    let full = send(&mut frame);
    assert_eq!(full["below"].as_array().unwrap().len(), 6);
    let same = send(&mut frame);
    assert_eq!(same["delta"], true);
    assert!(same.get("below").is_none() && same.get("below_removed").is_none());
    frame.scene.below[1].depth = 1;
    frame.scene.below.drain(4..);
    let step = send(&mut frame);
    let sent = step["below"].as_array().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["at"], json!({"x": 1, "y": 1}));
    assert_eq!(sent[0]["depth"], 1);
    assert_eq!(step["below_removed"], json!([width + 4, -1]));
}

/// Verifies over a live loopback WebSocket that incremental turns transmit
/// compact deltas with exact Player/Watcher reconstruction parity, while
/// initial connect, late-joining watcher, and reconnect always get full scenes.
#[test]
fn live_loopback_ws_delta_saves_bandwidth_and_preserves_watcher_parity() {
    let dir = TempDir::new("delta-live");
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
        allowed_hosts: AllowedHosts::default(),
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
        let (_, welcome_raw) = player.recv_raw();
        let welcome: Value = serde_json::from_slice(&welcome_raw).unwrap();
        assert!(welcome["snapshot"]["scene"].get("delta").is_none());
        let mut p_state = TestSceneState::new();
        p_state.apply(&welcome["snapshot"]["scene"]);

        // Wait turn + movement steps + language toggle emit compact deltas.
        let mut wait_bytes = 0usize;
        let mut delta_bytes = Vec::new();
        for key in ["5", "l", "l", "h", "j", "k"] {
            player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": key}}));
            let (_, frame_raw) = player.recv_raw();
            let msg: Value = serde_json::from_slice(&frame_raw).unwrap();
            assert_eq!(msg["snapshot"]["scene"]["delta"], true);
            if key == "5" {
                wait_bytes = frame_raw.len();
            }
            delta_bytes.push(frame_raw.len());
            p_state.apply(&msg["snapshot"]["scene"]);
        }
        player.send_json(&json!({"type": "language", "language": "en"}));
        let (_, lang_raw) = player.recv_raw();
        let lang_msg: Value = serde_json::from_slice(&lang_raw).unwrap();
        assert_eq!(lang_msg["snapshot"]["scene"]["delta"], true);
        assert!(lang_msg["snapshot"]["scene"]["cells"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(lang_msg["snapshot"]["scene"].get("mem").is_none());
        // The steps above picked things up. The welcome came before those
        // lines, so only the rest of the two frames can be compared.
        let log = lang_msg["snapshot"]["messages"].to_string();
        assert!(log.contains("You pick up: 4 planks"), "{log}");
        let lang_bytes = lang_raw.len() - log.len();
        p_state.apply(&lang_msg["snapshot"]["scene"]);

        // Wait & language frames drop >10x vs full welcome, and even doorway
        // FOV-sweep movement frames average >3x smaller than full welcome.
        assert!(
            wait_bytes * 8 < welcome_raw.len(),
            "expected >=8x smaller wait frame: wait={wait_bytes} welcome={}",
            welcome_raw.len()
        );
        assert!(
            lang_bytes * 8 < welcome_raw.len(),
            "expected >=8x smaller lang frame: lang={lang_bytes} welcome={}",
            welcome_raw.len()
        );
        let avg_delta = delta_bytes.iter().sum::<usize>() / delta_bytes.len();
        assert!(
            avg_delta * 3 < welcome_raw.len(),
            "expected >=3x smaller incremental frames: avg_delta={avg_delta} welcome={}",
            welcome_raw.len()
        );

        // Late-joining watcher receives a FULL welcome whose cells match player's
        // delta-reconstructed scene 100% cell-for-cell!
        let mut watcher = WsClient::connect(addr, "/ws?role=watch").unwrap();
        let w_welcome = watcher.recv_json();
        assert!(w_welcome["snapshot"]["scene"].get("delta").is_none());
        let mut w_state = TestSceneState::new();
        w_state.apply(&w_welcome["snapshot"]["scene"]);
        assert_eq!(p_state.resolved_cells(), w_state.resolved_cells());

        // Subsequent step broadcasts deltas to both player and watcher in lockstep.
        player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "l"}}));
        let p_step = player.recv_json();
        let w_step = watcher.recv_json();
        assert_eq!(p_step["snapshot"]["scene"]["delta"], true);
        assert_eq!(w_step["snapshot"]["scene"]["delta"], true);
        p_state.apply(&p_step["snapshot"]["scene"]);
        w_state.apply(&w_step["snapshot"]["scene"]);
        assert_eq!(p_state.resolved_cells(), w_state.resolved_cells());

        // Reconnect receives a fresh full welcome matching current reconstructed state.
        player.send_close();
        drop(player);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut player2 = None;
        while Instant::now() < deadline {
            if let Ok(client) = WsClient::connect(addr, "/ws?role=player") {
                player2 = Some(client);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let mut player2 = player2.expect("reconnected player");
        let p2_welcome = player2.recv_json();
        assert!(p2_welcome["snapshot"]["scene"].get("delta").is_none());
        let mut p2_state = TestSceneState::new();
        p2_state.apply(&p2_welcome["snapshot"]["scene"]);
        assert_eq!(p2_state.resolved_cells(), w_state.resolved_cells());

        player2.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player2.recv_json();
        let _ = watcher.recv_json();
        server.join().unwrap();
    });
}

/// What: multi-byte UTF-8 in `Origin` never panics at non-char byte boundaries,
/// `Host` is strictly validated against the bound `SocketAddr` (loopback, LAN,
/// and wildcard), and DNS-rebinding `Host == Origin` or missing `Origin` are
/// blocked on `/ws` and HTTP routes.
/// Why: `F-01` and `F-02` prevent worker panics (that poison `thread::scope`
/// before `flush_saves`) and cross-origin / DNS-rebinding takeovers.
/// How: feed boundary-straddling UTF-8 `Origin` strings, external DNS rebind
/// pairs, wrong ports, and missing `Origin` into `validate_upgrade`,
/// `is_allowed_host`, and a live loopback server.
#[test]
fn ws_and_http_block_utf8_origin_panic_and_dns_rebinding() {
    let loopback: std::net::SocketAddr = "127.0.0.1:8080".parse().unwrap();
    let lan: std::net::SocketAddr = "192.168.1.5:8080".parse().unwrap();
    let wildcard: std::net::SocketAddr = "0.0.0.0:8080".parse().unwrap();
    let parse = |raw: &str| {
        let mut reader = BufReader::new(raw.as_bytes());
        http::parse_request(&mut reader).unwrap().unwrap()
    };

    // F-01 regression: 6 and 7 ASCII bytes followed by 3-byte Hangul straddling
    // byte indices 7 and 8 must return 403 without panicking.
    for utf8_origin in ["123456한글", "1234567한글", "http://127.0.0.1:8080/한"] {
        let raw = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:8080\r\n\
             Origin: {utf8_origin}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        let req = parse(&raw);
        assert_eq!(ws::validate_upgrade(&req, loopback).unwrap_err().0, 403);
    }

    // F-02 regression: DNS rebinding where Origin == Host on external domain.
    let rebind = parse(
        "GET /ws HTTP/1.1\r\n\
         Host: rebind.attacker.example:8080\r\n\
         Origin: http://rebind.attacker.example:8080\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n",
    );
    assert_eq!(ws::validate_upgrade(&rebind, loopback).unwrap_err().0, 403);
    assert_eq!(ws::validate_upgrade(&rebind, wildcard).unwrap_err().0, 403);

    // Missing Origin and trailing path/userinfo in Origin must be 403.
    for extra in [
        "",
        "Origin: http://127.0.0.1:8080/path\r\n",
        "Origin: http://user@127.0.0.1:8080\r\n",
        "Origin: null\r\n",
        "Origin: http://localhost\r\n",
    ] {
        let raw = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:8080\r\n\
             {extra}\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        let req = parse(&raw);
        assert_eq!(
            ws::validate_upgrade(&req, loopback).unwrap_err().0,
            403,
            "extra={extra:?}"
        );
    }

    // Loopback, LAN, and wildcard Host allowlists.
    assert!(http::is_allowed_host("127.0.0.1:8080", loopback));
    assert!(http::is_allowed_host("[::1]:8080", loopback));
    assert!(http::is_allowed_host("localhost:8080", loopback));
    assert!(http::is_allowed_host("localhost", loopback));
    assert!(!http::is_allowed_host("127.0.0.1:9999", loopback));
    assert!(!http::is_allowed_host("127.0.0.1:08080", loopback));
    assert!(!http::is_allowed_host(
        "rebind.attacker.example:8080",
        loopback
    ));
    assert!(!http::is_allowed_host("192.168.1.5:8080", loopback));

    assert!(http::is_allowed_host("192.168.1.5:8080", lan));
    assert!(!http::is_allowed_host("192.168.1.5", lan));
    assert!(!http::is_allowed_host("192.168.1.5:9999", lan));
    assert!(!http::is_allowed_host("192.168.1.6:8080", lan));
    assert!(!http::is_allowed_host("127.0.0.1:8080", lan));
    assert!(!http::is_allowed_host("localhost:8080", lan));

    assert!(http::is_allowed_host("192.168.1.5:8080", wildcard));
    assert!(http::is_allowed_host("localhost:8080", wildcard));
    assert!(!http::is_allowed_host(
        "rebind.attacker.example:8080",
        wildcard
    ));
    assert!(!http::is_allowed_host("192.168.1.5:9999", wildcard));

    // Live HTTP Host enforcement (missing Host -> 400, bad Host -> 403).
    let dir = TempDir::new("host-check");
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
        roots: StaticRoots::from_data_dir(&data_dir),
        allowed_hosts: AllowedHosts::default(),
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

        let (status, _, _) = http_request(addr, "GET / HTTP/1.1\r\n\r\n");
        assert!(status.starts_with("HTTP/1.1 400 "), "{status}");
        let (status, _, _) = http_request(
            addr,
            &format!(
                "GET / HTTP/1.1\r\nHost: rebind.attacker.example:{}\r\n\r\n",
                addr.port()
            ),
        );
        assert!(status.starts_with("HTTP/1.1 403 "), "{status}");
        let (status, _, _) = http_request(
            addr,
            &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", addr.port()),
        );
        assert!(status.starts_with("HTTP/1.1 200 "), "{status}");

        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// What: HTTP/1.1 parser rejects smuggling primitives (`obs-fold`, whitespace
/// before `:`, non-`tchar` names, truncated `\r<EOF>`, bare `\n`, duplicate
/// `Host`, `Transfer-Encoding`, non-zero `Content-Length`), and `/ws` upgrade
/// preserves bytes buffered in `BufReader` after `\r\n\r\n`.
/// Why: `F-07` eliminates HTTP smuggling and post-upgrade byte loss.
/// How: test malformed request heads directly with `parse_request`, then write
/// a `/ws` upgrade and a masked `Ping` frame in a single TCP write and assert
/// the server returns `101`, `Welcome`, and `Pong`.
#[test]
fn http_parser_rejects_smuggling_headers_and_preserves_ws_bufreader_tail() {
    let bad_inputs = [
        "GET / HTTP/1.1\r\nHost: localhost\r\n\r",
        "GET / HTTP/1.1\nHost: localhost\n\n",
        "GET / HTTP/1.1\r\nHost : localhost\r\n\r\n",
        "GET / HTTP/1.1\r\n Host: localhost\r\n\r\n",
        "GET / HTTP/1.1\r\nBad(Name): val\r\nHost: localhost\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: localhost\r\nHost: evil.example\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET /ws HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\r\nABCD",
        "GET /#frag HTTP/1.1\r\nHost: localhost\r\n\r\n",
    ];
    for raw in bad_inputs {
        let mut reader = BufReader::new(raw.as_bytes());
        assert!(
            http::parse_request(&mut reader).is_err(),
            "expected 400 rejection for: {raw:?}"
        );
    }

    // Content-Length: 0 on GET is accepted.
    let ok_zero = "GET / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n";
    let mut reader = BufReader::new(ok_zero.as_bytes());
    assert!(http::parse_request(&mut reader).unwrap().is_some());

    // Live /ws upgrade with a masked Ping frame appended in the same TCP write
    // so BufReader pulls it into its internal buffer; server must preserve it.
    let dir = TempDir::new("ws-leftover");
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
        allowed_hosts: AllowedHosts::default(),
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

        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut combined = format!(
            "GET /ws?role=watch HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: http://{addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        )
        .into_bytes();
        combined.extend(masked_frame(true, 0x09, b"tail!", [3, 1, 4, 1]));
        stream.write_all(&combined).unwrap();
        stream.flush().unwrap();

        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        assert!(String::from_utf8(head)
            .unwrap()
            .starts_with("HTTP/1.1 101 "));
        let (op1, _) = read_server_frame(&mut stream);
        assert_eq!(op1, 0x01, "first frame must be Welcome text");
        let (op2, pong) = read_server_frame(&mut stream);
        assert_eq!(op2, 0x0a, "buffered Ping must yield Pong");
        assert_eq!(pong, b"tail!");

        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// What: WebSocket frame parser enforces RFC 6455 minimal extended lengths,
/// strict `Close` payload/code/UTF-8 validation, strict `Sec-WebSocket-Key`
/// syntax, `1003` for binary frames, `MAX_FRAGMENTS` continuation caps (even
/// across interleaved `Ping`s), and `should_stop()` checks inside the loop.
/// Why: `F-03` and `F-09` stop infinite continuation CPU loops and RFC gaps.
/// How: feed each malformed wire frame into `ws::read_frame` / `read_frame_with`
/// and `validate_upgrade`, verifying exact error variants.
#[test]
fn ws_frame_rejects_non_minimal_lengths_bad_close_and_fragment_floods() {
    let addr: std::net::SocketAddr = "127.0.0.1:8080".parse().unwrap();
    // Loose Sec-WebSocket-Key must be rejected with 400.
    for bad_key in [
        "short",
        "not-24-bytes-base64=====",
        "dGhlIHNhbXBsZSBub25jZR==",
    ] {
        let raw = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:8080\r\n\
             Origin: http://127.0.0.1:8080\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {bad_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        let mut reader = BufReader::new(raw.as_bytes());
        let req = http::parse_request(&mut reader).unwrap().unwrap();
        assert_eq!(ws::validate_upgrade(&req, addr).unwrap_err().0, 400);
    }

    // Non-minimal 16-bit length encoding for 10 bytes.
    let non_min_16 = [0x81u8, 0x80 | 126, 0x00, 10, 1, 2, 3, 4];
    assert!(matches!(
        ws::read_frame(&mut &non_min_16[..], &mut None),
        Err(ReadError::Protocol)
    ));

    // Non-minimal 64-bit length encoding for 200 bytes.
    let mut non_min_64 = vec![0x81u8, 0x80 | 127];
    non_min_64.extend_from_slice(&200u64.to_be_bytes());
    assert!(matches!(
        ws::read_frame(&mut &non_min_64[..], &mut None),
        Err(ReadError::Protocol)
    ));

    // Binary frame returns Unsupported (mapped to close code 1003).
    let bin = masked_frame(true, 0x02, b"bin", [1, 2, 3, 4]);
    assert!(matches!(
        ws::read_frame(&mut &bin[..], &mut None),
        Err(ReadError::Unsupported)
    ));

    // 1-byte Close payload, reserved Close codes, and invalid UTF-8 reason.
    let close_1b = masked_frame(true, 0x08, &[0x03], [1, 2, 3, 4]);
    assert!(matches!(
        ws::read_frame(&mut &close_1b[..], &mut None),
        Err(ReadError::Protocol)
    ));
    for bad_code in [999u16, 1004, 1005, 1006, 1015, 2999, 5000] {
        let frame = masked_frame(true, 0x08, &bad_code.to_be_bytes(), [1, 2, 3, 4]);
        assert!(matches!(
            ws::read_frame(&mut &frame[..], &mut None),
            Err(ReadError::Protocol)
        ));
    }
    let mut bad_reason = 1000u16.to_be_bytes().to_vec();
    bad_reason.extend_from_slice(&[0xff, 0xfe]);
    let close_utf8 = masked_frame(true, 0x08, &bad_reason, [1, 2, 3, 4]);
    assert!(matches!(
        ws::read_frame(&mut &close_utf8[..], &mut None),
        Err(ReadError::InvalidUtf8)
    ));

    // Valid empty Close and valid 1000 + UTF-8 reason succeed.
    let ok_empty = masked_frame(true, 0x08, b"", [1, 2, 3, 4]);
    assert_eq!(
        ws::read_frame(&mut &ok_empty[..], &mut None).unwrap(),
        Frame::Close
    );
    let mut ok_reason = 1000u16.to_be_bytes().to_vec();
    ok_reason.extend_from_slice(b"bye");
    let ok_close = masked_frame(true, 0x08, &ok_reason, [1, 2, 3, 4]);
    assert_eq!(
        ws::read_frame(&mut &ok_close[..], &mut None).unwrap(),
        Frame::Close
    );

    // Empty continuation flood exceeds MAX_FRAGMENTS and returns TooLarge.
    let mut flood = masked_frame(false, 0x01, b"", [1, 1, 1, 1]);
    for _ in 0..=ws::MAX_FRAGMENTS {
        flood.extend(masked_frame(false, 0x00, b"", [2, 2, 2, 2]));
    }
    assert!(matches!(
        ws::read_frame(&mut &flood[..], &mut None),
        Err(ReadError::TooLarge)
    ));

    // Interleaved Ping frames must NOT reset the fragment count cap.
    let mut ping_flood = masked_frame(false, 0x01, b"a", [1, 1, 1, 1]);
    for _ in 0..=ws::MAX_FRAGMENTS {
        ping_flood.extend(masked_frame(true, 0x09, b"p", [3, 3, 3, 3]));
        ping_flood.extend(masked_frame(false, 0x00, b"b", [2, 2, 2, 2]));
    }
    let mut cur = &ping_flood[..];
    let mut pending = None;
    loop {
        match ws::read_frame(&mut cur, &mut pending) {
            Ok(Frame::Ping(_)) => continue,
            Err(ReadError::TooLarge) => break,
            other => panic!("unexpected frame outcome: {other:?}"),
        }
    }

    // `should_stop()` breaks out immediately even when buffered frames remain.
    let buffered = masked_frame(false, 0x01, b"a", [1, 2, 3, 4]);
    assert!(matches!(
        ws::read_frame_with(&mut &buffered[..], &mut None, || true),
        Err(ReadError::Eof)
    ));
}

/// What: HTTP responses emit strict CSP and browser hardening headers on both
/// `200 OK` and errors, `/tests/*` and dotfiles are blocked in `web_root`, and
/// `StaticRoots::from_data_dir` does not accept unrelated ancestor `gfx/` dirs.
/// Why: `F-08` and `F-10` prevent clickjacking, localhost probing, test/dotfile
/// exposure, and overly broad ancestor walks.
/// How: resolve blocked paths, inspect `serve_static` & `write_error` headers,
/// and test `StaticRoots::from_data_dir` on a temp dir with an unrelated `gfx/`.
#[test]
fn http_emits_security_headers_hides_tests_dotfiles_and_bounds_root_walk() {
    let root = repo_root();
    let roots = StaticRoots::new(Some(&root.join("crates/crt/web")), None, None);
    for blocked in [
        "/tests/protocol.test.mjs",
        "/tests",
        "/.swp",
        "/.env",
        "/foo.test.mjs",
        "/a:b",
    ] {
        assert!(
            matches!(http::resolve(&roots, blocked), Asset::Error(403, _)),
            "expected 403 for {blocked}"
        );
    }

    let expected_headers = [
        "content-security-policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        "cross-origin-opener-policy: same-origin",
        "permissions-policy: camera=(), microphone=(), geolocation=()",
        "x-content-type-options: nosniff",
        "x-frame-options: deny",
        "cross-origin-resource-policy: same-origin",
        "referrer-policy: no-referrer",
    ];

    let mut ok_out = Vec::new();
    http::serve_static(&mut ok_out, "HEAD", ("/", ""), &roots).unwrap();
    let ok_head = String::from_utf8(ok_out).unwrap().to_ascii_lowercase();
    for expected in expected_headers {
        assert!(
            ok_head.lines().any(|line| line == expected),
            "missing {expected:?} in:\n{ok_head}"
        );
    }

    let mut err_out = Vec::new();
    http::write_error(&mut err_out, 404, "Not Found", "").unwrap();
    let err_head = String::from_utf8(err_out).unwrap().to_ascii_lowercase();
    for expected in expected_headers {
        assert!(
            err_head.lines().any(|line| line == expected),
            "missing {expected:?} in:\n{err_head}"
        );
    }
    assert!(err_head.contains("cache-control: no-store"));

    // Unrelated ancestor with only an empty `gfx/` dir must not be adopted.
    let dir = TempDir::new("bounded-walk");
    fs::create_dir_all(dir.path().join("gfx")).unwrap();
    let fake_data = dir.path().join("a/b/c");
    fs::create_dir_all(&fake_data).unwrap();
    let discovered = StaticRoots::from_data_dir(&fake_data);
    assert!(discovered.gfx.is_none());
    assert!(discovered.web.is_none());
}

/// What: Slowloris byte-by-byte HTTP header drips hit the total `Instant`
/// deadline with `408 Request Timeout`, and partial WebSocket frames hit
/// `ws_message_deadline` instead of hanging forever.
/// Why: `F-04` defeats Slowloris request-head and partial-frame resource holds.
/// How: start `serve_on_with_timeouts` with short `http_read_timeout`, drip
/// 1 byte every 40 ms on one header line, assert `408` arrives in `< 1 s`, and
/// verify `read_frame_with_deadline` aborts stalled partial frames on budget.
#[test]
fn slowloris_header_drip_and_partial_ws_frame_hit_deadlines() {
    struct StalledAfterFirstByte {
        sent: bool,
    }
    impl Read for StalledAfterFirstByte {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.sent {
                self.sent = true;
                buf[0] = 0x81;
                return Ok(1);
            }
            thread::sleep(Duration::from_millis(15));
            Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "stalled"))
        }
    }
    let start = Instant::now();
    let mut stalled = StalledAfterFirstByte { sent: false };
    assert!(matches!(
        ws::read_frame_with_deadline(&mut stalled, &mut None, Duration::from_millis(60), || false),
        Err(ReadError::Io)
    ));
    assert!(start.elapsed() < Duration::from_secs(1));

    // Live Slowloris HTTP single-line drip defeated by total wall-clock budget.
    let dir = TempDir::new("slowloris");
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let timeouts = super::ServerTimeouts {
        http_read_timeout: Duration::from_millis(180),
        ..Default::default()
    };
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            super::serve_on_with_timeouts(
                listener,
                &mut game,
                config,
                &mut storage,
                server_shutdown,
                timeouts,
                None,
            )
            .unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let began = Instant::now();
        for &b in b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Slow: aaaaaaaaaaaaaaaa\r\n\r\n" {
            if stream.write_all(&[b]).is_err() {
                break;
            }
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(35));
            if began.elapsed() > Duration::from_millis(350) {
                break;
            }
        }
        let (status, _, _) = read_http_response(&mut stream);
        assert!(
            status.starts_with("HTTP/1.1 408 "),
            "expected 408, got: {status}"
        );
        assert!(began.elapsed() < Duration::from_secs(2));

        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// What: Server `Ping` keepalive probes idle peers and evicts silent/half-open
/// `Role::Player` sockets once `ws_idle_timeout` elapses, reclaiming the slot.
/// Why: `F-04` / `HIGH-3` prevents permanent `409 Conflict` dead-Player lockout.
/// How: start server with short ping/idle timeouts, connect a silent Player1
/// that never answers `Ping`, verify `409` while alive, confirm Player1 sees a
/// server `Ping` (`0x09`), and verify a fresh Player2 connects once evicted.
#[test]
fn dead_player_evicted_by_ping_keepalive_clears_409_lockout() {
    let dir = TempDir::new("ping-evict");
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let timeouts = super::ServerTimeouts {
        ws_ping_interval: Duration::from_millis(90),
        ws_idle_timeout: Duration::from_millis(280),
        ..Default::default()
    };
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            super::serve_on_with_timeouts(
                listener,
                &mut game,
                config,
                &mut storage,
                server_shutdown,
                timeouts,
                None,
            )
            .unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        let mut silent_player = WsClient::connect(addr, "/ws?role=player").unwrap();
        assert_eq!(silent_player.recv_json()["role"], "player");

        // Immediately while alive, a second player gets 409 Conflict.
        let err = WsClient::connect(addr, "/ws?role=player").err().unwrap();
        assert!(err.starts_with("HTTP/1.1 409 "), "{err}");

        // Silent player receives server Ping (0x09) and ignores it.
        let (op, _) = silent_player.recv_raw();
        assert_eq!(op, 0x09, "expected server keepalive Ping");

        // After ws_idle_timeout, silent player is evicted and Player2 succeeds.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut recovered = None;
        while Instant::now() < deadline {
            if let Ok(client) = WsClient::connect(addr, "/ws?role=player") {
                recovered = Some(client);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let mut player2 = recovered.expect("dead player must be evicted to clear 409 lockout");
        assert_eq!(player2.recv_json()["role"], "player");
        player2.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player2.recv_json();
        server.join().unwrap();
    });
}

/// Checks: `shift_viewers_after_stall` advances `last_seen_ms` by a server
/// stall duration exceeding `ws_ping_interval` and schedules an immediate ping,
/// keeping a responsive client alive while leaving prior silence intact.
/// Why: #360 dropped responsive players with 1006 after a >45s synchronous wait.
/// How: simulate a 73s stall on one viewer active at 44s and one silent since 4s.
#[test]
fn shift_viewers_after_stall_preserves_live_and_ages_silent() {
    let started = Instant::now();
    let timeouts = super::ServerTimeouts::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let make_viewer = |seen_ms: u64| {
        let sock = TcpStream::connect(addr).unwrap();
        let _ = listener.accept().unwrap();
        super::Viewer {
            role: super::Role::Player,
            language: crate::view::Language::En,
            out_tx: None,
            socket: sock,
            encoder: super::SceneEncoder::new(),
            last_seen_ms: Arc::new(std::sync::atomic::AtomicU64::new(seen_ms)),
            last_ping: started,
            refused_commands: 0,
            graceful_close: false,
        }
    };
    let mut viewers = std::collections::BTreeMap::new();
    viewers.insert(1, make_viewer(44_000));
    viewers.insert(2, make_viewer(4_000));
    let after = started + Duration::from_secs(117);
    super::shift_viewers_after_stall(
        &mut viewers,
        Duration::from_secs(73),
        after,
        started,
        &timeouts,
    );
    assert_eq!(viewers[&1].last_seen_ms.load(Ordering::Acquire), 117_000);
    assert_eq!(viewers[&2].last_seen_ms.load(Ordering::Acquire), 77_000);
    assert!(after.duration_since(viewers[&1].last_ping) >= timeouts.ws_ping_interval);
    assert!(after.duration_since(viewers[&2].last_ping) >= timeouts.ws_ping_interval);
}

/// What: Stalled `?role=watch` sockets never block the main loop, and malformed
/// JSON, refused watcher commands, and no-op `Language` frames do NOT trigger
/// redundant `Snapshot::new` builds.
/// Why: `F-05` / `HIGH-1` / `HIGH-2` eliminate slow-reader head-of-line freezes
/// and snapshot-rebuild amplification.
/// How: attach a `snapshot_builds` counter, send no-op `Language`, refused
/// watcher command, and malformed watcher JSON asserting 0 extra builds and
/// `1003` close on malformed JSON, then stop reading on a stalled watcher while
/// completing 20 consecutive Player turns in `< 2 s`.
#[test]
fn slow_watcher_and_watcher_abuse_do_not_freeze_player_or_rebuild_snapshots() {
    let dir = TempDir::new("slow-watcher");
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: false,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let builds = Arc::new(AtomicUsize::new(0));
    let timeouts = super::ServerTimeouts {
        ws_write_deadline: Duration::from_millis(250),
        ..Default::default()
    };
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server_builds = Arc::clone(&builds);
        let server = scope.spawn(move || {
            super::serve_on_with_timeouts(
                listener,
                &mut game,
                config,
                &mut storage,
                server_shutdown,
                timeouts,
                Some(server_builds),
            )
            .unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        let mut player = WsClient::connect(addr, "/ws?role=player").unwrap();
        let _ = player.recv_json();
        let mut stalled_watch = WsClient::connect(addr, "/ws?role=watch").unwrap();
        let _ = stalled_watch.recv_json();
        let mut abusive_watch = WsClient::connect(addr, "/ws?role=watch").unwrap();
        let _ = abusive_watch.recv_json();

        // All 3 connects share the single cached initial Snapshot.
        let baseline_builds = builds.load(Ordering::Relaxed);
        assert_eq!(
            baseline_builds, 1,
            "initial welcomes must share cached snapshot"
        );

        // No-op Language frame (already default `ko`) must NOT rebuild Snapshot.
        abusive_watch.send_json(&json!({"type": "language", "language": "ko"}));
        assert_eq!(abusive_watch.recv_json()["snapshot"]["language"], "ko");
        assert_eq!(builds.load(Ordering::Relaxed), baseline_builds);

        // Refused watcher command must NOT rebuild Snapshot.
        abusive_watch.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        assert_eq!(abusive_watch.recv_json()["type"], "refused");
        assert_eq!(builds.load(Ordering::Relaxed), baseline_builds);

        // Malformed JSON from watcher must close with 1003 and NOT rebuild Snapshot.
        let bad_frame = masked_frame(true, 0x01, b"{bad json", [7, 7, 7, 7]);
        abusive_watch.stream.write_all(&bad_frame).unwrap();
        abusive_watch.stream.flush().unwrap();
        let (close_op, close_body) = abusive_watch.recv_raw();
        assert_eq!(close_op, 0x08);
        assert_eq!(u16::from_be_bytes([close_body[0], close_body[1]]), 1003);
        assert_eq!(
            std::str::from_utf8(&close_body[2..]).unwrap(),
            "unsupported command"
        );
        assert_eq!(builds.load(Ordering::Relaxed), baseline_builds);

        // Now stop reading on `stalled_watch` completely and hammer 20 Player turns.
        // The main loop must remain responsive (zero WRITE_TIMEOUT head-of-line stall).
        let started = Instant::now();
        for _ in 0..20 {
            player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
            let msg = player.recv_json();
            assert_eq!(msg["type"], "snapshot");
            assert_eq!(msg["reply"], "done");
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "stalled watcher slowed player turns: {:?}",
            started.elapsed()
        );

        drop(stalled_watch);
        player.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player.recv_json();
        server.join().unwrap();
    });
}

/// What: `?role=watch` spectators have `hud.seed` omitted and the decimal seed
/// scrubbed from `screen` (including `Mode::Rest`), while `Role::Player` keeps
/// its exact `hud.seed`.
/// Why: `MEDIUM-5` prevents spectators from reconstructing unseen map/loot RNG.
/// How: start a campaign with a unique 15-digit seed, connect Player and Watch,
/// check `Welcome` and `~` (`Mode::Rest`) broadcasts for both roles.
#[test]
fn watcher_snapshots_redact_rng_seed_while_player_keeps_hud_seed() {
    let seed = 987_654_321_012_345u64;
    let seed_str = seed.to_string();
    let dir = TempDir::new("seed-redact");
    let manual_path = dir.path().join("manual.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps) = crate::client::tests::checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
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
        allowed_hosts: AllowedHosts::default(),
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
        let p_welcome = player.recv_json();
        assert_eq!(p_welcome["snapshot"]["hud"]["seed"], seed);

        let mut watch = WsClient::connect(addr, "/ws?role=watch").unwrap();
        let w_welcome = watch.recv_json();
        assert!(
            w_welcome["snapshot"]["hud"].get("seed").is_none(),
            "watcher welcome leaked hud.seed: {}",
            w_welcome["snapshot"]["hud"]
        );
        assert!(
            !w_welcome.to_string().contains(&seed_str),
            "watcher welcome leaked seed string in payload"
        );

        // Open Rest panel (`~`), which displays `Seed <seed>` in `screen.body`.
        player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "~"}}));
        let p_rest = player.recv_json();
        let w_rest = watch.recv_json();
        assert_eq!(p_rest["snapshot"]["hud"]["seed"], seed);
        assert!(w_rest["snapshot"]["hud"].get("seed").is_none());
        assert!(
            !w_rest.to_string().contains(&seed_str),
            "watcher rest panel leaked seed string in screen"
        );

        player.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = player.recv_json();
        let _ = watch.recv_json();
        server.join().unwrap();
    });
}

/// Confirm the default and IPv4/IPv6 loopback work without extra consent.
/// Check wildcard and non-local policy as values so no network listener is opened.
#[test]
fn web_bind_requires_explicit_consent_outside_loopback() {
    use super::WebBind;

    assert_eq!(WebBind::from_cli(None, false), Ok(None));
    assert!(WebBind::from_cli(None, true).is_err());
    for raw in [
        super::DEFAULT_ADDR,
        "127.0.0.1:0",
        "127.0.0.2:80",
        "[::1]:0",
    ] {
        let addr = raw.parse().unwrap();
        for consent in [false, true] {
            assert_eq!(
                WebBind::from_cli(Some(addr), consent),
                Ok(Some(WebBind(addr)))
            );
        }
    }
    for raw in [
        "0.0.0.0:0",
        "[::]:8080",
        "192.0.2.1:8080",
        "[2001:db8::1]:0",
    ] {
        let addr = raw.parse().unwrap();
        let error = WebBind::from_cli(Some(addr), false).unwrap_err();
        for message in [error.en, error.ko] {
            assert!(message.contains("--web-allow-remote") && message.contains("TLS"));
        }
        assert_eq!(WebBind::from_cli(Some(addr), true), Ok(Some(WebBind(addr))));
    }
}

/// What: non-loopback bindings emit a clear warning, `parse_role` rejects
/// unknown/cased/duplicate query keys, and `ScopeShutdown` flips `shutdown` on
/// panic unwind so `thread::scope` never deadlocks.
/// Why: covers `F-06`, `LOW-1`, and `MEDIUM-3`.
/// How: unit-test `non_loopback_warning`, `parse_role`, and a `catch_unwind`
/// block with `ScopeShutdown` + a spawned polling worker inside `thread::scope`.
#[test]
fn non_loopback_warning_parse_role_strictness_and_scope_shutdown_guard() {
    assert!(super::non_loopback_warning("127.0.0.1:8080".parse().unwrap()).is_none());
    assert!(super::non_loopback_warning("[::1]:8080".parse().unwrap()).is_none());
    let warn_v4 = super::non_loopback_warning("0.0.0.0:8080".parse().unwrap()).unwrap();
    assert!(warn_v4.contains("non-loopback") && warn_v4.contains("without authentication"));
    assert!(super::non_loopback_warning("192.168.1.5:8080".parse().unwrap()).is_some());

    assert_eq!(super::parse_role("").unwrap(), super::Role::Player);
    assert_eq!(
        super::parse_role("role=player").unwrap(),
        super::Role::Player
    );
    assert_eq!(super::parse_role("role=watch").unwrap(), super::Role::Watch);
    for bad in [
        "Role=watch",
        "ROLE=watch",
        "%72ole=watch",
        "watch=1",
        "role=watch&extra=1",
        "role=watch&role=player",
        "role=Watch",
        "&role=watch",
    ] {
        assert_eq!(super::parse_role(bad).unwrap_err().0, 400, "query={bad:?}");
    }

    // MEDIUM-3: ScopeShutdown guarantees worker threads wake & exit on unwind.
    let shutdown = Arc::new(AtomicBool::new(false));
    let worker_exited = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        thread::scope(|scope| {
            let _guard = super::ScopeShutdown(&shutdown);
            let s = Arc::clone(&shutdown);
            let exited = Arc::clone(&worker_exited);
            scope.spawn(move || {
                while !s.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(5));
                }
                exited.store(true, Ordering::Release);
            });
            panic!("simulated main-loop unwind");
        });
    }));
    assert!(caught.is_err());
    assert!(shutdown.load(Ordering::Acquire));
    assert!(worker_exited.load(Ordering::Acquire));
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// What: Player disconnect skips redundant disk flushes when no new actions
/// occurred, and rapid manual `Save` spam over WebSocket is throttled cleanly.
/// Why: `MEDIUM-4` stops disconnect-loop and save-spam fsync amplification.
/// How: disconnect once after 1 turn to write `manual.save`, then reconnect
/// and disconnect twice without actions verifying file mtime stays unchanged;
/// then send two back-to-back `Save` commands within `min_save_interval` and
/// verify the second is refused (`not_now`) while a save after the cooldown
/// succeeds.
#[test]
fn disconnect_skips_redundant_save_and_throttles_manual_save_spam() {
    let dir = TempDir::new("save-throttle");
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: true,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let timeouts = super::ServerTimeouts {
        min_save_interval: Duration::from_millis(300),
        ..Default::default()
    };
    thread::scope(|scope| {
        let server_shutdown = Arc::clone(&shutdown);
        let server = scope.spawn(move || {
            super::serve_on_with_timeouts(
                listener,
                &mut game,
                config,
                &mut storage,
                server_shutdown,
                timeouts,
                None,
            )
            .unwrap();
        });
        let _stop_on_exit = DropShutdown(Arc::clone(&shutdown));

        let mut p1 = WsClient::connect(addr, "/ws?role=player").unwrap();
        let _ = p1.recv_json();
        p1.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        let _ = p1.recv_json();
        p1.send_close();
        drop(p1);
        let mut p2 = reconnect_player(addr);
        let initial = fs::read(&manual_path).unwrap();
        let first_mtime = fs::metadata(&manual_path).unwrap().modified().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&initial).unwrap()["game"]["actions"],
            "5"
        );

        for _ in 0..2 {
            p2.send_close();
            drop(p2);
            p2 = reconnect_player(addr);
            assert_eq!(
                fs::metadata(&manual_path).unwrap().modified().unwrap(),
                first_mtime,
                "disconnect without new actions must not rewrite manual.save"
            );
            assert_eq!(fs::read(&manual_path).unwrap(), initial);
            assert!(!dir.path().join("manual.save.bak").exists());
        }

        // Back-to-back manual Save spam is throttled cleanly.
        p2.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
        let s1 = p2.recv_json();
        assert_eq!(s1["type"], "snapshot");
        assert_eq!(s1["reply"], "done");

        p2.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
        let s2 = p2.recv_json();
        assert_eq!(s2["type"], "refused");
        assert_eq!(s2["code"], "not_now");

        thread::sleep(Duration::from_millis(320));
        p2.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
        let s3 = p2.recv_json();
        assert_eq!(s3["type"], "snapshot");
        assert_eq!(s3["reply"], "done");

        p2.send_json(&json!({"type": "command", "command": {"cmd": "quit"}}));
        let _ = p2.recv_json();
        server.join().unwrap();
    });
}

/// Checks `AllowedHosts::parse_with_invalid` accepts valid domains, mapped ports,
/// IPv4/IPv6 literals with case-folding and deduplication, and rejects wildcards,
/// schemes, paths, invalid ports, and malformed DNS labels.
///
/// Why: `CRT_WEB_ALLOWED_HOSTS` relaxes DNS-rebinding checks only for explicitly
/// configured authorities, so malformed entries must fail closed.
#[test]
fn allowed_hosts_parse_rejects_wildcards_schemes_and_paths() {
    let (allowed, invalid) = http::AllowedHosts::parse_with_invalid(
        "CRT.Example.com, crt.example.com, localhost:18080, [::1]:18080, 192.168.1.5:18080, \
         , *, *.example.com, https://crt.example.com, crt.example.com/path, \
         crt.example.com:0, crt.example.com:08080, -bad.example, bad..example, bad.example.",
    );
    assert!(allowed.matches("crt.example.com"));
    assert!(allowed.matches("CRT.EXAMPLE.COM"));
    assert!(allowed.matches("localhost:18080"));
    assert!(allowed.matches("[::1]:18080"));
    assert!(allowed.matches("192.168.1.5:18080"));
    assert!(!allowed.matches("evil.example"));
    assert!(!allowed.matches("sub.crt.example.com"));
    assert!(!allowed.matches("localhost:9999"));
    assert_eq!(
        invalid,
        vec![
            "*",
            "*.example.com",
            "https://crt.example.com",
            "crt.example.com/path",
            "crt.example.com:0",
            "crt.example.com:08080",
            "-bad.example",
            "bad..example",
            "bad.example.",
        ]
    );
}

/// Checks a live `serve_on` server configured with `AllowedHosts` serves HTTP and
/// WebSocket upgrades for listed proxy domains and mapped ports while still
/// rejecting unlisted hosts and cross-origin WebSocket handshakes with 403.
///
/// Why: containerized and reverse-proxied deployments send external `Host` and
/// `Origin` values that differ from the bound socket address.
#[test]
fn allowed_hosts_accepts_proxied_domain_and_mapped_port_for_http_and_ws() {
    let dir = TempDir::new("allowed-hosts");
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
        roots: StaticRoots::from_data_dir(&data_dir),
        allowed_hosts: AllowedHosts::parse("crt.example.com,localhost:18080"),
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

        let (st, _, _) = http_request(
            addr,
            "GET / HTTP/1.1\r\nHost: crt.example.com\r\nConnection: close\r\n\r\n",
        );
        assert!(st.starts_with("HTTP/1.1 200 "), "got {st}");

        let (st, _, _) = http_request(
            addr,
            "GET / HTTP/1.1\r\nHost: localhost:18080\r\nConnection: close\r\n\r\n",
        );
        assert!(st.starts_with("HTTP/1.1 200 "), "got {st}");

        let (st, _, _) = http_request(
            addr,
            "GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
        );
        assert!(st.starts_with("HTTP/1.1 403 "), "got {st}");

        let (st, _, _) = http_request(
            addr,
            "GET /ws?role=player HTTP/1.1\r\n\
             Host: crt.example.com\r\n\
             Origin: https://evil.example\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n",
        );
        assert!(st.starts_with("HTTP/1.1 403 "), "got {st}");

        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(
                b"GET /ws?role=player HTTP/1.1\r\n\
                  Host: crt.example.com\r\n\
                  Origin: https://crt.example.com\r\n\
                  Upgrade: websocket\r\n\
                  Connection: Upgrade\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\r\n",
            )
            .unwrap();
        stream.flush().unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut buf).unwrap();
            head.push(buf[0]);
            assert!(head.len() < 4096);
        }
        let head_str = String::from_utf8(head).unwrap();
        assert!(head_str.starts_with("HTTP/1.1 101 "), "got {head_str}");
        let (opcode, payload) = read_server_frame(&mut stream);
        assert_eq!(opcode, 0x01);
        let welcome: Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(welcome["type"], "welcome");
        let close = masked_frame(true, 0x08, &1000u16.to_be_bytes(), [1, 2, 3, 4]);
        let _ = stream.write_all(&close);
        let _ = stream.flush();
        drop(stream);

        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
    });
}

/// What: disconnecting while Slot 2 is active flushes to `manual.save.slot2`
/// without overwriting Slot 1 (`manual.save`).
/// Why: `SIGTERM` and disconnect flushes previously wrote to `storage.manual`
/// (Slot 1), clobbering the user's primary save when playing from Slots 2–4.
/// How: start a live server, save Slot 1, switch to and save Slot 2, advance
/// time, disconnect the player, and assert Slot 1 bytes match the original save
/// while Slot 2 bytes changed. Check again after the server stops so a second
/// flush cannot silently rotate Slot 1 or roll back the latest turn.
#[test]
fn disconnect_flush_on_slot2_preserves_slot1() {
    let dir = TempDir::new("flush-slot2");
    let manual_path = dir.path().join("manual.save");
    let slot2_path = dir.path().join("manual.save.slot2");
    let auto_path = dir.path().join("auto.save");
    let data_dir = repo_root().join("data/json");
    let (data, maps, mut game) = new_campaign();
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
        allowed_hosts: AllowedHosts::default(),
        languages: Languages::new(&data_dir, None),
        locale: None,
        save_on_exit: true,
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
        let _welcome = player.recv_json();

        // Save initial state to Slot 1.
        player.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
        assert_eq!(player.recv_json()["reply"], "done");
        let slot1_before = fs::read(&manual_path).unwrap();

        // Select Slot 2, save it, advance one wait turn, and disconnect.
        player.send_json(&json!({"type": "command", "command": {"cmd": "slot", "index": 1}}));
        let _ = player.recv_json();
        player.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
        assert_eq!(player.recv_json()["reply"], "done");
        let slot2_initial = fs::read(&slot2_path).unwrap();

        player.send_json(&json!({"type": "command", "command": {"cmd": "key", "key": "5"}}));
        let _ = player.recv_json();
        player.send_close();
        drop(player);

        let _reconnected = reconnect_player(addr);
        let slot1_after = fs::read(&manual_path).unwrap();
        let slot2_after = fs::read(&slot2_path).unwrap();
        assert_eq!(slot1_after, slot1_before, "Slot 1 must stay untouched");
        assert_ne!(slot2_after, slot2_initial, "Slot 2 must receive flush");
        assert_eq!(
            serde_json::from_slice::<Value>(&slot2_after).unwrap()["game"]["actions"],
            "5"
        );
        assert_eq!(fs::read(&auto_path).unwrap(), slot2_after);

        shutdown.store(true, Ordering::Release);
        server.join().unwrap();
        assert_eq!(fs::read(&manual_path).unwrap(), slot1_before);
        assert!(!dir.path().join("manual.save.bak").exists());
        assert_eq!(fs::read(&slot2_path).unwrap(), slot2_after);
        assert_eq!(fs::read(&auto_path).unwrap(), slot2_after);
    });
}

/// Checks that additive BN HUD fields (`limbs`, `stats`, `morale`, `focus`,
/// `pain`, `needs_status`, `env`, `place`, `overmap_mini`, `nearby`, `messages`)
/// populate cleanly in both KO and EN while honoring `shows_exact_time`,
/// `shows_temperature`, `is_deaf`, and visibility (`can_see_monster`) gating.
#[test]
fn snapshot_exposes_additive_bn_hud_fields_and_respects_privacy() {
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
    };
    let (_, _, mut game) = new_campaign();
    let en = Snapshot::new(&game, Status::default(), Language::En);
    let ko = Snapshot::new(&game, Status::default(), Language::Ko);
    let en_json = serde_json::to_value(&en).unwrap();
    let ko_json = serde_json::to_value(&ko).unwrap();

    if game.mission.world.injuries().is_some() {
        let limb_ids: Vec<&str> = en.hud.limbs.iter().map(|l| l.id).collect();
        assert_eq!(
            limb_ids,
            ["torso", "head", "arm_l", "arm_r", "leg_l", "leg_r"]
        );
        assert_eq!(ko.hud.limbs.len(), 6);
    }
    assert!(en.hud.stats.is_some());
    assert!(en.hud.morale.is_some());
    assert!(en.hud.focus.is_some());
    assert!(en.hud.effective_focus.is_some());
    assert!(en.hud.pain.is_some());
    assert!(en.hud.move_cost.is_some());
    assert!(en.hud.place.is_some());

    let en_needs = en.hud.needs_status.as_ref().expect("needs_status present");
    let ko_needs = ko.hud.needs_status.as_ref().expect("needs_status present");
    assert!(!en_needs.hunger.text.is_empty());
    assert_ne!(en_needs.hunger.text, ko_needs.hunger.text);

    let env = en.hud.env.as_ref().expect("env present");
    assert_eq!(env.has_watch, en.hud.clock.is_some());
    if !game.mission.world.shows_temperature() {
        assert_eq!(env.temp_c, None);
    }
    assert!(en_json["hud"]["env"].get("hour").is_none());
    assert!(en_json["hud"]["env"].get("minute").is_none());
    assert!(en_json["hud"]["env"].get("second").is_none());
    assert!(ko_json["hud"]["place"]["label"].is_string());

    let mini = en.overmap_mini.as_ref().expect("overmap_mini present");
    assert_eq!(mini.width, 5);
    assert_eq!(mini.height, 5);
    assert_eq!(mini.tiles.len(), 25);
    assert_eq!(mini.tiles.iter().filter(|t| t.here).count(), 1);

    // Spawn one unseen monster behind smoke and ensure it stays out of `nearby`.
    let player_at = game.mission.world.player();
    let hidden_at = Point {
        x: player_at.x.saturating_add(2),
        y: player_at.y,
    };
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
            let _ = game
                .mission
                .world
                .add_field(at, crt_core::FieldKind::Smoke, 3);
        }
    }
    game.mission
        .world
        .spawn_monster(hidden_at, "mon_zombie")
        .unwrap();
    assert!(!game.mission.world.can_see(hidden_at));

    // Deafening suppresses `hud.sound` and sets `hud.deaf = Some(true)`.
    game.mission.world.deafen(600).unwrap();
    let muted = Snapshot::new(&game, Status::default(), Language::En);
    assert!(
        !muted.nearby.iter().any(|e| e.dx == 2 && e.dy == 0),
        "hidden monster leaked into nearby: {:?}",
        muted.nearby
    );
    assert_eq!(muted.hud.sound, None);
    assert_eq!(muted.hud.deaf, Some(true));
}

/// What: a watcher gets the blasts of the player's frame, and only on squares
/// that the survivor sees. Why: `heard` goes to every role as it is, so it may
/// hold no hidden square. How: hold an EMP grenade indoors until it goes off,
/// then encode the frame for both roles.
#[test]
fn a_watcher_gets_only_the_seen_squares_of_a_blast() {
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
    };

    let (data, _, mut game) = new_campaign();
    let world = &mut game.mission.world;
    let kind = data.item_kind("grenade_emp").unwrap();
    let bomb = world.give_starting_item(kind).unwrap();
    let uses = world.item_uses();
    let pin = uses.iter().find(|it| it.item == bomb).unwrap();
    let slot = pin.slot;
    world.use_item(bomb, slot).unwrap();
    assert!(world.fuse_burning(bomb));
    while game.mission.world.fuse_burning(bomb) {
        game.replay(".").unwrap();
    }
    let world = &game.mission.world;
    let [blast] = world.blast_sights() else {
        panic!("{:?}", world.blast_sights());
    };
    assert!(blast.squares.iter().all(|&at| world.can_see(at)));
    let snap = Snapshot::new(&game, Status::default(), Language::En);
    let frame = |watcher| {
        let mut encoder = super::delta::SceneEncoder::new();
        let frame = serde_json::to_value(encoder.encode_for_role(&snap, watcher)).unwrap();
        frame["heard"].clone()
    };
    let watched = frame(true);
    assert_eq!(watched, frame(false));
    let sent = watched["blasts"][0]["squares"].as_array().unwrap();
    assert_eq!(sent.len(), blast.squares.len());
}

/// What: the frame after a deadly blast shows it to both roles, and tells a
/// watcher nothing that the frames of a living survivor do not. Why: the last
/// blast must be seen, but a death must not open hidden places. How: hold three
/// grenades until one kills, and compare the frames before and after.
#[test]
fn a_deadly_blast_is_sent_without_hidden_squares() {
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
    };

    let (data, _, mut game) = new_campaign();
    let world = &mut game.mission.world;
    let kind = data.item_kind("grenade").unwrap();
    for _ in 0..3 {
        let bomb = world.give_starting_item(kind).unwrap();
        let slot = world
            .item_uses()
            .iter()
            .find(|it| it.item == bomb)
            .unwrap()
            .slot;
        world.use_item(bomb, slot).unwrap();
    }
    let frame = |game: &_, watcher| {
        let snap = Snapshot::new(game, Status::default(), Language::En);
        let mut encoder = super::delta::SceneEncoder::new();
        serde_json::to_value(encoder.encode_for_role(&snap, watcher)).unwrap()
    };
    let mut alive = frame(&game, true);
    while game.mission.world.hp() > 0 {
        alive = frame(&game, true);
        game.replay(".").unwrap();
    }
    assert!(game.mission.phase.finished());
    let world = &game.mission.world;
    assert!(!world.blast_sights().is_empty());
    for blast in world.blast_sights() {
        let all = blast.squares.iter().chain(&blast.fragments);
        assert!(all.clone().any(|&at| at == blast.center));
    }
    let [player, watched] = [false, true].map(|watcher| frame(&game, watcher));
    assert_eq!(watched["heard"], player["heard"]);
    let sent = watched["heard"]["blasts"].as_array().unwrap();
    assert_eq!(sent.len(), world.blast_sights().len());
    assert!(watched["heard"]["action"].as_u64() > alive["heard"]["action"].as_u64());
    let keys = |frame: &serde_json::Value| -> Vec<String> {
        frame.as_object().unwrap().keys().cloned().collect()
    };
    // What was destroyed in sight and the wounds are sent in life as well.
    let mut old = keys(&alive);
    old.extend(["blast_toll", "injuries_alert"].map(String::from));
    let new: Vec<_> = keys(&watched)
        .into_iter()
        .filter(|k| !old.contains(k))
        .collect();
    assert_eq!(new, Vec::<String>::new());
}

/// Check both sides of JavaScript's safe integer limit in full and incremental
/// frames. The player can copy every digit, while watchers get no world seed.
#[test]
fn web_seed_is_lossless_for_players_only() {
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
    };

    let (_, _, game) = new_campaign();
    let mut snap = Snapshot::new(&game, Status::default(), Language::En);
    let mut player = super::delta::SceneEncoder::new();
    let mut watch = super::delta::SceneEncoder::new();
    let safe = 9_007_199_254_740_991_u64;
    for seed in [u64::MAX, safe, safe + 1, safe + 2] {
        snap.hud.seed = Some(seed);
        let frame = serde_json::to_value(player.encode_for_role(&snap, false)).unwrap();
        if seed == safe {
            assert_eq!(frame["hud"]["seed"], seed);
        } else {
            assert_eq!(frame["hud"]["seed"], seed.to_string());
        }
        let redacted = serde_json::to_value(watch.encode_for_role(&snap, true)).unwrap();
        assert!(redacted["hud"].get("seed").is_none());
        assert!(!redacted.to_string().contains(&seed.to_string()));
    }
}

/// Opening the shelter curtains changes the Enter menu on the next frame.
/// Neither browsing directions nor receiving a spectator delta may expose
/// another actionable menu or spend a turn.
#[test]
fn scenario_action_suggestions_follow_curtains_and_stay_private() {
    use crate::{
        client::{
            status::Status,
            tests::{window_shelter, Table},
            Command, Input,
        },
        view::{snapshot::Snapshot, Language},
        web::delta::SceneEncoder,
    };
    let mut game = window_shelter();
    let mut table = Table::new(&game);
    let mut player = SceneEncoder::new();
    let mut watch = SceneEncoder::new();
    let mut check = |game: &Session, lang, expected: &[&str]| {
        let snap = Snapshot::for_web(game, Status::default(), lang);
        let playing = serde_json::to_value(player.encode(&snap)).unwrap();
        let watching = serde_json::to_value(watch.encode_for_role(&snap, true)).unwrap();
        assert!(watching.get("suggested_actions").is_none());
        if expected.is_empty() {
            assert!(playing.get("suggested_actions").is_none());
        } else {
            assert_eq!(playing["suggested_actions"], json!(expected));
        }
    };
    let action = |id: &str| Command::Action { id: id.into() };
    let start = ["examine", "open"];
    check(&game, Language::En, &start);
    check(&game, Language::Ko, &start);
    assert!(Snapshot::new(&game, Status::default(), Language::En)
        .suggested_actions
        .is_empty());
    table.done(action("examine"), &mut game);
    assert!(game.choosing_adjacent());
    check(&game, Language::En, &[]);
    table.press(Input::Esc, &mut game);
    table.done(Command::Restart {}, &mut game);
    check(&game, Language::En, &[]);
    table.done(Command::Answer { yes: false }, &mut game);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    table.done(action("open"), &mut game);
    check(&game, Language::Ko, &["examine", "close", "open"]);
    table.done(action("close"), &mut game);
    check(&game, Language::En, &start);
    assert_eq!(game.commands(), "o6c6");
}

/// The status line told of an open window when only its curtains moved. BN
/// moves the curtains first and the glass second. Open and close both layers
/// of a shelter window and read the line in both languages.
#[test]
fn the_status_line_tells_the_curtains_from_the_glass() {
    use crate::{
        client::{status::Status, tests::window_shelter},
        view::{snapshot::Snapshot, Language},
    };
    let mut game = window_shelter();
    for (keys, ko, en) in [
        ("o6", "커튼을 젖혔습니다.", "Opened the curtains."),
        ("o6", "창문을 열었습니다.", "Opened the window."),
        ("c6", "창문을 닫았습니다.", "Closed the window."),
        ("c6", "커튼을 닫았습니다.", "Closed the curtains."),
    ] {
        game.replay(keys).unwrap();
        for (lang, text) in [(Language::Ko, ko), (Language::En, en)] {
            let snap = Snapshot::for_web(&game, Status::default(), lang);
            let line = snap.hud.message.unwrap_or_default();
            assert!(line.trim_start().starts_with(text), "{line}");
        }
    }
}

/// Older campaigns print private notes directly on both maps. A spectator
/// must see exactly the terrain and labels from before the note was added.
#[test]
fn legacy_overmap_notes_are_private_after_reload() {
    use crate::{
        checkpoint,
        client::status::Status,
        controls::Mode,
        view::{snapshot::Snapshot, Language},
        web::delta::SceneEncoder,
    };
    use crt_core::Direction;
    let (catalog, maps, mut game) = new_campaign();
    let east = game
        .mission
        .region_coord()
        .neighbor(Direction::East)
        .unwrap();
    let wire = |game: &Session, watch| {
        let snapshot = Snapshot::for_web(game, Status::default(), Language::En);
        serde_json::to_value(SceneEncoder::new().encode_for_role(&snapshot, watch)).unwrap()
    };
    game.mode = Mode::Overmap;
    let before = wire(&game, true);
    game.set_map_note(east, '$', "private-cache".into())
        .unwrap();
    let bytes = checkpoint::encode(catalog, &game).unwrap();
    let mut loaded = checkpoint::decode_with_maps(&bytes, catalog, maps).unwrap();
    loaded.mode = Mode::Overmap;
    let owner = wire(&loaded, false);
    let watch = wire(&loaded, true);
    for key in ["screen", "overmap_mini"] {
        assert!(owner[key].to_string().contains("private-cache"));
        assert_eq!(watch[key], before[key], "{key}");
    }
    assert!(!watch.to_string().contains("private-cache"));
    loaded.mode = Mode::Move;
    assert_eq!(wire(&loaded, true)["overmap_mini"], before["overmap_mini"]);
}

/// Checks that `SceneEncoder::encode_for_role(..., true)` scrubs seed tokens
/// from `hud.seed`, `messages[].text`, and `overmap_mini.tiles[].label` while
/// leaving the player's own encoding intact.
#[test]
fn wire_snapshot_redacts_seed_in_messages_and_overmap_mini() {
    use crate::{
        client::status::Status,
        view::{
            marks::Tone,
            snapshot::{LogEntry, OvermapMini, OvermapTile, Snapshot},
            Language,
        },
    };
    let (_, _, game) = new_campaign();
    let mut snap = Snapshot::new(&game, Status::default(), Language::En);
    let seed = snap.hud.seed.expect("campaign has seed");
    let en_tok = format!("Seed {seed}");
    let ko_tok = format!("시드 {seed}");
    snap.messages.push(LogEntry {
        at: 0,
        id: 1,
        count: 1,
        tone: Tone::Warn,
        age: crate::view::snapshot::Age::New,
        text: format!("Note {en_tok} and {ko_tok}"),
    });
    snap.overmap_mini = Some(OvermapMini {
        kind: "campaign",
        width: 1,
        height: 1,
        tiles: vec![OvermapTile {
            x: 0,
            y: 0,
            glyph: '@',
            tone: Tone::Warn,
            fg: None,
            bg: None,
            label: Some(format!("Camp {en_tok}")),
            here: true,
            target: false,
            mapped: true,
        }],
    });

    let mut player_enc = super::delta::SceneEncoder::new();
    let player_json = serde_json::to_value(player_enc.encode_for_role(&snap, false)).unwrap();
    assert_eq!(player_json["hud"]["seed"], seed);
    assert!(player_json["messages"][0]["text"]
        .as_str()
        .unwrap()
        .contains(&en_tok));

    let mut watch_enc = super::delta::SceneEncoder::new();
    let watch_json = serde_json::to_value(watch_enc.encode_for_role(&snap, true)).unwrap();
    assert!(watch_json["hud"].get("seed").is_none());
    let serialized = watch_json.to_string();
    assert!(
        !serialized.contains(&en_tok),
        "leaked EN seed in {serialized}"
    );
    assert!(
        !serialized.contains(&ko_tok),
        "leaked KO seed in {serialized}"
    );
}

/// Checks that `Snapshot.messages` emits at most the latest 40 history entries
/// in oldest-first order (ascending `id`), keeping incremental WS frames bounded.
#[test]
fn snapshot_messages_are_oldest_first_and_capped_at_40() {
    use crate::{
        client::status::Status,
        messages::{Message, Told},
        view::{marks::Tone, snapshot::Snapshot, Language},
    };
    let (_, _, mut game) = new_campaign();
    for i in 1..=45u32 {
        game.history.expect(Told::Result);
        game.tell(Message::new(
            Tone::Plain,
            &format!("메시지 {i}"),
            &format!("msg-{i}"),
        ));
        game.remember();
    }
    let snap = Snapshot::new(&game, Status::default(), Language::En);
    assert_eq!(snap.messages.len(), 40);
    assert_eq!(snap.messages.first().unwrap().text, "msg-6");
    assert_eq!(snap.messages.last().unwrap().text, "msg-45");
    assert!(snap.messages.windows(2).all(|w| w[0].id < w[1].id));
}

/// Checks that `hud.carry` mirrors `world.load()` and `character_sheet` is
/// omitted on map turns but populated with stats, encumbrance, speed, skills,
/// and traits when `Mode::Character` is open.
#[test]
fn snapshot_exposes_carry_load_and_on_demand_character_sheet() {
    use crate::{
        client::status::Status,
        controls::Mode,
        view::{snapshot::Snapshot, Language},
    };
    let (_, _, mut game) = new_campaign();
    let map_snap = Snapshot::new(&game, Status::default(), Language::Ko);
    let carry = map_snap.hud.carry.expect("hud.carry present");
    let expected = game.mission.world.load();
    assert_eq!(carry.weight_mg, expected.weight_mg);
    assert_eq!(carry.capacity_mg, expected.capacity_mg);
    assert_eq!(carry.volume_ml, expected.volume_ml);
    assert_eq!(carry.storage_ml, expected.storage_ml);
    assert!(
        map_snap.character_sheet.is_none(),
        "character_sheet must stay None on map turns"
    );

    game.mode = Mode::Character;
    let char_snap = Snapshot::new(&game, Status::default(), Language::Ko);
    let sheet = char_snap
        .character_sheet
        .as_ref()
        .expect("character_sheet present in Mode::Character");
    assert!(!sheet.profession.is_empty());
    assert!(!sheet.encumbrance.is_empty());
    assert!(sheet.speed.current_speed > 0);
    assert_eq!(sheet.stats.strength, char_snap.hud.stats.unwrap().strength);
    let json = serde_json::to_value(&char_snap).unwrap();
    assert!(json["character_sheet"]["stats"]["strength"].is_number());
    assert!(json["hud"]["carry"]["capacity_mg"].is_number());
}

/// Checks that `soundpacks` parses inline `#` comments in `soundpack.txt`,
/// URL-encodes spaces in playlist tracks, discovers `@'s soundpack` as default,
/// and rejects path traversal.
#[test]
fn soundpack_discovery_and_manifest_handle_ats_format_and_traversal() {
    use super::soundpacks;
    let dir = TempDir::new("soundpacks");
    let user_sound = dir.path().join("sound");
    let pack = user_sound.join("ats-soundpack");
    fs::create_dir_all(pack.join("menu")).unwrap();
    fs::create_dir_all(pack.join("music")).unwrap();
    fs::create_dir_all(pack.join("Mods/ignored")).unwrap();
    fs::write(
        pack.join("soundpack.txt"),
        "NAME: @'s soundpack#Viewing name of the soundpack\nVIEW: @'s soundpack",
    )
    .unwrap();
    fs::write(pack.join("menu/menu_move.wav"), b"RIFF").unwrap();
    fs::write(
        pack.join("menu/menu.json"),
        r#"[{"type":"sound_effect","id":"menu_move","volume":80,"files":["menu/menu_move.wav","../escape.wav"]}]"#,
    )
    .unwrap();
    fs::write(
        pack.join("music/Dreaming Test (Radio).mp3"),
        b"ID3DATA0123456789",
    )
    .unwrap();
    fs::write(
        pack.join("music/musicset.json"),
        r#"[{"type":"playlist","playlists":[{"id":"title","shuffle":true,"files":[{"file":"music/Dreaming Test (Radio).mp3","volume":20}]}]}]"#,
    )
    .unwrap();
    fs::write(
        pack.join("Mods/ignored/override.json"),
        r#"[{"type":"sound_effect","id":"mod_only","files":["menu/menu_move.wav"]}]"#,
    )
    .unwrap();

    let roots = StaticRoots::new(None, None, None).with_user_sound(Some(&user_sound));
    let (default_id, packs) = soundpacks::discover_soundpacks(&roots);
    assert_eq!(default_id, "ats-soundpack");
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "@'s soundpack");
    assert_eq!(packs[0].view, "@'s soundpack");

    let raw = soundpacks::manifest_json(&roots, "ats-soundpack").expect("manifest json");
    let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        json["effects"]["menu_move"]["default"]["files"],
        serde_json::json!(["menu/menu_move.wav"])
    );
    assert!(json["effects"].get("mod_only").is_none());
    assert_eq!(
        json["playlists"][0]["files"][0]["file"],
        "music/Dreaming%20Test%20%28Radio%29.mp3"
    );
    assert!(soundpacks::manifest_json(&roots, "../etc").is_none());
}

/// Checks that `serve_static_with_range` returns `206 Partial Content` with
/// exact `Content-Range` and `audio/mpeg` MIME for byte ranges and `416` past EOF.
#[test]
fn serve_static_with_range_streams_mp3_bytes_and_rejects_past_eof() {
    let dir = TempDir::new("range");
    let user_sound = dir.path().join("sound");
    let pack = user_sound.join("ats-soundpack/music");
    fs::create_dir_all(&pack).unwrap();
    fs::write(pack.join("track one.mp3"), b"0123456789ABCDEF").unwrap();
    let roots = StaticRoots::new(None, None, None).with_user_sound(Some(&user_sound));

    let mut out = Vec::new();
    http::serve_static_with_range(
        &mut out,
        "GET",
        ("/sound/ats-soundpack/music/track%20one.mp3", ""),
        Some("bytes=4-9"),
        &roots,
    )
    .unwrap();
    let head_end = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(out[..head_end].to_vec()).unwrap();
    let body = &out[head_end + 4..];
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert!(head.contains("Content-Type: audio/mpeg\r\n"), "{head}");
    assert!(head.contains("Content-Range: bytes 4-9/16\r\n"), "{head}");
    assert!(head.contains("Accept-Ranges: bytes\r\n"), "{head}");
    assert_eq!(body, b"456789");

    let mut bad = Vec::new();
    http::serve_static_with_range(
        &mut bad,
        "GET",
        ("/sound/ats-soundpack/music/track%20one.mp3", ""),
        Some("bytes=99-120"),
        &roots,
    )
    .unwrap();
    let bad_head = String::from_utf8_lossy(&bad);
    assert!(
        bad_head.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"),
        "{bad_head}"
    );
    assert!(
        bad_head.contains("Content-Range: bytes */16\r\n"),
        "{bad_head}"
    );
}

/// What: `?role=watch` wire JSON includes each visible monster's deterministic
/// `seed` while continuing to omit `hud.seed` and the decimal world seed.
/// Why: Spectators need stable monster sprites and facing without learning the
/// world PRNG seed.
/// How: Start a campaign with a 15-digit seed, spawn two visible `mon_zombie`
/// actors, encode Player and Watch snapshots through `SceneEncoder`, and verify
/// both roles carry identical distinct `seed`s with zero world-seed leakage.
#[test]
fn watcher_receives_stable_monster_seed_without_world_seed() {
    use crate::{
        client::status::Status,
        view::{snapshot::Snapshot, Language},
        web::delta::SceneEncoder,
    };
    let seed = 987_654_321_012_345u64;
    let seed_str = seed.to_string();
    let (data, maps) = crate::client::tests::checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let here = game.mission.world.player();
    let mut spawned = 0;
    for dy in -4i32..=4 {
        for dx in -4i32..=4 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(here.x) + dx),
                u16::try_from(i32::from(here.y) + dy),
            ) else {
                continue;
            };
            let pos = crt_core::Point { x, y };
            if game.mission.world.can_see(pos)
                && game.mission.world.spawn_monster(pos, "mon_zombie").is_ok()
            {
                spawned += 1;
                if spawned == 2 {
                    break;
                }
            }
        }
        if spawned == 2 {
            break;
        }
    }
    assert_eq!(spawned, 2, "expected two open visible tiles near player");

    let snap = Snapshot::for_web(&game, Status::default(), Language::En);
    let mut p_enc = SceneEncoder::new();
    let mut w_enc = SceneEncoder::new();
    let p_json = serde_json::to_value(p_enc.encode_for_role(&snap, false)).unwrap();
    let w_json = serde_json::to_value(w_enc.encode_for_role(&snap, true)).unwrap();

    assert_eq!(p_json["hud"]["seed"], seed);
    assert!(w_json["hud"].get("seed").is_none());
    let w_text = w_json.to_string();
    assert!(!w_text.contains(&seed_str), "world seed leaked to watcher");

    let p_monsters = p_json["scene"]["monsters"].as_array().unwrap();
    let w_monsters = w_json["scene"]["monsters"].as_array().unwrap();
    assert!(w_monsters.len() >= 2);
    assert_eq!(p_monsters, w_monsters);
    let mut distinct = std::collections::BTreeSet::new();
    for m in w_monsters {
        let mseed = m["seed"].as_u64().expect("monster seed must be integer");
        distinct.insert(mseed);
    }
    assert!(
        distinct.len() >= 2,
        "expected distinct seeds for two mon_zombie actors: {w_monsters:?}"
    );
}

/// What: `SnapshotCache` preserves `Scene.gen` across menu cursor steps when
/// the world state is unchanged, invalidates on `clear_all`, and `SceneEncoder`
/// emits an `O(1)` empty-cell delta when `scene.gen` matches.
/// Why: Eliminates redundant world-view rebuilds and 14,400-57,600 cell scans
/// on every menu navigation step.
/// How: Build two cached snapshots across a mode toggle (`Move` -> `Character`),
/// encode both via `SceneEncoder`, confirm `gen` matches and delta has zero
/// `cells`/`mem`/`removed`, then call `clear_all` and verify `gen` advances.
#[test]
fn snapshot_cache_reuses_scene_gen_and_delta_encoder_skips_cell_scan() {
    use crate::{
        client::slots::Slots,
        controls::Mode,
        view::Language,
        web::{delta::SceneEncoder, SnapshotCache},
    };
    let (data, maps) = crate::client::tests::checkout();
    let mut game = Session::new(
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
    let dir = TempDir::new("scene-gen-cache");
    let slots = Slots::new(&dir.path().join("manual.save"));
    let mut cache = SnapshotCache::new(Arc::new(AtomicUsize::new(0)));
    let mut enc = SceneEncoder::new();

    // Enter Character menu and establish baseline cached world view.
    game.mode = Mode::Character;
    let first_snap = cache.get_or_build(&game, &slots, None, None, Language::En);
    let gen1 = first_snap.scene.gen;
    assert_ne!(gen1, 0);
    let full = serde_json::to_value(enc.encode_for_role(first_snap, false)).unwrap();
    assert_eq!(full["scene"]["delta"], serde_json::Value::Null);
    assert!(first_snap.character_sheet.is_some());

    // Move cursor inside Character menu (same world state and mode).
    cache.clear();
    game.character_offset = 1;
    let second_snap = cache.get_or_build(&game, &slots, None, None, Language::En);
    let gen2 = second_snap.scene.gen;
    assert_eq!(gen2, gen1, "unchanged world view should reuse scene.gen");
    assert!(second_snap.character_sheet.is_some());
    let delta = serde_json::to_value(enc.encode_for_role(second_snap, false)).unwrap();
    assert_eq!(delta["scene"]["delta"], true);
    assert_eq!(delta["scene"]["cells"], serde_json::json!([]));
    assert!(delta["scene"].get("mem").is_none());
    assert!(delta["scene"].get("removed").is_none());

    // `clear_all` drops the cached world view so the next build allocates a new gen.
    cache.clear_all();
    let third_snap = cache.get_or_build(&game, &slots, None, None, Language::En);
    assert_ne!(third_snap.scene.gen, gen1);
}

/// What: `RecipeFreshCache` produces the exact same `RecipeSheet` as uncached
/// `View::recipe_sheet`, including unread tab dots after marking a recipe read
/// and hiding a recipe.
/// Why: Avoiding full recipe catalog rescans on crafting cursor steps must not
/// alter unread dots or tab metadata.
/// How: Open the scenario recipe browser, compare cached vs uncached output,
/// mark one recipe read and hide another, and verify identical sheets again.
#[test]
fn recipe_fresh_cache_matches_uncached_sheet_after_read_and_hide() {
    use crate::view::{snapshot::RecipeFreshCache, Language, View};
    let mut game = crate::client::tests::shelter();
    game.scenario_action("craft").unwrap();
    let view = View {
        language: Language::En,
        color: false,
    };
    let mut cache = RecipeFreshCache::default();
    let uncached_1 = view.recipe_sheet(&game);
    assert!(uncached_1.is_some(), "recipe browser should be open");
    let cached_1 = view.recipe_sheet_cached(&game, Some(&mut cache));
    assert_eq!(cached_1, uncached_1);

    // Move to a populated category tab (`CC_WEAPON`) so we read and hide real recipes.
    let _ = game.key(']');
    let first_id = game
        .crafting
        .display_rows(&game)
        .first()
        .map(|r| r.id.clone());
    assert!(first_id.is_some(), "CC_WEAPON should have recipes");
    let id = first_id.unwrap();
    game.scenario_controls.read_recipes.insert(id.clone());
    let uncached_2 = view.recipe_sheet(&game);
    let cached_2 = view.recipe_sheet_cached(&game, Some(&mut cache));
    assert_eq!(cached_2, uncached_2);

    game.scenario_controls.hidden_recipes.insert(id);
    let uncached_3 = view.recipe_sheet(&game);
    let cached_3 = view.recipe_sheet_cached(&game, Some(&mut cache));
    assert_eq!(cached_3, uncached_3);
}

/// What: standalone web `save_quit` (`S -> Y`) after resuming `--autosave`
/// leaves all manual slots and `.bak` untouched until a manual slot is chosen;
/// choosing slot 2 directs `save_quit` to slot 2 plus autosave; resuming from
/// slot 2 sets `status.slots.active == 1` on welcome and exits into slot 2.
/// Why: covers `#296` (P1) and the web session side of `#320`.
/// How: run `serve_on_with_timeouts` over loopback WebSocket in three rounds
/// with distinct `hero.json`, `hero.json.bak`, `hero.json.slot2`, and `auto.json`.
#[test]
fn web_save_quit_after_autosave_resume_preserves_manual_slots() {
    let dir = TempDir::new("web-save-quit-auto");
    let hero = dir.path().join("hero.json");
    let hero_bak = dir.path().join("hero.json.bak");
    let slot2 = dir.path().join("hero.json.slot2");
    let auto = dir.path().join("auto.json");
    let data_dir = repo_root().join("data/json");
    let (data, maps, _) = new_campaign();
    let actions_of = |path: &Path| -> String {
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()["game"]["actions"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Build exact #296 starting files: hero="..", hero.bak=".", slot2=".......", auto=".......".
    // Use waits instead of directional steps so shelter orientation changes never block setup.
    let mut setup = crate::client::tests::shelter_of(42);
    let manual = Slot {
        path: &hero,
        data_dir: &data_dir,
        data,
    };
    setup.replay(".").unwrap();
    manual.save(&setup).unwrap();
    setup.replay(".").unwrap();
    manual.save(&setup).unwrap();
    setup.replay(".....").unwrap();
    let slot2_handle = Slot {
        path: &slot2,
        data_dir: &data_dir,
        data,
    };
    slot2_handle.save(&setup).unwrap();
    let auto_handle = Slot {
        path: &auto,
        data_dir: &data_dir,
        data,
    };
    auto_handle.save(&setup).unwrap();
    let hero_bytes = fs::read(&hero).unwrap();
    let hero_bak_bytes = fs::read(&hero_bak).unwrap();
    let slot2_bytes = fs::read(&slot2).unwrap();
    assert_eq!(actions_of(&hero), "..");
    assert_eq!(actions_of(&hero_bak), ".");
    assert_eq!(actions_of(&slot2), ".......");
    assert_eq!(actions_of(&auto), ".......");

    fn run_server<'a>(
        game: &mut Session<'a>,
        world_data: (&'a crt_core::Catalog, &'a crt_core::MapLibrary),
        data_dir: &'a Path,
        hero: &'a Path,
        auto: &'a Path,
        load: Option<&Path>,
        round: u8,
    ) -> Value {
        let (data, maps) = world_data;
        let manual = Slot {
            path: hero,
            data_dir,
            data,
        };
        let mut autosave = Autosave::new(&manual, Some(auto), load, game).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: Some(maps),
            load,
        };
        let config = WebConfig {
            roots: StaticRoots::new(None, None, None),
            allowed_hosts: AllowedHosts::default(),
            languages: Languages::new(data_dir, None),
            locale: None,
            save_on_exit: true,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = Arc::new(AtomicBool::new(false));
        let mut welcome_slots = Value::Null;
        thread::scope(|scope| {
            let server_shutdown = Arc::clone(&shutdown);
            let server = scope.spawn(move || {
                super::serve_on_with_timeouts(
                    listener,
                    game,
                    config,
                    &mut storage,
                    server_shutdown,
                    super::ServerTimeouts::default(),
                    None,
                )
                .unwrap();
            });
            let _stop = DropShutdown(Arc::clone(&shutdown));
            let mut ws = WsClient::connect(addr, "/ws?role=player").unwrap();
            let welcome = ws.recv_json();
            welcome_slots = welcome["snapshot"]["status"]["slots"].clone();
            match round {
                1 => {
                    // Round 1: wait twice with NO manual slot selection, then S -> Y.
                    for _ in 0..2 {
                        ws.send_json(
                            &json!({"type": "command", "command": {"cmd": "key", "key": "."}}),
                        );
                        let _ = ws.recv_json();
                    }
                }
                2 => {
                    // Round 2: explicitly choose and save slot 2 (F3 -> 2 -> p -> Enter), wait, S -> Y.
                    ws.send_json(
                        &json!({"type": "command", "command": {"cmd": "slot", "index": 1}}),
                    );
                    let _ = ws.recv_json();
                    ws.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
                    let confirm = ws.recv_json();
                    assert_eq!(confirm["reply"], "confirm");
                    ws.send_json(&json!({"type": "command", "command": {"cmd": "save"}}));
                    let saved = ws.recv_json();
                    assert_eq!(saved["reply"], "done");
                    ws.send_json(
                        &json!({"type": "command", "command": {"cmd": "key", "key": "."}}),
                    );
                    let _ = ws.recv_json();
                }
                _ => {
                    // Round 3: resumed from slot 2; wait once and S -> Y.
                    ws.send_json(
                        &json!({"type": "command", "command": {"cmd": "key", "key": "."}}),
                    );
                    let _ = ws.recv_json();
                }
            }
            ws.send_json(&json!({"type": "command", "command": {"cmd": "save_quit"}}));
            let bye = ws.recv_json();
            assert_eq!(bye["reply"], "quit");
            server.join().unwrap();
        });
        welcome_slots
    }

    // Round 1: resumed from autosave, no manual choice.
    let mut r1 = crate::checkpoint::restore_authorized(
        crate::checkpoint::load(&auto).unwrap(),
        data,
        Some(maps),
        &[],
    )
    .unwrap();
    let w1 = run_server(
        &mut r1,
        (data, maps),
        &data_dir,
        &hero,
        &auto,
        Some(&auto),
        1,
    );
    assert_eq!(w1["active"], 0);
    assert_eq!(fs::read(&hero).unwrap(), hero_bytes);
    assert_eq!(fs::read(&hero_bak).unwrap(), hero_bak_bytes);
    assert_eq!(fs::read(&slot2).unwrap(), slot2_bytes);
    assert_eq!(actions_of(&auto), ".........");

    // Round 2: resumed from autosave, explicit F3 -> 2 -> p -> Enter redirects save_quit to slot 2.
    let mut r2 = crate::checkpoint::restore_authorized(
        crate::checkpoint::load(&auto).unwrap(),
        data,
        Some(maps),
        &[],
    )
    .unwrap();
    let w2 = run_server(
        &mut r2,
        (data, maps),
        &data_dir,
        &hero,
        &auto,
        Some(&auto),
        2,
    );
    assert_eq!(w2["active"], 0);
    assert_eq!(fs::read(&hero).unwrap(), hero_bytes);
    assert_eq!(fs::read(&hero_bak).unwrap(), hero_bak_bytes);
    assert_eq!(actions_of(&slot2), "..........");
    assert_eq!(actions_of(&auto), "..........");

    // Round 3: resumed from slot 2 (#320); active slot starts at 1 and save_quit updates slot 2.
    let mut r3 = crate::checkpoint::restore_authorized(
        crate::checkpoint::load(&slot2).unwrap(),
        data,
        Some(maps),
        &[],
    )
    .unwrap();
    let w3 = run_server(
        &mut r3,
        (data, maps),
        &data_dir,
        &hero,
        &auto,
        Some(&slot2),
        3,
    );
    assert_eq!(w3["active"], 1);
    assert_eq!(fs::read(&hero).unwrap(), hero_bytes);
    assert_eq!(fs::read(&hero_bak).unwrap(), hero_bak_bytes);
    assert_eq!(actions_of(&slot2), "...........");
    assert_eq!(actions_of(&auto), "...........");
}
