//! The decks of a BN vehicle. BN keeps one list of parts, each with its
//! `mount_dz`. CRT keeps the parts of a higher deck beside the lowest one, so
//! that the rest of the import sees only what stands on its floor.
use super::super::{Abs, BnSave, Nearby, Point};
use super::{Parked, Part, Vehicle, World};
use crate::{
    vehicles::VehicleCatalog,
    world::vehicles::{Drive, Rider, VehicleLinks, Waiting},
    MapLibrary,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashSet};

/// The parts of the decks, from the lowest up, and the height of the lowest.
pub(super) fn split(parts: Vec<Part>) -> Result<(i16, Vec<Vec<Part>>)> {
    let mut decks = BTreeMap::<i16, Vec<Part>>::new();
    for part in parts {
        decks.entry(part.mount_dz).or_default().push(part);
    }
    let lowest = *decks.keys().next().context("empty BN vehicle")?;
    ensure!(
        (lowest..).zip(decks.keys()).all(|(z, &deck)| z == deck)
            && (-20..=20).contains(&lowest)
            && decks.len() <= 21,
        "invalid BN vehicle decks"
    );
    Ok((lowest, decks.into_values().collect()))
}

impl Parked {
    /// This deck and those above it.
    pub(in crate::world::bn_save) fn all_decks(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(&self.decks)
    }

    pub(super) fn put(&mut self, origin: Point) {
        self.origin = origin;
        for deck in &mut self.decks {
            deck.origin = origin;
        }
    }

    /// One switch and one name for all, but the lowest deck keeps the motion.
    pub(super) fn deck_above(&self) -> Self {
        Self {
            motion: Default::default(),
            parts: Vec::new(),
            links: Default::default(),
            identity: self.identity.clone(),
            decks: Vec::new(),
            ..self.clone()
        }
    }

    pub(in crate::world::bn_save::nearby) fn has_decks(&self) -> bool {
        !self.decks.is_empty()
    }

    /// What each upper deck holds besides its parts, from the lowest up.
    pub(in crate::world::bn_save::nearby) fn deck_links(
        &self,
    ) -> impl Iterator<Item = VehicleLinks> + '_ {
        self.decks.iter().map(|deck| deck.links.clone())
    }

    /// The charge of the batteries on all decks.
    pub(in crate::world::bn_save::nearby) fn stored_j(&self) -> u64 {
        self.all_decks().map(|d| d.battery_j).sum()
    }

    /// The upper decks as records of the fleet, with the numbers from `first`.
    pub(in crate::world::bn_save::nearby) fn raise(
        &self,
        world: &mut World<'_>,
        base: &mut Vehicle,
        first: u32,
    ) -> Result<Vec<Vehicle>> {
        let powered = self.stored_j() > 0;
        let mut decks = Vec::new();
        for (id, deck) in (first..).zip(&self.decks) {
            decks.push(deck.materialize(world, id, powered)?);
        }
        world.stack_imported_decks(base, &mut decks)?;
        Ok(decks)
    }
}

impl BnSave {
    /// Send everybody who was on an upper deck back there, once the game is
    /// set up. Only a new game does so: a checkpoint knows where they are.
    /// Who cannot go up stays below, and a warning tells it.
    pub fn send_upstairs(&mut self, world: &mut World<'_>, maps: Option<&MapLibrary>) {
        let told = world.send_waiting_up(std::mem::take(&mut self.waiting), maps);
        self.warnings.extend(told.into_iter().map(str::to_owned));
    }
}

impl Nearby {
    /// How many floors over this one the vehicles here have a deck on.
    pub(in crate::world::bn_save::nearby) fn deck_floors(&self) -> usize {
        self.fleet.iter().map(|v| v.decks.len()).max().unwrap_or(0)
    }

    /// Whether a vehicle of this floor has an upper deck at `at`.
    pub(in crate::world::bn_save::nearby) fn holds_deck(&self, at: Abs) -> bool {
        self.fleet.iter().any(|car| car.deck_at(self, at))
    }
}

impl Parked {
    fn deck_at(&self, area: &Nearby, [x, y, z]: Abs) -> bool {
        area.local([x, y, area.origin[2]]).is_some_and(|p| {
            (area.origin[2] + 1..)
                .zip(&self.decks)
                .any(|(floor, deck)| floor == z && deck.chassis(0).occupies(p))
        })
    }
}

/// A vehicle whose lowest deck is not on the floor of its pivot belongs to
/// another area. `false` if that floor was not read.
pub(in crate::world::bn_save::nearby) fn sort_by_floor(areas: &mut [&mut Nearby]) -> bool {
    let mut strays = Vec::new();
    for area in areas.iter_mut() {
        let [x, y, z] = area.origin;
        let (stay, stray): (Vec<_>, Vec<_>) = std::mem::take(&mut area.fleet)
            .into_iter()
            .partition(|car| car.floor == 0);
        area.fleet = stay;
        strays.extend(
            stray
                .into_iter()
                .map(|car| ([x, y, z + i32::from(car.floor)], car)),
        );
    }
    let mut found = true;
    for (origin, mut car) in strays {
        car.floor = 0;
        match areas.iter_mut().find(|a| a.origin == origin) {
            Some(area) => area.fleet.push(car),
            None => found = false,
        }
    }
    found
}

