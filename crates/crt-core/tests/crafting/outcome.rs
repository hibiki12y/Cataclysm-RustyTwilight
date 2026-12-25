//! Work from wave 2 on: ingredients go into the job at the start, mistakes
//! cost ingredients and progress, and the place decides the speed. A small
//! data pack keeps the skill, the weight and the light under control.
use super::*;
use crt_core::{
    character::CharacterProfile,
    crafting::{CraftOutcome, CraftReport, CraftStop, WorkPlace},
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, Direction, Survivor, Wave,
};
use serde_json::Value;

/// A job of 60 turns with four single planks and one stack of glue.
const TOTAL: u32 = 6_000;

struct Room {
    seed: u64,
    skill: u8,
    wave: Option<&'static str>,
    furniture: Option<&'static str>,
    hour: u8,
    floor: &'static str,
    /// `.` is the floor, `x` a slab that holds no items.
    rows: &'static str,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            seed: 1,
            skill: 3,
            wave: Some("0.209.0"),
            furniture: None,
            hour: 12,
            floor: "t_floor",
            rows: ".T..",
        }
    }
}

fn pack() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_cellar","name":"cellar","symbol":".","move_cost":2,"roof":"t_floor","flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_slab","name":"slab","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT","NOITEM"]},
            {"type":"vehicle_part","id":"counter","item":"plank","durability":40,"flags":["WORKBENCH"],
                "workbench":{"multiplier":1.5,"mass":"200 kg","volume":"75L"}},
            {"type":"GENERIC","id":"glow","weight":"1 g","volume":"1 ml","flags":["LIGHT_6"]},
            {"type":"furniture","id":"f_table","name":"table","symbol":"T","move_cost_mod":2,"flags":["TRANSPARENT"],
                "workbench":{"multiplier":1.25,"mass":"200 kg","volume":"75L"}},
            {"type":"mutation","id":"PAWS","name":"Paws","craft_skill_bonus":[["fabrication",-2]]},
            {"type":"mutation","id":"CLUMPS","name":"Clumps","craft_skill_bonus":[["fabrication",-99],["tailor",5]]},
            {"type":"mutation","id":"SHELL","name":"Shell","crafting_speed_modifier":0.5},
            {"type":"GENERIC","id":"plank","weight":"1 g","volume":"1 ml"},
            {"type":"GENERIC","id":"anvil","weight":"400 kg","volume":"1 ml"},
            {"type":"GENERIC","id":"boulder","weight":"2000 kg","volume":"5 L"},
            {"type":"COMESTIBLE","id":"glue","comestible_type":"MED","weight":"1 g","volume":"1 ml","charges":10},
            {"type":"COMESTIBLE","id":"milk","comestible_type":"DRINK","phase":"liquid","weight":"1 g","volume":"100 ml","charges":1},
            {"type":"CONTAINER","id":"jar","weight":"10 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
            {"type":"GENERIC","id":"saw","weight":"1 g","volume":"1 ml","qualities":[["CUT",1]]},
            {"type":"TOOL","id":"lamp","weight":"1 g","volume":"1 ml","max_charges":50,"initial_charges":50},
            {"type":"GENERIC","id":"box","weight":"1 g","volume":"1 ml"},
            {"type":"recipe","result":"box","time":"1 m","skill_used":"fabrication","difficulty":3,"reversible":true,
                "qualities":[{"id":"CUT","level":1}],"tools":[[["lamp",10]]],"components":[[["plank",4]],[["glue",5]]]},
            {"type":"recipe","result":"box","id_suffix":"easy","time":"1 m","skill_used":"fabrication",
                "components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"fine","time":"1 m","skill_used":"fabrication","difficulty":3,
                "flags":["BLIND_IMPOSSIBLE"],"components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"whole","time":"1 m","skill_used":"fabrication","difficulty":3,
                "components":[[["plank",1]]]},
            {"type":"recipe","result":"box","id_suffix":"heavy","time":"1 m","components":[[["anvil",1]]]},
            {"type":"recipe","result":"box","id_suffix":"huge","time":"1 m","components":[[["boulder",1]]]},
            {"type":"recipe","result":"milk","time":"1 m","components":[[["milk",1]],[["plank",1]]]}
        ]);
        let dir = std::env::temp_dir().join(format!("crt-outcome-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("work.json");
        std::fs::write(&file, rows.to_string()).unwrap();
        let data = Catalog::load_for_mission(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        data
    })
}

fn recipes() -> &'static RecipeCatalog {
    pack().recipe_catalog().unwrap()
}

impl Room {
    /// The survivor at the left end, materials on the next square, and the
    /// furniture on that same square.
    fn empty(&self) -> World<'static> {
        let data = pack();
        let mut spec = json!({"rows":[self.rows],"fill_ter":self.floor});
        if let Some(id) = self.furniture {
            spec["furniture"] = json!({ "T": id });
        } else {
            spec["terrain"] = json!({ "T": self.floor, "x": "t_slab" });
        }
        let spec: MapSpec = serde_json::from_value(spec).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), pos(0)).unwrap();
        w.seed_combat(self.seed);
        let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
        profile.skills.insert("fabrication".into(), self.skill);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w.enable_senses(Calendar::new(0, self.hour, 30).unwrap())
            .unwrap();
        if let Some(release) = self.wave {
            w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
        }
        w
    }

    fn stocked(&self) -> World<'static> {
        let mut w = self.empty();
        for (id, n) in [("plank", 40), ("glue", 6), ("saw", 1), ("lamp", 1)] {
            w.place_item_by_id(pos(1), id, n).unwrap();
        }
        w
    }
}

