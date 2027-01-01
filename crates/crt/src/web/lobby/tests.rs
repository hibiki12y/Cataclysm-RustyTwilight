//! Unit and loopback integration tests for `crt --lobby` (32-user capacity,
//! PBKDF2-HMAC-SHA256 auth, room ownership, save isolation, logout revocation,
//! spectator redaction, and chat).

use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use crt_core::{mods::ModIndex, Action, Catalog, Direction, MapLibrary, Outcome};
use serde_json::Value;

use super::{
    auth::{hex_encode, pbkdf2_hmac_sha256, set_mode, sha256, validate_username, AuthStore},
    serve_lobby_on, LobbyConfig, DEFAULT_MAX_USERS, DEFAULT_PACKS,
};
use crate::{
    checkpoint,
    translate::Languages,
    view::Language,
    web::{AllowedHosts, ServerTimeouts, StaticRoots},
};

mod save_guard;
mod tutorial;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn world_data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let (mut data, maps) = Catalog::load_with_start_maps(&data_dir()).expect("load start maps");
        data.enable_implant_rules();
        (data, maps)
    })
}

pub(super) fn temp_dir(label: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("crt-lobby-test-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn http_req(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<&str>,
) -> (u16, Vec<(String, String)>, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let payload = body.unwrap_or("");
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if method == "POST" {
        req.push_str(&format!("Origin: https://{addr}\r\n"));
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(payload);
    s.write_all(req.as_bytes()).unwrap();
    // Registration and launch acknowledge durable writes, including fsync.
    // Wait for that single response without resubmitting the POST. Keep all
    // other HTTP requests on the short budget, even with a partial response.
    let budget = match (method, path) {
        ("POST", "/api/lobby/register") => Duration::from_secs(20),
        // A save can bring mods, whose data loads first.
        ("POST", "/api/lobby/play") => Duration::from_secs(60),
        ("GET", path) if path.starts_with("/api/creation") => Duration::from_secs(20),
        // A read of the rooms waits for its turn on a busy test machine.
        ("GET", "/api/lobby/status") => Duration::from_secs(20),
        _ => Duration::from_secs(5),
    };
    let start = Instant::now();
    let mut raw = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let remaining = budget.saturating_sub(start.elapsed());
        assert!(!remaining.is_zero(), "{method} {path} exceeded {budget:?}");
        s.set_read_timeout(Some(remaining)).unwrap();
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => panic!("{method} {path} after {:?}: {e}", start.elapsed()),
        }
    }
    let text = String::from_utf8_lossy(&raw);
    let (head, body_part) = text.split_once("\r\n\r\n").unwrap();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();
    (status, headers, body_part.to_owned())
}

pub(super) fn cookie_pair(headers: &[(String, String)]) -> String {
    let set = headers
        .iter()
        .find(|(k, _)| k == "set-cookie")
        .map(|(_, v)| v.as_str())
        .expect("set-cookie header");
    set.split(';').next().unwrap().to_owned()
}

pub(super) struct WsClient {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl WsClient {
    pub(super) fn connect(
        addr: std::net::SocketAddr,
        path: &str,
        cookie: Option<&str>,
    ) -> Result<Self, u16> {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: https://{addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n"
        );
        if let Some(c) = cookie {
            req.push_str(&format!("Cookie: {c}\r\n"));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = stream.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..pos]);
                let status: u16 = head
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .parse()
                    .unwrap();
                if status != 101 {
                    return Err(status);
                }
                let tail = buf.split_off(pos + 4);
                return Ok(Self { stream, buf: tail });
            }
        }
        Err(0)
    }

    fn read_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        loop {
            if self.buf.len() >= 2 {
                let opcode = self.buf[0] & 0x0f;
                let b1 = self.buf[1] & 0x7f;
                let (len, hdr) = if b1 < 126 {
                    (usize::from(b1), 2)
                } else if b1 == 126 {
                    if self.buf.len() < 4 {
                        self.fill()?;
                        continue;
                    }
                    (
                        usize::from(u16::from_be_bytes([self.buf[2], self.buf[3]])),
                        4,
                    )
                } else {
                    if self.buf.len() < 10 {
                        self.fill()?;
                        continue;
                    }
                    let mut arr = [0u8; 8];
                    arr.copy_from_slice(&self.buf[2..10]);
                    (usize::try_from(u64::from_be_bytes(arr)).ok()?, 10)
                };
                if self.buf.len() >= hdr + len {
                    let payload = self.buf[hdr..hdr + len].to_vec();
                    self.buf.drain(..hdr + len);
                    return Some((opcode, payload));
                }
            }
            self.fill()?;
        }
    }

    fn fill(&mut self) -> Option<()> {
        let mut tmp = [0u8; 4096];
        let n = self.stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        self.buf.extend_from_slice(&tmp[..n]);
        Some(())
    }

    pub(super) fn send_text(&mut self, text: &str) {
        let payload = text.as_bytes();
        let mask = [0x12u8, 0x34, 0x56, 0x78];
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x81);
        if payload.len() < 126 {
            frame.push(0x80 | payload.len() as u8);
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        self.stream.write_all(&frame).unwrap();
    }

    #[track_caller]
    pub(super) fn recv_json(&mut self) -> Value {
        loop {
            let (op, payload) = self.read_frame().expect("expected WS frame");
            if op == 1 {
                return serde_json::from_slice(&payload).unwrap();
            }
        }
    }

    fn wait_for_close_code(&mut self) -> u16 {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some((op, payload)) = self.read_frame() {
                if op == 8 && payload.len() >= 2 {
                    return u16::from_be_bytes([payload[0], payload[1]]);
                }
            } else {
                break;
            }
        }
        0
    }
}

