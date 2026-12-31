//! Resolve the common BN item fields before interpreting mission-specific slots.
//! As in Item_factory::load_definition, a copy observes the parent at load time.

mod actions;
mod burn;
#[cfg(feature = "lua")]
mod callbacks;
mod definitions;
mod firestarter;
mod members;
mod processed;
mod toolmods;
pub(crate) use actions::renamed;
pub use actions::{
    AmmoBelt, ChangeScent, DelayedTransform, DeployTent, DrugUse, EffectDose, FireweaponOff,
    FireweaponOn, Instrument, RevealMap, SetTransform, SetTransformed, SkillPractice, Transform,
    Unpack, UseAction, UseActions, UseRule,
};
pub use firestarter::{after_turn, sun_power, turns, Firestarter, Fuel};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;
pub(crate) use toolmods::{FittedTool, ToolMod};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    food, injury, positive, protection::chip_resistance, ranged, string_set, weapon, ArmorProfile,
    ArmorStats, BandageStats, Catalog, CreatureSize, DurabilityStats, WeaponStats,
};
use crate::Item;
pub(super) use members::{Members, Row};

/// The placement parameters of an inactive robot, inherited together as
/// a single item action. Other users of place_monster include cloning vats.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct RobotUse {
    pub monster_id: String,
    /// Resolved from the placement item's flags, never from the action JSON.
    #[serde(skip_deserializing)]
    pub remote: bool,
    #[serde(default = "place_monster_moves")]
    pub moves: u32,
    #[serde(default)]
    pub difficulty: u16,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub is_pet: bool,
    #[serde(default)]
    pub place_randomly: bool,
}

/// The moves of a BN `place_monster_iuse` that names none.
fn place_monster_moves() -> u32 {
    100
}

/// A discrete BN magazine that accepts battery charges. Some vehicle and
/// atomic cells hold 100,000 charges, beyond the range of a stack count.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BatteryStats {
    pub capacity: u32,
    pub initial: u32,
    pub rechargeable: bool,
}

/// A time-only relic entry has no sunlight, fuel or carrier requirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct TimedCharge {
    pub interval: u64,
    pub rate: u32,
}

impl TimedCharge {
    fn read(relic: &Value) -> Result<Option<Self>> {
        let Some(scheme) = relic.get("recharge_scheme") else {
            return Ok(None);
        };
        let [entry] = scheme
            .as_array()
            .context("invalid recharge scheme")?
            .as_slice()
        else {
            return Ok(None);
        };
        if entry["type"] != "time" || entry.get("req").is_some_and(|v| v != "none") {
            return Ok(None);
        }
        let interval = food::duration(&entry["interval"])
            .filter(|n| *n > 0)
            .context("invalid mech battery recharge interval")? as u64;
        Ok(Some(Self {
            interval,
            rate: positive(entry, "rate")?,
        }))
    }
}

/// Internal capacity and the properties used when carrying liquid.
/// Flexible containers grow with their contents, rigid ones keep their outer volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ContainerStats {
    pub capacity_ml: u64,
    pub rigid: bool,
    pub watertight: bool,
    pub seals: bool,
}

impl ContainerStats {
    fn apply(&mut self, slot: &Value) -> Result<()> {
        for key in ["relative", "proportional"] {
            if let Some(value) = slot.get(key) {
                ensure!(value.is_object(), "invalid {key} object");
            }
        }
        if let Some(ml) = assigned(slot, "contains", self.capacity_ml as i64, weapon::volume_ml)? {
            self.capacity_ml = u64::try_from(ml).context("negative contains")?;
        }
        if let Some(value) = slot.get("watertight") {
            self.watertight = value.as_bool().context("invalid watertight")?;
        }
        if let Some(value) = slot.get("seals") {
            self.seals = value.as_bool().context("invalid seals")?;
        }
        Ok(())
    }
}

/// `moves` and `noise` of BN's manualnoise_actor. Both default to zero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ManualNoise {
    pub moves: u32,
    pub volume: u8,
}

impl ManualNoise {
    /// The actor after this record, which keeps, replaces or extends the
    /// inherited actions like `actions::apply`.
    fn apply(record: &Value, old: Option<Self>) -> Option<Self> {
        let own = record.get("use_action");
        let list = own.or_else(|| record["extend"].get("use_action"));
        let found = list.and_then(|value| {
            let list = value
                .as_array()
                .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
            list.iter().find(|a| a["type"] == "manualnoise")
        });
        let new = found.map(|a| Self {
            moves: u32::try_from(a["moves"].as_i64().unwrap_or(0)).unwrap_or(0),
            volume: a["noise"].as_i64().unwrap_or(0).clamp(0, 255) as u8,
        });
        match own {
            Some(_) => new,
            None => old.or(new),
        }
    }
}

/// What a resident weighs when it values a book (npc::value).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BookValue {
    pub skill: String,
    pub level: i32,
    pub required: i32,
    pub fun: i32,
}

