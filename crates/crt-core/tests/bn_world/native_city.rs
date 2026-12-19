//! Select a city by distance to its bounds. All coordinates in a native
//! overmap file are relative to that file, including on the negative side.
use super::*;

const DOG: &str = "MISSION_RESCUE_DOG";
const MOTHER: &str = "MISSION_KILL_ZOMBIE_MOM";

fn cities(f: &Files, terrain: &str) {
    let mut layers = vec![json!([["field", 32400]]); 21];
    // x=4 is in the smaller city. Only x=15 lies in the selected city.
    layers[10] = json!([
        ["field", 32224],
        ["house_01", 1],
        ["field", 10],
        [terrain, 1],
        ["field", 164]
    ]);
    f.write(
        "o.0.-1",
        json!({"layers":layers,"cities":[
            {"x":4,"y":179,"size":1},{"x":12,"y":179,"size":3}
        ]}),
    );
}

/// Test the distant larger town, a house on the inclusive boundary and
/// a prefix collision. Losing the spawn quadrant cannot move the job to
/// a different house or silently substitute the town center.
#[test]
fn native_city_selects_the_bounds_and_respects_the_house_prefix() {
    let f = super::native_packs::road();
    for terrain in ["house", "house_33_east", "houseboat"] {
        cities(&f, terrain);
        let save = f.load().unwrap();
        let expected = if terrain == "houseboat" {
            [12, -1, 0]
        } else {
            [15, -1, 0]
        };
        let sites = save.native_city_sites(42);
        assert_eq!(sites.get(DOG), Some(&expected), "{terrain}");
        assert_eq!(sites.get(MOTHER), Some(&expected), "{terrain}");
        assert_eq!(save.native_city_house(expected), terrain != "houseboat");
        assert!(save.native_city_name(42).is_some_and(|n| !n.is_empty()));
        let bytes = serde_json::to_vec(&save).unwrap();
        let copy: BnSave = serde_json::from_slice(&bytes).unwrap();
        copy.validate().unwrap();
        assert_eq!(save.native_city_name(42), copy.native_city_name(42));
        assert_eq!(sites, copy.native_city_sites(42));
    }
    cities(&f, "house_33_west");
    let p = f.0.join("maps/0.-1.0/15.-1.0.map");
    let mut chunks: Vec<Value> = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    chunks.pop();
    fs::write(p, json!(chunks).to_string()).unwrap();
    assert!(f.load().unwrap().native_city_sites(42).is_empty());
}

/// A city outside its 180×180 overmap must be rejected at import time.
/// A checkpoint may not introduce an unrelated region or an oversized radius.
#[test]
fn native_city_rejects_out_of_bounds_and_foreign_centers() {
    let f = super::native_packs::road();
    cities(&f, "house");
    let save = f.load().unwrap();
    let mut raw = serde_json::to_value(save).unwrap();
    for city in [
        json!({"center":[4,12345],"size":1}),
        json!({"center":[4,-1],"size":181}),
    ] {
        raw["missions"]["cities"][0] = city;
        let edited: BnSave = serde_json::from_value(raw.clone()).unwrap();
        assert!(edited.validate().is_err());
    }
    for (key, val) in [("x", -1), ("y", 180), ("size", 181)] {
        cities(&f, "house");
        edit_native(&f, "o.0.-1", |o| o["cities"][0][key] = json!(val));
        assert!(f.load().is_err(), "{key}");
    }
}

/// An old unassigned city job stays read-only. Reject copies that remove
/// only the version marker or forge a playable quest with no prior proof.
#[test]
fn native_city_preserves_the_previous_offer_policy() {
    let f = super::native_packs::road();
    cities(&f, "house");
    edit_native(&f, "test.sav", |s| {
        s["player"]["active_missions"] = json!([])
    });
    edit_native(&f, "o.-1.-1", |o| {
        let chat = &mut o["npcs"][0]["chatbin"];
        chat["missions"] = json!([7]);
        chat["mission_selected"] = json!(7);
    });
    for job in [DOG, MOTHER] {
        f.write("master.gsav",json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":job,"npc_id":2,"player_id":-1,
            "status":"yet_to_start","deadline":0,"target":([i32::MIN;3]),"target_npc_id":-1,"step":0
        }]}));
        let save = f.load().unwrap();
        assert!(save.includes_native_city());
        assert!(
            save.mission_info().unwrap()["records"]["7"]["read_only"].is_null(),
            "{job}"
        );
        let mut raw = serde_json::to_value(save).unwrap();
        before_evolution(&mut raw);
        let journal = raw["missions"].as_object_mut().unwrap();
        journal.remove("native_carriers").unwrap();
        journal.remove("native_dogs").unwrap();
        journal.remove("native_city").unwrap();
        let altered: BnSave = serde_json::from_value(raw.clone()).unwrap();
        assert!(altered.validate().is_err());
        raw["missions"]
            .as_object_mut()
            .unwrap()
            .remove("cities")
            .unwrap();
        let forged: BnSave = serde_json::from_value(raw.clone()).unwrap();
        let mut w = forged.build_nearby(data()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), forged.calendar())
            .unwrap();
        assert!(forged.populate_nearby(&mut w).is_err());
        raw["missions"]["records"]["7"]["read_only"] = json!("unsupported objective");
        let old: BnSave = serde_json::from_value(raw).unwrap();
        assert!(old.native_city_sites(42).is_empty());
        assert_eq!(old.native_city_name(42), None);
        assert!(start(&old).npc(1).unwrap().quest.is_none());
    }
}
