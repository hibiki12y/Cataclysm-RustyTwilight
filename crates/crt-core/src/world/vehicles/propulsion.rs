//! Watercraft buoyancy, water drag, amphibious handling, and rail movement
//! rules, matching BN `vehicle::can_float`, `vehicle::is_watercraft`,
//! `vehicle::coeff_water_drag`, `vehicle::can_use_rails`, and
//! `map::vehicle_wheel_traction`.
//!
//! Pure functions derived from the mounted parts, total mass (parts, fuel,
//! cargo, and boarded people), and the current map; keeps no extra saved state
//! in [`super::VehicleSystems`].
use super::{
    systems::{Ground, System},
    Vehicle, VehicleCatalog, World,
};
use crate::{catalog::flags::PartFlags, world::gates, Map, Point};
use std::collections::BTreeSet;

/// BN `water_density` in kg/m^3.
pub const WATER_DENSITY: f64 = 1000.0;
/// BN `GRAVITY_OF_EARTH` in m/s^2.
pub const GRAVITY: f64 = 9.806_65;
/// Move cost on dry road.
pub const LAND_MOVE_COST: u16 = 2;
/// Move cost on rail tracks.
pub const RAIL_MOVE_COST: u16 = 2;
/// Minimum move cost on water.
pub const WATER_MOVE_COST: u16 = 4;

/// How a vehicle is classified for ground/water/rail propulsion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropulsionMode {
    /// Floating vehicle with no working wheels (moves on water only).
    Boat,
    /// Floating vehicle with working non-rail wheels (moves on land and water).
    Amphibious,
    /// Rail-only wheeled vehicle (moves on `RAIL` tiles only).
    Rail,
    /// Ordinary wheeled/unpowered land vehicle.
    Land,
}

/// Hydrostatic and drag metrics matching BN `vehicle::coeff_water_drag` and
/// `vehicle::max_buoyancy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterMetrics {
    pub hull_area_m2: f64,
    pub hull_coverage: f64,
    pub hull_height_m: f64,
    pub draft_m: f64,
    pub mass_kg: f64,
    pub water_drag: f64,
    pub max_buoyancy_n: f64,
    pub can_float: bool,
}

/// Row registered in `vehicles::systems::SYSTEMS`.
pub(super) const ROW: System = System {
    name: "propulsion",
    wave: gates::VEH_WATERCRAFT,
    ground: ground_cost,
    rest: is_deep_water,
    ..System::NONE
};

pub(super) fn is_deep_water(map: &Map<'_>, at: Point) -> bool {
    map.resident(at)
        .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
}

pub(super) fn is_swimmable(map: &Map<'_>, at: Point) -> bool {
    map.resident(at)
        .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"))
}

pub(super) fn is_rail_tile(map: &Map<'_>, at: Point) -> bool {
    map.resident(at).is_some_and(|c| {
        c.terrain.flags.contains("RAIL")
            || c.furniture
                .as_ref()
                .is_some_and(|f| f.flags.contains("RAIL"))
    })
}

fn has_flag(map: &Map<'_>, at: Point, flag: &str) -> bool {
    map.resident(at)
        .is_some_and(|c| c.terrain.flags.contains(flag))
}

fn water_cost(drag: f64) -> u16 {
    let extra = (drag / 500.0).ceil().clamp(0.0, 12.0) as u16;
    WATER_MOVE_COST.saturating_add(extra)
}

