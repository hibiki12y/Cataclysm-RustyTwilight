use std::io::{self, Write};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::ResetColor;
use crossterm::terminal::{
    self, Clear, ClearType, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue};

use crate::checkpoint::{Autosave, Slot};
use crate::controls::{Mode, Notice, Session, VehicleInput};
use crate::view::{Language, View, MIN_COLS, MIN_ROWS};

/// F1 is a local overlay. Opening, paging or canceling does not touch the
/// session. Only a confirmed selection goes through the normal key handler.
struct Actions {
    contextual: bool,
    entries: Vec<(char, &'static str)>,
    index: usize,
}

impl Actions {
    fn new(language: Language, session: &Session) -> Self {
        let (contextual, mut entries) = language.actions(session);
        if !session.editing()
            && !session.conversation_prompt()
            && matches!(
                session.mode,
                Mode::Community | Mode::Powers | Mode::Tactics | Mode::Homestead
            )
            && !entries.iter().any(|(key, _)| *key == '.')
        {
            entries.push(('.', language.text("실행", "Confirm")));
        }
        Self {
            contextual,
            entries,
            index: 0,
        }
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
        for (i, &(key, name)) in self.entries.iter().enumerate().skip(start).take(page) {
            let key = if key == '\u{8}' {
                '←'
            } else {
                key.to_ascii_uppercase()
            };
            lines.push(format!(
                "  {}   {key}    {name}",
                if i == self.index { '>' } else { ' ' }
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

/// Site directions are keypad inputs. WASD would select wiring, sowing
/// or construction details instead of moving the target cursor.
fn arrow_key(session: &Session, code: KeyCode) -> Option<char> {
    if session.mode == Mode::Carried && code == KeyCode::Left {
        return session.menu.carried_left_arrow();
    }
    // Only vehicle lists use J/K for navigation. On the drive screen K
    // switches every freezer and advances the clock.
    if session.mode == Mode::Vehicle
        && session.vehicle.input == VehicleInput::Drive
        && matches!(code, KeyCode::Up | KeyCode::Down)
    {
        return None;
    }
    let (up, left, down, right) = match session.mode {
        Mode::Community if session.community.field && session.mission.choosing_cat_direction() => {
            ('8', '4', '2', '6')
        }
        Mode::Mobility
            if session.mobility.stash.is_some() || session.mobility.companion.is_some() =>
        {
            ('[', '[', ']', ']')
        }
        Mode::Homestead | Mode::Mobility => ('8', '4', '2', '6'),
        Mode::Tactics | Mode::Community | Mode::Vehicle | Mode::Powers => ('k', '[', 'j', ']'),
        _ => ('w', 'a', 's', 'd'),
    };
    match code {
        KeyCode::Up => Some(up),
        KeyCode::Left => Some(left),
        KeyCode::Down => Some(down),
        KeyCode::Right => Some(right),
        _ => None,
    }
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

pub fn play(
    session: &mut Session,
    view: View,
    slot: &Slot,
    autosave: &mut Autosave,
) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    let mut out = io::stdout().lock();
    execute!(out, EnterAlternateScreen, Hide, DisableLineWrap)?;
    let mut actions: Option<Actions> = None;
    loop {
        let (cols, rows) = terminal::size()?;
        let small = cols < MIN_COLS || rows < MIN_ROWS;
        let frame = if small {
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
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            break;
        }
        if key.code == KeyCode::F(1) && !small {
            actions = if actions.is_some() {
                None
            } else {
                Some(Actions::new(view.language, session))
            };
            continue;
        }
        let ch = if let Some(menu) = &mut actions {
            match key.code {
                KeyCode::Esc => {
                    actions = None;
                    continue;
                }
                KeyCode::Char('q' | 'Q') => break,
                KeyCode::Enter if !small => {
                    let ch = menu.entries[menu.index].0;
                    if !menu.contextual {
                        session.cancel();
                    }
                    actions = None;
                    ch
                }
                code => {
                    menu.navigate(code, rows);
                    continue;
                }
            }
        } else {
            match key.code {
                KeyCode::Char(ch) if session.editing() && !small => ch,
                KeyCode::Char('q' | 'Q') => break,
                KeyCode::Char('p' | 'P') if !small => {
                    session.notice = Some(match slot.save(session) {
                        Ok(()) => Notice::Saved,
                        Err(_) => Notice::SaveFailed,
                    });
                    continue;
                }
                KeyCode::Esc if session.mobility.submenu() || session.stair_push.is_some() => {
                    '\u{1b}'
                }
                KeyCode::Esc if session.start_menu_visible() => '0',
                KeyCode::Esc => {
                    if session.mode == Mode::Move {
                        break;
                    }
                    session.cancel();
                    continue;
                }
                #[cfg(feature = "lua")]
                KeyCode::Enter if session.lua_skill_selection().is_some() => '.',
                KeyCode::Enter
                    if session.mobility.submenu()
                        || session.mode.item_list()
                        || matches!(
                            session.mode,
                            Mode::Aim
                                | Mode::Crafting
                                | Mode::Homestead
                                | Mode::Tactics
                                | Mode::Vehicle
                                | Mode::Powers
                                | Mode::Community
                        ) =>
                {
                    '.'
                }
                KeyCode::Backspace
                    if session.mobility.pet_name.is_some()
                        || session.mobility.stash.is_some()
                        || session.mode.item_list()
                        || matches!(
                            session.mode,
                            Mode::Crafting | Mode::Homestead | Mode::Vehicle | Mode::Powers
                        ) =>
                {
                    '\u{8}'
                }
                _ if session.editing() => continue,
                KeyCode::Char(ch) => ch,
                code => match arrow_key(session, code) {
                    Some(ch) => ch,
                    None => continue,
                },
            }
        };
        if !small {
            // Ignore unmapped keys in live play. Replays report them as input errors.
            if session.key(ch).is_ok() && autosave.after_input(session).is_err() {
                session.notice = Some(Notice::SaveFailed);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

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
                s.key(arrow_key(&s, code).unwrap()).unwrap();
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
        assert_eq!(arrow_key(&s, KeyCode::Left), None);
        assert!(s.mission.world.can_prepare_gas_mask(id));
        s.key('a').unwrap();
        assert!(s.mission.world.gas_mask(id).unwrap().active);
        assert_eq!(s.commands(), format!(";{id}a"));
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        s.replay(&format!(";{id}d")).unwrap();
        assert_eq!(arrow_key(&s, KeyCode::Left), Some('a'));
    }

    /// Open a parked food truck. Vertical arrows must only move the
    /// cooler list cursor, while a deliberate K still powers the freezer.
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
        assert_eq!(arrow_key(&s, KeyCode::Up), None);
        assert_eq!(arrow_key(&s, KeyCode::Down), None);
        assert_eq!(arrow_key(&s, KeyCode::Left), Some('['));
        assert_eq!(arrow_key(&s, KeyCode::Right), Some(']'));
        s.key('j').unwrap();
        s.key(arrow_key(&s, KeyCode::Down).unwrap()).unwrap();
        assert_eq!(s.vehicle.index, 1);
        s.key(arrow_key(&s, KeyCode::Up).unwrap()).unwrap();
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
            assert!(actions.contextual);
            assert_eq!(actions.entries[0].0, 'e');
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
