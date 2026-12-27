//! Isolated single-game room loop hosted inside `crt --lobby`.
//!
//! Each room borrows the process-wide `&Catalog` and `&MapLibrary`, owns its
//! own `Session`, `Slots`, `Autosave` (so `RefCell` never crosses threads), and
//! save directory under `<lobby-dir>/saves/<canonical_user>/<mode>/`.

use std::{
    collections::BTreeMap,
    fs,
    net::TcpStream,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result};
use crt_core::{Catalog, MapLibrary, Point, Survivor, MOVES_PER_TURN, PLAYER_MAX_HP};

use super::{
    auth::{set_mode, unix_now},
    guest::Guest,
    state::{GameMode, LobbyState, MorgueEntry, RoomSummary, UserSlotGuard},
};
use crate::{
    checkpoint,
    client::{
        self,
        slots::{Slots, Storage},
        walk::Walk,
        Desk, Refused, Reply,
    },
    controls::Session,
    mission::{Phase, Start},
    translate::{Languages, Locale, LOCALES},
    view::{Language, View},
    web::{
        check_web_saves, close_viewer, delta::SceneEncoder, elapsed_ms, encode_json_frame,
        flush_saves, read_ws_into, reject_status, send_json, write_ws_loop, ws, ClientMsg,
        ConnGuard, LocaleInfo, Outbound, ReadLoopCtx, ReplyCode, Role, ScopeShutdown, ServerMsg,
        ServerTimeouts, SnapshotCache, Viewer, WsFrameEvent, DEFAULT_TILESET, EVENT_CHANNEL_CAP,
        LOOP_TICK, MAX_WATCHER_REFUSED, OUTBOUND_QUEUE_CAP,
    },
};

/// Minimum interval between spectator broadcasts during rapid command bursts
/// (~8 FPS ceiling; normal turn-paced play stays 1:1 immediate).
const WATCHER_MIN_INTERVAL: Duration = Duration::from_millis(125);

/// Inbound event delivered to a room's dedicated game thread.
pub(super) enum RoomEvent {
    Upgrade {
        role: Role,
        key: String,
        stream: TcpStream,
        leftover: Vec<u8>,
        conn_guard: ConnGuard,
        user_guard: UserSlotGuard,
        session_token: Option<String>,
    },
    RevokeSession {
        session_token: String,
    },
    Shutdown,
    Frame(WsFrameEvent),
}

/// Combined RAII guard released once both reader and writer threads terminate.
struct RoomWsGuard {
    _conn: ConnGuard,
    _user: UserSlotGuard,
}

const SAVE_FILES: &[&str] = &[
    "campaign.json",
    "campaign.json.bak",
    "campaign.json.slot2",
    "campaign.json.slot2.bak",
    "campaign.json.slot3",
    "campaign.json.slot3.bak",
    "campaign.json.slot4",
    "campaign.json.slot4.bak",
    "autosave.json",
    "autosave.json.bak",
];

/// Enforces `0700` on `<lobby-dir>/saves/<user>` and `<mode>` and `0600` on
/// all save files regardless of host `umask`.
fn tighten_save_modes(save_dir: &Path) {
    if let Some(user_dir) = save_dir.parent() {
        set_mode(user_dir, 0o700);
    }
    set_mode(save_dir, 0o700);
    for name in SAVE_FILES {
        let p = save_dir.join(name);
        if p.exists() {
            set_mode(&p, 0o600);
        }
    }
}

/// Removes existing manual/slot/auto save files when a player requests a fresh run.
pub(super) fn clear_save_dir(save_dir: &Path) -> Result<()> {
    if !save_dir.exists() {
        return Ok(());
    }
    for name in SAVE_FILES {
        let p = save_dir.join(name);
        if p.exists() {
            fs::remove_file(&p)?;
        }
    }
    Ok(())
}

fn non_empty_mtime(path: &Path) -> Option<SystemTime> {
    let meta = fs::metadata(path).ok()?;
    if meta.is_file() && meta.len() > 0 {
        meta.modified().ok()
    } else {
        None
    }
}

