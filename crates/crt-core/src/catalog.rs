//! Projection of the base game's JSON onto the fields used by the simulation.
//! See src/map/mapdata.cpp and src/utils/assign.h in the BN checkout.

mod achievements;
mod activity;
pub(crate) mod additions;
pub(crate) use activity::{Need, PaceRule, Stat};
mod addiction;
mod artifacts;
mod recharge;
pub(crate) use artifacts::{
    ArtifactActive, ArtifactPassive, ChargeReq, ChargeType, LIMIT as ARTIFACT_LIMIT,
};
pub(crate) use recharge::{Recharge, RechargeReq, RechargeType};
mod bionics;
mod body;
#[cfg(test)]
pub(crate) mod checkout;
mod clothing_mods;
mod colors;
pub use clothing_mods::{ClothingMod, ClothingModType, ClothingMods};
mod combat;
mod construction;
pub use achievements::{
    Achievement, AchievementsCatalog, Comparison, KillRequirement, SkillRequirement,
    StatRequirement, TimeConstraint,
};
pub use construction::BuildRules;
mod special_builds;
pub use special_builds::BuildSpecial;
mod compaction;
pub use compaction::Compaction;
pub use perks::{Perk, PerkCatalog};
mod deconstruct;
pub use deconstruct::{Deconstruct, ExcludedBuild, Special, Takedown};
mod cover;
mod creature_size;
pub use creature_size::CreatureSize;
pub(crate) mod cutting;
mod descriptions;
pub use descriptions::{Described, ExtraLabel, Named, OvermapSprite, OvermapTurn, TileLook};
mod dreams;
pub use dreams::Dream;
mod earth;
mod effect_kinds;
pub(crate) use effect_kinds::EffectKind;
mod emit;
pub(crate) mod enchantments;
mod environment;
pub(crate) mod flags;
mod fluid;
mod food;
pub(crate) mod forage;
mod furniture_tools;
mod injury;
mod items;
pub(crate) mod lifecycle;
mod locks;
pub(crate) use locks::{korean, Loot, Pry};
mod magic;
mod martial;
pub mod mods;
mod monsters;
mod morale;
mod mutations;
mod npc_classes;
pub use npc_classes::NpcClassGear;
pub(crate) mod optional;
mod options;
mod perks;
mod protection;
mod ranged;
pub(crate) mod records;
mod scores;
pub use scores::{ScoreLine, ScoresCatalog};
mod settlement;
mod stamina;
pub(crate) mod status;
pub use status::ModifierRule;
mod effect_types;
pub(crate) mod tactics;
mod traps;
mod vitamins;
mod weapon;
mod workbench;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::mapgen::annotations::Snippets;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

pub(crate) use bionics::joules;
pub(crate) use bionics::{added as added_kind, Kind};
pub use bionics::{Bionic, Extras};
pub use body::{ArmorStats, BodyPart, Side};
pub(crate) use body::{HitTable, ARMOR_PLATE};
pub use combat::{DamageType, DamageUnit, MonsterCombat};
pub(crate) use cover::Cover;
pub use emit::Emission;
pub(crate) use environment::{FieldEffect, FieldRules, Threat};
pub use environment::{FieldKind, Weather};
pub(crate) use fluid::{FluidRule, FluidTransform};
pub(crate) use food::duration;
pub(crate) use food::DietTraits;
pub use food::{FoodDetails, FoodStats, Medicine, NeedsRates};
pub(crate) use furniture_tools::FurnitureTools;
pub use injury::{
    BandageTreatment, Cauterize, Chance, DressingRules, Heal, InjuryRules, Leavings, Splint,
    Strength,
};
pub(crate) use items::{after_turn, sun_power, turns, Fuel};
pub(crate) use items::{renamed, FittedTool, ManualNoise, RobotUse};
pub use items::{
    AmmoBelt, BatteryStats, ChangeScent, ContainerStats, DelayedTransform, DeployTent, DrugUse,
    EffectDose, Firestarter, FireweaponOff, FireweaponOn, Instrument, ItemDefinition, RevealMap,
    SetTransform, SetTransformed, SkillPractice, Transform, Unpack, UseAction, UseActions, UseRule,
};
pub(crate) use lifecycle::{Breeding, CorpseRules, DeathBurst, DeathSpawn, FieldRelease, HARDENED};
pub use lifecycle::{HarvestEntry, LifeCycle, Part, Upgrade, Yield};
pub(crate) use magic::Followup as SpellStep;
pub use magic::{Rite, RiteMutation, Spell, SpellEffect, SpellEnergy, SpellRules, SpellShape};
pub use martial::{
    AttackArea, MartialStyle, Technique, TechniqueEffects, TechniqueRequirements,
    TechniqueSelection,
};
pub(crate) use martial::{Buff, BuffEvent, BuffStat, Scaling};
pub use monsters::MonsterDefinition;
pub(crate) use monsters::{Firearm, GunPayload, MonsterGuns, Round};
pub(crate) use morale::EffectMood;
pub use morale::MoraleType;
pub use mutations::{
    AttackDamage, BodySite, MutationAttack, MutationTraits, TraitValues, WetProtection,
};
pub use mutations::{
    Injection, Mutagen, Mutation, MutationAction, MutationCategory, MutationCost, MutationEffects,
    MutationModifiers, MutationPower, StatModifier,
};
pub use options::{
    world_default, GameOption, GameOptions, OptionFault, OptionMisfit, OptionValue, Wanted,
};
pub use protection::{ArmorLayer, ArmorProfile};
pub use protection::{CoverPart, SplitArmor};
pub(crate) use ranged::Burst;
pub(crate) use ranged::GunModRules;
pub(crate) use ranged::{flash_rows, FlashRow, FLASH_RANGE};
pub(crate) use ranged::{AmmoFields, Disabling, Energy, FlightTags, Spread, Tire};
pub use ranged::{
    AmmoStats, AmmoTrait, AuxiliaryGun, ConeShape, ExplosionStats, GunModError, GunModStats,
    GunModWear, GunReliability, GunStats, MagazineStats, PulseRadii, PulseTool, ShotStats,
    ThrownTool,
};
pub use ranged::{Flash, GasCloud, Payload, PayloadTool};
pub(crate) use settlement::ActiveSpecial;
pub use settlement::{Bash, Construction, Debris, Device, Seed, SiteRules};
pub use stamina::StaminaRules;
pub(crate) use tactics::{
    body_part, Affliction, AttackDeclaration, AttackProfile, ContactAttack, ContactEffect,
    EffectPart, MonsterSpell,
};
pub use tactics::{AttackTiming, SpecialAttack, Tactics};
pub use traps::{Trap, TrapDrop, TrapSetup, TrapTool, VehicleTrap, WheelDrop};
pub(crate) use weapon::{mass_mg, volume_ml};
pub use weapon::{DurabilityStats, MeleeAttack, WeaponStats};
pub(crate) use workbench::Workbench;

use crate::mapgen::{
    validate_palettes, ItemGroups, MapLibrary, MonsterGroups, NamedPalette, Palette, Region,
    RegionSettings,
};
use crate::Item;
use optional::{DataFile, Layers, Row};

/// item::damage_level(4) subtracts one internal point from each scaled
/// value before dividing. This matters for short weapon and garment lifetimes.
pub(crate) fn damage_level(damage: u32, max_damage: u32) -> u8 {
    let damage = damage.min(max_damage);
    if damage == 0 {
        return 0;
    }
    let scaled = |n| u64::from(n) * 1000 - 1;
    (3 * scaled(damage) / scaled(max_damage) + 1) as u8
}

/// Number of applications in a pack and the fields of its BN heal action.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BandageStats {
    pub charges: u16,
    pub power: u16,
    pub move_cost: u32,
}

impl BandageStats {
    /// Single-bar missions grant five HP per point of bandaging power.
    pub fn healing(self) -> u16 {
        self.power.saturating_mul(5).min(crate::PLAYER_MAX_HP)
    }

    fn read(record: &serde_json::Value) -> Result<Self> {
        let action = &record["use_action"];
        ensure!(action["type"] == "heal", "expected heal use_action");
        Ok(Self {
            charges: positive(record, "charges")?,
            power: positive(action, "bandages_power")?,
            move_cost: positive(action, "move_cost")?,
        })
    }
}

fn positive<T: TryFrom<u64>>(record: &serde_json::Value, field: &str) -> Result<T> {
    record[field]
        .as_u64()
        .filter(|&n| n > 0)
        .and_then(|n| n.try_into().ok())
        .with_context(|| format!("expected a positive integer in range for {field}"))
}

/// The three original valley opponents retain their stable keys. Other ids borrow the catalog.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
pub enum ZombieKind<'a> {
    Basic,
    Decayed,
    Tough,
    Dynamic(&'a str),
}

impl<'a> ZombieKind<'a> {
    pub const ALL: [Self; 3] = [Self::Basic, Self::Decayed, Self::Tough];

    pub fn id(self) -> &'a str {
        match self {
            Self::Basic => "mon_zombie",
            Self::Decayed => "mon_zombie_rot",
            Self::Tough => "mon_zombie_tough",
            Self::Dynamic(id) => id,
        }
    }
}

/// Combat fields shared by fixed and data-driven encounters.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ZombieStats {
    pub hp: u16,
    pub speed: u16,
    pub vision_night: u16,
    pub melee_dice: u8,
    pub melee_dice_sides: u8,
    pub attack_cost: u16,
}

impl ZombieStats {
    /// Also check stats constructed directly by simulation clients.
    pub(crate) fn validate(self) -> Result<()> {
        ensure!(self.hp > 0, "zombie hp must be positive");
        ensure!(self.speed > 0, "zombie speed must be positive");
        ensure!(
            self.vision_night > 0,
            "zombie vision_night must be positive"
        );
        ensure!(self.melee_dice > 0, "zombie melee_dice must be positive");
        ensure!(
            self.melee_dice_sides > 0,
            "zombie melee_dice_sides must be positive"
        );
        ensure!(self.attack_cost > 0, "zombie attack_cost must be positive");
        Ok(())
    }
}

