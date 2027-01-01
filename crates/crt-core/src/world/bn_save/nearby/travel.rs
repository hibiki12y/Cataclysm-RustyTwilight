//! Walk the saved BN graph, without generating any new map data. Each area
//! covers exactly five overmap tiles per axis, even at negative coordinates.
#[cfg(test)]
mod scenario;

use super::{
    Abs, Atlas, Budget, ImportLimit, Inventory, Map, Nearby, Point, Source, World, MAX_AREAS, SIDE,
};
use crate::{overmap::Vertical, Direction};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const WIDTH: i32 = SIDE as i32;
const LAST: u16 = SIDE - 1;

// Opposite faces are consecutive pairs. A stair must return in the same
// 24×24 overmap tile, while an edge must match the exact row or column.
const DELTAS: [Abs; 6] = [
    [0, 0, -1],
    [0, 0, 1],
    [-WIDTH, 0, 0],
    [WIDTH, 0, 0],
    [0, -WIDTH, 0],
    [0, WIDTH, 0],
];
pub(super) fn adjacent([x, y, z]: Abs, side: usize) -> Abs {
    let [dx, dy, dz] = DELTAS[side];
    [x + dx, y + dy, z + dz]
}

/// A diagonal step off both edges touches the opposite corner of another
/// area. Return the destination, the source's x edge and its row.
pub(super) fn corners(origin: Abs) -> impl Iterator<Item = (Abs, usize, u16)> {
    [(2, 4), (2, 5), (3, 4), (3, 5)]
        .into_iter()
        .map(move |(x, y)| {
            (
                adjacent(adjacent(origin, x), y),
                x,
                if y == 4 { 0 } else { LAST },
            )
        })
}
pub(super) fn edge(side: usize, n: u16) -> Point {
    match side {
        2 => Point { x: 0, y: n },
        3 => Point { x: LAST, y: n },
        4 => Point { x: n, y: 0 },
        5 => Point { x: n, y: LAST },
        _ => unreachable!(),
    }
}
pub(super) fn connections(map: &Map, scenario: bool) -> [u128; 6] {
    let mut result = [0; 6];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let cell = map.at(Point { x, y }).expect("BN map dimensions");
            for (i, dir) in [Vertical::Down, Vertical::Up].into_iter().enumerate() {
                // A lift needs no stairs to join the floors that it serves.
                if dir.available(cell) || scenario && cell.terrain.flags.contains("ELEVATOR") {
                    result[i] |= 1 << (y / 24 * 5 + x / 24);
                }
            }
        }
    }
    for (side, mask) in result.iter_mut().enumerate().skip(2) {
        for n in 0..SIDE {
            let at = edge(side, n);
            // A closed doorway or a view through a fixture can link two
            // scenario maps. Movement still requires a passable square.
            // Imports keep BN's saved, passable edges only.
            if map.standing_cost(at).is_some()
                || scenario
                    && map.resident(at).is_some_and(|cell| {
                        (map.supported(cell) && cell.has_peek_opening())
                            || map.door_transition(cell, true).is_some_and(|opened| {
                                map.supported(opened) && opened.move_cost().is_some()
                            })
                    })
            {
                *mask |= 1 << n;
            }
        }
    }
    result
}
pub(super) fn name(origin: Abs, start: Abs) -> String {
    let [x, y, z] = origin;
    if origin == start {
        "valley".into()
    } else if origin[..2] == start[..2] {
        format!("bn/{z}")
    } else {
        format!("bn/{x}/{y}/{z}")
    }
}

