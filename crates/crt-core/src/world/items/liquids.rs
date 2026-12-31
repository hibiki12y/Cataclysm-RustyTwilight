//! One homogeneous stack inside a watertight vessel. The parent
//! determines location, so a child never appears as loose loot or equipment.

use anyhow::{ensure, Context, Result};

use super::{Item, ItemInstance, Marks, Outcome, World};
use crate::ItemDefinition;

/// A glass or bucket stands upright without a lid. An opened package has
/// separate seal rules even when its remaining container looks the same.
pub(in crate::world) fn standing_vessel(host: &ItemDefinition) -> bool {
    !host.opened_package && super::nesting::is_bucket(host)
}

/// Validate one saved stack without splitting it into extra containers.
pub(in crate::world) fn fits_liquid(
    host: &ItemDefinition,
    liquid: &ItemDefinition,
    charges: u16,
) -> bool {
    !host.count_by_charges
        && liquid.liquid
        && liquid.count_by_charges
        && charges > 0
        && host
            .container
            .is_some_and(|s| s.watertight && liquid.volume_for(charges) <= s.capacity_ml)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiquidStack {
    /// Shares the instance id space with the outer items.
    pub id: u64,
    pub kind: Item,
    pub charges: u16,
    /// BN's poison strength per serving, carried by the liquid, not its vessel.
    pub poison: u8,
    /// The taint flags, which travel with the liquid.
    pub marks: Marks,
}

struct Pour {
    loose: bool,
    source: Option<LiquidStack>,
    destination: LiquidStack,
}

impl World<'_> {
    /// Ordinary ground takes a spill field. A basin retains the physical
    /// liquid without packaging, split into the catalog's pack sizes.
    pub(in crate::world) fn spill_liquid(
        &mut self,
        at: crate::Point,
        kind: Item,
        amount: u16,
    ) -> Result<()> {
        let liquid = self
            .item_definition(kind)
            .filter(|d| d.liquid && d.count_by_charges && d.default_charges > 0)
            .context("invalid liquid")?;
        ensure!(
            amount > 0 && self.can_drop_at(at),
            "cannot pour liquid here"
        );
        let cell = self.map.at(at).expect("valid drop");
        if super::has_flag(cell, "DESTROY_ITEM") || super::has_flag(cell, "SWIMMABLE") {
            return Ok(());
        }
        if liquid.spills_milk && !super::has_flag(cell, "LIQUIDCONT") {
            return self.spill_milk(at, liquid.volume_for(amount));
        }
        self.place_loose_liquid(at, kind, amount, None).map(drop)
    }

    /// Loose charges have no implicit packaging. Split at the catalog's pack
    /// size so each portion count can round-trip independently. Returns the
    /// ids of the new packs. A BN import passes the saved age of the liquid.
    pub(in crate::world) fn place_loose_liquid(
        &mut self,
        at: crate::Point,
        kind: Item,
        amount: u16,
        born_at: Option<i128>,
    ) -> Result<std::ops::RangeInclusive<u64>> {
        let size = self
            .item_definition(kind)
            .filter(|d| d.liquid && d.count_by_charges && d.default_charges > 0)
            .context("invalid liquid")?
            .default_charges;
        ensure!(amount > 0, "empty loose liquid");
        let packs = amount.div_ceil(size);
        let first = self.insert_items(kind, packs, Some(at))?;
        if let Some(born_at) = born_at {
            self.items
                .batches
                .get_mut(&first)
                .expect("new liquid")
                .born_at = born_at;
        }
        let last = first + u64::from(packs - 1);
        let remainder = amount % size;
        if remainder > 0 {
            self.items.isolate(last);
            self.items.portions.insert(last, remainder);
        }
        Ok(first..=last)
    }

    /// Copy a spilled liquid's poison and taint flags onto each loose pack.
    /// Does nothing before `ITEMS_SPILL_RECOVERY` or for clean liquid.
    pub(in crate::world) fn spill_taint(
        &mut self,
        packs: std::ops::RangeInclusive<u64>,
        poison: u8,
        marks: Marks,
    ) {
        if !self.in_wave(crate::world::gates::ITEMS_SPILL_RECOVERY)
            || (poison == 0 && marks.is_none())
        {
            return;
        }
        for pack in packs {
            let _ = self.set_taint(pack, i32::from(poison), marks);
        }
    }

    pub(in crate::world) fn remove_liquid_portions(&mut self, id: u64, portions: u16) {
        self.open_vessel(id);
        let batch = self.items.isolate(id);
        let stack = batch.contents.as_mut().expect("reserved liquid");
        stack.charges -= portions;
        if stack.charges == 0 {
            batch.contents = None;
            batch.born_at = 0;
            batch.rot_delta = 0;
        }
    }

    pub(super) fn open_ground_vessel(&self, host: &ItemDefinition) -> bool {
        (self.items.native_inventory && self.in_wave(crate::gates::B_OPEN_VESSELS)
            || self.in_wave(crate::gates::ITEMS_FILL_BUCKETS))
            && standing_vessel(host)
    }

    /// BN `item::spill_contents` for the liquid of an open vessel: it runs
    /// out on `at`. The vessel may be on the map, carried or in cargo.
    pub(in crate::world) fn spill_drink(&mut self, id: u64, at: crate::Point) {
        let batch = if self.items.cargo.contains_key(&id) {
            self.items.cargo.get_mut(&id).expect("held vessel")
        } else if self.items.batch(id).is_some() {
            self.items.isolate(id)
        } else {
            return;
        };
        let (born_at, rot_delta) = (batch.born_at, batch.rot_delta);
        let Some(liquid) = batch.contents.take() else {
            return;
        };
        (batch.born_at, batch.rot_delta) = (0, 0);
        self.invalidate_visibility();
        let lost = |c| super::has_flag(c, "DESTROY_ITEM") || super::has_flag(c, "SWIMMABLE");
        let Some(cell) = self.map.at(at).filter(|&c| !lost(c)) else {
            return;
        };
        let field = !super::has_flag(cell, "LIQUIDCONT")
            && self
                .item_definition(liquid.kind)
                .is_some_and(|d| d.spills_milk);
        if field {
            // A square that takes no field takes no milk either.
            let _ = self.spill_liquid(at, liquid.kind, liquid.charges);
            return;
        }
        // Only food keeps an age when it lies loose.
        let food = self.map.catalog().food_stats(liquid.kind).is_some();
        let born_at = food.then_some(born_at);
        let Ok(packs) = self.place_loose_liquid(at, liquid.kind, liquid.charges, born_at) else {
            return;
        };
        for pack in packs.clone().filter(|_| food) {
            self.items.isolate(pack).rot_delta = rot_delta;
        }
        self.spill_taint(packs, liquid.poison, liquid.marks);
    }

    /// BN `Character::dispose_item`: an open vessel that leaves the hands for
    /// the bag or for the body spills at the feet. Dropping one does not.
    pub(in crate::world) fn put_away_drink(&mut self, id: u64) {
        let carried = (self.instance(id)).is_some_and(|it| it.position.is_none());
        if carried && self.items.weapon != Some(id) && self.holds_standing_drink(id) {
            self.spill_drink(id, self.player);
        }
    }

    /// BN `npc::stow_weapon`: what this resident no longer holds spills.
    pub(in crate::world) fn put_away_resident_drinks(&mut self, id: u32) {
        let Some(npc) = self.npc(id) else {
            return;
        };
        let at = (npc.zone == self.active_zone()).then_some(npc.position);
        let who = npc.name.clone();
        let Some(gear) = &npc.gear else {
            return;
        };
        let full: Vec<u64> = (gear.worn.iter().chain(&gear.carried).copied())
            .filter(|&id| self.cargo_holds_drink(id))
            .collect();
        for item in full {
            match at {
                Some(at) => {
                    if self.can_see(at) {
                        let item = self.items.cargo[&item].kind;
                        let who = who.clone();
                        self.tell_news(crate::world::WorldNews::PutAway { who, item });
                    }
                    self.spill_drink(item, at);
                }
                None => {
                    let batch = self.items.cargo.get_mut(&item).expect("held vessel");
                    (batch.contents, batch.born_at, batch.rot_delta) = (None, 0, 0);
                }
            }
        }
    }

    fn cargo_holds_drink(&self, id: u64) -> bool {
        self.items.cargo.get(&id).is_some_and(|batch| {
            batch.contents.is_some()
                && self
                    .item_definition(batch.kind)
                    .is_some_and(|host| self.open_ground_vessel(host))
        })
    }

    /// An open drink in the bag or in cargo, which only a hand can keep.
    pub(in crate::world) fn check_held_drinks(&self) -> Result<()> {
        let held: std::collections::BTreeSet<u64> = self
            .npcs()
            .filter_map(|npc| npc.gear.as_ref()?.weapon)
            .collect();
        ensure!(
            self.items
                .cargo
                .keys()
                .all(|id| held.contains(id) || !self.cargo_holds_drink(*id)),
            "an open drink outside a hand"
        );
        Ok(())
    }

    /// An open drink must be emptied before it can go into storage.
    pub(in crate::world) fn holds_standing_drink(&self, id: u64) -> bool {
        self.items.batch(id).is_some_and(|(_, batch)| {
            batch.contents.is_some()
                && self
                    .item_definition(batch.kind)
                    .is_some_and(|host| self.open_ground_vessel(host))
        })
    }

    pub(super) fn tracks_seals(&self) -> bool {
        self.items.native_inventory || self.mission_chains_enabled()
    }

    /// The first real withdrawal breaks a BN factory seal. Preserve the
    /// physical id, the nested liquid and the time it had already aged.
    pub(super) fn open_vessel(&mut self, id: u64) {
        // A package with solids breaks its seal whatever the liquid rules are.
        let solids = self.holds_solids(id);
        if !solids && !self.tracks_seals() {
            return;
        }
        let nested = self.is_nested(id);
        let outer = self.items.batch(id).map(|(_, batch)| batch);
        let Some(batch) = outer.or_else(|| self.items.nested.get(id).copied()) else {
            return;
        };
        if batch.contents.is_none() && !solids {
            return;
        }
        let Some(def) = self.item_definition(batch.kind) else {
            return;
        };
        let Some(opened) = def
            .unseals_into
            .as_deref()
            .and_then(|name| self.map.catalog().item_kind(name))
        else {
            return;
        };
        let preserved = def.preserves;
        // The liquid is already withdrawn. A full opened kind leaves the can
        // sealed instead of passing the limit of this game.
        if self.items.quantities.get(&opened).map_or(0, |q| q.total) >= self.quantity_limit() {
            return;
        }
        let q = self
            .items
            .quantities
            .get_mut(&batch.kind)
            .expect("existing vessel");
        q.total -= 1;
        if batch.position.is_none() && !nested {
            q.carried -= 1;
        }
        let q = self.items.quantities.entry(opened).or_default();
        q.total += 1;
        if let Some(at) = batch.position {
            self.items.remove_ground(at, batch.kind, 1);
            self.items.add_ground(at, opened, 1);
        } else if !nested {
            q.carried += 1;
        }
        let vessel = if nested {
            let vessel = self.items.nested.get_mut(id).expect("nested vessel");
            vessel.kind = opened;
            vessel
        } else {
            self.items.retype(id, opened)
        };
        // Only the age of a liquid is kept behind the seal.
        if preserved && batch.contents.is_some() {
            vessel.born_at += i128::from(self.elapsed_moves);
        }
        if preserved && solids {
            self.release_preserved_children(id);
        }
    }

    /// Single-unit ground vessels in `zone` holding liquid within Chebyshev
    /// distance `reach` of `center` (active or parked).
    pub(in crate::world) fn ground_liquid_vessels(
        &self,
        zone: &str,
        center: crate::Point,
        reach: u16,
    ) -> Vec<(u64, super::Batch)> {
        let near = |p: crate::Point| p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)) <= reach;
        if zone == self.active_zone() {
            self.items
                .batches
                .iter()
                .filter_map(|(&id, &b)| {
                    (b.units() == 1 && b.contents.is_some() && b.position.is_some_and(near))
                        .then_some((id, b))
                })
                .collect()
        } else {
            self.zones.parked.get(zone).map_or_else(Vec::new, |parked| {
                parked
                    .ground
                    .batches
                    .iter()
                    .filter_map(|(&id, &b)| {
                        (b.units() == 1 && b.contents.is_some() && b.position.is_some_and(near))
                            .then_some((id, b))
                    })
                    .collect()
            })
        }
    }

    /// Drink one portion from a liquid-filled ground vessel in `zone` (active
    /// or parked), unsealing factory containers and keeping food clocks &
    /// per-kind totals consistent across save/restore. Refuses to drink through
    /// a factory seal when the container cannot be unsealed.
    pub(in crate::world) fn drink_from_ground_vessel(
        &mut self,
        zone: &str,
        id: u64,
        food: super::FoodState,
    ) -> bool {
        let active = zone == self.active_zone();
        let Some(batch) = (if active {
            self.items.batch(id).map(|(_, b)| b)
        } else {
            self.zones
                .parked
                .get(zone)
                .and_then(|parked| parked.ground.batches.get(&id).copied())
        }) else {
            return false;
        };
        if batch.units() != 1 {
            return false;
        }
        let Some(mut stack) = batch.contents.filter(|l| l.charges > 0) else {
            return false;
        };
        let Some(pos) = batch.position else {
            return false;
        };
        // Unseal a factory-sealed container on first sip if kind totals allow;
        // never drink through an unopenable factory seal.
        let def = self.item_definition(batch.kind);
        let needs_unseal = def.is_some_and(|d| d.unseals_into.is_some());
        let unseal = def
            .filter(|_| self.items.nested.children(id).is_empty())
            .and_then(|d| {
                let opened = d
                    .unseals_into
                    .as_deref()
                    .and_then(|name| self.map.catalog().item_kind(name))?;
                (self.items.quantities.get(&opened).map_or(0, |q| q.total) < self.quantity_limit())
                    .then_some((opened, d.preserves))
            });
        if needs_unseal && unseal.is_none() {
            return false;
        }
        if active {
            self.remove_portion(id, food);
            return true;
        }
        if let Some(clock) = &mut self.items.food_clock {
            clock.flush_zone(zone);
        }
        let now = self.elapsed_moves;
        let zone_mut = std::sync::Arc::make_mut(
            self.zones
                .parked
                .get_mut(zone)
                .expect("checked parked zone"),
        );
        let Some(vessel) = zone_mut.ground.isolate(id) else {
            return false;
        };
        if let Some((opened, preserved)) = unseal {
            vessel.kind = opened;
            if preserved {
                vessel.born_at += i128::from(now);
            }
        }
        stack.charges -= 1;
        if stack.charges == 0 {
            vessel.contents = None;
            vessel.born_at = 0;
            vessel.rot_delta = 0;
        } else {
            vessel.contents = Some(stack);
        }
        if let Some((opened, _)) = unseal {
            let tile = zone_mut.ground.stacks.get_mut(&pos).expect("parked tile");
            tile.remove_stack(batch.kind, 1);
            tile.add_stack(opened, 1);
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("existing parked vessel")
                .total -= 1;
            self.items.quantities.entry(opened).or_default().total += 1;
        }
        if stack.charges == 0 {
            if let Some(clock) = &mut self.items.food_clock {
                clock.forget_parked(zone, id);
            }
        }
        true
    }

    pub fn contents(&self, container: u64) -> Option<LiquidStack> {
        self.items.batch(container)?.1.contents
    }

    /// Size the entire stack before rounding. Seven charges of a 250 ml
    /// stack fit in 250 ml even if one charge displays as 36 ml. BN fills an
    /// open vessel in the hand or off the body, see
    /// `item::get_remaining_capacity_for_liquid`.
    fn capacity_for(&self, container: u64, liquid: Item) -> Result<u16, Outcome> {
        let host = self.instance(container).ok_or(Outcome::Blocked)?;
        let upright = host.position.is_some() || self.items.weapon == Some(container);
        self.capacity_of(host, liquid, upright)
    }

    /// The same for a vessel that is `upright`, or stays in the bag.
    fn capacity_of(&self, host: ItemInstance, liquid: Item, upright: bool) -> Result<u16, Outcome> {
        let container = host.id;
        let (vessel, slot) = self
            .item_definition(host.kind)
            .filter(|def| !def.count_by_charges)
            .and_then(|def| Some((def, def.container?)))
            .ok_or(Outcome::NotContainer)?;
        let def = self
            .item_definition(liquid)
            .filter(|def| def.liquid && def.count_by_charges)
            .ok_or(Outcome::IncompatibleLiquid)?;
        let open = !slot.seals
            && self.in_wave(crate::gates::ITEMS_FILL_BUCKETS)
            && standing_vessel(vessel);
        if open && !upright {
            return Err(Outcome::OpenVessel);
        }
        if !(slot.seals || open)
            || !slot.watertight
            || self.holds_solids(container)
            || self.contents(container).is_some_and(|s| s.kind != liquid)
        {
            return Err(Outcome::IncompatibleLiquid);
        }
        let used = self.contents(container).map_or(0, |s| s.charges);
        Ok(def
            .charges_per_volume(slot.capacity_ml)
            .saturating_sub(used))
    }

    /// The vessel's remaining capacity alone, before reach and carry checks.
    pub fn remaining_charges(&self, container: u64, liquid: Item) -> u16 {
        self.capacity_for(container, liquid).unwrap_or(0)
    }

    /// The room of a vessel that the job itself sets down before it fills it,
    /// so an open one may come out of the bag.
    pub(in crate::world) fn room_when_set_down(&self, container: u64, liquid: Item) -> u16 {
        self.instance(container)
            .map_or(0, |host| self.capacity_of(host, liquid, true).unwrap_or(0))
    }

    /// A tank is an external source. Check the whole increase in mass and
    /// pocket volume, including charge-stack rounding and flexible vessels.
    pub(in crate::world) fn tank_vessel_room(
        &self,
        host: ItemInstance,
        kind: Item,
        load: crate::Load,
    ) -> u16 {
        let limit = self.remaining_charges(host.id, kind);
        if limit == 0 || host.position.is_some() {
            return limit;
        }
        let restricted = self.weapon_instance() == Some(host.id) && self.hands_restricted();
        if !restricted && !self.limited_inventory() {
            return limit;
        }
        let current = self.contents(host.id).map_or(0, |s| s.charges);
        let (weight, volume) = self.dimensions(host);
        let fits = |n| {
            let prospective = LiquidStack {
                id: 0,
                kind,
                charges: current + n,
                poison: 0,
                marks: Marks::default(),
            };
            let (w, v) =
                self.physical_dimensions(host.id, host.kind, host.count, Some(prospective));
            (!restricted || !self.needs_two_hands(host, w))
                && (!self.limited_inventory()
                    || ((w <= weight
                        || self.in_wave(crate::gates::ITEMS_UNWEIGHED)
                        || load.can_lift(w - weight, self.dangerous_pickups))
                        && (host.equipped
                            || v.saturating_sub(volume)
                                <= load.storage_ml.saturating_sub(load.volume_ml))))
        };
        if fits(limit) {
            return limit;
        }
        let (mut low, mut high) = (0, limit);
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if fits(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }

    /// Initialize an empty vessel on the map. Gameplay transfers use Action::Pour.
    pub fn place_liquid(&mut self, container: u64, liquid: Item, charges: u16) -> Result<u64> {
        let host = self
            .instance(container)
            .context("unknown liquid container")?;
        ensure!(
            host.position.is_some(),
            "expected an empty container on the map"
        );
        self.fill_empty_vessel(container, liquid, charges)
    }

    pub(in crate::world) fn fill_empty_vessel(
        &mut self,
        container: u64,
        liquid: Item,
        charges: u16,
    ) -> Result<u64> {
        ensure!(self.contents(container).is_none(), "vessel is occupied");
        ensure!(
            charges > 0 && charges <= self.remaining_charges(container, liquid),
            "container {container} cannot hold {charges} charges of {liquid:?}"
        );
        self.insert_liquid(container, liquid, charges)
    }

    /// Add charges to the same liquid. The caller checked the room.
    pub(in crate::world) fn top_up_vessel(&mut self, container: u64, charges: u16) {
        if let Some(stack) = &mut self.items.isolate(container).contents {
            stack.charges = stack.charges.saturating_add(charges);
        }
    }

    /// Load an existing drink from a sealed or already opened BN package.
    /// This does not make a non-resealable package refillable.
    pub(in crate::world) fn place_factory_drink(
        &mut self,
        container: u64,
        liquid: Item,
        charges: u16,
        opened: bool,
    ) -> Result<u64> {
        let host = self.instance(container).context("missing factory seal")?;
        let def = self
            .item_definition(host.kind)
            .context("missing sealed vessel")?;
        let content = self
            .item_definition(liquid)
            .context("missing sealed drink")?;
        ensure!(
            host.position.is_some()
                && !self.holds_items(container)
                && fits_liquid(def, content, charges)
                && (if opened {
                    def.opened_package && def.unseals_into.is_none()
                } else {
                    def.unseals_into.is_some()
                })
                && def.container.is_some_and(|s| !s.seals),
            "invalid BN factory seal"
        );
        let preserved = !opened && def.preserves;
        let child = self.insert_liquid(container, liquid, charges)?;
        if preserved {
            self.items.isolate(container).born_at = 0;
        }
        Ok(child)
    }

    /// The caller validated the stack and its empty vessel.
    pub(super) fn insert_liquid(
        &mut self,
        container: u64,
        liquid: Item,
        charges: u16,
    ) -> Result<u64> {
        let id = self
            .items
            .last_id
            .checked_add(1)
            .context("item instance ids exhausted")?;
        self.check_new_objects(id)?;
        let host = self.items.isolate(container);
        if self.needs.is_some() {
            host.born_at = i128::from(self.elapsed_moves);
            host.rot_delta = 0;
        }
        host.contents = Some(LiquidStack {
            id,
            kind: liquid,
            charges,
            poison: 0,
            marks: Marks::default(),
        });
        self.items.last_id = id;
        Ok(id)
    }

    fn accessible_vessel(&self, id: u64) -> Result<ItemInstance, Outcome> {
        let it = self.instance(id).ok_or(Outcome::Blocked)?;
        if it.position.is_some_and(|pos| !self.can_access_items(pos)) {
            return Err(Outcome::Blocked);
        }
        if !self
            .item_definition(it.kind)
            .is_some_and(|def| def.container.is_some())
        {
            return Err(Outcome::NotContainer);
        }
        Ok(it)
    }

    /// A loose spilled liquid on a reachable square, when spill recovery is on.
    fn accessible_loose_liquid(&self, id: u64) -> Option<(ItemInstance, u16, u8, Marks)> {
        if !self.in_wave(crate::world::gates::ITEMS_SPILL_RECOVERY) {
            return None;
        }
        let it = self.instance(id)?;
        let pos = it.position?;
        if !self.can_access_items(pos) {
            return None;
        }
        let def = self.item_definition(it.kind)?;
        if !def.liquid || !def.count_by_charges {
            return None;
        }
        let charges = self.pack_charges_for(it)?;
        if charges == 0 {
            return None;
        }
        let (poison, marks) = self.taint_of(id);
        let poison = super::serving_poison(poison);
        Some((it, charges, poison, marks))
    }

    fn plan_pour(&self, from: u64, to: u64) -> Result<Pour, Outcome> {
        if self.hp == 0 || from == to {
            return Err(Outcome::Blocked);
        }
        let (loose, source, mut stack) = match self.accessible_loose_liquid(from) {
            Some((it, charges, poison, marks)) => {
                let stack = LiquidStack {
                    id: 0,
                    kind: it.kind,
                    charges,
                    poison,
                    marks,
                };
                (true, it, stack)
            }
            None => {
                let source = self.accessible_vessel(from)?;
                let stack = self.contents(from).ok_or(Outcome::EmptyContainer)?;
                (false, source, stack)
            }
        };
        let target = self.accessible_vessel(to)?;
        if self.capacity_for(to, stack.kind)? == 0 {
            return Err(Outcome::ContainerFull);
        }
        if self.limited_inventory() && target.position.is_none() {
            let load = self.load();
            let def = self.item_definition(stack.kind).expect("placed liquid");
            if source.position.is_some() && !self.takes_up(def.weight_for(1)) {
                return Err(Outcome::TooHeavy);
            }
            // As in BN, the flexible target must have space to expand
            // before the source shrinks. A wielded item uses no pocket space.
            let slot = self
                .item_definition(target.kind)
                .and_then(|d| d.container)
                .expect("checked vessel");
            if !target.equipped
                && !slot.rigid
                && def.volume_for(1) > load.storage_ml.saturating_sub(load.volume_ml)
            {
                return Err(Outcome::NoStorage);
            }
        }
        stack.charges -= 1;
        let destination = match self.contents(to) {
            Some(mut existing) => {
                existing.charges += 1;
                // As item::fill_with, the receiving liquid keeps its own
                // poison and flags.
                if !self.in_wave(crate::world::gates::B_TAINTED_FOOD) {
                    existing.poison = existing.poison.max(stack.poison);
                }
                existing
            }
            None => LiquidStack {
                // Moving the last charge of a vessel preserves its id.
                // A split or a recovered ground spill gets a fresh stack id.
                id: if !loose && stack.charges == 0 {
                    stack.id
                } else {
                    self.items.last_id.checked_add(1).ok_or(Outcome::Blocked)?
                },
                kind: stack.kind,
                charges: 1,
                poison: stack.poison,
                marks: stack.marks,
            },
        };
        // An extra charge can make a wielded container a two-handed weapon.
        if self.weapon_instance() == Some(to) && self.hands_restricted() {
            let weight = self
                .item_definition(target.kind)
                .expect("checked vessel")
                .weight_for(1)
                .saturating_add(
                    self.item_definition(destination.kind)
                        .expect("placed liquid")
                        .weight_for(destination.charges),
                );
            if self.needs_two_hands(target, weight) {
                return Err(Outcome::HandsBusy);
            }
        }
        Ok(Pour {
            loose,
            source: (stack.charges > 0).then_some(stack),
            destination,
        })
    }

    /// Preview exactly the same one-charge transfer used by the action.
    pub fn pour_preview(&self, from: u64, to: u64) -> Outcome {
        match self.plan_pour(from, to) {
            Ok(pour) => Outcome::Poured(pour.destination.kind),
            Err(reason) => reason,
        }
    }

    pub(in crate::world) fn pour(&mut self, from: u64, to: u64) -> Result<Item, Outcome> {
        let pour = self.plan_pour(from, to)?;
        let (born, delta) = if pour.loose {
            let batch = self.items.batch(from).expect("checked loose liquid").1;
            self.spend_portion(from);
            (batch.born_at, batch.rot_delta)
        } else {
            self.open_vessel(from);
            let source = self.items.isolate(from);
            let born = source.born_at;
            let delta = source.rot_delta;
            source.contents = pour.source;
            if source.contents.is_none() {
                source.born_at = 0;
                source.rot_delta = 0;
            }
            (born, delta)
        };
        let target = self.items.isolate(to);
        // Combining a fresh drink with old contents must not reset its age.
        target.mix_age(born, delta, 1, pour.destination.charges);
        target.contents = Some(pour.destination);
        self.items.last_id = self.items.last_id.max(pour.destination.id);
        Ok(pour.destination.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Action, Cell, Map, Point, Wave, WorldSnapshot};

    const AT: Point = Point { x: 1, y: 1 };

    fn start(wave: Wave) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 5, 3, vec![floor; 15]);
        let mut w = World::new(map, Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w
    }

    fn loose_of(w: &World<'_>, kind: Item) -> u64 {
        w.items
            .batches
            .iter()
            .find(|(_, b)| b.position == Some(AT) && b.kind == kind)
            .map(|(&id, _)| id)
            .expect("loose liquid on ground")
    }

    fn loose_charges(w: &World<'_>, kind: Item) -> u16 {
        w.items
            .batches
            .iter()
            .filter(|(_, b)| b.position == Some(AT) && b.kind == kind)
            .map(|(&id, b)| w.pack_charges(id).unwrap() * b.count)
            .sum()
    }

    /// What: recovering loose spilled liquid into empty and matching vessels.
    /// Why: players must be able to scoop up spills without losing overflow.
    /// How: pour loose milk into a bottle until full, verifying remaining charges stay.
    #[test]
    fn spilled_liquid_fills_empty_and_matching_vessels_and_leaves_overflow() {
        let mut w = start(Wave::CURRENT);
        let milk = w.map.catalog().item_kind("milk").unwrap();
        let bottle = w.place_single_by_id(AT, "bottle_glass").unwrap();
        let capacity = w.remaining_charges(bottle, milk);
        assert!(capacity >= 2);
        let total = capacity + 2;
        w.place_loose_liquid(AT, milk, total, None).unwrap();

        let first = loose_of(&w, milk);
        assert_eq!(w.pour_preview(first, bottle), Outcome::Poured(milk));
        assert_eq!(
            w.apply(Action::Pour {
                from: first,
                to: bottle,
            }),
            Outcome::Poured(milk)
        );
        assert_eq!(w.contents(bottle).unwrap().charges, 1);

        // Matching vessel keeps accepting until full; overflow stays on the ground.
        for _ in 1..capacity {
            let next = loose_of(&w, milk);
            assert_eq!(
                w.apply(Action::Pour {
                    from: next,
                    to: bottle,
                }),
                Outcome::Poured(milk)
            );
        }
        assert_eq!(w.contents(bottle).unwrap().charges, capacity);
        let overflow = loose_of(&w, milk);
        assert_eq!(w.pour_preview(overflow, bottle), Outcome::ContainerFull);
        assert_eq!(
            w.apply(Action::Pour {
                from: overflow,
                to: bottle,
            }),
            Outcome::ContainerFull
        );
        assert_eq!(loose_charges(&w, milk), 2);
    }

    fn with_water(mut w: World<'static>) -> World<'static> {
        w.enable_settlement(crate::Calendar::default()).unwrap();
        w.enable_environment(crate::Calendar::default(), 42)
            .unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_water_sources(42).unwrap();
        w
    }

    /// What: freshness and taint travel from broken vessel to spill and back.
    /// Why: spilling and recovering must not wash away spoilage or contamination.
    /// How: shatter a tainted old milk bottle, scoop it up, and roundtrip a save.
    #[test]
    fn spilled_liquid_preserves_freshness_and_taint_across_spill_and_recovery() {
        let mut w = with_water(start(Wave::CURRENT));
        let milk = w.map.catalog().item_kind("milk").unwrap();
        let source = w.place_single_by_id(AT, "bottle_glass").unwrap();
        let target = w.place_single_by_id(AT, "bottle_glass").unwrap();
        w.elapsed_moves = 2_000;
        w.fill_empty_vessel(source, milk, 2).unwrap();
        w.items.isolate(source).rot_delta = 1_234;
        let marks = Marks {
            dirty: true,
            hidden_poison: true,
            ..Marks::default()
        };
        w.taint_liquid(source, 3, marks);

        w.elapsed_moves = 500_000;
        w.shatter(source, AT);

        let spill = loose_of(&w, milk);
        let batch = w.items.batch(spill).unwrap().1;
        assert_eq!((batch.born_at, batch.rot_delta), (2_000, 1_234));
        assert_eq!(w.taint_of(spill), (3, marks));

        assert_eq!(
            w.apply(Action::Pour {
                from: spill,
                to: target,
            }),
            Outcome::Poured(milk)
        );
        let target_batch = w.items.batch(target).unwrap().1;
        assert_eq!(target_batch.born_at, 2_000);
        let target_age = (target_batch.born_at, target_batch.rot_delta);
        let got = w.contents(target).unwrap();
        assert_eq!(
            (got.kind, got.charges, got.poison, got.marks),
            (milk, 1, 3, marks)
        );

        let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut copy = with_water(start(Wave::CURRENT));
        let saved: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
        copy.restore_snapshot(&saved, |_| panic!("one map"))
            .unwrap();
        let copy_batch = copy.items.batch(target).unwrap().1;
        assert_eq!((copy_batch.born_at, copy_batch.rot_delta), target_age);
        let copy_got = copy.contents(target).unwrap();
        assert_eq!(
            (
                copy_got.kind,
                copy_got.charges,
                copy_got.poison,
                copy_got.marks
            ),
            (milk, 1, 3, marks)
        );
    }

    /// What: blasts also keep taint on spilled liquid.
    /// Why: `drop_blast_contents` must match `shatter` for contamination.
    /// How: blow up a tainted bottle and check the loose milk on the square.
    #[test]
    fn blast_spilled_liquid_keeps_taint() {
        let mut w = start(Wave::CURRENT);
        let milk = w.map.catalog().item_kind("milk").unwrap();
        let bottle = w.place_single_by_id(AT, "bottle_glass").unwrap();
        w.fill_empty_vessel(bottle, milk, 1).unwrap();
        let marks = Marks {
            dirty: true,
            ..Marks::default()
        };
        w.taint_liquid(bottle, 4, marks);

        w.drop_blast_contents(bottle, AT, true);
        w.dismiss_item(bottle);

        let spill = loose_of(&w, milk);
        assert_eq!(w.taint_of(spill), (4, marks));
    }

    /// What: incompatible vessels are refused and older waves stay unchanged.
    /// Why: never mix different liquids and keep pre-gate worlds untouched.
    /// How: try pouring loose milk into water, then try with the gate closed.
    #[test]
    fn spilled_liquid_refuses_different_liquid_and_respects_gate() {
        let mut w = start(Wave::CURRENT);
        let milk = w.map.catalog().item_kind("milk").unwrap();
        let water = w.map.catalog().item_kind("water").unwrap();
        let bottle = w.place_single_by_id(AT, "bottle_glass").unwrap();
        w.fill_empty_vessel(bottle, water, 1).unwrap();
        let spill = *w.place_loose_liquid(AT, milk, 2, None).unwrap().start();

        assert_eq!(w.pour_preview(spill, bottle), Outcome::IncompatibleLiquid);
        assert_eq!(
            w.apply(Action::Pour {
                from: spill,
                to: bottle,
            }),
            Outcome::IncompatibleLiquid
        );
        assert_eq!(w.contents(bottle).unwrap().kind, water);
        assert_eq!(loose_charges(&w, milk), 2);

        let mut old = start(Wave::try_from(crate::world::gates::ITEMS_SPILL_RECOVERY - 1).unwrap());
        let old_milk = old.map.catalog().item_kind("milk").unwrap();
        let old_bottle = old.place_single_by_id(AT, "bottle_glass").unwrap();
        let old_spill = *old
            .place_loose_liquid(AT, old_milk, 2, None)
            .unwrap()
            .start();
        assert_eq!(
            old.pour_preview(old_spill, old_bottle),
            Outcome::NotContainer
        );
        assert_eq!(
            old.apply(Action::Pour {
                from: old_spill,
                to: old_bottle,
            }),
            Outcome::NotContainer
        );
        assert!(old.contents(old_bottle).is_none());
    }

    /// What: `drink_from_ground_vessel` refuses to drink through a factory seal
    /// when the container cannot be unsealed (quantity cap reached or nested
    /// child present), leaving vessel kind and liquid charges untouched.
    /// Why: drinking without unsealing would bypass factory seals or leave an
    /// empty preserving container.
    /// How: park a factory-sealed `can_drink` filled with `water_clean`, test
    /// refusal under both quantity-cap and nested-child conditions, then lift
    /// both and verify unsealing succeeds.
    #[test]
    fn drink_from_ground_vessel_refuses_unopenable_factory_seal() {
        let mut w = with_water(start(Wave::CURRENT));
        let water = w.map.catalog().item_kind("water_clean").unwrap();
        let can = w.place_single_by_id(AT, "can_drink").unwrap();
        w.place_factory_drink(can, water, 1, false).unwrap();
        let opened = w.map.catalog().item_kind("can_drink_unsealed").unwrap();
        let other_map = start(Wave::CURRENT);
        w.enter_zone("away", Some(other_map)).unwrap();

        let batch = *w.zones.parked["valley"].ground.batches.get(&can).unwrap();
        let food = w.ground_vessel_food("valley", can, batch).unwrap();

        // 1. Quantity cap on opened container refuses without mutation.
        let cap = w.quantity_limit();
        w.items.quantities.entry(opened).or_default().total = cap;
        assert!(!w.drink_from_ground_vessel("valley", can, food));
        let after_cap = *w.zones.parked["valley"].ground.batches.get(&can).unwrap();
        assert_eq!(w.item_id(after_cap.kind), "can_drink");
        assert_eq!(after_cap.contents.unwrap().charges, 1);
        w.items.quantities.get_mut(&opened).unwrap().total = 0;

        // 2. Non-empty nested child refuses without mutation.
        let rock = w.place_single_by_id(AT, "rock").unwrap();
        let mut rock_batch = w.items.remove_batch(rock).unwrap();
        rock_batch.position = None;
        w.items.nested.insert(can, rock, rock_batch);
        assert!(!w.drink_from_ground_vessel("valley", can, food));
        let after_nest = *w.zones.parked["valley"].ground.batches.get(&can).unwrap();
        assert_eq!(w.item_id(after_nest.kind), "can_drink");
        assert_eq!(after_nest.contents.unwrap().charges, 1);
        w.items.nested.remove(rock);

        // 3. Once unsealable, drinking succeeds and transitions to `can_drink_unsealed`.
        assert!(w.drink_from_ground_vessel("valley", can, food));
        let done = *w.zones.parked["valley"].ground.batches.get(&can).unwrap();
        assert_eq!(w.item_id(done.kind), "can_drink_unsealed");
        assert!(done.contents.is_none());
    }
}
