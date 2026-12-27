//! Temporary guest storage and the lifetime of one anonymous player.
//! Directory names are public identifiers, independent of the private cookie.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::Result;

use super::auth::{fill_random, hex_encode};

/// Discard an unused launch quickly, e.g. when the browser refuses cookies.
const JOIN_TIMEOUT: Duration = Duration::from_secs(60);

/// Only remove a directory that this process successfully created.
#[derive(Debug)]
pub(super) struct TemporaryDir(pub(super) PathBuf);

impl TemporaryDir {
    pub(super) fn create(parent: &Path) -> Result<Self> {
        let mut nonce = [0; 8];
        fill_random(&mut nonce)?;
        let path = parent.join(format!("guest-{}", hex_encode(&nonce)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TemporaryDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("crt --lobby: failed to remove temporary guest data: {error}");
            }
        }
    }
}

/// The registry and room share a lease so deletion always follows the last
/// save writer. Watching, polling status and staying in the lobby never renew it.
#[derive(Debug)]
pub(super) struct Guest {
    directory: TemporaryDir,
    idle: Duration,
    expires: Mutex<Option<Instant>>,
}

impl Guest {
    pub(super) fn create(saves: &Path, idle: Duration) -> Result<Self> {
        Ok(Self {
            directory: TemporaryDir::create(saves)?,
            idle,
            expires: Mutex::new(Some(Instant::now() + idle.min(JOIN_TIMEOUT))),
        })
    }

    pub(super) fn id(&self) -> &str {
        self.directory.0.file_name().unwrap().to_str().unwrap()
    }

    pub(super) fn is_live(&self, player_connected: bool) -> bool {
        self.is_live_at(Instant::now(), player_connected)
    }

    fn is_live_at(&self, now: Instant, player_connected: bool) -> bool {
        let Ok(mut expires) = self.expires.lock() else {
            return false;
        };
        let Some(deadline) = *expires else {
            return false;
        };
        if now >= deadline {
            *expires = None;
            return false;
        }
        if player_connected {
            *expires = Some(now + self.idle);
        }
        true
    }

    pub(super) fn revoke(&self) {
        if let Ok(mut expires) = self.expires.lock() {
            *expires = None;
        }
    }
}

/// Simulate both deadlines without sleeping. Only a player that joins in time
/// gets the full reconnect window, and a late connection cannot revive a save.
#[cfg(all(test, unix))]
#[test]
fn unused_launch_expires_before_a_played_game() {
    let idle = Duration::from_secs(1800);
    let unused = Guest::create(&std::env::temp_dir(), idle).unwrap();
    let played = Guest::create(&std::env::temp_dir(), idle).unwrap();
    let now = Instant::now();
    assert!(played.is_live_at(now, true));
    assert!(!unused.is_live_at(now + JOIN_TIMEOUT, false));
    assert!(!unused.is_live_at(now + JOIN_TIMEOUT, true));
    assert!(played.is_live_at(now + JOIN_TIMEOUT, false));
    assert!(!played.is_live_at(now + idle, false));
}
