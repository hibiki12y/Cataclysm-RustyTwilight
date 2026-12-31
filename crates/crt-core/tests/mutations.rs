//! Runtime traits, mutagen and purification exercise the normal consume path.

use crt_core::{
    Action::{Consume, Step},
    Calendar, Catalog,
    Direction::East,
    MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}
fn fixture() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"terrain","id":"water","copy-from":"t_floor","move_cost":8,"flags":["SWIMMABLE","DEEP_WATER","WATER_CUBE","TRANSPARENT"]},
        {"type":"mutation","id":"step","types":["AGILE"],"changes_to":["sprint"],"category":["FAST"],"movecost_flatground_modifier":0.9},
        {"type":"mutation","id":"sprint","types":["AGILE"],"category":["FAST"],"prereqs":["step"],"movecost_flatground_modifier":0.7,"night_vision_range":5},
        {"type":"mutation","id":"gated","types":["AGILE"],"category":["FAST"],"prereqs":["step"],"prereqs2":["GILLS"],"speed_modifier":2},
        {"type":"mutation","id":"threshold","category":["FAST"],"threshreq":["impossible"],"speed_modifier":2},
        {"type":"mutation","id":"conflict","category":["FAST"],"cancels":["step","sprint"],"speed_modifier":2,"prereqs":["step"]},
        {"type":"mutation","id":"GILLS"},
        {"type":"mutation","id":"agile","dodge_modifier":1.25},
        {"type":"mutation","id":"clumsy","dodge_modifier":-0.75},
        {"type":"mutation","id":"waterlegs","movecost_swim_modifier":0.5,"movecost_obstacle_modifier":0.4,"attackcost_modifier":0.75},
        {"type":"mutation","id":"slow","metabolism_modifier":-0.5,"thirst_modifier":-0.5,"fatigue_modifier":-1},
        {"type":"mutation","id":"slower","metabolism_modifier":-0.8,"thirst_modifier":-1},
        {"type":"mutation","id":"fast","metabolism_modifier":0.2},
        {"type":"COMESTIBLE","id":"mutagen","comestible_type":"DRINK","phase":"liquid","weight":"250 g","volume":"250 ml","use_action":{"type":"mutagen","mutation_category":"FAST"}},
        {"type":"COMESTIBLE","id":"purifier","copy-from":"mutagen","use_action":"PURIFIER"},
        {"type":"GENERIC","id":"bottle","weight":"5 g","volume":"500 ml","container_data":{"contains":"500 ml","seals":true,"watertight":true}}
    ]).to_string()).unwrap())
}
fn bare(d: &Catalog, water: bool) -> World<'_> {
    let mut row = json!({"rows":["............"],"fill_ter":"t_floor"});
    if water {
        row["terrain"] = json!({"~":"water"});
        row["rows"] = json!([".~..........."]);
    }
    let spec: MapSpec = serde_json::from_value(row).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w.enable_mobility(0).unwrap();
    w
}
fn make(traits: &[&str]) -> World<'static> {
    let mut w = bare(fixture(), false);
    w.enable_mutations(traits).unwrap();
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn bottle(w: &mut World<'_>, vessel: &str, dose: &str, n: u16) -> u64 {
    let id = w.place_single_by_id(p(1), vessel).unwrap();
    let kind = w.map().catalog().item_kind(dose).unwrap();
    w.place_liquid(id, kind, n).unwrap();
    id
}

/// Empty trait lists must print the same zero as an unmodified survivor
/// on every supported compiler. Check both signs after the save is rebuilt.
#[test]
fn dodge_report_survives_reload() {
    let baseline = bare(fixture(), false).mutation_effects();
    for (ids, expected) in [
        (&[][..], 0.0_f32),
        (&["agile"], 1.25),
        (&["clumsy"], -0.75),
        (&["agile", "clumsy"], 0.5),
    ] {
        let w = make(ids);
        let mut restored = make(ids);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        for world in [&w, &restored] {
            let effects = world.mutation_effects();
            assert_eq!(effects.dodge_modifier.to_bits(), expected.to_bits());
            if ids.is_empty() {
                assert_eq!(
                    serde_json::to_vec(&effects).unwrap(),
                    serde_json::to_vec(&baseline).unwrap()
                );
            }
        }
    }
}

