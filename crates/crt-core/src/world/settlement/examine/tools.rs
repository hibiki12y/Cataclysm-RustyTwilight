//! Jobs that use the tool of a piece of furniture: `use_furn_fake_item` of BN.
//! This package opens the repairs and `manualnoise`. The package of another
//! action adds one [`Job`] with `World::furniture_tools_for`,
//! `furniture_charges` and `pay_furniture`, one row in the table, and takes
//! its line out of [`CLOSED_ACTIONS`].
use super::super::super::World;
use crate::{
    crafting::RepairOutcome,
    gates,
    work::{Choice, Finish, Job, Order, Plan, Target, Words, Worker},
    Point,
};
use anyhow::{bail, Result};

/// `moves` and `noise` of the `manualnoise` action of BN's fake_billybass.
const NOISE_MOVES: u32 = 100;
const NOISE_VOLUME: u8 = 50;

/// Actions of furniture tools that no rule does yet, with the name of each in
/// both languages. The menu shows them with the reason.
const CLOSED_ACTIONS: &[(&str, &str, &str)] = &[
    ("train_skill", "훈련", "Practise"),
    ("PLAY_GAME", "게임", "Play"),
    ("ARTIFACT_ANALYZER", "유물 분석", "Analyze an artifact"),
    ("dna_editor", "유전자 편집", "Edit DNA"),
    ("GUN_REPAIR", "총기 수리", "Repair a gun"),
    ("sew_advanced", "의복 개조", "Modify clothing"),
    ("cauterize", "상처 지지기", "Cauterize"),
];

/// The square of an order of the survivor.
pub(super) fn square(order: &Order) -> Result<Point> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => bail!("furniture stands on a square"),
    }
}

pub(super) fn gone() -> Words {
    Words::new("도구가 사라졌습니다.", "The tool is gone.")
}

fn split(pick: &str) -> Option<(&str, u64)> {
    let (tool, item) = pick.split_once('/')?;
    Some((tool, item.parse().ok()?))
}

fn repair_of(world: &World<'_>, order: &Order) -> Result<(u32, u16, u16), Words> {
    let (Ok(at), Some((tool, item))) = (square(order), split(&order.pick)) else {
        return Err(gone());
    };
    world.furniture_repair_chance(at, tool, item)
}

fn name<'a>(world: &'a World<'_>, id: &'a str) -> &'a str {
    let data = world.map().catalog();
    data.item_kind(id)
        .and_then(|kind| data.definition_for_item(kind))
        .map_or(id, |def| def.name.as_str())
}

fn outcome_words(outcome: RepairOutcome) -> Words {
    let (ko, en) = match outcome {
        RepairOutcome::Refitted => ("치수 맞춤 완료", "Refitted"),
        RepairOutcome::Downsized => ("작은 체형에 맞게 줄임", "Downsized"),
        RepairOutcome::Upsized => ("일반 치수로 늘림", "Upsized"),
        RepairOutcome::Reinforced => ("보강 완료", "Reinforced"),
        RepairOutcome::Unchanged => ("수리 변화 없음", "No repair progress"),
        RepairOutcome::Damaged => ("수리 중 손상", "Damaged during repair"),
        RepairOutcome::Destroyed => ("수리 중 파손", "Destroyed during repair"),
        RepairOutcome::Repaired => ("수리", "Repaired"),
    };
    Words::new(ko, en)
}

pub(super) const REPAIR: Job = Job {
    id: "furniture_repair",
    wave: gates::ITEMS_FURNITURE_TOOLS,
    name: ("이 도구로 수리", "Repair with this tool"),
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        world
            .furniture_repairs(at)
            .into_iter()
            .map(|(tool, item)| {
                let kind = world.instance(item).map(|it| world.item_id(it.kind));
                let text = format!(
                    "{}: {}",
                    name(world, &tool),
                    kind.map_or("?", |id| name(world, id))
                );
                Choice {
                    pick: format!("{tool}/{item}"),
                    label: Some(Words::new(text.clone(), text)),
                    ..Choice::default()
                }
            })
            .collect()
    },
    plan: |world, order| {
        let (moves, success, damage) = repair_of(world, order)?;
        let (success, damage) = (f32::from(success) / 100., f32::from(damage) / 100.);
        Ok(Plan {
            moves,
            note: Some(Words::new(
                format!("성공 {success:.1}%  손상 {damage:.1}%"),
                format!("Success {success:.1}%  damage {damage:.1}%"),
            )),
        })
    },
    ready: |world, work| repair_of(world, &work.order).map(drop),
    pace: |world, work| world.activity_pace("ACT_REPAIR_ITEM", work.order.worker),
    finish: |world, work| {
        let at = square(&work.order)?;
        let Some((tool, item)) = split(&work.order.pick) else {
            bail!("invalid repair choice");
        };
        let said = match world.furniture_repair(at, tool, item)? {
            Ok(result) => outcome_words(result.outcome),
            Err(words) => words,
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(super) const NOISE: Job = Job {
    id: "furniture_noise",
    wave: gates::ITEMS_FURNITURE_TOOLS,
    name: ("버튼 누르기", "Press the button"),
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if world.furniture_tools_for(at, "manualnoise").is_empty() {
            Vec::new()
        } else {
            vec![Choice::default()]
        }
    },
    plan: |_, _| {
        Ok(Plan {
            moves: NOISE_MOVES,
            note: None,
        })
    },
    finish: |world, work| {
        let at = square(&work.order)?;
        let Some(tool) = world.furniture_tools_for(at, "manualnoise").pop() else {
            return Ok(Finish {
                said: vec![gone()],
                next: None,
            });
        };
        let id = world.item_id(tool.item).to_owned();
        let cost = world
            .map()
            .catalog()
            .definition_for_item(tool.item)
            .map_or(0, |def| def.charges_per_use);
        let said = if tool.charges < cost {
            Words::new("충전량이 부족합니다.", "Not enough charges.")
        } else {
            world.pay_furniture(at, &id, cost)?;
            world.noise(at, NOISE_VOLUME, world.elapsed_moves);
            Words::new(
                "벽걸이 물고기가 노래합니다!",
                "The mounted fish starts to sing!",
            )
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(super) const CLOSED: Job = Job {
    id: "furniture_closed",
    wave: gates::ITEMS_FURNITURE_TOOLS,
    name: ("이 도구의 다른 동작", "Other use of this tool"),
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        CLOSED_ACTIONS
            .iter()
            .filter(|(action, ..)| !world.furniture_tools_for(at, action).is_empty())
            .map(|&(action, ko, en)| Choice {
                pick: action.to_owned(),
                label: Some(Words::new(ko, en)),
                ..Choice::default()
            })
            .collect()
    },
    plan: |_, _| {
        Err(Words::new(
            "아직 할 수 없는 동작입니다.",
            "This cannot be done yet.",
        ))
    },
    ..Job::PLAIN
};
