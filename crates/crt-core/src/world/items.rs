//! Stable item identities and their aggregate views on the ground and in inventory.

pub(in crate::world) mod active;
mod ammunition;
mod armor;
pub(in crate::world) mod auto_pickup;
pub use auto_pickup::PickupRule;
mod batteries;
#[cfg(test)]
mod blast_tests;
#[cfg(test)]
mod bucket_tests;
mod carried;
use carried::Carried;
pub(in crate::world) mod cash;
pub(in crate::world) use cash::Payment;
mod clothing_mods;
pub use clothing_mods::{ModOutcome, ModReport, SewOffer};
mod combat_tools;
mod commerce;
mod crafting;
pub(in crate::world) use crafting::salvage::{CUT_UP, CUT_UP_ALL};
/// BN's obsolete fault "Dusty". Only a save holds it and it changes no shot.
pub(in crate::world) const DUSTY: &str = "fault_gun_clogged";
pub(in crate::world) use crafting::BookChapters;
pub(in crate::world) use crafting::ItemProgress;
pub(in crate::world) use crafting::Unfinished;
pub use crafting::{ResumeDenial, UnfinishedItem};
mod durability;
mod exchange;
pub(in crate::world) use exchange::Outfit;
mod fire;
pub(in crate::world) use fire::jobs::{flammable_site, FINGER, LIGHT};
mod firing;
pub(in crate::world) use firing::AUX_MODE_PREFIX;
mod fish_traps;
mod flaming;
mod food;
mod found;
mod gas_mask;
mod gear_denial;
#[cfg(test)]
mod hand_reach_tests;
mod haul;
mod holsters;
pub use holsters::SewSpec;
mod liquids;
mod loot;
pub(in crate::world) use loot::{LootRule, Room};
mod marks;
pub use marks::item_letter_allowed;
pub(in crate::world) mod modifications;
mod native;
pub(in crate::world) use native::split_wear;
mod nesting;
pub(in crate::world) use nesting::stays_inside;
mod overflow;
mod pickup;
mod piles;
mod pour_out;
pub(super) use overflow::{ItemDrop, LiquidDrop};
#[cfg(test)]
mod powered_tests;
mod profile;
pub(in crate::world) mod relics;
pub(in crate::world) use profile::{least_objects, pack_size, state_text};
mod radio;
mod reach;
mod reliability;
pub use reliability::{GunCondition, GunEvent, GunFailure};
mod relocate;
pub(in crate::world) use relocate::Spot;
mod resident_guns;
pub(in crate::world) use resident_guns::CargoSupply;
mod quickdraw;
pub use quickdraw::{FireChoice, QuickDraw};
mod shedding;
pub use shedding::{BagDrop, DropPlan, PlannedDrop};
pub(super) mod snapshot;
mod sums;
pub(super) use sums::Sum;
use sums::{Sums, Tracked};
mod tailoring;
mod temperature;
mod toolmods;
mod transfer;
mod ups;
pub(in crate::world) mod uses;
mod vehicle;
mod water;
mod wear;
#[cfg(test)]
mod wield_tests;
mod writing;
pub use wear::GunModDamage;
mod zones;

pub use ammunition::MagazineDisposition;
pub use ammunition::RangedWeaponState;
pub use armor::WearDenial;
pub(super) use armor::Worn;
pub use batteries::{BatteryState, CellRecharge};
pub use crafting::{
    Breakage, BrokenPart, CookerChoice, CookerNote, CookerState, CookerVision, PartFate,
};
pub use durability::WeaponCondition;
pub use food::{FoodState, Freshness, FungicideTaste};
pub use gas_mask::GasMask;
pub use gear_denial::GearDenial;
pub(super) use haul::Haul;
pub use haul::{HaulBlock, HaulReport, HaulRest};
pub use liquids::LiquidStack;
pub(in crate::world) use liquids::{fits_liquid, standing_vessel};
pub use pour_out::PouredOut;

/// BN keeps the fuel of a station in its tank and pumps, sealed or not.
pub(crate) fn stores_fuel(terrain: &str) -> bool {
    matches!(terrain, "t_gas_tank" | "t_gas_pump" | "t_diesel_pump")
}
pub use modifications::{GunModFailure, GunModKit, GunModOdds};
pub(super) use native::{inherited, serving_poison};
pub use native::{Marks, TaintTags};
pub use nesting::{NestDenial, NestReport, NestedItem};
pub use radio::{
    DeviceNote, RadioForecast, RadioReport, RadioSignal, RadioWords, RcCarReport, Reception,
};
pub use reach::WieldDenial;
pub use temperature::{FoodStorage, FoodTemperature};
pub use toolmods::{ToolModDenial, ToolModJob, ToolModOffer, ToolModReport};
pub use transfer::{
    NearbyPlace, PlaceLoad, TransferPlace, TransferReport, TransferRun, TransferStays, TransferWhat,
};
pub(in crate::world) use uses::SurfaceMarks;
pub use uses::CAMERA_WIPE_SLOT;
pub use uses::{
    BloodDraw, Inscription, ItemUse, PaintLayer, TileMark, TowelOutcome, UseDenial, UseReport,
};
pub(super) use water::max_water_poison;
pub use water::WaterPurification;
pub(super) use zones::Ground;
use zones::GroundTile;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};

use super::{gates, Outcome, World};
use crate::{ArmorStats, BandageStats, Cell, ItemDefinition, Point, Spawn, SpawnKind, WeaponStats};

/// The objective has priority, followed by medicine and then gear.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Item {
    Battery,
    Bandage,
    Bat,
    Cudgel,
    Flail,
    Jacket,
    Kevlar,
    /// A concrete definition in a specific catalog. Persist the BN id via World::item_id.
    Dynamic(u32),
}

impl Item {
    pub const WEAPONS: [Self; 3] = [Self::Bat, Self::Cudgel, Self::Flail];
    pub const ARMORS: [Self; 2] = [Self::Jacket, Self::Kevlar];
    /// The seven built-in mission kinds, independent of optional data.
    pub const ALL: [Self; 7] = [
        Self::Battery,
        Self::Bandage,
        Self::Bat,
        Self::Cudgel,
        Self::Flail,
        Self::Jacket,
        Self::Kevlar,
    ];

    /// Only built-in kinds have ids that are independent of the current catalog.
    pub fn builtin_id(self) -> Option<&'static str> {
        Some(match self {
            Self::Battery => "medium_battery_cell",
            Self::Bandage => "bandages",
            Self::Bat => "bat",
            Self::Cudgel => "cudgel",
            Self::Flail => "2h_flail_wood",
            Self::Jacket => "jacket_leather",
            Self::Kevlar => "kevlar",
            Self::Dynamic(_) => return None,
        })
    }
}

/// What the last action put down, for BN's sentence about it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropNote {
    /// The first item. It can be gone since, for example into a pack there.
    pub id: u64,
    /// The sum of [`World::pickup_units`].
    pub units: u32,
    pub at: Point,
    /// When the first drop began, in moves of the world.
    pub began: u64,
    /// Items of other types followed in the same turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub several: bool,
}

/// One physical item, identified independently of its type and location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemInstance {
    /// Assigned in placement order, starting at one. Consumed ids are never reused.
    pub id: u64,
    pub kind: Item,
    /// A square on the ground, or None while carried, including equipped items.
    pub position: Option<Point>,
    pub equipped: bool,
    /// Remaining applications for a pack of bandages, one for other items.
    pub count: u16,
}

/// One placement reserves consecutive ids without allocating per unit. A selected
/// physical item can be detached without renumbering either side of the range.
#[derive(Clone, Copy, Debug)]
pub(super) struct Batch {
    pub(super) kind: Item,
    pub(super) position: Option<Point>,
    pub(super) count: u16,
    /// A filled vessel always occupies a batch of its own.
    pub(super) contents: Option<LiquidStack>,
    /// Batteries and tools with explicit charge levels keep them across drops.
    stored_charges: Option<u32>,
    /// The relic clock travels with the physical cell, including through cargo.
    relic_turn: Option<u64>,
    gas_mask: Option<GasMask>,
    /// Food clock in moves. BN rot shifts its origin in either direction.
    /// A factory seal pauses this clock at turn zero.
    born_at: i128,
    /// Change from room-temperature ageing in 1/3600 movement points.
    /// Keep BN's imported rot and the physical creation time untouched.
    rot_delta: i128,
    /// Whole damage increments except for wrecks and consumable gunmods, which take
    /// fractional damage and preserve BN's native thousandths exactly.
    damage: u32,
}

impl Batch {
    pub(in crate::world) fn clear_contents(&mut self) {
        self.contents = None;
        self.born_at = 0;
        self.rot_delta = 0;
    }

    pub(super) fn units(&self) -> u16 {
        if self.kind == Item::Bandage {
            1
        } else {
            self.count
        }
    }

    fn carried(&self, item: Item) -> bool {
        self.position.is_none() && self.kind == item
    }