fn ground_cost(world: &World<'_>, v: &Vehicle, map: &Map<'_>, at: Point) -> Option<Ground> {
    let data = &world.fleet.as_ref()?.data;
    let deep = is_deep_water(map, at);
    let swim = !deep && is_swimmable(map, at);
    let counts = v.propulsion_counts(data);
    if deep {
        if !counts.has_floats {
            return None;
        }
        let mass_kg = world.propulsion_mass_kg(v, data);
        let metrics = v.water_metrics(data, mass_kg);
        return Some(if metrics.can_float {
            Ground::Open(water_cost(metrics.water_drag))
        } else {
            Ground::Barred
        });
    }
    if counts.can_use_rails() {
        return if is_rail_tile(map, at) && map.standing_cost(at).is_some() {
            Some(Ground::Open(RAIL_MOVE_COST))
        } else {
            Some(Ground::Barred)
        };
    }
    if counts.is_boat_only() {
        if swim {
            let mass_kg = world.propulsion_mass_kg(v, data);
            let metrics = v.water_metrics(data, mass_kg);
            if metrics.can_float {
                return Some(Ground::Open(water_cost(metrics.water_drag)));
            }
        }
        return Some(Ground::Barred);
    }
    if swim && counts.is_amphibious() {
        let mass_kg = world.propulsion_mass_kg(v, data);
        let metrics = v.water_metrics(data, mass_kg);
        if metrics.can_float {
            return Some(Ground::Open(water_cost(metrics.water_drag)));
        }
    }
    None
}

/// True when every working `RAIL` wheel of `to` rests on a `RAIL` tile.
pub(super) fn rail_turn_allowed(map: &Map<'_>, v: &Vehicle, data: &VehicleCatalog) -> bool {
    v.working(data)
        .filter(|(_, d)| d.flag_bits.has(PartFlags::WHEEL) && d.flag_bits.has(PartFlags::RAIL))
        .all(|(p, _)| v.position(p.offset).is_some_and(|at| is_rail_tile(map, at)))
}

struct PropulsionCounts {
    wheels: usize,
    rail_wheels: usize,
    has_floats: bool,
    has_land_wheels: bool,
}

impl PropulsionCounts {
    fn can_use_rails(&self) -> bool {
        self.rail_wheels > 0 && self.wheels == self.rail_wheels
    }

    fn is_boat_only(&self) -> bool {
        self.has_floats && self.wheels == 0
    }

    fn is_amphibious(&self) -> bool {
        self.has_floats && self.has_land_wheels
    }
}

impl Vehicle {
    fn propulsion_counts(&self, data: &VehicleCatalog) -> PropulsionCounts {
        let mut counts = PropulsionCounts {
            wheels: 0,
            rail_wheels: 0,
            has_floats: false,
            has_land_wheels: false,
        };
        for (_, d) in self.working(data) {
            if d.flag_bits.has(PartFlags::FLOATS) {
                counts.has_floats = true;
            }
            if d.flag_bits.has(PartFlags::WHEEL) {
                counts.wheels += 1;
                if d.flag_bits.has(PartFlags::RAIL) {
                    counts.rail_wheels += 1;
                } else {
                    counts.has_land_wheels = true;
                }
            }
        }
        counts
    }

