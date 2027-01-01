//! The horn, the stereo and the chimes in the list of devices. All belong to
//! the whole vehicle and work while it moves.
use super::*;
use crt_core::vehicles::{Ready, Speaker};

fn refusal(ready: Ready, lang: Language) -> Option<&'static str> {
    match ready {
        Ready::Yes => None,
        Ready::NoPower => Some(lang.text("전력 없음", "no power")),
        Ready::Unreachable => Some(lang.text("조종 장치가 멂", "controls too far")),
        Ready::Locked => Some(lang.text("잠김", "locked")),
    }
}

/// One entry for the whole vehicle, or none.
fn whole(there: bool) -> Vec<Option<usize>> {
    there.then_some(None).into_iter().collect()
}

fn pressed(deed: &Deed) -> Result<()> {
    ensure!(*deed == Deed::Act('.'), "no such action");
    Ok(())
}

pub(super) const HORN: Device = Device {
    number: 161,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_horn(v.id).is_some()),
    row: |game, v, _, lang| {
        let horn = game.world.vehicle_horn(v.id).expect("a mounted horn");
        DeviceRow {
            name: lang.text("경적", "Horn").into(),
            state: refusal(horn.ready, lang)
                .map_or_else(|| format!("{} dB", horn.volume), str::to_owned),
            detail: lang
                .text("주변의 적을 부릅니다.", "Calls enemies nearby.")
                .into(),
            enabled: horn.ready == Ready::Yes,
        }
    },
    act: |game, id, _, deed| {
        pressed(deed)?;
        game.world.honk_horn(id)?;
        Ok(Step::Changed)
    },
};

fn speaker_row(
    game: &Mission,
    v: &Vehicle,
    kind: Speaker,
    lang: Language,
    name: &str,
    detail: &str,
) -> DeviceRow {
    let state = game
        .world
        .vehicle_speaker(v.id, kind)
        .expect("a mounted loudspeaker");
    let shown = match refusal(state.ready, lang) {
        Some(reason) => reason.to_owned(),
        None if state.on => format!("{} {} W", lang.text("켜짐", "on"), state.watts),
        None => lang.text("꺼짐", "off").to_owned(),
    };
    DeviceRow {
        name: name.into(),
        state: shown,
        detail: detail.into(),
        enabled: state.ready == Ready::Yes,
    }
}

fn switch(game: &mut Mission, id: u32, kind: Speaker, deed: &Deed) -> Result<Step> {
    pressed(deed)?;
    game.world.switch_speaker(id, kind)?;
    Ok(Step::Changed)
}

pub(super) const STEREO: Device = Device {
    number: 162,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_speaker(v.id, Speaker::Stereo).is_some()),
    row: |game, v, _, lang| {
        speaker_row(
            game,
            v,
            Speaker::Stereo,
            lang,
            lang.text("오디오", "Stereo"),
            lang.text(
                "음악이 주변의 적을 부릅니다.",
                "The music calls enemies nearby.",
            ),
        )
    },
    act: |game, id, _, deed| switch(game, id, Speaker::Stereo, deed),
};