fn resolve_seed(seed: Option<u64>) -> Result<u64> {
    if let Some(s) = seed {
        return Ok(s);
    }
    let mut bytes = [0u8; 8];
    super::auth::fill_random(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// Opens an existing save (preferring the newer of `campaign.json` and
/// `autosave.json`, matching `docker/entrypoint.sh`) or starts a fresh session.
pub(super) fn create_or_load_session<'a>(
    data: &'a Catalog,
    maps: &'a MapLibrary,
    mode: GameMode,
    seed: Option<u64>,
    fresh: bool,
    save_dir: &Path,
    default_lang: Language,
) -> Result<(Session<'a>, PathBuf, PathBuf, Option<PathBuf>)> {
    fs::create_dir_all(save_dir)?;
    tighten_save_modes(save_dir);
    if fresh {
        clear_save_dir(save_dir)?;
    }
    let manual_path = save_dir.join("campaign.json");
    let autosave_path = save_dir.join("autosave.json");
    let load_path = match (
        non_empty_mtime(&manual_path),
        non_empty_mtime(&autosave_path),
    ) {
        (Some(m), Some(a)) => {
            if a > m {
                Some(autosave_path.clone())
            } else {
                Some(manual_path.clone())
            }
        }
        (Some(_), None) => Some(manual_path.clone()),
        (None, Some(_)) => Some(autosave_path.clone()),
        (None, None) => None,
    };

    let session = match load_path.as_deref() {
        Some(path) => {
            let saved = checkpoint::load(path)
                .with_context(|| format!("loading lobby save {}", path.display()))?;
            let mut s = checkpoint::restore_authorized(saved, data, Some(maps), &[])
                .with_context(|| format!("restoring lobby save {}", path.display()))?;
            s.set_export_language(default_lang);
            s
        }
        None => {
            let mut game = match mode {
                GameMode::Tutorial => Start::tutorial(data).prepare(data, Some(maps))?,
                GameMode::Survival => Start {
                    seed: Some(resolve_seed(seed)?),
                    survivor: Some(Survivor::new(data)),
                    ..Start::default()
                }
                .prepare(data, Some(maps))?,
                GameMode::Campaign => Start {
                    campaign: true,
                    seed: Some(resolve_seed(seed)?),
                    survivor: Some(Survivor::new(data)),
                    ..Start::default()
                }
                .prepare(data, Some(maps))?,
                GameMode::CampaignHordes => Start {
                    campaign: true,
                    wandering_hordes: true,
                    random_npcs: true,
                    seed: Some(resolve_seed(seed)?),
                    survivor: Some(Survivor::new(data)),
                    ..Start::default()
                }
                .prepare(data, Some(maps))?,
            };
            game.activate_start()?;
            if mode != GameMode::Tutorial && game.world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
                game.world.set_pickup_limit_capacity(true)?;
            }
            let mut s = Session::new(game);
            s.set_export_language(default_lang);
            s.teach();
            s
        }
    };

    Ok((session, manual_path, autosave_path, load_path))
}

fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Exploring => "exploring",
        Phase::FindBattery => "find_battery",
        Phase::ReachRelay => "reach_relay",
        Phase::Transmitted => "victory",
        Phase::TimedOut => "timed_out",
        Phase::Dead => "dead",
    }
}

#[allow(clippy::too_many_arguments)]
fn build_summary(
    room_id: &str,
    player: &str,
    mode: GameMode,
    game: &Session<'_>,
    spectators: usize,
    player_connected: bool,
    started_epoch: u64,
    idle_secs: u64,
) -> RoomSummary {
    let mission = &game.mission;
    let world = &mission.world;
    let exact = world.shows_exact_time();
    let now = mission.clock();
    let (day, clock) = if let Some(c) = now.filter(|_| exact) {
        (c.day, format!("{:02}:{:02}", c.hour, c.minute))
    } else if let Some(c) = now {
        (
            c.day,
            crt_core::World::approx_time_label(c, false).to_owned(),
        )
    } else if (mission.in_sector() || mission.survival) && !mission.phase.finished() {
        let sec = u32::try_from(mission.remaining() / u64::from(MOVES_PER_TURN)).unwrap_or(0);
        (1, format!("{:02}:{:02}", sec / 60, sec % 60))
    } else {
        (1, "—".to_owned())
    };
    let place = format!("{} Z{}", world.active_zone(), world.elevation());
    RoomSummary {
        room_id: room_id.to_owned(),
        player: player.to_owned(),
        mode,
        phase: phase_label(mission.phase).to_owned(),
        hp: u32::from(world.hp()),
        max_hp: u32::from(PLAYER_MAX_HP),
        day,
        clock,
        turns: game.action_number(),
        place,
        spectators,
        player_connected,
        idle_secs,
        started_epoch,
    }
}

