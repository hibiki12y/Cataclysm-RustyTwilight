//! Save the active survivor and every visited area without replaying a long
//! action history. Rebuild pre-snapshot releases with their original rules.

mod quarantine;
mod slot;
mod state;

#[cfg(test)]
pub(crate) use quarantine::MAX_RECOVERY_BYTES;
pub(crate) use slot::latest_save;
pub use slot::{protect_inputs, Autosave, Slot};

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use crt_core::{
    setup::WorldSetup, BodyPart, Catalog, Item, MapLibrary, Outcome, Point, Survivor, Wave,
    WeaponWear, ZombieKind,
};
use serde::{Deserialize, Serialize};

use crate::controls::{
    gear_for_key, panels::record::without_records, AimCursor, ItemMenu, Mode, Session,
};
use crate::mission::{
    CampaignRules, InjuryStart, Mission, PickupMode, ShelterKit, Start, StartVersion,
};

const LEGACY_FORMAT: &str = "crt-save-v1";
const FORMAT: &str = "crt-save-v2";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Each release is an explicit allowlist entry. An unknown release may
/// serialize the same names with different semantics, so fail before replay.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Revision {
    Manual,
    Liquids,
    Batteries,
    Wear,
    HandArmor,
    Encounters,
    Injuries,
    Combat,
    Ranged,
    Sectors,
    Snapshot,
    Campaign,
    Calendar,
    Provisions,
    Senses,
    Character,
    Crafting,
    Settlement,
    Environment,
    Levels,
    Community,
    Mobility,
    Vehicles,
    Tactics,
    Powers,
    Graphics,
    Compatibility,
    Missions,
    Title,
    Scripts,
    Spellcraft,
    Assembly,
    Surgery,
    Actions,
    ScriptActions,
    Objectives,
    AdvancedTactics,
    Neighborhood,
    Heritage,
    LayeredLabs,
    LuaDevices,
    Mutagenics,
    ActiveMutations,
    CombatEffects,
    Purification,
    WeaponAttacks,
    NativeConditions,
    NativeFloors,
    Arcana,
    Isometric,
    Traps,
    Radiation,
    Implants,
    NativeActors,
    Hordes,
    NativeMissions,
    SpellEffects,
    PowerNetworks,
    Thermoregulation,
    VehicleHazards,
    NativeInventory,
    MartialTechniques,
    LinkedDevices,
    RpgProgression,
    TrapDeployment,
    MartialSelection,
    HazardFields,
    TrapEffects,
    RpgTraits,
    RpgTraitSelection,
    TeleporterControls,
    FoodTemperature,
    RpgScaling,
    WaterSources,
    RepairOutcomes,
    WebFields,
    ImportedEffects,
    VehicleRefrigeration,
    TailoringAdjustments,
    ShieldBlocks,
    ResidentWebs,
    CompartmentCooling,
    GarmentSizing,
    IngredientAge,
    CorpseDecay,
    GunMods,
    DiseaseProgression,
    MissionEvents,
    MartialConditions,
    AnimalMounts,
    MissionRewards,
    AdvancedGunMods,
    NativeModifiers,
    Parasites,
    TechniqueChecks,
    AnimalCare,
    MissionSites,
    EffectSymptoms,
    BurstFire,
    MissionEncounters,
    MountedTravel,
    GunReliability,
    MissionTerminals,
    GunMaintenance,
    OfficeTower,
    RanchProspectus,
    SupplyDrop,
    Necropolis,
    LabRoutes,
    HospitalBlood,
    RobofacConvoy,
    Photonics,
    Anomaly,
    GunWear,
    DialogueModifiers,
    StairGuide,
    LabRooms,
    NativeProgress,
    RanchWinch,
    HubElevator,
    NativeTargets,
    NativeTravel,
    NativeFollowups,
    NativeTransport,
    MissionChains,
    NativeRecords,
    NativeBoarding,
    GiverRoutes,
    NativeProvision,
    MissionPayment,
    MissionDialogue,
    NativeMissionWorld,
    BackBay,
    MissionStanding,
    TeacherSkills,
    CampUpgrades,
    MissionTraining,
    FarmWorksites,
    LumbermillWorksites,
    RanchWorks,
    SolarArray,
    StyleTraining,
    ScriptedRewards,
    RoofPermission,
    CompanionRewards,
    NativeTraining,
    SkillRecovery,
    PaidTraining,
    MissionStartSites,
    NativeSpeed,
    MissionIdentities,
    ResumedTuition,
    DavePermissionOffer,
    SpellTraining,
    BookSpellClasses,
    NativeSpellStudy,
    NativeSpellPractice,
    BookPractice,
    FungalInfection,
    VehicleCables,
    TankLiquids,
    MissionClaims,
    NativeTracker,
    NativeHorde,
    NativeAnimals,
    NativePacks,
    NativeCity,
    NativeDogs,
    NativeCarriers,
    NativeEvolution,
    NativeCages,
    NativeCatCapture,
    NativeAnimalFollowers,
    NativePetLeashes,
    NativePetOrders,
    NativePetBags,
    NativePetStorage,
    NativePetStairs,
    NativePetArmor,
    NativePetFeeding,
    NativePetPlay,
    NativePetTraining,
    NativeMountFear,
    NativeMountStairs,
    NativePetStash,
    NativePetStashActivity,
    NativeMountedCombat,
    NativePetPush,
    NativeCompanions,
    NativeCompanionActions,
    NativeRobotControls,
    NativeRobotItems,
    MonsterGuns,
    RobotPulses,
    DeathEffects,
    DeathSpawns,
    DeathBlasts,
    /// Every release after 0.206.0, by its wave number.
    Wave(Wave),
}

impl Revision {
    fn of(version: &str) -> Result<Self> {
        Ok(match version {
            "0.13.0" => Self::Manual,
            "0.13.1" => Self::Liquids,
            "0.13.2" => Self::Batteries,
            "0.13.3" => Self::Wear,
            "0.13.4" => Self::HandArmor,
            "0.14.0" => Self::Encounters,
            "0.15.0" => Self::Injuries,
            "0.16.0" => Self::Combat,
            "0.17.0" => Self::Ranged,
            "0.18.0" => Self::Sectors,
            "0.19.0" => Self::Snapshot,
            "0.20.0" => Self::Campaign,
            "0.21.0" => Self::Calendar,
            "0.22.0" => Self::Provisions,
            "0.23.0" => Self::Senses,
            "0.24.0" => Self::Character,
            "0.25.0" => Self::Crafting,
            "0.26.0" => Self::Settlement,
            "0.27.0" => Self::Environment,
            "0.28.0" => Self::Levels,
            "0.29.0" => Self::Community,
            "0.30.0" => Self::Mobility,
            "0.31.0" => Self::Vehicles,
            "0.32.0" => Self::Tactics,
            "0.33.0" => Self::Powers,
            "0.34.0" => Self::Graphics,
            "0.35.0" => Self::Compatibility,
            "0.36.0" => Self::Missions,
            "0.37.0" => Self::Title,
            "0.38.0" => Self::Scripts,
            "0.39.0" => Self::Spellcraft,
            "0.40.0" => Self::Assembly,
            "0.41.0" => Self::Surgery,
            "0.42.0" => Self::Actions,
            "0.43.0" => Self::ScriptActions,
            "0.44.0" => Self::Objectives,
            "0.45.0" => Self::AdvancedTactics,
            "0.46.0" => Self::Neighborhood,
            "0.47.0" => Self::Heritage,
            "0.48.0" => Self::LayeredLabs,
            "0.49.0" => Self::LuaDevices,
            "0.50.0" => Self::Mutagenics,
            "0.51.0" => Self::ActiveMutations,
            "0.52.0" => Self::CombatEffects,
            "0.53.0" => Self::Purification,
            "0.54.0" => Self::WeaponAttacks,
            "0.55.0" => Self::NativeConditions,
            "0.56.0" => Self::NativeFloors,
            "0.57.0" => Self::Arcana,
            "0.58.0" => Self::Isometric,
            "0.59.0" => Self::Traps,
            "0.60.0" => Self::Radiation,
            "0.61.0" => Self::Implants,
            "0.62.0" => Self::NativeActors,
            "0.63.0" => Self::Hordes,
            "0.64.0" => Self::NativeMissions,
            "0.65.0" => Self::SpellEffects,
            "0.66.0" => Self::PowerNetworks,
            "0.67.0" => Self::Thermoregulation,
            "0.68.0" => Self::VehicleHazards,
            "0.69.0" => Self::NativeInventory,
            "0.70.0" => Self::MartialTechniques,
            "0.71.0" => Self::LinkedDevices,
            "0.72.0" => Self::RpgProgression,
            "0.73.0" => Self::TrapDeployment,
            "0.74.0" => Self::MartialSelection,
            "0.75.0" => Self::HazardFields,
            "0.76.0" => Self::TrapEffects,
            "0.77.0" => Self::RpgTraits,
            "0.78.0" => Self::RpgTraitSelection,
            "0.79.0" => Self::TeleporterControls,
            "0.80.0" => Self::FoodTemperature,
            "0.81.0" => Self::RpgScaling,
            "0.82.0" => Self::WaterSources,
            "0.83.0" => Self::RepairOutcomes,
            "0.84.0" => Self::WebFields,
            "0.85.0" => Self::ImportedEffects,
            "0.86.0" => Self::VehicleRefrigeration,
            "0.87.0" => Self::TailoringAdjustments,
            "0.88.0" => Self::ShieldBlocks,
            "0.89.0" => Self::ResidentWebs,
            "0.90.0" => Self::CompartmentCooling,
            "0.91.0" => Self::GarmentSizing,
            "0.92.0" => Self::IngredientAge,
            "0.93.0" => Self::CorpseDecay,
            "0.94.0" => Self::GunMods,
            "0.95.0" => Self::DiseaseProgression,
            "0.96.0" => Self::MissionEvents,
            "0.97.0" => Self::MartialConditions,
            "0.98.0" => Self::AnimalMounts,
            "0.99.0" => Self::MissionRewards,
            "0.100.0" => Self::AdvancedGunMods,
            "0.101.0" => Self::NativeModifiers,
            "0.102.0" => Self::Parasites,
            "0.103.0" => Self::TechniqueChecks,
            "0.104.0" => Self::AnimalCare,
            "0.105.0" => Self::MissionSites,
            "0.106.0" => Self::EffectSymptoms,
            "0.107.0" => Self::BurstFire,
            "0.108.0" => Self::MissionEncounters,
            "0.109.0" => Self::MountedTravel,
            "0.110.0" => Self::GunReliability,
            "0.111.0" => Self::MissionTerminals,
            "0.112.0" => Self::GunMaintenance,
            "0.113.0" => Self::OfficeTower,
            "0.114.0" => Self::RanchProspectus,
            "0.115.0" => Self::SupplyDrop,
            "0.116.0" => Self::Necropolis,
            "0.117.0" => Self::LabRoutes,
            "0.118.0" => Self::HospitalBlood,
            "0.119.0" => Self::RobofacConvoy,
            "0.120.0" => Self::Photonics,
            "0.121.0" => Self::Anomaly,
            "0.122.0" => Self::GunWear,
            "0.123.0" => Self::DialogueModifiers,
            "0.124.0" => Self::StairGuide,
            "0.125.0" => Self::LabRooms,
            "0.126.0" => Self::NativeProgress,
            "0.127.0" | "0.128.0" => Self::RanchWinch,
            "0.129.0" => Self::HubElevator,
            "0.130.0" => Self::NativeTargets,
            "0.131.0" => Self::NativeTravel,
            "0.132.0" => Self::NativeFollowups,
            "0.133.0" => Self::NativeTransport,
            "0.134.0" => Self::MissionChains,
            "0.135.0" => Self::NativeRecords,
            "0.136.0" => Self::NativeBoarding,
            "0.137.0" => Self::GiverRoutes,
            "0.138.0" => Self::NativeProvision,
            "0.139.0" => Self::MissionPayment,
            "0.140.0" => Self::MissionDialogue,
            "0.141.0" => Self::NativeMissionWorld,
            "0.142.0" => Self::BackBay,
            "0.143.0" => Self::MissionStanding,
            "0.144.0" => Self::TeacherSkills,
            "0.145.0" => Self::CampUpgrades,
            "0.146.0" => Self::MissionTraining,
            "0.147.0" => Self::FarmWorksites,
            "0.148.0" => Self::LumbermillWorksites,
            "0.149.0" => Self::RanchWorks,
            "0.150.0" => Self::SolarArray,
            "0.151.0" => Self::StyleTraining,
            "0.152.0" => Self::ScriptedRewards,
            "0.153.0" => Self::RoofPermission,
            "0.154.0" => Self::CompanionRewards,
            "0.155.0" => Self::NativeTraining,
            "0.156.0" => Self::SkillRecovery,
            "0.157.0" => Self::PaidTraining,
            "0.158.0" => Self::MissionStartSites,
            "0.159.0" => Self::NativeSpeed,
            "0.160.0" => Self::MissionIdentities,
            "0.161.0" => Self::ResumedTuition,
            "0.162.0" => Self::DavePermissionOffer,
            "0.163.0" => Self::SpellTraining,
            "0.164.0" => Self::BookSpellClasses,
            "0.165.0" => Self::NativeSpellStudy,
            "0.166.0" => Self::NativeSpellPractice,
            "0.167.0" => Self::BookPractice,
            "0.168.0" => Self::FungalInfection,
            "0.169.0" => Self::VehicleCables,
            "0.170.0" => Self::TankLiquids,
            "0.171.0" => Self::MissionClaims,
            "0.172.0" => Self::NativeTracker,
            "0.173.0" => Self::NativeHorde,
            "0.174.0" => Self::NativeAnimals,
            "0.175.0" => Self::NativePacks,
            "0.176.0" => Self::NativeCity,
            "0.177.0" => Self::NativeDogs,
            "0.178.0" => Self::NativeCarriers,
            "0.179.0" => Self::NativeEvolution,
            "0.180.0" => Self::NativeCages,
            "0.181.0" => Self::NativeCatCapture,
            "0.182.0" => Self::NativeAnimalFollowers,
            "0.183.0" => Self::NativePetLeashes,
            "0.184.0" => Self::NativePetOrders,
            "0.185.0" => Self::NativePetBags,
            "0.186.0" => Self::NativePetStorage,
            "0.187.0" => Self::NativePetStairs,
            "0.188.0" => Self::NativePetArmor,
            "0.189.0" => Self::NativePetFeeding,
            "0.190.0" => Self::NativePetPlay,
            "0.191.0" => Self::NativePetTraining,
            "0.192.0" => Self::NativeMountFear,
            "0.193.0" => Self::NativeMountStairs,
            "0.194.0" => Self::NativePetStash,
            "0.195.0" => Self::NativePetStashActivity,
            "0.196.0" => Self::NativeMountedCombat,
            "0.197.0" => Self::NativePetPush,
            "0.198.0" => Self::NativeCompanions,
            "0.199.0" => Self::NativeCompanionActions,
            "0.200.0" => Self::NativeRobotControls,
            "0.201.0" => Self::NativeRobotItems,
            "0.202.0" => Self::MonsterGuns,
            "0.203.0" => Self::RobotPulses,
            "0.204.0" => Self::DeathEffects,
            "0.205.0" => Self::DeathSpawns,
            "0.206.0" => Self::DeathBlasts,
            _ => Self::Wave(
                Wave::of_release(version)
                    .with_context(|| format!("save requires CRT {version}"))?,
            ),
        })
    }

