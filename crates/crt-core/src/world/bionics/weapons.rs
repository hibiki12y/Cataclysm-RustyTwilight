//! Combat weapon implants (`bio_laser`, `bio_railgun`, `bio_chain_lightning`,
//! `bio_flashbang`, `bio_shockwave`, `bio_cqb`). Every rule is strictly gated
//! on [`gates::SM_BIONIC_COMBAT`].

use anyhow::{ensure, Context, Result};

use super::super::{gates, World};
use crate::{
    catalog::{DamageType, DamageUnit, Flash},
    Item, ItemDefinition, Point,
};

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

    /// Damage a monster through its armor and the normal death pipeline, so
    /// lethal hits cleanly remove the monster.
    fn damage_monster_bionic(&mut self, slot: usize, units: &[DamageUnit]) -> bool {
        let Some(idx) = self.monster_index(slot) else {
            return false;
        };
        let mut blasts = crate::world::ranged::BlastQueue::default();
        let mut damage = 0_u32;
        let defenses = self.monster_defenses(&self.zombies[idx]);
        for &unit in units {
            let mut applied = unit;
            if let Some(stats) = &defenses {
                stats.mitigate(&mut applied);
            }
            damage += u32::from(applied.amount);
        }
        self.strike_as(
            idx,
            damage,
            crate::world::death::KillCredit::Survivor,
            &mut blasts,
        );
        blasts.resolve(self);
        true
    }

    /// Fire `bio_laser` or `bio_chain_lightning` at `target`: the built-in
    /// gun that the implant names, with bionic power as ammunition. The
    /// charge of chain lightning jumps on to monsters near the last one.
    pub(super) fn fire_bionic_weapon(&mut self, id: &str, target: Point) -> Result<BionicShot> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        let chain = id == "bio_chain_lightning";
        ensure!(chain || id == "bio_laser", "not a bionic weapon: {id}");
        let data = self.map.catalog();
        let gun = data
            .bionic(id)
            .and_then(|b| b.fake_item.as_deref())
            .and_then(|gun| data.item_kind(gun))
            .and_then(|gun| data.mounted_gun(gun))
            .map(|(_, gun)| gun)
            .context("unknown bionic gun")?;
        let (range, units) = gun.own_shot();
        ensure!(
            target != self.player && self.distance_to(self.player, target) <= range,
            "target is out of range"
        );
        ensure!(
            self.map.sees(self.player, target),
            "target is not in line of sight"
        );
        ensure!(
            self.zombies
                .iter()
                .any(|m| m.hp > 0 && m.position == target),
            "nothing to shoot at"
        );
        let cost = data.bionic(id).map_or(0, |b| u64::from(b.activation_j));
        self.pay_activation(id)?;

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
            if self.damage_monster_bionic(slot, &units) {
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
    pub(super) fn bionic_flashbang(&mut self) -> Result<()> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        self.pay_activation("bio_flashbang")?;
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
    pub(super) fn bionic_shockwave(&mut self) -> Result<usize> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        self.pay_activation("bio_shockwave")?;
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
                self.damage_monster_bionic(
                    slot,
                    &[DamageUnit {
                        kind: DamageType::Bash,
                        amount: SHOCKWAVE_WALL_DAMAGE,
                        penetration: 0,
                    }],
                );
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

    /// Whether `bio_railgun` accelerates a throw of this item (BN
    /// `src/ranged.cpp:1875`): iron or steel thrown by hand.
    pub(in crate::world) fn railgun_throws(&self, item: Item) -> bool {
        self.combat_bionics()
            && self.bionic_active("bio_railgun")
            && self.throw_assist().is_none()
            && self
                .item_definition(item)
                .is_some_and(|d| ["iron", "steel"].iter().any(|m| d.materials.contains(*m)))
    }

    /// How far a throw reaches. The railgun doubles it, up to BN's cap.
    pub(in crate::world) fn throw_reach(
        &self,
        item: Item,
        strength: u8,
        weight: u64,
        volume: u64,
    ) -> u16 {
        let range = ItemDefinition::throw_range_for(strength, weight, volume);
        if range == 0 || !self.railgun_throws(item) {
            return range;
        }
        let cap = u16::from(strength) * 3 + u16::from(self.cqb_skill("throw"));
        (range * 2).min(cap).max(1)
    }

    /// The level of a combat skill with the floor of `bio_cqb`.
    pub(in crate::world) fn cqb_skill(&self, skill: &str) -> u8 {
        self.bio_cqb_skill(skill, self.skill(skill))
    }
}
