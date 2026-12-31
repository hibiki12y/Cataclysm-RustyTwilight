//! Generate each laboratory level on its own random stream. A return visit
//! uses the registered landings, even if a different staircase is closer.
use super::{layout, paint, reachable_card, Layout, SiteStairs};
use crate::{
    map::LabFloor, overmap::Vertical, random::Random, Catalog, Map, MapLibrary, Point, World,
    WorldSnapshot, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};

const CENTRAL: &str = "scenario/lab/2";
const FINALE: &str = "scenario/lab/3";

impl Map<'_> {
    pub fn lab_landings(&self) -> Option<(Option<Point>, Option<Point>)> {
        self.lab.map(|floor| (floor.up, floor.down))
    }

    fn landing(&self, dir: Vertical) -> Option<Point> {
        let floor = self.lab?;
        let at = match dir {
            Vertical::Up => floor.up?,
            Vertical::Down => floor.down?,
        };
        dir.available(self.at(at)?).then_some(at)
    }
}

/// lab.lua's draw_lights rolls once per OMT, then only on odd coordinates.
/// Half of the lamps still burn in the Central Lab.
pub(super) fn lamps(map: &mut Map<'_>, seed: u64, central: bool) -> Result<()> {
    let mut rng = Random(seed ^ 0x6c61_625f_6c61_6d70);
    for origin in (0..map.width()).step_by(24) {
        let chance = if central {
            1
        } else {
            ((rng.below(12) + 1) as f64).powf(1.6).floor() as u64
        };
        for x in (origin + 1..origin + 24).step_by(2) {
            for y in (1..24).step_by(2) {
                if rng.below(chance + 1) != 1 {
                    continue;
                }
                let p = Point { x, y };
                let mut cell = map.at(p).context("incomplete laboratory")?;
                let id = match cell.terrain.id.as_str() {
                    "t_thconc_floor" | "t_strconc_floor" => "t_thconc_floor_olight",
                    "t_floor" => "t_floor_olight",
                    _ => continue,
                };
                cell.terrain = map
                    .catalog()
                    .terrain(id)
                    .context("missing overhead light")?;
                map.rebuild_tile(p, cell);
            }
        }
    }
    Ok(())
}

/// Choose after World::from_sector resolves pack scatter and relocated loot.
/// Spawn anchors alone do not reserve every occupied position.
fn stair_down(floor: &World<'_>, up: Point) -> Result<Point> {
    let map = floor.map();
    let reachable = map.connected_to(up);
    paint::points((map.width(), map.height()))
        .filter(|&p| {
            p != up
                && reachable(p)
                && map.at(p).is_some_and(|c| {
                    c.furniture.is_none()
                        && c.move_cost().is_some()
                        && matches!(
                            c.terrain.id.as_str(),
                            "t_floor"
                                | "t_thconc_floor"
                                | "t_strconc_floor"
                                | "t_floor_olight"
                                | "t_thconc_floor_olight"
                        )
                })
                && !map.initial_fields().iter().any(|s| s.position == p)
                && !floor.monsters().iter().any(|s| s.position == p)
                && floor.items_at(p).is_empty()
        })
        .max_by_key(|p| p.x.abs_diff(up.x).max(p.y.abs_diff(up.y)))
        .context("no reachable laboratory staircase")
}

impl SiteStairs {
    pub fn is_lab(&self) -> bool {
        matches!(self.surface.as_str(), "lab_stairs" | "ice_lab_stairs")
    }

    pub(crate) fn multi_level_lab(&self) -> bool {
        self.is_lab() && self.lower == self.surface
    }

    pub fn lab_depth(zone: &str) -> Option<i8> {
        match zone {
            Self::ZONE => Some(1),
            CENTRAL => Some(2),
            FINALE => Some(3),
            _ => None,
        }
    }

    pub fn floor_name(&self, zone: &str) -> &str {
        match zone {
            CENTRAL => "lab_4side",
            FINALE if self.surface == "ice_lab_stairs" => "ice_lab_finale",
            FINALE => "lab_finale",
            _ => &self.lower,
        }
    }