    fn instance(self, id: u64, equipped: bool) -> ItemInstance {
        ItemInstance {
            id,
            kind: self.kind,
            position: self.position,
            equipped,
            count: if self.kind == Item::Bandage {
                self.count
            } else {
                1
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Quantities {
    /// The placement limit applies across all squares and the inventory together.
    total: u32,
    carried: u32,
}

/// Transient ids of ground items targeted by imported BN work activities.
#[derive(Clone, Debug, Default)]
pub(super) struct ImportedTargets {
    pub(super) item: Option<u64>,
    pub(super) body: Option<u64>,
    pub(super) slot: Option<usize>,
}

/// First-instance batch index with a unique creation `id` and a structural
/// revision counter `rev` bumped on every mutation except in-place `rot_delta`
/// updates (`add_rot_delta`). Used by `FoodClock` to avoid re-scanning
/// unchanged active and parked floors.
pub(super) mod batch_index {
    use super::Batch;
    use std::collections::BTreeMap;
    use std::ops::{Deref, RangeBounds};

    #[derive(Clone, Debug, Default)]
    pub(super) struct BatchIndex {
        map: BTreeMap<u64, Batch>,
        id: u64,
        rev: u64,
    }

    impl Deref for BatchIndex {
        type Target = BTreeMap<u64, Batch>;

        fn deref(&self) -> &Self::Target {
            &self.map
        }
    }

    impl<'a> IntoIterator for &'a BatchIndex {
        type Item = (&'a u64, &'a Batch);
        type IntoIter = std::collections::btree_map::Iter<'a, u64, Batch>;

        fn into_iter(self) -> Self::IntoIter {
            self.map.iter()
        }
    }

    impl<'a> IntoIterator for &'a mut BatchIndex {
        type Item = (&'a u64, &'a mut Batch);
        type IntoIter = std::collections::btree_map::IterMut<'a, u64, Batch>;

        fn into_iter(self) -> Self::IntoIter {
            self.rev = self.rev.wrapping_add(1);
            self.map.iter_mut()
        }
    }

    impl IntoIterator for BatchIndex {
        type Item = (u64, Batch);
        type IntoIter = std::collections::btree_map::IntoIter<u64, Batch>;

        fn into_iter(self) -> Self::IntoIter {
            self.map.into_iter()
        }
    }

    impl BatchIndex {
        pub(super) fn from_map(map: BTreeMap<u64, Batch>, id: u64) -> Self {
            Self { map, id, rev: 0 }
        }

        pub(super) fn revision(&self) -> (u64, u64) {
            (self.id, self.rev)
        }

        pub(super) fn stamp(&mut self, id: u64) {
            self.id = id;
            self.rev = 0;
        }

        /// These are again the batches of an earlier revision.
        pub(super) fn restore_revision(&mut self, (id, rev): (u64, u64)) {
            (self.id, self.rev) = (id, rev);
        }

        pub(super) fn insert(&mut self, id: u64, batch: Batch) -> Option<Batch> {
            self.rev = self.rev.wrapping_add(1);
            self.map.insert(id, batch)
        }

        pub(super) fn remove(&mut self, id: &u64) -> Option<Batch> {
            let removed = self.map.remove(id);
            if removed.is_some() {
                self.rev = self.rev.wrapping_add(1);
            }
            removed
        }

        pub(super) fn get_mut(&mut self, id: &u64) -> Option<&mut Batch> {
            self.rev = self.rev.wrapping_add(1);
            self.map.get_mut(id)
        }

        pub(super) fn values_mut(
            &mut self,
        ) -> std::collections::btree_map::ValuesMut<'_, u64, Batch> {
            self.rev = self.rev.wrapping_add(1);
            self.map.values_mut()
        }

        pub(super) fn range_mut<R: RangeBounds<u64>>(
            &mut self,
            range: R,
        ) -> std::collections::btree_map::RangeMut<'_, u64, Batch> {
            self.rev = self.rev.wrapping_add(1);
            self.map.range_mut(range)
        }

        pub(super) fn extend<T: IntoIterator<Item = (u64, Batch)>>(&mut self, iter: T) {
            self.rev = self.rev.wrapping_add(1);
            self.map.extend(iter);
        }

        /// Update only `rot_delta` on an existing batch without bumping `rev`
        /// because `rot_delta` never changes `ages()`, `position`, `kind`, or membership.
        pub(super) fn add_rot_delta(&mut self, id: u64, delta: i128) {
            self.map.get_mut(&id).expect("active food").rot_delta += delta;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Items {
    pub(super) native_inventory: bool,
    /// The turret gun that is carried for the length of one operation, so
    /// that the rules of a gun apply to it. Never saved.
    pub(super) mounted: Option<(u64, Item)>,
    /// While a save is read: somebody may hold the next item in the hands,
    /// so an open vessel can be full. Never saved.
    upright: bool,
    /// While a save is read: true only for the survivor's wielded item itself
    /// (not nested children or cargo), so held charge piles validate tightly.
    restoring_weapon: bool,
    /// Set before issuing imported gear, including on a parked map.
    pub(super) exact_wrecks: bool,
    /// Construction only. The start of a save from before garments could
    /// share a layer, which dressed everybody by the older rule.
    single_layers: bool,
    /// Construction only. A profile slot can allocate several objects,
    /// so the original cage ID cannot be inferred from inventory order.
    pub(super) profile_cages: BTreeMap<usize, super::bn_save::PendingCage>,
    /// Ground targets for imported BN work activities (transient).
    pub(super) imported_targets: ImportedTargets,
    /// Construction only. Physical IDs of imported general animal carriers
    /// before `enable_native_caged_animals` moves them into `World::carriers`.
    pub(super) pending_carriers: Vec<super::bn_save::PendingCarrier>,
    /// A stable initial object ID is never reused after sale or consumption.
    pub(super) native_tags: BTreeMap<u64, Vec<(i32, Item, Item)>>,
    /// Ordinary BN analysis files have no mission_id. Preserve the media
    /// and count from the import. The mission log owns subsequent removals.
    pub(super) analysis_files: Option<BTreeMap<u64, (Item, u16)>>,
    /// A medium that came back from an abandoned craft under a new id, with
    /// the id under which the import and the mission log know its files.
    pub(super) moved_media: BTreeMap<u64, u64>,
    food_clock: Option<temperature::FoodClock>,
    /// A cowl may spend its last charge on activation. Rebuilt from the
    /// active flag and explicit zero charge when a checkpoint is opened.
    pub(super) expiring_filters: Vec<u64>,
    /// First instance id to batch. As items move, only their location changes.
    batches: batch_index::BatchIndex,
    /// Monotonic token generator for `BatchIndex::stamp` (transient, never serialized).
    next_ground_id: u64,
    /// The batches with `position.is_none()`.
    carried: Carried,
    /// Derived from the items, never saved.
    sums: Sums,
    /// Solid items inside other items.
    nested: nesting::Nests,
    pub(super) cargo: BTreeMap<u64, Batch>,
    pub(super) last_id: u64,
    /// Cached totals and sorted batch start ids for each occupied square.
    ground: BTreeMap<Point, GroundTile>,
    /// Repeated mapgen placements can add thousands of batches of one kind.
    quantities: BTreeMap<Item, Quantities>,
    weapon: Option<u64>,
    /// A profession can put a non-weapon in hand. Rebuilt from the original
    /// outfit on load, so only this physical copy gets that permission.
    profession_tool: Option<(u64, Item)>,
    attack: Option<String>,
    ammo: Tracked<ammunition::Ammunition>,
    found: Vec<found::Found>,
    craft: Option<crate::crafting::CraftActivity>,
    /// What the current craft holds, from wave 2 on.
    unfinished: Option<crafting::Unfinished>,
    payment: cash::Payment,
    surface_marks: uses::SurfaceMarks,
    workshop: Option<crafting::Workshop>,
    provenance: BTreeMap<u64, crafting::History>,
    alterations: BTreeMap<u64, crate::crafting::Alterations>,
    /// monster::to_item damage, label and SPAWN_FRIENDLY of one robot item.
    robot_items: BTreeMap<u64, crate::character::RobotItemState>,
    /// All other state that belongs to a single physical item.
    native: Tracked<native::NativeStates>,
    /// Remaining servings or loose rounds in an opened pack.
    portions: Tracked<BTreeMap<u64, u16>>,
    pub(super) worn: Worn,
}

impl Items {
    pub(super) fn next_ground_id(&mut self) -> u64 {
        self.next_ground_id = self.next_ground_id.wrapping_add(1);
        if self.next_ground_id == 0 {
            self.next_ground_id = 1;
        }
        self.next_ground_id
    }

    pub(super) fn has_robot_items(&self) -> bool {
        !self.robot_items.is_empty()
    }

    pub(in crate::world) fn equip_weapon(&mut self, id: Option<u64>) {
        if self.weapon != id {
            self.attack = None;
        }
        self.weapon = id;
    }
    /// Keep separate packs and individual filled containers distinct.
    pub(super) fn batches(&self) -> impl Iterator<Item = (u64, Batch)> + '_ {
        self.batches.iter().map(|(&first, &batch)| (first, batch))
    }

    /// Every carried outer batch in id order (`batch.position.is_none()`).
    pub(super) fn carried_batch_entries(&self) -> impl Iterator<Item = (u64, Batch)> + '_ {
        self.carried
            .ids()
            .filter_map(|first| Some((first, *self.batches.get(&first)?)))
    }

    /// Those of them whose type `keep` accepts, without a look at the others.
    pub(super) fn carried_of(
        &self,
        keep: impl Fn(Item) -> bool,
    ) -> impl Iterator<Item = (u64, Batch)> + '_ {
        let ids = self.carried.of(keep).into_iter();
        ids.map(|first| (first, self.batches[&first]))
    }

    /// Whether anything of a type that `keep` accepts is carried.
    pub(super) fn carries_kind(&self, keep: impl Fn(Item) -> bool) -> bool {
        self.carried.kinds().any(keep)
    }

    /// The types on the active map, once for each square.
    pub(super) fn ground_kinds(&self) -> impl Iterator<Item = Item> + '_ {
        let tiles = self.ground.values();
        tiles.flat_map(|tile| tile.stacks.iter().map(|&(kind, _)| kind))
    }

    /// Change the type of a unit that has a batch of its own. The stacks and
    /// the quantities are up to the caller.
    pub(in crate::world) fn retype(&mut self, id: u64, to: Item) -> &mut Batch {
        let batch = *self.isolate(id);
        if batch.position.is_none() {
            self.carried.retype(id, batch.kind, to);
        }
        let batch = self.isolate(id);
        batch.kind = to;
        batch
    }

    /// Sum of carried outer counts across item kinds satisfying `pred`.
    /// Uses `quantities` so callers skip scanning all zone batches when none
    /// are carried, while staying in sync with direct `holsters.rs` moves.
    #[cfg(test)]
    pub(in crate::world) fn carried_quantity_sum(&self, pred: impl Fn(Item) -> bool) -> u32 {
        self.quantities
            .iter()
            .filter(|&(&kind, q)| q.carried > 0 && pred(kind))
            .map(|(_, q)| q.carried)
            .fold(0u32, u32::saturating_add)
    }

    pub(in crate::world) fn nested_children(&self, parent: u64) -> &[u64] {
        self.nested.children(parent)
    }

    #[cfg(test)]
    pub(in crate::world) fn nested_batch(&self, id: u64) -> Option<&Batch> {
        self.nested.get(id)
    }

    pub(in crate::world) fn batch(&self, id: u64) -> Option<(u64, Batch)> {
        let (&first, &batch) = self.batches.range(..=id).next_back()?;
        (id - first < u64::from(batch.units())).then_some((first, batch))
    }

    /// Make one unit a batch of its own, for state that only it has. False
    /// when no batch of this world holds the id.
    pub(in crate::world) fn portion_of(&self, id: u64) -> Option<u16> {
        self.portions.get(&id).copied()
    }

    pub(in crate::world) fn set_portion(&mut self, id: u64, count: Option<u16>) {
        match count {
            Some(n) => {
                self.portions.insert(id, n);
            }
            None => {
                self.portions.remove(&id);
            }
        }
    }

    pub(in crate::world) fn set_apart(&mut self, id: u64) -> bool {
        let found = self.batch(id).is_some();
        if found {
            self.isolate(id);
        }
        found
    }

    /// Whether the unit shares no batch. An id in cargo or nowhere does.
    pub(in crate::world) fn stands_alone(&self, id: u64) -> bool {
        self.batch(id)
            .map_or(true, |(first, b)| first == id && b.units() == 1)
    }

    /// All equipped ids start a batch of their own. This keeps consumption of
    /// a spare independent of which member the player originally selected.
    pub(in crate::world) fn isolate(&mut self, id: u64) -> &mut Batch {
        let (first, batch) = self.batch(id).expect("live item");
        if batch.units() > 1 {
            let before = (id - first) as u16;
            let after = batch.count - before - 1;
            let segment = |count| Batch { count, ..batch };
            if before > 0 {
                self.batches.insert(first, segment(before));
            } else {
                self.unindex_batch(first, batch.kind, batch.position);
            }
            if after > 0 {
                self.batches.insert(id + 1, segment(after));
                self.index_batch(id + 1, batch.kind, batch.position);
            }
            self.batches.insert(id, segment(1));
            self.index_batch(id, batch.kind, batch.position);
        }
        self.batches.get_mut(&id).expect("isolated item")
    }

    pub(super) fn index_batch(&mut self, id: u64, kind: Item, position: Option<Point>) {
        match position {
            Some(pos) => {
                let tile = self.ground.entry(pos).or_default();
                tile.insert_id(id, kind);
                tile.ensure_by_kind(&self.batches);
            }
            None => self.carried.insert(id, kind),
        }
    }

    pub(super) fn unindex_batch(&mut self, id: u64, kind: Item, position: Option<Point>) {
        match position {
            Some(pos) => {
                if let Some(tile) = self.ground.get_mut(&pos) {
                    tile.remove_id(id, kind);
                    if tile.is_empty() {
                        self.ground.remove(&pos);
                    }
                }
            }
            None => self.carried.remove(id, kind),
        }
    }

    /// Insert a new batch id into `batches` and update `ground` / `carried`.
    pub(super) fn insert_batch(&mut self, id: u64, batch: Batch) {
        let previous = self.batches.insert(id, batch);
        debug_assert!(previous.is_none(), "duplicate batch id {id}");
        match batch.position {
            Some(pos) => {
                let tile = self.ground.entry(pos).or_default();
                tile.insert_batch(id, batch.kind, u32::from(batch.count));
                tile.ensure_by_kind(&self.batches);
            }
            None => self.carried.insert(id, batch.kind),
        }
    }

    /// Remove a batch id from `batches` and update `ground` / `carried`.
    pub(super) fn remove_batch(&mut self, id: u64) -> Option<Batch> {
        let batch = self.batches.remove(&id)?;
        match batch.position {
            Some(pos) => {
                let tile = self.ground.get_mut(&pos).expect("occupied square");
                tile.remove_batch(id, batch.kind, u32::from(batch.count));
                if tile.is_empty() {
                    self.ground.remove(&pos);
                }
            }
            None => self.carried.remove(id, batch.kind),
        }
        Some(batch)
    }

    /// Move an existing batch id between ground squares and/or carried inventory.
    pub(super) fn move_batch_to(&mut self, id: u64, to: Option<Point>) -> Option<Option<Point>> {
        let batch = self.batches.get_mut(&id)?;
        let from = batch.position;
        if from == to {
            return Some(from);
        }
        let (kind, count) = (batch.kind, u32::from(batch.count));
        batch.position = to;
        match from {
            Some(pos) => {
                let tile = self.ground.get_mut(&pos).expect("occupied square");
                tile.remove_batch(id, kind, count);
                if tile.is_empty() {
                    self.ground.remove(&pos);
                }
            }
            None => self.carried.remove(id, kind),
        }
        match to {
            Some(pos) => {
                let tile = self.ground.entry(pos).or_default();
                tile.insert_batch(id, kind, count);
                tile.ensure_by_kind(&self.batches);
            }
            None => self.carried.insert(id, kind),
        }
        Some(from)
    }

    pub(super) fn ground_batches(&self, pos: Point) -> impl Iterator<Item = (u64, Batch)> + '_ {
        self.ground
            .get(&pos)
            .into_iter()
            .flat_map(|tile| tile.batches.iter().map(|&id| (id, self.batches[&id])))
    }

