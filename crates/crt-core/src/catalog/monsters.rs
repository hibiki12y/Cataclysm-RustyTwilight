//! Resolve MONSTER and SPECIES in the order used by BN's generic_factory.
//! A derived monster copies the version of its parent available at load time.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

mod contact;
mod guns;
mod traits;
pub(crate) use guns::{Firearm, GunAttack, GunPayload, MonsterGuns, Round};

use super::combat::MonsterSource;
use super::items::{assigned, tags};
use super::{MonsterCombat, ZombieKind, ZombieStats};
use crate::{
    attitude::{Factions, Relations},
    FactionRelation,
};

/// Resolved separately from older campaign monster fingerprints.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct PetFood {
    pub food: BTreeSet<String>,
    pub tamer_traits: Vec<BTreeSet<String>>,
    pub tame_skill: Option<String>,
    pub tame_min_skill: i32,
}

impl PetFood {
    fn apply(&mut self, record: &Value) -> Result<()> {
        if record["delete"]["petfood"] == "food" {
            self.food.clear();
        }
        if let Some(value) = record.get("petfood") {
            ensure!(value.is_object(), "invalid monster petfood");
            tags(value, "food", &mut self.food)?;
            if let Some(traits) = value.get("tamer_traits") {
                self.tamer_traits = serde_json::from_value(traits.clone())?;
            }
            if let Some(skill) = value.get("tame_skill") {
                self.tame_skill = Some(serde_json::from_value(skill.clone())?);
            }
            number(value, "tame_min_skill", &mut self.tame_min_skill)?;
        }
        Ok(())
    }
}

/// Store the exact BN float bits for equality and campaign fingerprints.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
struct TrainingMultiplier(u32);

impl TrainingMultiplier {
    fn read(row: &Value, key: &str, default: f32) -> Result<Self> {
        let value = match row.get(key) {
            Some(n) => n.as_f64().with_context(|| format!("invalid {key}"))? as f32,
            None => default,
        };
        ensure!(value.is_finite() && value > 0., "invalid {key}");
        Ok(Self(value.to_bits()))
    }

