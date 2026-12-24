//! One homogeneous stack inside a watertight, resealable vessel. The parent
//! determines location, so a child never appears as loose loot or equipment.

use anyhow::{ensure, Context, Result};

use super::{Item, ItemInstance, Marks, Outcome, World};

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
            self.items.nested.get_mut(id).expect("nested vessel")
        } else {
            self.items.isolate(id)
        };
        vessel.kind = opened;
        // Only the age of a liquid is kept behind the seal.
        if preserved && batch.contents.is_some() {
            vessel.born_at += i128::from(self.elapsed_moves);
        }
        if preserved && solids {
            self.release_preserved_children(id);
        }
    }

    pub fn contents(&self, container: u64) -> Option<LiquidStack> {
        self.items.batch(container)?.1.contents
    }

    /// Size the entire stack before rounding. Seven charges of a 250 ml
    /// stack fit in 250 ml even if one charge displays as 36 ml.
    fn capacity_for(&self, container: u64, liquid: Item) -> Result<u16, Outcome> {
        let host = self.instance(container).ok_or(Outcome::Blocked)?;
        let slot = self
            .item_definition(host.kind)
            .filter(|def| !def.count_by_charges)
            .and_then(|def| def.container)
            .ok_or(Outcome::NotContainer)?;
        let def = self
            .item_definition(liquid)
            .filter(|def| def.liquid && def.count_by_charges)
            .ok_or(Outcome::IncompatibleLiquid)?;
        if !slot.seals
            || !slot.watertight
            || self.holds_solids(container)
            || self.contents(container).is_some_and(|s| s.kind != liquid)
        {
            return Err(Outcome::IncompatibleLiquid);
        }
        let limit =
            u128::from(slot.capacity_ml) * u128::from(def.stack_size) / def.volume_ml as u128;
        let used = self.contents(container).map_or(0, |s| s.charges);
        Ok(u16::try_from(limit)
            .unwrap_or(u16::MAX)
            .saturating_sub(used))
    }

    /// The vessel's remaining capacity alone, before reach and carry checks.
    pub fn remaining_charges(&self, container: u64, liquid: Item) -> u16 {
        self.capacity_for(container, liquid).unwrap_or(0)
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
                    || ((w <= weight || load.can_lift(w - weight, self.dangerous_pickups))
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
                && !def.count_by_charges
                && (if opened {
                    def.opened_package && def.unseals_into.is_none()
                } else {
                    def.unseals_into.is_some()
                })
                && content.liquid
                && content.count_by_charges
                && charges > 0
                && def.container.is_some_and(|s| !s.seals
                    && s.watertight
                    && content.volume_for(charges) <= s.capacity_ml),
            "invalid BN factory seal"
        );
        let preserved = !opened && def.preserves;
        let child = self.insert_liquid(container, liquid, charges)?;
        if preserved {
            self.items.isolate(container).born_at = 0;
        }
        Ok(child)
    }

    fn insert_liquid(&mut self, container: u64, liquid: Item, charges: u16) -> Result<u64> {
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

    fn plan_pour(&self, from: u64, to: u64) -> Result<Pour, Outcome> {
        if self.hp == 0 || from == to {
            return Err(Outcome::Blocked);
        }
        let source = self.accessible_vessel(from)?;
        let target = self.accessible_vessel(to)?;
        let mut stack = self.contents(from).ok_or(Outcome::EmptyContainer)?;
        if self.capacity_for(to, stack.kind)? == 0 {
            return Err(Outcome::ContainerFull);
        }
        if self.limited_inventory() && target.position.is_none() {
            let load = self.load();
            let def = self.item_definition(stack.kind).expect("placed liquid");
            if source.position.is_some()
                && !load.can_lift(def.weight_for(1), self.dangerous_pickups)
            {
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
                // Moving the last charge preserves the id. Only a split
                // into an empty vessel creates a new physical stack.
                id: if stack.charges == 0 {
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
        self.open_vessel(from);
        let source = self.items.isolate(from);
        let born = source.born_at;
        let delta = source.rot_delta;
        source.contents = pour.source;
        if source.contents.is_none() {
            source.born_at = 0;
            source.rot_delta = 0;
        }
        let target = self.items.isolate(to);
        // Combining a fresh drink with old contents must not reset its age.
        target.mix_age(born, delta, 1, pour.destination.charges);
        target.contents = Some(pour.destination);
        self.items.last_id = self.items.last_id.max(pour.destination.id);
        Ok(pour.destination.kind)
    }
}
