//! Taste, diet traits, rotten food and the record of meals, with the numbers
//! of BN consumption.cpp and those that
//! tests/rusty_twilight/sm_diet_test.cpp logged.
use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    Action::{Consume, ConsumeAnyway},
    BnSave, Calendar, Catalog, MapSpec, MealRefusal, MealWarning, Outcome, Point, Survivor, Wave,
    World,
};
use serde_json::{json, Value};

use super::ailments::older;

const HERE: Point = Point { x: 1, y: 0 };
const FRIDGE: Point = Point { x: 0, y: 0 };
const FREEZER: Point = Point { x: 2, y: 0 };
const TABLE: Point = Point { x: 1, y: 1 };
const MINUTE: u32 = 6000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn bare() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":["f.z","..."],"fill_ter":"t_floor",
        "furniture":{"f":"f_glass_fridge_on","z":"f_glass_freezer_on"}}))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

/// A new survivor with these traits and implants, and no temper.
fn setup(wave: Wave, traits: &[&str], bionics: &[&str], power: u64) -> World<'static> {
    let mut w = bare();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    let time = Calendar::new(0, 12, 14).unwrap();
    w.enable_environment(time, 42).unwrap();
    if bionics.contains(&"bio_digestion") {
        w.enable_combat().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
    }
    if !traits.is_empty() {
        w.enable_mutations(traits).unwrap();
    }
    if !bionics.is_empty() {
        w.enable_surgery(bionics, power, 8).unwrap();
    }
    w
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

/// Empty the body, so that no meal is wasted and none bloats. `start` is the
/// fresh world of the game.
fn hungry(start: &World<'static>, w: &World<'static>) -> World<'static> {
    let mut edited = state(w);
    let needs = &mut edited["needs"];
    needs["stored_kcal"] = json!(5000);
    let stomach = needs["stomach_kcal"].as_i64().unwrap();
    needs["hunger"] = json!(12500 - stomach);
    needs["thirst"] = json!(600);
    load(start, &edited).unwrap()
}

/// The start of a game and the survivor who plays it, with an empty stomach.
fn game(traits: &[&str], bionics: &[&str], power: u64) -> (World<'static>, World<'static>) {
    let start = setup(Wave::CURRENT, traits, bionics, power);
    let w = hungry(&start, &start);
    (start, w)
}

fn plain() -> World<'static> {
    game(&[], &[], 0).1
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    w.place_single_by_id(TABLE, id)
        .unwrap_or_else(|e| panic!("{id}: {e:#}"))
}

/// Accept every warning and eat one serving.
fn eat(w: &mut World<'_>, id: u64) {
    let outcome = w.apply(ConsumeAnyway(id));
    assert!(matches!(outcome, Outcome::Consumed(_)), "{outcome:?}");
}

fn meal(w: &mut World<'_>, id: &str) {
    let item = give(w, id);
    eat(w, item);
}

fn taste(w: &mut World<'_>, id: &str) -> (i32, i32) {
    let item = give(w, id);
    let taste = w.meal_preview(item).unwrap().taste;
    (taste.fun, taste.max)
}

/// The points of a mood type, or nothing without an entry.
fn points(w: &World<'_>, kind: &str) -> Option<i32> {
    let mut rows = w.training().unwrap().morale_sources().into_iter();
    rows.find(|s| s.kind == kind).map(|s| s.points)
}

fn level(w: &World<'_>) -> i16 {
    w.training().unwrap().effective_morale()
}

fn warnings(w: &mut World<'_>, id: &str) -> Vec<MealWarning> {
    let item = give(w, id);
    let mut list = w.meal_preview(item).unwrap().warnings;
    list.retain(|&warning| warning != MealWarning::Full);
    list
}

