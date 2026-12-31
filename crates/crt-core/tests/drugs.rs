//! Drug consumption, remedies, alcohol, stimulant pseudo-effects, smoking and
//! overdose rules from BN `iuse_actor.cpp`, `iuse.cpp`, `consumption.cpp`,
//! `suffer.cpp`, `character_turn.cpp`, `character.cpp` and `item.cpp`.
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    Action::{Consume, Wait},
    BodyPart, Calendar, Catalog, Dose, DoseDenial, DoseNote, FieldKind, Item, MapSpec, MealWarning,
    NeedDeath, Outcome, Point, Survivor, UseDenial, UseNote, UseRule, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 2, y: 2 };
const BESIDE: Point = Point { x: 3, y: 2 };
const MINUTE: u32 = 6000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut d =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        d.enable_implant_rules();
        d
    })
}

fn setup(wave: Wave, traits: &[&str], bionics: &[&str], seed: u64) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", ".....", ".....", "....."],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(seed);
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
        .unwrap();
    if !traits.is_empty() {
        w.enable_mutations(traits).unwrap();
    }
    if !bionics.is_empty() {
        w.enable_surgery(bionics, 0, 8).unwrap();
    }
    w
}

fn plain(seed: u64) -> World<'static> {
    setup(Wave::CURRENT, &[], &[], seed)
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    assert!(
        matches!(
            w.apply(crt_core::Action::Pickup(item)),
            Outcome::PickedUp(_)
        ),
        "{id}"
    );
    item
}

fn give_charged(w: &mut World<'static>, id: &str, charges: u32) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    w.set_initial_charge(item, charges).unwrap();
    assert!(
        matches!(
            w.apply(crt_core::Action::Pickup(item)),
            Outcome::PickedUp(_)
        ),
        "{id}"
    );
    item
}

