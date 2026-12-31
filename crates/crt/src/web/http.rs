//! Minimal HTTP/1.1 static file server with strict allowlisting and
//! canonicalized path containment.

use crate::checkpoint::hash_bytes;
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{self, BufRead, Read, Seek, SeekFrom, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

/// Default tileset advertised to browser clients.
pub(crate) const DEFAULT_TILESET: &str = "MSX++UnDeadPeopleEdition";

/// Exact allowlist of the 9 shipped BN tilesets (matches `graphics/settings.rs`).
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

/// How long a cache keeps a picture whose address names its content.
const FOR_GOOD: &str = "public, max-age=31536000, immutable";
/// Maximum accepted HTTP request head size in bytes.
const MAX_HEADER_BYTES: usize = 16 * 1024;
/// Maximum number of accepted HTTP header lines.
const MAX_HEADERS: usize = 64;
/// Maximum accepted single request line size in bytes.
const MAX_REQUEST_LINE: usize = 4096;
/// Maximum number of parent directories walked when discovering repo roots.
const MAX_ROOT_ANCESTORS: usize = 6;
/// Browser hardening headers emitted on every static and error HTTP response.
const SECURITY_HEADERS: &str = "\
    X-Content-Type-Options: nosniff\r\n\
    X-Frame-Options: DENY\r\n\
    Referrer-Policy: no-referrer\r\n\
    Cross-Origin-Resource-Policy: same-origin\r\n\
    Cross-Origin-Opener-Policy: same-origin\r\n\
    Permissions-Policy: camera=(), microphone=(), geolocation=()\r\n\
    Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n";

/// Parsed HTTP/1.x request head.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub version: String,
    pub headers: BTreeMap<String, String>,
}

impl Request {
    /// Returns a lowercased header value if present.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    /// Returns whether a comma-separated header contains `token` (case-insensitive).
    pub fn header_has_token(&self, name: &str, token: &str) -> bool {
        self.header(name).is_some_and(|val| {
            val.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(token))
        })
    }
}

/// Canonicalized root directories permitted for static serving.
#[derive(Clone, Debug)]
pub(crate) struct StaticRoots {
    pub web: Option<PathBuf>,
    pub gfx: Option<PathBuf>,
    pub sound: Option<PathBuf>,
    pub user_sound: Option<PathBuf>,
    /// The game data, for the tiles that BN adds to a tileset from there.
    pub data: Option<PathBuf>,
    /// The mods whose tiles belong to the game. None for those that BN picks
    /// for a new world.
    pub mods: Option<Vec<String>>,
}

impl StaticRoots {
    /// Constructs roots by canonicalizing any existing directories.
    pub fn new(web: Option<&Path>, gfx: Option<&Path>, sound: Option<&Path>) -> Self {
        let canon = |path: Option<&Path>| {
            path.filter(|p| p.is_dir())
                .and_then(|p| fs::canonicalize(p).ok())
        };
        Self {
            web: canon(web),
            gfx: canon(gfx),
            sound: canon(sound),
            user_sound: None,
            data: None,
            mods: None,
        }
    }

    /// Attaches an optional user soundpack root (`<repo>/sound`).
    pub fn with_user_sound(mut self, dir: Option<&Path>) -> Self {
        self.user_sound = dir
            .filter(|p| p.is_dir())
            .and_then(|p| fs::canonicalize(p).ok());
        self
    }

    /// Derives `crates/crt/web`, `gfx`, `data/sound`, and `sound` relative to
    /// the repo root discovered within a bounded ancestor walk above `data_dir`.
    pub fn from_data_dir(data_dir: &Path) -> Self {
        let is_repo_root = |a: &Path| {
            a.join("gfx").is_dir()
                && (a.join("data/json").is_dir() || a.join("crates/crt/web").is_dir())
        };
        let direct = data_dir
            .ancestors()
            .take(MAX_ROOT_ANCESTORS)
            .find(|a| is_repo_root(a));
        let canon = if direct.is_none() {
            fs::canonicalize(data_dir).ok()
        } else {
            None
        };
        let root = direct.or_else(|| {
            canon.as_deref().and_then(|p| {
                p.ancestors()
                    .take(MAX_ROOT_ANCESTORS)
                    .find(|a| is_repo_root(a))
            })
        });
        let Some(root) = root else {
            return Self::new(None, None, None);
        };
        let web = root.join("crates/crt/web");
        let gfx = root.join("gfx");
        let sound = root.join("data/sound");
        let user_sound = root.join("sound");
        let roots = Self {
            data: fs::canonicalize(root.join("data")).ok(),
            ..Self::new(Some(&web), Some(&gfx), Some(&sound))
        };
        roots.with_user_sound(Some(&user_sound))
    }