/// `fun_for` of BN for a fresh serving after 0, 1 and 2 meals of the same
/// food. The table has the traits that change the value.
#[test]
fn taste_follows_traits_and_recent_meals() {
    type Row = (
        &'static [&'static str],
        &'static [&'static str],
        &'static str,
        [(i32, i32); 3],
    );
    let rows: [Row; 10] = [
        (&[], &[], "apple", [(3, 9), (1, 3), (0, 0)]),
        (&[], &[], "raspberries", [(4, 12), (2, 6), (0, 0)]),
        (&[], &[], "pizza_meat", [(10, 30), (8, 24), (6, 18)]),
        (&[], &[], "cookies", [(7, 21), (7, 21), (7, 21)]),
        (&[], &[], "meat", [(-10, -60); 3]),
        (&[], &[], "mutant_meat", [(-15, -90); 3]),
        (&["GOURMAND"], &[], "apple", [(4, 27), (1, 9), (0, 0)]),
        (
            &["GOURMAND"],
            &[],
            "pizza_meat",
            [(15, 90), (12, 72), (9, 54)],
        ),
        (&["GOURMAND"], &[], "meat", [(-5, -10); 3]),
        (
            &["THRESH_LUPINE"],
            &[],
            "dogfood",
            [(7, 22), (5, 16), (3, 10)],
        ),
    ];
    for (traits, bionics, food, expected) in rows {
        let mut w = game(traits, bionics, 0).1;
        for (eaten, expected) in expected.into_iter().enumerate() {
            assert_eq!(taste(&mut w, food), expected, "{traits:?} {food} {eaten}");
            meal(&mut w, food);
        }
    }
}

/// The mood entry of repeated meals. A boring meal has a lower limit, so it
/// can lower the entry, as in BN: pizza gives 10, 12, 13, 12, 6 and 6.
#[test]
fn boring_meals_lower_their_mood() {
    let rows = [
        ("pizza_meat", "morale_food_good", [10, 12, 13, 12, 6, 6]),
        ("cookies", "morale_food_good", [7, 9, 11, 13, 14, 15]),
        ("apple", "morale_food_good", [3, 3, 3, 3, 3, 3]),
        ("meat", "morale_food_bad", [-10, -14, -17, -19, -21, -23]),
    ];
    for (food, kind, expected) in rows {
        let mut w = plain();
        for (i, expected) in expected.into_iter().enumerate() {
            meal(&mut w, food);
            assert_eq!(points(&w, kind), Some(expected), "{food} {i}");
        }
    }
    // The old flat mood of a meal is gone: only the entry counts.
    let mut w = plain();
    meal(&mut w, "apple");
    assert_eq!(level(&w), 3);
}

/// A meal counts for two days to the second, and the record survives a save.
#[test]
fn a_meal_is_forgotten_after_two_days() {
    let (start, mut w) = game(&[], &[], 0);
    meal(&mut w, "apple");
    let at = state(&w)["features"]["diet"]["meals"][0]["at"].clone();
    assert_eq!(at, 0);
    let mut w = resume(&start, &w);
    assert_eq!(taste(&mut w, "apple"), (1, 3));
    let mut later = state(&w);
    // Move the meal into the past instead of waiting for two days.
    let elapsed = later["elapsed_moves"].as_u64().unwrap() / 100;
    later["features"]["diet"]["imported"] = json!(0);
    later["features"]["diet"]["meals"][0]["at"] = json!(0);
    assert!(elapsed < 172_800);
    let mut w = load(&start, &later).unwrap();
    w.advance_time((172_799 - elapsed as u32) * 100).unwrap();
    assert_eq!(taste(&mut w, "apple"), (1, 3));
    w.advance_time(100).unwrap();
    assert_eq!(taste(&mut w, "apple"), (3, 9));
}

/// Cold food in a freezer or a fridge adds an entry and lengthens the clock
/// of the meal. A drink that never spoils is cold as well, and food that is
/// meant to be hot is never cold.
#[test]
fn cold_places_add_their_mood() {
    let at = |food: &str, place: Point| {
        let mut w = plain();
        let item = w.place_single_by_id(place, food).unwrap();
        eat(&mut w, item);
        w
    };
    let w = at("icecream", FREEZER);
    assert_eq!(points(&w, "morale_food_very_cold"), Some(5));
    assert_eq!(points(&w, "morale_food_good"), Some(15));
    let w = at("icecream", FRIDGE);
    assert_eq!(points(&w, "morale_food_cold"), Some(5));
    assert_eq!(points(&w, "morale_food_very_cold"), None);
    let mut w = plain();
    meal(&mut w, "icecream");
    assert_eq!(points(&w, "morale_food_cold"), None);
    let w = at("water_clean", FRIDGE);
    assert_eq!(points(&w, "morale_food_cold"), Some(5));
    let w = at("sake", FRIDGE);
    assert_eq!(points(&w, "morale_food_cold"), None);
}

/// The clock of the cold entry: 14 hours from a freezer, fading from 7.
#[test]
fn a_frozen_treat_lasts_two_hours_longer() {
    let mut w = plain();
    let item = w.place_single_by_id(FREEZER, "icecream").unwrap();
    eat(&mut w, item);
    w.advance_time(7 * 60 * MINUTE).unwrap();
    assert_eq!(points(&w, "morale_food_very_cold"), Some(5));
    w.advance_time(7 * 60 * MINUTE - 10 * MINUTE).unwrap();
    assert!(points(&w, "morale_food_very_cold").is_some());
    w.advance_time(20 * MINUTE).unwrap();
    assert_eq!(points(&w, "morale_food_very_cold"), None);
}

