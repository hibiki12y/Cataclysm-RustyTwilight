//! The two cooperative movement choices in BN's game::npc_menu. Both use
//! the same terrain, movement effects and clocks as an ordinary step.

use super::{Duty, Npc, RestView, World};
use crate::{Action, Direction, Outcome, Point};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

impl World<'_> {
    /// Followers on an escort mission can walk with us without being allies.
    pub fn is_player_ally(&self, id: u32) -> bool {
        self.npc(id).is_some_and(|npc| self.is_ally(npc))
    }

    pub(in crate::world) fn can_move_aside(&self, npc: &Npc) -> bool {
        !self.is_left_body(npc.id)
            && !self.is_hallu_npc(npc.id)
            && !self.is_vehicle_passenger(npc.id)
            && !matches!(
                self.companion_rest(npc.id),
                Some(RestView::Lying | RestView::Asleep)
            )
            && !self.resident_effects(npc.id).iter().any(|effect| {
                matches!(effect.id, "sleep" | "lying_down" | "npc_suspend" | "riding")
            })
    }

    fn adjacent_ally(&self, id: u32) -> Option<(Point, Direction)> {
        let npc = self.npc(id)?;
        let target = npc.position;
        let dir = Direction::ALL
            .into_iter()
            .find(|&dir| self.player.neighbor(dir) == Some(target))?;
        (self.hp > 0
            && self.orders_enabled()
            && !self.is_riding()
            && npc.zone == self.active_zone()
            && self.is_ally(npc)
            && self.can_move_aside(npc)
            && self.can_see(target)
            && !self.vehicle_wall(self.player, target))
        .then_some((target, dir))
    }

    /// A request is valid even if the ally has nowhere to go.
    pub fn can_push_resident(&self, id: u32) -> bool {
        self.adjacent_ally(id).is_some()
    }

    fn swap_direction(&self, id: u32) -> Option<Direction> {
        let (target, dir) = self.adjacent_ally(id)?;
        (self.boarded_vehicle().is_none()
            && self.vehicle_grab().is_none()
            && self.held_furniture().is_none()
            && self.rc_controller().is_none()
            && !self.swimming()
            && !self.grabbed()
            && !self.knocked_down()
            && self.webbed() == 0
            && !self.mutation_powered("SHELL2")
            && !self.nyctophobia_blocks_move(target, self.running)
            && self.ramp_exit(target).is_none()
            && self.walk_cost(self.player, target).is_some()
            && self.walk_cost(target, self.player).is_some()
            && !self
                .map
                .at(self.player)
                .is_some_and(|cell| cell.terrain.flags.contains("DEEP_WATER")))
        .then_some(dir)
    }

    /// Both actors need a valid foothold. Never exchange maps or move a seat.
    pub fn can_swap_resident(&self, id: u32) -> bool {
        self.swap_direction(id).is_some()
    }

    /// Ask the survivor for confirmation before swapping onto a visible hazard.
    pub fn resident_swap_danger(&self, id: u32) -> bool {
        self.swap_direction(id)
            .and_then(|dir| self.player.neighbor(dir))
            .is_some_and(|target| self.dangerous_walk(target))
    }

    /// A follower displaced onto the square assigned by Go has reached the
    /// destination. Keeping Follow there would make the saved order invalid.
    fn reached_post(&mut self, id: u32) {
        if self
            .npc(id)
            .is_some_and(|n| n.duty == Duty::Follow && self.companion_place(id) == Some(n.position))
        {
            self.npc_mut(id).duty = Duty::Guard;
        }
    }

    /// The caller has confirmed a dangerous destination. Walk into the ally's
    /// square so normal stamina, trap damage, field contact and vision apply.
    pub fn swap_resident(&mut self, id: u32) -> Result<()> {
        let dir = self
            .swap_direction(id)
            .context("cannot swap places with this resident")?;
        let extra = self.elapsed_cost(200);
        let mut next = self.clone();
        ensure!(
            next.apply(Action::Step(dir)) == Outcome::Moved,
            "cannot walk to this resident"
        );
        next.reached_post(id);
        if next.hp > 0 {
            next.advance_after(extra)?;
        }
        *self = next;
        Ok(())
    }

    /// BN npc::move_away_from ranks one-square steps by Manhattan distance
    /// from the person asking for room divided by the combined movement cost.
    fn resident_push_destination(
        &mut self,
        from: Point,
        away: Point,
        blocked: &BTreeSet<Point>,
    ) -> Option<Point> {
        let mut choice = None;
        let mut best = 0;
        let mut ties = 0;
        for dir in Direction::ALL {
            let Some(to) = from.neighbor(dir) else {
                continue;
            };
            let Some(cost) = self.walk_cost(from, to).filter(|&cost| cost > 0) else {
                continue;
            };
            if blocked.contains(&to) || self.dangerous_walk(to) {
                continue;
            }
            let open = match self.npc_at(to) {
                Some(other) => !other.hostile && self.can_move_aside(other),
                None => self.npc_can_enter(to),
            };
            if !open {
                continue;
            }
            let distance = u32::from(to.x.abs_diff(away.x)) + u32::from(to.y.abs_diff(away.y));
            let score = distance * 1000 / cost;
            if score > best || choice.is_none() {
                choice = Some(to);
                best = score;
                ties = 1;
            } else if score == best {
                ties += 1;
                if self.combat.below(ties) == 0 {
                    choice = Some(to);
                }
            }
        }
        choice
    }

    /// In a corridor BN lets an awake, non-hostile NPC ask the next person
    /// to make room. Visit each square at most once and move the last person
    /// first. A blocked line never stacks two residents or attacks anyone.
    fn move_aside(&mut self, mut id: u32, mut from: Point) {
        let mut blocked = BTreeSet::from([self.player]);
        let mut steps = Vec::new();
        let mut away = self.player;
        while blocked.insert(from) {
            let Some(to) = self.resident_push_destination(from, away, &blocked) else {
                return;
            };
            steps.push((id, from, to));
            let Some(other) = self.npc_at(to) else {
                break;
            };
            // Movement effects can consume the attempt before any contact.
            if self.npc(id).is_some_and(|n| n.webbed > 0)
                || self
                    .resident_ails(id)
                    .contains_key(&super::ResidentAil::Stunned)
            {
                break;
            }
            id = other.id;
            away = from;
            from = to;
        }
        for (id, from, to) in steps.into_iter().rev() {
            self.move_resident(id, from, to, true);
            self.reached_post(id);
            if self.npc(id).is_some_and(|n| n.position == from) {
                break;
            }
        }
    }

    /// The ally pays for any attempted step. The survivor spends twenty moves
    /// even when blocked. The result describes that step, before other turns.
    pub fn push_resident(&mut self, id: u32) -> Result<bool> {
        let (from, _) = self
            .adjacent_ally(id)
            .context("cannot push this resident")?;
        let elapsed = self.elapsed_cost(20);
        self.move_aside(id, from);
        let moved = self.npc(id).is_some_and(|n| n.position != from);
        self.invalidate_visibility();
        self.advance_time(elapsed)?;
        Ok(moved)
    }
}

#[cfg(test)]
mod tests;
