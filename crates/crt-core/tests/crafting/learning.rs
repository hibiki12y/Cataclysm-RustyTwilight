//! Recipes from the parts of a dismantled item and from books in reach, with
//! the chances and the order of BN.
use super::*;
use crt_core::{
    character::CharacterProfile,
    crafting::{ItemWork, Lesson, WorkReport},
    Survivor, Wave,
};
use serde_json::Value;
use std::collections::BTreeSet;

/// A survivor with intelligence 8 on the first of four squares.
fn student(skills: &[(&str, u8)], seed: u64, wave: Wave) -> World<'static> {
    let (data, _) = data();
    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    // The survivor has a square on both sides.
    let mut w = World::new(spec.build(data).unwrap(), pos(1)).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.stats.intelligence = 8;
    for &(id, level) in skills {
        profile.skills.insert(id.into(), level);
    }
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w
}

/// The mutation that adds 7 to intelligence for good.
fn smarten(w: &mut World<'_>) {
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(&["INT_UP_4"]).unwrap();
    w.enable_mutation_progression().unwrap();
}

fn current(skills: &[(&str, u8)], seed: u64) -> World<'static> {
    student(skills, seed, Wave::CURRENT)
}

fn dismantle(w: &mut World<'static>, kind: &str, known: &[&str]) -> WorkReport {
    let id = w.place_single_by_id(pos(2), kind).unwrap();
    let known: BTreeSet<String> = known.iter().map(|id| id.to_string()).collect();
    w.item_work_for(data().1, id, ItemWork::Dismantle, u32::MAX, &known)
        .unwrap()
}

