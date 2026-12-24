//! Combat weapon implants (`bio_laser`, `bio_railgun`, `bio_chain_lightning`,
//! `bio_flashbang`, `bio_shockwave`, `bio_cqb`). Every rule is strictly gated
//! on [`gates::SM_BIONIC_COMBAT`].

use anyhow::{ensure, Result};

use super::super::{gates, World};
use crate::{catalog::Flash, Point};

/// Power costs matching `data/json/bionics.json`.
pub(super) const LASER_COST_J: u64 = 10_000;
pub(super) const RAILGUN_COST_J: u64 = 1_000;
pub(super) const LIGHTNING_COST_J: u64 = 50_000;
pub(super) const FLASHBANG_COST_J: u64 = 10_000;
pub(super) const SHOCKWAVE_COST_J: u64 = 250_000;
const CQB_MIN_POWER_J: u64 = 20;

/// BN `BIO_CQB_LEVEL` (`src/character.cpp:7105`, `src/melee.cpp`).
const BIO_CQB_LEVEL: u8 = 5;

/// BN `bio_shockwave` parameters (`src/bionics.cpp:1017-1021`).
const SHOCKWAVE_RADIUS: u16 = 3;
const SHOCKWAVE_FORCE: u16 = 4;
const SHOCKWAVE_STUN_MOVES: u64 = 200;
const SHOCKWAVE_WALL_DAMAGE: u16 = 8;

/// BN `bio_chain_lightning` jump range.
const CHAIN_RANGE: u16 = 4;

/// Weapon/active combat implants handled by this module.
const WEAPON_ONCE: &[&str] = &[
    "bio_laser",
    "bio_chain_lightning",
    "bio_flashbang",
    "bio_shockwave",
];
const WEAPON_SWITCHES: &[&str] = &["bio_railgun", "bio_cqb"];

pub(super) fn supported_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_COMBAT))
        && (WEAPON_ONCE.contains(&id) || WEAPON_SWITCHES.contains(&id))
}

pub(super) fn switch_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_COMBAT)) && WEAPON_SWITCHES.contains(&id)
}

/// Summary of a fired bionic weapon shot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BionicShot {
    pub power_spent_j: u64,
    pub hits: usize,
    pub target: Point,
}