    /// The roots for a game with other mods, which the browser names after
    /// `mods=` with commas between them. An unknown id adds no tiles.
    pub fn with_mods_of(&self, query: &str) -> Cow<'_, Self> {
        let mut parts = query.split('&');
        let Some(list) = parts.find_map(|part| part.strip_prefix("mods=")) else {
            return Cow::Borrowed(self);
        };
        let ids = list
            .split(',')
            .take(MAX_TILE_MODS)
            .filter_map(percent_decode);
        Cow::Owned(Self {
            mods: Some(ids.collect()),
            ..self.clone()
        })
    }

    /// The `mod_tileset` records for a pack, first those of the game and then
    /// those of its mods in their load order.
    fn mod_tilesets(&self, tileset_root: &Path) -> Vec<Value> {
        let Some(data) = self.data.as_deref() else {
            return Vec::new();
        };
        let text = fs::read_to_string(tileset_root.join("tileset.txt")).unwrap_or_default();
        let name = text.lines().find_map(|line| line.strip_prefix("NAME:"));
        let name = name.unwrap_or_default().trim();
        let mut records = tile_records(&data.join("json").join(EXTRA_TILES), name);
        let defaults = || {
            let ids = json_rows(&data.join("mods/default.json"));
            let ids = ids.iter().filter_map(Value::as_str);
            ids.map(str::to_owned).collect()
        };
        let ids = self.mods.clone().unwrap_or_else(defaults);
        let folders = fs::read_dir(data.join("mods")).into_iter().flatten();
        let mut places = BTreeMap::new();
        for folder in folders.flatten().map(|entry| entry.path()) {
            for row in json_rows(&folder.join("modinfo.json")) {
                if row["type"] == "MOD_INFO" {
                    let id = row["id"].as_str().unwrap_or_default();
                    places.insert(id.to_owned(), folder.clone());
                }
            }
        }
        for id in &ids {
            // Taken out, so that a list cannot name one mod many times.
            let Some(folder) = places.remove(id) else {
                continue;
            };
            let place = folder.file_name().unwrap_or_default().to_string_lossy();
            for mut record in tile_records(&folder, name) {
                for sheet in record["tiles-new"].as_array_mut().into_iter().flatten() {
                    let file = sheet["file"].as_str().unwrap_or_default();
                    sheet["file"] = format!("{MOD_TILES}/{place}/{file}").into();
                }
                records.push(record);
            }
        }
        // One missing sheet would make the browser refuse the whole pack, and
        // an image of the server may leave out the pictures of the game data.
        records.retain(|record| {
            let sheets = record["tiles-new"].as_array().into_iter().flatten();
            sheets.into_iter().all(|sheet| {
                let file = sheet["file"].as_str().unwrap_or_default();
                let path = file
                    .split_once('/')
                    .and_then(|(folder, rest)| Some(sheet_folder(data, folder)?.join(rest)));
                path.is_some_and(|path| path.is_file())
            })
        });
        records
    }
}

/// The width, height and version of every sheet of a pack by its name in the
/// browser, which places the sprites with the size before the pictures arrive
/// and puts the version into the address. A second version is that of the
/// smaller WebP file of the same name.
fn sheet_sizes(roots: &StaticRoots, tileset: &str, tileset_root: &Path) -> Value {
    let config = fs::read(tileset_root.join("tile_config.json")).ok();
    let config = config.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let records = config.into_iter().chain(roots.mod_tilesets(tileset_root));
    let mut sizes = serde_json::Map::new();
    for record in records {
        for sheet in record["tiles-new"].as_array().into_iter().flatten() {
            let file = sheet["file"].as_str().unwrap_or_default();
            if let Asset::File { path, .. } = resolve(roots, &format!("/gfx/{tileset}/{file}")) {
                if let (Some([width, height]), Some(version)) = (png_size(&path), version(&path)) {
                    let mut row = vec![width.into(), height.into(), version.into()];
                    row.extend(self::version(&path.with_extension("webp")).map(Value::from));
                    sizes.insert(file.to_owned(), row.into());
                }
            }
        }
    }
    sizes.into()
}

/// The width and height in the first chunk of a PNG file.
fn png_size(path: &Path) -> Option<[u32; 2]> {
    let mut head = [0; 24];
    File::open(path).ok()?.read_exact(&mut head).ok()?;
    let number = |at: usize| Some(u32::from_be_bytes(head[at..at + 4].try_into().ok()?));
    (head.starts_with(b"\x89PNG\r\n\x1a\n") && &head[12..16] == b"IHDR")
        .then(|| Some([number(16)?, number(20)?]))?
}

