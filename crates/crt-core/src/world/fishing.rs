//! Fishing with a rod and with a trap, as BN's `iuse::fishing_rod`,
//! `activity_handlers::fish_do_turn` and `iuse::fish_trap`. BN keeps no stock
//! of fish, so no water is ever fished out.
//!
//! Both are jobs of `worksite`. A rod is cast once for each second that its
//! work takes at the pace of the angler, and a set trap is kept by [`Traps`]. What is caught is a body without a life
//! of its own ([`CATCH`]).

mod odds;
mod traps;

pub(super) use traps::Traps;

use super::{
    items::has_flag,
    lifecycle::{BirthCause, Side},
    work::{
        Activity, Answer, Ask, Choice, Flow, Interruption, Job, Order, Pace, Plan, Resumed, Target,
        Tool, Words, Work, Worker,
    },
    World,
};
use crate::{gates, Catalog, Item, Map, Outcome, Point, SpawnKind, MOVES_PER_TURN};
use anyhow::{bail, ensure, Context, Result};
use odds::Rod;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const GROUP: &str = "GROUP_FISH";
const BAIT: &str = "fish_bait";
/// BN's `to_moves(5 hours)`.
const FISHING_MOVES: u32 = 1_800_000;
/// No pace of an activity is higher.
const MOST_PACE: u32 = 100_000;

pub(super) static CATCH: BirthCause = BirthCause {
    name: "catch",
    wave: gates::ANIMAL_FISHING,
    body_only: true,
    allows: |data, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && species(data).contains(&birth.kind.as_str())
    },
    shape: |fish, _| fish.loot.clear(),
};

pub(super) const FISH: Job = Job {
    vehicle: |_| None,
    id: "fish",
    wave: gates::ANIMAL_FISHING,
    name: ("낚시하기", "Fish"),
    activities: &[Activity {
        id: "ACT_FISH",
        read: |_, worker, saved| {
            let water = (saved.absolute)(&saved.row["placement"]);
            let rod = saved.row["tools"].get(0).and_then(saved.item);
            Ok(Resumed {
                order: Order {
                    worker,
                    target: Target::Square(water.context("the water is out of reach")?),
                    pick: String::new(),
                    tool: rod,
                    answer: Answer::None,
                },
                notes: Value::Null,
            })
        },
    }],
    tools: &[Tool::Action("FISH_ROD")],
    interruption: Interruption::Restart,
    choices: rod_choices,
    plan: rod_plan,
    ready: rod_ready,
    pace: |world, work| world.activity_pace("ACT_FISH", work.order.worker),
    start: rod_start,
    turn: rod_turn,
    finish: rod_finish,
    check: rod_check,
};

/// Why a carried fishing rod cannot be cast right now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FishingDenial {
    Mounted,
    Blind,
    NoWater,
    TooSmall,
}

/// Water fish-grade observation (`grade` in `1..=5`), matching BN `iuse::fishing_rod`.
pub fn fishing_grade_words(grade: u8) -> Words {
    grade_words(grade)
}

pub(super) const SET_TRAP: Job = Job {
    id: "set_fish_trap",
    wave: gates::ANIMAL_FISHING,
    name: ("통발 놓기", "Set a fish trap"),
    tools: &[Tool::Action("FISH_TRAP")],
    choices: trap_choices,
    plan: trap_plan,
    ready: trap_ready,
    finish: trap_finish,
    ..Job::PLAIN
};

/// What the job of a rod remembers.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    /// The grade of the water, looked at once a minute of the clock.
    grade: u8,
    /// The second of the calendar at the last look.
    seen: u64,
    /// Casts that were made.
    casts: u32,
    /// Moves of work that are not yet a cast.
    part: u32,
    /// The species that were caught, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fish: Vec<String>,
}

fn fishable(map: &Map<'_>, at: Point) -> bool {
    map.at(at).is_some_and(|cell| has_flag(cell, "FISHABLE"))
}