/// Shared data for one concrete item type. Charged items specify mass per
/// charge but volume per stack, independently of the initial charge count.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ItemDefinition {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// The gettext context of `name`. Not part of the rules, so no save
    /// knows it.
    #[serde(skip)]
    pub name_context: Option<String>,
    /// The plural English form of `name`, when BN gives `str_pl` or, for the
    /// same form, `str_sp`. Without one BN adds an `s`.
    #[serde(skip)]
    pub name_plural: Option<String>,
    pub symbol: char,
    /// Trade prices in cents, resolved before post-apocalyptic fallback.
    #[serde(skip)]
    pub price: i64,
    #[serde(skip)]
    pub price_postapoc: Option<i64>,
    pub weight_mg: i64,
    pub volume_ml: i64,
    /// The largest creature that the item can hold. `record_uses` binds it,
    /// so it is not part of the older item hash.
    #[serde(skip)]
    pub(crate) creature_capacity: Option<CreatureSize>,
    pub count_by_charges: bool,
    /// Initial charges for a charged item, zero for a discrete object.
    pub default_charges: u16,
    /// BN packaging is used at creation. Existing physical objects already
    /// have their own container and do not depend on this default.
    #[serde(skip)]
    pub default_container: Option<String>,
    /// The category that the data names. The spawn rates of a world use it.
    #[serde(skip)]
    pub(crate) category: Option<String>,
    /// A factory-sealed container can preserve its saved liquid without
    /// becoming an empty, refillable vessel.
    #[serde(skip)]
    pub(crate) unseals_into: Option<String>,
    #[serde(skip)]
    pub preserves: bool,
    /// This is the opened form of a factory package, even if the lid
    /// cannot be put back on after opening.
    #[serde(skip)]
    pub(crate) opened_package: bool,
    /// Integrated tools keep a charge level independent of their mass.
    #[serde(skip)]
    pub tool_capacity: u32,
    /// A built-in battery reservoir is separate from a replaceable cell.
    #[serde(skip)]
    pub(crate) battery_powered: bool,
    /// The ammo types that a tool burns or draws. Their charges are loose
    /// things that BN can take out. Other charges belong to the tool itself.
    #[serde(skip)]
    pub(crate) tool_ammo: BTreeSet<String>,
    #[serde(skip)]
    pub tool_initial: u32,
    /// BN `rand_charges`: the ends of the intervals a new tool draws from.
    /// Fewer than two numbers is empty. Only new vehicle cargo reads it.
    #[serde(skip)]
    pub(crate) rand_charges: Vec<u32>,
    /// Costs for firestarters with a built-in reservoir, in BN moves and charges.
    #[serde(skip)]
    pub firestarter_moves: Option<u32>,
    #[serde(skip)]
    pub charges_per_use: u32,
    /// Turns that an active tool runs on one charge. Zero burns no charges.
    #[serde(skip)]
    pub(crate) turns_per_charge: u32,
    /// Power that a running tool draws, in mW.
    #[serde(skip)]
    pub(crate) power_draw: u32,
    /// The type that a tool becomes when its power is gone.
    #[serde(skip)]
    pub(crate) revert_to: Option<String>,
    /// What BN says when the tool goes out on its own.
    #[serde(skip)]
    pub revert_message: Option<String>,
    /// BN hearing_protection and adv_hearing_protection, in dB.
    #[serde(skip)]
    pub(crate) hearing: Option<(u8, u8)>,
    /// An effect of a running tool that only its data names.
    #[serde(skip)]
    pub(crate) unknown_effect: Option<crate::ToolEffect>,
    /// Whether `unknown_effect` came solely from `ACTIVE` relic `passive_effects`.
    #[serde(skip)]
    pub(crate) active_relic: bool,
    #[serde(skip)]
    pub(crate) shear_quality: u16,
    /// Bound separately so existing item and trap fingerprints remain stable.
    #[serde(skip)]
    pub trap_tool: Option<super::TrapTool>,
    /// Validate this action only when enabling the new robot item rules.
    #[serde(skip)]
    pub(crate) robot_use: Option<Box<Result<RobotUse, String>>>,
    #[serde(skip)]
    pub(crate) use_actions: BTreeSet<String>,
    /// An armed canister: it gives off a field until its countdown ends.
    #[serde(skip)]
    pub(crate) canister: bool,
    /// BN `emits` IDs emitted each second while active.
    #[serde(skip)]
    pub(crate) emits: Vec<String>,
    /// BN `countdown_interval` in turns (seconds).
    #[serde(skip)]
    pub(crate) countdown_interval: u32,
    /// BN `countdown_action.target` transform target when the countdown ends.
    #[serde(skip)]
    pub(crate) countdown_target: Option<String>,
    /// BN `drop_action` explosion (e.g. `aerial_bomb_armed`).
    #[serde(skip)]
    pub(crate) drop_explosion: Option<crate::ExplosionStats>,
    /// Every action of this item. World rules bind only what they use.
    #[serde(skip)]
    pub uses: UseActions,
    /// Bound by the treatment rules, outside the legacy item checksum.
    #[serde(skip)]
    pub splint: Option<super::Splint>,
    /// The `manualnoise` actor, for tools of furniture.
    #[serde(skip)]
    pub(crate) manual_noise: Option<ManualNoise>,
    /// The `unfold_vehicle` action.
    #[serde(skip)]
    pub(crate) unfold: Option<crate::vehicles::UnfoldVehicle>,
    /// The variables that BN copies into every new item of this type. An
    /// item with these values has no state of its own.
    #[serde(skip)]
    pub(crate) item_vars: BTreeMap<String, String>,
    #[serde(skip)]
    pub(crate) petfood: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) tool_cells: BTreeSet<String>,
    /// BN `magazine_default` of a battery tool: the first cell it lists.
    #[serde(skip)]
    pub(crate) default_cell: Option<String>,
    /// The welding tanks that a tool takes. Only from the wave of metal
    /// cutting on do they power it.
    #[serde(skip)]
    pub(crate) gas_cells: BTreeSet<String>,
    /// The type has no volume of its own. BN reads that of a fitted part
    /// before it raises it to 1 ml.
    #[serde(skip)]
    pub(crate) no_volume: bool,
    /// `tool_cells` with the magazines that are like them.
    #[serde(skip)]
    pub(crate) own_cells: BTreeSet<String>,
    /// The magazine that this one can replace.
    #[serde(skip)]
    pub(crate) reloads_like: Option<String>,
    /// Present for a TOOLMOD.
    #[serde(skip)]
    pub(crate) tool_mod: Option<Box<ToolMod>>,
    /// Number of charges represented by volume_ml, one for discrete objects.
    pub stack_size: u32,
    /// Space provided while worn, independent of the armor's own volume.
    #[serde(skip)]
    pub storage_ml: u64,
    /// The same without the pockets of `armor_data`, which the fingerprints of
    /// older saves do not know.
    #[serde(rename = "storage_ml")]
    pub(crate) clothes_storage_ml: u64,
    /// BN `weight_capacity_bonus` on worn armor/belts, kept out of older item fingerprints.
    #[serde(skip)]
    pub weight_capacity_bonus_mg: u64,
    /// `rigid: false` in BN: the item grows by the volume of its contents,
    /// with or without a container slot.
    #[serde(skip)]
    pub(crate) flexible: bool,
    /// The part of a magazine that sits inside this item and adds no volume.
    #[serde(skip)]
    pub(crate) magazine_well_ml: u64,
    #[serde(skip)]
    pub(crate) pet_armor: Option<Box<super::protection::PetArmor>>,
    /// The item's own container slot, distinct from its default packaging.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<ContainerStats>,
    /// Stored power is independent of the number of physical cells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<BatteryStats>,
    /// Bound in the native companion rules, outside older item fingerprints.
    #[serde(skip)]
    pub(crate) self_charge: Option<TimedCharge>,
    /// Present only for the concrete weapons supported by this catalog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub durability: Option<DurabilityStats>,
    #[serde(skip)]
    pub(crate) gun_durability: Option<DurabilityStats>,
    /// `damage_states` of BN start at 0: nothing improves a whole item.
    #[serde(skip)]
    pub(crate) unimprovable: bool,
    #[serde(skip)]
    pub(crate) max_damage: u32,
    /// The item has BN faults that it can get.
    #[serde(skip)]
    pub(crate) faults: BTreeSet<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub liquid: bool,
    /// An inherited fd_milk spill turns a pour into a field on ordinary ground.
    #[serde(skip)]
    pub(crate) spills_milk: bool,
    /// The field of `spill_field`, for liquid that falls on the ground.
    #[serde(skip)]
    pub(crate) spill_field: Option<crate::FieldKind>,
    /// Kept out of the original item hash. Typed combat saves track it explicitly.
    #[serde(skip)]
    pub conductive: bool,
    /// Raw material ids used to choose a compatible repair actor and part.
    #[serde(skip)]
    pub materials: BTreeSet<String>,
    #[serde(skip)]
    pub seed: Option<super::Seed>,
    /// BN reads `seed_data` for items of every type. Outside food the slot
    /// only makes a plant of an imported world, and nobody can sow it.
    #[serde(skip)]
    pub(crate) ammo_seed: Option<super::Seed>,
    /// How many armor plates this carrier holds (`provided_slots`).
    #[serde(skip)]
    pub(crate) plate_slots: u8,
    /// Not clothing by its type, but BN gives it `armor_data`: a canteen, a
    /// rope, a bow.
    #[serde(skip)]
    pub(crate) worn_supply: bool,
    #[serde(skip)]
    pub warmth: i16,
    #[serde(skip)]
    pub melee_attacks: BTreeMap<String, super::MeleeAttack>,
    #[serde(skip)]
    pub(crate) profiled_weapon: Option<(WeaponStats, DurabilityStats)>,
    /// BN finalizes unlisted item volumes after inheritance. Earlier campaigns
    /// intentionally tested weapon eligibility before that finalization.
    #[serde(skip)]
    pub(crate) fist_weapon: Option<(WeaponStats, DurabilityStats)>,
    /// Resolved material modifiers are hashed only for new climate campaigns.
    #[serde(skip)]
    pub(crate) wind_resist: u8,
    #[serde(skip)]
    pub(crate) wet_loss: u8,
    pub bashing: i32,
    pub cutting: i32,
    pub to_hit: i32,
    pub flags: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) flag_bits: super::flags::ItemFlags,
    /// Precomputed from catalog uses so `left_running` is O(1).
    #[serde(skip)]
    pub(crate) can_be_left_running: bool,
    pub techniques: BTreeSet<String>,
    #[serde(skip)]
    pub weapon_categories: BTreeSet<String>,
    #[serde(skip)]
    pub mutagen: Option<super::Mutagen>,
    #[serde(skip)]
    pub injection: Option<super::Injection>,
    #[serde(skip)]
    pub(crate) smart_shot: Option<SmartShot>,
    /// Resolved by the separate disease rules, outside legacy item fingerprints.
    #[serde(skip)]
    pub(crate) medicine: Option<(super::Medicine, super::FoodStats)>,
    #[serde(skip)]
    pub(crate) fungicide: Option<(super::FoodStats, i32)>,
    #[serde(skip)]
    pub(crate) soft: bool,
    /// BN allows reinforcement only for an eligible material and negative minimum damage.
    #[serde(skip)]
    pub(crate) reinforceable: bool,
    /// The best chip resistance of the materials, for a broken weapon's parts.
    #[serde(skip)]
    pub(crate) chip_resistance: u32,
    /// Counted by charges, but BN still wears and repairs each stack.
    #[serde(skip)]
    pub(crate) stackable: bool,
    /// Bound for the price a resident pays, outside every item fingerprint.
    #[serde(skip)]
    pub book: Option<BookValue>,
    /// Martial manuals occur in both legacy BOOK and modern book_data records.
    #[serde(skip)]
    pub martial_art: Option<String>,
    #[serde(skip)]
    pub study_minutes: Option<u16>,
    #[serde(skip)]
    pub teaches_spells: Vec<String>,
    /// These fields use a separate fingerprint for campaigns with surgery.
    #[serde(skip)]
    pub cbm_difficulty: Option<u8>,
    #[serde(skip)]
    pub cbm_id: Option<String>,
    #[serde(skip)]
    pub cbm_upgrade: bool,
    #[serde(skip)]
    pub fuel_j: u32,
    /// What a millstone or a smoking rack makes of the item.
    #[serde(skip)]
    pub(crate) processed: Option<Box<processed::Processed>>,
}

impl ItemDefinition {
    pub(crate) fn sync_flag_bits(&mut self) {
        self.flag_bits = super::flags::ItemFlags::from_names(&self.flags);
    }

    #[inline]
    pub(crate) fn has_flag(&self, flag: &str) -> bool {
        match super::flags::ItemFlags::bit(flag) {
            0 => self.flags.contains(flag),
            mask => self.flag_bits.has(mask),
        }
    }

    /// BN accepts armor with usable storage, including clothes that
    /// the survivor equipment screen cannot fit on a body part.
    pub(crate) fn can_equip_pet_bag(&self) -> bool {
        self.storage_ml > 0
            && (matches!(self.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                || self.flag_bits.has(super::flags::ItemFlags::IS_ARMOR))
    }

    /// WBLOCK techniques work when wielded. The fallback bonus requires
    /// wearing a BLOCK_WHILE_WORN item instead.
    pub fn block_bonus(&self, worn: bool) -> u8 {
        if self.techniques.contains("WBLOCK_3") {
            8
        } else if self.techniques.contains("WBLOCK_2") {
            6
        } else if self.techniques.contains("WBLOCK_1") {
            4
        } else if worn
            && self
                .flag_bits
                .has(super::flags::ItemFlags::BLOCK_WHILE_WORN)
        {
            2
        } else {
            0
        }
    }

    /// Mass of the specified number of charges or discrete items in milligrams.
    pub fn weight_for(&self, count: u16) -> u64 {
        use super::flags::ItemFlags;
        if self.flag_bits.has(ItemFlags::NO_DROP) {
            return 0;
        }
        let mut mg = self.weight_mg.max(0) as u64;
        if self.flag_bits.has(ItemFlags::REDUCED_WEIGHT) {
            mg = (u128::from(mg) * 3 / 4) as u64;
        }
        mg.saturating_mul(u64::from(count))
    }

    /// Whole charges that fit in one vessel. Divide once for the whole
    /// stack, since rounding a single serving up can lose the last one.
    pub fn charges_per_volume(&self, capacity_ml: u64) -> u16 {
        let limit =
            u128::from(capacity_ml) * u128::from(self.stack_size) / (self.volume_ml as u128).max(1);
        u16::try_from(limit).unwrap_or(u16::MAX)
    }

    /// item::volume rounds up once for the entire pack, after multiplying by
    /// the remaining charges. Six bandages therefore take 167 ml, not 168.
    pub fn volume_for(&self, count: u16) -> u64 {
        let numerator = (self.volume_ml.max(0) as u128) * u128::from(count);
        let ml = numerator.div_ceil(u128::from(self.stack_size.max(1)));
        u64::try_from(ml).unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Default)]
pub(super) struct ItemCatalog {
    /// Bound by `Catalog::burn_hash`, outside the item checksums.
    pub(super) burns: burn::Burns,
    /// Members that could not be read, for [`Catalog::tolerated_rows`].
    pub(super) tolerated: Vec<String>,
    pub(super) rotting_materials: BTreeSet<String>,
    /// The `vitamin` records and the option NO_VITAMINS.
    pub(super) vitamins: BTreeMap<String, super::vitamins::VitaminKind>,
    pub(super) no_vitamins: bool,
    /// All materials, for the durability of bodies under a blast.
    pub(super) materials: BTreeMap<String, super::protection::Material>,
    pub(super) blast: BTreeMap<Item, ranged::BlastTraits>,
    pub(super) food: BTreeMap<Item, super::FoodStats>,
    pub(super) food_details: BTreeMap<Item, super::FoodDetails>,
    pub(super) ranged: ranged::Items,
    pub(super) kinds: BTreeMap<String, Item>,
    definitions: definitions::Definitions,
    /// Sparse index for the fast path between global charging ticks.
    timed_cells: Vec<(Item, u64)>,
    /// `relic_data.passive_effects`, those of the parents first, and whether
    /// the type is the powered form of a tool, which has `revert_to`.
    pub(super) passives: BTreeMap<Item, (Vec<Value>, bool)>,
    /// `relic_data.recharge_scheme`, unread.
    pub(super) recharges: BTreeMap<Item, Vec<Value>>,
    #[cfg(feature = "lua")]
    callback_stick: Option<Box<ItemDefinition>>,
    pub(super) weapons: BTreeMap<Item, WeaponStats>,
    pub(super) armor: BTreeMap<Item, ArmorStats>,
    pub(super) garments: BTreeMap<Item, ArmorStats>,
    pub(super) radiation_suits: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    pub(super) masks: BTreeMap<Item, (ArmorStats, ArmorProfile, u16)>,
    // Helmet respirators use the new campaign rules and their own fingerprint.
    filter_hoods: BTreeMap<Item, (ArmorStats, ArmorProfile, u16)>,
    pub(super) profiles: BTreeMap<Item, ArmorProfile>,
    pub(super) split: BTreeMap<Item, super::SplitArmor>,
    pub(super) powered: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    extremities: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    compatible_extremities: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    blockers: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    sense_gear: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    /// What no table above can wear. A campaign asks
    /// [`crate::World::armor_stats`], which knows its rule wave.
    plain: BTreeMap<Item, (ArmorStats, ArmorProfile)>,
    pub(super) blades: BTreeMap<Item, (WeaponStats, DurabilityStats)>,
    pub(super) bandage: Option<BandageStats>,
    pub(super) battery_capacity: Option<u16>,
}

impl Catalog {
    /// Every item that protects the hearing, by id.
    pub(crate) fn hearing_gear(&self) -> BTreeMap<&str, (u8, u8)> {
        let kinds = self.items.kinds.iter();
        kinds
            .filter_map(|(id, &item)| {
                let hearing = self.definition_for_item(item)?.hearing?;
                Some((id.as_str(), hearing))
            })
            .collect()
    }