    /// The first release that could start a campaign with these rules.
    fn introducing(rules: CampaignRules) -> Self {
        match rules {
            CampaignRules::Original => Self::Campaign,
            CampaignRules::Provisions => Self::Provisions,
            CampaignRules::Senses => Self::Senses,
            CampaignRules::Character => Self::Character,
            CampaignRules::Crafting => Self::Crafting,
            CampaignRules::Settlement => Self::Settlement,
            CampaignRules::Environment => Self::Environment,
            CampaignRules::Levels => Self::Levels,
            CampaignRules::Community => Self::Community,
            CampaignRules::Mobility => Self::Mobility,
            CampaignRules::Vehicles => Self::Vehicles,
            CampaignRules::Tactics => Self::Tactics,
            CampaignRules::Powers => Self::Powers,
            CampaignRules::Graphics => Self::Graphics,
            CampaignRules::Compatibility => Self::Compatibility,
            CampaignRules::Missions => Self::Missions,
            CampaignRules::Title => Self::Title,
            CampaignRules::Scripts => Self::Scripts,
            CampaignRules::Spellcraft => Self::Spellcraft,
            CampaignRules::Assembly => Self::Assembly,
            CampaignRules::Surgery => Self::Surgery,
            CampaignRules::Actions => Self::Actions,
            CampaignRules::ScriptActions => Self::ScriptActions,
            CampaignRules::Objectives => Self::Objectives,
            CampaignRules::AdvancedTactics => Self::AdvancedTactics,
            CampaignRules::Neighborhood => Self::Neighborhood,
            CampaignRules::Heritage => Self::Heritage,
            CampaignRules::LayeredLabs => Self::LayeredLabs,
            CampaignRules::LuaDevices => Self::LuaDevices,
            CampaignRules::Mutagenics => Self::Mutagenics,
            CampaignRules::ActiveMutations => Self::ActiveMutations,
            CampaignRules::CombatEffects => Self::CombatEffects,
            CampaignRules::Purification => Self::Purification,
            CampaignRules::WeaponAttacks => Self::WeaponAttacks,
            CampaignRules::NativeConditions => Self::NativeConditions,
            CampaignRules::NativeFloors => Self::NativeFloors,
            CampaignRules::Arcana => Self::Arcana,
            CampaignRules::Isometric => Self::Isometric,
            CampaignRules::Traps => Self::Traps,
            CampaignRules::Radiation => Self::Radiation,
            CampaignRules::Implants => Self::Implants,
            CampaignRules::NativeActors => Self::NativeActors,
            CampaignRules::Hordes => Self::Hordes,
            CampaignRules::NativeMissions => Self::NativeMissions,
            CampaignRules::SpellEffects => Self::SpellEffects,
            CampaignRules::PowerNetworks => Self::PowerNetworks,
            CampaignRules::Thermoregulation => Self::Thermoregulation,
            CampaignRules::VehicleHazards => Self::VehicleHazards,
            CampaignRules::NativeInventory => Self::NativeInventory,
            CampaignRules::MartialTechniques => Self::MartialTechniques,
            CampaignRules::LinkedDevices => Self::LinkedDevices,
            CampaignRules::RpgProgression => Self::RpgProgression,
            CampaignRules::TrapDeployment => Self::TrapDeployment,
            CampaignRules::MartialSelection => Self::MartialSelection,
            CampaignRules::HazardFields => Self::HazardFields,
            CampaignRules::TrapEffects => Self::TrapEffects,
            CampaignRules::RpgTraits => Self::RpgTraits,
            CampaignRules::RpgTraitSelection => Self::RpgTraitSelection,
            CampaignRules::TeleporterControls => Self::TeleporterControls,
            CampaignRules::FoodTemperature => Self::FoodTemperature,
            CampaignRules::RpgScaling => Self::RpgScaling,
            CampaignRules::WaterSources => Self::WaterSources,
            CampaignRules::RepairOutcomes => Self::RepairOutcomes,
            CampaignRules::WebFields => Self::WebFields,
            CampaignRules::ImportedEffects => Self::ImportedEffects,
            CampaignRules::VehicleRefrigeration => Self::VehicleRefrigeration,
            CampaignRules::TailoringAdjustments => Self::TailoringAdjustments,
            CampaignRules::ShieldBlocks => Self::ShieldBlocks,
            CampaignRules::ResidentWebs => Self::ResidentWebs,
            CampaignRules::CompartmentCooling => Self::CompartmentCooling,
            CampaignRules::GarmentSizing => Self::GarmentSizing,
            CampaignRules::IngredientAge => Self::IngredientAge,
            CampaignRules::CorpseDecay => Self::CorpseDecay,
            CampaignRules::GunMods => Self::GunMods,
            CampaignRules::DiseaseProgression => Self::DiseaseProgression,
            CampaignRules::MissionEvents => Self::MissionEvents,
            CampaignRules::MartialConditions => Self::MartialConditions,
            CampaignRules::AnimalMounts => Self::AnimalMounts,
            CampaignRules::MissionRewards => Self::MissionRewards,
            CampaignRules::AdvancedGunMods => Self::AdvancedGunMods,
            CampaignRules::NativeModifiers => Self::NativeModifiers,
            CampaignRules::Parasites => Self::Parasites,
            CampaignRules::TechniqueChecks => Self::TechniqueChecks,
            CampaignRules::AnimalCare => Self::AnimalCare,
            CampaignRules::MissionSites => Self::MissionSites,
            CampaignRules::EffectSymptoms => Self::EffectSymptoms,
            CampaignRules::BurstFire => Self::BurstFire,
            CampaignRules::MissionEncounters => Self::MissionEncounters,
            CampaignRules::MountedTravel => Self::MountedTravel,
            CampaignRules::GunReliability => Self::GunReliability,
            CampaignRules::MissionTerminals => Self::MissionTerminals,
            CampaignRules::GunMaintenance => Self::GunMaintenance,
            CampaignRules::OfficeTower => Self::OfficeTower,
            CampaignRules::RanchProspectus => Self::RanchProspectus,
            CampaignRules::SupplyDrop => Self::SupplyDrop,
            CampaignRules::Necropolis => Self::Necropolis,
            CampaignRules::LabRoutes => Self::LabRoutes,
            CampaignRules::HospitalBlood => Self::HospitalBlood,
            CampaignRules::RobofacConvoy => Self::RobofacConvoy,
            CampaignRules::Photonics => Self::Photonics,
            CampaignRules::Anomaly => Self::Anomaly,
            CampaignRules::GunWear => Self::GunWear,
            CampaignRules::DialogueModifiers => Self::DialogueModifiers,
            CampaignRules::StairGuide => Self::StairGuide,
            CampaignRules::LabRooms => Self::LabRooms,
            CampaignRules::NativeProgress => Self::NativeProgress,
            CampaignRules::RanchWinch => Self::RanchWinch,
            CampaignRules::HubElevator => Self::HubElevator,
            CampaignRules::NativeTargets => Self::NativeTargets,
            CampaignRules::NativeTravel => Self::NativeTravel,
            CampaignRules::NativeFollowups => Self::NativeFollowups,
            CampaignRules::NativeTransport => Self::NativeTransport,
            CampaignRules::MissionChains => Self::MissionChains,
            CampaignRules::NativeRecords => Self::NativeRecords,
            CampaignRules::NativeBoarding => Self::NativeBoarding,
            CampaignRules::GiverRoutes => Self::GiverRoutes,
            CampaignRules::NativeProvision => Self::NativeProvision,
            CampaignRules::MissionPayment => Self::MissionPayment,
            CampaignRules::MissionDialogue => Self::MissionDialogue,
            CampaignRules::NativeMissionWorld => Self::NativeMissionWorld,
            CampaignRules::BackBay => Self::BackBay,
            CampaignRules::MissionStanding => Self::MissionStanding,
            CampaignRules::TeacherSkills => Self::TeacherSkills,
            CampaignRules::CampUpgrades => Self::CampUpgrades,
            CampaignRules::MissionTraining => Self::MissionTraining,
            CampaignRules::FarmWorksites => Self::FarmWorksites,
            CampaignRules::LumbermillWorksites => Self::LumbermillWorksites,
            CampaignRules::RanchWorks => Self::RanchWorks,
            CampaignRules::SolarArray => Self::SolarArray,
            CampaignRules::StyleTraining => Self::StyleTraining,
            CampaignRules::ScriptedRewards => Self::ScriptedRewards,
            CampaignRules::RoofPermission => Self::RoofPermission,
            CampaignRules::CompanionRewards => Self::CompanionRewards,
            CampaignRules::NativeTraining => Self::NativeTraining,
            CampaignRules::SkillRecovery => Self::SkillRecovery,
            CampaignRules::PaidTraining => Self::PaidTraining,
            CampaignRules::MissionStartSites => Self::MissionStartSites,
            CampaignRules::NativeSpeed => Self::NativeSpeed,
            CampaignRules::MissionIdentities => Self::MissionIdentities,
            CampaignRules::ResumedTuition => Self::ResumedTuition,
            CampaignRules::DavePermissionOffer => Self::DavePermissionOffer,
            CampaignRules::SpellTraining => Self::SpellTraining,
            CampaignRules::BookSpellClasses => Self::BookSpellClasses,
            CampaignRules::NativeSpellStudy => Self::NativeSpellStudy,
            CampaignRules::NativeSpellPractice => Self::NativeSpellPractice,
            CampaignRules::BookPractice => Self::BookPractice,
            CampaignRules::FungalInfection => Self::FungalInfection,
            CampaignRules::VehicleCables => Self::VehicleCables,
            CampaignRules::TankLiquids => Self::TankLiquids,
            CampaignRules::MissionClaims => Self::MissionClaims,
            CampaignRules::NativeTracker => Self::NativeTracker,
            CampaignRules::NativeHorde => Self::NativeHorde,
            CampaignRules::NativeAnimals => Self::NativeAnimals,
            CampaignRules::NativePacks => Self::NativePacks,
            CampaignRules::NativeCity => Self::NativeCity,
            CampaignRules::NativeDogs => Self::NativeDogs,
            CampaignRules::NativeCarriers => Self::NativeCarriers,
            CampaignRules::NativeEvolution => Self::NativeEvolution,
            CampaignRules::NativeCages => Self::NativeCages,
            CampaignRules::NativeCatCapture => Self::NativeCatCapture,
            CampaignRules::NativeAnimalFollowers => Self::NativeAnimalFollowers,
            CampaignRules::NativePetLeashes => Self::NativePetLeashes,
            CampaignRules::NativePetOrders => Self::NativePetOrders,
            CampaignRules::NativePetBags => Self::NativePetBags,
            CampaignRules::NativePetStorage => Self::NativePetStorage,
            CampaignRules::NativePetStairs => Self::NativePetStairs,
            CampaignRules::NativePetArmor => Self::NativePetArmor,
            CampaignRules::NativePetFeeding => Self::NativePetFeeding,
            CampaignRules::NativePetPlay => Self::NativePetPlay,
            CampaignRules::NativePetTraining => Self::NativePetTraining,
            CampaignRules::NativeMountFear => Self::NativeMountFear,
            CampaignRules::NativeMountStairs => Self::NativeMountStairs,
            CampaignRules::NativePetStash => Self::NativePetStash,
            CampaignRules::NativePetStashActivity => Self::NativePetStashActivity,
            CampaignRules::NativeMountedCombat => Self::NativeMountedCombat,
            CampaignRules::NativePetPush => Self::NativePetPush,
            CampaignRules::NativeCompanions => Self::NativeCompanions,
            CampaignRules::NativeCompanionActions => Self::NativeCompanionActions,
            CampaignRules::NativeRobotControls => Self::NativeRobotControls,
            CampaignRules::NativeRobotItems => Self::NativeRobotItems,
            CampaignRules::MonsterGuns => Self::MonsterGuns,
            CampaignRules::RobotPulses => Self::RobotPulses,
            CampaignRules::DeathEffects => Self::DeathEffects,
            CampaignRules::DeathSpawns => Self::DeathSpawns,
            CampaignRules::DeathBlasts => Self::DeathBlasts,
            CampaignRules::Wave(wave) => Self::Wave(wave),
        }
    }
}

#[cfg(test)]
#[path = "../../crt-core/tests/common/older.rs"]
mod older;

/// Tests load BN files with the current parser. Give the result the rules
/// that the first release with `rules` wrote, so an older campaign accepts it.
#[cfg(test)]
pub(crate) fn imported_by(save: crt_core::BnSave, rules: CampaignRules) -> crt_core::BnSave {
    let revision = Revision::introducing(rules);
    let release = (13..)
        .map(|minor| format!("0.{minor}.0"))
        .find(|release| Revision::of(release).is_ok_and(|r| r >= revision))
        .expect("every campaign revision has a release");
    let mut import = serde_json::to_value(save).unwrap();
    older::rewind(&mut import, &release);
    serde_json::from_value(import).unwrap()
}

/// Sign an edited save again. The checks behind the checksum can then refuse it.
#[cfg(test)]
pub(crate) fn signed(file: serde_json::Value) -> Result<Vec<u8>> {
    let mut file: FileContents = serde_json::from_value(file)?;
    file.checksum = checksum_of(&file.game)?;
    Ok(serde_json::to_vec(&file)?)
}

// World snapshots include parked maps, inventories and actors. Legacy
// action-only saves retain the original 1 MiB limit before replay.
const LEGACY_MAX_BYTES: u64 = 1024 * 1024;
/// The largest save that can be written or read.
pub(crate) const MAX_BYTES: u64 = 256 * LEGACY_MAX_BYTES;
/// Default save format is compact JSON (`0` disables pretty-printing) for
/// ~60-65% smaller saves and faster loads; older pretty-printed saves remain
/// fully readable via `parse`.
const PRETTY_BYTES: u64 = 0;

/// Reconstruct the starting wing from campaign data and compare the full
/// itinerary. The file cannot choose an arbitrary map or landing.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct StartingFloor {
    building: String,
    layout_seed: u64,
    z: i8,
    map: String,
    position: Point,
    stairs: Vec<(Point, Point)>,
}