// The same rejected neighbor may be reached later from a different side.
// Read it only once, and charge item counts only when its link is accepted.
// Its item variables always count. Later floors must fit beside them.
struct Candidate {
    area: Nearby,
    connections: [u128; 6],
    items: usize,
    warnings: BTreeSet<String>,
}
impl Candidate {
    fn read(
        source: &mut Source,
        [x, y, z]: Abs,
        inv: &mut Inventory,
        terminals_enabled: bool,
        opts: crate::parallel::Options,
    ) -> Result<Option<Self>> {
        let mut warnings = BTreeSet::new();
        let mut probe = Inventory {
            turn: inv.turn,
            native_world: inv.native_world,
            carriers_enabled: inv.carriers_enabled,
            keep_resident_gear: inv.keep_resident_gear,
            vehicle_contents_enabled: inv.vehicle_contents_enabled,
            flight_enabled: inv.flight_enabled,
            active_tools_enabled: inv.active_tools_enabled,
            emitters_enabled: inv.emitters_enabled,
            suits_enabled: inv.suits_enabled,
            rebreathers_run: inv.rebreathers_run,
            tailoring_enabled: inv.tailoring_enabled,
            import_state: inv.import_state,
            ownership: inv.ownership,
            cataclysm: inv.cataclysm,
            data: inv.data,
            warnings: &mut warnings,
            items: Budget::new(ImportLimit::WorldItems),
            read: inv.read,
            state_bytes: inv.state_bytes,
            parts: inv.parts,
            owner: inv.owner,
            shooting: inv.shooting,
            runs_enabled: inv.runs_enabled,
            bags_enabled: inv.bags_enabled,
            traps_enabled: inv.traps_enabled,
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let area = Nearby::read_with_options(
            source,
            [x + 48, y + 48, z],
            &mut probe,
            false,
            terminals_enabled,
            opts,
        )?;
        // What was read stays in memory until the search ends.
        inv.read = probe.read;
        let Some(area) = area else {
            return Ok(None);
        };
        let items = probe.items.used();
        inv.state_bytes = probe.state_bytes;
        inv.parts = probe.parts;
        let connections = area
            .map(inv.data, true)?
            .native
            .expect("native map")
            .connections;
        Ok(Some(Self {
            area,
            connections,
            items,
            warnings,
        }))
    }
}

// Prioritize stairs so even a broad surface cannot consume the area
// budget before the original column has been read.
fn enqueue(pending: &mut VecDeque<(Abs, usize, u128)>, origin: Abs, links: [u128; 6]) {
    for (side, mask) in links.into_iter().enumerate() {
        if mask == 0 {
            continue;
        }
        if side < 2 {
            pending.push_front((origin, side, mask));
        } else {
            pending.push_back((origin, side, mask));
        }
    }
}

/// Read the floors under the survivor for a vehicle that holds them on an upper
/// deck, and find them a place on the lowest one.
pub(super) fn leave_upper_deck(
    source: &mut Source,
    player: Abs,
    id: Option<i32>,
    inv: &mut Inventory,
    terminals_enabled: bool,
    opts: crate::parallel::Options,
) -> Result<Option<(Abs, super::vehicles::Downstairs)>> {
    let mut origin = super::origin(player)?;
    while origin[2] > -10 {
        origin[2] -= 1;
        let Some(mut below) = Candidate::read(source, origin, inv, terminals_enabled, opts)? else {
            continue;
        };
        if below.area.holds_deck(player) {
            let mut people = super::vehicles::Downstairs::default();
            let data = inv.data.vehicle_catalog()?;
            let area = std::iter::once(&mut below.area);
            let at = people.place(area, player, id, data);
            return Ok((at != player).then_some((at, people)));
        }
    }
    Ok(None)
}

impl Nearby {
    pub(super) fn connected_floors(
        &self,
        source: &mut Source,
        inv: &mut Inventory,
        terminals_enabled: bool,
        atlas: Option<&mut Atlas>,
        aloft: bool,
        opts: crate::parallel::Options,
    ) -> Result<Vec<Self>> {
        let links = self
            .map(inv.data, true)?
            .native
            .expect("native map")
            .connections;
        let mut pending = VecDeque::new();
        enqueue(&mut pending, self.origin, links);
        // The floors of the upper decks are read without any stairs to them.
        let over =
            |area: &Self| (area.deck_floors() > 0).then_some((area.origin, area.deck_floors()));
        let mut decks: Vec<_> = over(self).into_iter().collect();
        let mut included = BTreeSet::from([self.origin]);
        let mut candidates = BTreeMap::new();
        let mut floors = vec![];
        let mut capped = false;
        let draws = atlas.is_some();
        if aloft {
            // BN leaves out floors with nothing but air, so gaps are normal.
            let [x, y, top] = self.origin;
            for z in (0..top).rev() {
                let to = [x, y, z];
                let Some(below) = Candidate::read(source, to, inv, terminals_enabled, opts)? else {
                    continue;
                };
                inv.items.take(below.items)?;
                inv.warnings.extend(below.warnings);
                included.insert(to);
                enqueue(&mut pending, to, below.connections);
                decks.extend(over(&below.area));
                floors.push(below.area);
            }
        }
        loop {
            let deck = decks.pop();
            let Some((origin, side, mask)) = deck
                .map(|(origin, _)| (origin, 1, u128::MAX))
                .or_else(|| pending.pop_front())
            else {
                break;
            };
            let to = adjacent(origin, side);
            let higher = deck.and_then(|(_, n)| Some((to, n.checked_sub(1).filter(|&n| n > 0)?)));
            if included.contains(&to) {
                decks.extend(higher);
                continue;
            }
            if !(-10..=10).contains(&to[2])
                || (to[0] + 48).unsigned_abs() > 2_000_000_000
                || (to[1] + 48).unsigned_abs() > 2_000_000_000
            {
                continue;
            }
            if included.len() == MAX_AREAS {
                capped = true;
                inv.warnings.insert(format!(
                    "Only the first {MAX_AREAS} connected BN areas were imported."
                ));
                break;
            }
            if let std::collections::btree_map::Entry::Vacant(slot) = candidates.entry(to) {
                slot.insert(Candidate::read(source, to, inv, terminals_enabled, opts)?);
            }
            let Some(candidate) = &candidates[&to] else {
                if side < 2 && !draws && deck.is_none() {
                    inv.warnings
                        .insert("Stairs without a saved destination are blocked.".into());
                }
                continue;
            };
            if deck.is_none() && mask & candidate.connections[side ^ 1] == 0 {
                if side < 2 {
                    inv.warnings.insert(
                        "Stairs without a matching return in the same overmap tile are blocked."
                            .into(),
                    );
                }
                continue;
            }
            let candidate = candidates.remove(&to).flatten().expect("matched candidate");
            inv.items.take(candidate.items)?;
            inv.warnings.extend(candidate.warnings);
            included.insert(to);
            enqueue(&mut pending, to, candidate.connections);
            decks.extend(higher);
            decks.extend(over(&candidate.area));
            floors.push(candidate.area);
        }
        if let Some(atlas) = atlas {
            // What BN saved but no path reaches must not be drawn over.
            let mut held: BTreeSet<Abs> = candidates
                .iter()
                .filter(|(to, c)| c.is_some() && !included.contains(*to))
                .map(|(to, _)| *to)
                .collect();
            if !capped {
                for &origin in &included {
                    for side in 0..6 {
                        let to = adjacent(origin, side);
                        if !included.contains(&to)
                            && !candidates.contains_key(&to)
                            && (-10..=10).contains(&to[2])
                            && source.has_area(to)?
                        {
                            held.insert(to);
                        }
                    }
                }
            }
            atlas.hold(held.into_iter(), capped);
        }
        floors.sort_by_key(|a| a.origin);
        Ok(floors)
    }
}

impl World<'_> {
    /// Origin of the initial zone, including while `with_parked_area` swaps it out (#441).
    fn initial_zone_origin(&self) -> Option<Abs> {
        let init = self.initial_zone_id();
        if let Some(origin) = self
            .zone_map(init)
            .and_then(|m| m.native.as_ref())
            .map(|n| n.origin)
        {
            return Some(origin);
        }
        self.zones
            .swapped_home
            .as_ref()
            .filter(|(id, _)| id == init)
            .and_then(|(_, origin)| *origin)
    }

