//! Defaults that BN declares in src/options.cpp and not in the data.

use super::OptionValue::{self, Bool, Float, Int, Text};

/// The default of a world setting, or of a debug setting that changes play.
/// Display, sound and logging settings are left out.
pub(super) fn default(name: &str) -> Option<OptionValue> {
    Some(match name {
        "ELECTRIC_GRID"
        | "ENABLE_EVENTS"
        | "ENFORCE_PROFESSION_AGE_RANGE"
        | "ITEM_DAMAGE_ON_FLYING_IMPACT"
        | "NEW_ARMOR_CALCULATION"
        | "RAD_MUTATION"
        | "STATIC_NPC"
        | "VEHICLE_LOCKS" => Bool(true),
        "ALWAYS_EVOLVE"
        | "BLACK_ROAD"
        | "CHRONIC_PAIN"
        | "CROWD_CRUSH"
        | "DISABLE_LIFTING"
        | "ETERNAL_SEASON"
        | "LIMITED_BAYONETS"
        | "OLD_EXPLOSIONS"
        | "RANDOM_NPC"
        | "USE_LEGACY_PATHFINDING"
        | "WANDER_SPAWNS"
        | "canmutprofmut" => Bool(false),
        "ANIMAL_LIFE_CYCLE_SCALING" | "GROWTH_SCALING" | "INITIAL_TRAIT_POINTS" | "SPAWN_DELAY" => {
            Int(0)
        }
        "INITIAL_SKILL_POINTS" => Int(2),
        "CITY_SPACING" => Int(4),
        "EVOLVE_MAX_ITERS" | "SUNRISE_SUMMER" => Int(5),
        "INITIAL_STAT_POINTS"
        | "PICKUP_RANGE"
        | "REVIVIFICATION_FREQUENCY"
        | "SPECIALS_SPACING"
        | "SUNRISE_EQUINOX" => Int(6),
        "SUNRISE_WINTER" => Int(7),
        "CITY_SIZE" | "INITIAL_TIME" => Int(8),
        "MAX_TRAIT_POINTS" => Int(12),
        "DISTANCE_INITIAL_VISIBILITY" | "INITIAL_DAY" => Int(15),
        "SUNSET_WINTER" => Int(17),
        "SUNSET_EQUINOX" => Int(19),
        "SUNSET_SUMMER" => Int(21),
        "MADE_OF_EXPLODIUM" | "SEASON_LENGTH" => Int(30),
        "PATHFINDING_MAX_DIST" => Int(96),
        "CONSTRUCTION_SCALING"
        | "CRAFTING_SPEED_MULT"
        | "MONSTER_RESILIENCE"
        | "VEHICLE_WORK_SCALING" => Int(100),
        "NPC_DENSITY" => Float(0.1),
        "CARRION_SPAWNRATE"
        | "EXTRAS_DENSITY"
        | "ITEM_SPAWNRATE"
        | "RESTOCK_DELAY_MULT"
        | "ROT_RATE"
        | "SKILL_TRAINING_SPEED"
        | "SPAWN_ANIMAL_DENSITY"
        | "SPAWN_DENSITY"
        | "SPECIALS_DENSITY"
        | "VEHICLE_DAMAGE"
        | "VEHICLE_GUN_RECOIL_FACTOR"
        | "VEHICLE_SPAWNRATE" => Float(1.0),
        "CROSS_Z_LEVEL_MELEE_DIFFICULTY_MODIFIER" => Float(1.2),
        "MONSTER_UPGRADE_FACTOR" => Float(2.0),
        "CHARACTER_POINT_POOLS" => Text("any".into()),
        "DEFAULT_REGION" => Text("default".into()),
        "POCKET_SIMULATION_LEVEL" | "SKILL_RUST" => Text("off".into()),
        "STARTING_NPC" => Text("scenario".into()),
        "WORLD_END" => Text("reset".into()),
        _ => return None,
    })
}
