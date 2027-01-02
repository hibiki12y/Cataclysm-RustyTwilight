//! Profession items, choices and trait-based substitutions from profession.cpp.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod packed;

use super::{CharacterCatalog, CharacterOptions, Profession};
use crate::{catalog::optional, random::Random, Catalog};

/// Counts describe physical copies. Explicit charges belong to each copy.
/// A holster or other outer container is distinct from the item it holds.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StartingItem {
    pub id: String,
    pub count: u32,
    /// The original BN mission instance attached to this particular object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission_uid: Option<i32>,
    /// Wear on a single item. Wrecks and consumable gunmods use BN
    /// thousandths, other items use whole increments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<u32>,
    /// The arm chosen in BN belongs only to this particular worn shield.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shield_side: Option<crate::Side>,
    /// BN item_tags belong to one copy, even when its type is shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alterations: Option<crate::crafting::Alterations>,
    /// BN can give fresh food or drink a negative initial rot in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot_seconds: Option<i32>,
    /// Only BN bottled raw water and sewage carry a poison strength.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub water_poison: Option<u8>,
    /// The taint flags of a liquid. Its vessel owns `native`.
    #[serde(default, skip_serializing_if = "crate::Marks::is_none")]
    pub water_marks: crate::Marks,
    /// Filter preparation and gas absorbed by this physical BN mask.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub gas_mask: Option<crate::GasMask>,
    /// Last BN relic processing turn. Zero marks a carried cell that
    /// has not yet seen its first recharge boundary.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub relic_turn: Option<u64>,
    pub charges: Option<u32>,
    pub ammo: Option<String>,
    /// An existing detachable magazine. Do not substitute another compatible size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magazine: Option<String>,
    /// Installed gun modifications from BN, kept separate from loose contents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gun_mods: Vec<StartingItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_condition: Option<crate::GunCondition>,
    pub container: Option<String>,
    pub contents: Vec<StartingItem>,
    pub flags: BTreeSet<String>,
    /// What monster::to_item wrote on an inactive robot item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robot: Option<RobotItemState>,
    /// Other BN state of the outer object: the vessel named in `container`,
    /// or else the item itself. An item without any has no field.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub native: Option<NativeItemState>,
}

