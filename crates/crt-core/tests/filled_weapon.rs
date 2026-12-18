//! A container's contents affect the next swing of that physical copy.

use crt_core::{
    Action::{Pour, Step, ToggleInstance},
    Catalog, Direction, MapSpec, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::json;

fn square(x: u16) -> Point {
    Point { x, y: 0 }
}

fn world(data: &Catalog) -> World<'_> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["...."], "fill_ter": "t_floor"
    }))
    .unwrap();
    World::new(map.build(data).unwrap(), square(0)).unwrap()
}

/// BN's rigid cup goes from 52 g to 302 g with one charge of clean water.
/// Compare raw and survivor swings as the water moves to a spare and back.
#[test]
fn pouring_after_a_step_reprices_the_wielded_cup() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let cup = data.item_kind("sippy_cup").unwrap();
    let water = data.item_kind("water_clean").unwrap();
    for (survival, empty, full) in [(false, (69, 0), (74, 0)), (true, (60, 53), (66, 68))] {
        let mut w = world(&data);
        if survival {
            w.set_survivor(Survivor::new(&data)).unwrap();
        }
        let costs = |w: &World| (w.attack_cost(), w.stamina_cost());
        w.place_item(square(1), cup, 2).unwrap();
        w.place_liquid(2, water, 1).unwrap();
        assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(cup));
        assert_eq!(costs(&w), full);
        assert_eq!(w.attack_damage(), 41);
        assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.apply(Pour { from: 2, to: 1 }), Outcome::Poured(water));
        assert_eq!(w.weapon_instance(), Some(2));
        assert_eq!(costs(&w), empty);
        assert_eq!(w.attack_damage(), 41);
        assert_eq!(w.apply(ToggleInstance(2)), Outcome::Stowed(cup));
        assert_eq!(
            (w.attack_cost_for(Some(cup)), w.stamina_cost_for(Some(cup))),
            full
        );
        assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(cup));
        assert_eq!(costs(&w), empty);
        assert_eq!(w.apply(Pour { from: 1, to: 2 }), Outcome::Poured(water));
        assert_eq!(costs(&w), full);

        // Start on a turn boundary so this short strike gets no regeneration.
        let before = w.elapsed_moves();
        assert_eq!(before % 100, 0);
        w.spawn_zombie(
            square(3),
            ZombieStats {
                hp: 80,
                speed: 1,
                vision_night: 1,
                attack_cost: 100,
                melee_dice: 1,
                melee_dice_sides: 1,
            },
        )
        .unwrap();
        assert_eq!(w.apply(Step(Direction::East)), Outcome::Hit);
        assert_eq!(w.elapsed_moves() - before, u64::from(full.0));
        if let Some(survivor) = w.survivor() {
            assert_eq!(survivor.stamina, w.stamina_max() - full.1);
        }
    }
    assert_eq!(data.weapon_stats(cup).unwrap().weight_mg, 52_000);
}

fn flexible_weapon(liquid_weight: &str) -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"GENERIC","id":"skin","weight":"400 g","volume":"50 ml","bashing":3,"rigid":false,
         "container_data":{"contains":"2500 ml","seals":true,"watertight":true}},
        {"type":"COMESTIBLE","id":"liquid","phase":"liquid","weight":liquid_weight,"volume":"2500 ml"}
    ]).to_string()).unwrap()
}

/// A filled flexible weapon grows to 2,550 ml and 1,050 g. At strength 2
/// that crosses the two-hand threshold, so the 122-point base gets no speed bonus.
#[test]
fn flexible_volume_and_mass_both_affect_the_survivors_swing() {
    let data = flexible_weapon("650 g");
    let mut w = world(&data);
    w.set_survivor(Survivor {
        strength: 2,
        ..Survivor::new(&data)
    })
    .unwrap();
    w.place_item_by_id(square(1), "skin", 1).unwrap();
    w.place_liquid(1, data.item_kind("liquid").unwrap(), 1)
        .unwrap();
    w.apply(Step(Direction::East));
    w.apply(ToggleInstance(1));
    assert_eq!((w.attack_cost(), w.stamina_cost()), (114, 132));
}

/// Filling a weapon with an extreme custom liquid must saturate its
/// swing cost and mass without wrapping either field or losing the weapon.
#[test]
fn oversized_contents_keep_the_swing_bounded() {
    let data = flexible_weapon("5000 kg");
    for survival in [false, true] {
        let mut w = world(&data);
        if survival {
            w.set_survivor(Survivor::new(&data)).unwrap();
        }
        w.place_item_by_id(square(1), "skin", 2).unwrap();
        w.place_liquid(2, data.item_kind("liquid").unwrap(), 1)
            .unwrap();
        w.apply(Step(Direction::East));
        w.apply(ToggleInstance(1));
        w.apply(Pour { from: 2, to: 1 });
        assert_eq!(w.weapon_instance(), Some(1));
        if survival {
            assert_eq!(w.stamina_cost(), u32::MAX / 16_000 + 50);
        } else {
            assert_eq!(w.attack_cost(), u32::from(u16::MAX));
        }
    }
}
