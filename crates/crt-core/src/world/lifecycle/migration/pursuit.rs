//! Only previously crossed passages are available. Suspended pursuers pay
//! for actual steps to the exit and wait when the other end is occupied.
use super::{ensure, Context, Deserialize, Lifecycle, Monster, Result, Serialize, World};
use crate::{
    overmap::{LevelCoord, RegionCoord, Vertical},
    world::{gates, zones::Zone},
    Direction, Map, MonsterAttitude, Point, MOVES_PER_TURN,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    sync::Arc,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MAX_TICKS: u64 = 60;
const MAX_PACK: usize = 32;
const RANGE: u16 = 24;
/// Tighter exit pursuit radius on `24×24` frontier surface crossings under
/// `B_MONSTER_PURSUIT` so distant monsters across the map do not chain exits.
const SURFACE_RANGE: u16 = 8;
/// Maximum Chebyshev region drift from a monster's home surface region across
/// chained border crossings under `B_MONSTER_PURSUIT`.
const MAX_SURFACE_DRIFT: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::lifecycle) struct Pursuit {
    to: String,
    exit: Point,
    entry: Point,
    ticked: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heard_at: Option<u64>,
    pub(super) slots: Vec<usize>,
}

impl Pursuit {
    /// It goes straight up or down, as vehicle stairs do. A vehicle can leave
    /// or break after the last step of a pursuer.
    fn climbs(&self, from: &str, src: &Map<'_>, dst: &Map<'_>) -> bool {
        self.exit == self.entry
            && LevelCoord::on_map(from, src)
                .zip(LevelCoord::on_map(&self.to, dst))
                .is_some_and(|(a, b)| a.region == b.region && a.z.abs_diff(b.z) == 1)
    }

    fn connects(&self, world: &World<'_>, from: &str, src: &Map<'_>, dst: &Map<'_>) -> bool {
        let (Some(a), Some(b)) = (
            LevelCoord::on_map(from, src),
            LevelCoord::on_map(&self.to, dst),
        ) else {
            return false;
        };
        let (Some(exit), Some(entry)) = (src.at(self.exit), dst.at(self.entry)) else {
            return false;
        };
        if self.exit == self.entry && world.deck_joins(from, self.exit, &self.to) {
            return true;
        }
        if src.standing_cost(self.exit).is_none() || dst.standing_cost(self.entry).is_none() {
            return false;
        }
        if a.region == b.region {
            if world.layered_floors_enabled() {
                return world.has_stairway(from, self.exit, &self.to, self.entry);
            }
            return [
                (Vertical::Down, Vertical::Up),
                (Vertical::Up, Vertical::Down),
            ]
            .into_iter()
            .any(|(out, back)| {
                a.neighbor(out) == Some(b)
                    && ((out.available(exit) && back.available(entry))
                        || (self.exit == self.entry && world.ramp_connects(exit, out)))
            });
        }
        if a.z != 0 || b.z != 0 {
            return false;
        }
        World::surface_crossing((a.region, src, self.exit), (b.region, dst, self.entry))
    }
}
fn gap(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}
// Field targets have a local spawn id in their mission's evidence.
// Other actors in the same area can still chase the survivor across it.
fn field_target(map: &Map<'_>, slot: usize) -> bool {
    use crate::world::community::ANALYZER_GUARD;
    map.assignment.as_ref().is_some_and(|s| {
        s.targets.contains(&slot)
            || (s.scanner.is_some() && (ANALYZER_GUARD..2 * ANALYZER_GUARD).contains(&slot))
    })
}
fn mobile(actor: &Monster<'_>, goal: Point) -> bool {
    actor.stats.speed > 0
        && actor.bound().is_none()
        && actor.webbed() == 0
        && actor.attitude(goal) == MonsterAttitude::Attack
        && !actor.definition.is_some_and(|d| {
            ["IMMOBILE", "STATIONARY", "RIDEABLE_MECH", "ID_CARD_DESPAWN"]
                .iter()
                .any(|f| d.flags.contains(*f))
        })
}
fn habitat(map: &Map<'_>, actor: &Monster<'_>, at: Point) -> bool {
    map.standing_cost(at).is_some()
        && map.at(at).is_some_and(|c| {
            map.catalog()
                .monster_definition(actor.kind.id())
                .map_or(true, |d| d.allows_water_depth(c))
        })
}

