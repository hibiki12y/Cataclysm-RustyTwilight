//! Remote `DOOR_MOTOR` door/curtain rows in the vehicle device list
//! (device number 71, BN `vehicle_use.cpp:181-254`).

use anyhow::{bail, Result};
use crt_core::vehicles::{MotorAction, MotorRefusal, Vehicle};

use super::{Deed, Device, DeviceRow, Step};
use crate::{mission::Mission, view::Language};

pub(super) const DOOR_MOTORS: Device = Device {
    number: 71,
    moving: true,
    mounts,
    row,
    act,
};

fn mounts(game: &Mission, v: &Vehicle) -> Vec<Option<usize>> {
    if !game.world.door_fittings_enabled()
        || !game
            .world
            .boarded_vehicle()
            .is_some_and(|b| b.id == v.id && game.world.at_controls())
    {
        return Vec::new();
    }
    let doors = game.world.vehicle_motor_doors(v.id);
    if doors.is_empty() {
        return Vec::new();
    }
    doors.into_iter().map(|d| Some(d.part)).collect()
}

fn row(game: &Mission, v: &Vehicle, part: Option<usize>, lang: Language) -> DeviceRow {
    let tr = |ko: &'static str, en: &'static str| lang.text(ko, en);
    let idx = part.expect("door motor row has part index");
    let info = game
        .world
        .vehicle_motor_doors(v.id)
        .into_iter()
        .find(|d| d.part == idx);
    let Some(info) = info else {
        return DeviceRow {
            name: tr("전동 문", "Power door").to_owned(),
            state: tr("없음", "none").to_owned(),
            detail: String::new(),
            enabled: false,
        };
    };
    let state = if info.open {
        tr("열림", "open")
    } else {
        tr("닫힘", "closed")
    };
    let powered =
        game.world.vehicle_door_motor_power_j(v.id) >= crt_core::vehicles::DOOR_MOTOR_COST_J;
    let detail = if info.blocked.is_some() {
        tr(
            "누가 서 있어 막혀 있습니다",
            "Blocked by someone standing there",
        )
        .to_owned()
    } else if !powered {
        tr("전력이 부족합니다", "Not enough power").to_owned()
    } else {
        String::new()
    };
    let kind = if info.curtain {
        tr("전동 커튼", "Power curtain")
    } else {
        tr("전동 문", "Power door")
    };
    DeviceRow {
        name: format!("{kind} ({})", info.name),
        state: state.to_owned(),
        detail,
        enabled: info.blocked.is_none() && powered,
    }
}

