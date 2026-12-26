//! A scenario can start in one wing of a larger building. Crop complete
//! rectangles from the BN plans, retaining the OMT offsets between floors.
use super::{Plan, SiteCatalog, SiteFloor};
use crate::{Catalog, MapLibrary, Point, World};
use anyhow::{ensure, Context, Result};

impl SiteCatalog {
    /// Match only the supported contiguous wings, using the selected OMTs
    /// and their actual elevations. Apartment layouts have several choices.
    pub(crate) fn scenario_options(
        &self,
        location: &str,
        candidates: &[String],
    ) -> Vec<(&'static str, i8)> {
        let buildings: &[&'static str] = match location {
            "sloc_apartments_rooftop" | "sloc_apartments_house" => {
                &["apartments_con", "apartments_con_new"]
            }
            "sloc_convention_center_rooftop" => &["convention_center"],
            "sloc_private_resort" => &["private_resort"],
            "sloc_restaraunt_foodplace_break_room" => &["s_restaurant_foodplace"],
            "sloc_oil_platform" => &["oil_platform"],
            "nuclear_plant" => &["nuclear power plant"],
            "sloc_mall_loading_area_roof" => &["mall"],
            "sloc_lab_concourse_area" => &["lab_mutagen_6_level"],
            _ => return Vec::new(),
        };
        let mut options = Vec::new();
        for &id in buildings {
            let Some(floors) = self.plans.get(id) else {
                continue;
            };
            for (&z, plan) in floors {
                if z != 0
                    && !plan.duplicate
                    && plan
                        .cells
                        .values()
                        .any(|section| candidates.contains(&section.map))
                {
                    options.push((id, z));
                }
            }
        }
        options
    }

    pub(crate) fn scenario_has_key(id: &str, floor: &World<'_>, stairs: Point) -> bool {
        id != "lab_mutagen_6_level" || super::lab::reachable_card(floor, stairs)
    }

    pub(crate) fn scenario_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let original = self
            .plans
            .get(id)
            .and_then(|p| p.get(&z))
            .context("missing start floor")?;
        ensure!(!original.duplicate, "ambiguous start floor");
        // The mall loading area adjoins the stairs in shop 13. The lab's
        // cargo concourse adjoins the security wing on the third basement.
        let (xs, ys) = match (id, z) {
            ("nuclear power plant", _) => (9..=10, 5..=5),
            ("mall", _) => (5..=5, 8..=9),
            ("lab_mutagen_6_level", 0) => (-3..=-1, 0..=0),
            ("lab_mutagen_6_level", -3) => (-1..=0, 0..=0),
            ("lab_mutagen_6_level", _) => (-1..=-1, 0..=0),
            ("private_resort", 0) => (0..=2, 1..=2),
            ("private_resort", 1) => (0..=2, 0..=2),
            ("convention_center", 0) => (2..=4, 0..=2),
            ("s_restaurant_foodplace", 0) => (0..=0, 0..=0),
            _ => return original.assemble(data, maps, id, z, seed),
        };
        let mut plan = Plan {
            rooms: true,
            ruled: true,
            ..Plan::default()
        };
        for x in xs {
            for y in ys.clone() {
                let part = original
                    .cells
                    .get(&(x, y))
                    .context("incomplete start wing")?;
                let mut part = part.clone();
                // Face the resort's southern entrance towards the valley.
                // Rotate the entire column, including every section's contents.
                let at = if id == "private_resort" {
                    part.facing = (part.facing + 1) % 4;
                    (-y, x)
                } else {
                    (x, y)
                };
                plan.cells.insert(at, part);
            }
        }
        plan.assemble(data, maps, id, z, seed)
    }
}
