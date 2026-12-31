//! Grabbing a vehicle by hand (rows of the list in `handling`) and the
//! messages of moving one. Walking does the pushing and pulling, in the rules.

use anyhow::{ensure, Result};
use crt_core::{
    vehicles::{Obstacle, ShoveRefusal, Vehicle},
    Direction, Point, World,
};

use super::handling::Row;
use crate::{
    controls::Session,
    messages::Message,
    mission::Mission,
    view::{marks::Tone, names::said_languages, Language},
};

fn square(v: &Vehicle, part: usize) -> Option<Point> {
    v.position(v.parts.get(part)?.offset)
}

fn side(game: &Mission, at: Point, lang: Language) -> &'static str {
    let here = game.world.player();
    let found = Direction::ALL
        .into_iter()
        .find(|&d| here.neighbor(d) == Some(at));
    found.map_or("", |dir| side_name(dir, lang))
}

pub(super) fn side_name(dir: Direction, lang: Language) -> &'static str {
    let (ko, en) = match dir {
        Direction::North => ("북", "N"),
        Direction::NorthEast => ("북동", "NE"),
        Direction::East => ("동", "E"),
        Direction::SouthEast => ("남동", "SE"),
        Direction::South => ("남", "S"),
        Direction::SouthWest => ("남서", "SW"),
        Direction::West => ("서", "W"),
        Direction::NorthWest => ("북서", "NW"),
    };
    lang.text(ko, en)
}

/// One row for each adjacent square, with the held part in its square. The
/// survivor can always let go, even where nothing can be taken hold of.
pub(super) fn rows(game: &Mission, v: &Vehicle, lang: Language) -> Vec<Row> {
    let tr = |ko: &'static str, en: &'static str| lang.text(ko, en);
    let grab = game.world.vehicle_grab().filter(|g| g.vehicle == v.id);
    let mut parts = game.world.grab_handles(v.id);
    if let Some(grab) = grab {
        if !parts.iter().any(|&p| square(v, p) == square(v, grab.part)) {
            parts.push(grab.part);
        }
    }
    parts
        .into_iter()
        .map(|part| {
            let held = grab.filter(|g| square(v, g.part) == square(v, part));
            let part = held.map_or(part, |g| g.part);
            let side = square(v, part).map_or("", |at| side(game, at, lang));
            Row {
                part: Some(part),
                name: format!("{} ({side})", tr("손으로 잡기", "Grab")),
                state: if held.is_some() {
                    tr("잡음", "held")
                } else {
                    tr("놓음", "free")
                },
                detail: if held.is_some() {
                    tr("걸으면 밀거나 끕니다", "Walk to push or pull")
                } else {
                    ""
                },
            }
        })
        .collect()
}

/// Take hold of a part, or let go of the held one.
pub(super) fn toggle(game: &mut Mission, vehicle: u32, part: usize) -> Result<()> {
    let held = game
        .world
        .vehicle_grab()
        .is_some_and(|g| g.vehicle == vehicle && g.part == part);
    if held {
        game.world.release_vehicle_grab();
    } else {
        ensure!(
            game.world.grab_handles(vehicle).contains(&part),
            "that part cannot be grabbed"
        );
        game.world.grab_vehicle(vehicle, part)?;
    }
    Ok(())
}

fn text(why: ShoveRefusal) -> (&'static str, &'static str) {
    match why {
        ShoveRefusal::TooHeavy { .. } => (
            "힘이 모자라 차량을 움직일 수 없습니다.",
            "You lack the strength to move it.",
        ),
        ShoveRefusal::Harnessed => (
            "짐승을 매어 둔 차량은 손으로 못 움직입니다.",
            "An animal is harnessed to it.",
        ),
        ShoveRefusal::MechTooWeak => (
            "메카로도 밀 수 없이 무겁습니다.",
            "It is too heavy for the mech.",
        ),
        _ => (
            "차량이 무언가에 걸려 움직이지 않습니다.",
            "The vehicle is blocked.",
        ),
    }
}