    /// BN promotes the single-precision multiplier to double for std::pow.
    fn scale(self, base: f64, level: u16) -> f64 {
        base * f64::from(f32::from_bits(self.0)).powf(f64::from(level))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PetTraining {
    pub(crate) skill: String,
    pub(crate) min_skill: u16,
    pub(crate) max_level: u16,
    hp: TrainingMultiplier,
    melee: TrainingMultiplier,
    dodge: TrainingMultiplier,
    /// A flag stays unlocked from its earliest listed level onward.
    level_flags: BTreeMap<String, u16>,
}

impl PetTraining {
    fn read(row: &Value) -> Result<Self> {
        fn level(row: &Value, key: &str, default: u16) -> Result<u16> {
            row.get(key).map_or(Ok(default), |n| {
                serde_json::from_value(n.clone()).with_context(|| format!("invalid {key}"))
            })
        }

        ensure!(row.is_object(), "invalid monster pet_training");
        let mut level_flags = BTreeMap::new();
        if let Some(entries) = row.get("level_flags") {
            for entry in entries.as_array().context("invalid training level_flags")? {
                let threshold = level(entry, "level", 0)?;
                for flag in entry["flags"]
                    .as_array()
                    .context("invalid training flags")?
                {
                    let flag = identifier(flag)?.to_owned();
                    let first = level_flags.entry(flag).or_insert(threshold);
                    *first = (*first).min(threshold);
                }
            }
        }
        Ok(Self {
            skill: row
                .get("skill")
                .map(identifier)
                .transpose()?
                .unwrap_or("survival")
                .to_owned(),
            min_skill: level(row, "min_skill", 3)?,
            max_level: level(row, "max_level", 3)?,
            hp: TrainingMultiplier::read(row, "hp_mult", 1.2)?,
            melee: TrainingMultiplier::read(row, "melee_mult", 1.15)?,
            dodge: TrainingMultiplier::read(row, "dodge_mult", 1.15)?,
            level_flags,
        })
    }

    /// BN caps levels when training finishes. Stat queries use the saved level.
    pub(crate) fn max_hp(&self, base: u16, level: u16) -> u16 {
        self.hp.scale(f64::from(base), level) as u16
    }

    pub(crate) fn melee(&self, base: f32, level: u16) -> f32 {
        self.melee.scale(f64::from(base), level) as f32
    }

    pub(crate) fn dodge(&self, base: f32, level: u16) -> f32 {
        self.dodge.scale(f64::from(base), level) as f32
    }

    pub(crate) fn has_flag(&self, level: u16, flag: &str) -> bool {
        level > 0
            && self
                .level_flags
                .get(flag)
                .is_some_and(|&first| first <= level)
    }
}

/// The `path_settings` of a species, which BN's planners read. A species without them, or
/// with `max_dist` 0, never plans a way round.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PathSettings {
    pub(crate) max_dist: u16,
    pub(crate) max_length: Option<u16>,
    pub(crate) bash_strength: Option<u16>,
    pub(crate) allow_open_doors: bool,
    pub(crate) avoid_traps: bool,
    pub(crate) avoid_sharp: bool,
    pub(crate) avoid_rough: bool,
}

impl PathSettings {
    /// A child keeps the settings that it does not name.
    fn apply(&mut self, row: &Value) {
        let number = |key| row[key].as_i64().map(|n| n.clamp(0, 65535) as u16);
        if let Some(n) = number("max_dist") {
            self.max_dist = n;
        }
        self.max_length = number("max_length").or(self.max_length);
        self.bash_strength = number("bash_strength").or(self.bash_strength);
        for (key, value) in [
            ("allow_open_doors", &mut self.allow_open_doors),
            ("avoid_traps", &mut self.avoid_traps),
            ("avoid_sharp", &mut self.avoid_sharp),
            ("avoid_rough", &mut self.avoid_rough),
        ] {
            if let Some(b) = row[key].as_bool() {
                *value = b;
            }
        }
    }
}

/// Resolved spawn-time fields. Noncombatants can be immobile or lack a melee attack.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MonsterDefinition {
    pub id: String,
    pub name: String,
    /// The gettext context of `name`. Not part of the rules, so no save
    /// knows it.
    #[serde(skip)]
    pub name_context: Option<String>,
    /// The plural English form of `name`, when BN gives `str_pl`.
    #[serde(skip)]
    pub name_plural: Option<String>,
    pub symbol: String,
    /// BN computes these during loading, before final armor and mod adjustments.
    #[serde(skip)]
    pub difficulty: i32,
    #[serde(skip)]
    pub difficulty_base: i32,
    pub hp: u16,
    pub speed: u16,
    pub vision_night: u16,
    /// Only worlds with light-dependent perception use daytime vision.
    #[serde(skip)]
    pub vision_day: u16,
    /// Mount capacity has its own revisioned fingerprint.
    #[serde(skip)]
    pub weight_mg: i64,
    #[serde(skip)]
    pub(crate) bodytype: String,
    #[serde(skip)]
    pub(crate) volume_ml: u64,
    #[serde(skip)]
    pub(crate) mount_ratio_millionths: u32,
    #[serde(skip)]
    pub(crate) petfood: PetFood,
    /// Only new native companion campaigns fingerprint these BN fields.
    #[serde(skip)]
    pub(crate) starting_ammo: BTreeMap<String, u32>,
    #[serde(skip)]
    pub(crate) mech_battery: Option<String>,
    #[serde(skip)]
    pub(crate) mech_weapon: Option<String>,
    #[serde(skip)]
    pub(crate) mech_str_bonus: u16,
    /// The item a deactivated robot or summon becomes. Only the robot
    /// control revision fingerprints it.
    #[serde(skip)]
    pub(crate) revert_to_itype: Option<String>,
    /// BN monster phase. Only the rules for burning bodies fingerprint it.
    #[serde(skip)]
    pub(crate) liquid: bool,
    /// Gun attacks in definition order. Loading and firing rules each
    /// fingerprint the fields they use.
    #[serde(skip)]
    pub(crate) guns: Vec<GunAttack>,
    #[serde(skip)]
    pub(crate) pet_training: Option<PetTraining>,
    /// PLAYER_CLOSE is BN's serialized name for the HOSTILE_CLOSE trigger.
    #[serde(skip)]
    pub(crate) fear_triggers: BTreeSet<String>,
    /// BN scents_tracked and scents_ignored: scent types of a survivor.
    #[serde(skip)]
    pub(crate) scents_tracked: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) scents_ignored: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) traits: traits::MonsterTraits,
    #[serde(skip)]
    pub tactics: super::Tactics,
    #[serde(skip)]
    pub(crate) blows: contact::BlowTraits,
    /// Only the new monster movement reads these.
    #[serde(skip)]
    pub(crate) path: PathSettings,
    #[cfg(feature = "lua")]
    #[serde(skip)]
    pub(crate) lua_ai: super::mods::AiDefinition,
    #[serde(skip)]
    pub life: super::LifeCycle,
    /// BN monster::make_fungus target. Older campaigns ignore this rule.
    #[serde(skip)]
    pub fungalize_into: Option<String>,
    pub melee_dice: u8,
    pub melee_dice_sides: u8,
    pub attack_cost: u16,
    pub aggression: i32,
    pub morale: i32,
    pub aggro_character: bool,
    pub tracking_distance: u16,
    pub default_faction: String,
    pub player_relation: FactionRelation,
    pub flags: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) flag_bits: super::flags::MonFlags,
    pub species: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) species_bits: super::flags::MonSpecies,
    #[serde(skip)]
    pub categories: BTreeSet<String>,
    pub death_drops: Option<String>,
    /// Hashed separately only when the mission enables typed combat.
    #[serde(skip)]
    pub combat: MonsterCombat,
    /// An anonymous distribution, or further groups appended by extend.death_drops.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) extra_death_drops: Vec<Value>,
}