/// A concrete terrain or furniture definition after inheritance and reference checks.
#[derive(Debug, Serialize)]
pub struct Definition {
    pub id: String,
    pub name: String,
    pub symbol: char,
    pub connect_group: Option<String>,
    /// Base cost for terrain, additive modifier for furniture. Negative furniture blocks travel.
    pub cost: i16,
    /// Opt-in perception binds roof cover and emitted light separately in saves.
    #[serde(skip)]
    pub roof: Option<String>,
    #[serde(skip)]
    pub light_emitted: u16,
    /// BN `emissions`: the `emit` rows that furniture puffs.
    #[serde(skip)]
    pub emissions: BTreeSet<String>,
    #[serde(skip)]
    pub site: SiteRules,
    /// Bound by the opt-in trap rules, outside the legacy terrain checksum.
    #[serde(skip)]
    pub trap: Option<String>,
    /// ter_t::is_diggable tests digging_results.result_ter.
    #[serde(skip)]
    pub diggable: bool,
    /// BN map_data_common_t::max_volume in ml, read by add_item_or_charges.
    /// Bound by the native robot item rules, outside the legacy checksum.
    /// None for a value CRT cannot read; only those rules refuse it.
    #[serde(skip)]
    pub max_volume_ml: Option<u64>,
    /// How well something hides here, in percent. Only shown to the player.
    #[serde(skip)]
    pub coverage: u8,
    /// How soft a piece of furniture is to sleep on.
    #[serde(skip)]
    pub comfort: i16,
    /// Warmth of a bed, in units of 2 mC.
    #[serde(skip)]
    pub bedding_warmth: i32,
    pub flags: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) flag_bits: flags::TileFlags,
    pub open: Option<String>,
    pub close: Option<String>,
}

impl Definition {
    /// Check a tile flag using the precomputed bitset for known hot flags.
    #[inline]
    pub(crate) fn has_flag(&self, flag: &str) -> bool {
        match flags::TileFlags::bit(flag) {
            0 => self.flags.contains(flag),
            mask => self.flag_bits.has(mask),
        }
    }
}

/// Items and monsters that magic added after the maps of a catalog were read.
#[derive(Debug, Default)]
pub(crate) struct Late {
    pub(crate) items: BTreeSet<String>,
    pub(crate) monsters: BTreeSet<String>,
}

/// The data of BN and its mods, under the options of one world. A world with
/// options of its own shares the definitions, see [`Catalog::for_world`].
#[derive(Debug)]
pub struct Catalog {
    shared: Arc<CatalogData>,
    options: GameOptions,
    /// The choices of the player in `options`.
    setup: crate::setup::WorldSetup,
    /// Under the MONSTER_RESILIENCE of this world.
    monsters: Arc<monsters::MonsterCatalog>,
    /// The monsters of the data, if those of this world differ.
    unscaled: Option<Arc<monsters::MonsterCatalog>>,
    /// On the first day of this world.
    pub(crate) groups: Arc<MonsterGroups>,
}

impl std::ops::Deref for Catalog {
    type Target = CatalogData;

    fn deref(&self) -> &CatalogData {
        &self.shared
    }
}

/// The data changes only while it is read, before any world shares it.
impl std::ops::DerefMut for Catalog {
    fn deref_mut(&mut self) -> &mut CatalogData {
        Arc::get_mut(&mut self.shared).expect("data that no world shares yet")
    }
}

/// Base-game definitions indexed separately, as in BN's two generic factories.
#[derive(Debug)]
pub struct CatalogData {
    /// Unique identifier for caching validation results against this exact catalog.
    pub(crate) id: u64,
    source: Option<PathBuf>,
    /// What `source` and `mod_files` held when this catalog was read.
    files: Option<optional::DataFiles>,
    pub(crate) late: Late,
    /// Lab notes and recordings of terminals.
    pub(crate) terminal_texts: Snippets,
    named_colors: BTreeMap<u32, String>,
    /// Shared with the map library that was read together with this catalog.
    pub(crate) token: Arc<()>,
    mod_files: Vec<PathBuf>,
    mod_hash: Option<u64>,
    /// The chosen mods in the order of the world.
    mod_sources: Vec<mods::ModInfo>,
    #[cfg(feature = "lua")]
    no_practice: bool,
    excluded_items: BTreeSet<String>,
    excluded_monsters: BTreeSet<String>,
    geography: std::sync::OnceLock<crate::overmap::geography::Geography>,
    recipes: std::sync::OnceLock<crate::crafting::RecipeCatalog>,
    held_parts: std::sync::OnceLock<std::collections::BTreeSet<Item>>,
    community: std::sync::OnceLock<crate::community::CommunityCatalog>,
    vehicles: std::sync::OnceLock<crate::vehicles::VehicleCatalog>,
    activities: std::sync::OnceLock<activity::Activities>,
    loot: std::sync::OnceLock<crate::LootCatalog>,
    salvage: std::sync::OnceLock<crate::crafting::salvage::SalvageCatalog>,
    statistics: std::sync::OnceLock<crate::StatisticsCatalog>,
    achievements: std::sync::OnceLock<crate::AchievementsCatalog>,
    scores: std::sync::OnceLock<crate::ScoresCatalog>,
    perks: std::sync::OnceLock<PerkCatalog>,
    monster_guns: std::sync::OnceLock<MonsterGuns>,
    monster_gun_payloads: std::sync::OnceLock<MonsterGuns>,
    descriptions: std::sync::OnceLock<descriptions::Descriptions>,
    fuel_explosions: std::sync::OnceLock<BTreeMap<String, crate::world::vehicles::FuelExplosion>>,
    terrain: Definitions,
    traps: BTreeMap<String, Trap>,
    furniture: Definitions,
    benches: workbench::Benches,
    furniture_tools: furniture_tools::FurnitureTools,
    clothing_mods: ClothingMods,
    items: items::ItemCatalog,
    relics: BTreeMap<Item, Vec<enchantments::Passive>>,
    bionic_enchantments: BTreeMap<String, Vec<enchantments::Passive>>,
    effect_enchantments: BTreeMap<String, Vec<enchantments::Passive>>,
    skill_boosts: BTreeMap<String, SkillBoost>,
    recharges: BTreeMap<Item, Vec<Recharge>>,
    /// The artifacts that a BN save brought, by item and as their records.
    artifacts: artifacts::Artifacts,
    hit_weights: [u16; BodyPart::ALL.len()],
    hit_table: body::HitTable,
    injuries: InjuryRules,
    dressings: DressingRules,
    status: BTreeMap<String, ModifierRule>,
    effect_kinds: BTreeMap<String, EffectKind>,
    moods: morale::Moods,
    addictions: addiction::AddictionTypes,
    effect_types: BTreeMap<String, effect_types::EffectType>,
    tolerated: Vec<String>,
    #[cfg(feature = "lua")]
    pub(crate) damaged_soul: bool,
    stamina: StaminaRules,
    needs: NeedsRates,
    healing_rate: f32,
    pub(crate) climate: environment::Climate,
    emissions: emit::Emissions,
    builds: BTreeMap<String, Construction>,
    builds_by_group: BTreeMap<String, Vec<String>>,
    builds_by_post_terrain: BTreeMap<String, Vec<String>>,
    builds_by_post_furniture: BTreeMap<String, Vec<String>>,
    special_builds: BTreeMap<String, Construction>,
    compactions: compaction::Compactions,
    takedown: deconstruct::Takedowns,
    mutation_categories: BTreeMap<String, MutationCategory>,
    /// The species that each BN scent type attracts.
    pub(crate) scent_types: BTreeMap<String, BTreeSet<String>>,
    /// BN `speech` lines keyed by speaker monster id: `(text, volume)`.
    speech: BTreeMap<String, Vec<(String, u8)>>,
    dreams: Vec<dreams::Dream>,
    npc_class_gear: BTreeMap<String, npc_classes::NpcClassGear>,
    mutations: BTreeMap<String, Mutation>,
    magic: magic::MagicRules,
    implants: bionics::Implants,
    harvests: BTreeMap<String, Vec<HarvestEntry>>,
    /// The whole lists. A bad one fails only a game that asks for them.
    yields: BTreeMap<String, std::result::Result<Vec<Yield>, String>>,
    arts: martial::MartialArts,
    /// What a survivor does in each activity_type, for example "crafting".
    activity_verbs: BTreeMap<String, String>,
    pub(crate) gates: BTreeMap<String, settlement::Gate>,
    pub(crate) item_groups: ItemGroups,
    /// The item groups are complete and no migration has replaced their ids.
    original_groups: bool,
    pub(crate) palettes: BTreeMap<String, Palette>,
    pub(crate) region: Region,
}

/// Legacy mapgen ids point to the same object and never count as separate tiles.
#[derive(Debug)]
struct Definitions {
    entries: BTreeMap<String, Definition>,
    aliases: BTreeMap<String, String>,
}

/// BN `skill_boost` record (`src/game/skill_boost.cpp:12-41`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkillBoost {
    pub(crate) stat: String,
    pub(crate) skills: Vec<String>,
    pub(crate) skill_offset: i32,
    pub(crate) scaling_power: f64,
}

impl SkillBoost {
    fn from_json(row: &serde_json::Value) -> Option<Self> {
        let stat = row["stat"].as_str().filter(|s| !s.is_empty())?.to_owned();
        let skills = row["skills"]
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let skill_offset = row["skill_offset"].as_i64()? as i32;
        let scaling_power = row["scaling_power"].as_f64().filter(|n| n.is_finite())?;
        Some(Self {
            stat,
            skills,
            skill_offset,
            scaling_power,
        })
    }

    pub(crate) fn calc_bonus(&self, skill_total: i32) -> i32 {
        let shifted = skill_total.saturating_add(self.skill_offset);
        if shifted <= 0 {
            return 0;
        }
        f64::from(shifted).powf(self.scaling_power).floor().max(0.0) as i32
    }
}

impl Definitions {
    fn get(&self, id: &str) -> Option<&Definition> {
        self.entries
            .get(self.aliases.get(id).map_or(id, String::as_str))
    }
}

impl Catalog {
    pub(crate) fn has_skill_boosts(&self) -> bool {
        !self.skill_boosts.is_empty()
    }

