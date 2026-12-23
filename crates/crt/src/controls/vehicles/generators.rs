//! The reactor switch and the fuel of each reactor in the list of devices.
use super::*;
use crt_core::vehicles::Reactor;

fn reactor(game: &Mission, v: &Vehicle, part: Option<usize>) -> Option<Reactor> {
    let mut reactors = game.world.vehicle_reactors(v.id).into_iter();
    reactors.find(|r| Some(r.part) == part)
}

/// BN switches all reactors of a vehicle together.
pub(super) const SWITCH: Device = Device {
    number: 180,
    moving: true,
    mounts: |game, v| {
        let any = !game.world.vehicle_reactors(v.id).is_empty();
        any.then_some(None).into_iter().collect()
    },
    row: |game, v, _, lang| {
        let reactors = game.world.vehicle_reactors(v.id);
        DeviceRow {
            name: lang.text("원자로", "Reactor").into(),
            state: if reactors.iter().any(|r| r.on && !r.broken) {
                lang.text("켜짐", "on").into()
            } else {
                lang.text("꺼짐", "off").into()
            },
            detail: lang
                .text(
                    "배터리가 모자랄 때만 연료를 씁니다.",
                    "Burns fuel only while the battery is short.",
                )
                .into(),
            enabled: reactors.iter().any(|r| !r.broken),
        }
    },
    act: |game, id, _, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        game.world.toggle_reactors(id)?;
        Ok(Step::Changed)
    },
};

