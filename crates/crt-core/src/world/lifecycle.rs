//! Track each body by its original spawn slot. Reviving the same monster
//! never rolls or duplicates its equipment. Each slot has at most one body.

mod births;
mod blood;
pub(super) use births::SlotRange;
#[cfg(test)]
pub(super) use births::CHAR;
pub(in crate::world) use births::{Birth, BirthCause, Newborn, NECROMANCY};
pub(super) use offspring::Side;
mod breeding;
pub(super) use breeding::State as Breeding;
pub(in crate::world) mod butchery;
pub use butchery::Carved;
mod catches;
mod decay;
mod deployment;
pub(super) use deployment::RobotOrigin;
pub use deployment::{DeployedRobot, RobotDeployment};
pub(in crate::world) mod dissection;
mod fungus;
mod harvest;
pub(super) use fungus::Conversion;
mod imported;
mod migration;
pub use migration::{
    HordeSighting, OvermapHorde, OFFSCREEN_MONSTERS, OFFSCREEN_TURNS, OFFSCREEN_ZONES,
};
mod native;
mod offspring;
pub(super) use offspring::Offspring;
mod restore;
mod spores;
pub(in crate::world) mod thralls;
pub use thralls::Zlave;
mod yields;
mod zombify;
pub use zombify::BurnResult;

use super::rules;
use super::{Monster, World, MOVES_PER_TURN};
use crate::{catalog::CorpseRules, Map, MonsterDefinition, Point, ZombieKind};
use anyhow::{ensure, Context, Result};
pub use harvest::ButcheryReport;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const HOUR: u64 = 3600 * MOVES_PER_TURN as u64;
const DAY: u64 = 24 * HOUR;
// Bound malformed or cyclic content even after a very long absence.
const MAX_STAGES: usize = 32;
const REVIVAL: u64 = 6 * HOUR;

/// What got up in the sight of the survivor. From wave 2 on the game tells of
/// it, and a wait ends there.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rising {
    Corpse,
    Robot,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corpse {
    pub slot: usize,
    pub monster: String,
    pub position: Point,
    pub died_at: u64,
    pub revive_at: Option<u64>,
    pub pulped: bool,
    /// Accumulated rot in equivalent seconds at 18°C. Inorganic bodies and
    /// games started before corpse decay have no spoilage clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_seconds: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "crate::world::lifecycle::decay::no_remainder"
    )]
    rot_remainder: u32,
    /// BN item damage from the last hit, 0 to 4000. Only with yield rules.
    #[serde(default, skip_serializing_if = "no_damage")]
    pub damage: u16,
    /// The last hit tore the body apart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gibbed: bool,
    /// What butchering has done to it.
    #[serde(
        default,
        deserialize_with = "cut_body",
        skip_serializing_if = "Carved::is_empty"
    )]
    carved: Carved,
    /// Charges of water that an implant left in the body. `None` means that
    /// none was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_left: Option<u16>,
    /// Cumulative burn damage accumulated on this corpse. Omitted when zero.
    #[serde(default, skip_serializing_if = "zombify::no_burn")]
    pub burnt: u32,
    /// Cut to rise as a zombie slave, BN's item variable `zlave`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zlave: Option<Zlave>,
}

fn cut_body<'de, D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Carved, D::Error> {
    let carved = Carved::deserialize(from)?;
    if carved.is_empty() {
        return Err(serde::de::Error::custom("an empty record of cuts"));
    }
    Ok(carved)
}

fn no_damage(n: &u16) -> bool {
    *n == 0
}

impl Corpse {
    /// BN's item::damage_level(4), from 0 for a sound body to 4.
    pub fn damage_level(&self) -> u8 {
        yields::damage_level(self.damage.into())
    }

    /// What butchering has done to the body.
    pub fn carved(&self) -> &Carved {
        &self.carved
    }

    /// A body that is pulped or cut never gets up again.
    pub fn can_rise(&self) -> bool {
        !self.pulped && self.carved.is_empty()
    }

