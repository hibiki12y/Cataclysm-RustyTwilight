//! Engine noise, exhaust smoke, backfires, horns, the reverse beeper and the
//! loudspeakers, after BN `noise_and_smoke`, `idle`, `honk_horn`,
//! `beeper_sound`, `play_music` and `play_chimes`.
//!
//! Sounds go to the hearing of the monsters. Only two things are saved: the
//! loudspeakers that play, and the second of the last backfire. Every roll
//! comes from the seed, the vehicle and the second.
mod acoustics;

use super::{
    systems::{Case, Ride, System, Systems},
    BrokenPart, PartDefinition, State, Vehicle, VehicleCatalog, VehiclePart, World,
};
use crate::{random::Random, world::gates, FieldKind, Point, MOVES_PER_TURN};
pub(super) use acoustics::{
    appetite, electric_enabled, electric_watts, load as throttle_load, sip, skilled,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// BN `sounds::sound` drops whatever is quieter.
const AUDIBLE: u8 = 16;
/// Constants of BN `play_music` and `play_chimes`, not the `bonus` of the part.
const STEREO_VOLUME: u8 = 70;
const CHIMES_VOLUME: u8 = 80;
/// The one horn that works without a battery.
const BELL: &str = "horn_bicycle";

const THRUST: u8 = 0;
const IDLE: u8 = 1;
const CHIMING: u8 = 2;

pub(super) const NOISE: System = System {
    name: "noise",
    wave: gates::VEH_NOISE,
    reads: &[
        "noise_factor",
        "backfire_threshold",
        "bonus",
        "damaged_power_factor",
    ],
    check: Some(check),
    depart,
    pass,
    load,
    supply,
    dark,
    broken,
    ..System::NONE
};

/// What a vehicle remembers.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Backfire {
    second: u64,
}

impl Backfire {
    pub(super) fn new(second: u64) -> Self {
        Self { second }
    }
}

/// A loudspeaker that plays. The braces keep it apart from no value at all.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Playing {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speaker {
    Stereo,
    Chimes,
}

impl Speaker {
    fn flag(self) -> &'static str {
        match self {
            Self::Stereo => "STEREO",
            Self::Chimes => "CHIMES",
        }
    }
}

/// Why a device of a vehicle works or not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ready {
    Yes,
    NoPower,
    /// No control for it within one square.
    Unreachable,
    Locked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HornState {
    /// The loudest horn that sounds, or else the loudest one.
    pub volume: u8,
    pub ready: Ready,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeakerState {
    pub on: bool,
    /// What those that play draw now.
    pub watts: u32,
    pub ready: Ready,
}

/// Switch a part on if it is a working loudspeaker.
pub(super) fn play(part: &mut VehiclePart, def: &PartDefinition) {
    let speaker = [Speaker::Stereo, Speaker::Chimes]
        .iter()
        .any(|kind| def.flags.contains(kind.flag()));
    if speaker && part.hp > 0 {
        part.systems.noise = Some(Playing {});
    }
}

/// BN `install_part` switches a new stereo or chimes on when another one of
/// the vehicle plays.
pub(super) fn join(v: &Vehicle, new: &mut VehiclePart, data: &VehicleCatalog) {
    let def = &data.parts()[&new.part];
    let like = [Speaker::Stereo, Speaker::Chimes]
        .into_iter()
        .any(|kind| def.flags.contains(kind.flag()) && playing(v, data, kind).next().is_some());
    if like {
        play(new, def);
    }
}

fn loudness(volume: f64) -> u8 {
    volume.clamp(0.0, 255.0) as u8
}

fn stream(seed: u64, vehicle: u32, second: u64, phase: u8) -> Random {
    let tag = Random(seed ^ 0x6e_6f69_7365).next();
    let turn = Random(tag ^ second).next();
    Random(Random(turn ^ (u64::from(vehicle) << 8 | u64::from(phase))).next())
}

/// The mounts of the loudspeakers that play.
fn playing<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
    kind: Speaker,
) -> impl Iterator<Item = [i16; 2]> + 'a {
    acoustics::active(v, data)
        .filter(move |(p, d)| p.systems.noise.is_some() && d.flags.contains(kind.flag()))
        .map(|(p, _)| p.offset)
}

