//! Health per body part, effects, implants, mutations and orders of a resident
//! saved by BN. The numbers follow BN: `npc::store`, `npc::on_load` and
//! `npc_follower_rules::deserialize`.
use super::*;
use crt_core::community::ResidentEffect;

const IDLE: &str = "Effects, bionics and mutations of residents are kept but do not act yet.";
const ORDERS: &str = "Follower rules, guard posts, restock times and companion missions of residents are kept but not followed yet.";
const OMITTED: &str = "Some effects, bionics, mutations or orders of residents were omitted.";
const RESET: &str = "Follower rules outside the BN range were changed to valid ones.";
const TORSO: &str = "Residents saved without all six body parts use torso health.";
const AWAY: &str = "Items that residents carry on companion missions were omitted.";

fn parts(max: i32, hp: [i32; 6]) -> Value {
    let names = ["torso", "head", "arm_l", "arm_r", "leg_l", "leg_r"];
    let minor = ["eyes", "mouth", "hand_l", "hand_r", "foot_l", "foot_r"];
    let part = |name: &str, hp| json!({"id": name, "hp_cur": hp, "hp_max": max});
    let mut body = serde_json::Map::new();
    for (name, hp) in names.into_iter().zip(hp) {
        body.insert(name.into(), part(name, hp));
    }
    for name in minor {
        body.insert(name.into(), part(name, max));
    }
    Value::Object(body)
}

fn effect(id: &str, key: &str, duration: i64, intensity: i64) -> (String, Value) {
    let mut table = serde_json::Map::new();
    table.insert(
        key.into(),
        json!({"eff_type": id, "duration": duration, "bp": "torso", "intensity": intensity}),
    );
    (id.into(), Value::Object(table))
}

fn effects(rows: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Object(rows.into_iter().collect())
}

/// The rules object of a new NPC in BN, with these flags on and no override.
fn written_rules(on: &[&str]) -> Value {
    let mut rules = serde_json::Map::new();
    for (key, value) in [
        ("engagement", 1),
        ("aim", 0),
        ("cbm_reserve", 50),
        ("cbm_recharge", 50),
    ] {
        rules.insert(key.into(), json!(value));
    }
    for name in [
        "use_guns",
        "use_grenades",
        "use_silent",
        "avoid_friendly_fire",
        "allow_pick_up",
        "allow_bash",
        "allow_sleep",
        "allow_complain",
        "allow_pulp",
        "close_doors",
        "follow_close",
        "avoid_doors",
        "hold_the_line",
        "ignore_noise",
        "forbid_engage",
        "follow_distance_2",
        "move_own_pace",
    ] {
        rules.insert(format!("rule_{name}"), json!(on.contains(&name)));
        rules.insert(format!("override_enable_{name}"), json!(false));
        rules.insert(format!("override_{name}"), json!(false));
    }
    rules.insert("pickup_whitelist".into(), json!([]));
    Value::Object(rules)
}

/// The resident of these tests, as BN writes one.
fn full(n: &mut Value) {
    n["body"] = parts(84, [43, 84, 0, 84, 12, 84]);
    n["last_updated"] = json!(123);
    n["effects"] = effects([
        effect("disabled", "4", 1, 1),
        effect("infected", "4", 30000, 2),
        effect("bandaged", "8", 86400, 5),
        effect("shakes", "12", 60, 1),
    ]);
    n["my_bionics"] = json!([
        {"id": "bio_power_storage", "powered": false, "charge": 0, "ammo_loaded": "null", "ammo_count": 0},
        {"id": "bio_power_storage", "powered": false, "charge": 0},
        {"id": "bio_laser", "powered": true, "charge": 5, "incapacitated_time": 30,
         "auto_start_threshold": 0.25, "energy_stored": "1500 J", "ammo_loaded": "battery", "ammo_count": 7},
    ]);
    n["power_level"] = json!("500 J");
    n["max_power_level"] = json!("200 kJ");
    n["traits"] = json!(["TOUGH", "QUICK"]);
    n["mutations"] = json!({"TOUGH": {}, "HORNS": {"charge": 7, "powered": true}});
    n["rules"] = written_rules(&["use_guns", "use_silent", "allow_sleep"]);
    for (key, value) in [
        ("engagement", 4),
        ("aim", 2),
        ("cbm_reserve", 25),
        ("cbm_recharge", 90),
    ] {
        n["rules"][key] = json!(value);
    }
    n["rules"]["override_enable_allow_sleep"] = json!(true);
    n["rules"]["pickup_whitelist"] = json!([{"rule": "rock", "active": true, "exclude": false}]);
    n["guardx"] = json!(-8);
    n["guardy"] = json!(-7);
    n["guardz"] = json!(0);
    n["restock"] = json!(259_323);
    n["comp_mission_id"] = json!("_old_job");
    n["comp_mission_role"] = json!("scout");
    n["comp_mission_pt"] = json!([-1, -1, 0]);
}