/// The grade of the water that the square belongs to.
fn grade_at(map: &Map<'_>, at: Point) -> u8 {
    odds::grade(odds::connected(
        (map.width(), map.height()),
        (at.x, at.y),
        |x, y| fishable(map, Point { x, y }),
    ))
}

/// The catch of one fish: every entry of the group counts once.
fn species(data: &Catalog) -> Vec<&str> {
    let mut species = data.groups.members(GROUP).unwrap_or_default();
    species.retain(|id| {
        data.spawn_enabled(SpawnKind::Monster, id)
            && data
                .monster_definition(id)
                .is_some_and(|def| def.hp > 0 && def.attack_cost > 0)
    });
    species
}

fn not_here() -> Words {
    Words::new("그곳에서는 물고기를 낚을 수 없다!", "You can't fish there!")
}

fn mounted() -> Words {
    Words::new(
        "탑승 중에는 할 수 없습니다.",
        "You cannot do that while mounted.",
    )
}

fn too_small() -> Words {
    Words::new(
        "물이 너무 좁아 아무것도 잡히지 않을 것입니다.",
        "You doubt you will catch anything here, best look elsewhere.",
    )
}

fn grade_words(grade: u8) -> Words {
    let (ko, en) = match grade {
        1 => (
            "많이 잡히지는 않겠지만 분명 조금은 있을 것입니다.",
            "You doubt you will catch too much here, but surely there's some.",
        ),
        2 => (
            "잡을 만한 것이 몇 마리 있을 것 같습니다.",
            "You think there might be a few things to catch here.",
        ),
        3 => (
            "적어도 한 마리는 보입니다. 괜찮은 자리입니다.",
            "You see at least one catch, should be a decent spot.",
        ),
        4 => (
            "벌써 여러 마리가 보입니다. 아주 좋은 자리입니다.",
            "You see several catches already, this should be a great spot.",
        ),
        _ => (
            "물고기가 엄청나게 많습니다. 더 좋은 자리는 없습니다.",
            "You see a massive number of catches here, this is as good as it gets.",
        ),
    };
    Words::new(ko, en)
}

