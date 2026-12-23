//! The mood ledger against levels, rows and clocks measured in BN by
//! tests/rusty_twilight/sm_morale_ledger_test.cpp.
use crt_core::{
    character::{CharacterProfile, MoraleGain, MoraleSource, MoraleSubject},
    Action, BnSave, Catalog, Dose, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

use super::ailments::older;

const MINUTE: u32 = 6000;
const HOUR: i32 = 3600;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn bare() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.set_manual_pickup(true);
    world
}

fn player(morale: Value) -> Value {
    json!({"turn":43200,"player":{
        "name":"Mood","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],"morale":morale
    }})
}

fn parse(raw: &Value) -> anyhow::Result<BnSave> {
    BnSave::parse(&format!("# version 30\n{raw}"), data())
}

fn game(save: &BnSave) -> World<'static> {
    let mut w = bare();
    w.import_bn_save(save).unwrap();
    w
}

fn imported(morale: Value) -> World<'static> {
    game(&parse(&player(morale)).unwrap())
}

fn row(kind: &str, bonus: i32, duration: i32, decay_start: i32) -> Value {
    json!({"type":kind,"subtype":{"subtype_type":"single"},
        "bonus":bonus,"duration":duration,"decay_start":decay_start,"age":0})
}

fn about(kind: &str, item: &str, bonus: i32, duration: i32, decay_start: i32) -> Value {
    let mut row = row(kind, bonus, duration, decay_start);
    row["subtype"] = json!({"subtype_type":"by_item","item_type":item});
    row
}

fn level(w: &World<'_>) -> i16 {
    w.training().unwrap().effective_morale()
}

fn wait(w: &mut World<'_>, minutes: u32) {
    w.advance_time(minutes * MINUTE).unwrap();
}

