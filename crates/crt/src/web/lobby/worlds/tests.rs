//! Rooms with mods of their own, from the list in a browser to the saved game.

use std::{
    fs,
    net::SocketAddr,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use super::super::tests::{cookie_pair, http_req, start_lobby, temp_dir, WsClient};
use crate::{checkpoint, web::ServerTimeouts};

/// One signed-in browser.
struct Browser {
    addr: SocketAddr,
    user: &'static str,
    cookie: String,
}

impl Browser {
    fn enter(addr: SocketAddr, user: &'static str, how: &str) -> Self {
        let body = json!({"username": user, "password": "password1"}).to_string();
        let path = format!("/api/lobby/{how}");
        let (status, headers, _) = http_req(addr, "POST", &path, None, Some(&body));
        assert_eq!(status, 200);
        let cookie = cookie_pair(&headers);
        Self { addr, user, cookie }
    }

    fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let body = body.to_string();
        let (status, _, text) = http_req(self.addr, "POST", path, Some(&self.cookie), Some(&body));
        (status, serde_json::from_str(&text).unwrap())
    }

    fn get(&self, path: &str) -> (u16, Value) {
        let (status, _, text) = http_req(self.addr, "GET", path, Some(&self.cookie), None);
        (status, serde_json::from_str(&text).unwrap())
    }

    /// Ask for the mods until they are loaded, as the page does.
    fn load(&self, mods: &[&str]) -> String {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            let (status, answer) = self.post("/api/lobby/mods", &json!({ "mods": mods }));
            assert_eq!(answer["ok"], true, "{answer}");
            assert_eq!(answer["ready"], status == 200, "{status} {answer}");
            if status == 200 {
                return answer["key"].as_str().unwrap().to_owned();
            }
            assert!(Instant::now() < end, "{answer}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn professions(&self, key: &str) -> Vec<String> {
        let query = match key {
            "" => String::new(),
            key => format!("&mods={key}"),
        };
        let (status, catalog) = self.get(&format!("/api/creation?lang=en{query}"));
        assert_eq!(status, 200, "{catalog}");
        let rows = catalog["professions"].as_array().unwrap();
        rows.iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn socket(&self, save: &Value) -> (WsClient, Value) {
        let save = save["save_id"].as_str().unwrap();
        let path = format!("/ws/room/{}?role=player&save_id={save}", self.user);
        let mut ws = WsClient::connect(self.addr, &path, Some(&self.cookie)).unwrap();
        let welcome = ws.recv_json();
        assert_eq!(welcome["role"], "player");
        (ws, welcome)
    }

    fn command(ws: &mut WsClient, command: Value, reply: &str) {
        ws.send_text(&json!({"type": "command", "command": command}).to_string());
        assert_eq!(ws.recv_json()["reply"], reply);
    }

    /// The saves once the room is closed.
    fn saves(&self) -> Value {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let (_, mut status) = self.get("/api/lobby/status");
            if status["active_room"].is_null() {
                return status["saves"].take();
            }
            assert!(Instant::now() < end, "the room did not close");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Two players start with different mods on one server. Each must create a
/// character from the data of the own list, play beside the other, and find the
/// same mods again after the server was started anew. Take two mods that bring
/// professions, play a turn in both rooms, and resume one save. Its label is
/// deleted before, as in a save of an older release.
#[test]
fn rooms_with_different_mods_run_side_by_side_and_open_after_a_restart() {
    let dir = temp_dir("mods");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lee = Browser::enter(addr, "lee", "register");
    let kim = Browser::enter(addr, "kim", "register");
    let angel = "mma_battle_angel".to_owned();
    let sniper = "mil_sniper".to_owned();
    let keys = [lee.load(&["bn", "MMA"]), kim.load(&["bn", "fuji_mpp"])];
    assert_ne!(keys[0], keys[1]);
    assert_eq!(lee.load(&["bn"]), "0000000000000000");
    assert!(lee.professions(&keys[0]).contains(&angel));
    assert!(!lee.professions(&keys[1]).contains(&angel));
    assert!(kim.professions(&keys[1]).contains(&sniper));
    let plain = lee.professions("");
    assert!(!plain.contains(&angel) && !plain.contains(&sniper));

    let draft = json!({"seed": "42", "character": {"name": "A", "profession": angel}});
    let new = |mods: Value, draft: &Value| {
        let mut body = json!({"action": "new", "draft": draft});
        if !mods.is_null() {
            body["world"] = json!({ "mods": mods });
        }
        body
    };
    let play = "/api/lobby/play";
    let refused = lee.post(play, &new(Value::Null, &draft));
    assert_eq!(refused.1["error"], "invalid_character");
    let first = lee.post(play, &new(json!(["bn", "MMA"]), &draft));
    assert_eq!(first.0, 200, "{first:?}");
    let draft = json!({"seed": "42", "character": {"name": "B"}});
    let second = kim.post(play, &new(json!(["bn", "exotic_ammo", "fuji_mpp"]), &draft));
    assert_eq!(second.0, 200, "{second:?}");

    let (mut a, welcome) = lee.socket(&first.1);
    assert_eq!(welcome["mods"], json!(["bn", "MMA"]));
    let (mut b, welcome) = kim.socket(&second.1);
    assert_eq!(welcome["mods"], json!(["bn", "exotic_ammo", "fuji_mpp"]));
    let mut guest = WsClient::connect(addr, "/ws/room/lee?role=watch", None).unwrap();
    assert_eq!(guest.recv_json()["mods"], json!(["bn", "MMA"]));
    for ws in [&mut a, &mut b] {
        Browser::command(ws, json!({"cmd": "key", "key": "."}), "done");
    }
    for ws in [&mut b, &mut a] {
        Browser::command(ws, json!({"cmd": "save_quit"}), "quit");
    }
    let saves = lee.saves();
    assert_eq!(saves[0]["world"], json!({"mods": 1}));
    kim.saves();
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();

    let label = dir
        .join("saves/lee")
        .join(first.1["save_id"].as_str().unwrap())
        .join("world.json");
    fs::remove_file(&label).unwrap();
    // The next release changes a file of the data. A game with mods has to go
    // on with it like one without them.
    let path = label.with_file_name("character.json");
    let text = fs::read_to_string(&path).unwrap();
    let saved: Value = serde_json::from_str(&text).unwrap();
    let hash = saved["game"]["compatibility"]["mods"]["hash"]
        .as_u64()
        .unwrap();
    let text = text.replace(&hash.to_string(), &(hash ^ 1).to_string());
    fs::write(&path, checkpoint::forged(&text).unwrap()).unwrap();
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lee = Browser::enter(addr, "lee", "login");
    let saves = lee.saves();
    assert!(saves[0]["world"].is_null(), "{saves}");
    let resume = json!({"action": "resume", "save_id": saves[0]["save_id"]});
    let resumed = lee.post(play, &resume);
    assert_eq!(resumed.0, 200, "{resumed:?}");
    let (mut ws, welcome) = lee.socket(&resumed.1);
    assert_eq!(welcome["mods"], json!(["bn", "MMA"]));
    Browser::command(&mut ws, json!({"cmd": "save_quit"}), "quit");
    assert_eq!(lee.saves()[0]["world"], json!({"mods": 1}));
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// A browser can send anything in the place of a list. The server must refuse
/// it with a code that the page can explain, must not load or open anything
/// for it, and must go on. Send paths, wrong types, unknown and repeated ids,
/// too many of them, mods that exclude each other and forged addresses.
#[test]
fn hostile_lists_of_mods_are_refused() {
    let dir = temp_dir("hostile-mods");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lee = Browser::enter(addr, "lee", "register");
    let many: Vec<_> = (0..300).map(|n| format!("m{n}")).collect();
    let lists = [
        (json!(["bn", "../../etc"]), 400, "mods_invalid"),
        (json!(["bn", "/etc/passwd"]), 400, "mods_invalid"),
        (json!(["bn", "--mods"]), 400, "mods_invalid"),
        (json!(["bn", "a\0b"]), 400, "mods_invalid"),
        (json!(["bn", ""]), 400, "mods_invalid"),
        (json!(["bn", "MMA", "MMA"]), 400, "mods_invalid"),
        (json!(many), 400, "mods_invalid"),
        (json!(["bn", "unheard_of"]), 400, "mods_missing"),
        (json!(["bn", "gunchair"]), 400, "mods_obsolete"),
        (json!(["bn", "speedydex"]), 400, "mods_scripts"),
        (
            json!(["bn", "no_vehicle_colors", "vehicle_color_expansion"]),
            400,
            "mods_conflict",
        ),
    ];
    let draft = json!({"seed": "42", "character": {"name": "A"}});
    for (mods, status, error) in lists {
        for (path, body) in [
            ("/api/lobby/mods", json!({ "mods": mods })),
            (
                "/api/lobby/play",
                json!({"action": "new", "world": {"mods": mods}, "draft": draft}),
            ),
        ] {
            let answer = lee.post(path, &body);
            assert_eq!((answer.0, &answer.1["error"]), (status, &json!(error)));
        }
    }
    for body in [
        json!({}),
        json!({"mods": "bn"}),
        json!({"mods": [1]}),
        json!({"mods": {"bn": true}}),
        json!({"mods": ["bn"], "path": "/etc"}),
        json!(["bn"]),
    ] {
        assert_eq!(lee.post("/api/lobby/mods", &body).0, 400, "{body}");
    }
    let other = json!({"mods": ["bn"], "expected_user": "kim"});
    assert_eq!(
        lee.post("/api/lobby/mods", &other).1["error"],
        "account_changed"
    );
    let body = json!({"mods": ["bn", "MMA"]}).to_string();
    let guest = http_req(addr, "POST", "/api/lobby/mods", None, Some(&body));
    assert_eq!(guest.0, 401);
    for key in [
        "0123456789abcdef",
        "..%2f..%2fetc",
        "",
        "0000000000000000&x=1",
    ] {
        let answer = lee.get(&format!("/api/creation?lang=en&mods={key}"));
        assert_eq!(answer.1["error"], "mods_unloaded", "{key}");
    }
    assert_eq!(lee.saves(), json!([]));
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// A player chooses the name and the options of a world. They must decide what
/// the character can choose, reach the game and its save, and come back after
/// a restart, while the world of the operator stays as it was. Ask for a world
/// without cities, whose scenarios are fewer, and name it.
#[test]
fn a_world_keeps_its_name_and_options() {
    let dir = temp_dir("options");
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lee = Browser::enter(addr, "lee", "register");
    let (_, offers) = lee.get("/api/lobby/mods");
    let options = offers["options"].as_array().unwrap();
    assert!(options.iter().any(|option| option["id"] == "CITY_SIZE"));
    let mods = offers["mods"].as_array().unwrap();
    let find = |id: &str| mods.iter().find(|entry| entry["id"] == id).unwrap();
    assert!(find("speedydex")["blocked"]["en"].is_string());
    assert!(find("civilians")["blocked"].is_null() && find("civilians")["lacks"]["ko"].is_string());
    assert!(find("bn")["blocked"].is_null());
    let named = |lang| lee.get(&format!("/api/lobby/world-name?lang={lang}")).1;
    assert!(!named("ko")["name"].as_str().unwrap().is_ascii());
    assert!(!named("en")["name"].as_str().unwrap().is_empty());
    assert_eq!(named("../x")["error"], "invalid_language");

    let scenarios = |query: &str| {
        let (status, catalog) = lee.get(&format!("/api/creation?lang=en{query}"));
        assert_eq!(status, 200, "{query}");
        catalog["scenarios"].as_array().unwrap().clone()
    };
    let all = scenarios("");
    let wild = scenarios("&rules=c");
    assert!(wild.len() < all.len());
    assert_eq!(scenarios(""), all);
    for rules in ["x", "cc", "ac", "cmna", "c&x=1"] {
        let answer = lee.get(&format!("/api/creation?lang=en&rules={rules}"));
        assert_eq!(answer.0, 409, "{rules}");
    }

    let open = |row: &&Value| {
        let jobs = row["professions"].as_array().unwrap();
        jobs.contains(&json!("unemployed"))
    };
    let scenario = &wild.iter().find(open).unwrap()["id"];
    let character = json!({"name": "A", "scenario": scenario, "profession": "unemployed"});
    let draft = json!({"seed": "42", "character": character});
    // The options also decide on the day that the page announces.
    let first_day = |options: Value| {
        let mut body = draft.clone();
        body["options"] = options;
        lee.post("/api/creation/preview?lang=en&rules=c", &body)
    };
    let usual = first_day(json!({}));
    let later = first_day(json!({"CITY_SIZE": 0, "SPAWN_DELAY": 5, "INITIAL_TIME": 20}));
    assert_eq!((usual.0, later.0), (200, 200), "{later:?}");
    assert_ne!(usual.1["start"], later.1["start"]);
    assert!(
        later.1["start"].as_str().unwrap().contains("20:00"),
        "{later:?}"
    );
    assert_eq!(first_day(json!({"INITIAL_TIME": 99})).0, 400);
    assert_eq!(first_day(json!({"NO_SUCH": 1})).0, 400);

    let start = |world: Value| {
        let body = json!({"action": "new", "world": world, "draft": draft});
        lee.post("/api/lobby/play", &body)
    };
    for world in [
        json!({"name": "save"}),
        json!({"name": "a\u{202e}b"}),
        json!({"name": "a".repeat(33)}),
        json!({"options": {"CITY_SIZE": 17}}),
        json!({"options": {"CITY_SIZE": "8"}}),
        json!({"options": {"SOUND_ENABLED": true}}),
    ] {
        let answer = start(world.clone());
        assert_eq!(answer.1["error"], "world_invalid", "{world}");
        assert!(answer.1["text"]["ko"].is_string());
    }
    let world = json!({"name": "새 터전", "options": {"CITY_SIZE": 0, "ITEM_SPAWNRATE": 0.5}});
    let begun = start(world.clone());
    assert_eq!(begun.0, 200, "{begun:?}");
    let (mut ws, _) = lee.socket(&begun.1);
    Browser::command(&mut ws, json!({"cmd": "save_quit"}), "quit");
    let saves = lee.saves();
    assert_eq!(saves[0]["world"], json!({"name": "새 터전", "mods": 0}));
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();

    let save = begun.1["save_id"].as_str().unwrap();
    let path = dir.join("saves/lee").join(save).join("character.json");
    let saved = checkpoint::load(&path).unwrap();
    assert_eq!(json!(saved.world), world);
    let (addr, shutdown, server) = start_lobby(&dir, "", ServerTimeouts::default());
    let lee = Browser::enter(addr, "lee", "login");
    let resume = json!({"action": "resume", "save_id": save});
    let resumed = lee.post("/api/lobby/play", &resume);
    assert_eq!(resumed.0, 200, "{resumed:?}");
    let (mut ws, _) = lee.socket(&resumed.1);
    Browser::command(&mut ws, json!({"cmd": "save_quit"}), "quit");
    lee.saves();
    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}