/// Everything of one kind outside the job, in charges for stacks.
fn loose(w: &World<'_>, id: &str) -> u32 {
    w.instances()
        .filter(|it| w.item_id(it.kind) == id)
        .map(|it| w.pack_charges(it.id).map_or(1, u32::from))
        .sum()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Everything of one kind that the saved job holds.
fn held(w: &World<'_>, id: &str) -> u64 {
    let state = save(w);
    let groups = state["unfinished_craft"]["groups"].as_array();
    groups
        .into_iter()
        .flatten()
        .flat_map(|g| g["parts"].as_array().unwrap())
        .filter(|p| p["kind"] == id)
        .map(|p| p["count"].as_u64().unwrap())
        .sum()
}

fn reload(room: &Room, w: &World<'_>) -> World<'static> {
    let mut new = room.empty();
    new.restore_snapshot(
        &serde_json::from_slice(&bytes(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}

/// Ask again after every stop until the job is over. Add up the losses.
fn complete(
    w: &mut World<'static>,
    budget: u32,
    mut between: impl FnMut(&mut World<'static>),
) -> (CraftReport, CraftOutcome) {
    let mut sum = CraftOutcome::default();
    for _ in 0..2_000 {
        let report = w.craft_for(recipes(), "box", 1, budget).unwrap();
        if let Some(o) = &report.outcome {
            sum.setback += o.setback;
            for (id, n) in &o.lost {
                *sum.lost.entry(id.clone()).or_default() += n;
            }
            sum.stop = o.stop;
        }
        if w.current_craft().is_none() {
            return (report, sum);
        }
        between(w);
    }
    panic!("the job never ends");
}

/// The first turn already takes the planks, the glue and the charges of the
/// lamp. The paused job keeps them while the survivor walks away, and going
/// on needs only the tools. The easy recipe cannot fail, so the time is exact.
#[test]
fn a_started_job_holds_its_ingredients_until_it_ends() {
    let room = Room::default();
    let mut w = room.stocked();
    let lamp = w
        .instances()
        .find(|it| w.item_id(it.kind) == "lamp")
        .unwrap()
        .id;
    let report = w.craft_for(recipes(), "box", 1, 100).unwrap();
    assert_eq!((report.moves, report.completed), (100, false));
    assert_eq!((loose(&w, "plank"), loose(&w, "glue")), (36, 55));
    assert_eq!((held(&w, "plank"), held(&w, "glue")), (4, 5));
    assert_eq!(w.tool_charges(lamp), Some(40));

    let mut w = room.empty();
    w.place_item_by_id(pos(1), "plank", 4).unwrap();
    let report = w.craft_for(recipes(), "box_easy", 1, 250).unwrap();
    assert_eq!(report.consumption.components.len(), 4);
    assert_eq!(loose(&w, "plank"), 0);
    let job = w.current_craft().unwrap().clone();
    assert_eq!((job.worked, job.remaining()), (250, TOTAL - 250));
    assert_eq!(w.craft_remaining(&job), TOTAL - 250);
    w.apply(Action::Step(crt_core::Direction::East));
    let away = bytes(&w);
    let error = w.craft(recipes(), "box_easy", 1).unwrap_err();
    assert_eq!(error.to_string(), "return to the crafting site");
    assert_eq!(bytes(&w), away);
    w.apply(Action::Step(crt_core::Direction::West));
    let report = w.craft(recipes(), "box_easy", 1).unwrap();
    assert!(report.completed && report.outcome.is_none());
    assert_eq!(report.moves, TOTAL - 250);
    assert_eq!(report.consumption, Default::default());
    assert_eq!((loose(&w, "plank"), loose(&w, "box")), (0, 1));
    assert!(w.current_craft().is_none());
    assert!(save(&w).get("unfinished_craft").is_none());
}

/// Work in pieces of 700 and of 333 moves, and save and load after every
/// piece. All must end in the same world as work without a break, including
/// mistakes, practice, the history of the box and the random streams.
#[test]
fn saving_in_the_middle_never_changes_the_result() {
    let mut mistakes = 0;
    for seed in 0..12 {
        let room = Room {
            seed,
            skill: 2,
            ..Room::default()
        };
        let mut whole = room.stocked();
        let (report, sum) = complete(&mut whole, u32::MAX, |_| ());
        mistakes += u32::from(sum.setback > 0);
        for budget in [700, 333] {
            let mut pieces = room.stocked();
            let (last, other) = complete(&mut pieces, budget, |w| *w = reload(&room, w));
            assert_eq!(bytes(&pieces), bytes(&whole), "seed {seed}, {budget}");
            assert_eq!(last.produced, report.produced);
            assert_eq!(other.lost, sum.lost);
        }
        if let Some(&id) = report.produced.first() {
            assert_eq!(whole.crafted_from(id), Some("box"));
        }
    }
    assert!(mistakes >= 6, "{mistakes} of 12 jobs had a mistake");
}

/// Compare a thousand first mistakes with the exact distribution of
/// crafting_success_roll for skill 3, difficulty 3 and intelligence 8, which
/// is 12d24 against 12d24. A job never fails with probability 0.506. If it
/// does, 83.7 percent of the work goes well on average. A mistake then
/// destroys 3 × 0.0803 components and 0.35 × 0.0803 of the progress.
#[test]
fn mistakes_follow_the_dice_of_bn() {
    let (mut safe, mut share, mut lost, mut setback) = (0., 0., 0., 0.);
    let count = 1_000;
    for seed in 0..count {
        let room = Room {
            seed: seed * 7_919,
            ..Room::default()
        };
        let mut w = room.stocked();
        w.craft_for(recipes(), "box", 1, 1).unwrap();
        let state = save(&w);
        let Some(at) = state["unfinished_craft"]["failure"].as_u64() else {
            safe += 1.;
            continue;
        };
        let at = at as f64 / f64::from(TOTAL) / 10_000.;
        share += at;
        // Stop in the turn of the mistake, before a second one can happen.
        let turns = (at * f64::from(TOTAL) / 100.).ceil() as u32;
        let report = w
            .craft_for(recipes(), "box", 1, (turns * 100).max(100) - 1)
            .unwrap();
        let Some(outcome) = report.outcome else {
            continue;
        };
        // The stack of glue is one component of five.
        lost += outcome
            .lost
            .iter()
            .map(|(id, &n)| if id == "glue" { 1. } else { f64::from(n) })
            .sum::<f64>();
        setback += f64::from(outcome.setback) / 10_000. / at;
    }
    let failed = f64::from(count as u32) - safe;
    let near = |name: &str, value: f64, expected: f64, room: f64| {
        assert!(
            (value - expected).abs() < room,
            "{name}: {value} instead of {expected}"
        );
    };
    near("safe", safe / count as f64, 0.506, 0.05);
    near("share", share / failed, 0.837, 0.02);
    near("lost", lost / failed, 3. * 0.0803, 0.07);
    near("setback", setback / failed, 0.35 * 0.0803, 0.006);
}

/// Without any skill every roll is zero. The first turn fails, destroys
/// three of the five components and at least a quarter of the progress. The
/// job waits, names what is missing and takes exactly that when it goes on.
#[test]
fn a_mistake_pauses_the_job_and_going_on_replaces_the_loss() {
    let room = Room {
        skill: 0,
        ..Room::default()
    };
    let mut w = room.stocked();
    let report = w.craft_for(recipes(), "box", 1, 60_000).unwrap();
    let outcome = report.outcome.clone().unwrap();
    assert_eq!(outcome.stop, Some(CraftStop::Materials));
    assert_eq!((report.moves, report.completed), (100, false));
    // One turn is 1/60 of the job, or 166 hundredths of a percent.
    assert!((41..166).contains(&outcome.setback), "{outcome:?}");
    let planks = outcome.lost.get("plank").copied().unwrap_or(0);
    let glue = outcome.lost.get("glue").copied().unwrap_or(0);
    assert_eq!(planks + glue / 5, 3, "{outcome:?}");
    assert_eq!(held(&w, "plank"), u64::from(4 - planks));
    assert_eq!(held(&w, "glue"), u64::from(5 - glue));
    let missing: BTreeMap<_, _> = w.craft_missing(recipes()).into_iter().collect();
    assert_eq!(missing, outcome.lost);

    let before = (loose(&w, "plank"), loose(&w, "glue"));
    let mut w = reload(&room, &w);
    w.craft_for(recipes(), "box", 1, 1).unwrap();
    assert_eq!(
        (loose(&w, "plank"), loose(&w, "glue")),
        (before.0 - planks, before.1 - glue)
    );
    assert_eq!((held(&w, "plank"), held(&w, "glue")), (4, 5));
    assert!(w.craft_missing(recipes()).is_empty());

    // Without replacements the request is free and changes nothing.
    let mut poor = room.empty();
    for (id, n) in [("plank", 4), ("glue", 1), ("saw", 1), ("lamp", 1)] {
        poor.place_item_by_id(pos(1), id, n).unwrap();
    }
    poor.craft_for(recipes(), "box", 1, 60_000).unwrap();
    let state = bytes(&poor);
    let error = poor.craft(recipes(), "box", 1).unwrap_err().to_string();
    assert!(error.starts_with("missing accessible materials"), "{error}");
    assert_eq!(bytes(&poor), state);
}

/// Follow every plank of clumsy jobs that go on after each mistake. What is
/// on the floor, in the job, in a box and destroyed must always add up.
#[test]
fn no_ingredient_appears_or_vanishes() {
    let mut mistakes = 0;
    for seed in 0..40 {
        let room = Room {
            seed,
            skill: 1,
            ..Room::default()
        };
        let mut w = room.empty();
        w.place_item_by_id(pos(1), "plank", 60).unwrap();
        let mut lost = 0;
        while loose(&w, "plank") >= 4 {
            let report = w.craft_for(recipes(), "box_fine", 1, 60_000).unwrap();
            let outcome = report.outcome.unwrap_or_default();
            lost += outcome.lost.get("plank").copied().unwrap_or(0);
            mistakes += u32::from(outcome.stop == Some(CraftStop::Materials));
            let used = loose(&w, "box") * 4 + held(&w, "plank") as u32;
            assert_eq!(loose(&w, "plank") + used + lost, 60, "seed {seed}");
        }
    }
    assert!(mistakes > 40, "{mistakes}");
}

/// A job with a single ingredient is over when a mistake destroys it. The
/// report says so, and nothing stays behind that could go on.
#[test]
fn a_mistake_can_ruin_the_whole_job() {
    let room = Room {
        skill: 0,
        ..Room::default()
    };
    let mut w = room.empty();
    w.place_item_by_id(pos(1), "plank", 1).unwrap();
    let report = w.craft_for(recipes(), "box_whole", 1, 60_000).unwrap();
    assert_eq!((report.moves, report.completed), (100, false));
    let outcome = report.outcome.unwrap();
    assert_eq!(outcome.stop, Some(CraftStop::Ruined));
    assert_eq!(outcome.lost, BTreeMap::from([("plank".to_owned(), 1)]));
    assert!(w.current_craft().is_none());
    assert_eq!(w.instances().count(), 0);
    reload(&room, &w);
}

/// The table beside the survivor is faster than bare hands. A heavy anvil
/// slows the table down but not the floor, and work above a ton is too much
/// for every place. The speed also changes the time of the finished job.
#[test]
fn the_workplace_changes_the_speed() {
    let bare = Room::default().stocked();
    let room = Room {
        furniture: Some("f_table"),
        ..Room::default()
    };
    let mut table = room.stocked();
    let speed = |w: &World<'_>, id: &str| w.craft_speed(recipes(), id, 1).unwrap();
    let hands = speed(&bare, "box_easy");
    assert_eq!((hands.place, hands.bench), (WorkPlace::Hands, 1.));
    let bench = speed(&table, "box_easy");
    assert_eq!((bench.place, bench.bench), (WorkPlace::Bench, 1.25));
    assert_eq!(bench.rate(), 12_500);
    let report = table.craft(recipes(), "box_easy", 1).unwrap();
    assert_eq!((report.moves, report.completed), (TOTAL * 4 / 5, true));

    let anvil = speed(&bare, "box_heavy");
    assert_eq!((anvil.place, anvil.bench), (WorkPlace::Ground, 0.7));
    let anvil = speed(&table, "box_heavy");
    assert_eq!(anvil.place, WorkPlace::Bench);
    assert!((anvil.bench - 1.25 * (1. - 0.75 * 200. / 800.)).abs() < 1e-5);
    for (w, expected) in [(&bare, 0.7 / 4.), (&table, 1.25 / 4.)] {
        let speed = speed(w, "box_huge");
        assert!((speed.bench - expected).abs() < 1e-5, "{speed:?}");
    }
    let mut w = Room::default().empty();
    w.place_item_by_id(pos(1), "boulder", 1).unwrap();
    let before = bytes(&w);
    let error = w.craft(recipes(), "box_huge", 1).unwrap_err();
    assert_eq!(error.to_string(), "the work is too large for this place");
    assert_eq!(bytes(&w), before);
}

/// A vehicle counter works like a table, both beside the survivor and under
/// the hands, and carries the same load. A broken counter is no bench. The
/// speed also changes the time of a real job.
#[test]
fn a_vehicle_bench_works_like_furniture() {
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"counter","item":"plank","durability":40,"flags":["WORKBENCH","BOARDABLE","CONTROLS"]},
            {"type":"vehicle","id":"van","parts":[{"x":0,"y":0,"part":"counter"}]}
        ])
        .to_string(),
    )
    .unwrap();
    let garage = || {
        let mut w = Room::default().empty();
        w.enable_vehicles(&cars, Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        w
    };
    let bench = |w: &World<'_>, id: &str| {
        let speed = w.craft_speed(recipes(), id, 1).unwrap();
        (speed.place, speed.bench)
    };
    let mut w = garage();
    assert_eq!(bench(&w, "box_easy"), (WorkPlace::Hands, 1.));
    w.spawn_vehicle("van", pos(1), Direction::East, 0).unwrap();
    w.place_item_by_id(pos(1), "plank", 4).unwrap();
    assert_eq!(bench(&w, "box_easy"), (WorkPlace::Bench, 1.5));
    let (place, speed) = bench(&w, "box_heavy");
    assert_eq!(place, WorkPlace::Bench);
    assert!((speed - 1.5 * (1. - 0.75 * 200. / 800.)).abs() < 1e-5);

    let mut inside = w.clone();
    inside.vehicle_action(1, VehicleAction::Board).unwrap();
    assert_eq!(inside.player(), pos(1));
    assert_eq!(bench(&inside, "box_easy"), (WorkPlace::Bench, 1.5));

    let mut state = save(&w);
    state["vehicles"]["vehicles"][0]["parts"][0]["hp"] = json!(0);
    let mut broken = garage();
    broken
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bench(&broken, "box_easy"), (WorkPlace::Hands, 1.));

    let report = w.craft(recipes(), "box_easy", 1).unwrap();
    assert_eq!((report.moves, report.completed), (TOTAL * 2 / 3, true));
}

/// A light in the pack can be held close to the work. The same light on the
/// floor beside a survivor in a dark cellar helps less.
#[test]
fn a_carried_light_helps_more_than_one_on_the_floor() {
    let light = |carried: bool| {
        let mut w = Room {
            hour: 0,
            floor: "t_cellar",
            ..Room::default()
        }
        .empty();
        w.enable_passive_lights().unwrap();
        if carried {
            w.give_starting_item(pack().item_kind("glow").unwrap())
                .unwrap();
        } else {
            w.place_item_by_id(pos(1), "glow", 1).unwrap();
        }
        w.craft_speed(recipes(), "box_easy", 1).unwrap().light
    };
    assert_eq!(light(true), 1.);
    let floor = light(false);
    assert!((0.8..1.).contains(&floor), "{floor}");
}

/// Under the night sky fine work goes on at half speed. In a dark cellar it
/// is refused without spending anything, and simple work only slows down.
/// Bad morale slows the work too, and stops it below a fifth of the speed.
/// A job that cannot go on waits and keeps its parts.
#[test]
fn darkness_and_bad_morale_slow_or_refuse_the_work() {
    let night = Room {
        hour: 0,
        ..Room::default()
    };
    let light = |w: &World<'_>, id| w.craft_speed(recipes(), id, 1).unwrap().light;
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} instead of {b}");
    let w = night.stocked();
    near(light(&w, "box_fine"), 1. - 3.3 / 7.);
    near(light(&w, "box_easy"), 1. - 0.4 * 3.3 / 7.);
    let mut w = Room {
        floor: "t_cellar",
        ..night
    }
    .stocked();
    let before = bytes(&w);
    assert!(w.craft_preview(recipes(), "box_fine", 1).is_err());
    let error = w.craft(recipes(), "box_fine", 1).unwrap_err();
    assert_eq!(error.to_string(), "too dark to craft");
    assert_eq!(bytes(&w), before);
    near(light(&w, "box_easy"), 0.8);
    let report = w.craft(recipes(), "box_easy", 1).unwrap();
    assert_eq!((report.moves, report.completed), (TOTAL * 5 / 4, true));

    let mut w = Room::default().stocked();
    w.adjust_morale(-50);
    // Skill 3 for difficulty 3 doubles the effect of morale.
    let sad = w.craft_speed(recipes(), "box", 1).unwrap();
    assert!((sad.morale - 1. / 3.).abs() < 1e-5, "{sad:?}");
    assert_eq!(sad.stop(), None);
    w.craft_for(recipes(), "box", 1, 100).unwrap();
    w.adjust_morale(-60);
    let error = w.craft(recipes(), "box", 1).unwrap_err();
    assert_eq!(error.to_string(), "morale is too low to craft");
    assert_eq!(held(&w, "plank"), 4);

    // The lamp goes off in the middle of the work.
    let room = Room {
        hour: 19,
        floor: "t_cellar",
        ..Room::default()
    };
    let mut w = room.stocked();
    w.apply(Action::ToggleLight);
    w.craft_for(recipes(), "box_fine", 1, 1_000).unwrap();
    assert_eq!(w.current_craft().unwrap().worked, 1_000);
    w.apply(Action::ToggleLight);
    let error = w.craft(recipes(), "box_fine", 1).unwrap_err();
    assert_eq!(error.to_string(), "too dark to craft");
    let mut w = reload(&room, &w);
    assert_eq!(held(&w, "plank"), 4);
    w.apply(Action::ToggleLight);
    assert_eq!(w.current_craft().unwrap().worked, 1_000);
    assert!(w.craft_for(recipes(), "box_fine", 1, 100).is_ok());
}

