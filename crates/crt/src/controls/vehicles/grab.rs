//! Grabbing a vehicle by hand (rows of the list in `handling`) and the
//! messages of moving one. Walking does the pushing and pulling, in the rules.

use anyhow::{ensure, Result};
use crt_core::{
    vehicles::{ShoveRefusal, Vehicle},
    Action, Direction, Point, World,
};

use super::handling::Row;
use crate::{
    controls::Session,
    messages::Message,
    mission::Mission,
    view::{marks::Tone, Language},
};

fn square(v: &Vehicle, part: usize) -> Option<Point> {
    v.position(v.parts.get(part)?.offset)
}

fn side(game: &Mission, at: Point, lang: Language) -> &'static str {
    let here = game.world.player();
    let found = Direction::ALL
        .into_iter()
        .find(|&d| here.neighbor(d) == Some(at));
    let (ko, en) = match found {
        None => ("", ""),
        Some(Direction::North) => ("북", "N"),
        Some(Direction::NorthEast) => ("북동", "NE"),
        Some(Direction::East) => ("동", "E"),
        Some(Direction::SouthEast) => ("남동", "SE"),
        Some(Direction::South) => ("남", "S"),
        Some(Direction::SouthWest) => ("남서", "SW"),
        Some(Direction::West) => ("서", "W"),
        Some(Direction::NorthWest) => ("북서", "NW"),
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
pub(crate) fn warning(world: &World<'_>, action: Action) -> Option<Message> {
    let Action::Step(direction) = action else {
        return None;
    };
    let (ko, en) = text(world.drag_refusal(direction)?);
    Some(Message::new(Tone::Warn, ko, en))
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
mod tests {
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
        if let Some(monster) = monster {
            save["active_monsters"] = json!([monster]);
        }
        let map = json!([{"version":30,"coordinates":[-1,-1,0],
            "terrain":[["t_dirt",144]]}]);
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

    fn resumed(game: &Session) -> Session<'static> {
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
        game.key('\u{1b}').unwrap();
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
}
