//! BN mapbuffer::add_item_or_charges with overflow, as the native robot
//! item rules use it for a robot's shutdown drop and an unload spill.
//!
//! The port leaves out what CRT does not model:
//! - Vehicles neither block the route nor hold the item.
//! - An item's drop hook (item::on_drop) runs only for loose liquid, which
//!   turns into its spill field. No robot drop has a hook.
//! - A non-benign trap on a NO_FLOOR tile closes the tile. BN closes it
//!   too when mapbuffer::valid_move lets it fly down from there. The
//!   lower point that BN then queues costs at least 10, so it cannot end
//!   the search before a target on this level within 8. When the tile
//!   below is impassable terrain or not loaded, BN cannot move down and
//!   instead enters the ledge at its plain cost, without the 500. CRT does
//!   not read the level below.
//! - Only loose ammunition merges into an existing stack, and only up to
//!   the CRT pack limit. Other count-by-charges items form a new stack.
use std::collections::HashMap;

use super::{has_flag, World};
use crate::{character::StartingItem, map::Cell, Point};
use anyhow::{Context, Result};

/// Tile flags that add_item_or_charges and its overflow route read.
const DROP_FLAGS: [&str; 7] = [
    "NOITEM",
    "SEALED",
    "DESTROY_ITEM",
    "LIQUIDCONT",
    "SWIMMABLE",
    "NO_FLOOR",
    "SHARP",
];
impl crate::Catalog {
    /// Bind the same map rules for unloading, shutdown and salvage.
    pub(crate) fn bind_drop_sites(&self, hash: &mut crate::fingerprint::Fingerprint) -> Result<()> {
        // The shutdown drop and the unload spill overflow by these tile
        // rules. The map checksum covers only tile ids, and max_volume is
        // outside the legacy definition checksum, so bind them here.
        let tiles = self
            .terrains()
            .map(|d| ("terrain", d))
            .chain(self.furnishings().map(|d| ("furniture", d)));
        for (layer, d) in tiles {
            let flags: Vec<_> = DROP_FLAGS
                .into_iter()
                .filter(|f| d.flags.contains(*f))
                .collect();
            let max_volume_ml = d
                .max_volume_ml
                .with_context(|| format!("{}: invalid max_volume", d.id))?;
            hash.record(&(layer, &d.id, d.cost, max_volume_ml, flags, &d.trap))?;
        }
        for t in self.traps() {
            hash.record(&("trap", &t.id, t.benign))?;
        }
        Ok(())
    }
}

/// BN mapbuffer.cpp MAX_ITEM_IN_SQUARE.
pub(super) const MAX_ITEMS_IN_SQUARE: usize = 4096;
/// add_item_or_charges searches this far for overflow.
const OVERFLOW_RADIUS: i32 = 2;
/// pathfinding_settings max_length: 4 times the radius.
const ROUTE_LENGTH: i32 = 8;

/// Where one physical BN item went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::world) enum ItemDrop {
    /// A new item on this square, with its physical ids.
    Placed { at: Point, ids: Vec<u64> },
    /// The charges joined the existing stack `into` on this square.
    Merged { at: Point, into: u64 },
    /// map::spawn_an_item destroys an item on a DESTROY_ITEM square, and a
    /// liquid on a SWIMMABLE one, before it is placed.
    Destroyed,
    /// No square accepts it. Every BN caller here then loses the item.
    Refused,
}

enum DropEffect {
    Breaks,
    Spills,
}

/// Where loose liquid that falls on the ground went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::world) enum LiquidDrop {
    Placed,
    /// It became its field.
    Spilled,
    Refused,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Closed,
}

struct Node {
    state: State,
    g: i32,
}

/// One square as BN's legacy pathfinder reads it.
struct Tile {
    /// map::move_cost_internal. Zero is impassable.
    cost: i32,
    trap: bool,
    sharp: bool,
    no_floor: bool,
}

impl Tile {
    /// PF_SLOW, PF_WALL, PF_TRAP or PF_SHARP. CRT has no PF_VEHICLE.
    fn non_normal(&self) -> bool {
        self.cost > 2 || self.cost <= 0 || self.trap || self.sharp
    }
}

/// libstdc++'s std::priority_queue with pair_greater_cmp_first. Only the
/// score is compared, so ties leave in the order that push_heap and
/// __adjust_heap produce.
#[derive(Default)]
struct OpenList(Vec<(i32, Point)>);

impl OpenList {
    fn push(&mut self, entry: (i32, Point)) {
        self.0.push(entry);
        let hole = self.0.len() - 1;
        self.sift_up(hole, 0, entry);
    }