/// Taking the work apart returns the solid ingredients to its place. The
/// liquid is gone, and so is the time.
#[test]
fn abandoned_work_returns_its_solid_ingredients() {
    let room = Room::default();
    let mut w = room.empty();
    w.place_item_by_id(pos(1), "plank", 1).unwrap();
    let jar = w.place_single_by_id(pos(1), "jar").unwrap();
    let milk = pack().item_kind("milk").unwrap();
    w.place_liquid(jar, milk, 1).unwrap();
    w.craft_for(recipes(), "milk", 1, 300).unwrap();
    assert!(w.craft_spills());
    assert!(w.contents(jar).is_none());
    let mut w = reload(&room, &w);
    assert_eq!(w.cancel_craft().unwrap().unwrap().worked, 300);
    assert!(w.current_craft().is_none() && !w.craft_spills());
    assert_eq!((loose(&w, "plank"), held(&w, "plank")), (1, 0));
    assert!(w.contents(jar).is_none());
    assert!(w.cancel_craft().unwrap().is_none());
    reload(&room, &w);
}

/// The place of the work lost its room for items while the survivor was
/// away. The ingredients then land beside the survivor. If there is no room
/// either, the request is refused and the job keeps everything.
#[test]
fn abandoned_work_never_drops_its_ingredients_into_nothing() {
    let room = Room {
        rows: "..xx",
        ..Room::default()
    };
    let mut w = room.empty();
    w.place_item_by_id(pos(1), "plank", 4).unwrap();
    w.craft_for(recipes(), "box_easy", 1, 300).unwrap();
    let mut state = save(&w);
    state["inventory"]["craft"]["origin"] = json!(pos(3));
    let mut w = room.empty();
    w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();

    let mut far = w.clone();
    for _ in 0..3 {
        far.apply(Action::Step(Direction::East));
    }
    assert_eq!(far.player(), pos(3));
    let before = bytes(&far);
    let error = far.cancel_craft().unwrap_err().to_string();
    assert_eq!(error, "no place for products");
    assert_eq!(bytes(&far), before);
    assert_eq!(held(&far, "plank"), 4);

    w.cancel_craft().unwrap().unwrap();
    assert_eq!((loose(&w, "plank"), held(&w, "plank")), (4, 0));
    reload(&room, &w);
}