impl MonsterDefinition {
    pub(crate) fn sync_flag_bits(&mut self) {
        self.flag_bits = super::flags::MonFlags::from_names(&self.flags);
        self.species_bits = super::flags::MonSpecies::from_names(&self.species);
    }

    #[inline]
    pub(crate) fn has_flag(&self, flag: &str) -> bool {
        match super::flags::MonFlags::bit(flag) {
            0 => self.flags.contains(flag),
            mask => self.flag_bits.has(mask),
        }
    }

    pub fn stats(&self) -> ZombieStats {
        ZombieStats {
            hp: self.hp,
            speed: self.speed,
            vision_night: self.vision_night,
            melee_dice: self.melee_dice,
            melee_dice_sides: self.melee_dice_sides,
            attack_cost: self.attack_cost,
        }
    }

    fn blank() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            name_context: None,
            name_plural: None,
            symbol: "?".into(),
            difficulty: 0,
            difficulty_base: 0,
            hp: 0,
            speed: 0,
            vision_night: 1,
            vision_day: 40,
            weight_mg: 0,
            bodytype: String::new(),
            volume_ml: 0,
            mount_ratio_millionths: 300_000,
            petfood: PetFood::default(),
            starting_ammo: BTreeMap::new(),
            mech_battery: None,
            mech_weapon: None,
            mech_str_bonus: 0,
            revert_to_itype: None,
            liquid: false,
            guns: Vec::new(),
            pet_training: None,
            fear_triggers: BTreeSet::new(),
            scents_tracked: BTreeSet::new(),
            scents_ignored: BTreeSet::new(),
            traits: Default::default(),
            blows: Default::default(),
            tactics: super::Tactics::default(),
            path: Default::default(),
            #[cfg(feature = "lua")]
            lua_ai: Default::default(),
            life: super::LifeCycle::default(),
            fungalize_into: None,
            melee_dice: 0,
            melee_dice_sides: 0,
            attack_cost: 100,
            aggression: 0,
            morale: 0,
            aggro_character: true,
            tracking_distance: 8,
            default_faction: String::new(),
            player_relation: FactionRelation::default(),
            flags: BTreeSet::new(),
            flag_bits: super::flags::MonFlags::default(),
            species: BTreeSet::new(),
            species_bits: super::flags::MonSpecies::default(),
            categories: BTreeSet::new(),
            death_drops: None,
            combat: MonsterCombat::default(),
            extra_death_drops: Vec::new(),
        }
    }

    fn apply(&mut self, record: &Value) -> Result<()> {
        if let Some(raw) = record.get("name") {
            let name = raw
                .as_str()
                .or_else(|| raw["str"].as_str())
                .or_else(|| raw["str_sp"].as_str())
                .context("invalid name")?;
            ensure!(!name.chars().any(char::is_control), "invalid name");
            name.clone_into(&mut self.name);
            self.name_context = raw["ctxt"].as_str().map(str::to_owned);
            self.name_plural = raw["str_pl"].as_str().map(str::to_owned);
        }
        if let Some(symbol) = record.get("symbol") {
            let symbol = symbol
                .as_str()
                .filter(|s| s.width() == 1 && !s.chars().any(char::is_control))
                .context("expected a one-cell symbol")?;
            symbol.clone_into(&mut self.symbol);
        }
        if let Some(bodytype) = record.get("bodytype") {
            bodytype
                .as_str()
                .context("invalid monster bodytype")?
                .clone_into(&mut self.bodytype);
        }
        if let Some(faction) = record.get("default_faction") {
            faction
                .as_str()
                .filter(|s| !s.chars().any(char::is_control))
                .context("invalid default_faction")?
                .clone_into(&mut self.default_faction);
        }
        if let Some(aggro) = record.get("aggro_character") {
            self.aggro_character = aggro.as_bool().context("invalid aggro_character")?;
        }
        for key in ["relative", "proportional", "extend", "delete"] {
            if let Some(value) = record.get(key) {
                ensure!(value.is_object(), "invalid {key} object");
            }
        }
        if number(record, "hp", &mut self.hp)? {
            ensure!(self.hp > 0, "hp must be positive");
        }
        if let Some(mass) = assigned(record, "weight", self.weight_mg, super::weapon::mass_mg)? {
            self.weight_mg = mass;
        }
        if let Some(value) = record.get("mountable_weight_ratio") {
            let ratio = value
                .as_f64()
                .filter(|r| (0.0..=1000.0).contains(r))
                .context("invalid monster mountable_weight_ratio")?;
            self.mount_ratio_millionths = (ratio * 1_000_000.0).round() as u32;
        }
        number(record, "diff", &mut self.difficulty_base)?;
        self.petfood.apply(record)?;
        if let Some(ammo) = record.get("starting_ammo") {
            self.starting_ammo =
                serde_json::from_value(ammo.clone()).context("invalid starting_ammo")?;
        }
        for (key, field) in [
            ("mech_battery", &mut self.mech_battery),
            ("mech_weapon", &mut self.mech_weapon),
        ] {
            if let Some(value) = record.get(key) {
                *field = value
                    .as_str()
                    .with_context(|| format!("invalid {key}"))?
                    .split_whitespace()
                    .next()
                    .filter(|s| *s != "null")
                    .map(str::to_owned);
            }
        }
        number(record, "mech_str_bonus", &mut self.mech_str_bonus)?;
        if let Some(target) = record.get("revert_to_itype") {
            self.revert_to_itype = if target == "" {
                None
            } else {
                Some(
                    identifier(target)
                        .context("invalid revert_to_itype")?
                        .to_owned(),
                )
            };
        }
        if let Some(phase) = record.get("phase") {
            self.liquid = phase == "LIQUID";
        }
        // BN inherits an omitted profile but a new object starts from mtype defaults.
        if let Some(profile) = record.get("pet_training") {
            self.pet_training = Some(PetTraining::read(profile)?);
        }
        guns::gun_attacks(record, &mut self.guns)?;
        self.path.apply(&record["path_settings"]);
        self.tactics.apply(record)?;
        self.tactics.declare(record);
        self.traits.apply(record)?;
        self.blows.apply(record);
        #[cfg(feature = "lua")]
        self.lua_ai.apply(record);
        self.life.apply(record)?;
        if let Some(target) = record.get("fungalize_into") {
            self.fungalize_into = if target == "" {
                None
            } else {
                Some(
                    identifier(target)
                        .context("invalid fungalize_into")?
                        .to_owned(),
                )
            };
        }
        number(record, "speed", &mut self.speed)?;
        number(record, "vision_night", &mut self.vision_night)?;
        number(record, "vision_day", &mut self.vision_day)?;
        number(record, "melee_dice", &mut self.melee_dice)?;
        number(record, "melee_dice_sides", &mut self.melee_dice_sides)?;
        number(record, "attack_cost", &mut self.attack_cost)?;
        number(record, "aggression", &mut self.aggression)?;
        number(record, "morale", &mut self.morale)?;
        number(record, "tracking_distance", &mut self.tracking_distance)?;
        ensure!(
            (-100..=100).contains(&self.aggression),
            "aggression out of range"
        );
        tags(record, "flags", &mut self.flags)?;
        tags(record, "species", &mut self.species)?;
        tags(record, "fear_triggers", &mut self.fear_triggers)?;
        tags(record, "scents_tracked", &mut self.scents_tracked)?;
        tags(record, "scents_ignored", &mut self.scents_ignored)?;
        tags(record, "categories", &mut self.categories)?;
        if let Some(drops) = record.get("death_drops") {
            self.extra_death_drops.clear();
            self.death_drops = if drops.as_str() == Some("") {
                None
            } else if drops.is_string() {
                Some(identifier(drops).context("invalid death_drops")?.to_owned())
            } else {
                ensure!(drops.is_object() || drops.is_array(), "invalid death_drops");
                self.extra_death_drops.push(drops.clone());
                None
            };
        }
        if let Some(drops) = record["extend"].get("death_drops") {
            ensure!(
                drops.is_object() || drops.is_array() || identifier(drops).is_ok(),
                "invalid extend.death_drops"
            );
            self.extra_death_drops.push(drops.clone());
        }
        Ok(())
    }
}