/// The one record for BN state of a single physical item that has no field
/// of its own above. A new rule adds its state here, not in another table,
/// and an unused field stays out of the save.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeItemState {
    /// `item_vars` that no other rule reads, exactly as BN wrote them. A
    /// value that every new item of the type has is in its definition.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, String>,
    /// Turns that a conjured item had left in the BN save. Every import is
    /// at turn zero, so the item is gone when the game has run that long.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub conjured: Option<u32>,
    /// Turns that a lit explosive had left in the BN save. While its fuse
    /// burns the deadline is with the active explosives. In a vehicle, with
    /// someone else or on another floor this is still the whole time left.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub fuse: Option<u16>,
    /// Bangs that a burning pack of firecrackers still has. None: a full pack.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub rounds: Option<u8>,
    /// The magazine in an imported gun has no row of its own, so the gun
    /// brings its state along. In play, each has a record for its own id.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub magazine: Option<Box<NativeItemState>>,
    /// A running tool, and what it has used of the next charge: turns for
    /// `turns_per_charge`, else milliwatt-seconds.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub running: Option<u32>,
    /// The running tool took its cell from its own contents. A loose cell
    /// borrowed on activation, or a running tool in an older save, omits this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loaded_cell: bool,
    /// Remaining BN `item_counter` turns for an imported active non-food item.
    /// Counts down once per second and ends once.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub counter: Option<u32>,
    /// Whose dead body the item is.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub corpse: Option<CorpseState>,
    /// BN `item::burnt`: the damage that fire has done. It shows in the name
    /// and keeps packs apart. A body counts its own in [`CorpseState`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub burnt: u32,
    /// Recipes of the digital files that came on this reader, with the skill
    /// level of each. Without one the difficulty of the recipe counts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recipes: BTreeMap<String, Option<i32>>,
    /// The types of the digital books that came on this reader.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub books: BTreeSet<String>,
    /// Faults of a gun or gunmod that `GunCondition` cannot hold.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub faults: std::collections::BTreeSet<String>,
    /// Installed BN `clothing_mod` flags on this garment (`items-clothing-mods`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub clothing_mods: BTreeSet<String>,
    /// The work inside an item of type `craft`.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub craft: Option<Box<super::UnfinishedCraft>>,
    /// BN `item::poison` of a solid item. A liquid keeps its own.
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub poison: i32,
    /// The flags that taint food.
    #[serde(default, skip_serializing_if = "crate::Marks::is_none")]
    pub marks: crate::Marks,
    /// The tool modifications inside a tool, in BN's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub toolmods: Vec<FittedToolMod>,
    /// Electronic handcuffs: the position where they locked on, and the
    /// remaining turns/seconds of their active timer.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cuffs: Option<CuffsState>,
    /// The faction that owns the item, never the survivor's own.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub owner: Option<String>,
    /// The faction that a carried item was taken from in front of its people.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub old_owner: Option<String>,
    /// Whether a `HOTPLATE` or `HEATPACK` is toggled to heat `EATEN_HOT` food.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heats_food: bool,
    /// Radio activation channel attached by a `radio_mod` (BN `RADIOSIGNAL_1..3`).
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub radio_channel: Option<RadioChannel>,
    /// BN keeps damage in thousandths and CRT in whole increments. The
    /// batch holds the nearest increment, and this is what the exact value
    /// has beyond it: `damage * 1000 + wear`, at most 999 either way.
    #[serde(default, skip_serializing_if = "is_zero_wear")]
    pub wear: i16,
    /// Whole damage of an imported object that has no row of its own: a
    /// magazine inside a gun, or the vessel of a liquid. It is only in a
    /// starting item. The world puts it on the object's batch.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub carried_damage: u32,
    /// Saved crafting component types and counts from BN `item::components`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ItemComponent>,
    /// Number of charges produced by the recipe when above 1 (BN
    /// `item::recipe_charges`; 0 means the default 1).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub recipe_charges: u32,
    /// BN `item::irradiation`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub irradiation: u32,
    /// Extra martial arts techniques on a weapon (BN `item::techniques`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub techniques: BTreeSet<String>,
    /// Saved item light cone (BN `light`, `light_width`, `light_dir`).
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub light: Option<ItemLight>,
    /// Written paper snippet id (BN `item::snip_id`).
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub snip_id: Option<String>,
    /// Radio tuning frequency (BN `item::frequency`).
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub frequency: i32,
    /// Weapon melee/ranged bonuses saved on a physical BN item.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bonuses: Option<ItemBonuses>,
    /// What an item on the ground was put down with. The pack never has one.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub dropped: Option<DropToken>,
}

/// BN `item_drop_token`: an item that was put down with a bag names its number.
/// The bag names its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DropToken {
    /// Together with a number it is unique, also after an import.
    pub turn: u64,
    pub number: u64,
    pub bag: u64,
}

impl DropToken {
    fn valid(&self) -> bool {
        self.number > 0 && self.bag > 0
    }
}

/// One crafting component recorded on an imported item.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ItemComponent {
    pub id: String,
    pub count: u32,
}

/// Light emitted by an imported item (`light`, `light_width`, `light_dir`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ItemLight {
    pub intensity: u32,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub width: u16,
    #[serde(default, skip_serializing_if = "is_zero_i16")]
    pub dir: i16,
}

/// Per-item combat bonuses imported from BN (`melee_damage_bonus`,
/// `ranged_damage_bonus`, `range_bonus`, `dispersion_bonus`, `recoil_bonus`).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ItemBonuses {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub melee_damage: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub ranged_damage: i32,
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub range: i32,
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub dispersion: i32,
    #[serde(default, skip_serializing_if = "is_zero_poison")]
    pub recoil: i32,
}

