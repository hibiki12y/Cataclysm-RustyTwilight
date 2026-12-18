//! Check when a successful strike applies wear and which costs it pays.

use crt_core::{
    Action::{self, Reach, Step, ToggleInstance, Wait},
    Catalog,
    Direction::{East, West},
    Item, MapSpec, Outcome, Point, Survivor, WeaponWear, WeaponWearEvent, World, ZombieStats,
};
use serde_json::json;

fn arena() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"material","id":"wood","chip_resist":10},
        {"type":"GENERIC","id":"bat","bashing":26,"material":"wood","flags":["DURABLE_MELEE","REACH_ATTACK"],
         "volume":"1750 ml","weight":"1133 g"}
    ]).to_string()).unwrap()
}

fn start(data: &Catalog, seed: u64, mode: WeaponWear) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(seed);
    w.set_weapon_wear(mode);
    w.place_item(Point { x: 1, y: 0 }, Item::Bat, 2).unwrap();
    w.apply(Step(East));
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(Item::Bat));
    w
}

fn target(w: &mut World, hp: u16, speed: u16) {
    w.spawn_zombie(
        Point { x: 2, y: 0 },
        ZombieStats {
            hp,
            speed,
            vision_night: 2,
            melee_dice: 1,
            melee_dice_sides: 6,
            attack_cost: 100,
        },
    )
    .unwrap();
}

/// A missed reach does not wear the bat. Mix adjacent and reach strikes
/// against a durable target and check the fifth strike before the bat vanishes.
#[test]
fn breaking_blow_still_uses_the_wielded_bat() {
    let data = arena();
    let mut w = start(&data, 42, WeaponWear::Always);
    assert_eq!(w.apply(Reach(West)), Outcome::NoTarget);
    assert_eq!(w.weapon_condition(2).unwrap().damage, 0);
    assert_eq!(w.last_weapon_wear(), None);
    target(&mut w, 500, 1);
    for (i, damage) in [66, 63, 60, 58, 55].into_iter().enumerate() {
        let action = if i % 2 == 0 { Reach(East) } else { Step(East) };
        let before = w.elapsed_moves();
        let stamina = w.survivor().unwrap().stamina;
        let burn = w.stamina_cost();
        let elapsed = w.attack_cost();
        assert_eq!(w.attack_damage_for(Some(Item::Bat)), damage);
        assert_eq!(w.apply(action), Outcome::Hit);
        assert_eq!(w.damage_dealt(), damage);
        assert_eq!(w.elapsed_moves() - before, u64::from(elapsed));
        let regen = (w.elapsed_moves() / 100 - before / 100) as u32 * data.stamina_rules().regen;
        assert_eq!(w.survivor().unwrap().stamina, stamina - burn + regen);
        assert_eq!(
            w.last_weapon_wear(),
            Some(WeaponWearEvent {
                id: 2,
                kind: Item::Bat,
                destroyed: i == 4
            })
        );
        assert_eq!(w.weapon_condition(1).unwrap().damage, 0);
    }
    assert!(w.instance(2).is_none());
    assert_eq!(w.count(Item::Bat), 1);
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.load().weight_mg, 1_133_000);
    assert_eq!((w.attack_damage(), w.reach()), (40, 1));
    assert_eq!(w.apply(Reach(East)), Outcome::NoTarget);
    assert_eq!(w.last_weapon_wear(), None);
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!(w.damage_dealt(), 40);
    assert_eq!(
        w.apply(Action::ToggleGear(Item::Bat)),
        Outcome::Wielded(Item::Bat)
    );
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.attack_damage(), 66);
}

/// Seed 46 wears a durable wooden bat on the second hit. Enabling this
/// roll must not shift the zombie's damage dice or its choice of body part.
#[test]
fn wear_uses_a_separate_stream_and_counts_killing_hits() {
    let data = arena();
    let mut normal = start(&data, 46, WeaponWear::Normal);
    let mut off = start(&data, 46, WeaponWear::Off);
    for world in [&mut normal, &mut off] {
        target(world, 80, 100);
    }
    for action in [Reach(West), Wait, Step(East), Step(East)] {
        let outcome = normal.apply(action);
        assert_eq!(outcome, off.apply(action));
        assert_eq!(normal.hp(), off.hp());
        assert_eq!(normal.last_hit_part(), off.last_hit_part());
        assert_eq!(normal.survivor(), off.survivor());
        assert_eq!(
            normal.last_weapon_wear().is_some(),
            outcome == Outcome::Killed
        );
        assert!(off.last_weapon_wear().is_none());
    }
    assert_eq!(normal.kills(), 1);
    assert_eq!(normal.weapon_condition(2).unwrap().damage, 1);
    assert_eq!(normal.attack_damage(), 63);
    assert_eq!(off.attack_damage(), 66);
    normal.apply(Wait);
    assert!(normal.last_weapon_wear().is_none());
}
