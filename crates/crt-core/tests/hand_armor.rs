//! Glove, shield and torso slots through the same actions used by the client.

use crt_core::{
    Action::{self, Drop, Pickup, Pour, SetShieldSide, Step, ToggleGear, ToggleInstance},
    Catalog, Direction, Item, Load, MapSpec, Outcome, Point,
    Side::{Left, Right},
    Survivor, World,
};
use serde_json::json;

const START: Point = Point { x: 0, y: 0 };
const EAST: Point = Point { x: 1, y: 0 };

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"ARMOR","id":"jacket_leather","covers":["torso","arms"],"material_thickness":3,"coverage":90,
         "encumbrance":15,"storage":"1 L","volume":"4500 ml","weight":"1450 g"},
        {"type":"ARMOR","id":"gloves_leather","covers":"hands","material_thickness":1,"coverage":95,
         "encumbrance":10,"volume":"250 ml","weight":"160 g"},
        {"type":"ARMOR","id":"gauntlet_fencing","copy-from":"gloves_leather","covers":"hand_r","coverage":100,
         "encumbrance":4,"weight":"175 g","material_thickness":3},
        {"type":"ARMOR","id":"gauntlet_fencing_l","copy-from":"gauntlet_fencing","covers":"hand_l"},
        {"type":"ARMOR","id":"shield_wooden","covers":["arm_either","hand_either"],"coverage":90,"material_thickness":3,
         "encumbrance":15,"weight":"3 kg","volume":"3 L","flags":["RESTRICT_HANDS"]},
        {"type":"ARMOR","id":"shield_targe_wooden","copy-from":"shield_wooden","covers":"arm_either","coverage":55,
         "encumbrance":10,"weight":"2 kg","delete":{"flags":["RESTRICT_HANDS"]}},
        {"type":"MAGAZINE","id":"medium_battery_cell","weight":"750 g","volume":"500 ml","capacity":500},
        {"type":"GENERIC","id":"steel_plate","weight":"12 kg","volume":"3 L","bashing":6},
        {"type":"GENERIC","id":"greatclub_wood","weight":"2500 g","volume":"3 L","bashing":45,"flags":"ALWAYS_TWOHAND"},
        {"type":"GENERIC","id":"bat","weight":"1133 g","volume":"1750 ml","bashing":26},
        {"type":"GENERIC","id":"vessel","weight":"3728999 mg","volume":"500 ml","bashing":1,
         "container_data":{"contains":"2 ml","watertight":true,"seals":true}},
        {"type":"COMESTIBLE","id":"liquid","phase":"liquid","weight":"1 mg","volume":"1 ml"}
    ]).to_string()).unwrap()
}

fn world<'a>(data: &'a Catalog, manual: bool, items: &[&str]) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.set_manual_pickup(manual);
    for id in items {
        w.place_single_by_id(EAST, id).unwrap();
    }
    if !manual {
        assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    }
    w
}

fn drop_at_start(id: u64) -> Action {
    Drop {
        id,
        count: 1,
        position: START,
    }
}

fn handling(w: &World) -> (u32, u32) {
    (w.handling_cost(1).unwrap(), w.handling_cost(2).unwrap())
}

