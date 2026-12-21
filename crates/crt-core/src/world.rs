//! Player actions and deterministic, speed-based monster turns.

mod action_points;
mod allies;
mod bionics;
mod bn_save;
mod carry;
mod chase;
mod combat;
pub mod community;
mod disease;
mod dogs;
mod drops;
mod encounter;
mod environment;
mod injuries;
mod items;
mod lifecycle;
#[cfg(feature = "lua")]
mod lua;
mod magic;
mod martial;
mod mobility;
mod monster_guns;
pub use monster_guns::MonsterGunStatus;
mod mounts;
mod movement;
mod mutations;
mod needs;
mod parasites;
mod ranged;
mod senses;
mod settlement;
mod snapshot;
mod start_site;
mod survivor;
mod symptoms;
pub use symptoms::EffectSymptoms;
mod tactics;
pub use tactics::CombatCondition;
mod training;
mod traps;
pub use traps::{TrapBlock, TrapChoice, TrapEffect, TrapEvent, TrapOutcome, WheelHit};
pub mod vehicles;
mod wear;
mod zones;

use anyhow::{ensure, Context, Result};
pub use bionics::{SurgeryPreview, SurgeryReport};
pub use bn_save::{
    BnSave, NativeLesson, NativeModifier, NativeSpellPractice, NativeSpellStudy, NativeStairPush,
};
pub use carry::Load;
pub use combat::{
    ArmorDamage, AttackPath, AttackReport, AttackSource, CombatReport, Combatant, DamageReport,
    EquipmentBlock, Gunshot, HitResult, WeaponAttackUse,
};
pub use disease::Disease;
pub use dogs::{
    LeashAction, LeashState, PetArmorAction, PetArmorState, PetBagAction, PetBagItem, PetBagSlot,
    PetBagState, PetBond, PetFeeding, PetFeedingOutcome, PetPlayPreview, PetPlayReport,
    PetStashActivity, PetStashChoice, PetStashEntry, PetStashPlan, PetStashReport,
    PetTrainingPreview, PetTrainingReport,
};
pub use environment::{
    BodyTemperature, EnvironmentalProtection, Exposure, FungalInfection, RadiationProtection,
    RadiationReading, Scan, ThermalClothing, ThermalPart,
};
pub use injuries::{Injuries, InjuryKind, PartHealth};
pub use items::{
    BatteryState, CellRecharge, FoodState, FoodStorage, FoodTemperature, Freshness, FungicideTaste,
    GasMask, GunCondition, GunEvent, GunFailure, GunModDamage, GunModFailure, GunModKit,
    GunModOdds, Item, ItemInstance, LiquidStack, RangedWeaponState, WaterPurification,
    WeaponCondition,
};
pub use lifecycle::{ButcheryReport, Corpse, DeployedRobot, HordeSighting, RobotDeployment};
pub use magic::{
    PendingSpellStudy, SpellHit, SpellPracticeDuration, SpellPreview, SpellProgress, SpellReport,
    SpellStatus,
};
pub use martial::ActiveBuff;
pub use mobility::Posture;
pub use mounts::{
    AnimalCare, AnimalProduct, AnimalWork, AnimalWorkReport, BotPayment, Livestock, MechAction,
    MechStatus, MilkUse, MilkVessel, MountFall, MountStairBlock, RobotAmmo, RobotAmmoChange,
    RobotAmmoSlot, RobotCard, RobotReload, RobotShutdown,
};
pub use mutations::PurificationPreview;
pub use needs::{NeedDeath, Needs};
pub use parasites::Infestation;
pub use ranged::{ActiveExplosive, BurstReport, RangedPreview, RangedReport};
pub use senses::Visibility;
pub use settlement::{BuildActivity, BuildReport, Crop, CropStage, GridPower, WirePlan};
pub use snapshot::WorldSnapshot;
pub use start_site::StartSite;
pub use survivor::Survivor;
pub use wear::{WeaponWear, WeaponWearEvent};

use crate::{
    random::Random, BodyPart, Cell, Direction, Distance, Map, Point, Side, ZombieKind, ZombieStats,
};

/// src/calendar.h converts one turn to 100 movement points.
pub const MOVES_PER_TURN: u32 = 100;
pub const PLAYER_MAX_HP: u16 = 100;
pub const PLAYER_DAMAGE: u16 = 40;

