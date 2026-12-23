//! Shots that break and pass cover, through the public aim, shoot, throw and
//! snapshot paths.

use crt_core::{
    Action::{Aim, Pickup, Reload, Shoot, Throw, ToggleInstance},
    Calendar, Catalog, CoverEffect, CoverKind, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn fixture(door_takes: u16) -> Catalog {
    let tile = |id: &str, cost: u16, flags: Value, bash: Value| {
        let mut t =
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags});
        if !bash.is_null() {
            t["bash"] = bash;
        }
        t
    };
    let cover = |min: u16, max: u16, to: &str, r: [u16; 2], threshold: u16| {
        json!({"str_min":min,"str_max":max,"ter_set":to,
            "ranged":{"reduction":r,"destroy_threshold":threshold}})
    };
    let see = || json!(["TRANSPARENT", "FLAT"]);
    let ammo = |id: &str, amount: u16, pen: u16| {
        json!({"type":"AMMO","id":id,"ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
            "damage":{"damage_type":"bullet","amount":amount,"armor_penetration":pen}})
    };
    let rows = json!([
        tile("floor", 2, see(), Value::Null),
        tile("t_frame", 2, see(), Value::Null),
        tile("t_window", 0, see(), cover(3, 6, "t_frame", [1, 3], 3)),
        tile("t_door", 0, json!([]), cover(10, 80, "floor", [door_takes, door_takes], 80)),
        tile("t_bin", 2, json!(["TRANSPARENT", "NOITEM"]), Value::Null),
        {"type":"MONSTER","id":"dummy","hp":120,"speed":100,"flags":["IMMOBILE"],
            "aggression":100,"melee_dice":1,"melee_dice_sides":1},
        {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
            "skill":"pistol","bashing":2,"dispersion":0,"sight_dispersion":0,"recoil":0,
            "range":14,"reload":80},
        ammo("round", 25, 2),
        ammo("rifle", 55, 24),
        {"type":"GENERIC","id":"stone","weight":"500 g","volume":"250 ml","bashing":30}
    ]);
    Catalog::from_json(&rows.to_string()).unwrap()
}

/// `w` is a window, `d` a door and `n` a square that keeps no item.
fn world<'a>(data: &'a Catalog, row: &str, wave: Option<Wave>) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"floor","rows":[row, ".".repeat(row.len())],
        "terrain":{"w":"t_window","d":"t_door","n":"t_bin"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.seed_combat(42);
    w
}

fn take(w: &mut World<'_>, name: &str) -> u64 {
    let id = w.place_single_by_id(p(1), name).unwrap();
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    id
}

fn armed<'a>(data: &'a Catalog, row: &str, wave: Option<Wave>, ammo: &str) -> World<'a> {
    let mut w = world(data, row, wave);
    let gun = take(&mut w, "pistol");
    assert!(matches!(w.apply(ToggleInstance(gun)), Outcome::Wielded(_)));
    take(&mut w, ammo);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    w
}

fn steady(w: &mut World<'_>, target: Point) {
    for _ in 0..70 {
        if w.shot_preview(target).unwrap().aim_cost == 0 {
            return;
        }
        assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
    }
    panic!("sights did not converge");
}

fn ground(w: &World<'_>, x: u16) -> String {
    w.map().at(p(x)).unwrap().terrain.id.clone()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load<'a>(mut fresh: World<'a>, saved: &Value) -> anyhow::Result<World<'a>> {
    let saved = serde_json::from_value(saved.clone())?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

/// Checks that a round breaks a window and hits the zombie behind it: the
/// survivor shoots once through the public action, then the report names the
/// broken window.
#[test]
fn a_shot_breaks_a_window_and_hits_what_is_behind() {
    let data = fixture(10);
    let mut w = armed(&data, "..w...", Some(Wave::CURRENT), "round");
    w.spawn_monster(p(3), "dummy").unwrap();
    let preview = w.shot_preview(p(3)).unwrap();
    assert_eq!((preview.blocked_at, preview.cover_at), (None, Some(p(2))));
    assert_eq!(w.shot_path(p(3)), [p(1), p(2), p(3)]);
    steady(&mut w, p(3));
    assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
    assert_eq!(ground(&w, 2), "t_frame");
    assert!(w.monsters()[0].hp < 120);
    let report = w.ranged_report().unwrap();
    let hit = report.cover.as_ref().unwrap();
    assert_eq!(
        (hit.at, hit.kind, hit.id.as_str(), hit.effect),
        (p(2), CoverKind::Terrain, "t_window", CoverEffect::Broken)
    );
    assert_eq!(w.cover_name(hit), Some("t_window"));
}

/// Checks that a door that stands is still shot through: a 55 damage round with
/// 24 penetration keeps 55 and loses 10 penetration, and hits the zombie.
#[test]
fn a_standing_door_is_shot_through() {
    let data = fixture(10);
    let mut w = armed(&data, "..d...", Some(Wave::CURRENT), "rifle");
    w.spawn_monster(p(3), "dummy").unwrap();
    // The zombie is out of sight, so the shot is not aimed.
    assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
    assert_eq!(ground(&w, 2), "t_door");
    let report = w.ranged_report().unwrap();
    assert_eq!(report.cover.as_ref().unwrap().effect, CoverEffect::Pierced);
    assert!(report.path.contains(&p(3)));
}

