//! Seat assignments last for the whole drive and refer to the same live NPCs.
use super::{Vehicle, VehicleCatalog, World};
use crate::{community::Duty, Direction, Point};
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
            n.alive() && !n.hostile && n.webbed == 0 && n.zone == v.zone && n.duty == Duty::Follow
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
        for n in self
            .npcs()
            .filter(rides)
            .filter(|n| !assignments.contains_key(&n.id))
            .collect::<Vec<_>>()
        {
            if seats.is_empty() {
                break;
            }
            if !v
                .parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .any(|at| distance(at, n.position) <= 1)
            {
                continue;
            }
            let &(chosen, _) = seats
                .iter()
                .min_by_key(|(_, at)| distance(*at, n.position))
                .expect("available seat");
            assignments.insert(n.id, chosen);
            seats.retain(|(offset, _)| *offset != chosen);
        }
        self.fleet.as_mut().expect("enabled").state.passengers = assignments;
        self.move_passengers(v);
    }

    pub(super) fn move_passengers(&mut self, v: &Vehicle) {
        let seats = self
            .fleet
            .as_ref()
            .expect("enabled")
            .state
            .passengers
            .clone();
        for (id, offset) in seats {
            let n = self.npc_mut(id);
            n.zone.clone_from(&v.zone);
            n.position = v.position(offset).expect("registered passenger seat");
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

    pub(super) fn exit_square(&self, v: &Vehicle, from: Point) -> Result<Point> {
        v.parts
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
        let Some(v) = self.boarded_vehicle().cloned() else {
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
        self.npc_mut(id).position = self.exit_square(v, from)?;
        self.enter_resident_web(id);
        Ok(())
    }
}