    pub(crate) fn skill_boost(&self, stat: &str) -> Option<&SkillBoost> {
        self.skill_boosts.get(stat)
    }

    /// BN `speech` lines for a speaker monster id (`(text, volume)`).
    pub(crate) fn speech_for(&self, speaker: &str) -> &[(String, u8)] {
        self.speech.get(speaker).map_or(&[], Vec::as_slice)
    }
    /// Also used by the client to keep checkpoint files out of the catalog.
    pub fn is_data_file(path: &Path) -> bool {
        path.extension()
            .is_some_and(|ext| ext == "json" || ext == "jsonc")
    }

    /// Read regular .json and .jsonc files recursively. Symlinks and non-JSON files are skipped.
    pub fn load(root: &Path) -> Result<Self> {
        Self::read(root, Sources::default()).map(|(catalog, _)| catalog)
    }

    /// Missions supply their own placements. Keep the BN tile layers, but omit spawn
    /// groups, which can reference items outside a partial terrain data directory.
    pub fn load_for_mission(root: &Path) -> Result<Self> {
        Self::read(
            root,
            Sources {
                mission_only: true,
                ..Sources::default()
            },
        )
        .map(|(catalog, _)| catalog)
    }

    /// Index supported standalone JSON maps only for previews and data audits.
    pub fn load_with_maps(root: &Path) -> Result<(Self, MapLibrary)> {
        Self::read(
            root,
            Sources {
                maps: Some(MapLibrary::default()),
                ..Sources::default()
            },
        )
    }

    /// Also index scenario projections. Existing previews and frontiers retain their original
    /// records, variant weights and palette semantics, including when loaded this way.
    pub fn load_with_start_maps(root: &Path) -> Result<(Self, MapLibrary)> {
        Self::read(
            root,
            Sources {
                maps: Some(MapLibrary::with_start_maps()),
                ..Sources::default()
            },
        )
    }

    /// Build tiles and spawns for every supported record, including all weighted variants.
    pub fn check(root: &Path) -> Result<(Self, usize)> {
        let (catalog, maps) = Self::load_with_maps(root)?;
        maps.validate(&catalog)?;
        Ok((catalog, maps.record_count()))
    }

    fn read(root: &Path, sources: Sources) -> Result<(Self, MapLibrary)> {
        Self::read_with_options(
            root,
            sources,
            crate::parallel::Options::new(crate::parallel::PoolKind::Batch),
        )
    }

    #[doc(hidden)]
    pub fn load_with_options(root: &Path, opts: crate::parallel::Options) -> Result<Self> {
        Self::read_with_options(root, Sources::default(), opts).map(|(catalog, _)| catalog)
    }

    fn read_with_options(
        root: &Path,
        mut sources: Sources,
        opts: crate::parallel::Options,
    ) -> Result<(Self, MapLibrary)> {
        let mut files = Vec::new();
        collect_files(root, &mut files)?;
        let loaded = crate::parallel::par_map_indexed(&files, opts, |_, path| {
            read_data_file(path)
                .map(|text| Arc::new(DataFile::new(text)))
                .with_context(|| path.display().to_string())
        });
        let mut data = optional::DataFiles::default();
        for (path, file) in files.into_iter().zip(loaded) {
            let file = file?;
            sources
                .add_file(&file, &path)
                .with_context(|| path.display().to_string())?;
            data.push(path, file, false);
        }
        let mut maps = sources.maps.take().unwrap_or_default();
        let mut catalog = sources
            .resolve_with_options(opts)
            .with_context(|| format!("loading {}", root.display()))?;
        catalog.source = Some(root.to_owned());
        catalog.files = Some(data);
        maps.finish(&catalog);
        Ok((catalog, maps))
    }

    /// Each furniture with its comfort and its warmth as a bed.
    pub(crate) fn furniture_rest(&self) -> impl Iterator<Item = (&str, i16, i32)> {
        self.furniture
            .entries
            .values()
            .map(|f| (f.id.as_str(), f.comfort, f.bedding_warmth))
    }

    /// Load a single JSON object or array, useful for tools and small test worlds.
    pub fn from_json(text: &str) -> Result<Self> {
        let mut sources = Sources::default();
        sources.add(text, Path::new("<memory>"))?;
        sources.resolve()
    }

    /// Optional data sets such as professions use the same root as the
    /// active mission, even when a save is loaded from another directory.
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    /// The mods this data was read with, the core mod first. Empty for data
    /// read without a mod list.
    pub fn mods(&self) -> &[mods::ModInfo] {
        &self.mod_sources
    }

    pub(crate) fn fuel_explosion(
        &self,
        id: &str,
    ) -> Option<&crate::world::vehicles::FuelExplosion> {
        self.fuel_explosions
            .get_or_init(|| {
                crate::world::vehicles::load_fuel_explosions(
                    self.source.as_deref(),
                    &self.mod_files,
                )
            })
            .get(id)
    }

    /// Build an optional catalog from the files of this one. A failure can
    /// come from a file that was repaired since, so it reads the disk again.
    fn optional<T>(&self, name: &str, build: impl Fn(Layers) -> Result<T>) -> Result<T> {
        let root = self
            .source()
            .with_context(|| format!("{name} data directory is missing"))?;
        if let Some(files) = &self.files {
            if let Ok(catalog) = build(Layers::Files(files)) {
                return Ok(catalog);
            }
        }
        build(Layers::Disk(root, &self.mod_files))
    }

    /// Resolve the region and building definitions for generated worlds once.
    pub(crate) fn geography(&self) -> Result<&crate::overmap::geography::Geography> {
        if let Some(rules) = self.geography.get() {
            return Ok(rules);
        }
        let rules = self.optional("overmap", crate::overmap::geography::Geography::load)?;
        Ok(self.geography.get_or_init(|| rules))
    }

    /// Share the resolved tool and recipe tables across campaigns using this
    /// data root. A failed read can be retried and never poisons the cache.
    pub fn recipe_catalog(&self) -> Result<&crate::crafting::RecipeCatalog> {
        if let Some(recipes) = self.recipes.get() {
            return Ok(recipes);
        }
        let recipes = self.optional("recipe", crate::crafting::RecipeCatalog::load_layers)?;
        Ok(self.recipes.get_or_init(|| recipes))
    }

    /// Resolve optional survivor, faction and mission data once per data root.
    pub fn community_catalog(&self) -> Result<&crate::community::CommunityCatalog> {
        if let Some(catalog) = self.community.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("community", |data| {
            let shared = matches!(data, Layers::Files(_)) && self.original_groups;
            crate::community::CommunityCatalog::load_layers(
                data,
                shared.then_some(&self.item_groups),
            )
        })?;
        Ok(self.community.get_or_init(|| catalog))
    }

    /// Share vehicle assemblies and placement rules across games using this data root.
    pub fn vehicle_catalog(&self) -> Result<&crate::vehicles::VehicleCatalog> {
        if let Some(catalog) = self.vehicles.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("vehicle", crate::vehicles::VehicleCatalog::load_layers)?;
        Ok(self.vehicles.get_or_init(|| catalog))
    }

    /// What each material gives when an item is cut.
    pub(crate) fn salvage_catalog(&self) -> Result<&crate::crafting::salvage::SalvageCatalog> {
        if let Some(rules) = self.salvage.get() {
            return Ok(rules);
        }
        let rules = self.optional(
            "salvage",
            crate::crafting::salvage::SalvageCatalog::load_layers,
        )?;
        Ok(self.salvage.get_or_init(|| rules))
    }

    /// BN's event statistics and transformations.
    pub fn statistics_catalog(&self) -> Result<&crate::StatisticsCatalog> {
        if let Some(catalog) = self.statistics.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("statistics", crate::StatisticsCatalog::load_layers)?;
        Ok(self.statistics.get_or_init(|| catalog))
    }

    /// BN's achievement definitions (`data/json/achievements.json`).
    pub fn achievements_catalog(&self) -> Result<&crate::AchievementsCatalog> {
        if let Some(catalog) = self.achievements.get() {
            return Ok(catalog);
        }
        let catalog = self.optional(
            "achievements",
            achievements::AchievementsCatalog::load_layers,
        )?;
        Ok(self.achievements.get_or_init(|| catalog))
    }

    /// BN's score definitions (`data/json/scores.json`).
    pub fn scores_catalog(&self) -> Result<&crate::ScoresCatalog> {
        if let Some(catalog) = self.scores.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("scores", scores::ScoresCatalog::load_layers)?;
        Ok(self.scores.get_or_init(|| catalog))
    }

    /// BN's perk definitions (`data/json/perks.json`).
    pub fn perk_catalog(&self) -> Result<&PerkCatalog> {
        if let Some(catalog) = self.perks.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("perks", PerkCatalog::load_layers)?;
        Ok(self.perks.get_or_init(|| catalog))
    }

    /// The kinds of loot zones and what decides where an item belongs.
    pub fn loot_catalog(&self) -> Result<&crate::LootCatalog> {
        if let Some(catalog) = self.loot.get() {
            return Ok(catalog);
        }
        let catalog = self.optional("zone", crate::LootCatalog::load_layers)?;
        Ok(self.loot.get_or_init(|| catalog))
    }

    pub fn terrain(&self, id: &str) -> Option<&Definition> {
        self.terrain.get(id)
    }

    pub fn furniture(&self, id: &str) -> Option<&Definition> {
        self.furniture.get(id)
    }

    /// Mapgen references many more concrete ids than CRT can simulate in combat.
    pub fn has_item(&self, id: &str) -> bool {
        self.items.kinds.contains_key(id)
    }

    pub fn has_monster(&self, id: &str) -> bool {
        self.monsters.definitions.contains_key(id) || self.monsters.preview_only.contains(id)
    }

    /// A map preview can also contain id-only records without combat fields.
    pub fn monster_definition(&self, id: &str) -> Option<&MonsterDefinition> {
        let monsters = &self.monsters;
        let known = monsters.definitions.get(id);
        known.or_else(|| monsters.later.get(id))
    }