pub(super) struct RoomParams<'a> {
    pub room_id: String,
    pub guest: Option<Arc<Guest>>,
    pub tilesets: Vec<&'static str>,
    pub default_soundpack: String,
    pub soundpacks: Vec<super::super::soundpacks::SoundpackSummary>,
    pub player: String,
    pub mode: GameMode,
    pub session: Session<'a>,
    pub data: &'a Catalog,
    pub maps: &'a MapLibrary,
    pub data_dir: PathBuf,
    pub manual_path: PathBuf,
    pub autosave_path: PathBuf,
    pub load_path: Option<PathBuf>,
    pub save_dir: PathBuf,
    pub languages: Arc<Mutex<Languages>>,
    pub default_lang: Language,
    pub timeouts: ServerTimeouts,
    pub room_idle_reap: std::time::Duration,
    pub player_connected: Arc<AtomicBool>,
    pub lobby: Arc<LobbyState>,
    pub shutdown: Arc<AtomicBool>,
    pub rx: mpsc::Receiver<RoomEvent>,
}

struct RoomMeta {
    room_id: String,
    guest: Option<Arc<Guest>>,
    tilesets: Vec<&'static str>,
    default_soundpack: String,
    soundpacks: Vec<super::super::soundpacks::SoundpackSummary>,
    player: String,
    mode: GameMode,
    languages: Arc<Mutex<Languages>>,
    default_lang: Language,
    timeouts: ServerTimeouts,
    room_idle_reap: std::time::Duration,
    player_connected: Arc<AtomicBool>,
    lobby: Arc<LobbyState>,
    shutdown: Arc<AtomicBool>,
    rx: mpsc::Receiver<RoomEvent>,
}

