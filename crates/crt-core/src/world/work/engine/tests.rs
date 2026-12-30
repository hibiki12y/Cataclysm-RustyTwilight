//! The engine with sample jobs. The tables are empty until the packages of
//! the jobs add their rows, so each test registers its own entries for its
//! thread.

use std::cell::Cell as Registry;

use anyhow::bail;
use serde_json::{json, Value};

use super::super::*;
use crate::{
    community::CommunityCatalog, Action, Calendar, Catalog, Cell, FieldKind, Map, Wave,
    WorldSnapshot,
};

const HOME: Point = Point { x: 1, y: 1 };
const HEAP: Point = Point { x: 2, y: 1 };

thread_local! {
    static SAMPLES: Registry<&'static [&'static Job]> = const { Registry::new(&[]) };
}

/// The rows that the test of this thread added.
pub(in crate::world::work) fn samples() -> &'static [&'static Job] {
    SAMPLES.with(Registry::get)
}

/// Rubble with a shovel, as a package of the port would write it.
const RUBBLE: Job = Job {
    id: "sample_rubble",
    wave: gates::F_SITE_WORK,
    name: ("잔해 치우기", "Clear rubble"),
    tools: &[Tool::Quality("DIG", 2)],
    choices: |world, _, target| {
        let Target::Square(at) = *target else {
            return Vec::new();
        };
        let furniture = world.map.at(at).and_then(|cell| cell.furniture);
        furniture
            .is_some_and(|f| f.site.examine.as_deref() == Some("rubble"))
            .then(Choice::default)
            .into_iter()
            .collect()
    },
    plan: |_, _| {
        Ok(Plan {
            moves: 250,
            note: None,
        })
    },
    pace: |world, work| world.activity_pace("ACT_CLEAR_RUBBLE", work.order.worker),
    turn: |_, work| {
        let roll = work.rolls.below(1000);
        let mut rolls = work.notes.as_array().cloned().unwrap_or_default();
        rolls.push(roll.into());
        work.notes = rolls.into();
        Ok(Flow::Go)
    },
    finish: |world, work| {
        let Target::Square(at) = work.order.target else {
            bail!("rubble lies on a square");
        };
        let mut cell = world.work_square(at)?;
        cell.furniture = None;
        world.edit_site(at, cell);
        Ok(Finish {
            said: vec![Words::new("잔해를 치웠습니다.", "You clear up the rubble.")],
            next: None,
        })
    },
    check: |_, work| {
        let turns = work.notes.as_array().map_or(0, Vec::len);
        ensure!(turns <= (work.worked / 100) as usize, "invalid rubble work");
        Ok(())
    },
    ..Job::PLAIN
};

const PICKS: [&str; 11] = [
    "",
    "short",
    "far",
    "stop",
    "stop_end",
    "done",
    "again",
    "forever",
    "fail_turn",
    "fail_finish",
    "instant",
];

/// One job whose choice says how it behaves.
const PROBE: Job = Job {
    id: "sample_probe",
    wave: gates::F_SITE_WORK,
    name: ("시험", "Probe"),
    choices: |_, _, target| {
        if *target != Target::Here {
            return Vec::new();
        }
        let mut choices: Vec<Choice> = PICKS
            .iter()
            .map(|&pick| Choice {
                pick: pick.into(),
                ..Choice::default()
            })
            .collect();
        choices.push(Choice {
            pick: "ask".into(),
            label: None,
            ask: Ask::Amount { most: 5 },
        });
        choices
    },
    plan: |_, order| {
        Ok(Plan {
            moves: match order.pick.as_str() {
                "short" => 100,
                "instant" => 0,
                _ => 250,
            },
            note: None,
        })
    },
    turn: |world, work| {
        let turns = work.notes.as_u64().unwrap_or(0) + 1;
        work.notes = turns.into();
        Ok(match work.order.pick.as_str() {
            "far" if turns == 1 => {
                world.spawn_monster(Point { x: 12, y: 1 }, "mon_zombie")?;
                Flow::Go
            }
            "stop" if turns == 1 => Flow::Stop(Words::new("멈춤", "It stops.")),
            "stop_end" if turns == 2 => Flow::Stop(Words::new("멈춤", "It stops.")),
            "done" => Flow::Done,
            "fail_turn" => bail!("the turn fails"),
            _ => Flow::Go,
        })
    },
    finish: |_, work| {
        let next = match work.order.pick.as_str() {
            "again" if work.notes.as_u64() == Some(2) => {
                work.notes = 7.into();
                Some(50)
            }
            "forever" => Some(0),
            "fail_finish" => bail!("the finish fails"),
            "instant" => {
                let roll = [(); 4].map(|()| work.rolls.below(1_000_000).to_string());
                let roll = roll.join(" ");
                return Ok(Finish {
                    said: vec![Words::new(roll.clone(), roll)],
                    next: None,
                });
            }
            _ => None,
        };
        Ok(Finish {
            said: Vec::new(),
            next,
        })
    },
    check: |_, work| {
        ensure!(work.notes.as_u64().unwrap_or(0) < 10, "invalid probe");
        Ok(())
    },
    ..Job::PLAIN
};

const RESTART: Job = Job {
    id: "sample_restart",
    interruption: Interruption::Restart,
    ..PROBE
};

const IGNORE: Job = Job {
    id: "sample_ignore",
    interruption: Interruption::Ignore,
    ..PROBE
};

