//! Followers and active-mission givers saved outside the imported BN bubble
//! stay listed with their global coordinates, appear on their saved tile once
//! the player reaches that area, and omit the old record-only warning (N06).
use super::*;
use crt_core::community::{Duty, NpcAction, QuestStatus};
use crt_core::{Action, Direction, MapLibrary, Outcome};

const RECORD_ONLY: &str =
    "Followers outside the imported area are recorded but cannot accompany you.";

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

fn npc_json(id: i32, name: &str, abs: [i32; 3], attitude: i32, assigned: &[i32]) -> Value {
    json!({
        "id": id,
        "name": name,
        "abs_pos": abs,
        "myclass": "NC_NONE",
        "my_fac": "no_faction",
        "attitude": attitude,
        "str_max": 8,
        "dex_max": 8,
        "int_max": 8,
        "per_max": 8,
        "hp_cur": [84, 84, 84, 84, 84, 84],
        "hp_max": [84, 84, 84, 84, 84, 84],
        "stored_kcal": 17500,
        "stomach_kcal": 0,
        "thirst": 0,
        "fatigue": 0,
        "sleep_deprivation": 0,
        "health": 0,
        "stim": 0,
        "owed": 0,
        "inv": [],
        "worn": [],
        "weapon": null,
        "chatbin": {
            "first_topic": "TALK_NONE",
            "missions": [],
            "missions_assigned": assigned
        }
    })
}

fn setup(player: Value, master: Value, npcs: Value) -> Files {
    let files = Files::new();
    files.write("test.sav", player);
    files.write("master.gsav", master);
    files.write(
        "o.-1.-1",
        json!({
            "layers": vec![json!([["road_ew", 32400]]); 21],
            "npcs": npcs
        }),
    );
    files.map(&json!([{
        "version": 30,
        "coordinates": [-1, -1, 0],
        "terrain": [["t_floor", 144]]
    }]));
    files
}

fn import(files: &Files) -> BnSave {
    let (data, _) = checkout();
    let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap()
}

fn drawn(save: &BnSave, seed: u64) -> World<'static> {
    let (data, maps) = checkout();
    let mut w = save.build_nearby_with_seed(data, seed).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby_drawing(&mut w, maps, seed).unwrap();
    w
}

fn resumed(save: &BnSave, seed: u64, w: &World<'_>) -> World<'static> {
    let (_, maps) = checkout();
    let snapshot = w.snapshot().unwrap();
    let mut other = drawn(save, seed);
    other.redraw_native_areas(&snapshot, maps).unwrap();
    other
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    other
}

/// What: a follower saved outside the initially imported BN bubble is listed
/// with its global coordinates, removes the old record-only import warning,
/// spawns on its saved square when the neighbor area is drawn, and switches to
/// following once the player enters that area (surviving save/resume at every
/// step, including returning across the border).
#[test]
fn distant_follower_is_listed_placed_and_follows_without_record_only_warning() {
    let (_, maps) = checkout();
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([npc_json(7, "Maya", [-74, -7, 0], 3, &[])]),
    );
    let save = import(&files);
    assert!(
        !save.warnings().iter().any(|w| w == RECORD_ONLY),
        "unexpected record-only warning: {:?}",
        save.warnings()
    );

    let w = drawn(&save, 7);
    let listed = w.distant_followers();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, 7);
    assert_eq!(listed[0].name, "Maya");
    assert_eq!(listed[0].abs, [-74, -7, 0]);
    assert!(listed[0].follows);
    assert_eq!(w.npcs().count(), 0);
    // Save and resume before entering the distant area.
    let mut w = resumed(&save, 7, &w);
    assert_eq!(w.distant_followers().len(), 1);

    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    assert!(w.distant_followers().is_empty());
    let maya = w.npcs().find(|n| n.name == "Maya").expect("Maya placed");
    assert_eq!(maya.zone, "bn/-192/-72/0");
    assert_eq!(maya.position, Point { x: 118, y: 65 });
    assert_eq!(maya.duty, Duty::Guard);
    // Save and resume while Maya waits in the newly drawn parked area.
    let mut w = resumed(&save, 7, &w);

    w.travel_native_horizontal(Direction::West).unwrap();
    assert_eq!(w.active_zone(), "bn/-192/-72/0");
    let maya = w.npcs().find(|n| n.name == "Maya").unwrap();
    assert_eq!(maya.duty, Duty::Follow);
    let mut w = resumed(&save, 7, &w);

    w.travel_native_horizontal(Direction::East).unwrap();
    assert_eq!(w.active_zone(), "valley");
    let maya = w.npcs().find(|n| n.name == "Maya").unwrap();
    assert_eq!(maya.zone, "valley");
    assert_eq!(maya.duty, Duty::Follow);
}