/// The taste blocker pays one kilojoule for each point of a bad taste and
/// needs more than that in its bank.
#[test]
fn the_taste_blocker_needs_more_than_it_pays() {
    for (power, left, mood) in [(10_000, 10_000, Some(-10)), (10_001, 1, None)] {
        let mut w = game(&[], &["bio_power_storage", "bio_taste_blocker"], power).1;
        w.set_bionic("bio_taste_blocker", true).unwrap();
        let left_before = w.bionic_power_j();
        meal(&mut w, "meat");
        assert_eq!(w.bionic_power_j(), left.min(left_before), "{power}");
        assert_eq!(points(&w, "morale_food_bad"), mood, "{power}");
    }
}

/// VEGETARIAN warns about meat and then adds -75. The first answer of
/// `Consume` costs nothing and changes nothing.
#[test]
fn an_allergy_warns_and_then_punishes() {
    let (start, mut w) = game(&["VEGETARIAN"], &[], 0);
    assert_eq!(warnings(&mut w, "meat_cooked"), [MealWarning::Allergy]);
    let item = give(&mut w, "meat_cooked");
    let before = state(&w);
    assert_eq!(w.apply(Consume(item)), Outcome::MealNeedsConsent);
    assert_eq!(state(&w), before);
    eat(&mut w, item);
    assert_eq!(points(&w, "morale_vegetarian"), Some(-75));
    let mut w = resume(&start, &w);
    meal(&mut w, "meat_cooked");
    assert_eq!(points(&w, "morale_vegetarian"), Some(-106));
}

/// Each allergy goes by its own vitamin, and only the first one counts.
#[test]
fn each_allergy_goes_by_its_vitamin() {
    for (traits, food, kind) in [
        ("MEATARIAN", "broccoli", "morale_meatarian"),
        ("LACTOSE", "milk", "morale_lactose"),
        ("ANTIFRUIT", "apple", "morale_antifruit"),
        ("ANTIJUNK", "cookies", "morale_antijunk"),
        ("ANTIWHEAT", "cookies", "morale_antiwheat"),
        ("ANTINUT", "peanutbutter", "morale_antinut"),
        // Meat by its vitamin, though the material is not meat.
        ("VEGETARIAN", "broth_bone", "morale_vegetarian"),
    ] {
        let mut w = game(&[traits], &[], 0).1;
        meal(&mut w, food);
        assert_eq!(points(&w, kind), Some(-75), "{traits} {food}");
    }
    // A clam is meat by its material and has no meat vitamin. Eggs and milk
    // are no meat.
    for food in ["clam", "milk"] {
        let mut w = game(&["VEGETARIAN"], &[], 0).1;
        meal(&mut w, food);
        assert_eq!(points(&w, "morale_vegetarian"), None, "{food}");
    }
    let mut w = game(&["VEGETARIAN", "ANTIWHEAT"], &[], 0).1;
    meal(&mut w, "pizza_meat");
    assert_eq!(points(&w, "morale_vegetarian"), Some(-75));
    assert_eq!(points(&w, "morale_antiwheat"), None);
}

/// The bans of diet traits go by allergen vitamins. A refusal spends no time
/// and no food.
#[test]
fn diet_traits_refuse_by_vitamins() {
    for (traits, food, refusal) in [
        ("CARNIVORE", "apple", MealRefusal::Carnivore),
        ("CARNIVORE", "cookies", MealRefusal::Carnivore),
        ("HERBIVORE", "meat_cooked", MealRefusal::Herbivore),
        ("RUMINANT", "meat_cooked", MealRefusal::Herbivore),
        ("PROBOSCIS", "peanutbutter", MealRefusal::Proboscis),
        ("M_DEPENDENT", "apple", MealRefusal::Mycus),
    ] {
        let mut w = game(&[traits], &[], 0).1;
        let item = give(&mut w, food);
        let before = state(&w);
        let refused = Outcome::MealRefused(refusal);
        assert_eq!(w.consume_preview(item), refused, "{traits} {food}");
        assert_eq!(w.apply(Consume(item)), refused);
        assert_eq!(w.apply(ConsumeAnyway(item)), refused);
        assert_eq!(state(&w), before);
    }
    for (traits, food) in [
        ("HERBIVORE", "milk"),
        ("CARNIVORE", "pizza_meat"),
        ("PROBOSCIS", "cola"),
    ] {
        let mut w = game(&[traits], &[], 0).1;
        meal(&mut w, food);
    }
    // Pizza keeps half of its energy, and junk drink is no good either.
    let mut w = game(&["CARNIVORE"], &[], 0).1;
    let pizza = give(&mut w, "pizza_meat");
    assert_eq!(w.meal_preview(pizza).unwrap().kcal, 283);
    assert_eq!(warnings(&mut w, "cola"), [MealWarning::Allergy]);
    meal(&mut w, "cola");
    assert_eq!(points(&w, "morale_no_digest"), Some(-25));
    // Sugar and flour are not food as they are.
    let mut w = plain();
    let sugar = give(&mut w, "sugar");
    assert_eq!(
        w.consume_preview(sugar),
        Outcome::MealRefused(MealRefusal::WrongForm)
    );
}

