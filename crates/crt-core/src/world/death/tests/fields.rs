//! Compare native death combinations on clear ground and behind cover.
use super::*;
use crate::{
    Calendar,
    FieldKind::{self, *},
};

const AT: Point = Point { x: 11, y: 11 };
const SIDE: u16 = 23;

fn points() -> impl Iterator<Item = Point> {
    (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
}

fn clearing(wall: impl Fn(Point) -> bool, seed: u64, effects: bool) -> World<'static> {
    let data = checkout();
    let cells = points()
        .map(|p| Cell {
            terrain: data
                .terrain(if wall(p) { "t_wall" } else { "t_dirt" })
                .unwrap(),
            furniture: None,
        })
        .collect();
    let mut w = World::new(
        Map::from_cells(data, SIDE, SIDE, cells),
        Point { x: 1, y: 1 },
    )
    .unwrap();
    w.enable_environment(Calendar::new(0, 12, 30).unwrap(), seed)
        .unwrap();
    w.enable_lifecycle(5).unwrap();
    if effects {
        w.enable_death_effects().unwrap();
    }
    w
}

fn single(id: &str, seed: u64, effects: bool) -> World<'static> {
    let mut w = clearing(|_| false, seed, effects);
    w.spawn_monster(AT, id).unwrap();
    w
}

fn total(w: &World, kind: FieldKind) -> u16 {
    points().map(|p| u16::from(w.field_at(p, kind))).sum()
}

/// Real acid monsters use NORMAL in both orders and in inherited extensions.
/// The two bodyless kinds should still leave the same three units of acid.
#[test]
fn acid_and_a_body_are_independent_outcomes() {
    for (name, count) in [
        ("mon_zombie_acidic", 1),
        ("mon_ant_acid", 1),
        ("mon_wasp_mega_acid", 1),
        ("mon_zombie_acid_spawner", 1),
        ("mon_zombie_soldier_acid_1", 1),
        ("mon_player_blob", 0),
        ("mon_unstable_grub", 0),
    ] {
        let mut w = single(name, 7, true);
        assert!(w.kill_monster(0));
        assert_eq!(w.corpses().count(), count, "{name}");
        assert_eq!(w.field_at(AT, Acid), 3, "{name}");
        assert_eq!(total(&w, Acid), 3);
        resume(single(name, 7, true), &w);
    }
}

/// Dying spores, projections and melting monsters have no general corpse.
/// The NORMAL entry on a fungaloid must survive the fungal death marker.
#[test]
fn disappearing_creatures_and_mixed_fungal_deaths() {
    for (id, n) in [
        ("mon_spore", 0),
        ("mon_hologram", 0),
        ("debug_mon", 0),
        ("mon_fungal_blossom", 0),
        ("mon_fungaloid", 1),
    ] {
        let mut w = single(id, 7, true);
        assert!(w.kill_monster(0));
        assert_eq!(w.corpses().count(), n, "{id}");
        assert_eq!(w.kills(), 1);
        resume(single(id, 7, true), &w);
    }
}

/// Every open-air burst has a finite yield, a dense source and an
/// independent random stream. Reload before comparing the next action.
#[test]
fn open_ground_uses_the_species_yield_without_advancing_combat_or_weather() {
    for (name, kind, peak, range, bodies) in [
        ("mon_zombie_smoker", Smoke, 3, 150..=175, 0),
        ("mon_zombie_fiend", Smoke, 3, 150..=175, 1),
        ("mon_zombie_gasbag", ToxicGas, 3, 150..=175, 0),
        ("mon_zombie_gasbag_fungus", FungalHaze, 1, 60..=100, 0),
        ("mon_boomer", Bile, 1, 14..=16, 0),
        ("mon_boomer_huge", Bile, 2, 28..=32, 0),
    ] {
        for seed in [0, 1, 42, u64::MAX] {
            let mut w = single(name, seed, true);
            let rolls = (w.hit_rolls, w.drop_rolls);
            let weather = serde_json::to_value(w.snapshot().unwrap()).unwrap()["environment"]
                ["rolls"]
                .clone();
            assert!(weather.is_number());
            assert!(w.kill_monster(0));
            assert_eq!(w.corpses().count(), bodies, "{name}");
            assert_eq!(w.field_at(AT, kind), peak, "{name}");
            assert!(range.contains(&total(&w, kind)), "{name}");
            assert_eq!(rolls, (w.hit_rolls, w.drop_rolls));
            assert_eq!(
                serde_json::to_value(w.snapshot().unwrap()).unwrap()["environment"]["rolls"],
                weather
            );
            let restored = resume(single(name, seed, true), &w);
            assert_eq!(total(&w, kind), total(&restored, kind));
        }
    }
}