impl StartingFloor {
    fn of(mission: &Mission<'_>) -> Option<Self> {
        let start = mission.campaign.as_ref()?.start_site.as_ref()?;
        let floor = start.building.as_ref()?;
        Some(Self {
            building: floor.building.id.clone(),
            layout_seed: floor.layout_seed,
            z: floor.z,
            map: start.site.map.clone(),
            position: start.site.position,
            stairs: floor.stairs().to_vec(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Checkpoint {
    format: String,
    version: String,
    seed: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) campaign: bool,
    /// The tutorial game. Such a save never takes the place of a campaign.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) tutorial: bool,
    /// The progress in the tutorial. The first tutorial had none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) course: Option<crate::mission::tutorial::Course>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) campaign_rules: Option<crate::mission::CampaignRules>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wandering_hordes: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    random_npcs: bool,
    /// The name and the options that the player chose for the world. The mods
    /// are in `compatibility`. Omitted by a world without choices.
    #[serde(default, skip_serializing_if = "WorldSetup::is_default")]
    pub(crate) world: WorldSetup,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frontier_spawns: bool,
    /// The first web saves also used map_start, with a valley beneath the site.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    scenario_world: bool,
    /// Omitted by the first native web scenarios, which gave out loose knives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    scenario_outfits: bool,
    /// Omitted by campaigns that began before garments could share a layer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shared_layers: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hazard: Option<(crt_core::FieldKind, u8)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    starting_floor: Option<StartingFloor>,
    /// Old starts, and professions without holstered guns, omit this list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    starting_holsters: Vec<(u64, u64)>,
    /// Some older starts kept only their guns inside holsters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    starting_pouches: Vec<(u64, u64)>,
    /// Older professions issued loose cells even after packing magazines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    starting_cells: Vec<(u64, u64)>,
    /// Earlier saves kept an oversized load as a separate pack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    capped_loads: Vec<(u64, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) quest_giver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) quest_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sleeping: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    alarm_menu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    treat_disinfect: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) character: Option<crt_core::character::CharacterOptions>,
    /// Older starts laid the contents of the profession's items beside them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    packed_start: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    character_page: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    character_offset: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crafting: Option<crate::controls::CraftMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    homestead: Option<crate::controls::HomesteadMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    community: Option<crate::controls::CommunityMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mobility: Option<crate::controls::MobilityMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vehicle: Option<crate::controls::VehicleMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tactics: Option<crate::controls::TacticsMenu>,
    #[serde(
        default,
        skip_serializing_if = "crate::mission::PowerOptions::is_empty"
    )]
    pub(crate) powers: crate::mission::PowerOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    powers_menu: Option<crate::controls::PowersMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    panel: Option<crate::controls::PanelMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clock: Option<crate::mission::ClockStart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guide_exit: Option<crt_core::Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guide_stair: Option<crt_core::Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) encounter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sector: Option<String>,
    survival: bool,
    survivor: Option<Survivor>,
    shelter_item: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    water_kit: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    armor_kit: bool,
    #[serde(default)]
    pickup: PickupMode,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    limit_pickup_capacity: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weapon_wear: Option<WeaponWear>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    injury_start: Option<InjuryStart>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    combat: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    combat_page: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ranged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ranged_kit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aim: Option<AimCursor>,
    actions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_pickup: Option<u64>,
    #[serde(default)]
    menu: ItemMenu,
    mode: Mode,
    guide: bool,
    rules: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<state::MissionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) compatibility: Option<crate::compat::Compatibility>,
}

impl Checkpoint {
    /// The catalog on which this save opens: the loaded data under the
    /// options of its world. None if the loaded one is right already.
    pub(crate) fn world_catalog(&self, data: &Catalog) -> Result<Option<Catalog>> {
        if self.world == *data.world_setup() {
            return Ok(None);
        }
        Ok(Some(data.for_world(&self.world)?))
    }
}

#[derive(Serialize)]
struct CheckpointRef<'a> {
    format: &'a str,
    version: &'a str,
    seed: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    campaign: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    tutorial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    course: Option<&'a crate::mission::tutorial::Course>,
    #[serde(skip_serializing_if = "Option::is_none")]
    campaign_rules: Option<crate::mission::CampaignRules>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    wandering_hordes: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    random_npcs: bool,
    #[serde(skip_serializing_if = "world_is_default")]
    world: &'a WorldSetup,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    frontier_spawns: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    scenario_world: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    scenario_outfits: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    shared_layers: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hazard: Option<(crt_core::FieldKind, u8)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    site: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starting_floor: Option<StartingFloor>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    starting_holsters: &'a [(u64, u64)],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    starting_pouches: &'a [(u64, u64)],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    starting_cells: &'a [(u64, u64)],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    capped_loads: &'a [(u64, u16)],
    #[serde(skip_serializing_if = "Option::is_none")]
    quest_giver: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quest_id: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    sleeping: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    alarm_menu: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    treat_disinfect: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    character: Option<&'a crt_core::character::CharacterOptions>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    packed_start: bool,
    #[serde(skip_serializing_if = "is_zero")]
    character_page: usize,
    #[serde(skip_serializing_if = "is_zero")]
    character_offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    crafting: Option<&'a crate::controls::CraftMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    homestead: Option<&'a crate::controls::HomesteadMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    community: Option<&'a crate::controls::CommunityMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mobility: Option<&'a crate::controls::MobilityMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vehicle: Option<&'a crate::controls::VehicleMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tactics: Option<crate::controls::TacticsMenu>,
    #[serde(skip_serializing_if = "powers_empty")]
    powers: &'a crate::mission::PowerOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    powers_menu: Option<crate::controls::PowersMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    panel: Option<&'a crate::controls::PanelMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clock: Option<crate::mission::ClockStart>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guide_exit: Option<crt_core::Direction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guide_stair: Option<crt_core::Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encounter: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sector: Option<&'a str>,
    survival: bool,
    survivor: Option<Survivor>,
    shelter_item: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    water_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    armor_kit: bool,
    pickup: PickupMode,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    limit_pickup_capacity: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    weapon_wear: Option<WeaponWear>,
    #[serde(skip_serializing_if = "Option::is_none")]
    injury_start: Option<InjuryStart>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    combat: bool,
    #[serde(skip_serializing_if = "is_zero")]
    combat_page: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ranged: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ranged_kit: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aim: Option<AimCursor>,
    actions: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    legacy_pickup: Option<u64>,
    menu: &'a ItemMenu,
    mode: Mode,
    guide: bool,
    rules: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'a state::MissionState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compatibility: Option<&'a crate::compat::Compatibility>,
}

fn world_is_default(world: &&WorldSetup) -> bool {
    world.is_default()
}

fn powers_empty(p: &&crate::mission::PowerOptions) -> bool {
    p.is_empty()
}

pub(super) fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = Fnv::default();
    hash.update(bytes);
    hash.0
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileContents {
    game: Checkpoint,
    checksum: u64,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

// FNV-1a over a stable byte representation detects accidental corruption across platforms.
// This is a local save format, with no authenticity or anti-cheat guarantee.
#[cfg(test)]
fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Fnv::default();
    hash.update(bytes);
    hash.0
}

/// The same sum, taken while serde writes, so the text is never built.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn update(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    }
}

impl std::io::Write for Fnv {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn checksum_of(value: &impl Serialize) -> Result<u64> {
    let mut hash = Fnv::default();
    serde_json::to_writer(&mut hash, value)?;
    Ok(hash.0)
}

/// Keeps at most `max` bytes and then fails.
struct Bounded {
    bytes: Vec<u8>,
    max: usize,
    full: bool,
}

impl std::io::Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.max - self.bytes.len() {
            self.full = true;
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Writes every byte to `out` while updating the FNV checksum in one pass.
struct TeeWriter<W> {
    out: W,
    hash: Fnv,
}

impl<W: std::io::Write> std::io::Write for TeeWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.out.write(bytes)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn push_bounded(out: &mut Vec<u8>, bytes: &[u8], max: usize) -> bool {
    if bytes.len() > max.saturating_sub(out.len()) {
        return false;
    }
    out.extend_from_slice(bytes);
    true
}

fn push_indent(out: &mut Vec<u8>, indent: usize, max: usize) -> bool {
    let spaces = indent.saturating_mul(2);
    if 1usize.saturating_add(spaces) > max.saturating_sub(out.len()) {
        return false;
    }
    out.push(b'\n');
    out.resize(out.len() + spaces, b' ');
    true
}

/// Format compact serde_json output identically to `serde_json::to_writer_pretty`,
/// returning `None` if the formatted text would exceed `max` bytes.
fn pretty_json(compact: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(compact.len().min(max));
    let mut indent = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0usize;
    while i < compact.len() {
        let b = compact[i];
        if in_string {
            if !push_bounded(&mut out, &[b], max) {
                return None;
            }
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                if !push_bounded(&mut out, b"\"", max) {
                    return None;
                }
            }
            b'{' => {
                if compact.get(i + 1) == Some(&b'}') {
                    if !push_bounded(&mut out, b"{}", max) {
                        return None;
                    }
                    i += 2;
                    continue;
                }
                indent += 1;
                if !push_bounded(&mut out, b"{", max) || !push_indent(&mut out, indent, max) {
                    return None;
                }
            }
            b'[' => {
                if compact.get(i + 1) == Some(&b']') {
                    if !push_bounded(&mut out, b"[]", max) {
                        return None;
                    }
                    i += 2;
                    continue;
                }
                indent += 1;
                if !push_bounded(&mut out, b"[", max) || !push_indent(&mut out, indent, max) {
                    return None;
                }
            }
            b'}' | b']' => {
                indent = indent.checked_sub(1)?;
                if !push_indent(&mut out, indent, max) || !push_bounded(&mut out, &[b], max) {
                    return None;
                }
            }
            b',' => {
                if !push_bounded(&mut out, b",", max) || !push_indent(&mut out, indent, max) {
                    return None;
                }
            }
            b':' => {
                if !push_bounded(&mut out, b": ", max) {
                    return None;
                }
            }
            _ => {
                if !push_bounded(&mut out, &[b], max) {
                    return None;
                }
            }
        }
        i += 1;
    }
    Some(out)
}

/// Serialize `game` once in compact form while computing its FNV checksum, then
/// pretty-print if that fits within `pretty`, else return compact within `max`.
fn encode_envelope(game: &impl Serialize, pretty: u64, max: u64) -> Result<Vec<u8>> {
    let max_len = usize::try_from(max).unwrap_or(usize::MAX);
    let pretty_len = usize::try_from(pretty).unwrap_or(usize::MAX);
    let mut tee = TeeWriter {
        out: Bounded {
            bytes: Vec::new(),
            max: max_len,
            full: false,
        },
        hash: Fnv::default(),
    };
    let written = serde_json::to_writer(&mut tee, game);
    if tee.out.full {
        anyhow::bail!("save file too large");
    }
    written?;
    let game_bytes = tee.out.bytes;
    let checksum = tee.hash.0;
    let suffix = format!(",\"checksum\":{checksum}}}");
    let compact_len = 8usize
        .saturating_add(game_bytes.len())
        .saturating_add(suffix.len());
    ensure!(compact_len <= max_len, "save file too large");
    let mut compact = Vec::with_capacity(compact_len);
    compact.extend_from_slice(b"{\"game\":");
    compact.extend_from_slice(&game_bytes);
    compact.extend_from_slice(suffix.as_bytes());
    drop(game_bytes);
    if pretty_len > 0 {
        if let Some(formatted) = pretty_json(&compact, pretty_len) {
            return Ok(formatted);
        }
    }
    Ok(compact)
}

/// The bytes of a save after a change in its text, with the right checksum.
#[cfg(test)]
pub(crate) fn forged(text: &str) -> Result<Vec<u8>> {
    let save: FileContents = serde_json::from_str(text)?;
    encode_envelope(&save.game, 0, u64::MAX)
}

/// Pretty while that fits, else compact. The checksum covers the compact text
/// of `game`, so white space does not matter.
#[cfg(test)]
fn bounded(value: &impl Serialize, max: u64, pretty: bool) -> Result<Option<Vec<u8>>> {
    let mut out = Bounded {
        bytes: Vec::new(),
        max: usize::try_from(max).unwrap_or(usize::MAX),
        full: false,
    };
    let written = if pretty {
        serde_json::to_writer_pretty(&mut out, value)
    } else {
        serde_json::to_writer(&mut out, value)
    };
    if out.full {
        return Ok(None);
    }
    written?;
    Ok(Some(out.bytes))
}

#[cfg(test)]
fn file_text(value: &impl Serialize, pretty: u64, max: u64) -> Result<Vec<u8>> {
    if let Some(bytes) = bounded(value, pretty, true)? {
        return Ok(bytes);
    }
    bounded(value, max, false)?.context("save file too large")
}

/// Include every potential door replacement, the generated tiles and the initial ground supplies.
fn rules(data: &Catalog, initial: &Mission, revision: Revision) -> Result<u64> {
    let map = initial.world.map();
    let mut bytes = Fnv::default();
    serde_json::to_writer(
        &mut bytes,
        &(
            data.terrains().collect::<Vec<_>>(),
            data.furnishings().collect::<Vec<_>>(),
            data.battery_capacity(),
            data.bandage(),
            data.stamina_rules(),
            Item::WEAPONS.map(|item| (data.item_id(item), data.weapon_stats(item))),
            Item::ARMORS.map(|item| (data.item_id(item), data.armor_stats(item))),
            BodyPart::ALL.map(BodyPart::id),
            data.hit_weights(),
            ZombieKind::ALL.map(|kind| (kind.id(), data.zombie_stats(kind))),
            map.width(),
            map.height(),
            initial.limit,
        ),
    )?;
    for y in 0..map.height() {
        for x in 0..map.width() {
            let point = Point { x, y };
            let cell = map.at(point).expect("in-bounds square");
            serde_json::to_writer(
                &mut bytes,
                &(&cell.terrain.id, cell.furniture.map(|f| &f.id)),
            )?;
        }
    }
    // Placement order assigns the physical ids. Persist the resolved rules
    // and BN names, never a transient index into a particular catalog.
    for it in initial.world.instances() {
        let pos = it.position.map(|p| (p.x, p.y));
        let id = data.item_id(it.kind);
        // Verify the fields that were serialized when the checkpoint was written.
        let mut legacy;
        let mut definition = data.item_definition(id);
        if revision < Revision::Wear {
            legacy = definition.cloned();
            if let Some(def) = &mut legacy {
                def.durability = None;
                if revision < Revision::Batteries {
                    def.battery = None;
                }
                if revision < Revision::Liquids {
                    def.container = None;
                    def.liquid = false;
                }
            }
            definition = legacy.as_ref();
        }
        serde_json::to_writer(
            &mut bytes,
            &(
                it.id,
                pos,
                id,
                it.count,
                definition,
                data.weapon_stats(it.kind),
            ),
        )?;
        if revision >= Revision::HandArmor {
            serde_json::to_writer(&mut bytes, &data.armor_stats(it.kind))?;
        }
        if let Some(stack) = initial.world.contents(it.id) {
            let liquid = data.item_id(stack.kind);
            serde_json::to_writer(
                &mut bytes,
                &(
                    it.id,
                    stack.id,
                    liquid,
                    stack.charges,
                    data.item_definition(liquid),
                ),
            )?;
        }
    }
    if let Some(encounter) = &initial.encounter {
        let start = initial.world.player();
        serde_json::to_writer(
            &mut bytes,
            &(
                &encounter.id,
                start.x,
                start.y,
                initial.world.unplaced_monsters(),
            ),
        )?;
        for actor in initial.world.monsters() {
            let pos = actor.position;
            serde_json::to_writer(&mut bytes, &(pos.x, pos.y, actor.definition))?;
            for &(item, count) in actor.death_loot() {
                let id = data.item_id(item);
                serde_json::to_writer(
                    &mut bytes,
                    &(
                        id,
                        count,
                        data.item_definition(id),
                        data.weapon_stats(item),
                        data.armor_stats(item),
                    ),
                )?;
            }
        }
    }
    if let Some(start) = initial.injury_start {
        serde_json::to_writer(&mut bytes, &(start, data.injury_rules()))?;
    }
    if initial.world.combat_enabled() {
        // Compact item and monster indexes are catalog-local. Tie only the
        // resolved combat rules of entities in the starting world to this run.
        serde_json::to_writer(&mut bytes, "combat")?;
        let mut items = initial
            .world
            .instances()
            .map(|it| (data.item_id(it.kind), it.kind))
            .collect::<std::collections::BTreeMap<_, _>>();
        if !initial.capped_loads().is_empty() {
            serde_json::to_writer(&mut bytes, &("capped loads", initial.capped_loads()))?;
        }
        // Nested starting gear is absent from instances(). Preserve the
        // original holster tag for both guns and pouched magazines.
        for (tag, &(host, child)) in initial
            .starting_holsters()
            .iter()
            .chain(initial.starting_pouches())
            .map(|pair| ("holster", pair))
            .chain(initial.starting_cells().iter().map(|pair| ("device", pair)))
        {
            let item = initial
                .world
                .nested(host)
                .find(|it| it.id == child && it.parent == host)
                .context("missing nested starting item")?;
            let id = data.item_id(item.kind);
            serde_json::to_writer(
                &mut bytes,
                &(
                    tag,
                    host,
                    child,
                    id,
                    data.item_definition(id),
                    data.weapon_stats(item.kind),
                ),
            )?;
            items.insert(id, item.kind);
        }
        // The pairs name only guns, magazines and cells. A packed start also
        // compares every other object that lies inside another one.
        if initial.packed_start() {
            for gear in initial.world.packed_gear() {
                let id = data.item_id(gear.kind);
                serde_json::to_writer(
                    &mut bytes,
                    &(
                        "packed",
                        gear.holder,
                        gear.id,
                        id,
                        gear.amount,
                        data.item_definition(id),
                    ),
                )?;
                items.insert(id, gear.kind);
            }
        }
        for actor in initial.world.monsters() {
            let def = data.monster_definition(actor.kind.id());
            // Valley actors use their BN flags and faction data as well as
            // the melee and resistance fields used by encounters.
            serde_json::to_writer(&mut bytes, &(actor.kind.id(), def, def.map(|d| &d.combat)))?;
            items.extend(
                actor
                    .death_loot()
                    .iter()
                    .map(|&(kind, _)| (data.item_id(kind), kind)),
            );
        }
        if initial.world.ranged_enabled() {
            serde_json::to_writer(&mut bytes, &("ranged", initial.world.weapon_instance()))?;
            if let Some(hash) = initial.world.cover_rules()? {
                serde_json::to_writer(&mut bytes, &("cover", hash))?;
            }
            for (&id, &kind) in &items {
                serde_json::to_writer(
                    &mut bytes,
                    &(
                        id,
                        data.gun_stats(kind),
                        data.ammo_stats(kind),
                        data.magazine_stats(kind),
                        data.explosion_stats(kind),
                        data.thrown_damage(kind),
                        initial.world.weapon_stats(kind),
                    ),
                )?;
            }
        }
        for (id, kind) in items {
            serde_json::to_writer(
                &mut bytes,
                &(
                    id,
                    data.combat_weapon_stats(kind),
                    data.combat_durability(kind),
                    data.combat_armor_stats(kind),
                    data.armor_profile(kind),
                    data.item_definition(id).map(|d| d.conductive),
                ),
            )?;
            if let Some(split) = initial.world.split_armor(kind) {
                serde_json::to_writer(&mut bytes, &("split armor", id, split))?;
            }
        }
    }
    if let Some(hash) = initial.world.trap_rules_hash() {
        serde_json::to_writer(&mut bytes, &("traps", hash, map.initial_traps()))?;
    }
    if let Some(setup) = &initial.compatibility {
        serde_json::to_writer(&mut bytes, &("compatibility", setup.as_ref()))?;
    }
    if let Some(profile) = initial.character() {
        serde_json::to_writer(&mut bytes, &("character", profile))?;
    }
    // The visible starting map alone cannot identify a generated overmap.
    // Keep the original rule stream byte-for-byte for earlier web games.
    let atlas = initial.world.scenario_fingerprint();
    ensure!(
        atlas.is_some() == initial.scenario_world(),
        "scenario world does not match its generation rules"
    );
    if let Some(atlas) = atlas {
        let seed = initial.seed().context("missing scenario world seed")?;
        serde_json::to_writer(
            &mut bytes,
            &(
                if initial.world.scenario_outfits() {
                    "scenario_world_v2"
                } else {
                    "scenario_world_v1"
                },
                seed,
                atlas,
                initial.world.active_zone(),
                initial.world.player(),
            ),
        )?;
    }
    if let Some(sector) = &initial.sector {
        // Include every original sector placement and potential death drop,
        // even if the current survivor has already consumed it or returned home.
        serde_json::to_writer(&mut bytes, &("sector", rules(data, sector, revision)?))?;
    }
    // Worlds without choices keep the sum of the releases before them.
    let options = &data.world_setup().options;
    if !options.is_empty() {
        serde_json::to_writer(&mut bytes, &("world options", options))?;
    }
    Ok(bytes.0)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular save file"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "save file too large");
    Ok(bytes)
}

/// Vehicle installation records a literal BN part id. Letters such as
/// restart and quit are text only inside the bounded /id. input field.
fn vehicle_keys(actions: &str) -> std::borrow::Cow<'_, str> {
    if !actions.contains('$') || !actions.contains('/') {
        return std::borrow::Cow::Borrowed(actions);
    }
    let mut segments = actions.split('$');
    let mut keys = segments.next().unwrap_or_default().to_owned();
    for command in segments {
        keys.push('$');
        if let Some(tail) = crate::controls::install_suffix(command) {
            keys.push_str(tail);
        } else {
            keys.push_str(command);
        }
    }
    std::borrow::Cow::Owned(keys)
}

