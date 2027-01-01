//! Living-facility parts on vehicles (`veh-comfort`): `SPACE_HEATER`, `COOLER`,
//! `CAMERA`, `CRAFTER`, and `FAUCET`. Curtain open/closed state strictly reuses
//! `PartSystems::open` from `veh-access-doors` (no second state).

use super::{
    fittings::permit,
    systems::{Case, System},
    PartDefinition, Vehicle, VehicleCatalog, World,
};
use crate::world::gates;
use crate::{Direction, Point};
use anyhow::{ensure, Context, Result};

const HEATER_DELTA_C: f32 = 15.0;
const COOLER_DELTA_C: f32 = -15.0;

pub(super) const COMFORT: System = System {
    name: "comfort_on",
    wave: gates::VEH_COMFORT,
    reads: &[],
    check: Some(check),
    load,
    dark,
    ..System::NONE
};

fn is_comfort_device(def: &PartDefinition) -> bool {
    def.flags.contains("SPACE_HEATER")
        || def.flags.contains("COOLER")
        || def.flags.contains("CAMERA")
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        if !part.systems.comfort_on {
            continue;
        }
        ensure!(
            case.world.in_wave(gates::VEH_COMFORT),
            "vehicle comfort state requires current wave rules"
        );
        let def = case
            .data
            .parts()
            .get(&part.part)
            .context("unknown comfort vehicle part")?;
        ensure!(
            part.hp > 0 && is_comfort_device(def),
            "invalid active comfort part"
        );
    }
    Ok(())
}

fn load(vehicle: &Vehicle, data: &VehicleCatalog) -> u64 {
    vehicle
        .parts
        .iter()
        .filter(|p| p.hp > 0 && p.systems.comfort_on)
        .map(|p| data.part_def(p))
        .map(|def| (-i64::from(def.epower)).max(0) as u64)
        .sum()
}

fn dark(vehicle: &mut Vehicle) {
    for part in &mut vehicle.parts {
        part.systems.comfort_on = false;
    }
}

/// A sleeping surface and the cargo compartment directly under the sleeper.
/// Broken seats lose their padding, but BN still searches their contents.
pub(in crate::world) struct VehicleBed<'a> {
    pub comfort: i32,
    pub warmth: Option<i32>,
    vehicle: &'a Vehicle,
    hold: Option<usize>,
}

impl VehicleBed<'_> {
    pub fn items(&self) -> impl Iterator<Item = u64> + '_ {
        self.vehicle
            .cargo
            .iter()
            .zip(&self.vehicle.cargo_parts)
            .filter(move |(_, index)| Some(**index) == self.hold)
            .map(|(&id, _)| id)
    }
}