/// A name for the present content of a file. It stays the same in every image
/// of the server, so it does not use the time of the file. The name is kept
/// until the file changes, because a pack has many megabytes of pictures.
fn version(path: &Path) -> Option<String> {
    type Known = BTreeMap<PathBuf, (SystemTime, u64, String)>;
    static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());
    let meta = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let state = (meta.modified().ok()?, meta.len());
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((time, len, name)) = known().get(path) {
        if (*time, *len) == state {
            return Some(name.clone());
        }
    }
    let name = format!("{:016x}", hash_bytes(&fs::read(path).ok()?));
    known().insert(path.to_owned(), (state.0, state.1, name.clone()));
    Some(name)
}

/// Whether the address of a tile picture names its present content. Only then
/// may a cache keep the answer for good.
fn names_version(url: &str, query: &str, path: &Path) -> bool {
    let mut parts = query.split('&');
    let Some(asked) = parts.find_map(|part| part.strip_prefix("v=")) else {
        return false;
    };
    let picture = path.extension().is_some_and(|e| e == "png" || e == "webp");
    picture && url.starts_with("/gfx/") && version(path).is_some_and(|now| now == asked)
}

/// The folder on disk for a `folder` of extra sheets in the browser.
fn sheet_folder(data: &Path, folder: &str) -> Option<PathBuf> {
    match folder {
        EXTRA_TILES => Some(data.join("json").join(EXTRA_TILES)),
        MOD_TILES => Some(data.join(MOD_TILES)),
        _ => None,
    }
}

/// The rows of a data file, or none if it cannot be read.
fn json_rows(path: &Path) -> Vec<Value> {
    let bytes = fs::read(path).ok();
    let rows = bytes.and_then(|b| serde_json::from_slice(&b).ok());
    rows.unwrap_or_default()
}

/// The `mod_tileset` records of a folder for one tileset in the order in which
/// BN loads them: file by file by name, and folders after the files beside
/// them.
fn tile_records(folder: &Path, tileset: &str) -> Vec<Value> {
    let mut folders = VecDeque::from([folder.to_owned()]);
    let mut records = Vec::new();
    while let Some(folder) = folders.pop_front() {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut paths: Vec<_> = entries.map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                folders.push_back(path);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                records.extend(json_rows(&path).into_iter().filter(|row| {
                    let packs = row["compatibility"].as_array();
                    row["type"] == "mod_tileset"
                        && packs.is_some_and(|packs| packs.iter().any(|pack| pack == tileset))
                }));
            }
        }
    }
    records
}

/// A browser names no more mods than this for their tiles.
const MAX_TILE_MODS: usize = 128;
/// The folder below `data`, and below each tileset in the browser.
const MOD_TILES: &str = "mods";
/// The folder below `data/json`, and below each tileset in the browser.
const EXTRA_TILES: &str = "external_tileset";

/// Returns the allowlisted tilesets that actually have `tile_config.json` on disk.
pub(crate) fn installed_tilesets(gfx_root: Option<&Path>) -> Vec<&'static str> {
    let Some(root) = gfx_root else {
        return Vec::new();
    };
    TILESETS
        .iter()
        .copied()
        .filter(|name| root.join(name).join("tile_config.json").is_file())
        .collect()
}

/// Result of resolving a static asset path.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asset {
    File {
        path: PathBuf,
        mime: &'static str,
        cache: &'static str,
    },
    /// JSON that no file holds in this form.
    Made(Vec<u8>),
    Error(u16, &'static str),
}

fn has_bad_chars(text: &str) -> bool {
    text.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// RFC 9110 §5.6.2 HTTP token character (`tchar`).
fn is_tchar(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostTarget {
    Localhost,
    Ip(IpAddr),
}

fn parse_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = raw.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some(port)
}

fn parse_host_header(raw: &str) -> Option<(HostTarget, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.bytes().all(|b| b.is_ascii_graphic())
        || trimmed
            .bytes()
            .any(|b| matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@' | b','))
    {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let close = rest.find(']')?;
        let ipv6: Ipv6Addr = rest.get(..close)?.parse().ok()?;
        let after = rest.get(close + 1..)?;
        let port = if after.is_empty() {
            None
        } else {
            Some(parse_port(after.strip_prefix(':')?)?)
        };
        return Some((HostTarget::Ip(IpAddr::V6(ipv6)), port));
    }
    let (host_part, port_part) = if let Some((h, p_str)) = trimmed.split_once(':') {
        (h, Some(parse_port(p_str)?))
    } else {
        (trimmed, None)
    };
    if host_part.contains(']') {
        return None;
    }
    if host_part.eq_ignore_ascii_case("localhost") {
        Some((HostTarget::Localhost, port_part))
    } else if let Ok(ipv4) = host_part.parse::<Ipv4Addr>() {
        Some((HostTarget::Ip(IpAddr::V4(ipv4)), port_part))
    } else {
        None
    }
}

/// Explicit opt-in allowlist of extra `Host` / `Origin` authorities loaded from
/// `CRT_WEB_ALLOWED_HOSTS` (for reverse-proxy domains or remapped Docker ports).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AllowedHosts {
    entries: Vec<String>,
}

fn is_valid_dns_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return false;
    }
    host.split('.').all(|label| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && bytes.len() <= 63
            && bytes[0].is_ascii_alphanumeric()
            && bytes[bytes.len() - 1].is_ascii_alphanumeric()
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
    })
}

