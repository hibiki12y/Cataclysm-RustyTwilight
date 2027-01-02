//! What has neither a floor nor enough lift falls, after BN
//! `check_falling_or_floating`, `act_on_map`, `part_collision` and
//! `shake_vehicle`. A fall ends in the turn in which it begins.
use super::super::propulsion::GRAVITY;
use super::super::{damage::Blow, drive::VehicleReport, Vehicle, VehicleCatalog, World};
use super::number;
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

/// What a square does to a frame that comes down on it.
#[derive(Clone, Copy, Debug, Default)]
struct Landing {
    /// The lowest and highest force that breaks it. BN takes half of their
    /// sum for its mass in kg.
    strength: Option<[f64; 2]>,
    /// It breaks from above. Dirt and the floors of buildings do not.
    breaks: bool,
}

/// A working part with this flag on a mount.
fn with_flag(v: &Vehicle, data: &VehicleCatalog, mount: [i16; 2], flag: &str) -> Option<usize> {
    let mut parts = v.parts.iter();
    parts.position(|p| p.offset == mount && p.hp > 0 && data.part_def(p).has_flag(flag))
}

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
        self.shake_riders(v, data, (mps, true), &mut rolls);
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
        if v.zone != self.active_zone() || self.map.elevation() == 0 || !self.can_fall(v) {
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
        while self.can_fall(&v) {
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
        // BN counts the ground itself as one more floor.
        let mps = speed(floors.saturating_add(1));
        self.hold_blows();
        let ahead = f64::from(v.speed) * super::SQUARE_MPS;
        let hit = self.strike_ground(&mut v, data, mass, mps, &mut rolls);
        v.halt(data, self.map.catalog());
        v.systems.coast = None;
        v.stop_autopilot_if_active();
        // BN shakes nobody after a hit that did nothing.
        let thrown = hit && self.shake_riders(&v, data, (mps + ahead, false), &mut rolls);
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

    /// Every frame hits the square below it at the full speed. The parts take
    /// the damage when all squares are done. Whether any damage was left.
    fn strike_ground(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        mass: f64,
        mps: f64,
        rolls: &mut Random,
    ) -> bool {
        let mut hits = Vec::new();
        for i in 0..v.parts.len() {
            let mount = v.parts[i].offset;
            let Some(at) = v.position(mount) else {
                continue;
            };
            if data.part_def(&v.parts[i]).location != "structure"
                || !self.map.at(at).is_some_and(|c| self.map.supported(c))
            {
                continue;
            }
            let part = with_flag(v, data, mount, "ARMOR").unwrap_or(i);
            let modifier = number(data.part_def(&v.parts[part]), "damage_modifier");
            let damage = self.impact(at, mass, mps, (modifier / 100.0).trunc().max(1.0), rolls);
            if damage > 0 {
                hits.push((part, damage));
            }
        }
        for &(part, damage) in &hits {
            self.strike_mount(v, data, part, damage, rolls);
            let resist = data.part_def(&v.parts[part]).bash_resist;
            let shock = (damage / 2).saturating_sub(resist);
            if shock >= 20 {
                let most = damage.saturating_sub(resist);
                self.shock_parts(v, data, v.parts[part].offset, (shock, most), rolls);
            }
        }
        !hits.is_empty()
    }

    /// The damage that one square gives back to the frame that hits it, BN
    /// `part_collision` for a vertical hit.
    ///
    /// BN repeats the hit until the vehicle stands still and keeps the damage
    /// of the LAST round only. That one is close to nothing, so most falls
    /// cost nothing: on dirt always, and everywhere for a heavy vehicle such
    /// as a bus. Damage is left only where the ground breaks. BN then makes
    /// the vehicle faster instead of slower, and when that is too much for
    /// its next round it stops at once, with the damage of the first hit.
    /// Only a light vehicle gains that much. This is taken over as measured;
    /// for damage that grows with the weight, return the first round.
    fn impact(&mut self, at: Point, mass: f64, mps: f64, modifier: f64, rolls: &mut Random) -> u16 {
        let mut speed = mps;
        loop {
            let ground = self.landing_at(at);
            let (other, bounce) = ground
                .strength
                .map_or((1000.0, 0.1), |[min, max]| ((min + max) / 2.0, 0.3));
            let mut after = speed * (mass - bounce * other) / (mass + other);
            let push = mass * (speed - after) / IMPULSE_PER_DAMAGE;
            let most = ground.strength.map_or(f64::INFINITY, |[_, max]| max);
            let damage = push.min(most / modifier);
            let force = (push * modifier).min(f64::from(u16::MAX)) as u16;
            if ground.breaks
                && ground
                    .strength
                    .is_some_and(|[min, _]| min <= f64::from(force))
                && self.press_ground(at, force, rolls)
            {
                after = speed + damage * IMPULSE_PER_DAMAGE / mass;
            }
            // BN counts whole centimetres in a second.
            let next = (after * 0.9 * 100.0).trunc() / 100.0;
            if next <= 0.0 || next >= speed {
                return damage as u16;
            }
            speed = next;
        }
    }

    fn landing_at(&self, at: Point) -> Landing {
        let Some(cell) = self.map.at(at) else {
            return Landing::default();
        };
        let furniture = cell.furniture.and_then(|f| f.site.bash.as_ref());
        let floor = cell.terrain.site.bash.as_ref();
        Landing {
            strength: furniture
                .or(floor)
                .map(|b| [f64::from(b.min), f64::from(b.max)]),
            breaks: furniture.is_some()
                || floor.is_some_and(|b| !b.below)
                    && !cell.terrain.flags.contains("VEH_TREAT_AS_BASH_BELOW"),
        }
    }

    /// BN `vehicle::damage`: any part of the mount takes the blow, less what
    /// the armor there keeps off, and the armor takes all of it.
    fn strike_mount(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        part: usize,
        damage: u16,
        rolls: &mut Random,
    ) {
        let mount = v.parts[part].offset;
        let there: Vec<_> = (0..v.parts.len())
            .filter(|&i| v.parts[i].offset == mount)
            .collect();
        if there.is_empty() {
            return;
        }
        let target = there[rolls.below(there.len() as u64) as usize];
        let def = data.part_def(&v.parts[target]);
        let overhead = def.has_flag("ROOF") || def.location == "on_roof";
        let armor = with_flag(v, data, mount, "ARMOR");
        let kept = armor
            .filter(|_| !overhead)
            .map_or(0, |i| data.part_def(&v.parts[i]).bash_resist);
        self.knock(v, data, target, damage.saturating_sub(kept), rolls);
        if let Some(armor) = armor {
            self.knock(v, data, armor, damage, rolls);
        }
    }

    /// One part takes a blow. A frame that is broken already comes off, BN
    /// `vehicle::break_off`, and takes along what it carries. Here those
    /// parts stay as broken ones.
    fn knock(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        part: usize,
        damage: u16,
        rolls: &mut Random,
    ) {
        let blow = |amount| Blow::new(DamageType::Bash, amount, 0);
        if v.parts[part].hp > 0 {
            return self.strike_part(v, data, part, blow(damage));
        }
        let def = data.part_def(&v.parts[part]);
        let holds = rolls.below(1 + u64::from(def.durability / 10)) >= u64::from(damage);
        if holds || def.location != "structure" {
            return;
        }
        for i in 0..v.parts.len() {
            if v.parts[i].offset == v.parts[part].offset {
                self.strike_part(v, data, i, blow(u16::MAX));
            }
        }
    }

    /// BN `vehicle::damage_all`: the shock of a hit fades with the square of
    /// the distance. The mount itself has had its share.
    fn shock_parts(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        from: [i16; 2],
        (low, high): (u16, u16),
        rolls: &mut Random,
    ) {
        let toughest = |v: &Vehicle, location: &str| {
            let same = v.parts.iter().map(|p| data.part_def(p));
            same.filter(|d| d.location == location)
                .map(|d| d.bash_resist)
                .max()
                .unwrap_or(0)
        };
        for i in 0..v.parts.len() {
            let [x, y] = v.parts[i].offset;
            let far = 1 + u64::from(x.abs_diff(from[0]).max(y.abs_diff(from[1])));
            if far == 1 {
                continue;
            }
            let roll = u64::from(low) + rolls.below(1 + u64::from(high - low));
            let mut damage = (roll / (far * far)) as u16;
            let def = data.part_def(&v.parts[i]);
            if def.location != "structure" || !def.has_flag("PROTRUSION") {
                if def.has_flag("SHOCK_IMMUNE") {
                    continue;
                }
                if let Some(pad) = with_flag(v, data, v.parts[i].offset, "SHOCK_ABSORBER") {
                    let soft = number(data.part_def(&v.parts[pad]), "bonus") as u16;
                    damage = damage.saturating_sub(soft.saturating_add(def.bash_resist));
                }
                if def.has_flag("SHOCK_RESISTANT") {
                    damage = damage.saturating_sub(toughest(v, &def.location) / 2);
                }
            }
            if damage > def.bash_resist {
                self.knock(v, data, i, damage, rolls);
            }
        }
    }

    /// BN `shake_vehicle`: a sudden stop hurts whoever is on board, more so
    /// without a belt. Whether it threw the survivor out of the seat. Who is
    /// thrown after a fall lands beside the vehicle unhurt, as measured in BN.
    pub(in crate::world::vehicles) fn shake_riders(
        &mut self,
        v: &Vehicle,
        data: &VehicleCatalog,
        (mps, sideways): (f64, bool),
        rolls: &mut Random,
    ) -> bool {
        if self.boarded_vehicle().map(|b| b.id) != Some(v.id) {
            return false;
        }
        let jolt = (mps * SHAKE).trunc();
        let belted = |offset: [i16; 2]| {
            v.working(data)
                .any(|(p, d)| p.offset == offset && d.has_flag("SEATBELT"))
        };
        let mut shake = |belted: bool, strength: u8| {
            let thrown = !belted
                && jolt * (80 + rolls.below(41)) as f64 > f64::from(strength) * 150.0 + 500.0;
            let hurt = if thrown {
                sideways
            } else {
                10.0 * jolt > 6.0 * (50 + rolls.below(51)) as f64
            };
            let harm = (jolt * (70 + rolls.below(31)) as f64 / 400.0) as u16;
            let parts = BodyPart::MAIN.map(|part| (part, if hurt { harm } else { 0 }));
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

#[cfg(test)]
impl World<'_> {
    /// Drop a vehicle that stands on the ground from this height, with a mass
    /// that BN measured. The health that its parts lose in percent.
    pub(super) fn drop_for_test(&mut self, id: u32, mass: f64, floors: u8, seed: u64) -> u32 {
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut v = self.vehicle(id).expect("vehicle").clone();
        let health = |v: &Vehicle| v.parts.iter().map(|p| u32::from(p.hp)).sum::<u32>();
        let before = health(&v);
        let mps = (2.0 * GRAVITY * FLOOR_HEIGHT * f64::from(floors + 1)).sqrt();
        self.strike_ground(&mut v, &data, mass, mps, &mut Random(seed));
        100 * (before - health(&v)) / before
    }
}
