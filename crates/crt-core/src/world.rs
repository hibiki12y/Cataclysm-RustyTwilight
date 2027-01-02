//! Player actions and deterministic, speed-based monster turns.

mod ablaze;
mod action_points;
mod actor_state;
mod addiction;
mod ailments;
mod allies;
mod arc_map;
mod atlas;
mod backlog;
mod bionics;
mod bn_save;
mod carriers;
mod carry;
mod chase;
mod chores;
mod combat;
pub mod community;
mod conditions;
mod console;
mod console_despawn;
mod consumption;
pub use items::relics::ArtifactNote;
pub use items::DropNote;
mod core_scripts;
mod death;
mod debug_tools;
mod devices;
mod disease;
mod disturbed;
mod dogs;
mod dreams;
mod drops;
mod enchantments;
mod encounter;
mod environment;
mod exercise;
mod exports;
mod features;
mod fishing;
pub mod gates;
mod hallucinations;
mod hygiene;
mod injuries;
pub use injuries::CareReport;
mod instruments;
mod items;
pub use items::Inscription;
mod lifecycle;
mod loot_zones;
#[cfg(feature = "lua")]
mod lua;
#[cfg(feature = "lua")]
use lua::ask_evolve as lua_creature_evolve;
#[cfg(not(feature = "lua"))]
#[path = "world/lua/creature.rs"]
mod lua_creature;
mod magic;
mod martial;
mod mobility;
mod monster_guns;
mod mood;
mod mounts;
mod movement;
mod mutations;
mod needs;
mod news;
mod occupancy;
mod option_rules;
mod ownership;
mod parasites;
mod perks;
mod pocket_dim;
mod ranged;
mod recreation;
mod rules;
mod save_fault;
mod senses;
pub use senses::SightView;
mod settings;
pub use settings::WorldSetting;
mod settlement;
pub(crate) mod sleep;
pub use sleep::{BodyNews, Comfort, Drowse, Outlook, SleepReport, Wake};
pub use use_notes::UseNote;
pub use worksite::machines::sampler::GenomeScan;
mod snapshot;
mod spectacle;
mod start_site;
mod statistics;
mod suffer;
mod survey;
mod survivor;
mod survivor_effects;
mod symptoms;
mod tactics;
mod timed_events;
mod training;
mod translocation;
mod traps;
mod use_notes;
pub mod vehicles;
mod vitamins;
mod wear;
pub mod work;
mod worksite;
mod zones;

pub use exports::*;

use anyhow::{ensure, Context, Result};
pub(crate) use console::TERMINAL_TEXTS;
use injuries::splints::SPLINT_OFF_MOVES;
pub(crate) use loot_zones::LOOT_RECORDS;
pub(crate) use statistics::RECORDS as STATISTIC_RECORDS;
pub use statistics::{Gait, Happening, StatisticValue, Statistics, StatisticsCatalog};
pub(crate) use survivor::STATS;
use vehicles::RiderStep;

use crate::{
    random::Random, BodyPart, Cell, Direction, Distance, Map, Point, Side, ZombieKind, ZombieStats,
};

/// src/calendar.h converts one turn to 100 movement points.
pub const MOVES_PER_TURN: u32 = 100;
pub const PLAYER_MAX_HP: u16 = 100;
pub const PLAYER_DAMAGE: u16 = 40;
/// Vanished items that a world remembers. A line that tells of them has no
/// room for more.
const FADED_LIMIT: usize = 8;

// Hit location and coverage must not change the sequence of damage dice.
const HIT_SEED: u64 = 0x6869_745f_7061_7274;
const SHIELD_SEED: u64 = 0x7368_6965_6c64_726e;
const INJURY_SEED: u64 = 0x696e_6a75_7279_726e;
const WEAR_SEED: u64 = 0x7765_6172_5f72_6e67;

/// Explicit answers to BN's capacity and weapon disposal questions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PickupGear {
    Wear,
    Wield,
    StowAndWield,
    DropAndWield,
    WearAndWield,
    /// The weapon goes into this worn holster.
    HolsterAndWield(u64),
    /// Empty a filled bucket first, then put it into storage.
    Spill,
    /// Straight into the hands for the price of a thing from the bag, BN
    /// `avatar::wield`. A weapon in the hands goes into the bag.
    Hold,
    /// Into the bag without moves, because its use follows, BN `use_item`.
    Use,
}

/// Why BN asks before it takes an item, in the order of its checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PickupProblem {
    TooHeavy,
    /// A bucket cannot go into storage while something is in it.
    Filled,
    NoRoom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Step(Direction),
    Reach(Direction),
    /// Strike at any square within the reach of the weapon. The player agreed
    /// to strike the peaceful `resident` there.
    ReachAt {
        target: Point,
        resident: Option<u32>,
    },
    /// Strike across a scenario border at signed offset `[dx, dy]` from the
    /// survivor. The player agreed to strike the peaceful `resident` there.
    ReachOffset {
        offset: [i16; 2],
        resident: Option<u32>,
    },
    /// Attack the monster on `target` and, if a controlled technique follows,
    /// throw it toward `toward`.
    Hurl {
        target: Direction,
        toward: Direction,
    },
    Aim(Point),
    /// Keep aiming at the selected creature or square, then pull the trigger.
    AimedShot {
        target: Point,
        aim: ShotAim,
    },
    /// The player explicitly agreed to an aimed shot at this resident.
    AimedShotAtResident {
        target: Point,
        aim: ShotAim,
        resident: u32,
    },
    Shoot(Point),
    Throw {
        id: u64,
        target: Point,
    },
    Reload,
    Unload,
    InstallGunMod(u64),
    InstallWithKit(u64, GunModKit),
    RemoveGunMod(u64),
    Open(Direction),
    /// Open a hatch, fitting or vehicle door on the survivor's own square.
    OpenHere,
    Close(Direction),
    Wait,
    Bandage,
    Treat(BodyPart),
    ToggleRun,
    ToggleLight,
    Shout,
    ToggleGear(Item),
    ToggleInstance(u64),
    /// Take this into the hands even if it is a garment, or put it away.
    Wield(u64),
    /// Put on the garment that the hands hold.
    Wear(u64),
    SetShieldSide(u64, Side),
    Pickup(u64),
    EquipPickup(u64, PickupGear),
    Consume(u64),
    /// Eat or drink in spite of the warnings of the meal.
    ConsumeAnyway(u64),
    /// Requested sleep in world moves, with 100 moves per second.
    Sleep(u32),
    /// A bedtime choice can pause before sleep to ask about a nearby enemy.
    TrySleep {
        moves: u32,
        ignore_near: bool,
    },
    /// Request up to this many units from a nearby charger.
    Charge {
        id: u64,
        amount: u32,
    },
    /// Draw up to this many units without consuming the physical cell.
    Discharge {
        id: u64,
        amount: u32,
    },
    /// Move one liquid charge between two accessible physical containers.
    Pour {
        from: u64,
        to: u64,
    },
    Drop {
        id: u64,
        count: u16,
        position: Point,
    },
    /// Part of a counted pack. A legacy Drop of one still means the entire pack.
    DropCharges {
        id: u64,
        count: u16,
        position: Point,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome<I = Item> {
    Moved,
    Opened,
    Closed,
    Waited,
    LightOn,
    LightOff,
    Shouted,
    Running,
    Walking,
    TooTired,
    Blocked,
    NoTarget,
    Hit,
    Missed,
    /// A long weapon reached a square with nobody on it.
    SwungAtAir,
    /// Something on the way stopped a long weapon.
    StruckBarrier,
    Aimed,
    Fired,
    Misfire,
    Thrown,
    NoAmmo,
    OutOfRange,
    NoGun,
    CannotThrow,
    Reloaded,
    Unloaded,
    GunModInstalled(I),
    GunModFailed(GunModFailure),
    GunModRemoved(I),
    GunModBlocked(crate::GunModError),
    NoMagazine,
    MagazineFull,
    TooWeak,
    Killed,
    Bandaged,
    FullHealth,
    NoBandage,
    Wielded(I),
    Stowed(I),
    Worn(I),
    Removed(I),
    ShieldSide(Side),
    HandsBusy,
    MissingGear(I),
    PickedUp(I),
    Consumed(I),
    TooFull,
    Spoiled,
    Dirty,
    MealRefused(MealRefusal),
    MealNeedsConsent,
    DoseRefused,
    NotFood,
    Slept,
    Dropped(I),
    TooHeavy,
    NeedsContainer,
    Poured(I),
    NotContainer,
    EmptyContainer,
    ContainerFull,
    IncompatibleLiquid,
    /// An open vessel takes a liquid only in the hand or off the body.
    OpenVessel,
    Charged(u32),
    Discharged(u32),
    BatteryFull,
    BatteryEmpty,
    NotRechargeable,
    NoCharger,
    NotBattery,
    CannotDrop,
    NoStorage,
}

impl<I> Outcome<I> {
    /// Convert an item payload between a live catalog handle and a stable
    /// BN id. No other feedback is allowed to change during a save.
    pub fn try_map_item<T, E>(self, map: impl FnOnce(I) -> Result<T, E>) -> Result<Outcome<T>, E> {
        Ok(match self {
            Self::Moved => Outcome::Moved,
            Self::Opened => Outcome::Opened,
            Self::Closed => Outcome::Closed,
            Self::Waited => Outcome::Waited,
            Self::LightOn => Outcome::LightOn,
            Self::LightOff => Outcome::LightOff,
            Self::Shouted => Outcome::Shouted,
            Self::Running => Outcome::Running,
            Self::Walking => Outcome::Walking,
            Self::TooTired => Outcome::TooTired,
            Self::Blocked => Outcome::Blocked,
            Self::NoTarget => Outcome::NoTarget,
            Self::Hit => Outcome::Hit,
            Self::Missed => Outcome::Missed,
            Self::SwungAtAir => Outcome::SwungAtAir,
            Self::StruckBarrier => Outcome::StruckBarrier,
            Self::Aimed => Outcome::Aimed,
            Self::Fired => Outcome::Fired,
            Self::Misfire => Outcome::Misfire,
            Self::Thrown => Outcome::Thrown,
            Self::NoAmmo => Outcome::NoAmmo,
            Self::OutOfRange => Outcome::OutOfRange,
            Self::NoGun => Outcome::NoGun,
            Self::CannotThrow => Outcome::CannotThrow,
            Self::Reloaded => Outcome::Reloaded,
            Self::Unloaded => Outcome::Unloaded,
            Self::GunModInstalled(k) => Outcome::GunModInstalled(map(k)?),
            Self::GunModFailed(reason) => Outcome::GunModFailed(reason),
            Self::GunModRemoved(k) => Outcome::GunModRemoved(map(k)?),
            Self::GunModBlocked(e) => Outcome::GunModBlocked(e),
            Self::NoMagazine => Outcome::NoMagazine,
            Self::MagazineFull => Outcome::MagazineFull,
            Self::TooWeak => Outcome::TooWeak,
            Self::Killed => Outcome::Killed,
            Self::Bandaged => Outcome::Bandaged,
            Self::FullHealth => Outcome::FullHealth,
            Self::NoBandage => Outcome::NoBandage,
            Self::Wielded(value) => Outcome::Wielded(map(value)?),
            Self::Stowed(value) => Outcome::Stowed(map(value)?),
            Self::Worn(value) => Outcome::Worn(map(value)?),
            Self::Removed(value) => Outcome::Removed(map(value)?),
            Self::ShieldSide(value) => Outcome::ShieldSide(value),
            Self::HandsBusy => Outcome::HandsBusy,
            Self::MissingGear(value) => Outcome::MissingGear(map(value)?),
            Self::PickedUp(value) => Outcome::PickedUp(map(value)?),
            Self::Consumed(value) => Outcome::Consumed(map(value)?),
            Self::TooFull => Outcome::TooFull,
            Self::Spoiled => Outcome::Spoiled,
            Self::Dirty => Outcome::Dirty,
            Self::MealRefused(value) => Outcome::MealRefused(value),
            Self::MealNeedsConsent => Outcome::MealNeedsConsent,
            Self::DoseRefused => Outcome::DoseRefused,
            Self::NotFood => Outcome::NotFood,
            Self::Slept => Outcome::Slept,
            Self::Dropped(value) => Outcome::Dropped(map(value)?),
            Self::TooHeavy => Outcome::TooHeavy,
            Self::NeedsContainer => Outcome::NeedsContainer,
            Self::Poured(value) => Outcome::Poured(map(value)?),
            Self::NotContainer => Outcome::NotContainer,
            Self::EmptyContainer => Outcome::EmptyContainer,
            Self::ContainerFull => Outcome::ContainerFull,
            Self::IncompatibleLiquid => Outcome::IncompatibleLiquid,
            Self::OpenVessel => Outcome::OpenVessel,
            Self::Charged(value) => Outcome::Charged(value),
            Self::Discharged(value) => Outcome::Discharged(value),
            Self::BatteryFull => Outcome::BatteryFull,
            Self::BatteryEmpty => Outcome::BatteryEmpty,
            Self::NotRechargeable => Outcome::NotRechargeable,
            Self::NoCharger => Outcome::NoCharger,
            Self::NotBattery => Outcome::NotBattery,
            Self::CannotDrop => Outcome::CannotDrop,
            Self::NoStorage => Outcome::NoStorage,
        })
    }
}

/// A live actor. Fixed valley encounters have no randomized death drops.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Monster<'a> {
    /// Original index on this map. Dead monsters leave gaps.
    spawn_index: usize,
    timers: tactics::Timers,
    native: Option<std::sync::Arc<bn_save::monsters::NativeMonster>>,
    /// Regenerated from the physical item used on the source map.
    deployed: Option<Box<lifecycle::RobotOrigin>>,
    /// Set on every creature born in play, from a death or another cause.
    /// Rebuilt from the source population, independent of the current zone and slot.
    offspring: Option<lifecycle::Offspring>,
    /// It grew from a species without a date of offspring into one with a
    /// date. A load replays the growth, so this is not saved.
    matured: bool,
    spell_effects: Vec<SpellStatus>,
    summon: Option<magic::Summon>,
    hallucination: Option<hallucinations::Hallucination>,
    mission_pet: Option<Box<community::events::Pet>>,
    /// Regenerated with the profession before restoring actor positions and timers.
    starting_pet: bool,
    /// Mapgen `"friendly": true` placement (`#726`); rebuilt with the map on reload.
    pub(in crate::world) mapgen_friendly: bool,
    // Derived from the generated, clearance-only Hub floor on each reload.
    hub_turret: bool,
    // Derived from mission placement and retained when a visitor changes slots.
    rescue_dog: bool,
    pub kind: ZombieKind<'a>,
    pub definition: Option<&'a crate::MonsterDefinition>,
    loot: Vec<(Item, u16)>,
    // Separate BN monster_weapon draw. A disarm releases this group once.
    held: Vec<(Item, u16)>,
    pub position: Point,
    pub hp: u16,
    pub bleeding: u16,
    pub bleed_seconds: u32,
    stats: ZombieStats,
    // Hundredths of a move. Keep fractional credit across diagonal and slow player actions.
    credit: u64,
    last_seen: Option<(Point, u64)>,
}

