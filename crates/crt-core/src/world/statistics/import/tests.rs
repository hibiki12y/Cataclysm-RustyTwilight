use serde_json::json;

use super::*;

fn event(fields: &[(&str, &str, &str)], count: i64) -> Value {
    let fields: serde_json::Map<String, Value> = fields
        .iter()
        .map(|&(name, kind, value)| (name.to_owned(), json!([kind, value])))
        .collect();
    json!([fields, count])
}

fn save(events: Value) -> Value {
    let mut data = serde_json::Map::new();
    for (kind, rows) in events.as_object().unwrap() {
        data.insert(kind.clone(), json!({ "event_counts": rows }));
    }
    json!({"calendar_start": 3600, "game_start": 7200,
        "stats_tracker": {"data": data, "initial_scores": []}})
}

fn run(root: &Value) -> (Statistics, BTreeSet<String>) {
    let mut warnings = BTreeSet::new();
    let stats = read(root, 90000, Some(1), &mut warnings);
    (stats, warnings)
}

fn swim(count: i64) -> Value {
    event(
        &[
            ("mount", "mtype_id", ""),
            ("terrain", "ter_id", "t_water_dp"),
            ("movement_mode", "character_movemode", "walk"),
            ("underwater", "bool", "0"),
            ("z", "int", "0"),
        ],
        count,
    )
}

fn hurt(who: &str, damage: &str, count: i64) -> Value {
    event(
        &[
            ("character", "character_id", who),
            ("damage", "int", damage),
        ],
        count,
    )
}

fn lines(stats: &Statistics) -> Vec<(Happening, u64)> {
    stats.rows().map(|(e, n)| (e.clone(), n)).collect()
}

/// What: a BN save with moves, kills and a person, and its times. Why: the
/// form of `savegame.cpp`. How: the example of the package.
#[test]
fn a_bn_save_keeps_its_counts_and_times() {
    let mut root = save(json!({"avatar_moves": [swim(4)]}));
    root["kill_tracker"] = json!({"kills": {"mon_zombie": 3}, "npc_kills": ["Ann Lee"]});
    let (stats, warnings) = run(&root);
    assert!(warnings.is_empty());
    assert_eq!(stats.survived_before, 86400);
    assert_eq!(stats.played_before, 82800);
    assert_eq!(stats.kills().collect::<Vec<_>>(), [("mon_zombie", 3)]);
    assert_eq!(stats.people().collect::<Vec<_>>(), [("Ann Lee", 1)]);
    assert!(matches!(
        lines(&stats)[0],
        (Happening::Move { ref terrain, .. }, 4) if terrain == "t_water_dp"
    ));
}

/// What: the times without `game_start`, after the current turn and before
/// turn zero. Why: BN falls back to the start of the cataclysm. How: one save
/// for each.
#[test]
fn the_times_follow_bn() {
    let mut root = json!({"calendar_start": 3600});
    let (stats, _) = run(&root);
    assert_eq!((stats.survived_before, stats.played_before), (86400, 86400));
    root = json!({"calendar_start": 90001, "game_start": 100000});
    let (stats, _) = run(&root);
    assert_eq!((stats.survived_before, stats.played_before), (0, 0));
    root = json!({"calendar_start": -10000, "game_start": -100});
    let (stats, _) = run(&root);
    assert_eq!(
        (stats.survived_before, stats.played_before),
        (100000, 90100)
    );
}

/// What: the old top-level kills and the larger of two counts. Why: BN reads
/// both forms. How: with and without the tracker.
#[test]
fn kills_come_from_the_tracker_or_the_old_members() {
    let old = json!({"kills": {"mon_dog": 2}, "npc_kills": ["Bo", "Bo"]});
    let (stats, warnings) = run(&old);
    assert!(warnings.is_empty());
    assert_eq!(stats.kills().collect::<Vec<_>>(), [("mon_dog", 2)]);
    assert_eq!(stats.people().collect::<Vec<_>>(), [("Bo", 2)]);

    let killed = |monster: &str, count| {
        event(
            &[
                ("killer", "character_id", "1"),
                ("victim_type", "mtype_id", monster),
            ],
            count,
        )
    };
    let mut root = save(json!({"character_kills_monster":
        [killed("mon_dog", 5), killed("mon_zombie", 1)]}));
    root["kill_tracker"] = json!({"kills": {"mon_dog": 2, "mon_zombie": 4}});
    let (stats, _) = run(&root);
    assert_eq!(
        stats.kills().collect::<Vec<_>>(),
        [("mon_dog", 5), ("mon_zombie", 4)]
    );
}

/// What: events of other characters, unused events, empty counts and damage 0.
/// Why: none of them is a deed of the survivor. How: all in one save; only one
/// row is left and nothing is said.
#[test]
fn what_is_not_a_deed_of_the_survivor_is_left_out_quietly() {
    let root = save(json!({
        "character_takes_damage": [hurt("2", "5", 1), hurt("1", "0", 3),
            hurt("1", "7", 0), hurt("1", "7", -1), hurt("1", "4", 2)],
        "opens_portal": [[{}, 1]],
    }));
    let (stats, warnings) = run(&root);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(lines(&stats), [(Happening::Hurt { amount: 4 }, 2)]);
}

