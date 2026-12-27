//! Pure-Rust account authentication, PBKDF2-HMAC-SHA256 password hashing,
//! and cookie-backed session management for `crt --lobby`.
//!
//! Zero external crates and zero `unsafe` code (workspace forbids unsafe).

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{super::http::Request, guest::Guest};

/// Production PBKDF2-HMAC-SHA256 iteration count (balances security and
/// responsive login on headless hosts).
pub(super) const DEFAULT_PBKDF2_ITERS: u32 = 60_000;
/// Absolute session lifetime (12 hours).
pub(super) const SESSION_TTL_SECS: u64 = 12 * 3600;
/// Maximum concurrent login sessions per account.
const MAX_SESSIONS_PER_USER: usize = 4;
/// Maximum concurrent login sessions across the lobby.
const MAX_TOTAL_SESSIONS: usize = 128;
/// Consecutive failed logins before cooldown applies.
const MAX_LOGIN_FAILURES: u32 = 5;
/// Cooldown duration after `MAX_LOGIN_FAILURES` bad passwords.
const LOGIN_COOLDOWN: Duration = Duration::from_secs(15);
/// Maximum persisted account records in `accounts.json`.
const MAX_ACCOUNTS: usize = 1024;
/// SHA-256 initial state constants (FIPS 180-4 §5.3.3).
const SHA256_H: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];
/// SHA-256 round constants (FIPS 180-4 §4.2.2).
const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Current Unix timestamp in seconds.
pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Computes SHA-256 digest (FIPS 180-4) purely in safe Rust.
pub(super) fn sha256(input: &[u8]) -> [u8; 32] {
    let mut msg = Vec::with_capacity(input.len() + 72);
    msg.extend_from_slice(input);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h = SHA256_H;
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let next = [a, b, c, d, e, f, g, hh];
        for (slot, delta) in h.iter_mut().zip(next) {
            *slot = slot.wrapping_add(delta);
        }
    }

    let mut out = [0u8; 32];
    for (dst, word) in out.chunks_exact_mut(4).zip(h) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Computes HMAC-SHA256 (RFC 2104).
pub(super) fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let digest = sha256(key);
        k[..32].copy_from_slice(&digest);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    for byte in k {
        inner.push(byte ^ 0x36);
    }
    inner.extend_from_slice(msg);
    let inner_hash = sha256(&inner);

    let mut outer = [0u8; 64 + 32];
    for (dst, byte) in outer[..64].iter_mut().zip(k) {
        *dst = byte ^ 0x5c;
    }
    outer[64..].copy_from_slice(&inner_hash);
    sha256(&outer)
}

/// Computes a 32-byte PBKDF2-HMAC-SHA256 derived key (RFC 2898 §5.2).
pub(super) fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut first = Vec::with_capacity(salt.len() + 4);
    first.extend_from_slice(salt);
    first.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &first);
    let mut out = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for (dst, src) in out.iter_mut().zip(u) {
            *dst ^= src;
        }
    }
    out
}

/// Constant-time equality comparison for equal-length secrets/digests.
pub(super) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(super) fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

pub(super) fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

/// Fills `buf` from `/dev/urandom` on Unix.
pub(super) fn fill_random(buf: &mut [u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::{fs::File, io::Read};
        let mut f = File::open("/dev/urandom").context("cannot open /dev/urandom")?;
        f.read_exact(buf).context("cannot read random bytes")?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = buf;
        bail!("cryptographic random source unavailable on this platform")
    }
}

/// Validates a player username and returns `(display_name, canonical_lowercase)`.
pub(super) fn validate_username(raw: &str) -> Result<(String, String)> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    ensure!(
        (2..=24).contains(&bytes.len()),
        "Username must be 2 to 24 ASCII characters."
    );
    ensure!(
        bytes[0].is_ascii_alphanumeric(),
        "Username must start with a letter or digit."
    );
    ensure!(
        bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-'),
        "Username may contain only letters, digits, '_' and '-'."
    );
    Ok((trimmed.to_owned(), trimmed.to_ascii_lowercase()))
}

/// Validates password bounds without restricting legitimate passphrases.
pub(super) fn validate_password(raw: &str) -> Result<()> {
    let len = raw.chars().count();
    ensure!(
        (4..=128).contains(&len),
        "Password must be between 4 and 128 characters."
    );
    Ok(())
}

