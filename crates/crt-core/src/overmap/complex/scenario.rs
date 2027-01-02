//! Resolve a start inside its actual building. Every step towards the
//! surface uses the same stair matcher as a later trip in either direction.
use super::{closest, gate, Building, Floor, LevelCoord, SiteCatalog, SECTOR_SIZE, SIDES};
use crate::{
    overmap::{frontier::roads::safe, SiteStart, Vertical},
    random::Random,
    Direction, Distance, Map, MapLibrary, Point, StartSite, World,
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, fmt, sync::Arc};

#[derive(Clone)]
pub struct BuildingStart<'a> {
    pub building: Arc<Building<'a>>,
    pub z: i8,
    pub layout_seed: u64,
    // Each pair is the departure and arrival, in order from the start to Z0.
    stairs: Vec<(Point, Point)>,
}

impl fmt::Debug for BuildingStart<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuildingStart")
            .field("id", &self.building.id)
            .field("seed", &self.building.seed)
            .field("layout_seed", &self.layout_seed)
            .field("z", &self.z)
            .field("stairs", &self.stairs)
            .finish()
    }
}

impl PartialEq for BuildingStart<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.building.id == other.building.id
            && self.building.seed == other.building.seed
            && self.layout_seed == other.layout_seed
            && self.z == other.z
            && self.stairs == other.stairs
    }
}

impl Eq for BuildingStart<'_> {}

fn clear(w: &World<'_>, p: Point) -> bool {
    w.map().at(p).is_some_and(safe)
        && w.map().standing_cost(p).is_some()
        && w.items_at(p).is_empty()
        && w.monsters().iter().all(|m| m.position != p)
        && w.map().initial_fields().iter().all(|f| f.position != p)
        && w.map().initial_traps().iter().all(|t| t.position != p)
}

fn squares(map: &Map<'_>) -> impl Iterator<Item = Point> {
    let width = map.width();
    (0..map.height()).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
}

impl Floor<'_> {
    fn arrival(&self, p: Point, dest: &Self, dir: Vertical, distance: Distance) -> Option<Point> {
        let map = dest.initial.map();
        let origin = self.project(p, dest)?;
        map.at(origin)?;
        closest(map, origin, dir.opposite(), distance)
    }

    fn starting_square(&self, at: Point, candidates: &[String]) -> Option<StartSite> {
        let w = &self.initial;
        let reachable = w.map().connected_to(at);
        let (position, section) = self
            .sections
            .iter()
            .filter(|s| candidates.contains(&s.map))
            .flat_map(|s| {
                (0..SECTOR_SIZE).flat_map(move |y| {
                    (0..SECTOR_SIZE).map(move |x| {
                        (
                            Point {
                                x: s.origin.x + x,
                                y: s.origin.y + y,
                            },
                            s,
                        )
                    })
                })
            })
            .filter(|(p, _)| reachable(*p) && clear(w, *p))
            .min_by_key(|(p, _)| {
                let threat = w
                    .monsters()
                    .iter()
                    .any(|m| p.x.abs_diff(m.position.x).max(p.y.abs_diff(m.position.y)) < 4);
                (threat, p.x.abs_diff(at.x) + p.y.abs_diff(at.y))
            })?;
        Some(StartSite {
            map: section.map.clone(),
            position,
            fallback: false,
        })
    }
}

