//! Games and meditation as jobs: BN `iuse::play_game`, `iuse::portable_game`,
//! `iuse::meditate`, `generic_game_do_turn`, `game_do_turn` and
//! `meditate_finish`. The work engine stops them on danger and keeps them.
use anyhow::{ensure, Result};

use super::super::{gates, World, MOVES_PER_TURN};
use crate::{
    character::{MoraleGain, MoraleSubject},
    work::{Answer, Choice, Finish, Flow, Job, Order, Pace, Plan, Target, Words, Work, Worker},
    Point,
};

/// Moves in one minute.
const MINUTE: u32 = 60 * MOVES_PER_TURN;
/// BN `MORALE_GAME`.
const GAME_MAX: i32 = 20;

/// The carried item with `action` that an order names.
pub(in crate::world) fn carried(world: &World<'_>, target: &Target, action: &str) -> Option<u64> {
    let &Target::Item(id) = target else {
        return None;
    };
    let item = world.instance(id)?;
    let has = world
        .uses_of(item.kind)
        .into_iter()
        .flatten()
        .any(|(_, a)| a.action == action);
    (item.position.is_none() && has).then_some(id)
}

/// One line without a question for a carried item with `action`.
fn item_choice(world: &World<'_>, worker: Worker, target: &Target, action: &str) -> Vec<Choice> {
    match worker {
        Worker::Survivor if carried(world, target, action).is_some() => vec![Choice::default()],
        _ => Vec::new(),
    }
}

fn gone() -> Words {
    Words::new("물건을 지니고 있지 않습니다.", "You no longer carry it.")
}

pub(in crate::world) fn item_name<'a>(world: &'a World<'_>, id: u64) -> &'a str {
    let kind = world.instance(id).map(|item| item.kind);
    kind.and_then(|kind| world.item_definition(kind))
        .map_or("?", |def| def.name.as_str())
}

fn not_mounted(world: &World<'_>) -> Result<(), Words> {
    if world.is_riding() {
        return Err(Words::new("탄 채로는 할 수 없습니다.", "Not while riding."));
    }
    Ok(())
}

fn minutes(count: u32) -> Plan {
    Plan {
        moves: count * MINUTE,
        note: None,
    }
}

/// Whether the move count ends a minute of work.
fn each_minute(work: &Work) -> bool {
    work.worked % MINUTE == 0
}

fn record(work: &Work, moves: u32) -> Result<()> {
    ensure!(
        work.notes.is_null() && work.order.answer == Answer::None && work.total == moves,
        "impossible record of {}",
        work.job
    );
    Ok(())
}

impl World<'_> {
    /// BN `charges_to_use` of a carried item.
    fn charges_to_use(&self, id: u64) -> u32 {
        let kind = self.instance(id).map(|item| item.kind);
        kind.and_then(|kind| self.item_definition(kind))
            .map_or(0, |def| def.charges_per_use)
    }

    fn game_morale(&mut self, bonus: i32) {
        // A game without morale has nothing to gain.
        let _ = self.add_morale(&MoraleGain {
            kind: "morale_game",
            subject: MoraleSubject::None,
            bonus,
            max: GAME_MAX,
            lasts: 3 * 3600,
            fades: 30 * 60,
            capped: true,
        });
    }

    /// Whether a fake `PLAY_GAME` tool of furniture stands on `at`.
    fn game_furniture(&self, at: Point) -> bool {
        !self.furniture_tools_for(at, "PLAY_GAME").is_empty()
    }
}

fn play_ready(world: &World<'_>, target: &Target) -> Result<(), Words> {
    match *target {
        Target::Square(at) => {
            not_mounted(world)?;
            if !world.game_furniture(at) {
                return Err(Words::new("놀이 기구가 없습니다.", "The game is gone."));
            }
        }
        _ => {
            carried(world, target, "PLAY_GAME").ok_or_else(gone)?;
        }
    }
    Ok(())
}

pub(in crate::world) const PLAY_GAME: Job = Job {
    id: "play_game",
    wave: gates::SM_RECREATION,
    name: ("게임하기", "Play a game"),
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) if world.game_furniture(at) => {
            vec![Choice::default()]
        }
        _ => item_choice(world, worker, target, "PLAY_GAME"),
    },
    plan: |world, order| {
        play_ready(world, &order.target)?;
        Ok(minutes(30))
    },
    ready: |world, work| play_ready(world, &work.order.target),
    pace: |_, _| Pace::Fixed(100),
    turn: |world, work| {
        if each_minute(work) {
            world.game_morale(2);
        }
        Ok(Flow::Go)
    },
    finish: |_, _| {
        Ok(Finish {
            said: vec![Words::new("게임을 마쳤습니다.", "You finish playing.")],
            next: None,
        })
    },
    check: |_, work| record(work, 30 * MINUTE),
    ..Job::PLAIN
};

/// The conditions of `iuse::portable_game`, and the carried device.
fn handheld(world: &World<'_>, order: &Order, needed: u32) -> Result<u64, Words> {
    let id = carried(world, &order.target, "PORTABLE_GAME").ok_or_else(gone)?;
    not_mounted(world)?;
    if world.underwater() {
        return Err(Words::new(
            "수중에서는 할 수 없습니다.",
            "You can't do that while underwater.",
        ));
    }
    if world.has_mutation("ILLITERATE") {
        return Err(Words::new("당신은 문맹입니다!", "You're illiterate!"));
    }
    let cost = world.charges_to_use(id);
    if cost > 0 && world.power(id).map_or(0, |(_, level)| level) < cost * needed {
        return Err(Words::new(
            "충전량이 부족해서 작동시킬 수 없습니다.",
            "You don't have enough charges to play.",
        ));
    }
    Ok(id)
}

