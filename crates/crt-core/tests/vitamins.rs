//! Vitamins from BN `consumption.cpp`, `character.cpp`, `stomach.cpp` and
//! `vitamin.json`: digestion, use over time, traits, drugs and the effects of
//! deficiency and excess.
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    mods::ModIndex,
    Action::{Consume, ConsumeAnyway, Pickup},
    BnSave, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 2, y: 2 };
const BESIDE: Point = Point { x: 3, y: 2 };
const MINUTE: u32 = 6000;
const DAY: u32 = 1440 * MINUTE;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&root().join("json")).unwrap())
}

fn without_vitamins() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let index = ModIndex::discover(&root().join("mods")).unwrap();
        index
            .resolve_existing(&["bn", "novitamins"])
            .unwrap()
            .load_for_mission()
            .unwrap()
    })
}

fn empty_room(data: &'static Catalog) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", ".....", ".....", "....."],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), HERE).unwrap()
}

fn build(data: &'static Catalog, wave: Wave, traits: &[&str]) -> World<'static> {
    let mut w = empty_room(data);
    w.enable_wave(wave).unwrap();
    w.seed_combat(7);
    let survivor = Survivor::new(data);
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 7)
        .unwrap();
    if !traits.is_empty() {
        w.enable_mutations(traits).unwrap();
    }
    w
}

fn plain() -> World<'static> {
    build(data(), Wave::CURRENT, &[])
}