impl World<'_> {
    /// A catch needs the records of bodies and of creature deaths, and fish.
    /// The data of a mission without spawn groups has none.
    pub(in crate::world) fn fishing_enabled(&self) -> bool {
        self.in_wave(gates::ANIMAL_FISHING)
            && self.death_blasts_enabled()
            && !species(self.map().catalog()).is_empty()
    }

    /// Best adjacent fishable water tile for a survivor's fishing rod, returning
    /// `(square, grade, grade_words)` or why casting is refused.
    pub fn fishing_rod_spot(&self) -> Result<(Point, u8, Words), FishingDenial> {
        if self.is_riding() {
            return Err(FishingDenial::Mounted);
        }
        if self.eyes_fail() {
            return Err(FishingDenial::Blind);
        }
        if !self.fishing_enabled() {
            return Err(FishingDenial::NoWater);
        }
        let water: Vec<Point> = Self::casting_squares(self.player)
            .filter(|&p| fishable(self.map(), p))
            .collect();
        let Some(&at) = water
            .iter()
            .find(|&&p| grade_at(self.map(), p) > 0)
            .or(water.first())
        else {
            return Err(FishingDenial::NoWater);
        };
        let grade = grade_at(self.map(), at);
        if grade == 0 {
            return Err(FishingDenial::TooSmall);
        }
        Ok((at, grade, grade_words(grade)))
    }

    fn has_action(&self, kind: Item, action: &str) -> bool {
        self.item_definition(kind).is_some_and(|item| {
            item.use_actions.contains(action)
                || item.uses.values().any(|used| used.action == action)
        })
    }

    fn is_fish_trap(&self, kind: Item) -> bool {
        self.has_action(kind, "FISH_TRAP")
    }

    /// Whether the physical id was ever given to an item of this game.
    fn item_was_issued(&self, id: u64) -> bool {
        (1..=self.items.last_id).contains(&id)
    }

    fn angler_at(&self, worker: Worker) -> Option<Point> {
        match worker {
            Worker::Survivor => Some(self.player),
            Worker::Resident(id) => self.npc(id).map(|npc| npc.position),
        }
    }

    fn angler_survival(&self, worker: Worker) -> u8 {
        match worker {
            Worker::Survivor => self.skill("survival"),
            Worker::Resident(id) if self.in_wave(gates::NPC_WORK) => {
                self.resident_skill(id, "survival")
            }
            Worker::Resident(_) => 0,
        }
    }

    /// The squares around `at` and its own, in BN's order.
    fn casting_squares(at: Point) -> impl Iterator<Item = Point> {
        (-1_i32..=1)
            .flat_map(|dy| (-1_i32..=1).map(move |dx| (dx, dy)))
            .filter_map(move |(dx, dy)| {
                Some(Point {
                    x: u16::try_from(i32::from(at.x) + dx).ok()?,
                    y: u16::try_from(i32::from(at.y) + dy).ok()?,
                })
            })
    }

    fn has_rod(&self, worker: Worker) -> bool {
        let Some(at) = self.angler_at(worker) else {
            return false;
        };
        let survivor = worker == Worker::Survivor;
        let near = |p: Point| p.x.abs_diff(at.x) <= 1 && p.y.abs_diff(at.y) <= 1;
        let lying = self.instances().any(|item| {
            item.position.map_or(survivor, near) && self.has_action(item.kind, "FISH_ROD")
        });
        let Worker::Resident(id) = worker else {
            return lying;
        };
        let gear = self.npc(id).and_then(|npc| npc.gear.as_ref());
        lying
            || gear.into_iter().flat_map(|gear| gear.ids()).any(|item| {
                self.cargo_item(item)
                    .is_some_and(|item| self.has_action(item.kind, "FISH_ROD"))
            })
    }

    /// Why this worker cannot fish into this square.
    fn cannot_fish(&self, worker: Worker, at: Point) -> Option<Words> {
        if worker == Worker::Survivor {
            if self.is_riding() {
                return Some(mounted());
            }
            // BN's `is_blind`: bile in the eyes does not stop an angler.
            if self.eyes_fail() {
                return Some(Words::new(
                    "앞이 보이지 않아 낚시할 수 없습니다.",
                    "You cannot fish while you are blind.",
                ));
            }
        }
        (!self.fishing_enabled() || !fishable(self.map(), at)).then(not_here)
    }
}

fn square(target: &Target) -> Option<Point> {
    match *target {
        Target::Square(at) => Some(at),
        _ => None,
    }
}

/// One line, for the first square around the angler that is worth a cast, else
/// for the first water, so that the reason can be read.
fn rod_choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    let chosen = || {
        let at = square(target)?;
        if !world.fishing_enabled() || !fishable(world.map(), at) || !world.has_rod(worker) {
            return None;
        }
        let water: Vec<Point> = World::casting_squares(world.angler_at(worker)?)
            .filter(|&p| fishable(world.map(), p))
            .collect();
        let best = water.iter().find(|&&p| grade_at(world.map(), p) > 0);
        (best.or(water.first()) == Some(&at)).then(Choice::default)
    };
    chosen().into_iter().collect()
}

fn rod_plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let at = square(&order.target).ok_or_else(not_here)?;
    if let Some(words) = world.cannot_fish(order.worker, at) {
        return Err(words);
    }
    match grade_at(world.map(), at) {
        0 => Err(too_small()),
        grade => Ok(Plan {
            moves: FISHING_MOVES,
            note: Some(grade_words(grade)),
        }),
    }
}

fn rod_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    let at = square(&work.order.target).ok_or_else(not_here)?;
    world.cannot_fish(work.order.worker, at).map_or(Ok(()), Err)
}

