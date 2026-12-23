use anyhow::{bail, Context};
use serde_json::json;

use super::*;
use crate::{gates, Calendar, Cell, Map, Wave};

const HOME: Point = Point { x: 1, y: 1 };
const HEAP: Point = Point { x: 2, y: 1 };

/// Clearing rubble, as a later package writes it: one entry and its functions.
const CLEAR: Job = Job {
    id: "clear_rubble",
    wave: gates::F_SITE_WORK,
    name: ("잔해 치우기", "Clear rubble"),
    activities: &[Activity {
        id: "ACT_CLEAR_RUBBLE",
        read: |_, worker, saved| {
            let at = (saved.absolute)(&saved.row["placement"]);
            let time = |key: &str| saved.row[key].as_u64().context("missing time");
            Ok(Resumed {
                order: Order {
                    worker,
                    ..order(Target::Square(at.context("the rubble is out of reach")?))
                },
                notes: (time("moves_total")?.saturating_sub(time("moves_left")?) / 100).into(),
            })
        },
    }],
    tools: &[Tool::Quality("DIG", 2), Tool::Action("CLEAR_RUBBLE")],
    interruption: Interruption::Resume,
    choices: |world, _, target| {
        rubble(world, target)
            .then(Choice::default)
            .into_iter()
            .collect()
    },
    plan: |world, order| {
        if !rubble(world, &order.target) {
            return Err(Words::new(
                "치울 잔해가 없습니다.",
                "There is no rubble here.",
            ));
        }
        Ok(Plan {
            moves: 250,
            ..Plan::default()
        })
    },
    turn: |_, work| {
        let turns = work.notes.as_u64().unwrap_or(0) + 1;
        work.notes = turns.into();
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
            ..Finish::default()
        })
    },
    check: |_, work| {
        let turns = work.notes.as_u64().unwrap_or(0);
        ensure!(turns == u64::from(work.worked / 100), "invalid rubble work");
        Ok(())
    },
    ..Job::PLAIN
};

/// A rule deep in private modules, opened as the table asks for.
mod ground {
    pub(in crate::world) mod pits {
        use super::super::*;

        /// Digging, whose BN activity saves both squares as they lie in the
        /// loaded map.
        pub(in crate::world) const DIG: Job = Job {
            id: "dig",
            wave: gates::F_SITE_WORK,
            activities: &[Activity {
                id: "ACT_DIG",
                read: |_, worker, saved| {
                    let data = &saved.row["actor"]["actor_data"];
                    let square = |key: &str| (saved.bubble)(&data[key]);
                    let at = square("location").context("the pit is out of reach")?;
                    let heap = square("byproducts_location").context("the heap is lost")?;
                    Ok(Resumed {
                        order: Order {
                            worker,
                            ..order(Target::Square(at))
                        },
                        notes: serde_json::to_value(heap)?,
                    })
                },
            }],
            ..Job::PLAIN
        };
    }
}

fn rubble(world: &World<'_>, target: &Target) -> bool {
    let Target::Square(at) = *target else {
        return false;
    };
    let furniture = world.map.at(at).and_then(|cell| cell.furniture);
    furniture.is_some_and(|f| f.site.examine.as_deref() == Some("rubble"))
}

fn yard() -> World<'static> {
    let data = crate::catalog::checkout::data();
    let cell = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut cells = vec![cell; 9];
    cells[5].furniture = data.furniture("f_rubble");
    let mut world = World::new(Map::from_cells(data, 3, 3, cells), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world
}

fn order(target: Target) -> Order {
    Order {
        worker: Worker::Survivor,
        target,
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    }
}

