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
    let detail = if info.blocked.is_some() {
        tr(
            "누가 서 있어 막혀 있습니다",
            "Blocked by someone standing there",
        )
        .to_owned()
    } else if v.battery_j < crt_core::vehicles::DOOR_MOTOR_COST_J {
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
        enabled: info.blocked.is_none() && v.battery_j >= crt_core::vehicles::DOOR_MOTOR_COST_J,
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