impl ItemBonuses {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(&self) -> bool {
        !self.is_empty()
            && self
                .melee_damage
                .keys()
                .all(|k| !k.is_empty() && !k.chars().any(char::is_control))
    }
}

fn is_zero_u16(n: &u16) -> bool {
    *n == 0
}

fn is_zero_i16(n: &i16) -> bool {
    *n == 0
}

fn is_zero_wear(n: &i16) -> bool {
    *n == 0
}

/// Active electronic handcuffs state (`HANDCUFFS_X`, `HANDCUFFS_Y`, and
/// remaining time). Omitted from saves when inactive.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CuffsState {
    pub x: u16,
    pub y: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub remaining: u32,
}

/// Radio activation channel attached by a `radio_mod` (BN `RADIOSIGNAL_1..3`).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RadioChannel {
    /// BN `RADIOSIGNAL_1` (Red button).
    Red,
    /// BN `RADIOSIGNAL_2` (Blue button).
    Blue,
    /// BN `RADIOSIGNAL_3` (Green button).
    Green,
}

fn is_zero_poison(n: &i32) -> bool {
    *n == 0
}

/// A toolmod inside a tool. It has no id of its own while it is fitted.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FittedToolMod {
    pub id: String,
    /// BN's IRREMOVABLE tag: somebody fitted it for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, String>,
}

impl NativeItemState {
    /// Whether the record holds nothing but poison and taint flags.
    pub(crate) fn only_taint(&self) -> bool {
        let taint = Self {
            poison: self.poison,
            marks: self.marks,
            ..Self::default()
        };
        *self == taint
    }

    /// Whether the state has damage that only the rules of exact wear keep.
    pub(crate) fn carries_wear(&self) -> bool {
        self.wear != 0
            || self.carried_damage != 0
            || self.magazine.as_deref().is_some_and(Self::carries_wear)
    }

    pub(crate) fn tainted(&self) -> bool {
        self.poison != 0 || !self.marks.is_none()
    }

    /// Photo collections and recipes are the longest variables in BN. The
    /// importer also limits the sum over all items. A rule that writes long
    /// text during play must do the same, or the game cannot be saved.
    pub const MAX_BYTES: usize = 1 << 20;
    /// BN fits one; Lua, debug mode or an edited save can hold more.
    pub const MAX_TOOLMODS: usize = 16;
    /// Maximum number of clothing mods permitted on a single garment.
    pub const MAX_CLOTHING_MODS: usize = 16;

    /// The state, or None when it holds nothing.
    pub fn nonempty(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }

    /// The state without the mark of a drop, which tells no two items apart.
    pub(crate) fn unmarked(&self) -> Option<Self> {
        let state = self.clone();
        Self {
            dropped: None,
            ..state
        }
        .nonempty()
    }

    /// The name that somebody gave this item, as BN wrote it.
    pub fn label(&self) -> Option<&str> {
        self.vars.get("item_label").map(String::as_str)
    }

    /// The note that somebody attached to this item, as BN wrote it.
    pub fn note(&self) -> Option<&str> {
        self.vars.get("item_note").map(String::as_str)
    }

