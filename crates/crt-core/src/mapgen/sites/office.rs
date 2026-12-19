//! The original office_tower uses draw_office_tower in src/mapgen/mapgen.cpp
//! instead of JSON mapgen. Keep its four drawings per floor in local coordinates.
//! Standalone buildings use the low density branch, like other map projections.
use super::{nested, paint, Plan, SiteSection};
use crate::{overmap::SECTOR_SIZE, Catalog, GeneratedMap, MapSpec, Point};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

/// Before rotation the parking lift is in the southwest corner. The other
/// three sections all have the same OMT id, so the entrance determines
/// which one contains the accounts, the cubicles or the public lobby.
pub(super) struct Office {
    garage: bool,
    turns: u16,
}

impl SiteSection {
    pub(crate) fn office_corner(origin: Point, turns: u16) -> Point {
        let corner = Point {
            x: origin.x / SECTOR_SIZE,
            y: origin.y / SECTOR_SIZE,
        };
        paint::rotate(corner, (2, 2), 4 - turns)
    }
}

impl Office {
    pub(super) fn read(plan: &Plan, z: i8, offset: [i32; 2]) -> Result<Self> {
        let (entrance, room) = match z {
            0 => ("office_tower_1_entrance", "office_tower_1"),
            -1 => ("office_tower_b_entrance", "office_tower_b"),
            _ => anyhow::bail!("unsupported office floor"),
        };
        let mut turns = None;
        ensure!(plan.cells.len() == 4, "incomplete office floor");
        for (&(x, y), part) in &plan.cells {
            let corner = match (x - offset[0], y - offset[1]) {
                (0, 1) => 0,
                (0, 0) => 1,
                (1, 0) => 2,
                (1, 1) => 3,
                _ => anyhow::bail!("invalid office footprint"),
            };
            ensure!(part.facing == 0, "office section has its own facing");
            if part.map == entrance {
                ensure!(turns.replace(corner).is_none(), "duplicate office entrance");
            } else {
                ensure!(part.map == room, "unrecognized office section");
            }
        }
        Ok(Self {
            garage: z == -1,
            turns: turns.context("missing office entrance")?,
        })
    }

    pub(super) fn section<'a>(
        &self,
        data: &'a Catalog,
        origin: Point,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let local = SiteSection::office_corner(origin, self.turns);
        let drawing = match (self.garage, local.x, local.y) {
            (false, 0, 1) => include_str!("office/entrance.json"),
            (false, 0, 0) => include_str!("office/cubicles.json"),
            (false, 1, 1) => include_str!("office/lobby.json"),
            (false, 1, 0) => include_str!("office/accounts.json"),
            (true, 0, 1) => include_str!("office/entrance_garage.json"),
            (true, 0, 0) => include_str!("office/cubicles_garage.json"),
            (true, 1, 1) => include_str!("office/lobby_garage.json"),
            (true, 1, 0) => include_str!("office/accounts_garage.json"),
            _ => anyhow::bail!("invalid office corner"),
        };
        let mut body: Value = serde_json::from_str(drawing)?;
        // BN uses the surface bindings for the parking lift on *both* floors.
        let parking = self.garage && local != (Point { x: 0, y: 1 });
        body["fill_ter"] = json!("t_region_groundcover");
        body["terrain"] = json!({
            "E":"t_elevator", ">":"t_stairs_down", "<":"t_stairs_up", "R":"t_railing",
            "#":"t_rock", "X":"t_door_metal_locked","G":"t_door_glass_c", "C":"t_floor",
            ",":"t_pavement_y", "_":"t_pavement", "r":"t_floor", "V":"t_wall_glass", "H":"t_wall_glass",
            "x":"t_console_broken", "%":"t_shrub","^":"t_floor",".":"t_floor", "-":"t_wall","|":"t_wall",
            "t":"t_floor","+":"t_door_c","=":"t_door_locked","D":"t_door_locked_alarm","w":"t_window",
            "T":"t_floor","S":"t_floor","e":"t_floor","o":"t_floor","h":"t_floor",
            "c":"t_floor","d":"t_floor","l":"t_floor","s":"t_sidewalk"
        });
        body["furniture"] = json!({
            "C":"f_crate_c","r":"f_rack","^":"f_indoor_plant","t":"f_table","T":"f_toilet",
            "S":"f_sink","e":"f_fridge","o":"f_bookcase","h":"f_chair",
            "c":"f_counter","d":"f_desk","l":"f_locker"
        });
        if parking {
            body["terrain"] = json!({
                "E":"t_elevator", "<":"t_stairs_up", "R":"t_railing", "G":"t_door_glass_c",
                ",":"t_pavement_y", "_":"t_floor", "H":"t_wall_glass", "x":"t_console_broken",
                ".":"t_pavement", "-":"t_wall", "|":"t_wall", "+":"t_door_c",
                "D":"t_door_locked_alarm","S":"t_sidewalk","s":"t_rock"
            });
            body["furniture"] = json!({});
        }
        let spec: MapSpec = serde_json::from_value(body)?;
        // Draw an independent stream per room even when the garage shares a
        // spawn rule. Turning the city building rotates its contents as well.
        let room = u64::from(local.x) + 2 * u64::from(local.y) + 4 * u64::from(self.garage);
        let mut generated =
            spec.build_populated(data, seed ^ room.wrapping_mul(0x9e37_79b9_7f4a_7c15))?;
        nested::rotate_section(&mut generated, self.turns)?;
        Ok((generated, self.turns))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapgen::sites::Part;

    /// Each entrance selects a different opposite corner. Coordinates must
    /// rotate only once even when the OMT footprint has a nonzero offset.
    #[test]
    fn office_tower_distinguishes_all_four_entrances() {
        for (x, y, turns, book) in [
            (0, 1, 0, Point { x: 42, y: 15 }),
            (0, 0, 1, Point { x: 32, y: 42 }),
            (1, 0, 2, Point { x: 5, y: 32 }),
            (1, 1, 3, Point { x: 15, y: 5 }),
        ] {
            let mut plan = Plan::default();
            for dx in 0..2 {
                for dy in 0..2 {
                    let map = if (x, y) == (dx, dy) {
                        "office_tower_1_entrance"
                    } else {
                        "office_tower_1"
                    };
                    plan.cells.insert((dx - 1, dy + 1), Part::parse(map));
                }
            }
            let office = Office::read(&plan, 0, [-1, 1]).unwrap();
            assert_eq!(office.turns, turns);
            let accounts = SiteSection {
                map: "office_tower_1".into(),
                origin: Point {
                    x: (1 - x) as u16 * 24,
                    y: (1 - y) as u16 * 24,
                },
                turns,
            };
            assert_eq!(
                SiteSection::office_corner(accounts.origin, turns),
                Point { x: 1, y: 0 }
            );
            assert_eq!(accounts.translate(Point { x: 18, y: 15 }), Some(book));
            plan.cells
                .insert((x - 1, y + 1), Part::parse("office_tower_1"));
            assert!(Office::read(&plan, 0, [-1, 1]).is_err());
        }
    }
}
