//! BN armor_portion_data: coverage and encumbrance that differ per body part.
//! Thickness, resistances, warmth and storage belong to the whole item.

use anyhow::{bail, ensure, Result};
use serde::Serialize;
use serde_json::Value;

use super::{ArmorProfile, Material};
use crate::catalog::items::{assigned, Row};
use crate::catalog::{string_set, ArmorStats, BodyPart, Catalog, Side};
use crate::{Item, ItemDefinition};

/// Slot key for a garment whose replaced part names were the only sided ones.
const SIDED: &str = "sided_portions";

/// The twelve parts of a BN body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoverPart {
    Body(BodyPart),
    Mouth,
    Hand(Side),
    Foot(Side),
}

impl CoverPart {
    /// In the order of BN's body part list.
    pub const ALL: [Self; 12] = [
        Self::Body(BodyPart::Torso),
        Self::Body(BodyPart::Head),
        Self::Body(BodyPart::Eyes),
        Self::Mouth,
        Self::Body(BodyPart::ArmL),
        Self::Body(BodyPart::ArmR),
        Self::Hand(Side::Left),
        Self::Hand(Side::Right),
        Self::Body(BodyPart::LegL),
        Self::Body(BodyPart::LegR),
        Self::Foot(Side::Left),
        Self::Foot(Side::Right),
    ];

    /// The BN id of the part.
    pub fn id(self) -> &'static str {
        match self {
            Self::Body(part) => part.id(),
            Self::Mouth => "mouth",
            Self::Hand(Side::Left) => "hand_l",
            Self::Hand(Side::Right) => "hand_r",
            Self::Foot(Side::Left) => "foot_l",
            Self::Foot(Side::Right) => "foot_r",
        }
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|&part| part == self)
            .expect("listed part")
    }

    /// The parts that one BN name stands for. Either-side names are sided.
    fn named(name: &str) -> Option<&'static [Self]> {
        let at = |from: usize, len: usize| Some(&Self::ALL[from..from + len]);
        match name {
            "torso" => at(0, 1),
            "head" => at(1, 1),
            "eyes" => at(2, 1),
            "mouth" => at(3, 1),
            "arms" => at(4, 2),
            "arm_l" => at(4, 1),
            "arm_r" => at(5, 1),
            "hands" => at(6, 2),
            "hand_l" => at(6, 1),
            "hand_r" => at(7, 1),
            "legs" => at(8, 2),
            "leg_l" => at(8, 1),
            "leg_r" => at(9, 1),
            "feet" => at(10, 2),
            "foot_l" => at(10, 1),
            "foot_r" => at(11, 1),
            _ => None,
        }
    }
}

/// What one garment does on each of the twelve parts.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Portions {
    covers: [bool; 12],
    coverage: [u8; 12],
    encumbrance: [u16; 12],
    /// BN's max_encumber. Fit and size do not change it.
    full: [u16; 12],
}

/// BN reads a pair of the empty and the full value, or one number for both.
fn encumbrance_pair(value: Option<&Value>) -> Result<(i64, i64)> {
    Ok(match value {
        Some(Value::Array(pair)) => {
            let read = |i: usize| pair.get(i).and_then(Value::as_i64);
            let (Some(empty), Some(full)) = (read(0), read(1)) else {
                bail!("armor portion encumbrance needs two integers");
            };
            (empty, full)
        }
        value => {
            let both = value.and_then(Value::as_i64).unwrap_or(0);
            (both, both)
        }
    })
}

