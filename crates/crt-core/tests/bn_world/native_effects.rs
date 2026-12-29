//! Effects without behaviour that a BN save brings. The rows and the times
//! are those of the capture `rusty_twilight_survivor_effects`.
use crt_core::{BnSave, BodyPart, MapSpec, Point, World};
use serde_json::{json, Value};

use super::{data, rewind};

const SECOND: u32 = 100;
const KEPT: &str = "Some effects are kept without their behaviour.";
const OMITTED: &str = "Unsupported temporary effects were omitted.";

fn row(id: &str, part: u8, name: &str, duration: u32, intensity: u16) -> (String, Value) {
    let key = part.to_string();
    let mut body = serde_json::Map::new();
    body.insert(
        key,
        json!({"eff_type": id, "duration": duration, "bp": name, "intensity": intensity,
            "start_turn": 43200}),
    );
    (id.into(), body.into())
}

/// The effects of the survivor right after BN added them.
fn captured() -> Value {
    let rows = [
        row("took_flumed", 12, "num_bp", 600, 1),
        row("took_prozac", 12, "num_bp", 60, 1),
        row("attention", 12, "num_bp", 3600, 3),
        row("disinfected", 0, "torso", 3600, 1),
        row("lying_down", 12, "num_bp", 1, 1),
        row("dermatik", 0, "torso", 1, 1),
        row("sleep_deprived", 12, "num_bp", 960, 3),
        row("hallu", 12, "num_bp", 30, 1),
        row("grabbed", 4, "arm_l", 40, 2),
        row("beartrap", 8, "leg_l", 1, 1),
    ];
    let effects: serde_json::Map<String, Value> = rows.into_iter().collect();
    json!({"turn": 43200, "player": {"name": "Dormant", "str_max": 8, "dex_max": 8,
        "int_max": 8, "per_max": 8, "stamina": 8000, "effects": effects}})
}

fn parsed() -> BnSave {
    BnSave::parse(&format!("# version 30\n{}", captured()), data()).unwrap()
}

fn start(save: &BnSave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.seed_combat(42);
    world.import_bn_save(save).unwrap();
    world
}

/// The seconds that the disinfectant on the torso has left.
fn disinfected(world: &World<'_>) -> u32 {
    let injuries = world.injuries().unwrap();
    injuries.part(BodyPart::Torso).disinfected_seconds
}

/// Id, part, intensity and the seconds left; permanent effects have none.
fn listed(world: &World<'_>) -> Vec<(String, String, u16, Option<u32>)> {
    world
        .dormant_effects()
        .map(|e| {
            (
                e.id.to_owned(),
                e.part.to_owned(),
                e.intensity,
                e.remaining_seconds,
            )
        })
        .collect()
}

fn entry(
    id: &str,
    part: &str,
    intensity: u16,
    left: Option<u32>,
) -> (String, String, u16, Option<u32>) {
    (id.into(), part.into(), intensity, left)
}

/// Import the captured rows. CRT has no behaviour for these, so each one must
/// show its id, part, level and time. Prozac is missing, because the mood
/// ledger already plays it, and the disinfectant is part of the treatment.
#[test]
fn effects_without_behaviour_keep_their_four_values() {
    let save = parsed();
    assert!(save.warnings().contains(KEPT));
    assert!(!save.warnings().contains(OMITTED));
    let world = start(&save);
    assert_eq!(
        listed(&world),
        [
            entry("beartrap", "leg_l", 1, None),
            entry("dermatik", "torso", 1, None),
            entry("lying_down", "num_bp", 1, Some(1)),
        ]
    );
    assert_eq!(disinfected(&world), 3600);
    // `hallu`, `grabbed`, `took_flumed` and `attention` have behaviour now:
    // they are timed effects.
    assert_eq!(hallu(&world), Some(u64::from(30 * SECOND)));
    assert_eq!(
        world.dormant_effects().find(|e| e.id == "took_flumed"),
        None
    );
    assert_eq!(world.dormant_effects().find(|e| e.id == "attention"), None);
    assert_eq!(
        world
            .native_modifiers()
            .find(|m| m.id == "attention")
            .map(|m| (m.part, m.intensity, m.remaining_moves)),
        Some(("num_bp", 3, u64::from(3600 * SECOND)))
    );
    assert_eq!(
        world
            .native_modifiers()
            .find(|m| m.id == "grabbed")
            .map(|m| (m.part, m.intensity, m.remaining_moves)),
        Some(("arm_l", 2, u64::from(40 * SECOND)))
    );
    let names: Vec<_> = world.dormant_effects().map(|e| e.name).collect();
    assert_eq!(names[0], Some("Stuck in beartrap"));
}

