//! Discovery and cached JSON manifest builder for BN-format soundpacks under
//! `<repo>/sound` (user packs, e.g. `@'s soundpack`) and `<repo>/data/sound`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use serde::{Deserialize, Serialize};

use super::http::{safe_pack_name, StaticRoots};

/// Lightweight metadata advertised in `Welcome` for the web soundpack picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SoundpackSummary {
    pub id: String,
    pub name: String,
    pub view: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ManifestEffect {
    volume: u8,
    files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ManifestPlaylistFile {
    file: String,
    volume: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ManifestPlaylist {
    id: String,
    shuffle: bool,
    repeat: bool,
    files: Vec<ManifestPlaylistFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct SoundpackManifest {
    id: String,
    name: String,
    view: String,
    effects: BTreeMap<String, BTreeMap<String, ManifestEffect>>,
    playlists: Vec<ManifestPlaylist>,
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

fn manifest_cache() -> &'static Mutex<BTreeMap<PathBuf, String>> {
    static CACHE: OnceLock<Mutex<BTreeMap<PathBuf, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn clamp_volume(value: Option<i32>) -> u8 {
    value.unwrap_or(100).clamp(0, 100) as u8
}

/// Parses `soundpack.txt`, stripping inline `#...` comments (handles packs
/// where `NAME:` and `#Viewing name...` share one line without a newline).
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
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = line.strip_prefix("NAME:") {
            let val = rest.trim();
            if !val.is_empty() {
                name = Some(val.to_owned());
            }
        } else if let Some(rest) = line.strip_prefix("VIEW:") {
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

fn is_soundpack_dir(dir: &Path) -> bool {
    dir.is_dir() && (dir.join("soundpack.txt").is_file() || dir.join("soundset.json").is_file())
}

fn resolve_pack_dir(roots: &StaticRoots, pack_id: &str) -> Option<PathBuf> {
    if !safe_pack_name(pack_id) {
        return None;
    }
    for maybe_root in [roots.user_sound.as_deref(), roots.sound.as_deref()] {
        let Some(root) = maybe_root else {
            continue;
        };
        let Ok(resolved) = fs::canonicalize(root.join(pack_id)) else {
            continue;
        };
        if resolved.starts_with(root) && resolved.is_dir() {
            return Some(resolved);
        }
    }
    None
}

/// Discovers soundpacks under `roots.user_sound` then `roots.sound` and picks
/// a default favoring `@'s soundpack`, then any non-`Basic` pack, then `Basic`.
pub(crate) fn discover_soundpacks(roots: &StaticRoots) -> (String, Vec<SoundpackSummary>) {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for maybe_root in [roots.user_sound.as_deref(), roots.sound.as_deref()] {
        let Some(root) = maybe_root else {
            continue;
        };
        let Ok(rd) = fs::read_dir(root) else {
            continue;
        };
        let mut names: Vec<(String, PathBuf)> = rd
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                if !safe_pack_name(&name) {
                    return None;
                }
                let path = entry.path();
                let canon = fs::canonicalize(path).ok()?;
                if canon.starts_with(root) && is_soundpack_dir(&canon) {
                    Some((name, canon))
                } else {
                    None
                }
            })
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (id, dir) in names {
            if seen.insert(id.clone()) {
                let (name, view) = parse_meta(&dir);
                found.push(SoundpackSummary { id, name, view });
            }
        }
    }
    let default = found
        .iter()
        .find(|p| {
            let id = p.id.to_ascii_lowercase();
            let name = p.name.to_ascii_lowercase();
            let view = p.view.to_ascii_lowercase();
            id.contains("ats") || name.contains("@'s") || view.contains("@'s")
        })
        .or_else(|| {
            found
                .iter()
                .find(|p| !p.id.eq_ignore_ascii_case("basic"))
        })
        .or_else(|| found.first())
        .map(|p| p.id.clone())
        .unwrap_or_default();
    (default, found)
}

fn collect_json_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(String, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path) in entries {
        if path.is_dir() {
            if depth == 0 && name.eq_ignore_ascii_case("mods") {
                continue;
            }
            collect_json_files(&path, depth + 1, out);
        } else if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .map_or(false, |e| e.eq_ignore_ascii_case("json"))
        {
            out.push(path);
        }
    }
}

/// Strips `//` and `/* ... */` comments outside JSON string literals.
fn strip_json_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    while i < bytes.len() {
        let ch = bytes[i];
        if in_str {
            if let Some(c) = input[i..].chars().next() {
                out.push(c);
                i += c.len_utf8();
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                }
            }
            continue;
        }
        if ch == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if ch == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if ch == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if let Some(c) = input[i..].chars().next() {
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for byte in seg.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(char::from(b"0123456789ABCDEF"[usize::from(byte >> 4)]));
            out.push(char::from(b"0123456789ABCDEF"[usize::from(byte & 0x0f)]));
        }
    }
    out
}