/// What: the avatar is found by the `game_start` event. Why: a character
/// import can come without `player.id`. How: two characters.
#[test]
fn the_game_start_names_the_avatar() {
    let root = save(json!({
        "game_start": [event(&[("avatar_id", "character_id", "7")], 1)],
        "character_takes_damage": [hurt("7", "3", 1), hurt("1", "9", 1)],
    }));
    let stats = read(&root, 90000, None, &mut BTreeSet::new());
    assert_eq!(lines(&stats), [(Happening::Hurt { amount: 3 }, 1)]);
}

/// What: unknown ids stay. Why: the save can name a removed mod. How: one
/// unknown skill and two rows that become equal.
#[test]
fn unknown_ids_stay_and_equal_rows_are_added() {
    let skill = |extra: &str| {
        event(
            &[
                ("character", "character_id", "1"),
                ("skill", "skill_id", "gone"),
                ("new_level", "int", "2"),
                ("ignored", "int", extra),
            ],
            2,
        )
    };
    let (stats, warnings) = run(&save(
        json!({"gains_skill_level": [skill("1"), skill("2")]}),
    ));
    assert!(warnings.is_empty());
    let level = Happening::SkillLevel {
        skill: "gone".into(),
        level: 2,
    };
    assert_eq!(lines(&stats), [(level, 4)]);
}

/// What: damaged entries. Why: a save must never be refused for them. How:
/// each alone gives no row and one warning.
#[test]
fn damaged_entries_give_one_warning_and_no_row() {
    let step = |name: &str, value: &str| {
        let mut row = swim(1);
        row[0][name] = json!(["text", value]);
        save(json!({"avatar_moves": [row]}))
    };
    let skill = |level: &str| {
        save(json!({"gains_skill_level": [event(
            &[("character", "character_id", "1"), ("skill", "skill_id", "gun"),
                ("new_level", "int", level)], 1)]}))
    };
    let mut cases = vec![
        step("movement_mode", "fly"),
        step("underwater", "2"),
        step("z", "11"),
        step("z", "-11"),
        step("terrain", ""),
        skill("0"),
        skill("11"),
        save(json!({"character_takes_damage": [hurt("1", "-3", 1)]})),
        save(json!({"character_takes_damage": [hurt("x", "3", 1)]})),
        save(json!({"character_takes_damage": [[{}, 1]]})),
        save(json!({"character_takes_damage": [5]})),
        save(json!({"character_takes_damage": 5})),
        json!({"stats_tracker": 5}),
        json!({"stats_tracker": {"data": []}}),
        json!({"kill_tracker": 5}),
        json!({"kill_tracker": {"kills": []}}),
        json!({"kill_tracker": {"kills": {"mon_dog": "x"}}}),
        json!({"kill_tracker": {"npc_kills": [5]}}),
    ];
    for root in cases.drain(..) {
        let (stats, warnings) = run(&root);
        assert_eq!(lines(&stats), [], "{root}");
        assert_eq!(warnings, BTreeSet::from([UNREADABLE.to_owned()]), "{root}");
    }
    assert_eq!(run(&save(json!({}))).1, BTreeSet::new());
    let (stats, _) = run(&json!({}));
    assert_eq!(lines(&stats), []);
}

/// What: a healing row with a negative amount. Why: BN `Character::heal`
/// sends `min(dam, max - hp)`, which is below zero for a part above its
/// maximum. How: import one next to a normal row.
#[test]
fn a_negative_healing_row_is_kept() {
    let root = save(json!({"character_heals_damage": [hurt("1", "-3", 2), hurt("1", "5", 1)]}));
    let (stats, warnings) = run(&root);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        lines(&stats),
        [
            (Happening::Healed { amount: -3 }, 2),
            (Happening::Healed { amount: 5 }, 1)
        ]
    );
    let text = serde_json::to_string(&stats).unwrap();
    assert_eq!(serde_json::from_str::<Statistics>(&text).unwrap(), stats);
    stats.check().unwrap();
}

/// What: marloss consumption and threshold events import from BN
/// `stats_tracker`, validate, and round-trip through JSON. Why: BN tracks
/// `consumes_marloss_item` and `crosses_marloss_threshold` for scores and
/// memorials. How: import both events for avatar 1 and another character.
#[test]
fn marloss_events_are_imported_and_round_trip() {
    let root = save(json!({
        "consumes_marloss_item": [
            event(&[("character", "character_id", "1"), ("itype", "itype_id", "marloss_berry")], 2),
            event(&[("character", "character_id", "2"), ("itype", "itype_id", "marloss_gel")], 1),
        ],
        "crosses_marloss_threshold": [
            event(&[("character", "character_id", "1")], 1),
        ],
    }));
    let (stats, warnings) = run(&root);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        lines(&stats),
        [
            (
                Happening::MarlossItem {
                    item: "marloss_berry".into(),
                },
                2,
            ),
            (Happening::MarlossThreshold, 1),
        ]
    );
    let text = serde_json::to_string(&stats).unwrap();
    assert_eq!(serde_json::from_str::<Statistics>(&text).unwrap(), stats);
    stats.check().unwrap();
}