fn hallu(world: &World<'_>) -> Option<u64> {
    let mut rows = world.native_modifiers();
    rows.find(|m| m.id == "hallu").map(|m| m.remaining_moves)
}

/// BN removes an effect of N turns on turn N + 1: lying_down after 2 turns,
/// hallu after 31, grabbed after 41. Wait those times and compare with the
/// BN saves after 10 and 100 turns. Permanent effects stay.
#[test]
fn time_ends_them_as_bn_does_and_permanent_ones_stay() {
    let save = parsed();
    let mut world = start(&save);
    let mut passed = 0;
    let mut pass_to = |world: &mut World<'static>, second: u32| {
        world.advance_time((second - passed) * SECOND).unwrap();
        passed = second;
        listed(world)
    };
    let has = |list: &[(String, String, u16, Option<u32>)], id: &str| {
        list.iter().find(|e| e.0 == id).map(|e| e.3)
    };
    let one = pass_to(&mut world, 1);
    assert_eq!(has(&one, "lying_down"), Some(Some(0)));
    assert_eq!(has(&pass_to(&mut world, 2), "lying_down"), None);
    let _ten = pass_to(&mut world, 10);
    assert_eq!(
        world
            .native_modifiers()
            .find(|m| m.id == "grabbed")
            .map(|m| m.remaining_moves),
        Some(u64::from(30 * SECOND))
    );
    assert_eq!(
        world
            .native_modifiers()
            .find(|m| m.id == "took_flumed")
            .map(|m| m.remaining_moves),
        Some(u64::from(590 * SECOND))
    );
    assert_eq!(disinfected(&world), 3590);
    pass_to(&mut world, 31);
    assert_eq!(has(&pass_to(&mut world, 41), "grabbed"), None);
    assert!(world.native_modifiers().all(|m| m.id != "grabbed"));
    assert_eq!(hallu(&world), None);
    let late = pass_to(&mut world, 100);
    assert_eq!(
        late,
        [
            entry("beartrap", "leg_l", 1, None),
            entry("dermatik", "torso", 1, None),
        ]
    );
    assert_eq!(disinfected(&world), 3500);
}

/// Save halfway, load into a second import and go on. The list and the save
/// must be the same as without the break, and the import itself must survive
/// being written to the checkpoint.
#[test]
fn a_save_and_resume_in_the_middle_changes_nothing() {
    let save = parsed();
    let mut straight = start(&save);
    straight.advance_time(20 * SECOND).unwrap();
    let stored = serde_json::to_vec(&straight.snapshot().unwrap()).unwrap();
    let again: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    let mut resumed = start(&again);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(listed(&resumed), listed(&straight));
    straight.advance_time(20 * SECOND).unwrap();
    resumed.advance_time(20 * SECOND).unwrap();
    assert_eq!(listed(&resumed), listed(&straight));
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&straight.snapshot().unwrap()).unwrap()
    );
}

/// An import of 0.209.0 has no list. It loads and lists nothing. The same list
/// under the old rules, or a list that no import writes, is refused.
#[test]
fn earlier_imports_have_no_list_and_damaged_ones_are_refused() {
    let current = serde_json::to_value(parsed()).unwrap();
    assert!(current["actors"]["dormant"].is_array());
    let mut old = current.clone();
    rewind(&mut old, "0.209.0");
    // That release did not read the disinfectant either.
    assert_eq!(old["actors"]["wounds"][0]["kind"], "disinfected");
    old["actors"]["wounds"] = json!([]);
    let refused = |raw: Value| {
        serde_json::from_value::<BnSave>(raw).map_or(true, |save| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
            let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
            world.import_bn_save(&save).is_err()
        })
    };
    assert!(old["actors"].get("dormant").is_none());
    let mut forged = old.clone();
    forged["actors"]["dormant"] = current["actors"]["dormant"].clone();
    assert!(refused(forged));
    let save: BnSave = serde_json::from_value(old).unwrap();
    let mut world = start(&save);
    assert!(listed(&world).is_empty());
    world.advance_time(10 * SECOND).unwrap();
    assert!(listed(&world).is_empty());
    let mut swapped = current.clone();
    swapped["actors"]["dormant"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(refused(swapped));
    let mut twice = current;
    let first = twice["actors"]["dormant"][0].clone();
    twice["actors"]["dormant"]
        .as_array_mut()
        .unwrap()
        .insert(0, first);
    assert!(refused(twice));
}