/// Sets restrictive POSIX permissions (`0700` dir / `0600` file) on Unix.
pub(super) fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// Writes bytes atomically via a sibling temp file with `0600` permissions.
pub(super) fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        set_mode(parent, 0o700);
    }
    let mut nonce = [0u8; 8];
    fill_random(&mut nonce)?;
    let tmp = path.with_extension(format!("tmp-{}", hex_encode(&nonce)));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write_res = (|| -> Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    set_mode(&tmp, 0o600);
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AccountRecord {
    display: String,
    salt_hex: String,
    hash_hex: String,
    iterations: u32,
    created_epoch: u64,
}

#[derive(Clone, Debug)]
pub(super) struct UserSession {
    pub user: String,
    pub display: String,
    pub expires_epoch: u64,
    pub guest: Option<Arc<Guest>>,
}

struct Inner {
    accounts: BTreeMap<String, AccountRecord>,
    sessions: BTreeMap<String, UserSession>,
    failures: BTreeMap<String, (u32, Instant)>,
}

/// Outcome of `logout`, returning the revoked canonical username and token.
#[derive(Clone, Debug)]
pub(super) struct RevokedSession {
    pub user: String,
    pub token: String,
}

/// Thread-safe persistent account store and in-memory session registry.
pub(super) struct AuthStore {
    accounts_path: PathBuf,
    iterations: u32,
    secure_cookie: bool,
    pub(super) guest_idle: Option<Duration>,
    persist_lock: Mutex<()>,
    inner: Mutex<Inner>,
}

impl AuthStore {
    pub(super) fn open_with_iters(
        lobby_dir: &Path,
        secure_cookie: bool,
        iterations: u32,
    ) -> Result<Self> {
        fs::create_dir_all(lobby_dir)?;
        set_mode(lobby_dir, 0o700);
        let accounts_path = lobby_dir.join("accounts.json");
        let accounts = if accounts_path.exists() {
            let meta = fs::symlink_metadata(&accounts_path)?;
            ensure!(meta.is_file(), "accounts.json must be a regular file");
            let raw = fs::read(&accounts_path).context("reading lobby accounts.json")?;
            serde_json::from_slice(&raw).context("parsing lobby accounts.json")?
        } else {
            BTreeMap::new()
        };
        Ok(Self {
            accounts_path,
            iterations: iterations.max(1),
            secure_cookie,
            guest_idle: None,
            persist_lock: Mutex::new(()),
            inner: Mutex::new(Inner {
                accounts,
                sessions: BTreeMap::new(),
                failures: BTreeMap::new(),
            }),
        })
    }

    pub(super) fn cookie_name(&self) -> &'static str {
        match (self.guest_idle.is_some(), self.secure_cookie) {
            (true, true) => "__Host-crt_guest",
            (true, false) => "crt_guest",
            (false, true) => "__Host-crt_lobby",
            (false, false) => "crt_lobby",
        }
    }

    pub(super) fn set_cookie_header(&self, token: &str) -> String {
        let name = self.cookie_name();
        let secure = if self.secure_cookie { "; Secure" } else { "" };
        let mut cookie = format!("{name}={token}; Path=/; HttpOnly; SameSite=Strict{secure}");
        // A guest cookie ends with the browser session. The server also
        // enforces an idle timeout independent of browser session restore.
        if self.guest_idle.is_none() {
            cookie.push_str(&format!("; Max-Age={SESSION_TTL_SECS}"));
        }
        cookie
    }

    pub(super) fn clear_cookie_header(&self) -> String {
        let name = self.cookie_name();
        if self.secure_cookie {
            format!("{name}=; Path=/; HttpOnly; SameSite=Strict; Secure; Max-Age=0")
        } else {
            format!("{name}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
        }
    }

    /// Extracts the single session cookie matching `name`, failing closed if
    /// duplicate cookies share the same name.
    pub(super) fn extract_cookie(&self, req: &Request) -> Option<String> {
        let target = self.cookie_name();
        let raw = req.header("cookie")?;
        let mut found: Option<String> = None;
        for part in raw.split(';') {
            let trimmed = part.trim();
            let Some((k, v)) = trimmed.split_once('=') else {
                continue;
            };
            if k.trim() == target {
                if found.is_some() {
                    return None;
                }
                let val = v.trim();
                if val.len() == 64 && val.bytes().all(|b| b.is_ascii_hexdigit()) {
                    found = Some(val.to_ascii_lowercase());
                } else {
                    return None;
                }
            }
        }
        found
    }

    fn prune_locked(inner: &mut Inner, now: u64) {
        inner.sessions.retain(|_, s| match &s.guest {
            Some(guest) => guest.is_live(false),
            None => s.expires_epoch > now,
        });
    }

    pub(super) fn expire_guests(&self) {
        if self.guest_idle.is_some() {
            if let Ok(mut inner) = self.inner.lock() {
                Self::prune_locked(&mut inner, unix_now());
            }
        }
    }

    /// Reserve an anonymous identity only after the play request is valid.
    /// If the room cannot start, dropping the ticket frees the session.
    pub(super) fn begin_guest(&self, saves: &Path) -> Result<GuestTicket<'_>> {
        let idle = self.guest_idle.context("guest mode is off")?;
        let guest = Arc::new(Guest::create(saves, idle)?);
        let id = guest.id().to_owned();
        let user = UserSession {
            user: id.clone(),
            display: id,
            expires_epoch: 0,
            guest: Some(guest),
        };
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("auth lock poisoned"))?;
        Self::prune_locked(&mut inner, unix_now());
        let token = Self::insert_session(&mut inner, user.clone())?;
        Ok(GuestTicket {
            store: self,
            token: Some(token),
            user,
        })
    }

    fn issue_session_locked(
        inner: &mut Inner,
        canonical: &str,
        display: &str,
        now: u64,
    ) -> Result<String> {
        Self::prune_locked(inner, now);
        let user_count = inner
            .sessions
            .values()
            .filter(|s| s.user == canonical)
            .count();
        if user_count >= MAX_SESSIONS_PER_USER {
            if let Some(oldest) = inner
                .sessions
                .iter()
                .filter(|(_, s)| s.user == canonical)
                .min_by_key(|(_, s)| s.expires_epoch)
                .map(|(k, _)| k.clone())
            {
                inner.sessions.remove(&oldest);
            }
        }
        Self::insert_session(
            inner,
            UserSession {
                user: canonical.to_owned(),
                display: display.to_owned(),
                expires_epoch: now.saturating_add(SESSION_TTL_SECS),
                guest: None,
            },
        )
    }

    fn insert_session(inner: &mut Inner, user: UserSession) -> Result<String> {
        ensure!(
            inner.sessions.len() < MAX_TOTAL_SESSIONS,
            "Too many active sessions."
        );
        let mut bytes = [0u8; 32];
        fill_random(&mut bytes)?;
        let token = hex_encode(&bytes);
        ensure!(
            !inner.sessions.contains_key(&token),
            "Session token collision."
        );
        inner.sessions.insert(token.clone(), user);
        Ok(token)
    }

    pub(super) fn register(
        &self,
        username: &str,
        password: &str,
    ) -> Result<(String, String, String)> {
        self.register_with_writer(username, password, write_atomic_private)
    }

    fn register_with_writer(
        &self,
        username: &str,
        password: &str,
        write: impl FnOnce(&Path, &[u8]) -> Result<()>,
    ) -> Result<(String, String, String)> {
        let (display, canonical) = validate_username(username)?;
        validate_password(password)?;
        let mut salt = [0u8; 16];
        fill_random(&mut salt)?;
        let hash = pbkdf2_hmac_sha256(password.as_bytes(), &salt, self.iterations);
        let now = unix_now();
        let record = AccountRecord {
            display: display.clone(),
            salt_hex: hex_encode(&salt),
            hash_hex: hex_encode(&hash),
            iterations: self.iterations,
            created_epoch: now,
        };
        let _persist = self
            .persist_lock
            .lock()
            .map_err(|_| anyhow::anyhow!("auth persist lock poisoned"))?;
        // The writer lock serializes account changes. Readers keep using the
        // last committed map while the new snapshot is encoded and synced.
        let mut accounts = {
            let inner = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("auth lock poisoned"))?;
            ensure!(
                !inner.accounts.contains_key(&canonical),
                "That username is already registered."
            );
            ensure!(
                inner.accounts.len() < MAX_ACCOUNTS,
                "Account limit reached."
            );
            inner.accounts.clone()
        };
        accounts.insert(canonical.clone(), record);
        write(&self.accounts_path, &serde_json::to_vec_pretty(&accounts)?)?;
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("auth lock poisoned"))?;
        inner.accounts = accounts;
        let token = Self::issue_session_locked(&mut inner, &canonical, &display, unix_now())?;
        Ok((canonical, display, token))
    }

    pub(super) fn login(&self, username: &str, password: &str) -> Result<(String, String, String)> {
        let (_, canonical) = validate_username(username)?;
        validate_password(password)?;
        let now_inst = Instant::now();
        let (record, display) = {
            let inner = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("auth lock poisoned"))?;
            if let Some(&(fails, last)) = inner.failures.get(&canonical) {
                if fails >= MAX_LOGIN_FAILURES && now_inst.duration_since(last) < LOGIN_COOLDOWN {
                    bail!("Too many failed login attempts. Please wait a moment.");
                }
            }
            let Some(rec) = inner.accounts.get(&canonical).cloned() else {
                drop(inner);
                // Spend matching PBKDF2 time outside the lock to reduce user-enumeration timing signal.
                let _ = pbkdf2_hmac_sha256(password.as_bytes(), &[0u8; 16], self.iterations);
                bail!("Invalid username or password.");
            };
            let display = rec.display.clone();
            (rec, display)
        };
        let salt = hex_decode(&record.salt_hex).context("corrupt account salt")?;
        let expected = hex_decode(&record.hash_hex).context("corrupt account hash")?;
        let computed = pbkdf2_hmac_sha256(password.as_bytes(), &salt, record.iterations);
        let ok = ct_eq(&computed, &expected);

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("auth lock poisoned"))?;
        if !ok {
            let entry = inner.failures.entry(canonical).or_insert((0, now_inst));
            if now_inst.duration_since(entry.1) >= LOGIN_COOLDOWN {
                entry.0 = 1;
            } else {
                entry.0 = entry.0.saturating_add(1);
            }
            entry.1 = now_inst;
            bail!("Invalid username or password.");
        }
        inner.failures.remove(&canonical);
        let token = Self::issue_session_locked(&mut inner, &canonical, &display, unix_now())?;
        Ok((canonical, display, token))
    }

    pub(super) fn authenticate(&self, req: &Request) -> Option<(String, UserSession)> {
        let token = self.extract_cookie(req)?;
        let now = unix_now();
        let mut inner = self.inner.lock().ok()?;
        Self::prune_locked(&mut inner, now);
        inner.sessions.get(&token).cloned().map(|s| (token, s))
    }

    pub(super) fn logout(&self, req: &Request) -> Option<RevokedSession> {
        let token = self.extract_cookie(req)?;
        let mut inner = self.inner.lock().ok()?;
        let session = inner.sessions.remove(&token)?;
        if let Some(guest) = session.guest {
            guest.revoke();
        }
        Some(RevokedSession {
            user: session.user,
            token,
        })
    }
}

