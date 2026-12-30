//! BN gunmod slots are checked against the original weapon categories and
//! the mounts supplied by parts already fitted to this physical weapon.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::{
    food,
    items::{assigned, tags},
    weapon,
};
use super::{damage, Catalog, GunStats, Impact, Item, ItemDefinition};
use crate::DamageType;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GunModRules {
    Passive,
    Advanced,
    Burst,
    Reliability,
    Wear,
    Auxiliary,
}

type Tags = BTreeSet<String>;
type Locations = BTreeMap<String, u16>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GunModError {
    Missing,
    Unsupported,
    Duplicate,
    NoMount,
    MountFull,
    Incompatible,
    UnloadFirst,
    SkillRequired,
    Permanent,
    MountInUse,
    ToolRequired,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Mounts {
    pub(crate) slots: Locations,
    pub(crate) built_in: Tags,
    pub(crate) defaults: Tags,
    pub(crate) barrel_ml: u64,
    /// BN's old name `barrel_length`. It is not serialized, so that the
    /// fingerprints of earlier saves stay.
    #[serde(skip)]
    pub(crate) old_barrel_ml: u64,
    pub(crate) sights: Vec<(u16, u16)>,
    pub(crate) disable_sights: bool,
    pub(crate) loudness: i32,
    /// A fitted part muffles the shot, which caps its volume.
    #[serde(skip)]
    pub(crate) suppressed: bool,
}

fn locations(value: &Value) -> Result<Locations> {
    let mut slots = Locations::new();
    for (name, count) in Vec::<(String, u16)>::deserialize(value)? {
        ensure!(!name.is_empty(), "empty gunmod location");
        // Item_factory uses emplace (first entry wins).
        slots.entry(name).or_insert(count);
    }
    Ok(slots)
}

impl Mounts {
    /// BN reads `barrel_length` and then `barrel_volume` into one value.
    pub(crate) fn barrel(&self) -> u64 {
        match self.barrel_ml {
            0 => self.old_barrel_ml,
            volume => volume,
        }
    }

    pub(super) fn apply(&mut self, record: &Value) -> Result<()> {
        if let Some(n) = assigned(
            record,
            "barrel_length",
            i64::try_from(self.old_barrel_ml)?,
            weapon::volume_ml,
        )? {
            self.old_barrel_ml = u64::try_from(n)?;
        }
        tags(record, "built_in_mods", &mut self.built_in)?;
        tags(record, "default_mods", &mut self.defaults)?;
        if let Some(v) = record.get("valid_mod_locations") {
            self.slots = locations(v)?;
        }
        if let Some(n) = assigned(
            record,
            "barrel_volume",
            i64::try_from(self.barrel_ml)?,
            weapon::volume_ml,
        )? {
            self.barrel_ml = u64::try_from(n)?;
        }
        Ok(())
    }
}

/// BN tracks these parts in thousandths of a damage increment.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GunModWear {
    pub chance: u32,
    pub divisor: u32,
    pub max_damage: u32,
}

impl Default for GunModWear {
    fn default() -> Self {
        Self {
            chance: 10_000,
            divisor: 1,
            max_damage: 4000,
        }
    }
}

/// Embedded gun data on an auxiliary `GUNMOD` (e.g. underbarrel shotgun or
/// grenade launcher). Stored outside the original gunmod fingerprint so
/// released saves stay identical.
#[derive(Clone, Debug, PartialEq)]
pub struct AuxiliaryGun {
    pub ammo: Option<String>,
    pub skill: String,
    pub range: i32,
    pub damage: i32,
    pub damage_type: DamageType,
    pub dispersion: i32,
    pub clip_size: u16,
    pub reload: u32,
    pub loudness: u32,
    pub modes: BTreeMap<String, u16>,
}