fn save_with(rows: Vec<(String, Value)>) -> BnSave {
    let effects: serde_json::Map<String, Value> = rows.into_iter().collect();
    let mut raw = captured();
    raw["player"]["effects"] = effects.into();
    BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap()
}

/// BN builds these effects each turn from the thirst, the radiation, the body
/// temperature and other values. CRT keeps no entry that would stay for ever.
/// Only the ones from the temperature, which CRT does not import, are
/// reported as omitted.
#[test]
fn effects_that_bn_builds_from_values_get_no_entry() {
    let from_values = [
        "pkill",
        "happy",
        "sad",
        "irradiated",
        "stim",
        "depressants",
        "stim_overdose",
        "thirsty",
        "sleep_deprived",
    ];
    let save = save_with(
        from_values
            .iter()
            .map(|id| row(id, 12, "num_bp", 12, 1))
            .collect(),
    );
    assert!(listed(&start(&save)).is_empty());
    assert!(!save.warnings().contains(OMITTED) && !save.warnings().contains(KEPT));
    for id in [
        "cold",
        "hot",
        "hot_speed",
        "frostbite",
        "frostbite_recovery",
    ] {
        let save = save_with(vec![row(id, 0, "torso", 1, 1)]);
        assert!(listed(&start(&save)).is_empty(), "{id}");
        assert!(save.warnings().contains(OMITTED), "{id}");
    }
}

/// The amount of mutagen in the body is only the duration of this effect, so
/// it must survive the import. BN gives it no name and shows nothing.
#[test]
fn the_accumulated_mutagen_is_kept_but_hidden() {
    let save = save_with(vec![row("accumulated_mutagen", 12, "num_bp", 345_600, 2)]);
    let mut world = start(&save);
    world.advance_time(10 * SECOND).unwrap();
    assert_eq!(
        listed(&world),
        [entry("accumulated_mutagen", "num_bp", 2, None)]
    );
    assert!(world.dormant_effects().all(|e| e.hidden));
    let stored = serde_json::to_value(&save).unwrap();
    assert_eq!(stored["actors"]["dormant"][0]["seconds"], 345_600);
}

/// BN computes the level of some effects from the time that is left: one for
/// every day of lucidity and one for every 100 seconds of deafness.
/// Pass a level border, also across a save. CRT has a rule for deafness, so
/// the survivor hears less instead of having an entry without behaviour.
#[test]
fn the_level_follows_the_time_that_is_left() {
    let save = save_with(vec![
        row("feral_killed_recently", 12, "num_bp", 86_400, 2),
        row("deaf", 12, "num_bp", 250, 3),
    ]);
    let mut world = start(&save);
    let levels = |world: &World<'_>| -> Vec<u16> {
        let deaf = world.deafness().map(|d| d.level);
        deaf.into_iter()
            .chain(world.dormant_effects().map(|e| e.intensity))
            .collect()
    };
    assert_eq!(
        listed(&world),
        [entry("feral_killed_recently", "num_bp", 2, Some(86_400))]
    );
    assert_eq!(levels(&world), [3, 2]);
    world.advance_time(SECOND).unwrap();
    assert_eq!(levels(&world), [3, 1]);
    world.advance_time(89 * SECOND).unwrap();
    let names: Vec<_> = world.dormant_effects().map(|e| e.name).collect();
    assert_eq!(levels(&world), [2, 1]);
    let stored = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(levels(&resumed), [2, 1]);
    assert_eq!(
        resumed
            .dormant_effects()
            .map(|e| e.name)
            .collect::<Vec<_>>(),
        names
    );
}