/// Two rooms with a job in the first one, seen from the second one.
fn from_next_door(rows: &'static str) -> (Room, World<'static>) {
    let room = Room::default();
    let mut w = room.empty();
    w.place_item_by_id(pos(1), "plank", 4).unwrap();
    w.place_item_by_id(pos(1), "glue", 1).unwrap();
    w.place_item_by_id(pos(1), "saw", 1).unwrap();
    w.place_item_by_id(pos(1), "lamp", 1).unwrap();
    w.craft_for(recipes(), "box", 1, 1).unwrap();
    let next = Room {
        rows,
        ..Room::default()
    };
    w.enter_zone("cellar", Some(next.empty())).unwrap();
    (room, w)
}

/// Abandon a job from another map. The ingredients must lie where the work
/// was, not vanish and not follow the survivor. Save on both sides and count
/// them after the walk back.
#[test]
fn work_abandoned_from_another_map_leaves_its_ingredients_there() {
    let (room, mut w) = from_next_door(".T..");
    let job = w.current_craft().unwrap().clone();
    let inside = [held(&w, "plank"), held(&w, "glue")];
    assert_eq!(inside, [4, 5]);
    // The first map never sees the second one, so load on top of it.
    let again = |w: &World<'static>| {
        let mut new = room.empty();
        new.restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |id| {
            assert_eq!(id, "cellar");
            Ok(Room::default().empty())
        })
        .unwrap();
        assert_eq!(bytes(&new), bytes(w));
        new
    };
    let mut w = again(&{
        w.cancel_craft().unwrap().unwrap();
        w
    });
    assert!(w.current_craft().is_none());
    assert_eq!((loose(&w, "plank"), loose(&w, "glue")), (0, 0));
    w.enter_zone("valley", None).unwrap();
    // Half of the glue never went into the job.
    assert_eq!((loose(&w, "plank"), loose(&w, "glue")), (4, 10));
    let planks: Vec<_> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "plank")
        .collect();
    assert!(planks.iter().all(|it| it.position == Some(job.origin)));
    let mut w = again(&w);
    assert!(w.craft(recipes(), "box_easy", 1).unwrap().completed);
}