/// The record of the resident, edited. `str_max` 8 gives CRT the maximum 84.
fn edited(edit: impl FnOnce(&mut Value)) -> Files {
    let files = Files::new();
    edit_native(&files, "o.-1.-1", |o| {
        let n = &mut o["npcs"][0];
        n["str_max"] = json!(8);
        edit(n);
    });
    files
}

fn profile(w: &World) -> Value {
    serde_json::to_value(w.npc(1).unwrap()).unwrap()["features"]["profile"].clone()
}

fn imported(edit: impl FnOnce(&mut Value)) -> (BnSave, World<'static>) {
    let save = edited(edit).load().unwrap();
    let w = start(&save);
    (save, w)
}

fn warned(save: &BnSave, text: &str) -> bool {
    save.warnings().contains(text)
}

fn seen<'w>(w: &'w World, id: &str) -> Option<ResidentEffect<'w>> {
    w.resident_effects(1).into_iter().find(|e| e.id == id)
}

/// The six main parts, the effects with their slot and time, and no second
/// copy of `disabled`: the import must show what BN saved. The maximum of
/// CRT is 60 + 3 * 8 = 84, so the torso of 43 stays 43.
#[test]
fn native_residents_keep_parts_and_effects() {
    let (_, w) = imported(full);
    let p = profile(&w);
    assert_eq!(
        p["parts"],
        json!([
            {"hp": 43, "max": 84}, {"hp": 84, "max": 84},
            {"hp": 0, "max": 84, "broken": true}, {"hp": 84, "max": 84},
            {"hp": 12, "max": 84}, {"hp": 84, "max": 84},
        ])
    );
    assert_eq!(w.npc(1).unwrap().hp, 43);
    let bandaged = seen(&w, "bandaged").unwrap();
    assert_eq!(
        (bandaged.part, bandaged.seconds, bandaged.level),
        ("leg_l", Some(86400), 5)
    );
    assert_eq!(
        p["afflictions"],
        json!([
            {"id": "infected", "part": "arm_l", "start": 0, "seconds": 30000, "intensity": 2, "permanent": true},
            {"id": "shakes", "part": "num_bp", "start": 0, "seconds": 60, "intensity": 1},
        ])
    );
}

/// Both power storages, the state of the laser, the power in joules and the
/// traits: a lost base trait (`QUICK`) is not one the resident has.
#[test]
fn native_residents_keep_bionics_power_and_mutations() {
    let (_, w) = imported(full);
    let p = profile(&w);
    assert_eq!(
        p["implants"],
        json!([
            {"id": "bio_power_storage"},
            {"id": "bio_power_storage"},
            {"id": "bio_laser", "powered": true, "charge": 5,
             "ammo": {"id": "battery", "count": 7}, "disabled_until": 3000,
             "auto_start": 25, "energy": 1500},
        ])
    );
    assert_eq!(p["power"], json!({"joules": 500, "limit": 200_000}));
    assert_eq!(
        p["mutations"],
        json!({
            "HORNS": {"current": true, "active": true, "charge": 7},
            "TOUGH": {"base": true, "current": true},
        })
    );
}

