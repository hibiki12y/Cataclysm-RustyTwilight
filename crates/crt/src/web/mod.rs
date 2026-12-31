//! Pure-Rust HTTP/WebSocket front end (`crt --web`).
//!
//! Interacts with the game exclusively through `client::apply`,
//! `client::status::status`, `Snapshot::new`, and `View::inspect`.

mod creation;
mod delta;
mod http;
pub(crate) mod lobby;
mod pregame;
mod soundpacks;
#[cfg(test)]
mod tests;
mod window;
mod ws;

use std::{
    collections::BTreeMap,
    io::{self, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender, TrySendError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use crt_core::Point;
use serde::{Deserialize, Serialize};

use crate::{
    checkpoint,
    client::{
        self,
        slots::{Slots, Storage},
        status::status,
        walk::Walk,
        Desk, Refused, Reply,
    },
    compat::Notice,
    controls::Session,
    translate::{Languages, Locale, LOCALES},
    view::{snapshot::Snapshot, Language, View},
};

use delta::{SceneEncoder, WireSnapshot};

pub(crate) const DEFAULT_ADDR: &str = "127.0.0.1:8080";
pub(crate) use http::{AllowedHosts, StaticRoots, DEFAULT_TILESET};
pub(crate) use lobby::{
    serve_lobby, LobbyConfig, DEFAULT_MAX_USERS, DEFAULT_PACKS, MAX_LOBBY_USERS, MAX_PACKS,
};

pub(super) const MAX_CONNS: usize = 64;
/// Separate cap on concurrent `?role=watch` spectators, reserving slots for
/// `GET /`, tilesets, and `Role::Player`.
const MAX_WATCHERS: usize = 16;
/// Global bound on queued inbound server events.
pub(super) const EVENT_CHANNEL_CAP: usize = 512;
/// Maximum unconsumed inbound `Text`/`Ping` events per upgraded connection.
pub(super) const MAX_IN_FLIGHT_PER_CONN: usize = 16;
/// Per-viewer bounded outbound WebSocket frame queue depth.
pub(super) const OUTBOUND_QUEUE_CAP: usize = 8;
/// Consecutive refused commands before a spamming watcher is disconnected.
pub(super) const MAX_WATCHER_REFUSED: usize = 8;
pub(super) const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const WS_READ_TIMEOUT: Duration = Duration::from_millis(200);
pub(super) const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Extended write timeout for streaming multi-MB static assets (tileset PNG sheets, audio chunks).
pub(super) const STATIC_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const WS_WRITE_DEADLINE: Duration = Duration::from_secs(2);
const WS_PING_INTERVAL: Duration = Duration::from_secs(15);
const WS_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
const MIN_WEB_SAVE_INTERVAL: Duration = Duration::from_millis(250);
pub(super) const LOOP_TICK: Duration = Duration::from_millis(50);

/// Tunable transport deadlines for `serve_on_with_timeouts` (production uses
/// `ServerTimeouts::default()`; tests override intervals for fast coverage).
#[derive(Clone, Copy, Debug)]
pub(super) struct ServerTimeouts {
    pub http_read_timeout: Duration,
    pub ws_message_deadline: Duration,
    pub ws_write_deadline: Duration,
    pub ws_ping_interval: Duration,
    pub ws_idle_timeout: Duration,
    pub min_save_interval: Duration,
}

impl Default for ServerTimeouts {
    fn default() -> Self {
        Self {
            http_read_timeout: HTTP_READ_TIMEOUT,
            ws_message_deadline: ws::WS_MESSAGE_DEADLINE,
            ws_write_deadline: WS_WRITE_DEADLINE,
            ws_ping_interval: WS_PING_INTERVAL,
            ws_idle_timeout: WS_IDLE_TIMEOUT,
            min_save_interval: MIN_WEB_SAVE_INTERVAL,
        }
    }
}

/// Returns a stderr warning message when binding to a non-loopback address.
pub(crate) fn non_loopback_warning(local: SocketAddr) -> Option<String> {
    if local.ip().is_loopback() {
        return None;
    }
    Some(format!(
        "warning: crt --web is bound to non-loopback address {local} without authentication or TLS; \
         anyone on the network can control the game, overwrite save slots, or quit \
         (use 127.0.0.1:PORT for local play)"
    ))
}

/// Checks that alternate save slots do not overlap input files.
pub(crate) fn protect_slots(
    manual: &Path,
    import: Option<&Path>,
    mods: Option<&Path>,
) -> Result<()> {
    for path in Slots::new(manual).paths.iter().skip(1) {
        checkpoint::protect_inputs(path, import, mods)?;
    }
    Ok(())
}

/// Connection role selected via `/ws?role=player|watch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Role {
    Player,
    Watch,
}

/// Client-to-server WebSocket JSON envelope.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ClientMsg {
    Command { command: client::Command },
    Inspect { x: u16, y: u16 },
    Language { language: String },
}

/// Non-refused `client::Reply` outcome sent alongside a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ReplyCode {
    Done,
    Unsaved,
    Ignored,
    Confirm,
    Menu,
    Quit,
}

/// Locale metadata advertised in `ServerMsg::Welcome`, including whether a
/// local translation catalog is present on disk (`en_US` and `ko_KR` are built-in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct LocaleInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub available: bool,
}

/// Server-to-client WebSocket JSON envelope.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(in crate::web) enum ServerMsg<'a> {
    Welcome {
        role: Role,
        default_tileset: &'static str,
        tilesets: &'a [&'static str],
        #[serde(skip_serializing_if = "str::is_empty")]
        default_soundpack: &'a str,
        #[serde(skip_serializing_if = "<[_]>::is_empty")]
        soundpacks: &'a [soundpacks::SoundpackSummary],
        locales: &'a [LocaleInfo],
        /// The mods of the world, for their tiles. None for a game without a
        /// list.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        mods: Vec<&'a str>,
        snapshot: WireSnapshot<'a>,
    },
    Snapshot {
        reply: ReplyCode,
        snapshot: WireSnapshot<'a>,
    },
    Refused {
        code: Refused,
        snapshot: WireSnapshot<'a>,
    },
    Inspect {
        x: u16,
        y: u16,
        text: &'a str,
    },
}

/// The ids of the mods that a game was started with, in their load order.
pub(super) fn world_mods<'a>(game: &'a Session) -> Vec<&'a str> {
    crate::client::world_mods(game)
}

/// Server configuration for both character creation and play.
pub(crate) struct WebConfig {
    pub roots: StaticRoots,
    pub allowed_hosts: AllowedHosts,
    pub languages: Languages,
    pub locale: Option<&'static Locale>,
    pub save_on_exit: bool,
}

pub(super) struct EventPermit(Arc<AtomicUsize>);

