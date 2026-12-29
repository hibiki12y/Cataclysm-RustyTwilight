//! Falling asleep, rest, sleep debt and the calorie limit as BN does them.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, Calendar, Catalog, Drowse, MapSpec, Outcome, Outlook, Point, Survivor, Wake, Wave,
    World,
};
use serde_json::{json, Value};

const SECOND: u32 = 100;
const HOUR: u32 = 3600 * SECOND;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn blank(furniture: Option<&str>) -> World<'static> {
    let mut spec = json!({"rows":["..."],"fill_ter":"t_floor"});
    if let Some(id) = furniture {
        spec = json!({"rows":["b.."],"fill_ter":"t_floor",
            "terrain":{"b":"t_floor"},"furniture":{"b":id}});
    }
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn start(wave: Wave, traits: &[&str], furniture: Option<&str>) -> World<'static> {
    let mut w = blank(furniture);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    if !traits.is_empty() {
        w.enable_mutations(traits).unwrap();
    }
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
        .unwrap();
    w
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore(value: &Value, furniture: Option<&str>) -> anyhow::Result<World<'static>> {
    let mut copy = start(Wave::CURRENT, &[], furniture);
    let save = serde_json::from_value(value.clone())?;
    copy.restore_snapshot(&save, |_| unreachable!())?;
    Ok(copy)
}

/// Change saved needs, the only way to start a test tired.
fn tired(furniture: Option<&str>, fatigue: i32, debt: i32) -> World<'static> {
    let w = start(Wave::CURRENT, &[], furniture);
    let mut value = state(&w);
    value["needs"]["fatigue"] = fatigue.into();
    value["needs"]["sleep_deprivation"] = debt.into();
    restore(&value, furniture).unwrap()
}

fn needs(w: &World<'_>) -> (i32, i32) {
    let n = w.needs().unwrap();
    (n.fatigue, n.sleep_deprivation)
}

/// A rested survivor cannot sleep: the attempt goes on, fatigue grows, and at
/// the first half hour the game asks. The question survives a save, a second
/// roll is half an hour after the first, and getting up ends it.
#[test]
fn a_rested_survivor_lies_awake_and_is_asked() {
    let mut w = tired(None, 100, 0);
    assert_eq!(w.sleep_outlook(), Outlook::Never);
    w.sleep(HOUR).unwrap();
    assert!(w.sleep_question());
    assert!(!w.sleep_report().is_some_and(|r| r.slept));
    assert_eq!(w.elapsed_moves(), u64::from(HOUR / 2));
    assert!(w.needs().unwrap().fatigue > 100);
    let saved = state(&w);
    assert_eq!(saved["needs"]["sleep"]["next_try"], 1801);
    let mut copy = restore(&saved, None).unwrap();
    assert_eq!(state(&copy), saved);
    w.keep_trying(false).unwrap();
    copy.keep_trying(false).unwrap();
    assert_eq!(state(&copy), state(&w));
    assert!(!w.sleep_question());
    assert_eq!(w.sleep_report().unwrap().ended, Some(Wake::TimeUp));
}

/// Getting up is free and leaves no attempt behind.
#[test]
fn getting_up_ends_the_attempt() {
    let mut w = tired(None, 100, 0);
    w.sleep(HOUR).unwrap();
    let at = w.elapsed_moves();
    w.stop_trying().unwrap();
    assert!(!w.sleep_question());
    assert_eq!(w.elapsed_moves(), at);
    assert!(w.stop_trying().is_err());
}

/// A dead tired survivor falls asleep at once. In a bed (comfortable) each
/// recovery tick pays 18 minutes of debt, on a bare floor 15, as BN measured
/// (1802 against 1835 after eleven ticks).
#[test]
fn a_bed_repays_the_debt_faster() {
    for (furniture, debt) in [(Some("f_bed"), 2000 - 12 * 18), (None, 2000 - 12 * 15)] {
        let mut w = tired(furniture, 383, 2000);
        assert_eq!(w.sleep_outlook(), Outlook::Certain);
        w.sleep(HOUR).unwrap();
        let report = w.sleep_report().unwrap();
        assert!(report.slept);
        assert_eq!(report.ended, Some(Wake::TimeUp));
        assert_eq!(needs(&w), (383 - 24, debt), "{furniture:?}");
    }
}

/// Fatigue at 25 or less wakes the sleeper and becomes zero.
#[test]
fn the_rested_sleeper_wakes() {
    let mut w = tired(Some("f_bed"), 250, 0);
    w.sleep(12 * HOUR).unwrap();
    let report = w.sleep_report().unwrap();
    assert_eq!(report.ended, Some(Wake::Rested));
    assert_eq!(needs(&w).0, 0);
}