/// A job that any hammer of this quality can do.
const HAMMER: Job = Job {
    id: "sample_hammer",
    tools: &[Tool::Quality("HAMMER", 3)],
    ..PROBE
};

/// A 16 by 3 field with rubble east of the survivor.
fn field(wave: Option<Wave>) -> World<'static> {
    field_of(crate::catalog::checkout::data(), wave)
}

fn field_of(data: &'static Catalog, wave: Option<Wave>) -> World<'static> {
    SAMPLES.with(|rows| rows.set(&[&RUBBLE, &PROBE, &RESTART, &IGNORE, &HAMMER]));
    let cell = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut cells = vec![cell; 48];
    cells[18].furniture = data.furniture("f_rubble");
    let mut world = World::new(Map::from_cells(data, 16, 3, cells), HOME).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 2).unwrap();
    world
}

fn yard() -> World<'static> {
    field(Some(Wave::CURRENT))
}

/// Items cannot lie under the survivor here, so tools go one square west.
const WEST: Point = Point { x: 0, y: 1 };

/// The yard with a shovel on the ground in reach.
fn dug() -> World<'static> {
    let mut world = yard();
    world.place_item_by_id(WEST, "shovel", 1).unwrap();
    world
}

fn save(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved)?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

fn probe(pick: &str) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Here,
        pick: pick.into(),
        tool: None,
        answer: Answer::None,
    }
}

fn start(world: &mut World<'static>, job: &str, pick: &str, budget: u32) -> WorkReport {
    world.start_work(job, probe(pick), budget).unwrap()
}

fn lines(world: &World<'_>) -> Vec<Offer> {
    let mut offers = world.nearby_offers();
    offers.retain(|offer| offer.job.id == RUBBLE.id);
    offers
}

fn left(world: &World<'_>) -> Option<u32> {
    world.current_work().map(Work::remaining)
}

fn standing(world: &World<'_>) -> bool {
    world.map.at(HEAP).unwrap().furniture.is_some()
}

/// Why: acceptance line 1, one row of a table is enough to offer and start a
/// job. How: the rubble job lists one line with the shovel in reach, its
/// order runs to the end, and without a shovel the line says why in both
/// languages. 250 moves at BN's pace 106 (STR 8, DIG 3) take 236.
#[test]
fn a_registered_job_is_offered_and_starts() {
    let mut bare = yard();
    let offers = lines(&bare);
    assert_eq!(offers.len(), 1);
    let refused = offers[0].plan.clone().unwrap_err();
    assert_eq!(refused.en, "There is no tool for this in reach.");
    assert_eq!(refused.ko, "필요한 도구가 손 닿는 곳에 없습니다.");
    let before = save(&bare);
    let error = bare
        .start_work(RUBBLE.id, offers[0].order.clone(), 1000)
        .unwrap_err();
    assert_eq!(error.downcast_ref::<Words>(), Some(&refused));
    assert_eq!(save(&bare), before);

    let mut world = dug();
    let offers = lines(&world);
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].order.target, Target::Square(HEAP));
    assert!(offers[0].order.tool.is_some());
    let order = offers[0].order.clone();
    let work = Work::new(
        &world,
        &RUBBLE,
        order.clone(),
        offers[0].plan.as_ref().unwrap(),
    );
    assert_eq!(world.work_time(&work), Some(236));
    let report = world.start_work(RUBBLE.id, order, 1000).unwrap();
    assert_eq!((report.moves, report.end), (236, WorkEnd::Finished));
    assert_eq!(report.said[0].en, "You clear up the rubble.");
    assert!(!standing(&world) && world.current_work().is_none());
    assert!(save(&world).get("features").is_none());
}

/// Why: two orders with other tools are two lines of the same work, and a
/// menu that opens again must not restart it. How: the carried shovel wins
/// over the one on the ground. Work that was started with the ground shovel
/// keeps it, and after a cancel the carried one is offered again.
#[test]
fn the_menu_keeps_the_tool_of_paused_work() {
    let mut world = dug();
    let ground = lines(&world)[0].order.tool.unwrap();
    let shovel = world.map.catalog().item_kind("shovel").unwrap();
    let carried = world.give_starting_item(shovel).unwrap();
    let offers = lines(&world);
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].order.tool, Some(carried));
    let order = Order {
        tool: Some(ground),
        ..offers[0].order.clone()
    };
    world.start_work(RUBBLE.id, order, 50).unwrap();
    assert_eq!(lines(&world)[0].order.tool, Some(ground));
    world.cancel_work().unwrap();
    assert_eq!(lines(&world)[0].order.tool, Some(carried));
}

/// Why: acceptance line 2. How: the rubble takes 236 moves in one command.
/// The same work cut at several moments, with a save and a fresh load at the
/// cut, ends in the same save with the same dice of both turns.
#[test]
fn split_and_reloaded_work_ends_like_one_run() {
    let order = lines(&dug())[0].order.clone();
    let mut whole = dug();
    let mut dice = dug();
    dice.start_work(RUBBLE.id, order.clone(), 235).unwrap();
    assert_eq!(
        dice.current_work().unwrap().notes.as_array().unwrap().len(),
        2
    );
    whole.start_work(RUBBLE.id, order.clone(), 1000).unwrap();
    for cut in [1, 30, 95, 99, 100, 101, 235] {
        let mut first = dug();
        let report = first.start_work(RUBBLE.id, order.clone(), cut).unwrap();
        assert_eq!((report.moves, report.end), (cut, WorkEnd::Spent));
        let kept = first.current_work().unwrap().notes.clone();
        let mut copy = load(dug(), save(&first)).unwrap();
        assert_eq!(save(&copy), save(&first), "{cut}");
        assert_eq!(copy.current_work().unwrap().notes, kept);
        let report = copy.continue_work(1000).unwrap();
        assert_eq!((report.moves, report.end), (236 - cut, WorkEnd::Finished));
        assert_eq!(save(&copy), save(&whole), "{cut}");
    }
}

