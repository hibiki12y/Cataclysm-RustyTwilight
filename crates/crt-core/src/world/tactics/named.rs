//! Special attacks by the name that BN gives them. One line in `NAMED` of
//! `named/table.rs` is one attack. The choice between ready attacks, the cooldown, the cost, the
//! save and the notice for the player then need no further code.
//!
//! To add an attack, write a [`NamedAttack`] in a file of its own beside this
//! one and add its row to the table:
//!
//! - `prepare` looks and `perform` acts. Only `perform` can roll dice, with
//!   `World::combat_state().rolls`. Damage goes through the functions in
//!   `combat/targets.rs`.
//! - What an attack must remember about its monster goes in a type with
//!   [`Memory`]. Read it with [`Monster::recall`] and write it with
//!   [`World::set_attack_memory`]. State of another monster, such as a buff, takes a
//!   slot in `actor_state.rs` instead.
//! - The clock starts by itself. `World::set_attack_wait` shortens it and
//!   `World::switch_off_attack` ends an attack for good, for a rule with
//!   [`NamedAttack::switches_off`]. A used attack waits one second at least,
//!   also where BN declares no cooldown.
//!
//! A monster is asked in every action, after its gun and before the attacks
//! of [`SpecialAttack`] and its step. Only games of the registry's wave and
//! later do so. Attacks that the guns, the grocery bots or [`SpecialAttack`]
//! play never come here.
// The table has no row outside tests yet, so much of what a rule uses is
// unused until the first attack package adds one.
#![cfg_attr(not(test), allow(dead_code))]

mod table;

use super::{distance, Monster, World, SECOND};
use crate::{
    catalog::AttackDeclaration,
    world::{actor_state::Slot, combat::Target, gates, rules::Wave},
    Catalog, Map, MonsterAttitude, MonsterDefinition, Point, SpecialAttack,
};
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap};
use table::NAMED;

/// The rule of one special attack.
pub(in crate::world) struct NamedAttack {
    pub(in crate::world) handles: Handles,
    /// The gate of the package in `world::gates`.
    pub(in crate::world) wave: u16,
    /// Shown to the player. It stands here, not in the client, so that an
    /// attack is complete in one place.
    pub(in crate::world) name: AttackText,
    /// Whether the settings of this species can be played, for example only
    /// a spell whose effect has a rule. A refused one counts as unsupported.
    pub(in crate::world) accepts: fn(&Catalog, &MonsterDefinition, &AttackDeclaration) -> bool,
    /// The longest wait after a use, in seconds. [`declared`] suits most.
    /// Less than one second counts as one.
    pub(in crate::world) cooldown: fn(&AttackDeclaration) -> u32,
    /// Decide whether the attack is possible now, at what and for how many
    /// moves. It is asked in every turn of a monster while the clock allows
    /// it, for friends and without a target too, so check the side here.
    pub(in crate::world) prepare: fn(&World<'_>, &Turn<'_>) -> Option<Plan>,
    /// Carry out the plan at once. The monster may die or change species.
    pub(in crate::world) perform: fn(&mut World<'_>, &Turn<'_>, &Plan) -> Performed,
    /// Whether `perform` ever calls `World::switch_off_attack`. A save
    /// cannot switch off another attack.
    pub(in crate::world) switches_off: bool,
    /// [`remembers`] of the type that the attack keeps in the save.
    pub(in crate::world) memory: Option<CheckMemory>,
}

/// Which declarations a rule is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Handles {
    /// One BN id, such as KAMIKAZE.
    Id(&'static str),
    /// Every attack of a data type, such as `spell`, whatever its id is.
    Actor(&'static str),
}

/// The moment of an attack.
#[derive(Clone, Copy)]
pub(in crate::world) struct Turn<'t> {
    /// Spawn slot of the monster, see `World::monster_index`.
    pub(in crate::world) slot: usize,
    pub(in crate::world) now: u64,
    /// Whom the monster fights and sees now, like BN's attack_target.
    pub(in crate::world) foe: Option<Target>,
    pub(in crate::world) attack: &'t AttackDeclaration,
}

/// What `prepare` found.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world) struct Plan {
    /// Moves of the monster. They are paid only when the attack happens.
    pub(in crate::world) cost: u32,
    pub(in crate::world) target: Option<Target>,
    pub(in crate::world) square: Option<Point>,
}

/// What came of a plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::world) enum Performed {
    /// Nothing happened: no moves, no cooldown and no notice, and another
    /// ready attack gets its chance. BN's functions return false for it,
    /// but also after a death, which is a `Yes` here.
    No,
    /// The player is told the name of the attack if the monster is in sight.
    Yes,
    /// As before, with a line about it. Words are heard from out of sight.
    Saying(AttackText),
    /// Nothing happened, and the attack is not asked again before this move.
    Rest(u64),
}

/// What a monster did with its turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum NamedTurn {
    /// It has no attack that is possible now.
    Idle,
    /// It keeps its moves for an attack that costs more than it has.
    Saving,
    Acted,
}

/// A text in both languages of the client.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackText {
    pub ko: Cow<'static, str>,
    pub en: Cow<'static, str>,
}

impl AttackText {
    pub(in crate::world) const fn new(ko: &'static str, en: &'static str) -> Self {
        Self {
            ko: Cow::Borrowed(ko),
            en: Cow::Borrowed(en),
        }
    }
}

/// An attack of the last action that the survivor noticed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AttackNotice<'w> {
    /// Species of the attacker.
    pub attacker: &'w str,
    pub attack: &'w str,
    pub name: &'static AttackText,
    /// `%s` in it stands for the name of `subject`.
    pub line: Option<&'w AttackText>,
    /// The species that the line is about, mostly the attacker.
    pub subject: &'w str,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SavedNotice {
    attacker: String,
    attack: String,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    line: Option<AttackText>,
    /// The species that the line is about, if it is not the attacker.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    subject: Option<String>,
}

/// A long wait keeps only the newest ones.
const NOTICES: usize = 8;

/// What one attack remembers about its monster. It is lost when the monster
/// changes species and goes along to another map, so it may not name squares
/// or spawn slots. A monster with a memory does not return to a horde.
pub(in crate::world) trait Memory: Serialize + DeserializeOwned {
    /// Refuse a state that play cannot reach. `now` is the clock of the
    /// monster's own map, which stands still while the player is elsewhere.
    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()>;
}

