//! What a vehicle is for a monster: which mount blocks, who rides on it, how
//! heavy it is and how it moves one square without an engine.
use super::{damage::Blow, turned, PartDefinition, Vehicle, VehiclePart, World};
use crate::{
    catalog::flags::PartFlags, random::Random, world::gates, DamageType, Direction, Point,
};

fn is_hull_or_floor(def: &PartDefinition) -> bool {
    def.location == "under"
        || def.flag_bits.has(PartFlags::FLOATS)
        || def.flag_bits.has(PartFlags::AISLE)
}

fn is_blocking_superstructure(part: &VehiclePart, def: &PartDefinition) -> bool {
    !is_hull_or_floor(def)
        && def.flag_bits.has(PartFlags::OBSTACLE)
        && !(part.systems.is_open() && def.flag_bits.has(PartFlags::OPENABLE))
}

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

    /// Working parts on `(id, at)` eligible for a horizontal bash blow.
    /// Excludes underbody, flotation, and floor/aisle parts whenever a working
    /// blocking superstructure part exists (or any non-hull/floor part when
    /// `!allow_hull`). An exterior `AQUATIC` attacker in `DEEP_WATER` may hit
    /// the hull directly once no blocking superstructure remains above it.
    pub(in crate::world) fn vehicle_bash_parts(
        &self,
        id: u32,
        at: Point,
        allow_hull: bool,
    ) -> Vec<usize> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let all: Vec<(usize, &VehiclePart, &PartDefinition)> = self
            .parts_on(at)
            .filter(|(v, _, p)| *v == id && p.hp > 0)
            .map(|(_, i, p)| (i, p, fleet.data.part_def(p)))
            .collect();
        if all.is_empty() {
            return Vec::new();
        }
        let blocking: Vec<usize> = all
            .iter()
            .filter(|(_, p, d)| is_blocking_superstructure(p, d))
            .map(|(i, _, _)| *i)
            .collect();
        if !blocking.is_empty() {
            return blocking;
        }
        if !allow_hull {
            let non_hull: Vec<usize> = all
                .iter()
                .filter(|(_, _, d)| !is_hull_or_floor(d))
                .map(|(i, _, _)| *i)
                .collect();
            if !non_hull.is_empty() {
                return non_hull;
            }
        }
        all.into_iter().map(|(i, _, _)| i).collect()
    }

    /// Minimum bash force threshold of one vehicle part, matching `Blow::against`.
    pub(in crate::world) fn vehicle_part_bash_threshold(&self, id: u32, part: usize) -> u16 {
        let Some(fleet) = &self.fleet else {
            return 0;
        };
        self.vehicle(id)
            .and_then(|v| v.parts.get(part))
            .map_or(0, |p| (fleet.data.part_def(p).durability / 10).min(20))
    }

    /// True if a bash blow of `force` can deal at least 1 damage to any
    /// eligible working part on `(id, at)` (or its working armor shield),
    /// matching `pierce_mount` (`vehicles/damage.rs:594-602`) and
    /// `Blow::against` (`vehicles/damage.rs:41-49`): `armor` receives
    /// `Blow::new(Bash, force, 0)`, and the hit part receives
    /// `Blow::new(Bash, rest, 0)` where `rest` subtracts `armor.resist(Bash)`
    /// before checking the part's durability threshold when `!exposed`.
    pub(in crate::world) fn vehicle_bash_can_damage(
        &self,
        id: u32,
        at: Point,
        force: u16,
        allow_hull: bool,
    ) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let Some(v) = self.vehicle(id) else {
            return false;
        };
        let Some(offset) = v.mount_at(at) else {
            return false;
        };
        let armor = v.parts.iter().find_map(|p| {
            let def = fleet.data.part_def(p);
            (p.hp > 0 && p.offset == offset && def.flag_bits.has(PartFlags::ARMOR)).then_some(def)
        });
        let hits = |amount: u16, target: &PartDefinition| {
            amount >= (target.durability / 10).min(20) && amount > target.resist(DamageType::Bash)
        };
        self.vehicle_bash_parts(id, at, allow_hull)
            .into_iter()
            .any(|i| {
                let def = fleet.data.part_def(&v.parts[i]);
                let exposed = def.flag_bits.has(PartFlags::ROOF) || def.location == "on_roof";
                let rest = match armor {
                    Some(a) if !exposed => force.saturating_sub(a.resist(DamageType::Bash)),
                    _ => force,
                };
                armor.is_some_and(|a| hits(force, a)) || hits(rest, def)
            })
    }

    /// True when `at` lies on a vehicle mount covered by a working `ROOF` part
    /// on its deck or by an upper deck above it.
    pub(in crate::world) fn vehicle_roofed_interior(&self, at: Point) -> bool {
        self.vehicle_at(at).is_some_and(|v| self.roofed_at(v, at))
    }

    /// Active-zone vehicle mounts imposing extra sound loss (`MONSTER_SHIPBOARD`):
    /// closed opaque blocking mounts add `24`, transparent blocking mounts add
    /// `10`, and open doors or walkable interior mounts add `0`.
    pub(in crate::world) fn vehicle_sound_tiles(&self) -> Vec<(Point, u8)> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let active = self.active_zone();
        let mut out = Vec::new();
        if !fleet.sight.has_overlap {
            let mut seen = std::collections::HashSet::new();
            for v in self.vehicles().filter(|v| v.zone == active) {
                for part in &v.parts {
                    let Some(at) = v.position(part.offset) else {
                        continue;
                    };
                    if !seen.insert(at) {
                        continue;
                    }
                    if let Some(tile) = fleet.sight.tile_at(at) {
                        let loss = if tile.mask & super::vision::TILE_BARRIER == 0 {
                            0
                        } else if tile.mask & super::vision::TILE_OPAQUE != 0 {
                            24
                        } else {
                            10
                        };
                        if loss > 0 {
                            out.push((at, loss));
                        }
                    }
                }
            }
            return out;
        }
        // Single O(parts) pass per vehicle when vehicles overlap: group mount
        // barrier/opacity state directly instead of calling v.barrier/v.hides.
        struct MountSound {
            at: Point,
            best_obs: Option<((u8, usize), bool)>,
            last_obs: Option<bool>,
            opaque_openable_closed: bool,
            opaque_solid: bool,
            first_openable: Option<((u8, usize), bool)>,
        }
        let mut mounts: std::collections::HashMap<[i16; 2], MountSound> =
            std::collections::HashMap::new();
        for v in self.vehicles().filter(|v| v.zone == active) {
            mounts.clear();
            for (i, part) in v.parts.iter().enumerate() {
                let Some(at) = v.position(part.offset) else {
                    continue;
                };
                let entry = mounts.entry(part.offset).or_insert(MountSound {
                    at,
                    best_obs: None,
                    last_obs: None,
                    opaque_openable_closed: false,
                    opaque_solid: false,
                    first_openable: None,
                });
                let def = fleet.data.part_def(part);
                let working = part.hp > 0;
                let bits = def.flag_bits;
                let is_obs = bits.has(PartFlags::OBSTACLE);
                let is_openable = bits.has(PartFlags::OPENABLE);
                let is_open_door = is_openable && part.systems.is_open();
                let is_opaque = bits.has(PartFlags::OPAQUE);
                let key = (def.location_rank, usize::MAX - i);
                entry.last_obs = (working && is_obs).then_some(is_open_door);
                if working {
                    if is_obs && entry.best_obs.map_or(true, |(best, _)| key < best) {
                        entry.best_obs = Some((key, is_open_door));
                    }
                    if is_openable && entry.first_openable.map_or(true, |(best, _)| key < best) {
                        entry.first_openable = Some((key, part.systems.is_open()));
                    }
                    if is_opaque {
                        if is_openable {
                            if !part.systems.is_open() {
                                entry.opaque_openable_closed = true;
                            }
                        } else {
                            entry.opaque_solid = true;
                        }
                    }
                }
            }
            for m in mounts.values() {
                let is_open_door = m.last_obs.or_else(|| m.best_obs.map(|(_, open)| open));
                let Some(false) = is_open_door else {
                    continue;
                };
                let solid_hidden =
                    m.opaque_solid && !m.first_openable.is_some_and(|(_, open)| open);
                let opaque = m.opaque_openable_closed || solid_hidden;
                out.push((m.at, if opaque { 24 } else { 10 }));
            }
        }
        out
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
    /// stand on a boardable part of this particular vehicle (or, from
    /// `MONSTER_SHIPBOARD`, any interior walkable mount of `v`).
    fn rider_mount(&self, v: &Vehicle, at: Point) -> Option<[i16; 2]> {
        if self.vehicle_at(at)?.id != v.id {
            return None;
        }
        let rides = self.mount_has(at, "BOARDABLE")
            || self.in_wave(gates::MONSTER_SHIPBOARD) && self.blocking_vehicle(at).is_none();
        rides.then(|| v.mount_at(at)).flatten()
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
        let boat_drag = self.in_wave(crate::world::gates::VEH_BOAT_DRY_DRAG)
            && self
                .fleet
                .as_ref()
                .is_some_and(|f| moved.is_boat_only(&f.data));
        let mut squares = moved.parts.iter().map(|p| moved.position(p.offset));
        let hit = squares.find(|at| {
            !at.is_some_and(|at| {
                self.open_square(&moved, at).is_some()
                    || boat_drag && super::road(&self.map, at) && !self.square_taken(&moved, at)
            })
        });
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

    #[cfg(test)]
    pub(in crate::world) fn rotate_for_test(&mut self, id: u32, facing: Direction, held: Point) {
        let dest = self.player;
        self.drag_to(id, 0, facing, held, dest)
            .expect("test boat rotates freely on deep water");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, vehicles::VehicleCatalog, Calendar, Cell, Map, Wave};
    use serde_json::json;

    /// Verifies the single-pass `O(parts)` overlap branch of
    /// `vehicle_sound_tiles` matches `v.barrier` + `v.hides` for opaque walls
    /// (24), windshields (10), and closed/open doors (24 -> 0) when two
    /// vehicles overlap the same coordinates.
    #[test]
    fn overlap_sound_tiles_match_rules() {
        let rows = json!([
            {"type":"vehicle_part","id":"ov_frame","item":"frame","location":"structure",
                "symbol":"h","durability":400,"flags":["INITIAL_PART","MOUNTABLE"]},
            {"type":"vehicle_part","id":"ov_wall","item":"sheet_metal","location":"center",
                "symbol":"#","durability":120,"flags":["OPAQUE","OBSTACLE"]},
            {"type":"vehicle_part","id":"ov_glass","item":"sheet_metal","location":"center",
                "symbol":"\"","durability":120,"flags":["OBSTACLE","WINDOW"]},
            {"type":"vehicle_part","id":"ov_door","item":"frame","location":"center",
                "symbol":"+","durability":240,"flags":["OBSTACLE","OPAQUE","OPENABLE","BOARDABLE"]},
            {"type":"vehicle","id":"ov_box","name":"ov box","parts":[
                {"x":0,"y":0,"parts":["ov_frame","ov_wall"]},
                {"x":1,"y":0,"parts":["ov_frame","ov_glass"]},
                {"x":2,"y":0,"parts":["ov_frame","ov_door"]}
            ]}
        ]);
        let vcat = VehicleCatalog::from_json(&rows.to_string()).unwrap();
        let d = data();
        let floor = Cell {
            terrain: d.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(d, 20, 20, vec![floor; 400]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(&vcat, Calendar::new(15, 12, 30).unwrap())
            .unwrap();
        let id_a = w
            .spawn_vehicle("ov_box", Point { x: 8, y: 8 }, Direction::East, 0)
            .unwrap();
        let mut dup = w.vehicle(id_a).unwrap().clone();
        dup.id = id_a + 100;
        let door_idx = dup.parts.iter().position(|p| p.part == "ov_door").unwrap();
        dup.parts[door_idx].systems.set_open(true);
        w.fleet.as_mut().unwrap().state.vehicles.push(dup);
        w.refresh_vehicle_sight();
        assert!(w.fleet.as_ref().unwrap().sight.has_overlap);
        let max_at = |tiles: &[(Point, u8)], p: Point| {
            tiles
                .iter()
                .filter(|&&(at, _)| at == p)
                .map(|&(_, v)| v)
                .max()
                .unwrap_or(0)
        };
        let tiles = w.vehicle_sound_tiles();
        assert_eq!(max_at(&tiles, Point { x: 8, y: 8 }), 24);
        assert_eq!(max_at(&tiles, Point { x: 9, y: 8 }), 10);
        // Closed door on id_a still blocks sound even though dup's door is open.
        assert_eq!(max_at(&tiles, Point { x: 10, y: 8 }), 24);
        let door_a = w
            .vehicle(id_a)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "ov_door")
            .unwrap();
        w.vehicle_mut(id_a).parts[door_a].systems.set_open(true);
        w.refresh_vehicle_sight();
        assert_eq!(max_at(&w.vehicle_sound_tiles(), Point { x: 10, y: 8 }), 0);
    }
}
