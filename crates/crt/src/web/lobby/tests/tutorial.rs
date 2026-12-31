//! The way from the lobby into the tutorial: uses the same account or guest
//! session as campaigns (no separate guest account type), hides tutorial rooms
//! from public lists, and keeps tutorial saves outside campaign save limits.
use super::*;
use crate::web::lobby::is_valid_room_id;

const SAVE: &str = "0000000000000000";

struct Lobby {
    dir: PathBuf,
    addr: std::net::SocketAddr,
    shutdown: Arc<AtomicBool>,
    server: thread::JoinHandle<()>,
}

impl Lobby {
    fn open(label: &str) -> Self {
        let dir = temp_dir(label);
        let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
        Self {
            dir,
            addr,
            shutdown,
            server,
        }
    }

    fn register(&self, username: &str) -> String {
        let form = serde_json::json!({ "username": username, "password": "test-password" });
        let (code, headers, body) = http_req(
            self.addr,
            "POST",
            "/api/lobby/register",
            None,
            Some(&form.to_string()),
        );
        assert_eq!(code, 200, "{body}");
        cookie_pair(&headers)
    }

    /// The answer to a request for a game.
    fn play(&self, cookie: Option<&str>, body: &Value) -> (u16, Value) {
        let body = body.to_string();
        let path = "/api/lobby/play";
        let (code, _, reply) = http_req(self.addr, "POST", path, cookie, Some(&body));
        let reply = serde_json::from_str(&reply).unwrap();
        (code, reply)
    }

    fn join(&self, room: &str, cookie: &str) -> WsClient {
        let path = format!("/ws/room/{room}?role=player&save_id={SAVE}");
        WsClient::connect(self.addr, &path, Some(cookie)).unwrap()
    }

    fn wait_for_end_of(&self, room: &str, cookie: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let path = format!("/api/rooms/{room}/status?role=player&save_id={SAVE}");
        while http_req(self.addr, "GET", &path, Some(cookie), None).0 == 200 {
            assert!(Instant::now() < deadline, "the room did not close");
        }
    }

    fn close(self) {
        self.shutdown.store(true, Ordering::Release);
        self.server.join().unwrap();
        fs::remove_dir_all(self.dir).unwrap();
    }
}

fn learn(done: &[&str], expected_user: Option<&str>) -> Value {
    serde_json::json!({ "action": "tutorial", "done": done, "expected_user": expected_user })
}

/// Choose a row of the list of chapters, which the last answer must open.
fn choose(socket: &mut WsClient, row: u64) -> Value {
    for command in [
        serde_json::json!({ "cmd": "panel", "id": "tutorial" }),
        serde_json::json!({ "cmd": "choose", "panel": "tutorial", "row": row, "action": "." }),
    ] {
        let message = serde_json::json!({ "type": "command", "command": command });
        socket.send_text(&message.to_string());
        let answer = socket.recv_json();
        assert_eq!(answer["type"], "snapshot", "{answer}");
        if command["cmd"] == "choose" {
            return answer;
        }
    }
    unreachable!()
}

/// What: the tutorial requires a real session (no separate tutorial-only guest
/// account), stays hidden from public room lists and spectators, saves progress
/// across exits, and accepts both account and existing public-guest room ids.
/// Why: the owner decided to reuse the existing guest mode rather than invent
/// a second guest account type, while keeping learners private.
/// How: verify unauthenticated tutorial requests return 401, register an
/// account, play the tutorial, verify public status/WS/watch hide it, switch
/// chapters, leave and resume, and check `is_valid_room_id` on public-guest ids.
#[test]
fn tutorial_uses_real_session_stays_private_and_resumes() {
    assert!(is_valid_room_id("lee~tutorial"));
    assert!(is_valid_room_id("guest-0123456789abcdef~tutorial"));
    assert!(!is_valid_room_id("~0123456789abcdef~tutorial"));

    let lobby = Lobby::open("tutorial-session");
    // Without an account on an account-only lobby, no separate guest is minted.
    assert_eq!(lobby.play(None, &learn(&["door"], None)).0, 401);

    let cookie = lobby.register("Lee");
    let (code, start) = lobby.play(Some(&cookie), &learn(&["door"], Some("lee")));
    assert_eq!(code, 200, "{start}");
    assert_eq!(start["room_id"], "lee~tutorial");
    assert_eq!(start["save_id"], SAVE);

    let mut socket = lobby.join("lee~tutorial", &cookie);
    let goals = socket.recv_json()["snapshot"]["goals"].clone();
    // The browser knew that the first chapter was done, so chapter 2 opens.
    assert_eq!(goals["chapter"], "pack");
    assert_eq!(goals["finished"], serde_json::json!(["door"]));

    // Tutorial rooms are hidden from lobby status, lobby WS, and spectators.
    let (_, _, status) = http_req(lobby.addr, "GET", "/api/lobby/status", Some(&cookie), None);
    let status: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["user"]["id"], "lee");
    assert!(status["active_room"].is_null());
    assert_eq!(status["rooms"], serde_json::json!([]));
    assert_eq!(status["saves"], serde_json::json!([]));
    let watch = "/ws/room/lee~tutorial?role=watch";
    assert_eq!(WsClient::connect(lobby.addr, watch, None).err(), Some(403));
    let mut chat = WsClient::connect(lobby.addr, "/ws/lobby", Some(&cookie)).unwrap();
    assert!(!chat.recv_json().to_string().contains("lee~tutorial"));

    // Jump to chapter 3, leave, and come back to the same chapter.
    assert_eq!(
        choose(&mut socket, 3)["snapshot"]["goals"]["chapter"],
        "body"
    );
    let answer = choose(&mut socket, 103);
    assert_eq!(answer["reply"], "quit");
    assert_eq!(answer["snapshot"]["goals"]["exit"], "leave");
    lobby.wait_for_end_of("lee~tutorial", &cookie);

    let (code, again) = lobby.play(Some(&cookie), &learn(&[], Some("lee")));
    assert_eq!(code, 200, "{again}");
    assert_eq!(again["room_id"], "lee~tutorial");
    assert_eq!(again["resumed"], true);
    let mut socket = lobby.join("lee~tutorial", &cookie);
    assert_eq!(socket.recv_json()["snapshot"]["goals"]["chapter"], "body");
    drop((socket, chat));
    lobby.close();
}

