//! A fall off a ledge with and without wings.
use super::*;
use crate::{BodyPart, Calendar, Catalog, MapSpec, Survivor, Wave};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn jumper(traits: &[&str], wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_mutations(traits).unwrap();
    w
}

fn harm(w: &mut World) -> u32 {
    let health = |w: &World| -> u32 {
        let parts = BodyPart::MAIN;
        let injuries = w.injuries().unwrap();
        parts.iter().map(|&p| u32::from(injuries.part(p).hp)).sum()
    };
    let before = health(w);
    w.land_from_ledge(2).unwrap();
    before - health(w)
}

/// Fall one or two floors. Open wings and bird wings take the whole fall,
/// folded bat wings only soften it, and an earlier campaign falls as before.
#[test]
fn wings_and_falls() {
    let plain = harm(&mut jumper(&[], Wave::CURRENT));
    assert!(plain > 0);
    let mut bat = jumper(&["WINGS_BAT"], Wave::CURRENT);
    let folded = harm(&mut bat.clone());
    assert!(folded > 0 && folded < plain, "{folded} {plain}");
    let stamina = bat.survivor().unwrap().stamina;
    bat.toggle_body_power(BodyPower::WingsBat).unwrap();
    assert_eq!(harm(&mut bat), 0);
    // Opening the wings costs 150 and so does the flight.
    assert!(bat.survivor().unwrap().stamina + 250 < stamina);
    assert_eq!(harm(&mut jumper(&["WINGS_BIRD"], Wave::CURRENT)), 0);
    let older = Wave::of_release("0.209.0").unwrap();
    assert_eq!(
        harm(&mut jumper(&["WINGS_BIRD"], older)),
        harm(&mut jumper(&[], older))
    );
}

/// Folded butterfly wings draw whether they break the fall. That draw must not
/// move the stream of the doses, or a save with a dose history does not load.
#[test]
fn butterfly_fall_of_a_history_loads() {
    let make = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_mutations(&["WINGS_BUTTERFLY"]).unwrap();
        w.enable_mutation_progression().unwrap();
        w
    };
    let mut w = make();
    harm(&mut w);
    let saved = w.snapshot().unwrap();
    let mut fresh = make();
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
}
