//! A screen of coloured cells for the pages of a new world. BN prints parts
//! of a window over each other, so a text can end in a border or a box.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A colour of BN by its name, in the 256 colours of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink {
    fg: u8,
    /// BN's `hilite`, for the chosen thing.
    bright: bool,
}

const fn ink(fg: u8) -> Ink {
    Ink { fg, bright: false }
}

pub const WHITE: Ink = ink(255);
pub const LIGHT_GRAY: Ink = ink(250);
pub const DARK_GRAY: Ink = ink(242);
pub const RED: Ink = ink(160);
pub const LIGHT_RED: Ink = ink(203);
pub const LIGHT_GREEN: Ink = ink(83);
pub const YELLOW: Ink = ink(220);
pub const CYAN: Ink = ink(44);
pub const LIGHT_BLUE: Ink = ink(75);
pub const MAGENTA: Ink = ink(170);
/// The background of a chosen thing.
const HILITE: u8 = 19;

impl Ink {
    pub fn hilite(self) -> Self {
        Self {
            bright: true,
            ..self
        }
    }
}

/// None is the right half of a wide character.
type Cell = Option<(char, Ink)>;
const EMPTY: Cell = Some((' ', LIGHT_GRAY));

/// Text in several colours that belongs together.
pub type Spans = Vec<(String, Ink)>;

pub struct Canvas {
    rows: Vec<Vec<Cell>>,
}

