use super::*;
use crate::{character::StartingItem, Calendar, Catalog, MapSpec};
use serde_json::json;

fn data() -> Catalog {
    let furniture = |id: &str, flags: &[&str]| {
        json!({"type":"furniture","id":id,"name":id,"symbol":"#","move_cost_mod":-10,
            "required_str":-1,"flags":flags,"max_volume":"1000 L",
            "bash":{"str_min":1,"str_max":2}})
    };
    let item = |id: &str, material: &str| {
        json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg",
            "material":material})
    };
    let material = |id: &str| {
        json!({"type":"material","id":id,"name":id,"bash_resist":3,"cut_resist":4,
            "bullet_resist":3,"acid_resist":10,"elec_resist":4,"fire_resist":3,"chip_resist":0,
            "density":14,"specific_heat_liquid":0.2,"specific_heat_solid":0.2,"latent_heat":100,
            "bash_dmg_verb":"cracked","cut_dmg_verb":"scratched",
            "dmg_adj":["a","b","c","d"]})
    };
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,
                "max_volume":"1000 L"},
            furniture("f_open", &[]),
            furniture("f_case", &["SEALED"]),
            material("glass"),
            material("stone"),
            item("bottle", "glass"),
            item("rock", "stone"),
        ])
        .to_string(),
    )
    .unwrap()
}

/// BN breaks what stands on the square. Glass on it breaks in half of the cases, unless the
/// thing that breaks is sealed.
#[test]
fn a_blow_breaks_the_furniture_and_half_of_the_glass() {
    let data = data();
    let at = Point { x: 2, y: 2 };
    let broken = |furniture: &str, seed: u64| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":["...","...","..."],"fill_ter":"floor"
        }))
        .unwrap();
        let mut map = spec.build(&data).unwrap();
        let cell = Cell {
            furniture: data.furniture(furniture),
            ..map.at(at).unwrap()
        };
        map.rebuild_tile(at, cell);
        let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        for id in ["bottle", "rock"] {
            let item = StartingItem {
                id: id.into(),
                count: 1,
                ..StartingItem::default()
            };
            w.place_bn_stack(at, &[item]).unwrap();
        }
        w.clear_for_vehicle(at, &mut Random(seed));
        assert!(w.map.at(at).unwrap().furniture.is_none());
        let ids: Vec<String> = w
            .instances()
            .map(|it| w.item_id(it.kind).to_owned())
            .collect();
        assert!(ids.iter().any(|id| id == "rock"));
        !ids.iter().any(|id| id == "bottle")
    };
    let count = (0..64).filter(|&seed| broken("f_open", seed)).count();
    assert!((20..=44).contains(&count), "{count}");
    assert_eq!((0..64).filter(|&seed| broken("f_case", seed)).count(), 0);
}

/// BN searches for room for debris only in the 24x24 tile of the broken square. At x=24 the
/// first square of the 5x5 around it lies in the tile to the west.
#[test]
fn debris_stays_in_its_tile() {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":vec![".".repeat(48); 3],"fill_ter":"floor"
    }))
    .unwrap();
    let map = spec.build(&data).unwrap();
    let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
    let origin = Point { x: 24, y: 2 };
    let rock = StartingItem {
        id: "rock".into(),
        count: 1,
        ..StartingItem::default()
    };
    let ids = w.place_bn_stack(origin, &[rock]).unwrap();
    w.settle_rubble(origin, &ids, false);
    assert_eq!(
        w.instance(ids[0]).unwrap().position,
        Some(Point { x: 24, y: 0 })
    );
}