impl AuxiliaryGun {
    fn from_json(data: &Value) -> Result<Self> {
        let mut aux = Self {
            ammo: data
                .get("ammo")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            skill: data
                .get("skill")
                .and_then(Value::as_str)
                .unwrap_or("rifle")
                .to_owned(),
            range: data.get("range").and_then(Value::as_i64).unwrap_or(0) as i32,
            dispersion: data.get("dispersion").and_then(Value::as_i64).unwrap_or(0) as i32,
            clip_size: data
                .get("clip_size")
                .and_then(Value::as_u64)
                .map(|n| n.min(u64::from(u16::MAX)) as u16)
                .unwrap_or(0),
            reload: data.get("reload").and_then(Value::as_u64).unwrap_or(100) as u32,
            loudness: data.get("loudness").and_then(Value::as_u64).unwrap_or(0) as u32,
            damage: 0,
            damage_type: DamageType::Bullet,
            modes: data
                .get("modes")
                .map(super::modes::read)
                .transpose()?
                .unwrap_or_default(),
        };
        aux.modes.entry("DEFAULT".to_owned()).or_insert(1);
        if let Some(dmg) = data.get("ranged_damage") {
            if let Some(amount) = dmg.get("amount").and_then(Value::as_i64) {
                aux.damage = amount as i32;
            }
            if let Some(kind) = dmg.get("damage_type").and_then(Value::as_str) {
                aux.damage_type = match kind {
                    "bash" => DamageType::Bash,
                    "cut" => DamageType::Cut,
                    "stab" => DamageType::Stab,
                    "heat" => DamageType::Heat,
                    "cold" => DamageType::Cold,
                    "acid" => DamageType::Acid,
                    "electric" => DamageType::Electric,
                    "bio" | "biological" => DamageType::Biological,
                    "pure" | "true" => DamageType::True,
                    _ => DamageType::Bullet,
                };
            }
        }
        Ok(aux)
    }

