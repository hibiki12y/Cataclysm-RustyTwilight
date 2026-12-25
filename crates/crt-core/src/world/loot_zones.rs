//! The areas of BN's zone manager: where loot belongs, where to farm, build
//! or keep out. A zone only says what a square is for. The rules that act on
//! it ask the questions in `query.rs`.
//!
//! `World::zones` are the maps that the survivor visited. The zones here are
//! always called loot zones.
mod data;
mod import;
mod query;
#[cfg(test)]
mod tests;
mod vehicle;

pub(crate) use data::RECORDS as LOOT_RECORDS;
pub use data::{Blueprint, LootCatalog, ZoneGroup, ZoneType};
pub use query::{LootItem, ZoneSearch};

use super::World;
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const YOUR_FOLLOWERS: &str = "your_followers";
/// Bytes of a zone's name.
pub const ZONE_NAME_LIMIT: usize = 256;
/// Bytes of an item filter. BN lets the player type 256 characters.
pub const ZONE_FILTER_LIMIT: usize = 1024;
const MAX_ZONES: usize = 4096;
const MAX_CATEGORIES: usize = 512;
/// Leaves room to add a distance to a coordinate.
const MAX_COORDINATE: u32 = 2_000_000_000;

/// The place of a zone. BN counts the squares of the whole world. An area
/// that CRT generated has only its own squares, so it is named as well.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSquare {
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub map: Option<String>,
    pub at: [i32; 3],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlueprintLayout {
    #[default]
    RectangleFill,
    RectangleBorder,
    CircleFill,
    CircleBorder,
}

impl BlueprintLayout {
    pub const ALL: [Self; 4] = [
        Self::RectangleFill,
        Self::RectangleBorder,
        Self::CircleFill,
        Self::CircleBorder,
    ];
}

/// What a kind of zone asks besides its squares.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ZoneOptions {
    #[default]
    None,
    /// LOOT_CUSTOM: the item filter. An empty one takes everything.
    Filter(String),
    /// FARM_PLOT: the seed and its fruit. Both are empty without a seed.
    Plot { seed: String, mark: String },
    /// CONSTRUCTION_BLUEPRINT: the group, its last step and what that builds.
    Blueprint {
        group: String,
        index: String,
        mark: String,
        layout: BlueprintLayout,
    },
    /// LOOT_CATEGORIES: the kinds that this zone stands for.
    Categories(Vec<String>),
}

impl ZoneOptions {
    /// The options of a new zone, as in zone_options::create.
    pub fn new(kind: &str) -> Self {
        match kind {
            "LOOT_CUSTOM" => Self::Filter(String::new()),
            "FARM_PLOT" => Self::Plot {
                seed: String::new(),
                mark: String::new(),
            },
            "CONSTRUCTION_BLUEPRINT" => Self::Blueprint {
                group: String::new(),
                index: String::new(),
                mark: String::new(),
                layout: BlueprintLayout::default(),
            },
            "LOOT_CATEGORIES" => Self::Categories(Vec::new()),
            _ => Self::None,
        }
    }

    fn fits(&self, kind: &str) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(&Self::new(kind))
            && match self {
                Self::None => true,
                Self::Filter(filter) => plain(filter, ZONE_FILTER_LIMIT),
                Self::Plot { seed, mark } => [seed, mark].into_iter().all(|id| plain(id, 256)),
                Self::Blueprint {
                    group, index, mark, ..
                } => [group, index, mark].into_iter().all(|id| plain(id, 256)),
                Self::Categories(kinds) => {
                    let unique: BTreeSet<_> = kinds.iter().collect();
                    unique.len() == kinds.len()
                        && kinds.len() <= MAX_CATEGORIES
                        && kinds.iter().all(|id| !id.is_empty() && plain(id, 256))
                }
            }
    }
}