/// The place of the work on the other map lost its room for items. The
/// ingredients then land beside the survivor on this map. Without room here
/// either, the request is refused and the job keeps everything.
#[test]
fn work_abandoned_from_another_map_needs_room_somewhere() {
    for (rows, there) in [(".T..", true), ("xxxx", false)] {
        let (room, mut w) = from_next_door(rows);
        let mut state = save(&w);
        // Nothing lies beyond the edge of the first map.
        state["inventory"]["craft"]["origin"] = json!(pos(9));
        let next = Room {
            rows,
            ..Room::default()
        };
        w = room.empty();
        w.restore_snapshot(
            &serde_json::from_value(state).unwrap(),
            |_| Ok(next.empty()),
        )
        .unwrap();
        let before = bytes(&w);
        let result = w.cancel_craft();
        if there {
            result.unwrap().unwrap();
            assert_eq!(loose(&w, "plank"), 4);
        } else {
            let error = result.unwrap_err().to_string();
            assert_eq!(error, "no place for products");
            assert_eq!(bytes(&w), before);
            assert_eq!(held(&w, "plank"), 4);
        }
    }
}

/// A starving survivor works slower, so the same job takes more moves. Take
/// three quarters of the stored energy out of a save and compare the time of
/// the job with the speed of the survivor.
#[test]
fn starvation_slows_the_work() {
    let room = Room::default();
    let mut w = room.stocked();
    w.enable_needs().unwrap();
    let mut state = save(&w);
    let stomach = state["needs"]["stomach_kcal"].as_i64().unwrap();
    state["needs"]["stored_kcal"] = json!(4_375);
    state["needs"]["hunger"] = json!(17_500 - 4_375 - stomach);
    w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    let speed = w.speed();
    assert!(speed < 75, "{speed}");
    let craft = w.craft_speed(recipes(), "box_easy", 1).unwrap();
    assert_eq!(craft.rate(), speed * 100);
    let report = w.craft(recipes(), "box_easy", 1).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, (TOTAL * 100).div_ceil(speed));
}

