use super::*;
use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
use serde_json::json;

/// What: a furniture tool that BN examines with `use_furn_fake_item`
/// cauterizes and takes one kJ from its grid. Why: the grid soldering iron is
/// such furniture. How: order the job beside it with an empty grid, which
/// refuses, and with power, which closes the bleeding wound.
#[test]
fn furniture_with_a_fake_tool_cauterizes() {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,
                "flags":"TRANSPARENT"},
            {"type":"furniture","id":"bench","name":"bench","move_cost_mod":0,"symbol":"=",
                "required_str":5,"flags":"TRANSPARENT","examine_action":"use_furn_fake_item",
                "crafting_pseudo_item":"iron","active":["battery",{"max_stored":100}]},
            {"type":"furniture","id":"sun","name":"sun","move_cost_mod":0,"symbol":"s",
                "required_str":5,"flags":"TRANSPARENT","active":["solar",{"power":80}]},
            {"type":"TOOL","id":"iron","name":"iron","symbol":"i","charges_per_use":1,
                "use_action":{"type":"cauterize","flame":false}}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".BS"],"fill_ter":"floor","furniture":{"B":"bench","S":"sun"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(&data)).unwrap();
    world.enable_injuries().unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(calendar).unwrap();
    world.enable_settlement(calendar).unwrap();
    let leg = &mut world.injuries.as_mut().unwrap().parts[BodyPart::LegL.main_index()];
    leg.bleeding = 3;
    leg.bleed_seconds = 100;
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(Point { x: 1, y: 0 }),
        pick: "iron/leg_l".into(),
        tool: None,
        answer: Default::default(),
    };
    let budget = 1000;
    assert!(world
        .start_work("cauterize_at", order.clone(), budget)
        .is_err());
    // Ten minutes of noon sun charge the grid; the wound stays open.
    world.advance_time(60_000).unwrap();
    let leg = &mut world.injuries.as_mut().unwrap().parts[BodyPart::LegL.main_index()];
    (leg.bleeding, leg.bleed_seconds, leg.hp) = (3, 100, leg.max_hp);
    world.injuries.as_mut().unwrap().pain = 0;
    let at = Point { x: 1, y: 0 };
    let stored = world.grid_at(at).unwrap().stored_kj;
    world.start_work("cauterize_at", order, budget).unwrap();
    let health = world.injuries().unwrap();
    assert_eq!(health.part(BodyPart::LegL).bleeding, 0);
    assert_eq!(health.part(BodyPart::LegL).hp, 82);
    assert_eq!(health.pain(), 16);
    assert_eq!(world.grid_at(at).unwrap().stored_kj, stored - 1);
}
