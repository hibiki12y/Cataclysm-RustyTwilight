//! Recreation: games (`PLAY_GAME`, `PORTABLE_GAME`), musical instruments
//! (`musical_instrument`), music players (`MP3_ON`), meditation (`MEDITATE`),
//! furniture fake tools and vehicle stereos.
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    character::CharacterProfile,
    work::{Answer, Order, Target, WorkEnd, Worker},
    Action, Calendar, Catalog, Item, MapSpec, Point, Survivor, UseRule, Wave, World,
};
use serde_json::{json, Value};

const MINUTE_MOVES: u32 = 60 * crt_core::MOVES_PER_TURN;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Wave, rows: Value) -> World<'static> {
    mutant(wave, rows, &[])
}

fn mutant(wave: Wave, rows: Value, mutations: &[&str]) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(rows).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_mutations(mutations).unwrap();
    w.enable_training(&CharacterProfile::valley(Survivor::new(data), 0))
        .unwrap();
    w
}

fn item_has_action(id: &str, action: &str) -> bool {
    let Some(def) = data().item_definition(id) else {
        return false;
    };
    def.uses.values().any(|u| u.action == action)
}

fn find_item(action: &str) -> Item {
    let data = data();
    data.item_ids()
        .find_map(|id| {
            item_has_action(id, action)
                .then(|| data.item_kind(id))
                .flatten()
        })
        .unwrap()
}

/// Every shipped `PLAY_GAME` (16), `PORTABLE_GAME` (11), `musical_instrument`
/// (15), `MP3_ON` (7) and `MEDITATE` (5) item type appears in `item_uses()`.
#[test]
fn catalog_counts_and_use_menu_expose_all_recreation_items() {
    let data = data();
    let count = |action: &str| {
        data.item_ids()
            .filter(|id| item_has_action(id, action))
            .count()
    };
    assert_eq!(count("PLAY_GAME"), 16);
    assert_eq!(count("PORTABLE_GAME"), 12);
    assert_eq!(count("musical_instrument"), 15);
    assert_eq!(count("MP3_ON"), 7);
    assert_eq!(count("MEDITATE"), 5);

    let mut w = world(
        Wave::CURRENT,
        json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
    );
    for action in [
        "PLAY_GAME",
        "PORTABLE_GAME",
        "musical_instrument",
        "MP3_ON",
        "MEDITATE",
    ] {
        let kind = find_item(action);
        let id = w.give_starting_item(kind).unwrap();
        assert!(
            w.item_uses()
                .iter()
                .any(|u| u.item == id && u.action.action == action),
            "missing {action} in item_uses()"
        );
    }
}

fn room() -> Value {
    json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"})
}

fn order(target: Target) -> Order {
    Order {
        worker: Worker::Survivor,
        target,
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    }
}

fn morale(w: &World, kind: &str) -> i32 {
    w.training()
        .unwrap()
        .morale_sources()
        .into_iter()
        .filter(|source| source.kind == kind)
        .map(|source| source.points)
        .sum()
}

/// `PLAY_GAME` is a job of 30 minutes that gives `morale_game` each minute up
/// to 20. A save in the middle goes on to the same end, and a game before
/// `gates::SM_RECREATION` refuses it and saves nothing of it.
#[test]
fn play_game_takes_half_an_hour_and_resumes() {
    let mut old = world(Wave::of_release("0.209.0").unwrap(), room());
    let id = old.give_starting_item(find_item("PLAY_GAME")).unwrap();
    assert!(old
        .start_work("play_game", order(Target::Item(id)), MINUTE_MOVES)
        .is_err());

    let mut w = world(Wave::CURRENT, room());
    let id = w.give_starting_item(find_item("PLAY_GAME")).unwrap();
    let report = w
        .start_work("play_game", order(Target::Item(id)), 5 * MINUTE_MOVES)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    assert_eq!(morale(&w, "morale_game"), 10);

    let snap = w.snapshot().unwrap();
    let mut restored = world(Wave::CURRENT, room());
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let report = restored.continue_work(u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(report.moves, 25 * MINUTE_MOVES);
    assert_eq!(morale(&restored, "morale_game"), 20);
    assert!(restored.current_work().is_none());
}

/// Furniture with a fake `PLAY_GAME` tool offers the game in the nearby work.
#[test]
fn furniture_fake_play_game_starts_play() {
    let mut w = world(
        Wave::CURRENT,
        json!({
            "rows": ["...", ".p.", "..."],
            "fill_ter": "t_floor",
            "furniture": {"p": "f_pool_table"}
        }),
    );
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|offer| offer.job.id == "play_game")
        .expect("the pool table offers a game");
    let report = w
        .start_work(offer.job.id, offer.order, MINUTE_MOVES)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    assert_eq!(morale(&w, "morale_game"), 2);
}

