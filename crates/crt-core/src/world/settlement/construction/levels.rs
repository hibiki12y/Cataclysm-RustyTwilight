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

/// Summary of a finished stair job.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StairReport {
    pub kind: StairKind,
    pub at: Point,
    pub from_zone: String,
    pub to_zone: String,
    pub from_terrain: &'static str,
    /// `None` where the work met lava or water and stopped.
    pub to_terrain: Option<&'static str>,
}

impl<'a> World<'a> {
    /// The tiles of a passage that nothing is in the way of.
    fn stair_tiles(kind: StairKind, dest: Cell<'_>) -> (&'static str, &'static str) {
        match kind {
            StairKind::WoodUp => ("t_wood_stairs_up", "t_wood_stairs_down"),
            StairKind::DigDown | StairKind::MineDown => {
                let below = if dest.move_cost().is_none() {
                    "t_stairs_up"
                } else {
                    "t_ladder_up"
                };
                ("t_stairs_down", below)
            }
            StairKind::MineUp => ("t_stairs_up", "t_stairs_down"),
        }
    }

    /// The other floor of a passage from the active one.
    fn stair_floor(&self, p: Point, kind: StairKind) -> Result<(String, Cell<'a>)> {
        let dir = kind.direction();
        ensure!(
            self.level_coord().and_then(|c| c.neighbor(dir)).is_some(),
            "cannot build stairs past the map height limit"
        );
        let (to_zone, dest) = match self.floor_beside(self.active_zone(), dir) {
            Some(to_zone) => {
                let dest = self
                    .zone_map(&to_zone)
                    .and_then(|m| m.at(p))
                    .context("stair square is outside the adjacent floor")?;
                (to_zone, dest)
            }
            None => (
                self.floor_to_raise(dir, Some(p))?,
                self.raised_cell(dir, p)?,
            ),
        };
        Ok((to_zone, dest))
    }

    /// Whether a stair job of `kind` can start at `p`. BN finds lava and water
    /// only when the work is done, so neither is asked here.
    pub(super) fn stairs_ready(&self, p: Point, kind: StairKind) -> Result<()> {
        let (to_zone, dest) = self.stair_floor(p, kind)?;
        if self.zone_map(&to_zone).is_none() {
            return Ok(());
        }
        self.keeps_stairs(p, &to_zone, Self::stair_tiles(kind, dest).1)
    }

    /// BN `done_wood_stairs`, `done_dig_stair`, `done_mine_downstair` and
    /// `done_mine_upstair`. BN asks whether to go on over lava; CRT takes the
    /// answer no.
    pub fn build_stairs(&mut self, p: Point, kind: StairKind) -> Result<StairReport> {
        ensure!(
            self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS),
            "stair construction is not enabled"
        );
        let (to_zone, dest) = self.stair_floor(p, kind)?;
        let from_zone = self.active_zone().to_owned();
        let liquid = LIQUID_TERRAINS.contains(&dest.terrain.id.as_str());
        let failed = match kind {
            StairKind::WoodUp => None,
            StairKind::DigDown if dest.terrain.id == "t_lava" => Some(("t_pit", 8)),
            StairKind::MineDown if dest.terrain.id == "t_lava" => Some(("t_pit", 12)),
            StairKind::MineUp if dest.terrain.id == "t_lava" || liquid => {
                Some(("t_rock_floor", 12))
            }
            _ => None,
        };
        let (from_terrain, to_terrain) = match failed {
            Some((id, _)) => (id, None),
            None => {
                let (from, to) = Self::stair_tiles(kind, dest);
                (from, Some(to))
            }
        };
        let data = self.map.catalog();
        let terrain = |id: &str| {
            data.terrain(id)
                .with_context(|| format!("unknown stair terrain {id}"))
        };
        let from_cell = Cell {
            terrain: terrain(from_terrain)?,
            furniture: self.map.at(p).context("work square")?.furniture,
        };
        let mut next = self.clone();
        // Before the stair stands, which would tell of a floor already there.
        if to_terrain.is_some() && next.zone_map(&to_zone).is_none() {
            next.raise_floor(kind.direction(), Some(p), p)?;
        }
        next.edit_floor(&from_zone, p, from_cell)?;
        if let Some(to) = to_terrain {
            let to_cell = Cell {
                terrain: terrain(to)?,
                furniture: dest.furniture,
            };
            ensure!(
                to_cell.move_cost().is_some(),
                "impassable furniture blocks the landing"
            );
            next.edit_floor(&to_zone, p, to_cell)?;
        }
        if let Some((_, lumber)) = failed {
            for (id, count) in [("rope_30", 1), ("2x4", lumber)] {
                let item = data
                    .item_kind(id)
                    .with_context(|| format!("unknown item {id}"))?;
                next.place_ground_stack(next.player, item, count)?;
            }
        }
        // BN charges a dig down before it sees the lava, a dig up only after.
        if failed.is_none() || kind != StairKind::MineUp {
            next.tire_from_stairs(kind);
        }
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
                    {"type":"terrain","id":"t_pit","name":"pit","move_cost":8,"symbol":"0","flags":["TRANSPARENT"]},
                    {"type":"GENERIC","id":"rope_30","name":"rope","weight":"1 g","volume":"1 ml"},
                    {"type":"AMMO","id":"2x4","name":"2x4","ammo_type":"components","weight":"1 g","volume":"1 ml","count":1},
                    {"type":"ammunition_type","id":"components","name":"components","default":"2x4"},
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
        assert_eq!(report.to_terrain, Some("t_wood_stairs_down"));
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

