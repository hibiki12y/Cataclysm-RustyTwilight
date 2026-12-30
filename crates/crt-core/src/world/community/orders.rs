//! Companion rules, orders, walking to ordered squares/posts, and sleep (N09).

mod rest;
#[cfg(test)]
mod tests;

use super::super::{gates, sleep::spot, vehicles::Walker};
use super::body::{Aim, AllyRule, Engagement, PickupRule, Rules};
use super::features::{Actor, Case, Feature, Turn};
use super::{distance, events::Phase, Duty, Npc, World};
use crate::{Point, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(super) const WAVE: u16 = gates::NPC_ORDERS;
const TALK_DISTANCE: u16 = 24;
const SLEEP_SEARCH_RADIUS: u16 = 6;
const DOOR_AVOID_RADIUS: u16 = 30;
const SHOUT_COST: u32 = MOVES_PER_TURN;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Orders {
    /// With `Duty::Follow` the square to go to; with `Duty::Guard` the post.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) place: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) rest: Option<Rest>,
}

impl Orders {
    pub(super) fn is_empty(&self) -> bool {
        self.place.is_none() && self.rest.is_none()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Rest {
    Seeking(Point),
    Lying { retry: u64 },
    Asleep,
}

/// Public view of a companion's sleep state for the client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestView {
    Seeking(Point),
    Lying,
    Asleep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleEdit {
    Engagement(Engagement),
    Aim(Aim),
    Reserve(u8),
    Recharge(u8),
    Toggle(AllyRule),
    Force(AllyRule, bool),
    ClearOverrides,
    CopyFrom(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Who {
    One(u32),
    Everyone,
    /// BN's chat commands address the nearby travelling party, not posted guards.
    Followers,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Order {
    Go(Point),
    Guard,
    Follow,
    Danger,
    AsYouWere,
    Awake,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrderRefusal {
    NobodyHears,
    NotYours,
    Asleep,
    Aboard,
    Unreachable,
    UnknownRule,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandReport {
    pub heard: Vec<u32>,
    /// Followers skipped by `Who::Everyone` + `Order::Guard` because they
    /// still need an individual escort-stop history step.
    pub skipped: usize,
}

pub(super) const ORDERS: Feature = Feature {
    name: "orders",
    wave: WAVE,
    check: Some(check),
    busy: |w, npc| {
        w.orders_enabled()
            && npc
                .features
                .orders
                .as_ref()
                .is_some_and(|o| matches!(o.rest, Some(Rest::Seeking(_))))
    },
    act: |w, actor| {
        if !w.orders_enabled() {
            return None;
        }
        let rest = w
            .resident(actor.id)
            .features
            .orders
            .as_ref()
            .and_then(|o| o.rest);
        match rest {
            Some(Rest::Asleep | Rest::Lying { .. }) => {
                w.npc_mut(actor.id).moves = 0;
                Some(Turn::Done)
            }
            _ => None,
        }
    },
    ..Feature::NONE
};

pub(super) const MARCH: Feature = Feature {
    name: "",
    wave: 0,
    busy: |w, npc| w.orders_enabled() && w.march_goal(npc).is_some(),
    act: |w, actor| {
        if !w.orders_enabled() {
            return None;
        }
        w.march_step(actor)
    },
    ..Feature::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let npc = case.npc;
    let Some(orders) = &npc.features.orders else {
        return Ok(());
    };
    let world = case.world;
    ensure!(
        npc.alive() && !npc.hostile && !orders.is_empty(),
        "invalid companion orders"
    );
    if let Some(place) = orders.place {
        let map = world
            .zone_map(&npc.zone)
            .ok_or_else(|| anyhow::anyhow!("invalid companion order zone"))?;
        ensure!(
            !matches!(npc.duty, Duty::Settled | Duty::Forage)
                && map.at(place).is_some()
                && (npc.duty != Duty::Follow || npc.position != place),
            "invalid companion destination"
        );
    }
    if let Some(rest) = orders.rest {
        ensure!(
            obeys_in(Some(case.saved), npc)
                && npc.zone == world.active_zone()
                && !world.is_vehicle_passenger(npc.id),
            "invalid companion rest state"
        );
        let now = world.elapsed_moves;
        match rest {
            Rest::Seeking(p) => {
                ensure!(world.map.at(p).is_some(), "invalid sleep target");
            }
            Rest::Lying { retry } => {
                ensure!(
                    retry <= now.saturating_add(rest::LIE_RETRY_MOVES),
                    "invalid sleep retry clock"
                );
            }
            Rest::Asleep => {
                ensure!(
                    npc.needs.fatigue > rest::WAKE_FATIGUE,
                    "invalid asleep fatigue"
                );
            }
        }
    }
    Ok(())
}

fn obeys_in(state: Option<&super::State>, npc: &Npc) -> bool {
    let recruited = state.is_some_and(|s| s.recruited(npc.id));
    let posted = npc
        .features
        .orders
        .as_ref()
        .is_some_and(|o| o.place.is_some());
    npc.alive()
        && !npc.hostile
        && (npc.duty == Duty::Follow || (npc.duty == Duty::Guard && (recruited || posted)))
}

impl World<'_> {
    pub(super) fn orders_enabled(&self) -> bool {
        self.in_wave(WAVE)
    }

    /// Follows the player, or was recruited/ordered to guard. The only test for
    /// "obeys me".
    pub(super) fn obeys(&self, npc: &Npc) -> bool {
        obeys_in(self.community.as_ref().map(|c| &c.state), npc)
    }

    /// Re-check companion rest invariants after both community and vehicles
    /// have been restored, so `obeys` and `is_vehicle_passenger` read live state.
    pub(in crate::world) fn validate_companion_orders(&self) -> Result<()> {
        if !self.orders_enabled() {
            return Ok(());
        }
        for npc in self.npcs() {
            if npc
                .features
                .orders
                .as_ref()
                .is_some_and(|o| o.rest.is_some())
            {
                ensure!(
                    self.obeys(npc)
                        && npc.zone == self.active_zone()
                        && !self.is_vehicle_passenger(npc.id),
                    "invalid companion rest state"
                );
            }
        }
        Ok(())
    }

    pub fn obeys_player(&self, id: u32) -> bool {
        self.npc(id).is_some_and(|n| self.obeys(n))
    }

    pub fn companion_orders_active(&self) -> bool {
        self.orders_enabled()
            && (self.npcs().any(|n| self.obeys(n)) || !self.distant_followers().is_empty())
    }

    pub fn companion_place(&self, id: u32) -> Option<Point> {
        self.npc(id)?.features.orders.as_ref()?.place
    }

    pub fn companion_rest(&self, id: u32) -> Option<RestView> {
        match self.npc(id)?.features.orders.as_ref()?.rest? {
            Rest::Seeking(p) => Some(RestView::Seeking(p)),
            Rest::Lying { .. } => Some(RestView::Lying),
            Rest::Asleep => Some(RestView::Asleep),
        }
    }

    pub(in crate::world) fn companion_is_asleep(&self, id: u32) -> bool {
        matches!(
            self.npc(id)
                .and_then(|n| n.features.orders.as_ref())
                .and_then(|o| o.rest),
            Some(Rest::Asleep)
        )
    }

    pub(super) fn companion_has_order_or_rest(&self, npc: &Npc) -> bool {
        npc.features
            .orders
            .as_ref()
            .is_some_and(|o| o.place.is_some() || o.rest.is_some())
    }

    pub(super) fn set_order_place(&mut self, id: u32, place: Option<Point>) {
        let npc = self.npc_mut(id);
        match place {
            Some(p) => {
                npc.features
                    .orders
                    .get_or_insert_with(Orders::default)
                    .place = Some(p);
            }
            None => {
                if let Some(orders) = &mut npc.features.orders {
                    orders.place = None;
                    if orders.is_empty() {
                        npc.features.orders = None;
                    }
                }
            }
        }
    }

    pub(super) fn set_order_rest(&mut self, id: u32, rest: Option<Rest>) {
        let npc = self.npc_mut(id);
        match rest {
            Some(r) => {
                npc.features.orders.get_or_insert_with(Orders::default).rest = Some(r);
            }
            None => {
                if let Some(orders) = &mut npc.features.orders {
                    orders.rest = None;
                    if orders.is_empty() {
                        npc.features.orders = None;
                    }
                }
            }
        }
    }

    pub(super) fn wake_resident(&mut self, id: u32) {
        if self.orders_enabled() {
            self.set_order_rest(id, None);
        }
    }

    /// Clear rest state (passengers cannot sleep via companion orders) and a
    /// matching Follow destination when placing an NPC onto a vehicle seat.
    pub(in crate::world) fn clear_orders_for_seat(&mut self, id: u32, seat: Point) {
        if !self.orders_enabled() {
            return;
        }
        self.set_order_rest(id, None);
        if self
            .npc(id)
            .and_then(|n| n.features.orders.as_ref())
            .is_some_and(|o| o.place == Some(seat))
        {
            self.set_order_place(id, None);
        }
    }

    pub(super) fn clear_orders_on_leave(&mut self, id: u32) {
        if self.orders_enabled() {
            self.npc_mut(id).features.orders = None;
        }
    }

    /// BN `npc::follow_distance` with Chebyshev approximation for CRT.
    pub(super) fn follow_distance_of(&self, npc: &Npc) -> u16 {
        let stairs = self.map.at(self.player).is_some_and(|c| {
            c.terrain.flags.contains("GOES_UP") || c.terrain.flags.contains("GOES_DOWN")
        });
        if npc.duty == Duty::Follow && stairs {
            1
        } else if npc.rules().allows(AllyRule::FollowDistance2)
            || !self.sees(npc.position, self.player)
        {
            2
        } else {
            4
        }
    }

    /// Whether a companion follows because it is out of follow distance.
    pub(super) fn orders_companion_strays(&self, n: &Npc) -> bool {
        if n.duty != Duty::Follow || self.companion_has_order_or_rest(n) {
            return false;
        }
        let d = distance(n.position, self.player);
        d > self.follow_distance_of(n) || (d > 1 && !self.sees(n.position, self.player))
    }

    /// Imported guard post on the active floor if the resident has no explicit `place`.
    pub(super) fn resident_post(&self, id: u32) -> Option<Point> {
        let npc = self.npc(id)?;
        if npc.duty != Duty::Guard || npc.zone != self.active_zone() || !self.obeys(npc) {
            return None;
        }
        let post = npc.profile()?.post?;
        let origin = self.map.absolute_position(Point { x: 0, y: 0 })?;
        if post[2] != origin[2] {
            return None;
        }
        let x = u16::try_from(post[0].checked_sub(origin[0])?).ok()?;
        let y = u16::try_from(post[1].checked_sub(origin[1])?).ok()?;
        let p = Point { x, y };
        self.map.at(p).map(|_| p)
    }

    /// Goal that `MARCH` should walk toward this turn.
    fn march_goal(&self, npc: &Npc) -> Option<(Point, bool)> {
        if !npc.alive() || npc.hostile || npc.zone != self.active_zone() {
            return None;
        }
        if let Some(Rest::Seeking(p)) = npc.features.orders.as_ref().and_then(|o| o.rest) {
            return Some((p, true));
        }
        let place = npc
            .features
            .orders
            .as_ref()
            .and_then(|o| o.place)
            .or_else(|| self.resident_post(npc.id))?;
        (place != npc.position).then_some((place, false))
    }

    /// One turn of `MARCH`: walk toward sleep spot or ordered square/post.
    fn march_step(&mut self, actor: &Actor) -> Option<Turn> {
        let npc = self.resident(actor.id);
        let (goal, seeking) = self.march_goal(npc)?;
        let from = actor.at;
        let id = actor.id;
        let now = self.elapsed_moves;
        if from == goal {
            if seeking {
                self.set_order_rest(id, Some(Rest::Lying { retry: now }));
            } else {
                self.npc_mut(id).duty = Duty::Guard;
            }
            return None;
        }
        // Check if goal is adjacent and occupied by someone else.
        let occupied = |w: &World<'_>, p: Point| {
            p == w.player || w.npc_at(p).is_some() || w.zombies.iter().any(|z| z.position == p)
        };
        if distance(from, goal) == 1 && occupied(self, goal) {
            if seeking {
                self.set_order_rest(id, Some(Rest::Lying { retry: now }));
            } else {
                self.set_order_place(id, Some(from));
                self.npc_mut(id).duty = Duty::Guard;
            }
            self.npc_mut(id).moves = 0;
            return Some(Turn::Done);
        }
        // Try routing avoiding people/doors/line.
        let first = self.find_order_step(id, from, goal, true);
        let step = match first {
            Some(s) => s,
            None => {
                // Retry without other people blocking before giving up.
                if self.find_order_step(id, from, goal, false).is_some() {
                    self.npc_mut(id).moves = 0;
                    return Some(Turn::Done);
                }
                if seeking {
                    self.set_order_rest(id, Some(Rest::Lying { retry: now }));
                } else {
                    self.set_order_place(id, Some(from));
                    self.npc_mut(id).duty = Duty::Guard;
                }
                self.npc_mut(id).moves = 0;
                return Some(Turn::Done);
            }
        };
        self.step_npc(id, from, step);
        if self.resident(id).position == goal {
            if seeking {
                self.set_order_rest(id, Some(Rest::Lying { retry: now }));
            } else {
                self.npc_mut(id).duty = Duty::Guard;
            }
        }
        Some(Turn::Done)
    }

    /// Compute avoided squares for an obeying companion walking from `from` to `to`.
    pub(super) fn order_avoid_squares(
        &self,
        id: u32,
        from: Point,
        to: Point,
        avoid_people: bool,
    ) -> BTreeSet<Point> {
        let mut avoid = BTreeSet::new();
        let npc = self.resident(id);
        if !self.orders_enabled() || !self.obeys(npc) {
            return avoid;
        }
        let rules = npc.rules();
        if avoid_people {
            for p in crate::Direction::ALL
                .into_iter()
                .filter_map(|d| from.neighbor(d))
            {
                if p == self.player
                    || self
                        .npcs()
                        .any(|n| n.alive() && n.id != id && n.zone == npc.zone && n.position == p)
                {
                    avoid.insert(p);
                }
            }
        }
        if rules.allows(AllyRule::AvoidDoors) {
            for y in
                from.y.saturating_sub(DOOR_AVOID_RADIUS)..=from.y.saturating_add(DOOR_AVOID_RADIUS)
            {
                for x in from.x.saturating_sub(DOOR_AVOID_RADIUS)
                    ..=from.x.saturating_add(DOOR_AVOID_RADIUS)
                {
                    let p = Point { x, y };
                    if self
                        .map
                        .at(p)
                        .is_some_and(|c| c.move_cost().is_none() && self.map.can_walk_or_open(p))
                    {
                        avoid.insert(p);
                    }
                }
            }
        }
        if rules.allows(AllyRule::HoldTheLine) && npc.duty == Duty::Follow {
            let player = self.player;
            for y in player.y.saturating_sub(1)..=player.y.saturating_add(1) {
                for x in player.x.saturating_sub(1)..=player.x.saturating_add(1) {
                    let p = Point { x, y };
                    if p == player {
                        continue;
                    }
                    if self.map.at(p).is_some_and(|c| {
                        c.move_cost().is_some_and(|cost| cost > 2)
                            || c.terrain.id.starts_with("t_door_") && c.terrain.id.ends_with("_o")
                    }) {
                        avoid.insert(p);
                    }
                }
            }
        }
        avoid.remove(&to);
        avoid
    }

    fn find_order_step(
        &self,
        id: u32,
        from: Point,
        to: Point,
        avoid_people: bool,
    ) -> Option<Point> {
        let doors = self.in_wave(gates::VEH_ACCESS_DOORS);
        let decks = self.vehicle_decks(Walker::Npc);
        let extra = self.order_avoid_squares(id, from, to, avoid_people);
        let blocked = self.occupied_mounts().filter(|_| !doors).chain(extra);
        self.map
            .route_with(
                from,
                to,
                self.distance,
                MOVES_PER_TURN,
                blocked,
                self.in_wave(gates::W_LOCKS),
                |cost, _, _| cost,
                (&decks, &|a, b| self.vehicle_wall(a, b)),
            )
            .and_then(|route| route.steps.first().copied())
            .and_then(|d| from.neighbor(d))
    }

    /// Close a terrain door left behind by an obeying companion with `CloseDoors`.
    pub(super) fn maybe_close_door(&mut self, id: u32, from: Point) {
        if !self.orders_enabled() {
            return;
        }
        let npc = self.resident(id);
        if !self.obeys(npc) || !npc.rules().allows(AllyRule::CloseDoors) {
            return;
        }
        if from == self.player
            || self.npc_at(from).is_some()
            || self.zombies.iter().any(|z| z.position == from)
            || !self.items_at(from).is_empty()
        {
            return;
        }
        if self
            .map
            .at(from)
            .and_then(|c| c.furniture)
            .is_some_and(|f| matches!(f.id.as_str(), "f_crate_o" | "f_safe_o"))
        {
            return;
        }
        if self.map.change_door(from, false) {
            self.refresh_senses();
        }
    }

    /// Who would hear `order` if shouted now.
    pub fn commands_heard_by(&self, order: Order) -> Vec<u32> {
        if !self.orders_enabled() || self.hp == 0 {
            return Vec::new();
        }
        let zone = self.active_zone();
        let all_obeying = matches!(order, Order::Awake | Order::Danger | Order::AsYouWere);
        self.npcs()
            .filter(|n| {
                self.obeys(n)
                    && n.zone == zone
                    && distance(self.player, n.position) <= TALK_DISTANCE
                    && if all_obeying {
                        true
                    } else if matches!(order, Order::Follow) {
                        n.duty == Duty::Guard
                    } else {
                        n.duty == Duty::Follow
                    }
            })
            .map(|n| n.id)
            .collect()
    }

    /// The same followers who could be asked to guard a post can hear
    /// temporary instructions. Guards only join after a follow order.
    pub fn followers_in_earshot(&self) -> Vec<u32> {
        self.commands_heard_by(Order::Guard)
    }

    /// Edit companion rules. This takes no time.
    pub fn edit_companion_rules(
        &mut self,
        who: Who,
        edit: RuleEdit,
    ) -> std::result::Result<(), OrderRefusal> {
        if !self.orders_enabled() || self.hp == 0 {
            return Err(OrderRefusal::NobodyHears);
        }
        if let RuleEdit::Reserve(p) | RuleEdit::Recharge(p) = edit {
            if p > 100 {
                return Err(OrderRefusal::UnknownRule);
            }
        }
        let targets: Vec<u32> = match who {
            Who::One(id) => {
                if !self.obeys_player(id) {
                    return Err(OrderRefusal::NotYours);
                }
                vec![id]
            }
            Who::Followers => {
                let ids = self.followers_in_earshot();
                if ids.is_empty() {
                    return Err(OrderRefusal::NobodyHears);
                }
                ids
            }
            Who::Everyone => {
                let ids: Vec<u32> = self
                    .npcs()
                    .filter(|n| self.obeys(n))
                    .map(|n| n.id)
                    .collect();
                if ids.is_empty() {
                    return Err(OrderRefusal::NobodyHears);
                }
                ids
            }
        };
        let copied = match edit {
            RuleEdit::CopyFrom(src) => {
                if !self.obeys_player(src) {
                    return Err(OrderRefusal::NotYours);
                }
                Some(self.resident(src).rules().into_owned())
            }
            _ => None,
        };
        for id in targets {
            let mut rules = self.resident(id).rules().into_owned();
            match edit {
                RuleEdit::Engagement(e) => rules.engagement = e,
                RuleEdit::Aim(a) => rules.aim = a,
                RuleEdit::Reserve(p) => rules.reserve = p,
                RuleEdit::Recharge(p) => rules.recharge = p,
                RuleEdit::Toggle(r) => rules.toggle(r),
                RuleEdit::Force(r, state) => rules.force_toggle(r, state),
                RuleEdit::ClearOverrides => rules.clear_forced(),
                RuleEdit::CopyFrom(_) => {
                    if let Some(ref src) = copied {
                        rules = src.clone();
                    }
                }
            }
            self.write_rules(id, rules);
        }
        Ok(())
    }

    fn write_rules(&mut self, id: u32, rules: Rules) {
        let npc = self.npc_mut(id);
        let default = Rules::default();
        if rules == default {
            if let Some(profile) = &mut npc.features.profile {
                profile.rules = None;
                if **profile == super::Profile::default() {
                    npc.features.profile = None;
                }
            }
        } else {
            let profile = npc
                .features
                .profile
                .get_or_insert_with(|| Box::new(super::Profile::default()));
            profile.rules = Some(rules);
        }
    }

    /// Issue a shouted order to one companion or everyone who hears.
    pub fn command(
        &mut self,
        who: Who,
        order: Order,
    ) -> std::result::Result<CommandReport, OrderRefusal> {
        if !self.orders_enabled() || self.hp == 0 {
            return Err(OrderRefusal::NobodyHears);
        }
        let listeners = self.commands_heard_by(order);
        let mut skipped = 0;
        let targets: Vec<u32> = match who {
            Who::One(id) => {
                if !self.obeys_player(id) {
                    return Err(OrderRefusal::NotYours);
                }
                if matches!(order, Order::Go(_) | Order::Guard) && self.is_vehicle_passenger(id) {
                    return Err(OrderRefusal::Aboard);
                }
                if !listeners.contains(&id) {
                    return Err(OrderRefusal::NobodyHears);
                }
                vec![id]
            }
            Who::Everyone | Who::Followers => {
                let mut chosen = Vec::new();
                for id in listeners {
                    if who == Who::Followers && self.resident(id).duty != Duty::Follow {
                        continue;
                    }
                    if matches!(order, Order::Go(_) | Order::Guard) && self.is_vehicle_passenger(id)
                    {
                        continue;
                    }
                    if matches!(order, Order::Guard)
                        && !self
                            .community
                            .as_ref()
                            .is_some_and(|c| c.state.recruited(id))
                    {
                        skipped += 1;
                        continue;
                    }
                    chosen.push(id);
                }
                if chosen.is_empty() {
                    return Err(OrderRefusal::NobodyHears);
                }
                chosen
            }
        };
        if let Order::Go(target) = order {
            if self.map.at(target).and_then(|c| c.move_cost()).is_none() {
                return Err(OrderRefusal::Unreachable);
            }
            let mut promised: BTreeSet<(u16, u16)> = BTreeSet::new();
            let walkers: BTreeSet<Point> = targets
                .iter()
                .map(|&id| self.resident(id).position)
                .collect();
            for &id in &targets {
                let dest = if matches!(who, Who::One(_)) {
                    target
                } else {
                    let chosen = self
                        .nearest_order_square(target, &walkers, &promised)
                        .unwrap_or(target);
                    promised.insert((chosen.x, chosen.y));
                    chosen
                };
                let pos = self.resident(id).position;
                self.set_order_place(id, Some(dest));
                self.set_order_rest(id, None);
                if dest == pos {
                    if matches!(who, Who::One(_)) {
                        self.change_company(id, Phase::StopEscort);
                    }
                    self.npc_mut(id).duty = Duty::Guard;
                } else {
                    self.npc_mut(id).duty = Duty::Follow;
                }
            }
        } else {
            for &id in &targets {
                match order {
                    Order::Go(_) => unreachable!(),
                    Order::Guard => {
                        let at = self.resident(id).position;
                        if matches!(who, Who::One(_)) {
                            self.change_company(id, Phase::StopEscort);
                        }
                        self.set_order_place(id, Some(at));
                        self.set_order_rest(id, None);
                        self.npc_mut(id).duty = Duty::Guard;
                    }
                    Order::Follow => {
                        self.set_order_place(id, None);
                        self.set_order_rest(id, None);
                        self.npc_mut(id).duty = Duty::Follow;
                    }
                    Order::Danger => {
                        let mut rules = self.resident(id).rules().into_owned();
                        rules.danger();
                        self.write_rules(id, rules);
                        self.set_order_rest(id, None);
                    }
                    Order::AsYouWere => {
                        let mut rules = self.resident(id).rules().into_owned();
                        rules.clear_forced();
                        self.write_rules(id, rules);
                        self.set_order_rest(id, None);
                    }
                    Order::Awake => {
                        let mut rules = self.resident(id).rules().into_owned();
                        rules.keep_awake();
                        self.write_rules(id, rules);
                        self.set_order_rest(id, None);
                    }
                }
            }
        }
        // The legacy orders panel also wakes other companions in range.
        // The chat menu already woke the members of the travelling party.
        if who != Who::Followers {
            for id in self.commands_heard_by(Order::Awake) {
                if self.companion_is_asleep(id) {
                    self.set_order_rest(id, None);
                }
            }
        }
        let volume = self.order_shout_volume().min(255) as u8;
        let now = self.elapsed_moves;
        self.noise(self.player, volume, now);
        let cost = self.elapsed_cost(SHOUT_COST);
        let _ = self.advance_time(cost);
        Ok(CommandReport {
            heard: targets,
            skipped,
        })
    }

    fn nearest_order_square(
        &self,
        center: Point,
        walkers: &BTreeSet<Point>,
        promised: &BTreeSet<(u16, u16)>,
    ) -> Option<Point> {
        let radius = 6u16;
        (center.y.saturating_sub(radius)..=center.y.saturating_add(radius))
            .flat_map(|y| {
                (center.x.saturating_sub(radius)..=center.x.saturating_add(radius))
                    .map(move |x| Point { x, y })
            })
            .filter(|&p| {
                !promised.contains(&(p.x, p.y))
                    && (walkers.contains(&p) || self.npc_square_free(p))
                    && self.map.standing_cost(p).is_some()
            })
            .min_by_key(|&p| (distance(p, center), p.y, p.x))
    }

    /// BN shout volume (`character.cpp:9237-9265`).
    fn order_shout_volume(&self) -> u32 {
        let strength = i32::from(self.survivor.map_or(8, |s| s.strength));
        let mouth_enc = i32::try_from(self.mouth_encumbrance()).unwrap_or(0);
        let raw = if self.has_mutation("SHOUT3") {
            80 + 3 * strength - (mouth_enc * 3) / 2
        } else if self.has_mutation("SHOUT2") {
            70 + 2 * strength - (mouth_enc * 3) / 2
        } else {
            65 + 2 * strength - (mouth_enc * 3) / 2
        };
        raw.max(0) as u32
    }

    /// Whether this resident uses real companion sleep rules on the current tick.
    pub(super) fn companion_sleep_state(&self, id: u32) -> Option<bool> {
        if !self.orders_enabled() {
            return None;
        }
        let npc = self.npc(id)?;
        if !self.obeys(npc) || npc.zone != self.active_zone() || self.is_vehicle_passenger(id) {
            return None;
        }
        Some(self.companion_is_asleep(id))
    }

    /// Run companion sleep transitions after `Needs::settle_tick` at `now`.
    pub(super) fn companion_sleep_tick(&mut self, id: u32, now: u64) {
        if !self.orders_enabled() {
            return;
        }
        let Some(npc) = self.npc(id) else {
            return;
        };
        if !npc.alive()
            || !self.obeys(npc)
            || npc.zone != self.active_zone()
            || self.is_vehicle_passenger(id)
        {
            return;
        }
        let phase = match npc.features.orders.as_ref().and_then(|o| o.rest) {
            None => rest::Phase::Awake,
            Some(Rest::Seeking(_)) => rest::Phase::Seeking,
            Some(Rest::Lying { retry }) => rest::Phase::Lying { retry },
            Some(Rest::Asleep) => rest::Phase::Asleep,
        };
        let no_danger = !self.resident_in_danger(id, now);
        let player_sleeps = self.asleep();
        let ctx = rest::Context {
            fatigue: npc.needs.fatigue,
            no_danger,
            follows: npc.duty == Duty::Follow,
            player_sleeps,
            allow_sleep: npc.rules().allows(AllyRule::AllowSleep),
        };
        match rest::decide(phase, ctx, now) {
            rest::Action::Keep => {}
            rest::Action::Wake => {
                self.npc_mut(id).needs.fatigue = 0;
                self.set_order_rest(id, None);
            }
            rest::Action::Clear => self.set_order_rest(id, None),
            rest::Action::Seek => {
                let here = self.resident(id).position;
                let spot = self.sleep_spot_for(id).unwrap_or(here);
                if spot == here {
                    self.try_companion_sleep(id, spot, now);
                } else {
                    self.set_order_rest(id, Some(Rest::Seeking(spot)));
                }
            }
            rest::Action::Try => {
                let here = self.resident(id).position;
                self.try_companion_sleep(id, here, now);
            }
        }
    }

    fn try_companion_sleep(&mut self, id: u32, at: Point, now: u64) {
        let comfort = self.companion_spot_comfort(at);
        let npc = self.resident(id);
        let s = rest::score(comfort, npc.needs.fatigue, npc.needs.stimulant);
        let roll = self.npc_mut(id).needs.below_roll(17) as i32 - 8;
        if rest::ready(s, roll) {
            self.set_order_rest(id, Some(Rest::Asleep));
        } else {
            self.set_order_rest(
                id,
                Some(Rest::Lying {
                    retry: now.saturating_add(rest::LIE_RETRY_MOVES),
                }),
            );
        }
    }

    /// Raw comfort level value (`-7`, `0`, `3`, `5`, `10`) for a companion at `at`.
    fn companion_spot_comfort(&self, at: Point) -> i32 {
        let Some(cell) = self.map.at(at) else {
            return -7;
        };
        let walk = i32::from(cell.move_cost().unwrap_or(0));
        let terrain = cell.terrain.id.as_str();
        let mut sum = if self.vehicle_at(at).is_some() {
            0
        } else if let Some(f) = cell.furniture {
            i32::from(f.comfort)
        } else if terrain == "t_improvised_shelter" {
            3
        } else if matches!(
            terrain,
            "t_floor"
                | "t_floor_waxed"
                | "t_carpet_red"
                | "t_carpet_yellow"
                | "t_carpet_green"
                | "t_carpet_purple"
        ) || (walk == 2 && cell.terrain.flags.contains("FLAT"))
        {
            1
        } else if let Some(comfort) = self.trap_comfort_at(at) {
            i32::from(comfort)
        } else {
            -walk
        };
        if !self.items_at(at).is_empty() {
            let data = self.map.catalog();
            sum += self
                .instances()
                .filter(|item| item.position == Some(at))
                .map(|item| {
                    let quality = |kind| {
                        data.definition_for_item(kind)
                            .and_then(|d| data.recipe_catalog().ok()?.quality(&d.id, "SLEEP_AID"))
                            .map_or(0, i32::from)
                    };
                    self.nested(item.id)
                        .map(|held| quality(held.kind))
                        .fold(quality(item.kind), i32::max)
                })
                .sum::<i32>();
        }
        spot::Comfort::of(sum).value()
    }

    fn sleep_spot_for(&self, id: u32) -> Option<Point> {
        let npc = self.resident(id);
        let at = npc.position;
        (at.y.saturating_sub(SLEEP_SEARCH_RADIUS)..=at.y.saturating_add(SLEEP_SEARCH_RADIUS))
            .flat_map(|y| {
                (at.x.saturating_sub(SLEEP_SEARCH_RADIUS)
                    ..=at.x.saturating_add(SLEEP_SEARCH_RADIUS))
                    .map(move |x| Point { x, y })
            })
            .filter(|&p| {
                p == at
                    || (self.map.can_walk_or_open(p)
                        && self.npc_square_free(p)
                        && self.map.standing_cost(p).is_some())
            })
            .min_by_key(|&p| (-self.companion_spot_comfort(p), distance(p, at), p.y, p.x))
    }

    /// Wake sleeping companions who hear a noise at `at`.
    pub(in crate::world) fn wake_sleepers_by_noise(
        &mut self,
        volume_at: impl Fn(Point) -> u8,
        at: u64,
    ) {
        if !self.orders_enabled() {
            return;
        }
        let zone = self.active_zone();
        let sleepers: Vec<(u32, u8)> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == zone && self.companion_is_asleep(n.id))
            .filter_map(|n| {
                let vol = volume_at(n.position);
                (vol > 0).then_some((n.id, vol))
            })
            .collect();
        for (id, vol) in sleepers {
            let ambient = 35;
            let mut rolls =
                crate::random::Random(at ^ 0x6e70_635f_6e6f_6973 ^ u64::from(id) ^ u64::from(vol));
            if spot::noise_wakes(i32::from(vol), ambient, 0, &mut rolls) {
                self.set_order_rest(id, None);
            }
        }
    }

    /// Whether a pickup rule list matches the start or another resident's starting list.
    pub(super) fn valid_pickup_rules(&self, npc_id: u32, pickup: &[PickupRule]) -> bool {
        if pickup.is_empty() {
            return true;
        }
        let Some(c) = self.community.as_ref() else {
            return false;
        };
        c.state.npcs.iter().any(|start| {
            let list = start
                .profile()
                .and_then(|p| p.rules.as_ref())
                .map_or(&[][..], |r| r.pickup.as_slice());
            let _ = npc_id;
            list == pickup
        })
    }
}