/// CRT can start a painkiller in play, so an imported one is a row of the
/// effect store and not an entry without behaviour. A further pill then makes
/// it longer, as in BN, instead of starting a second effect.
#[test]
fn an_imported_painkiller_is_extended_by_the_next_dose() {
    let save = save_with(vec![row("pkill1", 12, "num_bp", 100, 1)]);
    assert!(!save.warnings().contains(KEPT) && !save.warnings().contains(OMITTED));
    let mut world = start(&save);
    assert!(listed(&world).is_empty());
    assert_eq!(
        world
            .native_modifiers()
            .filter(|m| m.id == "pkill1")
            .count(),
        1
    );
    let dose = crt_core::Dose {
        id: "pkill1",
        seconds: 100,
        ..Default::default()
    };
    assert_eq!(
        world.take_dose(dose).unwrap(),
        crt_core::DoseOutcome::Extended
    );
    assert_eq!(
        world
            .native_modifiers()
            .filter(|m| m.id == "pkill1")
            .count(),
        1
    );
    let stored = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        stored
    );
}

/// BN drops an effect that no effect type has, for example from a removed mod.
/// Buffs of martial arts have their types from the styles.
#[test]
fn an_unknown_effect_is_omitted() {
    let save = save_with(vec![row("no_such_effect", 12, "num_bp", 100, 1)]);
    assert!(listed(&start(&save)).is_empty());
    assert!(save.warnings().contains(OMITTED) && !save.warnings().contains(KEPT));
    let save = save_with(vec![row("mabuff:some_buff", 12, "num_bp", 100, 1)]);
    assert_eq!(listed(&start(&save)).len(), 1);
}

/// A save holds only what play changed, so it must not load on an import that
/// has other entries without behaviour: another time, level or none at all.
#[test]
fn a_save_refuses_an_import_with_other_entries() {
    let hallu =
        |seconds, intensity| save_with(vec![row("hallu", 12, "num_bp", seconds, intensity)]);
    let stored = serde_json::to_vec(&start(&hallu(30, 1)).snapshot().unwrap()).unwrap();
    for other in [hallu(31, 1), hallu(30, 2), save_with(vec![])] {
        assert!(start(&other)
            .restore_snapshot(
                &serde_json::from_slice(&stored).unwrap(),
                |_| unreachable!()
            )
            .is_err());
    }
}

/// Change a checkpoint so that it names an entry that no import writes: an
/// effect that BN builds itself, a permanent type as timed, a timed modifier
/// and an unknown id. Each one is refused.
#[test]
fn entries_that_no_import_writes_are_refused() {
    let current = serde_json::to_value(save_with(vec![row("hallu", 12, "num_bp", 30, 1)])).unwrap();
    for id in ["thirsty", "cold", "beartrap", "cig", "no_such_effect"] {
        let mut forged = current.clone();
        forged["actors"]["dormant"][0]["id"] = id.into();
        let Ok(save) = serde_json::from_value::<BnSave>(forged) else {
            continue;
        };
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        assert!(world.import_bn_save(&save).is_err(), "{id}");
    }
}

/// Both BN worlds were saved five minutes after setting an alarm. Import the
/// remaining seconds once, even after serializing the campaign's initial state.
#[test]
fn native_alarm_uses_the_remaining_duration() {
    for (turn, seconds) in [(1_327_202, 1_500), (1_332_902, 3_300)] {
        let files = super::Files::new();
        files.write(
            "test.sav",
            json!({
                "turn": turn,
                "player": {
                    "id": 1, "name": "Rowan", "abs_pos": [-7, -7, 0],
                    "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                    "stamina": 8000, "worn": [{"typeid": "wristwatch"}],
                    "effects": {"alarm_clock": {"12": {
                        "eff_type": "alarm_clock", "duration": seconds, "bp": "num_bp",
                        "intensity": 1, "start_turn": turn - 300
                    }}}
                }
            }),
        );
        let saved = serde_json::to_vec(&files.load().unwrap()).unwrap();
        let world = super::start(&serde_json::from_slice(&saved).unwrap());
        assert_eq!(world.elapsed_moves(), 0);
        assert_eq!(
            world.until_alarm(),
            Some(u64::from(seconds * crt_core::MOVES_PER_TURN))
        );
    }
}

