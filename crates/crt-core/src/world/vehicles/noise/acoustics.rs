//! The arithmetic of BN `vehicle::noise_and_smoke`, the idle load, the idle
//! fuel and the throttle of a drive. Nothing here needs the world.
//!
//! All engines that work and have one of their fuels run at once, because CRT
//! has no switch for single engines. `Vehicle::source` is something else: it
//! picks the one engine that pays for a turn of driving.
use super::super::{PartDefinition, Vehicle, VehicleCatalog, VehiclePart};
use crate::random::Random;
use std::collections::BTreeMap;

/// BN caps the noise of the engines below what deafens.
const CAP: f64 = 139.0;

/// What the running engines of a vehicle give off in one turn.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Running {
    /// BN dB after the muffler and the cap.
    pub volume: u8,
    /// Mount where smoke appears, with its intensity from 1 to 3.
    pub smoke: Vec<([i16; 2], u8)>,
    /// Mount and volume of each backfire.
    pub bangs: Vec<([i16; 2], u8)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Throttle {
    /// Tenths of a percent, as in BN. At idle it can be above 1000.
    pub load: u32,
    /// The vehicle backs up, so smoke leaves in front.
    pub reverse: bool,
}

/// Parts that can work: neither broken nor carried. A carried part does not
/// exist yet; the package of the bike rack adds that condition here.
pub(super) fn active<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    v.working(data)
}

fn number(def: &PartDefinition, name: &str) -> Option<f64> {
    def.extra.get::<f64>(name).ok().flatten()
}

/// The `bonus` of a part. Its meaning depends on the flag of the part.
pub(super) fn bonus(def: &PartDefinition) -> f64 {
    number(def, "bonus").unwrap_or(0.0)
}

fn health(part: &VehiclePart, def: &PartDefinition) -> f64 {
    f64::from(part.hp) / f64::from(def.durability.max(1))
}

/// The first fuel of a part that the vehicle has for it. An electric engine
/// uses the battery of the vehicle itself, never the cables.
fn fuel_of<'a>(v: &Vehicle, def: &'a PartDefinition) -> Option<&'a str> {
    def.fuels
        .iter()
        .map(String::as_str)
        .find(|&fuel| match fuel {
            "battery" => v.battery_j > 0,
            "muscle" => true,
            _ => v.fuel(fuel) > 0,
        })
}

/// The engines that run while the engine of the vehicle is on.
fn engines<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    active(v, data)
        .filter(move |(_, d)| d.flags.contains("ENGINE") && d.power > 0 && fuel_of(v, d).is_some())
}

/// The power of a damaged part. BN takes the full power of a consumer.
fn power(part: &VehiclePart, def: &PartDefinition) -> i64 {
    if def.power < 0 {
        return i64::from(def.power);
    }
    let floor = number(def, "damaged_power_factor").unwrap_or(0.0);
    (f64::from(def.power) * (floor + (1.0 - floor) * health(part, def))) as i64
}

/// The alternators that an engine on their own square turns.
pub(super) fn alternators<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    active(v, data)
        .filter(|(_, d)| d.flags.contains("ALTERNATOR"))
        .filter(move |(a, _)| engines(v, data).any(|(e, _)| e.offset == a.offset))
}

/// Whether an engine burns a fuel of a tank while it turns an alternator, so
/// that an idling vehicle charges its battery.
pub(super) fn charging(v: &Vehicle, data: &VehicleCatalog) -> bool {
    engines(v, data).any(|(_, d)| {
        d.flags.contains("E_ALTERNATOR")
            && fuel_of(v, d).is_some_and(|f| f != "battery" && f != "muscle")
    })
}

/// Whether an electric engine runs.
pub(super) fn electric(v: &Vehicle, data: &VehicleCatalog) -> bool {
    engines(v, data).any(|(_, d)| d.fuels.first().is_some_and(|f| f == "battery"))
}

/// Watts of drag that BN counts at all times. Parts that the player switches
/// on, such as a rockwheel, join here with their package.
pub(super) fn drag(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    active(v, data)
        .map(|(_, d)| {
            let turbine = d.flags.contains("EXTRA_DRAG")
                && (d.flags.contains("WIND_TURBINE") || d.flags.contains("WATER_WHEEL"));
            let times = u64::from(turbine) + u64::from(d.flags.contains("POWERED_BY_ENGINE"));
            times * u64::from(d.power.unsigned_abs())
        })
        .sum()
}

/// BN `alternator_load`, at least 10. `None` when the engines give no power
/// any more, so that BN lets the engine die.
pub(super) fn idle_load(v: &Vehicle, data: &VehicleCatalog) -> Option<u32> {
    let total: i64 = engines(v, data).map(|(p, d)| power(p, d)).sum();
    let turned: i64 = alternators(v, data).map(|(p, d)| power(p, d)).sum();
    if total + turned <= 0 {
        return None;
    }
    let driving: i64 = engines(v, data)
        .filter(|(_, d)| d.flags.contains("E_ALTERNATOR"))
        .map(|(p, d)| power(p, d))
        .sum();
    let drawn = turned.unsigned_abs().saturating_add(drag(v, data));
    let load = if driving > 0 {
        u128::from(drawn) * 1000 / driving as u128
    } else {
        0
    };
    Some(u32::try_from(load).unwrap_or(u32::MAX).max(10))
}

