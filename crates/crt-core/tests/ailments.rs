//! Timed effects that begin in play. The numbers in the tables come from the
//! saves of `rusty_twilight_timed_effects`, a test that gives the same doses
//! to a survivor of BN.
use crt_core::{
    BnSave, Calendar, Catalog, Dose, DoseOutcome, MapSpec, Point, Survivor, Symptom, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

#[path = "common/older.rs"]
pub(crate) mod older;

const SECOND: u32 = 100;
const MINUTE: u32 = 60;
/// The turn at which most of the BN cases start. No periodic change of ten
/// minutes falls on a save.
const START: u32 = 43_300;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn blank() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.seed_combat(42);
    world
}

fn character(turn: u32, traits: &[&str]) -> Value {
    json!({"turn": turn, "player": {
        "name": "Doses", "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
        "stamina": 8000, "traits": traits
    }})
}

fn import(raw: &Value) -> World<'static> {
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut world = blank();
    world.import_bn_save(&save).unwrap();
    world
}

/// The survivor of the BN cases, without any effect.
fn rested(turn: u32) -> World<'static> {
    import(&character(turn, &[]))
}

/// A new CRT campaign, which starts at noon of the first day.
fn campaign(wave: Wave) -> World<'static> {
    let mut world = blank();
    world.enable_wave(wave).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world.enable_disease_progression().unwrap();
    world.enable_parasites().unwrap();
    world
        .enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    world
}

fn give(world: &mut World<'_>, id: &str, seconds: u32, intensity: u16) -> DoseOutcome {
    give_part(world, id, seconds, intensity, None)
}

fn give_part(
    world: &mut World<'_>,
    id: &str,
    seconds: u32,
    intensity: u16,
    part: Option<&str>,
) -> DoseOutcome {
    let dose = Dose {
        id,
        seconds,
        part,
        intensity,
    };
    world.take_dose(dose).unwrap()
}

fn wait(world: &mut World<'_>, seconds: u32) {
    world.advance_time(seconds * SECOND).unwrap();
}

/// Strength, dexterity, perception, intelligence and speed, as BN adds them.
fn total(world: &World<'_>) -> [i32; 5] {
    world.native_modifiers().fold([0; 5], |sum, e| {
        let next = [
            e.strength,
            e.dexterity,
            e.perception,
            e.intelligence,
            e.speed,
        ];
        std::array::from_fn(|i| sum[i] + next[i])
    })
}

/// Seconds left and level of an effect on the whole body.
fn left(world: &World<'_>, id: &str) -> Option<(u32, u16)> {
    left_on(world, id, "num_bp")
}

fn left_on(world: &World<'_>, id: &str, part: &str) -> Option<(u32, u16)> {
    let mut found = world
        .native_modifiers()
        .filter(|e| e.id == id && e.part == part);
    let first = found.next()?;
    assert!(found.next().is_none(), "{id} is listed twice");
    Some((
        (first.remaining_moves / u64::from(SECOND)) as u32,
        first.intensity,
    ))
}

fn painkiller(world: &World<'_>) -> u16 {
    world.needs().unwrap().effect_symptoms.unwrap().painkiller
}

