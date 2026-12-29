//! Millstones (`iexamine::quern_examine`, `mill_activate`, `mill_finalize`) and
//! the parts that smoking racks share with them.
//!
//! The load is made of real items on the square of the furniture, which is
//! SEALED, so only these jobs move it. The state keeps the start of each run
//! alone. BN ends a run six hours later, without a visit, so
//! [`Subsystem::pass`] does it for the floor of the survivor. Another floor
//! gets its products on the next visit, with the age that they would have.

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

use crate::work::{Answer, Ask, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker};
use crate::world::{features::subsystem::Subsystem, gates, World};
use crate::{Item, Outcome, Point, MOVES_PER_TURN};

/// BN `milling_time` and the life of `fake_smoke_plume`.
pub(super) const RUN_SECONDS: u64 = 6 * 3600;
/// BN `sm_rack::MAX_FOOD_VOLUME_MILLING`.
const MILL_ML: u64 = 100_000;
const SECOND: u64 = MOVES_PER_TURN as u64;

/// The furniture that runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Device {
    WindMill,
    WaterMill,
    Rack,
    MetalRack,
}

impl Device {
    const ALL: [Self; 4] = [Self::WindMill, Self::WaterMill, Self::Rack, Self::MetalRack];

    pub(super) const fn furniture(self, running: bool) -> &'static str {
        match (self, running) {
            (Self::WindMill, false) => "f_wind_mill",
            (Self::WindMill, true) => "f_wind_mill_active",
            (Self::WaterMill, false) => "f_water_mill",
            (Self::WaterMill, true) => "f_water_mill_active",
            (Self::Rack, false) => "f_smoking_rack",
            (Self::Rack, true) => "f_smoking_rack_active",
            (Self::MetalRack, false) => "f_metal_smoking_rack",
            (Self::MetalRack, true) => "f_metal_smoking_rack_active",
        }
    }

    pub(super) const fn mills(self) -> bool {
        matches!(self, Self::WindMill | Self::WaterMill)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    zone: String,
    at: Point,
    device: Device,
    /// Elapsed moves when the brake came off or the fire was lit.
    started_at: u64,
    /// Moves of the run that BN had done before an import.
    #[serde(default, skip_serializing_if = "none_done")]
    done: u64,
}

fn none_done(done: &u64) -> bool {
    *done == 0
}

impl Run {
    fn end(&self) -> u64 {
        let left = (RUN_SECONDS * SECOND).saturating_sub(self.done);
        self.started_at.saturating_add(left)
    }

    fn key(&self) -> (&str, u32, u32) {
        (&self.zone, self.at.y.into(), self.at.x.into())
    }
}

/// Runs in progress, sorted by floor and square.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Timers {
    runs: Vec<Run>,
}

impl Subsystem for Timers {
    fn wave() -> u16 {
        gates::ITEMS_FERMENTERS_MILL
    }

    fn pass(world: &mut World<'_>, _start: u64) {
        let Some(timers) = world.features.mill_smoker.as_deref() else {
            return;
        };
        let zone = world.active_zone();
        let here: Vec<Run> = timers
            .runs
            .iter()
            .filter(|run| run.zone == zone)
            .cloned()
            .collect();
        for run in here {
            // A smashed or braked device has lost its run.
            if found(world, run.at) != Some((run.device, true)) {
                world.end_run(run.at);
            } else if world.elapsed_moves >= run.end() {
                if run.device.mills() {
                    grind(world, &run);
                } else {
                    super::smoker::finish_smoking(world, &run.at, run.started_at, run.end());
                }
                set_furniture(world, run.at, run.device.furniture(false));
                world.end_run(run.at);
            }
        }
    }

    fn due(&self) -> Option<u64> {
        self.runs.iter().map(Run::end).min()
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.runs.is_empty(), "empty mill and rack state");
        for run in &self.runs {
            ensure!(
                !run.zone.is_empty()
                    && run.started_at <= world.elapsed_moves
                    && (run.zone != world.active_zone() || world.map().at(run.at).is_some()),
                "invalid mill or rack run"
            );
        }
        ensure!(
            self.runs.windows(2).all(|w| w[0].key() < w[1].key()),
            "unsorted or duplicate mill and rack runs"
        );
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn begin_run(&mut self, at: Point, device: Device) {
        self.end_run(at);
        let run = Run {
            zone: self.active_zone().to_owned(),
            at,
            device,
            started_at: self.elapsed_moves,
            done: 0,
        };
        let timers = self
            .features
            .mill_smoker
            .get_or_insert_with(Default::default);
        timers.runs.push(run);
        timers.runs.sort_by(|a, b| a.key().cmp(&b.key()));
    }

