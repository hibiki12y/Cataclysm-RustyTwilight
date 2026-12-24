//! What a saved monster still wants: a wander goal, a drag target, a summon
//! limit and the queue of creatures that follow the survivor on a stair.
use super::*;

const LOST: &str = "A monster's dragged target was not found, so the monster stopped dragging.";

fn files(monsters: Value, stairs: Value) -> Files {
    let f = Files::new();
    edit_native(&f, "test.sav", |p| {
        p["active_monsters"] = monsters;
        p["stair_monsters"] = stairs;
    });
    f
}

fn dragging() -> Value {
    json!({"dragging": {"12": {
        "eff_type": "dragging", "bp": "num_bp", "duration": 1, "intensity": 1, "start_turn": 123
    }}})
}

fn imported(save: &BnSave) -> Value {
    // An empty list is not written.
    let states = serde_json::to_value(save).unwrap()["nearby"]["actors"]["states"].clone();
    if states.is_null() {
        json!([])
    } else {
        states
    }
}

fn warned(save: &BnSave, text: &str) -> bool {
    save.warnings().iter().any(|w| w == text)
}

/// A creature in `stair_monsters` is placed once, next to the survivor's
/// floor position, and an occupied square does not hide it. Why: BN keeps the
/// queue in `game::serialize` and `place_critter_around` finds it a square.
/// How: queue one zombie on the square of a standing zombie, then load, copy
/// the import through its own JSON and start the world from the copy.
#[test]
fn native_stair_monsters_arrive_once_on_a_free_square() {
    let f = files(
        json!([{"typeid":"mon_zombie","pos_abs":[-6,-6,0],"hp":41}]),
        json!([{"typeid":"mon_zombie","pos_abs":[-6,-6,1],"hp":30,"stairscount":5}]),
    );
    let save = f.load().unwrap();
    let states = imported(&save);
    assert_eq!(states.as_array().unwrap().len(), 2);
    assert_ne!(states[0]["position"], states[1]["position"]);
    let copy: BnSave = serde_json::from_value(serde_json::to_value(&save).unwrap()).unwrap();
    let world = start(&copy);
    assert_eq!(world.monsters().len(), 2);
    let mut seen: Vec<_> = world.monsters().iter().map(|m| m.position).collect();
    seen.dedup();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        world.monsters().iter().map(|m| m.hp).max(),
        Some(41),
        "the stair monster keeps its own health"
    );
}

/// A queue entry far outside the imported map has nowhere to stand. It is
/// reported and the rest of the save still loads.
#[test]
fn native_stair_monster_outside_the_map_is_reported() {
    let f = files(
        json!([]),
        json!([{"typeid":"mon_zombie","pos_abs":[900,900,0],"hp":41}]),
    );
    let save = f.load().unwrap();
    assert_eq!(imported(&save).as_array().unwrap().len(), 0);
    assert!(warned(
        &save,
        "A monster on the stairs outside the imported map was omitted."
    ));
}

/// A save without any of the new fields keeps its old shape: no record of
/// pursuit appears in the import.
#[test]
fn native_monster_without_pursuit_state_saves_as_before() {
    let f = files(
        json!([{"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41,
        "wandf":0,"dragged_foe_id":-1}]),
        json!([]),
    );
    let save = f.load().unwrap();
    assert!(imported(&save)[0].get("pursuit").is_none());
    assert!(!warned(&save, LOST));
}

