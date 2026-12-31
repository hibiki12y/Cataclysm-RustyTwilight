//! Furniture in the hands of the survivor: its rows in the list of `handling`
//! and what a step with it tells. The rules do the pushing and pulling.

use anyhow::{Context, Result};
use crt_core::{Action, Direction, Outcome, World};

use super::grab::side_name;
use crate::{
    messages::Message,
    mission::Mission,
    view::{marks::Tone, news, panels::PanelRow, Language},
};

/// The rows of furniture count down from here, one for each direction. Those
/// of the first vehicle count up from 1 and never come this far.
const FIRST_ROW: u64 = u32::MAX as u64;

fn row_id(side: Direction) -> Option<u64> {
    let mut rows = (FIRST_ROW - 7..=FIRST_ROW).rev().zip(Direction::ALL);
    rows.find_map(|(id, dir)| (dir == side).then_some(id))
}

/// The side of the survivor that a row of this list is about.
pub(super) fn side(id: u64) -> Option<Direction> {
    let at = usize::try_from(FIRST_ROW.checked_sub(id)?).ok()?;
    Direction::ALL.get(at).copied()
}

pub(super) fn held_row(world: &World<'_>) -> Option<u64> {
    row_id(world.held_furniture()?.0)
}

/// One row for each piece that can be moved. Fixed furniture has none.
pub(super) fn rows(game: &Mission, lang: Language) -> Vec<PanelRow> {
    let world = &game.world;
    let held = world.held_furniture();
    let mut found: Vec<_> = world
        .furniture_handles()
        .into_iter()
        .filter(|handle| handle.movable)
        .map(|handle| (handle.side, handle.furniture))
        .collect();
    // The survivor can always let go.
    found.extend(held.filter(|(side, _)| found.iter().all(|(s, _)| s != side)));
    found
        .into_iter()
        .filter_map(|(side, def)| {
            let holding = held.is_some_and(|(s, _)| s == side);
            let name = lang.terrain_or_furniture_name(def);
            let (state, detail) = if holding {
                (
                    lang.text("잡음", "held"),
                    lang.text("걸으면 밀거나 끕니다", "Walk to push or pull"),
                )
            } else {
                (lang.text("놓음", "free"), "")
            };
            Some(PanelRow {
                detail: detail.to_owned(),
                ..PanelRow::new(
                    row_id(side)?,
                    [
                        lang.text("가구", "Furniture").to_owned(),
                        format!("{name} ({})", side_name(side, lang)),
                        state.to_owned(),
                    ],
                )
            })
        })
        .collect()
}

/// Take hold of the piece on this side, or let go of the held one.
pub(super) fn toggle(world: &mut World<'_>, side: Direction) -> Result<Message> {
    let news = if world.held_furniture().is_some_and(|(s, _)| s == side) {
        world.release_furniture().context("nothing to let go of")?
    } else {
        world.grab_furniture_beside(side)?
    };
    news::furniture(world.map().catalog(), &news).context("unknown furniture")
}

/// What BN answers to a grab at the only thing in reach, if that is fixed.
pub(in crate::controls) fn fixed(world: &World<'_>) -> Option<Message> {
    let handles = world.furniture_handles();
    let [handle] = handles.as_slice() else {
        return None;
    };
    let [ko, en] = crate::view::names::said_languages()
        .map(|lang| lang.terrain_or_furniture_name(handle.furniture).to_owned());
    (!handle.movable).then(|| {
        Message::new(
            Tone::Warn,
            &format!("{ko}(을)를 붙잡을 수 없습니다."),
            &format!("You can not grab the {en}."),
        )
    })
}

/// The lines of a step that only moved the piece, or not even that. With a
/// step of the survivor they go to the message log instead.
pub(in crate::controls) fn report(world: &mut World<'_>, outcome: Outcome) -> Option<Message> {
    if outcome == Outcome::Moved {
        return None;
    }
    let told = world.take_furniture_news();
    let lines: Vec<_> = told
        .iter()
        .filter_map(|news| news::furniture(world.map().catalog(), news))
        .collect();
    Message::joined(&lines)
}

/// Nobody changes places with furniture in hand.
pub(in crate::controls) fn ally_warning(world: &World<'_>, action: Action) -> Option<Message> {
    let Action::Step(dir) = action else {
        return None;
    };
    world.hands_full_for_ally(dir).then(|| {
        Message::new(
            Tone::Warn,
            "무언가를 붙잡은 채로는 자리를 바꿀 수 없습니다.",
            "You cannot swap places while grabbing something.",
        )
    })
}

