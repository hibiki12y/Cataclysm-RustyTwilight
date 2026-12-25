//! Disk policy for manual and automatic saves. The checkpoint module owns
//! the format and validation. A backup is the last distinct, valid primary.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{ensure, Context, Result};
use crt_core::{Catalog, MOVES_PER_TURN};

use super::{
    encode, hash_bytes, parse, read, Checkpoint, Revision, Session, FORMAT, LEGACY_FORMAT,
};

#[cfg(test)]
mod tests;

fn sibling(path: &Path, suffix: &str) -> Result<PathBuf> {
    let mut name = path
        .file_name()
        .context("missing save file name")?
        .to_owned();
    name.push(suffix);
    Ok(path.with_file_name(name))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn regular_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                meta.is_file(),
                "expected a regular save file at {}",
                path.display()
            );
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// A newer release may add fields that prevent parsing the full file.
/// Inspect just its header before attempting recovery from an older save.
fn check_revision(bytes: &[u8]) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Header {
        game: Identity,
    }
    #[derive(serde::Deserialize)]
    struct Identity {
        format: String,
        version: String,
    }
    if let Ok(Header { game }) = serde_json::from_slice(bytes) {
        if matches!(game.format.as_str(), FORMAT | LEGACY_FORMAT) {
            Revision::of(&game.version)?;
            // A Lua-aware binary can read typed storage that the default
            // build intentionally omits. Do not recover an older backup over it.
            #[cfg(not(feature = "lua"))]
            {
                let file: serde_json::Value = serde_json::from_slice(bytes)?;
                ensure!(
                    file["game"]["compatibility"]["mods"]["lua_hash"].is_null(),
                    "this save requires a build with --features lua"
                );
            }
        }
    }
    Ok(())
}

/// Recovery is read-only. Do not hide an unsupported revision, follow a
/// symlink or silently fall back after a change to the BN data or rules.
pub(super) fn load(path: &Path) -> Result<Checkpoint> {
    regular_file(path)?;
    let failure = match read(path) {
        Ok(bytes) => match parse(&bytes) {
            Ok(game) => return Ok(game),
            Err(error) => {
                check_revision(&bytes)?;
                error
            }
        },
        Err(error) => error,
    };
    let backup = sibling(path, ".bak")?;
    let game = read(&backup)
        .and_then(|bytes| parse(&bytes))
        .with_context(|| {
            format!(
                "{} failed ({failure:#}). Could not recover from backup {}",
                path.display(),
                backup.display()
            )
        })?;
    eprintln!(
        "Warning! Could not load {} ({failure:#}). Recovered from backup {}. Original file unchanged.",
        path.display(),
        backup.display()
    );
    Ok(game)
}

/// A tutorial and a campaign never take the place of each other.
pub(super) fn check_kind(path: &Path, bytes: &[u8], session: &Session) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Header {
        game: Kind,
    }
    #[derive(serde::Deserialize)]
    struct Kind {
        #[serde(default)]
        tutorial: bool,
    }
    if let Ok(Header { game }) = serde_json::from_slice(bytes) {
        let tutorial = session.initial.tutorial().is_some();
        ensure!(
            game.tutorial == tutorial,
            "{} holds a {}. Choose another file",
            path.display(),
            if game.tutorial {
                "tutorial game"
            } else {
                "game that is not the tutorial"
            }
        );
    }
    Ok(())
}

/// A failed write leaves the old checkpoint in place. Remove only a
/// temporary file this process created, including on validation errors.
struct Pending {
    path: PathBuf,
}

impl Pending {
    fn create(target: &Path) -> Result<(Self, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = sibling(target, &format!(".{}.{seq}.tmp", std::process::id()))?;
        let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        Ok((Self { path: tmp }, file))
    }

    fn write(target: &Path, bytes: &[u8]) -> Result<Self> {
        let (tmp, mut file) = Self::create(target)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(tmp)
    }

    fn publish(self, target: &Path, previous: Option<&[u8]>) -> Result<()> {
        // Recheck after preparing both files. Never replace an unexpected
        // document or a newly created path during an ordinary save.
        if let Some(old) = previous {
            ensure!(
                read(target)? == old,
                "save file changed during write: {}",
                target.display()
            );
            fs::rename(&self.path, target)?;
        } else {
            // Unlike rename, hard_link fails if someone created the file.
            fs::hard_link(&self.path, target)?;
        }
        drop(self);
        #[cfg(unix)]
        File::open(parent(target))?.sync_all()?;
        Ok(())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    hash: u64,
    tutorial: Option<bool>,
}

impl Stamp {
    fn of(bytes: &[u8], tutorial: Option<bool>) -> Self {
        Self {
            len: bytes.len() as u64,
            hash: hash_bytes(bytes),
            tutorial,
        }
    }