impl Portions {
    /// `None` for a form that BN loads and CRT does not wear: a sided name,
    /// an unknown part, nothing covered or a number outside CRT's range.
    /// An error where BN refuses the record too.
    pub(in crate::catalog) fn read(portions: &Value) -> Result<Option<Self>> {
        let mut out = Self {
            covers: [false; 12],
            coverage: [0; 12],
            encumbrance: [0; 12],
            full: [0; 12],
        };
        let Some(list) = portions.as_array() else {
            return Ok(None);
        };
        let mut supported = true;
        for portion in list {
            ensure!(portion.is_object(), "armor portion must be an object");
            let (empty, full) = encumbrance_pair(portion.get("encumbrance"))?;
            let coverage = portion.get("coverage").and_then(Value::as_i64).unwrap_or(0);
            let (Ok(coverage @ 0..=100), Ok(empty), Ok(full)) = (
                u8::try_from(coverage),
                u16::try_from(empty),
                u16::try_from(full),
            ) else {
                supported = false;
                continue;
            };
            let Some(names) = portion.get("covers") else {
                continue;
            };
            let Ok(names) = string_set(names) else {
                supported = false;
                continue;
            };
            for name in names {
                let Some(parts) = CoverPart::named(&name.to_lowercase()) else {
                    supported = false;
                    continue;
                };
                for &part in parts {
                    let i = part.index();
                    // item::portion_for_bodypart takes the first portion with
                    // the part, get_encumber_when_containing the last one.
                    if !out.covers[i] {
                        out.coverage[i] = coverage;
                    }
                    out.covers[i] = true;
                    out.encumbrance[i] = empty;
                    out.full[i] = full;
                }
            }
        }
        Ok((supported && out.count() > 0).then_some(out))
    }

    pub(crate) fn covers(self, part: CoverPart) -> bool {
        self.covers[part.index()]
    }

    pub(crate) fn coverage(self, part: CoverPart) -> u8 {
        self.coverage[part.index()]
    }

    pub(crate) fn encumbrance(self, part: CoverPart) -> u16 {
        self.encumbrance[part.index()]
    }

    /// item::get_covered_body_parts counts the parts of all portions.
    pub(crate) fn count(self) -> u8 {
        self.covers.iter().filter(|&&covered| covered).count() as u8
    }

    /// item::get_avg_coverage and get_avg_encumber leave out the zeros.
    fn average(values: impl Iterator<Item = u32>) -> u32 {
        let (sum, count) = values
            .filter(|&n| n != 0)
            .fold((0, 0), |(sum, count), n| (sum + n, count + 1));
        sum / count.max(1)
    }

    pub(crate) fn average_coverage(self) -> u8 {
        Self::average(self.coverage.into_iter().map(u32::from)) as u8
    }

    pub(crate) fn average_encumbrance(self) -> u16 {
        Self::average(self.encumbrance.into_iter().map(u32::from)) as u16
    }

    /// BN's item::get_sizing ignores only clothing without any encumbrance.
    pub(crate) fn is_sized(self) -> bool {
        self.encumbrance.iter().chain(&self.full).any(|&n| n != 0)
    }

    /// Fit and size apply to each part before any average.
    pub(crate) fn map_encumbrance(mut self, change: impl Fn(u16) -> u16) -> Self {
        for value in &mut self.encumbrance {
            *value = change(*value);
        }
        self
    }

    /// True if any portion has a different full-storage encumbrance.
    pub(crate) fn expands(self) -> bool {
        self.encumbrance
            .into_iter()
            .zip(self.full)
            .any(|(empty, full)| empty != full)
    }

    /// Adjust each portion's encumbrance using its own `max_encumber`.
    pub(crate) fn map_with_max(mut self, change: impl Fn(u16, u16) -> u16) -> Self {
        for (value, max) in self.encumbrance.iter_mut().zip(self.full) {
            *value = change(*value, max);
        }
        self
    }
}

/// Everything the world needs to wear one split item.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SplitArmor {
    pub stats: ArmorStats,
    pub profile: ArmorProfile,
    /// Kept here because `ItemDefinition::soft` of released campaigns does
    /// not include these items.
    pub(crate) soft: bool,
}

