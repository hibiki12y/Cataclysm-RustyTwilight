//! Spawn and ranged mutation powers (`gates::SM_MUTATION_SPAWN_POWERS`):
//! - `BARBS`: fires quills at a square within range 4.
//! - `SLIMESPAWNER`: splits off a friendly `mon_player_blob` with a birth
//!   record (`SLIMESPRING`) on activation, on heavy hits (`>= 10` damage),
//!   and on overeating.
//! - `M_FERTILE` / `M_PROVENANCE`: release fungal spores (reusing
//!   `fungalize_monster`) and blossoms (`mutation_bloom`).
//!
//! `ARCANA_DRAGONFIRE` is parsed cleanly without error and stays unsupported.

use super::super::super::{
    death::KillCredit,
    gates,
    lifecycle::{BirthCause, Newborn, Side},
    news::WorldNews,
    World,
};
use crate::{random::Random, DamageType, DamageUnit, FieldKind, Point};
use anyhow::{ensure, Context, Result};

/// BN `mut_quills` (`data/json/items/gun/bio.json`).
const BARB_RANGE: u16 = 4;
const BARB_DAMAGE: u16 = 6;
const BARB_DISPERSION: u16 = 600;
const BARB_KCAL: i32 = 60;
const BARB_NOISE: u8 = 5;

/// BN `SLIMESPAWNER` (`src/mutation.cpp:528-555`, `src/consumption.cpp:1308-1324`).
const SLIME_ID: &str = "mon_player_blob";
const SLIME_KCAL: i32 = 240;
const SLIME_THIRST: i32 = 40;
const SLIME_OVEREAT_KCAL: i32 = 400;
const SLIME_OVEREAT_HEADROOM: i32 = 4000;
const SLIME_OVEREAT_PAIN: i64 = 5;

/// Message shown when `SLIMESPAWNER` has no free adjacent tile (BN wording).
pub const SLIMESPRING_HEMMED_IN: &str =
    "You focus, but are too hemmed in to birth a new slimespring!";

