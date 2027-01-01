//! Read-only instruments for BN's vehicle inspection window. The attainable
//! speeds in still air are distinct from the simulation's tile speed limit.
use super::{
    bunker_capacity, noise::alternator_watts, propulsion::GRAVITY, seats::rolling_factor,
    tank_capacity, towing::Gauge, Vehicle, VehicleCatalog, World,
};
use std::collections::BTreeMap;

/// Speeds in cm/s and acceleration in cm/s², as in BN.
#[derive(Clone, Debug, PartialEq)]
pub struct VehiclePerformance {
    pub air_drag: f64,
    pub rolling_drag: f64,
    pub static_drag: i64,
    pub safe_watts: u64,
    pub max_watts: u64,
    pub safe_speed: u32,
    pub top_speed: u32,
    pub acceleration: u32,
    pub offroad: u8,
    pub damage_percent: u8,
    /// Charges left and capacity, by fuel, on all decks combined.
    pub fuel: BTreeMap<String, (u64, u64)>,
    /// Water drag, safe speed, top speed and acceleration for a hull.
    pub water: Option<(f64, u32, u32, u32)>,
    pub battery_watts: i64,
}

/// Power must balance the two resistances at a steady speed. This function
/// increases on the nonnegative half-line, bounded by the air-only solution.
fn ground_speed(watts: u64, air: f64, rolling: f64) -> u32 {
    let power = watts as f64;
    let (mut low, mut high) = (0.0, (power / air).cbrt());
    for _ in 0..48 {
        let speed = (low + high) / 2.0;
        let drag = air * speed * speed + rolling * (speed + 33.33);
        if drag * speed < power {
            low = speed;
        } else {
            high = speed;
        }
    }
    (high * 100.0) as u32
}

impl World<'_> {
    pub(super) fn vehicle_performance(
        &self,
        base: &Vehicle,
        data: &VehicleCatalog,
        mass: f64,
    ) -> VehiclePerformance {
        let v = &*self.whole(base);
        // `whole` shifts the other decks sideways to keep engine mounts
        // distinct. Measure each real deck before adding its frontal drag.
        let (air_drag, lift) = self
            .decks(base.id)
            .map(|deck| deck.airframe(data))
            .fold((0.0, 0.0), |(drag, lift), frame| {
                (drag + frame.drag, lift + frame.balloon)
            });
        let supported = (mass - lift / GRAVITY).max(0.0);
        let rolling_drag = GRAVITY * 0.000225 * rolling_factor(v, data) * supported;
        let power = |safe| {
            self.engine_power(
                v,
                data,
                Gauge {
                    fueled: false,
                    safe,
                },
            )
        };
        let (safe_watts, max_watts) = (power(true), power(false));
        let safe_speed = ground_speed(safe_watts, air_drag, rolling_drag);
        let top_speed = ground_speed(max_watts, air_drag, rolling_drag);
        let load = self
            .towed_by_vehicle(base.id)
            .map_or(0.0, |towed| self.propulsion_mass_kg(towed, data));
        let acceleration = |top_speed: u32| {
            if base.engine_on {
                let ratio = (max_watts as f64 / (mass + load).max(1.0)).floor();
                (10_000.0 * ratio / f64::from(447.max(top_speed / 4))) as u32
            } else {
                0
            }
        };
        let water = v.working(data).any(|(_, d)| d.has_flag("FLOATS")).then(|| {
            let drag = base.water_metrics(data, mass).water_drag;
            let speed = |power: u64| ((power as f64 / (drag + air_drag)).cbrt() * 100.0) as u32;
            let top = speed(max_watts);
            (drag, speed(safe_watts), top, acceleration(top))
        });
        let mut fuel = BTreeMap::<String, (u64, u64)>::new();
        let items = self.map.catalog();
        let (mut maximum, mut damage) = (0_u64, 0_u64);
        let mut static_drag = 0_i64;
        let (mut area, mut ratings, mut wheels) = (0.0, 0.0, 0_u32);
        for part in &v.parts {
            let def = data.part_def(part);
            maximum += u64::from(def.durability);
            damage += u64::from(def.durability.saturating_sub(part.hp));
            if part.hp == 0 {
                continue;
            }
            if let Some(id) = &part.fuel {
                let capacity = self.reactor_room(def, id).unwrap_or_else(|| {
                    tank_capacity(items, def, id).max(bunker_capacity(items, data, def, id))
                });
                if capacity > 0 {
                    let stored = fuel.entry(id.clone()).or_default();
                    stored.0 += u64::from(part.charges);
                    stored.1 += u64::from(capacity);
                }
            }
            if def.has_flag("POWERED_BY_ENGINE") {
                static_drag += i64::from(def.power);
            }
            if def.has_flag("EXTRA_DRAG") {
                if part.systems.farming {
                    static_drag += i64::from(def.power);
                }
                if def.has_flag("WIND_TURBINE") || def.has_flag("WATER_WHEEL") {
                    static_drag += i64::from(def.power);
                }
            }
            if def.has_flag("WHEEL") {
                wheels += 1;
                area += def
                    .extra
                    .get::<f64>("contact_area")
                    .ok()
                    .flatten()
                    .unwrap_or(1.0);
                ratings += match def
                    .extra
                    .get::<String>("wheel_type")
                    .ok()
                    .flatten()
                    .as_deref()
                {
                    Some("rigid") => 0.1,
                    Some("off-road") => 0.7,
                    Some("racing") => 0.3,
                    Some("treads") => 0.9,
                    Some("rail") => 0.05,
                    _ => 0.5,
                };
            }
        }
        // BN k_traction uses average wheel rating and total contact area.
        let rating = ratings / f64::from(wheels.max(1));
        let traction = area * rating / ((1.0 - rating) * mass.max(1.0));
        let offroad = if self.flight_report(base.id).is_some_and(|f| f.flying)
            || (water.is_some()
                && self
                    .zone_map(&base.zone)
                    .is_some_and(|map| base.is_watercraft(data, map) && base.can_float(data, mass)))
        {
            100
        } else if wheels == 0 {
            0
        } else {
            (100.0 * traction.clamp(0.1, 1.0)) as u8
        };
        let damage_percent = (100 * damage / maximum.max(1)) as u8;
        let mut battery_watts = alternator_watts(v, data).unwrap_or_default() as i64;
        if base.engine_on {
            for (part, def) in v.working(data) {
                if def.has_flag("ENGINE") && !part.systems.engine_off {
                    battery_watts += i64::from(def.epower);
                }
            }
        }
        for deck in self.decks(base.id) {
            if let Some(sources) = self.vehicle_power_sources(deck.id) {
                for watts in [
                    sources.solar,
                    sources.wind,
                    sources.water_wheel,
                    sources.reactor,
                ]
                .into_iter()
                .flatten()
                {
                    battery_watts += watts as i64;
                }
            }
            battery_watts -= deck.accessory_watts(data, self.systems()) as i64;
        }
        VehiclePerformance {
            air_drag,
            rolling_drag,
            static_drag,
            safe_watts,
            max_watts,
            safe_speed,
            top_speed,
            acceleration: acceleration(top_speed),
            offroad,
            damage_percent,
            battery_watts,
            water,
            fuel,
        }
    }
}