/// The points of a type now, or nothing without an entry of that type.
fn points(w: &World<'_>, kind: &str) -> Option<i32> {
    let mut rows = w.training().unwrap().morale_sources().into_iter();
    rows.find(|s| s.kind == kind).map(|s| s.points)
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(start: &World<'static>, state: &Value) -> anyhow::Result<World<'static>> {
    let mut copy = start.clone();
    copy.restore_snapshot(&serde_json::from_value(state.clone())?, |_| unreachable!())?;
    Ok(copy)
}

fn resume(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let copy = load(start, &state(w)).unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn mood_warnings(save: &BnSave) -> usize {
    let warnings = save.warnings().iter();
    warnings
        .filter(|w| w.contains("Mood") || w.contains("temporary effects"))
        .count()
}

fn gain(kind: &str, bonus: i32, max: i32, lasts: i32, fades: i32) -> MoraleGain<'_> {
    let subject = if kind == "morale_food_bad" {
        MoraleSubject::Item("cookies".into())
    } else {
        MoraleSubject::None
    };
    MoraleGain {
        kind,
        subject,
        bonus,
        max,
        lasts,
        fades,
        capped: matches!(kind, "morale_music" | "morale_scream"),
    }
}

/// The nine entries of the first captured save.
fn captured() -> Value {
    json!([
        about("morale_food_good", "cookies", 12, 7200, 3600),
        about("morale_food_good", "coffee", 9, 3600, 1800),
        about("morale_food_bad", "fungicide", -15, 43200, 21600),
        about("morale_book", "novel_scifi", 15, 3600, 1800),
        row("morale_chat", 8, 12000, 150),
        row("morale_killed_innocent", -100, 172800, 10800),
        row("morale_haircut", 5, 43200, 180),
        row("morale_vomited", -20, 5400, 2700),
        row("morale_gravedigger", -50, 172800, 43200),
    ])
}

/// Read the complete table from the game data, then import a save with one
/// entry of each type. Nothing may be lost, and all but the permanent ones
/// end after six hours. BN counted 84, 69 and 33 at the same times.
#[test]
fn all_types_are_read_and_carry_an_imported_entry() {
    let types: Vec<_> = data().morale_types().collect();
    assert_eq!(types.len(), 89);
    assert_eq!(types.iter().filter(|(_, t)| t.permanent).count(), 14);
    assert_eq!(
        data().morale_type("morale_food_bad").unwrap().text,
        "Disliked %s"
    );
    let rows: Vec<_> = types
        .iter()
        .map(|(id, kind)| {
            if kind.permanent {
                row(id, 10, 0, 0)
            } else {
                row(id, 10, 21600, 10800)
            }
        })
        .collect();
    let save = parse(&player(json!(rows))).unwrap();
    assert_eq!(mood_warnings(&save), 0, "{:?}", save.warnings());
    let start = game(&save);
    let mut w = start.clone();
    let count = |w: &World<'_>| w.training().unwrap().morale_sources().len();
    assert_eq!((count(&w), level(&w)), (89, 84));
    wait(&mut w, 240);
    assert_eq!((count(&w), level(&w)), (89, 69));
    wait(&mut w, 120);
    assert_eq!((count(&w), level(&w)), (14, 33));
    resume(&start, &w);
}

/// Follow the captured entries for two days. The level and the strength of
/// each entry must be those that BN showed at the same minute.
#[test]
fn imported_entries_fade_like_in_bn() {
    let save = parse(&player(captured())).unwrap();
    assert_eq!(mood_warnings(&save), 0, "{:?}", save.warnings());
    let start = game(&save);
    let mut w = start.clone();
    let mut now = 0;
    for (minute, expected, entries) in [
        (0, -91, 9),
        (50, -99, 9),
        (70, -99, 7),
        (100, -106, 6),
        (240, -107, 4),
        (600, -107, 4),
        (1080, -92, 2),
        (1920, -29, 2),
        (2879, 0, 2),
        (2880, 0, 0),
    ] {
        wait(&mut w, minute - now);
        now = minute;
        let rows = w.training().unwrap().morale_sources().len();
        assert_eq!((level(&w), rows), (expected, entries), "minute {minute}");
        let strength = |kind| points(&w, kind);
        match minute {
            50 => {
                assert_eq!(strength("morale_food_good"), Some(12));
                assert_eq!(strength("morale_book"), Some(2));
                assert_eq!(strength("morale_chat"), Some(7));
                assert_eq!(strength("morale_haircut"), Some(4));
                assert_eq!(strength("morale_vomited"), Some(-19));
            }
            100 => {
                assert_eq!(strength("morale_food_good"), Some(2));
                assert_eq!(strength("morale_chat"), Some(4));
                assert_eq!(strength("morale_vomited"), None);
            }
            600 => {
                assert_eq!(strength("morale_food_bad"), Some(-2));
                assert_eq!(strength("morale_killed_innocent"), Some(-95));
                assert_eq!(strength("morale_haircut"), Some(0));
            }
            1920 => {
                assert_eq!(strength("morale_killed_innocent"), Some(-22));
                assert_eq!(strength("morale_gravedigger"), Some(-19));
            }
            _ => {}
        }
        if now == 100 {
            // A save in the middle of the decay continues at the same point.
            w = resume(&start, &w);
        }
    }
}

/// Add ten entries, wait and add them again. This covers the limit, entries
/// of the opposite sign, a capped type and the choice between the old and
/// the new clock. Compare the stored rows with those of the BN save.
#[test]
fn repeated_entries_stack_like_in_bn() {
    let start = imported(json!([]));
    let mut w = start.clone();
    let (six, three) = (6 * HOUR, 3 * HOUR);
    wait(&mut w, 1);
    for (kind, bonus, max, lasts, fades) in [
        ("morale_food_hot", 20, 40, six, three),
        ("morale_honey", 20, 100, 2 * HOUR, HOUR),
        ("morale_game", 18, 20, six, three),
        ("morale_shower", 30, 30, six, three),
        ("morale_music", 4, 15, 4 * HOUR, three),
        ("morale_feeling_good", 30, 30, six, three),
        ("morale_support", 20, 40, six, 5 * HOUR),
        ("morale_accomplishment", 10, 0, 4 * HOUR, three),
        ("morale_killed_friend", -30, 0, six, three),
        ("morale_food_bad", -40, 60, 4 * HOUR, three),
        ("morale_failure", -10, -10, six, three),
        ("morale_scream", -10, 0, six, three),
    ] {
        w.add_morale(&gain(kind, bonus, max, lasts, fades)).unwrap();
    }
    assert_eq!(points(&w, "morale_scream"), None);
    assert_eq!(level(&w), 7);
    wait(&mut w, 90);
    assert_eq!(level(&w), 5);
    w = resume(&start, &w);
    for (kind, bonus, max, lasts, fades) in [
        ("morale_food_hot", 10, 40, six, three),
        ("morale_honey", 10, 100, 2 * HOUR, HOUR),
        ("morale_game", 18, 20, six, three),
        ("morale_shower", 5, 10, six, three),
        ("morale_music", 4, 15, 4 * HOUR, three),
        ("morale_feeling_good", -50, -50, six, three),
        ("morale_support", 10, 40, HOUR, HOUR / 2),
        ("morale_accomplishment", 10, 0, 8 * HOUR, six),
        ("morale_killed_friend", -40, 0, six, three),
        ("morale_food_bad", -40, 60, 4 * HOUR, three),
        ("morale_failure", 10, 10, six, three),
    ] {
        w.add_morale(&gain(kind, bonus, max, lasts, fades)).unwrap();
    }
    assert_eq!(level(&w), 21);
    let saved = state(&w);
    let rows: Vec<_> = saved["training"]["ledger"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let n = |key: &str| row[key].as_i64().unwrap();
            assert_eq!(n("age"), 0);
            let kind = row["kind"].as_str().unwrap();
            (kind, n("bonus"), n("duration"), n("decay_start"))
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("morale_food_hot", 22, 21600, 10800),
            ("morale_honey", 14, 7200, 3600),
            ("morale_game", 20, 21600, 10800),
            ("morale_shower", 10, 21600, 10800),
            ("morale_music", 8, 14400, 10800),
            ("morale_feeling_good", -20, 16200, 5400),
            ("morale_support", 22, 16200, 12600),
            ("morale_accomplishment", 20, 9000, 5400),
            ("morale_killed_friend", -50, 21600, 10800),
            ("morale_food_bad", 60, 9000, 5400),
        ]
    );
    for (minutes, expected) in [(100, 18), (50, -13), (120, -9)] {
        wait(&mut w, minutes);
        assert_eq!(level(&w), expected);
        w = resume(&start, &w);
    }
    // Unknown, endless, excessive and permanent entries are refused, and so
    // are those that only a trait, a pet or a dose of fungicide may set.
    let before = state(&w);
    let powder = MoraleGain {
        subject: MoraleSubject::Item("fungicide".into()),
        ..gain("morale_food_bad", -15, -90, HOUR, HOUR)
    };
    for bad in [
        powder,
        gain("morale_play_with_pet", 5, 10, HOUR, HOUR),
        gain("morale_perm_hoarder", -5, -5, 60, 60),
        gain("morale_chat", 1001, 0, HOUR, HOUR),
        gain("morale_chat", i32::MIN, 0, HOUR, HOUR),
        gain("morale_nothing", 5, 5, HOUR, HOUR),
        gain("morale_chat", 5, 5, 0, 0),
        gain("morale_perm_fancy", 9, 9, HOUR, HOUR),
    ] {
        assert!(w.add_morale(&bad).is_err());
    }
    assert_eq!(state(&w), before);
}

/// A gain can shorten the clock of an entry to less than its age. BN then
/// counts the old points as 0. The cases are the mood swings of
/// Character::suffer, and its small penalty after a large one.
#[test]
fn an_entry_beyond_its_new_end_counts_for_nothing() {
    let (six, three) = (6 * HOUR, 3 * HOUR);
    let swing = |bonus: i32| gain("morale_moodswing", bonus, bonus * 5, six, three);
    let bad = "morale_feeling_bad";
    let capped = MoraleGain {
        capped: true,
        ..gain(bad, -5, -25, 600, 180)
    };
    for (first, minutes, second, expected) in [
        (swing(100), 300, swing(-100), (-100, 3600, -7200)),
        (swing(-100), 300, swing(100), (100, 3600, -7200)),
        (
            gain(bad, -100, -100, 3000, 3000),
            40,
            capped,
            (-5, 600, 180),
        ),
    ] {
        let start = imported(json!([]));
        let mut w = start.clone();
        wait(&mut w, 1);
        w.add_morale(&first).unwrap();
        wait(&mut w, minutes);
        w.add_morale(&second).unwrap();
        let row = &state(&w)["training"]["ledger"]["entries"][0];
        let n = |key: &str| row[key].as_i64().unwrap();
        assert_eq!((n("bonus"), n("duration"), n("decay_start")), expected);
        resume(&start, &w);
    }
}

/// A snapshot from before the first move must equal the start, so nothing
/// can be added until time has passed. The refusal changes nothing.
#[test]
fn a_game_that_has_not_begun_takes_no_entry() {
    let start = imported(json!([]));
    let mut w = start.clone();
    let chat = gain("morale_chat", 8, 10, HOUR, HOUR);
    assert!(w.add_morale(&chat).is_err());
    resume(&start, &w);
    wait(&mut w, 1);
    w.add_morale(&chat).unwrap();
    assert_eq!(level(&resume(&start, &w)), 8);
}

/// npc::batch_turns lets the mood of a follower age in turns, and the player
/// can take over that follower. Such an age is valid and goes on from there.
#[test]
fn the_mood_of_a_former_follower_keeps_its_seconds() {
    let aged = |mut row: Value, age: i32| {
        row["age"] = json!(age);
        row
    };
    let save = parse(&player(json!([
        aged(row("morale_chat", 8, 12000, 150), 37),
        aged(row("morale_play_with_pet", 5, 18000, 1500), 61),
        aged(
            about("morale_food_bad", "fungicide", -15, 43200, 21600),
            21599
        ),
        aged(row("morale_vomited", -20, 5363, 2663), 5243),
    ])))
    .unwrap();
    assert_eq!(mood_warnings(&save), 0, "{:?}", save.warnings());
    let start = game(&save);
    let mut w = start.clone();
    wait(&mut w, 1);
    assert_eq!(points(&w, "morale_vomited"), Some(0));
    wait(&mut w, 1);
    assert_eq!(points(&w, "morale_vomited"), None);
    // 157 seconds are past the start of the decay, and BN drops the fraction.
    assert_eq!(points(&w, "morale_chat"), Some(7));
    let saved = state(&w);
    let ages: Vec<_> = saved["training"]["ledger"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["age"].as_i64().unwrap())
        .collect();
    assert_eq!(ages, [157, 181, 21719]);
    resume(&start, &w);
    // The clock of the game moves in whole minutes.
    let mut bad = saved;
    for row in bad["training"]["ledger"]["entries"].as_array_mut().unwrap() {
        row["age"] = json!(row["age"].as_i64().unwrap() - 1);
    }
    assert!(load(&start, &bad).is_err());
}

/// BN saves four entries with a clock of one minute and renews them while the
/// trait is there. They keep their strength. Without the trait they end.
#[test]
fn entries_that_a_trait_renews_stay() {
    for (kind, id, bonus) in [
        ("morale_perm_hoarder", "HOARDER", -30),
        ("morale_perm_nomad", "NOMAD", -20),
        ("morale_perm_noface", "PROF_FOODP", -20),
        ("morale_perm_fpmode_on", "PROF_FOODP", 10),
    ] {
        let mut raw = player(json!([row(kind, bonus, 60, 60)]));
        let mut w = game(&parse(&raw).unwrap());
        assert_eq!(points(&w, kind), Some(bonus));
        wait(&mut w, 1);
        assert_eq!(points(&w, kind), None);

        raw["player"]["traits"] = json!([id]);
        let save = parse(&raw).unwrap();
        assert_eq!(mood_warnings(&save), 0, "{:?}", save.warnings());
        let start = game(&save);
        let mut w = start.clone();
        wait(&mut w, 300);
        assert_eq!((points(&w, kind), level(&w)), (Some(bonus), bonus as i16));
        w = resume(&start, &w);
        let mut bad = state(&w);
        bad["training"]["ledger"] = json!({});
        assert!(load(&start, &bad).is_err());
    }
}

/// Both tempers scale every entry before the sums, and they are entries
/// themselves. A save may list the trait as inborn or as a mutation.
#[test]
fn tempers_scale_each_entry_like_in_bn() {
    for (traits, first, later) in [
        (&["OPTIMISTIC"][..], -8, -4),
        (&["BADTEMPER"][..], -28, -22),
        (&["OPTIMISTIC", "BADTEMPER"][..], -16, -12),
    ] {
        for inborn in [false, true] {
            let mut raw = player(json!([
                row("morale_chat", 7, 21600, 10800),
                row("morale_killed_monster", -27, 21600, 10800)
            ]));
            if inborn {
                raw["player"]["traits"] = json!(traits);
            } else {
                for id in traits {
                    raw["player"]["mutations"][id] = json!({});
                }
            }
            let start = game(&parse(&raw).unwrap());
            let mut w = start.clone();
            assert_eq!(level(&w), first, "{traits:?}");
            wait(&mut w, 240);
            assert_eq!(level(&w), later, "{traits:?}");
            assert_eq!(level(&resume(&start, &w)), later);
        }
    }
}

/// Purifier removes the bad temper, and with it the entry and its factor.
#[test]
fn a_lost_mutation_takes_its_entry_along() {
    let mut raw = player(json!([row("morale_perm_badtemper", -9, 0, 0)]));
    raw["player"]["mutations"]["BADTEMPER"] = json!({});
    raw["player"]["inv"] = json!([{"typeid":"flask_glass",
        "contents":{"items":[{"typeid":"purifier","charges":1}]}}]);
    let start = game(&parse(&raw).unwrap());
    let mut w = start.clone();
    assert_eq!(points(&w, "morale_perm_badtemper"), Some(-10));
    let flask = w
        .instances()
        .find(|it| w.contents(it.id).is_some())
        .unwrap()
        .id;
    let drunk = w.apply(Action::Consume(flask));
    assert!(matches!(drunk, Outcome::Consumed(_)), "{drunk:?}");
    assert!(!w.has_mutation("BADTEMPER"));
    assert_eq!(points(&w, "morale_perm_badtemper"), None);
    resume(&start, &w);
}

fn effect(raw: &mut Value, id: &str, seconds: u32, intensity: u16) {
    raw["player"]["effects"][id]["12"] = json!({
        "eff_type":id,"bp":"num_bp","duration":seconds,"intensity":intensity
    });
}

/// An active effect holds its own entry until it ends. BN measured 25 for
/// the third degree of drunkenness. The degree follows the remaining time.
#[test]
fn drunkenness_holds_its_entry_until_it_wears_off() {
    let mut raw = player(json!([
        {"type":"morale_drunk","subtype":{"subtype_type":"by_effect","eff_type":"drunk"},
         "bonus":25,"duration":0,"decay_start":0,"age":0}
    ]));
    effect(&mut raw, "drunk", 15000, 3);
    let save = parse(&raw).unwrap();
    assert!(!save.warnings().iter().any(|w| w.contains("Mood")));
    let start = game(&save);
    let mut w = start.clone();
    for (minutes, expected) in [(0, 25), (49, 25), (2, 15), (100, 5), (98, 5), (1, 0)] {
        if minutes > 0 {
            wait(&mut w, minutes);
        }
        assert_eq!(level(&w), expected);
        w = resume(&start, &w);
    }
    // The effect was not in the import, so its clock is invented.
    let mut longer = state(&start);
    longer["training"]["ledger"]["drugs"][0]["seconds"] = json!(15001);
    assert!(load(&start, &longer).is_err());
    // A later import cannot bring other rules for the effect.
    let mut changed = serde_json::to_value(&save).unwrap();
    changed["actors"]["ledger"]["drugs"][0]["mood"]["base"] = json!(90_000);
    let changed: BnSave = serde_json::from_value(changed).unwrap();
    assert!(bare().import_bn_save(&changed).is_err());
}

/// Play can end a drug or give one. Its entry in the mood goes and comes with
/// it, and the game saved then opens again. A forged clock is still refused.
#[test]
fn the_entry_of_a_drug_follows_play() {
    let mut raw = player(json!([]));
    effect(&mut raw, "drunk", 15000, 3);
    let start = game(&parse(&raw).unwrap());
    let mut w = start.clone();
    wait(&mut w, 1);
    assert!(points(&w, "morale_drunk").is_some());
    assert!(w.end_effect("drunk", None).unwrap());
    assert_eq!((points(&w, "morale_drunk"), level(&w)), (None, 0));
    w = resume(&start, &w);
    let dose = Dose {
        id: "meth",
        seconds: 600,
        ..Dose::default()
    };
    w.take_dose(dose).unwrap();
    assert!(points(&w, "morale_high").is_some());
    w = resume(&start, &w);
    let mut longer = state(&w);
    longer["training"]["ledger"]["drugs"][0]["seconds"] = json!(1_000_000);
    assert!(load(&start, &longer).is_err());
    wait(&mut w, 11);
    assert_eq!(points(&w, "morale_high"), None);
    resume(&start, &w);
}

/// Prozac keeps a quarter of a bad mood. Its reaction leaves a quarter of a
/// good one, but only together with the drug.
#[test]
fn prozac_changes_the_level_like_in_bn() {
    let innocent = row("morale_killed_innocent", -100, 172800, 10800);
    let chat = row("morale_chat", 30, 21600, 10800);
    let both = json!([innocent, chat]);
    let good = json!([chat]);
    let (prozac, reaction) = ("took_prozac", "took_prozac_bad");
    for (rows, effects, expected) in [
        (&both, &[][..], -70),
        (&both, &[prozac][..], -17),
        (&good, &[prozac][..], 30),
        (&good, &[prozac, reaction][..], 7),
        (&good, &[reaction][..], 30),
    ] {
        let mut raw = player(rows.clone());
        for id in effects {
            effect(&mut raw, id, 90, 1);
        }
        let save = parse(&raw).unwrap();
        assert_eq!(mood_warnings(&save), 0, "{:?}", save.warnings());
        let mut w = game(&save);
        assert_eq!(level(&w), expected, "{effects:?}");
        wait(&mut w, 2);
        assert_eq!(level(&w), if rows == &both { -70 } else { 30 });
    }
}

/// A game in which fungicide has its taste.
fn patient(save: &BnSave) -> World<'static> {
    let mut w = game(save);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_environment(save.calendar(), 29).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    w
}

