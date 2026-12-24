//! The nine BN vehicle engine faults (`data/json/vehicleparts/faults.json`),
//! their ignition/power effects, persistence in [`PartSystems::faults`], and
//! mending requirements (`src/activity_handlers.cpp: mend_item_finish`).

use super::{
    ignition::starter::Faults as IgnitionFaults,
    systems::{Case, System},
    VehiclePart, World,
};
use crate::{
    crafting::{Component, Quality, RecipeCatalog, Requirements},
    world::gates,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// One BN vehicle engine fault definition and its mending method.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EngineFault {
    pub id: &'static str,
    pub name_en: &'static str,
    pub name_ko: &'static str,
    pub method_id: &'static str,
    pub time_seconds: u32,
    pub skills: &'static [(&'static str, u8)],
    pub quality: &'static str,
    pub quality_level: i16,
    pub components: &'static [&'static str],
}

/// All nine vehicle engine faults from `data/json/vehicleparts/faults.json`.
pub const ENGINE_FAULTS: &[EngineFault] = &[
    EngineFault {
        id: "fault_engine_belt_drive",
        name_en: "Worn drive belt",
        name_ko: "낡은 구동 벨트",
        method_id: "mend_fault_engine_belt_drive_replace",
        time_seconds: 5 * 60,
        skills: &[("mechanics", 2)],
        quality: "WRENCH",
        quality_level: 1,
        components: &["drivebelt", "drivebelt_makeshift"],
    },
    EngineFault {
        id: "fault_engine_glow_plug",
        name_en: "Faulty glow plugs",
        name_ko: "고장 난 예열 플러그",
        method_id: "mend_fault_engine_glow_plug_replace",
        time_seconds: 40 * 60,
        skills: &[("mechanics", 4)],
        quality: "WRENCH_FINE",
        quality_level: 1,
        components: &["glowplug"],
    },
    EngineFault {
        id: "fault_engine_immobiliser",
        name_en: "Active immobiliser",
        name_ko: "작동 중인 이모빌라이저",
        method_id: "mend_fault_engine_immobiliser_deactivate",
        time_seconds: 5 * 60,
        skills: &[("mechanics", 2), ("electronics", 5)],
        quality: "SCREW_FINE",
        quality_level: 1,
        components: &[],
    },
    EngineFault {
        id: "fault_engine_pump_diesel",
        name_en: "Faulty diesel pump",
        name_ko: "고장 난 디젤 펌프",
        method_id: "mend_fault_engine_pump_diesel_replace",
        time_seconds: 40 * 60,
        skills: &[("mechanics", 4)],
        quality: "WRENCH_FINE",
        quality_level: 1,
        components: &["pump_complex"],
    },
    EngineFault {
        id: "fault_engine_filter_air",
        name_en: "Expired air filter",
        name_ko: "수명이 다한 공기 필터",
        method_id: "mend_fault_engine_filter_air_replace",
        time_seconds: 5 * 60,
        skills: &[("mechanics", 1)],
        quality: "SCREW",
        quality_level: 1,
        components: &["filter_air", "filter_air_makeshift"],
    },
    EngineFault {
        id: "fault_engine_filter_fuel",
        name_en: "Expired fuel filter",
        name_ko: "수명이 다한 연료 필터",
        method_id: "mend_fault_engine_filter_fuel_replace",
        time_seconds: 5 * 60,
        skills: &[("mechanics", 1)],
        quality: "SCREW",
        quality_level: 1,
        components: &["filter_liquid", "filter_liquid_makeshift"],
    },
    EngineFault {
        id: "fault_engine_pump_fuel",
        name_en: "Faulty fuel pump",
        name_ko: "고장 난 연료 펌프",
        method_id: "mend_fault_engine_pump_fuel_replace",
        time_seconds: 40 * 60,
        skills: &[("mechanics", 4)],
        quality: "WRENCH_FINE",
        quality_level: 1,
        components: &["well_pump"],
    },
    EngineFault {
        id: "fault_engine_pump_water",
        name_en: "Defective water pump",
        name_ko: "고장 난 냉각수 펌프",
        method_id: "mend_fault_engine_pump_water_replace",
        time_seconds: 20 * 60,
        skills: &[("mechanics", 4)],
        quality: "WRENCH_FINE",
        quality_level: 1,
        components: &["well_pump"],
    },
    EngineFault {
        id: "fault_engine_starter",
        name_en: "Faulty starter motor",
        name_ko: "고장 난 시동 모터",
        method_id: "mend_fault_engine_starter_replace",
        time_seconds: 10 * 60,
        skills: &[("mechanics", 3)],
        quality: "WRENCH_FINE",
        quality_level: 1,
        components: &["motor_small"],
    },
];

