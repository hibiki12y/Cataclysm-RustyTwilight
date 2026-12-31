//! BN's advanced inventory (advanced_inv.cpp), reduced to moving items
//! between the bag, the squares around the survivor and the cargo holds
//! beside them. Three BN activities price a move: a pickup into the bag, a
//! drop out of it (Character::item_handling_cost) and a move between two
//! places (pickup::cost_to_move_item).
mod bags;
mod materials;
mod nearby;
mod neighbor;

pub use nearby::{NearbyPlace, TransferRun};

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{has_flag, overflow::MAX_ITEMS_IN_SQUARE, World};
use crate::{world::gates, Item, ItemInstance, Point};

/// The load of a pane of the advanced inventory. Only a survivor has a limit
/// of the weight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PlaceLoad {
    pub weight_mg: u64,
    pub volume_ml: u64,
    pub capacity_mg: Option<u64>,
    pub capacity_ml: Option<u64>,
}

/// One end of a transfer. All places are within one square of the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TransferPlace {
    Bag,
    Ground(Point),
    /// A cargo part, by its zero-based index in the vehicle.
    Hold {
        vehicle: u32,
        part: usize,
    },
}

/// What to move. A whole place leaves deployed equipment, a named item does not.
#[derive(Clone, Copy, Debug)]
pub enum TransferWhat<'a> {
    Everything,
    /// `amount` counts charges of counted packs, else items; all if absent.
    Items {
        ids: &'a [u64],
        amount: Option<u32>,
    },
    /// What an interruption left of an earlier transfer. Items that are gone
    /// since then are no error.
    Rest {
        ids: &'a [u64],
        amount: u32,
    },
}

/// Why something stayed. The first reason met is reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferStays {
    NoRoom,
    TooHeavy,
    TooMany,
    Fixed,
    Interrupted,
    /// Somebody else's thing: taking it needs the question of the pickup list.
    Theirs,
}

/// Units are charges of a counted pack, else items.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransferReport {
    pub moved: u32,
    pub left: u32,
    pub reason: Option<TransferStays>,
    /// The type of all that moved. None if it was more than one.
    pub kind: Option<Item>,
}

impl TransferReport {
    /// Count what moved, and forget the type once another one joins.
    fn count(&mut self, units: u32, kind: Option<Item>) {
        if units > 0 {
            let same = self.moved == 0 || self.kind == kind;
            self.kind = kind.filter(|_| same);
            self.moved = self.moved.saturating_add(units);
        }
    }

    /// Add what the same command moved from another place.
    pub fn add(&mut self, other: Self) {
        self.count(other.moved, other.kind);
        self.left = self.left.saturating_add(other.left);
        self.reason = self.reason.or(other.reason);
    }
}

/// BN pickup::cost_to_move_item times the distance. The limit comes first.
pub(super) fn move_cost(weight_mg: u64, capacity_mg: u64, armed: bool, distance: u16) -> u32 {
    // Whole grams over the limit, then one move for each 100 g.
    let excess = weight_mg.saturating_sub(capacity_mg) / 100_000;
    let cost = (50 + 20 * u64::from(armed)).saturating_add(excess).min(400);
    cost as u32 * u32::from(distance.max(1))
}

/// BN Character::item_handling_cost. `plain` is the cost without `factor`,
/// so what it has above the base is the encumbrance of the hands.
fn put_down_cost(volume_ml: u64, plain: u32, factor: u32) -> u32 {
    let base = 100 + (volume_ml / 20).min(200) as u32;
    (base * factor + plain.saturating_sub(base)).min(400)
}

/// BN item::charges_per_volume: the charges of a pack that fit in `free_ml`.
fn charges_that_fit(free_ml: u64, stack_size: u32, volume_ml: u64) -> u64 {
    if volume_ml == 0 {
        return u64::MAX;
    }
    free_ml.saturating_mul(u64::from(stack_size.max(1))) / volume_ml
}

/// The time for `cost` moves at `speed`. `credit`, in hundredths of a move, is
/// what the time before has paid already, as BN's turns leave moves over.
pub(super) fn time_for(cost: u32, speed: u32, credit: &mut u64) -> u32 {
    let need = u64::from(cost) * 100;
    let speed = u64::from(speed.max(1));
    if *credit >= need {
        *credit -= need;
        return 0;
    }
    let time = (need - *credit).div_ceil(speed);
    *credit = *credit + time * speed - need;
    u32::try_from(time).unwrap_or(u32::MAX)
}

/// Available millilitres and milligrams, or no limit when storage is disabled.
#[derive(Clone, Copy)]
enum Space {
    Full,
    Available(Option<(u64, u64)>),
}

/// One item on its way.
struct Moving {
    id: u64,
    /// Units that this transfer asks of it, at most all of them.
    want: u32,
}

