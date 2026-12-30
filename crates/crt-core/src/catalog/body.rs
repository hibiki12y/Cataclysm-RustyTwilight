//! Same-size melee targets and the body parts covered by wearable equipment.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::protection::{is_sided, Portions};
use super::{positive, string_set, CoverPart};
use crate::{Item, ItemDefinition};

/// A shield can move between sides. A glove can be fixed to one hand.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Human parts with a nonzero same-size weight in BN's anatomy::select_body_part.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPart {
    Torso,
    Head,
    Eyes,
    ArmL,
    ArmR,
    LegL,
    LegR,
}

impl BodyPart {
    /// Health pools follow the same order as the hit table, with eyes folded into head.
    pub const MAIN: [Self; 6] = [
        Self::Torso,
        Self::Head,
        Self::ArmL,
        Self::ArmR,
        Self::LegL,
        Self::LegR,
    ];

    pub fn main(self) -> Self {
        match self {
            Self::Eyes => Self::Head,
            part => part,
        }
    }

    pub fn is_vital(self) -> bool {
        matches!(self.main(), Self::Head | Self::Torso)
    }

    pub fn main_index(self) -> usize {
        match self {
            Self::Torso => 0,
            Self::Head | Self::Eyes => 1,
            Self::ArmL => 2,
            Self::ArmR => 3,
            Self::LegL => 4,
            Self::LegR => 5,
        }
    }

    pub const ALL: [Self; 7] = [
        Self::Torso,
        Self::Head,
        Self::Eyes,
        Self::ArmL,
        Self::ArmR,
        Self::LegL,
        Self::LegR,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Torso => "torso",
            Self::Head => "head",
            Self::Eyes => "eyes",
            Self::ArmL => "arm_l",
            Self::ArmR => "arm_r",
            Self::LegL => "leg_l",
            Self::LegR => "leg_r",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.id() == id)
    }
}

/// The `hit_size_relative` of one body part for a smaller, equal and larger
/// attacker, and its `hit_difficulty`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HitOdds {
    pub relative: [f64; 3],
    pub difficulty: f64,
}

/// The anatomy of a person for attacks that weigh sizes and accuracy, in
/// [`BodyPart::ALL`] order. The old `hit_weights` hold the middle size only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HitTable([HitOdds; BodyPart::ALL.len()]);

impl HitTable {
    pub fn odds(&self, part: BodyPart) -> HitOdds {
        self.0[part as usize]
    }
}

/// The values of BN `body_parts.json`, for catalogs without body parts.
impl Default for HitTable {
    fn default() -> Self {
        let odds = |relative, difficulty| HitOdds {
            relative,
            difficulty,
        };
        let arm = odds([15.0, 20.0, 22.86], 0.75);
        let leg = odds([25.0, 12.0, 5.71], 0.9);
        Self([
            odds([20.0, 33.33, 36.57], 1.0),
            odds([0.0, 2.33, 5.71], 1.4),
            odds([0.0, 0.33, 0.57], 1.2),
            arm,
            arm,
            leg,
            leg,
        ])
    }
}

#[derive(Default)]
pub(super) struct HitWeights {
    same: [Option<u16>; BodyPart::ALL.len()],
    odds: [Option<HitOdds>; BodyPart::ALL.len()],
}

impl HitWeights {
    pub(super) fn add(&mut self, record: &Value) -> Result<()> {
        let id = record["id"].as_str().context("missing body_part id")?;
        let Some(part) = BodyPart::from_id(id) else {
            return Ok(());
        };
        let slot = &mut self.same[part as usize];
        ensure!(slot.is_none(), "duplicate body_part {id}");
        let sizes: [f64; 3] = serde_json::from_value(record["hit_size_relative"].clone())
            .with_context(|| format!("{id} requires three hit_size_relative weights"))?;
        // BN uses index 1 when attacker and target are the same size. Keep integer
        // hundredths so the random draw and checkpoint rules agree on every platform.
        let weight = sizes[1] * 100.0;
        ensure!(
            sizes.iter().all(|&n| n >= 0.0)
                && weight <= f64::from(u16::MAX)
                && (weight - weight.round()).abs() < 1.0e-8,
            "invalid {id} hit_size_relative weight"
        );
        *slot = Some(weight.round() as u16);
        self.odds[part as usize] = Some(HitOdds {
            relative: sizes,
            difficulty: record["hit_difficulty"].as_f64().unwrap_or(0.0),
        });
        Ok(())
    }

