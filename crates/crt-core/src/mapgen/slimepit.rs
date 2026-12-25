//! BN `data/json/lua/mapgen/slimepit.lua`: the section of `slimepit` and
//! `slimepit_down`. The script also calls `set_dir` toward neighbors that are
//! no slime pit, but draws nothing from it, so neighbors change nothing.

use anyhow::{Context, Result};
use serde_json::json;

use super::{
    loot::ItemPlacement, monster_placement::MonsterPlacement, paint, spawn::SpawnRolls,
    GeneratedMap, MapLibrary,
};
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Cell, Map, Point};

/// What the script reads of the overmap around the section.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlimePit {
    /// The overmap terrain is `slimepit_down`.
    pub down: bool,
    /// The section lies at z = 0.
    pub surface: bool,
    /// The section above is `slimepit_down`.
    pub under_down: bool,
}

fn between(rng: &mut Random, low: u16, high: u16) -> u16 {
    low + rng.below(u64::from(high - low) + 1) as u16
}

impl MapLibrary {
    /// Draw one slime pit section.
    pub fn slime_pit<'a>(
        data: &'a Catalog,
        place: SlimePit,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        Self::draw_slime_pit(data, place, seed, &[])
    }

    /// The `slimepit_down` region of the frontier. Its entrances stay open ground.
    pub(crate) fn slime_pit_entrance<'a>(
        &self,
        data: &'a Catalog,
        seed: u64,
        entrances: &[Point],
        around: &crate::Neighbors,
    ) -> Result<GeneratedMap<'a>> {
        // A mod may have its own `slimepit` function. A failed one leaves ours.
        #[cfg(feature = "lua")]
        if let Some(Ok(mut drawn)) = self.scripted_for(data, "slimepit_down", seed, around, 0) {
            if let Some(base) = data.terrain("t_region_groundcover") {
                for &at in entrances {
                    drawn.map.replace_generated(
                        at,
                        Cell {
                            terrain: base,
                            furniture: None,
                        },
                    );
                }
            }
            return Ok(drawn);
        }
        #[cfg(not(feature = "lua"))]
        let _ = around;
        let place = SlimePit {
            down: true,
            surface: true,
            under_down: false,
        };
        let mut drawn = Self::draw_slime_pit(data, place, seed, entrances)?;
        section(&mut drawn, "slimepit_down", seed);
        Ok(drawn)
    }

    /// The `slimepit` floor under that region.
    pub(crate) fn slime_pit_floor<'a>(data: &'a Catalog, seed: u64) -> Result<GeneratedMap<'a>> {
        let place = SlimePit {
            down: false,
            surface: false,
            under_down: true,
        };
        let mut drawn = Self::draw_slime_pit(data, place, seed, &[])?;
        section(&mut drawn, "slimepit", seed);
        Ok(drawn)
    }

    fn draw_slime_pit<'a>(
        data: &'a Catalog,
        place: SlimePit,
        seed: u64,
        open: &[Point],
    ) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed ^ 0x736c_696d_6570_6974);
        let terrain = |id: &str| data.terrain(id).with_context(|| format!("unknown {id}"));
        let base = terrain(if place.surface {
            "t_region_groundcover"
        } else {
            "t_rock_floor"
        })?;
        let slime = terrain("t_slime")?;
        let size = (SECTOR_SIZE, SECTOR_SIZE);
        // BN also rolls the 25th row and column, which lie outside the section.
        let mut cells: Vec<Cell<'a>> = paint::points(size)
            .map(|_| Cell {
                terrain: if rng.below(5) == 1 { slime } else { base },
                furniture: None,
            })
            .collect();
        let slope = if place.down {
            let at = Point {
                x: between(&mut rng, 3, 20),
                y: between(&mut rng, 3, 20),
            };
            Some(("t_slope_down", at))
        } else if place.under_down {
            let (x, y) = [(0, 0), (0, 21), (21, 0), (21, 21)][rng.below(4) as usize];
            let at = Point {
                x: between(&mut rng, x, x + 2),
                y: between(&mut rng, y, y + 2),
            };
            Some(("t_slope_up", at))
        } else {
            None
        };
        if let Some((id, at)) = slope {
            cells[paint::index(at, size.0)].terrain = terrain(id)?;
        }
        for &at in open {
            cells[paint::index(at, size.0)].terrain = base;
        }
        let mut map = Map::from_cells(data, size.0, size.1, cells);
        map.resolve_region(&mut rng);
        let last = SECTOR_SIZE - 1;
        let mut out = SpawnRolls::default();
        let blobs: MonsterPlacement = serde_json::from_value(json!({
            "monster": "GROUP_BLOB", "density": 0.15, "x": [0, last], "y": [0, last]
        }))?;
        blobs.roll(None, &map, &mut rng, &mut out)?;
        let sewer: ItemPlacement = serde_json::from_value(json!({
            "item": "sewer", "chance": 40, "x": [0, last], "y": [0, last]
        }))?;
        sewer.roll(None, data, &mut rng, &mut out)?;
        out.spawns
            .retain(|s| data.spawn_enabled(s.kind, &s.id) && !open.contains(&s.position));
        Ok(GeneratedMap {
            map,
            spawns: out.spawns,
        })
    }
}