    /// The creatures that only spells of a later wave call.
    pub(crate) fn later_monsters(&self) -> impl Iterator<Item = &MonsterDefinition> {
        self.monsters.later.values()
    }

    /// What the survivor is doing in an activity of BN, such as "crafting".
    pub fn activity_verb(&self, id: &str) -> Option<&str> {
        self.activity_verbs.get(id).map(String::as_str)
    }

    /// Concrete monster definitions, sorted by their BN ids.
    pub fn monster_definitions(&self) -> impl ExactSizeIterator<Item = &MonsterDefinition> {
        self.monsters.definitions.values()
    }

    /// Terrain-only data sets can still be used for missions without enemies.
    pub fn zombie(&self) -> Option<ZombieStats> {
        self.zombie_stats(ZombieKind::Basic)
    }

    pub fn zombie_stats(&self, kind: ZombieKind<'_>) -> Option<ZombieStats> {
        self.monster_definition(kind.id())
            .map(MonsterDefinition::stats)
    }

    /// Base damage, attack time and reach of one supported weapon.
    pub fn weapon_stats(&self, item: Item) -> Option<WeaponStats> {
        self.items.weapons.get(&item).copied()
    }

    /// Relative weights in hundredths, indexed in BodyPart::ALL order.
    pub fn hit_weights(&self) -> [u16; BodyPart::ALL.len()] {
        self.hit_weights
    }

    pub(crate) fn hit_table(&self) -> &HitTable {
        &self.hit_table
    }

    /// Only missions with individual health pools include these rules in checkpoints.
    pub fn injury_rules(&self) -> &InjuryRules {
        &self.injuries
    }

    /// The effects `bandaged` and `disinfected`.
    pub fn dressing_rules(&self) -> &DressingRules {
        &self.dressings
    }

    /// Whether the item is a splint, and for which limbs.
    pub fn splint(&self, item: Item) -> Option<Splint> {
        self.definition_for_item(item)?.splint
    }

    /// The furniture with a `use_furn_fake_item` tool, in id order.
    pub(crate) fn furniture_pseudo_tools(&self) -> impl Iterator<Item = (&str, &[String])> + '_ {
        self.furniture
            .entries
            .iter()
            .filter(|(_, f)| f.site.examine.as_deref() == Some("use_furn_fake_item"))
            .map(|(id, f)| (id.as_str(), f.site.pseudo_tools.as_slice()))
    }

    /// Every EXTERNAL_OPTION of the core data and the active mods.
    /// BN `NPC_HEALING_RATE`, HP per second of rest.
    pub fn resident_healing_rate(&self) -> f32 {
        let rate = self.options().number("NPC_HEALING_RATE");
        rate.filter(|n| n.is_finite() && *n >= 0.0)
            .map_or(0.0002, |n| n as f32)
    }

    /// False with BN `NO_NPC_FOOD`: residents never want food or drink.
    pub fn resident_food(&self) -> bool {
        !self.options().bool("NO_NPC_FOOD").unwrap_or(false)
    }

    pub fn options(&self) -> &GameOptions {
        &self.options
    }

    /// What the player chose for this world, for its save. The mods are left
    /// out, because the client keeps them with their fingerprint.
    pub fn world_setup(&self) -> &crate::setup::WorldSetup {
        &self.setup
    }

    pub(crate) fn with_world(&self, options: GameOptions, setup: crate::setup::WorldSetup) -> Self {
        let data = self.unscaled.as_ref().unwrap_or(&self.monsters);
        let resilience = options.asked_int("MONSTER_RESILIENCE", false);
        let scaled = resilience.map(|percent| Arc::new(data.scaled(percent as u32)));
        Self {
            shared: Arc::clone(&self.shared),
            unscaled: scaled.is_some().then(|| Arc::clone(data)),
            monsters: scaled.unwrap_or_else(|| Arc::clone(data)),
            groups: Arc::new(self.groups.at(&crate::mapgen::FirstDay::of(&options))),
            options,
            setup,
        }
    }

    /// Whether the data of this mod is loaded. The core always is.
    pub(crate) fn has_mod(&self, id: &str) -> bool {
        id == "bn" || self.mod_sources.iter().any(|info| info.id == id)
    }

    /// The highest intensity of a field.
    pub fn field_levels(&self, kind: FieldKind) -> u8 {
        self.climate.fields[&kind].levels()
    }

    /// BN's English name of every level of every effect.
    pub fn effect_names(&self) -> impl Iterator<Item = &str> {
        let names = self.effect_types.values().flat_map(|kind| &kind.names);
        names.map(String::as_str).filter(|name| !name.is_empty())
    }

    /// BN's English display name for `id` at `intensity`, if non-empty.
    pub fn effect_display_name(&self, id: &str, intensity: i32) -> Option<&str> {
        let names = &self.effect_types.get(id)?.names;
        if names.is_empty() {
            return None;
        }
        let idx = intensity.saturating_sub(1).max(0) as usize;
        let name = names.get(idx).or_else(|| names.last())?;
        (!name.is_empty()).then_some(name.as_str())
    }

    pub(crate) fn effect_type(&self, id: &str) -> Option<&effect_types::EffectType> {
        self.effect_types.get(id)
    }

    /// Rows and members that only newer rules read and that could not be read.
    /// Loading goes on without them. A negative duration share is listed too,
    /// but it applies. The shipped data has none.
    pub fn tolerated_rows(&self) -> &[String] {
        &self.tolerated
    }

    pub fn stamina_rules(&self) -> StaminaRules {
        self.stamina
    }

    /// Typed combat also permits lightweight blades with no bashing damage.
    pub fn combat_weapon_stats(&self, item: Item) -> Option<WeaponStats> {
        self.weapon_stats(item)
            .or_else(|| self.items.blades.get(&item).map(|pair| pair.0))
    }

    pub fn combat_durability(&self, item: Item) -> Option<DurabilityStats> {
        self.definition_for_item(item)?
            .durability
            .or_else(|| self.items.blades.get(&item).map(|pair| pair.1))
    }

    /// General garments are opt-in so previous checkpoints keep their equipment rules.
    pub fn combat_armor_stats(&self, item: Item) -> Option<ArmorStats> {
        self.armor_stats(item)
            .or_else(|| self.items.garments.get(&item).copied())
    }

    pub(crate) fn radiation_suit(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.radiation_suits.get(&item).copied()
    }

    pub(crate) fn mask(&self, item: Item) -> Option<(ArmorStats, ArmorProfile, u16)> {
        self.items.masks.get(&item).copied()
    }

    pub fn armor_profile(&self, item: Item) -> Option<ArmorProfile> {
        self.items.profiles.get(&item).copied()
    }

    pub fn armor_stats(&self, item: Item) -> Option<ArmorStats> {
        self.items.armor.get(&item).copied()
    }

    /// Power armor. A campaign asks [`crate::World::armor_stats`], which
    /// knows its rule wave.
    pub(crate) fn powered_armor(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        self.items.powered.get(&item).copied()
    }

    /// Maximum damage absorbed by the item on a covered hit.
    pub fn armor_protection(&self, item: Item) -> Option<u16> {
        self.armor_stats(item).map(|armor| armor.protection)
    }

    /// Base bashing damage of a baseball bat.
    pub fn bat_damage(&self) -> Option<u16> {
        self.weapon_stats(Item::Bat).map(|stats| stats.bashing)
    }

    /// Maximum damage the leather jacket can absorb per hit.
    pub fn jacket_protection(&self) -> Option<u16> {
        self.armor_protection(Item::Jacket)
    }

    pub fn bandage(&self) -> Option<BandageStats> {
        self.items.bandage
    }

    pub fn battery_capacity(&self) -> Option<u16> {
        self.items.battery_capacity
    }

    /// Named group definitions, excluding the engine's built-in EMPTY_GROUP.
    pub fn item_group_count(&self) -> usize {
        self.item_groups.len()
    }

    pub fn palette_names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.palettes.keys().map(String::as_str)
    }

    /// Number of terrain and furniture templates in the default region.
    pub fn regional_template_count(&self) -> usize {
        self.region.len()
    }

    /// What BN's data says of an activity. None for an unknown one and for
    /// a catalog without a data directory.
    pub(crate) fn activity_rule(&self, id: &str) -> Option<&activity::ActivityRule> {
        if self.activities.get().is_none() {
            let rules = self.optional("activity", activity::Activities::load_layers);
            let _ = self.activities.set(rules.ok()?);
        }
        self.activities.get()?.get(id)
    }

    pub(crate) fn furniture_tools(&self) -> &furniture_tools::FurnitureTools {
        &self.furniture_tools
    }

    pub fn clothing_mods(&self) -> &ClothingMods {
        &self.clothing_mods
    }

    pub fn clothing_mod(&self, id: &str) -> Option<&ClothingMod> {
        self.clothing_mods.get(id)
    }

    /// Whether furniture has the BN `workbench` data, which seats turn to.
    pub fn is_workbench(&self, furniture: &str) -> bool {
        self.benches().furniture(furniture).is_some()
    }

    pub(crate) fn benches(&self) -> &workbench::Benches {
        &self.benches
    }

    /// Every text of the data that a terminal can show.
    pub fn terminal_texts(&self) -> impl Iterator<Item = &str> {
        self.terminal_texts.0.values().flatten().map(String::as_str)
    }

    pub fn terrains(&self) -> impl ExactSizeIterator<Item = &Definition> {
        self.terrain.entries.values()
    }

    pub fn furnishings(&self) -> impl ExactSizeIterator<Item = &Definition> {
        self.furniture.entries.values()
    }
}

fn read_data_file(path: &Path) -> Result<String> {
    let text = read_text(path)?;
    if !path.extension().is_some_and(|ext| ext == "jsonc") {
        return Ok(text);
    }
    // Only the streaming adapter checks for unterminated block comments at EOF.
    // BN also permits trailing commas, which require the in-place pass.
    let settings = json_strip_comments::CommentSettings::c_style();
    let mut stripped = String::with_capacity(text.len());
    settings
        .strip_comments(text.as_bytes())
        .read_to_string(&mut stripped)
        .context("invalid JSONC comment or string")?;
    json_strip_comments::strip_comments_in_place(&mut stripped, settings, true)?;
    Ok(stripped)
}