/// Summed `energy_consumption` of the running engines by the fuel that each
/// burns. Batteries and muscle pay nothing at rest.
pub(in crate::world::vehicles) fn appetite(
    v: &Vehicle,
    data: &VehicleCatalog,
) -> BTreeMap<String, u64> {
    let mut burnt = BTreeMap::new();
    for (_, def) in engines(v, data) {
        match fuel_of(v, def) {
            None | Some("battery" | "muscle") => {}
            Some(fuel) => *burnt.entry(fuel.to_owned()).or_insert(0) += u64::from(def.consumption),
        }
    }
    burnt
}

/// Whole charges that leave the tank in one second of the game. The sum over a
/// span does not depend on how it is cut, so nothing is kept between seconds.
pub(in crate::world::vehicles) fn sip(watts: u64, load: u32, joules: u32, second: u64) -> u32 {
    let drawn = |second: u64| {
        u128::from(second) * u128::from(watts) * u128::from(load)
            / (1000 * u128::from(joules.max(1)))
    };
    u32::try_from(drawn(second) - drawn(second.saturating_sub(1))).unwrap_or(u32::MAX)
}

/// BN `one_in`.
fn one_in(rolls: &mut Random, n: u64) -> bool {
    n <= 1 || rolls.below(n) == 0
}

/// BN `spew_field`: the chance is the energy of 10000, and the smoke leaves
/// behind the vehicle, past every part in the row of the source.
fn spew(
    v: &Vehicle,
    rolls: &mut Random,
    joules: f64,
    mount: [i16; 2],
    reverse: bool,
) -> Option<([i16; 2], u8)> {
    if (1 + rolls.below(10_000)) as f64 > joules {
        return None;
    }
    let [mut x, y] = mount;
    while v.parts.iter().any(|p| p.offset == [x, y]) {
        x = x.saturating_add(if reverse { 1 } else { -1 });
        if x == i16::MIN || x == i16::MAX {
            break;
        }
    }
    Some(([x, y], (joules / 10_000.0).max(1.0).min(3.0) as u8))
}

/// One turn of `noise_and_smoke`, or `None` without a running combustion
/// engine. Without `rolls` there is no smoke and no backfire.
pub(super) fn run(
    v: &Vehicle,
    data: &VehicleCatalog,
    throttle: Throttle,
    mut rolls: Option<&mut Random>,
) -> Option<Running> {
    // The best muffler counts, and its square is the exhaust.
    let (mut muffle, mut exhaust) = (1.0_f64, None);
    for (part, def) in active(v, data).filter(|(_, d)| d.flags.contains("MUFFLER")) {
        let through = 1.0 - (1.0 - bonus(def) / 100.0) * health(part, def);
        if through < muffle {
            muffle = through;
            exhaust = Some(part.offset);
        }
    }
    let mut running = Running::default();
    let (mut noise, mut muffled, mut combustion) = (0.0_f64, 0.0_f64, false);
    for (part, def) in engines(v, data) {
        let max_stress = f64::from(def.power) / 40_000.0;
        let stress = (f64::from(throttle.load) / 1000.0 * max_stress).max(1.0);
        let electric = def.fuels.first().is_some_and(|f| f == "battery");
        let factor = number(def, "noise_factor").unwrap_or(0.0);
        let mut part_noise = stress * factor * if electric { 0.1 } else { 1.0 };
        if def.flags.contains("E_COMBUSTION") {
            combustion = true;
            let health = health(part, def);
            let threshold = f64::from(number(def, "backfire_threshold").unwrap_or(0.0) as f32);
            let joules = stress * muffle * 1000.0;
            if let Some(rolls) = rolls.as_deref_mut() {
                if health < threshold && one_in(rolls, (50.0 + 150.0 * health) as u64) {
                    let volume = 100 + rolls.below(21) + rolls.below(21);
                    running.bangs.push((part.offset, volume as u8));
                }
                if exhaust.is_none() {
                    let puff = spew(v, rolls, joules, part.offset, throttle.reverse);
                    running.smoke.extend(puff);
                }
            }
            if exhaust.is_some() {
                muffled += joules;
            }
            part_noise = (part_noise + max_stress * 3.0 + 5.0) * muffle;
        }
        noise = noise.max(part_noise);
    }
    if !combustion {
        return None;
    }
    if let (Some(mount), Some(rolls)) = (exhaust, rolls) {
        let puff = spew(v, rolls, muffled, mount, throttle.reverse);
        running.smoke.extend(puff);
    }
    running.volume = noise.min(CAP) as u8;
    Some(running)
}

/// The load of one driving action, from the speed before and after it. CRT
/// has whole squares a turn: speeding up is full throttle, holding a speed
/// pays for its drag, slowing down is silent. BN gives a cruise control less
/// than full throttle to back up from a standstill.
pub(super) fn load(before: i8, after: i8, electric: bool) -> Option<u32> {
    let (old, new) = (before.unsigned_abs(), after.unsigned_abs());
    if new > old {
        Some(if after < 0 && !electric { 600 } else { 1000 })
    } else if after == before && new > 0 {
        Some(u32::from(new) * 250)
    } else {
        None
    }
}

/// BN spares up to a quarter of the load for a skilled driver.
pub(super) fn skilled(load: u32, driving: u8) -> u32 {
    let cost = ((100.0 - 2.5 * f32::from(driving)) / 100.0).max(0.75);
    ((load as f32 * cost) as u32).max(10)
}
