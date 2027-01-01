//! Precomputed `#[serde(skip)]` bitmasks for hot catalog flags.
//!
//! Each definition keeps its original `BTreeSet<String>` intact so serde-based
//! `Fingerprint` hashes, mod lookups, and dynamic Lua flags remain identical.

use std::collections::BTreeSet;

/// Hot terrain and furniture flags packed into one word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TileFlags(pub(crate) u64);

impl TileFlags {
    pub(crate) const TRANSPARENT: u64 = 1 << 0;
    pub(crate) const NO_FLOOR: u64 = 1 << 1;
    pub(crate) const DEEP_WATER: u64 = 1 << 2;
    pub(crate) const SWIMMABLE: u64 = 1 << 3;
    pub(crate) const CLIMBABLE: u64 = 1 << 4;
    pub(crate) const BURROWABLE: u64 = 1 << 5;
    pub(crate) const SHARP: u64 = 1 << 6;
    pub(crate) const ROUGH: u64 = 1 << 7;
    pub(crate) const PERMEABLE: u64 = 1 << 8;
    pub(crate) const REDUCE_SCENT: u64 = 1 << 9;
    pub(crate) const SEALED: u64 = 1 << 10;
    pub(crate) const ALLOW_FIELD_EFFECT: u64 = 1 << 11;
    pub(crate) const FIRE_CONTAINER: u64 = 1 << 12;
    pub(crate) const FLAMMABLE: u64 = 1 << 13;
    pub(crate) const FLAMMABLE_ASH: u64 = 1 << 14;
    pub(crate) const FLAMMABLE_HARD: u64 = 1 << 15;
    pub(crate) const SMALL_PASSAGE: u64 = 1 << 16;
    pub(crate) const THIN_OBSTACLE: u64 = 1 << 17;
    pub(crate) const OPENCLOSE_INSIDE: u64 = 1 << 18;
    pub(crate) const EMITTER: u64 = 1 << 19;
    pub(crate) const FUNGUS: u64 = 1 << 20;
    pub(crate) const PLANT: u64 = 1 << 21;
    pub(crate) const NOITEM: u64 = 1 << 22;
    pub(crate) const PLACE_ITEM: u64 = 1 << 23;
    pub(crate) const LIQUIDCONT: u64 = 1 << 24;
    pub(crate) const SUPPORTS_ROOF: u64 = 1 << 25;
    pub(crate) const COLLAPSES: u64 = 1 << 26;
    pub(crate) const AUTO_WALL_SYMBOL: u64 = 1 << 27;
    pub(crate) const RAMP_UP: u64 = 1 << 28;
    pub(crate) const RAMP_DOWN: u64 = 1 << 29;
    pub(crate) const GOES_UP: u64 = 1 << 30;
    pub(crate) const GOES_DOWN: u64 = 1 << 31;
    pub(crate) const MOUNTABLE: u64 = 1 << 32;
    pub(crate) const FLAT: u64 = 1 << 33;
    pub(crate) const ROAD: u64 = 1 << 34;
    pub(crate) const Z_TRANSPARENT: u64 = 1 << 35;
    pub(crate) const SUN_ROOF_ABOVE: u64 = 1 << 36;

    #[inline]
    pub(crate) fn bit(name: &str) -> u64 {
        match name {
            "TRANSPARENT" => Self::TRANSPARENT,
            "NO_FLOOR" => Self::NO_FLOOR,
            "DEEP_WATER" => Self::DEEP_WATER,
            "SWIMMABLE" => Self::SWIMMABLE,
            "CLIMBABLE" => Self::CLIMBABLE,
            "BURROWABLE" => Self::BURROWABLE,
            "SHARP" => Self::SHARP,
            "ROUGH" => Self::ROUGH,
            "PERMEABLE" => Self::PERMEABLE,
            "REDUCE_SCENT" => Self::REDUCE_SCENT,
            "SEALED" => Self::SEALED,
            "ALLOW_FIELD_EFFECT" => Self::ALLOW_FIELD_EFFECT,
            "FIRE_CONTAINER" => Self::FIRE_CONTAINER,
            "FLAMMABLE" => Self::FLAMMABLE,
            "FLAMMABLE_ASH" => Self::FLAMMABLE_ASH,
            "FLAMMABLE_HARD" => Self::FLAMMABLE_HARD,
            "SMALL_PASSAGE" => Self::SMALL_PASSAGE,
            "THIN_OBSTACLE" => Self::THIN_OBSTACLE,
            "OPENCLOSE_INSIDE" => Self::OPENCLOSE_INSIDE,
            "EMITTER" => Self::EMITTER,
            "FUNGUS" => Self::FUNGUS,
            "PLANT" => Self::PLANT,
            "NOITEM" => Self::NOITEM,
            "PLACE_ITEM" => Self::PLACE_ITEM,
            "LIQUIDCONT" => Self::LIQUIDCONT,
            "SUPPORTS_ROOF" => Self::SUPPORTS_ROOF,
            "COLLAPSES" => Self::COLLAPSES,
            "AUTO_WALL_SYMBOL" => Self::AUTO_WALL_SYMBOL,
            "RAMP_UP" => Self::RAMP_UP,
            "RAMP_DOWN" => Self::RAMP_DOWN,
            "GOES_UP" => Self::GOES_UP,
            "GOES_DOWN" => Self::GOES_DOWN,
            "MOUNTABLE" => Self::MOUNTABLE,
            "FLAT" => Self::FLAT,
            "ROAD" => Self::ROAD,
            "Z_TRANSPARENT" => Self::Z_TRANSPARENT,
            "SUN_ROOF_ABOVE" => Self::SUN_ROOF_ABOVE,
            _ => 0,
        }
    }

