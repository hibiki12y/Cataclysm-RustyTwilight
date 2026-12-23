//! BN's butchery amounts, the damage of a body, blood and gibs, the mood of
//! cutting up a person and the dose of an irradiated blow.
use crt_core::{
    character::CharacterProfile,
    crafting::RecipeCatalog,
    work::{Target, WorkEnd, Worker},
    Action, Calendar, Catalog, Corpse, Direction, FieldKind, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const HOUR: u32 = 3600 * SECOND;

fn p(x: u16) -> Point {
    Point { x, y: 1 }
}

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&root()).unwrap())
}

fn fixture() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let monster = |id: &str, hp: u32, more: Value| {
            let mut row = json!({"type":"MONSTER","id":id,"material":"flesh","hp":hp,"speed":0,
                "weight":"2 kg","harvest":"animal","flags":["WARM","REVIVES","IMMOBILE"]});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let rows = json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
            {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
            {"type":"GENERIC","id":"knife","weight":"100 g","volume":"30 ml","qualities":[["BUTCHER",25]]},
            {"type":"GENERIC","id":"spoon","weight":"100 g","volume":"30 ml","qualities":[["BUTCHER",-250]]},
            {"type":"COMESTIBLE","id":"meat","weight":"100 g","volume":"100 ml","calories":100,"spoils_in":"2 days","comestible_type":"FOOD"},
            {"type":"harvest","id":"animal","entries":[{"type":"flesh","drop":"meat","mass_ratio":0.25}]},
            {"type":"harvest","id":"exempt","entries":[]},
            monster("dead", 200, json!({})),
            monster("armed", 200, json!({"death_drops":"tools"})),
            {"type":"item_group","id":"tools","subtype":"collection","entries":[{"item":"knife"}]},
            monster("frail", 1, json!({})),
            monster("venomous", 8, json!({"flags":["WARM","POISON","IMMOBILE"]})),
            {"type":"COMESTIBLE","id":"meat_tainted","weight":"100 g","volume":"100 ml","calories":100,"spoils_in":"2 days","comestible_type":"FOOD"},
            monster("frail_nogib", 1, json!({"flags":["WARM","NOGIB","IMMOBILE"]})),
            monster("empty", 8, json!({"harvest":"exempt"})),
            monster("glowing", 200, json!({"speed":1000,"attack_cost":10,"melee_skill":10,
                "melee_dice":1,"melee_dice_sides":3,"aggression":100,"morale":100,"vision_day":30,"flags":["WARM","IRRADIATED"]})),
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn recipes() -> RecipeCatalog {
    let rows = json!([
        {"type":"GENERIC","id":"knife","qualities":[["BUTCHER",25]]},
        {"type":"GENERIC","id":"spoon","qualities":[["BUTCHER",-250]]},
        {"type":"GENERIC","id":"knife_butcher","qualities":[["BUTCHER",25]]},
    ]);
    RecipeCatalog::from_json(&rows.to_string()).unwrap()
}

fn empty(data: &'static Catalog) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......","......","......"],"fill_ter":"t_dirt"}))
            .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

/// Butcher a body whole with BN's full butchery, which takes all of it. A game
/// with the data of BN has no one command for this. A large body also needs
/// the rack and the tarp. Returns the items that came out and the moves.
fn full(w: &mut World<'_>, slot: usize) -> (Vec<u64>, u32) {
    for tool in ["metal_butcher_rack", "leather_tarp"] {
        w.place_item_by_id(Point { x: 0, y: 0 }, tool, 1).unwrap();
    }
    let before: Vec<u64> = w.instances().map(|it| it.id).collect();
    let offers = w.work_offers(Worker::Survivor, &Target::Corpse(slot));
    let mut offers = offers.into_iter().filter(|o| o.job.id == "butcher_full");
    let offer = offers.find(|o| o.plan.is_ok()).expect("a full butchery");
    let report = w.start_work("butcher_full", offer.order, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    let new = w.instances().filter(|it| !before.contains(&it.id));
    (new.map(|it| it.id).collect(), report.moves)
}

/// A survivor of BN's data with this skill of survival.
fn person(w: &mut World<'_>, survival: u8) {
    w.set_survivor(Survivor::new(real())).unwrap();
    let mut profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    profile.skills.insert("survival".into(), survival);
    w.enable_training(&profile).unwrap();
}

/// A world in `wave` with one monster beside the survivor, carrying `tool`.
fn setup(
    data: &'static Catalog,
    wave: Wave,
    seed: u64,
    id: &str,
    tool: Option<&str>,
) -> World<'static> {
    let mut w = empty(data);
    w.enable_wave(wave).unwrap();
    w.enable_lifecycle(seed).unwrap();
    if let Some(tool) = tool {
        w.give_starting_item(data.item_kind(tool).unwrap()).unwrap();
    }
    w.spawn_monster(p(1), id).unwrap();
    w
}

fn new_game(seed: u64, id: &str, tool: Option<&str>) -> World<'static> {
    setup(fixture(), Wave::CURRENT, seed, id, tool)
}

fn kill(w: &mut World<'_>) {
    for _ in 0..200 {
        if w.monsters().is_empty() {
            return;
        }
        w.apply(Action::Step(Direction::East));
    }
    panic!("the monster lives");
}

fn body(w: &World<'_>) -> Corpse {
    w.corpses().next().expect("a body").clone()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> anyhow::Result<World<'static>> {
    fresh.restore_snapshot(&serde_json::from_value(saved)?, |_| Ok(empty(fixture())))?;
    Ok(fresh)
}

fn charges(w: &World<'_>, ids: &[u64], name: &str) -> u32 {
    ids.iter()
        .filter(|&&i| w.item_id(w.instance(i).unwrap().kind) == name)
        .map(|&i| u32::from(w.pack_charges(i).unwrap_or(1)))
        .sum()
}

fn names(w: &World<'_>, ids: &[u64]) -> Vec<String> {
    ids.iter()
        .map(|&id| w.item_id(w.instance(id).unwrap().kind).to_owned())
        .collect()
}

/// 2 kg, ratio 0.25, survival 5, tool 25, dexterity 8: BN keeps 55.5% of 450
/// to 550 g, so three or four cuts of 100 g, on the square of the worker as
/// in BN. Save before and after and get the same bytes and cuts.
#[test]
fn a_body_gives_bn_amounts_and_survives_a_reload() {
    let mut seen = [false; 2];
    for seed in 0..40 {
        let mut w = new_game(seed, "dead", Some("knife"));
        kill(&mut w);
        let saved = save(&w);
        let mut loaded = load(new_game(seed, "dead", Some("knife")), saved.clone()).unwrap();
        assert_eq!(save(&loaded), saved);
        let report = w.butcher(0, 5, &recipes()).unwrap();
        assert!(report.completed && !report.ruined && !report.mourned);
        let cuts = charges(&w, &report.produced, "meat");
        assert!((3..=4).contains(&cuts), "{cuts} {report:?}");
        seen[cuts as usize - 3] = true;
        assert!(report
            .produced
            .iter()
            .all(|&id| w.instance(id).unwrap().position == Some(p(0))));
        assert_eq!(loaded.butcher(0, 5, &recipes()).unwrap(), report);
        assert_eq!(save(&loaded), save(&w));
        assert_eq!(w.corpses().count(), 0);
    }
    assert_eq!(seen, [true; 2]);
}

/// BN finishes a body whose list is empty: the work takes its time and the
/// body goes, with no product.
#[test]
fn an_empty_list_still_takes_the_work() {
    let mut w = new_game(2, "empty", Some("knife"));
    kill(&mut w);
    let report = w.butcher(0, 5, &recipes()).unwrap();
    assert!(report.completed && report.produced.is_empty() && report.moves > 0);
    assert_eq!(w.corpses().count(), 0);
}

/// A blow far beyond the last hit point tears a body apart: it has all the
/// damage, is gibbed and cannot rise. With NOGIB no body is left, and the
/// death still counts and stays after a load.
#[test]
fn a_crushing_blow_tears_the_body_and_nogib_leaves_none() {
    let mut w = new_game(3, "frail", None);
    kill(&mut w);
    let torn = body(&w);
    assert_eq!((torn.damage, torn.gibbed, torn.pulped), (4000, true, true));
    assert_eq!(torn.revive_at, None);
    w.advance_time(7 * HOUR).unwrap();
    assert!(w.monsters().is_empty());
    let saved = save(&w);
    assert_eq!(
        save(&load(new_game(3, "frail", None), saved.clone()).unwrap()),
        saved
    );

    let mut w = new_game(3, "frail_nogib", None);
    kill(&mut w);
    assert_eq!((w.corpses().count(), w.kills()), (0, 1));
    let saved = save(&w);
    let loaded = load(new_game(3, "frail_nogib", None), saved.clone()).unwrap();
    assert_eq!(save(&loaded), saved);
    assert!(loaded.monsters().is_empty());
}

/// Pulping brings a body to the maximum damage, and a save keeps it.
#[test]
fn pulping_damages_the_body() {
    let mut w = new_game(4, "dead", None);
    kill(&mut w);
    assert!(body(&w).damage < 4000);
    w.pulp_corpse(0).unwrap();
    assert_eq!(body(&w).damage, 4000);
    let saved = save(&w);
    assert_eq!(
        save(&load(new_game(4, "dead", None), saved.clone()).unwrap()),
        saved
    );
}

/// No save can carry damage that the rules cannot make.
#[test]
fn forged_damage_is_refused() {
    let mut w = new_game(5, "dead", None);
    kill(&mut w);
    let saved = save(&w);
    let pointer = saved.to_string();
    assert!(pointer.contains("died_at"), "{pointer}");
    for (key, value) in [
        ("damage", json!(4001)),
        ("damage", json!(4000)),
        ("gibbed", json!(true)),
    ] {
        let mut forged = saved.clone();
        fn set(v: &mut Value, key: &str, value: &Value) {
            match v {
                Value::Object(map) => {
                    if map.contains_key("revive_at") && map.contains_key("died_at") {
                        map.insert(key.into(), value.clone());
                    }
                    map.values_mut().for_each(|v| set(v, key, value));
                }
                Value::Array(list) => list.iter_mut().for_each(|v| set(v, key, value)),
                _ => {}
            }
        }
        set(&mut forged, key, &value);
        assert_ne!(forged.to_string(), pointer);
        assert!(
            load(new_game(5, "dead", None), forged).is_err(),
            "{key} {value}"
        );
    }
}

/// The very bad spoon (BUTCHER -250, survival 0) ruins some bodies: nothing
/// comes of them and the body goes. Other seeds give a result.
#[test]
fn the_worst_tool_ruins_a_body() {
    let (mut ruined, mut fine) = (false, false);
    for seed in 0..80 {
        let mut w = new_game(seed, "dead", Some("spoon"));
        kill(&mut w);
        let report = w.butcher(0, 0, &recipes()).unwrap();
        assert_eq!(w.corpses().count(), 0);
        if report.ruined {
            assert!(report.produced.is_empty() && report.failed.is_empty());
            ruined = true;
        } else {
            fine = true;
        }
    }
    assert!(ruined && fine);
}

/// BN takes the best tool in reach, not only a carried one: here a knife
/// that the creature dropped on the square beside the survivor.
#[test]
fn the_best_tool_in_reach_counts() {
    let mut w = new_game(6, "dead", None);
    kill(&mut w);
    assert!(w.butcher_level(&recipes()).is_err());
    let mut w = new_game(6, "armed", None);
    kill(&mut w);
    assert_eq!(w.butcher_level(&recipes()).unwrap(), Some(25));
    assert!(w.butcher(0, 5, &recipes()).unwrap().completed);
}

/// A game of 0.209.0 keeps its bytes: no yield rules, no damage on a torn
/// body, and the old amount of the knife.
#[test]
fn an_earlier_game_is_unchanged() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = setup(fixture(), old, 7, "frail", Some("knife"));
    kill(&mut w);
    assert!(!w.yields_enabled());
    assert_eq!(
        (body(&w).damage, body(&w).gibbed, body(&w).pulped),
        (0, false, false)
    );
    let text = save(&w).to_string();
    for key in ["yield_rules", "gibbed"] {
        assert!(!text.contains(key), "{key}");
    }
    let report = w.butcher(0, 5, &recipes()).unwrap();
    // 50 + 5 x 5 + 25 = 100% of a quarter of 2 kg.
    assert_eq!(charges(&w, &report.produced, "meat"), 5);
    assert!(!report.mourned && report.failed.is_empty());
}

/// The wave must come before the lifecycle. A later wave leaves a game on the
/// old rules, and its save loads.
#[test]
fn a_late_wave_keeps_the_old_rules() {
    let make = || {
        let mut w = empty(fixture());
        w.enable_lifecycle(8).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.spawn_monster(p(1), "frail").unwrap();
        w
    };
    let mut w = make();
    kill(&mut w);
    assert!(!w.yields_enabled() && body(&w).damage == 0);
    let saved = save(&w);
    assert_eq!(save(&load(make(), saved.clone()).unwrap()), saved);
}

/// A real zombie (81.5 kg): BN gives meat 43-53, fat 17-21 and bone 20-24 at
/// survival 5 with tool 25 and dexterity 8, and all of it is tainted.
#[test]
fn a_zombie_gives_tainted_meat_by_weight() {
    let mut w = setup(
        real(),
        Wave::CURRENT,
        9,
        "mon_zombie",
        Some("knife_butcher"),
    );
    person(&mut w, 5);
    kill(&mut w);
    let (produced, _) = full(&mut w, 0);
    let got = names(&w, &produced);
    let count = |id: &str| got.iter().filter(|n| *n == id).count();
    let of = |id: &str| charges(&w, &produced, id);
    assert!(
        (43..=53).contains(&of("meat_tainted")),
        "{}",
        of("meat_tainted")
    );
    assert!(
        (17..=21).contains(&of("fat_tainted")),
        "{}",
        of("fat_tainted")
    );
    assert!(count("bone_tainted") > 0 && count("meat") == 0, "{got:?}");
}

/// A feral human leaves human flesh and weighs on the mind for two days:
/// -50 at the start, -70 after a second one. A hardened survivor is not
/// bothered. The mood stays after a reload.
#[test]
fn human_remains_weigh_on_the_mind() {
    let make = || {
        let mut w = empty(real());
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(real())).unwrap();
        let profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
        w.enable_training(&profile).unwrap();
        w.enable_lifecycle(10).unwrap();
        w.give_starting_item(real().item_kind("knife_butcher").unwrap())
            .unwrap();
        w.spawn_monster(p(1), "mon_feral_human_pipe").unwrap();
        w
    };
    let mut w = make();
    kill(&mut w);
    let mood = |w: &World<'_>| {
        let sources = w.training().unwrap().morale_sources();
        sources
            .iter()
            .find(|s| s.kind == "morale_butcher")
            .map(|s| s.points)
    };
    assert!(w.dreads_butchering(0));
    let (produced, _) = full(&mut w, 0);
    assert_eq!(mood(&w), Some(-50));
    let got = names(&w, &produced);
    assert!(got.iter().any(|n| n == "human_flesh"), "{got:?}");
    let saved = save(&w);
    let mut loaded = make();
    loaded
        .restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(save(&loaded), saved);
    w.spawn_monster(p(1), "mon_feral_human_pipe").unwrap();
    kill(&mut w);
    let slot = w.corpses().next().unwrap().slot;
    let (_, moves) = full(&mut w, slot);
    assert_eq!(mood(&w), Some(-70));
    // The clock runs from the start of the work, not from its end.
    w.advance_time(3 * HOUR - moves).unwrap();
    assert_eq!(mood(&w), Some(-70));
    w.advance_time(10 * 60 * SECOND).unwrap();
    assert!(mood(&w).unwrap() > -70);
    w.advance_time(46 * HOUR).unwrap();
    assert_eq!(mood(&w), None);
}