fn saved(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn restore(start: &World<'static>, state: &Value) -> anyhow::Result<World<'static>> {
    let mut copy = start.clone();
    copy.restore_snapshot(&serde_json::from_value(state.clone())?, |_| unreachable!())?;
    Ok(copy)
}

/// Save, load into a new game and go on from there.
fn reload(start: &World<'static>, world: &World<'_>) -> World<'static> {
    let state = saved(world);
    let copy = restore(start, &state).unwrap();
    assert_eq!(saved(&copy), state);
    copy
}

/// Take five effects and look at them every ten minutes until all are over.
/// The antitoxin ends first, which makes the paralysis worse again. Reload at
/// each stage, and do it both after an import and in a new campaign, because
/// both use the same list.
#[test]
fn five_effects_follow_the_course_of_bn() {
    let doses = [
        ("paralyzepoison", 25, 8),
        ("antitoxin", 15, 1),
        ("relax_gas", 26, 1),
        ("lack_sleep", 45, 1),
        ("drunk", 35, 1),
    ];
    let samples = [
        (8, 3, [-3, -5, -6, -4, -29]),
        (7, 3, [-3, -5, -6, -4, -26]),
        (6, 3, [-3, -6, -6, -4, -35]),
        (0, 3, [0, -1, -2, -2, -5]),
        (0, 2, [-1, -1, -2, -2, -5]),
        (0, 0, [0; 5]),
    ];
    for (start, before) in [
        (rested(START), 0),
        // One hundred seconds after noon the clock reads the same.
        (campaign(Wave::CURRENT), START - 43_200),
    ] {
        let mut world = start.clone();
        if before > 0 {
            wait(&mut world, before);
        }
        for (id, minutes, level) in doses {
            assert_eq!(
                give(&mut world, id, minutes * MINUTE, level),
                DoseOutcome::Started
            );
        }
        for (i, (paralysis, relief, bonus)) in samples.into_iter().enumerate() {
            if i > 0 {
                wait(&mut world, 10 * MINUTE);
            }
            let age = 10 * i as u32;
            for (id, minutes, _) in doses {
                let level = if id == "paralyzepoison" { paralysis } else { 1 };
                let expected =
                    (minutes > age).then(|| ((minutes.saturating_sub(age)) * MINUTE, level));
                assert_eq!(left(&world, id), expected, "{id} at {age}");
            }
            assert_eq!(painkiller(&world), relief, "at {age}");
            assert_eq!(total(&world), bonus, "at {age}");
            world = reload(&start, &world);
        }
        assert_eq!(world.native_modifiers().count(), 0);
    }
}

/// The same effect again gets longer, up to its limit. The level then comes
/// from the duration, from the dose or from a fixed step of the effect.
#[test]
fn a_repeated_dose_adds_time_and_levels_as_in_bn() {
    type Row = (
        &'static str,
        &'static [(u32, u16, u32, u16)],
        [i32; 5],
        [i32; 5],
    );
    // Seconds and level of each dose, then what is left. The bonus is the
    // one after the first and after the last dose.
    let rows: [Row; 7] = [
        (
            "paralyzepoison",
            &[(300, 0, 300, 1), (300, 0, 600, 2), (300, 0, 900, 3)],
            [0, 0, 0, 0, -5],
            [0, -1, 0, 0, -15],
        ),
        (
            "dazed",
            &[(240, 0, 240, 1), (240, 0, 480, 3), (240, 0, 600, 5)],
            [0, -2, -5, 0, 0],
            [0, -2, -5, 0, -12],
        ),
        (
            "paralyzepoison",
            &[(300, 8, 300, 8), (300, 3, 600, 3), (300, 0, 900, 4)],
            [0, -2, 0, 0, -40],
            [0, -1, 0, 0, -20],
        ),
        (
            "paralyzepoison",
            &[(120, 19, 120, 19), (120, 0, 240, 20), (2400, 0, 1800, 20)],
            [0, -6, 0, 0, -95],
            [0, -6, 0, 0, -100],
        ),
        (
            "relax_gas",
            &[(1200, 0, 1200, 1), (1200, 0, 1800, 1)],
            [-3, -3, -4, -2, 0],
            [-3, -3, -4, -2, 0],
        ),
        (
            "zapped",
            &[(1, 0, 1, 1), (2, 0, 1, 1), (5, 0, 2, 1)],
            [0, -100, 0, 0, -1000],
            [0, -100, 0, 0, -1000],
        ),
        (
            "drunk",
            &[(5400, 0, 5400, 1), (5400, 0, 10800, 2)],
            [1, 0, 0, 0, 0],
            [0, -1, -1, -1, 0],
        ),
    ];
    let start = rested(START);
    for (id, doses, first, last) in rows {
        let mut world = start.clone();
        for (i, &(seconds, level, expected, intensity)) in doses.iter().enumerate() {
            let outcome = give(&mut world, id, seconds, level);
            let again = i > 0;
            assert_eq!(outcome == DoseOutcome::Extended, again, "{id} {i}");
            assert_eq!(left(&world, id), Some((expected, intensity)), "{id} {i}");
            if !again {
                assert_eq!(total(&world), first, "{id}");
            }
            world = reload(&start, &world);
        }
        assert_eq!(total(&world), last, "{id}");
        // A second drink adds time, not another share of its painkiller.
        assert_eq!(painkiller(&world), if id == "drunk" { 3 } else { 0 });
    }
}

/// The five sums reach the values the game plays with. Feel worse, wait until
/// it is over and be as strong, sharp and fast as before.
#[test]
fn attributes_and_speed_change_and_return() {
    let start = campaign(Wave::CURRENT);
    let mut world = start.clone();
    let healthy = (
        world.load().capacity_mg,
        world.perception(),
        world.speed(),
        world.survivor().unwrap(),
    );
    give(&mut world, "relax_gas", 60, 0);
    give(&mut world, "paralyzepoison", 60, 2);
    assert!(world.load().capacity_mg < healthy.0);
    assert_eq!(world.perception(), healthy.1 - 4);
    assert_eq!(world.speed(), healthy.2 - 10);
    wait(&mut world, 30);
    let mut world = reload(&start, &world);
    assert_eq!(world.perception(), healthy.1 - 4);
    wait(&mut world, 31);
    assert_eq!(world.load().capacity_mg, healthy.0);
    assert_eq!(world.perception(), healthy.1);
    assert_eq!(world.speed(), healthy.2);
    // Nothing is left that a save would have to remember.
    assert!(saved(&world).get("ailments").is_none());
}

/// Each part has its own timer and a hand counts as its arm. Hit an arm and
/// the torso and check that the penalties add up.
#[test]
fn body_parts_keep_their_own_poison() {
    let start = rested(START);
    let mut world = start.clone();
    give_part(&mut world, "poison", 300, 0, Some("hand_l"));
    assert_eq!(left_on(&world, "poison", "arm_l"), Some((300, 1)));
    assert_eq!(total(&world), [-2, -1, -2, 0, 0]);
    let mut world = reload(&start, &world);
    assert_eq!(
        give_part(&mut world, "poison", 300, 0, Some("arm_l")),
        DoseOutcome::Extended
    );
    assert_eq!(
        give_part(&mut world, "poison", 300, 0, Some("torso")),
        DoseOutcome::Started
    );
    assert_eq!(left_on(&world, "poison", "arm_l"), Some((600, 1)));
    assert_eq!(left_on(&world, "poison", "torso"), Some((300, 1)));
    assert_eq!(total(&world), [-4, -2, -4, 0, 0]);
    assert!(world.end_effect("poison", Some("torso")).unwrap());
    assert_eq!(total(&world), [-2, -1, -2, 0, 0]);
    assert!(world.end_effect("poison", None).unwrap());
    assert!(!world.end_effect("poison", None).unwrap());
    assert_eq!(total(&world), [0; 5]);
}

/// A trait or an antidote weakens a poison but leaves its timer alone.
#[test]
fn resistance_weakens_but_does_not_shorten() {
    let weak = [0, -2, -1, 0, -24];
    for (traits, antidote, bonus) in [
        (&[][..], false, [-2, -3, -2, 0, -40]),
        (&["POISRESIST"][..], false, weak),
        (&[][..], true, weak),
    ] {
        let mut world = import(&character(START, traits));
        give_part(&mut world, "poison", 300, 0, Some("torso"));
        give(&mut world, "paralyzepoison", 300, 8);
        if antidote {
            give(&mut world, "antitoxin", 300, 0);
        }
        assert_eq!(left(&world, "paralyzepoison"), Some((300, 8)));
        assert_eq!(total(&world), bonus);
    }
}

/// Paralysis loses a level when the clock passes a full ten minutes, but not
/// while its timer is full. Start one second before noon.
#[test]
fn levels_fall_on_the_clock_and_not_from_a_full_timer() {
    for (seconds, level) in [(1800, 5), (1799, 4)] {
        let mut world = rested(43_199);
        give(&mut world, "paralyzepoison", seconds, 5);
        wait(&mut world, 1);
        assert_eq!(
            left(&world, "paralyzepoison"),
            Some((seconds - 1, level)),
            "{seconds}"
        );
    }
}

/// The first level of a stimpack is a penalty, the second one a help. The
/// level follows the time that is left, so it falls again on the way.
#[test]
fn a_stimpack_changes_level_with_its_duration() {
    let (weak, strong) = ([0, -2, -1, -2, -5], [1, 2, 3, -3, 10]);
    let start = rested(START);
    let mut world = start.clone();
    give(&mut world, "stimpack", 40, 0);
    assert_eq!(total(&world), weak);
    give(&mut world, "stimpack", 40, 0);
    assert_eq!(left(&world, "stimpack"), Some((80, 2)));
    assert_eq!(total(&world), strong);
    wait(&mut world, 30);
    let mut world = reload(&start, &world);
    assert_eq!(left(&world, "stimpack"), Some((50, 2)));
    assert_eq!(total(&world), strong);
    wait(&mut world, 1);
    assert_eq!(left(&world, "stimpack"), Some((49, 1)));
    assert_eq!(total(&world), weak);
    wait(&mut world, 50);
    assert_eq!(left(&world, "stimpack"), None);
}

/// Adrenaline acts in its last second and leaves a comedown behind, also when
/// it is cut short. A second comedown extends the first. Reload at each step.
#[test]
fn adrenaline_ends_in_one_growing_comedown() {
    let (rush, crash) = ([2, 2, 1, -8, 20], [-2, -2, -1, -1, -10]);
    let start = rested(START);
    let mut world = start.clone();
    give(&mut world, "adrenaline", 180, 0);
    give(&mut world, "adrenaline", 180, 0);
    assert_eq!(left(&world, "adrenaline"), Some((300, 1)));
    for (seconds, adrenaline, comedown, bonus) in [
        (300, Some((0, 1)), None, rush),
        (1, None, Some((60, 1)), crash),
        (30, None, Some((30, 1)), crash),
    ] {
        wait(&mut world, seconds);
        assert_eq!(left(&world, "adrenaline"), adrenaline);
        assert_eq!(left(&world, "adrenaline_comedown"), comedown);
        assert_eq!(total(&world), bonus);
        world = reload(&start, &world);
    }
    give(&mut world, "adrenaline", 10, 0);
    assert_eq!(total(&world), [0, 0, 0, -9, 10]);
    let mut world = reload(&start, &world);
    wait(&mut world, 11);
    assert_eq!(left(&world, "adrenaline"), None);
    assert_eq!(left(&world, "adrenaline_comedown"), Some((79, 1)));
    let mut world = reload(&start, &world);
    wait(&mut world, 80);
    assert_eq!(total(&world), [0; 5]);

    let mut world = start.clone();
    give(&mut world, "adrenaline", 180, 0);
    assert!(world.end_effect("adrenaline", None).unwrap());
    assert_eq!(total(&world), [0; 5]);
    // The comedown is still to come, so half a second must not lose it.
    world.advance_time(SECOND / 2).unwrap();
    let mut world = reload(&start, &world);
    world.advance_time(SECOND / 2).unwrap();
    assert_eq!(left(&world, "adrenaline_comedown"), Some((60, 1)));
    assert_eq!(total(&world), crash);
}

/// A jet injector drives poison out one second later and keeps new poison
/// away until its own last second is over.
#[test]
fn a_jet_injector_drives_poison_out_and_keeps_it_away() {
    let start = rested(START);
    let mut world = start.clone();
    let poison = |world: &mut World<'_>| give_part(world, "badpoison", 600, 0, Some("torso"));
    poison(&mut world);
    give(&mut world, "jetinjector", 40, 0);
    assert_eq!(total(&world), [-4, -4, -4, -1, -10]);
    let mut world = reload(&start, &world);
    wait(&mut world, 1);
    assert_eq!(poison(&mut world), DoseOutcome::Blocked);
    assert_eq!(left_on(&world, "badpoison", "torso"), None);
    assert_eq!(left(&world, "jetinjector"), Some((39, 1)));
    assert_eq!(total(&world), [-1, -2, -2, -1, 0]);
    wait(&mut world, 39);
    assert_eq!(left(&world, "jetinjector"), Some((0, 1)));
    assert_eq!(poison(&mut world), DoseOutcome::Blocked);
    wait(&mut world, 1);
    assert_eq!(poison(&mut world), DoseOutcome::Started);
    assert_eq!(left_on(&world, "badpoison", "torso"), Some((600, 1)));
    assert_eq!(total(&world), [-3, -2, -2, 0, -10]);
}

/// In BN an injector drives poison out one second after both are there, no
/// matter which dose came last. Take poison, the injector and more poison in
/// one second. The longer poison must leave as the first one would have.
#[test]
fn a_jet_injector_also_drives_out_a_second_dose() {
    let start = rested(START);
    let mut world = start.clone();
    let poison = |world: &mut World<'_>| give_part(world, "badpoison", 600, 0, Some("torso"));
    poison(&mut world);
    give(&mut world, "jetinjector", 40, 0);
    assert_eq!(poison(&mut world), DoseOutcome::Extended);
    assert_eq!(left_on(&world, "badpoison", "torso"), Some((1200, 1)));
    let mut world = reload(&start, &world);
    wait(&mut world, 1);
    assert_eq!(left_on(&world, "badpoison", "torso"), None);
    assert_eq!(total(&world), [-1, -2, -2, -1, 0]);
}

/// The importer reads the same rules: an injector and a poison in one save
/// part after one second, and an effect in its last second still acts.
#[test]
fn imported_effects_follow_the_same_rules() {
    let effect = |id: &str, part: u8, seconds: u32| {
        json!({part.to_string(): {
            "eff_type": id, "bp": part, "duration": seconds, "intensity": 1
        }})
    };
    let mut raw = character(START, &[]);
    raw["player"]["effects"] = json!({
        "badpoison": effect("badpoison", 0, 600), "jetinjector": effect("jetinjector", 12, 40)
    });
    let mut world = import(&raw);
    assert_eq!(total(&world), [-4, -4, -4, -1, -10]);
    wait(&mut world, 1);
    assert_eq!(total(&world), [-1, -2, -2, -1, 0]);

    let mut raw = character(START, &[]);
    raw["player"]["effects"] = json!({"adrenaline": effect("adrenaline", 12, 0)});
    let start = import(&raw);
    let mut world = start.clone();
    assert_eq!(total(&world), [2, 2, 1, -8, 20]);
    wait(&mut world, 1);
    assert_eq!(left(&world, "adrenaline_comedown"), Some((60, 1)));
    // The aftereffect of an imported effect can be treated like any other.
    let mut world = reload(&start, &world);
    assert!(world.end_effect("adrenaline_comedown", None).unwrap());
    let mut world = reload(&start, &world);
    wait(&mut world, 5);
    assert_eq!(total(&world), [0; 5]);
}

/// A dose on top of an imported effect must give what a survivor has who took
/// both in play. Compare the two after each minute, and reload the one that
/// needs the imported rows and the new ones together.
#[test]
fn imported_and_new_doses_form_one_list() {
    let mut raw = character(START, &[]);
    raw["player"]["effects"] = json!({
        "paralyzepoison": {"12": {
            "eff_type": "paralyzepoison", "bp": 12, "duration": 600, "intensity": 4
        }},
        "adrenaline": {"12": {
            "eff_type": "adrenaline", "bp": 12, "duration": 90, "intensity": 1
        }}
    });
    let start = import(&raw);
    let mut mixed = start.clone();
    let untouched = saved(&mixed);
    assert!(untouched.get("ailments").is_none());
    let mut played = rested(START);
    give(&mut played, "adrenaline", 90, 0);
    give(&mut played, "paralyzepoison", 600, 4);
    for world in [&mut mixed, &mut played] {
        wait(world, 30);
        give(world, "paralyzepoison", 300, 0);
        give(world, "adrenaline", 30, 0);
        give(world, "glare", 200, 0);
    }
    for minute in 0..16 {
        let list = |w: &World<'_>| {
            let mut rows: Vec<_> = w
                .native_modifiers()
                .map(|e| serde_json::to_string(&e).unwrap())
                .collect();
            rows.sort();
            rows
        };
        assert_eq!(list(&mixed), list(&played), "minute {minute}");
        let state = saved(&mixed);
        assert_eq!(state["native_modifiers"], untouched["native_modifiers"]);
        assert!(state.get("ailments").is_some());
        mixed = reload(&start, &mixed);
        wait(&mut mixed, MINUTE);
        wait(&mut played, MINUTE);
    }
    // The imported rows are over, and the save must not bring them back.
    assert_eq!(mixed.native_modifiers().count(), 0);
    let empty = saved(&mixed);
    assert_eq!(empty["ailments"]["spans"], json!([]));
    assert_eq!(reload(&start, &mixed).native_modifiers().count(), 0);
}

