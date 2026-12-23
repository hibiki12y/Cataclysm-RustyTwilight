use std::collections::BTreeMap;

use super::*;
use crate::{
    catalog::checkout::data as checkout, character::CharacterProfile, Calendar, Map, Survivor, Wave,
};

const TARGET: Point = Point { x: 3, y: 2 };
const SIDE: u16 = 7;

fn tile(terrain: &str, furniture: Option<&str>) -> Cell<'static> {
    let data = checkout();
    Cell {
        terrain: data.terrain(terrain).unwrap(),
        furniture: furniture.map(|id| data.furniture(id).unwrap()),
    }
}

/// A floor of dirt with one tile under test beside the survivor.
fn floor(cell: Cell<'static>, wave: Option<Wave>) -> World<'static> {
    let mut cells = vec![tile("t_dirt", None); usize::from(SIDE * SIDE)];
    cells[usize::from(TARGET.y * SIDE + TARGET.x)] = cell;
    let map = Map::from_cells(checkout(), SIDE, SIDE, cells);
    let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

fn amounts(done: &Takedowned) -> BTreeMap<String, u32> {
    let mut sum = BTreeMap::new();
    for piece in &done.pieces {
        *sum.entry(piece.id.clone()).or_insert(0) += piece.amount;
    }
    sum
}

fn plan(id: &str) -> &'static Takedown {
    checkout().takedown(id).unwrap()
}

/// Every BN tile that can be taken apart is read, with the counts of BN after
/// `copy-from`. Why: a block that is dropped silently would leave a tile
/// that cannot be taken apart. How: count the blocks and the plans.
#[test]
fn every_block_and_plan_of_bn_is_read() {
    let data = checkout();
    let terrain = data
        .terrains()
        .filter(|d| data.terrain_takedown(&d.id).is_some())
        .count();
    let furniture = data
        .furnishings()
        .filter(|d| data.furniture_takedown(&d.id).is_some())
        .count();
    assert_eq!((furniture, terrain), (352, 242));
    assert_eq!(data.takedowns().count(), 42);
    assert_eq!(data.excluded_builds().count(), 46);
    assert_eq!(data.constructions().count(), 549);
}

/// Each block gives its BN result and only pieces that it names, none lost.
/// Why: the acceptance covers all 594 tiles. How: take each apart in a small
/// world and compare with the block.
#[test]
fn every_tile_gives_its_result_and_its_pieces() {
    let data = checkout();
    let any = plan("constr_deconstruct");
    let furniture = data.furnishings().map(|d| (true, d.id.as_str()));
    let terrain = data.terrains().map(|d| (false, d.id.as_str()));
    for (is_furniture, id) in furniture.chain(terrain) {
        let (block, cell) = if is_furniture {
            (data.furniture_takedown(id), tile("t_dirt", Some(id)))
        } else {
            (data.terrain_takedown(id), tile(id, None))
        };
        let Some(block) = block else {
            continue;
        };
        // A stair needs the floor above it.
        let mut w = if block.above {
            let stand = Point { x: 2, y: 2 };
            let mut w = level(tile("t_floor", None), stand);
            w.enter_zone(GROUND, Some(level(cell, stand))).unwrap();
            w.enter_zone(UPPER, Some(level(tile("t_floor", None), stand)))
                .unwrap();
            w.enter_zone(GROUND, None).unwrap();
            w
        } else {
            floor(cell, Some(Wave::CURRENT))
        };
        let done = w.take_apart(TARGET, any).unwrap();
        assert_eq!(done.failed, None, "{id}");
        assert!(done.lost.is_empty(), "{id}: {:?}", done.lost);
        let now = w.map.at(TARGET).unwrap();
        if is_furniture {
            let left = now.furniture.map(|f| f.id.as_str());
            assert_eq!(left, block.furniture.as_deref(), "{id}");
        } else if block.terrain.as_deref() != Some("t_null") {
            assert_eq!(Some(&*now.terrain.id), block.terrain.as_deref(), "{id}");
        }
        let got = amounts(&done);
        let ranges = block.ranges(data);
        for (item, amount) in &got {
            let most: u32 = ranges.iter().filter(|r| &r.0 == item).map(|r| r.2).sum();
            assert!(*amount <= most, "{id}: {item} {amount} > {most}");
        }
        for (item, least, _) in &ranges {
            assert!(
                got.get(item).copied().unwrap_or(0) >= *least,
                "{id}: too few {item}"
            );
        }
    }
}

/// Fixed BN results with numbers from the BN data. Why: `charges` is not a
/// number of copies and an absent one is a full pack (2400 cable). How: take
/// each tile apart and add up what came out.
#[test]
fn fixed_pieces_follow_the_bn_data() {
    /// Furniture, terrain and the pieces that must come out.
    type Row = (
        Option<&'static str>,
        &'static str,
        &'static [(&'static str, u32)],
    );
    let rows: [Row; 6] = [
        (Some("f_chair"), "t_dirt", &[("2x4", 4), ("nail", 8)]),
        (
            Some("f_table"),
            "t_dirt",
            &[("2x4", 4), ("nail", 8), ("wood_panel", 1)],
        ),
        (
            Some("f_arcfurnace_empty"),
            "t_dirt",
            &[
                ("cable", 2400),
                ("clamp", 1),
                ("cu_pipe", 4),
                ("fire_brick", 40),
                ("frame", 1),
                ("medium_storage_battery", 2),
                ("motor_tiny", 1),
                ("pipe", 4),
            ],
        ),
        (Some("f_sandbag_wall"), "t_dirt", &[("sandbag", 20)]),
        (
            Some("f_beaded_door_o"),
            "t_dirt",
            &[("stick_long", 1), ("string_36", 20), ("wooden_bead", 2000)],
        ),
        (
            None,
            "t_nanofab_body",
            &[("cable", 15), ("nanofab_body_item", 1), ("power_supply", 1)],
        ),
    ];
    for (furniture, terrain, expected) in rows {
        let mut w = floor(tile(terrain, furniture), Some(Wave::CURRENT));
        let done = w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
        let got = amounts(&done);
        let want: BTreeMap<_, _> = expected.iter().map(|&(id, n)| (id.to_owned(), n)).collect();
        assert_eq!(got, want, "{furniture:?} {terrain}");
    }
}

