//! Wood work, BN `iuse::chop_tree`, `chop_logs` and `lumber`: fell a tree,
//! split its trunk or stump and saw a log into planks.
//!
//! BN asks for the direction of the fall at the end. Here it is the choice of
//! the order. A resident, zone work and a BN save have none, and the tree then
//! falls somewhere next to its stump. BN takes the log at the start of the
//! sawing. Here it goes at the end, so that an interruption keeps it.

mod numbers;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use crate::{
    character::StartingItem,
    gates,
    world::{
        items::has_flag,
        work::{
            Activity, Choice, Finish, Flow, Interruption, Job, Order, Plan, Resumed, SavedActivity,
            Target, Tool, Words, Work, Worker,
        },
        World,
    },
    Item, Point,
};

/// BN's noise of a tool at work, once a minute.
const CHOP_VOLUME: u8 = 85;
/// BN `bash` without a `sound_vol`: 20 + strength, at most 140.
const FALL_VOLUME: u8 = 140;
/// The strength and the tries of `map::batter` under a falling tree.
const FALL_FORCE: u16 = 300;
const FALL_TRIES: u8 = 5;
/// Sawing takes twenty minutes for everybody.
const PLANK_MOVES: u32 = 120_000;

/// The picks of a fall, in the order of `Direction::ALL`.
const FALLS: [(&str, [i32; 2], &str, &str); 8] = [
    ("n", [0, -1], "북쪽으로", "north"),
    ("ne", [1, -1], "북동쪽으로", "northeast"),
    ("e", [1, 0], "동쪽으로", "east"),
    ("se", [1, 1], "남동쪽으로", "southeast"),
    ("s", [0, 1], "남쪽으로", "south"),
    ("sw", [-1, 1], "남서쪽으로", "southwest"),
    ("w", [-1, 0], "서쪽으로", "west"),
    ("nw", [-1, -1], "북서쪽으로", "northwest"),
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Tree,
    Logs,
    Planks,
}

const AXES: &[Tool] = &[Tool::Quality("AXE", 1)];

pub(super) const CHOP_TREE: Job = Job {
    id: "chop_tree",
    wave: gates::W_WORKSITE_LOGGING,
    name: ("나무 베기", "Fell tree"),
    activities: &[Activity {
        id: "ACT_CHOP_TREE",
        read: read_chop,
    }],
    tools: AXES,
    choices: |world, worker, target| {
        if !offered(world, worker, target, Kind::Tree) {
            return Vec::new();
        }
        if worker != Worker::Survivor {
            return vec![Choice::default()];
        }
        FALLS
            .iter()
            .map(|&(pick, _, ko, en)| Choice {
                pick: pick.into(),
                label: Some(Words::new(ko, en)),
                ..Choice::default()
            })
            .collect()
    },
    plan: |world, order| plan(world, order, Kind::Tree),
    start: pay_charges,
    ready: |world, work| ready(world, &work.order, Kind::Tree),
    pace: |world, work| world.activity_pace("ACT_CHOP_TREE", work.order.worker),
    turn: sound,
    finish: fell,
    check: |world, work| check(world, work, Kind::Tree),
    ..Job::PLAIN
};

pub(super) const CHOP_LOGS: Job = Job {
    id: "chop_logs",
    wave: gates::W_WORKSITE_LOGGING,
    name: ("통나무 쪼개기", "Split trunk"),
    activities: &[Activity {
        id: "ACT_CHOP_LOGS",
        read: read_chop,
    }],
    tools: AXES,
    choices: |world, worker, target| one_choice(world, worker, target, Kind::Logs),
    plan: |world, order| plan(world, order, Kind::Logs),
    start: pay_charges,
    ready: |world, work| ready(world, &work.order, Kind::Logs),
    pace: |world, work| world.activity_pace("ACT_CHOP_LOGS", work.order.worker),
    turn: sound,
    finish: split,
    check: |world, work| check(world, work, Kind::Logs),
    ..Job::PLAIN
};