    /// Named variables of a bounded size, and no gun inside a magazine.
    pub fn valid(&self) -> bool {
        *self != Self::default()
            && (!self.loaded_cell || self.running.is_some())
            && self.dropped.map_or(true, |token| token.valid())
            && self.fuse != Some(0)
            && self.counter != Some(0)
            && self.rounds.map_or(true, |n| self.fuse.is_some() && n <= 26)
            && self.vars.keys().all(|name| !name.is_empty())
            && [&self.owner, &self.old_owner]
                .into_iter()
                .flatten()
                .all(|faction| !faction.is_empty())
            && self.toolmods.len() <= Self::MAX_TOOLMODS
            && self.clothing_mods.len() <= Self::MAX_CLOTHING_MODS
            && self
                .clothing_mods
                .iter()
                .all(|id| !id.is_empty() && !id.chars().any(char::is_control))
            && self
                .toolmods
                .iter()
                .all(|part| !part.id.is_empty() && part.vars.keys().all(|name| !name.is_empty()))
            && std::iter::once(&self.vars)
                .chain(self.toolmods.iter().map(|part| &part.vars))
                .flatten()
                .map(|(name, value)| name.len() + value.len())
                .chain(self.recipes.keys().map(|id| id.len() + 12))
                .chain(self.books.iter().map(String::len))
                .chain(self.components.iter().map(|c| c.id.len() + 8))
                .chain(self.techniques.iter().map(String::len))
                .chain(self.snip_id.as_ref().map(String::len))
                .chain(
                    self.bonuses
                        .iter()
                        .flat_map(|b| b.melee_damage.keys().map(|k| k.len() + 8)),
                )
                .sum::<usize>()
                + self.craft.as_ref().map_or(0, |c| c.text_bytes())
                <= Self::MAX_BYTES
            && self
                .recipes
                .keys()
                .chain(&self.books)
                .all(|id| !id.is_empty())
            && self
                .components
                .iter()
                .all(|c| !c.id.is_empty() && c.count > 0 && !c.id.chars().any(char::is_control))
            && self.recipe_charges != 1
            && self
                .techniques
                .iter()
                .all(|t| !t.is_empty() && !t.chars().any(char::is_control))
            && self
                .snip_id
                .as_ref()
                .map_or(true, |s| !s.is_empty() && !s.chars().any(char::is_control))
            && self.light.as_ref().map_or(true, |l| l.intensity > 0)
            && self.bonuses.as_ref().map_or(true, ItemBonuses::valid)
            && self.craft.as_ref().map_or(true, |c| c.valid())
            && self.magazine.as_ref().map_or(true, |m| {
                m.magazine.is_none() && m.craft.is_none() && m.faults.is_empty() && m.valid()
            })
            && self.corpse.as_ref().map_or(true, CorpseState::valid)
            && self.wear.unsigned_abs() < 1000
            && self.carried_damage <= i32::MAX as u32
            && self.burnt <= i32::MAX as u32
            && (self.burnt == 0 || self.corpse.is_none())
            && self
                .cuffs
                .as_ref()
                .map_or(true, |c| c.remaining <= i32::MAX as u32)
    }

    /// Whether this record, or that of its magazine, holds what only the
    /// rules of the burning fire know.
    pub(crate) fn singed(&self) -> bool {
        self.burnt > 0 || self.magazine.as_ref().is_some_and(|m| m.burnt > 0)
    }

    /// Whether this record carries any `ITEMS_IMPORT_STATE` (`I20`) fields.
    pub(crate) fn carries_import_state(&self) -> bool {
        !self.components.is_empty()
            || self.recipe_charges > 0
            || self.irradiation > 0
            || !self.techniques.is_empty()
            || self.light.is_some()
            || self.snip_id.is_some()
            || self.frequency != 0
            || self.bonuses.is_some()
    }
}

/// A dead body at the time of the BN save.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CorpseState {
    pub monster: String,
    /// Seconds since the death.
    pub age: u32,
    /// Accumulated rot in equivalent seconds at 18°C.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rot: u32,
    /// Raw BN item damage, 0 to 4000. A pulped body has all of it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage: u32,
    /// How long fire has fed on the body.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub burnt: u32,
    /// The BN item tags among [`CorpseState::MARKS`].
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub marks: BTreeSet<String>,
    /// BN's `remaining_water`, which its water extraction implant writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_left: Option<u16>,
}

impl CorpseState {
    pub const MAX_DAMAGE: u32 = 4000;
    /// The tags that decide whether a body rises and how much of it is left.
    pub const MARKS: [&'static str; 8] = [
        "FIELD_DRESS",
        "FIELD_DRESS_FAILED",
        "GIBBED",
        "PULPED",
        "QUARTERED",
        "REVIVE_SPECIAL",
        "SKINNED",
        "BLED",
    ];

    pub fn valid(&self) -> bool {
        !self.monster.is_empty()
            && self.damage <= Self::MAX_DAMAGE
            && self.rot <= i32::MAX as u32
            && self.burnt <= i32::MAX as u32
            && self.marks.iter().all(|m| Self::MARKS.contains(&m.as_str()))
    }

