//! A text screen as data. The builders in this module's siblings write one
//! string with colour codes. `Screen::parse` is the only place that reads
//! those codes, and every client draws the result, so no client can show
//! anything that is missing from the data.
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use super::{fit_name, panels, View};
use crate::{
    client::Command,
    controls::{Mode, Session, VehicleInput},
};

/// Letters that share their colours. A missing colour is the default one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Span {
    pub text: String,
    /// Index into the xterm palette of 256 colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<u8>,
}

pub(crate) type Line = Vec<Span>;

/// The letters of a line without its colours.
pub(crate) fn plain(line: &[Span]) -> String {
    line.iter().map(|span| span.text.as_str()).collect()
}

/// The columns of one painted line. Its colour codes take none.
pub(super) fn painted_width(raw: &str) -> usize {
    let (lines, _) = spans(raw);
    lines.iter().map(|line| plain(line).width()).sum()
}

/// Remove ANSI colour codes from a painted line.
pub(super) fn strip_color(raw: &str) -> String {
    let (lines, _) = spans(raw);
    lines.iter().map(|line| plain(line)).collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Row {
    pub line: Line,
    pub selected: bool,
    /// What to send back when the player chooses the row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick: Option<Command>,
}

/// One text screen by name, not by row number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Screen {
    pub cols: u16,
    pub rows: u16,
    pub title: Line,
    /// The start menu of a Lua mod has a title and rows, and nothing else.
    pub objective: Option<Line>,
    pub notice: Option<Line>,
    pub body: Vec<Row>,
}

/// The map is visible. All other screens replace it with text.
pub(crate) fn map_mode(game: &Session) -> bool {
    !game.start_menu_visible()
        && game.stair_push.is_none()
        && game.theft.is_none()
        && matches!(
            game.mode,
            Mode::Move | Mode::Aim | Mode::Open | Mode::Close | Mode::Reach
        )
        || game.map_cursor().is_some()
}

/// The screen has a free cursor that K and J move. In a text field, on the
/// map, on the vehicle drive screen and in a direction prompt the same
/// letters are text or actions.
/// Variant of [`scrollable`] that reuses a precomputed panel row presence flag.
pub(crate) fn scrollable_with(game: &Session, panel_has_rows: bool) -> bool {
    if game.editing() || game.confirming_npc_action() {
        return false;
    }
    if game.mode.item_list() {
        return game.menu.power.is_none()
            && !game.menu.aiming
            && !game.menu.deploying
            && !game.menu.confirm_meal;
    }
    match game.mode {
        Mode::Character => true,
        Mode::Homestead => !game.homestead.placing(),
        Mode::Crafting => game.mission.world.current_craft().is_none(),
        Mode::Powers | Mode::Tactics => true,
        Mode::Community => !game.community.field,
        Mode::Vehicle => game.vehicle.input != VehicleInput::Drive,
        Mode::Panel => game.map_cursor().is_none() && panel_has_rows,
        _ => false,
    }
}

pub(crate) fn scrollable(game: &Session) -> bool {
    let has_rows = game.mode == Mode::Panel
        && game.map_cursor().is_none()
        && !panels::visible(game).is_empty();
    scrollable_with(game, has_rows)
}

/// Only the contiguous numbered list containing the selected cursor can
/// receive clicks. Numeric detail lines and shortcut hints are not actions.
fn row_delta(lines: &[String], row: usize, items: bool) -> Option<i32> {
    let selected = lines.iter().position(|line| line.starts_with("  > "))?;
    for line in &lines[row.min(selected)..=row.max(selected)] {
        let entry = line
            .strip_prefix("  > ")
            .or_else(|| line.strip_prefix("    "))?
            .trim_start();
        let number = if items {
            entry.strip_prefix('#')?
        } else {
            entry
        };
        number
            .split_ascii_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
    }
    Some(row as i32 - selected as i32)
}