/// Rules, post, restock and companion mission as saved. The restock turn
/// 259323 is 259200 s after the save turn 123, at 100 moves each.
#[test]
fn native_residents_keep_orders() {
    let (_, w) = imported(full);
    let p = profile(&w);
    assert_eq!(
        p["rules"],
        json!({
            "engagement": "all", "aim": "precise", "reserve": 25, "recharge": 90,
            "on": ["use_guns", "use_silent", "allow_sleep"],
            "forced": {"allow_sleep": false},
            "pickup": [{"rule": "rock", "active": true, "exclude": false}],
        })
    );
    assert_eq!(p["post"], json!([-8, -7, 0]));
    assert_eq!(p["restock"], json!(25_920_000));
    assert_eq!(
        p["errand"],
        json!({"mission": "_old_job", "role": "scout", "place": [-1, -1, 0]})
    );
}

/// CRT keeps effects, bionics and mutations that do nothing yet, and says so.
/// Hidden marks, which nearly every BN resident has, raise no warning.
#[test]
fn native_residents_warn_about_state_that_does_not_act() {
    let (save, _) = imported(full);
    assert!(warned(&save, IDLE) && warned(&save, ORDERS));
    assert!(!warned(&save, OMITTED) && !warned(&save, TORSO));
    let (save, w) = imported(|n| {
        n["mutations"] = json!({"eye_blue": {}, "NPC_STATIC_NPC": {}});
    });
    assert_eq!(profile(&w)["mutations"].as_object().unwrap().len(), 2);
    assert!(!warned(&save, IDLE) && !warned(&save, ORDERS));
}

/// The profile survives the stored import and a snapshot, and an effect ends
/// at the same move after a resume as without one: 60 s are 6000 moves.
/// Clear the test monster so the wounded, unarmed neighbor lives to the end.
#[test]
fn native_residents_save_and_resume() {
    let files = edited(full);
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    let save = files.load().unwrap();
    let bytes = serde_json::to_vec(&save).unwrap();
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    let mut w = start(&save);
    w.advance_time(6_000).unwrap();
    assert!(seen(&w, "shakes").is_some());
    let snapshot = w.snapshot().unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    for world in [&mut w, &mut resumed] {
        world.advance_time(100).unwrap();
        assert!(seen(world, "shakes").is_none());
        assert_eq!(seen(world, "bandaged").unwrap().level, 4);
    }
    assert_eq!(profile(&w), profile(&resumed));
}

/// Import a neighbor with an hour of hallucinations and remove the zombie
/// so a long wait can skip quiet turns. Speech must keep its original second.
#[test]
fn resident_speech_keeps_its_turn_during_a_long_wait() {
    use crt_core::{HalluNews, WorldNews, MOVES_PER_TURN};

    let files = edited(|n| n["effects"] = effects([effect("hallu", "12", 3600, 1)]));
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    let mut whole = start(&files.load().unwrap());
    whole.seed_combat(4);
    let mut split = whole.clone();
    let speech = |w: &mut World| {
        w.take_timed_news()
            .into_iter()
            .filter(|(_, line)| matches!(line, WorldNews::Hallu(HalluNews::NpcSay(_))))
            .collect::<Vec<_>>()
    };
    for _ in 0..720 {
        split.advance_time(MOVES_PER_TURN).unwrap();
    }
    let expected = speech(&mut split);
    assert_eq!(expected, [(48_300, WorldNews::Hallu(HalluNews::NpcSay(1)))]);
    whole.advance_time(720 * MOVES_PER_TURN).unwrap();
    assert_eq!(speech(&mut whole), expected);
}

/// An import of an earlier release has no profile and behaves as before. One
/// that was altered to hold a profile under old rules is refused.
#[test]
fn native_residents_leave_earlier_campaigns_unchanged() {
    let rewound = |save: &BnSave| -> BnSave {
        let mut import = serde_json::to_value(save).unwrap();
        rewind(&mut import, "0.209.0");
        serde_json::from_value(import).unwrap()
    };
    let save = Files::new().load().unwrap();
    let import = serde_json::to_value(&save).unwrap();
    let state = &import["nearby"]["actors"]["residents"][0]["state"];
    for mark in ["profile", "flee_seconds", "fire_seconds"] {
        assert!(state.get(mark).is_none(), "{mark}");
    }
    let w = start(&rewound(&save));
    let n = w.npc(1).unwrap();
    assert_eq!((n.hp, n.max_hp()), (43, 87));
    assert!(serde_json::to_value(n).unwrap().get("features").is_none());

    let (full, _) = imported(full);
    let old = rewound(&full);
    let mut w = old.build_nearby(data()).unwrap();
    w.import_bn_save(&old).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), old.calendar())
        .unwrap();
    assert!(old.populate_nearby(&mut w).is_err());
}

