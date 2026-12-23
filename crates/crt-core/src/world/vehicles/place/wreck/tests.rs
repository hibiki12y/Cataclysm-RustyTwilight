use super::*;
use crate::{
    world::vehicles::{VehiclePart, FACINGS},
    Catalog, Direction, Point,
};
use serde_json::json;

fn catalogs() -> (Catalog, VehicleCatalog) {
    let item =
        |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg"});
    let battery = json!({"type":"BATTERY","id":"cell","name":"cell","volume":"1 L",
        "weight":"1 kg","capacity":100});
    let items = Catalog::from_json(&json!([item("scrap"), battery]).to_string()).unwrap();
    let part = |id: &str, item: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":item,"location":location,
            "durability":150,"flags":flags})
    };
    let parts = VehicleCatalog::from_json(
        &json!([
            part("frame", "scrap", "structure", &[]),
            part("battery", "cell", "on_battery_mount", &[]),
            part("seat", "scrap", "center", &["SEAT"]),
            part("belt", "scrap", "on_seat", &["SEATBELT"]),
        ])
        .to_string(),
    )
    .unwrap();
    (items, parts)
}

fn draft(parts: &[&str], charge: u64) -> Draft {
    let (items, data) = catalogs();
    let mut v = Vehicle::new(0, "x", "valley", Point { x: 20, y: 20 }, Direction::East);
    for id in parts {
        v.parts.push(VehiclePart::new(*id, [0, 0], 150));
    }
    v.battery_j = charge;
    Draft::of(v, &data, &items)
}

/// `mount_at` must give back the mount of every square, for all eight facings.
#[test]
fn mount_at_undoes_position() {
    for facing in FACINGS {
        let v = Vehicle::new(0, "x", "valley", Point { x: 20, y: 20 }, facing);
        for x in -6..=6 {
            for y in -6..=6 {
                assert_eq!(v.mount_at(v.position([x, y]).unwrap()), Some([x, y]));
            }
        }
    }
}

/// BN joins two vehicles only up to 250 frames together.
#[test]
fn the_limit_counts_the_frames_of_both() {
    let (_, data) = catalogs();
    let frames = |n: usize| draft(&vec!["frame"; n], 0).vehicle;
    assert!(fits(&frames(125), &frames(125), &data));
    assert!(!fits(&frames(126), &frames(125), &data));
}

/// A loss goes through the damage of the base item, so the health is 135 and not 134 after a
/// loss of 16 from 150, and a part at full damage is broken and empty.
#[test]
fn a_loss_goes_through_the_damage_of_the_item() {
    let mut v = draft(&["battery"], 100_000);
    v.hurt(0, 150, 16);
    assert_eq!((v.wear[0].damage, v.vehicle.parts[0].hp), (426, 135));
    v.hurt(0, 150, 16);
    assert_eq!((v.wear[0].damage, v.vehicle.parts[0].hp), (852, 119));
    v.hurt(0, 150, 1000);
    assert_eq!((v.wear[0].damage, v.vehicle.parts[0].hp), (4000, 0));
    assert_eq!(v.finish().battery_j, 0);
}

/// Of two parts in one location the later stays with its own charge, and a removed seat takes
/// its belt along. A second smash removes nothing more.
#[test]
fn a_smash_drops_the_doubled_parts_with_their_charge() {
    let (items, data) = catalogs();
    let mut v = draft(&["frame", "battery", "battery"], 0);
    v.wear[1].battery_j = 100_000;
    smash(&mut v, &data, &mut Random(3));
    assert_eq!(v.vehicle.parts.len(), 2);
    assert_eq!(v.wear.len(), 2);
    smash(&mut v, &data, &mut Random(4));
    assert_eq!(v.vehicle.parts.len(), 2);
    assert_eq!(v.finish().battery_j, 0);

    let mut v = draft(&["frame", "seat", "belt", "seat"], 0);
    smash(&mut v, &data, &mut Random(3));
    let kept: Vec<&str> = v.vehicle.parts.iter().map(|p| p.part.as_str()).collect();
    assert_eq!(kept, ["frame", "seat"]);
    drop(items);
}
