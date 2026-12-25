//! Pure-Rust HTTP/WebSocket front end (`crt --web`).
//!
//! Interacts with the game exclusively through `client::apply`,
//! `client::status::status`, `Snapshot::new`, and `View::inspect`.

mod delta;
mod http;
#[cfg(test)]
mod tests;
mod ws;

use std::{
    collections::BTreeMap,
    io::{self, BufReader, Read},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::Duration,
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
    controls::Session,
    translate::{Languages, Locale, LOCALES},
    view::{snapshot::Snapshot, Language, View},
};

use delta::{SceneEncoder, WireSnapshot};

pub(crate) const DEFAULT_ADDR: &str = "127.0.0.1:8080";
pub(crate) use http::{StaticRoots, DEFAULT_TILESET, TILESETS};

pub(super) const MAX_CONNS: usize = 64;
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(5);
const WS_READ_TIMEOUT: Duration = Duration::from_millis(200);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const LOOP_TICK: Duration = Duration::from_millis(50);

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
enum Role {
    Player,
    Watch,
}

/// Client-to-server WebSocket JSON envelope.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ClientMsg {
    Command { command: client::Command },
    Inspect { x: u16, y: u16 },
    Language { language: String },
}

/// Non-refused `client::Reply` outcome sent alongside a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReplyCode {
    Done,
    Unsaved,
    Ignored,
    Confirm,
    Menu,
    Quit,
}

/// Server-to-client WebSocket JSON envelope.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMsg<'a> {
    Welcome {
        role: Role,
        default_tileset: &'static str,
        tilesets: &'static [&'static str; 9],
        locales: &'static [Locale; 13],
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

/// Server configuration passed into [`serve`] or [`serve_on`].
pub(crate) struct WebConfig {
    pub roots: StaticRoots,
    pub languages: Languages,
    pub locale: Option<&'static Locale>,
    pub save_on_exit: bool,
}

enum Event {
    Upgrade {
        role: Role,
        key: String,
        stream: TcpStream,
        guard: ConnGuard,
    },
    Text {
        id: u64,
        payload: String,
    },
    Ping {
        id: u64,
        payload: Vec<u8>,
    },
    Disconnected {
        id: u64,
        close_code: u16,
    },
}

struct Viewer {
    role: Role,
    language: Language,
    writer: TcpStream,
    encoder: SceneEncoder,
}

struct ConnGuard(Arc<AtomicUsize>);

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn parse_role(query: &str) -> Result<Role, (u16, &'static str)> {
    if query.is_empty() {
        return Ok(Role::Player);
    }
    let mut role = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').ok_or((400, "Bad Request"))?;
        if key == "role" {
            if role.is_some() {
                return Err((400, "Bad Request"));
            }
            role = Some(match value {
                "player" => Role::Player,
                "watch" => Role::Watch,
                _ => return Err((400, "Bad Request")),
            });
        }
    }
    Ok(role.unwrap_or(Role::Player))
}

fn send_json(writer: &mut TcpStream, msg: &ServerMsg<'_>) -> bool {
    match serde_json::to_string(msg) {
        Ok(text) => ws::write_text(writer, &text).is_ok(),
        Err(_) => false,
    }
}

fn close_viewer(viewer: &mut Viewer, code: u16) {
    let _ = ws::write_close(&mut viewer.writer, code);
    let _ = viewer.writer.shutdown(Shutdown::Both);
}