impl Monster<'_> {
    /// Deterministic per-actor visual seed derived solely from stable identity
    /// fields without mutating PRNG state or reading position, HP, or world seed.
    pub fn visual_seed(&self) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        let mix = |h: &mut u32, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u32::from(b);
                *h = h.wrapping_mul(0x0100_0193);
            }
        };
        mix(&mut h, b"mon");
        mix(&mut h, self.kind.id().as_bytes());
        mix(&mut h, &[0]);
        mix(&mut h, &(self.spawn_index as u64).to_le_bytes());
        if let Some(native) = &self.native {
            mix(&mut h, b"N");
            if let Some(name) = &native.name {
                mix(&mut h, name.as_bytes());
            }
            mix(&mut h, &[u8::from(native.hallucination)]);
            if let Some((mid, pos)) = native.mission {
                mix(&mut h, &mid.to_le_bytes());
                for c in pos {
                    mix(&mut h, &c.to_le_bytes());
                }
            }
            if native.pet.is_some() {
                mix(&mut h, b"P");
            }
        }
        if let Some(offspring) = &self.offspring {
            mix(&mut h, b"O");
            mix(&mut h, &offspring.born_at.to_le_bytes());
            mix(&mut h, &[u8::from(offspring.pet)]);
        }
        if let Some(deployed) = &self.deployed {
            mix(&mut h, b"D");
            mix(&mut h, &[u8::from(deployed.allegiance.friendly)]);
        }
        if let Some(summon) = &self.summon {
            mix(&mut h, b"S");
            mix(&mut h, &[u8::from(summon.friendly)]);
            mix(&mut h, &[u8::from(summon.fungus.is_some())]);
        }
        if let Some(hallu) = &self.hallucination {
            mix(&mut h, b"H");
            mix(&mut h, hallu.kind.as_bytes());
            mix(&mut h, &hallu.born_at.to_le_bytes());
        }
        if let Some(pet) = &self.mission_pet {
            mix(&mut h, b"M");
            mix(&mut h, &pet.at.to_le_bytes());
            mix(&mut h, &pet.giver.to_le_bytes());
            mix(&mut h, pet.mission.as_bytes());
            mix(&mut h, pet.zone.as_bytes());
            mix(&mut h, pet.name.as_bytes());
            mix(&mut h, pet.kind.as_bytes());
        }
        if self.mapgen_friendly {
            mix(&mut h, b"F");
        }
        mix(
            &mut h,
            &[
                u8::from(self.starting_pet),
                u8::from(self.hub_turret),
                u8::from(self.rescue_dog),
            ],
        );
        // Murmur3 fmix32 finalizer for avalanche across adjacent spawn indices.
        h ^= h >> 16;
        h = h.wrapping_mul(0x85eb_ca6b);
        h ^= h >> 13;
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^= h >> 16;
        h
    }
}

/// Original name retained for clients of the valley simulation.
pub use Monster as Zombie;

