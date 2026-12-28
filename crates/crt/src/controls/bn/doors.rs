//! Resolve BN's adjacent door prompt before issuing a recorded direction.
//! Replays already contain that direction, so they never auto-select again.
use super::{step_key, Direction, Message, Mode, Result, Session, Tone};
#[cfg(test)]
use crate::controls::Notice;
use crt_core::Point;

impl Session<'_> {
    pub(crate) fn door_directions(&self, open: bool) -> Vec<Direction> {
        let world = &self.mission.world;
        Direction::ALL
            .into_iter()
            .filter(|&dir| {
                match world
                    .player()
                    .neighbor(dir)
                    .filter(|&p| world.map().at(p).is_some())
                {
                    Some(at) => world.can_operate_door(at, open),
                    None => world.can_operate_neighbor_door(dir, open),
                }
            })
            .collect()
    }

    pub(crate) fn door_targets(&self, open: bool) -> Vec<Point> {
        let world = &self.mission.world;
        self.door_directions(open)
            .into_iter()
            .filter_map(|dir| world.player().neighbor(dir))
            .filter(|&p| world.map().at(p).is_some())
            .collect()
    }

    pub(super) fn scenario_door(&mut self, open: bool, automatic: bool) -> Result<()> {
        let targets = self.door_directions(open);
        if automatic && targets.is_empty() {
            let (ko, en) = if open {
                (
                    "주변에 열 수 있는 것이 없습니다.",
                    "There is nothing that can be opened nearby.",
                )
            } else {
                (
                    "주변에 닫을 수 있는 것이 없습니다.",
                    "There is nothing that can be closed nearby.",
                )
            };
            self.observe_message(Message::new(Tone::Plain, ko, en));
            return Ok(());
        }
        self.mode = if open { Mode::Open } else { Mode::Close };
        if let (true, &[dir]) = (automatic, targets.as_slice()) {
            self.key(step_key(dir))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, shelter, Table},
            Command, Input,
        },
        view::{marks::Shape, panels, Language},
    };
    use crt_core::{Calendar, MapSpec, Survivor, Wave, World};

    fn room(row: &str) -> Session<'static> {
        let (data, _) = checkout();
        let mut game = shelter();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".....", ".....", row, ".....", "....."],
            "fill_ter": "t_floor",
            "terrain": { "d": "t_door_c", "c": "t_curtains" }
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world
            .enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        game.mission.world = world;
        game
    }

    fn action(id: &str) -> Command {
        Command::Action { id: id.to_owned() }
    }

    fn highlighted(game: &Session) -> Vec<Point> {
        let mut points = panels::signs(game)
            .into_iter()
            .filter_map(|mark| {
                (mark.shape == Shape::Fill && mark.tone == Tone::Good).then_some(mark.at)
            })
            .collect::<Vec<_>>();
        points.sort_by_key(|p| (p.y, p.x));
        points
    }

    /// A single candidate goes straight to the curtain menu. Two candidates
    /// highlight both squares until the exact direction arrives, at no cost.
    #[test]
    fn automatic_examination_uses_the_highlighted_squares() {
        let west = Point { x: 1, y: 2 };
        let east = Point { x: 3, y: 2 };
        for (row, expected) in [
            (".....", vec![]),
            (".c...", vec![west]),
            (".c.c.", vec![west, east]),
        ] {
            let mut game = room(row);
            let mut table = Table::new(&game);
            table.done(action("examine_manual"), &mut game);
            assert!(game.choosing_adjacent());
            assert_eq!(highlighted(&game), expected);
            table.press(Input::Esc, &mut game);
            table.done(action("examine"), &mut game);
            if expected.is_empty() {
                assert_eq!(game.mode, Mode::Move);
                let Some(Notice::Kept(message)) = &game.notice else {
                    panic!("no examine feedback")
                };
                assert_eq!(
                    message.text(Language::En),
                    "There is nothing that can be examined nearby."
                );
            } else {
                if expected.len() > 1 {
                    assert_eq!(highlighted(&game), expected);
                    assert!(game.choosing_adjacent());
                    table.press(Input::Left, &mut game);
                }
                assert!(!game.choosing_adjacent());
                let list = panels::current(&game, Language::En).unwrap();
                assert_eq!(list.id, "examine");
                assert!(list.actions.iter().any(|entry| entry.key == Some('p')));
                table.press(Input::Esc, &mut game);
            }
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            assert!(game.commands().is_empty());
        }
    }

    /// Compare automatic and manual use through the live controller. Choosing
    /// one of two doors must operate only that door, once, in replay order.
    #[test]
    fn adjacent_doors_record_the_chosen_direction_only_once() {
        let west = Point { x: 1, y: 2 };
        let east = Point { x: 3, y: 2 };
        let mut game = room(".d.d.");
        let mut table = Table::new(&game);
        table.done(action("close"), &mut game);
        assert!(game.notice.is_some());
        assert_eq!(game.mode, Mode::Move);
        table.done(action("open"), &mut game);
        assert_eq!(game.mode, Mode::Open);
        assert_eq!(highlighted(&game), [west, east]);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        table.press(Input::Right, &mut game);
        assert_eq!(game.commands(), "o6");
        assert_eq!(game.door_targets(false), [east]);
        assert_eq!(game.door_targets(true), [west]);
        let mut manual = room(".d.d.");
        manual.replay("o6").unwrap();
        table.done(action("close_manual"), &mut manual);
        assert_eq!(manual.mode, Mode::Close);
        assert_eq!(highlighted(&manual), [east]);
        table.press(Input::Right, &mut manual);
        table.done(action("close"), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.commands(), "o6c6");
        assert_eq!(game.commands(), manual.commands());
        assert_eq!(
            game.mission.world.elapsed_moves(),
            manual.mission.world.elapsed_moves()
        );
        assert!(game.door_targets(false).is_empty());
    }
}
