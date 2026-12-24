//! Monsters with `EAT_FOOD` and `EAT_CROP` (`C07`, `src/monattack.cpp`).
//! Covers eating edible ground food one unit/charge at a time, respecting
//! `fun >= -20`, own eggs, and `PLANT` tiles; destroying crops with their
//! records and reverting to `base`; keeping survivor inventory untouched; and
//! wave gating.

use crt_core::{Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["TRANSPARENT","PLOWABLE","PLANTABLE"]},
            {"type":"terrain","id":"t_dirtmound","name":"dirt mound","symbol":"#","move_cost":3,"flags":["TRANSPARENT","PLANTABLE"]},
            {"type":"furniture","id":"f_plant_seed","name":"seed","symbol":".","move_cost_mod":0,
             "flags":["PLANT","GROWTH_SEED"],"plant_data":{"transform":"f_plant_seedling","base":"f_null"}},
            {"type":"furniture","id":"f_plant_seedling","name":"seedling","symbol":",","move_cost_mod":0,
             "flags":["PLANT","GROWTH_SEEDLING"],"plant_data":{"transform":"f_plant_mature","base":"f_null"}},
            {"type":"furniture","id":"f_plant_mature","name":"mature","symbol":"f","move_cost_mod":0,
             "flags":["PLANT","GROWTH_MATURE"],"plant_data":{"transform":"f_plant_harvest","base":"f_null"}},
            {"type":"furniture","id":"f_plant_harvest","name":"harvest","symbol":"F","move_cost_mod":0,
             "flags":["PLANT","GROWTH_HARVEST"],"plant_data":{"transform":"f_null","base":"f_null"}},
            {"type":"furniture","id":"f_planter","name":"planter","symbol":"T","move_cost_mod":2,"flags":["TRANSPARENT"]},
            {"type":"furniture","id":"f_planter_seed","name":"planted planter","symbol":".","move_cost_mod":2,
             "flags":["TRANSPARENT","PLANT","GROWTH_SEED"],"plant_data":{"transform":"f_planter","base":"f_planter"}},
            {"type":"COMESTIBLE","id":"apple","name":"apple","symbol":"%","comestible_type":"FOOD",
             "weight":"100 g","volume":"100 ml","calories":100,"quench":10,"fun":5},
            {"type":"COMESTIBLE","id":"berries","name":"berries","symbol":"%","comestible_type":"FOOD",
             "weight":"50 g","volume":"50 ml","calories":50,"quench":5,"fun":2,
             "charges":3,"stack_size":5,"count_by_charges":true},
            {"type":"COMESTIBLE","id":"feces","name":"feces","symbol":",","comestible_type":"FOOD",
             "weight":"50 g","volume":"50 ml","calories":1,"fun":-50},
            {"type":"COMESTIBLE","id":"own_egg","name":"egg","symbol":"o","comestible_type":"FOOD",
             "weight":"50 g","volume":"50 ml","calories":80,"fun":0},
            {"type":"COMESTIBLE","id":"corn_seed","name":"corn seed","symbol":",","comestible_type":"FOOD",
             "weight":"10 g","volume":"10 ml","calories":10,"fun":0,
             "seed_data":{"plant_name":"corn","fruit":"apple","grow":"1 day","required_flag":"PLANTABLE"}},
            {"type":"GENERIC","id":"rock","name":"rock","symbol":"*","weight":"100 g","volume":"100 ml"},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"forager","by_mood":"forager"},
            {"type":"MONSTER","id":"mon_eater","name":"eater","default_faction":"forager",
             "hp":50,"speed":100,"aggression":-100,"morale":100,"vision_day":10,"vision_night":10,
             "melee_dice":0,"volume":"1000 ml","flags":["SEES"],
             "reproduction":{"baby_egg":"own_egg","baby_count":1,"baby_timer":10},
             "special_attacks":[["EAT_FOOD",1]]},
            {"type":"MONSTER","id":"mon_cropper","name":"cropper","default_faction":"forager",
             "hp":50,"speed":100,"aggression":-100,"morale":100,"vision_day":10,"vision_night":10,
             "melee_dice":0,"volume":"1000 ml","flags":["SEES"],
             "special_attacks":[["EAT_CROP",1]]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_dirt",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_monster_tactics().unwrap();
    w
}