fn is_valid_allowed_host_token(raw: &str) -> bool {
    if raw.is_empty()
        || !raw.bytes().all(|b| b.is_ascii_graphic())
        || raw
            .bytes()
            .any(|b| matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@' | b',' | b'*'))
    {
        return false;
    }
    if raw.starts_with('[') {
        return parse_host_header(raw).is_some();
    }
    let (host_part, port_ok) = if let Some((h, p_str)) = raw.split_once(':') {
        (h, parse_port(p_str).is_some())
    } else {
        (raw, true)
    };
    if !port_ok || host_part.contains(']') || host_part.contains('[') {
        return false;
    }
    host_part.parse::<Ipv4Addr>().is_ok() || is_valid_dns_hostname(host_part)
}

impl AllowedHosts {
    /// Parses a comma-separated `host[:port]` allowlist, ignoring empty items and
    /// dropping invalid tokens (which are returned separately for diagnostics).
    pub fn parse_with_invalid(raw: &str) -> (Self, Vec<String>) {
        let mut entries: Vec<String> = Vec::new();
        let mut invalid: Vec<String> = Vec::new();
        for token in raw.split(',') {
            let trimmed = token.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !is_valid_allowed_host_token(trimmed) {
                invalid.push(trimmed.to_owned());
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if !entries.contains(&lower) {
                entries.push(lower);
            }
        }
        (Self { entries }, invalid)
    }

    /// Parses a comma-separated `host[:port]` allowlist, failing closed on invalid tokens.
    #[cfg(test)]
    pub fn parse(raw: &str) -> Self {
        Self::parse_with_invalid(raw).0
    }

    /// Loads `CRT_WEB_ALLOWED_HOSTS` from the environment, warning on invalid entries.
    pub fn from_env() -> Self {
        let Ok(raw) = std::env::var("CRT_WEB_ALLOWED_HOSTS") else {
            return Self::default();
        };
        let (allowed, invalid) = Self::parse_with_invalid(&raw);
        for bad in invalid {
            eprintln!("warning: ignoring invalid CRT_WEB_ALLOWED_HOSTS entry {bad:?}");
        }
        allowed
    }

    /// Returns whether `raw_host` exactly matches an allowlisted entry (ASCII case-insensitive).
    pub fn matches(&self, raw_host: &str) -> bool {
        let trimmed = raw_host.trim();
        if !is_valid_allowed_host_token(trimmed) {
            return false;
        }
        self.entries
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(trimmed))
    }
}

/// Validates an HTTP `Host` (or WebSocket `Origin` authority) against the
/// listener's bound `SocketAddr` to block DNS rebinding and cross-port attacks.
pub(crate) fn is_allowed_host(raw_host: &str, local_addr: SocketAddr) -> bool {
    let Some((target, port)) = parse_host_header(raw_host) else {
        return false;
    };
    let bound_ip = local_addr.ip();
    if bound_ip.is_loopback() {
        if let Some(p) = port {
            if p != local_addr.port() {
                return false;
            }
        }
        match target {
            HostTarget::Localhost => true,
            HostTarget::Ip(ip) => {
                ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
                    || ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
                    || ip == bound_ip
            }
        }
    } else {
        let port_ok = match port {
            Some(p) => p == local_addr.port(),
            None => local_addr.port() == 80,
        };
        if !port_ok {
            return false;
        }
        if bound_ip.is_unspecified() {
            // Only `localhost` or literal IPs reach here; DNS names fail `parse_host_header`.
            true
        } else {
            matches!(target, HostTarget::Ip(ip) if ip == bound_ip)
        }
    }
}

/// Validates `raw_host` against the bound listener address or an explicit
/// opt-in [`AllowedHosts`] list.
pub(crate) fn is_allowed_host_with_extra(
    raw_host: &str,
    local_addr: SocketAddr,
    extra: &AllowedHosts,
) -> bool {
    is_allowed_host(raw_host, local_addr) || extra.matches(raw_host)
}

fn read_bounded_line(
    reader: &mut impl BufRead,
    limit: usize,
    deadline: Option<Instant>,
    set_timeout: &mut impl FnMut(Duration),
) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    let max_with_crlf = limit.saturating_add(2);
    loop {
        if let Some(deadline) = deadline {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "header deadline"));
            };
            if rem.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "header deadline"));
            }
            set_timeout(rem);
        }
        let available = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated header line",
            ));
        }
        if let Some(nl) = available.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            if bytes.len().saturating_add(take) > max_with_crlf {
                reader.consume(take);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "header line too long",
                ));
            }
            bytes.extend_from_slice(&available[..take]);
            reader.consume(take);
            break;
        }
        let avail_len = available.len();
        if bytes.len().saturating_add(avail_len) > max_with_crlf {
            reader.consume(avail_len);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "header line too long",
            ));
        }
        bytes.extend_from_slice(available);
        reader.consume(avail_len);
    }
    if !bytes.ends_with(b"\r\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "malformed CRLF line ending",
        ));
    }
    bytes.truncate(bytes.len() - 2);
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "header line too long",
        ));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-utf8 header line"))
}