fn take_powder(w: &mut World<'_>) {
    let powder = w
        .instances()
        .find(|it| w.item_id(it.kind) == "fungicide")
        .unwrap()
        .id;
    let taken = w.apply(Action::Consume(powder));
    assert!(matches!(taken, Outcome::Consumed(_)), "{taken:?}");
}

/// The two entries that CRT already had keep their numbers and now appear
/// in the list. A dose adds to the imported penalty as before.
#[test]
fn fungicide_and_pet_play_keep_their_values_in_the_ledger() {
    let mut dose = about("morale_food_bad", "fungicide", -15, 43200, 21600);
    dose["age"] = json!(540 * 60);
    let play = row("morale_play_with_pet", 5, 18000, 1500);
    let mut raw = player(json!([dose, play]));
    raw["player"]["inv"] = json!([{"typeid":"fungicide","charges":4}]);
    let start = patient(&parse(&raw).unwrap());
    let mut w = start.clone();
    let source = |kind: &str, subject, points| MoraleSource {
        kind: kind.into(),
        subject,
        points,
    };
    let powder = || MoraleSubject::Item("fungicide".into());
    assert_eq!(w.training().unwrap().pet_play_morale(), 5);
    assert_eq!(
        w.training().unwrap().morale_sources(),
        [
            source("morale_food_bad", powder(), -7),
            source("morale_play_with_pet", MoraleSubject::None, 5),
        ]
    );
    assert_eq!(level(&w), -2);
    wait(&mut w, 26);
    assert_eq!(w.training().unwrap().pet_play_morale(), 4);
    assert_eq!(points(&w, "morale_play_with_pet"), Some(4));
    assert_eq!(points(&w, "morale_food_bad"), Some(-5));
    take_powder(&mut w);
    assert_eq!(points(&w, "morale_food_bad"), Some(-15));
    resume(&start, &w);
}