/// One long wait and many short ones have to leave the same bytes, with
/// aftereffects, symptoms and painkiller in the middle of the wait.
#[test]
fn split_waits_leave_the_same_save() {
    let start = campaign(Wave::CURRENT);
    let mut whole = start.clone();
    for (id, seconds, level) in [
        ("adrenaline", 100, 0),
        ("drunk", 900, 0),
        ("smoke", 200, 0),
        ("pkill2", 700, 0),
    ] {
        give(&mut whole, id, seconds, level);
    }
    let mut split = whole.clone();
    wait(&mut whole, 1000);
    for _ in 0..40 {
        split.advance_time(25 * SECOND - 50).unwrap();
        split.advance_time(50).unwrap();
        split = reload(&start, &split);
    }
    assert_eq!(saved(&whole), saved(&split));
}

/// Painkillers exist only in play, so the import does not know them. They
/// fill up the painkiller of a new campaign, and the pain comes back later.
#[test]
fn painkillers_work_in_a_new_campaign() {
    let start = campaign(Wave::CURRENT);
    let mut world = start.clone();
    assert!(data().modifier_rule("pkill1").is_none());
    assert_eq!(painkiller(&world), 0);
    give(&mut world, "pkill1", 240, 0);
    let effect = world.native_modifiers().next().unwrap();
    assert_eq!(world.modifier_symptoms(effect), [Symptom::Painkiller]);
    wait(&mut world, 200);
    let relief = painkiller(&world);
    assert!(relief > 0);
    let mut world = reload(&start, &world);
    assert_eq!(painkiller(&world), relief);
    wait(&mut world, 3 * 60 * MINUTE);
    assert_eq!(painkiller(&world), 0);
}