impl World<'_> {
    /// The second of the calendar at this time of the world.
    fn fishing_second(&self, moves: u64) -> u64 {
        self.senses.as_ref().map_or_else(
            || moves / u64::from(MOVES_PER_TURN),
            |senses| senses.calendar.seconds(moves),
        )
    }

    fn fishing_notes(&self, work: &Work, water: Point) -> Result<Notes> {
        Ok(match &work.notes {
            Value::Null => Notes {
                grade: grade_at(self.map(), water),
                seen: self.fishing_second(work.started),
                casts: 0,
                part: 0,
                fish: Vec::new(),
            },
            saved => serde_json::from_value(saved.clone())?,
        })
    }

    /// One cast of BN's `fish_do_turn`.
    fn cast_rod(&mut self, work: &mut Work, notes: &mut Notes) -> Result<()> {
        let worker = work.order.worker;
        let rod = work.order.tool.context("fishing needs a rod")?;
        let kind = self
            .instance(rod)
            .or_else(|| self.cargo_item(rod))
            .context("the rod is gone")?
            .kind;
        let flag = |flag: &str| {
            self.item_definition(kind)
                .is_some_and(|item| item.flags.contains(flag))
        };
        let rod = if flag("FISH_POOR") {
            Rod::Poor
        } else if flag("FISH_GOOD") {
            Rod::Good
        } else {
            Rod::Plain
        };
        notes.casts += 1;
        let survival = self.angler_survival(worker);
        if odds::cast(rod, survival, notes.grade, &mut work.rolls) {
            let species = species(self.map().catalog());
            ensure!(!species.is_empty(), "no fish in this data");
            let fish = species[work.rolls.below(species.len() as u64) as usize].to_owned();
            // The fish is landed where the angler stands.
            let at = self.angler_at(worker).context("the angler is gone")?;
            let zone = self.active_zone().to_owned();
            self.lay_body(&zone, &CATCH, &fish, at, self.elapsed_moves)?;
            notes.fish.push(fish);
        }
        Ok(())
    }
}

/// BN calls `fish_do_turn` once in a second of the game, and a second does as
/// much work as the pace says. So the seconds that these moves of work took are
/// counted, and each full one is a cast. `last` makes a cast of a started one.
fn fish_on(world: &mut World<'_>, work: &mut Work, moves: u32, last: bool) -> Result<Flow> {
    let water = square(&work.order.target).context("fishing on a square")?;
    let mut notes = world.fishing_notes(work, water)?;
    let now = world.fishing_second(world.elapsed_moves);
    if now / 60 != notes.seen / 60 {
        notes.grade = grade_at(world.map(), water);
    }
    if notes.grade == 0 {
        return Ok(Flow::Stop(Words::new(
            "지금 여기서 낚시하는건 아무 소용도 없다는걸 깨달아 그만둡니다.",
            "You realize fishing here at the moment is pointless, and stop.",
        )));
    }
    let (Pace::Worker(rate) | Pace::Fixed(rate)) =
        world.activity_pace("ACT_FISH", work.order.worker);
    let rate = rate.max(1);
    let due = notes.part + moves;
    let casts = due / rate + u32::from(last && due % rate > 0);
    notes.part = if last { 0 } else { due % rate };
    for _ in 0..casts {
        world.cast_rod(work, &mut notes)?;
    }
    // BN practises once for each hour of the clock.
    if now / 3600 != notes.seen / 3600 && work.order.worker == Worker::Survivor {
        let amount = 1 + work.rolls.below(3) as u32;
        world.practice("survival", amount, 99);
    }
    notes.seen = now;
    work.notes = serde_json::to_value(notes)?;
    Ok(Flow::Go)
}

fn rod_start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    if work.order.worker == Worker::Survivor {
        if let Some(water) = square(&work.order.target) {
            let grade = grade_at(world.map(), water);
            if grade > 0 {
                world.tell_news(super::WorldNews::FishingGrade(grade));
            }
        }
    }
    Ok(())
}

