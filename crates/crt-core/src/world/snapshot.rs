//! A bounded description of the live simulation. Restore against freshly
//! generated maps and a resolved catalog, then replace the world atomically.

mod actors;
mod combat;

use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use self::{
    actors::{Area, Kind},
    combat::Combat,
};
use super::{
    items::snapshot::{resolve, Ids, Inventory},
    ranged::RangedState,
    Injuries, Survivor, WeaponWear, WeaponWearEvent, World, FADED_LIMIT, PLAYER_MAX_HP,
};
use crate::{random::Random, BodyPart, Distance, Point};

const MAX_TILES: usize = 1 << 22;
/// Tile budget from `V_FLIGHT` on, matching `FLIGHT_MOST_AREAS` (2,048 120×120 areas).
const FLIGHT_MAX_TILES: usize = 1 << 25;

fn max_tiles(wave: Option<super::rules::Wave>) -> usize {
    if wave.is_some_and(|w| w.reaches(super::gates::V_FLIGHT)) {
        FLIGHT_MAX_TILES
    } else {
        MAX_TILES
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Feedback {
    damage_taken: u16,
    blocked_damage: u16,
    damage_dealt: u16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    collapse: Option<super::settlement::Collapse>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    struck: Option<super::settlement::Struck>,
    last_hit: Option<(BodyPart, u16)>,
    target: Option<Kind>,
    pickups: Vec<(String, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    own_pickups: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dropped: Option<super::DropNote>,
    wear: Option<(u64, String, bool)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rust: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rising: Option<super::lifecycle::Rising>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    faded: Vec<(u64, String)>,
    healed: u16,
    treated: Option<BodyPart>,
    stopped_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peeked: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peeked_edge: Option<crate::Direction>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Streams {
    combat: Random,
    drops: Random,
    hits: Random,
    wear: Random,
    shields: Random,
    injuries: Random,
}

/// A catalog-independent save. The snapshot does not include the command
/// history or map templates and must be restored against the original setup.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldSnapshot {
    active: String,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    wave: Option<super::rules::Wave>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    unfinished_craft: Option<super::items::Unfinished>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    payment: Option<super::items::Payment>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    surface_marks: Option<super::items::SurfaceMarks>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    alarm_at: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    loot_zones: Option<super::loot_zones::LootZones>,
    #[serde(default, skip_serializing_if = "super::features::Features::empty")]
    features: super::features::Features,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    unsaved: Option<super::bn_save::UnsavedState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    animal_followers: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_leashes: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_orders: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_push: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_bags: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_storage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_stash: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_stash_activity: Option<super::dogs::StashRules>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    animal_work: Option<super::mounts::Work>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pet_stairs: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_armor: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_feeding: Option<super::dogs::FeedingRules>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_play: Option<super::dogs::PlayRules>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_training: Option<super::dogs::TrainingRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    community: Option<super::community::State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vehicles: Option<super::vehicles::State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mods: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    mod_order: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lua: Option<super::movement::LuaStats>,
    #[cfg(feature = "lua")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lua_storage: Option<crate::mods::Storage>,
    zones: Vec<Area>,
    elapsed_moves: u64,
    inventory: Inventory,
    item_rules: u64,
    survivor: Option<Survivor>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    base_speed: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imported_effects: Option<super::bn_save::effects::SurvivorEffects>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    native_modifiers: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    ailments: Option<super::ailments::SavedAilments>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    training: Option<crate::character::Training>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    needs: Option<super::Needs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    senses: Option<super::senses::SenseSave>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settlement: Option<super::settlement::Settlement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<super::environment::Environment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_kinds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    faction_rules: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    traps: Option<super::traps::State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mobility: Option<super::mobility::Mobility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mounts: Option<super::mounts::Mounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tactics: Option<super::tactics::TacticsState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lifecycle: Option<super::lifecycle::Lifecycle>,
    #[serde(
        default,
        skip_serializing_if = "super::timed_events::TimedEvents::is_empty"
    )]
    timed_events: super::timed_events::TimedEvents,
    #[serde(default, skip_serializing_if = "super::backlog::Backlog::is_empty")]
    backlog: super::backlog::Backlog,
    #[serde(default, skip_serializing_if = "super::vitamins::Vitamins::is_empty")]
    vitamins: super::vitamins::Vitamins,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arts: Option<super::martial::Arts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    magic: Option<super::magic::Magic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bionics: Option<super::bionics::Bionics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mutations: Option<super::mutations::Mutations>,
    hp: u16,
    injuries: Option<Injuries>,
    running: bool,
    square_distance: bool,
    manual_pickup: bool,
    dangerous_pickups: bool,
    weapon_wear: WeaponWear,
    kills: u32,
    streams: Streams,
    combat: Option<Combat>,
    ranged: Option<RangedState>,
    feedback: Feedback,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    facing: Option<crate::Direction>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    face_left: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    overmap_hordes: Vec<super::lifecycle::OvermapHorde>,
}

impl WorldSnapshot {
    pub(super) fn unsaved(&self) -> Option<&super::bn_save::UnsavedState> {
        self.unsaved.as_ref()
    }

    pub const MAX_ZONES: usize = 4096;

    pub fn active_zone(&self) -> &str {
        &self.active
    }

    /// The region of a refugee center that a terminal gave.
    pub fn refuge_region(&self) -> Option<i32> {
        let mission = self.community.as_ref()?.refuge()?;
        mission.target.is_none().then_some(mission.region)
    }

    /// The terminal's absolute destination is regenerated before drawing
    /// saved areas, independently of any mission given at game start.
    pub fn refuge_target(&self) -> Option<[i32; 3]> {
        self.community.as_ref()?.refuge()?.target
    }

    /// The rule wave stamped into this snapshot, if any.
    pub fn wave(&self) -> Option<super::rules::Wave> {
        self.wave
    }

    /// True when this snapshot carries an unlocked `DEBUG_DREAM_MENU` state.
    pub fn debug_menu_unlocked(&self) -> bool {
        self.wave
            .is_some_and(|w| w.reaches(super::gates::DEBUG_DREAM_MENU))
            && self
                .features
                .debug_mode
                .as_ref()
                .is_some_and(|d| d.unlocked)
    }

    pub(in crate::world) fn debug_revealed_overmaps(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.features
            .debug_mode
            .iter()
            .filter(|_| self.debug_menu_unlocked())
            .flat_map(|d| d.revealed_overmaps.iter().copied())
    }
    pub fn visited_zones(&self) -> impl Iterator<Item = &str> {
        self.zones.iter().map(|area| area.id.as_str())
    }

    /// Saved perimeter terrain id for a generated pocket dimension zone.
    pub fn pocket_boundary(&self, zone: &str) -> Option<&str> {
        self.features.pocket_dims.as_deref()?.boundary_for(zone)
    }

    /// Whether no map describes this floor. Its record rebuilds it.
    fn made(&self, id: &str) -> bool {
        self.settlement.as_ref().is_some_and(|s| s.made(id))
    }

    pub fn elapsed_moves(&self) -> u64 {
        self.elapsed_moves
    }

    fn check_zones(&self, initial_zone: &str) -> Result<()> {
        ensure!(
            !self.zones.is_empty() && self.zones.len() <= Self::MAX_ZONES,
            "invalid zone count"
        );
        ensure!(
            self.visited_zones().any(|id| id == initial_zone)
                && self.visited_zones().any(|id| id == self.active),
            "missing active or starting zone"
        );
        ensure!(
            self.visited_zones().all(|id| !id.trim().is_empty())
                && self.zones.windows(2).all(|p| p[0].id < p[1].id),
            "unsorted or duplicate zone"
        );
        Ok(())
    }
}

impl<'a> World<'a> {
    /// Capture current state without drawing randomness or taking a turn.
    pub fn snapshot(&self) -> Result<WorldSnapshot> {
        self.validate_mount()?;
        self.validate_companion_clocks()?;
        self.check_feature_waves()?;
        ensure!(
            self.robot_item_state_enabled() || !self.items.has_robot_items(),
            "robot item state requires the native robot item rules"
        );
        ensure!(
            self.water_sources_enabled()
                || !self.items.native_inventory
                || self.contaminated_vessels().is_empty(),
            "bottled contamination requires water quality rules"
        );
        ensure!(
            self.filter_gear == self.fungal_infections_enabled(),
            "unfinished filter setup"
        );
        ensure!(
            self.radiation_gear == self.radiation_enabled(),
            "unfinished radiation setup"
        );
        ensure!(
            self.shield_gear == self.equipment_blocks_enabled(),
            "unfinished shield setup"
        );
        ensure!(
            self.fist_gear == self.martial_conditions_enabled(),
            "unfinished fist weapon setup"
        );
        let tiles = std::iter::once(&self.map)
            .chain(self.zones.parked.values().map(|z| &z.map))
            .try_fold(0usize, |total, map| {
                total.checked_add(usize::from(map.width()) * usize::from(map.height()))
            })
            .context("zone area overflow")?;
        ensure!(tiles <= max_tiles(self.wave), "too many loaded tiles");
        let s = WorldSnapshot {
            active: self.active_zone().to_owned(),
            wave: self.wave,
            unfinished_craft: self.unfinished_craft(),
            payment: self.payment_snapshot(),
            surface_marks: self.surface_marks_snapshot(),
            alarm_at: self.alarm_snapshot(),
            loot_zones: (!self.loot_zones.is_empty()).then(|| self.loot_zones.clone()),
            features: self.features.clone(),
            unsaved: self.unsaved_state(),
            animal_followers: self.animal_followers,
            pet_leashes: self.pet_leashes,
            pet_orders: self.pet_orders,
            pet_push: self.pet_push,
            pet_bags: self.pet_bags,
            pet_storage: self.pet_storage,
            pet_stash: self.pet_stash,
            pet_stash_activity: self.saved_pet_stash(),
            animal_work: self.animal_work,
            pet_stairs: self.pet_stairs,
            pet_armor: self.pet_armor,
            pet_feeding: self.pet_feeding,
            pet_play: self.pet_play,
            pet_training: self.pet_training,
            mods: self.map.catalog().mod_hash(),
            mod_order: self
                .in_wave(super::gates::UI_WORLD_SETUP)
                .then(|| self.map.catalog().mod_order_hash())
                .flatten(),
            lua: self.lua_stats,
            #[cfg(feature = "lua")]
            lua_storage: self
                .lua_session
                .as_ref()
                .filter(|s| s.has_storage())
                .map(|session| session.save(self.elapsed_moves / 100))
                .transpose()?,
            community: self.community.as_ref().map(|c| c.state.clone()),
            vehicles: self.fleet.as_ref().map(|f| f.state.clone()),
            zones: self
                .visited_zones()
                .map(|id| Area::save(self, id))
                .collect::<Result<_>>()?,
            elapsed_moves: self.elapsed_moves,
            inventory: self.save_inventory(),
            item_rules: self.item_rules()?,
            survivor: self.survivor,
            base_speed: self.base_speed,
            imported_effects: self.imported_effects,
            native_modifiers: self.native_modifiers.as_ref().and_then(|s| s.rules),
            ailments: self.save_ailments()?,
            training: self.training.clone(),
            needs: self.needs.clone(),
            senses: self.save_senses()?,
            settlement: self.settlement.clone(),
            environment: self.environment.clone(),
            field_kinds: self.field_kinds()?,
            faction_rules: self.faction_rules(),
            traps: self.save_traps(),
            mobility: self.mobility.clone(),
            mounts: self.mounts,
            tactics: self.tactics.clone(),
            lifecycle: self.lifecycle.clone(),
            timed_events: self.timed_events.clone(),
            backlog: self.backlog.clone(),
            vitamins: self.vitamins.clone(),
            arts: self.arts.clone(),
            magic: self.save_magic(),
            bionics: self.bionics.clone(),
            mutations: self.mutations.clone(),
            hp: self.hp,
            injuries: self.injuries.clone(),
            running: self.running,
            square_distance: self.distance == Distance::Square,
            manual_pickup: self.manual_pickup,
            dangerous_pickups: self.dangerous_pickups,
            weapon_wear: self.weapon_wear,
            kills: self.kills,
            streams: Streams {
                combat: self.combat,
                drops: self.drop_rolls,
                hits: self.hit_rolls,
                wear: self.wear_rolls,
                shields: self.shield_rolls,
                injuries: self.injury_rolls,
            },
            combat: self.combat_rules.as_ref().map(Combat::save),
            ranged: self.saved_ranged(),
            facing: self.facing,
            face_left: self.face_left,
            overmap_hordes: self.overmap_hordes.clone(),
            feedback: Feedback {
                damage_taken: self.damage_taken,
                collapse: self.collapse,
                struck: self.struck.clone(),
                blocked_damage: self.blocked_damage,
                damage_dealt: self.damage_dealt,
                last_hit: self.last_hit,
                target: self.last_target.map(Kind::save),
                pickups: self
                    .last_pickups
                    .iter()
                    .map(|&(kind, n)| (self.item_id(kind).to_owned(), n))
                    .collect(),
                own_pickups: self.own_pickups.clone(),
                dropped: self.last_drop,
                rust: self.last_rust.clone(),
                rising: self.rising,
                faded: self
                    .faded
                    .iter()
                    .map(|&(turn, kind)| (turn, self.item_id(kind).to_owned()))
                    .collect(),
                wear: self
                    .last_weapon_wear
                    .map(|e| (e.id, self.item_id(e.kind).to_owned(), e.destroyed)),
                healed: self.healed,
                treated: self.last_treated,
                stopped_running: self.stopped_running,
                peeked: self.peeked,
                peeked_edge: self.peeked_edge,
            },
        };
        s.check_zones(self.initial_zone_id())?;
        Ok(s)
    }

    /// The caller supplies a fresh initial world and a generator for other
    /// visited zones. A failed load leaves this world completely unchanged.
    pub fn restore_snapshot(
        &mut self,
        s: &WorldSnapshot,
        mut load_zone: impl FnMut(&str) -> Result<Self>,
    ) -> Result<()> {
        self.restore_snapshot_parallel(
            s,
            crate::parallel::Options::new(crate::parallel::PoolKind::Batch).with_threads(1),
            |_| Ok(()),
            |id, ()| load_zone(id),
        )
    }

    /// Like [`Self::restore_snapshot`], regenerating pristine zone maps in
    /// parallel via `Sync` `prepare_zone` and committing in exact `s.zones` order.
    pub fn restore_snapshot_parallel<R, P, A>(
        &mut self,
        s: &WorldSnapshot,
        opts: crate::parallel::Options,
        prepare_zone: P,
        mut apply_zone: A,
    ) -> Result<()>
    where
        R: Send,
        P: Fn(&str) -> Result<R> + Sync,
        A: FnMut(&str, R) -> Result<Self>,
    {
        let native = self.map.native.is_some();
        let initial_zone = self.initial_zone_id();
        ensure!(
            self.elapsed_moves == 0
                && (self.zones.parked.is_empty() || native && self.active_zone() == initial_zone),
            "restore requires a fresh initial world"
        );
        s.check_zones(initial_zone)?;
        ensure!(self.wave == s.wave, "changed wave rules");
        ensure!(self.pet_push == s.pet_push, "changed BN pet push rules");
        ensure!(self.pet_armor == s.pet_armor, "changed BN pet armor rules");
        ensure!(
            self.pet_training.map(|p| p.rules) == s.pet_training.map(|p| p.rules),
            "changed BN pet training rules"
        );
        ensure!(
            self.pet_play.map(|p| p.rules) == s.pet_play.map(|p| p.rules),
            "changed BN pet play rules"
        );
        ensure!(
            self.pet_feeding.map(|f| f.rules) == s.pet_feeding.map(|f| f.rules),
            "changed BN pet feeding rules"
        );
        ensure!(
            self.pet_stairs == s.pet_stairs,
            "changed BN pet stair rules"
        );
        ensure!(self.pet_stash == s.pet_stash, "changed BN pet stash rules");
        ensure!(
            self.pet_storage == s.pet_storage,
            "changed BN pet storage rules"
        );
        ensure!(self.pet_bags == s.pet_bags, "changed BN pet bag rules");
        ensure!(
            self.pet_orders == s.pet_orders,
            "changed BN pet order rules"
        );
        ensure!(
            self.pet_leashes == s.pet_leashes,
            "changed BN pet leash rules"
        );
        ensure!(
            self.animal_followers == s.animal_followers,
            "changed BN animal follower rules"
        );
        let pocket_ok = self.in_wave(super::gates::ITEMS_POCKET_DIMENSION);
        ensure!(
            !native
                || self
                    .visited_zones()
                    .filter(|id| !self.is_bare_floor(id))
                    .eq(s.visited_zones().filter(|id| {
                        !s.made(id) && !(pocket_ok && s.pocket_boundary(id).is_some())
                    })),
            "changed BN floor set"
        );
        // A save from Wave 14+ without scripts keeps working across data edits
        // while the same mods stay in the same order. Earlier saves keep the
        // exact mod content fingerprint check.
        let catalog = self.map.catalog();
        let hash = catalog.mod_hash();
        let wave_mods = self.in_wave(super::gates::UI_WORLD_SETUP);
        let expected_order = wave_mods.then(|| catalog.mod_order_hash()).flatten();
        ensure!(
            s.mod_order == expected_order
                && (s.mods == hash
                    || (wave_mods
                        && s.lua.is_none()
                        && s.mods.is_some()
                        && hash.is_some()
                        && s.mod_order.is_some())),
            "changed BN mod identities, order or content"
        );
        ensure!(
            s.base_speed
                == s.features
                    .control
                    .as_ref()
                    .map_or(self.base_speed, |_| s.features.handed_speed()),
            "changed BN base speed"
        );
        ensure!(
            s.imported_effects == self.imported_effects
                && s.native_modifiers == self.native_modifiers.as_ref().and_then(|m| m.rules),
            "changed initial BN effects"
        );
        ensure!(
            s.lua == self.lua_stats,
            "changed or disabled Lua scripts or stat bonuses"
        );
        let mut next = self.clone();
        // The zones bring the creatures in carriers back.
        next.carriers = Default::default();
        next.drop_states = Default::default();
        next.features = s.features.clone();
        if let Some(breeding) = &mut next.features.breeding {
            breeding.forget_hallucinations();
        }
        next.check_feature_waves()?;
        // The rules below compare the save with the body as it was handed over.
        next.control_baseline()?;
        next.pet_feeding = s.pet_feeding;
        next.pet_play = s.pet_play;
        next.pet_training = s.pet_training;
        if native {
            next.zones = Default::default();
        }
        next.restore_player(s)?;
        next.restore_unsaved(s.unsaved.as_ref())?;
        // A direct restore of the starting area can skip the client's
        // redraw pass. Rebuild the same marker before checking the journal.
        if s.refuge_target().is_some()
            && next.scenario_origin().is_some()
            && next
                .scenario_destination(super::community::REFUGEE_MISSION)
                .is_none()
        {
            next.plan_scenario_refuge()?;
        }
        next.restore_ailments(s.ailments.as_ref())?;
        next.restore_mounts(s.mounts)?;
        // Asks for the hit points and the ridden animal of the save.
        next.check_sleep_state()?;
        next.restore_magic(s.magic.as_ref(), s.community.as_ref(), s.bionics.as_ref())?;
        next.restore_bionics(s.bionics.as_ref(), s.inventory.last_id)?;
        next.restore_arts(s.arts.as_ref(), s.community.as_ref())?;
        next.restore_tactics(s.tactics.as_ref())?;
        let deaths = next.restore_lifecycle(s.lifecycle.as_ref(), s.visited_zones())?;
        next.restore_settlement(s.settlement.as_ref(), s.visited_zones())?;
        next.restore_rescues(s.community.as_ref())?;
        let mut ids = Ids::default();
        next.restore_inventory(&s.inventory, &mut ids)?;
        next.restore_unfinished(s.unfinished_craft.as_ref())?;
        next.restore_payment(s.payment.as_ref())?;
        next.restore_surface_marks(s.surface_marks.as_ref())?;
        next.restore_alarm(s.alarm_at)?;
        let mut tiles = 0usize;
        let mut generated = 0usize;
        let mut alive = 0usize;
        // Each map generator is called exactly once. Prepare pure zone builds
        // in parallel, then fold sequentially in exact `s.zones` order so tile
        // budgets, error precedence, and native spawn tables stay identical.
        let prepared = if !native && s.zones.len() > 1 && opts.threads > 1 {
            Some(crate::parallel::par_map_indexed(
                &s.zones,
                opts,
                |_, area| (area.id != initial_zone).then(|| prepare_zone(&area.id)),
            ))
        } else {
            None
        };
        let mut prepared = prepared.into_iter().flatten();
        let mut generated_zones = std::collections::BTreeMap::new();
        for area in &s.zones {
            let slot = prepared.next().flatten();
            let initial = if let Some(made) =
                next.bare_floor_world(&area.id, self.native_zone_origin(&area.id))?
            {
                made
            } else if let Some(boundary) = (native && pocket_ok)
                .then(|| s.pocket_boundary(&area.id))
                .flatten()
            {
                let seed = super::pocket_dim::pocket_zone_seed(&area.id)
                    .context("invalid pocket zone id")?;
                super::pocket_dim::build_pocket_map(catalog, boundary, seed)?
            } else if native {
                self.native_source(&area.id)?
            } else if area.id == initial_zone {
                self.clone()
            } else {
                let pre = match slot {
                    Some(res) => res?,
                    None => prepare_zone(&area.id)?,
                };
                #[cfg(not(feature = "lua"))]
                {
                    apply_zone(&area.id, pre)?
                }
                #[cfg(feature = "lua")]
                {
                    let mut initial = apply_zone(&area.id, pre)?;
                    next.prepare_civilians(
                        &mut initial,
                        &area.id,
                        next.civilian_arrival(&area.id),
                    )?;
                    initial
                }
            };
            #[cfg(feature = "lua")]
            let initial = next.rebuild_drones(
                initial,
                &area.id,
                s.lua_storage.as_ref(),
                s.inventory.last_id,
            )?;
            tiles = tiles
                .checked_add(usize::from(initial.map.width()) * usize::from(initial.map.height()))
                .context("zone area overflow")?;
            ensure!(tiles <= max_tiles(s.wave), "too many loaded tiles");
            // A phantasm neither lives nor dies, so it is no part of the kill count.
            generated += initial
                .zombies
                .iter()
                .filter(|m| !m.is_hallucination())
                .count()
                - next.retired_turrets(&area.id, &initial.zombies)?;
            if let Some(slot) = next.rescued_slot(&area.id) {
                ensure!(
                    initial
                        .map
                        .assignment
                        .as_ref()
                        .is_some_and(|s| s.targets.contains(&slot))
                        && !next.is_retired(&area.id, slot),
                    "invalid captured animal"
                );
                generated = generated
                    .checked_sub(1)
                    .context("invalid number of rescued creatures")?;
            }
            generated_zones.insert(area.id.as_str(), initial);
        }
        // An earned animal can be living on another map. Recreate it at
        // its original spawn slot before resolving the visitor table.
        generated += next.restore_mission_pets(s.community.as_ref(), &mut generated_zones)?;
        generated += next.restore_analyzer(s.community.as_ref(), &mut generated_zones)?;
        generated += next.restore_cabin_population(s.community.as_ref(), &mut generated_zones)?;
        generated =
            next.restore_native_hordes(s.community.as_ref(), &mut generated_zones, generated)?;
        generated += next.restore_spores(&mut generated_zones)?;
        generated +=
            next.restore_deployments(&mut generated_zones, &mut ids, s.inventory.last_id)?;
        generated += next.restore_offspring(&mut generated_zones)?;
        generated += next.route_original_monsters(&mut generated_zones)?;
        next.restore_back_bay(s.community.as_ref(), &mut generated_zones)?;
        next.restore_camp_upgrades(s.community.as_ref(), &mut generated_zones)?;
        next.restore_worksites(s.community.as_ref(), &mut generated_zones)?;
        next.restore_ranch_gates(s.community.as_ref(), &mut generated_zones)?;
        next.restore_factory(s.community.as_ref(), &mut generated_zones)?;
        let mut bursts = 0;
        for area in &s.zones {
            let mut initial = generated_zones
                .remove(area.id.as_str())
                .expect("generated once");
            for occupant in self.carriers.values().filter(|o| o.zone == area.id) {
                let idx = initial
                    .zombies
                    .partition_point(|m| m.spawn_index < occupant.actor.spawn_index);
                initial.zombies.insert(idx, occupant.actor.clone());
                generated += 1;
            }
            let active = area.id == s.active;
            let zone = area
                .restore(initial, &mut next, &mut ids, &mut bursts, active)
                .with_context(|| format!("restoring zone {}", area.id))?;
            ensure!(
                zone.monsters
                    .iter()
                    .all(|m| !next.is_retired(&area.id, m.spawn_index)
                        && next.rescued_slot(&area.id) != Some(m.spawn_index)),
                "a deactivated turret is still present"
            );
            alive += zone.monsters.iter().filter(|m| !m.is_passing()).count();
            if active {
                next.zones.active = Some(area.id.clone());
                next.map = zone.map;
                next.player = zone.player;
                next.zombies = zone.monsters;
                next.unplaced_monsters = zone.unplaced;
                next.charger = zone.charger;
                next.items.change_ground(zone.ground);
            } else {
                next.zones.parked.insert(area.id.clone(), Arc::new(zone));
            }
        }
        next.check_shifted_bodies()?;
        let rescued_carried = next
            .carriers
            .keys()
            .filter(|&&id| next.is_rescued_carrier(id))
            .count();
        alive += next.carriers.len().saturating_sub(rescued_carried);
        // A delayed creature can have followed the survivor to another map.
        let parked = next.zones.parked.values().flat_map(|z| &z.monsters);
        for m in next
            .zombies
            .iter()
            .chain(parked)
            .chain(next.contained_creatures())
        {
            next.validate_move_balance(m, bursts)?;
        }
        ensure!(
            generated
                .checked_sub(alive)
                .and_then(|n| (n as u64).checked_add(deaths.revivals))
                == Some(u64::from(s.kills) + deaths.non_player_deaths + deaths.deactivations)
                || next.debug_menu_unlocked(),
            "invalid kill count"
        );
        next.kills = s.kills;
        if native {
            next.validate_native_floors()?;
        }
        let own = next.control_training().cloned();
        next.restore_community(s.community.as_ref(), self.training(), own.as_ref())?;
        // A carried animal may have been caught or released since import.
        // Use the restored carrier contents for the two-hand check.
        ensure!(
            !next.hands_restricted()
                || !self
                    .weapon_instance()
                    .is_some_and(|id| next.is_two_handed(id)),
            "invalid two-handed loadout"
        );
        next.check_surgery_assistants()?;
        next.validate_conjurations()?;
        next.check_held_drinks()?;
        let pre_turret_rules = s
            .vehicles
            .as_ref()
            .is_some_and(|v| next.has_broken_stocked_turret(v))
            .then(|| next.item_rules())
            .transpose()?;
        next.restore_vehicles(s.vehicles.as_ref())?;
        next.check_footing()?;
        next.validate_companion_orders()?;
        next.validate_carriers()?;
        if s.elapsed_moves == 0 && self.items.native_inventory && self.tank_liquids_enabled() {
            ensure!(
                self.contaminated_vessels() == next.contaminated_vessels(),
                "changed original bottled water contamination"
            );
        }
        next.restore_feedback(self, s)?;
        next.restore_mobility(s.mobility.as_ref())?;
        next.validate_mount()?;
        next.validate_companion_clocks()?;
        ensure!(
            !next.mutation_powered("SHELL2")
                || (!next.swimming() && next.boarded_vehicle().is_none()),
            "invalid shell position"
        );
        next.restore_environment(s.environment.as_ref())?;
        next.check_field_kinds(s.field_kinds)?;
        next.check_faction_rules(s.faction_rules)?;
        next.restore_traps(s.traps.as_ref(), &mut ids)?;
        next.restore_timed_events(&s.timed_events)?;
        next.restore_backlog(&s.backlog)?;
        next.restore_vitamins(&s.vitamins)?;
        next.restore_senses(s.senses.as_ref())?;
        next.validate_pursuits()?;
        if next.in_wave(super::gates::W_FLOATING_CARGO_SHIP) {
            next.clear_active_deck_offscreen();
        }
        next.validate_offscreen()?;
        next.validate_work_site()?;
        next.restore_pet_stash(self, s.pet_stash_activity.as_ref())?;
        next.restore_animal_work(self, s.animal_work)?;
        next.restore_loot_zones(s.loot_zones.as_ref())?;
        if let Some(before) = pre_turret_rules {
            ensure!(before == s.item_rules, "saved item rules changed");
            let _ = next.item_rules()?;
        } else {
            ensure!(
                next.item_rules()? == s.item_rules,
                "saved item rules changed"
            );
        }
        #[cfg(feature = "lua")]
        next.restore_lua_session(s.lua_storage.as_ref())?;
        ensure!(
            next.survivor
                .map_or(true, |s| s.stamina <= next.stamina_max()),
            "invalid saved stamina"
        );
        next.validate_mana()?;
        next.validate_features(self)?;
        next.validate_distant_chat()?;
        ensure!(
            (s.facing.is_none() && !s.face_left) || next.in_wave(super::gates::SURVIVOR_FACING),
            "facing needs newer rules"
        );
        ensure!(
            s.overmap_hordes.is_empty()
                || (next.in_wave(super::gates::UI_OVERMAP_OVERLAYS)
                    && s.overmap_hordes.len() <= 4096
                    && s.overmap_hordes
                        .iter()
                        .all(|h| h.size > 0 && (-10..=10).contains(&h.at[2]))),
            "invalid overmap hordes"
        );
        next.facing = s.facing;
        next.face_left = s.face_left;
        next.overmap_hordes = s.overmap_hordes.clone();
        next.pool_sprinkler_tanks();
        *self = next;
        Ok(())
    }

    fn restore_player(&mut self, s: &WorldSnapshot) -> Result<()> {
        let data = self.map.catalog();
        ensure!(
            s.survivor.is_some() == self.survivor.is_some()
                && s.training.is_some() == self.training.is_some()
                && s.needs.is_some() == self.needs.is_some()
                && s.senses.is_some() == self.senses.is_some()
                && s.injuries.is_some() == self.injuries.is_some()
                && s.combat.is_some() == self.combat_enabled()
                && s.ranged.is_some() == self.ranged_enabled()
                && s.square_distance == (self.distance == Distance::Square)
                && s.manual_pickup == self.manual_pickup
                && s.dangerous_pickups == self.dangerous_pickups
                && s.weapon_wear == self.weapon_wear,
            "saved simulation rules do not match"
        );
        if let Some(profile) = s.survivor {
            // The active trait set is validated after the Lua session loads.
            profile.validate_with_max(u32::MAX)?;
            let mut original = self.survivor.context("missing original survivor")?;
            if let Some(learned) = &s.training {
                let initial = self.training.as_ref().context("training disabled")?;
                ensure!(
                    learned.rust_mode.is_none() || self.in_wave(super::gates::SM_EXERCISE),
                    "skill rust requires newer rules"
                );
                ensure!(
                    !learned.rust_changed || self.in_wave(super::gates::UI_WORLD_OPTIONS),
                    "a changed skill rust requires newer rules"
                );
                ensure!(
                    !matches!(learned.rust_mode, Some(crate::character::SkillRust::Off)),
                    "invalid skill rust mode"
                );
                if !self.debug_skills_boosted() {
                    learned.validate_training(
                        initial,
                        self.scenario_origin().map(|_| self.map.catalog()),
                    )?;
                }
                ensure!(
                    self.in_wave(super::gates::SM_STAT_GROWTH) || learned.stat_growth.is_none(),
                    "stat growth requires a newer wave"
                );
                let filtered = s.bionics.as_ref().is_some_and(|b| b.filtered());
                if !self.debug_healed() && !self.debug_time_jumped() {
                    self.check_mood(
                        learned,
                        initial,
                        s.elapsed_moves,
                        s.ailments.as_ref(),
                        filtered,
                    )?;
                }
                original.melee = learned.level("melee");
            }
            ensure!(
                (profile.strength, profile.dexterity, profile.melee)
                    == (original.strength, original.dexterity, original.melee),
                "changed survivor abilities"
            );
        }
        if let Some(needs) = &s.needs {
            let overdose = self.is_drug_overdose(needs);
            if !self.debug_healed() && !self.debug_time_jumped() {
                needs.validate_patient_with(
                    s.hp,
                    self.disease_progression_enabled(),
                    self.parasites_enabled(),
                    s.elapsed_moves,
                    overdose,
                )?;
            }
            let initial_symptoms = self.needs().and_then(|n| n.effect_symptoms);
            ensure!(
                needs.effect_symptoms.is_some() == initial_symptoms.is_some()
                    && needs
                        .effect_symptoms
                        .map_or(true, |e| e.valid(s.elapsed_moves))
                    && (s.elapsed_moves > 0
                        || s.ailments.is_some()
                        || needs.effect_symptoms == initial_symptoms),
                "invalid timed symptom state"
            );
            if s.elapsed_moves == 0 && needs.disease.is_some() {
                let initial = self.needs.as_ref().context("missing initial needs")?;
                ensure!(
                    needs.disease == initial.disease
                        && needs.sickness_seconds == initial.sickness_seconds
                        && needs.parasites == initial.parasites
                        && needs.infestation == initial.infestation,
                    "changed initial disease state"
                );
            }
        }
        self.needs = s.needs.clone();
        let female = self.training.as_ref().is_some_and(|t| t.female);
        self.training = s.training.clone();
        if let Some(t) = &mut self.training {
            t.temper_morale = self.pet_play.is_some();
            t.female = female;
            // News of one action, which no save holds either.
            t.gains.clear();
        }
        self.survivor = s.survivor;
        self.elapsed_moves = s.elapsed_moves;
        self.restore_mutations(s.mutations.as_ref())?;
        let modifiers = self.mutation_modifiers();
        let strength = self.body_strength();
        self.injuries = s.injuries.clone();
        let care = self.dressing_care();
        if let Some(health) = &mut self.injuries {
            let strength = strength.context("missing injured survivor")?;
            ensure!(
                health.restore_mutated_health(
                    strength,
                    data.injury_rules(),
                    modifiers,
                    care.as_ref(),
                )? == s.hp,
                "invalid vital health"
            );
        }
        ensure!(
            s.hp <= PLAYER_MAX_HP
                && (!s.running || !self.mutation_powered("SHELL2"))
                && (!s.running
                    || (self.survivor.is_some()
                        && self.injuries.as_ref().map_or(true, Injuries::can_run))),
            "invalid survivor state"
        );
        self.hp = s.hp;
        self.running = s.running;
        self.combat = s.streams.combat;
        self.drop_rolls = s.streams.drops;
        self.hit_rolls = s.streams.hits;
        self.wear_rolls = s.streams.wear;
        self.shield_rolls = s.streams.shields;
        self.injury_rolls = s.streams.injuries;
        Ok(())
    }

    fn restore_feedback(&mut self, initial: &World<'_>, s: &WorldSnapshot) -> Result<()> {
        let data = self.map.catalog();
        let last = s.inventory.last_id;
        self.combat_rules = s
            .combat
            .as_ref()
            .map(|c| c.restore(self, initial, s.elapsed_moves, last))
            .transpose()?;
        if let Some(report) = self.combat_report() {
            for attack in &report.attacks {
                if let Some(id) = &attack.technique {
                    let t = data.technique(id).context("unknown reported technique")?;
                    let hit = matches!(
                        attack.result,
                        crate::HitResult::Hit | crate::HitResult::Critical
                    );
                    let critical = attack.result == crate::HitResult::Critical;
                    let valid_roll = if self.martial_selection_enabled() {
                        if t.selection.miss_recovery {
                            !hit
                        } else if t.dodge_counter || t.block_counter {
                            hit && t.permits_hit(false)
                        } else {
                            hit && self.technique_is_attack(t) && t.permits_hit(critical)
                        }
                    } else {
                        hit && (critical || !t.effects.critical_only)
                    };
                    let known = self.known_styles().any(|s| s.techniques.contains(id))
                        || self.martial_selection_enabled()
                            && data.has_weapon_technique(
                                id,
                                attack.weapon_attack.as_ref().map(|a| a.weapon.as_str()),
                            );
                    ensure!(
                        self.martial_techniques_enabled()
                            && known
                            && valid_roll
                            && self.technique_supported(t)
                            && !t.grab_break
                            && attack.attacker == crate::Combatant::Player
                            && matches!(attack.defender, crate::Combatant::Monster(_))
                            && attack.source == crate::AttackSource::Melee
                            && !attack.retaliation,
                        "invalid reported technique"
                    );
                }
            }
        }
        ensure!(
            self.ranged.as_ref().and_then(RangedState::pulse_rules)
                == s.ranged.as_ref().and_then(RangedState::pulse_rules),
            "robot pulse rules changed"
        );
        ensure!(
            self.ranged.as_ref().and_then(RangedState::cover_rules)
                == s.ranged.as_ref().and_then(RangedState::cover_rules),
            "cover rules changed"
        );
        self.ranged = s.ranged.clone();
        if let Some(state) = &self.ranged {
            combat::validate_ranged(self, initial, state, last)?;
        }
        self.validate_fuses(initial)?;
        let f = &s.feedback;
        self.last_treated = f.treated;
        self.last_hit = f.last_hit;
        self.healed = f.healed;
        self.stopped_running = f.stopped_running;
        ensure!(
            f.peeked.map_or(true, |at| {
                self.in_wave(super::gates::UI_LOOK)
                    && self.hp > 0
                    // A peek is kept only after its moves are paid.
                    && self.elapsed_moves > 0
                    && self.map.at(at).is_some()
                    && at != self.player
                    && at.x.abs_diff(self.player.x) <= 1
                    && at.y.abs_diff(self.player.y) <= 1
            }),
            "invalid peeked square"
        );
        self.peeked = f.peeked;
        ensure!(
            f.peeked_edge.map_or(true, |dir| {
                f.peeked.is_none()
                    && self.in_wave(super::gates::UI_LOOK)
                    && self.in_wave(super::gates::W_INTERIOR)
                    && self.hp > 0
                    && self.elapsed_moves > 0
                    && self.can_peek_neighbor(dir)
            }),
            "invalid neighboring peek"
        );
        self.peeked_edge = f.peeked_edge;
        self.damage_dealt = f.damage_dealt;
        self.damage_taken = f.damage_taken;
        ensure!(
            f.collapse.is_none() || self.in_wave(2),
            "a collapse needs the rules of wave 2"
        );
        self.collapse = f.collapse;
        ensure!(
            f.struck.as_ref().map_or(true, |struck| struck.valid(data)),
            "invalid sound of a blow"
        );
        self.struck = f.struck.clone();
        self.blocked_damage = f.blocked_damage;
        self.last_target = f
            .target
            .as_ref()
            .map(|kind| kind.resolve(data))
            .transpose()?;
        self.last_pickups = f
            .pickups
            .iter()
            .map(|(id, n)| {
                ensure!(*n > 0, "empty pickup record");
                ensure!(*n <= self.quantity_limit(), "impossible pickup count");
                Ok((resolve(data, id)?, *n))
            })
            .collect::<Result<_>>()?;
        ensure!(
            (f.own_pickups.is_empty() || self.in_wave(1))
                && f.own_pickups.len() as u64 <= f.pickups.iter().map(|p| u64::from(p.1)).sum()
                && f.own_pickups.iter().all(|id| (1..=last).contains(id)),
            "invalid record of items picked up"
        );
        self.own_pickups.clone_from(&f.own_pickups);
        ensure!(
            f.dropped.map_or(true, |note| {
                (1..=last).contains(&note.id)
                    && note.units > 0
                    && note.began <= s.elapsed_moves
                    && self.map.at(note.at).is_some()
            }),
            "invalid record of a drop"
        );
        self.last_drop = f.dropped;
        ensure!(
            f.rust.windows(2).all(|ids| ids[0] < ids[1])
                && f.rust.iter().all(|&id| self.valid_rust(id)),
            "invalid salt water damage record"
        );
        self.last_rust.clone_from(&f.rust);
        ensure!(
            f.rising.is_none() || self.in_wave(2),
            "a rising body needs the rules of wave 2"
        );
        self.rising = f.rising;
        let now = s.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
        ensure!(
            (f.faded.is_empty() || self.in_wave(1))
                && f.faded.len() <= FADED_LIMIT
                && f.faded.windows(2).all(|pair| pair[0] <= pair[1])
                && f.faded.iter().all(|&(turn, _)| turn <= now),
            "invalid record of vanished items"
        );
        self.faded = f
            .faded
            .iter()
            .map(|(turn, id)| Ok((*turn, resolve(data, id)?)))
            .collect::<Result<_>>()?;
        self.last_weapon_wear = if let Some((id, name, destroyed)) = &f.wear {
            ensure!(*id > 0 && *id <= last, "invalid weapon wear record");
            Some(WeaponWearEvent {
                id: *id,
                kind: resolve(data, name)?,
                destroyed: *destroyed,
            })
        } else {
            None
        };
        Ok(())
    }
}

#[cfg(test)]
mod parallel_tests {
    use super::*;
    use crate::{
        parallel::{DispatchOrder, Options, PoolKind},
        MapSpec, Point, Wave,
    };
    use serde_json::json;

    /// What: `restore_snapshot_parallel` matches single-threaded restore bytes
    /// and returns the lowest-index zone error under `T in [1, 2, 7, 32]` and
    /// `DispatchOrder::Reverse`. Why: `[SAFE-PARALLEL-3]` regenerates zones
    /// concurrently before committing in `s.zones` order. How: build a 5-zone
    /// snapshot, restore across all thread/order pairs, and inject two faults.
    #[test]
    fn restore_snapshot_parallel_matches_single_thread_and_preserves_error_order() {
        let data = crate::catalog::checkout::data();
        let make_floor = || {
            let spec: MapSpec = serde_json::from_value(
                json!({"rows": [".....", ".....", "....."], "fill_ter": "t_dirt"}),
            )
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w
        };
        let mut world = make_floor();
        for id in ["z1", "z2", "z3", "z4"] {
            world.enter_zone(id, Some(make_floor())).unwrap();
        }
        let snap = world.snapshot().unwrap();
        let run = |opts: Options| {
            let mut into = make_floor();
            into.restore_snapshot_parallel(
                &snap,
                opts,
                |id| {
                    assert_ne!(id, "valley", "prepare_zone must not run for valley");
                    Ok((id.to_owned(), make_floor()))
                },
                |id, (prep_id, floor)| {
                    assert_eq!(prep_id, id, "zone slot shifted");
                    Ok(floor)
                },
            )
            .unwrap();
            serde_json::to_vec(&into.snapshot().unwrap()).unwrap()
        };
        let base = run(Options::new(PoolKind::Batch).with_threads(1));
        for threads in [2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let opts = Options::new(PoolKind::Batch)
                    .with_threads(threads)
                    .with_order(order);
                assert_eq!(run(opts), base, "threads={threads} order={order:?}");
            }
        }

        let err_run = |opts: Options| {
            let mut into = make_floor();
            into.restore_snapshot_parallel(
                &snap,
                opts,
                |id| {
                    if id == "z2" || id == "z4" {
                        anyhow::bail!("zone fault {id}");
                    }
                    Ok(make_floor())
                },
                |_, floor| Ok(floor),
            )
            .unwrap_err()
            .to_string()
        };
        let base_err = err_run(Options::new(PoolKind::Batch).with_threads(1));
        assert_eq!(base_err, "zone fault z2");
        for threads in [2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let opts = Options::new(PoolKind::Batch)
                    .with_threads(threads)
                    .with_order(order);
                assert_eq!(err_run(opts), base_err, "threads={threads} order={order:?}");
            }
        }
    }

    /// Checks: `FLIGHT_MAX_TILES` (`1 << 25`) raises the snapshot save/restore
    /// tile cap only from `V_FLIGHT` on, leaving `0.220.0` at `MAX_TILES`
    /// (`1 << 22`) while fitting 2,048 120×120 areas. Why: flying across
    /// 1,000+ areas exceeds 2²² tiles, while pre-flight saves keep the older
    /// limit. How: assert `max_tiles` and capacity math, then save and restore
    /// 257 zones of 128×128 tiles (4,210,688 > 2²²) at `0.220.0` and `CURRENT`.
    #[test]
    fn flight_tile_budget_gates_save_and_restore() {
        let pre = Wave::of_release("0.220.0").unwrap();
        assert_eq!(max_tiles(None), MAX_TILES);
        assert_eq!(max_tiles(Some(pre)), MAX_TILES);
        assert_eq!(max_tiles(Some(Wave::CURRENT)), FLIGHT_MAX_TILES);
        assert_eq!(FLIGHT_MAX_TILES, 1 << 25);
        const _: () = assert!(2048 * 120 * 120 <= FLIGHT_MAX_TILES);

        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(128); 128],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let big = spec.build(data).unwrap();
        let zone = Arc::new(crate::world::zones::Zone {
            map: big.clone(),
            player: Point { x: 0, y: 0 },
            ground: crate::world::items::Ground::empty(),
            monsters: Vec::new(),
            unplaced: 0,
            charger: None,
            paused_at: 0,
        });
        let make = |wave: Wave| {
            let mut w = World::new(big.clone(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            for i in 0..256 {
                w.zones.parked.insert(format!("z{i}"), Arc::clone(&zone));
            }
            w
        };

        let old = make(pre);
        let err = old.snapshot().unwrap_err().to_string();
        assert!(err.contains("too many loaded tiles"), "{err}");

        let flying = make(Wave::CURRENT);
        let snap = flying.snapshot().unwrap();
        let mut into = World::new(big.clone(), Point { x: 0, y: 0 }).unwrap();
        into.enable_wave(Wave::CURRENT).unwrap();
        into.restore_snapshot(&snap, |_| {
            let mut z = World::new(big.clone(), Point { x: 0, y: 0 }).unwrap();
            z.enable_wave(Wave::CURRENT).unwrap();
            Ok(z)
        })
        .unwrap();

        let mut old_into = World::new(big.clone(), Point { x: 0, y: 0 }).unwrap();
        old_into.enable_wave(pre).unwrap();
        let mut downgraded = snap;
        downgraded.wave = Some(pre);
        let rerr = old_into
            .restore_snapshot(&downgraded, |_| {
                let mut z = World::new(big.clone(), Point { x: 0, y: 0 }).unwrap();
                z.enable_wave(pre).unwrap();
                Ok(z)
            })
            .unwrap_err()
            .to_string();
        assert!(rerr.contains("too many loaded tiles"), "{rerr}");
    }
}