    /// The name of an area of the save, which need not have been read.
    pub(in crate::world) fn native_floor_name(&self, origin: Abs) -> Option<String> {
        Some(self.native_zone_name(origin, self.initial_zone_origin()?))
    }

    pub(super) fn native_zone_name(&self, origin: Abs, start: Abs) -> String {
        if origin == start {
            self.initial_zone_id().into()
        } else {
            name(origin, start)
        }
    }

    /// Where the area with this id lies. The inverse of `native_zone_name`.
    pub(in crate::world) fn native_zone_origin(&self, id: &str) -> Option<Abs> {
        let start = self.initial_zone_origin()?;
        let mut rest = id.strip_prefix("bn/")?.split('/').map(str::parse::<i32>);
        let first = rest.next()?.ok()?;
        let origin = match (rest.next(), rest.next()) {
            (None, _) => [start[0], start[1], first],
            (Some(y), Some(z)) => [first, y.ok()?, z.ok()?],
            _ => return None,
        };
        let aligned = (0..2).all(|i| {
            origin[i].unsigned_abs() <= 2_000_000_000
                && origin[i].abs_diff(start[i]) % u32::from(SIDE) == 0
        });
        (aligned && (-10..=10).contains(&origin[2]) && self.native_zone_name(origin, start) == id)
            .then_some(origin)
    }