fn rod_turn(world: &mut World<'_>, work: &mut Work) -> Result<Flow> {
    fish_on(world, work, 100, false)
}

fn rod_finish(world: &mut World<'_>, work: &mut Work) -> Result<super::work::Finish> {
    // The last second of BN can be a part of one.
    if !work.notes.is_null() {
        fish_on(world, work, 0, true)?;
    }
    let mut said = vec![Words::new("낚시를 마쳤습니다.", "You finish fishing.")];
    if !work.notes.is_null() {
        let notes: Notes = serde_json::from_value(work.notes.clone())?;
        let data = world.map().catalog();
        let names: Vec<&str> = notes
            .fish
            .iter()
            .filter_map(|id| data.monster_definition(id))
            .map(|def| def.name.as_str())
            .collect();
        if !names.is_empty() {
            let names = names.join(", ");
            said.push(Words::new(
                format!("낚은 것: {names}"),
                format!("You caught: {names}."),
            ));
        } else {
            said.push(Words::new(
                "아무것도 낚지 못했습니다.",
                "You didn't catch anything.",
            ));
        }
        said.push(grade_words(notes.grade));
    }
    Ok(super::work::Finish { said, next: None })
}

fn rod_check(world: &World<'_>, work: &Work) -> Result<()> {
    ensure!(square(&work.order.target).is_some(), "fishing on a square");
    ensure!(work.order.pick.is_empty(), "unknown choice of fishing");
    if work.notes.is_null() {
        return Ok(());
    }
    let notes: Notes = serde_json::from_value(work.notes.clone())?;
    let species = species(world.map().catalog());
    ensure!(
        (1..=5).contains(&notes.grade)
            && notes.casts <= work.worked
            && notes.fish.len() as u64 <= u64::from(notes.casts)
            && notes.part < MOST_PACE
            && notes.seen <= world.fishing_second(world.elapsed_moves)
            && notes.fish.iter().all(|id| species.contains(&id.as_str())),
        "invalid notes of fishing"
    );
    Ok(())
}

/// The bait in a trap and what can be added to it.
struct Bait {
    loaded: u32,
    /// Loose bait that the survivor carries, stack by stack.
    loose: Vec<(u64, u32)>,
    /// The most that the trap can hold now.
    most: u32,
}

impl World<'_> {
    fn bait_for(&self, trap: u64) -> Option<Bait> {
        let item = self.instance(trap)?;
        let capacity = self.item_definition(item.kind)?.tool_capacity;
        let loaded = self.tool_charges(trap).unwrap_or(0);
        let mut loose: Vec<(u64, u32)> = self
            .instances()
            .filter(|i| i.position.is_none() && self.item_id(i.kind) == BAIT)
            .map(|i| (i.id, u32::from(self.pack_charges(i.id).unwrap_or(i.count))))
            .collect();
        loose.sort_unstable();
        let carried = loose.iter().map(|&(_, n)| n).sum::<u32>();
        let most = capacity.min(loaded.saturating_add(carried)).max(loaded);
        Some(Bait {
            loaded,
            loose,
            most,
        })
    }

    fn carried_trap(&self, id: u64) -> bool {
        self.instance(id)
            .is_some_and(|item| item.position.is_none() && self.is_fish_trap(item.kind))
    }

    /// Why no trap can be set into this square by the survivor.
    fn cannot_trap(&self, at: Point) -> Option<Words> {
        if self.is_riding() {
            return Some(mounted());
        }
        if self.oxygen().is_some() {
            return Some(Words::new(
                "수중에서는 할 수 없습니다.",
                "You can't do that while underwater.",
            ));
        }
        if !self.fishing_enabled() || !fishable(self.map(), at) || !self.can_drop_at(at) {
            return Some(not_here());
        }
        None
    }
}

fn no_bait() -> Words {
    Words::new(
        "물고기는 미끼도 없는데 낚일 만큼 멍청하지 않습니다.",
        "Fish are not foolish enough to go in here without bait.",
    )
}