type CheckMemory = fn(&Value, &World<'_>, &Map<'_>, &Monster<'_>, u64) -> Result<()>;

/// For [`NamedAttack::memory`].
pub(in crate::world) fn remembers<T: Memory>(
    saved: &Value,
    world: &World<'_>,
    map: &Map<'_>,
    actor: &Monster<'_>,
    now: u64,
) -> Result<()> {
    T::deserialize(saved)
        .context("unknown attack memory")?
        .validate(world, map, actor, now)
}

/// For [`NamedAttack::cooldown`].
pub(in crate::world) fn declared(attack: &AttackDeclaration) -> u32 {
    attack.cooldown
}

/// In seconds. With no wait at all, an attack without a cost would be ready
/// again at the moment of its use.
fn longest_wait(rule: &NamedAttack, attack: &AttackDeclaration) -> u32 {
    (rule.cooldown)(attack).max(1)
}

/// For [`NamedAttack::accepts`].
pub(in crate::world) fn always(_: &Catalog, _: &MonsterDefinition, _: &AttackDeclaration) -> bool {
    true
}

/// Who plays an attack of a species.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttackSupport {
    /// One of the kinds that the older tactics play.
    Known(SpecialAttack),
    /// A gun attack. `fired` is false for a weapon that CRT cannot shoot.
    Gun { fired: bool },
    /// The deadline of a grocery bot.
    PaidBot,
    /// A rule of the table of this module.
    Named,
    /// No rule yet.
    Missing,
}

/// The attacks that other code already plays.
fn built_in(
    data: &Catalog,
    def: &MonsterDefinition,
    attack: &AttackDeclaration,
) -> Option<AttackSupport> {
    if attack.actor.as_deref() == Some("gun") {
        let guns = data.monster_guns().ok().map(|g| g.for_kind(&def.id));
        let fired = guns.is_some_and(|g| g.iter().any(|gun| gun.id == attack.id));
        return Some(AttackSupport::Gun { fired });
    }
    if attack.id == "PAID_BOT" && def.flags.contains("PAY_BOT") {
        return Some(AttackSupport::PaidBot);
    }
    let kind = SpecialAttack::from_bn_id(&attack.id)?;
    let played = def.tactics.timing(kind, true, true).is_some();
    played.then_some(AttackSupport::Known(kind))
}

/// The rule for an attack of this species, whatever the wave of the game is.
/// None means that the table does not play it.
pub(in crate::world) fn rule(
    data: &Catalog,
    def: &MonsterDefinition,
    attack: &AttackDeclaration,
) -> Option<&'static NamedAttack> {
    rule_in_wave(data, def, attack, None)
}

/// The first matching rule that is active in `wave` (or in any wave when
/// `wave` is `None`). Filtering before `.find` keeps a future-wave rule placed
/// earlier in `NAMED` from shadowing an older wave's rule.
pub(in crate::world) fn rule_in_wave(
    data: &Catalog,
    def: &MonsterDefinition,
    attack: &AttackDeclaration,
    wave: Option<Wave>,
) -> Option<&'static NamedAttack> {
    // A gun that CRT cannot shoot is left to a rule of its own.
    if !matches!(
        built_in(data, def, attack),
        None | Some(AttackSupport::Gun { fired: false })
    ) {
        return None;
    }
    NAMED.iter().copied().find(|rule| {
        let fits = match rule.handles {
            Handles::Id(id) => attack.id == id,
            Handles::Actor(actor) => attack.actor.as_deref() == Some(actor),
        };
        wave.map_or(true, |w| w.reaches(rule.wave)) && fits && (rule.accepts)(data, def, attack)
    })
}

/// The longest clock that a BN import may give an attack that has a rule in
/// `wave` (or in any wave when `wave` is `None`).
pub(in crate::world) fn import_limit(
    data: &Catalog,
    def: &MonsterDefinition,
    attack: &AttackDeclaration,
    wave: Option<Wave>,
) -> Option<u32> {
    rule_in_wave(data, def, attack, wave).map(|rule| longest_wait(rule, attack))
}

impl Catalog {
    /// Every attack of every species, as species, attack id and who plays it.
    /// It does not ask for the wave of a game.
    pub fn special_attacks(&self) -> impl Iterator<Item = (&str, &str, AttackSupport)> {
        let species = self.monster_definitions().chain(self.later_monsters());
        species.flat_map(move |def| {
            def.tactics.declared.values().map(move |attack| {
                let support = match built_in(self, def, attack) {
                    Some(AttackSupport::Gun { fired: false }) | None => {
                        match (rule(self, def, attack), built_in(self, def, attack)) {
                            (Some(_), _) => AttackSupport::Named,
                            (None, Some(gun)) => gun,
                            (None, None) => AttackSupport::Missing,
                        }
                    }
                    Some(other) => other,
                };
                (def.id.as_str(), attack.id.as_str(), support)
            })
        })
    }
}

/// The clock of one attack with a rule, for the player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NamedClock<'w> {
    /// The id by which BN and the save name the attack.
    pub attack: &'w str,
    pub name: &'static AttackText,
    /// Moves until it is ready.
    pub left: u64,
    pub off: bool,
}

/// The slot of one monster in `actor_state.rs`, by attack id.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(in crate::world) struct AttackStates(BTreeMap<String, AttackState>);

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AttackState {
    #[serde(skip_serializing_if = "super::zero")]
    ready_at: u64,
    #[serde(skip_serializing_if = "super::unset")]
    off: bool,
    #[serde(
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    memory: Option<Value>,
}

impl Slot for AttackStates {
    fn postpone(&mut self, caught: u64, by: u64) {
        for state in self.0.values_mut() {
            if state.ready_at > caught {
                state.ready_at = state.ready_at.saturating_add(by);
            }
        }
    }

    /// Each attack has its own wave, which `validate` asks for.
    fn wave(&self) -> u16 {
        0
    }

    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        let def = world
            .monster_definition(actor.kind)
            .context("unknown attacker")?;
        ensure!(!self.0.is_empty(), "empty attack state");
        for (id, state) in &self.0 {
            let (rule, attack) = world.named_rule(def, id).context("unknown named attack")?;
            // Only a rule that can switch itself off has `off` in play.
            ensure!(
                !state.off || rule.switches_off,
                "attack that cannot be switched off"
            );
            let longest = u64::from(longest_wait(rule, attack)) * SECOND;
            ensure!(
                *state != AttackState::default() && state.ready_at <= now.saturating_add(longest),
                "invalid clock of a named attack"
            );
            if let Some(memory) = &state.memory {
                let check = rule.memory.context("attack without a memory")?;
                check(memory, world, map, actor, now)?;
            }
        }
        Ok(())
    }

    /// monster::poly forgets all special attacks.
    fn survives(&self, _: &MonsterDefinition) -> bool {
        false
    }

    fn travels(&self) -> bool {
        true
    }

    fn settled(&self, now: u64) -> bool {
        self.0
            .values()
            .all(|state| state.ready_at <= now && !state.off && state.memory.is_none())
    }
}