/// PROJUNK and PROJUNK2 add their own entry to junk food.
#[test]
fn junk_food_cheers_its_friends() {
    for (traits, mood) in [("PROJUNK", 5), ("PROJUNK2", 10)] {
        let mut w = game(&[traits], &[], 0).1;
        meal(&mut w, "cookies");
        assert_eq!(points(&w, "morale_sweettooth"), Some(mood));
        assert_eq!(points(&w, "morale_food_good"), Some(7));
    }
}

/// Human flesh: the trait CANNIBAL likes it, the flag CANNIBAL of the two
/// other traits only takes the warning away, everyone else loses 60.
#[test]
fn human_flesh_goes_by_the_traits() {
    for (traits, warned, first, second) in [
        (&[][..], true, Some(-60), Some(-84)),
        (&["CANNIBAL"], false, Some(20), Some(28)),
        (&["PSYCHOPATH"], false, None, None),
        (&["SAPIOVORE"], false, None, None),
        (&["CANNIBAL", "PSYCHOPATH"], false, Some(20), Some(28)),
    ] {
        let mut w = game(traits, &[], 0).1;
        let listed = warnings(&mut w, "human_cooked");
        assert_eq!(
            listed.contains(&MealWarning::HumanFlesh),
            warned,
            "{traits:?}"
        );
        meal(&mut w, "human_cooked");
        assert_eq!(points(&w, "morale_cannibal"), first, "{traits:?}");
        meal(&mut w, "human_cooked");
        assert_eq!(points(&w, "morale_cannibal"), second, "{traits:?}");
    }
    let mut w = game(&["VEGETARIAN"], &[], 0).1;
    assert_eq!(
        warnings(&mut w, "human_cooked"),
        [MealWarning::HumanFlesh, MealWarning::Allergy]
    );
    meal(&mut w, "human_cooked");
    assert_eq!(points(&w, "morale_cannibal"), Some(-60));
    assert_eq!(points(&w, "morale_vegetarian"), Some(-75));
}

/// Wait until the item is `rot` shelf lives old. The body is emptied on the
/// way, so that nobody dies of thirst or hunger while the food turns.
fn aged(start: &World<'static>, w: &World<'static>, item: u64, rot: f64) -> World<'static> {
    let food = w.food(item).unwrap();
    let age = (food.stats.spoils_seconds as f64 * rot).round() as u64;
    let mut w = w.clone();
    while w.food(item).unwrap().age_seconds < age {
        let left = age - w.food(item).unwrap().age_seconds;
        w = hungry(start, &w);
        w.advance_time(u32::try_from(left.min(20 * 3600)).unwrap() * 100)
            .unwrap();
    }
    assert_eq!(w.food(item).unwrap().age_seconds, age);
    hungry(start, &w)
}

fn rotten(
    traits: &[&str],
    bionics: &[&str],
    food: &str,
    rot: f64,
) -> (World<'static>, World<'static>, u64) {
    let (start, mut w) = game(traits, bionics, 0);
    let item = give(&mut w, food);
    let w = aged(&start, &w, item, rot);
    (start, w, item)
}

