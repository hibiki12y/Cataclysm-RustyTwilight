//! Small maps isolate item transfers and the timing of treatment during combat.

use crt_core::{
    Action::{self, Step, Wait},
    Catalog,
    Direction::{East, West},
    Item::{Bandage, Bat, Battery, Cudgel, Flail, Jacket, Kevlar},
    MapSpec, Outcome, Point, World, ZombieStats, PLAYER_MAX_HP,
};
use serde_json::{json, Value};

fn catalog(extra: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records = vec![
        json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
        json!({"type":"terrain","id":"wall","copy-from":"floor","move_cost":0}),
    ];
    records.extend(extra);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

fn pack() -> Value {
    json!({
        "type":"COMESTIBLE","id":"bandages","charges":2,
        "use_action":{"type":"heal","bandages_power":2,"move_cost":250}
    })
}

fn battery() -> Value {
    json!({"type":"MAGAZINE","id":"medium_battery_cell","capacity":250})
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn world(catalog: &Catalog) -> World<'_> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows":["....#"], "fill_ter":"floor", "terrain":{"#":"wall"}
    }))
    .unwrap();
    World::new(map.build(catalog).unwrap(), p(0)).unwrap()
}

const ZOMBIE: ZombieStats = ZombieStats {
    hp: 40,
    speed: 100,
    attack_cost: 100,
    vision_night: 3,
    melee_dice: 4,
    melee_dice_sides: 1,
};

/// Ignore other item types and inherited records. The fixed mission can use a terrain-only catalog.
#[test]
fn optional_definitions_are_selected_by_type_and_id() {
    let data = catalog(vec![
        json!({"type":"MAGAZINE","id":"bandages"}),
        json!({"type":"COMESTIBLE","id":"other","copy-from":"bandages"}),
        json!({"type":"COMESTIBLE","abstract":"bandages"}),
        json!({"type":"AMMO","id":"medium_battery_cell"}),
    ])
    .unwrap();
    let mut w = world(&data);
    assert_eq!(w.battery_capacity(), None);
    assert_eq!(w.bandage_stats(), None);
    assert_eq!(w.bat_damage(), None);
    assert_eq!(w.jacket_protection(), None);
    for item in [Bat, Cudgel, Flail, Jacket, Kevlar] {
        assert!(w.place_item(p(1), item, 1).is_err());
    }
    assert!(w.place_item(p(1), Bandage, 1).is_err());
    assert_eq!(w.apply(Action::Bandage), Outcome::NoBandage);
    w.place_item(p(1), Battery, 1).unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.last_pickup(), Some(Battery));
    assert!(w.consume(Battery));
    assert!(!w.consume(Battery));
}

/// Reject missing, nonpositive or out-of-range fields with the failing entry and property.
#[test]
fn invalid_item_fields_are_actionable() {
    for (key, limit) in [
        ("capacity", u64::from(u16::MAX)),
        ("charges", u64::from(u16::MAX)),
        ("bandages_power", u64::from(u16::MAX)),
        ("move_cost", u64::from(u32::MAX)),
    ] {
        for invalid in [
            Value::Null,
            json!(-1),
            json!(0),
            json!(1.5),
            json!(limit + 1),
        ] {
            let mut record = if key == "capacity" { battery() } else { pack() };
            let values = if matches!(key, "move_cost" | "bandages_power") {
                &mut record["use_action"]
            } else {
                &mut record
            };
            if invalid.is_null() {
                values.as_object_mut().unwrap().remove(key);
            } else {
                values[key] = invalid;
            }
            let error = format!("{:#}", catalog(vec![record]).unwrap_err());
            assert!(error.contains(key) && error.contains("entry 3"), "{error}");
        }
    }
    let mut wrong = pack();
    wrong["use_action"]["type"] = json!("consume_drug");
    assert!(catalog(vec![wrong]).is_err());
    for record in [pack(), battery()] {
        let error = format!("{:#}", catalog(vec![record.clone(), record]).unwrap_err());
        assert!(
            error.contains("duplicate") && error.contains("entry 4"),
            "{error}"
        );
    }
}

/// Reject invalid stacks up front so pickup can never lose units or wrap the inventory count.
#[test]
fn placement_checks_positions_and_combined_counts() {
    let data = catalog(vec![pack()]).unwrap();
    let mut w = world(&data);
    for x in [0, 4, 5] {
        assert!(w.place_item(p(x), Battery, 1).is_err());
    }
    assert!(w.place_item(p(1), Battery, 0).is_err());
    w.place_item(p(1), Battery, u16::MAX - 1).unwrap();
    w.place_item(p(1), Bandage, u16::MAX).unwrap();
    assert!(w.place_item(p(1), Bandage, 1).is_err());
    assert!(w.place_item(p(1), Battery, 2).is_err());
    assert!(w.place_item(p(1), Jacket, 1).is_err());
    assert!(w.place_item(p(2), Battery, 2).is_err());
    assert_eq!(
        w.items_at(p(1)),
        &[
            (Battery, u32::from(u16::MAX - 1)),
            (Bandage, u32::from(u16::MAX))
        ]
    );
    w.place_item(p(2), Battery, 1).unwrap();
    w.apply(Step(East));
    assert_eq!(w.count(Bandage), u32::from(u16::MAX));
    assert!(w.place_item(p(3), Battery, 1).is_err());
    w.apply(Step(East));
    assert_eq!(w.count(Battery), u32::from(u16::MAX));
    assert!(w.consume(Battery));
    w.place_item(p(3), Battery, 1).unwrap();
    w.apply(Step(East));
    assert_eq!(w.count(Battery), u32::from(u16::MAX));
}