impl World<'_> {
    fn noise_data(&self) -> Option<&VehicleCatalog> {
        self.fleet
            .as_ref()
            .filter(|_| self.in_wave(gates::VEH_NOISE))
            .map(|fleet| &fleet.data)
    }

    fn noise_seed(&self) -> Option<u64> {
        self.environment.as_ref().map(|e| e.seed)
    }

    fn charged(&self, id: u32) -> bool {
        self.vehicle_network_charge_j(id).is_some_and(|j| j > 0)
    }

    /// One sound at a mount of a vehicle on the active map.
    pub(super) fn sound_mount_at(&mut self, v: &Vehicle, offset: [i16; 2], volume: u8, at: u64) {
        self.sound_mount(v, offset, volume, at);
    }

    fn sound_mount(&mut self, v: &Vehicle, offset: [i16; 2], volume: u8, at: u64) {
        if volume < AUDIBLE || !self.is_heard(v) {
            return;
        }
        if let Some(p) = self.mount_square(v, offset) {
            self.noise(p, volume, at);
        }
    }

    /// The bang of a backfire. The caller notes the second on its own copy of
    /// the vehicle. A rough start of an engine uses this too.
    pub(super) fn backfire(&mut self, at: Point, volume: u8, when: u64) {
        self.noise(at, volume, when);
    }

    /// Bangs, smoke and the engine sound, in the order of BN. Whether an
    /// engine backfired.
    fn emit_running(&mut self, v: &Vehicle, run: acoustics::Running, at: u64) -> bool {
        let mut banged = false;
        for (offset, volume) in run.bangs {
            banged = true;
            if self.is_heard(v) {
                if let Some(p) = self.mount_square(v, offset) {
                    self.backfire(p, volume, at);
                }
            }
        }
        for (offset, intensity) in run.smoke {
            if self.hp == 0 {
                break;
            }
            // The smoke of another deck leaves on its own floor.
            if !self.is_on_floor(v, offset) {
                continue;
            }
            if let Some(p) = self.mount_square(v, offset) {
                // Without an environment there is no seed, and so no smoke.
                let _ = self.thicken_field(p, FieldKind::Smoke, intensity);
            }
        }
        // BN sounds the engine at the origin of the vehicle.
        self.sound_mount(v, [0, 0], run.volume, at);
        banged
    }

    fn controls_reached(&self, v: &Vehicle, data: &VehicleCatalog, flags: &[&str]) -> bool {
        let v = self.deck_here(v);
        v.zone == self.active_zone()
            && acoustics::active(v, data)
                .filter(|(_, d)| flags.iter().any(|&f| d.flags.contains(f)))
                .filter_map(|(p, _)| v.position(p.offset))
                .any(|p| p.x.abs_diff(self.player.x) <= 1 && p.y.abs_diff(self.player.y) <= 1)
    }

    pub(super) fn controls_locked(&self, v: &Vehicle) -> bool {
        self.fleet
            .as_ref()
            .and_then(|f| f.native_passenger.as_ref())
            .is_some_and(|p| {
                p.locked && (p.vehicle == v.id || self.decks(v.id).any(|d| d.id == p.vehicle))
            })
    }

    pub(super) fn controls(&self, v: &Vehicle, data: &VehicleCatalog, flags: &[&str]) -> Ready {
        if !self.controls_reached(v, data, flags) {
            Ready::Unreachable
        } else if self.controls_locked(v) {
            Ready::Locked
        } else {
            Ready::Yes
        }
    }

    /// The vehicle that a device can be worked on. It may be moving.
    fn device_vehicle(&self, id: u32) -> Result<(Vehicle, VehicleCatalog)> {
        let data = self.noise_data().context("vehicle devices unavailable")?;
        let v = self.vehicle(id).context("unknown vehicle")?;
        ensure!(
            self.hp > 0
                && self.nearby(self.deck_here(v))
                && (self.boarded_vehicle().is_none() || self.is_aboard(id)),
            "vehicle out of reach"
        );
        ensure!(!self.grabbed(), "break the grab first");
        Ok((v.clone(), data.clone()))
    }

    /// Mount, volume and whether it sounds without power, of every horn.
    fn horns(v: &Vehicle, data: &VehicleCatalog) -> Vec<([i16; 2], u8, bool)> {
        acoustics::active(v, data)
            .filter(|(_, d)| d.flags.contains("HORN"))
            .map(|(p, d)| (p.offset, loudness(acoustics::bonus(d)), p.part == BELL))
            .collect()
    }

    /// The horns of this vehicle, or `None` without a working one.
    pub fn vehicle_horn(&self, id: u32) -> Option<HornState> {
        let data = self.noise_data()?;
        let v = self.vehicle(id).filter(|v| v.folded_item.is_none())?;
        let horns = Self::horns(&self.whole(v), data);
        let charged = self.charged(id);
        let loudest = |any: bool| {
            horns
                .iter()
                .filter(|&&(_, _, bell)| any || bell)
                .map(|&(_, volume, _)| volume)
                .max()
        };
        let sounding = loudest(charged);
        let controls = self.controls(v, data, &["CONTROLS", "CTRL_ELECTRONIC"]);
        let ready = match controls {
            Ready::Yes if sounding.is_none() => Ready::NoPower,
            other => other,
        };
        Some(HornState {
            volume: sounding.or_else(|| loudest(true))?,
            ready,
        })
    }

    /// Press the horn: every horn that can sounds once. No time passes.
    pub fn honk_horn(&mut self, id: u32) -> Result<()> {
        let (v, data) = self.device_vehicle(id)?;
        ensure!(
            self.controls(&v, &data, &["CONTROLS", "CTRL_ELECTRONIC"]) == Ready::Yes,
            "no horn button in reach"
        );
        let charged = self.charged(id);
        let horns: Vec<_> = Self::horns(&self.whole(&v), &data)
            .into_iter()
            .filter(|&(_, _, bell)| bell || charged)
            .collect();
        ensure!(!horns.is_empty(), "you honk the horn, but nothing happens");
        let at = self.elapsed_moves;
        for (offset, volume, _) in horns {
            self.sound_mount(&v, offset, volume, at);
        }
        Ok(())
    }

    /// The loudspeakers of one kind, or `None` without a working one.
    pub fn vehicle_speaker(&self, id: u32, kind: Speaker) -> Option<SpeakerState> {
        let data = self.noise_data()?;
        let v = self.vehicle(id).filter(|v| v.folded_item.is_none())?;
        let whole = self.whole(v);
        let speakers: Vec<_> = acoustics::active(&whole, data)
            .filter(|(_, d)| d.flags.contains(kind.flag()))
            .collect();
        if speakers.is_empty() {
            return None;
        }
        let on = speakers.iter().any(|(p, _)| p.systems.noise.is_some());
        let ready = match self.controls(v, data, &["CTRL_ELECTRONIC"]) {
            Ready::Yes if !on && !self.charged(id) => Ready::NoPower,
            other => other,
        };
        Some(SpeakerState {
            on,
            watts: speakers
                .iter()
                .filter(|(p, _)| p.systems.noise.is_some())
                .map(|(_, d)| d.epower.unsigned_abs())
                .fold(0, u32::saturating_add),
            ready,
        })
    }

    /// Switch all loudspeakers of one kind together. Off needs no power.
    pub fn switch_speaker(&mut self, id: u32, kind: Speaker) -> Result<()> {
        let (v, data) = self.device_vehicle(id)?;
        ensure!(
            self.controls(&v, &data, &["CTRL_ELECTRONIC"]) == Ready::Yes,
            "no electronics control in reach"
        );
        let whole = self.whole(&v);
        let on = playing(&whole, &data, kind).next().is_some();
        ensure!(
            on || acoustics::active(&whole, &data).any(|(_, d)| d.flags.contains(kind.flag())),
            "no such loudspeaker"
        );
        ensure!(on || self.charged(id), "no power");
        for deck in self.deck_ids(id) {
            for part in &mut self.vehicle_mut(deck).parts {
                let def = &data.parts()[&part.part];
                if def.flags.contains(kind.flag()) {
                    if on {
                        part.systems.noise = None;
                    } else {
                        play(part, def);
                    }
                }
            }
        }
        Ok(())
    }

    /// The volume of the idling engine, for a display. It rolls nothing.
    pub fn vehicle_loudness(&self, id: u32) -> Option<u8> {
        let data = self.noise_data()?;
        let v = self.lowest_deck(id).filter(|v| v.engine_on)?;
        let v = &*self.whole(v);
        let load = acoustics::idle_load(v, data)?;
        let throttle = acoustics::Throttle {
            load,
            reverse: false,
        };
        Some(acoustics::run(v, data, throttle, None)?.volume)
    }

    /// The second of the game of the last backfire.
    pub fn vehicle_backfire(&self, id: u32) -> Option<u64> {
        self.noise_data()?;
        Some(self.lowest_deck(id)?.systems.noise?.second)
    }

    /// Whether an engine or a loudspeaker of the active map needs a look each
    /// second, so that a long wait is cut into seconds.
    pub(in crate::world) fn vehicles_sounding(&self) -> bool {
        let noise = self.in_wave(gates::VEH_NOISE);
        let alarm = self.in_wave(gates::VEH_IGNITION);
        (noise || alarm)
            && self.vehicles().any(|v| {
                self.is_heard(v)
                    && (noise && (v.engine_on || v.parts.iter().any(|p| p.systems.noise.is_some()))
                        || alarm && v.alarm())
            })
    }

    /// Stop an engine that BN lets die, and the vehicle with it.
    fn stall(&mut self, id: u32) {
        let v = self.vehicle_mut(id);
        v.speed = 0;
        v.engine_on = false;
    }

    /// One second of a running engine: idle fuel, smoke and sound.
    pub(super) fn idle_second(&mut self, id: u32, second: u64, data: &VehicleCatalog) {
        let Some(v) = self.vehicle(id) else { return };
        let whole = self.whole(v);
        let animal_watts = self.animal_pull_watts(&whole, data);
        let Some(load) = acoustics::idle_load_with_animal(&whole, data, animal_watts) else {
            return self.stall(id);
        };
        let load = self.hover_second(id, data, load);
        let Some(v) = self.vehicle(id) else { return };
        if v.has_decks() {
            let mut v = v.clone();
            self.on_whole(&mut v, |_, whole| whole.idle_fuel(data, load, second));
            *self.vehicle_mut(id) = v;
        } else {
            self.vehicle_mut(id).idle_fuel(data, load, second);
        }
        let v = self.vehicle(id).expect("checked").clone();
        let v = self.whole(&v);
        let mut rolls = self.noise_seed().map(|s| stream(s, id, second, IDLE));
        let throttle = acoustics::Throttle {
            load,
            reverse: v.speed < 0,
        };
        let at = second * u64::from(MOVES_PER_TURN);
        if let Some(run) = acoustics::run(&v, data, throttle, rolls.as_mut()) {
            if self.emit_running(&v, run, at) {
                self.vehicle_mut(id).systems.noise = Some(Backfire { second });
            }
        }
        // Check the next steady step at the same load as driving and restore.
        // Older saves used the peak demand here even at walking speed.
        if v.speed == 0 {
            return;
        }
        let required = if self.in_wave(gates::VEH_IDLE_CRUISE_LOAD) {
            self.drive_load(&v, v.speed, v.speed)
        } else {
            1000
        };
        if v.source_with_load(
            data,
            2,
            self.in_wave(gates::VEH_WIND_ENGINE),
            self.in_wave(gates::VEH_ANIMAL_ENGINE),
            required,
        )
        .is_none()
        {
            self.stall(id);
        }
    }
}