pub(super) const CHOP_PLANKS: Job = Job {
    id: "chop_planks",
    wave: gates::W_WORKSITE_LOGGING,
    name: ("판자 켜기", "Saw planks"),
    activities: &[Activity {
        id: "ACT_CHOP_PLANKS",
        read: read_planks,
    }],
    tools: &[Tool::Quality("AXE", 2), Tool::Quality("SAW_W", 2)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| one_choice(world, worker, target, Kind::Planks),
    plan: |world, order| plan(world, order, Kind::Planks),
    start: pay_charges,
    ready: |world, work| ready(world, &work.order, Kind::Planks),
    pace: |world, work| world.activity_pace("ACT_CHOP_PLANKS", work.order.worker),
    turn: sound,
    finish: saw,
    check: |world, work| check(world, work, Kind::Planks),
    ..Job::PLAIN
};

/// What BN reads of a worker.
struct Hand {
    strength: i32,
    dexterity: i32,
    fabrication: u8,
    at: Point,
}

fn hand(world: &World<'_>, worker: Worker) -> Hand {
    match worker {
        Worker::Survivor => {
            let body = world.spell_survivor();
            Hand {
                strength: body.map_or(8, |s| i32::from(s.strength)),
                dexterity: body.map_or(8, |s| i32::from(s.dexterity)),
                fabrication: world.skill("fabrication"),
                at: world.player,
            }
        }
        // Residents have no dexterity and no skills of their own yet.
        Worker::Resident(id) => {
            let npc = world.npc(id);
            Hand {
                strength: npc.map_or(8, |n| i32::from(n.strength)),
                dexterity: 8,
                fabrication: 0,
                at: npc.map_or(world.player, |n| n.position),
            }
        }
    }
}

fn kind_of(world: &World<'_>, id: u64) -> Option<Item> {
    let item = world.instance(id).or_else(|| world.cargo_item(id))?;
    Some(item.kind)
}

fn is_log(world: &World<'_>, id: u64) -> bool {
    world
        .instance(id)
        .is_some_and(|item| world.item_id(item.kind) == "log")
}

fn standing_tree(world: &World<'_>, at: Point) -> bool {
    world.map.at(at).is_some_and(|c| has_flag(c, "TREE"))
}

fn lying_wood(world: &World<'_>, at: Point) -> Option<&'static str> {
    match world.map.at(at)?.terrain.id.as_str() {
        "t_trunk" => Some("t_trunk"),
        "t_stump" => Some("t_stump"),
        _ => None,
    }
}

/// Whether the menu has a line of this job for the target.
fn offered(world: &World<'_>, worker: Worker, target: &Target, kind: Kind) -> bool {
    if !world.settlement_enabled() {
        return false;
    }
    match (kind, target) {
        (Kind::Tree, &Target::Square(p)) => p != hand(world, worker).at && standing_tree(world, p),
        (Kind::Logs, &Target::Square(p)) => lying_wood(world, p).is_some(),
        (Kind::Planks, &Target::Item(id)) => is_log(world, id),
        _ => false,
    }
}

fn one_choice(world: &World<'_>, worker: Worker, target: &Target, kind: Kind) -> Vec<Choice> {
    offered(world, worker, target, kind)
        .then(Choice::default)
        .into_iter()
        .collect()
}

fn ready(world: &World<'_>, order: &Order, kind: Kind) -> Result<(), Words> {
    if order.worker == Worker::Survivor && world.is_riding() {
        return Err(Words::new(
            "탄 채로는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ));
    }
    match (kind, &order.target) {
        (Kind::Tree, &Target::Square(p)) if !standing_tree(world, p) => Err(Words::new(
            "벨 나무가 없습니다.",
            "There is no tree left here.",
        )),
        (Kind::Logs, &Target::Square(p)) if lying_wood(world, p).is_none() => Err(Words::new(
            "쪼갤 줄기나 그루터기가 없습니다.",
            "There is no trunk or stump left here.",
        )),
        (Kind::Planks, &Target::Item(id)) if !is_log(world, id) => Err(Words::new(
            "켤 통나무가 없습니다.",
            "There is no log left to saw.",
        )),
        _ => Ok(()),
    }
}

/// Charges that BN takes once when the work starts.
fn charges_per_use(world: &World<'_>, order: &Order) -> u32 {
    order
        .tool
        .and_then(|id| kind_of(world, id))
        .and_then(|kind| world.item_definition(kind))
        .map_or(0, |item| item.charges_per_use)
}

fn plan(world: &World<'_>, order: &Order, kind: Kind) -> Result<Plan, Words> {
    ready(world, order, kind)?;
    let hand = hand(world, order.worker);
    if let (Kind::Planks, Worker::Survivor, &Target::Item(id)) = (kind, order.worker, &order.target)
    {
        let elsewhere = world
            .instance(id)
            .and_then(|item| item.position)
            .is_some_and(|p| p != hand.at);
        if elsewhere {
            return Err(Words::new(
                "통나무 위에 서거나 통나무를 들어야 합니다.",
                "Stand on the log or pick it up first.",
            ));
        }
    }
    let per_use = charges_per_use(world, order);
    if per_use > 0 {
        // Only the charges of the survivor's tools are counted.
        let charged = order.worker == Worker::Survivor
            && order
                .tool
                .and_then(|id| world.power(id))
                .is_some_and(|(_, left)| left >= per_use);
        if !charged {
            return Err(Words::new(
                "도구의 충전량이 부족합니다.",
                "The tool does not have enough charges.",
            ));
        }
    }
    if kind == Kind::Planks {
        let about = (2 + u32::from(hand.fabrication)).min(10);
        return Ok(Plan {
            moves: PLANK_MOVES,
            note: Some(Words::new(
                format!("판자 약 {about}개, 통나무 1개 사용"),
                format!("about {about} planks, uses the log"),
            )),
        });
    }
    // BN's actions belong to an item, so an implant alone cannot start them.
    let Some((moves, _)) = chopping(world, order) else {
        return Err(Words::new(
            "필요한 도구가 손 닿는 곳에 없습니다.",
            "There is no tool for this in reach.",
        ));
    };
    let note = match (kind, &order.target) {
        (Kind::Logs, &Target::Square(p)) if lying_wood(world, p) == Some("t_trunk") => Some(
            Words::new("통나무 2~3개, 긴 막대 0~1개", "2-3 logs, 0-1 long stick"),
        ),
        (Kind::Logs, _) => Some(Words::new(
            "통나무 0~2개, 부서진 나무 5~15개",
            "0-2 logs, 5-15 splinters",
        )),
        _ => None,
    };
    Ok(Plan { moves, note })
}

/// BN `chop_moves` with the tool of the order and the present attribute.
fn chopping(world: &World<'_>, order: &Order) -> Option<(u32, Hand)> {
    let kind = kind_of(world, order.tool?)?;
    let recipes = world.map.catalog().recipe_catalog().ok()?;
    let axe = recipes.quality(world.item_id(kind), "AXE")?;
    let hand = hand(world, order.worker);
    let powered = world
        .item_definition(kind)
        .is_some_and(|item| item.flags.contains("POWERED"));
    let attribute = if powered {
        hand.dexterity
    } else {
        hand.strength
    };
    Some((numbers::chop_moves(attribute, axe), hand))
}

fn pay_charges(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let per_use = charges_per_use(world, &work.order);
    if per_use == 0 {
        return Ok(());
    }
    let (holder, _) = work
        .order
        .tool
        .and_then(|id| world.power(id))
        .context("the tool has no charges")?;
    ensure!(world.drain(holder, per_use), "the tool has no charges");
    Ok(())
}

/// Where the work sounds and where its products go.
fn place(world: &World<'_>, order: &Order) -> Point {
    match order.target {
        Target::Square(p) => p,
        Target::Item(id) => world
            .instance(id)
            .and_then(|item| item.position)
            .unwrap_or_else(|| hand(world, order.worker).at),
        _ => hand(world, order.worker).at,
    }
}

/// BN `chop_tree_do_turn`, for all three jobs: a sound whenever a minute of
/// the calendar has begun.
fn sound(world: &mut World<'_>, work: &mut Work) -> Result<Flow> {
    let now = world.taste_minutes(world.elapsed_moves);
    let last = work
        .notes
        .as_u64()
        .unwrap_or_else(|| world.taste_minutes(work.started));
    if now > last {
        let at = place(world, &work.order);
        world.noise(at, CHOP_VOLUME, world.elapsed_moves);
        work.notes = now.into();
    }
    Ok(Flow::Go)
}

/// What the felling or splitting costs the body, BN `chop_tree_finish`.
fn exert(world: &mut World<'_>, work: &mut Work) {
    if world.hp == 0 {
        return;
    }
    let Some((moves, _)) = chopping(world, &work.order) else {
        return;
    };
    let effort = numbers::effort(moves);
    if let Worker::Resident(id) = work.order.worker {
        world
            .npc_mut(id)
            .needs
            .charge_needs(effort.kcal, effort.thirst, effort.fatigue);
        return;
    }
    if let Some(needs) = &mut world.needs {
        needs.charge_needs(effort.kcal, effort.thirst, effort.fatigue);
        if needs.death.is_some() {
            world.die_from_needs();
            return;
        }
    }
    let Some(stamina) = world.survivor.map(|s| s.stamina).filter(|&s| s > 0) else {
        return;
    };
    let lost = effort.stamina.min(stamina);
    let extra = work.rolls.uniform() < f64::from(lost % 500) / 500.;
    world.practice("swimming", lost / 500 + u32::from(extra), 10);
    let cost = numbers::eased(effort.stamina, world.skill("swimming"));
    if let Some(survivor) = &mut world.survivor {
        survivor.stamina = survivor.stamina.saturating_sub(cost);
    }
}

fn square(world: &World<'_>, at: [i32; 2]) -> Option<Point> {
    let p = Point {
        x: u16::try_from(at[0]).ok()?,
        y: u16::try_from(at[1]).ok()?,
    };
    world.map.at(p).map(|_| p)
}

/// BN `chop_tree_finish`: the trunk falls along a line from the tree and hits
/// what lies there, then the stump loses what it carried.
fn fell(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let Target::Square(tree) = work.order.target else {
        bail!("a tree stands on a square");
    };
    let way = FALLS
        .iter()
        .find(|fall| fall.0 == work.order.pick)
        .map_or([0, 0], |fall| fall.1);
    let mut rolls = work.rolls;
    let jitter = [(); 2].map(|()| numbers::between(-1, 1, &mut rolls));
    let slope = numbers::between(1, 8, &mut rolls);
    let from = [i32::from(tree.x), i32::from(tree.y)];
    let to = [0, 1].map(|i| from[i] + 3 * way[i] + jitter[i]);
    for at in numbers::fall_line(from, to, slope) {
        // Stairs stay, so that no floor is cut off.
        let Some(p) = square(world, at).filter(|&p| !world.has_stairs(p)) else {
            continue;
        };
        if world.batter(p, FALL_FORCE, FALL_TRIES, &mut rolls) {
            world.noise(p, FALL_VOLUME, world.elapsed_moves);
        }
        world.lay_terrain(p, "t_trunk")?;
    }
    world.lay_terrain(tree, "t_stump")?;
    world.lose_support(tree, &mut rolls);
    work.rolls = rolls;
    exert(world, work);
    Ok(Finish {
        said: vec![Words::new(
            "나무를 베어 넘어뜨렸습니다.",
            "You finish chopping down a tree.",
        )],
        next: None,
    })
}

fn put(world: &mut World<'_>, at: Point, items: &[(&str, u32)], spawn: bool) -> Result<()> {
    let items: Vec<StartingItem> = items
        .iter()
        .filter(|&&(_, count)| count > 0)
        .map(|&(id, count)| StartingItem {
            id: id.into(),
            count,
            ..StartingItem::default()
        })
        .collect();
    world.place_overflowing(at, &items, spawn)?;
    Ok(())
}

/// BN `chop_logs_finish`. The ground becomes dirt, whatever lay under it.
fn split(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let Target::Square(at) = work.order.target else {
        bail!("a trunk lies on a square");
    };
    let trunk = lying_wood(world, at) == Some("t_trunk");
    let (logs, other) = if trunk {
        ([2, 3], ("stick_long", [0, 1]))
    } else {
        ([0, 2], ("splinter", [5, 15]))
    };
    let mut roll =
        |[low, high]: [i32; 2]| numbers::between(low, high, &mut work.rolls).unsigned_abs();
    let drops = [("log", roll(logs)), (other.0, roll(other.1))];
    put(world, at, &drops, false)?;
    world.lay_terrain(at, "t_dirt")?;
    exert(world, work);
    Ok(Finish {
        said: vec![Words::new(
            "나무를 다 쪼갰습니다.",
            "You finish chopping wood.",
        )],
        next: None,
    })
}

/// BN `chop_planks_finish`. No effort and no practice. Work from a BN save
/// has a square as its target, because BN has taken the log already.
fn saw(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let at = place(world, &work.order);
    let fabrication = hand(world, work.order.worker).fabrication;
    let cut = 2. + f64::from(fabrication) + work.rolls.normal_offset(1.);
    let made = numbers::planks(cut, &mut work.rolls);
    if let Target::Item(id) = work.order.target {
        world.dismiss_item(id);
    }
    put(
        world,
        at,
        &[("2x4", made.planks), ("splinter", made.scraps)],
        true,
    )?;
    let mut said = Vec::new();
    if made.planks > 0 {
        let n = made.planks;
        let s = if n == 1 { "" } else { "s" };
        said.push(Words::new(
            format!("판자 {n}개를 만들었습니다."),
            format!("You produce {n} plank{s}."),
        ));
    }
    if made.scraps > 0 {
        let n = made.scraps;
        let s = if n == 1 { "" } else { "s" };
        said.push(Words::new(
            format!("부서진 나무 {n}개가 나왔습니다."),
            format!("You produce {n} splinter{s}."),
        ));
    }
    if made.planks < 5 {
        said.push(Words::new(
            "나무를 많이 낭비했습니다.",
            "You waste a lot of the wood.",
        ));
    }
    Ok(Finish { said, next: None })
}

fn check(world: &World<'_>, work: &Work, kind: Kind) -> Result<()> {
    let order = &work.order;
    ensure!(
        order.answer == Default::default(),
        "unexpected answer of {}",
        work.job
    );
    ensure!(
        matches!(
            (kind, &order.target),
            (_, Target::Square(_)) | (Kind::Planks, Target::Item(_))
        ),
        "unexpected target of {}",
        work.job
    );
    ensure!(
        order.pick.is_empty()
            || kind == Kind::Tree && FALLS.iter().any(|fall| fall.0 == order.pick),
        "unexpected choice of {}",
        work.job
    );
    let minutes = world.taste_minutes(work.started)..=world.taste_minutes(world.elapsed_moves);
    ensure!(
        work.notes.is_null() || work.notes.as_u64().is_some_and(|m| minutes.contains(&m)),
        "impossible sound of {}",
        work.job
    );
    Ok(())
}

fn placement(saved: &SavedActivity<'_>) -> Result<Point> {
    (saved.absolute)(&saved.row["placement"]).context("the wood is not on this floor")
}

fn resumed(worker: Worker, at: Point, tool: Option<u64>) -> Resumed {
    Resumed {
        order: Order {
            worker,
            target: Target::Square(at),
            pick: String::new(),
            tool,
            answer: Default::default(),
        },
        notes: Value::Null,
    }
}

/// The tree, trunk or stump of BN, with the one tool that it saves. The
/// direction of a fall is not saved.
fn read_chop(_: &World<'_>, worker: Worker, saved: &SavedActivity<'_>) -> Result<Resumed> {
    let tool = saved.row["tools"]
        .as_array()
        .and_then(|tools| tools.first())
        .and_then(saved.item)
        .context("the axe of the work is unknown")?;
    Ok(resumed(worker, placement(saved)?, Some(tool)))
}

/// BN saves no tool for planks, so the engine takes one in reach.
fn read_planks(_: &World<'_>, worker: Worker, saved: &SavedActivity<'_>) -> Result<Resumed> {
    Ok(resumed(worker, placement(saved)?, None))
}
