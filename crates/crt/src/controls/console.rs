//! The terminal list: the screens of the consoles next to the survivor. The
//! rules are in `world::console` of the core, the rows in `view::console`.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Direction, Point, TerminalView};

use super::{
    look::Key,
    panels::{Deed, Page, PanelDef, Step, FILTER_LIMIT},
    PanelMenu, Session,
};
use crate::view::console::{done, hacked, list, needs_confirmation};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "terminal",
    key: None,
    label: ("단말기", "Terminal"),
    // The list of terminals is empty without the rules of the package.
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && !world.terminals().is_empty()
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Row ids of one direction. The commands take the first [`COMMANDS`] of them,
/// so a removed command never moves another one.
pub(crate) const BLOCK: u64 = 1024;
pub(crate) const COMMANDS: u64 = 256;
pub(crate) const HEADER: u64 = 512;
/// The attempt to get past a secured login.
pub(crate) const LOGIN: u64 = 513;
pub(crate) const WARNING: u64 = 514;
pub(crate) const PAGE: u64 = 600;

/// The id of the row at `slot` of the terminal in this direction.
pub(crate) fn row(direction: usize, slot: u64) -> u64 {
    1 + direction as u64 * BLOCK + slot
}

impl PanelMenu {
    /// A terminal opened by e belongs to one adjacent map square. A direct
    /// Terminal command and old checkpoints have no page and list them all.
    pub(super) fn examined_terminal(&self) -> Option<Point> {
        if self.id != PANEL.id {
            return None;
        }
        let [Page { key, row: 0 }] = self.pages.as_slice() else {
            return None;
        };
        let Key::Square(at) = Key::read(*key)? else {
            return None;
        };
        Some(at)
    }