/// A starting character's running, speed, lifting, eyesight and appetite
/// should use BN values in movement previews and in the actual turn.
#[test]
fn real_starting_traits() {
    let d = real();
    let mut w = bare(d, false);
    let mut normal = w.clone();
    w.enable_mutations(&["FLEET", "QUICK", "NIGHTVISION3", "STRONGBACK", "LIGHTEATER"])
        .unwrap();
    assert_eq!(
        (
            w.speed(),
            w.movement_cost(100, false, false),
            w.movement_cost(150, false, false)
        ),
        (110, 85, 150)
    );
    assert!(!normal.can_see(p(10)) && w.can_see(p(10)));
    assert_eq!(w.load().capacity_mg, normal.load().capacity_mg * 135 / 100);
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.elapsed_moves(), 78);
    for who in [&mut w, &mut normal] {
        who.advance_time(360_000).unwrap();
    }
    assert!(w.needs().unwrap().hunger < normal.needs().unwrap().hunger);
}

/// Drink mutagen and purifier from real glass flasks. The chosen branch
/// must belong to the named category and purification leaves the flask.
#[test]
fn real_mutagen_and_purifier() {
    let d = real();
    let mut w = bare(d, false);
    w.enable_mutations(&[]).unwrap();
    let flask = bottle(&mut w, "flask_glass", "mutagen_beast", 1);
    assert!(matches!(w.apply(Consume(flask)), Outcome::Consumed(_)));
    assert!(w.contents(flask).is_none());
    assert_eq!(w.mutations().count(), 1);
    assert!(w.mutations().next().unwrap().category.contains("BEAST"));
    let c = bottle(&mut w, "flask_glass", "purifier", 1);
    w.apply(Consume(c));
    assert_eq!(w.mutations().count(), 0);
    assert!(w.instance(c).is_some() && w.contents(c).is_none());
}

