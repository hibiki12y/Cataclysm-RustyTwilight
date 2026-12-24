//! Car alarm row in the list of vehicle devices (device number 61).

use anyhow::{bail, Context, Result};
use crt_core::vehicles::Vehicle;

use super::{Deed, Device, DeviceRow, Step};
use crate::{mission::Mission, view::Language};

pub(super) const SECURITY: Device = Device {
    number: 61,
    moving: false,
    mounts,
    row,
    act,
};

fn mounts(game: &Mission, v: &Vehicle) -> Vec<Option<usize>> {
    let Some(sec) = game.world.vehicle_security(v.id) else {
        return Vec::new();
    };
    if sec.ringing || sec.locked && sec.has_device {
        vec![None]
    } else {
        Vec::new()
    }
}

fn row(game: &Mission, v: &Vehicle, _: Option<usize>, lang: Language) -> DeviceRow {
    let tr = |ko: &'static str, en: &'static str| lang.text(ko, en);
    let sec = game
        .world
        .vehicle_security(v.id)
        .expect("listed security device");
    let (state, mut detail, enabled) = match (sec.locked, sec.ringing, sec.works) {
        (true, true, _) => (
            tr("울림", "ringing"),
            tr(
                "직결한 뒤에 해제할 수 있습니다",
                "Hotwire the vehicle before you disarm it",
            )
            .to_owned(),
            false,
        ),
        (true, false, true) => (
            tr("꺼짐", "off"),
            tr("주변의 적을 부릅니다", "Calls enemies nearby").to_owned(),
            true,
        ),
        (true, false, false) => (tr("고장", "dead"), String::new(), false),
        (false, true, _) => (
            tr("울림", "ringing"),
            tr(
                "실패하면 운전 장치가 상할 수 있습니다",
                "A failure can damage the controls",
            )
            .to_owned(),
            sec.disarm,
        ),
        (false, false, _) => (tr("꺼짐", "off"), String::new(), false),
    };
    if sec.controls_damaged {
        if !detail.is_empty() {
            detail.push_str("; ");
        }
        detail.push_str(tr("운전 장치 손상", "controls damaged"));
    }
    DeviceRow {
        name: tr("도난 경보", "Car alarm").to_owned(),
        state: state.to_owned(),
        detail,
        enabled,
    }
}

fn act(game: &mut Mission, vehicle: u32, _: Option<usize>, deed: &Deed) -> Result<Step> {
    if !matches!(deed, Deed::Act('.')) {
        bail!("unsupported security action");
    }
    let sec = game
        .world
        .vehicle_security(vehicle)
        .context("vehicle security disabled")?;
    if sec.locked {
        game.world.trigger_alarm(vehicle)?;
    } else {
        game.world.disarm_alarm(vehicle)?;
    }
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::checkout,
        controls::{
            panels::tests::{frames, game},
            Mode, Session, VehicleInput,
        },
        view::View,
    };
    use crt_core::{Calendar, Direction, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn locked_car(locked: bool, alarm: bool, battery_j: u64) -> (Session<'static>, u32) {
        let (data, _) = checkout();
        let map = json!({"rows": vec![".".repeat(40); 40], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let here = Point { x: 20, y: 20 };
        let build = || {
            let mut yard = World::new(spec.build(data).unwrap(), here).unwrap();
            yard.set_survivor(Survivor::new(data)).unwrap();
            yard.enable_wave(Wave::CURRENT).unwrap();
            yard.enable_environment(Calendar::default(), 9).unwrap();
            yard.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            yard
        };
        let mut yard = build();
        let id = yard
            .spawn_vehicle("car", Point { x: 20, y: 22 }, Direction::East, 50)
            .unwrap();
        let mut snap = serde_json::to_value(yard.snapshot().unwrap()).unwrap();
        let car = &mut snap["vehicles"]["vehicles"][id as usize - 1];
        car["battery_j"] = json!(battery_j);
        if locked || alarm {
            car["systems"]["ignition"] = json!({"locked": locked, "alarm": alarm});
        }
        let mut fresh = build();
        fresh
            .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
            .unwrap();
        let mut mission = game().initial.clone();
        mission.world = fresh;
        (Session::new(mission), id)
    }

    /// Locked cars show the Car alarm row (`off`/`dead`/`ringing`) and replace
    /// the Drive tab controls line in KO and EN at 56x21 and 80x24.
    #[test]
    fn alarm_states_and_locked_drive_tab_render_in_both_languages() {
        for (locked, alarm, battery, ko_state, en_state) in [
            (true, false, 10_000, "꺼짐", "off"),
            (true, false, 0, "고장", "dead"),
            (true, true, 10_000, "울림", "ringing"),
            (false, true, 10_000, "울림", "ringing"),
        ] {
            let (mut game, _) = locked_car(locked, alarm, battery);
            game.open_panel("vehicle-devices").unwrap();
            for frame in frames(&game) {
                assert!(
                    frame.contains("도난 경보") && frame.contains(ko_state)
                        || frame.contains("Car alarm") && frame.contains(en_state),
                    "{frame}"
                );
            }
        }
        let (mut game, _) = locked_car(true, false, 10_000);
        game.mode = Mode::Vehicle;
        game.vehicle.input = VehicleInput::Drive;
        for lang in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = (View {
                    language: lang,
                    color: false,
                })
                .frame(&game, cols, rows);
                assert!(
                    frame.contains("잠김") || frame.contains("Locked"),
                    "{lang:?} {cols}x{rows}: {frame}"
                );
                assert!(
                    frame.contains("점화선") || frame.contains("hotwire"),
                    "{lang:?} {cols}x{rows}: {frame}"
                );
            }
        }
    }
}