#[derive(Clone, Debug)]
pub struct World<'a> {
    map: Map<'a>,
    zones: zones::Zones<'a>,
    wave: Option<rules::Wave>,
    /// Consent to a theft and what witnesses said, until the client has seen it.
    caught: ownership::Caught,
    spectacle: spectacle::Spectacle,
    /// calendar::start_of_cataclysm in seconds from turn zero, where it is not
    /// midnight of the first day of play. The import and the scenario set it
    /// while the world is built, so no snapshot holds it.
    cataclysm: Option<i64>,
    loot_zones: loot_zones::LootZones,
    features: features::Features,
    /// Creatures inside carried items. Empty in most games.
    carriers: carriers::Carriers<'a>,
    /// Per-stack state (`damage`, `charges`, `contents`) of live monsters'
    /// death drops. Empty for older waves and monsters without death drops.
    drop_states: drops::DropStates,
    /// The screen of the last terminal command. Never saved.
    terminal_page: Option<Box<console::TerminalPage>>,
    community: Option<community::Community>,
    fleet: Option<vehicles::Fleet>,
    lua_stats: Option<movement::LuaStats>,
    #[cfg(feature = "lua")]
    lua_session: Option<crate::mods::Session>,
    /// What a BN import saved for Lua mods that has not been settled yet.
    lua_import: Option<bn_save::LuaState>,
    player: Point,
    elapsed_moves: u64,
    survivor: Option<Survivor>,
    base_speed: Option<u16>,
    imported_effects: Option<bn_save::effects::SurvivorEffects>,
    /// Body parts of an import that wait for the body temperature rules.
    imported_climate: Option<[BodyTemperature; 11]>,
    native_modifiers: Option<std::sync::Arc<ailments::Schedule>>,
    /// Only an identified survivor can become an animal's bonded character.
    native_avatar_id: Option<i32>,
    training: Option<crate::character::Training>,
    needs: Option<Needs>,
    senses: Option<senses::Senses>,
    settlement: Option<settlement::Settlement>,
    environment: Option<environment::Environment>,
    traps: Option<traps::State>,
    radiation_gear: bool,
    filter_gear: bool,
    rescue_dogs: bool,
    animal_followers: bool,
    pet_leashes: bool,
    pet_orders: bool,
    pet_push: bool,
    pet_bags: bool,
    pet_storage: bool,
    pet_stash: bool,
    native_stash: Option<std::sync::Arc<dogs::StashSource>>,
    pet_stash_activity: Option<dogs::StashRules>,
    animal_work: Option<mounts::Work>,
    pet_stairs: bool,
    pet_armor: Option<u64>,
    pet_feeding: Option<dogs::FeedingRules>,
    pet_play: Option<dogs::PlayRules>,
    pet_training: Option<dogs::TrainingRules>,
    native_pet_activity: Option<dogs::NativePlay>,
    native_pet_morale: Option<crate::character::PetPlayMorale>,
    shield_gear: bool,
    gun_mods_enabled: bool,
    fist_gear: bool,
    advanced_gun_mods: bool,
    burst_fire: bool,
    gun_reliability: bool,
    gun_wear: bool,
    mobility: Option<mobility::Mobility>,
    mounts: Option<mounts::Mounts>,
    tactics: Option<tactics::TacticsState>,
    lifecycle: Option<lifecycle::Lifecycle>,
    timed_events: timed_events::TimedEvents,
    backlog: backlog::Backlog,
    vitamins: vitamins::Vitamins,
    arts: Option<martial::Arts>,
    magic: Option<magic::Magic>,
    bionics: Option<bionics::Bionics>,
    mutations: Option<mutations::Mutations>,
    running: bool,
    stopped_running: bool,
    /// The square of the last look around a corner, until the next action.
    peeked: Option<Point>,
    /// A curtain or peephole immediately across the scenario area's boundary.
    peeked_edge: Option<Direction>,
    pub distance: Distance,
    zombies: Vec<Monster<'a>>,
    /// The slot of a thrown creature in the middle of its flight.
    airborne: Option<usize>,
    /// The direction of the throw that [`Action::Hurl`] chose. Not saved: it
    /// lives only while that action runs.
    throw_aim: Option<Direction>,
    /// Last horizontal facing chosen by the survivor (Wave 18+).
    facing: Option<Direction>,
    face_left: bool,
    /// Imported BN overmap monster horde markers (Wave 18+).
    overmap_hordes: Vec<lifecycle::OvermapHorde>,
    /// The start of the action whose time the mood ledger has not counted
    /// yet. Only set while the clock of that action runs.
    ledger_clock: Option<u64>,
    drop_rolls: Random,
    unplaced_monsters: u64,
    hp: u16,
    /// Moves that a rule of `suffer` costs the running action. Always 0
    /// between actions, so no save holds it.
    suffer_delay: u32,
    dose_notes: Vec<consumption::DoseNote>,
    /// What running devices let the survivor hear in this action.
    device_notes: Vec<items::DeviceNote>,
    /// `bio_ads` powered down in this action.
    shield_note: Option<bionics::ShieldNote>,
    /// Item and denial for the most recent `Outcome::DoseRefused`. Always
    /// cleared on the next action, so no save holds it.
    last_dose_refusal: Option<(Item, consumption::DoseDenial)>,
    /// Transient while the client creates the action's localized message.
    last_door_nudge: Option<DoorNudge>,
    injuries: Option<Injuries>,
    last_treated: Option<BodyPart>,
    kills: u32,
    damage_taken: u16,
    collapse: Option<settlement::Collapse>,
    struck: Option<settlement::Struck>,
    blocked_damage: u16,
    /// Moves that the last action was charged. Feedback only, never saved.
    moves_charged: u32,
    /// Why the last action did not move the held vehicle. Feedback only.
    failed_drag: Option<vehicles::FailedDrag<'a>>,
    /// Furniture that moves with the step that is under way.
    drag: Option<settlement::drag::Drag>,
    last_hit: Option<(BodyPart, u16)>,
    damage_dealt: u16,
    last_target: Option<ZombieKind<'a>>,
    manual_pickup: bool,
    dangerous_pickups: bool,
    charger: Option<Point>,
    items: items::Items,
    last_pickups: Vec<(Item, u32)>,
    last_pickup_blocked: bool,
    last_drop: Option<DropNote>,
    /// See [`World::haul_report`].
    haul_report: Option<HaulReport>,
    /// See [`World::take_haul_rest`].
    haul_rest: Option<HaulRest>,
    /// See [`World::take_disturbed`].
    disturbed: Option<Disturbed>,
    /// See [`World::own_pickups`].
    own_pickups: Vec<u64>,
    healed: u16,
    combat: Random,
    combat_rules: Option<combat::CombatState>,
    ranged: Option<ranged::RangedState>,
    hit_rolls: Random,
    wear_rolls: Random,
    shield_rolls: Random,
    injury_rolls: Random,
    weapon_wear: WeaponWear,
    last_weapon_wear: Option<WeaponWearEvent>,
    last_rust: Vec<u64>,
    /// What the last action showed of blasts. Not saved.
    blast_sights: Vec<BlastSight>,
    bomb_cries: Vec<BombCry>,
    /// An EMP took bionic power in this action.
    pulse_drained: bool,
    /// See [`World::take_news`].
    news: Vec<(u64, news::WorldNews)>,
    /// The overmap of an imported world and what was drawn from it.
    unsaved: Option<Box<bn_save::Unsaved>>,
    /// Hits that can still split a slimespring off, see [`World::split_slimes`].
    slime_hits: Vec<u16>,
    /// See [`World::rising`].
    rising: Option<lifecycle::Rising>,
    /// Monotonic counter bumped on active-zone trap or vehicle-sight mutations. Transient.
    world_topology_epoch: u64,
    /// Monotonic counter bumped on active-zone sound emissions. Transient.
    sound_epoch: u64,
    /// Monotonic counter bumped on field/light/visibility changes. Transient.
    sight_epoch: u64,
    /// Optional override for speculative parallel AI read phases. Transient.
    parallel_opts: Option<crate::parallel::Options>,
    /// See [`World::faded_items`].
    faded: Vec<(u64, Item)>,
}

impl<'a> World<'a> {
    pub fn new(map: Map<'a>, player: Point) -> Result<Self> {
        ensure!(
            map.standing_cost(player).is_some(),
            "invalid starting position {player:?}"
        );
        Self::above_ground(map, player)
    }

    /// The same for somebody whom a vehicle may hold up in the air. The
    /// fleet checks the seat.
    pub(in crate::world) fn new_aboard(map: Map<'a>, player: Point) -> Result<Self> {
        let open = |cell: Cell<'_>| cell.move_cost().is_some();
        ensure!(
            map.elevation() > 0 && map.resident(player).is_some_and(open),
            "invalid starting position {player:?}"
        );
        Self::above_ground(map, player)
    }

    /// Also a floor where only the deck of a vehicle holds somebody.
    fn above_ground(map: Map<'a>, player: Point) -> Result<Self> {
        ensure!(map.at(player).is_some(), "invalid position {player:?}");
        Ok(Self {
            map,
            zones: zones::Zones::default(),
            wave: None,
            caught: Default::default(),
            spectacle: Default::default(),
            cataclysm: None,
            loot_zones: Default::default(),
            features: Default::default(),
            carriers: Default::default(),
            drop_states: Default::default(),
            terminal_page: None,
            community: None,
            fleet: None,
            lua_stats: None,
            #[cfg(feature = "lua")]
            lua_session: None,
            lua_import: None,
            player,
            elapsed_moves: 0,
            survivor: None,
            base_speed: None,
            imported_effects: None,
            imported_climate: None,
            native_modifiers: None,
            native_avatar_id: None,
            training: None,
            needs: None,
            senses: None,
            settlement: None,
            environment: None,
            traps: None,
            radiation_gear: false,
            filter_gear: false,
            rescue_dogs: false,
            animal_followers: false,
            pet_leashes: false,
            pet_orders: false,
            pet_push: false,
            pet_bags: false,
            pet_storage: false,
            pet_stash: false,
            native_stash: None,
            pet_stash_activity: None,
            animal_work: None,
            pet_stairs: false,
            pet_armor: None,
            pet_feeding: None,
            pet_play: None,
            pet_training: None,
            native_pet_activity: None,
            native_pet_morale: None,
            shield_gear: false,
            gun_mods_enabled: false,
            fist_gear: false,
            advanced_gun_mods: false,
            burst_fire: false,
            gun_reliability: false,
            gun_wear: false,
            mobility: None,
            mounts: None,
            tactics: None,
            lifecycle: None,
            timed_events: Default::default(),
            backlog: Default::default(),
            vitamins: Default::default(),
            arts: None,
            magic: None,
            bionics: None,
            mutations: None,
            running: false,
            stopped_running: false,
            peeked: None,
            peeked_edge: None,
            distance: Distance::default(),
            zombies: Vec::new(),
            airborne: None,
            throw_aim: None,
            facing: None,
            face_left: false,
            overmap_hordes: Vec::new(),
            ledger_clock: None,
            drop_rolls: Random(0),
            unplaced_monsters: 0,
            hp: PLAYER_MAX_HP,
            injuries: None,
            last_treated: None,
            kills: 0,
            damage_taken: 0,
            collapse: None,
            struck: None,
            blocked_damage: 0,
            moves_charged: 0,
            failed_drag: None,
            drag: None,
            last_hit: None,
            damage_dealt: 0,
            suffer_delay: 0,
            dose_notes: Vec::new(),
            device_notes: Vec::new(),
            shield_note: None,
            last_dose_refusal: None,
            last_door_nudge: None,
            last_target: None,
            manual_pickup: false,
            dangerous_pickups: false,
            charger: None,
            items: items::Items::default(),
            last_pickups: Vec::new(),
            last_pickup_blocked: false,
            last_drop: None,
            haul_report: None,
            haul_rest: None,
            disturbed: None,
            own_pickups: Vec::new(),
            healed: 0,
            combat: Random(0),
            combat_rules: None,
            ranged: None,
            hit_rolls: Random(HIT_SEED),
            wear_rolls: Random(WEAR_SEED),
            shield_rolls: Random(SHIELD_SEED),
            injury_rolls: Random(INJURY_SEED),
            weapon_wear: WeaponWear::default(),
            last_weapon_wear: None,
            last_rust: Vec::new(),
            blast_sights: Vec::new(),
            bomb_cries: Vec::new(),
            pulse_drained: false,
            news: Vec::new(),
            unsaved: None,
            slime_hits: Vec::new(),
            rising: None,
            faded: Vec::new(),
            world_topology_epoch: 0,
            sound_epoch: 0,
            sight_epoch: 0,
            parallel_opts: None,
        })
    }

