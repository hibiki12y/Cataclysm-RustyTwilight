use crt_core::{Action, BnSave, Direction, Survivor, Wave};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{
    checkpoint,
    client::tests::{assert_same, checkout, encode},
    compat,
    controls::panels::SELECT,
    mission::{CampaignRules, Phase, Start},
    view::{panels::current, Language, View},
};

/// A monster id of a removed mod, 60 columns wide.
const LONG: &str = "mon_with_a_very_long_identifier_from_a_mod_that_was_removed_";

/// Use both physical keys and the on-screen action to switch tabs. An
/// empty kill list must not trap its cursor or turn a tab into a game action.
#[test]
fn scenario_scoreboard_tabs_are_free_and_survive_a_save() {
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };
    use crate::controls::panels::tests::reload;
    let mut game = shelter();
    let mut table = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    table.done(
        Command::Panel {
            id: SCOREBOARD.id.into(),
        },
        &mut game,
    );
    let achievements = current(&game, Language::En).unwrap();
    assert_eq!(achievements.title, "[ACHIEVEMENTS]  SCORES  KILLS");
    assert_eq!(achievements.tabs.as_ref().unwrap().active, 0);
    assert!(!achievements.rows.is_empty() || achievements.empty.is_some());
    table.press(Input::Char('t'), &mut game);
    let scores = current(&game, Language::Ko).unwrap();
    assert_eq!(scores.title, "도전과제  [통계]  죽인 목록");
    let tabs = scores.tabs.as_ref().unwrap();
    assert_eq!(tabs.active, 1);
    assert_eq!(tabs.labels, ["도전과제", "통계", "죽인 목록"]);
    assert!(!scores.rows.is_empty());
    table.done(
        scores
            .actions
            .iter()
            .find(|a| a.key == Some('t'))
            .unwrap()
            .pick
            .clone(),
        &mut game,
    );
    let kills = current(&game, Language::En).unwrap();
    assert_eq!(kills.title, "ACHIEVEMENTS  SCORES  [KILLS]");
    assert_eq!(kills.tabs.as_ref().unwrap().active, 2);
    assert!(kills.rows.is_empty());
    assert!(kills.empty.unwrap().contains("haven't killed"));
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "score tabs");
    let mut bad = resumed.panel().unwrap().clone();
    bad.tab = Some(3);
    assert!(resumed.restore_panel(bad).is_err());
    table.press(Input::Char('t'), &mut resumed);
    assert_eq!(
        current(&resumed, Language::En).unwrap().title,
        achievements.title
    );
    table.press(Input::Char('b'), &mut resumed);
    assert_eq!(resumed.panel().unwrap().tab, Some(2));
    table.press(Input::Esc, &mut resumed);
    assert!(resumed.panel().is_none());
    assert_eq!(resumed.mission.world.elapsed_moves(), before);
    assert!(resumed.commands().is_empty());
}

/// Read real imported kills through the common renderer. Count creatures
/// and people together while keeping the scenario-only menu out of imports.
#[test]
fn scoreboard_counts_people_and_monsters_without_changing_legacy_menus() {
    let mut game = imported(json!({"mon_zombie": 2, LONG: 3}));
    assert!(game.open_panel(SCOREBOARD.id).is_err());
    let menu = crate::controls::PanelMenu {
        tab: Some(2),
        ..Default::default()
    };
    let list = scoreboard(&game, &menu, Language::En);
    assert_eq!(list.rows[0].detail, "KILL COUNT: 6");
    assert!(list.rows.iter().any(|r| r.detail.contains("zombie: 2")));
    assert!(list.rows.iter().any(|r| r.detail == "@ Ann Lee: 1"));
    assert!(list
        .rows
        .iter()
        .any(|r| r.terms.iter().any(|id| id == LONG)));
    assert!(game.open_panel(PANEL.id).is_ok());
}