/// What: an active-mission giver saved outside the initially imported BN bubble
/// stays listed with its coordinates and mission id, appears on its saved tile
/// when the player enters that area, and accepts mission completion.
#[test]
fn distant_quest_giver_accepts_turn_in_after_arrival() {
    let (_, maps) = checkout();
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "active_mission": 1,
                "active_missions": [1],
                "worn": [{"typeid": "backpack"}],
                "inv": [{"typeid": "american_flag"}]
            },
            "active_monsters": []
        }),
        json!({
            "next_mission_id": 2,
            "active_missions": [{
                "uid": 1,
                "status": "in_progress",
                "player_id": 1,
                "type_id": "MISSION_GET_FLAG",
                "npc_id": 9,
                "deadline": 0,
                "value": 100000,
                "item_id": "american_flag",
                "item_count": 1,
                "step": 0
            }]
        }),
        json!([npc_json(9, "Eli", [-74, -7, 0], 1, &[1])]),
    );
    let save = import(&files);
    let w = drawn(&save, 7);
    let listed = w.distant_residents();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, 9);
    assert_eq!(listed[0].name, "Eli");
    assert_eq!(listed[0].abs, [-74, -7, 0]);
    assert!(!listed[0].follows);
    assert_eq!(listed[0].quest.as_deref(), Some("MISSION_GET_FLAG"));

    let mut w = resumed(&save, 7, &w);
    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    w.travel_native_horizontal(Direction::West).unwrap();
    let eli = w.npcs().find(|n| n.name == "Eli").expect("Eli placed");
    assert_eq!(eli.position, Point { x: 118, y: 65 });
    assert_eq!(eli.duty, Duty::Guard);
    let eli_id = eli.id;
    w.interact_npc(
        eli_id,
        NpcAction::Complete {
            skills: Default::default(),
        },
    )
    .unwrap();
    let quest = w.npc(eli_id).unwrap().quest.as_ref().unwrap();
    assert_eq!(quest.status, QuestStatus::Completed);
    resumed(&save, 7, &w);
}

/// What: an equipped distant follower survives save/resume even when the
/// player creates and drops an item before drawing the neighbor area (shifting
/// `items.last_id` relative to `t = 0`), keeping her weapon, worn pack, and
/// carried item.
#[test]
fn equipped_distant_follower_resumes_after_creating_items_first() {
    let (_, maps) = checkout();
    let mut maya = npc_json(7, "Maya", [-74, -7, 0], 3, &[]);
    maya["weapon"] = json!({"typeid": "knife_combat"});
    maya["worn"] = json!([{"typeid": "backpack"}]);
    maya["inv"] = json!([{"typeid": "rag"}]);
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7],
                "worn": [{"typeid": "backpack"}],
                "inv": [{"typeid": "bandages", "charges": 4}]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([maya]),
    );
    let save = import(&files);
    let mut w = drawn(&save, 7);
    let p = w.player();
    // Split a carried stack before drawing Maya's area so `items.last_id` shifts
    // relative to `t = 0`.
    let before = w.instances().count();
    let max_id_before = w.instances().map(|it| it.id).max().unwrap_or(0);
    let pack = w
        .instances()
        .find(|it| it.position.is_none() && it.count >= 2)
        .expect("countable stack")
        .id;
    assert!(matches!(
        w.apply(Action::Drop {
            id: pack,
            count: 1,
            position: p,
        }),
        Outcome::Dropped(_)
    ));
    assert!(w.instances().count() > before);
    assert!(w.instances().map(|it| it.id).max().unwrap_or(0) > max_id_before);
    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    let maya = w.npcs().find(|n| n.name == "Maya").expect("Maya placed");
    let gear = maya.gear.as_ref().expect("Maya keeps gear");
    assert!(gear.weapon.is_some());
    assert_eq!(gear.worn.len(), 1);
    assert_eq!(gear.carried.len(), 1);
    let mut w = resumed(&save, 7, &w);
    w.travel_native_horizontal(Direction::West).unwrap();
    let maya = w.npcs().find(|n| n.name == "Maya").unwrap();
    assert_eq!(maya.duty, Duty::Follow);
    assert!(maya.gear.is_some());
    resumed(&save, 7, &w);
}