/// BN `npc::on_load` takes off the time since `last_updated`, here 100 s. The
/// bandage level follows the new time (64750 / 21600 + 1 = 3). A permanent
/// effect does not tick. The training cooldown is shortened too.
#[test]
fn native_residents_lose_the_time_nobody_simulated() {
    let (save, mut w) = imported(|n| {
        n["last_updated"] = json!(23);
        n["effects"] = effects([
            effect("bandaged", "8", 64850, 4),
            effect("infected", "4", 30000, 2),
            effect("shakes", "12", 100, 1),
            effect("stunned", "12", 101, 1),
            effect("asked_to_train", "12", 137, 1),
        ]);
    });
    let bandaged = seen(&w, "bandaged").unwrap();
    assert_eq!((bandaged.seconds, bandaged.level), (Some(64750), 3));
    let infected = seen(&w, "infected").unwrap();
    assert_eq!((infected.seconds, infected.level), (None, 2));
    let p = profile(&w);
    assert_eq!(p["afflictions"][1]["seconds"], 30000);
    assert!(seen(&w, "shakes").is_none());
    assert_eq!(seen(&w, "stunned").unwrap().seconds, Some(1));
    let state = serde_json::to_value(&save).unwrap();
    let state = &state["nearby"]["actors"]["residents"][0]["state"];
    assert_eq!(state["instructor"]["asked_until"], 3_700);
    w.advance_time(100).unwrap();
}

/// One hour unsimulated, as in the BN capture. BN `batch_turns` shortens a
/// permanent effect in one 30 minute and five 5 minute steps (3300 s) and sets
/// its level again: 30000 - 3300 = 26700 s is level 1 of 8 h each.
#[test]
fn native_residents_age_permanent_effects_in_coarse_steps() {
    let (_, w) = imported(|n| {
        full(n);
        n["last_updated"] = json!(-3477);
        n["effects"]["infected"]["4"]["duration"] = json!(30000);
        n["effects"]["bandaged"]["8"]["duration"] = json!(86400);
    });
    let p = profile(&w);
    let bandaged = seen(&w, "bandaged").unwrap();
    assert_eq!((bandaged.seconds, bandaged.level), (Some(82800), 4));
    assert_eq!(p["afflictions"][0]["seconds"], 26700);
    assert_eq!(p["afflictions"][0]["intensity"], 1);
    assert_eq!(p["afflictions"].as_array().unwrap().len(), 1);
}

/// Without a past `last_updated` nothing is taken off and the saved level
/// stays, also where the time would give another.
#[test]
fn native_residents_without_missed_time_keep_the_level() {
    for last in [None, Some(200), Some(123)] {
        let (_, w) = imported(|n| {
            if let Some(last) = last {
                n["last_updated"] = json!(last);
            }
            n["effects"] = effects([effect("bandaged", "8", 64850, 9)]);
        });
        let e = seen(&w, "bandaged").unwrap();
        assert_eq!((e.seconds, e.level), (Some(64850), 9), "{last:?}");
    }
}

/// BN treats a torso or head without health as death, and the flag too.
#[test]
fn native_residents_without_head_or_torso_are_dead() {
    let dead: [fn(&mut Value); 4] = [
        |n| n["body"] = parts(84, [43, 0, 84, 84, 84, 84]),
        |n| n["body"] = parts(84, [-3, 84, 84, 84, 84, 84]),
        |n| n["dead"] = json!(true),
        |n| {
            n["hp_cur"] = json!([84, 0, 84, 84, 84, 84]);
            n["hp_max"] = json!([84, 84, 84, 84, 84, 84]);
        },
    ];
    for edit in dead {
        let (_, w) = imported(edit);
        assert!(w.npc(1).is_none());
    }
}

