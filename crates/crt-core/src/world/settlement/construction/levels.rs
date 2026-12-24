//! Multi-level stair construction (`done_wood_stairs`, `done_dig_stair`,
//! `done_mine_downstair`, `done_mine_upstair`) matching BN `src/construction.cpp`.
//!
//! Strictly gated on `gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS`. Zero new saved
//! state: both floors' terrain changes persist through `Site::set_tile`, so
//! snapshots and `validate_layered_zones()` see the connected stairs directly.

use anyhow::{ensure, Context, Result};

use super::World;
use crate::{overmap::Vertical, world::gates, Cell, Point};

/// BN `src/construction.cpp:2137-2140`: liquids that block mining upward.
const LIQUID_TERRAINS: &[&str] = &[
    "t_water_sh",
    "t_sewage",
    "t_water_dp",
    "t_water_pool",
    "t_water_moving_sh",
    "t_water_moving_dp",
];

/// Stair construction variants handled by `items-construction-levels-stairs`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StairKind {
    /// `done_wood_stairs`: places `t_wood_stairs_up` below and `t_wood_stairs_down` above.
    WoodUp,
    /// `done_dig_stair`: digs down from the current floor.
    DigDown,
    /// `done_mine_downstair`: mines down through rock from the current floor.
    MineDown,
    /// `done_mine_upstair`: mines up toward the floor above.
    MineUp,
}

impl StairKind {
    /// Map BN `pre_special` / `post_special` strings to a stair handler.
    pub fn from_special(pre: Option<&str>, post: Option<&str>) -> Option<Self> {
        match (pre, post) {
            (None, Some("done_wood_stairs")) => Some(Self::WoodUp),
            (Some("check_down_OK"), Some("done_dig_stair")) => Some(Self::DigDown),
            (Some("check_down_OK"), Some("done_mine_downstair")) => Some(Self::MineDown),
            (Some("check_up_OK"), Some("done_mine_upstair")) => Some(Self::MineUp),
            _ => None,
        }
    }

    /// Direction of travel from the floor where the construction is built.
    pub fn direction(self) -> Vertical {
        match self {
            Self::WoodUp | Self::MineUp => Vertical::Up,
            Self::DigDown | Self::MineDown => Vertical::Down,
        }
    }
}

/// Summary of a stair passage connecting two adjacent floors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StairReport {
    pub kind: StairKind,
    pub at: Point,
    pub from_zone: String,
    pub to_zone: String,
    pub from_terrain: &'static str,
    pub to_terrain: &'static str,
}