fn is_singleton_header(key: &str) -> bool {
    matches!(
        key,
        "host" | "content-length" | "origin" | "sec-websocket-key" | "sec-websocket-version"
    )
}

/// Parses an HTTP/1.x request head with bounded line/header limits.
/// Returns `Ok(None)` on clean EOF before any bytes.
#[cfg(test)]
pub(crate) fn parse_request(
    reader: &mut impl BufRead,
) -> Result<Option<Request>, (u16, &'static str)> {
    parse_request_with_deadline(reader, None, |_| {})
}

/// Parses an HTTP/1.x request head under a total wall-clock `deadline`,
/// rejecting any non-zero `Content-Length`.
#[cfg(test)]
pub(crate) fn parse_request_with_deadline(
    reader: &mut impl BufRead,
    deadline: Option<Instant>,
    set_timeout: impl FnMut(Duration),
) -> Result<Option<Request>, (u16, &'static str)> {
    parse_request_with_body_limit(reader, deadline, 0, set_timeout)
        .map(|opt| opt.map(|(req, _)| req))
}

type RequestWithBody = Option<(Request, Vec<u8>)>;

/// Parses an HTTP/1.x request head and optional bounded `POST` body under a
/// total wall-clock `deadline`. When `max_body == 0`, non-zero `Content-Length`
/// is rejected with `400 Bad Request`.
pub(crate) fn parse_request_with_body_limit(
    reader: &mut impl BufRead,
    deadline: Option<Instant>,
    max_body: usize,
    mut set_timeout: impl FnMut(Duration),
) -> Result<RequestWithBody, (u16, &'static str)> {
    let Some(first) = read_bounded_line(reader, MAX_REQUEST_LINE, deadline, &mut set_timeout)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidData {
                (400, "Bad Request")
            } else {
                (408, "Request Timeout")
            }
        })?
    else {
        return Ok(None);
    };
    if first.is_empty() || has_bad_chars(&first) {
        return Err((400, "Bad Request"));
    }
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err((400, "Bad Request"));
    };
    if method.is_empty()
        || !method.bytes().all(is_tchar)
        || target.is_empty()
        || !target.starts_with('/')
        || !target.bytes().all(|b| b.is_ascii_graphic())
        || target.contains('#')
        || !matches!(version, "HTTP/1.1" | "HTTP/1.0")
    {
        return Err((400, "Bad Request"));
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_owned(), q.to_owned()),
        None => (target.to_owned(), String::new()),
    };

    let mut total = first.len();
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..=MAX_HEADERS {
        let line = read_bounded_line(reader, MAX_HEADER_BYTES, deadline, &mut set_timeout)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::InvalidData {
                    (400, "Bad Request")
                } else {
                    (408, "Request Timeout")
                }
            })?;
        let Some(line) = line else {
            return Err((400, "Bad Request"));
        };
        if line.is_empty() {
            let content_len = match headers.get("content-length").map(String::as_str) {
                None => 0usize,
                Some("0") => 0usize,
                Some(raw) => {
                    if max_body == 0 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                        return Err((400, "Bad Request"));
                    }
                    let parsed = raw
                        .parse::<usize>()
                        .map_err(|_| (413, "Payload Too Large"))?;
                    if method != "POST" {
                        return Err((400, "Bad Request"));
                    }
                    if parsed > max_body {
                        return Err((413, "Payload Too Large"));
                    }
                    parsed
                }
            };
            let mut body = Vec::with_capacity(content_len);
            if content_len > 0 {
                let mut tmp = [0u8; 4096];
                while body.len() < content_len {
                    if let Some(dl) = deadline {
                        let Some(rem) = dl.checked_duration_since(Instant::now()) else {
                            return Err((408, "Request Timeout"));
                        };
                        if rem.is_zero() {
                            return Err((408, "Request Timeout"));
                        }
                        set_timeout(rem);
                    }
                    let need = (content_len - body.len()).min(tmp.len());
                    match reader.read(&mut tmp[..need]) {
                        Ok(0) => return Err((400, "Bad Request")),
                        Ok(n) => body.extend_from_slice(&tmp[..n]),
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => return Err((408, "Request Timeout")),
                    }
                }
            }
            return Ok(Some((
                Request {
                    method: method.to_owned(),
                    path,
                    query,
                    version: version.to_owned(),
                    headers,
                },
                body,
            )));
        }
        total = total.saturating_add(line.len());
        if total > MAX_HEADER_BYTES || headers.len() >= MAX_HEADERS {
            return Err((431, "Request Header Fields Too Large"));
        }
        if has_bad_chars(&line) {
            return Err((400, "Bad Request"));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err((400, "Bad Request"));
        };
        // Reject obs-fold (leading SP/HTAB), whitespace before `:`, and non-tchar names.
        if name.is_empty() || !name.bytes().all(is_tchar) {
            return Err((400, "Bad Request"));
        }
        let key = name.to_ascii_lowercase();
        let val = value.trim();
        if key == "transfer-encoding" {
            return Err((400, "Bad Request"));
        }
        if key == "content-length" && (val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit())) {
            return Err((400, "Bad Request"));
        }
        if is_singleton_header(&key) && headers.contains_key(&key) {
            return Err((400, "Bad Request"));
        }
        headers
            .entry(key)
            .and_modify(|existing| {
                existing.push_str(", ");
                existing.push_str(val);
            })
            .or_insert_with(|| val.to_owned());
    }
    Err((431, "Request Header Fields Too Large"))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes a URL path while keeping literal `+` intact (required for
/// `MSX++UnDeadPeopleEdition` and `RetroDays+Tileset`). Rejects `%00`, malformed
/// escapes, control characters, and invalid UTF-8.
pub(crate) fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1)?)?;
            let lo = hex_value(*bytes.get(i + 2)?)?;
            i += 3;
            (hi << 4) | lo
        } else {
            i += 1;
            bytes[i - 1]
        };
        if byte < 0x20 || byte == 0x7f {
            return None;
        }
        out.push(byte);
    }
    String::from_utf8(out).ok()
}