    pub(crate) fn sense_gear(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.sense_gear.get(&item).copied()
    }

    pub(crate) fn plain_gear(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.plain.get(&item).copied()
    }

    pub(crate) fn filter_hood(&self, item: Item) -> Option<(ArmorStats, ArmorProfile, u16)> {
        self.items.filter_hoods.get(&item).copied()
    }

    /// Return only items that can specify a side when importing a BN save.
    pub(crate) fn shield_gear(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.blocking_armor(item)
            .filter(|(stats, _)| stats.is_shield())
    }

    /// Shields and paired arm guards, including campaign-only types. Older games
    /// consult their original armor catalog without adding these slots.
    pub fn blocking_armor(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        // The two original wooden shields already occupy regular armor slots.
        self.items.blockers.get(&item).copied().or_else(|| {
            let stats = self.armor_stats(item).filter(|a| a.is_shield())?;
            Some((stats, self.armor_profile(item)?))
        })
    }

    pub(crate) fn extremity_gear(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.extremities.get(&item).copied()
    }

    pub(crate) fn compatible_extremity_gear(
        &self,
        item: Item,
    ) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.compatible_extremities.get(&item).copied()
    }

    /// Load standalone physical spellbooks after the optional spell catalog.
    /// Keep the base catalog keys stable. Never import unrelated mod items.
    pub fn load_spellbooks(&mut self, path: &Path) -> Result<usize> {
        let rows: Vec<Value> = serde_json::from_str(&super::read_data_file(path)?)?;
        let mut sources = Sources::default();
        for (index, row) in rows.into_iter().enumerate() {
            if self.arcana_enabled() && row.get("abstract").is_some() && row["type"] == "GENERIC" {
                sources.add(row, path, index)?;
                continue;
            }
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            let action = &row["use_action"];
            if row["type"] != "GENERIC"
                || (!self.arcana_enabled() && row.get("copy-from").is_some())
                || (self.arcana_enabled() && self.item_kind(id).is_some())
                || id.starts_with("DEBUG_")
                || action["type"] != "learn_spell"
                || !action["spells"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|spell| self.spell(spell).is_some_and(crate::Spell::supported))
            {
                continue;
            }
            ensure!(self.item_kind(id).is_none(), "duplicate spellbook {id}");
            sources.add(row, path, index)?;
        }
        self.append_magic_items(sources, self.arcana_enabled())
    }

    pub(super) fn load_conjurations(&mut self, path: &Path, ids: &BTreeSet<String>) -> Result<()> {
        let rows: Vec<Value> = serde_json::from_str(&super::read_data_file(path)?)?;
        let mut sources = Sources::default();
        for (index, row) in rows.into_iter().enumerate() {
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            if !ids.contains(id)
                || self.item_kind(id).is_some()
                || row.get("copy-from").is_some()
                || !(matches!(row["type"].as_str(), Some("GENERIC" | "ARMOR" | "TOOL"))
                    || (row["type"] == "AMMO" && id == "crystallized_mana"))
            {
                continue;
            }
            sources.add(row, path, index)?;
        }
        self.append_magic_items(sources, true)?;
        Ok(())
    }

    pub(super) fn append_magic_items(
        &mut self,
        sources: Sources,
        equipment: bool,
    ) -> Result<usize> {
        let mut extra = sources.resolve(&mut injury::Sources::default())?;
        let count = extra.definitions.len();
        let start = u32::try_from(self.items.kinds.len()).context("too many items")?;
        start
            .checked_add(u32::try_from(count)?)
            .context("spellbook key overflow")?;
        let mut passives = BTreeMap::new();
        for (i, (old, def)) in extra.definitions.into_entries().enumerate() {
            let key = Item::Dynamic(start + i as u32);
            if let Some(entries) = extra.recharges.remove(&old) {
                self.recharges.insert(key, super::recharge::read(&entries));
            }
            if let Some(effects) = extra.passives.remove(&old) {
                passives.insert(key, effects);
            }
            // Legacy standalone books were registered as generic items only.
            if equipment {
                if let Some(piece) = extra.plain.remove(&old) {
                    self.items.plain.insert(key, piece);
                }
                if let Some(piece) = extra.sense_gear.remove(&old) {
                    self.items.sense_gear.insert(key, piece);
                }
                if let Some(piece) = extra.blockers.remove(&old) {
                    self.items.blockers.insert(key, piece);
                }
                if let Some(piece) = extra.extremities.remove(&old) {
                    self.items.extremities.insert(key, piece);
                }
                if let Some(piece) = extra.compatible_extremities.remove(&old) {
                    self.items.compatible_extremities.insert(key, piece);
                }
                if let Some(stats) = extra.weapons.remove(&old) {
                    self.items.weapons.insert(key, stats);
                }
                if let Some(stats) = extra.blades.remove(&old) {
                    self.items.blades.insert(key, stats);
                }
                if let Some(stats) = extra.armor.remove(&old) {
                    self.items.armor.insert(key, stats);
                }
                if let Some(stats) = extra.garments.remove(&old) {
                    self.items.garments.insert(key, stats);
                }
                if let Some(suit) = extra.radiation_suits.remove(&old) {
                    self.items.radiation_suits.insert(key, suit);
                }
                if let Some(profile) = extra.profiles.remove(&old) {
                    self.items.profiles.insert(key, profile);
                }
                if let Some(split) = extra.split.remove(&old) {
                    self.items.split.insert(key, split);
                }
            }
            if self.items.kinds.insert(def.id.clone(), key).is_none() {
                self.late.items.insert(def.id.clone());
            }
            self.items.definitions.insert(key, def);
        }
        // The named enchantments of these files are not loaded. An effect that
        // names one is listed by that name in the item information.
        self.relics
            .extend(super::enchantments::resolve(&passives, &Default::default()));
        Ok(count)
    }

    /// Abstract templates are not spawnable and are excluded from this count.
    pub fn item_count(&self) -> usize {
        self.items.kinds.len()
    }

    /// Concrete BN ids in lexical order, including the built-in mission types.
    pub fn item_ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.items.kinds.keys().map(String::as_str)
    }

    /// Concrete items with their keys, in the order of their BN ids.
    pub(crate) fn item_entries(&self) -> impl Iterator<Item = (Item, &ItemDefinition)> {
        let kinds = self.items.kinds.values();
        kinds.filter_map(|&item| Some((item, self.definition_for_item(item)?)))
    }

    /// Concrete item definitions, sorted by their BN ids.
    pub fn item_definitions(&self) -> impl Iterator<Item = &ItemDefinition> {
        self.item_entries().map(|(_, def)| def)
    }

    /// The compact key is local to this catalog. Use the BN id for persistence.
    pub fn item_kind(&self, id: &str) -> Option<Item> {
        self.items.kinds.get(id).copied()
    }

    /// Built-in objectives retain their ids when loading terrain-only fixtures.
    pub fn item_id(&self, item: Item) -> &str {
        match item.builtin_id() {
            Some(id) => id,
            None => self
                .definition_for_item(item)
                .map_or("<unknown>", |d| &d.id),
        }
    }

    pub(crate) fn timed_cells(&self) -> &[(Item, u64)] {
        &self.items.timed_cells
    }

    pub fn item_definition(&self, id: &str) -> Option<&ItemDefinition> {
        self.definition_for_item(self.item_kind(id)?)
    }

    pub fn definition_for_item(&self, item: Item) -> Option<&ItemDefinition> {
        self.items.definitions.get(item)
    }

    /// The seed slot of an item under a plant, whatever type the item has.
    pub(crate) fn planted_seed(&self, id: &str) -> Option<(&ItemDefinition, &super::Seed)> {
        let def = self.item_definition(id)?;
        Some((def, def.seed.as_ref().or(def.ammo_seed.as_ref())?))
    }
}

/// Where an item was defined. Only an error spells it out.
#[derive(Clone)]
struct Location {
    file: Arc<Path>,
    index: usize,
}

