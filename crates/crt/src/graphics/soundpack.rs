//! Loader for BN-format soundpack directories (`soundpack.txt`, `soundset.json`,
//! `musicset.json`). Pure Rust with deterministic `BTreeMap` lookup and zero
//! dependency on SDL or the game's RNG.

use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Deserialize;

/// One sound effect group declared in a BN soundset JSON file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SoundEffect {
    pub id: String,
    pub variant: String,
    /// Relative volume percentage `0..=100`.
    pub volume: u8,
    pub files: Vec<PathBuf>,
}

/// One music track entry in a BN playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlaylistEntry {
    pub file: PathBuf,
    /// Relative volume percentage `0..=100`.
    pub volume: u8,
}

/// One named playlist declared in a BN `musicset.json` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Playlist {
    pub id: String,
    pub files: Vec<PlaylistEntry>,
    pub shuffle: bool,
    pub repeat: bool,
}

/// Parsed BN soundpack metadata, effects, and playlists.
#[derive(Clone, Debug, Default)]
pub(super) struct Soundpack {
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub view: String,
    #[allow(dead_code)]
    pub root: PathBuf,
    effects: BTreeMap<(String, String), Vec<SoundEffect>>,
    playlists: BTreeMap<String, Playlist>,
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    variant: Option<String>,
    volume: Option<i32>,
    files: Option<serde_json::Value>,
    playlists: Option<Vec<RawPlaylist>>,
}

#[derive(Deserialize)]
struct RawPlaylist {
    id: String,
    #[serde(default)]
    files: Vec<RawPlaylistFile>,
    #[serde(default)]
    shuffle: bool,
    #[serde(default)]
    repeat: bool,
}

#[derive(Deserialize)]
struct RawPlaylistFile {
    file: String,
    volume: Option<i32>,
}

/// Resolve a relative file path inside `base`, rejecting absolute paths and
/// `..` parent traversals.
fn safe_relative(base: &Path, raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let rel = Path::new(raw);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return None;
    }
    Some(base.join(rel))
}

fn clamp_volume(value: Option<i32>) -> u8 {
    value.unwrap_or(100).clamp(0, 100) as u8
}

fn parse_meta(dir: &Path) -> (String, String) {
    let fallback = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("soundpack")
        .to_owned();
    let Ok(text) = fs::read_to_string(dir.join("soundpack.txt")) else {
        return (fallback.clone(), fallback);
    };
    let mut name = None;
    let mut view = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("NAME:") {
            let val = rest.trim();
            if !val.is_empty() {
                name = Some(val.to_owned());
            }
        } else if let Some(rest) = trimmed.strip_prefix("VIEW:") {
            let val = rest.trim();
            if !val.is_empty() {
                view = Some(val.to_owned());
            }
        }
    }
    let name = name.unwrap_or_else(|| fallback.clone());
    let view = view.unwrap_or_else(|| name.clone());
    (name, view)
}