/// BN draws one neighbor for all pieces of a tile that refuses items, and
/// loses them when there is none. Why: a window must not keep its glass.
/// How: take a window apart in the open and inside walls.
#[test]
fn pieces_go_to_one_neighbor_or_are_lost() {
    let mut w = floor(tile("t_window_domestic", None), Some(Wave::CURRENT));
    let done = w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    let at = done.pieces[0].at;
    assert_ne!(at, TARGET);
    assert!(done.pieces.iter().all(|piece| piece.at == at));
    let mut walled = floor(tile("t_window_domestic", None), Some(Wave::CURRENT));
    for q in square(&walled.map, TARGET, 1).collect::<Vec<_>>() {
        if q != TARGET {
            walled.map.rebuild_tile(q, tile("t_wall", None));
        }
    }
    let done = walled
        .take_apart(TARGET, plan("constr_deconstruct"))
        .unwrap();
    assert!(done.pieces.is_empty());
    assert!(!done.lost.is_empty());
}

/// BN gives fabrication by the time of the plan, capped by its level, and
/// electronics for powered furniture up to level 4. Why: experience is part of
/// the acceptance. How: read the raw experience after one job.
#[test]
fn experience_follows_the_plan_and_powered_furniture() {
    let gained = |furniture: &str, id: &str| {
        let mut w = floor(tile("t_dirt", Some(furniture)), Some(Wave::CURRENT));
        let survivor = Survivor::new(checkout());
        w.set_survivor(survivor).unwrap();
        w.enable_training(&CharacterProfile::valley(survivor, 0))
            .unwrap();
        w.take_apart(TARGET, plan(id)).unwrap();
        let practice = &w.training().unwrap().practice;
        let get = |name: &str| practice.get(name).copied().unwrap_or(0);
        (get("fabrication"), get("electronics"))
    };
    assert_eq!(gained("f_chair", "constr_deconstruct"), (30, 0));
    assert_eq!(gained("f_chair", "constr_deconstruct_simple"), (10, 0));
    // The first award lowers the focus, so the second may be one short.
    let (fabrication, electronics) = gained("f_fridge", "constr_deconstruct");
    assert_eq!(fabrication, 30);
    assert!((19..=20).contains(&electronics), "{electronics}");
}

