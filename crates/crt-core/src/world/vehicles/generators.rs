//! Power from wind turbines, water wheels and reactors, and rain funnels
//! over liquid tanks (BN `vehicle::power_parts` and `vehicle::update_time`).
//!
//! Wind and water are sampled once for each minute, as the sun is. A reactor
//! needs the battery, so the power clock asks [`react`] once for each second
//! that it can have something to give.
use super::{
    systems::{Case, System},
    tank_capacity, PartDefinition, Pool, Store, Vehicle, VehicleCatalog, VehiclePart, World,
};
use crate::{overmap::LevelCoord, Catalog, Map, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub(super) const ROW: System = System {
    name: "generator",
    wave: crate::world::gates::VEH_GENERATORS,
    check: Some(check),
    supply,
    pass,
    ..System::NONE
};

/// BN `PLUTONIUM_CHARGES`: the reactor charges that one plutonium cell gives.
const PER_CELL: u32 = 500;
/// The fraction of a rain charge is kept in millionths.
const MICRO: u64 = 1_000_000;
/// The side of one overmap tile in squares.
const SECTOR: u16 = 24;
/// BN moves to refill a vehicle part (`veh_interact::serialize_activity`).
const LOAD_MOVES: u32 = 1000;

/// State of a reactor or of a funnel.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Generator {
    /// A reactor that the player has switched on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) on: bool,
    /// Joules already drawn from the next fuel charge of a reactor.
    #[serde(default, skip_serializing_if = "is_zero")]
    used_j: u32,
    /// Rain under one charge that a funnel holds, in millionths.
    #[serde(default, skip_serializing_if = "is_zero")]
    rain: u32,
}

impl Generator {
    /// A partly spent charge cannot be removed as a fresh cell.
    pub(super) fn partial_charge(&self) -> bool {
        self.used_j != 0
    }

    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A reactor or a plutonium generator of one vehicle, as the player sees it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reactor {
    /// Index of the mounted part.
    pub part: usize,
    pub on: bool,
    pub broken: bool,
    /// The item that it burns.
    pub fuel: String,
    pub charges: u32,
    pub capacity: u32,
}

/// Watts that each kind of generator gives now. `None`: the vehicle has none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PowerSources {
    pub solar: Option<u64>,
    pub wind: Option<u64>,
    pub water_wheel: Option<u64>,
    pub reactor: Option<u64>,
}

fn burns(def: &PartDefinition) -> bool {
    def.has_flag("REACTOR")
}

fn perpetual(def: &PartDefinition) -> bool {
    def.has_flag("PERPETUAL") && def.epower > 0
}

fn is_on(part: &VehiclePart, def: &PartDefinition) -> bool {
    part.systems.generator.on || part.hp > 0 && perpetual(def)
}

/// BN `part_epower_w`: a damaged producer gives less, rounded down.
fn output(part: &VehiclePart, def: &PartDefinition) -> u64 {
    u64::try_from(def.epower).unwrap_or(0) * u64::from(part.hp) / u64::from(def.durability.max(1))
}

/// Fuel charges that the reactor of `def` holds, or zero.
pub(super) fn capacity(items: &Catalog, def: &PartDefinition) -> u32 {
    if !burns(def) {
        return 0;
    }
    items
        .item_definition(&def.item)
        .map_or(0, |item| item.tool_capacity)
}

/// Fuel charges of a vehicle that weigh as much as one item charge. BN
/// divides the weight of loaded plutonium by `PLUTONIUM_CHARGES`.
pub(super) fn charges_per_item(fuel: &str) -> u64 {
    if fuel == "plut_cell" {
        u64::from(PER_CELL)
    } else {
        1
    }
}

/// The wind at a turbine in m/s (BN `open_windpower` and `get_local_windpower`).
fn local_wind(wind_kmh: u16, z: i8, forest: bool, blocked: bool) -> f64 {
    let mut wind = f64::from(wind_kmh) * (1. / 3.6);
    if forest {
        wind /= 2.;
    }
    if z > 0 {
        wind += f64::from(z) * wind.min(8. * (1. / 3.6));
    }
    if blocked {
        wind /= 10.;
    }
    wind
}

/// BN `wind_turbine_power_w`. A tenth of the open wind is too weak.
fn turbine_watts(rated: u64, wind_kmh: u16, z: i8, forest: bool, blocked: bool) -> u64 {
    let local = local_wind(wind_kmh, z, forest, blocked);
    if local <= f64::from(wind_kmh) * (1. / 3.6) / 10. {
        return 0;
    }
    (rated as f64 * local).round() as u64
}

