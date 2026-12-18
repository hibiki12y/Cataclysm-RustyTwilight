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
use crate::controls::{Mode, Notice, Session};
use crate::view::{View, MIN_COLS, MIN_ROWS};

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
    loop {
        let (cols, rows) = terminal::size()?;
        let small = cols < MIN_COLS || rows < MIN_ROWS;
        let frame = if small {
            format!(
                "{} {MIN_COLS}x{MIN_ROWS}   Q",
                view.language.text("터미널 최소 크기", "Minimum size")
            )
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
        let ch = match key.code {
            KeyCode::Char(ch) if session.editing() && !small => ch,
            KeyCode::Char('q' | 'Q') => break,
            KeyCode::Char('p' | 'P') if !small => {
                session.notice = Some(match slot.save(session) {
                    Ok(()) => Notice::Saved,
                    Err(_) => Notice::SaveFailed,
                });
                continue;
            }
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
                if session.mode.item_list()
                    || matches!(
                        session.mode,
                        Mode::Aim
                            | Mode::Crafting
                            | Mode::Homestead
                            | Mode::Vehicle
                            | Mode::Powers
                            | Mode::Community
                            | Mode::Tactics
                    ) =>
            {
                '.'
            }
            KeyCode::Backspace
                if session.mode.item_list()
                    || matches!(
                        session.mode,
                        Mode::Crafting | Mode::Homestead | Mode::Vehicle | Mode::Powers
                    ) =>
            {
                '\u{8}'
            }
            _ if session.editing() => continue,
            KeyCode::Up
                if matches!(
                    session.mode,
                    Mode::Community | Mode::Tactics | Mode::Vehicle | Mode::Powers
                ) =>
            {
                'k'
            }
            KeyCode::Down
                if matches!(
                    session.mode,
                    Mode::Community | Mode::Tactics | Mode::Vehicle | Mode::Powers
                ) =>
            {
                'j'
            }
            KeyCode::Left
                if matches!(
                    session.mode,
                    Mode::Community | Mode::Tactics | Mode::Vehicle | Mode::Powers
                ) =>
            {
                '['
            }
            KeyCode::Right
                if matches!(
                    session.mode,
                    Mode::Community | Mode::Tactics | Mode::Vehicle | Mode::Powers
                ) =>
            {
                ']'
            }
            KeyCode::Up if session.mode == Mode::Mobility => '8',
            KeyCode::Left if session.mode == Mode::Mobility => '4',
            KeyCode::Down if session.mode == Mode::Mobility => '2',
            KeyCode::Right if session.mode == Mode::Mobility => '6',
            KeyCode::Up => 'w',
            KeyCode::Left => 'a',
            KeyCode::Down => 's',
            KeyCode::Right => 'd',
            KeyCode::Char(ch) => ch,
            _ => continue,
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