/// Why: a pace is asked once for each 100 moves of work, so a pause must not
/// ask again in the middle. How: the speed falls to 80 after 50 moves. The
/// first 100 keep rate 106 (95 moves in all), the other 150 take 85 and 176
/// moves.
#[test]
fn a_new_speed_counts_from_the_next_hundred_of_work() {
    let mut world = dug();
    let order = lines(&world)[0].order.clone();
    world.start_work(RUBBLE.id, order, 50).unwrap();
    world.base_speed = Some(80);
    assert_eq!(world.speed(), 80);
    let report = world.continue_work(1000).unwrap();
    assert_eq!((report.moves, report.end), (45 + 176, WorkEnd::Finished));
}

/// Why: acceptance line 3, a wound stops the work and keeps the rest. How: a
/// fire at the feet burns after 100 moves of a 250 move job. The rest
/// survives a reload.
#[test]
fn a_wound_stops_the_work_and_keeps_the_time() {
    let mut world = yard();
    world.add_field(HOME, FieldKind::Fire, 1).unwrap();
    let report = start(&mut world, PROBE.id, "", 1000);
    assert_eq!((report.moves, report.end), (100, WorkEnd::Disturbed));
    assert!(world.damage_taken() > 0);
    assert_eq!(left(&world), Some(150));
    let copy = load(yard(), save(&world)).unwrap();
    assert_eq!(left(&copy), Some(150));
}

/// Why: acceptance line 3, an enemy that appears stops the work. How: the
/// first turn puts a zombie ten squares away. The next command goes on with
/// it in view. With one four squares away each command does one step, and
/// work that ends in a step is finished.
#[test]
fn an_enemy_stops_the_work() {
    let mut world = yard();
    let report = start(&mut world, PROBE.id, "far", 1000);
    assert_eq!((report.moves, report.end), (100, WorkEnd::Disturbed));
    assert_eq!(left(&world), Some(150));
    let report = world.continue_work(1000).unwrap();
    assert_eq!((report.moves, report.end), (150, WorkEnd::Finished));

    let mut near = yard();
    near.spawn_monster(Point { x: 5, y: 1 }, "mon_zombie")
        .unwrap();
    assert_eq!(start(&mut near, PROBE.id, "", 1000).end, WorkEnd::Disturbed);
    assert_eq!(left(&near), Some(150));
    assert_eq!(near.continue_work(1000).unwrap().end, WorkEnd::Disturbed);
    assert_eq!(left(&near), Some(50));
    assert_eq!(near.continue_work(1000).unwrap().end, WorkEnd::Finished);
}

/// What: crafting, building and reading stop when an enemy comes into sight at
/// any distance. Why: BN `game::mon_info` cancels an activity when more enemies
/// are seen, and this work has its own clock and not the engine's. How: at noon
/// in the open, a zombie on the way to the survivor comes out from behind a
/// wall more than ten squares away. By the rules of 0.209.0 nobody stops for it before it
/// is within five squares.
#[test]
fn an_enemy_far_away_stops_work_on_the_plain_clock() {
    let data = crate::catalog::checkout::data();
    let distance = |wave| {
        let cell = |i: usize| Cell {
            terrain: data
                .terrain(if i / 24 == 3 && i % 24 < 13 {
                    "t_wall"
                } else {
                    "t_dirt"
                })
                .unwrap(),
            furniture: None,
        };
        let cells = (0..24 * 7).map(cell).collect();
        let mut world = World::new(Map::from_cells(data, 24, 7, cells), HOME).unwrap();
        world.enable_wave(wave).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        world.enable_settlement(noon).unwrap();
        world.enable_senses(noon).unwrap();
        let hidden = Point { x: 12, y: 5 };
        world.spawn_monster(hidden, "mon_zombie").unwrap();
        world.zombies[0].last_seen = Some((Point { x: 18, y: 1 }, u64::MAX));
        assert!(!world.can_see(hidden));
        // The same walk, a second at a time, tells where it is first seen.
        let mut slow = world.clone();
        while !slow.can_see(slow.zombies[0].position) {
            slow.advance_guided_activity(100, |_| true).unwrap();
        }
        let calm = world.advance_guided_activity(100_000, |_| true).unwrap();
        let zombie = world.zombies[0].position;
        assert!(!calm && world.can_see(zombie), "{zombie:?}");
        assert_eq!(world.damage_taken, 0);
        let far = |p: Point| p.x.abs_diff(HOME.x).max(p.y.abs_diff(HOME.y));
        [far(zombie), far(slow.zombies[0].position)]
    };
    let [stop, _] = distance(Wave::of_release("0.209.0").unwrap());
    assert_eq!(stop, 5);
    let [stop, seen] = distance(Wave::CURRENT);
    assert!(stop == seen && seen > 10, "stops at {stop}, seen at {seen}");
}

