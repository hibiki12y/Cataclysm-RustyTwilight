use super::*;
use crate::{Calendar, Catalog, MapSpec, Survivor, UseDenial, Wave};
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
    // A job menu finds it beside the survivor, with its refusal.
    let offered = |world: &World<'_>| {
        let offers = world.nearby_offers().into_iter();
        offers
            .filter(|o| o.job.id == "cauterize_at")
            .map(|o| (o.order.pick, o.label.map(|l| l.en), o.plan.is_ok()))
            .collect::<Vec<_>>()
    };
    let row = |ok| ("iron/leg_l".into(), Some("left leg (iron)".into()), ok);
    assert_eq!(offered(&world), [row(false)]);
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
    assert_eq!(offered(&world), [row(true)]);
    world.start_work("cauterize_at", order, budget).unwrap();
    let health = world.injuries().unwrap();
    assert_eq!(health.part(BodyPart::LegL).bleeding, 0);
    assert_eq!(health.part(BodyPart::LegL).hp, 82);
    assert_eq!(health.pain(), 16);
    assert_eq!(world.grid_at(at).unwrap().stored_kj, stored - 1);
}

/// What: a cauterize action that asks for a flame needs fire and burns the wound
/// with it. Why: `flame` is true by default in BN's cauterize_actor, though all
/// items of the released data set it to false. How: use such a tool without any
/// fire, which refuses, and then with a burning item in the pack.
#[test]
fn a_cauterize_action_with_a_flame_needs_fire() {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,
                "flags":"TRANSPARENT"},
            {"type":"TOOL","id":"brand","name":"brand","symbol":"b",
                "use_action":{"type":"cauterize"}},
            {"type":"GENERIC","id":"embers","name":"embers","symbol":"e","flags":["FIRE"]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
    let mut world = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(&data)).unwrap();
    world.enable_injuries().unwrap();
    let leg = &mut world.injuries.as_mut().unwrap().parts[BodyPart::LegL.main_index()];
    (leg.bleeding, leg.bleed_seconds) = (3, 100);
    let brand = world
        .give_starting_item(data.item_kind("brand").unwrap())
        .unwrap();
    let row = |world: &World<'_>| {
        let row = world.item_uses().into_iter().find(|u| u.item == brand);
        row.map(|u| (u.slot, u.denial)).unwrap()
    };
    let (slot, denial) = row(&world);
    assert_eq!(denial, Some(UseDenial::NoFire));
    assert!(world.use_item(brand, slot).is_err());
    world
        .give_starting_item(data.item_kind("embers").unwrap())
        .unwrap();
    assert_eq!(row(&world), (slot, None));
    world.use_item(brand, slot).unwrap();
    let health = world.injuries().unwrap();
    assert_eq!(health.part(BodyPart::LegL).bleeding, 0);
    assert_eq!(health.pain(), 16);
}