fn number<T: Copy + Into<i64> + TryFrom<i64>>(
    record: &Value,
    key: &str,
    slot: &mut T,
) -> Result<bool> {
    if let Some(value) = assigned(record, key, (*slot).into(), Value::as_i64)? {
        *slot = T::try_from(value)
            .ok()
            .with_context(|| format!("{key} out of range"))?;
        return Ok(true);
    }
    Ok(false)
}

fn identifier(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .context("expected a nonempty id")
}

#[derive(Clone, Debug, Default)]
pub(super) struct MonsterCatalog {
    pub(super) preview_only: BTreeSet<String>,
    pub(super) definitions: BTreeMap<String, MonsterDefinition>,
    /// Creatures that only a spell of a later wave calls. The list above is
    /// part of older saves, so these are found by their id alone.
    pub(super) later: BTreeMap<String, MonsterDefinition>,
    /// What the factions of all monsters think of each other.
    pub(super) relations: Relations,
}

impl MonsterCatalog {
    /// MONSTER_RESILIENCE as in `mtype::finalize`. Nobody starts without
    /// health, and CRT counts no more of it than a `u16` holds.
    pub(super) fn scaled(&self, percent: u32) -> Self {
        let mut all = self.clone();
        let every = (all.definitions.values_mut()).chain(all.later.values_mut());
        for def in every.filter(|def| def.hp > 0 && !def.has_flag("RIDEABLE_MECH")) {
            let hp = u32::from(def.hp) * percent / 100;
            def.hp = hp.clamp(1, u32::from(u16::MAX)) as u16;
        }
        all
    }
}