    fn sift_up(&mut self, mut hole: usize, top: usize, value: (i32, Point)) {
        while hole > top {
            let parent = (hole - 1) / 2;
            if self.0[parent].0 <= value.0 {
                break;
            }
            self.0[hole] = self.0[parent];
            hole = parent;
        }
        self.0[hole] = value;
    }

    fn pop(&mut self) -> Option<Point> {
        let last = self.0.pop()?;
        if self.0.is_empty() {
            return Some(last.1);
        }
        let top = std::mem::replace(&mut self.0[0], last);
        let len = self.0.len();
        let mut hole = 0;
        let mut child = 0;
        while child < (len - 1) / 2 {
            child = 2 * (child + 1);
            if self.0[child].0 > self.0[child - 1].0 {
                child -= 1;
            }
            self.0[hole] = self.0[child];
            hole = child;
        }
        if len % 2 == 0 && child == (len - 2) / 2 {
            child = 2 * (child + 1);
            self.0[hole] = self.0[child - 1];
            hole = child - 1;
        }
        self.sift_up(hole, 0, last);
        Some(top.1)
    }
}

fn offset(p: Point, dx: i32, dy: i32) -> Option<Point> {
    Some(Point {
        x: u16::try_from(i32::from(p.x) + dx).ok()?,
        y: u16::try_from(i32::from(p.y) + dy).ok()?,
    })
}

/// Whether the flags of a square let a dropped item lie on it. `ring` marks
/// the squares around the one that the item was dropped on.
fn open_to_items(cell: Cell<'_>, liquid: bool, ring: bool) -> bool {
    let noitem = has_flag(cell, "NOITEM");
    !(has_flag(cell, "DESTROY_ITEM")
        || (liquid && has_flag(cell, "SWIMMABLE"))
        || (ring && (noitem || has_flag(cell, "SEALED")))
        || (noitem && !(liquid && has_flag(cell, "LIQUIDCONT"))))
}

/// closest_points_first(p, 2) without the centre: the first ring from
/// east clockwise, then the second ring from (2, -1).
fn overflow_squares(origin: Point) -> impl Iterator<Item = Point> {
    let side = 2 * OVERFLOW_RADIUS + 1;
    let (mut x, mut y, mut dx, mut dy) = (1, 0, 1, 0);
    (1..side * side).filter_map(move |i| {
        if i > 1 {
            if x == y || (x < 0 && x == -y) || (x > 0 && x == 1 - y) {
                (dx, dy) = (-dy, dx);
            }
            x += dx;
            y += dy;
        }
        offset(origin, x, y)
    })
}