fn parse(bytes: &[u8]) -> Result<Checkpoint> {
    let FileContents {
        game,
        checksum: stored,
    } = serde_json::from_slice(bytes).context("invalid CRT save file")?;
    let revision = Revision::of(&game.version)?;
    let direct = revision >= Revision::Snapshot;
    ensure!(
        game.format == if direct { FORMAT } else { LEGACY_FORMAT }
            && game.state.is_some() == direct,
        "unsupported save format"
    );
    ensure!(
        direct || bytes.len() as u64 <= LEGACY_MAX_BYTES,
        "legacy save file too large"
    );
    ensure!(stored == checksum_of(&game)?, "save checksum mismatch");
    ensure!(
        game.clock.is_some() == (game.campaign && revision >= Revision::Calendar),
        "invalid campaign calendar"
    );
    ensure!(
        game.mode != Mode::Rest || game.clock.is_some(),
        "invalid wait panel"
    );
    ensure!(
        game.campaign_rules.is_some() == (game.campaign && revision >= Revision::Provisions),
        "invalid campaign rules version"
    );
    ensure!(!game.tutorial || game.campaign, "invalid tutorial setting");
    if !game.world.is_default() {
        ensure!(
            game.campaign
                && !game.tutorial
                && game.world.mods.is_empty()
                && game.world.clone().checked()? == game.world,
            "invalid world setup"
        );
    }
    ensure!(
        game.course.is_none() || game.tutorial,
        "progress of a tutorial in another game"
    );
    ensure!(
        !game.wandering_hordes
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Hordes),
        "invalid wandering horde setting"
    );
    ensure!(
        !game.random_npcs
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Community),
        "invalid random survivor setting"
    );
    let campaign_mapgen = game.campaign
        && crt_core::overmap::Frontier::supports_frontier_spawns(
            game.campaign_rules.and_then(|r| r.wave()),
        );
    ensure!(
        !game.frontier_spawns || campaign_mapgen,
        "invalid frontier spawns setting"
    );
    if let Some(rules) = game.campaign_rules {
        ensure!(
            Revision::introducing(rules) <= revision,
            "campaign rules are newer than the save"
        );
    }
    let has_character = game
        .campaign_rules
        .is_some_and(|r| r >= crate::mission::CampaignRules::Character);
    if let Some(setup) = &game.compatibility {
        ensure!(
            revision >= Revision::Compatibility
                && game
                    .campaign_rules
                    .map_or(true, |r| r >= crate::mission::CampaignRules::Compatibility),
            "compatibility settings are newer than the save"
        );
        setup.validate()?;
        if let Some(save) = &setup.imported {
            ensure!(
                has_character
                    && game.character.is_none()
                    && game.world.is_default()
                    && game.ranged_kit.is_none()
                    && !game.water_kit
                    && !game.armor_kit
                    && game.injury_start.and_then(|start| start.wound).is_none()
                    && game
                        .clock
                        .is_some_and(|c| c.day == Some(save.profile().start_day)
                            && c.hour == Some(save.calendar().at(0).hour)
                            && c.season_days.is_none()),
                "invalid imported campaign"
            );
        }
    }
    ensure!(
        game.character.is_none() || has_character,
        "invalid character setup"
    );
    ensure!(
        !game.scenario_outfits || game.scenario_world,
        "invalid scenario outfit setting"
    );
    ensure!(
        !game.shared_layers || game.campaign,
        "invalid clothing rule"
    );
    // Native scenarios use their own spawn tables. An imported survivor
    // cannot have character options, even when it shares native travel.
    ensure!(
        !game.scenario_world
            || (campaign_mapgen
                && !game.frontier_spawns
                && !game.wandering_hordes
                && !game.random_npcs
                && !game.guide
                && game.character.as_ref().is_some_and(|c| c.map_start)
                && game.site.is_none()
                && game.quest_giver.is_none()
                && game.starting_floor.is_none()
                && game.shelter_item.is_none()
                && !game.water_kit
                && !game.armor_kit),
        "invalid scenario world setting"
    );
    ensure!(
        if game.mode == Mode::Character {
            has_character && game.character_page < 3
        } else {
            game.character_page == 0 && game.character_offset == 0
        },
        "invalid character panel"
    );
    ensure!(
        !game.sleeping
            || game.mode == Mode::Rest
                && game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Provisions),
        "invalid sleep panel"
    );
    if game.campaign {
        ensure!(
            revision >= Revision::Campaign
                && game.survival
                && game.ranged
                && game.seed.is_some()
                && game.encounter.is_none()
                && game.sector.is_none()
                && game.legacy_pickup.is_none()
                && game.guide == (game.guide_exit.is_some() || game.guide_stair.is_some())
                && (game.guide_stair.is_none()
                    || (game.guide_exit.is_none()
                        && game
                            .campaign_rules
                            .is_some_and(|r| r >= crate::mission::CampaignRules::StairGuide)))
                && game
                    .guide_exit
                    .map_or(true, |dir| crate::mission::SIDES.contains(&dir)),
            "invalid saved campaign"
        );
    } else {
        ensure!(
            game.guide_exit.is_none() && game.guide_stair.is_none(),
            "exit guide outside a campaign"
        );
    }
    if let Some(id) = &game.sector {
        ensure!(
            revision >= Revision::Sectors
                && game.survival
                && game.seed.is_some()
                && game.encounter.is_none()
                && !id.is_empty()
                && id != "valley"
                && !id.chars().any(char::is_control)
                && game.legacy_pickup.is_none(),
            "invalid saved sector"
        );
    }
    if let Some(id) = &game.encounter {
        ensure!(
            revision >= Revision::Encounters
                && game.survival
                && game.seed.is_some()
                && !id.is_empty()
                && !id.chars().any(char::is_control)
                && !game.guide
                && game.mode != Mode::Overmap
                && game.shelter_item.is_none()
                && !game.armor_kit
                && !game.water_kit
                && game.legacy_pickup.is_none(),
            "invalid encounter save"
        );
    }
    if game.seed.is_none() {
        ensure!(
            !game.survival && !game.guide && game.mode != Mode::Overmap,
            "invalid relay save"
        );
    }
    ensure!(
        game.survival == game.survivor.is_some(),
        "invalid saved survivor"
    );
    ensure!(
        game.survival || game.shelter_item.is_none(),
        "invalid saved shelter item"
    );
    ensure!(
        !game.water_kit
            || (game.survival && game.shelter_item.is_none() && revision >= Revision::Liquids),
        "invalid saved water kit"
    );
    ensure!(
        !game.armor_kit
            || (game.survival
                && !game.water_kit
                && game.shelter_item.is_none()
                && revision >= Revision::HandArmor),
        "invalid saved armor kit"
    );
    ensure!(
        game.weapon_wear.is_some() == (game.survival && revision >= Revision::Wear),
        "invalid saved weapon wear mode"
    );
    ensure!(
        game.menu.power.is_none() || (game.survival && revision >= Revision::Batteries),
        "invalid saved battery selection"
    );
    ensure!(
        game.injury_start.is_none()
            || (revision >= Revision::Injuries
                && game.survival
                && game.seed.is_some()
                && game.legacy_pickup.is_none()
                && game.weapon_wear != Some(WeaponWear::Legacy)),
        "invalid saved injury rules"
    );
    ensure!(
        game.mode != Mode::Treat || game.injury_start.is_some(),
        "invalid treatment mode"
    );
    ensure!(
        !game.combat || (revision >= Revision::Combat && game.injury_start.is_some()),
        "invalid saved combat rules"
    );
    ensure!(
        !game.ranged || (revision >= Revision::Ranged && game.combat),
        "invalid saved ranged rules"
    );
    ensure!(
        game.ranged_kit.as_ref().map_or(true, |id| game.ranged
            && !id.is_empty()
            && !id.chars().any(char::is_control)),
        "invalid saved ranged kit"
    );
    ensure!(
        (game.mode == Mode::Aim) == game.aim.is_some() && (game.aim.is_none() || game.ranged),
        "invalid saved aiming mode"
    );
    ensure!(
        if game.mode == Mode::Combat {
            game.combat
        } else {
            game.combat_page == 0
        },
        "invalid combat log"
    );
    ensure!(
        game.survival || game.mode != Mode::Reach,
        "invalid reach mode"
    );
    ensure!(
        game.survival || game.pickup != PickupMode::Dangerous,
        "invalid pickup mode"
    );
    ensure!(
        game.crafting.is_some() == (game.mode == Mode::Crafting)
            && (game.crafting.is_none()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Crafting)),
        "invalid crafting menu"
    );
    ensure!(
        game.homestead.is_some() == (game.mode == Mode::Homestead)
            && (game.homestead.is_none()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Settlement)),
        "invalid homestead menu"
    );
    ensure!(
        !game.powers.smart_purifier
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Purification),
        "invalid smart purifier rules"
    );
    ensure!(
        game.powers.active_mutations.is_empty()
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::ActiveMutations),
        "invalid starting mutation rules"
    );
    ensure!(
        !game.powers.mutation_kit
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Mutagenics),
        "invalid mutation kit rules"
    );
    ensure!(
        !game.powers.surgery_kit
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Surgery),
        "invalid surgery kit rules"
    );
    ensure!(
        !game.powers.implants
            || game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Implants),
        "invalid advanced implant rules"
    );
    ensure!(
        if game.powers.mod_magic {
            !game.powers.spell_effects
                || (game.powers.arcana
                    && game
                        .campaign_rules
                        .is_some_and(|r| r >= crate::mission::CampaignRules::SpellEffects))
        } else {
            game.powers.spell_effects
                == (game.powers.magical_nights
                    && game
                        .campaign_rules
                        .is_some_and(|r| r >= crate::mission::CampaignRules::SpellEffects))
        },
        "invalid extended spell rules"
    );
    ensure!(
        if game.powers.mod_magic {
            !game.powers.arcana
                || (game.powers.spell_progression
                    && game
                        .campaign_rules
                        .is_some_and(|r| r >= crate::mission::CampaignRules::Arcana))
        } else {
            game.powers.arcana
                == (game.powers.magical_nights
                    && game
                        .campaign_rules
                        .is_some_and(|r| r >= crate::mission::CampaignRules::Arcana))
        },
        "invalid arcana rules"
    );
    ensure!(
        if game.powers.mod_magic {
            !game.powers.spell_progression
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Spellcraft)
        } else {
            game.powers.spell_progression
                == (game.powers.magical_nights
                    && game
                        .campaign_rules
                        .is_some_and(|r| r >= crate::mission::CampaignRules::Spellcraft))
        },
        "invalid spell progression rules"
    );
    ensure!(
        game.powers_menu.is_some() == (game.mode == Mode::Powers)
            && (game.powers_menu.is_none() && game.powers.is_empty()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Powers)),
        "invalid powers configuration or menu"
    );
    ensure!(
        game.tactics.is_some() == (game.mode == Mode::Tactics)
            && (game.tactics.is_none()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Tactics)),
        "invalid tactics menu"
    );
    ensure!(
        game.mobility.is_some() == (game.mode == Mode::Mobility)
            && (game.mobility.is_none()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Mobility)),
        "invalid mobility menu"
    );
    ensure!(
        (game.mode != Mode::Weather && game.hazard.is_none())
            || (game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Environment)
                && game.hazard.map_or(true, |(_, n)| (1..=3).contains(&n))),
        "invalid saved weather or starting hazard"
    );
    ensure!(
        game.site.as_ref().map_or(true, |name| !name.is_empty()
            && !name.chars().any(char::is_control)
            && game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Levels)),
        "invalid saved site"
    );
    ensure!(
        game.quest_giver.as_ref().map_or(true, |id| !id.is_empty()
            && !id.chars().any(char::is_control)
            && game
                .campaign_rules
                .is_some_and(|r| r >= crate::mission::CampaignRules::Missions)),
        "invalid saved quest giver"
    );
    ensure!(
        game.quest_id.as_ref().map_or(true, |id| game
            .campaign_rules
            .is_some_and(|r| r >= crate::mission::CampaignRules::Objectives)
            && (game.quest_giver.is_some()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::MissionSites)
                    && crt_core::community::ScenarioMission::supports(id)
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Necropolis)
                    && crt_core::community::MissionDefinition::vault_resident(id).is_some())
            && game.site.is_none()
            && !id.is_empty()
            && !id.chars().any(char::is_control)),
        "invalid saved field assignment"
    );
    ensure!(
        game.community.is_some() == (game.mode == Mode::Community)
            && (game.community.is_none()
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Community)),
        "invalid community menu"
    );
    let vehicles = game
        .campaign_rules
        .is_some_and(|r| r >= crate::mission::CampaignRules::Vehicles);
    ensure!(
        game.vehicle.is_some() == (game.mode == Mode::Vehicle)
            && (game.vehicle.is_none() || vehicles),
        "invalid vehicle menu"
    );
    ensure!(
        game.menu.valid(game.mode)
            && (!game.menu.deploying
                || game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::NativeRobotItems)),
        "invalid saved item menu"
    );
    // Lists, their records and the reports they leave came with this release.
    let lists = revision >= Revision::of("0.208.0")?;
    ensure!(
        game.panel.is_some() == (game.mode == Mode::Panel)
            && game
                .panel
                .as_ref()
                .map_or(true, |menu| lists && menu.valid()),
        "invalid saved list"
    );
    ensure!(
        game.state
            .as_ref()
            .map_or(true, |state| state.messages().all(|m| lists && m.valid())),
        "invalid saved report"
    );
    let plain = if lists {
        without_records(&game.actions).context("invalid saved choice in a list")?
    } else {
        std::borrow::Cow::Borrowed(game.actions.as_str())
    };
    // In particular, reject restart commands before replaying any untrusted input.
    let keys = if vehicles {
        vehicle_keys(&plain)
    } else {
        std::borrow::Cow::Borrowed(plain.as_ref())
    };
    ensure!(
        keys.chars()
            .all(|key| "0123456789wasdhjklyubnoc.,;*".contains(key)
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Radiation)
                    && key == '#')
                || (vehicles && matches!(key, '$' | 'e'))
                // Up and down at the controls of an aircraft.
                || (matches!(key, '<' | '>')
                    && game.campaign_rules.is_some_and(|r| {
                        matches!(
                            crt_core::Wave::try_from(crt_core::gates::V_FLIGHT),
                            Ok(flight) if r >= crate::mission::CampaignRules::Wave(flight)
                        )
                    }))
                || (game.powers.smart_purifier && key == 'p')
                // Implant settings preserve case. Lowercase s and a still
                // select powers pages outside the start threshold prompt.
                || (game.campaign_rules.is_some_and(|r| r >= crate::mission::CampaignRules::Powers)
                    && matches!(key, 'S' | 'H' | 'A'))
                // The buyer of a supply drop can be persuaded.
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::SupplyDrop)
                    && key == 'p')
                // The character screen records scenario training toggles
                // and skill purchases offered by approved scripts.
                || (key == '%'
                    && ((game.scenario_world && game.character.is_some())
                        || game
                            .compatibility
                            .as_ref()
                            .is_some_and(|setup| !setup.approved_scripts().is_empty())))
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Crafting)
                    && matches!(key, '>' | 'x' | 'b' | 'm' | 'z'))
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Settlement)
                    && "|vibtshmx".contains(key))
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Community)
                    && key == '"')
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Levels)
                    && key == 'g')
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Mobility)
                    && key == '_')
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::NativePetTraining)
                    && key == '+')
                || (game.clock.is_some() && key == '~')
                || (game
                    .campaign_rules
                    .is_some_and(|r| r >= crate::mission::CampaignRules::Senses)
                    && matches!(key, '^' | '&'))
                || (game.sector.is_some() && matches!(key, '>' | '<'))
                || (game.ranged && matches!(key, '@' | ':' | '+' | '-'))
                || (game.survival
                    && (matches!(key, 'f' | '/' | '!' | '=')
                        || gear_for_key(key).is_some()
                        || (revision >= Revision::HandArmor && matches!(key, '[' | ']'))))),
        "invalid saved action"
    );
    Ok(game)
}