/// In BN every ten points of painkiller cost one point of speed. Raise the
/// value with a strong drug and compare. It is no effect of its own, so nobody
/// can take it, the list does not show it, and an older game ignores it.
#[test]
fn painkillers_slow_the_survivor_down() {
    let start = campaign(Wave::CURRENT);
    let mut world = start.clone();
    let healthy = world.speed();
    give(&mut world, "pkill3", 900, 0);
    let mut penalties = std::collections::BTreeSet::new();
    for _ in 0..9 {
        wait(&mut world, 100);
        let penalty = u32::from(painkiller(&world) / 10);
        assert_eq!(world.speed(), healthy - penalty);
        penalties.insert(penalty);
        world = reload(&start, &world);
    }
    assert!(penalties.contains(&0) && penalties.contains(&6));
    wait(&mut world, 1);
    assert_eq!(world.native_modifiers().count(), 0);
    let dose = Dose {
        id: "pkill",
        seconds: 60,
        ..Dose::default()
    };
    assert!(world.take_dose(dose).is_err());

    let mut raw = character(START, &[]);
    raw["player"]["pkill"] = json!(64);
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut older = serde_json::to_value(&save).unwrap();
    older::rewind(&mut older, "0.208.0");
    let mut speeds = Vec::new();
    for save in [save, serde_json::from_value(older).unwrap()] {
        let mut world = blank();
        world.import_bn_save(&save).unwrap();
        assert_eq!(painkiller(&world), 64);
        speeds.push(world.speed());
    }
    assert_eq!(speeds, [94, 100]);
}

