//! Load from physical items. Equipped gear still weighs something, but only
//! stowed items occupy space and only worn clothing provides storage.

use serde::Serialize;

use super::{Item, ItemInstance, Survivor, World, MOVES_PER_TURN};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Load {
    pub weight_mg: u64,
    pub volume_ml: u64,
    pub capacity_mg: u64,
    pub storage_ml: u64,
}

impl Load {
    /// Character::can_pick_weight allows up to four times capacity when the
    /// player explicitly accepts dangerous pickups.
    pub fn can_lift(self, weight_mg: u64, dangerous: bool) -> bool {
        let limit = if dangerous {
            self.capacity_mg.saturating_mul(4)
        } else {
            self.capacity_mg
        };
        self.weight_mg
            .checked_add(weight_mg)
            .is_some_and(|total| total <= limit)
    }

    pub fn can_store(self, weight_mg: u64, volume_ml: u64, dangerous: bool) -> bool {
        self.can_lift(weight_mg, dangerous)
            && self
                .volume_ml
                .checked_add(volume_ml)
                .is_some_and(|total| total <= self.storage_ml)
    }

    fn excess(self, factor: u32) -> u32 {
        let extra = self.weight_mg.saturating_sub(self.capacity_mg);
        if extra == 0 {
            return 0;
        }
        let value = u128::from(extra) * u128::from(factor) / u128::from(self.capacity_mg.max(1));
        u32::try_from(value).unwrap_or(u32::MAX)
    }

    /// Extra points in the base walking burn rate per 100 movement points.
    pub fn overburden_percent(self) -> u32 {
        self.excess(100)
    }

    /// Character::recalc_speed_bonus truncates the penalty, then
    /// Creature::get_speed floors the resulting speed at a quarter of base.
    pub fn speed(self) -> u32 {
        MOVES_PER_TURN
            .saturating_sub(self.excess(25))
            .max(MOVES_PER_TURN / 4)
    }

    /// CRT tracks elapsed hundredths of a second. Round up per action, keeping
    /// the original movement cost for stamina even when less than 100 moves
    /// are available each second.
    pub fn elapsed(self, moves: u32) -> u32 {
        if self.weight_mg <= self.capacity_mg {
            return moves;
        }
        let elapsed =
            (u64::from(moves) * u64::from(MOVES_PER_TURN)).div_ceil(u64::from(self.speed()));
        u32::try_from(elapsed).unwrap_or(u32::MAX)
    }
}

impl Survivor {
    /// Creature::weight_capacity for a medium human plus Character's strength bonus.
    pub fn weight_capacity_mg(self) -> u64 {
        (13 + u64::from(self.strength) * 4) * 1_000_000
    }
}

impl World<'_> {
    /// Actual milligrams and milliliters for one instance, including the
    /// remaining uses of a partially consumed or split bandage pack.
    pub fn dimensions(&self, instance: ItemInstance) -> (u64, u64) {
        self.batch_dimensions(instance.kind, instance.count)
    }

    fn batch_dimensions(&self, item: Item, count: u16) -> (u64, u64) {
        let Some(def) = self.item_definition(item) else {
            // Terrain-only fixtures may omit the mission battery definition.
            return (0, 0);
        };
        // Only bandages track their remaining charges in play. Each physical
        // unit of other consumables starts with its own full pack.
        let (charges, units) = if item == Item::Bandage {
            (count, 1)
        } else {
            (def.default_charges.max(1), u64::from(count))
        };
        (
            def.weight_for(charges).saturating_mul(units),
            def.volume_for(charges).saturating_mul(units),
        )
    }

    /// Count each carried batch once. Pack volumes round independently, so
    /// summing the total number of applications first would lose precision.
    pub fn load(&self) -> Load {
        self.load_with(self.weapon(), self.armor(), None)
    }

    /// An upper bound avoids replaying routes on maps where even collecting
    /// everything along the way cannot reduce walking speed.
    pub(super) fn pickups_can_slow(&self, load: Load) -> bool {
        if self.survivor.is_none() || self.manual_pickup {
            return false;
        }
        let mut full = load;
        for (item, count) in self.items.ground_totals() {
            full.weight_mg = full
                .weight_mg
                .saturating_add(self.batch_dimensions(item, count).0);
        }
        full.speed() < load.speed()
    }

    fn load_with(&self, weapon: Option<Item>, armor: Option<Item>, dropped: Option<Item>) -> Load {
        let mut load = Load {
            capacity_mg: self.survivor.map_or(u64::MAX, Survivor::weight_capacity_mg),
            storage_ml: armor
                .and_then(|kind| self.item_definition(kind))
                .map_or(0, |def| def.storage_ml),
            ..Load::default()
        };
        let mut excluded = [weapon, armor, dropped];
        for (kind, count) in self.items.carried_batches() {
            let (weight, mut volume) = self.batch_dimensions(kind, count);
            load.weight_mg = load.weight_mg.saturating_add(weight);
            // Dedicated slots exclude one physical unit each. The equipped
            // copy need not be the first one collected.
            if let Some(slot) = excluded.iter_mut().find(|slot| **slot == Some(kind)) {
                *slot = None;
                volume = self.batch_dimensions(kind, count - 1).1;
            }
            load.volume_ml = load.volume_ml.saturating_add(volume);
        }
        load
    }

    /// Check an equipment change before mutating the slots. Dropping the worn
    /// jacket removes its storage without moving the jacket into the inventory.
    pub(super) fn fits_equipment(
        &self,
        weapon: Option<Item>,
        armor: Option<Item>,
        dropped: Option<Item>,
    ) -> bool {
        if self.survivor.is_none() {
            return true;
        }
        let projected = self.load_with(weapon, armor, dropped);
        projected.volume_ml <= projected.storage_ml
    }

    /// Check weight alone for a pickup that goes straight into a free slot.
    pub fn can_lift(&self, kind: Item, count: u16, dangerous: bool) -> bool {
        self.survivor.is_none()
            || self
                .load()
                .can_lift(self.batch_dimensions(kind, count).0, dangerous)
    }

    /// Check both carried mass and inventory volume. Scenarios without a
    /// survivor keep their unlimited inventory.
    pub fn can_store(&self, kind: Item, count: u16, dangerous: bool) -> bool {
        let (weight, volume) = self.batch_dimensions(kind, count);
        self.survivor.is_none() || self.load().can_store(weight, volume, dangerous)
    }
}