/// Decide which data to load from the verified file. A valley save may use
/// a partial catalog without any mapgen groups.
impl Checkpoint {
    /// A game of the tutorial that this one replaced. It cannot go on.
    pub(crate) fn first_tutorial(&self) -> bool {
        self.tutorial && self.course.is_none()
    }
}

pub fn load(path: &Path) -> Result<Checkpoint> {
    slot::load(path)
}

/// When storage was full, neither gloves nor a shield could be picked up.
/// Trying on the shield can now also fail because the weapon needs both hands.
fn was_unwearable(session: &Session, id: u64) -> bool {
    let world = &session.mission.world;
    world.shield_instance().is_none()
        && world.gloves_instance().is_none()
        && matches!(
            world.pickup_preview(id),
            Outcome::Worn(Item::Dynamic(_)) | Outcome::HandsBusy
        )
}

/// Old manual sessions could end with a failed attempt to pick up gloves or
/// a shield without room in the jacket. Only the last failed command survives
/// in the log. Retain its feedback separately until the next action so a
/// second reload cannot turn it into a successful pickup or revive an old hit.
fn replay_actions(session: &mut Session, saved: &Checkpoint, revision: Revision) -> Result<()> {
    let actions = saved.actions.as_str();
    let pickup = actions.rsplit_once(',').and_then(|(before, tail)| {
        let id = tail.strip_suffix('.')?.parse::<u64>().ok()?;
        Some((before, id))
    });
    let mut failed = saved.legacy_pickup;
    let mut expected = actions;
    let mut start = 0;
    if let Some((before, id)) = pickup.filter(|_| {
        revision < Revision::HandArmor && saved.pickup != PickupMode::Automatic && saved.survival
    }) {
        session.replay(before)?;
        start = before.len();
        if was_unwearable(session, id) {
            failed = Some(id);
            expected = before;
        }
    }
    session.replay(&expected[start..])?;
    ensure!(session.commands() == expected, "inconsistent saved actions");
    if let Some(id) = failed {
        ensure!(
            (saved.legacy_pickup.is_none() || revision >= Revision::HandArmor)
                && !saved.armor_kit
                && !session.mission.phase.finished()
                && was_unwearable(session, id),
            "invalid legacy pickup"
        );
        session.mission.world.clear_action_feedback();
        session.mission.last = Some((Outcome::NoStorage, 0));
        session.legacy_pickup = Some(id);
    }
    Ok(())
}

#[cfg(test)]
pub fn decode<'a>(bytes: &[u8], data: &'a Catalog) -> Result<Session<'a>> {
    restore(parse(bytes)?, data, None)
}

pub(crate) fn decode_with_maps<'a>(
    bytes: &[u8],
    data: &'a Catalog,
    maps: &'a MapLibrary,
) -> Result<Session<'a>> {
    restore_authorized(parse(bytes)?, data, Some(maps), &[])
}

#[cfg(test)]
pub fn restore<'a>(
    saved: Checkpoint,
    data: &'a Catalog,
    maps: Option<&'a MapLibrary>,
) -> Result<Session<'a>> {
    restore_authorized(saved, data, maps, &[])
}

pub fn restore_authorized<'a>(
    mut saved: Checkpoint,
    data: &'a Catalog,
    maps: Option<&'a MapLibrary>,
    approved: &[String],
) -> Result<Session<'a>> {
    let revision = Revision::of(&saved.version)?;
    if saved.world != *data.world_setup() {
        return Err(crate::compat::Notice::new(
            "다른 설정으로 만든 월드의 저장 파일입니다. 타이틀 화면이나 --load로 여세요",
            "the save belongs to a world with other options. Open it from the title screen or with --load",
        )
        .into());
    }
    let chapter = saved.course.as_ref().map(|course| {
        let chapter = crate::mission::tutorial::Chapter::find(&course.chapter);
        chapter.context("unknown chapter of the tutorial")
    });
    let chapter = chapter.transpose()?;
    ensure!(
        saved.tutorial == chapter.is_some(),
        "this save is from the tutorial before the current one"
    );
    // The candidate may replace the current map scripts long before its
    // saved maps, rule fingerprint and UI state have passed validation.
    #[cfg(feature = "lua")]
    let mapgen = maps.map(MapLibrary::begin_mapgen_restore);
    let start = Start {
        bn_import: saved
            .compatibility
            .as_ref()
            .and_then(|setup| setup.imported.as_ref()),
        seed: saved.seed,
        campaign: saved.campaign,
        loose_guns: saved.starting_holsters.is_empty(),
        loose_magazines: saved.starting_pouches.is_empty(),
        loose_cells: saved.starting_cells.is_empty(),
        reject_overfilled_guns: saved.capped_loads.is_empty(),
        tutorial: chapter,
        wandering_hordes: saved.wandering_hordes,
        random_npcs: saved.random_npcs,
        frontier_spawns: Some(saved.frontier_spawns),
        scenario_world: saved.scenario_world,
        powers: saved.powers,
        character: saved.character.as_ref(),
        unpacked: !saved.packed_start,
        campaign_rules: saved
            .campaign_rules
            .unwrap_or(crate::mission::CampaignRules::Original),
        hazard: saved.hazard,
        site: saved.site.as_deref(),
        quest_giver: saved.quest_giver.as_deref(),
        quest_id: saved.quest_id.as_deref(),
        clock: saved.clock.unwrap_or_default(),
        encounter: saved.encounter.as_deref(),
        sector: saved.sector.as_deref(),
        survivor: saved.survivor,
        shelter_item: saved.shelter_item.as_deref(),
        pickup: saved.pickup,
        kit: if saved.water_kit {
            ShelterKit::Water
        } else if saved.armor_kit {
            ShelterKit::Armor
        } else {
            ShelterKit::Standard
        },
        // Pre-wear missions retain their original timing and combat rolls.
        weapon_wear: saved.weapon_wear.unwrap_or(WeaponWear::Legacy),
        injury_start: saved.injury_start,
        combat: saved.combat,
        ranged: saved.ranged,
        ranged_kit: saved.ranged_kit.as_deref(),
        single_layers: !saved.shared_layers,
    };
    // The start as the game goes on from it, and the surface of one that
    // begins away from it.
    let build = |start: Start<'_>| -> Result<(Mission<'a>, Option<Mission<'a>>)> {
        let mut mission = start.prepare_scenario(
            data,
            maps,
            if saved.scenario_world && !saved.scenario_outfits {
                StartVersion::LooseNpcOutfits
            } else if !saved.scenario_world && saved.starting_floor.is_none() {
                StartVersion::LegacyValley
            } else {
                StartVersion::Current
            },
        )?;
        ensure!(
            StartingFloor::of(&mission) == saved.starting_floor,
            "changed scenario building or stairs"
        );
        crate::compat::restore_with_maps(
            &mut mission,
            data,
            saved.compatibility.clone(),
            approved,
            maps,
        )?;
        if saved.limit_pickup_capacity {
            mission.world.set_pickup_limit_capacity(true)?;
        }
        let mut surface = mission
            .campaign
            .as_ref()
            .is_some_and(|c| c.starts_away())
            .then(|| mission.clone());
        mission.activate_start()?;
        // The game itself goes on by the current rule.
        for start in surface.iter_mut().chain([&mut mission]) {
            start.world.set_single_layers(false);
        }
        Ok((mission, surface))
    };
    let (mut mission, mut surface) = build(start)?;
    let mut found = rules(data, &mission, revision)?;
    if found != saved.rules && saved.campaign && start.single_layers {
        // For a few days new games had shared layers and did not say so.
        #[cfg(feature = "lua")]
        if let Some(maps) = maps {
            maps.take_mapgen_notices();
        }
        (mission, surface) = build(Start {
            single_layers: false,
            ..start
        })?;
        found = rules(data, &mission, revision)?;
    }
    if let Some(state) = &saved.state {
        ensure!(
            mission.world.wave() == state.world_wave(),
            "changed wave rules"
        );
    }
    ensure!(
        found == saved.rules,
        "save data mismatch. Use the original BN data directory"
    );
    ensure!(
        mission.packed_start() == saved.packed_start,
        "save data mismatch for the starting outfit"
    );
    let mut session = Session::new(mission);
    session.course = saved.course.take();
    ensure!(
        session.initial.starting_holsters() == saved.starting_holsters,
        "changed starting holsters"
    );
    ensure!(
        session.initial.starting_pouches() == saved.starting_pouches,
        "changed starting pouches"
    );
    ensure!(
        session.initial.starting_cells() == saved.starting_cells,
        "changed starting cells"
    );
    ensure!(
        session.initial.capped_loads() == saved.capped_loads,
        "changed capped loads"
    );
    if let Some(state) = &saved.state {
        if let Some(base) = surface {
            session.mission = base;
        }
        state.restore(&mut session, &saved, data)?;
        #[cfg(feature = "lua")]
        if let Some(maps) = maps {
            for line in maps.take_mapgen_notices() {
                session.mission.world.add_lua_notice(line);
            }
        }
    } else {
        replay_actions(&mut session, &saved, revision)?;
    }
    session.note_watch = crate::map_notes::auto::NoteWatch::new(&session.mission);
    ensure!(
        !matches!(saved.mode, Mode::Treat | Mode::Rest) || !session.mission.phase.finished(),
        "cannot treat after the mission has ended"
    );
    ensure!(
        saved.mode != Mode::Reach || !session.mission.phase.finished(),
        "cannot aim after the mission has ended"
    );
    ensure!(
        saved.menu.power.is_none() || session.battery_controls_enabled(),
        "cannot change battery charge after the mission has ended"
    );
    if let Some(drop) = &mut saved.menu.drop {
        drop.restore_marks(&session.mission.world)?;
    }
    ensure!(
        (!(saved.menu.deploying || saved.menu.confirm_meal) || !session.mission.phase.finished())
            && (saved.menu.pickup.is_none()
                || session.mission.asks_at_pickup() && !session.mission.phase.finished())
            && saved.menu.valid_source(&session.mission.world, saved.mode),
        "invalid saved item selection"
    );
    ensure!(
        saved.combat_page < session.combat_pages(),
        "invalid combat log page"
    );
    ensure!(
        saved
            .aim
            .map_or(true, |cursor| !session.mission.phase.finished()
                && cursor.valid(&session.mission.world)),
        "invalid saved aim"
    );
    session.aim = saved.aim;
    session.combat_page = saved.combat_page;
    ensure!(
        saved.character_offset <= session.character_last_offset(saved.character_page),
        "invalid character scroll position"
    );
    session.character_page = saved.character_page;
    session.character_offset = saved.character_offset;
    if let Some(menu) = saved.crafting {
        ensure!(
            menu.valid_for(&session, saved.mode),
            "invalid recipe selection"
        );
        session.crafting = menu;
    }
    if let Some(menu) = saved.vehicle {
        ensure!(
            menu.valid(&session.mission, saved.mode),
            "invalid vehicle selection"
        );
        session.vehicle = menu;
    }
    if let Some(menu) = saved.community {
        session.community = menu.restore(&session.mission, saved.mode)?;
    }
    if let Some(menu) = saved.homestead {
        ensure!(
            menu.valid_for(&session, saved.mode),
            "invalid homestead selection"
        );
        session.homestead = menu;
    }
    if let Some(menu) = saved.mobility {
        ensure!(
            menu.valid(&session.mission, saved.mode),
            "invalid movement direction"
        );
        session.mobility = menu;
    }
    if let Some(menu) = saved.powers_menu {
        ensure!(
            menu.valid(&session.mission, saved.mode),
            "invalid powers selection"
        );
        session.powers = menu;
    }
    if let Some(menu) = saved.tactics {
        ensure!(
            menu.valid(&session.mission, saved.mode),
            "invalid tactics selection"
        );
        session.tactics = menu;
    }
    let list = saved.panel;
    session.mode = saved.mode;
    session.menu = saved.menu;
    session.guide = saved.guide;
    ensure!(
        saved
            .guide_exit
            .map_or(true, |dir| session.mission.region_exit(dir).is_some()),
        "no such exit in this area"
    );
    session.guide_exit = saved.guide_exit;
    ensure!(
        saved.guide_stair.map_or(true, |at| session.known_stair(at)),
        "unknown stairs on this floor"
    );
    session.guide_stair = saved.guide_stair;
    session.sleeping = saved.sleeping;
    ensure!(
        !saved.alarm_menu
            || session.mode == Mode::Rest
                && crate::controls::alarm::offered(&session.mission.world),
        "invalid alarm menu"
    );
    session.alarm_menu = saved.alarm_menu;
    ensure!(
        !saved.treat_disinfect
            || (session.mode == Mode::Treat && session.mission.world.disinfectant_count() > 0),
        "invalid saved disinfection mode"
    );
    session.treat_disinfect = saved.treat_disinfect;
    if let Some(menu) = list {
        session.restore_panel(menu)?;
    }
    session.resume_sleep_question()?;
    // Older scenario saves can retain a closed peek in the last action.
    session.finish_inactive_peek();
    #[cfg(feature = "lua")]
    if let Some(mapgen) = mapgen {
        mapgen.commit();
    }
    Ok(session)
}

