//! Tests for `robot-social` (`gates::ROBOT_SOCIAL`), driven by waited turns:
//! - `PARROT` and `PARROT_AT_DANGER` say lines from `speech` data with sound.
//! - `PARROT_AT_DANGER` speaks only when the monster sees its enemy.
//! - `PHOTOGRAPH` checks police identity badges, calls a police robot and is
//!   done for good.
//! - Pre-wave (`0.209.0`) worlds keep these attacks silent.

use crt_core::{
    Action, BnSave, Calendar, Catalog, Direction, MapSpec, Point, Survivor, TimedEventKind, Wave,
    World, WorldNews,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let monster = |id: &str, flags: &[&str], attack: &str| {
            json!({"type":"MONSTER","id":id,"hp":40,"speed":100,"aggression":100,"morale":100,
                "melee_dice":1,"melee_dice_sides":1,"flags":flags,
                "vision_day":20,"special_attacks":[[attack,0]]})
        };
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_mud","name":"mud","move_cost":3,"symbol":"m",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "flags":["NOITEM"]},
                monster("parrot_bot", &["IMMOBILE"], "PARROT"),
                monster("guard_bot", &["IMMOBILE", "SEES"], "PARROT_AT_DANGER"),
                monster("eyebot", &["IMMOBILE", "POLICE_EYEBOT", "SEES"], "PHOTOGRAPH"),
                {"type":"MONSTER","id":"wail_bot","hp":40,"speed":100,"aggression":100,"morale":100,
                    "melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
                    "vision_day":20,"special_attacks":[["SHRIEK_ALERT",30],["PARROT",0]]},
                {"type":"speech","speaker":"parrot_bot","sound":"\"Papaya!\"","volume":80},
                {"type":"speech","speaker":"guard_bot","sound":"\"Halt!\"","volume":80},
                {"type":"speech","speaker":"wail_bot","sound":"\"Help!\"","volume":80}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn yard(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { ".": "t_dirt", "#": "t_wall", "m": "t_mud" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.seed_combat(42);
    w
}

const OPEN_ROWS: [&str; 3] = ["...........", "...........", "..........."];

/// Wait turns until a notice carries `text`.
fn waits_for(w: &mut World<'static>, text: &str) -> bool {
    (0..400).any(|_| {
        w.apply(Action::Wait);
        w.attack_notices()
            .any(|n| n.line.is_some_and(|l| l.en.contains(text)))
    })
}

/// `PARROT` says its line, which is as loud as its data says, without sight of
/// the survivor; `PARROT_AT_DANGER` stays silent behind a wall.
#[test]
fn a_parrot_talks_on_its_own_and_the_guard_only_in_sight() {
    let rows = ["...........", "....#......", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 6, y: 1 }, "guard_bot").unwrap();
    assert!(!waits_for(&mut w, "Halt!"));

    w.spawn_monster(Point { x: 6, y: 0 }, "parrot_bot").unwrap();
    assert!(waits_for(&mut w, "Papaya!"));
    assert!(w.sound_at(Point { x: 6, y: 0 }) >= 80);

    let mut open = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
    open.spawn_monster(Point { x: 6, y: 1 }, "guard_bot")
        .unwrap();
    assert!(waits_for(&mut open, "Halt!"));
}

/// Talk is tried once in each turn, also when the survivor's steps do not end
/// on whole turns: steps of 125 moves into and out of mud bring about one line
/// in twenty turns, not one in fifty.
#[test]
fn a_parrot_talks_while_actions_are_longer_than_a_turn() {
    let rows = ["...........", "...m.......", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();
    let start = w.elapsed_moves();
    let talks = (0..2000)
        .filter(|step| {
            let way = [Direction::East, Direction::West][step % 2];
            w.apply(Action::Step(way));
            w.attack_notices().count() > 0
        })
        .count() as u64;
    let turns = (w.elapsed_moves() - start) / 100;
    assert_eq!(turns, 2500);
    assert!(talks > turns / 30, "{talks}");
}

/// A police eyebot within six squares photographs the survivor once: a police
/// robot is called and the eyebot does not try again.
#[test]
fn an_eyebot_photographs_once_and_calls_the_police() {
    let start = |x: u16| {
        let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
        w.spawn_monster(Point { x, y: 1 }, "eyebot").unwrap();
        w
    };
    let mut far = start(10);
    assert!(!waits_for(&mut far, "takes your picture"));
    assert!(!far.event_queued(TimedEventKind::RobotAttack));

    let mut w = start(6);
    let mut resumed = start(6);
    assert!(waits_for(&mut w, "takes your picture"));
    assert!(w.event_queued(TimedEventKind::RobotAttack));
    // The eyebot stays done in a resumed game.
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(resumed.event_queued(TimedEventKind::RobotAttack));
    assert!(!waits_for(&mut resumed, "takes your picture"));
}

/// Pre-wave (`0.209.0`) worlds keep `PARROT` and `PHOTOGRAPH` silent.
#[test]
fn older_wave_keeps_robot_social_disabled() {
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, older);
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();
    w.spawn_monster(Point { x: 5, y: 1 }, "eyebot").unwrap();
    for _ in 0..200 {
        w.apply(Action::Wait);
        assert_eq!(w.attack_notices().count(), 0);
    }
    assert!(!w.event_queued(TimedEventKind::RobotAttack));
}

/// What: a monster with `SHRIEK_ALERT` and `PARROT` wails (`WorldNews::Wail`
/// at volume 120) while shrieking instead of speaking its speech line; pre-wave
/// `0.209.0` stays silent. Why: matches BN `mattack::parrot` shriek branch.
/// How: spawn `wail_bot` in open sight with advanced tactics enabled and wait.
#[test]
fn shrieking_parrot_wails_instead_of_speaking() {
    let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.enable_advanced_tactics().unwrap();
    w.spawn_monster(Point { x: 6, y: 1 }, "wail_bot").unwrap();
    let mut wail_sound = None;
    for _ in 0..60 {
        let pos_before = w.monsters()[0].position;
        w.apply(Action::Wait);
        if w.take_news().into_iter().any(|n| n == WorldNews::Wail) {
            wail_sound = Some(
                w.sound_at(pos_before)
                    .max(w.sound_at(w.monsters()[0].position)),
            );
            break;
        }
    }
    assert!(
        wail_sound.is_some_and(|s| s >= 120),
        "wail_sound={wail_sound:?} pos={:?} ready={:?}",
        w.monsters()[0].position,
        w.monsters()[0].special_ready_at(crt_core::SpecialAttack::ShriekAlert)
    );

    let mut old = yard(
        &OPEN_ROWS,
        Point { x: 2, y: 1 },
        Wave::of_release("0.209.0").unwrap(),
    );
    old.enable_advanced_tactics().unwrap();
    old.spawn_monster(Point { x: 6, y: 1 }, "wail_bot").unwrap();
    let old_wailed = (0..60).any(|_| {
        old.apply(Action::Wait);
        old.take_news().into_iter().any(|n| n == WorldNews::Wail)
    });
    assert!(!old_wailed);
}

#[path = "common/older.rs"]
mod older;

/// What: a friendly eyebot marks hostile monsters within 25 squares so a
/// survivor with `DRONE_CAM` sees them through a wall, persists the mark across
/// snapshot/restore, and keeps them hidden without `DRONE_CAM` or on `0.209.0`.
/// Why: matches BN `mattack::photograph` friendly branch and `Character::sees`.
/// How: deploy `bot_eyebot` with electronics 2 beside a wall hiding a zombie,
/// grant `rm13_armor_on` (`DRONE_CAM`), snapshot/restore, and check `can_see_monster`.
#[test]
fn friendly_eyebot_marks_targets_for_drone_cam() {
    static FULL: OnceLock<Catalog> = OnceLock::new();
    let data = FULL.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    });
    struct TempSave(PathBuf);
    impl Drop for TempSave {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let build = |tag: &str, wave: Wave, with_cam: bool| {
        let dir = std::env::temp_dir().join(format!(
            "crt-robot-speech-eyebot-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
        let guard = TempSave(dir);
        let mut terrain = vec!["t_floor"; 144];
        // Surround player at local (1, 1) with walls except (1, 0) to force eyebot placement there,
        // and extend a wall along y=1 so the zombie at (8, 0) is hidden from (1, 1) but visible from (1, 0).
        for &(x, y) in &[
            (0usize, 0usize),
            (0, 1),
            (0, 2),
            (1, 2),
            (2, 2),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (6, 1),
            (7, 1),
            (8, 1),
            (9, 1),
            (10, 1),
            (11, 1),
        ] {
            terrain[y * 12 + x] = "t_wall";
        }
        let worn = vec![json!({"typeid": "backpack"})];
        let mut inv = vec![json!({"typeid": "bot_eyebot"})];
        if with_cam {
            inv.push(json!({"typeid": "rm13_armor_on", "charges": 10}));
        }
        let write = |name: &str, row: serde_json::Value| {
            fs::write(guard.0.join(name), format!("# version 30\n{row}")).unwrap();
        };
        write(
            "test.sav",
            json!({"turn": 123, "player": {
                "id": 1, "name": "Explorer", "abs_pos": [-11, -11, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "stamina": 8000, "skills": {"electronics": {"level": 2}, "computer": {"level": 2}},
                "worn": worn,
                "inv": inv
            }, "active_monsters": [
                {"typeid": "mon_zombie", "pos_abs": [-4, -12, 0], "hp": 41}
            ]}),
        );
        write("master.gsav", json!({"active_missions": []}));
        write(
            "o.-1.-1",
            json!({"layers": vec![json!([["field", 32400]]); 21], "npcs": []}),
        );
        fs::write(
            guard.0.join("maps/-1.-1.0/-1.-1.0.map"),
            json!([{"version": 30, "coordinates": [-1, -1, 0], "terrain": terrain}]).to_string(),
        )
        .unwrap();
        let mut save = BnSave::load_world(&guard.0.join("test.sav"), data).unwrap();
        if wave != Wave::CURRENT {
            let mut raw = serde_json::to_value(&save).unwrap();
            older::rewind(&mut raw, "0.209.0");
            save = serde_json::from_value(raw).unwrap();
        }
        let mut w = save.build_nearby(data).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(save.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        save.populate_nearby(&mut w).unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
        w.enable_animal_care().unwrap();
        w.enable_native_rescue_dogs().unwrap();
        w.enable_native_animal_followers().unwrap();
        w.enable_native_pet_leashes().unwrap();
        save.apply_combat_conditions(&mut w).unwrap();
        w.enable_mounted_travel().unwrap();
        w.enable_native_mount_fear().unwrap();
        w.enable_native_pet_orders().unwrap();
        w.enable_native_pet_bags().unwrap();
        w.enable_native_pet_storage().unwrap();
        w.enable_native_pet_stairs().unwrap();
        w.enable_native_mount_stairs().unwrap();
        w.enable_native_pet_stash().unwrap();
        w.enable_native_pet_stash_activity().unwrap();
        w.enable_native_mounted_combat().unwrap();
        if !w.ranged_enabled() {
            w.enable_ranged().unwrap();
        }
        w.enable_native_pet_push().unwrap();
        w.enable_native_companions().unwrap();
        w.enable_native_companion_actions().unwrap();
        w.enable_native_robot_controls().unwrap();
        w.enable_native_robot_items().unwrap();
        if with_cam {
            let armor = w
                .instances()
                .find(|it| w.item_id(it.kind) == "rm13_armor_on")
                .expect("rm13_armor_on")
                .id;
            if w.instance(armor).unwrap().position.is_some() {
                let picked = w.apply(Action::Pickup(armor));
                assert!(
                    matches!(picked, crt_core::Outcome::PickedUp(_)),
                    "expected PickedUp, got {picked:?}"
                );
            }
            assert!(w.instance(armor).unwrap().position.is_none());
        }
        w
    };
    let find_item = |w: &World<'_>, id: &str| {
        w.instances()
            .find(|it| w.item_id(it.kind) == id)
            .expect(id)
            .id
    };
    let mut w = build("nocam", Wave::CURRENT, false);
    let bot = find_item(&w, "bot_eyebot");
    let deployed = w.deploy_robot(bot, None).unwrap().expect("deployed");
    assert!(deployed.friendly);
    assert_eq!(
        deployed.position,
        Point {
            x: w.player().x,
            y: w.player().y - 1,
        }
    );
    let zombie_at = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap()
        .position;
    assert!(!w.can_see(zombie_at), "wall blocks direct sight");
    let scanned = |w: &World<'_>| {
        w.attack_notices()
            .any(|n| n.line.is_some_and(|l| l.en.contains("scans")))
    };
    let marked = scanned(&w)
        || (0..35).any(|_| {
            w.apply(Action::Wait);
            scanned(&w)
        });
    assert!(
        marked,
        "pos={:?} zombie={zombie_at:?}",
        w.monsters()
            .iter()
            .map(|m| (m.kind.id(), m.position))
            .collect::<Vec<_>>()
    );
    let zombie = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert!(!w.can_see_monster(zombie), "hidden without DRONE_CAM");

    let mut cam = build("cam", Wave::CURRENT, true);
    let cam_bot = find_item(&cam, "bot_eyebot");
    cam.deploy_robot(cam_bot, None).unwrap().expect("deployed");
    let cam_marked = scanned(&cam)
        || (0..35).any(|_| {
            cam.apply(Action::Wait);
            scanned(&cam)
        });
    assert!(cam_marked);
    let cam_zombie = cam
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    let cam_sees = cam.can_see_monster(cam_zombie);
    let cam_items: Vec<_> = cam
        .instances()
        .map(|i| {
            (
                cam.item_id(i.kind),
                i.position,
                cam.item_definition(i.kind)
                    .is_some_and(|d| d.flags.contains("DRONE_CAM")),
            )
        })
        .collect();
    let snap = cam.snapshot().unwrap();
    let snap_actors = serde_json::to_value(&snap).unwrap()["zones"][0]["monsters"].clone();
    assert!(
        cam_sees,
        "cam must see marked zombie before restore: items={cam_items:?} t={} monsters={snap_actors}",
        cam.elapsed_moves()
    );
    let mut restored = build("restored", Wave::CURRENT, true);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let restored_zombie = restored
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert!(
        restored.can_see_monster(restored_zombie),
        "visible through wall with DRONE_CAM after restore: t={} monsters={snap_actors}",
        restored.elapsed_moves()
    );

    let mut old = build("old", Wave::of_release("0.209.0").unwrap(), true);
    let old_bot = find_item(&old, "bot_eyebot");
    old.deploy_robot(old_bot, None).unwrap();
    for _ in 0..10 {
        old.apply(Action::Wait);
        let z = old
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie")
            .unwrap();
        assert!(!old.can_see_monster(z));
    }
}

/// What: restoring a snapshot with tampered `marked_until` (either beyond
/// `now + 30s` or on `0.209.0`) is rejected. Why: prevents permanent wallhack
/// snapshots or pre-wave state leaks. How: mark a zombie in a plain world,
/// tamper `marked_until` in the serialized JSON, and assert `restore_snapshot`
/// returns `Err`.
#[test]
fn marked_until_restore_rejects_tamper_and_pre_wave() {
    let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 5, y: 1 }, "parrot_bot").unwrap();
    let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    raw["zones"][0]["monsters"][0]["timers"] = json!({
        "ready": {},
        "holding_until": 0,
        "marked_until": 999_999_999u64
    });
    let too_far = serde_json::from_value(raw.clone()).unwrap();
    let mut fresh = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
    fresh
        .spawn_monster(Point { x: 5, y: 1 }, "parrot_bot")
        .unwrap();
    assert!(fresh
        .restore_snapshot(&too_far, |_| unreachable!())
        .is_err());

    raw["zones"][0]["monsters"][0]["timers"]["marked_until"] = json!(1500u64);
    let mut old_raw = raw;
    older::rewind(&mut old_raw, "0.209.0");
    let old_snap = serde_json::from_value(old_raw).unwrap();
    let mut old_world = yard(
        &OPEN_ROWS,
        Point { x: 2, y: 1 },
        Wave::of_release("0.209.0").unwrap(),
    );
    old_world
        .spawn_monster(Point { x: 5, y: 1 }, "parrot_bot")
        .unwrap();
    assert!(old_world
        .restore_snapshot(&old_snap, |_| unreachable!())
        .is_err());
}

