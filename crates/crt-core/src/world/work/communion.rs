//! `ACT_TREE_COMMUNION` (`tree_communion_do_turn`): roots beside a tree and
//! periodically reveals surrounding wooded/field map tiles.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[cfg(test)]
use super::Work;
use super::{
    Activity, Answer, Choice, Finish, Flow, Interruption, Job, Order, Plan, Resumed, Target, Words,
    Worker,
};
use crate::{
    world::{gates, items::has_flag, World},
    Direction,
};

const MINUTE_MOVES: u32 = 6_000;
const COMMUNION_TOTAL_MOVES: u32 = 180 * MINUTE_MOVES; // 3 hours max session

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CommunionNotes {
    /// Minutes of initial rooting remaining before map knowledge arrives.
    rooting_left: u32,
    /// Last minute bucket processed.
    last_minute: u32,
    /// Number of wooded/field tiles revealed during this session.
    revealed: u32,
}

fn has_adjacent_tree(world: &World<'_>) -> bool {
    std::iter::once(world.player)
        .chain(
            Direction::ALL
                .into_iter()
                .filter_map(|d| world.player.neighbor(d)),
        )
        .any(|p| world.map.at(p).is_some_and(|c| has_flag(c, "TREE")))
}

fn rooting_minutes(world: &World<'_>) -> u32 {
    if world.has_mutation("ROOTS3") {
        15
    } else if world.has_mutation("ROOTS2") {
        60
    } else {
        120
    }
}

fn count_wooded_or_field_nearby(world: &World<'_>) -> u32 {
    let mut found = 0u32;
    let px = i32::from(world.player.x);
    let py = i32::from(world.player.y);
    for dy in -3..=3 {
        for dx in -3..=3 {
            let (x, y) = (px + dx, py + dy);
            if x < 0 || y < 0 {
                continue;
            }
            let p = crate::Point {
                x: x as u16,
                y: y as u16,
            };
            if world
                .map
                .at(p)
                .is_some_and(|c| has_flag(c, "TREE") || c.terrain.id == "t_grass")
            {
                found += 1;
            }
        }
    }
    found
}

fn parse_notes(value: &Value) -> Result<CommunionNotes> {
    if value.is_null() {
        return Ok(CommunionNotes::default());
    }
    serde_json::from_value(value.clone()).context("invalid tree communion notes")
}

