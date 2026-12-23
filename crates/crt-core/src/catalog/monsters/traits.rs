//! What a species is like outside its combat numbers. Each group belongs to
//! the rules that read it, so a rule takes `def.traits.healing` and leaves the
//! rest alone. Traits that BN gives as flags, such as VENOM, ACIDTRAIL or
//! NIGHT_INVISIBILITY, stay in `MonsterDefinition::flags`.
//!
//! combat-attack-registry fills the groups while the catalog loads, with
//! inheritance and the triggers of the species resolved. They stay out of
//! the hash of the definition and get one of their own.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct MonsterTraits {
    pub(crate) temper: Temper,
    pub(crate) healing: Healing,
    pub(crate) remains: Remains,
    /// BN `luminance`. The brightness of its own square, 0 for none.
    pub(crate) glow: u16,
    /// BN `emit_fields`. Emission id and the seconds between two of them.
    pub(crate) emissions: BTreeMap<String, u32>,
}

/// BN trigger names, for example HURT, FRIEND_DIED or PLAYER_CLOSE. The
/// triggers of fear are in `MonsterDefinition::fear_triggers`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Temper {
    pub(crate) anger: BTreeSet<String>,
    pub(crate) placate: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Healing {
    /// BN `regenerates`, in health per second.
    pub(crate) per_second: u16,
    /// BN `regenerates_in_dark`.
    pub(crate) in_dark: bool,
    /// BN `regen_morale`.
    pub(crate) restores_morale: bool,
    /// BN `regeneration_modifiers` by effect id.
    pub(crate) modifiers: BTreeMap<String, HealingModifier>,
}

/// In thousandths, because the catalog compares and hashes its values.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct HealingModifier {
    pub(crate) base: i32,
    /// For each level of the effect after the first.
    pub(crate) scaling: i32,
}

/// The species that a body becomes.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Remains {
    pub(crate) zombify_into: Option<String>,
    pub(crate) burn_into: Option<String>,
}