    /// `DigDown` and `MineDown` choose `t_stairs_up` into solid rock and
    /// `t_ladder_up` into open space.
    #[test]
    fn dig_and_mine_downstairs_choose_stairs_or_ladder() {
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
            ("t_stairs_down", Some("t_stairs_up"))
        );

        let mut open = floor(&[".f"], STAND, Wave::CURRENT);
        open.enter_zone(&lower_id, Some(floor(&[".."], STAND, Wave::CURRENT)))
            .unwrap();
        open.enter_zone(&upper_id, None).unwrap();
        let r = open.build_stairs(STAIR, StairKind::MineDown).unwrap();
        assert_eq!(
            (r.from_terrain, r.to_terrain),
            ("t_stairs_down", Some("t_ladder_up"))
        );
    }

    /// `MineUp` connects both floors with stairs.
    #[test]
    fn mine_upstair_connects_floors() {
        let (mut w, _, upper_id) = two_floors(&[".r"], &[".."], Wave::CURRENT);
        let r = w.build_stairs(STAIR, StairKind::MineUp).unwrap();
        assert_eq!(
            (r.from_terrain, r.to_terrain),
            ("t_stairs_up", Some("t_stairs_down"))
        );
        let above = w.zone_map(&upper_id).unwrap().at(STAIR).unwrap();
        assert_eq!(above.terrain.id, "t_stairs_down");
    }

    /// What: BN stops a mine or a dig at lava or water, leaves a half made
    /// square and gives back a rope and lumber. How: mine up into water and
    /// dig down into lava; the other floor does not change.
    #[test]
    fn water_above_and_lava_below_stop_the_work_and_return_lumber() {
        let dropped = |w: &World<'_>, id: &str| -> u32 {
            w.items_at(STAND)
                .iter()
                .filter(|&&(kind, _)| w.item_id(kind) == id)
                .map(|&(_, n)| n)
                .sum()
        };
        let (mut water, _, upper_id) = two_floors(&[".r"], &[".w"], Wave::CURRENT);
        let r = water.build_stairs(STAIR, StairKind::MineUp).unwrap();
        assert_eq!((r.from_terrain, r.to_terrain), ("t_rock_floor", None));
        assert_eq!(
            (dropped(&water, "rope_30"), dropped(&water, "2x4")),
            (1, 12)
        );
        let above = water.zone_map(&upper_id).unwrap().at(STAIR).unwrap();
        assert_eq!(above.terrain.id, "t_water_sh");

        let region = RegionCoord::new(0, 0);
        let lower_id = LevelCoord { region, z: -1 }.zone_id();
        let mut lava = floor(&[".d"], STAND, Wave::CURRENT);
        lava.enter_zone(&lower_id, Some(floor(&[".l"], STAND, Wave::CURRENT)))
            .unwrap();
        lava.enter_zone(&LevelCoord::surface(region).zone_id(), None)
            .unwrap();
        let r = lava.build_stairs(STAIR, StairKind::DigDown).unwrap();
        assert_eq!((r.from_terrain, r.to_terrain), ("t_pit", None));
        assert_eq!((dropped(&lava, "rope_30"), dropped(&lava, "2x4")), (1, 8));
        let below = lava.zone_map(&lower_id).unwrap().at(STAIR).unwrap();
        assert_eq!(below.terrain.id, "t_lava");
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