impl World<'_> {
    /// The bag, then squares by y and x, then holds by vehicle and part.
    pub fn transfer_places(&self) -> Vec<TransferPlace> {
        if !self.in_wave(gates::UI_ADVANCED_INVENTORY) {
            return Vec::new();
        }
        let mut places = vec![TransferPlace::Bag];
        for dy in -1..=1_i32 {
            for dx in -1..=1_i32 {
                let x = u16::try_from(i32::from(self.player.x) + dx);
                let y = u16::try_from(i32::from(self.player.y) + dy);
                let (Ok(x), Ok(y)) = (x, y) else { continue };
                let p = Point { x, y };
                if self.can_access_items(p) {
                    places.push(TransferPlace::Ground(p));
                }
            }
        }
        let mut holds = Vec::new();
        // A temporary neighbor view has only the far map. Do not measure
        // food temperature inside an unreachable vehicle on the home map.
        for v in self
            .vehicles()
            .filter(|v| v.zone == self.active_zone() && v.speed == 0)
        {
            for hold in self.cargo_holds(v.id) {
                if self.reachable_hold(v.id, hold.part).is_some() {
                    holds.push((v.id, hold.part));
                }
            }
        }
        holds.sort_unstable();
        places.extend(
            holds
                .into_iter()
                .map(|(vehicle, part)| TransferPlace::Hold { vehicle, part }),
        );
        places
    }

    /// The square of a hold that the survivor can reach on this floor.
    pub fn transfer_hold_square(&self, vehicle: u32, part: usize) -> Option<Point> {
        self.reachable_hold(vehicle, part)
    }

    fn reachable_hold(&self, vehicle: u32, part: usize) -> Option<Point> {
        if !self.in_wave(gates::UI_ADVANCED_INVENTORY) {
            return None;
        }
        let v = self
            .vehicle(vehicle)
            .filter(|v| v.zone == self.active_zone() && v.speed == 0)?;
        let at = v.position(v.parts.get(part)?.offset)?;
        (self.player.x.abs_diff(at.x) <= 1
            && self.player.y.abs_diff(at.y) <= 1
            && self.is_cargo_hold(vehicle, part))
        .then_some(at)
    }

    /// Whether [`World::transfer_places`] lists this place.
    fn place_in_reach(&self, place: TransferPlace) -> bool {
        self.in_wave(gates::UI_ADVANCED_INVENTORY)
            && match place {
                TransferPlace::Bag => true,
                TransferPlace::Ground(p) => self.can_access_items(p),
                TransferPlace::Hold { vehicle, part } => {
                    self.reachable_hold(vehicle, part).is_some()
                }
            }
    }

    /// Whether [`World::place_items`] lists this item there.
    fn lies_at(&self, id: u64, place: TransferPlace) -> bool {
        self.place_in_reach(place)
            && self.can_be_moved(id)
            && match place {
                TransferPlace::Bag => self
                    .instance(id)
                    .is_some_and(|it| it.position.is_none() && !it.equipped),
                TransferPlace::Ground(p) => {
                    self.instance(id).is_some_and(|it| it.position == Some(p))
                }
                TransferPlace::Hold { vehicle, part } => self.hold_has(vehicle, part, id),
            }
    }

    /// Loose liquid and hidden items never move.
    fn can_be_moved(&self, id: u64) -> bool {
        self.stored_item(id).is_some_and(|it| {
            self.item_definition(it.kind).map_or(true, |def| {
                !def.liquid && !def.flags.contains("HIDDEN_ITEM")
            })
        })
    }

    /// Ids that a transfer from here can name, ascending. Loose liquid and
    /// hidden items never move, and the bag holds no equipment.
    pub fn place_items(&self, place: TransferPlace) -> Vec<u64> {
        if !self.in_wave(gates::UI_ADVANCED_INVENTORY) {
            return Vec::new();
        }
        let mut ids: Vec<u64> = match place {
            TransferPlace::Bag => self
                .instances()
                .filter(|it| it.position.is_none() && !it.equipped)
                .map(|it| it.id)
                .collect(),
            TransferPlace::Ground(p) if self.can_access_items(p) => {
                self.ground_instances_at(p).map(|it| it.id).collect()
            }
            TransferPlace::Ground(_) => Vec::new(),
            TransferPlace::Hold { vehicle, part }
                if self.reachable_hold(vehicle, part).is_some() =>
            {
                self.cargo_holds(vehicle)
                    .into_iter()
                    .find(|h| h.part == part)
                    .map_or_else(Vec::new, |h| h.items)
            }
            TransferPlace::Hold { .. } => Vec::new(),
        };
        ids.retain(|&id| self.can_be_moved(id));
        ids.sort_unstable();
        ids
    }

    /// [`World::place_items`] in groups of items that look the same, each
    /// ascending and in the order of their first ids.
    pub fn place_groups(&self, place: TransferPlace) -> Vec<Vec<u64>> {
        self.groups_by(place, |_| None)
    }

    /// Items with different marks never share a group.
    fn groups_by(
        &self,
        place: TransferPlace,
        mark: impl Fn(u64) -> Option<(u64, bool)>,
    ) -> Vec<Vec<u64>> {
        let mut groups: Vec<Vec<u64>> = Vec::new();
        // Only items of one type can be alike.
        let mut of_kind: BTreeMap<Item, Vec<usize>> = BTreeMap::new();
        for id in self.place_items(place) {
            let Some(item) = self.stored_item(id) else {
                continue;
            };
            let known = of_kind.entry(item.kind).or_default();
            let own = mark(id);
            let alike = known.iter().find(|&&group| {
                let first = groups[group][0];
                mark(first) == own && self.same_item_stack(first, id)
            });
            match alike {
                Some(&group) => groups[group].push(id),
                None => {
                    known.push(groups.len());
                    groups.push(vec![id]);
                }
            }
        }
        groups
    }

    /// Whether nothing tells two items apart but their ids.
    pub fn same_item_stack(&self, a: u64, b: u64) -> bool {
        self.items.native.same(a, b) && self.alike(a, b)
    }

    /// Whether BN lists two items of the survivor on one line. The letter is
    /// that of the line, and an item with things inside stays alone.
    pub fn same_inventory_line(&self, a: u64, b: u64) -> bool {
        let empty = |id| self.nested(id).next().is_none() && !self.holds_animal(id);
        self.items.native.same_but_letter(a, b) && empty(a) && empty(b) && self.alike(a, b)
    }

    /// The same for two packs of a pile, which can differ in their charges.
    pub(super) fn same_but_charges(&self, a: u64, b: u64) -> bool {
        self.items.native.same_but_letter(a, b) && self.alike_but_charges(a, b)
    }

    /// Whether this pack holds nothing but its charges.
    pub(super) fn plain_pack(&self, id: u64) -> bool {
        self.contents(id).is_none() && self.nested(id).next().is_none() && !self.holds_animal(id)
    }

    fn alike(&self, a: u64, b: u64) -> bool {
        self.item_units(a) == self.item_units(b) && self.alike_but_charges(a, b)
    }

    fn alike_but_charges(&self, a: u64, b: u64) -> bool {
        let batch = |id| {
            let cargo = self.items.cargo.get(&id).copied();
            cargo.or_else(|| self.items.batch(id).map(|(_, batch)| batch))
        };
        let (Some(x), Some(y)) = (batch(a), batch(b)) else {
            return false;
        };
        let plain = |id: u64| {
            !self.items.provenance.contains_key(&id)
                && !self.items.alterations.contains_key(&id)
                && !self.items.robot_items.contains_key(&id)
                && !self.items.ammo.installed.contains_key(&id)
                && !self.items.ammo.mods.contains_key(&id)
                && self.conjured_seconds(id).is_none()
                && !self.fuse_burning(id)
        };
        let filled =
            |c: Option<super::LiquidStack>| c.map(|c| (c.kind, c.charges, c.poison, c.marks));
        let ammo = &self.items.ammo;
        let load = |id| ammo.loads.get(&id).map(|l| (l.ammo, l.rounds));
        x.kind == y.kind
            && x.damage == y.damage
            && x.born_at == y.born_at
            && x.rot_delta == y.rot_delta
            && x.stored_charges == y.stored_charges
            && filled(x.contents) == filled(y.contents)
            && x.gas_mask.is_none()
            && y.gas_mask.is_none()
            && load(a) == load(b)
            && ammo.condition.get(&a) == ammo.condition.get(&b)
            && ammo.modes.get(&a) == ammo.modes.get(&b)
            && ammo.preferred.get(&a) == ammo.preferred.get(&b)
            && plain(a)
            && plain(b)
    }

    /// Whether `to` has room for at least a unit of one of the items `ids`.
    pub fn transfer_fits(&self, ids: &[u64], to: TransferPlace) -> bool {
        ids.iter().any(|&id| {
            let units = self.item_units(id);
            let it = Moving { id, want: units };
            self.transfer_room(&it, None, to)
                .is_ok_and(|(n, _)| n == units || n > 0 && self.divisible(id))
        })
    }

    /// An item on a map, in the bag or in a hold.
    pub(in crate::world) fn stored_item(&self, id: u64) -> Option<ItemInstance> {
        self.instance(id).or_else(|| self.cargo_item(id))
    }

    /// Charges of a counted pack, else one.
    pub fn item_units(&self, id: u64) -> u32 {
        self.stored_item(id)
            .and_then(|it| self.pack_charges_for(it))
            .map_or(1, u32::from)
    }

    /// Check the exact piece of gear as it will be carried. Neither time nor
    /// item callbacks run while the survivor is browsing the pickup list.
    pub fn pickup_gear_preview(&self, from: TransferPlace, id: u64) -> crate::Outcome {
        use crate::Outcome;
        if from == TransferPlace::Bag || !self.lies_at(id, from) {
            return Outcome::Blocked;
        }
        let mut next = self.clone();
        if let TransferPlace::Hold { vehicle, .. } = from {
            if next.take_from_hold(id, vehicle).is_err() {
                return Outcome::Blocked;
            }
            let zone = next.active_zone().to_owned();
            next.drop_stored_items(&zone, next.player, std::iter::once(id));
        } else {
            match next.pickup_preview(id) {
                Outcome::PickedUp(_) => {}
                direct => return direct,
            }
        }
        let Some(item) = next.instance(id) else {
            return Outcome::Blocked;
        };
        next.collect(item);
        next.gear_change(id)
    }

    /// Predict what the selected units add to the pack. Counted charges
    /// use the same rounding as moving part of that pack into the bag.
    pub fn transfer_dimensions(&self, id: u64, units: u32) -> (u64, u64) {
        if units == 0 {
            return (0, 0);
        }
        if units < self.item_units(id) {
            if let Some(def) = self
                .stored_item(id)
                .and_then(|item| self.item_definition(item.kind))
            {
                let count = u16::try_from(units).unwrap_or(u16::MAX);
                return (def.weight_for(count), def.volume_for(count));
            }
        }
        self.stored_dimensions(id)
    }

    fn stored_dimensions(&self, id: u64) -> (u64, u64) {
        match self.instance(id) {
            Some(it) => self.dimensions(it),
            None => self.cargo_dimensions(id).unwrap_or_default(),
        }
    }

    /// BN item::is_bucket_nonempty: an open watertight vessel with contents.
    fn filled_open_bucket(&self, id: u64) -> bool {
        let contents = match self.items.cargo.get(&id) {
            Some(batch) => batch.contents,
            None => self.contents(id),
        };
        contents.is_some()
            && self
                .stored_item(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|def| {
                    def.unseals_into.is_none()
                        && def.container.is_some_and(|c| c.watertight && !c.seals)
                })
    }

    /// Items that this destination never takes, from this source.
    fn fixed_item(&mut self, id: u64, from: TransferPlace, to: TransferPlace) -> bool {
        self.fixed_item_to(id, from, to.into())
    }

    fn fixed_item_to(&mut self, id: u64, from: TransferPlace, target: NearbyPlace) -> bool {
        let to = target.place;
        let Some(item) = self.stored_item(id) else {
            return true;
        };
        let needs_container = self.needs_container(item.kind);
        let fixed = match to {
            TransferPlace::Bag => needs_container || self.filled_open_bucket(id),
            TransferPlace::Ground(_) => {
                needs_container
                    || from == TransferPlace::Bag && self.drop_cost(id, item.count).is_err()
            }
            TransferPlace::Hold { .. } => {
                self.conjured_seconds(id).is_some()
                    || self.fuse_burning(id)
                    || self.filled_open_bucket(id)
            }
        };
        #[cfg(feature = "lua")]
        if !fixed && from == TransferPlace::Bag {
            if let Some(dir) = target.edge {
                return !self.allow_lua_neighbor_drop(id, item.count, dir);
            }
            let at = match to {
                TransferPlace::Ground(p) => Some(p),
                TransferPlace::Hold { vehicle, part } => self.reachable_hold(vehicle, part),
                TransferPlace::Bag => None,
            };
            if let Some(position) = at {
                return !self.allow_lua_item(crate::Action::Drop {
                    id,
                    count: item.count,
                    position,
                });
            }
        }
        fixed
    }

    /// Whether a pack can be divided without losing state of its own.
    pub(super) fn divisible(&self, id: u64) -> bool {
        let batch = match self.items.cargo.get(&id) {
            Some(&batch) => batch,
            None => match self.items.batch(id) {
                Some((_, batch)) => batch,
                None => return false,
            },
        };
        batch.contents.is_none()
            && batch.stored_charges.is_none()
            && batch.gas_mask.is_none()
            && !self.items.provenance.contains_key(&id)
            && self.conjured_seconds(id).is_none()
            && self.items.last_id < u64::MAX
            && (batch.kind == crate::Item::Bandage
                || self.items.quantities[&batch.kind].total < self.quantity_limit())
    }

    /// Divide `count` charges off a divisible pack. The new pack stays where
    /// the old one is; the old one keeps its id and the other charges. A new
    /// pack in a hold is not yet in the lists of the vehicle.
    pub(in crate::world) fn divide_pack(&mut self, id: u64, count: u32) -> Result<u64> {
        let units = self.item_units(id);
        ensure!(
            count > 0 && count < units && self.divisible(id),
            "cannot divide this pack"
        );
        let count = u16::try_from(count)?;
        let rest = u16::try_from(units)? - count;
        let new_id = self.items.last_id + 1;
        let held = self.items.cargo.contains_key(&id);
        let mut batch = if held {
            self.items.cargo[&id]
        } else {
            *self.items.isolate(id)
        };
        if batch.kind == crate::Item::Bandage {
            // The count is the applications, so the total stays.
            if held {
                self.items.cargo.get_mut(&id).context("missing pack")?.count = rest;
            } else {
                self.items.isolate(id).count = rest;
                if let Some(p) = batch.position {
                    self.items.remove_ground(p, batch.kind, u32::from(count));
                }
            }
            batch.count = count;
        } else {
            let q = self
                .items
                .quantities
                .get_mut(&batch.kind)
                .context("missing totals")?;
            q.total += 1;
            if !held && batch.position.is_none() {
                q.carried += 1;
            }
            self.items.portions.insert(id, rest);
            self.items.portions.insert(new_id, count);
        }
        self.items.last_id = new_id;
        self.items.native.divide(id, new_id);
        if held {
            self.items.cargo.insert(new_id, batch);
        } else {
            self.items.insert_batch(new_id, batch);
        }
        Ok(new_id)
    }

    /// What lies at a place, and the most it holds.
    pub fn place_load(&self, place: TransferPlace) -> PlaceLoad {
        let sum = |ids: &[u64]| {
            ids.iter().fold((0_u64, 0_u64), |(weight, volume), &id| {
                let (mg, ml) = self.stored_dimensions(id);
                (weight.saturating_add(mg), volume.saturating_add(ml))
            })
        };
        match place {
            TransferPlace::Bag => {
                let load = self.load();
                PlaceLoad {
                    weight_mg: load.weight_mg,
                    volume_ml: load.volume_ml,
                    capacity_mg: Some(load.capacity_mg),
                    capacity_ml: Some(load.storage_ml),
                }
            }
            TransferPlace::Ground(at) => {
                let (weight_mg, volume_ml) = sum(&self.place_items(place));
                let cell = self.map.at(at);
                PlaceLoad {
                    weight_mg,
                    volume_ml,
                    capacity_mg: None,
                    capacity_ml: cell.and_then(|c| c.furniture.unwrap_or(c.terrain).max_volume_ml),
                }
            }
            TransferPlace::Hold { vehicle, part } => {
                let holds = self.cargo_holds(vehicle);
                let hold = holds.iter().find(|hold| hold.part == part);
                PlaceLoad {
                    weight_mg: sum(&self.place_items(place)).0,
                    volume_ml: hold.map_or(0, |hold| hold.used_ml),
                    capacity_mg: None,
                    capacity_ml: hold.map(|hold| hold.capacity_ml),
                }
            }
        }
    }

    /// The destination can be on another map. Count only its own stacks.
    fn transfer_space(&self, to: TransferPlace) -> Result<Space> {
        let limit = match to {
            TransferPlace::Bag => self.limited_inventory().then(|| {
                let load = self.load();
                (
                    load.storage_ml.saturating_sub(load.volume_ml),
                    load.capacity_mg
                        .saturating_mul(4)
                        .saturating_sub(load.weight_mg),
                )
            }),
            TransferPlace::Ground(p) => {
                let cell = self.map.at(p).context("missing square")?;
                let max = cell.furniture.unwrap_or(cell.terrain).max_volume_ml;
                let (stored, count) = self.square_load(p, &[]);
                if count >= MAX_ITEMS_IN_SQUARE {
                    return Ok(Space::Full);
                }
                Some((max.unwrap_or(0).saturating_sub(stored), u64::MAX))
            }
            TransferPlace::Hold { vehicle, part } => {
                let (free_ml, count) = self
                    .hold_room(vehicle, part)
                    .context("missing cargo hold")?;
                if count >= MAX_ITEMS_IN_SQUARE {
                    return Ok(Space::Full);
                }
                Some((free_ml, u64::MAX))
            }
        };
        Ok(Space::Available(limit))
    }

    /// The units of `it` that the destination takes, and the reason if that is
    /// not all of `want`.
    fn transfer_room(
        &self,
        it: &Moving,
        from: Option<TransferPlace>,
        to: TransferPlace,
    ) -> Result<(u32, Option<TransferStays>)> {
        self.transfer_room_in(it, from, self.transfer_space(to)?)
    }

    fn transfer_room_in(
        &self,
        it: &Moving,
        from: Option<TransferPlace>,
        space: Space,
    ) -> Result<(u32, Option<TransferStays>)> {
        let item = self.stored_item(it.id).context("missing item")?;
        // BN skips other people's things when it moves items, including cargo
        // inside a claimed vehicle hold.
        let owned = match from {
            Some(TransferPlace::Hold { vehicle, .. }) => {
                self.vehicle_claimant(vehicle).is_some() || self.foreign_item(it.id).is_some()
            }
            Some(TransferPlace::Ground(_)) => self.foreign_item(it.id).is_some(),
            Some(TransferPlace::Bag) => false,
            None => {
                self.foreign_item(it.id).is_some()
                    || (item.position.is_none()
                        && self.vehicles().any(|v| {
                            self.vehicle_claimant(v.id).is_some() && v.cargo.contains(&it.id)
                        }))
            }
        };
        if owned && !self.theft_allowed() {
            return Ok((0, Some(TransferStays::Theirs)));
        }
        let Space::Available(limit) = space else {
            return Ok((0, Some(TransferStays::TooMany)));
        };
        let Some((free_ml, free_mg)) = limit else {
            return Ok((it.want, None));
        };
        let fits = |(mg, ml): (u64, u64)| ml <= free_ml && mg <= free_mg;
        let size = |n: u32| self.transfer_dimensions(it.id, n);
        let whole = size(it.want);
        if fits(whole) {
            return Ok((it.want, None));
        }
        let heavy = if whole.1 <= free_ml {
            TransferStays::TooHeavy
        } else {
            TransferStays::NoRoom
        };
        let def = self.item_definition(item.kind);
        let Some(def) = def.filter(|_| self.pack_charges_for(item).is_some()) else {
            return Ok((0, Some(heavy)));
        };
        if !self.divisible(it.id) {
            return Ok((0, Some(heavy)));
        }
        let by_volume = charges_that_fit(free_ml, def.stack_size, def.volume_ml.max(0) as u64);
        let unit = def.weight_for(1);
        let by_weight = free_mg.checked_div(unit).unwrap_or(u64::MAX);
        let reason = if by_weight < by_volume {
            TransferStays::TooHeavy
        } else {
            TransferStays::NoRoom
        };
        let n = by_volume.min(by_weight).min(u64::from(it.want)) as u32;
        let n = if n > 0 && fits(size(n)) { n } else { 0 };
        Ok((n, (n < it.want).then_some(reason)))
    }

    /// Move one whole item to the other place. A new part of a pack that was
    /// divided in a hold is not yet in the lists of the vehicle.
    fn carry_over(
        &mut self,
        id: u64,
        from: TransferPlace,
        to: TransferPlace,
        listed: bool,
    ) -> Result<()> {
        if to == TransferPlace::Bag {
            let item = self.stow_item(id, from, listed)?;
            self.finish_stow(item);
            return Ok(());
        }
        if let (TransferPlace::Hold { vehicle, .. }, true) = (from, listed) {
            self.take_from_hold(id, vehicle)?;
        }
        let zone = self.active_zone().to_owned();
        match (from, to) {
            (TransferPlace::Hold { .. }, TransferPlace::Hold { vehicle, part }) => {
                self.list_in_hold(id, vehicle, part);
            }
            (TransferPlace::Hold { .. }, TransferPlace::Ground(p)) => {
                self.drop_stored_items(&zone, p, std::iter::once(id));
                self.settle_overflowing(p, &[id], false);
            }
            (_, TransferPlace::Hold { vehicle, part }) => {
                self.put_in_hold(id, vehicle, part)?;
            }
            (TransferPlace::Ground(_source), TransferPlace::Ground(p)) => {
                self.put_unit(id, Some(p));
                self.settle_overflowing(p, &[id], false);
            }
            (TransferPlace::Bag, TransferPlace::Ground(p)) => {
                let count = self.instance(id).context("missing item")?.count;
                self.drop_item(id, count, p);
                self.settle_overflowing(p, &[id], false);
            }
            (_, TransferPlace::Bag) => unreachable!("already stowed"),
        }
        Ok(())
    }

    /// Put an item of the ground into the bag, without wielding or wearing it.
    fn stow_item(&mut self, id: u64, from: TransferPlace, listed: bool) -> Result<ItemInstance> {
        if let TransferPlace::Hold { vehicle, .. } = from {
            if listed {
                self.take_from_hold(id, vehicle)?;
            }
            let zone = self.active_zone().to_owned();
            self.drop_stored_items(&zone, self.player, std::iter::once(id));
        }
        let item = self.instance(id).context("missing item")?;
        // A transfer reports for itself, so it leaves no record of a pickup.
        self.collect(item);
        Ok(item)
    }

    /// Hooks can inspect the survivor's surroundings. Call them only after
    /// restoring the original map for a pickup from a neighboring square.
    fn finish_stow(&mut self, _item: ItemInstance) {
        #[cfg(feature = "lua")]
        self.lua_after_item(
            crate::Action::Pickup(_item.id),
            crate::Outcome::PickedUp(_item.kind),
            [None, None],
        );
    }

    pub(super) fn transfer_ready(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::UI_ADVANCED_INVENTORY),
            "this game has no transfer"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
        ensure!(!self.is_riding(), "you cannot do that while riding");
        ensure!(
            self.vehicle_at(self.player).map_or(true, |v| v.speed == 0),
            "stop the vehicle first"
        );
        Ok(())
    }

    /// Why `from` cannot give to `to` at all, whatever the items are.
    pub fn check_transfer(&self, from: TransferPlace, to: TransferPlace) -> Result<()> {
        self.transfer_ready()?;
        ensure!(from != to, "choose two different places");
        ensure!(
            self.place_in_reach(from) && self.place_in_reach(to),
            "that place is out of reach"
        );
        self.check_destination(to)
    }

    fn check_destination(&self, to: TransferPlace) -> Result<()> {
        match to {
            TransferPlace::Bag => {}
            TransferPlace::Ground(p) => {
                let cell = self.map.at(p).context("missing square")?;
                ensure!(
                    self.can_drop_at(p) && !has_flag(cell, "DESTROY_ITEM"),
                    "you cannot put items there"
                );
            }
            TransferPlace::Hold { vehicle, part } => ensure!(
                self.hold_room(vehicle, part).is_some(),
                "that cargo hold is broken"
            ),
        }
        Ok(())
    }

    /// Move items from one place to another. What has no room stays and is
    /// counted. Each item is paid at once, so an interruption leaves the rest.
    pub fn transfer(
        &mut self,
        from: TransferPlace,
        what: TransferWhat<'_>,
        to: TransferPlace,
    ) -> Result<TransferReport> {
        let run = self.transfer_run(from.into(), what, to.into())?;
        let mut report = run.report;
        if run.interrupted && report.left > 0 {
            // Legacy single-place reports keep the first refusal, if any.
            report.reason = report.reason.or(Some(TransferStays::Interrupted));
        }
        Ok(report)
    }

    /// The items of [`TransferWhat::Everything`], ascending.
    pub fn loose_items(&self, place: TransferPlace) -> Vec<u64> {
        let mut ids = self.place_items(place);
        if let TransferPlace::Ground(p) = place {
            ids.retain(|&id| {
                self.instance(id)
                    .is_some_and(|it| !self.stays_on_floor(it.kind, p))
            });
        }
        ids
    }

    /// Validate all requested ids before separating or moving any of them.
    fn transfer_selection(
        &self,
        from: TransferPlace,
        what: TransferWhat<'_>,
    ) -> Result<(Vec<u64>, u32)> {
        let candidates = self.place_items(from);
        let (mut ids, amount) = match what {
            TransferWhat::Everything => (self.loose_items(from), u32::MAX),
            TransferWhat::Items { ids, amount } => {
                let mut ids = ids.to_vec();
                ids.sort_unstable();
                ids.dedup();
                ensure!(
                    !ids.is_empty() && ids.iter().all(|id| candidates.binary_search(id).is_ok()),
                    "no such item there"
                );
                let units = ids
                    .iter()
                    .map(|&id| self.item_units(id))
                    .fold(0_u32, u32::saturating_add);
                let amount = amount.unwrap_or(units);
                ensure!((1..=units).contains(&amount), "invalid amount");
                (ids, amount)
            }
            TransferWhat::Rest { ids, amount } => {
                let there: BTreeSet<u64> = candidates.into_iter().collect();
                let wanted: BTreeSet<u64> = ids.iter().copied().collect();
                (wanted.intersection(&there).copied().collect(), amount)
            }
        };
        if from == TransferPlace::Bag {
            ids.sort_by_key(|&id| (self.stored_dimensions(id).1, Reverse(id)));
        } else {
            ids.reverse();
        }
        Ok((ids, amount))
    }

    fn transfer_drop_cost(&self, id: u64) -> Result<u32> {
        let volume = self.stored_dimensions(id).1;
        let item = self.instance(id).context("missing item")?;
        let handcuffed = self
            .weapon()
            .is_some_and(|kind| self.item_id(kind) == "e_handcuffs");
        let factor = if handcuffed {
            4
        } else if self.grabbed() {
            2
        } else {
            1
        };
        Ok(put_down_cost(volume, self.handling_moves(item), factor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN pickup::cost_to_move_item with its limit of 400 before the distance.
    /// Weights around the limit of a survivor of strength 8 (45 kg).
    #[test]
    fn a_move_between_places_costs_as_in_bn() {
        let cost = |g: u64, distance| move_cost(g * 1000, 45_000_000, false, distance);
        assert_eq!(cost(80_000, 1), 400);
        assert_eq!(cost(79_999, 1), 399);
        assert_eq!(cost(45_099, 1), 50);
        assert_eq!(cost(45_100, 1), 51);
        assert_eq!(cost(180_000, 2), 800);
        assert_eq!(cost(100, 0), 50);
        assert_eq!(move_cost(0, 0, true, 3), 210);
    }

    /// BN Character::item_handling_cost: the factor for handcuffs or a grab
    /// comes before the encumbrance of the hands, and 400 is the limit.
    #[test]
    fn a_put_down_costs_as_in_bn() {
        assert_eq!(put_down_cost(500, 125, 1), 125);
        assert_eq!(put_down_cost(500, 125, 2), 250);
        assert_eq!(put_down_cost(500, 125, 4), 400);
        assert_eq!(put_down_cost(500, 145, 2), 270);
        assert_eq!(put_down_cost(500, 400, 1), 400);
    }

    /// Rounding up each item on its own would be slower than BN's turns,
    /// which keep the moves that are left over.
    #[test]
    fn the_clock_keeps_what_is_left_over() {
        let mut credit = 0;
        let times: Vec<_> = (0..3).map(|_| time_for(50, 75, &mut credit)).collect();
        assert_eq!(times, [67, 67, 66]);
        assert_eq!(charges_that_fit(100, 100, 250), 40);
        assert_eq!(charges_that_fit(0, 100, 0), u64::MAX);
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;
    use crate::{catalog::checkout, world::LiquidStack, MapSpec, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    fn world() -> World<'static> {
        let data = checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_manual_pickup(true);
        w
    }

    /// Put one item under the survivor and return its id.
    fn under(w: &mut World<'_>, id: &str, count: u16) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        let next = w.items.last_id + 1;
        w.place_ground_stack(HERE, kind, count).unwrap();
        next
    }

    /// A labelled item moved into the bag once left a record of a pickup that
    /// the next load refused. Move one, save and load.
    #[test]
    fn a_labelled_item_stowed_by_a_transfer_loads_again() {
        let mut w = world();
        // An automatic pickup rule leaves the bag without a limit.
        w.set_manual_pickup(false);
        let rock = under(&mut w, "rock", 1);
        w.update_item_state(rock, |s| {
            s.vars.insert("item_label".into(), "Ada".into());
        })
        .unwrap();
        let report = w
            .transfer(
                TransferPlace::Ground(HERE),
                TransferWhat::Everything,
                TransferPlace::Bag,
            )
            .unwrap();
        assert_eq!(report.moved, 1);
        let snapshot = w.snapshot().unwrap();
        let mut copy = world();
        copy.set_manual_pickup(false);
        copy.restore_snapshot(&snapshot, |_| unreachable!())
            .unwrap();
        assert!(copy.instance(rock).unwrap().position.is_none());
    }

    /// Rows group items that look the same. Magazines with other rounds, guns
    /// with other dirt or fire mode, and vessels with other poison do not.
    #[test]
    fn states_that_differ_give_separate_rows() {
        let water = checkout::data().item_kind("water_clean").unwrap();
        let load = |w: &mut World<'_>, id: u64, rounds: u16| {
            let ammo = checkout::data().item_kind("9mm").unwrap();
            w.items
                .ammo
                .loads
                .insert(id, super::super::ammunition::Load { ammo, rounds });
        };
        type Change<'a> = &'a dyn Fn(&mut World<'_>, u64);
        let poisoned = |w: &mut World<'_>, id: u64, poison: u8| {
            let stack = LiquidStack {
                id: 1000 + id,
                kind: water,
                charges: 1,
                poison,
                marks: Default::default(),
            };
            w.items.isolate(id).contents = Some(stack);
        };
        let cases: [(&str, Change, Change); 4] = [
            ("glockmag", &|w, id| load(w, id, 5), &|w, id| load(w, id, 6)),
            ("glock_19", &|_, _| {}, &|w, id| {
                w.items.ammo.condition.insert(id, Default::default());
            }),
            ("glock_19", &|_, _| {}, &|w, id| {
                w.items.ammo.modes.insert(id, "AUTO".into());
            }),
            ("bottle_plastic", &|w, id| poisoned(w, id, 0), &|w, id| {
                poisoned(w, id, 2)
            }),
        ];
        for (kind, first, second) in cases {
            let mut w = world();
            let a = under(&mut w, kind, 1);
            let b = under(&mut w, kind, 1);
            let place = TransferPlace::Ground(HERE);
            first(&mut w, a);
            first(&mut w, b);
            assert_eq!(w.place_groups(place).len(), 1, "{kind}");
            second(&mut w, b);
            assert_eq!(w.place_groups(place).len(), 2, "{kind}");
        }
    }

    /// What: the short questions about one item, one place and one hold give
    /// the answers of the full lists.
    /// Why: a transfer asks the short ones for each item, and the client shows
    /// the lists.
    /// How: put items on the floor, in the bag, in a trunk and in a broken
    /// trunk, and compare the answers for each pair of an item and a place.
    #[test]
    fn single_answers_agree_with_the_lists() {
        let data = checkout::data();
        let cars = crate::vehicles::VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","item":"rock","location":"structure",
                    "symbol":"+","durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
                {"type":"vehicle_part","id":"trunk","item":"rock","symbol":"#","durability":50,
                    "size":"5 L","flags":["CARGO"]},
                {"type":"vehicle","id":"cart","name":"cart",
                    "parts":[{"x":0,"y":0,"parts":["frame","trunk"]}]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec!["....."; 5],"fill_ter":"t_floor"})).unwrap();
        let here = Point { x: 2, y: 2 };
        let mut w = World::new(spec.build(data).unwrap(), here).unwrap();
        let time = crate::Calendar::new(0, 12, 14).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(time, 42).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_vehicles(&cars, time).unwrap();
        w.enable_vehicle_refrigeration().unwrap();
        let sides = [Point { x: 3, y: 2 }, Point { x: 1, y: 2 }];
        let far = Point { x: 0, y: 0 };
        let mut places = vec![TransferPlace::Bag];
        for at in sides {
            let vehicle = w
                .spawn_vehicle("cart", at, crate::Direction::East, 0)
                .unwrap();
            places.push(TransferPlace::Hold { vehicle, part: 1 });
        }
        let rag = data.item_kind("rag").unwrap();
        let rag = w.give_starting_item(rag).unwrap();
        let north = Point { x: 2, y: 1 };
        let mut ids: Vec<_> = (0..3)
            .map(|_| w.place_single_by_id(north, "rock").unwrap())
            .collect();
        for &hold in &places[1..] {
            let id = w.place_single_by_id(north, "rock").unwrap();
            let ground = TransferPlace::Ground(north);
            let what = TransferWhat::Items {
                ids: &[id],
                amount: None,
            };
            assert_eq!(w.transfer(ground, what, hold).unwrap().moved, 1);
            ids.push(id);
        }
        ids.push(rag);
        ids.push(w.place_single_by_id(far, "rag").unwrap());
        ids.push(u64::MAX);
        let TransferPlace::Hold { vehicle, .. } = places[2] else {
            unreachable!()
        };
        w.vehicle_mut(vehicle).parts[1].hp = 0;
        places.extend([north, far, here].map(TransferPlace::Ground));
        places.push(TransferPlace::Hold { vehicle, part: 0 });
        places.push(TransferPlace::Hold {
            vehicle: 99,
            part: 1,
        });
        for &place in &places {
            let listed = w.transfer_places().contains(&place);
            assert_eq!(w.place_in_reach(place), listed, "{place:?}");
            let items = if listed {
                w.place_items(place)
            } else {
                Vec::new()
            };
            for &id in &ids {
                assert_eq!(w.lies_at(id, place), items.contains(&id), "{id} {place:?}");
            }
            if let TransferPlace::Hold { vehicle, part } = place {
                let holds = w.cargo_holds(vehicle);
                let room = holds
                    .iter()
                    .find(|hold| hold.part == part && hold.working)
                    .map(|hold| (hold.capacity_ml - hold.used_ml, hold.items.len()));
                assert_eq!(w.hold_room(vehicle, part), room, "{place:?}");
            }
        }
    }

    /// Lines come in the order of their first item, whatever lies between.
    #[test]
    fn lines_keep_the_order_of_their_first_item() {
        let mut w = world();
        let ids = ["rock", "rag", "rock", "rag"].map(|id| under(&mut w, id, 1));
        let lines = w.place_groups(TransferPlace::Ground(HERE));
        assert_eq!(lines, [[ids[0], ids[2]], [ids[1], ids[3]]]);
    }

    /// An open vessel with water stays out of the bag, an empty one goes.
    #[test]
    fn a_filled_open_bucket_stays() {
        let water = checkout::data().item_kind("water_clean").unwrap();
        let mut w = world();
        let full = under(&mut w, "bucket", 1);
        let empty = under(&mut w, "bucket", 1);
        w.items.isolate(full).contents = Some(LiquidStack {
            id: 1000,
            kind: water,
            charges: 1,
            poison: 0,
            marks: Default::default(),
        });
        assert!(w.fixed_item(full, TransferPlace::Ground(HERE), TransferPlace::Bag));
        assert!(!w.fixed_item(empty, TransferPlace::Ground(HERE), TransferPlace::Bag));
    }
}