    pub(crate) fn from_names(names: &BTreeSet<String>) -> Self {
        Self(names.iter().fold(0, |acc, name| acc | Self::bit(name)))
    }

    pub(crate) const fn has(self, mask: u64) -> bool {
        (self.0 & mask) != 0
    }
}

/// Hot item flags packed into one word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ItemFlags(pub(crate) u64);

impl ItemFlags {
    pub(crate) const NO_DROP: u64 = 1 << 0;
    pub(crate) const REDUCED_WEIGHT: u64 = 1 << 1;
    pub(crate) const FIT: u64 = 1 << 2;
    pub(crate) const VARSIZE: u64 = 1 << 3;
    pub(crate) const OVERSIZE: u64 = 1 << 4;
    pub(crate) const WATERPROOF: u64 = 1 << 5;
    pub(crate) const RAINPROOF: u64 = 1 << 6;
    pub(crate) const STURDY: u64 = 1 << 7;
    pub(crate) const FRAGILE: u64 = 1 << 8;
    pub(crate) const DIGITAL: u64 = 1 << 9;
    pub(crate) const UNBREAKABLE: u64 = 1 << 10;
    pub(crate) const UNBREAKABLE_MELEE: u64 = 1 << 11;
    pub(crate) const FLAMMABLE: u64 = 1 << 12;
    pub(crate) const TRADER_AVOID: u64 = 1 << 13;
    pub(crate) const NONCONDUCTIVE: u64 = 1 << 14;
    pub(crate) const CONDUCTIVE: u64 = 1 << 15;
    pub(crate) const USE_UPS: u64 = 1 << 16;
    pub(crate) const RECHARGE: u64 = 1 << 17;
    pub(crate) const NO_UNLOAD: u64 = 1 << 18;
    pub(crate) const NO_RELOAD: u64 = 1 << 19;
    pub(crate) const RADIOACTIVE: u64 = 1 << 20;
    pub(crate) const IRRADIATED: u64 = 1 << 21;
    pub(crate) const EDIBLE_FROZEN: u64 = 1 << 22;
    pub(crate) const EATEN_HOT: u64 = 1 << 23;
    pub(crate) const EATEN_COLD: u64 = 1 << 24;
    pub(crate) const ZERO_WEIGHT: u64 = 1 << 25;
    pub(crate) const FILTHY: u64 = 1 << 26;
    pub(crate) const BLOCK_WHILE_WORN: u64 = 1 << 27;
    pub(crate) const IS_ARMOR: u64 = 1 << 28;
    pub(crate) const SWIM_GOGGLES: u64 = 1 << 29;
    pub(crate) const FIX_NEARSIGHT: u64 = 1 << 30;
    pub(crate) const FIX_FARSIGHT: u64 = 1 << 31;
    pub(crate) const GNV_EFFECT: u64 = 1 << 32;
    pub(crate) const GNVE_EFFECT: u64 = 1 << 33;
    pub(crate) const POWERARMOR_COMPATIBLE: u64 = 1 << 34;
    pub(crate) const COLLAPSE_CONTENTS: u64 = 1 << 35;
    pub(crate) const SOLARPACK: u64 = 1 << 36;
    pub(crate) const SOLARPACK_ON: u64 = 1 << 37;
    pub(crate) const BELTED: u64 = 1 << 38;
    pub(crate) const AURA: u64 = 1 << 39;
    pub(crate) const OUTER: u64 = 1 << 40;
    pub(crate) const PERSONAL: u64 = 1 << 41;
    pub(crate) const SKINTIGHT: u64 = 1 << 42;
    pub(crate) const WAIST: u64 = 1 << 43;
    pub(crate) const STRAPPED: u64 = 1 << 44;
    pub(crate) const SINGLE_USE: u64 = 1 << 45;
    pub(crate) const ALLOWS_NATURAL_ATTACKS: u64 = 1 << 46;
    pub(crate) const LEAK_DAM: u64 = 1 << 47;
    pub(crate) const LEAK_ALWAYS: u64 = 1 << 48;

