//! Decay is independent of the resurrection timer. A blocked zombie can
//! still rise even when its meat has spoiled. Pulping cancels that exception.
use super::{Corpse, World, MOVES_PER_TURN};
use crate::world::bn_save::NativeOptions;
use crate::{fingerprint::Fingerprint, random::Random, MonsterDefinition, SpawnKind};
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

    /// A clean dressing slows the rot to three quarters. The rest of a
    /// second is counted in this many parts more, and each move of rot gives
    /// `grain.0` of them.
    fn grain(&self) -> (u128, u128) {
        if self.carved.clean_at().is_some() {
            (3, 4)
        } else {
            (1, 1)
        }
    }

    /// Dress the body at `at`. The rest of a second is counted anew.
    pub(super) fn dress(&mut self, at: u64, clean: bool) {
        self.carved.dress(at, clean);
        self.rot_remainder *= self.grain().1 as u32;
    }

    /// Rot in units that no rate of decay rounds, four to a move of rot.
    pub(super) fn exact_age(&self) -> Option<u128> {
        let seconds = u128::from(self.age_seconds?);
        let part = u128::from(self.rot_remainder) * (4 / self.grain().1);
        Some(seconds * SCALE * 4 + part)
    }

    /// The most rot, in the units of [`Corpse::exact_age`], between `from`
    /// and `now` at `rate` rot seconds an hour.
    pub(super) fn most_rot(&self, from: u64, now: u64, rate: u128) -> u128 {
        let at = self.carved.clean_at().map_or(now, |at| at.clamp(from, now));
        (u128::from(at - from) * 4 + u128::from(now - at) * 3) * rate
    }

    /// The rest of a second is below this.
    pub(super) fn remainder_limit(&self) -> u128 {
        SCALE * self.grain().1
    }

    /// Set the age of a body that starts to rot at `now`, as if it had rotted
    /// since its death at the world's plain `rate` (rot seconds an hour).
    pub(super) fn start_rot(&mut self, now: u64, rate: u32) {
        let exact = self.most_rot(self.died_at, now, u128::from(rate));
        let second = SCALE * 4;
        self.age_seconds = Some((exact / second) as u64);
        self.rot_remainder = (exact % second / (4 / self.grain().1)) as u32;
    }

    fn age(&mut self, moves: u64, rate: u32) {
        let (each, parts) = self.grain();
        if let Some(age) = &mut self.age_seconds {
            let scaled =
                u128::from(self.rot_remainder) + u128::from(moves) * u128::from(rate) * each;
            *age += (scaled / (SCALE * parts)) as u64;
            self.rot_remainder = (scaled % (SCALE * parts)) as u32;
        }
    }

    pub(super) fn validate_age(
        &self,
        now: u64,
        rots: bool,
        temperature: bool,
        options: NativeOptions,
        rots_from: u64,
    ) -> Result<()> {
        ensure!(self.died_at <= now, "future death");
        let exact = self.exact_age().unwrap_or(u128::from(self.rot_remainder));
        let hottest = options.rot_rate(crate::FoodStorage::Ambient.at(41., false).rot_per_hour);
        let from = self.died_at.max(rots_from);
        let most = |rate| self.most_rot(from, now, rate);
        // Every corpse in a world without food temperatures rots at the
        // world's plain rate, so default rot matches 3600 and zero rot is 0.
        let plain = most(u128::from(options.rot_rate(3600)));
        ensure!(
            rots == self.age_seconds.is_some()
                && (rots || self.rot_remainder == 0)
                && u128::from(self.rot_remainder) < self.remainder_limit()
                && exact <= most(hottest.into())
                && (!rots || temperature || exact == plain)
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
    /// BN takes the weight of the species here, also for a body that was cut.
    fn scatter_remains(&mut self, seed: u64, zone: &str, body: &Corpse) {
        let data = self.map.catalog();
        let Some(def) = data.monster_definition(&body.monster) else {
            return;
        };
        let Some(entries) = def.life.harvest.as_deref().and_then(|id| data.harvest(id)) else {
            return;
        };
        for part in 0..body.carved.parts() {
            self.scatter_one(seed, zone, body, def, entries, part);
        }
    }

    /// What one body, or one quarter of it, leaves. The first one keeps the
    /// dice of a whole body.
    fn scatter_one(
        &mut self,
        seed: u64,
        zone: &str,
        body: &Corpse,
        def: &MonsterDefinition,
        entries: &[crate::HarvestEntry],
        part: u8,
    ) {
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        hash.record(&(seed, zone, body.slot, body.died_at, &body.monster))
            .expect("corpse identity");
        if part > 0 {
            hash.record(&part).expect("a number");
        }
        let fraction = 0.5 + 0.4 * Random(hash.finish()).uniform();
        let grams = ((def.life.weight_mg / 1000) as f64 * fraction) as u64;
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

    /// Replace a body that has rotted away by what is left of it.
    pub(super) fn clear_rotted(&mut self, seed: u64, zone: &str, remains: &mut Option<Corpse>) {
        if remains.as_ref().is_some_and(Corpse::rotted_away) {
            if let Some(body) = remains.take() {
                self.scatter_remains(seed, zone, &body);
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
                world.world_options().rot_rate(3600)
            };
            let from = start.max(body.died_at).max(from);
            body.age(world.elapsed_moves.saturating_sub(from), rate);
        };
        let rot_rate = self.world_options().rot_rate(3600);
        let mut state = self.lifecycle.take().expect("enabled");
        let rules = (state.corpse_rules(), state.decay_rules.is_some());
        let data = self.map.catalog();
        let zombify = self.zombify_corpses_enabled();
        for (zone, pop) in &mut state.zones {
            let has_rotting = pop.changed.values().any(|fate| {
                fate.remains
                    .as_ref()
                    .is_some_and(|c| c.age_seconds.is_some())
            }) || pop.bodies.iter().any(|found| {
                found
                    .remains
                    .as_ref()
                    .is_some_and(|c| c.age_seconds.is_some())
            });
            if !has_rotting {
                continue;
            }
            let pop = std::sync::Arc::make_mut(pop);
            for fate in pop.changed.values_mut() {
                if let Some(body) = fate.remains.as_mut().filter(|c| c.age_seconds.is_some()) {
                    rot(self, zone, body, fate.rots_from);
                    if zombify {
                        if let Some(shelf) = super::zombify::should_zombify(data, body) {
                            if fate
                                .turn(
                                    data,
                                    rules,
                                    self.elapsed_moves,
                                    rot_rate,
                                    &super::zombify::ZOMBIFY,
                                )
                                .is_ok()
                            {
                                if let Some(b) = fate.remains.as_mut() {
                                    b.age_seconds = b.age_seconds.map(|a| a.saturating_sub(shelf));
                                }
                            }
                        }
                    }
                    self.clear_rotted(state.seed, zone, &mut fate.remains);
                }
            }
            for found in &mut pop.bodies {
                if let Some(body) = found.remains.as_mut().filter(|c| c.age_seconds.is_some()) {
                    rot(self, zone, body, 0);
                    self.clear_rotted(state.seed, zone, &mut found.remains);
                }
            }
        }
        self.lifecycle = Some(state);
    }
}