#[cfg(test)]
mod tests {
    use crt_core::{character::CharacterOptions, Point, Survivor};
    use serde_json::json;

    use super::{
        super::grab::tests::{imported, resumed},
        *,
    };
    use crate::{
        client::{tests::checkout, Refused},
        controls::{panels::tests::frames, Mode, Session},
        mission::Start,
    };

    /// A floor of 11 squares each way around a new survivor, with the pieces
    /// of `furniture` at their offsets and a wall three squares to the east.
    fn floor(furniture: &[(i16, i16, &str)]) -> Session<'static> {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Lee".into()),
            map_start: true,
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let mission = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        // A save compares the start, so the floor changes after it.
        let mut game = Session::new(mission);
        let world = &mut game.mission.world;
        let (zone, here) = (world.active_zone().to_owned(), world.player());
        let near = |(dx, dy): (i16, i16)| Point {
            x: here.x.checked_add_signed(dx).unwrap(),
            y: here.y.checked_add_signed(dy).unwrap(),
        };
        for (dx, dy) in (-5..=5).flat_map(|y| (-5..=5).map(move |x| (x, y))) {
            let terrain = if dx == 3 { "t_wall" } else { "t_floor" };
            let at = near((dx, dy));
            world.place_test_terrain(&zone, at, terrain).unwrap();
        }
        for &(dx, dy, id) in furniture {
            world.place_test_furniture(near((dx, dy)), id).unwrap();
        }
        world.set_auto_pickup_enabled(false).unwrap();
        game
    }

    fn held(game: &Session) -> Option<Point> {
        Some(game.mission.world.furniture_grab()?.0)
    }

    /// The report of the last action, which must also stand in the log.
    fn told(game: &Session) -> String {
        let report = game.report.clone().expect("a report");
        let (_, line) = game.visible_messages().next().unwrap();
        assert_eq!(line.message, report);
        assert!(!report.text(Language::Ko).contains("%s"));
        report.text(Language::En).to_owned()
    }

    /// `G` opens the list with the dresser and not the bed, which is fixed.
    /// The walk keys push the dresser, strike the wall with it and lead it to
    /// the side. Each result is told, and the game saves and opens again with
    /// the dresser in hand. The second `G` lets go at once.
    #[test]
    fn the_grab_key_takes_a_dresser_for_a_walk() {
        let mut game = floor(&[(1, 0, "f_dresser"), (-1, 1, "f_bed")]);
        let here = game.mission.world.player();
        game.key('G').unwrap();
        for frame in frames(&game) {
            let rows = ["dresser", "서랍장"].map(|name| frame.contains(name));
            assert!(rows != [false; 2], "{frame}");
            assert!(!frame.contains("침대 (") && !frame.contains("bed ("));
        }
        game.key('.').unwrap();
        assert_eq!(told(&game), "You grab the dresser.");
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        let mut game = resumed(&game);
        assert_eq!(held(&game), here.neighbor(Direction::East));

        game.key('d').unwrap();
        assert_eq!(game.mission.world.player().x, here.x + 1);
        assert_eq!(held(&game).unwrap().x, here.x + 2);
        game.key('d').unwrap();
        assert_eq!(told(&game), "The dresser collides with something.");
        assert_eq!(game.mission.world.player().x, here.x + 1);
        let mut game = resumed(&game);
        assert_eq!(told(&game), "The dresser collides with something.");
        game.key('w').unwrap();
        assert_eq!(told(&game), "You move the dresser.");
        assert_eq!(held(&game).unwrap().y, here.y - 1);

        let mut game = resumed(&game);
        let moves = game.mission.world.elapsed_moves();
        game.key('G').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(told(&game), "You release the dresser.");
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert!(held(&resumed(&game)).is_none());
    }

    /// The recorded commands of a whole drag give the same game again, as the
    /// save of an older file and the server of a watcher need.
    #[test]
    fn a_recorded_drag_replays_to_the_same_game() {
        let start = || floor(&[(1, 0, "f_dresser")]);
        let mut game = start();
        for key in ['G', '.', 'd', 'a', 's', 'G', 'd'] {
            game.key(key).unwrap();
        }
        let mut again = start();
        again.replay(game.commands()).unwrap();
        crate::client::tests::assert_same(&game, &again, "replayed drag");
    }

    /// Where only fixed furniture is in reach, `G` names it as BN does, and
    /// with nothing around it says so. Neither takes time.
    #[test]
    fn the_grab_key_explains_empty_hands() {
        let mut game = floor(&[(1, 0, "f_bed")]);
        game.key('G').unwrap();
        let report = game.report.clone().unwrap();
        assert_eq!(report.text(Language::En), "You can not grab the bed.");
        assert!(game.panel().is_none());
        let error = floor(&[]).key('G').unwrap_err();
        let refused = error.downcast_ref::<Refused>();
        assert!(matches!(refused, Some(Refused::NothingToGrab)), "{error}");
    }

    /// Stuff that falls off a pushed table is told although the step itself
    /// succeeds: as a notice on the screen and in the message log.
    /// Picks a clear cardinal lane so shelter loot on `(2, 0)` cannot block
    /// the push under BN's `There's stuff in the way.` rule.
    #[test]
    fn a_successful_step_tells_what_fell_off() {
        let probe = floor(&[]);
        let here = probe.mission.world.player();
        let (dx, dy, dir, push) = [
            (1, 0, Direction::East, 'd'),
            (-1, 0, Direction::West, 'a'),
            (0, -1, Direction::North, 'w'),
            (0, 1, Direction::South, 's'),
        ]
        .into_iter()
        .find(|&(dx, dy, _, _)| {
            [1, 2].into_iter().all(|step| {
                let p = Point {
                    x: here.x.checked_add_signed(dx * step).unwrap(),
                    y: here.y.checked_add_signed(dy * step).unwrap(),
                };
                probe.mission.world.items_at(p).is_empty()
                    && probe.mission.world.npc_at(p).is_none()
                    && probe
                        .mission
                        .world
                        .map()
                        .at(p)
                        .is_some_and(|cell| cell.furniture.is_none())
                    && dx * step != 3
            })
        })
        .expect("a clear push lane in the shelter");
        let mut game = floor(&[(dx, dy, "f_table")]);
        let at = game.mission.world.player().neighbor(dir);
        let world = &mut game.mission.world;
        world.place_item_by_id(at.unwrap(), "rock", 1).unwrap();
        for key in ['G', '.', push] {
            game.key(key).unwrap();
        }
        let line = "Stuff spills from the table!";
        let mut log = game.visible_messages();
        assert!(log.any(|(_, line_)| line_.message.text(Language::En) == line));
        drop(log);
        for frame in frames(&game).into_iter().filter(|f| f.contains("You")) {
            assert!(frame.contains(line), "{frame}");
        }
    }

    /// A BN save with furniture in hand continues with it. A square without
    /// any gives empty hands.
    #[test]
    fn a_bn_save_keeps_the_furniture_in_hand() {
        for (point, holds) in [([1, 0, 0], true), ([0, 1, 0], false)] {
            let map = json!({
                "terrain": [["t_dirt", 144]],
                "furniture": [[6, 5, "f_dresser"]],
            });
            let mission = imported(map, |save| {
                save["player"]["grab_type"] = json!("OBJECT_FURNITURE");
                save["player"]["grab_point"] = json!(point);
            });
            let mut game = resumed(&Session::new(mission));
            assert_eq!(held(&game).is_some(), holds);
            let x = game.mission.world.player().x;
            game.key('d').unwrap();
            assert_eq!(game.mission.world.player().x == x + 1, holds);
            resumed(&game);
        }
    }

    /// Somebody of the shelter stands north-west. A pull of the dresser that way would change
    /// places with them, which needs free hands. Nothing moves and no time
    /// passes.
    #[test]
    fn nobody_changes_places_with_furniture_in_hand() {
        let mut game = floor(&[(1, 1, "f_dresser")]);
        let here = game.mission.world.player();
        let friend = here.neighbor(Direction::NorthWest).unwrap();
        assert!(game.mission.world.npc_at(friend).is_some());
        for key in ['G', '.'] {
            game.key(key).unwrap();
        }
        let action = Action::Step(Direction::NorthWest);
        assert!(ally_warning(&game.mission.world, action).is_some());
        game.act('7', action);
        let world = &game.mission.world;
        assert_eq!((world.player(), world.elapsed_moves()), (here, 0));
        assert_eq!(held(&game), here.neighbor(Direction::SouthEast));
        let report = game.report.clone().unwrap();
        let said = "You cannot swap places while grabbing something.";
        assert_eq!(report.text(Language::En), said);
    }
}