impl<'a> World<'a> {
    /// A gate joins opposite edges. Valley, building and frontier maps
    /// can differ in size, so the two transverse coordinates need not match.
    pub(in crate::world) fn surface_crossing(
        (from, src, exit): (crate::overmap::RegionCoord, &Map, Point),
        (to, dst, entry): (crate::overmap::RegionCoord, &Map, Point),
    ) -> bool {
        use Direction::*;
        [North, East, South, West].into_iter().any(|d| {
            from.neighbor(d) == Some(to)
                && match d {
                    East => exit.x == src.width() - 1 && entry.x == 0,
                    West => exit.x == 0 && entry.x == dst.width() - 1,
                    North => exit.y == 0 && entry.y == dst.height() - 1,
                    South => exit.y == src.height() - 1 && entry.y == 0,
                    _ => false,
                }
        })
    }

    pub(in crate::world) fn cancel_pursuits(&mut self) {
        if let Some(s) = self.lifecycle.as_mut() {
            s.pursuits.clear();
        }
    }

    /// Reentry or live combat supersedes this area's last departure.
    /// Its actors cannot also spend the same time pursuing that passage.
    pub(in crate::world) fn end_pursuit_from(&mut self, id: &str) {
        if let Some(state) = &mut self.lifecycle {
            state.pursuits.remove(id);
        }
    }

