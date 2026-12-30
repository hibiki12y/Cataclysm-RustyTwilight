//! Local --web uses the same data and validation as the lobby. An accepted
//! draft starts one game on the owner thread. Previews do not create a world.
use std::{
    io,
    net::{SocketAddr, TcpStream},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::Duration,
};

use anyhow::Result;
use crt_core::{character::CharacterOptions, Catalog};

use super::{
    creation::{check_same_origin, json_error, start, Creator, Draft},
    http, parse_role, read_request, reject_busy, ConnGuard, RequestParts, Server, WebConfig,
    HTTP_READ_TIMEOUT, MAX_CONNS, MAX_POST_BODY,
};
use crate::{controls::Session, mission::Start, view::Language};

/// Opening the same server twice must not silently replace a survivor.
/// The only valid resume target is the checkpoint selected at boot.
#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum ExistingGame {
    Resume {},
    Replace { draft: Box<Draft> },
}

struct Launch {
    stream: TcpStream,
    /// None resumes the existing checkpoint.
    character: Option<(u64, CharacterOptions)>,
    _guard: ConnGuard,
}

struct Menu<'a> {
    local: SocketAddr,
    config: &'a WebConfig,
    creator: Creator<'a>,
    can_resume: bool,
    launch: SyncSender<Launch>,
    starting: AtomicBool,
}

impl Menu<'_> {
    fn handle(&self, mut stream: TcpStream, guard: ConnGuard) {
        let config = self.config;
        let hosts = &config.allowed_hosts;
        let Some(RequestParts { req, body, .. }) = read_request(
            &mut stream,
            self.local,
            hosts,
            HTTP_READ_TIMEOUT,
            MAX_POST_BODY,
        ) else {
            return;
        };
        match req.path.as_str() {
            "/" | "/index.html" => {
                if let Err((code, reason)) = parse_role(&req.query) {
                    let _ = http::write_error(&mut stream, code, reason, "");
                    return;
                }
                let _ =
                    http::serve_web_file(&mut stream, &req.method, "create.html", &config.roots);
            }
            "/api/status" => {
                let lang = config
                    .locale
                    .unwrap_or_else(|| Language::default().locale());
                let info = serde_json::json!({
                    "creating": true, "can_resume": self.can_resume,
                    "player_connected": false, "lang": lang.id,
                    "version": env!("CARGO_PKG_VERSION"),
                });
                let _ = http::serve_json(&mut stream, &req.method, &info.to_string());
            }
            "/api/creation" | "/api/creation/preview" => {
                self.creator
                    .serve(&req, &body, &mut stream, self.local, hosts);
            }
            "/api/creation/start" => {
                if req.method != "POST" {
                    let _ = http::write_error(
                        &mut stream,
                        405,
                        "Method Not Allowed",
                        "Allow: POST\r\n",
                    );
                    return;
                }
                if !req.query.is_empty() || !check_same_origin(&req, self.local, hosts) {
                    return json_error(&mut stream, &req.method, 403, "Forbidden", "origin");
                }
                let draft = if self.can_resume {
                    match serde_json::from_slice::<ExistingGame>(&body) {
                        Ok(ExistingGame::Resume {}) => None,
                        Ok(ExistingGame::Replace { draft }) => Some(*draft),
                        Err(_) => {
                            return json_error(
                                &mut stream,
                                &req.method,
                                409,
                                "Conflict",
                                "save_exists",
                            )
                        }
                    }
                } else if let Ok(draft) = serde_json::from_slice::<Draft>(&body) {
                    Some(draft)
                } else {
                    return json_error(
                        &mut stream,
                        &req.method,
                        400,
                        "Bad Request",
                        "invalid_character",
                    );
                };
                let Ok(character) = draft.map(|draft| self.creator.validate(draft)).transpose()
                else {
                    return json_error(
                        &mut stream,
                        &req.method,
                        400,
                        "Bad Request",
                        "invalid_character",
                    );
                };
                if self.starting.swap(true, Ordering::AcqRel) {
                    return json_error(&mut stream, &req.method, 409, "Conflict", "conflict");
                }
                let _ = self.launch.try_send(Launch {
                    stream,
                    character,
                    _guard: guard,
                });
            }
            _ => {
                let _ = http::serve_static(
                    &mut stream,
                    &req.method,
                    (&req.path, &req.query),
                    &config.roots,
                );
            }
        }
    }
}

impl Server {
    /// Keep the same listener for the game. The callback runs all native
    /// scenario, mod and map setup and then prepares the first checkpoint.
    /// Both must succeed before the browser can leave the editor.
    pub(crate) fn create<'a, T>(
        &mut self,
        data: &'a Catalog,
        seed: Option<u64>,
        mut build: impl FnMut(Start<'_>) -> Result<Session<'a>>,
        mut prepare: impl FnMut(Session<'a>) -> Result<T>,
        mut resume: Option<impl FnMut() -> Result<T>>,
    ) -> Result<Option<T>> {
        let mut creator = Creator::new(data, &mut self.config.languages)?;
        creator.fixed_seed = seed;
        let (tx, rx) = mpsc::sync_channel::<Launch>(1);
        let active = Arc::new(AtomicUsize::new(0));
        let menu = Menu {
            local: self.listener.local_addr()?,
            config: &self.config,
            creator,
            can_resume: resume.is_some(),
            launch: tx,
            starting: AtomicBool::new(false),
        };
        self.listener.set_nonblocking(true)?;
        thread::scope(|scope| {
            while !self.shutdown.load(Ordering::Acquire) {
                if let Ok(mut launch) = rx.try_recv() {
                    let result = match &launch.character {
                        Some((seed, character)) => build(start(data, *seed, character))
                            .map_err(|err| ("start_failed", err))
                            .and_then(|game| prepare(game).map_err(|err| ("save_failed", err))),
                        None => resume.as_mut().expect("offered save")()
                            .map_err(|err| ("load_failed", err)),
                    };
                    match result {
                        Ok(session) => {
                            let _ = http::serve_json_status(
                                &mut launch.stream,
                                "POST",
                                200,
                                "OK",
                                r#"{"ok":true}"#,
                                &[],
                            );
                            return Ok(Some(session));
                        }
                        Err((reason, err)) => {
                            eprintln!("crt --web could not prepare start: {err:#}");
                            menu.starting.store(false, Ordering::Release);
                            json_error(
                                &mut launch.stream,
                                "POST",
                                422,
                                "Unprocessable Content",
                                reason,
                            );
                        }
                    }
                }
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        if active.load(Ordering::Acquire) >= MAX_CONNS {
                            reject_busy(stream);
                            continue;
                        }
                        active.fetch_add(1, Ordering::AcqRel);
                        let guard = ConnGuard(Arc::clone(&active));
                        let menu = &menu;
                        scope.spawn(move || {
                            let _ = catch_unwind(AssertUnwindSafe(|| menu.handle(stream, guard)));
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err.into()),
                }
            }
            Ok(None)
        })
    }
}
