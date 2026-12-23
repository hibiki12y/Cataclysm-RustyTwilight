//! The vehicles of map symbols and nested maps, and the collisions of all vehicles of a map, as
//! BN's `add_vehicle` settles them.

use super::{
    super::{data::VehicleCatalog, Vehicle, FACINGS, MAX_PARTS, MAX_VEHICLES},
    condition::{fill_reactors, Condition, Draft},
    wreck,
};
use crate::{
    annotations::{Note, VehicleNote, VehicleSource},
    mapgen::{spawn_rates::vehicle_chance, weights::Weighted},
    overmap::SiteSection,
    random::Random,
    world::World,
    Direction, Point,
};
use anyhow::Result;

const NOTE_STREAM: u64 = 0x7665_685f_6e6f_7465;
const REQUEST_STREAM: u64 = 0x7665_685f_7265_7175;
const REACTOR_STREAM: u64 = 0x7665_685f_7265_6163;
const CART: &str = "shopping_cart";

/// A `place_vehicles` entry of a section after the rolls of the section loop.
pub(super) struct Request {
    pub model: String,
    pub at: Point,
    pub facing: Direction,
    pub fuel: u8,
    pub wear: u16,
}

/// How an attempt to put a vehicle down ended.
enum Fit {
    Placed,
    /// BN refuses it, and loses the vehicles that it had already absorbed.
    Refused,
    /// Only CRT refuses it. Nothing changes.
    Unfit,
}

fn solid(world: &World<'_>, p: Point) -> bool {
    world.map.at(p).map_or(true, |c| c.move_cost().is_none())
}

fn deep(world: &World<'_>, p: Point) -> bool {
    world
        .map
        .at(p)
        .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
}

fn floats(v: &Vehicle, data: &VehicleCatalog) -> bool {
    v.working(data).any(|(_, d)| d.flags.contains("FLOATS"))
}

fn inside(section: &SiteSection, p: Point) -> bool {
    p.x.checked_sub(section.origin.x).is_some_and(|x| x < 24)
        && p.y.checked_sub(section.origin.y).is_some_and(|y| y < 24)
}