/// The penalties of each stage of sleep debt are those that BN measured.
#[test]
fn sleep_debt_lowers_the_attributes() {
    for (debt, speed, strength, intelligence) in [
        (2879, 0, 0, 0),
        (2880, -12, -1, -1),
        (4320, -18, -1, -2),
        (5760, -24, -2, -3),
        (7200, -30, -3, -4),
        (8640, -36, -3, -5),
    ] {
        let w = tired(None, 0, debt);
        let got = w
            .deprivation()
            .map_or((0, 0, 0), |m| (m.speed, m.strength, m.intelligence));
        assert_eq!(got, (speed, strength, intelligence), "debt {debt}");
    }
}

/// From fatigue 383 on, each half hour brings `lack_sleep`.
#[test]
fn dead_tired_brings_lack_sleep() {
    let mut w = tired(None, 383, 0);
    w.advance_time(HOUR / 2).unwrap();
    assert!(w.take_body_news().yawned);
    let lack = w.native_modifiers().find(|m| m.id == "lack_sleep").unwrap();
    assert_eq!(
        (
            lack.speed,
            lack.strength,
            lack.dexterity,
            lack.intelligence,
            lack.perception
        ),
        (-5, -1, -1, -2, -2)
    );
}

/// At 8640 minutes of debt the body collapses on the full hour: fatigue rises
/// to 575 and the survivor sleeps, whatever they chose.
#[test]
fn the_greatest_debt_ends_in_a_collapse() {
    let mut w = tired(Some("f_bed"), 100, 8640);
    w.advance_time(HOUR).unwrap();
    assert!(w.passed_out());
    let saved = state(&w);
    let mut copy = restore(&saved, Some("f_bed")).unwrap();
    assert!(w.resolve_effect_sleep().unwrap());
    assert!(copy.resolve_effect_sleep().unwrap());
    assert_eq!(state(&copy), state(&w));
    let report = w.sleep_report().unwrap();
    assert_eq!((report.cause, report.slept), (Some(Drowse::Collapse), true));
    assert!(w.needs().unwrap().fatigue < 575);
}

/// The calorie limit follows the traits. A new survivor with EATHEALTH starts
/// with the same stored energy and is hungrier for it.
#[test]
fn traits_change_the_calorie_limit() {
    for (traits, limit) in [
        (&["EATDEAD"][..], 20_125),
        (&["EATHEALTH"][..], 22_750),
        (&["EATDEAD", "EATHEALTH"][..], 22_750),
    ] {
        let w = start(Wave::CURRENT, traits, None);
        let n = w.needs().unwrap();
        assert_eq!((n.healthy_kcal, n.stored_kcal), (limit, 17_400));
        assert_eq!(n.hunger, limit - 17_400);
        let mut copy = start(Wave::CURRENT, traits, None);
        let save = serde_json::from_value(state(&w)).unwrap();
        copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
        assert_eq!(state(&copy), state(&w));
        let mut broken = state(&w);
        broken["needs"]["healthy_kcal"] = 17_500.into();
        broken["needs"]["stored_kcal"] = 17_400.into();
        broken["needs"]["hunger"] = 100.into();
        let save = serde_json::from_value(broken).unwrap();
        assert!(copy.restore_snapshot(&save, |_| unreachable!()).is_err());
    }
}

/// A campaign of an earlier release keeps the old sleep: it starts at once,
/// the limit stays 17,500 and nothing new is saved.
#[test]
fn an_earlier_campaign_does_not_change() {
    let wave = Wave::of_release("0.208.0").unwrap();
    let mut w = start(wave, &["EATHEALTH"], None);
    w.sleep(HOUR).unwrap();
    assert!(!w.sleep_question());
    assert_eq!(w.needs().unwrap().healthy_kcal, 17_500);
    let needs = &state(&w)["needs"];
    assert!(needs.get("sleep").is_none() && needs.get("sleep_data").is_none());
}

