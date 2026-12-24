//! Integration tests for `combat-shot-paths` (`C20:paths`, `C21:shape`).

use std::path::Path;

use crt_core::{Catalog, MapSpec, Point, Wave, World};

fn catalog() -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    Catalog::load(&root).unwrap()
}

fn yard<'a>(data: &'a Catalog, rows: &[&str], at: Point) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), at).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w
}

/// Checks that `shot_dragon`, `bp_shot_dragon`, and `shot_paper_dragon` all load
/// a 15-degree cone shape from BN JSON (`length` 8, 8, and 10 respectively).
#[test]
fn cone_ammo_loads_shape_from_json() {
    let data = catalog();
    for (id, expected_len) in [
        ("shot_dragon", 8u16),
        ("bp_shot_dragon", 8u16),
        ("shot_paper_dragon", 10u16),
    ] {
        let kind = data.item_kind(id).unwrap();
        let shot = data.ammo_stats(kind).unwrap();
        assert_eq!(shot.half_angle, 0, "{id}");
        let cone = shot.cone.expect("cone shape parsed");
        assert_eq!(cone.half_angle, 15, "{id}");
        assert_eq!(cone.length, expected_len, "{id}");
    }
}

/// Checks that blind throws apply BN's 4x dispersion penalty under
/// `COMBAT_SHOT_PATHS`, and that earlier waves stay unchanged.
#[test]
fn blind_throw_penalizes_dispersion_only_in_current_wave() {
    let data = catalog();
    let rows = ["...#....", "...#....", "...#...."];
    let mut w = yard(&data, &rows, Point { x: 1, y: 1 });
    w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let rock = w
        .give_starting_item(data.item_kind("rock").unwrap())
        .unwrap();
    let hidden = Point { x: 5, y: 1 };
    let open = Point { x: 1, y: 2 };
    let p_open = w.throw_preview(rock, open).unwrap();
    let p_hidden = w.throw_preview(rock, hidden).unwrap();
    assert!(
        p_hidden.dispersion > p_open.dispersion * 2,
        "hidden={} open={}",
        p_hidden.dispersion,
        p_open.dispersion
    );

    // Earlier release wave must not apply the 4x blind penalty.
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall"}
    }))
    .unwrap();
    let mut old = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.set_survivor(crt_core::Survivor::new(&data)).unwrap();
    old.enable_injuries().unwrap();
    old.enable_combat().unwrap();
    old.enable_ranged().unwrap();
    let old_rock = old
        .give_starting_item(data.item_kind("rock").unwrap())
        .unwrap();
    assert_eq!(
        old.throw_preview(old_rock, hidden).unwrap().dispersion,
        old.throw_preview(old_rock, open).unwrap().dispersion
    );
}

/// Firing `shot_dragon` hits multiple zombies inside the 15-degree cone and
/// saves/restores cleanly.
#[test]
fn fire_cone_hits_multiple_creatures_and_restores() {
    let data = catalog();
    let rows = vec!["............"; 7];
    let mut w = yard(&data, &rows, Point { x: 1, y: 3 });
    w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();

    let gun_kind = data.item_kind("remington_870").unwrap();
    let ammo_kind = data.item_kind("shot_dragon").unwrap();
    let gun = w.give_starting_item(gun_kind).unwrap();
    let _ammo = w.give_starting_item(ammo_kind).unwrap();
    let mut copy = w.clone();
    w.apply(crt_core::Action::ToggleInstance(gun));
    w.apply(crt_core::Action::Reload);

    let z1 = Point { x: 4, y: 3 };
    let z2 = Point { x: 7, y: 2 };
    w.spawn_monster(z1, "mon_zombie").unwrap();
    w.spawn_monster(z2, "mon_zombie").unwrap();
    copy.spawn_monster(z1, "mon_zombie").unwrap();
    copy.spawn_monster(z2, "mon_zombie").unwrap();

    let before_z1 = w.monsters().iter().find(|m| m.position == z1).unwrap().hp;
    let before_z2 = w.monsters().iter().find(|m| m.position == z2).unwrap().hp;

    let outcome = w.apply(crt_core::Action::Shoot(Point { x: 8, y: 3 }));
    assert_eq!(outcome, crt_core::Outcome::Fired);

    let after_z1 = w.monsters().iter().find(|m| m.position == z1).map(|m| m.hp);
    let after_z2 = w.monsters().iter().find(|m| m.position == z2).map(|m| m.hp);
    assert!(after_z1.map_or(true, |hp| hp < before_z1), "z1 hit");
    assert!(after_z2.map_or(true, |hp| hp < before_z2), "z2 hit");

    let snap = w.snapshot().unwrap();
    copy.restore_snapshot(&snap, |_| anyhow::bail!("no zone"))
        .unwrap();
}