    /// Iterate batches of `kind` on `pos`, using the lazy per-kind index on crowded tiles.
    pub(super) fn ground_batches_of(
        &self,
        pos: Point,
        kind: Item,
    ) -> impl Iterator<Item = (u64, Batch)> + '_ {
        let tile = self.ground.get(&pos);
        let ids = tile.and_then(|t| t.batches_of(kind));
        let all = tile.filter(|_| ids.is_none()).map(|t| &t.batches);
        ids.into_iter()
            .chain(all)
            .flat_map(|set| set.iter().map(|&id| (id, self.batches[&id])))
    }

    /// Assert that `carried` and all `GroundTile::batches` partition
    /// `self.batches`, and that each tile's stacks equal its batch sums.
    #[cfg(test)]
    pub(in crate::world) fn assert_partition(&self) {
        let mut seen = BTreeSet::new();
        let mut kinds = Carried::default();
        for id in self.carried.ids() {
            let batch = self.batches.get(&id).expect("carried batch exists");
            kinds.insert(id, batch.kind);
            assert_eq!(batch.position, None, "carried batch {id} has position");
            assert!(seen.insert(id), "duplicate batch {id}");
        }
        assert_eq!(self.carried, kinds, "carried types mismatch");
        for (&pos, tile) in &self.ground {
            assert!(!tile.is_empty(), "empty ground tile at {pos:?}");
            let mut expected = Vec::new();
            for &id in &tile.batches {
                let batch = self.batches.get(&id).expect("ground batch exists");
                assert_eq!(
                    batch.position,
                    Some(pos),
                    "ground batch {id} position mismatch"
                );
                assert!(seen.insert(id), "duplicate batch {id}");
                Self::add_to_stacks(&mut expected, batch.kind, u32::from(batch.count));
            }
            assert_eq!(tile.stacks, expected, "ground stacks mismatch at {pos:?}");
        }
        assert_eq!(seen.len(), self.batches.len(), "partition missed batches");
    }

    /// Totals include cargo and parked zones. Only stacks on this floor
    /// emit here. Skip even the ground index if all lamps are carried.
    pub(super) fn ground_lights(&self, kinds: &BTreeMap<Item, u16>) -> Vec<(Point, u16)> {
        if !kinds.keys().any(|kind| {
            self.quantities
                .get(kind)
                .is_some_and(|q| q.total > q.carried)
        }) {
            return Vec::new();
        }
        self.ground
            .iter()
            .filter_map(|(&at, tile)| {
                let power = tile
                    .stacks
                    .iter()
                    .filter_map(|(kind, _)| kinds.get(kind))
                    .max()?;
                Some((at, *power))
            })
            .collect()
    }

    /// Reserve `count` more of a kind. `None` when the limit of this game is
    /// reached.
    fn add_total(&mut self, item: Item, count: u32, limit: u32) -> Option<()> {
        let quantities = self.quantities.entry(item).or_default();
        quantities.total = quantities
            .total
            .checked_add(count)
            .filter(|&total| total <= limit)?;
        Some(())
    }

    fn add_ground(&mut self, pos: Point, item: Item, count: u32) {
        self.ground.entry(pos).or_default().add_stack(item, count);
    }

    fn add_to_stacks(stacks: &mut Vec<(Item, u32)>, item: Item, count: u32) {
        match stacks.binary_search_by_key(&item, |&(kind, _)| kind) {
            Ok(index) => stacks[index].1 += count,
            Err(index) => stacks.insert(index, (item, count)),
        }
    }

    fn remove_ground(&mut self, pos: Point, item: Item, count: u32) {
        let tile = self.ground.get_mut(&pos).expect("occupied square");
        tile.remove_stack(item, count);
        if tile.is_empty() {
            self.ground.remove(&pos);
        }
    }

    /// Returns the totals of each type and the first id of each batch.
    pub(super) fn take_at(
        &mut self,
        pos: Point,
        leave: impl Fn(Item) -> bool,
        theirs: &BTreeSet<u64>,
    ) -> (Vec<(Item, u32)>, Vec<u64>) {
        let Some(tile) = self.ground.remove(&pos) else {
            return Default::default();
        };
        let mut kept_batches = BTreeSet::new();
        let mut kept_stacks = Vec::new();
        let mut stacks = Vec::new();
        let mut ids = Vec::new();
        for id in tile.batches {
            let batch = self.batches.get_mut(&id).expect("indexed ground batch");
            debug_assert_eq!(batch.position, Some(pos));
            if leave(batch.kind) || theirs.contains(&id) {
                Self::add_to_stacks(&mut kept_stacks, batch.kind, u32::from(batch.count));
                kept_batches.insert(id);
            } else {
                batch.position = None;
                self.carried.insert(id, batch.kind);
                Self::add_to_stacks(&mut stacks, batch.kind, u32::from(batch.count));
                ids.push(id);
            }
        }
        if !kept_batches.is_empty() {
            self.ground.insert(
                pos,
                GroundTile::from_parts(kept_stacks, kept_batches, &self.batches),
            );
        }
        for &(kind, count) in &stacks {
            self.quantities.get_mut(&kind).expect("placed item").carried += count;
        }
        (stacks, ids)
    }

    pub(in crate::world) fn equipped(&self, id: u64) -> bool {
        self.weapon == Some(id) || self.worn.ids().any(|worn| worn == id)
    }

    /// Remove one unit from a batch. Isolate a specific physical
    /// object first if the caller needs to preserve the other ids.
    pub(super) fn gun_spent(&self, id: u64) -> bool {
        self.ammo.condition.get(&id).is_some_and(|c| c.spent)
    }

    pub(super) fn ammo_mode(&self, id: u64) -> Option<&str> {
        self.ammo.modes.get(&id).map(String::as_str)
    }

    pub(super) fn set_ammo_mode(&mut self, id: u64, mode: Option<String>) {
        match mode {
            Some(mode) => self.ammo.modes.insert(id, mode),
            None => self.ammo.modes.remove(&id),
        };
    }

    pub(in crate::world) fn consume_one(&mut self, first: u64) {
        let batch = self.batches.get_mut(&first).expect("live batch");
        let quantities = self.quantities.get_mut(&batch.kind).expect("live item");
        quantities.total -= 1;
        batch.count -= 1;
        let (kind, position, empty) = (batch.kind, batch.position, batch.count == 0);
        if let Some(p) = position {
            self.remove_ground(p, kind, 1);
        } else {
            quantities.carried -= 1;
        }
        if empty {
            // The last bite or dose of what the hands hold leaves them empty.
            if self.weapon == Some(first) {
                self.equip_weapon(None);
            }
            self.batches.remove(&first);
            self.unindex_batch(first, kind, position);
            self.end_nested(first);
            self.forget(first);
        }
    }

    /// End a cargo item of a test without the event that normally spends it.
    #[cfg(test)]
    pub(in crate::world) fn discard_cargo(&mut self, id: u64) {
        if let Some(batch) = self.cargo.remove(&id) {
            if let Some(q) = self.quantities.get_mut(&batch.kind) {
                q.total = q.total.saturating_sub(u32::from(batch.count));
            }
            self.forget(id);
        }
    }

    /// Remove every per-id record of an item that has ended.
    pub(super) fn forget(&mut self, first: u64) {
        self.portions.remove(&first);
        for id in std::iter::once(first)
            .chain(self.ammo.installed.get(&first).map(|m| m.id))
            .chain(
                self.ammo
                    .mods
                    .get(&first)
                    .into_iter()
                    .flatten()
                    .map(|m| m.id),
            )
        {
            self.provenance.remove(&id);
            self.alterations.remove(&id);
            self.robot_items.remove(&id);
            self.native.remove(id);
            if let Some(w) = self.workshop.as_mut() {
                w.forget(id);
            }
        }
        self.ammo.discard(first, &mut self.quantities);
    }

    /// Remove a nested item, but not its children.
    fn end_one_nested(&mut self, id: u64) {
        let batch = self.nested.remove(id);
        self.forget(id);
        self.quantities
            .get_mut(&batch.kind)
            .expect("nested item")
            .total -= u32::from(batch.count);
    }

    /// The contents of an item that ends go with it.
    fn end_nested(&mut self, id: u64) {
        for child in self.nested.descendants(id).into_iter().rev() {
            self.end_one_nested(child);
        }
    }
}