    pub fn marked(&self, mark: &str) -> bool {
        self.marks.contains(mark)
    }

    pub fn pulped(&self) -> bool {
        self.damage >= Self::MAX_DAMAGE || self.marked("PULPED")
    }

    /// BN's item::damage_level(4), from 0 for a sound body to 4.
    pub fn damage_level(&self) -> u8 {
        match self.damage.min(Self::MAX_DAMAGE) {
            0 => 0,
            n => (3 * (n - 1) / (Self::MAX_DAMAGE - 1) + 1) as u8,
        }
    }

    /// What cutting has left of a body of this weight or volume.
    pub fn share(&self, whole: u64) -> u64 {
        let part = |n: u64, marks: &[&str], (num, den): (u64, u64)| {
            if marks.iter().any(|mark| self.marked(mark)) {
                n / den * num + n % den * num / den
            } else {
                n
            }
        };
        let n = part(whole, &["FIELD_DRESS", "FIELD_DRESS_FAILED"], (3, 4));
        let n = part(n, &["QUARTERED"], (1, 4));
        let n = part(n, &["GIBBED"], (17, 20));
        part(n, &["SKINNED"], (17, 20))
    }
}

/// The state BN's monster::to_item gives one inactive robot item. A robot
/// at full health, without a name and not a pet has none.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RobotItemState {
    /// Raw BN item damage, 0 to 4000, from the robot's lost health.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage: u32,
    /// The `item_label` item variable: the robot's unique name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The SPAWN_FRIENDLY item tag of a robot that was a pet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub friendly: bool,
    /// A forced hostile spawn takes precedence over a pet's mark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hostile: bool,
    /// Active, radio-controlled and overridden items need their own use path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unavailable: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl RobotItemState {
    /// BN's item damage limit.
    pub const MAX_DAMAGE: u32 = 4000;

    /// The state, or None when it holds nothing.
    pub fn nonempty(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }

    /// Damage within BN's range, and a label that a menu can show.
    pub fn valid(&self) -> bool {
        *self != Self::default()
            && self.damage <= Self::MAX_DAMAGE
            && self.label.as_deref().map_or(true, |s| {
                !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
            })
    }
}

/// BN keeps the old simple lists and newer inline groups in different
/// fields. A child supplying a list can still inherit an inline group.
pub(super) fn normalize(row: &mut Value) -> Result<()> {
    if let Some(value) = row.get_mut("addictions").filter(|v| v.is_object()) {
        *value = Value::Array(vec![value.take()]);
    }
    if let Some(value) = row.get_mut("items") {
        let items = value.as_object_mut().context("invalid profession items")?;
        for key in ["both", "male", "female"] {
            if items.get(key).is_some_and(Value::is_array) {
                let list = items.remove(key).expect("present");
                items.insert(format!("legacy_{key}"), list);
            }
        }
    }
    Ok(())
}

fn ordered_strings(value: &Value) -> Result<Vec<String>> {
    if let Some(name) = value.as_str() {
        return Ok(vec![name.into()]);
    }
    Ok(serde_json::from_value(value.clone())?)
}