impl Canvas {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            rows: vec![vec![EMPTY; cols]; rows],
        }
    }

    pub fn width(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }

    fn set(row: &mut [Cell], x: usize, cell: Cell) {
        // Half of a wide character cannot stay.
        if row[x].is_none() && x > 0 {
            row[x - 1] = EMPTY;
        }
        if row.get(x + 1).is_some_and(Option::is_none) {
            row[x + 1] = EMPTY;
        }
        row[x] = cell;
    }

    /// Print from `x` to at most `end`, and return the next free column.
    pub fn print(&mut self, (x, y): (usize, usize), end: usize, text: &str, ink: Ink) -> usize {
        let end = end.min(self.width());
        let Some(row) = self.rows.get_mut(y) else {
            return x;
        };
        let mut x = x;
        for ch in text.chars() {
            let width = ch.width().unwrap_or(0);
            if width == 0 {
                continue;
            }
            if x + width > end {
                break;
            }
            Self::set(row, x, Some((ch, ink)));
            if width == 2 {
                Self::set(row, x + 1, EMPTY);
                row[x + 1] = None;
            }
            x += width;
        }
        x
    }

    /// Print a text that ends with … if there is no room for all of it.
    pub fn trim(&mut self, at: (usize, usize), end: usize, text: &str, ink: Ink) -> usize {
        let text = crate::view::fit_name(text, end.saturating_sub(at.0));
        self.print(at, end, &text, ink)
    }

    pub fn spans(&mut self, (x, y): (usize, usize), end: usize, spans: &Spans) -> usize {
        spans
            .iter()
            .fold(x, |x, (text, ink)| self.print((x, y), end, text, *ink))
    }

    pub fn center(&mut self, y: usize, (start, end): (usize, usize), text: &str, ink: Ink) {
        let room = end.saturating_sub(start);
        let x = start + room.saturating_sub(text.width()) / 2;
        self.print((x, y), end, text, ink);
    }

    pub fn across(&mut self, y: usize, (start, end): (usize, usize)) {
        for x in start..end.min(self.width()) {
            self.print((x, y), end, "─", LIGHT_GRAY);
        }
    }

    pub fn down(&mut self, x: usize, (start, end): (usize, usize)) {
        for y in start..end.min(self.height()) {
            self.print((x, y), x + 1, "│", LIGHT_GRAY);
        }
    }

    /// An empty box with a border.
    pub fn frame(&mut self, (x, y): (usize, usize), (width, height): (usize, usize)) {
        let (right, bottom) = (x + width - 1, y + height - 1);
        let blank = " ".repeat(width);
        for row in y..=bottom {
            self.print((x, row), right + 1, &blank, LIGHT_GRAY);
        }
        self.across(y, (x, right));
        self.across(bottom, (x, right));
        self.down(x, (y, bottom));
        self.down(right, (y, bottom));
        for (x, y, corner) in [
            (x, y, "┌"),
            (right, y, "┐"),
            (x, bottom, "└"),
            (right, bottom, "┘"),
        ] {
            self.print((x, y), x + 1, corner, LIGHT_GRAY);
        }
    }

    /// One line of text for each row, with the colours of a terminal.
    pub fn text(&self, color: bool) -> String {
        let line = |row: &Vec<Cell>| {
            let last = row.iter().rposition(|cell| match cell {
                Some((ch, ink)) => *ch != ' ' || ink.bright,
                None => true,
            });
            let cells = row[..last.map_or(0, |last| last + 1)].iter().flatten();
            let mut line = String::new();
            let mut now = None;
            for (ch, ink) in cells {
                if color && now != Some(ink) {
                    line += &match ink {
                        Ink { fg, bright: false } => format!("\x1b[0;38;5;{fg}m"),
                        Ink { fg, bright: true } => format!("\x1b[0;38;5;{fg};48;5;{HILITE}m"),
                    };
                    now = Some(ink);
                }
                line.push(*ch);
            }
            if now.is_some() {
                line += "\x1b[0m";
            }
            line
        };
        self.rows.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// Break a text into lines of at most `width` columns, at spaces if possible.
pub fn wrap(spans: &Spans, width: usize) -> Vec<Spans> {
    let width = width.max(2);
    let mut lines = vec![];
    let mut line = Spans::new();
    let mut used = 0;
    for (text, ink) in spans {
        for (n, paragraph) in text.split('\n').enumerate() {
            if n > 0 {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            for word in paragraph.split_inclusive(' ') {
                let bare = word.trim_end_matches(' ').width();
                if used > 0 && used + bare > width {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                let mut part = String::new();
                for ch in word.chars() {
                    let cols = ch.width().unwrap_or(0);
                    if used + cols > width {
                        if ch == ' ' {
                            continue;
                        }
                        line.push((std::mem::take(&mut part), *ink));
                        lines.push(std::mem::take(&mut line));
                        used = 0;
                    }
                    part.push(ch);
                    used += cols;
                }
                if !part.is_empty() {
                    line.push((part, *ink));
                }
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Korean letters take two columns. Print over one half of a letter and at
    /// the edge: no row may become longer or shorter than the screen.
    #[test]
    fn wide_letters_keep_the_columns() {
        let mut canvas = Canvas::new(6, 1);
        canvas.print((0, 0), 6, "가나다라", WHITE);
        assert_eq!(canvas.text(false), "가나다");
        canvas.print((1, 0), 6, "x", RED);
        assert_eq!(canvas.text(false), " x나다");
        canvas.print((5, 0), 6, "가", WHITE);
        canvas.print((2, 0), 6, "y", WHITE);
        assert_eq!(canvas.text(false), " xy 다");
        assert_eq!(canvas.trim((0, 0), 4, "가나다", WHITE), 3);
        assert_eq!(canvas.text(false), "가… 다");
    }

    /// A description must stay readable: words move to the next line whole, a
    /// word that is too long breaks, and a line break of the text counts.
    #[test]
    fn long_texts_break_at_spaces() {
        let plain = |lines: Vec<Spans>| -> Vec<String> {
            let line = |spans: Spans| spans.into_iter().map(|(text, _)| text).collect();
            lines.into_iter().map(line).collect()
        };
        let text = vec![("one two\n\nabcdefgh".into(), WHITE), (" 가나".into(), RED)];
        assert_eq!(
            plain(wrap(&text, 5)),
            ["one ", "two", "", "abcde", "fgh ", "가나"]
        );
    }
}
