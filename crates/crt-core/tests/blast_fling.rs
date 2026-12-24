//! Forced closing of gates (`game::forced_door_closing`): damages and pushes
//! occupants aside, and keeps the gate open when an occupant cannot be pushed
//! or is huge. Earlier waves refuse to close on any occupant.

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "terrain", "id": "t_wall", "name": "wall", "symbol": "#", "move_cost": 0},
            {"type": "terrain", "id": "t_gate_ctrl", "name": "winch", "symbol": "c", "move_cost": 0},
            {"type": "terrain", "id": "t_gate_open", "name": "gate floor", "symbol": "_", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "terrain", "id": "t_gate_closed", "name": "gate", "symbol": "+", "move_cost": 0},
            {"type": "gate", "id": "test_gate", "alias": "t_gate_ctrl",
                "walls": ["t_wall"],
                "floor": "t_gate_open", "door": "t_gate_closed",
                "moves": 100, "bashing_damage": 20},
            {"type": "MONSTER", "id": "light_mob", "name": "light mob", "hp": 300, "speed": 100,
                "weight": "10 kg", "dodge": 0, "melee_dice": 0, "aggression": -5, "morale": 100,
                "flags": ["SEES"]},
            {"type": "MONSTER", "id": "huge_mob", "name": "huge mob", "hp": 300, "speed": 100,
                "volume": "1000000 ml", "weight": "500 kg", "dodge": 0, "melee_dice": 0,
                "aggression": -5, "morale": 100, "flags": ["SEES"]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn world(wave: Option<Wave>, rows: &[&str], player: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_floor",
        "terrain": {
            "#": "t_wall",
            "c": "t_gate_ctrl",
            "_": "t_gate_open",
            "+": "t_gate_closed",
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w
}

/// A closing gate damages and pushes a normal creature aside and closes; when
/// a huge creature stands in the doorway, it takes damage and the gate stays
/// open. Earlier waves refuse to close when obstructed.
#[test]
fn closing_gate_pushes_normal_creature_and_stays_open_for_huge() {
    let rows_open = ["....", "c#_.", "...."];
    let mut normal = world(Some(Wave::CURRENT), &rows_open, at(0, 0));
    normal.spawn_monster(at(2, 1), "light_mob").unwrap();
    let hp_before = normal.monsters()[0].hp;
    let open = normal.toggle_gate(at(0, 1)).unwrap();
    assert!(!open, "gate should close after pushing light_mob");
    assert_ne!(normal.monsters()[0].position, at(2, 1));
    assert!(normal.monsters()[0].hp < hp_before);

    let mut huge = world(Some(Wave::CURRENT), &rows_open, at(0, 0));
    huge.spawn_monster(at(2, 1), "huge_mob").unwrap();
    let still_open = huge.toggle_gate(at(0, 1)).unwrap();
    assert!(still_open, "gate must stay open for huge_mob");
    assert_eq!(huge.monsters()[0].position, at(2, 1));
    assert!(huge.monsters()[0].hp < 300);

    // Earlier wave refuses without damaging the creature.
    let mut old = world(
        Some(Wave::of_release("0.209.0").unwrap()),
        &rows_open,
        at(0, 0),
    );
    old.spawn_monster(at(2, 1), "light_mob").unwrap();
    assert!(old.toggle_gate(at(0, 1)).is_err());
    assert_eq!(old.monsters()[0].hp, 300);
}