/// The neighbor that can shelter a turbine (BN `convert_wind_to_coord`).
fn windward(degrees: u16) -> (i16, i16) {
    match degrees {
        330.. => (0, -1),
        301.. => (-1, -1),
        240.. => (-1, 0),
        211.. => (-1, 1),
        150.. => (0, 1),
        121.. => (1, 1),
        60.. => (1, 0),
        31.. => (1, -1),
        _ => (0, -1),
    }
}

/// Millionths of a water charge that a funnel of `size_ml` collects in one
/// minute of rain of `mm_per_hour` (BN `funnel_charges_per_turn`).
fn rain_per_minute(size_ml: u64, charge_mg: u64, mm_per_hour: u32) -> u64 {
    let radius = (size_ml / 250) as f64;
    let charge_ml = (charge_mg / 1000) as f64;
    if charge_ml <= 0. {
        return 0;
    }
    let area = std::f64::consts::PI * radius * radius;
    let charges = area * f64::from(mm_per_hour) * 60. / 3600. / (charge_ml * 1000.);
    (charges * MICRO as f64).round() as u64
}

/// BN `proc_weather_sum`: millimetres for each hour. Acid rain fills nothing.
fn rain_rate(rain: bool, acidic: bool, precipitation: u8) -> u32 {
    if !rain || acidic {
        return 0;
    }
    [0, 1, 4, 6, 8][usize::from(precipitation.min(4))]
}

fn level(world: &World<'_>, v: &Vehicle) -> Option<i8> {
    let Some(map) = world.zone_map(&v.zone) else {
        let base = world.vehicle(v.base()).filter(|b| b.id != v.id)?;
        return level(world, base)?.checked_add(i8::try_from(v.level()).ok()?);
    };
    let level = LevelCoord::from_zone_id(&v.zone).map_or(map.elevation(), |c| c.z);
    Some(if map.elevation() < 0 {
        map.elevation()
    } else {
        level
    })
}

fn weather_at(world: &World<'_>, second: u64) -> Option<crate::Weather> {
    let e = world.environment.as_ref()?;
    let moves = second * u64::from(MOVES_PER_TURN);
    Some(world.map.catalog().weather_at(e.calendar, e.seed, moves))
}

fn has_flag(v: &Vehicle, data: &VehicleCatalog, flag: &str) -> bool {
    v.parts.iter().any(|p| data.part_def(p).has_flag(flag))
}

/// BN `open_windpower` halves the wind on the overmap terrain `forest` and
/// `forest_water`. `forest_thick` is another type and does not count.
fn in_forest(map: &Map<'_>, at: Point) -> bool {
    let near = |p: u16, origin: u16| p.checked_sub(origin).is_some_and(|d| d < SECTOR);
    map.section
        .iter()
        .chain(map.floor_sections.iter())
        .any(|s| {
            matches!(s.map.as_str(), "forest" | "forest_water")
                && near(at.x, s.origin.x)
                && near(at.y, s.origin.y)
        })
}

/// Working turbines under the open sky, above ground.
fn wind_watts(world: &World<'_>, v: &Vehicle, data: &VehicleCatalog, second: u64) -> u64 {
    let (Some(map), Some(z), Some(weather)) = (
        world.zone_map(world.sky_zone(v)),
        level(world, v),
        weather_at(world, second),
    ) else {
        return 0;
    };
    if z < 0 {
        return 0;
    }
    let (dx, dy) = windward(weather.wind_degrees);
    v.working(data)
        .filter(|(_, d)| d.has_flag("WIND_TURBINE"))
        .filter_map(|(p, d)| {
            let at = v.position(p.offset).filter(|&at| map.outdoors(at))?;
            let blocked =
                at.x.checked_add_signed(dx)
                    .zip(at.y.checked_add_signed(dy))
                    .and_then(|(x, y)| map.at(Point { x, y }))
                    .is_some_and(|c| crate::world::items::has_flag(c, "BLOCK_WIND"));
            Some(turbine_watts(
                output(p, d),
                weather.wind_kmh,
                z,
                in_forest(map, at),
                blocked,
            ))
        })
        .sum()
}