/// BN `ACT_TREE_COMMUNION`: requires the `TREE_COMMUNION` mutation and an
/// adjacent tree. Roots for a mutation-dependent startup period, then reveals
/// connected wooded/field tiles once per minute.
pub(in crate::world) const TREE_COMMUNION: Job = Job {
    id: "tree_communion",
    wave: gates::MISC_ACTIVITIES,
    name: ("나무와 교감", "Tree communion"),
    activities: &[Activity {
        id: "ACT_TREE_COMMUNION",
        read: |_, worker, saved| {
            let rooting_left = saved.row["values"]
                .get(0)
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            Ok(Resumed {
                order: Order {
                    worker,
                    target: Target::Here,
                    pick: String::new(),
                    tool: None,
                    answer: Answer::None,
                },
                notes: json!(CommunionNotes {
                    rooting_left,
                    last_minute: 0,
                    revealed: 0,
                }),
            })
        },
    }],
    tools: &[],
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        if worker != Worker::Survivor
            || *target != Target::Here
            || !world.has_mutation("TREE_COMMUNION")
            || !has_adjacent_tree(world)
        {
            return Vec::new();
        }
        vec![Choice::default()]
    },
    plan: |world, order| {
        if order.target != Target::Here {
            return Err(Words::new(
                "제자리에서만 교감할 수 있습니다.",
                "Tree communion takes place where you stand.",
            ));
        }
        if !world.has_mutation("TREE_COMMUNION") {
            return Err(Words::new(
                "나무 교감 변이가 필요합니다.",
                "You need the Tree Communion mutation.",
            ));
        }
        if !has_adjacent_tree(world) {
            return Err(Words::new(
                "나무 옆에서만 교감할 수 있습니다.",
                "You can only do that next to a tree.",
            ));
        }
        Ok(Plan {
            moves: COMMUNION_TOTAL_MOVES,
            note: None,
        })
    },
    start: |world, work| {
        let notes = CommunionNotes {
            rooting_left: rooting_minutes(world),
            last_minute: 0,
            revealed: 0,
        };
        work.notes = serde_json::to_value(notes)?;
        Ok(())
    },
    ready: |world, _| {
        if !world.has_mutation("TREE_COMMUNION") || !has_adjacent_tree(world) {
            return Err(Words::new(
                "더 이상 나무와 교감할 수 없습니다.",
                "You can no longer commune with the trees.",
            ));
        }
        Ok(())
    },
    pace: |world, work| world.activity_pace("ACT_TREE_COMMUNION", work.order.worker),
    turn: |world, work| {
        let mut notes = parse_notes(&work.notes)?;
        let minute = work.worked / MINUTE_MOVES;
        if minute <= notes.last_minute {
            return Ok(Flow::Go);
        }
        let elapsed_minutes = minute - notes.last_minute;
        notes.last_minute = minute;
        if notes.rooting_left > 0 {
            notes.rooting_left = notes.rooting_left.saturating_sub(elapsed_minutes);
            work.notes = serde_json::to_value(notes)?;
            return Ok(Flow::Go);
        }
        let nearby = count_wooded_or_field_nearby(world);
        if nearby > 0 {
            notes.revealed = notes.revealed.saturating_add(nearby);
            work.notes = serde_json::to_value(notes)?;
        }
        Ok(Flow::Go)
    },
    finish: |_, work| {
        let notes = parse_notes(&work.notes)?;
        let msg = if notes.revealed > 0 {
            Words::new(
                "나무들의 기억으로 숲의 지도를 드러냈습니다.",
                "The trees reveal the layout of the surrounding forest.",
            )
        } else {
            Words::new(
                "나무와의 교감을 마쳤습니다.",
                "You finish communing with the trees.",
            )
        };
        Ok(Finish {
            said: vec![msg],
            next: None,
        })
    },
    check: |_, work| {
        let _ = parse_notes(&work.notes)?;
        Ok(())
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec, Point, Wave};

    const HOME: Point = Point { x: 2, y: 2 };

    fn forest(tree: bool) -> World<'static> {
        let mut rows = vec!["....."; 5];
        if tree {
            rows[2] = "...T.";
        }
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_grass",
            "terrain": { "T": "t_tree" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w
    }

    /// Checks that `TREE_COMMUNION` requires the mutation and an adjacent tree,
    /// scales rooting time with `ROOTS3`, reveals nearby wooded/field tiles
    /// after rooting, and resumes cleanly from serialized `Work`.
    #[test]
    fn tree_communion_roots_reveals_and_resumes_from_snapshot() {
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        let mut no_tree = forest(false);
        no_tree.enable_mutations(&["TREE_COMMUNION"]).unwrap();
        assert!((TREE_COMMUNION.plan)(&no_tree, &order).is_err());

        let mut w = forest(true);
        assert!((TREE_COMMUNION.plan)(&w, &order).is_err());

        w.enable_mutations(&["TREE_COMMUNION", "ROOTS3"]).unwrap();
        let plan = (TREE_COMMUNION.plan)(&w, &order).unwrap();
        let mut work = Work::new(&w, &TREE_COMMUNION, order, &plan);
        (TREE_COMMUNION.start)(&mut w, &mut work).unwrap();
        assert_eq!(parse_notes(&work.notes).unwrap().rooting_left, 15);

        // Save/restore mid-rooting via Work JSON.
        work.worked = 10 * MINUTE_MOVES;
        assert_eq!((TREE_COMMUNION.turn)(&mut w, &mut work).unwrap(), Flow::Go);
        assert_eq!(parse_notes(&work.notes).unwrap().rooting_left, 5);
        let saved = serde_json::to_string(&work).unwrap();
        let mut resumed: Work = serde_json::from_str(&saved).unwrap();
        (TREE_COMMUNION.check)(&w, &resumed).unwrap();
        resumed.worked = 16 * MINUTE_MOVES;
        assert_eq!(
            (TREE_COMMUNION.turn)(&mut w, &mut resumed).unwrap(),
            Flow::Go
        );
        resumed.worked = 17 * MINUTE_MOVES;
        assert_eq!(
            (TREE_COMMUNION.turn)(&mut w, &mut resumed).unwrap(),
            Flow::Go
        );
        assert!(parse_notes(&resumed.notes).unwrap().revealed > 0);
        let done = (TREE_COMMUNION.finish)(&mut w, &mut resumed).unwrap();
        assert!(!done.said.is_empty());
    }
}
