//! Keep fitted BN clothing attached to the same physical item across owners
//! and map changes. A normal NPC wears several such garments on first spawn.
use super::*;
use crt_core::{crafting::GarmentSize, overmap::Vertical};

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn cargo(snapshot: &Value, id: u64) -> &Value {
    &snapshot["inventory"]["cargo"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["object"]["id"] == id)
        .unwrap()["object"]
}

/// Recreate the FIT tags saved by BN for an evac NPC and load the actual
/// world twice. The resident's gear must stay separate from vehicle cargo.
#[test]
fn native_records_keep_resident_fit_through_preview_and_restore() {
    let files = Files::new();
    outfit(&files, |n| {
        n["worn"] = json!([
            {"typeid":"pants_cargo","item_tags":["FIT"]},
            {"typeid":"flag_shirt","item_tags":["FIT"]},
            {"typeid":"long_undertop","item_tags":["FIT"]},
            {"typeid":"boxer_briefs","item_tags":["FIT"]},
            {"typeid":"socks_ankle","item_tags":["FIT"]},
            {"typeid":"boots_combat","item_tags":["FIT"]},
            {"typeid":"gloves_fingerless","item_tags":["FIT"]}
        ]);
    });
    let mut row = map();
    row[0]["vehicles"][0]["parts"][1]["items"] =
        json!([{"typeid":"hoodie","item_tags":["FIT","UNDERSIZE"]}]);
    files.map(&row);
    let save = files.load().unwrap();
    assert!(save.includes_native_records());
    drop(files);
    let w = start(&save);
    let gear = &w.npc(1).unwrap().gear.as_ref().unwrap().worn;
    assert_eq!(gear.len(), 7);
    let state0 = state(&w);
    let pants = cargo(&state0, gear[0]);
    assert_eq!(pants["kind"], "pants_cargo");
    assert_eq!(pants["alterations"]["fitted"], true);
    assert!(w.stored_garment_adjustments(gear[0]).unwrap().fitted);
    assert!(w.garment_adjustments(gear[0]).is_none());
    let id = w.vehicle(1).unwrap().cargo[0];
    assert!(!gear.contains(&id));
    let hoodie = cargo(&state0, id);
    assert_eq!(hoodie["kind"], "hoodie");
    assert_eq!(hoodie["alterations"]["fitted"], true);
    assert_eq!(hoodie["alterations"]["size"], json!(GarmentSize::Undersize));
    let mut restored = start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&restored), state0);
}

/// Start with two copies of the same garment on different floors. Check
/// both after crossing the stairs and restoring without the BN files.
#[test]
fn native_records_offset_each_floors_garment_ids_once() {
    let files = native_column();
    for (path, tag) in [
        (MAP, "OVERSIZE"),
        ("maps/-1.-1.-1/-1.-1.-1.map", "UNDERSIZE"),
    ] {
        let path = files.0.join(path);
        let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        row[0]["items"] = json!([3,5,[{"typeid":"hoodie","item_tags":["FIT",tag]}]]);
        fs::write(path, row.to_string()).unwrap();
    }
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    let check = |w: &World, expected| {
        let id = w
            .instances()
            .find(|it| w.item_id(it.kind) == "hoodie")
            .unwrap()
            .id;
        assert!(w.stored_garment_adjustments(id).is_none());
        let a = w.garment_adjustments(id).unwrap();
        assert!(a.fitted);
        assert_eq!(a.size, Some(expected));
        id
    };
    let big = check(&w, GarmentSize::Oversize);
    w.travel_native(Vertical::Down).unwrap();
    let small = check(&w, GarmentSize::Undersize);
    assert_ne!(big, small);
    let mut copy = layered(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(check(&copy, GarmentSize::Undersize), small);
    copy.travel_native(Vertical::Up).unwrap();
    assert_eq!(check(&copy, GarmentSize::Oversize), big);
}

/// A forged FIT on a tool and an import stripped of its item revision must
/// still fail the concrete garment checks before committing the new map.
#[test]
fn native_records_do_not_relax_fit_checks_for_unrelated_items() {
    let files = Files::new();
    let mut row = map();
    row[0]["items"] = json!([6,5,[{"typeid":"hoodie","item_tags":["FIT"]}]]);
    files.map(&row);
    let save = files.load().unwrap();
    for legacy in [false, true] {
        let mut raw = serde_json::to_value(&save).unwrap();
        if legacy {
            raw.as_object_mut().unwrap().remove("native_provision");
            raw.as_object_mut().unwrap().remove("native_records");
        } else {
            let gear = &mut raw["nearby"]["ground"][0][1][0];
            assert_eq!(gear["id"], "hoodie");
            gear["id"] = json!("hammer");
        }
        let bad: BnSave = serde_json::from_value(raw).unwrap();
        assert!(bad.build_nearby(data()).is_err());
    }
}

/// Use the exact pipe pistol and conversion found on the BN doctor. A
/// preview must accept the saved part once and keep its chamber and dirt.
#[test]
fn native_records_restore_a_residents_converted_pistol() {
    let files = Files::new();
    outfit(&files, |n| {
        n["weapon"] = json!({
            "typeid":"pipe_pistol","charges":1,"curammo":"45_acp",
            "item_vars":{"dirt":"407"},"faults":["fault_gun_dirt"],
            "contents":{"items":[{"typeid":"retool_pipe_45"}]}
        })
    });
    let save = files.load().unwrap();
    drop(files);
    let w = start(&save);
    let id = w.npc(1).unwrap().gear.as_ref().unwrap().weapon.unwrap();
    let s = state(&w);
    let rec = s["inventory"]["cargo"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["object"]["id"] == id)
        .unwrap();
    assert_eq!(rec["object"]["kind"], "pipe_pistol");
    assert_eq!(rec["gun_mods"].as_array().unwrap().len(), 1);
    assert_eq!(rec["gun_mods"][0]["kind"], "retool_pipe_45");
    assert_eq!(rec["gun_condition"]["dirt"], 407);
    assert_eq!(rec["load"], json!(["45_acp", 1]));
    let mut copy = start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), s);
}

/// A parked gun and its magazine receive new global ids. Reload below
/// ground and check the AUTO mode remains on the correct fitted rifle.
#[test]
fn native_records_keep_fire_mode_and_load_on_a_different_floor() {
    let files = native_column();
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    row[0]["items"] = json!([3,5,[{"typeid":"ar15","item_vars":{"item::mode":"AUTO","dirt":"299"},
      "contents":{"items":[{"typeid":"dias"},
        {"typeid":"stanag30","contents":{"items":[{"typeid":"223","charges":17}]}}]}}]]);
    fs::write(path, row.to_string()).unwrap();
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    w.travel_native(Vertical::Down).unwrap();
    let id = w
        .instances()
        .find(|i| w.item_id(i.kind) == "ar15")
        .unwrap()
        .id;
    let mut copy = layered(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for world in [&w, &copy] {
        assert_eq!(world.fire_mode(id), Some("AUTO"));
        assert_eq!(world.gun_condition(id).unwrap().dirt, 299);
        assert_eq!(world.gun_mods(id).count(), 1);
        let gun = world.ranged_weapon(id).unwrap();
        assert_eq!(gun.rounds, 17);
        assert_eq!(world.item_id(gun.magazine.unwrap()), "stanag30");
    }
}