/// What: an `ACTIVE`-conditioned `DRONE_CAM` bionic grants marked vision only
/// while switched on, whereas passive `bio_infolink` grants it without
/// activation. Why: matches BN `bio_enchantments` condition gating. How: build
/// a small catalog overriding `bio_infrared` with `conditions: ["ACTIVE"]` +
/// `DRONE_CAM` and testing `bio_infolink` passively, mark a monster behind a
/// wall via a valid snapshot, toggle power on/off, and assert `can_see_monster`.
#[test]
fn active_drone_cam_bionic_requires_active_state() {
    let cat = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
                "flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                "flags":["NOITEM"]},
            {"type":"MONSTER","id":"mon_z","hp":40,"speed":100,"aggression":100,"morale":100,
                "melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],"vision_day":20},
            {"type":"bionic","id":"bio_power_storage","name":"Power","capacity":"100 kJ"},
            {"type":"bionic","id":"bio_infolink","name":"Infolink",
                "bio_enchantments":[{"special_vision":["DRONE_CAM"]}]},
            {"type":"bionic","id":"bio_infrared","name":"Active Cam","act_cost":"1 kJ",
                "react_cost":"1 kJ","flags":["BIONIC_TOGGLED"],
                "bio_enchantments":[{"conditions":["ACTIVE"],"special_vision":["DRONE_CAM"]}]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", "..#..", "....."],
        "fill_ter": "t_floor",
        "terrain": { ".": "t_floor", "#": "t_wall" }
    }))
    .unwrap();
    let mark = |bionics: &[&str], power: u64| {
        let mut w = World::new(spec.build(&cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&cat)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_bionics(bionics, power).unwrap();
        w.spawn_monster(Point { x: 4, y: 1 }, "mon_z").unwrap();
        let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        raw["zones"][0]["monsters"][0]["timers"] = json!({
            "ready": {},
            "holding_until": 0,
            "marked_until": 1500u64
        });
        let snap = serde_json::from_value(raw).unwrap();
        w.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        w
    };

    let passive = mark(&["bio_infolink"], 0);
    assert!(passive.can_see_monster(&passive.monsters()[0]));

    let mut active = mark(&["bio_power_storage", "bio_infrared"], 50_000);
    assert!(!active.can_see_monster(&active.monsters()[0]));
    active.set_bionic("bio_infrared", true).unwrap();
    assert!(active.can_see_monster(&active.monsters()[0]));
    active.set_bionic("bio_infrared", false).unwrap();
    assert!(!active.can_see_monster(&active.monsters()[0]));
}