impl Default for Location {
    fn default() -> Self {
        Self {
            file: Path::new("").into(),
            index: 0,
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} entry {}", self.file.display(), self.index)
    }
}

/// Only unresolved references need their original JSON during deferred loading.
struct Source {
    id: String,
    obsolete: bool,
    template: bool,
    parent: Option<String>,
    record: Value,
    location: Location,
}

#[derive(Clone, Default)]
struct Loaded {
    food: food::Slot,
    ranged: ranged::Slot,
    definition: ItemDefinition,
    has_weight: bool,
    has_volume: bool,
    // Only a duplicate obsolete record can have different live placement
    // flags. A mod inheriting that record can still extend or delete them.
    placement_flags: Option<BTreeSet<String>>,
    // A parent can set rigid before a child introduces the container slot.
    rigid: Option<bool>,
    // Omitted ammo_type inherits the parent, an explicit list replaces it.
    battery_ammo: Option<bool>,
    relic: Arc<Value>,
    passives: Arc<Vec<Value>>,
    recharges: Arc<Vec<Value>>,
    powered: bool,
    materials: BTreeSet<String>,
    max_damage: Option<u32>,
    min_damage: Option<i32>,
    // Armor, medicine and magazine fields resolved before final validation.
    slot: Arc<Value>,
    location: Location,
}

#[derive(Default)]
pub(super) struct Sources {
    pub(super) overlay: bool,
    pub(super) ranged: ranged::Rules,
    pub(super) materials: weapon::Materials,
    /// Query-only food values: materials, vitamins and tastes.
    pub(super) nutrition: food::Nutrition,
    pub(super) burns: burn::Sources,
    /// Materials that an earlier catalog resolved, for records added later.
    pub(super) known_materials: BTreeMap<String, super::protection::Material>,
    concrete: BTreeMap<String, Box<Loaded>>,
    templates: BTreeMap<String, Box<Loaded>>,
    deferred: Vec<Source>,
    file: Option<Arc<Path>>,
    tolerated: Vec<String>,
}

fn money(value: &Value) -> Option<i64> {
    if let Some(n) = value.as_i64() {
        return Some(n);
    }
    let mut input = value.as_str()?.trim();
    if input.is_empty() {
        return None;
    }
    let mut cents = 0_i64;
    while !input.is_empty() {
        let split = input.find(|c: char| c.is_ascii_alphabetic())?;
        let n = input[..split].trim_end().parse::<i64>().ok()?;
        let (factor, tail) = [("cent", 1), ("USD", 100), ("kUSD", 100_000)]
            .into_iter()
            .find_map(|(unit, v)| input[split..].strip_prefix(unit).map(|tail| (v, tail)))?;
        cents = cents.checked_add(n.checked_mul(factor)?)?;
        input = tail.trim_start();
    }
    Some(cents)
}

fn identifier(value: &Value) -> Result<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(str::to_owned)
        .context("invalid item id")
}

fn builtin(id: &str) -> Option<Item> {
    Item::ALL
        .into_iter()
        .find(|item| item.builtin_id() == Some(id))
}

impl Sources {
    /// A second batch of records that uses materials of the first one.
    pub(super) fn knowing(materials: BTreeMap<String, super::protection::Material>) -> Self {
        Self {
            known_materials: materials,
            ..Self::default()
        }
    }

    pub(super) fn add(&mut self, record: Value, file: &Path, index: usize) -> Result<()> {
        let (id, template) = match (record.get("id"), record.get("abstract")) {
            (Some(id), None) => (identifier(id)?, false),
            (None, Some(id)) => (identifier(id)?, true),
            _ => bail!("expected exactly one item id or abstract"),
        };
        let parent = record
            .get("copy-from")
            .map(identifier)
            .transpose()
            .with_context(|| format!("{id} copy-from"))?;
        let path = self.file(file);
        self.load(Source {
            id,
            obsolete: !self.overlay && file.parent().is_some_and(|p| p.ends_with("obsoletion")),
            template,
            parent,
            record,
            location: Location { file: path, index },
        })
    }

    /// Records of one file follow each other and share its path.
    fn file(&mut self, path: &Path) -> Arc<Path> {
        match &self.file {
            Some(file) if file.as_os_str() == path.as_os_str() => Arc::clone(file),
            _ => Arc::clone(self.file.insert(path.into())),
        }
    }

    fn load(&mut self, source: Source) -> Result<()> {
        let mut loaded = if let Some(parent) = &source.parent {
            let Some(base) = self
                .concrete
                .get(parent)
                .or_else(|| self.templates.get(parent))
            else {
                self.deferred.push(source);
                return Ok(());
            };
            base.clone()
        } else {
            Box::default()
        };
        let Source {
            id,
            obsolete,
            template,
            record,
            location,
            ..
        } = source;
        let kind = record["type"].as_str().context("missing item type")?;
        // The seven fixed mission items have a stricter input contract than
        // BN's general-purpose registry, in which later loads can replace an id.
        if !self.overlay && !template && builtin(&id).is_some() && self.concrete.contains_key(&id) {
            bail!("{location}: duplicate {kind} {id}");
        }
        loaded
            .apply(Members::new(&record), &id, kind, &mut self.tolerated)
            .with_context(|| format!("{location}: {kind} {id}"))?;
        // BN uses the live robot action even when an older entry in
        // obsoletion repeats its id without ALLOWS_REMOTE_USE. Preserve
        // legacy item fields and their checksums for earlier campaigns.
        if obsolete && !template {
            let live = self.concrete.get(&id);
            if let Some(live) = live {
                loaded.definition.uses = live.definition.uses.clone();
            }
            if let Some(live) = live.filter(|it| it.definition.robot_use.is_some()) {
                loaded.definition.robot_use = live.definition.robot_use.clone();
                loaded.placement_flags = Some(live.placement_flags().clone());
            }
        }
        if loaded.definition.robot_use.is_some() {
            let remote = loaded.placement_flags().contains("ALLOWS_REMOTE_USE");
            if let Some(Ok(action)) = loaded.definition.robot_use.as_deref_mut() {
                action.remote = remote;
            }
        }
        loaded.location = location;
        if template {
            self.templates.insert(id, loaded);
        } else {
            self.concrete.insert(id, loaded);
        }
        Ok(())
    }