/// Paws take dice from the success roll and a heavy shell halves the speed,
/// in every build. With no dice left the first turn fails, as without any
/// skill. A game before wave 2 ignores both.
#[test]
fn mutations_change_the_dice_and_the_speed() {
    let mutant = |wave, traits: &[&str]| {
        let room = Room {
            wave,
            ..Room::default()
        };
        let mut w = room.stocked();
        w.enable_mutations(traits).unwrap();
        w
    };
    let new = Some("0.209.0");
    let w = mutant(new, &["PAWS"]);
    assert_eq!(
        ["fabrication", "tailor"].map(|skill| w.craft_dice(skill)),
        [-2, 0]
    );
    let mut w = mutant(new, &["PAWS", "CLUMPS", "SHELL"]);
    assert_eq!(
        ["fabrication", "tailor"].map(|skill| w.craft_dice(skill)),
        [-101, 5]
    );
    let speed = w.craft_speed(recipes(), "box", 1).unwrap();
    assert_eq!((speed.traits, speed.rate()), (0.5, 5_000));
    let report = w.craft_for(recipes(), "box", 1, 100).unwrap();
    assert!(!report.outcome.unwrap().lost.is_empty());

    let mut slow = mutant(new, &["SHELL"]);
    let report = slow.craft(recipes(), "box_easy", 1).unwrap();
    assert_eq!((report.moves, report.completed), (TOTAL * 2, true));
    let mut old = mutant(None, &["CLUMPS", "SHELL"]);
    let report = old.craft(recipes(), "box", 1).unwrap();
    assert_eq!((report.moves, report.completed), (TOTAL, true));
}

