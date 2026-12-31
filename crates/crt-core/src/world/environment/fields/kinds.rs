//! The field kinds of rule wave 1 follow BN turn by turn.
//!
//! The classic kinds keep their minute tick and its random stream. The others
//! draw from a stream that depends only on the second, the tile and the kind.
//! One long wait and many short ones therefore end the same, and nothing about
//! the stream has to be saved.

use super::{
    ensure, index, point, Cloud, Environment, FieldKind, Fields, Map, Point, Random, Result, World,
    SECOND,
};
use crate::{catalog::FieldRules, world::items::has_flag, Calendar, Catalog, Direction};
use anyhow::Context;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// Rain ages an open field by this many seconds each second. The index is
/// `Weather::precipitation`, the factors come from handle_weather_effects.
const RAIN: [i64; 5] = [0, 5, 15, 30, 45];
/// Any of these on the same tile kills a swarm of bees.
const BEE_KILLERS: [FieldKind; 18] = {
    use FieldKind::*;
    [
        Web,
        Fire,
        Smoke,
        ToxicGas,
        TearGas,
        RelaxGas,
        NuclearGas,
        GasVent,
        SmokeVent,
        FungicidalGas,
        InsecticidalGas,
        FireVent,
        FlameBurst,
        Electricity,
        Fatigue,
        ShockVent,
        Plasma,
        Laser,
    ]
};

/// The seconds to simulate, as `World::elapsed_moves` counts them.
#[derive(Clone, Copy)]
pub(in crate::world::environment) struct Clock {
    pub(in crate::world::environment) calendar: Calendar,
    pub(in crate::world::environment) seed: u64,
    pub(in crate::world::environment) from: u64,
    pub(in crate::world::environment) to: u64,
    /// Extra age per second in the open before `rain_divisor`.
    pub(in crate::world::environment) rain: i64,
}

#[derive(Default)]
struct Turn {
    changed: bool,
    /// Radiation that fields left on their tile.
    fallout: Vec<(u32, u32)>,
    /// Fire burns fuel, so incendiary clouds only name their target.
    fuel: bool,
    sparks: Vec<Point>,
}

/// A stream of its own for each second, tile and kind.
pub(super) fn rolls(seed: u64, second: u64, tile: u32, kind: FieldKind) -> Random {
    let mut rng = Random(seed ^ 0x6669_656c_645f_6b69);
    for part in [second, u64::from(tile), kind as u64] {
        rng = Random(rng.next() ^ part);
    }
    rng
}

pub(super) fn rules<'m>(map: &Map<'m>, kind: FieldKind) -> &'m FieldRules {
    let data: &'m Catalog = map.catalog();
    &data.climate.fields[&kind]
}

/// One step of -1, 0 or 1.
fn sway(rng: &mut Random) -> i32 {
    rng.below(3) as i32 - 1
}

pub(super) fn shifted(map: &Map<'_>, p: Point, dx: i32, dy: i32) -> Option<Point> {
    let shift = |n: u16, d: i32| u16::try_from(i32::from(n) + d).ok();
    let q = Point {
        x: shift(p.x, dx)?,
        y: shift(p.y, dy)?,
    };
    map.resident(q).map(|_| q)
}

/// gas_can_spread_sub, apart from the gas that is already there.
fn admits_gas(map: &Map<'_>, p: Point) -> bool {
    map.resident(p)
        .is_some_and(|cell| cell.move_cost().is_some() || has_flag(cell, "PERMEABLE"))
}