    /// The mod Civilians is done with a body that is pulped or badly
    /// dressed.
    pub fn spent(&self) -> bool {
        self.pulped || self.carved.badly_dressed()
    }

    /// Pulping hits a body until its damage is the maximum.
    pub(in crate::world) fn smash(&mut self, yields: bool) {
        self.pulped = true;
        self.revive_at = None;
        if yields {
            self.damage = 4000;
        }
    }

    /// Restore: damage exists only with yield rules, and it pulps a body at
    /// the maximum. NOGIB species are never torn but leave no body.
    fn check_damage(&self, yields: bool, nogib: bool) -> Result<()> {
        ensure!(
            if yields {
                self.damage <= 4000
                    && (self.damage == 4000) == self.pulped
                    && (!self.gibbed || self.damage == 4000 && !nogib)
            } else {
                self.damage == 0 && !self.gibbed
            },
            "invalid body damage"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fate {
    evolved: bool,
    /// Native checks are elapsed moves, independent of zone arrival.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    native_checks: Vec<u64>,
    /// Cumulative days, derived again at load time from the original slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stages: Vec<u64>,
    /// Forms named by a Lua `on_monster_try_evolve` hook, keyed by stage index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    forms: BTreeMap<usize, String>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    fungus: Option<Conversion>,
    revivals: u32,
    /// Deaths from a direct attack by another creature carry no player credit.
    // The first saves could only record losses of an animal or mech.
    #[serde(default, rename = "mount_losses", skip_serializing_if = "no_losses")]
    non_player_deaths: u32,
    /// monexamine::deactivate_pet turned the robot into its item. It left
    /// no corpse and gave no kill credit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deactivated: bool,
    dead: bool,
    remains: Option<Corpse>,
    /// What changed the body or raised it, oldest first. Games older than
    /// the record only count their revivals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    body: Vec<births::BodyEvent>,
    /// When a change of species started the rot of the body. An action that
    /// is still being played must not age the body for the time before.
    #[serde(skip)]
    rots_from: u64,
}

fn no_losses(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Population {
    arrived: u64,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    spores: Option<spores::Release>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    deployments: Vec<deployment::Birth>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    broods: Vec<offspring::Birth>,
    /// Every other permanent creature that appeared during play.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    births: Vec<births::Birth>,
    /// Bodies that a BN save left here. Nobody in this game died for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bodies: Vec<imported::Body>,
    changed: BTreeMap<usize, Fate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    visitors: BTreeMap<usize, migration::Origin>,
    /// Cached `changed` slots whose corpse currently has `age_seconds.is_some()`.
    #[serde(skip)]
    rotting_fates: Option<BTreeSet<usize>>,
    /// Cached `bodies` indices whose corpse currently has `age_seconds.is_some()`.
    #[serde(skip)]
    rotting_imported: Option<BTreeSet<usize>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lifecycle {
    rules: u64,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    native_evolution: Option<super::bn_save::NativeEvolution>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    fungus: Option<fungus::Rules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decay_rules: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    death_rules: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    offspring_rules: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    blast_rules: Option<u64>,
    /// BN's harvest amounts, body damage, mood and splatter.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    yield_rules: Option<u64>,
    /// Feedback of the last action, like the combat log in the snapshot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flames: Vec<super::FlameDeath>,
    #[serde(skip)]
    seed: u64,
    #[serde(with = "crate::world::arc_map")]
    zones: BTreeMap<String, std::sync::Arc<Population>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pursuits: BTreeMap<String, migration::Pursuit>,
    /// The clock and the budget of each place that was left.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    offscreen: BTreeMap<String, migration::Offscreen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hordes: Option<migration::Hordes>,
}

impl Lifecycle {
    #[cfg(test)]
    pub(super) fn zone_ptr(&self, zone: &str) -> usize {
        std::sync::Arc::as_ptr(&self.zones[zone]) as usize
    }

    pub(super) fn flames(&self) -> &[super::FlameDeath] {
        &self.flames
    }

    pub(super) fn record_flames(&mut self, death: super::FlameDeath) {
        self.flames.push(death);
    }

    pub(super) fn clear_flames(&mut self) {
        self.flames.clear();
    }

    fn corpse_rules(&self) -> CorpseRules {
        if self.yield_rules.is_some() {
            CorpseRules::Callbacks
        } else if self.blast_rules.is_some() {
            CorpseRules::Blasts
        } else if self.offspring_rules.is_some() {
            CorpseRules::Offspring
        } else if self.death_rules.is_some() {
            CorpseRules::Effects
        } else {
            CorpseRules::Original
        }
    }
}

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl<'a> Monster<'a> {
    pub(in crate::world) fn transform(&mut self, def: &'a MonsterDefinition) {
        let old_max = self.max_hp();
        self.matured |=
            def.life.breeding.dated() && self.definition.is_some_and(|d| !d.life.breeding.dated());
        self.kind = ZombieKind::Dynamic(&def.id);
        self.definition = Some(def);
        self.stats = def.stats();
        self.hp =
            (u32::from(self.hp) * u32::from(self.max_hp())).div_ceil(u32::from(old_max)) as u16;
        if let Some(native) = &mut self.native {
            std::sync::Arc::make_mut(native).transform();
        }
        let disarmed = self.disarmed();
        let friendly_until = self.timers.friendly_until;
        let burning_until = self.timers.burning_until;
        let care = self.timers.care;
        let held = self.timers.held;
        let leash = self.timers.leash;
        let nickname = self.timers.nickname.take();
        let bag = self.timers.bag.take();
        let armor = self.timers.pet_armor;
        let bond = self.timers.pet_bond;
        let training = self.timers.pet_training;
        let play = self.timers.pet_play.filter(|p| {
            if p.training {
                def.pet_training.is_some()
            } else {
                def.flags.contains("CANPLAY")
            }
        });
        let thrall = self.timers.thrall;
        let mut state = std::mem::take(&mut self.timers.state);
        state.change_species(def);
        self.timers = Default::default();
        self.timers.state = state;
        self.timers.disarmed = disarmed;
        self.timers.thrall = thrall;
        self.timers.friendly_until = friendly_until;
        if def.flammable() {
            self.timers.burning_until = burning_until;
        }
        self.timers.care = care;
        self.timers.held = held;
        self.timers.leash = leash;
        self.timers.nickname = nickname;
        self.timers.bag = bag;
        self.timers.pet_armor = armor;
        self.timers.pet_bond = bond;
        self.timers.pet_training = training;
        self.timers.pet_play = play;
        self.last_seen = None;
        self.credit = 0;
    }
}

impl Population {
    fn born(&self, slot: usize) -> u64 {
        self.birthday(slot).unwrap_or(self.arrived)
    }

    /// None for a creature that came with the map.
    fn birthday(&self, slot: usize) -> Option<u64> {
        self.spore_birth(slot)
            .or_else(|| self.robot_birth(slot))
            .or_else(|| self.offspring_birth(slot))
            .or_else(|| self.recorded_birth(slot))
    }

    fn new(arrived: u64) -> Self {
        Self {
            arrived,
            spores: None,
            deployments: Vec::new(),
            broods: Vec::new(),
            births: Vec::new(),
            bodies: Vec::new(),
            changed: BTreeMap::new(),
            visitors: BTreeMap::new(),
            rotting_fates: None,
            rotting_imported: None,
        }
    }

    /// Keep the active rotting-corpse index aligned with `changed[slot]`.
    fn sync_rotting_fate(&mut self, slot: usize) {
        let Some(set) = &mut self.rotting_fates else {
            return;
        };
        let rotting = self
            .changed
            .get(&slot)
            .and_then(|f| f.remains.as_ref())
            .is_some_and(|c| c.age_seconds.is_some());
        if rotting {
            set.insert(slot);
        } else {
            set.remove(&slot);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn grow<'a>(
        &mut self,
        map: &Map<'a>,
        monsters: &mut [Monster<'a>],
        now: u64,
        seed: u64,
        id: &str,
        // Whether forms change again, and the wave that restarts named attacks.
        (advanced, wave): (bool, Option<rules::Wave>),
        pace: &crate::setup::Pace,
        allow_evolve: &mut dyn FnMut(&str, &str, &str) -> Option<String>,
    ) {
        for actor in monsters {
            if actor.is_passing()
                || actor.native.as_ref().is_some_and(|m| m.evolution.is_some())
                || self
                    .changed
                    .get(&actor.spawn_index)
                    .is_some_and(|f| !f.native_checks.is_empty())
            {
                continue;
            }
            let slot = actor.spawn_index;
            let (home, original, born) =
                migration::origin(&self.visitors, id, slot, self.born(slot));
            let born = actor.mission_pet.as_ref().map_or(born, |p| p.at);
            // Days since the cataclysm for those that came with the map.
            let age = now.saturating_sub(born) / DAY + pace.delay;
            if age == 0 {
                continue;
            }
            while let Some((days, def)) =
                (map.catalog()).growth(actor.kind.id(), seed, home, original, pace)
            {
                let history = self.changed.get(&slot);
                if history.is_some_and(|f| (!advanced && f.evolved) || f.stages.len() >= MAX_STAGES)
                {
                    break;
                }
                let due = days
                    + history
                        .and_then(|f| f.stages.last())
                        .copied()
                        .unwrap_or_default();
                if due > age
                    || !map
                        .at(actor.position)
                        .is_some_and(|c| def.allows_water_depth(c))
                {
                    break;
                }
                let Some(into) = allow_evolve(actor.kind.id(), actor.kind.id(), &def.id) else {
                    break;
                };
                let planned = def.id.clone();
                // An unknown name of a script leaves the planned form.
                let def = map.catalog().monster_definition(&into).unwrap_or(def);
                actor.transform(def);
                actor.restart_named_attacks(map.catalog(), now, wave);
                let fate = self.changed.entry(slot).or_default();
                if def.id != planned {
                    let stage = if advanced { fate.stages.len() } else { 0 };
                    fate.forms.insert(stage, def.id.clone());
                }
                fate.evolved = true;
                if !advanced {
                    break;
                }
                fate.stages.push(due);
            }
        }
    }

    fn revive(&mut self, world: &mut World<'_>, now: u64) {
        for (&slot, fate) in &mut self.changed {
            let Some(body) = &fate.remains else { continue };
            let Some(when) = body.revive_at else { continue };
            if when > now {
                continue;
            }
            let pos = body.position;
            let Some(def) = world.map.catalog().monster_definition(&body.monster) else {
                continue;
            };
            if !world.room_to_rise(pos, def)
                || def.flags.contains("REVIVE_SPECIAL") && distance(world.player, pos) > 3
            {
                continue;
            }
            fate.raise(world, slot, pos, def, &births::REANIMATION);
            world.note_rising(pos, def);
        }
    }
}

impl World<'_> {
    /// The body that rose where the survivor could see it, during the last
    /// action.
    pub fn rising(&self) -> Option<Rising> {
        self.rising
    }

    /// A sleeper sees nothing.
    pub(in crate::world) fn note_rising(&mut self, at: Point, def: &MonsterDefinition) {
        let asleep = self.needs.as_ref().is_some_and(|n| n.sleeping);
        if self.in_wave(2) && !asleep && self.can_see(at) {
            self.rising = Some(if def.species.contains("ROBOT") {
                Rising::Robot
            } else {
                Rising::Corpse
            });
        }
    }

    /// How long the dead stay down, after REVIVIFICATION_FREQUENCY in hours.
    pub(in crate::world) fn revival_wait(&self) -> u64 {
        self.asked_int("REVIVIFICATION_FREQUENCY")
            .map_or(REVIVAL, |hours| hours as u64 * HOUR)
    }

    /// How fast monsters change their form in this world.
    pub(in crate::world) fn growth_pace(&self) -> crate::setup::Pace {
        let options = self.map.catalog().options();
        let mods = self.in_wave(crate::world::gates::UI_WORLD_SETUP);
        let calendar = self.companion_calendar();
        let mut pace = crate::setup::Pace::new(options, mods, calendar.season_days());
        // A scenario with a season knows no delay.
        let first = calendar.at(0).days as i64;
        let since = self.cataclysm.map(|at| first - at.div_euclid(24 * 3600));
        if since != Some(pace.delay as i64) {
            pace.delay = 0;
        }
        pace
    }

    pub fn enable_lifecycle(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.zones.parked.is_empty()
                && self.lifecycle.is_none(),
            "monster lifecycle requires a new world"
        );
        let yields = self.in_wave(crate::world::gates::ITEMS_BUTCHERY_YIELDS);
        let yield_rules = yields
            .then(|| self.map.catalog().yield_hash())
            .transpose()?;
        let mut start = Population::new(0);
        let cuts = yields && self.butchery_data();
        start.bodies = self.adopt_bodies(seed, yields, cuts);
        self.lifecycle = Some(Lifecycle {
            rules: self.map.catalog().life_hash(seed)?,
            native_evolution: None,
            decay_rules: None,
            death_rules: None,
            offspring_rules: None,
            blast_rules: None,
            yield_rules,
            flames: Vec::new(),
            fungus: None,
            seed,
            zones: BTreeMap::from([(self.active_zone().into(), std::sync::Arc::new(start))]),
            pursuits: BTreeMap::new(),
            offscreen: BTreeMap::new(),
            hordes: None,
        });
        Ok(())
    }

    /// New campaigns keep concrete death effects separate from periodic
    /// evolution and decay so earlier snapshots retain their corpse rules.
    pub fn enable_death_effects(&mut self) -> Result<()> {
        let bile = self.in_wave(1);
        let life = self.lifecycle.as_mut().context("missing lifecycle")?;
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && life.death_rules.is_none(),
            "death effects require a new world"
        );
        let data = self.map.catalog();
        let mut rules = data.death_hash()?;
        if bile {
            rules = data.bile_hash(rules)?;
        }
        life.death_rules = Some(rules);
        self.items.exact_wrecks = true;
        Ok(())
    }

    /// Enable on-death pressure, ignition and burning on a new campaign.
    pub fn enable_death_blasts(&mut self) -> Result<()> {
        let life = self.lifecycle.as_mut().context("missing lifecycle")?;
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && life.offspring_rules.is_some()
                && life.blast_rules.is_none(),
            "death blasts require a new world with death spawns"
        );
        life.blast_rules = Some(self.map.catalog().death_blast_hash()?);
        Ok(())
    }

    /// A creature event must not shift melee, shooting or drop rolls, or
    /// depend on the order in which other targets were processed.
    pub(super) fn lifecycle_rolls(
        &self,
        slot: usize,
        at: u64,
        event: &[u8],
    ) -> crate::random::Random {
        let mut key = crate::fingerprint::Fingerprint::new();
        let seed = self.lifecycle.as_ref().expect("lifecycle enabled").seed;
        key.record(&(seed, self.active_zone(), slot, at, event))
            .expect("event identity");
        crate::random::Random(key.finish())
    }

    pub fn death_blasts_enabled(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|s| s.blast_rules.is_some())
    }

    pub fn death_effects_enabled(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|s| s.death_rules.is_some())
    }

    #[cfg(feature = "lua")]
    pub(super) fn civilian_seed(&self) -> u64 {
        self.lifecycle.as_ref().map_or(0, |s| s.seed)
    }
    pub(super) fn civilian_arrival(&self, id: &str) -> u64 {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(id))
            .map_or(0, |z| z.arrived)
    }
    pub fn lifecycle_enabled(&self) -> bool {
        self.lifecycle.is_some()
    }