// Hit location and coverage must not change the sequence of damage dice.
const HIT_SEED: u64 = 0x6869_745f_7061_7274;
const SHIELD_SEED: u64 = 0x7368_6965_6c64_726e;
const INJURY_SEED: u64 = 0x696e_6a75_7279_726e;
const WEAR_SEED: u64 = 0x7765_6172_5f72_6e67;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Step(Direction),
    Reach(Direction),
    Aim(Point),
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
    Close(Direction),
    Wait,
    Bandage,
    Treat(BodyPart),
    ToggleRun,
    ToggleLight,
    Shout,
    ToggleGear(Item),
    ToggleInstance(u64),
    SetShieldSide(u64, Side),
    Pickup(u64),
    Consume(u64),
    /// Requested sleep in world moves, with 100 moves per second.
    Sleep(u32),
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
    spell_effects: Vec<SpellStatus>,
    summon: Option<magic::Summon>,
    mission_pet: Option<Box<community::events::Pet>>,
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

/// Original name retained for clients of the valley simulation.
pub use Monster as Zombie;

#[derive(Clone, Debug)]
pub struct World<'a> {
    map: Map<'a>,
    zones: zones::Zones<'a>,
    community: Option<community::Community>,
    fleet: Option<vehicles::Fleet>,
    lua_stats: Option<movement::LuaStats>,
    #[cfg(feature = "lua")]
    lua_session: Option<crate::mods::Session>,
    player: Point,
    elapsed_moves: u64,
    survivor: Option<Survivor>,
    base_speed: Option<u16>,
    imported_effects: Option<bn_save::effects::SurvivorEffects>,
    native_modifiers: Option<std::sync::Arc<bn_save::modifiers::Schedule>>,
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
    arts: Option<martial::Arts>,
    magic: Option<magic::Magic>,
    bionics: Option<bionics::Bionics>,
    mutations: Option<mutations::Mutations>,
    running: bool,
    stopped_running: bool,
    pub distance: Distance,
    zombies: Vec<Monster<'a>>,
    drop_rolls: Random,
    unplaced_monsters: u64,
    hp: u16,
    injuries: Option<Injuries>,
    last_treated: Option<BodyPart>,
    kills: u32,
    damage_taken: u16,
    blocked_damage: u16,
    last_hit: Option<(BodyPart, u16)>,
    damage_dealt: u16,
    last_target: Option<ZombieKind<'a>>,
    manual_pickup: bool,
    dangerous_pickups: bool,
    charger: Option<Point>,
    items: items::Items,
    last_pickups: Vec<(Item, u16)>,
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
}