    /// BN `vehicle::coeff_water_drag` and `vehicle::max_buoyancy` using total
    /// vehicle mass (parts, fuel, cargo, and boarded people when aboard).
    pub fn water_metrics(&self, data: &VehicleCatalog, mass_kg: f64) -> WaterMetrics {
        let has_any_floats = self
            .working(data)
            .any(|(_, d)| d.flag_bits.has(PartFlags::FLOATS));

        let mut hull: Vec<(i16, bool)> = self
            .parts
            .iter()
            .filter_map(|p| {
                let def = data.part_def(p);
                (p.hp > 0 && def.location == "under")
                    .then_some((p.offset[1], def.flag_bits.has(PartFlags::FLOATS)))
            })
            .collect();
        if hull.is_empty() && has_any_floats {
            hull = self
                .parts
                .iter()
                .filter_map(|p| {
                    let def = data.part_def(p);
                    (p.hp > 0 && def.location == "structure")
                        .then_some((p.offset[1], def.flag_bits.has(PartFlags::FLOATS)))
                })
                .collect();
        }

        let hull_floats = hull.iter().filter(|&&(_, floats)| floats).count();
        let hull_coverage = if hull.is_empty() {
            0.0
        } else {
            (hull_floats as f64 / hull.len() as f64).clamp(0.0, 1.0)
        };
        let width_y: BTreeSet<i16> = hull.iter().map(|&(y, _)| y).collect();
        let width_m = width_y.len().max(1) as f64;
        let hull_area_m2 = if hull_coverage == 0.0 {
            0.0
        } else {
            hull.len() as f64 * hull_coverage.max(0.1)
        };
        let draft_m = if hull_area_m2 == 0.0 {
            1.0
        } else {
            (mass_kg / WATER_DENSITY / hull_area_m2).max(0.0)
        };
        let hull_height_m = if hull_coverage == 0.0 {
            0.0
        } else {
            0.3 + 0.5 * hull_coverage
        };
        let c_water_drag = 1.25 - hull_coverage;
        let water_drag = c_water_drag * width_m * draft_m * 0.5 * WATER_DENSITY;
        let max_buoyancy_n = hull_area_m2 * hull_height_m * WATER_DENSITY * GRAVITY;
        let weight_n = mass_kg * GRAVITY;
        let can_float = hull_area_m2 > 0.0 && weight_n <= max_buoyancy_n;

        WaterMetrics {
            hull_area_m2,
            hull_coverage,
            hull_height_m,
            draft_m,
            mass_kg,
            water_drag,
            max_buoyancy_n,
            can_float,
        }
    }

    /// BN `vehicle::can_float`.
    pub fn can_float(&self, data: &VehicleCatalog, mass_kg: f64) -> bool {
        self.water_metrics(data, mass_kg).can_float
    }

    /// BN `vehicle::can_use_rails`: at least one working `RAIL` wheel, and no
    /// mixed non-rail wheels.
    pub fn can_use_rails(&self, data: &VehicleCatalog) -> bool {
        self.propulsion_counts(data).can_use_rails()
    }

    /// Has at least one working `FLOATS` part and zero working wheels.
    pub fn is_boat_only(&self, data: &VehicleCatalog) -> bool {
        self.propulsion_counts(data).is_boat_only()
    }

    /// Has working `FLOATS` parts and at least one working non-rail wheel.
    pub fn is_amphibious(&self, data: &VehicleCatalog) -> bool {
        self.propulsion_counts(data).is_amphibious()
    }

    /// True if at least half the vehicle's mounts sit on water tiles.
    pub fn is_in_water(&self, map: &Map<'_>) -> bool {
        let mut total = 0usize;
        let mut water = 0usize;
        for p in &self.parts {
            if let Some(at) = self.position(p.offset) {
                total += 1;
                if is_swimmable(map, at) || is_deep_water(map, at) {
                    water += 1;
                }
            }
        }
        total > 0 && 2 * water >= total
    }

    /// True if any mount sits on deep water.
    pub fn is_in_deep_water(&self, map: &Map<'_>) -> bool {
        self.parts
            .iter()
            .filter_map(|p| self.position(p.offset))
            .any(|at| is_deep_water(map, at))
    }

    /// BN `vehicle::is_watercraft`.
    pub fn is_watercraft(&self, data: &VehicleCatalog, map: &Map<'_>) -> bool {
        self.is_in_deep_water(map) || (self.is_in_water(map) && self.is_boat_only(data))
    }

    /// Propulsion classification for UI and physics queries.
    pub fn propulsion_mode(&self, data: &VehicleCatalog) -> PropulsionMode {
        let counts = self.propulsion_counts(data);
        if counts.can_use_rails() {
            PropulsionMode::Rail
        } else if counts.is_boat_only() {
            PropulsionMode::Boat
        } else if counts.is_amphibious() {
            PropulsionMode::Amphibious
        } else {
            PropulsionMode::Land
        }
    }

    /// Surface-aware drag: water drag in water, land rolling resistance on dry
    /// ground.
    pub fn effective_drag(&self, data: &VehicleCatalog, map: &Map<'_>, mass_kg: f64) -> f64 {
        if self.is_watercraft(data, map) || (self.is_in_water(map) && self.is_amphibious(data)) {
            self.water_metrics(data, mass_kg).water_drag
        } else {
            f64::from(LAND_MOVE_COST)
        }
    }
}