    /// Go on with the runs of an import: square and seconds since BN's start.
    pub(in crate::world) fn resume_runs(&mut self, saved: &[(Point, i64)]) {
        for &(at, age) in saved {
            // BN destroys the marker of a device that is not running.
            let Some((device, true)) = found(self, at) else {
                continue;
            };
            let Ok(age) = u64::try_from(age) else {
                continue;
            };
            self.begin_run(at, device);
            let done = age.saturating_mul(SECOND);
            let zone = self.active_zone().to_owned();
            if let Some(timers) = self.features.mill_smoker.as_deref_mut() {
                for run in &mut timers.runs {
                    if run.zone == zone && run.at == at {
                        run.done = done;
                    }
                }
            }
        }
    }

    pub(super) fn end_run(&mut self, at: Point) {
        let zone = self.active_zone().to_owned();
        if let Some(timers) = self.features.mill_smoker.as_deref_mut() {
            timers.runs.retain(|run| run.zone != zone || run.at != at);
            if timers.runs.is_empty() {
                self.features.mill_smoker = None;
            }
        }
    }

    fn run_seconds_left(&self, at: Point) -> Option<u64> {
        let zone = self.active_zone();
        let runs = &self.features.mill_smoker.as_deref()?.runs;
        let run = runs.iter().find(|run| run.zone == zone && run.at == at)?;
        Some(run.end().saturating_sub(self.elapsed_moves) / SECOND)
    }
}

/// The device on `at` and whether it runs.
pub(super) fn found(world: &World<'_>, at: Point) -> Option<(Device, bool)> {
    let id = &world.map().at(at)?.furniture?.id;
    Device::ALL.into_iter().find_map(|device| {
        [false, true]
            .into_iter()
            .find(|&running| device.furniture(running) == id)
            .map(|running| (device, running))
    })
}

/// The device of an order: next to the survivor, who is on foot.
pub(super) fn device_of(
    world: &World<'_>,
    worker: Worker,
    target: &Target,
) -> Option<(Point, Device, bool)> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let near = world.player().x.abs_diff(at.x) <= 1 && world.player().y.abs_diff(at.y) <= 1;
    if !near || world.is_riding() {
        return None;
    }
    found(world, at).map(|(device, running)| (at, device, running))
}

pub(super) fn no_device() -> Words {
    Words::new("지금은 할 수 없습니다.", "You cannot do that now.")
}

pub(super) fn set_furniture(world: &mut World<'_>, at: Point, id: &str) {
    let Some(mut cell) = world.map.at(at) else {
        return;
    };
    cell.furniture = world.map.catalog().furniture(id);
    world.edit_site(at, cell);
}

/// The items on the square of a device, with their charges.
pub(super) fn stock(world: &World<'_>, at: Point) -> Vec<(u64, Item, u32)> {
    let items = world.instances().filter(|it| it.position == Some(at));
    items
        .map(|it| (it.id, it.kind, world.item_units(it.id)))
        .collect()
}

pub(super) fn volume(world: &World<'_>, kind: Item, charges: u32) -> u64 {
    world.item_definition(kind).map_or(0, |def| {
        def.volume_for(u16::try_from(charges).unwrap_or(u16::MAX))
    })
}

pub(super) fn name(world: &World<'_>, kind: Item) -> String {
    let def = world.item_definition(kind);
    def.map_or_else(|| world.item_id(kind).to_owned(), |def| def.name.clone())
}

/// Carried items that a load can take: not in use, not a favourite and, as
/// BN's `is_non_rotten_crafting_component`, not rotten.
pub(super) fn carried(world: &World<'_>) -> Vec<(u64, Item, u32)> {
    let items = world.instances().filter(|it| {
        it.position.is_none()
            && !it.equipped
            && !world.item_favorite(it.id)
            && !world.food_for_npc(it.id).is_some_and(|f| {
                f.stats.spoils_seconds > 0 && f.age_seconds > f.stats.spoils_seconds
            })
    });
    items
        .map(|it| (it.id, it.kind, world.item_units(it.id)))
        .collect()
}