impl<'a> World<'a> {
    pub fn new(map: Map<'a>, player: Point) -> Result<Self> {
        ensure!(
            map.standing_cost(player).is_some(),
            "invalid starting position {player:?}"
        );
        Ok(Self {
            map,
            zones: zones::Zones::default(),
            community: None,
            fleet: None,
            lua_stats: None,
            #[cfg(feature = "lua")]
            lua_session: None,
            player,
            elapsed_moves: 0,
            survivor: None,
            base_speed: None,
            imported_effects: None,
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
            arts: None,
            magic: None,
            bionics: None,
            mutations: None,
            running: false,
            stopped_running: false,
            distance: Distance::default(),
            zombies: Vec::new(),
            drop_rolls: Random(0),
            unplaced_monsters: 0,
            hp: PLAYER_MAX_HP,
            injuries: None,
            last_treated: None,
            kills: 0,
            damage_taken: 0,
            blocked_damage: 0,
            last_hit: None,
            damage_dealt: 0,
            last_target: None,
            manual_pickup: false,
            dangerous_pickups: false,
            charger: None,
            items: items::Items::default(),
            last_pickups: Vec::new(),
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
        self.insert_monster(position, kind, stats, None, Vec::new(), false)
    }

    fn insert_monster(
        &mut self,
        position: Point,
        kind: ZombieKind<'a>,
        stats: ZombieStats,
        definition: Option<&'a crate::MonsterDefinition>,
        loot: Vec<(Item, u16)>,
        ridden: bool,
    ) -> Result<()> {
        ensure!(
            self.map
                .catalog()
                .spawn_enabled(crate::SpawnKind::Monster, kind.id()),
            "excluded monster {}",
            kind.id()
        );
        ensure!(
            self.map.standing_cost(position).is_some(),
            "invalid zombie position {position:?}"
        );
        ensure!(
            (self.player == position) == ridden
                && self.npc_at(position).is_none()
                && self.vehicle_at(position).is_none()
                && self.zombies.iter().all(|z| z.position != position),
            "occupied zombie position {position:?}"
        );
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Monster(kind.id(), false))?;
        self.zombies.push(Monster {
            timers: Default::default(),
            native: None,
            deployed: None,
            spell_effects: Vec::new(),
            summon: None,
            mission_pet: None,
            hub_turret: false,
            rescue_dog: false,
            spawn_index: self.next_monster_slot(),
            kind,
            definition,
            loot,
            held: Vec::new(),
            position,
            hp: stats.hp,
            bleeding: 0,
            bleed_seconds: 0,
            stats,
            credit: 0,
            last_seen: None,
        });
        Ok(())
    }

    /// Simulate a terrain-only route without fighting or moving enemies in the live world.
    pub fn navigation_copy(&self) -> Self {
        let mut copy = self.clone();
        let ridden = copy.ridden_slot();
        copy.zombies.retain(|m| Some(m.spawn_index) == ridden);
        copy.community = None;
        // Terrain-only previews never draw or track a pursuer.
        copy.senses = None;
        if let Some(state) = &mut copy.traps {
            state.preview();
        }
        copy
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
        self.clear_mount_fear_feedback();
        if let Some(state) = &mut self.traps {
            state.clear();
        }
        if let Some(a) = &mut self.arts {
            a.last_counter = None;
        }
        if let Some(t) = &mut self.tactics {
            t.last = None;
            t.last_attacker = None;
        }
        if let Some(state) = &mut self.combat_rules {
            state.report = None;
        }
        if let Some(state) = &mut self.ranged {
            state.report = None;
            state.gun_event = None;
        }
        self.last_weapon_wear = None;
        self.last_rust.clear();
        self.damage_dealt = 0;
        self.last_target = None;
        self.damage_taken = 0;
        self.blocked_damage = 0;
        self.last_hit = None;
        self.last_pickups.clear();
        self.healed = 0;
        self.last_treated = None;
        self.stopped_running = false;
    }

    /// Resolve the player action before advancing living monsters. Failed actions cost nothing.
    pub fn apply(&mut self, action: Action) -> Outcome {
        self.apply_action(action, true)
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
                    | Action::Open(_)
                    | Action::Close(_)
                    | Action::Shoot(_)
                    | Action::Aim(_)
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
        let struggle = (self.webbed() > 0 || self.mount_webbed() > 0)
            && matches!(action, Action::Step(_) | Action::Wait);
        let result = match action {
            Action::Step(_) if self.knocked_down() => {
                self.try_stand();
                Outcome::Waited
            }
            _ if struggle => {
                self.struggle_web();
                Outcome::Waited
            }
            Action::Wait => Outcome::Waited,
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
            Action::ToggleGear(item) => self.toggle_gear(item),
            Action::ToggleInstance(id) => self.toggle_instance(id),
            Action::SetShieldSide(id, side) => {
                cost = 250;
                self.set_shield_side(id, side)
            }
            Action::Pickup(id) => self.pickup(id),
            Action::Consume(id) => {
                cost = 250;
                match self.consume_food(id) {
                    Ok(item) => Outcome::Consumed(item),
                    Err(reason) => return reason,
                }
            }
            Action::Sleep(moves) => {
                return if self.sleep(moves).is_ok() {
                    Outcome::Slept
                } else {
                    Outcome::Blocked
                }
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
                self.drop_item(id, count, position)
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
                self.hp += self.healed;
                cost = stats.move_cost;
                Outcome::Bandaged
            }
            Action::Reach(direction) => {
                let Some(index) = self.reach_target(direction) else {
                    return Outcome::NoTarget;
                };
                cost = self.attack_cost();
                self.strike(index, &mut cost, true)
            }
            Action::Step(direction) | Action::Open(direction) | Action::Close(direction) => {
                let Some(target) = self.player.neighbor(direction) else {
                    return Outcome::Blocked;
                };
                if self.boarded_vehicle().is_some() || self.vehicle_at(target).is_some() {
                    return Outcome::Blocked;
                }
                let npc = self.npc_at(target);
                if npc.is_some() && !matches!(action, Action::Step(_)) {
                    return Outcome::Blocked;
                }
                if npc.is_some_and(|n| n.hostile) {
                    if !self.mount_powered() {
                        return Outcome::Blocked;
                    }
                    cost = self.attack_cost();
                    self.strike_npc(target)
                } else if npc.is_some() && self.swimming() {
                    // Exchanging places must not strand a companion in deep water.
                    return Outcome::Blocked;
                } else if let Some(index) = self.zombies.iter().position(|z| z.position == target) {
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
                    let step = self.map.step_cost(self.player, target, self.distance);
                    match (action, step) {
                        (Action::Step(_), Some(moves)) => {
                            if self.grabbed()
                                || !self.can_ride_to(target)
                                || (self.is_riding() && npc.is_some())
                            {
                                return Outcome::Blocked;
                            }
                            let diagonal = self.player.x != target.x && self.player.y != target.y;
                            cost = self.step_moves(target, moves, diagonal);
                            self.yield_square(target);
                            self.spend_mech_power(self.mech_step_cost());
                            self.arrive(target);
                            cost = cost.saturating_add(self.trap_delay());
                            Outcome::Moved
                        }
                        (Action::Close(_), _) if self.map.change_door(target, false) => {
                            Outcome::Closed
                        }
                        (Action::Step(_) | Action::Open(_), _)
                            if (matches!(action, Action::Open(_))
                                || self.map.at(target).is_some_and(Cell::can_bump_open))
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
        let elapsed = movement::elapsed_at_speed(cost, speed);
        if explicit_wait && action == Action::Wait && !struggle {
            self.search_traps();
            let now = self.elapsed_moves;
            self.trigger_buffs(
                crate::catalog::BuffEvent::Pause,
                now,
                now.saturating_add(u64::from(elapsed)),
            );
        }
        #[cfg(feature = "lua")]
        self.lua_after_item(action, result, previous_gear);
        self.advance_action_clock(
            result,
            cost,
            elapsed,
            load,
            matches!(action, Action::Reach(_)),
        );
        result
    }

    fn advance_clock(&mut self, result: Outcome, cost: u32, elapsed: u32, load: Load) {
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
        let start = self.elapsed_moves;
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
        self.advance_corpse_decay(start);
        let turns = self.elapsed_moves / u64::from(MOVES_PER_TURN) - previous_turn;
        self.regenerate_mana(turns);
        self.advance_bionics(result, turns);
        self.advance_mutation_powers(start);
        #[cfg(feature = "lua")]
        self.lua_item_ticks(turns);
        let per_turn_stamina = self.advance_stamina(result, cost, turns, load, reach);
        #[cfg(feature = "lua")]
        self.lua_rpg_clock(start);
        // The breaking blow still uses the weapon's original damage, time,
        // weight and stamina cost. Only later attacks are made bare-handed.
        if matches!(result, Outcome::Hit | Outcome::Killed) {
            if self.combat_enabled() && self.last_target.is_some() {
                self.contact_retaliation();
            }
            if reach || !self.force_unarmed() {
                self.wear_after_strike();
            }
        }
        if self.hp > 0
            && (!self.zombies.is_empty()
                || self.injuries.is_some()
                || self.has_active_npcs()
                || self.has_parked_lead())
        {
            self.advance_zombies(elapsed);
        }
        self.retire_buffs();
        self.use_oxygen(turns);
        self.advance_environment(start);
        self.retire_combat_conditions();
        self.advance_lifecycle(start, false);
        self.advance_hordes(start);
        self.advance_settlement(start);
        self.spend_lamp_power(elapsed);
        let symptom_delay = self.advance_needs(start, per_turn_stamina);
        self.advance_settlements(start);
        if self.vehicle_hazards_enabled() {
            self.release_dead_riders();
        }
        self.finish_vehicle_turn(start);
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.damaged_soul_until.is_some())
        {
            self.refresh_soul();
        }
        self.advance_training(start, result);
        self.expire_spells(turns);
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() && self.magic_enabled() {
            self.clamp_mana();
        }
        #[cfg(feature = "lua")]
        self.lua_death();
        if self.hp == 0 {
            self.cancel_pursuits();
        }
        self.observe();
        // A normal action also pays for the interruption. Explicit waits
        // already account for world time, and work stops at the symptom.
        let fall_delay = self.take_mount_fall_delay();
        if self.hp > 0 && fall_delay > 0 {
            self.advance_clock(Outcome::Waited, 0, fall_delay, self.load());
        }
        if cost != 0 && self.hp > 0 && symptom_delay > 0 {
            self.advance_clock(
                Outcome::Waited,
                0,
                self.elapsed_cost(symptom_delay),
                self.load(),
            );
        }
    }

    /// A reach attack stops at the first enemy and never opens doors or crosses obstacles.
    fn reach_target(&self, direction: Direction) -> Option<usize> {
        let reach = self.reach();
        if reach < 2 || (self.weapon_attacks_enabled() && self.boarded_vehicle().is_some()) {
            return None;
        }
        let mut pos = self.player;
        for _ in 0..reach {
            pos = pos.neighbor(direction)?;
            if self.vehicle_at(pos).is_some()
                || (self.weapon_attacks_enabled() && self.npc_at(pos).is_some())
            {
                return None;
            }
            let cell = self.map.at(pos)?;
            cell.move_cost()?;
            if let Some(index) = self.zombies.iter().position(|z| z.position == pos) {
                return Some(index);
            }
            // Like Map::sees, opacity hides squares beyond this one, not its occupant.
            if !cell.transparent() {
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
        self.finish_strike(index, self.attack_damage())
    }

    fn finish_strike(&mut self, index: usize, damage: u16) -> Outcome {
        let damage = damage.min(self.zombies[index].hp);
        let target = self.zombies[index].kind;
        let outcome = if damage == self.zombies[index].hp {
            #[cfg(feature = "lua")]
            let maximum = self.zombies[index].stats.hp;
            if !self.kill_monster(index) {
                return Outcome::Blocked;
            }
            #[cfg(feature = "lua")]
            if let Some(session) = self.lua_session.as_mut() {
                let id = target.id();
                let (difficulty, base) = self
                    .map
                    .catalog()
                    .monster_definition(id)
                    .map_or((0, 0), |m| (m.difficulty, m.difficulty_base));
                session.notify_death(crate::mods::Event::Killed(id, difficulty, base));
            }
            #[cfg(feature = "lua")]
            self.lua_rpg_kill(maximum, None);
            Outcome::Killed
        } else {
            self.zombies[index].hp -= damage;
            Outcome::Hit
        };
        self.last_target = Some(target);
        self.damage_dealt = self.damage_dealt.saturating_add(damage);
        outcome
    }

    fn kill_monster(&mut self, index: usize) -> bool {
        self.remove_slain_monster(index, true)
    }

    /// Other creatures can kill a mount or a bystander. Drop its gear and resolve the
    /// death without crediting a player attack or a personal kill quest.
    fn remove_slain_monster(&mut self, index: usize, player_kill: bool) -> bool {
        // A failed placement (e.g. a full u16 stack in a constructed world)
        // must never charge an attack or remove only part of the loot.
        let actor = &self.zombies[index];
        if actor.summon.is_some() {
            self.zombies.remove(index);
            return true;
        }
        let armed = self.advanced_tactics_enabled() && actor.armed();
        let stored = actor.stored_pet_items().collect::<Vec<_>>();
        let cargo = actor
            .native
            .as_ref()
            .map(|row| {
                row.items
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| actor.owns_native_slot(*i))
                    .map(|(_, item)| item.clone())
                    .collect::<Vec<_>>()
            })
            .filter(|gear| !gear.is_empty());
        if !actor.loot.is_empty() || armed || cargo.is_some() {
            let position = actor.position;
            let mut loot = actor.loot.clone();
            if armed {
                loot.extend_from_slice(&actor.held);
            }
            let before = cargo.as_ref().map(|_| self.items.clone());
            if self.drop_monster_loot(position, &loot).is_err() {
                return false;
            }
            if let (Some(gear), Some(before)) = (cargo, before) {
                if self.place_bn_stack(position, &gear).is_err() {
                    self.items = before;
                    return false;
                }
            }
        }
        if !stored.is_empty() {
            let zone = self.active_zone().to_owned();
            self.drop_stored_items(&zone, self.zombies[index].position, stored.into_iter());
        }
        self.leave_corpse(index, player_kill);
        let slain = self.zombies.remove(index);
        if self.ridden_slot() == Some(slain.spawn_index) {
            self.release_mount();
            if self.native_companions_enabled() {
                self.reset_aim();
                self.running = false;
            }
        }
        if let Some((uid, origin)) = slain.native.as_ref().and_then(|m| m.mission) {
            self.record_native_kill(uid, origin);
        }
        self.record_horde_kill(&slain);
        self.record_field_kill(slain.spawn_index);
        if player_kill {
            self.record_quest_kill(slain.kind);
            self.kills += 1;
        }
        true
    }
}