/// Why the step that the survivor tried did not drag the held vehicle.
pub(crate) fn warning(world: &World<'_>) -> Option<Message> {
    let failed = world.failed_drag()?;
    let held = world.vehicle(world.vehicle_grab()?.vehicle)?;
    let [ko, en] = LANGUAGES.map(|l| l.vehicle_name(world, held));
    if let ShoveRefusal::TooHeavy { .. } = failed.why {
        return Some(Message::new(
            Tone::Danger,
            &format!("{ko}(을)를 움직이기엔 힘이 부족합니다."),
            &format!("You lack the strength to move the {en}"),
        ));
    }
    let hit = failed.seen.as_ref().and_then(|seen| name(world, seen));
    if let Some([ko_hit, en_hit]) = hit {
        return Some(Message::new(
            Tone::Plain,
            &format!("{ko}(이)가 {ko_hit}에 부딪힙니다."),
            &format!("The {en} collides with {en_hit}."),
        ));
    }
    let (ko, en) = text(failed.why);
    Some(Message::new(Tone::Warn, ko, en))
}

const LANGUAGES: [Language; 2] = [Language::Ko, Language::En];

/// The name of an obstacle in Korean and English.
fn name(world: &World<'_>, obstacle: &Obstacle<'_>) -> Option<[String; 2]> {
    let the = |[ko, en]: [&str; 2]| Some([ko.to_owned(), format!("the {en}")]);
    match obstacle {
        Obstacle::Vehicle(id) => {
            let v = world.vehicle(*id)?;
            let names = LANGUAGES.map(|l| l.vehicle_name(world, v));
            the([&*names[0], &*names[1]])
        }
        Obstacle::Resident(id) => {
            let npc = world.npc(*id)?;
            Some(LANGUAGES.map(|l| l.scenario_resident_name(world, npc).to_owned()))
        }
        Obstacle::Monster(monster) => {
            the(said_languages().map(|l| l.creature_name(world, monster)))
        }
        Obstacle::Tile(def) => the([Language::scenario_korean_tile_name(def), &def.name]),
    }
}