/// Why: finished work counts even if the same step hurt, and a dead survivor
/// has no work. How: a 100 move job in the fire finishes, and with 1 HP the
/// record is gone.
#[test]
fn work_that_ends_with_the_wound_is_done_and_death_drops_it() {
    let mut world = yard();
    world.add_field(HOME, FieldKind::Fire, 1).unwrap();
    assert_eq!(
        start(&mut world, PROBE.id, "short", 1000).end,
        WorkEnd::Finished
    );
    let mut dying = yard();
    dying.add_field(HOME, FieldKind::Fire, 1).unwrap();
    dying.hp = 1;
    assert_eq!(
        start(&mut dying, PROBE.id, "", 1000).end,
        WorkEnd::Disturbed
    );
    assert!(dying.current_work().is_none() && dying.hp() == 0);
}

/// Why: acceptance line 3, `no_resume` work loses its progress once the
/// survivor does something else, and work that cannot be interrupted goes on.
/// BN asks before it stops (game.cpp `cancel_activity_or_ignore_query`), and
/// its answer NO loses nothing. How: the same fire, a continued command, and a
/// wait after a pause, for the three kinds.
#[test]
fn restart_work_is_lost_and_ignoring_work_goes_on() {
    let mut world = yard();
    world.add_field(HOME, FieldKind::Fire, 1).unwrap();
    assert_eq!(
        start(&mut world, RESTART.id, "", 1000).end,
        WorkEnd::Disturbed
    );
    assert_eq!(left(&world), Some(150));
    let mut answered_no = load(yard(), save(&world)).unwrap();
    assert!(answered_no.continue_work(1000).unwrap().moves > 0);
    world.apply(Action::Wait);
    assert!(world.current_work().is_none());

    let mut near = yard();
    near.spawn_monster(Point { x: 5, y: 1 }, "mon_zombie")
        .unwrap();
    assert_eq!(
        start(&mut near, RESTART.id, "", 1000).end,
        WorkEnd::Disturbed
    );
    assert_eq!(near.continue_work(1000).unwrap().end, WorkEnd::Disturbed);
    assert_eq!(near.continue_work(1000).unwrap().end, WorkEnd::Finished);

    let mut paused = yard();
    start(&mut paused, RESTART.id, "", 30);
    assert_eq!(paused.continue_work(30).unwrap().end, WorkEnd::Spent);
    assert_eq!(left(&paused), Some(190));
    paused.apply(Action::Wait);
    assert!(paused.current_work().is_none());
    let mut kept = yard();
    start(&mut kept, PROBE.id, "", 30);
    kept.apply(Action::Wait);
    assert_eq!(left(&kept), Some(220));

    let mut burning = yard();
    burning.add_field(HOME, FieldKind::Fire, 1).unwrap();
    let hp = burning.hp();
    let report = start(&mut burning, IGNORE.id, "", 1000);
    assert_eq!((report.moves, report.end), (250, WorkEnd::Finished));
    assert_eq!(burning.damage_taken(), hp - burning.hp());
}

/// Why: BN keeps a paused activity in its backlog while another one is done
/// (`Character::assign_activity`, `resume_backlog_activity`), and drops it
/// only when the second one is cancelled. How: paused work, then a job
/// without duration, a timed one and a queued one that all finish: the pause
/// survives each and a reload. A second job that is interrupted takes its
/// place, and lost `no_resume` work does not come back.
#[test]
fn finished_work_leaves_the_paused_work() {
    let mut world = yard();
    start(&mut world, PROBE.id, "", 30);
    let paused = world.current_work().unwrap().clone();
    for pick in ["instant", "short"] {
        assert_eq!(
            start(&mut world, PROBE.id, pick, 1000).end,
            WorkEnd::Finished
        );
        assert_eq!(left(&world), Some(220), "{pick}");
    }
    let plan = Plan {
        moves: 100,
        note: None,
    };
    let queued = Work::new(&world, &PROBE, probe("short"), &plan);
    assert_eq!(
        world.resume_work(queued, 1000).unwrap().end,
        WorkEnd::Finished
    );
    assert_eq!(world.current_work(), Some(&paused));
    let mut copy = load(yard(), save(&world)).unwrap();
    assert_eq!(copy.continue_work(1000).unwrap().end, WorkEnd::Finished);
    assert!(copy.current_work().is_none());

    let mut world = yard();
    start(&mut world, PROBE.id, "", 100);
    world.add_field(HOME, FieldKind::Fire, 1).unwrap();
    assert_eq!(
        start(&mut world, PROBE.id, "done", 1000).end,
        WorkEnd::Finished
    );
    assert_eq!(left(&world), Some(150));
    assert_eq!(
        start(&mut world, PROBE.id, "again", 1000).end,
        WorkEnd::Disturbed
    );
    assert_eq!(world.current_work().unwrap().order.pick, "again");

    let mut lost = yard();
    start(&mut lost, RESTART.id, "", 30);
    start(&mut lost, PROBE.id, "instant", 100);
    assert!(lost.current_work().is_none());
}

