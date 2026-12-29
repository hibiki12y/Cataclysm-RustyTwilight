//! What a vehicle is for a monster: which mount blocks, who rides on it, how
//! heavy it is and how it moves one square without an engine.
use super::{damage::Blow, turned, Vehicle, World};
use crate::{random::Random, DamageType, Direction, Point};

/// Monsters on the mounts of a moving vehicle, filled when it departs. It is
/// empty between two actions and therefore not saved.
#[derive(Clone, Debug)]
pub(super) struct Stowaways {
    zone: String,
    /// Spawn index and mount.
    riders: Vec<(usize, [i16; 2])>,
}

impl Vehicle {
    /// Keep the grabbed square fixed in map coordinates. Imported vehicles
    /// may already have their mount offsets relative to a different pivot.
    fn align_push(&mut self, part: usize, facing: Direction) -> Option<()> {
        let offset = self.parts.get(part)?.offset;
        // A straight push (including backing up) needs no turn. A single
        // mount has nothing to swing around the hand.
        let (dx, dy) = turned([1, 0], self.facing);
        if self.facing == facing
            || turned([1, 0], facing) == (-dx, -dy)
            || self.parts.iter().all(|p| p.offset == offset)
        {
            return Some(());
        }
        let held = self.position(offset)?;
        let (x, y) = turned(offset.map(i32::from), facing);
        self.origin = Point {
            x: (i32::from(held.x) - x).try_into().ok()?,
            y: (i32::from(held.y) - y).try_into().ok()?,
        };
        self.facing = facing;
        Some(())
    }
}