/// BN moves health toward its target with fractions of a point. Import the
/// decimals of a measured save, and check the numbers of the next stages.
#[test]
fn health_keeps_the_fractions_of_the_save() {
    let mut raw = character(43_100, &[]);
    raw["player"]["healthy"] = json!(10.0);
    raw["player"]["healthy_mod"] = json!(20.0);
    let mut world = import(&raw);
    give(&mut world, "meth", 900, 0);
    assert_eq!(total(&world), [0, 0, 1, 0, 5]);
    // Meth lowers the target every twelve minutes and health at noon.
    for (target, fraction) in [(18, 9100), (17, 9100)] {
        wait(&mut world, 600);
        let state = saved(&world);
        let symptoms = &state["needs"]["effect_symptoms"];
        assert_eq!(state["needs"]["health"], 9);
        assert_eq!(symptoms["health_fraction"], 290);
        assert_eq!(symptoms["health_target"], target);
        assert_eq!(symptoms["target_fraction"], fraction);
    }
    raw["turn"] = json!(43_700);
    raw["player"]["healthy"] = json!(9.029);
    raw["player"]["healthy_mod"] = json!(18.91);
    let state = saved(&import(&raw));
    assert_eq!(state["needs"]["health"], 9);
    let symptoms = &state["needs"]["effect_symptoms"];
    assert_eq!(symptoms["health_fraction"], 290);
    assert_eq!(symptoms["health_target"], 18);
    assert_eq!(symptoms["target_fraction"], 9100);
}