impl Drop for EventPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

enum Event {
    Upgrade {
        role: Role,
        key: String,
        stream: TcpStream,
        leftover: Vec<u8>,
        guard: ConnGuard,
    },
    Text {
        id: u64,
        payload: String,
        _permit: EventPermit,
    },
    Ping {
        id: u64,
        payload: Vec<u8>,
        _permit: EventPermit,
    },
    Disconnected {
        id: u64,
        close_code: u16,
    },
}

pub(super) enum Outbound {
    Raw(Vec<u8>),
    Frame(Arc<[u8]>),
    Ping,
    Pong(Vec<u8>),
    Close(u16, &'static str),
}

pub(in crate::web) struct Viewer {
    pub role: Role,
    pub language: Language,
    pub out_tx: Option<SyncSender<Outbound>>,
    pub socket: TcpStream,
    pub encoder: SceneEncoder,
    pub last_seen_ms: Arc<AtomicU64>,
    pub last_ping: Instant,
    pub refused_commands: usize,
    pub graceful_close: bool,
}

impl Viewer {
    pub(super) fn try_send(&self, item: Outbound) -> bool {
        self.out_tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(item).is_ok())
    }
}

/// When a synchronous server command (such as a long wait) blocks the event
/// loop longer than `ws_ping_interval`, advance each viewer's `last_seen_ms`
/// by the stall duration and schedule an immediate ping so responsive clients
/// keep their connection (#360).
pub(in crate::web) fn shift_viewers_after_stall(
    viewers: &mut BTreeMap<u64, Viewer>,
    stalled: Duration,
    after: Instant,
    started: Instant,
    timeouts: &ServerTimeouts,
) {
    if stalled < timeouts.ws_ping_interval {
        return;
    }
    let stalled_ms = u64::try_from(stalled.as_millis()).unwrap_or(u64::MAX);
    let after_ms =
        u64::try_from(after.saturating_duration_since(started).as_millis()).unwrap_or(u64::MAX);
    let due_ping = after
        .checked_sub(timeouts.ws_ping_interval)
        .unwrap_or(started);
    for viewer in viewers.values_mut() {
        let old = viewer.last_seen_ms.load(Ordering::Acquire);
        let shifted = old.saturating_add(stalled_ms).min(after_ms);
        let _ = viewer.last_seen_ms.fetch_max(shifted, Ordering::Release);
        viewer.last_ping = due_ping;
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.out_tx.take();
        if !self.graceful_close {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

pub(super) struct ConnGuard(pub(super) Arc<AtomicUsize>);

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// RAII guard ensuring `shutdown` is set even when `serve_on`'s `thread::scope`
/// unwinds, preventing scope-join deadlocks before `flush_saves`.
pub(super) struct ScopeShutdown<'a>(pub(super) &'a AtomicBool);

impl Drop for ScopeShutdown<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// State-keyed cache of `Snapshot`s built for the current game/desk state so
/// multi-watcher connects, no-op `Language` frames, refused watcher commands,
/// and malformed JSON do not trigger redundant `Snapshot::new` passes.
pub(super) struct SnapshotCache {
    entries: Vec<(Language, Snapshot)>,
    world_views: Vec<crate::view::snapshot::CachedWorldView>,
    recipe_fresh: crate::view::snapshot::RecipeFreshCache,
    next_scene_gen: u64,
    #[cfg(test)]
    builds: Arc<AtomicUsize>,
}

impl SnapshotCache {
    pub(super) fn new(#[cfg(test)] builds: Arc<AtomicUsize>) -> Self {
        Self {
            entries: Vec::new(),
            world_views: Vec::new(),
            recipe_fresh: Default::default(),
            next_scene_gen: 0,
            #[cfg(test)]
            builds,
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns whether applying `command` can swap or reset the active world.
    pub(super) fn command_resets_world(
        command: &client::Command,
        game: &Session<'_>,
        slots: &Slots,
    ) -> bool {
        slots.selected.is_some()
            || game.question.is_some()
            || matches!(
                command,
                client::Command::Load {}
                    | client::Command::Restart {}
                    | client::Command::Slot { .. }
                    | client::Command::Answer { .. }
            )
    }

    pub(super) fn clear_all(&mut self) {
        self.entries.clear();
        self.world_views.clear();
        self.recipe_fresh.clear();
    }

    /// Inspect only the projected squares sent to the requesting viewer.
    /// A free LOOK cursor on another floor does not move a spectator.
    fn inspect(
        &mut self,
        game: &Session<'_>,
        slots: &Slots,
        walk: Option<&Walk>,
        last: Option<&Reply>,
        viewer: &Viewer,
        at: Point,
    ) -> String {
        let language = viewer.language;
        let view = View {
            language,
            color: false,
        };
        if !game.mission.scenario_world() {
            return view.inspect(&game.mission, at);
        }
        let snapshot = self.get_or_build(game, slots, walk, last, language);
        view.inspect_web(
            &game.mission,
            snapshot.web_scene(viewer.role == Role::Watch),
            at,
        )
    }

    pub(super) fn get_or_build(
        &mut self,
        game: &Session<'_>,
        slots: &Slots,
        walk: Option<&Walk>,
        last: Option<&Reply>,
        language: Language,
    ) -> &Snapshot {
        if let Some(pos) = self.entries.iter().position(|(l, _)| *l == language) {
            return &self.entries[pos].1;
        }
        #[cfg(test)]
        self.builds.fetch_add(1, Ordering::Relaxed);
        let st = status(slots, walk, last);
        self.entries.push((
            language,
            Snapshot::for_web_cached(
                game,
                st,
                language,
                &mut self.world_views,
                &mut self.recipe_fresh,
                &mut self.next_scene_gen,
            ),
        ));
        let idx = self.entries.len() - 1;
        &self.entries[idx].1
    }
}

pub(super) fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(super) fn parse_role(query: &str) -> Result<Role, (u16, &'static str)> {
    if query.is_empty() {
        return Ok(Role::Player);
    }
    let mut role = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            return Err((400, "Bad Request"));
        }
        let (key, value) = pair.split_once('=').ok_or((400, "Bad Request"))?;
        match key {
            "role" => {
                if role.is_some() {
                    return Err((400, "Bad Request"));
                }
                role = Some(match value {
                    "player" => Role::Player,
                    "watch" => Role::Watch,
                    _ => return Err((400, "Bad Request")),
                });
            }
            _ => return Err((400, "Bad Request")),
        }
    }
    Ok(role.unwrap_or(Role::Player))
}

pub(in crate::web) fn encode_json_frame(msg: &ServerMsg<'_>) -> Option<Vec<u8>> {
    serde_json::to_string(msg)
        .ok()
        .map(|text| ws::encode_text(&text))
}

pub(in crate::web) fn send_json(viewer: &Viewer, msg: &ServerMsg<'_>) -> bool {
    let Some(bytes) = encode_json_frame(msg) else {
        return false;
    };
    viewer.try_send(Outbound::Frame(Arc::from(bytes)))
}

fn close_reason(code: u16) -> &'static str {
    match code {
        1000 => "closing",
        1001 => "idle timeout",
        1002 => "protocol error",
        1003 => "unsupported command",
        1007 => "invalid utf-8",
        1008 => "rate limit",
        1009 => "message too large",
        4401 => "access ended",
        4403 => "forbidden",
        4503 => "service unavailable",
        _ => "",
    }
}

pub(in crate::web) fn close_viewer(viewer: &mut Viewer, code: u16, graceful: bool) {
    if graceful && viewer.try_send(Outbound::Close(code, close_reason(code))) {
        viewer.graceful_close = true;
        viewer.out_tx.take();
    } else {
        viewer.graceful_close = false;
        viewer.out_tx.take();
        let _ = viewer.socket.shutdown(Shutdown::Both);
    }
}

/// Writes `data` to `stream` under a total wall-clock `deadline`, shrinking
/// `SO_SNDTIMEO` before each partial write so 1-byte trickling peers cannot
/// stall a writer thread indefinitely.
fn write_all_deadline(
    stream: &mut TcpStream,
    mut data: &[u8],
    deadline: Instant,
) -> io::Result<()> {
    while !data.is_empty() {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "write deadline"));
        };
        if rem.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "write deadline"));
        }
        stream.set_write_timeout(Some(rem))?;
        match stream.write(data) {
            Ok(0) => {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "write zero bytes"));
            }
            Ok(n) => data = &data[n..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

pub(super) fn write_ws_loop<G: Send + 'static>(
    mut stream: TcpStream,
    out_rx: mpsc::Receiver<Outbound>,
    write_deadline: Duration,
    _guard: Arc<G>,
) {
    while let Ok(item) = out_rx.recv() {
        let deadline = Instant::now() + write_deadline;
        let res = match item {
            Outbound::Raw(bytes) => write_all_deadline(&mut stream, &bytes, deadline),
            Outbound::Frame(bytes) => write_all_deadline(&mut stream, &bytes, deadline),
            Outbound::Ping => write_all_deadline(&mut stream, &ws::encode_ping(), deadline),
            Outbound::Pong(payload) => {
                write_all_deadline(&mut stream, &ws::encode_pong(&payload), deadline)
            }
            Outbound::Close(code, reason) => {
                let _ = write_all_deadline(
                    &mut stream,
                    &ws::encode_close_reason(code, reason),
                    deadline,
                );
                let _ = stream.shutdown(Shutdown::Write);
                return;
            }
        };
        if res.is_err() {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// Sends an HTTP error status with bounded write/drain timeouts so the peer
/// reads the response instead of hitting a TCP RST on close.
pub(super) fn reject_status(mut stream: TcpStream, code: u16, reason: &str) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let _ = http::write_error(&mut stream, code, reason, "");
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut drain = [0u8; 1024];
    for _ in 0..4 {
        if !matches!(stream.read(&mut drain), Ok(n) if n > 0) {
            break;
        }
    }
}

pub(super) fn reject_busy(stream: TcpStream) {
    reject_status(stream, 503, "Service Unavailable");
}

struct ConnCtx<'a> {
    local_addr: SocketAddr,
    roots: &'a StaticRoots,
    allowed_hosts: &'a AllowedHosts,
    player_connected: &'a AtomicBool,
    default_locale_id: &'static str,
    http_read_timeout: Duration,
}

/// Lobby and local creation requests accept a small JSON draft. A gameplay
/// WebSocket upgrade uses the same validation with a zero body limit.
const MAX_POST_BODY: usize = 4096;

struct RequestParts {
    req: http::Request,
    body: Vec<u8>,
    leftover: Vec<u8>,
}

fn read_request(
    stream: &mut TcpStream,
    local: SocketAddr,
    allowed_hosts: &AllowedHosts,
    timeout: Duration,
    max_body: usize,
) -> Option<RequestParts> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut reader = BufReader::new(&*stream);
    let parsed = http::parse_request_with_body_limit(
        &mut reader,
        Some(Instant::now() + timeout),
        max_body,
        |rem| {
            let _ = stream.set_read_timeout(Some(rem));
        },
    );
    let (req, body) = match parsed {
        Ok(parsed) => parsed?,
        Err((code, reason)) => {
            let _ = http::write_error(stream, code, reason, "");
            return None;
        }
    };
    let Some(host) = req.header("host") else {
        let _ = http::write_error(stream, 400, "Bad Request", "");
        return None;
    };
    if !http::is_allowed_host_with_extra(host, local, allowed_hosts) {
        let _ = http::write_error(stream, 403, "Forbidden", "");
        return None;
    }
    Some(RequestParts {
        req,
        body,
        leftover: reader.buffer().to_vec(),
    })
}

