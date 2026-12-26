//! Require physical stairs or the explicit one-way ascent in game::find_or_make_stairs.
//! Rebuilding only the initial valley keeps snapshot restoration independent of prior visits.
use super::{paint, SiteCatalog};
use crate::{
    overmap::{BuildingStart, Overmap, SECTOR_SIZE},
    random::Random,
    Catalog, Cell, Distance, MapLibrary, Point, StartSite, World, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteStart<'a> {
    pub site: StartSite,
    pub stairs: Option<SiteStairs>,
    pub building: Option<BuildingStart<'a>>,
}

/// A separate zone avoids conflating the selected house with the valley shelter basement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteStairs {
    pub surface: String,
    pub lower: String,
    pub down: Point,
    pub up: Point,
    pub surface_seed: u64,
    pub lower_seed: u64,
    /// The original house has no return stairs. Warn before climbing out.
    pub ascent_only: bool,
}

fn stair(cell: Cell<'_>, flag: &str) -> bool {
    let has = |name: &str| {
        cell.terrain.flags.contains(name) || cell.furniture.is_some_and(|f| f.flags.contains(name))
    };
    cell.move_cost().is_some()
        && has(flag)
        && !has("NO_FLOOR")
        && !has("DEEP_WATER")
        && !has("WATER_CUBE")
}

fn free(w: &World<'_>, p: Point, flag: &str) -> bool {
    w.map().at(p).is_some_and(|c| stair(c, flag))
        && w.items_at(p).is_empty()
        && !w.monsters().iter().any(|m| m.position == p)
}

impl SiteStairs {
    pub fn surface_landing(&self, c: Cell<'_>) -> bool {
        if self.ascent_only {
            c.move_cost().is_some()
                && !["DEEP_WATER", "NO_FLOOR", "LAVA", "GOES_UP", "GOES_DOWN"]
                    .iter()
                    .any(|f| c.terrain.flags.contains(*f))
        } else {
            stair(c, "GOES_DOWN")
        }
    }

    pub const ZONE: &'static str = "scenario/lower";

    /// Generate the pristine zone for World::restore_snapshot. Unrelated zones
    /// must be dispatched to the campaign's own loader.
    pub fn generate<'a>(&self, data: &'a Catalog, maps: &MapLibrary) -> Result<World<'a>> {
        let mut generated = maps.build_expedition(data, &self.lower, self.lower_seed)?;
        generated.map.set_elevation(-1);
        let lower = World::from_sector(generated, self.lower_seed)?;
        ensure!(free(&lower, self.up, "GOES_UP"), "changed scenario landing");
        Ok(lower)
    }

    /// Only the selected pair of physical stairs belongs to this link. Movement
    /// elsewhere, including the original shelter ladder, remains independent.
    pub fn travel(&self, world: &mut World<'_>) -> Result<()> {
        let (id, at, arrival, from, to) = match world.active_zone() {
            "valley" if !self.ascent_only => {
                (Self::ZONE, self.down, self.up, "GOES_DOWN", "GOES_UP")
            }
            Self::ZONE => ("valley", self.up, self.down, "GOES_UP", "GOES_DOWN"),
            _ => anyhow::bail!("outside the scenario stairway"),
        };
        ensure!(
            world.player() == at && world.map().at(at).is_some_and(|c| stair(c, from)),
            "not at the scenario staircase"
        );
        ensure!(
            world
                .zone_map(id)
                .and_then(|m| m.at(arrival))
                .is_some_and(|c| if id == "valley" {
                    self.surface_landing(c)
                } else {
                    stair(c, to)
                }),
            "missing return stairs"
        );
        let mut next = world.clone();
        let cost = next.elapsed_cost(MOVES_PER_TURN);
        next.enter_zone_at(id, None, arrival)?;
        next.advance_travel(cost)?;
        *world = next;
        Ok(())
    }
}

impl<'a> SiteStart<'a> {
    /// Call once when starting a new run. On restore, prepare the valley again
    /// and let restore_snapshot dispatch the lower zone through SiteStairs::generate.
    pub fn activate(&self, world: &mut World<'a>, maps: &MapLibrary) -> Result<()> {
        if let Some(start) = &self.building {
            return start.activate(world, &self.site);
        }
        if let Some(stairs) = &self.stairs {
            ensure!(
                world.elapsed_moves() == 0
                    && world.active_zone() == "valley"
                    && world.visited_zones().count() == 1,
                "expected a fresh valley"
            );
            ensure!(
                world
                    .map()
                    .at(stairs.down)
                    .is_some_and(|c| stairs.surface_landing(c))
                    && world.items_at(stairs.down).is_empty()
                    && !world.monsters().iter().any(|m| m.position == stairs.down),
                "changed surface landing"
            );
            let zone = if world.layered_floors_enabled() && stairs.is_lab() {
                stairs.generate_lab_floor(world.map().catalog(), maps, SiteStairs::ZONE)?
            } else {
                stairs.generate(world.map().catalog(), maps)?
            };
            world.place_in_zone(SiteStairs::ZONE, Some(zone), stairs.up)?;
        }
        Ok(())
    }
}