/// Unknown types and items leave a warning. Missing numbers get the BN
/// defaults, and the item field of older saves still counts.
#[test]
fn incomplete_rows_follow_the_bn_reader() {
    let save = parse(&player(json!([
        {"type":"morale_from_a_mod","subtype":{"subtype_type":"single"},"bonus":5},
        {"type":"morale_food_good","subtype":{"subtype_type":"by_item","item_type":"no_such_item"},"bonus":5}
    ])))
    .unwrap();
    assert_eq!(mood_warnings(&save), 1, "{:?}", save.warnings());
    assert_eq!(level(&game(&save)), 0);
    let ended = json!({"type":"morale_drunk","bonus":25,"duration":0,"decay_start":0,
        "subtype":{"subtype_type":"by_effect","eff_type":"drunk"}});
    let save = parse(&player(json!([ended]))).unwrap();
    assert_eq!(mood_warnings(&save), 1, "{:?}", save.warnings());
    assert_eq!(level(&game(&save)), 0);
    let mut w = imported(json!([{"type":"morale_food_good","item_type":"cookies","bonus":8}]));
    let rows = w.training().unwrap().morale_sources();
    assert_eq!(rows[0].subject, MoraleSubject::Item("cookies".into()));
    wait(&mut w, 3);
    assert_eq!(level(&w), 8);
    wait(&mut w, 3);
    assert!(w.training().unwrap().morale_sources().is_empty());
    for (key, value) in [
        ("bonus", json!(0)),
        ("bonus", json!("many")),
        ("duration", json!(0)),
        ("duration", json!(-60)),
        ("age", json!(12000)),
        ("age", json!(-1)),
        ("duration", json!(i32::MAX)),
        ("decay_start", json!(i32::MIN)),
        ("decay_start", json!(i32::MAX)),
        ("subtype", json!({"subtype_type":"by_moon"})),
        ("type", Value::Null),
    ] {
        let mut bad = row("morale_chat", 8, 12000, 150);
        bad[key] = value;
        assert!(parse(&player(json!([bad]))).is_err(), "{key}");
    }
    let twice = row("morale_chat", 8, 12000, 150);
    assert!(parse(&player(json!([twice, twice]))).is_err());
}

