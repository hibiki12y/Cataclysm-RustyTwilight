//! Jobs that use the tool of a piece of furniture: `use_furn_fake_item` of BN.
//! This package opens the repairs and `manualnoise`. The package of another
//! action adds one [`Job`] with `World::furniture_tools_for`,
//! `furniture_charges` and `pay_furniture`, one row in the table, and takes
//! its line out of [`CLOSED_ACTIONS`].
use super::super::super::World;
use crate::{
    catalog::ManualNoise,
    crafting::RepairOutcome,
    gates,
    work::{Answer, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
    Point,
};
use anyhow::{bail, ensure, Context, Result};

/// Actions of furniture tools that no rule does yet, with the name of each in
/// both languages. The menu shows them with the reason.
const CLOSED_ACTIONS: &[(&str, &str, &str)] = &[
    ("PLAY_GAME", "게임", "Play"),
    ("ARTIFACT_ANALYZER", "유물 분석", "Analyze an artifact"),
    ("dna_editor", "유전자 편집", "Edit DNA"),
    ("GUN_REPAIR", "총기 수리", "Repair a gun"),
    ("sew_advanced", "의복 개조", "Modify clothing"),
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

/// BN refuses to examine any furniture from a mount.
pub(super) fn on_foot(world: &World<'_>) -> Result<(), Words> {
    if world.is_riding() {
        return Err(Words::new("탄 채로는 할 수 없습니다.", "Not while riding."));
    }
    Ok(())
}

fn low_charges() -> Words {
    Words::new("충전량이 부족합니다.", "Not enough charges.")
}

/// The actor of the noise tool there, its charges and their cost, if it can
/// sing now. `manualnoise_actor::use` looks at them before any move passes.
fn noise_of(world: &World<'_>, at: Point) -> Result<(String, u32, ManualNoise), Words> {
    on_foot(world)?;
    let Some(tool) = world.furniture_tools_for(at, "manualnoise").pop() else {
        return Err(gone());
    };
    let id = world.item_id(tool.item).to_owned();
    let Some(def) = world.pseudo_tool(&id) else {
        return Err(gone());
    };
    if tool.charges < def.charges_per_use {
        return Err(low_charges());
    }
    let actor = def.manual_noise.unwrap_or_default();
    Ok((id, def.charges_per_use, actor))
}

/// Whether furniture has this tool and a repair with it takes these moves.
fn repairs_in(world: &World<'_>, tool: &str, moves: u32) -> bool {
    let recipes = world.map().catalog().recipe_catalog();
    world.pseudo_tool(tool).is_some() && recipes.is_ok_and(|r| r.repair_takes(tool, moves))
}

/// What every saved job of this file has in common.
fn saved(work: &Work, moves: bool) -> Result<()> {
    ensure!(
        work.notes.is_null()
            && work.order.answer == Answer::None
            && matches!(work.order.target, Target::Square(_))
            && moves,
        "impossible record of {}",
        work.job
    );
    Ok(())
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
    check: |world, work| {
        let (tool, item) = split(&work.order.pick).context("invalid repair choice")?;
        ensure!(
            (1..=world.items.last_id).contains(&item),
            "repair of an unknown item"
        );
        saved(work, repairs_in(world, tool, work.total))
    },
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
    plan: |world, order| {
        let at = square(order).map_err(|_| gone())?;
        let (_, _, actor) = noise_of(world, at)?;
        Ok(Plan {
            moves: actor.moves,
            note: None,
        })
    },
    ready: |world, work| {
        let at = square(&work.order).map_err(|_| gone())?;
        noise_of(world, at).map(drop)
    },
    check: |world, work| {
        ensure!(work.order.pick.is_empty(), "unexpected noise choice");
        let mut actors = world.pseudo_tools().filter_map(|def| def.manual_noise);
        saved(work, actors.any(|actor| actor.moves == work.total))
    },
    finish: |world, work| {
        let at = square(&work.order)?;
        let said = match noise_of(world, at) {
            Err(words) => words,
            Ok((id, cost, actor)) => {
                world.pay_furniture(at, &id, cost)?;
                if actor.volume > 0 {
                    world.noise(at, actor.volume, world.elapsed_moves);
                }
                Words::new(
                    "벽걸이 물고기가 노래합니다!",
                    "The mounted fish starts to sing!",
                )
            }
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(super) const TRAIN: Job = Job {
    id: "furniture_train",
    wave: gates::SM_EXERCISE,
    name: ("훈련", "Practise"),
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if world.furniture_tools_for(at, "train_skill").is_empty() {
            Vec::new()
        } else {
            vec![Choice::default()]
        }
    },
    plan: |world, order| {
        let at = square(order).map_err(|_| gone())?;
        let (_, _, rule) = world
            .furniture_train_tool(at)
            .map_err(|e| Words::new(e.to_string(), e.to_string()))?;
        let plan = world
            .exercise_plan(&rule, 1)
            .map_err(|e| Words::new(e.to_string(), e.to_string()))?;
        Ok(Plan {
            moves: u32::try_from(plan.total_moves).unwrap_or(u32::MAX),
            note: Some(Words::new(
                format!("기술: {}", plan.skill),
                format!("Skill: {}", plan.skill),
            )),
        })
    },
    ready: |world, work| {
        let at = square(&work.order).map_err(|_| gone())?;
        let (_, _, rule) = world
            .furniture_train_tool(at)
            .map_err(|e| Words::new(e.to_string(), e.to_string()))?;
        world
            .exercise_plan(&rule, 1)
            .map(drop)
            .map_err(|e| Words::new(e.to_string(), e.to_string()))
    },
    check: |world, work| {
        ensure!(work.order.pick.is_empty(), "unexpected train choice");
        saved(work, work.total > 0 && world.in_wave(gates::SM_EXERCISE))
    },
    finish: |world, work| {
        let at = square(&work.order)?;
        let report = world.finish_furniture_exercise(at, 1)?;
        let said = Words::new(
            format!(
                "{} 훈련 ({} -> {})",
                report.skill, report.start_level, report.end_level
            ),
            format!(
                "Practised {} ({} -> {})",
                report.skill, report.start_level, report.end_level
            ),
        );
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
            // The genome workstation has its own job.
            .filter(|(action, ..)| *action != "dna_editor" || !world.in_wave(gates::W_MACHINES))
            .filter(|(action, ..)| !world.furniture_tools_for(at, action).is_empty())
            .map(|&(action, ko, en)| Choice {
                pick: action.to_owned(),
                label: Some(Words::new(ko, en)),
                ..Choice::default()
            })
            .collect()
    },
    plan: |world, _| {
        on_foot(world)?;
        Err(Words::new(
            "아직 할 수 없는 동작입니다.",
            "This cannot be done yet.",
        ))
    },
    check: |_, _| bail!("a refused job cannot be in progress"),
    ..Job::PLAIN
};