/// BN adds the less encumbered hand for a battery and both hands for a plate.
/// A fencing glove breaks the tie when choosing which arm receives the shield.
#[test]
fn changing_shield_side_affects_only_asymmetric_one_hand_tasks() {
    let data = catalog();
    let shield = data.item_kind("shield_wooden").unwrap();
    for (id, hands, first, alone, with_shield, swapped) in [
        (
            "gloves_leather",
            [10, 10],
            Left,
            (135, 270),
            (135, 285),
            (135, 285),
        ),
        (
            "gauntlet_fencing",
            [0, 4],
            Left,
            (125, 254),
            (129, 269),
            (125, 269),
        ),
        (
            "gauntlet_fencing_l",
            [4, 0],
            Right,
            (125, 254),
            (129, 269),
            (125, 269),
        ),
    ] {
        let mut w = world(
            &data,
            false,
            &["medium_battery_cell", "steel_plate", id, "shield_wooden"],
        );
        assert_eq!(handling(&w), (125, 250));
        assert_eq!(w.handling_cost(0), None);
        assert_eq!(
            w.apply(ToggleInstance(3)),
            Outcome::Worn(data.item_kind(id).unwrap())
        );
        assert_eq!([Left, Right].map(|side| w.hand_encumbrance(side)), hands);
        assert_eq!(handling(&w), alone);
        assert_eq!(w.apply(ToggleGear(shield)), Outcome::Worn(shield));
        assert_eq!(w.shield_instance(), Some(4));
        assert_eq!(w.shield_side(), Some(first));
        assert_eq!(handling(&w), with_shield);
        let before = w.elapsed_moves();
        let other = first.opposite();
        for (id, side) in [(4, first), (3, other), (0, other)] {
            assert_eq!(w.apply(SetShieldSide(id, side)), Outcome::Blocked);
        }
        assert_eq!(w.elapsed_moves(), before);
        assert_eq!(w.shield_side(), Some(first));
        assert_eq!(w.apply(SetShieldSide(4, other)), Outcome::ShieldSide(other));
        assert_eq!(w.elapsed_moves() - before, 250);
        assert_eq!(w.arm_encumbrance(first), 0);
        assert_eq!(w.arm_encumbrance(other), 15);
        assert_eq!(handling(&w), swapped);
        for (id, moves) in [(1, swapped.0), (2, swapped.1)] {
            let before = w.elapsed_moves();
            let kind = w.instance(id).unwrap().kind;
            assert_eq!(w.drop_cost(id, 1), Ok(moves));
            assert_eq!(w.apply(drop_at_start(id)), Outcome::Dropped(kind));
            assert_eq!(w.elapsed_moves() - before, u64::from(moves));
        }
        assert_eq!(w.apply(ToggleInstance(4)), Outcome::Removed(shield));
        assert_eq!(w.shield_side(), None);
        assert_eq!(w.apply(SetShieldSide(4, other)), Outcome::Blocked);
        assert_eq!(w.apply(ToggleInstance(4)), Outcome::Worn(shield));
        assert_eq!(w.shield_side(), Some(first));
    }
}

