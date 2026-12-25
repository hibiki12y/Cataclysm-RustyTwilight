//! The survivor attacks or disarms a resident, as the attack and disarm
//! entries of BN `game::npc_menu`. The caller asks "You may be attacked!"
//! first. Either way the resident turns against the survivor
//! (`npc::on_attacked`).
use super::World;
use crate::{
    gates::NPC_AGGRESSION, random::Random, Action, Combatant, Direction, HitResult, Outcome, Point,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

/// How an attempt to disarm ended, as BN `avatar_funcs::try_disarm_npc`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disarm {
    /// The lunge missed the dodge of the resident.
    Missed,
    /// Empty hands took the weapon and hold it now.
    Taken,
    /// The weapon fell beside the resident.
    Dropped,
    /// The resident kept hold of it.
    Held,
}

/// BN `dice`.
fn dice(rolls: &mut Random, count: u32, sides: i32) -> i32 {
    let sides = sides.max(1) as u64;
    (0..count).map(|_| 1 + rolls.below(sides) as i32).sum()
}

impl World<'_> {
    /// The direction of a resident who is close enough to touch.
    fn touching(&self, id: u32) -> Result<(Point, Direction)> {
        ensure!(
            self.in_wave(NPC_AGGRESSION),
            "attacking residents requires a newer rule wave"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        let npc = self.npc(id).context("unknown resident")?;
        ensure!(npc.alive(), "resident is already dead");
        ensure!(npc.zone == self.active_zone(), "move closer to interact");
        let at = npc.position;
        let direction = Direction::ALL
            .into_iter()
            .find(|d| self.player.neighbor(*d) == Some(at))
            .context("move closer to interact")?;
        Ok((at, direction))
    }

    pub(super) fn resident_perception(&self, id: u32) -> u16 {
        self.grip_of(id).1.try_into().unwrap_or(8)
    }

    /// Strength, perception and melee skill of the resident who holds on.
    fn grip_of(&self, id: u32) -> (i32, i32, i32) {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return (8, 8, 0);
        };
        let seed = c.teacher_seed.unwrap_or(0);
        let levels: BTreeMap<&str, u8> = c
            .skill_levels(npc, seed)
            .into_iter()
            .flatten()
            .map(|(skill, _, level)| (skill, level))
            .collect();
        let perception = c
            .data
            .templates()
            .get(&npc.template)
            .and_then(|t| c.data.classes().get(&t.class))
            .map_or(8, |k| k.instructor.stats(seed, id).1);
        (
            i32::from(npc.strength),
            i32::from(perception),
            i32::from(levels.get("melee").copied().unwrap_or(0)),
        )
    }

    /// Whether this resident stands where an attack or a grab can reach.
    pub fn can_accost(&self, id: u32) -> bool {
        self.touching(id).is_ok()
    }

    /// Whether there is a weapon to take from a resident who is not an ally.
    pub fn can_disarm(&self, id: u32) -> bool {
        self.combat_enabled()
            && self.touching(id).is_ok()
            && self.npc(id).is_some_and(|n| {
                !self.is_ally(n) && n.gear.as_ref().is_some_and(|g| g.weapon.is_some())
            })
    }

    /// One melee attack on a resident who may still be friendly, through the
    /// same blow as on a hostile one. A refusal changes nothing.
    pub fn attack_resident(&mut self, id: u32) -> Result<Outcome> {
        let (_, direction) = self.touching(id)?;
        let mut next = self.clone();
        next.anger(id);
        let outcome = next.apply(Action::Step(direction));
        ensure!(outcome != Outcome::Blocked, "you cannot attack from here");
        *self = next;
        Ok(outcome)
    }

    /// Grab or strike the weapon of a resident. The roll, the cost in moves
    /// and the anger are those of BN.
    pub fn disarm_resident(&mut self, id: u32) -> Result<Disarm> {
        let (at, _) = self.touching(id)?;
        ensure!(self.combat_enabled(), "combat is not enabled");
        let npc = self.npc(id).context("unknown resident")?;
        ensure!(!self.is_ally(npc), "you do not disarm your own companion");
        let item = npc
            .gear
            .as_ref()
            .and_then(|g| g.weapon)
            .context("they hold no weapon")?;
        let faction = npc.faction.clone();
        let kind = self.cargo_item(item).context("unknown weapon")?.kind;
        let now = self.elapsed_moves;
        let survivor = self.spell_survivor().context("no survivor")?;
        let (strength, dexterity) = (i32::from(survivor.strength), i32::from(survivor.dexterity));
        let melee = i32::from(self.skill("melee"));
        let unarmed = i32::from(self.skill("unarmed"));
        let (their_strength, their_perception, their_melee) = self.grip_of(id);
        let their_dexterity = self.resident_dexterity(id);
        let empty = self.weapon().is_none();
        let accuracy = self.grab_accuracy(kind, now);
        let swing = self.attack_cost();
        let stumble = self.stumble_cost();

        let rolls = &mut self.combat_state().rolls;
        let mut mine = dice(rolls, 3, 2 * strength + dexterity) + dice(rolls, 3, melee);
        let theirs = dice(rolls, 3, 2 * their_strength + their_dexterity)
            + dice(rolls, 3, their_perception)
            + dice(rolls, 3, their_melee);
        let attack = crate::world::combat::hit_roll(rolls, accuracy) as i32;
        let size = self.mounts.map_or(0, |_| self.rider_size().0);
        let hit = self.face(id, Combatant::Player, attack, size, now).result == HitResult::Hit;
        // A weapon that the survivor cannot wield stays on the floor.
        let held = self.cargo_item(item).context("unknown weapon")?;
        let wieldable = self.weapon_stats(kind).is_some() && !self.incompatible_gear(held);
        let (result, moves) = if !hit {
            (Disarm::Missed, 100 + stumble + swing)
        } else if empty {
            mine += dice(&mut self.combat_state().rolls, 3, unarmed);
            if mine >= theirs && wieldable {
                (Disarm::Taken, 100)
            } else if mine >= theirs / 2 {
                (Disarm::Dropped, 100)
            } else {
                (Disarm::Held, 100)
            }
        } else if mine >= theirs {
            (Disarm::Dropped, 100 + swing)
        } else {
            (Disarm::Held, 100 + swing)
        };
        match result {
            Disarm::Missed | Disarm::Held => {}
            Disarm::Taken => {
                self.drop_resident_weapon(id, at);
                self.mark_resident_goods(&faction, item);
                let held = self.instance(item).context("lost weapon")?;
                self.items.isolate(item);
                self.items.equip_weapon(Some(item));
                self.collect(held);
            }
            Disarm::Dropped => {
                let rolls = &mut self.combat_state().rolls;
                let mut step = || rolls.below(3) as i32 - 1;
                let (x, y) = (i32::from(at.x) + step(), i32::from(at.y) + step());
                let near = u16::try_from(x)
                    .ok()
                    .zip(u16::try_from(y).ok())
                    .map(|(x, y)| Point { x, y })
                    .filter(|&p| self.can_drop_at(p));
                self.drop_resident_weapon(id, near.unwrap_or(at));
                self.mark_resident_goods(&faction, item);
            }
        }
        self.anger(id);
        self.invalidate_visibility();
        let cost = self.elapsed_cost(moves);
        self.advance_time(cost)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
