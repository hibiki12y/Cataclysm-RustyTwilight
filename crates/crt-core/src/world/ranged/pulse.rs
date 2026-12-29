//! Electronic warfare changes combat allegiance without granting the
//! ownership permissions used for riding, unloading or dismantling.

mod machines;

use super::{PulseState, Random, PULSE_SEED};
use crate::{
    DamageReport, DamageType, Item, Monster, Outcome, Point, PulseRadii, World, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MIN_SECONDS: u64 = 5;
const MAX_SECONDS: u64 = MIN_SECONDS + 25 + 20;

impl Monster<'_> {
    pub(in crate::world) fn change_target_side(&mut self) {
        self.last_seen = None;
        self.timers.release_grip();
        self.lose_gun_target();
    }

    pub(in crate::world) fn expire_friendship(&mut self, now: u64) {
        if self.timers.friendly_until.is_some_and(|t| t <= now) {
            self.timers.friendly_until = None;
            self.change_target_side();
        }
    }

    pub(in crate::world) fn electronic(&self) -> bool {
        self.definition.is_some() && self.has_monster_flag("ELECTRONIC")
    }
}

impl World<'_> {
    /// Bind the data before the first action, separately from the legacy
    /// explosion records that also describe explosive ammunition.
    pub fn enable_robot_pulses(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.ranged_enabled() && !self.robot_pulses_enabled(),
            "robot pulses require a new world with ranged weapons"
        );
        let pulse_rules = self.map.catalog().pulse_rules()?;
        self.ranged_state().pulses = Some(PulseState {
            pulse_rules,
            rolls: Random(seed ^ PULSE_SEED),
        });
        Ok(())
    }

    pub fn robot_pulses_enabled(&self) -> bool {
        self.ranged.as_ref().is_some_and(|s| s.pulses.is_some())
    }

    fn pulse_rolls(&mut self) -> &mut Random {
        &mut self
            .ranged_state()
            .pulses
            .as_mut()
            .expect("enabled pulses")
            .rolls
    }

    /// Inspect a throwable's electronic effects without arming it.
    pub fn pulse_radii(&self, item: Item) -> Option<PulseRadii> {
        if !self.robot_pulses_enabled() {
            return None;
        }
        self.map.catalog().pulse_tool(item).map(|tool| tool.radii)
    }

    /// Temporary allegiance counts down in world moves, including time
    /// spent away on another floor. A permanent ally has no deadline.
    pub fn temporary_friendship_moves(&self, actor: &Monster<'_>) -> Option<u64> {
        actor
            .timers
            .friendly_until?
            .checked_sub(self.elapsed_moves)
            .filter(|&n| n != 0)
    }

    pub(in crate::world) fn validate_friendship(
        &self,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        let imported = actor
            .native
            .as_ref()
            .and_then(|m| m.temporary_friendship)
            .map(|n| u64::from(n) * SECOND)
            .or_else(|| actor.offspring.and_then(|o| o.truce()))
            .map(|end| end + actor.timers.held);
        let permanent = actor.bn_friendly() || actor.tamed_by_feeding();
        if let Some(until) = actor.timers.friendly_until {
            let refreshed = self.robot_pulses_enabled()
                && actor.electronic()
                && actor.summon.is_none()
                && actor.mission_pet.is_none()
                && now > 0
                && until >= MIN_SECONDS * SECOND
                && until <= now.saturating_add(MAX_SECONDS * SECOND)
                && until >= imported.unwrap_or(0);
            const MAX_CHARM_SECONDS: u64 = 24 * 3600;
            let charmed = self.in_wave(crate::gates::SM_SPELL_BODY)
                && imported.is_none()
                && !actor.electronic()
                && actor.summon.is_none()
                && actor.mission_pet.is_none()
                && until <= now.saturating_add(MAX_CHARM_SECONDS * SECOND);
            ensure!(
                !permanent
                    && (until > now || self.hp == 0)
                    && (Some(until) == imported || refreshed || charmed),
                "invalid temporary allegiance"
            );
        } else {
            ensure!(
                permanent || !imported.is_some_and(|t| t > now),
                "missing temporary allegiance"
            );
        }
        Ok(())
    }

    /// Only an expiry or another detonation can change the first deadline
    /// during a long wait. Avoid scanning the population twice per second.
    pub(in crate::world) fn next_friendship_expiry(&self) -> Option<u64> {
        self.zombies
            .iter()
            .filter_map(|m| m.timers.friendly_until)
            .min()
    }

    /// A new pulse can extend protection. Never shorten an existing
    /// contract or convert a pet into a temporary ally.
    fn scramble(&mut self, index: usize, now: u64) {
        let m = &self.zombies[index];
        if m.bn_friendly() || m.tamed_by_feeding() || m.mission_pet.is_some() || m.summon.is_some()
        {
            return;
        }
        let rolls = self.pulse_rolls();
        let seconds = MIN_SECONDS + rolls.below(26) + rolls.below(21);
        let until = now.saturating_add(seconds * SECOND);
        let m = &mut self.zombies[index];
        if m.timers.friendly_until.is_none() {
            m.change_target_side();
        }
        m.timers.friendly_until = Some(m.timers.friendly_until.unwrap_or(0).max(until));
    }

    /// Returns true if the actor left the population. Damage bypasses
    /// armor, but uses the ordinary loss, loot and combat-report paths.
    fn emp_robot(&mut self, index: usize, now: u64, on_ground: bool) -> bool {
        let size = self.zombies[index]
            .definition
            .expect("electronic")
            .combat
            .size_penalty;
        let shutdown = match size {
            30 => self.pulse_rolls().below(6) == 0,
            15 => self.pulse_rolls().below(3) == 0,
            _ => false,
        };
        if shutdown && self.emp_shutdown(index) {
            return true;
        }
        let rolls = self.pulse_rolls();
        let damage = (0..10).map(|_| 1 + rolls.below(10) as u16).sum();
        let mut report = super::explosion::blast_report(crate::Combatant::Monster(
            self.zombies[index].kind.id().to_owned(),
        ));
        report.damage.push(DamageReport {
            kind: DamageType::Electric,
            raw: damage,
            blocked: 0,
            dealt: damage,
            flared: crate::world::Flared::None,
        });
        let mut blasts = super::BlastQueue::default();
        blasts.drops_first = on_ground;
        // BN `emp_blast` damages without a source.
        let credit = crate::world::death::KillCredit::Shared;
        let outcome = self.damage_monster_bare(index, &mut report, credit, &mut blasts);
        // A death that this blast causes in turn runs its own blast first.
        blasts.drops_first = false;
        if outcome == Outcome::Blocked {
            return false;
        }
        self.combat_state().record(report);
        blasts.resolve(self);
        if outcome == Outcome::Killed {
            return true;
        }
        if self.pulse_rolls().below(6) == 0 {
            self.scramble(index, now);
        }
        false
    }

    /// The last action drained bionic power with an EMP, which BN tells.
    pub fn pulse_drained(&self) -> bool {
        self.pulse_drained
    }

    fn emp_power(&mut self) {
        let available = (self.bionic_power_j() / 1000).min(1000);
        if available > 0 {
            let minimum = available / 3 + 1;
            let lost = minimum + self.pulse_rolls().below(available - minimum + 1);
            self.change_implant_power(-(lost as i64) * 1000);
            self.pulse_drained = true;
        }
    }

    /// `on_ground` says that the charge lay on the ground or in a vehicle.
    pub(in crate::world) fn apply_pulses(
        &mut self,
        center: Point,
        radii: PulseRadii,
        now: u64,
        on_ground: bool,
    ) {
        self.see_pulses(center, radii);
        // A robot that explodes can burst a boomer, which pushes others aside.
        // The pulse still finds everybody where they stood when it went off.
        let robots = self.zombies.iter().filter(|m| m.electronic());
        let robots: Vec<_> = robots.map(|m| (m.spawn_index, m.position)).collect();
        for (slot, at) in robots {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            if radii
                .emp
                .is_some_and(|r| self.exposed(center, at, r).is_some())
                && self.emp_robot(index, now, on_ground)
            {
                continue;
            }
            if radii
                .scrambler
                .is_some_and(|r| self.exposed(center, at, r).is_some())
            {
                self.scramble(index, now);
            }
        }
        if let Some(radius) = radii.emp {
            self.emp_machines(center, radius);
            if self.exposed(center, self.player, radius).is_some() {
                self.emp_power();
                self.pulse_cuffs();
            }
            self.drain_ground_tools(center, radius);
        }
    }
}