impl World<'_> {
    pub(in crate::world) fn vehicle_bed(&self) -> Option<VehicleBed<'_>> {
        let vehicle = self.vehicle_at(self.player)?;
        if !self.in_wave(gates::VEH_BEDDING) {
            return Some(VehicleBed {
                comfort: 0,
                warmth: Some(0),
                vehicle,
                hold: None,
            });
        }
        let data = self.parts_data();
        let mut seat = None;
        let mut hold = None;
        for (i, part) in vehicle.parts.iter().enumerate() {
            if vehicle.position(part.offset) != Some(self.player) {
                continue;
            }
            let def = data.part_def(part);
            if part.hp > 0 && seat.is_none() && def.has_flag("BOARDABLE") {
                seat = def.bedding;
            }
            if hold.is_none() && def.has_flag("CARGO") {
                hold = Some(i);
            }
        }
        let comfort = seat.map_or_else(
            || {
                -i32::from(
                    self.vehicle_foothold(&self.map, vehicle, self.player)
                        .unwrap_or(0),
                )
            },
            |(comfort, _)| comfort,
        );
        Some(VehicleBed {
            comfort,
            warmth: seat.map(|(_, warmth)| warmth),
            vehicle,
            hold,
        })
    }

    /// Toggle the `SPACE_HEATER`, `COOLER`, or `CAMERA` units of the kind at
    /// `part_index`. BN switches all working units of a kind together.
    /// Switching on needs vehicle power.
    pub fn toggle_vehicle_comfort(&mut self, vehicle: u32, part_index: usize) -> Result<bool> {
        ensure!(
            self.in_wave(gates::VEH_COMFORT),
            "vehicle comfort requires current wave rules"
        );
        self.ensure_switches(vehicle)?;
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let v = self.vehicle(vehicle).context("unknown vehicle")?;
        let part = v.parts.get(part_index).context("unknown part")?;
        let def = fleet
            .data
            .parts()
            .get(&part.part)
            .context("unknown part def")?;
        ensure!(
            part.hp > 0 && is_comfort_device(def),
            "part is not a working comfort device"
        );
        let next = !part.systems.comfort_on;
        if next {
            permit!(
                self.vehicle_supplied(&fleet.state, v),
                "차량에 전력이 없습니다.",
                "The vehicle has no power."
            );
        }
        let kind = ["SPACE_HEATER", "COOLER", "CAMERA"]
            .into_iter()
            .find(|&flag| def.flags.contains(flag))
            .context("part is not a working comfort device")?;
        let data = fleet.data.clone();
        for part in &mut self.vehicle_mut(vehicle).parts {
            let same = data
                .parts()
                .get(&part.part)
                .is_some_and(|d| d.flags.contains(kind));
            if same && part.hp > 0 {
                part.systems.comfort_on = next;
            }
        }
        Ok(next)
    }

    /// Whether part `part_index` on `vehicle` is switched on as a comfort device.
    pub fn vehicle_comfort_active(&self, vehicle: u32, part_index: usize) -> bool {
        if !self.in_wave(gates::VEH_COMFORT) {
            return false;
        }
        self.fleet
            .as_ref()
            .and_then(|f| f.state.vehicles.iter().find(|v| v.id == vehicle))
            .and_then(|v| v.parts.get(part_index))
            .is_some_and(|p| p.hp > 0 && p.systems.comfort_on)
    }

    /// Temperature delta (°C) inside the vehicle at `at` from active powered
    /// `SPACE_HEATER` (+15°C) and `COOLER` (-15°C) units.
    pub fn vehicle_cabin_temp_delta_c(&self, at: Point) -> f32 {
        if !self.in_wave(gates::VEH_COMFORT) {
            return 0.0;
        }
        let Some(fleet) = &self.fleet else {
            return 0.0;
        };
        let Some(v) = self
            .vehicles()
            .find(|v| v.zone == self.active_zone() && v.position_inside(at))
        else {
            return 0.0;
        };
        if !self.vehicle_supplied(&fleet.state, v) {
            return 0.0;
        }
        let mut heat = false;
        let mut cool = false;
        for (part, def) in v.working(&fleet.data) {
            if !part.systems.comfort_on {
                continue;
            }
            heat |= def.flags.contains("SPACE_HEATER");
            cool |= def.flags.contains("COOLER");
        }
        match (heat, cool) {
            (true, false) => HEATER_DELTA_C,
            (false, true) => COOLER_DELTA_C,
            _ => 0.0,
        }
    }

    /// World positions of powered, active `CAMERA` parts on `vehicle`.
    pub fn vehicle_cameras_active(&self, vehicle: u32) -> Vec<Point> {
        if !self.in_wave(gates::VEH_COMFORT) {
            return Vec::new();
        }
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let Some(v) = fleet.state.vehicles.iter().find(|v| v.id == vehicle) else {
            return Vec::new();
        };
        if !self.vehicle_supplied(&fleet.state, v) {
            return Vec::new();
        }
        v.working(&fleet.data)
            .filter(|(p, d)| p.systems.comfort_on && d.flags.contains("CAMERA"))
            .filter_map(|(p, _)| v.position(p.offset))
            .collect()
    }

    /// Whether a working `CRAFTER` part sits on a powered vehicle at or adjacent to `at`.
    pub fn vehicle_crafter_available(&self, at: Point) -> bool {
        if !self.in_wave(gates::VEH_COMFORT) {
            return false;
        }
        let Some(fleet) = &self.fleet else {
            return false;
        };
        Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .chain(std::iter::once(at))
            .any(|p| {
                self.vehicles()
                    .filter(|v| {
                        v.zone == self.active_zone()
                            && v.position_inside(p)
                            && self.vehicle_supplied(&fleet.state, v)
                    })
                    .any(|v| {
                        v.working(&fleet.data)
                            .any(|(_, d)| d.flags.contains("CRAFTER"))
                    })
            })
    }

    /// Total water charges available from a vehicle tank behind a working
    /// `FAUCET` part at or adjacent to `at`.
    pub fn faucet_water_available(&self, at: Point) -> u32 {
        if !self.in_wave(gates::VEH_COMFORT) {
            return 0;
        }
        let Some(fleet) = &self.fleet else {
            return 0;
        };
        let mut best = 0_u32;
        for p in Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .chain(std::iter::once(at))
        {
            for v in self
                .vehicles()
                .filter(|v| v.zone == self.active_zone() && v.position_inside(p))
            {
                let has_faucet = v
                    .working(&fleet.data)
                    .any(|(_, d)| d.flags.contains("FAUCET"));
                if !has_faucet {
                    continue;
                }
                let water: u32 = v
                    .parts
                    .iter()
                    .filter(|part| part.hp > 0 && part.fuel.as_deref() == Some("water"))
                    .map(|part| part.charges)
                    .sum();
                best = best.max(water);
            }
        }
        best
    }
}

impl Vehicle {
    fn position_inside(&self, target: Point) -> bool {
        self.parts
            .iter()
            .any(|part| self.position(part.offset) == Some(target))
    }
}