impl crate::Catalog {
    /// What the monsters of faction `source` think of those of `target`.
    pub(crate) fn faction_relation(&self, source: &str, target: &str) -> FactionRelation {
        self.monsters.relations.between(source, target)
    }

    /// A crowd often shares a faction. Resolve its relation to itself once
    /// per search, including factions that fight their own kind.
    pub(crate) fn rival_factions<'a>(&'a self, source: &'a str) -> impl Fn(&str) -> bool + 'a {
        let rival = move |target: &str| {
            matches!(
                self.faction_relation(source, target),
                FactionRelation::ByMood | FactionRelation::Hate
            )
        };
        let own = rival(source);
        move |target| if source == target { own } else { rival(target) }
    }

    pub(crate) fn faction_rules(&self) -> u64 {
        self.monsters.relations.rules()
    }
}

#[derive(Default)]
pub(super) struct Sources {
    monsters: Factory,
    species: Factory,
    fixed: BTreeSet<ZombieKind<'static>>,
    last_file: Option<Arc<Path>>,
}

/// Where a monster was defined. Only an error formats the path string.
#[derive(Clone)]
struct Location {
    file: Arc<Path>,
    index: usize,
}

impl fmt::Display for Location {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} entry {}", self.file.display(), self.index)
    }
}

struct Source {
    id: String,
    template: bool,
    parent: Option<String>,
    location: Location,
    record: Value,
}

impl Source {
    fn sets(&self, key: &str) -> bool {
        self.record.get(key).is_some()
            || self.record["relative"].get(key).is_some()
            || self.record["proportional"].get(key).is_some()
    }
}

/// Retry forward references in FIFO passes. A later redefinition of the
/// same id must not change an already loaded child.
#[derive(Default)]
struct Factory(Vec<Source>);

impl Factory {
    fn resolve<'a, T: Default + Clone>(
        &'a self,
        apply: impl Fn(&mut T, &'a Source) -> Result<()>,
    ) -> Result<BTreeMap<String, T>> {
        let mut concrete = BTreeMap::<String, T>::new();
        let mut templates = BTreeMap::new();
        let mut pending: Vec<_> = self.0.iter().collect();
        while !pending.is_empty() {
            let count = pending.len();
            let mut deferred = Vec::new();
            for src in pending {
                let mut fields = if let Some(parent) = &src.parent {
                    let Some(base) = concrete.get(parent).or_else(|| templates.get(parent)) else {
                        deferred.push(src);
                        continue;
                    };
                    base.clone()
                } else {
                    T::default()
                };
                apply(&mut fields, src).with_context(|| format!("{}: {}", src.location, src.id))?;
                let output = if src.template {
                    &mut templates
                } else {
                    &mut concrete
                };
                output.insert(src.id.clone(), fields);
            }
            if deferred.len() == count {
                let waiting: BTreeMap<_, _> = deferred.iter().map(|&s| (&s.id, s)).collect();
                for src in &deferred {
                    let parent = src.parent.as_ref().expect("deferred parent");
                    ensure!(
                        waiting.contains_key(parent),
                        "{}: {} missing copy-from target {parent}",
                        src.location,
                        src.id
                    );
                }
                let mut visited = BTreeSet::new();
                let mut src = deferred[0];
                while visited.insert(&src.id) {
                    src = waiting[src.parent.as_ref().expect("deferred parent")];
                }
                bail!("{}: copy-from cycle involving {}", src.location, src.id);
            }
            pending = deferred;
        }
        Ok(concrete)
    }
}

