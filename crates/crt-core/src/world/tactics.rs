//! Local cooperation and per-creature attack clocks. Waiting, moving and
//! surviving an attack all use the same combat accuracy and armor pipeline.

mod advanced;
mod bile_spray;
pub(super) mod bosses;
mod chickenbot;
pub(in crate::world) mod control;
mod deployers;
mod effects;
mod foraging;
pub(in crate::world) mod fungi;
mod named;
mod nurse;
pub(in crate::world) mod plants;
mod robots;
#[cfg(test)]
mod scenario;
mod self_destruct;
mod speech;
mod spell_attacks;
pub(in crate::world) mod spellcasting;
pub(super) mod support;
pub(in crate::world) mod swarm;
mod trails;
pub(in crate::world) mod uncanny;
pub(super) use deployers::DEPLOY_BIRTH;
pub use effects::CombatCondition;
pub(in crate::world) use effects::GOO_GLOW;
pub(super) use named::AttackStates;
pub(super) use named::{import_limit, NamedTurn};
pub use named::{AttackNotice, AttackSupport, AttackText, NamedClock};
pub use robots::{ArrestAnswer, ArrestOutcome};

use super::{actor_state::ActorState, gates, Action, Monster, World, MOVES_PER_TURN};
use crate::{random::Random, MonsterAttitude, MonsterDefinition, Point, SpecialAttack};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SECOND: u64 = MOVES_PER_TURN as u64;
const RALLY: u64 = 60 * SECOND;

fn zero(value: &u64) -> bool {
    *value == 0
}
fn no_web(value: &u8) -> bool {
    *value == 0
}
fn unset(value: &bool) -> bool {
    !value
}
fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

/// Maximum entries and byte bounds for BN `Creature:set_value`, shared
/// with snapshot validation.
pub(in crate::world) const MAX_SCRIPT_VALUES: usize = 64;
pub(in crate::world) const MAX_SCRIPT_KEY_LEN: usize = 128;
pub(in crate::world) const MAX_SCRIPT_VALUE_LEN: usize = 2048;
/// Upper bound on moves a single script `mod_moves` call may charge.
#[cfg(feature = "lua")]
pub(in crate::world) const MAX_SCRIPT_MOVE_CHARGE: u64 = 1_000_000;
/// Maximum total move debt (in hundredths) allowed on a `script_owes` monster.
pub(in crate::world) const MAX_SCRIPT_MOVE_DEBT: u64 = 10_000_000 * (crate::MOVES_PER_TURN as u64);

