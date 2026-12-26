//! The mood of a monster: anger, fear and calm, and the monsters that heal.
//! BN's `monster::process_triggers`, `compute_plan`, `apply_damage`, `on_hit`,
//! `die`, `process_effects_internal` and `batch_turns`.
//!
//! A monster whose mood differs from the one that it would have without this
//! module keeps its [`Temperament`]. `FACTION_MEMORY` monsters also keep
//! [`Grudges`] towards factions, which outlast a change of species.
//! [`Monster::mood`] is the only reader of both.
//!
//! BN asks the triggers once per action of a monster; here once per second.
//! Blows and deaths act at once.

mod rules;
#[cfg(test)]
mod tests;

use super::actor_state::Slot;
use super::chase::targets::{monster_power, survivor_gap, survivor_power, Held};
use super::features::subsystem::Subsystem;
use super::{gates, Combatant, Monster, Outcome, World, MOVES_PER_TURN};
use crate::attitude::{FactionRelation, Mood, Stance};
use crate::{FieldKind, Map, MonsterAttitude, MonsterDefinition, Point, Season};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SECOND: u64 = MOVES_PER_TURN as u64;
const PLAYER: &str = "player";
const MAX_GRUDGES: usize = 4096;
const MAX_HEALED: usize = 4096;

/// BN's `anger`, `morale` and `aggro_character`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Temperament {
    anger: i32,
    morale: i32,
    aggro: bool,
}

impl Slot for Temperament {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_MOOD
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            [self.anger, self.morale]
                .iter()
                .all(|v| v.unsigned_abs() <= rules::LIMIT as u32),
            "invalid monster mood"
        );
        Ok(())
    }
    /// `monster::poly` gives the values of the new species.
    fn survives(&self, _: &MonsterDefinition) -> bool {
        false
    }
    fn travels(&self) -> bool {
        true
    }
}

/// BN's `faction_anger`. People are the faction `player`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grudges {
    towards: BTreeMap<String, i32>,
}

impl Slot for Grudges {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_MOOD
    }
    /// A monster that changed its species can hold a grudge against its new
    /// own faction. A faction without a species can only come from an import.
    fn validate(&self, world: &World<'_>, _: &Map<'_>, actor: &Monster<'_>, _: u64) -> Result<()> {
        let imported = |key: &str| {
            actor
                .native
                .as_ref()
                .is_some_and(|n| n.mount_anger.contains_key(key))
        };
        ensure!(
            !self.towards.is_empty()
                && self.towards.len() <= MAX_GRUDGES
                && self
                    .towards
                    .keys()
                    .all(|key| !key.is_empty() && (world.known_faction(key) || imported(key))),
            "invalid faction anger"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        true
    }
}

/// Healing that the survivor saw during the last action.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Healed {
    /// The spawn slot. Monsters of one species are told of one by one.
    pub slot: usize,
    pub monster: String,
    pub amount: u16,
    /// Healed by `regenerates_in_dark`.
    pub dark: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Heals {
    rows: Vec<Healed>,
    /// Monsters in view that the sun burned during the last action.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    burnt: Vec<Burnt>,
}

/// A monster that the survivor saw burn in the sunlight.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Burnt {
    slot: usize,
    monster: String,
}

impl Subsystem for Heals {
    fn wave() -> u16 {
        gates::COMBAT_MONSTER_MOOD
    }
    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        let known = |monster: &str| world.map.catalog().monster_definition(monster).is_some();
        ensure!(
            !(self.rows.is_empty() && self.burnt.is_empty())
                && self.rows.len() <= MAX_HEALED
                && self.burnt.len() <= MAX_HEALED
                && self
                    .rows
                    .iter()
                    .all(|row| row.amount > 0 && known(&row.monster))
                && self.burnt.iter().all(|row| known(&row.monster)),
            "invalid healing notice"
        );
        Ok(())
    }
}

/// Who did something to a monster.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Culprit {
    Nobody,
    /// The survivor or a resident.
    Character,
    /// A monster of this faction.
    Monster(String),
}

impl Culprit {
    fn faction(&self) -> Option<&str> {
        match self {
            Self::Nobody => None,
            Self::Character => Some(PLAYER),
            Self::Monster(faction) => Some(faction),
        }
    }
}

/// Whom the plan of a monster is after.
enum Target {
    Survivor,
    Resident(u32),
    /// The index of a monster of a hostile faction.
    Monster(usize),
}

/// The monsters of its faction that saw a victim, and what they make of it.
pub(super) struct Witnesses {
    /// Spawn slots. A death moves the indexes.
    slots: Vec<usize>,
    anger: i32,
    morale: i32,
}