/// A death bleeds the blood of the species on its square.
#[test]
fn a_death_leaves_blood() {
    let mut w = empty(real());
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_lifecycle(11).unwrap();
    w.enable_death_effects().unwrap();
    w.enable_environment(Calendar::default(), 9).unwrap();
    w.spawn_monster(p(1), "mon_zombie").unwrap();
    kill(&mut w);
    assert!(w.field_at(p(1), FieldKind::Blood) > 0);
}

/// Only an IRRADIATED species gives a dose with its blows, and a game of the
/// last release gives none.
#[test]
fn an_irradiated_blow_leaves_a_dose() {
    let dose = |wave: Wave, id: &str| {
        (0..6)
            .map(|seed| {
                let mut w = empty(real());
                w.enable_wave(wave).unwrap();
                w.set_survivor(Survivor::new(real())).unwrap();
                w.enable_injuries().unwrap();
                w.seed_combat(seed);
                w.enable_combat().unwrap();
                w.enable_environment(Calendar::default(), 9).unwrap();
                w.enable_radiation(0).unwrap();
                w.spawn_monster(p(1), id).unwrap();
                for _ in 0..30 {
                    w.apply(Action::Wait);
                }
                let dose = w.exposure().unwrap().radiation;
                u32::from(dose)
            })
            .sum::<u32>()
    };
    assert!(dose(Wave::CURRENT, "mon_zombie_radiation_1") > 0);
    assert_eq!(dose(Wave::CURRENT, "mon_zombie"), 0);
    let old = Wave::of_release("0.209.0").unwrap();
    assert_eq!(dose(old, "mon_zombie_radiation_1"), 0);
}

