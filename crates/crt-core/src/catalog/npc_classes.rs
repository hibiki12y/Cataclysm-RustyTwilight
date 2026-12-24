//! Starting gear overrides loaded from BN `npc_class` records
//! (`worn_override`, `carry_override`, `weapon_override`).
use std::collections::BTreeMap;

use serde_json::Value;

use super::Catalog;

/// Item-group overrides that a BN `npc_class` specifies for starting gear.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NpcClassGear {
    pub worn_override: Option<String>,
    pub carry_override: Option<String>,
    pub weapon_override: Option<String>,
    /// The goods of a class that runs a shop (`shopkeeper_item_group`).
    pub shop: Option<String>,
}

impl NpcClassGear {
    /// True when the class specifies at least one override group.
    pub fn has_any(&self) -> bool {
        self.worn_override.is_some()
            || self.carry_override.is_some()
            || self.weapon_override.is_some()
    }
}

/// Extract optional override group ids from a raw `npc_class` JSON object.
pub(super) fn read(row: &Value) -> Option<(String, NpcClassGear)> {
    let id = row.get("id")?.as_str()?.to_owned();
    let opt = |key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let gear = NpcClassGear {
        worn_override: opt("worn_override"),
        carry_override: opt("carry_override"),
        weapon_override: opt("weapon_override"),
        shop: opt("shopkeeper_item_group").filter(|group| group != "EMPTY_GROUP"),
    };
    Some((id, gear))
}

impl Catalog {
    /// Look up starting-gear overrides for a BN `npc_class` id.
    pub fn npc_class_gear(&self, id: &str) -> Option<&NpcClassGear> {
        self.npc_class_gear.get(id)
    }

    /// All loaded `npc_class` starting-gear records, in deterministic id order.
    pub fn npc_class_gear_all(&self) -> &BTreeMap<String, NpcClassGear> {
        &self.npc_class_gear
    }
}
