//! Use the scenario's BN site inside a non-landmark sector. The shelter,
//! bridge crossings and exits remain available for the same campaign.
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
            let Ok(generated) = maps.build_populated(self.map.catalog(), id, seed) else {
                continue;
            };
            let Ok(site) = Self::from_sector(generated, seed) else {
                continue;
            };
            if site.map.width() != SECTOR_SIZE || site.map.height() != SECTOR_SIZE {
                continue;
            }
            for &(_, origin) in sectors.iter().take(3) {
                if let Ok(next) = self.with_site(&site, origin) {
                    *self = next;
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

    fn with_site(&self, site: &Self, origin: Point) -> Result<Self> {
        let mut trial = self.clone();
        trial.map.install_site(origin, &site.map);
        for item in site.instances() {
            let p = translated(origin, item.position.context("unexpected carried item")?);
            trial.place_item(p, item.kind, item.count)?;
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