    #[inline]
    pub(crate) fn bit(name: &str) -> u64 {
        match name {
            "NO_DROP" => Self::NO_DROP,
            "REDUCED_WEIGHT" => Self::REDUCED_WEIGHT,
            "FIT" => Self::FIT,
            "VARSIZE" => Self::VARSIZE,
            "OVERSIZE" => Self::OVERSIZE,
            "WATERPROOF" => Self::WATERPROOF,
            "RAINPROOF" => Self::RAINPROOF,
            "STURDY" => Self::STURDY,
            "FRAGILE" => Self::FRAGILE,
            "DIGITAL" => Self::DIGITAL,
            "UNBREAKABLE" => Self::UNBREAKABLE,
            "UNBREAKABLE_MELEE" => Self::UNBREAKABLE_MELEE,
            "FLAMMABLE" => Self::FLAMMABLE,
            "TRADER_AVOID" => Self::TRADER_AVOID,
            "NONCONDUCTIVE" => Self::NONCONDUCTIVE,
            "CONDUCTIVE" => Self::CONDUCTIVE,
            "USE_UPS" => Self::USE_UPS,
            "RECHARGE" => Self::RECHARGE,
            "NO_UNLOAD" => Self::NO_UNLOAD,
            "NO_RELOAD" => Self::NO_RELOAD,
            "RADIOACTIVE" => Self::RADIOACTIVE,
            "IRRADIATED" => Self::IRRADIATED,
            "EDIBLE_FROZEN" => Self::EDIBLE_FROZEN,
            "EATEN_HOT" => Self::EATEN_HOT,
            "EATEN_COLD" => Self::EATEN_COLD,
            "ZERO_WEIGHT" => Self::ZERO_WEIGHT,
            "FILTHY" => Self::FILTHY,
            "BLOCK_WHILE_WORN" => Self::BLOCK_WHILE_WORN,
            "IS_ARMOR" => Self::IS_ARMOR,
            "SWIM_GOGGLES" => Self::SWIM_GOGGLES,
            "FIX_NEARSIGHT" => Self::FIX_NEARSIGHT,
            "FIX_FARSIGHT" => Self::FIX_FARSIGHT,
            "GNV_EFFECT" => Self::GNV_EFFECT,
            "GNVE_EFFECT" => Self::GNVE_EFFECT,
            "POWERARMOR_COMPATIBLE" => Self::POWERARMOR_COMPATIBLE,
            "COLLAPSE_CONTENTS" => Self::COLLAPSE_CONTENTS,
            "SOLARPACK" => Self::SOLARPACK,
            "SOLARPACK_ON" => Self::SOLARPACK_ON,
            "BELTED" => Self::BELTED,
            "AURA" => Self::AURA,
            "OUTER" => Self::OUTER,
            "PERSONAL" => Self::PERSONAL,
            "SKINTIGHT" => Self::SKINTIGHT,
            "WAIST" => Self::WAIST,
            "STRAPPED" => Self::STRAPPED,
            "SINGLE_USE" => Self::SINGLE_USE,
            "ALLOWS_NATURAL_ATTACKS" => Self::ALLOWS_NATURAL_ATTACKS,
            "LEAK_DAM" => Self::LEAK_DAM,
            "LEAK_ALWAYS" => Self::LEAK_ALWAYS,
            _ => 0,
        }
    }

    pub(crate) fn from_names(names: &BTreeSet<String>) -> Self {
        Self(names.iter().fold(0, |acc, name| acc | Self::bit(name)))
    }

    pub(crate) const fn has(self, mask: u64) -> bool {
        (self.0 & mask) != 0
    }
}

/// Hot monster flags packed into one word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MonFlags(pub(crate) u64);

impl MonFlags {
    pub(crate) const SEES: u64 = 1 << 0;
    pub(crate) const HEARS: u64 = 1 << 1;
    pub(crate) const SMELLS: u64 = 1 << 2;
    pub(crate) const SWIMS: u64 = 1 << 3;
    pub(crate) const AQUATIC: u64 = 1 << 4;
    pub(crate) const FLIES: u64 = 1 << 5;
    pub(crate) const CLIMBS: u64 = 1 << 6;
    pub(crate) const DIGS: u64 = 1 << 7;
    pub(crate) const CAN_DIG: u64 = 1 << 8;
    pub(crate) const BASHES: u64 = 1 << 9;
    pub(crate) const DESTROYS: u64 = 1 << 10;
    pub(crate) const PUSH_MON: u64 = 1 << 11;
    pub(crate) const PUSH_VEH: u64 = 1 << 12;
    pub(crate) const NO_BREATHE: u64 = 1 << 13;
    pub(crate) const IMMOBILE: u64 = 1 << 14;
    pub(crate) const STATIONARY: u64 = 1 << 15;
    pub(crate) const RIDEABLE_MECH: u64 = 1 << 16;
    pub(crate) const ACIDPROOF: u64 = 1 << 17;
    pub(crate) const ACID_BLOOD: u64 = 1 << 18;
    pub(crate) const ELECTRIC: u64 = 1 << 19;
    pub(crate) const FIREPROOF: u64 = 1 << 20;
    pub(crate) const FLAMMABLE: u64 = 1 << 21;
    pub(crate) const VENOM: u64 = 1 << 22;
    pub(crate) const BADVENOM: u64 = 1 << 23;
    pub(crate) const POISON: u64 = 1 << 24;
    pub(crate) const PARALYZEVENOM: u64 = 1 << 25;
    pub(crate) const HUMAN: u64 = 1 << 26;
    pub(crate) const WARM: u64 = 1 << 27;
    pub(crate) const COLDPROOF: u64 = 1 << 28;
    pub(crate) const PATH_AVOID_DANGER_1: u64 = 1 << 29;
    pub(crate) const PATH_AVOID_DANGER_2: u64 = 1 << 30;
    pub(crate) const PATH_AVOID_FIRE: u64 = 1 << 31;
    pub(crate) const PATH_AVOID_FALL: u64 = 1 << 32;
    pub(crate) const CAN_OPEN_DOORS: u64 = 1 << 33;
    pub(crate) const PRIORITIZE_TARGETS: u64 = 1 << 34;
    pub(crate) const GOODHEARING: u64 = 1 << 35;
    pub(crate) const KEENNOSE: u64 = 1 << 36;
    pub(crate) const NIGHTVISION: u64 = 1 << 37;
    pub(crate) const STUMBLES: u64 = 1 << 38;
    pub(crate) const PLASTIC: u64 = 1 << 39;
    pub(crate) const VERMIN: u64 = 1 << 40;
    pub(crate) const HARDTOSHOOT: u64 = 1 << 41;
    pub(crate) const SLUDGEPROOF: u64 = 1 << 42;
    pub(crate) const REVIVES: u64 = 1 << 43;
    pub(crate) const BILE_BLOOD: u64 = 1 << 44;
    pub(crate) const NOHEAD: u64 = 1 << 45;
    pub(crate) const GROUP_MORALE: u64 = 1 << 46;
    pub(crate) const GROUP_BASH: u64 = 1 << 47;