impl World<'_> {
    /// Total mass in kg reusing `vehicle_mass_mg` and `aboard_mass_mg` (parts,
    /// fuel, cargo, and boarded people when aboard).
    pub(super) fn propulsion_mass_kg(&self, v: &Vehicle, data: &VehicleCatalog) -> f64 {
        let mut mg = self.vehicle_mass_mg(v, data);
        if self
            .boarded_vehicle()
            .is_some_and(|aboard| aboard.id == v.id)
        {
            mg = mg.saturating_add(self.aboard_mass_mg());
        }
        mg as f64 / 1_000_000.0
    }

    /// Snapshot-restore twin of `propulsion_mass_kg` reading `saved` instead
    /// of `self.fleet`, which is not yet populated during `restore_vehicles`.
    pub(super) fn saved_propulsion_mass_kg(
        &self,
        saved: &super::State,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> f64 {
        let mut mg = self.vehicle_mass_mg_in(saved, v, data);
        if saved.boarded == Some(v.id) {
            mg = mg.saturating_add(self.aboard_mass_mg_in(Some(saved)));
        }
        mg as f64 / 1_000_000.0
    }

    /// True when a boat or floating vehicle can actively propel on water.
    pub(super) fn is_watercraft_ready(&self, v: &Vehicle, data: &VehicleCatalog) -> bool {
        self.is_watercraft_ready_on(v, data, &self.map)
    }

    /// True when a boat or floating vehicle can actively propel on `map`.
    pub(super) fn is_watercraft_ready_on(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        map: &Map<'_>,
    ) -> bool {
        (v.is_in_deep_water(map) || v.is_in_water(map))
            && v.can_float(data, self.propulsion_mass_kg(v, data))
    }

    /// Whether `vehicle` can float in deep water under BN buoyancy rules.
    pub fn vehicle_can_float(&self, id: u32) -> Option<bool> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        Some(v.can_float(data, self.propulsion_mass_kg(v, data)))
    }

    /// Full BN water/buoyancy metrics for `vehicle`.
    pub fn vehicle_water_metrics(&self, id: u32) -> Option<WaterMetrics> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        Some(v.water_metrics(data, self.propulsion_mass_kg(v, data)))
    }

    /// Whether `vehicle` is a rail-only vehicle (`RAIL` wheels, no mixed wheels).
    pub fn vehicle_can_use_rails(&self, id: u32) -> Option<bool> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        Some(v.can_use_rails(data))
    }

    /// Propulsion mode (`Boat`, `Amphibious`, `Rail`, or `Land`) for `vehicle`.
    pub fn vehicle_propulsion_mode(&self, id: u32) -> Option<PropulsionMode> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        Some(v.propulsion_mode(data))
    }

    /// Surface-aware drag for `vehicle` on the active map.
    pub fn vehicle_effective_drag(&self, id: u32) -> Option<f64> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        Some(v.effective_drag(data, &self.map, self.propulsion_mass_kg(v, data)))
    }

    /// Warning message when exiting a vehicle over water onto a tile that
    /// cannot be swum in.
    pub(super) fn exit_water_warning(&self, v: &Vehicle, exit_pos: Point) -> Option<String> {
        if !self.in_wave(gates::VEH_WATERCRAFT) {
            return None;
        }
        let on_water = v.is_in_water(&self.map) || v.is_in_deep_water(&self.map);
        if !on_water || is_swimmable(&self.map, exit_pos) {
            return None;
        }
        let wet_or_hazard = has_flag(&self.map, exit_pos, "LIQUID")
            || has_flag(&self.map, exit_pos, "NO_FLOOR")
            || !super::road(&self.map, exit_pos);
        wet_or_hazard.then(|| "You cannot swim there!".to_owned())
    }
}