impl Soundpack {
    /// Load a BN soundpack from `dir`. Reads `soundpack.txt` and every `.json`
    /// file in `dir` (sorted deterministically by filename).
    pub fn load(dir: &Path) -> Result<Self> {
        let (name, view) = parse_meta(dir);
        let mut pack = Self {
            name,
            view,
            root: dir.to_path_buf(),
            effects: BTreeMap::new(),
            playlists: BTreeMap::new(),
        };
        let mut json_files: Vec<PathBuf> = fs::read_dir(dir)
            .with_context(|| format!("cannot read soundpack directory {}", dir.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json")
            })
            .collect();
        json_files.sort();
        for path in json_files {
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(_) => continue,
            };
            let Ok(entries) = serde_json::from_slice::<Vec<RawEntry>>(&bytes) else {
                continue;
            };
            pack.ingest(dir, entries);
        }
        Ok(pack)
    }

    fn ingest(&mut self, dir: &Path, entries: Vec<RawEntry>) {
        for entry in entries {
            match entry.kind.as_deref() {
                Some("sound_effect") => {
                    let Some(id) = entry.id.filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let variant = entry
                        .variant
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "default".into());
                    let volume = clamp_volume(entry.volume);
                    let files: Vec<PathBuf> = entry
                        .files
                        .and_then(|v| v.as_array().cloned())
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().and_then(|s| safe_relative(dir, s)))
                        .collect();
                    if files.is_empty() {
                        continue;
                    }
                    self.effects
                        .entry((id.clone(), variant.clone()))
                        .or_default()
                        .push(SoundEffect {
                            id,
                            variant,
                            volume,
                            files,
                        });
                }
                Some("playlist") => {
                    for raw in entry.playlists.into_iter().flatten() {
                        if raw.id.is_empty() {
                            continue;
                        }
                        let files: Vec<PlaylistEntry> = raw
                            .files
                            .into_iter()
                            .filter_map(|item| {
                                let file = safe_relative(dir, &item.file)?;
                                Some(PlaylistEntry {
                                    file,
                                    volume: clamp_volume(item.volume),
                                })
                            })
                            .collect();
                        if files.is_empty() {
                            continue;
                        }
                        self.playlists.insert(
                            raw.id.clone(),
                            Playlist {
                                id: raw.id,
                                files,
                                shuffle: raw.shuffle,
                                repeat: raw.repeat,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// Discover all valid BN soundpack subdirectories under `<root>/data/sound`.
    #[allow(dead_code)]
    pub fn discover(root: &Path) -> Vec<Self> {
        let base = root.join("data/sound");
        let Ok(read) = fs::read_dir(base) else {
            return Vec::new();
        };
        let mut dirs: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();
        dirs.into_iter()
            .filter_map(|dir| Self::load(&dir).ok())
            .collect()
    }

    /// Deterministically choose an audio file and its base volume `0..=100` for
    /// `(id, variant)`. Falls back to `"default"` if `variant` has no entry.
    /// Uses `seed` directly so game RNG is never touched.
    pub fn pick_effect(&self, id: &str, variant: &str, seed: u64) -> Option<(&Path, u8)> {
        let key = (id.to_owned(), variant.to_owned());
        let group = self.effects.get(&key).or_else(|| {
            if variant != "default" {
                self.effects.get(&(id.to_owned(), "default".to_owned()))
            } else {
                None
            }
        })?;
        let effect = group.get((seed as usize) % group.len())?;
        let file = effect
            .files
            .get(((seed.rotate_left(17)) as usize) % effect.files.len())?;
        Some((file.as_path(), effect.volume))
    }

    /// Look up a named music playlist.
    #[allow(dead_code)]
    pub fn playlist(&self, id: &str) -> Option<&Playlist> {
        self.playlists.get(id)
    }

    #[allow(dead_code)]
    pub fn effect_count(&self) -> usize {
        self.effects.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads the shipped `data/sound/Basic` pack and verifies both built-in UI
    /// effects parse cleanly with valid relative paths.
    #[test]
    fn loads_shipped_basic_soundpack() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/sound/Basic");
        let pack = Soundpack::load(&dir).unwrap();
        assert_eq!(pack.effect_count(), 2);
        let (mv, vol) = pack.pick_effect("menu_move", "default", 0).unwrap();
        assert!(mv.ends_with("menu_move.ogg"));
        assert_eq!(vol, 100);
        let (err, _) = pack
            .pick_effect("menu_error", "missing_variant", 0)
            .unwrap();
        assert!(err.ends_with("menu_error.ogg"));
        assert!(pack.playlist("title").is_none());
    }

    /// Loads a synthetic soundpack with custom effects, a playlist, and a
    /// rejected parent-traversal file path.
    #[test]
    fn loads_effects_playlists_and_rejects_traversal() {
        let tmp = std::env::temp_dir().join("crt_soundpack_unit_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("soundpack.txt"),
            "NAME: TestPack\nVIEW: Test Pack\n",
        )
        .unwrap();
        fs::write(
            tmp.join("soundset.json"),
            r#"[
              { "type": "sound_effect", "id": "fire_gun", "variant": "rifle", "volume": 80, "files": ["shot1.ogg", "../escape.ogg"] },
              { "type": "sound_effect", "id": "fire_gun", "volume": 60, "files": ["shot_default.ogg"] }
            ]"#,
        )
        .unwrap();
        fs::write(
            tmp.join("musicset.json"),
            r#"[
              { "type": "playlist", "playlists": [{ "id": "title", "shuffle": true, "repeat": true, "files": [{ "file": "bgm.ogg", "volume": 55 }, { "file": "/etc/passwd", "volume": 50 }] }] }
            ]"#,
        )
        .unwrap();
        let pack = Soundpack::load(&tmp).unwrap();
        assert_eq!(pack.name, "TestPack");
        assert_eq!(pack.view, "Test Pack");
        let (rifle, rvol) = pack.pick_effect("fire_gun", "rifle", 0).unwrap();
        assert!(rifle.ends_with("shot1.ogg"));
        assert_eq!(rvol, 80);
        // Only the safe relative file was kept for the playlist.
        let list = pack.playlist("title").unwrap();
        assert!(list.shuffle && list.repeat);
        assert_eq!(list.files.len(), 1);
        assert_eq!(list.files[0].volume, 55);
        assert!(list.files[0].file.ends_with("bgm.ogg"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
