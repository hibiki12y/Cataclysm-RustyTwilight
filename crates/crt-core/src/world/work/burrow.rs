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
const CHURN_MOVES: u32 = 60_000; // 10 minutes

fn has_burrow_mutation(world: &World<'_>) -> bool {
    world.has_mutation("BURROW")
        || world.has_mutation("CLAWS_RE")
        || world.has_mutation("CLAWS_RAT")
}

fn can_burrow_at(world: &World<'_>, at: Point) -> bool {
    world
        .map
        .at(at)
        .is_some_and(|cell| has_flag(cell, "MINEABLE"))
        && world.vehicle_at(at).is_none()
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
    world
        .map
        .at(at)
        .is_some_and(|cell| has_flag(cell, "PLOWABLE") && cell.terrain.id != "t_dirtmound")
        && world.vehicle_at(at).is_none()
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
        if world.ridden_animal().is_some() {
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
                "여기는 굴을 팔 수 없습니다.",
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
        if !has_burrow_mutation(world) || !can_burrow_at(world, at) {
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
        if let Some(dirt) = world.map.catalog().terrain("t_dirt") {
            cell.terrain = dirt;
        }
        world.edit_site(at, cell);
        apply_burrow_needs(world, work.total);
        Ok(Finish {
            said: vec![Words::new("굴을 다 팠습니다.", "You finish burrowing.")],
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
        if !can_churn_at(world, at) {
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
                "여기 땅을 다 갈았습니다.",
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

    /// Checks that `BURROW` requires a burrowing mutation, persists across an
    /// interruption + JSON round-trip, applies BN hunger/thirst/fatigue/
    /// stamina costs (halved by `STOCKY_TROGLO`), and destroys the wall tile.
    #[test]
    fn burrow_requires_mutation_applies_needs_and_clears_square() {
        let mut w = yard("t_rock");
        let order = order_for(Target::Square(WALL));
        assert!((BURROW.plan)(&w, &order).is_err());

        w.enable_mutations(&["BURROW"]).unwrap();
        let plan = (BURROW.plan)(&w, &order).unwrap();
        assert_eq!(plan.moves, 120_000 + 16 * 15_000);
        let initial_kcal = w.needs.as_ref().unwrap().stored_kcal;
        let initial_fatigue = w.needs.as_ref().unwrap().fatigue;
        let initial_thirst = w.needs.as_ref().unwrap().thirst;
        let initial_stamina = w.survivor.as_ref().unwrap().stamina;

        // Start, pause halfway, serialize/deserialize `Work`, then finish.
        let mut work = Work::new(&w, &BURROW, order, &plan);
        work.worked = 10_000;
        assert_eq!((BURROW.turn)(&mut w, &mut work).unwrap(), Flow::Go);
        let saved = serde_json::to_string(&work).unwrap();
        let mut resumed: Work = serde_json::from_str(&saved).unwrap();
        assert_eq!(resumed.worked, 10_000);
        (BURROW.check)(&w, &resumed).unwrap();
        (BURROW.finish)(&mut w, &mut resumed).unwrap();
        assert_eq!(w.map.at(WALL).unwrap().terrain.id, "t_dirt");
        assert!(w.needs.as_ref().unwrap().stored_kcal < initial_kcal);
        assert!(w.needs.as_ref().unwrap().fatigue > initial_fatigue);
        assert!(w.needs.as_ref().unwrap().thirst > initial_thirst);
        assert!(w.survivor.as_ref().unwrap().stamina < initial_stamina);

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

    /// Checks that `CHURN` turns a diggable square into `t_dirtmound`.
    #[test]
    fn churn_turns_diggable_tile_into_dirtmound() {
        let mut w = yard("t_dirt");
        let order = order_for(Target::Square(WALL));
        let plan = (CHURN.plan)(&w, &order).unwrap();
        assert_eq!(plan.moves, CHURN_MOVES);
        let mut work = Work::new(&w, &CHURN, order, &plan);
        (CHURN.finish)(&mut w, &mut work).unwrap();
        assert_eq!(w.map.at(WALL).unwrap().terrain.id, "t_dirtmound");
    }
}
