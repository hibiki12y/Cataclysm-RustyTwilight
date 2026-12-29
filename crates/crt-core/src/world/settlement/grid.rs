//! Generated zones share a grid. Imported networks may span subsets of
//! several floors. Battery energy is measured in kJ. Solar
//! production uses BN's ten-minute ticks, steady devices spend or generate
//! their configured kJ per interval, and watchers switch on at min_power.

use super::{index, point, Device, Site, World, SECOND};
use crate::{catalog::ActiveSpecial, Calendar, Map, Point};
use anyhow::{Context, Result};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct GridPower {
    pub stored_kj: u64,
    pub capacity_kj: u64,
    pub solar_watts: u64,
    pub wind_watts: u64,
    pub chargers: u32,
    /// What BN reads for a grid that found a vehicle: the sum that a walk
    /// from that vehicle reaches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicles_kj: Option<u64>,
    /// The figures of BN `steady_consumer_tile` that take and that give.
    #[serde(skip)]
    pub steady_watts: [u64; 2],
}

impl GridPower {
    /// The energy that the checks of devices and tools see.
    pub fn available_kj(&self) -> u64 {
        self.vehicles_kj.unwrap_or(self.stored_kj)
    }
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
                let key = index(map, p);
                if let Some(f) = tile.furniture {
                    if let Some(device) = f.site.device.as_ref() {
                        site.devices.insert(key, device.clone());
                    }
                    if let Some(countdown) = f
                        .site
                        .special
                        .as_ref()
                        .filter(|s| matches!(s, ActiveSpecial::Countdown { .. }))
                    {
                        site.countdowns.insert(key, countdown.clone());
                    }
                    if let Some(ml) = f.site.tank_ml {
                        site.fluid_tanks.insert(key, ml);
                    }
                    if let Some(rule) = f
                        .site
                        .fluid
                        .as_deref()
                        .filter(|r| !matches!(r, crate::catalog::FluidRule::Fixture { .. }))
                    {
                        site.fluid_rules.insert(key, rule.clone());
                    }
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
            vehicles_kj: None,
            steady_watts: [0; 2],
        };
        let weather = seed.map(|n| map.catalog().weather_at(clock, n, now));
        let sun = clock.at(now).solar_light;
        for (&i, d) in &self.devices {
            grid.observe(map, point(map, i), d, sun, weather.as_ref());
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
        if self.banks.is_some()
            || self.devices.is_empty()
            || start / (60 * SECOND) == end / (60 * SECOND)
        {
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
        self.grid_at(self.player)
    }

    pub fn grid_at(&self, at: Point) -> Option<GridPower> {
        self.grid_in_zone(self.active_zone(), at)
    }

    pub(crate) fn grid_in_zone(&self, zone: &str, at: Point) -> Option<GridPower> {
        let s = self.settlement.as_ref()?;
        // The wires of a new world join tiles, but its squares keep the store.
        if self.has_native_networks() {
            return self.native_power(zone, at);
        }
        Some(s.zones.get(zone)?.power(
            self.zone_map(zone)?,
            s.calendar,
            self.elapsed_moves,
            self.environment.as_ref().map(|e| e.seed),
        ))
    }

    /// The network of this square and its usable energy, or `None` without
    /// settlement.
    pub(in crate::world) fn grid_store(&self, p: Point) -> Option<(Option<[i32; 3]>, u64)> {
        if self.has_native_networks() {
            return self.native_store(p).map(|(root, kj)| (Some(root), kj));
        }
        self.grid_at(p).map(|grid| (None, grid.stored_kj))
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
        if (self.has_native_networks()
            || self.food_temperature_enabled()
                && (target.flags.contains("FRIDGE") || target.flags.contains("FREEZER")))
            && matches!(target.site.device,Some(Device::Steady {kj,..}) if kj>0)
        {
            anyhow::ensure!(
                self.grid_at(p).is_some_and(|grid| grid.available_kj() > 0),
                "appliance has no power"
            );
        }
        cell.furniture = Some(target);
        self.edit_site(p, cell);
        self.work(self.elapsed_cost(100))
    }

    fn accessible_charger(&self) -> Option<(Point, u32)> {
        let site = self.site()?;
        let native = self.has_native_networks();
        let grids = native.then(|| self.native_grids(self.elapsed_moves));
        let zone = self.active_zone();
        site.devices
            .iter()
            .filter_map(|(&i, device)| {
                let p = point(&self.map, i);
                if !matches!(device,Device::Charger{watts} if *watts>0) || !self.can_access_items(p)
                {
                    return None;
                }
                let stored = if let Some(grids) = &grids {
                    self.native_power_from(grids, zone, p)?.available_kj()
                } else {
                    site.stored_kj
                };
                let energy = stored.min(u64::from(u32::MAX)) as u32;
                (energy != 0).then_some((p, energy))
            })
            .max_by_key(|(_, n)| *n)
    }

    pub(in crate::world) fn grid_charge_available(&self) -> u32 {
        self.accessible_charger().map_or(0, |(_, n)| n)
    }

    pub(in crate::world) fn draw_grid_charge(&mut self, added: u32) {
        let (p, available) = self
            .accessible_charger()
            .expect("validated charging station");
        debug_assert!(added <= available);
        self.draw_at(p, added);
    }

    pub(in crate::world) fn draw_at(&mut self, p: Point, added: u32) {
        if self.has_native_networks() {
            self.draw_native(None, p, added);
        } else {
            self.site_mut().stored_kj -= u64::from(added);
        }
    }

    /// Put energy back into the grid of this square. What the batteries
    /// cannot hold is lost.
    pub(in crate::world) fn charge_at(&mut self, p: Point, kj: u64) {
        if self.has_native_networks() {
            self.charge_native(p, kj);
        } else if self.settlement.is_some() {
            let site = self.site_mut();
            let room = site.capacity().saturating_sub(site.stored_kj);
            site.stored_kj += kj.min(room);
        }
    }
}

impl GridPower {
    pub(super) fn observe(
        &mut self,
        map: &Map<'_>,
        p: Point,
        d: &Device,
        mut sunlight: f32,
        weather: Option<&crate::Weather>,
    ) {
        if sunlight > 0. {
            sunlight = (sunlight + weather.map_or(0., |w| f32::from(w.light_modifier))).max(0.);
        }
        let outdoors = map.outdoors(p);
        match *d {
            Device::Solar { watts } if outdoors => {
                self.solar_watts += (watts as f32 * sunlight / 100.0) as u64
            }
            Device::Wind { watts } if outdoors => {
                let from = p;
                let speed = weather.map_or(1., |w| {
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
                self.wind_watts += (f64::from(watts) * speed).round() as u64;
            }
            Device::Charger { .. } => self.chargers += 1,
            Device::Steady { kj, .. } => {
                self.steady_watts[usize::from(kj < 0)] += u64::from(kj.unsigned_abs());
            }
            _ => {}
        }
    }
}