    /// The places from just under an area above the ground down to the ground.
    fn column_below([x, y, z]: Abs) -> impl Iterator<Item = Abs> {
        (0..z).rev().map(move |z| [x, y, z])
    }

    /// Somebody aboard an aircraft has no floor for what does not fit into
    /// their pockets. It falls to the first floor that BN saved below.
    pub(super) fn drop_native_overflow(&mut self) {
        let (map, at) = (&self.map, self.player);
        let hangs = map.elevation() > 0 && map.at(at).is_some_and(|c| !map.supported(c));
        let Some(native) = map.native.as_ref().filter(|_| hangs) else {
            return;
        };
        if !self.in_wave(crate::world::gates::V_FLIGHT) {
            return;
        }
        let start = native.origin;
        let landing = Self::column_below(start)
            .map(|below| self.native_zone_name(below, start))
            .find(|id| {
                let floor = self.zone_map(id);
                floor.is_some_and(|m| m.at(at).is_some_and(|c| m.supported(c)))
            });
        if let Some(landing) = landing {
            let zone = self.active_zone().to_owned();
            self.drop_ground((&zone, at), (&landing, at));
        }
    }

    /// The id of the area over or under a visited one, visited or not.
    pub(in crate::world) fn native_floor_id(&self, zone: &str, dir: Vertical) -> Option<String> {
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let origin = self.zone_map(zone)?.native.as_ref()?.origin;
        let next = adjacent(origin, usize::from(dir == Vertical::Up));
        (-10..=10)
            .contains(&next[2])
            .then(|| self.native_zone_name(next, start))
    }

    /// Whether somebody can have come to this area through the air. The
    /// borders and the stairs of the others must join them to the start.
    fn reached_by_air(&self, id: &str, origin: Abs) -> bool {
        self.in_wave(crate::world::gates::V_FLIGHT)
            && (self.is_bare_floor(id) || self.drew_area(origin))
    }

    pub(crate) fn validate_native_floors(&self) -> Result<()> {
        self.join_native_floors(None)
    }