/// Health outside the pool is limited. `disabled` breaks a limb only while it
/// is not whole.
#[test]
fn native_residents_limit_odd_health() {
    let (_, w) = imported(|n| {
        n["body"] = parts(84, [43, 84, 30, 90, -5, 84]);
        let mut disabled = effect("disabled", "4", 1, 1);
        disabled.1["9"] = effect("disabled", "9", 1, 1).1["9"].take();
        n["effects"] = effects([disabled]);
    });
    assert_eq!(
        profile(&w)["parts"],
        json!([
            {"hp": 43, "max": 84}, {"hp": 84, "max": 84},
            {"hp": 30, "max": 84, "broken": true}, {"hp": 84, "max": 84},
            {"hp": 0, "max": 84, "broken": true}, {"hp": 84, "max": 84},
        ])
    );
}

/// The arrays of old saves replace `body`, and another maximum of BN is
/// scaled: ceil(50 * 84 / 100) = 42.
#[test]
fn native_residents_read_old_arrays_and_scale_health() {
    let (_, w) = imported(|n| {
        n["body"] = json!({"torso": {"hp_cur": 10, "hp_max": 84}});
        n["hp_cur"] = json!([84, 43, 0, 84, 12, 84]);
        n["hp_max"] = json!([84, 84, 84, 84, 84, 84]);
    });
    let p = profile(&w);
    assert_eq!(p["parts"][0]["hp"], 43);
    assert_eq!(p["parts"][4]["hp"], 12);
    let (_, w) = imported(|n| n["body"] = parts(100, [50, 100, 100, 100, 100, 100]));
    assert_eq!(w.npc(1).unwrap().hp, 42);
}

/// With one part missing CRT uses the torso, and keeps the effects.
#[test]
fn native_residents_without_all_parts_use_the_torso() {
    let (save, w) = imported(|n| {
        full(n);
        n["body"].as_object_mut().unwrap().remove("leg_r");
    });
    assert!(profile(&w).get("parts").is_none());
    assert_eq!(w.npc(1).unwrap().hp, 43);
    assert!(warned(&save, TORSO));
    assert_eq!(profile(&w)["afflictions"].as_array().unwrap().len(), 3);
}

/// BN reads `misc_rules` and then `combat_rules` when `rules` is missing. The
/// later one wins, keeps the pickup list, and its missing members are 0 and
/// 50. `rule_avoid_combat` is the old name of `follow_close`.
#[test]
fn native_residents_read_rules_of_old_saves() {
    let (_, w) = imported(|n| {
        n["misc_rules"] = json!({"engagement": 1,
            "pickup_whitelist": [{"rule": "rock", "active": true, "exclude": false}]});
        n["combat_rules"] = json!({"engagement": 6, "use_guns": true,
            "rule_avoid_combat": true, "rule_follow_close": false});
    });
    assert_eq!(
        profile(&w)["rules"],
        json!({
            "engagement": "no_move", "aim": "when_convenient", "reserve": 50, "recharge": 50,
            "on": ["use_guns", "follow_close"],
            "forced": {"use_guns": true},
            "pickup": [{"rule": "rock", "active": true, "exclude": false}],
        })
    );
}

/// The rules of a new NPC are not stored. Values outside the BN enums and
/// percentages are changed to valid ones with a warning.
#[test]
fn native_residents_keep_only_rules_that_differ() {
    let defaults = |n: &mut Value| {
        n["rules"] = written_rules(&[
            "use_guns",
            "use_grenades",
            "avoid_friendly_fire",
            "allow_complain",
            "allow_pulp",
            "follow_distance_2",
        ]);
    };
    let (save, w) = imported(defaults);
    assert!(profile(&w).get("rules").is_none());
    assert!(!warned(&save, RESET));
    let (save, w) = imported(|n| {
        defaults(n);
        n["rules"]["engagement"] = json!(9);
        n["rules"]["aim"] = json!(-1);
        n["rules"]["cbm_reserve"] = json!(300);
    });
    let rules = &profile(&w)["rules"];
    assert_eq!(
        (&rules["engagement"], &rules["aim"], &rules["reserve"]),
        (&json!("all"), &json!("when_convenient"), &json!(100))
    );
    assert!(warned(&save, RESET));
}

