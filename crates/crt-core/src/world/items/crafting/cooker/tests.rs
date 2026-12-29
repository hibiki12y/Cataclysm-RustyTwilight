use super::*;
use crate::{Calendar, Catalog, MapSpec, Point, Wave};
use std::path::Path;

fn data() -> &'static Catalog {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn yard() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!(
        {"rows": ["...", "...", "..."], "fill_ter": "t_floor"}
    ))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let day = Calendar::new(0, 8, 91).unwrap();
    w.enable_environment(day, 7).unwrap();
    w.enable_senses(day).unwrap();
    w
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn level(w: &World<'_>, cooker: u64) -> u32 {
    w.power(cooker).unwrap().1
}

fn spend(w: &mut World<'_>, cooker: u64, charges: u32) {
    let (holder, _) = w.power(cooker).unwrap();
    assert!(w.drain(holder, charges));
}

/// A survivor with three pieces of raw meat and a cooker with `charges` in a
/// carried cell.
fn kitchen(charges: u32) -> (World<'static>, u64) {
    let mut w = yard();
    for _ in 0..3 {
        w.give_starting_item(kind("meat")).unwrap();
    }
    let id = w.insert_items(kind("multi_cooker"), 1, None).unwrap();
    let cell = w.give_starting_item(kind("medium_battery_cell")).unwrap();
    w.set_initial_charge(cell, charges).unwrap();
    (w, id)
}

fn count(w: &World<'_>, id: &str) -> u32 {
    let found = w.instances().filter(|it| w.item_id(it.kind) == id);
    found.map(|it| u32::from(it.count)).sum()
}

fn pass(w: &mut World<'_>, seconds: u32) {
    w.work(seconds * MOVES_PER_TURN).unwrap();
}

/// What: a job takes the components and BN's charges, runs for the time of the
/// recipe and gives the dish, also after a reload. Why: BN keeps the job in
/// the item. How: cook one piece of meat (900 s: 50 charges to start and 15
/// for the minutes), reload in the middle, then take the dish.
#[test]
fn a_portable_cooker_cooks_the_chosen_dish() {
    let (mut w, id) = kitchen(80);
    let dishes = w.cooker_dishes(id).unwrap();
    let meat = dishes.iter().find(|d| d.recipe == "meat_cooked").unwrap();
    assert!(meat.possible);
    assert_eq!(meat.charges, 65);
    assert!(dishes.iter().all(|d| d.recipe != "water_clean"));
    let batches = w.cooker_batches(id, "meat_cooked").unwrap();
    assert_eq!(batches.iter().filter(|b| b.possible).count(), 3);

    let note = w.start_cooker(id, "meat_cooked", 1).unwrap();
    assert_eq!(note, CookerNote::Hums);
    assert_eq!((count(&w, "meat"), level(&w, id)), (2, 30));
    assert!(w.start_cooker(id, "meat_cooked", 1).is_err());
    assert!(w.take_from_cooker(id).is_err());

    pass(&mut w, 400);
    let saved = w.snapshot().unwrap();
    let mut w = yard();
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    let result = kind("meat_cooked");
    let seconds = 500;
    assert_eq!(
        w.cooker_state(id),
        Some(CookerState::Cooking { result, seconds })
    );
    pass(&mut w, 500);
    assert_eq!(w.cooker_state(id), Some(CookerState::Done { result }));
    assert_eq!(w.take_from_cooker(id).unwrap(), CookerNote::Took(result));
    assert_eq!(count(&w, "meat_cooked"), 1);
    assert_eq!(level(&w, id), 15);
    assert_eq!(
        w.cooker_state(id),
        Some(CookerState::Idle { ready: false }),
        "15 charges are too few for the next start"
    );
}

/// What: a stopped job gives the components back, and a job without the
/// charges does not start. Why: BN drops the content of the cooker, and only
/// the used charges are lost. How: stop after 5 minutes and count.
#[test]
fn a_stopped_cooker_returns_the_components() {
    let (mut w, id) = kitchen(60);
    let denied = w.start_cooker(id, "meat_cooked", 1).unwrap();
    assert_eq!(denied, CookerNote::NeedsCharges(65));
    assert_eq!((count(&w, "meat"), level(&w, id)), (3, 60));

    let (mut w, id) = kitchen(80);
    w.start_cooker(id, "meat_cooked", 2).unwrap();
    assert_eq!(count(&w, "meat"), 1);
    pass(&mut w, 300);
    assert_eq!(w.stop_cooker(id).unwrap(), CookerNote::Stopped);
    assert_eq!((count(&w, "meat"), count(&w, "meat_cooked")), (3, 0));
    assert_eq!(level(&w, id), 25);
}