pub(in crate::world) fn valid_script_values(values: &BTreeMap<String, String>) -> bool {
    values.len() <= MAX_SCRIPT_VALUES
        && values.iter().all(|(k, v)| {
            !k.is_empty()
                && k.len() <= MAX_SCRIPT_KEY_LEN
                && !k.chars().any(char::is_control)
                && v.len() <= MAX_SCRIPT_VALUE_LEN
        })
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Timers {
    ready: BTreeMap<SpecialAttack, u64>,
    holding_until: u64,
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) sap_until: u64,
    /// BN `drone_marker`: a friendly eyebot shows the creature until then.
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) marked_until: u64,
    /// What a goo pit or a glowing trap left on the monster.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) goo: Option<super::traps::Reshaped>,
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) burning_until: u64,
    #[cfg(feature = "lua")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lua: Option<Box<crate::mods::AiState>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rally: Option<(Point, u64)>,
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) stunned_until: u64,
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) down_until: u64,
    #[serde(default, skip_serializing_if = "unset")]
    pub(super) disarmed: bool,
    #[serde(default, skip_serializing_if = "unset")]
    pub(super) dogthing: bool,
    #[serde(default, skip_serializing_if = "unset")]
    pub(super) docile: bool,
    #[serde(default, skip_serializing_if = "no_web")]
    pub(super) webbed: u8,
    /// Number of times an extinguisher halved a liquid monster's base speed.
    #[serde(default, skip_serializing_if = "no_web")]
    pub(super) foam_slow: u8,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) care: Option<super::mounts::Care>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) leash: Option<super::LeashState>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) nickname: Option<Box<str>>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) bag: Option<super::dogs::BagChange>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) pet_armor: Option<super::dogs::ArmorChange>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) pet_bond: Option<super::dogs::BondChange>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) pet_play: Option<super::dogs::PlayTask>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) pet_training: Option<super::dogs::TrainingChange>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) mount_wait: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) stash_wait: Option<u64>,
    /// Keep the on-disk key used before other actions could overdraw moves.
    #[serde(default, rename = "pet_push_debt", skip_serializing_if = "zero")]
    pub(super) move_debt: u64,
    /// A script charged this actor moves, so it may owe them.
    #[serde(default, skip_serializing_if = "unset")]
    pub(super) script_owes: bool,
    /// BN `Creature:set_value`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) script_values: BTreeMap<String, String>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) udder: Option<super::mounts::Udder>,
    /// Boss transformation target (`mon_zombie_dancer` / `mon_zombie_hulk`)
    /// so snapshots validate and restore transformed zombies.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) boss_form: Option<String>,
    /// Evolution target applied by `EVOLVE_KILL_STRIKE` so snapshots
    /// validate and restore evolved monsters.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) evolved_form: Option<String>,
    /// Growth/transformation target (`FUNGUS_GROWTH`, `PLANT`,
    /// `TRIFFID_GROWTH`) so snapshots validate and restore transformed actors.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) grown_form: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) sheared_until: Option<u64>,
    #[serde(default, skip_serializing_if = "unset")]
    pub(super) work_tie: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) mech: Option<super::mounts::MechChange>,
    /// A card swipe or payment changed the creature's side at runtime.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) allegiance: Option<super::mounts::Allegiance>,
    /// A temporary ally never receives the owner's permissions.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) friendly_until: Option<u64>,
    /// A zombie slave: a lasting pet that never attacks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) thrall: bool,
    /// Weapon clocks are keyed by the attack id, independent of inventory order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) guns: BTreeMap<String, super::monster_guns::GunClock>,
    /// Next `emit_fields` deadline (in `elapsed_moves` units), keyed by emit id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) emits: BTreeMap<String, u64>,
    /// A reload, unload or shot changed the ammo map at runtime.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) robot_ammo: Option<BTreeMap<String, u32>>,
    /// State of later features. A new one takes a slot there, not a field here.
    #[serde(default, skip_serializing_if = "ActorState::empty")]
    pub(super) state: ActorState,
    /// Moves that this creature spent inside carriers. Its imported
    /// countdowns stood still for them.
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) held: u64,
    /// On the world clock: the player attacked this creature or it attacked
    /// the player or an ally before this moment (BN `hit_by_player`).
    #[serde(default, skip_serializing_if = "zero")]
    pub(super) struck_until: u64,
}
impl Timers {
    pub(super) fn start_cooldown(&mut self, kind: SpecialAttack, seconds: u32) {
        self.ready.insert(kind, u64::from(seconds) * SECOND);
    }
    /// monster::poly starts every attack of the replacement type on cooldown.
    pub(super) fn reset_attacks(
        &mut self,
        def: &MonsterDefinition,
        at: u64,
        effects: bool,
        projectiles: bool,
    ) {
        self.ready.clear();
        self.guns.clear();
        for (&attack, timing) in def
            .tactics
            .available_with_projectiles(true, effects, projectiles)
        {
            self.ready.insert(
                attack,
                at.saturating_add(u64::from(timing.cooldown) * SECOND),
            );
        }
    }

    pub(in crate::world) fn holding_until(&self) -> u64 {
        self.holding_until
    }
    pub(in crate::world) fn set_holding_until(&mut self, until: u64) {
        self.holding_until = until;
    }