/// A wall moves the same gas into the open half. Closing all four
/// cardinal exits must also seal diagonal gaps and limit the yield.
#[test]
fn a_cloud_cannot_jump_a_wall_or_squeeze_between_two_closed_faces() {
    let mut free = single("mon_zombie_gasbag", 76, true);
    assert!(free.kill_monster(0));
    assert!(free.field_at(Point { x: 13, y: 11 }, ToxicGas) > 0);
    let mut wall = clearing(|p| p.x == 12, 76, true);
    wall.spawn_monster(AT, "mon_zombie_gasbag").unwrap();
    assert!(wall.kill_monster(0));
    assert_eq!(total(&wall, ToxicGas), total(&free, ToxicGas));
    assert!(points()
        .filter(|p| p.x >= 12)
        .all(|p| wall.field_at(p, ToxicGas) == 0));
    let mut sealed = clearing(|p| p.x.abs_diff(AT.x) + p.y.abs_diff(AT.y) == 1, 76, true);
    sealed.spawn_monster(AT, "mon_zombie_gasbag").unwrap();
    sealed.add_field(AT, ToxicGas, 2).unwrap();
    assert!(sealed.kill_monster(0));
    assert_eq!(sealed.field_at(AT, ToxicGas), 3);
    assert_eq!(total(&sealed, ToxicGas), 3);
}

/// A second release may fill a cloud to three. Snapshot between the
/// kills, then require the same distribution on both sides of the reload.
#[test]
fn overlapping_bursts_keep_their_own_yield_and_replay_from_the_midpoint() {
    let pair = || {
        let mut w = single("mon_zombie_smoker", 33, true);
        w.spawn_monster(Point { x: 12, y: 10 }, "mon_zombie_smoker")
            .unwrap();
        w.add_field(AT, Smoke, 2).unwrap();
        w
    };
    let mut w = pair();
    assert!(w.kill_monster(0));
    let first = total(&w, Smoke);
    assert!((152..=177).contains(&first));
    assert_eq!(w.field_at(AT, Smoke), 3);
    let mut restored = resume(pair(), &w);
    assert!(w.kill_monster(0));
    assert!(restored.kill_monster(0));
    assert!((150..=175).contains(&(total(&w, Smoke) - first)));
    assert_eq!(w.kills(), 2);
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(restored.snapshot().unwrap()).unwrap()
    );
}

/// Parking a death field cannot enable an unrelated source such as
/// milking, mutation webs or a sprinkler in an environment-only world.
#[test]
fn parked_bile_is_valid_without_opening_other_field_gates() {
    let mut w = single("mon_boomer", 12, true);
    assert!(w.kill_monster(0));
    let before = total(&w, Bile);
    let other = || clearing(|_| false, 12, true);
    w.enter_zone("annex", Some(other())).unwrap();
    let saved = w.snapshot().unwrap();
    // The death rules bind bile here. An older game saves no other checksum.
    assert!(!serde_json::to_string(&saved)
        .unwrap()
        .contains("field_kinds"));
    let fresh = || single("mon_boomer", 12, true);
    let mut reloaded = fresh();
    reloaded.restore_snapshot(&saved, |_| Ok(other())).unwrap();
    reloaded.enter_zone("valley", None).unwrap();
    assert_eq!(total(&reloaded, Bile), before);
    for (key, message) in [
        ("fd_milk", "invalid field state"),
        ("fd_web", "mutation fields"),
        ("fd_water", "invalid field state"),
    ] {
        let raw = serde_json::to_string(&saved).unwrap();
        assert!(raw.contains("fd_bile"));
        let forged = serde_json::from_str(&raw.replace("fd_bile", key)).unwrap();
        let err = fresh()
            .restore_snapshot(&forged, |_| Ok(other()))
            .unwrap_err();
        assert!(format!("{err:#}").contains(message), "{key} {err:#}");
    }
}

/// A pre-effect campaign must not produce any cloud when its old
/// smoker dies. Its corpse can still be restored under the same rules.
#[test]
fn an_older_save_keeps_the_smokers_corpse_and_clear_air() {
    let mut old = single("mon_zombie_smoker", 17, false);
    assert!(old.kill_monster(0));
    assert_eq!(total(&old, Smoke), 0);
    assert_eq!(old.corpses().count(), 1);
    resume(single("mon_zombie_smoker", 17, false), &old);
}