    /// Build a temporary `GunStats` representing this auxiliary barrel so
    /// shot calculation reuses `Catalog::configured_shot`.
    pub(crate) fn as_gun_stats(&self) -> GunStats {
        let ammo_types = self.ammo.clone().into_iter().collect();
        let damage = if self.damage != 0 {
            vec![super::damage::Impact {
                kind: self.damage_type,
                amount: self.damage as f32,
                penetration: 0.0,
                armor_multiplier: 1.0,
                damage_multiplier: 1.0,
            }]
        } else {
            Vec::new()
        };
        GunStats {
            default_magazine: None,
            default_ammo: None,
            skill: self.skill.clone(),
            ammo_types,
            magazines: BTreeMap::new(),
            clip_size: self.clip_size,
            ammo_to_fire: 1,
            reload_time: self.reload,
            reload_one: false,
            reload_and_shoot: false,
            magazine_well_ml: 0,
            min_strength: 0,
            str_draw: false,
            str_reload: false,
            sight_dispersion: 0,
            fire_time: 100,
            modes: self.modes.clone(),
            attack_time: (0, 0),
            mounts: Mounts::default(),
            reliability: super::GunReliability::default(),
            fields: super::effects::Fields::default(),
            legacy_durability: 0,
            wear_dispersion: 0,
            wear_level: 0,
            handling: 0,
            loudness: self.loudness as i32,
            divider: 1.0,
            projectile: super::Projectile {
                range: self.range,
                dispersion: self.dispersion,
                damage,
                ..super::Projectile::default()
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GunModStats {
    pub location: String,
    pub install_moves: u32,
    pub skills: BTreeMap<String, u8>,
    pub add_mod: Locations,
    pub integral_weight_mg: Option<i64>,
    pub integral_volume_ml: Option<i64>,
    pub permanent: bool,
    pub supported: bool,
    /// A difficult, otherwise conventional part. The original supported
    /// field and old hashes always describe the first gunmod ruleset.
    #[serde(skip)]
    pub difficult: bool,
    #[serde(skip)]
    pub modes: BTreeMap<String, u16>,
    #[serde(skip)]
    pub(crate) mode_difficulty: Option<bool>,
    #[serde(skip)]
    other_effects: bool,
    #[serde(skip)]
    pub auxiliary: Option<AuxiliaryGun>,
    #[serde(skip)]
    pub waterproof: bool,
    #[serde(skip)]
    pub wear: Option<GunModWear>,
    /// Whether this gunmod grants `IS_ARMOR` (e.g. `shoulder_strap`,
    /// `pistol_lanyard`, `belt_clip`) so its host firearm can be worn.
    #[serde(skip)]
    pub armor: bool,
    pub handling: i32,
    pub dispersion: i32,
    pub range: i32,
    pub loudness: i32,
    pub reload: i32,
    pub speed: i32,
    pub sight_dispersion: Option<u16>,
    pub aim_speed: Option<u16>,
    targets: Tags,
    excludes: Tags,
    categories: Vec<Tags>,
    excluded_categories: Vec<Tags>,
    blacklist: Tags,
    acceptable: Tags,
    ammo: Tags,
    magazines: BTreeMap<String, Tags>,
    weight_multiplier: Option<f64>,
    volume_multiplier: Option<f64>,
    ammo_multiplier: Option<f64>,
    damage: Vec<Impact>,
    special: bool,
}

/// What the information of a gun modification tells besides its own fields.
#[derive(Clone, Debug, PartialEq)]
pub struct GunModFacts<'a> {
    pub damage: i32,
    pub pierce: i32,
    /// The calibers that the gun takes with this part.
    pub ammo: &'a BTreeSet<String>,
    pub targets: &'a BTreeSet<String>,
    pub categories: &'a [BTreeSet<String>],
    pub excludes: &'a BTreeSet<String>,
    pub excluded_categories: &'a [BTreeSet<String>],
    /// Places that must stay free of other parts.
    pub blacklist: &'a BTreeSet<String>,
}

impl GunModStats {
    /// BN `item::gunmod_info`, which cuts the two figures to whole numbers.
    pub fn facts(&self) -> GunModFacts<'_> {
        let damage: f32 = self
            .damage
            .iter()
            .map(|unit| unit.amount * unit.damage_multiplier)
            .sum();
        GunModFacts {
            damage: damage as i32,
            pierce: self
                .damage
                .first()
                .map_or(0, |unit| unit.penetration as i32),
            ammo: &self.ammo,
            targets: &self.targets,
            categories: &self.categories,
            excludes: &self.excludes,
            excluded_categories: &self.excluded_categories,
            blacklist: &self.blacklist,
        }
    }

    pub(super) fn apply(&mut self, record: &Value) -> Result<()> {
        if let Some(v) = record.get("location") {
            self.location = String::deserialize(v)?;
        }
        if let Some(v) = record.get("install_time") {
            self.install_moves = if v.is_string() {
                food::duration(v).and_then(|n| n.checked_mul(i64::from(crate::MOVES_PER_TURN)))
            } else {
                v.as_i64()
            }
            .and_then(|n| u32::try_from(n).ok())
            .context("invalid install_time")?;
        }
        if let Some(v) = record.get("min_skills") {
            self.skills = Vec::<(String, u8)>::deserialize(v)?.into_iter().collect();
        }
        if let Some(v) = record.get("add_mod") {
            self.add_mod = locations(v)?;
        }
        if let Some(v) = record.get("magazine_adaptor") {
            self.magazines = Vec::<(String, Tags)>::deserialize(v)?.into_iter().collect();
        }
        for (name, field) in [
            ("mod_targets", &mut self.targets),
            ("mod_exclusions", &mut self.excludes),
            ("blacklist_mod", &mut self.blacklist),
            ("acceptable_ammo", &mut self.acceptable),
            ("ammo_modifier", &mut self.ammo),
        ] {
            tags(record, name, field)?;
        }
        for (key, field) in [
            ("mod_target_category", &mut self.categories),
            ("mod_exclusion_category", &mut self.excluded_categories),
        ] {
            if let Some(v) = record.get(key) {
                *field = Vec::deserialize(v)?;
            }
        }
        for (name, field) in [
            ("handling_modifier", &mut self.handling),
            ("dispersion_modifier", &mut self.dispersion),
            ("range_modifier", &mut self.range),
            ("loudness_modifier", &mut self.loudness),
            ("reload_modifier", &mut self.reload),
            ("speed", &mut self.speed),
        ] {
            if let Some(n) = assigned(record, name, i64::from(*field), Value::as_i64)? {
                *field = i32::try_from(n)?;
            }
        }
        for (name, field) in [
            ("aim_speed", &mut self.aim_speed),
            ("sight_dispersion", &mut self.sight_dispersion),
        ] {
            if let Some(n) = assigned(record, name, field.map_or(-1, i64::from), Value::as_i64)? {
                *field = if n == -1 {
                    None
                } else {
                    Some(u16::try_from(n)?)
                };
            }
        }
        for (name, field) in [
            ("weight_multiplier", &mut self.weight_multiplier),
            ("volume_multiplier", &mut self.volume_multiplier),
            ("ammo_to_fire_multiplier", &mut self.ammo_multiplier),
        ] {
            if let Some(v) = record.get(name) {
                *field = Some(
                    v.as_f64()
                        .filter(|&n| n.is_finite() && n > 0.)
                        .context("invalid gunmod multiplier")?,
                );
            }
        }
        if let Some(n) = assigned(
            record,
            "integral_weight",
            self.integral_weight_mg.unwrap_or_default(),
            weapon::mass_mg,
        )? {
            self.integral_weight_mg = Some(n);
        }
        if let Some(n) = assigned(
            record,
            "integral_volume",
            self.integral_volume_ml.unwrap_or_default(),
            weapon::volume_ml,
        )? {
            self.integral_volume_ml = Some(n);
        }
        damage::assign(record, "damage_modifier", &mut self.damage)?;
        // A second gun, automatic mode, UPS drain or special projectile needs
        // its own firing path. Never silently attach it as a passive bonus.
        if let Some(modes) = record.get("mode_modifier") {
            self.modes = super::modes::read(modes)?;
            self.special = true;
        }
        for key in ["consume_chance", "consume_divisor"] {
            if let Some(v) = record.get(key) {
                let stats = self.wear.get_or_insert_with(Default::default);
                let n = u32::deserialize(v)?;
                ensure!(n > 0, "invalid gunmod {key}");
                if key == "consume_chance" {
                    stats.chance = n;
                    self.special = true;
                } else {
                    stats.divisor = n;
                }
            }
        }
        if let Some(gun_data) = record.get("gun_data") {
            if gun_data.is_object() {
                self.auxiliary = Some(AuxiliaryGun::from_json(gun_data)?);
            }
        }
        self.other_effects |= [
            "gun_data",
            "ups_charges_modifier",
            "ups_charges_multiplier",
            "ammo_effects",
        ]
        .iter()
        .any(|key| record.get(key).is_some());
        self.special |= self.other_effects;
        Ok(())
    }

    pub(super) fn finish(&mut self, def: &ItemDefinition) {
        self.permanent = def.flags.contains("IRREMOVABLE");
        self.waterproof = def.id == "waterproof_gunmod"
            && def.flags.contains("WATERPROOF_GUN")
            && !self.location.is_empty()
            && !self.special
            && !def.count_by_charges;
        self.armor = def.flags.contains("IS_ARMOR")
            && !self.location.is_empty()
            && !self.other_effects
            && !def.count_by_charges
            && !self.special
            && !["MELEE_GUNMOD", "BRASS_CATCHER", "WATERPROOF_GUN"]
                .iter()
                .any(|&flag| def.flags.contains(flag));
        let conventional = !self.location.is_empty()
            && !self.other_effects
            && !def.count_by_charges
            && ![
                "MELEE_GUNMOD",
                "IS_ARMOR",
                "BRASS_CATCHER",
                "WATERPROOF_GUN",
            ]
            .iter()
            .any(|&flag| def.flags.contains(flag));
        let difficult = def.flags.contains("INSTALL_DIFFICULT");
        self.mode_difficulty = (conventional && !self.modes.is_empty()).then_some(difficult);
        self.wear = if conventional
            && def.flags.contains("CONSUMABLE")
            && !self.permanent
            && !difficult
            && self.modes.is_empty()
            && !self.conversion()
            && self.add_mod.is_empty()
            && self.ammo_multiplier.is_none()
        {
            Some(GunModWear {
                max_damage: def.max_damage.saturating_mul(1000),
                ..self.wear.unwrap_or_default()
            })
        } else {
            None
        };
        let passive = conventional && !self.special;
        self.difficult = passive && difficult;
        self.supported = passive && !self.difficult;
    }

    pub fn needs_installation_roll(&self, burst_fire: bool) -> bool {
        self.difficult || burst_fire && self.mode_difficulty == Some(true)
    }

    /// Whether the newest rules can fit the part to a gun.
    pub(crate) fn works(&self) -> bool {
        self.supported
            || self.difficult
            || self.adds_firing_modes()
            || self.waterproof
            || self.wear.is_some()
            || self.auxiliary.is_some()
            || self.armor
    }

    pub fn adds_firing_modes(&self) -> bool {
        self.mode_difficulty.is_some()
    }

    pub(crate) fn conversion(&self) -> bool {
        !self.ammo.is_empty() || !self.magazines.is_empty()
    }

    fn accepts(&self, gun: &ItemDefinition, base: &GunStats, part: &ItemDefinition) -> bool {
        let matches = |set: &Tags| set.is_subset(&gun.weapon_categories);
        if !(self.targets.is_empty()
            && self.categories.is_empty()
            && self.excludes.is_empty()
            && self.excluded_categories.is_empty())
        {
            return self.targets.contains(&gun.id)
                || (!self.excludes.contains(&gun.id)
                    && !self.excluded_categories.iter().any(matches)
                    && self.categories.iter().any(matches));
        }
        if self.location == "underbarrel"
            && gun.flags.contains("PUMP_ACTION")
            && !part.flags.contains("PUMP_RAIL_COMPATIBLE")
        {
            return false;
        }
        // A category or ammo match returns before BN's duplicate-property
        // checks. Some already waterproof models still accept the seals.
        if !self.acceptable.is_empty() {
            return !self.acceptable.is_disjoint(&base.ammo_types);
        }
        !(self.waterproof && base.reliability.waterproof
            || part.id == "tuned_mechanism" && base.reliability.never_jams)
    }

    fn attach(&self, gun: &mut GunStats, def: &ItemDefinition) {
        for (name, &count) in &self.add_mod {
            let amount = gun.mounts.slots.entry(name.clone()).or_default();
            *amount = amount.saturating_add(count);
        }
        gun.mounts.disable_sights |= def.flags.contains("DISABLE_SIGHTS");
        gun.reliability.waterproof |= def.flags.contains("WATERPROOF_GUN");
        gun.reliability.never_jams |= def.flags.contains("NEVER_JAMS");
        gun.reliability.non_fouling |= def.flags.contains("NON_FOULING");
        if let (Some(sight), Some(speed)) = (self.sight_dispersion, self.aim_speed) {
            gun.mounts.sights.push((sight, speed));
        }
        if !def.flags.contains("BIPOD") {
            gun.handling = gun.handling.saturating_add(self.handling);
        }
        gun.mounts.loudness = gun.mounts.loudness.saturating_add(self.loudness);
        gun.mounts.suppressed |= self.loudness < -20;
        gun.projectile.range = gun.projectile.range.saturating_add(self.range);
        gun.projectile.dispersion = gun.projectile.dispersion.saturating_add(self.dispersion);
        gun.projectile.speed = gun.projectile.speed.saturating_add(self.speed);
        gun.projectile.damage = damage::combine(&gun.projectile.damage, &self.damage, 1.);
        gun.reload_time = (i64::from(gun.reload_time).saturating_mul(100 + i64::from(self.reload))
            / 100)
            .clamp(0, i64::from(u32::MAX)) as u32;
        if let Some(multiplier) = self.ammo_multiplier {
            gun.ammo_to_fire = ((f64::from(gun.ammo_to_fire) * multiplier) as u16).max(1);
        }
        if !self.ammo.is_empty() {
            gun.ammo_types.clone_from(&self.ammo);
        }
        if !self.magazines.is_empty() {
            gun.magazines.clone_from(&self.magazines);
        }
    }
}

impl Catalog {
    pub fn gun_mod_stats(&self, kind: Item) -> Option<&GunModStats> {
        self.items.ranged.mods.get(&kind)
    }

    /// Non-removable factory parts are integral to the template. Unsupported
    /// factory attachments still occupy their original slot, e.g. an auxiliary gun.
    pub(crate) fn integral_mods(&self, weapon: Item) -> impl DoubleEndedIterator<Item = Item> + '_ {
        self.gun_stats(weapon)
            .into_iter()
            .flat_map(|g| {
                g.mounts
                    .built_in
                    .iter()
                    .chain(g.mounts.defaults.iter().filter(|id| {
                        self.item_kind(id)
                            .and_then(|k| self.gun_mod_stats(k))
                            .is_some_and(|m| !m.supported)
                    }))
            })
            .filter_map(|id| self.item_kind(id))
            .filter(|&k| self.gun_mod_stats(k).is_some())
    }

    pub(crate) fn default_mods(&self, weapon: Item) -> impl Iterator<Item = Item> + '_ {
        self.gun_stats(weapon)
            .into_iter()
            .flat_map(|g| &g.mounts.defaults)
            .filter_map(|id| self.item_kind(id))
            .filter(|&k| self.gun_mod_stats(k).is_some_and(|m| m.supported))
    }