pub(super) fn carried_charges(world: &World<'_>, kind: Item) -> u64 {
    let same = carried(world).into_iter().filter(|&(_, k, _)| k == kind);
    same.map(|(_, _, n)| u64::from(n)).sum()
}

/// BN counts the room for `amount` charges with the volume of the type, which
/// for a pack is that of a whole stack.
pub(super) fn room_for(world: &World<'_>, kind: Item, free_ml: u64) -> u64 {
    let ml = world
        .item_definition(kind)
        .map_or(0, |def| u64::try_from(def.volume_ml).unwrap_or(0));
    free_ml.checked_div(ml).unwrap_or(u64::MAX)
}

/// Put `amount` carried charges of one type on the square.
pub(super) fn put_in(world: &mut World<'_>, at: Point, kind: Item, mut amount: u64) -> Result<()> {
    for (mut id, held, units) in carried(world) {
        if held != kind || amount == 0 {
            continue;
        }
        let take = u64::from(units).min(amount);
        if take < u64::from(units) {
            id = world.divide_pack(id, u32::try_from(take)?)?;
        }
        let count = world.instance(id).map_or(1, |it| it.count);
        ensure!(
            matches!(
                world.place_carried_and_leave(id, count, at),
                Outcome::Dropped(_)
            ),
            "cannot load this item"
        );
        amount -= take;
    }
    Ok(())
}

/// BN `add_item_or_charges` on the square of the survivor.
pub(super) fn take_out(
    world: &mut World<'_>,
    at: Point,
    wanted: impl Fn(&World<'_>, Item) -> bool,
) {
    let to = world.player();
    for (id, kind, _) in stock(world, at) {
        if wanted(world, kind) {
            world.move_blast_item(id, to);
        }
    }
}

/// Replace an item of the load by `charges` of `into`. Its rot keeps its share
/// of the shelf life, without the hours in the device, and the product ages
/// from the end of the run. An item that cannot be made stays.
pub(super) fn transform(
    world: &mut World<'_>,
    at: Point,
    id: u64,
    into: &str,
    charges: u32,
    (start, end): (u64, u64),
) {
    let catalog = world.map.catalog();
    let Some(made) = catalog.item_kind(into) else {
        return;
    };
    if charges == 0 {
        return;
    }
    let shelf = catalog.food_stats(made).map_or(0, |s| s.spoils_seconds);
    let then = world.food_for_npc(id).map_or(0, |food| {
        if food.stats.spoils_seconds == 0 {
            return 0;
        }
        let idle = world.elapsed_moves.saturating_sub(start) / SECOND;
        let age = food.age_seconds.saturating_sub(idle);
        (u128::from(age) * u128::from(shelf) / u128::from(food.stats.spoils_seconds)) as u64
    });
    let since = world.elapsed_moves.saturating_sub(end) / SECOND;
    let age = if world.needs.is_some() && shelf > 0 {
        then.saturating_add(since)
    } else {
        0
    };
    let mut left = charges;
    let mut out = Vec::new();
    while left > 0 {
        let n = left.min(u32::from(u16::MAX));
        if world
            .make_aged_product(into, n, at, None, age, &mut out)
            .is_err()
        {
            break;
        }
        left -= n;
    }
    if left < charges {
        world.dismiss_item(id);
    }
}

fn milling(world: &World<'_>, kind: Item) -> Option<(String, u32)> {
    let def = world.item_definition(kind)?;
    def.processed.as_ref()?.milling.clone()
}

fn grind(world: &mut World<'_>, run: &Run) {
    for (id, kind, units) in stock(world, run.at) {
        if let Some((into, rate)) = milling(world, kind) {
            let charges = units.saturating_mul(rate);
            transform(
                world,
                run.at,
                id,
                &into,
                charges,
                (run.started_at, run.end()),
            );
        }
    }
}

/// BN refuses to examine a mill that has no power to turn.
fn powered(world: &World<'_>, at: Point, device: Device) -> Result<(), Words> {
    match device {
        Device::WaterMill => {
            let flows = world.map().at(at).is_some_and(|cell| {
                cell.terrain.flags.contains("CURRENT") && !cell.terrain.flags.contains("DEEP_WATER")
            });
            if !flows {
                return Err(Words::new(
                    "물레방아는 흐르는 얕은 물 위에 있어야 작동할 수 있습니다.",
                    "The water mill needs to be over shallow flowing water to work.",
                ));
            }
        }
        Device::WindMill if world.sheltered(at) => {
            return Err(Words::new(
                "풍차 방아는 바람이 부는 야외에 있어야 작동할 수 있습니다.",
                "The wind mill needs to be outside in the wind to work.",
            ));
        }
        _ => {}
    }
    Ok(())
}

fn mill_of(world: &World<'_>, worker: Worker, target: &Target) -> Option<(Point, Device, bool)> {
    device_of(world, worker, target).filter(|(_, device, _)| device.mills())
}

/// The mill of an order, running or not as asked.
fn mill(world: &World<'_>, order: &Order, running: bool) -> Result<(Point, Device), Words> {
    let (at, device, turns) = mill_of(world, order.worker, &order.target).ok_or_else(no_device)?;
    powered(world, at, device)?;
    if turns != running {
        return Err(no_device());
    }
    Ok((at, device))
}

/// The one choice of a job without a pick.
pub(super) fn only() -> Vec<Choice> {
    vec![Choice::default()]
}

pub(super) fn plain(work: &Work) -> Result<()> {
    ensure!(
        work.notes.is_null()
            && work.order.pick.is_empty()
            && work.order.answer == Answer::None
            && matches!(work.order.target, Target::Square(_)),
        "impossible record of {}",
        work.job
    );
    Ok(())
}

pub(super) fn said(words: Words) -> Result<Finish> {
    Ok(Finish {
        said: vec![words],
        next: None,
    })
}

pub(super) fn moves(moves: u32) -> Result<Plan, Words> {
    Ok(Plan { moves, note: None })
}

pub(super) fn square(order: &Order) -> Result<Point> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => bail!("furniture stands on a square"),
    }
}

