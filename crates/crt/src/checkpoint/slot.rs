//! Disk policy for manual and automatic saves. The checkpoint module owns
//! the format and validation. A backup is the last distinct, valid primary.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{ensure, Context, Result};
use crt_core::{Catalog, MOVES_PER_TURN};

use super::{
    encode, hash_bytes, parse, quarantine, read, Checkpoint, Revision, Session, FORMAT,
    LEGACY_FORMAT,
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

fn checkpoint_time(path: &Path) -> Option<SystemTime> {
    let meta = path.symlink_metadata().ok()?;
    (meta.is_file() && meta.len() > 0).then_some(meta.modified().ok()?)
}

/// Match the container launcher. A manual save wins a timestamp tie.
/// Only offer nonempty regular files, never a path supplied by the browser.
pub(crate) fn latest_save<P: AsRef<Path>>(
    automatic: Option<P>,
    manual: Option<P>,
) -> Option<(P, SystemTime)> {
    automatic
        .into_iter()
        .chain(manual)
        .filter_map(|path| checkpoint_time(path.as_ref()).map(|time| (path, time)))
        .max_by_key(|(_, time)| *time)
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

/// Match `load`'s validation rules without logging warnings while scanning
/// candidate slots for `Continue`.
fn has_valid_checkpoint(path: &Path) -> bool {
    if let Ok(bytes) = read(path) {
        if parse(&bytes).is_ok() {
            return true;
        }
        if check_revision(&bytes).is_err() {
            return false;
        }
    }
    sibling(path, ".bak")
        .ok()
        .and_then(|bak| read(&bak).ok())
        .is_some_and(|bytes| parse(&bytes).is_ok())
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
        Self::write_after(target, bytes, None)
    }

    /// A launcher that compares timestamps must find the active alternate
    /// slot's autosave even on filesystems with coarse modification times.
    fn write_after(target: &Path, bytes: &[u8], after: Option<SystemTime>) -> Result<Self> {
        let (tmp, mut file) = Self::create(target)?;
        file.write_all(bytes)?;
        if let Some(time) = after {
            for step in [
                Duration::from_nanos(1),
                Duration::from_millis(1),
                Duration::from_secs(2),
            ] {
                if file.metadata()?.modified()? > time {
                    break;
                }
                file.set_modified(time.checked_add(step).context("save timestamp overflow")?)?;
            }
            ensure!(
                file.metadata()?.modified()? > time,
                "cannot order save timestamps"
            );
        }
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
enum Kind {
    Game,
    Tutorial,
    /// Of the tutorial before the current one. Nothing writes over it.
    FirstTutorial,
}

impl Kind {
    fn of(session: &Session) -> Self {
        match session.initial.tutorial() {
            Some(_) => Self::Tutorial,
            None => Self::Game,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    hash: u64,
    kind: Kind,
}

impl Stamp {
    fn of(bytes: &[u8], kind: Kind) -> Self {
        Self {
            len: bytes.len() as u64,
            hash: hash_bytes(bytes),
            kind,
        }
    }

    fn matches(self, len: u64, hash: u64) -> bool {
        self.len == len && self.hash == hash
    }

    /// A tutorial and a campaign never take the place of each other.
    fn check_kind(self, path: &Path, kind: Kind) -> Result<()> {
        ensure!(
            self.kind == kind,
            "{} holds a {}. Choose another file",
            path.display(),
            match self.kind {
                Kind::Tutorial => "tutorial game",
                Kind::FirstTutorial => "game of an older tutorial",
                Kind::Game => "game that is not the tutorial",
            }
        );
        Ok(())
    }
}

/// Skip full JSON re-parsing when the file matches a stamp already validated
/// in this live session.
fn existing_cached(
    path: &Path,
    mut cache: Option<&mut BTreeMap<PathBuf, Stamp>>,
) -> Result<Option<(Vec<u8>, Stamp)>> {
    if !regular_file(path)? {
        if let Some(map) = cache.as_deref_mut() {
            map.remove(path);
        }
        return Ok(None);
    }
    let bytes = read(path)?;
    let len = bytes.len() as u64;
    let hash = hash_bytes(&bytes);
    if let Some(map) = cache.as_deref() {
        if let Some(&stamp) = map.get(path) {
            if stamp.matches(len, hash) {
                return Ok(Some((bytes, stamp)));
            }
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
        kind: match (parsed.first_tutorial(), parsed.tutorial) {
            (true, _) => Kind::FirstTutorial,
            (_, true) => Kind::Tutorial,
            _ => Kind::Game,
        },
    };
    if let Some(map) = cache {
        map.insert(path.to_path_buf(), stamp);
    }
    Ok(Some((bytes, stamp)))
}

pub struct Slot<'a> {
    pub path: &'a Path,
    pub data_dir: &'a Path,
    pub data: &'a Catalog,
}

impl Slot<'_> {
    /// Sibling paths for manual slots 1..=4.
    pub(crate) fn paths(path: &Path) -> [PathBuf; 4] {
        std::array::from_fn(|i| {
            let mut name = path.as_os_str().to_owned();
            if i > 0 {
                name.push(format!(".slot{}", i + 1));
            }
            PathBuf::from(name)
        })
    }

    /// Pick the newest nonempty valid save across `--autosave` and all four
    /// manual slots derived from `--save`. On a timestamp tie, manual wins
    /// over automatic and lower-numbered manual slots win over higher ones.
    pub(crate) fn latest_save(
        automatic: Option<&Path>,
        manual: Option<&Path>,
    ) -> Option<(PathBuf, SystemTime)> {
        let mut candidates: Vec<(PathBuf, SystemTime, u8)> = Vec::with_capacity(5);
        if let Some(auto) = automatic {
            if let Some(time) = checkpoint_time(auto) {
                candidates.push((auto.to_path_buf(), time, 0));
            }
        }
        if let Some(manual) = manual {
            for (i, path) in Self::paths(manual).into_iter().enumerate() {
                if let Some(time) = checkpoint_time(&path) {
                    if !candidates.iter().any(|(seen, _, _)| seen == &path) {
                        candidates.push((path, time, (4 - i) as u8));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        candidates
            .into_iter()
            .find(|(path, _, _)| has_valid_checkpoint(path))
            .map(|(path, time, _)| (path, time))
    }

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
        self.check_cached(None)
    }

    fn check_cached(&self, mut cache: Option<&mut BTreeMap<PathBuf, Stamp>>) -> Result<()> {
        let backup = self.validate()?;
        for path in [self.path, &backup] {
            existing_cached(path, cache.as_deref_mut())?;
            let (tmp, file) = Pending::create(path)?;
            drop(file);
            drop(tmp);
        }
        Ok(())
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        write_job(self.prepare(session, None, "manual")?, &mut BTreeMap::new())
    }

    fn prepare(
        &self,
        session: &Session,
        previous: Option<&Path>,
        reason: &'static str,
    ) -> Result<WriteJob> {
        let backup = self.validate()?;
        let bytes = match encode(self.data, session) {
            Ok(bytes) => bytes,
            Err(err) => {
                quarantine::write_prepare_failure(self.path, session, reason, &err);
                return Err(err);
            }
        };
        Ok(WriteJob {
            path: self.path.to_owned(),
            backup,
            stamp: Stamp::of(&bytes, Kind::of(session)),
            bytes,
            after: previous
                .filter(|path| *path != self.path)
                .and_then(checkpoint_time),
            journal: quarantine::RecoveryJournal::capture(session, reason),
        })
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

struct WriteJob {
    path: PathBuf,
    backup: PathBuf,
    bytes: Vec<u8>,
    stamp: Stamp,
    after: Option<SystemTime>,
    journal: quarantine::RecoveryJournal,
}

struct AsyncWriter {
    tx: std::sync::mpsc::SyncSender<WriteJob>,
    rx: std::sync::mpsc::Receiver<Result<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
    outstanding: bool,
}

/// Manual, periodic and exit saves use the same publication rules, whether
/// the caller writes immediately or sends the work to the background thread.
fn write_job(job: WriteJob, cache: &mut BTreeMap<PathBuf, Stamp>) -> Result<()> {
    let result = write_job_inner(&job, cache);
    if let Err(ref err) = result {
        quarantine::write_failure(&job.path, &job.journal, err, Some(&job.bytes));
    }
    result
}

fn write_job_inner(job: &WriteJob, cache: &mut BTreeMap<PathBuf, Stamp>) -> Result<()> {
    let previous = existing_cached(&job.path, Some(cache))?;
    if let Some((old, stamp)) = &previous {
        stamp.check_kind(&job.path, job.stamp.kind)?;
        if *old == job.bytes {
            // A replay can return to exactly the previous checkpoint. Make
            // it the resume target without rotating a distinct backup.
            if let Some(time) = job.after {
                if job.path.symlink_metadata()?.modified()? <= time {
                    Pending::write_after(&job.path, &job.bytes, job.after)?
                        .publish(&job.path, Some(old))?;
                }
            }
            return Ok(());
        }
    }
    parse(&job.bytes).context("save self-check failed")?;
    let previous_backup = existing_cached(&job.backup, Some(cache))?;
    let prev_bytes = previous.as_ref().map(|(old, _)| old.as_slice());
    let prev_bak_bytes = previous_backup.as_ref().map(|(old, _)| old.as_slice());
    let next = Pending::write_after(&job.path, &job.bytes, job.after)?;
    if let Some((old, old_stamp)) = &previous {
        let written = Pending::write(&job.backup, old)?.publish(&job.backup, prev_bak_bytes);
        if written.is_ok() {
            cache.insert(job.backup.clone(), *old_stamp);
        } else {
            cache.remove(&job.backup);
        }
        written?;
    }
    let published = next.publish(&job.path, prev_bytes);
    if published.is_ok() {
        cache.insert(job.path.clone(), job.stamp);
    } else {
        cache.remove(&job.path);
    }
    published
}

pub struct Autosave<'a> {
    primary: &'a Path,
    slot: Option<Slot<'a>>,
    active_slot: Option<PathBuf>,
    saved_at: u64,
    zone: String,
    retry_needed: bool,
    verified: std::sync::Arc<std::sync::Mutex<BTreeMap<PathBuf, Stamp>>>,
    writer: RefCell<Option<AsyncWriter>>,
}

impl Drop for Autosave<'_> {
    fn drop(&mut self) {
        if let Some(mut writer) = self.writer.borrow_mut().take() {
            if writer.outstanding {
                let _ = writer.rx.recv();
                writer.outstanding = false;
            }
            drop(writer.tx);
            if let Some(handle) = writer.handle.take() {
                let _ = handle.join();
            }
        }
    }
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
            auto.check_cached(Some(&mut verified))
                .with_context(|| format!("checking autosave path {}", auto.path.display()))?;
        }
        // Refuse at the start, not when the game is over and must be saved.
        for slot in slot.iter().chain([manual]) {
            if let Some((_, stamp)) = existing_cached(slot.path, Some(&mut verified))? {
                stamp.check_kind(slot.path, Kind::of(session))?;
            }
        }
        Ok(Self {
            primary: manual.path,
            slot,
            active_slot: None,
            saved_at: session.mission.world.elapsed_moves(),
            zone: session.mission.world.active_zone().to_owned(),
            retry_needed: false,
            verified: std::sync::Arc::new(std::sync::Mutex::new(verified)),
            writer: RefCell::new(None),
        })
    }

    /// Join any in-flight background autosave and surface its error.
    pub fn flush(&self) -> Result<()> {
        let mut guard = self.writer.borrow_mut();
        let mut exited = false;
        let outcome = if let Some(writer) = guard.as_mut() {
            if writer.outstanding {
                writer.outstanding = false;
                match writer.rx.recv() {
                    Ok(res) => Some(res),
                    Err(_) => {
                        exited = true;
                        Some(Err(anyhow::anyhow!("autosave worker exited")))
                    }
                }
            } else {
                None
            }
        } else {
            None
        };
        if exited {
            if let Some(mut writer) = guard.take() {
                drop(writer.tx);
                if let Some(handle) = writer.handle.take() {
                    let _ = handle.join();
                }
            }
        }
        if let Some(res) = outcome {
            res?;
        }
        Ok(())
    }

    fn save_background(&self, session: &Session) -> Result<()> {
        let Some(slot) = &self.slot else {
            return Ok(());
        };
        self.flush()?;
        let job = slot.prepare(session, Some(self.primary), "autosave")?;
        let mut guard = self.writer.borrow_mut();
        if guard.is_none() {
            let (tx, rx_job) = std::sync::mpsc::sync_channel::<WriteJob>(1);
            let (tx_done, rx) = std::sync::mpsc::sync_channel::<Result<()>>(1);
            let cache = std::sync::Arc::clone(&self.verified);
            let handle = std::thread::Builder::new()
                .name("crt-autosave".into())
                .spawn(move || {
                    while let Ok(job) = rx_job.recv() {
                        let res = {
                            let mut guard = cache
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            write_job(job, &mut guard)
                        };
                        if tx_done.send(res).is_err() {
                            break;
                        }
                    }
                })
                .context("spawning autosave worker")?;
            *guard = Some(AsyncWriter {
                tx,
                rx,
                handle: Some(handle),
                outstanding: false,
            });
        }
        let sent = {
            let writer = guard.as_mut().expect("initialized");
            match writer.tx.send(job) {
                Ok(()) => {
                    writer.outstanding = true;
                    Ok(())
                }
                Err(_) => Err(anyhow::anyhow!("autosave worker exited")),
            }
        };
        if sent.is_err() {
            if let Some(mut writer) = guard.take() {
                drop(writer.tx);
                if let Some(handle) = writer.handle.take() {
                    let _ = handle.join();
                }
            }
        }
        sent
    }

    /// Record the manual slot path after a successful in-game slot save or load.
    pub(crate) fn set_active_slot(&mut self, path: &Path) {
        self.active_slot = Some(path.to_path_buf());
    }

    /// Return the manual slot chosen during play, if any.
    pub(crate) fn active_slot(&self) -> Option<&Path> {
        self.active_slot.as_deref()
    }

    /// Persist a normal client exit to `active`, validating alternate-slot
    /// isolation when the player switched away from `manual.path`.
    pub(crate) fn save_exit_slot(
        &self,
        manual: &Slot<'_>,
        active: &Path,
        load: Option<&Path>,
        session: &Session,
    ) -> Result<()> {
        self.flush()?;
        if active == manual.path {
            manual.save(session)
        } else {
            self.check_alternate(active, load)?;
            let target = Slot {
                path: active,
                data: manual.data,
                data_dir: manual.data_dir,
            };
            self.save_slot(&target, session)
        }
        .with_context(|| format!("saving {}", active.display()))
    }

    /// A checkpoint restored from the automatic path has no manual slot identity.
    pub(crate) fn loaded_from_auto(&self, load: Option<&Path>) -> Result<bool> {
        match (&self.slot, load) {
            (Some(auto), Some(source)) => Ok(absolute(auto.path)? == absolute(source)?),
            _ => Ok(false),
        }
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

    /// Whether the background thread still has a save to finish.
    fn writing(&self) -> bool {
        self.writer.borrow().as_ref().is_some_and(|w| w.outstanding)
    }

    fn poll_background(&mut self) -> Result<()> {
        let outcome = {
            let mut guard = self.writer.borrow_mut();
            let mut exited = false;
            let res = if let Some(writer) = guard.as_mut() {
                if writer.outstanding {
                    match writer.rx.try_recv() {
                        Ok(res) => {
                            writer.outstanding = false;
                            Some(res)
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => None,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            writer.outstanding = false;
                            exited = true;
                            Some(Err(anyhow::anyhow!("autosave worker exited")))
                        }
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if exited {
                if let Some(mut writer) = guard.take() {
                    drop(writer.tx);
                    if let Some(handle) = writer.handle.take() {
                        let _ = handle.join();
                    }
                }
            }
            res
        };
        if let Some(Err(err)) = outcome {
            self.retry_needed = true;
            return Err(err);
        }
        Ok(())
    }

    pub(crate) fn reset_interval(&mut self, game: &Session) {
        self.retry_needed = false;
        self.saved_at = game.mission.world.elapsed_moves();
        game.mission.world.active_zone().clone_into(&mut self.zone);
    }

    /// Called after live input only. A fresh run starts a new interval. A
    /// rejected crossing and free cursor movement cannot advance the clock.
    /// Never overwrites a living checkpoint once the survivor is dead.
    pub fn after_input(&mut self, session: &Session) -> Result<()> {
        if self.slot.is_none() {
            return Ok(());
        }
        if session.mission.phase == crate::mission::Phase::Dead {
            self.poll_background()?;
            return Ok(());
        }
        let now = session.mission.world.elapsed_moves();
        let zone = session.mission.world.active_zone();
        if now == 0 {
            self.retry_needed = false;
            self.saved_at = 0;
            zone.clone_into(&mut self.zone);
            return Ok(());
        }
        self.poll_background()?;
        // A slow disk can hold the last save for seconds. The game goes on, and
        // the first input after that save makes the next one if it is due.
        if self.writing() {
            return Ok(());
        }
        if self.retry_needed
            || self.zone != zone
            || now.saturating_sub(self.saved_at) >= u64::from(MOVES_PER_TURN) * 60
        {
            let saved = if !cfg!(test)
                && crt_core::parallel::ParallelConfig::current()
                    .threads_for(crt_core::parallel::PoolKind::Turn)
                    > 1
            {
                self.save_background(session)
            } else {
                self.save_for_resume(session, Some(self.primary))
            };
            if let Err(err) = saved {
                self.retry_needed = true;
                return Err(err);
            }
            self.retry_needed = false;
            self.saved_at = now;
            zone.clone_into(&mut self.zone);
        }
        Ok(())
    }

    /// Saves an arbitrary manual or alternate slot while reusing this
    /// session's verified `(len, hash)` stamp cache instead of re-parsing
    /// previously validated files from disk.
    pub(crate) fn save_slot(&self, slot: &Slot<'_>, session: &Session) -> Result<()> {
        self.save_slot_after(slot, session, None, "slot")
    }

    /// A player who explicitly saves slot one has chosen it for the next
    /// resume, including when its bytes already match the current game.
    pub(crate) fn save_primary(&self, slot: &Slot<'_>, session: &Session) -> Result<()> {
        self.save_slot_after(slot, session, self.slot.as_ref().map(|s| s.path), "manual")
    }

    fn save_slot_after(
        &self,
        slot: &Slot<'_>,
        session: &Session,
        previous: Option<&Path>,
        reason: &'static str,
    ) -> Result<()> {
        self.flush()?;
        let job = slot.prepare(session, previous, reason)?;
        let mut cache = self
            .verified
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        write_job(job, &mut cache)
    }

    /// Both interactive exits and successful headless replays pass here.
    pub fn save(&self, session: &Session) -> Result<()> {
        self.save_for_resume(session, None)
    }

    /// A new character, resumed autosave or alternate slot takes priority
    /// over an inactive first slot, even if the system clock moved back.
    pub(crate) fn save_for_resume(&self, session: &Session, primary: Option<&Path>) -> Result<()> {
        if let Some(slot) = &self.slot {
            self.save_slot_after(slot, session, primary, "autosave")
                .with_context(|| format!("autosaving {}", slot.path.display()))?;
        }
        Ok(())
    }
}