    /// Active-zone arrivals still on their last known route.
    pub fn approaching_monsters(&self) -> usize {
        self.lifecycle
            .iter()
            .flat_map(|s| s.pursuits.values())
            .filter(|p| p.to == self.active_zone())
            .map(|p| p.slots.len())
            .sum()
    }
    pub(in crate::world) fn has_pursuits(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|s| !s.pursuits.is_empty())
    }

    /// Active pursuit radius for crossing from `from` into `to`.
    /// Wave-gated on `B_MONSTER_PURSUIT` so pre-wave replays retain `RANGE`.
    fn pursuit_range(&self, from: &str, to: &str) -> u16 {
        if self.in_wave(gates::B_MONSTER_PURSUIT)
            && RegionCoord::from_zone_id(from).is_some()
            && RegionCoord::from_zone_id(to).is_some()
        {
            SURFACE_RANGE
        } else {
            RANGE
        }
    }

    /// Cap surface border-crossing drift so a monster cannot daisy-chain
    /// indefinitely across empty frontier zones far from its origin region.
    fn within_surface_drift(&self, from: &str, to: &str, actor: &Monster<'_>) -> bool {
        if !self.in_wave(gates::B_MONSTER_PURSUIT) {
            return true;
        }
        let (Some(_), Some(dest)) = (
            RegionCoord::from_zone_id(from),
            RegionCoord::from_zone_id(to),
        ) else {
            return true;
        };
        let (home, _) = self.monster_origin(actor);
        if let Some(origin) = RegionCoord::from_zone_id(home) {
            let drift = origin.x.abs_diff(dest.x).max(origin.y.abs_diff(dest.y));
            drift <= MAX_SURFACE_DRIFT
        } else {
            true
        }
    }

    pub(in crate::world) fn departing_pursuit(
        &mut self,
        id: &str,
        dest: &Map<'_>,
        gates: Option<(Point, Point)>,
    ) {
        if !self.advanced_tactics_enabled() || self.lifecycle.is_none() {
            return;
        }
        self.end_pursuit_from(id);
        let Some((exit, entry)) = gates else {
            return;
        };
        let from = self.active_zone();
        let now = self.elapsed_moves;
        let range = self.pursuit_range(from, id);
        let strict_surface = range == SURFACE_RANGE;
        let mut chase = Pursuit {
            to: id.to_owned(),
            exit,
            entry,
            ticked: now,
            heard_at: None,
            slots: vec![],
        };
        if !chase.connects(self, from, &self.map, dest) {
            return;
        }
        for (i, actor) in self.zombies.iter().enumerate() {
            if actor.summon.is_some()
                || field_target(&self.map, actor.spawn_index)
                || !mobile(actor, exit)
                || gap(actor.position, exit) > range
                || !self.within_surface_drift(from, id, actor)
            {
                continue;
            }
            let target = self
                .perceived_target(actor, now)
                .or_else(|| self.pack_target(i, now))
                .or_else(|| {
                    (!strict_surface)
                        .then(|| actor.rally_destination(now))
                        .flatten()
                })
                .or_else(|| {
                    actor
                        .last_seen
                        .filter(|&(_, until)| until >= now)
                        .map(|(p, _)| p)
                });
            if target.is_some_and(|p| gap(p, exit) <= 3 || p == self.player) {
                chase.slots.push(actor.spawn_index);
                if chase.slots.len() == MAX_PACK {
                    break;
                }
            }
        }
        if !chase.slots.is_empty() {
            let key = from.to_owned();
            self.lifecycle
                .as_mut()
                .expect("enabled")
                .pursuits
                .insert(key, chase);
        }
    }

    pub(in crate::world) fn validate_pursuits(&self) -> Result<()> {
        let Some(state) = &self.lifecycle else {
            return Ok(());
        };
        for (from, chase) in &state.pursuits {
            let src = self
                .zones
                .parked
                .get(from)
                .context("unknown inactive pursuit source")?;
            let dst = self.zone_map(&chase.to).context("unknown pursuit target")?;
            let started = chase.heard_at.unwrap_or(src.paused_at);
            let range = self.pursuit_range(from, &chase.to);
            ensure!(
                started >= src.paused_at
                    && (chase.heard_at.is_none()
                        || self.has_stairway(from, chase.exit, &chase.to, chase.entry))
                    && self.advanced_tactics_enabled()
                    && (chase.connects(self, from, &src.map, dst)
                        || self.in_wave(gates::VEH_DECKS) && chase.climbs(from, &src.map, dst))
                    && chase.ticked >= started
                    && chase.ticked <= self.elapsed_moves
                    && (chase.ticked - started) % SECOND == 0
                    && self.elapsed_moves - chase.ticked < SECOND
                    && chase.ticked - started < MAX_TICKS * SECOND
                    && (1..=MAX_PACK).contains(&chase.slots.len())
                    && chase.slots.windows(2).all(|w| w[0] < w[1]),
                "invalid pursuit clock or passage"
            );
            for slot in &chase.slots {
                let m = src
                    .monsters
                    .iter()
                    .find(|m| m.spawn_index == *slot)
                    .context("missing pursuer")?;
                ensure!(
                    !field_target(&src.map, *slot)
                        && mobile(m, chase.exit)
                        && gap(m.position, chase.exit) <= range
                        && (chase.heard_at.is_none()
                            || m.definition
                                .or_else(|| self.monster_definition(m.kind))
                                .is_some_and(|d| d.flags.contains("HEARS"))),
                    "invalid pursuing monster"
                );
            }
        }
        Ok(())
    }

    pub(in crate::world) fn advance_pursuits(&mut self, now: u64) {
        if !self.has_pursuits() {
            return;
        }
        let mut state = self.lifecycle.take().expect("checked lifecycle");
        let mut pending = std::mem::take(&mut state.pursuits);
        let mut arrivals = Vec::new();
        pending.retain(|from, chase| {
            if !self
                .zones
                .parked
                .get(from)
                .zip(self.zone_map(&chase.to))
                .is_some_and(|(src, dst)| chase.connects(self, from, &src.map, dst))
            {
                return false;
            }
            if now.saturating_sub(chase.ticked) < SECOND {
                return true;
            }
            let Some(mut parked) = self.zones.parked.remove(from) else {
                return false;
            };
            let source = Arc::make_mut(&mut parked);
            let deadline = chase
                .heard_at
                .unwrap_or(source.paused_at)
                .saturating_add(MAX_TICKS * SECOND);
            while chase.ticked < deadline
                && now.saturating_sub(chase.ticked) >= SECOND
                && !chase.slots.is_empty()
            {
                chase.ticked += SECOND;
                let mut slots = std::mem::take(&mut chase.slots);
                slots.retain(|&slot| {
                    self.pursue(&mut state, from, source, chase, slot, &mut arrivals)
                });
                chase.slots = slots;
            }
            self.zones.parked.insert(from.clone(), parked);
            !chase.slots.is_empty() && chase.ticked < deadline
        });
        state.pursuits = pending;
        self.lifecycle = Some(state);
        // Death, drops and staircase sound all need the lifecycle restored.
        // A blast can remove more than one of the arrivals.
        for slot in arrivals {
            if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                self.on_monster_trap(i, now);
                if self.hp == 0 {
                    return;
                }
            }
        }
    }

    fn pursue(
        &mut self,
        state: &mut Lifecycle,
        from: &str,
        src: &mut Zone<'a>,
        chase: &Pursuit,
        slot: usize,
        arrivals: &mut Vec<usize>,
    ) -> bool {
        let Ok(i) = src.monsters.binary_search_by_key(&slot, |m| m.spawn_index) else {
            return false;
        };
        let m = &src.monsters[i];
        if m.bound().is_some() || m.disabled_until() >= chase.ticked {
            return true;
        }
        let since = chase.ticked.saturating_sub(SECOND);
        let speed = self.travel_speed(m, since, m.stats.speed);
        src.monsters[i].earn_moves(u64::from(speed) * SECOND);
        loop {
            let range = self.pursuit_range(from, &chase.to);
            let Some((next, cost)) = self.approach_exit_within(from, src, i, chase.exit, range)
            else {
                src.monsters[i].credit = 0;
                return true;
            };
            let crossing = next == chase.exit;
            let price = cost.saturating_add(if crossing { MOVES_PER_TURN } else { 0 });
            if !src.monsters[i].spend(price) {
                return true;
            }
            if !crossing {
                src.monsters[i].position = next;
                if !mobile(&src.monsters[i], chase.exit) {
                    return false;
                }
                continue;
            }
            if !self.can_enter_passage(&chase.to, chase.entry, &src.monsters[i]) {
                src.monsters[i].credit = 0;
                return true;
            }
            let mut actor = src.monsters.remove(i);
            state.migrate(from, &chase.to, &mut actor);
            crate::world::drops::move_drop_state(
                &mut self.drop_states,
                from,
                slot,
                &chase.to,
                actor.spawn_index,
            );
            actor.position = chase.entry;
            let dest = if self.active_zone() == chase.to {
                if self.traps_enabled() {
                    arrivals.push(actor.spawn_index);
                }
                &mut self.zombies
            } else {
                &mut Arc::make_mut(
                    self.zones
                        .parked
                        .get_mut(&chase.to)
                        .expect("checked destination"),
                )
                .monsters
            };
            let index = dest.partition_point(|m| m.spawn_index < actor.spawn_index);
            dest.insert(index, actor);
            return false;
        }
    }

    pub(in crate::world) fn can_enter_passage(
        &self,
        to: &str,
        p: Point,
        actor: &Monster<'_>,
    ) -> bool {
        let (map, player, actors) = if self.active_zone() == to {
            (&self.map, self.player, &self.zombies)
        } else if let Some(z) = self.zones.parked.get(to) {
            (&z.map, z.player, &z.monsters)
        } else {
            return false;
        };
        player != p
            && match self.vehicle_in_zone(to, p) {
                Some(v) => self.deck_foothold(map, v, p).is_some(),
                None => habitat(map, actor, p),
            }
            && self.npc_in_zone(to, p).is_none()
            && !actors.iter().any(|m| m.position == p)
    }

    /// Search only around the already visited exit. The parked survivor
    /// square remains available for resumption, even if it was a driver's seat.
    pub(in crate::world) fn approach_exit(
        &self,
        id: &str,
        src: &Zone<'_>,
        index: usize,
        exit: Point,
    ) -> Option<(Point, u32)> {
        self.approach_exit_within(id, src, index, exit, RANGE)
    }

    fn approach_exit_within(
        &self,
        id: &str,
        src: &Zone<'_>,
        index: usize,
        exit: Point,
        range: u16,
    ) -> Option<(Point, u32)> {
        let actor = &src.monsters[index];
        let start = actor.position;
        let mut heap = BinaryHeap::from([Reverse((
            0u32, 0u32, start.y, start.x, start.y, start.x, 0u32,
        ))]);
        let mut best = BTreeMap::from([(start, 0u32)]);
        while let Some(Reverse((_, cost, y, x, fy, fx, first))) = heap.pop() {
            let p = Point { x, y };
            if best[&p] != cost {
                continue;
            }
            if p == exit {
                return Some((Point { x: fx, y: fy }, first));
            }
            for d in Direction::ALL {
                let Some(q) = p.neighbor(d) else {
                    continue;
                };
                let step = match self.vehicle_in_zone(id, q) {
                    Some(v) => self
                        .deck_foothold(&src.map, v, q)
                        .map(|cost| u32::from(cost) * MOVES_PER_TURN / 2),
                    None => src
                        .map
                        .step_cost(p, q, self.distance)
                        .filter(|_| habitat(&src.map, actor, q)),
                };
                let Some(step) = step else {
                    continue;
                };
                let Some(price) = cost.checked_add(step) else {
                    continue;
                };
                if gap(q, exit) > range
                    || best.get(&q).is_some_and(|&v| v <= price)
                    || (q == src.player && q != exit)
                    || self.npc_in_zone(id, q).is_some()
                    || src.monsters.iter().any(|m| m.position == q)
                {
                    continue;
                }
                best.insert(q, price);
                let (fy, fx, first) = if p == start {
                    (q.y, q.x, step)
                } else {
                    (fy, fx, first)
                };
                // Even the cheapest step costs 50 points. This estimate never
                // overstates the cost of crossing the remaining squares.
                let estimate = price.saturating_add(50 * u32::from(gap(q, exit)));
                heap.push(Reverse((estimate, price, q.y, q.x, fy, fx, first)));
            }
        }
        None
    }
}