/// The content of a device and the time that is left.
pub(super) fn report(world: &World<'_>, at: Point) -> Words {
    let list: Vec<String> = stock(world, at)
        .into_iter()
        .map(|(_, kind, n)| format!("{} ({n})", name(world, kind)))
        .collect();
    let (mut ko, mut en) = if list.is_empty() {
        ("비어 있습니다.".to_owned(), "It is empty.".to_owned())
    } else {
        let list = list.join(", ");
        (format!("내용물: {list}"), format!("Inside: {list}"))
    };
    if let Some(left) = world.run_seconds_left(at) {
        let minutes = left.div_ceil(60);
        ko.push_str(&format!(" 남은 시간 {minutes}분."));
        en.push_str(&format!(" {minutes} minutes left."));
    }
    Words::new(ko, en)
}

/// The choices of a load: one for each carried type that `takes` accepts.
pub(super) fn loads(
    world: &World<'_>,
    free_ml: u64,
    takes: impl Fn(&World<'_>, Item) -> bool,
) -> Vec<Choice> {
    let mut kinds: Vec<Item> = Vec::new();
    for (_, kind, _) in carried(world) {
        if !kinds.contains(&kind) && takes(world, kind) {
            kinds.push(kind);
        }
    }
    kinds
        .into_iter()
        .map(|kind| {
            let name = name(world, kind);
            Choice {
                pick: world.item_id(kind).to_owned(),
                label: Some(Words::new(name.clone(), name)),
                ask: Ask::Amount {
                    most: carried_charges(world, kind)
                        .min(room_for(world, kind, free_ml))
                        .max(1),
                },
            }
        })
        .collect()
}

/// The type and the amount of a load. Without an answer, one has to fit.
pub(super) fn load_of(
    world: &World<'_>,
    order: &Order,
    free_ml: u64,
) -> Result<(Item, u64), Words> {
    let kind = world.map().catalog().item_kind(&order.pick);
    let kind = kind.ok_or_else(no_device)?;
    let have = carried_charges(world, kind);
    if have == 0 {
        return Err(Words::new("가진 것이 없습니다.", "You don't have that."));
    }
    let fits = room_for(world, kind, free_ml);
    let amount = match order.answer {
        Answer::Amount(n) => n,
        _ => 1,
    };
    if amount == 0 || amount > have {
        return Err(Words::new(
            "그렇게 많이 갖고 있지 않습니다.",
            "You don't have that many.",
        ));
    }
    if amount > fits {
        return Err(Words::new(
            "그렇게 많이 넣을 수 없습니다.",
            "You can't place that many.",
        ));
    }
    Ok((kind, amount))
}

pub(super) fn loaded(world: &World<'_>, kind: Item, amount: u64) -> Result<Finish> {
    let name = name(world, kind);
    said(Words::new(
        format!("{name} {amount}개를 넣었습니다."),
        format!("You carefully place {amount} {name}."),
    ))
}

pub(super) fn check_load(work: &Work) -> Result<()> {
    ensure!(
        work.notes.is_null()
            && !work.order.pick.is_empty()
            && matches!(work.order.answer, Answer::None | Answer::Amount(1..))
            && matches!(work.order.target, Target::Square(_)),
        "impossible record of {}",
        work.job
    );
    Ok(())
}

pub(super) fn mill_free(world: &World<'_>, at: Point) -> u64 {
    let used = stock(world, at)
        .into_iter()
        .map(|(_, kind, n)| volume(world, kind, n))
        .sum();
    MILL_ML.saturating_sub(used)
}

pub(in crate::world::settlement) const INSPECT: Job = Job {
    id: "mill_inspect",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("방아 살펴보기", "Inspect mill"),
    choices: |world, worker, target| {
        mill_of(world, worker, target).map_or_else(Vec::new, |_| only())
    },
    plan: |world, order| {
        let (at, device, _) = mill_of(world, order.worker, &order.target).ok_or_else(no_device)?;
        powered(world, at, device)?;
        moves(0)
    },
    finish: |world, work| said(report(world, square(&work.order)?)),
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const LOAD: Job = Job {
    id: "mill_load",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("방아에 넣기", "Load mill"),
    choices: |world, worker, target| match mill_of(world, worker, target) {
        Some((at, _, false)) => loads(world, mill_free(world, at), |world, kind| {
            milling(world, kind).is_some()
        }),
        _ => Vec::new(),
    },
    plan: |world, order| {
        let (at, _) = mill(world, order, false)?;
        let (kind, _) = load_of(world, order, mill_free(world, at))?;
        if milling(world, kind).is_none() {
            return Err(Words::new(
                "갈 수 없는 물품입니다.",
                "That can't be milled.",
            ));
        }
        moves(100)
    },
    finish: |world, work| {
        let (at, _) = mill(world, &work.order, false)?;
        let (kind, amount) = load_of(world, &work.order, mill_free(world, at))?;
        put_in(world, at, kind, amount)?;
        loaded(world, kind, amount)
    },
    check: |_, work| check_load(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const START: Job = Job {
    id: "mill_start",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("제동 풀고 갈기", "Remove brake and mill"),
    choices: |world, worker, target| match mill_of(world, worker, target) {
        Some((_, _, false)) => only(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        let (at, _) = mill(world, order, false)?;
        let load = stock(world, at);
        if load.is_empty() {
            return Err(Words::new("방아가 비어 있습니다.", "This mill is empty."));
        }
        let millable = load.iter().all(|&(_, k, _)| milling(world, k).is_some());
        let used: u64 = load.iter().map(|&(_, k, n)| volume(world, k, n)).sum();
        if millable && used > MILL_ML {
            return Err(Words::new(
                "방아에 너무 많이 들어 있습니다.",
                "This mill is overloaded and can't turn.",
            ));
        }
        moves(0)
    },
    finish: |world, work| {
        let (at, device) = mill(world, &work.order, false)?;
        // BN takes out the first thing that it cannot mill and stops.
        let wrong = stock(world, at)
            .into_iter()
            .find(|&(_, kind, _)| milling(world, kind).is_none());
        if let Some((id, kind, _)) = wrong {
            let name = name(world, kind);
            let to = world.player();
            world.move_blast_item(id, to);
            return said(Words::new(
                format!("갈 수 없는 {name}을(를) 꺼냈습니다."),
                format!("You remove the {name}, which can't be milled."),
            ));
        }
        set_furniture(world, at, device.furniture(true));
        world.begin_run(at, device);
        said(Words::new(
            "방아가 천천히 돌기 시작합니다.",
            "The millstone slowly starts to turn.",
        ))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const UNLOAD: Job = Job {
    id: "mill_unload",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("방아에서 내용물 제거", "Remove products from mill"),
    choices: |world, worker, target| match mill_of(world, worker, target) {
        Some((at, _, false)) if !stock(world, at).is_empty() => only(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        let (at, _) = mill(world, order, false)?;
        if stock(world, at).is_empty() {
            return Err(Words::new("방아가 비어 있습니다.", "This mill is empty."));
        }
        moves(100)
    },
    finish: |world, work| {
        let (at, _) = mill(world, &work.order, false)?;
        take_out(world, at, |_, _| true);
        said(Words::new("방아에서 꺼냈습니다.", "You empty the mill."))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const BRAKE: Job = Job {
    id: "mill_brake",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("방아에 고정대 끼우기", "Apply brake to mill"),
    choices: |world, worker, target| match mill_of(world, worker, target) {
        Some((_, _, true)) => only(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        mill(world, order, true)?;
        moves(0)
    },
    finish: |world, work| {
        let (at, device) = mill(world, &work.order, true)?;
        set_furniture(world, at, device.furniture(false));
        world.end_run(at);
        said(Words::new(
            "방아질을 멈춥니다.",
            "You stop the milling process.",
        ))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Wave};
    use std::path::Path;

    pub(in super::super) const AT: Point = Point { x: 2, y: 1 };

    fn data() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    /// Open ground with `furniture` east of the survivor.
    pub(in super::super) fn yard(furniture: &str, wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(
            // Open sky for the wind mill, a floor under the sleeper's feet.
            serde_json::json!({
                "rows": ["...", "..g", "..."],
                "fill_ter": "t_floor",
                "terrain": {"g": "t_grass"},
            }),
        )
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        let calendar = Calendar::new(0, 8, 91).unwrap();
        w.enable_environment(calendar, 7).unwrap();
        w.enable_settlement(calendar).unwrap();
        if !furniture.is_empty() {
            set_furniture(&mut w, AT, furniture);
        }
        w
    }

    /// One thing, or packs of the catalog size that hold `charges`.
    pub(in super::super) fn give(w: &mut World<'_>, id: &str, charges: u16) -> u64 {
        let kind = data().item_kind(id).unwrap();
        let def = data().item_definition(id).unwrap();
        if !def.count_by_charges {
            return w.insert_items(kind, 1, None).unwrap();
        }
        let size = def.default_charges.max(1);
        let packs = charges.div_ceil(size);
        let first = w.insert_items(kind, packs, None).unwrap();
        if charges % size > 0 {
            w.set_pack_charges(first + u64::from(packs) - 1, charges % size);
        }
        first
    }

    pub(in super::super) fn charges(w: &World<'_>, at: Point, id: &str) -> u32 {
        let items = stock(w, at).into_iter();
        let same = items.filter(|&(_, kind, _)| w.item_id(kind) == id);
        same.map(|(_, _, n)| n).sum()
    }

    pub(in super::super) fn order(pick: &str, amount: u64) -> Order {
        Order {
            worker: Worker::Survivor,
            target: Target::Square(AT),
            pick: pick.to_owned(),
            tool: None,
            answer: if amount == 0 {
                Answer::None
            } else {
                Answer::Amount(amount)
            },
        }
    }

    pub(in super::super) fn act(w: &mut World<'_>, job: &str, pick: &str, amount: u64) -> String {
        match w.start_work(job, order(pick, amount), 10_000) {
            Ok(report) => report.said.iter().map(|words| words.en.clone()).collect(),
            Err(error) => format!("refused: {error}"),
        }
    }

    pub(in super::super) fn hours(w: &mut World<'_>, hours: u32) {
        w.work(hours * 3600 * MOVES_PER_TURN).unwrap();
    }

    /// What: a mill takes only items with `milling` data and grinds them at
    /// BN's rate after six hours. Why: acceptance of the package. How: load
    /// wheat through the jobs, leave a rock in the mill, start twice.
    #[test]
    fn mill_takes_only_millable_items_and_grinds_at_the_bn_rate() {
        let mut w = yard("f_wind_mill", Wave::CURRENT);
        give(&mut w, "wheat", 10);
        give(&mut w, "rock", 1);
        let loadable: Vec<String> = w
            .work_offers(Worker::Survivor, &Target::Square(AT))
            .into_iter()
            .filter(|offer| offer.job.id == "mill_load")
            .map(|offer| offer.order.pick)
            .collect();
        assert_eq!(loadable, ["wheat"]);
        assert!(act(&mut w, "mill_load", "rock", 1).starts_with("refused"));

        act(&mut w, "mill_load", "wheat", 6);
        assert_eq!(charges(&w, AT, "wheat"), 6);
        let rock = data().item_kind("rock").unwrap();
        w.insert_items(rock, 1, Some(AT)).unwrap();
        assert!(act(&mut w, "mill_start", "", 0).contains("can't be milled"));
        assert_eq!(found(&w, AT), Some((Device::WindMill, false)));
        assert_eq!(charges(&w, w.player(), "rock"), 1);

        act(&mut w, "mill_start", "", 0);
        assert_eq!(found(&w, AT), Some((Device::WindMill, true)));
        hours(&mut w, 5);
        assert_eq!(charges(&w, AT, "wheat"), 6);
        hours(&mut w, 1);
        let rate = milling(&w, data().item_kind("wheat").unwrap()).unwrap().1;
        assert_eq!(charges(&w, AT, "flour"), 6 * rate);
        assert_eq!(charges(&w, AT, "wheat"), 0);
        assert_eq!(found(&w, AT), Some((Device::WindMill, false)));
        assert!(w.features.mill_smoker.is_none());
        act(&mut w, "mill_unload", "", 0);
        assert_eq!(charges(&w, w.player(), "flour"), 6 * rate);
    }

    /// What: a running mill survives a save and ends at the same time. Why:
    /// the start of the run is the only new saved state. How: save after two
    /// hours, restore into a fresh yard, wait out the rest.
    #[test]
    fn a_saved_mill_run_ends_on_time() {
        let mut w = yard("", Wave::CURRENT);
        let mut fresh = w.clone();
        set_furniture(&mut w, AT, "f_wind_mill");
        give(&mut w, "wheat", 4);
        act(&mut w, "mill_load", "wheat", 4);
        act(&mut w, "mill_start", "", 0);
        hours(&mut w, 2);
        let saved = w.snapshot().unwrap();
        fresh
            .restore_snapshot(&saved, |_| anyhow::bail!("no zone"))
            .unwrap();
        hours(&mut fresh, 3);
        assert_eq!(charges(&fresh, AT, "flour"), 0);
        hours(&mut fresh, 1);
        assert!(charges(&fresh, AT, "flour") > 0);
    }

    /// What: the brake and a lost furniture end a run and keep the load. Why:
    /// BN destroys its timer when the furniture is not active. How: brake one
    /// run, replace the furniture of the next one.
    #[test]
    fn a_stopped_mill_keeps_its_load() {
        let mut w = yard("f_wind_mill", Wave::CURRENT);
        give(&mut w, "wheat", 4);
        act(&mut w, "mill_load", "wheat", 4);
        act(&mut w, "mill_start", "", 0);
        act(&mut w, "mill_brake", "", 0);
        assert!(w.features.mill_smoker.is_none());
        act(&mut w, "mill_start", "", 0);
        set_furniture(&mut w, AT, "f_wind_mill");
        hours(&mut w, 7);
        assert!(w.features.mill_smoker.is_none());
        assert_eq!(charges(&w, AT, "wheat"), 4);
    }

    /// What: a campaign of an older release has no mill or rack jobs and saves
    /// no new state. Why: released saves replay unchanged. How: ask for the
    /// offers and the snapshot of a 0.209.0 yard.
    #[test]
    fn older_campaigns_have_no_mill_jobs() {
        for furniture in ["f_wind_mill", "f_smoking_rack"] {
            let mut w = yard(furniture, Wave::of_release("0.209.0").unwrap());
            give(&mut w, "wheat", 4);
            let offers = w.work_offers(Worker::Survivor, &Target::Square(AT));
            assert!(offers
                .iter()
                .all(|o| !o.job.id.starts_with("mill_") && !o.job.id.starts_with("smoker_")));
            let saved = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
            assert!(!saved.contains("mill_smoker"));
        }
    }
}
