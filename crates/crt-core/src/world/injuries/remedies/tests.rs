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
    let mut care = world.care(true).unwrap();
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

/// Checks: `disinfectant_count`, `disinfectant_choice`, `carried_remedy_use`,
/// and `carried_remedy_denial` find both liquid disinfectants inside carried
/// vessels (`LIQUID_SLOT`) and solid disinfectants, rank stronger disinfectants
/// ahead of weaker ones, leave edible water bottles alone, and stay disabled
/// in closed-wave `0.209.0` games.
/// Why: guards against `LPB-04` where carried `antiseptic` could not be applied
/// from `F` or `;` and against regressing `0.209.0` saves/replays.
/// How: give a `Wave::CURRENT` survivor bottled `saline`, bottled
/// `disinfectant`, solid `bfipowder`, and bottled `water`; inspect counts,
/// choice ranking, remedy slots, snapshot round-trip after applying to a bite,
/// and compare against a `0.209.0` world with bottled `disinfectant`.
#[test]
fn carried_disinfectants_rank_apply_and_respect_wave_gate() {
    let data = crate::catalog::checkout::data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();

    let saline = world
        .give_starting_item(data.item_kind("saline").unwrap())
        .unwrap();
    let water_bottle = world
        .give_starting_item(data.item_kind("bottle_plastic").unwrap())
        .unwrap();
    world
        .fill_empty_vessel(water_bottle, data.item_kind("water_clean").unwrap(), 2)
        .unwrap();
    assert!(world.carried_remedy_use(water_bottle).is_none());
    let (saline_slot, saline_kind, _) = world.carried_remedy_use(saline).unwrap();
    assert!(saline_slot < super::LIQUID_SLOT);
    assert_eq!(world.item_id(saline_kind), "saline");
    assert_eq!(world.disinfectant_count(), 5);
    assert_eq!(
        world.carried_remedy_denial(saline, saline_slot),
        Some(UseDenial::NoPartHelped)
    );

    let bottle = world
        .give_starting_item(data.item_kind("bottle_plastic").unwrap())
        .unwrap();
    world
        .fill_empty_vessel(bottle, data.item_kind("disinfectant").unwrap(), 10)
        .unwrap();
    let direct = world
        .give_starting_item(data.item_kind("disinfectant").unwrap())
        .unwrap();
    let powder = world
        .give_starting_item(data.item_kind("bfipowder").unwrap())
        .unwrap();
    assert_eq!(world.disinfectant_count(), 5 + 10 + 10 + 4);
    let (chosen_id, chosen_slot, chosen_kind, chosen_action) = world.disinfectant_choice().unwrap();
    // Both `bfipowder` and `disinfectant` have 95% bite cure & disinfect 4;
    // lexicographical tie-break selects `bfipowder` first.
    assert_eq!(chosen_id, powder);
    assert!(chosen_slot < super::LIQUID_SLOT);
    assert_eq!(world.item_id(chosen_kind), "bfipowder");
    assert!(world
        .remedy_elapsed_cost(chosen_kind, chosen_action)
        .is_some_and(|c| c >= 350));

    let (direct_slot, direct_kind, _) = world.carried_remedy_use(direct).unwrap();
    assert!(direct_slot < super::LIQUID_SLOT);
    assert_eq!(world.item_id(direct_kind), "disinfectant");

    let (liq_slot, liq_kind, liq_action) = world.carried_remedy_use(bottle).unwrap();
    assert!(liq_slot >= super::LIQUID_SLOT);
    assert_eq!(world.item_id(liq_kind), "disinfectant");
    assert_eq!(world.remedy_healing(liq_action, BodyPart::ArmL), 0);

    world
        .injure_with(BodyPart::ArmL, 8, crate::InjuryKind::Bite)
        .unwrap();
    assert!(world.carried_remedy_denial(bottle, liq_slot).is_none());
    let report = world
        .use_item_on(bottle, liq_slot, Some(BodyPart::ArmL))
        .unwrap();
    assert!(report.care.is_some_and(|c| c.disinfect > 0));
    assert_eq!(world.contents(bottle).unwrap().charges, 9);
    assert!(
        world
            .injuries()
            .unwrap()
            .part(BodyPart::ArmL)
            .disinfected_seconds
            > 0
    );

    let snap = world.snapshot().unwrap();
    let mut restored = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    restored.enable_wave(Wave::CURRENT).unwrap();
    restored.set_survivor(Survivor::new(data)).unwrap();
    restored.enable_injuries().unwrap();
    restored.enable_needs().unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.disinfectant_count(), world.disinfectant_count());
    assert_eq!(
        restored
            .injuries()
            .unwrap()
            .part(BodyPart::ArmL)
            .disinfected_seconds,
        world
            .injuries()
            .unwrap()
            .part(BodyPart::ArmL)
            .disinfected_seconds
    );

    let mut old = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.set_survivor(Survivor::new(data)).unwrap();
    old.enable_injuries().unwrap();
    old.enable_needs().unwrap();
    let old_bottle = old
        .give_starting_item(data.item_kind("disinfectant").unwrap())
        .unwrap();
    assert_eq!(old.disinfectant_count(), 0);
    assert!(old.disinfectant_choice().is_none());
    assert!(old.carried_remedy_use(old_bottle).is_none());
}

/// What: the natural healing of a day in BN's `healing_rate`. Why: only the
/// progress of mutations switched it on, so most survivors never healed in
/// their sleep. How: compare the rate for each rest, bed, trait and health
/// with numbers worked out from BN, where the best sleep gives 17.28 HP.
#[test]
fn natural_healing_follows_bn() {
    let data = crate::catalog::checkout::data();
    let game = |wave: Wave, traits: &[&str], bed: &str| {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":["B"],"fill_ter":"t_floor","furniture":{"B":bed}}),
        )
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world.enable_wave(wave).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_mutations(traits).unwrap();
        world.enable_injuries().unwrap();
        world.enable_needs().unwrap();
        world
    };
    // Asleep, trying to sleep, waiting and none of them.
    let days = |world: &mut World<'_>| {
        [(true, false), (false, true), (false, false)].map(|(sleeping, trying)| {
            let n = world.needs.as_mut().unwrap();
            (n.sleeping, n.live.trying) = (sleeping, trying);
            (world.natural_healing() * 864_000.).round() / 10.
        })
    };
    let now = Wave::CURRENT;
    for (traits, bed, healed) in [
        (&[][..], "f_null", [14.7, 3.5, 0.]),
        (&[], "f_bed", [16.4, 5.2, 0.]),
        (&["FASTHEALER"], "f_null", [25.5, 8.6, 3.5]),
        (&["SLOWHEALER"], "f_null", [11., 2.6, 0.]),
        (&["ROT1"], "f_null", [13., 1.7, -1.7]),
    ] {
        let mut world = game(now, traits, bed);
        assert!(!world.mutation_progression());
        assert_eq!(days(&mut world), healed, "{traits:?} {bed}");
        let waits = world.restful(|w| w.natural_healing());
        assert!(waits > world.natural_healing(), "{traits:?}");
        assert_eq!(world.rots(), traits == ["ROT1"]);
    }
    let mut world = game(now, &[], "f_null");
    world.needs.as_mut().unwrap().health = 100;
    assert_eq!(days(&mut world), [22., 5.2, 0.]);
    // A game of 0.210.0 keeps its rule.
    let older = Wave::of_release("0.210.0").unwrap();
    let mut world = game(older, &["FASTHEALER"], "f_bed");
    assert_eq!(days(&mut world), [0.; 3]);
}
