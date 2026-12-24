//! Tests for `combat-zombified-corpses` (`gates::COMBAT_ZOMBIFIED_CORPSES`):
//! - Unpulped `zombify_into` corpses turn into their target zombie species when
//!   rotten and then carry a revival timer.
//! - Pulped `zombify_into` corpses do not zombify.
//! - `burn_into` corpses (whole or pulped) turn when `burnt + burn_added > hp`,
//!   resetting `burnt` and rot age to 0; burning past `3 * legacy_volume` consumes them.
//! - Long waits, split waits, and snapshot save/restore yield identical results.
//! - Pre-wave (`0.209.0`) worlds keep zombify/burn disabled and omit `burnt`.

use crt_core::{Action, BurnResult, Catalog, Direction, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::sync::OnceLock;

const DAY_MOVES: u32 = 24 * 3600 * 100;

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"material","id":"flesh","name":"flesh","chip_resist":1,"rotting":true},
                {"type":"MONSTER","id":"feral","hp":50,"speed":100,"aggression":0,"morale":100,
                    "material":["flesh"],"volume":"62500 ml","melee_dice":1,"melee_dice_sides":1,
                    "zombify_into":"shambler","burn_into":"scorched","flags":["HUMAN","WARM"]},
                {"type":"MONSTER","id":"shambler","hp":80,"speed":100,"aggression":100,"morale":100,
                    "material":["flesh"],"volume":"62500 ml","melee_dice":1,"melee_dice_sides":1,
                    "burn_into":"scorched","flags":["REVIVES"]},
                {"type":"MONSTER","id":"scorched","hp":80,"speed":100,"aggression":100,"morale":100,
                    "material":["flesh"],"volume":"62500 ml","melee_dice":1,"melee_dice_sides":1,
                    "flags":["REVIVES"]}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn fresh_yard(wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "....."],
        "fill_ter": "t_dirt"
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_corpse_decay().unwrap();
    w.seed_combat(42);
    w.spawn_monster(Point { x: 2, y: 1 }, "feral").unwrap();
    w
}

fn kill_feral(w: &mut World<'static>) {
    for _ in 0..30 {
        if w.corpses().next().is_some() {
            break;
        }
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.corpses().count(), 1);
}

fn yard(wave: Wave) -> World<'static> {
    let mut w = fresh_yard(wave);
    kill_feral(&mut w);
    w
}

/// An unpulped `zombify_into` corpse turns into `shambler` once rotten (> 24h)
/// and then revives into a live `shambler`; long wait and split wait produce
/// the exact same outcome and restore cleanly from snapshot.
#[test]
fn rotten_unpulped_corpse_zombifies_and_matches_split_wait() {
    let fresh = fresh_yard(Wave::CURRENT);
    let mut single = fresh.clone();
    kill_feral(&mut single);
    let mut split = single.clone();

    single.advance_time(DAY_MOVES + 200).unwrap();
    let live_or_corpse = |w: &World<'_>| {
        if let Some(c) = w.corpses().next() {
            (c.monster.clone(), c.revive_at.is_some())
        } else {
            let m = &w.monsters()[0];
            (m.kind.id().to_owned(), true)
        }
    };
    assert_eq!(live_or_corpse(&single), ("shambler".into(), true));

    // Split the same wait across 2 intervals.
    split.advance_time(DAY_MOVES / 2).unwrap();
    assert_eq!(split.corpses().next().unwrap().monster, "feral");
    split.advance_time(DAY_MOVES / 2 + 200).unwrap();
    assert_eq!(live_or_corpse(&split), ("shambler".into(), true));

    // Snapshot round-trip accepts the `zombify` body event.
    let snap = single.snapshot().unwrap();
    let mut restored = fresh;
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(live_or_corpse(&restored), ("shambler".into(), true));
}

/// A pulped `zombify_into` corpse never zombifies from rot.
#[test]
fn pulped_corpse_does_not_zombify() {
    let mut w = yard(Wave::CURRENT);
    let slot = w.corpses().next().unwrap().slot;
    w.pulp_corpse(slot).unwrap();
    w.advance_time(DAY_MOVES + 200).unwrap();
    assert_eq!(w.corpses().next().unwrap().monster, "feral");
}