/// The same world with an empty stomach, so that a meal asks no question.
fn hungry(start: &World<'static>) -> World<'static> {
    let mut value = state(start);
    value["needs"]["stored_kcal"] = json!(5000);
    value["needs"]["hunger"] = json!(12500);
    value["needs"]["thirst"] = json!(600);
    load(start, &value).unwrap()
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(start: &World<'static>, value: &Value) -> anyhow::Result<World<'static>> {
    let mut copy = start.clone();
    copy.restore_snapshot(&serde_json::from_value(value.clone())?, |_| unreachable!())?;
    Ok(copy)
}

/// The same world with these stored levels.
fn with_levels(start: &World<'static>, levels: &[(&str, i32)]) -> World<'static> {
    let mut value = state(start);
    let levels: BTreeMap<_, _> = levels.iter().copied().collect();
    value["vitamins"] = json!({"levels": levels});
    load(start, &value).unwrap()
}

fn stored(w: &World<'_>, table: &str, id: &str) -> i64 {
    state(w)["vitamins"][table][id].as_i64().unwrap_or(0)
}

/// The effects of the vitamins as (id, level).
fn effects(w: &World<'_>) -> Vec<(String, u16)> {
    w.dormant_effects()
        .map(|e| (e.id.to_owned(), e.intensity))
        .collect()
}

fn one(id: &str, level: u16) -> Vec<(String, u16)> {
    vec![(id.to_owned(), level)]
}

fn swallow(w: &mut World<'static>, id: &str) {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    assert!(
        matches!(w.apply(Pickup(item)), Outcome::PickedUp(_)),
        "{id}"
    );
    let mut done = w.apply(Consume(item));
    if done == Outcome::MealNeedsConsent {
        done = w.apply(ConsumeAnyway(item));
    }
    assert!(matches!(done, Outcome::Consumed(_)), "{id}: {done:?}");
}

fn pass(w: &mut World<'static>, moves: u32) {
    w.advance_time(moves).unwrap();
}

/// Food vitamins reach the body through the stomach and leave it one unit in
/// 15 minutes. Eat an orange, compare the stomach and the levels, then wait.
#[test]
fn food_vitamins_digest_and_are_used_up() {
    let mut w = hungry(&plain());
    swallow(&mut w, "orange");
    let eaten = stored(&w, "stomach", "vitC");
    assert!(eaten > 0, "{}", state(&w)["vitamins"]);
    assert_eq!(stored(&w, "levels", "vitC"), 0);
    pass(&mut w, DAY);
    // 96 units are used in a day. Vitamin C cannot pile up above zero.
    assert_eq!(stored(&w, "stomach", "vitC"), 0);
    let level = stored(&w, "levels", "vitC");
    assert!((-96..0).contains(&level), "{level}");
    assert_eq!(stored(&w, "levels", "calcium").signum(), -1);
    // Waiting in one stretch and in short ones gives the same levels.
    let mut a = hungry(&plain());
    let mut b = hungry(&plain());
    swallow(&mut a, "orange");
    swallow(&mut b, "orange");
    pass(&mut a, 200 * MINUTE);
    for _ in 0..200 {
        pass(&mut b, MINUTE);
    }
    assert_eq!(state(&a)["vitamins"], state(&b)["vitamins"]);
}

/// The limits of the records: a loss stops at `min`, and a vitamin with `max`
/// can pile up to it and no further.
#[test]
fn levels_stay_between_the_limits() {
    let mut w = with_levels(
        &plain(),
        &[("calcium", -12000), ("vitB", -5600), ("iron", 3599)],
    );
    pass(&mut w, DAY);
    assert_eq!(stored(&w, "levels", "calcium"), -12000);
    assert_eq!(stored(&w, "levels", "vitB"), -5600);
    assert_eq!(stored(&w, "levels", "iron"), 3599 - 96);
    let mut w = with_levels(&plain(), &[("iron", 3599)]);
    let syringe = w.place_single_by_id(BESIDE, "syringe").unwrap();
    w.apply(Pickup(syringe));
    swallow(&mut w, "inj_iron");
    assert_eq!(stored(&w, "levels", "iron"), 3600);
}

/// Each stage of a deficiency is an effect with that level. It starts, grows
/// and ends as the level crosses the bounds of vitamin.json.
#[test]
fn effects_follow_the_stage_of_a_level() {
    let start = plain();
    assert_eq!(effects(&start), []);
    for (level, expected) in [
        (-2799, vec![]),
        (-2800, one("scurvy", 1)),
        (-3601, one("scurvy", 2)),
        (-4401, one("scurvy", 3)),
    ] {
        assert_eq!(
            effects(&with_levels(&start, &[("vitC", level)])),
            expected,
            "{level}"
        );
    }
    let mut w = with_levels(&start, &[("vitC", -2799)]);
    pass(&mut w, 15 * MINUTE);
    assert_eq!(effects(&w), one("scurvy", 1));
    for _ in 0..3 {
        swallow(&mut w, "vitamins");
    }
    assert_eq!(w.dormant_effects().count(), 0, "{}", state(&w)["vitamins"]);
    let toxin = with_levels(&start, &[("mutant_toxin", 600)]);
    assert_eq!(effects(&toxin), one("toxin_buildup", 2));
}

/// The top stage of the toxin empties the level at once, as BN does before it
/// starts to mutate the body.
#[test]
fn the_top_stage_of_the_toxin_is_used_up() {
    let mut w = with_levels(&plain(), &[("mutant_toxin", 1050)]);
    pass(&mut w, MINUTE);
    assert_eq!(stored(&w, "levels", "mutant_toxin"), 0);
}

/// `vitamin_rates` of a trait adds to the time of one unit. A negative time
/// makes the vitamin. The numbers are those of BN's capture: CARNIVORE turns
/// -1000 of vitamin C into -712 in a day.
#[test]
fn a_trait_changes_the_rate() {
    let start = build(data(), Wave::CURRENT, &["CARNIVORE"]);
    let mut w = with_levels(&start, &[("vitC", -1000), ("calcium", -1000)]);
    pass(&mut w, DAY);
    assert_eq!(stored(&w, "levels", "vitC"), -712);
    assert_eq!(stored(&w, "levels", "calcium"), -1096);
}

/// The vitamins of a serving as BN computes them, with the factors of
/// `vitamins_absorb_multi` for the material of the food.
#[test]
fn food_gives_the_vitamins_of_bn() {
    let meal = |traits: &[&str], food: &str| {
        let mut w = hungry(&build(data(), Wave::CURRENT, traits));
        swallow(&mut w, food);
        ["calcium", "iron", "vitA", "vitB", "vitC"].map(|id| stored(&w, "stomach", id))
    };
    assert_eq!(meal(&[], "orange"), [4, 1, 7, 0, 138]);
    assert_eq!(meal(&[], "meat_cooked"), [2, 69, 0, 778, 16]);
    assert_eq!(meal(&["VEGETARIAN"], "meat_cooked"), [0; 5]);
    assert_eq!(meal(&["VEGETARIAN"], "orange"), meal(&[], "orange"));
}

/// Each `consume_drug` entry with vitamins changes the levels by its data. BN
/// gave the same fixed numbers; the two multivitamins roll between 24 and 48.
/// A vitamin with no excess stops at zero, so start below it.
#[test]
fn drugs_change_the_vitamins_as_in_bn() {
    let below = [
        ("calcium", -1000),
        ("iron", -1000),
        ("vitA", -1000),
        ("vitB", -1000),
        ("vitC", -1000),
    ];
    let taken = |drug: &str| {
        let mut w = with_levels(&plain(), &below);
        if drug.starts_with("inj_") {
            let syringe = w.place_single_by_id(BESIDE, "syringe").unwrap();
            w.apply(Pickup(syringe));
        }
        swallow(&mut w, drug);
        below.map(|(id, level)| stored(&w, "levels", id) - i64::from(level))
    };
    assert_eq!(taken("calcium_tablet"), [75, 0, 0, 0, 0]);
    assert_eq!(taken("bonemeal_tablet"), [24, 0, 0, 0, 0]);
    assert_eq!(taken("flavored_bonemeal_tablet"), [23, 0, 0, 0, 0]);
    assert_eq!(taken("inj_vitb"), [0, 0, 0, 100, 0]);
    assert_eq!(taken("inj_iron"), [0, 100, 0, 0, 0]);
    for drug in ["vitamins", "gummy_vitamins"] {
        let gain = taken(drug);
        assert!(
            gain.iter().all(|n| (24..=48).contains(n)),
            "{drug} {gain:?}"
        );
    }
}

/// BN lets NO_VITAMINS zero the food data and read every real vitamin as zero:
/// no food vitamins and no deficiency, while toxins go on as before.
#[test]
fn no_vitamins_stops_vitamins_but_not_toxins() {
    let start = build(without_vitamins(), Wave::CURRENT, &[]);
    let mut w = with_levels(&start, &[("calcium", -5700), ("mutant_toxin", 600)]);
    assert_eq!(w.vitamin_level("calcium"), 0);
    assert_eq!(effects(&w), one("toxin_buildup", 2));
    w = hungry(&w);
    swallow(&mut w, "orange");
    assert_eq!(stored(&w, "stomach", "vitC"), 0);
    pass(&mut w, DAY);
    // One unit of toxin in 12 minutes.
    assert_eq!(w.vitamin_level("mutant_toxin"), 480);
}

/// A BN save brings `vitamin_levels` and the vitamins in the stomach. The
/// saved effects give way to the ones of the levels.
#[test]
fn an_import_keeps_the_levels() {
    let raw = json!({"turn":432000,"player":{"name":"Vitamins","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"stored_calories":40000,"thirst":0,
        "vitamin_levels":{"calcium":-5700,"vitA":-6000,"iron":0},
        "stomach":{"calories":0,"vitamins":{"vitC":40}},
        "effects":{"hypocalcemia":{"12":{"eff_type":"hypocalcemia","duration":1,"bp":12,"intensity":2,
            "permanent":true}}}}});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut w = empty_room(data());
    w.enable_wave(Wave::CURRENT).unwrap();
    w.import_bn_save(&save).unwrap();
    assert_eq!(stored(&w, "levels", "calcium"), -5700);
    assert_eq!(stored(&w, "stomach", "vitC"), 40);
    assert_eq!(
        effects(&w),
        [("hypocalcemia".into(), 2), ("hypovitA".into(), 3)]
    );
    let loaded = load(&w, &state(&w)).unwrap();
    assert_eq!(effects(&loaded), effects(&w));
}

/// Save while food is in the stomach and play both on: the same levels and the
/// same bytes.
#[test]
fn a_save_in_the_middle_of_digestion_goes_on() {
    let start = plain();
    let mut w = hungry(&start);
    swallow(&mut w, "orange");
    swallow(&mut w, "vitamins");
    pass(&mut w, 7 * MINUTE);
    let mut copy = load(&start, &state(&w)).unwrap();
    assert!(stored(&copy, "stomach", "vitC") > 0);
    pass(&mut w, DAY);
    pass(&mut copy, DAY);
    assert_eq!(state(&w), state(&copy));
}

/// A campaign of an older release has no vitamins: nothing is saved, a meal
/// changes nothing here and a save with vitamins is refused.
#[test]
fn an_older_campaign_has_no_vitamins() {
    let start = build(data(), Wave::of_release("0.209.0").unwrap(), &[]);
    let mut w = hungry(&start);
    swallow(&mut w, "orange");
    pass(&mut w, DAY);
    assert!(state(&w).get("vitamins").is_none());
    assert_eq!(w.dormant_effects().count(), 0);
    let mut edited = state(&w);
    edited["vitamins"] = json!({"levels": {"vitC": -3000}});
    assert!(load(&start, &edited).is_err());
}

/// What: vomiting throws up the vitamins that are not yet digested. Why: BN
/// `Character::vomit` empties the stomach. How: eat, then vomit with the
/// `VOMITOUS` power, and resume.
#[test]
fn vomiting_empties_the_vitamins_of_the_stomach() {
    let mut w = build(data(), Wave::CURRENT, &["VOMITOUS"]);
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    let start = w.clone();
    swallow(&mut w, "blueberries");
    assert!(
        stored(&w, "stomach", "vitC") > 0,
        "{}",
        state(&w)["vitamins"]
    );
    w.use_mutation("VOMITOUS").unwrap();
    assert_eq!(stored(&w, "stomach", "vitC"), 0);
    let copy = load(&start, &state(&w)).unwrap();
    assert_eq!(state(&copy), state(&w));
}

/// What: a bleeding wound costs iron each time it hurts. Why: BN
/// `eff_fun_bleed`. How: wound a leg, wait five minutes beside a survivor who
/// does not bleed, saving in the middle.
#[test]
fn bleeding_costs_iron() {
    let start = hungry(&plain());
    let mut value = state(&start);
    let leg = &mut value["injuries"]["parts"][4];
    leg["bleeding"] = json!(3);
    leg["bleed_seconds"] = json!(600);
    let mut hurt = load(&start, &value).unwrap();
    let mut whole = start.clone();
    pass(&mut whole, 5 * MINUTE);
    pass(&mut hurt, 2 * MINUTE);
    let mut hurt = load(&start, &state(&hurt)).unwrap();
    pass(&mut hurt, 3 * MINUTE);
    assert!(
        stored(&hurt, "levels", "iron") < stored(&whole, "levels", "iron") - 5,
        "{} {}",
        stored(&hurt, "levels", "iron"),
        stored(&whole, "levels", "iron")
    );
}

/// What: BN's message comes when a deficiency starts and when it ends. Why:
/// `update_vitamins` adds and removes the effect. How: wait across the limit
/// of iron, then raise the level with iron pills.
#[test]
fn a_deficiency_is_told_when_it_comes_and_goes() {
    let start = plain();
    let mut w = with_levels(&start, &[("iron", -4799)]);
    pass(&mut w, 30 * MINUTE);
    let told = format!("{:?}", w.dose_notes());
    assert!(told.contains("Vitamin(Tired)"), "{told}");
    let mut w = with_levels(&start, &[("iron", -4801)]);
    let syringe = w.place_single_by_id(BESIDE, "syringe").unwrap();
    w.apply(Pickup(syringe));
    swallow(&mut w, "inj_iron");
    let told = format!("{:?}", w.dose_notes());
    assert!(told.contains("Vitamin(NotAnemic)"), "{told}");
}

/// What: roots in bare soil draw iron and calcium, both for `ROOTS3` and for a
/// wait with `ROOTS2`, matching an unbroken wait across save/resume and staying
/// off before `gates::SM_VITAMINS`. Why: BN `suffer` and `Character::rooted`
/// tick per slice during waits (`src/player_activity.cpp:633-634`). How: wait
/// two hours on soil and on a floor, repeat split at 23 minutes with a reload
/// near the zero cap, and check the closed gate.
#[test]
fn roots_draw_minerals_from_soil() {
    let make = |fill: &str, wave: Wave, traits: &[&str]| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": fill
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.seed_combat(7);
        let survivor = Survivor::new(data());
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_training(&CharacterProfile::valley(survivor, 0))
            .unwrap();
        w.enable_combat().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 7)
            .unwrap();
        w.enable_mutations(traits).unwrap();
        w
    };
    for traits in [&["ROOTS3"][..], &["ROOTS2"]] {
        let base_soil = with_levels(&make("t_dirt", Wave::CURRENT, traits), &[("iron", -2000)]);
        let base_floor = with_levels(&make("t_floor", Wave::CURRENT, traits), &[("iron", -2000)]);
        let mut whole = base_soil.clone();
        let mut floor = base_floor.clone();
        whole.advance_wait(120 * MINUTE).unwrap();
        floor.advance_wait(120 * MINUTE).unwrap();
        assert!(
            stored(&whole, "levels", "iron") > stored(&floor, "levels", "iron"),
            "{traits:?}: soil {}, floor {}",
            stored(&whole, "levels", "iron"),
            stored(&floor, "levels", "iron")
        );

        let mut split = with_levels(&make("t_dirt", Wave::CURRENT, traits), &[("iron", -1)]);
        let mut unbroken = split.clone();
        unbroken.advance_wait(120 * MINUTE).unwrap();
        split.advance_wait(23 * MINUTE).unwrap();
        let mut resumed = load(&base_soil, &state(&split)).unwrap();
        resumed.advance_wait(97 * MINUTE).unwrap();
        assert_eq!(state(&resumed), state(&unbroken), "{traits:?}");
    }
    let mut old = make("t_dirt", Wave::of_release("0.209.0").unwrap(), &["ROOTS3"]);
    old.advance_wait(120 * MINUTE).unwrap();
    assert!(state(&old).get("vitamins").is_none());
}

/// What: `ROOTS3` still draws minerals through `SKINTIGHT` footwraps and
/// `POWERARMOR_COMPATIBLE` socks, while shoes block it, and `0.209.0` leaves
/// `POWERARMOR_COMPATIBLE` extremities out of `extremity_gear`. Why: BN
/// `src/suffer.cpp:1181` uses `is_wearing_shoes`, which ignores `SKINTIGHT`
/// (`src/character.cpp:10703-10729`), and legacy `thermal_hash`/`bile_hash`
/// must remain unchanged. How: compare `footrags`, `socks`, and `sneakers` on
/// `Wave::CURRENT`, and check `socks` and `gloves_liner` on `0.209.0`.
#[test]
fn roots3_allows_socks_and_stops_for_shoes() {
    let run = |wear: &str, seed: u64| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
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
        w.enable_thermoregulation().unwrap();
        w.enable_mutations(&["ROOTS3"]).unwrap();
        let mut w = with_levels(&w, &[("iron", -2000)]);
        let item = w.place_single_by_id(BESIDE, wear).unwrap();
        assert!(matches!(w.apply(Pickup(item)), Outcome::PickedUp(_)));
        if !w.worn_armor_ids().any(|id| id == item) {
            let outcome = w.apply(crt_core::Action::ToggleInstance(item));
            assert!(
                matches!(outcome, Outcome::Worn(_)),
                "{wear} was not worn: {outcome:?}"
            );
        }
        assert!(w.worn_armor_ids().any(|id| id == item), "{wear} not worn");
        w.advance_wait(12 * 60 * MINUTE).unwrap();
        stored(&w, "levels", "iron")
    };
    let (wraps, socks, shoes) = (run("footrags", 0), run("socks", 0), run("sneakers", 0));
    assert!(wraps > shoes, "footrags {wraps}, sneakers {shoes}");
    assert!(socks > shoes, "socks {socks}, sneakers {shoes}");

    // POWERARMOR_COMPATIBLE extremities apply only on current waves and stay
    // absent on 0.209.0 (leaving legacy thermal_hash/bile_hash unchanged).
    let check_wave = |wave| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 0)
            .unwrap();
        w.enable_thermoregulation().unwrap();
        let s = data().item_kind("socks").unwrap();
        let g = data().item_kind("gloves_liner").unwrap();
        (w.armor_stats(s).is_some(), w.armor_stats(g).is_some())
    };
    assert_eq!(check_wave(Wave::CURRENT), (true, true));
    assert_eq!(
        check_wave(Wave::of_release("0.209.0").unwrap()),
        (false, false)
    );
}

