//! Exercise the real BN stair pair and actor import, including parked
//! floor snapshots. The survivor descends one tile east of the exit.
use super::*;
use crt_core::overmap::Vertical::{Down, Up};

fn game(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w
}

fn restored(s: &BnSave, w: &World<'_>) -> World<'static> {
    let snapshot = w.snapshot().unwrap();
    let mut copy = game(s);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    copy
}

fn distance(w: &World<'_>, i: usize) -> u16 {
    let p = w.monsters()[i].position;
    w.player().x.abs_diff(p.x).max(w.player().y.abs_diff(p.y))
}

/// BN lets a friendly dog follow without a pet effect. Blowing the
/// whistle changes its combat policy and leaves the follow order intact.
#[test]
fn native_followers_docile_dog_approaches_without_a_mission() {
    let files = Files::new();
    whistles(&files);
    actors(
        &files,
        json!([
            {"typeid":"mon_dog","pos_abs":[-11,-7,0],"friendly":-1,"speed":100,"hp":19}
        ]),
    );
    let s = files.load().unwrap();
    let mut legacy = trained(&s);
    assert_eq!(legacy.native_animal_following(&legacy.monsters()[0]), None);
    let mut w = game(&s);
    assert!(w.enable_native_animal_followers().is_err());
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    assert_eq!(w.native_stair_animals_staying(), None);
    assert_eq!(w.blow_dog_whistle(held(&w, "dog_whistle")).unwrap(), 1);
    assert!(w.monsters()[0].is_docile());
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(distance(&w, 0), 4);
    w.advance_time(200).unwrap();
    assert!(distance(&w, 0) < 4);
    let w = restored(&s, &w);
    assert!(w.monsters()[0].is_docile());
    assert_eq!(w.monsters()[0].hp, 19);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    legacy.advance_time(200).unwrap();
    assert_eq!(distance(&legacy, 0), 4);
}

/// Check the independent temporary wait timer at its expiry, a tied dog,
/// a rabbit whose species cannot follow, and a wild lookalike.
#[test]
fn native_followers_waits_expire_without_releasing_a_tether() {
    let files = Files::new();
    actors(
        &files,
        json!([
            {"typeid":"mon_dog","pos_abs":[-11,-7,0],"friendly":-1,"speed":100,"hp":20,
             "effects":{"ai_waiting":{"12":{"eff_type":"ai_waiting","bp":"num_bp","duration":3,"intensity":1}}}},
            {"typeid":"mon_dog","pos_abs":[-11,-8,0],"friendly":-1,"hp":21,
             "effects":{"tied":{"12":{"eff_type":"tied","bp":"num_bp","duration":1,"permanent":true,"intensity":1}}}},
            {"typeid":"mon_rabbit","pos_abs":[-11,-9,0],"friendly":-1,"hp":1,
             "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}}}},
            {"typeid":"mon_dog","pos_abs":[-1,-1,0],"hp":20,"speed":1}
        ]),
    );
    let save = files.load().unwrap();
    let mut w = game(&save);
    let start: Vec<_> = w.monsters().iter().map(|m| m.position).collect();
    assert_eq!(
        w.monsters()
            .iter()
            .map(|m| w.native_animal_following(m))
            .collect::<Vec<_>>(),
        [Some(false), Some(false), Some(false), None]
    );
    w.advance_time(200).unwrap();
    let mut w = restored(&save, &w);
    assert_eq!(w.monsters()[0].position, start[0]);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
    w.advance_time(200).unwrap();
    let w = restored(&save, &w);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    assert_ne!(w.monsters()[0].position, start[0]);
    assert_eq!(w.monsters()[1].position, start[1]);
    assert_eq!(w.monsters()[2].position, start[2]);
}

/// Pets and the tagged rescue dog remain on their own floor, even several
/// turns later. A whistle from downstairs still reaches all nearby dogs.
#[test]
fn native_followers_stay_above_and_hear_a_whistle_from_below() {
    let files = native_column();
    whistles(&files);
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7])
    });
    files.write(
        "master.gsav",
        json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":"MISSION_RESCUE_DOG","npc_id":2,"player_id":1,"status":"in_progress",
            "deadline":0,"step":0,"target":[-1,-1,0]
        }]}),
    );
    actors(
        &files,
        json!([
            {"typeid":"mon_dog","pos_abs":[-6,-7,0],"friendly":-1,"hp":24,
             "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}}}},
            {"typeid":"mon_dog","pos_abs":[-8,-7,0],"friendly":-1,"hp":21,"mission_id":7,
             "effects":{"docile":{"12":{"eff_type":"docile","bp":"num_bp","duration":1,"intensity":1}}}},
            {"typeid":"mon_rabbit","pos_abs":[-7,-8,0],"friendly":-1,"hp":1}
        ]),
    );
    let s = files.load().unwrap();
    drop(files);
    let mut w = game(&s);
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(w.native_animal_target(7), Some([-1, -1, 0]));
    assert_eq!(w.native_stair_animals_staying(), Some(3));
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    let mut legacy = trained(&s);
    assert_eq!(legacy.native_stair_animals_staying(), None);
    legacy.travel_native(Down).unwrap();
    assert_eq!(
        legacy
            .blow_dog_whistle(held(&legacy, "dog_whistle"))
            .unwrap(),
        0
    );
    let cost = w.elapsed_cost(100);
    w.travel_native(Down).unwrap();
    assert_eq!(w.elapsed_moves(), u64::from(cost));
    assert!(w.monsters().is_empty());
    assert_eq!(w.native_stair_animals_staying(), Some(0));
    w.advance_time(400).unwrap();
    assert!(w.monsters().is_empty());
    let mut w = restored(&s, &w);
    let stamp = w.elapsed_moves();
    assert_eq!(w.blow_dog_whistle(held(&w, "dog_whistle_wood")).unwrap(), 2);
    assert_eq!(w.elapsed_moves(), stamp);
    let mut w = restored(&s, &w);
    w.travel_native(Up).unwrap();
    let w = restored(&s, &w);
    assert_eq!(
        w.monsters()
            .iter()
            .map(|m| (m.hp, m.is_docile()))
            .collect::<Vec<_>>(),
        [(24, true), (21, false), (1, false)]
    );
    assert_eq!(w.kills(), 0);
}