impl SplitArmor {
    pub(in crate::catalog) fn read(
        def: &ItemDefinition,
        slot: &Value,
        materials: &[Material],
        max_damage: u32,
    ) -> Result<Option<Self>> {
        let Some(stats) = ArmorStats::split(def, slot)? else {
            return Ok(None);
        };
        // A value that CRT cannot use leaves the item as loot, as before.
        let Ok(profile) = ArmorProfile::read(stats, def, slot, materials, max_damage) else {
            return Ok(None);
        };
        Ok(Some(Self {
            stats,
            profile,
            soft: materials.iter().any(|m| m.soft),
        }))
    }
}

impl Catalog {
    /// Armor with different values per body part. A campaign asks
    /// [`crate::World::split_armor`], which knows its rule wave.
    pub fn split_armor(&self, item: Item) -> Option<SplitArmor> {
        self.items.split.get(&item).copied()
    }
}

/// Item_factory::load( islot_armor ) after the scalar fields: take new
/// portions, or edit the first of the inherited ones.
pub(in crate::catalog) fn inherit(
    slot: &mut std::sync::Arc<Value>,
    record: &impl Row,
) -> Result<()> {
    let own = record.member("armor_portion_data").filter(|v| v.is_array());
    let inherited = slot
        .get("armor_portion_data")
        .and_then(Value::as_array)
        .map(Vec::len);
    if own.is_none() && inherited.is_none() {
        return Ok(());
    }
    let slot = std::sync::Arc::make_mut(slot);
    if let Some(portions) = own {
        slot["armor_portion_data"] = portions.clone();
        drop_single(slot);
        if let Some(slot) = slot.as_object_mut() {
            slot.remove(SIDED);
        }
        return Ok(());
    }
    let Some(count) = inherited else {
        return Ok(());
    };
    if count == 0 {
        // An empty list is no inherited data: BN reads the single values.
        if let Some(slot) = slot.as_object_mut() {
            slot.remove("armor_portion_data");
        }
        return Ok(());
    }
    let direct = |key| record.member(key).is_some_and(|v| v.is_i64() || v.is_u64());
    ensure!(
        count == 1
            || !["encumbrance", "max_encumbrance", "coverage"]
                .into_iter()
                .any(direct),
        "coverage and encumbrance of several armor portions cannot change"
    );
    let old_sided = count > 1 && has_either(slot["armor_portion_data"].as_array());
    let first = &mut slot["armor_portion_data"][0];
    if first.is_object() {
        let (mut empty, mut full) = encumbrance_pair(first.get("encumbrance"))?;
        let mut changed = false;
        if let Some(value) = assigned(record, "encumbrance", empty, Value::as_i64)? {
            if value != empty {
                full = value;
            }
            empty = value;
            changed = true;
        }
        if let Some(value) = assigned(record, "max_encumbrance", full, Value::as_i64)? {
            full = value;
            changed = true;
        }
        if changed {
            first["encumbrance"] = serde_json::json!([empty, full]);
        }
        let coverage = first["coverage"].as_i64().unwrap_or(0);
        if let Some(value) = assigned(record, "coverage", coverage, Value::as_i64)? {
            first["coverage"] = value.into();
        }
        if let Some(covers) = record.member("covers") {
            first["covers"] = covers.clone();
            if old_sided {
                slot[SIDED] = true.into();
            }
        }
    }
    drop_single(slot);
    Ok(())
}

/// Single values beside portions must not reach the other armor readers.
fn drop_single(slot: &mut Value) {
    if let Some(slot) = slot.as_object_mut() {
        for key in ["covers", "coverage", "encumbrance"] {
            slot.remove(key);
        }
    }
}

fn has_either(portions: Option<&Vec<Value>>) -> bool {
    portions
        .into_iter()
        .flatten()
        .filter_map(|p| string_set(p.get("covers")?).ok())
        .flatten()
        .any(|name| name.to_lowercase().ends_with("_either"))
}

