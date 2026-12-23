//! The terminal list: the screens of the consoles next to the survivor. The
//! rules are in `world::console` of the core, the rows in `view::console`.
use anyhow::{bail, ensure, Context, Result};
use crt_core::Direction;

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::console::{done, list};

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
/// The header. The next one is kept for the login.
pub(crate) const HEADER: u64 = 512;
pub(crate) const WARNING: u64 = 514;
pub(crate) const PAGE: u64 = 600;

/// The id of the row at `slot` of the terminal in this direction.
pub(crate) fn row(direction: usize, slot: u64) -> u64 {
    1 + direction as u64 * BLOCK + slot
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let row = row.checked_sub(1).context("no such command")?;
    let slot = row % BLOCK;
    ensure!(slot < COMMANDS, "no such command");
    let direction = *Direction::ALL
        .get(usize::try_from(row / BLOCK)?)
        .context("no such direction")?;
    let world = &mut game.mission.world;
    let at = world.player().neighbor(direction).context("no terminal")?;
    let option = u16::try_from(slot)?;
    let view = world.terminal(at).context("no terminal")?;
    let command = view.commands.iter().find(|c| c.option == option);
    let action = command.context("no such command")?.action.to_owned();
    let report = world.run_terminal(at, option)?;
    game.tell(done(report, &action));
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
        view::{snapshot::Snapshot, Language, View},
    };
    use crt_core::{annotations::Note, character::CharacterOptions, Point, Survivor, Wave};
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
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let world = &game.mission.world;
        let terminals = world
            .map()
            .annotations()
            .filter(|entry| matches!(entry.note, Note::Console(_)))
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
                text("비상 안내", "Emergency Message"),
                text("외부 전원 차단", "Disable External Power"),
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
        let blocked = command(&game, at, "emerg_ref_center");
        game.pick(PANEL.id, blocked, super::super::panels::SELECT)
            .unwrap();
        check_frames(&game, |language| {
            let text = language.text(
                "진행 중에 난민 센터 의뢰를 받을 수 없습니다.",
                "The refugee center mission cannot start during play.",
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
}