/// The thrust of a drive, from the place where it begins and before the
/// vehicle moves, and the reverse beeper.
fn depart(world: &mut World<'_>, v: &mut Vehicle, ride: &mut Ride<'_>) -> Result<()> {
    let data = ride.data;
    let Some(old) = world.vehicle(v.id).cloned() else {
        return Ok(());
    };
    let old = world.whole(&old);
    let at = world.elapsed_moves;
    let electric = if world.in_wave(gates::VEH_ELECTRIC_REVERSE) {
        electric_enabled(&old, data)
    } else {
        acoustics::electric(&old, data)
    };
    if let Some(load) = acoustics::load(old.speed, v.speed, electric).filter(|_| old.engine_on) {
        let second = at / u64::from(MOVES_PER_TURN) + 1;
        let mut rolls = world.noise_seed().map(|s| stream(s, v.id, second, THRUST));
        let throttle = acoustics::Throttle {
            load: acoustics::skilled(load, world.skill("driving")),
            reverse: old.speed < 0,
        };
        if let Some(run) = acoustics::run(&old, data, throttle, rolls.as_mut()) {
            if world.emit_running(&old, run, at) {
                v.systems.noise = Some(Backfire { second });
            }
        }
    }
    // The beeper has ODDTURN: BN lets it beep on the even turns.
    if v.speed < 0 && world.charged(v.id) {
        let even = world.tank_turn() % 2 == 0;
        for (part, def) in acoustics::active(&old, data) {
            let skipped = def
                .flags
                .contains(if even { "EVENTURN" } else { "ODDTURN" });
            if def.flags.contains("BEEPER") && !skipped {
                world.sound_mount(&old, part.offset, loudness(acoustics::bonus(def)), at);
            }
        }
    }
    Ok(())
}

