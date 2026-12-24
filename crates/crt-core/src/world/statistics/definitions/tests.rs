use std::{collections::BTreeSet, path::Path};

use serde_json::json;

use super::super::ledger::{Gait, Happening, Statistics};
use super::*;
use crate::catalog::checkout::data as checkout;

fn number(n: i64) -> Option<StatisticValue> {
    Some(StatisticValue::Number(n))
}

fn moved(terrain: &str, mount: &str, gait: Gait, underwater: bool, z: i8) -> Happening {
    Happening::Move {
        terrain: terrain.into(),
        mount: mount.into(),
        gait,
        underwater,
        z,
    }
}

fn of(events: impl IntoIterator<Item = Happening>) -> Statistics {
    let mut stats = Statistics::default();
    for event in events {
        stats.add(event, 1);
    }
    stats
}

fn base() -> (&'static Catalog, &'static StatisticsCatalog) {
    let data = checkout();
    (data, data.statistics_catalog().unwrap())
}

/// What: the movement statistics. Why: these are the numbers of BN's
/// `stats_tracker_test.cpp`. How: one row of each way to move.
#[test]
fn moves_are_divided_as_in_bn() {
    let (data, catalog) = base();
    let stats = of([
        moved("t_floor", "", Gait::Walk, false, 0),
        moved("t_floor", "mon_horse", Gait::Walk, false, 0),
        moved("t_floor", "", Gait::Run, false, 0),
        moved("t_floor", "", Gait::Crouch, false, 0),
        moved("t_water_dp", "", Gait::Walk, false, 0),
        moved("t_water_dp", "", Gait::Prone, true, 0),
    ]);
    for (id, expected) in [
        ("num_moves", 6),
        ("num_moves_walked", 1),
        ("num_moves_mounted", 1),
        ("num_moves_ran", 1),
        ("num_moves_crouched", 1),
        ("num_moves_crawled", 0),
        ("num_moves_swam", 2),
        ("num_moves_swam_underwater", 1),
    ] {
        assert_eq!(catalog.value(id, &stats, data), number(expected), "{id}");
    }
}

/// What: minimum, maximum and total. Why: BN starts both extremes at zero.
/// How: the z levels and damage of BN's test.
#[test]
fn extremes_start_at_zero_and_totals_count_every_row() {
    let (data, catalog) = base();
    let level = |z| moved("t_floor", "", Gait::Walk, false, z);
    let stats = of([0, -1, 1, -3].map(level));
    assert_eq!(catalog.value("min_move_z", &stats, data), number(-3));
    assert_eq!(catalog.value("max_move_z", &stats, data), number(1));
    let high = of([level(2)]);
    assert_eq!(catalog.value("min_move_z", &high, data), number(0));
    let damage = |amount| Happening::Hurt { amount };
    let stats = of([damage(10), damage(10), damage(5)]);
    assert_eq!(
        catalog.value("avatar_damage_taken", &stats, data),
        number(25)
    );
    assert_eq!(
        catalog.value("avatar_damage_healed", &stats, data),
        number(0)
    );
    assert_eq!(catalog.value("avatar_id", &stats, data), number(1));
    assert_eq!(catalog.value("no_such_statistic", &stats, data), None);
}

/// What: the chains through species, terrain flags and constants. Why: they
/// are the other functions of BN. How: a zombie, a dog and a sharp square.
#[test]
fn new_fields_come_from_the_catalog() {
    let (data, catalog) = base();
    let kill = |monster: &str| Happening::Kill {
        monster: monster.into(),
    };
    assert!(data
        .terrain("t_window_frame")
        .unwrap()
        .flags
        .contains("SHARP"));
    let stats = of([
        kill("mon_zombie"),
        kill("mon_dog"),
        kill("mon_from_a_removed_mod"),
        moved("t_window_frame", "", Gait::Walk, false, 0),
        Happening::SkillLevel {
            skill: "gun".into(),
            level: 2,
        },
        Happening::Threshold {
            category: "URSINE".into(),
        },
    ]);
    for (id, expected) in [
        ("num_avatar_kills", 3),
        ("num_avatar_zombie_kills", 1),
        ("num_moves_sharp_terrain", 1),
        ("num_gains_gun", 1),
        ("num_gains_melee", 0),
        ("num_avatar_mutation_threshold_bear", 1),
        ("num_avatar_mutation_threshold_alpha", 0),
    ] {
        assert_eq!(catalog.value(id, &stats, data), number(expected), "{id}");
    }
}