/// One entry from the menu to its effect, with a save after the first turn.
/// The functions are called in the order that `Job` promises, without the
/// engine (see `engine/tests.rs`). The saved copy must end in the same game.
#[test]
fn one_entry_describes_a_whole_job() {
    let mut world = yard();
    let clear = order(Target::Square(HEAP));
    let choices = |target: &Target| (CLEAR.choices)(&world, Worker::Survivor, target);
    assert_eq!(choices(&clear.target), [Choice::default()]);
    assert!(choices(&Target::Square(HOME)).is_empty());
    let refused = (CLEAR.plan)(&world, &order(Target::Square(HOME))).unwrap_err();
    assert_eq!(refused.en, "There is no rubble here.");

    let plan = (CLEAR.plan)(&world, &clear).unwrap();
    let mut work = Work::new(&world, &CLEAR, clear.clone(), &plan);
    (CLEAR.start)(&mut world, &mut work).unwrap();
    assert_eq!((CLEAR.ready)(&world, &work), Ok(()));
    work.worked = 100;
    assert_eq!((CLEAR.turn)(&mut world, &mut work).unwrap(), Flow::Go);

    let saved = serde_json::to_string(&work).unwrap();
    let mut copy: Work = serde_json::from_str(&saved).unwrap();
    assert_eq!(copy, work);
    assert_eq!(copy.remaining(), 150);
    assert!(copy.continues(CLEAR.id, &clear));
    (CLEAR.check)(&world, &copy).unwrap();
    copy.worked = 200;
    assert!((CLEAR.check)(&world, &copy).is_err());
    (CLEAR.turn)(&mut world, &mut copy).unwrap();
    (CLEAR.check)(&world, &copy).unwrap();

    let done = (CLEAR.finish)(&mut world, &mut copy).unwrap();
    assert_eq!((done.said.len(), done.next), (1, None));
    assert!(world.map.at(HEAP).unwrap().furniture.is_none());
}

/// A BN save can hold a job in progress. The entry turns its fields into an
/// order and notes, and the importer adds the time. The importer is not written
/// yet, so the test translates the one position itself.
#[test]
fn an_activity_of_bn_goes_on_as_the_job() {
    let world = yard();
    let read = |row: Value| {
        let saved = SavedActivity {
            row: &row,
            absolute: &|at| (*at == json!([62, 61, 0])).then_some(HEAP),
            bubble: &|_| None,
            item: &|_| None,
        };
        let activity = CLEAR.activity(row["type"].as_str().unwrap()).unwrap();
        (activity.read)(&world, Worker::Resident(3), &saved)
    };
    let mut row = json!({"type": "ACT_CLEAR_RUBBLE", "actor": null, "placement": [62, 61, 0],
        "moves_total": 250, "moves_left": 130});
    let Resumed { order, notes } = read(row.clone()).unwrap();
    assert_eq!(order.worker, Worker::Resident(3));
    let plan = Plan {
        moves: 250,
        ..Plan::default()
    };
    let mut work = Work::new(&world, &CLEAR, order, &plan);
    (work.worked, work.notes) = (120, notes);
    (CLEAR.check)(&world, &work).unwrap();
    assert_eq!((CLEAR.ready)(&world, &work), Ok(()));
    assert_eq!((CLEAR.plan)(&world, &work.order).unwrap(), plan);

    row["placement"] = json!([0, 0, 0]);
    assert!(read(row).is_err());
    assert!(CLEAR.activity("ACT_WASH_SELF").is_none());
}

/// BN saves some positions from the corner of the loaded map instead of the
/// world. Both are three numbers, so the entry must pick the right translation.
/// Here the same numbers are another square in each, and digging needs the one
/// of the loaded map. The row also shows that a table can name an entry in a
/// private module.
#[test]
fn an_activity_can_save_a_square_of_the_loaded_map() {
    let rows: &[&Job] = &[&ground::pits::DIG];
    let row = json!({"type": "ACT_DIG", "placement": [0, 0, 0], "actor": {
        "actor_type": "ACT_DIG", "actor_data": {"moves": 9000, "location": [62, 61, 0],
        "result_terrain": "t_pit", "byproducts_location": [61, 61, 0]}}});
    let saved = SavedActivity {
        row: &row,
        absolute: &|at| (*at == json!([62, 61, 0])).then_some(Point { x: 0, y: 0 }),
        bubble: &|at| match at.as_array()?[0].as_i64()? {
            61 => Some(HOME),
            62 => Some(HEAP),
            _ => None,
        },
        item: &|_| None,
    };
    let activity = rows[0].activity("ACT_DIG").unwrap();
    let resumed = (activity.read)(&yard(), Worker::Survivor, &saved).unwrap();
    assert_eq!(resumed.order, order(Target::Square(HEAP)));
    assert_eq!(resumed.notes, serde_json::to_value(HOME).unwrap());
}

/// The dice depend on the order and the time alone, so a replay throws them
/// again. `Work::new` warns about what follows: a second job at the same moment
/// has the same luck, and f-site-work must tell jobs without duration apart.
#[test]
fn the_dice_of_a_job_follow_the_order_and_the_time() {
    let mut world = yard();
    let dice = |world: &World<'_>, at| {
        let order = order(Target::Square(at));
        Work::new(world, &CLEAR, order, &Plan::default()).rolls
    };
    let first = dice(&world, HEAP);
    assert_eq!(dice(&world, HEAP), first);
    assert_ne!(dice(&world, HOME), first);
    world.elapsed_moves += 1;
    assert_ne!(dice(&world, HEAP), first);
}