/// Sends `503 Service Unavailable`, finishes the write half, and drains a
/// bounded slice of unread request bytes so the peer reads the response
/// instead of hitting a TCP RST on close.
fn reject_busy(mut stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let _ = http::write_error(&mut stream, 503, "Service Unavailable", "");
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut drain = [0u8; 1024];
    for _ in 0..4 {
        if !matches!(stream.read(&mut drain), Ok(n) if n > 0) {
            break;
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    roots: &StaticRoots,
    tx: &Sender<Event>,
    guard: ConnGuard,
) {
    let _ = stream.set_read_timeout(Some(HTTP_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let req = {
        let mut reader = BufReader::new(&stream);
        match http::parse_request(&mut reader) {
            Ok(Some(req)) => req,
            Ok(None) => return,
            Err((code, reason)) => {
                let _ = http::write_error(&mut stream, code, reason, "");
                return;
            }
        }
    };
    if req.path == "/ws" {
        let key = match ws::validate_upgrade(&req) {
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
        let _ = tx.send(Event::Upgrade {
            role,
            key,
            stream,
            guard,
        });
        return;
    }
    let _ = http::serve_static(&mut stream, &req.method, &req.path, roots);
}

fn read_ws_loop(
    id: u64,
    mut stream: TcpStream,
    shutdown: &AtomicBool,
    tx: &Sender<Event>,
    _guard: ConnGuard,
) {
    let _ = stream.set_read_timeout(Some(WS_READ_TIMEOUT));
    let mut pending_text = None;
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        match ws::read_frame_with(&mut stream, &mut pending_text, || {
            shutdown.load(Ordering::Acquire)
        }) {
            Ok(ws::Frame::Text(payload)) => {
                if tx.send(Event::Text { id, payload }).is_err() {
                    break;
                }
            }
            Ok(ws::Frame::Ping(payload)) => {
                if tx.send(Event::Ping { id, payload }).is_err() {
                    break;
                }
            }
            Ok(ws::Frame::Pong(_)) => {}
            Ok(ws::Frame::Close) | Err(ws::ReadError::Eof) => break,
            Err(ws::ReadError::TooLarge) => {
                let _ = tx.send(Event::Disconnected {
                    id,
                    close_code: 1009,
                });
                return;
            }
            Err(ws::ReadError::InvalidUtf8) => {
                let _ = tx.send(Event::Disconnected {
                    id,
                    close_code: 1007,
                });
                return;
            }
            Err(ws::ReadError::Protocol) => {
                let _ = tx.send(Event::Disconnected {
                    id,
                    close_code: 1002,
                });
                return;
            }
            Err(ws::ReadError::Io) => break,
        }
    }
    let _ = tx.send(Event::Disconnected {
        id,
        close_code: 1000,
    });
}

fn flush_saves(game: &Session<'_>, storage: &mut Storage<'_, '_>, save_on_exit: bool) {
    let _ = storage.autosave.flush();
    if game.mission.phase == crate::mission::Phase::Dead {
        return;
    }
    if save_on_exit {
        if let Err(err) = storage.manual.save(game) {
            eprintln!("crt --web save failed: {err:#}");
        }
    }
    if let Err(err) = storage.autosave.save(game) {
        eprintln!("crt --web autosave failed: {err:#}");
    }
}

/// Binds a TCP listener for the web server (supports `:0` ephemeral port).
pub(crate) fn bind(addr: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(addr)
}

/// Runs the HTTP/WebSocket server loop on `addr_str`, printing the listening
/// URL to `stderr` only.
pub(crate) fn serve<'a>(
    addr_str: &str,
    game: &mut Session<'a>,
    config: WebConfig,
    storage: &mut Storage<'a, '_>,
) -> Result<()> {
    let addr: SocketAddr = addr_str
        .parse()
        .with_context(|| format!("invalid --web address {addr_str:?} (expected HOST:PORT)"))?;
    let listener = bind(addr).with_context(|| format!("cannot bind --web on {addr}"))?;
    let local = listener.local_addr()?;
    eprintln!("crt --web listening on http://{local}");
    let shutdown = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown))?;
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
    }
    serve_on(listener, game, config, storage, shutdown)
}

