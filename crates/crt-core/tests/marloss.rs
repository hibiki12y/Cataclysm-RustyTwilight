//! Marloss berries, seeds and gelatin, mycus fruit, datura, honeycomb and the
//! harvest of marloss plants, with the numbers of BN iuse.cpp and iexamine.cpp.
use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Answer, Order, Target, WorkEnd, Worker},
    Action, Calendar, Catalog, MapSpec, MealRefusal, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 4, y: 4 };
const PLANT: Point = Point { x: 5, y: 4 };
const PANTRY: Point = Point { x: 3, y: 4 };
const COLORS: [(&str, &str); 3] = [
    ("MARLOSS", "marloss_berry"),
    ("MARLOSS_BLUE", "marloss_seed"),
    ("MARLOSS_YELLOW", "marloss_gel"),
];

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A new survivor in the middle of a floor with `plant` to the east.
fn setup(wave: Wave, traits: &[&str], plant: &str) -> World<'static> {
    setup_on("t_floor", wave, traits, plant)
}

fn setup_on(fill: &str, wave: Wave, traits: &[&str], plant: &str) -> World<'static> {
    let mut rows = vec![".........".to_owned(); 9];
    rows[4] = ".....P...".into();
    let spec: MapSpec = serde_json::from_value(json!({"rows": rows, "fill_ter": fill,
        "terrain": {"P": if plant.starts_with("t_") { plant } else { fill }},
        "furniture": {"P": if plant.starts_with("f_") { plant } else { "f_null" }}}))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    let time = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(time).unwrap();
    w.enable_environment(time, 42).unwrap();
    w.enable_settlement(time).unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_mutation_progression().unwrap();
    w
}

