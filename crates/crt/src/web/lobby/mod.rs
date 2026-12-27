//! DCSS WebTiles ("돌죽")-style multi-user lobby server (`crt --lobby`).
//!
//! Serves up to 32 concurrent WebSocket users (players across isolated game
//! rooms, live spectators, and lobby viewers) from a single pure-Rust process
//! sharing one immutable `Catalog` and `MapLibrary`.

mod auth;
mod guest;
mod room;
mod state;
#[cfg(test)]
mod tests;

use std::{
    io::{self, BufReader},
    net::{SocketAddr, TcpListener, TcpStream},
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use crt_core::{Catalog, MapLibrary};
use serde::Deserialize;

use auth::{validate_username, AuthStore};
use room::{create_or_load_session, run_room, RoomEvent, RoomParams};
use state::{
    GameMode, LobbyState, RoomHandle, RoomSummary, UserSlotGuard, MAX_HTTP_CONNS, ROOM_IDLE_REAP,
};
pub(crate) use state::{DEFAULT_MAX_USERS, MAX_LOBBY_USERS};

use super::{
    elapsed_ms, http, parse_role, read_ws_into, reject_busy, reject_status, write_ws_loop, ws,
    AllowedHosts, ConnGuard, Outbound, ReadLoopCtx, Role, ScopeShutdown, ServerTimeouts,
    StaticRoots, WebBind, WsFrameEvent, HTTP_READ_TIMEOUT, STATIC_WRITE_TIMEOUT, WRITE_TIMEOUT,
};
use crate::{
    translate::{Languages, Locale},
    view::Language,
};

/// Maximum JSON request body accepted by lobby POST endpoints.
const MAX_POST_BODY: usize = 4096;
/// Inbound capacity of each room's upgrade/revocation channel.
const ROOM_EXTERNAL_CAP: usize = 64;
/// Inbound capacity for a single `/ws/lobby` subscriber's chat frames.
const LOBBY_WS_EVENT_CAP: usize = 32;
/// Outbound queue capacity for a `/ws/lobby` subscriber so 32-user join/update
/// bursts do not overflow the smaller game-frame queue.
const LOBBY_OUTBOUND_QUEUE_CAP: usize = 64;

/// Configuration passed into [`serve_lobby`].
pub(crate) struct LobbyConfig {
    pub roots: StaticRoots,
    pub allowed_hosts: AllowedHosts,
    pub languages: Languages,
    pub locale: Option<&'static Locale>,
    pub lobby_dir: PathBuf,
    pub guest_idle: Option<Duration>,
    pub max_users: usize,
    pub motd: String,
    pub secure_cookie: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthBody {
    username: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayBody {
    mode: String,
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    fresh: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum LobbyClientMsg {
    Chat { text: String },
}

enum LobbyWsEvent {
    Frame(WsFrameEvent),
}

struct LobbyWsGuard {
    _conn: ConnGuard,
    _user: Arc<UserSlotGuard>,
}

/// Starts the DCSS-style multi-user lobby server until `SIGINT`/`SIGTERM`.
pub(crate) fn serve_lobby<'a>(
    WebBind(addr): WebBind,
    data: &'a Catalog,
    maps: &'a MapLibrary,
    data_dir: &Path,
    config: LobbyConfig,
) -> Result<()> {
    let listener =
        TcpListener::bind(addr).with_context(|| format!("cannot bind --lobby on {addr}"))?;
    let local = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        eprintln!(
            "warning: crt --lobby accepts plain HTTP on {local}. Restrict access to a trusted HTTPS proxy and use --lobby-secure-cookie."
        );
    }
    eprintln!(
        "crt --lobby listening on http://{local} (max_users={})",
        config.max_users.clamp(1, MAX_LOBBY_USERS)
    );
    let shutdown = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown))?;
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
    }
    serve_lobby_on(
        listener,
        data,
        maps,
        data_dir,
        config,
        shutdown,
        ServerTimeouts::default(),
        ROOM_IDLE_REAP,
        auth::DEFAULT_PBKDF2_ITERS,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn serve_lobby_on<'a>(
    listener: TcpListener,
    data: &'a Catalog,
    maps: &'a MapLibrary,
    data_dir: &Path,
    config: LobbyConfig,
    shutdown: Arc<AtomicBool>,
    timeouts: ServerTimeouts,
    room_idle_reap: Duration,
    pbkdf2_iters: u32,
) -> Result<()> {
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let initial_locale = config
        .locale
        .unwrap_or_else(|| Language::default().locale());
    let mut languages = config.languages;
    let (default_lang, notices) = languages.open(initial_locale);
    for notice in notices {
        eprintln!("{}", notice.text(default_lang));
    }
    let languages = Arc::new(Mutex::new(languages));

    // An anonymous server never loads accounts, saves or history from
    // the parent directory. Destroy its own subtree after all writers exit.
    let guest_root = if config.guest_idle.is_some() {
        std::fs::create_dir_all(&config.lobby_dir)?;
        Some(guest::TemporaryDir::create(&config.lobby_dir)?)
    } else {
        None
    };
    let root = guest_root.as_ref().map_or(&config.lobby_dir, |dir| &dir.0);
    let mut store = AuthStore::open_with_iters(root, config.secure_cookie, pbkdf2_iters)?;
    store.guest_idle = config.guest_idle;
    let auth = Arc::new(store);
    let lobby = Arc::new(LobbyState::new(root.clone(), config.max_users, config.motd));
    let active_conns = Arc::new(AtomicUsize::new(0));
    let roots = &config.roots;
    let allowed_hosts = &config.allowed_hosts;
    let started = Instant::now();

    let result = thread::scope(|scope| {
        let _scope_shutdown = ScopeShutdown(&shutdown);
        let mut last_flush = Instant::now();
        let mut last_expiry = Instant::now();
        while !shutdown.load(Ordering::Acquire) {
            if last_expiry.elapsed() >= Duration::from_secs(1) {
                auth.expire_guests();
                last_expiry = Instant::now();
            }
            if last_flush.elapsed() >= Duration::from_millis(100) {
                last_flush = Instant::now();
                lobby.flush_dirty_broadcast();
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let cur = active_conns.fetch_add(1, Ordering::AcqRel);
                    if cur >= MAX_HTTP_CONNS {
                        active_conns.fetch_sub(1, Ordering::AcqRel);
                        reject_busy(stream);
                        continue;
                    }
                    let guard = ConnGuard(Arc::clone(&active_conns));
                    let auth = Arc::clone(&auth);
                    let lobby = Arc::clone(&lobby);
                    let languages = Arc::clone(&languages);
                    let shutdown = Arc::clone(&shutdown);
                    let data_dir = data_dir.to_path_buf();
                    let ctx = RequestCtx {
                        local_addr,
                        roots,
                        allowed_hosts,
                        guest_https: config.guest_idle.is_some() && config.secure_cookie,
                        default_locale_id: initial_locale.id,
                        default_lang,
                        timeouts,
                        room_idle_reap,
                        started,
                    };
                    let _ = thread::Builder::new()
                        .stack_size(8 * 1024 * 1024)
                        .spawn_scoped(scope, move || {
                            let _ = catch_unwind(AssertUnwindSafe(move || {
                                handle_request(
                                    stream, ctx, data, maps, data_dir, languages, auth, lobby,
                                    shutdown, scope, guard,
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
        lobby.disconnect_all_subscribers();
        lobby.notify_all_rooms_shutdown();
        Ok(())
    });

    result
}

#[derive(Clone, Copy)]
struct RequestCtx<'a> {
    local_addr: SocketAddr,
    roots: &'a StaticRoots,
    allowed_hosts: &'a AllowedHosts,
    guest_https: bool,
    default_locale_id: &'static str,
    default_lang: Language,
    timeouts: ServerTimeouts,
    room_idle_reap: Duration,
    started: Instant,
}

fn check_same_origin(req: &http::Request, local_addr: SocketAddr, extra: &AllowedHosts) -> bool {
    let Some(host) = req.header("host").map(str::trim) else {
        return false;
    };
    let Some(origin) = req.header("origin").map(str::trim) else {
        return false;
    };
    let authority = if let Some(rest) = origin.strip_prefix("https://") {
        rest
    } else if let Some(rest) = origin.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    authority.eq_ignore_ascii_case(host)
        && http::is_allowed_host_with_extra(authority, local_addr, extra)
}

fn json_error(stream: &mut TcpStream, method: &str, status: u16, reason: &str, message: &str) {
    let body = serde_json::json!({ "ok": false, "error": message }).to_string();
    let _ = http::serve_json_status(stream, method, status, reason, &body, &[]);
}

fn is_valid_room_id(raw: &str) -> bool {
    validate_username(raw).is_ok() && raw == raw.to_ascii_lowercase()
}

#[allow(clippy::too_many_arguments)]
fn handle_request<'scope, 'env: 'scope>(
    mut stream: TcpStream,
    ctx: RequestCtx<'env>,
    data: &'env Catalog,
    maps: &'env MapLibrary,
    data_dir: PathBuf,
    languages: Arc<Mutex<Languages>>,
    auth: Arc<AuthStore>,
    lobby: Arc<LobbyState>,
    shutdown: Arc<AtomicBool>,
    scope: &'scope thread::Scope<'scope, 'env>,
    guard: ConnGuard,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(HTTP_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let deadline = Instant::now() + ctx.timeouts.http_read_timeout;
    let (req, body, leftover) = {
        let stream_ref: &TcpStream = &stream;
        let mut reader = BufReader::new(stream_ref);
        let parsed = match http::parse_request_with_body_limit(
            &mut reader,
            Some(deadline),
            MAX_POST_BODY,
            |rem| {
                let _ = stream_ref.set_read_timeout(Some(rem));
            },
        ) {
            Ok(Some(pair)) => pair,
            Ok(None) => return,
            Err((code, reason)) => {
                let _ = http::write_error(&mut stream, code, reason, "");
                return;
            }
        };
        (parsed.0, parsed.1, reader.buffer().to_vec())
    };
    let Some(host) = req.header("host") else {
        let _ = http::write_error(&mut stream, 400, "Bad Request", "");
        return;
    };
    if !http::is_allowed_host_with_extra(host, ctx.local_addr, ctx.allowed_hosts) {
        let _ = http::write_error(&mut stream, 403, "Forbidden", "");
        return;
    }

    // The proxy terminates TLS. Browser requests that create a session or
    // upgrade a socket must still originate on the public HTTPS site.
    if ctx.guest_https
        && (req.method == "POST" || req.path.starts_with("/ws/"))
        && !req
            .header("origin")
            .is_some_and(|origin| origin.starts_with("https://"))
    {
        let _ = http::write_error(&mut stream, 403, "Forbidden", "");
        return;
    }

    match req.path.as_str() {
        "/" | "/lobby" | "/lobby.html" => {
            let _ = http::serve_web_file(&mut stream, &req.method, "lobby.html", ctx.roots);
        }
        "/play" => {
            let _ = http::serve_web_file(&mut stream, &req.method, "index.html", ctx.roots);
        }
        "/api/lobby/status" => {
            if !matches!(req.method.as_str(), "GET" | "HEAD") {
                let _ = http::write_error(
                    &mut stream,
                    405,
                    "Method Not Allowed",
                    "Allow: GET, HEAD\r\n",
                );
                return;
            }
            let session = auth.authenticate(&req).map(|(_, s)| s);
            let (connected_users, active_rooms, total_spectators, rooms) = lobby.snapshot_counts();
            let (user_json, active_room, saves) = match session {
                Some(ref s) => (
                    Some(serde_json::json!({ "id": s.user, "name": s.display })),
                    lobby
                        .active_room_for(&s.user)
                        .map(|(id, m)| serde_json::json!({ "room_id": id, "mode": m })),
                    lobby.scan_user_saves(&s.user),
                ),
                None => (None, None, Vec::new()),
            };
            let payload = serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "guest_idle_seconds": auth.guest_idle.map(|idle| idle.as_secs()),
                "connected_users": connected_users,
                "max_users": lobby.max_users,
                "active_rooms": active_rooms,
                "total_spectators": total_spectators,
                "motd": lobby.motd,
                "lang": ctx.default_locale_id,
                "user": user_json,
                "active_room": active_room,
                "rooms": rooms,
                "saves": saves,
            })
            .to_string();
            let _ = http::serve_json(&mut stream, &req.method, &payload);
        }
        "/api/lobby/register" | "/api/lobby/login" if auth.guest_idle.is_some() => {
            json_error(
                &mut stream,
                &req.method,
                404,
                "Not Found",
                "Accounts are disabled.",
            );
        }
        "/api/lobby/register" => {
            if req.method != "POST" {
                let _ =
                    http::write_error(&mut stream, 405, "Method Not Allowed", "Allow: POST\r\n");
                return;
            }
            if !check_same_origin(&req, ctx.local_addr, ctx.allowed_hosts) {
                json_error(
                    &mut stream,
                    &req.method,
                    403,
                    "Forbidden",
                    "Origin check failed.",
                );
                return;
            }
            let Ok(form) = serde_json::from_slice::<AuthBody>(&body) else {
                json_error(
                    &mut stream,
                    &req.method,
                    400,
                    "Bad Request",
                    "Invalid JSON body.",
                );
                return;
            };
            match auth.register(&form.username, &form.password) {
                Ok((id, name, token)) => {
                    let cookie = auth.set_cookie_header(&token);
                    let payload = serde_json::json!({
                        "ok": true,
                        "user": { "id": id, "name": name },
                        "saves": lobby.scan_user_saves(&id),
                    })
                    .to_string();
                    let _ = http::serve_json_status(
                        &mut stream,
                        &req.method,
                        200,
                        "OK",
                        &payload,
                        &[("Set-Cookie", &cookie)],
                    );
                }
                Err(err) => {
                    json_error(
                        &mut stream,
                        &req.method,
                        400,
                        "Bad Request",
                        &err.to_string(),
                    );
                }
            }
        }
        "/api/lobby/login" => {
            if req.method != "POST" {
                let _ =
                    http::write_error(&mut stream, 405, "Method Not Allowed", "Allow: POST\r\n");
                return;
            }
            if !check_same_origin(&req, ctx.local_addr, ctx.allowed_hosts) {
                json_error(
                    &mut stream,
                    &req.method,
                    403,
                    "Forbidden",
                    "Origin check failed.",
                );
                return;
            }
            let Ok(form) = serde_json::from_slice::<AuthBody>(&body) else {
                json_error(
                    &mut stream,
                    &req.method,
                    400,
                    "Bad Request",
                    "Invalid JSON body.",
                );
                return;
            };
            match auth.login(&form.username, &form.password) {
                Ok((id, name, token)) => {
                    let cookie = auth.set_cookie_header(&token);
                    let payload = serde_json::json!({
                        "ok": true,
                        "user": { "id": id, "name": name },
                        "active_room": lobby.active_room_for(&id).map(|(rid, m)| {
                            serde_json::json!({ "room_id": rid, "mode": m })
                        }),
                        "saves": lobby.scan_user_saves(&id),
                    })
                    .to_string();
                    let _ = http::serve_json_status(
                        &mut stream,
                        &req.method,
                        200,
                        "OK",
                        &payload,
                        &[("Set-Cookie", &cookie)],
                    );
                }
                Err(err) => {
                    let msg = err.to_string();
                    let (status, reason) = if msg.starts_with("Too many") {
                        (429, "Too Many Requests")
                    } else {
                        (401, "Unauthorized")
                    };
                    json_error(&mut stream, &req.method, status, reason, &msg);
                }
            }
        }
        "/api/lobby/logout" => {
            if req.method != "POST" {
                let _ =
                    http::write_error(&mut stream, 405, "Method Not Allowed", "Allow: POST\r\n");
                return;
            }
            if !check_same_origin(&req, ctx.local_addr, ctx.allowed_hosts) {
                json_error(
                    &mut stream,
                    &req.method,
                    403,
                    "Forbidden",
                    "Origin check failed.",
                );
                return;
            }
            if let Some(revoked) = auth.logout(&req) {
                if let Some((room_tx, _)) = lobby.room_sender(&revoked.user) {
                    let _ = room_tx.try_send(RoomEvent::RevokeSession {
                        session_token: revoked.token,
                    });
                }
            }
            let cookie = auth.clear_cookie_header();
            let _ = http::serve_json_status(
                &mut stream,
                &req.method,
                200,
                "OK",
                "{\"ok\":true}",
                &[("Set-Cookie", &cookie)],
            );
        }
        "/api/lobby/play" => {
            if req.method != "POST" {
                let _ =
                    http::write_error(&mut stream, 405, "Method Not Allowed", "Allow: POST\r\n");
                return;
            }
            if !check_same_origin(&req, ctx.local_addr, ctx.allowed_hosts) {
                json_error(
                    &mut stream,
                    &req.method,
                    403,
                    "Forbidden",
                    "Origin check failed.",
                );
                return;
            }
            let signed_in = auth.authenticate(&req);
            if signed_in.is_none() && auth.guest_idle.is_none() {
                json_error(
                    &mut stream,
                    &req.method,
                    401,
                    "Unauthorized",
                    "Sign in required.",
                );
                return;
            }
            let Ok(form) = serde_json::from_slice::<PlayBody>(&body) else {
                json_error(
                    &mut stream,
                    &req.method,
                    400,
                    "Bad Request",
                    "Invalid JSON body.",
                );
                return;
            };
            let Some(mode) = GameMode::parse(&form.mode) else {
                json_error(
                    &mut stream,
                    &req.method,
                    400,
                    "Bad Request",
                    "Unknown game mode.",
                );
                return;
            };
            let mut ticket = None;
            let user = if let Some((_, session)) = signed_in {
                session
            } else {
                let Ok(new_guest) = auth.begin_guest(&lobby.lobby_dir.join("saves")) else {
                    json_error(
                        &mut stream,
                        &req.method,
                        503,
                        "Service Unavailable",
                        "Guest space is unavailable. Please try again later.",
                    );
                    return;
                };
                let session = new_guest.user.clone();
                ticket = Some(new_guest);
                session
            };
            if let Some((existing_id, existing_mode)) = lobby.active_room_for(&user.user) {
                if !form.fresh && existing_mode == mode {
                    let play_url = format!("/play?room={existing_id}&role=player");
                    let payload = serde_json::json!({
                        "ok": true,
                        "room_id": existing_id,
                        "mode": existing_mode,
                        "resumed": true,
                        "play_url": play_url,
                    })
                    .to_string();
                    let _ =
                        http::serve_json_status(&mut stream, &req.method, 200, "OK", &payload, &[]);
                    return;
                }
                let msg = if existing_mode != mode {
                    "You already have an active room in another mode. Quit it first to switch modes."
                } else {
                    "You already have an active room. Quit it before starting a fresh save."
                };
                json_error(&mut stream, &req.method, 409, "Conflict", msg);
                return;
            }

            let reservation = match lobby.reserve_room(&user.user) {
                Ok(reservation) => reservation,
                Err(msg) => {
                    json_error(&mut stream, &req.method, 503, "Service Unavailable", msg);
                    return;
                }
            };
            let save_dir = lobby.save_dir(&user.user, mode);
            let (session, manual_path, autosave_path, load_path) = match create_or_load_session(
                data,
                maps,
                mode,
                form.seed,
                form.fresh,
                &save_dir,
                ctx.default_lang,
            ) {
                Ok(built) => built,
                Err(err) => {
                    eprintln!("crt --lobby: failed to start room: {err:#}");
                    json_error(
                        &mut stream,
                        &req.method,
                        500,
                        "Internal Server Error",
                        "Failed to start room.",
                    );
                    return;
                }
            };
            let (room_tx, room_rx) = mpsc::sync_channel::<RoomEvent>(ROOM_EXTERNAL_CAP);
            let player_connected = Arc::new(AtomicBool::new(false));
            let room_id = user.user.clone();
            let handle = RoomHandle {
                room_id: room_id.clone(),
                mode,
                summary: RoomSummary {
                    room_id: room_id.clone(),
                    player: user.display.clone(),
                    mode,
                    phase: "exploring".to_owned(),
                    hp: 0,
                    max_hp: 0,
                    day: 1,
                    clock: "—".to_owned(),
                    turns: 0,
                    place: "—".to_owned(),
                    spectators: 0,
                    player_connected: false,
                    idle_secs: 0,
                    started_epoch: auth::unix_now(),
                },
                tx: room_tx,
                player_connected: Arc::clone(&player_connected),
                default_locale_id: ctx.default_locale_id,
            };
            if user
                .guest
                .as_ref()
                .is_some_and(|guest| !guest.is_live(false))
            {
                json_error(
                    &mut stream,
                    &req.method,
                    401,
                    "Unauthorized",
                    "Guest session ended.",
                );
                return;
            }
            let registration = match reservation.publish(handle) {
                Ok(registered) => registered,
                Err(msg) => {
                    json_error(&mut stream, &req.method, 503, "Service Unavailable", msg);
                    return;
                }
            };
            let tilesets = http::installed_tilesets(ctx.roots.gfx.as_deref());
            let (default_soundpack, soundpacks) = super::soundpacks::discover_soundpacks(ctx.roots);
            let room_params = RoomParams {
                room_id: room_id.clone(),
                player: user.display,
                guest: user.guest,
                tilesets,
                default_soundpack,
                soundpacks,
                mode,
                session,
                data,
                maps,
                data_dir,
                manual_path,
                autosave_path,
                load_path,
                save_dir,
                languages,
                default_lang: ctx.default_lang,
                timeouts: ctx.timeouts,
                room_idle_reap: ctx.room_idle_reap,
                player_connected,
                lobby: Arc::clone(&lobby),
                shutdown,
                rx: room_rx,
            };
            let spawn = thread::Builder::new()
                .stack_size(8 * 1024 * 1024)
                .spawn_scoped(scope, move || {
                let _registration = registration;
                let _ = catch_unwind(AssertUnwindSafe(move || run_room(room_params)));
            });
            if spawn.is_err() {
                json_error(
                    &mut stream,
                    &req.method,
                    503,
                    "Service Unavailable",
                    "Cannot start room.",
                );
                return;
            }
            let play_url = format!("/play?room={room_id}&role=player");
            let payload = serde_json::json!({
                "ok": true,
                "room_id": room_id,
                "mode": mode,
                "resumed": false,
                "play_url": play_url,
            })
            .to_string();
            let cookie = ticket.map(auth::GuestTicket::commit);
            let headers = cookie.as_deref().map(|value| [("Set-Cookie", value)]);
            let _ = http::serve_json_status(
                &mut stream,
                &req.method,
                200,
                "OK",
                &payload,
                headers.as_ref().map_or(&[], |h| h.as_slice()),
            );
        }
        "/ws/lobby" => {
            let key = match ws::validate_upgrade_with_hosts(&req, ctx.local_addr, ctx.allowed_hosts)
            {
                Ok(key) => key,
                Err((code, reason)) => {
                    let _ = http::write_error(&mut stream, code, reason, "");
                    return;
                }
            };
            let session = auth.authenticate(&req).map(|(_, s)| s);
            let Some(user_guard) = lobby.try_acquire_slot(None) else {
                reject_busy(stream);
                return;
            };
            run_lobby_socket(
                stream, key, leftover, session, lobby, shutdown, ctx, guard, user_guard,
            );
        }
        path if path.starts_with("/api/rooms/") && path.ends_with("/status") => {
            let inner = &path["/api/rooms/".len()..path.len() - "/status".len()];
            if !is_valid_room_id(inner) {
                json_error(
                    &mut stream,
                    &req.method,
                    404,
                    "Not Found",
                    "Room not found.",
                );
                return;
            }
            if !matches!(req.method.as_str(), "GET" | "HEAD") {
                let _ = http::write_error(
                    &mut stream,
                    405,
                    "Method Not Allowed",
                    "Allow: GET, HEAD\r\n",
                );
                return;
            }
            let Some(val) = lobby.room_status(inner) else {
                json_error(
                    &mut stream,
                    &req.method,
                    404,
                    "Not Found",
                    "Room not active.",
                );
                return;
            };
            let _ = http::serve_json(&mut stream, &req.method, &val.to_string());
        }
        path if path.starts_with("/ws/room/") => {
            let room_id = &path["/ws/room/".len()..];
            if !is_valid_room_id(room_id) {
                let _ = http::write_error(&mut stream, 404, "Not Found", "");
                return;
            }
            let key = match ws::validate_upgrade_with_hosts(&req, ctx.local_addr, ctx.allowed_hosts)
            {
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
            let Some((room_tx, _)) = lobby.room_sender(room_id) else {
                let _ = http::write_error(&mut stream, 404, "Not Found", "");
                return;
            };
            let (transfer_user, session_token) = if role == Role::Player {
                let Some((token, sess)) = auth.authenticate(&req) else {
                    reject_status(stream, 401, "Unauthorized");
                    return;
                };
                if sess.user != room_id {
                    reject_status(stream, 403, "Forbidden");
                    return;
                }
                (Some(sess.user), Some(token))
            } else {
                (None, None)
            };
            let Some(user_guard) = lobby.try_acquire_slot(transfer_user.as_deref()) else {
                reject_busy(stream);
                return;
            };
            match room_tx.try_send(RoomEvent::Upgrade {
                role,
                key,
                stream,
                leftover,
                conn_guard: guard,
                user_guard,
                session_token,
            }) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(RoomEvent::Upgrade { stream, .. })) => {
                    reject_busy(stream);
                }
                Err(mpsc::TrySendError::Disconnected(RoomEvent::Upgrade { stream, .. })) => {
                    reject_status(stream, 404, "Not Found");
                }
                Err(_) => unreachable!(),
            }
        }
        path if path.starts_with("/api/soundpack/") => {
            let raw_pack = &path["/api/soundpack/".len()..];
            let Some(pack_id) = http::percent_decode(raw_pack) else {
                let _ = http::write_error(&mut stream, 400, "Bad Request", "");
                return;
            };
            match super::soundpacks::manifest_json(ctx.roots, &pack_id) {
                Some(body) => {
                    let _ = http::serve_json(&mut stream, &req.method, &body);
                }
                None => {
                    let _ = http::write_error(&mut stream, 404, "Not Found", "");
                }
            }
        }
        _ => {
            let _ = stream.set_write_timeout(Some(STATIC_WRITE_TIMEOUT));
            let _ = http::serve_static_with_range(
                &mut stream,
                &req.method,
                &req.path,
                req.header("range"),
                ctx.roots,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_lobby_socket(
    stream: TcpStream,
    key: String,
    leftover: Vec<u8>,
    session: Option<auth::UserSession>,
    lobby: Arc<LobbyState>,
    shutdown: Arc<AtomicBool>,
    ctx: RequestCtx<'_>,
    conn_guard: ConnGuard,
    user_guard: UserSlotGuard,
) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let (out_tx, out_rx) = mpsc::sync_channel::<Outbound>(LOBBY_OUTBOUND_QUEUE_CAP);
    let user_arc = Arc::new(user_guard);
    let sub_user = session.as_ref().map(|s| s.user.clone());
    // Browsing the lobby must not keep a guest's files or chat rights alive.
    let chat_display = session.filter(|s| s.guest.is_none()).map(|s| s.display);
    let Some(sub_id) = lobby.add_subscriber(
        sub_user,
        out_tx.clone(),
        Arc::clone(&user_arc),
        ws::encode_handshake(&key),
    ) else {
        return;
    };

    let ws_guard = Arc::new(LobbyWsGuard {
        _conn: conn_guard,
        _user: user_arc,
    });
    let local_stop = Arc::new(AtomicBool::new(false));
    let last_seen_ms = Arc::new(AtomicU64::new(elapsed_ms(ctx.started)));
    let (ev_tx, ev_rx) = mpsc::sync_channel::<LobbyWsEvent>(LOBBY_WS_EVENT_CAP);

    thread::scope(|scope| {
        let writer_guard = Arc::clone(&ws_guard);
        let write_deadline = ctx.timeouts.ws_write_deadline;
        scope.spawn(move || {
            let _ = catch_unwind(AssertUnwindSafe(move || {
                write_ws_loop(writer_stream, out_rx, write_deadline, writer_guard);
            }));
        });
        let reader_stop = Arc::clone(&local_stop);
        let reader_guard = Arc::clone(&ws_guard);
        let message_budget = ctx.timeouts.ws_message_deadline;
        scope.spawn(move || {
            let _ = catch_unwind(AssertUnwindSafe(move || {
                read_ws_into(
                    ReadLoopCtx {
                        id: sub_id,
                        stream: reader_stream,
                        leftover,
                        started: ctx.started,
                        last_seen_ms,
                        message_budget,
                        shutdown: &reader_stop,
                        tx: &ev_tx,
                        _guard: reader_guard,
                    },
                    LobbyWsEvent::Frame,
                );
            }));
        });

        let mut last_ping = Instant::now();
        while !shutdown.load(Ordering::Acquire) && !local_stop.load(Ordering::Acquire) {
            match ev_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(LobbyWsEvent::Frame(WsFrameEvent::Text { payload, .. })) => {
                    let Ok(msg) = serde_json::from_str::<LobbyClientMsg>(&payload) else {
                        let err_msg = serde_json::json!({
                            "type": "error",
                            "error": "Unsupported lobby command."
                        })
                        .to_string();
                        if out_tx
                            .try_send(Outbound::Frame(Arc::from(ws::encode_text(&err_msg))))
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    };
                    match msg {
                        LobbyClientMsg::Chat { text } => {
                            let Some(ref display) = chat_display else {
                                let err_msg = serde_json::json!({
                                    "type": "error",
                                    "error": "Sign in to chat in the lobby."
                                })
                                .to_string();
                                let _ = out_tx.try_send(Outbound::Frame(Arc::from(
                                    ws::encode_text(&err_msg),
                                )));
                                continue;
                            };
                            if let Err(reason) = lobby.push_chat(display, &text) {
                                let err_msg = serde_json::json!({
                                    "type": "error",
                                    "error": reason
                                })
                                .to_string();
                                let _ = out_tx.try_send(Outbound::Frame(Arc::from(
                                    ws::encode_text(&err_msg),
                                )));
                            }
                        }
                    }
                }
                Ok(LobbyWsEvent::Frame(WsFrameEvent::Ping { payload, .. })) => {
                    if out_tx.try_send(Outbound::Pong(payload)).is_err() {
                        break;
                    }
                }
                Ok(LobbyWsEvent::Frame(WsFrameEvent::Disconnected { .. })) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if last_ping.elapsed() >= ctx.timeouts.ws_ping_interval {
                        last_ping = Instant::now();
                        if out_tx.try_send(Outbound::Ping).is_err() {
                            break;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        local_stop.store(true, Ordering::Release);
        lobby.remove_subscriber(sub_id);
        let _ = out_tx.try_send(Outbound::Close(1000, "closing"));
        drop(out_tx);
    });
}