/// An edited snapshot cannot make an old entry stronger, younger than the
/// import, endless or absent. A refused one leaves the world as it was.
#[test]
fn edited_ledgers_are_refused() {
    let mut rows = captured();
    rows[8]["age"] = json!(4 * HOUR);
    let masochist = row("morale_perm_masochist", 6, 0, 0);
    rows.as_array_mut().unwrap().push(masochist);
    let start = imported(rows);
    let mut w = start.clone();
    wait(&mut w, 30);
    let good = state(&w);
    let entry = |key: &str| format!("/training/ledger/entries/{key}");
    for (path, value) in [
        (entry("5/bonus"), json!(-10)),
        (entry("8/age"), json!(4 * HOUR + 600)),
        (entry("8/age"), json!(24 * HOUR)),
        (entry("8/duration"), json!(0)),
        (entry("9/bonus"), json!(60)),
        (entry("9/kind"), json!("morale_chat")),
        ("/training/fungicide_morale".into(), Value::Null),
        ("/training/ledger".into(), Value::Null),
    ] {
        let mut bad = good.clone();
        if path == entry("5/bonus") {
            // It would have to be a new entry, but it is as old as the import.
            bad["training"]["ledger"]["entries"][5]["age"] = json!(7200);
        }
        match bad.pointer_mut(&path) {
            Some(field) => *field = value,
            None => {
                bad["training"]["fungicide_morale"] = json!({"penalty":15,"age_minutes":30});
            }
        }
        assert!(load(&start, &bad).is_err(), "{path}");
    }
    for gone in [2, 9] {
        let mut bad = good.clone();
        let rows = bad["training"]["ledger"]["entries"].as_array_mut();
        rows.unwrap().remove(gone);
        assert!(load(&start, &bad).is_err(), "{gone}");
    }
    // Before the first move even a plausible change is one too many.
    let mut early = state(&start);
    early["training"]["ledger"]["entries"][0]["bonus"] = json!(11);
    assert!(load(&start, &early).is_err());
    resume(&start, &w);
}