impl Monster<'_> {
    /// The mood that decides the attitude. Without any change it is the one
    /// of the imported creature, or else of the species.
    pub(super) fn mood(&self) -> Mood {
        let mut mood = Mood {
            friendly: self.bn_friendly(),
            ..self.native.as_ref().map(|n| n.mood).unwrap_or_default()
        };
        if let Some(own) = self.timers.state.mood.as_deref() {
            mood.anger = Some(own.anger);
            mood.morale = Some(own.morale);
            mood.aggro_character = Some(own.aggro);
        }
        if let Some(grudges) = &self.timers.state.grudges {
            mood.player_anger = grudges.towards.get(PLAYER).copied().unwrap_or(0);
        }
        mood
    }

    /// The anger of a `FACTION_MEMORY` monster towards a faction.
    pub(super) fn anger_towards(&self, faction: &str) -> i32 {
        match &self.timers.state.grudges {
            Some(grudges) => grudges.towards.get(faction),
            None => self
                .native
                .as_ref()
                .and_then(|n| n.mount_anger.get(faction)),
        }
        .copied()
        .unwrap_or(0)
    }

    /// The values that the monster has without any change of this module.
    /// BN clamps the values of a species at its first action.
    fn resting(&self, def: &MonsterDefinition) -> Temperament {
        let native = self.native.as_ref().map(|n| n.mood).unwrap_or_default();
        Temperament {
            anger: native.anger.unwrap_or_else(|| rules::calm(def.aggression)),
            morale: native.morale.unwrap_or_else(|| rules::calm(def.morale)),
            aggro: native.aggro_character.unwrap_or(def.aggro_character),
        }
    }

    fn temperament(&self, def: &MonsterDefinition) -> Temperament {
        match self.timers.state.mood.as_deref() {
            Some(&own) => own,
            None => {
                let rest = self.resting(def);
                Temperament {
                    anger: rules::bounded(rest.anger),
                    morale: rules::bounded(rest.morale),
                    ..rest
                }
            }
        }
    }

    fn keep_temperament(&mut self, def: &MonsterDefinition, mut new: Temperament) {
        new.anger = rules::bounded(new.anger);
        new.morale = rules::bounded(new.morale);
        self.timers.state.mood = (new != self.resting(def)).then(|| Box::new(new));
    }

    /// BN `iuse::pheromone`: sets the monster's anger to 0 (passive, not friendly).
    pub(in crate::world) fn pacify(&mut self, def: &MonsterDefinition) {
        let mut temp = self.temperament(def);
        temp.anger = 0;
        self.keep_temperament(def, temp);
    }

    /// BN `mdefense::revenge_aggro`: raise anger and morale to at least 100.
    pub(in crate::world) fn raise_revenge_mood(&mut self, def: &MonsterDefinition) {
        let mut now = self.temperament(def);
        now.anger = now.anger.max(100);
        now.morale = now.morale.max(100);
        self.keep_temperament(def, now);
    }

    /// Current bounded `(anger, morale)` of this monster.
    #[cfg(test)]
    pub(in crate::world) fn anger_and_morale(&self, def: &MonsterDefinition) -> (i32, i32) {
        let now = self.temperament(def);
        (now.anger, now.morale)
    }

    /// `monster::add_faction_anger`. A monster bears no grudge against its own.
    fn resent(&mut self, def: &MonsterDefinition, faction: &str, amount: i32) {
        if amount == 0 || faction.is_empty() || faction == def.default_faction {
            return;
        }
        if self.timers.state.grudges.is_none() {
            let mut towards = BTreeMap::new();
            if let Some(native) = &self.native {
                towards.extend(native.mount_anger.clone());
                if native.mood.player_anger != 0 {
                    towards.insert(PLAYER.to_owned(), native.mood.player_anger);
                }
            }
            towards.retain(|key, _| !key.is_empty() && *key != def.default_faction);
            while towards.len() > MAX_GRUDGES {
                towards.pop_last();
            }
            self.timers.state.grudges = Some(Box::new(Grudges { towards }));
        }
        let towards = &mut self.timers.state.grudges.as_mut().expect("grudges").towards;
        if towards.len() < MAX_GRUDGES || towards.contains_key(faction) {
            let anger = towards.entry(faction.to_owned()).or_insert(0);
            *anger = anger.saturating_add(amount);
        }
        if towards.is_empty() {
            self.timers.state.grudges = None;
        }
    }

    /// `monster::process_trigger`: the sets of the own species decide what an
    /// event does. All three can apply.
    fn provoke(&mut self, def: &MonsterDefinition, trigger: &str, amount: i32, by: &Culprit) {
        let temper = &def.traits.temper;
        let [angers, placates] = [&temper.anger, &temper.placate].map(|s| s.contains(trigger));
        let fears = def.fear_triggers.contains(trigger);
        let anger = i32::from(angers) - i32::from(placates);
        let mut now = self.temperament(def);
        if fears {
            now.morale = now.morale.saturating_sub(amount);
        }
        let anger = anger.saturating_mul(amount);
        // A remembering monster keeps the anger for the one who caused it.
        // BN files anger without a culprit where nothing reads it.
        let memory = self.flagged(def, "FACTION_MEMORY");
        if !memory {
            now.anger = now.anger.saturating_add(anger);
        }
        self.keep_temperament(def, now);
        if memory {
            if let Some(faction) = by.faction() {
                self.resent(def, faction, anger);
            }
        }
    }

    /// BN's `has_flag`: a flag of the species or of the single monster.
    fn flagged(&self, def: &MonsterDefinition, flag: &str) -> bool {
        def.flags.contains(flag) || self.has_monster_flag(flag)
    }

    /// `monster::is_fleeing` from a person at this square, `gap` squares away
    /// by BN's rounded distance.
    fn flees_from(&self, now: Temperament, at: Point, gap: u16) -> bool {
        now.anger < 100
            && now.morale < 100
            && match self.attitude(at) {
                MonsterAttitude::Flee => true,
                MonsterAttitude::Follow => gap <= 4,
                _ => false,
            }
    }

    /// A pet of the survivor, which BN's `friendly` leaves out of the plan.
    fn is_pet(&self) -> bool {
        self.bn_friendly()
            || self.timers.friendly_until.is_some()
            || self.hub_turret
            || self.mission_pet.is_some()
            || self.is_rescue_dog()
            || self.tamed_by_feeding()
            || self.summon.as_ref().is_some_and(|s| s.friendly())
    }
}

/// NETHER_ATTENTION is a rule of the attitude, not an event of the mood. No
/// effect `attention` exists yet, so nothing passes `true` here.
pub(super) fn nether_attack(def: &MonsterDefinition, attention: bool) -> bool {
    attention && def.traits.temper.anger.contains("NETHER_ATTENTION")
}

fn season_name(season: Season) -> &'static str {
    match season {
        Season::Spring => "SPRING",
        Season::Summer => "SUMMER",
        Season::Autumn => "AUTUMN",
        Season::Winter => "WINTER",
    }
}