/// BN writes a goal only while `wandf` still counts down. The goal becomes a
/// square of the imported map with the turns that are left.
#[test]
fn native_wander_goal_keeps_square_and_turns() {
    let f = files(
        json!([
            {"typeid":"mon_zombie","pos_abs":[-11,-10,0],"hp":41,
             "wander_pos_abs":[-3,-10,0],"wandf":40},
            {"typeid":"mon_zombie","pos_abs":[-11,-9,0],"hp":41,
             "wander_pos_abs":[-3,-9,0],"wandf":0},
            {"typeid":"mon_zombie","pos_abs":[-11,-8,0],"hp":41,
             "wander_pos_abs":[-3,-8,1],"wandf":9}
        ]),
        json!([]),
    );
    let save = f.load().unwrap();
    let states = imported(&save);
    let goal = &states[0]["pursuit"]["wander"];
    assert_eq!(goal["left"], 40);
    assert_eq!(
        goal["at"]["x"].as_i64().unwrap() - states[0]["position"]["x"].as_i64().unwrap(),
        8
    );
    assert!(states[1].get("pursuit").is_none());
    assert!(states[2].get("pursuit").is_none());
    assert!(warned(
        &save,
        "A monster's wander goal outside the imported map was omitted."
    ));
}

/// A summon keeps the turns of `summon_time_limit`. BN kills it on the turn
/// after the limit has run out, without a body.
#[test]
fn native_summon_vanishes_when_its_time_is_over() {
    let f = files(
        json!([
            {"typeid":"mon_zombie","pos_abs":[-12,-12,0],"hp":41,"summon_time_limit":2},
            {"typeid":"mon_zombie","pos_abs":[-12,-11,0],"hp":41}
        ]),
        json!([]),
    );
    let save = f.load().unwrap();
    assert_eq!(imported(&save)[0]["pursuit"]["summon"], 2);
    let mut w = start(&save);
    assert_eq!(w.monsters().len(), 2);
    w.advance_time(200).unwrap();
    assert_eq!(w.monsters().len(), 2);
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert!(w.corpses().next().is_none());
}

/// An unresolved drag is reported and only the drag ends: the monster stays
/// with its other state. A known survivor or resident keeps the drag.
#[test]
fn native_missing_drag_target_clears_only_the_drag() {
    for (foe, effect, kept, reported) in [
        (99, true, false, true),
        (1, true, true, false),
        (2, true, true, false),
        (99, false, false, false),
        (-1, true, false, true),
    ] {
        let mut row = json!({"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41,
            "dragged_foe_id":foe,"anger":7});
        if effect {
            row["effects"] = dragging();
        }
        let save = files(json!([row]), json!([])).load().unwrap();
        let states = imported(&save);
        assert_eq!(states.as_array().unwrap().len(), 1);
        assert_eq!(states[0]["mood"]["anger"], 7, "{foe} {effect}");
        assert_eq!(
            states[0]["pursuit"]["drag"] == foe,
            kept,
            "{foe} {effect}: {}",
            states[0]
        );
        assert_eq!(warned(&save, LOST), reported, "{foe} {effect}");
    }
}

/// An older wave save (0.209.0) must not carry `pursuit` state, and invalid
/// pursuit bounds must be rejected by `BnSave::validate()`.
#[test]
fn native_pursuit_rejects_older_wave_and_invalid_fields() {
    let f = files(
        json!([{"typeid":"mon_zombie","pos_abs":[-12,-12,0],"hp":41,"summon_time_limit":2}]),
        json!([]),
    );
    let save = f.load().unwrap();
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    assert!(old.validate().is_err());

    let mut bad_summon = serde_json::to_value(&save).unwrap();
    bad_summon["nearby"]["actors"]["states"][0]["pursuit"]["summon"] = json!(u32::MAX);
    let bad_summon: BnSave = serde_json::from_value(bad_summon).unwrap();
    assert!(bad_summon.validate().is_err());

    let mut bad_drag = serde_json::to_value(&save).unwrap();
    bad_drag["nearby"]["actors"]["states"][0]["pursuit"] = json!({"drag": 0});
    let bad_drag: BnSave = serde_json::from_value(bad_drag).unwrap();
    assert!(bad_drag.validate().is_err());

    let mut bad_wander = serde_json::to_value(&save).unwrap();
    bad_wander["nearby"]["actors"]["states"][0]["pursuit"] =
        json!({"wander": {"at": {"x": 1, "y": 1}, "left": 0}});
    let bad_wander: BnSave = serde_json::from_value(bad_wander).unwrap();
    assert!(bad_wander.validate().is_err());
}