/// Birth cause for a friendly slimespring spawned by `SLIMESPAWNER`.
pub(in crate::world) static SLIMESPRING: BirthCause = BirthCause {
    name: "slimespring",
    wave: gates::SM_MUTATION_SPAWN_POWERS,
    body_only: false,
    allows: |data, birth| {
        birth.maker.is_none()
            && birth.side == Side::Friendly
            && birth.kind == SLIME_ID
            && data.monster_definition(SLIME_ID).is_some()
    },
    shape: |_, _| {},
};

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// Whether the spawn and barb mutation powers are active in this campaign.
    pub(in crate::world) fn spawn_powers(&self) -> bool {
        self.in_wave(gates::SM_MUTATION_SPAWN_POWERS)
    }

    /// The body weapons and helpers that the powers screen lists beside the
    /// switched mutations, in that order.
    pub fn split_powers(&self) -> impl Iterator<Item = &'static str> + '_ {
        ["BARBS", "SLIMESPAWNER"]
            .into_iter()
            .filter(|_| self.spawn_powers())
            .filter(|id| self.has_mutation(id))
    }

    /// BN `can_use_mutation`: not while starved, and `SLIMESPAWNER` not while
    /// parched.
    pub fn body_power_ready(&self, id: &str) -> bool {
        self.needs.as_ref().map_or(true, |n| {
            n.stored_kcal >= n.healthy_kcal / 2 && (id != "SLIMESPAWNER" || n.thirst < 480)
        })
    }

    /// The quills fly by the rules of every other shot.
    fn barbs_are_a_gun(&self) -> bool {
        self.in_wave(gates::COMBAT_BARB_SHOTS) && self.ranged_enabled() && self.combat_enabled()
    }

    fn quills(&self) -> Result<crate::Item> {
        let kind = self.map.catalog().item_kind("mut_quills");
        kind.context("no quills to fire")
    }

    /// Where `BARBS` can hit: a square in range that the survivor sees.
    pub fn barbs_reach(&self, target: Point) -> bool {
        if self.barbs_are_a_gun() {
            return self
                .quills()
                .is_ok_and(|item| self.body_gun_reaches(item, target));
        }
        target != self.player
            && self.map.at(target).is_some()
            && distance(self.player, target) <= BARB_RANGE
            && self.sees(self.player, target)
    }

    /// BN `BARBS` (`mut_quills`): a gun of the body with the skill in shotguns,
    /// for 60 kcal. Older games, and those without the ranged rules, roll the
    /// dispersion against the size of a monster and take 100 moves.
    /// Refuses out-of-range targets without spending kcal.
    pub fn fire_barbs(&mut self, target: Point) -> Result<bool> {
        ensure!(
            self.spawn_powers() && self.hp > 0 && self.has_mutation("BARBS"),
            "BARBS unavailable"
        );
        ensure!(self.barbs_reach(target), "BARBS cannot aim there");
        ensure!(self.body_power_ready("BARBS"), "too hungry for BARBS");
        if self.barbs_are_a_gun() {
            let (hits, moves) = self.fire_body_gun(self.quills()?, target)?;
            self.tell_news(WorldNews::Barbs);
            if let Some(n) = &mut self.needs {
                n.charge_needs(BARB_KCAL, 0, 0);
                if n.death.is_some() {
                    self.die_from_needs();
                }
            }
            if self.hp > 0 {
                self.advance_activity(moves)?;
            }
            return Ok(hits > 0);
        }
        if let Some(n) = &mut self.needs {
            n.charge_needs(BARB_KCAL, 0, 0);
            if n.death.is_some() {
                self.die_from_needs();
                return Ok(false);
            }
        }
        let gun = self
            .map
            .catalog()
            .item_kind("mut_quills")
            .and_then(|k| self.map.catalog().gun_stats(k));
        let noise = gun
            .map(|g| g.loudness.clamp(0, u8::MAX as i32) as u8)
            .unwrap_or(BARB_NOISE);
        let dispersion = gun
            .map(|g| g.gun_dispersion(None))
            .unwrap_or(BARB_DISPERSION);
        self.noise(self.player, noise, self.elapsed_moves);
        self.tell_news(WorldNews::Barbs);
        let hit = if let Some(index) = self.zombies.iter().position(|m| m.position == target) {
            let dist = f64::from(distance(self.player, target));
            let shotgun = self.skill("shotgun");
            let dex = self.spell_survivor().map_or(8, |s| s.dexterity);
            let spread = f64::from(dispersion) * (1.0 - f64::from(shotgun.min(10)) * 0.05)
                + f64::from(20_u8.saturating_sub(dex)) * 5.0;
            let mut rng = if self.combat_enabled() {
                self.combat_state().rolls
            } else {
                Random(self.elapsed_moves ^ 0x6261_7262_735f_676e)
            };
            let delta = (crate::world::ranged::flight::normal_dispersion(spread, &mut rng) / 60.0)
                .to_radians();
            if self.combat_enabled() {
                self.combat_state().rolls = rng;
            }
            let error = (2.0 * (1.0 - delta.cos())).sqrt() * dist;
            let size = self.zombies[index]
                .definition
                .or_else(|| self.monster_definition(self.zombies[index].kind))
                .map_or(0.65, |d| match d.creature_size() {
                    crate::catalog::CreatureSize::Tiny => 0.35,
                    crate::catalog::CreatureSize::Small => 0.5,
                    crate::catalog::CreatureSize::Medium => 0.65,
                    crate::catalog::CreatureSize::Large => 0.85,
                    crate::catalog::CreatureSize::Huge => 1.0,
                });
            if error < size {
                let mut unit = DamageUnit {
                    kind: DamageType::Bullet,
                    amount: BARB_DAMAGE,
                    penetration: 0,
                };
                if let Some(defenses) = self.monster_defenses(&self.zombies[index]) {
                    unit.mitigate(defenses.resistance(DamageType::Bullet));
                }
                if unit.amount > 0 {
                    self.apply_monster_hit(index, u32::from(unit.amount), KillCredit::Survivor);
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        if self.hp > 0 {
            let _ = self.advance_time(100);
        }
        Ok(hit)
    }

    /// Choose the first open, passable, unoccupied adjacent square around the
    /// survivor in deterministic `(y, x)` order.
    fn open_slime_square(&self) -> Option<Point> {
        let p = self.player;
        let min_x = p.x.saturating_sub(1);
        let max_x =
            p.x.saturating_add(1)
                .min(self.map.width().saturating_sub(1));
        let min_y = p.y.saturating_sub(1);
        let max_y =
            p.y.saturating_add(1)
                .min(self.map.height().saturating_sub(1));
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let candidate = Point { x, y };
                if candidate == p {
                    continue;
                }
                if self.map.standing_cost(candidate).is_none() {
                    continue;
                }
                if self.monsters().iter().any(|m| m.position == candidate)
                    || self.npcs().any(|n| {
                        n.alive() && n.zone == self.active_zone() && n.position == candidate
                    })
                    || self.vehicle_at(candidate).is_some()
                {
                    continue;
                }
                return Some(candidate);
            }
        }
        None
    }

    fn birth_slime(&mut self) -> Result<Option<usize>> {
        let Some(pos) = self.open_slime_square() else {
            return Ok(None);
        };
        let slot = self.give_birth(
            &SLIMESPRING,
            Newborn {
                kind: SLIME_ID,
                maker: None,
                side: Side::Friendly,
                position: pos,
            },
        )?;
        Ok(Some(slot))
    }

    /// BN `SLIMESPAWNER` activation: always charges 240 kcal and 40 thirst,
    /// then spawns a friendly `mon_player_blob` with a permanent birth record
    /// on an open adjacent square. If hemmed in, returns `Ok(None)` (caller
    /// shows [`SLIMESPRING_HEMMED_IN`]).
    pub fn spawn_slime(&mut self) -> Result<Option<usize>> {
        ensure!(
            self.spawn_powers() && self.hp > 0 && self.has_mutation("SLIMESPAWNER"),
            "SLIMESPAWNER unavailable"
        );
        ensure!(
            self.body_power_ready("SLIMESPAWNER"),
            "too hungry or thirsty for SLIMESPAWNER"
        );
        if let Some(n) = &mut self.needs {
            n.charge_needs(SLIME_KCAL, SLIME_THIRST, 0);
            if n.death.is_some() {
                self.die_from_needs();
                return Ok(None);
            }
        }
        let born = self.birth_slime()?;
        self.tell_news(if born.is_some() {
            WorldNews::SlimeBorn
        } else {
            WorldNews::SlimeHemmed
        });
        Ok(born)
    }

    /// BN `src/character.cpp:10332`: when `SLIMESPAWNER` takes a single hit
    /// of `dam >= 10`, split off a friendly slime with probability
    /// `one_in((20 - dam).max(1))`.
    fn slime_on_damage(&mut self, dam: u16) -> Option<usize> {
        if !self.spawn_powers() || !self.has_mutation("SLIMESPAWNER") || dam < 10 {
            return None;
        }
        let odds = u64::from(20_u16.saturating_sub(dam).max(1));
        let mut rng = Random(
            self.elapsed_moves
                ^ (u64::from(dam) << 16)
                ^ (self.zombies.len() as u64).rotate_left(24)
                ^ (u64::from(self.hp) << 40)
                ^ 0x736c_696d_655f_6869,
        );
        if odds > 1 && rng.below(odds) != 0 {
            return None;
        }
        let born = self.birth_slime().ok().flatten();
        if born.is_some() {
            self.tell_news(WorldNews::SlimeTorn);
        }
        born
    }

    /// Queue a hit that can tear a slimespring off. It splits after the
    /// attacker is done, so that the birth cannot move the monsters that are
    /// being played.
    pub(in crate::world) fn note_slime_hit(&mut self, lost: u16) {
        if lost >= 10 && self.spawn_powers() && self.has_mutation("SLIMESPAWNER") {
            self.slime_hits.push(lost);
        }
    }

    /// Roll for each queued hit.
    pub(in crate::world) fn split_slimes(&mut self) {
        for lost in std::mem::take(&mut self.slime_hits) {
            if self.hp > 0 {
                self.slime_on_damage(lost);
            }
        }
    }

    /// BN `src/consumption.cpp:1308-1324`: when `SLIMESPAWNER` overeats
    /// (`max_kcal < stored_kcal + 4000 && thirst < 0`), split off a friendly
    /// slime, charge 400 kcal and 40 thirst, and add 5 pain.
    pub fn slime_on_overeat(
        &mut self,
        max_kcal: i32,
        stored_kcal: i32,
        thirst: i32,
    ) -> Option<usize> {
        if !self.spawn_powers()
            || !self.has_mutation("SLIMESPAWNER")
            || max_kcal >= stored_kcal.saturating_add(SLIME_OVEREAT_HEADROOM)
            || thirst >= 0
        {
            return None;
        }
        let slot = self.birth_slime().ok().flatten();
        if let Some(n) = &mut self.needs {
            n.charge_needs(SLIME_OVEREAT_KCAL, SLIME_THIRST, 0);
            if n.death.is_some() {
                self.die_from_needs();
                return slot;
            }
        }
        if self.injuries.is_some() {
            self.spell_pain(-SLIME_OVEREAT_PAIN);
        }
        slot
    }

    /// BN `M_FERTILE` (`Character::spores`): emit volume-50 noise and apply
    /// fungal effects on every adjacent tile around the survivor, reusing
    /// [`World::fungalize_monster`] for creatures.
    pub fn mutation_spores(&mut self) -> Result<()> {
        ensure!(
            self.spawn_powers()
                && self.hp > 0
                && (self.has_mutation("M_FERTILE") || self.has_mutation("M_PROVENANCE")),
            "spore mutation unavailable"
        );
        let p = self.player;
        self.noise(p, 50, self.elapsed_moves);
        let min_x = p.x.saturating_sub(1);
        let max_x =
            p.x.saturating_add(1)
                .min(self.map.width().saturating_sub(1));
        let min_y = p.y.saturating_sub(1);
        let max_y =
            p.y.saturating_add(1)
                .min(self.map.height().saturating_sub(1));
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let tile = Point { x, y };
                if tile == p {
                    continue;
                }
                let hit_monster = self.fungal_monsters_enabled() && self.fungalize_monster(tile);
                if !hit_monster
                    && self.environment.is_some()
                    && self.map.standing_cost(tile).is_some()
                {
                    let _ = self.lay_field(tile, FieldKind::FungalHaze, 1);
                }
            }
        }
        self.invalidate_visibility();
        Ok(())
    }

    /// BN `M_PROVENANCE`: release both spores and blossoms.
    pub fn mutation_provenance(&mut self) -> Result<()> {
        ensure!(
            self.spawn_powers() && self.hp > 0 && self.has_mutation("M_PROVENANCE"),
            "M_PROVENANCE unavailable"
        );
        self.mutation_spores()?;
        if self.environment.is_some() {
            self.mutation_bloom();
        }
        Ok(())
    }
}