/// BN does not save open air, so the floor of an upper deck is often not in
/// the save. Whoever is there takes a free place on the lowest deck, until the
/// world is made and [`BnSave::send_upstairs`] can draw
/// that floor.
#[derive(Default)]
pub(in crate::world::bn_save::nearby) struct Downstairs {
    taken: HashSet<Abs>,
    moved: HashSet<Abs>,
    /// The seats given so far: the car, its claim and the area.
    seats: Vec<(Abs, Point, Claim)>,
    /// Who goes back, in the order of the places.
    pub waiting: Vec<Waiting>,
}

type Claim = (usize, Option<i32>, i32);

impl Downstairs {
    /// Give the seats again in an area that was read once more.
    pub(in crate::world::bn_save::nearby) fn seat_again(&self, area: &mut Nearby) {
        for (_, at, claim) in self.seats.iter().filter(|s| s.0 == area.origin) {
            let car = area.fleet.iter_mut().find(|car| car.origin == *at);
            if let Some(car) = car.filter(|car| car.has_decks()) {
                car.motion.claims.push(*claim);
            }
        }
    }

    /// The survivor is the first to be moved. If they steer, the vehicle keeps
    /// still until they are upstairs again.
    pub(in crate::world::bn_save::nearby) fn hold_wheel(
        &mut self,
        area: &mut Nearby,
        steers: bool,
    ) {
        let Some(survivor) = self.waiting.first_mut() else {
            return;
        };
        let saved = survivor.saved;
        let car = (0..area.fleet.len()).find(|&i| steers && area.fleet[i].deck_at(area, saved));
        survivor.who = Rider::Survivor(car.map(|i| {
            let motion = &mut area.fleet[i].motion;
            let rolls = !motion.skidding
                && !motion.falling
                && !motion.flying
                && !motion.floating
                && motion.vertical_velocity == 0;
            motion.steered_above = true;
            Drive {
                engine_on: std::mem::take(&mut motion.engine_on),
                velocity: if rolls { motion.velocity } else { 0 },
                locked: motion.is_locked,
            }
        }));
        if let Some(i) = car {
            area.fleet[i].motion.velocity = 0;
        }
    }

    /// Somebody stands there in the save.
    pub(in crate::world::bn_save::nearby) fn take(&mut self, at: Abs) {
        self.taken.insert(at);
    }

    /// Where the person `rider`, or a creature, at `at` starts. A person can
    /// get a seat, which the seats of the save then name.
    pub(in crate::world::bn_save::nearby) fn place<'a>(
        &mut self,
        areas: impl IntoIterator<Item = &'a mut Nearby>,
        at: Abs,
        rider: Option<i32>,
        data: &VehicleCatalog,
    ) -> Abs {
        let [x, y, z] = at;
        for area in areas {
            if area.deck_floors() == 0 {
                continue;
            }
            let [ox, oy, oz] = area.origin;
            let Some(from) = area.local([x, y, oz]) else {
                continue;
            };
            // Somebody from upstairs can have taken this very square.
            let pushed = z == oz && self.moved.contains(&at);
            let car = (0..area.fleet.len()).find(|&i| {
                let car = &area.fleet[i];
                car.deck_at(area, at)
                    || pushed && !car.decks.is_empty() && car.chassis(0).occupies(from)
            });
            let Some(car) = car.map(|i| &mut area.fleet[i]) else {
                continue;
            };
            let chassis = car.chassis(0);
            let place = (0..chassis.parts.len())
                .filter_map(|i| {
                    let p = chassis.position(chassis.parts[i].offset)?;
                    let to = [ox + i32::from(p.x), oy + i32::from(p.y), oz];
                    let seat = rider.is_some()
                        && !chassis.native_controls(data, p)
                        && chassis.native_seat(data, i, p, true)
                        && !car.motion.claims.iter().any(|c| c.0 == i);
                    let free = p.x < super::super::SIDE
                        && p.y < super::super::SIDE
                        && !self.taken.contains(&to);
                    let far = p.x.abs_diff(from.x).max(p.y.abs_diff(from.y));
                    (free && (seat || chassis.native_floor(data, p))).then_some((
                        (!seat, far, p.y, p.x),
                        i,
                        to,
                    ))
                })
                .min();
            let Some(((standing, ..), part, to)) = place else {
                return at;
            };
            if let Some(id) = rider.filter(|_| !standing) {
                let claim = (part, Some(id), 0);
                car.motion.claims.push(claim);
                self.seats.push((area.origin, car.origin, claim));
            }
            self.taken.insert(to);
            self.moved.insert(to);
            self.waiting.push(Waiting {
                who: rider.map_or(Rider::Creature, Rider::Resident),
                now: to,
                saved: at,
            });
            return to;
        }
        at
    }
}