pub(super) fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    if let (Some(p), Some(c)) = (parent.get("items"), child.get_mut("items")) {
        optional::fill_missing(p, c)?;
    }
    // Extend and delete apply to this revision alone. Resolve field edits
    // before descendants inherit the resulting lists, preserving list order.
    let mut clean = parent.clone();
    let object = clean
        .as_object_mut()
        .context("invalid character template")?;
    object.remove("extend");
    object.remove("delete");
    let inherit_addictions = child["type"] == "profession" && child.get("addictions").is_none();
    optional::fill_missing(&clean, child)?;
    if inherit_addictions {
        let add = child["extend"].get("addictions");
        let remove = child["delete"].get("addictions");
        if add.is_some() || remove.is_some() {
            let mut entries = child["addictions"].as_array().cloned().unwrap_or_default();
            if let Some(extra) = add {
                entries.extend(
                    extra
                        .as_array()
                        .map_or(std::slice::from_ref(extra), Vec::as_slice)
                        .iter()
                        .cloned(),
                );
            }
            if let Some(deleted) = remove {
                let exclude = crate::catalog::string_set(deleted)?;
                entries.retain(|entry| {
                    !entry["type"]
                        .as_str()
                        .is_some_and(|id| exclude.contains(id))
                });
            }
            child["addictions"] = Value::Array(entries);
        }
    }
    for field in [
        "professions",
        "perks",
        "traits",
        "allowed_locs",
        "flags",
        "forbidden_traits",
        "forced_traits",
        "allowed_traits",
        "bionics",
        "forced_bionics",
        "forbidden_bionics",
        "forbidden_spells",
        "types",
        "cancels",
        "changes_to",
        "prereqs",
    ] {
        let add = child["extend"].get(field);
        let remove = child["delete"].get(field);
        if add.is_none() && remove.is_none() {
            continue;
        }
        let mut values: Vec<String> = child
            .get(field)
            .map(ordered_strings)
            .transpose()?
            .unwrap_or_default();
        if let Some(extra) = add {
            for name in ordered_strings(extra)? {
                if !values.contains(&name) {
                    values.push(name);
                }
            }
        }
        if let Some(deleted) = remove {
            let exclude = crate::catalog::string_set(deleted)?;
            values.retain(|v| !exclude.contains(v));
        }
        child[field] = serde_json::to_value(values)?;
    }
    let (add, remove) = (child["extend"].get("spells"), child["delete"].get("spells"));
    if add.is_some() || remove.is_some() {
        if child["type"] == "scenario" {
            let mut values: Vec<String> = child
                .get("spells")
                .map(ordered_strings)
                .transpose()?
                .unwrap_or_default();
            if let Some(extra) = add {
                for name in ordered_strings(extra)? {
                    if !values.contains(&name) {
                        values.push(name);
                    }
                }
            }
            if let Some(deleted) = remove {
                let exclude = crate::catalog::string_set(deleted)?;
                values.retain(|v| !exclude.contains(v));
            }
            child["spells"] = serde_json::to_value(values)?;
        } else if child["type"] == "profession" {
            let mut entries = child["spells"].as_array().cloned().unwrap_or_default();
            if let Some(extra) = add {
                entries.extend(
                    extra
                        .as_array()
                        .map_or(std::slice::from_ref(extra), Vec::as_slice)
                        .iter()
                        .cloned(),
                );
            }
            if let Some(deleted) = remove {
                let exclude: BTreeSet<String> = deleted
                    .as_array()
                    .map_or(std::slice::from_ref(deleted), Vec::as_slice)
                    .iter()
                    .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
                    .map(str::to_owned)
                    .collect();
                entries
                    .retain(|entry| !entry["id"].as_str().is_some_and(|id| exclude.contains(id)));
            }
            child["spells"] = Value::Array(entries);
        }
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
struct Condition {
    #[serde(default)]
    present: BTreeSet<String>,
    #[serde(default)]
    absent: BTreeSet<String>,
}

impl Condition {
    fn matches(&self, traits: &BTreeSet<String>) -> bool {
        self.present.is_subset(traits) && self.absent.is_disjoint(traits)
    }
}

#[derive(Debug, Default)]
pub(super) struct Substitutions {
    bonuses: Vec<(Condition, Value)>,
    rules: BTreeMap<String, Vec<Replacement>>,
}

#[derive(Debug)]
struct Replacement {
    condition: Condition,
    items: Vec<(String, f64)>,
}

impl Substitutions {
    pub(super) fn add(&mut self, row: &Value) -> Result<()> {
        let item = row["item"].as_str();
        if let Some(bonus) = row.get("bonus") {
            let source = if let Some(id) = item {
                serde_json::json!({"items":[id]})
            } else {
                row.get("item_group")
                    .context("missing bonus source")?
                    .clone()
            };
            self.bonuses
                .push((serde_json::from_value(bonus.clone())?, source));
        }
        for entry in row["sub"].as_array().into_iter().flatten() {
            let old = item
                .or_else(|| entry["item"].as_str())
                .context("missing substitution target")?;
            let mut condition: Condition = serde_json::from_value(entry.clone())?;
            if let Some(id) = row["trait"].as_str() {
                condition.present.insert(id.into());
            }
            let mut items = Vec::new();
            for value in entry["new"]
                .as_array()
                .context("missing substitution items")?
            {
                let id = value
                    .as_str()
                    .or_else(|| value["item"].as_str())
                    .context("missing replacement id")?;
                let ratio = if value.is_string() {
                    1.0
                } else {
                    value["ratio"]
                        .as_f64()
                        .context("missing replacement ratio")?
                };
                ensure!(ratio > 0.0, "invalid substitution ratio");
                items.push((id.into(), ratio));
            }
            ensure!(!items.is_empty(), "empty substitution for {old}");
            self.rules
                .entry(old.into())
                .or_default()
                .push(Replacement { condition, items });
        }
        Ok(())
    }
}

struct Outfit<'a> {
    catalog: &'a CharacterCatalog,
    data: &'a Catalog,
    traits: &'a BTreeSet<String>,
    group_flags: bool,
    rng: &'a mut Random,
    remaining: usize,
}

