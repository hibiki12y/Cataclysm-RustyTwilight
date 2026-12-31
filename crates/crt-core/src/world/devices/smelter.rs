//! Ore smelter rules matching `data/json/lua/iuse/ore_smelter.lua`:
//! 16 charcoal per ore, 4 hours of smelting, deterministic ingot output.

use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{in_reach, on_foot, square};
use crate::{
    gates,
    work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker},
    Point, World,
};

pub(super) const FURN_EMPTY: &str = "f_ore_smelter_empty";
pub(super) const FURN_FULL: &str = "f_ore_smelter_full";
/// 4 hours in BN moves (`4 * 3600 * 100`).
pub(super) const SMELT_DURATION: u64 = 4 * 3600 * 100;
const FUEL_ID: &str = "charcoal";
const FUEL_PER_ORE: u32 = 16;

const ORES: &[(&str, &str)] = &[
    ("iron_ore", "steel_lump"),
    ("copper_ore", "copper"),
    ("lead_ore", "lead"),
    ("tin_ore", "tin"),
    ("silver_ore", "silver_small"),
    ("gold_ore", "gold_small"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Smelter {
    pub(super) started: u64,
    pub(super) ores: BTreeMap<String, u32>,
}

impl Smelter {
    pub(super) fn validate(&self, world: &World<'_>) -> Result<()> {
        ensure!(
            self.started <= world.elapsed_moves,
            "smelter start time {} is in the future (now {})",
            self.started,
            world.elapsed_moves
        );
        ensure!(!self.ores.is_empty(), "empty active smelter");
        for (ore, &count) in &self.ores {
            ensure!(
                result_for_ore(ore).is_some() && count > 0,
                "invalid smelter ore {ore} x{count}"
            );
        }
        Ok(())
    }
}

fn result_for_ore(ore_id: &str) -> Option<&'static str> {
    ORES.iter()
        .find(|&&(id, _)| id == ore_id)
        .map(|&(_, result)| result)
}

fn ores_at(world: &World<'_>, at: Point) -> (Vec<u64>, BTreeMap<String, u32>, u32) {
    let mut ids = Vec::new();
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut total = 0_u32;
    for item in world.instances() {
        if item.position == Some(at) {
            let id = world.item_id(item.kind);
            if result_for_ore(id).is_some() {
                ids.push(item.id);
                *counts.entry(id.to_owned()).or_default() += 1;
                total = total.saturating_add(1);
            }
        }
    }
    (ids, counts, total)
}

impl World<'_> {
    /// The ores in an empty smelter and the charcoal that they take.
    pub fn smelter_load(&self, at: Point) -> (u32, u32) {
        let count = ores_at(self, at).2;
        (count, count.saturating_mul(FUEL_PER_ORE))
    }
}

fn plan_start(world: &World<'_>, order: &Order) -> Result<(Point, u32), Words> {
    on_foot(world)?;
    let at = square(order)?;
    in_reach(world, at)?;
    if !world.furniture_is(at, FURN_EMPTY) {
        return Err(Words::new(
            "빈 제련로가 아닙니다.",
            "That is not an empty ore smelter.",
        ));
    }
    let (_, _, count) = ores_at(world, at);
    if count == 0 {
        return Err(Words::new(
            "제련로 안에 제련할 수 있는 금속이 없습니다.",
            "The smelter does not have suitable metal to smelt.",
        ));
    }
    let need = count.saturating_mul(FUEL_PER_ORE);
    let have = world.available_device_material(FUEL_ID);
    if have < need {
        return Err(Words::new(
            format!("목탄 {need}개가 필요합니다 (보유 {have}개)."),
            format!("Requires {need} charcoal (have {have})."),
        ));
    }
    Ok((at, count))
}