/// A row that starts with one letter or digit sends that key, provided that
/// the open menu knows it.
fn row_key(game: &Session, line: &str) -> Option<char> {
    let word = line
        .trim_start()
        .trim_start_matches('>')
        .split_ascii_whitespace()
        .next()?;
    let mut chars = word.chars();
    let key = chars.next().filter(|_| chars.next().is_none())?;
    match game.mode {
        _ if game.start_menu_visible() => key.is_ascii_digit(),
        Mode::Rest if game.alarm_menu => {
            key.is_ascii_digit() || key == crate::controls::alarm::CANCEL
        }
        Mode::Rest => game.wait_moves(key).is_some(),
        Mode::Treat => matches!(key, '1'..='6'),
        _ => false,
    }
    .then_some(key)
}

fn body(lines: Vec<Line>, game: &Session) -> Vec<Row> {
    let map = map_mode(game);
    let texts: Vec<_> = lines.iter().map(|line| plain(line)).collect();
    let pick = |index: usize| {
        if map || game.editing() {
            None
        } else if game.start_menu_visible() || matches!(game.mode, Mode::Rest | Mode::Treat) {
            row_key(game, &texts[index]).map(|key| Command::Key { key })
        } else if game.mode != Mode::Panel && scrollable(game) {
            row_delta(&texts, index, game.mode.item_list()).map(|rows| Command::Scroll { rows })
        } else {
            None
        }
    };
    let marked = |index: usize| !map && texts[index].trim_start().starts_with(['>', '▶']);
    let picks: Vec<_> = (0..lines.len()).map(|i| (marked(i), pick(i))).collect();
    lines
        .into_iter()
        .zip(picks)
        .map(|(line, (selected, pick))| Row {
            line,
            selected,
            pick,
        })
        .collect()
}

/// Marks that change the direction of the letters around them. A terminal
/// could reverse the rest of the row.
pub(super) fn turns(ch: char) -> bool {
    matches!(ch, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Anything that is no letter but changes where or how a row is written.
pub(crate) fn unprintable(ch: char) -> bool {
    ch.is_control() || turns(ch) || matches!(ch, '\u{2028}' | '\u{2029}')
}

/// Read `38;5;N` with an optional `;48;5;M`, or the reset `0`.
fn colors(code: &str) -> Option<(Option<u8>, Option<u8>)> {
    let parts: Vec<_> = code.split(';').collect();
    match parts[..] {
        ["0"] => Some((None, None)),
        ["38", "5", fg] => Some((Some(fg.parse().ok()?), None)),
        ["38", "5", fg, "48", "5", bg] => Some((Some(fg.parse().ok()?), Some(bg.parse().ok()?))),
        _ => None,
    }
}

/// Split a painted text into lines of spans. The second value holds every
/// control sequence that was dropped because it is not one of our colours.
fn spans(raw: &str) -> (Vec<Line>, Vec<String>) {
    let mut lines = vec![Line::new()];
    let mut dropped = Vec::new();
    let mut paint = (None, None);
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            lines.push(Line::new());
        } else if ch == '\x1b' && chars.next_if_eq(&'[').is_some() {
            let mut code = String::new();
            let mut end = None;
            while let Some(c) = chars.next_if(|&c| matches!(c, ' '..='~')) {
                if matches!(c, '@'..='~') {
                    end = Some(c);
                    break;
                }
                code.push(c);
            }
            match colors(&code).filter(|_| end == Some('m')) {
                // A reset inside a painted text returns to the default
                // colour and not to the outer one, as on a terminal.
                Some(next) => paint = next,
                None => dropped.push(format!("[{code}{}", end.map_or("".into(), String::from))),
            }
        } else if unprintable(ch) {
            dropped.push(ch.escape_default().to_string());
        } else {
            let line = lines.last_mut().expect("at least one line");
            match line.last_mut().filter(|span| (span.fg, span.bg) == paint) {
                Some(span) => span.text.push(ch),
                None => line.push(Span {
                    text: ch.into(),
                    fg: paint.0,
                    bg: paint.1,
                }),
            }
        }
    }
    (lines, dropped)
}

