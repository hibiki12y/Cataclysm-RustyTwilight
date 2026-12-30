//! The portal of the Central Lab and the end of the invasion, from BN
//! `iexamine::dimensional_portal` and `game::win`, with the data of the
//! checkout.

use crt_core::{
    character::{CharacterProfile, StartingItem},
    work::{Offer, WorkReport},
    Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HOME: Point = Point { x: 3, y: 3 };
const PORTAL: Point = Point { x: 4, y: 3 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A room with the portal beside the survivor and two more squares of it, one
/// just inside of the radius of five and one just outside.
fn world(release: Option<&str>, items: &[&str]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            ".............",
            ".............",
            ".............",
            "....P....PP..",
            ".............",
        ],
        "fill_ter": "t_floor",
        "terrain": {"P": "t_dimensional_portal"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    w.enable_wave(release.map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap()))
        .unwrap();
    w.seed_combat(1);
    // Two bombs weigh 46 kg.
    w.set_survivor(Survivor {
        strength: 14,
        ..Survivor::new(data())
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let gear = |id: &&str| StartingItem {
        id: (*id).to_owned(),
        count: 1,
        ..StartingItem::default()
    };
    let all: Vec<_> = ["bigback"].iter().chain(items).map(gear).collect();
    let profile: CharacterProfile = serde_json::from_value(json!({
        "scenario":"test","profession":"test","title":"test","female":false,"age":30,
        "cash":0,"start_day":0,"location":"test",
        "stats":{"strength":14,"dexterity":8,"intelligence":8,"perception":8},
        "traits":[],"skills":{},"items":all,
        "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
    }))
    .unwrap();
    w.equip_profile(&profile).unwrap();
    w.enable_training(&profile).unwrap();
    w
}

fn offers(w: &World<'_>) -> Vec<Offer> {
    w.examine_offers(PORTAL)
}

fn run(w: &mut World<'_>, job: &str, pick: &str) -> WorkReport {
    let offer = offers(w)
        .into_iter()
        .find(|o| o.job.id == job && o.order.pick == pick)
        .expect("an offer");
    w.start_work(job, offer.order, 1_000).unwrap()
}

/// The terrain of the three portal squares.
fn squares<'a>(w: &'a World<'_>) -> [&'a str; 3] {
    [4, 9, 10].map(|x| w.map().at(Point { x, y: 3 }).unwrap().terrain.id.as_str())
}

fn reopened(w: &World<'_>, items: &[&str]) -> World<'static> {
    let mut fresh = world(None, items);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!("one zone"))
        .unwrap();
    fresh
}

/// What: a carried mininuke closes the portal within five squares, is used up
/// and leaves the survivor alive in a game that goes on. Why: BN throws the
/// chosen item in, changes the terrain with `translate_radius` and wins without
/// any cost in time. How: throw the one of two bombs that ticks, look at the
/// squares, the bag, the clock and the words, then save, open and wait.
#[test]
fn a_mininuke_closes_the_portal_and_the_game_goes_on() {
    let items = ["mininuke", "mininuke_act"];
    let mut w = world(None, &items);
    assert_eq!(w.victory(), None);
    let bombs: Vec<_> = offers(&w)
        .into_iter()
        .filter(|o| o.job.id == "portal_close" && o.plan.is_ok())
        .map(|o| o.order.pick)
        .collect();
    assert_eq!(bombs.len(), 2, "each kind can be chosen: {bombs:?}");
    let start = w.elapsed_moves();
    let report = run(&mut w, "portal_close", "mininuke_act");
    let said: Vec<_> = report.said.iter().map(|s| s.en.as_str()).collect();
    let [said] = said[..] else {
        panic!("one sentence: {said:?}");
    };
    assert!(said.starts_with("You throw the armed ") && said.ends_with(" into the portal!"));
    assert_eq!(w.elapsed_moves(), start);
    assert_eq!(
        squares(&w),
        ["t_thconc_floor", "t_thconc_floor", "t_dimensional_portal"]
    );
    let left: Vec<_> = w
        .instances()
        .map(|it| w.item_definition(it.kind).unwrap().id.clone())
        .filter(|id| id.starts_with("mininuke"))
        .collect();
    assert_eq!(left, ["mininuke"]);
    assert!(offers(&w).is_empty(), "the floor offers nothing");
    let won = w.victory().expect("a victory");
    assert!(w.hp() > 0 && !won.sacrificed);

    let mut w = reopened(&w, &items);
    assert_eq!(w.victory(), Some(won));
    let took = w.seconds_to_victory();
    for _ in 0..5 {
        w.apply(Action::Wait);
    }
    assert!(w.elapsed_moves() > start);
    assert_eq!(
        w.seconds_to_victory(),
        took,
        "the time of the victory stays"
    );
}

/// What: without a bomb the line stays and says what is missing, and a bomb on
/// the floor does not count. Why: BN greys the entry out and looks only at what
/// the character carries. How: read the refusal and try to force the order.
#[test]
fn closing_the_portal_needs_a_carried_bomb() {
    let mut w = world(None, &["mininuke"]);
    let bomb = data().item_kind("mininuke").unwrap();
    let id = w.instances().find(|it| it.kind == bomb).unwrap().id;
    w.apply(Action::Drop {
        id,
        count: 1,
        position: HOME,
    });
    let offer = offers(&w)
        .into_iter()
        .find(|o| o.job.id == "portal_close")
        .unwrap();
    let reason = offer.plan.unwrap_err();
    assert_eq!(reason.en, "Requires a nuclear explosive");
    assert!(w.start_work("portal_close", offer.order, 1_000).is_err());
    assert_eq!(w.victory(), None);
}

/// What: the sacrifice takes every body part and closes the portal as well.
/// Why: BN sets all parts to no health and wins with a dead survivor. How: go
/// in without any bomb, look at the body and the squares and open the save.
#[test]
fn a_sacrifice_closes_the_portal_and_kills() {
    let mut w = world(None, &[]);
    run(&mut w, "portal_sacrifice", "");
    assert_eq!(w.hp(), 0);
    assert!(w.injuries().unwrap().parts().all(|(_, part)| part.hp == 0));
    assert_eq!(squares(&w)[0], "t_thconc_floor");
    assert!(w.victory().unwrap().sacrificed);
    let w = reopened(&w, &[]);
    assert!(w.hp() == 0 && w.victory().unwrap().sacrificed);
}

/// What: a save cannot claim a victory that is still to come. Why: the window
/// and the memorial count from this time. How: move the stored time behind the
/// clock and open the save.
#[test]
fn a_victory_in_the_future_is_refused() {
    let mut w = world(None, &["mininuke"]);
    run(&mut w, "portal_close", "mininuke");
    let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    saved["features"]["victory"]["at"] = json!(w.elapsed_moves() + 1);
    let saved = serde_json::from_value(saved).unwrap();
    let refused = world(None, &["mininuke"])
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap_err();
    assert!(format!("{refused:#}").contains("victory in the future"));
}

/// What: a game of 0.211.0 has no menu at the portal and no victory. Why: old
/// games keep the rules they began with. How: ask for the offers there.
#[test]
fn an_older_game_keeps_the_portal_without_a_menu() {
    let w = world(Some("0.211.0"), &["mininuke"]);
    assert!(offers(&w).is_empty());
}