impl Outfit<'_> {
    fn range(&mut self, value: &Value) -> Result<u32> {
        if let Some(pair) = value.as_array() {
            let [lo, hi]: [u32; 2] = serde_json::from_value(Value::Array(pair.clone()))?;
            ensure!(hi >= lo, "invalid charge range");
            Ok(lo + self.rng.below(u64::from(hi - lo) + 1) as u32)
        } else {
            Ok(serde_json::from_value(value.clone())?)
        }
    }

    fn groups(&mut self, source: &Value, depth: u8) -> Result<Vec<StartingItem>> {
        ensure!(depth < 32, "outfit contents nesting too deep");
        let mut result = Vec::new();
        for (id, count, entry) in
            self.catalog
                .groups
                .outfit(source, self.rng, &mut self.remaining, self.group_flags)?
        {
            let mut item = StartingItem {
                id,
                count,
                ..Default::default()
            };
            if let Some(value) = entry.get("charges") {
                item.charges = Some(self.range(value)?);
            }
            for (key, slot) in [
                ("ammo-item", &mut item.ammo),
                ("container-item", &mut item.container),
            ] {
                if let Some(value) = entry.get(key) {
                    let name = value.as_str().context("invalid starting gear modifier")?;
                    ensure!(self.data.has_item(name), "unknown {key} {name}");
                    *slot = Some(name.to_owned());
                }
            }
            if let Some(value) = entry.get("custom-flags") {
                item.flags = serde_json::from_value(value.clone())?;
            }
            for key in ["contents-item", "contents-group"] {
                if let Some(value) = entry.get(key) {
                    for inner in value
                        .as_array()
                        .map_or(std::slice::from_ref(value), Vec::as_slice)
                    {
                        if key == "contents-item" {
                            let name = inner.as_str().context("invalid contents-item")?;
                            self.push(
                                StartingItem {
                                    id: name.to_owned(),
                                    count: 1,
                                    ..Default::default()
                                },
                                &mut item.contents,
                                depth + 1,
                            )?;
                        } else {
                            item.contents.extend(self.groups(inner, depth + 1)?);
                        }
                    }
                }
            }
            self.push(item, &mut result, depth)?;
        }
        Ok(result)
    }

    fn push(&mut self, item: StartingItem, out: &mut Vec<StartingItem>, depth: u8) -> Result<()> {
        ensure!(depth < 32, "outfit substitution cycle at {}", item.id);
        self.remaining = self.remaining.checked_sub(1).context("outfit too large")?;
        let def = self
            .data
            .item_definition(&item.id)
            .with_context(|| format!("unknown starting item {}", item.id))?;
        let replacement = self
            .catalog
            .substitutions
            .rules
            .get(&item.id)
            .and_then(|rules| rules.iter().find(|r| r.condition.matches(self.traits)));
        if let Some(rule) = replacement {
            let amount = if def.count_by_charges {
                item.charges
                    .unwrap_or(u32::from(def.default_charges))
                    .max(1)
            } else {
                1
            };
            for (id, ratio) in &rule.items {
                let target = self
                    .data
                    .item_definition(id)
                    .with_context(|| format!("unknown replacement {id}"))?;
                let units = (ratio * f64::from(amount)).round().max(1.0);
                ensure!(units <= f64::from(u32::MAX), "substitution amount overflow");
                let mut next = StartingItem {
                    id: id.clone(),
                    count: item.count,
                    ..Default::default()
                };
                if target.count_by_charges {
                    next.charges = Some(units as u32);
                } else {
                    next.count = item
                        .count
                        .checked_mul(units as u32)
                        .context("substitution count overflow")?;
                }
                self.push(next, out, depth + 1)?;
            }
        } else {
            out.push(item);
        }
        Ok(())
    }
}