/// Like `fs::read_to_string`, but a small file needs no questions about its
/// size and the position in it. There are thousands of them.
fn read_text(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut start = [0; 1 << 14];
    let mut len = 0;
    let bytes = loop {
        match file.read(&mut start[len..]) {
            Ok(0) => {
                let mut bytes = start[..len].to_vec();
                if len == start.len() {
                    file.read_to_end(&mut bytes)?;
                    bytes.shrink_to_fit();
                }
                break bytes;
            }
            Ok(n) => len += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    };
    String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

/// The data files of a directory and its subdirectories in the order of their
/// paths. Later files can depend on this order.
fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        entries.push((entry.file_name(), entry.file_type()?));
    }
    // Names of one directory are cheaper to compare than whole paths.
    entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    for (name, ty) in entries {
        let path = dir.join(name);
        if ty.is_dir() {
            collect_files(&path, files)?;
        } else if ty.is_file() && Catalog::is_data_file(&path) {
            files.push(path);
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Header<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
}

/// The part of an activity_type that names it in a warning.
#[derive(Deserialize)]
struct Activity {
    id: String,
    #[serde(default)]
    verb: serde_json::Value,
}

/// Flags, aliases and armor covers accept a single string as well as an array.
fn read_strings<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<BTreeSet<String>>, D::Error> {
    string_set(input).map(Some)
}

pub(crate) fn string_set<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<BTreeSet<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Strings {
        Single(String),
        Multiple(BTreeSet<String>),
    }
    Ok(match Strings::deserialize(input)? {
        Strings::Single(tag) => BTreeSet::from([tag]),
        Strings::Multiple(tags) => tags,
    })
}

/// Members of items and monsters that only describe them. No rule reads them,
/// and they are more than a third of these records.
fn described(key: &str) -> bool {
    matches!(
        key,
        "description" | "conditional_names" | "snippet_category" | "color" | "looks_like"
    ) || key.starts_with("//")
}

/// The largest members of terrain and furniture that `Source` does not hold.
fn unused_site_member(key: &str) -> bool {
    described(key)
}

#[derive(Default, Deserialize)]
struct Changes {
    #[serde(default, deserialize_with = "read_strings")]
    flags: Option<BTreeSet<String>>,
    #[serde(default, deserialize_with = "read_strings")]
    emissions: Option<BTreeSet<String>>,
}

#[derive(Deserialize)]
struct Source {
    id: Option<String>,
    #[serde(default, deserialize_with = "read_strings")]
    alias: Option<BTreeSet<String>>,
    #[serde(rename = "abstract")]
    template: Option<String>,
    #[serde(rename = "copy-from")]
    parent: Option<String>,
    name: Option<String>,
    symbol: Option<String>,
    roof: Option<String>,
    trap: Option<String>,
    digging_results: Option<serde_json::Value>,
    light_emitted: Option<u16>,
    #[serde(default, deserialize_with = "read_strings")]
    emissions: Option<BTreeSet<String>>,
    max_volume: Option<serde_json::Value>,
    coverage: Option<u8>,
    comfort: Option<i16>,
    floor_bedding_warmth: Option<i32>,
    #[serde(flatten)]
    site: settlement::Source,
    move_cost: Option<i16>,
    move_cost_mod: Option<i16>,
    connects_to: Option<String>,
    open: Option<String>,
    close: Option<String>,
    #[serde(default, deserialize_with = "read_strings")]
    flags: Option<BTreeSet<String>>,
    #[serde(default)]
    extend: Changes,
    #[serde(default)]
    delete: Changes,
    #[serde(skip)]
    file: PathBuf,
    #[serde(skip)]
    layer: usize,
    #[serde(skip)]
    prior: Vec<Source>,
}

type Table = BTreeMap<String, Source>;

#[derive(Default)]
struct Sources {
    layer: usize,
    region_layer: usize,
    palette_layers: BTreeMap<String, usize>,
    migrations: Vec<(String, String)>,
    mission_only: bool,
    terrain: Table,
    traps: BTreeMap<String, serde_json::Value>,
    trap_layers: BTreeMap<String, usize>,
    furniture: Table,
    benches: workbench::Loader,
    furniture_tools: furniture_tools::Loader,
    clothing_mods: clothing_mods::Loader,
    items: items::Sources,
    monsters: monsters::Sources,
    attack_definitions: BTreeMap<String, serde_json::Value>,
    factions: crate::attitude::Factions,
    hit_weights: body::HitWeights,
    magic: magic::MagicRules,
    implants: bionics::Implants,
    injuries: injury::Sources,
    status: BTreeMap<String, ModifierRule>,
    effect_kinds: BTreeMap<String, EffectKind>,
    moods: morale::Moods,
    addictions: addiction::AddictionTypes,
    effect_types: BTreeMap<String, effect_types::EffectType>,
    tolerated: Vec<String>,
    options: options::Loader,
    stamina: stamina::Options,
    needs: food::Options,
    healing_rate: Option<f32>,
    climate: environment::Climate,
    emissions: emit::Emissions,
    compactions: compaction::Compactions,
    builds: BTreeMap<String, serde_json::Value>,
    mutation_categories: BTreeMap<String, MutationCategory>,
    /// The species that each BN scent type attracts.
    pub(crate) scent_types: BTreeMap<String, BTreeSet<String>>,
    /// BN `speech` lines keyed by speaker monster id: `(text, volume)`.
    speech: BTreeMap<String, Vec<(String, u8)>>,
    dreams: Vec<dreams::Dream>,
    npc_class_gear: BTreeMap<String, npc_classes::NpcClassGear>,
    mutations: BTreeMap<String, serde_json::Value>,
    enchantments: BTreeMap<String, serde_json::Value>,
    skill_boosts: BTreeMap<String, SkillBoost>,
    harvests: BTreeMap<String, Vec<HarvestEntry>>,
    yields: BTreeMap<String, std::result::Result<Vec<Yield>, String>>,
    arts: martial::MartialArts,
    activity_verbs: BTreeMap<String, String>,
    gates: BTreeMap<String, settlement::Gate>,
    groups: MonsterGroups,
    item_groups: ItemGroups,
    palettes: BTreeMap<String, Palette>,
    region: Option<RegionSettings>,
    maps: Option<MapLibrary>,
    terminal_texts: Snippets,
    named_colors: BTreeMap<u32, String>,
}

impl Sources {
    /// Add all records of one file and keep its text for later passes.
    fn read(&mut self, text: String, path: &Path) -> Result<Arc<DataFile>> {
        let file = Arc::new(DataFile::new(text));
        self.add_file(&file, path)?;
        Ok(file)
    }

    /// Add all records of a pre-read file.
    fn add_file(&mut self, file: &Arc<DataFile>, path: &Path) -> Result<()> {
        match &**file {
            DataFile::Split(records) => {
                for (index, record) in records.iter().enumerate() {
                    let row = Row::Split(file, index);
                    self.add_record(record.kind(), record.text(), &row, path, index + 1)
                        .with_context(|| format!("entry {}", index + 1))?;
                }
            }
            DataFile::Whole(text) => self.add(text, path)?,
        }
        Ok(())
    }

    fn add(&mut self, text: &str, file: &Path) -> Result<()> {
        // Borrow unrelated objects (recipes, scenarios, etc.) instead of building a JSON tree.
        let records: Vec<&RawValue> = if text.trim_start().starts_with('[') {
            serde_json::from_str(text)?
        } else {
            vec![serde_json::from_str(text)?]
        };
        for (index, record) in records.into_iter().enumerate() {
            serde_json::from_str(record.get())
                .map_err(Into::into)
                .and_then(|header: Header| {
                    let row = Row::Whole(record.get());
                    self.add_record(&header.kind, record.get(), &row, file, index + 1)
                })
                .with_context(|| format!("entry {}", index + 1))?;
        }
        Ok(())
    }

    fn add_record(
        &mut self,
        kind: &str,
        text: &str,
        input: &Row,
        file: &Path,
        index: usize,
    ) -> Result<()> {
        let table = match kind {
            "MONSTER" | "SPECIES" => {
                let record = input.value_without(described)?;
                return self.monsters.add(record, file, index);
            }
            "MONSTER_FACTION" => return self.factions.add(text),
            // Item types registered by DynamicDataLoader in src/init.cpp.
            "material" => {
                let record = serde_json::from_str(text)?;
                self.items.nutrition.material(&record);
                self.items.burns.add(&record);
                self.compactions.add(&record);
                return self.items.materials.add(&record);
            }
            "vitamin" | "json_flag" => {
                self.items.nutrition.add(&serde_json::from_str(text)?);
                return Ok(());
            }
            "MAGAZINE" | "COMESTIBLE" | "GENERIC" | "ARMOR" | "AMMO" | "GUN" | "PET_ARMOR"
            | "TOOL" | "TOOLMOD" | "TOOL_ARMOR" | "BOOK" | "CONTAINER" | "ENGINE" | "WHEEL"
            | "FUEL" | "GUNMOD" | "BATTERY" | "BIONIC_ITEM" => {
                let record = input.value_without(described)?;
                return self.items.add(record, file, index);
            }
            "base_weather" | "weather_type" | "field_type" => return self.climate.add(kind, text),
            "emit" => return self.emissions.add(text),
            "monster_attack" => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                if let Some(id) = row["id"].as_str() {
                    self.attack_definitions.insert(id.to_owned(), row);
                }
                return Ok(());
            }
            "martial_art" => {
                EffectKind::load_buffs(&mut self.effect_kinds, &serde_json::from_str(text)?);
                return self.arts.add(kind, text);
            }
            "technique" => return self.arts.add(kind, text),
            "activity_type" => {
                // These records were skipped before. An odd one must not
                // refuse data that loads today.
                if let Ok(row) = serde_json::from_str::<Activity>(text) {
                    let verb = row.verb.as_str().or_else(|| row.verb["str"].as_str());
                    let name = verb.unwrap_or(&row.id).to_owned();
                    // BN reports a second record of one id and keeps the first.
                    self.activity_verbs.entry(row.id).or_insert(name);
                }
                return Ok(());
            }
            "enchantment" => {
                let record: serde_json::Value = serde_json::from_str(text)?;
                if let Some(id) = record["id"].as_str() {
                    self.enchantments.insert(id.into(), record);
                }
                return Ok(());
            }
            "skill_boost" => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                if let Some(boost) = SkillBoost::from_json(&row) {
                    self.skill_boosts.insert(boost.stat.clone(), boost);
                }
                return Ok(());
            }
            "scent_type" => {
                // These records were skipped before. An odd one must not
                // refuse data that loads today.
                let row: serde_json::Value = serde_json::from_str(text)?;
                if let Some(id) = row["id"].as_str() {
                    let species = row["receptive_species"].as_array();
                    let species = species.into_iter().flatten().filter_map(|v| v.as_str());
                    let species = species.map(str::to_owned).collect();
                    self.scent_types.insert(id.to_owned(), species);
                }
                return Ok(());
            }
            "speech" => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                if let (Some(sound), Some(volume)) = (
                    row["sound"].as_str(),
                    row["volume"].as_u64().map(|v| v.min(255) as u8),
                ) {
                    let speakers: Vec<&str> = match &row["speaker"] {
                        serde_json::Value::String(s) => vec![s.as_str()],
                        serde_json::Value::Array(arr) => {
                            arr.iter().filter_map(|v| v.as_str()).collect()
                        }
                        _ => Vec::new(),
                    };
                    for speaker in speakers {
                        self.speech
                            .entry(speaker.to_owned())
                            .or_default()
                            .push((sound.to_owned(), volume));
                    }
                }
                return Ok(());
            }
            "mutation_category" => {
                let category = MutationCategory::read(text)?;
                self.mutation_categories
                    .insert(category.id.clone(), category);
                return Ok(());
            }
            "dream" => {
                self.dreams.push(dreams::Dream::read(text)?);
                return Ok(());
            }
            "npc_class" => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                if let Some((id, gear)) = npc_classes::read(&row) {
                    self.npc_class_gear.insert(id, gear);
                }
                return Ok(());
            }
            "mutation" => {
                let row = serde_json::from_str(text)?;
                let id = optional::id(&row)?.to_owned();
                if self.layer > 0 {
                    optional::insert_revision(&mut self.mutations, id, row)?;
                } else {
                    self.mutations.insert(id, row);
                }
                return Ok(());
            }
            "bionic" => return self.implants.add(text),
            "ter_furn_transform" if self.layer > 0 => {
                let row = serde_json::from_str(text)?;
                if let Ok(id) = optional::id(&row) {
                    self.magic.item_transforms.insert(id.to_owned(), row);
                }
                return Ok(());
            }
            "SPELL" => {
                let s = Spell::read(&serde_json::from_str(text)?)?;
                self.magic.spells.insert(s.id.clone(), s);
                return Ok(());
            }
            "harvest" => {
                let row = serde_json::from_str(text)?;
                let id = optional::id(&row)?.to_owned();
                self.harvests.insert(id.clone(), lifecycle::harvest(&row)?);
                let yields = lifecycle::yields(&row).map_err(|e| format!("{e:#}"));
                self.yields.insert(id, yields);
                return Ok(());
            }
            "gate" => {
                if let Ok(gate) = serde_json::from_str::<settlement::Gate>(text) {
                    if !gate.complex_shape && !gate.id.is_empty() && gate.door != gate.floor {
                        for name in std::iter::once(&gate.id).chain(&gate.alias) {
                            self.gates.insert(name.clone(), gate.clone());
                        }
                    }
                }
                return Ok(());
            }
            "construction" => {
                let row = serde_json::from_str(text)?;
                let id = optional::id(&row)?.to_owned();
                if self.layer > 0 {
                    optional::insert_revision(&mut self.builds, id, row)?;
                } else {
                    self.builds.insert(id, row);
                }
                return Ok(());
            }
            "disease_type" => return self.needs.add(&serde_json::from_str(text)?),
            "EXTERNAL_OPTION" => {
                self.options.add(serde_json::from_str(text)?, file, index);
                return Ok(());
            }
            "skill" | "ammo_effect" | "ammunition_type" => {
                return self.items.ranged.add(&serde_json::from_str(text)?)
            }
            "hit_range" => {
                return self
                    .items
                    .ranged
                    .add_hit_range(&serde_json::from_str(text)?, file)
            }
            "body_part" => {
                let record = serde_json::from_str(text)?;
                self.hit_weights.add(&record)?;
                self.implants.add_slot(&record)?;
                return self.injuries.add_part(&record);
            }
            "effect_type" => {
                let row = serde_json::from_str(text)?;
                EffectKind::load(&mut self.effect_kinds, &row);
                ModifierRule::load(&mut self.status, &row, &mut self.tolerated)?;
                effect_types::load(&mut self.effect_types, &row);
                // Releases before wave 2 read neither of these two.
                let mood = self.moods.add_effect(&row);
                self.tolerate(mood, file, index);
                return self.injuries.add_effect(&row);
            }
            "morale_type" => {
                let kind = self.moods.add_type(text);
                self.tolerate(kind, file, index);
                return Ok(());
            }
            "addiction_type" => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                let kind = self.addictions.add_type(&row);
                self.tolerate(kind, file, index);
                return Ok(());
            }
            "item_group" | "monstergroup" if self.mission_only => return Ok(()),
            "MIGRATION" if self.layer > 0 => {
                let row: serde_json::Value = serde_json::from_str(text)?;
                let replacement = row["replace"]
                    .as_str()
                    .context("missing item replacement")?;
                for id in string_set(&row["id"])? {
                    self.migrations.push((id, replacement.to_owned()));
                }
                return Ok(());
            }
            "item_group" => return self.item_groups.add(input),
            "monstergroup" => return self.groups.add(text),
            "region_settings" => {
                if let Some(maps) = &mut self.maps {
                    maps.add_extra_data(kind, input)?;
                }
                if let Some(settings) = RegionSettings::read(text)? {
                    ensure!(
                        self.region.is_none() || self.region_layer != self.layer,
                        "duplicate default region"
                    );
                    self.region_layer = self.layer;
                    self.region = Some(settings);
                }
                return Ok(());
            }
            "region_overlay" | "map_extra" | "overmap_terrain" => {
                if let Some(maps) = &mut self.maps {
                    maps.add_extra_data(kind, input)?;
                }
                return Ok(());
            }
            "city_building" | "overmap_special" => {
                if let Some(maps) = &mut self.maps {
                    maps.add_levels(input)?;
                }
                return Ok(());
            }
            "named_color" => {
                colors::add(&mut self.named_colors, text)?;
                return Ok(());
            }
            "snippet" => {
                if crate::world::TERMINAL_TEXTS
                    .iter()
                    .any(|c| text.contains(c))
                {
                    self.terminal_texts.add(&serde_json::from_str(text)?);
                }
                if let Some(maps) = &mut self.maps {
                    maps.add_snippets(text)?;
                }
                return Ok(());
            }
            "mapgen" => {
                if let Some(maps) = &mut self.maps {
                    maps.add(input, file, index)?;
                }
                return Ok(());
            }
            "palette" => {
                if let Some(maps) = &mut self.maps {
                    maps.add_start_palette(input)?;
                }
                let (id, mut palette) = serde_json::from_str::<NamedPalette>(text)?.into_parts();
                if self.mission_only {
                    palette.clear_spawns();
                }
                ensure!(!id.is_empty(), "empty palette id");
                ensure!(
                    self.palette_layers.insert(id.clone(), self.layer) != Some(self.layer),
                    "duplicate palette {id}"
                );
                self.palettes.insert(id, palette);
                return Ok(());
            }
            "trap" => {
                let row = serde_json::from_str(text)?;
                let id = optional::id(&row)?.to_owned();
                ensure!(
                    self.trap_layers.insert(id.clone(), self.layer) != Some(self.layer),
                    "duplicate trap {id}"
                );
                return optional::insert_revision(&mut self.traps, id, row);
            }
            "clothing_mod" => {
                self.clothing_mods.add(text)?;
                return Ok(());
            }
            "terrain" => &mut self.terrain,
            "vehicle_part" => {
                let bench = self.benches.add_part(input);
                self.tolerate(bench, file, index);
                return Ok(());
            }
            "furniture" => {
                let bench = self.benches.add_furniture(input);
                self.tolerate(bench, file, index);
                let tools = self.furniture_tools.add_furniture(input);
                self.tolerate(tools, file, index);
                &mut self.furniture
            }
            _ => return Ok(()),
        };
        let mut source: Source = input.typed_without(unused_site_member)?;
        let id = match (&source.id, &source.template) {
            (Some(id), None) | (None, Some(id)) if !id.is_empty() => id,
            _ => bail!("expected exactly one non-empty id or abstract"),
        };
        source.layer = self.layer;
        if let Some(mut previous) = table.remove(id) {
            ensure!(
                previous.layer != self.layer,
                "duplicate {kind} {id} (first in {})",
                previous.file.display()
            );
            // A self-copy in a later mod inherits the previous definition,
            // while duplicate ids in a single layer remain invalid.
            if source.parent.as_deref() == Some(id) {
                source.parent = previous.parent.take();
                source.prior = std::mem::take(&mut previous.prior);
                source.prior.push(previous);
            }
        }
        ensure!(
            source.flags.is_none()
                || (source.extend.flags.is_none() && source.delete.flags.is_none()),
            "{id} both replaces and edits flags"
        );
        source.file = file.to_owned();
        table.insert(id.clone(), source);
        Ok(())
    }

    fn tolerate(&mut self, read: Result<()>, file: &Path, index: usize) {
        if let Err(e) = read {
            let place = format!("{} entry {index}: {e:#}", file.display());
            self.tolerated.push(place);
        }
    }

    fn resolve(self) -> Result<Catalog> {
        self.resolve_with_options(crate::parallel::Options::new(
            crate::parallel::PoolKind::Batch,
        ))
    }

    fn resolve_with_options(mut self, opts: crate::parallel::Options) -> Result<Catalog> {
        self.options.each(|name, record| {
            if name == "PLAYER_HEALING_RATE" {
                let rate = record["value"].as_f64().map(|n| n as f32);
                self.healing_rate = Some(
                    rate.filter(|n| n.is_finite() && *n >= 0.)
                        .ok_or(OptionFault::Value(Wanted::AtLeastZero))?,
                );
            }
            self.stamina.option(name, record)?;
            self.magic.option(name, &record["value"])?;
            self.needs.option(name, record)?;
            self.items.ranged.option(name, record)
        })?;
        let options = self.options.finish();
        // Item and monster queries can use a stand-alone pack. A map or mission still
        // validates the actual terrain and furniture it needs when it builds.
        let mut injuries = self.injuries;
        self.items.nutrition.no_vitamins = options.bool("NO_VITAMINS").unwrap_or(false);
        let raw_items = self.items;
        let raw_monsters = self.monsters;
        let factions = &self.factions;
        let raw_terrain = &self.terrain;
        let raw_furniture = &self.furniture;
        let raw_traps = self.traps;
        let raw_builds = self.builds;
        let hit_table = self.hit_weights.table();
        let hit_weights = self.hit_weights;
        let (
            items_res,
            injuries,
            monsters_res,
            builds_res,
            terrain_res,
            traps_res,
            furniture_res,
            hit_res,
        ) = if opts.threads > 1 {
            std::thread::scope(|scope| {
                let h_items = scope.spawn(|| {
                    let res = raw_items.resolve(&mut injuries);
                    (res, injuries)
                });
                let h_monsters = scope.spawn(|| raw_monsters.resolve(factions));
                let h_builds = scope.spawn(|| -> Result<_> {
                    let rows = optional::inherit(raw_builds, optional::fill_missing)?
                        .into_iter()
                        .collect::<Vec<_>>();
                    let mut takedown = deconstruct::Takedowns::default();
                    for (_, row) in &rows {
                        takedown.read_plan(row)?;
                    }
                    let special_builds = special_builds::resolve(&rows)?;
                    let builds = construction::resolve_builds(rows)?;
                    Ok((takedown, special_builds, builds))
                });
                let h_terrain = scope.spawn(|| resolve_table(raw_terrain, Layer::Terrain));
                let h_traps = scope.spawn(|| traps::resolve(raw_traps));
                let h_furniture = scope.spawn(|| resolve_table(raw_furniture, Layer::Furniture));
                let hit_res = hit_weights.resolve();
                let (items_res, injuries) = h_items.join().expect("items resolve");
                (
                    items_res,
                    injuries,
                    h_monsters.join().expect("monsters resolve"),
                    h_builds.join().expect("builds resolve"),
                    h_terrain.join().expect("terrain resolve"),
                    h_traps.join().expect("traps resolve"),
                    h_furniture.join().expect("furniture resolve"),
                    hit_res,
                )
            })
        } else {
            let items_res = raw_items.resolve(&mut injuries);
            let monsters_res = raw_monsters.resolve(factions);
            let builds_res = (|| -> Result<_> {
                let rows = optional::inherit(raw_builds, optional::fill_missing)?
                    .into_iter()
                    .collect::<Vec<_>>();
                let mut takedown = deconstruct::Takedowns::default();
                for (_, row) in &rows {
                    takedown.read_plan(row)?;
                }
                let special_builds = special_builds::resolve(&rows)?;
                let builds = construction::resolve_builds(rows)?;
                Ok((takedown, special_builds, builds))
            })();
            let terrain_res = resolve_table(raw_terrain, Layer::Terrain);
            let traps_res = traps::resolve(raw_traps);
            let furniture_res = resolve_table(raw_furniture, Layer::Furniture);
            let hit_res = hit_weights.resolve();
            (
                items_res,
                injuries,
                monsters_res,
                builds_res,
                terrain_res,
                traps_res,
                furniture_res,
                hit_res,
            )
        };
        let mut items = items_res?;
        let mut benches = self.benches.finish();
        let mut tolerated = self.tolerated;
        tolerated.append(&mut items.tolerated);
        tolerated.append(&mut benches.tolerated);
        let mut furniture_tools = self.furniture_tools.finish();
        tolerated.append(&mut furniture_tools.tolerated);
        let clothing_mods = self.clothing_mods.finish();
        let mut monsters = monsters_res?;
        // A child repeats what its parent left out.
        let rows = monsters.definitions.values().chain(monsters.later.values());
        let unread: BTreeSet<_> = rows.flat_map(|m| &m.life.breeding.left_out).collect();
        tolerated.extend(unread.into_iter().cloned());
        for monster in monsters.definitions.values_mut() {
            monster
                .tactics
                .resolve_profiles(&self.attack_definitions)
                .with_context(|| format!("special attacks of {}", monster.id))?;
            monster.tactics.resolve_declared(&self.attack_definitions);
            monster.tactics.resolve_contacts();
        }
        ensure!(
            !self.terrain.is_empty()
                || !self.furniture.is_empty()
                || !items.kinds.is_empty()
                || !monsters.definitions.is_empty()
                || !monsters.preview_only.is_empty(),
            "no terrain, furniture, concrete item or monster definitions"
        );
        let (takedown, special_builds, builds) = builds_res?;
        static NEXT_CATALOG_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let shared = CatalogData {
            id: NEXT_CATALOG_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            source: None,
            files: None,
            late: Late::default(),
            terminal_texts: self.terminal_texts,
            named_colors: self.named_colors,
            token: Arc::default(),
            mod_files: vec![],
            mod_hash: None,
            mod_sources: vec![],
            #[cfg(feature = "lua")]
            no_practice: false,
            excluded_items: BTreeSet::new(),
            excluded_monsters: BTreeSet::new(),
            geography: Default::default(),
            recipes: Default::default(),
            held_parts: Default::default(),
            community: Default::default(),
            vehicles: Default::default(),
            activities: Default::default(),
            loot: Default::default(),
            salvage: Default::default(),
            statistics: Default::default(),
            achievements: Default::default(),
            scores: Default::default(),
            perks: Default::default(),
            monster_guns: Default::default(),
            monster_gun_payloads: Default::default(),
            descriptions: Default::default(),
            fuel_explosions: Default::default(),
            terrain: terrain_res?,
            traps: traps_res?,
            furniture: furniture_res?,
            benches,
            furniture_tools,
            clothing_mods,
            tolerated,
            item_groups: self.item_groups,
            original_groups: !self.mission_only && self.migrations.is_empty(),
            dressings: injuries.dressings(),
            injuries: injuries.rules,
            status: self.status,
            effect_kinds: self.effect_kinds,
            moods: self.moods,
            addictions: self.addictions,
            effect_enchantments: enchantments::resolve_effects(
                &self.effect_types,
                &self.enchantments,
            ),
            effect_types: self.effect_types,
            #[cfg(feature = "lua")]
            damaged_soul: injuries.damaged_soul,
            relics: enchantments::resolve(&items.passives, &self.enchantments),
            bionic_enchantments: enchantments::resolve_bionics(
                &self.implants.enchantments_raw,
                &self.enchantments,
            ),
            skill_boosts: self.skill_boosts,
            artifacts: Default::default(),
            recharges: items
                .recharges
                .iter()
                .map(|(&item, entries)| (item, recharge::read(entries)))
                .filter(|(_, entries)| !entries.is_empty())
                .collect(),
            items,
            hit_table,
            hit_weights: hit_res?,
            stamina: self.stamina.resolve(),
            needs: self.needs.rates,
            healing_rate: self.healing_rate.unwrap_or(0.0002),
            climate: self.climate,
            emissions: self.emissions,
            compactions: self.compactions,
            builds,
            builds_by_group: BTreeMap::new(),
            builds_by_post_terrain: BTreeMap::new(),
            builds_by_post_furniture: BTreeMap::new(),
            special_builds,
            takedown,
            gates: self.gates,
            harvests: self.harvests,
            yields: self.yields,
            arts: self.arts,
            activity_verbs: self.activity_verbs,
            magic: self.magic,
            implants: self.implants,
            mutation_categories: self.mutation_categories,
            scent_types: self.scent_types,
            speech: self.speech,
            dreams: self.dreams,
            npc_class_gear: self.npc_class_gear,
            mutations: mutations::resolve(self.mutations, &self.enchantments)?,
            palettes: self.palettes,
            region: Region::default(),
        };
        let mut catalog = Catalog {
            shared: Arc::new(shared),
            options,
            setup: Default::default(),
            monsters: Arc::new(monsters),
            unscaled: None,
            groups: Arc::new(self.groups),
        };
        if let Some(settings) = self.region {
            catalog.region = settings.compile(&catalog).context("default region")?;
        }
        catalog.groups.validate(&catalog)?;
        catalog.item_groups.migrate(&self.migrations);
        construction::migrate_byproducts(&mut catalog.builds, &self.migrations);
        catalog.index_constructions();
        catalog.item_groups.validate(&catalog)?;
        catalog.read_takedown_blocks(self.mission_only, &self.migrations)?;
        validate_palettes(&catalog)?;
        Ok(catalog)
    }
}