impl Session<'_> {
    /// A step of a mech into a vehicle shoves it. Only the mech spends moves,
    /// so no turn passes.
    pub(crate) fn mech_push(&mut self, key: char, direction: Direction) {
        self.cancel();
        if self.mission.phase.finished() {
            return;
        }
        self.report = None;
        self.announced = None;
        match self.mission.world.mech_shove_vehicle(direction) {
            Ok(()) => {
                self.commands.truncate(self.committed);
                self.commands.push(key);
                self.commit_setting();
            }
            Err(why) => {
                let (ko, en) = text(why);
                self.tell(Message::new(Tone::Warn, ko, en));
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use crt_core::{
        BnSave,
        Direction::{East, South},
        Point,
    };
    use serde_json::{json, Value};

    use super::*;
    use crate::{
        checkpoint,
        client::tests::checkout,
        compat,
        controls::{panels::tests::frames, Mode},
        mission::Start,
    };

    /// A BN save on a dirt yard, built through the normal import. `monster`
    /// is a creature east of the survivor.
    fn yard(monster: Option<Value>) -> Mission<'static> {
        ground(monster, json!([["t_dirt", 144]]))
    }

    /// The same yard with its 144 squares, row by row.
    fn ground(monster: Option<Value>, terrain: Value) -> Mission<'static> {
        imported(json!({ "terrain": terrain }), |save| {
            if let Some(monster) = monster {
                save["active_monsters"] = json!([monster]);
            }
        })
    }

    /// A BN save with `map` as its one submap, after the changes of `edit`.
    /// The survivor stands on square 65 of 144.
    pub(in crate::controls::vehicles) fn imported(
        mut map: Value,
        edit: impl FnOnce(&mut Value),
    ) -> Mission<'static> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let (data, maps) = checkout();
        let root = std::env::temp_dir().join(format!(
            "crt-grab-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
        let mut save = json!({"turn":43200,"player":{"id":7,"name":"Scout",
            "abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000,"worn":[{"typeid":"backpack"}],
            "inv":[{"typeid":"huge_atomic_battery_cell","charges":500}]}});
        edit(&mut save);
        map["version"] = json!(30);
        map["coordinates"] = json!([-1, -1, 0]);
        let map = json!([map]);
        let path = root.join("test.sav");
        fs::write(&path, format!("# version 30\n{save}")).unwrap();
        fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
        let save = BnSave::load_world(&path, data).unwrap();
        fs::remove_dir_all(root).unwrap();
        let mut game = Start {
            campaign: true,
            seed: Some(8),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let setup = compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        compat::activate(&mut game, data, setup, &[]).unwrap();
        game
    }

    pub(in crate::controls::vehicles) fn resumed(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        let bytes = checkpoint::encode(data, game).unwrap();
        let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(checkpoint::encode(data, &next).unwrap(), bytes);
        next
    }

    fn at(game: &Session, id: u32) -> Point {
        game.mission.world.vehicle(id).unwrap().origin
    }

    /// The player takes hold of a bicycle from the device list, pushes and
    /// pulls it with the walk keys, saves, lets go and walks away alone. The
    /// list fits both screens in both languages.
    #[test]
    fn walking_with_a_grabbed_bicycle_drags_it() {
        let mut mission = yard(None);
        let here = mission.world.player();
        let id = mission
            .world
            .spawn_vehicle(
                "bicycle",
                Point {
                    x: here.x + 2,
                    y: here.y,
                },
                East,
                0,
            )
            .unwrap();
        let mut game = Session::new(mission);
        game.open_panel("vehicle-handling").unwrap();
        for frame in frames(&game) {
            assert!(
                frame.contains("손으로 잡기") || frame.contains("Grab"),
                "{frame}"
            );
        }
        game.key('.').unwrap();
        assert!(game.mission.world.vehicle_grab().is_some());
        let mut game = resumed(&game);
        assert!(game.mission.world.vehicle_grab().is_some());

        let (bike, moves) = (at(&game, id), game.mission.world.elapsed_moves());
        game.key('d').unwrap();
        assert_eq!(game.mission.world.player().x, here.x + 1);
        assert_eq!(at(&game, id).x, bike.x + 1);
        assert!(game.mission.world.elapsed_moves() > moves);
        game.key('a').unwrap();
        assert_eq!(game.mission.world.player().x, here.x);
        // A pull turns the bike, so its front lies ahead of the held wheel.
        assert_eq!(at(&game, id).x, here.x);
        let left = at(&game, id);

        let mut game = resumed(&game);
        assert!(game.release_grab().unwrap());
        assert!(game.mission.world.vehicle_grab().is_none());
        assert_eq!(game.mode, Mode::Move);
        game.key('a').unwrap();
        assert_eq!(at(&game, id), left);
        assert!(resumed(&game).mission.world.vehicle_grab().is_none());
    }

    /// A cart pushed into a wall stays, but the try takes time. The commit of
    /// that time erased the reason, so nothing told why. BN names both things.
    /// Push a held cart into a wall, then read the log in both languages, also
    /// after a reload.
    #[test]
    fn a_cart_pushed_into_a_wall_names_the_wall() {
        // The survivor stands on square 65, two squares west of the wall.
        let terrain = json!([["t_dirt", 67], "t_wall", ["t_dirt", 76]]);
        let mut mission = ground(None, terrain);
        let here = mission.world.player();
        let next = here.neighbor(East).unwrap();
        let id = mission
            .world
            .spawn_vehicle("shopping_cart", next, East, 0)
            .unwrap();
        let mut game = Session::new(mission);
        game.open_panel("vehicle-handling").unwrap();
        game.key('.').unwrap();
        assert!(game.mission.world.vehicle_grab().is_some());

        let (cart, moves) = (at(&game, id), game.mission.world.elapsed_moves());
        game.key('d').unwrap();
        assert_eq!((at(&game, id), game.mission.world.player()), (cart, here));
        assert!(game.mission.world.elapsed_moves() > moves);
        for game in [&game, &resumed(&game)] {
            let (_, told) = game.visible_messages().next().unwrap();
            assert_eq!(
                told.message.text(Language::En),
                "The Shopping Cart collides with the plastered wooden wall."
            );
            let ko = told.message.text(Language::Ko);
            assert!(ko.starts_with("쇼핑 카트(이)가 "), "{ko}");
            assert!(ko.ends_with("에 부딪힙니다."), "{ko}");
        }
    }

    /// A step of a powered mech into a car shoves the car and leaves the
    /// pilot, without time for the survivor. A replay does the same.
    #[test]
    fn a_mech_shoves_a_car_with_a_walk_key() {
        let mech = json!({"typeid":"mon_mech_lifter","hp":30,"friendly":-1,
            "pos_abs":[-6,-7,0],
            "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp",
                "intensity":1,"duration":1}}}});
        let mut mission = yard(Some(mech));
        // The yard is one submap with room for a golf cart to the south.
        let id = mission
            .world
            .spawn_vehicle("golf_cart", Point { x: 65, y: 66 }, East, 0)
            .unwrap();
        let mut game = Session::new(mission);
        // Insert the battery and take the controls through the pet keys.
        game.replay("_6-._6m").unwrap();
        assert!(game.mission.world.piloting_mech());
        assert!(game.mission.world.mech_would_push(South));
        let (car, rider) = (at(&game, id), game.mission.world.player());
        let moves = game.mission.world.elapsed_moves();
        game.key('s').unwrap();
        assert_eq!(at(&game, id).y, car.y + 1);
        assert_eq!(game.mission.world.player(), rider);
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert_eq!(at(&resumed(&game), id).y, car.y + 1);
    }

    /// What: pressing `G` in an imported BN world opens the grab list for both
    /// movable furniture and vehicles, pushes/pulls them, and releases them on
    /// a second `G`, while omitting fixed furniture.
    /// Why: `controls.rs` only bound `G` when `scenario_world()` was true, so
    /// imported BN saves (`imported_world() == true`, `scenario_world() ==
    /// false`) ignored or misrouted `G`.
    /// How: import a BN dirt yard with a dresser to the east, a fixed bed to
    /// the west, and a bicycle two squares south; drive both grabs through `G`,
    /// save/reload with `resumed`, and replay the recorded command history.
    #[test]
    fn the_grab_key_works_for_furniture_and_vehicles_in_imported_bn_worlds() {
        let start = || {
            let map = json!({
                "terrain": [["t_dirt", 144]],
                "furniture": [[6, 5, "f_dresser"], [4, 5, "f_bed"]],
            });
            let mut mission = imported(map, |_| {});
            let here = mission.world.player();
            let bike = mission
                .world
                .spawn_vehicle(
                    "bicycle",
                    Point {
                        x: here.x,
                        y: here.y + 1,
                    },
                    East,
                    0,
                )
                .unwrap();
            (mission, bike)
        };
        let (mission, bike) = start();
        let here = mission.world.player();
        let mut game = Session::new(mission);
        assert!(!game.mission.scenario_world());
        assert!(game.mission.imported_world());

        // Open grab list via `G`, check both bicycle and dresser appear and bed does not.
        game.key('G').unwrap();
        assert_eq!(game.panel().unwrap().id, "vehicle-handling");
        for frame in frames(&game) {
            assert!(
                frame.contains("dresser") || frame.contains("서랍장"),
                "{frame}"
            );
            assert!(
                frame.contains("손으로 잡기") || frame.contains("Grab"),
                "{frame}"
            );
            assert!(!frame.contains("침대 (") && !frame.contains("bed ("));
        }
        // Choose the bicycle row (first), verify push/pull and release via `G`.
        game.key('.').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(
            game.mission.world.vehicle_grab().map(|g| g.vehicle),
            Some(bike)
        );
        let bike_origin = at(&game, bike);
        game.key('s').unwrap();
        assert_eq!(game.mission.world.player().y, here.y + 1);
        assert_eq!(at(&game, bike).y, bike_origin.y + 1);
        game = resumed(&game);
        game.key('G').unwrap();
        assert!(game.mission.world.vehicle_grab().is_none());
        assert_eq!(game.mode, Mode::Move);

        // Return north, open grab list via `G`, select the dresser, push it, and release via `G`.
        game.key('w').unwrap();
        assert_eq!(game.mission.world.player(), here);
        game.key('G').unwrap();
        let list = crate::view::panels::current(&game, Language::En).unwrap();
        let dresser_row = list
            .rows
            .iter()
            .position(|r| r.cells.iter().any(|c| c.contains("dresser")))
            .unwrap();
        for _ in 0..dresser_row {
            game.key('j').unwrap();
        }
        game.key('.').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(
            game.mission.world.held_furniture().map(|(side, _)| side),
            Some(East)
        );
        game = resumed(&game);
        game.key('d').unwrap();
        assert_eq!(game.mission.world.player().x, here.x + 1);
        assert_eq!(
            game.mission
                .world
                .furniture_grab()
                .map(|(p, def)| (p.x, def.id.as_str())),
            Some((here.x + 2, "f_dresser"))
        );
        game.key('G').unwrap();
        assert!(game.mission.world.held_furniture().is_none());
        assert_eq!(game.mode, Mode::Move);

        let mut replayed = Session::new(start().0);
        replayed.replay(game.commands()).unwrap();
        crate::client::tests::assert_same(&game, &replayed, "replayed imported BN grabs");
    }
}
