//! Stairs and ladders between the decks of a vehicle, as BN
//! `vehicle::vehicle_stair_at`: a part that leads up under a part that leads
//! down, each on an unbroken frame, with nothing in the way between them.
use super::super::{seats::Coast, Vehicle, VehicleCatalog, World};
use crate::{
    overmap::Vertical,
    world::{gates, zones::Crossing},
    MapLibrary, Point, MOVES_PER_TURN,
};
use anyhow::{bail, ensure, Result};

/// Why the stairs of a vehicle lead nowhere. The client words it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StairBlock {
    /// The deck above or below has no counterpart, or there is no such deck.
    Unpaired,
    /// One of the two parts, or the frame that holds it, is broken.
    Broken,
    /// A part, the ground or a floor is in the way.
    Blocked,
    /// Somebody stands on the other end.
    Occupied,
    /// The survivor drags a vehicle along.
    Dragging,
}

const fn flag(dir: Vertical) -> &'static str {
    match dir {
        Vertical::Up => "VEHICLE_STAIRS_UP",
        Vertical::Down => "VEHICLE_STAIRS_DOWN",
    }
}

impl Vehicle {
    /// Whether this mount leads that way, also with a broken part.
    fn leads(&self, data: &VehicleCatalog, mount: [i16; 2], dir: Vertical) -> bool {
        self.parts
            .iter()
            .any(|p| p.offset == mount && data.part_def(p).has_flag(flag(dir)))
    }

    /// BN `supported_endpoint`.
    fn holds_stairs(&self, data: &VehicleCatalog, mount: [i16; 2], dir: Vertical) -> bool {
        let mut parts = self.working(data).filter(|(p, _)| p.offset == mount);
        let frame = |d: &super::super::PartDefinition| {
            d.location == "structure" && !d.has_flag("PROTRUSION") && !d.has_flag("EXTENDABLE")
        };
        let (leads, stands) = parts.by_ref().fold((false, false), |(a, b), (_, d)| {
            (a || d.has_flag(flag(dir)), b || frame(d))
        });
        leads && stands
    }
}

