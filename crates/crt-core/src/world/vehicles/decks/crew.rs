//! Followers and vehicle stairs. The floor below the one of the survivor
//! stands still, so a follower on another deck does not walk step by step:
//! it arrives through the stairs once a turn, if a way leads to them.
use super::super::{Vehicle, VehicleCatalog, World};
use crate::{
    community::Duty,
    overmap::Vertical,
    world::{community::Npc, gates},
    Direction, Point,
};
use std::collections::{BTreeSet, VecDeque};

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// The squares of a standing deck that one can reach on foot from `from`.
    fn deck_walk(&self, v: &Vehicle, from: Point) -> BTreeSet<Point> {
        let Some(map) = self.zone_map(&v.zone) else {
            return BTreeSet::new();
        };
        let mut seen = BTreeSet::from([from]);
        let mut queue = VecDeque::from([from]);
        while let Some(at) = queue.pop_front() {
            for next in Direction::ALL.into_iter().filter_map(|d| at.neighbor(d)) {
                if v.occupies(next)
                    && !seen.contains(&next)
                    && self.vehicle_foothold(map, v, next).is_some()
                {
                    seen.insert(next);
                    queue.push_back(next);
                }
            }
        }
        seen
    }

    pub(super) fn deck_square_is_empty(&self, zone: &str, at: Point) -> bool {
        // During a drive the survivor can be on a floor that is not shown.
        let own = self.boarded_vehicle().filter(|own| own.zone == zone);
        !(zone == self.active_zone() && at == self.player
            || own.is_some() && at == self.rider_square())
            && self.npc_in_zone(zone, at).is_none()
            && !self.monsters_in(zone).iter().any(|m| m.position == at)
    }

    /// A free square of the deck beside this one.
    pub(super) fn deck_square_beside(&self, v: &Vehicle, at: Point) -> Option<Point> {
        let map = self.zone_map(&v.zone)?;
        Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find(|&p| {
                v.occupies(p)
                    && self.vehicle_foothold(map, v, p).is_some()
                    && self.deck_square_is_empty(&v.zone, p)
            })
    }

    /// Where the stairs lead to from `at` on the deck `v`: the next deck, and
    /// the free squares there that one can walk to, the nearest first.
    fn deck_arrivals(&self, v: &Vehicle, at: Point, dir: Vertical) -> Option<(u32, Vec<Point>)> {
        self.deck_walk(v, at).into_iter().find_map(|stair| {
            let next = self.vehicle(self.deck_beyond(&v.zone, stair, dir)?.ok()?)?;
            self.zone_map(&next.zone)?;
            let mut squares: Vec<_> = self
                .deck_walk(next, stair)
                .into_iter()
                .filter(|&p| self.deck_square_is_empty(&next.zone, p))
                .collect();
            squares.sort_by_key(|&p| (distance(p, stair), p.y, p.x));
            (!squares.is_empty()).then_some((next.id, squares))
        })
    }

    fn comes_along(&self, n: &Npc) -> bool {
        n.alive()
            && !n.hostile
            && n.webbed == 0
            && n.duty == Duty::Follow
            && !self.companion_is_asleep(n.id)
            && !self.is_vehicle_passenger(n.id)
    }

    /// A follower whom a standing vehicle separates from the survivor takes
    /// its stairs, one deck a turn.
    pub(in crate::world) fn follow_over_decks(&mut self, id: u32) {
        if !self.in_wave(gates::VEH_DECKS) {
            return;
        }
        let Some(n) = self.npc(id).filter(|n| self.comes_along(n)) else {
            return;
        };
        if n.zone == self.active_zone() {
            return;
        }
        let (zone, at) = (n.zone.clone(), n.position);
        let Some(v) = self
            .vehicle_in_zone(&zone, at)
            // With the survivor at the wheel everybody stays where they are.
            .filter(|v| v.has_decks() && !self.under_way(v) && !self.is_aboard(v.id))
        else {
            return;
        };
        let Some(goal) = self.decks(v.id).find(|d| d.zone == self.active_zone()) else {
            return;
        };
        let dir = if goal.level() > v.level() {
            Vertical::Up
        } else {
            Vertical::Down
        };
        let Some((next, squares)) = self.deck_arrivals(v, at, dir) else {
            return;
        };
        let zone = self.vehicle(next).expect("a deck").zone.clone();
        self.move_to_floor(id, zone, squares[0]);
    }

    /// When the vehicle leaves: who has an assigned seat on another deck goes
    /// there, and who found no seat on the lowest one looks for one above, or
    /// for a place to stand, as BN `act_follow_embarked`.
    pub(in crate::world::vehicles) fn board_upper_decks(
        &mut self,
        base: &Vehicle,
        data: &VehicleCatalog,
    ) {
        if !base.has_decks() {
            return;
        }
        let near = |at: Point| {
            let mut squares = base.parts.iter().filter_map(|p| base.position(p.offset));
            squares.any(|part| distance(part, at) <= 1)
        };
        let crew: Vec<_> = self
            .npcs()
            .filter(|n| self.comes_along(n) && n.zone == base.zone && near(n.position))
            .map(|n| (n.id, n.position))
            .collect();
        for (id, at) in crew {
            let mut squares = base.parts.iter().filter_map(|p| base.position(p.offset));
            let map = self.zone_map(&base.zone).expect("visited zone");
            let inside = |p: &Point| self.vehicle_foothold(map, base, *p).is_some();
            let entry = if base.occupies(at) {
                Some(at)
            } else {
                squares.find(|p| distance(*p, at) <= 1 && inside(p))
            };
            let Some((next, squares)) =
                entry.and_then(|entry| self.deck_arrivals(base, entry, Vertical::Up))
            else {
                continue;
            };
            let deck = self.vehicle(next).expect("a deck");
            let rank = |p: Point| {
                let mount = deck.mount_at(p);
                let mut seats = deck
                    .working(data)
                    .filter(|(q, d)| Some(q.offset) == mount && d.has_flag("SEAT"));
                seats
                    .next()
                    .map_or(2, |(q, _)| u8::from(q.systems.crew != Some(id)))
            };
            let zone = deck.zone.clone();
            let place = squares.into_iter().min_by_key(|&p| rank(p));
            self.move_to_floor(id, zone, place.expect("a free square"));
        }
    }

    /// A follower on another deck of the vehicle in which the survivor is, or
    /// which stands on the floor of the survivor, is not lost.
    pub(in crate::world) fn follows_on_deck(&self, n: &Npc) -> bool {
        self.vehicle_in_zone(&n.zone, n.position).is_some_and(|v| {
            v.has_decks()
                && (self.is_aboard(v.id) || self.decks(v.id).any(|d| d.zone == self.active_zone()))
        })
    }
}