    /// Read this before [`Self::resolve`].
    pub(super) fn table(&self) -> HitTable {
        if self.odds.iter().all(Option::is_none) {
            return HitTable::default();
        }
        HitTable(self.odds.map(Option::unwrap_or_default))
    }

    pub(super) fn resolve(self) -> Result<[u16; BodyPart::ALL.len()]> {
        // Tile-only catalogs and small combat fixtures have no anatomy definitions.
        if self.same.iter().all(Option::is_none) {
            return Ok([3333, 233, 33, 2000, 2000, 1200, 1200]);
        }
        let mut weights = [0; BodyPart::ALL.len()];
        for (i, part) in BodyPart::ALL.into_iter().enumerate() {
            weights[i] =
                self.same[i].with_context(|| format!("missing body_part {}", part.id()))?;
        }
        ensure!(
            weights.iter().any(|&n| n != 0),
            "no positive hit_size_relative weights"
        );
        Ok(weights)
    }
}

/// Hands have no same-size hit weight in BN. Keep hand coverage separate
/// from the seven target slots used by combat rolls and older saves.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum HandArmor {
    Gloves { left: bool, right: bool },
    Shield { hand: bool, restricts_hands: bool },
}

/// A successful coverage roll on a protected part blocks up to the material thickness.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ArmorStats {
    pub protection: u16,
    pub coverage: u8,
    pub encumbrance: u16,
    #[serde(skip)]
    max_encumbrance: Option<u16>,
    parts: [bool; BodyPart::ALL.len()],
    #[serde(skip_serializing_if = "Option::is_none")]
    hand_armor: Option<HandArmor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    feet: Option<[bool; 2]>,
    /// Sealed clothing can cover hands, feet and mouth without occupying
    /// a glove or mask slot. Only hazard campaigns interpret these bits.
    #[serde(skip)]
    pub(crate) suit_contact: [bool; 3],
    /// Values per body part. `coverage` and `encumbrance` are then the
    /// averages that screens show. Skipped so that other hashes stay.
    #[serde(skip_serializing_if = "Option::is_none")]
    portions: Option<Portions>,
}

/// The flag of an armor plate, which is also the id of the slot it needs.
pub(crate) const ARMOR_PLATE: &str = "ARMOR_PLATE";

/// BN equipment that needs rules which CRT's plain clothing does not have.
fn modular(def: &ItemDefinition) -> bool {
    def.flags.iter().any(|flag| {
        matches!(
            flag.as_str(),
            "POWERARMOR_EXO"
                | "POWERARMOR_EXTERNAL"
                | "POWERARMOR_PLATING"
                | "POWERARMOR_MOD"
                | ARMOR_PLATE
                | "BLOCK_WHILE_WORN"
        )
    })
}

impl ArmorStats {
    /// A badge is worn for identification. Its BN record covers no body
    /// parts, so it cannot block hits, displace a coat or add encumbrance.
    pub(crate) fn badge() -> Self {
        Self {
            protection: 0,
            coverage: 0,
            encumbrance: 0,
            max_encumbrance: None,
            parts: [false; BodyPart::ALL.len()],
            hand_armor: None,
            feet: None,
            suit_contact: [false; 3],
            portions: None,
        }
    }

    /// BN wearable firearm without `islot_armor` (e.g. a gun fitted with
    /// `shoulder_strap`, `pistol_lanyard`, or `belt_clip`): covers the torso,
    /// offers no protection, and computes encumbrance (`volume / 750 ml`) and
    /// average coverage (`min(volume / 500 ml, 100)`) from its current volume.
    pub(crate) fn slung_gun(volume_ml: u64) -> Self {
        let mut parts = [false; BodyPart::ALL.len()];
        parts[BodyPart::Torso as usize] = true;
        Self {
            protection: 0,
            coverage: (volume_ml / 500).min(100) as u8,
            encumbrance: (volume_ml / 750).min(u64::from(u16::MAX)) as u16,
            max_encumbrance: None,
            parts,
            hand_armor: None,
            feet: None,
            suit_contact: [false; 3],
            portions: None,
        }
    }