impl<'a> World<'a> {
    /// Check whether a stair of `kind` can be built at `p` without mutating
    /// either floor. Returns the `(from_zone, to_zone, from_terrain, to_terrain)`
    /// pair on success.
    fn plan_stairs(
        &self,
        p: Point,
        kind: StairKind,
    ) -> Result<(String, String, &'static str, &'static str)> {
        ensure!(
            self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS),
            "stair construction is not enabled"
        );
        let _here = self.work_square(p)?;
        let dir = kind.direction();
        ensure!(
            self.level_coord().and_then(|c| c.neighbor(dir)).is_some(),
            "cannot build stairs past the map height limit"
        );
        let from_zone = self.active_zone().to_owned();
        let to_zone = self
            .floor_beside(&from_zone, dir)
            .context("adjacent floor is not loaded")?;
        let dest = self
            .zone_map(&to_zone)
            .and_then(|m| m.at(p))
            .context("stair square is outside the adjacent floor")?;
        let (from_terrain, to_terrain) = match kind {
            StairKind::WoodUp => ("t_wood_stairs_up", "t_wood_stairs_down"),
            StairKind::DigDown | StairKind::MineDown => {
                ensure!(
                    dest.terrain.id != "t_lava",
                    "cannot dig or mine stairs into lava"
                );
                let below = if dest.move_cost().is_none() {
                    "t_stairs_up"
                } else {
                    "t_ladder_up"
                };
                ("t_stairs_down", below)
            }
            StairKind::MineUp => {
                ensure!(
                    dest.terrain.id != "t_lava",
                    "cannot mine stairs up into lava"
                );
                ensure!(
                    !LIQUID_TERRAINS.contains(&dest.terrain.id.as_str()),
                    "cannot mine stairs up into liquid"
                );
                ("t_stairs_up", "t_stairs_down")
            }
        };
        let data = self.map.catalog();
        data.terrain(from_terrain)
            .with_context(|| format!("unknown stair terrain {from_terrain}"))?;
        data.terrain(to_terrain)
            .with_context(|| format!("unknown stair terrain {to_terrain}"))?;
        Ok((from_zone, to_zone, from_terrain, to_terrain))
    }

    /// Build a stair passage at `p` connecting the active floor and its
    /// vertical neighbor atomically. Refuses cleanly with zero mutation if
    /// gated off, out of height bounds, blocked by lava/liquid, or missing
    /// the adjacent floor.
    pub fn build_stairs(&mut self, p: Point, kind: StairKind) -> Result<StairReport> {
        let (from_zone, to_zone, from_terrain, to_terrain) = self.plan_stairs(p, kind)?;
        let data = self.map.catalog();
        let from_def = data.terrain(from_terrain).expect("checked terrain");
        let to_def = data.terrain(to_terrain).expect("checked terrain");

        let from_cell = Cell {
            terrain: from_def,
            furniture: self.map.at(p).expect("work square").furniture,
        };
        let to_cell = Cell {
            terrain: to_def,
            furniture: self
                .zone_map(&to_zone)
                .expect("checked floor")
                .at(p)
                .expect("checked square")
                .furniture,
        };

        let mut next = self.clone();
        next.edit_floor(&from_zone, p, from_cell)?;
        next.edit_floor(&to_zone, p, to_cell)?;
        next.refresh_senses();
        *self = next;

        Ok(StairReport {
            kind,
            at: p,
            from_zone,
            to_zone,
            from_terrain,
            to_terrain,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        overmap::{LevelCoord, RegionCoord},
        Calendar, Catalog, MapSpec, Survivor, Wave,
    };
    use serde_json::json;
    use std::sync::OnceLock;

    const STAND: Point = Point { x: 0, y: 0 };
    const STAIR: Point = Point { x: 1, y: 0 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                    {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT","DIGGABLE"]},
                    {"type":"terrain","id":"t_rock","name":"rock","move_cost":0,"symbol":"#","flags":[]},
                    {"type":"terrain","id":"t_rock_floor","name":"rock floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                    {"type":"terrain","id":"t_lava","name":"lava","move_cost":0,"symbol":"~","flags":["LIQUID"]},
                    {"type":"terrain","id":"t_water_sh","name":"shallow water","move_cost":4,"symbol":"~","flags":["LIQUID"]},
                    {"type":"terrain","id":"t_wood_stairs_up","name":"wooden stairs up","move_cost":2,"symbol":"<","flags":["TRANSPARENT","GOES_UP"]},
                    {"type":"terrain","id":"t_wood_stairs_down","name":"wooden stairs down","move_cost":2,"symbol":">","flags":["TRANSPARENT","GOES_DOWN"]},
                    {"type":"terrain","id":"t_stairs_up","name":"stairs up","move_cost":2,"symbol":"<","flags":["TRANSPARENT","GOES_UP"]},
                    {"type":"terrain","id":"t_stairs_down","name":"stairs down","move_cost":2,"symbol":">","flags":["TRANSPARENT","GOES_DOWN"]},
                    {"type":"terrain","id":"t_ladder_up","name":"ladder up","move_cost":2,"symbol":"<","flags":["TRANSPARENT","GOES_UP"]},
                    {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                    {"type":"weather_type","id":"clear","precip":"none"}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn floor(rows: &[&str], at: Point, wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": {
                "d": "t_dirt",
                "r": "t_rock",
                "f": "t_rock_floor",
                "l": "t_lava",
                "w": "t_water_sh",
            }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    }

    fn two_floors(
        lower_rows: &[&str],
        upper_rows: &[&str],
        wave: Wave,
    ) -> (World<'static>, String, String) {
        let region = RegionCoord::new(0, 0);
        let lower_id = LevelCoord::surface(region).zone_id();
        let upper_id = LevelCoord { region, z: 1 }.zone_id();
        let mut w = floor(lower_rows, STAND, wave);
        w.enter_zone(&upper_id, Some(floor(upper_rows, STAND, wave)))
            .unwrap();
        w.enter_zone(&lower_id, None).unwrap();
        (w, lower_id, upper_id)
    }

    /// BN `done_wood_stairs` connects both floors with `t_wood_stairs_up` /
    /// `t_wood_stairs_down`, enables vertical travel in both directions, and
    /// survives snapshot save/restore and `validate_layered_zones()`.
    #[test]
    fn wood_stairs_connect_both_floors_and_survive_snapshot_restore() {
        let (mut w, lower_id, upper_id) = two_floors(&[".."], &[".."], Wave::CURRENT);
        let report = w.build_stairs(STAIR, StairKind::WoodUp).unwrap();
        assert_eq!(report.from_terrain, "t_wood_stairs_up");
        assert_eq!(report.to_terrain, "t_wood_stairs_down");
        assert_eq!(w.map().at(STAIR).unwrap().terrain.id, "t_wood_stairs_up");
        assert!(Vertical::Up.available(w.map().at(STAIR).unwrap()));
        let upper_cell = w.zone_map(&upper_id).unwrap().at(STAIR).unwrap();
        assert_eq!(upper_cell.terrain.id, "t_wood_stairs_down");
        assert!(Vertical::Down.available(upper_cell));
        w.validate_layered_zones().unwrap();

        let snap = w.snapshot().unwrap();
        let mut restored = floor(&[".."], STAND, Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |id| {
                if id == upper_id {
                    Ok(floor(&[".."], STAND, Wave::CURRENT))
                } else {
                    anyhow::bail!("unexpected zone {id}")
                }
            })
            .unwrap();
        restored.validate_layered_zones().unwrap();
        assert_eq!(
            restored
                .zone_map(&lower_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_wood_stairs_up"
        );
        assert_eq!(
            restored
                .zone_map(&upper_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_wood_stairs_down"
        );
    }

    /// `DigDown` and `MineDown` choose `t_stairs_up` into solid rock,
    /// `t_ladder_up` into open space, and refuse `t_lava` without mutating.
    #[test]
    fn dig_and_mine_downstairs_choose_stairs_or_ladder_and_refuse_lava() {
        let region = RegionCoord::new(0, 0);
        let upper_id = LevelCoord::surface(region).zone_id();
        let lower_id = LevelCoord { region, z: -1 }.zone_id();

        let mut rock = floor(&[".d"], STAND, Wave::CURRENT);
        rock.enter_zone(&lower_id, Some(floor(&[".r"], STAND, Wave::CURRENT)))
            .unwrap();
        rock.enter_zone(&upper_id, None).unwrap();
        let r = rock.build_stairs(STAIR, StairKind::DigDown).unwrap();
        assert_eq!(
            (r.from_terrain, r.to_terrain),
            ("t_stairs_down", "t_stairs_up")
        );

        let mut open = floor(&[".f"], STAND, Wave::CURRENT);
        open.enter_zone(&lower_id, Some(floor(&[".."], STAND, Wave::CURRENT)))
            .unwrap();
        open.enter_zone(&upper_id, None).unwrap();
        let r = open.build_stairs(STAIR, StairKind::MineDown).unwrap();
        assert_eq!(
            (r.from_terrain, r.to_terrain),
            ("t_stairs_down", "t_ladder_up")
        );

        let mut lava = floor(&[".d"], STAND, Wave::CURRENT);
        lava.enter_zone(&lower_id, Some(floor(&[".l"], STAND, Wave::CURRENT)))
            .unwrap();
        lava.enter_zone(&upper_id, None).unwrap();
        assert!(lava.build_stairs(STAIR, StairKind::DigDown).is_err());
        assert_eq!(lava.map().at(STAIR).unwrap().terrain.id, "t_dirt");
        assert_eq!(
            lava.zone_map(&lower_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_lava"
        );
    }

    /// `MineUp` connects both floors with stairs and refuses lava or liquid above.
    #[test]
    fn mine_upstair_connects_floors_and_refuses_lava_or_water() {
        let (mut ok, _, upper_id) = two_floors(&[".r"], &[".."], Wave::CURRENT);
        let r = ok.build_stairs(STAIR, StairKind::MineUp).unwrap();
        assert_eq!(
            (r.from_terrain, r.to_terrain),
            ("t_stairs_up", "t_stairs_down")
        );
        assert_eq!(
            ok.zone_map(&upper_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_stairs_down"
        );

        let (mut water, _, upper_id) = two_floors(&[".r"], &[".w"], Wave::CURRENT);
        assert!(water.build_stairs(STAIR, StairKind::MineUp).is_err());
        assert_eq!(water.map().at(STAIR).unwrap().terrain.id, "t_rock");
        assert_eq!(
            water
                .zone_map(&upper_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_water_sh"
        );

        let (mut lava, _, _) = two_floors(&[".r"], &[".l"], Wave::CURRENT);
        assert!(lava.build_stairs(STAIR, StairKind::MineUp).is_err());
        assert_eq!(lava.map().at(STAIR).unwrap().terrain.id, "t_rock");
    }

    /// `from_special` maps all 4 BN stair pairs, and earlier waves refuse cleanly.
    #[test]
    fn stairs_gate_and_special_mapping() {
        assert_eq!(
            StairKind::from_special(None, Some("done_wood_stairs")),
            Some(StairKind::WoodUp)
        );
        assert_eq!(
            StairKind::from_special(Some("check_down_OK"), Some("done_dig_stair")),
            Some(StairKind::DigDown)
        );
        assert_eq!(
            StairKind::from_special(Some("check_down_OK"), Some("done_mine_downstair")),
            Some(StairKind::MineDown)
        );
        assert_eq!(
            StairKind::from_special(Some("check_up_OK"), Some("done_mine_upstair")),
            Some(StairKind::MineUp)
        );
        assert_eq!(StairKind::from_special(None, Some("done_other")), None);

        let (mut old, _, upper_id) =
            two_floors(&[".."], &[".."], Wave::of_release("0.209.0").unwrap());
        assert!(old.build_stairs(STAIR, StairKind::WoodUp).is_err());
        assert_eq!(old.map().at(STAIR).unwrap().terrain.id, "t_floor");
        assert_eq!(
            old.zone_map(&upper_id)
                .unwrap()
                .at(STAIR)
                .unwrap()
                .terrain
                .id,
            "t_floor"
        );
    }
}
