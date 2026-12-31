//! Bounded, atomic sidecar quarantine for failed saves, autosaves, and
//! self-checks. Never touches the active checkpoint or `.bak`, and uses a
//! non-16-hex sibling filename so guest save-count limits stay unaffected.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::{Session, VERSION};

pub(crate) const RECOVERY_FORMAT: &str = "crt-recovery-v1";
pub(crate) const RECOVERY_SUFFIX: &str = ".recovery.json";
/// Hard upper bound on a single sidecar recovery file on disk (8 MiB).
pub(crate) const MAX_RECOVERY_BYTES: usize = 8 * 1024 * 1024;
/// Bounded tail of recent command journal retained for crash/save recovery.
pub(crate) const MAX_RECOVERY_JOURNAL_BYTES: usize = 64 * 1024;
/// Bounded error chain text recorded inside the recovery envelope.
const MAX_RECOVERY_ERROR_BYTES: usize = 4 * 1024;

/// Compact copy of session metadata captured before a save leaves the session
/// thread (safe to move into the background autosave worker).
#[derive(Clone, Debug)]
pub(super) struct RecoveryJournal {
    pub(super) reason: &'static str,
    pub(super) timestamp_epoch: u64,
    pub(super) elapsed_moves: u64,
    pub(super) zone: String,
    pub(super) actions_total: usize,
    pub(super) recent_commands: String,
    pub(super) commands_truncated: bool,
}

impl RecoveryJournal {
    pub(super) fn capture(session: &Session<'_>, reason: &'static str) -> Self {
        let (recent, _) = session.recent_commands();
        let (tail, commands_truncated) = tail_utf8(recent, MAX_RECOVERY_JOURNAL_BYTES);
        let timestamp_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self {
            reason,
            timestamp_epoch,
            elapsed_moves: session.mission.world.elapsed_moves(),
            zone: session.mission.world.active_zone().to_owned(),
            actions_total: session.commands().len(),
            recent_commands: tail.to_owned(),
            commands_truncated,
        }
    }
}

/// On-disk JSON format for `<save>.recovery.json`.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RecoveryRecord<'a> {
    pub(crate) format: &'static str,
    pub(crate) version: &'static str,
    pub(crate) reason: &'a str,
    pub(crate) error: String,
    pub(crate) target: String,
    pub(crate) timestamp_epoch: u64,
    pub(crate) elapsed_moves: u64,
    pub(crate) zone: &'a str,
    pub(crate) actions_total: usize,
    pub(crate) recent_commands: &'a str,
    pub(crate) commands_truncated: bool,
    pub(crate) snapshot_kind: &'a str,
    pub(crate) snapshot_bytes: Option<usize>,
    pub(crate) snapshot_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) snapshot: Option<&'a str>,
}