fn handle_connection(
    mut stream: TcpStream,
    ctx: ConnCtx<'_>,
    tx: &SyncSender<Event>,
    guard: ConnGuard,
) {
    let ConnCtx {
        local_addr,
        roots,
        allowed_hosts,
        player_connected,
        default_locale_id,
        http_read_timeout,
    } = ctx;
    let Some(RequestParts { req, leftover, .. }) =
        read_request(&mut stream, local_addr, allowed_hosts, http_read_timeout, 0)
    else {
        return;
    };
    if req.path == "/api/status" {
        let connected = player_connected.load(Ordering::Acquire);
        let body = format!("{{\"player_connected\":{connected},\"lang\":\"{default_locale_id}\"}}");
        let _ = http::serve_json(&mut stream, &req.method, &body);
        return;
    }
    if req.path == "/ws" {
        let key = match ws::validate_upgrade_with_hosts(&req, local_addr, allowed_hosts) {
            Ok(key) => key,
            Err((code, reason)) => {
                let _ = http::write_error(&mut stream, code, reason, "");
                return;
            }
        };
        let role = match parse_role(&req.query) {
            Ok(role) => role,
            Err((code, reason)) => {
                let _ = http::write_error(&mut stream, code, reason, "");
                return;
            }
        };
        if let Err(TrySendError::Full(Event::Upgrade { stream, .. })) =
            tx.try_send(Event::Upgrade {
                role,
                key,
                stream,
                leftover,
                guard,
            })
        {
            reject_busy(stream);
        }
        return;
    }
    if let Some(raw_pack) = req.path.strip_prefix("/api/soundpack/") {
        let Some(pack_id) = http::percent_decode(raw_pack) else {
            let _ = http::write_error(&mut stream, 400, "Bad Request", "");
            return;
        };
        match soundpacks::manifest_json(roots, &pack_id) {
            Some(body) => {
                let _ = http::serve_json(&mut stream, &req.method, &body);
            }
            None => {
                let _ = http::write_error(&mut stream, 404, "Not Found", "");
            }
        }
        return;
    }
    let _ = stream.set_write_timeout(Some(STATIC_WRITE_TIMEOUT));
    let _ = http::serve_static_with_range(
        &mut stream,
        &req.method,
        (&req.path, &req.query),
        req.header("range"),
        &roots.with_mods_of(&req.query),
    );
}

