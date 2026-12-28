//! Integration tests for `w-interior` (`W02:interior`): curtains, door
//! peephole, light switches, player-written signs, and slot machines.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Answer, Target, WorkEnd},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

fn world(wave: Wave, rows: &[&str], at: Point) -> World<'static> {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {
            "c": "t_curtains",
            "d": "t_door_c",
            "w": "t_wall",
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), at).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w
}

/// Why: Tearing down curtains must replace `t_curtains` with
/// `t_window_domestic`, drop BN yields (4 nails, 2 sheets, 1 stick, 1 string),
/// and refresh senses so visibility changes immediately.
#[test]
fn curtains_tear_down_changes_terrain_and_drops_bn_yields() {
    let mut w = world(Wave::CURRENT, &["www", "w.c", "www"], Point { x: 1, y: 1 });
    let window = Point { x: 2, y: 1 };
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_curtains");

    w.tear_down_curtains(window).unwrap();
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_window_domestic");
    let count_of = |id: &str| {
        w.ground_instances_at(w.player())
            .filter(|it| w.item_id(it.kind) == id)
            .map(|it| w.item_units(it.id))
            .sum::<u32>()
    };
    assert_eq!(count_of("nail"), 4);
    assert_eq!(
        w.ground_instances_at(w.player())
            .filter(|it| w.item_id(it.kind) == "nail")
            .count(),
        1
    );
    assert_eq!(count_of("sheet"), 2);
    assert_eq!(count_of("stick"), 1);
    assert_eq!(count_of("string_36"), 1);
}

/// The one job of this kind on this square, run with an answer.
fn act(w: &mut World<'_>, job: &str, at: Point, answer: Answer) {
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == job && o.order.target == Target::Square(at))
        .unwrap_or_else(|| panic!("no {job}"));
    let mut order = offer.order;
    order.answer = answer;
    let report = w.start_work(job, order, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
}

fn furnished(wave: Wave) -> World<'static> {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["wwl", "s.P", "wdk"],
        "fill_ter": "t_floor",
        "terrain": {"w": "t_wall", "d": "t_door_c", "k": "t_slot_machine"},
        "furniture": {"s": "f_light_switch", "l": "f_olight_off", "P": "f_sign"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

const SWITCH: Point = Point { x: 0, y: 1 };
const LAMP: Point = Point { x: 2, y: 0 };
const SIGN: Point = Point { x: 2, y: 1 };
const DOOR: Point = Point { x: 1, y: 2 };
const SLOTS: Point = Point { x: 2, y: 2 };

/// Why: a written sign costs ink, is read back after a load and an empty
/// answer leaves it (BN `iexamine::sign`). How: write with a marker.
#[test]
fn a_written_sign_persists_and_costs_ink() {
    let mut w = furnished(Wave::CURRENT);
    let text = |t: &str| Answer::Text(t.into());
    let plan = |w: &World<'_>| {
        let all = w.nearby_offers().into_iter();
        all.filter(|o| o.job.id == "write_sign")
            .map(|o| o.plan)
            .next()
            .unwrap()
    };
    assert!(plan(&w).unwrap_err().en.contains("write with"));
    let kind = data().item_kind("permanent_marker").unwrap();
    let pen = w.give_starting_item(kind).unwrap();
    let ink = w.tool_charges(pen).unwrap();
    assert!(w.written_sign(SIGN).is_none());
    act(&mut w, "write_sign", SIGN, text(" Keep out! "));
    assert_eq!(w.written_sign(SIGN), Some("Keep out!"));
    assert_eq!(w.tool_charges(pen).unwrap(), ink - 1);
    let empty = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "write_sign");
    let mut order = empty.unwrap().order;
    order.answer = text("  ");
    assert!(w.start_work("write_sign", order, u32::MAX).is_err());

    let snap = w.snapshot().unwrap();
    let mut loaded = furnished(Wave::CURRENT);
    loaded.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(loaded.written_sign(SIGN), Some("Keep out!"));

    for bad in [
        json!({"entries": {}}),
        json!({"entries": {"valley": {"2,1": "bad\ntext"}}}),
        json!({"entries": {"valley": {"99,99": "far"}}}),
    ] {
        let mut tampered = serde_json::to_value(&snap).unwrap();
        tampered["features"]["signs"] = bad;
        let tampered = serde_json::from_value(tampered).unwrap();
        assert!(loaded
            .restore_snapshot(&tampered, |_| unreachable!())
            .is_err());
    }
}