impl<'a> World<'a> {
    fn kind_definition(&self, index: usize) -> Option<&'a MonsterDefinition> {
        let actor = &self.zombies[index];
        actor
            .definition
            .or_else(|| self.monster_definition(actor.kind))
    }
}

impl World<'_> {
    pub(super) fn mood_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_MONSTER_MOOD)
    }

    /// Healing of monsters in view during the last action, summed per
    /// monster. The next action clears it.
    pub fn healed_monsters(&self) -> &[Healed] {
        self.features.heals.as_deref().map_or(&[], |h| &h.rows)
    }

    /// The kinds of the monsters seen to burn in the sunlight during the last
    /// action, one for each monster.
    pub fn sunburnt_monsters(&self) -> impl ExactSizeIterator<Item = &str> {
        let rows = self.features.heals.as_deref().map_or(&[][..], |h| &h.burnt);
        rows.iter().map(|row| row.monster.as_str())
    }

    fn note_sunburn(&mut self, index: usize) {
        let actor = &self.zombies[index];
        if !self.can_see(actor.position) {
            return;
        }
        let row = Burnt {
            slot: actor.spawn_index,
            monster: actor.kind.id().to_owned(),
        };
        let burnt = &mut self
            .features
            .heals
            .get_or_insert_with(Default::default)
            .burnt;
        if burnt.len() < MAX_HEALED && !burnt.contains(&row) {
            burnt.push(row);
        }
    }

    pub(super) fn clear_heal_notices(&mut self) {
        self.features.heals = None;
    }

    /// A faction of people or of any species.
    pub(super) fn known_faction(&self, faction: &str) -> bool {
        faction == PLAYER
            || self
                .map
                .catalog()
                .monster_definitions()
                .any(|d| d.default_faction == faction)
    }

    /// The same random numbers for the same monster, second and purpose, so
    /// that no saved stream moves.
    fn mood_rolls(&self, slot: usize, second: u64, event: &[u8]) -> crate::random::Random {
        if self.lifecycle.is_some() {
            return self.lifecycle_rolls(slot, second, event);
        }
        let mut key = crate::fingerprint::Fingerprint::new();
        key.record(&(self.active_zone(), slot, second, event))
            .expect("event identity");
        crate::random::Random(key.finish())
    }

    /// HURT: a monster survived damage. Who did it is added by
    /// [`World::land_blow`] or [`World::blame`].
    pub(super) fn wound_mood(&mut self, index: usize, damage: u32) {
        if damage == 0 || !self.mood_enabled() {
            return;
        }
        let Some(def) = self.kind_definition(index) else {
            return;
        };
        self.zombies[index].provoke(def, "HURT", rules::hurt_amount(damage), &Culprit::Nobody);
    }

    /// The part of HURT that needs the one who did it: a person makes the
    /// anger meant for people, and a remembering monster notes the faction.
    pub(super) fn blame(&mut self, slot: usize, lost: u16, by: &Culprit) {
        if lost == 0 || *by == Culprit::Nobody || !self.mood_enabled() {
            return;
        }
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let Some(def) = self.kind_definition(index) else {
            return;
        };
        let actor = &mut self.zombies[index];
        if *by == Culprit::Character {
            let mut now = actor.temperament(def);
            now.aggro = true;
            actor.keep_temperament(def, now);
        }
        if actor.flagged(def, "FACTION_MEMORY") {
            let temper = &def.traits.temper;
            let sign = i32::from(temper.anger.contains("HURT"))
                - i32::from(temper.placate.contains("HURT"));
            let amount = sign * rules::hurt_amount(lost.into());
            actor.resent(def, by.faction().expect("a culprit"), amount);
        }
    }

    /// The members of the victim's faction that see it, itself included.
    fn witnesses(&self, index: usize, trigger: &str) -> Option<Witnesses> {
        let def = self.kind_definition(index)?;
        let temper = &def.traits.temper;
        let anger = 15
            * (i32::from(temper.anger.contains(trigger))
                - i32::from(temper.placate.contains(trigger)));
        let morale = -15 * i32::from(def.fear_triggers.contains(trigger));
        if anger == 0 && morale == 0 {
            return None;
        }
        let victim = self.zombies[index].position;
        let slots = (0..self.zombies.len())
            .filter(|&i| {
                self.kind_definition(i)
                    .is_some_and(|d| d.default_faction == def.default_faction)
                    && self.sees_actor_at(&self.zombies[i], victim, 100, self.elapsed_moves)
            })
            .map(|i| self.zombies[i].spawn_index)
            .collect();
        Some(Witnesses {
            slots,
            anger,
            morale,
        })
    }

    fn move_witnesses(&mut self, seen: &Witnesses, by: &Culprit) {
        for &slot in &seen.slots {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let Some(def) = self.kind_definition(index) else {
                continue;
            };
            let actor = &mut self.zombies[index];
            let memory = actor.flagged(def, "FACTION_MEMORY");
            let mut now = actor.temperament(def);
            now.morale = now.morale.saturating_add(seen.morale);
            if !memory {
                now.anger = now.anger.saturating_add(seen.anger);
            }
            actor.keep_temperament(def, now);
            if let (true, Some(faction)) = (memory, by.faction()) {
                actor.resent(def, faction, seen.anger);
            }
        }
    }

    /// FRIEND_DIED for a death without a known culprit. [`World::land_blow`] adds
    /// the grudges of a death with one.
    pub(super) fn mourners(&self, index: usize) -> Option<Witnesses> {
        if !self.mood_enabled() {
            return None;
        }
        let victim = self.zombies[index].spawn_index;
        let mut seen = self.witnesses(index, "FRIEND_DIED")?;
        seen.slots.retain(|&slot| slot != victim);
        Some(seen)
    }

    pub(super) fn mourn(&mut self, seen: Witnesses) {
        self.move_witnesses(&seen, &Culprit::Nobody);
    }

    /// A blow that hits a monster: BN's `apply_damage`, `on_hit` and `die`.
    /// `hit` applies the damage. It follows the culprit's share of HURT, then
    /// FRIEND_ATTACKED by the victim's triggers, then FRIEND_DIED.
    pub(super) fn land_blow(
        &mut self,
        index: usize,
        by: Culprit,
        hit: impl FnOnce(&mut Self) -> Outcome,
    ) -> Outcome {
        self.strike_blow(index, by, true, hit)
    }

    /// Damage that BN deals with `apply_damage` alone, as a vehicle, a push or
    /// a blast does: the culprit is blamed, but nobody sees an attack.
    pub(super) fn land_harm(
        &mut self,
        index: usize,
        by: Culprit,
        hit: impl FnOnce(&mut Self) -> Outcome,
    ) -> Outcome {
        self.strike_blow(index, by, false, hit)
    }

    fn strike_blow(
        &mut self,
        index: usize,
        by: Culprit,
        on_hit: bool,
        hit: impl FnOnce(&mut Self) -> Outcome,
    ) -> Outcome {
        if by == Culprit::Nobody || !self.mood_enabled() {
            return hit(self);
        }
        let slot = self.zombies[index].spawn_index;
        let health = self.zombies[index].hp;
        let attacked = on_hit
            .then(|| self.witnesses(index, "FRIEND_ATTACKED"))
            .flatten();
        // BN's `die` leaves before FRIEND_DIED for a summon.
        let died = if self.zombies[index].summon.is_none() {
            self.witnesses(index, "FRIEND_DIED")
        } else {
            None
        };
        let angers = on_hit
            && self
                .kind_definition(index)
                .is_some_and(|d| d.traits.temper.anger.contains("FRIEND_ATTACKED"));
        let outcome = hit(self);
        if outcome == Outcome::Blocked {
            return outcome;
        }
        if let Some(found) = self.monster_index(slot) {
            let lost = health.saturating_sub(self.zombies[found].hp);
            self.blame(slot, lost, &by);
            if angers && by == Culprit::Character {
                if let Some(def) = self.kind_definition(found) {
                    let actor = &mut self.zombies[found];
                    let mut now = actor.temperament(def);
                    now.aggro = true;
                    actor.keep_temperament(def, now);
                }
            }
        }
        if let Some(seen) = attacked {
            self.move_witnesses(&seen, &by);
        }
        if outcome == Outcome::Killed {
            if let Some(mut seen) = died {
                // The mood moved when the body fell. Only the memory is left.
                seen.morale = 0;
                seen.slots.retain(|&s| {
                    s != slot
                        && self
                            .monster_index(s)
                            .is_some_and(|i| self.zombies[i].has_monster_flag("FACTION_MEMORY"))
                });
                self.move_witnesses(&seen, &by);
            }
        }
        outcome
    }

    /// Who the report of a monster blames.
    pub(super) fn culprit(&self, attacker: &Combatant) -> Culprit {
        match attacker {
            Combatant::Player | Combatant::Resident(_) => Culprit::Character,
            Combatant::Monster(id) => self
                .map
                .catalog()
                .monster_definition(id)
                .map_or(Culprit::Nobody, |d| {
                    Culprit::Monster(d.default_faction.clone())
                }),
            _ => Culprit::Nobody,
        }
    }

    /// The level of the fire on each burning monster, before this second's
    /// burn puts out what cannot burn.
    pub(super) fn fire_levels(&self) -> BTreeMap<usize, u8> {
        if !self.mood_enabled() {
            return BTreeMap::new();
        }
        let now = self.elapsed_moves / SECOND * SECOND;
        self.zombies
            .iter()
            .filter(|m| m.burning_until() >= now && m.burning_until() != 0)
            .map(|m| {
                let level = rules::fire_level((m.burning_until() - now) / SECOND);
                (m.spawn_index, level)
            })
            .collect()
    }

    fn effect_level(&self, index: usize, effect: &str, fire: Option<u8>) -> Option<u8> {
        let actor = &self.zombies[index];
        match effect {
            "onfire" => fire,
            // Acid of a spell, and the timed state of acid from elsewhere.
            "corroding" => actor
                .spell_effects
                .iter()
                .filter(|e| {
                    self.map
                        .catalog()
                        .effect_rules(&e.spell)
                        .is_some_and(|r| r.status.as_deref() == Some("corroding"))
                })
                .map(|e| rules::acid_level(e.seconds))
                .chain(
                    self.corrosion_level(index, self.elapsed_moves)
                        .map(|level| level.min(5) as u8),
                )
                .max(),
            _ => None,
        }
    }

    fn heal_slot(&mut self, slot: usize, amount: u16, dark: bool) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &mut self.zombies[index];
        let healed = amount.min(actor.max_hp().saturating_sub(actor.hp));
        if healed == 0 {
            return;
        }
        actor.hp += healed;
        let (position, monster) = (actor.position, actor.kind.id().to_owned());
        if !self.can_see(position) {
            return;
        }
        let rows = &mut self
            .features
            .heals
            .get_or_insert_with(Default::default)
            .rows;
        match rows
            .iter_mut()
            .find(|r| r.slot == slot && r.monster == monster && r.dark == dark)
        {
            Some(row) => row.amount = row.amount.saturating_add(healed),
            None => rows.push(Healed {
                slot,
                monster,
                amount: healed,
                dark,
            }),
        }
        rows.truncate(MAX_HEALED);
    }

    pub(in crate::world) fn in_sunlight(&self, p: Point) -> bool {
        self.senses.as_ref().is_some_and(|s| {
            self.map.outdoors(p)
                && !s.calendar.at(self.elapsed_moves).is_night
                && self.ambient_light() >= 40
                && !self.weather().is_some_and(|w| rules::hides_sun(&w.id))
        })
    }

    /// `monster::process_effects_internal` for one calendar second: the
    /// healing, the calm of `regen_morale` and SUNDEATH.
    pub(super) fn heal_monsters(&mut self, second: u64, fire: &BTreeMap<usize, u8>) {
        if !self.mood_enabled() {
            return;
        }
        let clock = self.elapsed_moves;
        self.elapsed_moves = second * SECOND;
        for slot in self.monster_slots() {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let Some(def) = self.kind_definition(index) else {
                continue;
            };
            let rule = &def.traits.healing;
            // BN's effect pass gives a flame that it puts out no duration, and
            // so the first level, before the monster heals.
            let out = self.zombies[index].burning_until() == 0;
            let fire = fire.get(&slot).map(|&level| if out { 1 } else { level });
            let factors: Vec<i64> = rule
                .modifiers
                .iter()
                .filter_map(|(effect, m)| {
                    let level = self.effect_level(index, effect, fire)?;
                    Some(rules::factor(m.base, m.scaling, level))
                })
                .collect();
            let amount = rules::healing(rule.per_second, factors.into_iter());
            self.heal_slot(slot, amount, false);
            let actor = &self.zombies[index];
            let position = actor.position;
            if rule.in_dark {
                let missing = actor.max_hp().saturating_sub(actor.hp);
                let amount = rules::dark_healing(self.light_at(position), missing);
                if amount > 0 && self.mood_rolls(slot, second, b"dark").below(2) == 0 {
                    self.heal_slot(slot, amount, true);
                }
            }
            if rule.restores_morale {
                self.restore_morale(index, def);
            }
            if self.zombies[index].flagged(def, "SUNDEATH") && self.in_sunlight(position) {
                self.note_sunburn(index);
                self.apply_monster_hit(index, 100, super::death::KillCredit::Other);
            }
        }
        self.elapsed_moves = clock;
    }

    /// `regen_morale` at full health.
    fn restore_morale(&mut self, index: usize, def: &MonsterDefinition) {
        let actor = &self.zombies[index];
        if actor.hp < actor.max_hp() {
            return;
        }
        let memory = actor.flagged(def, "FACTION_MEMORY");
        let mut now = actor.temperament(def);
        if actor.flees_from(
            now,
            self.player,
            self.distance_to(actor.position, self.player),
        ) {
            now.morale = def.morale;
            if !memory {
                now.anger = def.aggression;
            }
        }
        if now.morale <= def.morale {
            now.morale = now.morale.saturating_add(1);
        }
        if now.morale < 0 {
            now.morale += 5;
        }
        if !memory {
            if now.anger <= def.aggression {
                now.anger = now.anger.saturating_add(1);
            }
            if now.anger < 0 {
                now.anger += 5;
            }
        }
        self.zombies[index].keep_temperament(def, now);
    }

    /// The noises of the second, the plan of the survivor and the upkeep, for
    /// each monster.
    pub(super) fn advance_moods(&mut self, second: u64) {
        if !self.mood_enabled() {
            return;
        }
        let ridden = self.ridden_slot();
        let has_sounds = self.has_sounds();
        for index in 0..self.zombies.len() {
            let Some(def) = self.kind_definition(index) else {
                continue;
            };
            let slot = self.zombies[index].spawn_index;
            let mut rolls = None;
            if has_sounds {
                self.hear(index, def, second);
            }
            if ridden != Some(slot) && !self.zombies[index].is_pet() {
                self.regard_lazy(index, def, slot, second, &mut rolls);
            }
            self.upkeep_lazy(index, def, slot, second, &mut rolls);
        }
    }

    /// The quietest noise that a monster hears on this square: 10 dB below the
    /// noise around it, or 20 dB with GOODHEARING, but never under 10 dB. BN's
    /// wind noise is not part of it.
    fn hearing_floor(&self, at: Point, good: bool) -> u8 {
        let weather = self.weather().map_or(0, |w| w.sound_attenuation);
        let ambient = if self.map.elevation() < 0 {
            25
        } else if self.map.outdoors(at) {
            35_u8.saturating_add(weather)
        } else {
            35_u8.saturating_add(weather.saturating_mul(2))
        };
        ambient.saturating_sub(if good { 20 } else { 10 }).max(10)
    }

    /// SOUND: `monster::hear_sound` of the noises of the last second, by
    /// those that BN's `can_hear` lets hear. A noise without a monster that
    /// made it is taken for one of people.
    fn hear(&mut self, index: usize, def: &MonsterDefinition, second: u64) {
        let afraid = def.fear_triggers.contains("SOUND");
        let actor = &self.zombies[index];
        let angry = def.traits.temper.anger.contains("SOUND");
        let end = second * SECOND;
        if !actor.flagged(def, "HEARS") || actor.deafened(end) || !(afraid || angry) {
            return;
        }
        let at = actor.position;
        let floor = self.hearing_floor(at, actor.flagged(def, "GOODHEARING"));
        let every = afraid && def.fear_triggers.contains("PLAYER_CLOSE");
        // BN's monsters that the noise draws and does not frighten off: they
        // also pass over the noise of neutral factions.
        let drawn = angry && !every && !actor.is_pet();
        // The weather muffled the noise when it was made. BN raises only the
        // noise around the listener, which is part of the floor.
        let muffled = self.weather().map_or(0, |w| w.sound_attenuation);
        let catalog = self.map.catalog();
        let own = &def.default_faction;
        let mut single = Vec::new();
        let mut loudest = None;
        for noise in self.heard_between(at, end.saturating_sub(SECOND), end) {
            let volume = noise.volume.saturating_add(muffled);
            if volume < floor {
                continue;
            }
            let maker = noise.maker.as_deref();
            let source = maker.unwrap_or(PLAYER);
            // The own and friendly factions are not heard unless it is loud.
            let relation = catalog.faction_relation(own, source);
            if noise.emitted.saturating_add(muffled) < 90
                && (source == own
                    || relation == FactionRelation::Friendly
                    || drawn && relation == FactionRelation::Neutral)
            {
                continue;
            }
            let amount = i32::from(volume) / 10;
            let hostile = maker.is_none()
                || matches!(
                    catalog.faction_relation(source, own),
                    FactionRelation::ByMood | FactionRelation::Hate
                );
            if every && hostile {
                single.push(amount);
            } else {
                loudest = loudest.max(Some(amount));
            }
        }
        for amount in single.into_iter().chain(loudest) {
            self.zombies[index].provoke(def, "SOUND", amount, &Culprit::Nobody);
        }
    }

    /// The part of `monster::compute_plan` that moves the mood: people, then
    /// monsters of hostile factions, then the own faction.
    #[cfg(test)]
    fn regard(&mut self, index: usize, def: &MonsterDefinition, rolls: &mut crate::random::Random) {
        let mut opt = Some(*rolls);
        self.regard_lazy(index, def, 0, 0, &mut opt);
        if let Some(next) = opt {
            *rolls = next;
        }
    }

    fn regard_lazy(
        &mut self,
        index: usize,
        def: &MonsterDefinition,
        slot: usize,
        second: u64,
        rolls: &mut Option<crate::random::Random>,
    ) {
        const PLANNED: [&str; 4] = [
            "PLAYER_CLOSE",
            "MATING_SEASON",
            "PLAYER_NEAR_BABY",
            "PLAYER_WEAK",
        ];
        let grouped = self.zombies[index].flagged(def, "GROUP_MORALE");
        // Spare the sight of a species that the plan cannot move.
        if !grouped
            && !PLANNED
                .iter()
                .any(|&t| def.traits.temper.anger.contains(t) || def.fear_triggers.contains(t))
        {
            return;
        }
        let now = self.elapsed_moves;
        let actor = &self.zombies[index];
        let at = actor.position;
        let start = actor.temperament(def);
        let group = grouped && start.morale < def.morale;
        let sight = def.vision_day.max(actor.stats.vision_night);
        let mut new = start;
        // The grudges of a remembering monster, by faction.
        let mut remembered: Vec<(&str, i32)> = Vec::new();
        let memory = actor.flagged(def, "FACTION_MEMORY");
        let anger_at = |trigger: &str| def.traits.temper.anger.contains(trigger);
        let mating = anger_at("MATING_SEASON")
            && self.senses.as_ref().is_some_and(|s| {
                let season = season_name(s.calendar.at(now).season);
                def.traits.young.seasons.contains(season)
            });
        let near_fear = def.fear_triggers.contains("PLAYER_CLOSE");
        let draw = |anger: i32, rolls: &mut Option<crate::random::Random>| {
            anger > 0
                && (rolls
                    .get_or_insert_with(|| self.mood_rolls(slot, second, b"mood"))
                    .below(100) as i32)
                    < anger
        };
        let mut raise = |new: &mut Temperament, faction, amount: i32| {
            if memory {
                remembered.push((faction, amount));
            } else {
                new.anger = new.anger.saturating_add(amount);
            }
        };
        // A monster that rates its targets divides each distance by the
        // target's power. Without that the rating is the distance.
        let smart = actor.flagged(def, "PRIORITIZE_TARGETS");
        // The rating of the current target, as BN's `dist`.
        let mut best = if smart { 8.6 } else { f32::from(sight) };
        // BN cuts the circular distance to the survivor to whole squares and
        // rounds the other ones.
        let apart = survivor_gap(self.distance, at, self.player);
        let seen = self.hp > 0
            && (apart < sight || smart && apart == sight)
            && self.sees_survivor(actor, now);
        let survivor_power = (smart).then(|| self.survivor_threat());
        let mut target = None;
        let mut fleeing = false;
        if seen {
            best = rules::rating(apart, survivor_power);
            target = Some(Target::Survivor);
            let gap = self.distance_to(at, self.player);
            fleeing = actor.flees_from(start, self.player, gap);
            if best <= 5.0 {
                if anger_at("PLAYER_CLOSE") {
                    raise(&mut new, PLAYER, 5);
                    new.aggro |= draw(new.anger, rolls);
                }
                if near_fear {
                    new.morale = new.morale.saturating_sub(5);
                }
                if mating {
                    raise(&mut new, PLAYER, 3);
                    new.aggro |= draw(new.anger, rolls);
                }
            }
            if let (true, Some(baby)) = (anger_at("PLAYER_NEAR_BABY"), &def.traits.young.baby) {
                let cubs: Vec<usize> = (0..self.zombies.len())
                    .filter(|&i| i != index && self.zombies[i].kind.id() == baby)
                    .collect();
                // BN writes this loop twice over one running distance.
                for &cub in cubs.iter().chain(&cubs) {
                    let cub = &self.zombies[cub];
                    let gap = survivor_gap(self.distance, cub.position, self.player);
                    let rating = rules::rating(gap, survivor_power);
                    best = if (smart || rating < best) && self.sees_survivor(cub, now) {
                        rating
                    } else {
                        f32::MAX
                    };
                    if best <= 3.0 {
                        raise(&mut new, PLAYER, 8);
                        new.morale = new.morale.saturating_add(4);
                        new.aggro = true;
                    }
                }
            }
        }
        if def.player_relation != FactionRelation::Friendly
            && def.player_relation != FactionRelation::Neutral
        {
            let zone = self.active_zone();
            for npc in self.npcs().filter(|n| n.alive() && n.zone == zone) {
                let d = self.distance_to(at, npc.position);
                if d > sight {
                    continue;
                }
                let power = smart.then(|| self.resident_power(npc.id));
                let rating = rules::rating(d, power);
                let rating = if (smart || rating < best)
                    && self.sees_actor_at(actor, npc.position, 100, now)
                {
                    rating
                } else {
                    f32::MAX
                };
                let closer = rating < best;
                let flees = actor.flees_from(start, npc.position, d);
                // BN takes a hated person also when farther or out of sight.
                if def.player_relation == FactionRelation::Hate
                    || closer
                        && (fleeing || actor.attitude(npc.position) == MonsterAttitude::Attack)
                    || !fleeing && flees
                {
                    best = rating;
                    target = Some(Target::Resident(npc.id));
                }
                fleeing |= flees;
                if rating > 5.0 {
                    continue;
                }
                if anger_at("PLAYER_CLOSE") {
                    raise(&mut new, PLAYER, 5);
                }
                if near_fear {
                    new.morale = new.morale.saturating_sub(5);
                }
                if mating {
                    raise(&mut new, PLAYER, 3);
                    new.aggro |= draw(new.anger, rolls);
                }
            }
        }
        // `process_sight`: each hostile monster that is rated nearer than the
        // target so far becomes the target, and one rated within 5 counts.
        let weak = anger_at("PLAYER_WEAK");
        let ridden = self.ridden_slot();
        for (i, other) in self.zombies.iter().enumerate() {
            let Some(kind) = self.kind_definition(i).filter(|_| i != index) else {
                continue;
            };
            // BN files a pet and a ridden animal with the faction of the player.
            let theirs = ridden == Some(other.spawn_index) || other.on_survivors_side();
            let side = if theirs {
                PLAYER
            } else {
                &kind.default_faction
            };
            if !matches!(
                self.map
                    .catalog()
                    .faction_relation(&def.default_faction, side),
                FactionRelation::ByMood | FactionRelation::Hate
            ) {
                continue;
            }
            let d = self.distance_to(at, other.position);
            if d > sight {
                continue;
            }
            let rating = rules::rating(d, smart.then(|| self.power_towards(i, kind, index)));
            // A farther one matters only as a target.
            if !(smart || rating < best)
                || rating > 5.0 && !weak && !grouped
                || !self.sees_actor_at(actor, other.position, 100, now)
            {
                continue;
            }
            if rating < best {
                best = rating;
                target = Some(Target::Monster(i));
            }
            if rating <= 5.0 {
                if anger_at("PLAYER_CLOSE") {
                    raise(&mut new, side, 5);
                }
                if near_fear {
                    new.morale = new.morale.saturating_sub(5);
                }
            }
        }
        if group {
            for (i, other) in self.zombies.iter().enumerate() {
                // A pet or ridden animal is not of the faction that it was born to.
                let Some(kind) = self.kind_definition(i).filter(|d| {
                    i != index
                        && d.default_faction == def.default_faction
                        && ridden != Some(other.spawn_index)
                        && !other.on_survivors_side()
                }) else {
                    continue;
                };
                let d = self.distance_to(at, other.position);
                let power = smart.then(|| self.power_towards(i, kind, index));
                let rating = rules::rating(d, power);
                if d <= sight
                    && rating <= 10.0
                    && (smart || rating < best)
                    && self.sees_actor_at(actor, other.position, 100, now)
                {
                    new.morale = new.morale.saturating_add(10 - rating as i32);
                }
            }
        }
        if let Some(target) = target.filter(|_| weak) {
            let friend = def.player_relation == FactionRelation::Friendly;
            let (percent, faction) = match target {
                Target::Survivor => ((!friend).then(|| self.survivor_health_percent()), PLAYER),
                Target::Resident(id) => {
                    ((!friend).then(|| self.resident_health_percent(id)), PLAYER)
                }
                Target::Monster(i) => {
                    let other = &self.zombies[i];
                    let percent = u32::from(other.hp) * 100 / u32::from(other.max_hp().max(1));
                    let friend = self.attitude_to_monster(actor, other) == Stance::Friendly;
                    let faction = if ridden == Some(other.spawn_index) || other.on_survivors_side()
                    {
                        PLAYER
                    } else {
                        self.kind_definition(i)
                            .map_or("", |d| d.default_faction.as_str())
                    };
                    ((!friend).then_some(percent), faction)
                }
            };
            if let Some(amount) = percent.and_then(rules::weak_amount) {
                raise(&mut new, faction, amount);
                if new.anger <= 40 {
                    new.aggro |= draw(new.anger, rolls);
                }
            }
        }
        let actor = &mut self.zombies[index];
        if new != start {
            actor.keep_temperament(def, new);
        }
        for (faction, amount) in remembered {
            actor.resent(def, faction, amount);
        }
    }

    pub(super) fn kind_of_batch(&self, id: u64) -> Option<crate::Item> {
        self.items
            .batch(id)
            .filter(|&(first, _)| first == id)
            .map(|(_, batch)| batch.kind)
    }

    /// BN's `power_rating` of a monster, as the one at `asker` rates it.
    fn power_towards(&self, index: usize, kind: &MonsterDefinition, asker: usize) -> i8 {
        let (other, actor) = (&self.zombies[index], &self.zombies[asker]);
        monster_power(
            kind.combat.size_penalty,
            other.flagged(kind, "ELECTRONIC"),
            self.attitude_to_monster(other, actor) == Stance::Hostile,
        )
    }

    fn resident_power(&self, id: u32) -> i8 {
        let gear = self
            .npcs()
            .find(|n| n.id == id)
            .and_then(|n| n.gear.as_ref());
        let held = gear
            .and_then(|g| g.weapon)
            .and_then(|id| self.kind_of_batch(id))
            .and_then(|item| self.item_definition(item))
            .map(Held::of);
        let powered = gear.map_or(&[][..], |g| &g.worn).iter().any(|&id| {
            self.kind_of_batch(id)
                .and_then(|item| self.item_definition(item))
                .is_some_and(|d| d.flags.contains("POWERARMOR_EXO"))
        });
        survivor_power(held, false, powered)
    }

    fn survivor_health_percent(&self) -> u32 {
        match self.injuries() {
            Some(injuries) => rules::hp_percentage(
                injuries
                    .parts()
                    .map(|(part, health)| (part, health.hp, health.max_hp)),
            ),
            None => u32::from(self.hp) * 100 / u32::from(super::PLAYER_MAX_HP),
        }
    }

    fn resident_health_percent(&self, id: u32) -> u32 {
        let Some(npc) = self.npcs().find(|n| n.id == id) else {
            return 100;
        };
        match npc.profile().and_then(|p| p.parts.as_ref()) {
            Some(parts) => rules::hp_percentage(parts.iter().map(|(part, p)| (part, p.hp, p.max))),
            None => u32::from(npc.hp) * 100 / u32::from(npc.max_hp().max(1)),
        }
    }

    /// `monster::process_triggers`.
    #[cfg(test)]
    fn upkeep(&mut self, index: usize, def: &MonsterDefinition, rolls: &mut crate::random::Random) {
        let mut opt = Some(*rolls);
        self.upkeep_lazy(index, def, 0, 0, &mut opt);
        if let Some(next) = opt {
            *rolls = next;
        }
    }

    fn upkeep_lazy(
        &mut self,
        index: usize,
        def: &MonsterDefinition,
        slot: usize,
        second: u64,
        rolls: &mut Option<crate::random::Random>,
    ) {
        let has = |trigger: &str| {
            def.traits.temper.anger.contains(trigger)
                || def.traits.temper.placate.contains(trigger)
                || def.fear_triggers.contains(trigger)
        };
        if has("STALK") {
            let anger = self.zombies[index].temperament(def).anger;
            let amount = i32::from(
                anger > 0
                    && rolls
                        .get_or_insert_with(|| self.mood_rolls(slot, second, b"mood"))
                        .below(5)
                        == 0,
            );
            if amount > 0 {
                self.zombies[index].provoke(def, "STALK", amount, &Culprit::Nobody);
            }
        }
        if has("FIRE") {
            let at = self.zombies[index].position;
            let amount: i32 = super::senses::square(&self.map, at, 3)
                .map(|p| 5 * i32::from(self.field_at(p, FieldKind::Fire)))
                .sum();
            if amount > 0 {
                self.zombies[index].provoke(def, "FIRE", amount, &Culprit::Nobody);
            }
        }
        let needs_roll = {
            let actor = &self.zombies[index];
            let old = actor.temperament(def);
            old.morale != def.morale
                || (!actor.flagged(def, "FACTION_MEMORY") && old.anger != def.aggression)
                || (old.anger == def.aggression && old.aggro && !def.aggro_character)
        };
        if needs_roll && rolls.is_none() {
            *rolls = Some(self.mood_rolls(slot, second, b"mood"));
        }
        let actor = &mut self.zombies[index];
        let old = actor.temperament(def);
        let mut new = old;
        if new.morale != def.morale && rolls.as_mut().expect("rolls").below(10) == 0 {
            new.morale = rules::step_towards(new.morale, def.morale);
        }
        if !actor.flagged(def, "FACTION_MEMORY")
            && new.anger != def.aggression
            && rolls.as_mut().expect("rolls").below(10) == 0
        {
            new.anger = rules::step_towards(new.anger, def.aggression);
        }
        if new.anger == def.aggression
            && new.aggro
            && !def.aggro_character
            && !(new.anger > 0 && (rolls.as_mut().expect("rolls").below(100) as i32) < new.anger)
        {
            new.aggro = false;
        }
        new.morale = rules::calm(new.morale);
        new.anger = rules::calm(new.anger);
        if new != old {
            actor.keep_temperament(def, new);
        }
    }

    /// `monster::batch_turns` for the monsters of a map that the survivor
    /// left at `paused_at`. `stayed` are the spawn slots that were alive all
    /// along: BN counts from the monster's own last turn, so one that rose or
    /// was born on the return gets nothing.
    pub(super) fn settle_moods(&mut self, paused_at: u64, stayed: &[usize]) {
        let seconds = self.elapsed_moves.saturating_sub(paused_at) / SECOND;
        if seconds == 0 || !self.mood_enabled() {
            return;
        }
        for index in 0..self.zombies.len() {
            let Some(def) = self.kind_definition(index) else {
                continue;
            };
            let slot = self.zombies[index].spawn_index;
            if !stayed.contains(&slot) {
                continue;
            }
            let mut rolls = self.mood_rolls(slot, self.elapsed_moves / SECOND, b"away");
            let actor = &mut self.zombies[index];
            let mut left = seconds;
            let mut now = actor.temperament(def);
            if !actor.flagged(def, "FACTION_MEMORY") && now.anger != def.aggression {
                (now.anger, left) = rules::cool_down(now.anger, def.aggression, seconds);
                if now.aggro
                    && !def.aggro_character
                    && !(now.anger > 0 && (rolls.below(100) as i32) < now.anger)
                {
                    now.aggro = false;
                }
                actor.keep_temperament(def, now);
            }
            let material = &def.traits.matter;
            let (mut gain, span) = rules::away_rate(
                def.traits.healing.per_second,
                actor.flagged(def, "REVIVES"),
                material.flesh || material.veggy,
            );
            if actor.well_fed_until() > paused_at {
                gain *= 2;
            }
            let total = u128::from(gain) * u128::from(left);
            let span = u128::from(span);
            let mut healed = total / span;
            if total % span != 0 && u128::from(rolls.below(span as u64)) < total % span {
                healed += 1;
            }
            let healed = u16::try_from(healed).unwrap_or(u16::MAX);
            actor.hp += healed.min(actor.max_hp().saturating_sub(actor.hp));
        }
    }
}