/// The harvest list names the meat, not the flags of the species: a
/// poisonous animal whose list says meat gives plain meat.
#[test]
fn the_list_of_the_species_names_the_meat() {
    let mut w = new_game(12, "venomous", Some("knife"));
    kill(&mut w);
    let report = w.butcher(0, 5, &recipes()).unwrap();
    assert!(!report.produced.is_empty());
    assert!(names(&w, &report.produced).iter().all(|n| n == "meat"));
}

/// A cannibal, a psychopath and a sapiovore do not mind the work.
#[test]
fn some_minds_do_not_care() {
    for mind in ["CANNIBAL", "PSYCHOPATH", "SAPIOVORE"] {
        let mut w = empty(real());
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(real())).unwrap();
        let profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
        w.enable_training(&profile).unwrap();
        w.enable_mutations(&[mind]).unwrap();
        w.enable_lifecycle(13).unwrap();
        w.give_starting_item(real().item_kind("knife_butcher").unwrap())
            .unwrap();
        w.spawn_monster(p(1), "mon_feral_human_pipe").unwrap();
        kill(&mut w);
        assert!(!w.dreads_butchering(0), "{mind}");
        full(&mut w, 0);
        let sources = w.training().unwrap().morale_sources();
        assert!(sources.iter().all(|s| s.kind != "morale_butcher"), "{mind}");
    }
}