/// Manual pickups can use each empty slot before the player has pockets.
/// Once a jacket is worn, the spare gloves share its storage with a battery.
#[test]
fn swapping_a_pair_keeps_the_jacket_shield_and_weapon_in_place() {
    let data = catalog();
    let gloves = data.item_kind("gloves_leather").unwrap();
    let shield = data.item_kind("shield_wooden").unwrap();
    let mut w = world(
        &data,
        true,
        &[
            "jacket_leather",
            "gloves_leather",
            "shield_wooden",
            "bat",
            "medium_battery_cell",
            "gloves_leather",
        ],
    );
    for (id, kind) in [(2, gloves), (3, shield), (1, Item::Jacket)] {
        assert_eq!(w.pickup_preview(id), Outcome::Worn(kind));
        assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(kind));
    }
    assert_eq!(w.pickup_preview(4), Outcome::Wielded(Item::Bat));
    for (id, kind) in [(4, Item::Bat), (5, Item::Battery), (6, gloves)] {
        assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(kind));
    }
    let loaded = Load {
        weight_mg: 6_653_000,
        volume_ml: 750,
        storage_ml: 1000,
        capacity_mg: 45_000_000,
    };
    assert_eq!(w.load(), loaded);
    assert_eq!(w.gloves_instance(), Some(2));
    assert_eq!(w.gear_change(3), Outcome::NoStorage);
    assert_eq!(w.drop_cost(1, 1), Err(Outcome::NoStorage));
    assert_eq!(w.apply(ToggleInstance(6)), Outcome::Worn(gloves));
    assert_eq!(w.gloves_instance(), Some(6));
    assert_eq!(w.weapon_instance(), Some(4));
    assert_eq!(w.armor_instance(), Some(1));
    assert_eq!(w.shield_instance(), Some(3));
    assert_eq!(w.shield_side(), Some(Left));
    assert_eq!([Left, Right].map(|side| w.arm_encumbrance(side)), [30, 15]);
    assert_eq!([Left, Right].map(|side| w.hand_encumbrance(side)), [25, 10]);
    assert_eq!(w.load(), loaded);
    assert_eq!(w.gear_shortcut(gloves), Outcome::Removed(gloves));
    assert!(w.consume(gloves));
    assert_eq!(w.instance(2), None);
    assert!(!w.consume(gloves));
    assert_eq!(w.drop_cost(3, 1), Ok(250));
    assert_eq!(w.apply(drop_at_start(3)), Outcome::Dropped(shield));
    assert_eq!(w.shield_instance(), None);
    assert_eq!(w.shield_side(), None);
    assert_eq!(
        w.load(),
        Load {
            weight_mg: 3_493_000,
            volume_ml: 500,
            ..loaded
        }
    );
    assert_eq!(w.apply(drop_at_start(1)), Outcome::NoStorage);
    assert_eq!(w.apply(drop_at_start(5)), Outcome::Dropped(Item::Battery));
    assert_eq!(w.apply(drop_at_start(1)), Outcome::Dropped(Item::Jacket));
    assert_eq!(w.gloves_instance(), Some(6));
    assert_eq!(
        w.load(),
        Load {
            weight_mg: 1_293_000,
            volume_ml: 0,
            storage_ml: 0,
            ..loaded
        }
    );
}

/// Test both orders with a heavy plate and a lighter ALWAYS_TWOHAND club.
/// A failed pickup or toggle must leave the item, equipment and clock untouched.
#[test]
fn a_hand_restricting_shield_and_two_handed_weapon_cannot_share_the_hands() {
    let data = catalog();
    for weapon in ["steel_plate", "greatclub_wood"] {
        for ids in [[weapon, "shield_wooden"], ["shield_wooden", weapon]] {
            for manual in [false, true] {
                let mut w = world(&data, manual, &ids);
                let kind = data.item_kind(ids[0]).unwrap();
                let equip = if ids[0] == weapon {
                    Outcome::Wielded(kind)
                } else {
                    Outcome::Worn(kind)
                };
                if manual {
                    assert_eq!(w.pickup_preview(1), equip);
                    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(kind));
                    assert_eq!(w.pickup_preview(2), Outcome::HandsBusy);
                } else {
                    assert_eq!(w.apply(ToggleInstance(1)), equip);
                    assert_eq!(w.gear_change(2), Outcome::HandsBusy);
                }
                let state = |w: &World| {
                    (
                        w.elapsed_moves(),
                        w.load(),
                        w.instance(1),
                        w.instance(2),
                        w.shield_side(),
                    )
                };
                let before = state(&w);
                assert_eq!(
                    w.apply(if manual { Pickup(2) } else { ToggleInstance(2) }),
                    Outcome::HandsBusy
                );
                assert_eq!(state(&w), before);
                assert!(w.instance(1).unwrap().equipped);
                assert!(!w.instance(2).unwrap().equipped);
            }
        }
    }
}

