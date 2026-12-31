//! Persistent, lazily generated maps above or below a campaign region.
use super::{Frontier, Overmap, RegionCoord, Site, SiteStairs, SECTOR_SIZE};
use crate::{
    random::Random, Catalog, Cell, Distance, Map, MapLibrary, Point, World, WorldSnapshot,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LevelCoord {
    pub region: RegionCoord,
    pub z: i8,
}

impl LevelCoord {
    pub const fn surface(region: RegionCoord) -> Self {
        Self { region, z: 0 }
    }
    pub fn neighbor(self, dir: Vertical) -> Option<Self> {
        let z = self.z.checked_add(dir.delta())?;
        (-10..=10).contains(&z).then_some(Self { z, ..self })
    }
    pub fn zone_id(self) -> String {
        if self.z == 0 {
            return self.region.zone_id();
        }
        format!("level/{}/{}/{}", self.region.x, self.region.y, self.z)
    }
    /// Whether two maps of a campaign are floors over the same ground.
    pub fn same_column(a: &str, b: &str) -> bool {
        let both = Self::travel_zone(a).zip(Self::travel_zone(b));
        both.is_some_and(|(a, b)| a.region == b.region)
    }
    /// Scenario staircases occupy the valley column while retaining their
    /// own identifiers, independently of the shelter's basement.
    pub(crate) fn on_map(id: &str, map: &Map) -> Option<Self> {
        if map.native.is_some() {
            return Some(Self {
                region: RegionCoord::VALLEY,
                z: map.elevation(),
            });
        }
        Self::travel_zone(id)
    }
    /// Resolve a travel destination, including separate scenario cellars and lab floors.
    pub fn travel_zone(id: &str) -> Option<Self> {
        if let Some(depth) = SiteStairs::lab_depth(id) {
            Some(Self {
                region: RegionCoord::VALLEY,
                z: -depth,
            })
        } else {
            Self::from_zone_id(id)
        }
    }
    pub fn from_zone_id(id: &str) -> Option<Self> {
        if let Some(region) = RegionCoord::from_zone_id(id) {
            return Some(Self::surface(region));
        }
        let mut parts = id.strip_prefix("level/")?.split('/');
        let region = RegionCoord::new(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let z = parts.next()?.parse::<i8>().ok()?;
        let coord = Self { region, z };
        ((-10..=10).contains(&z) && coord.zone_id() == id).then_some(coord)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vertical {
    Up,
    Down,
}

impl Vertical {
    fn delta(self) -> i8 {
        match self {
            Self::Up => 1,
            Self::Down => -1,
        }
    }
    pub(crate) fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }
    /// GOES_DOWN on deep water is a diving transition, not a stairway.
    pub fn available(self, cell: Cell<'_>) -> bool {
        let flag = |name: &str| {
            cell.terrain.flags.contains(name)
                || cell.furniture.is_some_and(|f| f.flags.contains(name))
        };
        cell.move_cost().is_some()
            && !flag("NO_FLOOR")
            && !flag("DEEP_WATER")
            && !flag("WATER_CUBE")
            && flag(match self {
                Self::Up => "GOES_UP",
                Self::Down => "GOES_DOWN",
            })
    }
}

#[derive(Debug)]
pub struct LevelRegion<'a> {
    pub coord: LevelCoord,
    pub seed: u64,
    pub map_id: String,
    /// Optional nested rooms were unavailable. The original rows, terrain,
    /// furniture, item groups and direct spawn rules are still applied.
    pub base_only: bool,
    pub world: World<'a>,
}

impl Overmap {
    /// A position in the original mirrored building footprint. Both access
    /// squares are clear flooring away from the charger, relay and supplies.
    pub fn vertical_access(&self, dir: Vertical) -> Option<Point> {
        let site = match dir {
            Vertical::Down => Site::Shelter,
            Vertical::Up => Site::Tower,
        };
        let sector = Self::sector_of(self.landmark(site)?);
        Some(self.sector(sector)?.square(sector, 4, 4))
    }

    /// Use this generator for new layered campaigns only. The original valley
    /// and its map fingerprint remain available for older checkpoints.
    pub fn generate_layered<'a>(&self, data: &'a Catalog) -> Result<Map<'a>> {
        let mut map = self.generate_homestead(data)?;
        for (dir, id) in [
            (Vertical::Down, "t_stairs_down"),
            (Vertical::Up, "t_ladder_up"),
        ] {
            let point = self.vertical_access(dir).context("missing valley stairs")?;
            let mut cell = map.at(point).context("stairs outside valley")?;
            // The shelter light hangs from the ceiling above the stairwell.
            ensure!(
                cell.move_cost().is_some()
                    && cell.furniture.map_or(true, |f| f.id == "f_olight_off"),
                "blocked valley stairs"
            );
            cell.terrain = data.terrain(id).with_context(|| format!("missing {id}"))?;
            map.rebuild_tile(point, cell);
        }
        Ok(map)
    }
}

