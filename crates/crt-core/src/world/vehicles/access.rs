//! Vehicle doors, and the one rule that says who on foot can be on a square
//! of a vehicle: walking, routes, the door keys and the check of a save ask it.
//!
//! The rules are BN's `map::move_cost_internal`, `vehicle::next_part_to_open`
//! and `next_part_to_close`, `find_lines_of_parts` and `refresh_insides`.
//! In a game without them no part is ever open and every vehicle square stays
//! shut to walkers.

mod locks;
pub(in crate::world) use locks::{
    fitting_remove_reason, fitting_support_reason, DOOR_STREAM, LOCKS,
};
pub use locks::{MotorAction, MotorDoor, MotorRefusal, MotorReport, DOOR_MOTOR_COST_J};
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use super::{PartDefinition, Vehicle, VehicleCatalog, World};
use crate::{
    catalog::flags::PartFlags,
    map::{Deck, Map},
    world::gates,
    Point,
};

/// Moves to open and to close a vehicle door.
pub(in crate::world) const OPEN_MOVES: u32 = 100;
pub(in crate::world) const CLOSE_MOVES: u32 = 90;

/// Why a door does not move. The client words it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoorRefusal {
    /// There is nothing that opens.
    Nothing,
    AlreadyOpen,
    AlreadyClosed,
    /// The part has no handle outside.
    InsideOnly,
    /// Somebody stands on this square of the door.
    Occupied(Point),
    /// The animal cannot work a door.
    Riding,
    /// The door lock is engaged and must be unlocked or picked.
    Locked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Walker {
    Player,
    Npc,
}

impl Vehicle {
    /// Unbroken. Only such a part is chosen or follows as a linked part.
    fn available(&self, index: usize) -> bool {
        self.parts[index].hp > 0
    }