pub(super) fn has_flag(cell: Cell<'_>, flag: &str) -> bool {
    cell.terrain.has_flag(flag) || cell.furniture.is_some_and(|f| f.has_flag(flag))
}

impl World<'_> {
    pub(in crate::world) fn last_item_id(&self) -> u64 {
        self.items.last_id
    }
    /// One kind of item over all maps. Before this package it had to fit in
    /// 16 bits.
    pub(in crate::world) fn quantity_limit(&self) -> u32 {
        if self.in_wave(gates::B_IMPORT_LIMITS) {
            u32::MAX
        } else {
            u16::MAX.into()
        }
    }
    #[cfg(feature = "lua")]
    pub(in crate::world) fn at_quantity_limit(&self, kind: Item) -> bool {
        self.items
            .quantities
            .get(&kind)
            .is_some_and(|q| q.total >= self.quantity_limit())
    }
}

impl<'a> World<'a> {
    /// Attacks declared for the wielded weapon, limited by physical reach.
    pub fn weapon_attacks(&self) -> impl Iterator<Item = &'a crate::MeleeAttack> + '_ {
        let reach = self.reach();
        self.weapon()
            .filter(|_| self.weapon_attacks_enabled())
            .and_then(|item| self.map.catalog().definition_for_item(item))
            .into_iter()
            .flat_map(|d| d.melee_attacks.values())
            .filter(move |a| a.available(reach))
    }
    pub(super) fn clear_weapon_attack(&mut self) {
        self.items.attack = None;
    }

    pub fn selected_weapon_attack(&self) -> Option<&'a crate::MeleeAttack> {
        let key = self.items.attack.as_deref()?;
        self.weapon_attacks().find(|a| a.id == key)
    }
    /// Auto is the default. An explicit selection is tied to a physical
    /// copy and must never silently switch to another attack out of range.
    pub fn set_weapon_attack(&mut self, id: Option<&str>) -> Result<()> {
        ensure!(
            self.weapon_attacks_enabled()
                && self.hp > 0
                && id.map_or(true, |id| self.weapon_attacks().any(|a| a.id == id)),
            "unavailable weapon attack"
        );
        self.items.attack = id.map(str::to_owned);
        Ok(())
    }
    /// A spare copy retains its default attack, even with another selected
    /// attack on the weapon in hand.
    pub fn instance_weapon_attack(&self, id: u64) -> Option<&'a crate::MeleeAttack> {
        if !self.weapon_attacks_enabled() {
            return None;
        }
        let kind = self.items.batch(id)?.1.kind;
        if self.items.weapon == Some(id) {
            self.preview_weapon_attack(kind)
        } else {
            self.map
                .catalog()
                .definition_for_item(kind)?
                .preview_melee_attack()
        }
    }
    pub fn preview_weapon_attack(&self, kind: Item) -> Option<&'a crate::MeleeAttack> {
        if !self.weapon_attacks_enabled() {
            return None;
        }
        if self.weapon() == Some(kind) {
            if let Some(a) = self.selected_weapon_attack() {
                return Some(a);
            }
        }
        let def = self.map.catalog().definition_for_item(kind)?;
        def.preview_melee_attack()
    }
}

