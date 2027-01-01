//! Individual engine on/off switches (`#247`, BN `control_engines`) exposed
//! through the shared vehicle device list (`DEVICE_LIST`).
use super::*;
use crt_core::vehicles::VehicleEngine;

fn engine_at(game: &Mission, vehicle: u32, part: Option<usize>) -> Option<VehicleEngine> {
    let idx = part?;
    game.world.vehicle_engines(vehicle).into_iter().nth(idx)
}

/// One row per mounted engine across all decks of the vehicle.
pub(super) const ENGINES: Device = Device {
    number: 195,
    moving: true,
    mounts: |game, v| {
        if !game.world.engine_toggle_enabled() {
            return Vec::new();
        }
        let accessible = game
            .world
            .boarded_vehicle()
            .map_or(true, |b| b.base() == v.base())
            && !game.world.passenger_only()
            || game.world.vehicle_remote_controlled(v.id);
        if !accessible {
            return Vec::new();
        }
        let count = game.world.vehicle_engines(v.id).len();
        (0..count).map(Some).collect()
    },
    row: |game, v, part, lang| {
        let Some(eng) = engine_at(game, v.id, part) else {
            return DeviceRow {
                name: lang.text("엔진", "Engine").into(),
                state: String::new(),
                detail: String::new(),
                enabled: false,
            };
        };
        let name = lang.vehicle_part_name(&game.world, &eng.part_id);
        let state = if !eng.working {
            lang.text("고장", "broken")
        } else if eng.enabled {
            lang.text("켬", "on")
        } else {
            lang.text("끔", "off")
        };
        let detail = if eng.power_w > 0 {
            format!("{:.1} kW", f64::from(eng.power_w) / 1000.0)
        } else {
            String::new()
        };
        DeviceRow {
            name: name.to_owned(),
            state: state.into(),
            detail,
            enabled: eng.working,
        }
    },
    act: |game, id, part, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        let eng = engine_at(game, id, part).context("engine is no longer mounted")?;
        game.world
            .toggle_vehicle_engine(id, eng.deck_id, eng.part)?;
        Ok(Step::Changed)
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, Table},
            Command,
        },
        mission::Start,
    };
    use crt_core::{MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    /// Why: `[y] Control individual engines` in `^` (`#247`) must open
    /// `DEVICE_LIST` focused on the `ENGINES` row and toggle the engine off/on.
    /// Setup: `4x4_car` on a flat scenario pavement lot with the survivor at its controls.
    #[test]
    fn controls_menu_y_opens_device_list_and_toggles_engine() {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(40); 40],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 7 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world
            .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
            .unwrap();
        let id = world
            .spawn_vehicle("4x4_car", Point { x: 10, y: 10 }, Direction::East, 100)
            .unwrap();
        let seat = {
            let v = world.vehicle(id).unwrap();
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| {
                    world.vehicle_at(p).is_some() && controls_menu::controls_at(&world, v, p)
                })
                .expect("4x4_car must have working controls")
        };
        initial.world = world;
        initial.campaign.as_mut().unwrap().scenario_world = true;
        let mut session = Session::new(initial);
        for _ in 0..10 {
            let here = session.mission.world.player();
            if here == seat {
                break;
            }
            let key = if seat.y > here.y {
                's'
            } else if seat.y < here.y {
                'w'
            } else if seat.x > here.x {
                'd'
            } else {
                'a'
            };
            session.key(key).unwrap();
        }
        assert_eq!(session.mission.world.player(), seat);
        session.open_panel(CONTROLS.id).unwrap();
        let list = controls_menu::controls_list(&session, &session.panel, Language::En);
        assert!(list.rows.iter().any(|r| {
            r.detail.contains("engine") || r.cells.iter().any(|c| c.contains("individual engines"))
        }));
        let mut table = Table::new(&session);
        table.done(
            Command::Choose {
                panel: CONTROLS.id.into(),
                row: u64::from('y'),
                action: '.',
            },
            &mut session,
        );
        assert_eq!(session.panel.id, DEVICE_LIST.id);
        let row = session.panel.row.expect("focused engine row");
        table.done(
            Command::Choose {
                panel: DEVICE_LIST.id.into(),
                row,
                action: '.',
            },
            &mut session,
        );
        assert!(!session.mission.world.vehicle_engines(id)[0].enabled);
    }
}
