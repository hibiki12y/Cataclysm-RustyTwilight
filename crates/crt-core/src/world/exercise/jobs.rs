//! Practice with a `train_skill` tool, carried or built into furniture: BN
//! `train_skill_actor::use`, `train_skill_do_turn` and
//! `train_skill_finish`. The work engine stops it on danger and keeps it.
use anyhow::{ensure, Result};

use super::super::{gates, World, MOVES_PER_TURN};
use crate::{
    catalog::SkillPractice,
    work::{
        Answer, Ask, Choice, Finish, Flow, Job, Order, Pace, Plan, Target, Words, Work, Worker,
    },
};

const MINUTE: u32 = 60 * MOVES_PER_TURN;
const HOUR: u32 = 60 * MINUTE;
/// BN `fatigue_levels::dead_tired`.
const DEAD_TIRED: i32 = 383;
/// Digits of the question for the hours.
const DIGITS: usize = 3;

fn gone() -> Words {
    Words::new("훈련 도구가 사라졌습니다.", "The training tool is gone.")
}

/// BN's answer to "for how many hours". The menu shows one hour before it asks.
fn hours(order: &Order) -> Result<u32, Words> {
    match &order.answer {
        Answer::None => Ok(1),
        Answer::Text(text) => text
            .trim()
            .parse()
            .ok()
            .filter(|&n| (1..=999).contains(&n))
            .ok_or_else(|| {
                Words::new(
                    "시간을 숫자로 적어야 합니다.",
                    "Give the hours as a number.",
                )
            }),
        Answer::Amount(_) => Err(gone()),
    }
}

/// The question of each practice.
fn choice() -> Choice {
    Choice {
        ask: Ask::Text {
            limit: DIGITS,
            now: String::new(),
        },
        ..Choice::default()
    }
}

/// The rule of the tool that an order names, and the charges it has left.
fn tool(world: &World<'_>, order: &Order) -> Result<(SkillPractice, u32, u32), Words> {
    match order.target {
        Target::Item(id) => world.practice_item(id).ok_or_else(gone),
        Target::Square(at) => {
            if world.is_riding() {
                return Err(Words::new("탄 채로는 할 수 없습니다.", "Not while riding."));
            }
            world.practice_furniture(at).ok_or_else(gone)
        }
        _ => Err(gone()),
    }
}

/// The refusals of BN `train_skill_actor::use`.
fn may_start(world: &World<'_>, order: &Order) -> Result<SkillPractice, Words> {
    let (rule, charges, cost) = tool(world, order)?;
    if charges < cost {
        return Err(Words::new(
            "도구의 충전량이 부족합니다.",
            "This tool doesn't have enough charges.",
        ));
    }
    if world.training().is_none() {
        return Err(Words::new("훈련할 수 없습니다.", "You cannot train."));
    }
    let level = i32::from(world.skill(&rule.skill));
    let skill = &rule.skill;
    if level < rule.min_level {
        let need = rule.min_level;
        return Err(Words::new(
            format!("이 도구로 훈련하려면 {skill} {need}이(가) 필요합니다."),
            format!("Your skill isn't high enough yet (requires {need} {skill})."),
        ));
    }
    if level >= rule.max_level {
        let most = rule.max_level;
        return Err(Words::new(
            format!("이 도구로는 {skill}을(를) {most}보다 높일 수 없습니다."),
            format!("You can't train your {skill} beyond {most} using that."),
        ));
    }
    Ok(rule)
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let rule = may_start(world, order)?;
    let (ko, en) = (&rule.skill, &rule.skill);
    Ok(Plan {
        moves: hours(order)? * HOUR,
        note: Some(Words::new(format!("기술: {ko}"), format!("Skill: {en}"))),
    })
}

/// Each interval costs fatigue, stamina and a charge, and may teach.
fn turn(world: &mut World<'_>, work: &mut Work) -> Result<Flow> {
    let (rule, charges, cost) = match tool(world, &work.order) {
        Ok(found) => found,
        Err(words) => return Ok(Flow::Cancel(words)),
    };
    let interval = rule.interval_minutes.max(1) as u32 * MINUTE;
    if work.worked % interval == 0 {
        if let Some(needs) = world.needs.as_mut() {
            needs.fatigue = needs.fatigue.saturating_add(rule.fatigue).max(0);
        }
        if let Some(survivor) = world.survivor.as_mut() {
            let effort = rule.fatigue.max(0).unsigned_abs().saturating_mul(36);
            survivor.stamina = survivor.stamina.saturating_sub(effort);
        }
        if charges > 0 {
            world.spend_practice_charge(&work.order.target)?;
        } else if cost > 0 {
            return Ok(Flow::Cancel(Words::new(
                "도구의 전력이 다 떨어졌습니다.",
                "The tool runs out of power.",
            )));
        }
        if i32::from(world.skill(&rule.skill)) >= rule.max_level {
            return Ok(Flow::Cancel(Words::new(
                "이것으로는 더 이상 배울 수 없습니다.",
                "You can no longer learn anything from this.",
            )));
        }
        if (work.rolls.below(100) as i64 + 1) < i64::from(rule.xp_chance) {
            let cap = rule.max_level.clamp(0, 10) as u8;
            world.practice(&rule.skill, rule.xp.max(0) as u32, cap);
        }
    }
    if world.needs().is_some_and(|n| n.fatigue >= DEAD_TIRED) {
        return Ok(Flow::Cancel(Words::new(
            "계속하기에는 너무 지쳤다.",
            "You're too tired to continue.",
        )));
    }
    Ok(Flow::Go)
}

fn finish(_: &mut World<'_>, _: &mut Work) -> Result<Finish> {
    Ok(Finish {
        said: vec![Words::new(
            "조금 배운 것 같습니다.",
            "You feel like you've learned a little bit.",
        )],
        next: None,
    })
}

fn check(_: &World<'_>, work: &Work) -> Result<()> {
    let hours = hours(&work.order).ok();
    ensure!(
        work.notes.is_null()
            && work.order.answer != Answer::None
            && hours.and_then(|n| n.checked_mul(HOUR)) == Some(work.total),
        "impossible record of {}",
        work.job
    );
    Ok(())
}

/// With a carried tool, from the use menu.
pub(in crate::world) const TRAIN_ITEM: Job = Job {
    id: "item_train",
    wave: gates::SM_EXERCISE,
    name: ("훈련", "Practise"),
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Item(id)) if world.practice_item(id).is_some() => {
            vec![choice()]
        }
        _ => Vec::new(),
    },
    plan,
    ready: |world, work| tool(world, &work.order).map(drop),
    pace: |_, _| Pace::Fixed(100),
    turn,
    finish,
    check,
    ..Job::PLAIN
};

/// With a tool of furniture, from the nearby work.
pub(in crate::world) const TRAIN_FURNITURE: Job = Job {
    id: "furniture_train",
    wave: gates::SM_EXERCISE,
    name: ("훈련", "Practise"),
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) if world.practice_furniture(at).is_some() => {
            vec![choice()]
        }
        _ => Vec::new(),
    },
    plan,
    ready: |world, work| tool(world, &work.order).map(drop),
    pace: |_, _| Pace::Fixed(100),
    turn,
    finish,
    check,
    ..Job::PLAIN
};