    pub(super) fn resolve(mut self, injuries: &mut injury::Sources) -> Result<ItemCatalog> {
        // Match DynamicDataLoader::load_deferred's FIFO passes. An intervening
        // redefinition can change what a child will inherit on the next pass.
        while !self.deferred.is_empty() {
            let pending = std::mem::take(&mut self.deferred);
            let count = pending.len();
            for source in pending {
                self.load(source)?;
            }
            if self.deferred.len() == count {
                let unresolved: BTreeMap<_, _> = self.deferred.iter().map(|s| (&s.id, s)).collect();
                for source in &self.deferred {
                    let parent = source.parent.as_ref().expect("deferred item has a parent");
                    ensure!(
                        unresolved.contains_key(parent),
                        "{}: {} missing item parent {parent}",
                        source.location,
                        source.id
                    );
                }
                // A dependent can appear before the loop. Report the repeated
                // parent rather than implicating the first waiting child.
                let mut visited = BTreeSet::new();
                let mut source = &self.deferred[0];
                while visited.insert(&source.id) {
                    source =
                        unresolved[source.parent.as_ref().expect("deferred item has a parent")];
                }
                bail!(
                    "{}: item inheritance cycle involving {}",
                    source.location,
                    source.id
                );
            }
        }
        let mut catalog = ItemCatalog {
            tolerated: std::mem::take(&mut self.tolerated),
            ..ItemCatalog::default()
        };
        let mut materials = self.materials.resolve()?;
        materials.extend(std::mem::take(&mut self.known_materials));
        catalog.materials = materials.clone();
        catalog.burns = self.burns.resolve();
        catalog.rotting_materials = materials
            .iter()
            .filter(|(_, mat)| mat.rotting)
            .map(|(id, _)| id.clone())
            .collect();
        self.nutrition.resolve();
        catalog.vitamins = self.nutrition.kinds.clone();
        catalog.no_vitamins = self.nutrition.no_vitamins;
        let opened = self
            .concrete
            .values()
            .filter_map(|source| source.definition.unseals_into.clone())
            .collect::<BTreeSet<_>>();
        let mut next = 0_u32;
        for (id, mut loaded) in self.concrete {
            loaded.definition.opened_package = opened.contains(&id);
            loaded.definition.flexible = loaded.rigid == Some(false);
            let item = if let Some(item) = builtin(&id) {
                item
            } else {
                let key = Item::Dynamic(next);
                next = next.checked_add(1).context("too many item definitions")?;
                key
            };
            loaded.definition.max_damage = loaded.max_damage.unwrap_or(4);
            loaded.definition.finish_attacks()?;
            loaded.definition.sync_flag_bits();
            catalog
                .read_stats(item, &mut loaded, injuries)
                .with_context(|| format!("{}: {id}", loaded.location))?;
            ensure!(
                !loaded.has_volume
                    || loaded.definition.volume_ml > 0
                    || !loaded
                        .definition
                        .flag_bits
                        .has(super::flags::ItemFlags::DIGITAL),
                "{}: {id} digital item volume must be at least 1 ml",
                loaded.location
            );
            catalog
                .ranged
                .insert(
                    item,
                    &loaded.definition,
                    &loaded.slot,
                    loaded.ranged,
                    &self.ranged,
                )
                .with_context(|| format!("{}: {id}", loaded.location))?;
            let def = &mut loaded.definition;
            def.conductive = def.flag_bits.has(super::flags::ItemFlags::CONDUCTIVE)
                || (!def.flag_bits.has(super::flags::ItemFlags::NONCONDUCTIVE)
                    && loaded
                        .materials
                        .iter()
                        .filter_map(|id| materials.get(id))
                        .any(|mat| mat.conductive));
            def.unimprovable = loaded.min_damage == Some(0);
            def.reinforceable = loaded.min_damage.unwrap_or(-1) < 0
                && loaded
                    .materials
                    .iter()
                    .any(|m| materials.get(m).is_some_and(|x| x.reinforces));
            def.chip_resistance = chip_resistance(
                &loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied())
                    .collect::<Vec<_>>(),
                true,
            );
            if loaded.slot["use_action"] == "FUNGICIDE" && def.kind == "COMESTIBLE" {
                def.fungicide = loaded
                    .food
                    .serving(def)
                    .map(|stats| (stats, loaded.food.fun));
            }
            if loaded.slot["use_action"] == "PURIFY_SMART" {
                def.smart_shot = loaded.food.smart_shot();
            }
            if def.flags.contains("IS_PET_ARMOR") {
                let cloth = loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied());
                def.pet_armor = Some(Box::new(
                    super::protection::PetArmor::read(&loaded.slot, cloth, def.max_damage)
                        .with_context(|| format!("{}: {id}", loaded.location))?,
                ));
            }
            let mask = if matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
                ArmorStats::respirator(&loaded.slot)?
            } else {
                None
            };
            let hood = mask.filter(|m| m.covers(crate::BodyPart::Head));
            let mask = mask.filter(|_| hood.is_none());
            let armor = catalog
                .armor
                .get(&item)
                .or_else(|| catalog.garments.get(&item))
                .or(mask.as_ref());
            let suit = if armor.is_none() && matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
                ArmorStats::radiation_suit(def, &loaded.slot)?
            } else {
                None
            };
            let armor = armor.or(suit.as_ref());
            if matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
                let cloth: Vec<_> = loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied())
                    .collect();
                def.wind_resist = cloth
                    .iter()
                    .filter_map(|m| m.wind_resist)
                    .max()
                    .unwrap_or(99);
                def.wet_loss = cloth
                    .iter()
                    .map(|m| m.wet_loss.unwrap_or(20))
                    .max()
                    .unwrap_or(0);
                if let Some(stats) = hood {
                    let profile = ArmorProfile::read(
                        stats,
                        def,
                        &loaded.slot,
                        &cloth,
                        loaded.max_damage.unwrap_or(4),
                    )?;
                    let filter = serde_json::from_value(
                        loaded.slot["environmental_protection_with_filter"].clone(),
                    )?;
                    catalog.filter_hoods.insert(item, (stats, profile, filter));
                }
                let split = super::SplitArmor::read(
                    def,
                    &loaded.slot,
                    &cloth,
                    loaded.max_damage.unwrap_or(4),
                )
                .with_context(|| format!("{}: {id}", loaded.location))?;
                if let Some(split) = split {
                    catalog.split.insert(item, split);
                }
                if let Some(stats) = ArmorStats::powered(def, &loaded.slot)
                    .with_context(|| format!("{}: {id}", loaded.location))?
                {
                    let max = loaded.max_damage.unwrap_or(4);
                    if let Ok(profile) = ArmorProfile::read(stats, def, &loaded.slot, &cloth, max) {
                        catalog.powered.insert(item, (stats, profile));
                    }
                }
                if armor.is_none() {
                    if let Some(stats) = ArmorStats::blocking_armor(def, &loaded.slot) {
                        if let Ok(profile) = ArmorProfile::read(
                            stats,
                            def,
                            &loaded.slot,
                            &cloth,
                            loaded.max_damage.unwrap_or(4),
                        ) {
                            catalog.blockers.insert(item, (stats, profile));
                        }
                    } else if let Some(stats) = ArmorStats::extremity(def, &loaded.slot) {
                        if let Ok(profile) = ArmorProfile::read(
                            stats,
                            def,
                            &loaded.slot,
                            &cloth,
                            loaded.max_damage.unwrap_or(4),
                        ) {
                            catalog.extremities.insert(item, (stats, profile));
                        }
                    } else if let Some(stats) = ArmorStats::compatible_extremity(def, &loaded.slot)
                    {
                        if let Ok(profile) = ArmorProfile::read(
                            stats,
                            def,
                            &loaded.slot,
                            &cloth,
                            loaded.max_damage.unwrap_or(4),
                        ) {
                            catalog
                                .compatible_extremities
                                .insert(item, (stats, profile));
                        }
                    }
                }
                if armor.is_none()
                    && !catalog.filter_hoods.contains_key(&item)
                    && !catalog.split.contains_key(&item)
                {
                    if let Some(stats) = ArmorStats::plain(def, &loaded.slot)
                        .with_context(|| format!("{}: {id}", loaded.location))?
                    {
                        let max = loaded.max_damage.unwrap_or(4);
                        if let Ok(profile) =
                            ArmorProfile::read(stats, def, &loaded.slot, &cloth, max)
                        {
                            catalog.plain.insert(item, (stats, profile));
                        }
                    }
                }
                let taken = armor.is_some()
                    || catalog.blockers.contains_key(&item)
                    || catalog.extremities.contains_key(&item);
                if let Some(stats) = ArmorStats::sense_gear(def, &loaded.slot).filter(|_| !taken) {
                    let max = loaded.max_damage.unwrap_or(4);
                    if let Ok(profile) = ArmorProfile::read(stats, def, &loaded.slot, &cloth, max) {
                        catalog.sense_gear.insert(item, (stats, profile));
                    }
                }
            }
            if let Some(slot) = loaded.slot.get("armor_data").filter(|_| def.worn_supply) {
                let cloth: Vec<_> = loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied())
                    .collect();
                let max = loaded.max_damage.unwrap_or(4);
                let powered = ArmorStats::powered(def, slot)?;
                let table = if powered.is_some() {
                    &mut catalog.powered
                } else {
                    &mut catalog.plain
                };
                let stats = match powered {
                    Some(stats) => Some(stats),
                    None => ArmorStats::plain(def, slot)?,
                };
                if let Some(stats) = stats {
                    let profile = ArmorProfile::read(stats, def, slot, &cloth, max)
                        .with_context(|| format!("{}: {id}", loaded.location))?;
                    table.insert(item, (stats, profile));
                }
            }
            if def.kind == "GUN" {
                let components: Vec<_> = loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied())
                    .collect();
                def.gun_durability = Some(DurabilityStats {
                    max_damage: loaded.max_damage.unwrap_or(4),
                    chip_resistance: chip_resistance(&components, true),
                });
            }
            let blade = def.kind == "GENERIC"
                && def.bashing == 0
                && def.cutting > 0
                && def.volume_ml > 0
                && def.weight_mg > 0
                && u16::try_from(def.cutting).is_ok();
            let explicit = !def.melee_attacks.is_empty();
            let melee_tool = def.kind == "TOOL"
                && (def.bashing > 0 || def.cutting > 0)
                && (!def.weapon_categories.is_empty()
                    || def.flags.contains("REACH_ATTACK")
                    || !def.techniques.is_empty());
            let profiled = explicit || melee_tool;
            let fist = !loaded.has_volume
                && def.kind == "GENERIC"
                && def.flags.contains("UNARMED_WEAPON")
                && def.weight_mg > 0
                && (def.bashing > 0 || def.cutting > 0);
            if armor.is_some() || catalog.weapons.contains_key(&item) || blade || profiled || fist {
                let components: Vec<_> = loaded
                    .materials
                    .iter()
                    .filter_map(|id| materials.get(id).copied())
                    .collect();
                let max_damage = loaded.max_damage.unwrap_or(4);
                let durability = DurabilityStats {
                    max_damage,
                    chip_resistance: chip_resistance(&components, true),
                };
                if profiled {
                    if let Ok(mut stats) =
                        WeaponStats::profiled(def, !loaded.has_weight && !loaded.has_volume)
                    {
                        if let Some(attack) = def.preview_melee_attack() {
                            stats.bashing = attack.amount(crate::DamageType::Bash, 0);
                        }
                        def.profiled_weapon = Some((stats, durability));
                    }
                }
                if fist {
                    def.volume_ml = def.volume_ml.max(1);
                    if let Ok(stats) = WeaponStats::melee(def, false) {
                        def.fist_weapon = Some((stats, durability));
                    }
                }
                if let Some(&stats) = armor {
                    def.soft = components.iter().any(|m| m.soft);
                    let profile =
                        ArmorProfile::read(stats, def, &loaded.slot, &components, max_damage)
                            .with_context(|| format!("{}: {id}", loaded.location))?;
                    if suit.is_some() {
                        catalog.radiation_suits.insert(item, (stats, profile));
                    } else if mask.is_some() {
                        let filter = loaded
                            .slot
                            .get("environmental_protection_with_filter")
                            .map(|v| serde_json::from_value(v.clone()))
                            .transpose()?
                            .unwrap_or(0);
                        catalog.masks.insert(item, (stats, profile, filter));
                    } else {
                        catalog.profiles.insert(item, profile);
                    }
                } else if blade {
                    if let Ok(stats) = WeaponStats::melee(def, false) {
                        catalog.blades.insert(item, (stats, durability));
                    }
                } else if catalog.weapons.contains_key(&item) {
                    def.durability = Some(durability);
                }
            }
            // Determine weapon eligibility first. BN finalizes volume only after
            // inheritance, so zero-volume parents still allow relative changes.
            def.materials = loaded.materials;
            def.no_volume = def.volume_ml <= 0;
            let blast = blast_traits(
                def,
                &materials,
                &loaded.slot,
                loaded.max_damage.zip(loaded.min_damage),
                catalog.ranged.cookoffs.remove(&item),
            );
            catalog.blast.insert(item, blast);
            def.volume_ml = def.volume_ml.max(1);
            if let Some(container) = &mut def.container {
                container.rigid = loaded.rigid.unwrap_or(true);
                ensure!(
                    container.capacity_ml > 0,
                    "{}: {id} expected positive contains for container",
                    loaded.location
                );
            }
            // Item_factory::finalize_pre sets the implicit denominator only
            // after inheritance. A child can change its default charge count.
            if def.count_by_charges {
                def.default_charges = def.default_charges.max(1);
                def.stack_size = if def.stack_size == 0 {
                    u32::from(def.default_charges)
                } else {
                    def.stack_size.min(200)
                };
            } else {
                def.default_charges = 0;
                def.stack_size = 1;
            }
            def.medicine = loaded.food.medicine(def, &loaded.slot["use_action"]);
            if let Some(stats) = loaded.food.resolve(def) {
                catalog.food.insert(item, stats);
            }
            if let Some(details) = self.nutrition.details(&loaded.food, def) {
                catalog.food_details.insert(item, details);
            }
            #[cfg(feature = "lua")]
            if id == "stick_long" && def.kind == "GENERIC" && def.bashing == 0 {
                catalog.callback_stick = callbacks::near_stick(def);
            }
            catalog.kinds.insert(id, item);
            if !loaded.recharges.is_empty() {
                catalog.recharges.insert(
                    item,
                    Arc::try_unwrap(loaded.recharges).unwrap_or_else(|a| (*a).clone()),
                );
            }
            if !loaded.passives.is_empty() {
                catalog.passives.insert(
                    item,
                    (
                        Arc::try_unwrap(loaded.passives).unwrap_or_else(|a| (*a).clone()),
                        loaded.powered,
                    ),
                );
            }
            catalog
                .definitions
                .insert(item, Box::new(loaded.definition));
        }
        catalog.ranged.even_good = self.ranged.even_good.clone();
        catalog.ranged.finish(&catalog.kinds, &self.ranged);
        toolmods::finish(&mut catalog.definitions);
        let mut left_running = BTreeSet::new();
        for def in catalog.definitions.values() {
            let regulator = def.id.ends_with("_on") && def.use_actions.contains("DIVE_TANK");
            let radio = def.uses.values().any(|a| {
                matches!(
                    a.action.as_str(),
                    "RADIOCONTROL" | "RADIOCARON" | "RADIO_ON" | "NOISE_EMITTER_ON"
                )
            });
            if regulator || radio {
                left_running.insert(def.id.clone());
            }
            for a in def.uses.values() {
                let target = match &a.rule {
                    UseRule::Transform(rule) if rule.active => Some(&rule.target),
                    UseRule::SetTransform(set) if set.change.active => Some(&set.change.target),
                    UseRule::SetTransformed(set) if set.change.active => Some(&set.change.target),
                    UseRule::FireweaponOff(rule) => Some(&rule.target_id),
                    _ => None,
                };
                if let Some(target) = target {
                    left_running.insert(target.clone());
                }
            }
        }
        for def in catalog.definitions.values_mut() {
            def.can_be_left_running = left_running.contains(&def.id);
        }
        Ok(catalog)
    }
}

