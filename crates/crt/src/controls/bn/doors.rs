//! Resolve BN's adjacent door prompt before issuing a recorded direction.
//! Replays already contain that direction, so they never auto-select again.
use super::{step_key, Direction, Message, Mode, Result, Session, Tone};
#[cfg(test)]
use crate::controls::Notice;
use crt_core::Point;

impl Session<'_> {
    /// Name the item from the actual close attempt. It may already have
    /// joined a stack or moved onto the opposite side of the doorway.
    pub(in crate::controls) fn door_nudge_message(&self) -> Option<Message> {
        use crate::view::{names::korean_item_alias, Language};
        use crt_core::DoorNudge;

        let world = &self.mission.world;
        let names = |item| {
            [
                korean_item_alias(world, item),
                Language::En.item_name_of(world, item),
            ]
        };
        Some(match world.last_door_nudge()? {
            DoorNudge::TooBig(item) => {
                let [ko, en] = names(item);
                Message::new(
                    Tone::Warn,
                    &format!("{ko}의 부피가 너무 커서 밀어낼 수 없습니다."),
                    &format!("The {en} is too big to just nudge out of the way."),
                )
            }
            DoorNudge::TooMuch => Message::new(
                Tone::Warn,
                "걸리적거리는 것이 너무 많습니다.",
                "There is too much stuff in the way.",
            ),
            DoorNudge::NoSpace => Message::new(
                Tone::Warn,
                "문 앞의 물건을 밀어낼 자리가 없습니다.",
                "There is no room to push the items aside.",
            ),
            DoorNudge::Pushed(Some(item)) => {
                let [ko, en] = names(item);
                Message::new(
                    Tone::Plain,
                    &format!("{ko}을(를) 옆으로 밀어냈습니다."),
                    &format!("You push the {en} out of the way."),
                )
            }
            DoorNudge::Pushed(None) => Message::new(
                Tone::Plain,
                "물건을 옆으로 밀어냈습니다.",
                "You push the stuff out of the way.",
            ),
        })
    }

    /// The action menu and map edges use just the eight compass directions.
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
        let here = world.player();
        let adjacent = self
            .door_directions(open)
            .into_iter()
            .filter_map(|dir| here.neighbor(dir));
        std::iter::once(here)
            .filter(|&p| world.can_operate_door(p, open))
            .chain(adjacent)
            .filter(|&p| world.map().at(p).is_some())
            .collect()
    }

    /// BN checks the survivor before searching for targets. Both a manual
    /// click and a named action must stay in movement mode on refusal.
    pub(in crate::controls) fn scenario_door(&mut self, open: bool, automatic: bool) -> Result<()> {
        let world = &self.mission.world;
        let refusal = if world.mutation_powered("SHELL2") {
            Some(if open {
                (
                    "껍질 안에 있는 동안엔 무언가를 열 수 없습니다.",
                    "You can't open things while you're in your shell.",
                )
            } else {
                (
                    "껍질 안에 있는 동안엔 뭔가 닫을 수 없습니다.",
                    "You can't close things while you're in your shell.",
                )
            })
        } else if world
            .ridden_animal()
            .is_some_and(|m| !m.has_monster_flag("MOUNTABLE_DOORS"))
        {
            Some(if open {
                (
                    "타고 있는 동안엔 무언가를 열 수 없습니다.",
                    "You can't open things while you're riding.",
                )
            } else {
                (
                    "타고 있는 동안엔 닫을 수 없습니다.",
                    "You can't close things while you're riding.",
                )
            })
        } else {
            None
        };
        if let Some((ko, en)) = refusal {
            self.observe_message(Message::new(Tone::Plain, ko, en));
            return Ok(());
        }
        let mode = if open { Mode::Open } else { Mode::Close };
        if !automatic {
            self.mode = mode;
            return Ok(());
        }
        let targets = self.door_directions(open);
        let here = world.can_operate_door(world.player(), open);
        if targets.is_empty() && !here {
            let (ko, en) = if open {
                (
                    "근처에 열 수 있는 것이 없습니다.",
                    "There is nothing that can be opened nearby.",
                )
            } else {
                (
                    "근처에 닫을 수 있는 것이 없습니다.",
                    "There is nothing that can be closed nearby.",
                )
            };
            self.observe_message(Message::new(Tone::Plain, ko, en));
            return Ok(());
        }
        self.mode = mode;
        match (here, targets.as_slice()) {
            (true, []) => self.key('.')?,
            (false, &[dir]) => self.key(step_key(dir))?,
            _ => {}
        }
        Ok(())
    }

    /// Selecting the occupied square is never a wait. A successful open
    /// records the direction as usual, while a refusal leaves no replay key.
    pub(in crate::controls) fn door_here(&mut self) {
        let world = &self.mission.world;
        let here = world.player();
        let (ko, en) = if self.mode == Mode::Close {
            (
                "어떤 멍청이가 거길 막고 있습니다!",
                "There's some buffoon in the way!",
            )
        } else if world.can_operate_door(here, true) {
            self.act('.', crt_core::Action::OpenHere);
            return;
        } else if world
            .map()
            .at(here)
            .is_some_and(|cell| cell.terrain.flags.contains("LOCKED"))
        {
            ("이 문은 잠겼습니다!", "The door is locked!")
        } else if world
            .map()
            .at(here)
            .is_some_and(|cell| cell.terrain.close.is_some())
            || world.vehicle_door(here) == Some(true)
        {
            ("그 문은 이미 열려있습니다.", "That door is already open.")
        } else {
            ("그곳엔 문이 없습니다.", "No door there.")
        };
        self.cancel();
        self.observe_message(Message::new(Tone::Plain, ko, en));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, shelter, Table},
            Button, Command, Input, Reply,
        },
        view::{marks::Shape, panels, Language},
    };
    use crt_core::{vehicles::VehicleCatalog, Calendar, MapSpec, Survivor, ThiefMode, Wave, World};
    use serde_json::json;

    fn room(row: &str) -> Session<'static> {
        let (data, _) = checkout();
        let mut game = shelter();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".....", ".....", row, ".....", "....."],
            "fill_ter": "t_floor",
            "terrain": { "d": "t_door_c", "o": "t_door_o", "c": "t_curtains" }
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

    /// A hatch the survivor can stand on, immediately east of the start.
    fn hatch() -> Session<'static> {
        let mut game = room(".....");
        let world = &mut game.mission.world;
        let parts = json!([
            {"type":"vehicle_part", "id":"frame", "item":"steel_chunk", "location":"structure",
             "symbol":"#", "durability":100, "flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part", "id":"hatch", "item":"steel_chunk", "location":"center",
             "symbol":"+", "durability":100, "flags":["BOARDABLE","OPENABLE"]},
            {"type":"vehicle", "id":"cab", "name":"cab",
             "parts":[{"x":0,"y":0,"parts":["frame","hatch"]}]}
        ]);
        let cars = VehicleCatalog::from_json(&parts.to_string()).unwrap();
        world.enable_vehicles(&cars, Calendar::default()).unwrap();
        let east = world.player().neighbor(Direction::East).unwrap();
        world
            .spawn_vehicle("cab", east, Direction::East, 0)
            .unwrap();
        game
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

    /// Import a tame BN mount and an open doorway immediately east of its
    /// square. Use each species' real flags, including MOUNTABLE_DOORS.
    fn rider(animal: &str) -> Session<'static> {
        use crt_core::BnSave;
        use std::fs;

        let (data, _) = checkout();
        let root =
            std::env::temp_dir().join(format!("crt-door-rider-{}-{animal}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
        let player = json!({"turn":43200,"player":{
            "id":7,"name":"Scout","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
            "per_max":8,"stamina":8000,"skills":{"survival":4}
        },"active_monsters":[{"typeid":animal,"friendly":-1,"pos_abs":[-6,-7,0],"hp":40}]});
        let map = json!([{"version":30,"coordinates":[-1,-1,0],
            "terrain":[["t_floor",67],["t_door_o",1],["t_floor",76]]}]);
        let path = root.join("rider.sav");
        fs::write(&path, format!("# version 30\n{player}")).unwrap();
        fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
        let save = BnSave::load_world(&path, data).unwrap();
        fs::remove_dir_all(root).unwrap();
        let mut world = save.build_nearby(data).unwrap();
        world.import_bn_save(&save).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_mobility(0).unwrap();
        world.enable_environment(save.calendar(), 9).unwrap();
        world.enable_thermoregulation().unwrap();
        world.enable_hazard_fields().unwrap();
        world.enable_web_fields().unwrap();
        world
            .enable_animal_mounts(save.base_height().unwrap())
            .unwrap();
        world.mount_animal(Direction::East).unwrap();
        let mut game = shelter();
        game.mission.world = world;
        game
    }

    fn check_refusal(game: &Session, ko: &str, en: &str) {
        assert_eq!(game.mode, Mode::Move);
        let Some(Notice::Kept(message)) = &game.notice else {
            panic!("missing door refusal");
        };
        assert_eq!(message.text(Language::Ko), ko);
        assert_eq!(message.text(Language::En), en);
    }

    /// Bump open a real shelter door. The same click should explain each
    /// obstruction for free and name a single item when the door closes.
    #[test]
    fn closing_a_shelter_door_reports_the_actual_obstruction() {
        let mut game = shelter();
        let world = &game.mission.world;
        let map = world.map();
        let here = world.player();
        let door = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| {
                map.at(p).is_some_and(|c| c.terrain.id == "t_door_c")
                    && world.items_at(p).is_empty()
            })
            .min_by_key(|p| here.x.abs_diff(p.x).max(here.y.abs_diff(p.y)))
            .expect("shelter door");
        let mut walk = world.walking_route(door).unwrap().steps;
        walk.pop().unwrap();
        for step in walk {
            game.key(step_key(step)).unwrap();
        }
        assert!(game.door_targets(false).contains(&door));
        let open = game.mission.world.clone();
        let before = game.action_number();
        let mut table = Table::new(&game);
        for (kind, count, ko, en) in [
            (
                "log",
                1,
                "통나무의 부피가 너무 커서 밀어낼 수 없습니다.",
                "The log is too big to just nudge out of the way.",
            ),
            (
                "brick",
                51,
                "걸리적거리는 것이 너무 많습니다.",
                "There is too much stuff in the way.",
            ),
        ] {
            game.mission.world = open.clone();
            game.mission
                .world
                .place_item_by_id(door, kind, count)
                .unwrap();
            table.done(action("close_manual"), &mut game);
            assert!(matches!(
                table.click(door, Button::Primary, &mut game),
                Reply::Done
            ));
            check_refusal(&game, ko, en);
            assert_eq!(game.action_number(), before);
            assert_eq!(game.mission.world.elapsed_moves(), open.elapsed_moves());
            assert!(game.door_targets(false).contains(&door));
        }
        game.mission.world = open;
        game.mission
            .world
            .place_single_by_id(door, "brick")
            .unwrap();
        table.done(action("close_manual"), &mut game);
        assert!(matches!(
            table.click(door, Button::Primary, &mut game),
            Reply::Done
        ));
        assert_eq!(game.action_number(), before + 1);
        assert!(game.door_targets(true).contains(&door));
        let message = game.report.as_ref().unwrap();
        assert_eq!(
            message.text(Language::Ko),
            "벽돌을(를) 옆으로 밀어냈습니다."
        );
        assert_eq!(
            message.text(Language::En),
            "You push the brick out of the way."
        );
        assert!(game
            .visible_messages()
            .any(|(_, row)| &row.message == message));
    }

    /// Even without a valid target, BN explains the shell first. Try both
    /// named commands and direct key input, then click a real open door.
    #[test]
    fn shell_refuses_door_prompts_before_target_selection() {
        let mut game = room("...o.");
        let world = &mut game.mission.world;
        world.enable_needs().unwrap();
        world.enable_mutations(&["SHELL2"]).unwrap();
        world.enable_mutation_progression().unwrap();
        world.enable_mutation_powers().unwrap();
        world.use_mutation("SHELL2").unwrap();
        let here = world.player();
        let east = here.neighbor(Direction::East).unwrap();
        let before = world.elapsed_moves();
        let mut table = Table::new(&game);
        for (key, id, manual, ko, en) in [
            (
                'o',
                "open",
                "open_manual",
                "껍질 안에 있는 동안엔 무언가를 열 수 없습니다.",
                "You can't open things while you're in your shell.",
            ),
            (
                'c',
                "close",
                "close_manual",
                "껍질 안에 있는 동안엔 뭔가 닫을 수 없습니다.",
                "You can't close things while you're in your shell.",
            ),
        ] {
            for cmd in [
                action(id),
                action(manual),
                Command::Key { key },
                Command::Open { key },
            ] {
                table.done(cmd, &mut game);
                check_refusal(&game, ko, en);
            }
            if key == 'c' {
                assert!(matches!(
                    table.click(east, Button::Secondary, &mut game),
                    Reply::Done
                ));
                check_refusal(&game, ko, en);
            }
        }
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(
            game.mission.world.map().at(east).unwrap().terrain.id,
            "t_door_o"
        );
    }

    /// A refused right click must not move the horse into an open doorway.
    /// An older replay still consumes c6 and o6 as doors, never as east steps.
    #[test]
    fn mounted_door_refusal_keeps_click_direction_out_of_movement_and_replay() {
        let mut game = rider("mon_horse");
        let here = game.mission.world.player();
        let east = here.neighbor(Direction::East).unwrap();
        let before = game.mission.world.elapsed_moves();
        assert_eq!(game.door_targets(false), [east]);
        let mut table = Table::new(&game);
        for (key, id, manual, ko, en) in [
            (
                'o',
                "open",
                "open_manual",
                "타고 있는 동안엔 무언가를 열 수 없습니다.",
                "You can't open things while you're riding.",
            ),
            (
                'c',
                "close",
                "close_manual",
                "타고 있는 동안엔 닫을 수 없습니다.",
                "You can't close things while you're riding.",
            ),
        ] {
            table.done(action(id), &mut game);
            check_refusal(&game, ko, en);
            table.done(action(manual), &mut game);
            check_refusal(&game, ko, en);
            table.press(Input::Char(key), &mut game);
            check_refusal(&game, ko, en);
            if key == 'c' {
                assert!(matches!(
                    table.click(east, Button::Secondary, &mut game),
                    Reply::Done
                ));
                check_refusal(&game, ko, en);
            }
        }
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.door_targets(false), [east]);
        game.replay("c6").unwrap();
        assert_eq!(game.door_targets(true), [east]);
        game.replay("o6").unwrap();
        assert_eq!(game.door_targets(false), [east]);
        assert_eq!(game.commands(), "c6o6");
        assert_eq!(game.mission.world.player(), here);
        assert!(game.mission.world.is_riding());
    }

    /// A pig has the door flag. Close the only door automatically, then
    /// choose its direction manually to make sure both paths still work.
    #[test]
    fn mountable_doors_allows_both_manual_and_automatic_door_actions() {
        let mut game = rider("mon_pig");
        let here = game.mission.world.player();
        let east = here.neighbor(Direction::East).unwrap();
        let mut table = Table::new(&game);
        table.done(action("close"), &mut game);
        assert_eq!(game.door_targets(true), [east]);
        table.press(Input::Char('o'), &mut game);
        assert_eq!(game.mode, Mode::Open);
        table.press(Input::Right, &mut game);
        assert_eq!(game.door_targets(false), [east]);
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.commands(), "c6o6");
    }

    /// A saved lock is checked after selecting the vehicle part. Both a
    /// click underfoot and automatic selection must report the same refusal.
    #[test]
    fn locked_vehicle_door_is_selected_before_checking_ownership_and_lock() {
        for underfoot in [false, true] {
            let mut game = hatch();
            let world = &mut game.mission.world;
            let here = world.player();
            let at = if underfoot {
                here
            } else {
                here.neighbor(Direction::East).unwrap()
            };
            let mut saved = json!(world.snapshot().unwrap());
            let vehicle = &mut saved["vehicles"]["vehicles"][0];
            vehicle["origin"] = json!(at);
            vehicle["parts"][1]["systems"]["locked"] = json!(true);
            world
                .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
                .unwrap();
            assert!(world.vehicle_door_locked(at));
            world.set_vehicle_owner(1, Some("free_merchants")).unwrap();
            let mut table = Table::new(&game);
            table.done(action("open_manual"), &mut game);
            assert_eq!(highlighted(&game), [at]);
            assert!(matches!(
                table.click(at, Button::Primary, &mut game),
                Reply::Done
            ));
            assert!(game.theft.is_some());
            table.press(Input::Char('n'), &mut game);
            assert_eq!(game.mode, Mode::Move);
            assert!(game.commands().is_empty());
            table.done(action("open"), &mut game);
            assert!(game.theft.is_some());
            table.press(Input::Char('y'), &mut game);
            assert_eq!(game.mode, Mode::Move);
            assert_eq!(
                game.report.as_ref().unwrap().text(Language::En),
                "The door is locked."
            );
            assert!(game.mission.world.vehicle_door_locked(at));
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            assert_eq!(game.action_number(), 0);

            // A persistent answer must survive another action even when
            // the target was the survivor's own square in an older save.
            let mut replay = Session::new(game.mission.clone());
            table.done(action("open"), &mut game);
            table.press(Input::Char('a'), &mut game);
            let keys = if underfoot { "o.a" } else { "o6a" };
            assert_eq!(game.recent_commands(), (keys, keys.len()));
            game.restore_commands(keys, 0).unwrap();
            table.press(Input::Char('.'), &mut game);
            assert_eq!(game.commands(), format!("{keys}."));
            replay.replay(game.commands()).unwrap();
            assert_eq!(replay.mission.world.thief_mode(), ThiefMode::Always);
            assert!(replay.mission.world.vehicle_door_locked(at));
            assert_eq!(
                replay.mission.world.elapsed_moves(),
                game.mission.world.elapsed_moves()
            );
        }
    }

    /// Declining a claimed vehicle door ends only this action. Recheck both
    /// directions, then make Never persistent and repeat the same request.
    #[test]
    fn declining_vehicle_door_theft_finishes_the_scenario_direction() {
        for (id, mode, opened, recorded) in [
            ("open", Mode::Open, false, "o6v"),
            ("close", Mode::Close, true, "o6c6v"),
        ] {
            let mut game = hatch();
            if opened {
                game.replay("o6").unwrap();
            }
            let at = game
                .mission
                .world
                .player()
                .neighbor(Direction::East)
                .unwrap();
            game.mission
                .world
                .set_vehicle_owner(1, Some("free_merchants"))
                .unwrap();
            let before = game.mission.world.elapsed_moves();
            let mut table = Table::new(&game);
            for answer in [Input::Char('n'), Input::Esc] {
                table.done(action(id), &mut game);
                assert_eq!(game.mode, mode);
                assert!(game.theft.is_some());
                table.press(answer, &mut game);
                assert!(game.theft.is_none());
                assert_eq!(game.mode, Mode::Move);
                assert_eq!(game.commands(), if opened { "o6" } else { "" });
                assert_eq!(game.mission.world.vehicle_door(at), Some(opened));
                assert_eq!(game.mission.world.elapsed_moves(), before);
            }
            table.done(action(id), &mut game);
            table.press(Input::Char('v'), &mut game);
            assert_eq!(game.mission.world.thief_mode(), ThiefMode::Never);
            table.done(action(id), &mut game);
            assert!(game.theft.is_none());
            assert_eq!(game.mode, Mode::Move);
            assert!(
                matches!(&game.notice, Some(Notice::Kept(m)) if m.text(Language::En).contains("You leave their things alone."))
            );
            assert_eq!(game.commands(), recorded);
            assert_eq!(game.mission.world.vehicle_door(at), Some(opened));
            assert_eq!(game.mission.world.elapsed_moves(), before);
        }
    }

    /// An occupied doorway counts when choosing a target. Refusing to close
    /// it must leave both halves of a double door open and cost no moves.
    #[test]
    fn double_door_includes_the_survivors_square_before_auto_selecting() {
        let mut game = room("..oo.");
        let mut table = Table::new(&game);
        let here = game.mission.world.player();
        let east = here.neighbor(Direction::East).unwrap();
        for id in ["close", "close_manual"] {
            table.done(action(id), &mut game);
            assert_eq!(game.mode, Mode::Close);
            assert_eq!(highlighted(&game), [here, east]);
            let center = Language::En
                .choices(&game)
                .into_iter()
                .find(|item| item.key == Some('5'))
                .unwrap();
            assert_eq!(center.label, "Here");
            if id == "close" {
                table.done(center.pick, &mut game);
            } else {
                assert!(matches!(
                    table.click(here, Button::Primary, &mut game),
                    Reply::Done
                ));
            }
            assert_eq!(game.mode, Mode::Move);
            assert!(
                matches!(&game.notice, Some(Notice::Kept(m)) if m.text(Language::En) == "There's some buffoon in the way!")
            );
            assert_eq!(game.door_targets(false), [here, east]);
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            assert!(game.commands().is_empty());
        }
        table.done(action("close"), &mut game);
        table.press(Input::Right, &mut game);
        assert_eq!(game.commands(), "c6");
        assert_eq!(game.door_targets(false), [here]);
        assert_eq!(game.door_targets(true), [east]);
        let paid = game.mission.world.elapsed_moves();
        assert!(paid > 0);
        table.done(action("close"), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(
            matches!(&game.notice, Some(Notice::Kept(m)) if m.text(Language::En) == "There's some buffoon in the way!")
        );
        assert_eq!(game.mission.world.elapsed_moves(), paid);
        assert_eq!(game.commands(), "c6");
        assert_eq!(
            game.mission.world.map().at(here).unwrap().terrain.id,
            "t_door_o"
        );
    }

    /// Both pause keys point at the survivor in a BN door prompt. On bare
    /// floor or an already open door they must neither wait nor act next door.
    #[test]
    fn manual_door_center_is_never_a_wait() {
        for (row, id, message) in [
            ("...d.", "open_manual", "No door there."),
            ("..od.", "open_manual", "That door is already open."),
            ("...o.", "close_manual", "There's some buffoon in the way!"),
        ] {
            let mut game = room(row);
            let mut table = Table::new(&game);
            let east = game
                .mission
                .world
                .player()
                .neighbor(Direction::East)
                .unwrap();
            for key in ['.', '5'] {
                table.done(action(id), &mut game);
                assert_eq!(highlighted(&game), [east]);
                table.press(Input::Char(key), &mut game);
                assert_eq!(game.mode, Mode::Move);
                assert!(
                    matches!(&game.notice, Some(Notice::Kept(m)) if m.text(Language::En) == message)
                );
                assert_eq!(game.mission.world.elapsed_moves(), 0);
                assert!(game.commands().is_empty());
            }
        }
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