pub(super) struct GuestTicket<'a> {
    store: &'a AuthStore,
    token: Option<String>,
    pub user: UserSession,
}

impl GuestTicket<'_> {
    pub(super) fn commit(mut self) -> String {
        self.store
            .set_cookie_header(&self.token.take().expect("pending guest"))
    }
}

impl Drop for GuestTicket<'_> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            if let Ok(mut inner) = self.store.inner.lock() {
                inner.sessions.remove(&token);
            }
        }
    }
}

/// A failed registration must never be visible to a reader. Inspect the store
/// inside a failing write, then retry and reopen the real account file.
#[test]
fn registration_publishes_only_after_a_successful_write() {
    let dir = super::tests::temp_dir("pending");
    let store = AuthStore::open_with_iters(&dir, false, 500).unwrap();
    store.register("Existing", "first-test").unwrap();
    let original = fs::read(&store.accounts_path).unwrap();
    let result = store.register_with_writer("Pending", "second-test", |_, bytes| {
        let next: BTreeMap<String, AccountRecord> = serde_json::from_slice(bytes)?;
        assert!(next.contains_key("pending"));
        let inner = store
            .inner
            .try_lock()
            .expect("account reads blocked by disk I/O");
        assert!(inner.accounts.contains_key("existing"));
        assert!(!inner.accounts.contains_key("pending"));
        assert!(inner.sessions.values().all(|s| s.user != "pending"));
        bail!("simulated account write failure")
    });
    assert_eq!(
        result.unwrap_err().to_string(),
        "simulated account write failure"
    );
    assert_eq!(fs::read(&store.accounts_path).unwrap(), original);
    assert!(store.login("Existing", "first-test").is_ok());
    assert!(store.login("Pending", "second-test").is_err());
    store.register("Pending", "second-test").unwrap();
    let reopened = AuthStore::open_with_iters(&dir, false, 500).unwrap();
    assert!(reopened.login("Existing", "first-test").is_ok());
    assert!(reopened.login("Pending", "second-test").is_ok());
    fs::remove_dir_all(dir).unwrap();
}