/// What: eating a food with saved crafting components sums component vitamins
/// divided by `recipe_charges` (rounding up), ignores components on
/// `NUTRIENT_OVERRIDE` items, survives save/resume mid-digestion, and stays off
/// on older releases. Why: BN `compute_effective_nutrients`
/// (`src/consumption.cpp:345-366`, `src/item.cpp:6310-6322`). How: attach saved
/// `components` and `recipe_charges` to an `orange` and a `salsify_omelette`,
/// eat each, and compare stomach `vitC`.
#[test]
fn component_vitamins_are_summed_divided_and_gated() {
    let berry_vit_c = data()
        .item_kind("blueberries")
        .and_then(|k| data().food_details(k))
        .and_then(|d| d.vitamins.get("vitC").copied())
        .unwrap();
    let omelette_vit_c = data()
        .item_kind("salsify_omelette")
        .and_then(|k| data().food_details(k))
        .and_then(|d| d.vitamins.get("vitC").copied())
        .unwrap();
    assert!(berry_vit_c > 0 && omelette_vit_c > 0);

    let eat_with = |wave: Wave, dish: &str, comps: &[(&str, u32)], charges: u32| {
        let start = build(data(), wave, &[]);
        let mut w = hungry(&start);
        let item = w.place_single_by_id(BESIDE, dish).unwrap();
        w.update_item_state(item, |s| {
            s.components = comps
                .iter()
                .map(|&(id, count)| crt_core::character::ItemComponent {
                    id: id.into(),
                    count,
                })
                .collect();
            s.recipe_charges = charges;
        })
        .unwrap();
        assert!(matches!(w.apply(Pickup(item)), Outcome::PickedUp(_)));
        let mut done = w.apply(Consume(item));
        if done == Outcome::MealNeedsConsent {
            done = w.apply(ConsumeAnyway(item));
        }
        assert!(matches!(done, Outcome::Consumed(_)), "{dish}: {done:?}");
        let copy = load(&start, &state(&w)).unwrap();
        assert_eq!(state(&copy), state(&w));
        stored(&w, "stomach", "vitC")
    };

    let two = i64::from(berry_vit_c) * 2;
    assert_eq!(
        eat_with(Wave::CURRENT, "orange", &[("blueberries", 2)], 2),
        (two + 1) / 2
    );
    assert_eq!(
        eat_with(Wave::CURRENT, "orange", &[("blueberries", 2)], 3),
        (two + 2) / 3
    );
    assert_eq!(
        eat_with(Wave::CURRENT, "salsify_omelette", &[("blueberries", 5)], 0),
        i64::from(omelette_vit_c)
    );
    assert_eq!(
        eat_with(
            Wave::of_release("0.209.0").unwrap(),
            "orange",
            &[("blueberries", 2)],
            2
        ),
        0
    );
}