/// A game that began before wave 2 keeps the ingredients on the floor until
/// the last move, never fails and ignores light, morale and the table. Its
/// save has none of the new fields and cannot take them from another save.
#[test]
fn an_older_game_keeps_its_crafting_rules() {
    let old = |wave| Room {
        skill: 0,
        hour: 0,
        wave,
        furniture: Some("f_table"),
        ..Room::default()
    };
    for wave in [None, Some("0.207.0"), Some("0.208.0")] {
        let room = old(wave);
        let mut w = room.stocked();
        w.adjust_morale(-100);
        assert!(w.craft_speed(recipes(), "box_fine", 1).is_none());
        let report = w.craft_for(recipes(), "box_fine", 1, 1_000).unwrap();
        assert_eq!(report.moves, 1_000);
        assert_eq!(loose(&w, "plank"), 40);
        let state = save(&w);
        assert!(state.get("unfinished_craft").is_none());
        let mut w = reload(&room, &w);
        let report = w.craft(recipes(), "box_fine", 1).unwrap();
        assert!(report.completed && report.outcome.is_none());
        assert_eq!(w.elapsed_moves(), u64::from(TOTAL));
        assert_eq!(loose(&w, "plank"), 36);
        let text = serde_json::to_string(&report).unwrap();
        assert!(!text.contains("outcome"), "{text}");
    }
    let room = Room::default();
    let mut new = room.stocked();
    new.craft_for(recipes(), "box", 1, 100).unwrap();
    let mut state = save(&{
        let mut w = old(Some("0.208.0")).stocked();
        w.craft_for(recipes(), "box", 1, 100).unwrap();
        w
    });
    state["unfinished_craft"] = save(&new)["unfinished_craft"].clone();
    let state = serde_json::from_value(state).unwrap();
    assert!(old(Some("0.208.0"))
        .empty()
        .restore_snapshot(&state, |_| unreachable!())
        .is_err());
}

/// Change one value of a saved job at a time. Too many or foreign parts,
/// impossible progress and a missing half must all be refused, each for its
/// own reason, and the receiving world stays as it was. The unchanged save
/// resumes in such a world, so only the change can be the reason.
#[test]
fn impossible_jobs_are_refused() {
    let room = Room::default();
    let mut w = room.stocked();
    w.craft_for(recipes(), "box", 1, 250).unwrap();
    let good = save(&w);
    let control = serde_json::from_value(good.clone()).unwrap();
    room.empty()
        .restore_snapshot(&control, |_| unreachable!())
        .unwrap();
    let refuse = |why: &str, change: &dyn Fn(&mut Value)| {
        let mut state = good.clone();
        change(&mut state);
        assert_ne!(state, good);
        let mut other = room.empty();
        let before = bytes(&other);
        let error = match serde_json::from_value(state) {
            Ok(s) => other
                .restore_snapshot(&s, |_| unreachable!())
                .unwrap_err()
                .to_string(),
            Err(error) => error.to_string(),
        };
        assert!(error.contains(why), "{why}: {error}");
        assert_eq!(bytes(&other), before);
    };
    let parts = "invalid ingredients of a craft";
    let steps = "invalid progress of a craft";
    let work = "invalid crafting progress";
    let half = "unexpected or missing ingredients of a craft";
    for (path, value, why) in [
        (
            "/unfinished_craft/groups/0/choice",
            json!(1),
            "unknown component",
        ),
        (
            "/unfinished_craft/groups/0/parts/0/kind",
            json!("saw"),
            parts,
        ),
        ("/unfinished_craft/groups/0/parts/0/count", json!(2), parts),
        ("/unfinished_craft/groups/1/parts/0/count", json!(6), parts),
        ("/unfinished_craft/groups", json!([]), steps),
        ("/inventory/craft/worked", json!(0), work),
        ("/inventory/craft/worked", json!(251), work),
        ("/inventory/craft", json!(null), half),
        ("/unfinished_craft", json!(null), "invalid type: null"),
    ] {
        refuse(why, &|state| {
            *state.pointer_mut(path).unwrap() = value.clone()
        });
    }
    refuse(steps, &|state| {
        state["unfinished_craft"]["steps"] = json!(20)
    });
    refuse(steps, &|state| {
        state["unfinished_craft"]["carry"] = json!(100)
    });
    refuse(steps, &|state| {
        state["unfinished_craft"]["failure"] = json!(u64::MAX)
    });
    refuse(work, &|state| {
        state["inventory"]["craft"]["adjustment"] = json!(-25_001)
    });
    refuse(half, &|state| {
        state.as_object_mut().unwrap().remove("unfinished_craft");
    });
}