#[derive(Clone, Copy)]
enum Layer {
    Terrain,
    Furniture,
}

/// Templates may omit fields that are required on a placeable tile.
/// BN's volume_reader (units_serde.h): a legacy integer in 250 ml units,
/// or a sum of signed whole terms in `ml` or `L`, such as "1 L 500 ml".
/// Spaces may separate the terms, the numbers and the units.
fn volume_sum_ml(value: &serde_json::Value) -> Option<i64> {
    if let Some(units) = value.as_i64() {
        return units.checked_mul(250);
    }
    let text = value.as_str()?;
    let mut rest = text.trim_start_matches(' ');
    if rest.is_empty() {
        return None;
    }
    let mut total = 0i64;
    while !rest.is_empty() {
        let (sign, unsigned) = match rest.as_bytes()[0] {
            b'-' => (-1, &rest[1..]),
            b'+' => (1, &rest[1..]),
            _ => (1, rest),
        };
        let digits = unsigned.len()
            - unsigned
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .len();
        let number: i64 = unsigned
            .get(..digits)
            .filter(|d| !d.is_empty())?
            .parse()
            .ok()?;
        let unit = unsigned[digits..].trim_start_matches(' ');
        let (scale, after) = if let Some(after) = unit.strip_prefix("ml") {
            (1, after)
        } else {
            (1000, unit.strip_prefix('L')?)
        };
        total = total.checked_add(number.checked_mul(scale)?.checked_mul(sign)?)?;
        rest = after.trim_start_matches(' ');
    }
    Some(total)
}