/// BN logged for a rotten apple: taste -10 of -60, mood -10, health -9 with
/// the healthy value of the apple, and poisoning. The survivor must confirm.
#[test]
fn rotten_food_is_eaten_after_a_warning_with_its_price() {
    let (start, mut w, item) = rotten(&[], &[], "apple", 1.5);
    let preview = w.meal_preview(item).unwrap();
    assert_eq!(preview.warnings, [MealWarning::Rotten]);
    assert_eq!((preview.taste.fun, preview.taste.max), (-10, -60));
    assert_eq!((preview.kcal, preview.health), (47, -10));
    assert_eq!(preview.poison_seconds, Some([360, 2160]));
    let shown = w.after_consuming(item).unwrap();
    let before = w.needs().unwrap().clone();
    assert_eq!(w.apply(Consume(item)), Outcome::MealNeedsConsent);
    eat(&mut w, item);
    let needs = w.needs().unwrap();
    // The apple itself is healthy by 1. Rot lowers only the target.
    assert_eq!(needs.health, before.health + 1);
    assert_eq!(shown.health, needs.health);
    let target = |needs: &crt_core::Needs| needs.effect_symptoms.as_ref().unwrap().health_target;
    assert_eq!(target(needs), target(&before) - 10);
    assert_eq!(target(&shown), target(needs));
    assert_eq!(needs.stomach_kcal, before.stomach_kcal + 47);
    assert!((360..=2160).contains(&needs.sickness_seconds));
    assert_eq!(points(&w, "morale_food_bad"), Some(-10));
    let health = needs.health;
    let mut w = resume(&start, &w);
    w.advance_time(30 * MINUTE).unwrap();
    // Health follows the target slowly instead of falling with the meal.
    assert!(w.needs().unwrap().health >= health - 1);
    resume(&start, &w);
}

/// The health of a rotten meal by its energy and its age, and the longest
/// poisoning of the halved energy.
#[test]
fn rot_takes_more_the_older_the_food_is() {
    for (food, rot, health, poison) in [
        ("apple", 1.001, -1, 2160),
        ("apple", 1.25, -5, 2160),
        ("apple", 3.0, -10, 2160),
        ("meat_cooked", 1.5, -46, 8640),
        ("meat", 1.25, -23, 6480),
    ] {
        let (_, w, item) = rotten(&[], &[], food, rot);
        let preview = w.meal_preview(item).unwrap();
        assert_eq!(preview.health, health, "{food} {rot}");
        assert_eq!(preview.poison_seconds, Some([360, poison]), "{food}");
    }
}

/// SAPROPHAGE keeps all energy and likes rot, but BN punishes its fresh food.
/// SAPROVORE only loses half of the energy, and bio_digestion eats rot without
/// harm but does not like it.
#[test]
fn rot_eaters_keep_their_health() {
    let (_, mut w, item) = rotten(&["SAPROPHAGE"], &[], "apple", 1.5);
    let preview = w.meal_preview(item).unwrap();
    // BN's "not rotten enough" warning comes for rotten food.
    assert_eq!(preview.warnings, [MealWarning::NotRotten]);
    assert_eq!(
        (preview.kcal, preview.health, preview.poison_seconds),
        (95, 0, None)
    );
    eat(&mut w, item);
    assert_eq!(w.needs().unwrap().sickness_seconds, 0);
    assert_eq!(points(&w, "morale_food_good"), Some(3));
    assert_eq!(points(&w, "morale_no_digest"), None);
    meal(&mut w, "meat_cooked");
    assert_eq!(points(&w, "morale_no_digest"), Some(-75));
    let mut w = game(&["SAPROPHAGE"], &[], 0).1;
    meal(&mut w, "milk");
    assert_eq!(points(&w, "morale_no_digest"), None);

    let (_, mut w, item) = rotten(&["SAPROVORE"], &[], "apple", 1.5);
    let preview = w.meal_preview(item).unwrap();
    assert_eq!(
        (preview.kcal, preview.health, preview.warnings.len()),
        (47, 0, 0)
    );
    eat(&mut w, item);
    assert_eq!(points(&w, "morale_food_good"), Some(3));

    let (_, w, item) = rotten(&[], &["bio_digestion"], "apple", 1.5);
    let preview = w.meal_preview(item).unwrap();
    assert_eq!(
        (preview.kcal, preview.health, preview.poison_seconds),
        (71, 0, None)
    );
    assert_eq!((preview.taste.fun, preview.warnings.len()), (-10, 0));

    let (_, w, item) = rotten(&["POISRESIST"], &[], "apple", 1.5);
    let preview = w.meal_preview(item).unwrap();
    assert_eq!(preview.warnings, [MealWarning::Rotten]);
    assert_eq!((preview.health, preview.poison_seconds), (-10, None));
}