    /// Compatibility with a newly spawned BN gun, including its defaults.
    pub fn configured_gun(
        &self,
        weapon: Item,
        parts: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let mut equipped: Vec<_> = self.default_mods(weapon).collect();
        equipped.extend_from_slice(parts);
        self.gun_with_parts(weapon, &equipped, GunModRules::Passive, &equipped)
    }

    /// Fit parts under advanced campaign rules without changing old callers.
    pub fn advanced_configured_gun(
        &self,
        weapon: Item,
        parts: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let mut equipped: Vec<_> = self.default_mods(weapon).collect();
        equipped.extend_from_slice(parts);
        self.gun_with_parts(weapon, &equipped, GunModRules::Advanced, &equipped)
    }

    /// Test a new loadout, including mechanisms that supply firing modes.
    pub fn burst_configured_gun(
        &self,
        weapon: Item,
        parts: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let mut equipped: Vec<_> = self.default_mods(weapon).collect();
        equipped.extend_from_slice(parts);
        self.gun_with_parts(weapon, &equipped, GunModRules::Burst, &equipped)
    }

    /// Include working seals, with all factory parts in their original slots.
    pub fn reliable_configured_gun(
        &self,
        weapon: Item,
        parts: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let mut equipped: Vec<_> = self.default_mods(weapon).collect();
        equipped.extend_from_slice(parts);
        self.gun_with_parts(weapon, &equipped, GunModRules::Reliability, &equipped)
    }

