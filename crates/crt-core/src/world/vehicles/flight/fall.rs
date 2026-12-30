//! What has neither a floor nor enough lift falls, after BN
//! `check_falling_or_floating`, `act_on_map`, `part_collision` and
//! `shake_vehicle`. A fall ends in the turn in which it begins.
use super::super::propulsion::GRAVITY;
use super::super::{damage::Blow, drive::VehicleReport, Vehicle, VehicleCatalog, World};
use crate::{
    overmap::Vertical, random::Random, world::mood::Culprit,
    world::settlement::construction::aloft::FloorSource, BodyPart, DamageType, InjuryKind, Point,
};
use anyhow::Result;
use std::collections::BTreeSet;

/// BN `tile_height` in metres.
const FLOOR_HEIGHT: f64 = 4.0;
/// BN `impulse_to_damage`: newton seconds for one point of damage.
const IMPULSE_PER_DAMAGE: f64 = 10.0;
/// BN `mps_to_mph` in `shake_vehicle`.
const SHAKE: f64 = 2.24;
/// The mass of a body in kg that a vehicle comes down on.
const BODY: f64 = 81.5;

/// The end of a fall, for the client. Not saved.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Plunge {
    pub vehicle: u32,
    pub floors: u8,
    /// Parts that broke.
    pub broken: u16,
    /// The survivor was on board, and lost so much health.
    pub hurt: Option<u16>,
    /// No belt held the survivor.
    pub thrown: bool,
}

/// The damage that a mount and what it hits take from a hit at `mps`.
fn blow(mass: f64, other: f64, bounce: f64, mps: f64) -> f64 {
    mass * other / (mass + other) * (1.0 + bounce) * mps / IMPULSE_PER_DAMAGE
}

/// The damage of a rotor blade, which BN lets hit at 20385 cm/s, to a body.
pub(in crate::world::vehicles) const ROTOR_BLOW: u32 = 1200;