/// Every second since `start` of a vehicle on the active map. Parked zones
/// stay silent, as unloaded vehicles of BN do.
fn pass(world: &mut World<'_>, id: u32, start: u64) {
    let second = u64::from(MOVES_PER_TURN);
    for now in start / second + 1..=world.elapsed_moves / second {
        let Some(v) = world.vehicle(id) else { return };
        if world.hp == 0
            || !world.is_heard(v)
            || !(v.engine_on || v.parts.iter().any(|p| p.systems.noise.is_some()))
        {
            return;
        }
        let Some(data) = world.noise_data().cloned() else {
            return;
        };
        if v.engine_on {
            world.idle_second(id, now, &data);
        }
        let v = world.vehicle(id).expect("checked").clone();
        for offset in playing(&v, &data, Speaker::Stereo) {
            world.sound_mount(&v, offset, STEREO_VOLUME, now * second);
            world.hear_music(0, super::super::recreation::STEREO_MORALE_CAP);
        }
        // One roll of BN for all chimes of a vehicle.
        let chiming = world
            .noise_seed()
            .is_some_and(|s| stream(s, id, now, CHIMING).below(3) == 0);
        if chiming {
            for offset in playing(&v, &data, Speaker::Chimes) {
                world.sound_mount(&v, offset, CHIMES_VOLUME, now * second);
            }
        }
    }
}