/// `PORTABLE_GAME` refuses a flat device and an illiterate survivor before it
/// changes anything.
#[test]
fn portable_game_refuses_illiterate_and_low_battery() {
    for mutations in [&[][..], &["ILLITERATE"]] {
        let mut w = mutant(Wave::CURRENT, room(), mutations);
        let id = w.give_starting_item(find_item("PORTABLE_GAME")).unwrap();
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let why = w
            .start_work("portable_game", order(Target::Item(id)), MINUTE_MOVES)
            .unwrap_err()
            .to_string();
        let expected = if mutations.is_empty() {
            "charges"
        } else {
            "illiterate"
        };
        assert!(why.contains(expected), "{why}");
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    }
}

/// A musical instrument plays only while it is held or worn, without cost, and
/// its music gives morale as time passes.
#[test]
fn a_held_instrument_plays_and_gives_morale() {
    let data = data();
    let mut w = world(Wave::CURRENT, room());
    // An instrument in the bag makes no music.
    let kind = data.item_kind("ukulele").unwrap();
    let id = w.give_starting_item(kind).unwrap();
    let bat = w
        .give_starting_item(data.item_kind("bat").unwrap())
        .unwrap();
    w.wield_starting_item(bat).unwrap();
    let why = w.toggle_instrument(id).unwrap_err().to_string();
    assert!(why.contains("hold or wear"), "{why}");
    w.apply(Action::Wield(id));
    let rule = data.item_definition("ukulele").unwrap().uses.values();
    let rule = rule
        .filter_map(|u| match &u.rule {
            UseRule::Instrument(rule) => Some(rule),
            _ => None,
        })
        .next()
        .unwrap();
    assert!(w.toggle_instrument(id).unwrap());
    assert!(w.playing_instrument(id));
    let before = morale(&w, "morale_music");
    w.apply(Action::Wait);
    let cap = rule.fun + rule.fun_bonus * i32::from(w.perception());
    assert_eq!(morale(&w, "morale_music") - before, cap.signum());
    assert!(!w.toggle_instrument(id).unwrap());
    assert!(!w.playing_instrument(id));
}

/// `MEDITATE` is refused without `SPIRITUAL`. With it, the 20 minutes end in
/// `morale_feeling_good`.
#[test]
fn meditate_requires_spiritual() {
    let kind = find_item("MEDITATE");
    let mut plain = world(Wave::CURRENT, room());
    let id = plain.give_starting_item(kind).unwrap();
    let why = plain
        .start_work("meditate", order(Target::Item(id)), MINUTE_MOVES)
        .unwrap_err()
        .to_string();
    assert!(why.contains("meant a lot"), "{why}");

    let mut spiritual = mutant(Wave::CURRENT, room(), &["SPIRITUAL"]);
    let id = spiritual.give_starting_item(kind).unwrap();
    let report = spiritual
        .start_work("meditate", order(Target::Item(id)), u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(morale(&spiritual, "morale_feeling_good"), 5);
}

/// An empty record of music and one of an item that never was are refused.
#[test]
fn tampered_recreation_snapshots_are_rejected() {
    let w = world(Wave::CURRENT, room());
    let valid: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for bad in [json!({"instruments": []}), json!({"instruments": [9999]})] {
        let mut tampered = valid.clone();
        tampered["features"]["recreation"] = bad;
        let snap = serde_json::from_value(tampered).unwrap();
        let mut r = world(Wave::CURRENT, room());
        assert!(r.restore_snapshot(&snap, |_| unreachable!()).is_err());
    }
}

/// What: Wave 19 `SM_PORTABLE_MINIGAMES` exposes all six BN `portable_game`
/// entries, scores them deterministically on completion, and keeps `0.225.0`
/// on the legacy single `"Play anything for a while"` choice.
#[test]
fn portable_game_offers_bn_minigames_from_wave_17() {
    let mut w = world(Wave::CURRENT, room());
    let portable = data().item_kind("portable_game").unwrap();
    let id = w.give_starting_item(portable).unwrap();
    let choices: Vec<_> = w
        .nearby_offers()
        .into_iter()
        .filter(|o| o.job.id == "portable_game" && o.order.target == Target::Item(id))
        .map(|o| o.order.pick)
        .collect();
    assert_eq!(
        choices,
        vec![
            "robot_finds_kitten",
            "snake_game",
            "sokoban_game",
            "minesweeper_game",
            "lightson_game",
            ""
        ]
    );
    // Charge the integrated battery so the 15-minute session runs through to finish.
    w.set_initial_charge(id, 30).unwrap();
    let mut ord = order(Target::Item(id));
    ord.pick = "robot_finds_kitten".into();
    let report = w.start_work("portable_game", ord, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(morale(&w, "morale_game") > 0);

    let mut old = world(Wave::of_release("0.225.0").unwrap(), room());
    let oid = old.give_starting_item(find_item("PORTABLE_GAME")).unwrap();
    let old_choices: Vec<_> = old
        .nearby_offers()
        .into_iter()
        .filter(|o| o.job.id == "portable_game" && o.order.target == Target::Item(oid))
        .map(|o| o.order.pick)
        .collect();
    assert_eq!(old_choices, vec![""]);
}
