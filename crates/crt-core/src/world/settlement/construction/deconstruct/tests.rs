use std::collections::BTreeMap;

use super::*;
use crate::{
    catalog::checkout::data as checkout, character::CharacterProfile, map::NativeFloor, Calendar,
    Map, Survivor, Wave,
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
/// replay unchanged. How: compute the rules number as 0.209.0 did, from the
/// site and smash rules alone.
#[test]
fn older_games_offer_no_takedown() {
    let cell = tile("t_dirt", Some("f_chair"));
    let rules = |w: &World<'_>| w.settlement.as_ref().unwrap().rules;
    let data = checkout();
    let released = data
        .smash_hash(data.site_hash(Calendar::default()).unwrap())
        .unwrap();
    let w = floor(cell, Some(Wave::of_release("0.209.0").unwrap()));
    assert_eq!(rules(&w), released);
    assert!(w.takedown_here(TARGET).is_none());
    assert!(w.takedown_plan("constr_deconstruct").is_none());
    let new = floor(cell, Some(Wave::CURRENT));
    assert_ne!(rules(&new), released);
    assert_ne!(data.takedown_hash(released).unwrap(), released);
    assert_eq!(
        new.takedown_here(TARGET).map(|p| p.id.as_str()),
        Some("constr_deconstruct")
    );
}

/// A save of an older release cannot carry an erased sign or a take-apart
/// job. Why: its rules know neither. How: put each into a 0.209.0 save and
/// load it.
#[test]
fn an_older_save_refuses_the_new_state() {
    let old = || {
        let mut w = floor(
            tile("t_dirt", Some("f_sign")),
            Some(Wave::of_release("0.209.0").unwrap()),
        );
        w.map.note_sign(TARGET, "old text");
        w.set_survivor(Survivor::new(checkout())).unwrap();
        w.enable_mobility(2).unwrap();
        w
    };
    let clean = serde_json::to_value(old().snapshot().unwrap()).unwrap();
    let load = |edit: &dyn Fn(&mut World<'static>)| {
        let mut w = old();
        edit(&mut w);
        let saved = w.snapshot()?;
        old().restore_snapshot(&saved, |_| Ok(old()))
    };
    load(&|_| {}).unwrap();
    let erased = load(&|w| {
        let zone = w.active_zone().to_owned();
        let site = w.settlement.as_mut().unwrap().zones.get_mut(&zone).unwrap();
        site.erased.insert(u32::from(TARGET.y * SIDE + TARGET.x));
    });
    let error = format!("{:#}", erased.unwrap_err());
    assert!(error.contains("erased sign before its rules"), "{error}");
    let job = load(&|w| {
        w.advance_time(100).unwrap();
        let job = BuildActivity {
            worked: 100,
            ..BuildActivity::new(
                "constr_deconstruct".into(),
                w.player,
                TARGET,
                w.active_zone().to_owned(),
                120_000,
                0,
            )
        };
        w.mobility.as_mut().unwrap().job = Some(job);
    });
    let error = format!("{:#}", job.unwrap_err());
    assert!(error.contains("unknown building project"), "{error}");
    assert!(!clean.to_string().contains("erased"));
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

/// A game in which the construction of `plan` can be done by hand: skills of
/// the plan's own levels, senses, work in steps and a kit on the floor.
fn workshop(cell: Cell<'static>, plan: &Takedown, kit: &[(&str, u32)]) -> World<'static> {
    let data = checkout();
    let survivor = Survivor::new(data);
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.skills = plan.skills.clone();
    let mut cells = vec![tile("t_dirt", None); usize::from(SIDE * SIDE)];
    cells[usize::from(TARGET.y * SIDE + TARGET.x)] = cell;
    let map = Map::from_cells(data, SIDE, SIDE, cells);
    let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_training(&profile).unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_mobility(2).unwrap();
    let stacks: Vec<_> = kit
        .iter()
        .map(|&(id, charges)| StartingItem {
            id: id.to_owned(),
            count: 1,
            charges: (charges > 0).then_some(charges),
            ..Default::default()
        })
        .collect();
    w.place_bn_stack(w.player, &stacks).unwrap();
    w
}

const KIT: &[(&str, u32)] = &[
    ("crowbar", 0),
    ("screwdriver", 0),
    ("screwdriver_set", 0),
    ("toolbox", 0),
    ("large_repairkit", 0),
    ("hacksaw", 0),
    ("chisel", 0),
    ("hammer_sledge", 0),
    ("voltmeter", 0),
    ("anbc_suit", 0),
    ("welding_mask", 0),
    // Electric tools draw from a loose cell, as in the other constructions.
    ("welder", 0),
    ("angle_grinder", 0),
    ("medium_battery_cell", 500),
];

/// The first tile of the BN data on which `takedown_here` offers each plan.
fn targets() -> BTreeMap<&'static str, Cell<'static>> {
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
    used
}

/// All 41 plans that BN can start run through the public call with their
/// skills, tools and light. Why: a plan whose requirements never resolve
/// would be offered and never work. How: one game for each plan.
#[test]
fn every_plan_runs_through_the_public_call() {
    let data = checkout();
    let recipes = data.recipe_catalog().unwrap();
    let used = targets();
    assert_eq!(used.len(), 41);
    let mut failures = Vec::new();
    for (id, cell) in used {
        let plan = plan(id);
        // A stair needs the floor above it, which its own test has.
        let block = match cell.furniture {
            Some(f) => data.furniture_takedown(&f.id),
            None => data.terrain_takedown(&cell.terrain.id),
        };
        assert!(!block.unwrap().above, "{id}");
        let mut w = workshop(cell, plan, KIT);
        let done = w.construct_for(TARGET, id, &plan.skills, recipes, u32::MAX);
        match done {
            Ok(done) if done.completed && done.takedown.as_ref().unwrap().failed.is_none() => {}
            other => failures.push(format!("{id}: {other:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// BN gives `(10 + 15 level) (1 + time / 10 min)` for each skill of the plan,
/// capped at `int(1.25 level)`. Why: the acceptance names the experience of
/// all plans. How: give the same awards by hand to a copy of the training and
/// compare, at the level of the plan and one above the cap.
#[test]
fn every_plan_gives_the_experience_of_bn() {
    let mut several = false;
    for (id, cell) in targets() {
        let plan = plan(id);
        several |= plan.skills.len() > 1;
        for past_cap in [false, true] {
            let mut own = plan.clone();
            if past_cap {
                for level in own.skills.values_mut() {
                    *level = (f64::from(*level) * 1.25) as u8 + 1;
                }
            }
            let mut w = workshop(cell, &own, &[]);
            let mut expected = w.training().unwrap().clone();
            for (skill, &level) in &plan.skills {
                let amount = f64::from(10 + 15 * u32::from(level))
                    * (1. + f64::from(plan.duration_moves) / 60000.);
                let cap = (f64::from(level) * 1.25) as u8;
                let earned = expected.gain(skill, amount as u32, cap);
                // BN trains no skill past 10.
                let none = past_cap || level >= 10;
                assert_eq!(earned == 0, none, "{id} {skill}");
            }
            if cell.furniture.is_some_and(|f| f.site.powered) {
                expected.gain("electronics", 20, 4);
            }
            w.take_apart(TARGET, plan).unwrap();
            // The notices of risen levels are news of the action, not experience.
            expected.gains = w.training().unwrap().gains.clone();
            assert_eq!(w.training(), Some(&expected), "{id} {past_cap}");
        }
    }
    assert!(several);
}

/// The reactor and fabricator plans spend tool charges, once. Why: BN needs
/// welding and cutting together, 120 and 200 charges. How: power a welder and
/// an angle grinder from one cell with one charge too few, then exactly
/// enough.
#[test]
fn a_charged_plan_spends_its_charges_once() {
    let recipes = checkout().recipe_catalog().unwrap();
    let id = "constr_remove_nanofab";
    let plan = plan(id);
    let cell = targets()[id];
    let kit = |charges| {
        let mut kit = KIT.to_vec();
        kit.retain(|row| row.0 != "medium_battery_cell");
        kit.push(("medium_battery_cell", charges));
        workshop(cell, plan, &kit)
    };
    let mut short = kit(319);
    let error = short.construct_for(TARGET, id, &plan.skills, recipes, 100);
    assert!(error.is_err(), "{error:?}");
    let mut w = kit(320);
    let charges = |w: &World<'static>| -> u32 {
        w.instances()
            .filter_map(|it| w.battery(it.id))
            .map(|b| b.charges)
            .sum()
    };
    let half = plan.duration_moves / 2;
    let first = w.construct_for(TARGET, id, &plan.skills, recipes, half);
    assert!(!first.unwrap().completed);
    assert_eq!(charges(&w), 320);
    let second = w.construct_for(TARGET, id, &plan.skills, recipes, u32::MAX);
    assert!(second.unwrap().completed);
    assert_eq!(charges(&w), 0);
}

/// Darkness refuses the start and the resume of an ordinary plan and allows
/// the simple one. Why: BN asks the light at both moments. How: start at
/// midnight, and start at noon and resume at midnight.
#[test]
fn darkness_stops_a_start_and_a_resume() {
    let recipes = checkout().recipe_catalog().unwrap();
    let ordinary = plan("constr_deconstruct");
    let cell = tile("t_dirt", Some("f_chair"));
    let dark = |w: &mut World<'static>| w.advance_time(12 * 360_000).unwrap();
    let work = |w: &mut World<'static>, id: &str| {
        w.construct_for(TARGET, id, &ordinary.skills, recipes, 100)
    };
    let refused = |w: &mut World<'static>| {
        let error = work(w, "constr_deconstruct").unwrap_err();
        assert_eq!(
            error.downcast_ref::<TakedownBlock>(),
            Some(&TakedownBlock::TooDark)
        );
    };
    let mut night = workshop(cell, ordinary, KIT);
    dark(&mut night);
    refused(&mut night);
    let sandbag = tile("t_dirt", Some("f_sandbag_wall"));
    let mut simple = workshop(sandbag, ordinary, KIT);
    dark(&mut simple);
    work(&mut simple, "constr_deconstruct_simple").unwrap();
    let mut started = workshop(cell, ordinary, KIT);
    work(&mut started, "constr_deconstruct").unwrap();
    assert!(started.current_build().is_some());
    dark(&mut started);
    refused(&mut started);
}

fn saved_floor(mut w: World<'static>, z: i32, saved: u128) -> World<'static> {
    w.map.native = Some(std::sync::Arc::new(NativeFloor {
        bare: Default::default(),
        origin: [0, 0, z],
        saved,
        connections: [0; 6],
        offsets: Default::default(),
        sky: [((0, 0), [0; 12])].into(),
        sites: Default::default(),
    }));
    w.map.set_elevation(z as i8);
    w
}

/// An imported floor can leave out a part that BN never saved. A stair or a
/// bridge with such a part above or below is refused at the start. Why: the
/// job could never finish. How: two imported floors with an unsaved square.
#[test]
fn an_unsaved_square_above_or_below_refuses_the_start() {
    let stand = Point { x: 2, y: 2 };
    let recipes = RecipeCatalog::default();
    let any = plan("constr_deconstruct");
    let start = |w: &World<'static>| {
        let error = w.takedown_start(TARGET, any, &any.skills, &recipes).err()?;
        error.downcast_ref::<TakedownBlock>().copied()
    };
    let pair = |here: Cell<'static>, z: i32, other: i32, saved: u128| {
        let mut w = saved_floor(level(here, stand), z, u128::MAX);
        let next = saved_floor(level(tile("t_floor", None), stand), other, saved);
        w.enter_zone("next", Some(next)).unwrap();
        w.enter_zone("valley", None).unwrap();
        w
    };
    let stair = tile("t_wood_stairs_up", None);
    assert_eq!(start(&pair(stair, 0, 1, u128::MAX)), None);
    assert_eq!(
        start(&pair(stair, 0, 1, 0)),
        Some(TakedownBlock::UpperFloorUnseen)
    );
    // The pieces of the upper square are reported as lying above, although
    // the ids of imported floors name no level.
    let mut w = saved_floor(level(stair, stand), 0, u128::MAX);
    let down = level(tile("t_wood_stairs_down", None), stand);
    w.enter_zone("next", Some(saved_floor(down, 1, u128::MAX)))
        .unwrap();
    w.enter_zone("valley", None).unwrap();
    let done = w.take_apart(TARGET, any).unwrap();
    assert!(done.pieces.iter().any(|piece| piece.above));
    assert!(done.pieces.iter().any(|piece| !piece.above));
    let bridge = tile("t_airbridge_wood", None);
    assert_eq!(start(&pair(bridge, 1, 0, u128::MAX)), None);
    assert_eq!(start(&pair(bridge, 1, 0, 0)), Some(TakedownBlock::Held));
}

/// Three floors: the lower one, a stair and a top floor with the survivor
/// parked on each stair.
fn tower(lower: &'static str, upper: &'static str) -> World<'static> {
    let stand = Point { x: 2, y: 2 };
    let mut w = level(tile("t_floor", None), stand);
    w.enter_zone(GROUND, Some(level(tile(lower, None), stand)))
        .unwrap();
    w.enter_zone(UPPER, Some(level(tile(upper, None), TARGET)))
        .unwrap();
    w.enter_zone(GROUND, None).unwrap();
    w
}

/// A stair can leave a closed door where the survivor is parked, not only air.
/// The survivor moves off it and the save loads. Why: a parked survivor inside
/// a wall cannot be loaded. How: a half stair under an open door.
#[test]
fn a_door_that_closes_above_moves_the_parked_survivor() {
    let tower = || tower("t_wood_stairs_up_half", "t_rdoor_o");
    let mut w = tower();
    let done = w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
    assert_eq!(done.failed, None);
    let upper = w.zone_map(UPPER).unwrap().resident(TARGET).unwrap();
    assert!(upper.move_cost().is_none(), "{}", upper.terrain.id);
    assert_ne!(w.zones.parked[UPPER].player, TARGET);
    let saved = w.snapshot().unwrap();
    let stand = Point { x: 2, y: 2 };
    let mut fresh = level(tile("t_floor", None), stand);
    fresh
        .restore_snapshot(&saved, |id| {
            let mut all = tower();
            all.enter_zone(id, None).ok();
            Ok(match id {
                GROUND => level(tile("t_wood_stairs_up_half", None), stand),
                UPPER => level(tile("t_rdoor_o", None), TARGET),
                _ => level(tile("t_floor", None), stand),
            })
        })
        .unwrap();
    assert_eq!(
        fresh.zones.parked[UPPER].player,
        w.zones.parked[UPPER].player
    );
}

/// A stack of rounds above the pack size is saved and loaded without ranged
/// combat, and a stack of anything else above its pack is refused before
/// 0.218.0 and again from 0.227.0 (`ITEMS_WIELD_STACK_CHECK`) when not wielded.
/// Why: taking a tile apart makes the first and never the second; waves
/// 0.218.0..=0.226.0 accepted any oversized non-stackable pile, while 0.227.0+
/// restricts it to the hands. How: 200 pebbles of a planter, then a large
/// number written for a ground plank, across all three contracts.
#[test]
fn only_rounds_may_exceed_a_pack_in_a_save() {
    let cell = tile("t_dirt", Some("f_planter"));
    let saved = |wave| {
        let mut w = floor(cell, Some(wave));
        w.take_apart(TARGET, plan("constr_deconstruct")).unwrap();
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    };
    let load = |saved: &serde_json::Value, wave| {
        let saved = serde_json::from_value(saved.clone()).unwrap();
        floor(cell, Some(wave)).restore_snapshot(&saved, |_| Ok(floor(cell, Some(wave))))
    };
    /// Put `rounds` on the first record of a plank.
    fn stretch(v: &mut serde_json::Value, rounds: u64) -> bool {
        match v {
            serde_json::Value::Object(map) => {
                if map
                    .get("object")
                    .is_some_and(|object| object["kind"] == "2x4")
                {
                    map.insert("loose".into(), rounds.into());
                    return true;
                }
                map.values_mut().any(|v| stretch(v, rounds))
            }
            serde_json::Value::Array(rows) => rows.iter_mut().any(|v| stretch(v, rounds)),
            _ => false,
        }
    }
    let old = Wave::of_release("0.217.0").unwrap();
    let loose = Wave::of_release("0.226.0").unwrap();
    for wave in [old, loose, Wave::CURRENT] {
        let mut stack = saved(wave);
        load(&stack, wave).unwrap();
        assert!(stretch(&mut stack, 65535), "no plank record");
        match load(&stack, wave) {
            Ok(()) => assert_eq!(wave, loose),
            Err(error) => {
                let error = format!("{error:#}");
                assert!(error.contains("invalid remaining charges"), "{error}");
                assert!(wave == old || wave == Wave::CURRENT, "{wave:?}");
            }
        }
    }
}
