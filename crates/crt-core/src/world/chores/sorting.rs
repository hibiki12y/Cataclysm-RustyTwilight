//! ACT_MOVE_LOOT: take items from unsorted loot zones to the zone that fits
//! them. The job walks beside one source at a time and pays each stack; the
//! item appears in its zone when the moves are paid.
use std::cell::OnceCell;
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{chebyshev, neighbors, rules, told, Act, Approach};
use crate::{
    world::{
        gates,
        items::Spot,
        work::{Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World, ZoneSearch, ZoneSquare, YOUR_FOLLOWERS,
    },
    Point,
};

#[derive(Default)]
struct SortCache {
    flood: OnceCell<Vec<bool>>,
    room: OnceCell<BTreeMap<(u16, u16), (u64, usize)>>,
    ground: OnceCell<BTreeMap<(u16, u16), Vec<Found>>>,
}

const SOURCE: &str = "LOOT_UNSORTED";

pub(in crate::world) const SORT: Job = Job {
    id: "sort_loot",
    wave: gates::UI_LOOT_SORTING,
    name: ("전리품 정리", "Sort loot"),
    choices,
    plan,
    start,
    ready,
    finish,
    check,
    ..Job::PLAIN
};

/// Cargo comes before the ground, then ascending ids.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Place {
    Cargo,
    Ground,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    at: Point,
    /// Where the worker will stand. Chosen once per source.
    stand: Point,
    /// The last item decided on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    passed: Option<(Place, u64)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sorting {
    /// Squares to visit, ascending by row and column.
    rest: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<Act>,
    #[serde(default, skip_serializing_if = "is_zero")]
    moved: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    unreachable: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    no_room: u32,
    /// Whether the survivor ran when the job started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    run: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone)]
struct Found {
    place: Place,
    id: u64,
    volume: u64,
    spot: Spot,
}

enum Goes {
    Stay,
    /// Every destination is full.
    Full,
    To(Point),
}

impl World<'_> {
    /// Squares of one zone kind within `range` of a square, on this floor.
    pub(super) fn zone_points(&self, kind: &str, from: Point, range: u32) -> Vec<Point> {
        let (Some(from), Some(origin)) = (
            self.zone_square(from),
            self.zone_square(Point { x: 0, y: 0 }),
        ) else {
            return Vec::new();
        };
        let search = ZoneSearch {
            range,
            ..ZoneSearch::new(&from)
        };
        let mut points: Vec<Point> = self
            .loot_squares_near(kind, search, None)
            .into_iter()
            .filter_map(|square| point_of(&origin, &square))
            // A zone can reach beyond the loaded map.
            .filter(|&p| self.map().at(p).is_some())
            .collect();
        points.sort_by_key(|p| (p.y, p.x));
        points
    }

    /// Whether a source square may still be sorted.
    fn source_open(&self, at: Point) -> bool {
        let Some(square) = self.zone_square(at) else {
            return false;
        };
        let Some(cell) = self.map().at(at) else {
            return false;
        };
        self.has_loot_zone(SOURCE, &square, YOUR_FOLLOWERS)
            && !self.has_loot_zone("LOOT_IGNORE", &square, YOUR_FOLLOWERS)
            && self.map().faction_owner(at).is_none()
            && !self.harmful_fire(at)
            && !crate::world::items::has_flag(cell, "NOITEM")
            && !crate::world::items::has_flag(cell, "SEALED")
    }

    pub(super) fn harmful_fire(&self, at: Point) -> bool {
        self.field_at(at, crate::FieldKind::Fire) > 0
    }

    /// Item number, volume and place of everything on a square, cargo first.
    fn stock_cached(&self, at: Point, cache: &SortCache) -> Vec<Found> {
        let mut found = Vec::new();
        if let Some(hold) = self.hold_at(at) {
            let mut ids = hold.items.clone();
            ids.sort_unstable();
            found.extend(ids.into_iter().filter_map(|id| {
                Some(Found {
                    place: Place::Cargo,
                    id,
                    volume: self.cargo_size(id)?,
                    spot: Spot::Cargo {
                        vehicle: hold.vehicle,
                        part: hold.part,
                    },
                })
            }));
        }
        let ground = cache.ground.get_or_init(|| {
            let mut by_pos: BTreeMap<(u16, u16), Vec<Found>> = BTreeMap::new();
            for it in self.instances() {
                let Some(pos) = it.position else { continue };
                if self.stays_on_floor(it.kind, pos) || self.foreign_item(it.id).is_some() {
                    continue;
                }
                by_pos.entry((pos.y, pos.x)).or_default().push(Found {
                    place: Place::Ground,
                    id: it.id,
                    volume: self.dimensions(it).1,
                    spot: Spot::Ground(pos),
                });
            }
            by_pos
        });
        if let Some(items) = ground.get(&(at.y, at.x)) {
            found.extend(items.iter().cloned());
        }
        found
    }

    /// Where an item of the source square goes.
    fn destination(&self, worker: Worker, source: Point, item: &Found, cache: &SortCache) -> Goes {
        let (Some(at), Some(origin)) = (
            self.place_of(worker),
            self.zone_square(Point { x: 0, y: 0 }),
        ) else {
            return Goes::Stay;
        };
        let Some(instance) = self.instance(item.id).or_else(|| self.cargo_item(item.id)) else {
            return Goes::Stay;
        };
        let def = self.item_definition(instance.kind);
        if def.is_some_and(|d| d.liquid) {
            return Goes::Stay;
        }
        let Some(loot) = self.loot_item(item.id) else {
            return Goes::Stay;
        };
        let (Some(from), Some(here)) = (self.zone_square(at), self.zone_square(source)) else {
            return Goes::Stay;
        };
        let width = usize::from(self.map().width());
        let seen = || {
            cache.flood.get_or_init(|| {
                let closed = self.closed_to(worker, false);
                let reached = self.map().connected_around(at, closed);
                (0..self.map().height())
                    .flat_map(|y| (0..self.map().width()).map(move |x| Point { x, y }))
                    .map(reached)
                    .collect()
            })
        };
        let usable =
            |&p: &Point| self.map().at(p).is_some() && self.map().faction_owner(p).is_none();
        let reach = |square: &ZoneSquare| {
            point_of(&origin, square).filter(usable).is_some_and(|p| {
                let seen = seen();
                std::iter::once(p).chain(neighbors(p)).any(|p| {
                    seen.get(usize::from(p.y) * width + usize::from(p.x))
                        .copied()
                        .unwrap_or(false)
                        && p.x < self.map().width()
                })
            })
        };
        let search = ZoneSearch {
            range: rules::RANGE,
            reach: Some(&reach),
            ..ZoneSearch::new(&from)
        };
        let Some(kind) = self.loot_zone_within(&loot, search) else {
            return Goes::Stay;
        };
        if self.has_loot_zone(&kind, &here, YOUR_FOLLOWERS) {
            return Goes::Stay;
        }
        let mut squares: Vec<Point> = self
            .loot_squares_near(&kind, search, Some(&loot))
            .into_iter()
            .filter_map(|square| point_of(&origin, &square))
            .collect();
        // CRT has no hook for what an item does when it lands.
        let lands = def.is_some_and(|d| d.flags.contains("DESTROY_ON_DROP"))
            || self.item_id(instance.kind) == "aerial_bomb_armed";
        if lands {
            squares.retain(|&p| self.shelf_for(item.id, p, item.volume).is_some());
        }
        squares.sort_by_key(|&p| (self.distance_to(source, p), p.y, p.x));
        if squares.is_empty() {
            return Goes::Stay;
        }
        let room = cache.room.get_or_init(|| self.room_load());
        squares
            .into_iter()
            .find(|&p| self.room_takes(room, p, item.volume))
            .map_or(Goes::Full, Goes::To)
    }

    /// Up to the next act that takes time. None when all is done.
    fn next_sorting(&self, worker: Worker, notes: &mut Sorting, cache: &SortCache) -> Option<u32> {
        notes.act = None;
        loop {
            let at = self.place_of(worker)?;
            if let Some(source) = notes.source.clone() {
                if chebyshev(at, source.at) > 1 {
                    if let Approach::Go(act, moves) = self.approach(worker, source.stand, notes.run)
                    {
                        notes.act = Some(act);
                        return Some(moves);
                    }
                    notes.unreachable = notes.unreachable.saturating_add(1);
                    notes.source = None;
                    continue;
                }
                if self.source_open(source.at) {
                    for item in self.stock_cached(source.at, cache) {
                        let key = (item.place, item.id);
                        if source.passed.is_some_and(|passed| key <= passed) {
                            continue;
                        }
                        match self.destination(worker, source.at, &item, cache) {
                            Goes::To(to) => {
                                notes.act = Some(Act::Carry { item: item.id, to });
                                return Some(self.carry_cost(item.volume, source.at, to));
                            }
                            Goes::Full => notes.no_room = notes.no_room.saturating_add(1),
                            Goes::Stay => {}
                        }
                        if let Some(source) = &mut notes.source {
                            source.passed = Some(key);
                        }
                    }
                }
                notes.source = None;
                continue;
            }
            let nearest = notes
                .rest
                .iter()
                .enumerate()
                .min_by_key(|(_, &p)| (self.distance_to(at, p), p.y, p.x))?
                .0;
            let next = notes.rest.remove(nearest);
            if !self.source_open(next) || self.stock_cached(next, cache).is_empty() {
                continue;
            }
            match self.stand_for(worker, next) {
                Some(stand) => {
                    notes.source = Some(Source {
                        at: next,
                        stand,
                        passed: None,
                    });
                }
                None => notes.unreachable = notes.unreachable.saturating_add(1),
            }
        }
    }

    fn sources(&self, worker: Worker, range: u32) -> Vec<Point> {
        self.place_of(worker)
            .map_or_else(Vec::new, |at| self.zone_points(SOURCE, at, range))
    }
}