impl Monster<'_> {
    fn attack_state(&self, id: &str) -> Option<&AttackState> {
        self.timers.state.attacks.as_ref()?.0.get(id)
    }

    /// The memory of an attack. A monster that just died still has it.
    pub(in crate::world) fn recall<T: Memory>(&self, id: &str) -> Option<T> {
        let memory = self.attack_state(id)?.memory.as_ref()?;
        Some(T::deserialize(memory).expect("checked attack memory"))
    }

    /// A BN save switched it off. A change of species forgets that.
    fn named_off(&self, id: &str) -> bool {
        self.attack_state(id).is_some_and(|state| state.off)
            || self.native.as_ref().is_some_and(|n| n.named_off(id))
    }

    /// The clock of an attack as a BN save left it.
    pub(in crate::world) fn import_named_attack(&mut self, id: &str, ready_at: u64) {
        self.edit_attack(id, |state| state.ready_at = ready_at);
    }

    /// monster::poly starts every attack of the replacement species on its
    /// full cooldown. Call it after the change, which forgot the old clocks.
    pub(in crate::world) fn restart_named_attacks(
        &mut self,
        data: &Catalog,
        at: u64,
        wave: Option<Wave>,
    ) {
        let Some(wave) = wave.filter(|w| w.reaches(gates::COMBAT_ATTACK_REGISTRY)) else {
            return;
        };
        let Some(def) = data.monster_definition(self.kind.id()) else {
            return;
        };
        for (id, attack) in &def.tactics.declared {
            let Some(rule) = rule_in_wave(data, def, attack, Some(wave)) else {
                continue;
            };
            let wait = u64::from(longest_wait(rule, attack)) * SECOND;
            self.edit_attack(id, |state| {
                *state = AttackState {
                    ready_at: at.saturating_add(wait),
                    ..AttackState::default()
                };
            });
        }
    }

    fn edit_attack(&mut self, id: &str, edit: impl FnOnce(&mut AttackState)) {
        let slot = &mut self.timers.state.attacks;
        let states = &mut slot.get_or_insert_with(Default::default).0;
        edit(states.entry(id.to_owned()).or_default());
        states.retain(|_, state| *state != AttackState::default());
        if states.is_empty() {
            *slot = None;
        }
    }
}

impl<'a> World<'a> {
    /// The attack of this species that the rules of this game know.
    fn named_rule(
        &self,
        def: &'a MonsterDefinition,
        id: &str,
    ) -> Option<(&'static NamedAttack, &'a AttackDeclaration)> {
        let attack = def.tactics.declared.get(id)?;
        let wave = self.wave()?;
        let rule = rule_in_wave(self.map.catalog(), def, attack, Some(wave))?;
        Some((rule, attack))
    }

    /// The monster, if it is alive and has this attack.
    fn attacker(&self, slot: usize, id: &str) -> Option<(usize, &'static NamedAttack, u32)> {
        let index = self.monster_index(slot)?;
        let def = self.monster_definition(self.zombies[index].kind)?;
        let (rule, attack) = self.named_rule(def, id)?;
        Some((index, rule, longest_wait(rule, attack)))
    }

    /// Replace the memory of an attack. None clears it. A monster without
    /// the attack, for example after a change of species, stays as it is.
    pub(in crate::world) fn set_attack_memory<T: Memory>(
        &mut self,
        slot: usize,
        id: &str,
        memory: Option<&T>,
    ) {
        if let Some((index, rule, _)) = self.attacker(slot, id) {
            debug_assert!(rule.memory.is_some(), "{id} has no memory in its rule");
            let memory = memory.map(|m| serde_json::to_value(m).expect("plain attack memory"));
            self.zombies[index].edit_attack(id, |state| state.memory = memory);
        }
    }

    /// Let an attack wait from now on, at most as long as after a use. The
    /// id can also be one of [`SpecialAttack`], such as BITE.
    pub(in crate::world) fn set_attack_wait(
        &mut self,
        slot: usize,
        id: &str,
        now: u64,
        seconds: u32,
    ) {
        let until = |longest: u32| now.saturating_add(u64::from(seconds.min(longest)) * SECOND);
        if let Some((index, _, longest)) = self.attacker(slot, id) {
            self.zombies[index].edit_attack(id, |state| state.ready_at = until(longest));
            return;
        }
        let (advanced, effects) = (
            self.advanced_tactics_enabled(),
            self.combat_effects_enabled(),
        );
        let known = SpecialAttack::from_bn_id(id).zip(self.monster_index(slot));
        if let Some((kind, index)) = known {
            let def = self.monster_definition(self.zombies[index].kind);
            let timing = def.and_then(|def| def.tactics.timing(kind, advanced, effects));
            if let Some(timing) = timing {
                let ready = &mut self.zombies[index].timers.ready;
                ready.insert(kind, until(timing.cooldown));
            }
        }
    }

    /// The monster never uses this attack again, for example without ammo.
    pub(in crate::world) fn switch_off_attack(&mut self, slot: usize, id: &str) {
        if let Some((index, rule, _)) = self.attacker(slot, id) {
            debug_assert!(rule.switches_off, "{id} never switches off in its rule");
            self.zombies[index].edit_attack(id, |state| state.off = true);
        }
    }

    /// Ask the table in one action of a monster, reusing any `quarry` computed
    /// for a ready attack when the turn ends idle so `hunt` avoids recomputing it.
    pub(in crate::world) fn named_attack_turn_with_quarry(
        &mut self,
        index: usize,
        now: u64,
    ) -> (
        NamedTurn,
        Option<Option<crate::world::chase::targets::Quarry>>,
    ) {
        if !self.in_wave(gates::COMBAT_ATTACK_REGISTRY) || self.tactics.is_none() {
            return (NamedTurn::Idle, None);
        }
        let actor = &self.zombies[index];
        if actor.credit == 0 {
            return (NamedTurn::Idle, None);
        }
        let Some(def) = self.monster_definition(actor.kind) else {
            return (NamedTurn::Idle, None);
        };
        let has_ready = def.tactics.declared.keys().any(|id| {
            let state = actor.attack_state(id);
            state.map_or(true, |state| state.ready_at <= now)
                && !actor.named_off(id)
                && self.named_rule(def, id).is_some()
        });
        if !has_ready {
            return (NamedTurn::Idle, None);
        }
        let slot = actor.spawn_index;
        let (foe, saved_quarry) = self.named_foe_with_quarry(index, now);
        let (turn, performed) = self.try_named_attack_checked(slot, now, foe);
        let reuse = (turn == NamedTurn::Idle && !performed)
            .then_some(saved_quarry)
            .flatten();
        (turn, reuse)
    }

    #[cfg(test)]
    fn named_foe(&self, index: usize, now: u64) -> Option<Target> {
        self.named_foe_with_quarry(index, now).0
    }

