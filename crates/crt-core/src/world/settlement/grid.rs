//! One distribution grid per local zone. Battery energy is in kJ. Solar
//! production uses BN's ten-minute ticks, steady devices spend or generate
//! their configured kJ per interval, and watchers switch on at min_power.

use super::{index, point, Device, Site, World, SECOND};
use crate::{Calendar, Map, Point};
use anyhow::{Context, Result};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GridPower {
    pub stored_kj: u64,
    pub capacity_kj: u64,
    pub solar_watts: u64,
    pub wind_watts: u64,
    pub chargers: u32,
}

impl Site {
    pub(super) fn scan(map: &Map<'_>) -> Self {
        let mut site = Self {
            stored_kj: map.conditions.as_ref().map_or(0, |state| state.stored_kj()),
            ..Self::default()
        };
        for y in 0..map.height() {
            for x in 0..map.width() {
                let p = Point { x, y };
                let tile = map.at(p).expect("map cell");
                if let Some(device) = tile.furniture.and_then(|f| f.site.device.as_ref()) {
                    site.devices.insert(index(map, p), device.clone());
                }
            }
        }
        site
    }

    pub(super) fn capacity(&self) -> u64 {
        self.devices
            .values()
            .map(|d| match d {
                Device::Battery { capacity } => u64::from(*capacity),
                _ => 0,
            })
            .sum()
    }

    fn power(&self, map: &Map<'_>, clock: Calendar, now: u64, seed: Option<u64>) -> GridPower {
        let mut grid = GridPower {
            stored_kj: self.stored_kj,
            capacity_kj: self.capacity(),
            solar_watts: 0,
            wind_watts: 0,
            chargers: 0,
        };
        let weather = seed.map(|n| map.catalog().weather_at(clock, n, now));
        let mut sunlight = clock.at(now).solar_light;
        if sunlight > 0. {
            sunlight =
                (sunlight + weather.as_ref().map_or(0., |w| f32::from(w.light_modifier))).max(0.);
        }
        for (&i, d) in &self.devices {
            let outdoors = map.outdoors(point(map, i));
            match *d {
                Device::Solar { watts } if outdoors => {
                    grid.solar_watts += (watts as f32 * sunlight / 100.0) as u64
                }
                Device::Wind { watts } if outdoors => {
                    let from = point(map, i);
                    let speed = weather.as_ref().map_or(1., |w| {
                        let direction =
                            crate::Direction::ALL[((usize::from(w.wind_degrees) + 22) / 45) % 8];
                        let blocked = from
                            .neighbor(direction)
                            .and_then(|p| map.at(p))
                            .is_some_and(|c| crate::world::items::has_flag(c, "BLOCK_WIND"));
                        if blocked {
                            0.
                        } else {
                            f64::from(w.wind_kmh) / 3.6
                        }
                    });
                    grid.wind_watts += (f64::from(watts) * speed).round() as u64;
                }
                Device::Charger { .. } => grid.chargers += 1,
                _ => {}
            }
        }
        grid
    }

    pub(super) fn advance_grid(
        &mut self,
        map: &mut Map<'_>,
        clock: Calendar,
        start: u64,
        end: u64,
        seed: Option<u64>,
    ) -> bool {
        if self.devices.is_empty() || start / (60 * SECOND) == end / (60 * SECOND) {
            return false;
        }
        let mut changed = false;
        let mut switches = Vec::new();
        for minute in start / (60 * SECOND) + 1..=end / (60 * SECOND) {
            let now = minute * (60 * SECOND);
            let grid = self.power(map, clock, now, seed);
            let mut produced = 0;
            if minute % 10 == 0 {
                produced += grid.solar_watts * 600 / 1000;
            }
            if minute % 5 == 0 {
                produced += grid.wind_watts * 300 / 1000;
            }
            for device in self.devices.values() {
                if let Device::Steady { kj, period, .. } = device {
                    if *kj < 0 {
                        produced += u64::from(kj.unsigned_abs())
                            * clock.ticks_between(now - 60 * SECOND, now, u64::from(*period));
                    }
                }
            }
            self.stored_kj = self
                .stored_kj
                .saturating_add(produced)
                .min(grid.capacity_kj);
            for (&i, d) in &self.devices {
                match d {
                    Device::Steady {
                        kj,
                        period,
                        on_empty,
                    } if *kj > 0 => {
                        let cost = *kj as u64
                            * clock.ticks_between(now - 60 * SECOND, now, u64::from(*period));
                        if self.stored_kj < cost {
                            if let Some(name) = on_empty {
                                switches.push((i, name.clone()));
                            }
                        }
                        self.stored_kj = self.stored_kj.saturating_sub(cost);
                    }
                    Device::Watcher { min_kj, powered } if self.stored_kj >= u64::from(*min_kj) => {
                        switches.push((i, powered.clone()))
                    }
                    _ => {}
                }
            }
            for (i, name) in switches.drain(..) {
                let Some(next) = map.catalog().furniture(&name) else {
                    continue;
                };
                let p = point(map, i);
                let mut cell = map.at(p).expect("device");
                cell.furniture = Some(next);
                self.set_tile(map, p, cell);
                changed = true;
            }
        }
        changed
    }
}

impl World<'_> {
    pub fn grid(&self) -> Option<GridPower> {
        let s = self.settlement.as_ref()?;
        Some(self.site()?.power(
            &self.map,
            s.calendar,
            self.elapsed_moves,
            self.environment.as_ref().map(|e| e.seed),
        ))
    }

    pub fn switch_appliance(&mut self, p: Point) -> Result<()> {
        let mut cell = self.work_square(p)?;
        let id = cell
            .furniture
            .and_then(|f| f.site.transforms_into.as_ref())
            .context("no switch")?;
        let target = self
            .map
            .catalog()
            .furniture(id)
            .context("missing appliance")?;
        anyhow::ensure!(
            target.site.device.is_some() || cell.furniture.is_some_and(|f| f.site.device.is_some()),
            "not a grid appliance"
        );
        cell.furniture = Some(target);
        self.edit_site(p, cell);
        self.work(self.elapsed_cost(100))
    }

    pub(in crate::world) fn grid_charge_available(&self) -> u32 {
        let Some(site) = self.site() else { return 0 };
        if site.devices.iter().any(|(&i, device)| {
            matches!(device,Device::Charger{watts} if *watts>0)
                && self.can_access_items(point(&self.map, i))
        }) {
            site.stored_kj.min(u64::from(u32::MAX)) as u32
        } else {
            0
        }
    }

    pub(in crate::world) fn draw_grid_charge(&mut self, added: u32) {
        self.site_mut().stored_kj -= u64::from(added);
    }
}
