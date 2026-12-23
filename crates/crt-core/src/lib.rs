//! Data-driven maps and simulation for Cataclysm: Rusty Twilight.

mod attitude;
mod calendar;
mod catalog;
pub mod character;
pub mod crafting;
mod fingerprint;
mod geometry;
mod map;
mod mapgen;
pub mod overmap;
mod random;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub mod save_formats;
mod world;

pub use attitude::{FactionRelation, MonsterAttitude};
pub use calendar::{Calendar, ClockReading, Season};
pub use catalog::mods;
pub use catalog::status::symptoms::Symptom;
pub use catalog::{
    AmmoStats, ArmorLayer, ArmorProfile, ArmorStats, AttackArea, AttackTiming, BandageStats,
    BandageTreatment, Bash, BatteryStats, Bionic, BodyPart, Catalog, Construction, ContainerStats,
    DamageType, DamageUnit, Debris, Definition, Device, DurabilityStats, ExplosionStats, FieldKind,
    FoodStats, GunModError, GunModStats, GunModWear, GunReliability, GunStats, HarvestEntry,
    Injection, InjuryRules, ItemDefinition, LifeCycle, MagazineStats, MartialStyle, Medicine,
    MeleeAttack, ModifierRule, MonsterCombat, MonsterDefinition, MoraleType, Mutagen, Mutation,
    MutationAction, MutationCategory, MutationCost, MutationEffects, MutationModifiers,
    MutationPower, NeedsRates, PulseRadii, PulseTool, Rite, RiteMutation, Seed, ShotStats, Side,
    SiteRules, SpecialAttack, Spell, SpellEffect, SpellEnergy, SpellRules, SpellShape,
    StaminaRules, StatModifier, Tactics, Technique, TechniqueEffects, TechniqueRequirements,
    TechniqueSelection, Trap, TrapDrop, TrapSetup, TrapTool, Upgrade, VehicleTrap, WeaponStats,
    Weather, WheelDrop, ZombieKind, ZombieStats,
};
pub use catalog::{
    AttackDamage, BodySite, MutationAttack, MutationTraits, TraitValues, WetProtection,
};
pub use catalog::{GameOption, GameOptions, OptionFault, OptionMisfit, OptionValue, Wanted};
pub use catalog::{Transform, UseAction, UseActions, UseRule};
pub use geometry::{Direction, Point};
pub use map::{Cell, Distance, FieldPlacement, Map, Route, TrapPlacement};
pub use mapgen::annotations;
pub use mapgen::{
    FoundFirearm, FoundState, GeneratedMap, ItemSource, MapLibrary, MapSpec, Spawn, SpawnKind,
};
pub use world::{community, vehicles};
pub use world::{
    Action, ActiveBuff, ActiveExplosive, AnimalCare, AnimalProduct, AnimalWork, AnimalWorkReport,
    ArmorDamage, AttackPath, AttackReport, AttackSource, BatteryState, Blueprint, BlueprintLayout,
    BnSave, BodyTemperature, BotPayment, BuildActivity, BuildReport, BurstReport, ButcheryReport,
    CellRecharge, CombatCondition, CombatReport, Combatant, Corpse, Crop, CropStage, DamageReport,
    DeployedRobot, Disease, Dose, DoseOutcome, EffectSymptoms, EnvironmentalHarm,
    EnvironmentalProtection, EquipmentBlock, Exposure, FlameDeath, FlameOutcome, FoodState,
    FoodStorage, FoodTemperature, Freshness, FungalInfection, FungicideTaste, GasMask, GridPower,
    GunCondition, GunEvent, GunFailure, GunModDamage, GunModFailure, GunModKit, GunModOdds,
    Gunshot, HitResult, HordeSighting, Infestation, Injuries, InjuryKind, Item, ItemInstance,
    LeashAction, LeashState, LiquidStack, Livestock, Load, LootCatalog, LootItem, LootZone,
    MechAction, MechStatus, MilkUse, MilkVessel, Monster, MonsterGunStatus, MountFall,
    MountStairBlock, NativeLesson, NativeModifier, NativeSpellPractice, NativeSpellStudy,
    NativeStairPush, NeedDeath, Needs, Outcome, PartHealth, PendingSpellStudy, PetArmorAction,
    PetArmorState, PetBagAction, PetBagItem, PetBagSlot, PetBagState, PetBond, PetFeeding,
    PetFeedingOutcome, PetPlayPreview, PetPlayReport, PetStashActivity, PetStashChoice,
    PetStashEntry, PetStashPlan, PetStashReport, PetTrainingPreview, PetTrainingReport, Posture,
    PurificationPreview, RadiationProtection, RadiationReading, RangedPreview, RangedReport,
    RangedWeaponState, RobotAmmo, RobotAmmoChange, RobotAmmoSlot, RobotCard, RobotDeployment,
    RobotReload, RobotShutdown, Scan, SpellHit, SpellPracticeDuration, SpellPreview, SpellProgress,
    SpellReach, SpellReport, SpellStatus, StartSite, SurgeryPreview, SurgeryReport, Survivor,
    ThermalClothing, ThermalPart, TimedEvent, TimedEventKind, TimedEventNotice, TimedEventReport,
    TrapBlock, TrapChoice, TrapEffect, TrapEvent, TrapOutcome, Visibility, WaterPurification, Wave,
    WeaponAttackUse, WeaponCondition, WeaponWear, WeaponWearEvent, WheelHit, WirePlan, World,
    WorldSnapshot, Zombie, ZoneGroup, ZoneOptions, ZoneSearch, ZoneSquare, ZoneType,
    MOVES_PER_TURN, PLAYER_DAMAGE, PLAYER_MAX_HP, YOUR_FOLLOWERS, ZONE_FILTER_LIMIT,
    ZONE_NAME_LIMIT,
};
pub use world::{AttackNotice, AttackText};
pub use world::{ItemUse, UseDenial, UseReport};

pub use world::work;

/// With serde(default), distinguish an omitted field from an explicit, invalid null.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}