impl Cloud {
    /// Age for `clock` without leaving the tile. The caller has already let
    /// the field act, so this covers growth, water, rain and the half-life.
    fn mature(&mut self, rules: &FieldRules, clock: &Clock, place: &Place) {
        let life = i64::from(rules.half_life);
        let rain = if place.open && rules.nature.rain_divisor > 0 {
            clock.rain / i64::from(rules.nature.rain_divisor)
        } else {
            0
        };
        let water = if place.wet {
            i64::from(rules.underwater_age)
        } else {
            0
        };
        let grows = rules.nature.growth.iter().any(|&(chance, _)| chance > 0);
        let mut second = clock.from;
        while second < clock.to && self.intensity > 0 {
            let steady = !grows && place.kind != FieldKind::AcidVent && water == 0;
            if steady {
                // Below half of the half-life no pair of dice can end it.
                let gain = 1 + rain;
                let calm = if life == 0 {
                    clock.to - second
                } else {
                    u64::try_from((life / 2 - self.age).div_euclid(gain))
                        .unwrap_or(0)
                        .min(clock.to - second)
                };
                if calm > 0 {
                    second += calm;
                    self.grow_older(gain.saturating_mul(calm as i64));
                    continue;
                }
            }
            second += 1;
            let mut rng = None;
            let mut below = |n: u64| {
                rng.get_or_insert_with(|| {
                    let mut own = rolls(clock.seed, second, place.tile, place.kind);
                    Random(own.next() ^ 0x61_6765)
                })
                .below(n)
            };
            if self.age != 0 {
                if let Some(&(chance, period)) =
                    rules.nature.growth.get(usize::from(self.intensity - 1))
                {
                    let (start, end) = ((second - 1) * SECOND, second * SECOND);
                    if chance > 0
                        && clock.calendar.ticks_between(start, end, u64::from(period)) > 0
                        && below(u64::from(chance)) == 0
                    {
                        self.intensity = (self.intensity + 1).min(rules.levels());
                    }
                }
                if place.kind == FieldKind::AcidVent {
                    // BN never sprays: it looks for acid of intensity zero.
                    if self.intensity == 1 {
                        self.intensity = 3.min(rules.levels());
                    } else if self.age >= 60 {
                        self.intensity -= 1;
                        self.age = 0;
                    }
                }
            }
            self.grow_older(1 + water + rain);
            if life > 0 && 2 * self.age > life {
                let sides = self.age as u64;
                if (2 + below(sides) + below(sides)) as i64 > life {
                    self.age = 0;
                    self.intensity -= 1;
                }
            }
        }
    }

    /// Ages stay within the range that BN can save.
    pub(super) fn grow_older(&mut self, seconds: i64) {
        self.age = self
            .age
            .saturating_add(seconds)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    }
}

/// What the tile does to the age of a field.
struct Place {
    tile: u32,
    kind: FieldKind,
    wet: bool,
    open: bool,
}

impl Place {
    fn new(map: &Map<'_>, tile: u32, kind: FieldKind) -> Self {
        let p = point(map, tile);
        Self {
            tile,
            kind,
            wet: map.at(p).is_some_and(|cell| has_flag(cell, "SWIMMABLE")),
            open: map.outdoors(p),
        }
    }
}

impl Fields {
    pub(super) fn cloud(&self, tile: u32, kind: FieldKind) -> Option<Cloud> {
        self.cells.get(&tile)?.get(&kind).copied()
    }

    pub(super) fn change(&mut self, tile: u32, kind: FieldKind, edit: impl FnOnce(&mut Cloud)) {
        if let Some(cloud) = self
            .cells
            .get_mut(&tile)
            .and_then(|cell| cell.get_mut(&kind))
        {
            edit(cloud);
            self.invalidate_fire();
        }
    }

    pub(super) fn erase(&mut self, tile: u32, kind: FieldKind) {
        if let Some(cell) = self.cells.get_mut(&tile) {
            cell.remove(&kind);
            if cell.is_empty() {
                self.cells.remove(&tile);
            }
            self.invalidate_fire();
        }
    }

    /// field::add_field: a second field adds its intensity and keeps the age
    /// of the first one.
    pub(super) fn stack(&mut self, map: &Map<'_>, p: Point, kind: FieldKind, new: Cloud) {
        let cloud = self
            .cells
            .entry(index(map, p))
            .or_default()
            .entry(kind)
            .or_insert(Cloud {
                intensity: 0,
                ..new
            });
        cloud.intensity = cloud
            .intensity
            .saturating_add(new.intensity)
            .min(rules(map, kind).levels());
        self.invalidate_fire();
    }