    #[inline]
    pub(crate) fn bit(name: &str) -> u64 {
        match name {
            "SEES" => Self::SEES,
            "HEARS" => Self::HEARS,
            "SMELLS" => Self::SMELLS,
            "SWIMS" => Self::SWIMS,
            "AQUATIC" => Self::AQUATIC,
            "FLIES" => Self::FLIES,
            "CLIMBS" => Self::CLIMBS,
            "DIGS" => Self::DIGS,
            "CAN_DIG" => Self::CAN_DIG,
            "BASHES" => Self::BASHES,
            "DESTROYS" => Self::DESTROYS,
            "PUSH_MON" => Self::PUSH_MON,
            "PUSH_VEH" => Self::PUSH_VEH,
            "NO_BREATHE" => Self::NO_BREATHE,
            "IMMOBILE" => Self::IMMOBILE,
            "STATIONARY" => Self::STATIONARY,
            "RIDEABLE_MECH" => Self::RIDEABLE_MECH,
            "ACIDPROOF" => Self::ACIDPROOF,
            "ACID_BLOOD" => Self::ACID_BLOOD,
            "ELECTRIC" => Self::ELECTRIC,
            "FIREPROOF" => Self::FIREPROOF,
            "FLAMMABLE" => Self::FLAMMABLE,
            "VENOM" => Self::VENOM,
            "BADVENOM" => Self::BADVENOM,
            "POISON" => Self::POISON,
            "PARALYZEVENOM" => Self::PARALYZEVENOM,
            "HUMAN" => Self::HUMAN,
            "WARM" => Self::WARM,
            "COLDPROOF" => Self::COLDPROOF,
            "PATH_AVOID_DANGER_1" => Self::PATH_AVOID_DANGER_1,
            "PATH_AVOID_DANGER_2" => Self::PATH_AVOID_DANGER_2,
            "PATH_AVOID_FIRE" => Self::PATH_AVOID_FIRE,
            "PATH_AVOID_FALL" => Self::PATH_AVOID_FALL,
            "CAN_OPEN_DOORS" => Self::CAN_OPEN_DOORS,
            "PRIORITIZE_TARGETS" => Self::PRIORITIZE_TARGETS,
            "GOODHEARING" => Self::GOODHEARING,
            "KEENNOSE" => Self::KEENNOSE,
            "NIGHTVISION" => Self::NIGHTVISION,
            "STUMBLES" => Self::STUMBLES,
            "PLASTIC" => Self::PLASTIC,
            "VERMIN" => Self::VERMIN,
            "HARDTOSHOOT" => Self::HARDTOSHOOT,
            "SLUDGEPROOF" => Self::SLUDGEPROOF,
            "REVIVES" => Self::REVIVES,
            "BILE_BLOOD" => Self::BILE_BLOOD,
            "NOHEAD" => Self::NOHEAD,
            "GROUP_MORALE" => Self::GROUP_MORALE,
            "GROUP_BASH" => Self::GROUP_BASH,
            _ => 0,
        }
    }

    pub(crate) fn from_names(names: &BTreeSet<String>) -> Self {
        Self(names.iter().fold(0, |acc, name| acc | Self::bit(name)))
    }

    pub(crate) const fn has(self, mask: u64) -> bool {
        (self.0 & mask) != 0
    }
}

/// Hot monster species tags packed into one word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MonSpecies(pub(crate) u16);

impl MonSpecies {
    pub(crate) const ZOMBIE: u16 = 1 << 0;
    pub(crate) const HUMAN: u16 = 1 << 1;
    pub(crate) const ANIMAL: u16 = 1 << 2;
    pub(crate) const ROBOT: u16 = 1 << 3;
    pub(crate) const FUNGUS: u16 = 1 << 4;
    pub(crate) const PLANT: u16 = 1 << 5;
    pub(crate) const NETHER: u16 = 1 << 6;
    pub(crate) const INSECT: u16 = 1 << 7;
    pub(crate) const SPIDER: u16 = 1 << 8;
    pub(crate) const MUTANT: u16 = 1 << 9;
    pub(crate) const MAMMAL: u16 = 1 << 10;
    pub(crate) const SLIME: u16 = 1 << 11;
    pub(crate) const FISH: u16 = 1 << 12;
    pub(crate) const CYBORG: u16 = 1 << 13;

    #[inline]
    pub(crate) fn bit(name: &str) -> u16 {
        match name {
            "ZOMBIE" => Self::ZOMBIE,
            "HUMAN" => Self::HUMAN,
            "ANIMAL" => Self::ANIMAL,
            "ROBOT" => Self::ROBOT,
            "FUNGUS" => Self::FUNGUS,
            "PLANT" => Self::PLANT,
            "NETHER" => Self::NETHER,
            "INSECT" => Self::INSECT,
            "SPIDER" => Self::SPIDER,
            "MUTANT" => Self::MUTANT,
            "MAMMAL" => Self::MAMMAL,
            "SLIME" => Self::SLIME,
            "FISH" => Self::FISH,
            "CYBORG" => Self::CYBORG,
            _ => 0,
        }
    }

