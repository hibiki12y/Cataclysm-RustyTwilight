//! Optional scenario rules that preserve difficult exits. Old saves continue
//! to use the original bidirectional-only choices in prepare_start.
use super::{paint, SiteCatalog, SiteStairs, SiteStart};
use crate::{
    overmap::{Overmap, Vertical, SECTOR_SIZE},
    random::Random,
    Distance, MapLibrary, Point, StartSite, World,
};
use anyhow::Result;

impl SiteCatalog {
    /// Generate the terrain and its fixed scenario extra as a single site.
    /// Keep the selected site if the extra is unavailable or blocks the exit.
    pub fn prepare_scenario<'a>(
        &self,
        world: &mut World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
        extra: &str,
    ) -> Result<SiteStart<'a>> {
        let mut ordinary = world.clone();
        let mut start =
            self.prepare_expedition(&mut ordinary, region, maps, location, candidates)?;
        if start.site.fallback
            || start.stairs.is_some()
            || start.building.is_some()
            || !world.start_with_extra(maps, &mut start.site, extra, region.seed())?
        {
            *world = ordinary;
        }
        Ok(start)
    }

    /// Resolve constrained starts as well as ordinary two-way basements. A caller
    /// should warn before an ascent_only transition, as BN's find_or_make_stairs does.
    pub fn prepare_expedition<'a>(
        &self,
        world: &mut World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<SiteStart<'a>> {
        let mut start =
            self.prepare_legacy_expedition(world, region, maps, location, candidates)?;
        if start.site.fallback {
            if let Some(selected) = crate::overmap::BuildingStart::select(
                self,
                world,
                maps,
                location,
                candidates,
                region.seed(),
            ) {
                start = selected;
            }
        }
        Ok(start)
    }

    /// Regenerate a campaign saved before buildings could host scenario starts.
    pub fn prepare_legacy_expedition<'a>(
        &self,
        world: &mut World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<SiteStart<'a>> {
        let mut valley = world.clone();
        let mut start = self.prepare_valley(&mut valley, region, maps, location, candidates)?;
        if start.site.fallback {
            let id = self.terrain.target(location).unwrap_or_default();
            match id {
                "island_sand" | "mi-go_camp1" => {
                    let mut rng = Random(region.seed() ^ 0x6973_6c61_6e64_0001);
                    for seed in std::iter::once(region.seed()).chain((0..8).map(|_| rng.next())) {
                        let Ok(zone) = maps
                            .build_expedition(world.map().catalog(), id, seed)
                            .and_then(|g| World::from_sector(g, seed))
                        else {
                            continue;
                        };
                        let mut trial = world.clone();
                        let site = trial.start_with_sector(region, location, id, &zone)?;
                        if !site.fallback {
                            valley = trial;
                            start.site = site;
                            break;
                        }
                    }
                }
                "basement" | "basement_hidden_lab_stairs" if candidates.iter().any(|c| c == id) => {
                    if let Some((next, stairs)) = self.legacy_basement(world, region, maps, id) {
                        valley = next;
                        start = SiteStart {
                            site: StartSite {
                                map: id.into(),
                                position: stairs.up,
                                fallback: false,
                            },
                            stairs: Some(stairs),
                            building: None,
                        };
                    }
                }
                id if maps.lab_method(id) => {
                    if let Some((next, stairs)) = super::lab::prepare(world, region, maps, id) {
                        valley = next;
                        start = SiteStart {
                            site: StartSite {
                                map: id.into(),
                                position: stairs.up,
                                fallback: false,
                            },
                            stairs: Some(stairs),
                            building: None,
                        };
                    }
                }
                _ => {}
            }
        }
        *world = valley;
        Ok(start)
    }

    // House 31 and 32 intentionally have no surface stairs. Both basement JSON
    // files name these houses, and the city layouts place a basement in this column.
    fn legacy_basement<'a>(
        &self,
        world: &World<'a>,
        region: &Overmap,
        maps: &MapLibrary,
        lower: &str,
    ) -> Option<(World<'a>, SiteStairs)> {
        let data = world.map().catalog();
        for id in ["house_31", "house_32"] {
            let Some(floors) = self.plans.get(id) else {
                continue;
            };
            if !floors
                .get(&-1)
                .and_then(|f| f.cells.get(&(0, 0)))
                .is_some_and(|p| p.map == "basement")
                || !floors
                    .get(&0)
                    .and_then(|f| f.cells.get(&(0, 0)))
                    .is_some_and(|p| p.map == id)
            {
                continue;
            }
            let mut valley = world.clone();
            let Ok(site) = valley.start_at_location(region, maps, "", &[id.into()]) else {
                continue;
            };
            if site.fallback {
                continue;
            }
            let sector = Overmap::sector_of(site.position);
            let mut rng = Random(region.seed() ^ 0x6261_7365_6d65_6e74);
            for seed in std::iter::once(region.seed()).chain((0..16).map(|_| rng.next())) {
                let Ok(zone) = maps
                    .build_start(data, lower, seed)
                    .and_then(|g| World::from_sector(g, seed))
                else {
                    continue;
                };
                for up in paint::points((SECTOR_SIZE, SECTOR_SIZE)) {
                    if !zone.map().at(up).is_some_and(|c| Vertical::Up.available(c))
                        || !zone.items_at(up).is_empty()
                        || zone.monsters().iter().any(|m| m.position == up)
                    {
                        continue;
                    }
                    let down = Point {
                        x: sector.x * SECTOR_SIZE + up.x,
                        y: sector.y * SECTOR_SIZE + up.y,
                    };
                    let stairs = SiteStairs {
                        surface: id.into(),
                        lower: lower.into(),
                        up,
                        down,
                        surface_seed: region.seed(),
                        lower_seed: seed,
                        ascent_only: true,
                    };
                    if valley
                        .map()
                        .at(down)
                        .is_some_and(|c| stairs.surface_landing(c))
                        && valley.items_at(down).is_empty()
                        && !valley.monsters().iter().any(|m| m.position == down)
                        && valley
                            .map()
                            .route(down, world.player(), Distance::Circular)
                            .is_some()
                    {
                        return Some((valley, stairs));
                    }
                }
            }
        }
        None
    }
}