fn plain(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.contains(char::is_control)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootZone {
    id: u64,
    /// Empty when the player gave no name. A client shows the kind then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    kind: String,
    faction: String,
    /// BN saves this and has no rule for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    invert: bool,
    enabled: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    map: Option<String>,
    /// Two opposite corners in any order.
    start: [i32; 3],
    end: [i32; 3],
    #[serde(default, skip_serializing_if = "is_none")]
    options: ZoneOptions,
}

fn is_none(options: &ZoneOptions) -> bool {
    *options == ZoneOptions::None
}

impl LootZone {
    /// Never used again, not even after the zone is gone.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn faction(&self) -> &str {
        &self.faction
    }

    /// Zones of other groups come from a BN save. The player cannot see them.
    pub fn yours(&self) -> bool {
        self.faction == YOUR_FOLLOWERS
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn options(&self) -> &ZoneOptions {
        &self.options
    }

    /// The generated area of the zone, or None for squares of the BN world.
    pub fn map(&self) -> Option<&str> {
        self.map.as_deref()
    }

    /// The corners with the smallest and the largest coordinates.
    pub fn corners(&self) -> [[i32; 3]; 2] {
        let pick = |f: fn(i32, i32) -> i32| std::array::from_fn(|i| f(self.start[i], self.end[i]));
        [pick(i32::min), pick(i32::max)]
    }

    /// This kind and the kinds that a zone for categories stands for.
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        let more = match &self.options {
            ZoneOptions::Categories(kinds) => kinds.as_slice(),
            _ => &[],
        };
        std::iter::once(&*self.kind).chain(more.iter().map(String::as_str))
    }

    fn valid(&self) -> bool {
        self.id != 0
            && plain(&self.name, ZONE_NAME_LIMIT)
            && [Some(&self.kind), Some(&self.faction), self.map.as_ref()]
                .into_iter()
                .flatten()
                .all(|id| !id.is_empty() && plain(id, 256))
            && [self.start, self.end].iter().all(|[x, y, z]| {
                [x, y]
                    .into_iter()
                    .all(|n| n.unsigned_abs() <= MAX_COORDINATE)
                    && (-10..=10).contains(z)
            })
            && self.options.fits(&self.kind)
    }

    fn within(&self, at: [i32; 3]) -> bool {
        let [low, high] = self.corners();
        (0..3).all(|i| (low[i]..=high[i]).contains(&at[i]))
    }

    /// Whether the layout of a blueprint uses the square. `clipped` asks
    /// like get_covered_points, which cuts a circle at the edge of its
    /// rectangle before it looks for the border. zone_data::has_inside does
    /// not, so the border of an oval has fewer squares there.
    pub(in crate::world) fn covers(&self, at: [i32; 3], clipped: bool) -> bool {
        use BlueprintLayout::*;
        if !self.within(at) {
            return false;
        }
        let ZoneOptions::Blueprint { layout, .. } = &self.options else {
            return true;
        };
        let [low, high] = self.corners();
        // Twice every length, so the centre is a whole number.
        let circle = |x: i64, y: i64| {
            let [dx, dy] = [(x, 0), (y, 1)]
                .map(|(n, i): (i64, usize)| 2 * n - i64::from(low[i]) - i64::from(high[i]));
            let across = (0..2).map(|i| i64::from(high[i]) - i64::from(low[i])).max();
            let radius = i128::from(across.unwrap_or(0) + 2);
            i128::from(dx).pow(2) + i128::from(dy).pow(2) <= radius.pow(2)
        };
        let [x, y] = [at[0], at[1]].map(i64::from);
        match layout {
            RectangleFill => true,
            RectangleBorder => (0..2).any(|i| at[i] == low[i] || at[i] == high[i]),
            CircleFill => circle(x, y),
            CircleBorder => {
                let filled = |x: i64, y: i64| {
                    let inside =
                        |n: i64, i: usize| (i64::from(low[i])..=i64::from(high[i])).contains(&n);
                    circle(x, y) && (!clipped || inside(x, 0) && inside(y, 1))
                };
                let mut around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)));
                circle(x, y) && around.any(|(dx, dy)| !filled(x + dx, y + dy))
            }
        }
    }
}

/// Every zone in the order of the zone manager. The order matters: some
/// questions take the first zone on a square and others the last.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LootZones {
    /// How many zones there ever were.
    made: u32,
    zones: Vec<LootZone>,
}

/// The id of zone number `made`. It also names the kind that the zone starts
/// with, so a client can offer "a new zone of this kind" under the id that
/// the zone will have.
fn id_of(made: u32, kind: &str) -> u64 {
    u64::from(made) << 32 | u64::from(data::code(kind))
}