impl Screen {
    /// A public campaign chart keeps the original title, objective and notice.
    pub(super) fn with_chart(&self, game: &Session, chart: Vec<String>) -> Self {
        Self {
            body: body(spans(&chart.join("\n")).0, game),
            ..self.clone()
        }
    }

    pub(super) fn parse(raw: &str, game: &Session, (cols, rows): (u16, u16)) -> Self {
        let (lines, dropped) = spans(raw);
        // A released client drops the code. Any test that draws such a
        // screen has to fail instead, because its colour would be lost.
        assert!(!cfg!(test) || dropped.is_empty(), "{dropped:?} in {raw:?}");
        let mut lines = lines.into_iter();
        let title = lines.next().unwrap_or_default();
        let (objective, notice) = if game.start_menu_visible() {
            (None, None)
        } else {
            (lines.next(), lines.next())
        };
        Self {
            cols,
            rows,
            title,
            objective,
            notice,
            body: body(lines.collect(), game),
        }
    }

    /// The terminal text. Without colour it equals the text of the builders.
    pub fn render(&self, color: bool) -> String {
        [
            Some(&self.title),
            self.objective.as_ref(),
            self.notice.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(self.body.iter().map(|row| &row.line))
        .map(|line| {
            if color {
                line.iter().map(Span::escaped).collect()
            } else {
                plain(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
    }
}

impl Span {
    pub(super) fn escaped(&self) -> String {
        let text = &self.text;
        match (self.fg, self.bg) {
            (None, _) => text.clone(),
            (Some(fg), None) => format!("\x1b[38;5;{fg}m{text}\x1b[0m"),
            (Some(fg), Some(bg)) => format!("\x1b[38;5;{fg};48;5;{bg}m{text}\x1b[0m"),
        }
    }
}

impl View {
    pub(crate) fn screen(&self, game: &Session, cols: u16, rows: u16) -> Screen {
        self.question(game, cols, rows)
            .unwrap_or_else(|| self.assemble(game, (cols, rows), true, None))
    }

    fn apply_refusal(&self, screen: &mut Screen, game: &Session, size: (u16, u16)) {
        // One place for every screen, over whatever the notice row showed.
        if let Some(Some(kind)) = game.refused {
            let (tone, text) = self.refusal(kind);
            let painted = self.paint(tone.ink(), fit_name(&text, usize::from(size.0)));
            screen.notice = spans(&painted).0.pop();
            // The Lua start menu has no notice row of its own. Keep the frame
            // within the terminal height if options still fill it.
            if game.start_menu_visible() {
                let used = 1
                    + usize::from(screen.objective.is_some())
                    + usize::from(screen.notice.is_some());
                let room = usize::from(size.1).saturating_sub(used);
                if screen.body.len() > room {
                    screen.body.truncate(room);
                }
            }
        }
    }

    fn assemble(
        &self,
        game: &Session,
        size: (u16, u16),
        draw_map: bool,
        prepared: Option<&panels::PreparedPanel>,
    ) -> Screen {
        if game.mode == Mode::Panel
            && game.map_cursor().is_none()
            && game.stair_push.is_none()
            && !game.start_menu_visible()
        {
            let header = self.frame_header(game, size.0, draw_map).0.join("\n");
            let mut screen = Screen::parse(&header, game, size);
            self.apply_refusal(&mut screen, game, size);
            let mut body = match prepared {
                Some(prepared) => self.list_rows_from(game, prepared.list.as_ref(), size.0, size.1),
                None => self.list_rows(game, size.0, size.1).unwrap_or_default(),
            };
            body.push(panels::plain_row(panels::line(self.list_keys(game), None)));
            screen.body = body;
            return screen;
        }
        let raw = self.frame_content(game, size.0, size.1, draw_map);
        let mut screen = Screen::parse(&raw, game, size);
        self.apply_refusal(&mut screen, game, size);
        // The terminal has no panel for the goals. Its notice row says how to
        // reach the one of now while nothing else needs the row.
        if draw_map && screen.notice.is_none() {
            if let Some(goals) = super::tutorial::GoalPanel::new(game, self.language, false) {
                let advice = goals.advice().replace('\n', " ");
                let text = fit_name(&advice, usize::from(size.0));
                screen.notice = spans(&self.paint(super::AMBER, text)).0.pop();
            }
        }
        screen
    }

    /// Variant that reuses an already-prepared open list from `Snapshot::new`.
    pub(super) fn screen_without_map_with(
        &self,
        game: &Session,
        cols: u16,
        rows: u16,
        prepared: &panels::PreparedPanel,
    ) -> Screen {
        self.assemble(game, (cols, rows), false, Some(prepared))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    /// Both translated lists have the same cursor column. A click may only
    /// target a row in the selected block, never a detail or quantity line.
    #[test]
    fn hit_testing_stops_at_the_list_boundary() {
        let items = rows(&[
            "  소지품",
            "    #73   과일",
            "  > #2   가방",
            "    #101   물",
            "  ────",
            "    #6   세부",
        ]);
        assert_eq!(row_delta(&items, 1, true), Some(-1));
        assert_eq!(row_delta(&items, 3, true), Some(1));
        assert_eq!(row_delta(&items, 5, true), None);
        assert_eq!(row_delta(&items, 0, true), None);
        let recipes = rows(&["  >    8   axe", "       9   board", "  10 units"]);
        assert_eq!(row_delta(&recipes, 1, false), Some(1));
        assert_eq!(row_delta(&recipes, 2, false), None);
    }

    /// Painted texts nest, and a reset inside one ends the outer colour as
    /// well. Every span must keep the colours that a terminal shows.
    #[test]
    fn a_nested_reset_returns_to_the_default_colour() {
        let raw = "\x1b[38;5;209ma\x1b[38;5;81mb\x1b[0mc\x1b[0m\n\
                   \x1b[38;5;203;48;5;88mZ\x1b[0m\n";
        let (lines, dropped) = spans(raw);
        let span = |text: &str, fg, bg| Span {
            text: text.into(),
            fg,
            bg,
        };
        assert_eq!(
            lines,
            [
                vec![
                    span("a", Some(209), None),
                    span("b", Some(81), None),
                    span("c", None, None)
                ],
                vec![span("Z", Some(203), Some(88))],
                vec![],
            ]
        );
        assert!(dropped.is_empty());
    }

    /// A name from a mod can contain anything. Cursor movement, a window
    /// title, a colour outside the palette and an unfinished code must not
    /// reach a client, and the letters around them must stay.
    #[test]
    fn foreign_control_codes_are_dropped_and_reported() {
        let raw = "a\x1b[2Jb\x1b]0;c\x07d\x1b[38;5;256me\tf\rg\u{9b}h\x1b[38";
        let (lines, dropped) = spans(raw);
        assert_eq!(plain(&lines[0]), "ab]0;cdefgh");
        assert_eq!(lines[0].len(), 1);
        assert_eq!(dropped.len(), 8, "{dropped:?}");
        assert!(!dropped.concat().chars().any(char::is_control));
    }

    /// The name of a pet or a resident from a BN save can hold marks that
    /// turn the direction of writing. Each kind must go, and joined signs
    /// like an emoji of two parts must stay whole.
    #[test]
    fn marks_of_direction_are_dropped() {
        let marks = "\u{61c}\u{200e}\u{200f}\u{202a}\u{202e}\u{2066}\u{2069}\u{2028}";
        let (lines, dropped) = spans(&format!("a{marks}b🐕\u{200d}🦺"));
        assert_eq!(plain(&lines[0]), "ab🐕\u{200d}🦺");
        assert_eq!(dropped.len(), marks.chars().count());
        assert!(!dropped.concat().chars().any(unprintable));
    }
}
