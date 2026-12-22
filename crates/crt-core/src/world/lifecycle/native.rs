//! Native actors preserve the BN distinction between batch_turns and
//! process_turn. A regular creature ages on reactivation. A pet can also
//! grow up in sight of the survivor.
use super::{Fate, Monster, World, MAX_STAGES, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, world::bn_save::NativeEvolution, Catalog};
use anyhow::{ensure, Result};
use std::sync::Arc;

fn identity(home: &str, slot: usize) -> [i32; 3] {
    let mut h = Fingerprint::new();
    h.record(&(home, slot)).expect("stable native origin");
    let hash = h.finish();
    [hash as i32, (hash >> 32) as i32, 0]
}

impl<'a> Monster<'a> {
    /// Keep each source clock with its original spawn slot even when the
    /// creature follows the player through several map boundaries.
    fn age_native(
        &mut self,
        data: &'a Catalog,
        clock: NativeEvolution,
        at: u64,
        origin: [i32; 3],
        effects: bool,
        projectiles: bool,
    ) -> bool {
        let Some(native) = self.native.as_ref() else {
            return false;
        };
        let Some(mut state) = native.evolution else {
            return false;
        };
        let Some(def) = self.definition else {
            return false;
        };
        let fed = if self.timers.pet_training.is_some() {
            self.well_fed_until() > at
        } else {
            native
                .well_fed
                .is_some_and(|n| at < u64::from(n) * u64::from(MOVES_PER_TURN))
        };
        let forms = clock.grow(data, def, &mut state, at, origin, fed);
        if forms.is_empty() && Some(state) == native.evolution {
            return false;
        }
        for form in forms {
            let fraction = f64::from(self.hp) / f64::from(self.max_hp());
            let timers = self.timers.clone();
            self.transform(form);
            self.hp = (fraction * f64::from(self.max_hp())) as u16;
            self.timers.stunned_until = timers.stunned_until;
            self.timers.down_until = timers.down_until;
            self.timers.sap_until = timers.sap_until;
            self.timers.webbed = timers.webbed;
            self.timers.docile =
                timers.docile && (self.responds_to_whistle() || self.accepts_pet_orders());
            self.timers.reset_attacks(form, at, effects, projectiles);
            if self.hp == 0 {
                break;
            }
        }
        Arc::make_mut(self.native.as_mut().expect("native origin")).evolution = Some(state);
        true
    }
}

impl World<'_> {
    /// A change during initial placement is already present in the
    /// regenerated source. Only later checks belong in a slot's history.
    pub(super) fn advance_native(&mut self, clock: NativeEvolution, at: u64, reenter: bool) {
        let effects = self.combat_effects_enabled();
        let projectiles = self.native_companion_actions_enabled();
        let id = self.active_zone().to_owned();
        let mut lost = Vec::new();
        let population = self
            .lifecycle
            .as_mut()
            .expect("enabled")
            .zones
            .get_mut(&id)
            .expect("current population");
        for actor in &mut self.zombies {
            let Some(native) = actor.native.as_ref() else {
                continue;
            };
            let Some(state) = native.evolution.filter(|s| s.upgrades) else {
                continue;
            };
            if at == 0 {
                if !native.archived || state.last_updated >= i64::from(clock.turn) {
                    continue;
                }
            } else if !(reenter || actor.bn_friendly() && actor.bn_pet_effect()) {
                continue;
            }
            let slot = actor.spawn_index;
            if population
                .changed
                .get(&slot)
                .is_some_and(|f| f.fungus.is_some() || f.native_checks.len() > MAX_STAGES)
            {
                continue;
            }
            let (home, original, _) =
                super::migration::origin(&population.visitors, &id, slot, population.born(slot));
            let mut next = actor.clone();
            if !next.age_native(
                self.map.catalog(),
                clock,
                at,
                identity(home, original),
                effects,
                projectiles,
            ) {
                continue;
            }
            let before = std::mem::replace(actor, next);
            if actor.hp == 0 {
                lost.push(before);
            } else if at > 0 {
                population
                    .changed
                    .entry(slot)
                    .or_default()
                    .native_checks
                    .push(at);
            }
        }
        let mut blasts = Default::default();
        for before in lost.into_iter().rev() {
            let slot = before.spawn_index;
            let index = self.monster_index(slot).expect("pending evolution");
            let body = (at == 0).then(|| self.zombies[index].clone());
            if self.hit_in(
                index,
                0,
                crate::world::death::KillCredit::Survivor,
                &mut blasts,
            ) == crate::Outcome::Blocked
            {
                // An overflowing loot stack cancels the whole change.
                self.zombies[index] = before;
            } else if let Some(body) = body {
                Arc::make_mut(&mut self.zones.initial_losses).push(body);
            } else {
                self.lifecycle
                    .as_mut()
                    .expect("enabled")
                    .zones
                    .get_mut(&id)
                    .expect("current population")
                    .changed
                    .entry(slot)
                    .or_default()
                    .native_checks
                    .push(at);
            }
        }
        blasts.resolve(self);
    }
}