impl ItemCatalog {
    fn read_stats(
        &mut self,
        item: Item,
        loaded: &mut Loaded,
        injuries: &mut injury::Sources,
    ) -> Result<()> {
        let def = &mut loaded.definition;
        match (def.kind.as_str(), item) {
            ("GENERIC", Item::Bat | Item::Cudgel | Item::Flail)
                if def.bashing > 0 || def.melee_attacks.is_empty() =>
            {
                self.weapons.insert(
                    item,
                    WeaponStats::read(def, !loaded.has_weight && !loaded.has_volume)?,
                );
            }
            ("GENERIC", Item::Dynamic(_))
                if def.bashing > 0 && def.weight_mg > 0 && def.volume_ml > 0 =>
            {
                // Debris such as broken_uafv_xm246e1 has bashing damage but
                // exceeds CRT's bounded swing cost. Keep it as ordinary loot.
                if let Ok(stats) = WeaponStats::read(def, false) {
                    self.weapons.insert(item, stats);
                }
            }
            ("ARMOR", _) => {
                if def.flags.contains("SPLINT") {
                    def.splint = super::Splint::read(&loaded.slot);
                }
                if let Some(stats) = ArmorStats::read(item, def, &loaded.slot)? {
                    self.armor.insert(item, stats);
                } else if let Some(stats) = ArmorStats::garment(def, &loaded.slot)? {
                    self.garments.insert(item, stats);
                }
            }
            ("COMESTIBLE", Item::Bandage) => {
                let pack = BandageStats::read(&loaded.slot)?;
                injuries.add_treatment(pack, &loaded.slot["use_action"])?;
                self.bandage = Some(pack);
            }
            // Early mission fixtures specify only the medium cell's capacity.
            ("MAGAZINE", _) if loaded.battery_ammo.unwrap_or(item == Item::Battery) => {
                let capacity = positive::<u32>(&loaded.slot, "capacity")?;
                let initial = loaded
                    .slot
                    .get("count")
                    .map_or(Some(0), Value::as_u64)
                    .filter(|&count| count <= u64::from(capacity))
                    .context("expected count between zero and capacity")?;
                if item == Item::Battery {
                    self.battery_capacity =
                        Some(u16::try_from(capacity).context("invalid mission battery capacity")?);
                }
                if def.flags.contains("MECH_BAT") {
                    def.self_charge = TimedCharge::read(&loaded.relic)?;
                    if let Some(rule) = def.self_charge {
                        self.timed_cells.push((item, rule.interval));
                    }
                }
                def.battery = Some(BatteryStats {
                    capacity,
                    initial: initial as u32,
                    rechargeable: def.flag_bits.has(super::flags::ItemFlags::RECHARGE),
                });
            }
            _ => {}
        }
        Ok(())
    }
}

impl Loaded {
    fn placement_flags(&self) -> &BTreeSet<String> {
        self.placement_flags
            .as_ref()
            .unwrap_or(&self.definition.flags)
    }