/// Mouth traits change the time of a meal, medicine keeps 250 moves.
#[test]
fn mouths_change_the_time_of_a_meal() {
    for (traits, moves) in [
        (&[][..], 250_u32),
        (&["SHARKTEETH"], 83),
        (&["GOURMAND"], 150),
        (&["SABER_TEETH"], 500),
    ] {
        // Medicine is taken only with disease progression.
        let mut start = setup(Wave::CURRENT, traits, &[], 0);
        start.enable_combat().unwrap();
        start.enable_disease_progression().unwrap();
        let mut w = hungry(&start, &start);
        let apple = give(&mut w, "apple");
        let medicine = give(&mut w, "antibiotics");
        assert_eq!(
            w.consume_cost(apple),
            Some(w.elapsed_cost(moves)),
            "{traits:?}"
        );
        let before = w.elapsed_moves();
        eat(&mut w, apple);
        assert_eq!(w.elapsed_moves() - before, u64::from(w.elapsed_cost(moves)));
        assert_eq!(w.consume_cost(medicine), Some(w.elapsed_cost(250)));
    }
}

/// The diet rules draw no random number for a sound meal.
#[test]
fn a_sound_meal_draws_nothing() {
    let mut w = plain();
    let apple = give(&mut w, "apple");
    let rolls = state(&w)["needs"]["rolls"].clone();
    eat(&mut w, apple);
    assert_eq!(state(&w)["needs"]["rolls"], rolls);
}

/// A save must not bring a record that play cannot make.
#[test]
fn a_changed_record_is_refused() {
    let (start, mut w) = game(&[], &[], 0);
    meal(&mut w, "apple");
    meal(&mut w, "apple");
    let good = state(&w);
    resume(&start, &w);
    for (path, value) in [
        ("/features/diet/meals/1/at", json!(999_999)),
        ("/features/diet/meals/0/at", json!(100_000)),
        ("/features/diet/meals/1/at", json!(-1)),
        // Both times are in the past, in the wrong order.
        ("/features/diet/meals/0/at", json!(15)),
        ("/features/diet/meals/0/item", json!("no_such_food")),
        ("/features/diet/meals", json!([])),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(load(&start, &bad).is_err(), "{path}");
    }
    let mut bad = good.clone();
    for imported in [1, 3] {
        bad["features"]["diet"]["imported"] = json!(imported);
        assert!(load(&start, &bad).is_err(), "{imported}");
    }
}

/// A campaign of the release before keeps its rules: rotten food is refused,
/// an apple moves the mood by 2 and no record is saved.
#[test]
fn an_earlier_campaign_eats_as_before() {
    let old = Wave::of_release("0.209.0").unwrap();
    let start = setup(old, &[], &[], 0);
    let mut w = hungry(&start, &start);
    let apple = give(&mut w, "apple");
    assert_eq!(w.meal_preview(apple), None);
    let level_before = level(&w);
    assert!(matches!(w.apply(Consume(apple)), Outcome::Consumed(_)));
    assert_eq!(level(&w), level_before + 2);
    assert!(state(&w)["features"]["diet"].is_null());
    let item = give(&mut w, "apple");
    let w = aged(&start, &w, item, 1.5);
    assert_eq!(w.consume_preview(item), Outcome::Spoiled);
    resume(&start, &w);
}

fn player(history: Value) -> Value {
    json!({"turn":432_000,"player":{
        "name":"Diet","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],"consumption_history":history
    }})
}

fn parse(raw: &Value) -> anyhow::Result<BnSave> {
    BnSave::parse(&format!("# version 30\n{raw}"), data())
}

fn row(item: &str, time: i64) -> Value {
    json!({"time":time,"type_id":item,"component_hash":6_142_509_188_972_423_790_u64})
}

fn imported(save: &BnSave) -> World<'static> {
    let mut w = bare();
    w.import_bn_save(save).unwrap();
    w
}