/// The square of the active map for a place in a zone.
pub(super) fn point_of(origin: &ZoneSquare, square: &ZoneSquare) -> Option<Point> {
    Some(Point {
        x: u16::try_from(square.at[0].checked_sub(origin.at[0])?).ok()?,
        y: u16::try_from(square.at[1].checked_sub(origin.at[1])?).ok()?,
    })
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if *target != Target::Here || world.sources(worker, rules::MENU_RANGE).is_empty() {
        return Vec::new();
    }
    vec![Choice::default()]
}

fn lines(notes: &Sorting) -> Vec<Words> {
    let mut said = Vec::new();
    if notes.moved > 0 {
        said.push(Words::new(
            format!("물품 {}개를 옮겼습니다.", notes.moved),
            format!("Items moved: {}.", notes.moved),
        ));
    }
    if notes.unreachable > 0 {
        said.push(Words::new(
            format!("갈 수 없는 칸 {}곳을 건너뛰었습니다.", notes.unreachable),
            format!("Squares out of reach: {}.", notes.unreachable),
        ));
    }
    if notes.no_room > 0 {
        said.push(Words::new(
            format!("자리가 없어 {}개는 그대로 두었습니다.", notes.no_room),
            format!("Items left for lack of room: {}.", notes.no_room),
        ));
    }
    said
}