/// Working water wheels on flowing water, above ground.
fn wheel_watts(world: &World<'_>, v: &Vehicle, data: &VehicleCatalog) -> u64 {
    let Some(map) = world.zone_map(&v.zone) else {
        return 0;
    };
    if level(world, v).is_some_and(|z| z < 0) {
        return 0;
    }
    v.working(data)
        .filter(|(p, d)| {
            d.has_flag("WATER_WHEEL")
                && v.position(p.offset)
                    .and_then(|at| map.at(at))
                    .is_some_and(|c| crate::world::items::has_flag(c, "CURRENT"))
        })
        .map(|(p, d)| output(p, d))
        .sum()
}

fn supply(world: &World<'_>, v: &Vehicle, data: &VehicleCatalog, second: u64) -> Option<u64> {
    let (mut wind, mut water) = (false, false);
    for p in &v.parts {
        let def = data.part_def(p);
        wind |= def.has_flag("WIND_TURBINE");
        water |= def.has_flag("WATER_WHEEL");
        if wind && water {
            break;
        }
    }
    (wind || water).then(|| {
        let wind = if wind {
            wind_watts(world, v, data, second)
        } else {
            0
        };
        wind + wheel_watts(world, v, data)
    })
}

/// Whether a reactor of this vehicle is switched on.
pub(super) fn running(v: &Vehicle, data: &VehicleCatalog) -> bool {
    v.parts.iter().any(|p| is_on(p, data.part_def(p)))
}

/// One second of the reactors (BN `vehicle::power_parts`): the joules that
/// they give while `demand` joules are missing. BN lets each reactor cover
/// the whole demand. When none of those switched on can work, all go off.
pub(super) fn react(v: &mut Vehicle, data: &VehicleCatalog, demand: u64) -> u64 {
    if demand == 0 {
        return 0;
    }
    let (mut online, mut working, mut given) = (false, false, 0);
    for part in &mut v.parts {
        let def = &data.parts()[&part.part];
        if !is_on(part, def) {
            continue;
        }
        online = true;
        if part.hp == 0 {
            continue;
        }
        let most = output(part, def).min(demand);
        if perpetual(def) {
            working = true;
            given += most;
        } else if part.charges > 0 && def.power > 0 {
            // One charge is this many battery units, each of one kJ.
            let each = u64::from(def.power.unsigned_abs()) * 1000;
            let used = u64::from(part.systems.generator.used_j);
            let give = most.min(u64::from(part.charges) * each - used);
            let burnt = ((used + give) / each) as u32;
            part.systems.generator.used_j = ((used + give) % each) as u32;
            part.remove_charges(burnt);
            working = true;
            given += give;
        }
    }
    if online && !working {
        for part in &mut v.parts {
            part.systems.generator.on = false;
        }
    }
    given
}

/// The first part under a funnel that takes rain (BN `update_time`), with its
/// capacity. BN turns clean water that it tops up into raw water.
fn rain_tank(
    v: &Vehicle,
    data: &VehicleCatalog,
    items: &Catalog,
    offset: [i16; 2],
) -> Option<(usize, u32)> {
    v.parts.iter().enumerate().find_map(|(i, p)| {
        let def = &data.parts()[&p.part];
        if p.offset != offset || p.hp == 0 {
            return None;
        }
        ["water", "water_clean"].into_iter().find_map(|liquid| {
            let fits = def.accepts_liquid(liquid)
                && (p.charges == 0 || p.fuel.as_deref() == Some(liquid))
                && p.charges < tank_capacity(items, def, liquid);
            let capacity = tank_capacity(items, def, "water");
            (fits && capacity > 0).then_some((i, capacity))
        })
    })
}

/// Whether a working `WATER_PURIFIER` part sits on the same mount as `offset`.
fn has_purifier(v: &Vehicle, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
    v.working(data)
        .any(|(p, d)| p.offset == offset && d.has_flag("WATER_PURIFIER"))
}

/// Battery joules required per water charge purified by a `WATER_PURIFIER`
/// part (BN `itype_water_purifier->charges_to_use()`, 1 kJ per battery charge).
fn purify_cost_per_charge_j(items: &Catalog) -> u64 {
    let charges = items
        .item_definition("water_purifier")
        .map_or(1, |d| u64::from(d.charges_per_use.max(1)));
    charges.saturating_mul(1000)
}