/// Runs a single player's isolated game room until quit, idle reap, or shutdown.
pub(super) fn run_room(params: RoomParams<'_>) {
    let manual_path = params.manual_path;
    let autosave_path = params.autosave_path;
    let data_dir = params.data_dir;
    let load_path = params.load_path;
    let save_dir = params.save_dir;
    let meta = RoomMeta {
        room_id: params.room_id,
        guest: params.guest,
        tilesets: params.tilesets,
        default_soundpack: params.default_soundpack,
        soundpacks: params.soundpacks,
        player: params.player,
        mode: params.mode,
        languages: params.languages,
        default_lang: params.default_lang,
        timeouts: params.timeouts,
        room_idle_reap: params.room_idle_reap,
        player_connected: params.player_connected,
        lobby: params.lobby,
        shutdown: params.shutdown,
        rx: params.rx,
    };
    run_room_with_paths(
        params.session,
        params.data,
        params.maps,
        &manual_path,
        &autosave_path,
        &data_dir,
        load_path.as_deref(),
        &save_dir,
        meta,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_room_with_paths<'a>(
    mut session: Session<'a>,
    data: &'a Catalog,
    maps: &'a MapLibrary,
    manual_path: &'a Path,
    autosave_path: &'a Path,
    data_dir: &'a Path,
    load_path: Option<&'a Path>,
    save_dir: &'a Path,
    p: RoomMeta,
) {
    let _turn_threads = crt_core::parallel::scoped_turn_threads(1);
    let room_id = p.room_id.clone();
    let player_name = p.player.clone();
    let mode = p.mode;
    let started_epoch = unix_now();
    let started = Instant::now();
    let mut last_activity = started;
    let mut recorded_morgue = false;

    let slot = checkpoint::Slot {
        path: manual_path,
        data_dir,
        data,
    };
    let mut autosave =
        match checkpoint::Autosave::new(&slot, Some(autosave_path), load_path, &session) {
            Ok(a) => a,
            Err(err) => {
                eprintln!("crt --lobby room {room_id} autosave init failed: {err:#}");
                return;
            }
        };
    let mut storage = Storage {
        manual: &slot,
        autosave: &mut autosave,
        maps: Some(maps),
        load: load_path,
    };
    if let Err(err) = check_web_saves(&storage) {
        eprintln!("crt --lobby room {room_id} save check failed: {err:#}");
        return;
    }
    session.set_export_dir(Some(save_dir));

    let locale_infos: Vec<LocaleInfo> = {
        let langs = p.languages.lock().unwrap_or_else(|e| e.into_inner());
        LOCALES
            .iter()
            .map(|l| LocaleInfo {
                id: l.id,
                name: l.name,
                available: matches!(l.id, "en_US" | "ko_KR") || langs.has_catalog(l),
            })
            .collect()
    };

    let mut slots = Slots::new(manual_path);
    let mut walk: Option<Walk> = None;
    let mut last_reply: Option<Reply> = None;
    let mut player_id: Option<u64> = None;
    let mut player_session_token: Option<String> = None;
    let mut next_id: u64 = 1;
    let mut needs_flush = true;
    let mut last_manual_save: Option<Instant> = None;
    let mut snapshot_cache = SnapshotCache::new(
        #[cfg(test)]
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    );
    let room_shutdown = Arc::new(AtomicBool::new(false));
    let mut quit_requested = false;

    let initial_summary = build_summary(
        &room_id,
        &player_name,
        mode,
        &session,
        0,
        false,
        started_epoch,
        0,
    );
    p.lobby.update_room(initial_summary, true);

    let (tx_self, rx_self) = mpsc::sync_channel::<RoomEvent>(EVENT_CHANNEL_CAP);
    let external_rx = p.rx;

    thread::scope(|scope| {
        let _scope_shutdown = ScopeShutdown(&room_shutdown);
        let mut viewers: BTreeMap<u64, Viewer> = BTreeMap::new();

        // Forward external upgrades/revocations into the room's unified channel.
        let forward_tx = tx_self.clone();
        let forward_stop = Arc::clone(&room_shutdown);
        scope.spawn(move || {
            while !forward_stop.load(Ordering::Acquire) {
                match external_rx.recv_timeout(LOOP_TICK) {
                    Ok(RoomEvent::Shutdown) => {
                        forward_stop.store(true, Ordering::Release);
                        let _ = forward_tx.try_send(RoomEvent::Shutdown);
                        return;
                    }
                    Ok(ev) => {
                        if forward_tx.send(ev).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        let publish_summary = |viewers: &BTreeMap<u64, Viewer>,
                               player_id: Option<u64>,
                               game: &Session<'_>,
                               last_activity: Instant,
                               urgent: bool| {
            let spectators = viewers.values().filter(|v| v.role == Role::Watch).count();
            let idle_secs = if player_id.is_some() {
                0
            } else {
                last_activity.elapsed().as_secs()
            };
            let summary = build_summary(
                &room_id,
                &player_name,
                mode,
                game,
                spectators,
                player_id.is_some(),
                started_epoch,
                idle_secs,
            );
            p.lobby.update_room(summary, urgent);
        };

        let remove_viewer = |id: u64,
                             close_code: u16,
                             graceful: bool,
                             viewers: &mut BTreeMap<u64, Viewer>,
                             player_id: &mut Option<u64>,
                             player_session_token: &mut Option<String>,
                             walk: &mut Option<Walk>,
                             needs_flush: &mut bool,
                             snapshot_cache: &mut SnapshotCache,
                             game: &Session<'_>,
                             slots: &Slots,
                             storage: &mut Storage<'_, '_>,
                             last_activity: Instant| {
            if let Some(mut viewer) = viewers.remove(&id) {
                close_viewer(&mut viewer, close_code, graceful);
            }
            if *player_id == Some(id) {
                *player_id = None;
                *player_session_token = None;
                p.player_connected.store(false, Ordering::Release);
                *walk = None;
                if *needs_flush {
                    match flush_saves(game, slots, storage, true) {
                        Ok(()) => {
                            tighten_save_modes(save_dir);
                            *needs_flush = false;
                        }
                        Err(err) => {
                            eprintln!("crt --lobby room {room_id} save failed: {err:#}");
                        }
                    }
                }
                snapshot_cache.clear();
            }
            publish_summary(viewers, *player_id, game, last_activity, true);
        };

        let broadcast = |viewers: &mut BTreeMap<u64, Viewer>,
                         snapshot_cache: &mut SnapshotCache,
                         reply: ReplyCode,
                         game: &Session<'_>,
                         slots: &Slots,
                         walk: Option<&Walk>,
                         last: Option<&Reply>,
                         send_watchers: bool|
         -> Vec<u64> {
            let mut dead = Vec::new();
            for (&id, viewer) in viewers.iter_mut() {
                if viewer.role == Role::Watch && !send_watchers {
                    continue;
                }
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

        let broadcast_watchers = |viewers: &mut BTreeMap<u64, Viewer>,
                                  snapshot_cache: &mut SnapshotCache,
                                  reply: ReplyCode,
                                  game: &Session<'_>,
                                  slots: &Slots,
                                  walk: Option<&Walk>,
                                  last: Option<&Reply>|
         -> Vec<u64> {
            let mut dead = Vec::new();
            for (&id, viewer) in viewers.iter_mut() {
                if viewer.role != Role::Watch {
                    continue;
                }
                viewer.refused_commands = 0;
                let snap = snapshot_cache.get_or_build(game, slots, walk, last, viewer.language);
                let wire = viewer.encoder.encode_for_role(snap, true);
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

        let sweep_interval = (p.timeouts.ws_ping_interval / 2).clamp(
            std::time::Duration::from_millis(10),
            std::time::Duration::from_millis(500),
        );
        let base_recv_wait = LOOP_TICK.min(sweep_interval);
        let mut last_sweep = started;
        let mut last_idle_push = started;
        let mut last_watch_broadcast: Option<Instant> = None;
        let mut watchers_dirty = false;
        let mut last_watch_reply = ReplyCode::Done;

        while !p.shutdown.load(Ordering::Acquire) && !room_shutdown.load(Ordering::Acquire) {
            let recv_wait = if watchers_dirty {
                base_recv_wait.min(Duration::from_millis(25))
            } else {
                base_recv_wait
            };
            let event = match rx_self.recv_timeout(recv_wait) {
                Ok(ev) => Some(ev),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };

            // Check revocation even if the external event queue was full.
            // Only a connected player can extend the temporary save lease.
            if p.guest
                .as_ref()
                .is_some_and(|guest| !guest.is_live(player_id.is_some()))
            {
                break;
            }
            let now = Instant::now();
            if watchers_dirty
                && last_watch_broadcast
                    .map_or(true, |t| now.duration_since(t) >= WATCHER_MIN_INTERVAL)
            {
                watchers_dirty = false;
                last_watch_broadcast = Some(now);
                let dead = broadcast_watchers(
                    &mut viewers,
                    &mut snapshot_cache,
                    last_watch_reply,
                    &session,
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
                        &mut player_session_token,
                        &mut walk,
                        &mut needs_flush,
                        &mut snapshot_cache,
                        &session,
                        &slots,
                        &mut storage,
                        last_activity,
                    );
                }
            }
            if now.duration_since(last_sweep) >= sweep_interval {
                last_sweep = now;
                let now_ms = elapsed_ms(started);
                let idle_limit_ms =
                    u64::try_from(p.timeouts.ws_idle_timeout.as_millis()).unwrap_or(u64::MAX);
                let ping_after_ms =
                    u64::try_from(p.timeouts.ws_ping_interval.as_millis()).unwrap_or(u64::MAX);
                let mut stale = Vec::new();
                for (&id, viewer) in &mut viewers {
                    let idle_ms =
                        now_ms.saturating_sub(viewer.last_seen_ms.load(Ordering::Acquire));
                    if idle_ms >= idle_limit_ms {
                        stale.push(id);
                    } else if idle_ms >= ping_after_ms
                        && now.duration_since(viewer.last_ping) >= p.timeouts.ws_ping_interval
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
                        &mut player_session_token,
                        &mut walk,
                        &mut needs_flush,
                        &mut snapshot_cache,
                        &session,
                        &slots,
                        &mut storage,
                        last_activity,
                    );
                }
                if player_id.is_none() && now.duration_since(last_activity) >= p.room_idle_reap {
                    break;
                }
                if player_id.is_none()
                    && now.duration_since(last_idle_push) >= std::time::Duration::from_secs(15)
                {
                    last_idle_push = now;
                    publish_summary(&viewers, player_id, &session, last_activity, true);
                }
            }

            let Some(event) = event else {
                continue;
            };
            match event {
                RoomEvent::Shutdown => break,
                RoomEvent::RevokeSession { session_token } => {
                    if let Some(pid) = player_id {
                        if player_session_token.as_deref() == Some(session_token.as_str()) {
                            remove_viewer(
                                pid,
                                4401,
                                true,
                                &mut viewers,
                                &mut player_id,
                                &mut player_session_token,
                                &mut walk,
                                &mut needs_flush,
                                &mut snapshot_cache,
                                &session,
                                &slots,
                                &mut storage,
                                last_activity,
                            );
                        }
                    }
                }
                RoomEvent::Upgrade {
                    role,
                    key,
                    stream,
                    leftover,
                    conn_guard,
                    user_guard,
                    session_token,
                } => {
                    if role == Role::Player && player_id.is_some() {
                        scope.spawn(move || {
                            let _ = catch_unwind(AssertUnwindSafe(move || {
                                reject_status(stream, 409, "Conflict");
                                drop(user_guard);
                                drop(conn_guard);
                            }));
                        });
                        continue;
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
                        &session,
                        &slots,
                        walk.as_ref(),
                        last_reply.as_ref(),
                        p.default_lang,
                    );
                    let default_tileset = if p.tilesets.contains(&DEFAULT_TILESET) {
                        DEFAULT_TILESET
                    } else {
                        p.tilesets.first().copied().unwrap_or("")
                    };
                    let welcome = ServerMsg::Welcome {
                        role,
                        default_tileset,
                        tilesets: &p.tilesets,
                        default_soundpack: &p.default_soundpack,
                        soundpacks: &p.soundpacks,
                        locales: &locale_infos,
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
                        player_session_token = session_token;
                        p.player_connected.store(true, Ordering::Release);
                        last_activity = Instant::now();
                    }
                    let last_seen_ms = Arc::new(AtomicU64::new(elapsed_ms(started)));
                    let shared_guard = Arc::new(RoomWsGuard {
                        _conn: conn_guard,
                        _user: user_guard,
                    });
                    viewers.insert(
                        id,
                        Viewer {
                            role,
                            language: p.default_lang,
                            out_tx: Some(out_tx),
                            socket: stream,
                            encoder,
                            last_seen_ms: Arc::clone(&last_seen_ms),
                            last_ping: Instant::now(),
                            refused_commands: 0,
                            graceful_close: false,
                        },
                    );
                    publish_summary(&viewers, player_id, &session, last_activity, true);
                    let write_deadline = p.timeouts.ws_write_deadline;
                    let writer_guard = Arc::clone(&shared_guard);
                    scope.spawn(move || {
                        let _ = catch_unwind(AssertUnwindSafe(move || {
                            write_ws_loop(writer_stream, out_rx, write_deadline, writer_guard);
                        }));
                    });
                    let reader_shutdown = Arc::clone(&room_shutdown);
                    let reader_tx = tx_self.clone();
                    let message_budget = p.timeouts.ws_message_deadline;
                    scope.spawn(move || {
                        let _ = catch_unwind(AssertUnwindSafe(move || {
                            read_ws_into(
                                ReadLoopCtx {
                                    id,
                                    stream: reader_stream,
                                    leftover,
                                    started,
                                    last_seen_ms,
                                    message_budget,
                                    shutdown: &reader_shutdown,
                                    tx: &reader_tx,
                                    _guard: shared_guard,
                                },
                                RoomEvent::Frame,
                            );
                        }));
                    });
                }
                RoomEvent::Frame(WsFrameEvent::Ping {
                    id,
                    payload,
                    _permit,
                }) => {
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
                            &mut player_session_token,
                            &mut walk,
                            &mut needs_flush,
                            &mut snapshot_cache,
                            &session,
                            &slots,
                            &mut storage,
                            last_activity,
                        );
                    }
                }
                RoomEvent::Frame(WsFrameEvent::Disconnected { id, close_code }) => {
                    remove_viewer(
                        id,
                        close_code,
                        true,
                        &mut viewers,
                        &mut player_id,
                        &mut player_session_token,
                        &mut walk,
                        &mut needs_flush,
                        &mut snapshot_cache,
                        &session,
                        &slots,
                        &mut storage,
                        last_activity,
                    );
                }
                RoomEvent::Frame(WsFrameEvent::Text {
                    id,
                    payload,
                    _permit,
                }) => {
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
                                &mut player_session_token,
                                &mut walk,
                                &mut needs_flush,
                                &mut snapshot_cache,
                                &session,
                                &slots,
                                &mut storage,
                                last_activity,
                            );
                            continue;
                        }
                        if let Some(viewer) = viewers.get_mut(&id) {
                            let snap = snapshot_cache.get_or_build(
                                &session,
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
                                    &mut player_session_token,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    &session,
                                    &slots,
                                    &mut storage,
                                    last_activity,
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
                            let text = View {
                                language: viewer.language,
                                color: false,
                            }
                            .inspect(&session.mission, Point { x, y });
                            let reply = ServerMsg::Inspect { x, y, text: &text };
                            if !send_json(viewer, &reply) {
                                remove_viewer(
                                    id,
                                    1008,
                                    false,
                                    &mut viewers,
                                    &mut player_id,
                                    &mut player_session_token,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    &session,
                                    &slots,
                                    &mut storage,
                                    last_activity,
                                );
                            }
                        }
                        ClientMsg::Language { language } => {
                            let Some(target) = Locale::named(&language) else {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_cache.get_or_build(
                                        &session,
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
                                            &mut player_session_token,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            &session,
                                            &slots,
                                            &mut storage,
                                            last_activity,
                                        );
                                    }
                                }
                                continue;
                            };
                            let (opened, _) = p
                                .languages
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .open(target);
                            let Some(viewer) = viewers.get_mut(&id) else {
                                continue;
                            };
                            if viewer.language != opened {
                                viewer.language = opened;
                                if viewer.role == Role::Player {
                                    session.set_export_language(opened);
                                }
                            }
                            let snap = snapshot_cache.get_or_build(
                                &session,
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
                                    &mut player_session_token,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    &session,
                                    &slots,
                                    &mut storage,
                                    last_activity,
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
                                            &session,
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
                                        &mut player_session_token,
                                        &mut walk,
                                        &mut needs_flush,
                                        &mut snapshot_cache,
                                        &session,
                                        &slots,
                                        &mut storage,
                                        last_activity,
                                    );
                                }
                                continue;
                            }
                            last_activity = Instant::now();
                            let is_manual_save = matches!(command, client::Command::Save {});
                            let save_would_write = is_manual_save
                                && (slots.selected.is_none()
                                    || slots.pending == Some(client::slots::Action::Write));
                            if save_would_write
                                && last_manual_save
                                    .is_some_and(|t| t.elapsed() < p.timeouts.min_save_interval)
                            {
                                if let Some(viewer) = viewers.get_mut(&id) {
                                    let snap = snapshot_cache.get_or_build(
                                        &session,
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
                                            &mut player_session_token,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            &session,
                                            &slots,
                                            &mut storage,
                                            last_activity,
                                        );
                                    }
                                }
                                continue;
                            }
                            let reply = client::apply(
                                command,
                                &mut session,
                                Desk {
                                    slots: &mut slots,
                                    walk: &mut walk,
                                    storage: &mut storage,
                                },
                            );
                            match reply {
                                Reply::Refused(refusal) => {
                                    let code = refusal.kind;
                                    last_reply = Some(Reply::Refused(refusal));
                                    snapshot_cache.clear();
                                    let now_w = Instant::now();
                                    let send_watchers = last_watch_broadcast.map_or(true, |t| {
                                        now_w.duration_since(t) >= WATCHER_MIN_INTERVAL
                                    });
                                    if send_watchers {
                                        watchers_dirty = false;
                                        last_watch_broadcast = Some(now_w);
                                    } else {
                                        watchers_dirty = true;
                                        last_watch_reply = ReplyCode::Done;
                                    }
                                    let mut dead = Vec::new();
                                    for (&vid, viewer) in &mut viewers {
                                        if vid != id && viewer.role == Role::Watch && !send_watchers
                                        {
                                            continue;
                                        }
                                        let snap = snapshot_cache.get_or_build(
                                            &session,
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
                                            &mut player_session_token,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            &session,
                                            &slots,
                                            &mut storage,
                                            last_activity,
                                        );
                                    }
                                }
                                Reply::Ignored => {
                                    if let Some(viewer) = viewers.get_mut(&id) {
                                        let snap = snapshot_cache.get_or_build(
                                            &session,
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
                                                &mut player_session_token,
                                                &mut walk,
                                                &mut needs_flush,
                                                &mut snapshot_cache,
                                                &session,
                                                &slots,
                                                &mut storage,
                                                last_activity,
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
                                        tighten_save_modes(save_dir);
                                        last_manual_save = Some(Instant::now());
                                    }
                                    if code != ReplyCode::Quit {
                                        needs_flush = true;
                                    }
                                    last_reply = Some(other);
                                    snapshot_cache.clear();
                                    let urgent_phase = code == ReplyCode::Quit
                                        || (!recorded_morgue
                                            && matches!(
                                                session.mission.phase,
                                                Phase::Dead | Phase::Transmitted | Phase::TimedOut
                                            ));
                                    let now_w = Instant::now();
                                    let send_watchers = urgent_phase
                                        || last_watch_broadcast.map_or(true, |t| {
                                            now_w.duration_since(t) >= WATCHER_MIN_INTERVAL
                                        });
                                    if send_watchers {
                                        watchers_dirty = false;
                                        last_watch_broadcast = Some(now_w);
                                    } else {
                                        watchers_dirty = true;
                                        last_watch_reply = code;
                                    }
                                    let dead = broadcast(
                                        &mut viewers,
                                        &mut snapshot_cache,
                                        code,
                                        &session,
                                        &slots,
                                        walk.as_ref(),
                                        last_reply.as_ref(),
                                        send_watchers,
                                    );
                                    for vid in dead {
                                        remove_viewer(
                                            vid,
                                            1008,
                                            false,
                                            &mut viewers,
                                            &mut player_id,
                                            &mut player_session_token,
                                            &mut walk,
                                            &mut needs_flush,
                                            &mut snapshot_cache,
                                            &session,
                                            &slots,
                                            &mut storage,
                                            last_activity,
                                        );
                                    }
                                    if !recorded_morgue
                                        && matches!(
                                            session.mission.phase,
                                            Phase::Dead | Phase::Transmitted | Phase::TimedOut
                                        )
                                    {
                                        recorded_morgue = true;
                                        let summary = build_summary(
                                            &room_id,
                                            &player_name,
                                            mode,
                                            &session,
                                            0,
                                            true,
                                            started_epoch,
                                            0,
                                        );
                                        p.lobby.record_morgue(MorgueEntry {
                                            player: player_name.clone(),
                                            mode: mode.id().to_owned(),
                                            outcome: summary.phase,
                                            turns: summary.turns,
                                            place: summary.place,
                                            ended_epoch: unix_now(),
                                        });
                                    }
                                    publish_summary(
                                        &viewers,
                                        player_id,
                                        &session,
                                        last_activity,
                                        urgent_phase,
                                    );
                                    if code == ReplyCode::Quit {
                                        quit_requested = true;
                                        room_shutdown.store(true, Ordering::Release);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        room_shutdown.store(true, Ordering::Release);
        let ended = p.guest.as_ref().is_some_and(|guest| !guest.is_live(false));
        for (_, mut viewer) in std::mem::take(&mut viewers) {
            close_viewer(&mut viewer, if ended { 4401 } else { 1001 }, true);
        }
        // Unblock a forwarder waiting on a full command queue during shutdown.
        drop(rx_self);
    });

    if needs_flush && !p.guest.as_ref().is_some_and(|guest| !guest.is_live(false)) {
        if let Err(err) = flush_saves(&session, &slots, &storage, true) {
            eprintln!("crt --lobby room {room_id} final save failed: {err:#}");
        } else {
            tighten_save_modes(save_dir);
        }
    }
    if quit_requested && !recorded_morgue {
        let summary = build_summary(
            &room_id,
            &player_name,
            mode,
            &session,
            0,
            false,
            started_epoch,
            0,
        );
        p.lobby.record_morgue(MorgueEntry {
            player: player_name,
            mode: mode.id().to_owned(),
            outcome: "saved_exit".to_owned(),
            turns: summary.turns,
            place: summary.place,
            ended_epoch: unix_now(),
        });
    }
    p.player_connected.store(false, Ordering::Release);
}