/// A world as a save expects it: nothing done, the zombie in place.
fn untouched(data: &Catalog, wave: Option<Wave>) -> World<'_> {
    let mut w = world(data, "..w...", wave);
    w.spawn_monster(p(3), "dummy").unwrap();
    w
}

/// Checks a save in the middle of the new behaviour: after a shot broke the
/// window the game is restored and both games shoot on alike. A save whose
/// cover report does not fit is refused.
#[test]
fn a_cover_report_survives_a_save_and_is_checked() {
    let data = fixture(10);
    let blank = || untouched(&data, Some(Wave::CURRENT));
    let mut w = armed(&data, "..w...", Some(Wave::CURRENT), "round");
    w.spawn_monster(p(3), "dummy").unwrap();
    assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
    let saved = save(&w);
    let mut resumed = load(blank(), &saved).unwrap();
    assert_eq!(save(&resumed), saved);
    assert_eq!(w.apply(Shoot(p(3))), resumed.apply(Shoot(p(3))));
    assert_eq!(save(&resumed), save(&w));

    let report = saved.to_string();
    assert!(report.contains(r#""cover":{"#), "{report}");
    for (from, to) in [
        (r#""id":"t_window""#, r#""id":"t_nothing""#),
        (r#""at":{"x":2,"y":0}"#, r#""at":{"x":5,"y":1}"#),
    ] {
        let broken = serde_json::from_str(&report.replacen(from, to, 1)).unwrap();
        let Err(error) = load(blank(), &broken) else {
            panic!("a broken report was accepted");
        };
        assert!(
            format!("{error:#}").contains("invalid cover report"),
            "{error:#}"
        );
    }
}

/// Checks that a game from before the rules keeps its flight: the window stops
/// the shot and stands, nothing is added to the save, and it replays.
#[test]
fn an_earlier_campaign_stops_at_the_window() {
    let data = fixture(10);
    for wave in [None, Wave::of_release("0.209.0")] {
        let fresh = || armed(&data, "..w...", wave, "round");
        let mut w = fresh();
        w.spawn_monster(p(3), "dummy").unwrap();
        let preview = w.shot_preview(p(3)).unwrap();
        assert_eq!((preview.blocked_at, preview.cover_at), (Some(p(2)), None));
        assert_eq!(w.shot_path(p(3)), w.projectile_path(p(3)));
        assert_eq!(w.cover_rules().unwrap(), None);
        assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
        assert_eq!(ground(&w, 2), "t_window");
        assert_eq!(w.monsters()[0].hp, 120);
        let saved = save(&w);
        assert!(!saved.to_string().contains(r#""cover""#));
        assert_eq!(save(&load(untouched(&data, wave), &saved).unwrap()), saved);
    }
}

/// Checks that the cover data binds a new game: a changed reduction refuses its
/// save, while an earlier game does not read the values.
#[test]
fn changed_cover_values_refuse_a_save() {
    let data = fixture(10);
    let other = fixture(11);
    for (wave, refused) in [
        (Some(Wave::CURRENT), true),
        (Wave::of_release("0.209.0"), false),
    ] {
        let saved = save(&world(&data, "..d...", wave));
        assert_eq!(
            load(world(&other, "..d...", wave), &saved).is_err(),
            refused
        );
    }
}

/// Checks that a throw that cannot land undoes what it broke on the way: the
/// stone would break the window, keep half of its way and come down on the
/// third square, which keeps no item.
#[test]
fn a_refused_throw_leaves_the_window() {
    let data = fixture(10);
    let mut w = world(&data, "..wn......", Some(Wave::CURRENT));
    assert_eq!(w.shot_path(p(8)).len(), 8);
    let stone = take(&mut w, "stone");
    // A refused action drops the news of the pickup, and nothing else.
    w.clear_action_feedback();
    let before = save(&w);
    assert_eq!(
        w.apply(Throw {
            id: stone,
            target: p(8),
        }),
        Outcome::CannotThrow
    );
    assert_eq!(ground(&w, 2), "t_window");
    assert_eq!(save(&w), before);
}

/// Checks the price of a body: the round that passed one creature arrives at
/// the next with 10 damage and 5 penetration less.
#[test]
fn each_creature_takes_its_share_of_the_round() {
    let data = fixture(10);
    let mut w = armed(&data, "......", Some(Wave::CURRENT), "rifle");
    w.spawn_monster(p(1), "dummy").unwrap();
    w.spawn_monster(p(2), "dummy").unwrap();
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    let attacks = &w.combat_report().unwrap().attacks;
    let raw: Vec<_> = attacks.iter().map(|a| a.damage[0].raw).collect();
    assert_eq!(raw, [55, 45]);
}
