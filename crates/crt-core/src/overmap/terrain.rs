use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::{Landscape, Overmap, Sector, Site, REGION_SIZE, SECTOR_SIZE};
use crate::{mapgen::Palette, random::Random, Catalog, Direction, Map, MapSpec, Point};

const HALF: u16 = SECTOR_SIZE / 2;
const SIZE: usize = SECTOR_SIZE as usize;
const WORLD: u16 = SECTOR_SIZE * REGION_SIZE;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tileset {
    ground: Palette,
    buildings: BTreeMap<Site, MapSpec>,
}

impl Tileset {
    fn load() -> Result<Self> {
        serde_json::from_str(include_str!("../../data/valley.json"))
            .context("reading valley palettes")
    }
}

type Grid = [[&'static str; SIZE]; SIZE];

impl Overmap {
    /// Return the outside square immediately in front of a building's main door.
    /// This uses the same orientation as the doorway and sidewalk in the local map.
    pub fn doorstep(&self, pos: Point) -> Option<Point> {
        let sector = self.sector(pos)?;
        if !matches!(sector.landscape, Landscape::Building(_)) {
            return None;
        }
        Some(sector.square(pos, 5, 10))
    }

    /// The shelter and each cabin share a clear floor square one step toward the exit.
    pub fn supply_square(&self, pos: Point) -> Option<Point> {
        let sector = self.sector(pos)?;
        match sector.landscape {
            Landscape::Building(Site::Shelter | Site::Cabin) => Some(sector.square(pos, 5, 6)),
            _ => None,
        }
    }

    /// The three curb squares beyond the solar array remain open in
    /// every mirrored version of the shelter. Return the bicycle's center.
    pub fn shelter_parking(&self) -> Option<Point> {
        let pos = Self::sector_of(self.landmark(Site::Shelter)?);
        Some(self.sector(pos)?.square(pos, 1, 10))
    }

    /// Construct all sectors in one contiguous map so a step across a seam is a normal action.
    pub fn generate<'a>(&self, catalog: &'a Catalog) -> Result<Map<'a>> {
        let kit = Tileset::load()?;
        let mut cells = Vec::with_capacity(usize::from(WORLD).pow(2));
        for y in 0..REGION_SIZE {
            let band = (0..REGION_SIZE)
                .map(|x| self.render(catalog, Point { x, y }, &kit))
                .collect::<Result<Vec<_>>>()?;
            for row in 0..SECTOR_SIZE {
                for sector in &band {
                    for x in 0..SECTOR_SIZE {
                        cells.push(sector.at(Point { x, y: row }).expect("local square"));
                    }
                }
            }
        }
        Ok(Map::from_cells(catalog, WORLD, WORLD, cells))
    }

    /// Install a small solar grid and two garden plots around the same
    /// shelter template in all four orientations. These are part of the
    /// initial map fingerprint, distinct from later construction edits.
    pub fn generate_homestead<'a>(&self, data: &'a Catalog) -> Result<Map<'a>> {
        let mut map = self.generate(data)?;
        let home = self.landmark(Site::Shelter).context("no shelter")?;
        let pos = Point {
            x: home.x / SECTOR_SIZE,
            y: home.y / SECTOR_SIZE,
        };
        let sector = self.sector(pos).context("missing shelter sector")?;
        for (x, y, furniture) in [
            (4, 4, Some("f_olight_off")),
            (4, 3, Some("f_charger")),
            (7, 4, Some("f_battery")),
            (3, 10, Some("f_solar_unit")),
            (6, 10, None),
            (7, 10, None),
        ] {
            let p = sector.square(pos, x, y);
            let mut cell = map.at(p).context("missing shelter tile")?;
            ensure!(
                cell.furniture.is_none() && cell.move_cost().is_some(),
                "occupied shelter utility tile {p:?}"
            );
            if let Some(id) = furniture {
                cell.furniture = Some(
                    data.furniture(id)
                        .with_context(|| format!("missing {id}"))?,
                );
            } else {
                cell.terrain = data.terrain("t_dirt").context("missing garden soil")?;
            }
            map.rebuild_tile(p, cell);
        }
        map.rebuild_tile(
            sector.square(pos, 4, 10),
            crate::Cell {
                terrain: data.terrain("t_water_pump").context("missing well pump")?,
                furniture: None,
            },
        );
        Ok(map)
    }

    /// Draw curtains on the side and doorstep-facing windows of the starting
    /// shelter in all four orientations so a roaming doorstep zombie does not
    /// spot the shelter resident through the glass while north daylight stays
    /// open for reading and crafting.
    pub fn close_shelter_curtains<'a>(&self, map: &mut Map<'a>, data: &'a Catalog) -> Result<()> {
        let home = self.landmark(Site::Shelter).context("no shelter")?;
        let pos = Self::sector_of(home);
        let sector = self.sector(pos).context("missing shelter sector")?;
        let curtains = data
            .terrain("t_curtains")
            .context("missing closed curtains")?;
        for (x, y) in [(1, 5), (1, 6), (9, 3), (9, 6), (9, 7)] {
            let p = sector.square(pos, x, y);
            let mut cell = map.at(p).context("missing shelter window tile")?;
            cell.terrain = curtains;
            map.rebuild_tile(p, cell);
        }
        Ok(())
    }

    /// Generate one sector independently of the order in which its neighbors are visited.
    pub fn generate_sector<'a>(&self, catalog: &'a Catalog, pos: Point) -> Result<Map<'a>> {
        self.render(catalog, pos, &Tileset::load()?)
    }

    fn render<'a>(&self, catalog: &'a Catalog, pos: Point, kit: &Tileset) -> Result<Map<'a>> {
        let sector = *self.sector(pos).context("sector outside overmap")?;
        let coordinate = (u64::from(pos.y) << 32) | u64::from(pos.x);
        let mut rng = Random(self.seed ^ Random(coordinate).next());
        let building_seed = rng.next();
        let mut grid = [["."; SIZE]; SIZE];

        let woods = sector.landscape == Landscape::Woods;
        for _ in 0..if woods { 9 } else { 4 } {
            let x = rng.below(u64::from(SECTOR_SIZE)) as u16;
            let y = rng.below(u64::from(SECTOR_SIZE)) as u16;
            let radius = rng.below(4) as u16 + if woods { 4 } else { 2 };
            grove(&mut grid, x, y, radius);
        }
        let river = matches!(sector.landscape, Landscape::River | Landscape::Bridge);
        if river {
            self.paint_river(&mut grid, pos);
        }
        roads(&mut grid, sector, river);

        let mut building = None;
        if let Landscape::Building(site) = sector.landscape {
            let spec = kit
                .buildings
                .get(&site)
                .context("missing building template")?;
            let map = spec
                .build_seeded(catalog, building_seed)
                .with_context(|| format!("{site:?}"))?;
            ensure!(
                map.width() == 9 && map.height() == 9,
                "expected a 9x9 building"
            );
            // Leave a clear apron, a doorway at (5,9) and a path to the road junction.
            for y in 0..=10 {
                for x in 0..=10 {
                    let p = sector.orient(x, y);
                    grid[usize::from(p.y)][usize::from(p.x)] = "_";
                }
            }
            for x in 5..=HALF {
                let p = sector.orient(x, HALF - 1);
                let tile = &mut grid[usize::from(p.y)][usize::from(p.x)];
                if !matches!(*tile, ":" | "-") {
                    *tile = "_";
                }
            }
            building = Some(map);
        }

        let ground = kit.ground.prepare(catalog, &mut rng)?;
        let mut cells = Vec::with_capacity(SIZE * SIZE);
        for (y, row) in grid.iter().enumerate() {
            for (x, key) in row.iter().enumerate() {
                let local = sector.orient(x as u16, y as u16);
                let inside = (1..=9).contains(&local.x) && (1..=9).contains(&local.y);
                let cell = match &building {
                    Some(map) if inside => map
                        .at(Point {
                            x: local.x - 1,
                            y: local.y - 1,
                        })
                        .expect("building square"),
                    _ => ground.cell(catalog, key, None, &mut rng)?,
                };
                cells.push(cell);
            }
        }
        catalog.region.apply(catalog, &mut cells, &mut rng);
        Ok(Map::from_cells(catalog, SECTOR_SIZE, SECTOR_SIZE, cells))
    }

    fn paint_river(&self, grid: &mut Grid, pos: Point) {
        // Both sectors sharing a seam interpolate from the same two bank control points.
        let along = if self.horizontal_river { pos.x } else { pos.y };
        let center = |edge: u16| {
            let mut rng = Random(self.seed ^ 0x79a6_45fe_125b_3c4d ^ u64::from(edge));
            HALF - 4 + rng.below(9) as u16
        };
        let (a, b) = (center(along), center(along + 1));
        for i in 0..SECTOR_SIZE {
            let middle = (a * (SECTOR_SIZE - 1 - i) + b * i) / (SECTOR_SIZE - 1);
            for j in 0..SECTOR_SIZE {
                let key = match j.abs_diff(middle) {
                    0..=3 => "w",
                    4..=5 => "~",
                    6 => "s",
                    _ => continue,
                };
                let (x, y) = if self.horizontal_river {
                    (i, j)
                } else {
                    (j, i)
                };
                grid[usize::from(y)][usize::from(x)] = key;
            }
        }
    }
}

