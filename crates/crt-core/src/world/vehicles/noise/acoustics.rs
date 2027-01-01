//! The arithmetic of BN `vehicle::noise_and_smoke`, the idle load, the idle
//! fuel and the throttle of a drive. Nothing here needs the world.
//!
//! Every enabled, working engine with fuel contributes to the noise.
//! `Vehicle::source` picks the engine that pays for a turn of driving.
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
/// uses the battery of the vehicle itself, never the cables. A liquid counts
/// only if the catalog knows its energy, as for a drive: else it could not be
/// billed and the engine would idle for ever.
fn fuel_of<'a>(v: &Vehicle, def: &'a PartDefinition, data: &VehicleCatalog) -> Option<&'a str> {
    def.fuels
        .iter()
        .map(String::as_str)
        .find(|&fuel| match fuel {
            "battery" => v.battery_j > 0,
            "muscle" | "wind" => true,
            "animal" => v.has_harnessed_animal(data),
            _ => data.0.fuel_j.contains_key(fuel) && v.fuel(fuel) > 0,
        })
}

/// The engines that run while the engine of the vehicle is on.
fn engines<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    mounted_engines(v, data).filter(move |(_, d)| fuel_of(v, d, data).is_some())
}

/// The engines that are switched on, with or without fuel.
fn mounted_engines<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    active(v, data)
        .filter(|(p, d)| !p.systems.engine_off && d.flags.contains("ENGINE") && d.power > 0)
}

/// The power of a damaged part. BN takes the full power of a consumer.
fn power(part: &VehiclePart, def: &PartDefinition) -> i64 {
    if def.power < 0 {
        return i64::from(def.power);
    }
    let floor = number(def, "damaged_power_factor").unwrap_or(0.0);
    (f64::from(def.power)
        * (floor + (1.0 - floor) * health(part, def))
        * crate::world::vehicles::faults::power_factor(part)) as i64
}

/// The alternators that an engine on their own square turns.
pub(super) fn alternators<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
    active(v, data)
        .filter(|(_, d)| d.flags.contains("ALTERNATOR"))
        .filter(move |(a, _)| {
            engines(v, data).any(|(e, _)| e.offset == a.offset) && !v.belt_broken_at(data, a.offset)
        })
}

/// Whether an engine burns a fuel of a tank while it turns an alternator, so
/// that an idling vehicle charges its battery.
pub(super) fn charging(v: &Vehicle, data: &VehicleCatalog) -> bool {
    engines(v, data).any(|(_, d)| {
        d.flags.contains("E_ALTERNATOR")
            && fuel_of(v, d, data)
                .is_some_and(|f| f != "battery" && f != "muscle" && f != "wind" && f != "animal")
    })
}

/// The watts that the turning alternators give. BN scales them by the health
/// of the part, though not the load that they put on the engine.
pub(super) fn output(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    alternators(v, data)
        .filter(|(_, d)| d.epower > 0)
        .map(|(p, d)| (f64::from(d.epower) * health(p, d)) as u64)
        .sum()
}

/// BN checks the motor switch, even if a different engine supplies the power.
pub(in crate::world::vehicles) fn electric_enabled(v: &Vehicle, data: &VehicleCatalog) -> bool {
    mounted_engines(v, data).any(|(_, d)| d.fuels.iter().any(|fuel| fuel == "battery"))
}

/// Earlier campaigns based reverse noise on the first fuel of running engines.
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
    idle_load_with_animal(v, data, 0)
}

pub(super) fn idle_load_with_animal(
    v: &Vehicle,
    data: &VehicleCatalog,
    animal_watts: i64,
) -> Option<u32> {
    let total: i64 = engines(v, data).map(|(p, d)| power(p, d)).sum::<i64>() + animal_watts;
    let turned: i64 = alternators(v, data).map(|(p, d)| power(p, d)).sum();
    if total + turned <= 0 {
        return None;
    }
    // BN divides by every engine that is on, also one that is out of fuel.
    let driving: i64 = mounted_engines(v, data)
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
    for (part, def) in engines(v, data) {
        match fuel_of(v, def, data) {
            None | Some("battery" | "muscle" | "wind" | "animal") => {}
            Some(fuel) => {
                *burnt.entry(fuel.to_owned()).or_insert(0) += u64::from(def.consumption)
                    * u64::from(crate::world::vehicles::faults::fuel_factor(part))
            }
        }
    }
    burnt
}

