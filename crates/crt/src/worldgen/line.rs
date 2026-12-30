//! A line of text that the player types, with the keys of BN's text input.

use crossterm::event::KeyCode;
use unicode_width::UnicodeWidthChar;

use super::canvas::{Canvas, WHITE};

#[derive(Clone, Debug, Default)]
pub struct Line {
    text: Vec<char>,
    at: usize,
    max: usize,
}

impl Line {
    pub fn new(text: &str, max: usize) -> Self {
        let text: Vec<_> = text.chars().take(max).collect();
        Self {
            at: text.len(),
            text,
            max,
        }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// Whether the key belongs to the line.
    pub fn press(&mut self, key: KeyCode) -> bool {
        match key {
            KeyCode::Char(ch) if ch.is_control() => return false,
            KeyCode::Char(ch) => {
                if self.text.len() < self.max {
                    self.text.insert(self.at, ch);
                    self.at += 1;
                }
            }
            KeyCode::Backspace if self.at > 0 => {
                self.at -= 1;
                self.text.remove(self.at);
            }
            KeyCode::Delete if self.at < self.text.len() => {
                self.text.remove(self.at);
            }
            KeyCode::Backspace | KeyCode::Delete => {}
            KeyCode::Left => self.at = self.at.saturating_sub(1),
            KeyCode::Right => self.at = (self.at + 1).min(self.text.len()),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.at = self.text.len(),
            _ => return false,
        }
        true
    }

    /// Draw the part around the cursor, which is a marked cell.
    pub fn draw(&self, canvas: &mut Canvas, (x, y): (usize, usize), end: usize) {
        let width = |chars: &[char]| -> usize { chars.iter().filter_map(|c| c.width()).sum() };
        let room = end.saturating_sub(x + 2);
        let mut start = 0;
        while width(&self.text[start..self.at]) > room {
            start += 1;
        }
        let mut x = x;
        for (i, ch) in self.text.iter().enumerate().skip(start) {
            let ink = if i == self.at { WHITE.hilite() } else { WHITE };
            x = canvas.print((x, y), end, ch.encode_utf8(&mut [0; 4]), ink);
        }
        if self.at == self.text.len() {
            canvas.print((x, y), end, " ", WHITE.hilite());
        }
    }
}