    /// `walked` is a new area that nobody can fly to yet, so only its own
    /// stairs and borders can join it to the others.
    pub(super) fn join_native_floors(&self, walked: Option<Abs>) -> Result<()> {
        let start = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        let mut maps = BTreeMap::new();
        let mut flown = BTreeSet::new();
        let mut elevator_masks = BTreeMap::new();
        let scenario = self.scenario_origin().is_some();
        let skip_shaft = scenario && self.in_wave(crate::world::gates::W_SRCF_ELEVATOR_UNVISITED);
        let pocket_ok = self.in_wave(crate::world::gates::ITEMS_POCKET_DIMENSION);
        for id in self.visited_zones() {
            if pocket_ok && self.pocket_boundary(id).is_some() {
                continue;
            }
            let map = self.zone_map(id).context("missing BN floor")?;
            let area = map.native.as_ref().context("missing BN origin")?;
            ensure!(
                area.origin[2] == i32::from(map.elevation())
                    && id == self.native_zone_name(area.origin, start)
                    && maps.insert(area.origin, area.connections).is_none(),
                "invalid BN area"
            );
            if skip_shaft {
                let mut elev = 0_u128;
                for y in 0..SIDE {
                    for x in 0..SIDE {
                        if map
                            .at(Point { x, y })
                            .is_some_and(|cell| cell.terrain.flags.contains("ELEVATOR"))
                        {
                            elev |= 1 << (y / 24 * 5 + x / 24);
                        }
                    }
                }
                if elev != 0 {
                    elevator_masks.insert(area.origin, elev);
                }
            }
            if self.reached_by_air(id, area.origin) {
                flown.insert(area.origin);
            }
        }
        let mut seen = BTreeSet::from([start]);
        // An import in the air has the floors below it, but no way down.
        if self.in_wave(crate::world::gates::V_FLIGHT) {
            seen.extend(Self::column_below(start).filter(|at| maps.contains_key(at)));
        }
        let mut pending: Vec<_> = seen.iter().copied().collect();
        while let Some(origin) = pending.pop() {
            for (side, &mask) in maps[&origin].iter().enumerate() {
                let to = adjacent(origin, side);
                // A scenario walk can cross one row or column off-axis.
                // A stair still needs a return in the same overmap tile.
                let mask = if scenario && side >= 2 {
                    mask | (mask << 1) | (mask >> 1)
                } else {
                    mask
                };
                let by_air = (flown.contains(&origin) || flown.contains(&to))
                    && walked != Some(origin)
                    && walked != Some(to);
                let deck = side < 2 && self.floor_for_decks(origin[2].max(to[2]));
                if maps
                    .get(&to)
                    .is_some_and(|links| deck || mask & links[side ^ 1] != 0 || by_air)
                    && seen.insert(to)
                {
                    pending.push(to);
                }
            }
            if skip_shaft {
                if let Some(&elev) = elevator_masks.get(&origin) {
                    for dz in [-1, 1] {
                        let mut z = origin[2] + dz;
                        while (-10..=10).contains(&z) {
                            let to = [origin[0], origin[1], z];
                            if let Some(&other) = elevator_masks.get(&to) {
                                if elev & other != 0 && seen.insert(to) {
                                    pending.push(to);
                                }
                                break;
                            }
                            z += dz;
                        }
                    }
                }
            }
            if scenario {
                for (to, side, row) in corners(origin) {
                    if maps[&origin][side] & (1 << row) != 0
                        && maps
                            .get(&to)
                            .is_some_and(|links| links[side ^ 1] & (1 << (LAST - row)) != 0)
                        && seen.insert(to)
                    {
                        pending.push(to);
                    }
                }
            }
        }
        ensure!(
            seen.len() == maps.len() || self.debug_menu_unlocked(),
            "disconnected BN floors"
        );
        Ok(())
    }

    fn native_border(&self, dir: Direction) -> Option<(String, usize)> {
        let origin = self.map.native.as_ref()?.origin;
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let side = match dir {
            Direction::West => 2,
            Direction::East => 3,
            Direction::North => 4,
            Direction::South => 5,
            _ => return None,
        };
        let target = adjacent(origin, side);
        let id = self.native_zone_name(target, start);
        (self.zones.parked.get(&id)?.map.native.as_ref()?.origin == target).then_some((id, side))
    }

    /// The square of the next saved area that a step of the survivor reaches.
    pub(in crate::world) fn native_neighbor(&self, dir: Direction) -> Option<(String, Point)> {
        self.native_vehicle_crossing(dir, std::iter::once(self.player))
            .map(|(id, _, to)| (id, to))
    }

    /// A vehicle's leading mount fixes its lane. The vehicle sweep checks
    /// every traversed square on both maps, including the entrance itself.
    pub(in crate::world) fn native_vehicle_crossing(
        &self,
        dir: Direction,
        mut mounts: impl Iterator<Item = Point>,
    ) -> Option<(String, Point, Point)> {
        let (id, side) = self.native_border(dir)?;
        let n = mounts.find_map(|p| {
            let lane = if side < 4 { p.y } else { p.x };
            (p == edge(side, lane)).then_some(lane)
        })?;
        Some((id, edge(side, n), edge(side ^ 1, n)))
    }

    /// One diagonal step may cross an x edge, a y edge or both at once.
    /// Never substitute a nearby open lane for the requested square.
    pub(super) fn scenario_diagonal(&self, dir: Direction) -> Option<(Abs, Point)> {
        use Direction::*;
        match dir {
            NorthWest | NorthEast | SouthWest | SouthEast => self.scenario_step_across(dir),
            _ => None,
        }
    }

    /// The exact adjacent square, irrespective of whether the survivor
    /// could stand there. The guide may suggest a different, open lane.
    fn scenario_step_across(&self, dir: Direction) -> Option<(Abs, Point)> {
        self.scenario_origin()?;
        let [x, y, z] = self.map.native.as_ref()?.origin;
        let step = Point { x: 1, y: 1 }.neighbor(dir)?;
        let i = i32::from(self.player.x) + i32::from(step.x) - 1;
        let j = i32::from(self.player.y) + i32::from(step.y) - 1;
        let a = i.div_euclid(WIDTH);
        let b = j.div_euclid(WIDTH);
        (a != 0 || b != 0).then_some((
            [x + a * WIDTH, y + b * WIDTH, z],
            Point {
                x: i.rem_euclid(WIDTH) as u16,
                y: j.rem_euclid(WIDTH) as u16,
            },
        ))
    }