    fn apply(
        &mut self,
        record: Members,
        id: &str,
        kind: &str,
        tolerated: &mut Vec<String>,
    ) -> Result<()> {
        let def = &mut self.definition;
        id.clone_into(&mut def.id);
        kind.clone_into(&mut def.kind);
        if kind == "BIONIC_ITEM" {
            if let Some(d) = record.get("difficulty") {
                def.cbm_difficulty = Some(serde_json::from_value(d.clone())?);
            }
            if let Some(u) = record.get("is_upgrade") {
                def.cbm_upgrade = serde_json::from_value(u.clone())?;
            }
            if let Some(b) = record.get("bionic_id") {
                def.cbm_id = Some(identifier(b)?);
            }
        }
        if let Some(energy) = record["fuel"]["energy"].as_f64() {
            def.fuel_j = (1000. * energy).round() as u32;
        }
        actions::apply(record.row, &mut def.uses);
        def.manual_noise = ManualNoise::apply(record.row, def.manual_noise);
        def.unfold = crate::vehicles::UnfoldVehicle::apply(record.row, def.unfold.take());
        if let Some(capacity) = CreatureSize::capacity_property(record.row) {
            def.creature_capacity = capacity;
        }
        let action = &record["use_action"];
        if record.get("use_action").is_some() {
            let actions = action
                .as_array()
                .map_or_else(|| std::slice::from_ref(action), Vec::as_slice);
            def.robot_use = actions
                .iter()
                .find(|a| a["type"] == "place_monster")
                .map(|a| Box::new(RobotUse::deserialize(a).map_err(|e| e.to_string())));
            def.trap_tool = actions
                .iter()
                .find(|a| a["type"] == "place_trap")
                .map(|a| -> Result<_> {
                    let mut tool: super::TrapTool = serde_json::from_value(a.clone())?;
                    if !a["bury_question"].as_str().is_some_and(|s| !s.is_empty()) {
                        tool.bury = None;
                    }
                    Ok(tool)
                })
                .transpose()?;
        }
        if action["type"] == "learn_spell" {
            def.teaches_spells = action["spells"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        let book = &record["book_data"];
        let read = |key: &str| book.get(key).or_else(|| record.get(key));
        if def.kind == "BOOK" || book.is_object() {
            let number = |key: &str| read(key).and_then(Value::as_i64);
            let clamp = |n: i64| n.clamp(-1000, 1000) as i32;
            let value = def.book.get_or_insert_with(BookValue::default);
            if let Some(skill) = read("skill").and_then(Value::as_str) {
                value.skill = skill.to_owned();
            }
            value.level = number("max_level").map_or(value.level, clamp);
            value.required = number("required_level").map_or(value.required, clamp);
            value.fun = number("fun").map_or(value.fun, clamp);
        }
        if let Some(style) = book
            .get("martial_art")
            .or_else(|| record.get("martial_art"))
        {
            def.martial_art = Some(style.as_str().context("invalid martial art")?.to_owned());
        }
        if let Some(time) = book
            .get("time")
            .or_else(|| record.get("time"))
            .and_then(Value::as_u64)
        {
            def.study_minutes = u16::try_from(time).ok().filter(|&n| n > 0);
        }
        // BN names are translations. A small id-only preview fixture can omit one.
        let name = match record.get("name") {
            Some(value) => value
                .as_str()
                .or_else(|| value["str"].as_str())
                .or_else(|| value["str_sp"].as_str())
                .context("invalid item name")?,
            None => id,
        };
        ensure!(!name.chars().any(char::is_control), "invalid item name");
        name.clone_into(&mut def.name);
        // The context of the parent is never that of a child.
        def.name_context = record
            .get("name")
            .and_then(|name| name["ctxt"].as_str())
            .map(str::to_owned);
        def.name_plural = record
            .get("name")
            .and_then(|name| name["str_pl"].as_str().or_else(|| name["str_sp"].as_str()))
            .map(str::to_owned);
        if let Some(n) = assigned(&record, "price", def.price, money)? {
            ensure!(n >= 0, "negative price");
            def.price = n;
        }
        if let Some(n) = assigned(
            &record,
            "price_postapoc",
            def.price_postapoc.unwrap_or_default(),
            money,
        )? {
            ensure!(n >= 0, "negative barter price");
            def.price_postapoc = Some(n);
        }
        if let Some(symbol) = record.get("symbol") {
            let mut chars = symbol.as_str().context("invalid item symbol")?.chars();
            def.symbol = chars
                .next()
                .filter(|c| !c.is_control() && chars.next().is_none())
                .context("invalid item symbol")?;
        } else if def.symbol == '\0' {
            def.symbol = '?';
        }
        for key in ["relative", "proportional", "extend", "delete"] {
            if let Some(value) = record.get(key) {
                ensure!(value.is_object(), "invalid {key} object");
            }
        }
        if let Some(n) = assigned(&record, "warmth", i64::from(def.warmth), Value::as_i64)? {
            def.warmth = i16::try_from(n).context("invalid warmth")?;
        }
        if let Some(mg) = assigned(&record, "weight", def.weight_mg, weapon::mass_mg)? {
            ensure!(mg >= 0, "negative weight");
            def.weight_mg = mg;
            self.has_weight = true;
        }
        if let Some(ml) = assigned(&record, "volume", def.volume_ml, weapon::volume_ml)? {
            ensure!(ml >= 0, "negative volume");
            def.volume_ml = ml;
            self.has_volume = true;
        }
        // Guns already read this field strictly. Elsewhere earlier releases
        // ignored it, so a bad value must not stop a campaign.
        let well = def.magazine_well_ml as i64;
        if let Ok(Some(ml)) = assigned(&record, "magazine_well", well, weapon::volume_ml) {
            def.magazine_well_ml = u64::try_from(ml).unwrap_or(0);
        }
        if let Some(ml) = assigned(&record, "storage", def.storage_ml as i64, weapon::volume_ml)? {
            def.storage_ml = u64::try_from(ml).context("negative storage")?;
            def.clothes_storage_ml = def.storage_ml;
        }
        if let Some(mg) = assigned(
            &record,
            "weight_capacity_bonus",
            def.weight_capacity_bonus_mg as i64,
            weapon::mass_mg,
        )? {
            ensure!(mg >= 0, "negative weight_capacity_bonus");
            def.weight_capacity_bonus_mg = u64::try_from(mg).context("invalid carry bonus")?;
        }
        // BN knows no other slot than the one of the plates.
        for slot in record["provided_slots"].as_array().into_iter().flatten() {
            if slot["id"] == super::body::ARMOR_PLATE {
                let amount = slot["amount"].as_u64().unwrap_or(1);
                def.plate_slots = u8::try_from(amount).context("invalid plate slots")?;
            }
        }
        if let Some(spill) = record.get("spill_field") {
            def.spills_milk = spill == "fd_milk";
            def.spill_field = spill.as_str().and_then(crate::FieldKind::from_id);
        }
        if let Some(phase) = record.get("phase") {
            def.liquid = match phase.as_str() {
                Some("liquid") => true,
                Some("solid" | "gas" | "plasma" | "null") => false,
                _ => bail!("invalid phase"),
            };
        }
        if let Some(value) = record.get("rigid") {
            self.rigid = Some(value.as_bool().context("invalid rigid")?);
        }
        tags(&record, "faults", &mut def.faults)?;
        if let Some(material) = record.get("material") {
            self.materials = string_set(material).context("invalid material")?;
        }
        if let Some(states) = record.get("damage_states") {
            // The JSON endpoints use whole units. BN stores thousandths internally.
            let [low, high] = <[i32; 2]>::deserialize(states)
                .context("expected two integers in damage_states")?;
            ensure!(
                low <= 0
                    && high >= 0
                    && low.checked_mul(1000).is_some()
                    && high.checked_mul(1000).is_some(),
                "invalid damage_states range"
            );
            self.max_damage = Some(high as u32);
            self.min_damage = Some(low);
        }
        // Item_factory loads CONTAINER's own slot first, then container_data
        // for any item type. Both edit the same inherited slot.
        if kind == "CONTAINER" || record.get("container_data").is_some() {
            let slot = def.container.get_or_insert(ContainerStats {
                capacity_ml: 0,
                rigid: true,
                watertight: false,
                seals: false,
            });
            if kind == "CONTAINER" {
                slot.apply(record.row)?;
            }
            if let Some(data) = record.get("container_data") {
                ensure!(data.is_object(), "invalid container_data object");
                slot.apply(data).context("container_data")?;
            }
        }
        let nested = record.get("container_data").map(Members::new);
        for slot in std::iter::once(record).chain(nested) {
            if let Some(preserves) = slot.get("preserves") {
                def.preserves = preserves
                    .as_bool()
                    .context("invalid food preservation flag")?;
            }
            if let Some(opened) = slot.get("unseals_into").and_then(Value::as_str) {
                def.unseals_into = (opened != "null" && !opened.is_empty()).then(|| opened.into());
            }
        }
        if let Some(container) = record.get("container").and_then(Value::as_str) {
            def.default_container = (container != "null").then(|| container.to_owned());
        }
        if let Some(category) = record.get("category").and_then(Value::as_str) {
            def.category = (!category.is_empty()).then(|| category.to_owned());
        } else if record.get("comestible_type").is_some_and(|t| t == "MED") {
            // The only automatic category that the record type does not tell.
            def.category.get_or_insert_with(|| "drugs".into());
        }
        // BN reads text only. Earlier releases ignored the whole field, so a
        // mod with another value in it must not stop their campaigns.
        if let Some(vars) = record.get("item_vars") {
            let text =
                |(name, value): (&String, &Value)| Some((name.clone(), value.as_str()?.into()));
            def.item_vars = vars
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(text)
                .collect();
        }
        tags(&record, "petfood", &mut def.petfood)?;
        toolmods::apply(&record, kind, def);
        if record.get("qualities").is_some()
            || record.edit("extend", "qualities").is_some()
            || record.edit("delete", "qualities").is_some()
        {
            let inherited = if def.shear_quality > 0 {
                vec![("SHEAR".into(), def.shear_quality as i16)]
            } else {
                Vec::new()
            };
            def.shear_quality = crate::crafting::quality_edits(record.row, inherited)?
                .into_iter()
                .filter(|(q, _)| q == "SHEAR")
                .map(|(_, n)| n.max(0) as u16)
                .max()
                .unwrap_or_default();
        }
        if record.get("emits").is_some() && record.get("countdown_action").is_some() {
            def.canister = true;
        }
        if let Some(list) = record.get("emits").and_then(Value::as_array) {
            def.emits = list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        processed::read(&mut def.processed, record);
        if let Some(interval) = record.get("countdown_interval").and_then(Value::as_u64) {
            def.countdown_interval = u32::try_from(interval).unwrap_or(u32::MAX);
        }
        if let Some(target) = record
            .get("countdown_action")
            .and_then(|a| a.get("target"))
            .and_then(Value::as_str)
        {
            def.countdown_target = Some(target.to_owned());
        }
        if let Some(drop_act) = record.get("drop_action") {
            if drop_act.get("type").and_then(Value::as_str) == Some("explosion") {
                def.drop_explosion = crate::ExplosionStats::read(&drop_act["explosion"])?;
            }
        }
        // BN also registers item actions on GENERIC objects, including
        // the non-powered system interface. Battery slots remain tool-only.
        if let Some(actions) = record.get("use_action") {
            def.use_actions = actions
                .as_array()
                .map_or_else(|| std::slice::from_ref(actions), Vec::as_slice)
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        if matches!(kind, "TOOL" | "TOOL_ARMOR") {
            if let Some(ammo) = record.get("ammo") {
                def.tool_ammo = string_set(ammo).unwrap_or_default();
                def.battery_powered = ammo == "battery"
                    || ammo
                        .as_array()
                        .is_some_and(|a| a.iter().any(|id| id == "battery"));
            }
            if let Some(mags) = record.get("magazines").and_then(Value::as_array) {
                def.default_cell = mags
                    .iter()
                    .find(|m| m[0] == "battery")
                    .and_then(|m| m[1][0].as_str())
                    .map(str::to_owned);
                def.tool_cells = mags
                    .iter()
                    .filter(|m| m[0] == "battery")
                    .filter_map(|m| m[1].as_array())
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
            }
            if let Some(mags) = record.get("magazines").and_then(Value::as_array) {
                def.gas_cells = mags
                    .iter()
                    .filter(|m| m[0] == "weldgas")
                    .filter_map(|m| m[1].as_array())
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
            }
            if let Some(actions) = record.get("use_action") {
                def.firestarter_moves = actions
                    .as_array()
                    .map_or_else(|| std::slice::from_ref(actions), Vec::as_slice)
                    .iter()
                    .find(|a| {
                        a.get("type").and_then(Value::as_str) == Some("firestarter")
                            && a.get("need_sunlight").and_then(Value::as_bool) != Some(true)
                    })
                    .and_then(|a| a.get("moves")?.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0);
            }
            for (key, target) in [
                ("charges_per_use", &mut def.charges_per_use),
                ("max_charges", &mut def.tool_capacity),
                ("initial_charges", &mut def.tool_initial),
            ] {
                if let Some(n) = assigned(&record, key, i64::from(*target), Value::as_i64)? {
                    *target = u32::try_from(n).with_context(|| format!("invalid {key}"))?;
                }
            }
            // Releases before wave 2 did not read these members, so a mod is
            // not refused for them. The item keeps what it inherited.
            for (key, target) in [
                ("turns_per_charge", &mut def.turns_per_charge),
                ("power_draw", &mut def.power_draw),
            ] {
                match assigned(&record, key, i64::from(*target), Value::as_i64)
                    .and_then(|n| n.map(u32::try_from).transpose().map_err(Into::into))
                {
                    Ok(n) => *target = n.unwrap_or(*target),
                    Err(e) => tolerated.push(format!("{id}: {key}: {e:#}")),
                }
            }
        }
        if matches!(kind, "TOOL" | "TOOL_ARMOR") {
            if let Some(list) = record.get("rand_charges").and_then(Value::as_array) {
                def.rand_charges = list
                    .iter()
                    .map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
                    .filter(|list| list.len() > 1)
                    .unwrap_or_default();
            }
            if let Some(text) = record.get("revert_msg").and_then(Value::as_str) {
                def.revert_message = Some(text.to_owned()).filter(|text| !text.is_empty());
            }
            if let Some(id) = record.get("revert_to").and_then(Value::as_str) {
                def.revert_to = Some(id.to_owned());
            }
        }
        if matches!(kind, "ARMOR" | "TOOL_ARMOR") {
            let (mut passive, mut active) = def.hearing.unwrap_or_default();
            let mut declared = def.hearing.is_some();
            for (key, target) in [
                ("hearing_protection", &mut passive),
                ("adv_hearing_protection", &mut active),
            ] {
                // Earlier releases did not read these members.
                match assigned(&record, key, i64::from(*target), Value::as_i64) {
                    Ok(Some(n)) => {
                        *target = n.clamp(0, 191) as u8;
                        declared = true;
                    }
                    Ok(None) => {}
                    Err(e) => tolerated.push(format!("{id}: {key}: {e:#}")),
                }
            }
            def.hearing = declared.then_some((passive, active));
        }
        if let Some((effect, active_relic)) = actions::hidden_effect(record.row) {
            def.unknown_effect = effect;
            def.active_relic = active_relic;
        }
        if let Some(stackable) = record.get("stackable") {
            def.count_by_charges = stackable.as_bool().context("invalid stackable")?;
            def.stackable = def.count_by_charges;
        }
        if matches!(kind, "AMMO" | "COMESTIBLE") {
            def.count_by_charges = true;
            let field = if kind == "AMMO" { "count" } else { "charges" };
            let base = i64::from(def.default_charges.max(1));
            if let Some(n) = assigned(&record, field, base, Value::as_i64)? {
                ensure!(n > 0, "expected positive {field}");
                def.default_charges = u16::try_from(n).context("too many initial charges")?;
                if kind == "COMESTIBLE" {
                    // BandageStats requires an explicit (possibly inherited)
                    // charge count. Use the same resolved value as the pack.
                    Arc::make_mut(&mut self.slot)["charges"] = n.into();
                }
            }
            if let Some(n) = assigned(
                &record,
                "stack_size",
                i64::from(def.stack_size),
                Value::as_i64,
            )? {
                ensure!(n > 0, "expected positive stack_size");
                def.stack_size = u32::try_from(n).context("invalid stack_size")?;
            }
        }
        for (key, stat) in [
            ("bashing", &mut def.bashing),
            ("cutting", &mut def.cutting),
            ("to_hit", &mut def.to_hit),
        ] {
            if let Some(n) = assigned(&record, key, i64::from(*stat), Value::as_i64)? {
                ensure!(key == "to_hit" || n >= 0, "negative {key}");
                *stat = i32::try_from(n).with_context(|| format!("invalid {key}"))?;
            }
        }
        tags(&record, "flags", &mut def.flags)?;
        if let Some(flags) = &mut self.placement_flags {
            tags(&record, "flags", flags)?;
        }
        tags(&record, "techniques", &mut def.techniques)?;
        tags(&record, "weapon_category", &mut def.weapon_categories)?;
        def.edit_attacks(record.row)?;
        if kind == "COMESTIBLE" {
            self.food.apply(record)?;
            if let Some(action) = record.get("use_action") {
                def.mutagen = super::Mutagen::read(action);
                def.injection = super::Injection::read(action)?;
            }
            if let Some(seed) = record.get("seed_data") {
                def.seed = Some(super::Seed::read(seed)?);
            }
        } else if let Some(seed) = record.get("seed_data") {
            // A mod may give only the members that differ from its parent.
            // A slot that CRT cannot read keeps the inherited seed instead of
            // failing the load.
            if let Ok(seed) = super::Seed::read_over(seed, def.ammo_seed.as_ref()) {
                def.ammo_seed = Some(seed);
            }
        }
        self.ranged.apply(record, kind, &mut self.slot)?;
        // The slot of BN `load_basic_info`. A child overrides single members.
        let nested = record.get("armor_data").and_then(Value::as_object);
        if let Some(nested) = nested.filter(|_| !matches!(kind, "ARMOR" | "TOOL_ARMOR")) {
            let slot = &mut Arc::make_mut(&mut self.slot)["armor_data"];
            for (key, value) in nested {
                slot[key] = value.clone();
            }
            def.worn_supply = true;
            let nested = &record["armor_data"];
            if let Some(ml) = assigned(nested, "storage", def.storage_ml as i64, weapon::volume_ml)?
            {
                def.storage_ml = u64::try_from(ml).context("negative storage")?;
            }
        }
        if kind == "PET_ARMOR" || record.get("pet_armor_data").is_some() {
            let slot = record.get("pet_armor_data").unwrap_or(record.row);
            for key in ["min_pet_vol", "max_pet_vol"] {
                let base = self.slot[key].as_i64().unwrap_or_default();
                if let Some(n) = assigned(slot, key, base, weapon::volume_ml)? {
                    ensure!(n >= 0, "negative pet armor volume");
                    Arc::make_mut(&mut self.slot)[key] = n.into();
                }
            }
            if let Some(value) = slot.get("pet_bodytype") {
                Arc::make_mut(&mut self.slot)["pet_bodytype"] = value.clone();
            }
            if let Some(nested) = record.get("pet_armor_data") {
                for key in ["material_thickness", "environmental_protection"] {
                    let base = self.slot[key].as_i64().unwrap_or_default();
                    if let Some(n) = assigned(nested, key, base, Value::as_i64)? {
                        Arc::make_mut(&mut self.slot)[key] = n.into();
                    }
                }
            }
        }
        // relic::load appends to the effects that a child inherits.
        self.powered |= record.get("revert_to").is_some();
        if let Some(entries) = record["relic_data"]["recharge_scheme"].as_array() {
            self.recharges = Arc::new(entries.clone());
        }
        if let Some(passives) = record["relic_data"]["passive_effects"].as_array() {
            if !passives.is_empty() {
                Arc::make_mut(&mut self.passives).extend(passives.iter().cloned());
            }
        }
        let slot_fields: &[&str] = if kind == "MAGAZINE" {
            if let Some(relic) = record.get("relic_data") {
                self.relic = Arc::new(relic.clone());
            }
            if let Some(ammo) = record.get("ammo_type") {
                self.battery_ammo = Some(
                    string_set(ammo)
                        .context("invalid ammo_type")?
                        .contains("battery"),
                );
            }
            &["capacity", "count"]
        } else {
            &[
                "material_thickness",
                "coverage",
                "encumbrance",
                "max_encumbrance",
                "environmental_protection",
                "environmental_protection_with_filter",
            ]
        };
        for &key in slot_fields {
            if !record.touches(key) {
                continue;
            }
            let base = self.slot[key].as_i64().unwrap_or_default();
            if let Some(n) = assigned(&record, key, base, Value::as_i64)? {
                Arc::make_mut(&mut self.slot)[key] = n.into();
            }
        }
        for key in [
            "covers",
            "use_action",
            "resistance",
            "consumed_slots",
            "explosion",
            "shape",
            "explode_in_fire",
            "stackable",
            "properties",
        ] {
            if let Some(value) = record.get(key) {
                Arc::make_mut(&mut self.slot)[key] = value.clone();
            }
        }
        super::protection::inherit(&mut self.slot, &record)?;
        Ok(())
    }
}

/// BN `item::chip_resistance`, `item::can_shatter`, the damage range of
/// `itype::damage_max` and the material exclusions of the cook-off flags.
fn blast_traits(
    def: &ItemDefinition,
    materials: &BTreeMap<String, super::protection::Material>,
    slot: &Value,
    damage_range: Option<(u32, i32)>,
    cookoff: Option<ranged::Cookoff>,
) -> ranged::BlastTraits {
    let components: Vec<_> = def
        .materials
        .iter()
        .filter_map(|id| materials.get(id).copied())
        .collect();
    let glass = !def.materials.is_empty() && def.materials.iter().all(|m| m == "glass");
    let mut cookoff = cookoff.unwrap_or_default();
    if def.materials.contains("hydrocarbons") || def.materials.contains("oil") {
        cookoff.rounds = false;
        cookoff.bursts.clear();
    }
    ranged::BlastTraits {
        chip: chip_resistance(&components, false),
        shatters: glass || def.flags.contains("SHATTERS"),
        breakable: (!def.count_by_charges || slot["stackable"] == true)
            && damage_range != Some((0, 0)),
        cookoff,
        bursts_at: ranged::bursts_at(slot),
    }
}

/// BN's assign overloads apply exactly one operation per field, with relative
/// taking precedence. Convert to base units before scaling and truncate once.
pub(super) fn assigned(
    record: &impl Row,
    key: &str,
    base: i64,
    parse: fn(&Value) -> Option<i64>,
) -> Result<Option<i64>> {
    let value = if let Some(delta) = record.edit("relative", key) {
        parse(delta).and_then(|n| base.checked_add(n))
    } else if let Some(scale) = record.edit("proportional", key) {
        let factor = scale
            .as_f64()
            .filter(|&x| x > 0.0 && x != 1.0)
            .with_context(|| format!("invalid proportional {key}"))?;
        let scaled = (base as f64 * factor).trunc();
        (scaled >= i64::MIN as f64 && scaled < -(i64::MIN as f64)).then_some(scaled as i64)
    } else if let Some(value) = record.member(key) {
        parse(value)
    } else {
        return Ok(None);
    };
    value
        .map(Some)
        .with_context(|| format!("invalid or overflowing {key}"))
}

pub(super) fn tags(record: &impl Row, key: &str, output: &mut BTreeSet<String>) -> Result<()> {
    let extra = record.edit("extend", key);
    let remove = record.edit("delete", key);
    if let Some(value) = record.member(key) {
        ensure!(
            extra.is_none() && remove.is_none(),
            "both replaces and edits {key}"
        );
        *output = string_set(value).with_context(|| format!("invalid {key}"))?;
    } else {
        if let Some(value) = extra {
            output.extend(string_set(value).with_context(|| format!("invalid extend.{key}"))?);
        }
        if let Some(value) = remove {
            let remove = string_set(value).with_context(|| format!("invalid delete.{key}"))?;
            output.retain(|tag| !remove.contains(tag));
        }
    }
    Ok(())
}

/// Medical use is separate from food so NO_INGEST shots cannot be eaten.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct SmartShot {
    pub health: i32,
    pub stimulant: i32,
}

#[cfg(test)]
mod robot_tests {
    use super::RobotUse;
    use serde::Deserialize;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    fn files(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, found);
            } else if path.extension().is_some_and(|e| e == "json") {
                found.push(path);
            }
        }
    }