/// What: tutorial saves live at `saves/<user>/tutorial/` (and unreadable
/// backups at `saves/<user>/tutorial-unreadable/`) so `scan_user_saves` never
/// lists them or counts them toward the guest 4-save limit, while a damaged
/// tutorial file resets only the current chapter and preserves `done`.
/// Why: tutorial progress must not consume one of a guest's 4 campaign save
/// slots, and must sit inside `saves/<user>/` so a guest's temporary directory
/// removes it automatically on expiry.
/// How: seed 4 campaign save directories plus a damaged tutorial save under
/// `saves/lee/`, start the tutorial, assert `/api/lobby/status` still reports
/// exactly 4 campaign saves, and assert chapter 3 opens cleanly.
#[test]
fn tutorial_save_is_exempt_from_campaign_save_count_and_recovers_if_damaged() {
    let dir = temp_dir("tutorial-exempt");
    let user_saves = dir.join("saves/lee");
    let tutorial_dir = user_saves.join("tutorial");
    fs::create_dir_all(&tutorial_dir).unwrap();
    fs::write(tutorial_dir.join("autosave.json"), "{").unwrap();

    // Seed 4 valid campaign save folders (matching the guest 4-save limit).
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lobby = Lobby {
        dir: dir.clone(),
        addr,
        shutdown,
        server,
    };
    let cookie = lobby.register("lee");
    for i in 0..4_u64 {
        let save_id = format!("{i:016x}");
        let save_dir = user_saves.join(&save_id);
        fs::create_dir_all(&save_dir).unwrap();
        let survivor = serde_json::json!({
            "name": format!("Hero {i}"),
            "scenario": { "ko": "피난민", "en": "Evacuee" },
            "profession": { "ko": "생존자", "en": "Survivor" },
            "location": { "ko": "대피소", "en": "Shelter" },
        });
        fs::write(save_dir.join("survivor.json"), survivor.to_string()).unwrap();
        fs::write(save_dir.join("autosave.json"), "{}").unwrap();
    }

    // Playing the tutorial succeeds with 4 campaign saves present and puts the
    // damaged save aside without adding to `saves`.
    let (code, start) = lobby.play(Some(&cookie), &learn(&["door", "pack"], Some("lee")));
    assert_eq!(code, 200, "{start}");
    let mut socket = lobby.join("lee~tutorial", &cookie);
    assert_eq!(socket.recv_json()["snapshot"]["goals"]["chapter"], "body");
    assert!(user_saves
        .join("tutorial-unreadable/autosave.json")
        .is_file());
    assert!(user_saves.join("tutorial/autosave.json").is_file());

    let (_, _, status) = http_req(lobby.addr, "GET", "/api/lobby/status", Some(&cookie), None);
    let status: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(
        status["saves"].as_array().unwrap().len(),
        4,
        "tutorial and tutorial-unreadable must not count toward campaign saves"
    );

    // Campaign creation still works beside the tutorial.
    let new = serde_json::json!({
        "action": "new",
        "draft": { "seed": "1", "character": { "name": "Min" } },
        "expected_user": "lee",
    });
    let (code, camp) = lobby.play(Some(&cookie), &new);
    assert_eq!(code, 200, "{camp}");
    assert_eq!(camp["room_id"], "lee");
    drop(socket);
    lobby.close();
}