fn load(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    v.parts
        .iter()
        .filter(|p| p.hp > 0 && p.systems.noise.is_some())
        .map(|p| u64::from(data.part_def(p).epower.unsigned_abs()))
        .sum()
}

/// What the alternators give while the engine idles or rolls.
pub(super) fn alternator_watts(v: &Vehicle, data: &VehicleCatalog) -> Option<u64> {
    if !v.engine_on || !acoustics::charging(v, data) {
        return None;
    }
    Some(acoustics::output(v, data)).filter(|&watts| watts > 0)
}

/// What the alternators give while the vehicle stands. A drive is charged for
/// its turns where it pays for them, and a brake by [`coast`].
///
/// The engine of one deck can turn on the fuel of another, so
/// [`State::supply`] asks for all decks at once.
fn supply(_: &World<'_>, v: &Vehicle, data: &VehicleCatalog, _: u64) -> Option<u64> {
    standing_watts(v, data).filter(|_| !v.has_decks())
}

fn standing_watts(v: &Vehicle, data: &VehicleCatalog) -> Option<u64> {
    alternator_watts(v, data).filter(|_| v.speed == 0)
}

impl State {
    /// What the systems of one deck give to the cables. All alternators of a
    /// vehicle with decks count for the lowest one.
    pub(super) fn supply(
        &self,
        systems: Systems,
        world: &World<'_>,
        v: &Vehicle,
        data: &VehicleCatalog,
        second: u64,
    ) -> Option<u64> {
        let own = systems.supply(world, v, data, second);
        if !v.has_decks() || v.is_upper_deck() || !world.in_wave(gates::VEH_NOISE) {
            return own;
        }
        let turned = standing_watts(&self.whole(v), data);
        own.into_iter().chain(turned).reduce(u64::saturating_add)
    }
}