pub(crate) fn safe_pack_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !has_bad_chars(name)
}

fn canonical_contained_file(root: &Path, segments: &[&str], cache: &'static str) -> Asset {
    let mut candidate = root.to_path_buf();
    for seg in segments {
        candidate.push(seg);
    }
    let resolved = match fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Asset::Error(404, "Not Found"),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            return Asset::Error(403, "Forbidden")
        }
        Err(_) => return Asset::Error(404, "Not Found"),
    };
    if !resolved.starts_with(root) {
        return Asset::Error(403, "Forbidden");
    }
    if !resolved.is_file() {
        return Asset::Error(403, "Forbidden");
    }
    let mime = mime_type(&resolved);
    Asset::File {
        path: resolved,
        mime,
        cache,
    }
}

/// Resolves a URL path strictly against the three allowlisted static roots.
pub(crate) fn resolve(roots: &StaticRoots, raw_path: &str) -> Asset {
    let Some(decoded) = percent_decode(raw_path) else {
        return Asset::Error(400, "Bad Request");
    };
    if !decoded.starts_with('/') || decoded.contains('\\') {
        return Asset::Error(403, "Forbidden");
    }
    let rest = &decoded[1..];
    if rest.is_empty() {
        let Some(web_root) = roots.web.as_deref() else {
            return Asset::Error(404, "Not Found");
        };
        return canonical_contained_file(
            web_root,
            &["index.html"],
            "no-store, no-cache, must-revalidate",
        );
    }
    let segments: Vec<&str> = rest.split('/').collect();
    if segments
        .iter()
        .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.contains(':'))
    {
        return Asset::Error(403, "Forbidden");
    }
    match segments[0] {
        "tests" => Asset::Error(403, "Forbidden"),
        "gfx" => {
            if segments.len() < 3 {
                return Asset::Error(403, "Forbidden");
            }
            let tileset = segments[1];
            if !TILESETS.contains(&tileset) {
                return Asset::Error(403, "Forbidden");
            }
            let Some(gfx_root) = roots.gfx.as_deref() else {
                return Asset::Error(404, "Not Found");
            };
            let tileset_root = match fs::canonicalize(gfx_root.join(tileset)) {
                Ok(path) if path.starts_with(gfx_root) && path.is_dir() => path,
                Ok(_) => return Asset::Error(403, "Forbidden"),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    return Asset::Error(404, "Not Found")
                }
                Err(_) => return Asset::Error(403, "Forbidden"),
            };
            match (&segments[2..], roots.data.as_deref()) {
                (["mod_tilesets.json"], Some(_)) => {
                    let records = Value::from(roots.mod_tilesets(&tileset_root));
                    return Asset::Made(records.to_string().into_bytes());
                }
                (["sheet_sizes.json"], _) => {
                    let sizes = sheet_sizes(roots, tileset, &tileset_root);
                    return Asset::Made(sizes.to_string().into_bytes());
                }
                ([folder @ (EXTRA_TILES | MOD_TILES), sheet @ ..], Some(data)) => {
                    let picture = |name: &&str| name.ends_with(".png") || name.ends_with(".webp");
                    let folder =
                        sheet_folder(data, folder).filter(|_| sheet.last().is_some_and(picture));
                    let Some(folder) = folder else {
                        return Asset::Error(403, "Forbidden");
                    };
                    return canonical_contained_file(&folder, sheet, "public, max-age=300");
                }
                _ => (),
            }
            canonical_contained_file(&tileset_root, &segments[2..], "public, max-age=300")
        }
        "sound" => {
            if segments.len() < 3 {
                return Asset::Error(403, "Forbidden");
            }
            let pack = segments[1];
            if !safe_pack_name(pack) {
                return Asset::Error(403, "Forbidden");
            }
            let mut found_dir = None;
            for maybe_root in [roots.user_sound.as_deref(), roots.sound.as_deref()] {
                let Some(sound_root) = maybe_root else {
                    continue;
                };
                match fs::canonicalize(sound_root.join(pack)) {
                    Ok(path) if path.starts_with(sound_root) && path.is_dir() => {
                        found_dir = Some(path);
                        break;
                    }
                    Ok(_) => return Asset::Error(403, "Forbidden"),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                    Err(_) => return Asset::Error(403, "Forbidden"),
                }
            }
            let Some(pack_root) = found_dir else {
                return Asset::Error(404, "Not Found");
            };
            canonical_contained_file(&pack_root, &segments[2..], "public, max-age=300")
        }
        _ => {
            if segments.iter().any(|seg| {
                let lower = seg.to_ascii_lowercase();
                lower.ends_with(".test.mjs") || lower.ends_with(".test.js")
            }) {
                return Asset::Error(403, "Forbidden");
            }
            let Some(web_root) = roots.web.as_deref() else {
                return Asset::Error(404, "Not Found");
            };
            canonical_contained_file(web_root, &segments, "no-store, no-cache, must-revalidate")
        }
    }
}

