//! Survey tools: `gps_device`, `prospect_pick`, and `sonar_scan`.
//! Each reveals matching map tiles within its BN radius into the survivor's
//! persistent map memory (`senses.here.memory`), spending tool charges where
//! BN does.

use super::{UseDenial, UseReport, Used};
use crate::{
    world::{gates, senses::square, World, MOVES_PER_TURN},
    Point,
};

/// BN `gps_device_actor::use` natural terrains excluded from GPS results.
const NATURAL_TERRAINS: &[&str] = &[
    "air",
    "forest",
    "forest_thick",
    "forest_water",
    "field",
    "lake_surface",
    "lake_shore",
    "swamp",
    "stream",
    "stream_corner",
    "stream_end",
    "river_center",
    "river_shore",
    "river_bank",
    "deep_water",
    "shallow_water",
];

/// BN `data/json/lua/iuse/sonar.lua` underwater terrain patterns.
const UNDERWATER_PATTERNS: &[&str] = &[
    "river",
    "lake",
    "lake_bed_lab",
    "ocean",
    "bay",
    "sea",
    "water",
    "cargo_ship",
    "shipwreck",
    "sealab",
];

/// Base charge cost for `gps_device` before per-tile surcharge.
const GPS_BASE_CHARGE: u32 = 1;
/// Extra charge per matched tile (`additional_charges_per_tile: 0.1` in BN).
const GPS_TILE_SURCHARGE_TENTHS: usize = 1;
/// Default `gps_device` radius (`mil_gps_device` / `mil_scouter` use 120).
const GPS_RADIUS: u16 = 40;
const MIL_GPS_RADIUS: u16 = 120;
/// `sonar_scan` radius and depth steps from BN `sonar.lua`.
const SONAR_RADIUS: u16 = 10;
#[allow(dead_code)]
const SONAR_DEPTH_STEPS: i8 = 5;

/// BN `gps_device_actor::use` radius for an item id.
pub(super) fn gps_radius(item_id: &str) -> u16 {
    if item_id == "mil_gps_device" || item_id == "mil_scouter" {
        MIL_GPS_RADIUS
    } else {
        GPS_RADIUS
    }
}

/// BN `iuse_prospect_pick` radius from `data/json/items/tool/workshop.json`.
pub(super) fn prospect_radius(item_id: &str) -> u16 {
    match item_id {
        "propick_alpha" => 1,
        "propick_beta" => 2,
        "propick_charlie" => 3,
        "propick_debug" => 10,
        _ => 3,
    }
}

/// Total battery cost of a GPS scan matching `matches` tiles.
pub(super) fn gps_charge_cost(matches: usize) -> u32 {
    GPS_BASE_CHARGE.saturating_add(((matches * GPS_TILE_SURCHARGE_TENTHS) / 10) as u32)
}

fn is_natural_terrain(id: &str) -> bool {
    let bare = id.strip_prefix("t_").unwrap_or(id);
    NATURAL_TERRAINS.contains(&bare)
}

fn is_rock_terrain(id: &str) -> bool {
    id == "empty_rock" || id.starts_with("t_rock") || id == "t_wall_rock"
}

fn is_underwater_terrain(id: &str) -> bool {
    UNDERWATER_PATTERNS.iter().any(|p| id.contains(p))
}

impl<'a> World<'a> {
    fn survey_charge(&self, id: u64) -> u32 {
        if let Some((_, c)) = self.power(id) {
            return c;
        }
        if let Some(c) = self.tool_charges(id) {
            return c;
        }
        self.items
            .ammo
            .installed
            .get(&id)
            .and_then(|ins| ins.batch.stored_charges)
            .unwrap_or(0)
    }

    fn drain_survey_charge(&mut self, id: u64, cost: u32) -> bool {
        if self.drain(id, cost) {
            return true;
        }
        if let Some(ins) = self.items.ammo.installed.get_mut(&id) {
            if let Some(stored) = ins.batch.stored_charges.as_mut() {
                if *stored >= cost {
                    *stored -= cost;
                    return true;
                }
            }
        }
        false
    }