    /// Whom this monster fights and sees now. A friend fights the nearest
    /// enemy that it sees itself, also a permanent one without eyes for it.
    fn named_foe_with_quarry(
        &self,
        index: usize,
        now: u64,
    ) -> (
        Option<Target>,
        Option<Option<crate::world::chase::targets::Quarry>>,
    ) {
        let actor = &self.zombies[index];
        let attention = self.has_attention();
        let attitude = actor.attitude_with_attention(self.player, attention);
        if attitude == MonsterAttitude::Friend {
            if actor.is_docile() {
                return (None, None);
            }
            let gap = |m: &Monster<'_>| distance(actor.position, m.position);
            let foe = self
                .zombies
                .iter()
                .filter(|other| {
                    other.spawn_index != actor.spawn_index
                        && other.attitude_with_attention(self.player, attention)
                            == MonsterAttitude::Attack
                        && gap(other) <= 8
                        && self.sees_actor_at(actor, other.position, 100, now)
                })
                .min_by_key(|other| gap(other))
                .map(|other| Target::Monster(other.spawn_index));
            return (foe, None);
        }
        if !self.residents_hunted() {
            if let Some(id) = self.npc_melee_target(index) {
                return (Some(Target::Resident(id)), None);
            }
        }
        if self.targets_mount(index, now) {
            return (self.ridden_slot().map(Target::Monster), None);
        }
        let quarry = self.quarry(index, now);
        if let Some(q) = quarry {
            return (q.hunted_target(), Some(Some(q)));
        }
        let hunts = attitude == MonsterAttitude::Attack && self.sees_survivor(actor, now);
        (hunts.then_some(Target::Player), Some(None))
    }