    /// Fit a newly spawned weapon with consumable parts and its factory equipment.
    pub fn wear_configured_gun(
        &self,
        weapon: Item,
        parts: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let mut equipped: Vec<_> = self.default_mods(weapon).collect();
        equipped.extend_from_slice(parts);
        self.gun_with_parts(weapon, &equipped, GunModRules::Wear, &equipped)
    }

    /// The stats of the gun in a vehicle turret, with its fitted parts.
    pub(crate) fn assembled_mounted(
        &self,
        weapon: Item,
        parts: &[Item],
        rules: GunModRules,
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let (_, base) = self.mounted_gun(weapon).ok_or(GunModError::Incompatible)?;
        self.assembled_from(
            base,
            weapon,
            parts,
            rules,
            &[],
            rules >= GunModRules::Auxiliary,
            false,
        )
    }

    /// A saved or live weapon carries its detachable factory parts explicitly.
    /// Do not regenerate parts removed before the checkpoint. A sawn barrel or
    /// stock needs no mount, because BN makes it with a saw.
    pub(crate) fn assembled_gun(
        &self,
        weapon: Item,
        parts: &[Item],
        rules: GunModRules,
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        self.gun_with_parts(weapon, parts, rules, &[])
    }

    /// As [`Catalog::assembled_gun`], but the parts of `by_hand` must fit
    /// their mounts, also a sawn one.
    pub(crate) fn gun_with_parts(
        &self,
        weapon: Item,
        parts: &[Item],
        rules: GunModRules,
        by_hand: &[Item],
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        self.gun_with_parts_aux(
            weapon,
            parts,
            rules,
            by_hand,
            rules >= GunModRules::Auxiliary,
            false,
        )
    }

