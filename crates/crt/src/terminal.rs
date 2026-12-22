use std::io::{self, Write};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::ResetColor;
use crossterm::terminal::{
    self, Clear, ClearType, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue};

use crate::client::slots::{Slots, Storage};
use crate::client::{self, keys, Command, Desk, Input, Reply};
use crate::controls::{Mode, Session};
use crate::view::{actions::ActionItem, Language, View, MIN_COLS, MIN_ROWS};

/// F1 is a local overlay. Opening, paging or canceling does not touch the
/// session. Only a confirmed selection sends a command.
struct Actions {
    entries: Vec<ActionItem>,
    index: usize,
}

impl Actions {
    fn new(language: Language, session: &Session) -> Self {
        let mut entries = language.choices(session);
        if !session.editing()
            && !session.conversation_prompt()
            && matches!(
                session.mode,
                Mode::Community | Mode::Powers | Mode::Tactics | Mode::Homestead
            )
            && !entries.iter().any(|item| item.key == Some('.'))
        {
            entries.push(ActionItem {
                key: Some('.'),
                label: language.text("실행", "Confirm").into(),
                pick: Command::Key { key: '.' },
            });
        }
        Self { entries, index: 0 }
    }

    fn page(rows: u16) -> usize {
        usize::from(rows.saturating_sub(6)).max(1)
    }

    fn frame(&self, language: Language, rows: u16) -> String {
        let page = Self::page(rows);
        let start = self.index / page * page;
        let mut lines = vec![
            format!(
                "  F1   {}   {}/{}",
                language.text("행동 선택", "CHOOSE AN ACTION"),
                self.index + 1,
                self.entries.len()
            ),
            String::new(),
        ];
        for (i, item) in self.entries.iter().enumerate().skip(start).take(page) {
            // A list without a key of its own opens from here.
            let key = match item.key {
                Some('\u{8}') => '←',
                Some(key) => key.to_ascii_uppercase(),
                None => ' ',
            };
            lines.push(format!(
                "  {}   {key}    {}",
                if i == self.index { '>' } else { ' ' },
                item.label
            ));
        }
        lines.extend([
            String::new(),
            language
                .text(
                    "  ↑↓ 선택   ←→ 페이지   Enter 실행   Esc 닫기",
                    "  ↑↓ Select   ←→ Page   Enter Choose   Esc Back",
                )
                .into(),
            language
                .text(
                    "  목록을 보는 동안 게임 시간은 멈춥니다.",
                    "  Game time is paused while browsing.",
                )
                .into(),
        ]);
        lines.join("\n")
    }
    fn navigate(&mut self, code: KeyCode, rows: u16) {
        let n = self.entries.len();
        self.index = match code {
            KeyCode::Up => (self.index + n - 1) % n,
            KeyCode::Down => (self.index + 1) % n,
            KeyCode::Left | KeyCode::PageUp => self.index.saturating_sub(Self::page(rows)),
            KeyCode::Right | KeyCode::PageDown => (self.index + Self::page(rows)).min(n - 1),
            KeyCode::Home => 0,
            KeyCode::End => n - 1,
            _ => self.index,
        };
    }
}

/// Physical keys only. Their meaning comes from the shared table in client/keys.rs.
fn input(code: KeyCode) -> Option<Input> {
    Some(match code {
        KeyCode::Char(ch) => Input::Char(ch),
        KeyCode::Up => Input::Up,
        KeyCode::Down => Input::Down,
        KeyCode::Left => Input::Left,
        KeyCode::Right => Input::Right,
        KeyCode::Enter => Input::Enter,
        KeyCode::Esc => Input::Esc,
        KeyCode::Backspace => Input::Backspace,
        _ => return None,
    })
}

fn too_small((cols, rows): (u16, u16)) -> bool {
    cols < MIN_COLS || rows < MIN_ROWS
}

/// What a key asks of the game. None means that it changed the F1 overlay
/// or nothing at all.
fn request(
    key: KeyEvent,
    actions: &mut Option<Actions>,
    session: &Session,
    language: Language,
    size: (u16, u16),
) -> Option<Command> {
    let small = too_small(size);
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Some(Command::Quit {});
    }
    if session.question.is_some() && !small {
        let held = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
        let plain = !key.modifiers.intersects(held);
        return Some(keys::answer(input(key.code).filter(|_| plain)));
    }
    if key.code == KeyCode::F(1) && !small {
        *actions = if actions.is_some() {
            None
        } else {
            Some(Actions::new(language, session)).filter(|menu| !menu.entries.is_empty())
        };
        return None;
    }
    if let Some(menu) = actions {
        return match key.code {
            KeyCode::Esc => {
                *actions = None;
                None
            }
            KeyCode::Char('q' | 'Q') => Some(Command::Quit {}),
            KeyCode::Enter if !small => {
                let cmd = menu.entries[menu.index].pick.clone();
                *actions = None;
                Some(cmd)
            }
            code => {
                menu.navigate(code, size.1);
                None
            }
        };
    }
    if small {
        // The game is hidden. Do not answer a prompt nobody can read.
        return match key.code {
            KeyCode::Char('q' | 'Q') => Some(Command::Quit {}),
            KeyCode::Esc if keys::prompt_exit(session).is_none() => Some(Command::Back {}),
            _ => None,
        };
    }
    input(key.code).map(|key| Command::Press { key })
}