pub(super) const ROW: System = System {
    name: "faults",
    wave: gates::ITEMS_ENGINE_FAULTS,
    check: Some(check),
    ..System::NONE
};

/// Look up an engine fault definition by BN id.
pub fn engine_fault(id: &str) -> Option<&'static EngineFault> {
    ENGINE_FAULTS.iter().find(|f| f.id == id)
}

/// Map `PartSystems::faults` to the flags `veh-ignition` consumes.
pub(super) fn ignition_faults(part: &VehiclePart) -> IgnitionFaults {
    let f = &part.systems.faults;
    if f.is_empty() {
        return IgnitionFaults::default();
    }
    IgnitionFaults {
        glow_plug: f.contains("fault_engine_glow_plug"),
        immobiliser: f.contains("fault_engine_immobiliser"),
        starter: f.contains("fault_engine_starter"),
        pump: f.contains("fault_engine_pump_fuel") || f.contains("fault_engine_pump_diesel"),
    }
}

/// BN `m2c *= 0.6` when `fault_engine_filter_fuel` is present.
#[allow(dead_code)]
pub(super) fn power_factor(part: &VehiclePart) -> f64 {
    if part.systems.faults.contains("fault_engine_filter_fuel") {
        0.6
    } else {
        1.0
    }
}

/// BN `fcon *= 2` when `fault_engine_filter_air` is present.
#[allow(dead_code)]
pub(super) fn fuel_factor(part: &VehiclePart) -> u32 {
    if part.systems.faults.contains("fault_engine_filter_air") {
        2
    } else {
        1
    }
}

/// BN disables alternator coupling when `fault_engine_belt_drive` is present.
#[allow(dead_code)]
pub(super) fn belt_broken(part: &VehiclePart) -> bool {
    part.systems.faults.contains("fault_engine_belt_drive")
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        for id in &part.systems.faults {
            ensure!(engine_fault(id).is_some(), "unknown engine fault {id}");
        }
    }
    Ok(())
}

