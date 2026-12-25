//! The dispatcher with a table of its own.

use super::*;
use crate::{catalog::checkout, mapgen::MapSpec, Point};
use anyhow::bail;
use serde_json::json;

macro_rules! reader {
    ($stage:ident, $marker:literal) => {
        Reader::$stage(|save, _| {
            save.stimulant += $marker;
            Ok(())
        })
    };
    ($stage:ident, $marker:literal, world) => {
        Reader::$stage(|save, _, _| {
            save.stimulant += $marker;
            Ok(())
        })
    };
}

const fn row(ids: &'static [&'static str], paused: bool, read: Reader) -> Row {
    Row { ids, paused, read }
}

static WORKING: &[Row] = &[
    row(&["ACT_READ"], false, reader!(Records, 1)),
    row(&["ACT_DIG"], true, reader!(Map, 10, world)),
    row(&["ACT_FORAGE"], false, reader!(Survivor, 100, world)),
];

static FAILING: &[Row] = &[
    row(
        &["ACT_READ"],
        false,
        Reader::Records(|_, _| bail!("damaged")),
    ),
    row(&["ACT_DIG"], true, Reader::Map(|_, _, _| bail!("damaged"))),
    row(
        &["ACT_FORAGE"],
        false,
        Reader::Survivor(|_, _, _| bail!("damaged")),
    ),
];

fn save() -> BnSave {
    let text = json!({"turn":1,"player":{"id":1,"name":"Tester","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000}});
    BnSave::parse(&format!("# version 30\n{text}"), checkout::data()).unwrap()
}

fn world() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(checkout::data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

/// A new activity needs only a row in the table. Run a successful and a
/// failing reader of each stage as load_world does: each runs in its own
/// stage alone, and a failure gives the warning with the verb of BN.
#[test]
fn a_new_row_is_all_an_activity_needs() {
    let data = checkout::data();
    let world = world();
    for (current, gain, stage) in [
        ("ACT_READ", 1, 0),
        ("ACT_DIG", 10, 1),
        ("ACT_FORAGE", 100, 2),
    ] {
        let body = json!({"player":{"activity":{"type":current}}});
        for (rows, works) in [(WORKING, true), (FAILING, false)] {
            let mut save = save();
            let before = save.stimulant;
            let mut warnings = BTreeSet::new();
            let jobs = Jobs::with(rows, &body, data, &mut warnings);
            assert!(warnings.is_empty());
            assert_eq!(jobs.need_survivor(), current == "ACT_FORAGE");
            save.warnings.clear();
            let stages = [Stage::Records, Stage::Map(&world), Stage::Survivor(&world)];
            for (i, &now) in stages.iter().enumerate() {
                jobs.read(&mut save, now);
                let ran = i >= stage;
                assert_eq!(save.stimulant - before, if works && ran { gain } else { 0 });
                assert_eq!(save.warnings.len(), usize::from(!works && ran));
            }
            if !works {
                let verb = data.activity_verb(current).unwrap();
                let expected = format!("The BN activity in progress was omitted: {verb}.");
                assert_eq!(save.warnings, BTreeSet::from([expected]));
            }
        }
    }
}

/// Only a row that may be paused takes the front of the queue, and never a
/// row behind it. Every row that nobody takes is named.
#[test]
fn a_row_takes_only_the_front_of_the_queue() {
    let data = checkout::data();
    let dig = json!({"type":"ACT_DIG"});
    let body = json!({"player":{"backlog":[dig, dig]}});
    let mut warnings = BTreeSet::new();
    let jobs = Jobs::with(WORKING, &body, data, &mut warnings);
    assert!(jobs.claimed.len() == 1 && jobs.claimed[0].1.place == Place::Queued(0));
    let second = "Suspended BN activity 2 was omitted: digging.".to_owned();
    assert_eq!(warnings, BTreeSet::from([second]));
    let body = json!({"player":{"backlog":[{"type":"ACT_READ"}]}});
    let mut warnings = BTreeSet::new();
    assert!(Jobs::with(WORKING, &body, data, &mut warnings)
        .claimed
        .is_empty());
    assert_eq!(warnings.len(), 1);
}

/// A row with a misspelled id would never run, and an id in two rows would
/// be read twice. The types that CRT imports must stay registered.
#[test]
fn every_row_names_real_types() {
    let mut ids = BTreeSet::new();
    for id in ROWS.iter().flat_map(|row| row.ids) {
        assert!(checkout::data().activity_verb(id).is_some(), "{id}");
        assert!(ids.insert(*id), "{id}");
    }
    for id in [
        "ACT_TRAIN",
        "ACT_PLAY_WITH_PET",
        "ACT_TRAIN_PET",
        "ACT_MILK",
        "ACT_SHEAR",
        "ACT_STASH",
        "ACT_STUDY_SPELL",
        "ACT_CRAFT",
        "ACT_READ",
        "ACT_REPAIR_ITEM",
        "ACT_MEND_ITEM",
        "ACT_DISASSEMBLE",
        "ACT_BUTCHER",
        "ACT_BUTCHER_FULL",
        "ACT_FIELD_DRESS",
        "ACT_SKIN",
        "ACT_QUARTER",
        "ACT_DISMEMBER",
        "ACT_BUILD",
        "ACT_MULTIPLE_BUTCHER",
        "ACT_MULTIPLE_DISSECT",
        "ACT_MULTIPLE_CHOP_PLANKS",
        "ACT_MULTIPLE_CHOP_TREES",
        "ACT_MULTIPLE_CONSTRUCTION",
        "ACT_MULTIPLE_FARM",
        "ACT_MULTIPLE_FISH",
        "ACT_MULTIPLE_MINE",
    ] {
        assert!(ids.contains(id), "{id}");
    }
}