impl World<'_> {
    /// A loud signal can reach a previously quiet floor long after departure.
    /// Repeated noise must not reset movement credits or extend a live chase.
    pub(in crate::world) fn pursue_stair_sound(
        &mut self,
        from: &str,
        exit: Point,
        entry: Point,
        at: u64,
        heard: impl Fn(Point) -> u8,
    ) {
        let Some(source) = self.zones.parked.get(from) else {
            return;
        };
        let mut slots = Vec::new();
        for actor in &source.monsters {
            let Some(d) = actor
                .definition
                .or_else(|| self.monster_definition(actor.kind))
            else {
                continue;
            };
            if actor.summon.is_none()
                && d.flags.contains("HEARS")
                && !actor.deafened(self.elapsed_moves)
                && !field_target(&source.map, actor.spawn_index)
                && mobile(actor, exit)
                && gap(actor.position, exit) <= RANGE
                && heard(actor.position)
                    >= if d.flags.contains("GOODHEARING") {
                        20
                    } else {
                        40
                    }
            {
                slots.push(actor.spawn_index);
                if slots.len() == MAX_PACK {
                    break;
                }
            }
        }
        if slots.is_empty() {
            return;
        }
        let to = self.active_zone().to_owned();
        let Some(state) = self.lifecycle.as_mut() else {
            return;
        };
        if let Some(existing) = state.pursuits.get_mut(from) {
            if existing.to == to && existing.exit == exit && existing.entry == entry {
                for slot in slots {
                    if existing.slots.len() == MAX_PACK {
                        break;
                    }
                    if let Err(i) = existing.slots.binary_search(&slot) {
                        existing.slots.insert(i, slot);
                    }
                }
            }
            return;
        }
        state.pursuits.insert(
            from.to_owned(),
            Pursuit {
                to,
                exit,
                entry,
                ticked: at,
                heard_at: Some(at),
                slots,
            },
        );
    }
}