/// Mixed piles are picked up in one step, with the battery first even when placed last.
/// Counts from a previous pickup belong to the inventory only.
#[test]
fn mixed_piles_merge_and_transfer_in_one_action() {
    let data = catalog(vec![
        pack(),
        battery(),
        json!({"type":"GENERIC","id":"bat","bashing":9}),
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":3}),
    ])
    .unwrap();
    let mut w = world(&data);
    w.place_item(p(1), Bandage, 2).unwrap();
    for (kind, count) in [
        (Jacket, 1),
        (Bandage, 2),
        (Bat, 1),
        (Bandage, 1),
        (Battery, 1),
    ] {
        w.place_item(p(2), kind, count).unwrap();
    }
    let pile = [(Battery, 1), (Bandage, 3), (Bat, 1), (Jacket, 1)];
    assert_eq!(w.item_at(p(2)), Some(Battery));
    assert_eq!(w.items_at(p(2)), pile);
    w.apply(Step(East));
    assert_eq!(w.last_pickups(), [(Bandage, 2)]);
    let untouched = w.clone();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.elapsed_moves(), 200);
    assert!(w.items_at(p(2)).is_empty());
    assert_eq!(w.last_pickup(), Some(Battery));
    assert_eq!(w.last_pickups(), pile);
    assert_eq!(
        (
            w.count(Battery),
            w.count(Bandage),
            w.count(Bat),
            w.count(Jacket)
        ),
        (1, 5, 1, 1)
    );
    assert_eq!(untouched.items_at(p(2)), pile);
    assert_eq!(untouched.last_pickups(), [(Bandage, 2)]);
    assert_eq!(w.apply(Action::Bandage), Outcome::FullHealth);
    assert!(w.last_pickups().is_empty());
    w.apply(Step(West));
    w.apply(Step(East));
    assert!(w.last_pickups().is_empty());
    assert_eq!(w.count(Bandage), 5);
}

/// Only stepping onto a clear tile transfers a stack. The original world survives a trial run.
#[test]
fn pickup_is_once_per_stack_and_isolated_across_copies() {
    let data = catalog(vec![pack(), battery()]).unwrap();
    let mut original = world(&data);
    original.place_item(p(1), Battery, 1).unwrap();
    original.place_item(p(2), Bandage, 2).unwrap();
    original.spawn_zombie(p(1), ZOMBIE).unwrap();
    let mut w = original.clone();
    assert_eq!(w.battery_capacity(), Some(250));
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!(w.last_pickup(), None);
    assert_eq!(w.item_at(p(1)), Some(Battery));
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.last_pickup(), Some(Battery));
    assert_eq!(w.item_at(p(1)), None);
    w.apply(Step(East));
    assert_eq!(w.last_pickup(), Some(Bandage));
    assert_eq!(w.elapsed_moves(), 300);
    w.apply(Wait);
    assert_eq!(w.last_pickup(), None);
    w.apply(Step(West));
    w.apply(Step(East));
    assert_eq!(w.last_pickup(), None);
    assert_eq!((w.count(Battery), w.count(Bandage)), (1, 2));
    assert_eq!((original.count(Battery), original.count(Bandage)), (0, 0));
    assert_eq!(original.item_at(p(1)), Some(Battery));
    assert_eq!(original.item_at(p(2)), Some(Bandage));
}

/// Refusing treatment at full health or with an empty pack never consumes a turn or an item.
#[test]
fn unused_bandages_do_not_cost_time() {
    let data = catalog(vec![pack()]).unwrap();
    let mut w = world(&data);
    w.place_item(p(1), Bandage, 1).unwrap();
    w.apply(Step(East));
    w.spawn_zombie(p(2), ZOMBIE).unwrap();
    assert_eq!(w.apply(Action::Bandage), Outcome::FullHealth);
    assert_eq!((w.hp(), w.elapsed_moves(), w.count(Bandage)), (100, 100, 1));
    assert_eq!(w.last_pickup(), None);
    assert!(w.consume(Bandage));
    w.apply(Wait);
    assert_eq!(w.apply(Action::Bandage), Outcome::NoBandage);
    assert_eq!((w.hp(), w.elapsed_moves(), w.count(Bandage)), (96, 200, 0));
    assert_eq!((w.damage_taken(), w.healed()), (0, 0));
}