    pub fn corpses(&self) -> impl Iterator<Item = &Corpse> {
        self.corpses_of(self.active_zone())
    }

    /// Removes every corpse at `p` in the active zone and returns their monster ids.
    pub(in crate::world) fn bury_corpses_at(&mut self, p: Point) -> Vec<String> {
        let zone = self.active_zone().to_owned();
        let Some(state) = self.lifecycle.as_mut() else {
            return Vec::new();
        };
        let Some(area) = state.zones.get_mut(&zone) else {
            return Vec::new();
        };
        let has_corpse = area
            .changed
            .values()
            .any(|life| life.remains.as_ref().is_some_and(|c| c.position == p))
            || area
                .bodies
                .iter()
                .any(|body| body.remains.as_ref().is_some_and(|c| c.position == p));
        if !has_corpse {
            return Vec::new();
        }
        let area = std::sync::Arc::make_mut(area);
        let mut buried = Vec::new();
        for life in area.changed.values_mut() {
            if life.remains.as_ref().is_some_and(|c| c.position == p) {
                if let Some(corpse) = life.remains.take() {
                    buried.push(corpse.monster);
                }
            }
        }
        for body in &mut area.bodies {
            if body.remains.as_ref().is_some_and(|c| c.position == p) {
                if let Some(corpse) = body.remains.take() {
                    buried.push(corpse.monster);
                }
            }
        }
        buried
    }

