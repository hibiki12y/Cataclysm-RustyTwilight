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
mod world;

pub use attitude::{FactionRelation, MonsterAttitude};
pub use calendar::{Calendar, ClockReading, Season};
pub use catalog::{
    AmmoStats, ArmorLayer, ArmorProfile, ArmorStats, BandageStats, BandageTreatment, Bash,
    BatteryStats, BodyPart, Catalog, Construction, ContainerStats, DamageType, DamageUnit, Debris,
    Definition, Device, DurabilityStats, ExplosionStats, FieldKind, FoodStats, GunStats,
    InjuryRules, ItemDefinition, MagazineStats, MonsterCombat, MonsterDefinition, NeedsRates, Seed,
    ShotStats, Side, SiteRules, StaminaRules, WeaponStats, Weather, ZombieKind, ZombieStats,
};
pub use geometry::{Direction, Point};
pub use map::{Cell, Distance, FieldPlacement, Map, Route};
pub use mapgen::{GeneratedMap, ItemSource, MapLibrary, MapSpec, Spawn, SpawnKind};
pub use world::{community, vehicles};
pub use world::{
    Action, ActiveExplosive, ArmorDamage, AttackReport, AttackSource, BatteryState, BuildActivity,
    BuildReport, CombatReport, Combatant, Crop, CropStage, DamageReport, Exposure, FoodState,
    Freshness, GridPower, HitResult, Injuries, InjuryKind, Item, ItemInstance, LiquidStack, Load,
    Monster, NeedDeath, Needs, Outcome, PartHealth, Posture, RangedPreview, RangedReport,
    RangedWeaponState, StartSite, Survivor, Visibility, WeaponCondition, WeaponWear,
    WeaponWearEvent, World, WorldSnapshot, Zombie, MOVES_PER_TURN, PLAYER_DAMAGE, PLAYER_MAX_HP,
};

/// With serde(default), distinguish an omitted field from an explicit, invalid null.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}