    /// Feet have no independent hit weight. A boot never covers the full leg.
    pub fn covers_foot(self, side: Side) -> bool {
        if let Some(portions) = self.portions {
            return portions.covers(CoverPart::Foot(side));
        }
        self.feet.is_some_and(|[left, right]| match side {
            Side::Left => left,
            Side::Right => right,
        })
    }

    pub fn is_gloves(self) -> bool {
        matches!(self.hand_armor, Some(HandArmor::Gloves { .. }))
    }

    pub fn is_shield(self) -> bool {
        matches!(self.hand_armor, Some(HandArmor::Shield { .. }))
    }

    /// Percentage for a hit outside this shield's own coverage. Projectile
    /// checks use no melee skill, even on a character with a trained stance.
    pub fn intercept_chance(self, bonus: u8, part: BodyPart, melee: Option<u8>) -> u8 {
        if bonus == 0 {
            return 0;
        }
        let leg = matches!(part, BodyPart::LegL | BodyPart::LegR);
        let percent = match (bonus, leg) {
            (8, false) => 90,
            (8, true) => 75,
            (6, false) => 80,
            (6, true) => 50,
            (4, false) => 70,
            (4, true) => 25,
            _ if melee.is_some() => 100,
            _ => 0,
        };
        let base = u16::from(self.coverage) * percent / 100;
        (base + u16::from(melee.unwrap_or(0))).min(100) as u8
    }

    /// A strapped targe permits two-handed weapons even while it protects an arm.
    pub fn restricts_hands(self) -> bool {
        matches!(
            self.hand_armor,
            Some(HandArmor::Shield {
                restricts_hands: true,
                ..
            })
        )
    }

    /// Inspect either possible side of an unworn shield with `None`. Fixed
    /// gloves retain their own coverage regardless of the shield's side.
    pub fn covers_hand(self, hand: Side, worn_side: Option<Side>) -> bool {
        if let Some(portions) = self.portions {
            return portions.covers(CoverPart::Hand(hand));
        }
        match self.hand_armor {
            Some(HandArmor::Gloves { left, right }) => match hand {
                Side::Left => left,
                Side::Right => right,
            },
            Some(HandArmor::Shield { hand: covered, .. }) => {
                covered && (worn_side.is_none() || worn_side == Some(hand))
            }
            None => false,
        }
    }

    /// A shield protects the arm and optional hand on the same side.
    pub fn covers_on(self, part: BodyPart, worn_side: Option<Side>) -> bool {
        if self.is_shield()
            && matches!(
                (part, worn_side),
                (BodyPart::ArmL, Some(Side::Right)) | (BodyPart::ArmR, Some(Side::Left))
            )
        {
            return false;
        }
        self.covers(part)
    }

    /// All possible hit locations before choosing a side.
    pub fn covers(self, part: BodyPart) -> bool {
        self.parts[part as usize]
    }

    /// A single armor layer hinders movement on every part it covers, regardless of hit rolls.
    pub fn encumbrance_on(self, part: BodyPart) -> u32 {
        match self.portions {
            Some(portions) => u32::from(portions.encumbrance(CoverPart::Body(part))),
            None if self.covers(part) => u32::from(self.encumbrance),
            None => 0,
        }
    }

    pub fn encumbrance_hand(self, hand: Side) -> u32 {
        match self.portions {
            Some(portions) => u32::from(portions.encumbrance(CoverPart::Hand(hand))),
            None if self.covers_hand(hand, None) => u32::from(self.encumbrance),
            None => 0,
        }
    }

    /// Only split items burden a foot so far.
    pub(crate) fn encumbrance_foot(self, foot: Side) -> u32 {
        self.portions
            .map_or(0, |p| u32::from(p.encumbrance(CoverPart::Foot(foot))))
    }

    /// The burden of a split item on the mouth.
    pub(crate) fn encumbrance_mouth(self) -> u32 {
        self.portions
            .map_or(0, |p| u32::from(p.encumbrance(CoverPart::Mouth)))
    }

    /// The percentage that a hit on this part rolls against.
    pub fn coverage_on(self, part: BodyPart) -> u8 {
        match self.portions {
            Some(portions) => portions.coverage(CoverPart::Body(part)),
            None if self.covers(part) => self.coverage,
            None => 0,
        }
    }