    /// The attacks with a rule in this game that the monster has.
    pub fn named_attack_clocks<'w>(
        &'w self,
        m: &'w Monster<'a>,
    ) -> impl Iterator<Item = NamedClock<'w>> {
        let def = self
            .monster_definition(m.kind)
            .filter(|_| self.tactics.is_some());
        def.into_iter().flat_map(move |def| {
            def.tactics.declared.keys().filter_map(move |id| {
                let (rule, _) = self.named_rule(def, id)?;
                let ready_at = m.attack_state(id).map_or(0, |state| state.ready_at);
                Some(NamedClock {
                    attack: id,
                    name: &rule.name,
                    left: ready_at.saturating_sub(self.elapsed_moves),
                    off: m.named_off(id),
                })
            })
        })
    }

    /// Use one of the attacks that are ready. BN tries them in random order
    /// until one happens. With several ready, the order takes dice, also when
    /// none of them happens.
    pub(in crate::world) fn try_named_attack(
        &mut self,
        slot: usize,
        now: u64,
        foe: Option<Target>,
    ) -> NamedTurn {
        self.try_named_attack_checked(slot, now, foe).0
    }

    fn try_named_attack_checked(
        &mut self,
        slot: usize,
        now: u64,
        foe: Option<Target>,
    ) -> (NamedTurn, bool) {
        let Some(index) = self.monster_index(slot) else {
            return (NamedTurn::Idle, false);
        };
        let actor = &self.zombies[index];
        let Some(def) = self.monster_definition(actor.kind) else {
            return (NamedTurn::Idle, false);
        };
        let mut ready: Vec<_> = def
            .tactics
            .declared
            .keys()
            .filter(|id| {
                let state = actor.attack_state(id);
                state.map_or(true, |state| state.ready_at <= now) && !actor.named_off(id)
            })
            .filter_map(|id| self.named_rule(def, id))
            .filter(|(rule, _)| super::speech::may_talk(rule, foe))
            .collect();
        let mut performed = false;
        while !ready.is_empty() {
            let pick = if ready.len() == 1 {
                0
            } else {
                self.combat_state().rolls.below(ready.len() as u64) as usize
            };
            let (rule, attack) = ready.remove(pick);
            let turn = Turn {
                slot,
                now,
                foe,
                attack,
            };
            let Some(plan) = (rule.prepare)(self, &turn) else {
                continue;
            };
            let actor = &mut self.zombies[index];
            let (from, before) = (actor.position, actor.credit);
            if !actor.spend(plan.cost) {
                return (NamedTurn::Saving, performed);
            }
            let paid = before - actor.credit;
            let waited = actor.attack_state(&attack.id).map_or(0, |s| s.ready_at);
            let in_sight = self.can_see(from);
            // Start the clock first, so that the attack itself can change it.
            self.set_attack_wait(slot, &attack.id, now, u32::MAX);
            performed = true;
            let line = match (rule.perform)(self, &turn, &plan) {
                Performed::No => {
                    self.not_performed(slot, &attack.id, paid, waited);
                    continue;
                }
                Performed::Rest(until) => {
                    self.not_performed(slot, &attack.id, paid, until);
                    continue;
                }
                Performed::Yes => None,
                Performed::Saying(line) => Some(line),
            };
            if in_sight || line.is_some() {
                self.notice(SavedNotice {
                    attacker: def.id.clone(),
                    attack: attack.id.clone(),
                    line,
                    subject: None,
                });
            }
            return (NamedTurn::Acted, true);
        }
        (NamedTurn::Idle, performed)
    }

    /// Give back the moves of an attack that did not happen, and set when it
    /// is asked again.
    fn not_performed(&mut self, slot: usize, id: &str, paid: u64, ready_at: u64) {
        let index = self.monster_index(slot).expect("nothing happened");
        let actor = &mut self.zombies[index];
        actor.credit += paid;
        actor.edit_attack(id, |state| state.ready_at = ready_at);
    }

    /// Tell the survivor what the attack of this turn did to the monster at
    /// `index`, if it is in sight.
    pub(super) fn notice_about(&mut self, turn: &Turn<'_>, index: usize, line: AttackText) {
        let Some(caster) = self.monster_index(turn.slot) else {
            return;
        };
        if self.can_see(self.zombies[index].position) {
            self.notice(SavedNotice {
                attacker: self.zombies[caster].kind.id().to_owned(),
                attack: turn.attack.id.clone(),
                line: Some(line),
                subject: Some(self.zombies[index].kind.id().to_owned()),
            });
        }
    }

    fn notice(&mut self, notice: SavedNotice) {
        if let Some(state) = &mut self.tactics {
            if state.notices.len() == NOTICES {
                state.notices.remove(0);
            }
            state.notices.push(notice);
        }
    }

    fn read_notice<'w>(&self, saved: &'w SavedNotice) -> Option<AttackNotice<'w>> {
        let def = self.map.catalog().monster_definition(&saved.attacker)?;
        let (rule, _) = self.named_rule(def, &saved.attack)?;
        let subject = saved.subject.as_ref().unwrap_or(&saved.attacker);
        self.map.catalog().monster_definition(subject)?;
        Some(AttackNotice {
            attacker: &saved.attacker,
            attack: &saved.attack,
            name: &rule.name,
            line: saved.line.as_ref(),
            subject,
        })
    }

    /// The named attacks that the survivor noticed in the last action,
    /// oldest first.
    pub fn attack_notices(&self) -> impl Iterator<Item = AttackNotice<'_>> {
        let saved = self.tactics.iter().flat_map(|state| &state.notices);
        saved.filter_map(|notice| self.read_notice(notice))
    }

    pub(super) fn check_notices(&self, saved: &[SavedNotice]) -> Result<()> {
        ensure!(
            saved.len() <= NOTICES && saved.iter().all(|n| self.read_notice(n).is_some()),
            "invalid notice of an attack"
        );
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{MapSpec, Survivor, Wave, WorldSnapshot};
    use serde_json::json;

    /// An example of a whole attack. The first use lights a fuse, the next
    /// one burns it down with a bang and leaves the monster without a bomb.
    pub(super) const FUSE: NamedAttack = NamedAttack {
        handles: Handles::Id("TEST_FUSE"),
        wave: gates::COMBAT_ATTACK_REGISTRY,
        name: AttackText::new("시험 도화선", "Test fuse"),
        accepts: |_, _, attack| attack.read::<Settings>().is_ok(),
        cooldown: declared,
        switches_off: true,
        prepare: |world, turn| {
            let actor = &world.zombies[world.monster_index(turn.slot)?];
            let target = turn.foe?;
            let reach = turn.attack.read::<Settings>().ok()?.reach;
            let near = world.distance_to(actor.position, world.target_square(target)?) <= reach;
            near.then_some(Plan {
                cost: 40,
                target: Some(target),
                square: None,
            })
        },
        perform: |world, turn, plan| {
            assert_eq!(plan.target, Some(Target::Player));
            let id = &turn.attack.id;
            let index = world.monster_index(turn.slot).unwrap();
            if world.zombies[index].recall::<Fuse>(id).is_some() {
                world.set_attack_memory::<Fuse>(turn.slot, id, None);
                world.switch_off_attack(turn.slot, id);
                return Performed::Saying(AttackText::new("쾅!", "Bang!"));
            }
            let lit = Fuse { lit_at: turn.now };
            world.set_attack_memory(turn.slot, id, Some(&lit));
            Performed::Yes
        },
        memory: Some(remembers::<Fuse>),
    };

    /// Every attack of one data type. It fails in the first second.
    pub(super) const HICCUP: NamedAttack = NamedAttack {
        handles: Handles::Actor("test_hiccup"),
        wave: gates::COMBAT_ATTACK_REGISTRY,
        name: AttackText::new("시험 딸꾹질", "Test hiccup"),
        accepts: always,
        cooldown: declared,
        switches_off: false,
        prepare: |_, turn| {
            let cost = turn.attack.read::<Hiccup>().ok()?.cost;
            Some(Plan {
                cost,
                ..Plan::default()
            })
        },
        perform: |_, turn, _| match turn.now {
            0..=99 => Performed::No,
            _ => Performed::Yes,
        },
        memory: None,
    };

    /// An attack that kills the monster in the slot that its settings name,
    /// which can be its user.
    pub(super) const CULL: NamedAttack = NamedAttack {
        handles: Handles::Actor("test_cull"),
        wave: gates::COMBAT_ATTACK_REGISTRY,
        name: AttackText::new("시험 처치", "Test cull"),
        accepts: always,
        cooldown: declared,
        switches_off: false,
        prepare: |_, _| {
            Some(Plan {
                cost: 40,
                ..Plan::default()
            })
        },
        perform: |world, turn, _| {
            let victim = turn.attack.settings["victim"].as_u64().unwrap() as usize;
            if let Some(index) = world.monster_index(victim) {
                // A creature that destroys itself has no killer.
                let credit = crate::world::death::KillCredit::Shared;
                world.apply_monster_hit(index, 1000, credit);
            }
            Performed::Yes
        },
        memory: None,
    };

    #[derive(Deserialize)]
    struct Settings {
        reach: u16,
    }

    #[derive(Deserialize)]
    struct Hiccup {
        #[serde(default = "ten")]
        cost: u32,
    }

    fn ten() -> u32 {
        10
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fuse {
        lit_at: u64,
    }

    impl Memory for Fuse {
        fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
            ensure!(self.lit_at <= now, "a fuse from the future");
            Ok(())
        }
    }

    fn data() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let rows = json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"MONSTER","id":"bomber","hp":8,"speed":0},
                {"type":"MONSTER","id":"drunk","hp":8,"speed":0},
                {"type":"MONSTER","id":"walker","hp":8,"speed":0},
                {"type":"MONSTER","id":"choir","hp":8,"speed":0},
                {"type":"MONSTER","id":"eager","hp":8,"speed":0}
            ]);
            let mut data = Catalog::from_json(&rows.to_string()).unwrap();
            let hiccup = Some("test_hiccup");
            for (monster, id, actor, cooldown, cost) in [
                ("bomber", "TEST_FUSE", None, 5, None),
                ("bomber", "UNKNOWN", None, 5, None),
                ("drunk", "loud_hiccup", hiccup, 5, None),
                ("choir", "alto", hiccup, 5, None),
                ("choir", "bass", hiccup, 5, None),
                ("choir", "tenor", hiccup, 5, None),
                ("eager", "free_hiccup", hiccup, 0, Some(0)),
            ] {
                let mut settings = json!({"id":id,"reach":2});
                if let Some(cost) = cost {
                    settings["cost"] = json!(cost);
                }
                let attack = AttackDeclaration {
                    id: id.into(),
                    actor: actor.map(str::to_owned),
                    cooldown,
                    settings,
                };
                data.declare_attack(monster, attack);
            }
            data
        })
    }

    /// The survivor stands two squares from a monster with 100 moves.
    fn yard(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(Point { x: 3, y: 0 }, "bomber").unwrap();
        w.zombies[0].credit = 100 * SECOND;
        w
    }

    fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn load(wave: Option<Wave>, saved: Value) -> Result<World<'static>> {
        restore(yard(wave), saved)
    }

    fn restore(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
        let saved: WorldSnapshot = serde_json::from_value(saved)?;
        fresh.restore_snapshot(&saved, |_| unreachable!())?;
        Ok(fresh)
    }

    fn attack(w: &mut World<'_>, now: u64) -> NamedTurn {
        w.try_named_attack(0, now, Some(Target::Player))
    }

    fn heard(w: &World<'_>) -> Vec<(String, Option<String>)> {
        let notices = w.attack_notices();
        notices
            .map(|n| (n.name.en.to_string(), n.line.map(|l| l.en.to_string())))
            .collect()
    }

    /// Two rules for one attack would hide each other, and a rule of a wave
    /// that is not open could never be used. Rules may share a data type as
    /// long as no attack of the base game fits more than one of them.
    #[test]
    fn every_rule_is_unique_and_open() {
        let (data, _) = crate::catalog::checkout::checkout();
        for def in data.monster_definitions() {
            for attack in def.tactics.declared.values() {
                let fits = NAMED.iter().filter(|r| {
                    matches!(r.handles, Handles::Actor(a) if attack.actor.as_deref() == Some(a))
                        && (r.accepts)(data, def, attack)
                });
                assert!(fits.count() <= 1, "{} {}", def.id, attack.id);
            }
        }
        for (i, rule) in NAMED.iter().enumerate() {
            let twin = NAMED[i + 1..].iter().any(|r| r.handles == rule.handles);
            assert!(!twin || matches!(rule.handles, Handles::Actor(_)));
            assert!(Wave::CURRENT.reaches(rule.wave), "{:?}", rule.handles);
            if let Handles::Id(id) = rule.handles {
                assert_eq!(SpecialAttack::from_bn_id(id), None, "{id} has two rules");
            }
        }
    }

    /// Play the example from the first use to the last. In between, save it
    /// and go on with the copy: cost, clock, memory and notice must be the
    /// same. The attack without a rule never has a turn.
    #[test]
    fn one_line_makes_a_whole_attack() {
        let wave = Some(Wave::CURRENT);
        let mut w = yard(wave);
        let untouched = save(&w);
        assert_eq!(w.try_named_attack(0, 0, None), NamedTurn::Idle);
        assert_eq!(save(&w), untouched);
        assert_eq!(attack(&mut w, 0), NamedTurn::Acted);
        assert_eq!(w.zombies[0].credit, 60 * SECOND);
        assert_eq!(heard(&w), [("Test fuse".to_owned(), None)]);
        let saved = save(&w);
        assert_eq!(
            saved["zones"][0]["monsters"][0]["timers"]["state"],
            json!({"attacks":{"TEST_FUSE":{"ready_at":500,"memory":{"lit_at":0}}}})
        );
        let mut copy = load(wave, saved).unwrap();
        for w in [&mut w, &mut copy] {
            assert_eq!(attack(w, 499), NamedTurn::Idle);
            assert!(!w.zombies[0].timers.can_rejoin_horde(500));
            w.zombies[0].credit = 0;
            assert_eq!(attack(w, 500), NamedTurn::Saving);
            w.zombies[0].credit = 40 * SECOND;
            assert_eq!(attack(w, 500), NamedTurn::Acted);
            assert!(w.zombies[0].recall::<Fuse>("TEST_FUSE").is_none());
            assert_eq!(attack(w, 9000), NamedTurn::Idle);
            let bang = ("Test fuse".to_owned(), Some("Bang!".to_owned()));
            assert_eq!(heard(w)[1], bang);
        }
        assert_eq!(copy.monsters(), w.monsters());
        w.clear_action_feedback();
        assert!(heard(&w).is_empty());
        w.zombies[0].transform(data().monster_definition("walker").unwrap());
        assert!(w.zombies[0].timers.state.empty());
    }

    /// A rule for a data type finds an attack with an id of its own. While
    /// the attack fails, it costs nothing and leaves no trace.
    #[test]
    fn a_failed_attack_leaves_no_trace() {
        let mut w = yard(Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 5, y: 0 }, "drunk").unwrap();
        w.zombies[1].credit = 100 * SECOND;
        let untouched = save(&w);
        assert_eq!(w.try_named_attack(1, 99, None), NamedTurn::Idle);
        assert_eq!(save(&w), untouched);
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
        assert_eq!(w.zombies[1].credit, 90 * SECOND);
        let notice = w.attack_notices().next().unwrap();
        assert_eq!((notice.attacker, notice.attack), ("drunk", "loud_hiccup"));
        assert_eq!(notice.name, &HICCUP.name);
        w.set_attack_wait(1, "loud_hiccup", 100, 2);
        assert_eq!(w.try_named_attack(1, 299, None), NamedTurn::Idle);
        assert_eq!(w.try_named_attack(1, 300, None), NamedTurn::Acted);
    }

    fn with_species(species: &str) -> World<'static> {
        let mut w = yard(Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 5, y: 0 }, species).unwrap();
        w.zombies[1].credit = 100 * SECOND;
        w
    }

    /// Three attacks are ready at once. Each call uses one that still is,
    /// in an order from the combat dice, so a loaded copy takes the same one.
    #[test]
    fn one_of_several_ready_attacks_is_chosen() {
        let used = |w: &World<'_>| {
            let notices = w.attack_notices();
            notices.map(|n| n.attack.to_owned()).collect::<Vec<_>>()
        };
        let mut w = with_species("choir");
        let mut copy = restore(with_species("choir"), save(&w)).unwrap();
        for w in [&mut w, &mut copy] {
            for _ in 0..3 {
                assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
            }
            assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Idle);
        }
        assert_eq!(used(&w), used(&copy));
        let mut all = used(&w);
        all.sort();
        assert_eq!(all, ["alto", "bass", "tenor"]);
        assert_eq!(w.zombies[1].credit, 70 * SECOND);
    }

    /// BN declares some attacks without a cooldown. One that costs nothing
    /// would then be used again and again at one moment, so it waits a second.
    #[test]
    fn a_free_attack_without_a_cooldown_is_not_ready_at_once() {
        let mut w = with_species("eager");
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Idle);
        w.advance_time(100).unwrap();
        assert!(restore(with_species("eager"), save(&w)).is_ok());
        assert_eq!(w.try_named_attack(1, 100 + SECOND, None), NamedTurn::Acted);
    }

    /// Branches that add a rule add a row at the same time. Git keeps the
    /// lines of both only for a table with `merge=union`, and each row must be
    /// one whole line.
    #[test]
    fn rows_of_two_rules_merge() {
        let attributes = include_str!("../../../../../.gitattributes");
        let rule = "crates/crt-core/src/world/tactics/named/table.rs merge=union";
        assert!(attributes.lines().any(|line| line == rule));
        let source = include_str!("named/table.rs");
        let (head, rest) = source.split_once("&[&NamedAttack] = &[\n").unwrap();
        assert!(head.contains("\n#[rustfmt::skip]\n"));
        let (rows, _) = rest.split_once("\n];\n").unwrap();
        for row in rows.lines().map(str::trim) {
            let whole = row.ends_with(',') && row.matches('&').count() == 1;
            assert!(whole || row.starts_with("//"), "{row}");
        }
    }

    /// Edit a save in ways that play cannot produce. A game from before the
    /// wave of the attack neither uses it nor accepts its state.
    #[test]
    fn older_games_and_impossible_states_have_no_attack() {
        let start = |wave, state: Value| {
            let mut saved = save(&yard(wave));
            saved["zones"][0]["monsters"][0]["timers"] =
                json!({"ready":{},"holding_until":0,"state":{"attacks":state}});
            load(wave, saved)
                .map(drop)
                .map_err(|e| e.root_cause().to_string())
        };
        let now = Some(Wave::CURRENT);
        let first = Wave::of_release("0.207.0");
        let fuse = |state: Value| json!({"TEST_FUSE":state});
        assert_eq!(start(now, fuse(json!({"off":true}))), Ok(()));
        for (wave, state, error) in [
            (now, json!({}), "empty attack state"),
            (now, json!({"UNKNOWN":{"off":true}}), "unknown named attack"),
            (first, fuse(json!({"off":true})), "unknown named attack"),
            (
                None,
                fuse(json!({"off":true})),
                "monster state without its rules",
            ),
            (
                now,
                fuse(json!({"ready_at":501})),
                "invalid clock of a named attack",
            ),
            (now, fuse(json!({})), "invalid clock of a named attack"),
            (
                now,
                fuse(json!({"memory":{"lit_at":1}})),
                "a fuse from the future",
            ),
        ] {
            assert_eq!(start(wave, state), Err(error.to_owned()));
        }
        for wave in [None, first] {
            assert_eq!(attack(&mut yard(wave), 0), NamedTurn::Idle);
        }
        // The rule of the hiccup never switches it off.
        let mut saved = save(&with_species("drunk"));
        saved["zones"][0]["monsters"][1]["timers"] = json!({"ready":{},"holding_until":0,
            "state":{"attacks":{"loud_hiccup":{"off":true}}}});
        let error = restore(with_species("drunk"), saved).map(drop).unwrap_err();
        let cause = error.root_cause().to_string();
        assert_eq!(cause, "attack that cannot be switched off");
        let mut saved = save(&yard(now));
        saved["tactics"]["notices"] = json!([{"attacker":"walker","attack":"TEST_FUSE"}]);
        assert!(load(now, saved).is_err());
    }

    /// Species that act by themselves. `declare` gives them their attacks and
    /// `glow` changes one trait, so the same ids make other catalogs.
    fn fighters(declare: bool, glow: u16) -> Catalog {
        let row = |id: &str, speed: u16, flags: &[&str]| {
            json!({"type":"MONSTER","id":id,"hp":8,"speed":speed,"flags":flags,
                "aggression":100,"morale":100,"vision_day":10,"vision_night":10,
                "melee_dice":1,"melee_dice_sides":2,"melee_skill":2,"attack_cost":100})
        };
        let mut rows = vec![
            json!({"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
            json!({"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#"}),
            row("sentry", 100, &["SEES", "IMMOBILE"]),
            row("brawler", 140, &["SEES"]),
            row("sloth", 30, &["SEES", "IMMOBILE"]),
            row("martyr", 100, &["SEES", "IMMOBILE"]),
            row("culler", 140, &["SEES"]),
            row("dummy", 0, &[]),
            row("larva", 0, &[]),
        ];
        rows[3]["special_attacks"] = json!([{"type":"bite","cooldown":5}]);
        rows[8]["upgrades"] = json!({"age_grow":1,"into":"sentry"});
        rows[2]["luminance"] = json!(glow);
        let mut data = Catalog::from_json(&json!(rows).to_string()).unwrap();
        let fuse = |monster: &str| (monster.to_owned(), "TEST_FUSE", None, json!({"reach":2}));
        let cull = |monster: &str, victim: u64| {
            (
                monster.to_owned(),
                "cull",
                Some("test_cull"),
                json!({"victim":victim}),
            )
        };
        let attacks = [
            fuse("sentry"),
            fuse("brawler"),
            fuse("sloth"),
            cull("martyr", 0),
            cull("culler", 0),
        ];
        for (monster, id, actor, settings) in attacks.into_iter().filter(|_| declare) {
            let attack = AttackDeclaration {
                id: id.into(),
                actor: actor.map(str::to_owned),
                cooldown: 5,
                settings,
            };
            data.declare_attack(&monster, attack);
        }
        data
    }

    fn fighting() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| fighters(true, 0))
    }

    /// The survivor is at x 1 of one row, the monsters at the given squares.
    fn scene<'d>(
        data: &'d Catalog,
        wave: Option<Wave>,
        row: &str,
        monsters: &[(u16, &str)],
    ) -> World<'d> {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"#":"t_wall"}}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        for &(x, id) in monsters {
            w.spawn_monster(Point { x, y: 0 }, id).unwrap();
        }
        w
    }

    fn ready_at(w: &World<'_>, index: usize, id: &str) -> Option<u64> {
        let state = w.zombies[index].attack_state(id);
        state.map(|state| state.ready_at)
    }

    /// A monster that cannot move still uses its attack when time passes. The
    /// clock and the memory survive a save in the middle, and the loaded copy
    /// does the same at the same moments: cooldown 5 used at 100 is ready at
    /// 600, where the fuse burns down.
    #[test]
    fn an_immobile_monster_uses_its_attack() {
        let new = || scene(fighting(), Some(Wave::CURRENT), "......", &[(3, "sentry")]);
        let mut w = new();
        w.advance_time(100).unwrap();
        assert_eq!(heard(&w), [("Test fuse".to_owned(), None)]);
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(600));
        let clock = w.named_attack_clocks(&w.zombies[0]).next().unwrap();
        assert_eq!(
            (clock.attack, clock.left, clock.off),
            ("TEST_FUSE", 500, false)
        );
        w.advance_time(400).unwrap();
        // Each call of `advance_time` forgets the notices before it.
        assert!(heard(&w).is_empty());
        let mut copy = restore(new(), save(&w)).unwrap();
        let bang = [("Test fuse".to_owned(), Some("Bang!".to_owned()))];
        for (moves, expected) in [(100, &bang[..]), (1400, &[])] {
            for w in [&mut w, &mut copy] {
                w.advance_time(moves).unwrap();
                assert_eq!(heard(w), expected);
                assert!(w.named_attack_clocks(&w.zombies[0]).next().unwrap().off);
            }
            assert_eq!(save(&w), save(&copy));
        }
    }

    /// The attack leaves the rest of the turn to the blow, as in BN, but no
    /// second attack starts in the same action.
    #[test]
    fn an_attack_and_a_blow_fit_in_one_turn() {
        let mut w = scene(fighting(), Some(Wave::CURRENT), "......", &[(2, "brawler")]);
        w.advance_time(100).unwrap();
        // 14000 credit, 4000 for the fuse, 10000 for the ordinary blow.
        assert_eq!(w.zombies[0].credit, 0);
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(600));
        assert_eq!(w.zombies[0].special_ready_at(SpecialAttack::Bite), None);
        w.advance_time(100).unwrap();
        assert_eq!(
            w.zombies[0].special_ready_at(SpecialAttack::Bite),
            Some(700)
        );
        assert_eq!(w.zombies[0].credit, 40 * SECOND);
    }

    /// With less credit than the attack costs, the monster waits for it.
    #[test]
    fn a_poor_monster_saves_its_moves() {
        let mut w = scene(fighting(), Some(Wave::CURRENT), "......", &[(3, "sloth")]);
        w.advance_time(100).unwrap();
        assert_eq!((w.zombies[0].credit, heard(&w).len()), (30 * SECOND, 0));
        w.advance_time(100).unwrap();
        assert_eq!(heard(&w).len(), 1);
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(700));
    }

    /// Who the attack is aimed at: the enemy of a friend, nobody for a docile
    /// one, the survivor in sight and nobody behind a wall.
    #[test]
    fn friends_and_blind_monsters_choose_their_foe() {
        let wave = Some(Wave::CURRENT);
        let mut w = scene(fighting(), wave, "......", &[(3, "sentry"), (4, "dummy")]);
        assert_eq!(w.named_foe(0, 0), Some(Target::Player));
        w.zombies[0].timers.friendly_until = Some(1000);
        assert_eq!(w.named_foe(0, 0), Some(Target::Monster(1)));
        w.zombies[0].timers.docile = true;
        assert_eq!(w.named_foe(0, 0), None);
        let w = scene(fighting(), wave, "..#...", &[(3, "sentry")]);
        assert_eq!(w.named_foe(0, 0), None);
    }

    /// A monster that fights another one aims its attacks at that monster,
    /// like BN's attack_target, and not at the survivor behind it. The wild
    /// monsters here have no faction, so BN's root leaves them to their mood.
    #[test]
    fn the_foe_is_the_hunted_monster() {
        let monsters = [(4, "sentry"), (5, "dummy")];
        let mut w = scene(fighting(), Some(Wave::CURRENT), "......", &monsters);
        assert_eq!(w.named_foe(0, 0), Some(Target::Player));
        w.enable_lifecycle(42).unwrap();
        assert_eq!(w.named_foe(0, 0), Some(Target::Monster(1)));
    }

    /// An attack can kill its user. The turn ends and the next monster acts.
    #[test]
    fn an_attack_that_kills_its_user_ends_the_turn() {
        let monsters = [(2, "martyr"), (3, "sentry")];
        let mut w = scene(fighting(), Some(Wave::CURRENT), "......", &monsters);
        w.advance_time(100).unwrap();
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(600));
        assert_eq!(heard(&w).len(), 2);
    }

    /// A death in front of the attacker moves its place in the list. It goes
    /// on with its own turn and still strikes with the rest of its moves.
    #[test]
    fn an_attacker_keeps_its_turn_when_an_earlier_one_dies() {
        let monsters = [(5, "dummy"), (2, "culler")];
        let mut w = scene(fighting(), Some(Wave::CURRENT), "......", &monsters);
        w.advance_time(100).unwrap();
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[0].spawn_index, 1);
        assert_eq!(w.zombies[0].credit, 0);
    }

    /// monster::poly starts the attacks of the new species on their full
    /// cooldown, in games of this wave only. Growth does the same, and the
    /// save of the grown monster loads.
    #[test]
    fn a_new_species_waits_for_its_attacks() {
        const DAY: u64 = 86_400 * SECOND;
        let wave = Some(Wave::CURRENT);
        let mut w = scene(fighting(), wave, "......", &[(3, "sentry")]);
        w.switch_off_attack(0, "TEST_FUSE");
        w.zombies[0].restart_named_attacks(fighting(), 1000, wave);
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(1500));
        assert!(!w.zombies[0].named_off("TEST_FUSE"));
        for old in [None, Wave::of_release("0.209.0")] {
            let mut w = scene(fighting(), wave, "......", &[(3, "sentry")]);
            w.zombies[0].restart_named_attacks(fighting(), 1000, old);
            assert!(w.zombies[0].timers.state.empty());
        }
        let hatchery = || {
            let mut w = scene(fighting(), wave, "......", &[]);
            w.enable_advanced_tactics().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.spawn_monster(Point { x: 4, y: 0 }, "larva").unwrap();
            w
        };
        let mut w = hatchery();
        w.elapsed_moves = DAY;
        w.advance_lifecycle(DAY - 100, false);
        assert_eq!(w.zombies[0].kind.id(), "sentry");
        assert_eq!(ready_at(&w, 0, "TEST_FUSE"), Some(DAY + 500));
        let loaded = restore(hatchery(), save(&w)).unwrap();
        assert_eq!(ready_at(&loaded, 0, "TEST_FUSE"), Some(DAY + 500));
    }

    /// Games without a wave and of 0.209.0 never ask the table: they stay as
    /// with a catalog that declares nothing, and save no new field. A game of
    /// this wave refuses a catalog whose traits changed.
    #[test]
    fn older_games_never_ask_the_table() {
        let plain = fighters(false, 0);
        for wave in [None, Wave::of_release("0.209.0")] {
            let monsters = [(3, "sentry")];
            let mut w = scene(fighting(), wave, "......", &monsters);
            let mut twin = scene(&plain, wave, "......", &monsters);
            w.advance_time(1000).unwrap();
            twin.advance_time(1000).unwrap();
            let saved = save(&w);
            assert_eq!(saved, save(&twin));
            assert!(saved["tactics"].get("trait_rules").is_none());
            assert!(saved["tactics"].get("notices").is_none());
        }
        let wave = Some(Wave::CURRENT);
        let saved = save(&scene(fighting(), wave, "......", &[(3, "sentry")]));
        assert!(saved["tactics"].get("trait_rules").is_some());
        let glowing = fighters(true, 6);
        let other: WorldSnapshot = serde_json::from_value(saved).unwrap();
        let mut fresh = scene(&glowing, wave, "......", &[]);
        let error = fresh
            .restore_snapshot(&other, |_| unreachable!())
            .unwrap_err();
        assert!(format!("{error:#}").contains("monster traits or named attacks changed"));
    }

    /// What: when a ready named attack runs `perform` and returns
    /// `Performed::No` (such as `HICCUP` at `now < 100`),
    /// `named_attack_turn_with_quarry` must not hand back a stale cached
    /// quarry. Why: `#347` P0 fix so `hunt` recomputes fresh after any world
    /// mutation. How: invoke both `try_named_attack_checked` and
    /// `named_attack_turn_with_quarry` on `drunk` at `now = 99`.
    #[test]
    fn performed_no_clears_reused_quarry() {
        let mut w = yard(Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 5, y: 0 }, "drunk").unwrap();
        w.zombies[1].credit = 100 * SECOND;
        assert_eq!(
            w.try_named_attack_checked(1, 99, None),
            (NamedTurn::Idle, true)
        );
        let (turn, reused) = w.named_attack_turn_with_quarry(1, 99);
        assert_eq!(turn, NamedTurn::Idle);
        assert!(reused.is_none());
    }

    /// What: `rule_in_wave` skips rules whose gate the wave has not reached.
    /// Why: filtering before `.find` keeps a future-wave rule from shadowing
    /// an earlier wave's rule. How: query a real wave-3 `NAMED` attack under
    /// `0.209.0` and under `Wave::CURRENT`.
    #[test]
    fn rule_in_wave_filters_before_matching() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, _) = Catalog::load_with_maps(&root).unwrap();
        let (def, attack) = data
            .monster_definitions()
            .flat_map(|d| d.tactics.declared.values().map(move |a| (d, a)))
            .find(|(d, a)| rule(&data, d, a).is_some())
            .expect("at least one named attack");
        let old = Wave::of_release("0.209.0").unwrap();
        assert!(rule_in_wave(&data, def, attack, Some(old)).is_none());
        assert!(rule_in_wave(&data, def, attack, Some(Wave::CURRENT)).is_some());
    }
}
