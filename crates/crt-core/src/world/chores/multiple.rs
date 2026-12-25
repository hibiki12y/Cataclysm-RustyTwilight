//! Shared helpers for zone multi-work chores (`FARM_PLOT`, construction,
//! gathering), matching BN's `multiple_*_do_turn` helpers.

use crate::world::{
    loot_zones::ZoneOptions, work::Worker, World, ZoneSearch, ZoneSquare, YOUR_FOLLOWERS,
};
use crate::Point;

/// `ACTIVITY_SEARCH_DISTANCE` in squares.
pub(super) const PLOT_RANGE: u32 = super::rules::RANGE;

/// Convert an absolute zone square back into a local map point.
fn local_point(origin: &ZoneSquare, square: &ZoneSquare) -> Option<Point> {
    if square.map != origin.map || square.at[2] != origin.at[2] {
        return None;
    }
    Some(Point {
        x: u16::try_from(square.at[0].checked_sub(origin.at[0])?).ok()?,
        y: u16::try_from(square.at[1].checked_sub(origin.at[1])?).ok()?,
    })
}

/// All enabled, non-ignored squares of `kind` within `range` of `worker`, in
/// deterministic row-major `(y, x)` order.
pub(super) fn zone_squares(
    world: &World<'_>,
    worker: Worker,
    kind: &str,
    range: u32,
) -> Vec<Point> {
    let Some(origin) = world.zone_square(Point { x: 0, y: 0 }) else {
        return Vec::new();
    };
    let Some(here) = world.place_of(worker) else {
        return Vec::new();
    };
    let Some(from) = world.zone_square(here) else {
        return Vec::new();
    };
    let search = ZoneSearch {
        range,
        ..ZoneSearch::new(&from)
    };
    let mut points: Vec<Point> = world
        .loot_squares_near(kind, search, None)
        .into_iter()
        .filter_map(|sq| {
            (!world.has_loot_zone("LOOT_IGNORE", &sq, YOUR_FOLLOWERS))
                .then(|| local_point(&origin, &sq))
                .flatten()
        })
        .filter(|&p| world.map().at(p).is_some())
        .collect();
    points.sort_by_key(|p| (p.y, p.x));
    points.dedup();
    points
}

/// The worker's level in `skill`.
pub(super) fn worker_skill(world: &World<'_>, worker: Worker, skill: &str) -> u8 {
    match worker {
        Worker::Survivor => world.skill(skill),
        Worker::Resident(id) => world.resident_skill(id, skill),
    }
}

/// Item ids carried by `npc` plus ground/cargo items within one square of `stand`.
pub(super) fn resident_item_ids(world: &World<'_>, npc: u32, stand: Point) -> Vec<u64> {
    let mut ids: Vec<u64> = world
        .npc(npc)
        .and_then(|n| n.gear.as_ref())
        .map_or_else(Vec::new, |gear| gear.ids().collect());
    for dy in -1i32..=1 {
        for dx in -1i32..=1 {
            let Some(x) = u16::try_from(i32::from(stand.x) + dx).ok() else {
                continue;
            };
            let Some(y) = u16::try_from(i32::from(stand.y) + dy).ok() else {
                continue;
            };
            let p = Point { x, y };
            if world.map().at(p).is_none() || world.map().faction_owner(p).is_some() {
                continue;
            }
            ids.extend(
                world
                    .instances()
                    .filter(|it| it.position == Some(p))
                    .map(|it| it.id),
            );
            ids.extend(world.hold_at(p).into_iter().flat_map(|h| h.items.clone()));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The seed configured on the `FARM_PLOT` zone covering `at`, if any.
pub(super) fn plot_seed(world: &World<'_>, at: Point) -> Option<String> {
    let square = world.zone_square(at)?;
    let zones: Vec<_> = world.loot_zones().collect();
    zones.into_iter().rev().find_map(|zone| {
        if zone.kind() != "FARM_PLOT"
            || !zone.enabled()
            || zone.map() != square.map.as_deref()
            || !zone.covers(square.at, true)
        {
            return None;
        }
        match zone.options() {
            ZoneOptions::Plot { seed, .. } if !seed.is_empty() => Some(seed.clone()),
            _ => None,
        }
    })
}

/// Find a carried, non-equipped seed item matching `wanted` (or any carried
/// seed when `wanted` is `None`), returning the lowest item id for
/// determinism.
pub(super) fn find_carried_seed(
    world: &World<'_>,
    worker: Worker,
    wanted: Option<&str>,
) -> Option<(u64, String)> {
    let data = world.map().catalog();
    let mut best: Option<(u64, String)> = None;
    for (id, kind) in world.carried_by(worker) {
        let Some(def) = data.definition_for_item(kind) else {
            continue;
        };
        let Some(seed) = &def.seed else {
            continue;
        };
        if wanted.is_some_and(|w| w != def.id) {
            continue;
        }
        if best.as_ref().map_or(true, |(low, _)| id < *low) {
            best = Some((id, seed.required_flag.clone()));
        }
    }
    best
}

/// Whether `worker` has a carried tool or active implant with `quality >= level`.
pub(super) fn has_quality(world: &World<'_>, worker: Worker, quality: &str, level: i16) -> bool {
    if let Worker::Resident(_) = worker {
        let Ok(recipes) = world.map().catalog().recipe_catalog() else {
            return false;
        };
        return world.carried_by(worker).into_iter().any(|(_, kind)| {
            recipes
                .quality(world.item_id(kind), quality)
                .is_some_and(|own| own >= level)
        });
    }
    if world
        .implant_quality(worker, quality)
        .is_some_and(|own| own >= level)
    {
        return true;
    }
    let Ok(recipes) = world.map().catalog().recipe_catalog() else {
        return false;
    };
    world.instances().any(|item| {
        item.position.is_none()
            && recipes
                .quality(world.item_id(item.kind), quality)
                .is_some_and(|own| own >= level)
    })
}