    pub fn coverage_hand(self, hand: Side) -> u8 {
        match self.portions {
            Some(portions) => portions.coverage(CoverPart::Hand(hand)),
            None if self.covers_hand(hand, None) => self.coverage,
            None => 0,
        }
    }

    pub fn coverage_foot(self, foot: Side) -> u8 {
        match self.portions {
            Some(portions) => portions.coverage(CoverPart::Foot(foot)),
            None if self.covers_foot(foot) => self.coverage,
            None => 0,
        }
    }

    pub(crate) fn coverage_mouth(self) -> u8 {
        match self.portions {
            Some(portions) => portions.coverage(CoverPart::Mouth),
            None if self.suit_contact[2] => self.coverage,
            None => 0,
        }
    }

    /// The mouth of a split item or of a sealed suit.
    pub(crate) fn covers_mouth(self) -> bool {
        self.suit_contact[2]
    }

    /// Apply fit and size to each part, then take the average again.
    pub(crate) fn map_encumbrance(mut self, change: impl Fn(u16) -> u16) -> Self {
        if let Some(portions) = self.portions {
            let portions = portions.map_encumbrance(change);
            self.encumbrance = portions.average_encumbrance();
            self.portions = Some(portions);
        } else {
            self.encumbrance = change(self.encumbrance);
        }
        self
    }

    /// Adjust encumbrance for contained volume before fit and size penalties
    /// (BN `item::get_encumber_when_containing`).
    pub(crate) fn with_contents(mut self, contents_ml: u64, capacity_ml: u64, rigid: bool) -> Self {
        if contents_ml == 0 {
            return self;
        }
        let add = |enc: u16, max: u16, non_rigid: bool| -> u16 {
            if !non_rigid {
                return enc;
            }
            if max == 0 {
                return enc.saturating_add((contents_ml / 500).min(u64::from(u16::MAX)) as u16);
            }
            if capacity_ml == 0 {
                return enc;
            }
            let diff = i64::from(max) - i64::from(enc);
            let delta = diff * contents_ml.min(i64::MAX as u64) as i64
                / capacity_ml.min(i64::MAX as u64) as i64;
            (i64::from(enc) + delta).clamp(0, i64::from(u16::MAX)) as u16
        };
        if let Some(portions) = self.portions {
            let non_rigid = !rigid || portions.expands();
            let portions = portions.map_with_max(|enc, max| add(enc, max, non_rigid));
            self.encumbrance = portions.average_encumbrance();
            self.portions = Some(portions);
        } else {
            let max = self.max_encumbrance.unwrap_or(self.encumbrance);
            let non_rigid = !rigid || max != self.encumbrance;
            self.encumbrance = add(self.encumbrance, max, non_rigid);
        }
        self
    }

    /// Values differ per body part.
    pub fn is_split(self) -> bool {
        self.portions.is_some()
    }

    /// BN gives a size only to clothing that can encumber.
    pub(crate) fn is_sized(self) -> bool {
        self.portions
            .map_or(self.encumbrance > 0, Portions::is_sized)
    }

    pub(super) fn portion_count(self) -> Option<u8> {
        self.portions.map(Portions::count)
    }

    /// Neighbouring parts of a split item with equal values, in body order:
    /// the parts, their coverage and their encumbrance.
    pub fn portion_groups(self) -> Vec<(Vec<CoverPart>, u8, u16)> {
        let mut groups: Vec<(Vec<CoverPart>, u8, u16)> = Vec::new();
        let Some(portions) = self.portions else {
            return groups;
        };
        for part in CoverPart::ALL.into_iter().filter(|&p| portions.covers(p)) {
            let values = (portions.coverage(part), portions.encumbrance(part));
            match groups.last_mut() {
                Some(group) if (group.1, group.2) == values => group.0.push(part),
                _ => groups.push((vec![part], values.0, values.1)),
            }
        }
        groups
    }

    /// A clothing item with armor_portion_data. Zero thickness is valid: it
    /// stops no physical damage, but warms and stores like any garment.
    pub(super) fn split(def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        let Some(portions) = record.get("armor_portion_data") else {
            return Ok(None);
        };
        if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
            || record.get("consumed_slots").is_some()
            || is_sided(record)
            || modular(def)
        {
            return Ok(None);
        }
        Self::from_portions(record, portions)
    }