/// One row for each reactor, which loads carried fuel into it.
pub(super) const FUEL: Device = Device {
    number: 181,
    moving: false,
    mounts: |game, v| {
        let reactors = game.world.vehicle_reactors(v.id);
        reactors.iter().map(|r| Some(r.part)).collect()
    },
    row: |game, v, part, lang| {
        let found = reactor(game, v, part);
        let state = found.as_ref().map_or_else(String::new, |r| {
            if r.broken {
                lang.text("고장", "broken").into()
            } else {
                format!("{} {}/{}", r.fuel, r.charges, r.capacity)
            }
        });
        DeviceRow {
            name: lang.text("원자로 연료", "Reactor fuel").into(),
            state,
            detail: lang
                .text(
                    "가진 연료를 넣습니다. 플루토늄 전지 하나는 500이며 넘치는 양은 버려집니다.",
                    "Loads carried fuel. A plutonium cell gives 500; any excess is lost.",
                )
                .into(),
            enabled: found.is_some_and(|r| !r.broken && r.charges < r.capacity),
        }
    },
    act: |game, id, part, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        game.world
            .load_reactor(id, part.context("a reactor is a part")?)?;
        Ok(Step::Changed)
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{tests::Table, Command},
        controls::panels::tests::{frames, replayed},
        view::panels,
    };
    use serde_json::json;

    /// Stand beside an atomic car with an empty reactor, with one stack of
    /// plutonium cells in hand, on an open floor.
    fn parked() -> Session<'static> {
        let mut initial = crate::tests::traps::imported_hazards(None, 0, 8)
            .initial
            .clone();
        let data = &crate::client::tests::checkout().0;
        let world = &mut initial.world;
        let mut origin = world.player();
        origin.x += 4;
        origin.y += 2;
        world
            .give_starting_item(data.item_kind("plut_cell").unwrap())
            .unwrap();
        world
            .spawn_vehicle("bubble_car", origin, Direction::East, 0)
            .unwrap();
        Session::new(initial)
    }

    /// What: the list loads and switches the reactor, and the vehicle screen
    /// shows its watts. Why: both must work through commands alone, in both
    /// languages and at both sizes. How: choose the two rows, then compare the
    /// live game with a replayed one.
    #[test]
    fn a_reactor_is_loaded_switched_and_shown() {
        let mut game = parked();
        let mut table = Table::new(&game);
        table.done(
            Command::Panel {
                id: DEVICE_LIST.id.into(),
            },
            &mut game,
        );
        let row = |game: &Session, lang, name: &str| {
            let list = panels::current(game, lang).unwrap();
            let all: Vec<_> = list.rows.iter().map(|row| row.cells.clone()).collect();
            let row = list.rows.into_iter().find(|row| row.cells[1] == name);
            row.unwrap_or_else(|| panic!("{name} {all:?} {:?}", game.mission.world.wave()))
        };
        let choose = |row| Command::Choose {
            panel: DEVICE_LIST.id.into(),
            row,
            action: '.',
        };
        for (lang, name) in [
            (Language::Ko, "원자로 연료"),
            (Language::En, "Reactor fuel"),
        ] {
            let cells = row(&game, lang, name).cells.join(" ");
            assert!(cells.contains("plut_cell 0/10000"), "{cells}");
        }
        let fuel = row(&game, Language::En, "Reactor fuel").id;
        table.done(choose(fuel), &mut game);
        let cells = row(&game, Language::En, "Reactor fuel").cells.join(" ");
        assert!(cells.contains("plut_cell 2500/10000"), "{cells}");
        let switch = row(&game, Language::En, "Reactor").id;
        table.done(choose(switch), &mut game);
        let id = game.mission.world.vehicles().last().unwrap().id;
        assert!(game.mission.world.vehicle_reactors(id)[0].on);
        for frame in frames(&game) {
            assert!(!frame.contains('…'), "{frame}");
        }
        let saved = json!(game.mission.world.snapshot().unwrap());
        let copy = replayed(&game);
        assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
        game.key('\u{1b}').unwrap();
        game.key('$').unwrap();
        let index = VehicleMenu::nearby(&game.mission.world)
            .iter()
            .position(|v| v.id == id)
            .unwrap();
        for _ in 0..index {
            game.key(']').unwrap();
        }
        let screens = frames(&game);
        for (i, screen) in screens.iter().enumerate() {
            let text = if i < 2 {
                "원자로 100000W"
            } else {
                "Reactor 100000W"
            };
            assert!(screen.contains(text), "{screen}");
        }
    }

    /// Stand beside a car on a river that has one generator of each kind,
    /// with its reactor fuelled and on.
    fn afloat(seed: u64) -> Session<'static> {
        let data = &crate::client::tests::checkout().0;
        let part = |id: &str, item: &str, location: &str, epower: u32, flag: &str| {
            json!({"type":"vehicle_part","id":id,"item":item,"location":location,
                "durability":50,"epower":epower,"power":100,"fuel_type":"plut_cell",
                "flags":[flag]})
        };
        let rows = json!([
            part("t_frame", "frame", "structure", 0, "MOUNTABLE"),
            part("t_solar", "solar_panel", "on_roof", 500, "SOLAR_PANEL"),
            part("t_turbine", "wind_turbine", "on_roof", 67, "WIND_TURBINE"),
            part("t_wheel", "water_wheel", "center", 240, "WATER_WHEEL"),
            part("t_reactor", "minireactor", "engine_block", 100_000, "REACTOR"),
            {"type":"vehicle","id":"t_barge","name":"barge","parts":[
                {"x":0,"y":0,"parts":["t_frame","t_turbine","t_wheel","t_reactor"]},
                {"x":1,"y":0,"parts":["t_frame","t_solar"]}]},
        ]);
        let cars = crt_core::vehicles::VehicleCatalog::from_json(&rows.to_string()).unwrap();
        let mut initial = parked().initial.clone();
        let spec: crt_core::MapSpec = serde_json::from_value(
            json!({"rows":vec![".".repeat(32); 32],"fill_ter":"t_water_moving_sh"}),
        )
        .unwrap();
        let start = crt_core::Point { x: 9, y: 9 };
        let mut world = crt_core::World::new(spec.build(data).unwrap(), start).unwrap();
        let calendar = crt_core::Calendar::new(45, 12, 30).unwrap();
        world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        world
            .set_survivor(crt_core::Survivor::new(data))
            .unwrap();
        world
            .enable_training(initial.character().unwrap())
            .unwrap();
        world.enable_needs().unwrap();
        world.enable_environment(calendar, seed).unwrap();
        world.enable_vehicles(&cars, calendar).unwrap();
        let at = crt_core::Point { x: 10, y: 10 };
        world
            .spawn_vehicle("t_barge", at, Direction::East, 50)
            .unwrap();
        world.toggle_reactors(1).unwrap();
        initial.world = world;
        Session::new(initial)
    }

    /// What: the vehicle screen names each source with its own watts. Why: a
    /// swapped label would mislead, and no list shows solar, wind or water.
    /// How: a car with all four on a river, in both languages and sizes.
    #[test]
    fn the_vehicle_screen_shows_each_power_source() {
        let shown = |seed| {
            let game = afloat(seed);
            let now = game.mission.world.vehicle_power_sources(1).unwrap();
            (game, now)
        };
        let (mut game, now) = (0..100)
            .map(shown)
            .find(|(_, now)| now.wind > Some(0) && now.solar > Some(0))
            .unwrap();
        assert_eq!(now.water_wheel, Some(240));
        assert_eq!(now.reactor, Some(100_000));
        game.key('$').unwrap();
        let (solar, wind) = (now.solar.unwrap(), now.wind.unwrap());
        for (i, screen) in frames(&game).iter().enumerate() {
            let names = if i < 2 {
                ["태양", "풍력", "수차", "원자로"]
            } else {
                ["Solar", "Wind", "Water", "Reactor"]
            };
            for (name, watts) in names.into_iter().zip([solar, wind, 240, 100_000]) {
                assert!(screen.contains(&format!("{name} {watts}W")), "{screen}");
            }
        }
    }
}