/// BN leaves a body only from the ordinary death function. The dancer of
/// mon_zombie_jackson has another one.
#[test]
fn only_an_ordinary_death_leaves_a_body() {
    let mut w = setup(real(), Wave::CURRENT, 14, "mon_zombie_jackson", None);
    kill(&mut w);
    assert_eq!((w.kills(), w.corpses().count()), (1, 0));
    let saved = save(&w);
    let mut loaded = empty(real());
    loaded.enable_wave(Wave::CURRENT).unwrap();
    loaded.enable_lifecycle(14).unwrap();
    loaded.spawn_monster(p(1), "mon_zombie_jackson").unwrap();
    loaded
        .restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(save(&loaded), saved);
}

/// The products carry the age of the body: a knife cannot turn old meat into
/// fresh meat. The dog lies for two hours before the cut.
#[test]
fn the_meat_is_as_old_as_the_body() {
    let mut w = empty(real());
    w.enable_wave(Wave::CURRENT).unwrap();
    person(&mut w, 5);
    w.enable_needs().unwrap();
    w.enable_lifecycle(15).unwrap();
    w.enable_corpse_decay().unwrap();
    w.give_starting_item(real().item_kind("knife_butcher").unwrap())
        .unwrap();
    w.spawn_monster(p(1), "mon_dog").unwrap();
    kill(&mut w);
    w.advance_time(2 * HOUR).unwrap();
    let (produced, _) = full(&mut w, 0);
    let meat = produced
        .iter()
        .find(|&&id| w.item_id(w.instance(id).unwrap().kind) == "meat")
        .expect("meat");
    assert!(w.food(*meat).unwrap().age_seconds >= 7200);
}