fn campaign(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// A survivor of BN with these kills, one person and three days behind him.
fn imported(kills: Value) -> Session<'static> {
    let (data, maps) = checkout();
    let raw = json!({"turn": 273_900, "calendar_start": 0,
        "kill_tracker": {"kills": kills, "npc_kills": ["Ann Lee"]},
        "player": {"name": "Lin", "str_max": 8, "dex_max": 8, "int_max": 8,
            "per_max": 8, "stamina": 8000}});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut mission = start.prepare(data, Some(maps)).unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save.clone()))
        .unwrap();
    compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    Session::new(mission)
}

/// Choose every row in turn. Nothing may be cut off at the edge, and the whole
/// text of the chosen row must be there.
fn check_frames(game: &mut Session) {
    for language in [Language::Ko, Language::En] {
        let list = current(game, language).unwrap();
        assert_eq!(list.title, language.text("기록", "Statistics"));
        for row in list.rows {
            game.pick(PANEL.id, row.id, SELECT).unwrap();
            let detail = current(game, language)
                .unwrap()
                .rows
                .into_iter()
                .find(|it| it.id == row.id)
                .unwrap()
                .detail;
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
                assert!(
                    packed(&frame).contains(&packed(&detail)),
                    "{detail}\n{frame}"
                );
            }
        }
    }
}

fn details(game: &Session, language: Language) -> Vec<String> {
    let list = current(game, language).unwrap();
    list.rows.into_iter().map(|row| row.detail).collect()
}

/// What: the list of a new campaign after two steps. Why: BN does not count
/// an ordinary step, and reading is free. How: open it, read both languages
/// and compare the history.
#[test]
fn the_list_ignores_ordinary_steps_and_costs_nothing() {
    let mut game = campaign(CampaignRules::default());
    for direction in [Direction::West, Direction::East] {
        game.mission.world.apply(Action::Step(direction));
    }
    let before = game.mission.world.elapsed_moves();
    let history = game.commands().to_owned();
    game.open_panel(PANEL.id).unwrap();
    let shown = details(&game, Language::En);
    for text in [
        "Monsters killed: 0",
        "Squares moved: 0",
        "Walked: 0",
        "Ran: 0",
        "Lowest level: 0",
        "You haven't killed any monsters yet!",
    ] {
        assert!(shown.iter().any(|it| it == text), "{text}: {shown:?}");
    }
    assert!(details(&game, Language::Ko)
        .iter()
        .any(|it| it == "이동한 칸: 0"));
    assert!(current(&game, Language::En).unwrap().actions.is_empty());
    check_frames(&mut game);
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), history);
}

/// What: an imported survivor with a huge count, an unknown monster with a long
/// id and a person. Why: the widest rows, and the numbers must survive a save.
/// How: import, read every row, save and load, and read after the end.
#[test]
fn imported_kills_fit_the_screen_and_survive_a_save() {
    let mut game = imported(json!({"mon_zombie": 100_000_000_000_u64, LONG: 3}));
    game.open_panel(PANEL.id).unwrap();
    let shown = details(&game, Language::En);
    for text in [
        "Time survived: 3d 4h 5m".to_owned(),
        "Monsters killed: 100000000003".into(),
        "zombie: 100000000000".into(),
        format!("{LONG}: 3"),
        "Ann Lee (person): 1".into(),
    ] {
        assert!(shown.contains(&text), "{text}: {shown:?}");
    }
    let korean = details(&game, Language::Ko);
    assert!(korean.iter().any(|it| it == "생존 시간: 3일 4시간 5분"));
    assert!(korean.iter().any(|it| it == "Ann Lee (사람): 1"));
    check_frames(&mut game);
    let (data, maps) = checkout();
    let copy = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    assert_same(&game, &copy, "with the imported counts");
    game.mission.phase = Phase::Dead;
    assert!(game.lists().any(|def| def.id == PANEL.id));
    assert_eq!(details(&game, Language::En), shown);
}

/// What: a campaign of 0.209.0. Why: it must play as before. How: walk and look
/// for the list.
#[test]
fn an_earlier_campaign_has_no_statistics() {
    let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let mut game = campaign(older);
    game.mission.world.apply(Action::Step(Direction::West));
    assert!(game.mission.world.statistics().is_none());
    assert!(game.lists().all(|def| def.id != PANEL.id));
    assert!(game.open_panel(PANEL.id).is_err());
}