impl SiteCatalog {
    fn non_surface_candidate(&self, id: &str) -> bool {
        if matches!(id, "subway" | "sewer") {
            return true;
        }
        let mut saw_ground = false;
        let mut saw_other = false;
        for floors in self.plans.values() {
            for (&z, floor) in floors {
                if floor.cells.values().any(|part| part.map == id) {
                    if z == 0 {
                        saw_ground = true;
                    } else {
                        saw_other = true;
                    }
                }
            }
        }
        saw_other && !saw_ground
    }

    /// Compose the initial valley without starting the clock or visiting another zone.
    /// For a disconnected lower floor, try its actual column before an outdoor fallback.
    pub fn prepare_start<'a>(
        &self,
        world: &mut World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<SiteStart<'a>> {
        let mut start = self.prepare_valley(world, region, maps, location, candidates)?;
        if start.site.fallback {
            if let Some(selected) =
                BuildingStart::select(self, world, maps, location, candidates, region.seed())
            {
                start = selected;
            }
        }
        Ok(start)
    }

    pub(super) fn prepare_valley<'a>(
        &self,
        world: &mut World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<SiteStart<'a>> {
        let mut surface = world.clone();
        let surface_candidates: Vec<String> = candidates
            .iter()
            .filter(|id| !self.non_surface_candidate(id))
            .cloned()
            .collect();
        let mut site = if !candidates.is_empty() && surface_candidates.is_empty() {
            StartSite {
                map: "shelter".into(),
                position: surface.player(),
                fallback: true,
            }
        } else {
            surface.start_at_location(region, maps, location, &surface_candidates)?
        };
        if site.fallback {
            for lower in candidates {
                for floors in self.plans.values() {
                    let (Some(ground), Some(below)) = (floors.get(&0), floors.get(&-1)) else {
                        continue;
                    };
                    if ground.duplicate || below.duplicate {
                        continue;
                    }
                    for (p, part) in &below.cells {
                        if part.map != *lower || part.facing != 0 {
                            continue;
                        }
                        let Some(top) = ground.cells.get(p).filter(|t| t.facing == 0) else {
                            continue;
                        };
                        if let Some((valley, stairs)) =
                            Self::link(world, region, maps, &top.map, lower)
                        {
                            *world = valley;
                            return Ok(SiteStart {
                                site: StartSite {
                                    map: lower.clone(),
                                    position: stairs.up,
                                    fallback: false,
                                },
                                stairs: Some(stairs),
                                building: None,
                            });
                        }
                    }
                }
            }
            if let Some((id, generated)) =
                self.terrain
                    .generate(world.map().catalog(), location, region.seed())?
            {
                let local = World::from_sector(generated, region.seed())?;
                let mut attempt = world.clone();
                let placed = attempt.start_with_sector(region, location, id, &local)?;
                if !placed.fallback {
                    surface = attempt;
                    site = placed;
                }
            }
        }
        *world = surface;
        Ok(SiteStart {
            site,
            stairs: None,
            building: None,
        })
    }

    fn link<'a>(
        world: &World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        surface: &str,
        lower: &str,
    ) -> Option<(World<'a>, SiteStairs)> {
        let data = world.map().catalog();
        let points = || paint::points((SECTOR_SIZE, SECTOR_SIZE));
        let mut surface_rng = Random(region.seed() ^ 0x7375_7266_6163_6501);
        // A monster can occupy the only surface stairs. Select another complete
        // layout deterministically, keeping both the actor and the stairs intact.
        let (valley, down, surface_seed) = std::iter::once(region.seed())
            .chain((0..4).map(|_| surface_rng.next()))
            .find_map(|seed| {
                let local = maps.build_start(data, surface, seed).ok()?;
                if !points().any(|p| local.map.at(p).is_some_and(|c| stair(c, "GOES_DOWN"))) {
                    return None;
                }
                let local = World::from_sector(local, seed).ok()?;
                let mut valley = world.clone();
                let site = valley.start_with_sector(region, "", surface, &local).ok()?;
                if site.fallback {
                    return None;
                }
                let sector = Overmap::sector_of(site.position);
                let down = points()
                    .map(|p| Point {
                        x: sector.x * SECTOR_SIZE + p.x,
                        y: sector.y * SECTOR_SIZE + p.y,
                    })
                    .find(|&p| {
                        free(&valley, p, "GOES_DOWN")
                            && valley
                                .map()
                                .route(p, world.player(), Distance::Circular)
                                .is_some()
                    })?;
                Some((valley, down, seed))
            })?;
        let mut rng = Random(region.seed() ^ 0x7374_6169_7273_0001);
        // A weighted variant can request loot in solid rock. Reject that roll as
        // a whole rather than silently deleting individual objects.
        for seed in std::iter::once(region.seed()).chain((0..128).map(|_| rng.next())) {
            let Ok(basement) = maps
                .build_start(data, lower, seed)
                .and_then(|g| World::from_sector(g, seed))
            else {
                continue;
            };
            let up = points()
                .filter(|&p| free(&basement, p, "GOES_UP"))
                .min_by_key(|p| {
                    let x = down.x % SECTOR_SIZE;
                    let y = down.y % SECTOR_SIZE;
                    p.x.abs_diff(x).pow(2) + p.y.abs_diff(y).pow(2)
                });
            if let Some(up) = up {
                return Some((
                    valley,
                    SiteStairs {
                        surface: surface.to_owned(),
                        lower: lower.to_owned(),
                        down,
                        up,
                        surface_seed,
                        lower_seed: seed,
                        ascent_only: false,
                    },
                ));
            }
        }
        None
    }
}