    fn from_portions(record: &Value, portions: &Value) -> Result<Option<Self>> {
        let Some(protection) = record
            .get("material_thickness")
            .map_or(Some(0), Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
        else {
            return Ok(None);
        };
        let Some(portions) = Portions::read(portions)? else {
            return Ok(None);
        };
        let mut parts = [false; BodyPart::ALL.len()];
        for part in BodyPart::ALL {
            parts[part as usize] = portions.covers(CoverPart::Body(part));
        }
        Ok(Some(Self {
            protection,
            coverage: portions.average_coverage(),
            encumbrance: portions.average_encumbrance(),
            max_encumbrance: None,
            parts,
            hand_armor: None,
            feet: None,
            suit_contact: [false, false, portions.covers(CoverPart::Mouth)],
            portions: Some(portions),
        }))
    }

    /// Every other garment that BN lets a person wear: a holster on "either"
    /// leg, a belt with no coverage, a ring that covers nothing. A sided name
    /// is the left limb, as for power armor. An armor plate also needs a
    /// carrier, which the world asks for. Mounted pieces, splints and pet
    /// armor keep their own rules.
    pub(super) fn plain(def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        let special = def.flags.iter().any(|flag| {
            matches!(flag.as_str(), "SPLINT" | "IS_PET_ARMOR")
                || flag.starts_with("POWERARMOR_") && flag != "POWERARMOR_COMPATIBLE"
        });
        if special
            || !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
            || record.get("consumed_slots").is_some()
        {
            return Ok(None);
        }
        let mut portions = match record.get("armor_portion_data") {
            Some(portions) => portions.clone(),
            None => {
                let mut one = serde_json::Map::new();
                if let Some(covers) = record.get("covers") {
                    one.insert("covers".into(), covers.clone());
                }
                if let Some(coverage) = record.get("coverage") {
                    one.insert("coverage".into(), coverage.clone());
                }
                let empty = record.get("encumbrance").and_then(Value::as_u64);
                let empty = empty.unwrap_or(0);
                let full = record.get("max_encumbrance").and_then(Value::as_u64);
                one.insert(
                    "encumbrance".into(),
                    serde_json::json!([empty, full.unwrap_or(empty)]),
                );
                Value::Array(vec![one.into()])
            }
        };
        let mut covered = false;
        for portion in portions.as_array_mut().into_iter().flatten() {
            let Some(covers) = portion.get("covers") else {
                continue;
            };
            let Ok(names) = string_set(covers) else {
                return Ok(None);
            };
            covered |= !names.is_empty();
            let names: Vec<_> = names
                .into_iter()
                .map(|name| match name.to_lowercase().strip_suffix("_either") {
                    Some(limb) => format!("{limb}_l"),
                    None => name,
                })
                .collect();
            portion["covers"] = serde_json::to_value(names)?;
        }
        if covered {
            return Self::from_portions(record, &portions);
        }
        let number = |key| record.get(key).and_then(Value::as_u64).unwrap_or(0);
        let small = |n: u64| u16::try_from(n).unwrap_or(u16::MAX);
        Ok(Some(Self {
            protection: small(number("material_thickness")),
            encumbrance: small(number("encumbrance")),
            ..Self::badge()
        }))
    }

    /// Power armor frames, plating, externals and mods. They may cover hands,
    /// feet and mouth, which are contacts like those of a sealed suit. BN's
    /// sided `arm_either` and `leg_either` are the left limb here.
    pub(super) fn powered(def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        let power = def
            .flags
            .iter()
            .any(|f| f.starts_with("POWERARMOR_") && f != "POWERARMOR_COMPATIBLE");
        if !power || !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
            return Ok(None);
        }
        if let Some(portions) = record.get("armor_portion_data") {
            return Self::from_portions(record, portions);
        }
        let Ok(mut parts) = string_set(&record["covers"]) else {
            return Ok(None);
        };
        for [either, left] in [["arm_either", "arm_l"], ["leg_either", "leg_l"]] {
            if parts.remove(either) {
                parts.insert(left.into());
            }
        }
        let contact = ["hands", "feet", "mouth"].map(|id| parts.contains(id));
        parts.retain(|p| !matches!(p.as_str(), "hands" | "feet" | "mouth"));
        let mut record = record.clone();
        record["covers"] = serde_json::to_value(parts)?;
        if record["material_thickness"].as_u64().unwrap_or(0) == 0 {
            record["material_thickness"] = 1.into();
        }
        if record.get("coverage").is_none() {
            record["coverage"] = 0.into();
        }
        let mut armor = Self::from_fields(&record, None)?;
        if let Some(stats) = &mut armor {
            stats.suit_contact = contact;
        }
        Ok(armor)
    }