fn section(drawn: &mut GeneratedMap<'_>, id: &str, seed: u64) {
    drawn.map.section_seed = Some(seed);
    drawn.map.section = Some(super::SiteSection {
        map: id.into(),
        origin: Point { x: 0, y: 0 },
        turns: 0,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapgen::SpawnKind;
    use std::path::Path;
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&root).unwrap().0
        })
    }

    fn draw(down: bool, surface: bool, under_down: bool, seed: u64) -> GeneratedMap<'static> {
        let place = SlimePit {
            down,
            surface,
            under_down,
        };
        MapLibrary::slime_pit(data(), place, seed).unwrap()
    }

    fn find(map: &Map, id: &str) -> Vec<Point> {
        paint::points((SECTOR_SIZE, SECTOR_SIZE))
            .filter(|&p| map.at(p).is_some_and(|c| c.terrain.id == id))
            .collect()
    }

    /// The script's ground: about one square in five is slime, the rest rock
    /// below the surface and no rock on it. Counted over several seeds.
    #[test]
    fn slime_covers_a_fifth_of_the_ground() {
        let slime: usize = (0..20)
            .map(|s| find(&draw(false, false, false, s).map, "t_slime").len())
            .sum();
        assert!((1900..2700).contains(&slime), "{slime}");
        let below = draw(false, false, false, 1).map;
        let rock = find(&below, "t_rock_floor").len();
        assert_eq!(rock + find(&below, "t_slime").len(), 576);
        assert!(find(&draw(false, true, false, 1).map, "t_rock_floor").is_empty());
    }

    /// A `slimepit_down` gets one way down near the middle; the section under
    /// it gets one way up in a corner; others get no slope.
    #[test]
    fn slopes_follow_the_terrain_above() {
        for seed in 0..40 {
            let down = find(&draw(true, false, false, seed).map, "t_slope_down");
            assert_eq!(down.len(), 1);
            assert!((3..=20).contains(&down[0].x) && (3..=20).contains(&down[0].y));
            let up = find(&draw(false, false, true, seed).map, "t_slope_up");
            assert_eq!(up.len(), 1);
            let corner = |v: u16| v <= 2 || (21..=23).contains(&v);
            assert!(corner(up[0].x) && corner(up[0].y));
            let flat = draw(false, false, false, seed).map;
            assert!(find(&flat, "t_slope_up").is_empty() && find(&flat, "t_slope_down").is_empty());
        }
    }

    /// Blobs and sewer litter are placed, and the same seed draws the same.
    #[test]
    fn blobs_and_sewer_litter_are_placed_by_seed() {
        let (mut monsters, mut items) = (0, 0);
        for seed in 0..20 {
            let drawn = draw(false, false, false, seed);
            assert_eq!(drawn.spawns, draw(false, false, false, seed).spawns);
            for spawn in &drawn.spawns {
                match spawn.kind {
                    SpawnKind::Monster => monsters += 1,
                    _ => items += 1,
                }
            }
        }
        assert!(monsters > 0 && items > 0, "{monsters} {items}");
    }
}