/// A dose needs a known effect, a real part and a living survivor, and a game
/// with these rules. A refusal must leave the game as it was.
#[test]
fn a_refused_dose_changes_nothing() {
    let mut world = campaign(Wave::CURRENT);
    let before = saved(&world);
    for (id, part) in [
        ("fungus", None),
        ("no_such_effect", None),
        ("drunk", Some("tail")),
    ] {
        let dose = Dose {
            id,
            part,
            seconds: 5,
            ..Dose::default()
        };
        assert!(world.take_dose(dose).is_err(), "{id}");
    }
    assert!(!world.end_effect("drunk", None).unwrap());
    assert_eq!(saved(&world), before);
    let mut mycus = import(&character(START, &["M_IMMUNE"]));
    assert_eq!(give(&mut mycus, "spores", 60, 0), DoseOutcome::Immune);
    assert_eq!(mycus.native_modifiers().count(), 0);

    let mut older = campaign(Wave::of_release("0.208.0").unwrap());
    let before = saved(&older);
    let dose = Dose {
        id: "drunk",
        seconds: 60,
        ..Dose::default()
    };
    assert!(!older.ailments_enabled());
    assert!(older.take_dose(dose).is_err() && older.end_effect("drunk", None).is_err());
    assert_eq!(saved(&older), before);
}