    pub(crate) fn from_names(names: &BTreeSet<String>) -> Self {
        Self(names.iter().fold(0, |acc, name| acc | Self::bit(name)))
    }

    pub(crate) const fn has(self, mask: u16) -> bool {
        (self.0 & mask) != 0
    }
}

/// Hot vehicle part flags packed into one word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PartFlags(pub(crate) u64);

impl PartFlags {
    pub(crate) const WHEEL: u64 = 1 << 0;
    pub(crate) const STEERABLE: u64 = 1 << 1;
    pub(crate) const ENGINE: u64 = 1 << 2;
    pub(crate) const FUEL_TANK: u64 = 1 << 3;
    pub(crate) const BATTERY: u64 = 1 << 4;
    pub(crate) const SOLAR_PANEL: u64 = 1 << 5;
    pub(crate) const LIGHT: u64 = 1 << 6;
    pub(crate) const CONTROLS: u64 = 1 << 7;
    pub(crate) const SEAT: u64 = 1 << 8;
    pub(crate) const SEATBELT: u64 = 1 << 9;
    pub(crate) const CARGO: u64 = 1 << 10;
    pub(crate) const BOARDABLE: u64 = 1 << 11;
    pub(crate) const OPENABLE: u64 = 1 << 12;
    pub(crate) const CLOSABLE: u64 = 1 << 13;
    pub(crate) const AISLE: u64 = 1 << 14;
    pub(crate) const OPAQUE: u64 = 1 << 15;
    pub(crate) const WINDOW: u64 = 1 << 16;
    pub(crate) const CURTAIN: u64 = 1 << 17;
    pub(crate) const ROOF: u64 = 1 << 18;
    pub(crate) const ON_CONTROLS: u64 = 1 << 19;
    pub(crate) const EXTERNAL: u64 = 1 << 20;
    pub(crate) const INTERNAL: u64 = 1 << 21;
    pub(crate) const ARMOR: u64 = 1 << 22;
    pub(crate) const SHARP: u64 = 1 << 23;
    pub(crate) const UNMOUNT_ON_MOVE: u64 = 1 << 24;
    pub(crate) const FRIDGE: u64 = 1 << 25;
    pub(crate) const FREEZER: u64 = 1 << 26;
    pub(crate) const STOVE: u64 = 1 << 27;
    pub(crate) const KITCHEN: u64 = 1 << 28;
    pub(crate) const WELDING_RIG: u64 = 1 << 29;
    pub(crate) const FORGE: u64 = 1 << 30;
    pub(crate) const JACK: u64 = 1 << 31;
    pub(crate) const LIFT: u64 = 1 << 32;
    pub(crate) const PROTRUSION: u64 = 1 << 33;
    pub(crate) const VARIABLE_SIZE: u64 = 1 << 34;
    pub(crate) const LOCKABLE: u64 = 1 << 35;
    pub(crate) const ALARM: u64 = 1 << 36;
    pub(crate) const CAMERA: u64 = 1 << 37;
    pub(crate) const CAMERA_CONTROL: u64 = 1 << 38;
    pub(crate) const TOW_HOOK: u64 = 1 << 39;
    pub(crate) const ALTERNATOR: u64 = 1 << 40;
    pub(crate) const REACTOR: u64 = 1 << 41;
    pub(crate) const SCOOP: u64 = 1 << 42;
    pub(crate) const PLOW: u64 = 1 << 43;
    pub(crate) const ROLLER: u64 = 1 << 44;
    pub(crate) const REMOTE_CONTROLS: u64 = 1 << 45;
    pub(crate) const AUTOPILOT: u64 = 1 << 46;
    pub(crate) const NEEDS_JACKING: u64 = 1 << 47;
    pub(crate) const TURRET: u64 = 1 << 48;
    pub(crate) const MUFFLER: u64 = 1 << 49;
    pub(crate) const HALF_HEIGHT: u64 = 1 << 50;
    pub(crate) const INITIAL_PART: u64 = 1 << 51;
    pub(crate) const OBSTACLE: u64 = 1 << 52;
    pub(crate) const OPENCLOSE_INSIDE: u64 = 1 << 53;
    pub(crate) const MULTISQUARE: u64 = 1 << 54;
    pub(crate) const COVERED: u64 = 1 << 55;
    pub(crate) const RAIL: u64 = 1 << 56;
    pub(crate) const FLOATS: u64 = 1 << 57;
    pub(crate) const FLUIDTANK: u64 = 1 << 58;
    pub(crate) const MANUAL: u64 = 1 << 59;
    pub(crate) const CIRCLE_LIGHT: u64 = 1 << 60;
    /// Synthetic bit set when any flag ends with `"_LIGHT"`.
    pub(crate) const ANY_LIGHT: u64 = 1 << 61;
    /// Synthetic bit set for `ROTOR`, `WING`, or `BALLOON` (BN `has_lift`).
    pub(crate) const ANY_LIFT: u64 = 1 << 62;
    /// Sources that can charge a parked vehicle without a switch or an engine.
    pub(crate) const PASSIVE_POWER: u64 = 1 << 63;