    pub(super) fn read(item: Item, def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        // The portions of a jacket or a named glove are read by `split`.
        if record.get("armor_portion_data").is_some() {
            return Ok(None);
        }
        let hand_armor = match (item, def.id.as_str()) {
            (Item::Jacket | Item::Kevlar, _) => None,
            (Item::Dynamic(_), "gloves_leather" | "gauntlet_fencing" | "gauntlet_fencing_l") => {
                Some(HandArmor::Gloves {
                    left: false,
                    right: false,
                })
            }
            (Item::Dynamic(_), "shield_wooden" | "shield_targe_wooden") => {
                Some(HandArmor::Shield {
                    hand: false,
                    restricts_hands: def.flags.contains("RESTRICT_HANDS"),
                })
            }
            _ => return Ok(None),
        };
        Self::from_fields(record, hand_armor)
    }

    /// Shields use a free arm. Paired arm guards use their clothing layer
    /// and cover both arms without occupying the shield slot.
    pub(super) fn blocking_armor(def: &ItemDefinition, record: &Value) -> Option<Self> {
        if !def.flags.contains("BLOCK_WHILE_WORN") || record.get("armor_portion_data").is_some() {
            return None;
        }
        let parts = string_set(&record["covers"]).ok()?;
        if parts.len() == 1 && parts.contains("arms") {
            return Self::from_fields(record, None).ok().flatten();
        }
        Self::from_fields(
            record,
            Some(HandArmor::Shield {
                hand: false,
                restricts_hands: def.flags.contains("RESTRICT_HANDS"),
            }),
        )
        .ok()
        .flatten()
    }