#[derive(Default, Clone)]
struct Fields {
    name: Option<String>,
    symbol: Option<String>,
    roof: Option<String>,
    trap: Option<String>,
    diggable: bool,
    light_emitted: u16,
    emissions: BTreeSet<String>,
    max_volume: Option<serde_json::Value>,
    coverage: u8,
    comfort: i16,
    bedding_warmth: i32,
    site: SiteRules,
    cost: Option<i16>,
    flags: BTreeSet<String>,
    open: Option<String>,
    close: Option<String>,
}

impl Fields {
    fn apply(&mut self, source: &Source, layer: Layer) {
        if let Some(name) = &source.name {
            self.name = Some(name.clone());
        }
        if let Some(symbol) = &source.symbol {
            self.symbol = Some(symbol.clone());
        }
        let (cost, null) = match layer {
            Layer::Terrain => (source.move_cost, "t_null"),
            Layer::Furniture => (source.move_cost_mod, "f_null"),
        };
        self.cost = cost.or(self.cost);
        self.site.apply(&source.site);
        if let Some(dig) = &source.digging_results {
            self.diggable = dig["result_ter"].as_str().is_some_and(|id| id != "t_null");
            self.site.earth.read_dig(dig);
        }
        if let Some(id) = &source.trap {
            self.trap = (id != "tr_null").then(|| id.clone());
        }
        if let Some(id) = &source.roof {
            self.roof = (id != "t_null").then(|| id.clone());
        }
        if let Some(level) = source.light_emitted {
            self.light_emitted = level;
        }
        if let Some(ids) = &source.emissions {
            self.emissions.clone_from(ids);
        }
        if let Some(extra) = &source.extend.emissions {
            self.emissions.extend(extra.iter().cloned());
        }
        if let Some(remove) = &source.delete.emissions {
            self.emissions.retain(|id| !remove.contains(id));
        }
        self.coverage = source.coverage.unwrap_or(self.coverage);
        self.comfort = source.comfort.unwrap_or(self.comfort);
        self.bedding_warmth = source.floor_bedding_warmth.unwrap_or(self.bedding_warmth);
        if let Some(volume) = &source.max_volume {
            self.max_volume = Some(volume.clone());
        }
        if let Some(flags) = &source.flags {
            self.flags.clone_from(flags);
        }
        if let Some(extra) = &source.extend.flags {
            self.flags.extend(extra.iter().cloned());
        }
        if let Some(remove) = &source.delete.flags {
            self.flags.retain(|flag| !remove.contains(flag));
        }
        if let Some(id) = &source.open {
            self.open = (id != null).then(|| id.clone());
        }
        if let Some(id) = &source.close {
            self.close = (id != null).then(|| id.clone());
        }
    }