impl SiteStairs {
    /// Dispatch a scenario stair before consulting the shelter and tower.
    pub fn matches_vertical(&self, world: &World<'_>, dir: Vertical) -> bool {
        match (world.active_zone(), dir) {
            ("valley", Vertical::Down) => !self.ascent_only && world.player() == self.down,
            (Self::ZONE, Vertical::Up) => world.player() == self.up,
            _ => false,
        }
    }
}

impl World<'_> {
    /// Scenario cellars are separate maps sharing their surface's region.
    pub fn elevation(&self) -> i8 {
        self.map().elevation()
    }

    pub fn level_coord(&self) -> Option<LevelCoord> {
        if self.map().native.is_some() {
            return LevelCoord::on_map(self.active_zone(), self.map());
        }
        LevelCoord::from_zone_id(self.active_zone())
    }

    /// Check the live square before generating a destination. A blocked
    /// landing can still prevent an otherwise valid transition.
    pub fn can_travel_vertical(&self, dir: Vertical) -> bool {
        if self.map().native.is_some() {
            return self.can_travel_native(dir);
        }
        self.can_start_vertical(dir)
    }

    pub(crate) fn can_start_vertical(&self, dir: Vertical) -> bool {
        self.hp() > 0
            && self.active_explosives().is_empty()
            && self.boarded_vehicle().is_none()
            && self.level_coord().and_then(|c| c.neighbor(dir)).is_some()
            && self
                .map()
                .at(self.player())
                .is_some_and(|cell| dir.available(cell) || self.can_swim_up_from(dir, cell))
    }

    /// Validate the vertical portion of a restored campaign's travel graph.
    /// The surface road network is checked separately by the campaign.
    pub fn validate_layered_zones(&self) -> Result<()> {
        self.validate_site_zones(None)
    }

    /// Accept exactly the lower zone selected by the regenerated start, with
    /// both original landings intact. Other floors must still form complete columns.
    pub fn validate_site_zones(&self, stairs: Option<&SiteStairs>) -> Result<()> {
        let pocket_ok = self.in_wave(crate::world::gates::ITEMS_POCKET_DIMENSION);
        if self.map().native.is_some()
            || (pocket_ok
                && self.pocket_boundary(self.active_zone()).is_some()
                && self
                    .zone_map(self.initial_zone_id())
                    .is_some_and(|m| m.native.is_some()))
        {
            ensure!(stairs.is_none(), "native maps cannot use generated stairs");
            return self.validate_native_floors();
        }
        if let Some(pair) = stairs {
            for (id, at, dir) in [
                ("valley", pair.down, Vertical::Down),
                (SiteStairs::ZONE, pair.up, Vertical::Up),
            ] {
                ensure!(
                    self.zone_map(id)
                        .and_then(|m| m.at(at))
                        .is_some_and(|c| if id == "valley" {
                            pair.surface_landing(c)
                        } else {
                            dir.available(c)
                        }),
                    "invalid scenario stairs in {id}"
                );
            }
        }
        let deep_lab = stairs.filter(|s| s.multi_level_lab() && self.layered_floors_enabled());
        if let Some(stairs) = deep_lab {
            stairs.validate_lab(self)?;
        }
        let coords = self
            .visited_zones()
            .filter(|id| !(pocket_ok && self.pocket_boundary(id).is_some()))
            .filter(|id| deep_lab.is_none() || SiteStairs::lab_depth(id).is_none())
            .filter(|id| stairs.is_none() || *id != SiteStairs::ZONE)
            .map(|id| LevelCoord::from_zone_id(id).context("invalid campaign floor id"))
            .collect::<Result<BTreeSet<_>>>()?;
        for coord in coords.iter().filter(|c| c.z != 0) {
            let map = self.zone_map(&coord.zone_id()).context("missing floor")?;
            if map.is_tunnel() {
                continue;
            }
            if coord.z == 1
                && coord.region == super::Building::REGION
                && self.connected_mill_roof(map)
            {
                continue;
            }
            if let Some(z) = map.lift_level(Vertical::Up) {
                ensure!(
                    map.hub_stop().is_none() || self.hub_clearance(),
                    "unauthorized Hub floor"
                );
                let upper = LevelCoord { z, ..*coord };
                let surface = self
                    .zone_map(&upper.zone_id())
                    .context("missing upper lift landing")?;
                ensure!(
                    (0..map.height()).any(|y| (0..map.width())
                        .any(|x| map.lift_to(Point { x, y }, surface).is_some())),
                    "disconnected lift"
                );
                continue;
            }
            let next = LevelCoord {
                z: coord.z - coord.z.signum(),
                ..*coord
            };
            let toward_ground = if coord.z > 0 {
                Vertical::Down
            } else {
                Vertical::Up
            };
            // An aircraft needs no stairs to come here, only the floor between.
            if coord.z > 0
                && self.is_bare_floor(&coord.zone_id())
                && self.in_wave(crate::world::gates::V_FLIGHT)
                && self.zone_map(&next.zone_id()).is_some()
            {
                continue;
            }
            let half_ramp = coord.z > 0
                && self.is_bare_floor(&coord.zone_id())
                && self.in_wave(crate::world::gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS)
                && self
                    .zone_map(&next.zone_id())
                    .zip(self.zone_map(&coord.zone_id()))
                    .is_some_and(|(low, high)| {
                        (0..low.height()).any(|y| {
                            (0..low.width()).any(|x| {
                                let p = Point { x, y };
                                low.at(p).is_some_and(|c| c.terrain.id == "t_ramp_up_low")
                                    && high
                                        .at(p)
                                        .is_some_and(|c| c.terrain.id == "t_ramp_down_low")
                            })
                        })
                    });
            let deck = self.floor_for_decks(i32::from(coord.z))
                && self.is_bare_floor(&coord.zone_id())
                && self.zone_map(&next.zone_id()).is_some();
            if half_ramp || deck {
                continue;
            }
            for (floor, dir) in [(*coord, toward_ground), (next, toward_ground.opposite())] {
                let map = self
                    .zone_map(&floor.zone_id())
                    .context("disconnected floor")?;
                ensure!(
                    (0..map.height()).any(|y| (0..map.width()).any(|x| map
                        .at(Point { x, y })
                        .is_some_and(|c| dir.available(c) || self.ramp_connects(c, dir)))),
                    "missing staircase in {}",
                    floor.zone_id()
                );
            }
        }
        Ok(())
    }
}

