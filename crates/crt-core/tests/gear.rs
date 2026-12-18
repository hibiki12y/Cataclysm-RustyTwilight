//! Combat with catalog equipment and deterministic, one-sided enemy dice.

use crt_core::{
    Action::{Step, ToggleGear, Wait},
    Catalog,
    Direction::East,
    Item::{Bandage, Bat, Battery, Cudgel, Jacket, Kevlar},
    MapSpec, Outcome, Point, World,
    ZombieKind::{Basic, Decayed, Tough},
    ZombieStats,
};
use serde_json::json;

fn catalog(bashing: u16, thickness: u16) -> Catalog {
    let records = json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"GENERIC","id":"bat","bashing":bashing,"weight":"1500 g","volume":"1250 ml"},
        {"type":"GENERIC","id":"cudgel","bashing":8,"weight":"300 g","volume":"625 ml"},
        {"type":"ARMOR","id":"jacket_leather","material_thickness":thickness},
        {"type":"ARMOR","id":"kevlar","material_thickness":6},
        {"type":"MONSTER","id":"mon_zombie_rot","hp":55,"speed":100,
         "vision_night":3,"melee_dice":2,"melee_dice_sides":1},
        {"type":"MONSTER","id":"mon_zombie_tough","hp":100,"speed":85,
         "vision_night":3,"melee_dice":4,"melee_dice_sides":1,"attack_cost":115}
    ]);
    Catalog::from_json(&records.to_string()).unwrap()
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn world(data: &Catalog) -> World<'_> {
    let map: MapSpec =
        serde_json::from_value(json!({"rows":["...."], "fill_ter":"floor"})).unwrap();
    World::new(map.build(data).unwrap(), p(0)).unwrap()
}

/// Failed toggles give no free attacks. Gear on the ground still has to be picked up.
#[test]
fn absent_equipment_costs_no_time() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    w.place_item(p(1), Bat, 1).unwrap();
    w.place_item(p(2), Jacket, 1).unwrap();
    w.spawn_enemy(p(1), Decayed).unwrap();
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::MissingGear(Bat));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::MissingGear(Jacket));
    assert_eq!((w.hp(), w.elapsed_moves()), (100, 0));
    assert_eq!((w.attack_damage(), w.protection()), (40, 0));
}

/// Each toggle takes one turn and reserves just one unit, even with both slots in use.
#[test]
fn equipment_stays_in_inventory_until_stowed_and_consumed() {
    let data = catalog(17, 6);
    let mut w = world(&data);
    for (x, item) in [(1, Bat), (2, Jacket)] {
        w.place_item(p(x), item, 2).unwrap();
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(w.last_pickup(), Some(item));
    }
    assert_eq!((w.attack_damage(), w.protection()), (40, 0));
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::Wielded(Bat));
    assert_eq!(w.elapsed_moves(), 300);
    assert_eq!(w.last_pickup(), None);
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Worn(Jacket));
    assert_eq!(w.elapsed_moves(), 400);
    assert!(w.bat_equipped() && w.jacket_equipped());
    assert_eq!((w.attack_damage(), w.protection()), (57, 6));
    for item in [Bat, Jacket] {
        assert_eq!(w.count(item), 2);
        assert!(w.consume(item));
        assert!(!w.consume(item));
        assert_eq!(w.count(item), 1);
    }
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::Stowed(Bat));
    assert_eq!((w.attack_damage(), w.protection()), (40, 6));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Removed(Jacket));
    assert_eq!(w.elapsed_moves(), 600);
    assert!(!w.bat_equipped() && !w.jacket_equipped());
    assert_eq!(w.protection(), 0);
    assert!(w.consume(Bat) && w.consume(Jacket));
}