/// A friendly arrival-square occupant steps northwest, or north when
/// northwest is occupied. A preview never moves either animal.
#[test]
fn native_followers_step_aside_in_bn_landing_order() {
    for north in [false, true] {
        let files = native_column();
        let mut rows = vec![json!({"typeid":"mon_dog","pos_abs":[-6,-7,-1],"friendly":-1,"hp":18})];
        if north {
            rows.push(json!({"typeid":"mon_dog","pos_abs":[-7,-8,-1],"friendly":-1,"hp":9}));
        }
        actors(&files, json!(rows));
        let s = files.load().unwrap();
        assert!(!trained(&s).can_travel_native(Down));
        let mut w = game(&s);
        let initial = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(w.can_travel_native(Down));
        assert_eq!(
            serde_json::to_value(w.snapshot().unwrap()).unwrap(),
            initial
        );
        w.travel_native(Down).unwrap();
        let w = restored(&s, &w);
        let first = &w.monsters()[0];
        assert_eq!(first.hp, 18);
        assert_eq!(
            first.position,
            Point {
                x: w.player().x - u16::from(!north),
                y: w.player().y - 1
            }
        );
        assert!(w.monsters().iter().all(|m| m.position != w.player()));
    }
}

/// A lone clear landing allows travel even with eight surrounding walls.
/// When a friendly animal also stands there, refuse the overlap atomically.
#[test]
fn native_followers_keep_sealed_landings_free_of_overlaps() {
    for occupied in [false, true] {
        let files = native_column();
        let cellar = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
        let mut cells = vec!["t_floor"; 144];
        for y in 4..=6 {
            for x in 5..=7 {
                cells[y * 12 + x] = "t_rock";
            }
        }
        cells[66] = "t_stairs_up";
        fs::write(
            cellar,
            json!([{"version":30,"coordinates":[-1,-1,-1],"terrain":cells}]).to_string(),
        )
        .unwrap();
        actors(
            &files,
            if occupied {
                json!([{"typeid":"mon_dog","pos_abs":[-6,-7,-1],"friendly":-1,"hp":18}])
            } else {
                json!([])
            },
        );
        let s = files.load().unwrap();
        let mut w = game(&s);
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(w.can_travel_native(Down), !occupied);
        assert_eq!(w.travel_native(Down).is_ok(), !occupied);
        if occupied {
            assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
        } else {
            assert_eq!(w.active_zone(), "bn/-1");
        }
    }
}

/// Old and new campaigns cannot substitute each other's follow policy.
/// Invalid wait durations and a wait on a wild normalized actor also fail.
#[test]
fn native_followers_reject_forged_orders_and_mixed_rules() {
    let files = Files::new();
    actors(
        &files,
        json!([{"typeid":"mon_dog","pos_abs":[-11,-7,0],"friendly":-1,"hp":18,
        "effects":{"ai_waiting":{"12":{"eff_type":"ai_waiting","bp":"num_bp","duration":8,"intensity":1}}}}]),
    );
    let s = files.load().unwrap();
    let mut w = game(&s);
    let mut old = trained(&s);
    let before = w.snapshot().unwrap();
    let legacy = old.snapshot().unwrap();
    assert!(serde_json::to_value(&legacy)
        .unwrap()
        .get("animal_followers")
        .is_none());
    assert!(old.restore_snapshot(&before, |_| unreachable!()).is_err());
    assert!(w.restore_snapshot(&legacy, |_| unreachable!()).is_err());
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(before).unwrap()
    );
    for (key, val) in [
        ("ai_waiting", json!(0)),
        ("ai_waiting", json!(u32::MAX)),
        ("mood/friendly", json!(false)),
    ] {
        let mut raw = serde_json::to_value(&s).unwrap();
        *raw.pointer_mut(&format!("/nearby/actors/states/0/{key}"))
            .unwrap() = val;
        let altered: BnSave = serde_json::from_value(raw).unwrap();
        assert!(altered.validate().is_err());
    }
    for (key, val) in [("duration", -1), ("intensity", 2)] {
        edit_native(&files, "test.sav", |j| {
            let wait = &mut j["active_monsters"][0]["effects"]["ai_waiting"]["12"];
            wait["duration"] = json!(8);
            wait[key] = json!(val);
        });
        assert!(files.load().is_err());
    }
}