/// Paint clusters first, then pick the actual trees and undergrowth from the ground palette.
fn grove(grid: &mut Grid, cx: u16, cy: u16, radius: u16) {
    for (y, row) in grid.iter_mut().enumerate() {
        for (x, tile) in row.iter_mut().enumerate() {
            let d2 = cx.abs_diff(x as u16).pow(2) + cy.abs_diff(y as u16).pow(2);
            if d2 <= radius.pow(2) {
                *tile = "f";
            } else if d2 <= (radius + 2).pow(2) && *tile == "." {
                *tile = "g";
            }
        }
    }
}

fn roads(grid: &mut Grid, sector: Sector, river: bool) {
    use Direction::*;
    let central = |v| (HALF - 1..=HALF).contains(&v);
    for (y, row) in grid.iter_mut().enumerate() {
        for (x, tile) in row.iter_mut().enumerate() {
            let (x, y) = (x as u16, y as u16);
            let vertical = central(x)
                && (sector.road(North) && y <= HALF || sector.road(South) && y >= HALF - 1);
            let horizontal = central(y)
                && (sector.road(West) && x <= HALF || sector.road(East) && x >= HALF - 1);
            if !vertical && !horizontal {
                continue;
            }
            *tile = if river && matches!(*tile, "~" | "w" | "s") {
                "="
            } else if vertical && x == HALF && y % 4 == 0 || horizontal && y == HALF && x % 4 == 0 {
                "-"
            } else {
                ":"
            };
        }
    }
}