impl World<'_> {
    /// The stable BN id used in mapgen, replays and checkpoint comparisons.
    pub fn item_id(&self, item: Item) -> &str {
        self.map.catalog().item_id(item)
    }

    pub fn item_definition(&self, item: Item) -> Option<&ItemDefinition> {
        #[cfg(feature = "lua")]
        if !self.weapon_attacks_enabled()
            && self.item_id(item) == "stick_long"
            && self
                .lua_session
                .as_ref()
                .is_some_and(crate::mods::Session::has_callbacks)
        {
            return self.map.catalog().callback_stick();
        }
        self.map.catalog().definition_for_item(item)
    }

    /// Transfer one item placement, using its local coordinates and raw quantity.
    /// A monster can have the same string id as an item in a separate namespace.
    pub fn place_spawn(&mut self, spawn: &Spawn) -> Result<()> {
        ensure!(
            spawn.position != self.player,
            "invalid item position {:?}",
            spawn.position
        );
        self.place_generated_spawn(spawn)
    }

    /// A newly drawn area only has a provisional player square. Its original
    /// loot must survive until the survivor or a stair landing is placed.
    pub(super) fn place_generated_spawn(&mut self, spawn: &Spawn) -> Result<()> {
        ensure!(spawn.kind == SpawnKind::Item, "expected an item placement");
        let first = self.items.last_id;
        self.place_ground_by_id(spawn.position, &spawn.id, spawn.count)?;
        self.apply_spawn_modifiers(first + 1, spawn)
    }

    pub(super) fn apply_spawn_modifiers(&mut self, first: u64, spawn: &Spawn) -> Result<()> {
        self.find_spawn(found::Found::new(first, spawn)?)
    }

    /// Accept a mapgen quantity only if every unit can be represented in play.
    pub fn place_item_by_id(&mut self, pos: Point, id: &str, count: u32) -> Result<()> {
        ensure!(pos != self.player, "invalid item position {pos:?}");
        self.place_ground_by_id(pos, id, count)
    }

    fn place_ground_by_id(&mut self, pos: Point, id: &str, count: u32) -> Result<()> {
        let item = self
            .map
            .catalog()
            .item_kind(id)
            .with_context(|| format!("unknown item {id}"))?;
        let count = u16::try_from(count).with_context(|| format!("too many {id} items"))?;
        self.place_ground_stack(pos, item, count)
    }

    /// Return the newly assigned physical id so a scenario can initialize
    /// this copy's contents even when the square already holds identical items.
    pub fn place_single_by_id(&mut self, pos: Point, id: &str) -> Result<u64> {
        let previous = self.items.last_id;
        self.place_item_by_id(pos, id, 1)?;
        Ok(previous + 1)
    }

    /// Initial placements can include objects inside locked storage. Check
    /// accessibility separately when attempting to move the contents.
    pub fn place_item(&mut self, pos: Point, item: Item, count: u16) -> Result<()> {
        ensure!(pos != self.player, "invalid item position {pos:?}");
        self.place_ground_stack(pos, item, count)
    }

    /// A mount's drops share the rider's square. Keep the same catalog,
    /// terrain and quantity checks as other ground stacks.
    pub(super) fn place_ground_stack(&mut self, pos: Point, item: Item, count: u16) -> Result<()> {
        ensure!(count > 0, "empty item stack at {pos:?}");
        let catalog = self.map.catalog();
        let liquid = catalog.definition_for_item(item).is_some_and(|d| d.liquid);
        ensure!(
            self.map
                .at(pos)
                .is_some_and(|cell| self.has_floor(cell, pos)
                    && (cell.terrain.cost > 0
                        || has_flag(cell, "PLACE_ITEM")
                        || liquid && stores_fuel(&cell.terrain.id))),
            "invalid item position {pos:?}"
        );
        match item {
            Item::Battery => {}
            Item::Bandage => ensure!(
                self.bandage_stats().is_some(),
                "missing bandages definition"
            ),
            Item::Bat | Item::Cudgel | Item::Flail => ensure!(
                self.weapon_stats(item).is_some(),
                "missing {} definition",
                self.item_id(item)
            ),
            Item::Jacket | Item::Kevlar => ensure!(
                self.armor_protection(item).is_some(),
                "missing {} definition",
                self.item_id(item)
            ),
            Item::Dynamic(_) => ensure!(
                self.item_definition(item).is_some(),
                "unknown item {item:?}"
            ),
        }
        self.insert_items(item, count, Some(pos))?;
        Ok(())
    }

    pub(super) fn set_conjured_count(&mut self, id: u64, count: u16) {
        self.items.portions.insert(id, count);
    }

    pub(super) fn insert_items(
        &mut self,
        item: Item,
        count: u16,
        position: Option<Point>,
    ) -> Result<u64> {
        if self.gun_mods_enabled && self.map.catalog().default_mods(item).next().is_some() {
            // Reserve the entire stack and every supplied part before
            // mutating the inventory, including the u16 per-kind limit.
            let mut units = u64::from(count);
            for part in self.map.catalog().default_mods(item) {
                ensure!(
                    self.items
                        .quantities
                        .get(&part)
                        .map_or(0, |q| q.total)
                        .checked_add(u32::from(count))
                        .is_some_and(|total| total <= self.quantity_limit()),
                    "too many factory gun mods"
                );
                units = units
                    .checked_add(u64::from(count))
                    .context("too many factory gun mods")?;
            }
            self.items
                .last_id
                .checked_add(units)
                .context("item instance ids exhausted")?;
            let first = self.insert_raw_items(item, count, position)?;
            self.issue_gun_mods(first, item, count)?;
            return Ok(first);
        }
        self.insert_raw_items(item, count, position)
    }

    fn insert_raw_items(&mut self, item: Item, count: u16, position: Option<Point>) -> Result<u64> {
        let batch = Batch {
            kind: item,
            position,
            rot_delta: 0,
            born_at: if self.needs.is_some() && self.map.catalog().food_stats(item).is_some() {
                i128::from(self.elapsed_moves)
            } else {
                0
            },
            count,
            contents: None,
            gas_mask: None,
            relic_turn: None,
            stored_charges: self
                .item_definition(item)
                .and_then(|def| def.battery)
                .map(|b| b.initial),
            damage: 0,
        };
        let last = self
            .items
            .last_id
            .checked_add(u64::from(batch.units()))
            .context("item instance ids exhausted")?;
        self.check_new_objects(last)?;
        let limit = self.quantity_limit();
        self.items
            .add_total(item, u32::from(count), limit)
            .with_context(|| format!("too many {item:?} items"))?;
        let first = self.items.last_id + 1;
        self.items.insert_batch(first, batch);
        self.items.last_id = last;
        if position.is_none() {
            self.items
                .quantities
                .get_mut(&item)
                .expect("reserved kind")
                .carried += u32::from(count);
        }
        Ok(first)
    }

    /// Relocate a ground item batch to `to` without isolating, merging, or
    /// detaching nested contents. Preserves the exact batch id.
    pub(in crate::world) fn move_blast_item(&mut self, id: u64, to: Point) -> bool {
        let Some(from) = self.items.batches.get(&id).and_then(|batch| batch.position) else {
            return false;
        };
        if from == to {
            return false;
        }
        self.items.move_batch_to(id, Some(to));
        self.invalidate_visibility();
        true
    }

    #[cfg(test)]
    pub(in crate::world) fn nested_parent(&self, id: u64) -> Option<u64> {
        self.items.nested.parent(id)
    }

    /// A closing NOITEM door pushes whole physical batches onto an open
    /// tile. Loose liquids spill, and glass can break on impact.
    pub(super) fn clear_gate_items(&mut self, from: Point, to: Point) {
        let breakable = self
            .ground_instances_at(from)
            .filter_map(|i| {
                let def = self.item_definition(i.kind)?;
                (def.liquid || def.materials.contains("glass")).then_some((i.id, def.liquid))
            })
            .collect::<Vec<_>>();
        for (id, liquid) in breakable {
            if liquid
                || self
                    .settlement
                    .as_mut()
                    .expect("working winch")
                    .rolls
                    .below(2)
                    == 0
            {
                self.dismiss_item(id);
            }
        }
        if let Some(tile) = self.items.ground.remove(&from) {
            let dest = self.items.ground.entry(to).or_default();
            for (item, count) in tile.stacks {
                dest.add_stack(item, count);
            }
            for id in tile.batches {
                self.items
                    .batches
                    .get_mut(&id)
                    .expect("ground batch")
                    .position = Some(to);
                dest.batches.insert(id);
            }
            self.invalidate_visibility();
        }
    }

    /// At most one stack per kind, in objective-first order regardless of placement order.
    pub fn items_at(&self, pos: Point) -> &[(Item, u32)] {
        self.items
            .ground
            .get(&pos)
            .map_or(&[], |tile| tile.stacks.as_slice())
    }

    /// The highest-priority item on the square, if any.
    pub fn item_at(&self, pos: Point) -> Option<Item> {
        self.items_at(pos).first().map(|&(item, _)| item)
    }

    /// BN pickup::nearby_items_for_pickup includes impassable furniture in reach.
    pub fn can_access_items(&self, pos: Point) -> bool {
        self.player.x.abs_diff(pos.x) <= 1
            && self.player.y.abs_diff(pos.y) <= 1
            && self
                .map
                .at(pos)
                .is_some_and(|cell| !has_flag(cell, "SEALED"))
    }

    /// In reach and not behind the wall of a slanted vehicle, through which
    /// BN picks nothing up.
    pub fn can_pick_up_at(&self, pos: Point) -> bool {
        self.can_access_items(pos) && !self.vehicle_wall(self.player, pos)
    }

    /// Character::drop also requires map::can_put_items_ter_furn at the destination.
    pub fn can_drop_at(&self, pos: Point) -> bool {
        self.can_access_items(pos)
            && self
                .map
                .at(pos)
                .is_some_and(|cell| self.has_floor(cell, pos) && !has_flag(cell, "NOITEM"))
    }

    /// What monster::to_item wrote on this inactive robot item, if anything.
    pub fn robot_item(&self, id: u64) -> Option<&crate::character::RobotItemState> {
        self.items.robot_items.get(&id)
    }

    /// Resolve a live physical id, including one in the middle of a placement.
    pub fn instance(&self, id: u64) -> Option<ItemInstance> {
        let (_, batch) = self.items.batch(id)?;
        Some(batch.instance(id, self.items.equipped(id)))
    }

    /// Outer items in placement order. Query `contents` on each id for nested liquid.
    pub fn instances(&self) -> impl Iterator<Item = ItemInstance> + '_ {
        let items = &self.items;
        items.batches.iter().flat_map(move |(&first, batch)| {
            (0..batch.units()).map(move |index| {
                let id = first + u64::from(index);
                batch.instance(id, items.equipped(id))
            })
        })
    }

    /// Batch start ids on `pos` in ascending physical id order.
    pub fn ground_batches_at(&self, pos: Point) -> impl Iterator<Item = u64> + '_ {
        self.items
            .ground
            .get(&pos)
            .into_iter()
            .flat_map(|tile| tile.batches.iter().copied())
    }

    /// Outer items on `pos` in exact ascending physical id order.
    pub fn ground_instances_at(&self, pos: Point) -> impl Iterator<Item = ItemInstance> + '_ {
        let items = &self.items;
        self.ground_batches_at(pos).flat_map(move |first| {
            let batch = items.batches[&first];
            (0..batch.units()).map(move |index| {
                let id = first + u64::from(index);
                batch.instance(id, items.equipped(id))
            })
        })
    }

    /// Carried outer items followed by accessible ground items within reach.
    pub(super) fn accessible_instances(
        &self,
        include_ground: bool,
    ) -> impl Iterator<Item = ItemInstance> + '_ {
        let items = &self.items;
        let expand = move |first: u64| {
            let batch = items.batches[&first];
            (0..batch.units()).map(move |index| {
                let id = first + u64::from(index);
                batch.instance(id, items.equipped(id))
            })
        };
        let carried = items.carried.ids().flat_map(expand);
        let player = self.player;
        let ground = include_ground
            .then(|| {
                std::iter::once(player)
                    .chain(
                        crate::Direction::ALL
                            .into_iter()
                            .filter_map(move |d| player.neighbor(d)),
                    )
                    .filter(move |&p| self.can_access_items(p))
            })
            .into_iter()
            .flatten()
            .flat_map(move |p| self.ground_instances_at(p));
        carried.chain(ground)
    }

    /// Carried totals including equipment, in the same order as the ground stacks.
    pub fn inventory(&self) -> impl Iterator<Item = (Item, u32)> + '_ {
        self.items
            .quantities
            .iter()
            .filter(|(_, q)| q.carried > 0)
            .map(|(&kind, q)| (kind, q.carried))
    }

    /// Includes the equipped unit, if any.
    pub fn count(&self, item: Item) -> u32 {
        self.items.quantities.get(&item).map_or(0, |q| q.carried)
    }

    pub(super) fn put_creation_down(&mut self, id: u64) {
        let kind = self.items.isolate(id).kind;
        self.items.move_batch_to(id, Some(self.player));
        self.items
            .quantities
            .get_mut(&kind)
            .expect("creation")
            .carried -= 1;
    }

    pub(super) fn conjured_kind(&self, id: u64) -> Option<Item> {
        let here = self.instance(id).map(|it| it.kind);
        let inside = self.items.nested.get(id).map(|b| b.kind);
        here.or(inside).or_else(|| {
            self.zones
                .parked
                .values()
                .find_map(|zone| zone.ground.batches.get(&id).map(|batch| batch.kind))
        })
    }

    /// A placed tool leaves the hand as well as the inventory. The caller
    /// has already checked that it is a carried, discrete place_trap item.
    pub(super) fn consume_trap_tool(&mut self, id: u64) {
        if self.items.weapon == Some(id) {
            self.items.equip_weapon(None);
        }
        self.consume_material(id, 1);
        self.invalidate_visibility();
    }

    /// BN use_charges and use_amount: spend `count` charges of a carried
    /// count-by-charges pack, or one whole item. A used-up wielded item
    /// leaves the hand empty.
    pub(super) fn spend_carried(&mut self, id: u64, count: u16) {
        if self.items.weapon == Some(id) && self.pack_charges(id).map_or(true, |n| n <= count) {
            self.items.equip_weapon(None);
        }
        self.consume_material(id, count);
        self.invalidate_visibility();
    }

    /// Temporary objects keep their physical id across drops, equipment and
    /// parked maps. Remove them from the same indexes as ordinary consumption.
    pub(super) fn dismiss_item(&mut self, id: u64) {
        if self.instance(id).is_some() {
            if self.items.weapon == Some(id) {
                self.items.equip_weapon(None);
                self.reset_aim();
            }
            self.items.worn.remove(id);
            self.items.isolate(id);
            self.items.consume_one(id);
            self.invalidate_visibility();
            return;
        }
        if self.is_nested(id) {
            self.items.end_nested(id);
            self.items.end_one_nested(id);
            self.invalidate_visibility();
            return;
        }
        if let Some(zone) = self
            .zones
            .parked
            .values_mut()
            .find(|zone| zone.ground.batches.contains_key(&id))
        {
            let ground = &mut std::sync::Arc::make_mut(zone).ground;
            let batch = ground.remove_batch(id).expect("found conjuration");
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("item quantity")
                .total -= 1;
            self.items.end_nested(id);
            self.items.portions.remove(&id);
            self.items.native.remove(id);
        }
    }

    pub(super) fn set_pack_charges(&mut self, id: u64, charges: u16) {
        self.items.isolate(id);
        self.items.portions.insert(id, charges);
    }

    pub(in crate::world) fn set_cargo_charges(&mut self, id: u64, charges: u16) {
        self.items.portions.insert(id, charges);
    }

    pub(super) fn spend_portion(&mut self, id: u64) {
        let count = self.pack_charges(id).unwrap_or(1);
        self.items.isolate(id);
        if count > 1 {
            self.items.portions.insert(id, count - 1);
        } else {
            self.items.consume_one(id);
        }
    }

    /// Remove one unequipped unit, for example when installing a battery at the relay.
    pub fn consume(&mut self, item: Item) -> bool {
        if self.hp == 0
            || (self.vehicle_assembly_enabled() && self.item_id(item) == "generic_folded_vehicle")
        {
            return false;
        }
        // consume_one removes the last physical unit. Preserve that
        // ordering, skipping any occupied copies in the same batch.
        let Some((first, last, id)) = self
            .items
            .batches
            .iter()
            .filter(|(_, b)| b.carried(item))
            .filter(|&(&first, _)| !self.items.equipped(first))
            // What the hands hold goes last.
            .chain(
                self.items
                    .batches
                    .iter()
                    .filter(|&(&first, b)| b.carried(item) && self.uses_held(first)),
            )
            .find_map(|(&first, b)| {
                let last = first + u64::from(b.units() - 1);
                (first..=last)
                    .rev()
                    .find(|&id| !self.holds_animal(id) && !self.holds_solids(id))
                    .map(|id| (first, last, id))
            })
        else {
            return false;
        };
        if id == last {
            self.items.consume_one(first);
        } else {
            self.items.isolate(id);
            self.items.consume_one(id);
        }
        true
    }

    pub(super) fn limited_inventory(&self) -> bool {
        self.manual_pickup && self.survivor.is_some()
    }

    /// BN's map::add_item_or_charges requires a host for NO_DROP items.
    fn needs_container(&self, kind: Item) -> bool {
        self.item_definition(kind)
            .is_some_and(|def| def.flags.contains("NO_DROP"))
    }

    /// Show whether a pickup would use storage, fill an empty equipment slot
    /// or fail. The first weapon or coat can be used before there are any pockets.
    pub fn pickup_preview(&self, id: u64) -> Outcome {
        let Some(item) = self.instance(id) else {
            return Outcome::Blocked;
        };
        if self.hp == 0 || !item.position.is_some_and(|p| self.can_pick_up_at(p)) {
            return Outcome::Blocked;
        }
        let kind = item.kind;
        if self.holds_standing_drink(id) {
            return Outcome::NeedsContainer;
        }
        if self.limited_inventory() {
            // Custom shelter supplies can include loose bionic weapons or files.
            // Taking one would permanently occupy the survivor's limited pockets.
            if self.needs_container(kind) {
                return Outcome::NeedsContainer;
            }
            let load = self.load();
            let (weight, volume) = self.dimensions(item);
            if !load.can_lift(weight, self.lifts_overload()) {
                return Outcome::TooHeavy;
            }
            if !load.can_store(weight, volume, self.lifts_overload()) {
                let slot = if self.weapon().is_none()
                    && self.mech_weapon().is_none()
                    && self.is_weapon_instance(id, kind)
                {
                    Outcome::Wielded(kind)
                } else if self
                    .armor_instance_stats(id)
                    .is_some_and(|armor| self.free_armor_slot_for(id, kind, armor))
                    && self.wear_denial_for(id, kind).is_none()
                {
                    Outcome::Worn(kind)
                } else {
                    return Outcome::NoStorage;
                };
                let worn = matches!(slot, Outcome::Worn(_));
                return if self.incompatible_gear(item) && !(worn && self.has_sling(id)) {
                    Outcome::HandsBusy
                } else {
                    slot
                };
            }
        }
        Outcome::PickedUp(kind)
    }

    pub(super) fn pickup(&mut self, id: u64) -> Outcome {
        let preview = self.pickup_preview(id);
        self.finish_pickup(id, preview, false)
    }

    fn finish_pickup(&mut self, id: u64, preview: Outcome, keeps: bool) -> Outcome {
        let worn = matches!(preview, Outcome::Worn(_));
        let held = self.weapon_instance();
        match preview {
            Outcome::Wielded(_) => self.items.equip_weapon(Some(id)),
            Outcome::Worn(_) => {
                self.items.worn =
                    self.wearing(id, self.armor_instance_stats(id).expect("wearable pickup"))
            }
            Outcome::PickedUp(_) => {}
            failure => return failure,
        }
        let item = self.instance(id).expect("validated pickup");
        self.collect(item);
        if !keeps {
            self.spill_bucket(id, self.player);
        }
        self.put_away_drink(id);
        if let Some(old) = held {
            self.put_away_drink(old);
        }
        if worn {
            self.put_on(id);
        }
        self.last_pickups.push((item.kind, self.pickup_units(item)));
        self.note_own_pickups([id]);
        Outcome::PickedUp(item.kind)
    }

    pub(in crate::world) fn collect(&mut self, item: ItemInstance) {
        let id = item.id;
        let ItemInstance { kind, count, .. } = item;
        self.put_unit(id, None);
        self.items
            .quantities
            .get_mut(&kind)
            .expect("placed item")
            .carried += u32::from(count);
    }

    /// Preview the selected quantity before choosing a destination.
    pub fn drop_cost(&self, id: u64, count: u16) -> Result<u32, Outcome> {
        let mut item = self.instance(id).ok_or(Outcome::Blocked)?;
        if self.hp == 0 || item.position.is_some() || count == 0 || count > item.count {
            return Err(Outcome::Blocked);
        }
        if self.needs_container(item.kind) {
            return Err(Outcome::CannotDrop);
        }
        if item.equipped
            && self.weapon_instance() != Some(id)
            && (self.armor_instance_stats(id).is_some() || self.splint_kind(item.kind).is_some())
        {
            if self.limited_inventory()
                && !self.fits_equipment(
                    self.weapon_instance(),
                    &self.items.worn.without(id),
                    Some(id),
                )
            {
                return Err(Outcome::NoStorage);
            }
            return Ok(250);
        }
        if self.cuffs_locked() == Some(id) {
            return Err(Outcome::HandsBusy);
        }
        if self.weapon_instance() == Some(id) {
            return Ok(0);
        }
        item.count = count;
        Ok(self.handling_moves(item))
    }

    /// A drop that the player asked for. Remember what BN's sentence about it
    /// has to know.
    pub(super) fn drop_on_purpose(&mut self, id: u64, count: u16, position: Point) -> Outcome {
        let note = self.instance(id).map(|it| {
            // As in `place_carried`, a part of a stack gets the next id.
            let (id, units) = if count < it.count {
                (self.items.last_id.saturating_add(1), count.into())
            } else {
                (id, self.pickup_units(it))
            };
            DropNote {
                id,
                units,
                at: position,
                began: self.elapsed_moves,
                several: false,
            }
        });
        let outcome = self.drop_item(id, count, position);
        if matches!(outcome, Outcome::Dropped(_)) {
            self.last_drop = note;
        }
        outcome
    }

    /// What the last action put down, if it was a drop.
    pub fn last_drop(&self) -> Option<DropNote> {
        self.last_drop
    }

    /// BN `drop_on_map` tells about all items of one turn in one sentence.
    /// Count the drop before the last one, of the same type or not, with it.
    pub fn join_last_drop(&mut self, earlier: DropNote, same_type: bool) {
        if let Some(note) = &mut self.last_drop {
            *note = DropNote {
                units: earlier.units.saturating_add(note.units),
                several: earlier.several || !same_type,
                ..earlier
            };
        }
    }

    /// After drop_cost validates the item, check the destination and keep the
    /// original id on a whole item or the remainder of a split pack.
    pub(super) fn drop_item(&mut self, id: u64, count: u16, position: Point) -> Outcome {
        if !self.can_drop_at(position) {
            return Outcome::Blocked;
        }
        let splitting = self.instance(id).is_some_and(|item| count < item.count);
        let outcome = self.place_carried_and_leave(id, count, position);
        if matches!(outcome, Outcome::Dropped(_)) {
            // When splitting a stack, `place_carried` keeps `id` as the carried
            // remainder and assigns `self.items.last_id` to the dropped copy.
            let dropped = if splitting { self.items.last_id } else { id };
            self.trigger_drop_action(dropped, position);
        }
        outcome
    }

    /// Callers validate reach for a drop or the flight path for a throw.
    pub(super) fn place_carried_and_leave(
        &mut self,
        id: u64,
        count: u16,
        position: Point,
    ) -> Outcome {
        if self.cuffs_locked() == Some(id) {
            return Outcome::HandsBusy;
        }
        let worn = self.worn_armor_ids().any(|it| it == id);
        // BN item::on_takeoff switches a part off while the survivor still has
        // it. A worn garment is one item, so placing it cannot fail after this.
        if worn {
            self.items.worn.remove(id);
            self.took_off(id);
        }
        self.place_carried(id, count, position)
    }

    /// Callers validate reach for a drop or the flight path for a throw.
    fn place_carried(&mut self, id: u64, count: u16, position: Point) -> Outcome {
        let item = self.instance(id).expect("validated carried item");
        let kind = item.kind;
        if count < item.count {
            let Some(new_id) = self.items.last_id.checked_add(1) else {
                return Outcome::Blocked;
            };
            self.items.isolate(id).count -= count;
            self.items.last_id = new_id;
            self.items.native.divide(id, new_id);
            self.items.insert_batch(
                new_id,
                Batch {
                    kind,
                    position: Some(position),
                    count,
                    contents: None,
                    stored_charges: None,
                    relic_turn: None,
                    gas_mask: None,
                    born_at: 0,
                    rot_delta: 0,
                    damage: 0,
                },
            );
        } else {
            self.put_unit(id, Some(position));
            if self.items.weapon == Some(id) {
                self.items.equip_weapon(None);
            }
            self.items.worn.remove(id);
            self.disconnect_remote_item(id);
        }
        self.items
            .quantities
            .get_mut(&kind)
            .expect("carried item")
            .carried -= u32::from(count);
        self.part_pile(id);
        Outcome::Dropped(kind)
    }

    /// The copy that the shortcut for this kind takes or puts away.
    pub fn shortcut_id(&self, item: Item) -> Result<u64, Outcome> {
        if self.hp == 0
            || matches!(item, Item::Battery | Item::Bandage)
            || (matches!(item, Item::Dynamic(_))
                && self.weapon_stats(item).is_none()
                && self.armor_stats(item).is_none())
        {
            return Err(Outcome::Blocked);
        }
        self.preferred_gear_id(item)
            .ok_or(Outcome::MissingGear(item))
    }

    /// Inspection still works after death. Prefer the active copy, then
    /// the first one carried, independent of whether an action is legal.
    pub(super) fn preferred_gear_id(&self, item: Item) -> Option<u64> {
        let active = self
            .items
            .weapon
            .into_iter()
            .chain(self.items.worn.ids())
            .find(|id| self.items.batches[id].kind == item);
        active.or_else(|| {
            self.items
                .batches
                .iter()
                .find(|(_, batch)| batch.carried(item))
                .map(|(&id, _)| id)
        })
    }

    /// Preview the shortcut for this kind without changing equipment or time.
    pub fn gear_shortcut(&self, item: Item) -> Outcome {
        match self.shortcut_id(item) {
            Ok(id) => self.gear_change(id),
            Err(reason) => reason,
        }
    }

    pub(super) fn toggle_gear(&mut self, item: Item) -> Outcome {
        match self.shortcut_id(item) {
            Ok(id) => self.toggle_instance(id),
            Err(reason) => reason,
        }
    }

    /// Preview one physical selection. A swap must leave enough storage for
    /// the old equipment, including any change in pockets when replacing armor.
    pub fn gear_change(&self, id: u64) -> Outcome {
        let Some(item) = self
            .instance(id)
            .filter(|item| self.hp > 0 && item.position.is_none())
        else {
            return Outcome::Blocked;
        };
        let outcome = self.gear_change_of(item, false);
        self.with_whole_pile(id, outcome, |view| view.gear_change(id))
    }

    /// The same for the `w` of BN: a garment goes into the hands and not onto
    /// the body, also one that is worn now.
    pub fn wield_change(&self, id: u64) -> Outcome {
        self.instance(id)
            .filter(|item| self.hp > 0 && item.position.is_none())
            .map_or(Outcome::Blocked, |item| {
                let outcome = self.gear_change_of(item, true);
                self.with_whole_pile(id, outcome, |view| view.wield_change(id))
            })
    }

    /// Whether the shortcut puts this kind on although hands can hold it.
    pub fn goes_on_body(&self, kind: Item) -> bool {
        self.weapon_stats(kind).is_none()
            && (self.armor_stats(kind).is_some() || self.splint_kind(kind).is_some())
    }

    fn gear_change_of(&self, item: ItemInstance, hold: bool) -> Outcome {
        let ItemInstance { id, kind, .. } = item;
        let garment = self.goes_on_body(kind);
        let wieldable = self.weapon_instance() == Some(id)
            || self.can_wield_instance(id, kind) && (hold || !garment);
        let slung = item.equipped && self.has_sling(id);
        if wieldable && (garment || slung) && self.weapon_instance() != Some(id) {
            return self.garment_in_hand(item);
        }
        // Cuffs on the wrists stay, and nothing else can be taken in hand.
        if self
            .cuffs_locked()
            .is_some_and(|cuffs| cuffs == id || wieldable)
        {
            return Outcome::HandsBusy;
        }
        if !item.equipped
            && (self.mutation_blocks_gear(kind)
                || self.filter_limit_reached(kind)
                || (self.armor_stats(kind).is_some() && self.wool_allergy_blocks(kind)))
        {
            return Outcome::Blocked;
        }
        if !item.equipped && self.incompatible_gear(item) {
            return Outcome::HandsBusy;
        }
        let next = (!item.equipped).then_some(id);
        if wieldable {
            if self.implant_weapon().is_some() || self.mech_weapon().is_some() {
                return Outcome::HandsBusy;
            }
            if self.limited_inventory() && !self.fits_equipment(next, &self.items.worn, None) {
                return Outcome::NoStorage;
            }
            if item.equipped {
                Outcome::Stowed(kind)
            } else {
                Outcome::Wielded(kind)
            }
        } else if self.splint_kind(kind).is_some() {
            let worn = if item.equipped {
                self.items.worn.without(id)
            } else {
                let Some(limb) = self.splint_place(kind) else {
                    return Outcome::Blocked;
                };
                self.items.worn.splinted_with(id, limb)
            };
            if self.limited_inventory() && !self.fits_equipment(self.weapon_instance(), &worn, None)
            {
                return Outcome::NoStorage;
            }
            if item.equipped {
                Outcome::Removed(kind)
            } else {
                Outcome::Worn(kind)
            }
        } else if let Some(stats) = self.armor_stats(kind) {
            if self.wear_denial(id).is_some() {
                return Outcome::Blocked;
            }
            let worn = if item.equipped {
                self.items.worn.without(id)
            } else {
                self.wearing(id, stats)
            };
            if self.limited_inventory() && !self.fits_equipment(self.weapon_instance(), &worn, None)
            {
                return Outcome::NoStorage;
            }
            if item.equipped {
                Outcome::Removed(kind)
            } else {
                Outcome::Worn(kind)
            }
        } else {
            Outcome::Blocked
        }
    }

    /// Whether a garment of the bag or of the body can go into the hands.
    fn garment_in_hand(&self, item: ItemInstance) -> Outcome {
        let ItemInstance { id, kind, .. } = item;
        if self.cuffs_locked().is_some()
            || self.implant_weapon().is_some()
            || self.mech_weapon().is_some()
        {
            return Outcome::HandsBusy;
        }
        if item.equipped && self.wear_denial(id).is_some() {
            return Outcome::Blocked;
        }
        // The shield that goes into the hands no longer hinders them.
        let hindered = self.hinders_hands_without(Some(id));
        if hindered && self.is_two_handed(id) {
            return Outcome::HandsBusy;
        }
        let worn = self.items.worn.without(id);
        if self.limited_inventory() && !self.fits_equipment(Some(id), &worn, None) {
            // BN puts the old weapon away first. What the pockets of the
            // garment held falls to the ground after it comes off.
            let falls = item.equipped
                && self.in_wave(gates::ITEMS_UNDRESS_TUMBLE)
                && self.can_drop_at(self.player)
                && (self.weapon_instance().is_none()
                    || self.fits_equipment(Some(id), &self.items.worn, None));
            if !falls {
                return Outcome::NoStorage;
            }
        }
        Outcome::Wielded(kind)
    }

    /// Moves of `Character::item_handling_cost` for a change of what the hands
    /// hold: what they put away, and then what they take. None in older games,
    /// where each change is one second.
    pub(super) fn hand_moves(&self, id: u64, outcome: Outcome) -> Option<u32> {
        if !self.in_wave(crate::world::gates::ITEMS_WIELD_ANY) {
            return None;
        }
        let old = self.weapon_instance().and_then(|old| self.instance(old));
        let stowed = old.map_or(0, |old| self.handling_moves(old));
        match outcome {
            Outcome::Stowed(_) => Some(stowed),
            Outcome::Wielded(_) => Some(stowed + self.wield_moves(self.instance(id)?)),
            _ => None,
        }
    }

    pub(super) fn toggle_instance(&mut self, id: u64) -> Outcome {
        self.change_gear(id, self.gear_change(id))
    }

    /// Take a carried or worn thing in hand, or put the one there away.
    pub(super) fn wield_any(&mut self, id: u64) -> Outcome {
        self.change_gear(id, self.wield_change(id))
    }

    pub(super) fn change_gear(&mut self, id: u64, outcome: Outcome) -> Outcome {
        let held = self.weapon_instance();
        let mut undressed = false;
        match outcome {
            Outcome::Wielded(_) => {
                #[cfg(feature = "lua")]
                let old_weapon = self.weapon_instance();
                undressed = self.items.worn.ids().any(|worn| worn == id);
                if undressed {
                    #[cfg(feature = "lua")]
                    if !self.lua_try_takeoff(id) {
                        return Outcome::Blocked;
                    }
                    self.items.worn.remove(id);
                    self.took_off(id);
                    #[cfg(feature = "lua")]
                    self.lua_on_item_takeoff(id);
                }
                self.items.isolate(id);
                self.items.equip_weapon(Some(id));
                #[cfg(feature = "lua")]
                {
                    if let Some(old) = old_weapon.filter(|&old| old != id) {
                        self.lua_on_unwield(old);
                    }
                    self.lua_on_wield(id);
                }
            }
            Outcome::Worn(kind) => {
                #[cfg(feature = "lua")]
                if !self.lua_try_wear(id) {
                    return Outcome::Blocked;
                }
                self.items.isolate(id);
                let before: Vec<_> = self.worn_armor_ids().collect();
                self.items.worn = match self.splint_place(kind) {
                    Some(limb) => self.items.worn.splinted_with(id, limb),
                    None => self.wearing(id, self.armor_instance_stats(id).expect("wearable item")),
                };
                for old in before {
                    if !self.worn_armor_ids().any(|it| it == old) {
                        self.took_off(old);
                        #[cfg(feature = "lua")]
                        self.lua_on_item_takeoff(old);
                    }
                }
                self.put_on(id);
                #[cfg(feature = "lua")]
                self.lua_on_item_wear(id);
            }
            Outcome::Stowed(_) => {
                self.items.equip_weapon(None);
                self.spill_stowed(id);
                #[cfg(feature = "lua")]
                self.lua_on_unwield(id);
            }
            Outcome::Removed(_) => {
                #[cfg(feature = "lua")]
                if !self.lua_try_takeoff(id) {
                    return Outcome::Blocked;
                }
                self.items.worn.remove(id);
                self.took_off(id);
                #[cfg(feature = "lua")]
                self.lua_on_item_takeoff(id);
            }
            _ => {}
        }
        if let Some(old) = held {
            self.put_away_drink(old);
            if self.weapon_instance() != Some(old) {
                self.part_pile(old);
            }
        }
        if undressed && self.in_wave(gates::ITEMS_UNDRESS_TUMBLE) {
            self.let_tumble();
        }
        outcome
    }

    /// BN `item::count`: the charges of what counts by charges, such as loose
    /// nails, else the pieces.
    pub fn pickup_units(&self, it: ItemInstance) -> u32 {
        let charges = self.pack_charges_for(it);
        charges.map_or(it.count, |n| n.max(1)).into()
    }

    /// Remember which of the items `ids`, just picked up, differ from others
    /// of their type.
    pub(super) fn note_own_pickups(&mut self, ids: impl IntoIterator<Item = u64>) {
        if !self.in_wave(1) {
            return;
        }
        let own = |id: &u64| {
            // Taint alone is no news: it must stay hidden.
            self.item_state(*id).is_some_and(|s| !s.only_taint())
                || self.robot_item(*id).is_some()
                || self.conjuration(*id).is_some()
        };
        let own: Vec<_> = ids.into_iter().filter(own).collect();
        self.own_pickups.extend(own);
    }

    /// The items among [`World::last_pickups`] with a state of their own, for
    /// example a label. A report can name each of them. One may be gone since.
    pub fn own_pickups(&self) -> &[u64] {
        &self.own_pickups
    }

    /// Quantities transferred by the last action, independent of any items already carried.
    pub fn last_pickups(&self) -> &[(Item, u32)] {
        &self.last_pickups
    }

    /// Whether auto-pickup left items behind on the last step for lack of carry room.
    pub fn last_pickup_blocked(&self) -> bool {
        self.last_pickup_blocked
    }

    /// The highest-priority item picked up on the last action, if any.
    pub fn last_pickup(&self) -> Option<Item> {
        self.last_pickups.first().map(|&(item, _)| item)
    }

    /// Actual HP restored before enemies acted, independent of any damage taken that turn.
    pub fn healed(&self) -> u16 {
        self.healed
    }

    pub fn bandage_stats(&self) -> Option<BandageStats> {
        self.map.catalog().bandage()
    }

    pub fn battery_capacity(&self) -> Option<u16> {
        self.map.catalog().battery_capacity()
    }

    pub fn weapon_instance(&self) -> Option<u64> {
        self.items.weapon
    }

    pub fn weapon(&self) -> Option<Item> {
        self.weapon_instance()
            .map(|id| self.items.batches[&id].kind)
            .or_else(|| self.implant_weapon())
    }

    pub fn armor(&self) -> Option<Item> {
        self.armor_instance().map(|id| self.items.batches[&id].kind)
    }

    /// Whether this copy is a weapon, or the tool that the profession holds.
    fn is_weapon_instance(&self, id: u64, kind: Item) -> bool {
        match self.items.profession_tool {
            Some((issued, tool)) if tool == kind => id == issued,
            _ => self.weapon_stats(kind).is_some(),
        }
    }

    /// Whether the hands can hold it.
    fn can_wield_instance(&self, id: u64, kind: Item) -> bool {
        self.is_weapon_instance(id, kind) || self.any_grip(kind).is_some()
    }

    /// BN `Character::can_wield` keeps only liquids out of the hands. A thing
    /// that never leaves the body has its own rules.
    pub(super) fn any_grip(&self, kind: Item) -> Option<(WeaponStats, crate::DurabilityStats)> {
        (self.in_wave(crate::world::gates::ITEMS_WIELD_ANY) && !self.needs_container(kind))
            .then(|| self.map.catalog().any_grip(kind))?
    }

    /// The figures of a blow with this kind in the hands, weapon or not.
    /// [`World::weapon_stats`] answers only for what counts as a weapon.
    pub fn grip_stats(&self, kind: Item) -> Option<WeaponStats> {
        self.weapon_stats(kind)
            .or_else(|| self.any_grip(kind).map(|grip| grip.0))
    }

    /// Whether this is in the hands of a game where they give what they hold
    /// like the bag does.
    pub(in crate::world) fn uses_held(&self, id: u64) -> bool {
        self.items.weapon == Some(id) && self.in_wave(crate::world::gates::ITEMS_WIELD_ANY)
    }

    /// Whether the survivor can use this up or give it away: it is in the bag
    /// or in the hands. BN searches both.
    pub(in crate::world) fn in_bag_or_hand(&self, it: &ItemInstance) -> bool {
        it.position.is_none() && (!it.equipped || self.uses_held(it.id))
    }

    fn held_tool_stats(&self, item: Item) -> Option<WeaponStats> {
        let def = self.item_definition(item)?;
        if def.liquid || def.volume_ml <= 0 {
            return None;
        }
        WeaponStats::melee(def, false).ok()
    }

    pub fn weapon_stats(&self, item: Item) -> Option<WeaponStats> {
        if self.fist_gear {
            if let Some((stats, _)) = self.item_definition(item)?.fist_weapon {
                return Some(stats);
            }
        }
        // A riot robot puts its cuffs into the hands, where every rule of a
        // wielded thing needs numbers for them.
        if self.implant_weapon() == Some(item)
            || self.weapon() == Some(item) && self.item_id(item) == "e_handcuffs"
        {
            let def = self.item_definition(item)?;
            return WeaponStats::melee(def, def.weight_mg <= 0 || def.volume_ml <= 0).ok();
        }
        if self.weapon_attacks_enabled() {
            if let Some(stats) = self.map.catalog().profiled_weapon_stats(item) {
                return Some(stats);
            }
        }
        #[cfg(feature = "lua")]
        if !self.weapon_attacks_enabled()
            && self.item_id(item) == "stick_long"
            && self
                .lua_session
                .as_ref()
                .is_some_and(crate::mods::Session::has_callbacks)
        {
            return WeaponStats::melee(self.item_definition(item)?, false).ok();
        }
        let gun = self
            .map
            .catalog()
            .gun_stats(item)
            .or_else(|| self.ups_gun(item));
        if self.ranged_enabled() && gun.is_some() {
            let def = self.item_definition(item)?;
            return WeaponStats::melee(def, def.weight_mg == 0 && def.volume_ml == 0).ok();
        }
        if self.combat_enabled() {
            self.map.catalog().combat_weapon_stats(item)
        } else {
            self.map.catalog().weapon_stats(item)
        }
        .or_else(|| self.held_part(item).map(|part| part.0))
        .or_else(|| {
            let (_, tool) = self.items.profession_tool?;
            (item == tool).then(|| self.held_tool_stats(item))?
        })
    }

    pub(super) fn spend_tool_charges(&mut self, id: u64, charges: u32) {
        let n = self.tool_charges(id).expect("checked tool");
        self.items.isolate(id).stored_charges = Some(n - charges);
    }

    pub fn armor_protection(&self, item: Item) -> Option<u16> {
        self.armor_stats(item).map(|stats| stats.protection)
    }

    pub fn armor_stats(&self, item: Item) -> Option<ArmorStats> {
        if self.expedition_badge(item)
            || self.in_wave(gates::SM_DRUGS) && self.item_id(item) == "rx11_stimpack"
            // The mask reader of Foodplace asks for a worn mask.
            || self.mask_token(item)
            // The 5-point anchor (`TOOL_ARMOR`) is worn for its flag.
            || self.anchor_token(item)
        {
            return Some(ArmorStats::badge());
        }
        if let Some((stats, _)) = self.powered_armor(item) {
            return Some(stats);
        }
        if let Some(stats) = self.dive_tank_armor(item) {
            return Some(stats);
        }
        if self.shield_gear {
            if let Some(shield) = self.map.catalog().blocking_armor(item) {
                return Some(shield.0);
            }
        }
        if self.radiation_gear {
            if let Some(suit) = self.map.catalog().radiation_suit(item) {
                return Some(suit.0);
            }
        }
        if self.thermoregulation_enabled() && self.combat_enabled() {
            if let Some((stats, _)) = self.map.catalog().extremity_gear(item).or_else(|| {
                self.in_wave(gates::ITEMS_POWER_ARMOR)
                    .then(|| self.map.catalog().compatible_extremity_gear(item))
                    .flatten()
            }) {
                return Some(stats);
            }
        }
        if self.environment.is_some() {
            if let Some((stats, _, _)) = self.respirator(item) {
                return Some(stats);
            }
        }
        if self.keen_senses() {
            if let Some((stats, _)) = self.map.catalog().sense_gear(item) {
                return Some(stats);
            }
        }
        if self.combat_enabled() {
            self.map
                .catalog()
                .combat_armor_stats(item)
                .or_else(|| self.split_armor(item).map(|split| split.stats))
                .or_else(|| self.plain_armor(item).map(|plain| plain.0))
        } else {
            self.map.catalog().armor_stats(item)
        }
    }

    pub fn bat_equipped(&self) -> bool {
        self.weapon() == Some(Item::Bat)
    }

    pub fn jacket_equipped(&self) -> bool {
        self.worn_armor_ids()
            .any(|id| self.items.batches[&id].kind == Item::Jacket)
    }

    pub fn bat_damage(&self) -> Option<u16> {
        self.map.catalog().bat_damage()
    }

    pub fn jacket_protection(&self) -> Option<u16> {
        self.map.catalog().jacket_protection()
    }

    fn equipped_weapon_stats(&self) -> Option<WeaponStats> {
        // In older games a garment that the hands hold has no figures.
        self.weapon().and_then(|item| self.grip_stats(item))
    }

    /// Damage per strike before limiting the hit to the target's remaining HP.
    pub fn attack_damage(&self) -> u16 {
        if let Some(damage) = self.mech_melee_damage() {
            return damage;
        }
        self.attack_damage_for(self.weapon())
    }

    /// Maximum number of squares along a straight melee attack.
    pub fn reach(&self) -> u8 {
        if self.piloting_mech() {
            return 1;
        }
        self.equipped_weapon_stats().map_or(1, |stats| stats.reach)
    }

    /// Maximum bashing damage prevented by all covering torso layers.
    pub fn protection(&self) -> u16 {
        if self.combat_enabled() {
            return self
                .worn_armor_ids()
                .filter_map(|id| {
                    let item = self.items.batches[&id].kind;
                    self.armor_stats(item)?
                        .covers(crate::BodyPart::Torso)
                        .then_some(())?;
                    let bash = self
                        .armor_profile(item)?
                        .resistance(crate::DamageType::Bash, self.armor_damage(id)?);
                    Some(self.modded_resistance(id, crate::DamageType::Bash, bash))
                })
                .fold(0, u16::saturating_add);
        }
        self.armor_instance()
            .and_then(|id| self.armor_instance_stats(id))
            .map_or(0, |stats| stats.protection)
    }
}