/// Deduct `joules` from the vehicle's shared power network (local battery,
/// jumper cables, multi-deck joins, and connected grids) without partial
/// drains.
fn draw_purifier_power(world: &mut World<'_>, id: u32, joules: u64) -> bool {
    let Some(fleet) = world.fleet.as_ref() else {
        return false;
    };
    let linked = world.linked_charge_j(&fleet.state, id).is_some();
    if !linked {
        if world.vehicle_network_charge_j(id).unwrap_or(0) < joules {
            return false;
        }
        let missing = world.draw_vehicle_power(id, joules);
        debug_assert_eq!(missing, 0);
        return true;
    }
    let order = world.resolve_links(&fleet.state).walk(Store::Vehicle(id));
    let mut banks = world.circuits(world.elapsed_moves);
    if world.walk_charge_j(&fleet.state, &banks, &order) < joules {
        return false;
    }
    let state = &mut world.fleet.as_mut().expect("enabled").state;
    let cables = state.cables.as_mut().expect("linked");
    let mut pool = Pool {
        vehicles: &mut state.vehicles,
        capacities: &[],
        banks: &mut banks,
        cables: &mut cables.grid,
    };
    let missing = pool.draw(&order, joules);
    debug_assert_eq!(missing, 0);
    world.commit_banks(&banks);
    world.reconcile_vehicle_power();
    true
}

/// Fill the tanks under the funnels for each minute that has begun.
fn pass(world: &mut World<'_>, id: u32, start: u64) {
    let second = u64::from(MOVES_PER_TURN);
    let minutes = start / second / 60 + 1..world.elapsed_moves / second / 60 + 1;
    if minutes.is_empty() {
        return;
    }
    let purifier_wave = world.in_wave(crate::world::gates::VEH_FUNNEL_PURIFIER);
    let Some((buried, funnels)) = world.fleet.as_ref().and_then(|fleet| {
        let v = fleet.state.vehicles.get(id.checked_sub(1)? as usize)?;
        let sky = world.sky_zone(v);
        let buried = level(world, v).is_some_and(|z| z < 0);
        let map = world.zone_map(sky)?;
        let funnels = v
            .parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let def = fleet.data.part_def(p);
                if p.hp == 0 || !def.has_flag("FUNNEL") {
                    return None;
                }
                let at = v.position(p.offset)?;
                map.outdoors(at).then_some((i, p.offset, def.size_ml))
            })
            .collect::<Vec<_>>();
        Some((buried, funnels))
    }) else {
        return;
    };
    let weight = world
        .map
        .catalog()
        .item_definition("water")
        .map(|d| d.weight_for(1));
    let (false, Some(weight), false) = (funnels.is_empty(), weight, buried) else {
        return;
    };
    let cost_per_charge_j = purify_cost_per_charge_j(world.map.catalog());
    for minute in minutes {
        // The weather of the minute that has just ended.
        let Some(w) = weather_at(world, (minute - 1) * 60) else {
            break;
        };
        let rate = rain_rate(w.rain, w.acidic, w.precipitation);
        if rate == 0 {
            continue;
        }
        for &(funnel, offset, size) in &funnels {
            let step = {
                let Some(fleet) = world.fleet.as_ref() else {
                    return;
                };
                let v = &fleet.state.vehicles[id as usize - 1];
                let items = world.map.catalog();
                let Some((tank, capacity)) = rain_tank(v, &fleet.data, items, offset) else {
                    continue;
                };
                let held = u64::from(v.parts[funnel].systems.generator.rain)
                    + rain_per_minute(size, weight, rate);
                let rem = (held % MICRO) as u32;
                let charges = u32::try_from(held / MICRO).unwrap_or(u32::MAX);
                let part = &v.parts[tank];
                let raw_total = part.charges.saturating_add(charges).min(capacity);
                let def = fleet.data.part_def(part);
                let clean_cap = if purifier_wave {
                    tank_capacity(items, def, "water_clean")
                } else {
                    0
                };
                let clean_total = part.charges.saturating_add(charges).min(clean_cap);
                let added_clean = clean_total.saturating_sub(part.charges);
                let already_clean =
                    part.charges == 0 || part.fuel.as_deref() == Some("water_clean");
                let purifier = purifier_wave
                    && added_clean > 0
                    && def.accepts_liquid("water_clean")
                    && has_purifier(v, &fleet.data, offset);
                let cost_j = if purifier {
                    let qty = if already_clean {
                        added_clean
                    } else {
                        clean_total
                    };
                    u64::from(qty).saturating_mul(cost_per_charge_j)
                } else {
                    0
                };
                (tank, rem, charges, raw_total, clean_total, purifier, cost_j)
            };
            let (tank, rem, charges, raw_total, clean_total, purifier, cost_j) = step;
            world.vehicle_mut(id).parts[funnel].systems.generator.rain = rem;
            if charges == 0 {
                continue;
            }
            let purified = purifier && (cost_j == 0 || draw_purifier_power(world, id, cost_j));
            let tank_part = &mut world.vehicle_mut(id).parts[tank];
            if purified {
                tank_part.fuel = Some("water_clean".into());
                tank_part.charges = clean_total;
            } else {
                tank_part.fuel = Some("water".into());
                tank_part.charges = raw_total;
            }
            // BN replaces the stack with fresh rain without poison.
            tank_part.liquid = None;
        }
    }
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        let state = part.systems.generator;
        if state.is_empty() {
            continue;
        }
        let def = case
            .data
            .parts()
            .get(&part.part)
            .context("unknown vehicle part")?;
        ensure!(!state.on || burns(def), "only a reactor can be on");
        let each = u64::try_from(def.power).unwrap_or(0) * 1000;
        ensure!(
            state.used_j == 0 || burns(def) && u64::from(state.used_j) < each,
            "invalid reactor fuel use"
        );
        ensure!(
            state.rain == 0 || def.has_flag("FUNNEL") && u64::from(state.rain) < MICRO,
            "invalid collected rain"
        );
    }
    Ok(())
}