/// What: a dish without the charges for its minutes is lost, not free. Why:
/// BN stops the cooker when a minute finds no charge. How: empty the battery
/// after the start and try to take the dish.
#[test]
fn a_cooker_without_power_makes_no_dish() {
    let (mut w, id) = kitchen(80);
    w.start_cooker(id, "meat_cooked", 1).unwrap();
    spend(&mut w, id, 30);
    pass(&mut w, 900);
    assert_eq!(w.take_from_cooker(id).unwrap(), CookerNote::RanOut);
    assert_eq!((count(&w, "meat"), count(&w, "meat_cooked")), (3, 0));
}

/// What: a stopped job puts a liquid component on the ground when no vessel
/// has room for it. Why: BN drops every component, so none may vanish. How:
/// clean water in the better cooker, fill the empty bottle with something
/// else, stop, count the water at the feet and load the save.
#[test]
fn a_stopped_cooker_spills_a_liquid_without_a_vessel() {
    let mut w = yard();
    let id = w
        .insert_items(kind("multi_cooker_improved"), 1, None)
        .unwrap();
    let cell = w.give_starting_item(kind("medium_battery_cell")).unwrap();
    w.set_initial_charge(cell, 80).unwrap();
    let bottle = w.insert_items(kind("bottle_plastic"), 1, None).unwrap();
    w.add_liquid(bottle, kind("water"), 1).unwrap();
    let note = w.start_cooker(id, "water_clean", 1).unwrap();
    assert_eq!(note, CookerNote::Hums);
    assert!(w.contents(bottle).is_none());
    let room = w.remaining_charges(bottle, kind("bleach"));
    w.add_liquid(bottle, kind("bleach"), room).unwrap();

    assert_eq!(w.stop_cooker(id).unwrap(), CookerNote::Stopped);
    let here = w.player();
    let water: Vec<_> = w
        .instances()
        .filter(|it| it.kind == kind("water"))
        .collect();
    assert_eq!(water.len(), 1);
    assert_eq!(water[0].position, Some(here));
    assert_eq!(w.pack_charges_for(water[0]), Some(1));
    let saved = w.snapshot().unwrap();
    yard().restore_snapshot(&saved, |_| unreachable!()).unwrap();
}

/// What: the hidden poison of a component passes to the dish, and a stopped
/// job gives it back with the component. Why: a cooker must not clean food, and
/// BN copies `item::poison` and the flags. How: poison one of three pieces of
/// meat, cook all three and stop another job after a minute; reload in between.
#[test]
fn a_cooker_keeps_the_hidden_poison_of_its_components() {
    let marks = Marks {
        hidden_poison: true,
        ..Marks::default()
    };
    let tainted = |w: &World<'_>, id: &str| -> Vec<(i32, Marks)> {
        let found = w.instances().filter(|it| w.item_id(it.kind) == id);
        let mut found: Vec<_> = found.map(|it| w.taint_of(it.id)).collect();
        found.sort_by_key(|&(poison, _)| poison);
        found
    };
    let clean = (0, Marks::default());
    let start = || {
        let (mut w, id) = kitchen(80);
        let meat = w.instances().find(|it| it.kind == kind("meat")).unwrap().id;
        w.set_taint(meat, 5, marks).unwrap();
        w.start_cooker(id, "meat_cooked", 3).unwrap();
        assert_eq!(count(&w, "meat"), 0);
        pass(&mut w, 60);
        let saved = w.snapshot().unwrap();
        let mut w = yard();
        w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        (w, id)
    };

    let (mut w, id) = start();
    assert_eq!(w.stop_cooker(id).unwrap(), CookerNote::Stopped);
    assert_eq!(tainted(&w, "meat"), [clean, clean, (5, marks)]);

    let (mut w, id) = start();
    let Some(CookerState::Cooking { seconds, .. }) = w.cooker_state(id) else {
        panic!("nothing is cooking");
    };
    pass(&mut w, u32::try_from(seconds).unwrap());
    let result = kind("meat_cooked");
    assert_eq!(w.take_from_cooker(id).unwrap(), CookerNote::Took(result));
    assert_eq!(tainted(&w, "meat_cooked"), [(5, marks); 3]);
    let saved = w.snapshot().unwrap();
    yard().restore_snapshot(&saved, |_| unreachable!()).unwrap();
}

/// What: a job of a save without the poison of its components still ends.
/// Why: the two fields are newer than the cooker. How: remove them from the
/// job and take the dish.
#[test]
fn a_job_without_the_poison_of_its_components_ends() {
    let held = r#"[{"kind":"meat","count":1,"age":0}]"#;
    let (mut w, id) = kitchen(80);
    w.start_cooker(id, "meat_cooked", 1).unwrap();
    let state = w.item_state(id).unwrap();
    assert_eq!(state.vars[PARTS], held, "clean parts keep the old form");
    pass(&mut w, 900);
    let result = kind("meat_cooked");
    assert_eq!(w.take_from_cooker(id).unwrap(), CookerNote::Took(result));
}