/// The last try of BN blocks a new roll for the rest of its half hour, and a
/// cough there lasts here. A larger reserve than the limit is cut.
#[test]
fn an_import_keeps_the_last_try_and_the_reserve() {
    let import = |turn: u64, player: Value| {
        let raw = json!({"turn": turn, "player": player});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
        let mut w = blank(None);
        w.import_bn_save(&save).unwrap();
        state(&w)["needs"].clone()
    };
    let player = |extra: Value| {
        let mut p = json!({"name":"Sleeper","str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000,"traits":[]});
        for (key, value) in extra.as_object().unwrap() {
            p[key] = value.clone();
        }
        p
    };
    for (last, next) in [
        (Some(99_940), Some(1740)),
        (Some(98_200), None),
        (Some(100_060), None),
        (None, None),
    ] {
        let extra = last.map_or(json!({}), |at| json!({"last_sleep_check": at}));
        let needs = import(100_000, player(extra));
        assert_eq!(needs["sleep"]["next_try"].as_u64(), next, "{last:?}");
    }
    assert_eq!(import(60, player(json!({})))["sleep"]["next_try"], 1740);
    let fat = import(
        100_000,
        player(json!({"traits":["EATHEALTH"],"stored_calories":22_750})),
    );
    assert_eq!(
        (fat["healthy_kcal"].as_i64(), fat["stored_kcal"].as_i64()),
        (Some(22_750), Some(22_750))
    );
    // BN lists a gained mutation in `mutations` alone.
    for (mutation, reserve, limit) in [("EATDEAD", 20_000, 20_125), ("EATHEALTH", 22_750, 22_750)] {
        let mut mutations = serde_json::Map::new();
        mutations.insert(mutation.into(), json!({}));
        let extra = json!({"mutations":mutations,"stored_calories":reserve});
        let needs = import(100_000, player(extra));
        assert_eq!(
            (
                needs["healthy_kcal"].as_i64(),
                needs["stored_kcal"].as_i64()
            ),
            (Some(limit), Some(reserve)),
            "{mutation}"
        );
    }
    let plain = import(100_000, player(json!({"stored_calories":17_501})));
    assert_eq!(plain["stored_kcal"], 17_500);
}

/// Fatigue from 575 brings random naps of 30 seconds, rolled on each
/// five-minute mark. The test lets a tired survivor wait until one comes and
/// sleeps it: BN ends it after 29 seconds.
#[test]
fn a_tired_survivor_nods_off() {
    let mut w = tired(None, 700, 0);
    for _ in 0..96 {
        w.advance_time(HOUR / 12).unwrap();
        if w.passed_out() {
            break;
        }
    }
    assert!(w.passed_out());
    let at = w.elapsed_moves();
    assert_eq!(at % u64::from(HOUR / 12), 0);
    assert!(w.resolve_effect_sleep().unwrap());
    assert_eq!(w.elapsed_moves() - at, u64::from(29 * SECOND));
    assert_eq!(w.sleep_report().unwrap().cause, Some(Drowse::Nap));
}

/// A torso at 34 degrees wakes a sleeper without a roll, one a little warmer
/// does not. The test writes the temperature into a save and sleeps.
#[test]
fn hypothermia_wakes() {
    let body = |centi: i32| {
        let climate = || {
            let mut w = start(Wave::CURRENT, &[], None);
            w.enable_thermoregulation().unwrap();
            w
        };
        let mut w = climate();
        w.advance_time(60 * SECOND).unwrap();
        let mut value = state(&w);
        value["needs"]["fatigue"] = 383.into();
        value["environment"]["exposure"]["parts"][0]["centi_c"] = centi.into();
        value["environment"]["exposure"]["body_temp_centi_c"] = centi.into();
        let mut w = climate();
        let save = serde_json::from_value(value).unwrap();
        w.restore_snapshot(&save, |_| unreachable!()).unwrap();
        w.sleep(10 * SECOND).unwrap();
        w.sleep_report().unwrap().ended
    };
    assert_eq!(body(3300), Some(Wake::Cold));
    assert_eq!(body(3600), Some(Wake::TimeUp));
}

/// Each six hours of the calendar warn about the reserve: nothing at 70 per
/// cent, then a stronger text below 70, 50, 25 and 10 per cent.
#[test]
fn a_low_reserve_is_warned_about() {
    for (stored, stage) in [
        (17_000, None),
        (11_000, Some(1)),
        (7_000, Some(2)),
        (3_000, Some(3)),
        (1_200, Some(4)),
    ] {
        let w = start(Wave::CURRENT, &[], None);
        let mut value = state(&w);
        value["needs"]["stored_kcal"] = stored.into();
        value["needs"]["hunger"] = (17_500 - stored).into();
        let mut w = restore(&value, None).unwrap();
        let mut heard = None;
        for _ in 0..72 {
            w.advance_time(HOUR / 12).unwrap();
            heard = heard.or(w.take_body_news().hungry);
        }
        assert_eq!(heard, stage, "{stored}");
    }
}

/// "Do not ask again" outlasts an attempt that only runs out of time: the next
/// one does not ask either. Falling asleep or an interruption ends it.
#[test]
fn no_more_questions_holds_for_the_next_attempt() {
    let mut w = tired(None, 100, 0);
    w.sleep(HOUR).unwrap();
    w.keep_trying(false).unwrap();
    assert!(!w.sleep_question());
    let saved = state(&w);
    assert_eq!(saved["needs"]["sleep"]["quiet"], true);
    let mut copy = restore(&saved, None).unwrap();
    for world in [&mut w, &mut copy] {
        let at = world.elapsed_moves();
        world.sleep(HOUR).unwrap();
        assert!(!world.sleep_question());
        assert_eq!(world.elapsed_moves() - at, u64::from(HOUR));
    }
    assert_eq!(state(&copy), state(&w));
}

/// A purifier takes EATDEAD from an imported survivor who has no mutation
/// progression. The larger calorie limit goes with it, and the game saved then
/// opens again.
#[test]
fn a_purified_reserve_loads_again() {
    let raw = json!({"turn":43200,"player":{"name":"Rat","str_max":10,"dex_max":10,
        "int_max":8,"per_max":8,"stamina":8000,"stored_calories":20_000,
        "traits":["POISRESIST"],"mutations":{"THRESH_RAT":{},"EATDEAD":{}},
        "worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"flask_glass",
            "contents":{"items":[{"typeid":"purifier","charges":1}]}}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut start = blank(None);
    start.import_bn_save(&save).unwrap();
    let mut w = start.clone();
    assert_eq!(w.needs().unwrap().healthy_kcal, 20_125);
    let flask = w
        .instances()
        .find(|it| w.contents(it.id).is_some())
        .unwrap()
        .id;
    let drunk = w.apply(Action::Consume(flask));
    assert!(matches!(drunk, Outcome::Consumed(_)), "{drunk:?}");
    assert!(!w.has_mutation("EATDEAD"));
    let n = w.needs().unwrap();
    assert_eq!((n.healthy_kcal, n.stored_kcal), (17_500, 17_500));
    let mut copy = start.clone();
    let saved = serde_json::from_value(state(&w)).unwrap();
    copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(state(&copy), state(&w));
}

/// Mutations may come after the needs, as in a new campaign. The calorie limit
/// follows them then too.
#[test]
fn mutations_enabled_after_needs_set_the_limit() {
    let mut w = blank(None);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(&["EATHEALTH"]).unwrap();
    assert_eq!(w.needs().unwrap().healthy_kcal, 22_750);
}

/// An edited import is refused and not repaired: a calorie limit that the
/// traits do not give, and sleep state in the rules of an earlier release.
#[test]
fn an_edited_import_is_refused() {
    let raw = json!({"turn":100_000,"player":{"name":"Sleeper","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"traits":[],"last_sleep_check":99_940}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let plain = serde_json::to_value(save).unwrap();
    let import = |value: &Value| {
        let save: crt_core::BnSave = serde_json::from_value(value.clone()).unwrap();
        blank(None).import_bn_save(&save).map(|_| ())
    };
    import(&plain).unwrap();
    let mut fat = plain.clone();
    fat["kcal_limit"] = 22_750.into();
    fat["stored_kcal"] = 22_750.into();
    assert!(import(&fat).is_err());
    let mut old = plain.clone();
    old["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    assert!(import(&old).is_err());
    old.as_object_mut().unwrap().remove("next_try");
    import(&old).unwrap();
}

/// A real grenade far enough to do no harm wakes a sleeper when its fuse ends,
/// and a deaf one sleeps on. The test throws it and goes to sleep.
#[test]
fn a_far_grenade_wakes_only_those_who_hear() {
    let night = |traits: &[&str]| {
        let row = ".".repeat(30);
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[row, row],"fill_ter":"t_floor"})).unwrap();
        let fresh = || {
            let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            if !traits.is_empty() {
                w.enable_mutations(traits).unwrap();
            }
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.seed_combat(42);
            let grenade = w
                .place_single_by_id(Point { x: 1, y: 0 }, "grenade")
                .unwrap();
            (w, grenade)
        };
        let (start, grenade) = fresh();
        let mut value = state(&start);
        value["needs"]["fatigue"] = 383.into();
        let mut w = fresh().0;
        w.restore_snapshot(&serde_json::from_value(value).unwrap(), |_| unreachable!())
            .unwrap();
        w.apply(Action::Pickup(grenade));
        // A throw arms nothing, so pull the pin first.
        let pin = w
            .item_uses()
            .iter()
            .find(|it| it.item == grenade)
            .unwrap()
            .slot;
        w.use_item(grenade, pin).unwrap();
        w.apply(Action::Throw {
            id: grenade,
            target: Point { x: 14, y: 0 },
        });
        assert!(w.active_explosives()[0].position.x > 8);
        w.sleep(60 * SECOND).unwrap();
        assert_eq!(w.damage_taken(), 0);
        assert!(w.active_explosives().is_empty());
        w.sleep_report().unwrap().ended
    };
    assert_eq!(night(&[]), Some(Wake::Noise));
    assert_eq!(night(&["DEAF"]), Some(Wake::TimeUp));
}