/// Sibling sidecar filename `<name>.recovery.json` (never 16 lowercase hex).
pub(super) fn recovery_path(target: &Path) -> Result<PathBuf> {
    let mut name = target
        .file_name()
        .context("missing save file name")?
        .to_owned();
    name.push(RECOVERY_SUFFIX);
    Ok(target.with_file_name(name))
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn prefix_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn tail_utf8(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut start = text.len() - max_bytes;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    (&text[start..], true)
}

/// Writer that refuses to grow beyond `max` bytes without panicking.
struct BoundedWriter {
    bytes: Vec<u8>,
    max: usize,
    full: bool,
}

impl BoundedWriter {
    fn new(max: usize) -> Self {
        Self {
            bytes: Vec::new(),
            max,
            full: false,
        }
    }
}

impl Write for BoundedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.full || buf.len() > self.max.saturating_sub(self.bytes.len()) {
            self.full = true;
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "recovery buffer full",
            ));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn create(dest: &Path) -> Result<(Self, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut name = dest
            .file_name()
            .context("missing recovery file name")?
            .to_owned();
        name.push(format!(".{}.{seq}.tmp", std::process::id()));
        let tmp = dest.with_file_name(name);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts.open(&tmp)?;
        Ok((Self { path: tmp }, file))
    }

    fn publish(self, dest: &Path) -> Result<()> {
        fs::rename(&self.path, dest)?;
        drop(self);
        #[cfg(unix)]
        if let Ok(dir) = File::open(parent_dir(dest)) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn encode_bounded(
    target: &Path,
    journal: &RecoveryJournal,
    error_text: &str,
    snapshot_kind: &str,
    bytes: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let target_name = target
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let error = prefix_utf8(error_text, MAX_RECOVERY_ERROR_BYTES).to_owned();

    if let Some(raw) = bytes {
        if raw.len() <= MAX_RECOVERY_BYTES {
            let text = String::from_utf8_lossy(raw);
            let record = RecoveryRecord {
                format: RECOVERY_FORMAT,
                version: VERSION,
                reason: journal.reason,
                error: error.clone(),
                target: target_name.clone(),
                timestamp_epoch: journal.timestamp_epoch,
                elapsed_moves: journal.elapsed_moves,
                zone: &journal.zone,
                actions_total: journal.actions_total,
                recent_commands: &journal.recent_commands,
                commands_truncated: journal.commands_truncated,
                snapshot_kind,
                snapshot_bytes: Some(raw.len()),
                snapshot_truncated: false,
                snapshot: Some(text.as_ref()),
            };
            let mut out = BoundedWriter::new(MAX_RECOVERY_BYTES);
            if serde_json::to_writer(&mut out, &record).is_ok() && !out.full {
                return Ok(out.bytes);
            }
        }
    }

    let truncated = RecoveryRecord {
        format: RECOVERY_FORMAT,
        version: VERSION,
        reason: journal.reason,
        error,
        target: target_name,
        timestamp_epoch: journal.timestamp_epoch,
        elapsed_moves: journal.elapsed_moves,
        zone: &journal.zone,
        actions_total: journal.actions_total,
        recent_commands: &journal.recent_commands,
        commands_truncated: journal.commands_truncated,
        snapshot_kind,
        snapshot_bytes: bytes.map(<[u8]>::len),
        snapshot_truncated: bytes.is_some(),
        snapshot: None,
    };
    let mut out = BoundedWriter::new(MAX_RECOVERY_BYTES);
    serde_json::to_writer(&mut out, &truncated).context("encoding truncated recovery record")?;
    Ok(out.bytes)
}

fn write_atomic(
    target: &Path,
    journal: &RecoveryJournal,
    error_text: &str,
    snapshot_kind: &str,
    bytes: Option<&[u8]>,
) -> Result<PathBuf> {
    let dest = recovery_path(target)?;
    let encoded = encode_bounded(target, journal, error_text, snapshot_kind, bytes)?;
    let (tmp, mut file) = TempFile::create(&dest)?;
    file.write_all(&encoded)?;
    file.sync_all()?;
    tmp.publish(&dest)?;
    Ok(dest)
}

/// Quarantine rejected checkpoint bytes and command journal on any save,
/// autosave, disconnect, or self-check failure. Best-effort: never panics and
/// never masks the original save error.
pub(super) fn write_failure(
    target: &Path,
    journal: &RecoveryJournal,
    error: &anyhow::Error,
    bytes: Option<&[u8]>,
) -> Option<PathBuf> {
    let error_text = format!("{error:#}");
    let kind = if bytes.is_some() {
        "checkpoint"
    } else {
        "none"
    };
    match write_atomic(target, journal, &error_text, kind, bytes) {
        Ok(path) => {
            eprintln!(
                "Warning! Save failed for {} ({error_text}). Original file kept; recovery snapshot written to {}.",
                target.display(),
                path.display()
            );
            Some(path)
        }
        Err(write_err) => {
            eprintln!(
                "Warning! Save failed for {} ({error_text}), and recovery file could not be written ({write_err:#}).",
                target.display()
            );
            None
        }
    }
}

/// Quarantine state when `checkpoint::encode` itself fails before producing
/// bytes. Tries to capture `world.snapshot()` if it fits within the cap;
/// always retains the bounded command journal.
pub(super) fn write_prepare_failure(
    target: &Path,
    session: &Session<'_>,
    reason: &'static str,
    error: &anyhow::Error,
) -> Option<PathBuf> {
    let journal = RecoveryJournal::capture(session, reason);
    let mut error_text = format!("{error:#}");
    let (world_bytes, kind) = match session.mission.world.snapshot() {
        Ok(snap) => {
            let mut buf = BoundedWriter::new(MAX_RECOVERY_BYTES);
            match serde_json::to_writer(&mut buf, &snap) {
                Ok(()) if !buf.full => (Some(buf.bytes), "world"),
                Ok(()) | Err(_) => {
                    error_text.push_str(" (world snapshot exceeded recovery cap)");
                    (None, "world_truncated")
                }
            }
        }
        Err(snap_err) => {
            error_text.push_str(&format!(" (world snapshot failed: {snap_err:#})"));
            (None, "none")
        }
    };
    let bytes = world_bytes.as_deref();
    match write_atomic(target, &journal, &error_text, kind, bytes) {
        Ok(path) => {
            eprintln!(
                "Warning! Save preparation failed for {} ({error_text}). Original file kept; recovery snapshot written to {}.",
                target.display(),
                path.display()
            );
            Some(path)
        }
        Err(write_err) => {
            eprintln!(
                "Warning! Save preparation failed for {} ({error_text}), and recovery file could not be written ({write_err:#}).",
                target.display()
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::Start;
    use crt_core::Survivor;

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "crt-quarantine-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What: a failed save writes a bounded, valid JSON recovery file under a
    /// non-16-hex sibling name, preserves UTF-8 boundaries when truncating the
    /// command journal, and caps oversized snapshots without exceeding 8 MiB.
    /// Why: failed saves must never lose recovery context or fill disk.
    /// How: test both a small lossless snapshot and a 9 MiB synthetic payload,
    /// then re-run to confirm repeated failures overwrite the single sidecar.
    #[test]
    fn recovery_file_is_lossless_when_small_and_capped_when_oversized() {
        let tmp = Sandbox::new();
        let target = tmp.0.join("character.json");
        fs::write(&target, b"keep-me").unwrap();

        let data = crate::tests::catalog();
        let mut game = Session::new(
            Start {
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        game.replay("55").unwrap();
        let journal = RecoveryJournal::capture(&game, "manual");
        let small = br#"{"game":{"ok":false},"checksum":0}"#;
        let path = write_failure(
            &target,
            &journal,
            &anyhow::anyhow!("simulated self-check failure"),
            Some(small),
        )
        .unwrap();
        let fname = path.file_name().unwrap().to_str().unwrap();
        assert_eq!(fname, "character.json.recovery.json");
        assert!(fname.len() != 16);
        assert_eq!(fs::read(&target).unwrap(), b"keep-me");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let parsed: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(parsed["format"], RECOVERY_FORMAT);
        assert_eq!(parsed["reason"], "manual");
        assert_eq!(parsed["snapshot_bytes"], small.len());
        assert_eq!(parsed["snapshot_truncated"], false);
        assert_eq!(parsed["snapshot"], std::str::from_utf8(small).unwrap());
        assert!(parsed["recent_commands"].as_str().unwrap().contains("55"));

        let oversized = vec![b'x'; MAX_RECOVERY_BYTES + 1024 * 1024];
        let path2 = write_failure(
            &target,
            &journal,
            &anyhow::anyhow!("too large"),
            Some(&oversized),
        )
        .unwrap();
        assert_eq!(path2, path);
        let raw = fs::read(&path2).unwrap();
        assert!(raw.len() <= MAX_RECOVERY_BYTES);
        let parsed2: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed2["snapshot_bytes"], oversized.len());
        assert_eq!(parsed2["snapshot_truncated"], true);
        assert!(parsed2.get("snapshot").is_none());
        assert_eq!(fs::read(&target).unwrap(), b"keep-me");
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 2);

        let korean = "가".repeat(30_000);
        let (tail, truncated) = tail_utf8(&korean, MAX_RECOVERY_JOURNAL_BYTES);
        assert!(truncated);
        assert!(tail.len() <= MAX_RECOVERY_JOURNAL_BYTES);
        assert!(tail.chars().all(|c| c == '가'));
    }

    /// What: when `encode` fails before producing bytes, `write_prepare_failure`
    /// still writes a valid recovery sidecar containing the journal and world
    /// snapshot without altering the existing save file.
    /// Why: pre-serialization save failures must remain recoverable.
    /// How: invoke `write_prepare_failure` on a live session beside an existing
    /// save file and check both the original file and the sidecar payload.
    #[test]
    fn prepare_failure_captures_world_snapshot_and_journal() {
        let tmp = Sandbox::new();
        let target = tmp.0.join("autosave.json");
        fs::write(&target, b"last-good").unwrap();
        let data = crate::tests::catalog();
        let mut game = Session::new(
            Start {
                seed: Some(9),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        game.replay("5").unwrap();
        let path = write_prepare_failure(
            &target,
            &game,
            "autosave",
            &anyhow::anyhow!("encode failed"),
        )
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"last-good");
        let parsed: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(parsed["reason"], "autosave");
        assert_eq!(parsed["snapshot_kind"], "world");
        assert_eq!(parsed["snapshot_truncated"], false);
        assert!(
            parsed["snapshot"].as_str().unwrap().contains("\"world\"")
                || parsed["snapshot"].as_str().unwrap().contains("\"player\"")
        );
    }
}