impl LootZones {
    /// Before the first zone nothing is saved, as in older games.
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `new_rules` says whether the game has the rules of wave 2.
    pub(super) fn validate(&self, new_rules: bool) -> Result<()> {
        ensure!(
            new_rules || self.is_empty(),
            "loot zones need the rules of wave 2"
        );
        let ids: BTreeSet<_> = self.zones.iter().map(LootZone::id).collect();
        ensure!(
            self.zones.len() <= MAX_ZONES
                && ids.len() == self.zones.len()
                && self.zones.iter().all(LootZone::valid)
                && ids.last().map_or(0, |id| id >> 32) <= u64::from(self.made),
            "invalid loot zones"
        );
        Ok(())
    }

    /// Add a zone at the end of the list. Its id is new.
    fn push(&mut self, mut zone: LootZone) -> Result<u64> {
        ensure!(self.zones.len() < MAX_ZONES, "too many loot zones");
        let made = self.made.checked_add(1).context("too many loot zones")?;
        zone.id = id_of(made, &zone.kind);
        ensure!(zone.valid(), "invalid loot zone");
        let id = zone.id;
        self.made = made;
        self.zones.push(zone);
        Ok(id)
    }
}

impl World<'_> {
    /// All zones in their order, also those that the player cannot see.
    pub fn loot_zones(&self) -> impl Iterator<Item = &LootZone> {
        self.loot_zones.zones.iter()
    }

    pub fn loot_zone(&self, id: u64) -> Option<&LootZone> {
        self.loot_zones().find(|zone| zone.id == id)
    }

    /// The id that the next zone gets if it starts with this kind.
    pub fn next_loot_zone(&self, kind: &str) -> u64 {
        id_of(self.loot_zones.made.saturating_add(1), kind)
    }

    /// The place that a zone would name for a square of the active map.
    pub fn zone_square(&self, at: Point) -> Option<ZoneSquare> {
        let map = self.map();
        map.at(at)?;
        Some(match map.absolute_position(at) {
            Some(at) => ZoneSquare { map: None, at },
            None => ZoneSquare {
                map: Some(self.active_zone().to_owned()),
                at: [at.x.into(), at.y.into(), map.elevation().into()],
            },
        })
    }

    /// The corners of the zone's rectangle on the active map. None if no
    /// square of it lies there.
    pub fn loot_zone_area(&self, zone: &LootZone) -> Option<[Point; 2]> {
        let map = self.map();
        let ZoneSquare { map: area, at } = self.zone_square(Point { x: 0, y: 0 })?;
        let [low, high] = zone.corners();
        if area != zone.map || !(low[2]..=high[2]).contains(&at[2]) {
            return None;
        }
        let side = |i: usize, size: u16| {
            let first = i64::from(low[i]) - i64::from(at[i]);
            let last = i64::from(high[i]) - i64::from(at[i]);
            let shown = first.max(0)..=last.min(i64::from(size) - 1);
            (!shown.is_empty()).then(|| (*shown.start() as u16, *shown.end() as u16))
        };
        let ((left, right), (top, bottom)) = (side(0, map.width())?, side(1, map.height())?);
        Some([
            Point { x: left, y: top },
            Point {
                x: right,
                y: bottom,
            },
        ])
    }

    /// The squares of a zone on the active map, row by row.
    pub fn loot_zone_squares(&self, zone: &LootZone) -> Vec<Point> {
        let Some([from, to]) = self.loot_zone_area(zone) else {
            return Vec::new();
        };
        (from.y..=to.y)
            .flat_map(|y| (from.x..=to.x).map(move |x| Point { x, y }))
            .filter(|&at| {
                let square = self.zone_square(at);
                square.is_some_and(|square| zone.covers(square.at, true))
            })
            .collect()
    }

    fn zone_kind(&self, kind: &str) -> Result<()> {
        let data = self.map().catalog().loot_catalog()?;
        data.zone_type(kind).context("no such kind of zone")?;
        Ok(())
    }

    /// Only the player's own zones can change.
    fn edit_zone(&mut self, id: u64) -> Result<&mut LootZone> {
        ensure!(self.in_wave(2), "loot zones need the rules of wave 2");
        let zones = &mut self.loot_zones.zones;
        let zone = zones.iter_mut().find(|zone| zone.id == id && zone.yours());
        zone.context("no such zone")
    }

    /// Mark a rectangle of the active map between two corners. The new zone
    /// has no name and the first options of its kind.
    pub fn add_loot_zone(&mut self, kind: &str, from: Point, to: Point) -> Result<u64> {
        ensure!(self.in_wave(2), "loot zones need the rules of wave 2");
        self.zone_kind(kind)?;
        let start = self.zone_square(from).context("outside the map")?;
        let end = self.zone_square(to).context("outside the map")?;
        self.loot_zones.push(LootZone {
            id: 0,
            name: String::new(),
            kind: kind.to_owned(),
            faction: YOUR_FOLLOWERS.to_owned(),
            invert: false,
            enabled: true,
            map: start.map,
            start: start.at,
            end: end.at,
            options: ZoneOptions::new(kind),
        })
    }

    /// Put the zone on another rectangle of the active map.
    pub fn place_loot_zone(&mut self, id: u64, from: Point, to: Point) -> Result<()> {
        let start = self.zone_square(from).context("outside the map")?;
        let end = self.zone_square(to).context("outside the map")?;
        let zone = self.edit_zone(id)?;
        (zone.map, zone.start, zone.end) = (start.map, start.at, end.at);
        Ok(())
    }

    pub fn rename_loot_zone(&mut self, id: u64, name: &str) -> Result<()> {
        ensure!(plain(name, ZONE_NAME_LIMIT), "invalid zone name");
        self.edit_zone(id)?.name = name.to_owned();
        Ok(())
    }

    /// Change the kind. The options of the old kind are gone, as in BN.
    pub fn retype_loot_zone(&mut self, id: u64, kind: &str) -> Result<()> {
        self.zone_kind(kind)?;
        let zone = self.edit_zone(id)?;
        if zone.kind != kind {
            zone.kind = kind.to_owned();
            zone.options = ZoneOptions::new(kind);
        }
        Ok(())
    }

    pub fn set_loot_zone_options(&mut self, id: u64, options: ZoneOptions) -> Result<()> {
        if let ZoneOptions::Categories(kinds) = &options {
            for kind in kinds {
                self.zone_kind(kind)?;
                ensure!(
                    !data::has_options(kind),
                    "this kind needs a zone of its own"
                );
            }
        }
        let zone = self.edit_zone(id)?;
        ensure!(options.fits(&zone.kind), "options of another kind of zone");
        zone.options = options;
        Ok(())
    }

    /// The seeds that a farm plot can name: those in the bag, and those in
    /// sight in a zone for seeds within 60 squares.
    pub fn plot_seeds(&self) -> BTreeSet<&str> {
        let from = self.zone_square(self.player);
        let stored = |at: Point| {
            let (Some(from), Some(square)) = (&from, self.zone_square(at)) else {
                return false;
            };
            self.can_see(at)
                && (0..2).all(|i| from.at[i].abs_diff(square.at[i]) <= 60)
                && self.has_loot_zone("LOOT_SEEDS", &square, YOUR_FOLLOWERS)
        };
        self.instances()
            .filter(|item| {
                let def = self.item_definition(item.kind);
                def.is_some_and(|def| def.seed.is_some()) && item.position.map_or(true, stored)
            })
            .map(|item| self.item_id(item.kind))
            .collect()
    }

    /// The options of a farm plot for this seed.
    pub fn plot_options(&self, seed: &str) -> Option<ZoneOptions> {
        let kind = self.map().catalog().item_kind(seed)?;
        let mark = &self.item_definition(kind)?.seed.as_ref()?.fruit;
        Some(ZoneOptions::Plot {
            seed: seed.to_owned(),
            mark: mark.clone(),
        })
    }

    pub fn enable_loot_zone(&mut self, id: u64, enabled: bool) -> Result<()> {
        self.edit_zone(id)?.enabled = enabled;
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::world) fn set_zone_map_for_test(&mut self, id: u64, map: Option<String>) {
        if let Some(z) = self.loot_zones.zones.iter_mut().find(|z| z.id == id) {
            z.map = map;
        }
    }

    /// Change places with the next zone of the player in this direction.
    /// False if there is none.
    pub fn move_loot_zone(&mut self, id: u64, up: bool) -> Result<bool> {
        self.edit_zone(id)?;
        let zones = &mut self.loot_zones.zones;
        let own: Vec<_> = (0..zones.len()).filter(|&i| zones[i].yours()).collect();
        let row = own.iter().position(|&i| zones[i].id == id);
        let row = row.expect("an own zone");
        let other = if up {
            row.checked_sub(1)
        } else {
            Some(row + 1)
        };
        let Some(&other) = other.and_then(|row| own.get(row)) else {
            return Ok(false);
        };
        zones.swap(own[row], other);
        Ok(true)
    }

    pub fn remove_loot_zone(&mut self, id: u64) -> Result<()> {
        self.edit_zone(id)?;
        self.loot_zones.zones.retain(|zone| zone.id != id);
        Ok(())
    }

    /// Turn the zones with a 24×24 building whose first square is `corner`.
    /// A zone that is not wholly inside stays, and so does a square in the
    /// middle, which covers the same squares after the turn.
    pub fn rotate_loot_zones(&mut self, corner: &ZoneSquare, turns: u8) {
        const SIDE: i32 = 24;
        for zone in &mut self.loot_zones.zones {
            if zone.map != corner.map || zone.start[2] != corner.at[2] {
                continue;
            }
            let local = |at: [i32; 3]| {
                let [x, y] = [0, 1].map(|i| at[i].checked_sub(corner.at[i]));
                let side = 0..SIDE;
                Some([
                    x.filter(|n| side.contains(n))?,
                    y.filter(|n| side.contains(n))?,
                ])
            };
            let (Some(a), Some(b)) = (local(zone.start), local(zone.end)) else {
                continue;
            };
            // BN leaves out a zone that starts in the last column.
            if a[0] == SIDE - 1 || a[0] == a[1] && b[0] == b[1] && a[0] + b[0] == SIDE - 1 {
                continue;
            }
            let turned = |at| (0..turns % 4).fold(at, |[x, y]: [i32; 2], _| [SIDE - 1 - y, x]);
            let (a, b) = (turned(a), turned(b));
            let corner = corner.at;
            let pick = |f: fn(i32, i32) -> i32| {
                [
                    corner[0] + f(a[0], b[0]),
                    corner[1] + f(a[1], b[1]),
                    corner[2],
                ]
            };
            (zone.start, zone.end) = (pick(i32::min), pick(i32::max));
        }
    }

    fn has_bn_area(&self) -> bool {
        let mut maps = self.visited_zones().filter_map(|id| self.zone_map(id));
        maps.any(|map| map.native.is_some())
    }

    /// Take over the zones of an import. A character that comes without its
    /// world has left them behind.
    pub(super) fn import_loot_zones(&mut self, zones: &LootZones) {
        if self.has_bn_area() {
            self.loot_zones = zones.clone();
        }
    }

    /// Take over the zones of a snapshot. The maps of all visited areas must
    /// be there already.
    pub(super) fn restore_loot_zones(&mut self, saved: Option<&LootZones>) -> Result<()> {
        let zones = saved.cloned().unwrap_or_default();
        ensure!(
            saved.map_or(true, |zones| !zones.is_empty()),
            "empty loot zones"
        );
        zones.validate(self.in_wave(2))?;
        let known = |zone: &LootZone| match &zone.map {
            // A BN zone can lie far away from every imported area.
            None => self.has_bn_area(),
            Some(id) => self.zone_map(id).is_some_and(|map| {
                let [low, high] = zone.corners();
                let last = [i32::from(map.width()) - 1, i32::from(map.height()) - 1];
                map.native.is_none()
                    && [low[2], high[2]] == [i32::from(map.elevation()); 2]
                    && (0..2).all(|i| low[i] >= 0 && high[i] <= last[i])
            }),
        };
        ensure!(
            zones.zones.iter().all(known),
            "a loot zone outside the maps"
        );
        for zone in &zones.zones {
            zone.kinds().try_for_each(|kind| self.zone_kind(kind))?;
        }
        self.loot_zones = zones;
        Ok(())
    }
}