    /// The working parts of a mount in BN's order: by location, and of two in
    /// one place the later one first.
    fn stack<'a>(
        &self,
        data: &'a VehicleCatalog,
        offset: [i16; 2],
    ) -> Vec<(usize, &'a PartDefinition)> {
        let mut parts: Vec<_> = self
            .parts
            .iter()
            .enumerate()
            .filter(|&(i, p)| p.offset == offset && self.available(i))
            .map(|(i, p)| (i, data.part_def(p)))
            .collect();
        parts.sort_by_key(|&(i, d)| (d.location_rank, usize::MAX - i));
        parts
    }

    #[inline]
    fn flag_bit(&self, data: &VehicleCatalog, index: usize, mask: u64) -> bool {
        data.part_def(&self.parts[index]).flag_bits.has(mask)
    }

    fn flag(&self, data: &VehicleCatalog, index: usize, flag: &str) -> bool {
        data.part_def(&self.parts[index]).has_flag(flag)
    }

    fn open_door(&self, data: &VehicleCatalog, index: usize) -> bool {
        self.parts[index].systems.is_open() && self.flag_bit(data, index, PartFlags::OPENABLE)
    }

    /// The part that decides whether a walker gets onto this mount. BN asks
    /// the part installed last before it looks through the others.
    fn decider(&self, data: &VehicleCatalog, offset: [i16; 2]) -> Option<usize> {
        let last = self.parts.iter().rposition(|p| p.offset == offset)?;
        if self.available(last) && self.flag_bit(data, last, PartFlags::OBSTACLE) {
            return Some(last);
        }
        self.wall_part(data, offset)
    }

    fn wall_part(&self, data: &VehicleCatalog, offset: [i16; 2]) -> Option<usize> {
        self.stack(data, offset)
            .into_iter()
            .find_map(|(i, d)| d.flag_bits.has(PartFlags::OBSTACLE).then_some(i))
    }

    /// The part that blocks this mount now.
    pub(super) fn barrier(&self, data: &VehicleCatalog, offset: [i16; 2]) -> Option<usize> {
        self.decider(data, offset)
            .filter(|&i| !self.open_door(data, i))
    }

    /// Whether a broken door on this mount no longer decides, so that another
    /// part blocks around somebody who got in through it. With that door whole
    /// and open the mount was free.
    pub(super) fn left_behind_a_door(&self, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
        let door = |i| {
            let bits = data.part_def(&self.parts[i]).flag_bits;
            bits.has(PartFlags::OPENABLE) && bits.has(PartFlags::OBSTACLE)
        };
        let broken: Vec<_> = (0..self.parts.len())
            .filter(|&i| self.parts[i].offset == offset && !self.available(i) && door(i))
            .collect();
        if broken.is_empty() || self.decider(data, offset).is_some_and(door) {
            return false;
        }
        let mut whole = self.clone();
        for i in broken {
            whole.parts[i].hp = 1;
            whole.parts[i].systems.set_open(true);
        }
        whole.tread(data, offset).is_some()
    }

    /// Whether a slanted wall counts this mount as closed.
    pub(super) fn walls(&self, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
        self.wall_part(data, offset)
            .is_some_and(|i| !self.open_door(data, i))
    }

    pub(super) fn aisle(&self, data: &VehicleCatalog, offset: [i16; 2]) -> u16 {
        let aisle = self
            .stack(data, offset)
            .iter()
            .any(|(_, d)| d.flag_bits.has(PartFlags::AISLE));
        if aisle {
            2
        } else {
            8
        }
    }

    /// The cost of this mount for a walker, or `None` while something blocks.
    pub(super) fn tread(&self, data: &VehicleCatalog, offset: [i16; 2]) -> Option<u16> {
        self.barrier(data, offset)
            .is_none()
            .then(|| self.aisle(data, offset))
    }

    /// Whether the working part `index` hides what is behind it.
    pub(super) fn hides(&self, data: &VehicleCatalog, index: usize) -> bool {
        if !self.available(index) || !self.flag_bit(data, index, PartFlags::OPAQUE) {
            return false;
        }
        let openable = if self.flag_bit(data, index, PartFlags::OPENABLE) {
            Some(index)
        } else {
            self.stack(data, self.parts[index].offset)
                .into_iter()
                .find_map(|(i, d)| d.flag_bits.has(PartFlags::OPENABLE).then_some(i))
        };
        !openable.is_some_and(|i| self.parts[i].systems.is_open())
    }

    /// The parts that move together with `index`, itself included: the
    /// unbroken run of the same MULTISQUARE part in its row and in its column.
    fn leaves(&self, data: &VehicleCatalog, index: usize) -> BTreeSet<usize> {
        let mut leaves = BTreeSet::from([index]);
        let target = &self.parts[index];
        for axis in [0, 1] {
            let other = 1 - axis;
            let mut line: Vec<_> = (0..self.parts.len())
                .filter(|&i| {
                    let p = &self.parts[i];
                    self.available(i)
                        && p.part == target.part
                        && p.offset[axis] == target.offset[axis]
                        && self.flag_bit(data, i, PartFlags::OPENABLE)
                        && self.flag_bit(data, i, PartFlags::MULTISQUARE)
                })
                .collect();
            if line.len() < 2 {
                continue;
            }
            line.sort_by_key(|&i| std::cmp::Reverse(self.parts[i].offset[other]));
            // A broken part is in no run. BN then takes the last run.
            let mut run: Vec<usize> = Vec::new();
            for i in line {
                let gap = run.last().is_some_and(|&last| {
                    i32::from(self.parts[last].offset[other])
                        - i32::from(self.parts[i].offset[other])
                        > 1
                });
                if gap {
                    if run.contains(&index) {
                        break;
                    }
                    run.clear();
                }
                run.push(i);
            }
            leaves.extend(run);
        }
        leaves
    }

    /// The part that the next "open" (`open`) or "close" moves. From outside,
    /// a part with its handle inside is passed over.
    pub(super) fn next_door(
        &self,
        data: &VehicleCatalog,
        offset: [i16; 2],
        open: bool,
        inside: bool,
    ) -> Option<usize> {
        let fits = |&(i, d): &(usize, &PartDefinition)| {
            d.flag_bits.has(PartFlags::OPENABLE)
                && self.parts[i].systems.is_open() != open
                && (inside || !d.flag_bits.has(PartFlags::OPENCLOSE_INSIDE))
        };
        let stack = self.stack(data, offset);
        // The innermost part opens first and the outermost closes first.
        if open {
            stack.into_iter().find(fits).map(|(i, _)| i)
        } else {
            stack.into_iter().rfind(fits).map(|(i, _)| i)
        }
    }

    fn set_door(&mut self, data: &VehicleCatalog, index: usize, open: bool) {
        for i in self.leaves(data, index) {
            self.parts[i].systems.set_open(open);
            if open {
                self.parts[i].systems.set_locked(false);
            }
        }
    }

    /// BN `vehicle::damage`: the closed openable part of the mount with the
    /// greatest durability, the first in order of two equal ones.
    pub(super) fn door_behind_motor(&self, data: &VehicleCatalog, motor: usize) -> Option<usize> {
        let offset = self.parts[motor].offset;
        (0..self.parts.len())
            .filter(|&i| {
                self.parts[i].offset == offset
                    && self.flag_bit(data, i, PartFlags::OPENABLE)
                    && !self.parts[i].systems.is_open()
            })
            .min_by_key(|&i| {
                let d = data.part_def(&self.parts[i]);
                (
                    std::cmp::Reverse(d.durability),
                    d.location_rank,
                    std::cmp::Reverse(i),
                )
            })
    }

    /// BN `open_all_at`: everything on the mount opens, broken parts too.
    fn swing_open(&mut self, data: &VehicleCatalog, offset: [i16; 2]) {
        for i in 0..self.parts.len() {
            if self.parts[i].offset == offset && self.flag_bit(data, i, PartFlags::OPENABLE) {
                self.set_door(data, i, true);
            }
        }
    }
}