/// Work follows the speed of the worker unless its entry says otherwise, as an
/// oxytorch does, whose charges burn by the turn.
#[test]
fn an_entry_can_ignore_the_speed_of_the_worker() {
    const CUT: Job = Job {
        pace: |_, _| Pace::Fixed(100),
        ..CLEAR
    };
    let world = yard();
    let clear = order(Target::Square(HEAP));
    let work = Work::new(&world, &CLEAR, clear, &Plan::default());
    assert_eq!((CLEAR.pace)(&world, &work), Pace::Worker(100));
    assert_eq!((CUT.pace)(&world, &work), Pace::Fixed(100));
}

/// Many branches add a row at the same time. Git joins them without help only
/// if it may keep the lines of both and if a row never shares its line, not
/// even with the brackets.
#[test]
fn rows_of_two_branches_merge() {
    let attributes = include_str!("../../../../../.gitattributes");
    for (file, source) in [
        ("work/table.rs", include_str!("table.rs")),
        ("worksite.rs", include_str!("../worksite.rs")),
        (
            "settlement/examine.rs",
            include_str!("../settlement/examine.rs"),
        ),
    ] {
        let rule = format!("crates/crt-core/src/world/{file} merge=union");
        assert!(attributes.lines().any(|line| line == rule), "{file}");
        let (head, rest) = source.split_once("const JOBS: &[&Job] = &[\n").unwrap();
        assert!(head.contains("\n#[rustfmt::skip]\n"), "{file}");
        let (rows, _) = rest.split_once("\n];\n").unwrap();
        for row in rows.lines().map(str::trim) {
            let whole = row.ends_with(',') && row.matches('&').count() == 1;
            assert!(whole || row.starts_with("//"), "{file}: {row}");
        }
    }
}

/// A list finds a line by its row. The answer of the player does not move it,
/// but another target, choice or tool is another line.
#[test]
fn a_row_names_the_job_and_the_choice() {
    let base = order(Target::Square(HEAP));
    let row = |order: Order| {
        let offer = Offer {
            job: &CLEAR,
            order,
            label: None,
            ask: Ask::Nothing,
            plan: Ok(Plan::default()),
        };
        offer.row()
    };
    let first = row(base.clone());
    let answered = Order {
        answer: Answer::Amount(5),
        ..base.clone()
    };
    assert_eq!(row(answered), first);
    let picked = Order {
        pick: "scrap".into(),
        ..base.clone()
    };
    let armed = Order {
        tool: Some(7),
        ..base
    };
    let others = [
        picked,
        armed,
        order(Target::Square(HOME)),
        order(Target::Here),
    ];
    assert!(others.into_iter().all(|other| row(other) != first));
    assert!(first > 0 && first < 1 << 53);
}

/// The smallest record that a save can hold. Its form may never change.
#[test]
fn an_order_is_saved_without_what_it_leaves_open() {
    let square = serde_json::to_value(order(Target::Square(HEAP))).unwrap();
    let expected = json!({"worker": "survivor", "target": {"square": {"x": 2, "y": 1}}});
    assert_eq!(square, expected);
}

/// What is wrong with the wave or the name of an entry. Jobs came with wave 3.
/// An entry that keeps the wave of [`Job::PLAIN`] would be open in campaigns of
/// earlier releases, which must play as before.
fn flaw(job: &Job) -> Option<&'static str> {
    if job.wave < 3 || !Wave::CURRENT.reaches(job.wave) {
        Some("wave")
    } else if job.name.0.is_empty() || job.name.1.is_empty() {
        Some("name")
    } else {
        None
    }
}

#[test]
fn an_entry_that_forgets_its_wave_is_found() {
    let forgetful = Job {
        wave: Job::PLAIN.wave,
        ..CLEAR
    };
    assert_eq!(flaw(&forgetful), Some("wave"));
    assert_eq!(flaw(&CLEAR), None);
}