fn game(traits: &[&str]) -> (World<'static>, World<'static>) {
    let start = setup(Wave::CURRENT, traits, "t_floor");
    (start.clone(), start)
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut copy = start.clone();
    copy.restore_snapshot(
        &serde_json::from_value(state(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

/// The same game after the last meal went down: no bloating.
fn settled(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut edited = state(w);
    edited["needs"]["bloated_seconds"] = json!(0);
    let mut copy = start.clone();
    copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .unwrap();
    copy
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    w.place_single_by_id(PANTRY, id)
        .unwrap_or_else(|e| panic!("{id}: {e:#}"))
}

fn eat(w: &mut World<'_>, id: &str) -> Outcome {
    let item = give(w, id);
    w.apply(Action::ConsumeAnyway(item))
}

fn ate(w: &mut World<'_>, id: &str) {
    let outcome = eat(w, id);
    assert!(matches!(outcome, Outcome::Consumed(_)), "{id}: {outcome:?}");
}

fn notes(w: &World<'_>) -> String {
    format!("{:?}", w.dose_notes())
}

/// Eat one serving in copies of `w`, each with other luck, until `wanted`.
fn lucky(w: &World<'static>, id: &str, wanted: impl Fn(&World<'static>) -> bool) -> World<'static> {
    let mut base = w.clone();
    for _ in 0..400 {
        let mut copy = base.clone();
        ate(&mut copy, id);
        if wanted(&copy) {
            return copy;
        }
        // Another item number is another roll.
        give(&mut base, "rock");
    }
    panic!("no luck with {id}");
}

fn addicted(w: &World<'_>, kind: &str) -> bool {
    w.addictions().is_some_and(|a| a.contains_key(kind))
}

fn ground<'a>(w: &'a World<'_>, at: Point) -> &'a str {
    &w.map().at(at).unwrap().terrain.id
}

fn lying(w: &World<'_>, id: &str) -> u32 {
    w.instances()
        .filter(|i| i.position == Some(HERE) && w.item_id(i.kind) == id)
        .map(|i| u32::from(i.count))
        .sum()
}

/// What: every marloss food can give its own color, with a craving for the
/// other two. Why: the colors are the way to the threshold. How: eat each food
/// until the warmth comes, then save and resume.
#[test]
fn each_marloss_food_gives_its_color() {
    let (start, w) = game(&[]);
    for (color, food) in COLORS {
        let after = lucky(&w, food, |w| w.has_mutation(color));
        assert!(notes(&after).contains("Warmth"), "{}", notes(&after));
        let others = COLORS.iter().filter(|c| c.0 != color);
        assert!(others.clone().all(|c| !after.has_mutation(c.0)));
        resume(&start, &after);
    }
}

/// What: the other draws of BN's twelve. Why: the result of an unknown color is
/// random. How: collect the notes of many first meals.
#[test]
fn a_first_meal_has_random_results() {
    let (start, w) = game(&[]);
    for note in ["Strange", "Better", "Filling", "Vomit", "Warmth"] {
        let after = lucky(&w, "marloss_berry", |w| notes(w).contains(note));
        resume(&start, &after);
    }
    let full = lucky(&w, "marloss_berry", |w| notes(w).contains("Filling"));
    let needs = full.needs().unwrap();
    assert_eq!(needs.stored_kcal, needs.healthy_kcal);
}

/// What: the third color leads to `THRESH_MARLOSS`, and a later meal of it is a
/// communion. Why: BN `marloss_common`. How: eat the three colors, saving
/// between, and look at the traits, cravings and the bush underfoot.
#[test]
fn three_colors_cross_the_marloss_threshold() {
    let (start, w) = game(&[]);
    let one = lucky(&w, "marloss_berry", |w| w.has_mutation("MARLOSS"));
    let one = settled(&start, &resume(&start, &one));
    let two = lucky(&one, "marloss_seed", |w| w.has_mutation("MARLOSS_BLUE"));
    let two = settled(&start, &resume(&start, &two));
    let three = lucky(&two, "marloss_gel", |w| w.has_mutation("THRESH_MARLOSS"));
    for (color, _) in COLORS {
        assert!(!three.has_mutation(color), "{color}");
    }
    assert_eq!(ground(&three, HERE), "t_marloss");
    let stats = three.statistics().unwrap();
    let count =
        |wanted: &crt_core::Happening| stats.rows().find(|(e, _)| *e == wanted).map(|(_, n)| n);
    for item in ["marloss_berry", "marloss_seed", "marloss_gel"] {
        assert!(
            count(&crt_core::Happening::MarlossItem { item: item.into() }).unwrap_or(0) >= 1,
            "{item}"
        );
    }
    assert_eq!(count(&crt_core::Happening::MarlossThreshold), Some(1));
    let mut again = settled(&start, &resume(&start, &three));
    ate(&mut again, "marloss_berry");
    assert!(notes(&again).contains("Communion"), "{}", notes(&again));
    let needs = again.needs().unwrap();
    assert!(needs.stored_kcal > needs.healthy_kcal - 100);
    resume(&start, &again);
}

/// What: mycus fruit turns `THRESH_MARLOSS` into `THRESH_MYCUS`, after which
/// marloss is not eaten. Why: BN `iuse::mycus` and `marloss_prevented`. How:
/// eat the fruit, resume, then offer a berry and keep it.
#[test]
fn mycus_fruit_completes_the_change() {
    let start = setup_on("t_dirt", Wave::CURRENT, &["THRESH_MARLOSS"], "t_dirt");
    let mut after = start.clone();
    ate(&mut after, "mycus_fruit");
    assert!(after.has_mutation("THRESH_MYCUS"));
    assert!(!after.has_mutation("THRESH_MARLOSS"));
    for (_, kind) in [("", "marloss_r"), ("", "marloss_b"), ("", "marloss_y")] {
        assert!(!addicted(&after, kind));
    }
    let fungal = (1..8)
        .flat_map(|x| (1..8).map(move |y| Point { x, y }))
        .filter(|&p| after.map().at(p).unwrap().terrain.flags.contains("FUNGUS"))
        .count();
    assert!(fungal > 30, "{fungal}");
    let mut after = resume(&start, &after);
    let berry = give(&mut after, "marloss_berry");
    assert_eq!(
        after.apply(Action::ConsumeAnyway(berry)),
        Outcome::MealRefused(MealRefusal::MarlossUnneeded)
    );
    assert!(after.instance(berry).is_some());
    let mut after = settled(&start, &after);
    // A second fruit keeps the threshold and may grow the MYCUS category.
    ate(&mut after, "mycus_fruit");
    assert!(after.has_mutation("THRESH_MYCUS"));
    resume(&start, &after);
}

/// What: a survivor past another threshold rejects the fungus and never eats it
/// again. Why: BN's rejection. How: a bird eats until the burning comes.
#[test]
fn another_threshold_rejects_marloss() {
    let (start, w) = game(&["THRESH_BIRD"]);
    let after = lucky(&w, "marloss_berry", |w| w.has_mutation("MARLOSS_AVOID"));
    assert!(notes(&after).contains("Rejected"));
    assert!(after.injuries().unwrap().pain() > 0 && after.hp() < w.hp());
    assert!(!after.has_mutation("THRESH_MARLOSS"));
    let mut after = resume(&start, &after);
    let gel = give(&mut after, "marloss_gel");
    assert_eq!(
        after.apply(Action::ConsumeAnyway(gel)),
        Outcome::MealRefused(MealRefusal::MarlossAvoided)
    );
    assert!(after.instance(gel).is_some());
}

/// What: mycus fruit without adaptation is bad food. Why: the last branch of
/// `iuse::mycus`. How: eat one and look at the note and the thresholds.
#[test]
fn mycus_fruit_hurts_the_unadapted() {
    let (start, mut w) = game(&[]);
    ate(&mut w, "mycus_fruit");
    assert!(notes(&w).contains("WeirdTaste"), "{}", notes(&w));
    assert!(!w.has_mutation("THRESH_MYCUS") && w.injuries().unwrap().pain() > 0);
    resume(&start, &w);
}

fn datura_active(w: &World<'_>) -> bool {
    w.native_modifiers().any(|m| m.id == "datura")
}

/// What: datura lasts hours, brings visions and cheers the spiritual, and
/// honeycomb leaves two wax. Why: `iuse::datura`, its effect and
/// `iuse::honeycomb`. How: eat them; wait with several seeds until the
/// hallucination starts.
#[test]
fn datura_and_honeycomb() {
    let (start, mut w) = game(&["SPIRITUAL"]);
    ate(&mut w, "datura_seed");
    assert!(datura_active(&w));
    let mood = w.training().unwrap().morale_sources();
    assert!(mood.iter().any(|s| s.kind == "morale_food_good"));
    let mut w = resume(&start, &w);
    // A long trip is needed for the visions: two seeds.
    for _ in 0..3 {
        w = settled(&start, &w);
        ate(&mut w, "datura_seed");
    }
    let mut seen = false;
    for _ in 0..1200 {
        w.apply(Action::Wait);
        if w.native_modifiers().any(|m| m.id == "hallu") {
            seen = true;
            break;
        }
    }
    assert!(seen, "no hallucination");
    resume(&start, &w);

    let (start, mut w) = game(&[]);
    ate(&mut w, "honeycomb");
    assert_eq!(lying(&w, "wax"), 2);
    resume(&start, &w);
}

fn harvest(w: &mut World<'static>) {
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(PLANT),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    let report = w.start_work("marloss_harvest", order, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
}

/// What: each plant gives what BN gives for the threshold, and turns into its
/// fungal form. Why: `flower_marloss`, `shrub_marloss`, `tree_marloss`. How:
/// harvest each with no threshold and with each of the two, then resume.
#[test]
fn harvest_follows_the_threshold() {
    let cases: [(&str, &[&str], &str, u32, &str); 6] = [
        ("t_marloss", &[], "marloss_berry", 2, "t_shrub_fungal"),
        (
            "t_marloss",
            &["THRESH_MARLOSS"],
            "mycus_fruit",
            1,
            "t_fungus",
        ),
        (
            "t_marloss",
            &["THRESH_MYCUS"],
            "mycus_fruit",
            2,
            "t_shrub_fungal",
        ),
        ("t_marloss_tree", &[], "marloss_berry", 2, "t_tree_fungal"),
        (
            "t_marloss_tree",
            &["THRESH_MARLOSS"],
            "mycus_fruit",
            1,
            "t_tree_fungal",
        ),
        (
            "t_marloss_tree",
            &["THRESH_MYCUS"],
            "mycus_fruit",
            2,
            "t_tree_fungal",
        ),
    ];
    for (plant, traits, item, least, left) in cases {
        let start = setup(Wave::CURRENT, traits, plant);
        let mut w = start.clone();
        harvest(&mut w);
        let got = lying(&w, item);
        let most = if least == 1 { 1 } else { 12 };
        assert!((least..=most).contains(&got), "{plant} {traits:?}: {got}");
        assert_eq!(ground(&w, PLANT), left, "{plant} {traits:?}");
        resume(&start, &w);
    }
    for traits in [&[][..], &["THRESH_MYCUS"]] {
        let start = setup(Wave::CURRENT, traits, "f_flower_marloss");
        let mut w = start.clone();
        harvest(&mut w);
        assert_eq!(lying(&w, "marloss_seed"), 3);
        assert!(w.map().at(PLANT).unwrap().furniture.is_none());
        resume(&start, &w);
    }
}

/// What: a campaign of an older release eats and examines as before. Why: the
/// rules are new. How: eat each food there and look for new traits, saved
/// marloss steps and the harvest job.
#[test]
fn an_older_campaign_has_none_of_it() {
    let start = setup(Wave::of_release("0.209.0").unwrap(), &[], "t_marloss");
    let mut w = start.clone();
    for food in ["marloss_berry", "marloss_gel", "mycus_fruit", "honeycomb"] {
        w = settled(&start, &w);
        ate(&mut w, food);
        assert!(w.dose_notes().is_empty(), "{food}");
    }
    for (color, _) in COLORS {
        assert!(!w.has_mutation(color));
    }
    assert_eq!(lying(&w, "wax"), 0);
    assert!(state(&w)["mutations"].get("marloss").is_none());
    assert!(w.statistics().map_or(true, |s| s.rows().all(|(e, _)| {
        !matches!(
            e,
            crt_core::Happening::MarlossItem { .. } | crt_core::Happening::MarlossThreshold
        )
    })));
    let offers = w.work_offers(Worker::Survivor, &Target::Square(PLANT));
    assert!(offers.iter().all(|o| o.job.id != "marloss_harvest"));
    resume(&start, &w);
}