/// What: drawing two distant residents' areas in reverse coordinate order
/// (East then West) preserves both identities and resumes cleanly even though
/// `UnsavedState.areas` is sorted West before East.
#[test]
fn reverse_order_area_draws_preserve_distant_identities_on_resume() {
    let (_, maps) = checkout();
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7, 9]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([
            npc_json(7, "Maya", [-74, -7, 0], 3, &[]),
            npc_json(9, "Eli", [50, -7, 0], 3, &[])
        ]),
    );
    let save = import(&files);
    let mut w = drawn(&save, 7);
    assert_eq!(w.distant_followers().len(), 2);
    for _ in 0..54 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::East).unwrap();
    assert_eq!(w.distant_followers().len(), 1);
    assert_eq!(w.distant_followers()[0].name, "Maya");
    let mut w = resumed(&save, 7, &w);

    for _ in 0..119 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    assert!(w.distant_followers().is_empty());
    let eli = w.npcs().find(|n| n.name == "Eli").unwrap();
    let maya = w.npcs().find(|n| n.name == "Maya").unwrap();
    assert_eq!(eli.id, 1);
    assert_eq!(maya.id, 2);
    let mut w = resumed(&save, 7, &w);
    w.travel_native_horizontal(Direction::West).unwrap();
    assert_eq!(
        w.npcs().find(|n| n.name == "Maya").unwrap().duty,
        Duty::Follow
    );
    assert_eq!(
        w.npcs().find(|n| n.name == "Eli").unwrap().duty,
        Duty::Guard
    );
    resumed(&save, 7, &w);
}

/// What: an absent follower whose coordinate sits on an unsaved submap inside
/// already-imported `valley` is placed on import as `Duty::Follow` instead of
/// staying stranded in `distant`.
#[test]
fn absent_follower_on_unsaved_submap_inside_valley_is_placed_at_start() {
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([npc_json(7, "Maya", [-50, -7, 0], 3, &[])]),
    );
    let save = import(&files);
    assert!(!save.warnings().iter().any(|w| w == RECORD_ONLY));
    let w = drawn(&save, 7);
    assert!(w.distant_followers().is_empty());
    let maya = w.npcs().find(|n| n.name == "Maya").expect("Maya placed");
    assert_eq!(maya.zone, "valley");
    assert_eq!(maya.duty, Duty::Follow);
    resumed(&save, 7, &w);
}

/// What: a guarding ally listed in `player.followers` with `attitude == 0` is
/// still included in `distant_followers()` without the record-only warning and
/// remains `Duty::Guard` upon arrival in its area.
#[test]
fn guarding_follower_in_player_followers_is_listed_and_stays_guarding() {
    let (_, maps) = checkout();
    let mut sam = npc_json(7, "Sam", [-74, -7, 0], 0, &[]);
    sam["mission"] = json!(8);
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([sam]),
    );
    let save = import(&files);
    assert!(!save.warnings().iter().any(|w| w == RECORD_ONLY));
    let w = drawn(&save, 7);
    let listed = w.distant_followers();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Sam");
    assert!(!listed[0].follows);
    let mut w = resumed(&save, 7, &w);

    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    w.travel_native_horizontal(Direction::West).unwrap();
    let sam = w.npcs().find(|n| n.name == "Sam").unwrap();
    assert_eq!(sam.duty, Duty::Guard);
    resumed(&save, 7, &w);
}