fn act(game: &mut Mission, vehicle: u32, part: Option<usize>, deed: &Deed) -> Result<Step> {
    if !matches!(deed, Deed::Act('.')) {
        bail!("unsupported door motor action");
    }
    let idx = part.expect("door motor row has part index");
    match game
        .world
        .control_vehicle_doors(vehicle, MotorAction::Toggle(idx))
    {
        Ok(_) => Ok(Step::Changed),
        Err(MotorRefusal::NoPower) => bail!("not enough power"),
        Err(MotorRefusal::Occupied(_)) => bail!("door is blocked"),
        Err(MotorRefusal::NotDriver) => bail!("move to the driver seat first"),
        Err(MotorRefusal::BrokenMotor) => bail!("door motor is broken"),
        Err(MotorRefusal::NoTarget | MotorRefusal::NotEnabled) => bail!("no motor door here"),
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        client::tests::checkout,
        controls::{panels::tests::game, Session},
        view::{panels, Language},
    };
    use crt_core::{
        vehicles::{VehicleAction::Board, DOOR_MOTOR_COST_J},
        Calendar,
        Direction::East,
        MapSpec, Point, Survivor, Wave, World,
    };
    use serde_json::json;

    fn cabled_door_van(battery_a: u64, battery_b: u64) -> Session<'static> {
        let (data, _) = checkout();
        let cars = data.vehicle_catalog().unwrap();
        let map = json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let here = Point { x: 10, y: 10 };
        let build = || {
            let mut w = World::new(spec.build(data).unwrap(), here).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_vehicles(cars, Calendar::default()).unwrap();
            w.enable_vehicle_assembly().unwrap();
            w.enable_vehicle_cables().unwrap();
            w
        };
        let w = build();
        let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let part = |name: &str, offset: [i16; 2]| json!({"part": name, "offset": offset, "hp": 1, "fuel": null, "charges": 0});
        snap["vehicles"]["vehicles"] = json!([
            {
                "id": 1,
                "prototype": "none",
                "zone": w.active_zone(),
                "origin": [10, 10],
                "facing": East,
                "speed": 0,
                "engine_on": false,
                "lights_on": false,
                "parts": [
                    part("frame_vertical", [0, 0]),
                    part("seat", [0, 0]),
                    part("controls", [0, 0]),
                    part("battery_car", [0, 0]),
                    part("frame_vertical", [1, 0]),
                    part("door", [1, 0]),
                    part("door_motor", [1, 0])
                ],
                "cargo": [],
                "battery_j": battery_a,
                "folded_item": null
            },
            {
                "id": 2,
                "prototype": "none",
                "zone": w.active_zone(),
                "origin": [10, 12],
                "facing": East,
                "speed": 0,
                "engine_on": false,
                "lights_on": false,
                "parts": [
                    part("frame_vertical", [0, 0]),
                    part("storage_battery", [0, 0])
                ],
                "cargo": [],
                "battery_j": battery_b,
                "folded_item": null
            }
        ]);
        let mut fresh = build();
        fresh
            .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
            .unwrap();
        let spool = fresh
            .give_starting_item(data.item_kind("jumper_cable").unwrap())
            .unwrap();
        let opt = fresh
            .vehicle_cable_options(1)
            .into_iter()
            .find(|c| c.other == 2 && c.item == spool)
            .unwrap();
        fresh.vehicle_cable_action(1, opt).unwrap();
        fresh.vehicle_action(1, Board).unwrap();
        let mut mission = game().initial.clone();
        mission.world = fresh;
        Session::new(mission)
    }

    /// What: the `vehicle-devices` row for a `DOOR_MOTOR` enables and toggles
    /// when power comes solely from a jumper-cabled partner, and shows the
    /// localized power shortage when total network power is below
    /// `DOOR_MOTOR_COST_J`. Why: #582 checked local `v.battery_j` in
    /// `doors.rs`. How: inspect the real `vehicle-devices` panel in KO and EN.
    #[test]
    fn door_motor_row_follows_shared_network_power() {
        let mut powered = cabled_door_van(0, DOOR_MOTOR_COST_J * 2);
        powered.open_panel("vehicle-devices").unwrap();
        for (lang, label) in [(Language::En, "Power door"), (Language::Ko, "전동 문")] {
            let panel = panels::current(&powered, lang).unwrap();
            let row = panel
                .rows
                .iter()
                .find(|r| r.cells.iter().any(|c| c.contains(label)))
                .unwrap();
            assert!(row.enabled, "{lang:?}: {row:?}");
            assert!(row.detail.is_empty(), "{lang:?}: {row:?}");
        }
        let panel = panels::current(&powered, Language::En).unwrap();
        let row = panel
            .rows
            .iter()
            .find(|r| r.cells.iter().any(|c| c.contains("Power door")))
            .unwrap();
        powered.pick("vehicle-devices", row.id, '.').unwrap();
        assert_eq!(
            powered.mission.world.vehicle(2).unwrap().battery_j,
            DOOR_MOTOR_COST_J
        );

        let mut empty = cabled_door_van(0, DOOR_MOTOR_COST_J - 1);
        empty.open_panel("vehicle-devices").unwrap();
        for (lang, label, reason) in [
            (Language::En, "Power door", "Not enough power"),
            (Language::Ko, "전동 문", "전력이 부족합니다"),
        ] {
            let panel = panels::current(&empty, lang).unwrap();
            let row = panel
                .rows
                .iter()
                .find(|r| r.cells.iter().any(|c| c.contains(label)))
                .unwrap();
            assert!(!row.enabled, "{lang:?}: {row:?}");
            assert!(row.detail.contains(reason), "{lang:?}: {row:?}");
        }
    }
}