/// What: read-only `craft_availability` matches `craft_preview` (success,
/// failure, and `moves`) and `craft_instalments` (`owing`) across solid,
/// missing-material, dark-cellar, unfinished, and pre-wave-2 worlds.
/// Why: `[SAFE-6]` replaces `World::clone()` + duplicate planner runs in UI
/// crafting previews without altering any availability or instalment result.
/// How: assert identical `Ok`/`Err`, `moves`, and `owing` across fixtures.
#[test]
fn craft_availability_matches_preview_and_instalments() {
    let check = |w: &World<'_>, id: &str, batch: u16| {
        let preview = w.craft_preview(recipes(), id, batch);
        let avail = w.craft_availability(recipes(), id, batch);
        assert_eq!(avail.is_ok(), preview.is_ok(), "{id} batch={batch}");
        if let (Ok(a), Ok(p)) = (avail, preview) {
            assert_eq!(a.moves, p.moves, "{id} moves");
            assert_eq!(
                a.owing,
                w.craft_instalments(recipes(), id, batch),
                "{id} owing"
            );
        }
    };

    // Wave 2+: ready, missing, dark cellar, and in-progress unfinished craft.
    let mut ready = Room::default().stocked();
    check(&ready, "box", 1);
    check(&ready, "box_fine", 1);
    check(&ready, "box", 2);
    ready.craft_for(recipes(), "box", 1, 100).unwrap();
    check(&ready, "box", 1);

    let dark = Room {
        hour: 0,
        floor: "t_cellar",
        ..Room::default()
    }
    .stocked();
    check(&dark, "box_fine", 1);
    check(&dark, "box_easy", 1);

    // Pre-wave-2 path.
    let legacy = Room {
        wave: None,
        ..Room::default()
    }
    .stocked();
    check(&legacy, "box", 1);
    check(&legacy, "box", 2);

    // (a) Overburdened survivor consuming a carried heavy component (`anvil`).
    let mut heavy = Room::default().empty();
    let anvil = pack().item_kind("anvil").unwrap();
    heavy.give_starting_item(anvil).unwrap();
    let h_prev = heavy.craft_preview(recipes(), "box_heavy", 1).unwrap();
    let h_avail = heavy.craft_availability(recipes(), "box_heavy", 1).unwrap();
    assert_eq!(h_avail.moves, h_prev.moves);

    // (b) Consuming the sole light item (`glow`) in a dark cellar fails both,
    // and (c) a factory-modded gun output falls back cleanly.
    let extra_rows = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"t_cellar","name":"cellar","symbol":".","move_cost":2,"roof":"t_floor","flags":["TRANSPARENT","FLAT"]},
        {"type":"GENERIC","id":"glow","weight":"1 g","volume":"1 ml","flags":["LIGHT_6"]},
        {"type":"GENERIC","id":"box","weight":"1 g","volume":"1 ml"},
        {"type":"GUNMOD","id":"sight","name":"sight","weight":"10 g","volume":"10 ml","location":"sights","mod_targets":["rifle"]},
        {"type":"GUN","id":"carbine","name":"carbine","weight":"2 kg","volume":"2 L","skill":"rifle","built_in_mods":["sight"]},
        {"type":"recipe","result":"box","id_suffix":"dark_glow","time":"1 m","skill_used":"fabrication","difficulty":3,
            "flags":["BLIND_IMPOSSIBLE"],"components":[[["glow",1]]]},
        {"type":"recipe","result":"carbine","time":"1 m","components":[[["box",1]]]}
    ]);
    let dir = std::env::temp_dir().join(format!("crt-avail-edge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("edge.json");
    std::fs::write(&file, extra_rows.to_string()).unwrap();
    let extra = Catalog::load_for_mission(&dir).unwrap();
    let extra_recipes = extra.recipe_catalog().unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_cellar"})).unwrap();
    let mut edge = World::new(spec.build(&extra).unwrap(), pos(0)).unwrap();
    edge.set_survivor(Survivor::new(&extra)).unwrap();
    edge.enable_senses(Calendar::new(0, 0, 30).unwrap())
        .unwrap();
    edge.enable_passive_lights().unwrap();
    edge.prepare_gun_mods().unwrap();
    edge.enable_wave(Wave::CURRENT).unwrap();
    edge.place_item_by_id(pos(1), "glow", 1).unwrap();
    edge.place_item_by_id(pos(1), "box", 1).unwrap();
    assert!(edge
        .craft_preview(extra_recipes, "box_dark_glow", 1)
        .is_err());
    assert!(edge
        .craft_availability(extra_recipes, "box_dark_glow", 1)
        .is_err());
    let gun_prev = edge.craft_preview(extra_recipes, "carbine", 1);
    let gun_avail = edge.craft_availability(extra_recipes, "carbine", 1);
    assert_eq!(gun_avail.is_ok(), gun_prev.is_ok());
    if let (Ok(a), Ok(p)) = (gun_avail, gun_prev) {
        assert_eq!(a.moves, p.moves);
    }

    // (d) Reversible workshop recipe matches preview and availability.
    // `Room::default().stocked()` already calls `enable_repair_outcomes(7)`.
    let ws = Room::default().stocked();
    let ws_prev = ws.craft_preview(recipes(), "box", 1);
    let ws_avail = ws.craft_availability(recipes(), "box", 1);
    assert_eq!(ws_avail.is_ok(), ws_prev.is_ok());
    if let (Ok(a), Ok(p)) = (ws_avail, ws_prev) {
        assert_eq!(a.moves, p.moves);
    }
}
