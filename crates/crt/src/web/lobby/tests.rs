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

use crt_core::{Action, Catalog, Direction, MapLibrary, Outcome};
use serde_json::Value;

use super::{
    auth::{hex_encode, pbkdf2_hmac_sha256, set_mode, sha256, validate_username, AuthStore},
    room::create_or_load_session,
    serve_lobby_on,
    state::GameMode,
    LobbyConfig, DEFAULT_MAX_USERS,
};
use crate::{
    checkpoint,
    translate::Languages,
    view::Language,
    web::{AllowedHosts, ServerTimeouts, StaticRoots},
};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn world_data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load_with_start_maps(&data_dir()).expect("load start maps"))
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

fn http_req(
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
        req.push_str(&format!("Origin: http://{addr}\r\n"));
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(payload);
    s.write_all(req.as_bytes()).unwrap();
    // Registration acknowledges the atomic account write, including fsync.
    // Wait for that single response without resubmitting the POST. Keep all
    // other HTTP requests on the short budget, even with a partial response.
    let budget = match (method, path) {
        ("POST", "/api/lobby/register") => Duration::from_secs(20),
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

fn cookie_pair(headers: &[(String, String)]) -> String {
    let set = headers
        .iter()
        .find(|(k, _)| k == "set-cookie")
        .map(|(_, v)| v.as_str())
        .expect("set-cookie header");
    set.split(';').next().unwrap().to_owned()
}

struct WsClient {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl WsClient {
    fn connect(addr: std::net::SocketAddr, path: &str, cookie: Option<&str>) -> Result<Self, u16> {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Origin: http://{addr}\r\n\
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

    fn send_text(&mut self, text: &str) {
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
    fn recv_json(&mut self) -> Value {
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

/// Checks: full 32-user DCSS-style lobby lifecycle — ownership enforcement,
/// 32 simultaneous WS connections (players + spectators + lobby viewers),
/// 33rd rejection with HTTP 503 and recovery after disconnect, spectator seed
/// redaction, chat broadcast/guest refusal, logout close 4401, and isolated
/// per-user save directories.
#[test]
fn lobby_serves_32_concurrent_users_rejects_33rd_and_isolates_rooms() {
    let dir = temp_dir("32users");
    let (data, maps) = world_data();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = Arc::clone(&shutdown);
    let server_dir = dir.clone();

    let server = thread::spawn(move || {
        serve_lobby_on(
            listener,
            data,
            maps,
            &data_dir(),
            LobbyConfig {
                roots: StaticRoots::from_data_dir(&data_dir()),
                allowed_hosts: AllowedHosts::default(),
                languages: Languages::new(&data_dir(), None),
                locale: None,
                lobby_dir: server_dir,
                max_users: DEFAULT_MAX_USERS,
                motd: "Test 32-user lobby".to_owned(),
                secure_cookie: false,
            },
            server_shutdown,
            ServerTimeouts::default(),
            Duration::from_secs(60),
            500,
        )
        .unwrap();
    });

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

    // Start two isolated rooms.
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&alice_cookie),
        Some(r#"{"mode":"campaign","seed":42,"fresh":false}"#),
    );
    assert_eq!(st, 200, "{body}");
    let (st, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&bob_cookie),
        Some(r#"{"mode":"tutorial","fresh":false}"#),
    );
    assert_eq!(st, 200, "{body}");

    // Ownership checks: guest -> 401, wrong user -> 403.
    assert_eq!(
        WsClient::connect(addr, "/ws/room/alice?role=player", None)
            .err()
            .unwrap(),
        401
    );
    assert_eq!(
        WsClient::connect(addr, "/ws/room/alice?role=player", Some(&bob_cookie))
            .err()
            .unwrap(),
        403
    );

    // Connect 32 concurrent WebSocket clients: 2 players + 15 spectators + 15 lobby viewers.
    let mut alice_ws =
        WsClient::connect(addr, "/ws/room/alice?role=player", Some(&alice_cookie)).unwrap();
    let alice_welcome = alice_ws.recv_json();
    assert_eq!(alice_welcome["role"], "player");
    assert!(alice_welcome["snapshot"]["hud"]["seed"].is_number());

    let mut bob_ws =
        WsClient::connect(addr, "/ws/room/bob?role=player", Some(&bob_cookie)).unwrap();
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

    assert!(dir.join("saves/alice/campaign/autosave.json").exists());
    assert!(dir.join("saves/bob/tutorial/autosave.json").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join("saves/alice/campaign/autosave.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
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

    let (data, maps) = world_data();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = Arc::clone(&shutdown);
    let server_dir = dir.clone();

    let server = thread::spawn(move || {
        serve_lobby_on(
            listener,
            data,
            maps,
            &data_dir(),
            LobbyConfig {
                roots: StaticRoots::from_data_dir(&data_dir()),
                allowed_hosts: AllowedHosts::default(),
                languages: Languages::new(&data_dir(), None),
                locale: None,
                lobby_dir: server_dir,
                max_users: DEFAULT_MAX_USERS,
                motd: "Coalesce test".to_owned(),
                secure_cookie: false,
            },
            server_shutdown,
            ServerTimeouts::default(),
            Duration::from_secs(60),
            500,
        )
        .unwrap();
    });

    let (st, hdrs, _) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"burst","password":"password1"}"#),
    );
    assert_eq!(st, 200);
    let cookie = cookie_pair(&hdrs);
    let (st, _, _) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&cookie),
        Some(r#"{"mode":"campaign","seed":77,"fresh":false}"#),
    );
    assert_eq!(st, 200);

    let mut lobby_ws = WsClient::connect(addr, "/ws/lobby", None).unwrap();
    assert_eq!(lobby_ws.recv_json()["type"], "welcome");
    let mut player_ws =
        WsClient::connect(addr, "/ws/room/burst?role=player", Some(&cookie)).unwrap();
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
        let mode = if (9..=12).contains(&i) || (15..=16).contains(&i) {
            GameMode::CampaignHordes
        } else {
            GameMode::Campaign
        };
        let seed = 3000 + i as u64;
        let user_dir = saves_root.join(&user);
        let save_dir = user_dir.join(mode.id());

        let (mut session, manual_path, _, _) =
            create_or_load_session(data, maps, mode, Some(seed), true, &save_dir, Language::Ko)
                .expect("create session");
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
            "seeded {user} mode={} seed={seed} surface_monsters={surface_monsters} z={} zones={} start={start_pos:?} pantry={pantry_pos:?} winter=({winter_carried} carried, {winter_pantry} pantry) clock={clock:?} -> {}",
            mode.id(),
            restored.mission.world.elevation(),
            restored.mission.world.visited_zones().count(),
            manual_path.display()
        );
    }
}