/// Inbound WebSocket frame events emitted by [`read_ws_into`].
pub(super) enum WsFrameEvent {
    Text {
        id: u64,
        payload: String,
        _permit: EventPermit,
    },
    Ping {
        id: u64,
        payload: Vec<u8>,
        _permit: EventPermit,
    },
    Disconnected {
        id: u64,
        close_code: u16,
    },
}

pub(super) struct ReadLoopCtx<'a, E, G> {
    pub id: u64,
    pub stream: TcpStream,
    pub leftover: Vec<u8>,
    pub started: Instant,
    pub last_seen_ms: Arc<AtomicU64>,
    pub message_budget: Duration,
    pub shutdown: &'a AtomicBool,
    pub tx: &'a SyncSender<E>,
    pub _guard: Arc<G>,
}

pub(super) fn read_ws_into<E: Send + 'static, G: Send + 'static>(
    ctx: ReadLoopCtx<'_, E, G>,
    wrap: impl Fn(WsFrameEvent) -> E,
) {
    let ReadLoopCtx {
        id,
        stream,
        leftover,
        started,
        last_seen_ms,
        message_budget,
        shutdown,
        tx,
        _guard,
    } = ctx;
    let _ = stream.set_read_timeout(Some(WS_READ_TIMEOUT));
    // Every step is one small frame. Never hold it back for the previous ACK.
    let _ = stream.set_nodelay(true);
    let mut reader = io::Cursor::new(leftover).chain(&stream);
    let mut pending_text = None;
    let in_flight = Arc::new(AtomicUsize::new(0));
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        match ws::read_frame_with_deadline(&mut reader, &mut pending_text, message_budget, || {
            shutdown.load(Ordering::Acquire)
        }) {
            Ok(ws::Frame::Text(payload)) => {
                last_seen_ms.store(elapsed_ms(started), Ordering::Release);
                let prev = in_flight.fetch_add(1, Ordering::AcqRel);
                if prev >= MAX_IN_FLIGHT_PER_CONN {
                    in_flight.fetch_sub(1, Ordering::AcqRel);
                    let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                        id,
                        close_code: 1008,
                    }));
                    return;
                }
                let permit = EventPermit(Arc::clone(&in_flight));
                match tx.try_send(wrap(WsFrameEvent::Text {
                    id,
                    payload,
                    _permit: permit,
                })) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                            id,
                            close_code: 1008,
                        }));
                        return;
                    }
                    Err(TrySendError::Disconnected(_)) => break,
                }
            }
            Ok(ws::Frame::Ping(payload)) => {
                last_seen_ms.store(elapsed_ms(started), Ordering::Release);
                let prev = in_flight.fetch_add(1, Ordering::AcqRel);
                if prev >= MAX_IN_FLIGHT_PER_CONN {
                    in_flight.fetch_sub(1, Ordering::AcqRel);
                    let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                        id,
                        close_code: 1008,
                    }));
                    return;
                }
                let permit = EventPermit(Arc::clone(&in_flight));
                match tx.try_send(wrap(WsFrameEvent::Ping {
                    id,
                    payload,
                    _permit: permit,
                })) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                            id,
                            close_code: 1008,
                        }));
                        return;
                    }
                    Err(TrySendError::Disconnected(_)) => break,
                }
            }
            Ok(ws::Frame::Pong(_)) => {
                last_seen_ms.store(elapsed_ms(started), Ordering::Release);
            }
            Ok(ws::Frame::Close) | Err(ws::ReadError::Eof) => break,
            Err(ws::ReadError::TooLarge) => {
                let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                    id,
                    close_code: 1009,
                }));
                return;
            }
            Err(ws::ReadError::InvalidUtf8) => {
                let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                    id,
                    close_code: 1007,
                }));
                return;
            }
            Err(ws::ReadError::Unsupported) => {
                let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                    id,
                    close_code: 1003,
                }));
                return;
            }
            Err(ws::ReadError::Protocol) => {
                let _ = tx.send(wrap(WsFrameEvent::Disconnected {
                    id,
                    close_code: 1002,
                }));
                return;
            }
            Err(ws::ReadError::Io) => break,
        }
    }
    let _ = tx.send(wrap(WsFrameEvent::Disconnected {
        id,
        close_code: 1000,
    }));
}

fn read_ws_loop(ctx: ReadLoopCtx<'_, Event, ConnGuard>) {
    read_ws_into(ctx, |ev| match ev {
        WsFrameEvent::Text {
            id,
            payload,
            _permit,
        } => Event::Text {
            id,
            payload,
            _permit,
        },
        WsFrameEvent::Ping {
            id,
            payload,
            _permit,
        } => Event::Ping {
            id,
            payload,
            _permit,
        },
        WsFrameEvent::Disconnected { id, close_code } => Event::Disconnected { id, close_code },
    });
}

/// Keep automatic checkpoints separate from every named web slot and its backup.
pub(super) fn check_web_saves(storage: &Storage<'_, '_>) -> Result<()> {
    for path in &Slots::new(storage.manual.path).paths {
        storage
            .autosave
            .check_alternate(path, None)
            .context("--web requires separate manual and automatic save paths")?;
    }
    Ok(())
}

/// A resumed autosave has no record of the previous manual slot. Wait for a
/// successful manual save or load before writing to a manual slot on exit.
/// Return whether the primary slot now holds the current game.
fn save_active(game: &Session<'_>, slots: &Slots, storage: &Storage<'_, '_>) -> Result<bool> {
    if !slots.manual_chosen && storage.autosave.loaded_from_auto(storage.load)? {
        return Ok(false);
    }
    let path = slots.active_path();
    if path != storage.manual.path {
        storage.autosave.check_alternate(path, storage.load)?;
    }
    let target = checkpoint::Slot {
        path,
        ..*storage.manual
    };
    storage.autosave.save_slot(&target, game)?;
    Ok(path == storage.manual.path)
}