impl World<'_> {
    /// A body change forces the garment off even if there is no pocket
    /// space. On a NOITEM tile keep it in hand luggage until it can be dropped.
    pub(super) fn push_off_armor(&mut self, id: u64) {
        self.items.worn.remove(id);
        self.took_off(id);
        if self.can_drop_at(self.player) {
            self.place_carried(id, 1, self.player);
        }
    }
}

/// Loose rounds or a liquid inside an item, without an item id of their own.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Load {
    pub(in crate::world) kind: Item,
    pub(in crate::world) count: u16,
    /// Birth and temperature change of food in a vessel. A liquid that
    /// spills stays as old as it was.
    pub(in crate::world) age: Option<(i128, i128)>,
    /// Poison and taint flags of a spilled liquid.
    pub(in crate::world) taint: (u8, Marks),
}

/// What a blast finds inside an item. Rounds that a gun or tool holds itself
/// are not contents.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Held {
    /// The installed magazine and the rounds in it.
    pub(in crate::world) magazine: Option<(Item, Option<Load>)>,
    /// The rounds of a loose magazine.
    pub(in crate::world) rounds: Option<Load>,
    pub(in crate::world) liquid: Option<Load>,
}

impl World<'_> {
    /// The ids on one square of the active floor, in placement order.
    pub(in crate::world) fn blast_item_ids(&self, p: Point) -> Vec<u64> {
        self.ground_instances_at(p).map(|it| it.id).collect()
    }

    /// Damage and its limit in BN thousandths. A reinforced garment is below
    /// zero.
    pub(in crate::world) fn blast_wear(&self, id: u64) -> (i64, i64) {
        let Some((_, batch)) = self.items.batch(id) else {
            return (0, 0);
        };
        if self.garment_reinforced(id) {
            return (-1000, 4000);
        }
        // Consumable gun mods already count in thousandths.
        let mod_wear = self.map.catalog().gun_mod_stats(batch.kind);
        if let Some(part) = mod_wear.and_then(|p| p.wear) {
            return (i64::from(batch.damage), i64::from(part.max_damage));
        }
        let step = i64::from(self.wear_step(batch.kind));
        let limit = match self.wreck_limit(batch.kind) {
            Some(limit) => i64::from(limit),
            None => self
                .item_definition(batch.kind)
                .map_or(0, |d| i64::from(d.max_damage) * 1000),
        };
        (i64::from(batch.damage) * (1000 / step.max(1)), limit)
    }

    pub(in crate::world) fn blast_held(&self, id: u64) -> Held {
        let loose = self.items.batch(id).map(|(_, batch)| batch);
        let Some(batch) = loose.or_else(|| self.items.nested.get(id).copied()) else {
            return Held::default();
        };
        let storage = &self.items.ammo;
        let load = |holder: u64| {
            storage.loads.get(&holder).map(|l| Load {
                kind: l.ammo,
                count: l.rounds,
                age: None,
                taint: (0, Marks::default()),
            })
        };
        let magazine = storage
            .installed
            .get(&id)
            .map(|mag| (mag.batch.kind, load(mag.id)));
        let rounds = self
            .map
            .catalog()
            .magazine_stats(batch.kind)
            .and_then(|_| load(id));
        let liquid = batch.contents.map(|c| {
            // A factory seal pauses the clock of what it holds.
            let sealed = self.tracks_seals()
                && self.item_definition(batch.kind).is_some_and(|d| {
                    d.preserves
                        && d.unseals_into
                            .as_deref()
                            .is_some_and(|n| self.map.catalog().item_kind(n).is_some())
                });
            let paused = if sealed {
                i128::from(self.elapsed_moves)
            } else {
                0
            };
            let ages = self.needs.is_some() && self.map.catalog().food_stats(c.kind).is_some();
            Load {
                kind: c.kind,
                count: c.charges,
                age: ages.then_some((batch.born_at + paused, batch.rot_delta)),
                taint: (c.poison, c.marks),
            }
        });
        Held {
            magazine,
            rounds,
            liquid,
        }
    }

    /// Lay rounds or a liquid on a square in packs of the catalog size.
    pub(in crate::world) fn lay_load(&mut self, at: Point, load: Load) {
        let Some(def) = self.item_definition(load.kind) else {
            return;
        };
        let size = def.default_charges.max(1);
        if load.count == 0 {
            return;
        }
        if def.liquid {
            // A full stack of one kind loses the rest, as in a blast.
            let born = load.age.map(|(born, _)| born);
            let Ok(ids) = self.place_loose_liquid(at, load.kind, load.count, born) else {
                return;
            };
            if let Some((born, delta)) = load.age {
                for (_, batch) in self.items.batches.range_mut(ids.clone()) {
                    (batch.born_at, batch.rot_delta) = (born, delta);
                }
            }
            self.spill_taint(ids, load.taint.0, load.taint.1);
            return;
        }
        let packs = load.count.div_ceil(size);
        let Ok(first) = self.insert_items(load.kind, packs, Some(at)) else {
            return;
        };
        let last = first + u64::from(packs - 1);
        if load.count % size > 0 {
            self.items.isolate(last);
            self.items.portions.insert(last, load.count % size);
        }
    }

    /// BN `map::smash_items` and `bash_items`: what a destroyed item held
    /// stays on the square. With `all` false, irremovable parts go with it.
    pub(in crate::world) fn drop_blast_contents(&mut self, id: u64, at: Point, all: bool) {
        let held = self.blast_held(id);
        let stays = |w: &Self, kind: Item| {
            all || !w
                .item_definition(kind)
                .is_some_and(|d| d.flags.contains("IRREMOVABLE") || d.flags.contains("NO_UNLOAD"))
        };
        if let Some((kind, _)) = held.magazine {
            if stays(self, kind) {
                if let Some(mut mag) = self.items.ammo.installed.remove(&id) {
                    mag.batch.position = Some(at);
                    self.items.insert_batch(mag.id, mag.batch);
                }
            }
        }
        let mods: Vec<_> = self.gun_mods(id).collect();
        for (part, kind) in mods {
            if !stays(self, kind) {
                continue;
            }
            let Some(list) = self.items.ammo.mods.get_mut(&id) else {
                continue;
            };
            let Some(i) = list.iter().position(|m| m.id == part) else {
                continue;
            };
            let mut removed = list.remove(i);
            if list.is_empty() {
                self.items.ammo.mods.remove(&id);
            }
            removed.batch.position = Some(at);
            self.items.insert_batch(removed.id, removed.batch);
        }
        if let Some(rounds) = held.rounds.filter(|l| stays(self, l.kind)) {
            self.items.ammo.loads.remove(&id);
            self.lay_load(at, rounds);
        }
        if let Some(liquid) = held.liquid.filter(|l| stays(self, l.kind)) {
            self.lay_load(at, liquid);
        }
        self.spill(id, at);
        self.invalidate_visibility();
    }
}