fn carry_first() -> Words {
    Words::new("통발을 먼저 집어야 합니다.", "Pick the trap up first.")
}

/// The bait that shall be in the trap: the answer, and all there is before the
/// question. Nothing is taken out.
fn wanted(answer: &Answer, bait: &Bait) -> u32 {
    let asked = match *answer {
        Answer::Amount(n) => u32::try_from(n).unwrap_or(u32::MAX),
        _ => bait.most,
    };
    asked.clamp(bait.loaded, bait.most)
}

fn trap_choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    let water = square(target).is_some_and(|at| fishable(world.map(), at));
    if worker != Worker::Survivor || !world.fishing_enabled() || !water {
        return Vec::new();
    }
    let traps = world.instances().filter(|i| world.carried_trap(i.id));
    let most = traps.filter_map(|i| world.bait_for(i.id)).map(|b| b.most);
    let Some(most) = most.max() else {
        return Vec::new();
    };
    vec![Choice {
        ask: match most {
            0 => Ask::Nothing,
            most => Ask::Amount { most: most.into() },
        },
        ..Choice::default()
    }]
}

fn trap_plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let at = square(&order.target).ok_or_else(not_here)?;
    if let Some(words) = world.cannot_trap(at) {
        return Err(words);
    }
    let trap = order.tool.filter(|&id| world.carried_trap(id));
    let trap = trap.ok_or_else(carry_first)?;
    let bait = world.bait_for(trap).ok_or_else(carry_first)?;
    let inside = wanted(&order.answer, &bait);
    if inside == 0 {
        return Err(no_bait());
    }
    let grade = grade_at(world.map(), at);
    if grade == 0 {
        return Err(too_small());
    }
    // BN loads a trap like any tool: 100 moves and the handling of the bait.
    let added = inside - bait.loaded;
    let moves = bait
        .loose
        .first()
        .filter(|_| added > 0)
        .map_or(0, |&(id, _)| {
            let kind = world.instance(id).expect("carried bait").kind;
            100 + world.round_handling(kind, u16::try_from(added).unwrap_or(u16::MAX))
        });
    let survival = world.angler_survival(order.worker);
    let capacity = world
        .instance(trap)
        .and_then(|i| world.item_definition(i.kind))
        .map_or(0, |def| def.tool_capacity);
    let note = if odds::trap_score(grade, inside, survival) < 0 {
        Words::new(
            "지금의 생존 기술과 이 미끼로는 아무것도 잡지 못합니다.",
            "With your survival skill and this much bait, you will never catch a fish here.",
        )
    } else {
        Words::new(
            format!("미끼 {inside}/{capacity}, 약 3시간"),
            format!("bait {inside}/{capacity}, about 3 hours"),
        )
    };
    Ok(Plan {
        moves,
        note: Some(note),
    })
}

fn trap_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    trap_plan(world, &work.order).map(drop)
}