/// Returns the MIME type for a served static asset path.
pub(crate) fn mime_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        Some("ogg") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// Writes an HTTP error response without exposing internal details or paths.
pub(crate) fn write_error(
    writer: &mut impl Write,
    status: u16,
    reason: &str,
    extra_headers: &str,
) -> io::Result<()> {
    let body = format!("{status} {reason}\n");
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         {SECURITY_HEADERS}\
         Connection: close\r\n\
         {extra_headers}\r\n\
         {body}",
        body.len()
    )?;
    writer.flush()
}

/// Serves a small JSON response for `GET`/`HEAD` endpoints with full security headers.
pub(crate) fn serve_json(writer: &mut impl Write, method: &str, body: &str) -> io::Result<()> {
    if !matches!(method, "GET" | "HEAD") {
        return write_error(writer, 405, "Method Not Allowed", "Allow: GET, HEAD\r\n");
    }
    write!(
        writer,
        "HTTP/1.1 200 OK\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         {SECURITY_HEADERS}\
         Connection: close\r\n\r\n",
        body.len()
    )?;
    if method == "GET" {
        writer.write_all(body.as_bytes())?;
    }
    writer.flush()
}

/// Serves a small JSON response with arbitrary HTTP status and optional extra
/// headers (such as `Set-Cookie`), always emitting full security headers.
pub(crate) fn serve_json_status(
    writer: &mut impl Write,
    method: &str,
    status: u16,
    reason: &str,
    body: &str,
    extra_headers: &[(&str, &str)],
) -> io::Result<()> {
    write!(
        writer,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         {SECURITY_HEADERS}\
         Connection: close\r\n",
        body.len()
    )?;
    for (name, value) in extra_headers {
        write!(writer, "{name}: {value}\r\n")?;
    }
    write!(writer, "\r\n")?;
    if method != "HEAD" {
        writer.write_all(body.as_bytes())?;
    }
    writer.flush()
}

/// Serves a single named file directly inside `roots.web` (such as `lobby.html`
/// or `index.html`) with strict canonical containment and security headers.
pub(crate) fn serve_web_file(
    writer: &mut impl Write,
    method: &str,
    filename: &str,
    roots: &StaticRoots,
) -> io::Result<()> {
    if !matches!(method, "GET" | "HEAD") {
        return write_error(writer, 405, "Method Not Allowed", "Allow: GET, HEAD\r\n");
    }
    let Some(web_root) = roots.web.as_deref() else {
        return write_error(writer, 404, "Not Found", "");
    };
    let (path, mime, cache) = match canonical_contained_file(
        web_root,
        &[filename],
        "no-store, no-cache, must-revalidate",
    ) {
        Asset::File { path, mime, cache } => (path, mime, cache),
        Asset::Error(status, reason) => return write_error(writer, status, reason, ""),
        Asset::Made(_) => return write_error(writer, 404, "Not Found", ""),
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(_) => return write_error(writer, 404, "Not Found", ""),
    };
    let len = match file.metadata() {
        Ok(meta) if meta.is_file() => meta.len(),
        _ => return write_error(writer, 404, "Not Found", ""),
    };
    write!(
        writer,
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {len}\r\n\
         Cache-Control: {cache}\r\n\
         {SECURITY_HEADERS}\
         Connection: close\r\n\r\n"
    )?;
    if method == "GET" {
        let mut bounded = file.take(len);
        io::copy(&mut bounded, writer)?;
    }
    writer.flush()
}

