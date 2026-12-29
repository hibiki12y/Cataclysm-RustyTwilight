//! Mending a vehicle engine fault as a job that takes time, after BN
//! `ACT_MEND_ITEM` and `activity_handlers.cpp: mend_item_finish`. The part is
//! used up only at the end, so a disturbed mechanic loses nothing and goes on
//! with the rest of the time.

use super::{
    faults::{engine_fault, EngineFault},
    World,
};
use crate::{
    crafting::{Component, Consumption, Quality, Requirements},
    world::{
        gates,
        work::{Answer, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
    },
    Point, MOVES_PER_TURN,
};

/// Saves name it.
pub(super) const ID: &str = "mend_vehicle_fault";

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

/// Every faulty engine part at `square`: its vehicle, its index and the fault.
fn faulty_at(world: &World<'_>, square: Point) -> Vec<(u32, usize, &'static EngineFault)> {
    let mut found = Vec::new();
    for v in world.vehicles() {
        if v.zone != world.active_zone() || v.folded_item.is_some() || v.systems.racked.is_some() {
            continue;
        }
        for (index, part) in v.parts.iter().enumerate() {
            if v.position(part.offset) == Some(square) {
                let faults = part.systems.faults.iter();
                found.extend(faults.filter_map(|id| Some((v.id, index, engine_fault(id)?))));
            }
        }
    }
    found
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    let (Worker::Survivor, &Target::Square(square)) = (worker, target) else {
        return Vec::new();
    };
    faulty_at(world, square)
        .into_iter()
        .map(|(_, _, fault)| Choice {
            pick: fault.id.into(),
            label: Some(words(fault.name_ko, fault.name_en)),
            ..Default::default()
        })
        .collect()
}

/// The condition of the job and what it will use up.
fn check(world: &World<'_>, order: &Order) -> Result<(u32, usize, Consumption), Words> {
    let gone = || words("고칠 고장이 없습니다.", "There is nothing to mend.");
    let Target::Square(square) = order.target else {
        return Err(gone());
    };
    if square
        .x
        .abs_diff(world.player.x)
        .max(square.y.abs_diff(world.player.y))
        > 1
    {
        return Err(words(
            "엔진에 손이 닿지 않습니다.",
            "The engine is out of reach.",
        ));
    }
    let (id, part, fault) = faulty_at(world, square)
        .into_iter()
        .find(|(_, _, fault)| fault.id == order.pick)
        .ok_or_else(gone)?;
    if world.vehicle(id).is_some_and(|v| v.speed != 0) {
        return Err(words(
            "운전 중에는 고장난 부품을 고칠 수 없습니다.",
            "You can't mend stuff while driving.",
        ));
    }
    for &(skill, level) in fault.skills {
        if world.skill(skill) < level {
            let ko = if skill == "electronics" {
                "전자공학"
            } else {
                "기계공학"
            };
            return Err(Words::new(
                format!("기술이 모자랍니다: {ko} {level}"),
                format!("You need {skill} {level}."),
            ));
        }
    }
    let components = if fault.components.is_empty() {
        Vec::new()
    } else {
        let one = |&id: &&str| Component {
            id: id.into(),
            count: 1,
            recoverable: false,
        };
        vec![fault.components.iter().map(one).collect()]
    };
    let needs = Requirements {
        components,
        tools: Vec::new(),
        qualities: vec![vec![Quality {
            id: fault.quality.into(),
            level: fault.quality_level,
            amount: 1,
        }]],
    };
    let lack = || {
        words(
            "필요한 도구나 부품이 없습니다.",
            "You lack the tool or the part.",
        )
    };
    let recipes = world.map.catalog().recipe_catalog().map_err(|_| lack())?;
    let plan = world
        .check_requirements(recipes, &needs, 1)
        .map_err(|_| lack())?;
    Ok((id, part, plan))
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    check(world, order)?;
    let fault = engine_fault(&order.pick).expect("checked above");
    Ok(Plan {
        moves: fault.time_seconds.saturating_mul(MOVES_PER_TURN),
        note: None,
    })
}

fn finish(world: &mut World<'_>, work: &mut Work) -> anyhow::Result<Finish> {
    let (id, part, used) = check(world, &work.order)?;
    world.apply_consumption(&used);
    world.vehicle_mut(id).parts[part]
        .systems
        .faults
        .remove(&work.order.pick);
    Ok(Finish {
        said: vec![words("고장을 고쳤습니다.", "You mend the engine.")],
        next: None,
    })
}

fn verify_work(_world: &World<'_>, work: &Work) -> anyhow::Result<()> {
    anyhow::ensure!(work.notes.is_null(), "unexpected notes of {}", work.job);
    anyhow::ensure!(
        matches!(work.order.target, Target::Square(_)),
        "expected square target for {}",
        work.job
    );
    anyhow::ensure!(
        engine_fault(&work.order.pick).is_some(),
        "unknown engine fault {}",
        work.order.pick
    );
    anyhow::ensure!(
        work.order.tool.is_none(),
        "unexpected tool for {}",
        work.job
    );
    anyhow::ensure!(
        work.order.answer == Answer::None,
        "unexpected answer for {}",
        work.job
    );
    Ok(())
}

pub(in crate::world) const MEND_FAULT: Job = Job {
    id: ID,
    wave: gates::ITEMS_ENGINE_FAULTS,
    name: ("엔진 고장 수리", "Mend an engine fault"),
    choices,
    plan,
    ready: |world, work| check(world, &work.order).map(drop),
    pace: |world, work| world.activity_pace("ACT_MEND_ITEM", work.order.worker),
    finish,
    check: verify_work,
    ..Job::PLAIN
};
