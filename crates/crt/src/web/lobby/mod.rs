//! DCSS WebTiles ("돌죽")-style multi-user lobby server (`crt --lobby`).
//!
//! Serves up to 32 concurrent WebSocket users (players across isolated game
//! rooms, live spectators, and lobby viewers) from a single pure-Rust process
//! sharing one immutable `Catalog` and `MapLibrary` for each list of mods.

mod auth;
mod guest;
mod packs;
mod room;
mod state;
#[cfg(test)]
mod tests;
mod worlds;

use std::{
    io,
    net::{SocketAddr, TcpListener, TcpStream},
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use crt_core::{
    mods::{ModIndex, ModPlan},
    setup::WorldSetup,
    Catalog, MapLibrary,
};
use serde::Deserialize;

use auth::{validate_username, AuthStore};
use packs::{Limits, Pack, Packs, Shop};
pub(crate) use packs::{DEFAULT_PACKS, MAX_PACKS};
use room::{run_room, RoomEvent, RoomParams};
use state::{
    tutorial_player, tutorial_room, valid_save_id, LobbyState, RoomHandle, RoomSummary,
    UserSlotGuard, MAX_HTTP_CONNS, ROOM_IDLE_REAP, TUTORIAL_SAVE,
};
pub(crate) use state::{DEFAULT_MAX_USERS, MAX_LOBBY_USERS};

use worlds::{Problem, WorldLabel};

use super::{
    creation::{check_same_origin, json_error, Draft},
    elapsed_ms, http, read_request, read_ws_into, reject_busy, reject_status, write_ws_loop, ws,
    AllowedHosts, ConnGuard, Outbound, ReadLoopCtx, RequestParts, Role, ScopeShutdown,
    ServerTimeouts, StaticRoots, WebBind, WsFrameEvent, MAX_POST_BODY, STATIC_WRITE_TIMEOUT,
};
use crate::{
    mission::tutorial,
    translate::{Languages, Locale},
    view::Language,
};

/// Inbound capacity of each room's upgrade/revocation channel.
const ROOM_EXTERNAL_CAP: usize = 64;
/// A play request owns the room and restores its world on the same thread.
/// Unoptimized checkpoint decoding exceeds a worker's default 2 MiB stack.
const ROOM_STACK_BYTES: usize = 8 * 1024 * 1024;
/// The public guest server uses bounded temporary storage. Keep the previous
/// four saves per guest, now keyed by survivor instead of fixed game modes.
const GUEST_SAVE_LIMIT: usize = 4;
/// Inbound capacity for a single `/ws/lobby` subscriber's chat frames.
const LOBBY_WS_EVENT_CAP: usize = 32;
/// Outbound queue capacity for a `/ws/lobby` subscriber so 32-user join/update
/// bursts do not overflow the smaller game-frame queue.
const LOBBY_OUTBOUND_QUEUE_CAP: usize = 64;

/// Configuration passed into [`serve_lobby`].
pub(crate) struct LobbyConfig {
    /// The mods of the operator, which a player gets who chooses none. Only
    /// the operator authorizes scripts.
    pub compatibility: Option<crate::compat::Compatibility>,
    pub plan: Option<ModPlan>,
    /// The mods that players can choose from. Without them all play the same.
    pub mods: Option<ModIndex>,
    /// How many lists of players stay loaded at once.
    pub mod_sets: usize,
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
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum PlayBody {
    New {
        draft: Box<Draft>,
        /// The mods, the options and the name of the new world. What is not
        /// here is as the operator has it.
        #[serde(default)]
        world: Box<WorldSetup>,
        expected_user: Option<String>,
    },
    Resume {
        save_id: String,
        expected_user: Option<String>,
    },
    /// Go on with the tutorial, or start it. Uses the same account or guest
    /// session as a campaign. `done` holds chapters finished in this browser.
    Tutorial {
        #[serde(default)]
        done: std::collections::BTreeSet<String>,
        expected_user: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteGuest {
    expected_user: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum LobbyClientMsg {
    Chat {
        text: String,
        expected_user: Option<String>,
    },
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
    languages.enable_survivor_names();
    let (default_lang, notices) = languages.open(initial_locale);
    for notice in notices {
        eprintln!("{}", notice.text(default_lang));
    }
    let approved = config
        .compatibility
        .as_ref()
        .map_or(&[][..], |c| c.approved_scripts());
    let shop = Shop::new(data_dir, approved);
    let own = Pack::shared(
        config.plan.as_ref(),
        (data, maps),
        config.compatibility.clone(),
        languages,
    )?;
    let sets = config.mods.as_ref().map_or(0, |_| config.mod_sets);
    let choosable = config.mods.as_ref().filter(|_| sets > 0);
    let offers = worlds::offers(choosable, &own);
    let packs = Packs::new(own, Limits::new(sets), Box::new(|plan| shop.load(plan)));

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
        thread::Builder::new()
            .stack_size(ROOM_STACK_BYTES)
            .spawn_scoped(scope, || packs.run(&shutdown))
            .context("could not start the loader")?;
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
                    let shutdown = Arc::clone(&shutdown);
                    let data_dir = data_dir.to_path_buf();
                    let ctx = RequestCtx {
                        packs: &packs,
                        mods: config.mods.as_ref(),
                        offers: &offers,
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
                    thread::Builder::new()
                        .stack_size(ROOM_STACK_BYTES)
                        .spawn_scoped(scope, move || {
                            let _ = catch_unwind(AssertUnwindSafe(move || {
                                handle_request(stream, ctx, data_dir, auth, lobby, shutdown, guard);
                            }));
                        })
                        .context("could not start lobby worker")?;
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
struct RequestCtx<'a, 'd> {
    /// The registry of the game data, which itself borrows the own set.
    packs: &'a Packs<'d>,
    mods: Option<&'a ModIndex>,
    /// What the page of a new world shows of them.
    offers: &'a str,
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

fn is_valid_room_id(raw: &str) -> bool {
    let base = tutorial_player(raw).unwrap_or(raw);
    validate_username(base).is_ok() && base == base.to_ascii_lowercase()
}

fn player_url(room: &str, save_id: &str) -> String {
    format!("/play?room={room}&role=player&save_id={save_id}")
}

struct RoomPlayer<'a> {
    save_id: &'a str,
    token: String,
}

/// Only the signed-in player can select an individual save. The public
/// status and watch endpoints continue to follow the room by name.
fn room_player<'a>(
    req: &'a http::Request,
    room: &str,
    auth: &AuthStore,
) -> Result<Option<RoomPlayer<'a>>, (u16, &'static str)> {
    let learner = tutorial_player(room);
    if learner.is_some() && !req.query.starts_with("role=player") {
        return Err((403, "Forbidden"));
    }
    if req.query == "role=watch" || (req.query.is_empty() && req.path.starts_with("/api/")) {
        return Ok(None);
    }
    let save_id = req
        .query
        .strip_prefix("role=player&save_id=")
        .filter(|id| valid_save_id(id))
        .ok_or((400, "Bad Request"))?;
    let (token, user) = auth.authenticate(req).ok_or((401, "Unauthorized"))?;
    if user.user != learner.unwrap_or(room) {
        return Err((403, "Forbidden"));
    }
    Ok(Some(RoomPlayer { save_id, token }))
}

#[allow(clippy::too_many_arguments)]
fn handle_request(
    mut stream: TcpStream,
    ctx: RequestCtx<'_, '_>,
    data_dir: PathBuf,
    auth: Arc<AuthStore>,
    lobby: Arc<LobbyState>,
    shutdown: Arc<AtomicBool>,
    guard: ConnGuard,
) {
    let Some(RequestParts {
        req,
        body,
        leftover,
    }) = read_request(
        &mut stream,
        ctx.local_addr,
        ctx.allowed_hosts,
        ctx.timeouts.http_read_timeout,
        MAX_POST_BODY,
    )
    else {
        return;
    };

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
        "/api/creation" | "/api/creation/preview" => {
            let account = auth
                .authenticate(&req)
                .map(|(_, user)| user.user)
                .or_else(|| auth.guest_idle.is_some().then(|| "__guest__".to_owned()));
            let Some((query, pack, rules)) = ctx.creation(&req.query, account.as_deref()) else {
                return json_error(&mut stream, &req.method, 409, "Conflict", "mods_unloaded");
            };
            let world = pack.world(&rules.setup());
            let world = world.expect("the rules are options of every world");
            let Ok(creator) = world.creator() else {
                let error = "mods_broken";
                return json_error(
                    &mut stream,
                    &req.method,
                    422,
                    "Unprocessable Content",
                    error,
                );
            };
            creator.serve(
                &req,
                query,
                &body,
                &mut stream,
                ctx.local_addr,
                ctx.allowed_hosts,
            );
        }
        "/api/lobby/world-name" => ctx.serve_name(&req, &mut stream),
        "/api/lobby/mods" => {
            ctx.serve_mods(&req, &body, &mut stream, &auth);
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
                    lobby.active_room_for(&s.user),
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
                        "active_room": lobby.active_room_for(&id),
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
            // A second tab may have replaced the session while the user was
            // confirming deletion. Never delete the new guest's saves.
            if auth.guest_idle.is_some() {
                if let Some((_, session)) = auth.authenticate(&req) {
                    if !serde_json::from_slice::<DeleteGuest>(&body)
                        .is_ok_and(|form| form.expected_user == session.user)
                    {
                        return json_error(
                            &mut stream,
                            &req.method,
                            409,
                            "Conflict",
                            "account_changed",
                        );
                    }
                }
            }
            if let Some(revoked) = auth.logout(&req) {
                for room in [tutorial_room(&revoked.user), revoked.user] {
                    if let Some(room_tx) = lobby.room_sender(&room, None) {
                        let _ = room_tx.try_send(RoomEvent::RevokeSession {
                            session_token: revoked.token.clone(),
                        });
                    }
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
            let learning = matches!(form, PlayBody::Tutorial { .. });
            // A second browser tab can have changed the login since this
            // draft or save list was opened. Never start under that account.
            let expected = match &form {
                PlayBody::New { expected_user, .. }
                | PlayBody::Resume { expected_user, .. }
                | PlayBody::Tutorial { expected_user, .. } => expected_user,
            };
            if signed_in.is_none() && matches!(form, PlayBody::Resume { .. }) {
                return json_error(
                    &mut stream,
                    &req.method,
                    401,
                    "Unauthorized",
                    "guest_expired",
                );
            }
            let current = signed_in.as_ref().map(|(_, user)| &user.user);
            if (auth.guest_idle.is_some() || expected.is_some()) && expected.as_ref() != current {
                return json_error(&mut stream, &req.method, 409, "Conflict", "account_changed");
            }
            // Only a first launch on a guest server can allocate a new identity.
            // Drop the ticket on any error before the first checkpoint.
            let mut ticket = None;
            let user = if let Some((_, session)) = signed_in {
                session
            } else {
                let Ok(new_guest) = auth.begin_guest(&lobby.lobby_dir.join("saves")) else {
                    return json_error(
                        &mut stream,
                        &req.method,
                        503,
                        "Service Unavailable",
                        "room_full",
                    );
                };
                let session = new_guest.user.clone();
                ticket = Some(new_guest);
                session
            };
            let room_id = if learning {
                tutorial_room(&user.user)
            } else {
                user.user.clone()
            };
            if let Some(active) = lobby.active_room_for(&room_id) {
                if learning
                    || matches!(&form, PlayBody::Resume { save_id, .. } if save_id == &active.save_id)
                {
                    let payload = serde_json::json!({
                        "ok": true, "room_id": active.room_id, "save_id": active.save_id, "resumed": true,
                        "play_url": player_url(&active.room_id, &active.save_id),
                    });
                    let _ = http::serve_json_status(
                        &mut stream,
                        &req.method,
                        200,
                        "OK",
                        &payload.to_string(),
                        &[],
                    );
                    return;
                }
                json_error(&mut stream, &req.method, 409, "Conflict", "room_active");
                return;
            }
            let lease = match lobby.reserve_room(&room_id) {
                Ok(lease) => lease,
                Err("room_active") => {
                    return json_error(&mut stream, &req.method, 409, "Conflict", "room_active");
                }
                Err(msg) => {
                    return json_error(&mut stream, &req.method, 503, "Service Unavailable", msg);
                }
            };
            let user_dir = lobby.user_saves(&user.user);
            // The mods come first, because the room borrows its game data
            // from their set. A save brings its own.
            let tutorial_dir = lobby.tutorial_save_dir(&user.user);
            let mut restored = None;
            let found = match &form {
                PlayBody::New { world, .. } => ctx.pack(&user.user, &world.mods),
                PlayBody::Resume { save_id, .. } => {
                    if !valid_save_id(save_id) {
                        return json_error(
                            &mut stream,
                            &req.method,
                            400,
                            "Bad Request",
                            "invalid_save",
                        );
                    }
                    let dir = user_dir.join(save_id);
                    let real = dir.symlink_metadata().is_ok_and(|m| m.is_dir());
                    let (true, Ok(survivor), Some((path, _))) =
                        (real, room::read_survivor(&dir), room::latest_save(&dir))
                    else {
                        return json_error(
                            &mut stream,
                            &req.method,
                            404,
                            "Not Found",
                            "save_missing",
                        );
                    };
                    let saved = match crate::checkpoint::load(&path) {
                        Ok(saved) => saved,
                        Err(err) => {
                            eprintln!("crt --lobby could not read a save: {err:#}");
                            return json_error(
                                &mut stream,
                                &req.method,
                                500,
                                "Internal Server Error",
                                "load_failed",
                            );
                        }
                    };
                    let ids = saved.compatibility.as_ref().and_then(|c| c.mod_ids());
                    let found = ctx.saved_pack(&user.user, ids);
                    restored = Some((saved, survivor, path));
                    found
                }
                PlayBody::Tutorial { .. } => Ok(Arc::clone(ctx.packs.own())),
            };
            let pack = match found {
                Ok(pack) => pack,
                Err(problem) => return problem.send(&mut stream, &req.method),
            };
            let world = match (&form, &restored) {
                (PlayBody::New { world, .. }, _) => {
                    // The mods are checked, and the set has them.
                    let options = WorldSetup {
                        mods: vec![],
                        ..WorldSetup::clone(world)
                    };
                    pack.world(&options)
                }
                (_, Some((saved, ..))) => pack.world(&saved.world),
                (PlayBody::Tutorial { .. }, _) => pack.world(&WorldSetup::default()),
                (_, None) => unreachable!("the save was read above"),
            };
            let world = match world {
                Ok(world) => world,
                Err(text) => {
                    return Problem::World(text).send(&mut stream, &req.method);
                }
            };
            let (data, maps) = (world.data(), pack.maps());
            let approved = pack.approved();
            let languages = Arc::clone(&pack.languages);
            #[cfg(feature = "lua")]
            let _room_scripts = maps.isolated_scripts();
            // Restoring multiple regions must see the same room's approved
            // script bindings and notices as ordinary travel.
            #[cfg(feature = "lua")]
            let _batch =
                (!approved.is_empty()).then(|| crt_core::parallel::scoped_batch_threads(1));
            let (session, survivor, save_id, load_path) = match (form, restored) {
                (PlayBody::New { draft, .. }, _) => {
                    if user.guest.is_some()
                        && lobby.scan_user_saves(&user.user).len() >= GUEST_SAVE_LIMIT
                    {
                        return json_error(
                            &mut stream,
                            &req.method,
                            409,
                            "Conflict",
                            "guest_save_limit",
                        );
                    }
                    let Ok(creator) = world.creator() else {
                        let error = "mods_broken";
                        return json_error(
                            &mut stream,
                            &req.method,
                            422,
                            "Unprocessable Content",
                            error,
                        );
                    };
                    let Ok((seed, options)) = creator.validate(*draft) else {
                        return json_error(
                            &mut stream,
                            &req.method,
                            400,
                            "Bad Request",
                            "invalid_character",
                        );
                    };
                    let session = match creator.session(
                        maps,
                        seed,
                        &options,
                        ctx.default_lang,
                        pack.compatibility.as_ref(),
                    ) {
                        Ok(game) => game,
                        Err(err) => {
                            eprintln!("crt --lobby could not prepare start: {err:#}");
                            return json_error(
                                &mut stream,
                                &req.method,
                                422,
                                "Unprocessable Content",
                                "start_failed",
                            );
                        }
                    };
                    let survivor = creator.survivor(&options);
                    let Ok(save_id) = room::new_save(&user_dir, &survivor) else {
                        return json_error(
                            &mut stream,
                            &req.method,
                            500,
                            "Internal Server Error",
                            "save_failed",
                        );
                    };
                    (session, survivor, save_id, None)
                }
                (PlayBody::Resume { save_id, .. }, Some((saved, survivor, path))) => {
                    match room::load_session(data, maps, saved, ctx.default_lang, approved) {
                        Ok(session) => (session, survivor, save_id, Some(path)),
                        Err(err) => {
                            eprintln!("crt --lobby could not restore save: {err:#}");
                            return json_error(
                                &mut stream,
                                &req.method,
                                500,
                                "Internal Server Error",
                                "load_failed",
                            );
                        }
                    }
                }
                (PlayBody::Resume { .. }, None) => unreachable!("the save was read above"),
                (PlayBody::Tutorial { done, .. }, _) => {
                    let Ok(creator) = world.creator() else {
                        return json_error(
                            &mut stream,
                            &req.method,
                            422,
                            "Unprocessable Content",
                            "mods_broken",
                        );
                    };
                    let survivor = creator.survivor(tutorial::survivor());
                    let game =
                        room::load_tutorial(data, maps, &tutorial_dir, done, ctx.default_lang);
                    let (game, load) = match game {
                        Ok(game) => game,
                        Err(err) => {
                            eprintln!("crt --lobby could not start the tutorial: {err:#}");
                            return json_error(
                                &mut stream,
                                &req.method,
                                500,
                                "Internal Server Error",
                                "start_failed",
                            );
                        }
                    };
                    (game, survivor, TUTORIAL_SAVE.to_owned(), load)
                }
            };
            let resumed = load_path.is_some();
            let save_dir = if learning {
                tutorial_dir
            } else {
                let dir = user_dir.join(&save_id);
                WorldLabel::new(pack.mod_ids(), data.world_setup()).keep(&dir);
                dir
            };
            let manual_path = save_dir.join("character.json");
            let autosave_path = save_dir.join("autosave.json");
            let (room_tx, room_rx) = mpsc::sync_channel::<RoomEvent>(ROOM_EXTERNAL_CAP);
            let player_connected = Arc::new(AtomicBool::new(false));
            let handle = RoomHandle {
                room_id: room_id.clone(),
                save_id: save_id.clone(),
                summary: RoomSummary::new(
                    &room_id,
                    &user.display,
                    &survivor,
                    &session,
                    auth::unix_now(),
                    room::summary_languages(&languages),
                ),
                tx: room_tx,
                player_connected: Arc::clone(&player_connected),
                default_locale_id: ctx.default_locale_id,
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
                survivor,
                session,
                data,
                maps,
                data_dir,
                manual_path,
                autosave_path,
                load_path,
                save_dir: save_dir.clone(),
                languages,
                default_lang: ctx.default_lang,
                timeouts: ctx.timeouts,
                room_idle_reap: ctx.room_idle_reap,
                player_connected,
                lobby: Arc::clone(&lobby),
                shutdown,
                rx: room_rx,
            };
            // The request thread owns this room from setup to shutdown.
            // Keep its map scripts local and release the HTTP slot as soon
            // as the first checkpoint is durable and the room is visible.
            let mut response = Some((stream, guard));
            let _ = catch_unwind(AssertUnwindSafe(|| {
                run_room(room_params, || {
                    lease.publish(handle);
                    let (mut socket, _guard) = response.take().expect("one start response");
                    let payload = serde_json::json!({
                        "ok": true, "room_id": room_id, "save_id": save_id, "resumed": resumed,
                        "play_url": player_url(&room_id, &save_id),
                    });
                    let cookie = ticket.map(auth::GuestTicket::commit);
                    let headers = cookie.as_deref().map(|value| [("Set-Cookie", value)]);
                    let _ = http::serve_json_status(
                        &mut socket,
                        &req.method,
                        200,
                        "OK",
                        &payload.to_string(),
                        headers.as_ref().map_or(&[], |h| h.as_slice()),
                    );
                });
            }));
            drop(lease);
            if let Some((mut stream, _guard)) = response {
                if !resumed && room::latest_save(&save_dir).is_none() {
                    room::discard_new_save(&save_dir);
                }
                json_error(
                    &mut stream,
                    &req.method,
                    500,
                    "Internal Server Error",
                    "save_failed",
                );
            }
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
            let Some(user_guard) = lobby.try_acquire_slot(None) else {
                reject_busy(stream);
                return;
            };
            run_lobby_socket(
                stream,
                key,
                leftover,
                || auth.authenticate(&req).map(|(_, s)| s),
                lobby,
                shutdown,
                ctx,
                guard,
                user_guard,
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
            let player = match room_player(&req, inner, &auth) {
                Ok(player) => player,
                Err((code, reason)) => {
                    return json_error(&mut stream, &req.method, code, reason, reason);
                }
            };
            let Some(val) = lobby.room_status(inner, player.map(|p| p.save_id)) else {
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
            let player = match room_player(&req, room_id, &auth) {
                Ok(player) => player,
                Err((code, reason)) => return reject_status(stream, code, reason),
            };
            let Some(room_tx) = lobby.room_sender(room_id, player.as_ref().map(|p| p.save_id))
            else {
                let _ = http::write_error(&mut stream, 404, "Not Found", "");
                return;
            };
            let owner = tutorial_player(room_id).unwrap_or(room_id);
            let (role, transfer_user, session_token) = match player {
                Some(p) => (Role::Player, Some(owner), Some(p.token)),
                None => (Role::Watch, None, None),
            };
            let Some(user_guard) = lobby.try_acquire_slot(transfer_user) else {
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
            let roots = ctx.roots.with_mods_of(&req.query);
            let _ = stream.set_write_timeout(Some(STATIC_WRITE_TIMEOUT));
            let _ = http::serve_static_with_range(
                &mut stream,
                &req.method,
                (&req.path, &req.query),
                req.header("range"),
                &roots,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_lobby_socket(
    stream: TcpStream,
    key: String,
    leftover: Vec<u8>,
    authenticate: impl Fn() -> Option<auth::UserSession>,
    lobby: Arc<LobbyState>,
    shutdown: Arc<AtomicBool>,
    ctx: RequestCtx<'_, '_>,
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
    // Store only the public ID. A browsing socket must not keep the
    // temporary guest directory alive or grant permission to write chat.
    let sub_user = authenticate().map(|s| s.user);
    let signed_in = sub_user.is_some();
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
                        LobbyClientMsg::Chat {
                            text,
                            expected_user,
                        } => {
                            // The upgrade cookie can expire or be revoked by another tab.
                            // A new login must use a new socket to speak as that user.
                            let Some(session) = authenticate().filter(|s| {
                                s.guest.is_none()
                                    && expected_user.as_ref().map_or(true, |id| id == &s.user)
                            }) else {
                                let err_msg = serde_json::json!({
                                    "type": "error",
                                    "error": "Sign in to chat in the lobby."
                                })
                                .to_string();
                                let _ = out_tx.try_send(Outbound::Frame(Arc::from(
                                    ws::encode_text(&err_msg),
                                )));
                                if signed_in {
                                    break;
                                }
                                continue;
                            };
                            if let Err(reason) = lobby.push_chat(&session.display, &text) {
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