impl World<'_> {
    /// The deck that the part under the survivor leads to. `None` if the
    /// survivor does not stand on such a part, so that other stairs can be asked.
    pub fn vehicle_stairs(&self, dir: Vertical) -> Option<Result<u32, StairBlock>> {
        let next = match self.deck_beyond(self.active_zone(), self.player, dir)? {
            Ok(id) => self.vehicle(id).expect("a deck"),
            Err(why) => return Some(Err(why)),
        };
        if self.vehicle_grab().is_some() || self.held_furniture().is_some() {
            return Some(Err(StairBlock::Dragging));
        }
        let taken = self.npc_in_zone(&next.zone, self.player).is_some()
            && self.landing_yields(next).is_none()
            || self
                .monsters_in(&next.zone)
                .iter()
                .any(|m| m.position == self.player);
        Some(if taken {
            Err(StairBlock::Occupied)
        } else {
            Ok(next.id)
        })
    }

    /// The ally who makes room for the survivor at the other end of the
    /// vehicle stairs, and where they go.
    fn landing_yields(&self, next: &Vehicle) -> Option<(u32, Point)> {
        let ally = self.npc_in_zone(&next.zone, self.player)?;
        let willing = self.is_player_ally(ally.id) && self.can_move_aside(ally);
        let to = willing.then(|| self.deck_square_beside(next, self.player));
        Some((ally.id, to.flatten()?))
    }

    /// Who will step aside when the survivor takes the vehicle stairs.
    pub fn ally_at_landing(&self, dir: Vertical) -> Option<u32> {
        let id = self.vehicle_stairs(dir)?.ok()?;
        Some(self.landing_yields(self.vehicle(id)?)?.0)
    }

    /// The deck on the other end of the vehicle stairs on this square.
    pub(in crate::world) fn deck_beyond(
        &self,
        zone: &str,
        at: Point,
        dir: Vertical,
    ) -> Option<Result<u32, StairBlock>> {
        if !self.in_wave(gates::VEH_DECKS) {
            return None;
        }
        let v = self.vehicle_in_zone(zone, at)?;
        let mount = v.mount_at(at)?;
        let data = &self.fleet.as_ref()?.data;
        if !v.leads(data, mount, dir) {
            return None;
        }
        let up = dir == Vertical::Up;
        let level = |v: &Vehicle| i16::from(v.level());
        let wanted = level(v) + if up { 1 } else { -1 };
        let back = dir.opposite();
        let Some(next) = self
            .decks(v.id)
            .find(|d| level(d) == wanted && d.leads(data, mount, back))
        else {
            return Some(Err(StairBlock::Unpaired));
        };
        if !v.holds_stairs(data, mount, dir) || !next.holds_stairs(data, mount, back) {
            return Some(Err(StairBlock::Broken));
        }
        let (low, high) = if up { (v, next) } else { (next, v) };
        let roofed = low
            .working(data)
            .any(|(p, d)| p.offset == mount && super::on_top(d));
        let open = |v: &Vehicle| {
            v.barrier(data, mount).is_none()
                && self
                    .zone_map(&v.zone)
                    .map_or(true, |map| self.vehicle_ground(map, v, at))
        };
        let floor = self.zone_map(&high.zone).and_then(|m| m.at(at));
        let split = floor.is_some_and(|c| {
            !c.terrain.flags.contains("NO_FLOOR") && !c.terrain.flags.contains("RAMP_DOWN")
        });
        // Over a cellar or the wide valley nobody can visit the upper floor.
        let closed = floor.is_none()
            && self
                .vehicle(high.base())
                .and_then(|base| self.zone_over(&base.zone, high.level()))
                .is_none();
        Some(if roofed || split || closed || !open(low) || !open(high) {
            Err(StairBlock::Blocked)
        } else {
            Ok(next.id)
        })
    }

    /// Take the stairs of the vehicle at the cost of BN, also while it moves.
    /// Whoever drove lets go of the wheel. A refusal changes nothing.
    /// `maps` draws a floor of a BN world that nobody has visited, and `fresh`
    /// is the one that [`World::described_deck_floor`] asked for.
    pub fn climb_vehicle(
        &mut self,
        dir: Vertical,
        maps: Option<&MapLibrary>,
        fresh: Option<Self>,
    ) -> Result<()> {
        ensure!(self.hp > 0, "the survivor is dead");
        let id = match self.vehicle_stairs(dir) {
            Some(Ok(id)) => id,
            Some(Err(StairBlock::Occupied)) => bail!("someone is in the way"),
            Some(Err(StairBlock::Dragging)) => bail!("nothing can be dragged up stairs"),
            Some(Err(_)) => bail!("the vehicle stairs lead nowhere"),
            None => bail!("no vehicle stairs here"),
        };
        let (from, gait) = (self.elevation(), self.move_gait());
        let mut next = self.clone();
        let deck = next.vehicle(id).expect("a deck").clone();
        let base = next.vehicle(deck.base()).expect("lowest deck").clone();
        if let Some(floor) = &fresh {
            let size = |m: &crate::Map<'_>| (m.width(), m.height());
            let clear = size(floor.map()) == size(&self.map)
                && deck.parts.iter().all(|p| {
                    deck.position(p.offset).is_some_and(|at| {
                        next.deck_ground(floor.map(), &deck, p.offset, at, false)
                            && !floor.monsters().iter().any(|m| m.position == at)
                    })
                });
            ensure!(clear, "the vehicle stairs lead nowhere");
        } else if next.zone_map(&deck.zone).is_none() {
            next.visit_floor_over(&base.zone, deck.level(), self.player, maps, true)?;
            // The new floor can be in the way of the deck.
            next.ensure_decks_fit(&base, false)?;
            ensure!(
                matches!(next.vehicle_stairs(dir), Some(Ok(_))),
                "the vehicle stairs lead nowhere"
            );
        }
        let rolls = self.under_way(&base);
        let driving = next.boarded_vehicle().is_some() && !next.passenger_only();
        if driving && base.speed != 0 {
            next.vehicle_mut(base.id).systems.coast = Some(Coast::new(base.speed));
        }
        let aboard = next.boarded_vehicle().is_some();
        if aboard && !rolls {
            let own = next.boarded_vehicle().expect("aboard").clone();
            next.stand_up(&own)?;
        }
        if rolls {
            let state = &mut next.fleet.as_mut().expect("enabled").state;
            state.boarded = Some(id);
            state.passenger_only = true;
        }
        if let Some((ally, to)) = next.landing_yields(&deck) {
            next.npc_mut(ally).position = to;
        }
        let cost = self.elapsed_cost(MOVES_PER_TURN);
        next.transition(
            &deck.zone,
            fresh,
            Some(self.player),
            Some(Crossing {
                driver: rolls.then_some(id),
                deck: Some(id),
                from: self.player,
                to: self.player,
            }),
        )?;
        next.moved_to(from, gait);
        next.advance_travel(cost)?;
        *self = next;
        Ok(())
    }

    /// Whether the stairs of a vehicle on this square lead from one
    /// floor to the other.
    pub(in crate::world) fn deck_joins(&self, from: &str, at: Point, to: &str) -> bool {
        [Vertical::Up, Vertical::Down].into_iter().any(|dir| {
            matches!(self.deck_beyond(from, at, dir), Some(Ok(id))
                if self.vehicle(id).is_some_and(|v| v.zone == to))
        })
    }

    /// The move cost of this square of a standing vehicle with decks for a
    /// creature on a floor that the survivor does not see.
    pub(in crate::world) fn deck_foothold(
        &self,
        map: &crate::Map<'_>,
        v: &Vehicle,
        at: Point,
    ) -> Option<u16> {
        (v.has_decks() && !self.under_way(v))
            .then(|| self.vehicle_foothold(map, v, at))
            .flatten()
    }

    /// The survivor stands on an upper deck.
    pub(in crate::world) fn on_upper_deck(&self) -> bool {
        self.deck_holds(self.active_zone(), self.player)
    }
}