impl CharacterCatalog {
    pub(super) fn starting_items(
        &self,
        data: &Catalog,
        job: &Profession,
        options: &CharacterOptions,
        traits: &BTreeSet<String>,
        rng: &mut Random,
    ) -> Result<Vec<StartingItem>> {
        let mut outfit = Outfit {
            catalog: self,
            data,
            traits,
            group_flags: options.map_start,
            rng,
            remaining: usize::from(u16::MAX),
        };
        let mut result = Vec::new();
        let sex = if options.female { "female" } else { "male" };
        for key in ["both", sex] {
            if let Some(list) = job.items.get(&format!("legacy_{key}")) {
                for entry in list.as_array().context("expected legacy items")? {
                    let name = entry
                        .as_str()
                        .or_else(|| entry[0].as_str())
                        .context("invalid legacy item")?;
                    outfit.push(
                        StartingItem {
                            id: name.into(),
                            count: 1,
                            ..Default::default()
                        },
                        &mut result,
                        0,
                    )?;
                }
            }
        }
        for key in ["both", sex] {
            if let Some(source) = job.items.get(key) {
                result.extend(outfit.groups(source, 0)?);
            }
        }
        for (condition, source) in &self.substitutions.bonuses {
            if condition.matches(traits)
                && !source["items"][0]
                    .as_str()
                    .is_some_and(|id| job.no_bonus.contains(id))
            {
                result.extend(outfit.groups(source, 0)?);
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Scenario `copy-from` inheritance applies `extend` and `delete` to
    /// `bionics`, `forced_bionics`, `forbidden_bionics`, `spells`, and
    /// `forbidden_spells` so mod scenario extensions (Aftershock/Arcana) survive (#771).
    #[test]
    fn scenario_inherit_merges_bionics_and_spells_edits() {
        let parent = json!({
            "type": "scenario",
            "id": "cyberpunk",
            "bionics": ["bio_faraday", "bio_old"],
            "forced_bionics": ["bio_power_storage"],
            "forbidden_bionics": ["bio_bad"],
            "spells": ["spell_base", "spell_drop"],
            "forbidden_spells": ["spell_ban_a"]
        });
        let mut child = json!({
            "type": "scenario",
            "id": "cyberpunk",
            "copy-from": "cyberpunk",
            "extend": {
                "bionics": ["afs_bio_skullgun"],
                "forced_bionics": ["bio_extra_forced"],
                "forbidden_bionics": ["bio_bad_2"],
                "spells": ["spell_added"],
                "forbidden_spells": ["spell_ban_b"]
            },
            "delete": {
                "bionics": ["bio_old"],
                "spells": ["spell_drop"]
            }
        });
        inherit(&parent, &mut child).unwrap();
        assert_eq!(child["bionics"], json!(["bio_faraday", "afs_bio_skullgun"]));
        assert_eq!(
            child["forced_bionics"],
            json!(["bio_power_storage", "bio_extra_forced"])
        );
        assert_eq!(child["forbidden_bionics"], json!(["bio_bad", "bio_bad_2"]));
        assert_eq!(child["spells"], json!(["spell_base", "spell_added"]));
        assert_eq!(
            child["forbidden_spells"],
            json!(["spell_ban_a", "spell_ban_b"])
        );
    }
}