impl World<'_> {
    fn parts_on(&self, at: Point) -> impl Iterator<Item = (u32, usize, &super::VehiclePart)> {
        self.vehicle_at(at).into_iter().flat_map(move |v| {
            let offset = v.mount_at(at);
            v.parts
                .iter()
                .enumerate()
                .filter(move |(_, p)| Some(p.offset) == offset)
                .map(|(i, p)| (v.id, i, p))
        })
    }

    /// BN `vehicle::print_part_list`: the parts of the mount on `p`, each
    /// with the brackets that mark armor `(`, structure `[` or others `-`.
    pub fn mount_part_list(&self, p: Point) -> Vec<(char, &str)> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        self.parts_on(p)
            .map(|(_, _, part)| {
                let def = fleet.data.part_def(part);
                let kind = if def.flags.contains("ARMOR") {
                    '('
                } else if def.location == "structure" {
                    '['
                } else {
                    '-'
                };
                (kind, part.part.as_str())
            })
            .collect()
    }

    /// Whether the mount on `at` has a working part with `flag`.
    pub(in crate::world) fn mount_has(&self, at: Point, flag: &str) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.parts_on(at)
            .any(|(_, _, p)| p.hp > 0 && fleet.data.parts()[&p.part].flags.contains(flag))
    }

    /// The vehicle whose mount on `at` blocks a walker.
    pub(in crate::world) fn blocking_vehicle(&self, at: Point) -> Option<u32> {
        let fleet = self.fleet.as_ref()?;
        let v = self.vehicle_at(at)?;
        v.barrier(&fleet.data, v.mount_at(at)?).map(|_| v.id)
    }

    /// Part indices of the mount on `at` with health left.
    pub(in crate::world) fn working_parts(&self, id: u32, at: Point) -> Vec<usize> {
        self.parts_on(at)
            .filter(|(v, _, p)| *v == id && p.hp > 0)
            .map(|(_, i, _)| i)
            .collect()
    }

    pub(in crate::world) fn mount_health(&self, id: u32, at: Point) -> u64 {
        self.parts_on(at)
            .filter(|(v, _, _)| *v == id)
            .map(|(_, _, p)| u64::from(p.hp))
            .sum()
    }

    /// BN `total_mass`: parts, fuel, cargo and, on this vehicle, the people.
    pub(in crate::world) fn shoved_mass(&self, id: u32) -> Option<u64> {
        let v = self.vehicle(id).filter(|v| v.folded_item.is_none())?;
        let data = &self.fleet.as_ref()?.data;
        let mut mass = self.vehicle_mass_mg(v, data);
        if self.boarded_vehicle().is_some_and(|aboard| aboard.id == id) {
            mass = mass.saturating_add(self.aboard_mass_mg());
        }
        Some(mass)
    }

    pub(super) fn is_stowaway(&self, slot: usize) -> bool {
        self.fleet
            .as_ref()
            .and_then(|f| f.stowaways.as_ref())
            .is_some_and(|s| s.riders.iter().any(|&(rider, _)| rider == slot))
    }

    /// `mount_at` converts any nearby square to an offset. A rider must
    /// stand on a boardable part of this particular vehicle.
    fn rider_mount(&self, v: &Vehicle, at: Point) -> Option<[i16; 2]> {
        if self.vehicle_at(at)?.id != v.id || !self.mount_has(at, "BOARDABLE") {
            return None;
        }
        v.mount_at(at)
    }

    /// Who stands on a `BOARDABLE` mount of `v` rides with it.
    pub(super) fn note_stowaways(&mut self, v: &Vehicle) {
        if !self.monsters_meet_vehicles() || v.zone != self.active_zone() {
            return;
        }
        let ridden = self.ridden_slot();
        let riders = self
            .zombies
            .iter()
            .filter(|m| Some(m.spawn_index) != ridden)
            .filter_map(|m| Some((m.spawn_index, self.rider_mount(v, m.position)?)))
            .collect();
        let zone = v.zone.clone();
        self.fleet.as_mut().expect("enabled").stowaways = Some(Stowaways { zone, riders });
    }

    /// Put the riders on their mounts of the pose of `v`.
    pub(super) fn carry_stowaways(&mut self, v: &Vehicle) {
        let Some(list) = self.fleet.as_ref().and_then(|f| f.stowaways.clone()) else {
            return;
        };
        if list.zone != v.zone || v.zone != self.active_zone() {
            return;
        }
        for (slot, offset) in list.riders {
            if let (Some(index), Some(at)) = (self.monster_index(slot), v.position(offset)) {
                self.zombies[index].position = at;
            }
        }
    }

    pub(super) fn forget_stowaways(&mut self) {
        if let Some(fleet) = &mut self.fleet {
            fleet.stowaways = None;
        }
    }

    /// Trace each mount to its position about the hand. A swinging wheel
    /// may brush the jamb, but cannot cross a wall or slip between two corners.
    /// The subsequent step still needs both corners clear, as in a drive.
    /// The error is the square in the way, if it is on this map.
    fn clear_swing(&self, old: &Vehicle, start: &Vehicle) -> Result<(), Option<Point>> {
        let open = |at| at != self.player && self.open_square(start, at).is_some();
        for part in &old.parts {
            let to = start.position(part.offset).ok_or(None)?;
            let mut prev = old.position(part.offset).expect("registered mount");
            for at in prev.line_to(to) {
                if !open(at) {
                    return Err(Some(at));
                }
                let side = Point { x: prev.x, y: at.y };
                if prev.x != at.x
                    && prev.y != at.y
                    && !open(side)
                    && !open(Point { x: at.x, y: prev.y })
                {
                    return Err(Some(side));
                }
                prev = at;
            }
        }
        Ok(())
    }

    /// Move a standing vehicle one square. Riders, passengers and a survivor
    /// on it go along. Nothing changes and the answer is false if something is
    /// in the way, if it rolls or if it hangs on a tow line.
    pub(in crate::world) fn nudge_vehicle(&mut self, id: u32, by: (i8, i8)) -> bool {
        self.nudge_from(id, by, None).is_ok()
    }

    /// Turn a hand-pushed vehicle about the held mount before advancing one
    /// square. A pull or a shove by a creature keeps the original heading.
    /// The error is the square that it ran into, if that was the cause.
    pub(super) fn nudge_from(
        &mut self,
        id: u32,
        by: (i8, i8),
        pivot: Option<(usize, Direction)>,
    ) -> Result<(), Option<Point>> {
        let Some(old) = self.vehicle(id).filter(|v| v.folded_item.is_none()) else {
            return Err(None);
        };
        if by == (0, 0) || old.speed != 0 || old.tow_hook().is_some() {
            return Err(None);
        }
        let mut start = old.clone();
        if let Some((part, facing)) = pivot {
            if start.align_push(part, facing).is_none() {
                return Err(None);
            }
        }
        let (Some(x), Some(y)) = (
            start.origin.x.checked_add_signed(i16::from(by.0)),
            start.origin.y.checked_add_signed(i16::from(by.1)),
        ) else {
            return Err(None);
        };
        // A native pivot need not be an occupied mount, but the save
        // still requires the vehicle's origin to be on this map.
        if pivot.is_some() && self.map.at(Point { x, y }).is_none() {
            return Err(None);
        }
        let old = old.clone();
        let aboard = self.boarded_vehicle().is_some_and(|v| v.id == id);
        let carried = if aboard {
            old.mount_at(self.player)
        } else {
            self.rider_mount(&old, self.player)
        };
        self.note_stowaways(&old);
        if start.facing != old.facing {
            if let Err(hit) = self.clear_swing(&old, &start) {
                self.forget_stowaways();
                return Err(hit);
            }
        }
        let mut moved = old;
        moved.origin = Point { x, y };
        moved.facing = start.facing;
        if carried.is_none() && moved.occupies(self.player) {
            self.forget_stowaways();
            return Err(None);
        }
        if let Some((_, hit)) = self.obstruction(&start, &moved, &mut 0) {
            self.forget_stowaways();
            return Err(hit);
        }
        self.shed_vehicle_cables(id);
        let mut v = self.vehicle(id).expect("checked").clone();
        v.origin = moved.origin;
        v.facing = moved.facing;
        self.carry_stowaways(&v);
        self.forget_stowaways();
        let departure = self.player;
        if let Some(at) = carried.and_then(|offset| v.position(offset)) {
            self.player = at;
        }
        if aboard {
            self.move_passengers(&v);
        }
        *self.vehicle_mut(id) = v;
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
        self.refresh_senses();
        if self.player != departure {
            self.rider_scent(departure);
        }
        Ok(())
    }

    /// BN `vehicle::smash` after a shove: 99 of 1000 working parts lose less
    /// than `percent` of their durability, with no resistance and no armor.
    pub(in crate::world) fn scratch_vehicle(&mut self, id: u32, percent: u64, rolls: &mut Random) {
        let Some(mut v) = self.vehicle(id).cloned() else {
            return;
        };
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let before: Vec<_> = v.parts.iter().map(|p| p.hp).collect();
        for index in 0..v.parts.len() {
            let def = &data.parts()[&v.parts[index].part];
            if v.parts[index].hp == 0 || def.flags.contains("NOSMASH") || rolls.below(1000) >= 99 {
                continue;
            }
            let span = u64::from(def.durability) * percent;
            if span == 0 {
                continue;
            }
            let loss = (rolls.below(span) / 100) as u16;
            if loss > 0 {
                self.strike_part(&mut v, &data, index, Blow::new(DamageType::True, loss, 0));
            }
        }
        let items = self.map.catalog();
        v.battery_j = v.battery_j.min(v.capacity(&data, items));
        if v.engine_on && v.source(&data, 2).is_none() {
            v.halt(&data, items);
        }
        *self.vehicle_mut(id) = v;
        if self.blast_damage_enabled() {
            self.spill_broken_cargo(id, &before, None);
        }
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
        self.settle_broken_parts();
    }

    pub(in crate::world) fn tell_shove(&mut self, monster: String, vehicle: u32) {
        if let Some(fleet) = &mut self.fleet {
            fleet.shoves.push((monster, vehicle));
        }
    }

    /// The monsters that shoved a vehicle where the survivor saw it, in the
    /// last action, each as the id of its kind and the vehicle.
    pub fn last_shoves(&self) -> &[(String, u32)] {
        self.fleet.as_ref().map_or(&[], |f| &f.shoves)
    }

    pub(in crate::world) fn forget_shoves(&mut self) {
        if let Some(fleet) = &mut self.fleet {
            fleet.shoves.clear();
        }
    }
}