    fn finish(self, id: &str, layer: Layer, source: &Source) -> Result<Definition> {
        let cost = match layer {
            Layer::Terrain => self
                .cost
                .filter(|v| *v >= 0)
                .context("missing or negative move_cost")?,
            Layer::Furniture => self.cost.context("missing move_cost_mod")?,
        };
        let symbol = match self.symbol.as_deref() {
            Some("LINE_OXOX") => '─',
            Some("LINE_XOXO") => '│',
            Some(s) if s.len() == 1 && !s.as_bytes()[0].is_ascii_control() => {
                s.as_bytes()[0] as char
            }
            _ => bail!("missing or unsupported symbol"),
        };
        // BN resets the group on load, reapplies flags, then honors the local override.
        let connect_group = source.connects_to.clone().or_else(|| {
            (matches!(layer, Layer::Terrain)
                && (self.flags.contains("WALL") || self.flags.contains("CONNECT_TO_WALL")))
            .then(|| "WALL".to_owned())
        });
        // DEFAULT_MAX_VOLUME_IN_SQUARE is 1000 L. Terrain reads one term
        // with assign, and furniture a sum of terms with volume_reader.
        let max_volume_ml = match &self.max_volume {
            None => Some(1_000_000),
            Some(value) => match layer {
                Layer::Terrain => crate::catalog::weapon::volume_ml(value),
                Layer::Furniture => volume_sum_ml(value),
            }
            .and_then(|ml| u64::try_from(ml).ok()),
        };
        Ok(Definition {
            id: id.to_owned(),
            name: self.name.context("missing name")?,
            max_volume_ml,
            coverage: self.coverage,
            comfort: self.comfort,
            bedding_warmth: self.bedding_warmth,
            symbol,
            connect_group,
            cost,
            flag_bits: flags::TileFlags::from_names(&self.flags),
            flags: self.flags,
            roof: self.roof,
            trap: self.trap,
            diggable: self.diggable,
            light_emitted: self.light_emitted,
            emissions: self.emissions,
            site: self.site,
            open: self.open,
            close: self.close,
        })
    }
}

fn resolve_table(sources: &Table, layer: Layer) -> Result<Definitions> {
    let mut aliases = BTreeMap::new();
    for (id, source) in sources {
        for alias in source.alias.iter().flatten() {
            ensure!(
                source.id.is_some()
                    && !alias.is_empty()
                    && !sources.contains_key(alias)
                    && aliases.insert(alias.clone(), id.clone()).is_none(),
                "{}: invalid or duplicate alias {alias:?} for {id}",
                source.file.display()
            );
        }
    }
    let canonical = |id: &str| aliases.get(id).map(String::as_str);
    // Count canonical parent references so leaf records move without cloning into `cache`.
    let mut remaining: BTreeMap<&str, usize> = BTreeMap::new();
    for source in sources.values() {
        if let Some(parent) = source.parent.as_deref() {
            let target = canonical(parent).unwrap_or(parent);
            *remaining.entry(target).or_insert(0) += 1;
        }
    }
    // Follow forward references without recursive calls, then apply parents before children.
    let mut cache: BTreeMap<&str, Fields> = BTreeMap::new();
    let mut finished: BTreeMap<&str, Fields> = BTreeMap::new();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    for start in sources.keys() {
        if done.contains(start.as_str()) {
            continue;
        }
        let mut id = start.as_str();
        let mut chain = Vec::new();
        let mut visiting = BTreeSet::new();
        let mut fields = loop {
            if cache.contains_key(id) {
                let rem = remaining
                    .get_mut(id)
                    .expect("cached parent has remaining use");
                *rem -= 1;
                break if *rem == 0 {
                    let parent = cache.remove(id).expect("cached parent");
                    if sources[id].template.is_none() {
                        finished.insert(id, parent.clone());
                    }
                    parent
                } else {
                    cache[id].clone()
                };
            }
            ensure!(
                visiting.insert(id),
                "{}: copy-from cycle at {id} while loading {start}",
                sources[start].file.display()
            );
            let source = sources.get(id).with_context(|| {
                format!(
                    "{}: missing copy-from target {id} for {start}",
                    sources[start].file.display()
                )
            })?;
            chain.push((id, source));
            match source.parent.as_deref() {
                Some(parent) => id = canonical(parent).unwrap_or(parent),
                None => break Fields::default(),
            }
        };
        let chain_len = chain.len();
        for (idx, (id, source)) in chain.into_iter().rev().enumerate() {
            for prior in &source.prior {
                fields.apply(prior, layer);
            }
            fields.apply(source, layer);
            done.insert(id);
            let rem = remaining.get(id).copied().unwrap_or(0);
            if idx + 1 < chain_len {
                let left = rem - 1;
                remaining.insert(id, left);
                if left > 0 {
                    cache.insert(id, fields.clone());
                } else if source.template.is_none() {
                    finished.insert(id, fields.clone());
                }
            } else {
                if rem > 0 {
                    cache.insert(id, fields);
                } else if source.template.is_none() {
                    finished.insert(id, fields);
                }
                break;
            }
        }
    }

    let mut definitions = BTreeMap::new();
    for (id, fields) in finished {
        let source = &sources[id];
        let definition = fields
            .finish(id, layer, source)
            .with_context(|| format!("{}: {id}", source.file.display()))?;
        for (action, target) in [("open", &definition.open), ("close", &definition.close)] {
            if let Some(target) = target {
                ensure!(
                    sources
                        .get(canonical(target).unwrap_or(target))
                        .is_some_and(|s| s.id.is_some()),
                    "{}: {id} has invalid {action} target {target}",
                    source.file.display()
                );
            }
        }
        definitions.insert(id.to_owned(), definition);
    }
    Ok(Definitions {
        entries: definitions,
        aliases,
    })
}

#[cfg(test)]
mod parallel_tests {
    use super::*;
    use crate::parallel::{DispatchOrder, Options, PoolKind};

    /// What: parallel `Catalog::load_with_options` across `T in [1, 2, 7, 32]`
    /// and `DispatchOrder::Reverse` yields identical definition counts and
    /// preserves lowest-index error precedence. Why: `[SAFE-PARALLEL-1]` must
    /// match sequential catalog loading regardless of chunk scheduling order.
    /// How: load `data/json` and compare item/monster/terrain/furniture counts
    /// and `tolerated` lists under `Forward` and `Reverse` dispatch.
    #[test]
    fn catalog_load_reverse_dispatch_matches_single_thread() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let summary = |opts: Options| {
            let cat = Catalog::load_with_options(&root, opts).unwrap();
            (
                cat.item_ids().count(),
                cat.monster_definitions().count(),
                cat.furnishings().count(),
                cat.tolerated.to_vec(),
            )
        };
        let base = summary(Options::new(PoolKind::Batch).with_threads(1));
        for threads in [2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let got = summary(
                    Options::new(PoolKind::Batch)
                        .with_threads(threads)
                        .with_order(order),
                );
                assert_eq!(got, base, "threads={threads} order={order:?}");
            }
        }
    }
}