pub fn encode(data: &Catalog, session: &Session) -> Result<Vec<u8>> {
    let (commands, committed) = session.recent_commands();
    let initial_rules = if let Some(&cached) = session.initial_rules.get() {
        cached
    } else {
        let computed = rules(data, &session.initial, Revision::of(VERSION)?)?;
        let _ = session.initial_rules.set(computed);
        computed
    };
    let default_powers = crate::mission::PowerOptions::default();
    let state = state::MissionState::capture(session, committed)?;
    let game = CheckpointRef {
        format: FORMAT,
        version: VERSION,
        seed: session.initial.seed(),
        campaign: session.initial.campaign.is_some(),
        tutorial: session.initial.tutorial().is_some(),
        course: session.course.as_ref(),
        campaign_rules: session.initial.campaign.as_ref().map(|c| c.rules),
        wandering_hordes: session.initial.world.hordes_enabled(),
        random_npcs: session.initial.world.random_npcs_chosen(),
        world: data.world_setup(),
        frontier_spawns: session
            .initial
            .campaign
            .as_ref()
            .is_some_and(|c| c.frontier_spawns),
        scenario_world: session.initial.scenario_world(),
        scenario_outfits: session.initial.world.scenario_outfits(),
        shared_layers: session
            .initial
            .campaign
            .as_ref()
            .is_some_and(|c| !c.single_layers)
            && session.initial.world.layer_penalties_enabled(),
        sleeping: session.sleeping,
        alarm_menu: session.alarm_menu,
        treat_disinfect: session.treat_disinfect,
        character: session
            .initial
            .campaign
            .as_ref()
            .and_then(|c| c.options.as_ref()),
        packed_start: session.initial.packed_start(),
        character_page: session.character_page,
        character_offset: session.character_offset,
        crafting: (session.mode == Mode::Crafting).then_some(&session.crafting),
        homestead: (session.mode == Mode::Homestead).then_some(&session.homestead),
        community: (session.mode == Mode::Community).then_some(&session.community),
        mobility: (session.mode == Mode::Mobility).then_some(&session.mobility),
        vehicle: (session.mode == Mode::Vehicle).then_some(&session.vehicle),
        tactics: (session.mode == Mode::Tactics).then_some(session.tactics),
        powers_menu: (session.mode == Mode::Powers).then_some(session.powers),
        panel: session.panel(),
        powers: session
            .initial
            .campaign
            .as_ref()
            .map_or(&default_powers, |c| &c.powers),
        hazard: session.initial.campaign.as_ref().and_then(|c| c.hazard),
        quest_id: session
            .initial
            .campaign
            .as_ref()
            .and_then(|c| c.quest_id.as_deref()),
        quest_giver: session
            .initial
            .campaign
            .as_ref()
            .and_then(|c| c.quest_giver.as_deref()),
        starting_floor: StartingFloor::of(&session.initial),
        starting_holsters: session.initial.starting_holsters(),
        starting_pouches: session.initial.starting_pouches(),
        starting_cells: session.initial.starting_cells(),
        capped_loads: session.initial.capped_loads(),
        site: session
            .initial
            .campaign
            .as_ref()
            .filter(|c| c.start_site.is_none())
            .and_then(|c| c.building.as_ref())
            .map(|b| b.id.as_str()),
        clock: session.initial.campaign.as_ref().map(|c| c.clock_start),
        guide_exit: session.guide_exit,
        guide_stair: session.guide_stair,
        encounter: session.initial.encounter.as_ref().map(|e| e.id.as_str()),
        sector: session.initial.sector_id(),
        survival: session.initial.survival,
        survivor: session.initial.world.survivor(),
        shelter_item: session
            .initial
            .valley
            .as_ref()
            .and_then(|v| v.shelter_item)
            .map(|item| data.item_id(item)),
        pickup: PickupMode::of(&session.initial.world),
        limit_pickup_capacity: session.initial.world.pickup_limit_capacity(),
        water_kit: session.initial.has_water_kit(),
        armor_kit: session.initial.has_armor_kit(),
        weapon_wear: session
            .initial
            .survival
            .then(|| session.initial.world.weapon_wear()),
        injury_start: session.initial.injury_start,
        combat: session.initial.world.combat_enabled(),
        combat_page: session.combat_page,
        ranged: session.initial.world.ranged_enabled(),
        ranged_kit: if let Some(campaign) = &session.initial.campaign {
            campaign.ranged_kit.as_deref()
        } else {
            session
                .initial
                .world
                .wielded_ranged()
                .map(|gun| data.item_id(gun.weapon))
        },
        aim: session.aim,
        actions: commands,
        legacy_pickup: session.legacy_pickup,
        menu: &session.menu,
        mode: session.mode,
        guide: session.guide,
        rules: initial_rules,
        state: Some(&state),
        compatibility: session.initial.compatibility.as_deref(),
    };
    encode_envelope(&game, PRETTY_BYTES, MAX_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the form of the file and its bound. Why: released saves are
    /// pretty and must stay so; a large world has to fit and no text may grow
    /// past its limit. How: small limits around one value.
    #[test]
    fn a_save_is_pretty_while_it_fits_and_compact_above() {
        let value = serde_json::json!({"a":[1, 2, 3]});
        let pretty = serde_json::to_vec_pretty(&value).unwrap();
        let compact = serde_json::to_vec(&value).unwrap();
        let (long, short) = (pretty.len() as u64, compact.len() as u64);
        assert_eq!(file_text(&value, long, long).unwrap(), pretty);
        assert_eq!(file_text(&value, long - 1, long).unwrap(), compact);
        assert_eq!(file_text(&value, 0, short).unwrap(), compact);
        let error = file_text(&value, 0, short - 1).unwrap_err();
        assert_eq!(error.to_string(), "save file too large");
        let mut out = Bounded {
            bytes: Vec::new(),
            max: 4,
            full: false,
        };
        assert!(serde_json::to_writer(&mut out, &value).is_err());
        assert!(out.full && out.bytes.len() <= 4);
    }

    /// What: the sum taken while writing. Why: stored checksums of earlier
    /// releases must still match. How: compare with the sum of the whole text.
    #[test]
    fn the_running_checksum_equals_the_sum_of_the_text() {
        let value = serde_json::json!({"world":["붕대", 131_070, {"x":null}]});
        let text = serde_json::to_vec(&value).unwrap();
        assert_eq!(checksum_of(&value).unwrap(), checksum(&text));
    }

    /// A late rejection must leave the current game's Lua maps usable.
    /// Attach a real override for BN's slime pit, reject a changed rules
    /// fingerprint, then load the valid unscripted checkpoint.
    #[cfg(feature = "lua")]
    #[test]
    fn failed_slot_restore_preserves_lua_mapgen() {
        let (data, maps) = crate::client::tests::checkout();
        let _room = maps.isolated_scripts();
        let session = crate::client::tests::campaign(CampaignRules::default(), None);
        let bytes = encode(data, &session).unwrap();
        assert!(!maps.has_map(data, "slimepit"));

        let dir =
            std::env::temp_dir().join(format!("crt-checkpoint-mapgen-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("base")).unwrap();
        fs::create_dir(dir.join("test")).unwrap();
        fs::write(
            dir.join("base/modinfo.json"),
            r#"[
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}
            ]"#,
        )
        .unwrap();
        fs::write(
            dir.join("test/modinfo.json"),
            r#"[{"type":"MOD_INFO","id":"test","name":"test","dependencies":["base"],"lua_api_version":2}]"#,
        )
        .unwrap();
        fs::write(
            dir.join("test/main.lua"),
            r#"game.mapgen_functions.slimepit = function(_, map) map:draw_fill_background("t_floor") end"#,
        )
        .unwrap();
        let runtime = crt_core::mods::ModIndex::discover(&dir)
            .unwrap()
            .resolve(&["test"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
            .start_lua(&["test"])
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
        assert!(maps.has_map(data, "slimepit"));
        let mut invalid = parse(&bytes).unwrap();
        invalid.rules ^= 1;
        let error = restore_authorized(invalid, data, Some(maps), &[])
            .err()
            .unwrap();
        assert!(error.to_string().contains("save data mismatch"));
        let pit = maps.build(data, "slimepit", 7).unwrap();
        assert_eq!(pit.at(Point { x: 1, y: 1 }).unwrap().terrain.id, "t_floor");
        restore_authorized(parse(&bytes).unwrap(), data, Some(maps), &[]).unwrap();
        assert!(!maps.has_map(data, "slimepit"));
    }

    /// Rebuild each version of the police outfit. Loose items keep their
    /// ids. Reject changed starting pairs even after drawing the gun.
    #[test]
    fn scenario_holsters_restore_the_original_pairs_or_loose_guns() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            profession: "cop".into(),
            location: Some("sloc_shelter".into()),
            map_start: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            unpacked: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps))?);
        let &[(host, gun)] = game.initial.starting_holsters() else {
            anyhow::bail!("expected one police pistol");
        };
        let &[(pouch, first), (other, second)] = game.initial.starting_pouches() else {
            anyhow::bail!("expected two pouched magazines");
        };
        assert_eq!(pouch, other);
        let cells = game.initial.starting_cells().to_vec();
        assert_eq!(cells.len(), 3);
        let loose = Start {
            loose_cells: true,
            ..start
        };
        let loose = Session::new(loose.build(data, Some(maps))?);
        let bytes = encode(data, &loose)?;
        let loaded = decode_with_maps(&bytes, data, maps)?;
        assert!(bytes == encode(data, &loaded)?);
        assert_eq!(loaded.initial.starting_holsters(), [(host, gun)]);
        assert_eq!(
            loaded.initial.starting_pouches(),
            [(pouch, first), (pouch, second)]
        );
        assert!(loaded.initial.starting_cells().is_empty());
        for &(tool, cell) in &cells {
            let world = &loaded.mission.world;
            assert!(world.can_load_tool_cell(tool));
            assert!(world.instance(cell).is_some());
            assert_eq!(world.battery(cell).unwrap().charges, 300);
        }
        let intermediate = Start {
            loose_magazines: true,
            loose_cells: true,
            ..start
        };
        let intermediate = Session::new(intermediate.build(data, Some(maps))?);
        let bytes = encode(data, &intermediate)?;
        let loaded = decode_with_maps(&bytes, data, maps)?;
        assert!(bytes == encode(data, &loaded)?);
        assert_eq!(loaded.initial.starting_holsters(), [(host, gun)]);
        assert!(loaded.initial.starting_pouches().is_empty());
        assert_eq!(loaded.mission.world.nested(pouch).count(), 0);
        for id in [first, second] {
            assert!(loaded.mission.world.instance(id).is_some());
            assert_eq!(loaded.mission.world.magazine_load(id).unwrap().1, 12);
        }
        let old = Start {
            loose_guns: true,
            loose_magazines: true,
            loose_cells: true,
            ..start
        };
        let old = Session::new(old.build(data, Some(maps))?);
        let bytes = encode(data, &old)?;
        let mut loaded = decode_with_maps(&bytes, data, maps)?;
        assert!(bytes == encode(data, &loaded)?);
        assert!(loaded.initial.starting_holsters().is_empty());
        assert!(loaded.initial.starting_pouches().is_empty());
        assert!(loaded.mission.world.quick_draws().is_empty());
        let loose = loaded
            .mission
            .world
            .ranged_weapon(gun)
            .context("missing loose pistol")?;
        assert_eq!(loose.rounds, 12);
        loaded.replay(&format!(";{gun}e"))?;
        assert_eq!(loaded.mission.world.weapon_instance(), Some(gun));

        game.key('*')?;
        let row = crate::view::panels::current(&game, crate::view::Language::En)
            .unwrap()
            .rows[0]
            .id;
        game.pick("fire", row, '.')?;
        let bytes = encode(data, &game)?;
        let loaded = decode_with_maps(&bytes, data, maps)?;
        assert!(bytes == encode(data, &loaded)?);
        assert_eq!(loaded.mission.world.wielded_ranged(), Some(loose));
        assert_eq!(parse(&bytes)?.starting_holsters, [(host, gun)]);
        assert_eq!(
            parse(&bytes)?.starting_pouches,
            [(pouch, first), (pouch, second)]
        );
        assert_eq!(parse(&bytes)?.starting_cells, cells);
        let mut swapped = cells.clone();
        swapped[0].1 = cells[1].1;
        swapped[1].1 = cells[0].1;
        for pairs in [vec![], vec![cells[0]; 3], swapped] {
            let mut invalid = parse(&bytes)?;
            invalid.starting_cells = pairs;
            let error = restore(invalid, data, Some(maps))
                .err()
                .context("changed device cells accepted")?;
            let message = error.to_string();
            assert!(
                message.contains("save data mismatch") || message == "changed starting cells",
                "{message}"
            );
        }
        for pairs in [
            vec![],
            vec![(pouch, first); 2],
            vec![(host, first), (pouch, second)],
        ] {
            let mut invalid = parse(&bytes)?;
            invalid.starting_pouches = pairs;
            let error = restore(invalid, data, Some(maps))
                .err()
                .context("changed pouch pairs accepted")?;
            let message = error.to_string();
            assert!(
                message.contains("save data mismatch") || message == "changed starting pouches",
                "{message}"
            );
        }
        for pairs in [
            vec![],
            vec![(host, gun + 1)],
            vec![(gun, host)],
            vec![(host, gun); 2],
        ] {
            let mut invalid = parse(&bytes)?;
            invalid.starting_holsters = pairs;
            let error = restore(invalid, data, Some(maps))
                .err()
                .context("changed starting pairs accepted")?;
            let message = error.to_string();
            assert!(
                message.contains("save data mismatch") || message == "changed starting holsters",
                "{message}"
            );
        }
        Ok(())
    }

    /// Reopen both Police Sniper starts after drawing the M24. A save from
    /// before the capacity fix must keep its empty gun and both loose packs.
    #[test]
    fn sniper_preserves_the_original_load_across_restore() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            profession: "sniper_police".into(),
            location: Some("sloc_shelter".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        // A packed rifle never asks for more rounds than it holds.
        for (legacy, unpacked) in [(true, true), (false, true), (false, false)] {
            let start = Start {
                campaign: true,
                scenario_world: true,
                reject_overfilled_guns: legacy,
                unpacked,
                seed: Some(42),
                character: Some(&character),
                survivor: Some(Survivor::new(data)),
                combat: true,
                ranged: true,
                injury_start: Some(crate::mission::InjuryStart::default()),
                ..Default::default()
            };
            let mut game = Session::new(start.build(data, Some(maps))?);
            let fresh = encode(data, &game)?;
            game = decode_with_maps(&fresh, data, maps)?;
            assert!(fresh == encode(data, &game)?);
            game.key('*')?;
            let panel = crate::view::panels::current(&game, crate::view::Language::En).unwrap();
            let rifle = panel
                .rows
                .iter()
                .find(|r| r.cells[0].contains("M24"))
                .context("missing M24")?;
            game.pick("fire", rifle.id, '.')?;
            let bytes = encode(data, &game)?;
            let loaded = decode_with_maps(&bytes, data, maps)?;
            assert!(bytes == encode(data, &loaded)?);
            let world = &loaded.mission.world;
            let gun = world.wielded_ranged().context("missing drawn rifle")?;
            assert_eq!(world.item_id(gun.weapon), "M24");
            assert_eq!(gun.rounds, if legacy { 0 } else { 5 });
            let packs = world
                .instances()
                .filter(|it| it.position.is_none() && world.item_id(it.kind) == "308")
                .map(|it| world.loose_rounds(it.id).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(packs, vec![20; if legacy { 2 } else { 1 }]);
            let id = world.weapon_instance().unwrap();
            let mut invalid = parse(&bytes)?;
            let uncapped = legacy || !unpacked;
            if uncapped {
                assert!(invalid.capped_loads.is_empty());
                invalid.capped_loads.push((id, 5));
            } else {
                assert_eq!(invalid.capped_loads, [(id, 5)]);
                invalid.capped_loads[0].1 = 4;
            }
            let error = restore(invalid, data, Some(maps))
                .err()
                .context("changed load accepted")?;
            assert!(error.to_string().contains(if legacy {
                "save data mismatch"
            } else {
                "changed capped loads"
            }));
        }
        Ok(())
    }

    /// The same release wrote valley-only saves before scenario buildings.
    /// Regenerate both versions and reject a changed flight of stairs.
    #[test]
    fn scenario_column_is_regenerated_and_old_valleys_stay_valleys() {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            location: Some("sloc_apartments_rooftop".into()),
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut old = start
            .prepare_scenario(data, Some(maps), StartVersion::LegacyValley)
            .unwrap();
        old.activate_start().unwrap();
        let bytes = encode(data, &Session::new(old)).unwrap();
        let saved = parse(&bytes).unwrap();
        assert!(saved.starting_floor.is_none());
        let legacy = restore(saved, data, Some(maps)).unwrap();
        assert_eq!(legacy.mission.world.active_zone(), "valley");
        assert_eq!(encode(data, &legacy).unwrap(), bytes);

        let new = Session::new(start.build(data, Some(maps)).unwrap());
        let bytes = encode(data, &new).unwrap();
        let mut saved = parse(&bytes).unwrap();
        let floor = saved.starting_floor.as_mut().unwrap();
        assert_eq!(floor.z, 1);
        floor.stairs[0].1.x += 1;
        let error = restore(saved, data, Some(maps)).err().unwrap();
        assert!(error
            .to_string()
            .contains("changed scenario building or stairs"));
    }

    /// Earlier web survivors also used map_start. Resume the same character
    /// and seed in both worlds, then re-sign edits that switch their generator
    /// or move the starting area's arrival past the first turn.
    #[test]
    fn scenario_world_preserves_earlier_web_saves_and_rejects_a_swapped_start() {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            name: Some("Lee".into()),
            location: Some("sloc_shelter".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        for (scenario_world, zone) in [(false, "valley"), (true, "bn/start")] {
            let start = Start {
                campaign: true,
                scenario_world,
                frontier_spawns: Some(!scenario_world),
                seed: Some(42),
                character: Some(&character),
                survivor: Some(Survivor::new(data)),
                combat: true,
                ranged: true,
                injury_start: Some(crate::mission::InjuryStart::default()),
                ..Default::default()
            };
            let mut game = Session::new(start.build(data, Some(maps)).unwrap());
            game.key('.').unwrap();
            let bytes = encode(data, &game).unwrap();
            let raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(raw["game"]["character"]["map_start"], true);
            assert_eq!(raw["game"].get("scenario_world").is_some(), scenario_world);
            assert_eq!(
                raw["game"].get("scenario_outfits").is_some(),
                scenario_world
            );
            assert_eq!(
                raw["game"].get("frontier_spawns").is_some(),
                !scenario_world
            );
            // Only a save from before garments could share a layer has none.
            assert_eq!(raw["game"]["shared_layers"], true);
            let loaded = decode_with_maps(&bytes, data, maps).unwrap();
            assert_eq!(loaded.mission.seed(), Some(42));
            assert_eq!(loaded.mission.scenario_world(), scenario_world);
            assert_eq!(loaded.mission.world.active_zone(), zone);
            assert!(encode(data, &loaded).unwrap() == bytes);

            let mut switched = raw.clone();
            if scenario_world {
                let fields = switched["game"].as_object_mut().unwrap();
                fields.remove("scenario_world");
                fields.remove("scenario_outfits");
            } else {
                switched["game"]["scenario_world"] = true.into();
            }
            switched["game"]["frontier_spawns"] = scenario_world.into();
            let invalid = signed(switched).unwrap();
            let error = restore(parse(&invalid).unwrap(), data, Some(maps))
                .err()
                .unwrap();
            assert!(
                error.to_string().contains("save data mismatch"),
                "{error:#}"
            );
            if !scenario_world {
                let mut invalid = raw;
                invalid["game"]["scenario_outfits"] = true.into();
                let error = parse(&signed(invalid).unwrap()).err().unwrap();
                assert_eq!(error.to_string(), "invalid scenario outfit setting");
                continue;
            }
            for field in [
                "frontier_spawns",
                "random_npcs",
                "wandering_hordes",
                "guide",
            ] {
                let mut tampered = raw.clone();
                tampered["game"][field] = true.into();
                let error = parse(&signed(tampered).unwrap()).err().unwrap();
                assert_eq!(error.to_string(), "invalid scenario world setting");
            }
            let mut no_start = raw.clone();
            no_start["game"]["character"]["map_start"] = false.into();
            let error = parse(&signed(no_start).unwrap()).err().unwrap();
            assert_eq!(error.to_string(), "invalid scenario world setting");
            let mut late = raw;
            late["game"]["state"]["world"]["lifecycle"]["zones"][zone]["arrived"] = 1.into();
            let error = decode_with_maps(&signed(late).unwrap(), data, maps)
                .err()
                .unwrap();
            assert!(
                format!("{error:#}").contains("invalid arrival time"),
                "{error:#}"
            );
        }
    }

    /// Native web saves share a release number. Rebuild all three outfits,
    /// replay a drink and reject changes to the original bottle or NPC rule.
    #[test]
    fn scenario_outfits_round_trip_without_upgrading_old_saves() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            location: Some("sloc_shelter".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        for (version, packed, gear) in [
            (StartVersion::LooseNpcOutfits, false, false),
            (StartVersion::Current, true, false),
            (StartVersion::Current, true, true),
        ] {
            // Two servings fill the bottle, one is the default of the type.
            let water = if gear { 2 } else { 1 };
            let start = Start {
                unpacked: !gear,
                ..start
            };
            let mut mission = start.prepare_scenario(data, Some(maps), version)?;
            mission.activate_start()?;
            let bytes = encode(data, &Session::new(mission))?;
            let raw: serde_json::Value = serde_json::from_slice(&bytes)?;
            assert_eq!(raw["game"].get("scenario_outfits").is_some(), packed);
            assert_eq!(parse(&bytes)?.packed_start, gear);
            let mut loaded = decode_with_maps(&bytes, data, maps)?;
            assert_eq!(loaded.initial.world.scenario_outfits(), packed);
            assert_eq!(loaded.mission.world.scenario_outfits(), packed);
            assert!(bytes == encode(data, &loaded)?);
            let world = &loaded.mission.world;
            let bottle = world
                .instances()
                .find(|it| it.position.is_none() && world.item_id(it.kind) == "bottle_plastic")
                .context("missing starting bottle")?
                .id;
            assert_eq!(world.contents(bottle).unwrap().charges, water);
            loaded.replay(&format!(";{bottle}!."))?;
            let resumed = decode_with_maps(&encode(data, &loaded)?, data, maps)?;
            assert_eq!(
                resumed.mission.world.contents(bottle).map(|s| s.charges),
                gear.then_some(1)
            );

            let mut changed = parse(&bytes)?;
            changed.packed_start = !gear;
            let error = restore(changed, data, Some(maps))
                .err()
                .context("changed outfit accepted")?;
            assert!(
                error.to_string().contains("save data mismatch"),
                "{error:#}"
            );
            let mut swapped = parse(&bytes)?;
            swapped.scenario_outfits = !packed;
            let error = restore(swapped, data, Some(maps))
                .err()
                .context("changed outfit rule accepted")?;
            assert!(
                error.to_string().contains("save data mismatch"),
                "{error:#}"
            );
        }
        Ok(())
    }

    /// What: a new game whose clothes share a layer opens even if its save does
    /// not say so, and says so from then on. Why: the builds between the new
    /// clothing rule and its mark wrote such saves. How: take the mark out of a
    /// new save of a teacher, who wears two things on one layer. With another
    /// rule sum, neither start fits and the save is refused as before.
    #[test]
    fn a_save_without_the_mark_of_shared_layers_opens() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            profession: "teacher".into(),
            location: Some("sloc_shelter".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let build = |single_layers| -> Result<Vec<u8>> {
            let start = Start {
                single_layers,
                ..start
            };
            encode(data, &Session::new(start.build(data, Some(maps))?))
        };
        let (older, newer) = (build(true)?, build(false)?);
        let mut raw: serde_json::Value = serde_json::from_slice(&newer)?;
        let fields = raw["game"].as_object_mut().context("no game")?;
        assert_eq!(fields.remove("shared_layers"), Some(true.into()));
        assert_ne!(parse(&older)?.rules, parse(&newer)?.rules);
        let unmarked = signed(raw)?;
        let loaded = restore(parse(&unmarked)?, data, Some(maps))?;
        assert!(encode(data, &loaded)? == newer);
        let loaded = restore(parse(&older)?, data, Some(maps))?;
        assert!(encode(data, &loaded)? == older);
        let mut other = parse(&unmarked)?;
        other.rules ^= 1;
        let error = restore(other, data, Some(maps)).err();
        let error = error.context("changed rules accepted")?.to_string();
        assert!(error.contains("save data mismatch"), "{error}");
        Ok(())
    }

    /// What: a new game opens again if a wall gave way to a vehicle while its
    /// start was built. Why: the save recorded that wall as an edit of the
    /// survivor, the fresh map had no wall any more, and the game refused its
    /// own first save. How: a trencher stands in a brick wall of this field.
    #[test]
    fn a_start_with_a_vehicle_in_a_wall_opens_again() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: "wilderness".into(),
            profession: "trapper".into(),
            location: Some("sloc_field".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            // This field has the trencher embedded in its original brick wall.
            campaign_rules: crate::mission::CampaignRules::of_release("0.210.0").unwrap(),
            seed: Some(54),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut session = Session::new(start.build(data, Some(maps))?);
        for _ in 0..2 {
            let bytes = encode(data, &session)?;
            let raw: serde_json::Value = serde_json::from_slice(&bytes)?;
            let site = &raw["game"]["state"]["world"]["settlement"]["zones"]["bn/start"];
            let edit = &site["changes"]["467"];
            assert_eq!(edit["original"]["terrain"], "t_brick_wall");
            assert_eq!(edit["current"]["terrain"], "t_dirt");
            let loaded = decode_with_maps(&bytes, data, maps)?;
            assert!(bytes == encode(data, &loaded)?);
            session.key('.')?;
        }
        Ok(())
    }

    /// What: a new scenario-world Soldier starts wearing both `gloves_liner`
    /// and `gloves_tactical`, keeps `gloves_liner` worn when toggling
    /// `gloves_tactical`, and round-trips through checkpoint encode/decode.
    /// Why: web/scenario games use `scenario_world: true` and packed outfits,
    /// which previously left `gloves_tactical` unworn. How: build an `evacuee`
    /// `soldier` scenario start at seed 42, toggle `gloves_tactical` off and
    /// on, and compare encoded bytes across reloads.
    #[test]
    fn a_new_scenario_soldier_layers_gloves_across_save_and_load() -> Result<()> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: "evacuee".into(),
            profession: "soldier".into(),
            location: Some("sloc_shelter".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut session = Session::new(start.build(data, Some(maps))?);
        let find = |s: &Session<'_>, id: &str| {
            s.mission
                .world
                .instances()
                .find(|it| s.mission.world.item_id(it.kind) == id)
                .expect("glove")
        };
        let liner = find(&session, "gloves_liner");
        let outer = find(&session, "gloves_tactical");
        assert!(liner.equipped);
        assert!(outer.equipped);
        assert_eq!(session.mission.world.gloves_instance(), Some(outer.id));

        let bytes = encode(data, &session)?;
        let mut loaded = decode_with_maps(&bytes, data, maps)?;
        assert!(bytes == encode(data, &loaded)?);
        assert!(find(&loaded, "gloves_liner").equipped);
        assert!(find(&loaded, "gloves_tactical").equipped);

        loaded.replay(&format!(";{}e", outer.id))?;
        assert!(find(&loaded, "gloves_liner").equipped);
        assert!(!find(&loaded, "gloves_tactical").equipped);
        assert_eq!(loaded.mission.world.gloves_instance(), Some(liner.id));

        loaded.replay(&format!(";{}e", outer.id))?;
        assert!(find(&loaded, "gloves_liner").equipped);
        assert!(find(&loaded, "gloves_tactical").equipped);
        assert_eq!(loaded.mission.world.gloves_instance(), Some(outer.id));

        let after = encode(data, &loaded)?;
        let reloaded = decode_with_maps(&after, data, maps)?;
        assert!(after == encode(data, &reloaded)?);
        session.key('.')?;
        let next = encode(data, &session)?;
        assert!(next == encode(data, &decode_with_maps(&next, data, maps)?)?);
        Ok(())
    }

    /// A new game butchers a person as a job, which tells its result itself.
    /// Butcher one, save the state of the mission, load it and compare. A
    /// saved state that claims a report of a one-command cut is refused.
    #[test]
    fn the_report_of_a_cut_survives_a_save() {
        let (data, maps) = crate::client::tests::checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(crt_core::Survivor {
                strength: 20,
                melee: 10,
                ..crt_core::Survivor::new(data)
            }),
            ..Default::default()
        };
        let mut mission = start.build(data, Some(maps)).unwrap();
        let world = &mut mission.world;
        let knife = data.item_kind("knife_butcher").unwrap();
        world.give_starting_item(knife).unwrap();
        let here = world.player();
        let beside = [('d', 1, 0), ('a', -1, 0), ('s', 0, 1), ('w', 0, -1)];
        let (toward, ..) = beside
            .into_iter()
            .find(|&(_, x, y)| {
                let at = crt_core::Point {
                    x: here.x.wrapping_add_signed(x),
                    y: here.y.wrapping_add_signed(y),
                };
                world.spawn_monster(at, "mon_feral_human_pipe").is_ok()
            })
            .expect("a free square");
        let initial = mission.clone();
        let mut session = Session::new(mission);
        for _ in 0..60 {
            if session.mission.world.corpses().count() > 0 {
                break;
            }
            session.key(toward).unwrap();
        }
        session.replay("@cb").unwrap();
        // Indoors it is too dark for all but dismembering, the last way.
        for _ in 0..5 {
            session.key('j').unwrap();
        }
        session.key('y').unwrap();
        assert_eq!(session.mission.world.corpses().count(), 0);
        let report = session.mission.campaign.as_ref().unwrap().tactics_report;
        assert!(report.is_none());

        let bytes = encode(data, &session).unwrap();
        let load = |forged: Option<serde_json::Value>| -> Result<_> {
            let saved = parse(&bytes)?;
            let mut state = serde_json::to_value(&saved.state)?;
            if let Some(forged) = forged {
                // A save holds one report, so the message of the work goes.
                state.as_object_mut().unwrap().remove("message");
                state["tactics_report"] = forged;
            }
            let state: state::MissionState = serde_json::from_value(state)?;
            let mut fresh = Session::new(initial.clone());
            state.restore(&mut fresh, &saved, data)?;
            Ok(fresh.mission.campaign.and_then(|c| c.tactics_report))
        };
        assert_eq!(load(None).unwrap(), None);
        let forged = serde_json::json!({"action":"butcher","moves":100,
            "complete":true,"products":1,"mourned":true});
        let why = load(Some(forged)).unwrap_err().to_string();
        assert_eq!(why, "invalid tactics report");
    }

    /// Kill the prisoner, collect the loot and wait past the former 64 KiB limit.
    /// Restoring the snapshot must preserve elapsed time, actors and physical ids.
    #[test]
    fn long_encounter_history_survives_a_round_trip() {
        let (data, maps) = crate::client::tests::checkout();
        let mission = Mission::build_encounter(
            data,
            maps,
            "prison_1_b_9_hidden",
            42,
            Survivor::new(data),
            PickupMode::Automatic,
            WeaponWear::Normal,
        )
        .unwrap();
        let mut session = Session::new(mission);
        session.replay("ssss").unwrap();
        session.replay(&".".repeat(65_536)).unwrap();
        assert!(session.commands().len() > 64 * 1024);

        let bytes = encode(data, &session).unwrap();
        let restored = restore(parse(&bytes).unwrap(), data, Some(maps)).unwrap();
        assert_eq!(
            crate::report(&restored.mission),
            crate::report(&session.mission)
        );
        assert_eq!(restored.commands(), session.commands());
    }

    /// Walk away from a defeated prisoner and wait longer than the entire
    /// v1 file limit. Compare the next turn across a bounded v2 checkpoint.
    #[test]
    #[ignore = "more than one million turns in the same live encounter"]
    fn million_turn_checkpoint_keeps_the_world_and_only_a_recent_tail() {
        let (data, maps) = crate::client::tests::checkout();
        let mut run = Session::new(
            Mission::build_encounter(
                data,
                maps,
                "prison_1_b_9_hidden",
                42,
                Survivor::new(data),
                PickupMode::Automatic,
                WeaponWear::Normal,
            )
            .unwrap(),
        );
        run.replay("ssss").unwrap();
        let start = run.mission.world.elapsed_moves();
        let waits = 1_048_577;
        run.replay(&".".repeat(waits)).unwrap();
        assert!(run.commands().len() < 256 * 1024);
        assert_eq!(
            run.mission.world.elapsed_moves(),
            start + waits as u64 * 100
        );
        let bytes = encode(data, &run).unwrap();
        assert!(bytes.len() < 256 * 1024);
        let mut other = restore(parse(&bytes).unwrap(), data, Some(maps)).unwrap();
        assert_eq!(other.commands().len(), 128 * 1024);
        assert_eq!(crate::report(&other.mission), crate::report(&run.mission));
        for keys in ["d", "a", "."] {
            run.replay(keys).unwrap();
            other.replay(keys).unwrap();
            assert_eq!(crate::report(&other.mission), crate::report(&run.mission));
        }
    }

    /// What: `encode_envelope` and `pretty_json` match `serde_json` pretty and
    /// compact output byte-for-byte, and `Session::initial_rules` caches the
    /// immutable starting-rule hash across saves.
    /// Why: single-pass streaming and caching must never alter saved bytes or
    /// checksums.
    /// How: compare `pretty_json` on tricky JSON strings/empties, compare
    /// `encode_envelope` in both pretty and compact modes, and compare `encode`
    /// on a live session before and after caching `initial_rules`.
    #[test]
    fn encode_envelope_and_rules_cache_match_serde_json_byte_for_byte() {
        let tricky = serde_json::json!({
            "empty_obj": {},
            "empty_arr": [],
            "text": "a\"b\\c\n{[],:}한글",
            "nested": [1, {"k": [true, false, null, 42]}],
        });
        let compact = serde_json::to_vec(&tricky).unwrap();
        let pretty = serde_json::to_vec_pretty(&tricky).unwrap();
        assert_eq!(
            pretty_json(&compact, usize::MAX).as_deref(),
            Some(pretty.as_slice())
        );
        assert_eq!(pretty_json(&compact, pretty.len() - 1), None);

        #[derive(Serialize)]
        struct Envelope<'a, T> {
            game: &'a T,
            checksum: u64,
        }
        let sum = checksum_of(&tricky).unwrap();
        let envelope = Envelope {
            game: &tricky,
            checksum: sum,
        };
        let pretty_cap = 32 * LEGACY_MAX_BYTES;
        let expected_pretty = file_text(&envelope, pretty_cap, MAX_BYTES).unwrap();
        assert_eq!(
            encode_envelope(&tricky, pretty_cap, MAX_BYTES).unwrap(),
            expected_pretty
        );
        let expected_compact = serde_json::to_vec(&envelope).unwrap();
        assert_eq!(
            encode_envelope(&tricky, 10, MAX_BYTES).unwrap(),
            expected_compact
        );
        assert_eq!(
            encode_envelope(&tricky, 0, MAX_BYTES).unwrap(),
            expected_compact
        );

        let data = crate::tests::catalog();
        let mut session = Session::new(
            Start {
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        assert!(session.initial_rules.get().is_none());
        let first = encode(data, &session).unwrap();
        let expected_rules = rules(data, &session.initial, Revision::of(VERSION).unwrap()).unwrap();
        assert_eq!(session.initial_rules.get(), Some(&expected_rules));
        let parsed: FileContents = serde_json::from_slice(&first).unwrap();
        assert_eq!(parsed.checksum, checksum_of(&parsed.game).unwrap());
        let reference = file_text(&parsed, PRETTY_BYTES, MAX_BYTES).unwrap();
        assert_eq!(first, reference);
        let pretty_ref = file_text(&parsed, pretty_cap, MAX_BYTES).unwrap();
        assert!(
            first.len() < pretty_ref.len(),
            "default compact save ({}) must be smaller than pretty ({})",
            first.len(),
            pretty_ref.len()
        );
        session.replay("5").unwrap();
        let second = encode(data, &session).unwrap();
        let parsed2: FileContents = serde_json::from_slice(&second).unwrap();
        assert_eq!(parsed2.game.rules, expected_rules);
        assert_eq!(
            second,
            file_text(&parsed2, PRETTY_BYTES, MAX_BYTES).unwrap()
        );
    }

    /// New `Wave::CURRENT` campaigns persist `frontier_spawns: true`, while
    /// pre-flag `0.210.0` saves omitting the field restore with `false` so
    /// visited frontier zones regenerate identically; forging `true` on older
    /// waves or non-campaign saves is rejected.
    #[test]
    fn frontier_spawns_opt_in_flag_preserves_legacy_saves_and_round_trips() {
        let (data, maps) = crate::client::tests::checkout();
        let make = |rules: CampaignRules, frontier_spawns: Option<bool>| {
            Session::new(
                Start {
                    campaign: true,
                    campaign_rules: rules,
                    frontier_spawns,
                    seed: Some(42),
                    survivor: Some(Survivor::new(data)),
                    ..Default::default()
                }
                .build(data, Some(maps))
                .unwrap(),
            )
        };

        // 1. New Wave::CURRENT campaign sets frontier_spawns = true and round-trips.
        let fresh = make(CampaignRules::default(), None);
        assert!(fresh.mission.campaign.as_ref().unwrap().frontier_spawns);
        let bytes = encode(data, &fresh).unwrap();
        assert!(
            String::from_utf8_lossy(&bytes).contains("\"frontier_spawns\":true")
                || String::from_utf8_lossy(&bytes).contains("\"frontier_spawns\": true")
        );
        let restored = restore_authorized(parse(&bytes).unwrap(), data, Some(maps), &[]).unwrap();
        assert!(restored.mission.campaign.as_ref().unwrap().frontier_spawns);

        // 2. Pre-flag 0.210.0 save (omitting frontier_spawns) restores with false and omits on re-save.
        let legacy = make(CampaignRules::default(), Some(false));
        assert!(!legacy.mission.campaign.as_ref().unwrap().frontier_spawns);
        let legacy_bytes = encode(data, &legacy).unwrap();
        assert!(!String::from_utf8_lossy(&legacy_bytes).contains("frontier_spawns"));
        let restored_legacy =
            restore_authorized(parse(&legacy_bytes).unwrap(), data, Some(maps), &[]).unwrap();
        assert!(
            !restored_legacy
                .mission
                .campaign
                .as_ref()
                .unwrap()
                .frontier_spawns
        );

        // 3. Forging frontier_spawns: true on a 0.209.0 save is rejected by parse.
        let old = make(
            CampaignRules::Wave(Wave::of_release("0.209.0").unwrap()),
            None,
        );
        assert!(!old.mission.campaign.as_ref().unwrap().frontier_spawns);
        let old_bytes = encode(data, &old).unwrap();
        let mut raw: serde_json::Value = serde_json::from_slice(&old_bytes).unwrap();
        raw["game"]["frontier_spawns"] = serde_json::json!(true);
        let forged_game: Checkpoint = serde_json::from_value(raw["game"].clone()).unwrap();
        raw["checksum"] = serde_json::json!(checksum_of(&forged_game).unwrap());
        let forged_bytes = serde_json::to_vec(&raw).unwrap();
        assert_eq!(
            parse(&forged_bytes)
                .err()
                .expect("forged frontier_spawns must be rejected")
                .to_string(),
            "invalid frontier spawns setting"
        );
    }

    /// Older saves from `V_FLIGHT` (`0.222.0`, wave 15) onward containing
    /// aircraft climb/descent keys (`$<` / `$>`) stay loadable after later
    /// wave bumps, while pre-`V_FLIGHT` (`0.221.0`, wave 14) saves still reject
    /// them.
    #[test]
    fn aircraft_climb_actions_validate_from_v_flight_wave() {
        let (data, maps) = crate::client::tests::checkout();
        let bytes_for = |version: &str| {
            let rules = CampaignRules::Wave(Wave::of_release(version).unwrap());
            let session = Session::new(
                Start {
                    campaign: true,
                    campaign_rules: rules,
                    seed: Some(42),
                    survivor: Some(Survivor::new(data)),
                    ..Default::default()
                }
                .build(data, Some(maps))
                .unwrap(),
            );
            let encoded = encode(data, &session).unwrap();
            let mut raw: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
            raw["game"]["actions"] = serde_json::json!("$<$>");
            let patched: Checkpoint = serde_json::from_value(raw["game"].clone()).unwrap();
            raw["checksum"] = serde_json::json!(checksum_of(&patched).unwrap());
            serde_json::to_vec(&raw).unwrap()
        };

        assert!(parse(&bytes_for("0.230.0")).is_ok());
        assert!(parse(&bytes_for("0.222.0")).is_ok());
        assert_eq!(
            parse(&bytes_for("0.221.0"))
                .err()
                .expect("pre-V_FLIGHT climb key must be rejected")
                .to_string(),
            "invalid saved action"
        );
    }
}
