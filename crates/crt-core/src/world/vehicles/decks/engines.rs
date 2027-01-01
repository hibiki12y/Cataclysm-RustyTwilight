//! One drive train for all decks. In BN an engine, an alternator or a tank
//! belongs to the whole vehicle, on whichever deck it is. The engine switch,
//! the lock and the motion are those of the lowest deck.
use super::super::{noise, power::Source, State, Vehicle, VehicleCatalog, VehiclePart, World};
use crate::{world::gates, Point};
use anyhow::Result;
use std::borrow::Cow;

/// How far the mounts of two decks lie apart in [`State::whole`]. No vehicle
/// is half as wide, so a mount of one deck is never one of another.
const APART: i16 = 2000;

/// The level and the mount on its deck, of a mount of a whole vehicle.
pub(in crate::world::vehicles) fn mount_on_deck([x, y]: [i16; 2]) -> (u8, [i16; 2]) {
    let level = (y + APART / 2).div_euclid(APART).max(0);
    (level as u8, [x, y - level * APART])
}

impl State {
    /// The vehicle with the parts and the batteries of all its decks, for a
    /// question about its engines. A flat vehicle is itself. `v` can be newer
    /// than its record, as the copy of a drive is.
    pub(in crate::world::vehicles) fn whole<'v>(&self, v: &'v Vehicle) -> Cow<'v, Vehicle> {
        if !v.has_decks() {
            return Cow::Borrowed(v);
        }
        let mut decks = self
            .decks(v.id)
            .map(|deck| if deck.id == v.id { v } else { deck });
        let Some(mut whole) = decks.next().cloned() else {
            return Cow::Borrowed(v);
        };
        for deck in decks {
            let shift = i16::from(deck.level()) * APART;
            whole.battery_j = whole.battery_j.saturating_add(deck.battery_j);
            whole.parts.extend(deck.parts.iter().cloned().map(|mut p| {
                p.offset[1] += shift;
                p
            }));
        }
        Cow::Owned(whole)
    }
}

impl World<'_> {
    /// See [`State::whole`].
    pub(in crate::world::vehicles) fn whole<'v>(&self, v: &'v Vehicle) -> Cow<'v, Vehicle> {
        match &self.fleet {
            Some(fleet) => fleet.state.whole(v),
            None => Cow::Borrowed(v),
        }
    }

    /// Change the tanks and the batteries of the whole vehicle at once. `v`
    /// is the copy of a drive or of the record of one deck, and keeps what
    /// belongs to that deck.
    pub(in crate::world::vehicles) fn on_whole<T>(
        &mut self,
        v: &mut Vehicle,
        change: impl FnOnce(&mut Self, &mut Vehicle) -> T,
    ) -> T {
        if !v.has_decks() {
            return change(self, v);
        }
        let mut whole = self.whole(v).into_owned();
        let before = whole.battery_j;
        let result = change(self, &mut whole);
        let mut parts = whole.parts.into_iter();
        let data = self.fleet.as_ref().expect("has decks").data.clone();
        let items = self.map.catalog();
        let mut gained = whole.battery_j.saturating_sub(before);
        let mut spent = before.saturating_sub(whole.battery_j);
        for id in self.deck_ids(v.id) {
            let deck = if id == v.id {
                &mut *v
            } else {
                self.vehicle_mut(id)
            };
            for (part, new) in deck.parts.iter_mut().zip(&mut parts) {
                let offset = part.offset;
                *part = VehiclePart { offset, ..new };
            }
            // The lowest battery goes first, both ways.
            let room = deck.capacity(&data, items).saturating_sub(deck.battery_j);
            let (add, take) = (gained.min(room), spent.min(deck.battery_j));
            deck.battery_j = deck.battery_j + add - take;
            gained -= add;
            spent -= take;
        }
        result
    }

    /// Throttle load in permille for one driving step (`1000` pre-gate,
    /// `acoustics::load` scaled by driving skill under `VEH_FUEL_LOAD_SCALING`, #460).
    pub(in crate::world::vehicles) fn drive_load(&self, v: &Vehicle, before: i8, after: i8) -> u32 {
        if !self.in_wave(gates::VEH_FUEL_LOAD_SCALING) {
            return 1000;
        }
        // Only reverse acceleration needs to inspect the other decks.
        let electric = after < 0
            && after.unsigned_abs() > before.unsigned_abs()
            && self.in_wave(gates::VEH_ELECTRIC_REVERSE)
            && noise::electric_enabled(&self.whole(v), self.parts_data());
        let base = noise::throttle_load(before, after, electric).unwrap_or(10);
        noise::skilled(base, self.skill("driving"))
    }

    /// The engine of any deck that can pay for a turn of driving at full load.
    pub(in crate::world::vehicles) fn drive_source(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        tile_cost: u16,
    ) -> Option<Source> {
        self.drive_source_at(v, data, tile_cost, 1000)
    }

    /// The engine of any deck that can pay for a turn of driving at `load_permille`.
    pub(in crate::world::vehicles) fn drive_source_at(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        tile_cost: u16,
        load_permille: u32,
    ) -> Option<Source> {
        self.whole(v).source_with_load(
            data,
            tile_cost,
            self.in_wave(crate::world::gates::VEH_WIND_ENGINE),
            self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
            load_permille,
        )
    }

    /// Take a turn of driving from the tanks and batteries of all decks.
    pub(in crate::world::vehicles) fn burn_from(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        source: Source,
    ) -> Result<()> {
        self.on_whole(v, |world, whole| whole.run_engine(world, data, source))
    }

    /// Whether a seat at working controls is left on any deck.
    pub(in crate::world::vehicles) fn has_wheel(&self, v: &Vehicle, data: &VehicleCatalog) -> bool {
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        v.seat_with_animal(data, animal).is_some()
            || v.has_decks()
                && self
                    .decks(v.id)
                    .any(|deck| deck.id != v.id && deck.seat_with_animal(data, animal).is_some())
    }

    /// Whether a deck of the vehicle lies on the floor of the survivor, so
    /// that they hear it.
    pub(in crate::world::vehicles) fn is_heard(&self, v: &Vehicle) -> bool {
        v.zone == self.active_zone()
            || v.has_decks() && self.decks(v.id).any(|deck| deck.zone == self.active_zone())
    }

    /// Whether this mount of a whole vehicle lies on the floor of the survivor.
    pub(in crate::world::vehicles) fn is_on_floor(&self, v: &Vehicle, offset: [i16; 2]) -> bool {
        if !v.has_decks() {
            return v.zone == self.active_zone();
        }
        let level = v.level() + mount_on_deck(offset).0;
        self.decks(v.id)
            .any(|deck| deck.level() == level && deck.zone == self.active_zone())
    }

    /// The square of a mount of a whole vehicle on the map of the survivor.
    pub(in crate::world::vehicles) fn mount_square(
        &self,
        v: &Vehicle,
        offset: [i16; 2],
    ) -> Option<Point> {
        let offset = if v.has_decks() {
            mount_on_deck(offset).1
        } else {
            offset
        };
        v.position(offset).filter(|&p| self.map.at(p).is_some())
    }
}