/// What: tampered distant/waiting snapshots, duplicate placed+distant entries,
/// and closed-gate 0.209.0 imports/snapshots are rejected on validation or
/// restore, while missing followers still emit the record-only warning.
#[test]
fn tampered_distant_state_and_closed_gate_are_rejected() {
    let (_, maps) = checkout();
    // Missing follower (what closed-gate import leaves uncontacted) still warns.
    let missing_files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([]),
    );
    let missing_save = import(&missing_files);
    assert!(missing_save.warnings().iter().any(|w| w == RECORD_ONLY));

    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([npc_json(7, "Maya", [-74, -7, 0], 3, &[])]),
    );
    let save = import(&files);
    let mut closed: Value = serde_json::to_value(&save).unwrap();
    closed["wave"] = json!(crt_core::Wave::of_release("0.209.0").unwrap());
    let parsed: BnSave = serde_json::from_value(closed).unwrap();
    assert!(parsed.validate().is_err());

    let w = drawn(&save, 7);
    let good_distant =
        serde_json::to_value(w.snapshot().unwrap()).unwrap()["community"]["distant"].clone();
    let mut snap: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    snap["community"]["distant"][0]["abs"] = json!([-75, -7, 0]);
    let mut fresh = drawn(&save, 7);
    let parsed: Result<crt_core::WorldSnapshot, _> = serde_json::from_value(snap);
    assert!(
        parsed.is_err()
            || fresh
                .restore_snapshot(&parsed.unwrap(), |_| unreachable!())
                .is_err()
    );

    // Closed-gate 0.209.0 snapshot carrying `distant` or `waiting_followers` is rejected.
    let mut old_raw: Value = serde_json::to_value(&missing_save).unwrap();
    crate::older::rewind(&mut old_raw, "0.209.0");
    if let Some(obj) = old_raw.as_object_mut() {
        obj.remove("atlas");
    }
    let old_save: BnSave = serde_json::from_value(old_raw).unwrap();
    let old_world = drawn(&old_save, 7);
    let base_old = serde_json::to_value(old_world.snapshot().unwrap()).unwrap();
    for (field, val) in [
        ("distant", good_distant.clone()),
        ("waiting_followers", json!([1])),
    ] {
        let mut forged = base_old.clone();
        forged["community"][field] = val;
        let parsed: crt_core::WorldSnapshot = serde_json::from_value(forged).unwrap();
        let mut target = drawn(&old_save, 7);
        assert!(target
            .restore_snapshot(&parsed, |_| unreachable!())
            .is_err());
    }

    // Duplicate placed + `distant` entry, and active-zone `waiting_followers` tamper.
    let mut live = drawn(&save, 7);
    for _ in 0..65 {
        assert_eq!(live.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    live.draw_native_neighbor(maps, Direction::West).unwrap();
    let parked_snap = serde_json::to_value(live.snapshot().unwrap()).unwrap();
    let mut dup = parked_snap.clone();
    dup["community"]["distant"] = good_distant;
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(dup).unwrap();
    let mut target = drawn(&save, 7);
    target.redraw_native_areas(&parsed, maps).unwrap();
    assert!(target
        .restore_snapshot(&parsed, |_| unreachable!())
        .is_err());

    live.travel_native_horizontal(Direction::West).unwrap();
    let mut active_wait = serde_json::to_value(live.snapshot().unwrap()).unwrap();
    active_wait["community"]["waiting_followers"] = json!([1]);
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(active_wait).unwrap();
    let mut target = drawn(&save, 7);
    target.redraw_native_areas(&parsed, maps).unwrap();
    assert!(target
        .restore_snapshot(&parsed, |_| unreachable!())
        .is_err());
}

/// What: a non-follower distant quest giver placed in a parked zone cannot be
/// forged into `waiting_followers`.
#[test]
fn non_follower_in_waiting_followers_is_rejected() {
    let (_, maps) = checkout();
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "active_mission": 1,
                "active_missions": [1]
            },
            "active_monsters": []
        }),
        json!({
            "next_mission_id": 2,
            "active_missions": [{
                "uid": 1,
                "status": "in_progress",
                "player_id": 1,
                "type_id": "MISSION_GET_FLAG",
                "npc_id": 9,
                "deadline": 0,
                "value": 100000,
                "item_id": "american_flag",
                "item_count": 1,
                "step": 0
            }]
        }),
        json!([npc_json(9, "Eli", [-74, -7, 0], 1, &[1])]),
    );
    let save = import(&files);
    let mut live = drawn(&save, 7);
    for _ in 0..65 {
        assert_eq!(live.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    live.draw_native_neighbor(maps, Direction::West).unwrap();
    let mut forged = serde_json::to_value(live.snapshot().unwrap()).unwrap();
    forged["community"]["waiting_followers"] = json!([1]);
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(forged).unwrap();
    let mut target = drawn(&save, 7);
    target.redraw_native_areas(&parsed, maps).unwrap();
    assert!(target
        .restore_snapshot(&parsed, |_| unreachable!())
        .is_err());
}

/// What: a placed distant follower whose strength is altered without being
/// exchanged via direct control is rejected on snapshot restore, and taking
/// control of a BN import with imported effect records stays gated (`Effects`).
#[test]
fn placed_distant_follower_rejects_unexchanged_strength_change() {
    let (_, maps) = checkout();
    let mut maya = npc_json(7, "Maya", [-74, -7, 0], 3, &[]);
    maya["str_max"] = json!(10);
    let files = setup(
        json!({
            "turn": 123,
            "player": {
                "id": 1,
                "name": "Explorer",
                "abs_pos": [-7, -7, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "followers": [7]
            },
            "active_monsters": []
        }),
        json!({"active_missions": []}),
        json!([maya]),
    );
    let save = import(&files);
    let mut w = drawn(&save, 7);
    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    w.travel_native_horizontal(Direction::West).unwrap();
    let maya_id = w.npcs().find(|n| n.name == "Maya").expect("Maya").id;
    assert_eq!(
        w.control_npc(maya_id),
        Err(crt_core::community::ControlRefusal::Effects)
    );
    let mut forged: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["community"]["npcs"][0]["strength"] = json!(12);
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(forged).unwrap();
    let mut target = drawn(&save, 7);
    target.redraw_native_areas(&parsed, maps).unwrap();
    assert!(target
        .restore_snapshot(&parsed, |_| unreachable!())
        .is_err());
}