/// Which order goes on with a paused job: the same worker, target and pick,
/// with whatever tool. A BN save may not name the tool. An answer may be
/// missing, because the menu asks its question later. Another answer is a new
/// decision, so a sign gets the text that was entered last.
#[test]
fn another_tool_goes_on_with_the_work_but_another_answer_does_not() {
    let base = order(Target::Square(HEAP));
    let work = Work::new(&yard(), &CLEAR, base.clone(), &Plan::default());
    let armed = Order {
        tool: Some(7),
        answer: Answer::Amount(5),
        ..base.clone()
    };
    assert!(work.continues(CLEAR.id, &armed));
    let answered = Work::new(&yard(), &CLEAR, armed.clone(), &Plan::default());
    assert!(answered.continues(CLEAR.id, &base));
    assert!(answered.continues(CLEAR.id, &armed));
    let more = Order {
        answer: Answer::Amount(6),
        ..armed.clone()
    };
    assert!(!answered.continues(CLEAR.id, &more));
    assert!(!work.continues("dig", &base));
    let others = [
        Order {
            worker: Worker::Resident(3),
            ..base.clone()
        },
        Order {
            target: Target::Square(HOME),
            ..base.clone()
        },
        Order {
            pick: "scrap".into(),
            ..base
        },
    ];
    assert!(others.iter().all(|other| !work.continues(CLEAR.id, other)));
}

/// Two jobs with one name would hide each other, and a job of a wave that is
/// not open could never be done. See [`flaw`] for the rest.
#[test]
fn every_job_is_unique_and_open() {
    let mut ids = std::collections::BTreeSet::new();
    let mut activities = std::collections::BTreeSet::new();
    let data = crate::catalog::checkout::data();
    for job in all() {
        assert!(!job.id.is_empty() && ids.insert(job.id), "{}", job.id);
        for activity in job.activities {
            assert!(activities.insert(activity.id), "{}", activity.id);
            // A job stops and is lost exactly where BN does not resume it.
            let rule = data.activity_rule(activity.id).expect(activity.id);
            let lost = rule.no_resume || !rule.suspendable;
            assert_eq!(
                job.interruption == Interruption::Restart,
                lost,
                "{}",
                job.id
            );
        }
        assert_eq!(flaw(job), None, "{}", job.id);
    }
}

/// Why: the pace and the interruption of a job come from BN's records. How:
/// the number of records in `player_activities.json`, how many have
/// `complex_moves`, and the flags of some that jobs will use.
#[test]
fn the_activity_types_of_bn_are_read() {
    let data = crate::catalog::checkout::data();
    let file = data.source().unwrap().join("player_activities.json");
    let rows: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let rules: Vec<_> = rows
        .iter()
        .map(|row| data.activity_rule(row["id"].as_str().unwrap()).unwrap())
        .collect();
    let paced = rules.iter().filter(|rule| rule.pace.is_some()).count();
    assert_eq!((rules.len(), paced), (111, 59));
    let flags = |id| {
        let rule = data.activity_rule(id).unwrap();
        (rule.suspendable, rule.no_resume, rule.special)
    };
    assert_eq!(flags("ACT_CHOP_PLANKS"), (true, true, false));
    assert_eq!(flags("ACT_LOCKPICK"), (false, true, false));
    assert!(flags("ACT_PULP").2);
    assert!(data.activity_rule("ACT_NO_SUCH").is_none());
}

/// Why: acceptance line 2, an activity without `complex_moves` takes its time
/// at any speed, and a special one does its own work. How: the pace of both
/// kinds, and of one with `speed`, for a survivor at speed 50.
#[test]
fn only_complex_moves_follow_the_speed() {
    let mut world = yard();
    world.base_speed = Some(50);
    let pace = |id| world.activity_pace(id, Worker::Survivor);
    assert_eq!(pace("ACT_OXYTORCH"), Pace::Fixed(100));
    assert_eq!(pace("ACT_PULP"), Pace::Fixed(100));
    assert_eq!(pace("ACT_CRACKING"), Pace::Fixed(50));
}

/// Why: an activity id that BN does not have gives the pace of a plain job
/// without any error. How: every id that the sources pass to `activity_pace`
/// must be in BN's data.
#[test]
fn every_named_pace_is_an_activity_of_bn() {
    fn ids(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                ids(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(path).unwrap();
                let calls = source.split(concat!("activity_", "pace(")).skip(1);
                out.extend(calls.filter_map(|call| {
                    let literal = call.trim_start().strip_prefix('"')?;
                    Some(literal.split_once('"')?.0.to_owned())
                }));
            }
        }
    }
    let mut found = Vec::new();
    ids(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.iter().any(|id| id == "ACT_CLEAR_RUBBLE"));
    let data = crate::catalog::checkout::data();
    for id in found {
        assert!(data.activity_rule(&id).is_some(), "{id}");
    }
}