/// An older campaign keeps its rules and its hash. Why: released saves must
/// replay unchanged. How: compare the plans and the rules number with a game
/// without any wave.
#[test]
fn older_games_offer_no_takedown() {
    let old = Wave::of_release("0.209.0").unwrap();
    let w = floor(tile("t_dirt", Some("f_chair")), Some(old));
    assert!(w.takedown_here(TARGET).is_none());
    assert!(w.takedown_plan("constr_deconstruct").is_none());
    let new = floor(tile("t_dirt", Some("f_chair")), Some(Wave::CURRENT));
    assert_eq!(
        new.takedown_here(TARGET).map(|p| p.id.as_str()),
        Some("constr_deconstruct")
    );
}

/// BN reads one layer and lets the later plan of a group replace the earlier
/// one. Why: the 12 hour nanofabricator plan can never run. How: ask which
/// plan fits and start the replaced one.
#[test]
fn the_later_plan_of_a_group_wins() {
    let w = floor(tile("t_nanofab_body", None), Some(Wave::CURRENT));
    assert_eq!(
        w.takedown_here(TARGET).map(|p| p.id.as_str()),
        Some("constr_remove_nanofab_portable")
    );
    let skills = [
        ("fabrication".to_owned(), 10),
        ("electronics".to_owned(), 10),
    ]
    .into();
    let error = w
        .takedown_start(
            TARGET,
            plan("constr_remove_nanofab_body"),
            &skills,
            &RecipeCatalog::default(),
        )
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<TakedownBlock>(),
        Some(&TakedownBlock::Quicker)
    );
}

const GROUND: &str = "frontier/1/0";
const UPPER: &str = "level/1/0/1";