fn trap_finish(world: &mut World<'_>, work: &mut Work) -> Result<super::work::Finish> {
    let at = square(&work.order.target).context("a trap goes into a square")?;
    let trap = work.order.tool.context("no trap")?;
    let bait = world.bait_for(trap).context("no trap")?;
    let inside = wanted(&work.order.answer, &bait);
    ensure!(inside > 0, "no bait");
    let mut added = inside - bait.loaded;
    for (id, count) in bait.loose {
        let taken = added.min(count);
        if taken > 0 {
            world.spend_carried(id, u16::try_from(taken)?);
            added -= taken;
        }
    }
    world.isolate_item(trap);
    let Outcome::Dropped(_) = world.drop_item(trap, 1, at) else {
        bail!("the trap cannot be put there");
    };
    let zone = world.active_zone().to_owned();
    world.set_floor_charges(&zone, trap, inside);
    world.set_fish_trap(trap, at);
    Ok(super::work::Finish {
        said: vec![Words::new(
            "통발을 설치했습니다. 세 시간쯤 지나면 물고기가 잡혀있을지도 모릅니다.",
            "You place the fish trap, in three hours or so you may catch some fish.",
        )],
        next: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Wave};
    use std::collections::BTreeMap;

    /// A bank and a water, with the records that bodies need.
    fn shore() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let cell = |id| Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 2, 1, vec![cell("t_dirt"), cell("t_water_dp")]);
        let mut world = World::new(map, Point { x: 0, y: 0 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_lifecycle(3).unwrap();
        world.enable_death_effects().unwrap();
        world.enable_death_spawns().unwrap();
        world.enable_death_blasts().unwrap();
        world
    }

    /// Why: acceptance line 4, a catch is a species of GROUP_FISH with BN's
    /// weights, and a save must load each one of them. How: the names of the
    /// group by their number of entries, then a body of every species on one
    /// square, a save and a load into a fresh start.
    #[test]
    fn every_fish_of_the_group_can_be_caught_and_loaded() {
        let mut world = shore();
        let species = species(world.map.catalog());
        let mut count = BTreeMap::new();
        for &id in &species {
            *count.entry(id).or_insert(0) += 1;
        }
        assert_eq!((species.len(), count.len()), (79, 40));
        assert_eq!(count["mon_fish_whitefish"], 3);
        assert_eq!(count["mon_fish_blinky"], 1);
        assert_eq!(count["mon_dragonfly_naiad"], 1);
        assert_eq!(count.values().filter(|&&n| n == 2).count(), 37);
        let at = Point { x: 0, y: 0 };
        for &id in count.keys() {
            world.lay_body("valley", &CATCH, id, at, 0).unwrap();
        }
        assert_eq!(world.corpses().count(), 40);
        assert_eq!((world.zombies.len(), world.kills), (0, 0));
        let saved = serde_json::to_string(&world.snapshot().unwrap()).unwrap();
        let mut loaded = shore();
        loaded
            .restore_snapshot(&serde_json::from_str(&saved).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            serde_json::to_string(&loaded.snapshot().unwrap()).unwrap(),
            saved
        );
    }

    /// Why: BN's `is_blind` leaves bile out, so a boomer does not stop an
    /// angler. How: goo in the eyes, then ask whether the water can be fished.
    #[test]
    fn bile_in_the_eyes_does_not_stop_an_angler() {
        let mut world = shore();
        let survivor = crate::Survivor::new(world.map.catalog());
        world.set_survivor(survivor).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_monster_tactics().unwrap();
        world.enable_advanced_tactics().unwrap();
        world.enable_combat_effects().unwrap();
        world.inflict(crate::CombatCondition::Blinded, 0, 60);
        assert!(world.bile_blinded());
        let refused = world.cannot_fish(Worker::Survivor, Point { x: 1, y: 0 });
        assert!(refused.is_none(), "{refused:?}");
    }

    /// Why: a BN save can hold ACT_FISH, whose square is `placement` and whose
    /// rod is the first of `tools`. How: read such a row, and one whose water is
    /// out of reach.
    #[test]
    fn the_activity_of_bn_names_the_water_and_the_rod() {
        let world = shore();
        let mut row = serde_json::json!({"placement":[1,0,0],"tools":[{"item":1}]});
        let read = |row: &Value| {
            let saved = crate::world::work::SavedActivity {
                row,
                absolute: &|at| {
                    (*at == serde_json::json!([1, 0, 0])).then_some(Point { x: 1, y: 0 })
                },
                bubble: &|_| None,
                item: &|_| Some(7),
            };
            (FISH.activities[0].read)(&world, Worker::Survivor, &saved)
        };
        let resumed = read(&row).unwrap();
        assert_eq!(resumed.order.target, Target::Square(Point { x: 1, y: 0 }));
        assert_eq!(resumed.order.tool, Some(7));
        assert_eq!(resumed.notes, Value::Null);
        row["placement"] = serde_json::json!([9, 9, 0]);
        assert!(read(&row).is_err());
    }
}
