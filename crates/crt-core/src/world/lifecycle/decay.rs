//! Decay is independent of the resurrection timer. A blocked zombie can
//! still rise even when its meat has spoiled. Pulping cancels that exception.
use super::{Corpse, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, random::Random, SpawnKind};
use anyhow::{ensure, Context, Result};

const DAY: u64 = 24 * 3600;
const SCALE: u128 = 3600 * MOVES_PER_TURN as u128;

pub(super) fn no_remainder(value: &u32) -> bool {
    *value == 0
}

impl Corpse {
    pub fn rotten(&self) -> bool {
        self.age_seconds.is_some_and(|n| n > DAY)
    }

    pub(super) fn rotted_away(&self) -> bool {
        self.revive_at.is_none() && self.age_seconds.is_some_and(|n| n > 10 * DAY)
    }

    /// Rot in units that no rate of decay rounds.
    pub(super) fn exact_age(&self) -> Option<u128> {
        let seconds = u128::from(self.age_seconds?);
        Some(seconds * SCALE + u128::from(self.rot_remainder))
    }

    fn age(&mut self, moves: u64, rate: u16) {
        if let Some(age) = &mut self.age_seconds {
            let scaled = u128::from(self.rot_remainder) + u128::from(moves) * u128::from(rate);
            *age += (scaled / SCALE) as u64;
            self.rot_remainder = (scaled % SCALE) as u32;
        }
    }

    pub(super) fn validate_age(&self, now: u64, rots: bool, temperature: bool) -> Result<()> {
        let scaled =
            u128::from(self.age_seconds.unwrap_or(0)) * SCALE + u128::from(self.rot_remainder);
        let elapsed = u128::from(now.checked_sub(self.died_at).context("future death")?);
        let hottest = crate::FoodStorage::Ambient.at(41., false);
        ensure!(
            rots == self.age_seconds.is_some()
                && (rots || self.rot_remainder == 0)
                && u128::from(self.rot_remainder) < SCALE
                && scaled <= elapsed * u128::from(hottest.rot_per_hour)
                && (!rots || temperature || scaled == elapsed * 3600)
                && !self.rotted_away(),
            "invalid corpse age"
        );
        Ok(())
    }
}

impl World<'_> {
    /// Pin the loaded material rules separately from legacy revival history.
    pub fn enable_corpse_decay(&mut self) -> Result<()> {
        let life = self
            .lifecycle
            .as_mut()
            .context("corpse decay requires lifecycle rules")?;
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && life.decay_rules.is_none(),
            "corpse decay requires a fresh world"
        );
        life.decay_rules = Some(self.map.catalog().corpse_hash()?);
        Ok(())
    }

    pub fn corpse_decay_enabled(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|s| s.decay_rules.is_some())
    }

    /// BN mapbuffer::handle_decayed_corpse uses one residual mass roll
    /// for the whole body. Key it to the death so visiting a map, saving
    /// or splitting a wait cannot reroll the material or affect combat.
    fn scatter_remains(&mut self, seed: u64, zone: &str, body: &Corpse, left: impl Fn(u64) -> u64) {
        let data = self.map.catalog();
        let Some(def) = data.monster_definition(&body.monster) else {
            return;
        };
        let Some(entries) = def.life.harvest.as_deref().and_then(|id| data.harvest(id)) else {
            return;
        };
        let mut hash = Fingerprint::new();
        hash.record(&(seed, zone, body.slot, body.died_at, &body.monster))
            .expect("corpse identity");
        let fraction = 0.5 + 0.4 * Random(hash.finish()).uniform();
        let grams = ((left(def.life.weight_mg) / 1000) as f64 * fraction) as u64;
        for entry in entries {
            let Some(kind) = data.item_kind(&entry.drop) else {
                continue;
            };
            let Some(item) = data.definition_for_item(kind) else {
                continue;
            };
            if !data.spawn_enabled(SpawnKind::Item, &entry.drop)
                || item.liquid
                || item.weight_mg < 1000
                || item.flags.contains("NO_DROP")
            {
                continue;
            }
            let lifetime = data.food_stats(kind).map_or(0, |s| s.spoils_seconds);
            let age = if lifetime > 0 {
                body.age_seconds.unwrap_or(0)
            } else {
                0
            };
            if age > lifetime {
                continue;
            }
            // BN rounds the mass to whole grams before rounding up the
            // number of objects. Never truncate an oversized modded stack.
            let mass =
                (u128::from(grams) * u128::from(entry.ratio_millionths) + 500_000) / 1_000_000;
            let count = mass.div_ceil((item.weight_mg / 1000) as u128);
            if let Ok(n) = u16::try_from(count) {
                if n > 0 {
                    self.place_remains(zone, body.position, kind, n, age);
                }
            }
        }
    }

    /// Replace a body that has rotted away by what is left of it. `left`
    /// tells what cutting had left of the weight of the creature.
    pub(super) fn clear_rotted(
        &mut self,
        seed: u64,
        zone: &str,
        remains: &mut Option<Corpse>,
        left: impl Fn(u64) -> u64,
    ) {
        if remains.as_ref().is_some_and(Corpse::rotted_away) {
            if let Some(body) = remains.take() {
                self.scatter_remains(seed, zone, &body, left);
            }
        }
    }

    /// Age all visited maps before moving weather and the grid to the next
    /// interval. Reentry does not charge a second absence interval.
    pub(in crate::world) fn advance_corpse_decay(&mut self, start: u64) {
        if !self.corpse_decay_enabled() {
            return;
        }
        let rot = |world: &Self, zone: &str, body: &mut Corpse, from: u64| {
            let rate = if world.food_temperature_enabled() {
                world
                    .food_temperature_at(zone, Some(body.position), false)
                    .rot_per_hour
            } else {
                3600
            };
            let from = start.max(body.died_at).max(from);
            body.age(world.elapsed_moves.saturating_sub(from), rate);
        };
        let mut state = self.lifecycle.take().expect("enabled");
        for (zone, pop) in &mut state.zones {
            for fate in pop.changed.values_mut() {
                if let Some(body) = fate.remains.as_mut().filter(|c| c.age_seconds.is_some()) {
                    rot(self, zone, body, fate.rots_from);
                    self.clear_rotted(state.seed, zone, &mut fate.remains, |n| n);
                }
            }
            for found in &mut pop.bodies {
                if let Some(body) = found.remains.as_mut().filter(|c| c.age_seconds.is_some()) {
                    rot(self, zone, body, 0);
                    let cut = &found.found;
                    self.clear_rotted(state.seed, zone, &mut found.remains, |n| cut.share(n));
                }
            }
        }
        self.lifecycle = Some(state);
    }
}