/// Runs the server on an already-bound listener until `Quit` or `shutdown`.
pub(crate) fn serve_on<'a>(
    listener: TcpListener,
    game: &mut Session<'a>,
    mut config: WebConfig,
    storage: &mut Storage<'a, '_>,
    shutdown: Arc<AtomicBool>,
) -> Result<()> {
    listener.set_nonblocking(true)?;
    let initial_locale = config
        .locale
        .unwrap_or_else(|| Language::default().locale());
    let (default_lang, notices) = config.languages.open(initial_locale);
    for notice in notices {
        eprintln!("{}", notice.text(default_lang));
    }
    game.set_export_language(default_lang);

    let mut slots = Slots::new(storage.manual.path);
    let mut walk: Option<Walk> = None;
    let mut last_reply: Option<Reply> = None;
    let mut viewers: BTreeMap<u64, Viewer> = BTreeMap::new();
    let mut player_id: Option<u64> = None;
    let mut next_id: u64 = 1;
    let active_conns = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel::<Event>();
    let roots = &config.roots;

    let result = thread::scope(|scope| {
        let accept_shutdown = Arc::clone(&shutdown);
        let accept_tx = tx.clone();
        let accept_conns = Arc::clone(&active_conns);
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
                        scope.spawn(move || {
                            handle_connection(stream, roots, &conn_tx, guard);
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

        let snapshot_for = |game: &Session<'a>,
                            slots: &Slots,
                            walk: Option<&Walk>,
                            last: Option<&Reply>,
                            language: Language| {
            let st = status(slots, walk, last);
            Snapshot::new(game, st, language)
        };

        let remove_viewer = |id: u64,
                             close_code: u16,
                             viewers: &mut BTreeMap<u64, Viewer>,
                             player_id: &mut Option<u64>,
                             walk: &mut Option<Walk>,
                             game: &Session<'a>,
                             storage: &mut Storage<'a, '_>| {
            if let Some(mut viewer) = viewers.remove(&id) {
                close_viewer(&mut viewer, close_code);
            }
            if *player_id == Some(id) {
                *player_id = None;
                *walk = None;
                flush_saves(game, storage, config.save_on_exit);
            }
        };

        let broadcast = |viewers: &mut BTreeMap<u64, Viewer>,
                         reply: ReplyCode,
                         game: &Session<'a>,
                         slots: &Slots,
                         walk: Option<&Walk>,
                         last: Option<&Reply>|
         -> Vec<u64> {
            let mut cached: Vec<(Language, Snapshot)> = Vec::new();
            let mut dead = Vec::new();
            for (&id, viewer) in viewers.iter_mut() {
                let lang = viewer.language;
                let pos = match cached.iter().position(|(l, _)| *l == lang) {
                    Some(pos) => pos,
                    None => {
                        cached.push((lang, snapshot_for(game, slots, walk, last, lang)));
                        cached.len() - 1
                    }
                };
                let wire = viewer.encoder.encode(&cached[pos].1);
                let msg = ServerMsg::Snapshot {
                    reply,
                    snapshot: wire,
                };
                if !send_json(&mut viewer.writer, &msg) {
                    dead.push(id);
                }
            }
            dead
        };

        while !shutdown.load(Ordering::Acquire) {
            let event = match rx.recv_timeout(LOOP_TICK) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match event {
                Event::Upgrade {
                    role,
                    key,
                    mut stream,
                    guard,
                } => {
                    if role == Role::Player && player_id.is_some() {
                        let _ = http::write_error(&mut stream, 409, "Conflict", "");
                        continue;
                    }
                    if ws::write_handshake(&mut stream, &key).is_err() {
                        continue;
                    }
                    let Ok(reader_stream) = stream.try_clone() else {
                        continue;
                    };
                    let id = next_id;
                    next_id += 1;
                    let mut encoder = SceneEncoder::new();
                    let snap = snapshot_for(
                        game,
                        &slots,
                        walk.as_ref(),
                        last_reply.as_ref(),
                        default_lang,
                    );
                    let welcome = ServerMsg::Welcome {
                        role,
                        default_tileset: DEFAULT_TILESET,
                        tilesets: &TILESETS,
                        locales: &LOCALES,
                        snapshot: encoder.encode(&snap),
                    };
                    if !send_json(&mut stream, &welcome) {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    }
                    if role == Role::Player {
                        player_id = Some(id);
                    }
                    viewers.insert(
                        id,
                        Viewer {
                            role,
                            language: default_lang,
                            writer: stream,
                            encoder,
                        },
                    );
                    let reader_shutdown = Arc::clone(&shutdown);
                    let reader_tx = tx.clone();
                    scope.spawn(move || {
                        read_ws_loop(id, reader_stream, &reader_shutdown, &reader_tx, guard);
                    });
                }
                Event::Ping { id, payload } => {
                    if let Some(viewer) = viewers.get_mut(&id) {
                        if ws::write_pong(&mut viewer.writer, &payload).is_err() {
                            remove_viewer(
                                id,
                                1000,
                                &mut viewers,
                                &mut player_id,
                                &mut walk,
                                game,
                                storage,
                            );
                        }
                    }
                }
                Event::Disconnected { id, close_code } => {
                    remove_viewer(
                        id,
                        close_code,
                        &mut viewers,
                        &mut player_id,
                        &mut walk,
                        game,
                        storage,
                    );
                }
                Event::Text { id, payload } => {
                    let Some(viewer_role) = viewers.get(&id).map(|v| v.role) else {
                        continue;
                    };
                    let Ok(msg) = serde_json::from_str::<ClientMsg>(&payload) else {
                        if let Some(viewer) = viewers.get_mut(&id) {
                            let snap = snapshot_for(
                                game,
                                &slots,
                                walk.as_ref(),
                                last_reply.as_ref(),
                                viewer.language,
                            );
                            let err_msg = ServerMsg::Refused {
                                code: Refused::NotNow,
                                snapshot: viewer.encoder.encode(&snap),
                            };
                            if !send_json(&mut viewer.writer, &err_msg) {
                                remove_viewer(
                                    id,
                                    1000,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    game,
                                    storage,
                                );
                            }
                        }
                        continue;
                    };
                    match msg {
                        ClientMsg::Inspect { x, y } => {
                            let Some(viewer) = viewers.get_mut(&id) else {
                                continue;
                            };
                            let text = View {
                                language: viewer.language,
                                color: false,
                            }
                            .inspect(&game.mission, Point { x, y });
                            let reply = ServerMsg::Inspect { x, y, text: &text };
                            if !send_json(&mut viewer.writer, &reply) {
                                remove_viewer(
                                    id,
                                    1000,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    game,
                                    storage,
                                );
                            }
                        }
                        ClientMsg::Language { language } => {
                            let Some(target) = Locale::named(&language) else {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_for(
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                        viewer.language,
                                    );
                                    let refused = ServerMsg::Refused {
                                        code: Refused::NotNow,
                                        snapshot: viewer.encoder.encode(&snap),
                                    };
                                    if !send_json(&mut viewer.writer, &refused) {
                                        remove_viewer(
                                            id,
                                            1000,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            game,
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
                            viewer.language = opened;
                            if viewer.role == Role::Player {
                                game.set_export_language(opened);
                            }
                            let snap = snapshot_for(
                                game,
                                &slots,
                                walk.as_ref(),
                                last_reply.as_ref(),
                                viewer.language,
                            );
                            let reply = ServerMsg::Snapshot {
                                reply: ReplyCode::Done,
                                snapshot: viewer.encoder.encode(&snap),
                            };
                            if !send_json(&mut viewer.writer, &reply) {
                                remove_viewer(
                                    id,
                                    1000,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut walk,
                                    game,
                                    storage,
                                );
                            }
                        }
                        ClientMsg::Command { command } => {
                            if viewer_role != Role::Player {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_for(
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                        viewer.language,
                                    );
                                    let refused = ServerMsg::Refused {
                                        code: Refused::NotNow,
                                        snapshot: viewer.encoder.encode(&snap),
                                    };
                                    if !send_json(&mut viewer.writer, &refused) {
                                        remove_viewer(
                                            id,
                                            1000,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            game,
                                            storage,
                                        );
                                    }
                                }
                                continue;
                            }
                            let reply = client::apply(
                                command,
                                game,
                                Desk {
                                    slots: &mut slots,
                                    walk: &mut walk,
                                    storage,
                                },
                            );
                            match reply {
                                Reply::Refused(refusal) => {
                                    let code = refusal.kind;
                                    last_reply = Some(Reply::Refused(refusal));
                                    let mut cached: Vec<(Language, Snapshot)> = Vec::new();
                                    let mut dead = Vec::new();
                                    for (&vid, viewer) in &mut viewers {
                                        let lang = viewer.language;
                                        let pos = match cached.iter().position(|(l, _)| *l == lang)
                                        {
                                            Some(pos) => pos,
                                            None => {
                                                cached.push((
                                                    lang,
                                                    snapshot_for(
                                                        game,
                                                        &slots,
                                                        walk.as_ref(),
                                                        last_reply.as_ref(),
                                                        lang,
                                                    ),
                                                ));
                                                cached.len() - 1
                                            }
                                        };
                                        let wire = viewer.encoder.encode(&cached[pos].1);
                                        let ok = if vid == id {
                                            send_json(
                                                &mut viewer.writer,
                                                &ServerMsg::Refused {
                                                    code,
                                                    snapshot: wire,
                                                },
                                            )
                                        } else {
                                            send_json(
                                                &mut viewer.writer,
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
                                            1000,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            game,
                                            storage,
                                        );
                                    }
                                }
                                Reply::Ignored => {
                                    if let Some(viewer) = viewers.get_mut(&id) {
                                        let snap = snapshot_for(
                                            game,
                                            &slots,
                                            walk.as_ref(),
                                            last_reply.as_ref(),
                                            viewer.language,
                                        );
                                        if !send_json(
                                            &mut viewer.writer,
                                            &ServerMsg::Snapshot {
                                                reply: ReplyCode::Ignored,
                                                snapshot: viewer.encoder.encode(&snap),
                                            },
                                        ) {
                                            remove_viewer(
                                                id,
                                                1000,
                                                &mut viewers,
                                                &mut player_id,
                                                &mut walk,
                                                game,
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
                                    last_reply = Some(other);
                                    let dead = broadcast(
                                        &mut viewers,
                                        code,
                                        game,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                    );
                                    for vid in dead {
                                        remove_viewer(
                                            vid,
                                            1000,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut walk,
                                            game,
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
            close_viewer(&mut viewer, 1000);
        }
        Ok(())
    });

    flush_saves(game, storage, config.save_on_exit);
    result
}