    /// What: every `place_monster` action of the core and of each bundled mod
    /// can be read, and one that names no moves and no difficulty has those of
    /// BN. Why: a new game reads all of them, so a single one that fails keeps
    /// every game with its mod from starting (Arcana, release 0.215.0). How:
    /// read the actions straight from the JSON files, without the mod loader.
    #[test]
    fn every_bundled_robot_can_be_read() {
        let bare = json!({"type": "place_monster", "monster_id": "mon_manhack"});
        let bare = RobotUse::deserialize(&bare).unwrap();
        assert_eq!((bare.moves, bare.difficulty), (100, 0));

        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut paths = vec![];
        files(&data.join("json"), &mut paths);
        files(&data.join("mods"), &mut paths);
        let mut read = 0;
        for path in paths {
            let text = std::fs::read_to_string(&path).unwrap();
            if !text.contains("place_monster") {
                continue;
            }
            let rows: Value = serde_json::from_str(&text).unwrap();
            for row in rows.as_array().into_iter().flatten() {
                let action = &row["use_action"];
                let actions = action
                    .as_array()
                    .map_or(std::slice::from_ref(action), Vec::as_slice);
                for action in actions.iter().filter(|a| a["type"] == "place_monster") {
                    let robot = RobotUse::deserialize(action);
                    assert!(robot.is_ok(), "{}: {robot:?}", row["id"]);
                    read += 1;
                }
            }
        }
        assert!(read > 90, "{read}");
    }
}