/// Summed `energy_consumption` in watts of the engines that run on a battery.
pub(in crate::world::vehicles) fn electric_watts(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    engines(v, data)
        .filter(|(_, d)| fuel_of(v, d, data) == Some("battery"))
        .map(|(part, def)| {
            u64::from(def.consumption)
                * u64::from(crate::world::vehicles::faults::fuel_factor(part))
        })
        .sum()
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
    Some(([x, y], (joules / 10_000.0).clamp(1.0, 3.0) as u8))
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
            // BN: a fouled fuel filter backfires like a wreck, and a dirty
            // air filter smokes far more.
            let fouled = part.systems.faults.contains("fault_engine_filter_fuel");
            let health = if fouled { 0.0 } else { health(part, def) };
            let threshold = f64::from(number(def, "backfire_threshold").unwrap_or(0.0) as f32);
            let mut joules = stress * muffle * 1000.0;
            if part.systems.faults.contains("fault_engine_filter_air") {
                joules *= joules;
            }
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
/// pays for its drag, slowing down is silent. BN limits reverse thrust to
/// 60% unless an electric motor is enabled.
pub(in crate::world::vehicles) fn load(before: i8, after: i8, electric: bool) -> Option<u32> {
    let (old, new) = (before.unsigned_abs(), after.unsigned_abs());
    if new > old {
        Some(if after < 0 && !electric { 600 } else { 1000 })
    } else if after == before && new > 0 {
        // An aircraft is faster than the four squares of a road.
        Some((u32::from(new) * 250).min(1000))
    } else {
        None
    }
}

/// BN spares up to a quarter of the load for a skilled driver.
pub(in crate::world::vehicles) fn skilled(load: u32, driving: u8) -> u32 {
    let cost = ((100.0 - 2.5 * f32::from(driving)) / 100.0).max(0.75);
    ((load as f32 * cost) as u32).max(10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction::East, Point};
    use std::path::Path;

    fn real() -> VehicleCatalog {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        VehicleCatalog::load(&root).unwrap()
    }

    fn truck(data: &VehicleCatalog, parts: &[(&str, [i16; 2])]) -> Vehicle {
        let mut v = Vehicle::new(1, "test", "valley", Point { x: 50, y: 50 }, East);
        for &(id, offset) in parts {
            let hp = data.parts()[id].durability;
            let mut part = VehiclePart::new(id, offset, hp);
            if id == "tank_medium" {
                (part.fuel, part.charges) = (Some("gasoline".into()), 100);
            }
            v.parts.push(part);
        }
        v.battery_j = 1_000_000;
        v
    }

    fn volume(v: &Vehicle, data: &VehicleCatalog, load: u32) -> Option<u8> {
        let throttle = Throttle {
            load,
            reverse: false,
        };
        run(v, data, throttle, None).map(|r| r.volume)
    }

    /// The real engines and muffler, so that the values inherited from
    /// `engine_combustion` are covered. The expected dB are those of BN
    /// noise_and_smoke at loads 10, 500 and 1000.
    #[test]
    fn real_engines_are_as_loud_as_in_bn() {
        let data = real();
        let rows = [
            ("engine_inline4", [26, 29, 46], [10, 11, 18]),
            ("engine_v6", [31, 44, 72], [12, 17, 28]),
            ("engine_v8", [38, 68, 114], [15, 27, 45]),
            ("engine_v12", [53, 122, 139], [21, 48, 82]),
        ];
        for (engine, plain, muffled) in rows {
            let fuel = data.parts()[engine].fuels[0].clone();
            let mut v = truck(&data, &[(engine, [0, 0]), ("tank_medium", [1, 0])]);
            v.parts[1].fuel = Some(fuel);
            let loud = |v: &Vehicle| [10, 500, 1000].map(|load| volume(v, &data, load).unwrap());
            assert_eq!(loud(&v), plain, "{engine}");
            v.parts.push(VehiclePart::new("muffler", [-1, 0], 50));
            assert_eq!(loud(&v), muffled, "{engine}");
        }
    }

    /// `commercial_airliner` mounts its mufflers and eight stereos only in
    /// the palette of its blueprint, so the catalog must expand them.
    #[test]
    fn a_blueprint_brings_its_mufflers_and_speakers() {
        let data = real();
        let model = &data.prototypes()["commercial_airliner"];
        let count = |flag: &str| {
            let parts = model.parts.iter().map(|m| &data.parts()[&m.part]);
            parts.filter(|d| d.flags.contains(flag)).count()
        };
        assert_eq!(count("STEREO"), 8);
        assert!(count("MUFFLER") > 0);
    }

    /// A broken muffler passes all, a half one 70 %, and of two the better
    /// counts and names the square where the smoke leaves.
    #[test]
    fn only_the_best_muffler_counts() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [1, 0])]);
        v.parts.push(VehiclePart::new("muffler", [0, 1], 25));
        assert_eq!(volume(&v, &data, 1000), Some(50));
        v.parts.push(VehiclePart::new("muffler", [0, 2], 50));
        assert_eq!(volume(&v, &data, 1000), Some(28));
        // Both at load 25000: the smoke certainly leaves, past the muffler.
        let mut rolls = Random(3);
        let throttle = Throttle {
            load: 25_000,
            reverse: false,
        };
        let puff = run(&v, &data, throttle, Some(&mut rolls)).unwrap().smoke;
        assert_eq!(puff.iter().map(|p| p.0).collect::<Vec<_>>(), [[-1, 2]]);
        v.parts[2].hp = 0;
        v.parts[3].hp = 0;
        assert_eq!(volume(&v, &data, 1000), Some(72));
    }

    /// At idle a V6 smokes with 1000 of 10000, so in a tenth of the seconds.
    /// Smoke passes every part in the row, broken ones too.
    #[test]
    fn smoke_has_the_chance_of_its_energy_and_leaves_behind() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [-1, 0])]);
        let mut rolls = Random(11);
        let puffs = (0..10_000)
            .filter_map(|_| spew(&v, &mut rolls, 1000.0, [0, 0], false))
            .count();
        assert!((880..=1120).contains(&puffs), "{puffs}");
        v.parts[1].hp = 0;
        let back = spew(&v, &mut rolls, 25_000.0, [0, 0], false);
        assert_eq!(back, Some(([-2, 0], 2)));
        let front = spew(&v, &mut rolls, 90_000.0, [0, 0], true);
        assert_eq!(front, Some(([1, 0], 3)));
    }

    /// BN rolls `one_in(int(50 + 150 * health))` below a quarter of the
    /// health only, and the bang has 100 to 140 dB.
    #[test]
    fn a_damaged_engine_backfires_at_the_rate_of_bn() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [1, 0])]);
        let full = data.parts()["engine_v6"].durability;
        let count = |v: &Vehicle| {
            let mut rolls = Random(5);
            let throttle = Throttle {
                load: 10,
                reverse: false,
            };
            let mut bangs = 0;
            for _ in 0..5100 {
                let run = run(v, &data, throttle, Some(&mut rolls)).unwrap();
                for (_, volume) in run.bangs {
                    assert!((100..=140).contains(&volume));
                    bangs += 1;
                }
            }
            bangs
        };
        // Health 1 / 200 gives one_in(50), about 102 bangs.
        v.parts[0].hp = 1;
        let expected = 5100 / (50 + 150 / i64::from(full));
        assert!((expected - 40..=expected + 40).contains(&count(&v)));
        v.parts[0].hp = full.div_ceil(4);
        assert_eq!(count(&v), 0);
    }

    /// The throttle of each kind of drive, and the cut for a skilled driver.
    #[test]
    fn a_drive_maps_to_the_loads_of_bn() {
        assert_eq!(load(0, 1, false), Some(1000));
        assert_eq!(load(3, 4, false), Some(1000));
        assert_eq!(load(1, 1, false), Some(250));
        assert_eq!(load(4, 4, false), Some(1000));
        assert_eq!(load(3, 2, false), None);
        assert_eq!(load(0, -1, false), Some(600));
        assert_eq!(load(0, -1, true), Some(1000));
        assert_eq!(load(-2, -2, false), Some(500));
        assert_eq!(skilled(1000, 0), 1000);
        assert_eq!(skilled(1000, 4), 900);
        assert_eq!(skilled(1000, 10), 750);
        assert_eq!(skilled(750, 3), 693);
        assert_eq!(skilled(10, 10), 10);
    }

    /// The charges do not depend on how the time is cut, and they match
    /// `energy * load / 1000` joules a second of 34200 J gasoline.
    #[test]
    fn idle_fuel_adds_up_over_any_cut() {
        for (watts, load, minute, hour) in [
            (497_500, 10, 8, 523),
            (497_500, 15, 13, 785),
            (1_492_000, 10, 26, 1570),
            (14_425, 138, 3, 209),
        ] {
            let spent = |to| (1..=to).map(|s| sip(watts, load, 34_200, s)).sum::<u32>();
            assert_eq!((spent(60), spent(3600)), (minute, hour), "{watts}");
        }
    }

    /// BN idle load: 10 alone, 15 with a truck alternator on the engine, 20
    /// with a wind turbine. An alternator elsewhere does
    /// not turn, and one stronger than the engine stops it.
    #[test]
    fn the_idle_load_follows_alternators_and_drag() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [1, 0])]);
        assert_eq!(idle_load(&v, &data), Some(10));
        v.parts
            .push(VehiclePart::new("alternator_truck", [2, 0], 1));
        assert_eq!(idle_load(&v, &data), Some(10));
        v.parts[2].offset = [0, 0];
        assert_eq!(idle_load(&v, &data), Some(15));
        v.parts.pop();
        // A wind turbine always drags: 3000 W of 149200. A roadheader only
        // once it can be switched on.
        v.parts.push(VehiclePart::new("xl_wind_turbine", [2, 0], 1));
        assert_eq!(idle_load(&v, &data), Some(20));
        v.parts[2].part = "roadheader".into();
        assert_eq!(idle_load(&v, &data), Some(10));
        v.parts.pop();
        v.parts[1].charges = 0;
        assert_eq!(idle_load(&v, &data), None);
    }

    /// `denat_alcohol` is an engine fuel of the real data whose energy is only
    /// inherited, so no rule can bill it. When the gasoline is gone, a tank of
    /// it must not keep the engine running for free.
    #[test]
    fn a_fuel_that_cannot_be_billed_does_not_run_an_engine() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [1, 0])]);
        assert!(data.parts()["engine_v6"]
            .fuels
            .iter()
            .any(|f| f == "denat_alcohol"));
        let mut spare = v.parts[1].clone();
        (spare.offset, spare.fuel) = ([2, 0], Some("denat_alcohol".into()));
        v.parts.push(spare);
        v.parts[1].charges = 0;
        assert_eq!(idle_load(&v, &data), None);
        assert!(appetite(&v, &data).is_empty());
        v.parts[2].fuel = Some("chem_ethanol".into());
        assert_eq!(appetite(&v, &data).keys().next().unwrap(), "chem_ethanol");
    }

    /// BN divides the alternator load by the power of all engines that are
    /// on. A second engine without fuel halves it: 15 falls to the minimum
    /// of 10, although that engine burns nothing.
    #[test]
    fn a_dry_engine_still_shares_the_idle_load() {
        let data = real();
        let mut v = truck(&data, &[("engine_v6", [0, 0]), ("tank_medium", [1, 0])]);
        v.parts
            .push(VehiclePart::new("alternator_truck", [0, 0], 1));
        assert_eq!(idle_load(&v, &data), Some(15));
        let diesel = &data.parts()["diesel_engine_v6"];
        v.parts.push(VehiclePart::new(
            "diesel_engine_v6",
            [3, 0],
            diesel.durability,
        ));
        assert_eq!(idle_load(&v, &data), Some(10));
        assert_eq!(appetite(&v, &data).len(), 1);
    }
}
