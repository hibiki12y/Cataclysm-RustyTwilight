//! `ACT_BURROW` (`burrow_do_turn` / `burrow_finish`) and `ACT_CHURN`
//! (`churn_finish`) as shared work-engine jobs under `gates::MISC_ACTIVITIES`.
use anyhow::{bail, ensure, Context, Result};
use serde_json::json;

#[cfg(test)]
use super::Work;
use super::{
    Activity, Choice, Finish, Flow, Interruption, Job, Order, Plan, Resumed, Target, Tool, Words,
    Worker,
};
use crate::{
    world::{gates, items::has_flag, World},
    Point,
};

const BURROW_SOUND_VOLUME: u8 = 65;
const BURROW_NOISE_INTERVAL: u32 = 6_000; // 60 seconds
const CHURN_MOVES: u32 = 18_000; // 3 minutes (BN src/iuse.cpp:2546)

fn is_adjacent(a: Point, b: Point) -> bool {
    a != b && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

fn has_burrow_mutation(world: &World<'_>) -> bool {
    world.has_mutation("BURROW")
        || world.has_mutation("CLAWS_RE")
        || world.has_mutation("CLAWS_RAT")
}

fn can_burrow_at(world: &World<'_>, at: Point) -> bool {
    world.settlement_enabled()
        && is_adjacent(world.player, at)
        && world.work_site_clear(at)
        && world
            .map
            .at(at)
            .is_some_and(|cell| has_flag(cell, "MINEABLE"))
}

fn burrow_moves(world: &World<'_>, at: Point) -> u32 {
    let strength = world.survivor.map_or(8, |s| s.strength).min(24);
    let mut moves = 120_000_u32 + u32::from(24 - strength) * 15_000;
    if world.map.at(at).is_some_and(|cell| cell.terrain.cost == 2) {
        moves /= 2;
    }
    moves
}

fn can_churn_at(world: &World<'_>, at: Point) -> bool {
    world.settlement_enabled()
        && is_adjacent(world.player, at)
        && world.work_site_clear(at)
        && world.map.at(at).is_some_and(|cell| {
            has_flag(cell, "PLOWABLE")
                && !has_flag(cell, "PLANT")
                && cell.terrain.id != "t_dirtmound"
        })
}

fn read_placement(saved: &super::SavedActivity<'_>, worker: Worker) -> Result<Resumed> {
    let at = (saved.absolute)(&saved.row["placement"]).context("burrow square out of reach")?;
    Ok(Resumed {
        order: Order {
            worker,
            target: Target::Square(at),
            pick: String::new(),
            tool: None,
            answer: super::Answer::None,
        },
        notes: json!(0),
    })
}

fn apply_burrow_needs(world: &mut World<'_>, total_moves: u32) {
    let mut exertion = i64::from(total_moves);
    if world.has_mutation("STOCKY_TROGLO") {
        exertion /= 2;
    }
    let kcal_cost = (exertion / 4_500).max(1) as i32;
    let thirst_add = (exertion / 36_000).max(1) as i32;
    let fatigue_add = (exertion / 18_000).max(1) as i32;
    let stamina_cost = (exertion / 500).max(1) as u32;
    if let Some(needs) = world.needs.as_mut() {
        needs.stored_kcal = (needs.stored_kcal - kcal_cost).max(0);
        needs.hunger = (needs.healthy_kcal - needs.stored_kcal - needs.stomach_kcal).max(0);
        needs.thirst = needs.thirst.saturating_add(thirst_add);
        needs.fatigue = needs.fatigue.saturating_add(fatigue_add);
    }
    if let Some(survivor) = world.survivor.as_mut() {
        survivor.stamina = survivor.stamina.saturating_sub(stamina_cost);
    }
}

/// BN `ACT_BURROW`: tear through a mineable wall/surface using burrowing
/// mutations, emitting noise once per minute and applying hunger/thirst/fatigue
/// and stamina costs on completion.
pub(in crate::world) const BURROW: Job = Job {
    id: "burrow",
    wave: gates::MISC_ACTIVITIES,
    name: ("굴 파기", "Burrow"),
    activities: &[Activity {
        id: "ACT_BURROW",
        read: |_, worker, saved| read_placement(saved, worker),
    }],
    tools: &[],
    interruption: Interruption::Resume,
    choices: |world, worker, target| {
        if worker != Worker::Survivor || !has_burrow_mutation(world) {
            return Vec::new();
        }
        match *target {
            Target::Square(at) if can_burrow_at(world, at) => vec![Choice::default()],
            _ => Vec::new(),
        }
    },
    plan: |world, order| {
        let Target::Square(at) = order.target else {
            return Err(Words::new(
                "굴을 팔 칸이 아닙니다.",
                "Not a burrowable square.",
            ));
        };
        if !has_burrow_mutation(world) {
            return Err(Words::new(
                "굴 파기 변이가 필요합니다.",
                "You need a burrowing mutation.",
            ));
        }
        if world.ridden_animal().is_some() || world.boarded_vehicle().is_some() {
            return Err(Words::new(
                "탈것에 탄 채로 굴을 팔 수 없습니다.",
                "You cannot burrow while mounted.",
            ));
        }
        if world.oxygen().is_some() {
            return Err(Words::new(
                "물속에서는 굴을 팔 수 없습니다.",
                "You cannot burrow underwater.",
            ));
        }
        if !can_burrow_at(world, at) {
            return Err(Words::new(
                "해당 지점에 파고들 수 없습니다.",
                "You can't burrow there.",
            ));
        }
        Ok(Plan {
            moves: burrow_moves(world, at),
            note: None,
        })
    },
    ready: |world, work| {
        let Target::Square(at) = work.order.target else {
            return Err(Words::new("대상 칸이 없습니다.", "Missing burrow target."));
        };
        if !has_burrow_mutation(world)
            || world.ridden_animal().is_some()
            || world.boarded_vehicle().is_some()
            || world.oxygen().is_some()
            || !can_burrow_at(world, at)
        {
            return Err(Words::new(
                "더 이상 굴을 팔 수 없습니다.",
                "You can no longer burrow there.",
            ));
        }
        Ok(())
    },
    pace: |world, work| world.activity_pace("ACT_BURROW", work.order.worker),
    turn: |world, work| {
        let Target::Square(at) = work.order.target else {
            bail!("burrow target must be a square");
        };
        let last_noise = work.notes.as_u64().unwrap_or(0);
        let bucket = u64::from(work.worked / BURROW_NOISE_INTERVAL);
        if bucket > last_noise {
            world.noise(at, BURROW_SOUND_VOLUME, world.elapsed_moves);
            work.notes = json!(bucket);
        }
        Ok(Flow::Go)
    },
    finish: |world, work| {
        let Target::Square(at) = work.order.target else {
            bail!("burrow target must be a square");
        };
        let mut cell = world.work_square(at)?;
        cell.furniture = None;
        let dirt = world
            .map
            .catalog()
            .terrain("t_dirt")
            .context("missing t_dirt")?;
        cell.terrain = dirt;
        world.edit_site(at, cell);
        apply_burrow_needs(world, work.total);
        Ok(Finish {
            said: vec![Words::new("땅파기를 마쳤습니다.", "You finish burrowing.")],
            next: None,
        })
    },
    check: |_, work| {
        ensure!(
            work.notes.is_null() || work.notes.is_u64(),
            "invalid burrow notes"
        );
        Ok(())
    },
    ..Job::PLAIN
};

/// BN `ACT_CHURN`: churn up a diggable square into `t_dirtmound`.
pub(in crate::world) const CHURN: Job = Job {
    id: "churn",
    wave: gates::MISC_ACTIVITIES,
    name: ("땅 갈기", "Churn earth"),
    activities: &[Activity {
        id: "ACT_CHURN",
        read: |_, worker, saved| read_placement(saved, worker),
    }],
    tools: &[Tool::Quality("DIG", 1)],
    interruption: Interruption::Resume,
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        match *target {
            Target::Square(at) if can_churn_at(world, at) => vec![Choice::default()],
            _ => Vec::new(),
        }
    },
    plan: |world, order| {
        let Target::Square(at) = order.target else {
            return Err(Words::new(
                "땅을 갈 칸이 아닙니다.",
                "Not a diggable square.",
            ));
        };
        if world.ridden_animal().is_some() || world.boarded_vehicle().is_some() {
            return Err(Words::new(
                "탈것에 탄 채로 땅을 갈 수 없습니다.",
                "You cannot churn earth while mounted.",
            ));
        }
        if !can_churn_at(world, at) {
            return Err(Words::new(
                "여기는 땅을 갈 수 없습니다.",
                "You can't churn the earth here.",
            ));
        }
        Ok(Plan {
            moves: CHURN_MOVES,
            note: None,
        })
    },
    ready: |world, work| {
        let Target::Square(at) = work.order.target else {
            return Err(Words::new("대상 칸이 없습니다.", "Missing churn target."));
        };
        if world.ridden_animal().is_some()
            || world.boarded_vehicle().is_some()
            || !can_churn_at(world, at)
        {
            return Err(Words::new(
                "더 이상 땅을 갈 수 없습니다.",
                "You can no longer churn here.",
            ));
        }
        Ok(())
    },
    pace: |world, work| world.activity_pace("ACT_CHURN", work.order.worker),
    finish: |world, work| {
        let Target::Square(at) = work.order.target else {
            bail!("churn target must be a square");
        };
        let mut cell = world.work_square(at)?;
        let mound = world
            .map
            .catalog()
            .terrain("t_dirtmound")
            .context("missing t_dirtmound")?;
        cell.terrain = mound;
        world.edit_site(at, cell);
        Ok(Finish {
            said: vec![Words::new(
                "땅을 갈아엎는 것을 마쳤습니다.",
                "You finish churning up the earth here.",
            )],
            next: None,
        })
    },
    check: |_, work| {
        ensure!(
            work.notes.is_null() || work.notes.is_u64(),
            "invalid churn notes"
        );
        Ok(())
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, world::work::Answer, MapSpec, Wave};

    const HOME: Point = Point { x: 2, y: 2 };
    const WALL: Point = Point { x: 3, y: 2 };

    fn yard(terrain: &str) -> World<'static> {
        let mut rows = vec!["....."; 5];
        rows[2] = "...#.";
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": { "#": terrain }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_settlement(crate::Calendar::from_bn_turn(0))
            .unwrap();
        w
    }

    fn order_for(target: Target) -> Order {
        Order {
            worker: Worker::Survivor,
            target,
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        }
    }

    /// Checks that `BURROW` requires a burrowing mutation, persists across a
    /// full `World::snapshot` / `restore_snapshot` round-trip via `start_work`,
    /// rejects distant squares, applies BN hunger/thirst/fatigue/stamina costs
    /// (halved by `STOCKY_TROGLO`), and destroys the wall tile.
    #[test]
    fn burrow_requires_mutation_applies_needs_and_clears_square() {
        let mut w = yard("t_rock");
        let order = order_for(Target::Square(WALL));
        assert!(w.start_work("burrow", order.clone(), 0).is_err());

        w.enable_mutations(&["BURROW"]).unwrap();
        // Distant square refused before any moves or noise are spent.
        assert!(w
            .start_work("burrow", order_for(Target::Square(Point { x: 0, y: 0 })), 0)
            .is_err());

        let plan = (BURROW.plan)(&w, &order).unwrap();
        assert_eq!(plan.moves, 120_000 + 16 * 15_000);
        let initial_kcal = w.needs.as_ref().unwrap().stored_kcal;
        let initial_fatigue = w.needs.as_ref().unwrap().fatigue;
        let initial_thirst = w.needs.as_ref().unwrap().thirst;
        let initial_stamina = w.survivor.as_ref().unwrap().stamina;

        // Start via start_work, pause halfway, snapshot/restore, then finish.
        let mut restored = w.clone();
        w.start_work("burrow", order, 10_000).unwrap();
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        let mut work = Work::new(&restored, &BURROW, order_for(Target::Square(WALL)), &plan);
        work.worked = 10_000;
        assert_eq!((BURROW.turn)(&mut restored, &mut work).unwrap(), Flow::Go);
        (BURROW.check)(&restored, &work).unwrap();
        (BURROW.finish)(&mut restored, &mut work).unwrap();
        assert_eq!(restored.map.at(WALL).unwrap().terrain.id, "t_dirt");
        assert!(restored.needs.as_ref().unwrap().stored_kcal < initial_kcal);
        assert!(restored.needs.as_ref().unwrap().fatigue > initial_fatigue);
        assert!(restored.needs.as_ref().unwrap().thirst > initial_thirst);
        assert!(restored.survivor.as_ref().unwrap().stamina < initial_stamina);

        // STOCKY_TROGLO halves the exertion cost.
        let mut troglo = yard("t_rock");
        troglo
            .enable_mutations(&["BURROW", "STOCKY_TROGLO"])
            .unwrap();
        let t_kcal = troglo.needs.as_ref().unwrap().stored_kcal;
        let mut t_work = Work::new(&troglo, &BURROW, order_for(Target::Square(WALL)), &plan);
        (BURROW.finish)(&mut troglo, &mut t_work).unwrap();
        let base_spent = (i64::from(plan.moves) / 4_500).max(1) as i32;
        let troglo_spent = t_kcal - troglo.needs.as_ref().unwrap().stored_kcal;
        assert!(troglo_spent < base_spent);
    }

    /// Checks that `CHURN` uses BN's 18_000-move duration, rejects distant
    /// squares, and turns a diggable square into `t_dirtmound`.
    #[test]
    fn churn_turns_diggable_tile_into_dirtmound() {
        let mut w = yard("t_dirt");
        assert_eq!(CHURN_MOVES, 18_000);
        assert!((CHURN.plan)(&w, &order_for(Target::Square(Point { x: 0, y: 0 }))).is_err());
        let order = order_for(Target::Square(WALL));
        let plan = (CHURN.plan)(&w, &order).unwrap();
        assert_eq!(plan.moves, 18_000);
        let mut work = Work::new(&w, &CHURN, order, &plan);
        (CHURN.finish)(&mut w, &mut work).unwrap();
        assert_eq!(w.map.at(WALL).unwrap().terrain.id, "t_dirtmound");
    }
}