/// The record of the BN capture: two apples of 2 days ago and a little more,
/// three pizzas, two apples and two cookies. BN tasted apple 0 and pizza 4.
#[test]
fn an_imported_record_makes_food_boring() {
    let now = 432_000;
    let hour = 3600;
    let mut rows = vec![row("apple", now - 47 * hour), row("apple", now - 49 * hour)];
    rows.extend((0..3).map(|_| row("pizza_meat", now)));
    rows.extend([row("apple", now), row("apple", now)]);
    rows.extend([row("cookies", now), row("cookies", now)]);
    let start = imported(&parse(&player(json!(rows))).unwrap());
    let mut w = start.clone();
    assert_eq!(taste(&mut w, "apple"), (0, 0));
    assert_eq!(taste(&mut w, "pizza_meat"), (4, 12));
    assert_eq!(taste(&mut w, "cookies"), (7, 21));
    let w = resume(&start, &w);
    let mut w = hungry(&start, &w);
    meal(&mut w, "pizza_meat");
    let w = resume(&start, &w);
    // The first meal dropped nothing that was recent: an edit that drops
    // recent imported meals is refused.
    let mut bad = state(&w);
    let diet = &mut bad["features"]["diet"];
    let imported = diet["imported"].as_u64().unwrap();
    diet["meals"].as_array_mut().unwrap().remove(0);
    diet["imported"] = json!(imported - 1);
    assert!(load(&start, &bad).is_err());
}

/// A stored import is JSON that a hand can change. A record that no BN save
/// gives is refused before it enters a world.
#[test]
fn a_changed_import_is_refused() {
    let save = parse(&player(json!([
        row("apple", 431_000),
        row("apple", 431_500)
    ])))
    .unwrap();
    imported(&save);
    let good = serde_json::to_value(&save).unwrap();
    for (path, value) in [
        ("/actors/meals/meals", json!([])),
        ("/actors/meals/meals/0/item", json!("no_such_food")),
        ("/actors/meals/meals/0/at", json!(i64::MIN)),
        ("/actors/meals/imported", json!(1)),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let bad: BnSave = serde_json::from_value(bad).unwrap();
        assert!(bare().import_bn_save(&bad).is_err(), "{path}");
    }
    // BN reads the time of a meal into an int.
    assert!(parse(&player(json!([row("apple", 3_000_000_000)]))).is_err());
}

/// Every record that BN can write loads. A broken one is refused.
#[test]
fn a_bn_record_loads_with_its_oddities() {
    let save = parse(&player(json!([
        row("apple", -10),
        row("apple", 10_000_000),
        {"type_id":"apple"},
        {"time":5},
        row("no_such_food", 1),
        {"time":1,"type_id":"antibiotics"}
    ])))
    .unwrap();
    let warned = save.warnings().iter().filter(|w| w.contains("Meals"));
    assert_eq!(warned.count(), 1);
    imported(&save);
    for empty in [json!(null), json!([])] {
        let save = parse(&player(empty)).unwrap();
        assert!(state(&imported(&save))["features"]["diet"].is_null());
    }
    for bad in [
        json!({}),
        json!([1]),
        json!([{"time":"x","type_id":"apple"}]),
    ] {
        assert!(parse(&player(bad.clone())).is_err(), "{bad}");
    }
}

/// An import of the release before has no record and gets none.
#[test]
fn an_earlier_import_has_no_record() {
    let save = parse(&player(json!([]))).unwrap();
    let mut old = serde_json::to_value(&save).unwrap();
    older::rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut w = imported(&old);
    let apple = give(&mut w, "apple");
    assert_eq!(w.meal_preview(apple), None);
}

/// BN removes the inedible materials of healthy food without vitamins of its
/// own, so powders and spices can be eaten. Sugar has vitamins and cannot.
#[test]
fn powders_without_own_vitamins_are_food() {
    let mut w = plain();
    for food in ["protein_powder", "salt", "pepper", "coffee_raw", "yeast"] {
        let item = give(&mut w, food);
        assert_eq!(w.meal_preview(item).unwrap().refusal, None, "{food}");
    }
    let flour = give(&mut w, "flour");
    assert_eq!(
        w.meal_preview(flour).unwrap().refusal,
        Some(MealRefusal::WrongForm)
    );
}

/// Food for animals is INEDIBLE. BN lets the one who crossed the threshold of
/// that animal eat it.
#[test]
fn cattle_eat_their_fodder() {
    let mut w = plain();
    let item = give(&mut w, "cattlefodder");
    assert_eq!(w.consume_preview(item), Outcome::NotFood);
    let mut w = game(&["THRESH_CATTLE"], &[], 0).1;
    meal(&mut w, "cattlefodder");
}

