//! Prepare the selected house before its terrain and loot become the save baseline.
use super::{sector_points, translated, Overmap, World, SECTOR_SIZE};
use crate::{random::Random, Direction, Point};
use std::collections::BTreeSet;

impl World<'_> {
    /// Draw the curtains in an ordinary house. In a fortified house, board up
    /// windows and exterior doors, open interior doors, and move furniture
    /// against the boarded openings without spending a player turn.
    pub fn prepare_start_house(&mut self, boarded: bool, seed: u64) {
        let sector = Overmap::sector_of(self.player);
        let origin = Point {
            x: sector.x * SECTOR_SIZE,
            y: sector.y * SECTOR_SIZE,
        };
        let data = self.map.catalog();
        let strength = self.survivor.map_or(8, |s| u16::from(s.strength));
        let mut targets = BTreeSet::new();
        let mut obstacles = Vec::new();
        let mut others = Vec::new();
        let mut changes = Vec::new();
        for p in sector_points().map(|p| translated(origin, p)) {
            let Some(mut cell) = self.map.at(p) else {
                continue;
            };
            if boarded {
                if let Some(f) = cell.furniture {
                    if f.site.required_strength.is_some_and(|n| n < strength) {
                        if f.cost == 0 {
                            obstacles.push(p);
                        } else {
                            others.push(p);
                        }
                    }
                }
            }
            let id = match (boarded, cell.terrain.id.as_str()) {
                (false, "t_window_domestic") => "t_curtains",
                (true, "t_window_domestic" | "t_window" | "t_window_no_curtains") => {
                    "t_window_boarded"
                }
                (true, "t_door_c" | "t_door_locked" | "t_door_c_peep") => {
                    use Direction::{East, North, South, West};
                    if [North, East, South, West]
                        .into_iter()
                        .filter_map(|d| p.neighbor(d))
                        .any(|q| !self.map.inside(q))
                    {
                        "t_door_boarded"
                    } else {
                        "t_door_o"
                    }
                }
                _ => continue,
            };
            let Some(terrain) = data.terrain(id) else {
                continue;
            };
            cell.terrain = terrain;
            changes.push((p, cell));
            if boarded && id != "t_door_o" {
                targets.extend(
                    Direction::ALL
                        .into_iter()
                        .filter_map(|d| p.neighbor(d))
                        .filter(|&q| {
                            q != self.player
                                && Overmap::sector_of(q) == sector
                                && self.map.at(q).is_some_and(|c| {
                                    c.terrain.id == "t_floor" && c.furniture.is_none()
                                })
                                && self.map.inside(q)
                                && self.work_site_clear(q)
                        }),
                );
            }
        }
        // Classify all doors against the original outside cache, as in BN.
        for (p, cell) in changes {
            self.map.rebuild_tile(p, cell);
        }
        let mut targets: Vec<_> = targets.into_iter().collect();
        let mut rng = Random(seed ^ 0x626f_6172_6465_6400);
        for mut sources in [obstacles, others] {
            while !sources.is_empty() && !targets.is_empty() {
                let from = sources.swap_remove(rng.below(sources.len() as u64) as usize);
                let to = targets.swap_remove(rng.below(targets.len() as u64) as usize);
                let furniture = self.map.at(from).and_then(|c| c.furniture);
                self.map.rebuild_furniture(from, None);
                self.map.rebuild_furniture(to, furniture);
                let items: Vec<_> = self.ground_instances_at(from).map(|it| it.id).collect();
                for item in items {
                    self.shift_ground_item(item, to);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec};
    use serde_json::json;

    /// Use the same house for both starts. Only the boarded version should
    /// block the street, open the inside door and move the loaded chair.
    #[test]
    fn boarded_house_moves_the_barricade_with_its_contents() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["ggggggg", ".w...d.", ".......", ".......", "...d...", ".......", ".c....."],
            "fill_ter": "t_floor",
            "terrain": {"g":"t_grass", "w":"t_window_domestic", "d":"t_door_c"},
            "furniture": {"c":"f_chair"}
        }))
        .unwrap();
        let mut house = World::new(spec.build(&data).unwrap(), Point { x: 3, y: 3 }).unwrap();
        let chair = Point { x: 1, y: 6 };
        house.place_item_by_id(chair, "rock", 1).unwrap();
        let mut ordinary = house.clone();
        ordinary.prepare_start_house(false, 42);
        house.prepare_start_house(true, 42);
        let at = |w: &World<'_>, x, y| w.map.at(Point { x, y }).unwrap().terrain.id.clone();
        assert_eq!(at(&ordinary, 1, 1), "t_curtains");
        assert_eq!(at(&ordinary, 5, 1), "t_door_c");
        assert_eq!(at(&house, 1, 1), "t_window_boarded");
        assert_eq!(at(&house, 5, 1), "t_door_boarded");
        assert_eq!(at(&house, 3, 4), "t_door_o");
        assert!(house.map.at(chair).unwrap().furniture.is_none());
        let item = ordinary.ground_instances_at(chair).next().unwrap();
        let dest = house.instance(item.id).unwrap().position.unwrap();
        assert_eq!(dest.y, 2);
        assert_eq!(house.map.at(dest).unwrap().furniture.unwrap().id, "f_chair");
    }
}