/// Burning a corpse past its species HP converts it to `burn_into` (including
/// pulped corpses), resetting `burnt` and rot age to 0; burning past
/// `3 * (volume_ml / 250)` consumes the corpse.
#[test]
fn burn_corpse_converts_and_consumes() {
    let mut w = yard(Wave::CURRENT);
    let zone = w.active_zone().to_owned();
    let slot = w.corpses().next().unwrap().slot;

    // Below HP threshold accumulates `burnt` without turning.
    assert_eq!(
        w.burn_corpse(&zone, slot, 30).unwrap(),
        BurnResult::Unchanged
    );
    assert_eq!(w.corpses().next().unwrap().burnt, 30);
    assert_eq!(w.corpses().next().unwrap().monster, "feral");

    // Exceeding HP (30 + 25 > 50) turns into `scorched` and resets burnt/age.
    assert_eq!(w.burn_corpse(&zone, slot, 25).unwrap(), BurnResult::Turned);
    let turned = w.corpses().next().unwrap();
    assert_eq!(turned.monster, "scorched");
    assert_eq!(turned.burnt, 0);
    assert_eq!(turned.age_seconds, Some(0));

    // Pulping still allows fire to turn a corpse (`item::burn`).
    let mut pulped = yard(Wave::CURRENT);
    let pzone = pulped.active_zone().to_owned();
    let pslot = pulped.corpses().next().unwrap().slot;
    pulped.pulp_corpse(pslot).unwrap();
    assert_eq!(
        pulped.burn_corpse(&pzone, pslot, 60).unwrap(),
        BurnResult::Turned
    );
    assert_eq!(pulped.corpses().next().unwrap().monster, "scorched");

    // Burning past 3 * legacy_volume (3 * 250 = 750) on a corpse without turning consumes it.
    let mut used = yard(Wave::CURRENT);
    let uzone = used.active_zone().to_owned();
    let uslot = used.corpses().next().unwrap().slot;
    assert_eq!(
        used.burn_corpse(&uzone, uslot, 60).unwrap(),
        BurnResult::Turned
    );
    // `scorched` has no `burn_into`, so 750 burn consumes it.
    assert_eq!(
        used.burn_corpse(&uzone, uslot, 750).unwrap(),
        BurnResult::Consumed
    );
    assert_eq!(used.corpses().count(), 0);
}

/// Pre-wave (`0.209.0`) worlds keep zombify and burn disabled, and omit
/// zero `burnt` from serialized JSON.
#[test]
fn older_wave_keeps_zombify_and_burn_disabled() {
    let mut w = yard(older());
    let zone = w.active_zone().to_owned();
    let slot = w.corpses().next().unwrap().slot;
    assert!(w.burn_corpse(&zone, slot, 60).is_err());
    w.advance_time(DAY_MOVES + 200).unwrap();
    assert_eq!(w.corpses().next().unwrap().monster, "feral");

    let json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(!json.to_string().contains("\"burnt\""));
}

/// Snapshot round-trips preserve partial `burnt` and accept `SCORCHED` on a
/// pulped corpse, while rejecting tampered `burnt` on earlier waves or
/// `burnt >= 3 * legacy_volume` on the current wave.
#[test]
fn burnt_snapshot_round_trip_and_tamper_rejection() {
    let fresh = fresh_yard(Wave::CURRENT);
    let mut partial = fresh.clone();
    kill_feral(&mut partial);
    let zone = partial.active_zone().to_owned();
    let slot = partial.corpses().next().unwrap().slot;
    assert_eq!(
        partial.burn_corpse(&zone, slot, 30).unwrap(),
        BurnResult::Unchanged
    );
    let snap = partial.snapshot().unwrap();
    let mut restored = fresh.clone();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.corpses().next().unwrap().burnt, 30);

    // Tampered `burnt >= 3 * legacy_volume` (750) is rejected.
    let mut raw = serde_json::to_value(&snap).unwrap();
    for v in raw["lifecycle"]["zones"][&zone]["changed"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        if v.get("remains").is_some_and(|r| !r.is_null()) {
            v["remains"]["burnt"] = json!(750);
        }
    }
    let bad: crt_core::WorldSnapshot = serde_json::from_value(raw).unwrap();
    let mut target = fresh.clone();
    assert!(target.restore_snapshot(&bad, |_| unreachable!()).is_err());

    // `SCORCHED` on a pulped corpse round-trips cleanly.
    let mut pulped = fresh.clone();
    kill_feral(&mut pulped);
    let pslot = pulped.corpses().next().unwrap().slot;
    pulped.pulp_corpse(pslot).unwrap();
    assert_eq!(
        pulped.burn_corpse(&zone, pslot, 60).unwrap(),
        BurnResult::Turned
    );
    let psnap = pulped.snapshot().unwrap();
    let mut prestored = fresh;
    prestored
        .restore_snapshot(&psnap, |_| unreachable!())
        .unwrap();
    let c = prestored.corpses().next().unwrap();
    assert_eq!(c.monster, "scorched");
    assert!(c.pulped);

    // Earlier wave (`0.209.0`) rejects any non-zero `burnt`.
    let old_fresh = fresh_yard(older());
    let mut old = old_fresh.clone();
    kill_feral(&mut old);
    let mut old_raw = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    for v in old_raw["lifecycle"]["zones"][&zone]["changed"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        if v.get("remains").is_some_and(|r| !r.is_null()) {
            v["remains"]["burnt"] = json!(10);
        }
    }
    let old_bad: crt_core::WorldSnapshot = serde_json::from_value(old_raw).unwrap();
    let mut old_target = old_fresh;
    assert!(old_target
        .restore_snapshot(&old_bad, |_| unreachable!())
        .is_err());
}