/// After the first move a snapshot can hold entries that the import did not
/// have. Each must be one that the game could have added: a known type and
/// item, a possible strength, and the rule that causes it.
#[test]
fn invented_entries_are_refused() {
    let start = imported(json!([]));
    let mut w = start.clone();
    wait(&mut w, 1);
    let empty = state(&w);
    let entry = |kind: &str, item: Option<&str>, bonus: i32, lasts: i32, fades: i32| {
        let mut row = json!({"kind":kind,"bonus":bonus,"duration":lasts,
            "decay_start":fades,"age":0});
        if let Some(id) = item {
            row["subject"] = json!({"item":id});
        }
        row
    };
    let with = |row: Value| {
        let mut state = empty.clone();
        state["training"]["ledger"] = json!({"entries":[row]});
        state
    };
    let powder = Some("fungicide");
    let dose = entry("morale_food_bad", powder, -15, 43200, 21600);
    let play = entry("morale_play_with_pet", None, 5, 18000, 1500);
    for row in [
        entry("no_such_type", None, 10, 7200, 3600),
        entry("morale_chat", None, 1001, 7200, 3600),
        entry("morale_chat", None, -1001, 7200, 3600),
        entry("morale_chat", None, 8, 7200, i32::MIN),
        entry("morale_chat", None, 8, 0, 0),
        entry("morale_food_good", Some("no_such_item"), 8, 7200, 3600),
        entry("morale_perm_fancy", None, 10, 7200, 3600),
        entry("morale_perm_hoarder", None, 10, 60, 60),
        entry("morale_perm_optimist", None, 90_000, 0, 0),
        entry("morale_perm_optimist", None, 9, 7200, 3600),
        entry("morale_perm_badtemper", None, 9, 0, 0),
        entry("morale_play_with_pet", None, 100_000, 18000, 1500),
        // This game has neither rule.
        dose.clone(),
        play,
    ] {
        assert!(load(&start, &with(row.clone())).is_err(), "{row}");
    }
    load(&start, &with(entry("morale_chat", None, 8, 7200, 3600))).unwrap();

    // With the rule a dose of the right size and time is possible.
    let start = patient(&parse(&player(json!([]))).unwrap());
    let mut w = start.clone();
    wait(&mut w, 1);
    let with = |row: Value| {
        let mut state = state(&w);
        state["training"]["ledger"] = json!({"entries":[row]});
        state
    };
    load(&start, &with(dose)).unwrap();
    for (bonus, lasts, fades) in [(-91, 43200, 21600), (15, 43200, 21600), (-15, 60, 0)] {
        let row = entry("morale_food_bad", powder, bonus, lasts, fades);
        assert!(load(&start, &with(row.clone())).is_err(), "{row}");
    }

    // The stacking capture of BN holds a dose with a good strength and an
    // earlier end. A new dose reduces it and keeps the rest of its clock.
    let mut raw = player(json!([about(
        "morale_food_bad",
        "fungicide",
        60,
        9000,
        5400
    )]));
    raw["player"]["inv"] = json!([{"typeid":"fungicide","charges":4}]);
    let start = patient(&parse(&raw).unwrap());
    let mut w = start.clone();
    take_powder(&mut w);
    assert_eq!(points(&w, "morale_food_bad"), Some(45));
    resume(&start, &w);
}