/// A replaced `*_either` name keeps the whole item sided.
pub(in crate::catalog) fn is_sided(slot: &Value) -> bool {
    slot[SIDED] == true
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ARM_L: CoverPart = CoverPart::Body(BodyPart::ArmL);
    const ARM_R: CoverPart = CoverPart::Body(BodyPart::ArmR);

    /// What: the suit of BN's own item info test reads per part and averages
    /// as BN does. Why: every rule asks one part, the screens ask the average.
    /// How: parse its two portions and compare with numbers worked by hand.
    #[test]
    fn a_suit_keeps_each_part_and_averages_without_zeros() {
        let suit = Portions::read(&json!([
            {"covers": ["torso", "leg_r", "arm_r"], "coverage": 100, "encumbrance": [10, 25]},
            {"covers": ["arm_l", "leg_l", "head"], "coverage": 50, "encumbrance": 5},
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(suit.count(), 6);
        assert_eq!((suit.coverage(ARM_R), suit.encumbrance(ARM_R)), (100, 10));
        assert_eq!((suit.coverage(ARM_L), suit.encumbrance(ARM_L)), (50, 5));
        assert_eq!(suit.average_coverage(), 75);
        assert_eq!(suit.average_encumbrance(), 7);
    }

    /// What: forms that BN loads and CRT does not wear give nothing, and a
    /// short encumbrance list is an error. Why: a mod must not stop a load
    /// unless BN stops it too. How: one record for each form.
    #[test]
    fn unsupported_forms_are_loot_and_a_short_pair_is_an_error() {
        for loot in [
            json!([]),
            json!("torso"),
            json!([{"covers": "arm_either", "coverage": 50}]),
            json!([{"covers": "tail", "coverage": 50}]),
            json!([{"covers": "torso", "coverage": 101}]),
            json!([{"covers": "torso", "encumbrance": -1}]),
            json!([{"coverage": 50}]),
        ] {
            assert_eq!(Portions::read(&loot).unwrap(), None, "{loot}");
        }
        assert!(Portions::read(&json!([{"covers": "torso", "encumbrance": [1]}])).is_err());
        let three = json!([{"covers": "TORSO", "encumbrance": [12, 25, 40]}]);
        let read = Portions::read(&three).unwrap().unwrap();
        let torso = CoverPart::Body(BodyPart::Torso);
        assert_eq!((read.coverage(torso), read.encumbrance(torso)), (0, 12));
        assert!(read.is_sized());
    }

    /// What: a part in two portions takes the first coverage and the last
    /// encumbrance. Why: BN's two readers disagree like this. How: overlap
    /// the torso.
    #[test]
    fn a_repeated_part_takes_first_coverage_and_last_encumbrance() {
        let read = Portions::read(&json!([
            {"covers": "torso", "coverage": 90, "encumbrance": 3},
            {"covers": "torso", "coverage": 40, "encumbrance": 8},
        ]))
        .unwrap()
        .unwrap();
        let torso = CoverPart::Body(BodyPart::Torso);
        assert_eq!((read.coverage(torso), read.encumbrance(torso)), (90, 8));
        assert_eq!(read.count(), 1);
    }

    /// What: fit changes each part and the average follows. Why: BN fits the
    /// portion, and fitting the average 15 would give 7. How: 30 and 1.
    #[test]
    fn a_change_of_encumbrance_applies_to_each_part() {
        let read = Portions::read(&json!([
            {"covers": "torso", "encumbrance": 30},
            {"covers": "leg_l", "encumbrance": 1},
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(read.average_encumbrance(), 15);
        let fitted = read.map_encumbrance(|n| (n / 2).max(n.saturating_sub(10)));
        assert_eq!(fitted.encumbrance(CoverPart::Body(BodyPart::Torso)), 20);
        assert_eq!(fitted.encumbrance(CoverPart::Body(BodyPart::LegL)), 0);
        assert_eq!(fitted.average_encumbrance(), 20);
    }
}