impl World<'_> {
    /// All vehicles that mapgen wants on this map, in BN's order: for each tile the symbols,
    /// `place_vehicles`, then the nested maps. `sections` has one entry for each section of the
    /// layout. `made` has the ids of this visit, the last ones of the fleet.
    pub(super) fn place_noted_vehicles(
        &mut self,
        sections: &[(SiteSection, Vec<Request>)],
        seed: u64,
        made: &mut Vec<u32>,
    ) -> Result<()> {
        let convoy = self
            .field_target()
            .and_then(|(job, _, _)| self.mission_definition(job))
            .is_some_and(|q| q.convoy_wrecks().is_some());
        let notes: Vec<(Point, VehicleNote)> = self
            .annotated_map()
            .into_iter()
            .flat_map(|map| map.annotations())
            .filter_map(|entry| match &entry.note {
                Note::Vehicle(note) => Some((entry.position, note)),
                _ => None,
            })
            .filter(|(_, note)| match note.source {
                VehicleSource::Section => false,
                VehicleSource::Nested => !convoy,
                VehicleSource::Symbol => note.round == 0,
            })
            .map(|(at, note)| (at, note.clone()))
            .collect();
        let fleet = self.fleet.as_mut().expect("enabled");
        let data = fleet.data.clone();
        let items = self.map.catalog();
        let first = fleet.state.vehicles.len() - made.len();
        let mut lot: Vec<Draft> = fleet
            .state
            .vehicles
            .split_off(first)
            .into_iter()
            .map(|v| Draft::of(v, &data, items))
            .collect();
        for (number, (section, requests)) in sections.iter().enumerate() {
            let here = |nested: bool| {
                notes
                    .iter()
                    .filter(move |(at, n)| inside(section, *at) && n.nested == nested)
            };
            for (at, note) in here(false) {
                self.settle_note(*at, note, &mut lot)?;
            }
            for (index, request) in requests.iter().enumerate() {
                let Ok(v) = self.instantiate_vehicle(
                    &request.model,
                    request.at,
                    request.facing,
                    request.fuel,
                ) else {
                    continue;
                };
                let mut v = Draft::of(v, &data, items);
                for i in 0..v.vehicle.parts.len() {
                    let part = &v.vehicle.parts[i];
                    let durability = data.parts()[&part.part].durability;
                    let health = (u32::from(part.hp) * u32::from(request.wear) / 100).max(1);
                    v.set_health(i, durability, health);
                }
                if self.generators_enabled() {
                    let stream = seed ^ REACTOR_STREAM ^ ((number as u64) << 32) ^ index as u64;
                    let fuel = i32::from(request.fuel);
                    fill_reactors(&mut v.vehicle, fuel, &data, items, &mut Random(stream));
                }
                let mut rolls =
                    Random(seed ^ REQUEST_STREAM ^ ((number as u64) << 32) ^ index as u64);
                self.settle_vehicle(v, &mut lot, &mut rolls);
            }
            for (at, note) in here(true) {
                self.settle_note(*at, note, &mut lot)?;
            }
        }
        for (at, note) in &notes {
            if !sections.iter().any(|(section, _)| inside(section, *at)) {
                self.settle_note(*at, note, &mut lot)?;
            }
        }
        made.clear();
        let fleet = self.fleet.as_mut().expect("enabled");
        for draft in lot {
            let mut v = draft.finish();
            v.id = fleet.state.vehicles.len() as u32 + 1;
            made.push(v.id);
            fleet.state.vehicles.push(v);
        }
        self.refresh_vehicle_sight();
        self.refresh_senses();
        Ok(())
    }

    /// Make the vehicle of one note, if its chance says so.
    fn settle_note(&mut self, at: Point, note: &VehicleNote, lot: &mut Vec<Draft>) -> Result<()> {
        let mut rolls = Random(note.seed ^ NOTE_STREAM);
        // BN's roll against `chance / 100` in whole percent. At 0 it never passes.
        let chance = vehicle_chance(self.map.catalog(), note.chance);
        if rolls.below(100) >= u64::from(chance) {
            return Ok(());
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let model = match data.groups().get(&note.vehicle) {
            Some(group) => {
                let choices =
                    Weighted::from_counts(group.iter().map(|(name, n)| (name.as_str(), *n)))
                        .map_err(anyhow::Error::msg)?;
                *choices.pick(&mut rolls)
            }
            None => &note.vehicle,
        };
        let condition = Condition::roll(note.fuel, note.status, &mut rolls);
        let facing = FACINGS[((note.rotation.rem_euclid(360) + 22) / 45) as usize % 8];
        // An unknown model places nothing.
        let Ok(v) = self.instantiate_vehicle(model, at, facing, 0) else {
            return Ok(());
        };
        let items = self.map.catalog();
        let mut v = Draft::of(v, &data, items);
        condition.apply(&mut v, &data, items, &mut rolls);
        if self.generators_enabled() {
            // Its own stream, so that the rest of the vehicle stays as it was.
            let mut rolls = Random(note.seed ^ REACTOR_STREAM);
            fill_reactors(&mut v.vehicle, condition.fuel, &data, items, &mut rolls);
        }
        if self.fleet.as_ref().expect("enabled").state.tank_liquids {
            let now = self.tank_turn();
            for part in &mut v.vehicle.parts {
                part.liquid = part
                    .fuel
                    .as_deref()
                    .filter(|_| part.charges != 0)
                    .and_then(|id| super::super::TankLiquid::fresh(items, id, now));
            }
        }
        // For `veh-loot`: BN fills the cargo here, before the collision.
        self.settle_vehicle(v, lot, &mut rolls);
        Ok(())
    }

    /// Put a vehicle down as BN's `add_vehicle` does, among the vehicles of this visit, which are
    /// in `lot` and not in the fleet. False if it was refused.
    pub(in crate::world) fn settle_vehicle(
        &mut self,
        mut v: Draft,
        lot: &mut Vec<Draft>,
        rolls: &mut Random,
    ) -> bool {
        let others = self.fleet.as_ref().map_or(0, |f| f.state.vehicles.len());
        if others + lot.len() >= MAX_VEHICLES || v.vehicle.parts.is_empty() {
            return false;
        }
        self.empty_wrong_tanks(&mut v.vehicle);
        let mut joined = vec![];
        let mut made = v.clone();
        match self.collide(&mut made, lot, &mut joined, rolls) {
            Fit::Placed => {
                let carts: Vec<usize> = (0..lot.len())
                    .filter(|&i| {
                        let old = &lot[i].vehicle;
                        old.prototype == CART
                            && made.vehicle.parts.iter().any(|p| {
                                made.vehicle
                                    .position(p.offset)
                                    .is_some_and(|at| old.occupies(at))
                            })
                    })
                    .collect();
                joined.extend(carts);
                drop_from(lot, joined);
                lot.push(made);
                true
            }
            Fit::Refused => {
                drop_from(lot, joined);
                false
            }
            Fit::Unfit => false,
        }
    }

    /// A model of a mod can name a fuel that its tank does not take. The liquid rules refuse
    /// such a tank in a save, so it stays empty. A reactor is no tank and keeps its fuel.
    fn empty_wrong_tanks(&self, v: &mut Vehicle) {
        let Some(fleet) = self.fleet.as_ref().filter(|f| f.state.tank_liquids) else {
            return;
        };
        for part in &mut v.parts {
            let def = &fleet.data.parts()[&part.part];
            let wrong = |f| !def.accepts_liquid(f) && self.reactor_room(def, f).is_none();
            if part.fuel.as_deref().is_some_and(wrong) {
                part.charges = 0;
                part.liquid = None;
            }
        }
    }

    fn collide(
        &mut self,
        v: &mut Draft,
        lot: &[Draft],
        joined: &mut Vec<usize>,
        rolls: &mut Random,
    ) -> Fit {
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        // Refuse what only CRT refuses before anything breaks. Restore allows one vehicle on a
        // square, and BN looks only at the squares of frames.
        let afloat = floats(&v.vehicle, &data);
        let framed: Vec<Point> = wreck::standalone(&v.vehicle, &data)
            .filter_map(|i| v.vehicle.position(v.vehicle.parts[i].offset))
            .collect();
        for part in &v.vehicle.parts {
            let Some(p) = v.vehicle.position(part.offset) else {
                return Fit::Unfit;
            };
            if self.map.at(p).is_none() || !self.unoccupied(p) {
                return Fit::Unfit;
            }
            let framed_here = framed.contains(&p);
            if solid(self, p) {
                if !framed_here {
                    return Fit::Unfit;
                }
            } else if !(self.has_room(&v.vehicle, p) || deep(self, p) && !afloat) {
                return Fit::Unfit;
            }
            let shared = lot.iter().any(|old| {
                old.vehicle.prototype != CART
                    && old.vehicle.occupies(p)
                    && !framed.iter().any(|&q| old.vehicle.occupies(q))
            });
            if !framed_here && shared {
                return Fit::Unfit;
            }
        }
        let mut walls;
        let mut joins = 0;
        'again: loop {
            // The mark for walls starts anew after each join.
            walls = false;
            let frames: Vec<usize> = wreck::standalone(&v.vehicle, &data).collect();
            for i in frames {
                let Some(p) = v.vehicle.position(v.vehicle.parts[i].offset) else {
                    return Fit::Unfit;
                };
                if deep(self, p) && !floats(&v.vehicle, &data) {
                    return Fit::Refused;
                }
                if v.vehicle.prototype == CART
                    && (lot.iter().any(|d| d.vehicle.occupies(p)) || solid(self, p))
                {
                    return Fit::Refused;
                }
                let other = (0..lot.len()).find(|&j| {
                    !joined.contains(&j)
                        && lot[j].vehicle.prototype != CART
                        && lot[j].vehicle.occupies(p)
                });
                if let Some(j) = other {
                    if !wreck::fits(&v.vehicle, &lot[j].vehicle, &data) {
                        return Fit::Refused;
                    }
                    if wreck::absorb(v, lot[j].clone()).is_err() {
                        return Fit::Unfit;
                    }
                    joined.push(j);
                    joins += 1;
                    continue 'again;
                }
                if solid(self, p) {
                    self.clear_for_vehicle(p, rolls);
                    if solid(self, p) {
                        return Fit::Refused;
                    }
                    walls = true;
                }
            }
            break;
        }
        for _ in 0..usize::from(walls) + joins {
            wreck::smash(v, &data, rolls);
        }
        let room = v.vehicle.parts.iter().all(|part| {
            v.vehicle
                .position(part.offset)
                .is_some_and(|p| self.has_room(&v.vehicle, p))
        });
        if v.vehicle.parts.len() > MAX_PARTS || !room {
            return Fit::Unfit;
        }
        Fit::Placed
    }
}

fn drop_from(lot: &mut Vec<Draft>, gone: Vec<usize>) {
    let mut index = 0;
    lot.retain(|_| {
        index += 1;
        !gone.contains(&(index - 1))
    });
}