    fn recent(&self) -> impl Iterator<Item = (u32, FieldKind, &Cloud)> + '_ {
        // Kinds are sorted, so the classic ones come first in a cell.
        self.cells.iter().flat_map(|(&i, cell)| {
            cell.iter()
                .rev()
                .take_while(|(kind, _)| !kind.classic())
                .map(move |(&kind, cloud)| (i, kind, cloud))
        })
    }

    /// Whether a field may act on another one within the next second.
    pub(in crate::world::environment) fn restless(&self, map: &Map<'_>) -> bool {
        self.recent().any(|(_, kind, cloud)| {
            let rules = rules(map, kind);
            rules.nature.gas && rules.spread > 0 && cloud.intensity > 1
                || rules.nature.emits.is_some()
                || rules.radiation[usize::from(cloud.intensity - 1)] > 0
                || matches!(
                    kind,
                    FieldKind::FireVent
                        | FieldKind::FlameBurst
                        | FieldKind::Incendiary
                        | FieldKind::GasRemover
                        | FieldKind::ShockVent
                        | FieldKind::Bees
                )
        })
    }

    /// Whether something at this tile reaches a creature within a minute.
    pub(in crate::world::environment) fn felt(&self, map: &Map<'_>, p: Point) -> bool {
        self.cells.get(&index(map, p)).is_some_and(|cell| {
            cell.iter()
                .any(|(&kind, c)| kind.classic() || rules(map, kind).harms(c.intensity))
        })
    }

    /// Let every new field get older where it is. Floors without the player
    /// do only this.
    pub(in crate::world::environment) fn settle(
        &mut self,
        map: &Map<'_>,
        clock: Clock,
        fuel: bool,
    ) -> bool {
        let mut changed = false;
        self.cells.retain(|&i, cell| {
            let burning = fuel
                && cell.contains_key(&FieldKind::Fire)
                && map
                    .at(point(map, i))
                    .is_some_and(|t| t.terrain.id != "t_lava");
            if !burning && cell.keys().next_back().map_or(true, |k| k.classic()) {
                return true;
            }
            cell.retain(|&kind, cloud| {
                if kind.classic() && !(burning && kind == FieldKind::Fire) {
                    return true;
                }
                let before = cloud.intensity;
                cloud.mature(rules(map, kind), &clock, &Place::new(map, i, kind));
                changed |= before != cloud.intensity;
                cloud.intensity > 0
            });
            !cell.is_empty()
        });
        if changed {
            self.invalidate_fire();
        }
        changed
    }

    /// process_fields_in_submap for one second. A field that appears during
    /// this second waits for the next one, like a field of age zero.
    fn turn(&mut self, map: &Map<'_>, clock: Clock, out: &mut Turn) {
        let present: Vec<_> = self.recent().map(|(i, kind, _)| (i, kind)).collect();
        for (i, kind) in present {
            let Some(cloud) = self.cloud(i, kind) else {
                continue;
            };
            if cloud.age != 0 {
                self.act(map, clock, i, kind, out);
            }
            out.changed |= self.finish(map, &clock, i, kind);
        }
    }

    /// End the turn of a field on its tile, unless it is gone. Only this step
    /// ages a field for its second and rolls its half-life.
    pub(super) fn finish(&mut self, map: &Map<'_>, clock: &Clock, i: u32, kind: FieldKind) -> bool {
        let Some(before) = self.cloud(i, kind) else {
            return false;
        };
        let place = Place::new(map, i, kind);
        self.change(i, kind, |c| c.mature(rules(map, kind), clock, &place));
        let after = self.cloud(i, kind).map_or(0, |c| c.intensity);
        if after == 0 {
            self.erase(i, kind);
        }
        before.intensity != after
    }

    fn act(&mut self, map: &Map<'_>, clock: Clock, i: u32, kind: FieldKind, out: &mut Turn) {
        let p = point(map, i);
        let rules = rules(map, kind);
        let mut rng = rolls(clock.seed, clock.to, i, kind);
        let level = self.cloud(i, kind).expect("active field").intensity;
        if rules.nature.gas && rules.spread > 0 && level > 1 {
            // Some smokes spread by more than 100 percent, which is always.
            if rng.below(100) < u64::from(rules.spread) {
                out.changed |= self.drift(map, p, kind, &mut rng);
                // BN adds this under a roof too and also when no tile is free.
                self.change(i, kind, |c| c.grow_older(i64::from(rules.outdoor_age)));
            }
        }
        let most = rules.radiation[usize::from(level - 1)];
        if most > 0 {
            let amount = rng.below(1 + u64::from(most)) as u32;
            if amount > 0 {
                out.fallout.push((i, amount));
            }
        }
        if let Some(gas) = rules.nature.emits {
            out.changed |= self.surround(map, p, gas, level);
        }
        match kind {
            FieldKind::FireVent if level > 1 => {
                if rng.below(3) == 0 {
                    self.change(i, kind, |c| c.intensity -= 1);
                    out.changed = true;
                }
            }
            FieldKind::FireVent => {
                let vent = self.cloud(i, kind).expect("active field");
                let burst = Cloud {
                    intensity: 1,
                    ..vent
                };
                self.stack(map, p, FieldKind::FlameBurst, burst);
                self.erase(i, kind);
                out.changed = true;
            }
            FieldKind::FlameBurst => {
                self.change(i, kind, |c| c.intensity -= 1);
                out.changed = true;
                if level == 1 {
                    self.erase(i, kind);
                }
            }
            FieldKind::Incendiary => {
                let (dx, dy) = (sway(&mut rng), sway(&mut rng));
                if let Some(q) = shifted(map, p, dx, dy) {
                    if out.fuel {
                        out.sparks.push(q);
                    } else {
                        out.changed |= self.kindle(map, q);
                    }
                }
            }
            FieldKind::GasRemover => {
                let (dx, dy) = (sway(&mut rng), sway(&mut rng));
                if let Some(q) = shifted(map, p, dx, dy) {
                    out.changed |= self.clear_gas(map, q);
                }
            }
            FieldKind::ShockVent if level > 1 => {
                if rng.below(5) == 0 {
                    self.change(i, kind, |c| c.intensity -= 1);
                    out.changed = true;
                }
            }
            FieldKind::ShockVent => {
                self.change(i, kind, |c| c.intensity = 3.min(rules.levels()));
                self.discharge(map, p, &mut rng);
                out.changed = true;
            }
            FieldKind::Bees => out.changed |= self.swarm(map, &clock, p, &mut rng),
            _ => {}
        }
    }

    /// gas_spread_sub moves one intensity and its share of the age to the
    /// first of the eight neighbors that holds less of the gas.
    fn drift(&mut self, map: &Map<'_>, p: Point, kind: FieldKind, rng: &mut Random) -> bool {
        let i = index(map, p);
        let cloud = self.cloud(i, kind).expect("active field");
        let start = rng.below(8) as usize;
        let target = (0..8)
            .filter_map(|n| p.neighbor(Direction::ALL[(start + n) % 8]))
            .find(|&q| {
                admits_gas(map, q)
                    && self
                        .cloud(index(map, q), kind)
                        .map_or(true, |there| there.intensity < cloud.intensity)
            });
        let Some(q) = target else { return false };
        let share = cloud.age / i64::from(cloud.intensity);
        let new = Cloud {
            intensity: 1,
            age: 0,
        };
        self.stack(map, q, kind, new);
        self.change(index(map, q), kind, |c| c.grow_older(share));
        self.change(i, kind, |c| {
            c.intensity -= 1;
            c.age -= share;
        });
        true
    }

    /// A vent keeps a square of gas at its own intensity, also behind walls.
    fn surround(&mut self, map: &Map<'_>, p: Point, gas: FieldKind, level: u8) -> bool {
        let level = level.min(rules(map, gas).levels());
        let reach = i32::from(level) - 1;
        let mut changed = false;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                let Some(q) = shifted(map, p, dx, dy) else {
                    continue;
                };
                let there = self.cloud(index(map, q), gas).map(|c| c.intensity);
                if there.is_some_and(|n| n >= level) {
                    continue;
                }
                let intensity = if there.is_some() { 1 } else { level };
                self.stack(map, q, gas, Cloud { intensity, age: 0 });
                changed = true;
            }
        }
        changed
    }

    /// An incendiary cloud lights what can burn. Puddles of fuel burn away.
    fn kindle(&mut self, map: &Map<'_>, p: Point) -> bool {
        let i = index(map, p);
        let tile = map.at(p).expect("field square");
        let fuels: Vec<_> = self
            .cells
            .get(&i)
            .into_iter()
            .flatten()
            .filter(|(&kind, _)| rules(map, kind).nature.flammable)
            .map(|(&kind, cloud)| (kind, cloud.intensity))
            .collect();
        let fuel = fuels.iter().map(|&(_, n)| n).max();
        let burns = ["FLAMMABLE", "FLAMMABLE_ASH", "FLAMMABLE_HARD"]
            .iter()
            .any(|flag| has_flag(tile, flag));
        if fuel.is_none() && !burns {
            return false;
        }
        for (kind, _) in fuels {
            self.erase(i, kind);
        }
        // fuel_field_fire_intensity gives a burning puddle at least two.
        let intensity = fuel.map_or(1, |n| n.clamp(2, 3));
        let before = self.cloud(i, FieldKind::Fire);
        let fire = Cloud {
            intensity: before.map_or(intensity, |c| c.intensity.max(intensity)),
            // Fresh fuel restarts the life of a fire, but never shortens it.
            age: before.map_or(0, |c| c.age.min(0)),
        };
        self.cells
            .entry(i)
            .or_default()
            .insert(FieldKind::Fire, fire);
        self.invalidate_fire();
        fuel.is_some() || before.map_or(true, |c| c.intensity != fire.intensity)
    }

    fn clear_gas(&mut self, map: &Map<'_>, p: Point) -> bool {
        let i = index(map, p);
        let Some(cell) = self.cells.get_mut(&i) else {
            return false;
        };
        let before = cell.len();
        cell.retain(|&kind, _| {
            let rules = rules(map, kind);
            !(rules.nature.gas && rules.dangerous.contains(&true))
        });
        let changed = cell.len() != before;
        if cell.is_empty() {
            self.cells.remove(&i);
        }
        if changed {
            self.invalidate_fire();
        }
        changed
    }

    /// Three to six bolts wander off from a shock vent and cross walls.
    fn discharge(&mut self, map: &Map<'_>, p: Point, rng: &mut Random) {
        let flip = |rng: &mut Random, axis: i32| {
            if rng.below(4) != 0 {
                axis
            } else if axis == 0 {
                rng.below(2) as i32 * 2 - 1
            } else {
                0
            }
        };
        for _ in 0..3 + rng.below(4) {
            let (mut dx, mut dy) = (0, 0);
            while (dx, dy) == (0, 0) {
                (dx, dy) = (sway(rng), sway(rng));
            }
            let (mut x, mut y) = (0, 0);
            for _ in 0..4 + rng.below(9) {
                (x, y) = (x + dx, y + dy);
                let intensity = 2 + rng.below(2) as u8;
                if let Some(q) = shifted(map, p, x, y) {
                    self.stack(map, q, FieldKind::Electricity, Cloud { intensity, age: 0 });
                }
                dx = flip(rng, dx);
                dy = flip(rng, dy);
            }
        }
    }

    /// The swarm flies to one free neighbor and gets older there. BN also
    /// leaves a new swarm on each of the others, which fills the whole map
    /// within a minute. There only swarms without a free neighbor get older.
    fn swarm(&mut self, map: &Map<'_>, clock: &Clock, p: Point, rng: &mut Random) -> bool {
        let i = index(map, p);
        if self.cells[&i].keys().any(|kind| BEE_KILLERS.contains(kind)) {
            self.erase(i, FieldKind::Bees);
            return true;
        }
        let start = rng.below(8) as usize;
        let free = (0..8)
            .filter_map(|n| p.neighbor(Direction::ALL[(start + n) % 8]))
            .find(|&q| admits_gas(map, q) && self.cloud(index(map, q), FieldKind::Bees).is_none());
        let Some(q) = free else { return false };
        let bees = self.cloud(i, FieldKind::Bees).expect("active field");
        self.erase(i, FieldKind::Bees);
        self.stack(map, q, FieldKind::Bees, bees);
        // `turn` looks for the swarm where it started, so end its second here.
        self.finish(map, clock, index(map, q), FieldKind::Bees);
        true
    }
}

