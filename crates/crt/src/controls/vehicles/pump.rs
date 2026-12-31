//! Direct vehicle-to-vehicle and vehicle-to-grid fluid pumping (`VEH_FLUID_PUMP`)
//! exposed through the shared vehicle device list (`DEVICE_LIST`).
use super::*;
use crt_core::vehicles::{FluidPumpDest, FluidPumpOption};

fn option_at(game: &Mission, vehicle: u32, part: Option<usize>) -> Option<FluidPumpOption> {
    let idx = part?;
    game.world
        .vehicle_pump_options(vehicle)
        .into_iter()
        .nth(idx)
}

fn destination_label(dest: &FluidPumpDest) -> String {
    match dest {
        FluidPumpDest::Vehicle { vehicle, part } => format!("#{vehicle}-{}", part + 1),
        FluidPumpDest::GridTank { at } => format!("({},{})", at.x, at.y),
    }
}

/// One row per live pumping transfer from this vehicle's tanks via hose.
pub(super) const PUMP: Device = Device {
    number: 182,
    moving: false,
    mounts: |game, v| {
        let count = game.world.vehicle_pump_options(v.id).len();
        (0..count).map(Some).collect()
    },
    row: |game, v, part, lang| {
        let Some(opt) = option_at(game, v.id, part) else {
            return DeviceRow {
                name: lang.text("유체 펌프", "Fluid pump").into(),
                state: String::new(),
                detail: String::new(),
                enabled: false,
            };
        };
        let liquid = lang.item_name_by_id(game.world.map().catalog(), &opt.liquid);
        let dest = destination_label(&opt.dest);
        let src = opt.part + 1;
        DeviceRow {
            name: lang.text("유체 펌프", "Fluid pump").into(),
            state: format!("#{src} {liquid} ×{} → {dest}", opt.available),
            detail: lang
                .text(
                    "호스로 인접한 차량 탱크나 배관 탱크에 액체를 옮깁니다.",
                    "Pumps liquid via hose to a nearby vehicle or plumbed tank.",
                )
                .into(),
            enabled: true,
        }
    },
    act: |game, id, part, deed| match deed {
        Deed::Act('.') => {
            ensure!(
                option_at(game, id, part).is_some(),
                "pump option is no longer available"
            );
            Ok(Step::Text {
                field: "pump-amount",
                label: ("옮길 양 (비우면 전부)", "Amount to pump (empty for all)"),
                text: String::new(),
                limit: 5,
            })
        }
        Deed::Text { field, text } if field == "pump-amount" => {
            let opt = option_at(game, id, part).context("pump option is no longer available")?;
            let trimmed = text.trim();
            let amount = if trimmed.is_empty() {
                opt.available
            } else {
                let n: u16 = trimmed.parse().context("enter a positive number")?;
                ensure!(n > 0, "enter a positive number");
                n.min(opt.available)
            };
            game.world.vehicle_pump_action(id, opt, amount)?;
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, checkout, Table},
            Command,
        },
        controls::panels::tests::replayed,
        view::panels,
    };
    use crt_core::{Calendar, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    fn setup_yard(wave: Wave, with_grid_water: bool) -> (Session<'static>, u32, u32) {
        let (data, _) = checkout();
        let mut rows = vec!["..............................".to_owned(); 24];
        rows[11].replace_range(12..13, "T");
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_pavement",
            "furniture": { "T": "f_standing_tank_plumbed" },
        }))
        .unwrap();
        let map = spec.build(data).unwrap();
        let mut w = World::new(map, Point { x: 12, y: 12 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.enable_tank_liquids().unwrap();
        let hose = data.item_kind("hose").unwrap();
        w.give_starting_item(hose).unwrap();
        let (src, dst) = if with_grid_water {
            (0, 0)
        } else {
            let src = w
                .spawn_vehicle("scooter", Point { x: 11, y: 12 }, Direction::North, 100)
                .unwrap();
            let dst = w
                .spawn_vehicle("scooter", Point { x: 13, y: 12 }, Direction::North, 0)
                .unwrap();
            (src, dst)
        };
        if with_grid_water {
            let omt = w.fluid_omt_of(Point { x: 12, y: 11 });
            w.fluid_assign_tank_liquid(Point { x: 12, y: 11 }, "water_clean")
                .unwrap();
            w.fluid_add_liquid_charges(omt, "water_clean", 40).unwrap();
            let rv = w
                .spawn_vehicle("rv", Point { x: 12, y: 14 }, Direction::East, 0)
                .unwrap();
            let pick = w
                .nearby_offers()
                .into_iter()
                .find(|o| {
                    o.job.id == "tank_fill" && o.order.pick.starts_with(&format!("veh/{rv}/"))
                })
                .map(|o| o.order.pick)
                .expect("tank_fill offer");
            w.start_work(
                "tank_fill",
                crt_core::work::Order {
                    worker: crt_core::work::Worker::Survivor,
                    target: crt_core::work::Target::Square(Point { x: 12, y: 11 }),
                    pick,
                    tool: None,
                    answer: crt_core::work::Answer::None,
                },
                u32::MAX,
            )
            .unwrap();
            let mut mission = crate::controls::panels::tests::game().initial.clone();
            mission.world = w;
            return (Session::new(mission), rv, dst);
        }
        let mut mission = crate::controls::panels::tests::game().initial.clone();
        mission.world = w;
        (Session::new(mission), src, dst)
    }

    fn pump_rows(game: &Session, lang: Language) -> Vec<PanelRow> {
        panels::current(game, lang)
            .map(|l| l.rows)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| (r.id >> 24) & 0xff == u64::from(PUMP.number))
            .collect()
    }

    /// What: Wave 19 `VEH_FLUID_PUMP` transfers liquid between two scooters
    /// through `DEVICE_LIST` and replays identically. Why: `vehicle_pump_options`
    /// existed only in core without any UI entry point. How: open
    /// `vehicle-devices`, pick the `PUMP` row for the destination scooter,
    /// submit `"5"`, verify tank charges shift and replay matches.
    #[test]
    fn pump_device_transfers_between_vehicles_and_replays() {
        let (mut game, src, dst) = setup_yard(Wave::CURRENT, false);
        let src_part = game
            .mission
            .world
            .vehicle(src)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.fuel.is_some() && p.charges > 0)
            .unwrap();
        let before = game.mission.world.vehicle(src).unwrap().parts[src_part].charges;
        let mut table = Table::new(&game);
        table.done(
            Command::Panel {
                id: DEVICE_LIST.id.into(),
            },
            &mut game,
        );
        let ko_rows = pump_rows(&game, Language::Ko);
        let en_rows = pump_rows(&game, Language::En);
        assert!(!ko_rows.is_empty(), "expected pump rows in DEVICE_LIST");
        assert!(ko_rows[0].cells[1].contains("유체 펌프"));
        assert!(en_rows[0].cells[1].contains("Fluid pump"));
        let row_id = en_rows[0].id;
        assert!(en_rows[0].cells[2].contains(&format!("#{dst}-")));

        table.done(
            Command::Choose {
                panel: DEVICE_LIST.id.into(),
                row: row_id,
                action: '.',
            },
            &mut game,
        );
        table.done(Command::Text { text: "5".into() }, &mut game);
        game.key('\n').unwrap();
        let after = game.mission.world.vehicle(src).unwrap().parts[src_part].charges;
        assert_eq!(after, before - 5);
        game.key('\u{1b}').unwrap();
        assert_same(&game, &replayed(&game), "veh-fluid-pump");
    }

    /// What: Pumping via `DEVICE_LIST` also targets plumbed fluid-grid tanks,
    /// while invalid input leaves charges and clock untouched and Wave 18 hides
    /// all pump rows. Why: covers both pump destinations, input validation, and
    /// wave gating. How: fill an RV tank from `(12,11)`, reject `"0"`, then pump
    /// empty (`""`) for all remaining water back to `(12,11)`, and assert Wave 18
    /// exposes zero pump rows.
    #[test]
    fn pump_device_targets_grid_tank_validates_input_and_gates_wave() {
        let (mut game, rv, _) = setup_yard(Wave::CURRENT, true);
        game.open_panel(DEVICE_LIST.id).unwrap();
        let grid_row = pump_rows(&game, Language::En)
            .into_iter()
            .find(|r| r.cells[2].contains("(12,11)"))
            .expect("grid tank pump row");
        let before_moves = game.mission.world.elapsed_moves();
        game.begin(DEVICE_LIST.id, grid_row.id, Deed::Act('.'))
            .unwrap();
        assert!(game
            .begin(
                DEVICE_LIST.id,
                grid_row.id,
                Deed::Text {
                    field: "pump-amount".into(),
                    text: "0".into(),
                },
            )
            .is_err());
        assert_eq!(game.mission.world.elapsed_moves(), before_moves);
        let omt = game.mission.world.fluid_omt_of(Point { x: 12, y: 11 });
        let stored_before = game.mission.world.fluid_storage_stats_at(omt).stored_ml;
        let rv_before = game
            .mission
            .world
            .vehicle_pump_options(rv)
            .into_iter()
            .find(|o| matches!(o.dest, FluidPumpDest::GridTank { at } if at == Point { x: 12, y: 11 }))
            .unwrap()
            .available;
        game.begin(
            DEVICE_LIST.id,
            grid_row.id,
            Deed::Text {
                field: "pump-amount".into(),
                text: String::new(),
            },
        )
        .unwrap();
        assert!(game.mission.world.elapsed_moves() > before_moves);
        let rv_after = game
            .mission
            .world
            .vehicle_pump_options(rv)
            .into_iter()
            .find(|o| matches!(o.dest, FluidPumpDest::GridTank { at } if at == Point { x: 12, y: 11 }));
        assert!(rv_after.is_none());
        let stats = game.mission.world.fluid_storage_stats_at(omt);
        assert!(rv_before > 0 && stats.stored_ml > stored_before);

        let (mut old, _, _) = setup_yard(Wave::of_release("0.225.0").unwrap(), false);
        let _ = old.open_panel(DEVICE_LIST.id);
        assert!(pump_rows(&old, Language::En).is_empty());
    }
}