impl Sources {
    pub(super) fn begin_layer(&mut self) {
        self.fixed.clear();
    }
    pub(super) fn add(&mut self, record: Value, file: &Path, index: usize) -> Result<()> {
        let (id, template) = match (record.get("id"), record.get("abstract")) {
            (Some(id), None) => (identifier(id)?, false),
            (None, Some(id)) => (identifier(id)?, true),
            _ => bail!("expected exactly one monster id or abstract"),
        };
        let factory = if record["type"] == "SPECIES" {
            &mut self.species
        } else {
            if !template {
                if let Some(kind) = ZombieKind::ALL.into_iter().find(|kind| kind.id() == id) {
                    ensure!(self.fixed.insert(kind), "duplicate MONSTER {id}");
                }
            }
            &mut self.monsters
        };
        let file = match &self.last_file {
            Some(cached) if cached.as_ref() == file => Arc::clone(cached),
            _ => {
                let shared: Arc<Path> = file.into();
                self.last_file = Some(Arc::clone(&shared));
                shared
            }
        };
        factory.0.push(Source {
            id: id.to_owned(),
            template,
            parent: record
                .get("copy-from")
                .map(identifier)
                .transpose()
                .with_context(|| format!("{id} copy-from"))?
                .map(str::to_owned),
            location: Location { file, index },
            record,
        });
        Ok(())
    }

    pub(super) fn resolve(self, factions: &Factions) -> Result<MonsterCatalog> {
        #[derive(Default, Clone)]
        struct Species {
            flags: BTreeSet<String>,
            fear: BTreeSet<String>,
            temper: traits::Temper,
        }
        let species = self.species.resolve(|s: &mut Species, src| {
            let inherited = src.parent.is_some();
            traits::triggers(
                &src.record,
                "anger_triggers",
                inherited,
                &mut s.temper.anger,
            )?;
            let placate = &mut s.temper.placate;
            traits::triggers(&src.record, "placate_triggers", inherited, placate)?;
            tags(&src.record, "flags", &mut s.flags)?;
            tags(&src.record, "fear_triggers", &mut s.fear)
        })?;
        let mut catalog = MonsterCatalog::default();
        let monsters = self
            .monsters
            .resolve(|fields: &mut Loaded, src| fields.apply(src))?;
        for (id, fields) in monsters {
            let Some(mut definition) = fields.definition else {
                catalog.preview_only.insert(id);
                continue;
            };
            for group in &definition.species {
                if let Some(s) = species.get(group) {
                    definition.flags.extend(s.flags.iter().cloned());
                    definition.fear_triggers.extend(s.fear.iter().cloned());
                    let temper = &mut definition.traits.temper;
                    temper.anger.extend(s.temper.anger.iter().cloned());
                    temper.placate.extend(s.temper.placate.iter().cloned());
                }
            }
            definition.player_relation = factions
                .to_player(&definition.default_faction)
                .with_context(|| format!("MONSTER {id}"))?;
            if definition.name.is_empty() {
                definition.name.clone_from(&id);
            }
            definition.id.clone_from(&id);
            definition.volume_ml = fields.combat.volume_ml as u64;
            definition.combat = fields.combat.finish(&definition.flags);
            definition.sync_flag_bits();
            catalog.definitions.insert(id, definition);
        }
        let used = catalog.definitions.values();
        catalog.relations = Relations::new(factions, used.map(|d| d.default_faction.as_str()))?;
        Ok(catalog)
    }
}

/// A preview-only id does not need valid combat fields. Keep partial templates
/// until a child supplies HP, then apply the full chain before any overrides.
#[derive(Clone, Default)]
struct Loaded<'a> {
    definition: Option<MonsterDefinition>,
    partial: Vec<&'a Source>,
    has_vision: bool,
    combat: MonsterSource,
    attacks: BTreeSet<String>,
    emissions: BTreeSet<String>,
}

impl<'a> Loaded<'a> {
    fn apply(&mut self, src: &'a Source) -> Result<()> {
        let mission = !src.template && ZombieKind::ALL.iter().any(|kind| kind.id() == src.id);
        self.has_vision |= src.sets("vision_night");
        if self.definition.is_none() && !src.sets("hp") && !mission {
            self.partial.push(src);
            return Ok(());
        }
        let def = self.definition.get_or_insert_with(MonsterDefinition::blank);
        for parent in self.partial.drain(..) {
            difficulty_ids(&parent.record, &mut self.attacks, &mut self.emissions);
            self.combat
                .apply(&parent.record)
                .and_then(|_| def.apply(&parent.record))
                .with_context(|| format!("{}: {}", parent.location, parent.id))?;
        }
        self.combat.apply(&src.record)?;
        def.apply(&src.record)?;
        difficulty_ids(&src.record, &mut self.attacks, &mut self.emissions);
        let attacks = self
            .attacks
            .iter()
            .filter(|id| {
                !matches!(
                    id.as_str(),
                    "PARROT" | "PARROT_AT_DANGER" | "EAT_CROP" | "EAT_FOOD"
                )
            })
            .count();
        def.difficulty = self.combat.difficulty(
            def,
            src.record["melee_cut"].as_i64().unwrap_or(0),
            attacks + 8 * self.emissions.len(),
        );
        if mission {
            ensure!(self.has_vision, "missing vision_night");
            def.stats().validate()?;
        }
        Ok(())
    }
}

