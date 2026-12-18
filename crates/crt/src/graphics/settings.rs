//! Keep rendering preferences separate from game rules and portable saves.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use sdl2::keyboard::{Keycode, Mod};
use serde::{Deserialize, Serialize};

pub(super) const ZOOMS: [u32; 7] = [20, 24, 32, 40, 48, 56, 64];
pub(super) const KEYS: [char; 4] = ['w', 'a', 's', 'd'];
pub(super) const TILESETS: [&str; 3] =
    ["UltimateCataclysm", "RetroDaysTileset", "RetroDays+Tileset"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub zoom: usize,
    pub tiles: usize,
    pub keys: [char; 4],
    pub sounds: bool,
    pub music: bool,
    pub volume: u8,
    pub animate: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            zoom: 4,
            tiles: 0,
            keys: KEYS,
            sounds: true,
            music: false,
            volume: 50,
            animate: true,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        let dir = sdl2::filesystem::pref_path("CataclysmRT", "RustyTwilight").ok()?;
        Some(Path::new(&dir).join("graphics.json"))
    }

    fn valid(&self) -> bool {
        self.zoom < ZOOMS.len()
            && self.tiles < TILESETS.len()
            && self.volume <= 100
            && self.keys.iter().enumerate().all(|(i, &key)| {
                key.is_ascii_lowercase()
                    && !matches!(key, 'p' | 'q' | 'r')
                    && !self.keys[..i].contains(&key)
            })
    }

    pub fn read(path: Option<&Path>) -> Self {
        path.and_then(|p| fs::read(p).ok())
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .filter(Self::valid)
            .unwrap_or_default()
    }

    pub fn save(&self, path: Option<&Path>) -> Result<()> {
        let target = path.context("graphics preferences unavailable")?;
        ensure!(self.valid(), "invalid settings");
        let tmp = target.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, target)?;
        Ok(())
    }

    pub fn bind(&mut self, index: usize, ch: char) -> bool {
        if !ch.is_ascii_lowercase() || matches!(ch, 'q' | 'r' | 'p') {
            return false;
        }
        if let Some(old) = self.keys.iter().position(|&key| key == ch) {
            self.keys.swap(index, old);
        } else {
            self.keys[index] = ch;
        }
        true
    }

    // Swap the original command onto the vacated key so that every action
    // remains reachable. Search and modal prompts bypass rebinding entirely.
    pub fn mapping(&self, ch: char) -> char {
        if let Some(i) = self.keys.iter().position(|&c| c == ch) {
            return KEYS[i];
        }
        let mut value = ch;
        while let Some(i) = KEYS.iter().position(|&c| c == value) {
            value = self.keys[i];
        }
        value
    }

    pub fn zoom_by(&mut self, delta: i32) {
        self.zoom = (self.zoom as i32 + delta.signum()).clamp(0, ZOOMS.len() as i32 - 1) as usize;
    }
}

pub(super) fn key_char(key: Keycode, modifiers: Mod) -> Option<char> {
    use sdl2::keyboard::Keycode as K;
    let ch = match key {
        K::UP => 'w',
        K::DOWN => 's',
        K::LEFT => 'a',
        K::RIGHT => 'd',
        K::RETURN | K::KP_ENTER => '.',
        K::BACKSPACE => '\u{8}',
        K::KP_0 => '0',
        K::KP_1 => '1',
        K::KP_2 => '2',
        K::KP_3 => '3',
        K::KP_4 => '4',
        K::KP_5 => '5',
        K::KP_6 => '6',
        K::KP_7 => '7',
        K::KP_8 => '8',
        K::KP_9 => '9',
        K::KP_PLUS => '+',
        K::KP_MINUS => '-',
        K::KP_DIVIDE => '/',
        K::KP_MULTIPLY => '*',
        K::KP_PERIOD => '.',
        _ => char::from_u32(key.into_i32() as u32)
            .filter(|ch| ch.is_ascii_graphic() || *ch == ' ')?,
    };
    if modifiers.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD) {
        let plain = r#"`1234567890-=[]\;',./"#;
        let shifted = r#"~!@#$%^&*()_+{}|:"<>?"#;
        if let Some(index) = plain.find(ch) {
            return shifted.chars().nth(index);
        }
    }
    Some(ch.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Save keys stay reserved. Two replacements must leave a complete
    /// permutation, including the commands originally on the new keys.
    #[test]
    fn remapping_moves_is_reversible() {
        let mut prefs = Settings::default();
        assert!(prefs.bind(0, 'i'));
        assert!(prefs.bind(1, 'w'));
        assert!(!prefs.bind(2, 'p'));
        assert_eq!(prefs.mapping('i'), 'w');
        assert_eq!(prefs.mapping('w'), 'a');
        assert_eq!(prefs.mapping('a'), 'i');
        let values: std::collections::HashSet<_> =
            ('a'..='z').map(|ch| prefs.mapping(ch)).collect();
        assert_eq!(values.len(), 26);
    }
    /// The shifted punctuation opens the same crafting, rest and character
    /// panels as terminal input. Keypad digits stay usable for navigation.
    #[test]
    fn shifted_controls_and_keypad() {
        for (k, ch) in [
            (Keycode::NUM_5, '%'),
            (Keycode::EQUALS, '+'),
            (Keycode::BACKQUOTE, '~'),
            (Keycode::SLASH, '?'),
            (Keycode::BACKSLASH, '|'),
            (Keycode::NUM_3, '#'),
            (Keycode::NUM_2, '@'),
            (Keycode::NUM_4, '$'),
            (Keycode::QUOTE, '"'),
            (Keycode::MINUS, '_'),
        ] {
            assert_eq!(key_char(k, Mod::LSHIFTMOD), Some(ch));
        }
        assert_eq!(key_char(Keycode::KP_7, Mod::NOMOD), Some('7'));
    }
}