impl World<'_> {
    /// Engine faults attached to `part_index` on `vehicle_id`.
    pub fn vehicle_part_faults(
        &self,
        vehicle_id: u32,
        part_index: usize,
    ) -> Option<&BTreeSet<String>> {
        if !self.in_wave(gates::ITEMS_ENGINE_FAULTS) {
            return None;
        }
        let v = self.vehicle(vehicle_id)?;
        Some(&v.parts.get(part_index)?.systems.faults)
    }

    /// Attach a known engine fault to `part_index` on `vehicle_id`.
    pub fn set_vehicle_part_fault(
        &mut self,
        vehicle_id: u32,
        part_index: usize,
        fault: &str,
    ) -> Result<bool> {
        ensure!(
            self.in_wave(gates::ITEMS_ENGINE_FAULTS),
            "engine faults require the rules of the current wave"
        );
        ensure!(
            engine_fault(fault).is_some(),
            "unknown engine fault {fault}"
        );
        let v = self
            .fleet
            .as_mut()
            .and_then(|f| f.state.vehicles.iter_mut().find(|v| v.id == vehicle_id))
            .context("missing vehicle for engine fault")?;
        let part = v
            .parts
            .get_mut(part_index)
            .context("missing vehicle part for engine fault")?;
        Ok(part.systems.faults.insert(fault.to_owned()))
    }

    /// Check skills, tool quality and components via [`World::check_requirements`],
    /// consume one component, advance the mending time, and remove `fault`.
    pub fn mend_vehicle_engine_fault(
        &mut self,
        recipes: &RecipeCatalog,
        vehicle_id: u32,
        part_index: usize,
        fault: &str,
    ) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_ENGINE_FAULTS),
            "engine faults require the rules of the current wave"
        );
        let spec = engine_fault(fault).context("unknown engine fault")?;
        {
            let v = self.vehicle(vehicle_id).context("missing vehicle")?;
            ensure!(
                v.zone == self.active_zone(),
                "vehicle is not in the active zone"
            );
            let part = v.parts.get(part_index).context("missing vehicle part")?;
            let at = v
                .position(part.offset)
                .context("vehicle part has no position")?;
            ensure!(
                at.x.abs_diff(self.player.x)
                    .max(at.y.abs_diff(self.player.y))
                    <= 1,
                "too far from vehicle engine"
            );
            ensure!(
                part.systems.faults.contains(fault),
                "vehicle part does not have fault {fault}"
            );
        }
        for &(skill, level) in spec.skills {
            ensure!(
                self.skill(skill) >= level,
                "insufficient {skill} skill (need {level})"
            );
        }
        let components = if spec.components.is_empty() {
            Vec::new()
        } else {
            vec![spec
                .components
                .iter()
                .map(|&id| Component {
                    id: id.into(),
                    count: 1,
                    recoverable: false,
                })
                .collect()]
        };
        let reqs = Requirements {
            components,
            tools: Vec::new(),
            qualities: vec![vec![Quality {
                id: spec.quality.into(),
                level: spec.quality_level,
                amount: 1,
            }]],
        };
        let plan = self.check_requirements(recipes, &reqs, 1)?;
        self.apply_consumption(&plan);
        let moves = spec.time_seconds.saturating_mul(MOVES_PER_TURN);
        self.advance_time(moves)?;
        if self.hp == 0 {
            return Ok(());
        }
        let v = self
            .fleet
            .as_mut()
            .and_then(|f| f.state.vehicles.iter_mut().find(|v| v.id == vehicle_id))
            .context("missing vehicle")?;
        let part = v
            .parts
            .get_mut(part_index)
            .context("missing vehicle part")?;
        part.systems.faults.remove(fault);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn yard(wave: Option<Wave>) -> (World<'static>, u32) {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": [".....", ".....", "....."], "fill_ter": "t_dirt"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        let mut v =
            super::super::Vehicle::new(1, "car", "valley", Point { x: 2, y: 1 }, Direction::East);
        v.parts
            .push(VehiclePart::new("frame_vertical", [0, 0], 100));
        v.parts
            .push(VehiclePart::new("engine_inline4", [0, 0], 100));
        let id = v.id;
        w.fleet.as_mut().unwrap().state.vehicles.push(v);
        (w, id)
    }

    /// What: all 9 BN engine faults attach, map to ignition/power flags, omit when
    /// empty, and reject unknown fault ids.
    /// Why: `veh-ignition` and vehicle power rely on these exact fault ids.
    /// How: attach all 9 faults on a part, verify `ignition_faults` and helpers.
    #[test]
    fn all_nine_faults_map_to_ignition_and_power() {
        assert_eq!(ENGINE_FAULTS.len(), 9);
        let mut part = VehiclePart::new("engine_inline4", [0, 0], 1);
        assert!(part.systems.faults.is_empty());
        assert_eq!(ignition_faults(&part), IgnitionFaults::default());
        assert_eq!(power_factor(&part), 1.0);
        assert_eq!(fuel_factor(&part), 1);
        assert!(!belt_broken(&part));

        for f in ENGINE_FAULTS {
            part.systems.faults.insert(f.id.into());
        }
        let ig = ignition_faults(&part);
        assert!(ig.glow_plug && ig.immobiliser && ig.starter && ig.pump);
        assert_eq!(power_factor(&part), 0.6);
        assert_eq!(fuel_factor(&part), 2);
        assert!(belt_broken(&part));
    }

    /// What: faults validate, round-trip through snapshots, and stay omitted when empty.
    /// Why: released saves must stay unchanged and tampered fault ids must fail restore.
    /// How: check fresh save omits `faults`, add a fault, round-trip, tamper id.
    #[test]
    fn engine_faults_round_trip_and_gate_wave() {
        let (mut w, id) = yard(Some(Wave::CURRENT));
        let empty = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(!empty.to_string().contains("fault_engine_"));
        assert!(w
            .set_vehicle_part_fault(id, 1, "fault_engine_starter")
            .unwrap());
        assert!(w
            .set_vehicle_part_fault(id, 1, "fault_engine_not_real")
            .is_err());
        let saved = w.snapshot().unwrap();
        let (mut loaded, _) = yard(Some(Wave::CURRENT));
        loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert!(loaded
            .vehicle_part_faults(id, 1)
            .unwrap()
            .contains("fault_engine_starter"));

        // Tampered unknown fault id fails snapshot restore.
        let bad = serde_json::to_value(&saved).unwrap();
        let text = bad
            .to_string()
            .replace("fault_engine_starter", "fault_fake");
        let bad_snap = serde_json::from_str(&text).unwrap();
        let (mut check, _) = yard(Some(Wave::CURRENT));
        assert!(check
            .restore_snapshot(&bad_snap, |_| unreachable!())
            .is_err());

        // Pre-wave (0.209.0) save carrying faults is rejected by Case::check().
        let old_wave = Wave::of_release("0.209.0").unwrap();
        let mut old_json = serde_json::to_value(&saved).unwrap();
        old_json["wave"] = serde_json::to_value(old_wave).unwrap();
        let old_snap = serde_json::from_value(old_json).unwrap();
        let (mut old, _) = yard(Some(old_wave));
        assert!(old.restore_snapshot(&old_snap, |_| unreachable!()).is_err());
    }

    /// What: mending checks skill, quality and component, consumes the part,
    /// advances exact time, and removes only the targeted fault.
    /// Why: players must not clear engine faults for free or wipe unrelated faults.
    /// How: attach two faults, verify missing-skill refusal, grant skill/tools/part,
    /// mend `fault_engine_belt_drive`, and verify time, consumption, and remaining fault.
    #[test]
    fn mending_checks_requirements_and_clears_one_fault() {
        let recipes = crate::crafting::RecipeCatalog::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let (mut w, id) = yard(Some(Wave::CURRENT));
        w.set_vehicle_part_fault(id, 1, "fault_engine_belt_drive")
            .unwrap();
        w.set_vehicle_part_fault(id, 1, "fault_engine_filter_air")
            .unwrap();
        // Missing skill/tool/component refuses without altering faults.
        assert!(w
            .mend_vehicle_engine_fault(&recipes, id, 1, "fault_engine_belt_drive")
            .is_err());
        assert_eq!(w.vehicle_part_faults(id, 1).unwrap().len(), 2);

        w.enable_training(&crate::character::CharacterProfile::valley(
            Survivor::new(data()),
            0,
        ))
        .unwrap();
        for _ in 0..20 {
            w.practice("mechanics", 500, 4);
        }
        assert!(w.skill("mechanics") >= 2);
        let wrench = data().item_kind("wrench").unwrap();
        let belt = data().item_kind("drivebelt").unwrap();
        w.give_starting_item(wrench).unwrap();
        w.give_starting_item(belt).unwrap();
        let before = w.elapsed_moves();
        w.mend_vehicle_engine_fault(&recipes, id, 1, "fault_engine_belt_drive")
            .unwrap();
        assert_eq!(
            w.elapsed_moves(),
            before + 5 * 60 * u64::from(MOVES_PER_TURN)
        );
        assert_eq!(w.count(belt), 0);
        let left = w.vehicle_part_faults(id, 1).unwrap();
        assert!(!left.contains("fault_engine_belt_drive"));
        assert!(left.contains("fault_engine_filter_air"));
    }
}
