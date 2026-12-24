//! A vehicle that leaves the world without a wreck, as BN's conjured vehicles
//! do when their time is over.

use super::{World, NO_PACKAGE};
use crate::Point;

impl World<'_> {
    /// BN `vehicle::decrement_summon_timer`: the load stays on the ground, and
    /// the vehicle is gone. Riders stay where they were.
    pub(in crate::world) fn dismiss_vehicle(&mut self, id: u32) {
        self.release_vehicle_lines(id);
        let v = self.vehicle(id).expect("conjured vehicle");
        let zone = v.zone.clone();
        let loads: Vec<(Point, u64)> = v
            .cargo
            .iter()
            .enumerate()
            .filter_map(|(i, &item)| {
                let part = v.cargo_parts.get(i).and_then(|&p| v.parts.get(p));
                let at = part.and_then(|p| v.position(p.offset)).unwrap_or(v.origin);
                Some((at, item))
            })
            .collect();
        let guns: Vec<u64> = v
            .parts
            .iter()
            .filter_map(|p| Some(p.systems.turret.as_ref()?.gun))
            .collect();
        for gun in guns {
            self.discard_cargo_item(gun);
        }
        for (at, item) in loads {
            self.drop_stored_items(&zone, at, std::iter::once(item));
        }
        let v = self.vehicle_mut(id);
        v.cargo.clear();
        v.cargo_parts.clear();
        v.cooling_parts.clear();
        v.engine_on = false;
        v.lights_on = false;
        v.speed = 0;
        v.battery_j = 0;
        v.systems = Default::default();
        for part in &mut v.parts {
            part.fuel = None;
            part.charges = 0;
            part.liquid = None;
            part.contents.clear();
            part.systems = Default::default();
        }
        v.folded_item = Some(NO_PACKAGE);
        self.refresh_vehicle_sight();
        self.invalidate_visibility();
        self.refresh_senses();
    }
}