/// One turn swaps just the chosen slot. Check that only the new equipment reserves a unit,
/// and that a missing replacement or an invalid item never unequips it.
#[test]
fn gear_swaps_release_the_previous_unit_and_preserve_the_other_slot() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    for item in [Bat, Cudgel, Jacket, Kevlar, Battery] {
        w.place_item(p(1), item, 1).unwrap();
    }
    w.apply(Step(East));
    w.apply(ToggleGear(Bat));
    w.apply(ToggleGear(Jacket));
    assert_eq!(w.apply(ToggleGear(Cudgel)), Outcome::Wielded(Cudgel));
    assert_eq!((w.weapon(), w.armor()), (Some(Cudgel), Some(Jacket)));
    assert_eq!((w.attack_damage(), w.protection()), (48, 3));
    assert_eq!(w.apply(ToggleGear(Kevlar)), Outcome::Worn(Kevlar));
    assert_eq!((w.weapon(), w.armor()), (Some(Cudgel), Some(Kevlar)));
    assert_eq!((w.elapsed_moves(), w.protection()), (500, 6));
    assert!(!w.bat_equipped() && !w.jacket_equipped());
    for item in [Bat, Jacket] {
        assert!(w.consume(item));
        assert_eq!(w.apply(ToggleGear(item)), Outcome::MissingGear(item));
    }
    for item in [Battery, Bandage] {
        assert_eq!(w.apply(ToggleGear(item)), Outcome::Blocked);
    }
    assert_eq!((w.weapon(), w.armor()), (Some(Cudgel), Some(Kevlar)));
    assert!(!w.consume(Cudgel) && !w.consume(Kevlar));
    assert_eq!(w.elapsed_moves(), 500);
    assert_eq!(w.apply(ToggleGear(Cudgel)), Outcome::Stowed(Cudgel));
    assert_eq!(w.apply(ToggleGear(Kevlar)), Outcome::Removed(Kevlar));
    assert_eq!((w.weapon(), w.armor()), (None, None));
    assert_eq!(
        (w.attack_damage(), w.attack_cost(), w.protection()),
        (40, 100, 0)
    );
    assert!(w.consume(Cudgel) && w.consume(Kevlar));
}

/// A fast swing leaves both adjacent enemies short of a turn. On the killing blow
/// the survivor's remaining attacker spends the accumulated movement credit.
#[test]
fn weapon_cost_advances_living_enemies_on_hits_and_kills() {
    let data = catalog(26, 3);
    for (weapon, cost, damage, first_loss) in [(Cudgel, 80, 48, 0), (Bat, 110, 66, 4)] {
        let mut w = world(&data);
        w.place_item(p(1), weapon, 1).unwrap();
        w.apply(Step(East));
        w.apply(ToggleGear(weapon));
        for x in [0, 2] {
            w.spawn_zombie(
                p(x),
                ZombieStats {
                    hp: 90,
                    ..data.zombie_stats(Decayed).unwrap()
                },
            )
            .unwrap();
        }
        assert_eq!(w.attack_cost(), cost);
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert_eq!((w.damage_dealt(), w.damage_taken()), (damage, first_loss));
        assert_eq!(w.elapsed_moves(), 200 + u64::from(cost));
        assert_eq!(w.apply(Step(East)), Outcome::Killed);
        assert_eq!((w.damage_dealt(), w.damage_taken()), (90 - damage, 2));
        assert_eq!(w.elapsed_moves(), 200 + 2 * u64::from(cost));
        assert_eq!(w.player(), p(1));
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(w.elapsed_moves(), 300 + 2 * u64::from(cost));
    }
}

/// The new armor replaces the old reduction before the enemy's guaranteed counterattack.
#[test]
fn switching_armor_changes_the_very_next_hit() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    for item in [Jacket, Kevlar] {
        w.place_item(p(1), item, 1).unwrap();
    }
    w.apply(Step(East));
    w.apply(ToggleGear(Jacket));
    w.spawn_zombie(
        p(2),
        ZombieStats {
            melee_dice: 8,
            ..data.zombie_stats(Decayed).unwrap()
        },
    )
    .unwrap();
    for (item, blocked, lost) in [(Kevlar, 6, 2), (Jacket, 3, 5)] {
        assert_eq!(w.apply(ToggleGear(item)), Outcome::Worn(item));
        assert_eq!((w.blocked_damage(), w.damage_taken()), (blocked, lost));
    }
}

/// Picking up spare gear leaves the original equipment in use and reserves one unit of each.
#[test]
fn duplicate_gear_never_stacks_combat_bonuses() {
    let data = catalog(17, 6);
    let mut w = world(&data);
    for x in [1, 2] {
        for item in [Jacket, Bat] {
            w.place_item(p(x), item, 1).unwrap();
        }
    }
    w.apply(Step(East));
    w.apply(ToggleGear(Bat));
    w.apply(ToggleGear(Jacket));
    w.apply(Step(East));
    assert_eq!(w.last_pickups(), [(Bat, 1), (Jacket, 1)]);
    assert_eq!((w.attack_damage(), w.protection()), (57, 6));
    for item in [Bat, Jacket] {
        assert_eq!(w.count(item), 2);
        assert!(w.consume(item));
        assert!(!w.consume(item));
    }
    assert!(w.bat_equipped() && w.jacket_equipped());
    assert_eq!((w.attack_damage(), w.protection()), (57, 6));
}