/// The turn of a brake that leaves the vehicle rolling. It pays for no engine
/// work, but BN charges from the alternators in every turn.
pub(super) fn coast(world: &mut World<'_>, v: &mut Vehicle, data: &VehicleCatalog) {
    if !world.in_wave(gates::VEH_NOISE) || v.speed == 0 {
        return;
    }
    if let Some(watts) = alternator_watts(&world.whole(v), data) {
        world.on_whole(v, |world, whole| {
            let capacity = whole.capacity(data, world.map.catalog());
            whole.battery_j = whole.battery_j.saturating_add(watts).min(capacity);
        });
    }
}

fn dark(v: &mut Vehicle) {
    for part in &mut v.parts {
        part.systems.noise = None;
    }
}

/// A broken speaker stays off after its repair.
fn broken(world: &mut World<'_>, part: &BrokenPart) {
    if let Some(p) = world.vehicle_mut(part.vehicle).parts.get_mut(part.part) {
        p.systems.noise = None;
    }
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    if let Some(backfire) = v.systems.noise {
        let now = case.world.elapsed_moves() / u64::from(MOVES_PER_TURN);
        ensure!(
            (1..=now).contains(&backfire.second),
            "a backfire outside the past"
        );
    }
    for part in v.parts.iter().filter(|p| p.systems.noise.is_some()) {
        let speaker = case.data.parts().get(&part.part).is_some_and(|d| {
            d.flags.contains(Speaker::Stereo.flag()) || d.flags.contains(Speaker::Chimes.flag())
        });
        // The cables are checked later, so look up their ends with care.
        let charged = v.battery_j > 0
            || case
                .saved
                .cables
                .as_ref()
                .and_then(|c| c.members(v.id))
                .is_some_and(|members| {
                    members.iter().any(|&id| {
                        (id as usize)
                            .checked_sub(1)
                            .and_then(|i| case.saved.vehicles.get(i))
                            .is_some_and(|other| other.battery_j > 0)
                    })
                });
        ensure!(
            speaker && part.hp > 0 && v.folded_item.is_none() && charged,
            "a loudspeaker that cannot play"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::vehicles::NativePassenger, Calendar, Catalog, Direction::East, MapSpec, Wave,
    };
    use serde_json::json;

    fn data() -> Catalog {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"10 kg"},
            {"type":"MAGAZINE","id":"accu","name":"accu","volume":"1 L","weight":"5 kg",
                "ammo_type":"battery","capacity":500,"flags":["RECHARGE"]}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    }

    fn cars() -> VehicleCatalog {
        let part = |id: &str, flags: serde_json::Value| {
            json!({"type":"vehicle_part","id":id,"item":"plate","symbol":"*","durability":100,
                "bonus":110,"epower":-50,"flags":flags})
        };
        let rows = json!([
            part("frame", json!(["MOUNTABLE", "INITIAL_PART"])),
            part("panel", json!(["CTRL_ELECTRONIC"])),
            part("stereo", json!(["STEREO"])),
            part("horn_bicycle", json!(["HORN"])),
            {"type":"vehicle_part","id":"cell","item":"accu","symbol":"*","durability":100,"flags":[]},
            {"type":"vehicle","id":"cart","name":"cart","parts":[
                {"x":0,"y":0,"parts":["frame","panel","stereo","horn_bicycle","cell"]}]}
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    }

    fn world(data: &Catalog) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(20); 20],"fill_ter":"t_road"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 10, y: 9 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_environment(Calendar::default(), 3).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_vehicles(&cars(), Calendar::default()).unwrap();
        w.spawn_vehicle("cart", Point { x: 10, y: 10 }, East, 50)
            .unwrap();
        w
    }

    /// The controls of a locked vehicle answer nothing: no horn, no switch.
    #[test]
    fn a_locked_vehicle_refuses_its_devices() {
        let data = data();
        let mut w = world(&data);
        w.honk_horn(1).unwrap();
        w.fleet.as_mut().unwrap().native_passenger = Some(NativePassenger {
            vehicle: 1,
            position: w.player,
            locked: true,
        });
        assert_eq!(w.vehicle_horn(1).unwrap().ready, Ready::Locked);
        let stereo = w.vehicle_speaker(1, Speaker::Stereo).unwrap();
        assert_eq!(stereo.ready, Ready::Locked);
        assert!(w.honk_horn(1).is_err());
        assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
    }

    /// BN `mod_field_intensity` piles smoke up to three levels and keeps the
    /// age; `add_field` starts the cloud again.
    #[test]
    fn exhaust_smoke_keeps_its_age() {
        let data = data();
        let mut w = world(&data);
        let at = Point { x: 3, y: 3 };
        w.add_field(at, FieldKind::Smoke, 1).unwrap();
        w.advance_time(6500).unwrap();
        let age = w.field_age_at(at, FieldKind::Smoke).unwrap();
        assert!(age > 0);
        for _ in 0..3 {
            w.thicken_field(at, FieldKind::Smoke, 1).unwrap();
            assert_eq!(w.field_age_at(at, FieldKind::Smoke), Some(age));
        }
        assert_eq!(w.field_at(at, FieldKind::Smoke), 3);
        w.add_field(at, FieldKind::Smoke, 1).unwrap();
        assert_eq!(w.field_age_at(at, FieldKind::Smoke), Some(0));
    }

    fn restored(data: &Catalog, saved: &serde_json::Value) -> Result<()> {
        let saved = serde_json::from_value(saved.clone())?;
        world(data).restore_snapshot(&saved, |_| unreachable!())
    }

    /// The importer of BN vehicles switches a saved device on with `play` and
    /// then lets `dark` act on a vehicle without power. This checks that such
    /// a speaker plays like one that was switched by hand, and that the check
    /// of a save takes the result. It calls both as an importer would.
    #[test]
    fn a_speaker_switched_on_by_play_plays_and_loads() {
        let data = data();
        let mut w = world(&data);
        let cars = cars();
        for part in &mut w.vehicle_mut(1).parts {
            play(part, &cars.parts()[&part.part]);
        }
        let on = |w: &World<'_>| w.vehicle_speaker(1, Speaker::Stereo).unwrap().on;
        let playing = |w: &World<'_>| {
            let parts = &w.vehicle(1).unwrap().parts;
            parts.iter().filter(|p| p.systems.noise.is_some()).count()
        };
        assert!(on(&w));
        assert_eq!(playing(&w), 1, "only the loudspeaker");
        w.advance_time(100).unwrap();
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let sounds = &saved["senses"]["zones"]["valley"]["sounds"];
        let mut sounds = sounds.as_array().unwrap().iter();
        assert!(sounds.any(|s| s["volume"] == STEREO_VOLUME));
        restored(&data, &saved).unwrap();

        w.vehicle_mut(1).battery_j = 0;
        let flat = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(restored(&data, &flat).is_err());
        dark(w.vehicle_mut(1));
        assert!(!on(&w));
        let off = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        restored(&data, &off).unwrap();
    }

    /// With one of two stereos on, as an imported vehicle can have it, the
    /// display counts only the power that is drawn.
    #[test]
    fn the_watts_are_those_of_the_speakers_that_play() {
        let data = data();
        let mut w = world(&data);
        let mut second = w.vehicle(1).unwrap().parts[2].clone();
        second.offset = [1, 0];
        w.vehicle_mut(1).parts.push(second);
        let watts = |w: &World<'_>| w.vehicle_speaker(1, Speaker::Stereo).unwrap().watts;
        assert_eq!(watts(&w), 0);
        play(&mut w.vehicle_mut(1).parts[2], &cars().parts()["stereo"]);
        assert_eq!(watts(&w), 50);
    }

    /// A folded vehicle is stowed: its horn and loudspeakers are not offered,
    /// cannot be worked and draw nothing. The same calls work while it is
    /// unfolded.
    #[test]
    fn a_folded_vehicle_is_silent_and_draws_nothing() {
        let data = data();
        let mut w = world(&data);
        w.switch_speaker(1, Speaker::Stereo).unwrap();
        assert!(w.vehicle_horn(1).is_some());
        assert_eq!(load(w.vehicle(1).unwrap(), &cars()), 50);
        let v = w.vehicle_mut(1);
        dark(v);
        v.folded_item = Some(1);
        let charge = v.battery_j;
        assert_eq!(w.vehicle_horn(1), None);
        assert_eq!(w.vehicle_speaker(1, Speaker::Stereo), None);
        assert!(w.honk_horn(1).is_err());
        assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
        assert_eq!(load(w.vehicle(1).unwrap(), &cars()), 0);
        w.advance_time(1000).unwrap();
        assert_eq!(w.vehicle(1).unwrap().battery_j, charge);
    }
}