/// Maximum chunk size returned for open-ended `Range: bytes=start-` requests
/// so large `.mp3` music tracks stream smoothly through Cloudflare timeouts.
const MAX_OPEN_RANGE_BYTES: u64 = 2 * 1024 * 1024;

/// Parses a single HTTP `bytes=start-end` header against `total_len`.
fn parse_byte_range(spec: &str, total_len: u64) -> Option<(u64, u64)> {
    let raw = spec.trim().strip_prefix("bytes=")?;
    if raw.contains(',') {
        return None;
    }
    let (start_str, end_str) = raw.split_once('-')?;
    if start_str.is_empty() {
        let suffix = end_str.parse::<u64>().ok()?;
        if suffix == 0 || total_len == 0 {
            return None;
        }
        let take = suffix.min(total_len).min(MAX_OPEN_RANGE_BYTES);
        return Some((total_len - take, total_len - 1));
    }
    let start = start_str.parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.is_empty() {
        (start.saturating_add(MAX_OPEN_RANGE_BYTES - 1)).min(total_len - 1)
    } else {
        end_str.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

/// Serves a GET or HEAD request for a static asset, honoring single byte ranges.
pub(crate) fn serve_static_with_range(
    writer: &mut impl Write,
    method: &str,
    (raw_path, query): (&str, &str),
    range: Option<&str>,
    roots: &StaticRoots,
) -> io::Result<()> {
    if !matches!(method, "GET" | "HEAD") {
        return write_error(writer, 405, "Method Not Allowed", "Allow: GET, HEAD\r\n");
    }
    let (path, mime, cache) = match resolve(roots, raw_path) {
        Asset::File { path, mime, cache } => {
            let named = names_version(raw_path, query, &path);
            (path, mime, if named { FOR_GOOD } else { cache })
        }
        Asset::Made(body) => {
            write!(
                writer,
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: application/json; charset=utf-8\r\n\
                 Content-Length: {}\r\n\
                 Cache-Control: no-cache\r\n\
                 {SECURITY_HEADERS}\
                 Connection: close\r\n\r\n",
                body.len()
            )?;
            if method == "GET" {
                writer.write_all(&body)?;
            }
            return writer.flush();
        }
        Asset::Error(status, reason) => return write_error(writer, status, reason, ""),
    };
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(_) => return write_error(writer, 404, "Not Found", ""),
    };
    let len = match file.metadata() {
        Ok(meta) if meta.is_file() => meta.len(),
        _ => return write_error(writer, 404, "Not Found", ""),
    };
    if let Some(spec) = range {
        let Some((start, end)) = parse_byte_range(spec, len) else {
            return write_error(
                writer,
                416,
                "Range Not Satisfiable",
                &format!("Content-Range: bytes */{len}\r\nAccept-Ranges: bytes\r\n"),
            );
        };
        let chunk_len = end - start + 1;
        write!(
            writer,
            "HTTP/1.1 206 Partial Content\r\n\
             Content-Type: {mime}\r\n\
             Content-Length: {chunk_len}\r\n\
             Content-Range: bytes {start}-{end}/{len}\r\n\
             Accept-Ranges: bytes\r\n\
             Cache-Control: {cache}\r\n\
             {SECURITY_HEADERS}\
             Connection: close\r\n\r\n"
        )?;
        if method == "GET" {
            file.seek(SeekFrom::Start(start))?;
            let mut bounded = file.take(chunk_len);
            io::copy(&mut bounded, writer)?;
        }
        return writer.flush();
    }
    write!(
        writer,
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {len}\r\n\
         Accept-Ranges: bytes\r\n\
         Cache-Control: {cache}\r\n\
         {SECURITY_HEADERS}\
         Connection: close\r\n\r\n"
    )?;
    if method == "GET" {
        let mut bounded = file.take(len);
        io::copy(&mut bounded, writer)?;
    }
    writer.flush()
}

/// Serves a GET or HEAD request for a static asset.
pub(crate) fn serve_static(
    writer: &mut impl Write,
    method: &str,
    address: (&str, &str),
    roots: &StaticRoots,
) -> io::Result<()> {
    serve_static_with_range(writer, method, address, None, roots)
}