fn fresh(world: &World<'_>, worker: Worker) -> Sorting {
    Sorting {
        rest: world.sources(worker, rules::RANGE),
        source: None,
        act: None,
        moved: 0,
        unreachable: 0,
        no_room: 0,
        run: worker == Worker::Survivor && world.running,
    }
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let worker = order.worker;
    if let Some(words) = world.hindered(worker) {
        return Err(words);
    }
    let mut notes = fresh(world, worker);
    if order.target != Target::Here || notes.rest.is_empty() {
        return Err(Words::new(
            "가까운 곳에 정리할 구역이 없습니다.",
            "There is no unsorted loot zone nearby.",
        ));
    }
    let squares = notes.rest.len();
    let cache = SortCache::default();
    let Some(moves) = world.next_sorting(worker, &mut notes, &cache) else {
        return Err(lines(&notes).into_iter().next().unwrap_or_else(|| {
            Words::new("정리할 물품이 없습니다.", "There is nothing to sort.")
        }));
    };
    Ok(Plan {
        moves,
        note: Some(Words::new(
            format!("구역 {squares}칸"),
            format!("Squares: {squares}"),
        )),
    })
}

fn start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let worker = work.order.worker;
    let mut notes = fresh(world, worker);
    let cache = SortCache::default();
    let moves = world.next_sorting(worker, &mut notes, &cache);
    work.total = moves.context("nothing to sort")?;
    work.notes = serde_json::to_value(notes)?;
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    world.hindered(work.order.worker).map_or(Ok(()), Err)
}