impl World<'_> {
    /// Whether the mount of this part hits something with a turning rotor.
    pub(in crate::world::vehicles) fn rotor_strikes(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        index: usize,
    ) -> bool {
        let mount = v.parts[index].offset;
        v.engine_on
            && v.working(data)
                .any(|(p, d)| p.offset == mount && d.has_flag("ROTOR"))
    }

    /// The rotors of a mount break, and the vehicle stops where it is.
    pub(in crate::world::vehicles) fn break_rotor(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        index: usize,
    ) {
        let mount = v.parts[index].offset;
        for i in 0..v.parts.len() {
            if v.parts[i].offset == mount && data.part_def(&v.parts[i]).has_flag("ROTOR") {
                self.strike_part(v, data, i, Blow::crash(u16::MAX));
            }
        }
        v.speed = 0;
    }

    /// The people on board of an aircraft that hits something at this speed.
    pub(in crate::world::vehicles) fn crash_riders(
        &mut self,
        v: &Vehicle,
        data: &VehicleCatalog,
        speed: i8,
    ) {
        let mut rolls = self.flight_rolls(v.id);
        let mps = f64::from(speed.unsigned_abs()) * super::SQUARE_MPS;
        self.shake_riders(v, data, mps, &mut rolls);
    }

    pub fn plunge(&self) -> Option<Plunge> {
        self.fleet.as_ref()?.plunge
    }

    fn flight_rolls(&self, id: u32) -> Random {
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let tag = Random(seed ^ 0x666c_6967_6874).next();
        Random(tag ^ self.elapsed_moves ^ u64::from(id) << 40)
    }

    /// Let the vehicle fall if nothing holds it. When something stops the
    /// change of floors, such as a lit explosive, it hangs on until the next
    /// turn.
    pub(super) fn settle_flight(&mut self, id: u32) {
        let Some(v) = self.vehicle(id) else { return };
        if v.zone != self.active_zone() || self.map.elevation() == 0 || !self.adrift(v) {
            return;
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let flies = self
            .aircraft(v, &data)
            .is_some_and(|flight| flight.flies_at(v.speed));
        if flies {
            return;
        }
        let mut next = self.clone();
        if next.plummet(id, &data).is_ok_and(|fell| fell) {
            *self = next;
        }
    }

    fn plummet(&mut self, id: u32, data: &VehicleCatalog) -> Result<bool> {
        let mut rolls = self.flight_rolls(id);
        let mut v = self.vehicle(id).expect("checked").clone();
        let health = self.hp;
        let aboard = self.boarded_vehicle().map(|b| b.id) == Some(id);
        let mass = self.propulsion_mass_kg(&v, data).max(1.0);
        let mut report = VehicleReport::default();
        let mut floors = 0_u8;
        let speed = |floors: u8| (2.0 * GRAVITY * FLOOR_HEIGHT * f64::from(floors)).sqrt();
        while self.adrift(&v) {
            let next = self.ensure_floor(&v.zone, Vertical::Down, FloorSource::Bare)?;
            floors += 1;
            let hit = blow(mass, BODY, 0.3, speed(floors)) as u32;
            let squares: BTreeSet<_> = v
                .parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .collect();
            self.with_parked_area(&next, |world| world.hit_below(&squares, hit));
            self.fly_to_floor(&mut v, data, &next, &mut report)?;
        }
        if floors == 0 {
            return Ok(false);
        }
        self.sweep_air();
        let mps = speed(floors);
        self.hold_blows();
        self.strike_ground(&mut v, data, mass, mps, &mut rolls);
        v.halt(data, self.map.catalog());
        v.systems.coast = None;
        v.stop_autopilot_if_active();
        let thrown = self.shake_riders(&v, data, mps, &mut rolls);
        let broken = self.commit_ride(v).len();
        self.fleet.as_mut().expect("enabled").plunge = Some(Plunge {
            vehicle: id,
            floors,
            broken: broken.min(usize::from(u16::MAX)) as u16,
            hurt: aboard.then(|| health.saturating_sub(self.hp)),
            thrown,
        });
        Ok(true)
    }

    /// Whoever is under a falling vehicle is hit and, if alive, pushed out.
    /// The floor below is the active one here.
    fn hit_below(&mut self, squares: &BTreeSet<Point>, damage: u32) {
        let slots: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| squares.contains(&m.position))
            .map(|m| m.spawn_index)
            .collect();
        for slot in slots {
            if let Some(index) = self.monster_index(slot) {
                self.land_harm(index, Culprit::Character, |world| {
                    world.finish_strike(index, damage)
                });
            }
            if let Some(index) = self.monster_index(slot) {
                if let Some(at) = self.clear_of(squares, self.zombies[index].position) {
                    self.zombies[index].position = at;
                }
            }
        }
        let zone = self.active_zone().to_owned();
        let people: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == zone && squares.contains(&n.position))
            .map(|n| (n.id, n.position))
            .collect();
        for (id, from) in people {
            self.hurt_npc(id, damage.min(u32::from(u16::MAX)) as u16);
            if self.npc(id).is_some_and(|n| n.alive()) {
                if let Some(at) = self.clear_of(squares, from) {
                    self.npc_mut(id).position = at;
                }
            }
        }
    }

    /// The nearest free square outside of the given ones.
    fn clear_of(&self, squares: &BTreeSet<Point>, from: Point) -> Option<Point> {
        let near = |radius: u16| {
            let ys = from.y.saturating_sub(radius)..=from.y.saturating_add(radius);
            ys.flat_map(move |y| {
                (from.x.saturating_sub(radius)..=from.x.saturating_add(radius))
                    .map(move |x| Point { x, y })
            })
        };
        (1..=12).find_map(|radius| {
            near(radius).find(|p| !squares.contains(p) && self.npc_square_free(*p))
        })
    }

    /// Every frame that comes down on something takes the blow of the whole
    /// vehicle, on one of its parts, and shakes the others of its mount.
    fn strike_ground(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        mass: f64,
        mps: f64,
        rolls: &mut Random,
    ) {
        let mounts: BTreeSet<_> = v
            .parts
            .iter()
            .filter(|p| p.hp > 0 && data.part_def(p).location == "structure")
            .map(|p| p.offset)
            .collect();
        for mount in mounts {
            let Some(cell) = v.position(mount).and_then(|p| self.map.at(p)) else {
                continue;
            };
            if !self.map.supported(cell) {
                continue;
            }
            let bash = cell.furniture.and_then(|f| f.site.bash.as_ref()).or(cell
                .terrain
                .site
                .bash
                .as_ref());
            let damage = match bash {
                Some(b) => {
                    let floor = (f64::from(b.min) + f64::from(b.max)) / 2.0;
                    blow(mass, floor.max(1.0), 0.3, mps).min(f64::from(b.max))
                }
                None => blow(mass, 1000.0, 0.1, mps),
            } as u16;
            let parts: Vec<_> = (0..v.parts.len())
                .filter(|&i| v.parts[i].offset == mount && v.parts[i].hp > 0)
                .collect();
            let armor = |i: &usize| data.part_def(&v.parts[*i]).has_flag("ARMOR");
            let shield = parts
                .iter()
                .find(|i| armor(i))
                .map_or(0, |&i| data.part_def(&v.parts[i]).bash_resist);
            let target = parts
                .iter()
                .copied()
                .find(|i| armor(i))
                .unwrap_or_else(|| parts[rolls.below(parts.len() as u64) as usize]);
            for i in parts {
                let hit = if i == target {
                    Blow::new(DamageType::Bash, damage, 0)
                } else {
                    Blow::new(DamageType::Bash, damage / 2, shield)
                };
                self.strike_part(v, data, i, hit);
            }
        }
    }

    /// BN `shake_vehicle`: a sudden stop hurts whoever is on board, more so
    /// without a belt. Whether it threw the survivor out of the seat.
    pub(in crate::world::vehicles) fn shake_riders(
        &mut self,
        v: &Vehicle,
        data: &VehicleCatalog,
        mps: f64,
        rolls: &mut Random,
    ) -> bool {
        if self.boarded_vehicle().map(|b| b.id) != Some(v.id) {
            return false;
        }
        let jolt = mps * SHAKE;
        let belted = |offset: [i16; 2]| {
            v.working(data)
                .any(|(p, d)| p.offset == offset && d.has_flag("SEATBELT"))
        };
        let mut shake = |belted: bool, strength: u8| {
            let thrown = !belted
                && jolt * (80 + rolls.below(41)) as f64 > f64::from(strength) * 150.0 + 500.0;
            let hurt = thrown || 10.0 * jolt > 6.0 * (50 + rolls.below(51)) as f64;
            let harm = |rolls: &mut Random| (jolt * (70 + rolls.below(31)) as f64 / 400.0) as u16;
            let parts = BodyPart::MAIN.map(|part| (part, if hurt { harm(rolls) } else { 0 }));
            (thrown, parts)
        };
        let seats = self
            .fleet
            .as_ref()
            .expect("aboard")
            .state
            .passengers
            .clone();
        for (id, offset) in seats {
            for (part, harm) in shake(belted(offset), 8).1 {
                if harm > 0 && self.npc(id).is_some_and(|n| n.alive()) {
                    self.hurt_part(id, part, harm);
                }
            }
        }
        let seat = v.mount_at(self.player);
        let strength = self.survivor.map_or(8, |s| s.strength);
        let (thrown, parts) = shake(seat.is_some_and(belted), strength);
        for (part, harm) in parts {
            if harm > 0 {
                self.receive_damage(part, harm, InjuryKind::Bash);
            }
        }
        thrown
    }
}