impl Building<'_> {
    // The lab requires its ID reader and the restaurant is intentionally
    // locked. Check the route past the door on a copy. The real lock, loot
    // and guards remain in place, including when the player returns.
    fn preview_exit<'a>(&self, map: &Map<'a>, at: Point) -> Option<Map<'a>> {
        let reached = map.connected_to(at);
        let door = match self.id.as_str() {
            "s_restaurant_foodplace" => at.neighbor(Direction::North)?,
            "lab_mutagen_6_level" => squares(map).find_map(|p| {
                if map.at(p)?.terrain.id != "t_card_science"
                    || !Direction::ALL
                        .into_iter()
                        .filter_map(|d| p.neighbor(d))
                        .any(&reached)
                {
                    return None;
                }
                SIDES.into_iter().filter_map(|d| p.neighbor(d)).find(|&q| {
                    map.at(q)
                        .is_some_and(|c| c.terrain.id == "t_door_metal_locked")
                })
            })?,
            _ => return None,
        };
        let mut cell = map
            .at(door)
            .filter(|c| c.terrain.id == "t_door_metal_locked")?;
        cell.terrain = map.catalog().terrain("t_door_metal_c")?;
        let mut preview = map.clone();
        preview.rebuild_tile(door, cell);
        Some(preview)
    }

    fn entrances(&self, at: Point) -> Option<[Option<Point>; 4]> {
        let ground = &self.floors[&0].initial;
        let map = ground.map();
        if self.id == "oil_platform" {
            // Only the western boat landing on this dry deck is an exit.
            let water = |p| {
                map.at(p)
                    .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"))
            };
            let reachable = map.connected_around(at, squares(map).filter(|&p| water(p)));
            let landing = squares(map)
                .filter(|&p| {
                    reachable(p)
                        && clear(ground, p)
                        && p.neighbor(Direction::West).is_some_and(water)
                })
                .min_by_key(|p| (p.x, p.y.abs_diff(at.y)))?;
            return Some([None, None, None, Some(landing)]);
        }
        let preview = self.preview_exit(map, at);
        let reachable = preview.as_ref().unwrap_or(map).connected_to(at);
        let gates = SIDES.map(|d| gate(ground, d, &reachable));
        gates[3]?;
        Some(gates)
    }

    fn connect(
        &self,
        z: i8,
        at: Point,
        distance: Distance,
        steps: &mut Vec<(Point, Point)>,
    ) -> Option<[Option<Point>; 4]> {
        if z == 0 {
            return self.entrances(at);
        }
        let dir = if z > 0 { Vertical::Down } else { Vertical::Up };
        let src = &self.floors[&z];
        let next = z - z.signum();
        let dest = &self.floors[&next];
        let w = &src.initial;
        let reachable = w.map().connected_to(at);
        let mut exits = squares(w.map())
            .filter(|&p| {
                reachable(p) && w.map().at(p).is_some_and(|c| dir.available(c)) && clear(w, p)
            })
            .collect::<Vec<_>>();
        exits.sort_by_key(|p| p.x.abs_diff(at.x) + p.y.abs_diff(at.y));
        for from in exits {
            let Some(to) = src.arrival(from, dest, dir, distance) else {
                continue;
            };
            if !clear(&dest.initial, to)
                || dest.arrival(to, src, dir.opposite(), distance) != Some(from)
            {
                continue;
            }
            steps.push((from, to));
            if let Some(gates) = self.connect(next, to, distance, steps) {
                return Some(gates);
            }
            steps.pop();
        }
        None
    }
}