fn hungry(start: &World<'static>, w: &World<'static>) -> World<'static> {
    let mut edited = state(w);
    edited["needs"]["stored_kcal"] = json!(5000);
    edited["needs"]["hunger"] = json!(12500);
    edited["needs"]["thirst"] = json!(600);
    load(start, &edited).unwrap()
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(start: &World<'static>, value: &Value) -> anyhow::Result<World<'static>> {
    let mut copy = start.clone();
    copy.restore_snapshot(&serde_json::from_value(value.clone())?, |_| unreachable!())?;
    Ok(copy)
}

fn effect_left(w: &World<'_>, id: &str) -> Option<(u32, u16)> {
    w.native_modifiers()
        .find(|m| m.id == id)
        .map(|m| ((m.remaining_moves / 100) as u32, m.intensity))
}

fn stat_bonuses(w: &World<'_>) -> [i32; 5] {
    let mut sum = [0i32; 5];
    for m in w.native_modifiers() {
        sum[0] += m.strength;
        sum[1] += m.dexterity;
        sum[2] += m.perception;
        sum[3] += m.intelligence;
        sum[4] += m.speed;
    }
    // Pseudo-effects (stim, depressants, stim_overdose) are folded into stats.
    // Check them via the world's speed/stat queries when needed.
    sum
}

fn use_slot(w: &World<'_>, id: u64, action: &str) -> usize {
    w.item_uses()
        .into_iter()
        .find(|u| u.item == id && u.action.action == action)
        .unwrap_or_else(|| panic!("no {action} use on item {id}"))
        .slot
}

/// Every `consume_drug` entry in `data/json` (60 including inherited
/// `gummy_vitamins`) must fall in exactly one classification group, and all of
/// its effect ids and field ids must be known to CRT.
#[test]
fn every_drug_has_a_group() {
    let d = data();
    let painkillers: BTreeSet<&str> = [
        "aspirin",
        "chem_DMSO",
        "codeine",
        "heroin",
        "morphine",
        "oxycodone",
        "poppy_pain",
        "sizzurp",
        "tramadol",
        "leech_flower",
    ]
    .into();
    let stimulants: BTreeSet<&str> =
        ["adderall", "caff_gum", "caffeine", "coke", "crack", "meth"].into();
    let tobacco: BTreeSet<&str> = [
        "chaw",
        "cig",
        "cigar",
        "handrolled_cig",
        "nic_gum",
        "tobacco",
        "advanced_ecig",
        "ecig",
    ]
    .into();
    let cannabis: BTreeSet<&str> = [
        "candy3_weed",
        "joint",
        "blunt",
        "weed",
        "space_cake",
        "brownie_weed",
        "dab_pen",
        "dab_pen_disposable",
        "nectar_collector",
        "hi_q_shatter",
        "hi_q_wax",
        "hi_q_distillate",
        "hi_q_distillate_cart",
        "hi_q_crude_oil",
        "lo_q_crude_oil",
        "lo_q_crude_oil_filtered",
        "hi_q_crude_oil_filtered",
    ]
    .into();
    let vitamins: BTreeSet<&str> = [
        "vitamins",
        "gummy_vitamins",
        "calcium_tablet",
        "bonemeal_tablet",
        "flavored_bonemeal_tablet",
        "inj_vitb",
        "inj_iron",
    ]
    .into();
    let rest: BTreeSet<&str> = [
        "melatonin_tablet",
        "fungal_painkiller",
        "chloroform_rag",
        "gum",
        "ghb",
        "iodine",
        "lactaid",
        "lsd",
        "prussian_blue",
        "pepto",
        "panacea",
        "royal_jelly",
    ]
    .into();
    let valid_fields: BTreeSet<&str> = [
        "fd_cigsmoke",
        "fd_weedsmoke",
        "fd_cracksmoke",
        "fd_methsmoke",
    ]
    .into();
    let mut found = 0usize;
    let mut counts = [0usize; 6];
    let mut all_names = BTreeSet::new();
    for def in d.item_definitions() {
        let id = &def.id;
        for action in def.uses.values() {
            let UseRule::Drug(drug) = &action.rule else {
                continue;
            };
            found += 1;
            all_names.insert(id.as_str());
            let groups = [
                painkillers.contains(id.as_str()),
                stimulants.contains(id.as_str()),
                tobacco.contains(id.as_str()),
                cannabis.contains(id.as_str()),
                vitamins.contains(id.as_str()),
                rest.contains(id.as_str()),
            ];
            let hits: usize = groups.iter().map(|&g| usize::from(g)).sum();
            assert_eq!(hits, 1, "{id} matched {hits} groups");
            for (c, g) in counts.iter_mut().zip(groups) {
                *c += usize::from(g);
            }
            for f in drug.fields.keys() {
                assert!(valid_fields.contains(f.as_str()), "{id}: unknown field {f}");
            }
            for tool in drug.tools_needed.keys() {
                assert!(
                    tool == "apparatus" || d.item_kind(tool).is_some(),
                    "{id}: unknown tool {tool}"
                );
            }
        }
    }
    assert_eq!(found, 60, "expected 60 consume_drug entries");
    assert_eq!(counts, [10, 6, 8, 17, 7, 12]);
}

/// Oxycodone lowers stimulant by 4, sets health_target -1, costs 350 moves and
/// raises painkiller over 1200 s; aspirin caps `pkill1` at 240 s.
#[test]
fn painkillers_ease_pain() {
    let mut w = plain(42);
    let oxy = give(&mut w, "oxycodone");
    let before = w.elapsed_moves();
    assert!(matches!(w.apply(Consume(oxy)), Outcome::Consumed(_)));
    assert_eq!(w.elapsed_moves() - before, 350);
    let n = w.needs().unwrap();
    assert_eq!(n.stimulant, -4);
    assert_eq!(n.effect_symptoms.unwrap().health_target, -1);
    assert!(effect_left(&w, "pkill3").is_some());
    assert!(effect_left(&w, "pkill2").is_some());
    w.advance_time(1200 * 100).unwrap();
    let pkill = w.needs().unwrap().effect_symptoms.unwrap().painkiller;
    assert!((50..=70).contains(&pkill), "unexpected pkill {pkill}");

    let mut w = plain(42);
    let asp1 = give(&mut w, "aspirin");
    let asp2 = give(&mut w, "aspirin");
    assert!(matches!(w.apply(Consume(asp1)), Outcome::Consumed(_)));
    let first = effect_left(&w, "pkill1").unwrap().0;
    assert!((235..=240).contains(&first), "aspirin cap: {first}");
    assert!(matches!(w.apply(Consume(asp2)), Outcome::Consumed(_)));
    let second = effect_left(&w, "pkill1").unwrap().0;
    assert!((235..=240).contains(&second), "aspirin re-cap: {second}");
}

/// Stimulants cap at 3x their own value, flip direction cleanly from the
/// opposite sign, and caffeine lowers fatigue without going below zero.
#[test]
fn stimulants_have_a_cap() {
    let mut w = plain(42);
    for expected in [12, 24, 36, 36] {
        let c = give(&mut w, "caffeine");
        assert!(matches!(w.apply(Consume(c)), Outcome::Consumed(_)));
        assert_eq!(w.needs().unwrap().stimulant, expected);
    }
    let mut w = plain(42);
    for expected in [24, 48, 72, 72] {
        let a = give(&mut w, "adderall");
        assert!(matches!(w.apply(Consume(a)), Outcome::Consumed(_)));
        assert_eq!(w.needs().unwrap().stimulant, expected);
    }
    let start = plain(42);
    let mut edited = state(&start);
    edited["needs"]["stimulant"] = json!(-10);
    edited["needs"]["fatigue"] = json!(5);
    let mut w = load(&start, &edited).unwrap();
    let c = give(&mut w, "caffeine");
    assert!(matches!(w.apply(Consume(c)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().stimulant, 2);
    assert_eq!(w.needs().unwrap().fatigue, 0);
}

/// Crack requires both a smoking apparatus and fire; refusals leave state
/// unchanged, while a valid use grants `cocaine_high` level 3 and emits smoke.
#[test]
fn crack_needs_pipe_and_fire() {
    let mut w = plain(42);
    give_charged(&mut w, "lighter", 25);
    let crack = give(&mut w, "crack");
    w.clear_action_feedback();
    let before = state(&w);
    assert_eq!(w.dose_refusal(crack), Some(DoseDenial::Apparatus));
    assert_eq!(w.apply(Consume(crack)), Outcome::DoseRefused);
    assert_eq!(state(&w), before);

    // Without fire.
    let mut w = plain(42);
    give(&mut w, "crackpipe");
    let crack = give(&mut w, "crack");
    w.clear_action_feedback();
    let before = state(&w);
    assert_eq!(w.dose_refusal(crack), Some(DoseDenial::NoFire));
    assert_eq!(w.apply(Consume(crack)), Outcome::DoseRefused);
    assert_eq!(state(&w), before);

    let mut w = plain(42);
    give_charged(&mut w, "lighter", 25);
    give(&mut w, "crackpipe");
    let crack = give(&mut w, "crack");
    let kcal_before = w.needs().unwrap().stored_kcal;
    let moved_before = w.elapsed_moves();
    assert!(matches!(w.apply(Consume(crack)), Outcome::Consumed(_)));
    assert_eq!(w.elapsed_moves() - moved_before, 350);
    assert_eq!(w.needs().unwrap().stimulant, 40);
    assert_eq!(w.needs().unwrap().stored_kcal, kcal_before + 100);
    let (secs, level) = effect_left(&w, "cocaine_high").unwrap();
    assert_eq!(level, 3);
    assert!((17990..=18000).contains(&secs), "secs={secs}");
    let smoke = (-2..=2).any(|dx| {
        (-2..=2).any(|dy| {
            w.field_at(
                Point {
                    x: (HERE.x as i16 + dx) as u16,
                    y: (HERE.y as i16 + dy) as u16,
                },
                FieldKind::Cracksmoke,
            ) > 0
        })
    });
    assert!(smoke, "crack should produce fd_cracksmoke");
}

/// Heroin requires a syringe (or `bio_syringe`) without consuming it; weed
/// ignores `NO_INGEST` quench while applying stat adjustments and 290 moves.
#[test]
fn heroin_weed_and_meth() {
    let mut w = plain(42);
    let h = give(&mut w, "heroin");
    assert_eq!(w.apply(Consume(h)), Outcome::DoseRefused);
    assert!(matches!(w.dose_refusal(h), Some(DoseDenial::Tool(_))));
    let syr = give(&mut w, "syringe");
    assert!(matches!(w.apply(Consume(h)), Outcome::Consumed(_)));
    assert!(w.instance(syr).is_some(), "syringe stays after dose");

    let mut bio = setup(Wave::CURRENT, &[], &["bio_syringe"], 42);
    let h2 = give(&mut bio, "heroin");
    assert!(matches!(bio.apply(Consume(h2)), Outcome::Consumed(_)));

    let mut w = plain(42);
    give_charged(&mut w, "lighter", 25);
    give(&mut w, "crackpipe");
    let weed = give(&mut w, "weed");
    let kcal = w.needs().unwrap().stored_kcal;
    let thirst = w.needs().unwrap().thirst;
    let t = w.elapsed_moves();
    assert!(matches!(w.apply(Consume(weed)), Outcome::Consumed(_)));
    assert_eq!(w.elapsed_moves() - t, 290);
    assert_eq!(w.needs().unwrap().stored_kcal, kcal - 40);
    assert_eq!(w.needs().unwrap().thirst, thirst + 6);
    assert!(effect_left(&w, "weed_high").is_some());

    let mut w = plain(42);
    give_charged(&mut w, "lighter", 25);
    give(&mut w, "crackpipe");
    let meth = give(&mut w, "meth");
    let t = w.elapsed_moves();
    let kcal = w.needs().unwrap().stored_kcal;
    let thirst = w.needs().unwrap().thirst;
    assert!(matches!(w.apply(Consume(meth)), Outcome::Consumed(_)));
    assert_eq!(w.elapsed_moves() - t, 500);
    assert_eq!(w.needs().unwrap().stored_kcal, (kcal + 1000).min(17500));
    assert_eq!(w.needs().unwrap().thirst, (thirst - 100).max(-100));
    assert!(effect_left(&w, "meth").is_some());
}

/// TOLERANCE and LIGHTWEIGHT do not alter `consume_drug` durations in BN.
#[test]
fn traits_do_not_change_a_drug() {
    let take_tobacco = |traits: &[&str]| {
        let mut w = setup(Wave::CURRENT, traits, &[], 42);
        give_charged(&mut w, "lighter", 25);
        give(&mut w, "crackpipe");
        let tob = give(&mut w, "tobacco");
        assert!(matches!(w.apply(Consume(tob)), Outcome::Consumed(_)));
        effect_left(&w, "cig").unwrap().0
    };
    let usual = take_tobacco(&[]);
    assert_eq!(take_tobacco(&["TOLERANCE"]), usual);
    assert_eq!(take_tobacco(&["LIGHTWEIGHT"]), usual);
}

/// Ecig runs through the use panel, spends one charge, emits smoke and prints
/// `TooMuch` only when existing `cig` exceeds 600 s (still extending it).
#[test]
fn ecig_and_too_much_warning() {
    let mut w = plain(42);
    let ecig = give(&mut w, "ecig");
    let slot = use_slot(&w, ecig, "consume_drug");
    let before = w.elapsed_moves();
    let report = w.use_item(ecig, slot).unwrap();
    assert_eq!(report.before, report.after);
    assert_eq!(w.elapsed_moves() - before, 200);
    assert_eq!(w.needs().unwrap().stimulant, 1);
    assert_eq!(
        w.needs().unwrap().effect_symptoms.unwrap().health_target,
        -1
    );
    assert!(!w.dose_notes().contains(&DoseNote::TooMuch));

    // At 600 s left no warning; at 601 s left TooMuch fires and cig still grows.
    let mut w = plain(42);
    let ecig = give(&mut w, "ecig");
    w.take_dose(Dose {
        id: "cig",
        seconds: 600,
        ..Default::default()
    })
    .unwrap();
    let slot = use_slot(&w, ecig, "consume_drug");
    w.use_item(ecig, slot).unwrap();
    assert!(!w.dose_notes().contains(&DoseNote::TooMuch));

    let mut w = plain(42);
    let ecig = give(&mut w, "ecig");
    w.take_dose(Dose {
        id: "cig",
        seconds: 601,
        ..Default::default()
    })
    .unwrap();
    let slot = use_slot(&w, ecig, "consume_drug");
    w.use_item(ecig, slot).unwrap();
    assert!(w.dose_notes().contains(&DoseNote::TooMuch));
    assert!(effect_left(&w, "cig").unwrap().0 > 601);
}

/// A lit cigarette runs its clock, refuses a second one while burning, leaves
/// a `cig_butt` when done, and survives save/restore identically.
#[test]
fn cig_burns_and_survives_save() {
    let start = plain(42);
    let mut w = start.clone();
    give_charged(&mut w, "lighter", 25);
    let c1 = give(&mut w, "cig");
    let c2 = give(&mut w, "cig");
    assert!(matches!(w.apply(Consume(c1)), Outcome::Consumed(_)));
    assert_eq!(w.smoking().map(|(id, _)| id), Some("cig_lit"));
    assert_eq!(w.dose_refusal(c2), Some(DoseDenial::Smoking));
    assert_eq!(w.apply(Consume(c2)), Outcome::DoseRefused);

    w.advance_time(120 * 100).unwrap();
    let mid = state(&w);
    let mut restored = load(&start, &mid).unwrap();
    w.advance_time(300 * 100).unwrap();
    restored.advance_time(300 * 100).unwrap();
    assert_eq!(state(&w), state(&restored));
    assert!(w.smoking().is_none());
    let butt = data().item_kind("cig_butt").unwrap();
    let butts = w.instances().filter(|it| it.kind == butt).count();
    assert_eq!(butts, 1);

    // Reject a tampered smoke end time.
    let mut bad = mid.clone();
    bad["features"]["smoke"]["ends"] = json!(99999);
    assert!(load(&start, &bad).is_err());
    let mut bad_item = mid.clone();
    bad_item["features"]["smoke"]["lit"] = json!("aspirin");
    assert!(load(&start, &bad_item).is_err());
    // Reject smoke in an earlier wave.
    let old = setup(Wave::of_release("0.209.0").unwrap(), &[], &[], 42);
    assert!(load(&old, &mid).is_err());
}

/// Xanax, Prozac, sleep pills, DayQuil/NyQuil, Inhaler and Stimpack apply
/// their respective BN effects and rules.
#[test]
fn single_remedies_match_bn() {
    // Xanax adds 22% (1188 s) on repeat.
    let mut w = plain(42);
    let x1 = give(&mut w, "xanax");
    let x2 = give(&mut w, "xanax");
    assert!(matches!(w.apply(Consume(x1)), Outcome::Consumed(_)));
    let first = effect_left(&w, "took_xanax").unwrap().0;
    assert!((5395..=5400).contains(&first));
    assert!(matches!(w.apply(Consume(x2)), Outcome::Consumed(_)));
    let second = effect_left(&w, "took_xanax").unwrap().0;
    assert!((6580..=6588).contains(&second), "second={second}");

    // Prozac second dose keeps duration and adds +3 stim before the item's -5.
    let mut w = plain(42);
    let p1 = give(&mut w, "prozac");
    let p2 = give(&mut w, "prozac");
    assert!(matches!(w.apply(Consume(p1)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().stimulant, -5);
    assert!(matches!(w.apply(Consume(p2)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().stimulant, -7);

    // Sleeping pills add 60 fatigue and -8 stim; DayQuil/NyQuil set took_flumed.
    let mut w = plain(42);
    let sl = give(&mut w, "pills_sleep");
    assert!(matches!(w.apply(Consume(sl)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().fatigue, 60);
    assert_eq!(w.needs().unwrap().stimulant, -8);
    assert!(w.dose_notes().contains(&DoseNote::Sleepy));

    let mut w = plain(42);
    let dq = give(&mut w, "dayquil");
    assert!(matches!(w.apply(Consume(dq)), Outcome::Consumed(_)));
    assert!(effect_left(&w, "took_flumed").unwrap().0 >= 35990);

    // Inhaler removes asthma/smoke and costs 0 moves.
    let mut w = plain(42);
    w.take_dose(Dose {
        id: "asthma",
        seconds: 600,
        ..Default::default()
    })
    .unwrap();
    w.take_dose(Dose {
        id: "smoke",
        seconds: 600,
        ..Default::default()
    })
    .unwrap();
    let inh = give(&mut w, "inhaler");
    let slot = use_slot(&w, inh, "INHALER");
    let t = w.elapsed_moves();
    w.use_item(inh, slot).unwrap();
    assert_eq!(w.elapsed_moves(), t);
    assert!(effect_left(&w, "asthma").is_none());
    assert!(effect_left(&w, "smoke").is_none());
    assert!(effect_left(&w, "took_antiasthmatic").is_some());

    // Stimpack must be worn; wearing and using gives stimpack lvl 2, +20 stim,
    // +2 painkiller, -100 fatigue, full stamina and 0 moves.
    let mut w = plain(42);
    let sp = give(&mut w, "rx11_stimpack");
    let slot = use_slot(&w, sp, "STIMPACK");
    assert!(matches!(
        w.item_uses()
            .into_iter()
            .find(|u| u.item == sp)
            .unwrap()
            .denial,
        Some(UseDenial::NotWorn)
    ));
    w.apply(crt_core::Action::ToggleInstance(sp));
    let t = w.elapsed_moves();
    w.use_item(sp, slot).unwrap();
    assert_eq!(w.elapsed_moves(), t);
    assert_eq!(w.needs().unwrap().stimulant, 20);
    assert_eq!(w.needs().unwrap().effect_symptoms.unwrap().painkiller, 2);
    assert_eq!(effect_left(&w, "stimpack").unwrap().1, 2);
}

/// Vodka x5, beer, moonshine and ALCMET follow BN's durations and stim rules.
#[test]
fn alcohol_rules_and_traits() {
    let start = plain(42);
    let mut w = hungry(&start, &start);
    let started = w.elapsed_moves();
    for _ in 0..5 {
        let v = give(&mut w, "vodka");
        assert!(matches!(w.apply(Consume(v)), Outcome::Consumed(_)));
    }
    let elapsed_s = ((w.elapsed_moves() - started) / 100) as u32;
    let (secs, level) = effect_left(&w, "drunk").unwrap();
    assert_eq!(level, 2);
    assert!(
        (7800 - elapsed_s).abs_diff(secs) <= 10,
        "vodka x5 secs={secs}, elapsed_s={elapsed_s}"
    );
    assert_eq!(w.needs().unwrap().stimulant, -36);
    let _ = stat_bonuses(&w);

    let mut w = hungry(&start, &start);
    let t = w.elapsed_moves();
    let beer = give(&mut w, "beer");
    assert!(matches!(w.apply(Consume(beer)), Outcome::Consumed(_)));
    let elapsed_s = ((w.elapsed_moves() - t) / 100) as u32;
    assert!(
        (1032 - elapsed_s).abs_diff(effect_left(&w, "drunk").unwrap().0) <= 5,
        "beer drunk={:?} elapsed_s={elapsed_s}",
        effect_left(&w, "drunk")
    );

    let mut w = hungry(&start, &start);
    let t = w.elapsed_moves();
    let ms = give(&mut w, "moonshine");
    assert!(matches!(w.apply(Consume(ms)), Outcome::Consumed(_)));
    let elapsed_s = ((w.elapsed_moves() - t) / 100) as u32;
    assert!(
        (2124 - elapsed_s).abs_diff(effect_left(&w, "drunk").unwrap().0) <= 5,
        "moonshine drunk={:?} elapsed_s={elapsed_s}",
        effect_left(&w, "drunk")
    );

    // ALCMET cancels vodka's depressant and adds 120 immediate kcal.
    let alc_start = setup(Wave::CURRENT, &["ALCMET"], &[], 42);
    let mut w = hungry(&alc_start, &alc_start);
    let kcal = w.needs().unwrap().stored_kcal;
    let v = give(&mut w, "vodka");
    assert!(matches!(w.apply(Consume(v)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().stimulant, 0);
    assert_eq!(w.needs().unwrap().stored_kcal, kcal + 120);
    assert_eq!(w.needs().unwrap().stomach_kcal, 79);
}

/// Drunk level 5, GHB with low stim, and painkiller > 240 kill at the next
/// 5-minute boundary with `NeedDeath::Overdose`.
#[test]
fn overdoses_kill_at_five_minute_boundary() {
    // 24000 s drunk at the 5-minute boundary kills (taken at t=0 -> 24300 s).
    let mut w = plain(42);
    w.take_dose(Dose {
        id: "drunk",
        seconds: 24300,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(effect_left(&w, "drunk").unwrap().1, 5);
    w.advance_time(MINUTE * 5).unwrap();
    assert_eq!(w.hp(), 0);
    assert_eq!(w.needs().unwrap().death, Some(NeedDeath::Overdose));

    // 23999 s at the 5-minute boundary survives (taken at t=0 -> 24299 s).
    let mut w = plain(42);
    w.take_dose(Dose {
        id: "drunk",
        seconds: 24299,
        ..Default::default()
    })
    .unwrap();
    w.advance_time(MINUTE * 5).unwrap();
    assert!(w.hp() > 0);

    // GHB x3 -> stim -90 with took_antinarcoleptic -> dead.
    let mut w = plain(42);
    give(&mut w, "syringe");
    for _ in 0..3 {
        let g = give(&mut w, "ghb");
        assert!(matches!(w.apply(Consume(g)), Outcome::Consumed(_)));
    }
    assert_eq!(w.needs().unwrap().stimulant, -90);
    w.advance_time(MINUTE * 5).unwrap();
    assert_eq!(w.needs().unwrap().death, Some(NeedDeath::Overdose));

    // Same stim without took_antinarcoleptic lives.
    let start = plain(42);
    let mut edited = state(&start);
    edited["needs"]["stimulant"] = json!(-90);
    let mut w = load(&start, &edited).unwrap();
    w.advance_time(MINUTE * 5).unwrap();
    assert!(w.hp() > 0);

    // Painkiller 241 dies, 240 lives (advance 1 s so initial symptoms check passes).
    let mut w = start.clone();
    w.advance_time(100).unwrap();
    let mut edited = state(&w);
    edited["needs"]["effect_symptoms"]["painkiller"] = json!(241);
    let mut w = load(&start, &edited).unwrap();
    w.advance_time(MINUTE * 5).unwrap();
    assert_eq!(w.needs().unwrap().death, Some(NeedDeath::Overdose));

    let mut w = start.clone();
    w.advance_time(100).unwrap();
    let mut edited = state(&w);
    edited["needs"]["effect_symptoms"]["painkiller"] = json!(240);
    let mut w = load(&start, &edited).unwrap();
    w.advance_time(MINUTE * 5).unwrap();
    assert!(w.hp() > 0);
}

/// Stimulant suffering triggers shakes > 110 (10m boundary) and nausea > 75
/// (5m boundary), while 110 and 75 stay clear.
#[test]
fn stimulant_suffering_thresholds() {
    let run = |stim: i32| {
        let start = plain(42);
        let mut edited = state(&start);
        edited["needs"]["stimulant"] = json!(stim);
        let mut w = load(&start, &edited).unwrap();
        w.advance_time(600 * 100).unwrap();
        w
    };
    // Stimulant decays by 1 at each 5m boundary (300 s and 600 s), before the
    // 10m shakes check (600 s) and 5m nausea check (300 s).
    let w113 = run(113);
    assert!(effect_left(&w113, "shakes").is_some());
    let w112 = run(112);
    assert!(effect_left(&w112, "shakes").is_none());
    let w78 = run(78);
    assert!(w78.needs().unwrap().infestation.unwrap().nausea_seconds > 0);
    let w77 = run(77);
    assert_eq!(w77.needs().unwrap().infestation.unwrap().nausea_seconds, 0);
}

/// Campaigns from before `SM_DRUGS` keep the old behavior: vodka adds no
/// `drunk`, aspirin is `NotFood`, and the use panel omits `ecig`.
#[test]
fn an_earlier_campaign_drinks_as_before() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = setup(old, &[], &[], 42);
    let vodka = give(&mut w, "vodka");
    assert!(matches!(w.apply(Consume(vodka)), Outcome::Consumed(_)));
    assert!(effect_left(&w, "drunk").is_none());
    let aspirin = give(&mut w, "aspirin");
    assert_eq!(w.apply(Consume(aspirin)), Outcome::NotFood);
    let ecig = give(&mut w, "ecig");
    assert!(w.item_uses().into_iter().all(|u| u.item != ecig));
    let _ = w.apply(Wait);
}

/// None of the new drug effects added to `PLAYED` may appear in the import
/// list (`Catalog::modifier_rule`).
#[test]
fn played_drug_effects_stay_out_of_import_ids() {
    let d = data();
    for id in [
        "took_xanax",
        "took_prozac",
        "took_prozac_bad",
        "took_flumed",
        "took_antiasthmatic",
        "took_antinarcoleptic",
        "melatonin",
        "fungal_rage",
        "iodine",
        "lactaid",
        "pblue",
        "tummy_tablet",
        "cureall",
        "cureall_lesser",
        "potion_numbness",
        "potion_strength",
        "potion_speed",
    ] {
        assert!(d.modifier_rule(id).is_none(), "{id} leaked into IDS");
    }
}

/// Panacea ends bad poison, food poisoning and fungus, raises health target by
/// 25, grants speed +20 for 10 s and leaves painkiller +5.
#[test]
fn panacea_cures_ailments() {
    let start = plain(42);
    let mut w = start.clone();
    w.advance_time(100).unwrap();
    let mut edited = state(&w);
    edited["needs"]["sickness_seconds"] = json!(600);
    let mut w = load(&start, &edited).unwrap();
    w.take_dose(Dose {
        id: "badpoison",
        seconds: 300,
        ..Default::default()
    })
    .unwrap();
    let p = give(&mut w, "panacea");
    assert!(matches!(w.apply(Consume(p)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().sickness_seconds, 0);
    assert!(effect_left(&w, "panacea").is_some());
    assert_eq!(
        w.needs().unwrap().effect_symptoms.unwrap().health_target,
        25
    );
    assert!(w.needs().unwrap().effect_symptoms.unwrap().painkiller >= 5);
}

/// `DosePreview` exposes deterministic preview info for vodka, ecig and
/// overdose risks without drawing random numbers.
#[test]
fn dose_preview_matches_effects_and_warnings() {
    let mut w = plain(42);
    let vodka = give(&mut w, "vodka");
    let preview = w.dose_preview(vodka).unwrap();
    assert_eq!(preview.drunk, Some([0, 1]));
    assert_eq!(preview.drunk_seconds, 1560);
    assert_eq!(preview.stimulant, [0, -12]);
    assert_eq!(preview.moves, 250);
    assert!(!preview.overdose_risk);

    let ecig = give(&mut w, "ecig");
    let ep = w.dose_preview(ecig).unwrap();
    assert_eq!(ep.moves, 200);
    assert_eq!(ep.stimulant, [0, 1]);
    assert!(ep.effects.iter().any(|(id, s)| id == "cig" && *s == 300));
    let _ = Item::Bandage;
}

/// Checks: `dose_preview` caps drug effect durations at `effect_type.max_duration`
/// while leaving uncapped effects intact. Why: #378 previewed `aspirin` as
/// `pkill1` 12m (720s) even though `effects.json` caps `pkill1` at 4m (240s).
/// How: inspect `dose_preview` for `aspirin` (`pkill1` -> 240s) and `codeine`
/// (`pkill2` -> 1080s), then consume `aspirin` and verify `effect_left` agrees.
#[test]
fn dose_preview_caps_effect_duration_at_max_duration() {
    let mut w = plain(42);
    let aspirin = give(&mut w, "aspirin");
    let asp_preview = w.dose_preview(aspirin).unwrap();
    assert_eq!(
        asp_preview
            .effects
            .iter()
            .find(|(id, _)| id == "pkill1")
            .map(|(_, s)| *s),
        Some(240),
        "{:?}",
        asp_preview.effects
    );

    let codeine = give(&mut w, "codeine");
    let cod_preview = w.dose_preview(codeine).unwrap();
    assert_eq!(
        cod_preview
            .effects
            .iter()
            .find(|(id, _)| id == "pkill2")
            .map(|(_, s)| *s),
        Some(1080),
        "{:?}",
        cod_preview.effects
    );

    assert!(matches!(w.apply(Consume(aspirin)), Outcome::Consumed(_)));
    let left = effect_left(&w, "pkill1").unwrap().0;
    assert!((235..=240).contains(&left), "aspirin cap: {left}");
}

fn dose(w: &mut World<'_>, id: &'static str, seconds: u32) {
    let dose = Dose {
        id,
        seconds,
        ..Default::default()
    };
    w.take_dose(dose).unwrap();
}

fn told(w: &World<'_>, note: UseNote) -> bool {
    w.dose_notes().contains(&DoseNote::Use(note))
}

/// The medicine that `iuse.cpp` handles by name: diazepam, thorazine, the
/// vaccine, eye drops and the adrenaline injector. Each is taken with `!` as
/// in BN, and its effect, note, time and left item are compared with the C++.
#[test]
fn named_medicine_matches_bn() {
    // 8 h less strength times 0-10 min, and the shaking stops.
    let mut w = plain(7);
    dose(&mut w, "shakes", 3000);
    let pill = give(&mut w, "diazepam");
    assert!(matches!(w.apply(Consume(pill)), Outcome::Consumed(_)));
    let left = effect_left(&w, "valium").unwrap().0;
    let least = 28800 - 600 * u32::from(w.survivor().unwrap().strength);
    assert!((least - 10..=28800).contains(&left), "{left}");
    assert!(effect_left(&w, "shakes").is_none());
    assert!(told(&w, UseNote::ShakesStopped));

    // A second dose starts anew and tires more.
    let mut w = plain(7);
    dose(&mut w, "visuals", 3000);
    dose(&mut w, "hallu", 3000);
    let pills = [give(&mut w, "thorazine"), give(&mut w, "thorazine")];
    let own = data()
        .food_details(data().item_kind("thorazine").unwrap())
        .unwrap()
        .serving
        .fatigue_mod;
    let mut fatigue = w.needs().unwrap().fatigue;
    for (pill, tired) in pills.into_iter().zip([5, 20]) {
        assert!(matches!(w.apply(Consume(pill)), Outcome::Consumed(_)));
        let extra = if told(&w, UseNote::Exhausted) { 50 } else { 0 };
        let next = w.needs().unwrap().fatigue;
        assert_eq!(next, (fatigue + tired + extra - own).max(0));
        fatigue = next;
    }
    assert!((43190..=43200).contains(&effect_left(&w, "took_thorazine").unwrap().0));
    assert!(effect_left(&w, "visuals").is_none() && effect_left(&w, "hallu").is_none());

    // The vaccine raises the health that the body heads for to its limit.
    let mut w = plain(7);
    let shot = give(&mut w, "vaccine_shot");
    assert!(matches!(w.apply(Consume(shot)), Outcome::Consumed(_)));
    let symptoms = w.needs().unwrap().effect_symptoms.unwrap();
    assert_eq!(symptoms.health_target, 200);
    assert_eq!(w.injuries().unwrap().pain(), 3);
    let syringe = data().item_kind("syringe").unwrap();
    assert!(w.instances().any(|it| it.kind == syringe));

    // 10 s on top of the 2.5 s of any medicine.
    let mut w = plain(7);
    let drops = give(&mut w, "eyedrops");
    let start = w.elapsed_moves();
    assert!(matches!(w.apply(Consume(drops)), Outcome::Consumed(_)));
    assert_eq!(w.elapsed_moves() - start, 1250);
    let kind = data().item_kind("eyedrops").unwrap();
    assert!(told(&w, UseNote::Eyedrops(kind)));

    // A second shot within the first hurts the heart.
    let mut w = plain(7);
    let shots = [
        give(&mut w, "adrenaline_injector"),
        give(&mut w, "adrenaline_injector"),
    ];
    let health = w.needs().unwrap().health;
    assert!(matches!(w.apply(Consume(shots[0])), Outcome::Consumed(_)));
    assert!(!told(&w, UseNote::HeartSpasm));
    assert_eq!(w.needs().unwrap().health, health);
    assert!((115..=120).contains(&effect_left(&w, "adrenaline").unwrap().0));
    assert!(matches!(w.apply(Consume(shots[1])), Outcome::Consumed(_)));
    assert!(told(&w, UseNote::HeartSpasm));
    assert_eq!(w.needs().unwrap().health, health - 20);
    let loaded = load(&plain(7), &state(&w)).unwrap();
    assert_eq!(
        effect_left(&loaded, "adrenaline"),
        effect_left(&w, "adrenaline")
    );
}

/// The RX12 jet injector spends one charge, heals 20 on every part, ends
/// bites, bleeding and poison, and warns when the effects pile up. An empty
/// one is refused.
#[test]
fn the_jet_injector_heals_and_warns() {
    let mut w = plain(9);
    w.injure(crt_core::BodyPart::Torso, 30).unwrap();
    dose(&mut w, "badpoison", 3000);
    let tool = w.place_single_by_id(BESIDE, "rx12_injector").unwrap();
    w.set_initial_charge(tool, 2).unwrap();
    assert!(matches!(
        w.apply(crt_core::Action::Pickup(tool)),
        Outcome::PickedUp(_)
    ));
    let slot = use_slot(&w, tool, "JET_INJECTOR");
    let hp = |w: &World<'_>| w.injuries().unwrap().part(crt_core::BodyPart::Torso).hp;
    let hurt = hp(&w);
    w.use_item(tool, slot).unwrap();
    assert_eq!(hp(&w), hurt + 20);
    let (left, level) = effect_left(&w, "jetinjector").unwrap();
    assert!(
        (1199..=1200).contains(&left) && level == 2,
        "{left} {level}"
    );
    let needs = w.needs().unwrap();
    assert_eq!(needs.stimulant, 10);
    assert_eq!(needs.effect_symptoms.unwrap().painkiller, 20);
    assert!(!told(&w, UseNote::HeartRacing));
    w.use_item(tool, slot).unwrap();
    assert!(told(&w, UseNote::HeartRacing));
    // An effect that is driven out shows for one more second.
    w.apply(Wait);
    assert!(effect_left(&w, "badpoison").is_none());
    let denial = |w: &World<'_>| {
        let row = w.item_uses().into_iter().find(|u| u.item == tool);
        row.unwrap().denial
    };
    assert_eq!(denial(&w), Some(UseDenial::Empty));
}

/// Tainted meat, acid, raw water and seeds ask first, as their use actions do
/// in BN. Agreeing to eat has the consequences of `iuse::poison` and
/// `iuse::blech`, and spurge tea keeps asthma away for a day.
#[test]
fn harmful_food_asks_and_acts() {
    for (id, warning) in [
        ("meat_tainted", MealWarning::Poisonous),
        ("dogbane", MealWarning::Unhealthy),
        ("seed_pumpkin", MealWarning::Plantable),
    ] {
        let mut w = plain(3);
        let food = give(&mut w, id);
        let preview = w.meal_preview(food).unwrap();
        assert!(preview.warnings.contains(&warning), "{id}: {preview:?}");
        assert_eq!(w.apply(Consume(food)), Outcome::MealNeedsConsent, "{id}");
    }

    let mut w = plain(3);
    let meat = give(&mut w, "meat_tainted");
    let eat = crt_core::Action::ConsumeAnyway;
    assert!(matches!(w.apply(eat(meat)), Outcome::Consumed(_)));
    assert!((890..=900).contains(&effect_left(&w, "poison").unwrap().0));
    assert!((10790..=10800).contains(&w.needs().unwrap().sickness_seconds));

    // A saprophage neither asks nor suffers.
    let mut w = setup(Wave::CURRENT, &["EATDEAD"], &[], 3);
    let meat = give(&mut w, "meat_tainted");
    let warnings = w.meal_preview(meat).unwrap().warnings;
    assert!(!warnings.contains(&MealWarning::Poisonous));
    w.apply(eat(meat));
    assert!(effect_left(&w, "poison").is_none());

    let mut w = plain(3);
    let hp = |w: &World<'_>| w.injuries().unwrap().part(crt_core::BodyPart::Torso).hp;
    let before = hp(&w);
    let plant = give(&mut w, "dogbane");
    assert!(matches!(w.apply(eat(plant)), Outcome::Consumed(_)));
    assert!(told(&w, UseNote::AcidBurns));
    assert!((4..=12).contains(&(before - hp(&w))));
    assert!((30..=64).contains(&w.injuries().unwrap().pain()));
    assert!(effect_left(&w, "poison").is_some());

    // A campaign from before keeps the taste that it knows.
    let released = Wave::of_release("0.209.0").unwrap();
    let mut w = setup(released, &[], &[], 3);
    let plant = give(&mut w, "dogbane");
    assert!(matches!(w.apply(Consume(plant)), Outcome::Consumed(_)));
    assert!(effect_left(&w, "poison").is_none());
}

/// What: a worm cure and antibiotics say what they do to the illness. Why: the
/// player heard only that a pill was taken. How: save, add all four parasites
/// and an infected arm to the save, take the medicine and read the lines. A
/// second antibiotic while the first one works adds none.
#[test]
fn a_cure_tells_what_dies() {
    let start = plain(7);
    let mut w = start.clone();
    let cure = give(&mut w, "antiparasitic");
    let pills = [give(&mut w, "antibiotics"), give(&mut w, "antibiotics")];
    let mut sick = state(&w);
    sick["needs"]["parasites"] = json!(true);
    for worm in ["tapeworm", "bloodworms", "brainworms", "paincysts"] {
        sick["needs"]["infestation"][worm] = json!(true);
    }
    let arm = &mut sick["injuries"]["parts"][BodyPart::ArmL as usize];
    arm["infected"] = json!(true);
    arm["wound_seconds"] = json!(1);
    let mut w = load(&start, &sick).unwrap();
    assert!(matches!(w.apply(Consume(cure)), Outcome::Consumed(_)));
    let pain = true;
    for note in [
        UseNote::Tapeworm { pain },
        UseNote::Bloodworms,
        UseNote::Brainworms { pain },
        UseNote::Paincysts { pain },
    ] {
        assert!(told(&w, note), "{note:?}");
    }
    for (pill, first) in pills.into_iter().zip([true, false]) {
        assert!(matches!(w.apply(Consume(pill)), Outcome::Consumed(_)));
        assert_eq!(
            told(&w, UseNote::Antibiotic(crt_core::Medicine::Antibiotic)),
            first
        );
    }
}
