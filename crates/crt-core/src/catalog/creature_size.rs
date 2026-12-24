//! BN's `creature_size` and the `creature_size_capacity` of a carrier.

use serde_json::Value;

use super::MonsterDefinition;

/// BN's order of sizes, `Creature::size_map`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
pub enum CreatureSize {
    Tiny,
    Small,
    Medium,
    Large,
    Huge,
}

impl CreatureSize {
    /// The hit penalty of a size is how CRT keeps the size of a species.
    pub(crate) fn of_penalty(penalty: i16) -> Self {
        match penalty {
            30 => Self::Tiny,
            15 => Self::Small,
            -10 => Self::Large,
            -20 => Self::Huge,
            _ => Self::Medium,
        }
    }

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "TINY" => Self::Tiny,
            "SMALL" => Self::Small,
            "MEDIUM" => Self::Medium,
            "LARGE" => Self::Large,
            "HUGE" => Self::Huge,
            _ => return None,
        })
    }

    /// The property of one record. `None` leaves an inherited value, and
    /// `Some(None)` is a size that BN only refuses when the item is used.
    pub(crate) fn capacity_property(record: &Value) -> Option<Option<Self>> {
        let rows = record.get("properties")?.as_array()?;
        rows.iter().find_map(|row| {
            let name = row.get(0)?.as_str()?;
            (name == "creature_size_capacity")
                .then(|| row.get(1).and_then(Value::as_str).and_then(Self::named))
        })
    }
}

impl MonsterDefinition {
    /// BN's size of the species, which only its volume decides.
    pub(crate) fn creature_size(&self) -> CreatureSize {
        CreatureSize::of_penalty(self.combat.size_penalty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The property is a list of pairs. A record without it keeps the value of
    /// its parent, and an unknown size gives no capacity.
    #[test]
    fn a_capacity_is_read_from_the_pairs() {
        let read = |v| CreatureSize::capacity_property(&v);
        assert_eq!(read(json!({})), None);
        assert_eq!(read(json!({"properties": [["other", "x"]]})), None);
        assert_eq!(
            read(json!({"properties": [["creature_size_capacity", "HUGE"]]})),
            Some(Some(CreatureSize::Huge))
        );
        assert_eq!(
            read(json!({"properties": [["creature_size_capacity", "GIANT"]]})),
            Some(None)
        );
        assert!(CreatureSize::Tiny < CreatureSize::Small);
        assert!(CreatureSize::Large < CreatureSize::Huge);
    }
}