    /// Move every end that was still to come at `caught` by the `by` moves
    /// that the creature spent inside a carrier, where BN's countdowns stand
    /// still. Dates, such as those of milk and births, go on.
    pub(super) fn postpone(&mut self, caught: u64, by: u64) {
        let shift = |end: &mut u64| {
            if *end > caught {
                *end = end.saturating_add(by);
            }
        };
        self.ready.values_mut().for_each(shift);
        // A fire burns on whole seconds. It moves by the seconds that began
        // inside, so it keeps its phase and its ticks to come.
        if self.burning_until > caught {
            let turns = caught.saturating_add(by) / SECOND - caught / SECOND;
            self.burning_until = self.burning_until.saturating_add(turns * SECOND);
        }
        [
            &mut self.sap_until,
            &mut self.marked_until,
            &mut self.stunned_until,
            &mut self.down_until,
            &mut self.struck_until,
        ]
        .into_iter()
        .for_each(shift);
        [
            &mut self.sheared_until,
            &mut self.friendly_until,
            &mut self.mount_wait,
            &mut self.stash_wait,
        ]
        .into_iter()
        .flatten()
        .for_each(shift);
        if let Some(play) = &mut self.pet_play {
            shift(&mut play.waiting_until);
        }
        if let Some(paid) = self.allegiance.as_mut().and_then(|a| a.paid_until.as_mut()) {
            shift(paid);
        }
        if let Some(bond) = &mut self.pet_bond {
            bond.postpone(caught, by);
        }
        if let Some(care) = &mut self.care {
            care.postpone(caught, by);
        }
        for clock in self.guns.values_mut() {
            clock.postpone(caught, by);
        }
        self.emits.values_mut().for_each(shift);
        self.state.postpone(caught, by);
        self.held = self.held.saturating_add(by);
    }
    pub(super) fn release_grip(&mut self) {
        self.holding_until = 0;
    }
    pub(super) fn can_rejoin_horde(&self, now: u64) -> bool {
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        self.webbed == 0
            && self.foam_slow == 0
            && self.care.is_none()
            && self.leash.is_none()
            && self.nickname.is_none()
            && self.bag.is_none()
            && self.pet_armor.is_none()
            && self.pet_bond.is_none()
            && self.pet_play.is_none()
            && self.pet_training.is_none()
            && self.mount_wait.is_none()
            && self.stash_wait.is_none()
            && self.move_debt == 0
            && !self.script_owes
            && self.script_values.is_empty()
            && self.udder.is_none()
            && self.sheared_until.is_none()
            && !self.work_tie
            && self.mech.is_none()
            && self.evolved_form.is_none()
            && self.allegiance.is_none()
            && self.friendly_until.is_none()
            && !self.thrall
            && self.boss_form.is_none()
            && self.grown_form.is_none()
            && self.robot_ammo.is_none()
            && self.guns.values().all(|clock| clock.idle(now))
            && self.emits.values().all(|&due| due <= now)
            && !self.disarmed
            && !self.docile
            && self.state.settled(now)
            && self.held == 0
            && self.holding_until <= now
            && self.stunned_until <= now
            && self.sap_until <= now
            && self.marked_until <= now
            && self.burning_until <= now
            && self.down_until <= now
            && self.struck_until <= now
            && self.ready.values().all(|deadline| *deadline <= now)
    }

    /// A companion change may be the only state stored for this actor.
    pub(super) fn empty(&self) -> bool {
        self == &Self::default()
    }
    // Lua state and the feature slots are validated separately, including
    // outside tactics campaigns.
    fn native_empty(&self) -> bool {
        self.ready.is_empty()
            && self.holding_until == 0
            && self.rally.is_none()
            && self.stunned_until == 0
            && self.down_until == 0
            && !self.disarmed
    }
    pub(super) fn validate(
        &self,
        def: Option<&MonsterDefinition>,
        now: u64,
        enabled: bool,
        advanced: bool,
        effects: bool,
        map: &crate::Map<'_>,
    ) -> Result<()> {
        if self.native_empty() {
            return Ok(());
        }
        ensure!(enabled, "unexpected monster tactics");
        let def = def.context("missing tactical definition")?;
        ensure!(
            advanced
                || (self.rally.is_none()
                    && self.stunned_until == 0
                    && self.down_until == 0
                    && !self.disarmed),
            "unexpected advanced tactics"
        );
        ensure!(
            self.stunned_until <= now.saturating_add(255 * SECOND)
                && self.down_until <= now.saturating_add(255 * SECOND),
            "invalid combat status"
        );
        if let Some((target, until)) = self.rally {
            ensure!(
                pack(def) && map.at(target).is_some() && until <= now.saturating_add(RALLY),
                "invalid pack destination"
            );
        }
        for (kind, &deadline) in &self.ready {
            let attack = def
                .tactics
                .timing(*kind, advanced, effects)
                .context("unknown saved attack")?;
            ensure!(
                deadline <= now.saturating_add(u64::from(attack.cooldown) * SECOND),
                "invalid attack clock"
            );
        }
        ensure!(
            self.holding_until == 0
                || (self.holding_until <= now.saturating_add(2 * SECOND)
                    && self.ready.keys().any(|k| matches!(
                        k,
                        SpecialAttack::Grab | SpecialAttack::RangedPull | SpecialAttack::GrabDrag
                    ))),
            "invalid grip"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TacticsState {
    rules: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    advanced: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effects: Option<effects::CombatEffects>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weapon_rules: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) gun_rules: Option<u64>,
    /// Traits and declared attacks, of games that play named attacks.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    trait_rules: Option<u64>,
    /// The blow values of the species, of games with the contact rules.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) contact_rules: Option<u64>,
    rolls: Random,
    pub(super) last: Option<SpecialAttack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) last_attacker: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) notices: Vec<named::SavedNotice>,
    /// The breath that a crowd left, in worlds with CROWD_CRUSH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) breath: Option<u8>,
}