/// Validates a relative asset path inside `pack_dir` and returns its URL-encoded
/// path relative to `/sound/<pack_id>/`.
fn safe_file_url(pack_dir: &Path, raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    let rel = Path::new(&normalized);
    if rel.is_absolute() {
        return None;
    }
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(s) => {
                let text = s.to_str()?;
                if text.is_empty() || text.starts_with('.') || text.contains(':') {
                    return None;
                }
                parts.push(text);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut candidate = pack_dir.to_path_buf();
    for p in &parts {
        candidate.push(p);
    }
    let canon = fs::canonicalize(&candidate).ok()?;
    if !canon.starts_with(pack_dir) || !canon.is_file() {
        return None;
    }
    let encoded: Vec<String> = parts.into_iter().map(encode_segment).collect();
    Some(encoded.join("/"))
}

fn parse_entries(bytes: &[u8]) -> Option<Vec<RawEntry>> {
    if let Ok(entries) = serde_json::from_slice::<Vec<RawEntry>>(bytes) {
        return Some(entries);
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let stripped = strip_json_comments(text);
    serde_json::from_str::<Vec<RawEntry>>(&stripped).ok()
}

fn build_manifest(pack_id: &str, pack_dir: &Path) -> SoundpackManifest {
    let (name, view) = parse_meta(pack_dir);
    let mut json_files = Vec::new();
    collect_json_files(pack_dir, 0, &mut json_files);

    let mut effects: BTreeMap<String, BTreeMap<String, ManifestEffect>> = BTreeMap::new();
    let mut playlists: Vec<ManifestPlaylist> = Vec::new();

    for json_path in json_files {
        let Ok(bytes) = fs::read(&json_path) else {
            continue;
        };
        let Some(entries) = parse_entries(&bytes) else {
            continue;
        };
        for entry in entries {
            match entry.kind.as_deref() {
                Some("sound_effect") => {
                    let Some(id) = entry.id.filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let variant = entry
                        .variant
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "default".to_owned());
                    let volume = clamp_volume(entry.volume);
                    let mut urls = Vec::new();
                    if let Some(serde_json::Value::Array(arr)) = entry.files {
                        for item in arr {
                            let raw = match item {
                                serde_json::Value::String(s) => Some(s),
                                serde_json::Value::Object(mut obj) => obj
                                    .remove("file")
                                    .and_then(|v| match v {
                                        serde_json::Value::String(s) => Some(s),
                                        _ => None,
                                    }),
                                _ => None,
                            };
                            if let Some(raw_path) = raw {
                                if let Some(url) = safe_file_url(pack_dir, &raw_path) {
                                    urls.push(url);
                                }
                            }
                        }
                    }
                    if urls.is_empty() {
                        continue;
                    }
                    let slot = effects
                        .entry(id)
                        .or_default()
                        .entry(variant)
                        .or_insert_with(|| ManifestEffect {
                            volume,
                            files: Vec::new(),
                        });
                    if volume > slot.volume {
                        slot.volume = volume;
                    }
                    for url in urls {
                        if !slot.files.contains(&url) {
                            slot.files.push(url);
                        }
                    }
                }
                Some("playlist") => {
                    if let Some(raw_lists) = entry.playlists {
                        for list in raw_lists {
                            let mut files = Vec::new();
                            for item in list.files {
                                if let Some(file) = safe_file_url(pack_dir, &item.file) {
                                    files.push(ManifestPlaylistFile {
                                        file,
                                        volume: clamp_volume(item.volume),
                                    });
                                }
                            }
                            if !files.is_empty() {
                                playlists.push(ManifestPlaylist {
                                    id: list.id,
                                    shuffle: list.shuffle,
                                    repeat: list.repeat,
                                    files,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    SoundpackManifest {
        id: pack_id.to_owned(),
        name,
        view,
        effects,
        playlists,
    }
}

/// Returns the cached JSON manifest for `pack_id`, compiling it once on first request.
pub(crate) fn manifest_json(roots: &StaticRoots, pack_id: &str) -> Option<String> {
    let pack_dir = resolve_pack_dir(roots, pack_id)?;
    if let Ok(guard) = manifest_cache().lock() {
        if let Some(cached) = guard.get(&pack_dir) {
            return Some(cached.clone());
        }
    }
    let manifest = build_manifest(pack_id, &pack_dir);
    let json = serde_json::to_string(&manifest).ok()?;
    if let Ok(mut guard) = manifest_cache().lock() {
        guard.insert(pack_dir, json.clone());
    }
    Some(json)
}