pub(super) const CHIMES: Device = Device {
    number: 163,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_speaker(v.id, Speaker::Chimes).is_some()),
    row: |game, v, _, lang| {
        speaker_row(
            game,
            v,
            Speaker::Chimes,
            lang,
            lang.text("확성기 음악", "Chimes"),
            lang.text(
                "멜로디가 주변의 적을 부릅니다.",
                "The melody calls enemies nearby.",
            ),
        )
    },
    act: |game, id, _, deed| switch(game, id, Speaker::Chimes, deed),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, encode},
            Command,
        },
        controls::panels::tests::{frames, game, reload, replayed},
        view::panels,
    };
    use crt_core::{Calendar, DamageType, MapSpec, Outcome, Point, Survivor, Wave, World};
    use serde_json::json;

    fn rows(game: &Session, lang: Language) -> Vec<(u64, Vec<String>, bool)> {
        let list = panels::current(game, lang).unwrap();
        let rows = list.rows.into_iter();
        rows.map(|row| (row.id, row.cells, row.enabled)).collect()
    }

    /// A campaign on an open yard with this model, where the survivor sits at
    /// its controls, or stands outside with only other parts in reach.
    fn beside(model: &str, fuel: u8, reached: bool) -> (Session<'static>, u32) {
        let (data, _) = checkout();
        let map = json!({"rows":vec![".".repeat(40); 40],"fill_ter":"t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let here = Point { x: 20, y: 20 };
        let mut yard = World::new(spec.build(data).unwrap(), here).unwrap();
        yard.set_survivor(Survivor::new(data)).unwrap();
        yard.enable_wave(Wave::CURRENT).unwrap();
        yard.enable_environment(Calendar::default(), 9).unwrap();
        yard.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        let mut initial = game().initial.clone();
        initial.world = yard;
        for dy in -8..=8i32 {
            for dx in -8..=8i32 {
                let mut next = initial.clone();
                let at = Point {
                    x: (20 + dx) as u16,
                    y: (20 + dy) as u16,
                };
                let Ok(id) = next.world.spawn_vehicle(model, at, Direction::East, fuel) else {
                    continue;
                };
                // The controls are inside, so board to reach them.
                if reached && next.world.vehicle_action(id, VehicleAction::Board).is_err() {
                    continue;
                }
                let near = next.world.vehicle(id).is_some_and(|v| {
                    v.parts
                        .iter()
                        .filter_map(|p| v.position(p.offset))
                        .any(|p| p.x.abs_diff(here.x) <= 1 && p.y.abs_diff(here.y) <= 1)
                });
                let ready = [Speaker::Stereo, Speaker::Chimes]
                    .into_iter()
                    .find_map(|kind| next.world.vehicle_speaker(id, kind))
                    .map(|s| s.ready);
                if (reached || near) && (ready != Some(Ready::Unreachable)) == reached {
                    return (Session::new(next), id);
                }
            }
        }
        panic!("no place for {model}");
    }

    /// The list on both sizes and in both languages, with nothing cut. The
    /// answer leaves out the headlights, which make no sound.
    fn shown(game: &mut Session<'static>) -> Vec<(String, bool)> {
        game.open_panel(DEVICE_LIST.id).unwrap();
        let screens = frames(game);
        for (lang, screens) in [Language::Ko, Language::En]
            .into_iter()
            .zip(screens.chunks(2))
        {
            for screen in screens {
                for text in rows(game, lang).iter().flat_map(|(_, cells, _)| cells) {
                    assert!(screen.contains(text.as_str()), "{text}\n{screen}");
                }
                assert!(!screen.contains('…'), "{screen}");
            }
        }
        rows(game, Language::En)
            .into_iter()
            .filter(|(_, cells, _)| cells[1] != "headlight")
            .map(|(_, cells, enabled)| (format!("{} {}", cells[1], cells[2]), enabled))
            .collect()
    }

    fn texts(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
        rows.iter().map(|&(t, on)| (t.to_owned(), on)).collect()
    }

    /// Each device and each reason why it cannot be used fits and is named,
    /// with a car for the stereo and an ice cream truck for the chimes.
    #[test]
    fn every_sound_device_is_listed_with_its_state() {
        let (mut car, _) = beside("car", 50, true);
        let expected = [
            ("Horn 110 dB", true),
            ("Stereo off", true),
            ("Cruise control +0", true),
            ("Adjust autodrive speed +0", true),
            ("Brake hold off", true),
            ("Inline-4 engine on", true),
        ];
        assert_eq!(shown(&mut car), texts(&expected));
        let (mut dead, _) = beside("car", 0, true);
        let expected = [
            ("Horn no power", false),
            ("Stereo no power", false),
            ("Cruise control +0", true),
            ("Adjust autodrive speed +0", true),
            ("Brake hold off", true),
            ("Inline-4 engine on", true),
        ];
        assert_eq!(shown(&mut dead), texts(&expected));
        let (mut far, _) = beside("car", 50, false);
        let rows = shown(&mut far);
        assert_eq!(rows[1], ("Stereo controls too far".to_owned(), false));
        let (mut truck, _) = beside("icecream_truck", 50, true);
        let expected = [
            ("Horn 110 dB", true),
            ("Chimes off", true),
            ("Cruise control +0", true),
            ("Adjust autodrive speed +0", true),
            ("Brake hold off", true),
            ("V6 engine on", true),
        ];
        assert_eq!(shown(&mut truck), texts(&expected));
    }

    /// A driver has driving actions on the map in place of the main list. The
    /// button and F1 entry of the devices must be there too, parked and
    /// moving, because the vehicle screen says to look there.
    #[test]
    fn the_driver_reaches_the_devices_from_the_map() {
        for moving in [false, true] {
            let (mut game, id) = beside("car", 50, true);
            if moving {
                let world = &mut game.mission.world;
                world.vehicle_action(id, VehicleAction::Start).unwrap();
                let drive = VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                };
                world.vehicle_action(id, drive).unwrap();
                assert!(world.vehicle(id).unwrap().speed > 0);
            }
            assert_eq!(game.mode, Mode::Move);
            let pick = Command::Panel {
                id: DEVICE_LIST.id.into(),
            };
            for lang in [Language::Ko, Language::En] {
                let choices = lang.choices(&game);
                assert!(choices.iter().any(|a| a.key == Some('w')));
                assert!(choices.iter().any(|a| a.pick == pick), "{choices:?}");
            }
        }
    }

    /// Honk and switch through the list: each press is recorded once, tells
    /// its new state and replays to the same world.
    #[test]
    fn the_devices_record_and_replay() {
        for (model, on) in [("car", "on 50 W"), ("icecream_truck", "on 50 W")] {
            let (mut game, _) = beside(model, 50, true);
            game.open_panel(DEVICE_LIST.id).unwrap();
            let ids: Vec<_> = rows(&game, Language::En).iter().map(|r| r.0).collect();
            game.pick(DEVICE_LIST.id, ids[0], '.').unwrap();
            game.pick(DEVICE_LIST.id, ids[1], '.').unwrap();
            assert_eq!(rows(&game, Language::En)[1].1[2], on);
            let copy = replayed(&game);
            let save = |game: &Session| {
                serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
            };
            assert_eq!(save(&copy), save(&game));
        }
    }

    /// A backfire of the last action is named on both sizes and in both
    /// languages, and not after the next quiet one.
    #[test]
    fn a_backfire_has_its_line() {
        let (mut game, id) = beside("car", 50, true);
        let world = &mut game.mission.world;
        world.vehicle_action(id, VehicleAction::Start).unwrap();
        let v = world.vehicle(id).unwrap();
        let engine = v.parts.iter().position(|p| p.part.starts_with("engine_"));
        let engine = engine.unwrap();
        let loss = v.parts[engine].hp - 1;
        world
            .damage_vehicle_part(id, engine, DamageType::True, loss)
            .unwrap();
        let words = ["역화! 엔진", "Backfire! A loud bang"];
        let named = |game: &Session| {
            let all = frames(game);
            let found = |f: &&String| words.iter().any(|w| f.contains(w));
            all.iter().filter(found).count()
        };
        // One second of the game, noted as the last action of the mission.
        let wait = |game: &mut Session<'static>| {
            let before = game.mission.world.vehicle_backfire(id);
            game.mission.world.advance_time(100).unwrap();
            game.mission.last = Some((Outcome::Waited, 100));
            game.mission.world.vehicle_backfire(id) != before
        };
        assert!((0..600).any(|_| wait(&mut game)));
        assert_eq!(named(&game), 4);
        assert!((0..600).any(|_| !wait(&mut game)));
        assert_eq!(named(&game), 0);
    }

    /// The horn of the scooter of the shelter: a save with the list open
    /// loads the same rows, and the press stays in the history.
    #[test]
    fn the_horn_survives_a_save_with_the_list_open() {
        let mut initial = game().initial.clone();
        let here = initial.world.player();
        let placed = [-3i32, 3, -2, 2, -1, 1].into_iter().any(|dy| {
            let y = (i32::from(here.y) + dy.signum()) as u16;
            let at = Point { x: here.x, y };
            let world = &mut initial.world;
            world
                .spawn_vehicle("scooter_electric", at, Direction::East, 50)
                .is_ok()
        });
        assert!(placed);
        let mut game = Session::new(initial);
        game.open_panel(DEVICE_LIST.id).unwrap();
        let row = rows(&game, Language::En)[0].0;
        game.pick(DEVICE_LIST.id, row, '.').unwrap();
        let mut loaded = reload(&game);
        assert_eq!(rows(&loaded, Language::En), rows(&game, Language::En));
        for game in [&mut game, &mut loaded] {
            game.pick(DEVICE_LIST.id, row, '.').unwrap();
        }
        assert!(encode(&loaded) == encode(&game));
        assert_eq!(frames(&loaded), frames(&game));
    }
}