/// Attempt both destinations even after an error. A failed disconnect stays
/// dirty for a retry, and a failed final write must reach the launching process.
pub(super) fn flush_saves(
    game: &Session<'_>,
    slots: &Slots,
    storage: &Storage<'_, '_>,
    save_on_exit: bool,
) -> Result<()> {
    let pending = storage.autosave.flush().context("flushing web autosave");
    if game.mission.phase == crate::mission::Phase::Dead {
        return pending;
    }
    let manual = if save_on_exit {
        save_active(game, slots, storage).context("saving active web slot")
    } else {
        Ok(false)
    };
    let inactive_primary =
        (save_on_exit && !matches!(manual, Ok(true))).then_some(storage.manual.path);
    let automatic = storage.autosave.save_for_resume(game, inactive_primary);
    pending.and(manual).and(automatic)
}

/// A listener address approved before loading a world or opening a socket.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WebBind(SocketAddr);

impl WebBind {
    /// Require a separate opt-in for every non-loopback address, including wildcards.
    pub(crate) fn from_cli(
        addr: Option<SocketAddr>,
        allow_remote: bool,
    ) -> Result<Option<Self>, Notice> {
        match addr {
            None if allow_remote => Err(Notice::new(
                "--web-allow-remote는 --web과 함께 사용하세요",
                "--web-allow-remote requires --web",
            )),
            Some(addr) if !addr.ip().is_loopback() && !allow_remote => Err(Notice::new(
                "웹 서버에는 인증과 TLS가 없습니다. 로컬 플레이에는 --web을 쓰세요. 루프백 외 주소에는 --web-allow-remote가 필요합니다",
                "crt --web has no authentication or TLS. Use --web for local play. Non-loopback addresses require --web-allow-remote",
            )),
            _ => Ok(addr.map(Self)),
        }
    }

    /// Require explicit opt-in before exposing `--lobby` outside loopback.
    pub(crate) fn from_lobby_cli(
        addr: Option<SocketAddr>,
        allow_remote: bool,
    ) -> Result<Option<Self>, Notice> {
        match addr {
            None if allow_remote => Err(Notice::new(
                "--web-allow-remote는 --web 또는 --lobby와 함께 사용하세요",
                "--web-allow-remote requires --web or --lobby",
            )),
            Some(addr) if !addr.ip().is_loopback() && !allow_remote => Err(Notice::new(
                "로비 서버에는 TLS가 없습니다. 로컬 실행에는 --lobby 127.0.0.1:8080을 쓰세요. 루프백 외 주소에는 --web-allow-remote가 필요합니다",
                "crt --lobby has no TLS termination. Use --lobby 127.0.0.1:8080 for local use. Non-loopback addresses require --web-allow-remote",
            )),
            _ => Ok(addr.map(Self)),
        }
    }
}

/// Keep one address throughout selection and play, including when a port
/// was assigned by the OS. Closing a pre-game server never writes a save.
pub(crate) struct Server {
    listener: TcpListener,
    shutdown: Arc<AtomicBool>,
    config: WebConfig,
}

impl Server {
    pub(crate) fn bind(WebBind(addr): WebBind, config: WebConfig) -> Result<Self> {
        let listener =
            TcpListener::bind(addr).with_context(|| format!("cannot bind --web on {addr}"))?;
        let local = listener.local_addr()?;
        let shutdown = Arc::new(AtomicBool::new(false));
        #[cfg(unix)]
        {
            signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown))?;
            signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
        }
        if let Some(warning) = non_loopback_warning(local) {
            eprintln!("{warning}");
        }
        eprintln!("crt --web listening on http://{local}");
        Ok(Self {
            listener,
            shutdown,
            config,
        })
    }

    pub(crate) fn serve<'a>(
        self,
        game: &mut Session<'a>,
        storage: &mut Storage<'a, '_>,
    ) -> Result<()> {
        serve_on(self.listener, game, self.config, storage, self.shutdown)
    }
}

/// Runs the server on an already-bound listener until `Quit` or `shutdown`.
fn serve_on<'a>(
    listener: TcpListener,
    game: &mut Session<'a>,
    config: WebConfig,
    storage: &mut Storage<'a, '_>,
    shutdown: Arc<AtomicBool>,
) -> Result<()> {
    serve_on_with_timeouts(
        listener,
        game,
        config,
        storage,
        shutdown,
        ServerTimeouts::default(),
        #[cfg(test)]
        None,
    )
}