/// Checks: pure-Rust SHA-256 and PBKDF2-HMAC-SHA256 match standard RFC/FIPS
/// vectors, and username validation rejects traversal or malformed names.
#[test]
fn crypto_vectors_and_username_validation() {
    assert_eq!(
        hex_encode(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex_encode(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex_encode(&pbkdf2_hmac_sha256(b"password", b"salt", 1)),
        "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
    );
    assert_eq!(
        validate_username("Alice_01").unwrap(),
        ("Alice_01".to_owned(), "alice_01".to_owned())
    );
    for bad in [
        "",
        "a",
        "../etc",
        "a/b",
        "-bad",
        "bad name",
        &"x".repeat(25),
    ] {
        assert!(validate_username(bad).is_err(), "{bad}");
    }
}

/// Checks: `AuthStore` registers accounts, persists them with `0600` mode,
/// rejects duplicate users and bad passwords, and revokes sessions on logout.
#[test]
fn auth_store_register_login_logout_and_persistence() {
    let dir = temp_dir("auth");
    let store = AuthStore::open_with_iters(&dir, false, 500).unwrap();
    let (id, name, _tok) = store.register("Alice", "secret123").unwrap();
    assert_eq!((id.as_str(), name.as_str()), ("alice", "Alice"));
    assert!(store.register("alice", "otherpass").is_err());
    assert!(store.login("Alice", "wrong").is_err());
    let (_id2, _name2, tok2) = store.login("alice", "secret123").unwrap();
    assert_eq!(tok2.len(), 64);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join("accounts.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let reopened = AuthStore::open_with_iters(&dir, false, 500).unwrap();
    assert!(reopened.login("Alice", "secret123").is_ok());
    let _ = fs::remove_dir_all(&dir);
}

pub(super) fn start_lobby(
    dir: &Path,
    motd: &'static str,
    timeouts: ServerTimeouts,
) -> (
    std::net::SocketAddr,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    start_lobby_with_idle_limit(dir, motd, timeouts, Duration::from_secs(60))
}

fn start_lobby_with_idle_limit(
    dir: &Path,
    motd: &'static str,
    timeouts: ServerTimeouts,
    idle_limit: Duration,
) -> (
    std::net::SocketAddr,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let (data, maps) = world_data();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = Arc::clone(&shutdown);
    let server_dir = dir.to_path_buf();

    let server = thread::spawn(move || {
        serve_lobby_on(
            listener,
            data,
            maps,
            &data_dir(),
            LobbyConfig {
                compatibility: None,
                plan: None,
                mods: ModIndex::discover(&data_dir().join("../mods")).ok(),
                mod_sets: DEFAULT_PACKS,
                roots: StaticRoots::from_data_dir(&data_dir()),
                allowed_hosts: AllowedHosts::default(),
                languages: Languages::new(&data_dir(), None),
                locale: None,
                lobby_dir: server_dir,
                max_users: DEFAULT_MAX_USERS,
                motd: motd.to_owned(),
                secure_cookie: false,
                guest_idle: None,
            },
            server_shutdown,
            timeouts,
            idle_limit,
            500,
        )
        .unwrap();
    });

    (addr, shutdown, server)
}

/// A hosted player and spectator inspect the same map tile. Send real room
/// messages to ensure the server converts the padded coordinates for clicks
/// and lets the look cursor step outside the active area without taking a turn.
#[test]
fn lobby_uses_displayed_map_coordinates() {
    use serde_json::json;

    let dir = temp_dir("map-window");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let (code, headers, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"lee","password":"test-password"}"#),
    );
    assert_eq!(code, 200);
    let cookie = cookie_pair(&headers);
    let (code, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&cookie),
        Some(
            r#"{"action":"new","draft":{"seed":"42","character":{"name":"Min","location":"sloc_shelter"}}}"#,
        ),
    );
    assert_eq!(code, 200, "{body}");
    let launch: Value = serde_json::from_str(&body).unwrap();
    let path = format!(
        "/ws/room/lee?role=player&save_id={}",
        launch["save_id"].as_str().unwrap()
    );
    let mut player = WsClient::connect(addr, &path, Some(&cookie)).unwrap();
    let welcome = player.recv_json();
    let initial = &welcome["snapshot"];
    let scene = &initial["scene"];
    let at = &scene["player"]["at"];
    let x = at["x"].as_u64().unwrap();
    let y = at["y"].as_u64().unwrap();
    let pad = scene["window"]["padding"].as_u64().unwrap();
    assert!(pad > 0 && x > pad);
    let mut watcher = WsClient::connect(addr, "/ws/room/lee?role=watch", None).unwrap();
    assert_eq!(watcher.recv_json()["role"], "watch");
    let inspect = |ws: &mut WsClient, x, y| {
        ws.send_text(&json!({"type":"inspect","x":x,"y":y}).to_string());
        let reply = ws.recv_json();
        assert_eq!(reply["type"], "inspect");
        assert_eq!(reply["x"], x);
        assert_eq!(reply["y"], y);
        reply["text"].as_str().unwrap().to_owned()
    };
    let ground = inspect(&mut player, x, y);
    assert!(!ground.is_empty());
    assert_eq!(inspect(&mut watcher, x, y), ground);
    assert_ne!(inspect(&mut player, 0, 0), ground);
    drop(watcher);
    let mut send = |command: Value| {
        player.send_text(&json!({"type":"command","command":command}).to_string());
        let reply = player.recv_json();
        assert_eq!(reply["reply"], "done");
        assert_eq!(reply["snapshot"]["action"], initial["action"]);
        assert_eq!(reply["snapshot"]["scene"]["player"]["at"], *at);
        reply["snapshot"]["scene"]["focus"].clone()
    };
    assert_eq!(send(json!({"cmd":"panel","id":"look"})), *at);
    let click = |x| json!({"cmd":"click","button":"primary","x":x,"y":y});
    assert_eq!(send(click(x - 1)), json!({"x":x-1,"y":y}));
    assert_eq!(send(click(pad)), json!({"x":pad,"y":y}));
    assert_eq!(
        send(json!({"cmd":"press","key":"left"})),
        json!({"x":pad-1,"y":y})
    );
    assert_eq!(send(click(x)), *at);

    shutdown.store(true, Ordering::Release);
    drop(player);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// What: a player who paused longer than the vacant-room limit can still reload
/// the tab, and a spectator can watch but not restart the idle timer. Why: the
/// timer has to start when the player leaves. How: compare the idle time and
/// the end of the room with the time since the player left. A room that ends
/// too early is a failure. A look that comes after the limit proves nothing,
/// so a slow machine tries again.
#[test]
fn lobby_reconnect_window_starts_when_the_player_leaves() {
    let conclusive = (0..10).any(|_| reconnects_after_a_pause());
    assert!(conclusive, "every look came after the room's limit");
}

/// False if this run was too slow to see the room before its end.
fn reconnects_after_a_pause() -> bool {
    let dir = temp_dir("idle-reload");
    let limit = Duration::from_secs(2);
    let (addr, shutdown, server) =
        start_lobby_with_idle_limit(&dir, "", ServerTimeouts::default(), limit);
    let (status, headers, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"lee","password":"test-password"}"#),
    );
    assert_eq!(status, 200);
    let cookie = cookie_pair(&headers);
    let launched = Instant::now();
    let (status, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&cookie),
        Some(r#"{"action":"new","draft":{"seed":"42","character":{"name":"Min"}}}"#),
    );
    assert_eq!(status, 200);
    let launch: Value = serde_json::from_str(&body).unwrap();
    let path = format!(
        "/ws/room/lee?role=player&save_id={}",
        launch["save_id"].as_str().unwrap()
    );
    // The room may refuse or drop a viewer only after its limit.
    let connect = |path: &str, cookie: Option<&str>, role: &str, since: Instant| {
        let viewer = WsClient::connect(addr, path, cookie).ok();
        let joined = viewer.and_then(|mut viewer| {
            let (_, hello) = viewer.read_frame().filter(|(op, _)| *op == 1)?;
            let hello: Value = serde_json::from_slice(&hello).unwrap();
            assert_eq!(hello["role"], role);
            Some(viewer)
        });
        assert!(joined.is_some() || since.elapsed() >= limit, "{role} lost");
        joined
    };
    // The idle seconds once the player has left, or None after the limit.
    let idle = |since: Instant| loop {
        let (_, _, body) = http_req(addr, "GET", "/api/lobby/status", None, None);
        let status: Value = serde_json::from_str(&body).unwrap();
        let room = &status["rooms"][0];
        let passed = since.elapsed();
        if room.is_null() {
            assert!(passed >= limit, "room was reaped after {passed:?}");
            return None;
        }
        if room["player_connected"] == false {
            let idle = room["idle_secs"].as_u64().unwrap();
            assert!(idle <= passed.as_secs(), "{idle} s idle after {passed:?}");
            return Some(idle);
        }
        assert!(
            passed < Duration::from_secs(20),
            "player did not disconnect"
        );
    };
    let visit = || {
        let player = connect(&path, Some(&cookie), "player", launched)?;
        thread::sleep(limit);
        let left = Instant::now();
        drop(player);
        idle(left)?;
        let player = connect(&path, Some(&cookie), "player", left)?;
        let left = Instant::now();
        drop(player);
        idle(left)?;
        thread::sleep(Duration::from_secs(1));
        let mut watch = connect("/ws/room/lee?role=watch", None, "watch", left)?;
        assert!(idle(left)? >= 1, "the spectator restarted the timer");
        let mut codes = (0..4).map(|_| watch.wait_for_close_code());
        assert_eq!(codes.find(|&code| code != 0), Some(1001));
        Some(())
    };
    let seen = visit().is_some();
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
    seen
}

/// Delay the second tab's connection until the first survivor has left.
/// Reusing the account and even the same character name cannot transfer
/// player control. The room's public watch link must still work.
#[test]
fn lobby_player_link_cannot_follow_a_different_save() {
    let dir = temp_dir("delayed-player");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let (code, headers, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"lee","password":"test-password"}"#),
    );
    assert_eq!(code, 200);
    let cookie = cookie_pair(&headers);
    let play = |body: &str| {
        let (code, _, reply) = http_req(addr, "POST", "/api/lobby/play", Some(&cookie), Some(body));
        assert_eq!(code, 200, "{reply}");
        let launch: Value = serde_json::from_str(&reply).unwrap();
        let id = launch["save_id"].as_str().unwrap();
        assert_eq!(
            launch["play_url"],
            format!("/play?room=lee&role=player&save_id={id}")
        );
        id.to_owned()
    };
    let start = r#"{"action":"new","draft":{"seed":"42","character":{"name":"Min"}}}"#;
    let first = play(start);
    let connect =
        |query: &str| WsClient::connect(addr, &format!("/ws/room/lee?{query}"), Some(&cookie));
    let mut old = connect(&format!("role=player&save_id={first}")).unwrap();
    assert_eq!(old.recv_json()["role"], "player");
    let delayed = play(&serde_json::json!({"action":"resume", "save_id":first}).to_string());
    assert_eq!(delayed, first);
    old.send_text(r#"{"type":"command","command":{"cmd":"save_quit"}}"#);
    assert_eq!(old.recv_json()["reply"], "quit");
    drop(old);
    let deadline = Instant::now() + Duration::from_secs(5);
    while http_req(addr, "GET", "/api/rooms/lee/status", None, None).0 == 200 {
        assert!(Instant::now() < deadline, "room did not close");
    }
    let second = play(start);
    assert_ne!(first, second);
    let current = format!("role=player&save_id={second}");
    let stale = format!("role=player&save_id={delayed}");
    for (query, code) in [
        ("role=player", 400),
        ("role=player&save_id=bad", 400),
        (&format!("{current}&save_id={second}"), 400),
        (&format!("role=watch&save_id={second}"), 400),
        (&stale, 404),
    ] {
        assert_eq!(connect(query).err().unwrap(), code, "{query}");
        let status = format!("/api/rooms/lee/status?{query}");
        assert_eq!(http_req(addr, "GET", &status, Some(&cookie), None).0, code);
    }
    let (code, _, public) = http_req(addr, "GET", "/api/lobby/status", None, None);
    assert_eq!(code, 200);
    assert!(!public.contains(&second) && !public.contains(&first));
    let mut watch = WsClient::connect(addr, "/ws/room/lee?role=watch", None).unwrap();
    let welcome = watch.recv_json();
    assert_eq!(welcome["role"], "watch");
    assert!(welcome["snapshot"]["hud"]["seed"].is_null());
    assert!(!welcome.to_string().contains(&second));
    let mut player = connect(&current).unwrap();
    assert_eq!(player.recv_json()["role"], "player");
    shutdown.store(true, Ordering::Release);
    drop(player);
    drop(watch);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// Race two tabs, then resume after playing a different manual slot. Check
/// the real checkpoints and prior mode files, including failed room setup
/// and a failed save that must let the player retry without disconnecting.
#[test]
fn lobby_start_is_durable_and_resuming_an_autosave_preserves_manual_slots() {
    let dir = temp_dir("launch");
    let old_save = dir.join("saves/lee/campaign/campaign.json");
    let old_runs = dir.join("morgue.json");
    fs::create_dir_all(old_save.parent().unwrap()).unwrap();
    fs::write(&old_save, b"old campaign").unwrap();
    fs::write(&old_runs, br#"[{"mode":"campaign"}]"#).unwrap();
    let (addr, shutdown, server) = start_lobby(
        &dir,
        "New game",
        ServerTimeouts {
            min_save_interval: Duration::ZERO,
            ..Default::default()
        },
    );
    let (st, headers, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"lee","password":"password1"}"#),
    );
    assert_eq!(st, 200);
    let cookie = cookie_pair(&headers);
    let request = |body: &str| {
        let (status, _, text) =
            http_req(addr, "POST", "/api/lobby/play", Some(&cookie), Some(body));
        (status, serde_json::from_str::<Value>(&text).unwrap())
    };
    for body in [
        r#"{"action":"new","expected_user":"kim","draft":{"seed":"42","character":{"name":"민서"}}}"#,
        r#"{"action":"resume","expected_user":"kim","save_id":"0000000000000000"}"#,
    ] {
        assert_eq!(
            request(body),
            (
                409,
                serde_json::json!({"ok":false,"error":"account_changed"})
            )
        );
    }
    let start = || {
        request(
            r#"{"action":"new","expected_user":"lee","draft":{"seed":"42","character":{"name":"민서"}}}"#,
        )
    };
    let mut replies = thread::scope(|scope| {
        let other = scope.spawn(start);
        [start(), other.join().unwrap()]
    });
    replies.sort_by_key(|(status, _)| *status);
    assert_eq!(replies[0].0, 200);
    assert_eq!(
        replies[1],
        (409, serde_json::json!({"ok": false,"error": "room_active"}))
    );
    let id = &replies[0].1["save_id"];
    let resume = serde_json::json!({"action": "resume", "save_id": id}).to_string();
    let folder = dir.join("saves/lee").join(id.as_str().unwrap());
    let primary = folder.join("character.json");
    let second = folder.join("character.json.slot2");
    let auto = folder.join("autosave.json");
    let actions = |path: &Path| {
        let json: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        json["game"]["actions"].as_str().unwrap().to_owned()
    };
    // A client may disconnect immediately after the 200, before its first WS.
    assert_eq!(actions(&auto), "");
    let player_path = format!("/ws/room/lee?role=player&save_id={}", id.as_str().unwrap());
    let connect = || {
        let mut ws = WsClient::connect(addr, &player_path, Some(&cookie)).unwrap();
        assert_eq!(ws.recv_json()["role"], "player");
        ws
    };
    let command = |ws: &mut WsClient, raw: &str| {
        ws.send_text(&format!(r#"{{"type":"command","command":{raw}}}"#));
        ws.recv_json()
    };
    let wait = r#"{"cmd":"key","key":"."}"#;
    let quit = r#"{"cmd":"save_quit"}"#;
    let save = r#"{"cmd":"save"}"#;
    let mut ws = connect();
    assert_eq!(command(&mut ws, save)["reply"], "done");
    let original = fs::read(&primary).unwrap();
    assert_eq!(command(&mut ws, wait)["reply"], "done");
    assert_eq!(
        command(&mut ws, r#"{"cmd":"slot","index":1}"#)["reply"],
        "done"
    );
    assert_eq!(command(&mut ws, save)["reply"], "done");
    assert_eq!(actions(&second), ".");
    assert_eq!(command(&mut ws, wait)["reply"], "done");
    assert_eq!(command(&mut ws, quit)["reply"], "quit");
    drop(ws);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, _, status) = http_req(addr, "GET", "/api/lobby/status", Some(&cookie), None);
        let status: Value = serde_json::from_str(&status).unwrap();
        if status["active_room"].is_null() {
            assert_eq!(status["saves"].as_array().unwrap().len(), 1);
            assert_eq!(status["saves"][0]["save_id"], *id);
            break;
        }
        assert!(Instant::now() < deadline, "room did not close");
    }
    assert_eq!(actions(&second), "..");
    assert_eq!(actions(&auto), "..");
    assert!(fs::read(&primary).unwrap() == original);
    let alternate = fs::read(&second).unwrap();

    // A failed probe must neither acknowledge launch nor leave a ghost room.
    let blocked = folder.join("character.json.bak");
    fs::create_dir(&blocked).unwrap();
    assert_eq!(
        request(&resume),
        (500, serde_json::json!({"ok":false,"error":"save_failed"}))
    );
    fs::remove_dir(&blocked).unwrap();
    assert_eq!(request(&resume).0, 200);
    let mut ws = connect();
    assert_eq!(command(&mut ws, wait)["reply"], "done");
    let backup = folder.join("autosave.json.bak");
    let kept = folder.join("kept");
    fs::rename(&backup, &kept).unwrap();
    fs::create_dir(&backup).unwrap();
    assert_eq!(command(&mut ws, quit)["code"], "slot");
    fs::remove_dir(&backup).unwrap();
    fs::rename(&kept, &backup).unwrap();
    assert_eq!(command(&mut ws, quit)["reply"], "quit");
    drop(ws);
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    assert_eq!(actions(&auto), "...");
    assert!(fs::read(&primary).unwrap() == original);
    assert!(fs::read(&second).unwrap() == alternate);
    assert_eq!(fs::read(&old_save).unwrap(), b"old campaign");
    assert_eq!(fs::read(&old_runs).unwrap(), br#"[{"mode":"campaign"}]"#);
    let runs: Value = serde_json::from_slice(&fs::read(dir.join("runs.json")).unwrap()).unwrap();
    assert_eq!(runs.as_array().unwrap().len(), 2);
    assert_eq!(runs[0]["survivor"]["name"], "민서");
    assert_eq!(runs[0]["turns"], 3);
    fs::remove_dir_all(dir).unwrap();
}

/// Sign out in another tab while the lobby is open. The old socket must
/// reject chat, while another user's live socket keeps its own identity.
#[test]
fn lobby_chat_checks_the_upgrade_session_after_logout() {
    let dir = temp_dir("chat-logout");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let connect = |name: &str| {
        let body = serde_json::json!({"username": name, "password": "test-password"}).to_string();
        let (status, headers, _) = http_req(addr, "POST", "/api/lobby/register", None, Some(&body));
        assert_eq!(status, 200);
        let cookie = cookie_pair(&headers);
        let mut socket = WsClient::connect(addr, "/ws/lobby", Some(&cookie)).unwrap();
        assert_eq!(socket.recv_json()["type"], "welcome");
        (cookie, socket)
    };
    let (cookie, mut first) = connect("Alice");
    let (_, mut second) = connect("Bob");
    assert_eq!(
        http_req(addr, "POST", "/api/lobby/logout", Some(&cookie), None).0,
        200
    );
    first.send_text(r#"{"type":"chat","text":"stale"}"#);
    let next_message = |socket: &mut WsClient| loop {
        let msg = socket.recv_json();
        if msg["type"] != "update" {
            break msg;
        }
    };
    assert_eq!(next_message(&mut first)["type"], "error");
    second.send_text(r#"{"type":"chat","text":"still here","expected_user":"bob"}"#);
    let live = next_message(&mut second);
    assert_eq!(live["message"]["text"], "still here");
    assert_eq!(live["message"]["user"], "Bob");
    // A reconnect can pick up a new cookie before the older tab sees
    // the next status update. Never post under the unexpected identity.
    second.send_text(r#"{"type":"chat","text":"wrong account","expected_user":"alice"}"#);
    assert_eq!(next_message(&mut second)["type"], "error");
    shutdown.store(true, Ordering::Release);
    drop((first, second));
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// Checks: full 32-user DCSS-style lobby lifecycle — ownership enforcement,
/// 32 simultaneous WS connections (players + spectators + lobby viewers),
/// 33rd rejection with HTTP 503 and recovery after disconnect, spectator seed
/// redaction, chat broadcast/guest refusal, logout close 4401, and isolated
/// per-user save directories.
#[test]
fn lobby_serves_32_concurrent_users_rejects_33rd_and_isolates_rooms() {
    let dir = temp_dir("32users");
    let (data, maps) = world_data();
    let (addr, shutdown, server) =
        start_lobby(&dir, "Test 32-user lobby", ServerTimeouts::default());

    // Serve lobby HTML and /play game HTML with strict CSP.
    let (st, hdrs, body) = http_req(addr, "GET", "/", None, None);
    assert_eq!(st, 200);
    assert!(body.contains("lobby.js"));
    assert!(hdrs
        .iter()
        .any(|(k, v)| k == "content-security-policy" && v.contains("connect-src 'self'")));
    let (st, _, body) = http_req(addr, "GET", "/play", None, None);
    assert_eq!(st, 200);
    assert!(body.contains("btn-lobby"));

    // Register alice & bob.
    let (st, hdrs, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"alice","password":"password1"}"#),
    );
    assert_eq!(st, 200);
    let alice_cookie = cookie_pair(&hdrs);

    let (st, hdrs, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"bob","password":"password2"}"#),
    );
    assert_eq!(st, 200);
    let bob_cookie = cookie_pair(&hdrs);

    // Preview and start use the same live BN catalog. The preview can show
    // a negative balance, but a forged or unaffordable launch creates no save.
    let (st, _, body) = http_req(addr, "GET", "/api/creation?lang=en", None, None);
    assert_eq!(st, 200);
    let catalog: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(catalog["scenarios"].as_array().unwrap().len(), 40);
    assert_eq!(catalog["skills"].as_array().unwrap().len(), 27);
    let scenes = catalog["scenarios"].as_array().unwrap();
    let evacuee = scenes.iter().find(|s| s["id"] == "evacuee").unwrap();
    assert_eq!(evacuee["name"], "Evacuee");
    assert!(evacuee["description"]
        .as_str()
        .unwrap()
        .contains("shelters"));
    assert_eq!(evacuee["professions"].as_array().unwrap().len(), 199);
    assert_eq!(evacuee["locations"], serde_json::json!(["sloc_shelter"]));
    let (st, _, body) = http_req(addr, "GET", "/api/creation?lang=ko", None, None);
    assert_eq!(st, 200);
    let korean: Value = serde_json::from_str(&body).unwrap();
    for group in [
        "scenarios",
        "professions",
        "locations",
        "traits",
        "skills",
        "bionics",
    ] {
        let en = catalog[group].as_array().unwrap();
        let ko = korean[group].as_array().unwrap();
        assert_eq!(en.len(), ko.len(), "{group}");
        for (a, b) in en.iter().zip(ko) {
            assert_eq!(a["id"], b["id"]);
            assert!(
                b["name"]
                    .as_str()
                    .unwrap()
                    .chars()
                    .any(|c| ('가'..='힣').contains(&c)),
                "{group} {b}"
            );
        }
    }
    let (st, _, date) = http_req(
        addr,
        "POST",
        "/api/creation/preview?lang=ko",
        None,
        Some(r#"{"seed":"42","character":{"scenario":"summer_advanced_start"}}"#),
    );
    assert_eq!(st, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&date).unwrap()["start"],
        "2년차 여름 1일 · 08:00"
    );
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/creation/preview?lang=en",
        None,
        Some(
            r#"{"seed":"18446744073709551615","character":{"stats":{"strength":20},"traits":["MYOPIC"]}}"#,
        ),
    );
    assert_eq!(st, 200, "{body}");
    let preview: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(preview["valid"], false);
    assert!(preview["points"]["stats"].as_i64().unwrap() < 0);
    assert!(!preview["items"].as_array().unwrap().is_empty());
    assert!(preview.get("seed").is_none());
    for bad in [
        r#"{"mode":"campaign"}"#,
        r#"{"mode":"campaign_hordes"}"#,
        r#"{"mode":"survival"}"#,
        r#"{"mode":"tutorial"}"#,
        r#"{"action":"new","draft":{"seed":"42","character":{}}}"#,
        r#"{"action":"new","draft":{"seed":"18446744073709551616","character":{"name":"One"}}}"#,
        r#"{"action":"new","draft":{"seed":"42","character":{"name":"One","profession":"medic_pilot"}}}"#,
        r#"{"action":"new","draft":{"seed":"42","character":{"name":"One","stats":{"strength":20}}}}"#,
        r#"{"action":"new","draft":{"seed":"42","character":{"name":"One","location":"sloc_field","freeform":true}}}"#,
        r#"{"action":"new","draft":{"seed":"42","character":{"name":"One","traits":["FASTHEALER","SLOWHEALER"]}}}"#,
        r#"{"action":"resume","save_id":"../bob"}"#,
    ] {
        let (st, _, err) = http_req(
            addr,
            "POST",
            "/api/lobby/play",
            Some(&alice_cookie),
            Some(bad),
        );
        assert_eq!(st, 400, "{bad}: {err}");
        assert!(!err.contains(dir.to_str().unwrap()));
    }
    assert!(!dir.join("saves/alice").exists());

    // Start two isolated rooms.
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&alice_cookie),
        Some(
            r#"{"action":"new","draft":{"seed":"42","character":{"name":"서윤","female":true,"age":26,"traits":["MYOPIC"],"skills":{"survival":2},"stats":{"strength":10}}}}"#,
        ),
    );
    assert_eq!(st, 200, "{body}");
    let alice_id = serde_json::from_str::<Value>(&body).unwrap()["save_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let resume = serde_json::json!({"action": "resume", "save_id": alice_id}).to_string();
    assert_eq!(
        http_req(
            addr,
            "POST",
            "/api/lobby/play",
            Some(&bob_cookie),
            Some(&resume)
        )
        .0,
        404
    );
    assert_eq!(
        http_req(
            addr,
            "POST",
            "/api/lobby/play",
            Some(&alice_cookie),
            Some(&resume)
        )
        .0,
        200
    );
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&bob_cookie),
        Some(
            r#"{"action":"new","draft":{"seed":"77","character":{"name":"Pilot","scenario":"last_flight","profession":"medic_pilot","location":"sloc_field","freeform":true}}}"#,
        ),
    );
    assert_eq!(st, 200, "{body}");

    let bob_id = serde_json::from_str::<Value>(&body).unwrap()["save_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Ownership checks: guest -> 401, wrong user -> 403.
    let alice_path = format!("/ws/room/alice?role=player&save_id={alice_id}");
    let bob_path = format!("/ws/room/bob?role=player&save_id={bob_id}");
    assert_eq!(
        WsClient::connect(addr, &alice_path, None).err().unwrap(),
        401
    );
    assert_eq!(
        WsClient::connect(addr, &alice_path, Some(&bob_cookie))
            .err()
            .unwrap(),
        403
    );

    // Connect 32 concurrent WebSocket clients: 2 players + 15 spectators + 15 lobby viewers.
    let mut alice_ws = WsClient::connect(addr, &alice_path, Some(&alice_cookie)).unwrap();
    let alice_welcome = alice_ws.recv_json();
    assert_eq!(alice_welcome["role"], "player");
    assert!(alice_welcome["snapshot"]["hud"]["seed"].is_number());

    let mut bob_ws = WsClient::connect(addr, &bob_path, Some(&bob_cookie)).unwrap();
    let bob_welcome = bob_ws.recv_json();
    assert_eq!(bob_welcome["role"], "player");

    let mut spectators = Vec::new();
    for _ in 0..15 {
        let mut s = WsClient::connect(addr, "/ws/room/alice?role=watch", None).unwrap();
        let welcome = s.recv_json();
        assert_eq!(welcome["role"], "watch");
        assert!(welcome["snapshot"]["hud"]["seed"].is_null());
        spectators.push(s);
    }

    // Spectator command must be refused with read_only.
    spectators[0].send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
    let refused = spectators[0].recv_json();
    assert_eq!(refused["type"], "refused");
    assert_eq!(refused["code"], "read_only");
    assert_eq!(
        refused["snapshot"]["action"],
        alice_welcome["snapshot"]["action"]
    );
    assert!(refused["snapshot"]["hud"]["seed"].is_null());

    let mut lobby_viewers = Vec::new();
    let mut alice_lobby = WsClient::connect(addr, "/ws/lobby", Some(&alice_cookie)).unwrap();
    let lw = alice_lobby.recv_json();
    assert_eq!(lw["type"], "welcome");
    assert_eq!(lw["max_users"], 32);
    let public = lw["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["room_id"] == "alice")
        .unwrap();
    assert_eq!(public["survivor"]["name"], "서윤");
    let place = &alice_welcome["snapshot"]["hud"]["place"];
    assert_eq!(place["zone"], "bn/start");
    assert_eq!(place["label"], "비상 대피소");
    assert_eq!(place["z"], 0);
    let address = format!(
        "({},{}) Z+0",
        place["x"].as_i64().unwrap(),
        place["y"].as_i64().unwrap()
    );
    assert_eq!(public["place"]["ko"], format!("비상 대피소 {address}"));
    assert_eq!(public["place"]["en"], format!("evac shelter {address}"));
    assert_eq!(public["clock"]["ko"], "08:00");
    assert!(public["hp"].as_u64().unwrap() > 0);
    assert!(public.get("save_id").is_none() && public.get("seed").is_none());
    assert_eq!(
        alice_welcome["snapshot"]["hud"]["survivor"],
        "서윤 · 생존자"
    );
    lobby_viewers.push(alice_lobby);
    for _ in 1..15 {
        let mut l = WsClient::connect(addr, "/ws/lobby", None).unwrap();
        assert_eq!(l.recv_json()["type"], "welcome");
        lobby_viewers.push(l);
    }

    let (st, _, status_body) = http_req(addr, "GET", "/api/lobby/status", None, None);
    assert_eq!(st, 200);
    let status_json: Value = serde_json::from_str(&status_body).unwrap();
    assert_eq!(status_json["connected_users"], 32);
    assert_eq!(status_json["max_users"], 32);
    assert_eq!(status_json["active_rooms"], 2);

    // 33rd connection must be rejected with 503 Service Unavailable.
    assert_eq!(
        WsClient::connect(addr, "/ws/lobby", None).err().unwrap(),
        503
    );

    // Lobby chat broadcast from alice works; guest chat is rejected.
    lobby_viewers[0].send_text(r#"{"type":"chat","text":"hello 32 users"}"#);
    lobby_viewers[1].send_text(r#"{"type":"chat","text":"guest spam"}"#);
    let mut saw_chat = false;
    let mut saw_err = false;
    // This subscriber also receives the remaining users' join updates.
    // Bound the backlog independently of the two chat responses.
    for _ in 0..DEFAULT_MAX_USERS + 2 {
        let msg = lobby_viewers[1].recv_json();
        if msg["type"] == "chat" && msg["message"]["text"] == "hello 32 users" {
            saw_chat = true;
        }
        if msg["type"] == "error" {
            saw_err = true;
        }
        if saw_chat && saw_err {
            break;
        }
    }
    assert!(saw_chat && saw_err);

    // Dropping one viewer frees a slot so a 33rd connection succeeds.
    drop(lobby_viewers.pop());
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(mut replacement) = WsClient::connect(addr, "/ws/lobby", None) {
            assert_eq!(replacement.recv_json()["type"], "welcome");
            lobby_viewers.push(replacement);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "slot was not released after drop"
        );
        thread::sleep(Duration::from_millis(30));
    }

    // Logging out alice revokes her active player socket with close code 4401.
    let (st, _, _) = http_req(addr, "POST", "/api/lobby/logout", Some(&alice_cookie), None);
    assert_eq!(st, 200);
    assert_eq!(alice_ws.wait_for_close_code(), 4401);

    // Shutdown cleanly and verify isolated saves were written for alice and bob.
    shutdown.store(true, Ordering::Release);
    drop(bob_ws);
    drop(spectators);
    drop(lobby_viewers);
    server.join().unwrap();

    let alice_path = dir.join("saves/alice").join(alice_id).join("autosave.json");
    let bob_path = dir.join("saves/bob").join(bob_id).join("autosave.json");
    let alice = super::room::load_session(
        data,
        maps,
        checkpoint::load(&alice_path).unwrap(),
        Language::Ko,
        &[],
    )
    .unwrap();
    assert_eq!(alice.mission.survivor_name(), Some("서윤"));
    let profile = alice.mission.character().unwrap();
    assert!(profile.female && profile.traits.contains("MYOPIC"));
    assert_eq!(profile.age, 26);
    assert_eq!(profile.stats.strength, 10);
    assert_eq!(profile.skills["survival"], 2);
    let start = alice
        .mission
        .campaign
        .as_ref()
        .unwrap()
        .start_site
        .as_ref()
        .unwrap();
    assert!(!start.site.fallback, "{:?}", start.site);
    assert!(start.site.map.starts_with("shelter"));
    let bob = super::room::load_session(
        data,
        maps,
        checkpoint::load(&bob_path).unwrap(),
        Language::En,
        &[],
    )
    .unwrap();
    assert_eq!(bob.mission.survivor_name(), Some("Pilot"));
    assert_eq!(bob.mission.character().unwrap().profession, "medic_pilot");
    assert_eq!(bob.mission.character().unwrap().location, "sloc_field");
    assert_eq!(
        bob.mission.world.scenario_mission().unwrap().id,
        "MISSION_HELICOPTER_REFUEL"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&alice_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Checks: rapid bursts of player commands coalesce `/ws/lobby` summary updates
/// and spectator frames while delivering the exact final `turns`/`action` state
/// without leaking the seed, and unknown-user login fails cleanly outside locks.
#[test]
fn lobby_coalesces_rapid_summary_and_watcher_bursts_without_losing_final_state() {
    let dir = temp_dir("coalesce");
    let store = AuthStore::open_with_iters(&dir, false, 500).unwrap();
    assert!(store.login("ghost_user", "password123").is_err());

    let (addr, shutdown, server) = start_lobby(&dir, "Coalesce test", ServerTimeouts::default());

    let (st, hdrs, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"burst","password":"password1"}"#),
    );
    assert_eq!(st, 200);
    let cookie = cookie_pair(&hdrs);
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&cookie),
        Some(r#"{"action":"new","draft":{"seed":"77","character":{"name":"Tester"}}}"#),
    );
    assert_eq!(st, 200);

    let mut lobby_ws = WsClient::connect(addr, "/ws/lobby", None).unwrap();
    assert_eq!(lobby_ws.recv_json()["type"], "welcome");
    let launch: Value = serde_json::from_str(&body).unwrap();
    let path = format!(
        "/ws/room/burst?role=player&save_id={}",
        launch["save_id"].as_str().unwrap()
    );
    let mut player_ws = WsClient::connect(addr, &path, Some(&cookie)).unwrap();
    assert_eq!(player_ws.recv_json()["role"], "player");
    let mut watch_ws = WsClient::connect(addr, "/ws/room/burst?role=watch", None).unwrap();
    let watch_welcome = watch_ws.recv_json();
    assert_eq!(watch_welcome["role"], "watch");
    assert!(watch_welcome["snapshot"]["hud"]["seed"].is_null());

    // Drain initial connect/upgrade broadcasts.
    let _ = lobby_ws
        .stream
        .set_read_timeout(Some(Duration::from_millis(120)));
    while lobby_ws.read_frame().is_some() {}

    let mut final_action = 0u64;
    for _ in 0..12 {
        player_ws.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
        let msg = player_ws.recv_json();
        assert_eq!(msg["type"], "snapshot");
        final_action = msg["snapshot"]["action"].as_u64().unwrap();
    }
    assert!(final_action >= 12);

    // Wait up to 800ms for coalesced lobby summary and spectator frames to converge.
    let deadline = Instant::now() + Duration::from_millis(800);
    let mut lobby_updates = 0usize;
    let mut lobby_final_turns = 0u64;
    while Instant::now() < deadline {
        match lobby_ws.read_frame() {
            Some((1, payload)) => {
                let v: Value = serde_json::from_slice(&payload).unwrap();
                if v["type"] == "update" {
                    lobby_updates += 1;
                    if let Some(t) = v["rooms"][0]["turns"].as_u64() {
                        lobby_final_turns = t;
                        if t == final_action {
                            break;
                        }
                    }
                }
            }
            Some(_) => {}
            None => {
                if lobby_final_turns == final_action {
                    break;
                }
            }
        }
    }
    assert_eq!(lobby_final_turns, final_action);
    assert!(
        lobby_updates < 12,
        "expected coalesced lobby updates < 12, got {lobby_updates}"
    );

    let _ = watch_ws
        .stream
        .set_read_timeout(Some(Duration::from_millis(120)));
    let w_deadline = Instant::now() + Duration::from_millis(800);
    let mut watch_final_action = 0u64;
    while Instant::now() < w_deadline {
        match watch_ws.read_frame() {
            Some((1, payload)) => {
                let v: Value = serde_json::from_slice(&payload).unwrap();
                if let Some(snap) = v.get("snapshot") {
                    assert!(snap["hud"]["seed"].is_null());
                    if let Some(a) = snap["action"].as_u64() {
                        watch_final_action = a;
                        if a == final_action {
                            break;
                        }
                    }
                }
            }
            Some(_) => {}
            None => {
                if watch_final_action == final_action {
                    break;
                }
            }
        }
    }
    assert_eq!(watch_final_action, final_action);

    shutdown.store(true, Ordering::Release);
    drop(player_ws);
    drop(watch_ws);
    drop(lobby_ws);
    server.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

fn opposite_dir(dir: Direction) -> Direction {
    match dir {
        Direction::North => Direction::South,
        Direction::South => Direction::North,
        Direction::East => Direction::West,
        Direction::West => Direction::East,
        Direction::NorthEast => Direction::SouthWest,
        Direction::NorthWest => Direction::SouthEast,
        Direction::SouthEast => Direction::NorthWest,
        Direction::SouthWest => Direction::NorthEast,
    }
}

/// Reproducible `#[ignore]` save seeder for the 16-worker 250-300 day lobby
/// stress test. Creates `worker1..worker16` saves under `CRT_STRESS16_DIR`
/// (default `/tmp/crt-stress16-lobby`) with full campaign/horde rules and real
/// surface valley monsters/NPCs intact as a parked zone (`Z+0`). Each survivor
/// descends the real shelter stairs into the concrete, monster-free basement
/// (`shelter_under`, `Z-1`) with an `atomic_lamp`, seasonal bedding/clothes,
/// 2,500 non-perishable pemmican, 12×60L metal tanks of clean water, and
/// perishable aging probes (`apple`, `meat_cooked`).
#[test]
#[ignore]
fn seed_16_longplay_lobby_saves() {
    use std::collections::{BTreeMap, VecDeque};

    let base = std::env::var_os("CRT_STRESS16_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/crt-stress16-lobby"));
    let saves_root = base.join("saves");
    let _ = fs::remove_dir_all(&saves_root);
    fs::create_dir_all(&saves_root).unwrap();
    set_mode(&base, 0o700);
    set_mode(&saves_root, 0o700);

    let (data, maps) = world_data();
    let water_clean = data.item_kind("water_clean").expect("water_clean item");
    let dd = data_dir();

    for i in 1..=16usize {
        let user = format!("worker{i}");
        let hordes = (9..=12).contains(&i) || (15..=16).contains(&i);
        let seed = 3000 + i as u64;
        let user_dir = saves_root.join(&user);
        // This long-play fixture deliberately needs the original shelter basement.
        let options = crt_core::character::CharacterOptions {
            name: Some(user.clone()),
            ..Default::default()
        };
        let survivor = crate::view::creation::survivor(
            data,
            &data.character_catalog().unwrap(),
            &options,
            Language::Ko,
            Language::En,
        );
        let save_id = super::room::new_save(&user_dir, &survivor).unwrap();
        let save_dir = user_dir.join(&save_id);
        let manual_path = save_dir.join("character.json");
        let mut mission = crate::mission::Start {
            campaign: true,
            seed: Some(seed),
            wandering_hordes: hordes,
            random_npcs: hordes,
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .expect("create session");
        mission.world.set_pickup_limit_capacity(true).unwrap();
        let mut session = crate::controls::Session::new(mission);
        session.set_export_language(Language::Ko);
        let prev_manual_pickup = session.mission.world.manual_pickup();
        session.mission.world.set_manual_pickup(true);
        let surface_monsters = session.mission.world.monsters().len();
        let visible_monsters = session
            .mission
            .world
            .monsters()
            .iter()
            .filter(|m| session.mission.world.can_see_monster(m))
            .count();
        assert_eq!(
            visible_monsters, 0,
            "{user} starting shelter must have 0 visible monsters"
        );

        // Walk to the real valley shelter stairs down and descend into Z-1.
        let stairs_pos = crt_core::overmap::Overmap::new(seed)
            .vertical_access(crt_core::overmap::Vertical::Down)
            .expect("valley shelter stairs down");
        let origin = session.mission.world.player();
        let path: Vec<Direction> = {
            let map = session.mission.world.map();
            let mut queue = VecDeque::from([origin]);
            let mut came_from: BTreeMap<(u16, u16), ((u16, u16), Direction)> = BTreeMap::new();
            let mut found = false;
            while let Some(cur) = queue.pop_front() {
                if cur == stairs_pos {
                    found = true;
                    break;
                }
                for dir in [
                    Direction::East,
                    Direction::West,
                    Direction::South,
                    Direction::North,
                ] {
                    let Some(next) = cur.neighbor(dir) else {
                        continue;
                    };
                    if next == origin || came_from.contains_key(&(next.x, next.y)) {
                        continue;
                    }
                    let passable = map.at(next).is_some_and(|c| {
                        c.move_cost().is_some()
                            || c.terrain.flags.contains("DOOR")
                            || c.terrain.id.contains("door")
                    });
                    if !passable {
                        continue;
                    }
                    came_from.insert((next.x, next.y), ((cur.x, cur.y), dir));
                    queue.push_back(next);
                }
            }
            assert!(
                found,
                "{user} BFS failed from {origin:?} to stairs {stairs_pos:?}"
            );
            let mut steps = Vec::new();
            let mut cursor = (stairs_pos.x, stairs_pos.y);
            while cursor != (origin.x, origin.y) {
                let (prev, dir) = came_from[&cursor];
                steps.push(dir);
                cursor = prev;
            }
            steps.reverse();
            steps
        };
        for dir in path {
            let outcome = session.mission.world.apply(Action::Step(dir));
            if !matches!(outcome, Outcome::Moved) {
                let opened = session.mission.world.apply(Action::Open(dir));
                assert!(
                    matches!(opened, Outcome::Opened),
                    "{user} open {dir:?}: {opened:?} (step was {outcome:?})"
                );
                let stepped = session.mission.world.apply(Action::Step(dir));
                assert!(
                    matches!(stepped, Outcome::Moved),
                    "{user} step {dir:?} after open: {stepped:?}"
                );
            }
        }
        assert_eq!(session.mission.world.player(), stairs_pos);
        session
            .mission
            .travel_vertical(crt_core::overmap::Vertical::Down)
            .expect("descend into shelter basement");
        assert_eq!(session.mission.world.elevation(), -1);
        assert!(
            session.mission.world.monsters().is_empty(),
            "{user} shelter_under basement must be monster-free"
        );

        let start_pos = session.mission.world.player();
        let mut step_dir = None;
        for dir in [
            Direction::East,
            Direction::West,
            Direction::South,
            Direction::North,
        ] {
            if matches!(
                session.mission.world.apply(Action::Step(dir)),
                Outcome::Moved
            ) {
                step_dir = Some(dir);
                break;
            }
        }
        let dir = step_dir.expect("walkable tile adjacent to basement start");
        let pantry_pos = session.mission.world.player();
        let _ = session
            .mission
            .world
            .place_single_by_id(start_pos, "atomic_lamp")
            .unwrap();
        let _ = session
            .mission
            .world
            .place_single_by_id(start_pos, "sleeping_bag")
            .unwrap();
        let _ = session
            .mission
            .world
            .place_single_by_id(start_pos, "down_blanket")
            .unwrap();
        assert!(matches!(
            session.mission.world.apply(Action::Step(opposite_dir(dir))),
            Outcome::Moved
        ));
        assert_eq!(session.mission.world.player(), start_pos);

        // Equip everyday shelter clothing.
        for item_id in ["backpack", "jeans", "tshirt", "socks"] {
            let kind = data.item_kind(item_id).unwrap();
            if session.mission.world.armor_stats(kind).is_none() {
                continue;
            }
            let id = session
                .mission
                .world
                .place_single_by_id(pantry_pos, item_id)
                .unwrap();
            let picked = session.mission.world.apply(Action::Pickup(id));
            assert!(
                matches!(picked, Outcome::PickedUp(_)),
                "{user} pickup {item_id}: {picked:?}"
            );
            if !session.mission.world.instance(id).unwrap().equipped {
                let worn = session.mission.world.apply(Action::ToggleInstance(id));
                assert!(
                    matches!(worn, Outcome::Worn(_)),
                    "{user} wear {item_id}: {worn:?}"
                );
            }
        }

        // Gather winter gear into inventory (stowed initially) or pantry if pack is full.
        let mut winter_carried = 0usize;
        let mut winter_pantry = 0usize;
        for item_id in [
            "coat_winter",
            "boots_winter",
            "gloves_winter",
            "hat_knit",
            "scarf",
            "long_underpants",
        ] {
            let kind = data.item_kind(item_id).unwrap();
            if session.mission.world.armor_stats(kind).is_none() {
                continue;
            }
            let id = session
                .mission
                .world
                .place_single_by_id(pantry_pos, item_id)
                .unwrap();
            if matches!(
                session.mission.world.apply(Action::Pickup(id)),
                Outcome::PickedUp(_)
            ) {
                if session.mission.world.instance(id).unwrap().equipped {
                    let _ = session.mission.world.apply(Action::ToggleInstance(id));
                }
                winter_carried += 1;
            } else {
                winter_pantry += 1;
            }
        }

        // Place durable rations, 12×60L clean-water tanks, and perishable probes.
        session
            .mission
            .world
            .place_item_by_id(pantry_pos, "pemmican", 2500)
            .unwrap();
        for _ in 0..12 {
            let tank = session
                .mission
                .world
                .place_single_by_id(pantry_pos, "metal_tank")
                .unwrap();
            let _ = session
                .mission
                .world
                .place_liquid(tank, water_clean, 240)
                .unwrap();
        }
        for _ in 0..2 {
            let _ = session
                .mission
                .world
                .place_single_by_id(pantry_pos, "apple")
                .unwrap();
            let _ = session
                .mission
                .world
                .place_single_by_id(pantry_pos, "meat_cooked")
                .unwrap();
        }

        // Restore initial pickup mode so checkpoint rule validation matches.
        session.mission.world.set_manual_pickup(prev_manual_pickup);
        let clock = session.mission.clock();
        checkpoint::Slot {
            path: &manual_path,
            data_dir: &dd,
            data,
        }
        .save(&session)
        .expect("save seeded campaign");

        set_mode(&user_dir, 0o700);
        set_mode(&save_dir, 0o700);
        set_mode(&manual_path, 0o600);

        // Verify load + restore_authorized round-trip.
        let loaded = checkpoint::load(&manual_path).expect("verify load");
        let restored = checkpoint::restore_authorized(loaded, data, Some(maps), &[])
            .expect("verify restore_authorized");
        assert_eq!(restored.mission.seed(), Some(seed));
        assert_eq!(restored.mission.world.elevation(), -1);
        assert_eq!(restored.mission.world.visited_zones().count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&manual_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        println!(
            "seeded {user} save={save_id} seed={seed} surface_monsters={surface_monsters} z={} zones={} start={start_pos:?} pantry={pantry_pos:?} winter=({winter_carried} carried, {winter_pantry} pantry) clock={clock:?} -> {}",
            restored.mission.world.elevation(),
            restored.mission.world.visited_zones().count(),
            manual_path.display()
        );
    }
}

#[cfg(unix)]
mod guest_tests {
    use super::*;

    const PLAY: &str =
        r#"{"action":"new","expected_user":null,"draft":{"seed":"77","character":{"name":"Min"}}}"#;

    struct Launch {
        cookie: String,
        room: String,
        save_id: String,
    }

    impl Launch {
        fn path(&self) -> String {
            format!(
                "/ws/room/{}?role=player&save_id={}",
                self.room, self.save_id
            )
        }

        fn resume(&self) -> String {
            serde_json::json!({"action": "resume", "expected_user": self.room, "save_id": self.save_id}).to_string()
        }
    }

    struct GuestLobby {
        addr: std::net::SocketAddr,
        parent: PathBuf,
        root: PathBuf,
        shutdown: Arc<AtomicBool>,
        server: Option<thread::JoinHandle<()>>,
    }

    fn eventually(description: &str, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while !ready() {
            assert!(Instant::now() < deadline, "{description}");
            thread::sleep(Duration::from_millis(25));
        }
    }

    impl GuestLobby {
        fn start(idle: Duration, capacity: usize) -> Self {
            let (data, maps) = world_data();
            let parent = temp_dir("guests");
            // Even a parent containing a real lobby must never be loaded or removed.
            fs::write(parent.join("accounts.json"), b"not an account store").unwrap();
            fs::write(parent.join("keep"), b"existing save").unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&shutdown);
            let lobby_dir = parent.clone();
            let server = thread::spawn(move || {
                serve_lobby_on(
                    listener,
                    data,
                    maps,
                    &data_dir(),
                    LobbyConfig {
                        compatibility: None,
                        plan: None,
                        mods: ModIndex::discover(&data_dir().join("../mods")).ok(),
                        mod_sets: DEFAULT_PACKS,
                        roots: StaticRoots::new(None, None, None),
                        allowed_hosts: AllowedHosts::default(),
                        languages: Languages::new(&data_dir(), None),
                        locale: None,
                        lobby_dir,
                        max_users: capacity,
                        motd: String::new(),
                        secure_cookie: true,
                        guest_idle: Some(idle),
                    },
                    stop,
                    ServerTimeouts::default(),
                    Duration::from_secs(60),
                    500,
                )
                .unwrap();
            });
            let (code, headers, body) = http_req(addr, "GET", "/api/lobby/status", None, None);
            assert_eq!(code, 200);
            assert!(!headers.iter().any(|(name, _)| name == "set-cookie"));
            let status: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(status["guest_idle_seconds"], idle.as_secs());
            assert!(status["user"].is_null());
            let root = fs::read_dir(&parent)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|path| path.is_dir())
                .unwrap();
            assert_eq!(fs::read_dir(root.join("saves")).unwrap().count(), 0);
            Self {
                addr,
                parent,
                root,
                shutdown,
                server: Some(server),
            }
        }

        fn play(&self) -> Launch {
            let (code, headers, body) =
                http_req(self.addr, "POST", "/api/lobby/play", None, Some(PLAY));
            assert_eq!(code, 200, "{body}");
            let cookie = cookie_pair(&headers);
            assert!(cookie.starts_with("__Host-crt_guest="));
            let header = &headers
                .iter()
                .find(|(name, _)| name == "set-cookie")
                .unwrap()
                .1;
            assert!(header.contains("Path=/; HttpOnly; SameSite=Strict; Secure"));
            assert!(!header.contains("Max-Age") && !header.contains("Domain="));
            let result: Value = serde_json::from_str(&body).unwrap();
            let id = result["room_id"].as_str().unwrap().to_owned();
            assert!(id.starts_with("guest-"));
            assert!(!body.contains(cookie.split_once('=').unwrap().1));
            let save_id = result["save_id"].as_str().unwrap().to_owned();
            let auto = self
                .root
                .join("saves")
                .join(&id)
                .join(&save_id)
                .join("autosave.json");
            let checkpoint: Value = serde_json::from_slice(&fs::read(auto).unwrap()).unwrap();
            assert_eq!(checkpoint["game"]["character"]["name"], "Min");
            assert_eq!(checkpoint["game"]["actions"], "");
            Launch {
                cookie,
                room: id,
                save_id,
            }
        }

        fn status(&self, cookie: &str) -> Value {
            let (code, _, body) =
                http_req(self.addr, "GET", "/api/lobby/status", Some(cookie), None);
            assert_eq!(code, 200);
            serde_json::from_str(&body).unwrap()
        }

        fn player(&self, launch: &Launch) -> (WsClient, Value) {
            let mut client =
                WsClient::connect(self.addr, &launch.path(), Some(&launch.cookie)).unwrap();
            let welcome = client.recv_json();
            assert_eq!(welcome["role"], "player");
            assert_eq!(welcome["tilesets"], serde_json::json!([]));
            (client, welcome["snapshot"].clone())
        }

        fn quit(&self, mut player: WsClient, cookie: &str) {
            player.send_text(r#"{"type":"command","command":{"cmd":"quit"}}"#);
            assert_eq!(player.recv_json()["reply"], "quit");
            drop(player);
            eventually("room save and exit", || {
                self.status(cookie)["active_room"].is_null()
            });
        }
    }

    impl Drop for GuestLobby {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Release);
            let result = self.server.take().unwrap().join();
            if !thread::panicking() {
                result.unwrap();
                assert!(!self.root.exists());
                assert_eq!(
                    fs::read(self.parent.join("accounts.json")).unwrap(),
                    b"not an account store"
                );
                assert_eq!(
                    fs::read(self.parent.join("keep")).unwrap(),
                    b"existing save"
                );
            }
            let _ = fs::remove_dir_all(&self.parent);
        }
    }

    /// A TLS guest proxy must reject a plain HTTP browser origin before
    /// starting a game or upgrading a socket, even when the host matches.
    #[test]
    fn secure_guests_require_https_origin_for_play_and_sockets() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 2);
        for (line, extra) in [
            ("POST /api/lobby/play", format!("Content-Length: {}\r\n\r\n{PLAY}", PLAY.len())),
            ("GET /ws/lobby", "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n".to_owned()),
        ] {
            let addr = lobby.addr;
            let mut stream = TcpStream::connect(addr).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(stream, "{line} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n{extra}").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 403 "), "{line}");
            assert!(!response.to_ascii_lowercase().contains("set-cookie:"));
        }
        assert_eq!(fs::read_dir(lobby.root.join("saves")).unwrap().count(), 0);
    }

    /// Two visitors can play without accounts. Verify separate ownership and
    /// saves, then delete one session while its game and a spectator are live.
    #[test]
    fn guest_play_is_private_to_its_cookie_and_deletion_closes_the_room() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 8);
        for path in ["/api/lobby/register", "/api/lobby/login"] {
            let (code, _, _) = http_req(
                lobby.addr,
                "POST",
                path,
                None,
                Some(r#"{"username":"guest","password":"unused"}"#),
            );
            assert_eq!(code, 404);
        }
        let alice = lobby.play();
        let bob = lobby.play();
        assert_ne!(alice.cookie, bob.cookie);
        assert_ne!(alice.room, bob.room);
        assert!(!lobby.root.join("accounts.json").exists());
        let url = alice.path();
        assert_eq!(WsClient::connect(lobby.addr, &url, None).err(), Some(401));
        assert_eq!(
            WsClient::connect(lobby.addr, &url, Some(&bob.cookie)).err(),
            Some(403)
        );
        let (mut player, _) = lobby.player(&alice);
        let (mut other, _) = lobby.player(&bob);
        let mut watcher = WsClient::connect(
            lobby.addr,
            &format!("/ws/room/{}?role=watch", alice.room),
            None,
        )
        .unwrap();
        let welcome = watcher.recv_json();
        assert_eq!(welcome["role"], "watch");
        assert!(welcome["snapshot"]["hud"]["seed"].is_null());
        assert!(!welcome.to_string().contains(&alice.save_id));
        let mut tab = WsClient::connect(lobby.addr, "/ws/lobby", Some(&alice.cookie)).unwrap();
        assert_eq!(tab.recv_json()["type"], "welcome");
        tab.send_text(r#"{"type":"chat","text":"guest spam"}"#);
        loop {
            let msg = tab.recv_json();
            if msg["type"] != "update" {
                assert_eq!(msg["type"], "error");
                break;
            }
        }
        player.send_text(r#"{"type":"command","command":{"cmd":"save"}}"#);
        assert_eq!(player.recv_json()["type"], "snapshot");
        let directory = lobby.root.join("saves").join(&alice.room);
        let manual = |guest: &Launch| {
            lobby
                .root
                .join("saves")
                .join(&guest.room)
                .join(&guest.save_id)
                .join("character.json")
        };
        eventually("player's save", || manual(&alice).is_file());
        assert!(!manual(&bob).exists());
        for guest in [&alice, &bob] {
            let status = lobby.status(&guest.cookie);
            assert_eq!(status["saves"].as_array().unwrap().len(), 1);
            assert_eq!(status["saves"][0]["save_id"], guest.save_id);
        }
        // An older tab may have the new guest's cookie. Its stale buttons
        // must not create, resume or delete anything for that guest.
        let stale_logout = serde_json::json!({"expected_user": bob.room}).to_string();
        for (path, body) in [
            ("/api/lobby/play", PLAY),
            ("/api/lobby/play", &bob.resume()),
            ("/api/lobby/logout", &stale_logout),
        ] {
            let (code, headers, response) =
                http_req(lobby.addr, "POST", path, Some(&alice.cookie), Some(body));
            assert_eq!(code, 409, "{response}");
            assert_eq!(
                serde_json::from_str::<Value>(&response).unwrap()["error"],
                "account_changed"
            );
            assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
        }
        assert!(manual(&alice).is_file());
        assert_eq!(lobby.status(&alice.cookie)["user"]["id"], alice.room);
        let logout = serde_json::json!({"expected_user": alice.room}).to_string();
        let (code, headers, _) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/logout",
            Some(&alice.cookie),
            Some(&logout),
        );
        assert_eq!(code, 200);
        assert!(headers
            .iter()
            .any(|(name, value)| name == "set-cookie" && value.contains("Max-Age=0")));
        assert_eq!(player.wait_for_close_code(), 4401);
        assert_eq!(watcher.wait_for_close_code(), 4401);
        eventually("deleted files and room", || {
            !directory.exists() && lobby.status(&alice.cookie)["active_rooms"] == 1
        });
        assert!(lobby.status(&alice.cookie)["user"].is_null());
        assert_eq!(lobby.status(&bob.cookie)["user"]["id"], bob.room);
        other.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
        assert_eq!(other.recv_json()["type"], "snapshot");
    }

    /// Preview and rejected launches must never assign a guest cookie. Try an
    /// old mode, a malformed character, a stale identity and a missing session.
    #[test]
    fn previews_and_rejected_guest_requests_do_not_claim_a_session() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 2);
        let preview = r#"{"seed":"77","character":{"name":null}}"#;
        let (code, headers, _) = http_req(
            lobby.addr,
            "POST",
            "/api/creation/preview?lang=en",
            None,
            Some(preview),
        );
        assert_eq!(code, 200);
        assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
        for (request, expected) in [
            (r#"{"mode":"campaign"}"#, 400),
            (
                r#"{"action":"new","draft":{"seed":"77","character":{"name":"Min","scenario":"unknown"}}}"#,
                400,
            ),
            (
                r#"{"action":"new","expected_user":"old","draft":{"seed":"77","character":{"name":"Min"}}}"#,
                409,
            ),
            (r#"{"action":"resume","save_id":"0000000000000000"}"#, 401),
            (
                r#"{"action":"resume","save_id":"0000000000000000","expected_user":"old"}"#,
                401,
            ),
        ] {
            let (code, headers, body) =
                http_req(lobby.addr, "POST", "/api/lobby/play", None, Some(request));
            assert_eq!(code, expected, "{body}");
            let message = serde_json::from_str::<Value>(&body).unwrap();
            match code {
                409 => assert_eq!(message["error"], "account_changed"),
                401 => assert_eq!(message["error"], "guest_expired"),
                _ => {}
            }
            assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
        }
        eventually("no orphaned sessions", || {
            fs::read_dir(lobby.root.join("saves")).unwrap().count() == 0
        });
    }

    /// Fill each temporary character slot with a namesake. Reject a fifth
    /// start without overwriting a save and reopen the first using its key.
    #[test]
    fn guest_can_resume_at_the_temporary_save_limit() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 2);
        let mut guest = lobby.play();
        let first = guest.save_id.clone();
        let start = serde_json::json!({
            "action": "new", "expected_user": guest.room,
            "draft": {"seed":"77", "character":{"name":"Min"}}
        })
        .to_string();
        let directory = lobby.root.join("saves").join(&guest.room);
        let checkpoint = directory.join(&first).join("autosave.json");
        let (player, _) = lobby.player(&guest);
        lobby.quit(player, &guest.cookie);
        let original = fs::read(&checkpoint).unwrap();
        for _ in 1..4 {
            let (code, headers, body) = http_req(
                lobby.addr,
                "POST",
                "/api/lobby/play",
                Some(&guest.cookie),
                Some(&start),
            );
            assert_eq!(code, 200, "{body}");
            assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
            let result: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(result["room_id"], guest.room);
            guest.save_id = result["save_id"].as_str().unwrap().to_owned();
            let (player, _) = lobby.player(&guest);
            lobby.quit(player, &guest.cookie);
        }
        let (code, _, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/play",
            Some(&guest.cookie),
            Some(&start),
        );
        assert_eq!(code, 409, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            "guest_save_limit"
        );
        assert_eq!(fs::read_dir(directory).unwrap().count(), 4);
        assert_eq!(
            lobby.status(&guest.cookie)["saves"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        assert!(fs::read(checkpoint).unwrap() == original);
        guest.save_id = first;
        let (code, _, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/play",
            Some(&guest.cookie),
            Some(&guest.resume()),
        );
        assert_eq!(code, 200, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["save_id"],
            guest.save_id
        );
        let (player, _) = lobby.player(&guest);
        lobby.quit(player, &guest.cookie);
    }

    /// Quit and reopen a game with the same browser cookie. Temporary saves
    /// survive room shutdown, but rejected starts leave no orphaned directory.
    #[test]
    fn guest_resumes_saved_turn_and_capacity_failure_rolls_back() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 1);
        let guest = lobby.play();
        let (code, headers, _) = http_req(lobby.addr, "POST", "/api/lobby/play", None, Some(PLAY));
        assert_eq!(code, 503);
        assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
        eventually("capacity rollback", || {
            fs::read_dir(lobby.root.join("saves")).unwrap().count() == 1
        });
        let (mut client, start) = lobby.player(&guest);
        client.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
        let next = client.recv_json()["snapshot"]["action"].as_u64().unwrap();
        assert!(next > start["action"].as_u64().unwrap());
        lobby.quit(client, &guest.cookie);
        let (code, headers, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/play",
            Some(&guest.cookie),
            Some(&guest.resume()),
        );
        assert_eq!(code, 200, "{body}");
        assert!(!headers.iter().any(|(key, _)| key == "set-cookie"));
        let result: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(result["room_id"], guest.room);
        assert_eq!(result["save_id"], guest.save_id);
        // The client action counter starts over after restoring a checkpoint.
        // Verify both turns in the actual save, including the pre-reload turn.
        // Loading an autosave deliberately preserves the old manual slot.
        let save = lobby
            .root
            .join("saves")
            .join(&guest.room)
            .join(&guest.save_id)
            .join("autosave.json");
        let commands = || {
            serde_json::from_slice::<Value>(&fs::read(&save).unwrap()).unwrap()["game"]["actions"]
                .clone()
        };
        assert_eq!(commands(), "5");
        let (mut resumed, restored) = lobby.player(&guest);
        assert_eq!(restored["hud"]["seed"], start["hud"]["seed"]);
        resumed.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
        assert_eq!(resumed.recv_json()["type"], "snapshot");
        lobby.quit(resumed, &guest.cookie);
        assert_eq!(commands(), "55");
    }

    /// Accelerate the idle limit on a live server. A connected owner keeps
    /// playing, but a lobby tab and a spectator cannot extend a dropped game.
    #[test]
    fn guest_idle_timeout_ignores_spectators_and_lobby_tabs() {
        let idle = Duration::from_secs(3);
        let lobby = GuestLobby::start(idle, 5);
        let guest = lobby.play();
        let (mut player, _) = lobby.player(&guest);
        let mut tab = WsClient::connect(lobby.addr, "/ws/lobby", Some(&guest.cookie)).unwrap();
        assert_eq!(tab.recv_json()["type"], "welcome");
        let mut spectator = WsClient::connect(
            lobby.addr,
            &format!("/ws/room/{}?role=watch", guest.room),
            None,
        )
        .unwrap();
        assert_eq!(spectator.recv_json()["role"], "watch");
        thread::sleep(idle + Duration::from_millis(250));
        assert_eq!(lobby.status(&guest.cookie)["user"]["id"], guest.room);
        player.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
        assert_eq!(player.recv_json()["type"], "snapshot");
        drop(player);
        let dir = lobby.root.join("saves").join(guest.room);
        let auto = dir.join(guest.save_id).join("autosave.json");
        eventually("disconnected player save", || {
            let Ok(bytes) = fs::read(&auto) else {
                return false;
            };
            serde_json::from_slice::<Value>(&bytes).unwrap()["game"]["actions"] == "5"
        });
        eventually("automatic expiry without HTTP traffic", || !dir.exists());
        assert_eq!(spectator.wait_for_close_code(), 4401);
        assert!(lobby.status(&guest.cookie)["user"].is_null());
        assert!(lobby.status(&guest.cookie)["saves"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    /// What: an anonymous guest visitor loads non-default data mods and previews
    /// their character catalog without minting a guest cookie or save folder,
    /// while scripted mods and mismatched `expected_user` values are refused.
    /// Why: guest mode has no account login, so `POST /api/lobby/mods` must
    /// share the `__guest__` bucket instead of calling `begin_guest` or opening
    /// Lua scripts.
    #[test]
    fn guest_can_load_data_mods_without_an_account_or_scripts() {
        let lobby = GuestLobby::start(Duration::from_secs(60), 4);
        let scripted = serde_json::json!({ "mods": ["bn", "speedydex"] }).to_string();
        let (code, _, body) =
            http_req(lobby.addr, "POST", "/api/lobby/mods", None, Some(&scripted));
        assert_eq!(code, 400, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            "mods_scripts"
        );
        let wrong_user =
            serde_json::json!({ "mods": ["bn", "MMA"], "expected_user": "guest-other" })
                .to_string();
        let (code, _, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/mods",
            None,
            Some(&wrong_user),
        );
        assert_eq!(code, 409, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            "account_changed"
        );
        let ask = serde_json::json!({ "mods": ["bn", "MMA"] }).to_string();
        let deadline = Instant::now() + Duration::from_secs(120);
        let key = loop {
            let (code, headers, body) =
                http_req(lobby.addr, "POST", "/api/lobby/mods", None, Some(&ask));
            assert!(!headers.iter().any(|(name, _)| name == "set-cookie"));
            let val: Value = serde_json::from_str(&body).unwrap();
            assert!(matches!(code, 200 | 202), "{code} {body}");
            if code == 200 {
                break val["key"].as_str().unwrap().to_owned();
            }
            assert!(Instant::now() < deadline, "mod pack stayed loading: {body}");
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(fs::read_dir(lobby.root.join("saves")).unwrap().count(), 0);
        let (code, _, body) = http_req(
            lobby.addr,
            "GET",
            &format!("/api/creation?lang=en&mods={key}"),
            None,
            None,
        );
        assert_eq!(code, 200, "{body}");
        assert!(body.contains("mma_battle_angel"));
    }

    /// What: an anonymous guest starts the tutorial without an account, and a
    /// guest who already holds four regular saves can still start the tutorial
    /// without counting it against `GUEST_SAVE_LIMIT`.
    /// Why: tutorial saves live in non-hex `tutorial/` directories and must
    /// never block regular play or expose a guest save slot.
    #[test]
    fn guest_tutorial_works_anonymously_and_bypasses_save_limit() {
        let lobby = GuestLobby::start(Duration::from_secs(90), 4);
        let tut = serde_json::json!({ "action": "tutorial", "done": [] }).to_string();
        let (code, headers, body) =
            http_req(lobby.addr, "POST", "/api/lobby/play", None, Some(&tut));
        assert_eq!(code, 200, "{body}");
        let cookie = cookie_pair(&headers);
        let res: Value = serde_json::from_str(&body).unwrap();
        let tut_room = res["room_id"].as_str().unwrap().to_owned();
        let guest_id = super::super::tutorial_player(&tut_room).expect("tutorial room suffix");
        assert!(guest_id.starts_with("guest-"));
        assert!(lobby.status(&cookie)["saves"]
            .as_array()
            .unwrap()
            .is_empty());
        // Quit tutorial socket before starting regular saves.
        let path = format!(
            "/ws/room/{tut_room}?role=player&save_id={}",
            res["save_id"].as_str().unwrap()
        );
        let mut ws = WsClient::connect(lobby.addr, &path, Some(&cookie)).unwrap();
        assert_eq!(ws.recv_json()["role"], "player");
        ws.send_text(r#"{"type":"command","command":{"cmd":"save_quit"}}"#);
        assert_eq!(ws.recv_json()["reply"], "quit");
        eventually("tutorial room closed", || {
            lobby.status(&cookie)["active_room"].is_null()
        });
        assert!(lobby.status(&cookie)["saves"]
            .as_array()
            .unwrap()
            .is_empty());
        // Fill all 4 regular guest save slots.
        let start = serde_json::json!({
            "action": "new", "expected_user": guest_id,
            "draft": {"seed": "77", "character": {"name": "Min"}}
        })
        .to_string();
        for _ in 0..4 {
            let (code, _, body) = http_req(
                lobby.addr,
                "POST",
                "/api/lobby/play",
                Some(&cookie),
                Some(&start),
            );
            assert_eq!(code, 200, "{body}");
            let r: Value = serde_json::from_str(&body).unwrap();
            let p = format!(
                "/ws/room/{guest_id}?role=player&save_id={}",
                r["save_id"].as_str().unwrap()
            );
            let mut s = WsClient::connect(lobby.addr, &p, Some(&cookie)).unwrap();
            assert_eq!(s.recv_json()["role"], "player");
            s.send_text(r#"{"type":"command","command":{"cmd":"save_quit"}}"#);
            assert_eq!(s.recv_json()["reply"], "quit");
            eventually("regular room closed", || {
                lobby.status(&cookie)["active_room"].is_null()
            });
        }
        assert_eq!(lobby.status(&cookie)["saves"].as_array().unwrap().len(), 4);
        // 5th regular save is refused, yet tutorial still opens.
        let (code, _, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/play",
            Some(&cookie),
            Some(&start),
        );
        assert_eq!(code, 409, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            "guest_save_limit"
        );
        let tut_again =
            serde_json::json!({ "action": "tutorial", "done": [], "expected_user": guest_id })
                .to_string();
        let (code, _, body) = http_req(
            lobby.addr,
            "POST",
            "/api/lobby/play",
            Some(&cookie),
            Some(&tut_again),
        );
        assert_eq!(code, 200, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["room_id"],
            tut_room
        );
    }
}

/// What: `room::urgent_watcher_update` treats the first Victory frame of a
/// living winner as urgent so spectators receive Victory even when the
/// player dismisses it within `WATCHER_MIN_INTERVAL`, then falls back to
/// normal throttling for subsequent frames (#384).
/// Why: rapid `Esc` after closing the portal skipped Victory completely.
/// How: assert all combinations of `quit`, `recorded_morgue`,
/// `sent_victory`, `Phase`, and `victory_open`.
#[test]
fn urgent_watcher_update_delivers_first_living_victory() {
    use crate::mission::Phase;
    // First living Victory sends immediately.
    assert!(super::room::urgent_watcher_update(
        false,
        false,
        false,
        Phase::Exploring,
        true
    ));
    // Already-sent Victory and ordinary turns stay throttled.
    assert!(!super::room::urgent_watcher_update(
        false,
        false,
        true,
        Phase::Exploring,
        true
    ));
    assert!(!super::room::urgent_watcher_update(
        false,
        false,
        true,
        Phase::Exploring,
        false
    ));
    // Quit and terminal phases remain urgent.
    assert!(super::room::urgent_watcher_update(
        true,
        true,
        true,
        Phase::Exploring,
        false
    ));
    assert!(super::room::urgent_watcher_update(
        false,
        false,
        true,
        Phase::Dead,
        false
    ));
}