/// Why: `PEEPHOLE` looks through a closed door from indoors without opening
/// it, a switch turns every lamp of its overmap tile into its own partner (BN
/// `toggle_lights`), and curtains open and close with the ordinary commands.
/// How: one room with all of them.
#[test]
fn peephole_and_light_switches() {
    let mut w = furnished(Wave::CURRENT);
    act(&mut w, "door_peephole", DOOR, Answer::None);
    assert_eq!(w.map().at(DOOR).unwrap().terrain.id, "t_door_c");
    let furn = |w: &World<'_>, p| w.map().at(p).unwrap().furniture.unwrap().id.clone();
    act(&mut w, "light_switch", SWITCH, Answer::None);
    assert_eq!(furn(&w, SWITCH), "f_light_switch_on");
    assert_eq!(furn(&w, LAMP), "f_olight");
    act(&mut w, "light_switch", SWITCH, Answer::None);
    assert_eq!(furn(&w, SWITCH), "f_light_switch");
    assert_eq!(furn(&w, LAMP), "f_olight_off");
}

/// Why: BN plays the slot machine with the account: $10 a game, paid out to
/// it, and no game without the money. How: many games, each with its own
/// dice although no time passes.
#[test]
fn the_slot_machine_plays_with_the_account() {
    let mut w = furnished(Wave::CURRENT);
    let offer = |w: &World<'_>| {
        let mut all = w.nearby_offers().into_iter();
        all.find(|o| o.job.id == "slot_machine").unwrap()
    };
    assert!(offer(&w).plan.unwrap_err().en.contains("$10"));
    w.set_bank_balance(1_000_000).unwrap();
    let mut wins = 0;
    for _ in 0..60 {
        let before = w.bank_balance();
        act(&mut w, "slot_machine", SLOTS, Answer::None);
        let won = w.bank_balance() - before + 1_000;
        assert!([0, 1_000, 5_000, 20_000, 300_000].contains(&won), "{won}");
        wins += i32::from(won > 0);
    }
    assert!((1..60).contains(&wins), "{wins}");
}

/// Why: released saves replay unchanged. How: the released wave offers none
/// of these jobs.
#[test]
fn an_older_campaign_has_no_interior_jobs() {
    let w = furnished(Wave::of_release("0.209.0").unwrap());
    let jobs = ["light_switch", "write_sign", "slot_machine"];
    assert!(w.nearby_offers().iter().all(|o| !jobs.contains(&o.job.id)));
}

/// What: smashing a sign clears its player-written text so a rebuilt sign
/// does not show stale graffiti, and an illiterate survivor sees a warning
/// note when planning to interact with a sign that has text. Why: BN
/// `delete_signage` runs on destruction and `iexamine::sign` warns
/// `ILLITERATE` players. How: write on `SIGN`, smash it, replace `f_sign`,
/// verify `written_sign` is `None`, and check the `Plan.note` for
/// `ILLITERATE`.
#[test]
fn smashing_a_sign_clears_text_and_illiterate_gets_warning() {
    let mut w = furnished(Wave::CURRENT);
    let strong = Survivor {
        strength: 20,
        ..Survivor::new(data())
    };
    w.set_survivor(strong).unwrap();
    w.enable_mutations(&["ILLITERATE"]).unwrap();
    let pen = data().item_kind("pen").unwrap();
    w.give_starting_item(pen).unwrap();
    act(&mut w, "write_sign", SIGN, Answer::Text("Hazard".into()));
    assert_eq!(w.written_sign(SIGN), Some("Hazard"));
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "write_sign" && o.order.target == Target::Square(SIGN))
        .unwrap();
    let note = offer.plan.unwrap().note.unwrap().en;
    assert!(note.contains("illiterate"), "{note}");
    for _ in 0..30 {
        if w.map().at(SIGN).unwrap().furniture.is_none() {
            break;
        }
        let _ = w.bash_at(SIGN);
    }
    assert!(w.map().at(SIGN).unwrap().furniture.is_none());
    assert_eq!(w.written_sign(SIGN), None);
    let saved = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert!(!saved.contains("Hazard"), "{saved}");
}

/// What: smashing a mapgen sign on a pre-wave-3 (`0.209.0`) save leaves
/// `site.erased` empty so the snapshot still reloads. Why: `settlement/save.rs`
/// rejects non-empty `site.erased` before `takedowns_open()`. How: build a
/// `0.209.0` world with `f_sign`, smash it, snapshot, and restore.
#[test]
fn smashing_a_sign_on_older_save_still_reloads() {
    let mut w = furnished(Wave::of_release("0.209.0").unwrap());
    let strong = Survivor {
        strength: 20,
        ..Survivor::new(data())
    };
    w.set_survivor(strong).unwrap();
    for _ in 0..30 {
        if w.map().at(SIGN).unwrap().furniture.is_none() {
            break;
        }
        let _ = w.bash_at(SIGN);
    }
    assert!(w.map().at(SIGN).unwrap().furniture.is_none());
    let snap = w.snapshot().unwrap();
    let mut fresh = furnished(Wave::of_release("0.209.0").unwrap());
    fresh.set_survivor(strong).unwrap();
    fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();
}