/// Difficulty counts all BN specials, including actions not simulated in combat.
fn difficulty_ids(row: &Value, attacks: &mut BTreeSet<String>, emissions: &mut BTreeSet<String>) {
    let replace = row["special_attacks"].is_array();
    if replace {
        attacks.clear();
    }
    let source = if replace { row } else { &row["extend"] };
    for entry in source["special_attacks"].as_array().into_iter().flatten() {
        let id = if entry.is_array() {
            entry[0].as_str()
        } else {
            entry["id"].as_str().or_else(|| entry["type"].as_str())
        };
        if let Some(id) = id {
            attacks.insert(id.to_owned());
        }
    }
    if !replace {
        let remove = &row["delete"]["special_attacks"];
        for id in remove.as_str().into_iter().chain(
            remove
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        ) {
            attacks.remove(id);
        }
    }
    for entry in row["emit_fields"].as_array().into_iter().flatten() {
        if let Some(id) = entry.as_str().or_else(|| entry["emit_id"].as_str()) {
            emissions.insert(id.to_owned());
        }
    }
}

impl super::Catalog {
    /// The shaman of Magical Nights calls a gator with another name. Without
    /// the whole pack its faction and its harvest do not exist, and a summoned
    /// creature needs neither.
    pub(super) fn load_later_summons(&mut self, root: &Path) -> Result<()> {
        let id = "mon_crocodile";
        let file = root.join("monsters/lizardfolk.json");
        if !file.is_file() {
            return Ok(());
        }
        let text = super::read_data_file(&file)?;
        let mut rows: Vec<Value> = serde_json::from_str(&text)?;
        let Some(row) = rows.iter_mut().find(|row| row["id"] == id) else {
            return Ok(());
        };
        let parent = row["copy-from"].as_str().unwrap_or_default();
        let Some(base) = self.monster_definition(parent) else {
            return Ok(());
        };
        if self.monster_definition(id).is_none() {
            let mut def = base.clone();
            let fields = row.as_object_mut().context("invalid monster")?;
            fields.remove("default_faction");
            fields.remove("harvest");
            def.apply(row)?;
            def.sync_flag_bits();
            def.tactics.resolve_declared(&BTreeMap::new());
            id.clone_into(&mut def.id);
            Arc::make_mut(&mut self.monsters)
                .later
                .insert(id.to_owned(), def);
        }
        Ok(())
    }