fn manhole_cover(map: &Map<'_>) -> Option<Point> {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .find(|&p| map.at(p).is_some_and(|c| c.terrain.id == "t_manhole_cover"))
}

pub(crate) fn closest(
    map: &Map<'_>,
    origin: Point,
    dir: Vertical,
    mode: Distance,
) -> Option<Point> {
    // game::find_stairs prefers the exact counterpart, then the nearest
    // opposite stair in the current overmap tile. Later ties win.
    if map.at(origin).is_some_and(|cell| dir.available(cell)) {
        return Some(origin);
    }
    let start = Overmap::sector_of(origin);
    let x0 = start.x * SECTOR_SIZE;
    let y0 = start.y * SECTOR_SIZE;
    let mut best = None;
    let mut distance = u16::MAX;
    for y in y0..y0.saturating_add(SECTOR_SIZE).min(map.height()) {
        for x in x0..x0.saturating_add(SECTOR_SIZE).min(map.width()) {
            let p = Point { x, y };
            if !map.at(p).is_some_and(|cell| dir.available(cell)) {
                continue;
            }
            let dx = x.abs_diff(origin.x);
            let dy = y.abs_diff(origin.y);
            // rl_dist includes the one-level vertical displacement.
            let d = match mode {
                Distance::Circular => f64::from(dx * dx + dy * dy + 1).sqrt().round() as u16,
                Distance::Square => dx.max(dy).max(1),
            };
            if d <= distance {
                distance = d;
                best = Some(p);
            }
        }
    }
    best
}