/// A targe leaves both hands available. Its automatic side only considers
/// the arms, so a single left glove cannot move it to the right.
#[test]
fn the_arm_only_targe_allows_a_two_handed_weapon_in_either_order() {
    let data = catalog();
    let targe = data.item_kind("shield_targe_wooden").unwrap();
    let plate = data.item_kind("steel_plate").unwrap();
    for order in [[2, 3], [3, 2]] {
        let mut w = world(
            &data,
            false,
            &[
                "gauntlet_fencing_l",
                "steel_plate",
                "shield_targe_wooden",
                "shield_wooden",
            ],
        );
        w.apply(ToggleInstance(1));
        for id in order {
            let expected = if id == 2 {
                Outcome::Wielded(plate)
            } else {
                Outcome::Worn(targe)
            };
            assert_eq!(w.gear_change(id), expected);
            assert_eq!(w.apply(ToggleInstance(id)), expected);
        }
        assert_eq!(w.shield_side(), Some(Left));
        assert_eq!(w.arm_encumbrance(Left), 10);
        assert_eq!(w.hand_encumbrance(Left), 4);
        assert_eq!(w.handling_cost(2), Some(254));
        assert_eq!(w.apply(SetShieldSide(3, Right)), Outcome::ShieldSide(Right));
        assert_eq!(w.arm_encumbrance(Right), 10);
        assert_eq!(w.hand_encumbrance(Right), 0);
        assert_eq!(w.apply(ToggleInstance(4)), Outcome::HandsBusy);
        assert_eq!(w.shield_instance(), Some(3));
        assert_eq!(w.shield_side(), Some(Right));
        assert_eq!(w.weapon_instance(), Some(2));
    }
}

/// At strength 8 a single milligram can bring a vessel up to 33 units of
/// 113 grams. Refusing that pour must conserve both the liquid and its next id.
#[test]
fn filling_a_wielded_vessel_cannot_displace_the_shield() {
    let data = catalog();
    let mut w = world(&data, false, &["vessel", "shield_wooden", "gloves_leather"]);
    let liquid = data.item_kind("liquid").unwrap();
    let shield = data.item_kind("shield_wooden").unwrap();
    let source = w.place_single_by_id(START, "vessel").unwrap();
    let stack = w.place_liquid(source, liquid, 2).unwrap();
    for id in [1, 2, 3] {
        w.apply(ToggleInstance(id));
    }
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.shield_instance(), Some(2));
    assert_eq!(w.handling_cost(1), Some(135));
    let state = |w: &World| {
        (
            w.elapsed_moves(),
            w.load(),
            w.contents(source),
            w.contents(1),
        )
    };
    let old = state(&w);
    let pour = Pour {
        from: source,
        to: 1,
    };
    assert_eq!(w.pour_preview(source, 1), Outcome::HandsBusy);
    assert_eq!(w.apply(pour), Outcome::HandsBusy);
    assert_eq!(state(&w), old);
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Removed(shield));
    assert_eq!(w.apply(pour), Outcome::Poured(liquid));
    assert_eq!(w.contents(1).unwrap().id, stack + 1);
    assert_eq!(w.handling_cost(1), Some(145));
    assert_eq!(w.gear_change(2), Outcome::HandsBusy);
    assert_eq!(
        w.apply(Pour {
            from: 1,
            to: source
        }),
        Outcome::Poured(liquid)
    );
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Worn(shield));
}

/// Add an extreme glove penalty to the volume cost, then apply the 400-point
/// handling cap before scaling elapsed time by the overburdened survivor's speed.
#[test]
fn handling_is_capped_before_the_weight_penalty() {
    let data = Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"ARMOR","id":"gloves_leather","covers":"hands","coverage":95,"material_thickness":1,
         "encumbrance":65535,"weight":"1 kg","volume":"250 ml"},
        {"type":"GENERIC","id":"load","weight":"89 kg","volume":"10 L"}
    ]).to_string()).unwrap();
    let mut w = world(&data, false, &["gloves_leather", "load"]);
    assert_eq!(w.handling_cost(2), Some(300));
    w.apply(ToggleInstance(1));
    assert_eq!(w.load().speed(), 75);
    assert_eq!(w.handling_cost(2), Some(400));
    assert_eq!(w.drop_cost(2, 1), Ok(400));
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(drop_at_start(2)),
        Outcome::Dropped(data.item_kind("load").unwrap())
    );
    assert_eq!(w.elapsed_moves() - before, 534);
    assert_eq!(w.load().speed(), 100);
}
