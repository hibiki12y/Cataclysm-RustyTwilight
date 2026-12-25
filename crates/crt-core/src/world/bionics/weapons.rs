//! Combat weapon implants (`bio_laser`, `bio_railgun`, `bio_chain_lightning`,
//! `bio_flashbang`, `bio_shockwave`, `bio_cqb`). Every rule is strictly gated
//! on [`gates::SM_BIONIC_COMBAT`].

use anyhow::{ensure, Context, Result};

use super::super::{gates, World};
use crate::{
    catalog::{DamageType, DamageUnit, Flash},
    world::combat::{AttackReport, Combatant, Impact},
    BodyPart, Item, ItemDefinition, Point,
};

/// BN `BIO_CQB_LEVEL` (`src/character.cpp:7105`, `src/melee.cpp`).
const BIO_CQB_LEVEL: u8 = 5;

/// BN `bio_shockwave` parameters (`src/bionics.cpp:1017-1021`).
const SHOCKWAVE_RADIUS: u16 = 3;
const SHOCKWAVE_FORCE: u16 = 4;
const SHOCKWAVE_STUN_MOVES: u64 = 200;
/// BN `sw.dam_mult`: the damage for each square of force that a wall or a
/// body took away.
const SHOCKWAVE_DAMAGE: u16 = 8;
/// The parts that BN `game::knockback` tries on a person, one time in two
/// each. Hands share the arms here.
const SLAMMED: [BodyPart; 8] = [
    BodyPart::Head,
    BodyPart::ArmL,
    BodyPart::ArmR,
    BodyPart::ArmL,
    BodyPart::ArmR,
    BodyPart::Torso,
    BodyPart::LegL,
    BodyPart::LegR,
];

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
    pub(in crate::world) fn damage_monster_bionic(
        &mut self,
        slot: usize,
        units: &[DamageUnit],
    ) -> bool {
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

    /// A shot with the whole projectile rules (`ranged/implant.rs`).
    fn shoot_implant_gun(&mut self, id: &str, target: Point) -> Result<BionicShot> {
        let cost = self
            .map
            .catalog()
            .bionic(id)
            .map_or(0, |b| u64::from(b.activation_j));
        ensure!(self.bionic_power_j() >= cost, "insufficient bionic power");
        // Every refusal of the shot comes before it changes anything.
        let (hits, moves) = self.fire_implant_gun(id, target)?;
        self.pay_activation(id)?;
        if self.hp > 0 {
            self.advance_activity(moves)?;
        }
        Ok(BionicShot {
            power_spent_j: cost,
            hits,
            target,
        })
    }

    /// Aim the built-in gun of an implant, as with a gun in the hand.
    pub fn aim_bionic(&mut self, id: &str, target: Point) -> Result<()> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            matches!(id, "bio_laser" | "bio_chain_lightning") && self.has_bionic(id),
            "this implant has no gun to aim"
        );
        self.aim_implant_gun(id, target)
    }

    /// Fire `bio_laser` or `bio_chain_lightning` at `target`: the built-in
    /// gun that the implant names, with bionic power as ammunition. A game
    /// without the ranged rules deals the gun's damage without a roll.
    pub(super) fn fire_bionic_weapon(&mut self, id: &str, target: Point) -> Result<BionicShot> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        let chain = id == "bio_chain_lightning";
        ensure!(chain || id == "bio_laser", "not a bionic weapon: {id}");
        if self.ranged_enabled() {
            return self.shoot_implant_gun(id, target);
        }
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

    /// Trigger `bio_shockwave` (`src/bionics.cpp:1014-1025`,
    /// `explosion_funcs::shockwave`): push every monster and person within
    /// three squares four squares away, stun them, and hurt those that a wall
    /// or a body stops. The survivor is never pushed.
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
        let mut people: Vec<u32> = self
            .npcs()
            .filter(|n| {
                n.alive()
                    && n.zone == self.active_zone()
                    && chebyshev(n.position, origin) <= SHOCKWAVE_RADIUS
            })
            .map(|n| n.id)
            .collect();
        people.sort_unstable();

        let mut pushed = 0_usize;
        for slot in victims {
            let Some((pos, def)) = self
                .zombies
                .iter()
                .find(|m| m.spawn_index == slot)
                .map(|m| {
                    (
                        m.position,
                        m.definition.or_else(|| self.monster_definition(m.kind)),
                    )
                })
            else {
                continue;
            };
            let Some((to, left)) = self.pushed_to(origin, pos, def) else {
                continue;
            };
            if let Some(m) = self.zombies.iter_mut().find(|m| m.spawn_index == slot) {
                if to != pos {
                    m.position = to;
                    pushed += 1;
                }
                let stun = SHOCKWAVE_STUN_MOVES + u64::from(left) * 100;
                m.timers.stunned_until = m.stunned_until().max(now + stun);
            }
            if left > 0 {
                self.damage_monster_bionic(
                    slot,
                    &[DamageUnit {
                        kind: DamageType::Bash,
                        amount: SHOCKWAVE_DAMAGE * left,
                        penetration: 0,
                    }],
                );
            }
        }
        for id in people {
            pushed += usize::from(self.shockwave_person(id, origin));
        }
        self.advance_activity(100)?;
        Ok(pushed)
    }

    /// Where the wave sends a body at `pos`, and the squares of force that
    /// are left when something stops it.
    fn pushed_to(
        &self,
        origin: Point,
        pos: Point,
        def: Option<&crate::MonsterDefinition>,
    ) -> Option<(Point, u16)> {
        let dx = (i32::from(pos.x) - i32::from(origin.x)).signum();
        let dy = (i32::from(pos.y) - i32::from(origin.y)).signum();
        if dx == 0 && dy == 0 {
            return None;
        }
        let mut cur = pos;
        for step in 0..SHOCKWAVE_FORCE {
            let next = u16::try_from(i32::from(cur.x) + dx)
                .ok()
                .zip(u16::try_from(i32::from(cur.y) + dy).ok())
                .map(|(x, y)| Point { x, y })
                .filter(|&next| {
                    self.can_monster_stand(def, next)
                        && next != origin
                        && self.npc_at(next).is_none()
                        && !self.zombies.iter().any(|m| m.hp > 0 && m.position == next)
                });
            let Some(next) = next else {
                return Some((cur, SHOCKWAVE_FORCE - step));
            };
            cur = next;
        }
        Some((cur, 0))
    }

    /// The wave on a resident. A passenger stays in the seat.
    fn shockwave_person(&mut self, id: u32, origin: Point) -> bool {
        let Some(pos) = self.npc(id).map(|n| n.position) else {
            return false;
        };
        if self.vehicle_at(pos).is_some() {
            return false;
        }
        let Some((to, left)) = self.pushed_to(origin, pos, None) else {
            return false;
        };
        if to != pos {
            self.npc_mut(id).position = to;
            self.enter_resident_web(id);
        }
        if left > 0 {
            self.anger(id);
            for part in SLAMMED {
                if self.implant_roll(2) != 0 || !self.npc(id).is_some_and(|n| n.alive()) {
                    continue;
                }
                let units = [DamageUnit {
                    kind: DamageType::Bash,
                    amount: SHOCKWAVE_DAMAGE * left,
                    penetration: 0,
                }];
                let mut report = AttackReport::landed(Combatant::Player, Combatant::Resident(id));
                report.part = Some(part);
                self.hit_resident(id, report, Impact::ordinary(&units));
            }
            if let Some(name) = self.npc(id).filter(|n| !n.alive()).map(|n| n.name.clone()) {
                self.happened(crate::Happening::KillPerson { name });
                self.notify_npc_killed();
                self.release_dead_riders();
            }
        }
        to != pos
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