/// What: a police eyebot departing for a verified federal officer calls
/// `record_deactivation`, saves with `deactivated: true`, and reloads cleanly;
/// pre-wave (`0.209.0`) rejects the tampered deactivation flag.
/// Why: fixes `#44` P0-6 (removing without deactivation broke `"invalid kill count"`).
/// How: build a minimal catalog with `PROF_FED`, `badge_marshal`, and `eyebot`,
/// wait one turn so `leave: 1` triggers departure, round-trip snapshot/restore,
/// and verify pre-wave rejects `deactivated: true`.
#[test]
fn police_eyebot_departure_records_deactivation_and_reloads() {
    let cat = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                "flags":["TRANSPARENT"]},
            {"type":"mutation","id":"PROF_FED","name":"Federal Agent","points":0},
            {"type":"ARMOR","id":"badge_marshal","name":"marshal badge",
                "weight":"20 g","volume":"10 ml","armor":[{"covers":["torso"]}]},
            {"type":"MONSTER","id":"eyebot","hp":40,"speed":100,"aggression":100,"morale":100,
                "melee_dice":1,"melee_dice_sides":1,
                "flags":["IMMOBILE","POLICE_EYEBOT","SEES"],
                "vision_day":20,"special_attacks":[["PHOTOGRAPH",0]]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": OPEN_ROWS,
        "fill_ter": "t_dirt",
        "terrain": { ".": "t_dirt" }
    }))
    .unwrap();
    let build = |wave: Wave| {
        // Start outside eyebot sight range (7 > 6) so the officer badge is worn
        // before the eyebot runs PHOTOGRAPH for the first time.
        let mut w = World::new(spec.build(&cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(&cat)).unwrap();
        w.enable_mutations(&["PROF_FED"]).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_lifecycle(3).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.seed_combat(42);
        let badge = w
            .place_single_by_id(Point { x: 0, y: 0 }, "badge_marshal")
            .unwrap();
        w.spawn_monster(Point { x: 7, y: 1 }, "eyebot").unwrap();
        (w, badge)
    };
    let (mut w, badge) = build(Wave::CURRENT);
    let picked = w.apply(Action::Pickup(badge));
    let worn = w.apply(Action::ToggleInstance(badge));
    assert_eq!(
        w.worn_armor_ids().count(),
        1,
        "picked={picked:?} worn={worn:?}"
    );
    let gone = [
        Action::Step(Direction::East),
        Action::Step(Direction::East),
        Action::Wait,
        Action::Wait,
        Action::Wait,
    ]
    .into_iter()
    .any(|action| {
        w.apply(action);
        w.attack_notices()
            .any(|n| n.line.is_some_and(|l| l.en.contains("Feds got this")))
    });
    assert!(gone);
    assert!(w.monsters().is_empty());
    let snap = w.snapshot().unwrap();
    let raw = serde_json::to_value(&snap).unwrap();
    assert_eq!(
        raw["lifecycle"]["zones"]["valley"]["changed"]["0"]["deactivated"],
        json!(true)
    );
    let (mut resumed, _) = build(Wave::CURRENT);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert!(resumed.monsters().is_empty());

    let mut old_raw = raw;
    older::rewind(&mut old_raw, "0.209.0");
    let old_snap = serde_json::from_value(old_raw).unwrap();
    let (mut old_world, _) = build(Wave::of_release("0.209.0").unwrap());
    assert!(old_world
        .restore_snapshot(&old_snap, |_| unreachable!())
        .is_err());
}
