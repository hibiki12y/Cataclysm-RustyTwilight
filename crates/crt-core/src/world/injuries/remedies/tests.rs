use super::*;
use crate::world::disease::WoundCare;
use crate::world::work::{Work, WorkEnd};
use crate::{Calendar, Catalog, MapSpec, Survivor, UseDenial, Wave};
use serde_json::json;

/// A bleeding survivor beside a grid soldering iron with an empty grid.
fn bench() -> (World<'static>, Order) {
    let data: &'static Catalog = Box::leak(Box::new(
        Catalog::from_json(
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
        .unwrap(),
    ));
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".BS"],"fill_ter":"floor","furniture":{"B":"bench","S":"sun"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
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
    (world, order)
}

/// What: a furniture tool that BN examines with `use_furn_fake_item`
/// cauterizes and takes one kJ from its grid. Why: the grid soldering iron is
/// such furniture. How: order the job beside it with an empty grid, which
/// refuses, and with power, which closes the bleeding wound.
#[test]
fn furniture_with_a_fake_tool_cauterizes() {
    let (mut world, order) = bench();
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
    let report = world.start_work("cauterize_at", order, budget).unwrap();
    // The burn's own pain does not end the job: it takes the rest of the turn.
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(report.moves > 0 && world.current_work().is_none());
    assert_eq!(world.elapsed_moves() % 100, 0);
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
            {"type":"TOOL","id":"lighter","name":"lighter","symbol":"l","flags":["FIRESTARTER"],
                "max_charges":9,"initial_charges":9},
            {"type":"GENERIC","id":"embers","name":"embers","symbol":"e","flags":["FIRE"]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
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
    let mut lit = world.clone();
    let lighter = lit
        .give_starting_item(data.item_kind("lighter").unwrap())
        .unwrap();
    lit.use_item(brand, slot).unwrap();
    assert_eq!(lit.tool_charges(lighter), Some(5));
    world
        .give_starting_item(data.item_kind("embers").unwrap())
        .unwrap();
    assert_eq!(row(&world), (slot, None));
    world.use_item(brand, slot).unwrap();
    let health = world.injuries().unwrap();
    assert_eq!(health.part(BodyPart::LegL).bleeding, 0);
    assert_eq!(health.pain(), 16);
}

/// What: a saved cauterization that play cannot write is refused. Why: restore
/// must not accept a job that only lets time pass. How: pause the real job and
/// change one value of its record at a time.
#[test]
fn a_changed_cauterization_record_is_refused() {
    let (mut world, order) = bench();
    // Ten minutes of noon sun charge the grid.
    world.advance_time(60_000).unwrap();
    let leg = &mut world.injuries.as_mut().unwrap().parts[BodyPart::LegL.main_index()];
    (leg.bleeding, leg.bleed_seconds, leg.hp) = (3, 100, leg.max_hp);
    world.injuries.as_mut().unwrap().pain = 0;
    world.start_work("cauterize_at", order, 1).unwrap();
    let good = world.current_work().unwrap().clone();
    let check = |work: &Work| (CAUTERIZE_AT.check)(&world, work);
    check(&good).unwrap();
    let edits: [fn(&mut Work); 5] = [
        |w| w.order.target = Target::Here,
        |w| w.order.pick = "x".into(),
        |w| w.order.pick = "iron/nothing".into(),
        |w| w.total = 100_000,
        |w| w.order.answer = Answer::Amount(1),
    ];
    for edit in edits {
        let mut bad = good.clone();
        edit(&mut bad);
        assert!(check(&bad).is_err());
    }
}

/// What: the last second of a disinfection without a counter still heals. Why:
/// a timer that ends now counts with intensity 1. How: heal very fast, at the
/// second of a regeneration, with one second left.
#[test]
fn a_disinfection_in_its_last_second_heals() {
    let (mut world, _) = bench();
    let mut care = world.care().unwrap();
    care.factor = 100_000.;
    let rules = *world.map.catalog().injury_rules();
    let health = world.injuries.as_mut().unwrap();
    let arm = &mut health.parts[BodyPart::ArmL.main_index()];
    (arm.hp, arm.disinfected_seconds) = (30, 1);
    let mut wounds = WoundCare::new(None, false, 0);
    health.tick_care(
        1,
        300,
        &rules,
        &care,
        &mut world.injury_rolls,
        &mut wounds,
        &mut Vec::new(),
    );
    assert!(health.part(BodyPart::ArmL).hp > 30);
}

/// What: healing all parts counts for the day. Why: BN's healall adds to the
/// healed total, so no midnight point follows. How: heal and read the marks.
#[test]
fn healing_all_parts_counts_for_the_day() {
    let (mut world, _) = bench();
    world.heal_parts(5, true);
    assert_eq!(world.injuries().unwrap().mended, 63);
}

/// A new survivor of the released data with one trait and an arm splint.
fn splinter(trait_id: &str) -> (World<'static>, u64) {
    let data = crate::catalog::checkout::data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world.enable_mutations(&[trait_id]).unwrap();
    let splint = world
        .give_starting_item(data.item_kind("arm_splint").unwrap())
        .unwrap();
    (world, splint)
}

fn break_right_arm(world: &mut World<'_>) {
    let arm = &mut world.injuries.as_mut().unwrap().parts[BodyPart::ArmR.main_index()];
    (arm.hp, arm.fractured) = (0, true);
}

/// What: a TINY survivor needs 1400 moves for an arm splint. Why: BN doubles
/// the encumbrance for a TINY wearer, not the volume. How: ask for the time.
#[test]
fn a_tiny_wearer_pays_for_the_encumbrance_only() {
    let (mut world, splint) = splinter("SMALL2");
    world.enable_repair_outcomes(1).unwrap();
    world.enable_tailoring_adjustments().unwrap();
    world.enable_garment_sizing().unwrap();
    break_right_arm(&mut world);
    assert_eq!(world.splint_moves(splint), Some(1400));
}

/// What: a save that puts a splint on a survivor whose mutations forbid it is
/// refused. Why: play refuses the splint and garments get the same check. How:
/// force the splint onto a HUGE survivor, save and restore.
#[test]
fn a_forbidden_splint_is_not_restored() {
    let start = || {
        let (mut world, splint) = splinter("HUGE");
        world.enable_mutation_progression().unwrap();
        world.enable_mutation_powers().unwrap();
        world.enable_smart_purification().unwrap();
        (world, splint)
    };
    let (mut world, splint) = start();
    break_right_arm(&mut world);
    let kind = world.instance(splint).unwrap().kind;
    assert!(world.mutation_blocks_gear(kind));
    world.sync_injuries();
    let mut state = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    let restore = |state: &serde_json::Value| {
        let (mut fresh, _) = start();
        let state = serde_json::from_value(state.clone()).unwrap();
        fresh.restore_snapshot(&state, |_| unreachable!())
    };
    restore(&state).unwrap();
    state["inventory"]["splints"] = json!([{"item": splint, "limb": "arm_r"}]);
    let refused = restore(&state).unwrap_err();
    assert!(
        format!("{refused:#}").contains("invalid worn splint"),
        "{refused:#}"
    );
}