    /// BN `gps_device_actor::use`: reveal non-natural tiles within `radius`.
    pub(super) fn use_gps_device(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.in_wave(gates::MISC_INSTRUMENTS_SURVEY) {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let def = self.item_definition(kind)?;
        let radius = gps_radius(&def.id);
        let center = self.player;
        let hits: Vec<Point> = square(&self.map, center, radius)
            .filter(|&p| {
                self.map
                    .at(p)
                    .is_some_and(|c| !is_natural_terrain(&c.terrain.id))
            })
            .collect();
        let cost = gps_charge_cost(hits.len());
        let have = self.survey_charge(id);
        if have < cost {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        let mut next = self.clone();
        if !next.drain_survey_charge(id, cost) {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        for p in hits {
            next.reveal_tile(p);
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: MOVES_PER_TURN,
                care: None,
            },
        }))
    }

    /// BN `iuse_prospect_pick::use`: reveal rock / `empty_rock` tiles within
    /// `radius`. Refuses while mounted, in a vehicle, or underwater.
    pub(super) fn use_prospect_pick(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.in_wave(gates::MISC_INSTRUMENTS_SURVEY) {
            return None;
        }
        let kind = self.instance(id)?.kind;
        if self.is_riding() || self.boarded_vehicle().is_some() {
            return Some(Err(UseDenial::Mounted));
        }
        if self.oxygen().is_some() {
            return Some(Err(UseDenial::Underwater));
        }
        let def = self.item_definition(kind)?;
        let radius = prospect_radius(&def.id);
        let center = self.player;
        let hits: Vec<Point> = square(&self.map, center, radius)
            .filter(|&p| {
                self.map
                    .at(p)
                    .is_some_and(|c| is_rock_terrain(&c.terrain.id))
            })
            .collect();
        let mut next = self.clone();
        for p in hits {
            next.reveal_tile(p);
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }

    /// BN `data/json/lua/iuse/sonar.lua`: spend `charges_per_use` and reveal
    /// underwater terrain tiles within `SONAR_RADIUS`.
    pub(super) fn use_sonar_scan(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.in_wave(gates::MISC_INSTRUMENTS_SURVEY) {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let def = self.item_definition(kind)?;
        let cost = def.charges_per_use;
        let have = self.survey_charge(id);
        if cost > 0 && have < cost {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        let center = self.player;
        let hits: Vec<Point> = square(&self.map, center, SONAR_RADIUS)
            .filter(|&p| {
                self.map
                    .at(p)
                    .is_some_and(|c| is_underwater_terrain(&c.terrain.id))
            })
            .collect();
        let mut next = self.clone();
        if cost > 0 && !next.drain_survey_charge(id, cost) {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        for p in hits {
            next.reveal_tile(p);
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: MOVES_PER_TURN,
                care: None,
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data as catalog, Calendar, Cell, Map, Survivor, Wave};

    fn world(size: u16, terrain: &str, overrides: &[(Point, &str)], wave: bool) -> World<'static> {
        let data = catalog();
        let base = Cell {
            terrain: data.terrain(terrain).unwrap(),
            furniture: None,
        };
        let mut cells = vec![base; usize::from(size) * usize::from(size)];
        for &(p, id) in overrides {
            let idx = usize::from(p.y) * usize::from(size) + usize::from(p.x);
            cells[idx].terrain = data.terrain(id).unwrap();
        }
        let center = Point {
            x: size / 2,
            y: size / 2,
        };
        let mut w = World::new(Map::from_cells(data, size, size, cells), center).unwrap();
        if wave {
            w.enable_wave(Wave::CURRENT).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    }

    fn give_charged(w: &mut World<'_>, tool_id: &str, charges: u32) -> u64 {
        let tool = give(w, tool_id);
        let cell = give(w, "light_battery_cell");
        w.set_initial_charge(cell, charges).unwrap();
        w.install_cell(tool, cell);
        tool
    }

    fn slot(w: &World<'_>, id: u64, action: &str) -> usize {
        w.item_uses()
            .into_iter()
            .find(|u| u.item == id && u.action.action == action)
            .expect("survey use offered")
            .slot
    }

    /// Before `MISC_INSTRUMENTS_SURVEY`, none of the three survey tools appear
    /// in the use menu.
    #[test]
    fn survey_tools_wait_for_their_wave() {
        let mut w = world(15, "t_grass", &[], false);
        for id in ["gps_device", "propick_alpha", "sonar_device"] {
            give(&mut w, id);
        }
        assert!(w.item_uses().iter().all(|u| !matches!(
            u.action.action.as_str(),
            "gps_device" | "prospect_pick" | "sonar_scan"
        )));
    }

    /// `gps_device` matches BN radii (40 vs 120), excludes natural terrain,
    /// drains base + 0.1/tile charges, and reveals structures in range.
    #[test]
    fn gps_device_reveals_non_natural_tiles_and_spends_charge() {
        assert_eq!(gps_radius("gps_device"), 40);
        assert_eq!(gps_radius("mil_gps_device"), 120);
        assert_eq!(gps_charge_cost(0), 1);
        assert_eq!(gps_charge_cost(10), 2);
        // Hide the far floor behind a wall ring so line of sight does not reveal it.
        let mut walls = Vec::new();
        for x in 11..=13 {
            for y in 11..=13 {
                if (x, y) != (12, 12) {
                    walls.push((Point { x, y }, "t_wall"));
                }
            }
        }
        let mut w = world(15, "t_grass", &walls, true);
        let target = Point { x: 12, y: 12 };
        let gps = give_charged(&mut w, "gps_device", 50);
        let idx = slot(&w, gps, "gps_device");
        w.use_item(gps, idx).unwrap();
        assert!(w.remembered(target).is_some());
        assert!(w.survey_charge(gps) < 50);
    }

    /// `prospect_pick` respects BN radii (1/2/3/10) and reveals rock tiles
    /// inside its radius while leaving tiles outside unrevealed.
    #[test]
    fn prospect_pick_reveals_rock_within_bn_radius() {
        assert_eq!(prospect_radius("propick_alpha"), 1);
        assert_eq!(prospect_radius("propick_beta"), 2);
        assert_eq!(prospect_radius("propick_charlie"), 3);
        assert_eq!(prospect_radius("propick_debug"), 10);
        let near = Point { x: 8, y: 7 };
        let far = Point { x: 10, y: 7 };
        // Place walls directly around center so sight cannot reach `far` or behind `near`.
        let mut w = world(
            15,
            "t_floor",
            &[
                (near, "t_rock"),
                (Point { x: 9, y: 7 }, "t_wall"),
                (far, "t_rock"),
            ],
            true,
        );
        // Check `propick_alpha` (radius 1) does not reveal `far`.
        let pick = give(&mut w, "propick_alpha");
        let idx = slot(&w, pick, "prospect_pick");
        assert!(w.remembered(far).is_none());
        w.use_item(pick, idx).unwrap();
        assert!(w.remembered(near).is_some());
        assert!(w.remembered(far).is_none());
        // `propick_charlie` (radius 3) reaches `far`.
        let big = give(&mut w, "propick_charlie");
        let idx = slot(&w, big, "prospect_pick");
        w.use_item(big, idx).unwrap();
        assert!(w.remembered(far).is_some());
    }

    /// `sonar_scan` spends 100 charges and reveals underwater terrain within
    /// radius 10 while refusing when under-charged.
    #[test]
    fn sonar_scan_reveals_water_and_spends_100_charges() {
        let water = Point { x: 12, y: 7 };
        let mut walls = Vec::new();
        for y in 6..=8 {
            walls.push((Point { x: 11, y }, "t_wall"));
        }
        walls.push((water, "t_water_dp"));
        let mut w = world(15, "t_floor", &walls, true);
        let sonar = give_charged(&mut w, "sonar_device", 50);
        let idx = slot(&w, sonar, "sonar_scan");
        assert!(w.use_item(sonar, idx).is_err());

        let mut w = world(15, "t_floor", &walls, true);
        let sonar = give_charged(&mut w, "sonar_device", 100);
        let idx = slot(&w, sonar, "sonar_scan");
        assert!(w.remembered(water).is_none());
        w.use_item(sonar, idx).unwrap();
        assert!(w.remembered(water).is_some());
        assert_eq!(w.survey_charge(sonar), 0);
    }
}
