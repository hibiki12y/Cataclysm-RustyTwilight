//! Seat assignments last for the whole drive and refer to the same live NPCs.
use std::collections::{BTreeMap, VecDeque};

use super::{Vehicle, VehicleCatalog, World};
use crate::{catalog::flags::PartFlags, community::Duty, world::gates, Direction, Point};
use anyhow::{Context, Result};

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    pub fn is_vehicle_passenger(&self, id: u32) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.passengers.contains_key(&id))
    }

    /// Nearby recruited followers take the nearest spare working seat.
    /// Unseated followers stay on foot and cannot teleport across a road.
    pub(super) fn board_followers(&mut self, v: &Vehicle, data: &VehicleCatalog) {
        let mut seats: Vec<_> = v
            .working(data)
            .filter_map(|(p, d)| {
                let at = v.position(p.offset)?;
                (d.flags.contains("BOARDABLE") && d.flags.contains("SEAT") && at != self.player)
                    .then_some((p.offset, at))
            })
            .collect();
        // Who has a seat already keeps it. Only a rider who takes the wheel
        // has assignments here.
        let mut assignments = self
            .fleet
            .as_ref()
            .expect("enabled")
            .state
            .passengers
            .clone();
        seats.retain(|(offset, _)| !assignments.values().any(|taken| taken == offset));
        let rides = |n: &&crate::community::Npc| {
            n.alive()
                && !n.hostile
                && n.webbed == 0
                && n.zone == v.zone
                && n.duty == Duty::Follow
                && !self.companion_is_asleep(n.id)
        };
        // A follower who has walked onto a spare seat keeps it. Nobody else
        // sits down on a seat where somebody stands.
        let doors = self.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
        for n in self
            .npcs()
            .filter(rides)
            .filter(|n| doors && !assignments.contains_key(&n.id))
            .collect::<Vec<_>>()
        {
            if let Some(&(offset, _)) = seats.iter().find(|(_, at)| *at == n.position) {
                assignments.insert(n.id, offset);
                seats.retain(|(other, _)| *other != offset);
            }
        }
        seats.retain(|&(_, at)| {
            !doors || self.npc_at(at).is_none() && !self.zombies.iter().any(|z| z.position == at)
        });
        // BN: an ally goes to the seat assigned to them first, and takes the
        // seat of another only when no other is left.
        let beside = |at: Point| {
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .any(|part| distance(part, at) <= 1)
        };
        let linked = self.in_wave(crate::world::gates::B_VEHICLE_LINKS);
        let crew: Vec<_> = v
            .parts
            .iter()
            .filter(|p| linked && p.hp > 0)
            .filter_map(|p| Some((p.systems.crew?, p.offset)))
            .collect();
        for n in self.npcs().filter(rides) {
            let own = crew.iter().find(|(id, _)| *id == n.id);
            let Some(&(_, offset)) = own else {
                continue;
            };
            if !assignments.contains_key(&n.id)
                && beside(n.position)
                && seats.iter().any(|(other, _)| *other == offset)
            {
                assignments.insert(n.id, offset);
                seats.retain(|(other, _)| *other != offset);
            }
        }
        let taken_by_crew = |offset: [i16; 2]| {
            crew.iter()
                .any(|&(id, at)| at == offset && self.npc(id).is_some_and(|n| self.is_ally(n)))
        };
        for n in self
            .npcs()
            .filter(rides)
            .filter(|n| !assignments.contains_key(&n.id))
            .collect::<Vec<_>>()
        {
            if seats.is_empty() {
                break;
            }
            if !beside(n.position) {
                continue;
            }
            let &(chosen, _) = seats
                .iter()
                .min_by_key(|&&(offset, at)| (taken_by_crew(offset), distance(at, n.position)))
                .expect("available seat");
            assignments.insert(n.id, chosen);
            seats.retain(|(offset, _)| *offset != chosen);
        }
        self.fleet.as_mut().expect("enabled").state.passengers = assignments;
        self.move_passengers(v);
        self.board_upper_decks(v, data);
    }

    /// The working seats of this vehicle that an ally can be assigned to,
    /// none without an ally (BN veh_interact `w`).
    pub fn crew_seats(&self, vehicle: u32) -> Vec<usize> {
        let ready = self.in_wave(crate::world::gates::B_VEHICLE_LINKS)
            && self.npcs().any(|n| self.is_ally(n));
        // BN opens no work screen on a conjured vehicle.
        let worked = ready && !self.conjured_vehicle(vehicle);
        let Some(v) = self.vehicle(vehicle).filter(|v| {
            worked
                && v.zone == self.active_zone()
                && v.folded_item.is_none()
                && v.systems.racked.is_none()
        }) else {
            return Vec::new();
        };
        let data = &self.fleet.as_ref().expect("enabled").data;
        v.parts
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.hp > 0
                    && data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.flags.contains("BOARDABLE") && d.flags.contains("SEAT"))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The ally assigned to this seat, if the seat is intact and they remain allied.
    pub fn seat_crew(&self, vehicle: u32, part: usize) -> Option<&crate::community::Npc> {
        let p = self.vehicle(vehicle)?.parts.get(part)?;
        if p.hp == 0 {
            return None;
        }
        let id = p.systems.crew?;
        self.npc(id).filter(|n| self.is_ally(n))
    }

    /// Give the seat to the next ally after the one who has it, or to nobody
    /// after the last. BN keeps an ally in one seat only.
    pub fn assign_next_crew(&mut self, vehicle: u32, part: usize) -> Result<()> {
        anyhow::ensure!(
            self.crew_seats(vehicle).contains(&part),
            "no such crew seat"
        );
        let held = self.seat_crew(vehicle, part).map(|n| n.id);
        let next = self
            .npcs()
            .filter(|n| self.is_ally(n))
            .map(|n| n.id)
            .filter(|&id| held.map_or(true, |held| id > held))
            .min();
        self.set_crew(vehicle, part, next);
        Ok(())
    }

    /// Assign a particular ally at the seat shown on the plan. Unlike a
    /// part index, the mount is stable when another fitting is removed.
    pub fn assign_vehicle_crew(
        &mut self,
        vehicle: u32,
        mount: [i16; 2],
        ally: Option<u32>,
    ) -> Result<bool> {
        anyhow::ensure!(
            self.can_service_vehicle(vehicle),
            "cannot assign this vehicle"
        );
        anyhow::ensure!(
            ally.map_or(true, |id| self.is_player_ally(id)),
            "not an ally"
        );
        let v = self.vehicle(vehicle).context("missing vehicle")?;
        let part = self
            .crew_seats(vehicle)
            .into_iter()
            .find(|&i| v.parts[i].offset == mount)
            .context("no working seat here")?;
        if v.parts[part].systems.crew == ally {
            return Ok(false);
        }
        self.set_crew(vehicle, part, ally);
        Ok(true)
    }

    fn set_crew(&mut self, vehicle: u32, part: usize, next: Option<u32>) {
        let v = self.vehicle_mut(vehicle);
        for p in &mut v.parts {
            if next.is_some() && p.systems.crew == next {
                p.systems.crew = None;
            }
        }
        v.parts[part].systems.crew = next;
    }

    /// Everybody with a seat is on the lowest deck. Who stands on another one
    /// goes along with that deck.
    pub(super) fn move_passengers(&mut self, v: &Vehicle) {
        let seats = self
            .fleet
            .as_ref()
            .expect("enabled")
            .state
            .passengers
            .clone();
        for (id, offset) in seats {
            let seat = v.position(offset).expect("registered passenger seat");
            let n = self.npc_mut(id);
            n.zone.clone_from(&v.zone);
            n.position = seat;
            self.clear_orders_for_seat(id, seat);
        }
    }

    /// Resolve only occupied seats on each accepted drive step. Passenger
    /// positions are committed later, after the multi-square drive finishes.
    pub(super) fn tear_passenger_webs(&mut self, v: &Vehicle) {
        if !self.resident_webs_enabled() {
            return;
        }
        let seats = self
            .fleet
            .as_ref()
            .expect("fleet")
            .state
            .passengers
            .values()
            .filter_map(|&offset| v.position(offset))
            .collect::<Vec<_>>();
        for at in seats {
            self.tear_web(at);
        }
    }

    fn hostile_at(&self, at: Point) -> bool {
        self.zombies
            .iter()
            .any(|m| m.position == at && !self.befriended(m))
            || self
                .npcs()
                .any(|n| n.alive() && n.hostile && n.zone == self.active_zone() && n.position == at)
    }

    fn hostile_near(&self, at: Point) -> bool {
        Direction::ALL
            .into_iter()
            .filter_map(|dir| at.neighbor(dir))
            .any(|p| self.hostile_at(p))
    }

    /// Passability cost across an interior mount: `Some(0)` if open/clear,
    /// `Some(1)` for an unlocked closed door, and `None` for walls or locks.
    fn exit_pass_cost(v: &Vehicle, data: &VehicleCatalog, at: Point) -> Option<u16> {
        let offset = v.mount_at(at)?;
        match v.barrier(data, offset) {
            None => Some(0),
            Some(i)
                if data
                    .part_def(&v.parts[i])
                    .flag_bits
                    .has(PartFlags::OPENABLE)
                    && !v.parts[i].systems.is_locked() =>
            {
                Some(1)
            }
            Some(_) => None,
        }
    }

    fn exit_corner_blocked(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        cur: Point,
        next: Point,
    ) -> bool {
        if cur.x == next.x || cur.y == next.y {
            return false;
        }
        [
            Point {
                x: cur.x,
                y: next.y,
            },
            Point {
                x: next.x,
                y: cur.y,
            },
        ]
        .into_iter()
        .all(|c| {
            self.hostile_at(c) || (v.occupies(c) && Self::exit_pass_cost(v, data, c).is_none())
        })
    }

    pub(super) fn exit_square(&self, v: &Vehicle, from: Point) -> Result<Point> {
        if !self.in_wave(gates::VEH_SAFE_EXIT) {
            return v
                .parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .flat_map(|at| {
                    Direction::ALL
                        .into_iter()
                        .filter_map(move |dir| at.neighbor(dir))
                })
                .filter(|&p| self.vacant(p))
                .min_by_key(|&p| {
                    (
                        distance(from, p),
                        u32::from(from.x.abs_diff(p.x)) + u32::from(from.y.abs_diff(p.y)),
                        p.y,
                        p.x,
                    )
                })
                .context("all vehicle exits blocked");
        }
        let data = &self.fleet.as_ref().context("vehicles disabled")?.data;
        let mut seen: BTreeMap<Point, (u16, u16)> = BTreeMap::new();
        let mut exits: BTreeMap<Point, (u16, u16)> = BTreeMap::new();
        let mut queue = VecDeque::new();
        seen.insert(from, (0, 0));
        queue.push_back(from);
        while let Some(cur) = queue.pop_front() {
            let cost = seen[&cur];
            for dir in Direction::ALL {
                let Some(next) = cur.neighbor(dir) else {
                    continue;
                };
                if self.exit_corner_blocked(v, data, cur, next) || self.hostile_at(next) {
                    continue;
                }
                if v.occupies(next) {
                    let Some(door) = Self::exit_pass_cost(v, data, next) else {
                        continue;
                    };
                    let cand = (cost.0.saturating_add(door), cost.1.saturating_add(1));
                    let better = match seen.get(&next) {
                        Some(&old) => cand < old,
                        None => true,
                    };
                    if better {
                        seen.insert(next, cand);
                        if door == 0 {
                            queue.push_front(next);
                        } else {
                            queue.push_back(next);
                        }
                    }
                } else if self.vacant(next) {
                    let cand = (cost.0, cost.1.saturating_add(1));
                    let better = match exits.get(&next) {
                        Some(&old) => cand < old,
                        None => true,
                    };
                    if better {
                        exits.insert(next, cand);
                    }
                }
            }
        }
        exits
            .into_iter()
            .min_by_key(|&(p, (doors, steps))| {
                (
                    self.hostile_near(p),
                    doors,
                    steps,
                    distance(from, p),
                    u32::from(from.x.abs_diff(p.x)) + u32::from(from.y.abs_diff(p.y)),
                    p.y,
                    p.x,
                )
            })
            .map(|(p, _)| p)
            .context("all vehicle exits blocked")
    }

    pub(super) fn leave_with_passengers(&mut self, v: &Vehicle) -> Result<()> {
        self.player = self.exit_square(v, self.player)?;
        let fleet = self.fleet.as_mut().expect("enabled");
        fleet.state.boarded = None;
        fleet.state.passenger_only = false;
        for (id, offset) in std::mem::take(&mut fleet.state.passengers) {
            self.set_down(v, id, offset)?;
        }
        Ok(())
    }

    /// Nobody rides on with an enemy. Who turns on the driver gets out at once.
    pub(in crate::world) fn release_hostile_riders(&mut self) -> Result<()> {
        let Some(v) = self
            .boarded_vehicle()
            .filter(|v| !v.is_upper_deck())
            .cloned()
        else {
            return Ok(());
        };
        let seats = &self.fleet.as_ref().expect("aboard").state.passengers;
        let angry: Vec<_> = seats
            .iter()
            .map(|(&id, &offset)| (id, offset))
            .filter(|&(id, _)| self.npc(id).is_some_and(|n| n.hostile))
            .collect();
        for (id, offset) in angry {
            let fleet = self.fleet.as_mut().expect("aboard");
            fleet.state.passengers.remove(&id);
            self.set_down(&v, id, offset)?;
        }
        Ok(())
    }

    pub(super) fn set_down(&mut self, v: &Vehicle, id: u32, offset: [i16; 2]) -> Result<()> {
        let from = v.position(offset).expect("registered seat");
        let dest = self.exit_square(v, from)?;
        self.npc_mut(id).position = dest;
        self.clear_orders_for_seat(id, dest);
        self.enter_resident_web(id);
        Ok(())
    }
}
