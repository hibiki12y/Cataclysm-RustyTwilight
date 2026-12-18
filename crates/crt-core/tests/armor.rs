//! Each landed attack selects a body part and tests the worn item's coverage separately.

use crt_core::{
    Action::{Reach, Step, ToggleGear, Wait},
    BodyPart::{self, ArmL, ArmR, LegL, LegR, Torso},
    Catalog,
    Direction::East,
    Item::{Jacket, Kevlar},
    MapSpec, Outcome, Point, World, ZombieStats,
};
use serde_json::json;

const ATTACKER: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    attack_cost: 100,
    vision_night: 1,
    melee_dice: 5,
    melee_dice_sides: 1,
};

fn catalog(part: Option<BodyPart>, coverage: u8) -> Catalog {
    let mut records = vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"}),
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":3,"covers":["torso","arms"],"coverage":coverage}),
        json!({"type":"ARMOR","id":"kevlar","material_thickness":6,"covers":["torso"],"coverage":coverage}),
    ];
    if let Some(target) = part {
        for bp in BodyPart::ALL {
            let weight = u8::from(bp == target);
            records.push(json!({"type":"body_part","id":bp.id(),"hit_size_relative":[0,weight,0]}));
        }
    }
    Catalog::from_json(&serde_json::to_string(&records).unwrap()).unwrap()
}

fn encounter(data: &Catalog, stats: ZombieStats, seed: u64) -> World<'_> {
    let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
    let mut w = World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.seed_combat(seed);
    for item in [Jacket, Kevlar] {
        w.place_item(Point { x: 1, y: 0 }, item, 1).unwrap();
    }
    w.apply(Step(East));
    w.spawn_zombie(Point { x: 2, y: 0 }, stats).unwrap();
    w
}

/// Give one part all the weight and equip each item under attack. A jacket protects both
/// arms, while the vest only protects the torso and never blocks more than the rolled damage.
#[test]
fn coverage_applies_only_to_the_part_struck() {
    for part in BodyPart::ALL {
        let data = catalog(Some(part), 100);
        let mut w = encounter(&data, ATTACKER, 42);
        for (item, expected) in [
            (
                Jacket,
                if matches!(part, Torso | ArmL | ArmR) {
                    3
                } else {
                    0
                },
            ),
            (Kevlar, if part == Torso { 5 } else { 0 }),
        ] {
            assert_eq!(w.apply(ToggleGear(item)), Outcome::Worn(item));
            assert_eq!(w.last_hit_part(), Some(part));
            assert_eq!(w.last_hit_blocked(), expected);
            assert_eq!(w.damage_taken(), 5 - expected);
        }
    }
}

/// Seeded rolls of 1, 35 and 100 test both endpoints and an interior value. Reducing
/// coverage by one percentage point must let the same attack through.
#[test]
fn armor_intercepts_the_inclusive_coverage_roll() {
    for (seed, roll) in [(55, 1), (0, 35), (75, 100)] {
        for (coverage, prevented) in [(roll, 3), (roll - 1, 0)] {
            let data = catalog(Some(Torso), coverage);
            let mut w = encounter(&data, ATTACKER, seed);
            w.apply(ToggleGear(Jacket));
            assert_eq!(w.last_hit_blocked(), prevented);
            assert_eq!(w.hp(), 95 + prevented);
        }
    }
}

/// A fast attacker hits the torso then a leg in one turn. Both hits contribute to
/// the totals, but only the second is reported as the last hit.
#[test]
fn a_turn_tracks_the_last_hit_separately_from_total_damage() {
    let data = catalog(None, 100);
    let mut w = encounter(
        &data,
        ZombieStats {
            speed: 200,
            ..ATTACKER
        },
        0,
    );
    w.apply(ToggleGear(Kevlar));
    assert_eq!((w.blocked_damage(), w.damage_taken()), (5, 5));
    assert_eq!((w.last_hit_part(), w.last_hit_blocked()), (Some(LegL), 0));
    assert_eq!(w.apply(Reach(East)), Outcome::NoTarget);
    assert_eq!((w.last_hit_part(), w.last_hit_blocked()), (None, 0));
    assert_eq!((w.blocked_damage(), w.damage_taken()), (0, 0));
}