impl World<'_> {
    pub(super) fn generators_enabled(&self) -> bool {
        self.in_wave(crate::world::gates::VEH_GENERATORS)
    }

    /// Fuel charges that a saved reactor part can hold of `fuel`.
    pub(super) fn reactor_room(&self, def: &PartDefinition, fuel: &str) -> Option<u32> {
        let room = capacity(self.map.catalog(), def);
        (self.generators_enabled() && room > 0 && def.fuels.iter().any(|f| f == fuel))
            .then_some(room)
    }

    /// A spawned vehicle has reactors as full as its tanks. Mapgen rolls
    /// them again as BN `init_state` does.
    pub(super) fn stock_reactors(&self, v: &mut Vehicle, fuel_pct: u8) {
        let Some(fleet) = self.fleet.as_ref().filter(|_| self.generators_enabled()) else {
            return;
        };
        for part in &mut v.parts {
            let def = &fleet.data.parts()[&part.part];
            let room = u64::from(capacity(self.map.catalog(), def));
            let charges = (room * u64::from(fuel_pct) / 100) as u32;
            if let Some(fuel) = def.fuels.first().filter(|_| charges > 0) {
                part.fuel = Some(fuel.clone());
                part.charges = charges;
            }
        }
    }

    /// The reactors of a vehicle that burn fuel.
    pub fn vehicle_reactors(&self, id: u32) -> Vec<Reactor> {
        let (Some(v), Some(fleet), true) = (
            self.vehicle(id),
            self.fleet.as_ref(),
            self.generators_enabled(),
        ) else {
            return vec![];
        };
        v.parts
            .iter()
            .enumerate()
            .filter_map(|(part, p)| {
                let def = &fleet.data.parts()[&p.part];
                let capacity = capacity(self.map.catalog(), def);
                let fuel = def.fuels.first().filter(|_| capacity > 0)?.clone();
                Some(Reactor {
                    part,
                    on: p.systems.generator.on,
                    broken: p.hp == 0,
                    fuel,
                    charges: p.charges,
                    capacity,
                })
            })
            .collect()
    }

    /// The reactor switch of BN's electronics menu: all working reactors go on
    /// if none is on, else all go off. It takes no time.
    pub fn toggle_reactors(&mut self, id: u32) -> Result<()> {
        ensure!(self.hp > 0, "vehicle out of reach");
        let working = self.vehicle_reactors(id);
        let working = working.iter().filter(|r| !r.broken).collect::<Vec<_>>();
        ensure!(!working.is_empty(), "no working reactor");
        let v = self.vehicle(id).context("unknown vehicle")?;
        ensure!(self.nearby(v), "vehicle out of reach");
        let on = working.iter().all(|r| !r.on);
        let v = self.vehicle_mut(id);
        for reactor in working {
            v.parts[reactor.part].systems.generator.on = on;
        }
        Ok(())
    }

    /// A carried item that can fuel a reactor, with the item charges.
    fn reactor_fuel_item(&self, fuel: &str) -> Option<(u64, u32)> {
        self.instances()
            .filter(|it| it.position.is_none() && self.conjured_seconds(it.id).is_none())
            .find_map(|it| {
                if fuel == "plut_cell" {
                    return (self.item_id(it.kind) == fuel)
                        .then(|| Some((it.id, u32::from(self.pack_charges(it.id)?))))?;
                }
                let stack = self.contents(it.id)?;
                (self.item_id(stack.kind) == fuel).then_some((it.id, u32::from(stack.charges)))
            })
    }

    /// Put carried fuel into one reactor and return the item charges used.
    /// A plutonium cell gives 500 charges; what does not fit is lost, as in
    /// BN `item::reload`.
    pub fn load_reactor(&mut self, id: u32, part: usize) -> Result<u32> {
        let reactor = self.vehicle_reactors(id).into_iter();
        let reactor = reactor
            .into_iter()
            .find(|r| r.part == part)
            .context("no reactor there")?;
        let v = self.vehicle(id).context("unknown vehicle")?;
        ensure!(self.hp > 0 && self.nearby(v), "vehicle out of reach");
        ensure!(v.speed == 0, "brake first");
        ensure!(!reactor.broken, "the reactor is broken");
        let room = reactor.capacity.saturating_sub(reactor.charges);
        ensure!(room > 0, "the reactor is full");
        let (item, held) = self
            .reactor_fuel_item(&reactor.fuel)
            .context("no fuel for this reactor")?;
        let per_item = charges_per_item(&reactor.fuel) as u32;
        let used = held.min(room.div_ceil(per_item));
        let mut next = self.clone();
        if reactor.fuel == "plut_cell" {
            for _ in 0..used {
                next.spend_portion(item);
            }
        } else {
            next.drain_vessel(item, u16::try_from(used)?)?;
        }
        let part = &mut next.vehicle_mut(id).parts[part];
        part.fuel = Some(reactor.fuel);
        part.charges = reactor.capacity.min(
            reactor
                .charges
                .saturating_add(used.saturating_mul(per_item)),
        );
        next.work(LOAD_MOVES)?;
        *self = next;
        Ok(used)
    }

    /// What each generator of a vehicle gives now (BN's vehicle screen).
    pub fn vehicle_power_sources(&self, id: u32) -> Option<PowerSources> {
        let v = self.vehicle(id).filter(|_| self.generators_enabled())?;
        let data = &self.fleet.as_ref()?.data;
        let seconds = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let minute = seconds / 60 * 60;
        let solar = has_flag(v, data, "SOLAR_PANEL").then(|| {
            let calendar = self.fleet.as_ref().expect("enabled").calendar;
            let light = calendar.at(minute * u64::from(MOVES_PER_TURN)).solar_light;
            (v.panel_watts(self, data) as f64 * f64::from(light) / 100.).round() as u64
        });
        let reactor = v
            .parts
            .iter()
            .map(|p| (p, &data.parts()[&p.part]))
            .filter(|(_, d)| burns(d) || perpetual(d))
            .map(|(p, d)| if is_on(p, d) { output(p, d) } else { 0 })
            .reduce(|a, b| a + b);
        Some(PowerSources {
            solar,
            wind: has_flag(v, data, "WIND_TURBINE").then(|| wind_watts(self, v, data, minute)),
            water_wheel: has_flag(v, data, "WATER_WHEEL").then(|| wheel_watts(self, v, data)),
            reactor,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{overmap::SiteSection, Calendar, Direction, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// An open pavement with one turbine, on the overmap terrain `terrain`.
    fn mill<'a>(data: &'a Catalog, cars: &VehicleCatalog, terrain: &str, seed: u64) -> World<'a> {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":vec![".".repeat(40); 32],"fill_ter":"t_pavement"}),
        )
        .unwrap();
        let mut map = spec.build(data).unwrap();
        map.section = Some(SiteSection {
            map: terrain.into(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        });
        let mut w = World::new(map, Point { x: 9, y: 9 }).unwrap();
        let calendar = Calendar::new(45, 12, 30).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(calendar, seed).unwrap();
        w.enable_vehicles(cars, calendar).unwrap();
        w.spawn_vehicle("mill", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        w
    }

    /// Why: BN halves the wind in a forest and in a swamp, and in no other
    /// terrain. How: the same turbine and weather on four overmap terrains.
    #[test]
    fn a_forest_halves_the_wind_of_a_turbine() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let part = |id: &str, item: &str, location: &str| {
            json!({"type":"vehicle_part","id":id,"item":item,"location":location,
                "durability":50,"epower":67,"flags":[]})
        };
        let mut turbine = part("turbine", "wind_turbine", "on_roof");
        turbine["flags"] = json!(["WIND_TURBINE"]);
        let rows = json!([
            part("frame", "frame", "structure"),
            turbine,
            {"type":"vehicle","id":"mill","name":"mill",
                "parts":[{"x":0,"y":0,"parts":["frame","turbine"]}]},
        ]);
        let cars = VehicleCatalog::from_json(&rows.to_string()).unwrap();
        let watts = |terrain: &str, seed: u64| {
            let w = mill(&data, &cars, terrain, seed);
            w.vehicle_power_sources(1).unwrap().wind.unwrap()
        };
        let seed = (0..100).find(|&s| watts("field", s) > 1).unwrap();
        let open = watts("field", seed);
        for (terrain, share) in [("forest", 2), ("forest_water", 2), ("forest_thick", 1)] {
            assert!(
                watts(terrain, seed).abs_diff(open / share) <= 1,
                "{terrain}"
            );
        }
    }

    /// Why: BN scales a turbine by the local wind in m/s. How: 36 km/h is
    /// 10 m/s; a forest halves it, a floor above ground adds up to 8 km/h and
    /// a blocker leaves a tenth, which is too weak on the ground.
    #[test]
    fn turbine_power_follows_bn() {
        assert_eq!(turbine_watts(67, 36, 0, false, false), 670);
        assert_eq!(turbine_watts(67, 36, 0, true, false), 335);
        assert_eq!(turbine_watts(67, 36, 1, false, false), 819);
        assert_eq!(turbine_watts(67, 36, 0, false, true), 0);
        // (36 + 8) / 10 km/h is more than a tenth of 36 km/h.
        assert_eq!(turbine_watts(67, 36, 1, false, true), 82);
        assert_eq!(turbine_watts(67, 0, 0, false, false), 0);
    }

    /// Why: the shelter of a turbine is the square that BN reads. How: check
    /// both ends of the ranges of its angle table.
    #[test]
    fn the_windward_square_follows_bn_angles() {
        assert_eq!(windward(0), (0, -1));
        assert_eq!(windward(45), (1, -1));
        assert_eq!(windward(90), (1, 0));
        assert_eq!(windward(135), (1, 1));
        assert_eq!(windward(180), (0, 1));
        assert_eq!(windward(225), (-1, 1));
        assert_eq!(windward(270), (-1, 0));
        assert_eq!(windward(315), (-1, -1));
        assert_eq!(windward(337), (0, -1));
    }

    /// Why: a funnel must collect BN's amount. How: a 75 L funnel has a radius
    /// of 300 mm; heavy rain of 8 mm/h gives 0.150796 charges of 250 g a minute.
    #[test]
    fn funnel_rain_follows_bn() {
        assert_eq!(rain_per_minute(75_000, 250_000, 8), 150_796);
        assert_eq!(rain_rate(true, false, 4), 8);
        assert_eq!(rain_rate(true, true, 4), 0);
        assert_eq!(rain_rate(false, false, 4), 0);
    }

    /// What: a rain funnel with a working `WATER_PURIFIER` part (`water_purifier`
    /// or `craft_rig`) on the same mount purifies collected rain into
    /// `water_clean` and spends `1 kJ` per purified charge, while missing,
    /// broken, low-battery, and pre-fix wave cases keep raw `water` with `0 J`
    /// spent. Why: #598 left `rain_tank()`/`pass()` ignoring `WATER_PURIFIER`
    /// parts and downgrading `water_clean` tanks. How: simulate 1 hour of
    /// non-acidic rain using real `data/json` parts across all variants.
    #[test]
    fn funnel_purifier_keeps_clean_water_and_handles_missing_or_low_power() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let cars = data.vehicle_catalog().unwrap();
        let calendar = Calendar::new(15, 12, 30).unwrap();
        let seed = (0..500u64)
            .find(|&s| {
                (0..60u64).any(|m| {
                    let w = data.weather_at(calendar, s, m * 60 * u64::from(MOVES_PER_TURN));
                    rain_rate(w.rain, w.acidic, w.precipitation) >= 4
                })
            })
            .expect("rainy spring seed");
        let run =
            |wave: Wave, purifier: Option<(&str, u16)>, fuel: &str, charges: u32, bat: u64| {
                let map = serde_json::from_value::<MapSpec>(
                    json!({"rows": vec![".".repeat(16); 16], "fill_ter": "t_pavement"}),
                )
                .unwrap()
                .build(&data)
                .unwrap();
                let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
                w.enable_wave(wave).unwrap();
                w.set_survivor(Survivor::new(&data)).unwrap();
                w.enable_needs().unwrap();
                w.enable_environment(calendar, seed).unwrap();
                w.enable_vehicles(cars, calendar).unwrap();
                w.enable_vehicle_cables().unwrap();
                let id = w
                    .spawn_vehicle("car", Point { x: 8, y: 8 }, Direction::East, 0)
                    .unwrap();
                let v = w.vehicle_mut(id);
                let proto = v.parts[0].clone();
                let mk = |name: &str, hp: u16| {
                    let mut p = proto.clone();
                    p.part = name.into();
                    p.offset = [0, 0];
                    p.hp = hp;
                    p.fuel = None;
                    p.charges = 0;
                    p.liquid = None;
                    p.systems = Default::default();
                    p
                };
                v.parts = vec![
                    mk("frame_vertical", 100),
                    mk("storage_battery", 100),
                    mk("tank_small", 100),
                    mk("funnel", 100),
                ];
                if let Some((name, hp)) = purifier {
                    v.parts.push(mk(name, hp));
                }
                if charges > 0 {
                    v.parts[2].fuel = Some(fuel.into());
                    v.parts[2].charges = charges;
                }
                v.battery_j = bat;
                v.sync_part_ids(cars);
                w.elapsed_moves = 3600 * u64::from(MOVES_PER_TURN);
                pass(&mut w, id, 0);
                let v = w.vehicle(id).unwrap();
                let tank = &v.parts[2];
                (v.battery_j, tank.fuel.clone(), tank.charges)
            };

        let (bat, fuel, total) = run(
            Wave::CURRENT,
            Some(("water_purifier", 100)),
            "water_clean",
            10,
            5_000_000,
        );
        let added = total - 10;
        assert!(added > 0, "expected rain to collect");
        assert_eq!(fuel.as_deref(), Some("water_clean"));
        assert_eq!(bat, 5_000_000 - u64::from(added) * 1000);

        let (bat, fuel, empty_total) = run(
            Wave::CURRENT,
            Some(("water_purifier", 100)),
            "",
            0,
            5_000_000,
        );
        assert_eq!(empty_total, added);
        assert_eq!(fuel.as_deref(), Some("water_clean"));
        assert_eq!(bat, 5_000_000 - u64::from(added) * 1000);

        let (bat, fuel, rig_total) = run(
            Wave::CURRENT,
            Some(("craft_rig", 80)),
            "water_clean",
            10,
            5_000_000,
        );
        assert_eq!(rig_total, total);
        assert_eq!(fuel.as_deref(), Some("water_clean"));
        assert_eq!(bat, 5_000_000 - u64::from(added) * 1000);

        // Raw water tank is purified together with the first arriving drop.
        let (bat, fuel, raw_total) = run(
            Wave::CURRENT,
            Some(("water_purifier", 100)),
            "water",
            10,
            5_000_000,
        );
        assert_eq!(raw_total, total);
        assert_eq!(fuel.as_deref(), Some("water_clean"));
        assert_eq!(bat, 5_000_000 - u64::from(total) * 1000);

        // Missing, broken, low-battery, and pre-fix waves keep raw water.
        assert_eq!(
            run(Wave::CURRENT, None, "water_clean", 10, 5_000_000),
            (5_000_000, Some("water".into()), total)
        );
        assert_eq!(
            run(
                Wave::CURRENT,
                Some(("water_purifier", 0)),
                "water_clean",
                10,
                5_000_000
            ),
            (5_000_000, Some("water".into()), total)
        );
        assert_eq!(
            run(
                Wave::CURRENT,
                Some(("water_purifier", 100)),
                "water_clean",
                10,
                500
            ),
            (500, Some("water".into()), total)
        );
        assert_eq!(
            run(
                Wave::of_release("0.284.0").unwrap(),
                Some(("water_purifier", 100)),
                "water_clean",
                10,
                5_000_000
            ),
            (5_000_000, Some("water".into()), total)
        );
    }
}