/// A 250-point bandage heals before attacks. The second use carries over half an enemy turn.
#[test]
fn treatment_obeys_data_and_allows_enemy_retaliation() {
    let data = catalog(vec![pack()]).unwrap();
    let mut w = world(&data);
    w.place_item(p(1), Bandage, w.bandage_stats().unwrap().charges)
        .unwrap();
    w.spawn_zombie(p(2), ZOMBIE).unwrap();
    w.apply(Step(East));
    assert_eq!(w.hp(), 96);
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    assert_eq!((w.healed(), w.damage_taken(), w.hp()), (4, 8, 92));
    assert_eq!((w.elapsed_moves(), w.count(Bandage)), (350, 1));
    w.apply(Wait);
    assert_eq!(w.healed(), 0);
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    assert_eq!((w.healed(), w.damage_taken(), w.hp()), (10, 12, 86));
    assert_eq!((w.elapsed_moves(), w.count(Bandage)), (700, 0));
}

/// Maximum power cannot overflow the HP cap. Lethal retaliation freezes the remaining supplies.
#[test]
fn death_during_treatment_freezes_inventory() {
    let mut strong = pack();
    strong["use_action"]["bandages_power"] = json!(u16::MAX);
    let data = catalog(vec![strong]).unwrap();
    let mut w = world(&data);
    assert_eq!(w.bandage_stats().unwrap().healing(), PLAYER_MAX_HP);
    w.place_item(p(1), Bandage, 2).unwrap();
    w.spawn_zombie(
        p(2),
        ZombieStats {
            melee_dice: 60,
            ..ZOMBIE
        },
    )
    .unwrap();
    w.apply(Step(East));
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    assert_eq!((w.hp(), w.healed(), w.damage_taken()), (0, 60, 100));
    assert_eq!(w.apply(Action::Bandage), Outcome::Blocked);
    assert!(!w.consume(Bandage));
    assert_eq!((w.count(Bandage), w.elapsed_moves()), (1, 350));
}

/// What: totals past 65,535 behind the gate of this rule, and the ids they
/// come from. Why: the total was 16 bits. How: two full squares are picked up,
/// one battery is dropped by id, the game is restored, and a forged pickup
/// report that is larger than a total may be is refused.
#[test]
fn a_new_campaign_counts_past_16_bits() {
    let data = catalog(vec![pack(), battery()]).unwrap();
    let mut w = world(&data);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let blank = w.clone();
    w.place_item(p(1), Battery, u16::MAX).unwrap();
    w.place_item(p(2), Battery, u16::MAX).unwrap();
    w.place_item(p(3), Bandage, u16::MAX).unwrap();
    for _ in 0..3 {
        w.apply(Step(East));
    }
    assert_eq!(w.count(Battery), 131_070);
    assert_eq!(w.count(Bandage), 65_535);
    let id = w
        .instances()
        .find(|it| it.kind == Battery && it.position.is_none())
        .unwrap()
        .id;
    let dropped = w.apply(Action::Drop {
        id,
        count: 1,
        position: w.player(),
    });
    assert!(matches!(dropped, Outcome::Dropped(_)), "{dropped:?}");
    assert_eq!(w.count(Battery), 131_069);
    let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let restore = |value: Value| {
        let mut other = blank.clone();
        other
            .restore_snapshot(&serde_json::from_value(value)?, |_| unreachable!())
            .map(|()| other)
    };
    assert_eq!(restore(snapshot).unwrap().count(Battery), 131_069);
}

/// What: an earlier campaign refuses a pickup report above 65,535. Why: the
/// report now holds 32 bits, and only the new rule may use them. How: change
/// the count in a snapshot and restore it.
#[test]
fn an_earlier_campaign_refuses_a_larger_pickup_report() {
    let data = catalog(vec![pack()]).unwrap();
    let mut w = world(&data);
    let blank = w.clone();
    w.place_item(p(1), Bandage, u16::MAX).unwrap();
    w.apply(Step(East));
    let mut snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let restore = |value: &Value| {
        blank.clone().restore_snapshot(
            &serde_json::from_value(value.clone()).unwrap(),
            |_| unreachable!(),
        )
    };
    restore(&snapshot).unwrap();
    fn forge(value: &mut Value) -> bool {
        match value {
            Value::Object(map) => {
                if let Some(count) = map.get_mut("pickups").and_then(|p| p.pointer_mut("/0/1")) {
                    *count = json!(65_536);
                    return true;
                }
                map.values_mut().any(forge)
            }
            Value::Array(rows) => rows.iter_mut().any(forge),
            _ => false,
        }
    }
    assert!(forge(&mut snapshot));
    assert!(restore(&snapshot).is_err());
}
