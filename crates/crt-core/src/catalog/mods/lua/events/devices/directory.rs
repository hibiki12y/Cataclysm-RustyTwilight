//! Reconstruct the mod's flat list from physical devices. Rust keeps the
//! owning map and local square for every projected Lua coordinate.
use super::{Network, Point, Station, Tripoint};
use crate::overmap::{
    LevelCoord, Overmap, RegionCoord, SiteStairs, Vertical, REGION_SIZE, SECTOR_SIZE,
};
use crate::World;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

pub(super) const MAX_ENTRIES: usize = 128;

#[derive(Clone)]
pub(super) struct Anchor {
    pub zone: String,
    pub point: Point,
    pub absolute: Tripoint,
}
pub(super) struct Power {
    pub location: Anchor,
    pub state: Station,
}

#[derive(Default)]
pub(super) struct Directory {
    pub rates: super::Rates,
    pub anchors: Vec<Anchor>,
    pub stations: Vec<Power>,
}

/// The tower, shelter and starting scenario can occupy different surface
/// tiles even though they all have the same region id. Recompute them
/// from the campaign seed on every load, never from the save's Lua table.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::catalog::mods::lua::events) struct Origins {
    shelter: Option<Point>,
    tower: Option<Point>,
    scenario: Option<Point>,
}

impl Origins {
    pub(super) fn new(valley: Option<&Overmap>, scenario: Option<Point>) -> Self {
        Self {
            shelter: valley.and_then(|m| m.vertical_access(Vertical::Down)),
            tower: valley.and_then(|m| m.vertical_access(Vertical::Up)),
            scenario,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::catalog::mods::lua::events) struct Projection<'a> {
    pub world: &'a World<'a>,
    pub origins: Origins,
}

impl Projection<'_> {
    pub(in crate::catalog::mods::lua::events) fn locate(
        self,
        zone: &str,
        p: Point,
    ) -> Result<Tripoint> {
        let map = self.world.zone_map(zone).context("unknown device map")?;
        let z = map.elevation();
        if let Some([x, y, h]) = map.absolute_position(p) {
            return Ok(Tripoint(x, y, h));
        }
        let coord = LevelCoord::travel_zone(zone).context("device on an unlocated map")?;
        ensure!(coord.z == z, "device floor does not match its zone");
        let region = coord.region;
        if region == RegionCoord::VALLEY {
            let sector = if SiteStairs::lab_depth(zone).is_some() {
                self.origins.scenario
            } else if z < 0 {
                self.origins.shelter
            } else if z > 0 {
                self.origins.tower
            } else {
                None
            };
            let offset = |n: u16, x: u16| i32::from(n / SECTOR_SIZE * SECTOR_SIZE) + i32::from(x);
            let origin = sector.unwrap_or(Point { x: 0, y: 0 });
            return Ok(Tripoint(
                offset(origin.x, p.x),
                offset(origin.y, p.y),
                i32::from(z),
            ));
        }
        // The valley occupies five OMTs per axis. The first outer maps are
        // adjacent to its west/north (-1) or east/south (+5) boundaries.
        let axis = |n: i32, x: u16| {
            let omt = match n.cmp(&0) {
                std::cmp::Ordering::Less => i64::from(n),
                std::cmp::Ordering::Equal => i64::from(REGION_SIZE / 2),
                std::cmp::Ordering::Greater => i64::from(n) + i64::from(REGION_SIZE) - 1,
            };
            i32::try_from(omt * i64::from(SECTOR_SIZE) + i64::from(x))
                .context("device outside world coordinates")
        };
        Ok(Tripoint(
            axis(region.x, p.x)?,
            axis(region.y, p.y)?,
            i32::from(z),
        ))
    }
}

impl Directory {
    pub fn local(zone: &str, net: &Network) -> Result<Self> {
        let mut view = Self::default();
        view.extend(zone, net, None)?;
        Ok(view)
    }
    pub fn linked(zones: &BTreeMap<String, Network>, coords: Projection) -> Result<Self> {
        let mut view = Self::default();
        for (zone, net) in zones {
            view.extend(zone, net, Some(coords))?;
        }
        Ok(view)
    }
    fn extend(&mut self, zone: &str, net: &Network, coords: Option<Projection>) -> Result<()> {
        ensure!(
            self.anchors.len() + net.anchors.len() <= MAX_ENTRIES
                && self.stations.len() + net.stations.len() <= MAX_ENTRIES,
            "too many devices for Lua menus"
        );
        let pin = |point| -> Result<_> {
            Ok(Anchor {
                zone: zone.to_owned(),
                point,
                absolute: match coords {
                    Some(c) => c.locate(zone, point)?,
                    None => Tripoint::new(point, net.z),
                },
            })
        };
        for &p in &net.anchors {
            self.anchors.push(pin(p)?);
        }
        for s in &net.stations {
            self.stations.push(Power {
                location: pin(s.pos)?,
                state: s.clone(),
            });
        }
        Ok(())
    }
    pub fn charge(&mut self, now: u64) -> Result<()> {
        for p in &mut self.stations {
            p.state.charge_until(now, self.rates)?;
        }
        Ok(())
    }
    pub fn write_back(self, storage: &mut super::Storage, id: &str) -> Result<()> {
        // Copy back by the immutable owner and local position. Selection
        // indexes in Lua skip stations that cannot afford a specific trip.
        let mut dirty = BTreeMap::new();
        for p in self.stations {
            let zone = p.location.zone;
            let net = match dirty.entry(zone) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let original = storage
                        .networks(id)
                        .and_then(|nets| nets.get(e.key()))
                        .context("unknown station owner")?;
                    e.insert(original.clone())
                }
            };
            let stored = net
                .stations
                .iter_mut()
                .find(|s| s.pos == p.location.point)
                .context("stale station")?;
            *stored = p.state;
        }
        for (zone, net) in dirty {
            storage.set_network(id, &zone, net)?;
        }
        Ok(())
    }
}
