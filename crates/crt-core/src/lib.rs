//! Data-driven maps and simulation for Cataclysm: Rusty Twilight.

mod attitude;
mod catalog;
mod geometry;
mod map;
mod mapgen;
pub mod overmap;
mod random;
mod world;

pub use attitude::{FactionRelation, MonsterAttitude};
pub use catalog::{
    ArmorLayer, ArmorProfile, ArmorStats, BandageStats, BandageTreatment, BatteryStats, BodyPart,
    Catalog, ContainerStats, DamageType, DamageUnit, Definition, DurabilityStats, InjuryRules,
    ItemDefinition, MonsterCombat, MonsterDefinition, Side, StaminaRules, WeaponStats, ZombieKind,
    ZombieStats,
};
pub use geometry::{Direction, Point};
pub use map::{Cell, Distance, Map, Route};
pub use mapgen::{GeneratedMap, ItemSource, MapLibrary, MapSpec, Spawn, SpawnKind};
pub use world::{
    Action, ArmorDamage, AttackReport, BatteryState, CombatReport, Combatant, DamageReport,
    HitResult, Injuries, InjuryKind, Item, ItemInstance, LiquidStack, Load, Monster, Outcome,
    PartHealth, Survivor, WeaponCondition, WeaponWear, WeaponWearEvent, World, Zombie,
    MOVES_PER_TURN, PLAYER_DAMAGE, PLAYER_MAX_HP,
};

/// With serde(default), distinguish an omitted field from an explicit, invalid null.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}