/// Why: work can be paused before its question was answered, as after an
/// import from BN, and the answer of the next order must be checked like the
/// first one, or the save cannot be loaded. How: wrong answers are refused and
/// change nothing, a right one is stored and loads.
#[test]
fn an_answer_given_on_resumption_is_checked() {
    let answered = |pick: &str, answer| Order {
        answer,
        ..probe(pick)
    };
    let mut world = yard();
    start(&mut world, PROBE.id, "", 30);
    let before = save(&world);
    for answer in [
        Answer::Amount(0),
        Answer::Amount(3),
        Answer::Text("x".repeat(4096)),
    ] {
        let result = world.start_work(PROBE.id, answered("", answer), 30);
        assert!(result.is_err());
        assert_eq!(save(&world), before);
    }

    let mut world = yard();
    let work = Work::imported(&world, &PROBE, probe("ask"), 250, 250).unwrap();
    world.resume_work(work, 30).unwrap();
    let before = save(&world);
    for amount in [0, 6] {
        let order = answered("ask", Answer::Amount(amount));
        assert!(world.start_work(PROBE.id, order, 30).is_err(), "{amount}");
        assert_eq!(save(&world), before);
    }
    let order = answered("ask", Answer::Amount(5));
    world.start_work(PROBE.id, order, 30).unwrap();
    assert_eq!(
        world.current_work().unwrap().order.answer,
        Answer::Amount(5)
    );
    load(yard(), save(&world)).unwrap();
}

/// Why: a job may pause, end early or start another stretch. How: each choice
/// of the probe and the moves that pass.
#[test]
fn a_job_can_stop_end_early_and_go_on() {
    let run = |pick| {
        let mut world = yard();
        let report = start(&mut world, PROBE.id, pick, 1000);
        (world, report)
    };
    let (mut world, report) = run("stop");
    assert!(matches!(report.end, WorkEnd::Stopped(_)));
    assert_eq!((report.moves, left(&world)), (100, Some(150)));
    assert_eq!(world.continue_work(1000).unwrap().end, WorkEnd::Finished);

    let (mut world, report) = run("stop_end");
    assert!(matches!(report.end, WorkEnd::Stopped(_)));
    assert_eq!(left(&world), Some(50));
    assert_eq!(world.continue_work(1000).unwrap().moves, 50);

    let (_, report) = run("done");
    assert_eq!((report.moves, report.end), (100, WorkEnd::Finished));
    let (_, report) = run("again");
    assert_eq!((report.moves, report.end), (300, WorkEnd::Finished));

    let mut world = yard();
    let before = save(&world);
    assert!(world.start_work(PROBE.id, probe("forever"), 1000).is_err());
    assert_eq!(save(&world), before);
}

/// Why: a refused or failed command changes nothing. How: errors in the
/// functions of a job and every wrong order, compared by the save.
#[test]
fn a_failed_command_changes_nothing() {
    let mut world = dug();
    let before = save(&world);
    let answer = |amount| Order {
        answer: Answer::Amount(amount),
        ..probe("ask")
    };
    let rubble = lines(&world)[0].order.clone();
    for (job, order, budget) in [
        (PROBE.id, probe("fail_turn"), 1000),
        (PROBE.id, probe("fail_finish"), 1000),
        (PROBE.id, probe("nothing"), 1000),
        (PROBE.id, probe("ask"), 1000),
        (PROBE.id, answer(0), 1000),
        (PROBE.id, answer(6), 1000),
        (PROBE.id, probe(""), 0),
        ("sample_none", probe(""), 1000),
        (
            RUBBLE.id,
            Order {
                tool: None,
                ..rubble.clone()
            },
            1000,
        ),
        (
            RUBBLE.id,
            Order {
                tool: Some(99),
                ..rubble.clone()
            },
            1000,
        ),
        (
            PROBE.id,
            Order {
                tool: rubble.tool,
                ..probe("")
            },
            1000,
        ),
    ] {
        assert!(
            world.start_work(job, order.clone(), budget).is_err(),
            "{order:?}"
        );
        assert_eq!(save(&world), before, "{order:?}");
    }
    assert!(world.continue_work(100).is_err());
    assert_eq!(
        world.start_work(PROBE.id, answer(5), 1000).unwrap().end,
        WorkEnd::Finished
    );
    world.hp = 0;
    assert!(world.start_work(PROBE.id, probe(""), 100).is_err());
}

/// Why: the tool can go out of reach while the work is paused. How: the
/// shovel lies west of the survivor, the survivor steps east of it, still beside the rubble.
/// The next command stops and keeps the record, also after a reload.
#[test]
fn a_lost_tool_stops_the_work() {
    let mut world = dug();
    let order = lines(&world)[0].order.clone();
    world.start_work(RUBBLE.id, order, 50).unwrap();
    world.player = Point { x: 2, y: 0 };
    let mut copy = load(dug(), save(&world)).unwrap();
    let report = copy.continue_work(100).unwrap();
    assert_eq!(report.moves, 0);
    let WorkEnd::Stopped(words) = report.end else {
        panic!("{:?}", report.end);
    };
    assert_eq!(words.en, "The tool for the work is out of reach.");
    assert_eq!(left(&copy), Some(197));
}

/// Why: jobs without duration start at one moment, and each must have its
/// own luck. How: two such jobs roll, and the count of them is saved.
#[test]
fn jobs_without_duration_roll_their_own_dice() {
    let mut world = yard();
    let first = start(&mut world, PROBE.id, "instant", 100);
    let second = start(&mut world, PROBE.id, "instant", 100);
    assert_eq!((first.moves, second.moves), (0, 0));
    assert_ne!(first.said, second.said);
    assert_eq!(save(&world)["features"], json!({"work": {"instant": 2}}));
    let mut copy = load(yard(), save(&world)).unwrap();
    let next = start(&mut copy, PROBE.id, "instant", 100);
    assert_eq!(next.said, start(&mut world, PROBE.id, "instant", 100).said);
}

