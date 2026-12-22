//! Shelter from a bile burst that a sword fight cannot set up.
use super::*;
use crate::{
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, CombatCondition, Direction, Survivor, Wave,
};

fn game(gap: u16) -> World<'static> {
    let data = checkout();
    let cell = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 12, 12, vec![cell; 144]);
    let mut w = World::new(map, Point { x: 5, y: 5 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(5).unwrap();
    w.enable_death_effects().unwrap();
    w.spawn_monster(Point { x: 5 + gap, y: 5 }, "mon_boomer_huge")
        .unwrap();
    w
}

fn effects(w: &World<'_>) -> Vec<CombatCondition> {
    w.combat_conditions().into_keys().collect()
}

/// Bile reaches the squares beside the boomer and no farther. The survivor
/// keeps clean eyes at two squares, also in a world without weather, where
/// the burst leaves no cloud.
#[test]
fn one_free_square_keeps_the_bile_away() {
    use CombatCondition::*;
    for (gap, expected) in [(1, vec![Blinded, Glowing]), (2, vec![])] {
        let mut w = game(gap);
        assert!(w.kill_monster(0));
        assert_eq!(effects(&w), expected, "{gap}");
    }
}

/// An open cart does not protect its driver. The same seat with an NBC seal
/// does.
#[test]
fn only_a_sealed_cabin_keeps_the_driver_clean() {
    use CombatCondition::*;
    for (seal, expected) in [("", vec![Blinded, Glowing]), ("NOFIELDS", vec![])] {
        let cart = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
                {"type":"vehicle_part","id":"seat","item":"frame","durability":40,
                 "flags":["BOARDABLE","CONTROLS"]},
                {"type":"vehicle_part","id":"seal","item":"frame","durability":40,
                 "flags":[seal]},
                {"type":"vehicle","id":"cart","parts":[
                    {"x":0,"y":0,"parts":["frame","seat","seal"]}
                ]}
            ])
            .to_string(),
        )
        .unwrap();
        let mut w = game(1);
        w.player = Point { x: 4, y: 5 };
        w.enable_vehicles(&cart, Calendar::default()).unwrap();
        let id = w
            .spawn_vehicle("cart", Point { x: 5, y: 5 }, Direction::East, 0)
            .unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        assert_eq!(w.player, Point { x: 5, y: 5 });
        assert!(w.kill_monster(0));
        assert_eq!(effects(&w), expected, "{seal}");
    }
}