    pub(in crate::world) fn corpses_of(&self, zone: &str) -> impl Iterator<Item = &Corpse> {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(zone))
            .into_iter()
            .flat_map(|p| {
                let own = p.changed.values().map(|life| &life.remains);
                own.chain(p.bodies.iter().map(|body| &body.remains))
            })
            .flatten()
    }

    /// Whether a creature died at `died` and its body was one of `monster`
    /// at `seen`. The body can have changed, risen or decayed since.
    pub(super) fn corpse_history(
        &self,
        zone: &str,
        slot: usize,
        (died, seen): (u64, u64),
        monster: &str,
    ) -> bool {
        let data = self.map.catalog();
        let Some(p) = self.lifecycle.as_ref().and_then(|s| s.zones.get(zone)) else {
            return false;
        };
        p.imported_body(slot, (died, seen), monster)
            || p.changed.get(&slot).is_some_and(|f| {
                f.revivals > 0
                    || (f.dead
                        && f.remains.as_ref().map_or(true, |body| {
                            body.died_at == died && f.body_was(data, monster, seen)
                        }))
            })
    }
    pub(super) fn quest_revival(&self, zone: &str, slot: usize) -> bool {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(zone))
            .and_then(|p| p.changed.get(&slot))
            .is_some_and(|f| f.revivals > 0)
    }
    pub(super) fn next_monster_slot(&self) -> usize {
        let live = self
            .zombies
            .iter()
            .rev()
            .find(|m| m.spawn_index < SlotRange::Births.start())
            .map_or(0, |m| m.spawn_index + 1)
            .max(self.after_retired_slot())
            .max(self.rescued_slot(self.active_zone()).map_or(0, |i| i + 1))
            .max(self.after_contained_slot());
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(self.active_zone()))
            .and_then(|z| z.changed.range(..SlotRange::Births.start()).next_back())
            .map_or(live, |(&slot, _)| live.max(slot + 1))
    }

    /// Next free monster slot in `zone`, covering both the active map and
    /// parked floors during carrier import.
    pub(super) fn next_monster_slot_in(&self, zone: &str) -> usize {
        if zone == self.active_zone() {
            return self.next_monster_slot();
        }
        let parked = self
            .zones
            .parked
            .get(zone)
            .and_then(|z| {
                z.monsters
                    .iter()
                    .rev()
                    .find(|m| m.spawn_index < SlotRange::Births.start())
                    .map(|m| m.spawn_index + 1)
            })
            .unwrap_or(0);
        let carried = self
            .carriers
            .values()
            .filter(|o| o.zone == zone && o.actor.spawn_index < SlotRange::Births.start())
            .map(|o| o.actor.spawn_index + 1)
            .max()
            .unwrap_or(0);
        let live = parked
            .max(carried)
            .max(self.rescued_slot(zone).map_or(0, |i| i + 1));
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(zone))
            .and_then(|z| z.changed.range(..SlotRange::Births.start()).next_back())
            .map_or(live, |(&slot, _)| live.max(slot + 1))
    }

    pub(super) fn record_death(
        &mut self,
        index: usize,
        player_kill: bool,
        consumed: bool,
        excess: u32,
    ) {
        let revival = self.revival_wait();
        let Some(s) = &mut self.lifecycle else {
            return;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let actor = &self.zombies[index];
        let slot = actor.spawn_index;
        let name = actor.kind.id();
        let rules = s.corpse_rules();
        let now = self.elapsed_moves;
        let pop = std::sync::Arc::make_mut(s.zones.get_mut(id).expect("zone"));
        let life = pop.changed.entry(slot).or_default();
        life.dead = true;
        life.non_player_deaths += u32::from(!player_kill);
        let def = self.map.catalog().monster_definition(name);
        if consumed || def.is_some_and(|d| !d.can_leave_corpse(rules)) {
            return;
        }
        let (damage, gibbed) = if rules == CorpseRules::Callbacks {
            yields::death_damage(excess, actor.max_hp().max(1))
        } else {
            (0, false)
        };
        if gibbed && def.is_some_and(|d| d.flags.contains("NOGIB")) {
            return;
        }
        let pulped = damage == 4000;
        let revive_at = def
            .filter(|d| !pulped && d.flags.contains("REVIVES"))
            .and_then(|_| now.checked_add(revival));
        life.remains = Some(Corpse {
            slot,
            monster: name.into(),
            position: actor.position,
            died_at: now,
            revive_at,
            pulped,
            carved: Carved::default(),
            damage,
            gibbed,
            age_seconds: (s.decay_rules.is_some()
                && def.is_some_and(|d| self.map.catalog().corpse_shelf_seconds(d) > 0))
            .then_some(0),
            rot_remainder: 0,
            water_left: None,
            burnt: 0,
            zlave: actor
                .timers
                .thrall
                .then(|| thralls::remains_of_thrall(s.seed, slot, now)),
        });
        pop.sync_rotting_fate(slot);
    }

    /// Every death on record, including those that nobody is credited with.
    /// A mission target counts as dead no matter who or what killed it.
    pub(super) fn creature_deaths(&self) -> u64 {
        let zones = self.lifecycle.iter().flat_map(|s| s.zones.values());
        u64::from(self.kills)
            + zones
                .flat_map(|zone| zone.changed.values())
                .map(|fate| u64::from(fate.non_player_deaths))
                .sum::<u64>()
    }

    /// Record a robot that left the map as an item, never as a body.
    pub(super) fn record_deactivation(&mut self, index: usize) {
        let Some(s) = &mut self.lifecycle else {
            return;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let life = std::sync::Arc::make_mut(s.zones.get_mut(id).expect("zone"))
            .changed
            .entry(self.zombies[index].spawn_index)
            .or_default();
        life.dead = true;
        life.deactivated = true;
    }

    pub(super) fn until_revival(&self, moves: u32) -> u32 {
        if self.lifecycle.is_none() {
            return moves;
        }
        let now = self.elapsed_moves;
        let limit = self
            .corpses()
            .filter_map(|c| c.revive_at)
            .filter(|&t| t > now)
            .min();
        let moves = limit.map_or(moves, |t| (t - now).min(u64::from(moves)) as u32);
        if let Some(clock) = self.lifecycle.as_ref().and_then(|l| l.native_evolution) {
            return u64::from(moves).min(clock.midnight(now)) as u32;
        }
        moves
    }

    pub(in crate::world) fn register_bare_lifecycle(&mut self, id: &str) {
        if let Some(s) = &mut self.lifecycle {
            s.zones
                .entry(id.to_owned())
                .or_insert_with(|| std::sync::Arc::new(Population::new(self.elapsed_moves)));
        }
    }

    /// Make sure that a drawn floor on which nobody has been keeps a list of
    /// its creatures, for one that arrives before the survivor.
    pub(super) fn count_population(&mut self, zone: &str) {
        let new = |s: &Lifecycle| !s.zones.contains_key(zone);
        if zone != self.active_zone() && self.lifecycle.as_ref().is_some_and(new) {
            let now = self.elapsed_moves;
            self.with_parked_area(zone, |world| world.advance_lifecycle(now, false));
        }
    }

    /// Whether nothing ever lived, died or was born in this zone.
    pub(in crate::world) fn lifecycle_untouched(&self, id: &str) -> bool {
        self.lifecycle.as_ref().map_or(true, |s| {
            !s.pursuits.contains_key(id)
                && s.zones.get(id).map_or(true, |p| {
                    p.spores.is_none()
                        && p.deployments.is_empty()
                        && p.broods.is_empty()
                        && p.births.is_empty()
                        && p.bodies.is_empty()
                        && p.changed.is_empty()
                        && p.visitors.is_empty()
                })
        })
    }

    pub(in crate::world) fn forget_lifecycle(&mut self, id: &str) {
        if let Some(s) = &mut self.lifecycle {
            s.zones.remove(id);
            s.offscreen.remove(id);
        }
    }

    pub(super) fn advance_lifecycle(&mut self, start: u64, reenter: bool) {
        let Some(mut s) = self.lifecycle.take() else {
            return;
        };
        let now = self.elapsed_moves;
        let population = std::sync::Arc::make_mut(
            s.zones.entry(self.active_zone().into()).or_insert_with(|| {
                let mut new = Population::new(now);
                let yields = s.yield_rules.is_some();
                let cuts = yields && self.butchery_data();
                new.bodies = self.adopt_bodies(s.seed, yields, cuts);
                std::sync::Arc::new(new)
            }),
        );
        population.revive(self, now);
        let pace = self.growth_pace();
        let aged = |born| start.saturating_sub(born) / DAY != now.saturating_sub(born) / DAY;
        if reenter
            || start == 0 && pace.delay > 0
            || aged(population.arrived)
            || population.spores.is_some_and(|release| aged(release.at))
            || population.deployments.iter().any(|birth| aged(birth.at))
            || population.broods.iter().any(|birth| aged(birth.at))
            || population.births.iter().any(|birth| aged(birth.at))
            || population.visitors.values().any(|v| aged(v.born))
        {
            let id = self.zones.active.as_deref().unwrap_or("valley");
            let advanced = self.advanced_tactics_enabled();
            let wave = self.wave;
            #[cfg(feature = "lua")]
            let mut lua_session = self.lua_session.take();
            let lua_enabled = self.in_wave(crate::world::gates::LUA_CREATURE_HOOKS);
            let mut allow = |mon: &str, from: &str, into: &str| {
                #[cfg(feature = "lua")]
                {
                    crate::world::lua_creature_evolve(
                        lua_session.as_mut().filter(|_| lua_enabled),
                        mon,
                        from,
                        into,
                    )
                }
                #[cfg(not(feature = "lua"))]
                {
                    let _ = (lua_enabled, mon, from);
                    Some(into.to_owned())
                }
            };
            population.grow(
                &self.map,
                &mut self.zombies,
                now,
                s.seed,
                id,
                (advanced, wave),
                &pace,
                &mut allow,
            );
            #[cfg(feature = "lua")]
            {
                self.lua_session = lua_session;
            }
        }
        let native = s.native_evolution.filter(|c| c.factor > 0);
        self.lifecycle = Some(s);
        self.raise_imported();
        let Some(clock) = native else {
            return;
        };
        let tick = u64::from(MOVES_PER_TURN);
        if reenter {
            // Crossing a second boundary during a shorter absence does
            // not give the dormant batch a full second to process.
            if now.saturating_sub(start) >= tick {
                self.advance_native(clock, now, true);
            }
        } else {
            // A newly loaded pet gets its first check on the first turn.
            // After that the day can only change at midnight.
            let midnight = start.saturating_add(clock.midnight(start));
            if start < tick && now >= tick && midnight != tick {
                self.advance_native(clock, tick, false);
            }
            if midnight <= now {
                self.advance_native(clock, midnight, false);
            }
        }
    }
}