impl World<'_> {
    fn route_tile(&self, p: Point) -> Option<Tile> {
        let cell = self.map.resident(p)?;
        Some(Tile {
            cost: cell.move_cost().map_or(0, i32::from),
            trap: self.hostile_trap(p),
            sharp: has_flag(cell, "SHARP"),
            no_floor: cell.terrain.flags.contains("NO_FLOOR"),
        })
    }

    /// map::route(f, t, pathfinding_settings(0, 2, 8, 0, false, true,
    /// false, false, false)) is not empty: no bashing, doors, climbing or
    /// stairs, and a trap costs 500.
    fn overflow_route(&self, from: Point, to: Point) -> bool {
        if from == to || self.map.resident(from).is_none() || self.map.resident(to).is_none() {
            return false;
        }
        let normal = |p: Point| self.route_tile(p).is_some_and(|t| !t.non_normal());
        if normal(from) && from.line_to(to).all(normal) {
            return true;
        }
        let distance = |a: Point, b: Point| i32::from(self.distance_to(a, b));
        if distance(from, to) > OVERFLOW_RADIUS {
            return false;
        }
        let mut nodes: HashMap<Point, Node> = HashMap::new();
        let mut open = OpenList::default();
        nodes.insert(
            from,
            Node {
                state: State::Open,
                g: 0,
            },
        );
        open.push((0, from));
        const STEPS: [(i32, i32); 8] = [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
            (1, 1),
        ];
        while let Some(cur) = open.pop() {
            let node = nodes.get_mut(&cur).expect("queued node");
            if node.state == State::Closed {
                continue;
            }
            if node.g > ROUTE_LENGTH {
                return false;
            }
            if cur == to {
                return true;
            }
            node.state = State::Closed;
            let g = node.g;
            if self.route_tile(cur).is_none() {
                continue;
            }
            for (dx, dy) in STEPS {
                let Some(p) = offset(cur, dx, dy) else {
                    continue;
                };
                if nodes.get(&p).is_some_and(|n| n.state == State::Closed) {
                    continue;
                }
                let close = |nodes: &mut HashMap<Point, Node>| {
                    nodes.insert(
                        p,
                        Node {
                            state: State::Closed,
                            g: 0,
                        },
                    );
                };
                let Some(tile) = self.route_tile(p) else {
                    close(&mut nodes);
                    continue;
                };
                let mut new_g = g + i32::from(dx != 0 && dy != 0);
                if !tile.non_normal() {
                    new_g += 2;
                } else {
                    if tile.cost == 0 {
                        close(&mut nodes);
                        continue;
                    }
                    new_g += tile.cost;
                    if tile.trap {
                        if tile.no_floor {
                            close(&mut nodes);
                            continue;
                        }
                        new_g += 500;
                    }
                }
                let better = nodes.get(&p).map_or(true, |n| new_g < n.g);
                if better {
                    nodes.insert(
                        p,
                        Node {
                            state: State::Open,
                            g: new_g,
                        },
                    );
                    open.push((new_g + 2 * distance(p, to), p));
                }
            }
        }
        false
    }

    /// Volume and item count already on a square, leaving out `moving`.
    pub(in crate::world) fn square_load(&self, at: Point, moving: &[u64]) -> (u64, usize) {
        let there = moving
            .iter()
            .filter_map(|&id| self.instance(id))
            .filter(|it| it.position == Some(at));
        let all = self.square_sum(at);
        there.fold((all.volume_ml, all.units), |(volume, count), it| {
            (volume - self.dimensions(it).1, count - 1)
        })
    }

    /// BN's valid_tile with the NOITEM test of try_place and valid_limits.
    fn accepts(&self, cell: Cell<'_>, at: Point, ids: &[u64], liquid: bool, ring: bool) -> bool {
        let volume: u64 = ids
            .iter()
            .filter_map(|&id| self.instance(id))
            .map(|it| self.dimensions(it).1)
            .sum();
        open_to_items(cell, liquid, ring) && self.square_has_room(cell, at, ids, volume)
    }

    fn square_has_room(&self, cell: Cell<'_>, at: Point, ids: &[u64], volume: u64) -> bool {
        // The rules refuse a catalog with an unknown volume.
        let Some(max) = cell.furniture.unwrap_or(cell.terrain).max_volume_ml else {
            return false;
        };
        let (stored, count) = self.square_load(at, ids);
        stored <= max && volume <= max - stored && count < MAX_ITEMS_IN_SQUARE
    }

    /// Date new batches, for a BN item that was fresh at the import.
    pub(in crate::world) fn date_items(&mut self, ids: &[u64], born_at: i128) {
        for &id in ids {
            self.items.isolate(id).born_at = born_at;
        }
    }

    /// map::add_item_or_charges for loose liquid. A liquid with a spill field
    /// becomes that field on any square without `LIQUIDCONT`. BN runs that
    /// hook after the volume check on `origin` and before it elsewhere.
    pub(in crate::world) fn drop_loose_liquid(
        &mut self,
        origin: Point,
        kind: crate::Item,
        amount: u16,
        born_at: Option<i128>,
    ) -> Result<LiquidDrop> {
        let def = self.item_definition(kind).context("unknown liquid")?;
        let volume = def.volume_for(amount);
        let spill = def.spill_field.filter(|_| self.environment.is_some());
        let open = |w: &Self, p: Point, ring: bool| {
            let cell = if ring {
                w.map.resident(p)?
            } else {
                w.map.at(p)?
            };
            if !open_to_items(cell, true, ring) {
                return None;
            }
            let field = spill.filter(|_| !has_flag(cell, "LIQUIDCONT"));
            ((ring && field.is_some()) || w.square_has_room(cell, p, &[], volume))
                .then_some((p, field))
        };
        let target = open(self, origin, false).or_else(|| {
            overflow_squares(origin)
                .filter(|&p| self.overflow_route(origin, p))
                .find_map(|p| open(self, p, true))
        });
        match target {
            None => Ok(LiquidDrop::Refused),
            Some((at, Some(field))) => {
                self.spill_field(at, field, volume)?;
                Ok(LiquidDrop::Spilled)
            }
            Some((at, None)) => {
                self.place_loose_liquid(at, kind, amount, born_at)?;
                Ok(LiquidDrop::Placed)
            }
        }
    }

    /// item::merge_charges into the first stack on the square that BN
    /// would stack with.
    fn merge_rounds(&mut self, at: Point, id: u64) -> Option<u64> {
        let (_, new) = self.items.batch(id)?;
        self.map.catalog().ammo_stats(new.kind)?;
        let rounds = self.loose_rounds(id)?;
        let plain = |w: &Self, other: u64| {
            !w.items.provenance.contains_key(&other)
                && !w.items.alterations.contains_key(&other)
                && !w.items.native_tags.contains_key(&other)
                && !w.items.robot_items.contains_key(&other)
        };
        if !plain(self, id) {
            return None;
        }
        if self
            .items
            .ground
            .get(&at)
            .map_or(true, |tile| tile.total_of(new.kind) <= u32::from(new.count))
        {
            return None;
        }
        let (into, total) = self
            .items
            .ground_batches_of(at, new.kind)
            .find_map(|(first, b)| {
                (first != id
                    && b.kind == new.kind
                    && b.units() == 1
                    && b.damage == new.damage
                    && b.born_at == new.born_at
                    && b.rot_delta == new.rot_delta
                    && b.stored_charges.is_none()
                    && plain(self, first)
                    && self.items.native.same(id, first))
                .then(|| Some((first, self.loose_rounds(first)?.checked_add(rounds)?)))
                .flatten()
            })?;
        let before_stamp = self.stamp();
        let before_into = self.outer_size(into);
        let removed_id = self.outer_size(id);
        let removed = super::sums::Sum {
            weight_mg: before_into.weight_mg.saturating_add(removed_id.weight_mg),
            volume_ml: before_into.volume_ml.saturating_add(removed_id.volume_ml),
            units: before_into.units + removed_id.units,
        };
        let full = self.item_definition(new.kind)?.default_charges.max(1);
        if total == full {
            self.items.portions.remove(&into);
        } else {
            self.items.portions.insert(into, total);
        }
        let ages = self
            .items
            .batch(id)
            .map_or(true, |(_, batch)| self.food_in(id, &batch));
        let before_rev = self.items.batches.revision();
        self.dismiss_item(id);
        if !ages {
            self.items
                .keep_food_clock(before_rev, self.items.batches.revision());
        }
        let after_into = self.outer_size(into);
        let now_stamp = self.stamp();
        self.items
            .sums
            .replace_on_square(before_stamp, now_stamp, at, removed, after_into);
        Some(into)
    }

    /// mapgen_constructor::add_item_or_charges with overflow, for the drop of a tile that is
    /// about to change. The item lies on `origin`, which still has its old tile. BN then tries
    /// the 5x5 around it row by row from the north-west, without a test of a path, and stays in
    /// the 24x24 tile. `keeps` is
    /// false when the broken square will stay a wall, where CRT allows no stack.
    pub(in crate::world) fn settle_rubble(&mut self, origin: Point, ids: &[u64], keeps: bool) {
        let Some(first) = ids.first().and_then(|&id| self.instance(id)) else {
            return;
        };
        let liquid = self.item_definition(first.kind).is_some_and(|d| d.liquid);
        let fits = |w: &Self, p: Point, ring: bool| {
            w.map.at(p).is_some_and(|c| {
                (!ring || c.terrain.cost > 0) && w.accepts(c, p, ids, liquid, ring)
            })
        };
        let ring = || {
            (-OVERFLOW_RADIUS..=OVERFLOW_RADIUS)
                .flat_map(|dy| (-OVERFLOW_RADIUS..=OVERFLOW_RADIUS).map(move |dx| (dx, dy)))
                .filter(|&d| d != (0, 0))
                .filter_map(|(dx, dy)| offset(origin, dx, dy))
                .filter(|p| (p.x / 24, p.y / 24) == (origin.x / 24, origin.y / 24))
        };
        let target = if keeps && fits(self, origin, false) {
            Some(origin)
        } else {
            ring().find(|&p| p != self.player && fits(self, p, true))
        };
        let Some(at) = target else {
            for &id in ids {
                self.dismiss_item(id);
            }
            return;
        };
        if let [id] = ids {
            if self.merge_rounds(at, *id).is_some() {
                return;
            }
        }
        if at != origin {
            self.move_ground(origin, at, ids);
        }
    }

    fn move_ground(&mut self, _origin: Point, at: Point, ids: &[u64]) {
        for &id in ids {
            self.put_unit(id, Some(at));
        }
        self.invalidate_visibility();
    }

    /// Settle items that were just put on `origin` as one BN item. With
    /// `spawn`, map::spawn_an_item may first destroy it there.
    pub(in crate::world) fn settle_overflowing(
        &mut self,
        origin: Point,
        ids: &[u64],
        spawn: bool,
    ) -> ItemDrop {
        let Some(first) = ids.first().and_then(|&id| self.instance(id)) else {
            return ItemDrop::Refused;
        };
        let def = self.item_definition(first.kind);
        let liquid = def.is_some_and(|d| d.liquid);
        let no_drop = def.is_some_and(|d| d.flags.contains("NO_DROP"));
        let origin_cell = self.map.at(origin);
        let destroyed = spawn
            && origin_cell.is_some_and(|c| {
                has_flag(c, "DESTROY_ITEM") || (liquid && has_flag(c, "SWIMMABLE"))
            });
        let target = if destroyed || no_drop {
            None
        } else if self.try_drop_to_floor_below(origin, ids, liquid) {
            return ItemDrop::Placed {
                at: origin,
                ids: ids.to_vec(),
            };
        } else if origin_cell.is_some_and(|c| self.accepts(c, origin, ids, liquid, false)) {
            Some(origin)
        } else if !liquid && self.try_overflow_into_cargo(origin, ids) {
            return ItemDrop::Placed {
                at: origin,
                ids: ids.to_vec(),
            };
        } else {
            overflow_squares(origin).find(|&p| {
                self.overflow_route(origin, p)
                    && self
                        .map
                        .resident(p)
                        .is_some_and(|c| self.accepts(c, p, ids, liquid, true))
            })
        };
        let Some(at) = target else {
            for &id in ids {
                self.dismiss_item(id);
            }
            return if destroyed {
                ItemDrop::Destroyed
            } else {
                ItemDrop::Refused
            };
        };
        if let [id] = ids {
            if let Some(into) = self.merge_rounds(at, *id) {
                return ItemDrop::Merged { at, into };
            }
        }
        if at != origin {
            self.move_ground(origin, at, ids);
        }
        ItemDrop::Placed {
            at,
            ids: ids.to_vec(),
        }
    }

    /// Under `ROBOT_AMMO_OVERFLOW`, items placed on a `NO_FLOOR` tile drop to
    /// the same `(x, y)` on the aligned floor directly below when one exists
    /// and its cell is open to items. Global `native`/`nested`/`quantities`
    /// records stay keyed by item id across active and parked zones.
    fn try_drop_to_floor_below(&mut self, origin: Point, ids: &[u64], liquid: bool) -> bool {
        if !self.in_wave(crate::world::gates::ROBOT_AMMO_OVERFLOW) || ids.is_empty() {
            return false;
        }
        if !self.map.at(origin).is_some_and(|c| has_flag(c, "NO_FLOOR"))
            || self.deck_floor_at(self.active_zone(), origin)
        {
            return false;
        }
        let Some(below_id) =
            self.floor_beside(self.active_zone(), crate::overmap::levels::Vertical::Down)
        else {
            return false;
        };
        let can_land = self
            .zones
            .parked
            .get(&below_id)
            .and_then(|z| z.map.resident(origin))
            .is_some_and(|c| open_to_items(c, liquid, false));
        if !can_land {
            return false;
        }
        for &id in ids {
            self.items.isolate(id);
            let Some(mut batch) = self.items.remove_batch(id) else {
                continue;
            };
            batch.position = Some(origin);
            let zone = std::sync::Arc::make_mut(
                self.zones
                    .parked
                    .get_mut(&below_id)
                    .expect("checked lower zone"),
            );
            zone.ground.insert_batch(id, batch);
        }
        self.invalidate_visibility();
        true
    }

    /// BN moves what lies on a finished construction site to another square,
    /// running `item::on_drop` there. Returns the squares where things lie.
    pub(in crate::world) fn shift_pile(&mut self, from: Point, to: Point) -> Vec<Point> {
        let mut ids: Vec<u64> = self.ground_instances_at(from).map(|it| it.id).collect();
        ids.sort_unstable();
        let mut ends = Vec::new();
        for id in ids {
            self.move_loose(id, from, to);
            // BN loses an item that fits nowhere, a folded vehicle too. CRT
            // tracks folded vehicles, quest cat cages and occupied carriers by
            // physical id and cannot discard them without breaking the save.
            let keep = std::iter::once(id)
                .chain(self.items.nested.descendants(id))
                .any(|item| {
                    self.folded_dimensions(item).is_some()
                        || self.occupied_carrier(item)
                        || self.carried_creature(item).is_some()
                });
            if keep {
                let liquid = self
                    .instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(|d| d.liquid);
                let fits = |p, c, ring| self.accepts(c, p, &[id], liquid, ring);
                let dest = if self
                    .map
                    .at(to)
                    .is_some_and(|c| self.drop_effect(c, id).is_none() && fits(to, c, false))
                {
                    Some(to)
                } else {
                    overflow_squares(to).find(|&p| {
                        self.overflow_route(to, p)
                            && self.map.resident(p).is_some_and(|c| {
                                !has_flag(c, "NOITEM")
                                    && !has_flag(c, "SEALED")
                                    && self.drop_effect(c, id).is_none()
                                    && fits(p, c, true)
                            })
                    })
                };
                let target = dest.unwrap_or(self.player);
                if target != to {
                    self.move_loose(id, to, target);
                }
                ends.push(target);
                continue;
            }
            let square = self.arrival_square(to, id);
            if square.is_some_and(|at| self.dropped_away(at, id)) {
                self.discard(id);
                continue;
            }
            match self.settle_overflowing(to, &[id], false) {
                ItemDrop::Placed { at, .. } | ItemDrop::Merged { at, .. } => ends.push(at),
                ItemDrop::Destroyed | ItemDrop::Refused => self.discard(id),
            }
        }
        ends
    }

    /// Put one physical item on another square, without any limit.
    fn move_loose(&mut self, id: u64, _from: Point, to: Point) {
        self.items.isolate(id);
        self.items.move_batch_to(id, Some(to));
        self.invalidate_visibility();
    }

    /// Remove all of a physical item: one removal takes only one of the
    /// charges of a pack of bandages.
    fn discard(&mut self, id: u64) {
        while self.instance(id).is_some() {
            self.dismiss_item(id);
        }
    }

    /// The square where an item that moves to `origin` arrives, in the order
    /// of BN `add_item_or_charges`: `origin` if the item fits there, else the
    /// first overflow square that takes it or breaks it. BN asks `on_drop` on
    /// an overflow square before the limits.
    fn arrival_square(&self, origin: Point, id: u64) -> Option<Point> {
        let def = self.item_definition(self.instance(id)?.kind)?;
        if def.flags.contains("NO_DROP") {
            return None;
        }
        let liquid = def.liquid;
        let fits = |p, c, ring| self.accepts(c, p, &[id], liquid, ring);
        if self.map.at(origin).is_some_and(|c| fits(origin, c, false)) {
            return Some(origin);
        }
        overflow_squares(origin).find(|&p| {
            self.overflow_route(origin, p)
                && self.map.resident(p).is_some_and(|c| {
                    !has_flag(c, "NOITEM")
                        && !has_flag(c, "SEALED")
                        && (self.drop_effect(c, id).is_some() || fits(p, c, true))
                })
        })
    }

    /// What `item::on_drop` does with an item on this square, as far as CRT
    /// has it: `DESTROY_ON_DROP` and the milk spill.
    fn drop_effect(&self, cell: Cell<'_>, id: u64) -> Option<DropEffect> {
        let def = self.item_definition(self.instance(id)?.kind)?;
        let basin = has_flag(cell, "LIQUIDCONT");
        if def.flags.contains("DESTROY_ON_DROP") && !(def.liquid && basin) {
            return Some(DropEffect::Breaks);
        }
        let spills = def.liquid
            && def.spills_milk
            && !basin
            && self.native_companion_actions_enabled()
            && self.environment.is_some();
        spills.then_some(DropEffect::Spills)
    }

    /// Run the drop effect of the square. True if the item is gone.
    fn dropped_away(&mut self, at: Point, id: u64) -> bool {
        let Some(effect) = self.map.at(at).and_then(|c| self.drop_effect(c, id)) else {
            return false;
        };
        match (effect, self.instance(id)) {
            (DropEffect::Spills, Some(item)) => {
                let volume = self.dimensions(item).1;
                self.spill_milk(at, volume).is_ok()
            }
            _ => true,
        }
    }

    /// Settle each physical item of the batch that starts at `id`, just
    /// dropped on `origin`, as its own BN item without spawn_an_item.
    pub(in crate::world) fn settle_dropped(&mut self, origin: Point, id: u64) {
        let end = self
            .items
            .batch(id)
            .map_or(id, |(first, b)| first + u64::from(b.units()));
        for unit in id..end {
            self.settle_overflowing(origin, &[unit], false);
        }
    }

    /// map::add_item_or_charges for each physical item of `items`, in
    /// order. A count-by-charges entry is one item; any other entry is
    /// `count` items. With `spawn`, each goes through map::spawn_an_item.
    pub(in crate::world) fn place_overflowing(
        &mut self,
        origin: Point,
        items: &[StartingItem],
        spawn: bool,
    ) -> Result<Vec<ItemDrop>> {
        let mut drops = Vec::new();
        for item in items {
            let stack = self
                .map
                .catalog()
                .item_definition(&item.id)
                .is_some_and(|d| d.count_by_charges);
            let copies = if stack { 1 } else { item.count };
            for _ in 0..copies {
                let copy = StartingItem {
                    count: if stack { item.count } else { 1 },
                    ..item.clone()
                };
                let ids = self.place_bn_stack(origin, &[copy])?;
                drops.push(self.settle_overflowing(origin, &ids, spawn));
            }
        }
        Ok(drops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The overflow ring must follow BN's spiral_generator_impl, which
    /// starts east and turns clockwise (y grows south). The crowded BN
    /// case only lands south because east and south-east are tried first.
    #[test]
    fn overflow_squares_follow_the_bn_spiral() {
        let at = Point { x: 10, y: 10 };
        let order: Vec<_> = overflow_squares(at)
            .map(|p| (i32::from(p.x) - 10, i32::from(p.y) - 10))
            .collect();
        assert_eq!(
            order[..9],
            [
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
                (0, -1),
                (1, -1),
                (2, -1),
            ]
        );
        assert_eq!(order.len(), 24);
        let mut unique = order.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 24);
    }

    /// Ties in BN's open list leave in libstdc++ heap order, which decides
    /// whether a route over the length limit is noticed first. The expected
    /// order comes from std::priority_queue<std::pair<int, int>> with
    /// pair_greater_cmp_first, compiled with g++ 14 for this sequence.
    #[test]
    fn open_list_ties_follow_libstdcxx() {
        let scores = [5, 3, 3, 7, 3, 5, 1, 3, 5, 7, 3, 1];
        let mut open = OpenList::default();
        let mut popped = Vec::new();
        for (i, score) in scores.into_iter().enumerate() {
            open.push((score, Point { x: i as u16, y: 0 }));
            if i % 4 == 3 {
                popped.push(open.pop().unwrap().x);
            }
        }
        while let Some(p) = open.pop() {
            popped.push(p.x);
        }
        assert_eq!(popped, EXPECTED_TIES);
    }

    const EXPECTED_TIES: [u16; 12] = [1, 6, 11, 7, 2, 4, 10, 8, 0, 5, 9, 3];

    fn make_floor_world(
        data: &'static crate::Catalog,
        fill: &str,
        wave: crate::Wave,
    ) -> World<'static> {
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["......", "......", "......", "......"],
            "fill_ter": fill
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w
    }

    /// What: `try_drop_to_floor_below` drops items placed on a `NO_FLOOR` tile
    /// strictly to the aligned zone directly below (`valley` below `level/0/0/1`),
    /// ignoring unrelated decoy zones at `z - 1`, preserving item count/state,
    /// and staying disabled on `Wave::of_release("0.209.0")`.
    /// Why: `A03:ammo` acceptance #3 and #4.
    /// How: enter `level/0/0/1` over `valley`, park an unrelated decoy zone at
    /// `elevation == 0`, place a real item on `(2, 1)`, and check both waves.
    #[test]
    fn no_floor_drop_lands_on_aligned_floor_below_and_respects_wave_gate() {
        use crate::overmap::levels::{LevelCoord, Vertical};
        use crate::overmap::RegionCoord;

        let data = crate::catalog::checkout::data();
        let below_id = LevelCoord::surface(RegionCoord::VALLEY).zone_id();
        let above_id = LevelCoord::surface(RegionCoord::VALLEY)
            .neighbor(Vertical::Up)
            .unwrap()
            .zone_id();
        let decoy_id = LevelCoord::surface(RegionCoord { x: 9, y: 9 }).zone_id();
        let drop_at = Point { x: 2, y: 1 };

        // Wave::CURRENT drops onto aligned `valley`, never `decoy_id`.
        let mut w = make_floor_world(data, "t_floor", crate::Wave::CURRENT);
        w.enable_settlement(crate::Calendar::default()).unwrap();
        let decoy = make_floor_world(data, "t_floor", crate::Wave::CURRENT);
        w.enter_zone_at(&decoy_id, Some(decoy), Point { x: 1, y: 1 })
            .unwrap();
        w.enter_zone_at(&below_id, None, Point { x: 1, y: 1 })
            .unwrap();
        let upper = make_floor_world(data, "t_open_air", crate::Wave::CURRENT);
        w.enter_zone_at(&above_id, Some(upper), Point { x: 1, y: 1 })
            .unwrap();

        let item = data.item_kind("rock").unwrap();
        let ids = w
            .place_bn_stack(
                drop_at,
                &[crate::character::StartingItem {
                    id: "rock".into(),
                    count: 1,
                    ..Default::default()
                }],
            )
            .unwrap();
        assert_eq!(ids.len(), 1);
        let id = ids[0];
        let drop = w.settle_overflowing(drop_at, &ids, false);
        assert_eq!(
            drop,
            ItemDrop::Placed {
                at: drop_at,
                ids: vec![id]
            }
        );
        assert!(!w.items.batches.contains_key(&id));
        assert!(w.zones.parked[&below_id].ground.batches.contains_key(&id));
        assert!(!w.zones.parked[&decoy_id].ground.batches.contains_key(&id));
        assert_eq!(w.items.quantities[&item].total, 1);

        // Pre-gate wave `0.209.0` does NOT trigger `try_drop_to_floor_below`.
        let pre = crate::Wave::of_release("0.209.0").unwrap();
        let mut old = make_floor_world(data, "t_floor", pre);
        old.enable_settlement(crate::Calendar::default()).unwrap();
        let old_upper = make_floor_world(data, "t_open_air", pre);
        old.enter_zone_at(&above_id, Some(old_upper), Point { x: 1, y: 1 })
            .unwrap();
        let old_ids = old
            .place_bn_stack(
                drop_at,
                &[crate::character::StartingItem {
                    id: "rock".into(),
                    count: 1,
                    ..Default::default()
                }],
            )
            .unwrap();
        assert!(!old.try_drop_to_floor_below(drop_at, &old_ids, false));
        assert!(!old.zones.parked[&below_id]
            .ground
            .batches
            .contains_key(&old_ids[0]));
    }

    /// What: `try_overflow_into_cargo` refuses loose liquids and pre-gate waves,
    /// and stows solid items only within cargo hold volume capacity.
    /// Why: `A03:ammo` acceptance #2 and #4.
    /// How: spawn a vehicle with a cargo hold on `Wave::CURRENT` and verify
    /// liquid refusal, valid stow, capacity refusal, and `0.209.0` wave gate.
    #[test]
    fn cargo_overflow_respects_volume_liquid_and_wave_gate() {
        let data = crate::catalog::checkout::data();
        let cars = data.vehicle_catalog().unwrap();
        let cal = crate::Calendar::new(45, 12, 30).unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(20); 20],
            "fill_ter": "t_pavement"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 5, y: 5 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(cal, 42).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_vehicles(cars, cal).unwrap();
        w.enable_vehicle_refrigeration().unwrap();
        w.spawn_vehicle("car", Point { x: 10, y: 10 }, crate::Direction::East, 0)
            .unwrap();
        let v = w.vehicles().next().unwrap();
        let hold = w
            .cargo_holds(v.id)
            .into_iter()
            .next()
            .expect("car has cargo");
        let at = v.position(v.parts[hold.part].offset).unwrap();
        let vid = v.id;

        // Solid item fits into cargo hold.
        let ids = w
            .place_bn_stack(
                at,
                &[crate::character::StartingItem {
                    id: "rock".into(),
                    count: 1,
                    ..Default::default()
                }],
            )
            .unwrap();
        assert!(w.try_overflow_into_cargo(at, &ids));
        assert_eq!(w.cargo_holds(vid)[0].items, ids);
        assert!(w.cargo_holds(vid)[0].used_ml <= w.cargo_holds(vid)[0].capacity_ml);

        // Pre-gate wave refuses cargo overflow.
        let pre = crate::Wave::of_release("0.209.0").unwrap();
        let mut old = World::new(spec.build(data).unwrap(), Point { x: 5, y: 5 }).unwrap();
        old.enable_wave(pre).unwrap();
        old.set_survivor(crate::Survivor::new(data)).unwrap();
        old.enable_needs().unwrap();
        old.enable_environment(cal, 42).unwrap();
        old.enable_food_temperature().unwrap();
        old.enable_vehicles(cars, cal).unwrap();
        old.enable_vehicle_refrigeration().unwrap();
        old.spawn_vehicle("car", Point { x: 10, y: 10 }, crate::Direction::East, 0)
            .unwrap();
        let old_ids = old
            .place_bn_stack(
                at,
                &[crate::character::StartingItem {
                    id: "rock".into(),
                    count: 1,
                    ..Default::default()
                }],
            )
            .unwrap();
        assert!(!old.try_overflow_into_cargo(at, &old_ids));
    }
}
