//! A friend is never struck by a step. BN `avatar_action::move` refuses one
//! that cannot be moved, and `game::place_player` lets any other change
//! places with the survivor, or lets a rider push it aside.
use super::{Monster, World};
use crate::{
    world::{
        gates,
        news::{FriendMove, FriendNews},
        WorldNews,
    },
    Direction, MonsterAttitude, Point, MOVES_PER_TURN,
};
use anyhow::{Context, Result};

impl<'a> World<'a> {
    /// Whether a step into this neighbor of the survivor leaves it unharmed.
    /// This has no gate: a blow at a friend was never a rule. Only saves from
    /// before the first friends replay their steps.
    pub fn befriended(&self, m: &Monster<'_>) -> bool {
        m.on_survivors_side()
            || m.bn_pet_effect()
            || m.attitude_at_distance(1, false) == MonsterAttitude::Friend
    }

    /// BN `monster::move_to` takes the price without a look at the moves that
    /// are left, so the friend can owe a part. The rules of an older game have
    /// no place for that debt in a save. There it pays what it has.
    fn pay_for_room(&mut self, index: usize, cost: u32) {
        let owes = self.in_wave(gates::COMBAT_MONSTER_GAIT);
        let friend = &mut self.zombies[index];
        if owes {
            friend.push_moves(cost);
        } else {
            friend.credit = friend
                .credit
                .saturating_sub(u64::from(cost) * u64::from(MOVES_PER_TURN));
        }
    }

    fn moved_aside(&self, m: &Monster<'_>, how: FriendMove) -> WorldNews {
        WorldNews::Friend(FriendNews {
            id: m.kind.id().to_owned(),
            name: self.pet_display_name(m).map(str::to_owned),
            how,
        })
    }

    /// The friend that BN never displaces: it cannot move, it is in a harness
    /// or somebody rides it. A step there costs nothing.
    pub fn fixed_friend(&self, dir: Direction) -> Option<&Monster<'a>> {
        let at = self.player.neighbor(dir)?;
        self.zombies.iter().find(|m| {
            m.position == at
                && self.befriended(m)
                && (self.gait_flag(m, "IMMOBILE")
                    || self.harnessed_in_place(m.spawn_index)
                    || self.ridden_slot() == Some(m.spawn_index))
        })
    }

    /// The price of the friend's step to `to`, or None if it stays. As in BN
    /// `monster::can_move_to` most animals walk into a trap: only a creature
    /// with PATH_AVOID_DANGER_2 looks for one, known or not.
    fn gives_way(&self, m: &Monster<'_>, to: Point) -> Option<u32> {
        if self.gait_flag(m, "STATIONARY") {
            return None;
        }
        self.gait_cost(m, m.position, to, self.elapsed_moves)
            .filter(|&cost| cost > 0)
    }

    /// Clear `target` for the step of the survivor. False if a friend stays
    /// there. BN has taken the moves of the step by then.
    pub(in crate::world) fn displace_friend(&mut self, target: Point) -> bool {
        let Some(index) = self.zombies.iter().position(|m| m.position == target) else {
            return true;
        };
        let riding = self.is_riding();
        let friend = &self.zombies[index];
        let (slot, id) = (friend.spawn_index, friend.kind.id().to_owned());
        let mut open: Vec<(Point, u32)> = if riding {
            self.nearby_squares(target, 1)
                .filter(|&p| self.free_square(p))
                .filter_map(|p| Some((p, self.gives_way(friend, p)?)))
                .collect()
        } else {
            let cost = self.gives_way(friend, self.player);
            cost.map(|cost| (self.player, cost)).into_iter().collect()
        };
        let choice = match open.len() {
            0 => None,
            1 => open.pop(),
            n => Some(open.swap_remove(self.combat.below(n as u64) as usize)),
        };
        let (well, badly) = if riding {
            (FriendMove::Pushed, FriendMove::Hemmed)
        } else {
            (FriendMove::Displaced, FriendMove::Stuck)
        };
        let (well, badly) = (
            self.moved_aside(friend, well),
            self.moved_aside(friend, badly),
        );
        let moved = choice.is_some_and(|(to, cost)| {
            if !self.lua_allow_monster_move(slot, &id, target, to, false) {
                return false;
            }
            self.pay_for_room(index, cost);
            self.arrive_monster(index, to, self.elapsed_moves);
            self.invalidate_visibility();
            // Unknown ground can throw it back.
            !self.zombies.iter().any(|m| m.position == target)
        });
        self.tell_news(if moved { well } else { badly });
        moved
    }

    /// The friend on the landing square of a step over a border, if it can
    /// come here in exchange. A rider has to go around.
    fn edge_friend(&self, id: &str, at: Point) -> Option<(usize, u32)> {
        let area = self.zones.parked.get(id)?;
        let index = area.monsters.iter().position(|m| m.position == at)?;
        let m = &area.monsters[index];
        let held = ["IMMOBILE", "STATIONARY"]
            .iter()
            .any(|flag| self.gait_flag(m, flag));
        let wanted = area
            .map
            .assignment
            .as_ref()
            .is_some_and(|a| a.targets.contains(&m.spawn_index));
        if held
            || wanted
            || !self.befriended(m)
            || self.is_riding()
            || !self.may_change_map(id, m)
            || self.vehicle_at(self.player).is_some()
            || !self.stands_on(m, self.player, true)
        {
            return None;
        }
        let cost = m.push_cost(area.map.at(at)?, self.map.at(self.player)?)?;
        (cost > 0).then_some((index, cost))
    }

    /// The friend that stands on the landing square of this step over a border
    /// and does not make room, and whether it is one that never could.
    pub fn edge_friend_in_the_way(&self, dir: Direction) -> Option<(&Monster<'a>, bool)> {
        let (id, at) = self
            .scenario_neighbor(dir)
            .or_else(|| self.native_neighbor(dir))?;
        let area = self.zones.parked.get(&id)?;
        let m = area.monsters.iter().find(|m| m.position == at)?;
        (self.befriended(m) && !self.edge_friend_yields(&id, at))
            .then(|| (m, self.gait_flag(m, "IMMOBILE")))
    }

    pub(in crate::world) fn edge_friend_yields(&self, id: &str, at: Point) -> bool {
        self.edge_friend(id, at).is_some()
    }

    /// Bring the friend on the landing square to the survivor, who leaves for
    /// that square at once.
    pub(in crate::world) fn trade_over_edge(&mut self, id: &str, at: Point) {
        let Some((index, cost)) = self.edge_friend(id, at) else {
            return;
        };
        let slot = self.zones.parked[id].monsters[index].spawn_index;
        let index = self.bring_monster_here(id, slot, self.player);
        self.pay_for_room(index, cost);
        let news = self.moved_aside(&self.zombies[index], FriendMove::Displaced);
        self.tell_news(news);
        self.on_monster_trap(index, self.elapsed_moves);
    }

    /// A parked area keeps a vacant square for the return of the survivor.
    /// The friend that made room stands on it now.
    pub(in crate::world) fn vacate_return_square(&mut self, id: &str) -> Result<()> {
        let area = &self.zones.parked[id];
        let at = area.player;
        if area.monsters.iter().any(|m| m.position == at) {
            let free = self.vacant_square(id, at).context("no room to return")?;
            let area = self.zones.parked.get_mut(id).expect("left area");
            std::sync::Arc::make_mut(area).player = free;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