fn level(cell: Cell<'static>, parked: Point) -> World<'static> {
    let mut cells = vec![tile("t_floor", None); usize::from(SIDE * SIDE)];
    cells[usize::from(TARGET.y * SIDE + TARGET.x)] = cell;
    let map = Map::from_cells(checkout(), SIDE, SIDE, cells);
    let mut w = World::new(map, parked).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

/// Stairs take the stair above with them, BN `deconstruct_above`: the upper
/// pieces stay up, the hole stays open and lit, and the survivor parked on the
/// upper stair moves off the hole. Why: this is the only recursive rule.
/// How: two visited floors, take the lower stair apart.
#[test]
fn a_stair_takes_the_one_above_with_it() {
    let stand = Point { x: 2, y: 2 };
    let mut w = level(tile("t_floor", None), stand);
    w.enter_zone(GROUND, Some(level(tile("t_wood_stairs_up", None), stand)))
        .unwrap();
    w.enter_zone(UPPER, Some(level(tile("t_wood_stairs_down", None), TARGET)))
        .unwrap();
    w.enter_zone(GROUND, None).unwrap();
    let done = w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    assert_eq!(done.failed, None);
    assert_eq!(w.map.at(TARGET).unwrap().terrain.id, "t_floor");
    let upper = w.zone_map(UPPER).unwrap().resident(TARGET).unwrap();
    assert_eq!(upper.terrain.id, "t_open_air");
    assert_ne!(w.zones.parked[UPPER].player, TARGET);
    assert!(w.map.admits_daylight(TARGET));
    assert!(done.pieces.iter().any(|piece| piece.zone == UPPER));
    assert!(done.pieces.iter().any(|piece| piece.zone == GROUND));
}

/// Furniture on the upper stair fails the job without a change. Why: BN
/// completes and pays it. How: put a chair above and take the stair apart.
#[test]
fn furniture_above_fails_the_job() {
    let stand = Point { x: 2, y: 2 };
    let mut w = level(tile("t_floor", None), stand);
    w.enter_zone(GROUND, Some(level(tile("t_wood_stairs_up", None), stand)))
        .unwrap();
    let above = tile("t_wood_stairs_down", Some("f_chair"));
    w.enter_zone(UPPER, Some(level(above, stand))).unwrap();
    w.enter_zone(GROUND, None).unwrap();
    assert_eq!(
        w.takedown_warning(TARGET),
        Some(TakedownFailure::FurnitureAbove)
    );
    let done = w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    assert_eq!(done.failed, Some(TakedownFailure::FurnitureAbove));
    assert!(done.pieces.is_empty());
    assert_eq!(w.map.at(TARGET).unwrap().terrain.id, "t_wood_stairs_up");
}

/// A sign that mapgen wrote leaves with its furniture and never comes back,
/// also after a reload of the record. Why: BN `delete_signage`. How: note a
/// sign, take the furniture apart and look at the record.
#[test]
fn a_taken_sign_stays_erased() {
    let mut w = floor(tile("t_dirt", Some("f_sign")), Some(Wave::CURRENT));
    w.map.note_sign(TARGET, "old text");
    assert!(w.map.sign_at(TARGET).is_some());
    w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    w.map.rebuild_tile(TARGET, tile("t_dirt", Some("f_sign")));
    assert!(w.map.sign_at(TARGET).is_none());
    let saved = serde_json::to_value(w.settlement.as_ref().unwrap()).unwrap();
    assert_eq!(
        saved["zones"]["valley"]["erased"][0],
        u64::from(TARGET.y * SIDE + TARGET.x)
    );
}

/// Every plan of BN finds a tile and takes it apart, except the 12 hour
/// nanofabricator body plan that BN itself can never start. Why: the
/// acceptance names all 42. How: walk every tile that has a block.
#[test]
fn every_plan_has_a_tile_that_it_takes_apart() {
    let data = checkout();
    let furniture = data
        .furnishings()
        .map(|d| tile("t_dirt", Some(d.id.as_str())));
    let terrain = data.terrains().map(|d| tile(d.id.as_str(), None));
    let mut used = BTreeMap::new();
    for cell in furniture.chain(terrain) {
        let w = floor(cell, Some(Wave::CURRENT));
        if let Some(found) = w.takedown_here(TARGET) {
            used.entry(found.id.as_str()).or_insert(cell);
        }
    }
    let unused: Vec<_> = data
        .takedowns()
        .map(|p| p.id.as_str())
        .filter(|id| !used.contains_key(id))
        .collect();
    assert_eq!(unused, ["constr_remove_nanofab_body"]);
    for (id, cell) in used {
        if data.takedown(id).is_some_and(|p| {
            p.pre_terrain
                .as_deref()
                .is_some_and(|t| t.contains("stairs"))
        }) {
            continue;
        }
        let block = match cell.furniture {
            Some(f) => data.furniture_takedown(&f.id),
            None => data.terrain_takedown(&cell.terrain.id),
        };
        if block.is_some_and(|b| b.above) {
            continue;
        }
        let mut w = floor(cell, Some(Wave::CURRENT));
        let done = w.take_apart(TARGET, plan(id)).unwrap();
        assert_eq!(done.failed, None, "{id}");
    }
}

/// A reloaded game still has no sign where one was taken. Why: mapgen writes
/// the sign again when the map is rebuilt. How: save, then load into a fresh
/// game whose map has the sign.
#[test]
fn a_reload_does_not_bring_a_taken_sign_back() {
    let signed = || {
        let mut w = floor(tile("t_dirt", Some("f_sign")), Some(Wave::CURRENT));
        w.map.note_sign(TARGET, "old text");
        w
    };
    let mut w = signed();
    w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    let saved = w.snapshot().unwrap();
    let mut fresh = signed();
    fresh.restore_snapshot(&saved, |_| Ok(signed())).unwrap();
    fresh
        .map
        .rebuild_tile(TARGET, tile("t_dirt", Some("f_sign")));
    assert!(fresh.map.sign_at(TARGET).is_none());
}