    pub fn map(&self) -> &Map<'a> {
        &self.map
    }

    pub fn player(&self) -> Point {
        self.player
    }

    pub fn elapsed_moves(&self) -> u64 {
        self.elapsed_moves
    }

    /// Legacy health or, with injuries, the lower of head and torso health
    /// as a percentage rounded up. Only a fatal wound returns zero.
    pub fn hp(&self) -> u16 {
        self.hp
    }

    pub fn kills(&self) -> u32 {
        self.kills
    }

    /// Actual health lost during the last player action, summed across attackers.
    pub fn damage_taken(&self) -> u16 {
        self.damage_taken
    }

    /// Moves that the last action was charged, before the speed of the
    /// survivor turned them into time. Activities and waits charge none.
    pub fn moves_charged(&self) -> u32 {
        self.moves_charged
    }

    /// Damage stopped by armor across all hits during the last action.
    pub fn blocked_damage(&self) -> u16 {
        self.blocked_damage
    }

    /// Last body part struck during this action, even if armor absorbed all damage.
    pub fn last_hit_part(&self) -> Option<BodyPart> {
        self.last_hit.map(|(part, _)| part)
    }

    /// Damage prevented on that single hit, independent of earlier attacks in this action.
    pub fn last_hit_blocked(&self) -> u16 {
        self.last_hit.map_or(0, |(_, blocked)| blocked)
    }

    /// Actual damage dealt by the player's last strike, excluding overkill.
    pub fn damage_dealt(&self) -> u16 {
        self.damage_dealt
    }

    /// The enemy struck on this action, including one removed by a killing blow.
    pub fn last_target(&self) -> Option<ZombieKind<'a>> {
        self.last_target
    }

    pub fn zombies(&self) -> &[Zombie<'a>] {
        self.monsters()
    }

    /// Living actors in their deterministic turn order.
    pub fn monsters(&self) -> &[Monster<'a>] {
        &self.zombies
    }

    /// Combat randomness is independent of terrain generation and the order of visits.
    pub fn seed_combat(&mut self, seed: u64) {
        self.combat = Random(seed);
        if self.combat_enabled() {
            self.combat_rules = Some(combat::CombatState::new(seed));
        }
        if let Some(ranged) = &mut self.ranged {
            ranged.reseed(seed);
        }
        if let Some(needs) = &mut self.needs {
            needs.reseed(seed);
        }
        self.drop_rolls = Random(seed);
        self.hit_rolls = Random(seed ^ HIT_SEED);
        self.wear_rolls = Random(seed ^ WEAR_SEED);
        self.shield_rolls = Random(seed ^ SHIELD_SEED);
        self.injury_rolls = Random(seed ^ INJURY_SEED);
    }

    pub fn spawn_zombie(&mut self, position: Point, stats: ZombieStats) -> Result<()> {
        self.spawn(position, ZombieKind::Basic, stats)
    }

    /// Spawn the selected monster with the map catalog's combat stats.
    pub fn spawn_enemy(&mut self, position: Point, kind: ZombieKind<'a>) -> Result<()> {
        if let ZombieKind::Dynamic(id) = kind {
            return self.spawn_monster(position, id);
        }
        let stats = self
            .map
            .catalog()
            .zombie_stats(kind)
            .with_context(|| format!("missing {} definition", kind.id()))?;
        self.spawn(position, kind, stats)
    }

    fn spawn(&mut self, position: Point, kind: ZombieKind<'a>, stats: ZombieStats) -> Result<()> {
        stats.validate()?;
        let actor = Monster::new(self.next_monster_slot(), position, kind, stats);
        self.insert_monster(actor, false).map(drop)
    }

    fn insert_monster(&mut self, actor: Monster<'a>, ridden: bool) -> Result<usize> {
        let footing = self.map.standing_cost(actor.position).is_some();
        self.insert_monster_at(actor, ridden, footing)
    }

    /// An import can place a monster on a square where none can spawn.
    fn insert_monster_at(
        &mut self,
        actor: Monster<'a>,
        ridden: bool,
        footing: bool,
    ) -> Result<usize> {
        let position = actor.position;
        let kind = actor.kind;
        ensure!(
            self.map
                .catalog()
                .spawn_enabled(crate::SpawnKind::Monster, kind.id()),
            "excluded monster {}",
            kind.id()
        );
        ensure!(footing, "invalid zombie position {position:?}");
        ensure!(
            (self.player == position) == ridden
                && self.npc_at(position).is_none()
                && self.vehicle_at(position).is_none()
                && self.zombies.iter().all(|z| z.position != position),
            "occupied zombie position {position:?}"
        );
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Monster(kind.id(), false))?;
        // Ordinary spawns can arrive after a high-slot pet, deployment
        // or split. Keep turn order stable for every lookup by spawn id.
        let index = self
            .zombies
            .partition_point(|m| m.spawn_index < actor.spawn_index);
        self.zombies.insert(index, actor);
        Ok(index)
    }

    /// Simulate a terrain-only route without fighting or moving enemies in the live world.
    pub fn navigation_copy(&self) -> Self {
        let ridden = self.ridden_slot();
        let zombies = ridden
            .and_then(|slot| self.zombies.iter().find(|m| m.spawn_index == slot).cloned())
            .into_iter()
            .collect();
        let traps = self.traps.as_ref().map(|state| {
            let mut preview = state.clone();
            preview.preview();
            preview
        });
        Self {
            map: self.map.clone(),
            zones: self.zones.clone(),
            wave: self.wave,
            caught: self.caught.clone(),
            spectacle: self.spectacle.clone(),
            cataclysm: self.cataclysm,
            loot_zones: self.loot_zones.clone(),
            features: self.features.clone_for_navigation(),
            carriers: self.carriers.clone(),
            drop_states: self.drop_states.clone(),
            terminal_page: self.terminal_page.clone(),
            community: None,
            fleet: self.fleet.clone(),
            lua_stats: self.lua_stats,
            #[cfg(feature = "lua")]
            lua_session: self.lua_session.clone(),
            lua_import: self.lua_import.clone(),
            player: self.player,
            elapsed_moves: self.elapsed_moves,
            survivor: self.survivor,
            base_speed: self.base_speed,
            imported_effects: self.imported_effects,
            imported_climate: self.imported_climate,
            native_modifiers: self.native_modifiers.clone(),
            native_avatar_id: self.native_avatar_id,
            training: self.training.clone(),
            needs: self.needs.clone(),
            senses: None,
            settlement: self.settlement.clone(),
            environment: self.environment.clone(),
            traps,
            radiation_gear: self.radiation_gear,
            filter_gear: self.filter_gear,
            rescue_dogs: self.rescue_dogs,
            animal_followers: self.animal_followers,
            pet_leashes: self.pet_leashes,
            pet_orders: self.pet_orders,
            pet_push: self.pet_push,
            pet_bags: self.pet_bags,
            pet_storage: self.pet_storage,
            pet_stash: self.pet_stash,
            native_stash: self.native_stash.clone(),
            pet_stash_activity: self.pet_stash_activity.clone(),
            animal_work: self.animal_work,
            pet_stairs: self.pet_stairs,
            pet_armor: self.pet_armor,
            pet_feeding: self.pet_feeding,
            pet_play: self.pet_play,
            pet_training: self.pet_training,
            native_pet_activity: self.native_pet_activity,
            native_pet_morale: self.native_pet_morale,
            shield_gear: self.shield_gear,
            gun_mods_enabled: self.gun_mods_enabled,
            fist_gear: self.fist_gear,
            advanced_gun_mods: self.advanced_gun_mods,
            burst_fire: self.burst_fire,
            gun_reliability: self.gun_reliability,
            gun_wear: self.gun_wear,
            mobility: self.mobility.clone(),
            mounts: self.mounts,
            tactics: self.tactics.clone(),
            lifecycle: self.lifecycle.clone(),
            timed_events: Default::default(),
            backlog: Default::default(),
            vitamins: self.vitamins.clone(),
            arts: self.arts.clone(),
            magic: self.magic.clone(),
            bionics: self.bionics.clone(),
            mutations: self.mutations.clone(),
            running: self.running,
            stopped_running: self.stopped_running,
            peeked: self.peeked,
            peeked_edge: self.peeked_edge,
            distance: self.distance,
            zombies,
            airborne: self.airborne,
            throw_aim: self.throw_aim,
            facing: self.facing,
            face_left: self.face_left,
            overmap_hordes: Vec::new(),
            ledger_clock: self.ledger_clock,
            drop_rolls: self.drop_rolls,
            unplaced_monsters: self.unplaced_monsters,
            hp: self.hp,
            suffer_delay: self.suffer_delay,
            dose_notes: self.dose_notes.clone(),
            device_notes: self.device_notes.clone(),
            shield_note: self.shield_note,
            last_dose_refusal: self.last_dose_refusal,
            last_door_nudge: self.last_door_nudge,
            injuries: self.injuries.clone(),
            last_treated: self.last_treated,
            kills: self.kills,
            damage_taken: self.damage_taken,
            collapse: self.collapse,
            struck: self.struck.clone(),
            blocked_damage: self.blocked_damage,
            moves_charged: self.moves_charged,
            failed_drag: self.failed_drag.clone(),
            drag: self.drag.clone(),
            last_hit: self.last_hit,
            damage_dealt: self.damage_dealt,
            last_target: self.last_target,
            manual_pickup: self.manual_pickup,
            dangerous_pickups: self.dangerous_pickups,
            charger: self.charger,
            items: self.items.clone(),
            last_pickups: self.last_pickups.clone(),
            last_pickup_blocked: self.last_pickup_blocked,
            last_drop: self.last_drop,
            haul_report: self.haul_report,
            haul_rest: self.haul_rest.clone(),
            disturbed: self.disturbed.clone(),
            own_pickups: self.own_pickups.clone(),
            healed: self.healed,
            combat: self.combat,
            combat_rules: self.combat_rules.clone(),
            ranged: self.ranged.clone(),
            hit_rolls: self.hit_rolls,
            wear_rolls: self.wear_rolls,
            shield_rolls: self.shield_rolls,
            injury_rolls: self.injury_rolls,
            weapon_wear: self.weapon_wear,
            last_weapon_wear: self.last_weapon_wear,
            last_rust: self.last_rust.clone(),
            blast_sights: self.blast_sights.clone(),
            bomb_cries: self.bomb_cries.clone(),
            pulse_drained: self.pulse_drained,
            news: self.news.clone(),
            unsaved: self.unsaved.clone(),
            slime_hits: self.slime_hits.clone(),
            rising: self.rising,
            faded: self.faded.clone(),
            world_topology_epoch: 0,
            sound_epoch: 0,
            sight_epoch: 0,
            parallel_opts: None,
        }
    }

    /// Monotonic epoch combining map cell/passage edits and active-zone trap/vehicle updates.
    pub fn map_topology_epoch(&self) -> u64 {
        self.map
            .topology_epoch()
            .wrapping_add(self.world_topology_epoch)
    }

    pub(in crate::world) fn topology_epoch_pair(&self) -> (u64, u64) {
        (self.map.topology_epoch(), self.world_topology_epoch)
    }

    /// Monotonic epoch bumped whenever an active-zone sound is recorded.
    pub fn sound_epoch(&self) -> u64 {
        self.sound_epoch
    }

    pub fn sight_epoch(&self) -> u64 {
        self.sight_epoch
    }

    pub(in crate::world) fn bump_topology_epoch(&mut self) {
        self.world_topology_epoch = self.world_topology_epoch.wrapping_add(1);
    }

    pub(in crate::world) fn bump_sound_epoch(&mut self) {
        self.sound_epoch = self.sound_epoch.wrapping_add(1);
    }

    pub(in crate::world) fn bump_sight_epoch(&mut self) {
        self.sight_epoch = self.sight_epoch.wrapping_add(1);
    }

    #[doc(hidden)]
    pub fn set_parallel_options(&mut self, opts: crate::parallel::Options) {
        self.parallel_opts = Some(opts);
    }

    pub(in crate::world) fn parallel_options(&self) -> crate::parallel::Options {
        self.parallel_opts
            .unwrap_or_else(|| crate::parallel::Options::new(crate::parallel::PoolKind::Turn))
    }

    /// Manual survival play enforces carrying limits. Automatic pickup is the default.
    pub fn set_manual_pickup(&mut self, enabled: bool) {
        self.manual_pickup = enabled;
    }

    pub fn manual_pickup(&self) -> bool {
        self.manual_pickup
    }

    /// Allow a manual survivor to exceed safe weight up to BN's dangerous pickup limit.
    pub fn set_dangerous_pickups(&mut self, enabled: bool) {
        self.dangerous_pickups = enabled;
    }

    pub fn dangerous_pickups(&self) -> bool {
        self.dangerous_pickups
    }

    /// A failed action replaces the previous feedback even when restoring
    /// an old checkpoint whose pickup rules have since changed.
    pub fn clear_action_feedback(&mut self) {
        self.clear_sleep_feedback();
        self.clear_mount_fear_feedback();
        self.clear_heal_notices();
        self.clear_rolled();
        if let Some(state) = &mut self.traps {
            state.clear();
        }
        if let Some(a) = &mut self.arts {
            a.last_counter = None;
        }
        if let Some(t) = &mut self.tactics {
            t.last = None;
            t.last_attacker = None;
            t.notices.clear();
        }
        if let Some(state) = &mut self.combat_rules {
            state.report = None;
            state.times = Default::default();
        }
        if let Some(training) = &mut self.training {
            training.gains.clear();
        }
        if let Some(community) = &mut self.community {
            community.deeds.clear();
        }
        if let Some(life) = &mut self.lifecycle {
            life.clear_flames();
        }
        if let Some(state) = &mut self.ranged {
            state.report = None;
            state.toll = None;
            state.gun_event = None;
        }
        self.forget_shoves();
        self.terminal_page = None;
        self.last_weapon_wear = None;
        self.last_rust.clear();
        self.blast_sights.clear();
        self.bomb_cries.clear();
        self.pulse_drained = false;
        self.rising = None;
        self.damage_dealt = 0;
        self.last_target = None;
        self.forget_spectacle();
        self.damage_taken = 0;
        self.collapse = None;
        self.struck = None;
        self.forget_environmental_harm();
        self.blocked_damage = 0;
        self.moves_charged = 0;
        self.last_hit = None;
        self.last_pickups.clear();
        self.last_pickup_blocked = false;
        self.last_drop = None;
        self.haul_report = None;
        self.haul_rest = None;
        self.disturbed = None;
        self.own_pickups.clear();
        self.healed = 0;
        self.last_treated = None;
        self.stopped_running = false;
        self.features.broken_weapon = None;
        self.dose_notes.clear();
        self.device_notes.clear();
        self.shield_note = None;
        self.last_dose_refusal = None;
        self.last_door_nudge = None;
        self.peeked = None;
        self.peeked_edge = None;
    }

    /// Resolve the player action before advancing living monsters. Failed actions cost nothing.
    pub fn apply(&mut self, action: Action) -> Outcome {
        self.failed_drag = None;
        // Somebody else's thing needs the player's agreement first.
        if self.theft_question(action).is_some() && !self.theft_allowed() {
            return Outcome::Blocked;
        }
        let theft = self.theft_stake(action);
        let before = self.elapsed_moves;
        let outcome = match action {
            // The keys of a remote control go to its car, not to a held one.
            Action::Step(dir)
                if self.vehicle_grab().is_some() && self.rc_controller().is_none() =>
            {
                self.grabbed_step(dir)
            }
            Action::Step(dir)
                if self.held_furniture().is_some() && self.rc_controller().is_none() =>
            {
                self.furniture_step(dir)
            }
            _ => self.apply_action(action, true),
        };
        if let Action::Step(dir) | Action::Open(dir) | Action::Close(dir) = action {
            // A refused action that spends nothing must leave facing untouched.
            if outcome != Outcome::Blocked || self.elapsed_moves > before {
                self.set_facing(dir);
            }
        }
        self.settle_vehicle_grab();
        self.settle_furniture_grip();
        self.minirose_dead_mans_switch();
        if let Some(stake) = theft.filter(|_| self.elapsed_moves > before) {
            self.after_theft(stake);
        }
        self.forget_consent();
        outcome
    }

    fn apply_action(&mut self, action: Action, explicit_wait: bool) -> Outcome {
        if self.hp == 0 {
            return Outcome::Blocked;
        }
        #[cfg(feature = "lua")]
        let previous_gear = self.lua_previous_gear(action);
        #[cfg(feature = "lua")]
        if !self.allow_lua_item(action) {
            return Outcome::Blocked;
        }
        self.clear_action_feedback();
        if self.mutation_powered("SHELL2")
            && matches!(
                action,
                Action::Step(_)
                    | Action::Reach(_)
                    | Action::ReachAt { .. }
                    | Action::ReachOffset { .. }
                    | Action::Hurl { .. }
                    | Action::Open(_)
                    | Action::OpenHere
                    | Action::Close(_)
                    | Action::Shoot(_)
                    | Action::Aim(_)
                    | Action::AimedShot { .. }
                    | Action::AimedShotAtResident { .. }
                    | Action::Throw { .. }
                    | Action::ToggleRun
            )
        {
            return Outcome::Blocked;
        }
        let load = self.load();
        // A point-blank blast can change pain during this action. Apply the
        // speed shown in its preview and use new injuries on the next action.
        let speed = self.speed_with_load(load);
        let mut cost = MOVES_PER_TURN;
        let mut silent = false;
        let struggle = (self.webbed() > 0 || self.mount_webbed() > 0)
            && matches!(action, Action::Step(_) | Action::Hurl { .. } | Action::Wait);
        let mut haul_from = None;
        let result = match action {
            Action::Step(_) | Action::Hurl { .. } if self.knocked_down() => {
                self.try_stand();
                Outcome::Waited
            }
            // BN's movement keys drive the car under remote control.
            Action::Step(direction) if self.rc_controller().is_some() => {
                cost = self.drive_controlled_car(direction);
                silent = true;
                Outcome::Waited
            }
            _ if struggle => {
                self.struggle_web();
                Outcome::Waited
            }
            Action::Wait => {
                if explicit_wait && self.grabbed() && self.scenario_origin().is_some() {
                    self.try_escape_grab();
                }
                Outcome::Waited
            }
            Action::ToggleLight => match self.toggle_light() {
                Ok(light) => light,
                Err(reason) => return reason,
            },
            Action::Shout => {
                if !self.senses_enabled() {
                    return Outcome::Blocked;
                }
                Outcome::Shouted
            }
            Action::AimedShot { target, aim } => return self.aim_and_fire(target, aim, None),
            Action::AimedShotAtResident {
                target,
                aim,
                resident,
            } => return self.aim_and_fire(target, aim, Some(resident)),
            Action::Aim(_)
            | Action::Shoot(_)
            | Action::Throw { .. }
            | Action::Reload
            | Action::InstallGunMod(_)
            | Action::InstallWithKit(..)
            | Action::RemoveGunMod(_)
            | Action::Unload => match self.ranged_action(action) {
                Ok((outcome, moves)) => {
                    cost = moves;
                    outcome
                }
                Err(reason) => return reason,
            },
            Action::ToggleRun => return self.toggle_run(),
            Action::ToggleGear(item) => {
                let moves = self.shortcut_id(item).ok();
                if let Some(id) = moves {
                    self.gather_for(id, self.gear_change(id));
                }
                let moves = moves.and_then(|id| self.hand_moves(id, self.gear_change(id)));
                cost = moves.unwrap_or(cost);
                self.toggle_gear(item)
            }
            Action::Wield(id) => {
                self.gather_for(id, self.wield_change(id));
                cost = self.hand_moves(id, self.wield_change(id)).unwrap_or(cost);
                self.wield_any(id)
            }
            Action::Wear(id) => self.wear_from_hand(id, &mut cost),
            Action::ToggleInstance(id) => {
                if let Some(moves) = self.splint_moves(id) {
                    cost = if self.splints().iter().any(|&(worn, _)| worn == id) {
                        SPLINT_OFF_MOVES
                    } else {
                        moves
                    };
                }
                cost = self.dive_tank_change_moves(id).unwrap_or(cost);
                self.gather_for(id, self.gear_change(id));
                cost = self.hand_moves(id, self.gear_change(id)).unwrap_or(cost);
                self.toggle_instance(id)
            }
            Action::SetShieldSide(id, side) => {
                cost = 250;
                self.set_shield_side(id, side)
            }
            Action::Pickup(id) => self.pickup(id),
            Action::EquipPickup(id, gear) => self.equip_pickup(id, gear, &mut cost),
            Action::Consume(id) | Action::ConsumeAnyway(id) => {
                cost = self.food(id).map_or(250, |f| self.consume_moves(f.kind));
                match self.consume_food(id, matches!(action, Action::ConsumeAnyway(_))) {
                    Ok(item) => Outcome::Consumed(item),
                    Err(reason) => {
                        if reason == Outcome::DoseRefused {
                            self.last_dose_refusal =
                                self.food(id).map(|f| f.kind).zip(self.dose_refusal(id));
                        }
                        return reason;
                    }
                }
            }
            Action::Sleep(moves) | Action::TrySleep { moves, .. } => {
                let nearby = match action {
                    Action::TrySleep { ignore_near, .. } if self.in_wave(gates::WORK_ASKS) => {
                        sleep::Nearby::watch(ignore_near)
                    }
                    _ => sleep::Nearby::Stop,
                };
                return if self.sleep_with(moves, nearby).is_ok() {
                    Outcome::Slept
                } else {
                    Outcome::Blocked
                };
            }
            Action::Charge { id, amount } | Action::Discharge { id, amount } => {
                let charge = matches!(action, Action::Charge { .. });
                match self.change_battery(id, amount, charge) {
                    Ok(changed) => changed,
                    Err(reason) => return reason,
                }
            }
            Action::Pour { from, to } => match self.pour(from, to) {
                Ok(liquid) => Outcome::Poured(liquid),
                Err(reason) => return reason,
            },
            Action::Drop {
                id,
                count,
                position,
            } => {
                cost = match self.drop_cost(id, count) {
                    Ok(moves) => moves,
                    Err(reason) => return reason,
                };
                self.drop_on_purpose(id, count, position)
            }
            Action::DropCharges {
                id,
                count,
                position,
            } => {
                cost = match self.drop_charge_cost(id, count, position) {
                    Ok(moves) => moves,
                    Err(reason) => return reason,
                };
                let Ok(part) = self.divide_pack(id, u32::from(count)) else {
                    return Outcome::Blocked;
                };
                let outcome = self.drop_on_purpose(part, 1, position);
                if matches!(outcome, Outcome::Dropped(_)) {
                    // As in advanced inventory, merge matching loose rounds on the square.
                    self.settle_overflowing(position, &[part], false);
                }
                outcome
            }
            Action::Treat(part) => {
                cost = match self.treat(Some(part)) {
                    Ok(moves) => moves,
                    Err(reason) => return reason,
                };
                Outcome::Bandaged
            }
            Action::Bandage if self.injuries.is_some() => {
                cost = match self.treat(None) {
                    Ok(moves) => moves,
                    Err(reason) => return reason,
                };
                Outcome::Bandaged
            }
            Action::Bandage => {
                let Some(stats) = self.bandage_stats() else {
                    return Outcome::NoBandage;
                };
                if self.count(Item::Bandage) == 0 {
                    return Outcome::NoBandage;
                }
                if self.hp == PLAYER_MAX_HP {
                    return Outcome::FullHealth;
                }
                self.consume(Item::Bandage);
                self.healed = stats.healing().min(PLAYER_MAX_HP - self.hp);
                self.happened(Happening::Healed {
                    amount: self.healed.into(),
                });
                self.hp += self.healed;
                cost = stats.move_cost;
                Outcome::Bandaged
            }
            Action::Hurl { target, toward } => {
                let index = match self.hurl_target(target, toward) {
                    Ok(index) => index,
                    Err(refused) => return refused,
                };
                cost = self.attack_cost();
                self.throw_aim = Some(toward);
                let result = self.strike(index, &mut cost, false);
                self.throw_aim = None;
                result
            }
            Action::Reach(direction) => {
                let Some(index) = self.reach_target(direction) else {
                    return Outcome::NoTarget;
                };
                cost = self.attack_cost();
                self.strike(index, &mut cost, true)
            }
            Action::ReachAt { target, resident } => {
                match self.reach_attack(target, resident, &mut cost) {
                    refused @ (Outcome::NoTarget | Outcome::OutOfRange) => return refused,
                    outcome => outcome,
                }
            }
            Action::ReachOffset { offset, resident } => {
                match self.reach_attack_offset(offset, resident, &mut cost) {
                    refused @ (Outcome::NoTarget | Outcome::OutOfRange) => return refused,
                    outcome => outcome,
                }
            }
            Action::Step(direction) if self.scenario_melee_target(direction) => {
                cost = self.attack_cost();
                self.strike_across_edge(direction, &mut cost)
            }
            Action::OpenHere => {
                let here = self.player;
                if !self.can_operate_door(here, true) {
                    return Outcome::Blocked;
                }
                if self.vehicle_at(here).is_some() {
                    if !self.use_vehicle_door(here, here, true) {
                        return Outcome::Blocked;
                    }
                    silent = true;
                    cost = vehicles::OPEN_MOVES;
                } else if !self.map.change_door(here, true) {
                    return Outcome::Blocked;
                }
                Outcome::Opened
            }
            Action::Step(direction) | Action::Open(direction) | Action::Close(direction)
                if self.scenario_origin().is_some()
                    && self
                        .player
                        .neighbor(direction)
                        .and_then(|p| self.map.at(p))
                        .is_none() =>
            {
                let open = !matches!(action, Action::Close(_));
                let Some(moves) =
                    self.operate_neighbor_door(direction, open, matches!(action, Action::Step(_)))
                else {
                    return Outcome::Blocked;
                };
                cost = moves;
                if open {
                    Outcome::Opened
                } else {
                    Outcome::Closed
                }
            }
            Action::Step(direction) | Action::Open(direction) | Action::Close(direction) => {
                let Some(target) = self.player.neighbor(direction) else {
                    return Outcome::Blocked;
                };
                // A vehicle square is shut to walkers without vehicle doors.
                // From a seat the doors can be worked, nothing else.
                let doors = self.in_wave(gates::VEH_ACCESS_DOORS);
                let car = self.vehicle_at(target).is_some();
                let walking = matches!(action, Action::Step(_));
                if walking && self.nyctophobia_blocks_move(target, self.running) {
                    return Outcome::Blocked;
                }
                // A rider walks from mount to mount, see `vehicles::seats`.
                let aboard = (walking && self.rider()).then(|| self.rider_step(target));
                if self.boarded_vehicle().is_some() && (!doors || walking && aboard.is_none())
                    || car && !doors
                    || aboard.is_none() && walking && self.vehicle_wall(self.player, target)
                {
                    return Outcome::Blocked;
                }
                let walk = match aboard {
                    None | Some(RiderStep::Attack) => None,
                    Some(RiderStep::Refused(_)) => return Outcome::Blocked,
                    Some(RiderStep::Afoot) => {
                        return self.leave_seat(|w| w.apply_action(action, explicit_wait))
                    }
                    Some(RiderStep::Door) => Some(None),
                    Some(RiderStep::Walk(moves)) => Some(Some(moves)),
                };
                let npc = self.npc_at(target);
                if let Some(Some(moves)) = walk {
                    cost = moves;
                    self.move_aboard(target);
                    Outcome::Moved
                } else if walk == Some(None) {
                    if !self.use_vehicle_door(self.player, target, true) {
                        return Outcome::Blocked;
                    }
                    silent = true;
                    cost = vehicles::OPEN_MOVES;
                    Outcome::Opened
                } else if let Some(floor) = self.ramp_exit(target).filter(|_| walking && !car) {
                    let Some(moves) = self.ramp_walk(&floor, target) else {
                        return Outcome::Blocked;
                    };
                    cost = moves;
                    Outcome::Moved
                } else if car && !matches!(action, Action::Step(_)) {
                    // Opening does not ask who stands there. Nothing reaches
                    // the ground below a vehicle.
                    let open = matches!(action, Action::Open(_));
                    if !self.use_vehicle_door(self.player, target, open) {
                        return Outcome::Blocked;
                    }
                    silent = true;
                    if open {
                        cost = vehicles::OPEN_MOVES;
                        Outcome::Opened
                    } else {
                        cost = vehicles::CLOSE_MOVES;
                        Outcome::Closed
                    }
                } else if npc.is_some() && !matches!(action, Action::Step(_)) {
                    return Outcome::Blocked;
                } else if npc.is_some_and(|n| n.hostile) {
                    if !self.mount_powered() {
                        return Outcome::Blocked;
                    }
                    cost = self.attack_cost();
                    self.strike_npc(target, &mut cost)
                } else if (npc.is_some() && self.swimming())
                    || (walking && self.fixed_friend(direction).is_some())
                {
                    // Do not strand a companion in deep water or move a fixed friend.
                    return Outcome::Blocked;
                } else if let Some(index) = self
                    .zombies
                    .iter()
                    .position(|z| z.position == target && !(walking && self.befriended(z)))
                {
                    if !matches!(action, Action::Step(_)) {
                        return Outcome::Blocked;
                    }
                    cost = self.attack_cost();
                    self.strike(index, &mut cost, false)
                } else {
                    // BN resolves encounters before testing a frightened
                    // mount. A refusal still spends twenty rider moves.
                    if matches!(action, Action::Step(_))
                        && npc.is_none()
                        && !self.mount_will_move(target)
                    {
                        self.refuse_mounted_step();
                        self.advance_clock(
                            Outcome::Waited,
                            20,
                            movement::elapsed_at_speed(20, speed),
                            load,
                        );
                        return Outcome::Blocked;
                    }
                    let step = if doors {
                        self.walk_cost(self.player, target)
                    } else {
                        self.map.step_cost(self.player, target, self.distance)
                    };
                    // A walk into a closed door or curtain opens it first.
                    let ahead = car && self.door_ahead(self.player, target);
                    match (action, step) {
                        (Action::Step(_), _) if ahead => {
                            if !self.use_vehicle_door(self.player, target, true) {
                                return Outcome::Blocked;
                            }
                            silent = true;
                            cost = vehicles::OPEN_MOVES;
                            Outcome::Opened
                        }
                        (Action::Step(_), Some(moves)) => {
                            if !self.can_ride_to(target) || (self.is_riding() && npc.is_some()) {
                                return Outcome::Blocked;
                            }
                            if self.grabbed() && self.scenario_origin().is_none() {
                                return Outcome::Blocked;
                            }
                            #[cfg(feature = "lua")]
                            if !self.lua_try_move_player(self.player, target, false) {
                                return Outcome::Blocked;
                            }
                            if self.grabbed() && !self.try_escape_grab() {
                                return self.apply_action(Action::Wait, false);
                            }
                            let diagonal = self.player.x != target.x && self.player.y != target.y;
                            cost = self.step_moves(target, moves, diagonal);
                            if !self.displace_friend(target) {
                                self.reset_aim();
                                let elapsed = movement::elapsed_at_speed(cost, speed);
                                self.advance_clock(Outcome::Waited, cost, elapsed, load);
                                return Outcome::Blocked;
                            }
                            self.yield_square(target);
                            self.spend_mech_power(self.mech_step_cost());
                            haul_from = self.haul_step(target);
                            let (from, gait) = (self.elevation(), self.move_gait());
                            self.arrive(target);
                            self.moved_to(from, gait);
                            self.slip_on_fields();
                            cost = cost.saturating_add(self.auto_mop_on_walk(gait));
                            cost = cost.saturating_add(self.trap_delay());
                            Outcome::Moved
                        }
                        _ if car => return Outcome::Blocked,
                        (Action::Close(_), _) if self.may_open(target, self.player) => {
                            let Some(moves) = self.close_map_door(target) else {
                                return Outcome::Blocked;
                            };
                            cost = moves;
                            Outcome::Closed
                        }
                        (Action::Step(_) | Action::Open(_), _)
                            if (matches!(action, Action::Open(_))
                                || self.map.at(target).is_some_and(Cell::can_bump_open))
                                && self.may_open(target, self.player)
                                && self.map.change_door(target, true) =>
                        {
                            Outcome::Opened
                        }
                        _ => return Outcome::Blocked,
                    }
                }
            }
        };
        if matches!(
            result,
            Outcome::MissingGear(_)
                | Outcome::Blocked
                | Outcome::NoStorage
                | Outcome::TooHeavy
                | Outcome::HandsBusy
                | Outcome::NeedsContainer
        ) {
            return result;
        }
        if !matches!(
            result,
            Outcome::Aimed | Outcome::Fired | Outcome::Misfire | Outcome::Waited
        ) {
            self.reset_aim();
        }
        if result == Outcome::Missed && !self.martial_selection_enabled() && !self.piloting_mech() {
            cost = cost.saturating_add(self.stumble_cost());
        }
        // Stamina burns for the walk alone. The furniture has its own price.
        let effort = if result == Outcome::Moved {
            self.finish_drag()
        } else {
            0
        };
        let elapsed = movement::elapsed_at_speed(cost.saturating_add(effort), speed);
        if explicit_wait && action == Action::Wait && !struggle {
            self.search_traps();
            self.beat_out_flames();
            let now = self.elapsed_moves;
            self.trigger_buffs(
                crate::catalog::BuffEvent::Pause,
                now,
                now.saturating_add(u64::from(elapsed)),
            );
        }
        #[cfg(feature = "lua")]
        self.lua_after_item(action, result, previous_gear);
        // BN's vehicle doors make no noise that anything hears.
        self.advance_action_clock(
            if silent { Outcome::Waited } else { result },
            cost,
            elapsed,
            load,
            matches!(
                action,
                Action::Reach(_) | Action::ReachAt { .. } | Action::ReachOffset { .. }
            ),
        );
        self.moves_charged = self.moves_charged.saturating_add(effort);
        if let Some(old) = haul_from {
            self.follow_haul(old);
        }
        result
    }

    pub(super) fn advance_clock(&mut self, result: Outcome, cost: u32, elapsed: u32, load: Load) {
        self.advance_action_clock(result, cost, elapsed, load, false);
    }

    fn advance_action_clock(
        &mut self,
        result: Outcome,
        cost: u32,
        elapsed: u32,
        load: Load,
        reach: bool,
    ) {
        self.note_overburden(load);
        let elapsed = self.thaw(elapsed);
        let elapsed = self.spend_magic_bonus_moves(elapsed);
        self.moves_charged = self.moves_charged.saturating_add(cost);
        let start = self.elapsed_moves;
        self.ledger_clock = Some(start);
        self.begin_action_sound();
        self.tend_fuses();
        // ACT_STASH cannot be put on the backlog. Continuing the activity
        // temporarily takes its cursor out while the world clock advances.
        if elapsed > 0 {
            self.interrupt_pet_stash();
            self.interrupt_animal_work();
        }
        if result == Outcome::Moved && self.boarded_vehicle().is_none() {
            self.trigger_buffs(
                crate::catalog::BuffEvent::Move,
                start,
                start.saturating_add(u64::from(elapsed)),
            );
        }
        self.action_stimulus(result);
        let previous_turn = start / u64::from(MOVES_PER_TURN);
        self.elapsed_moves = self.elapsed_moves.saturating_add(u64::from(elapsed));
        self.advance_mech_cells(start);
        self.advance_food_temperature(start);
        let timed_deaths = self.death_spawns_enabled();
        if !timed_deaths {
            self.advance_corpse_decay(start);
        }
        let turns = self.elapsed_moves / u64::from(MOVES_PER_TURN) - previous_turn;
        self.regenerate_mana(turns);
        self.advance_bionics(result, turns);
        self.recharge_from_ups(turns);
        self.advance_mutation_powers(start);
        #[cfg(feature = "lua")]
        self.lua_item_ticks(turns);
        let per_turn_stamina = self.advance_stamina(result, cost, turns, load, reach);
        #[cfg(feature = "lua")]
        self.lua_rpg_clock(start);
        // The breaking blow still uses the weapon's original damage, time,
        // weight and stamina cost. Only later attacks are made bare-handed.
        if matches!(result, Outcome::Hit | Outcome::Killed) {
            self.after_blow(
                reach,
                reach || !self.force_unarmed(),
                result == Outcome::Hit,
            );
        }
        if self.hp > 0
            && (!self.zombies.is_empty()
                || self.injuries.is_some()
                || self.has_active_npcs()
                || self.has_parked_lead()
                || self.has_edge_attackers())
        {
            self.advance_zombies(elapsed);
        }
        // An active map without any creature skips the turn loop.
        self.advance_offscreen(self.elapsed_moves);
        if timed_deaths {
            // A body created during the action ages only since the fatal hit.
            self.advance_corpse_decay(start);
        }
        self.retire_buffs();
        self.use_oxygen(turns);
        self.advance_environment(start);
        self.advance_ablaze(start);
        self.retire_combat_conditions();
        self.advance_lifecycle(start, false);
        self.advance_hordes(start);
        self.advance_random_npcs(start);
        self.advance_timed_events(start);
        self.advance_intermittent_enchantments(start);
        self.advance_settlement(start);
        self.spend_lamp_power(elapsed);
        let symptom_delay = self.advance_needs(start, per_turn_stamina);
        self.advance_settlements(start);
        if self.vehicle_hazards_enabled() {
            self.release_dead_riders();
        }
        self.finish_vehicle_turn(start);
        self.advance_features(start);
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.damaged_soul_until.is_some())
        {
            self.refresh_soul();
        }
        self.advance_training(start, result);
        self.expire_spells(turns);
        self.end_imported_conjurations();
        self.tend_fuses();
        if (self.in_wave(gates::MAGIC_MANA_BONUSES) || self.rpg_traits_enabled())
            && self.magic_enabled()
        {
            self.clamp_mana();
        }
        #[cfg(feature = "lua")]
        self.lua_death();
        if self.hp == 0 {
            self.cancel_pursuits();
        }
        // After everything that can still kill a resident in this step.
        self.settle_residents();
        self.observe();
        #[cfg(feature = "lua")]
        self.lua_sync_mutations();
        // A normal action also pays for the interruption. Explicit waits
        // already account for world time, and work stops at the symptom.
        let fall_delay = self.take_mount_fall_delay();
        if self.hp > 0 && fall_delay > 0 {
            self.advance_clock(Outcome::Waited, 0, fall_delay, self.load());
        }
        // Sludge charges moves even where no symptom collects them.
        let symptom_delay = symptom_delay.saturating_add(std::mem::take(&mut self.suffer_delay));
        if cost != 0 && self.hp > 0 && symptom_delay > 0 {
            self.advance_clock(
                Outcome::Waited,
                0,
                self.elapsed_cost(symptom_delay),
                self.load(),
            );
        }
    }

    /// Last facing direction chosen by the survivor, if recorded (Wave 18+).
    pub fn facing(&self) -> Option<Direction> {
        self.facing
    }

    /// Whether the survivor's sprite should face left (Wave 18+).
    pub fn face_left(&self) -> bool {
        self.face_left
    }

    pub(in crate::world) fn set_facing(&mut self, dir: Direction) {
        if !self.in_wave(gates::SURVIVOR_FACING) {
            return;
        }
        self.facing = Some(dir);
        match dir {
            Direction::West | Direction::NorthWest | Direction::SouthWest => self.face_left = true,
            Direction::East | Direction::NorthEast | Direction::SouthEast => self.face_left = false,
            Direction::North | Direction::South => {}
        }
    }

    /// A reach attack stops at the first enemy and never opens doors or crosses obstacles.
    fn reach_target(&self, direction: Direction) -> Option<usize> {
        let reach = self.reach();
        if reach < 2 || (self.weapon_attacks_enabled() && self.boarded_vehicle().is_some()) {
            return None;
        }
        let doors = self.in_wave(gates::VEH_ACCESS_DOORS);
        let mut pos = self.player;
        for _ in 0..reach {
            let previous = pos;
            pos = pos.neighbor(direction)?;
            let car = self.vehicle_at(pos).is_some();
            let blocked = if doors {
                self.vehicle_wall(previous, pos) || self.vehicle_obstacle(pos)
            } else {
                car
            };
            if blocked || (self.weapon_attacks_enabled() && self.npc_at(pos).is_some()) {
                return None;
            }
            let cell = self.map.at(pos)?;
            if !car {
                cell.move_cost()?;
            }
            if let Some(index) = self.zombies.iter().position(|z| z.position == pos) {
                return Some(index);
            }
            // Like Map::sees, opacity hides squares beyond this one, not its occupant.
            if !cell.transparent() || self.vehicle_opaque(pos) && doors {
                return None;
            }
        }
        None
    }

    fn strike(&mut self, index: usize, cost: &mut u32, reach: bool) -> Outcome {
        if self.piloting_mech() {
            return self.mech_strike(index);
        }
        if self.combat_enabled() {
            return self.combat_strike(index, cost, reach);
        }
        let target_slot = self.zombies[index].spawn_index;
        let target_id = self.zombies[index].kind.id().to_owned();
        let damage = u32::from(self.attack_damage());
        let outcome = self.land_blow(index, mood::Culprit::Character, |world| {
            world.finish_strike(index, damage)
        });
        if outcome != Outcome::Blocked {
            self.lua_melee_attacked(
                Some(target_slot),
                "avatar",
                &target_id,
                outcome != Outcome::Missed,
            );
        }
        outcome
    }

    /// Enable BN `STATS_THROUGH_KILLS` stat growth on this world.
    pub fn enable_stat_growth(&mut self, xp_coeff: Option<u64>) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_STAT_GROWTH),
            "stat growth requires a newer wave"
        );
        let training = self.training.as_mut().context("training is not enabled")?;
        training.stat_growth = Some(crate::character::StatGrowth {
            enabled: true,
            xp_coeff: xp_coeff.unwrap_or(0),
            ..Default::default()
        });
        Ok(())
    }

    /// Current `STATS_THROUGH_KILLS` state, if enabled.
    pub fn stat_growth(&self) -> Option<&crate::character::StatGrowth> {
        if !self.in_wave(gates::SM_STAT_GROWTH) {
            return None;
        }
        self.training.as_ref()?.stat_growth.as_ref()
    }

    /// Free stat upgrade points earned from kill XP.
    pub fn free_stat_points(&self) -> i32 {
        self.stat_growth()
            .filter(|g| g.enabled)
            .map_or(0, crate::character::StatGrowth::free_points)
    }

    /// Remaining kill XP needed for the next upgrade point.
    pub fn xp_for_next_stat_point(&self) -> Option<u64> {
        Some(self.stat_growth()?.xp_for_next_point())
    }

    /// Add kill XP from a monster kill when `STATS_THROUGH_KILLS` is enabled.
    pub(in crate::world) fn record_kill_xp(&mut self, difficulty: i32, difficulty_base: i32) {
        if !self.in_wave(gates::SM_STAT_GROWTH) {
            return;
        }
        if let Some(growth) = self.training.as_mut().and_then(|t| t.stat_growth.as_mut()) {
            growth.add_monster_kill(difficulty, difficulty_base);
        }
    }

    /// Add raw kill XP directly when `STATS_THROUGH_KILLS` is enabled.
    pub fn add_stat_growth_xp(&mut self, xp: u64) {
        if !self.in_wave(gates::SM_STAT_GROWTH) {
            return;
        }
        if let Some(growth) = self
            .training
            .as_mut()
            .and_then(|t| t.stat_growth.as_mut())
            .filter(|g| g.enabled)
        {
            growth.kill_xp = growth.kill_xp.saturating_add(xp);
        }
    }

    /// Spend one free kill-XP upgrade point on `stat`.
    pub fn upgrade_stat(&mut self, stat: crate::character::GrowableStat) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_STAT_GROWTH),
            "stat growth requires a newer wave"
        );
        let training = self.training.as_mut().context("training is not enabled")?;
        let growth = training
            .stat_growth
            .as_mut()
            .context("stats through kills is disabled")?;
        growth.upgrade(stat)
    }

    /// Upgrade bonus points spent on `stat` via `STATS_THROUGH_KILLS`.
    pub fn stat_growth_bonus(&self, stat: crate::character::GrowableStat) -> u16 {
        let Some(growth) = self.stat_growth() else {
            return 0;
        };
        match stat {
            crate::character::GrowableStat::Strength => growth.str_upgrade,
            crate::character::GrowableStat::Dexterity => growth.dex_upgrade,
            crate::character::GrowableStat::Intelligence => growth.int_upgrade,
            crate::character::GrowableStat::Perception => growth.per_upgrade,
        }
    }
}