fn serve_on_with_timeouts<'a>(
    listener: TcpListener,
    game: &mut Session<'a>,
    mut config: WebConfig,
    storage: &mut Storage<'a, '_>,
    shutdown: Arc<AtomicBool>,
    timeouts: ServerTimeouts,
    #[cfg(test)] snapshot_builds: Option<Arc<AtomicUsize>>,
) -> Result<()> {
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let initial_locale = config
        .locale
        .unwrap_or_else(|| Language::default().locale());
    config.languages.enable_names_of(&game.mission);
    let (default_lang, notices) = config.languages.open(initial_locale);
    for notice in notices {
        eprintln!("{}", notice.text(default_lang));
    }
    let locale_infos: Vec<LocaleInfo> = LOCALES
        .iter()
        .map(|l| LocaleInfo {
            id: l.id,
            name: l.name,
            available: matches!(l.id, "en_US" | "ko_KR") || config.languages.has_catalog(l),
        })
        .collect();
    game.set_export_language(default_lang);

    let mut slots = Slots::for_load(storage.manual.path, storage.load);
    let mut walk: Option<Walk> = None;
    let mut last_reply: Option<Reply> = None;
    let mut player_id: Option<u64> = None;
    let player_connected = Arc::new(AtomicBool::new(false));
    let mut next_id: u64 = 1;
    let mut needs_flush = true;
    let mut last_manual_save: Option<Instant> = None;
    let active_conns = Arc::new(AtomicUsize::new(0));
    let roots = &config.roots;
    let allowed_hosts = &config.allowed_hosts;
    let started = Instant::now();
    let mut snapshot_cache = SnapshotCache::new(
        #[cfg(test)]
        snapshot_builds.unwrap_or_else(|| Arc::new(AtomicUsize::new(0))),
    );

    let result = thread::scope(|scope| {
        let _scope_shutdown = ScopeShutdown(&shutdown);
        let (tx, rx) = mpsc::sync_channel::<Event>(EVENT_CHANNEL_CAP);
        let mut viewers: BTreeMap<u64, Viewer> = BTreeMap::new();

        let accept_shutdown = Arc::clone(&shutdown);
        let accept_tx = tx.clone();
        let accept_conns = Arc::clone(&active_conns);
        let accept_player_connected = Arc::clone(&player_connected);
        let http_read_timeout = timeouts.http_read_timeout;
        let default_locale_id = initial_locale.id;
        scope.spawn(move || {
            while !accept_shutdown.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let current = accept_conns.fetch_add(1, Ordering::AcqRel);
                        if current >= MAX_CONNS {
                            accept_conns.fetch_sub(1, Ordering::AcqRel);
                            reject_busy(stream);
                            continue;
                        }
                        let guard = ConnGuard(Arc::clone(&accept_conns));
                        let conn_tx = accept_tx.clone();
                        let conn_player = Arc::clone(&accept_player_connected);
                        scope.spawn(move || {
                            let _ = catch_unwind(AssertUnwindSafe(move || {
                                handle_connection(
                                    stream,
                                    ConnCtx {
                                        local_addr,
                                        roots,
                                        allowed_hosts,
                                        player_connected: &conn_player,
                                        default_locale_id,
                                        http_read_timeout,
                                    },
                                    &conn_tx,
                                    guard,
                                );
                            }));
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        });

        let remove_viewer = |id: u64,
                             close_code: u16,
                             graceful: bool,
                             viewers: &mut BTreeMap<u64, Viewer>,
                             player_id: &mut Option<u64>,
                             walk: &mut Option<Walk>,
                             needs_flush: &mut bool,
                             snapshot_cache: &mut SnapshotCache,
                             game: &Session<'a>,
                             slots: &Slots,
                             storage: &mut Storage<'a, '_>| {
            if let Some(mut viewer) = viewers.remove(&id) {
                close_viewer(&mut viewer, close_code, graceful);
            }
            if *player_id == Some(id) {
                *player_id = None;
                player_connected.store(false, Ordering::Release);
                *walk = None;
                if *needs_flush {
                    match flush_saves(game, slots, storage, config.save_on_exit) {
                        Ok(()) => *needs_flush = false,
                        Err(err) => eprintln!("crt --web save failed: {err:#}"),
                    }
                }
                snapshot_cache.clear_all();
            }
        };

        let broadcast = |viewers: &mut BTreeMap<u64, Viewer>,
                         snapshot_cache: &mut SnapshotCache,
                         reply: ReplyCode,
                         game: &Session<'a>,
                         slots: &Slots,
                         walk: Option<&Walk>,
                         last: Option<&Reply>|
         -> Vec<u64> {
            let mut dead = Vec::new();
            for (&id, viewer) in viewers.iter_mut() {
                viewer.refused_commands = 0;
                let snap = snapshot_cache.get_or_build(game, slots, walk, last, viewer.language);
                let wire = viewer
                    .encoder
                    .encode_for_role(snap, viewer.role == Role::Watch);
                let msg = ServerMsg::Snapshot {
                    reply,
                    snapshot: wire,
                };
                if !send_json(viewer, &msg) {
                    dead.push(id);
                }
            }
            dead
        };

        let sweep_interval = (timeouts.ws_ping_interval / 2)
            .clamp(Duration::from_millis(10), Duration::from_millis(500));
        let recv_wait = LOOP_TICK.min(sweep_interval);
        let mut last_sweep = started;

        while !shutdown.load(Ordering::Acquire) {
            let event = match rx.recv_timeout(recv_wait) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };

            // Heartbeat Ping keepalive & stale/dead-socket eviction run at the
            // top of every tick before event-branch `continue`s so a stream of
            // incoming upgrades or watcher traffic can never starve eviction.
            let now = Instant::now();
            if now.duration_since(last_sweep) >= sweep_interval {
                last_sweep = now;
                let now_ms = elapsed_ms(started);
                let idle_limit_ms =
                    u64::try_from(timeouts.ws_idle_timeout.as_millis()).unwrap_or(u64::MAX);
                let ping_after_ms =
                    u64::try_from(timeouts.ws_ping_interval.as_millis()).unwrap_or(u64::MAX);
                let mut stale = Vec::new();
                for (&id, viewer) in &mut viewers {
                    let idle_ms =
                        now_ms.saturating_sub(viewer.last_seen_ms.load(Ordering::Acquire));
                    if idle_ms >= idle_limit_ms {
                        stale.push(id);
                    } else if idle_ms >= ping_after_ms
                        && now.duration_since(viewer.last_ping) >= timeouts.ws_ping_interval
                    {
                        viewer.last_ping = now;
                        if !viewer.try_send(Outbound::Ping) {
                            stale.push(id);
                        }
                    }
                }
                for id in stale {
                    remove_viewer(
                        id,
                        1001,
                        false,
                        &mut viewers,
                        &mut player_id,
                        &mut walk,
                        &mut needs_flush,
                        &mut snapshot_cache,
                        game,
                        &slots,
                        storage,
                    );
                }
            }

            let Some(event) = event else {
                continue;
            };
            match event {
                Event::Upgrade {
                    role,
                    key,
                    stream,
                    leftover,
                    guard,
                } => {
                    if role == Role::Player && player_id.is_some() {
                        scope.spawn(move || {
                            let _ = catch_unwind(AssertUnwindSafe(move || {
                                reject_status(stream, 409, "Conflict");
                                drop(guard);
                            }));
                        });
                        continue;
                    }
                    if role == Role::Watch {
                        let watch_count =
                            viewers.values().filter(|v| v.role == Role::Watch).count();
                        if watch_count >= MAX_WATCHERS {
                            scope.spawn(move || {
                                let _ = catch_unwind(AssertUnwindSafe(move || {
                                    reject_busy(stream);
                                    drop(guard);
                                }));
                            });
                            continue;
                        }
                    }
                    let Ok(reader_stream) = stream.try_clone() else {
                        continue;
                    };
                    let Ok(writer_stream) = stream.try_clone() else {
                        continue;
                    };
                    let id = next_id;
                    next_id += 1;
                    let mut encoder = SceneEncoder::new();
                    let snap = snapshot_cache.get_or_build(
                        game,
                        &slots,
                        walk.as_ref(),
                        last_reply.as_ref(),
                        default_lang,
                    );
                    let available_tilesets = http::installed_tilesets(config.roots.gfx.as_deref());
                    let default_tileset = if available_tilesets.contains(&DEFAULT_TILESET) {
                        DEFAULT_TILESET
                    } else {
                        available_tilesets.first().copied().unwrap_or("")
                    };
                    let (default_soundpack, available_soundpacks) =
                        soundpacks::discover_soundpacks(&config.roots);
                    let welcome = ServerMsg::Welcome {
                        role,
                        default_tileset,
                        tilesets: &available_tilesets,
                        default_soundpack: &default_soundpack,
                        soundpacks: &available_soundpacks,
                        locales: &locale_infos,
                        mods: world_mods(game),
                        snapshot: encoder.encode_for_role(snap, role == Role::Watch),
                    };
                    let Some(welcome_frame) = encode_json_frame(&welcome) else {
                        continue;
                    };
                    let mut init_bytes = ws::encode_handshake(&key);
                    init_bytes.extend_from_slice(&welcome_frame);
                    let (out_tx, out_rx) = mpsc::sync_channel::<Outbound>(OUTBOUND_QUEUE_CAP);
                    if out_tx.try_send(Outbound::Raw(init_bytes)).is_err() {
                        continue;
                    }
                    if role == Role::Player {
                        player_id = Some(id);
                        player_connected.store(true, Ordering::Release);
                    }
                    let now = Instant::now();
                    let last_seen_ms = Arc::new(AtomicU64::new(elapsed_ms(started)));
                    let shared_guard = Arc::new(guard);
                    viewers.insert(
                        id,
                        Viewer {
                            role,
                            language: default_lang,
                            out_tx: Some(out_tx),
                            socket: stream,
                            encoder,
                            last_seen_ms: Arc::clone(&last_seen_ms),
                            last_ping: now,
                            refused_commands: 0,
                            graceful_close: false,
                        },
                    );
                    let write_deadline = timeouts.ws_write_deadline;
                    let writer_guard = Arc::clone(&shared_guard);
                    scope.spawn(move || {
                        let _ = catch_unwind(AssertUnwindSafe(move || {
                            write_ws_loop(writer_stream, out_rx, write_deadline, writer_guard);
                        }));
                    });
                    let reader_shutdown = Arc::clone(&shutdown);
                    let reader_tx = tx.clone();
                    let message_budget = timeouts.ws_message_deadline;
                    scope.spawn(move || {
                        let _ = catch_unwind(AssertUnwindSafe(move || {
                            read_ws_loop(ReadLoopCtx {
                                id,
                                stream: reader_stream,
                                leftover,
                                started,
                                last_seen_ms,
                                message_budget,
                                shutdown: &reader_shutdown,
                                tx: &reader_tx,
                                _guard: shared_guard,
                            });
                        }));
                    });
                }
                Event::Ping {
                    id,
                    payload,
                    _permit,
                } => {
                    let ok = viewers
                        .get(&id)
                        .is_some_and(|viewer| viewer.try_send(Outbound::Pong(payload)));
                    if !ok && viewers.contains_key(&id) {
                        remove_viewer(
                            id,
                            1008,
                            false,
                            &mut viewers,
                            &mut player_id,
                            &mut walk,
                            &mut needs_flush,
                            &mut snapshot_cache,
                            game,
                            &slots,
                            storage,
                        );
                    }
                }
                Event::Disconnected { id, close_code } => {
                    remove_viewer(
                        id,
                        close_code,
                        true,
                        &mut viewers,
                        &mut player_id,
                        &mut walk,
                        &mut needs_flush,
                        &mut snapshot_cache,
                        game,
                        &slots,
                        storage,
                    );
                }
                Event::Text {
                    id,
                    payload,
                    _permit,
                } => {
                    let Some(viewer_role) = viewers.get(&id).map(|v| v.role) else {
                        continue;
                    };
                    let Ok(msg) = serde_json::from_str::<ClientMsg>(&payload) else {
                        if viewer_role != Role::Player {
                            remove_viewer(
                                id,
                                1003,
                                true,
                                &mut viewers,
                                &mut player_id,
                                &mut walk,
                                &mut needs_flush,
                                &mut snapshot_cache,
                                game,
                                &slots,
                                storage,
                            );
                            continue;
                        }
                        if let Some(viewer) = viewers.get_mut(&id) {
                            let snap = snapshot_cache.get_or_build(
                                game,
                                &slots,
                                walk.as_ref(),
                                last_reply.as_ref(),
                                viewer.language,
                            );
                            let err_msg = ServerMsg::Refused {
                                code: Refused::NotNow,
                                snapshot: viewer.encoder.encode_for_role(snap, false),
                            };
                            if !send_json(viewer, &err_msg) {
                                remove_viewer(
                                    id,
                                    1008,
                                    false,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    game,
                                    &slots,
                                    storage,
                                );
                            }
                        }
                        continue;
                    };
                    match msg {
                        ClientMsg::Inspect { x, y } => {
                            let Some(viewer) = viewers.get(&id) else {
                                continue;
                            };
                            let text = snapshot_cache.inspect(
                                game,
                                &slots,
                                walk.as_ref(),
                                last_reply.as_ref(),
                                viewer,
                                Point { x, y },
                            );
                            let reply = ServerMsg::Inspect { x, y, text: &text };
                            if !send_json(viewer, &reply) {
                                remove_viewer(
                                    id,
                                    1008,
                                    false,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    game,
                                    &slots,
                                    storage,
                                );
                            }
                        }
                        ClientMsg::Language { language } => {
                            let Some(target) = Locale::named(&language) else {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_cache.get_or_build(
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                        viewer.language,
                                    );
                                    let refused = ServerMsg::Refused {
                                        code: Refused::NotNow,
                                        snapshot: viewer
                                            .encoder
                                            .encode_for_role(snap, viewer.role == Role::Watch),
                                    };
                                    if !send_json(viewer, &refused) {
                                        remove_viewer(
                                            id,
                                            1008,
                                            false,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            game,
                                            &slots,
                                            storage,
                                        );
                                    }
                                }
                                continue;
                            };
                            let (opened, notices) = config.languages.open(target);
                            for notice in notices {
                                eprintln!("{}", notice.text(opened));
                            }
                            let Some(viewer) = viewers.get_mut(&id) else {
                                continue;
                            };
                            if viewer.language != opened {
                                viewer.language = opened;
                                if viewer.role == Role::Player {
                                    game.set_export_language(opened);
                                }
                            }
                            let snap = snapshot_cache.get_or_build(
                                game,
                                &slots,
                                walk.as_ref(),
                                last_reply.as_ref(),
                                viewer.language,
                            );
                            let reply = ServerMsg::Snapshot {
                                reply: ReplyCode::Done,
                                snapshot: viewer
                                    .encoder
                                    .encode_for_role(snap, viewer.role == Role::Watch),
                            };
                            if !send_json(viewer, &reply) {
                                remove_viewer(
                                    id,
                                    1008,
                                    false,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    game,
                                    &slots,
                                    storage,
                                );
                            }
                        }
                        ClientMsg::Command { command } => {
                            if viewer_role != Role::Player {
                                let mut evict_code = None;
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    viewer.refused_commands =
                                        viewer.refused_commands.saturating_add(1);
                                    if viewer.refused_commands > MAX_WATCHER_REFUSED {
                                        evict_code = Some((1008, true));
                                    } else {
                                        let snap = snapshot_cache.get_or_build(
                                            game,
                                            &slots,
                                            walk.as_ref(),
                                            last_reply.as_ref(),
                                            viewer.language,
                                        );
                                        let refused = ServerMsg::Refused {
                                            code: Refused::ReadOnly,
                                            snapshot: viewer.encoder.encode_for_role(snap, true),
                                        };
                                        if !send_json(viewer, &refused) {
                                            evict_code = Some((1008, false));
                                        }
                                    }
                                }
                                if let Some((code, graceful)) = evict_code {
                                    remove_viewer(
                                        id,
                                        code,
                                        graceful,
                                        &mut viewers,
                                        &mut player_id,
                                        &mut walk,
                                        &mut needs_flush,
                                        &mut snapshot_cache,
                                        game,
                                        &slots,
                                        storage,
                                    );
                                }
                                continue;
                            }
                            let is_manual_save = matches!(command, client::Command::Save {});
                            let save_would_write = is_manual_save
                                && (slots.selected.is_none()
                                    || slots.pending == Some(client::slots::Action::Write));
                            if save_would_write
                                && last_manual_save
                                    .is_some_and(|t| t.elapsed() < timeouts.min_save_interval)
                            {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_cache.get_or_build(
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                        viewer.language,
                                    );
                                    let refused = ServerMsg::Refused {
                                        code: Refused::NotNow,
                                        snapshot: viewer.encoder.encode_for_role(snap, false),
                                    };
                                    if !send_json(viewer, &refused) {
                                        remove_viewer(
                                            id,
                                            1008,
                                            false,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            game,
                                            &slots,
                                            storage,
                                        );
                                    }
                                }
                                continue;
                            }
                            let save_quit = matches!(command, client::Command::SaveQuit {});
                            let resets_world =
                                SnapshotCache::command_resets_world(&command, game, &slots);
                            // Save and quit obeys the same slot policy as a
                            // disconnect. A resumed autosave has no manual
                            // slot until the player explicitly chooses one.
                            let before_cmd = Instant::now();
                            let reply = if save_quit {
                                match flush_saves(game, &slots, storage, config.save_on_exit) {
                                    Ok(()) => {
                                        needs_flush = false;
                                        window::apply(
                                            client::Command::Quit {},
                                            game,
                                            Desk {
                                                slots: &mut slots,
                                                walk: &mut walk,
                                                storage,
                                            },
                                        )
                                    }
                                    Err(detail) => {
                                        game.notice = Some(crate::controls::Notice::SaveFailed);
                                        Reply::Refused(client::Refusal {
                                            kind: Refused::Slot,
                                            detail,
                                        })
                                    }
                                }
                            } else {
                                let msg_lang =
                                    viewers.get(&id).map_or(Language::Ko, |v| v.language);
                                crate::translate::Tongue::with_message_korean(msg_lang, || {
                                    window::apply(
                                        command,
                                        game,
                                        Desk {
                                            slots: &mut slots,
                                            walk: &mut walk,
                                            storage,
                                        },
                                    )
                                })
                            };
                            let after_cmd = Instant::now();
                            shift_viewers_after_stall(
                                &mut viewers,
                                after_cmd.saturating_duration_since(before_cmd),
                                after_cmd,
                                started,
                                &timeouts,
                            );
                            match reply {
                                Reply::Refused(refusal) => {
                                    let code = refusal.kind;
                                    last_reply = Some(Reply::Refused(refusal));
                                    snapshot_cache.clear();
                                    let mut dead = Vec::new();
                                    for (&vid, viewer) in &mut viewers {
                                        let snap = snapshot_cache.get_or_build(
                                            game,
                                            &slots,
                                            walk.as_ref(),
                                            last_reply.as_ref(),
                                            viewer.language,
                                        );
                                        let wire = viewer
                                            .encoder
                                            .encode_for_role(snap, viewer.role == Role::Watch);
                                        let ok = if vid == id {
                                            send_json(
                                                viewer,
                                                &ServerMsg::Refused {
                                                    code,
                                                    snapshot: wire,
                                                },
                                            )
                                        } else {
                                            send_json(
                                                viewer,
                                                &ServerMsg::Snapshot {
                                                    reply: ReplyCode::Done,
                                                    snapshot: wire,
                                                },
                                            )
                                        };
                                        if !ok {
                                            dead.push(vid);
                                        }
                                    }
                                    for vid in dead {
                                        remove_viewer(
                                            vid,
                                            1008,
                                            false,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            game,
                                            &slots,
                                            storage,
                                        );
                                    }
                                }
                                Reply::Ignored => {
                                    if let Some(viewer) = viewers.get_mut(&id) {
                                        let snap = snapshot_cache.get_or_build(
                                            game,
                                            &slots,
                                            walk.as_ref(),
                                            last_reply.as_ref(),
                                            viewer.language,
                                        );
                                        let wire = viewer.encoder.encode_for_role(snap, false);
                                        if !send_json(
                                            viewer,
                                            &ServerMsg::Snapshot {
                                                reply: ReplyCode::Ignored,
                                                snapshot: wire,
                                            },
                                        ) {
                                            remove_viewer(
                                                id,
                                                1008,
                                                false,
                                                &mut viewers,
                                                &mut player_id,
                                                &mut walk,
                                                &mut needs_flush,
                                                &mut snapshot_cache,
                                                game,
                                                &slots,
                                                storage,
                                            );
                                        }
                                    }
                                }
                                other => {
                                    let code = match other {
                                        Reply::Done => ReplyCode::Done,
                                        Reply::Unsaved => ReplyCode::Unsaved,
                                        Reply::Confirm => ReplyCode::Confirm,
                                        Reply::Menu => ReplyCode::Menu,
                                        Reply::Quit => ReplyCode::Quit,
                                        Reply::Ignored | Reply::Refused(_) => unreachable!(),
                                    };
                                    if is_manual_save
                                        && matches!(code, ReplyCode::Done | ReplyCode::Unsaved)
                                    {
                                        last_manual_save = Some(Instant::now());
                                    }
                                    if code != ReplyCode::Quit {
                                        needs_flush = true;
                                    }
                                    last_reply = Some(other);
                                    if resets_world {
                                        snapshot_cache.clear_all();
                                    } else {
                                        snapshot_cache.clear();
                                    }
                                    let dead = broadcast(
                                        &mut viewers,
                                        &mut snapshot_cache,
                                        code,
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                    );
                                    for vid in dead {
                                        remove_viewer(
                                            vid,
                                            1008,
                                            false,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            game,
                                            &slots,
                                            storage,
                                        );
                                    }
                                    if code == ReplyCode::Quit {
                                        shutdown.store(true, Ordering::Release);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        shutdown.store(true, Ordering::Release);
        for (_, mut viewer) in std::mem::take(&mut viewers) {
            close_viewer(&mut viewer, 1000, true);
        }
        Ok(())
    });

    if needs_flush {
        flush_saves(game, &slots, storage, config.save_on_exit)?;
    }
    result
}