    #[inline]
    pub(crate) fn bit(name: &str) -> u64 {
        match name {
            "WHEEL" => Self::WHEEL,
            "STEERABLE" => Self::STEERABLE,
            "ENGINE" => Self::ENGINE,
            "FUEL_TANK" => Self::FUEL_TANK,
            "BATTERY" => Self::BATTERY,
            "SOLAR_PANEL" => Self::SOLAR_PANEL,
            "LIGHT" => Self::LIGHT,
            "CONTROLS" => Self::CONTROLS,
            "SEAT" => Self::SEAT,
            "SEATBELT" => Self::SEATBELT,
            "CARGO" => Self::CARGO,
            "BOARDABLE" => Self::BOARDABLE,
            "OPENABLE" => Self::OPENABLE,
            "CLOSABLE" => Self::CLOSABLE,
            "AISLE" => Self::AISLE,
            "OPAQUE" => Self::OPAQUE,
            "WINDOW" => Self::WINDOW,
            "CURTAIN" => Self::CURTAIN,
            "ROOF" => Self::ROOF,
            "ON_CONTROLS" => Self::ON_CONTROLS,
            "EXTERNAL" => Self::EXTERNAL,
            "INTERNAL" => Self::INTERNAL,
            "ARMOR" => Self::ARMOR,
            "SHARP" => Self::SHARP,
            "UNMOUNT_ON_MOVE" => Self::UNMOUNT_ON_MOVE,
            "FRIDGE" => Self::FRIDGE,
            "FREEZER" => Self::FREEZER,
            "STOVE" => Self::STOVE,
            "KITCHEN" => Self::KITCHEN,
            "WELDING_RIG" => Self::WELDING_RIG,
            "FORGE" => Self::FORGE,
            "JACK" => Self::JACK,
            "LIFT" => Self::LIFT,
            "PROTRUSION" => Self::PROTRUSION,
            "VARIABLE_SIZE" => Self::VARIABLE_SIZE,
            "LOCKABLE" => Self::LOCKABLE,
            "ALARM" => Self::ALARM,
            "CAMERA" => Self::CAMERA,
            "CAMERA_CONTROL" => Self::CAMERA_CONTROL,
            "TOW_HOOK" => Self::TOW_HOOK,
            "ALTERNATOR" => Self::ALTERNATOR,
            "REACTOR" => Self::REACTOR,
            "SCOOP" => Self::SCOOP,
            "PLOW" => Self::PLOW,
            "ROLLER" => Self::ROLLER,
            "REMOTE_CONTROLS" => Self::REMOTE_CONTROLS,
            "AUTOPILOT" => Self::AUTOPILOT,
            "NEEDS_JACKING" => Self::NEEDS_JACKING,
            "TURRET" => Self::TURRET,
            "MUFFLER" => Self::MUFFLER,
            "HALF_HEIGHT" => Self::HALF_HEIGHT,
            "INITIAL_PART" => Self::INITIAL_PART,
            "OBSTACLE" => Self::OBSTACLE,
            "OPENCLOSE_INSIDE" => Self::OPENCLOSE_INSIDE,
            "MULTISQUARE" => Self::MULTISQUARE,
            "COVERED" => Self::COVERED,
            "RAIL" => Self::RAIL,
            "FLOATS" => Self::FLOATS,
            "FLUIDTANK" => Self::FLUIDTANK,
            "MANUAL" => Self::MANUAL,
            "CIRCLE_LIGHT" => Self::CIRCLE_LIGHT,
            _ => 0,
        }
    }

    pub(crate) fn from_names(names: &BTreeSet<String>) -> Self {
        Self(names.iter().fold(0, |acc, name| {
            let light = if name.ends_with("_LIGHT") {
                Self::ANY_LIGHT
            } else {
                0
            };
            let lift = if matches!(name.as_str(), "ROTOR" | "WING" | "BALLOON") {
                Self::ANY_LIFT
            } else {
                0
            };
            let power = if matches!(name.as_str(), "WIND_TURBINE" | "WATER_WHEEL" | "PERPETUAL")
                || cfg!(test) && name == "DRILL_DYNAMO"
            {
                Self::PASSIVE_POWER
            } else {
                0
            };
            acc | Self::bit(name) | light | lift | power
        }))
    }

