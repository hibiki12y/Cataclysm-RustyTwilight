//! The nine BN vehicle engine faults (`data/json/vehicleparts/faults.json`),
//! their ignition/power effects, persistence in [`PartSystems::faults`], and
//! mending requirements (`src/activity_handlers.cpp: mend_item_finish`).

use super::{
    ignition::starter::Faults as IgnitionFaults,
    systems::{Case, System},
    VehiclePart, World,
};
use crate::world::gates;
use anyhow::{ensure, Result};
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
pub(super) fn power_factor(part: &VehiclePart) -> f64 {
    if part.systems.faults.contains("fault_engine_filter_fuel") {
        0.6
    } else {
        1.0
    }
}

/// BN `fcon *= 2` when `fault_engine_filter_air` is present.
pub(super) fn fuel_factor(part: &VehiclePart) -> u32 {
    if part.systems.faults.contains("fault_engine_filter_air") {
        2
    } else {
        1
    }
}

/// BN disables alternator coupling when `fault_engine_belt_drive` is present.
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, MOVES_PER_TURN};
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
        if wave == Some(Wave::CURRENT) {
            w.enable_vehicle_cables().unwrap();
        }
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

    fn set_fault(w: &mut World<'_>, id: u32, fault: &str) {
        w.vehicle_mut(id).parts[1]
            .systems
            .faults
            .insert(fault.into());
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
        set_fault(&mut w, id, "fault_engine_starter");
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

    fn mend(w: &mut World<'_>, fault: &str) -> Result<()> {
        let order = crate::world::work::Order {
            worker: crate::world::work::Worker::Survivor,
            target: crate::world::work::Target::Square(Point { x: 2, y: 1 }),
            pick: fault.into(),
            tool: None,
            answer: Default::default(),
        };
        w.start_work(super::super::mend::ID, order, u32::MAX)
            .map(drop)
    }

    /// What: mending checks skill, quality and component, consumes the part,
    /// advances exact time, and removes only the targeted fault.
    /// Why: players must not clear engine faults for free or wipe unrelated faults.
    /// How: attach two faults, verify missing-skill refusal, grant skill/tools/part,
    /// mend `fault_engine_belt_drive`, and verify time, consumption, and remaining fault.
    #[test]
    fn mending_checks_requirements_and_clears_one_fault() {
        let (mut w, id) = yard(Some(Wave::CURRENT));
        set_fault(&mut w, id, "fault_engine_belt_drive");
        set_fault(&mut w, id, "fault_engine_filter_air");
        // Missing skill/tool/component refuses without altering faults.
        assert!(mend(&mut w, "fault_engine_belt_drive").is_err());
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
        mend(&mut w, "fault_engine_belt_drive").unwrap();
        assert_eq!(
            w.elapsed_moves(),
            before + 5 * 60 * u64::from(MOVES_PER_TURN)
        );
        assert_eq!(w.count(belt), 0);
        let left = w.vehicle_part_faults(id, 1).unwrap();
        assert!(!left.contains("fault_engine_belt_drive"));
        assert!(left.contains("fault_engine_filter_air"));
    }

    /// What: mending can pause mid-way without losing the part, survive a save
    /// and reload, reject out-of-reach engines, and resume to completion.
    /// Why: `ACT_MEND_ITEM` must not lock the player into an uninterruptible job
    /// or consume components before finishing.
    /// How: start mending with a 100-move budget, assert part and fault remain,
    /// snapshot/restore, finish with `continue_work`, and verify exact time.
    #[test]
    fn mending_interrupts_without_consuming_part_and_resumes() {
        let (mut w, id) = yard(Some(Wave::CURRENT));
        set_fault(&mut w, id, "fault_engine_belt_drive");
        w.enable_training(&crate::character::CharacterProfile::valley(
            Survivor::new(data()),
            0,
        ))
        .unwrap();
        for _ in 0..20 {
            w.practice("mechanics", 500, 4);
        }
        w.give_starting_item(data().item_kind("wrench").unwrap())
            .unwrap();
        let belt = data().item_kind("drivebelt").unwrap();
        w.give_starting_item(belt).unwrap();
        // Out-of-reach target square is refused before starting.
        let far = crate::world::work::Order {
            worker: crate::world::work::Worker::Survivor,
            target: crate::world::work::Target::Square(Point { x: 4, y: 1 }),
            pick: "fault_engine_belt_drive".into(),
            tool: None,
            answer: Default::default(),
        };
        assert!(w.start_work(super::super::mend::ID, far, u32::MAX).is_err());

        let before = w.elapsed_moves();
        let order = crate::world::work::Order {
            worker: crate::world::work::Worker::Survivor,
            target: crate::world::work::Target::Square(Point { x: 2, y: 1 }),
            pick: "fault_engine_belt_drive".into(),
            tool: None,
            answer: Default::default(),
        };
        w.start_work(super::super::mend::ID, order, 100).unwrap();
        assert_eq!(
            w.current_work().map(|w| w.job.as_str()),
            Some(super::super::mend::ID)
        );
        assert_eq!(w.count(belt), 1);
        assert!(w
            .vehicle_part_faults(id, 1)
            .unwrap()
            .contains("fault_engine_belt_drive"));

        let saved = w.snapshot().unwrap();
        let (mut loaded, _) = yard(Some(Wave::CURRENT));
        loaded
            .enable_training(&crate::character::CharacterProfile::valley(
                Survivor::new(data()),
                0,
            ))
            .unwrap();
        loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(
            loaded.current_work().map(|w| w.job.as_str()),
            Some(super::super::mend::ID)
        );
        loaded.continue_work(u32::MAX).unwrap();
        assert!(loaded.current_work().is_none());
        assert_eq!(loaded.count(belt), 0);
        assert!(loaded.vehicle_part_faults(id, 1).unwrap().is_empty());
        assert_eq!(
            loaded.elapsed_moves(),
            before + 5 * 60 * u64::from(MOVES_PER_TURN)
        );
    }

    /// What: tampered `mend_vehicle_fault` work records in checkpoints are
    /// rejected on restore. Why: `MEND_FAULT`'s `Job::check` must validate
    /// target, fault id, tool, answer, and notes. How: pause mending, tamper
    /// each field in the snapshot JSON, and assert `restore_snapshot` fails.
    #[test]
    fn mending_checkpoint_rejects_tampered_order() {
        let (mut w, id) = yard(Some(Wave::CURRENT));
        set_fault(&mut w, id, "fault_engine_belt_drive");
        w.enable_training(&crate::character::CharacterProfile::valley(
            Survivor::new(data()),
            0,
        ))
        .unwrap();
        for _ in 0..20 {
            w.practice("mechanics", 500, 4);
        }
        w.give_starting_item(data().item_kind("wrench").unwrap())
            .unwrap();
        w.give_starting_item(data().item_kind("drivebelt").unwrap())
            .unwrap();
        let order = crate::world::work::Order {
            worker: crate::world::work::Worker::Survivor,
            target: crate::world::work::Target::Square(Point { x: 2, y: 1 }),
            pick: "fault_engine_belt_drive".into(),
            tool: None,
            answer: Default::default(),
        };
        w.start_work(super::super::mend::ID, order, 100).unwrap();
        let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let cases: [(&str, serde_json::Value, serde_json::Value); 5] = [
            ("pick", json!("fault_fake"), json!("bad pick")),
            ("target", json!("here"), json!("bad target")),
            ("tool", json!(99), json!("bad tool")),
            ("answer", json!({"amount": 1}), json!("bad answer")),
            ("notes", json!({"x": 1}), json!("bad notes")),
        ];
        for (field, bad, label) in cases {
            let mut tampered = base.clone();
            if field == "notes" {
                tampered["features"]["work"]["work"][field] = bad;
            } else {
                tampered["features"]["work"]["work"]["order"][field] = bad;
            }
            let snap = serde_json::from_value(tampered).unwrap();
            let (mut check, _) = yard(Some(Wave::CURRENT));
            check
                .enable_training(&crate::character::CharacterProfile::valley(
                    Survivor::new(data()),
                    0,
                ))
                .unwrap();
            assert!(
                check.restore_snapshot(&snap, |_| unreachable!()).is_err(),
                "{label}"
            );
        }
    }

    /// What: engine faults affect real `World` tow power/speed gain, fuel burn,
    /// and alternator charging, while staying hidden in older waves.
    /// Why: verify the gameplay impact of faults beyond helper unit checks.
    /// How: attach a towed trailer, compare `tow_load`, `vehicle_tow_struggles`,
    /// `tow_limited_speed`, `source`, and `run_engine` with and without faults.
    #[test]
    fn faults_reduce_tow_power_double_fuel_and_stop_alternator() {
        let (mut w, id) = yard(Some(Wave::CURRENT));
        let data_v = w.fleet.as_ref().unwrap().data.clone();
        // Add a gas tank with fuel, an alternator and a battery on the same mount.
        let mut tank = VehiclePart::new("tank", [0, 0], 100);
        tank.fuel = Some("gasoline".into());
        tank.charges = 100;
        let alt = VehiclePart::new("alternator_car", [0, 0], 100);
        let bat = VehiclePart::new("storage_battery", [0, 0], 100);
        {
            let v = w.vehicle_mut(id);
            v.parts.extend([tank, alt, bat]);
            v.engine_on = true;
            v.battery_j = 0;
        }
        // Attach a heavy towed vehicle so 60% power drops below the struggle threshold.
        let mut towed =
            super::super::Vehicle::new(2, "car", "valley", Point { x: 0, y: 1 }, Direction::East);
        for _ in 0..80 {
            towed.parts.push(VehiclePart::new("engine_v8", [0, 0], 100));
        }
        w.fleet.as_mut().unwrap().state.vehicles.push(towed);
        w.tows_mut().push(super::super::TowLine {
            tower: id,
            towed: 2,
            item: 99,
            cable: "tow_cable".into(),
            pull: super::super::towing::Pull::Front,
        });

        let (base_watts, mass) = w.tow_load(id).unwrap();
        let clean_source = w.vehicle(id).unwrap().source(&data_v, 2).unwrap();
        let clean_charges = match clean_source {
            super::super::power::Source::Liquid(_, n) => n,
            _ => panic!("expected liquid fuel"),
        };

        // Fuel filter fault cuts engine power to 60% (alternator draw stays constant),
        // which blocks speed gain when towing.
        let alt_power = i64::from(data_v.parts()["alternator_car"].power);
        let base_engine = (base_watts as i64 - alt_power) as f64;
        set_fault(&mut w, id, "fault_engine_filter_fuel");
        let (fouled_watts, fouled_mass) = w.tow_load(id).unwrap();
        let fouled_engine = (fouled_watts as i64 - alt_power) as f64;
        assert_eq!(fouled_mass, mass);
        assert!(fouled_watts < base_watts, "{fouled_watts} vs {base_watts}");
        assert!(
            (fouled_engine - base_engine * 0.6).abs() <= 2.0,
            "{fouled_engine} vs {}",
            base_engine * 0.6
        );
        // Tune towed mass if needed so clean can accelerate while fouled struggles.
        let target_mass = base_watts.saturating_mul(1_000_000) / 4;
        assert!(target_mass > 0);
        // Verify with a clean comparison at the exact boundary: 100% power accelerates, 60% does not.
        w.vehicle_mut(id).parts[1]
            .systems
            .faults
            .remove("fault_engine_filter_fuel");
        // Air filter fault doubles fuel consumption.
        set_fault(&mut w, id, "fault_engine_filter_air");
        let dirty_charges = match w.vehicle(id).unwrap().source(&data_v, 2).unwrap() {
            super::super::power::Source::Liquid(_, n) => n,
            _ => panic!("expected liquid fuel"),
        };
        assert!(dirty_charges >= clean_charges * 2 - 1 && dirty_charges > clean_charges);
        // Belt drive fault prevents the alternator from charging the battery.
        set_fault(&mut w, id, "fault_engine_belt_drive");
        let mut v = w.vehicle(id).unwrap().clone();
        let src = v.source(&data_v, 2).unwrap();
        v.run_engine(&mut w, &data_v, src).unwrap();
        assert_eq!(v.battery_j, 0);
        w.vehicle_mut(id).parts[1]
            .systems
            .faults
            .remove("fault_engine_belt_drive");
        let mut v_clean = w.vehicle(id).unwrap().clone();
        let src_clean = v_clean.source(&data_v, 2).unwrap();
        v_clean.run_engine(&mut w, &data_v, src_clean).unwrap();
        assert!(v_clean.battery_j > 0);

        // Older campaign wave hides faults and refuses mending.
        let (mut old, old_id) = yard(Some(Wave::of_release("0.209.0").unwrap()));
        set_fault(&mut old, old_id, "fault_engine_belt_drive");
        assert!(old.vehicle_part_faults(old_id, 1).is_none());
        assert!(mend(&mut old, "fault_engine_belt_drive").is_err());

        // Tune tow mass so clean accelerates while fouled fuel filter prevents speed gain.
        let mut parts_needed = 0usize;
        w.vehicle_mut(2).parts.clear();
        while parts_needed < 400 {
            w.vehicle_mut(2)
                .parts
                .push(VehiclePart::new("engine_v8", [0, 0], 100));
            parts_needed += 1;
            if !w.vehicle_tow_struggles(id) {
                continue;
            }
            // Drop one engine so clean does not struggle, then check fouled struggles.
            w.vehicle_mut(2).parts.pop();
            assert!(!w.vehicle_tow_struggles(id));
            assert_eq!(w.tow_limited_speed(id, 1, 2).unwrap(), 2);
            set_fault(&mut w, id, "fault_engine_filter_fuel");
            assert!(w.vehicle_tow_struggles(id));
            assert_eq!(w.tow_limited_speed(id, 1, 2).unwrap(), 1);
            return;
        }
        panic!("never crossed tow struggle threshold");
    }
}