fn resume(original: &World<'static>, w: &World) -> World<'static> {
    let mut new = original.clone();
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}

/// One completed dismantle rolls once for the recipe. A chemistry set has
/// difficulty 0 and asks for cooking 2, so a skill that is met exactly does
/// not count and fabrication decides the surplus. The seeds give draws on
/// both sides of 0.275 and 0.55; a mutation bonus to intelligence does not
/// count, as BN reads int_cur here.
#[test]
fn taking_apart_teaches_with_the_chance_of_bn() {
    for (fabrication, seed, lesson) in [
        (0, 5, Lesson::Learned),
        (0, 1, Lesson::Another),
        (1, 2, Lesson::Learned),
        (1, 1, Lesson::Another),
    ] {
        let mut w = current(&[("fabrication", fabrication), ("cooking", 2)], seed);
        let report = dismantle(&mut w, "chemistry_set", &[]);
        assert_eq!(report.lesson, Some(lesson), "{fabrication} {seed}");
        let learned = report.learned.contains("chemistry_set");
        assert_eq!(learned, lesson == Lesson::Learned);
    }
    for seed in 1..=20 {
        let mut sure = current(&[("fabrication", 3), ("cooking", 2)], seed);
        let report = dismantle(&mut sure, "chemistry_set", &[]);
        assert_eq!(report.lesson, Some(Lesson::Learned));
        let mut never = current(&[], seed);
        let report = dismantle(&mut never, "chemistry_set", &[]);
        assert_eq!(report.lesson, Some(Lesson::Another));
    }
    // With effective intelligence 15 the chance would be 0.31875.
    let mut w = current(&[("cooking", 2)], 42);
    smarten(&mut w);
    let report = dismantle(&mut w, "chemistry_set", &[]);
    assert_eq!(report.lesson, Some(Lesson::Another));
}

/// A known recipe, a lack of skill and an earlier campaign. None of them
/// changes what the parts and the practice give, and the earlier campaign
/// saves no new field.
#[test]
fn a_lesson_changes_only_knowledge_and_needs_the_new_rules() {
    let skills = [("fabrication", 5)];
    let earlier = Wave::of_release("0.209.0").unwrap();
    let mut new = current(&skills, 3);
    let mut old = student(&skills, 3, earlier);
    let start = old.clone();
    let a = dismantle(&mut new, "22_casing_new", &[]);
    let b = dismantle(&mut old, "22_casing_new", &[]);
    assert_eq!((a.lesson, b.lesson), (Some(Lesson::Unskilled), None));
    assert_eq!(
        (&a.recovery, &a.produced, a.practice, a.moves),
        (&b.recovery, &b.produced, b.practice, b.moves)
    );
    let text = String::from_utf8(serde_json::to_vec(&b).unwrap()).unwrap();
    assert!(!text.contains("lesson"), "{text}");
    resume(&start, &old);
    let mut known = current(&[("cooking", 2)], 5);
    let mut unknown = known.clone();
    let a = dismantle(&mut known, "chemistry_set", &["chemistry_set"]);
    let b = dismantle(&mut unknown, "chemistry_set", &[]);
    assert_eq!((a.lesson, b.lesson), (None, Some(Lesson::Learned)));
    assert!(a.learned.is_empty());
    assert_eq!((&a.recovery, &a.produced), (&b.recovery, &b.produced));
}

/// Practise until one more point gives the next level.
fn almost(w: &mut World<'static>, skill: &str) {
    let level = w.skill(skill);
    let mut probe = w.clone();
    let mut points = 0;
    while probe.skill(skill) == level {
        probe.practice(skill, 1, 10);
        points += 1;
    }
    for _ in 1..points {
        w.practice(skill, 1, 10);
    }
    assert_eq!(w.skill(skill), level);
}

/// BN asks for the lesson after the practice of the dismantle. A headlight
/// needs mechanics 1 to teach, so the last point of level 0 changes the
/// answer. A gas filter is learned by level alone at fabrication 2, so there
/// is nothing left to teach once practice reaches it.
#[test]
fn practice_of_the_dismantle_counts_first() {
    let mut fresh = current(&[], 1);
    let report = dismantle(&mut fresh, "car_headlight", &[]);
    assert_eq!(report.lesson, Some(Lesson::Unskilled));
    let mut close = current(&[], 1);
    almost(&mut close, "mechanics");
    let report = dismantle(&mut close, "car_headlight", &[]);
    assert_eq!(report.lesson, Some(Lesson::Another));
    let mut grown = current(&[("fabrication", 1)], 1);
    almost(&mut grown, "fabrication");
    let report = dismantle(&mut grown, "gasfilter_s", &[]);
    assert_eq!((grown.skill("fabrication"), report.lesson), (2, None));
}

/// Save and reload in the middle of the work. The sum of both intervals and
/// the final state are those of one uninterrupted dismantle.
#[test]
fn a_split_dismantle_teaches_the_same() {
    let recipes = data().1;
    let mut whole = current(&[("cooking", 2)], 5);
    let id = whole.place_single_by_id(pos(2), "chemistry_set").unwrap();
    let start = whole.clone();
    let mut split = start.clone();
    let done = whole.item_work(recipes, id, ItemWork::Dismantle).unwrap();
    let first = split
        .item_work_for(recipes, id, ItemWork::Dismantle, 100, &Default::default())
        .unwrap();
    assert_eq!((first.completed, first.lesson), (false, None));
    let mut split = resume(&start, &split);
    let rest = split.item_work(recipes, id, ItemWork::Dismantle).unwrap();
    assert_eq!(done.lesson, Some(Lesson::Learned));
    assert_eq!((rest.lesson, &rest.learned), (done.lesson, &done.learned));
    assert_eq!(first.moves + rest.moves, done.moves);
    assert_eq!(bytes(&split), bytes(&whole));
}

/// Make a casing with the first book on `a` and the second on `b`, then roll
/// for the recipe, which is not known.
fn recall(seed: u64, books: &[(&str, Point)], int_up: bool, batch: u16) -> (String, u8, bool) {
    let recipes = data().1;
    let mut w = current(&[("fabrication", 3)], seed);
    if int_up {
        smarten(&mut w);
    }
    w.seed_combat(if int_up { 89 } else { 13 });
    for &(book, at) in books {
        w.place_single_by_id(at, book).unwrap();
    }
    for (id, n) in [("22_casing", 10), ("oxy_powder", 100)] {
        w.place_item_by_id(pos(2), id, n).unwrap();
    }
    let report = w.craft(recipes, "22_casing_new", batch).unwrap();
    assert!(report.completed && report.outcome.is_none(), "{report:?}");
    let recall = w.recall_recipe(recipes, "22_casing_new").unwrap().unwrap();
    let guide = recall.guide.unwrap();
    (guide.book, guide.level, recall.learned)
}

/// The book level and not the difficulty sets the chance, in the fourth
/// power. Of two levels below the difficulty the book that is visited last
/// counts: by row, then by column. The batch does not matter, and here the
/// intelligence bonus of a mutation does count.
#[test]
fn a_finished_craft_recalls_the_recipe_of_its_book() {
    let (here, next) = (pos(0), pos(2));
    let first = ("manual_pistol", here);
    let second = ("recipe_bullets", here);
    for (seed, learned) in [(3, true), (5, false)] {
        let got = recall(seed, &[first], false, 1);
        assert_eq!(got, ("manual_pistol".into(), 3, learned), "{seed}");
    }
    for (seed, learned) in [(5, true), (4, false)] {
        for batch in [1, 10] {
            let got = recall(seed, &[first, second], false, batch);
            assert_eq!(got, ("recipe_bullets".into(), 2, learned), "{seed}");
        }
    }
    let got = recall(5, &[second, first], false, 1);
    assert_eq!(got, ("manual_pistol".into(), 3, false));
    let got = recall(5, &[("recipe_bullets", next), first], false, 1);
    assert_eq!(got.0, "recipe_bullets");
    assert!(recall(42, &[first], true, 1).2);
    assert!(!recall(42, &[first], false, 1).2);
}

/// Books count on the ground within reach and in the hands of the survivor,
/// and only with a skill at the level of the book. A secondary skill is not
/// asked for. An earlier campaign has no book at all.
#[test]
fn books_offer_recipes_within_reach_and_skill() {
    let recipes = data().1;
    let offered = |w: &World<'_>, id: &str| w.recipe_guide(recipes, id).map(|g| g.level);
    let mut w = current(&[("cooking", 1)], 1);
    assert_eq!(offered(&w, "fried_tripe"), None);
    w.place_single_by_id(pos(3), "cookbook").unwrap();
    assert!(w.books_in_reach(recipes).is_empty());
    let near = w.place_single_by_id(pos(2), "cookbook").unwrap();
    assert_eq!(w.books_in_reach(recipes), ["cookbook"]);
    assert_eq!(offered(&w, "fried_tripe"), Some(1));
    assert_eq!(offered(&w, "liver_onion"), None);
    w.apply(Action::Pickup(near));
    assert!(w.instance(near).unwrap().position.is_none());
    assert_eq!(offered(&w, "fried_tripe"), Some(1));
    let earlier = Wave::of_release("0.209.0").unwrap();
    let mut old = student(&[("cooking", 3)], 1, earlier);
    old.place_single_by_id(pos(2), "cookbook").unwrap();
    assert!(old.books_in_reach(recipes).is_empty());
    assert_eq!(offered(&old, "fried_tripe"), None);
}

/// The data of BN give these rows. The disassembly entry of a battery has its
/// own difficulty, and an explicit uncraft without the field hides the field
/// of the recipe. The fingerprints of earlier games do not see the new data.
#[test]
fn real_data_gives_the_entries_and_levels_of_bn() {
    let recipes = data().1;
    let battery = recipes.disassembly("storage_battery").unwrap();
    assert_eq!(battery.difficulty, 8);
    let needed = BTreeMap::from([("electronics".to_owned(), 3), ("fabrication".to_owned(), 2)]);
    assert_eq!(battery.decomp_learn, needed);
    assert_eq!(recipes.get("motor").unwrap().decomp_learn.len(), 1);
    assert!(recipes
        .disassembly("motor")
        .unwrap()
        .decomp_learn
        .is_empty());
    assert!(!recipes.taught_by_parts("motor"));
    assert!(recipes.taught_by_parts("chemistry_set"));
    let text = serde_json::to_value(recipes.get("chemistry_set").unwrap()).unwrap();
    assert_eq!(text.get("decomp_learn"), None::<&Value>);
    let level = |recipe: &str, book: &str| {
        let required = recipes.chapter(book).map_or(0, |c| c.required);
        recipes.get(recipe).unwrap().book_level(book, required)
    };
    for (recipe, book, expected) in [
        ("liver_onion", "cookbook", Some(2)),
        ("union_suit", "textbook_tailor", Some(3)),
        ("carbon_buckler", "reference_fabrication1", Some(7)),
        ("icecream_from_bags", "mag_cooking", Some(0)),
        ("two_way_radio", "cookbook", None),
    ] {
        assert_eq!(level(recipe, book), expected, "{recipe}");
    }
}