/// A campaign of an earlier wave has no painkiller, health target or effect
/// list. Its save must not gain them, and it must not accept them either.
#[test]
fn an_older_campaign_saves_as_before() {
    let start = campaign(Wave::of_release("0.208.0").unwrap());
    let mut world = start.clone();
    wait(&mut world, 1800);
    let state = saved(&world);
    assert!(state["needs"].get("effect_symptoms").is_none());
    assert!(state.get("ailments").is_none());
    reload(&start, &world);

    let mut newer = campaign(Wave::CURRENT);
    give(&mut newer, "drunk", 6000, 0);
    let mut forged = state;
    forged["ailments"] = saved(&newer)["ailments"].clone();
    assert!(restore(&start, &forged).is_err());
}

/// Damage a save with a live effect in every field. Each version must be
/// refused, while the original loads.
#[test]
fn damaged_effects_are_refused() {
    let start = campaign(Wave::CURRENT);
    let mut world = start.clone();
    give(&mut world, "drunk", 600, 0);
    wait(&mut world, 60);
    give(&mut world, "drunk", 600, 0);
    give_part(&mut world, "poison", 600, 0, Some("torso"));
    let good = saved(&world);
    reload(&start, &world);
    let drunk = &good["ailments"]["spans"][0];
    let twice = json!([drunk, drunk, good["ailments"]["spans"][1]]);
    for (path, value) in [
        ("/ailments/rules", json!(1)),
        ("/ailments/spans", json!([])),
        ("/ailments", Value::Null),
        ("/ailments/spans", twice),
        ("/ailments/spans/0/id", json!("fungus")),
        ("/ailments/spans/0/part", json!("tail")),
        ("/ailments/spans/1/part", json!("hand_l")),
        ("/ailments/spans/0/start", json!(62)),
        ("/ailments/spans/0/seconds", json!(4_000_000_000_u32)),
        ("/ailments/spans/0/intensity", json!(0)),
        ("/ailments/spans/0/intensity", json!(6)),
        ("/ailments/spans/0/settled", json!(true)),
        ("/ailments/spans/0/cut", json!(60)),
        ("/ailments/spans/0/cut", json!(100)),
        ("/ailments/spans/0/cut", Value::Null),
        ("/ailments/spans/0/seconds", json!("long")),
        ("/native_modifiers", json!(7)),
    ] {
        let mut bad = good.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        let parent = bad.pointer_mut(parent).unwrap();
        match key.parse::<usize>() {
            Ok(i) => parent[i] = value.clone(),
            Err(_) => parent[key] = value.clone(),
        }
        assert!(restore(&start, &bad).is_err(), "{path} = {value}");
    }
}