/// A game of the release before keeps its fixed baseline and its two timed
/// entries. Its snapshot has no ledger, and it refuses one from an import.
#[test]
fn games_before_wave_2_keep_their_morale() {
    let mut raw = player(json!([]));
    raw["player"]["traits"] = json!(["OPTIMISTIC"]);
    raw["player"]["inv"] = json!([{"typeid":"fungicide","charges":4}]);
    let save = parse(&raw).unwrap();
    let mut old = serde_json::to_value(&save).unwrap();
    // This release already lists the temper among the entries.
    let ledger = old["actors"].as_object_mut().unwrap().remove("ledger");
    older::rewind(&mut old, "0.208.0");
    old["actors"]["fungicide_morale"] = json!({"penalty":15,"age_minutes":540});
    let start = patient(&serde_json::from_value(old.clone()).unwrap());
    let mut w = start.clone();
    assert!(!w.in_wave(2) && w.in_wave(1));
    assert_eq!(w.training().unwrap().morale, 9);
    assert_eq!(level(&w), 9 - 7);
    take_powder(&mut w);
    assert_eq!(level(&w), 9 - 16);
    wait(&mut w, 1);
    let saved = state(&w);
    assert_eq!(saved["training"]["fungicide_morale"]["penalty"], 16);
    assert!(saved["training"].get("ledger").is_none());
    assert!(w.training().unwrap().morale_sources().is_empty());
    let before = level(&w);
    w.add_morale(&gain("morale_chat", 50, 50, HOUR, HOUR))
        .unwrap();
    assert_eq!(level(&w), before);
    resume(&start, &w);

    old["actors"]["ledger"] = ledger.unwrap();
    let mixed: BnSave = serde_json::from_value(old).unwrap();
    let error = bare().import_bn_save(&mixed).unwrap_err();
    assert!(
        format!("{error:#}").contains("rules of wave 2"),
        "{error:#}"
    );
}

