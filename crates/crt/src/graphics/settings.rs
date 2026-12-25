//! Keep rendering preferences separate from game rules and portable saves.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use sdl2::keyboard::{Keycode, Mod};
use serde::{Deserialize, Serialize};

use crate::translate::LOCALES;

pub(super) const ZOOMS: [u32; 7] = [20, 24, 32, 40, 48, 56, 64];
pub(super) const KEYS: [char; 4] = ['w', 'a', 's', 'd'];
const COMMANDS: [char; 8] = [';', ',', '+', '"', '$', 'm', 'i', '~'];
const BINDINGS: usize = KEYS.len() + COMMANDS.len();
fn defaults() -> impl Iterator<Item = char> {
    KEYS.into_iter().chain(COMMANDS)
}
fn assignable(ch: char) -> bool {
    (ch.is_ascii_lowercase() || ch.is_ascii_punctuation()) && !matches!(ch, 'p' | 'q' | 'r' | '.')
}
// The first three positions are persisted by earlier versions.
pub(crate) const TILESETS: [&str; 9] = [
    "UltimateCataclysm",
    "RetroDaysTileset",
    "RetroDays+Tileset",
    "HitButton_iso",
    "HoderTileset",
    "ChestHole16Tileset",
    "BrownLikeBears",
    "MSX++UnDeadPeopleEdition",
    "ASCIITileset",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub zoom: usize,
    pub tiles: usize,
    pub keys: [char; 4],
    actions: [char; 8],
    pub sounds: bool,
    pub music: bool,
    pub volume: u8,
    pub animate: bool,
    pub fixed_camera: bool,
    /// The id of the language that the player chose. An older client refuses
    /// the file with it, so it is written only after a choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Optional BN soundpack folder name under `data/sound/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soundpack: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            zoom: 4,
            tiles: 0,
            keys: KEYS,
            actions: COMMANDS,
            sounds: true,
            music: false,
            volume: 50,
            animate: true,
            fixed_camera: false,
            language: None,
            soundpack: None,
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
            && self
                .bindings()
                .enumerate()
                .all(|(i, key)| assignable(key) && !self.bindings().take(i).any(|k| k == key))
    }

    pub fn read(path: Option<&Path>) -> Self {
        path.and_then(|p| fs::read(p).ok())
            .and_then(|data| Self::decode(&data))
            .filter(Self::valid)
            .unwrap_or_default()
    }

    /// Older files stored just four movement keys. Rebuild the displaced
    /// actions by applying those bindings to a fresh default layout.
    fn decode(data: &[u8]) -> Option<Self> {
        let raw = serde_json::from_slice::<serde_json::Value>(data).ok()?;
        let legacy = raw.get("actions").is_none();
        let mut prefs = serde_json::from_value::<Self>(raw).ok()?;
        if legacy {
            let old = std::mem::replace(&mut prefs.keys, KEYS);
            for (i, key) in old.into_iter().enumerate() {
                if old[..i].contains(&key) || !key.is_ascii_lowercase() || !prefs.bind(i, key) {
                    return None;
                }
            }
        }
        // An unknown language loses only itself, not the other settings.
        let known = |id: &str| LOCALES.iter().any(|l| l.id == id);
        if prefs.language.as_deref().is_some_and(|id| !known(id)) {
            prefs.language = None;
        }
        Some(prefs)
    }

    pub fn bindings(&self) -> impl Iterator<Item = char> + '_ {
        self.keys.iter().chain(&self.actions).copied()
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
        if index >= BINDINGS || !assignable(ch) {
            return false;
        }
        let mut keys: Vec<_> = self.keys.iter_mut().chain(&mut self.actions).collect();
        if let Some(old) = keys.iter().position(|&&mut key| key == ch) {
            *keys[old] = *keys[index];
        }
        *keys[index] = ch;
        true
    }

    /// Displaced commands move back along the reassignment chain. Modal
    /// input, literal search strings, arrow keys and replay always bypass it.
    pub fn mapping(&self, ch: char) -> char {
        if let Some(i) = self.bindings().position(|c| c == ch) {
            return defaults().nth(i).expect("known binding");
        }
        let mut value = ch;
        while let Some(i) = defaults().position(|c| c == value) {
            value = self.bindings().nth(i).expect("known key");
        }
        value
    }

    pub fn shortcut(&self, command: char) -> char {
        if let Some(i) = defaults().position(|key| key == command) {
            return self.bindings().nth(i).expect("known key");
        }
        let mut value = command;
        while let Some(i) = self.bindings().position(|key| key == value) {
            value = defaults().nth(i).expect("known command");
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
            (Keycode::NUM_1, '!'),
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

#[cfg(test)]
mod action_tests {
    use super::*;

    /// Existing users can have an inventory key assigned to movement. Migrate
    /// that collision, then exercise swaps, persistence and the inverse labels.
    #[test]
    fn migrate_movement_keys_and_keep_every_shortcut_reachable() {
        let mut prefs = Settings::decode(br#"{"keys":["i","w","s","d"],"zoom":2}"#).unwrap();
        assert!(prefs.valid());
        assert_eq!(prefs.zoom, 2);
        assert_eq!(prefs.mapping('i'), 'w');
        assert_eq!(prefs.mapping('w'), 'a');
        assert_eq!(prefs.mapping('a'), 'i');
        assert!(prefs.bind(6, 't'));
        assert!(prefs.bind(8, 'i'));
        assert_eq!(prefs.mapping('i'), '$');
        assert_eq!(prefs.shortcut('+'), 't');
        for reserved in ['p', 'q', 'r', '.', '2'] {
            assert!(!prefs.bind(10, reserved));
        }
        assert!(!prefs.bind(12, 'k'));
        assert_eq!(
            Settings::decode(&serde_json::to_vec(&prefs).unwrap()).unwrap(),
            prefs
        );
        for key in '!'..='~' {
            assert_eq!(prefs.shortcut(prefs.mapping(key)), key);
            assert_eq!(prefs.mapping(prefs.shortcut(key)), key);
        }
        assert!(Settings::decode(br#"{"keys":["t","t","s","d"]}"#).is_none());
    }
}

#[cfg(test)]
mod tileset_tests {
    use super::*;

    /// All supplied packs must be selectable and load from the same path
    /// as the SDL window. Do not reinterpret an older saved RetroDays index.
    #[test]
    fn shipped_packs_and_preferences_are_compatible() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../gfx");
        assert_eq!(
            &TILESETS[..3],
            &["UltimateCataclysm", "RetroDaysTileset", "RetroDays+Tileset"]
        );
        let old = Settings::decode(br#"{"tiles":2,"zoom":5}"#).unwrap();
        assert_eq!((old.tiles, old.zoom, old.fixed_camera), (2, 5, false));
        let mut iso = Vec::new();
        for (i, pack) in TILESETS.into_iter().enumerate() {
            let folder = root.join(pack);
            let config: serde_json::Value =
                serde_json::from_slice(&fs::read(folder.join("tile_config.json")).unwrap())
                    .unwrap();
            if config["tile_info"][0]["iso"] == true {
                iso.push(pack);
            }
            for page in config["tiles-new"].as_array().unwrap() {
                assert!(
                    folder.join(page["file"].as_str().unwrap()).is_file(),
                    "{pack}"
                );
            }
            let prefs = Settings {
                tiles: i,
                fixed_camera: true,
                ..Settings::default()
            };
            assert!(prefs.valid());
            assert_eq!(
                Settings::decode(&serde_json::to_vec(&prefs).unwrap()),
                Some(prefs)
            );
        }
        assert_eq!(iso, ["HitButton_iso"]);
        assert!(!Settings {
            tiles: TILESETS.len(),
            ..Default::default()
        }
        .valid());
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;

    /// A file without a choice has no language key, a choice reads back, and
    /// an unknown id loses only itself.
    #[test]
    fn the_language_is_kept_only_when_known() {
        let plain = serde_json::to_value(Settings::default()).unwrap();
        assert!(plain.get("language").is_none());
        let chosen = Settings {
            language: Some("fr_FR".into()),
            ..Settings::default()
        };
        let bytes = serde_json::to_vec(&chosen).unwrap();
        assert_eq!(Settings::decode(&bytes), Some(chosen));
        for bad in [r#""xx""#, r#""""#, "null", r#""fr""#] {
            let file = format!(
                r#"{{"zoom":2,"actions":[";",",","+","\"","$","m","i","~"],"language":{bad}}}"#
            );
            let read = Settings::decode(file.as_bytes()).unwrap();
            assert_eq!((read.zoom, read.language), (2, None), "{bad}");
        }
        assert_eq!(Settings::decode(br#"{"language":7}"#), None);
    }
}