    /// A finale start is already a complete one-floor lab. Stair starts
    /// preserve the chosen entrance but move the finale to the bottom.
    pub fn generate_lab_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        zone: &str,
    ) -> Result<World<'a>> {
        let depth = Self::lab_depth(zone).context("invalid laboratory level")?;
        ensure!(
            self.is_lab() && (depth == 1 || self.multi_level_lab()),
            "unexpected laboratory"
        );
        let mut rng = Random(self.lower_seed ^ 0x666c_6f6f_725f_6c00 ^ depth as u64);
        let draw = |seed| -> Result<World<'a>> {
            let plan = match depth {
                1 if self.multi_level_lab() => Layout::Entrance,
                2 => Layout::Central,
                _ => Layout::Original,
            };
            let mut g = layout(data, maps, self.floor_name(zone), seed, plan)?;
            g.map.set_elevation(-depth);
            let up = if depth == 1 {
                self.up
            } else {
                paint::points((g.map.width(), g.map.height()))
                    .find(|&p| g.map.at(p).is_some_and(|c| Vertical::Up.available(c)))
                    .context("no laboratory exit")?
            };
            ensure!(
                g.map.at(up).is_some_and(|c| Vertical::Up.available(c)),
                "changed lab landing"
            );
            lamps(&mut g.map, seed, false)?;
            g.map.lab = Some(LabFloor {
                up: Some(up),
                down: None,
                offset_f: if self.surface == "ice_lab_stairs" {
                    (-20. * f64::from(depth).ln() - 45.).floor() as i8
                } else {
                    0
                },
            });
            let mut floor = World::from_sector(g, seed)?;
            ensure!(
                floor.items_at(up).is_empty() && !floor.monsters().iter().any(|m| m.position == up),
                "occupied laboratory entrance"
            );
            if self.multi_level_lab() && depth < 3 {
                let down = stair_down(&floor, up)?;
                // Reject layouts placing both stairs in one isolated vault.
                ensure!(
                    depth != 2 || up.x.abs_diff(down.x).max(up.y.abs_diff(down.y)) >= 6,
                    "isolated central staircase"
                );
                floor.install_lab_descent(down)?;
            } else {
                ensure!(reachable_card(&floor, up), "unreachable science card");
            }
            Ok(floor)
        };
        if depth == 1 {
            return draw(self.lower_seed);
        }
        // Reject an unusable weighted layout as a whole, keeping its original
        // spawns and furniture intact. Only retry the floor being generated.
        for _ in 0..63 {
            if let Ok(floor) = draw(rng.next()) {
                return Ok(floor);
            }
        }
        draw(rng.next())
    }

    fn neighbor(&self, world: &World<'_>, dir: Vertical) -> Option<&'static str> {
        if !self.multi_level_lab() || !world.layered_floors_enabled() {
            return None;
        }
        match (world.active_zone(), dir) {
            (Self::ZONE, Vertical::Down) | (FINALE, Vertical::Up) => Some(CENTRAL),
            (CENTRAL, Vertical::Down) => Some(FINALE),
            (CENTRAL, Vertical::Up) => Some(Self::ZONE),
            _ => None,
        }
    }

    pub fn matches_lab(&self, world: &World<'_>, dir: Vertical) -> bool {
        self.neighbor(world, dir).is_some() && world.map().landing(dir) == Some(world.player())
    }

    pub fn travel_lab(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        dir: Vertical,
    ) -> Result<()> {
        ensure!(
            self.matches_lab(world, dir),
            "not at a laboratory staircase"
        );
        let id = self
            .neighbor(world, dir)
            .context("no adjacent laboratory")?;
        let fresh = if world.zone_map(id).is_none() {
            ensure!(
                dir == Vertical::Down && world.visited_zones().count() < WorldSnapshot::MAX_ZONES,
                "unavailable laboratory"
            );
            Some(self.generate_lab_floor(world.map().catalog(), maps, id)?)
        } else {
            None
        };
        let opposite = if dir == Vertical::Down {
            Vertical::Up
        } else {
            Vertical::Down
        };
        let landing = fresh
            .as_ref()
            .map(World::map)
            .or_else(|| world.zone_map(id))
            .and_then(|m| m.landing(opposite))
            .context("missing laboratory stairs")?;
        let cost = world.elapsed_cost(MOVES_PER_TURN);
        world.enter_zone_at(id, fresh, landing)?;
        world.advance_travel(cost)
    }

    pub(crate) fn validate_lab(&self, world: &World<'_>) -> Result<()> {
        let mut previous = Self::ZONE;
        for id in [CENTRAL, FINALE] {
            if let Some(map) = world.zone_map(id) {
                ensure!(
                    map.landing(Vertical::Up).is_some()
                        && world
                            .zone_map(previous)
                            .and_then(|m| m.landing(Vertical::Down))
                            .is_some(),
                    "disconnected laboratory"
                );
            }
            previous = id;
        }
        Ok(())
    }
}