/// A new survivor starts the ledger with the inborn temper. The points of
/// fights and treatments are one more entry that drifts back to nothing.
#[test]
fn a_new_game_lists_the_temper_and_recent_events() {
    let survivor = Survivor::new(data());
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.traits.insert("OPTIMISTIC".into());
    let build = |wave: Option<&str>| {
        let mut w = bare();
        if let Some(release) = wave {
            w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
        }
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_training(&profile).unwrap();
        w
    };
    for older in [None, Some("0.207.0"), Some("0.208.0")] {
        let w = build(older);
        assert_eq!((w.training().unwrap().morale, level(&w)), (9, 9));
    }
    let start = build(Some("0.209.0"));
    let mut w = start.clone();
    assert_eq!((w.training().unwrap().morale, level(&w)), (0, 10));
    w.adjust_morale(5);
    let rows = w.training().unwrap().morale_sources();
    let rows: Vec<_> = rows.iter().map(|s| (s.kind.as_str(), s.points)).collect();
    assert_eq!(
        rows,
        [("morale_perm_optimist", 10), (MoraleSource::RECENT, 6)]
    );
    assert_eq!(level(&w), 11);
    wait(&mut w, 60);
    assert_eq!(points(&w, MoraleSource::RECENT), None);
    assert_eq!(level(&resume(&start, &w)), 10);
}