    fn matches(self, len: u64, hash: u64) -> bool {
        self.len == len && self.hash == hash
    }
}

/// Skip full JSON re-parsing when the file matches a stamp already validated
/// in this live session.
fn existing_cached(
    path: &Path,
    cache: &mut BTreeMap<PathBuf, Stamp>,
) -> Result<Option<(Vec<u8>, Stamp)>> {
    if !regular_file(path)? {
        cache.remove(path);
        return Ok(None);
    }
    let bytes = read(path)?;
    let len = bytes.len() as u64;
    let hash = hash_bytes(&bytes);
    if let Some(&stamp) = cache.get(path) {
        if stamp.matches(len, hash) {
            return Ok(Some((bytes, stamp)));
        }
    }
    let parsed = parse(&bytes).with_context(|| {
        format!(
            "refusing to overwrite an unrelated or invalid save file {}",
            path.display()
        )
    })?;
    let stamp = Stamp {
        len,
        hash,
        tutorial: Some(parsed.tutorial),
    };
    cache.insert(path.to_path_buf(), stamp);
    Ok(Some((bytes, stamp)))
}

fn check_kind_stamp(path: &Path, stamp: Stamp, session: &Session) -> Result<()> {
    if let Some(saved_tutorial) = stamp.tutorial {
        let tutorial = session.initial.tutorial().is_some();
        ensure!(
            saved_tutorial == tutorial,
            "{} holds a {}. Choose another file",
            path.display(),
            if saved_tutorial {
                "tutorial game"
            } else {
                "game that is not the tutorial"
            }
        );
    }
    Ok(())
}

pub struct Slot<'a> {
    pub path: &'a Path,
    pub data_dir: &'a Path,
    pub data: &'a Catalog,
}

impl Slot<'_> {
    fn validate(&self) -> Result<PathBuf> {
        if Catalog::is_data_file(self.path) {
            ensure!(
                !parent(self.path)
                    .canonicalize()?
                    .starts_with(self.data_dir.canonicalize()?),
                "choose a save path outside the BN data directory"
            );
        }
        sibling(self.path, ".bak")
    }

    /// Probe both sibling paths before a terminal enters raw mode.
    pub fn check(&self) -> Result<()> {
        self.check_cached(&mut BTreeMap::new())
    }

    fn check_cached(&self, cache: &mut BTreeMap<PathBuf, Stamp>) -> Result<()> {
        let backup = self.validate()?;
        for path in [self.path, &backup] {
            existing_cached(path, cache)?;
            let (tmp, file) = Pending::create(path)?;
            drop(file);
            drop(tmp);
        }
        Ok(())
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        self.save_cached(session, &mut BTreeMap::new())
    }

    fn save_cached(&self, session: &Session, cache: &mut BTreeMap<PathBuf, Stamp>) -> Result<()> {
        let backup = self.validate()?;
        let bytes = encode(self.data, session)?;
        let tutorial = session.initial.tutorial().is_some();
        let next_stamp = Stamp::of(&bytes, Some(tutorial));
        let previous = existing_cached(self.path, cache)?;
        if previous.as_ref().map(|(old, _)| old.as_slice()) == Some(bytes.as_slice()) {
            // P followed by exit, or a shared manual and automatic path.
            return Ok(());
        }
        if let Some((old, stamp)) = &previous {
            if stamp.tutorial.is_some() {
                check_kind_stamp(self.path, *stamp, session)?;
            } else {
                check_kind(self.path, old, session)?;
            }
        }
        let previous_backup = existing_cached(&backup, cache)?;
        let prev_bytes = previous.as_ref().map(|(old, _)| old.as_slice());
        let prev_bak_bytes = previous_backup.as_ref().map(|(old, _)| old.as_slice());
        let next = Pending::write(self.path, &bytes)?;
        if let Some((old, old_stamp)) = &previous {
            let written = Pending::write(&backup, old)?.publish(&backup, prev_bak_bytes);
            if written.is_ok() {
                cache.insert(backup.clone(), *old_stamp);
            } else {
                cache.remove(&backup);
            }
            written?;
        }
        let published = next.publish(self.path, prev_bytes);
        if published.is_ok() {
            cache.insert(self.path.to_path_buf(), next_stamp);
        } else {
            cache.remove(self.path);
        }
        published
    }
}