/// The root cellar chills food like a fridge. BN asks only the place, so it
/// works without weather too.
#[test]
fn a_root_cellar_chills_with_and_without_weather() {
    for weather in [true, false] {
        let spec: MapSpec = serde_json::from_value(json!({"rows":["...",".c."],
            "fill_ter":"t_floor","terrain":{"c":"t_rootcellar"}}))
        .unwrap();
        let mut start = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        start.set_manual_pickup(true);
        start.enable_wave(Wave::CURRENT).unwrap();
        let survivor = Survivor::new(data());
        start.set_survivor(survivor).unwrap();
        start.enable_injuries().unwrap();
        start.enable_needs().unwrap();
        start
            .enable_training(&CharacterProfile::valley(survivor, 0))
            .unwrap();
        if weather {
            let time = Calendar::new(0, 12, 14).unwrap();
            start.enable_environment(time, 42).unwrap();
        }
        let mut w = hungry(&start, &start);
        meal(&mut w, "icecream");
        assert_eq!(points(&w, "morale_food_cold"), Some(5), "{weather}");
    }
}

/// A small catalog with a trait that may only eat flesh, and food to try it.
fn picky(limit: Value) -> Catalog {
    let food = |id: &str, material: &str| {
        json!({"type":"COMESTIBLE","id":id,"name":id,"comestible_type":"FOOD",
            "material":[material],"weight":"100 g","volume":"250 ml","calories":100,
            "healthy":-1})
    };
    let rows = json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
            "flags":"TRANSPARENT"},
        {"type":"mutation","id":"PICKY","name":"Picky","points":0,"description":".",
            "can_only_eat":limit},
        food("man", "hflesh"),
        food("sweet", "junk"),
    ]);
    Catalog::from_json(&rows.to_string()).unwrap()
}

fn picky_game(data: &Catalog, wave: Wave) -> anyhow::Result<World<'_>> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
    let mut w = World::new(spec.build(data)?, HERE)?;
    w.set_manual_pickup(true);
    w.enable_wave(wave)?;
    w.set_survivor(Survivor::new(data))?;
    w.enable_injuries()?;
    w.enable_needs()?;
    Ok(w)
}

/// `can_only_eat` goes by the finalized materials, where human flesh is
/// flesh. A malformed list must not become no limit in a new game.
#[test]
fn a_picky_trait_limits_the_materials() {
    let data = picky(json!(["flesh"]));
    let mut w = picky_game(&data, Wave::CURRENT).unwrap();
    w.enable_mutations(&["PICKY"]).unwrap();
    for (food, refusal) in [("man", None), ("sweet", Some(MealRefusal::OnlySome))] {
        let item = w.place_single_by_id(Point { x: 2, y: 0 }, food).unwrap();
        assert_eq!(w.meal_preview(item).unwrap().refusal, refusal, "{food}");
    }
    let broken = picky(json!(5));
    assert!(picky_game(&broken, Wave::CURRENT).is_err());
    picky_game(&broken, Wave::of_release("0.209.0").unwrap()).unwrap();
}

/// The preview says when recent meals took away a good taste, so that the
/// client can tell it from a food that never had one.
#[test]
fn a_boring_meal_is_told_from_a_tasteless_one() {
    for (food, boring) in [("apple", true), ("salt", false)] {
        let mut w = plain();
        meal(&mut w, food);
        meal(&mut w, food);
        let item = give(&mut w, food);
        assert_eq!(w.meal_preview(item).unwrap().boring, boring, "{food}");
    }
}

/// Play adds rows to an imported record, so the longest import that is
/// accepted still loads after the next meal.
#[test]
fn a_full_imported_record_loads_after_a_meal() {
    let rows = vec![row("apple", 432_000); 100_000];
    let start = imported(&parse(&player(json!(rows))).unwrap());
    let mut w = hungry(&start, &start);
    meal(&mut w, "apple");
    resume(&start, &w);
}

/// What: NO_THIRST and M_DEPENDENT reset thirst to 0 on every 5-minute tick
/// in new waves while older waves keep rising. Why: BN update_stomach
/// (`src/character.cpp:5938-5940`) runs `if (mycus || mouse) set_thirst(0);`
/// because neither mutation defines `thirst_modifier`. How: advance 5 hours
/// for each mutation on `Wave::CURRENT` and `0.209.0`.
#[test]
fn no_thirst_and_mycus_feeder_reset_thirst_to_zero() {
    let old = Wave::of_release("0.209.0").unwrap();
    for id in ["NO_THIRST", "M_DEPENDENT"] {
        let mut legacy = setup(old, &[id], &[], 0);
        legacy.advance_time(5 * 60 * MINUTE).unwrap();
        assert_eq!(legacy.needs().unwrap().thirst, 60, "{id} legacy");

        let mut current = setup(Wave::CURRENT, &[id], &[], 0);
        current.advance_time(5 * 60 * MINUTE).unwrap();
        assert_eq!(current.needs().unwrap().thirst, 0, "{id} current");
    }
}