    /// Only an already drawn neighbor can hold a real actor or item.
    pub(in crate::world) fn scenario_neighbor(&self, dir: Direction) -> Option<(String, Point)> {
        let (origin, at) = self.scenario_step_across(dir)?;
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let id = self.native_zone_name(origin, start);
        let zone = self.zones.parked.get(&id)?;
        (zone.map.native.as_ref()?.origin == origin).then_some((id, at))
    }

    fn native_landing_free(&self, id: &str, at: Point) -> bool {
        self.zones.parked.get(id).is_some_and(|zone| {
            zone.map.standing_cost(at).is_some()
                && self.npc_in_zone(id, at).is_none()
                && self.vehicle_in_zone(id, at).is_none()
                && (!zone.monsters.iter().any(|m| m.position == at)
                    || self.edge_friend_yields(id, at))
        })
    }

    /// Pick the closest aligned saved crossing for the guide. When the
    /// player stands at a crossing, their own square always wins.
    fn native_crossing(&self, dir: Direction) -> Option<(String, Point, Point)> {
        if let Some((target, to)) = self.scenario_diagonal(dir) {
            let start = self
                .zone_map(self.initial_zone_id())?
                .native
                .as_ref()?
                .origin;
            let id = self.native_zone_name(target, start);
            self.map.standing_cost(self.player)?;
            return self
                .native_landing_free(&id, to)
                .then_some((id, self.player, to));
        }
        let (id, side) = self.native_border(dir)?;
        let along = if side < 4 {
            self.player.y
        } else {
            self.player.x
        };
        let n = (0..SIDE)
            .filter(|&n| {
                self.map.standing_cost(edge(side, n)).is_some()
                    && self.native_landing_free(&id, edge(side ^ 1, n))
            })
            .min_by_key(|&n| n.abs_diff(along))?;
        Some((id, edge(side, n), edge(side ^ 1, n)))
    }
    /// Source edge and absolute BN landing square, without entering it.
    pub fn native_exit(&self, dir: Direction) -> Option<(Point, Abs)> {
        match self.native_crossing(dir) {
            Some((id, from, to)) => Some((from, self.zone_map(&id)?.absolute_position(to)?)),
            None if self.draws_native_ground() => self.undrawn_exit(dir),
            None => None,
        }
    }
    fn native_horizontal_landing(&self, dir: Direction) -> Result<(String, Point)> {
        let (id, from, to) = self
            .native_crossing(dir)
            .context("missing or blocked BN crossing")?;
        ensure!(from == self.player, "stand at the BN border first");
        Ok((id, to))
    }

    /// Ride across one aligned pair of saved squares on the same floor.
    pub fn ride_native_horizontal(&mut self, dir: Direction) -> Result<()> {
        let (id, to) = self.native_horizontal_landing(dir)?;
        let diagonal = self.scenario_diagonal(dir).is_some();
        let mut next = self.clone();
        let elapsed = next.transfer_mount(&id, None, to)?;
        let effort = next.finish_drag();
        let effort = self.elapsed_cost(effort);
        let elapsed = if diagonal {
            let base = self.native_step_cost(&id, to, true)?;
            self.elapsed_cost(self.movement_cost(base, true, false))
        } else {
            elapsed
        };
        next.advance_travel(elapsed.saturating_add(effort))?;
        *self = next;
        Ok(())
    }

    fn native_step_cost(&self, id: &str, to: Point, diagonal: bool) -> Result<u32> {
        Ok(self.distance.cost(
            self.map
                .standing_cost(self.player)
                .context("invalid BN departure")?,
            self.zone_map(id)
                .and_then(|m| m.standing_cost(to))
                .context("invalid BN arrival")?,
            diagonal,
        ))
    }