/// Normalize the parent directory even for a destination that does not yet
/// exist. An autosave must not use the backup file of a manual slot or load.
fn absolute(path: &Path) -> Result<PathBuf> {
    Ok(parent(path)
        .canonicalize()?
        .join(path.file_name().context("missing save file name")?))
}

/// Reserve both the primary and backup paths. Never write into a mod
/// directory or rotate a source BN character into a CRT backup.
pub fn protect_inputs(slot: &Path, source: Option<&Path>, mods: Option<&Path>) -> Result<()> {
    if source.is_none() && mods.is_none() {
        return Ok(());
    }
    let slot = absolute(slot)?;
    if let Some(source) = source {
        let input = source.canonicalize()?;
        ensure!(
            input != slot && input != sibling(&slot, ".bak")?,
            "a save path conflicts with the BN import"
        );
    }
    if let Some(mods) = mods {
        ensure!(
            !slot.starts_with(mods),
            "choose a save path outside the BN mod directory"
        );
    }
    Ok(())
}

fn distinct_backups(left: &Path, right: &Path) -> Result<()> {
    let left = absolute(left)?;
    let right = absolute(right)?;
    ensure!(
        sibling(&left, ".bak")? != right && sibling(&right, ".bak")? != left,
        "a save path conflicts with a checkpoint backup"
    );
    Ok(())
}

pub struct Autosave<'a> {
    slot: Option<Slot<'a>>,
    saved_at: u64,
    zone: String,
    verified: RefCell<BTreeMap<PathBuf, Stamp>>,
}

impl<'a> Autosave<'a> {
    pub fn new(
        manual: &Slot<'a>,
        path: Option<&'a Path>,
        load: Option<&Path>,
        session: &Session,
    ) -> Result<Self> {
        if let Some(load) = load {
            distinct_backups(manual.path, load)?;
        }
        let slot = path.map(|path| Slot {
            path,
            data: manual.data,
            data_dir: manual.data_dir,
        });
        let mut verified = BTreeMap::new();
        if let Some(auto) = &slot {
            distinct_backups(manual.path, auto.path)?;
            if let Some(load) = load {
                distinct_backups(load, auto.path)?;
            }
            auto.check_cached(&mut verified)
                .with_context(|| format!("checking autosave path {}", auto.path.display()))?;
        }
        // Refuse at the start, not when the game is over and must be saved.
        for slot in slot.iter().chain([manual]) {
            if let Some((old, stamp)) = existing_cached(slot.path, &mut verified)? {
                if stamp.tutorial.is_some() {
                    check_kind_stamp(slot.path, stamp, session)?;
                } else {
                    check_kind(slot.path, &old, session)?;
                }
            }
        }
        Ok(Self {
            slot,
            saved_at: session.mission.world.elapsed_moves(),
            zone: session.mission.world.active_zone().to_owned(),
            verified: RefCell::new(verified),
        })
    }

    /// An alternate slot must never overwrite an autosave or
    /// silently turn a backup into a primary checkpoint.
    pub(crate) fn check_alternate(&self, path: &Path, load: Option<&Path>) -> Result<()> {
        if let Some(auto) = &self.slot {
            distinct_backups(path, auto.path)?;
            ensure!(
                absolute(path)? != absolute(auto.path)?,
                "slot is reserved for autosave"
            );
        }
        if let Some(load) = load {
            distinct_backups(path, load)?;
        }
        Ok(())
    }

    pub(crate) fn reset_interval(&mut self, game: &Session) {
        self.saved_at = game.mission.world.elapsed_moves();
        game.mission.world.active_zone().clone_into(&mut self.zone);
    }

    /// Called after live input only. A fresh run starts a new interval. A
    /// rejected crossing and free cursor movement cannot advance the clock.
    pub fn after_input(&mut self, session: &Session) -> Result<()> {
        if self.slot.is_none() {
            return Ok(());
        }
        let now = session.mission.world.elapsed_moves();
        let zone = session.mission.world.active_zone();
        if now == 0 {
            self.saved_at = 0;
            zone.clone_into(&mut self.zone);
        } else if self.zone != zone
            || now.saturating_sub(self.saved_at) >= u64::from(MOVES_PER_TURN) * 60
        {
            self.save(session)?;
            self.saved_at = now;
            zone.clone_into(&mut self.zone);
        }
        Ok(())
    }

    /// Both interactive exits and successful headless replays pass here.
    pub fn save(&self, session: &Session) -> Result<()> {
        if let Some(slot) = &self.slot {
            slot.save_cached(session, &mut self.verified.borrow_mut())
                .with_context(|| format!("autosaving {}", slot.path.display()))?;
        }
        Ok(())
    }
}