/// Compare two strikes on a tough enemy, then check the kill report after removing its target.
#[test]
fn bat_adds_damage_and_records_the_victim_without_overkill() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    w.place_item(p(1), Bat, 1).unwrap();
    w.apply(Step(East));
    w.spawn_enemy(p(2), Tough).unwrap();
    let mut unarmed = w.clone();
    assert_eq!(unarmed.apply(Step(East)), Outcome::Hit);
    assert_eq!(unarmed.damage_dealt(), 40);
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::Wielded(Bat));
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!((w.last_target(), w.damage_dealt()), (Some(Tough), 66));
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!((w.last_target(), w.damage_dealt()), (Some(Tough), 34));
    assert_eq!((w.kills(), w.player()), (1, p(1)));
    w.apply(Wait);
    assert_eq!(w.last_target(), None);
}

/// Attack cost is independent of speed. An 85-speed zombie needs 115 moves for each hit.
#[test]
fn spawning_uses_the_selected_monsters_stats_and_keeps_partial_credit() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    assert!(w.spawn_enemy(p(1), Basic).is_err());
    assert!(w.spawn_enemy(p(0), Tough).is_err());
    w.spawn_enemy(p(1), Tough).unwrap();
    assert!(w.spawn_enemy(p(1), Decayed).is_err());
    assert_eq!((w.zombies()[0].kind, w.zombies()[0].hp), (Tough, 100));
    for expected in [0, 4, 4, 0, 4, 4, 4, 0] {
        w.apply(Wait);
        assert_eq!(w.damage_taken(), expected);
    }
}

/// Wearing and removing a jacket affect the same turn, including repeated and fully blocked hits.
#[test]
fn jacket_protects_per_hit_before_retaliation() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    w.place_item(p(1), Jacket, 1).unwrap();
    w.apply(Step(East));
    w.spawn_enemy(p(0), Decayed).unwrap();
    w.spawn_zombie(
        p(2),
        ZombieStats {
            speed: 230,
            ..data.zombie_stats(Tough).unwrap()
        },
    )
    .unwrap();
    assert_eq!((w.zombies()[0].kind, w.zombies()[1].kind), (Decayed, Basic));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Worn(Jacket));
    // One 2-point hit is fully stopped, and each 4-point hit gets through for 1 HP.
    assert_eq!((w.blocked_damage(), w.damage_taken(), w.hp()), (8, 2, 98));
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::MissingGear(Bat));
    assert_eq!((w.blocked_damage(), w.damage_taken(), w.hp()), (0, 0, 98));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Removed(Jacket));
    assert_eq!((w.blocked_damage(), w.damage_taken(), w.hp()), (0, 10, 88));
}

/// A lethal hit keeps the final protection report and prevents further inventory changes.
#[test]
fn lethal_retaliation_freezes_equipped_items() {
    let data = catalog(26, 3);
    let mut w = world(&data);
    w.place_item(p(1), Jacket, 1).unwrap();
    w.apply(Step(East));
    w.spawn_zombie(
        p(0),
        ZombieStats {
            melee_dice: 105,
            ..data.zombie_stats(Decayed).unwrap()
        },
    )
    .unwrap();
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Worn(Jacket));
    assert_eq!((w.blocked_damage(), w.damage_taken(), w.hp()), (3, 100, 0));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Blocked);
    assert!(w.jacket_equipped());
    assert_eq!((w.blocked_damage(), w.elapsed_moves()), (3, 200));
}

/// Maximal gear and a fast attacker cannot wrap either damage display or bypass defense.
#[test]
fn damage_and_protection_totals_saturate() {
    let data = catalog(u16::MAX, u16::MAX);
    let mut w = world(&data);
    w.place_item(p(1), Bat, 1).unwrap();
    w.place_item(p(2), Jacket, 1).unwrap();
    w.apply(Step(East));
    w.apply(Step(East));
    w.apply(ToggleGear(Bat));
    assert_eq!(w.attack_damage(), u16::MAX);
    w.spawn_zombie(
        p(3),
        ZombieStats {
            speed: u16::MAX,
            melee_dice: u8::MAX,
            ..data.zombie_stats(Decayed).unwrap()
        },
    )
    .unwrap();
    w.apply(ToggleGear(Jacket));
    assert_eq!((w.blocked_damage(), w.hp()), (u16::MAX, 100));
}