#[cfg(test)]
mod cow_tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// Checks that `World::clone()` and `navigation_copy()` share `Map.cells`
    /// and parked `environment`/`lifecycle`/`traps` subtrees via `Arc`, detach
    /// cleanly on mutation, drop cold fields in `navigation_copy()`, and keep
    /// flat JSON shapes for `arc_map` fields.
    #[test]
    fn cow_clone_and_navigation_copy_share_subtrees_and_preserve_json() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                ".....",
                "..+..",
                ".....",
                ".....",
                ".....",
            ],
            "fill_ter": "t_pavement",
            "terrain": { "+": "t_door_c" },
        }))
        .unwrap();
        let mut world = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 2 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data())).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
            .enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        world.enable_lifecycle(42).unwrap();
        world.enable_traps(42).unwrap();
        world
            .spawn_monster(Point { x: 0, y: 0 }, "mon_zombie")
            .unwrap();

        let yard_map = spec.build(data()).unwrap();
        world.zones.parked.insert(
            "yard".into(),
            std::sync::Arc::new(zones::Zone {
                map: yard_map.clone(),
                player: Point { x: 2, y: 2 },
                ground: Default::default(),
                monsters: Vec::new(),
                unplaced: 0,
                charger: None,
                paused_at: 0,
            }),
        );
        world.register_bare_environment("yard", &yard_map);
        world.register_bare_lifecycle("yard");
        world.register_bare_traps("yard", &yard_map);

        let before_snap = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        let decoded: crate::WorldSnapshot = serde_json::from_value(before_snap.clone()).unwrap();
        let mut fresh = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 2 }).unwrap();
        fresh.enable_wave(Wave::CURRENT).unwrap();
        fresh.set_survivor(Survivor::new(data())).unwrap();
        fresh.enable_injuries().unwrap();
        fresh.enable_combat().unwrap();
        fresh.enable_ranged().unwrap();
        fresh
            .enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        fresh.enable_lifecycle(42).unwrap();
        fresh.enable_traps(42).unwrap();
        fresh
            .spawn_monster(Point { x: 0, y: 0 }, "mon_zombie")
            .unwrap();
        fresh
            .restore_snapshot(&decoded, |id| {
                ensure!(id == "yard", "unexpected zone {id}");
                World::new(spec.build(data())?, Point { x: 2, y: 2 })
            })
            .unwrap();

        // Clone shares all CoW Arcs.
        let mut cloned = world.clone();
        assert_eq!(world.map.cells_ptr(), cloned.map.cells_ptr());
        assert_eq!(
            world.environment.as_ref().unwrap().parked_ptr("yard"),
            cloned.environment.as_ref().unwrap().parked_ptr("yard"),
        );
        assert_eq!(
            world.lifecycle.as_ref().unwrap().zone_ptr("yard"),
            cloned.lifecycle.as_ref().unwrap().zone_ptr("yard"),
        );
        assert_eq!(
            world.traps.as_ref().unwrap().area_ptr("yard"),
            cloned.traps.as_ref().unwrap().area_ptr("yard"),
        );

        // Mutating a door on the clone detaches Map.cells without changing the original.
        let door = Point { x: 2, y: 1 };
        assert!(cloned.map.change_door(door, true));
        assert_ne!(world.map.cells_ptr(), cloned.map.cells_ptr());
        assert_eq!(world.map.at(door).unwrap().terrain.id, "t_door_c");
        assert_eq!(cloned.map.at(door).unwrap().terrain.id, "t_door_o");

        // navigation_copy shares Map.cells and parked Arcs while dropping cold fields.
        world.features.statistics = Some(Box::default());
        let nav = world.navigation_copy();
        assert_eq!(world.map.cells_ptr(), nav.map.cells_ptr());
        assert!(nav.community.is_none());
        assert!(nav.senses.is_none());
        assert!(nav.features.statistics.is_none());
        assert!(nav.zombies.is_empty());
        assert!(nav.timed_events.is_empty());
        assert!(nav.backlog.is_empty());
        assert!(nav.traps.as_ref().unwrap().is_preview());
        assert_eq!(
            world.lifecycle.as_ref().unwrap().zone_ptr("yard"),
            nav.lifecycle.as_ref().unwrap().zone_ptr("yard"),
        );

        // Serialized JSON remains flat (identical schema to plain BTreeMap<String, T>).
        assert!(before_snap["environment"]["parked"]["yard"].is_object());
        assert!(before_snap["lifecycle"]["zones"]["yard"].is_object());
        assert!(before_snap["traps"]["areas"]["yard"].is_object());
    }
}