/// A new kind covers a classic one only when BN gives it higher priority.
/// The same selection applies on either side of an area boundary.
fn visible_field(map: &Map<'_>, cell: &BTreeMap<FieldKind, Cloud>) -> Option<(FieldKind, u8)> {
    let priority = |kind| rules(map, kind).nature.priority;
    let fields = || cell.iter().map(|(&kind, cloud)| (kind, cloud.intensity));
    let classic = fields()
        .filter(|(kind, _)| kind.classic())
        .max_by_key(|&(kind, n)| (kind == FieldKind::Fire, n, kind));
    let recent = fields()
        .filter(|&(kind, _)| !kind.classic() && rules(map, kind).nature.drawn)
        .max_by_key(|&(kind, n)| (priority(kind), n, kind));
    match (classic, recent) {
        (Some(old), Some(new)) if priority(new.0) <= priority(old.0) => Some(old),
        (old, new) => new.or(old),
    }
}

impl Environment {
    /// Only cells containing fields need a sprite. The sight pass still has
    /// to check whether the survivor can see the square.
    pub(in crate::world) fn parked_shown_fields<'w>(
        &'w self,
        id: &str,
        map: &'w Map<'w>,
    ) -> impl Iterator<Item = (Point, (FieldKind, u8), i64)> + 'w {
        self.parked
            .get(id)
            .into_iter()
            .flat_map(|f| &f.cells)
            .filter_map(move |(&i, cell)| {
                let field = visible_field(map, cell)?;
                Some((point(map, i), field, cell.get(&field.0)?.age))
            })
    }

    /// The weather of a whole minute of play is the one at its start, however
    /// the wait was divided.
    fn field_clock(&self, data: &Catalog, seconds: Range<u64>) -> Clock {
        let minute = seconds.start / 60 * 60 * SECOND;
        let weather = data.weather_at(self.calendar, self.seed, minute);
        let rain = if weather.rain {
            RAIN[usize::from(weather.precipitation).min(RAIN.len() - 1)]
        } else {
            0
        };
        Clock {
            calendar: self.calendar,
            seed: self.seed,
            from: seconds.start,
            to: seconds.end,
            rain,
        }
    }

    /// The seconds that a floor missed while nobody was there.
    pub(in crate::world::environment) fn missed(&self, from: u64, to: u64) -> Clock {
        Clock {
            calendar: self.calendar,
            seed: self.seed,
            from: from / SECOND,
            to: to / SECOND,
            rain: 0,
        }
    }
}