impl<'a> BuildingStart<'a> {
    pub(crate) fn select(
        sites: &SiteCatalog,
        world: &World<'a>,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
        seed: u64,
    ) -> Option<SiteStart<'a>> {
        if candidates.is_empty()
            || (world.wave().is_some() && !world.in_wave(crate::world::gates::W_MAPGEN_LEVELS))
        {
            return None;
        }
        let options = sites.scenario_options(
            location,
            candidates,
            world.in_wave(crate::world::gates::W_SCENARIO_MULTIFLOOR_START),
        );
        if options.is_empty() {
            return None;
        }
        let first = (seed % options.len() as u64) as usize;
        // Preserve the order of every previously playable layout. Some
        // worlds roll only blocked stairs, sealed exits or inaccessible ID
        // cards. In that case every world can try the same reserve, rotated
        // by world seed. Each candidate must pass the full route checks.
        let mut rng = Random(seed ^ 0x7363_656e_6172_696f);
        let local = std::iter::once(seed).chain((0..8).map(|_| rng.next()));
        let mut shared = Random(0x7265_7365_7276_6501);
        let mut reserve: [u64; 16] = std::array::from_fn(|_| shared.next());
        let offset = (seed % reserve.len() as u64) as usize;
        reserve.rotate_left(offset);
        for layout_seed in local.chain(reserve) {
            for &option in options[first..].iter().chain(&options[..first]) {
                if let Ok(start) =
                    Self::build(sites, world, maps, option, seed, layout_seed, candidates)
                {
                    return Some(start);
                }
            }
        }
        None
    }

    fn build(
        sites: &SiteCatalog,
        world: &World<'a>,
        maps: &MapLibrary,
        (id, z): (&str, i8),
        seed: u64,
        layout_seed: u64,
        candidates: &[String],
    ) -> Result<SiteStart<'a>> {
        let data = world.map().catalog();
        let mut floors = BTreeMap::new();
        for level in 0.min(z)..=0.max(z) {
            let layer = sites.scenario_floor(data, maps, id, level, layout_seed)?;
            let initial = World::from_sector(layer.generated, layout_seed)
                .with_context(|| format!("populating {id} {level}"))?;
            floors.insert(
                level,
                Floor {
                    initial,
                    offset: layer.offset,
                    sections: layer.sections,
                },
            );
        }
        let mut building = Building {
            id: id.into(),
            seed,
            floors,
            gates: [None; 4],
            encounter: None,
        };
        let top = &building.floors[&z];
        let w = &top.initial;
        let dir = if z > 0 { Vertical::Down } else { Vertical::Up };
        let mut stairs = Vec::new();
        let (site, gates) = squares(w.map())
            .filter(|&p| w.map().at(p).is_some_and(|c| dir.available(c)) && clear(w, p))
            .find_map(|p| {
                let gates = building.connect(z, p, world.distance, &mut stairs)?;
                let from = stairs[0].0;
                if SiteCatalog::scenario_has_key(id, w, from) {
                    if let Some(site) = top.starting_square(from, candidates) {
                        return Some((site, gates));
                    }
                }
                stairs.clear();
                None
            })
            .context("no connected start")?;
        building.gates = gates;
        Ok(SiteStart {
            site,
            stairs: None,
            building: Some(Self {
                building: Arc::new(building),
                z,
                layout_seed,
                stairs,
            }),
        })
    }

    /// Pairs of stair squares in start-to-surface order.
    pub fn stairs(&self) -> &[(Point, Point)] {
        &self.stairs
    }

    /// A start visits every floor on the way in. The live column must
    /// retain both halves of its stairs even after the player has left it.
    pub fn validate(&self, world: &World<'_>) -> Result<()> {
        let mut level = LevelCoord {
            region: Building::REGION,
            z: self.z,
        };
        let dir = if self.z > 0 {
            Vertical::Down
        } else {
            Vertical::Up
        };
        for &(from, to) in &self.stairs {
            let next = level.neighbor(dir).context("invalid start floor")?;
            for (at, p, direction) in [(level, from, dir), (next, to, dir.opposite())] {
                ensure!(
                    world
                        .zone_map(&at.zone_id())
                        .and_then(|m| m.at(p))
                        .is_some_and(|c| direction.available(c)),
                    "missing scenario stair on floor {}",
                    at.z
                );
            }
            level = next;
        }
        ensure!(level.z == 0, "incomplete scenario column");
        Ok(())
    }

    pub(crate) fn activate(&self, world: &mut World<'a>, site: &StartSite) -> Result<()> {
        ensure!(
            world.elapsed_moves() == 0
                && world.active_zone() == "valley"
                && world.visited_zones().count() == 1,
            "expected a fresh valley"
        );
        let mut next = world.clone();
        let mut level = LevelCoord::surface(Building::REGION);
        for &(_, arrival) in self.stairs.iter().rev() {
            next.place_in_zone(
                &level.zone_id(),
                Some(self.building.fresh(level.z)?),
                arrival,
            )?;
            let sections = self.building.sections(level.z);
            if next.community_enabled() {
                next.populate_residents(sections, self.building.seed)?;
            }
            if next.vehicles_enabled() {
                next.populate_vehicle_sections(sections, self.building.seed)?;
            }
            level.z += self.z.signum();
        }
        ensure!(level.z == self.z, "wrong starting floor");
        next.place_in_zone(
            &level.zone_id(),
            Some(self.building.fresh(self.z)?),
            site.position,
        )?;
        *world = next;
        Ok(())
    }
}