/// The numbers that an "instant" probe drew.
fn drawn(report: &WorkReport) -> Vec<&str> {
    report.said[0].en.split(' ').collect()
}

/// Why: a job such as a slot machine draws several times, and the next play
/// must not get the same numbers one draw later. How: three jobs at one
/// moment draw four numbers each, and no number comes back.
#[test]
fn the_next_job_without_duration_does_not_repeat_the_draws() {
    let mut world = yard();
    let plays = [(); 3].map(|()| start(&mut world, PROBE.id, "instant", 100));
    let mut numbers: Vec<_> = plays.iter().flat_map(drawn).collect();
    assert_eq!(numbers.len(), 12);
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 12);
}

/// Why: the clock stands while a resident works, so the same order twice at
/// one moment must still get other dice, with and without a duration. How:
/// pairs of equal jobs, then one of them goes on after a JSON round trip and
/// keeps its dice.
#[test]
fn equal_jobs_of_a_resident_roll_their_own_dice() {
    let mut world = yard();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    world.spawn_npc("guard", Point { x: 2, y: 0 }).unwrap();
    let new = |world: &World<'_>, pick: &str, moves| {
        let order = Order {
            worker: Worker::Resident(1),
            ..probe(pick)
        };
        Work::new(world, &PROBE, order, &Plan { moves, note: None })
    };
    let [first, second] = [(); 2].map(|()| {
        let mut work = new(&world, "instant", 0);
        world.carry_on(&mut work, 100).unwrap()
    });
    assert_ne!(first.said, second.said);

    let [one, mut two] = [(); 2].map(|()| {
        let mut work = new(&world, "", 250);
        world.carry_on(&mut work, 70).unwrap();
        work
    });
    assert_ne!(one.rolls, two.rolls);
    let rolls = two.rolls;
    two = serde_json::from_str(&serde_json::to_string(&two).unwrap()).unwrap();
    world = load(world.clone(), save(&world)).unwrap();
    world.carry_on(&mut two, 10).unwrap();
    assert_eq!(two.rolls, rolls);
    assert_eq!(save(&world)["features"], json!({"work": {"instant": 4}}));
}

/// Why: a save must hold a record only while there is one, and refuse what
/// play cannot write. How: the form of the record, then one damaged member at
/// a time.
#[test]
fn the_record_is_saved_and_checked() {
    let mut world = yard();
    assert!(save(&world).get("features").is_none());
    start(&mut world, PROBE.id, "", 30);
    let saved = save(&world);
    let record = &saved["features"]["work"]["work"];
    assert_eq!(record["job"], "sample_probe");
    assert_eq!(
        (record["total"].as_u64(), record["worked"].as_u64()),
        (Some(250), Some(30))
    );
    assert_eq!(record["beat"], json!({"at": 30, "rate": 100}));
    assert!(load(yard(), saved.clone()).is_ok());
    let mut whole = yard();
    start(&mut whole, PROBE.id, "", 100);
    assert!(save(&whole)["features"]["work"]["work"]
        .get("beat")
        .is_none());

    for (key, value) in [
        ("job", json!("sample_none")),
        ("worked", json!(251)),
        ("started", json!(31)),
        ("zone", json!("nowhere")),
        ("part", json!(100)),
        ("beat", json!({"at": 30, "rate": 0})),
        ("beat", json!({"at": 31, "rate": 100})),
        ("notes", json!(10)),
        ("later", json!(1)),
        ("counted", json!(true)),
    ] {
        let mut damaged = saved.clone();
        damaged["features"]["work"]["work"][key] = value.clone();
        assert!(load(yard(), damaged).is_err(), "{key} {value}");
    }
    for (key, value) in [
        ("worker", json!({"resident": 1})),
        ("tool", json!(1)),
        ("target", json!({"item": 9})),
        ("target", json!({"square": {"x": 90, "y": 0}})),
        ("answer", json!({"amount": 0})),
    ] {
        let mut damaged = saved.clone();
        damaged["features"]["work"]["work"]["order"][key] = value.clone();
        assert!(load(yard(), damaged).is_err(), "{key} {value}");
    }
    let mut empty = saved;
    empty["features"]["work"] = json!({});
    assert!(load(yard(), empty).is_err());
}

/// Why: earlier campaigns must play and save as before. How: games of 0.208.0
/// and 0.209.0 and one without a wave have no jobs, and a save with a record
/// is refused there.
#[test]
fn earlier_campaigns_have_no_jobs() {
    let mut current = yard();
    start(&mut current, PROBE.id, "", 30);
    let record = save(&current)["features"].clone();
    for wave in [
        None,
        Wave::of_release("0.208.0"),
        Wave::of_release("0.209.0"),
    ] {
        let mut world = field(wave);
        let before = save(&world);
        assert!(!world.jobs_enabled());
        assert!(world.nearby_offers().is_empty());
        assert!(world
            .work_offers(Worker::Survivor, &Target::Here)
            .is_empty());
        assert!(world.start_work(PROBE.id, probe(""), 100).is_err());
        assert!(world.continue_work(100).is_err());
        let work = current.current_work().unwrap().clone();
        assert!(world.resume_work(work.clone(), 100).is_err());
        assert!(world.carry_on(&mut work.clone(), 100).is_err());
        assert!(world.cancel_work().is_none());
        assert_eq!(save(&world), before);
        let mut injected = before;
        assert!(injected.get("features").is_none());
        injected["features"] = record.clone();
        assert!(load(field(wave), injected).is_err());
    }
}