impl World<'_> {
    /// Every life that ended, counted from the slots alone. A restored world
    /// knows them before its kill counter, which `creature_deaths` needs.
    pub(in crate::world) fn ended_lives(&self) -> u64 {
        let zones = self.lifecycle.iter().flat_map(|s| s.zones.values());
        zones
            .flat_map(|zone| zone.changed.values())
            .map(Fate::ended_lives)
            .sum()
    }

    /// Bile bursts in one zone. `area` holds the last form of its dead.
    pub(in crate::world) fn bile_bursts(&self, id: &str, area: &World<'_>) -> u64 {
        let Some(zone) = self.lifecycle.as_ref().and_then(|s| s.zones.get(id)) else {
            return 0;
        };
        area.zombies
            .iter()
            .filter_map(|m| Some((zone.changed.get(&m.spawn_index)?, m.definition?)))
            .map(|(fate, def)| fate.ended_lives() * def.bile_bursts())
            .sum()
    }
}

impl Fate {
    fn ended_lives(&self) -> u64 {
        u64::from(self.dead) + u64::from(self.revivals)
    }

    /// Checks record only action times. Replay each change from the
    /// unmodified source so a checkpoint cannot supply species or stats.
    pub(super) fn restore_native<'a>(
        &self,
        actor: &mut Monster<'a>,
        data: &'a Catalog,
        clock: Option<NativeEvolution>,
        at: u64,
        origin: (&str, usize),
    ) -> Result<()> {
        if self.native_checks.is_empty() {
            return Ok(());
        }
        let clock = clock.ok_or_else(|| anyhow::anyhow!("missing native evolution clock"))?;
        let last = self.remains.as_ref().map_or(at, |body| body.died_at);
        let last = self.fungus.map_or(last, |turn| turn.at.min(last));
        ensure!(
            self.native_checks.len() <= MAX_STAGES + 1
                && self
                    .native_checks
                    .windows(2)
                    .all(|times| times[0] < times[1])
                && self.native_checks.last().is_some_and(|&t| t <= last)
                && !self.evolved,
            "invalid native evolution history"
        );
        let key = identity(origin.0, origin.1);
        for &when in &self.native_checks {
            ensure!(
                when >= u64::from(MOVES_PER_TURN),
                "invalid initial BN evolution"
            );
            ensure!(
                actor.age_native(data, clock, when, key, false, false),
                "invalid native evolution time"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub(in crate::world) fn start_native_evolution(&mut self, clock: NativeEvolution) {
        if let Some(life) = &mut self.lifecycle {
            life.native_evolution = Some(clock);
            if clock.factor > 0 {
                self.advance_native(clock, 0, true);
            }
        }
    }
}

impl Monster<'_> {
    /// Saved BN day on the current species' clock, or -1 before its first roll.
    pub fn native_upgrade_time(&self) -> Option<i32> {
        Some(self.native.as_ref()?.evolution?.upgrade_time)
    }

    /// A species can exhaust its upgrade rolls. The world multiplier
    /// independently controls whether its clock is processed.
    pub fn native_upgrades_enabled(&self) -> bool {
        self.native
            .as_ref()
            .and_then(|m| m.evolution)
            .is_some_and(|e| e.upgrades)
    }
}
