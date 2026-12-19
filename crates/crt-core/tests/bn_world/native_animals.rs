//! Animal assignments can share a tag across a pack. The active goal
//! and its original terrain are independently validated.
use super::*;
use crt_core::community::NativeObjective;

fn pack(job: &str, kind: &str, number: u16) -> Files {
    let f = Files::new();
    edit_native(&f, "test.sav", |p| p["active_monsters"] = json!([]));
    edit_native(&f, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7]);
    });
    f.write(
        "master.gsav",
        json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":job,"npc_id":2,"player_id":1,"status":"in_progress",
            "deadline":0,"step":0,"target":[-1,-1,0]
        }]}),
    );
    let mut m = map();
    m[0]["spawns"] = json!([[kind, number, 8, 8, -1, 7, kind == "mon_dog", "NONE"]]);
    f.map(&m);
    f
}

fn terrain(f: &Files, name: &str) {
    edit_native(f, "o.-1.-1", |o| {
        o["layers"][10] = json!([["field", 32399], [name, 1]])
    });
}

/// BN selects dog locations by the house prefix. An Isherwood cabin,
/// however, has a specific terrain type with four possible rotations.
#[test]
fn native_animal_marker_requires_the_saved_terrain() {
    for (job, kind, count, valid, other) in [
        (
            "MISSION_RESCUE_DOG",
            "mon_dog",
            1,
            "house_33_west",
            "houseboat",
        ),
        (
            "MISSION_ISHERWOOD_CLAIRE_3",
            "mon_cat",
            6,
            "cabin_isherwood_east",
            "cabin",
        ),
        (
            "MISSION_ISHERWOOD_JESSE_1",
            "mon_wolf",
            7,
            "forest_thick",
            "forest",
        ),
        (
            "MISSION_ISHERWOOD_JESSE_2",
            "mon_flying_polyp",
            4,
            "forest_thick",
            "forest_thick_water",
        ),
    ] {
        let f = pack(job, kind, count);
        terrain(&f, other);
        let save = f.load().unwrap();
        assert_eq!(start(&save).native_animal_target(7), None);
        terrain(&f, valid);
        let save = f.load().unwrap();
        assert!(save.includes_native_animals());
        let world = start(&save);
        assert_eq!(world.monsters().len(), usize::from(count));
        assert_eq!(world.native_animal_target(7), Some([-1, -1, 0]));
        if job.contains("JESSE") {
            assert!(matches!(
                world.native_objective(7),
                Some(NativeObjective::Hunt { slain: 0, total: 1 })
            ));
        } else {
            assert!(matches!(
                world.native_objective(7),
                Some(NativeObjective::Ready)
            ));
        }
        if kind == "mon_dog" {
            terrain(&f, "house");
            assert_eq!(
                start(&f.load().unwrap()).native_animal_target(7),
                Some([-1, -1, 0])
            );
        }
    }
}

/// The former policy rejected several targets for a singular hunt.
/// Relabeling a playable journal as an old one must not bypass the check.
#[test]
fn native_animal_legacy_multiple_targets_remain_read_only() {
    let f = pack("MISSION_ISHERWOOD_JESSE_1", "mon_wolf", 4);
    let s = f.load().unwrap();
    let mut raw = serde_json::to_value(s).unwrap();
    before_evolution(&mut raw);
    let journal = raw["missions"].as_object_mut().unwrap();
    journal.remove("native_carriers").unwrap();
    journal.remove("native_dogs").unwrap();
    journal.remove("native_city").unwrap();
    journal.remove("native_packs").unwrap();
    journal.remove("native_animals").unwrap();
    let load = |v: &Value| serde_json::from_value::<BnSave>(v.clone()).unwrap();
    let updated = load(&raw);
    let mut w = updated.build_nearby(data()).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), updated.calendar())
        .unwrap();
    assert!(updated.populate_nearby(&mut w).is_err());
    raw["missions"]["records"]["7"]["read_only"] = json!("world target or scripted progress");
    let old = load(&raw);
    assert!(!old.includes_native_animals());
    assert!(start(&old).native_objective(7).is_none());
}