fn chebyshev(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// Whether combat bionic rules are active in this campaign.
    pub(in crate::world) fn combat_bionics(&self) -> bool {
        self.in_wave(gates::SM_BIONIC_COMBAT) && self.bionics.is_some()
    }

    /// Apply bionic damage to a monster slot through the normal death pipeline
    /// so lethal hits cleanly remove the monster (never leaving 0-HP entries).
    fn damage_monster_bionic(&mut self, slot: usize, damage: u16) -> bool {
        let Some(idx) = self.monster_index(slot) else {
            return false;
        };
        let mut blasts = crate::world::ranged::BlastQueue::default();
        self.strike_as(
            idx,
            u32::from(damage),
            crate::world::death::KillCredit::Survivor,
            &mut blasts,
        );
        blasts.resolve(self);
        true
    }

    /// Fire `bio_laser`, `bio_railgun`, or `bio_chain_lightning` at `target`,
    /// spending bionic power as ammunition.
    pub fn fire_bionic_weapon(&mut self, id: &str, target: Point) -> Result<BionicShot> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(self.has_bionic(id), "bionic is not installed: {id}");
        ensure!(
            self.map.sees(self.player, target),
            "target is not in line of sight"
        );
        let (cost, damage, chain) = match id {
            "bio_laser" => (LASER_COST_J, 20_u16, false),
            "bio_railgun" => (RAILGUN_COST_J, 12_u16, false),
            "bio_chain_lightning" => (LIGHTNING_COST_J, 24_u16, true),
            _ => anyhow::bail!("not a bionic weapon: {id}"),
        };
        let have = self.bionic_power_j();
        ensure!(have >= cost, "insufficient bionic power");
        if let Some(b) = &mut self.bionics {
            b.power = b.power.saturating_sub(cost);
        }

        let mut hit_slots = Vec::new();
        let mut cursor = target;
        let max_jumps = if chain { 4_usize } else { 1_usize };
        for _ in 0..max_jumps {
            let next = self
                .zombies
                .iter()
                .filter(|m| m.hp > 0 && !hit_slots.contains(&m.spawn_index))
                .filter(|m| {
                    if hit_slots.is_empty() {
                        m.position == cursor
                    } else {
                        chebyshev(m.position, cursor) <= CHAIN_RANGE
                            && self.map.sees(cursor, m.position)
                    }
                })
                .min_by_key(|m| (chebyshev(m.position, cursor), m.spawn_index))
                .map(|m| (m.spawn_index, m.position));
            let Some((slot, pos)) = next else {
                break;
            };
            hit_slots.push(slot);
            cursor = pos;
        }
        let mut hits = 0_usize;
        for slot in hit_slots {
            if self.damage_monster_bionic(slot, damage) {
                hits += 1;
            }
        }
        self.advance_activity(100)?;
        Ok(BionicShot {
            power_spent_j: cost,
            hits,
            target,
        })
    }

    /// Trigger `bio_flashbang` at the survivor's square (100 moves), reusing
    /// C02's `World::flashbang` with `spares_survivor: true`.
    pub fn bionic_flashbang(&mut self) -> Result<()> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            self.has_bionic("bio_flashbang"),
            "bio_flashbang is not installed"
        );
        ensure!(
            self.bionic_power_j() >= FLASHBANG_COST_J,
            "insufficient bionic power"
        );
        if let Some(b) = &mut self.bionics {
            b.power = b.power.saturating_sub(FLASHBANG_COST_J);
        }
        let now = self.elapsed_moves.saturating_add(100);
        let salt = now ^ 0x666c_6173_6862_616e;
        self.flashbang(
            self.player,
            Flash {
                spares_survivor: true,
            },
            salt,
            now,
        );
        self.advance_activity(100)?;
        Ok(())
    }

    /// Trigger `bio_shockwave` (`src/bionics.cpp:1014-1025`): knocks back
    /// living monsters within radius 3 up to 4 tiles away from the survivor,
    /// deals collision damage against impassable terrain, and stuns them.
    pub fn bionic_shockwave(&mut self) -> Result<usize> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            self.has_bionic("bio_shockwave"),
            "bio_shockwave is not installed"
        );
        ensure!(
            self.bionic_power_j() >= SHOCKWAVE_COST_J,
            "insufficient bionic power"
        );
        if let Some(b) = &mut self.bionics {
            b.power = b.power.saturating_sub(SHOCKWAVE_COST_J);
        }
        let now = self.elapsed_moves.saturating_add(100);
        let origin = self.player;

        let mut victims: Vec<usize> = self
            .zombies
            .iter()
            .filter(|m| m.hp > 0 && chebyshev(m.position, origin) <= SHOCKWAVE_RADIUS)
            .map(|m| m.spawn_index)
            .collect();
        victims.sort_unstable();

        let mut pushed = 0_usize;
        for slot in victims {
            let Some(pos) = self
                .zombies
                .iter()
                .find(|m| m.spawn_index == slot)
                .map(|m| m.position)
            else {
                continue;
            };
            let dx = (i32::from(pos.x) - i32::from(origin.x)).signum();
            let dy = (i32::from(pos.y) - i32::from(origin.y)).signum();
            if dx == 0 && dy == 0 {
                continue;
            }
            let mut cur = pos;
            let mut slammed = false;
            for _ in 0..SHOCKWAVE_FORCE {
                let nx = i32::from(cur.x) + dx;
                let ny = i32::from(cur.y) + dy;
                if nx < 0 || ny < 0 {
                    slammed = true;
                    break;
                }
                let next = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                let open = self.map.at(next).is_some_and(|c| c.move_cost().is_some());
                let occupied = next == origin
                    || self.npc_at(next).is_some()
                    || self.vehicle_at(next).is_some()
                    || self.zombies.iter().any(|m| m.hp > 0 && m.position == next);
                if !open || occupied {
                    slammed = true;
                    break;
                }
                cur = next;
            }
            if let Some(m) = self.zombies.iter_mut().find(|m| m.spawn_index == slot) {
                if cur != pos {
                    m.position = cur;
                    pushed += 1;
                }
                m.timers.stunned_until = m.stunned_until().max(now + SHOCKWAVE_STUN_MOVES);
            }
            if slammed {
                self.damage_monster_bionic(slot, SHOCKWAVE_WALL_DAMAGE);
            }
        }
        self.advance_activity(100)?;
        Ok(pushed)
    }

    /// BN `bio_cqb` melee skill override: while active, raises melee/unarmed/
    /// weapon/dodge skills to at least `BIO_CQB_LEVEL` (5).
    pub fn bio_cqb_skill(&self, skill: &str, base: u8) -> u8 {
        if self.combat_bionics()
            && self.bionic_active("bio_cqb")
            && matches!(
                skill,
                "melee" | "unarmed" | "bashing" | "cutting" | "stabbing" | "dodge"
            )
        {
            base.max(BIO_CQB_LEVEL)
        } else {
            base
        }
    }

    /// Turn off `bio_cqb` automatically when power drops below its upkeep.
    pub fn tick_bio_cqb(&mut self) {
        if !self.combat_bionics() || !self.bionic_active("bio_cqb") {
            return;
        }
        if self.bionic_power_j() < CQB_MIN_POWER_J {
            if let Some(b) = &mut self.bionics {
                b.active.remove("bio_cqb");
            }
        }
    }
}
