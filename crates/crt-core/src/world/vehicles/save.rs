//! Resolve mounts against the active data before trusting any saved
//! capacities. Cargo ids, driver coordinates and zone occupancy are global.
use super::{road, tank_capacity, State, World, MAX_PARTS, MAX_VEHICLES};
use anyhow::{ensure, Context, Result};
use std::collections::{HashMap, HashSet};

impl World<'_> {
    pub(in crate::world) fn restore_vehicles(&mut self, saved: Option<&State>) -> Result<()> {
        let (Some(saved), Some(fleet)) = (saved, self.fleet.as_ref()) else {
            ensure!(
                saved.is_none() && self.fleet.is_none() && self.items.cargo.is_empty(),
                "vehicle rule mismatch"
            );
            return Ok(());
        };
        ensure!(
            saved.rules == fleet.state.rules
                && saved.vehicles.len() <= MAX_VEHICLES
                && saved.populated.iter().all(|s| self.zone_map(s).is_some()),
            "invalid vehicle data or zones"
        );
        let data = &fleet.data;
        let mut occupied = HashMap::new();
        let mut cargo = HashSet::new();
        let mut boarded = None;
        for (i, v) in saved.vehicles.iter().enumerate() {
            let map = self.zone_map(&v.zone).context("unknown vehicle zone")?;
            let template = data
                .prototypes()
                .get(&v.prototype)
                .context("unknown vehicle prototype")?;
            ensure!(
                v.id as usize == i + 1
                    && !template.parts.is_empty()
                    && (1..=MAX_PARTS).contains(&v.parts.len())
                    && map.at(v.origin).is_some()
                    && (-2..=4).contains(&v.speed)
                    && (v.speed == 0 || v.engine_on),
                "invalid vehicle identity or motion"
            );
            let active = v.zone == self.active_zone();
            let (actors, player) = if active {
                (self.monsters(), self.player)
            } else {
                let zone = &self.zones.parked[&v.zone];
                (zone.monsters.as_slice(), zone.player)
            };
            let aboard = saved.boarded == Some(v.id);
            ensure!(aboard || !v.engine_on, "unattended engine");
            let mut driver = false;
            for p in &v.parts {
                let d = data.parts().get(&p.part).context("unknown vehicle part")?;
                let at = v.position(p.offset).context("mount outside map")?;
                ensure!(
                    p.hp <= d.durability
                        && road(map, at)
                        && self.npc_in_zone(&v.zone, at).map_or(true, |n| aboard
                            && saved.passengers.get(&n.id) == Some(&p.offset))
                        && !actors.iter().any(|m| m.position == at)
                        && *occupied.entry((&v.zone, at)).or_insert(v.id) == v.id,
                    "invalid or obstructed mount"
                );
                if at == player {
                    ensure!(active && aboard, "vehicle overlaps player");
                    driver |= d.flags.contains("BOARDABLE");
                }
                if let Some(fuel) = &p.fuel {
                    let cap = tank_capacity(map.catalog(), d, fuel);
                    ensure!(
                        cap > 0 && p.charges <= cap && (p.hp > 0 || p.charges == 0),
                        "invalid tank contents"
                    );
                } else {
                    ensure!(p.charges == 0, "fuel without tank");
                }
            }
            if aboard {
                ensure!(
                    active
                        && driver
                        && !self.running
                        && !self.grabbed()
                        && (!v.engine_on || v.seat(data) == Some(player)),
                    "invalid vehicle driver"
                );
                boarded = Some(v.id);
            }
            ensure!(
                v.battery_j <= v.capacity(data, map.catalog())
                    && (!v.lights_on || v.battery_j > 0 && v.lamp_watts(data) > 0),
                "invalid vehicle energy"
            );
            ensure!(
                v.cargo.iter().all(|id| cargo.insert(*id))
                    && self.cargo_volume(v).is_some_and(|n| n <= v.storage(data)),
                "invalid vehicle cargo"
            );
        }
        ensure!(
            boarded == saved.boarded && cargo.len() == self.items.cargo.len(),
            "orphaned cargo or driver"
        );
        for (&id, &offset) in &saved.passengers {
            let n = self.npc(id).context("unknown passenger")?;
            let v = boarded
                .and_then(|driver| saved.vehicles.get((driver - 1) as usize))
                .context("passenger without driver")?;
            ensure!(
                n.alive()
                    && !n.hostile
                    && n.duty == crate::community::Duty::Follow
                    && n.zone == v.zone
                    && v.position(offset) == Some(n.position)
                    && v.parts.iter().any(|p| p.offset == offset
                        && data.parts()[&p.part].flags.contains("BOARDABLE")
                        && data.parts()[&p.part].flags.contains("SEAT")),
                "invalid passenger seat"
            );
        }
        self.fleet.as_mut().expect("enabled").state = saved.clone();
        self.refresh_vehicle_sight();
        Ok(())
    }
}