    /// Standalone scrolls need just their own monsters. Already selected
    /// pack overlays and base monster parents always take precedence.
    pub(super) fn load_summon_types(&mut self, root: &Path) -> Result<()> {
        for file in [
            "monsters.json",
            "monsters/monsters.json",
            "monsters/demon_spider.json",
        ] {
            let rows: Vec<Value> = serde_json::from_str(&super::read_data_file(&root.join(file))?)?;
            for row in rows {
                let Some(id) = row["id"].as_str() else {
                    continue;
                };
                if self.monster_definition(id).is_some()
                    || !matches!(
                        id,
                        "mon_mirror_image"
                            | "mon_animated_blade"
                            | "mon_summoned_zombie"
                            | "mon_summoned_skeleton"
                            | "mon_summoned_zougar"
                            | "mon_wisp"
                            | "mon_demon_spiderling"
                    )
                {
                    continue;
                }
                let mut def = if let Some(parent) = row["copy-from"].as_str() {
                    let Some(base) = self.monster_definition(parent) else {
                        continue;
                    };
                    // These three BN children override their name and path
                    // settings only. Do not approximate other inherited data.
                    if row.as_object().expect("definition").keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "id" | "type" | "copy-from" | "name" | "description" | "path_settings"
                        )
                    }) {
                        continue;
                    }
                    base.clone()
                } else {
                    let mut def = MonsterDefinition::blank();
                    let mut combat = MonsterSource::default();
                    combat.apply(&row)?;
                    def.apply(&row)?;
                    def.volume_ml = combat.volume_ml as u64;
                    def.combat = combat.finish(&def.flags);
                    def.player_relation = Factions::default().to_player(&def.default_faction)?;
                    def
                };
                if row.get("copy-from").is_some() {
                    def.apply(&row)?;
                }
                def.sync_flag_bits();
                // A summoned creature has only attacks of C++ functions.
                def.tactics.resolve_declared(&BTreeMap::new());
                id.clone_into(&mut def.id);
                if !self.has_monster(id) {
                    self.late.monsters.insert(id.to_owned());
                }
                Arc::make_mut(&mut self.monsters)
                    .definitions
                    .insert(id.to_owned(), def);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod pet_training_tests {
    use super::*;
    use serde_json::json;

    /// Resolve a forward reference and a partial template to check that only
    /// an explicit pet_training object resets the inherited training rules.
    #[test]
    fn copy_from_inherits_or_replaces_the_entire_profile() -> Result<()> {
        let mut sources = Sources::default();
        for (index, row) in [
            json!({"id":"inherited","copy-from":"animal","hp":30}),
            json!({"abstract":"animal","pet_training":{
                "skill":"melee","min_skill":4,"max_level":5,"hp_mult":1.5,
                "level_flags":[{"level":1,"flags":["COMBAT_MOUNT"]}]
            }}),
            json!({"id":"replacement","copy-from":"inherited","pet_training":{"max_level":2}}),
            json!({"id":"ordinary","hp":30}),
        ]
        .into_iter()
        .enumerate()
        {
            sources.add(row, Path::new("training.json"), index)?;
        }
        let defs = sources.resolve(&Factions::default())?.definitions;
        let child = defs["inherited"].pet_training.as_ref().unwrap();
        assert_eq!(child.skill, "melee");
        assert_eq!((child.min_skill, child.max_level), (4, 5));
        assert_eq!(child.max_hp(30, 1), 45);
        assert!(child.has_flag(1, "COMBAT_MOUNT"));
        let replacement = defs["replacement"].pet_training.as_ref().unwrap();
        assert_eq!(replacement.skill, "survival");
        assert_eq!((replacement.min_skill, replacement.max_level), (3, 2));
        assert_eq!(replacement.max_hp(30, 1), 36);
        assert!(!replacement.has_flag(2, "COMBAT_MOUNT"));
        assert!(defs["ordinary"].pet_training.is_none());
        assert!(serde_json::to_value(&defs["inherited"])?
            .get("pet_training")
            .is_none());
        Ok(())
    }

    /// Check BN dog defaults, fractional combat stats and the moose's
    /// 1.3f multiplier, which truncates below 156 HP after double promotion.
    #[test]
    fn stats_scale_once_from_base_at_the_saved_level() -> Result<()> {
        let dog = PetTraining::read(&json!({}))?;
        assert_eq!(dog.max_level, 3);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|l| dog.max_hp(30, l)),
            [30, 36, 43, 51, 62]
        );
        assert!((dog.melee(6., 3) - 9.12525).abs() < 0.00001);
        assert!((dog.dodge(3., 3) - 4.562625).abs() < 0.00001);
        let moose = PetTraining::read(&json!({
            "hp_mult":1.3,"melee_mult":1.2,"dodge_mult":1.05,"max_level":4
        }))?;
        assert_eq!(
            [1, 2, 3, 4].map(|l| moose.max_hp(120, l)),
            [155, 202, 263, 342]
        );
        assert!((moose.melee(6., 1) - 7.2).abs() < 0.00001);
        assert!((moose.dodge(1., 2) - 1.1025).abs() < 0.00001);
        Ok(())
    }

    /// Unsorted and repeated grants must unlock at the earliest level and
    /// remain available when later training grants a different flag.
    #[test]
    fn flags_accumulate_only_after_training() -> Result<()> {
        let profile = PetTraining::read(&json!({"level_flags":[
            {"level":3,"flags":["COMBAT_MOUNT","CANPLAY"]},
            {"level":1,"flags":["COMBAT_MOUNT"]},
            {"flags":["HEARS"]}
        ]}))?;
        assert!(!profile.has_flag(0, "HEARS"));
        assert!(profile.has_flag(1, "HEARS"));
        assert!(profile.has_flag(1, "COMBAT_MOUNT"));
        assert!(!profile.has_flag(2, "CANPLAY"));
        assert!(profile.has_flag(3, "CANPLAY"));
        assert!(profile.has_flag(3, "COMBAT_MOUNT"));
        Ok(())
    }

    /// Invalid profile numbers or flag lists must fail at catalog load
    /// before an unusable training rule can enter a campaign.
    #[test]
    fn malformed_profile_is_rejected() {
        for row in [
            json!(null),
            json!({"skill":""}),
            json!({"min_skill":-1}),
            json!({"max_level":65536}),
            json!({"hp_mult":1e100}),
            json!({"melee_mult":0}),
            json!({"dodge_mult":-1}),
            json!({"level_flags":[{"level":1,"flags":"COMBAT_MOUNT"}]}),
            json!({"level_flags":[{"level":2,"flags":[""]}]}),
        ] {
            assert!(PetTraining::read(&row).is_err(), "{row}");
        }
    }
}