impl Frontier {
    /// Column lookup uses the original surface roll, including on restore
    /// when the checkpoint can list an upper floor before its ground floor.
    pub fn generate_level<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        coord: LevelCoord,
    ) -> Result<LevelRegion<'a>> {
        ensure!(
            coord.z != 0 && (-10..=10).contains(&coord.z),
            "expected a non-surface floor"
        );
        ensure!(
            self.allows_region(coord.region),
            "outside the starting overmap"
        );
        if let Some(tunnel) = self.tunnel(coord) {
            let (world, seed) = self.tunnel_map(data, coord, tunnel)?;
            return Ok(LevelRegion {
                coord,
                seed,
                map_id: tunnel.map_id(),
                base_only: false,
                world,
            });
        }
        let surface = if coord.region == RegionCoord::VALLEY {
            if coord.z < 0 {
                "shelter".into()
            } else {
                "radio_tower_1".into()
            }
        } else {
            let surface = self.generate(data, maps, coord.region)?;
            let dir = if coord.z < 0 {
                Vertical::Down
            } else {
                Vertical::Up
            };
            ensure!(
                closest(
                    &surface.generated.map,
                    Point { x: 0, y: 0 },
                    dir,
                    Distance::default()
                )
                .is_some(),
                "no surface staircase in {}",
                surface.map_id
            );
            surface.map_id
        };
        let id = maps
            .level_id(&surface, coord.z)
            .with_context(|| format!("no floor {} for {surface}", coord.z))?;
        let seed = Random(
            self.region_seed(coord.region) ^ 0x6c65_7665_6c00_0000 ^ u64::from(coord.z as u8),
        )
        .next();
        let around = self.neighbors(coord.region).with("above", surface.as_str());
        let (mut generated, base_only) = maps.build_level(data, id, seed, &around, coord.z)?;
        generated.map.set_elevation(coord.z);
        let world = World::from_sector(generated, seed)?;
        let back = if coord.z < 0 {
            Vertical::Up
        } else {
            Vertical::Down
        };
        ensure!(
            closest(world.map(), Point { x: 0, y: 0 }, back, world.distance).is_some(),
            "no return staircase in {id}"
        );
        Ok(LevelRegion {
            coord,
            seed,
            map_id: id.to_owned(),
            base_only,
            world,
        })
    }

    /// Spend the ordinary BN stair cost on the destination floor. Parked
    /// items, monsters and door changes resume through the same zone swap
    /// as horizontal travel. A failed transition is free.
    pub fn travel_vertical(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        dir: Vertical,
    ) -> Result<LevelCoord> {
        if world.map().native.is_some() {
            world.travel_native(dir)?;
            return world.level_coord().context("missing native destination");
        }
        ensure!(
            world.can_travel_vertical(dir),
            "no accessible stairs in that direction"
        );
        let from = world.level_coord().context("not a campaign region")?;
        if from == LevelCoord::surface(RegionCoord::VALLEY) {
            // Other buildings in the valley can have stairs of their own.
            // They cannot lead to the radio tower or the shelter by accident.
            ensure!(
                Overmap::new(self.region_seed(from.region)).vertical_access(dir)
                    == Some(world.player()),
                "not at the valley portal"
            );
        }
        let to = from.neighbor(dir).context("floor outside overmap")?;
        let id = to.zone_id();
        let fresh = if world.zone_map(&id).is_none() {
            ensure!(
                world.visited_zones().count() < WorldSnapshot::MAX_ZONES,
                "visited region limit reached"
            );
            let data = world.map().catalog();
            // A sewer or cavern can lead below a region that nobody has walked through.
            Some(if to.z == 0 {
                let surface = self.generate(data, maps, to.region)?;
                World::from_sector(surface.generated, surface.seed)?
            } else {
                self.generate_level(data, maps, to)?.world
            })
        } else {
            None
        };
        let destination = fresh
            .as_ref()
            .map(World::map)
            .or_else(|| world.zone_map(&id))
            .context("missing destination map")?;
        let origin = if to.region == RegionCoord::VALLEY && to.z == 0 {
            Overmap::new(self.region_seed(to.region))
                .vertical_access(dir.opposite())
                .context("missing valley landing")?
        } else {
            Point {
                x: world.player().x % SECTOR_SIZE,
                y: world.player().y % SECTOR_SIZE,
            }
        };
        let stairs = closest(destination, origin, dir.opposite(), world.distance);
        // BN climbs out through a closed manhole and pushes its cover aside.
        let cover = if stairs.is_none()
            && dir == Vertical::Up
            && matches!(self.tunnel(from), Some(super::Tunnel::Sewer { .. }))
        {
            manhole_cover(destination)
        } else {
            None
        };
        let arrival = stairs.or(cover).context("missing return stairs")?;
        let cost = world.elapsed_cost(MOVES_PER_TURN);
        world.enter_zone_at(&id, fresh, arrival)?;
        if cover.is_some() {
            world.push_off_manhole_cover(arrival)?;
        }
        world.advance_travel(cost)?;
        Ok(to)
    }
}