    /// Plain single-coverage clothing can use the existing hit targets. Leave
    /// mounted plates, segmented armor and specialty equipment as ordinary loot.
    /// Gear for the ears or the head that no other table holds, such as ear
    /// plugs and goggles. BN gives no cover of a part that `covers` does not
    /// name.
    pub(super) fn sense_gear(def: &ItemDefinition, record: &Value) -> Option<Self> {
        // Goggles cover the head or the eyes, and some cover nothing while
        // they are switched off.
        let on_head = record.get("covers").map_or(true, |parts| {
            parts.as_array().is_some_and(|parts| {
                parts
                    .iter()
                    .all(|p| matches!(p.as_str(), Some("head" | "eyes" | "mouth")))
            })
        });
        if def.hearing.is_none() && !(def.kind == "TOOL_ARMOR" && on_head) {
            return None;
        }
        if record.get("armor_portion_data").is_some()
            || modular(def)
            || def.flags.contains("POWERARMOR_EXO")
            || def.flags.contains("POWERARMOR_EXTERNAL")
        {
            return None;
        }
        if record.get("covers").is_some() {
            return Self::from_fields(record, None).ok().flatten();
        }
        let number = |key| record.get(key).and_then(Value::as_u64).unwrap_or(0);
        let max_encumbrance = record
            .get("max_encumbrance")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok());
        Some(Self {
            protection: u16::try_from(number("material_thickness")).ok()?,
            coverage: number("coverage").min(100) as u8,
            encumbrance: u16::try_from(number("encumbrance")).ok()?,
            max_encumbrance,
            parts: [false; BodyPart::ALL.len()],
            hand_armor: None,
            suit_contact: [false; 3],
            feet: None,
            portions: None,
        })
    }

    pub(super) fn garment(def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        if !record["material_thickness"].as_u64().is_some_and(|n| n > 0)
            || !record["coverage"]
                .as_u64()
                .is_some_and(|n| (1..=100).contains(&n))
            || record.get("armor_portion_data").is_some()
            || record.get("consumed_slots").is_some()
            || modular(def)
        {
            return Ok(None);
        }
        let Some(parts) = string_set(&record["covers"]).ok() else {
            return Ok(None);
        };
        if parts.is_empty()
            || !parts
                .iter()
                .all(|p| matches!(p.as_str(), "arms" | "legs") || BodyPart::from_id(p).is_some())
        {
            return Ok(None);
        }
        Self::from_fields(record, None)
    }

    /// A sealed suit may also cover extremities that have no separate
    /// same-size hit weight. Keep its actual target parts and leave glove
    /// and boot slots alone. Do not reinterpret modular armor as a suit.
    pub(super) fn radiation_suit(def: &ItemDefinition, record: &Value) -> Result<Option<Self>> {
        if !def.flags.contains("RAD_PROOF") && !def.flags.contains("RAD_RESIST") {
            return Ok(None);
        }
        let Ok(mut parts) = string_set(&record["covers"]) else {
            return Ok(None);
        };
        if !parts.contains("torso") {
            return Ok(None);
        }
        let contact = ["hands", "feet", "mouth"].map(|id| parts.contains(id));
        parts.retain(|p| !matches!(p.as_str(), "hands" | "feet" | "mouth"));
        let mut suit = record.clone();
        suit["covers"] = serde_json::to_value(parts)?;
        let mut armor = Self::garment(def, &suit)?;
        if let Some(stats) = &mut armor {
            stats.suit_contact = contact;
        }
        Ok(armor)
    }

    /// Extra footwear and handwear for the body climate model. Footwear
    /// occupies a layer, without granting protection to the entire leg.
    pub(super) fn extremity(def: &ItemDefinition, record: &Value) -> Option<Self> {
        Self::extremity_with(def, record, false)
    }

    /// `POWERARMOR_COMPATIBLE` footwear and handwear, kept separate from
    /// `extremities` so legacy `thermal_hash` / `bile_hash` stay identical.
    pub(super) fn compatible_extremity(def: &ItemDefinition, record: &Value) -> Option<Self> {
        def.flags
            .contains("POWERARMOR_COMPATIBLE")
            .then(|| Self::extremity_with(def, record, true))
            .flatten()
    }

    fn extremity_with(
        def: &ItemDefinition,
        record: &Value,
        allow_compatible: bool,
    ) -> Option<Self> {
        if def.kind != "ARMOR"
            || record.get("armor_portion_data").is_some()
            || record.get("consumed_slots").is_some()
            || def.flags.iter().any(|f| {
                f.starts_with("POWERARMOR_") && !(allow_compatible && f == "POWERARMOR_COMPATIBLE")
                    || f == "BLOCK_WHILE_WORN"
            })
        {
            return None;
        }
        let parts = string_set(&record["covers"]).ok()?;
        let mut feet = 0;
        let mut hands = 0;
        for part in parts {
            match part.as_str() {
                "feet" => feet |= 3,
                "foot_l" => feet |= 1,
                "foot_r" => feet |= 2,
                "hands" => hands |= 3,
                "hand_l" => hands |= 1,
                "hand_r" => hands |= 2,
                _ => return None,
            }
        }
        if (feet == 0) == (hands == 0) {
            return None;
        }
        let coverage = u8::try_from(record["coverage"].as_u64()?).ok()?;
        let protection = u16::try_from(record["material_thickness"].as_u64()?).ok()?;
        if !(1..=100).contains(&coverage) || protection == 0 {
            return None;
        }
        let max_encumbrance = record
            .get("max_encumbrance")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok());
        Some(Self {
            protection,
            coverage,
            encumbrance: u16::try_from(record.get("encumbrance").map_or(Some(0), Value::as_u64)?)
                .ok()?,
            max_encumbrance,
            parts: [false; BodyPart::ALL.len()],
            hand_armor: (hands > 0).then_some(HandArmor::Gloves {
                left: hands & 1 != 0,
                right: hands & 2 != 0,
            }),
            suit_contact: [false; 3],
            feet: (feet > 0).then_some([feet & 1 != 0, feet & 2 != 0]),
            portions: None,
        })
    }

    /// Mouth protection has no melee hit weight. Do not turn a filter mask
    /// into a helmet or give it any eye coverage that was not in the definition.
    pub(super) fn respirator(record: &Value) -> Result<Option<Self>> {
        if record.get("armor_portion_data").is_some() {
            return Ok(None);
        }
        let Some(parts) = string_set(&record["covers"]).ok() else {
            return Ok(None);
        };
        let hood = parts.contains("head") && record["use_action"] == "GASMASK";
        if !parts.contains("mouth")
            || !parts
                .iter()
                .all(|s| matches!(s.as_str(), "mouth" | "eyes") || hood && s == "head")
            || record["material_thickness"].as_u64().unwrap_or(0) == 0
            || record["coverage"].as_u64().unwrap_or(0) == 0
        {
            return Ok(None);
        }
        let mut hits = [false; BodyPart::ALL.len()];
        hits[BodyPart::Eyes as usize] = parts.contains("eyes");
        hits[BodyPart::Head as usize] = hood;
        let coverage = positive(record, "coverage")?;
        ensure!(coverage <= 100, "invalid respirator coverage");
        let max_encumbrance = record
            .get("max_encumbrance")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok());
        Ok(Some(Self {
            protection: positive(record, "material_thickness")?,
            coverage,
            encumbrance: record
                .get("encumbrance")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or(0),
            max_encumbrance,
            parts: hits,
            hand_armor: None,
            suit_contact: [false; 3],
            feet: None,
            portions: None,
        }))
    }

    fn from_fields(record: &Value, mut hand_armor: Option<HandArmor>) -> Result<Option<Self>> {
        let protection = positive(record, "material_thickness")?;
        let encumbrance = match record.get("encumbrance") {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .context("encumbrance must be an integer from 0 to 65535")?,
        };
        let max_encumbrance = match record.get("max_encumbrance") {
            None => None,
            Some(value) => value.as_u64().and_then(|n| u16::try_from(n).ok()),
        };
        let (covers, coverage) = match (record.get("covers"), record.get("coverage")) {
            // Preserve legacy fixtures which supply a flat damage reduction only.
            (None, None) if hand_armor.is_none() => {
                return Ok(Some(Self {
                    protection,
                    coverage: 100,
                    encumbrance,
                    max_encumbrance,
                    parts: [true; BodyPart::ALL.len()],
                    hand_armor,
                    suit_contact: [false; 3],
                    feet: None,
                    portions: None,
                }))
            }
            (Some(parts), Some(percent)) => (parts, percent),
            _ => bail!("armor requires both covers and coverage"),
        };
        let coverage = coverage
            .as_u64()
            .filter(|&n| n <= 100)
            .context("coverage must be an integer from 0 to 100")? as u8;
        let names = string_set(covers).context("invalid covers")?;
        ensure!(!names.is_empty(), "empty covers");
        let mut parts = [false; BodyPart::ALL.len()];
        for name in names {
            match (&mut hand_armor, name.as_str()) {
                (Some(HandArmor::Gloves { left, right }), "hands") => {
                    *left = true;
                    *right = true;
                }
                (Some(HandArmor::Gloves { left, .. }), "hand_l") => *left = true,
                (Some(HandArmor::Gloves { right, .. }), "hand_r") => *right = true,
                (Some(HandArmor::Shield { hand, .. }), "hand_either") => *hand = true,
                (Some(HandArmor::Shield { .. }), "arm_either") | (None, "arms") => {
                    parts[BodyPart::ArmL as usize] = true;
                    parts[BodyPart::ArmR as usize] = true;
                }
                (Some(_), _) => bail!("unsupported covers entry {name:?}"),
                (None, "legs") => {
                    parts[BodyPart::LegL as usize] = true;
                    parts[BodyPart::LegR as usize] = true;
                }
                _ => {
                    let part = BodyPart::from_id(&name)
                        .with_context(|| format!("unsupported covers entry {name:?}"))?;
                    parts[part as usize] = true;
                }
            }
        }
        ensure!(
            !matches!(hand_armor, Some(HandArmor::Shield { .. })) || parts[BodyPart::ArmL as usize],
            "shield covers must include arm_either"
        );
        Ok(Some(Self {
            protection,
            coverage,
            encumbrance,
            max_encumbrance,
            parts,
            hand_armor,
            suit_contact: [false; 3],
            feet: None,
            portions: None,
        }))
    }
}