impl TacticsState {
    /// Only roll when enough credit exists to actually attempt the lunge.
    pub(super) fn lunge_ready(&mut self) -> bool {
        self.rolls.below(5) == 0
    }
}
fn pack(d: &MonsterDefinition) -> bool {
    ["GROUP_BASH", "GROUP_MORALE", "SWARMS"]
        .iter()
        .any(|k| d.flags.contains(*k))
}
fn allies(a: &MonsterDefinition, b: &MonsterDefinition) -> bool {
    a.id == b.id
        || (!a.default_faction.is_empty() && a.default_faction == b.default_faction)
        || !a.species.is_disjoint(&b.species)
}

impl Monster<'_> {
    pub fn sap_until(&self) -> u64 {
        self.timers.sap_until
    }

    pub(in crate::world) fn active_speed(&self, data: &crate::Catalog, now: u64) -> u16 {
        let speed = self.spell_speed(data);
        let speed = if self.sap_until() > now && speed > 0 {
            speed.saturating_sub(25).max(1)
        } else {
            speed
        };
        let speed = if let Some(buff) = self
            .timers
            .state
            .command_buff
            .as_deref()
            .filter(|b| b.until > now)
        {
            speed.saturating_add(buff.speed.max(0) as u16)
        } else {
            speed
        };
        self.web_speed(speed)
    }

    pub fn special_disabled(&self, attack: SpecialAttack) -> bool {
        self.native
            .as_ref()
            .is_some_and(|row| row.disabled.contains(&attack))
    }
    pub fn special_ready_at(&self, attack: SpecialAttack) -> Option<u64> {
        self.timers.ready.get(&attack).copied()
    }
}

impl<'a> World<'a> {
    /// Apply only to new typed-combat worlds. Legacy attack and replay timing
    /// stays unchanged unless the caller opts in explicitly.
    pub fn enable_monster_tactics(&mut self) -> Result<()> {
        ensure!(
            self.combat_enabled()
                && self.hp > 0
                && self.elapsed_moves == 0
                && self.tactics.is_none()
                && self.zones.parked.is_empty(),
            "monster tactics need a new combat world"
        );
        let trait_rules = if self.in_wave(gates::COMBAT_ATTACK_REGISTRY) {
            Some(self.map.catalog().monster_traits_hash()?)
        } else {
            None
        };
        self.tactics = Some(TacticsState {
            trait_rules,
            contact_rules: None,
            rules: self.map.catalog().tactics_hash()?,
            advanced: None,
            effects: None,
            weapon_rules: None,
            gun_rules: None,
            rolls: Random(self.combat.0 ^ 0x6372_745f_6772_6162),
            last: None,
            last_attacker: None,
            notices: Vec::new(),
            breath: None,
        });
        Ok(())
    }

