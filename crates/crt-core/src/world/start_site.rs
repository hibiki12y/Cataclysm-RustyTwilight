//! Use the scenario's BN site inside a non-landmark sector. The shelter,
//! bridge crossings and exits remain available for the same campaign.
mod boarded;
mod conditions;
mod placement;
mod profession;

use super::World;
use crate::{
    overmap::{Landscape, Overmap, REGION_SIZE, SECTOR_SIZE},
    Direction, MapLibrary, Point,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartSite {
    pub map: String,
    pub position: Point,
    pub fallback: bool,
}

fn center_distance(p: Point) -> u16 {
    p.x.abs_diff(SECTOR_SIZE / 2) + p.y.abs_diff(SECTOR_SIZE / 2)
}

fn sector_points() -> impl Iterator<Item = Point> {
    (0..SECTOR_SIZE).flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
}

fn translated(origin: Point, p: Point) -> Point {
    Point {
        x: origin.x + p.x,
        y: origin.y + p.y,
    }
}

impl<'a> World<'a> {
    pub fn start_in_valley(
        &mut self,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<StartSite> {
        let data = self.map.catalog();
        self.start_site(region, location, candidates, false, |id| {
            Self::from_sector(
                maps.build_populated(data, id, region.seed())?,
                region.seed(),
            )
        })
    }

    /// Rebuild the selected surface sector with its scenario extra before
    /// choosing a safe player square. Wild fields and forests can be part of
    /// the original landscape, without a standalone JSON mapgen record.
    pub(crate) fn start_with_extra(
        &mut self,
        maps: &MapLibrary,
        site: &mut StartSite,
        id: &str,
        seed: u64,
    ) -> Result<bool> {
        use crate::mapgen::{GeneratedMap, MapExtra, Surroundings};

        let Some(wave) = self.wave() else {
            return Ok(false);
        };
        let sector = Overmap::sector_of(site.position);
        let origin = Point {
            x: sector.x * SECTOR_SIZE,
            y: sector.y * SECTOR_SIZE,
        };
        let data = self.map.catalog();
        let base = if maps.has_start(data, &site.map) {
            maps.build_start(data, &site.map, seed)?
        } else {
            let cells = sector_points()
                .map(|p| self.map.at(translated(origin, p)))
                .collect::<Option<Vec<_>>>()
                .context("start outside the map")?;
            GeneratedMap {
                map: crate::Map::from_cells(data, SECTOR_SIZE, SECTOR_SIZE, cells),
                spawns: vec![],
            }
        };
        let extra = MapExtra {
            id: id.to_owned(),
            seed,
        };
        let Some(generated) =
            maps.apply_extra(data, &base, &extra, Surroundings::default(), wave)?
        else {
            return Ok(false);
        };
        let sector = Self::from_sector(generated, seed)?;
        let Ok(mut next) = self.with_site(&sector, origin, true) else {
            return Ok(false);
        };
        next.settle_found_start()?;
        site.position = next.player;
        *self = next;
        Ok(true)
    }

    /// Use the projected BN map index, including fixtures and multi-section sites.
    /// Existing checkpoints continue to call start_in_valley with their original candidate pool.
    pub fn start_at_location(
        &mut self,
        region: &Overmap,
        maps: &MapLibrary,
        location: &str,
        candidates: &[String],
    ) -> Result<StartSite> {
        let data = self.map.catalog();
        self.start_site(region, location, candidates, true, |id| {
            Self::from_sector(maps.build_start(data, id, region.seed())?, region.seed())
        })
    }

    pub(crate) fn start_with_sector(
        &mut self,
        region: &Overmap,
        location: &str,
        id: &str,
        site: &Self,
    ) -> Result<StartSite> {
        ensure!(
            std::ptr::eq(self.map.catalog(), site.map.catalog()),
            "site uses a different catalog"
        );
        self.start_site(region, location, &[id.to_owned()], true, |_| {
            Ok(site.clone())
        })
    }

    fn start_site(
        &mut self,
        region: &Overmap,
        location: &str,
        candidates: &[String],
        projected: bool,
        generate: impl Fn(&str) -> Result<Self>,
    ) -> Result<StartSite> {
        let size = REGION_SIZE * SECTOR_SIZE;
        ensure!(
            self.elapsed_moves == 0
                && self.senses.is_none()
                && self.zones.parked.is_empty()
                && self.map.width() == size
                && self.map.height() == size,
            "scenario start requires a fresh valley"
        );
        let mut sectors = Vec::new();
        for y in 0..REGION_SIZE {
            for x in 0..REGION_SIZE {
                let sector = Point { x, y };
                let tile = region.sector(sector).context("missing sector")?;
                if !matches!(tile.landscape, Landscape::Meadow | Landscape::Woods) {
                    continue;
                }
                // Never paint over another ground batch or actor, even if its
                // new terrain would still happen to be passable.
                if projected
                    && (self
                        .items
                        .batches()
                        .filter_map(|(_, i)| i.position)
                        .any(|p| Overmap::sector_of(p) == sector)
                        || self
                            .monsters()
                            .iter()
                            .any(|m| Overmap::sector_of(m.position) == sector))
                {
                    continue;
                }
                let origin = Point {
                    x: x * SECTOR_SIZE,
                    y: y * SECTOR_SIZE,
                };
                let edge = x == 0 || y == 0 || x + 1 == REGION_SIZE || y + 1 == REGION_SIZE;
                let road = Direction::ALL.into_iter().any(|d| tile.road(d));
                let woods = tile.landscape == Landscape::Woods;
                let dist =
                    self.player.x.abs_diff(origin.x + 12) + self.player.y.abs_diff(origin.y + 12);
                sectors.push(((edge, road, woods, dist), origin));
            }
        }
        sectors.sort_by_key(|&(k, _)| k);
        let seed = region.seed();
        for i in 0..candidates.len() {
            let id =
                &candidates[(i + (seed % candidates.len() as u64) as usize) % candidates.len()];
            let Ok(site) = generate(id) else { continue };
            if site.map.width() != SECTOR_SIZE || site.map.height() != SECTOR_SIZE {
                continue;
            }
            let attempts = if projected { sectors.len() } else { 3 };
            for &(_, origin) in sectors.iter().take(attempts) {
                if let Ok(next) = self.with_site(&site, origin, projected) {
                    *self = next;
                    self.settle_found_start()?;
                    return Ok(StartSite {
                        map: id.clone(),
                        position: self.player,
                        fallback: false,
                    });
                }
            }
        }
        // Some BN starts depend on hardcoded mapgen, an upper floor or
        // special scenario extras. Preserve an accessible outdoor start.
        if projected && matches!(location, "sloc_field" | "sloc_forest") {
            sectors.sort_by_key(|&((_, _, woods, _), _)| woods != (location == "sloc_forest"));
        }
        for &(_, origin) in &sectors {
            let local = sector_points()
                .filter(|&p| {
                    let at = translated(origin, p);
                    self.map.at(at).and_then(|c| c.move_cost()).is_some()
                        && self.items_at(at).is_empty()
                        && !self.monsters().iter().any(|m| m.position == at)
                })
                .min_by_key(|&p| center_distance(p));
            if let Some(at) = local.map(|p| translated(origin, p)) {
                if self.map.route(at, self.player, self.distance).is_some() {
                    self.player = at;
                    let id = if region
                        .sector(Overmap::sector_of(at))
                        .is_some_and(|s| s.landscape == Landscape::Woods)
                    {
                        "forest"
                    } else {
                        "field"
                    };
                    return Ok(StartSite {
                        map: id.into(),
                        position: at,
                        fallback: !matches!(
                            (location, id),
                            ("sloc_field", "field") | ("sloc_forest", "forest")
                        ),
                    });
                }
            }
        }
        Ok(StartSite {
            map: "shelter".into(),
            position: self.player,
            fallback: true,
        })
    }

    fn with_site(&self, site: &Self, origin: Point, projected: bool) -> Result<Self> {
        let mut trial = self.clone();
        trial.map.install_site(origin, &site.map);
        if projected {
            let mut ids = std::collections::BTreeMap::new();
            for (first, batch) in site.items.batches() {
                let p = translated(origin, batch.position.context("unexpected carried item")?);
                let id = trial.items.last_id + 1;
                trial.place_item(p, batch.kind, batch.count)?;
                ids.insert(first, id);
            }
            trial.adopt_found(site, &ids);
        } else {
            for item in site.instances() {
                let p = translated(origin, item.position.context("unexpected carried item")?);
                trial.place_item(p, item.kind, item.count)?;
            }
        }
        for m in site.monsters() {
            trial.spawn_monster(translated(origin, m.position), m.kind.id())?;
        }
        trial.unplaced_monsters += site.unplaced_monsters();
        let mut free = sector_points()
            .filter(|&p| {
                site.map.at(p).is_some_and(|tile| {
                    tile.move_cost().is_some() && !tile.terrain.flags.contains("NO_FLOOR")
                }) && site.items_at(p).is_empty()
                    && !site.monsters().iter().any(|m| m.position == p)
            })
            .collect::<Vec<_>>();
        free.sort_by_key(|&p| {
            let exposed = site
                .map
                .at(p)
                .is_some_and(|c| c.terrain.roof.is_none() && !c.terrain.flags.contains("INDOORS"));
            let threat = site
                .monsters()
                .iter()
                .any(|m| p.x.abs_diff(m.position.x).max(p.y.abs_diff(m.position.y)) < 4);
            (threat, exposed, center_distance(p))
        });
        if projected {
            let selected = {
                let connected = trial.map.connected_to(self.player);
                free.into_iter().map(|p| translated(origin, p)).find(|&p| {
                    connected(p)
                        && trial.map.at(p).is_some_and(|cell| {
                            ![
                                "NOITEM",
                                "SEALED",
                                "DEEP_WATER",
                                "LAVA",
                                "SHARP",
                                "NO_FLOOR",
                            ]
                            .iter()
                            .any(|flag| super::items::has_flag(cell, flag))
                        })
                })
            };
            trial.player = selected.context("site is disconnected from the shelter")?;
            return Ok(trial);
        }
        for p in free.into_iter().take(24) {
            trial.player = translated(origin, p);
            if trial.can_drop_at(trial.player)
                && trial
                    .map
                    .route(trial.player, self.player, trial.distance)
                    .is_some()
            {
                return Ok(trial);
            }
        }
        anyhow::bail!("site is disconnected from the shelter")
    }
}

impl<'a> World<'a> {
    /// Test access to the rest of the valley after a successful ID swipe.
    /// The live map and its original fingerprint must still have locked doors.
    pub(crate) fn start_in_lab(
        &mut self,
        region: &Overmap,
        id: &str,
        site: &Self,
    ) -> Result<Point> {
        let mut preview = site.clone();
        let entrance = site
            .map
            .catalog()
            .terrain("t_door_metal_c")
            .context("missing lab doors")?;
        for x in [11, 12] {
            let p = Point { x, y: 0 };
            let mut cell = preview.map.at(p).context("missing lab door")?;
            ensure!(cell.terrain.id == "t_door_metal_locked", "invalid lab door");
            cell.terrain = entrance;
            preview.map.rebuild_tile(p, cell);
        }
        let home = self.player;
        let placement = self.start_with_sector(region, "", id, &preview)?;
        ensure!(!placement.fallback, "no room for the lab");
        let sector = Overmap::sector_of(placement.position);
        let origin = Point {
            x: sector.x * SECTOR_SIZE,
            y: sector.y * SECTOR_SIZE,
        };
        let down = translated(origin, Point { x: 11, y: 21 });
        ensure!(
            self.map.route(down, home, self.distance).is_some(),
            "blocked lab exit"
        );
        self.map.install_site(origin, &site.map);
        self.player = down;
        Ok(down)
    }
}

impl World<'_> {
    /// Apply the new perception rules once, before a scenario is activated or
    /// a snapshot is restored. Surface cold belongs only to the lab's OMT.
    pub fn enable_layered_floors(
        &mut self,
        stairs: Option<&crate::overmap::SiteStairs>,
    ) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.zones.parked.is_empty(),
            "expected a fresh world"
        );
        let s = self.senses.as_mut().context("perception disabled")?;
        ensure!(!s.layered, "floors already enabled");
        s.layered = true;
        if let Some(lab) = stairs.filter(|s| s.is_lab()) {
            self.map.lab = Some(crate::map::LabFloor {
                up: None,
                down: Some(lab.down),
                offset_f: if lab.surface == "ice_lab_stairs" {
                    -20
                } else {
                    0
                },
            });
        }
        Ok(())
    }

    pub(crate) fn install_lab_descent(&mut self, p: Point) -> Result<()> {
        let lab = self.map.lab.as_mut().context("missing laboratory")?;
        ensure!(
            lab.down.is_none() && self.elapsed_moves == 0,
            "changed laboratory"
        );
        lab.down = Some(p);
        let mut cell = self.map.at(p).context("missing landing")?;
        cell.terrain = self
            .map
            .catalog()
            .terrain("t_stairs_down")
            .context("missing stairs")?;
        self.map.rebuild_tile(p, cell);
        Ok(())
    }

    pub fn layered_floors_enabled(&self) -> bool {
        self.senses.as_ref().is_some_and(|s| s.layered)
    }
}