    pub(crate) fn gun_with_parts_aux(
        &self,
        weapon: Item,
        parts: &[Item],
        rules: GunModRules,
        by_hand: &[Item],
        auxiliary: bool,
        slings: bool,
    ) -> Result<Cow<'_, GunStats>, GunModError> {
        let base = self.gun_stats(weapon).ok_or(GunModError::Incompatible)?;
        self.assembled_from(base, weapon, parts, rules, by_hand, auxiliary, slings)
    }

    #[allow(clippy::too_many_arguments)]
    fn assembled_from<'a>(
        &'a self,
        base: &'a GunStats,
        weapon: Item,
        parts: &[Item],
        rules: GunModRules,
        by_hand: &[Item],
        auxiliary: bool,
        slings: bool,
    ) -> Result<Cow<'a, GunStats>, GunModError> {
        use GunModError::*;
        let advanced = rules >= GunModRules::Advanced;
        let burst = rules >= GunModRules::Burst;
        let reliability = rules >= GunModRules::Reliability;
        if parts.is_empty() && self.integral_mods(weapon).next().is_none() {
            return Ok(Cow::Borrowed(base));
        }
        let def = self.definition_for_item(weapon).ok_or(Incompatible)?;
        let mut gun = base.clone();
        let mut seen = BTreeSet::new();
        let mut conversion = false;
        for kind in self.integral_mods(weapon) {
            let part = self.gun_mod_stats(kind).expect("integral part");
            seen.insert(kind);
            if let Some(n) = gun.mounts.slots.get_mut(&part.location) {
                *n = n.saturating_sub(1);
            }
            part.attach(
                &mut gun,
                self.definition_for_item(kind).expect("integral part"),
            );
        }
        for &kind in parts {
            let part = self.gun_mod_stats(kind).ok_or(Missing)?;
            // BN does not check a fitted part again. A power part needs no mount.
            if self.ups_part(weapon, kind) {
                part.attach(&mut gun, self.definition_for_item(kind).ok_or(Missing)?);
                continue;
            }
            if !(part.supported
                || advanced && part.difficult
                || burst && part.adds_firing_modes()
                || reliability && part.waterproof
                || rules >= GunModRules::Wear && part.wear.is_some()
                || auxiliary && part.auxiliary.is_some()
                || slings && part.armor)
            {
                return Err(Unsupported);
            }
            if !seen.insert(kind) {
                return Err(Duplicate);
            }
            let item = self.definition_for_item(kind).ok_or(Missing)?;
            if matches!(item.id.as_str(), "barrel_small" | "stock_small")
                && !by_hand.contains(&kind)
            {
                if let Some(slots) = gun.mounts.slots.get_mut(&part.location) {
                    *slots = slots.saturating_sub(1);
                }
                part.attach(&mut gun, item);
                continue;
            }
            let slots = gun.mounts.slots.get_mut(&part.location).ok_or(NoMount)?;
            *slots = slots.checked_sub(1).ok_or(MountFull)?;
            if (!base.mounts.defaults.contains(&item.id) && !part.accepts(def, base, item))
                || part
                    .blacklist
                    .iter()
                    .any(|slot| gun.mounts.slots.contains_key(slot))
                || (!advanced && part.conversion() && conversion)
            {
                return Err(Incompatible);
            }
            conversion |= part.conversion();
            part.attach(&mut gun, item);
        }
        if burst {
            // BN inserts parts before the base weapon. The earliest fitted
            // part wins each duplicate key, even when it replaces DEFAULT.
            for kind in self
                .integral_mods(weapon)
                .chain(parts.iter().copied())
                .rev()
            {
                let part = self.gun_mod_stats(kind).expect("fitted part");
                if part.adds_firing_modes() {
                    gun.modes.extend(part.modes.clone());
                }
            }
        }
        if conversion && advanced {
            // BN takes the first caliber replacement and first magazine
            // adapter independently, including those supplied at the factory.
            let fitted = || {
                self.integral_mods(weapon)
                    .chain(parts.iter().copied())
                    .filter_map(|k| self.gun_mod_stats(k))
            };
            if let Some(p) = fitted().find(|p| !p.ammo.is_empty()) {
                gun.ammo_types.clone_from(&p.ammo);
            }
            if let Some(p) = fitted().find(|p| !p.magazines.is_empty()) {
                gun.magazines.clone_from(&p.magazines);
                // Speedloaders leave a revolver's cylinder integral.
                let magazine = gun
                    .ammo_types
                    .iter()
                    .next()
                    .and_then(|ammo| gun.magazines.get(ammo))
                    .and_then(|mags| mags.iter().next())
                    .and_then(|id| self.item_definition(id));
                if magazine.is_some_and(|m| !m.flags.contains("SPEEDLOADER")) {
                    gun.clip_size = 0;
                }
            }
        }
        if conversion && !gun.integral() {
            gun.magazines
                .retain(|ammo, _| gun.ammo_types.contains(ammo));
            if gun.magazines.is_empty() && !advanced {
                return Err(Incompatible);
            }
        }
        let iron = if gun.mounts.disable_sights {
            90
        } else {
            base.sight_dispersion
        };
        gun.sight_dispersion = gun
            .mounts
            .sights
            .iter()
            .map(|&(sight, _)| sight)
            .fold(iron, u16::min);
        Ok(Cow::Owned(gun))
    }

    pub(crate) fn fitted_dimensions(
        &self,
        gun: Item,
        parts: &[Item],
        base: (u64, u64),
        exact: bool,
    ) -> (u64, u64) {
        let (mut weight, mut volume) = base;
        let (mut mass, mut size) = (0i64, 0i64);
        for kind in self.integral_mods(gun).chain(parts.iter().copied()) {
            let def = self.definition_for_item(kind).expect("installed gunmod");
            let part = self.gun_mod_stats(kind).expect("installed gunmod");
            if let Some(n) = part.weight_multiplier {
                weight = (weight as f64 * n) as u64;
            }
            if let Some(n) = part.volume_multiplier {
                volume = (volume as f64 * n) as u64;
            }
            mass = mass.saturating_add(part.integral_weight_mg.unwrap_or(def.weight_mg));
            let own = if exact && def.no_volume {
                0
            } else {
                def.volume_ml
            };
            size = size.saturating_add(part.integral_volume_ml.unwrap_or(own));
            if def.id == "barrel_small" {
                let ml = self.gun_stats(gun).expect("gun").mounts.barrel();
                size = size.saturating_sub(ml as i64);
                mass = mass.saturating_sub(ml.saturating_mul(1000).min(i64::MAX as u64) as i64);
            }
        }
        (
            weight.saturating_add_signed(mass).max(base.0 / 100),
            volume.saturating_add_signed(size).max(base.1 / 100),
        )
    }
}

#[cfg(test)]
mod barrel_tests {
    use super::*;

    /// BN reads the old `barrel_length` and then `barrel_volume` into one
    /// value, so a gun with the old name alone has a barrel to saw.
    #[test]
    fn the_old_barrel_length_is_a_barrel() {
        let mut mounts = Mounts::default();
        let old = serde_json::json!({"barrel_length":"500 ml"});
        mounts.apply(&old).unwrap();
        assert_eq!(mounts.barrel(), 500);
        let new = serde_json::json!({"barrel_volume":"250 ml"});
        mounts.apply(&new).unwrap();
        assert_eq!(mounts.barrel(), 250);
    }
}