    fn terminal_in_reach<'g>(&self, game: &'g Session) -> Option<TerminalView<'g>> {
        let world = &game.mission.world;
        let at = self.examined_terminal()?;
        let view = world.terminal(at)?;
        if view.denial.is_some()
            || !game.mission.scenario_world()
            || world.mutation_powered("SHELL2")
            || world.vehicle_wall(world.player(), at)
            || !world.can_see(at)
        {
            return None;
        }
        Some(view)
    }

    pub(crate) fn terminal_views<'g>(&self, game: &'g Session) -> Vec<TerminalView<'g>> {
        if self.pages.is_empty() {
            game.mission.world.terminals()
        } else {
            self.terminal_in_reach(game).into_iter().collect()
        }
    }

    /// A failed hack can destroy this computer while another one remains.
    /// Close the menu instead of redirecting the next key to its neighbor.
    pub(super) fn terminal_still_present(&self, game: &Session) -> bool {
        self.id != PANEL.id || self.pages.is_empty() || self.terminal_in_reach(game).is_some()
    }

    pub(super) fn valid_terminal_scope(&self, game: &Session) -> bool {
        if self.id != PANEL.id || self.pages.is_empty() {
            return true;
        }
        let Some(view) = self.terminal_in_reach(game) else {
            return false;
        };
        self.cursor.is_none()
            && self
                .edit
                .as_ref()
                .map_or(true, |e| e.is_filter() && e.limit == FILTER_LIMIT)
            && self.row.map_or(true, |id| {
                if id == 0 {
                    return true;
                }
                // The last command's screen is transient. Its text rows are
                // allowed to disappear on load, never to change direction.
                let slot = (id - 1) % BLOCK;
                Direction::ALL.into_iter().enumerate().any(|(index, d)| {
                    game.mission.world.player().neighbor(d) == Some(view.at)
                        && id == row(index, slot)
                }) && match slot {
                    HEADER => true,
                    LOGIN => view.login.is_some(),
                    PAGE.. => true,
                    WARNING.. => view.security > 0,
                    _ => {
                        slot < COMMANDS
                            && view
                                .commands
                                .iter()
                                .any(|cmd| u64::from(cmd.option) == slot)
                    }
                }
            })
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    // The panel takes Y for the rows that BN asks about, and '.' for others.
    if !matches!(deed, Deed::Act('.' | 'y')) {
        bail!("no such action");
    }
    let row = row.checked_sub(1).context("no such command")?;
    let slot = row % BLOCK;
    ensure!(slot < COMMANDS || slot == LOGIN, "no such command");
    let direction = *Direction::ALL
        .get(usize::try_from(row / BLOCK)?)
        .context("no such direction")?;
    let world = &mut game.mission.world;
    let at = world.player().neighbor(direction).context("no terminal")?;
    if slot == LOGIN {
        ensure!(*deed == Deed::Act('.'), "no such action");
        let report = world.hack_terminal(at)?;
        game.tell(hacked(report, ""));
        return Ok(Step::Changed);
    }
    let option = u16::try_from(slot)?;
    let view = world.terminal(at).context("no terminal")?;
    let command = view.commands.iter().find(|c| c.option == option);
    let command = command.context("no such command")?;
    let wanted = if needs_confirmation(command) {
        'y'
    } else {
        '.'
    };
    ensure!(*deed == Deed::Act(wanted), "no such action");
    let (action, hack) = (command.action.to_owned(), command.hack.is_some());
    let site = if action == "emerg_ref_center" {
        game.mission.offer_refuge()?
    } else {
        if action == "srcf_elevator" {
            game.mission.prepare_srcf_elevator()?;
        }
        None
    };
    let world = &mut game.mission.world;
    let message = if hack {
        hacked(world.hack_command(at, option)?, &action)
    } else {
        done(world.run_terminal(at, option)?, &action)
    };
    game.mission.keep_refuge(site);
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            status::Status,
            tests::{assert_same, checkout, encode, Table},
            Command, Refused,
        },
        controls::step_key,
        mission::{CampaignRules, Start},
        translate::Tongue,
        view::{panels::current, snapshot::Snapshot, Language, View},
    };
    use crt_core::{
        annotations::Note, character::CharacterOptions, overmap::RegionCoord, Point, Survivor, Wave,
    };
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A campaign that starts in a vandalized evacuation shelter, walked by
    /// ordinary steps to its computer. Also the square of that computer.
    fn game(rules: CampaignRules) -> (Session<'static>, Point) {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            scenario: "ambushed".into(),
            location: Some("sloc_shelter_vandalized".into()),
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(1),
            survivor: Some(Survivor::new(data)),
            character: Some(&options),
            ..Default::default()
        };
        walk_to_computer(Session::new(start.build(data, Some(maps)).unwrap()))
    }

    fn walk_to_computer(mut game: Session<'static>) -> (Session<'static>, Point) {
        let world = &game.mission.world;
        let terminals = world
            .map()
            .annotations()
            .filter(|entry| {
                matches!(&entry.note, Note::Console(c)
                if c.options.iter().any(|o| o.action == "emerg_ref_center"))
            })
            .map(|entry| entry.position);
        let (terminal, route) = terminals
            .flat_map(|at| {
                Direction::ALL
                    .into_iter()
                    .filter_map(move |d| Some((at, at.neighbor(d)?)))
            })
            .filter_map(|(at, beside)| Some((at, world.walking_route(beside)?)))
            .min_by_key(|(_, route)| route.steps.len())
            .expect("a way to the computer of the shelter");
        for direction in route.steps {
            game.key(step_key(direction)).unwrap();
        }
        (game, terminal)
    }

    /// The row of a command of the terminal on `at`.
    fn command(game: &Session, at: Point, action: &str) -> u64 {
        let world = &game.mission.world;
        let direction = Direction::ALL
            .into_iter()
            .position(|d| world.player().neighbor(d) == Some(at))
            .expect("beside the terminal");
        let view = world.terminal(at).expect("a terminal");
        let found = view.commands.iter().find(|c| c.action == action);
        row(direction, found.unwrap().option.into())
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// Commands arrive as JSON, as from a client in another process.
    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    /// Every frame in both languages at both sizes. Nothing may be cut off at
    /// the edge, and the whole text of `shown` must be there.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<String>) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for text in shown(language) {
                    assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
                }
            }
        }
    }

    /// Beside the computer of the shelter the list exists. It names the
    /// terminal, offers BN's commands with their reasons and shows the screen of
    /// the one that runs. A save keeps the game and not the screen, and the
    /// recorded choice replays to the same game.
    #[test]
    fn the_shelter_computer_is_read_saved_and_replayed() {
        let (mut game, at) = game(CampaignRules::default());
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "terminal"}),
            &mut game,
        );
        check_frames(&game, |language| {
            let text = |ko: &str, en: &str| language.text(ko, en).to_owned();
            vec![
                "Evac shelter computer".into(),
                text("비상 메시지", "Emergency Message"),
                text("외부 전원 비활성화", "Disable External Power"),
                text("연락처", "Contact Us"),
                text("(불가)", "(no)"),
            ]
        });
        let message = command(&game, at, "emerg_mess");
        let choose = |row: u64, action: char| {
            json!({"cmd": "choose", "panel": "terminal", "row": row,
                "action": action.to_string()})
        };
        let before = game.mission.world.elapsed_moves();
        send(&mut table, choose(message, '.'), &mut game);
        assert_eq!(game.mission.world.elapsed_moves(), before + 30);
        check_frames(&game, |language| {
            let text = language.text("당황하지 마십시오.", "1. DO NOT PANIC.");
            vec![text.to_owned()]
        });
        let list = Snapshot::new(&game, Status::default(), Language::En)
            .list
            .unwrap();
        assert!(list.rows.iter().any(|r| (r.id - 1) % BLOCK >= PAGE));

        let copy = reload(&game);
        assert_same(&game, &copy, "saved with the screen open");
        assert!(copy.mission.world.terminals()[0].page.is_none());
        assert!(game
            .commands()
            .ends_with(&format!("{{terminal:{message}:.}}")));
        let (mut replayed, _) = self::game(CampaignRules::default());
        let record = format!("{{terminal:{message}:.}}");
        replayed.replay(&record).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &replayed, "replayed");
    }

    /// Enter on the header, on a blocked command or on a row that is not there
    /// changes nothing, also from another process or in a record.
    #[test]
    fn only_a_free_command_can_be_chosen() {
        let (mut game, at) = game(CampaignRules::default());
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let blocked = command(&game, at, "complete_disable_external_power");
        game.pick(PANEL.id, blocked, super::super::panels::SELECT)
            .unwrap();
        check_frames(&game, |language| {
            let text = language.text(
                "의뢰용 명령입니다. 이 단말기에서는 쓸 수 없습니다.",
                "A mission command. It does not work from this list.",
            );
            vec![text.to_owned()]
        });
        let before = encode(&game);
        let act = |row| Command::Choose {
            panel: PANEL.id.into(),
            row,
            action: '.',
        };
        let direction = usize::try_from((blocked - 1) / BLOCK).unwrap();
        let header = row(direction, HEADER);
        table.refused(act(blocked), &mut game, Refused::NotNow);
        table.refused(act(header), &mut game, Refused::NotNow);
        table.refused(act(row(direction, 200)), &mut game, Refused::Gone);
        assert!(encode(&game) == before);
        for wrong in [
            blocked,
            header,
            row(9, 0),
            row((direction + 1) % 8, 0),
            row(direction, COMMANDS),
        ] {
            let mut copy = reload(&game);
            let record = format!("{{terminal:{wrong}:.}}");
            assert!(copy.replay(&record).is_err(), "{wrong}");
        }
        let free = command(&game, at, "emerg_mess");
        let mut copy = reload(&game);
        assert!(copy.replay(&format!("{{terminal:{free}:a}}")).is_err());
    }

    /// "Contact Us" gives the way to the refugee center once. The region east
    /// takes the center, a save and a replay keep the mission, a second call
    /// reports the same place, and walking there completes it.
    #[test]
    fn the_shelter_computer_sends_the_survivor_to_the_refugee_center() {
        let (mut game, at) = game(CampaignRules::default());
        game.open_panel(PANEL.id).unwrap();
        let contact = command(&game, at, "emerg_ref_center");
        assert_eq!(game.mission.world.refuge_mission(), None);
        game.pick(PANEL.id, contact, super::super::panels::SELECT)
            .unwrap();
        game.pick(PANEL.id, contact, '.').unwrap();
        let found = |language: Language| {
            let text = language.text(
                "피난민 센터를 찾았습니다!  위치: 1 동",
                "REFUGEE CENTER FOUND!  LOCATION: 1 E",
            );
            vec![text.to_owned()]
        };
        check_frames(&game, found);
        let region = RegionCoord::new(1, 0);
        let mission = game.mission.world.refuge_mission().unwrap().clone();
        assert_eq!((mission.region, mission.completed_at), (1, None));

        let mut copy = reload(&game);
        assert_same(&game, &copy, "given");
        let (mut replayed, _) = self::game(CampaignRules::default());
        replayed
            .replay(&format!("{{terminal:{contact}:.}}"))
            .unwrap();
        assert_eq!(replayed.mission.world.refuge_mission(), Some(&mission));

        copy.open_panel(PANEL.id).unwrap();
        assert!(copy.pick(PANEL.id, contact, 'y').is_err());
        copy.pick(PANEL.id, contact, '.').unwrap();
        assert_eq!(copy.mission.world.refuge_mission(), Some(&mission));
        check_frames(&copy, found);
        copy.cancel();

        let gate = copy.mission.region_exit(Direction::East).unwrap();
        let route = copy.mission.world.walking_route(gate).expect("a way out");
        for direction in route.steps {
            copy.key(step_key(direction)).unwrap();
        }
        copy.key('d').unwrap();
        assert_eq!(copy.mission.world.active_zone(), region.zone_id());
        let done = copy.mission.world.refuge_mission().unwrap();
        assert!(done.completed_at.is_some(), "{done:?}");
        let arrived = reload(&copy);
        assert_same(&copy, &arrived, "arrived");
    }

    /// Walk to a generated shelter's computer and use Contact Us twice.
    /// Its one destination must be a real entrance with a three-tile reveal,
    /// survive reload and replay, and reject a relocated checkpoint marker.
    #[test]
    fn scenario_shelter_terminal_marks_the_generated_center_once() {
        use crate::mission::InjuryStart;
        use crt_core::community::REFUGEE_MISSION;

        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Lee".into()),
            location: Some("sloc_shelter".into()),
            map_start: true,
            ..Default::default()
        };
        let initial = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            character: Some(&options),
            injury_start: Some(InjuryStart::default()),
            combat: true,
            ranged: true,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let (mut game, at) = walk_to_computer(Session::new(initial.clone()));
        game.open_panel(PANEL.id).unwrap();
        let contact = command(&game, at, "emerg_ref_center");
        game.pick(PANEL.id, contact, super::super::panels::SELECT)
            .unwrap();
        assert_eq!(game.mission.world.scenario_marker(REFUGEE_MISSION), None);
        game.pick(PANEL.id, contact, '.').unwrap();
        let world = &game.mission.world;
        let mission = world.refuge_mission().unwrap().clone();
        let target @ [x, y, z] = mission.target.unwrap();
        assert_eq!(z, 0);
        assert_eq!(world.refugee_center_region(), None);
        assert_eq!(mission.completed_at, None);
        assert_eq!(world.scenario_marker(REFUGEE_MISSION), Some(target));
        assert!(world.scenario_mission_at(target));
        assert!(world
            .scenario_terrain(target)
            .unwrap()
            .starts_with("refctr_S3e_"));
        assert!(world.scenario_mission_reveals([x + 3, y, 0]));
        assert!(!world.scenario_mission_reveals([x + 4, y, 0]));
        assert!(!world.scenario_mission_reveals([x, y, -1]));
        check_frames(&game, |lang| {
            vec![lang
                .text("피난민 센터를 찾았습니다!", "REFUGEE CENTER FOUND!")
                .to_owned()]
        });
        game.cancel();
        let mut loaded = reload(&game);
        assert_same(&game, &loaded, "generated center");
        assert_eq!(
            loaded.mission.world.scenario_marker(REFUGEE_MISSION),
            Some(target)
        );
        loaded.open_panel(PANEL.id).unwrap();
        loaded.pick(PANEL.id, contact, '.').unwrap();
        assert_eq!(loaded.mission.world.refuge_mission(), Some(&mission));
        loaded.cancel();
        let mut replayed = Session::new(initial);
        replayed.replay(loaded.commands()).unwrap();
        assert_same(&loaded, &replayed, "repeated contact");

        let mut forged: serde_json::Value = serde_json::from_slice(&encode(&game)).unwrap();
        forged["game"]["state"]["world"]["community"]["refuge"]["target"][0] = json!(x + 1);
        let bytes = checkpoint::signed(forged).unwrap();
        let err = checkpoint::decode_with_maps(&bytes, data, maps)
            .err()
            .unwrap();
        assert!(
            format!("{err:#}").contains("changed refugee center destination"),
            "{err:#}"
        );
    }

    /// Dangerous commands require 'y' and reject '.', even when choose is
    /// called directly without an open confirmation prompt.
    #[test]
    fn dangerous_command_requires_y_and_rejects_dot() {
        use crt_core::{character::CharacterProfile, Calendar, World};
        let (data, maps) = checkout();
        let map = maps.build_start(data, "silo_finale", 42).unwrap();
        let at = map
            .map
            .annotations()
            .find(|entry| matches!(&entry.note, Note::Console(_)))
            .expect("silo console")
            .position;
        let beside = Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find(|&p| map.map.standing_cost(p).is_some())
            .expect("floor beside console");
        let mut world = World::from_frontier(map, 42, beside).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        let survivor = Survivor::new(data);
        world.set_survivor(survivor).unwrap();
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("computer".into(), 10);
        world.enable_training(&profile).unwrap();
        world.enable_injuries().unwrap();
        world.seed_combat(42);
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_lifecycle(42).unwrap();
        let (mut game, _) = self::game(CampaignRules::default());
        game.mission.world = world;
        let direction = Direction::ALL
            .into_iter()
            .position(|d| game.mission.world.player().neighbor(d) == Some(at))
            .unwrap();
        let login = row(direction, LOGIN);
        game.open_panel(PANEL.id).unwrap();
        assert!(game.pick(PANEL.id, login, 'y').is_err());
        game.pick(PANEL.id, login, '.').unwrap();
        let disarm = command(&game, at, "miss_disarm");
        assert!(game.pick(PANEL.id, disarm, '.').is_err());
        assert!(game.mission.world.terminal(at).is_some());
        game.pick(PANEL.id, disarm, 'y').unwrap();
        assert!(game.mission.world.terminal(at).is_none());
    }

    /// A campaign that begins in a laboratory, walked to a terminal with a
    /// secured login. Also the square of that terminal.
    fn secured() -> (Session<'static>, Point) {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            scenario: "lab_chal".into(),
            location: Some("sloc_lab_random".into()),
            freeform: true,
            ..Default::default()
        };
        for seed in 1..40 {
            let start = Start {
                campaign: true,
                seed: Some(seed),
                survivor: Some(Survivor::new(data)),
                character: Some(&options),
                ..Default::default()
            };
            let mut game = Session::new(start.build(data, Some(maps)).unwrap());
            let world = &game.mission.world;
            let found = world
                .map()
                .annotations()
                .filter(|entry| matches!(&entry.note, Note::Console(c) if c.security > 0))
                .flat_map(|entry| {
                    let at = entry.position;
                    Direction::ALL
                        .into_iter()
                        .filter_map(move |d| Some((at, at.neighbor(d)?)))
                })
                .filter_map(|(at, beside)| Some((at, world.walking_route(beside)?)))
                .min_by_key(|(_, route)| route.steps.len());
            let Some((terminal, route)) = found else {
                continue;
            };
            let walked = route
                .steps
                .into_iter()
                .all(|direction| game.key(step_key(direction)).is_ok());
            let login = game.mission.world.terminal(terminal);
            let login = login.and_then(|view| view.login);
            // Under the cover rules a turret behind glass shoots through it
            // and can kill the survivor during the login attempt.
            let threatened = game.mission.world.monsters().iter().any(|m| {
                m.kind.id().starts_with("mon_turret") && game.mission.world.can_see(m.position)
            });
            if walked && !threatened && login.is_some_and(|login| login.block.is_none()) {
                return (game, terminal);
            }
        }
        panic!("no laboratory with a secured terminal to walk to");
    }

    /// The login row says the price of the attempt and whether it can pass.
    /// Enter on it from another process tries, the recorded choice replays to
    /// the same game, and a save keeps the result.
    #[test]
    fn a_secured_login_is_tried_from_the_list_saved_and_replayed() {
        let (mut game, at) = secured();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "terminal"}),
            &mut game,
        );
        let direction = Direction::ALL
            .into_iter()
            .position(|d| game.mission.world.player().neighbor(d) == Some(at))
            .unwrap();
        let login = row(direction, LOGIN);
        let view = game.mission.world.terminal(at).unwrap();
        let attempt = view.login.unwrap();
        let time = game.mission.world.elapsed_cost(attempt.cost);
        check_frames(&game, |language| {
            let time = crate::view::seconds(time.into());
            let text = language
                .text(
                    &format!("보안 우회 ({time}초)"),
                    &format!("Bypass security ({time} s)"),
                )
                .to_owned();
            vec![text]
        });
        let before = game.mission.world.elapsed_moves();
        assert!(game.pick(PANEL.id, login, 'y').is_err());
        assert_eq!(game.mission.world.elapsed_moves(), before);
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "terminal", "row": login, "action": "."}),
            &mut game,
        );
        assert_eq!(game.mission.world.elapsed_moves(), before + u64::from(time));
        // The list is still there, open or locked, and the row is gone.
        assert!(game
            .mission
            .world
            .terminal(at)
            .map_or(true, |v| v.login.is_none()));

        let copy = reload(&game);
        assert_same(&game, &copy, "saved after the attempt");
        let record = format!("{{terminal:{login}:.}}");
        assert!(game.commands().ends_with(&record));
        let (mut replayed, _) = secured();
        replayed.replay(&record).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &replayed, "replayed");
    }

    /// A web game has no translation files. Its computer and every sign and
    /// wall of the shelter must be Korean from the built-in table, with the
    /// same names in place of the tags, and the map keeps the English text.
    #[test]
    fn a_shelter_computer_and_the_writing_around_it_are_korean() {
        let korean = Tongue::bundled_korean();
        let hangul = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));
        let (mut game, at) = game(CampaignRules::default());
        let row = command(&game, at, "emerg_mess");
        game.open_panel(PANEL.id).unwrap();
        game.pick(PANEL.id, row, '.').unwrap();
        let list = current(&game, korean).unwrap();
        assert!(list.rows[0].cells[0].contains("비상 대피소 컴퓨터"));
        for row in &list.rows {
            let words = row.cells[0].chars().any(char::is_alphabetic);
            assert!(!words || hangul(&row.cells[0]), "{:?}", row.cells);
        }
        let mut seen = 0;
        for entry in game.mission.world.map().annotations() {
            let (Note::Sign(text) | Note::Graffiti(text)) = &entry.note else {
                continue;
            };
            seen += 1;
            assert_eq!(Language::En.writing(text), text.read(None));
            let shown = korean.writing(text);
            assert!(hangul(&shown), "{shown}");
            assert!(!shown.contains(['<', '>']), "{shown}");
        }
        assert!(seen > 0, "a vandalized shelter has graffiti");
    }

    /// The list exists only beside a terminal and only with the rules of this
    /// release: a campaign of 0.209.0 has none, not even for a replay.
    #[test]
    fn there_is_no_list_elsewhere_or_in_an_earlier_campaign() {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let away = Session::new(start.build(data, Some(maps)).unwrap());
        assert!(away.mission.world.terminals().is_empty());
        assert!(away.lists().all(|def| def.id != PANEL.id));

        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let (mut game, _) = game(older);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
        assert!(game
            .replay(&format!("{{terminal:{}:.}}", row(0, 0)))
            .is_err());
        assert_same(&game, &reload(&game), "older");
    }

    /// What: after a terminal login row disappears, selection stays `NO_ROW`
    /// so stale Enter refuses without running a command, while the first Down
    /// (including after save/reload) lands on the first enabled command rather
    /// than the disabled title. Why: #467 forced an extra Down past the title.
    /// How: log in to `secured()`, check `NO_ROW` and stale Enter, reload,
    /// press `'j'`, and verify the selected row is enabled (or falls back when
    /// none is enabled).
    #[test]
    fn after_login_first_down_skips_disabled_title_and_survives_reload() {
        let (mut game, at) = secured();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "terminal"}),
            &mut game,
        );
        let direction = Direction::ALL
            .into_iter()
            .position(|d| game.mission.world.player().neighbor(d) == Some(at))
            .unwrap();
        let login = row(direction, LOGIN);
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "terminal", "row": login, "action": "."}),
            &mut game,
        );
        assert_eq!(
            game.panel().unwrap().row,
            Some(super::super::panels::NO_ROW)
        );
        let before = game.mission.world.elapsed_moves();
        table.refused(
            Command::Choose {
                panel: "terminal".into(),
                row: login,
                action: '.',
            },
            &mut game,
            Refused::Gone,
        );
        assert_eq!(game.mission.world.elapsed_moves(), before);

        let mut reloaded = reload(&game);
        assert_eq!(
            reloaded.panel().unwrap().row,
            Some(super::super::panels::NO_ROW)
        );
        reloaded.key('j').unwrap();
        let list = current(&reloaded, Language::En).unwrap();
        let picked = reloaded.panel().unwrap().row.unwrap();
        let expected = list
            .rows
            .iter()
            .find(|r| r.enabled)
            .or_else(|| list.rows.first())
            .unwrap()
            .id;
        assert_eq!(picked, expected);
    }
}