/// Why: a BN save hands over the time of an activity, also odd values. How:
/// pairs of total and left as BN writes them, then the rest is worked without
/// another start.
#[test]
fn work_of_a_bn_save_goes_on() {
    let mut world = yard();
    let import = |total, left| Work::imported(&yard(), &PROBE, probe(""), total, left);
    let part = |total, left| import(total, left).map(|w| (w.total, w.worked));
    assert_eq!(part(250, 150), Some((250, 100)));
    assert_eq!(part(0, 150), Some((150, 0)));
    assert_eq!(part(-1, 150), Some((150, 0)));
    assert_eq!(part(100, 150), Some((150, 0)));
    assert_eq!((part(250, 0), part(250, -5)), (None, None));
    let report = world.resume_work(import(250, 150).unwrap(), 1000).unwrap();
    assert_eq!((report.moves, report.end), (150, WorkEnd::Finished));
}

/// Why: a resident works with the time that the caller counts. How: 250 moves
/// in parts of 70 with the clock standing, two turns, and only a live resident
/// on this floor can do it.
#[test]
fn a_resident_works_without_the_clock() {
    let mut world = yard();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    world.spawn_npc("guard", Point { x: 2, y: 0 }).unwrap();
    let order = Order {
        worker: Worker::Resident(1),
        ..probe("")
    };
    let plan = Plan {
        moves: 250,
        note: None,
    };
    let mut work = Work::new(&world, &PROBE, order.clone(), &plan);
    assert!(world.start_work(PROBE.id, order, 100).is_err());
    let mut ends = Vec::new();
    for _ in 0..4 {
        let report = world.carry_on(&mut work, 70).unwrap();
        ends.push((report.moves, report.end));
        work = serde_json::from_str(&serde_json::to_string(&work).unwrap()).unwrap();
    }
    assert_eq!(
        ends[..3],
        [
            (70, WorkEnd::Spent),
            (70, WorkEnd::Spent),
            (70, WorkEnd::Spent)
        ]
    );
    assert_eq!(ends[3], (40, WorkEnd::Finished));
    assert_eq!((world.elapsed_moves(), work.notes.as_u64()), (0, Some(2)));
    let survivor = &mut Work::new(&world, &PROBE, probe(""), &plan);
    assert!(world.carry_on(survivor, 70).is_err());
    work.order.worker = Worker::Resident(2);
    assert!(world.carry_on(&mut work, 70).is_err());
}

/// A survivor with these implants, all switched off.
fn implanted(installed: &[&str]) -> World<'static> {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    let data = DATA.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_for_mission(&path).unwrap();
        data.enable_implant_rules();
        data
    });
    let mut world = field_of(data, Some(Wave::CURRENT));
    let body = crate::Survivor::new(world.map.catalog());
    world.set_survivor(body).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    let mut all = vec!["bio_power_storage"];
    all.extend(installed);
    world.enable_surgery(&all, 8000, 20).unwrap();
    world
}

/// Why: BN's `crafting_inventory` holds the tool of each implant, of a
/// switched one only while it runs, and both the need for a tool and the tool
/// factor read it. How: a hammer job and the lockpick pace, without and with
/// the implants, then the work goes on after a reload.
#[test]
fn an_implant_is_a_tool() {
    let hammer = |world: &World<'_>| {
        let mut offers = world.work_offers(Worker::Survivor, &Target::Here);
        offers.retain(|o| o.job.id == HAMMER.id && o.order.pick.is_empty());
        assert_eq!(offers.len(), 1);
        offers.remove(0)
    };
    let mut world = implanted(&["bio_tools"]);
    assert!(hammer(&world).plan.is_err());
    world.set_bionic("bio_tools", true).unwrap();
    let offer = hammer(&world);
    assert!(offer.plan.is_ok() && offer.order.tool.is_none());
    let report = world.start_work(HAMMER.id, offer.order, 30).unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    let mut fresh = implanted(&["bio_tools"]);
    fresh.set_bionic("bio_tools", true).unwrap();
    let mut copy = load(fresh, save(&world)).unwrap();
    assert_eq!(copy.continue_work(30).unwrap().end, WorkEnd::Spent);
    copy.set_bionic("bio_tools", false).unwrap();
    let report = copy.continue_work(30).unwrap();
    assert!(
        matches!(report.end, WorkEnd::Stopped(_)),
        "{:?}",
        report.end
    );

    let pace =
        |installed: &[&str]| implanted(installed).activity_pace("ACT_DISSECT", Worker::Survivor);
    assert_ne!(pace(&[]), pace(&["bio_surgical_razor"]));
}

/// The Fixed rate of an activity.
fn rate(world: &World<'_>, activity: &str, worker: Worker) -> u32 {
    match world.activity_pace(activity, worker) {
        Pace::Fixed(rate) => rate,
        Pace::Worker(_) => panic!("{activity} has a pace"),
    }
}