/// Replace an inherited trait, validate it against its original profile
/// after saving and restore the weaker ancestor with one dose of purifier.
#[test]
fn upgrades_temporarily_replace_inborn_traits() {
    let start = || make(&["step"]);
    let mut w = start();
    let m = bottle(&mut w, "bottle", "mutagen", 2);
    let c = bottle(&mut w, "bottle", "purifier", 2);
    assert!(!w.can_see(p(6)));
    assert!(matches!(w.apply(Consume(m)), Outcome::Consumed(_)));
    assert_eq!(w.contents(m).unwrap().charges, 1);
    assert!(w.has_mutation("sprint") && !w.has_mutation("step") && w.can_see(p(6)));
    assert_eq!(w.movement_cost(100, false, false), 70);
    let mut resumed = start();
    resumed
        .restore_snapshot(
            &serde_json::from_value(save(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    for who in [&mut w, &mut resumed] {
        who.apply(Consume(c));
        who.apply(Consume(c));
        assert!(who.has_mutation("step") && !who.has_mutation("sprint"));
        assert_eq!(who.movement_cost(100, false, false), 90);
        assert!(!who.can_see(p(6)) && who.remembered(p(6)).is_some());
        who.apply(Consume(m));
    }
    assert_eq!(save(&w), save(&resumed));
}

/// What: the world option `canmutprofmut` lets a purifier remove a starting trait.
/// Why: BN defaults to protecting starting traits from purifiers, but exposes
/// `canmutprofmut` so players can allow cancelling them.
/// How: consume a purifier in a `canmutprofmut=true` world vs a default world and
/// check both removal and save/restore parity.
#[test]
fn starting_traits_change_where_the_world_allows_it() {
    let mut setup = crt_core::setup::WorldSetup::default();
    setup.set_option("canmutprofmut", "true").unwrap();
    let open = fixture().for_world(&setup).unwrap();
    for (data, kept) in [(&open, false), (fixture(), true)] {
        let start = || {
            let mut w = bare(data, false);
            w.enable_mutations(&["step"]).unwrap();
            w
        };
        let mut w = start();
        assert!(w.has_mutation("step"));
        let dose = bottle(&mut w, "bottle", "purifier", 1);
        w.apply(Consume(dose));
        assert_eq!(w.has_mutation("step"), kept);
        let mut resumed = start();
        resumed
            .restore_snapshot(
                &serde_json::from_value(save(&w)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(resumed.has_mutation("step"), kept);
        assert_eq!(save(&w), save(&resumed));
    }
}

/// Mutation state is optional. A disabled or late-activated world keeps its
/// original rules even when a mutagen is already a valid drink.
#[test]
fn legacy_consumption_is_unchanged() {
    let mut w = bare(fixture(), false);
    assert!(w.enable_mutations(&["bad"]).is_err());
    assert!(w.enable_mutations(&["step", "step"]).is_err());
    let m = bottle(&mut w, "bottle", "mutagen", 1);
    assert!(matches!(w.apply(Consume(m)), Outcome::Consumed(_)));
    assert!(w.enable_mutations(&[]).is_err());
    assert!(!w.mutations_enabled() && save(&w).get("mutations").is_none());
}

/// The lowest and highest appetite adjustments combine. Two reductions
/// must not add twice, and zero thirst and fatigue rates should stay zero.
#[test]
fn metabolic_extremes() {
    let mut w = make(&["slow", "slower", "fast"]);
    assert!((w.mutation_effects().metabolism_modifier + 0.6).abs() < 0.0001);
    w.advance_time(360_000).unwrap();
    let n = w.needs().unwrap();
    assert_eq!((n.thirst, n.fatigue), (0, 0));
    assert!((136..=148).contains(&n.hunger));
}

/// Gills prevent oxygen use in a submerged tile. Obstacle modifiers have a
/// minimum even when the same trait makes swimming and attacking cheaper.
#[test]
fn gills_and_aquatic_movement() {
    let mut w = bare(fixture(), true);
    let mut normal = w.clone();
    w.enable_mutations(&["GILLS", "waterlegs"]).unwrap();
    assert_eq!(w.swim_cost().unwrap(), normal.swim_cost().unwrap() / 2);
    assert_eq!(w.movement_cost(160, false, false), 100);
    assert_eq!(w.attack_cost(), normal.attack_cost() * 3 / 4);
    for who in [&mut w, &mut normal] {
        who.apply(Step(East));
        who.advance_time(4800).unwrap();
    }
    assert_eq!(w.oxygen(), Some(46));
    assert_eq!(normal.oxygen(), Some(0));
    assert!(normal.hp() < w.hp());
}

/// Recompute each acquired branch in order, rejecting changed ancestry,
/// missing conditions and extra duplicate mutations before adopting a save.
#[test]
fn invalid_chain_rejected_atomically() {
    let start = || make(&["step"]);
    let mut w = start();
    let m = bottle(&mut w, "bottle", "mutagen", 1);
    w.apply(Consume(m));
    for acquired in [
        json!(["gated"]),
        json!(["sprint", "sprint"]),
        json!(["threshold"]),
        json!(["conflict"]),
        json!(["unknown"]),
    ] {
        let mut edited = save(&w);
        edited["mutations"]["acquired"] = acquired;
        let mut fresh = start();
        let before = save(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(before, save(&fresh));
    }
}

#[path = "mutations/abilities.rs"]
mod abilities;
#[path = "mutations/body_powers.rs"]
mod body_powers;
#[path = "mutations/progression.rs"]
mod progression;

#[path = "mutations/natural.rs"]
mod natural;
#[path = "mutations/purification.rs"]
mod purification;
#[path = "mutations/spawn_powers.rs"]
mod spawn_powers;
#[path = "mutations/traits.rs"]
mod traits;