/// A fast creature irradiates within the first second, before a restore can
/// count a whole second. The dose must survive a save and a load, and so must
/// a later one.
#[test]
fn a_dose_from_a_blow_survives_a_reload() {
    let make = |seed| {
        let mut w = empty(fixture());
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(fixture())).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(seed);
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 9).unwrap();
        w.enable_radiation(0).unwrap();
        w.spawn_monster(p(1), "glowing").unwrap();
        w
    };
    let mut early = false;
    for seed in 0..6 {
        let mut w = make(seed);
        for step in [SECOND - 1, 3 * SECOND] {
            w.advance_time(step).unwrap();
            let saved = save(&w);
            assert_eq!(save(&load(make(seed), saved.clone()).unwrap()), saved);
            early |= step < SECOND && w.exposure().unwrap().radiation > 0;
        }
    }
    assert!(early, "no dose within the first second");
}

/// A blade that is part of the body is a tool only while it is extended. BN
/// gives it BUTCHER 22.
#[test]
fn an_extended_blade_is_a_butcher_tool() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let mut data = Catalog::load(&root()).unwrap();
        data.enable_implant_rules();
        data
    });
    let recipes = RecipeCatalog::load(&root()).unwrap();
    let mut w = empty(data);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_surgery(&["bio_power_storage", "bio_blade"], 100_000, 8)
        .unwrap();
    assert!(w.butcher_level(&recipes).is_err());
    w.set_bionic("bio_blade", true).unwrap();
    assert_eq!(w.butcher_level(&recipes).unwrap(), Some(22));
}
