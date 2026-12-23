use super::*;
use crate::{Direction, Point};
use serde_json::json;

fn catalogs() -> (Catalog, VehicleCatalog) {
    let item =
        |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg"});
    let mut motor = item("motor");
    motor["faults"] = json!(["fault_belt"]);
    let items = Catalog::from_json(&json!([item("scrap"), motor]).to_string()).unwrap();
    let part = |id: &str, item: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":item,"location":"structure",
            "durability":120,"flags":flags})
    };
    let parts = VehicleCatalog::from_json(
        &json!([
            part("frame", "scrap", &[]),
            part("sealed", "scrap", &["ENGINE"]),
            part("motor", "motor", &["ENGINE"]),
        ])
        .to_string(),
    )
    .unwrap();
    (items, parts)
}

fn draft(part: &str, items: &Catalog, data: &VehicleCatalog) -> Draft {
    let mut v = Vehicle::new(0, "x", "valley", Point { x: 5, y: 5 }, Direction::East);
    v.parts
        .push(super::super::super::VehiclePart::new(part, [0, 0], 120));
    Draft::of(v, data, items)
}

/// BN rolls 4d8 for each part of a damaged vehicle: 1.7 percent break and 37.6 percent stay
/// whole. An undamaged one keeps full health. Counted over many seeds.
#[test]
fn a_lightly_damaged_part_follows_four_dice() {
    let (items, data) = catalogs();
    let (mut broken, mut whole) = (0, 0);
    for seed in 0..4096 {
        for status in [-1, 0] {
            let mut rolls = Random(seed);
            let c = Condition::roll(-1, status, &mut rolls);
            assert!((1..=7).contains(&c.fuel));
            let mut v = draft("frame", &items, &data);
            c.apply(&mut v, &data, &items, &mut rolls);
            let hp = v.vehicle.parts[0].hp;
            if status == 0 {
                assert_eq!(hp, 120);
            } else {
                broken += u32::from(hp == 0);
                whole += u32::from(hp == 120);
            }
        }
    }
    assert!((41..=102).contains(&broken), "{broken}");
    assert!((1434..=1659).contains(&whole), "{whole}");
}

/// The fuel of a disabled vehicle grows by up to 37 percent and BN does not cut the sum. A
/// vehicle without fuel stays empty.
#[test]
fn the_bonus_of_a_disabled_vehicle_is_not_cut() {
    let mut most = [0, 0];
    for seed in 0..4096 {
        let low = Condition::roll(40, 1, &mut Random(seed)).fuel;
        let full = Condition::roll(100, 1, &mut Random(seed)).fuel;
        assert!((40..=77).contains(&low) && (100..=137).contains(&full));
        most = [most[0].max(low), most[1].max(full)];
        assert_eq!(Condition::roll(0, 0, &mut Random(seed)).fuel, 0);
    }
    assert!(most[1] > 100);
}

/// A destroyed engine whose item can get no fault is broken outright. One with faults is left
/// for the faults, which CRT does not keep.
#[test]
fn a_destroyed_engine_without_faults_is_broken() {
    let (items, data) = catalogs();
    let c = Condition {
        status: -1,
        engine: true,
        ..Condition::default()
    };
    let mut kept = 0;
    for seed in 0..64 {
        let mut v = draft("sealed", &items, &data);
        c.apply(&mut v, &data, &items, &mut Random(seed));
        assert_eq!(v.vehicle.parts[0].hp, 0);
        let mut v = draft("motor", &items, &data);
        c.apply(&mut v, &data, &items, &mut Random(seed));
        kept += u32::from(v.vehicle.parts[0].hp > 0);
    }
    assert!(kept > 50);
}

/// BN shifts a battery by up to 10 percent and reads a negative amount as full. So a battery
/// with 5 percent is full in 1/4 times 5/11 of the cases.
#[test]
fn a_battery_can_be_full_by_accident() {
    let mut full = 0;
    let mut under = 0;
    for seed in 0..4096 {
        let rolls = &mut Random(seed);
        let amount = battery_charge(100, 5, rolls);
        full += u32::from(amount == 100);
        assert!(amount == 100 || amount <= 15);
        assert_eq!(battery_charge(100, 0, rolls), 0);
        assert_eq!(battery_charge(100, 100, rolls), 100);
        assert!((89..=100).contains(&battery_charge(100, 99, rolls)));
        let above = battery_charge(100, 101, rolls);
        assert!((91..=100).contains(&above));
        under += u32::from(above < 100);
    }
    assert!((389..=553).contains(&full), "{full}");
    assert!((757..=922).contains(&under), "{under}");
}

/// A tank counts BN's units of 250 ml: 40 percent of 10 l of gasoline are 3200 units. A fuel
/// rate below one fills the tank or leaves it empty.
#[test]
fn a_tank_follows_the_formula_of_bn() {
    let rolls = &mut Random(1);
    assert_eq!(tank_charge(10_000, 200, 40, 1.0, rolls), 3200);
    assert_eq!(tank_charge(10_000, 200, 100, 1.0, rolls), 8000);
    assert_eq!(tank_charge(10_000, 200, 0, 1.0, rolls), 0);
    assert_eq!(tank_charge(10_000, 1, 40, 1.0, rolls), 16);
    assert_eq!(tank_charge(10_000, 200, 40, 2.0, rolls), 6400);
    let filled = (0..1000)
        .filter(|&seed| {
            let units = tank_charge(10_000, 200, 40, 0.5, &mut Random(seed));
            assert!(units == 0 || units == 3200);
            units > 0
        })
        .count();
    assert!((450..=550).contains(&filled), "{filled}");
}

/// BN keeps the faults of an item as a set, which a copy can extend and delete from. An engine
/// item without any is broken outright by the engine roll, so the set decides.
#[test]
fn a_copied_item_can_extend_and_delete_faults() {
    let engine = |id: &str, extra: serde_json::Value| {
        let mut row = serde_json::json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L",
            "weight":"1 kg"});
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        row
    };
    let data = crate::Catalog::from_json(
        &serde_json::json!([
            engine("base", serde_json::json!({"faults":["a"]})),
            engine(
                "less",
                serde_json::json!({"copy-from":"base","delete":{"faults":["a"]}})
            ),
            engine(
                "kept",
                serde_json::json!({"copy-from":"base","extend":{"faults":[]}})
            ),
        ])
        .to_string(),
    )
    .unwrap();
    let faults = |id: &str| !data.item_definition(id).unwrap().faults.is_empty();
    assert_eq!(
        (faults("base"), faults("less"), faults("kept")),
        (true, false, true)
    );
}
