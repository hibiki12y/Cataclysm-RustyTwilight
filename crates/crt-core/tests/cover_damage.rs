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
        {"type":"AMMO","id":"shell","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
            "damage":{"damage_type":"bullet","amount":30,"armor_penetration":20},
            "shot":{"count":8,"half_angle":30}},
        {"type":"AMMO","id":"soft","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
            "damage":{"damage_type":"bullet","amount":25,"armor_penetration":2},
            "effects":["NO_PENETRATE_OBSTACLES"]},
        {"type":"GENERIC","id":"stone","weight":"500 g","volume":"250 ml","bashing":30},
        {"type":"GENERIC","id":"net","weight":"500 g","volume":"250 ml","bashing":30,
            "flags":["NO_DAMAGE"]},
        {"type":"MONSTER","id":"plated","hp":120,"speed":100,"flags":["IMMOBILE"],
            "armor_bullet":30,"aggression":100,"melee_dice":1,"melee_dice_sides":1}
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
/// 24 penetration keeps 55, loses 10 penetration and hits the zombie behind.
/// The zombie is out of sight, so the shot cannot be aimed and some seeds miss.
#[test]
fn a_standing_door_is_shot_through() {
    let data = fixture(10);
    let mut hits = 0;
    for seed in 0..20 {
        let mut w = armed(&data, "..d...", Some(Wave::CURRENT), "rifle");
        w.spawn_monster(p(3), "dummy").unwrap();
        w.seed_combat(seed);
        assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
        assert_eq!(ground(&w, 2), "t_door");
        let report = w.ranged_report().unwrap();
        if report.path.contains(&p(3)) {
            assert_eq!(report.cover.as_ref().unwrap().effect, CoverEffect::Pierced);
        }
        hits += u32::from(w.monsters()[0].hp < 120);
    }
    assert!(hits > 0);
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
/// the next with 10 damage and 5 penetration less. Shot grading scales each
/// hit on its own square (`55 -> 62`, then `45 -> 38`).
#[test]
fn each_creature_takes_its_share_of_the_round() {
    let data = fixture(10);
    let mut w = armed(&data, "......", Some(Wave::CURRENT), "rifle");
    w.spawn_monster(p(1), "dummy").unwrap();
    w.spawn_monster(p(2), "dummy").unwrap();
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    let attacks = &w.combat_report().unwrap().attacks;
    let raw: Vec<_> = attacks.iter().map(|a| a.damage[0].raw).collect();
    assert_eq!(raw, [62, 38]);
}

/// Checks that the penetration that a body takes is gone: the round passes one
/// unarmored monster and arrives at an armored one with 45 damage and 19 of 24
/// penetration, so its armor of 30 stops 11, which shot grading on the second
/// square scales to 38 raw and 9 blocked.
#[test]
fn the_next_armor_meets_less_penetration() {
    let data = fixture(10);
    let mut w = armed(&data, "......", Some(Wave::CURRENT), "rifle");
    w.spawn_monster(p(1), "dummy").unwrap();
    w.spawn_monster(p(2), "plated").unwrap();
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    let row = &w.combat_report().unwrap().attacks[1].damage[0];
    assert_eq!((row.raw, row.blocked), (38, 9));
}

/// Checks a thrown net: it flies and is reported, and does no damage to the body
/// that it hits, as BN. The save of this game opens again.
#[test]
fn a_thrown_net_does_no_damage() {
    let data = fixture(10);
    let blank = || {
        let mut w = world(&data, "......", Some(Wave::CURRENT));
        w.spawn_monster(p(2), "dummy").unwrap();
        w
    };
    let mut hits = 0;
    for seed in 0..20 {
        let mut w = blank();
        w.seed_combat(seed);
        let net = take(&mut w, "net");
        let thrown = w.apply(Throw {
            id: net,
            target: p(2),
        });
        assert_eq!(thrown, Outcome::Thrown);
        assert_eq!(w.monsters()[0].hp, 120);
        let attacks = w.combat_report().map(|r| r.attacks.clone());
        hits += u32::from(
            attacks.is_some_and(|a| a.iter().any(|a| a.result == crt_core::HitResult::Hit)),
        );
        load(blank(), &save(&w)).unwrap();
    }
    assert!(hits > 0);
}

/// Checks that the cover data binds a world without settlement rules too: its
/// save is refused when a reduction changed.
#[test]
fn a_world_without_settlement_is_bound_to_the_cover_values() {
    let (data, other) = (fixture(10), fixture(11));
    let bare = |data| {
        let spec: MapSpec = serde_json::from_value(json!({
            "fill_ter":"floor","rows":["..d..."],"terrain":{"d":"t_door"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w
    };
    let saved = save(&bare(&data));
    load(bare(&data), &saved).unwrap();
    assert!(load(bare(&other), &saved).is_err());
}

/// Checks that shot pellets fly as BN fires them: each at a point of its own in
/// the cone, so a pellet that goes beside a window at the target can break the
/// row of windows behind it.
#[test]
fn pellets_beside_the_target_fly_on() {
    let data = fixture(10);
    let rows = data_rows();
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"floor","rows":rows,"terrain":{"w":"t_window"}
    }))
    .unwrap();
    let mut behind = 0;
    for seed in 0..10 {
        let start = Point { x: 0, y: 4 };
        let mut w = World::new(spec.build(&data).unwrap(), start).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.seed_combat(seed);
        let near = Point { x: 1, y: 4 };
        let gun = w.place_single_by_id(near, "pistol").unwrap();
        w.apply(Pickup(gun));
        w.apply(ToggleInstance(gun));
        let shells = w.place_single_by_id(near, "shell").unwrap();
        w.apply(Pickup(shells));
        assert_eq!(w.apply(Reload), Outcome::Reloaded);
        assert_eq!(w.apply(Shoot(Point { x: 6, y: 4 })), Outcome::Fired);
        let broken = |y| w.map().at(Point { x: 8, y }).unwrap().terrain.id == "t_frame";
        behind += u32::from((0..9).any(|y| y != 4 && broken(y)));
    }
    assert!(behind > 0);
}

/// Two rows of windows, at columns 6 and 8.
fn data_rows() -> Vec<&'static str> {
    vec!["......w.w."; 9]
}

/// Checks a round that penetrates nothing through the whole flight: it breaks
/// the window that it strikes and the zombie behind it is never touched. A
/// round that deviates can go around the window, so those seeds say nothing.
#[test]
fn a_non_penetrating_round_does_not_fly_past_a_window() {
    let data = fixture(10);
    let mut struck = 0;
    for seed in 0..20 {
        let mut w = armed(&data, "..w...", Some(Wave::CURRENT), "soft");
        w.spawn_monster(p(3), "dummy").unwrap();
        w.seed_combat(seed);
        assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
        let path = &w.ranged_report().unwrap().path;
        if !path.contains(&p(2)) {
            continue;
        }
        assert_eq!(path.last(), Some(&p(2)), "seed {seed}");
        assert_eq!(ground(&w, 2), "t_frame", "seed {seed}");
        assert_eq!(w.monsters()[0].hp, 120, "seed {seed}");
        struck += 1;
    }
    assert!(struck > 0);
}