impl World<'_> {
    /// Advance the kinds of rule wave 1 on every floor. Older games have none.
    /// A fire that burns fuel steps here too.
    pub(in crate::world::environment) fn advance_field_kinds(&mut self, seconds: Range<u64>) {
        let layered = self.layered_floors_enabled();
        let fuel = self.burns_fuel();
        let e = self.environment.as_mut().expect("enabled");
        let present = |fields: &Fields| {
            fields.recent().next().is_some()
                || fuel
                    && fields
                        .cells
                        .values()
                        .any(|c| c.contains_key(&FieldKind::Fire))
        };
        let away = e.parked.values().any(|f| present(f));
        if seconds.is_empty() || !away && !present(&e.here) {
            return;
        }
        let mut clock = e.field_clock(self.map.catalog(), seconds);
        if fuel && self.weather_passes_by() {
            clock.rain = 0;
        }
        let mut out = Turn {
            fuel,
            ..Turn::default()
        };
        let mut second = clock.from;
        // The second up to which the floors without the player are aged.
        let mut aged = clock.from;
        while second < clock.to {
            let e = self.environment.as_ref().expect("enabled");
            if !(e.here.restless(&self.map) || fuel && self.any_fire_alive(false)) {
                break;
            }
            second += 1;
            let now = Clock {
                from: second - 1,
                to: second,
                ..clock
            };
            let e = self.environment.as_mut().expect("enabled");
            let held: Vec<u32> = if fuel {
                e.here.cells.keys().copied().collect()
            } else {
                Vec::new()
            };
            if fuel {
                e.here.rain_fires(&self.map, &now);
            }
            e.here.turn(&self.map, now, &mut out);
            if fuel {
                for target in std::mem::take(&mut out.sparks) {
                    self.spark(target);
                }
                out.changed |= self.burn_second(&now, &held, &mut aged);
            }
        }
        let rest = Clock {
            from: second,
            ..clock
        };
        let e = self.environment.as_mut().expect("enabled");
        out.changed |= e.here.settle(&self.map, rest, fuel);
        if let Some(radiation) = &mut e.radiation {
            let zone = self.zones.active.as_deref().unwrap_or("valley");
            for (tile, amount) in out.fallout {
                radiation.deposit(zone, tile, amount);
            }
        }
        if layered {
            self.settle_parked(Clock {
                from: aged,
                ..clock
            });
        }
        if out.changed {
            self.invalidate_visibility();
        }
    }

    /// Age the fields of the floors without the player.
    pub(super) fn settle_parked(&mut self, clock: Clock) {
        let fuel = self.burns_fuel() && !self.in_wave(crate::gates::SM_PARKED_FIELDS);
        let e = self.environment.as_mut().expect("enabled");
        for (id, fields) in &mut e.parked {
            std::sync::Arc::make_mut(fields).settle(&self.zones.parked[id].map, clock, fuel);
        }
    }

    /// Place a field that a data file names. From rule wave 1 on any BN id
    /// except `fd_null` works, whatever other rules the game has.
    pub fn place_field(&mut self, p: Point, id: &str, intensity: u8) -> Result<()> {
        let kind = FieldKind::from_id(id).with_context(|| format!("unknown field {id}"))?;
        ensure!(
            self.in_wave(1) || self.older_field(kind),
            "{id} needs the rules of wave 1"
        );
        self.lay_field(p, kind, intensity)
    }

    /// Whether to keep off this tile. A stain on the floor is no reason to.
    pub fn harmful_field(&self, p: Point) -> bool {
        self.map.at(p).is_some()
            && self
                .environment
                .as_ref()
                .is_some_and(|e| e.here.felt(&self.map, p))
    }

    /// Whether a field can move, grow others or strike within the next second.
    /// A wait or an activity then has to look for injuries every second, since
    /// it may reach a survivor who started it on a clean tile.
    pub fn restless_fields(&self) -> bool {
        self.environment
            .as_ref()
            .is_some_and(|e| e.here.restless(&self.map))
            || self.burns_fuel() && self.any_fire_alive(true)
    }

    /// The field that a client draws on this tile.
    pub fn shown_field(&self, p: Point) -> Option<(FieldKind, u8)> {
        self.map.at(p)?;
        let cell = self
            .environment
            .as_ref()?
            .here
            .cells
            .get(&index(&self.map, p))?;
        visible_field(&self.map, cell)
    }

    /// A checksum of the field rules that only wave 1 lets this game use, for a
    /// save that holds such a field. The older rules that create a classic kind
    /// have checksums of their own, and older games never record this one.
    pub(in crate::world) fn field_kinds(&self) -> Result<Option<u64>> {
        let Some(e) = self.environment.as_ref().filter(|_| self.in_wave(1)) else {
            return Ok(None);
        };
        let held: BTreeSet<_> = std::iter::once(&e.here)
            .chain(e.parked.values().map(std::sync::Arc::as_ref))
            .flat_map(|fields| fields.cells.values())
            .flat_map(|cell| cell.keys().copied())
            .filter(|&kind| !self.older_field(kind))
            .collect();
        (!held.is_empty())
            .then(|| self.map.catalog().field_kinds_hash(&held))
            .transpose()
    }

    /// Compare after the fields themselves were restored.
    pub(in crate::world) fn check_field_kinds(&self, saved: Option<u64>) -> Result<()> {
        ensure!(self.field_kinds()? == saved, "field kinds changed");
        Ok(())
    }
}