struct Screen;

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            ResetColor,
            EnableLineWrap,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub(crate) fn play<'a>(
    session: &mut Session<'a>,
    view: View,
    storage: &mut Storage<'a, '_>,
) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    let mut out = io::stdout().lock();
    execute!(out, EnterAlternateScreen, Hide, DisableLineWrap)?;
    let mut actions: Option<Actions> = None;
    let mut slots = Slots::new(storage.manual.path);
    let mut walk = None;
    loop {
        let size @ (cols, rows) = terminal::size()?;
        let frame = if too_small(size) {
            format!(
                "{} {MIN_COLS}x{MIN_ROWS}   Q",
                view.language.text("터미널 최소 크기", "Minimum size")
            )
        } else if let Some(menu) = &actions {
            menu.frame(view.language, rows)
        } else {
            view.frame(session, cols, rows)
        };
        queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
        out.write_all(frame.replace('\n', "\r\n").as_bytes())?;
        out.flush()?;

        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        let Some(cmd) = request(key, &mut actions, session, view.language, size) else {
            continue;
        };
        // A refused key shows nothing in live play. Replays report it as an error.
        let desk = Desk {
            slots: &mut slots,
            walk: &mut walk,
            storage: &mut *storage,
        };
        if matches!(client::apply(cmd, session, desk), Reply::Quit) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    /// The session key that a real terminal key stands for, if any.
    fn session_key(session: &Session, code: KeyCode) -> Option<char> {
        match keys::translate(input(code)?, session)? {
            Command::Key { key } => Some(key),
            other => panic!("{code:?} was {other:?}"),
        }
    }

    /// Play real terminal keys. R only asks, Y restarts, and F1 or Ctrl+Y
    /// cancel although the game knows no such keys. The last entry of the F1
    /// list asks as well. While the window is too small to show the question,
    /// Y does nothing and Esc cancels.
    #[test]
    fn r_and_the_action_list_ask_before_a_restart() {
        use crate::client::tests::{campaign, encode, Table};
        const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
        let mut game = campaign(crate::mission::CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let mut menu = None;
        let fresh = encode(&game);
        table.type_keys("a5", &mut game);
        let played = encode(&game);
        let mut press = |game: &mut Session<'static>, code, held, size| {
            let key = KeyEvent::new(code, held);
            if let Some(cmd) = request(key, &mut menu, game, Language::Ko, size) {
                table.done(cmd, game);
            }
            assert!(game.question.is_none() || menu.is_none());
            game.question.is_some()
        };
        let none = KeyModifiers::NONE;
        for (code, held) in [
            (KeyCode::F(1), none),
            (KeyCode::Tab, none),
            (KeyCode::Char('y'), KeyModifiers::CONTROL),
            (KeyCode::Char('q'), none),
            (KeyCode::Char('r'), none),
            (KeyCode::Enter, none),
        ] {
            assert!(press(&mut game, KeyCode::Char('r'), none, SIZE));
            assert!(!press(&mut game, code, held, SIZE), "{code:?}");
            assert!(encode(&game) == played, "{code:?}");
        }
        assert!(press(&mut game, KeyCode::Char('R'), none, SIZE));
        assert!(press(&mut game, KeyCode::Char('y'), none, (40, 10)));
        assert!(!press(&mut game, KeyCode::Esc, none, (40, 10)));
        assert!(encode(&game) == played);
        for answer in ['n', 'Y'] {
            for code in [KeyCode::F(1), KeyCode::End] {
                assert!(!press(&mut game, code, none, SIZE));
            }
            assert!(press(&mut game, KeyCode::Enter, none, SIZE));
            assert!(encode(&game) == played);
            assert!(!press(&mut game, KeyCode::Char(answer), none, SIZE));
        }
        assert!(encode(&game) == fresh);
    }

    /// Navigate both trap modes via actual terminal key translation.
    /// Only the target changes, even on imported maps with power grids.
    #[test]
    fn arrows_move_the_trap_target_without_switching_tasks() {
        use crate::controls::HomesteadInput;
        use crt_core::Direction;
        let mut s = crate::tests::traps::imported("tr_nailboard", 8);
        s.key('|').unwrap();
        for (task, input) in [('o', HomesteadInput::Deploy), ('y', HomesteadInput::Disarm)] {
            s.key(task).unwrap();
            for (code, dir) in [
                (KeyCode::Down, Direction::South),
                (KeyCode::Left, Direction::West),
                (KeyCode::Up, Direction::North),
                (KeyCode::Right, Direction::East),
            ] {
                s.key(session_key(&s, code).unwrap()).unwrap();
                assert_eq!(s.homestead.input, input);
                assert_eq!(s.homestead.target, dir);
                assert!(s.homestead.valid(&s.mission, s.mode));
            }
        }
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        assert!(s.commands().is_empty());
    }

    /// Only an explicit A may prepare the selected mask. Left still
    /// means west when choosing a drop square for that same item.
    #[test]
    fn carried_left_arrow_does_not_prepare_the_mask() {
        let mut s = crate::tests::traps::imported_hazards(None, 0, 8);
        let world = &mut s.mission.world;
        let kind = world.map().catalog().item_kind("mask_gas").unwrap();
        let id = world.give_starting_item(kind).unwrap();
        s.replay(&format!(";{id}")).unwrap();
        assert_eq!(session_key(&s, KeyCode::Left), None);
        assert!(s.mission.world.can_prepare_gas_mask(id));
        s.key('a').unwrap();
        assert!(s.mission.world.gas_mask(id).unwrap().active);
        assert_eq!(s.commands(), format!(";{id}a"));
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        s.replay(&format!(";{id}d")).unwrap();
        assert_eq!(session_key(&s, KeyCode::Left), Some('a'));
    }

    /// Open a parked food truck. All four arrows are driving keys, which a
    /// survivor outside cannot use: no time passes and the power stays as it
    /// was. In the cooler list the vertical arrows still move the cursor,
    /// and a deliberate K still powers the freezer.
    #[test]
    fn vehicle_arrows_do_not_toggle_the_freezer() {
        let mut s = crate::tests::traps::imported_hazards(None, 0, 8);
        let mut origin = s.mission.world.player();
        origin.x += 4;
        origin.y += 2;
        let id = s
            .mission
            .world
            .spawn_vehicle("food_truck", origin, crt_core::Direction::East, 50)
            .unwrap();
        s.key('$').unwrap();
        let parked = s.mission.world.vehicle(id).unwrap().clone();
        for (code, key) in [
            (KeyCode::Up, 'w'),
            (KeyCode::Left, 'a'),
            (KeyCode::Down, 's'),
            (KeyCode::Right, 'd'),
        ] {
            assert_eq!(session_key(&s, code), Some(key));
            assert!(s.key(key).is_err());
            assert_eq!(s.mode, Mode::Vehicle);
            assert_eq!(s.mission.world.elapsed_moves(), 0);
            assert_eq!(s.mission.world.vehicle(id).unwrap(), &parked);
        }
        s.key('j').unwrap();
        s.key(session_key(&s, KeyCode::Down).unwrap()).unwrap();
        assert_eq!(s.vehicle.index, 1);
        s.key(session_key(&s, KeyCode::Up).unwrap()).unwrap();
        assert_eq!(s.vehicle.index, 0);
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        assert!(s.commands().is_empty());
        s.replay("gk").unwrap();
        assert_eq!(s.commands(), "$k");
        assert_eq!(s.mission.world.elapsed_moves(), 100);
        assert_eq!(s.mission.world.vehicle(id).unwrap().cooling_parts.len(), 1);
    }

    /// Opening and paging the terminal chooser must fit the minimum screen
    /// in Korean and English without adding commands to the live session.
    #[test]
    fn action_chooser_is_free_and_uses_the_current_mode() {
        let data = crate::tests::catalog();
        let mut session = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        session.key(';').unwrap();
        for language in [Language::Ko, Language::En] {
            let mut actions = Actions::new(language, &session);
            assert_eq!(actions.entries[0].key, Some('e'));
            assert_eq!(actions.entries[0].pick, Command::Key { key: 'e' });
            actions.navigate(KeyCode::Up, MIN_ROWS);
            assert_eq!(actions.index, actions.entries.len() - 1);
            actions.navigate(KeyCode::Down, MIN_ROWS);
            assert_eq!(actions.index, 0);
            for code in [KeyCode::PageDown, KeyCode::Home, KeyCode::End] {
                actions.navigate(code, MIN_ROWS);
                let frame = actions.frame(language, MIN_ROWS);
                assert!(frame.lines().count() <= usize::from(MIN_ROWS));
                assert!(frame
                    .lines()
                    .all(|line| line.width() <= usize::from(MIN_COLS)));
                assert!(frame.contains(language.text("행동 선택", "CHOOSE AN ACTION")));
            }
        }
        assert_eq!(session.mission.world.elapsed_moves(), 0);
        assert!(session.commands().is_empty());
    }
}
