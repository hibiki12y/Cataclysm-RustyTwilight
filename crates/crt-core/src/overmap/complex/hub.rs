//! Keep the Hub's lift and stair landings in the same OMT column. Two
//! levels have a station north of the main building and a shifted origin.
use super::{Building, Floor, SiteCatalog, SiteSection, Vertical};
use crate::{Catalog, Direction, Map, MapLibrary, Point, World};
use anyhow::{ensure, Context, Result};

const STOPS: [(i8, &str); 6] = [
    (0, "robofachq_surface_entrance"),
    (-2, "robofachq_exe_a1"),
    (-3, "robofachq_hab_a1"),
    (-4, "robofachq_res_a1"),
    (-6, "robofachq_ai_a1"),
    (-7, "robofachq_aiutl_a1"),
];

impl<'a> Building<'a> {
    pub(super) fn add_hub_floors(
        &mut self,
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
    ) -> Result<()> {
        for &(z, name) in &STOPS[1..] {
            let layer = sites.hub_floor(data, maps, z, self.seed)?;
            ensure!(
                layer.generated.map.hub_stop().is_some(),
                "missing Hub lift in {name}"
            );
            let mut initial = World::from_sector(layer.generated, self.seed)
                .with_context(|| format!("cannot populate Hub floor {z}"))?;
            initial.authorize_hub_turrets();
            self.floors.insert(
                z,
                Floor {
                    initial,
                    sections: layer.sections,
                    offset: layer.offset,
                },
            );
        }
        Ok(())
    }
}

impl Map<'_> {
    pub(crate) fn hub_stop(&self) -> Option<usize> {
        STOPS.iter().position(|(z, name)| {
            *z == self.elevation() && self.floor_sections.iter().any(|s| s.map == *name)
        })
    }

    pub(super) fn next_hub_stop(&self, index: usize, dir: Vertical) -> Option<(&SiteSection, i8)> {
        let next = match dir {
            Vertical::Up => index.checked_sub(1)?,
            Vertical::Down => index + 1,
        };
        let section = self
            .floor_sections
            .iter()
            .find(|s| s.map == STOPS[index].1)?;
        Some((section, STOPS.get(next)?.0))
    }

    /// BN searches up to three squares when a lift changes alignment.
    /// The control moves between B4 and B6. Land on a working tile so
    /// that the opposite direction remains immediately available.
    pub(super) fn hub_landing(&self, p: Point) -> Option<Point> {
        if self.working_lift(p) {
            return Some(p);
        }
        (p.y.saturating_sub(3)..=p.y.saturating_add(3))
            .flat_map(|y| {
                (p.x.saturating_sub(3)..=p.x.saturating_add(3)).map(move |x| Point { x, y })
            })
            .filter(|&q| self.working_lift(q))
            .min_by_key(|q| {
                let (x, y) = (p.x.abs_diff(q.x), p.y.abs_diff(q.y));
                (x.max(y), x + y, q.y, q.x)
            })
    }

    /// Return railroad track exit squares on the cardinal perimeter of the map
    /// so the Hub's outer rail section links cleanly to neighboring tracks.
    pub fn hub_rail_exits(&self) -> Vec<(Direction, Point)> {
        let is_rail = |p: Point| {
            self.at(p)
                .is_some_and(|c| c.terrain.id.starts_with("t_railroad_track"))
        };
        let (w, h) = (self.width(), self.height());
        if w == 0 || h == 0 {
            return Vec::new();
        }
        let mut exits = Vec::new();
        for x in 0..w {
            let north = Point { x, y: 0 };
            if is_rail(north) {
                exits.push((Direction::North, north));
            }
            let south = Point { x, y: h - 1 };
            if is_rail(south) {
                exits.push((Direction::South, south));
            }
        }
        for y in 0..h {
            let west = Point { x: 0, y };
            if is_rail(west) {
                exits.push((Direction::West, west));
            }
            let east = Point { x: w - 1, y };
            if is_rail(east) {
                exits.push((Direction::East, east));
            }
        }
        exits
    }
}
