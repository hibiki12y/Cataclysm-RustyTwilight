//! Contact effects use the global campaign clock. Changing maps never freezes
//! a wound or transfers a grapple to a different monster.
use super::{distance, MonsterDefinition, Point, SpecialAttack, World, SECOND};
use crate::world::{gates, WorldNews};
use crate::{
    catalog::{Affliction, AttackProfile},
    AttackReport, BodyPart, Catalog, Combatant, DamageType, Direction,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatCondition {
    Downed,
    Dazed,
    Poisoned,
    BadlyPoisoned,
    Weakened,
    Unsteady,
    Blinded,
    Sapped,
    Glowing,
}
use CombatCondition::*;
mod gas;

/// The strength of glowing goo as a light source.
pub(in crate::world) const GOO_GLOW: u16 = 5;

impl Affliction {
    fn condition(self) -> Option<CombatCondition> {
        match self {
            Self::Bleed => None,
            Self::Down => Some(Downed),
            Self::Poison => Some(Poisoned),
            Self::Weaken => Some(Weakened),
            Self::Unsteady => Some(Unsteady),
        }
    }
}

impl CombatCondition {
    /// BN `bio_spasm` knocks its owner down for ten turns.
    pub(in crate::world) fn spasm_seconds(self) -> u16 {
        if self == Downed {
            10
        } else {
            0
        }
    }

    /// The bile of a dying boomer lasts longer than its spray.
    pub(in crate::world) fn burst_seconds(self) -> u16 {
        match self {
            Blinded => 25,
            Glowing => 240,
            _ => 0,
        }
    }

    /// The longest effect that a contact attack or a blow can give.
    pub(in crate::world) fn contact_seconds(self, data: &Catalog) -> u16 {
        let id = match self {
            Downed => "downed",
            Dazed => "stunned",
            Unsteady => "bouldering",
            Poisoned => "poison",
            BadlyPoisoned => "badpoison",
            Weakened => "venom_weaken",
            _ => return 0,
        };
        let defs = data.monster_definitions();
        defs.flat_map(|d| {
            let contacts = d.tactics.contacts.values().flat_map(|a| &a.effects);
            contacts.chain(&d.blows.effects)
        })
        .filter(|e| e.id == id && e.chance > 0)
        .map(|e| u16::try_from(e.seconds).unwrap_or(u16::MAX))
        .max()
        .unwrap_or(0)
    }

    pub(in crate::world) fn max_seconds(self, data: &Catalog, mount_fear: bool) -> u16 {
        if matches!(self, BadlyPoisoned | Sapped) {
            return 1800;
        }
        let kind = self;
        let mut max = 0;
        if mount_fear && self == Downed {
            max = crate::world::mounts::FALL_DOWN_SECONDS;
        }
        for (attack, profile) in data.monster_definitions().flat_map(|d| &d.tactics.profiles) {
            let builtin = match (attack, kind) {
                (SpecialAttack::Boomer, Blinded) => 12,
                (SpecialAttack::ShriekStun, Dazed) => 120,
                (SpecialAttack::Lunge, Downed) => 3,
                _ => 0,
            };
            max = max.max(builtin);
            for &(effect, seconds, chance) in &profile.effects {
                if chance > 0 && effect.condition() == Some(kind) {
                    max = max.max(seconds);
                }
            }
        }
        max
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CombatEffects {
    pub(super) rules: u64,
    conditions: BTreeMap<CombatCondition, u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    inhaled_poison: bool,
}
impl CombatEffects {
    pub(super) fn validate(&self, world: &World<'_>) -> Result<()> {
        let now = world.elapsed_moves;
        let data = world.map.catalog();
        let water = world.water_sources_enabled();
        let fungus = world.fungal_infections_enabled();
        let bursts = world.in_wave(1);
        let spasms = world.in_wave(gates::SM_BIONIC_SURVIVAL);
        ensure!(
            !self.inhaled_poison || (fungus && self.conditions.contains_key(&Poisoned)),
            "invalid gas exposure"
        );
        for (&kind, &until) in &self.conditions {
            ensure!(
                kind != Sapped || world.native_companion_actions_enabled(),
                "sap requires native projectile rules"
            );
            ensure!(
                kind != Glowing || bursts,
                "glowing goo requires bile bursts"
            );
            let inhaled = kind == Poisoned && self.inhaled_poison
                || kind == BadlyPoisoned
                    && !world.in_wave(super::super::gates::COMBAT_DISABLING_AMMO);
            let limit = if inhaled {
                data.gas_duration(kind)
            } else {
                u64::from(
                    kind.max_seconds(data, world.native_mount_fear_enabled())
                        .max(if water && kind == Poisoned { 4 * 60 } else { 0 })
                        .max(if bursts { kind.burst_seconds() } else { 0 })
                        .max(if world.contacts_enabled() {
                            kind.contact_seconds(data)
                        } else {
                            0
                        })
                        // A thrown survivor lies for up to 1 + 3 seconds.
                        .max(
                            if kind == Downed
                                && world.in_wave(super::super::gates::COMBAT_KNOCKBACK)
                            {
                                4
                            } else {
                                0
                            },
                        )
                        .max(
                            if world.in_wave(super::super::gates::COMBAT_DISABLING_AMMO) {
                                match kind {
                                    // `TANGLE` downs for 1s and stuns 3..=8s; `LARGE_BEANBAG` stuns up to 16s;
                                    // `POISON` lasts 300s without ailments; `BLINDS_EYES` lasts up to 10s.
                                    Dazed => 16,
                                    Downed => 1,
                                    Poisoned | BadlyPoisoned => 300,
                                    Blinded => 10,
                                    _ => 0,
                                }
                            } else {
                                0
                            },
                        )
                        .max(if spasms { kind.spasm_seconds() } else { 0 }),
                ) * SECOND
            };
            ensure!(
                (!inhaled || (fungus && now >= SECOND)) && until > now && until - now <= limit,
                "invalid combat condition clock"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    /// Enable named attacks after advanced tactics, before the first action.
    pub fn enable_combat_effects(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.zones.parked.is_empty()
                && self.advanced_tactics_enabled()
                && !self.combat_effects_enabled(),
            "combat effects require new advanced world"
        );
        let rules = self.map.catalog().combat_effects_hash()?;
        if self.in_wave(crate::world::gates::COMBAT_CONTACT_ATTACKS) {
            let contacts = self.map.catalog().contact_hash()?;
            self.tactics.as_mut().expect("advanced").contact_rules = Some(contacts);
        }
        self.tactics.as_mut().expect("advanced").effects = Some(CombatEffects {
            rules,
            conditions: BTreeMap::new(),
            inhaled_poison: false,
        });
        Ok(())
    }
    pub(in crate::world) fn import_combat_conditions(
        &mut self,
        conditions: &BTreeMap<CombatCondition, u16>,
        mount_fear: bool,
    ) -> Result<()> {
        let bursts = self.in_wave(1);
        let spasms = self.in_wave(gates::SM_BIONIC_SURVIVAL);
        ensure!(
            self.elapsed_moves == 0
                && self
                    .combat_effects()
                    .is_some_and(|e| e.conditions.is_empty())
                && conditions.iter().all(|(kind, n)| *n > 0
                    && *n
                        <= kind
                            .max_seconds(self.map.catalog(), mount_fear)
                            .max(if bursts { kind.burst_seconds() } else { 0 })
                            .max(if spasms { kind.spasm_seconds() } else { 0 })),
            "invalid imported BN combat conditions"
        );
        for (&kind, &seconds) in conditions {
            self.inflict(kind, 0, seconds);
        }
        Ok(())
    }

    fn combat_effects(&self) -> Option<&CombatEffects> {
        self.tactics.as_ref()?.effects.as_ref()
    }
    pub fn combat_effects_enabled(&self) -> bool {
        self.combat_effects().is_some()
    }
    /// Remaining time in moves (100 moves per second).
    pub fn combat_conditions(&self) -> BTreeMap<CombatCondition, u64> {
        self.combat_effects()
            .into_iter()
            .flat_map(|e| &e.conditions)
            .filter_map(|(&k, &v)| {
                v.checked_sub(self.elapsed_moves)
                    .filter(|n| *n != 0)
                    .map(|n| (k, n))
            })
            .collect()
    }
    fn afflicted(&self, kind: CombatCondition, now: u64) -> bool {
        self.combat_effects()
            .and_then(|e| e.conditions.get(&kind))
            .is_some_and(|&v| v > now)
    }
    pub(in crate::world) fn downed_at(&self, now: u64) -> bool {
        self.afflicted(Downed, now)
    }
    pub(in crate::world) fn remove_downed(&mut self) {
        if let Some(effects) = self.tactics.as_mut().and_then(|t| t.effects.as_mut()) {
            effects.conditions.remove(&Downed);
        }
        self.mobility.as_mut().expect("mobile survivor").posture = crate::Posture::Standing;
    }
    pub(in crate::world) fn coated_in_sap(&self) -> bool {
        self.afflicted(Sapped, self.elapsed_moves)
    }
    pub(in crate::world) fn bile_blinded(&self) -> bool {
        self.afflicted(Blinded, self.elapsed_moves)
    }
    /// Take bile or goo off the body. Return whether there was any.
    pub(in crate::world) fn wash_off(&mut self, coat: CombatCondition) -> bool {
        let active = self.afflicted(coat, self.elapsed_moves);
        if let Some(effects) = self.tactics.as_mut().and_then(|t| t.effects.as_mut()) {
            effects.conditions.remove(&coat);
        }
        active
    }
    /// Goo on the skin lights the survivor's own square and little more.
    pub(in crate::world) fn goo_light(&self) -> u16 {
        if self.afflicted(Glowing, self.elapsed_moves) {
            GOO_GLOW
        } else {
            0
        }
    }
    pub(in crate::world) fn combat_speed_penalty(&self) -> u32 {
        [
            (Downed, 50),
            (Dazed, 10),
            (
                Poisoned,
                if self.combat_effects().is_some_and(|e| e.inhaled_poison) {
                    0
                } else {
                    10
                },
            ),
            (Weakened, 15),
            (Unsteady, 25),
            (Sapped, 25),
        ]
        .into_iter()
        .filter_map(|(kind, n)| self.afflicted(kind, self.elapsed_moves).then_some(n))
        .sum()
    }
    /// What an old condition of the same effect already takes from hit and dodge.
    pub(in crate::world) fn old_penalty(&self, id: &str, now: u64) -> f32 {
        let inhaled = self.combat_effects().is_some_and(|e| e.inhaled_poison);
        let (kind, points) = match id {
            "poison" => (Poisoned, if inhaled { 1. } else { 0. }),
            "badpoison" => (BadlyPoisoned, 2.),
            "dazed" => (Dazed, 2.),
            _ => return 0.,
        };
        if self.afflicted(kind, now) {
            points
        } else {
            0.
        }
    }
    pub(in crate::world) fn combat_accuracy_penalty(&self, now: u64) -> f32 {
        [
            (Downed, 4.),
            (Dazed, 2.),
            (
                Poisoned,
                if self.combat_effects().is_some_and(|e| e.inhaled_poison) {
                    1.
                } else {
                    0.
                },
            ),
            (BadlyPoisoned, 2.),
            (Weakened, 1.),
            (Unsteady, 2.),
            (Blinded, 4.),
        ]
        .into_iter()
        .filter_map(|(kind, n)| self.afflicted(kind, now).then_some(n))
        .sum()
    }
    pub(in crate::world) fn until_condition_tick(&self, moves: u32) -> u32 {
        let Some(effects) = self.combat_effects() else {
            return moves;
        };
        let mut result = u64::from(moves);
        for (&kind, &end) in &effects.conditions {
            if end > self.elapsed_moves {
                result = result.min(end - self.elapsed_moves);
                if kind == BadlyPoisoned || (kind == Poisoned && effects.inhaled_poison) {
                    result = result.min(SECOND - self.elapsed_moves % SECOND);
                } else if kind == Poisoned {
                    result = result.min(5 * SECOND - self.elapsed_moves % (5 * SECOND));
                }
            }
        }
        result as u32
    }
    pub(in crate::world) fn advance_poison(&mut self, moves: u32, now: u64) {
        if self.hp == 0 {
            return;
        }
        let Some(&until) = self
            .combat_effects()
            .filter(|e| !e.inhaled_poison)
            .and_then(|e| e.conditions.get(&Poisoned))
        else {
            return;
        };
        let ticks =
            (now.min(until) / (5 * SECOND)).saturating_sub((now - u64::from(moves)) / (5 * SECOND));
        if ticks > 0 {
            self.receive_units(
                BodyPart::Torso,
                [(DamageType::Biological, ticks as u16)],
                false,
            );
        }
    }
    pub(in crate::world) fn retire_combat_conditions(&mut self) {
        // Swimming washes the goo off.
        let washed = self.swimming();
        let down = (self.combat_effects()).is_some_and(|e| e.conditions.contains_key(&Downed));
        // A load that is still too much renews the fall in each second.
        let pinned = down && self.pinned_by_load();
        let Some(effects) = self.tactics.as_mut().and_then(|t| t.effects.as_mut()) else {
            return;
        };
        let sight = |effects: &CombatEffects| {
            [Blinded, Glowing].map(|kind| effects.conditions.contains_key(&kind))
        };
        let before = sight(effects);
        let standing_up = effects
            .conditions
            .get(&Downed)
            .is_some_and(|&end| end <= self.elapsed_moves && !pinned);
        effects.conditions.retain(|kind, v| {
            *v > self.elapsed_moves && !(washed && *kind == Glowing) || pinned && *kind == Downed
        });
        effects.inhaled_poison &= effects.conditions.contains_key(&Poisoned);
        if sight(effects) != before {
            self.invalidate_visibility();
        }
        if standing_up && self.native_mount_fear_enabled() {
            self.mobility.as_mut().expect("mobile survivor").posture = crate::Posture::Standing;
        }
    }
    pub(in crate::world) fn clear_spell_poison(&mut self) {
        self.clear_native_poison();
        if let Some(effects) = self.tactics.as_mut().and_then(|t| t.effects.as_mut()) {
            effects.conditions.remove(&Poisoned);
            effects.conditions.remove(&Weakened);
            effects.conditions.remove(&BadlyPoisoned);
            effects.inhaled_poison = false;
        }
        if let Some(needs) = &mut self.needs {
            needs.sickness_seconds = 0;
        }
    }
    /// The poisons that BN's blood filter removes. Weakness and food
    /// poisoning stay.
    pub(in crate::world) fn clear_filtered_poison(&mut self) {
        if let Some(effects) = self.tactics.as_mut().and_then(|t| t.effects.as_mut()) {
            effects.conditions.remove(&Poisoned);
            effects.conditions.remove(&BadlyPoisoned);
            effects.inhaled_poison = false;
        }
    }
    pub(in crate::world) fn inflict_if_active(
        &mut self,
        kind: CombatCondition,
        now: u64,
        seconds: u16,
    ) {
        if self
            .tactics
            .as_ref()
            .and_then(|t| t.effects.as_ref())
            .is_some()
        {
            self.inflict(kind, now, seconds);
        }
    }

    pub(in crate::world) fn inflict(&mut self, kind: CombatCondition, now: u64, seconds: u16) {
        self.inflict_from(now, kind, now, seconds);
    }

    /// The same for a cause that began `from` this time, within an action that
    /// ends `now`. BN `Creature::add_effect` tells only of a new fall.
    pub(in crate::world) fn inflict_from(
        &mut self,
        from: u64,
        kind: CombatCondition,
        now: u64,
        seconds: u16,
    ) {
        self.apply_condition(from, kind, now, seconds, false, true);
    }

    /// Whether combat condition effects (`Downed`, etc.) are active on the world.
    pub(in crate::world) fn has_combat_effects(&self) -> bool {
        self.tactics
            .as_ref()
            .and_then(|t| t.effects.as_ref())
            .is_some()
    }

    /// Inflict `Downed` ignoring throw immunity without emitting a second
    /// `WorldNews::Downed` (BN `add_effect(effect_downed, 2_turns, ..., true)`).
    pub(in crate::world) fn force_downed_silent(&mut self, now: u64, seconds: u16) {
        self.apply_condition(now, Downed, now, seconds, true, false);
    }

    fn apply_condition(
        &mut self,
        from: u64,
        kind: CombatCondition,
        now: u64,
        seconds: u16,
        force: bool,
        announce: bool,
    ) {
        if matches!(kind, Poisoned | BadlyPoisoned | Weakened)
            && self.has_spell_effect("adventure_cure")
        {
            return;
        }
        if !force && kind == Downed && self.martial_bonuses(self.weapon(), now).throw_immune {
            return;
        }
        if announce && kind == Downed && !self.downed_at(from) {
            self.tell_news(WorldNews::Downed);
        }
        let state = self
            .tactics
            .as_mut()
            .and_then(|t| t.effects.as_mut())
            .expect("combat effects");
        let until = state.conditions.entry(kind).or_default();
        let duration = u64::from(seconds) * SECOND;
        *until = if kind == Sapped {
            (*until)
                .max(now)
                .saturating_add(duration)
                .min(now.saturating_add(1800 * SECOND))
        } else {
            (*until).max(now.saturating_add(duration))
        };
        if matches!(kind, Downed | Blinded) {
            self.running = false;
            self.reset_aim();
        }
        if kind == Downed && self.native_mount_fear_enabled() && !self.is_riding() {
            self.mobility.as_mut().expect("mobile survivor").posture = crate::Posture::Prone;
        }
        if matches!(kind, Blinded | Glowing) {
            self.invalidate_visibility();
        }
    }
    pub(in crate::world) fn contact_effects(
        &mut self,
        kind: SpecialAttack,
        profile: &AttackProfile,
        part: BodyPart,
        now: u64,
    ) {
        for &(effect, seconds, chance) in &profile.effects {
            if chance < 100 && self.combat_state().rolls.below(100) >= u64::from(chance) {
                continue;
            }
            if let Some(condition) = effect.condition() {
                self.inflict(condition, now, seconds);
            } else {
                self.contact_bleed(part, seconds);
            }
        }
        if kind == SpecialAttack::Lunge && self.combat_state().rolls.below(6) == 0 {
            self.inflict(Downed, now, 3);
        }
    }

    fn clear_attack_square(&self, p: Point) -> bool {
        self.map.standing_cost(p).is_some()
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && !self.zombies.iter().any(|m| m.position == p)
    }
    fn landing(&self, p: Point, def: &MonsterDefinition) -> bool {
        p != self.player
            && self.clear_attack_square(p)
            && self
                .map
                .at(p)
                .is_some_and(|cell| def.allows_water_depth(cell))
    }
    fn leap_target(
        &self,
        from: Point,
        def: &MonsterDefinition,
        profile: &AttackProfile,
    ) -> Option<Point> {
        let [min, max] = profile.range;
        let initial = distance(from, self.player);
        super::super::senses::square(&self.map, from, max)
            .filter(|&p| {
                distance(from, p) >= min
                    && distance(p, self.player) < initial
                    && self.landing(p, def)
                    && self.sees(from, p)
                    && from.line_to(p).all(|q| self.landing(q, def))
            })
            .min_by_key(|&p| {
                (
                    distance(p, self.player),
                    p.x.abs_diff(self.player.x)
                        .saturating_add(p.y.abs_diff(self.player.y)),
                )
            })
    }
    pub(super) fn can_use_profile(
        &self,
        index: usize,
        kind: SpecialAttack,
        range: u16,
        now: u64,
        def: &MonsterDefinition,
        profile: &AttackProfile,
    ) -> bool {
        use SpecialAttack::*;
        let actor = &self.zombies[index];
        if !(profile.consider[0]..=profile.consider[1]).contains(&range)
            || (kind != Leap && !(profile.range[0]..=profile.range[1]).contains(&range))
            || (profile.requires_grab && (range != 1 || !self.grip_met(index, now)))
            || self.boarded_vehicle().is_some()
            || !self.sees_survivor(actor, now)
            || (!self.traces_monster_projectile(kind)
                && !actor
                    .position
                    .line_to(self.player)
                    .all(|p| self.clear_attack_square(p)))
        {
            return false;
        }
        match kind {
            Leap => range > 1 && self.leap_target(actor.position, def, profile).is_some(),
            Tazer => !actor.disarmed(),
            RangedPull => actor.timers.holding_until <= now,
            ShriekStun => self.shrieking(index, now),
            _ => true,
        }
    }
    /// BN `effect_shrieking`: the minute that follows a shriek alert.
    pub(super) fn shrieking(&self, index: usize, now: u64) -> bool {
        let actor = &self.zombies[index];
        let def = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind));
        let Some(cooldown) = def
            .and_then(|d| d.tactics.advanced.get(&SpecialAttack::ShriekAlert))
            .map(|a| a.cooldown)
        else {
            return false;
        };
        actor
            .special_ready_at(SpecialAttack::ShriekAlert)
            .is_some_and(|t| {
                let began = t.saturating_sub(u64::from(cooldown) * SECOND);
                t > now && now.saturating_sub(began) < 60 * SECOND
            })
    }

    /// BN's `requires_grab`: the survivor is held by anybody, or this monster
    /// has a grip. Older campaigns ask for its own grip alone.
    pub(super) fn grip_met(&self, index: usize, now: u64) -> bool {
        self.zombies[index].timers.holding_until > now
            || self.contacts_enabled() && self.held_at(now)
    }
    pub(super) fn use_profile(
        &mut self,
        index: usize,
        kind: SpecialAttack,
        now: u64,
        def: &MonsterDefinition,
        profile: &AttackProfile,
    ) {
        use SpecialAttack::*;
        let from = self.zombies[index].position;
        let range = distance(from, self.player);
        match kind {
            Leap => {
                let dest = self.leap_target(from, def, profile).expect("eligible leap");
                self.zombies[index].position = dest;
                self.zombies[index].timers.release_grip();
                self.enter_monster_web(index);
                return;
            }
            Lunge if range > 1 => {
                // Reuse ordinary movement for the burst, including occupancy,
                // terrain and diagonal costs. Credit is stored in hundredths.
                let actor = &mut self.zombies[index];
                actor.credit = actor
                    .credit
                    .saturating_add((200 + u64::from(profile.timing.cost)) * SECOND);
                return;
            }
            ShriekStun => {
                if !self.shriek_stun_protected()
                    && self
                        .combat_state()
                        .rolls
                        .below(u64::from((range / 2).max(1)))
                        == 0
                {
                    let seconds = 60 + self.combat_state().rolls.below(61) as u16;
                    self.inflict(Dazed, now, seconds);
                }
                return;
            }
            _ => {}
        }
        let slot = self.zombies[index].spawn_index;
        // BN mattack::grab returns at once for a monster that already holds:
        // no roll, no dodge and no lesson. grab_drag then drags.
        let held = self.zombies[index].timers.holding_until > now;
        if kind == GrabDrag && held && self.combat_practice_enabled() {
            let kind = self.zombies[index].kind.id().to_owned();
            let mut report = AttackReport::landed(Combatant::Monster(kind), Combatant::Player);
            report.unseen_attacker = self.attacker_unseen(from);
            self.record_blow(report);
        } else if !self.monster_strike(index, now, Some(kind)) || self.hp == 0 {
            return;
        }
        if kind == Boomer {
            self.inflict(Blinded, now, 12);
            return;
        }
        // A block counter can remove, stun or displace the attacker.
        if !self.zombies.get(index).is_some_and(|m| {
            m.spawn_index == slot && m.position == from && m.disabled_until() <= now
        }) {
            return;
        }
        // BN grab_drag takes hold, then strikes and then drags. A counter to
        // that blow can end the attack.
        let mut index = index;
        // One that already holds does not take hold again, so no blow follows.
        if kind == GrabDrag && !held && self.combat_practice_enabled() {
            self.zombies[index].timers.holding_until = now.saturating_add(2 * SECOND);
            self.running = false;
            self.reset_aim();
            self.blow_after_grab(slot, now);
            let held = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index);
            let Some(found) = held.ok().filter(|&i| {
                let m = &self.zombies[i];
                self.hp > 0 && m.position == from && m.disabled_until() <= now
            }) else {
                return;
            };
            index = found;
        }
        if profile.force > 0 {
            self.knock_player_back(from, profile.force);
        }
        if !matches!(kind, GrabDrag | RangedPull) {
            return;
        }
        let old = self.player;
        if kind == GrabDrag {
            let dest = Direction::ALL
                .into_iter()
                .find(|&d| old.neighbor(d) == Some(from))
                .and_then(|d| from.neighbor(d));
            if let Some(to) = dest.filter(|&p| {
                self.landing(p, def)
                    && self.map.step_cost(from, p, self.distance).is_some()
                    && self.map.step_cost(old, from, self.distance).is_some()
                    && self.vehicle_at(from).is_none()
                    && self
                        .map
                        .at(from)
                        .is_some_and(|cell| !cell.terrain.flags.contains("DEEP_WATER"))
            }) {
                self.zombies[index].position = to;
                self.release_mount();
                self.player = from;
                self.enter_monster_web(index);
                self.enter_player_web();
            }
        } else {
            let power = (u32::from(def.melee_dice) * u32::from(def.melee_dice_sides) / 10)
                .max(u32::from(def.grab_strength()));
            for p in old.line_to(from).take(power as usize) {
                if p == from
                    || !self.clear_attack_square(p)
                    || self.map.step_cost(self.player, p, self.distance).is_none()
                    || self
                        .map
                        .at(p)
                        .is_some_and(|t| t.terrain.flags.contains("DEEP_WATER"))
                {
                    break;
                }
                self.release_mount();
                self.player = p;
                self.enter_player_web();
            }
        }
        if old != self.player {
            for m in &mut self.zombies {
                m.timers.release_grip();
            }
            self.rider_scent(old);
            self.enter_water();
            self.refresh_senses();
        }
        if distance(self.player, self.zombies[index].position) == 1 {
            self.zombies[index].timers.holding_until = now.saturating_add(2 * SECOND);
            // mattack::grab ends a haul. A ranged pull alone does not.
            if kind == GrabDrag {
                self.stop_haul();
            }
        }
        self.running = false;
        self.reset_aim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Calendar, MapSpec, Outcome, Survivor, Wave};
    use serde_json::json;

    const PLAYER: Point = Point { x: 1, y: 2 };
    const BESIDE: Point = Point { x: 2, y: 2 };
    const FOE: Point = Point { x: 3, y: 2 };

    fn real_world(wave: Wave, traits: &[&str]) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 5],
            "fill_ter": "t_dirt",
            "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), PLAYER).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(42);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        if !traits.is_empty() {
            w.enable_mutations(traits).unwrap();
        }
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    fn wear(w: &mut World<'_>, id: &str) {
        let item = w.place_single_by_id(BESIDE, id).unwrap();
        let _ = w.set_initial_charge(item, 100);
        let mut outcome = w.apply(Action::Pickup(item));
        assert!(
            matches!(
                outcome,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            ),
            "{id}: {outcome:?}"
        );
        if !w.worn_armor_ids().any(|worn| worn == item) {
            if !matches!(outcome, Outcome::Wielded(_)) {
                outcome = w.apply(Action::ToggleInstance(item));
            }
            if matches!(outcome, Outcome::Wielded(_)) {
                outcome = w.apply(Action::Wear(item));
            }
            assert!(
                matches!(outcome, Outcome::Worn(_)),
                "{id}: {outcome:?} {:?}",
                w.wear_denial(item)
            );
        }
        assert!(w.worn_armor_ids().any(|worn| worn == item), "{id} not worn");
    }

    fn trigger_shriek_stun(w: &mut World<'_>, monster: &str) {
        w.spawn_monster(FOE, monster).unwrap();
        for _ in 0..40 {
            w.advance_time(50).unwrap();
            if w.last_special_attack() == Some(SpecialAttack::ShriekStun) {
                return;
            }
        }
        panic!(
            "{monster} never fired SHRIEK_STUN (last={:?}, pos={:?})",
            w.last_special_attack(),
            w.monsters().first().map(|m| m.position)
        );
    }

    /// `SHRIEK_STUN` respects worn `hearing_protection` and `adv_hearing_protection`
    /// items at or above BN's 40 dB combined threshold while still stunning
    /// unprotected or sub-40 dB survivors. Uses real BN items and `mon_mi_go_guard`.
    #[test]
    fn shriek_stun_respects_real_hearing_protection_gear() {
        let cases: &[(&[&str], (u8, u8), bool)] = &[
            (&[], (0, 0), true),
            (&["ear_plugs"], (40, 0), false),
            (
                &["power_armor_exo_2", "power_armor_helmet_light"],
                (80, 0),
                false,
            ),
            (
                &["power_armor_exo_2", "power_armor_helmet_light_on"],
                (0, 80),
                false,
            ),
            (&["rm13_armor_on"], (0, 120), false),
            (&["phase_immersion_suit_on"], (0, 48), false),
            (&["powered_earmuffs"], (40, 0), false),
            (&["army_powered_earmuffs"], (40, 0), false),
            (&["attached_ear_plugs_on"], (40, 0), false),
            (&["powered_earmuffs_on"], (0, 40), false),
            (&["hat_noise_cancelling"], (20, 0), true),
            (&["hat_noise_cancelling", "rm13_armor"], (32, 0), true),
            (
                &["hat_noise_cancelling", "hat_noise_cancelling"],
                (40, 0),
                false,
            ),
        ];
        for &(gear, (passive, active), expect_dazed) in cases {
            let mut w = real_world(Wave::CURRENT, &[]);
            for id in gear {
                wear(&mut w, id);
            }
            let hp = w.hearing_protection();
            assert_eq!(
                (hp.passive, hp.active),
                (passive, active),
                "unexpected hearing protection for {gear:?}"
            );
            trigger_shriek_stun(&mut w, "mon_mi_go_guard");
            assert_eq!(
                w.combat_conditions().contains_key(&Dazed),
                expect_dazed,
                "gear={gear:?}, hp={:?}, conds={:?}",
                w.hearing_protection(),
                w.combat_conditions()
            );
        }
    }

    /// `SHRIEK_STUN` uses BN's exact 40 dB threshold on `passive + active`
    /// hearing protection and keeps `DEAF`/`PARTIAL_DEAF` flag immunity. Uses
    /// synthetic armor definitions around 39 dB vs 40 dB and a `SHRIEK_STUN` foe.
    #[test]
    fn shriek_stun_respects_hearing_protection_threshold_and_flags() {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
            {"type":"MONSTER","id":"stunner","hp":120,"speed":100,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,"melee_skill":1,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],"special_attacks":[["SHRIEK_ALERT",5],["SHRIEK_STUN",10]]},
            {"type":"ARMOR","id":"p20","name":"p20","weight":"10 g","volume":"10 ml","covers":["head"],"hearing_protection":20},
            {"type":"ARMOR","id":"p39","name":"p39","weight":"10 g","volume":"10 ml","covers":["head"],"hearing_protection":39},
            {"type":"ARMOR","id":"p40","name":"p40","weight":"10 g","volume":"10 ml","covers":["head"],"hearing_protection":40},
            {"type":"TOOL_ARMOR","id":"a19","name":"a19","weight":"10 g","volume":"10 ml","covers":["head"],"adv_hearing_protection":19},
            {"type":"TOOL_ARMOR","id":"a20","name":"a20","weight":"10 g","volume":"10 ml","covers":["head"],"adv_hearing_protection":20},
            {"type":"TOOL_ARMOR","id":"a40","name":"a40","weight":"10 g","volume":"10 ml","covers":["head"],"adv_hearing_protection":40},
            {"type":"ARMOR","id":"flag_deaf","name":"flag_deaf","weight":"10 g","volume":"10 ml","covers":["head"],"flags":["DEAF"]},
            {"type":"ARMOR","id":"flag_partial","name":"flag_partial","weight":"10 g","volume":"10 ml","covers":["head"],"flags":["PARTIAL_DEAF"]}
        ]);
        let catalog = Catalog::from_json(&records.to_string()).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 5],
            "fill_ter": "floor"
        }))
        .unwrap();

        let cases: &[(&[&str], bool)] = &[
            (&[], true),
            (&["p39"], true),
            (&["p20", "a19"], true),
            (&["p20", "a20"], false),
            (&["p40"], false),
            (&["a40"], false),
            (&["flag_deaf"], false),
            (&["flag_partial"], false),
        ];
        for &(gear, expect_dazed) in cases {
            let mut w = World::new(spec.build(&catalog).unwrap(), PLAYER).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&catalog)).unwrap();
            w.enable_injuries().unwrap();
            w.seed_combat(42);
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            for id in gear {
                wear(&mut w, id);
            }
            trigger_shriek_stun(&mut w, "stunner");
            assert_eq!(
                w.combat_conditions().contains_key(&Dazed),
                expect_dazed,
                "gear={gear:?}, hp={:?}, conds={:?}",
                w.hearing_protection(),
                w.combat_conditions()
            );
        }
    }

    /// Active `bio_earplugs` (`active = u8::MAX`) and installed `bio_ears`
    /// block `SHRIEK_STUN`, while inactive `bio_earplugs` and the `DEAF` trait
    /// alone still allow stunning. Also verifies active `bio_earplugs` plus
    /// passive `ear_plugs` does not overflow `u8`.
    #[test]
    fn shriek_stun_respects_bio_earplugs_and_bio_ears() {
        // Installed but inactive bio_earplugs does not protect.
        let mut off = real_world(Wave::CURRENT, &[]);
        off.enable_bionics(&["bio_power_storage", "bio_earplugs"], 50_000)
            .unwrap();
        assert_eq!(off.hearing_protection().active, 0);
        trigger_shriek_stun(&mut off, "mon_mi_go_guard");
        assert!(off.combat_conditions().contains_key(&Dazed));

        // Active bio_earplugs blocks SHRIEK_STUN.
        let mut on = real_world(Wave::CURRENT, &[]);
        on.enable_bionics(&["bio_power_storage", "bio_earplugs"], 50_000)
            .unwrap();
        on.set_bionic("bio_earplugs", true).unwrap();
        assert_eq!(on.hearing_protection().active, u8::MAX);
        trigger_shriek_stun(&mut on, "mon_mi_go_guard");
        assert!(!on.combat_conditions().contains_key(&Dazed));

        // Active bio_earplugs + passive ear_plugs (40 + 255) must not overflow.
        let mut both = real_world(Wave::CURRENT, &[]);
        both.enable_bionics(&["bio_power_storage", "bio_earplugs"], 50_000)
            .unwrap();
        both.set_bionic("bio_earplugs", true).unwrap();
        wear(&mut both, "ear_plugs");
        assert_eq!(both.hearing_protection().passive, 40);
        assert_eq!(both.hearing_protection().active, u8::MAX);
        trigger_shriek_stun(&mut both, "mon_mi_go_guard");
        assert!(!both.combat_conditions().contains_key(&Dazed));

        // Installed bio_ears grants deaf immunity (BN Character::is_immune_effect).
        let mut ears = real_world(Wave::CURRENT, &[]);
        ears.enable_bionics(&["bio_power_storage", "bio_ears"], 50_000)
            .unwrap();
        trigger_shriek_stun(&mut ears, "mon_mi_go_guard");
        assert!(!ears.combat_conditions().contains_key(&Dazed));

        // Born DEAF trait alone is not deaf-effect immunity in BN.
        let mut born_deaf = real_world(Wave::CURRENT, &["DEAF"]);
        trigger_shriek_stun(&mut born_deaf, "mon_mi_go_guard");
        assert!(born_deaf.combat_conditions().contains_key(&Dazed));
    }

    /// Pre-wave-78 (`0.284.0`) saves preserve legacy `SHRIEK_STUN` behavior
    /// (checking only `DEAF`/`PARTIAL_DEAF` flags) so checkpoint replays do not
    /// diverge on upgrade.
    #[test]
    fn shriek_stun_keeps_pre_gate_rules_for_older_saves() {
        let old = Wave::of_release("0.284.0").unwrap();
        let mut plugs = real_world(old, &[]);
        wear(&mut plugs, "ear_plugs");
        trigger_shriek_stun(&mut plugs, "mon_mi_go_guard");
        assert!(plugs.combat_conditions().contains_key(&Dazed));

        let mut muffs = real_world(old, &[]);
        wear(&mut muffs, "powered_earmuffs_on");
        trigger_shriek_stun(&mut muffs, "mon_mi_go_guard");
        assert!(!muffs.combat_conditions().contains_key(&Dazed));
    }
}