impl World<'_> {
    fn doors(&self) -> bool {
        self.in_wave(gates::VEH_ACCESS_DOORS)
    }

    pub(super) fn parts_data(&self) -> &VehicleCatalog {
        &self.fleet.as_ref().expect("active vehicle").data
    }

    /// The move cost of standing on a square on foot, or `None` if nobody
    /// can walk there. A vehicle can be walked on while it is parked with its
    /// engine off.
    pub fn foothold(&self, at: Point) -> Option<u16> {
        let Some(fleet) = &self.fleet else {
            return self.map.standing_cost(at);
        };
        let Some(tile) = fleet.sight.tile_at(at) else {
            return self.map.standing_cost(at);
        };
        let v = self.vehicle(tile.vehicle_id)?;
        if self.under_way(v) || !self.doors() || !self.vehicle_ground(&self.map, v, at) {
            return None;
        }
        if tile.mask & super::vision::TILE_BARRIER != 0 {
            None
        } else if tile.mask & super::vision::TILE_AISLE != 0 {
            Some(2)
        } else {
            Some(8)
        }
    }

    /// The square of vehicle `v` alone, on any map, also of another zone.
    pub(in crate::world) fn vehicle_foothold(
        &self,
        map: &Map<'_>,
        v: &Vehicle,
        at: Point,
    ) -> Option<u16> {
        self.mount_foothold(map, v, v.mount_at(at)?, at)
    }

    /// The same for a mount that is not on `at` yet.
    pub(super) fn mount_foothold(
        &self,
        map: &Map<'_>,
        v: &Vehicle,
        mount: [i16; 2],
        at: Point,
    ) -> Option<u16> {
        if !self.doors() || !self.vehicle_ground(map, v, at) {
            return None;
        }
        v.tread(self.parts_data(), mount)
    }

    /// Whether a diagonal step goes through the wall of a slanted vehicle: the
    /// two squares that it passes between are closed mounts side by side.
    pub fn vehicle_wall(&self, from: Point, to: Point) -> bool {
        if !self.doors() || from.x == to.x || from.y == to.y {
            return false;
        }
        let shared = [Point { x: from.x, y: to.y }, Point { x: to.x, y: from.y }];
        self.vehicle_closes(shared, [from, to])
    }

    /// The base moves of a step on foot, or `None` if it is blocked. A blocked
    /// vehicle square, a coffin uncovered under the walker or bars on either
    /// side cost nothing to leave. A companion cannot trade places onto them.
    pub fn walk_cost(&self, from: Point, to: Point) -> Option<u32> {
        let (dx, dy) = (to.x.abs_diff(from.x), to.y.abs_diff(from.y));
        if dx.max(dy) != 1 || self.vehicle_wall(from, to) {
            return None;
        }
        let start = if self.doors() && self.vehicle_at(from).is_some() {
            self.foothold(from).unwrap_or(0)
        } else {
            self.map.standing_cost(from).or_else(|| {
                (from == self.player
                    && (self.on_exhumed_grave(self.active_zone(), &self.map, from)
                        || self.between_bars(&self.map, from))
                    && self.npc_at(to).is_none())
                .then_some(0)
            })?
        };
        Some(
            self.distance
                .cost(start, self.foothold(to)?, dx == 1 && dy == 1),
        )
    }

    /// Aboard, or on foot on a mount that one can board. BN treats both alike.
    pub(in crate::world) fn in_vehicle(&self) -> bool {
        self.boarded_vehicle().is_some()
            || self.doors()
                && !self.is_riding()
                && self.vehicle_mount_flag(self.player, "BOARDABLE")
    }

    /// The same for a resident on his square.
    pub(in crate::world) fn npc_in_vehicle(&self, id: u32) -> bool {
        self.is_vehicle_passenger(id)
            || self.doors()
                && self.npc(id).is_some_and(|n| {
                    n.zone == self.active_zone() && self.vehicle_mount_flag(n.position, "BOARDABLE")
                })
    }

    /// Whether a working roof part lies over this square of the vehicle.
    pub(in crate::world) fn roofed_at(&self, v: &Vehicle, at: Point) -> bool {
        v.working(self.parts_data())
            .any(|(p, d)| d.flag_bits.has(PartFlags::ROOF) && v.position(p.offset) == Some(at))
            || v.mount_at(at)
                .is_some_and(|mount| v.occupies(at) && self.deck_covers(v, mount))
    }

    /// The floor of the next deck is the roof of this one.
    fn deck_covers(&self, v: &Vehicle, mount: [i16; 2]) -> bool {
        self.deck_above(v)
            .is_some_and(|deck| deck.is_floor(self.parts_data(), mount))
    }

    /// BN `refresh_insides` for the mount at `at`: a roof here, and a roof or
    /// a closed obstacle on each of the four neighbour mounts.
    pub(super) fn vehicle_cover(&self, v: &Vehicle, at: Point) -> bool {
        if let Some(fleet) = &self.fleet {
            if !fleet.sight.has_overlap && v.zone == self.active_zone() {
                return fleet.sight.tile_at(at).is_some_and(|t| {
                    t.vehicle_id == v.id && t.mask & super::vision::TILE_COVERED != 0
                });
            }
        }
        self.compute_vehicle_cover(v, at)
    }

    pub(super) fn compute_vehicle_cover(&self, v: &Vehicle, at: Point) -> bool {
        let data = self.parts_data();
        // BN asks the part installed last on the square, and a broken one is
        // outside whatever roof is above it.
        if self.doors()
            && v.parts
                .iter()
                .rev()
                .find(|p| v.position(p.offset) == Some(at))
                .is_some_and(|p| p.hp == 0)
        {
            return false;
        }
        let Some([x, y]) = v
            .working(data)
            .find_map(|(p, d)| {
                (d.flag_bits.has(PartFlags::ROOF) && v.position(p.offset) == Some(at))
                    .then_some(p.offset)
            })
            .or_else(|| {
                v.mount_at(at)
                    .filter(|&mount| v.occupies(at) && self.deck_covers(v, mount))
            })
        else {
            return false;
        };
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .into_iter()
            .all(|[dx, dy]: [i16; 2]| {
                let beside = [x.saturating_add(dx), y.saturating_add(dy)];
                let (dx, dy) = (i32::from(dx), i32::from(dy));
                self.deck_covers(v, beside)
                    || v.working(data).any(|(p, d)| {
                        i32::from(p.offset[0]) == i32::from(x) + dx
                            && i32::from(p.offset[1]) == i32::from(y) + dy
                            && (d.flag_bits.has(PartFlags::ROOF)
                                || d.flag_bits.has(PartFlags::OBSTACLE)
                                    && !(p.systems.is_open()
                                        && d.flag_bits.has(PartFlags::OPENABLE)))
                    })
            })
    }

    fn riding_blocks_vehicle_doors(&self) -> bool {
        self.ridden_animal()
            .is_some_and(|m| !m.has_monster_flag("MOUNTABLE_DOORS"))
    }

    /// A vehicle hides the terrain beneath it, even when it has no doors.
    /// BN picks a part before asking about ownership, locks or obstructions.
    pub(in crate::world) fn vehicle_door_target(&self, at: Point, open: bool) -> Option<bool> {
        let vehicle = self.vehicle_at(at)?;
        if !self.doors() || self.riding_blocks_vehicle_doors() {
            return Some(false);
        }
        let offset = vehicle.mount_at(at).expect("occupied square");
        Some(
            vehicle
                .next_door(
                    self.parts_data(),
                    offset,
                    open,
                    vehicle.occupies(self.player),
                )
                .is_some(),
        )
    }

    /// Why the survivor at `from` cannot open or close the door at `at`.
    /// `None` also if there is no vehicle or the game has no vehicle doors.
    pub fn door_refusal(&self, from: Point, at: Point, open: bool) -> Option<DoorRefusal> {
        self.door_check(from, at, open, Walker::Player)
    }

    fn door_check(&self, from: Point, at: Point, open: bool, actor: Walker) -> Option<DoorRefusal> {
        use DoorRefusal::*;
        // BN also works the doors of a vehicle that rolls.
        let v = self.vehicle_at(at).filter(|_| self.doors())?;
        if actor == Walker::Player && self.riding_blocks_vehicle_doors() {
            return Some(Riding);
        }
        let occupied = |p: Point| {
            p == self.player
                || self.npc_at(p).is_some()
                || self.zombies.iter().any(|z| z.position == p)
        };
        if !open && occupied(at) {
            return Some(Occupied(at));
        }
        let data = self.parts_data();
        let offset = v.mount_at(at).expect("occupied square");
        let inside = actor == Walker::Player && v.occupies(from);
        let Some(part) = v.next_door(data, offset, open, inside) else {
            return Some(if v.next_door(data, offset, open, true).is_some() {
                InsideOnly
            } else if !v
                .stack(data, offset)
                .iter()
                .any(|(_, d)| d.flags.contains("OPENABLE"))
            {
                Nothing
            } else if open {
                AlreadyOpen
            } else {
                AlreadyClosed
            });
        };
        if open {
            if self.door_fittings_enabled()
                && v.parts[part].systems.is_locked()
                && (actor != Walker::Player || !self.may_open_locked(v))
            {
                return Some(Locked);
            }
            return None;
        }
        v.leaves(data, part)
            .into_iter()
            .filter_map(|i| v.position(v.parts[i].offset))
            .find(|&p| occupied(p))
            .map(Occupied)
    }

    /// Open or close the door at `at` for somebody at `from`.
    pub(in crate::world) fn use_vehicle_door(
        &mut self,
        from: Point,
        at: Point,
        open: bool,
    ) -> bool {
        self.move_door(from, at, open, Walker::Player)
    }

    pub(in crate::world) fn move_door(
        &mut self,
        from: Point,
        at: Point,
        open: bool,
        actor: Walker,
    ) -> bool {
        if self.door_check(from, at, open, actor).is_some() {
            return false;
        }
        let Some(mut v) = self.vehicle_at(at).filter(|_| self.doors()).cloned() else {
            return false;
        };
        let data = self.parts_data().clone();
        let offset = v.mount_at(at).expect("occupied square");
        let inside = actor == Walker::Player && v.occupies(from);
        let part = v.next_door(&data, offset, open, inside).expect("checked");
        if open {
            v.swing_open(&data, offset);
        } else {
            v.set_door(&data, part, false);
        }
        let id = v.id;
        *self.vehicle_mut(id) = v;
        self.refresh_vehicle_sight();
        self.refresh_senses();
        true
    }

    /// Whether a walk into `at` from `from` first opens a door, also one that
    /// does not block.
    pub(in crate::world) fn door_ahead(&self, from: Point, at: Point) -> bool {
        self.vehicle_at(at)
            .filter(|v| self.doors() && v.speed == 0)
            .is_some_and(|v| {
                let offset = v.mount_at(at).expect("occupied square");
                v.next_door(self.parts_data(), offset, true, v.occupies(from))
                    .is_some()
            })
    }

    /// Whether a resident can open his way onto the square.
    pub(in crate::world) fn npc_can_open(&self, at: Point) -> bool {
        self.vehicle_at(at)
            .filter(|v| self.doors() && !self.under_way(v) && self.vehicle_ground(&self.map, v, at))
            .is_some_and(|v| {
                let data = self.parts_data();
                let offset = v.mount_at(at).expect("occupied square");
                v.barrier(data, offset).is_some()
                    && v.decider(data, offset)
                        .is_some_and(|i| v.flag(data, i, "OPENABLE"))
                    && v.next_door(data, offset, true, false).is_some_and(|i| {
                        !self.door_fittings_enabled() || !v.parts[i].systems.is_locked()
                    })
            })
    }

    /// The state of the door on a square, for the map view: `Some(true)` if
    /// it stands open. `None` without a working door.
    pub fn vehicle_door(&self, at: Point) -> Option<bool> {
        let v = self.vehicle_at(at).filter(|_| self.doors())?;
        v.stack(self.parts_data(), v.mount_at(at)?)
            .into_iter()
            .rfind(|(_, d)| d.flags.contains("OPENABLE"))
            .map(|(i, _)| v.parts[i].systems.is_open())
    }

    /// What a route has to know of every vehicle square of this zone.
    pub(in crate::world) fn vehicle_decks(&self, actor: Walker) -> BTreeMap<Point, Deck> {
        let mut decks = BTreeMap::new();
        if !self.doors() {
            return decks;
        }
        let riding = actor == Walker::Player && self.is_riding();
        for v in self.vehicles().filter(|v| v.zone == self.active_zone()) {
            let data = self.parts_data();
            for p in &v.parts {
                let Some(at) = v.position(p.offset) else {
                    continue;
                };
                if decks.contains_key(&at) {
                    continue;
                }
                let offset = p.offset;
                let closed_for_good = v
                    .decider(data, offset)
                    .is_some_and(|i| !v.flag(data, i, "OPENABLE"));
                let parked = !self.under_way(v) && self.vehicle_ground(&self.map, v, at);
                let shut = v.barrier(data, offset).is_some();
                // From another part of the vehicle, then from outside.
                let opens = [true, false].map(|inside| {
                    let Some(part) = v.next_door(data, offset, true, inside) else {
                        return false;
                    };
                    if self.door_fittings_enabled() && v.parts[part].systems.is_locked() {
                        match actor {
                            Walker::Player => {
                                if !self.may_open_locked(v) {
                                    return false;
                                }
                            }
                            Walker::Npc => return false,
                        }
                    }
                    match actor {
                        Walker::Player => true,
                        Walker::Npc => shut,
                    }
                });
                let mut leaves = Vec::new();
                if opens.contains(&true) {
                    let mut opened = BTreeSet::new();
                    for i in 0..v.parts.len() {
                        if v.parts[i].offset == offset && v.flag_bit(data, i, PartFlags::OPENABLE) {
                            opened.extend(v.leaves(data, i));
                        }
                    }
                    leaves = opened
                        .iter()
                        .copied()
                        .filter(|&i| !v.parts[i].systems.is_open())
                        .filter_map(|i| {
                            let other = v.parts[i].offset;
                            let still_closed = (0..v.parts.len()).any(|j| {
                                v.parts[j].offset == other
                                    && v.available(j)
                                    && v.flag_bit(data, j, PartFlags::OPENABLE)
                                    && !v.parts[j].systems.is_open()
                                    && !opened.contains(&j)
                            });
                            (!still_closed).then(|| v.position(other)).flatten()
                        })
                        .filter(|&p| p != at)
                        .collect();
                }
                decks.insert(
                    at,
                    Deck {
                        cost: (parked && !closed_for_good && !riding)
                            .then(|| v.aisle(data, offset)),
                        vehicle: v.id,
                        shut,
                        opens,
                        leaves,
                    },
                );
            }
        }
        decks
    }
}