/// A survivor-only import can have just one turn left. Resume one move before
/// the ring, then restore the spent or cancelled alarm over the same import.
#[test]
fn native_alarm_rings_once_and_stays_cleared() {
    let mut raw = captured();
    raw["player"]["worn"] = json!([{"typeid": "wristwatch"}]);
    raw["player"]["effects"] = json!({"alarm_clock": row("alarm_clock", 12, "num_bp", 1, 1).1});
    raw["player"]["effects"]["alarm_clock"]["12"]["bp"] = json!(12);
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let resume = |world: &World<'_>| {
        let mut copy = start(&save);
        copy.restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        copy
    };
    let mut world = start(&save);
    world.advance_time(SECOND - 1).unwrap();
    assert!(!world.alarm_rang());
    let mut copy = resume(&world);
    assert_eq!(copy.until_alarm(), Some(1));
    copy.advance_time(1).unwrap();
    assert_eq!(copy.take_body_news().rang, Some(false));
    assert_eq!(resume(&copy).alarm_at(), None);

    world.clear_alarm();
    let mut cancelled = resume(&world);
    cancelled.advance_time(SECOND).unwrap();
    assert_eq!(cancelled.alarm_at(), None);
    assert!(!cancelled.alarm_rang());
}

/// An expired alarm already rang, and waking a BN sleeper clears the alarm.
/// Sleep debt alone leaves the alarm pending even after the clock was dropped.
#[test]
fn native_alarm_distinguishes_sleep_from_sleep_debt() {
    let alarm = |seconds| row("alarm_clock", 12, "num_bp", seconds, 1);
    for rows in [
        vec![],
        vec![alarm(0)],
        vec![alarm(60), row("sleep", 12, "num_bp", 300, 1)],
        vec![row("slept_through_alarm", 12, "num_bp", 1, 1)],
    ] {
        let save = save_with(rows);
        assert!(serde_json::to_value(&save).unwrap()["actors"]["effects"]
            .get("alarm_seconds")
            .is_none());
        assert_eq!(start(&save).alarm_at(), None);
    }
    let mut world = start(&save_with(vec![
        alarm(1),
        row("sleep_deprived", 12, "num_bp", 60, 1),
    ]));
    assert!(!world.has_alarm_clock());
    assert_eq!(world.until_alarm(), Some(u64::from(SECOND)));
    world.advance_time(SECOND).unwrap();
    assert!(!world.alarm_rang());
    assert_eq!(world.alarm_at(), None);
}

/// Only a timed whole-body alarm can be scheduled.
/// A normalized import cannot put the timer into an older campaign.
#[test]
fn native_alarm_rejects_invalid_times_and_earlier_rules() {
    let mut permanent = row("alarm_clock", 12, "num_bp", 60, 1);
    permanent.1["12"]["permanent"] = json!(true);
    for invalid in [
        permanent,
        row("alarm_clock", 0, "torso", 60, 1),
        row("alarm_clock", 12, "num_bp", 60, 2),
    ] {
        let save = save_with(vec![invalid]);
        assert!(save.warnings().contains(OMITTED));
        assert_eq!(start(&save).alarm_at(), None);
    }
    let full_day = save_with(vec![row("alarm_clock", 12, "num_bp", 86_400, 1)]);
    assert_eq!(
        start(&full_day).until_alarm(),
        Some(u64::from(86_400 * SECOND))
    );
    let mut raw = serde_json::to_value(save_with(vec![])).unwrap();
    let valid = |v| serde_json::from_value::<BnSave>(v).is_ok_and(|s| s.validate().is_ok());
    for bad in [json!(0), json!(i32::MAX as u32 + 1), Value::Null] {
        let mut forged = raw.clone();
        forged["actors"]["effects"]["alarm_seconds"] = bad;
        assert!(!valid(forged));
    }
    rewind(&mut raw, "0.209.0");
    assert!(valid(raw.clone()));
    raw["actors"]["effects"]["alarm_seconds"] = json!(1);
    assert!(!valid(raw));
}

/// BN added two sleep alarms to a seven-hour timer with a half-hour wait in
/// between. Only this original deadline may exceed CRT's one-day limit.
#[test]
fn native_alarm_can_span_more_than_one_day() {
    let save = save_with(vec![row("alarm_clock", 12, "num_bp", 88_200, 1)]);
    let mut world = start(&save);
    let deadline = u64::from(88_200 * SECOND);
    assert_eq!(world.alarm_at(), Some(deadline));
    world.advance_time(SECOND).unwrap();
    let snapshot = world.snapshot().unwrap();
    let mut copy = start(&save);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(copy.until_alarm(), Some(deadline - u64::from(SECOND)));
    let mut bad = serde_json::to_value(&snapshot).unwrap();
    bad["alarm_at"] = json!(deadline + 1);
    assert!(start(&save)
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}