/// Why: acceptance line 2 names skill, stat, light and morale, so the world
/// must hand each of them to BN's formula. How: fishing (PER, survival, light,
/// morale, speed) for a survivor, with one of them changed at a time, and
/// rubble (STR) for a resident with other strength.
#[test]
fn the_pace_reads_the_worker() {
    let mut world = yard();
    let body = crate::Survivor::new(world.map.catalog());
    let mut profile = crate::character::CharacterProfile::valley(body, 1);
    profile.skills.clear();
    world
        .set_survivor(profile.survivor(world.map.catalog()))
        .unwrap();
    world.enable_training(&profile).unwrap();
    let fish = |world: &World<'_>| rate(world, "ACT_FISH", Worker::Survivor);
    let plain = fish(&world);

    let mut trained = world.clone();
    let training = trained.training.as_mut().unwrap();
    training.skills.insert("survival".into(), 5);
    assert!(fish(&trained) > plain);

    let mut sharp = world.clone();
    sharp.training.as_mut().unwrap().stats.perception += 4;
    assert!(fish(&sharp) > plain);

    let mut glad = world.clone();
    let training = glad.training.as_mut().unwrap();
    (training.ledger, training.morale) = (None, 200);
    assert!(fish(&glad) > plain);

    let night = Calendar::new(0, 0, 14).unwrap();
    let mut dark = field(Some(Wave::CURRENT));
    dark.settlement = None;
    dark.environment = None;
    dark.enable_settlement(night).unwrap();
    dark.enable_environment(night, 2).unwrap();
    dark.enable_senses(night).unwrap();
    dark.set_survivor(profile.survivor(dark.map.catalog()))
        .unwrap();
    dark.enable_training(&profile).unwrap();
    assert!(fish(&dark) < plain);

    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    world.spawn_npc("guard", Point { x: 2, y: 0 }).unwrap();
    let rubble = |world: &World<'_>| rate(world, "ACT_CLEAR_RUBBLE", Worker::Resident(1));
    let weak = rubble(&world);
    world.npc_mut(1).strength += 4;
    assert!(rubble(&world) > weak);
}

/// What: `start_work` rejects choices longer than `MOST_PICK`, death clears
/// paused work (`die_from_needs` / `sync_injuries`), and `run_job` aborts and
/// drops work when `active_zone()` changes mid-job. Why: `#42` P0-8 / `#46`
/// P0-9 could otherwise persist unloadable work records or finish on another
/// floor. How: submit a 257-byte `pick`, pause rubble then die, and run a
/// probe job whose `turn` changes `zones.active`.
#[test]
fn paused_work_clears_on_death_rejects_long_pick_and_aborts_floor_change() {
    let mut world = dug();
    let long = Order {
        pick: "x".repeat(super::MOST_PICK + 1),
        ..probe("")
    };
    assert!(world.start_work(PROBE.id, long, 100).is_err());

    let order = lines(&world)[0].order.clone();
    world.start_work(RUBBLE.id, order, 50).unwrap();
    assert!(world.current_work().is_some());
    world.die_from_needs();
    assert!(world.current_work().is_none());
    let mut dead_copy = dug();
    dead_copy
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(dead_copy.current_work().is_none());

    // Pause work again and kill via `injure_with` (`sync_injuries` path).
    let mut w2 = dug();
    w2.set_survivor(crate::Survivor::new(crate::catalog::checkout::data()))
        .unwrap();
    w2.enable_injuries().unwrap();
    let order2 = lines(&w2)[0].order.clone();
    w2.start_work(RUBBLE.id, order2, 50).unwrap();
    assert!(w2.current_work().is_some());
    let hp = w2.hp;
    w2.injure_with(crate::BodyPart::Torso, hp + 50, crate::InjuryKind::Bash)
        .unwrap();
    assert_eq!(w2.hp, 0);
    assert!(w2.current_work().is_none());

    // A job whose `turn` moves the survivor to another zone aborts and drops.
    const FLOOR_SHIFT: Job = Job {
        id: "sample_floor_shift",
        wave: gates::F_SITE_WORK,
        name: ("층 이동", "Floor shift"),
        choices: |_, _, _| vec![Choice::default()],
        plan: |_, _| {
            Ok(Plan {
                moves: 250,
                note: None,
            })
        },
        turn: |world, _| {
            world.zones.active = Some("other_floor".to_owned());
            Ok(Flow::Go)
        },
        ..Job::PLAIN
    };
    let mut w3 = yard();
    SAMPLES.with(|rows| rows.set(&[&FLOOR_SHIFT]));
    let report = w3.start_work(FLOOR_SHIFT.id, probe(""), 500).unwrap();
    assert_eq!(report.end, WorkEnd::Disturbed);
    assert!(w3.current_work().is_none());

    // An instant job whose `start` changes zones aborts without running `finish`.
    const INSTANT_SHIFT: Job = Job {
        id: "sample_instant_shift",
        wave: gates::F_SITE_WORK,
        name: ("즉시 이동", "Instant shift"),
        choices: |_, _, _| vec![Choice::default()],
        plan: |_, _| {
            Ok(Plan {
                moves: 0,
                note: None,
            })
        },
        start: |world, _| {
            world.zones.active = Some("other_floor".to_owned());
            Ok(())
        },
        finish: |_, _| bail!("finish must not run on wrong floor"),
        ..Job::PLAIN
    };
    let mut w4 = yard();
    SAMPLES.with(|rows| rows.set(&[&INSTANT_SHIFT]));
    let instant_report = w4.start_work(INSTANT_SHIFT.id, probe(""), 100).unwrap();
    assert_eq!(instant_report.end, WorkEnd::Disturbed);
    assert!(w4.current_work().is_none());
}