    /// New campaigns explicitly opt in after enabling the original attack clocks.
    pub fn enable_advanced_tactics(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.zones.parked.is_empty()
                && !self.advanced_tactics_enabled(),
            "advanced tactics require a new world"
        );
        let state = self.tactics.as_mut().context("monster tactics disabled")?;
        state.advanced = Some(self.map.catalog().advanced_tactics_hash()?);
        Ok(())
    }

    /// Opt in while constructing a fresh campaign, before placing inventory.
    pub fn enable_weapon_attacks(&mut self) -> Result<()> {
        ensure!(
            self.combat_effects_enabled()
                && !self.weapon_attacks_enabled()
                && self.elapsed_moves == 0
                && self.hp > 0
                && self.zones.parked.is_empty(),
            "weapon attacks require new combat effects world"
        );
        self.tactics.as_mut().expect("combat effects").weapon_rules =
            Some(self.map.catalog().weapon_attacks_hash()?);
        Ok(())
    }
    pub fn weapon_attacks_enabled(&self) -> bool {
        self.tactics
            .as_ref()
            .is_some_and(|t| t.weapon_rules.is_some())
    }

    pub fn advanced_tactics_enabled(&self) -> bool {
        self.tactics.as_ref().is_some_and(|t| t.advanced.is_some())
    }

    pub fn monster_tactics_enabled(&self) -> bool {
        self.tactics.is_some()
    }

    pub(in crate::world) fn mark_struck(&mut self, index: usize) {
        if self.in_wave(gates::NPC_ORDERS) {
            self.zombies[index].timers.struck_until = self.elapsed_moves.saturating_add(60_000);
        }
    }

    pub(in crate::world) fn validate_struck(&self, restored: &Monster<'_>, now: u64) -> Result<()> {
        let struck = restored.timers.struck_until;
        ensure!(
            struck == 0 || self.in_wave(gates::NPC_ORDERS) && struck <= now.saturating_add(60_000),
            "invalid struck mark"
        );
        Ok(())
    }

    pub(in crate::world) fn validate_marked(&self, restored: &Monster<'_>, now: u64) -> Result<()> {
        let marked = restored.timers.marked_until;
        ensure!(
            marked == 0
                || self.in_wave(gates::ROBOT_SOCIAL) && marked <= now.saturating_add(30 * SECOND),
            "invalid drone mark"
        );
        Ok(())
    }
    pub fn last_special_attacker(&self) -> Option<&str> {
        self.tactics.as_ref()?.last_attacker.as_deref()
    }
    pub fn last_special_attack(&self) -> Option<SpecialAttack> {
        self.tactics.as_ref()?.last
    }

    pub fn grabbers(&self) -> impl Iterator<Item = &Monster<'a>> {
        self.zombies.iter().filter(|z| {
            z.timers.holding_until > self.elapsed_moves && distance(z.position, self.player) == 1
        })
    }
    pub(super) fn release_grabs(&mut self, actor: Option<usize>) {
        if let Some(i) = actor {
            self.zombies[i].timers.holding_until = 0;
        } else {
            for m in &mut self.zombies {
                m.timers.holding_until = 0;
            }
        }
    }
    pub fn grabbed(&self) -> bool {
        self.tactics.is_some() && self.grabbers().next().is_some()
    }

    /// One escape attempt takes a turn, successful or not. An attacker that
    /// has died or moved away cannot continue to hold the player.
    pub fn break_grab(&mut self) -> Result<bool> {
        if self.hp > 0 && (self.webbed() > 0 || self.mount_webbed() > 0) {
            self.apply_action(Action::Wait, false);
            return Ok(self.webbed() == 0 && self.mount_webbed() == 0 && !self.grabbed());
        }
        ensure!(self.hp > 0 && self.grabbed(), "not held");
        self.try_escape_grab();
        self.apply_action(Action::Wait, false);
        Ok(!self.grabbed())
    }

    /// BN checks the grip on an explicit pause or a step away. A successful
    /// step still moves, so the roll itself must never advance the clock.
    pub(super) fn try_escape_grab(&mut self) -> bool {
        let survivor = self.survivor.expect("combat survivor");
        let force = u64::from(survivor.strength) + u64::from(survivor.dexterity) / 2;
        let trained = self.available_techniques().any(|t| t.grab_break);
        if self.scenario_origin().is_some() {
            // BN compares one strength roll against the combined intensity
            // of the current grip. Escaping releases every adjacent holder.
            let intensity: u64 = self
                .grabbers()
                .map(|actor| {
                    u64::from(
                        self.map
                            .catalog()
                            .monster_definition(actor.kind.id())
                            .map_or(1, MonsterDefinition::grab_strength),
                    )
                })
                .sum();
            let rolls = &mut self.tactics.as_mut().expect("tactics").rolls;
            let free = trained
                || rolls.below(u64::from(survivor.strength) + 1)
                    >= intensity.min(8) + rolls.below(intensity.abs_diff(8) + 1);
            if free {
                self.release_grabs(None);
            }
            self.running = false;
            self.reset_aim();
            return free;
        }
        let rolls = &mut self.tactics.as_mut().expect("tactics").rolls;
        let now = self.elapsed_moves;
        let data = self.map.catalog();
        for actor in &mut self.zombies {
            if actor.timers.holding_until <= now || distance(actor.position, self.player) != 1 {
                continue;
            }
            let grip = data
                .monster_definition(actor.kind.id())
                .map_or(1, MonsterDefinition::grab_strength);
            if trained || rolls.below(force + 1) >= rolls.below(1 + u64::from(grip)) {
                actor.timers.holding_until = 0;
            }
        }
        self.running = false;
        self.reset_aim();
        !self.grabbed()
    }

    /// Crossing the area edge bypasses the local step handler. Do the same
    /// checks before generating any destination and pay once on failure.
    pub fn struggle_before_crossing(&mut self, dir: crate::Direction) -> bool {
        if self.scenario_origin().is_none() || self.hp == 0 {
            return false;
        }
        if self.knocked_down() || self.webbed() > 0 || self.mount_webbed() > 0 {
            self.apply_action(Action::Step(dir), false);
            return true;
        }
        if self.grabbed() && !self.try_escape_grab() {
            self.apply_action(Action::Wait, false);
            return true;
        }
        false
    }

    pub(super) fn pack_target(&self, index: usize, now: u64) -> Option<Point> {
        self.tactics.as_ref()?;
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind)?;
        if !pack(def) || actor.sightless(now) {
            return None;
        }
        self.zombies
            .iter()
            .filter(|z| {
                z.spawn_index != actor.spawn_index && distance(actor.position, z.position) <= 6
            })
            .find_map(|z| {
                let other = self.monster_definition(z.kind)?;
                if !pack(other)
                    || !allies(def, other)
                    || z.attitude(self.player) != MonsterAttitude::Attack
                    || !self.sees(actor.position, z.position)
                {
                    return None;
                }
                self.perceived_target(z, now)
            })
    }

    pub(super) fn ready_special(
        &self,
        index: usize,
        now: u64,
        distance: u16,
    ) -> Option<(SpecialAttack, u32)> {
        self.ready_special_where(index, now, distance, |_| true)
    }

    /// The first ready special that `accept` lets through.
    pub(super) fn ready_special_where(
        &self,
        index: usize,
        now: u64,
        distance: u16,
        accept: impl Fn(SpecialAttack) -> bool,
    ) -> Option<(SpecialAttack, u32)> {
        self.tactics.as_ref()?;
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind)?;
        let advanced = self.advanced_tactics_enabled();
        def.tactics
            .available_with_projectiles(
                advanced,
                self.combat_effects_enabled(),
                self.native_companion_actions_enabled(),
            )
            .find_map(|(&kind, timing)| {
                if !accept(kind)
                    || actor.special_disabled(kind)
                    || actor
                        .special_ready_at(kind)
                        .is_some_and(|deadline| deadline > now || deadline == u64::MAX)
                {
                    return None;
                }
                // Pursuit counts grid steps, while projectile range follows
                // the active distance option, including on diagonals.
                let distance = if self.traces_monster_projectile(kind) {
                    self.distance_to(actor.position, self.player)
                } else {
                    distance
                };
                if let Some(profile) = def.tactics.profiles.get(&kind) {
                    return self
                        .can_use_profile(index, kind, distance, now, def, profile)
                        .then_some((kind, u32::from(timing.cost)));
                }
                match kind {
                    _ if kind.advanced() => {
                        if !self.can_use_special(index, kind, distance, now, def) {
                            return None;
                        }
                    }
                    SpecialAttack::Shriek if !(2..=4).contains(&distance) => return None,
                    SpecialAttack::Shriek => {}
                    SpecialAttack::Grab
                        if actor.timers.holding_until > now || self.boarded_vehicle().is_some() =>
                    {
                        return None;
                    }
                    _ if distance != 1 => return None,
                    _ => {}
                }
                Some((kind, u32::from(timing.cost)))
            })
    }

    pub(super) fn use_special(&mut self, index: usize, kind: SpecialAttack, now: u64) {
        let def = self
            .monster_definition(self.zombies[index].kind)
            .expect("attack definition");
        let period = u64::from(
            def.tactics
                .timing(
                    kind,
                    self.advanced_tactics_enabled(),
                    self.combat_effects_enabled(),
                )
                .expect("enabled attack")
                .cooldown,
        ) * SECOND;
        self.zombies[index]
            .timers
            .ready
            .insert(kind, now.saturating_add(period));
        let state = self.tactics.as_mut().expect("enabled");
        state.last = Some(kind);
        if let Some(combat) = &mut self.combat_rules {
            combat.times.special = Some(now);
        }
        if state.advanced.is_some() {
            state.last_attacker = Some(def.id.clone());
        }
        if self.traces_monster_projectile(kind) {
            self.monster_projectile(index, kind, now);
            return;
        }
        let contact = def.tactics.contacts.get(&kind);
        if let Some(attack) = contact.filter(|_| self.contacts_enabled()) {
            self.contact_strike(index, kind, attack, now);
            return;
        }
        if let Some(profile) = def.tactics.profiles.get(&kind) {
            self.use_profile(index, kind, now, def, profile);
            return;
        }
        let volume = match kind {
            SpecialAttack::Shriek | SpecialAttack::ShriekAlert => Some(120),
            SpecialAttack::Howl => Some(100),
            SpecialAttack::Rattle => Some(60),
            _ => None,
        };
        if let Some(volume) = volume {
            let actor = &self.zombies[index];
            self.monster_noise(actor.kind, actor.position, volume, now);
            return;
        }
        if kind == SpecialAttack::Acid {
            let actor = &self.zombies[index];
            self.monster_noise(actor.kind, actor.position, 60, now);
        }
        let slot = self.zombies[index].spawn_index;
        let evaded = kind == SpecialAttack::Smash && self.uncanny_evade(now);
        let hit = !evaded && self.monster_strike(index, now, Some(kind));
        if kind == SpecialAttack::Smash && hit && self.hp > 0 {
            if let Some(actor) = self.zombies.get(index).filter(|m| {
                m.spawn_index == slot
                    && m.disabled_until() <= now
                    && distance(m.position, self.player) == 1
            }) {
                self.knock_player_back(actor.position, def.tactics.throw_strength);
            }
        }
        // A grab that lands ends with BN's melee attack.
        if kind == SpecialAttack::Grab && hit {
            if let Some(actor) = self.zombies.get(index).filter(|m| m.spawn_index == slot) {
                self.start_retreat(actor.spawn_index, now);
            }
        }
        if kind == SpecialAttack::Grab
            && hit
            && self.zombies.get(index).is_some_and(|m| {
                m.spawn_index == slot
                    && m.disabled_until() <= now
                    && distance(m.position, self.player) == 1
            })
        {
            self.zombies[index].timers.holding_until = now.saturating_add(2 * SECOND);
            self.running = false;
            self.stop_haul();
            self.reset_aim();
            self.blow_after_grab(slot, now);
        }
    }

    /// Bash what blocks the next square of the line. With the rules of
    /// monsters and vehicles that is also a vehicle, and helpers count as in
    /// group_bash_skill. Older games count only the column behind the basher.
    pub(super) fn monster_bash(&mut self, index: usize, target: Point, now: u64) -> bool {
        let Some(p) = self.zombies[index].position.line_to(target).next() else {
            return false;
        };
        if self.monsters_meet_vehicles() && self.blocking_vehicle(p).is_some() {
            let allowed = if self.in_wave(gates::MONSTER_SHIPBOARD) {
                self.monster_bash_force(index, p).is_some()
            } else {
                self.monster_definition(self.zombies[index].kind)
                    .is_some_and(|def| def.bashing_strength() > 0)
            };
            return allowed && self.bash_vehicle(index, p, now);
        }
        self.monster_bash_at(index, p, now)
    }

    /// The force of a blow at `p`, helped by the group behind the monster.
    /// None if it cannot bash at all or the square holds nothing to bash.
    pub(super) fn monster_bash_force(&self, index: usize, p: Point) -> Option<(u16, u16, u16)> {
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind)?;
        if self.monsters_meet_vehicles() {
            if let Some(id) = self.blocking_vehicle(p) {
                if def.bashing_strength() == 0 {
                    return None;
                }
                if self.in_wave(gates::MONSTER_SHIPBOARD) {
                    let force = self.wading_force(index, self.bashing_force(index, p));
                    let allow_hull = self.aquatic_hull_attack(actor, id);
                    if !self.vehicle_bash_can_damage(id, p, force, allow_hull)
                        && !self.sees_survivor(actor, self.elapsed_moves)
                    {
                        return None;
                    }
                }
                // BN `map::bash_rating` always returns 2 for a blocking vehicle.
                return Some((2, 0, 10));
            }
        }
        if self.tactics.is_none() || !self.settlement_enabled() {
            return None;
        }
        let mut force = def.bashing_strength();
        if force == 0 {
            return None;
        }
        let from = actor.position;
        let tile = self.map.at(p)?;
        let bash = self.bash_rule(&tile.furniture.unwrap_or(tile.terrain).site)?;
        if tile.move_cost().is_some() {
            return None;
        }
        if self.monsters_meet_vehicles() {
            force = self.bashing_force(index, p);
        } else if def.flags.contains("GROUP_BASH") {
            let away = crate::Direction::ALL
                .into_iter()
                .find(|&dir| p.neighbor(dir) == Some(from))?;
            let mut previous = from;
            for n in 2..=5 {
                let Some(next) = previous.neighbor(away) else {
                    break;
                };
                let Some(helper) = self
                    .zombies
                    .iter()
                    .find(|a| a.position == next)
                    .and_then(|a| self.monster_definition(a.kind))
                else {
                    break;
                };
                if !helper.flags.contains("GROUP_BASH") || !allies(def, helper) {
                    break;
                }
                force = force.saturating_add(helper.bashing_strength() / n);
                previous = next;
            }
        }
        force = self.wading_force(index, force);
        Some((force, bash.min, bash.max))
    }

    pub(super) fn monster_bash_at(&mut self, index: usize, p: Point, now: u64) -> bool {
        if self.monsters_meet_vehicles() && self.blocking_vehicle(p).is_some() {
            let allowed = if self.in_wave(gates::MONSTER_SHIPBOARD) {
                self.monster_bash_force(index, p).is_some()
            } else {
                self.monster_definition(self.zombies[index].kind)
                    .is_some_and(|def| def.bashing_strength() > 0)
            };
            return allowed && self.bash_vehicle(index, p, now);
        }
        let Some((force, min, _)) = self.monster_bash_force(index, p) else {
            return false;
        };
        if force < min {
            return false;
        }
        if !self.zombies[index].spend(100) {
            return true;
        }
        let kind = self.zombies[index].kind;
        if self.bash_with_force(p, force).is_ok() {
            self.monster_noise(kind, p, 95, now);
        }
        true
    }

    pub(super) fn restore_tactics(&mut self, s: Option<&TacticsState>) -> Result<()> {
        ensure!(
            self.tactics.as_ref().map(|t| (
                t.rules,
                t.advanced,
                t.effects.as_ref().map(|e| e.rules)
            )) == s.map(|t| (t.rules, t.advanced, t.effects.as_ref().map(|e| e.rules)))
                && (self.advanced_tactics_enabled()
                    || !s.and_then(|t| t.last).is_some_and(SpecialAttack::advanced)),
            "monster tactics changed"
        );
        ensure!(
            self.tactics.as_ref().and_then(|t| t.weapon_rules) == s.and_then(|t| t.weapon_rules),
            "weapon attack rules changed"
        );
        ensure!(
            self.tactics.as_ref().and_then(|t| t.gun_rules) == s.and_then(|t| t.gun_rules),
            "monster gun rules changed"
        );
        ensure!(
            self.tactics.as_ref().and_then(|t| t.trait_rules) == s.and_then(|t| t.trait_rules),
            "monster traits or named attacks changed"
        );
        ensure!(
            self.tactics.as_ref().and_then(|t| t.contact_rules) == s.and_then(|t| t.contact_rules),
            "contact attack rules changed"
        );
        if let Some(t) = s {
            if let Some(effects) = &t.effects {
                effects.validate(self)?;
            }
            ensure!(
                match (t.last, t.last_attacker.as_deref()) {
                    (Some(kind), Some(id)) =>
                        t.advanced.is_some()
                            && (!kind.companion_projectile()
                                || self.native_companion_actions_enabled())
                            && self
                                .map
                                .catalog()
                                .monster_definition(id)
                                .and_then(|d| d.tactics.timing(kind, true, t.effects.is_some()))
                                .is_some(),
                    (Some(_), None) => t.advanced.is_none(),
                    (None, None) => true,
                    _ => false,
                },
                "invalid special attack source"
            );
            self.check_notices(&t.notices)?;
            ensure!(
                t.breath.is_none()
                    || (self.in_wave(gates::UI_WORLD_SETUP)
                        && self.asked_bool("CROWD_CRUSH") == Some(true)
                        && t.breath.is_some_and(|b| b <= self.max_oxygen())),
                "breath without the rule of crowds"
            );
        }
        self.tactics = s.cloned();
        Ok(())
    }
}