pub(in crate::world) const PORTABLE_GAME: Job = Job {
    id: "portable_game",
    wave: gates::SM_RECREATION,
    name: ("휴대용 게임", "Play on the device"),
    choices: |world, worker, target| {
        if carried(world, target, "PORTABLE_GAME").is_none() || worker != Worker::Survivor {
            return Vec::new();
        }
        if world.in_wave(gates::SM_PORTABLE_MINIGAMES) {
            return super::minigames::ALL
                .into_iter()
                .map(|game| {
                    let (ko, en) = game.label();
                    Choice {
                        pick: game.pick().to_owned(),
                        label: Some(Words::new(ko, en)),
                        ..Choice::default()
                    }
                })
                .collect();
        }
        item_choice(world, worker, target, "PORTABLE_GAME")
    },
    plan: |world, order| {
        handheld(world, order, 15)?;
        if world.in_wave(gates::SM_PORTABLE_MINIGAMES) {
            if super::minigames::PortableGame::from_saved_pick(&order.pick).is_none() {
                return Err(Words::new(
                    "알 수 없는 게임입니다.",
                    "Unknown game selection.",
                ));
            }
        } else if !order.pick.is_empty() {
            return Err(Words::new(
                "알 수 없는 게임입니다.",
                "Unknown game selection.",
            ));
        }
        Ok(minutes(15))
    },
    start: |world, work| {
        // BN's "Play anything for a while" gives its morale at once;
        // Wave 17 minigames score on finish via `play_videogame`.
        if !world.in_wave(gates::SM_PORTABLE_MINIGAMES) || work.order.pick.is_empty() {
            world.game_morale(30);
        }
        Ok(())
    },
    ready: |world, work| handheld(world, &work.order, 0).map(drop),
    pace: |_, _| Pace::Fixed(100),
    turn: |world, work| {
        let Some(id) = carried(world, &work.order.target, "PORTABLE_GAME") else {
            return Ok(Flow::Cancel(gone()));
        };
        let cost = world.charges_to_use(id);
        if each_minute(work) && cost > 0 {
            let paid = match world.power(id) {
                Some((holder, level)) if level >= cost => world.drain(holder, cost),
                _ => false,
            };
            if !paid {
                let name = item_name(world, id);
                return Ok(Flow::Cancel(Words::new(
                    format!("{name}의 전지가 다 떨어졌습니다."),
                    format!("The {name} runs out of batteries."),
                )));
            }
        }
        Ok(Flow::Go)
    },
    finish: |world, work| {
        let mut said = vec![Words::new("게임을 마쳤습니다.", "You finish playing.")];
        if world.in_wave(gates::SM_PORTABLE_MINIGAMES) {
            let selected = super::minigames::PortableGame::from_saved_pick(&work.order.pick)
                .unwrap_or(super::minigames::PortableGame::Any);
            if selected != super::minigames::PortableGame::Any {
                let seed = world
                    .elapsed_moves
                    .wrapping_add(work.rolls.0)
                    .wrapping_add(match work.order.target {
                        Target::Item(id) => id,
                        _ => 0,
                    });
                let outcome = super::minigames::play(selected, seed);
                if outcome.morale != 0 {
                    world.game_morale(outcome.morale);
                }
                if let Some(msg) = outcome.message {
                    said.insert(0, msg);
                }
            }
        }
        Ok(Finish { said, next: None })
    },
    check: |world, work| {
        ensure!(
            work.notes.is_null() && work.order.answer == Answer::None && work.total == 15 * MINUTE,
            "impossible record of {}",
            work.job
        );
        if world.in_wave(gates::SM_PORTABLE_MINIGAMES) {
            ensure!(
                super::minigames::PortableGame::from_saved_pick(&work.order.pick).is_some(),
                "invalid portable game selection"
            );
        } else {
            ensure!(work.order.pick.is_empty(), "unexpected portable game pick");
        }
        Ok(())
    },
    ..Job::PLAIN
};

/// Only a spiritual survivor meditates. The others feel nothing.
fn may_meditate(world: &World<'_>, order: &Order) -> Result<(), Words> {
    let id = carried(world, &order.target, "MEDITATE").ok_or_else(gone)?;
    not_mounted(world)?;
    if !world.has_mutation("SPIRITUAL") {
        let name = item_name(world, id);
        return Err(Words::new(
            format!("{name}은(는) 누군가에게 소중했던 것 같습니다."),
            format!("This {name} probably meant a lot to someone at one time."),
        ));
    }
    Ok(())
}

pub(in crate::world) const MEDITATE: Job = Job {
    id: "meditate",
    wave: gates::SM_RECREATION,
    name: ("명상", "Meditate"),
    choices: |world, worker, target| item_choice(world, worker, target, "MEDITATE"),
    plan: |world, order| {
        may_meditate(world, order)?;
        Ok(minutes(20))
    },
    ready: |world, work| may_meditate(world, &work.order),
    pace: |world, work| world.activity_pace("ACT_MEDITATE", work.order.worker),
    finish: |world, _| {
        let _ = world.add_morale(&MoraleGain {
            kind: "morale_feeling_good",
            subject: MoraleSubject::None,
            bonus: 5,
            max: 10,
            lasts: 3600,
            fades: 1800,
            capped: false,
        });
        Ok(Finish {
            said: vec![Words::new(
                "잠시 멈추고 명상에 빠집니다.",
                "You pause to engage in spiritual contemplation.",
            )],
            next: None,
        })
    },
    check: |_, work| record(work, 20 * MINUTE),
    ..Job::PLAIN
};
