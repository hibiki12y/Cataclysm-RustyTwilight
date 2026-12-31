//! What a vehicle is for a monster: which mount blocks, who rides on it, how
//! heavy it is and how it moves one square without an engine.
use super::{damage::Blow, turned, Vehicle, World};
use crate::{random::Random, DamageType, Direction, Point};

/// Why a held vehicle does not fit into a pose.
#[derive(Clone, Copy, Debug)]
pub(super) enum Misfit {
    /// It would close over the survivor.
    Survivor,
    /// The square that it runs into, if that is the cause.
    Obstacle(Option<Point>),
}

/// Monsters on the mounts of a moving vehicle, filled when it departs. It is
/// empty between two actions and therefore not saved.
#[derive(Clone, Debug)]
pub(super) struct Stowaways {
    zone: String,
    /// Spawn index and mount.
    riders: Vec<(usize, [i16; 2])>,
}

impl Vehicle {
    /// Turn to `facing` with the mount of `part` on the square `held`.
    /// Imported vehicles may have their mounts relative to another pivot, so
    /// the held square decides where the origin lies.
    pub(super) fn turn_about(&mut self, part: usize, facing: Direction, held: Point) -> Option<()> {
        let (x, y) = turned(self.parts.get(part)?.offset.map(i32::from), facing);
        self.origin = Point {
            x: (i32::from(held.x) - x).try_into().ok()?,
            y: (i32::from(held.y) - y).try_into().ok()?,
        };
        self.facing = facing;
        Some(())
    }

    /// The mount that `turn_about` would put on `at`. It also knows a pose
    /// that reaches over the edge of the map.
    fn mount_after_turn(
        &self,
        part: usize,
        facing: Direction,
        held: Point,
        at: Point,
    ) -> Option<[i16; 2]> {
        let on = |offset: [i16; 2]| turned(offset.map(i32::from), facing);
        let pivot = on(self.parts.get(part)?.offset);
        let gap = (
            i32::from(at.x) - i32::from(held.x),
            i32::from(at.y) - i32::from(held.y),
        );
        let mut mounts = self.parts.iter().map(|p| p.offset);
        mounts.find(|&offset| {
            let (x, y) = on(offset);
            (x - pivot.0, y - pivot.1) == gap
        })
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

    /// Move a standing vehicle one square. Riders, passengers and a survivor
    /// on it go along. Nothing changes and the answer is false if something is
    /// in the way, if it rolls or if it hangs on a tow line.
    pub(in crate::world) fn nudge_vehicle(&mut self, id: u32, by: (i8, i8)) -> bool {
        let Some(old) = self.standing_vehicle(id).filter(|_| by != (0, 0)) else {
            return false;
        };
        let (Some(x), Some(y)) = (
            old.origin.x.checked_add_signed(i16::from(by.0)),
            old.origin.y.checked_add_signed(i16::from(by.1)),
        ) else {
            return false;
        };
        let old = old.clone();
        let carried = if self.boarded_vehicle().is_some_and(|v| v.id == id) {
            old.mount_at(self.player)
        } else {
            self.rider_mount(&old, self.player)
        };
        self.note_stowaways(&old);
        let mut moved = old.clone();
        moved.origin = Point { x, y };
        if carried.is_none() && moved.occupies(self.player)
            || self.bump(&old, &moved, &mut 0).is_some()
        {
            self.forget_stowaways();
            return false;
        }
        self.settle_nudge(moved, carried);
        true
    }

    /// BN `get_move_dir` in `game::grabbed_veh_move`: turn the held vehicle to
    /// `facing` and put its held part on the square `held`. Only the squares
    /// where it ends count, not the way there, and the survivor, who steps to
    /// `dest`, is not in the way. A pull by the rear can leave a mount over
    /// `dest`. The survivor then stands in it, so it must be one to stand in.
    pub(super) fn drag_to(
        &mut self,
        id: u32,
        part: usize,
        facing: Direction,
        held: Point,
        dest: Point,
    ) -> Result<(), Misfit> {
        let Some(old) = self.standing_vehicle(id).cloned() else {
            return Err(Misfit::Obstacle(None));
        };
        self.note_stowaways(&old);
        let over = old.mount_after_turn(part, facing, held, dest);
        if over.is_some_and(|mount| !self.leaves_room(&old, mount, dest)) {
            self.forget_stowaways();
            return Err(Misfit::Survivor);
        }
        let mut moved = old.clone();
        // An imported pivot need not be an occupied mount, but a save has the
        // origin of every vehicle on its map.
        if moved.turn_about(part, facing, held).is_none() || self.map.at(moved.origin).is_none() {
            self.forget_stowaways();
            return Err(Misfit::Obstacle(None));
        }
        let mut squares = moved.parts.iter().map(|p| moved.position(p.offset));
        let hit = squares.find(|at| !at.is_some_and(|at| self.open_square(&moved, at).is_some()));
        let hit = hit.or_else(|| self.high_obstacle(&moved));
        if let Some(hit) = hit {
            self.forget_stowaways();
            return Err(Misfit::Obstacle(hit));
        }
        self.settle_nudge(moved, None);
        Ok(())
    }

    /// Whether the survivor can stand on `mount` of `v` once it lies over `at`.
    /// A saved game asks the same.
    fn leaves_room(&self, v: &Vehicle, mount: [i16; 2], at: Point) -> bool {
        let fleet = self.fleet.as_ref().expect("enabled");
        let ridden = fleet
            .stowaways
            .as_ref()
            .is_some_and(|s| s.riders.iter().any(|&(_, offset)| offset == mount));
        !v.engine_on && !ridden && self.mount_foothold(&self.map, v, mount, at).is_some()
    }

    /// A vehicle that can be moved by hand: it stands and hangs on no line.
    fn standing_vehicle(&self, id: u32) -> Option<&Vehicle> {
        self.vehicle(id)
            .filter(|v| v.folded_item.is_none() && v.speed == 0 && v.tow_hook().is_none())
    }

    /// Put a vehicle in its new pose. `carried` is the mount of a survivor who
    /// goes along.
    fn settle_nudge(&mut self, moved: Vehicle, carried: Option<[i16; 2]>) {
        let id = moved.id;
        self.shed_vehicle_cables(id);
        let mut v = self.vehicle(id).expect("checked").clone();
        v.origin = moved.origin;
        v.facing = moved.facing;
        self.carry_stowaways(&v);
        self.forget_stowaways();
        self.carry_decks(&v);
        let departure = self.player;
        if let Some(at) = carried.and_then(|offset| v.position(offset)) {
            self.player = at;
        }
        if self.boarded_vehicle().is_some_and(|aboard| aboard.id == id) {
            self.move_passengers(&v);
        }
        *self.vehicle_mut(id) = v;
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
        self.refresh_senses();
        if self.player != departure {
            self.rider_scent(departure);
        }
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
        if v.engine_on && self.drive_source(&v, &data, 2).is_none() {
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