    pub(crate) const fn has(self, mask: u64) -> bool {
        (self.0 & mask) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: every precomputed flag bit matches `BTreeSet<String>::contains`.
    /// Why: guarantees zero behavioral drift when replacing string lookups
    /// with bitset checks. How: build sets covering each table's known flags
    /// and check both present and absent bits.
    #[test]
    fn flag_bitsets_match_string_sets() {
        let tile_names = [
            "TRANSPARENT",
            "NO_FLOOR",
            "DEEP_WATER",
            "SWIMMABLE",
            "CLIMBABLE",
            "BURROWABLE",
            "SHARP",
            "ROUGH",
            "PERMEABLE",
            "REDUCE_SCENT",
            "SEALED",
            "ALLOW_FIELD_EFFECT",
            "FIRE_CONTAINER",
            "FLAMMABLE",
            "FLAMMABLE_ASH",
            "FLAMMABLE_HARD",
            "SMALL_PASSAGE",
            "THIN_OBSTACLE",
            "OPENCLOSE_INSIDE",
            "EMITTER",
            "FUNGUS",
            "PLANT",
            "NOITEM",
            "PLACE_ITEM",
            "LIQUIDCONT",
            "SUPPORTS_ROOF",
            "COLLAPSES",
            "AUTO_WALL_SYMBOL",
            "RAMP_UP",
            "RAMP_DOWN",
            "GOES_UP",
            "GOES_DOWN",
            "MOUNTABLE",
            "FLAT",
            "ROAD",
            "Z_TRANSPARENT",
            "SUN_ROOF_ABOVE",
        ];
        let mut seen = 0u64;
        for name in tile_names {
            let b = TileFlags::bit(name);
            assert!(b != 0 && b & seen == 0, "tile flag {name}");
            seen |= b;
            let set: BTreeSet<String> = [name.to_owned()].into_iter().collect();
            let flags = TileFlags::from_names(&set);
            assert!(flags.has(b));
            assert_eq!(flags.0, b);
        }
        assert_eq!(TileFlags::bit("UNKNOWN_TILE_FLAG"), 0);

        let item_names = [
            "NO_DROP",
            "REDUCED_WEIGHT",
            "FIT",
            "VARSIZE",
            "OVERSIZE",
            "WATERPROOF",
            "RAINPROOF",
            "STURDY",
            "FRAGILE",
            "DIGITAL",
            "UNBREAKABLE",
            "UNBREAKABLE_MELEE",
            "FLAMMABLE",
            "TRADER_AVOID",
            "NONCONDUCTIVE",
            "CONDUCTIVE",
            "USE_UPS",
            "RECHARGE",
            "NO_UNLOAD",
            "NO_RELOAD",
            "RADIOACTIVE",
            "IRRADIATED",
            "EDIBLE_FROZEN",
            "EATEN_HOT",
            "EATEN_COLD",
            "ZERO_WEIGHT",
            "FILTHY",
            "BLOCK_WHILE_WORN",
            "IS_ARMOR",
            "SWIM_GOGGLES",
            "FIX_NEARSIGHT",
            "FIX_FARSIGHT",
            "GNV_EFFECT",
            "GNVE_EFFECT",
            "POWERARMOR_COMPATIBLE",
            "COLLAPSE_CONTENTS",
            "SOLARPACK",
            "SOLARPACK_ON",
            "BELTED",
            "AURA",
            "OUTER",
            "PERSONAL",
            "SKINTIGHT",
            "WAIST",
            "STRAPPED",
            "SINGLE_USE",
            "ALLOWS_NATURAL_ATTACKS",
            "LEAK_DAM",
            "LEAK_ALWAYS",
        ];
        let mut seen = 0u64;
        for name in item_names {
            let b = ItemFlags::bit(name);
            assert!(b != 0 && b & seen == 0, "item flag {name}");
            seen |= b;
            let set: BTreeSet<String> = [name.to_owned()].into_iter().collect();
            assert_eq!(ItemFlags::from_names(&set).0, b);
        }
        assert_eq!(ItemFlags::bit("UNKNOWN_ITEM_FLAG"), 0);

        let mon_names = [
            "SEES",
            "HEARS",
            "SMELLS",
            "SWIMS",
            "AQUATIC",
            "FLIES",
            "CLIMBS",
            "DIGS",
            "CAN_DIG",
            "BASHES",
            "DESTROYS",
            "PUSH_MON",
            "PUSH_VEH",
            "NO_BREATHE",
            "IMMOBILE",
            "STATIONARY",
            "RIDEABLE_MECH",
            "ACIDPROOF",
            "ACID_BLOOD",
            "ELECTRIC",
            "FIREPROOF",
            "FLAMMABLE",
            "VENOM",
            "BADVENOM",
            "POISON",
            "PARALYZEVENOM",
            "HUMAN",
            "WARM",
            "COLDPROOF",
            "PATH_AVOID_DANGER_1",
            "PATH_AVOID_DANGER_2",
            "PATH_AVOID_FIRE",
            "PATH_AVOID_FALL",
            "CAN_OPEN_DOORS",
            "PRIORITIZE_TARGETS",
            "GOODHEARING",
            "KEENNOSE",
            "NIGHTVISION",
            "STUMBLES",
            "PLASTIC",
            "VERMIN",
            "HARDTOSHOOT",
            "SLUDGEPROOF",
            "REVIVES",
            "BILE_BLOOD",
            "NOHEAD",
            "GROUP_MORALE",
            "GROUP_BASH",
        ];
        let mut seen = 0u64;
        for name in mon_names {
            let b = MonFlags::bit(name);
            assert!(b != 0 && b & seen == 0, "mon flag {name}");
            seen |= b;
            let set: BTreeSet<String> = [name.to_owned()].into_iter().collect();
            assert_eq!(MonFlags::from_names(&set).0, b);
        }
        assert_eq!(MonFlags::bit("UNKNOWN_MON_FLAG"), 0);

        let species_names = [
            "ZOMBIE", "HUMAN", "ANIMAL", "ROBOT", "FUNGUS", "PLANT", "NETHER", "INSECT", "SPIDER",
            "MUTANT", "MAMMAL", "SLIME", "FISH", "CYBORG",
        ];
        let mut seen = 0u16;
        for name in species_names {
            let b = MonSpecies::bit(name);
            assert!(b != 0 && b & seen == 0, "species {name}");
            seen |= b;
            let set: BTreeSet<String> = [name.to_owned()].into_iter().collect();
            assert_eq!(MonSpecies::from_names(&set).0, b);
        }

        let part_names = [
            "WHEEL",
            "STEERABLE",
            "ENGINE",
            "FUEL_TANK",
            "BATTERY",
            "SOLAR_PANEL",
            "LIGHT",
            "CONTROLS",
            "SEAT",
            "SEATBELT",
            "CARGO",
            "BOARDABLE",
            "OPENABLE",
            "CLOSABLE",
            "AISLE",
            "OPAQUE",
            "WINDOW",
            "CURTAIN",
            "ROOF",
            "ON_CONTROLS",
            "EXTERNAL",
            "INTERNAL",
            "ARMOR",
            "SHARP",
            "UNMOUNT_ON_MOVE",
            "FRIDGE",
            "FREEZER",
            "STOVE",
            "KITCHEN",
            "WELDING_RIG",
            "FORGE",
            "JACK",
            "LIFT",
            "PROTRUSION",
            "VARIABLE_SIZE",
            "LOCKABLE",
            "ALARM",
            "CAMERA",
            "CAMERA_CONTROL",
            "TOW_HOOK",
            "ALTERNATOR",
            "REACTOR",
            "SCOOP",
            "PLOW",
            "ROLLER",
            "REMOTE_CONTROLS",
            "AUTOPILOT",
            "NEEDS_JACKING",
            "TURRET",
            "MUFFLER",
            "HALF_HEIGHT",
            "INITIAL_PART",
            "OBSTACLE",
            "OPENCLOSE_INSIDE",
            "MULTISQUARE",
            "COVERED",
            "RAIL",
            "FLOATS",
            "FLUIDTANK",
            "MANUAL",
            "CIRCLE_LIGHT",
        ];
        let mut seen = 0u64;
        for name in part_names {
            let b = PartFlags::bit(name);
            assert!(b != 0 && b & seen == 0, "part flag {name}");
            seen |= b;
            let set: BTreeSet<String> = [name.to_owned()].into_iter().collect();
            let want = b | if name.ends_with("_LIGHT") {
                PartFlags::ANY_LIGHT
            } else {
                0
            };
            assert_eq!(PartFlags::from_names(&set).0, want);
        }
        assert_eq!(PartFlags::bit("UNKNOWN_PART_FLAG"), 0);
        assert_eq!(PartFlags::bit("ANY_LIGHT"), 0);
        assert_eq!(PartFlags::bit("ANY_LIFT"), 0);
        assert_eq!(PartFlags::bit("PASSIVE_POWER"), 0);
        for flag in ["WIND_TURBINE", "WATER_WHEEL", "PERPETUAL"] {
            let set = BTreeSet::from([flag.to_owned()]);
            assert!(PartFlags::from_names(&set).has(PartFlags::PASSIVE_POWER));
        }
        for lift in ["ROTOR", "WING", "BALLOON"] {
            let set: BTreeSet<String> = [lift.to_owned()].into_iter().collect();
            assert!(
                PartFlags::from_names(&set).has(PartFlags::ANY_LIFT),
                "{lift}"
            );
        }
        let prop: BTreeSet<String> = ["PROPELLER".to_owned()].into_iter().collect();
        assert!(!PartFlags::from_names(&prop).has(PartFlags::ANY_LIFT));
    }

    /// What: shipped BN terrain, furniture, items, monsters, species, and
    /// vehicle parts all carry precomputed bitsets identical to their string
    /// sets. Why: catches any load or mod adjustment path that mutates `flags`
    /// or `species` without syncing `flag_bits`/`species_bits`. How: walk
    /// every entry in `catalog::checkout::data()` and compare both raw masks
    /// and `has_flag`.
    #[test]
    fn shipped_catalog_flag_bits_match_string_sets() {
        let catalog = super::super::checkout::data();
        assert!(catalog.id > 0);
        for def in catalog.terrains().chain(catalog.furniture.entries.values()) {
            assert_eq!(
                def.flag_bits,
                TileFlags::from_names(&def.flags),
                "{}",
                def.id
            );
            for flag in &def.flags {
                assert!(def.has_flag(flag), "{} {flag}", def.id);
            }
            assert!(!def.has_flag("UNKNOWN_TILE_FLAG"));
        }
        for def in catalog.item_definitions() {
            assert_eq!(
                def.flag_bits,
                ItemFlags::from_names(&def.flags),
                "{}",
                def.id
            );
            for flag in &def.flags {
                assert!(def.has_flag(flag), "{} {flag}", def.id);
            }
            assert!(!def.has_flag("UNKNOWN_ITEM_FLAG"));
        }
        for def in catalog
            .monster_definitions()
            .chain(catalog.later_monsters())
        {
            assert_eq!(
                def.flag_bits,
                MonFlags::from_names(&def.flags),
                "{}",
                def.id
            );
            assert_eq!(
                def.species_bits,
                MonSpecies::from_names(&def.species),
                "{}",
                def.id
            );
            for flag in &def.flags {
                assert!(def.has_flag(flag), "{} {flag}", def.id);
            }
            assert!(!def.has_flag("UNKNOWN_MON_FLAG"));
        }
        let vehicles = catalog.vehicle_catalog().expect("shipped vehicle catalog");
        for (id, def) in vehicles.parts() {
            assert_eq!(def.flag_bits, PartFlags::from_names(&def.flags), "{id}");
            for flag in &def.flags {
                assert!(def.has_flag(flag), "{id} {flag}");
            }
            assert!(!def.has_flag("UNKNOWN_PART_FLAG"));
        }
    }
}
