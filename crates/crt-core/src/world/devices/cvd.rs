//! CVD diamond coating rules matching `data/json/lua/cvd_machine.lua`,
//! `f_cvdmachine`, and requirement `cvd_diamond`.

use anyhow::{ensure, Context, Result};

use super::{in_reach, on_foot, square};
use crate::{
    gates,
    work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker},
    Point, World,
};

pub(super) const FURN_CVD: &str = "f_cvdmachine";
/// `volume_per_batch` / `volume_per_time`: 250 ml.
const VOLUME_PER_BATCH_ML: i64 = 250;
/// `time_to_enchant`: 3 minutes per 250 ml batch (`3 * 60 * 100` moves).
pub(super) const TIME_PER_BATCH_MOVES: u32 = 3 * 60 * 100;

/// Requirement groups from `data/json/requirements/materials.json` (`cvd_diamond`).
const GROUP_GAS: &[(&str, u32)] = &[("plasma", 5), ("c_hydrogen_gas", 20)];
const GROUP_CARBON: &[(&str, u32)] = &[("charcoal", 25), ("coal_lump", 25)];

/// BN multiplies the cost and the time by `max( 1, int( volume / 250 ml ) )`.
pub(super) fn batches_for_volume(volume_ml: i64) -> u32 {
    (volume_ml / VOLUME_PER_BATCH_ML).max(1) as u32
}

/// `MELEE_STAT`: BN's `is_melee` asks for more than this much damage.
const MELEE_STAT: i32 = 5;

fn is_eligible(world: &World<'_>, item_id: u64) -> Option<(&'static str, u32)> {
    let item = world.instance(item_id)?;
    let reachable = item
        .position
        .map_or(true, |pos| world.can_access_items(pos));
    if !reachable || world.is_diamond_coated(item_id) {
        return None;
    }
    let def = world.map().catalog().definition_for_item(item.kind)?;
    if !def.materials.contains("steel") || def.cutting <= MELEE_STAT {
        return None;
    }
    Some(("steel", batches_for_volume(def.volume_ml)))
}

fn pick_alternative(
    world: &World<'_>,
    group: &[(&'static str, u32)],
    batches: u32,
) -> Option<(&'static str, u32)> {
    for &(id, per_batch) in group {
        let need = per_batch.saturating_mul(batches);
        if world.available_device_material(id) >= need {
            return Some((id, need));
        }
    }
    None
}

struct CoatPlan {
    _at: Point,
    item_id: u64,
    batches: u32,
    gas: (&'static str, u32),
    carbon: (&'static str, u32),
}

fn plan_coat(world: &World<'_>, order: &Order) -> Result<CoatPlan, Words> {
    on_foot(world)?;
    let at = square(order)?;
    in_reach(world, at)?;
    if !world.furniture_is(at, FURN_CVD) {
        return Err(Words::new(
            "CVD 장치가 아닙니다.",
            "That is not a CVD machine.",
        ));
    }
    let item_id: u64 = order
        .pick
        .parse()
        .map_err(|_| Words::new("코팅할 물품을 선택하세요.", "Select an item to coat."))?;
    if world.is_diamond_coated(item_id) {
        return Err(Words::new(
            "이미 다이아몬드 코팅이 되어 있습니다.",
            "This item is already diamond coated.",
        ));
    }
    let Some((_, batches)) = is_eligible(world, item_id) else {
        return Err(Words::new(
            "강철 날붙이만 코팅할 수 있습니다.",
            "Only steel cutting or stabbing weapons can be coated.",
        ));
    };
    let Some(gas) = pick_alternative(world, GROUP_GAS, batches) else {
        let need_plasma = 5 * batches;
        let need_h = 20 * batches;
        return Err(Words::new(
            format!("플라즈마 {need_plasma} 또는 수소 가스 {need_h}이(가) 필요합니다."),
            format!("Requires {need_plasma} plasma or {need_h} hydrogen gas."),
        ));
    };
    let Some(carbon) = pick_alternative(world, GROUP_CARBON, batches) else {
        let need_c = 25 * batches;
        return Err(Words::new(
            format!("목탄 {need_c} 또는 석탄 {need_c}이(가) 필요합니다."),
            format!("Requires {need_c} charcoal or {need_c} coal."),
        ));
    };
    Ok(CoatPlan {
        _at: at,
        item_id,
        batches,
        gas,
        carbon,
    })
}

pub(in crate::world) const COAT: Job = Job {
    id: "cvd_diamond_coat",
    wave: gates::LUA_CORE_DEVICES,
    name: ("다이아몬드 코팅", "Diamond coating"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if !world.furniture_is(at, FURN_CVD) {
            return Vec::new();
        }
        world
            .instances()
            .filter_map(|item| {
                is_eligible(world, item.id)?;
                let name = world
                    .map()
                    .catalog()
                    .definition_for_item(item.kind)
                    .map_or_else(|| world.item_id(item.kind), |d| d.name.as_str());
                Some(Choice {
                    pick: item.id.to_string(),
                    label: Some(Words::new(name.to_owned(), name.to_owned())),
                    ..Choice::default()
                })
            })
            .collect()
    },
    plan: |world, order| {
        let plan = plan_coat(world, order)?;
        let moves = plan.batches.saturating_mul(TIME_PER_BATCH_MOVES);
        Ok(Plan {
            moves,
            note: Some(Words::new(
                format!(
                    "{} {}, {} {}",
                    plan.gas.0, plan.gas.1, plan.carbon.0, plan.carbon.1
                ),
                format!(
                    "{} {}, {} {}",
                    plan.gas.0, plan.gas.1, plan.carbon.0, plan.carbon.1
                ),
            )),
        })
    },
    ready: |world, work| plan_coat(world, &work.order).map(drop),
    check: |world, work| {
        let item_id: u64 = work.order.pick.parse().context("invalid CVD item id")?;
        ensure!(
            work.notes.is_null()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_))
                && (1..=world.items.last_id).contains(&item_id)
                && work.total > 0
                && work.total % TIME_PER_BATCH_MOVES == 0,
            "impossible record of {}",
            work.job
        );
        Ok(())
    },
    finish: |world, work| {
        let plan = match plan_coat(world, &work.order) {
            Ok(plan) => plan,
            Err(words) => {
                return Ok(Finish {
                    said: vec![words],
                    next: None,
                });
            }
        };
        world.consume_device_material(plan.gas.0, plan.gas.1);
        world.consume_device_material(plan.carbon.0, plan.carbon.1);
        world.isolate_item(plan.item_id);
        world.devices_mut().coated.insert(plan.item_id);
        let name = world
            .instance(plan.item_id)
            .and_then(|it| world.map().catalog().definition_for_item(it.kind))
            .map_or("item", |d| d.name.as_str())
            .to_owned();
        Ok(Finish {
            said: vec![Words::new(
                format!("{name}에 다이아몬드 코팅을 입혔습니다."),
                format!("You apply a diamond coating to the {name}."),
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};
