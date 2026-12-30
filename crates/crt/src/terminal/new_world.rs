//! The pages of a new world in the terminal, before the game loads its data.

use super::*;
use crate::worldgen::{Pages, Step};

/// Show the pages until the player starts the world. False if they gave it
/// up or the terminal is lost.
pub(crate) fn create(pages: &mut Pages, languages: Languages, color: bool) -> io::Result<bool> {
    let mut tongues = Tongues::new(languages, pages.language());
    match interact(pages, &mut tongues, color) {
        Err(_) if !io::stdin().is_terminal() => Ok(false),
        ended => ended,
    }
}

fn interact(pages: &mut Pages, tongues: &mut Tongues, color: bool) -> io::Result<bool> {
    let _screen = Screen::open()?;
    let watch = watch_terminal()?;
    let mut out = io::stdout().lock();
    execute!(out, EnterAlternateScreen, Hide, DisableLineWrap)?;
    loop {
        let size @ (cols, rows) = terminal::size()?;
        let small = too_small(size);
        let frame = if small {
            size_hint(pages.language())
        } else {
            pages.draw(cols.into(), rows.into()).text(color)
        };
        queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
        out.write_all(frame.replace('\n', "\r\n").as_bytes())?;
        out.flush()?;
        let Some(event) = next_event(&watch.lost)? else {
            return Ok(false);
        };
        let Event::Key(key) = event else {
            continue;
        };
        let combined = KeyModifiers::CONTROL | KeyModifiers::ALT;
        if key.kind == KeyEventKind::Release || key.modifiers.intersects(combined) {
            continue;
        }
        if small {
            if matches!(key.code, KeyCode::Char('q' | 'Q')) {
                return Ok(false);
            }
        } else if key.code == KeyCode::F(2) {
            pages.set_language(tongues.after(pages.language()));
        } else {
            match pages.press(key.code) {
                Step::Stay => {}
                Step::Quit => return Ok(false),
                Step::Done => return Ok(true),
            }
        }
    }
}