    pub fn travel_native_horizontal(&mut self, dir: Direction) -> Result<()> {
        let (id, to) = self.native_horizontal_landing(dir)?;
        let diagonal = self.scenario_diagonal(dir).is_some();
        let base = self.native_step_cost(&id, to, diagonal)?;
        let mut next = self.clone();
        next.trade_over_edge(&id, to);
        next.enter_zone_at(&id, None, to)?;
        next.vacate_return_square(self.active_zone())?;
        let scenario = self.scenario_origin().is_some();
        let charge_step = scenario || self.in_wave(crate::world::gates::B_IMPORT_BORDER_STEP);
        let cost = if charge_step {
            // Generated scenarios have always priced the stride after arrival.
            // A saved BN crossing uses the same departure as a local step.
            let walker: &Self = if scenario { &next } else { self };
            let cost = walker.step_moves_into(&next, to, base, diagonal);
            next.advance_stamina(crate::Outcome::Moved, cost, 0, self.load(), false);
            cost
        } else {
            base
        };
        let stopped = charge_step && self.running && next.stopped_running;
        // Held furniture has its own price, without the breath of the walk.
        let effort = next.finish_drag();
        next.advance_travel(self.elapsed_cost(cost.saturating_add(effort)))?;
        next.stopped_running |= stopped;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map::NativeFloor, Catalog, Map};
    use serde_json::json;
    use std::sync::{Arc, OnceLock};

    fn test_data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    { "type": "terrain", "id": "t_pavement", "name": "pavement", "symbol": ".", "move_cost": 2, "flags": ["FLAT", "TRANSPARENT"] }
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn native_map(origin: Abs) -> Map<'static> {
        let data = test_data();
        let tile = crate::Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let mut map = Map::from_cells(data, SIDE, SIDE, vec![tile; usize::from(SIDE * SIDE)]);
        map.set_elevation(origin[2] as i8);
        map.native = Some(Arc::new(NativeFloor {
            bare: Default::default(),
            origin,
            saved: (1u128 << 100) - 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: Default::default(),
            sites: Default::default(),
        }));
        map
    }

    /// What: `native_floor_name` and `native_zone_origin` still resolve while
    /// `with_parked_area` swaps out the initial native zone (`#441`), including
    /// nested swaps, and clear `swapped_home` afterward.
    /// Why: generating a `floating_cargo_ship` site directly from `bn/start`
    /// silently dropped the ship when the upper-deck fit check queried
    /// `native_floor_name`.
    /// How: park two neighbor maps beside `bn/start`, nest `with_parked_area`,
    /// and check both lookups inside and outside.
    #[test]
    fn with_parked_area_preserves_initial_zone_native_origin() {
        let start = [2400, 2400, 0];
        let mut w = World::new(native_map(start), Point { x: 10, y: 10 }).unwrap();
        let first = "bn/2520/2400/0";
        let second = "bn/2640/2400/0";
        for (id, origin) in [(first, [2520, 2400, 0]), (second, [2640, 2400, 0])] {
            w.zones.parked.insert(
                id.to_owned(),
                Arc::new(crate::world::zones::Zone {
                    map: native_map(origin),
                    player: Point { x: 10, y: 10 },
                    ground: Default::default(),
                    monsters: Vec::new(),
                    unplaced: 0,
                    charger: None,
                    paused_at: 0,
                }),
            );
        }
        let init = w.initial_zone_id().to_owned();
        assert_eq!(w.active_zone(), init);
        w.with_parked_area(first, |inner| {
            assert_eq!(
                inner.native_floor_name([2520, 2400, 1]).as_deref(),
                Some("bn/2520/2400/1")
            );
            assert_eq!(
                inner.native_zone_origin("bn/2520/2400/1"),
                Some([2520, 2400, 1])
            );
            inner.with_parked_area(second, |deep| {
                assert_eq!(
                    deep.native_floor_name([2640, 2400, 1]).as_deref(),
                    Some("bn/2640/2400/1")
                );
                assert_eq!(
                    deep.native_zone_origin("bn/2640/2400/1"),
                    Some([2640, 2400, 1])
                );
                assert_eq!(
                    deep.native_floor_name(start).as_deref(),
                    Some(init.as_str())
                );
            });
            assert_eq!(
                inner.native_floor_name([2520, 2400, 2]).as_deref(),
                Some("bn/2520/2400/2")
            );
        });
        assert!(w.zones.swapped_home.is_none());
        assert_eq!(w.native_floor_name(start).as_deref(), Some(init.as_str()));
    }
}