/// Checks that `EAT_FOOD` eats adjacent edible ground food one unit/charge
/// at a time, ignores inedible items, `fun < -20`, the monster's own egg,
/// food on a `PLANT` tile, and survivor inventory food.
#[test]
fn eat_food_eats_adjacent_ground_food_one_by_one() {
    let mut w = world(Some(Wave::CURRENT));
    let inv_apple = w.place_single_by_id(at(1, 0), "apple").unwrap();
    w.apply(Action::Pickup(inv_apple));

    let food_pos = at(3, 0);
    let mon_pos = at(2, 0);
    w.spawn_monster(mon_pos, "mon_eater").unwrap();

    // Unedible/skipped items on the same square.
    let rock = w.place_single_by_id(food_pos, "rock").unwrap();
    let feces = w.place_single_by_id(food_pos, "feces").unwrap();
    let egg = w.place_single_by_id(food_pos, "own_egg").unwrap();

    // Food on a PLANT tile is protected from carnivores.
    let plant_pos = at(1, 0);
    let seed = w.place_single_by_id(at(1, 1), "corn_seed").unwrap();
    w.apply(Action::Pickup(seed));
    w.sow(plant_pos, seed).unwrap();
    let plant_apple = w.place_single_by_id(plant_pos, "apple").unwrap();

    // Two loose apples and one 3-charge berry pile.
    let a1 = w.place_single_by_id(food_pos, "apple").unwrap();
    let a2 = w.place_single_by_id(food_pos, "apple").unwrap();
    let berries = w.place_single_by_id(food_pos, "berries").unwrap();
    assert_eq!(w.pack_charges(berries), Some(3));

    // Wait 1 second -> eats a1.
    w.apply(Action::Wait);
    assert!(w.instance(a1).is_none());
    assert!(w.instance(a2).is_some());
    assert_eq!(w.pack_charges(berries), Some(3));

    // Wait 1 second -> eats a2.
    w.apply(Action::Wait);
    assert!(w.instance(a2).is_none());
    assert_eq!(w.pack_charges(berries), Some(3));

    // Wait 1 second -> eats 1 charge of berries (3 -> 2).
    w.apply(Action::Wait);
    assert_eq!(w.pack_charges(berries), Some(2));

    // Wait 2 more seconds -> finishes berries (2 -> 1 -> gone).
    w.apply(Action::Wait);
    assert_eq!(w.pack_charges(berries), Some(1));
    w.apply(Action::Wait);
    assert!(w.instance(berries).is_none());

    // Skipped items and survivor inventory remain untouched.
    assert!(w.instance(rock).is_some());
    assert!(w.instance(feces).is_some());
    assert!(w.instance(egg).is_some());
    assert!(w.instance(plant_apple).is_some());
    assert!(w.instance(inv_apple).is_some());
}

/// Checks that `EAT_CROP` destroys an adjacent crop, removes its crop record,
/// and clears loose non-quest ground items on that tile.
#[test]
fn eat_crop_destroys_adjacent_crop_and_record() {
    let mut w = world(Some(Wave::CURRENT));
    let crop_pos = at(1, 0);
    let seed = w.place_single_by_id(at(1, 1), "corn_seed").unwrap();
    w.apply(Action::Pickup(seed));
    w.sow(crop_pos, seed).unwrap();
    assert!(w.crop_at(crop_pos).is_some());

    let loose = w.place_single_by_id(crop_pos, "rock").unwrap();
    w.spawn_monster(at(2, 0), "mon_cropper").unwrap();

    let mut eaten = false;
    for _ in 0..40 {
        w.apply(Action::Wait);
        if w.crop_at(crop_pos).is_none() {
            eaten = true;
            break;
        }
    }
    assert!(eaten, "crop should be eaten within 40 turns");
    assert!(w.map().at(crop_pos).unwrap().furniture.is_none());
    assert!(w.instance(loose).is_none());
}

/// Checks that `EAT_FOOD` does not fire in campaigns from waves before
/// `gates::COMBAT_FORAGING`.
#[test]
fn foraging_is_gated_on_wave() {
    let earlier = Wave::of_release("0.209.0").unwrap();
    let mut w = world(Some(earlier));
    let apple = w.place_single_by_id(at(6, 5), "apple").unwrap();
    w.spawn_monster(at(5, 5), "mon_eater").unwrap();
    for _ in 0..5 {
        w.apply(Action::Wait);
    }
    assert!(w.instance(apple).is_some());
}