/// A restock that is due is `None`, a later one is at most 30 days away, and
/// the smallest integer or a missing coordinate means no guard post.
#[test]
fn native_residents_read_restock_and_post() {
    for (restock, expected) in [
        (0, None),
        (-1, None),
        (123, None),
        (2_593_123, Some(259_200_000_u64)),
    ] {
        let (_, w) = imported(|n| n["restock"] = json!(restock));
        assert_eq!(profile(&w)["restock"].as_u64(), expected, "{restock}");
    }
    let (_, w) = imported(|n| {
        full(n);
        n["guardz"] = json!(i32::MIN);
    });
    assert!(profile(&w).get("post").is_none());
    let (_, w) = imported(|n| {
        full(n);
        n.as_object_mut().unwrap().remove("guardz");
    });
    assert!(profile(&w).get("post").is_none());
}

/// A negative strength or time, or an unknown id, costs that entry. The rest
/// of the save and of the resident is imported.
#[test]
fn native_residents_drop_only_the_bad_entry() {
    let (save, w) = imported(|n| {
        n["effects"] = effects([
            effect("no_such_effect", "12", 60, 1),
            effect("shakes", "12", 60, -1),
            effect("bleed", "8", -4, 1),
            effect("stunned", "13", 5, 1),
            (
                "downed".into(),
                json!({"12": {"eff_type": "downed", "duration": "x", "intensity": 1}}),
            ),
        ]);
        n["my_bionics"] = json!([{"id": "no_such_bionic"}, {"id": "bio_laser"}]);
        n["mutations"] = json!({"no_such_trait": {}, "HORNS": {}});
        n["power_level"] = json!("x");
        n["max_power_level"] = json!("x");
    });
    let p = profile(&w);
    assert_eq!(
        p["afflictions"],
        json!([{"id": "shakes", "part": "num_bp", "start": 0, "seconds": 60, "intensity": 1}])
    );
    assert_eq!(p["implants"], json!([{"id": "bio_laser"}]));
    assert_eq!(p["mutations"], json!({"HORNS": {"current": true}}));
    assert!(p.get("power").is_none());
    assert!(warned(&save, OMITTED));
}

/// Infection, the ground mark and webs are not stored twice, and the marks of
/// the AI for fleeing and fire are kept as times, not as effects on a part.
#[test]
fn native_residents_put_owned_effects_in_their_places() {
    let (save, w) = imported(|n| {
        n["effects"] = effects([
            effect("infection", "12", 1, 1),
            effect("bouldering", "12", 1, 1),
            effect("webbed", "12", 1, 3),
            effect("npc_run_away", "12", 40, 1),
            effect("npc_fire_bad", "12", 3, 1),
        ]);
    });
    assert!(profile(&w).get("afflictions").is_none());
    let state = serde_json::to_value(&save).unwrap();
    let state = &state["nearby"]["actors"]["residents"][0]["state"];
    assert_eq!(
        (
            &state["flee_seconds"],
            &state["fire_seconds"],
            &state["webbed"]
        ),
        (&json!(10), &json!(3), &json!(3))
    );
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(save.calendar(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    assert_eq!(w.npc(1).unwrap().webbed, 3);
    assert_eq!(
        w.resident_mood(1),
        Some(crt_core::community::ResidentMood::Fleeing(10))
    );
    let combat = &serde_json::to_value(w.npc(1).unwrap()).unwrap()["features"]["combat"];
    assert_eq!(combat, &json!({"run_until": 1000, "shy_until": 300}));
}

/// A resident one floor down is read like one on the floor of the survivor.
#[test]
fn native_residents_of_other_floors_keep_their_state() {
    let files = native_column();
    edit_native(&files, "o.-1.-1", |o| {
        let n = &mut o["npcs"][0];
        n["str_max"] = json!(8);
        full(n);
    });
    let save = files.load().unwrap();
    let w = layered(&save);
    assert_eq!(profile(&w), profile(&imported(full).1));
    let mut resumed = layered(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(profile(&resumed), profile(&w));
}

/// Items on a companion mission have no place in CRT.
#[test]
fn native_residents_report_items_on_companion_missions() {
    let (save, _) = imported(|n| n["companion_mission_inv"] = json!([{"typeid": "rock"}]));
    assert!(warned(&save, AWAY));
    let (save, _) = imported(|n| n["companion_mission_inv"] = json!([]));
    assert!(!warned(&save, AWAY));
}