pub(in crate::world) const SMELT_START: Job = Job {
    id: "ore_smelter_start",
    wave: gates::LUA_CORE_DEVICES,
    name: ("제련 시작", "Start smelting"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if world.furniture_is(at, FURN_EMPTY) {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| {
        let (_, count) = plan_start(world, order)?;
        let need = count.saturating_mul(FUEL_PER_ORE);
        Ok(Plan {
            moves: 0,
            note: Some(Words::new(
                format!("광석 {count}개, 목탄 {need}개, 4시간"),
                format!("{count} ores, {need} charcoal, 4 hours"),
            )),
        })
    },
    ready: |world, work| plan_start(world, &work.order).map(drop),
    check: |_, work| {
        ensure!(
            work.notes.is_null()
                && work.order.pick.is_empty()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_))
                && work.total == 0,
            "impossible record of {}",
            work.job
        );
        Ok(())
    },
    finish: |world, work| {
        let (at, count) = match plan_start(world, &work.order) {
            Ok(ok) => ok,
            Err(words) => {
                return Ok(Finish {
                    said: vec![words],
                    next: None,
                });
            }
        };
        let (ore_ids, ores, _) = ores_at(world, at);
        let need = count.saturating_mul(FUEL_PER_ORE);
        world.consume_device_material(FUEL_ID, need);
        for id in ore_ids {
            world.consume_material(id, 1);
        }
        if let Some(mut cell) = world.map().at(at) {
            if let Some(furn) = world.map().catalog().furniture(FURN_FULL) {
                cell.furniture = Some(furn);
                world.edit_site(at, cell);
            }
        }
        let Some(index) = world.cell_index(at) else {
            anyhow::bail!("smelter square out of bounds");
        };
        let zone = world.active_zone().to_owned();
        let started = world.elapsed_moves;
        world
            .devices_mut()
            .smelters
            .entry(zone)
            .or_default()
            .insert(index, Smelter { started, ores });
        Ok(Finish {
            said: vec![Words::new(
                "제련을 시작했습니다. 완료까지 약 4시간 걸립니다.",
                "You light the smelter. It will be finished in about 4 hours.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(in crate::world) const SMELT_CHECK: Job = Job {
    id: "ore_smelter_check",
    wave: gates::LUA_CORE_DEVICES,
    name: ("제련로 확인", "Check ore smelter"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if world.furniture_is(at, FURN_FULL) {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| {
        on_foot(world)?;
        let at = square(order)?;
        in_reach(world, at)?;
        if !world.furniture_is(at, FURN_FULL) {
            return Err(Words::new(
                "가동 중인 제련로가 아닙니다.",
                "That is not a filled ore smelter.",
            ));
        }
        Ok(Plan {
            moves: 0,
            note: None,
        })
    },
    ready: |world, work| {
        on_foot(world)?;
        let at = square(&work.order)?;
        in_reach(world, at)?;
        if !world.furniture_is(at, FURN_FULL) {
            return Err(Words::new(
                "가동 중인 제련로가 아닙니다.",
                "That is not a filled ore smelter.",
            ));
        }
        Ok(())
    },
    check: |_, work| {
        ensure!(
            work.notes.is_null()
                && work.order.pick.is_empty()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_))
                && work.total == 0,
            "impossible record of {}",
            work.job
        );
        Ok(())
    },
    finish: |world, work| {
        let at = match square(&work.order) {
            Ok(at) => at,
            Err(words) => {
                return Ok(Finish {
                    said: vec![words],
                    next: None,
                });
            }
        };
        if let Err(words) = in_reach(world, at) {
            return Ok(Finish {
                said: vec![words],
                next: None,
            });
        }
        if !world.furniture_is(at, FURN_FULL) {
            return Ok(Finish {
                said: vec![Words::new(
                    "가동 중인 제련로가 아닙니다.",
                    "That is not a filled ore smelter.",
                )],
                next: None,
            });
        }
        let Some(index) = world.cell_index(at) else {
            return Ok(Finish {
                said: vec![Words::new(
                    "제련로 위치를 확인할 수 없습니다.",
                    "Cannot locate the smelter.",
                )],
                next: None,
            });
        };
        let zone = world.active_zone().to_owned();
        let started = world
            .features
            .devices
            .as_deref()
            .and_then(|d| d.smelters.get(&zone))
            .and_then(|cells| cells.get(&index))
            .map_or(0, |s| s.started);
        let elapsed = world.elapsed_moves.saturating_sub(started);
        if elapsed < SMELT_DURATION {
            let remaining_hours = (SMELT_DURATION - elapsed) / 360_000;
            return Ok(Finish {
                said: vec![Words::new(
                    format!("제련 완료까지 약 {remaining_hours}시간 남았습니다."),
                    format!("Smelting will be finished in about {remaining_hours} hours."),
                )],
                next: None,
            });
        }
        let ores = world
            .features
            .devices
            .as_mut()
            .and_then(|d| d.smelters.get_mut(&zone))
            .and_then(|cells| cells.remove(&index))
            .map(|s| s.ores)
            .unwrap_or_default();
        world.prune_devices();
        if let Some(mut cell) = world.map().at(at) {
            if let Some(furn) = world.map().catalog().furniture(FURN_EMPTY) {
                cell.furniture = Some(furn);
                world.edit_site(at, cell);
            }
        }
        for (ore, count) in ores {
            if let Some(res_id) = result_for_ore(&ore) {
                world.place_item_by_id(at, res_id, count)?;
            }
        }
        Ok(Finish {
            said: vec![Words::new(
                "제련로에서 재료를 꺼냅니다.",
                "You retrieve the materials from the smelter.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};
