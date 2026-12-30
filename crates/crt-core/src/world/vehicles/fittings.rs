//! What the parts that a survivor works by hand share: the reason of a
//! refusal in both languages, and who reaches the switches of a vehicle.

use super::{noise::Ready, Vehicle, World};
use crate::world::gates;
use crate::world::work::Words;

/// Why a vehicle part cannot be used now. A client shows the words.
#[derive(Debug)]
pub struct FittingRefusal(pub Words);

impl std::fmt::Display for FittingRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.en)
    }
}

impl std::error::Error for FittingRefusal {}

pub(super) fn refusal(ko: impl Into<String>, en: impl Into<String>) -> anyhow::Error {
    FittingRefusal(Words::new(ko, en)).into()
}

/// Return the refusal unless the condition holds.
macro_rules! permit {
    ($cond:expr, $ko:expr, $en:expr) => {
        if !$cond {
            return Err(crate::world::vehicles::fittings::refusal($ko, $en));
        }
    };
}
pub(super) use permit;

/// What a part does when the survivor works it by hand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FittingKind {
    Heater,
    Cooler,
    Camera,
    Plow,
    Planter,
    Reaper,
    Scoop,
    BikeRack,
    Harness,
    Carrier,
}

/// One such part, or for a switch all working parts of its kind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fitting {
    pub part: usize,
    pub kind: FittingKind,
    /// A switch that is on.
    pub on: bool,
    /// The animal or the vehicle that the part holds.
    pub holds: Option<String>,
}

const SWITCHES: [(&str, FittingKind); 7] = [
    ("SPACE_HEATER", FittingKind::Heater),
    ("COOLER", FittingKind::Cooler),
    ("CAMERA", FittingKind::Camera),
    ("PLOW", FittingKind::Plow),
    ("PLANTER", FittingKind::Planter),
    ("REAPER", FittingKind::Reaper),
    ("SCOOP", FittingKind::Scoop),
];

impl World<'_> {
    /// The parts of this vehicle that the survivor can work from here, in the
    /// order of the kinds and then of the parts.
    pub fn vehicle_fittings(&self, vehicle: u32) -> Vec<Fitting> {
        let (Some(v), Some(fleet)) = (self.vehicle(vehicle), self.fleet.as_ref()) else {
            return Vec::new();
        };
        if v.folded_item.is_some() {
            return Vec::new();
        }
        let data = &fleet.data;
        let parts = |flag: &'static str| {
            v.parts.iter().enumerate().filter(move |(_, p)| {
                p.hp > 0
                    && data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.flags.contains(flag))
            })
        };
        let mut found = Vec::new();
        let switches = self.vehicle_switches_reached(vehicle);
        for (flag, kind) in SWITCHES {
            let comfort = matches!(
                kind,
                FittingKind::Heater | FittingKind::Cooler | FittingKind::Camera
            );
            let enabled = if comfort {
                self.in_wave(gates::VEH_COMFORT)
            } else {
                self.vehicle_farming_enabled()
            };
            let Some((part, p)) = parts(flag).next().filter(|_| enabled && switches) else {
                continue;
            };
            found.push(Fitting {
                part,
                kind,
                on: if comfort {
                    p.systems.comfort_on
                } else {
                    p.systems.farming
                },
                holds: None,
            });
        }
        if self.in_wave(gates::VEH_RACK) {
            let racked = self.racked_vehicles(vehicle);
            let mut free = false;
            for (part, _) in parts("BIKE_RACK_VEH") {
                let holds = racked.iter().find(|&&(at, _)| at == part);
                // One row for each loaded vehicle and one to load another.
                if holds.is_none() && (free || self.rack_part_occupied(vehicle, part)) {
                    continue;
                }
                free |= holds.is_none();
                found.push(Fitting {
                    part,
                    kind: FittingKind::BikeRack,
                    on: false,
                    holds: holds.map(|&(_, id)| format!("#{id}")),
                });
            }
        }
        if self.in_wave(gates::VEH_HARNESS) {
            for (part, p) in v.parts.iter().enumerate() {
                let harness = data
                    .parts()
                    .get(&p.part)
                    .is_some_and(|d| d.flags.iter().any(|f| f.starts_with("HARNESS_")));
                if p.hp == 0 || !harness {
                    continue;
                }
                let holds = p.systems.harness.and_then(|slot| {
                    let animal = self.zombies.iter().find(|m| m.spawn_index == slot);
                    animal.map(|m| self.creature_name(m))
                });
                found.push(Fitting {
                    part,
                    kind: FittingKind::Harness,
                    on: false,
                    holds,
                });
            }
        }
        for part in self.vehicle_carrier_parts(vehicle) {
            let holds = self
                .vehicle_animal(vehicle, part)
                .map(|m| self.creature_name(m));
            found.push(Fitting {
                part,
                kind: FittingKind::Carrier,
                on: false,
                holds,
            });
        }
        found
    }

    /// BN `use_controls`: the switches of a vehicle answer at its controls, or
    /// at its electronic controls, and only once it is not locked.
    pub(super) fn ensure_switches(&self, vehicle: u32) -> anyhow::Result<()> {
        let v = self.vehicle(vehicle);
        let data = self.fleet.as_ref().map(|f| &f.data);
        let (Some(v), Some(data)) = (v, data) else {
            return Err(refusal("차량이 없습니다.", "There is no vehicle."));
        };
        match self.controls(v, data, &["CONTROLS", "CTRL_ELECTRONIC"]) {
            Ready::Yes => {}
            Ready::Locked => {
                return Err(refusal(
                    "조작 장치가 잠겨 있습니다.",
                    "The controls are locked.",
                ))
            }
            _ => {
                return Err(refusal(
                    "조작 장치에 손이 닿지 않습니다.",
                    "No controls in reach.",
                ))
            }
        }
        permit!(
            !self.lowest_deck(vehicle).is_some_and(Vehicle::locked),
            "배선을 직결해야 조작할 수 있습니다.",
            "Hotwire the vehicle first."
        );
        Ok(())
    }

    /// Whether the switches of a vehicle answer the survivor here.
    pub fn vehicle_switches_reached(&self, vehicle: u32) -> bool {
        self.ensure_switches(vehicle).is_ok()
    }
}