fn finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let worker = work.order.worker;
    let mut notes: Sorting = serde_json::from_value(work.notes.take())?;
    let mut cache = SortCache::default();
    match notes.act.take() {
        Some(act @ (Act::Step(_) | Act::Open(_))) => {
            let extra = world.take_step(worker, act, work.total, &mut notes.run)?;
            if extra > 0 {
                notes.act = Some(Act::Held);
                work.notes = serde_json::to_value(notes)?;
                return Ok(Finish {
                    said: Vec::new(),
                    next: Some(extra),
                });
            }
        }
        Some(Act::Carry { item, to }) => {
            if let (Some(source), Some(at)) = (notes.source.clone(), world.place_of(worker)) {
                let found = world
                    .stock_cached(source.at, &cache)
                    .into_iter()
                    .find(|f| f.id == item);
                if let Some(found) = found.filter(|_| chebyshev(at, source.at) <= 1) {
                    if !world.source_open(source.at) {
                        notes.source = None;
                    } else if let Goes::To(now) =
                        world.destination(worker, source.at, &found, &cache)
                    {
                        // Another square costs another amount, so the next
                        // choice pays for it again.
                        if now == to {
                            world.relocate(item, found.spot, to)?;
                            cache.room = OnceCell::new();
                            cache.ground = OnceCell::new();
                            notes.moved = notes.moved.saturating_add(1);
                            if let Some(source) = &mut notes.source {
                                source.passed = Some((found.place, item));
                            }
                        }
                    }
                }
            }
        }
        Some(Act::Held) | None => {}
    }
    let next = world.next_sorting(worker, &mut notes, &cache);
    let mut said = Vec::new();
    if next.is_none() {
        said = lines(&notes);
        said.push(Words::new(
            "옮길 수 있는 물품을 모두 정리했습니다.",
            "You sorted out every item possible.",
        ));
        said = said
            .into_iter()
            .map(|words| told(world, worker, words))
            .collect();
    } else {
        work.notes = serde_json::to_value(notes)?;
    }
    Ok(Finish { said, next })
}

fn check(world: &World<'_>, work: &Work) -> Result<()> {
    ensure!(work.order.target == Target::Here, "sorting has no target");
    let notes: Sorting = serde_json::from_value(work.notes.clone())?;
    // A paused job can wait while the survivor is on another map.
    let map = world
        .zone_map(&work.zone)
        .context("sorting on an unknown floor")?;
    let inside = |p: Point| map.at(p).is_some();
    ensure!(
        notes
            .rest
            .windows(2)
            .all(|w| (w[0].y, w[0].x) < (w[1].y, w[1].x))
            && notes.rest.iter().all(|&p| inside(p)),
        "invalid squares to sort"
    );
    if let Some(source) = &notes.source {
        ensure!(
            inside(source.at)
                && inside(source.stand)
                && chebyshev(source.at, source.stand) <= 1
                && !notes.rest.contains(&source.at)
                && source
                    .passed
                    .map_or(true, |(_, id)| (1..=world.items.last_id).contains(&id)),
            "invalid source of sorting"
        );
    }
    ensure!(
        notes.source.is_some() && work.total > 0,
        "sorting without a source or a duration"
    );
    match notes.act {
        Some(Act::Step(p) | Act::Open(p)) => ensure!(inside(p), "step outside the map"),
        Some(Act::Carry { item, to }) => {
            let source = notes.source.context("carry without a source")?;
            ensure!(
                inside(to) && to != source.at && (200..=500).contains(&work.total),
                "invalid carry"
            );
            ensure!(
                (1..=world.items.last_id).contains(&item),
                "carry of an unknown item"
            );
        }
        Some(Act::Held) => {}
        None => anyhow::bail!("sorting without an act"),
    }
    Ok(())
}