/// With the same seed, unarmored and armored survivors receive identical rolls.
/// Switching to the same gear later must also give identical coverage results.
#[test]
fn armor_never_shifts_the_damage_dice_or_next_hit_location() {
    let data = catalog(None, 60);
    let mut bare = encounter(
        &data,
        ZombieStats {
            melee_dice: 3,
            melee_dice_sides: 3,
            ..ATTACKER
        },
        42,
    );
    let mut armored = bare.clone();
    for (index, part) in [LegR, ArmL, ArmR, Torso, Torso, Torso]
        .into_iter()
        .enumerate()
    {
        bare.apply(if index == 3 { ToggleGear(Kevlar) } else { Wait });
        armored.apply(match index {
            0 => ToggleGear(Jacket),
            3 => ToggleGear(Kevlar),
            _ => Wait,
        });
        assert_eq!(bare.last_hit_part(), Some(part));
        assert_eq!(armored.last_hit_part(), Some(part));
        assert_eq!(
            bare.damage_taken() + bare.last_hit_blocked(),
            armored.damage_taken() + armored.last_hit_blocked()
        );
        if index == 1 {
            assert_eq!(armored.last_hit_blocked(), 3);
        } else {
            assert_eq!(bare.last_hit_blocked(), armored.last_hit_blocked());
        }
        assert_eq!(bare.last_hit_blocked() > 0, index == 3 || index == 5);
    }
}

/// Aim every hit at a known arm. Moving the shield must change which
/// attack it stops, without disabling the jacket on the other arm.
#[test]
fn a_shield_only_adds_protection_to_its_current_arm() {
    use crt_core::{Action, Action::SetShieldSide, Side};
    for (part, left, right) in [(ArmL, 5, 3), (ArmR, 3, 5), (Torso, 3, 3), (LegL, 0, 0)] {
        let mut rows = vec![
            json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"}),
            json!({"type":"ARMOR","id":"jacket_leather","material_thickness":3,"covers":["torso","arms"],"coverage":100}),
            json!({"type":"ARMOR","id":"shield_wooden","material_thickness":3,"covers":["arm_either","hand_either"],"coverage":100}),
        ];
        for target in BodyPart::ALL {
            rows.push(json!({"type":"body_part","id":target.id(),"hit_size_relative":[0,u8::from(part==target),0]}));
        }
        let data = Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        let pos = Point { x: 1, y: 0 };
        w.place_item(pos, Jacket, 1).unwrap();
        let shield = w.place_single_by_id(pos, "shield_wooden").unwrap();
        w.apply(Step(East));
        w.apply(ToggleGear(Jacket));
        w.spawn_zombie(Point { x: 2, y: 0 }, ATTACKER).unwrap();
        w.apply(Action::ToggleInstance(shield));
        assert_eq!(
            (w.shield_side(), w.last_hit_part()),
            (Some(Side::Left), Some(part))
        );
        assert_eq!(w.last_hit_blocked(), left);
        assert_eq!(
            w.apply(SetShieldSide(shield, Side::Right)),
            Outcome::ShieldSide(Side::Right)
        );
        // Both counterattacks during the 250 move change hit the new side.
        assert_eq!(w.last_hit_blocked(), right);
        assert_eq!(w.blocked_damage(), 2 * right);
        assert_eq!(w.hp(), 100 - (5 - left) - 2 * (5 - right));
    }
}

/// Gloves slow the swing, and the wooden shield removes the optional
/// two-handed speed bonus. Check both the public preview and a real blow.
#[test]
fn single_layer_previews_agree_with_worn_gear_and_paid_attacks() {
    use crt_core::{Item, Survivor};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    for (id, cost, stamina) in [
        ("gloves_leather", 99, 120),
        ("shield_wooden", 109, 150),
        ("shield_targe_wooden", 90, 140),
    ] {
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        let s = Survivor::new(&data);
        w.set_survivor(s).unwrap();
        let kind = data.item_kind(id).unwrap();
        let armor = data.armor_stats(kind);
        let weapon = data.weapon_stats(Item::Bat);
        assert_eq!(s.attack_cost(weapon, armor, w.stamina_max()), cost);
        assert_eq!(s.stamina_cost(weapon, armor), stamina);
        for item in [kind, Item::Bat] {
            w.place_item(Point { x: 1, y: 0 }, item, 1).unwrap();
        }
        w.apply(Step(East));
        w.apply(ToggleGear(kind));
        w.apply(ToggleGear(Item::Bat));
        assert_eq!((w.attack_cost(), w.stamina_cost()), (cost, stamina));
        w.spawn_zombie(Point { x: 2, y: 0 }, ATTACKER).unwrap();
        let before = w.elapsed_moves();
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert_eq!(w.elapsed_moves() - before, u64::from(cost));
        let recovery = cost / 100 * data.stamina_rules().regen;
        assert_eq!(
            w.survivor().unwrap().stamina,
            s.stamina - stamina + recovery
        );
    }
}
