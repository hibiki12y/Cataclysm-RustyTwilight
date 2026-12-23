//! Two small subsystems stand in for real ones: a bell that rings at a set
//! time and a tally of the rings.

use super::super::World;
use super::subsystem::Subsystem;
use crate::{Catalog, MapSpec, Point, Wave, WorldSnapshot};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Bell {
    at: u64,
}

impl Subsystem for Bell {
    fn wave() -> u16 {
        1
    }
    fn pass(world: &mut World<'_>, _: u64) {
        let now = world.elapsed_moves;
        if world.features.bell.as_ref().is_some_and(|b| b.at <= now) {
            world.features.bell = None;
            let tally = &mut world.features.tally;
            tally.get_or_insert_with(Default::default).rung.push(now);
        }
    }
    fn due(&self) -> Option<u64> {
        Some(self.at)
    }
    /// A world may start with a bell, as an import does. Play cannot move
    /// it, and it goes only by ringing.
    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(self.at > world.elapsed_moves, "late bell");
        let first = initial.features.bell.as_ref();
        ensure!(first.map_or(true, |b| b.at == self.at), "moved bell");
        Ok(())
    }
    fn validate_missing(world: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(
            initial.features.bell.is_none() || world.features.tally.is_some(),
            "lost bell"
        );
        Ok(())
    }
}

/// The clock at every ring.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Tally {
    rung: Vec<u64>,
}

impl Subsystem for Tally {
    fn wave() -> u16 {
        1
    }
    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.rung.is_empty(), "empty tally");
        ensure!(world.features.bell.is_none(), "the only bell has rung");
        Ok(())
    }
}

fn yard(wave: Option<Wave>) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        Catalog::from_json(
            r#"[{"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"}]"#,
        )
        .unwrap()
    });
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved)?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

/// A world without subsystems saves no field for them. With one, the save
/// carries it, and the original and the loaded copy go on alike.
#[test]
fn a_subsystem_is_saved_only_while_it_is_used() {
    let mut w = yard(Some(Wave::CURRENT));
    assert!(save(&w).get("features").is_none());
    w.features.bell = Some(Box::new(Bell { at: 250 }));
    assert_eq!(save(&w)["features"], json!({"bell":{"at":250}}));
    let mut copy = load(yard(Some(Wave::CURRENT)), save(&w)).unwrap();
    for w in [&mut w, &mut copy] {
        w.advance_time(100).unwrap();
        assert!(w.features.bell.is_some());
        w.advance_time(200).unwrap();
    }
    assert_eq!(save(&w)["features"], json!({"tally":{"rung":[250]}}));
    assert_eq!(save(&copy), save(&w));
}

/// The bell asks to be called at its time, so one long wait ends exactly like
/// the same wait in parts, down to the time that the tally noted.
#[test]
fn a_long_wait_stops_when_a_subsystem_is_due() {
    let start = || {
        let mut w = yard(Some(Wave::CURRENT));
        w.features.bell = Some(Box::new(Bell { at: 730 }));
        w
    };
    let (mut long, mut parts) = (start(), start());
    long.advance_time(2000).unwrap();
    for moves in [700, 30, 1270] {
        parts.advance_time(moves).unwrap();
    }
    assert_eq!(save(&long), save(&parts));
    assert_eq!(save(&long)["features"], json!({"tally":{"rung":[730]}}));
}

/// Older campaigns must replay as they were played. Without the wave of the
/// bell its step never runs, and the state can neither be saved nor loaded.
#[test]
fn older_rules_leave_a_subsystem_alone() {
    let mut w = yard(None);
    w.features.bell = Some(Box::new(Bell { at: 100 }));
    w.advance_time(200).unwrap();
    assert!(w.features.bell.is_some() && w.features.tally.is_none());
    let error = w.snapshot().unwrap_err().to_string();
    assert_eq!(error, "state of bell needs the rules of wave 1");
}

/// A loaded state is refused when play cannot reach it, also together with
/// the state of another subsystem, or when this build does not know it.
#[test]
fn impossible_state_is_refused() {
    let start = |wave, state: Value| {
        let mut saved = save(&yard(wave));
        saved["features"] = state;
        load(yard(wave), saved)
            .map(drop)
            .map_err(|e| e.root_cause().to_string())
    };
    let now = Some(Wave::CURRENT);
    assert_eq!(start(now, json!({"bell":{"at":1}})), Ok(()));
    assert_eq!(start(now, json!({"tally":{"rung":[0]}})), Ok(()));
    let refused = |wave, state| start(wave, state).unwrap_err();
    assert_eq!(refused(now, json!({"bell":{"at":0}})), "late bell");
    assert_eq!(
        refused(now, json!({"bell":{"at":1},"tally":{"rung":[0]}})),
        "the only bell has rung"
    );
    assert_eq!(
        refused(None, json!({"bell":{"at":1}})),
        "state of bell needs the rules of wave 1"
    );
    assert!(refused(now, json!({"later":{}})).contains("unknown field `later`"));
    assert!(refused(now, json!({"bell":null})).contains("null"));
}

/// A save is checked against the world that loads it, which holds what was
/// imported. A save that lost the imported bell or moved it is refused, also
/// when it has no subsystem state left at all.
#[test]
fn imported_state_cannot_be_lost_or_changed() {
    let imported = || {
        let mut w = yard(Some(Wave::CURRENT));
        w.features.bell = Some(Box::new(Bell { at: 250 }));
        w
    };
    let mut w = imported();
    w.advance_time(100).unwrap();
    let kept = save(&w);
    assert!(load(imported(), kept.clone()).is_ok());
    let refused = |saved| {
        let error = load(imported(), saved).map(drop).unwrap_err();
        error.root_cause().to_string()
    };
    let mut lost = kept.clone();
    lost.as_object_mut().unwrap().remove("features");
    assert_eq!(refused(lost), "lost bell");
    let mut moved = kept;
    moved["features"]["bell"]["at"] = json!(5000);
    assert_eq!(refused(moved), "moved bell");
    w.advance_time(200).unwrap();
    assert!(load(imported(), save(&w)).is_ok());
}
