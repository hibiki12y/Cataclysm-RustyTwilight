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

/// All enabled, non-ignored squares of `kind` within `range`, in deterministic
/// row-major `(y, x)` order.
pub(super) fn zone_squares(world: &World<'_>, kind: &str, range: u32) -> Vec<Point> {
    let Some(origin) = world.zone_square(Point { x: 0, y: 0 }) else {
        return Vec::new();
    };
    let Some(from) = world.zone_square(world.player) else {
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

/// The seed configured on the `FARM_PLOT` zone covering `at`, if any.
pub(super) fn plot_seed(world: &World<'_>, at: Point) -> Option<String> {
    let zones: Vec<_> = world.loot_zones().collect();
    zones.into_iter().rev().find_map(|zone| {
        if zone.kind() != "FARM_PLOT" || !zone.enabled() {
            return None;
        }
        if world.loot_zone_squares(zone).contains(&at) {
            match zone.options() {
                ZoneOptions::Plot { seed, .. } if !seed.is_empty() => Some(seed.clone()),
                _ => None,
            }
        } else {
            None
        }
    })
}

/// Find a carried, non-equipped seed item matching `wanted` (or any carried
/// seed when `wanted` is `None`), returning the lowest item id for
/// determinism.
pub(super) fn find_carried_seed(world: &World<'_>, wanted: Option<&str>) -> Option<(u64, String)> {
    let data = world.map().catalog();
    let mut best: Option<(u64, String)> = None;
    for item in world.instances() {
        if item.position.is_some() || item.equipped {
            continue;
        }
        let Some(def) = data.definition_for_item(item.kind) else {
            continue;
        };
        let Some(seed) = &def.seed else {
            continue;
        };
        if wanted.is_some_and(|w| w != def.id) {
            continue;
        }
        if best.as_ref().map_or(true, |(id, _)| item.id < *id) {
            best = Some((item.id, seed.required_flag.clone()));
        }
    }
    best
}

/// Whether `worker` has a carried tool or active implant with `quality >= level`.
pub(super) fn has_quality(world: &World<'_>, worker: Worker, quality: &str, level: i16) -> bool {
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
