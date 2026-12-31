//! Preserve the BN seat assignment without simulating board, start or
//! movement actions. The ordinary fleet validator checks the complete result.
use super::{NativePassenger, State, Vehicle, VehicleCatalog, World, AIR_SPEEDS};
use crate::{world::bn_save::Boarding, Catalog, Point};
use anyhow::{ensure, Context, Result};

fn squares(velocity: i32) -> i64 {
    const PER_TILE: i64 = 178_816;
    let scaled = i64::from(velocity) * 1000;
    (scaled + scaled.signum() * (PER_TILE / 2)) / PER_TILE
}

impl Vehicle {
    pub(in crate::world) fn native_seat(
        &self,
        data: &VehicleCatalog,
        index: usize,
        at: Point,
        passenger: bool,
    ) -> bool {
        self.parts.get(index).is_some_and(|p| {
            p.hp > 0
                && self.position(p.offset) == Some(at)
                && data
                    .parts()
                    .get(&p.part)
                    .is_some_and(|d| d.has_flag("BOARDABLE") && (!passenger || d.has_flag("SEAT")))
        })
    }
    /// A floor or doorway on which somebody stands who has no seat: the mount
    /// can be boarded, has no seat and nothing on it blocks.
    pub(in crate::world) fn native_floor(&self, data: &VehicleCatalog, at: Point) -> bool {
        let Some(offset) = self.mount_at(at) else {
            return false;
        };
        let has = |flag| {
            self.parts.iter().any(|p| {
                p.offset == offset && data.parts().get(&p.part).is_some_and(|d| d.has_flag(flag))
            })
        };
        self.parts
            .iter()
            .all(|p| data.parts().contains_key(&p.part))
            && has("BOARDABLE")
            && !has("SEAT")
            && self.tread(data, offset).is_some()
    }
    /// BN import controls (`CONTROLS` only; `CONTROL_ANIMAL` is gated separately).
    pub(in crate::world) fn native_controls(&self, data: &VehicleCatalog, at: Point) -> bool {
        self.seat(data) == Some(at)
    }
    pub(in crate::world) fn native_powered(&self, data: &VehicleCatalog) -> bool {
        self.source(data, 2).is_some()
    }
    pub(in crate::world) fn native_powered_with(&self, data: &VehicleCatalog, wind: bool) -> bool {
        self.source_with_wind(data, 2, wind).is_some()
    }
    /// BN 29+ saves cm/s. vehicle_move.cpp uses vehicles::cmps_per_tile
    /// (178.816 cm/s) per square each second. Round once before limiting.
    pub(in crate::world) fn native_speed(
        &self,
        data: &VehicleCatalog,
        catalog: &Catalog,
        velocity: i32,
    ) -> i8 {
        squares_per_second(velocity, self.rolling_limit(data, catalog))
    }
    /// The same above the ground, for a vehicle that has something to fly
    /// with. Whether that is enough shows in its first turn.
    pub(in crate::world) fn native_airspeed(
        &self,
        data: &VehicleCatalog,
        velocity: i32,
    ) -> Option<i8> {
        let [back, ahead] = [*AIR_SPEEDS.start(), *AIR_SPEEDS.end()].map(i64::from);
        self.has_lift(data)
            .then(|| squares(velocity).clamp(back, ahead) as i8)
    }
}

/// The speed of BN in squares, within what the wheels bear.
pub(super) fn squares_per_second(velocity: i32, limit: i8) -> i8 {
    let limit = i64::from(limit);
    squares(velocity).clamp(-limit.min(2), limit) as i8
}

impl World<'_> {
    pub(super) fn seat_native_passengers(
        &mut self,
        state: &mut State,
        record: &Boarding,
    ) -> Result<()> {
        let car = record
            .vehicle
            .checked_sub(1)
            .and_then(|i| state.vehicles.get_mut(i as usize))
            .context("unknown native vehicle")?;
        let data = &self.fleet.as_ref().context("vehicle rules disabled")?.data;
        let wind = self.in_wave(crate::world::gates::VEH_WIND_ENGINE);
        let aloft = self.map.elevation() > 0 && car.has_lift(data);
        ensure!(
            car.zone == self.active_zone()
                && car.parts.iter().all(|p| data.parts().contains_key(&p.part))
                && car.native_seat(data, record.seat, self.player, false)
                && (!record.controlling || car.native_controls(data, self.player))
                && (!record.engine_on
                    || (record.controlling || aloft) && car.native_powered_with(data, wind))
                && (record.speed == 0
                    || aloft && AIR_SPEEDS.contains(&record.speed)
                    || record.engine_on
                        && record.speed.unsigned_abs()
                            <= car.rolling_limit(data, self.map.catalog()) as u8),
            "invalid imported driver, engine or speed"
        );
        car.engine_on = record.engine_on;
        car.speed = record.speed;
        // Nobody steers: the craft goes on as after letting go of the controls.
        let coasts = !record.controlling && record.speed != 0;
        car.systems.coast = coasts.then(|| super::seats::Coast::new(record.speed));
        state.boarded = Some(car.id);
        state.passenger_only = !record.controlling;
        for (&id, &index) in &record.passengers {
            let template = format!("bn_resident_{id}");
            let n = self
                .npcs()
                .find(|n| n.template == template)
                .context("unknown BN passenger")?;
            ensure!(
                car.native_seat(data, index, n.position, true),
                "invalid BN passenger mount"
            );
            state.passengers.insert(n.id, car.parts[index].offset);
        }
        // Bind the source assignment to the fleet rules, including the
        // original authority, even if the driver has since left the vehicle.
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&(state.rules, record))?;
        state.rules = hash.finish();
        let fleet = self.fleet.as_mut().expect("vehicle rules checked");
        fleet.state.rules = state.rules;
        if state.passenger_only {
            fleet.native_passenger = Some(NativePassenger {
                vehicle: car.id,
                position: self.player,
                locked: record.locked,
            });
        }
        Ok(())
    }
}