/// An import keeps its effects in the list until play changes one. Let the
/// imported ones run out long before the first dose, then save at once. Only
/// the new effect may be in that save, or it could not be loaded.
#[test]
fn the_first_dose_long_after_an_import_can_be_saved_at_once() {
    let mut raw = character(START, &[]);
    raw["player"]["effects"] = json!({
        "adrenaline": {"12": {
            "eff_type": "adrenaline", "bp": 12, "duration": 10, "intensity": 1
        }},
        "glare": {"12": {"eff_type": "glare", "bp": 12, "duration": 20, "intensity": 1}}
    });
    let start = import(&raw);
    let mut world = start.clone();
    wait(&mut world, 500);
    give(&mut world, "drunk", 600, 0);
    let state = saved(&reload(&start, &world));
    assert_eq!(state["ailments"]["spans"].as_array().unwrap().len(), 1);
}

/// Every rush that a save holds still brings its comedown. Play marks a rush
/// whose comedown something else brings, for example a longer dose, but such a
/// rush is over and stays out of the save. Edits must not cancel a comedown.
#[test]
fn a_comedown_cannot_be_edited_away() {
    let start = campaign(Wave::CURRENT);
    let mut world = start.clone();
    give(&mut world, "adrenaline", 100, 0);
    wait(&mut world, 10);
    give(&mut world, "adrenaline", 100, 0);
    let good = saved(&reload(&start, &world));
    let spans = good["ailments"]["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(
        spans[0],
        json!({"id": "adrenaline", "part": "num_bp", "start": 10, "seconds": 190, "intensity": 1})
    );
    for value in [true, false] {
        let mut bad = good.clone();
        bad["ailments"]["spans"][0]["settled"] = json!(value);
        assert!(
            serde_json::from_value::<crt_core::WorldSnapshot>(bad).is_err(),
            "{value}"
        );
    }
}