/// What: every shipped record loads. Why: a mod's statistic must appear and an
/// event that CRT does not record must say so. How: the base game and Arcana.
#[test]
fn shipped_records_load_and_say_what_is_counted() {
    let (data, catalog) = base();
    assert_eq!(catalog.ids().count(), 70);
    assert!(catalog.ids().all(|id| catalog.counted(id)));
    let empty = Statistics::default();
    assert!(catalog
        .ids()
        .all(|id| catalog.value(id, &empty, data).is_some()));

    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let (arcana, _) = crate::mods::ModIndex::discover(&mods)
        .unwrap()
        .resolve(&["Arcana"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    let catalog = arcana.statistics_catalog().unwrap();
    let ids: BTreeSet<_> = catalog.ids().collect();
    assert_eq!(ids.len(), 86);
    assert_eq!(ids.iter().filter(|id| !catalog.counted(id)).count(), 8);
    let stats = of([Happening::Kill {
        monster: "mon_archon".into(),
    }]);
    assert_eq!(
        catalog.value("num_avatar_arcana_monkill_archon", &stats, &arcana),
        number(1)
    );
    assert_eq!(
        catalog.value("num_avatar_arcana_npc_sofia", &stats, &arcana),
        None
    );
}

/// What: broken records. Why: a mod can have them. How: each one alone.
#[test]
fn broken_records_are_refused_with_their_id() {
    let load = |rows: Value| {
        let rows = rows.as_array().unwrap().clone();
        StatisticsCatalog::from_rows(&rows, rows.len())
    };
    let stat = |extra: Value| {
        let mut row = json!({"type": "event_statistic", "id": "bad", "stat_type": "count"});
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!([row])
    };
    let change = |id: &str, extra: Value| {
        let mut row = json!({"type": "event_transformation", "id": id});
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        row
    };
    for rows in [
        stat(json!({"event_type": "no_such_event"})),
        stat(json!({"event_type": "game_over", "event_transformation": "x"})),
        stat(json!({})),
        stat(json!({"event_transformation": "missing"})),
        stat(json!({"event_type": "game_over", "stat_type": "total"})),
        stat(json!({"event_type": "game_over", "stat_type": "median"})),
        stat(json!({"event_type": "game_over", "copy-from": "other"})),
        json!([change("bad", json!({"event_type": "game_over"}))]),
        json!([change(
            "bad",
            json!({"event_type": "avatar_moves", "new_fields": {"a": {"magic": "z"}}})
        )]),
        json!([change(
            "bad",
            json!({"event_type": "avatar_moves", "value_constraints": {"z": {}}})
        )]),
        json!([
            change(
                "bad",
                json!({"event_transformation": "other", "drop_fields": ["z"]})
            ),
            change(
                "other",
                json!({"event_transformation": "bad", "drop_fields": ["z"]})
            )
        ]),
    ] {
        let error = load(rows.clone()).unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains("bad") || text.contains("cycle") || text.contains("missing"),
            "{rows}: {text}"
        );
    }
    let twice = stat(json!({"event_type": "game_over"}));
    let row = twice[0].clone();
    let rows = [row.clone(), row];
    assert!(StatisticsCatalog::from_rows(&rows, 2).is_err());
    assert!(
        StatisticsCatalog::from_rows(&rows, 1).is_ok(),
        "a mod replaces"
    );
}

/// What: `equals` compares the type of numbers and bools and only the text of
/// texts. Why: `event_statistics.cpp` does. How: the z field of a move.
#[test]
fn constants_compare_as_in_bn() {
    let (data, _) = base();
    let rows = |equals: Value| {
        vec![
            json!({"type": "event_transformation", "id": "t", "event_type": "avatar_moves",
                "value_constraints": {"underwater": {"equals": equals}}}),
            json!({"type": "event_statistic", "id": "n", "stat_type": "count",
                "event_transformation": "t"}),
        ]
    };
    let stats = of([moved("t_floor", "", Gait::Walk, true, 0)]);
    for (equals, expected) in [(json!(true), 1), (json!("1"), 1), (json!(1), 0)] {
        let catalog = StatisticsCatalog::from_rows(&rows(equals.clone()), 2).unwrap();
        assert_eq!(
            catalog.value("n", &stats, data),
            number(expected),
            "{equals}"
        );
    }
}
