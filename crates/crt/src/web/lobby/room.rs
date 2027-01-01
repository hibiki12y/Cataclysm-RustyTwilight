//! Isolated single-game room loop hosted inside `crt --lobby`.
//!
//! Each room keeps the `Pack` with its game data on its own thread and borrows
//! the catalog and the maps from there. It owns its
//! own `Session`, `Slots`, `Autosave` (so `RefCell` never crosses threads), and
//! save directory under `<lobby-dir>/saves/<canonical_user>/<save_id>/`.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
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
use crt_core::{Catalog, MapLibrary, Point};

use super::{
    auth::{fill_random, hex_encode, set_mode, unix_now, write_atomic_private},
    guest::Guest,
    state::{tutorial_player, LobbyState, MorgueEntry, RoomSummary, UserSlotGuard},
    worlds::WorldLabel,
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
    mission::{tutorial::Course, Phase},
    translate::{Languages, Locale, LOCALES},
    view::{
        creation::{RunInfo, Survivor},
        Language,
    },
    web::{
        check_web_saves, close_viewer, delta::SceneEncoder, elapsed_ms, encode_json_frame,
        flush_saves, read_ws_into, reject_status, send_json, window, world_mods, write_ws_loop, ws,
        ClientMsg, ConnGuard, LocaleInfo, Outbound, ReadLoopCtx, ReplyCode, Role, ScopeShutdown,
        ServerMsg, ServerTimeouts, SnapshotCache, Viewer, WsFrameEvent, DEFAULT_TILESET,
        EVENT_CHANNEL_CAP, LOOP_TICK, MAX_WATCHER_REFUSED, OUTBOUND_QUEUE_CAP,
    },
};

/// Minimum interval between spectator broadcasts during rapid command bursts
/// (~8 FPS ceiling; normal turn-paced play stays 1:1 immediate).
const WATCHER_MIN_INTERVAL: Duration = Duration::from_millis(125);

/// Deliver the first Victory snapshot of a living winner to spectators even
/// when the player dismisses the panel within `WATCHER_MIN_INTERVAL` (#384).
pub(super) fn urgent_watcher_update(
    quit: bool,
    recorded_morgue: bool,
    sent_victory: bool,
    phase: Phase,
    victory_open: bool,
) -> bool {
    quit || (!sent_victory && victory_open)
        || (!recorded_morgue && matches!(phase, Phase::Dead | Phase::Transmitted | Phase::TimedOut))
}

fn victory_panel_open(session: &Session<'_>) -> bool {
    session.mode == crate::controls::Mode::Panel
        && session
            .panel()
            .is_some_and(|menu| menu.id == crate::view::victory::PANEL.id)
}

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
    "character.json",
    "character.json.bak",
    "character.json.slot2",
    "character.json.slot2.bak",
    "character.json.slot3",
    "character.json.slot3.bak",
    "character.json.slot4",
    "character.json.slot4.bak",
    "autosave.json",
    "autosave.json.bak",
    "survivor.json",
    "world.json",
];

/// Enforces `0700` on `<lobby-dir>/saves/<user>` and `<save_id>` and `0600` on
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
    if let Ok(entries) = fs::read_dir(save_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".recovery.json"))
            {
                set_mode(&p, 0o600);
            }
        }
    }
}

/// Write a label only after the game has been built. Even identical survivor
/// names and seeds get separate save slots. Never truncate an earlier game.
pub(super) fn new_save(user_dir: &Path, survivor: &Survivor) -> Result<String> {
    let mut bytes = [0; 8];
    fill_random(&mut bytes)?;
    let id = hex_encode(&bytes);
    fs::create_dir_all(user_dir)?;
    set_mode(user_dir, 0o700);
    let dir = user_dir.join(&id);
    fs::create_dir(&dir)?;
    tighten_save_modes(&dir);
    if let Err(error) =
        write_atomic_private(&dir.join("survivor.json"), &serde_json::to_vec(survivor)?)
    {
        discard_new_save(&dir);
        return Err(error);
    }
    Ok(id)
}

/// Clean up only the new label if room admission failed. Do not remove
/// any directory that contains a checkpoint.
pub(super) fn discard_new_save(dir: &Path) {
    let _ = fs::remove_file(dir.join("survivor.json"));
    WorldLabel::discard(dir);
    let _ = fs::remove_dir(dir);
}

pub(super) fn read_survivor(dir: &Path) -> Result<Survivor> {
    Ok(serde_json::from_slice(&fs::read(
        dir.join("survivor.json"),
    )?)?)
}

/// Prefer the newer checkpoint, keeping the manual slot on equal timestamps.
pub(super) fn latest_save(dir: &Path) -> Option<(PathBuf, SystemTime)> {
    checkpoint::latest_save(
        Some(dir.join("autosave.json")),
        Some(dir.join("character.json")),
    )
}

/// Reopen slot two and quit without taking a turn. A newer slot one must
/// stay intact and the unchanged autosave must win on the next lobby visit.
#[cfg(test)]
#[test]
fn resuming_an_unchanged_alternate_slot_preserves_both_backups() -> Result<()> {
    use crate::{
        client::{
            slots::Action,
            tests::{campaign, checkout},
        },
        mission::CampaignRules,
    };

    let dir = super::tests::temp_dir("alternate-resume");
    let data_dir = dir.join("data");
    fs::create_dir(&data_dir)?;
    let primary = dir.join("character.json");
    let auto = dir.join("autosave.json");
    let (data, maps) = checkout();
    let mut game = campaign(CampaignRules::default(), None);
    let manual = checkpoint::Slot {
        path: &primary,
        data,
        data_dir: &data_dir,
    };
    let mut autosave = checkpoint::Autosave::new(&manual, Some(&auto), None, &game)?;
    manual.save(&game)?;
    autosave.save(&game)?;
    let initial = fs::read(&auto)?;
    game.replay("5")?;
    autosave.save(&game)?;
    let alternate = fs::read(&auto)?;
    let mut storage = Storage {
        manual: &manual,
        autosave: &mut autosave,
        maps: Some(maps),
        load: None,
    };
    let mut slots = Slots::new(&primary);
    slots.select(Some(1));
    assert!(slots.apply(Action::Write, &mut game, &mut storage)?);
    game.replay("5")?;
    slots.select(Some(0));
    assert!(!slots.apply(Action::Write, &mut game, &mut storage)?);
    assert!(slots.apply(Action::Write, &mut game, &mut storage)?);
    let kept = fs::read(&primary)?;
    assert!(kept != alternate);
    slots.select(Some(1));
    assert!(!slots.apply(Action::Read, &mut game, &mut storage)?);
    assert!(slots.apply(Action::Read, &mut game, &mut storage)?);
    assert!(checkpoint::encode(data, &game)? == alternate);
    // Force the timestamps to tie, including on high-resolution filesystems.
    let timestamp = primary.metadata()?.modified()?;
    fs::File::options()
        .write(true)
        .open(&auto)?
        .set_modified(timestamp)?;
    assert_eq!(latest_save(&dir).unwrap().0, primary);
    flush_saves(&game, &slots, &storage, true)?;
    assert_eq!(latest_save(&dir).unwrap().0, auto);
    assert!(fs::read(&auto)? == alternate);
    assert!(fs::read(&slots.paths[1])? == alternate);
    assert!(fs::read(&primary)? == kept);
    assert!(fs::read(dir.join("character.json.bak"))? == initial);
    assert!(fs::read(dir.join("autosave.json.bak"))? == initial);

    // A successful P after loading slot one must also take priority immediately,
    // even if the server stops before the next disconnect or automatic save.
    slots.select(Some(0));
    assert!(!slots.apply(Action::Read, &mut game, &mut storage)?);
    assert!(slots.apply(Action::Read, &mut game, &mut storage)?);
    assert!(checkpoint::encode(data, &game)? == kept);
    assert!(slots.apply(Action::Write, &mut game, &mut storage)?);
    assert_eq!(latest_save(&dir).unwrap().0, primary);
    assert!(fs::read(&primary)? == kept);
    assert!(fs::read(&auto)? == alternate);
    assert!(fs::read(dir.join("character.json.bak"))? == initial);
    assert!(fs::read(dir.join("autosave.json.bak"))? == initial);
    fs::remove_dir_all(&dir)?;
    Ok(())
}

pub(super) fn load_session<'a>(
    data: &'a Catalog,
    maps: &'a MapLibrary,
    saved: checkpoint::Checkpoint,
    default_lang: Language,
    approved: &[String],
) -> Result<Session<'a>> {
    let mut session = checkpoint::restore_authorized(saved, data, Some(maps), approved)
        .context("restoring lobby save")?;
    session.set_export_language(default_lang);
    Ok(session)
}

/// The tutorial goes on where the player left it. A folder that this version
/// cannot read is put aside, which costs at most the current chapter.
pub(super) fn load_tutorial<'a>(
    data: &'a Catalog,
    maps: &'a MapLibrary,
    dir: &Path,
    done: BTreeSet<String>,
    lang: Language,
) -> Result<(Session<'a>, Option<PathBuf>)> {
    let saved = latest_save(dir).map(|(path, _)| (checkpoint::load(&path), path));
    let (saved, load) = match saved {
        Some((Ok(saved), path)) => (Some(saved), Some(path)),
        Some((Err(error), _)) => {
            eprintln!("crt --lobby put a tutorial aside: {error:#}");
            let aside = dir.with_file_name("tutorial-unreadable");
            let _ = fs::remove_dir_all(&aside);
            fs::rename(dir, aside)?;
            (None, None)
        }
        None => (None, None),
    };
    fs::create_dir_all(dir)?;
    let game = saved.map(|saved| client::tutorial::resume(saved, data, maps));
    let mut game = match game.transpose()?.flatten() {
        Some(game) => game,
        None => Course {
            done,
            ..Course::default()
        }
        .start(data, maps)?,
    };
    game.set_export_language(lang);
    Ok((game, load))
}

/// Use the same two catalogs as character creation. Keep these handles for
/// the life of the room so publishing a turn never locks the language cache.
pub(super) fn summary_languages(languages: &Mutex<Languages>) -> [Language; 2] {
    let mut available = languages.lock().unwrap_or_else(|e| e.into_inner());
    [Language::Ko, Language::En].map(|lang| available.open(lang.locale()).0)
}

impl RoomSummary {
    pub(super) fn new(
        room_id: &str,
        player: &str,
        survivor: &Survivor,
        game: &Session<'_>,
        started_epoch: u64,
        languages: [Language; 2],
    ) -> Self {
        Self {
            room_id: room_id.to_owned(),
            player: player.to_owned(),
            survivor: survivor.clone(),
            run: RunInfo::new(game, survivor, languages),
            spectators: 0,
            player_connected: false,
            idle_secs: 0,
            started_epoch,
        }
    }
}

pub(super) struct RoomParams<'a> {
    pub room_id: String,
    pub guest: Option<Arc<Guest>>,
    pub tilesets: Vec<&'static str>,
    pub default_soundpack: String,
    pub soundpacks: Vec<super::super::soundpacks::SoundpackSummary>,
    pub player: String,
    pub survivor: Survivor,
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
    survivor: Survivor,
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
pub(super) fn run_room(params: RoomParams<'_>, ready: impl FnOnce()) {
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
        survivor: params.survivor,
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
        ready,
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
    ready: impl FnOnce(),
) {
    let _turn_threads = crt_core::parallel::scoped_turn_threads(1);
    let room_id = p.room_id.clone();
    let player_name = p.player.clone();
    let survivor = p.survivor;
    let labels = summary_languages(&p.languages);
    let started_epoch = unix_now();
    let started = Instant::now();
    // What happens in the tutorial is nobody's history.
    let is_tutorial = tutorial_player(&room_id).is_some();
    let mut recorded_morgue = is_tutorial;
    let mut sent_victory = false;
    let mut recorded_victory = is_tutorial
        || session
            .mission
            .world
            .victory()
            .is_some_and(|w| !w.sacrificed);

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
    if let Err(err) = slot.check().and_then(|()| check_web_saves(&storage)) {
        eprintln!("crt --lobby room {room_id} save check failed: {err:#}");
        return;
    }
    // A timed-out or explicitly deleted guest may finish loading a world.
    // Do not publish its room or issue a cookie after the lease has ended.
    let live = |connected| {
        p.guest
            .as_ref()
            .map_or(true, |guest| guest.is_live(connected))
    };
    if !live(false) {
        return;
    }
    session.set_export_dir(Some(save_dir));
    if load_path.is_none() {
        if let Err(err) = storage.autosave.save(&session) {
            eprintln!("crt --lobby room {room_id} first save failed: {err:#}");
            return;
        }
        tighten_save_modes(save_dir);
    }
    if !live(false) {
        return;
    }
    ready();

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

        // Give the player a full reconnect window after leaving, even
        // after a long pause. Spectators never reset this clock.
        let vacant_since = Cell::new(Instant::now());
        let publish_summary = |viewers: &BTreeMap<u64, Viewer>,
                               player_id: Option<u64>,
                               game: &Session<'_>,
                               urgent: bool| {
            let spectators = viewers.values().filter(|v| v.role == Role::Watch).count();
            let idle_secs = if player_id.is_some() {
                0
            } else {
                vacant_since.get().elapsed().as_secs()
            };
            let summary = RoomSummary {
                spectators,
                player_connected: player_id.is_some(),
                idle_secs,
                ..RoomSummary::new(
                    &room_id,
                    &player_name,
                    &survivor,
                    game,
                    started_epoch,
                    labels,
                )
            };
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
                             storage: &mut Storage<'_, '_>| {
            if let Some(mut viewer) = viewers.remove(&id) {
                close_viewer(&mut viewer, close_code, graceful);
            }
            if *player_id == Some(id) {
                vacant_since.set(Instant::now());
                *player_id = None;
                *player_session_token = None;
                p.player_connected.store(false, Ordering::Release);
                *walk = None;
                if *needs_flush && live(false) {
                    match flush_saves(game, slots, storage, true) {
                        Ok(()) => {
                            tighten_save_modes(save_dir);
                            *needs_flush = false;
                        }
                        Err(err) => {
                            tighten_save_modes(save_dir);
                            eprintln!("crt --lobby room {room_id} save failed: {err:#}");
                        }
                    }
                }
                snapshot_cache.clear_all();
            }
            publish_summary(viewers, *player_id, game, true);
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
            if !live(player_id.is_some()) {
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
                    );
                }
                if player_id.is_none()
                    && now.saturating_duration_since(vacant_since.get()) >= p.room_idle_reap
                {
                    break;
                }
                if player_id.is_none()
                    && now.duration_since(last_idle_push) >= std::time::Duration::from_secs(15)
                {
                    last_idle_push = now;
                    publish_summary(&viewers, player_id, &session, true);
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
                        mods: world_mods(&session),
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
                    if !live(role == Role::Player) {
                        break;
                    }
                    if role == Role::Player {
                        player_id = Some(id);
                        player_session_token = session_token;
                        p.player_connected.store(true, Ordering::Release);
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
                    publish_summary(&viewers, player_id, &session, true);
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
                                &session,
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
                                    &mut player_session_token,
                                    &mut walk,
                                    &mut needs_flush,
                                    &mut snapshot_cache,
                                    &session,
                                    &slots,
                                    &mut storage,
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
                                    );
                                }
                                continue;
                            }
                            let save_quit = matches!(command, client::Command::SaveQuit {});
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
                                        );
                                    }
                                }
                                continue;
                            }
                            // Save and quit obeys the same slot policy as a
                            // disconnect. A resumed autosave has no manual
                            // slot until the player explicitly chooses one.
                            let command = if save_quit {
                                flush_saves(&session, &slots, &storage, true).map(|()| {
                                    tighten_save_modes(save_dir);
                                    needs_flush = false;
                                    client::Command::Quit {}
                                })
                            } else {
                                Ok(command)
                            };
                            let prev_moves = session.mission.world.elapsed_moves();
                            let prev_phase = session.mission.phase;
                            let resets_world = command.as_ref().is_ok_and(|cmd| {
                                SnapshotCache::command_resets_world(cmd, &session, &slots)
                            });
                            let reply = match command {
                                Ok(command) => {
                                    let msg_lang =
                                        viewers.get(&id).map_or(Language::Ko, |v| v.language);
                                    crate::translate::Tongue::with_message_korean(msg_lang, || {
                                        window::apply(
                                            command,
                                            &mut session,
                                            Desk {
                                                slots: &mut slots,
                                                walk: &mut walk,
                                                storage: &mut storage,
                                            },
                                        )
                                    })
                                }
                                Err(detail) => {
                                    tighten_save_modes(save_dir);
                                    session.notice = Some(crate::controls::Notice::SaveFailed);
                                    Reply::Refused(client::Refusal {
                                        kind: Refused::Slot,
                                        detail,
                                    })
                                }
                            };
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
                                    if resets_world {
                                        sent_victory = false;
                                        snapshot_cache.clear_all();
                                    } else {
                                        snapshot_cache.clear();
                                    }
                                    if restarted_after_recorded_run(
                                        recorded_morgue,
                                        tutorial_player(&room_id).is_some(),
                                        prev_moves,
                                        prev_phase,
                                        session.mission.world.elapsed_moves(),
                                        session.mission.phase,
                                    ) {
                                        recorded_morgue = false;
                                    }
                                    let victory_open = victory_panel_open(&session);
                                    let urgent_phase = urgent_watcher_update(
                                        code == ReplyCode::Quit,
                                        recorded_morgue,
                                        sent_victory,
                                        session.mission.phase,
                                        victory_open,
                                    );
                                    let now_w = Instant::now();
                                    let send_watchers = urgent_phase
                                        || last_watch_broadcast.map_or(true, |t| {
                                            now_w.duration_since(t) >= WATCHER_MIN_INTERVAL
                                        });
                                    if send_watchers {
                                        if victory_open {
                                            sent_victory = true;
                                        }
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
                                        );
                                    }
                                    if !is_tutorial && session.mission.world.victory().is_none() {
                                        recorded_victory = false;
                                    }
                                    if should_record_living_victory(
                                        recorded_victory,
                                        session.mission.phase,
                                        session.mission.world.victory(),
                                    ) {
                                        recorded_victory = true;
                                        let summary = RunInfo::new(&session, &survivor, labels);
                                        let won_turns = session
                                            .mission
                                            .world
                                            .seconds_to_victory()
                                            .unwrap_or(summary.turns);
                                        p.lobby.record_morgue(MorgueEntry {
                                            player: player_name.clone(),
                                            survivor: survivor.clone(),
                                            outcome: "victory".to_owned(),
                                            turns: won_turns,
                                            place: summary.place,
                                            ended_epoch: unix_now(),
                                        });
                                    }
                                    if !recorded_morgue
                                        && matches!(
                                            session.mission.phase,
                                            Phase::Dead | Phase::Transmitted | Phase::TimedOut
                                        )
                                    {
                                        recorded_morgue = true;
                                        let summary = RunInfo::new(&session, &survivor, labels);
                                        p.lobby.record_morgue(MorgueEntry {
                                            player: player_name.clone(),
                                            survivor: survivor.clone(),
                                            outcome: summary.phase.to_owned(),
                                            turns: summary.turns,
                                            place: summary.place,
                                            ended_epoch: unix_now(),
                                        });
                                    }
                                    publish_summary(&viewers, player_id, &session, urgent_phase);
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
        let ended = !live(false);
        for (_, mut viewer) in std::mem::take(&mut viewers) {
            close_viewer(&mut viewer, if ended { 4401 } else { 1001 }, true);
        }
        // Unblock a forwarder waiting on a full command queue during shutdown.
        drop(rx_self);
    });

    if needs_flush && live(false) {
        if let Err(err) = flush_saves(&session, &slots, &storage, true) {
            tighten_save_modes(save_dir);
            eprintln!("crt --lobby room {room_id} final save failed: {err:#}");
        } else {
            tighten_save_modes(save_dir);
        }
    }
    if quit_requested && !recorded_morgue {
        let summary = RunInfo::new(&session, &survivor, labels);
        p.lobby.record_morgue(MorgueEntry {
            player: player_name,
            survivor: survivor.clone(),
            outcome: "saved_exit".to_owned(),
            turns: summary.turns,
            place: summary.place,
            ended_epoch: unix_now(),
        });
    }
    p.player_connected.store(false, Ordering::Release);
}

/// Reset per-run History tracking only when a confirmed restart starts a new
/// run (never on a canceled restart, save, reconnect, or tutorial) (#380).
fn restarted_after_recorded_run(
    recorded_morgue: bool,
    is_tutorial: bool,
    prev_moves: u64,
    prev_phase: Phase,
    next_moves: u64,
    next_phase: Phase,
) -> bool {
    recorded_morgue
        && !is_tutorial
        && !matches!(
            next_phase,
            Phase::Dead | Phase::Transmitted | Phase::TimedOut
        )
        && (next_moves < prev_moves
            || matches!(
                prev_phase,
                Phase::Dead | Phase::Transmitted | Phase::TimedOut
            ))
}

#[cfg(test)]
mod tests {
    use super::restarted_after_recorded_run;
    use crate::mission::Phase;

    /// What: `restarted_after_recorded_run` resets `recorded_morgue` after a
    /// confirmed restart from death or sacrifice (including at move 0), while
    /// keeping it set on canceled restarts, repeated terminal checks, and
    /// tutorials (#380).
    /// Why: lobby History dropped subsequent deaths and saved exits after a
    /// confirmed restart in the same room.
    /// How: assert all combinations of `recorded_morgue`, `is_tutorial`,
    /// elapsed moves, and before/after `Phase`.
    #[test]
    fn restarted_after_recorded_run_resets_only_on_fresh_non_tutorial_run() {
        assert!(restarted_after_recorded_run(
            true,
            false,
            5400,
            Phase::Dead,
            0,
            Phase::Exploring
        ));
        // Even a death at move 0 resets cleanly when the new run starts.
        assert!(restarted_after_recorded_run(
            true,
            false,
            0,
            Phase::Dead,
            0,
            Phase::Exploring
        ));
        // Canceled restart stays dead and keeps recorded_morgue true.
        assert!(!restarted_after_recorded_run(
            true,
            false,
            5400,
            Phase::Dead,
            5400,
            Phase::Dead
        ));
        // Reconnect/save during an active run never resets recorded_morgue.
        assert!(!restarted_after_recorded_run(
            true,
            false,
            5400,
            Phase::Exploring,
            5400,
            Phase::Exploring
        ));
        // Tutorials stay excluded from History.
        assert!(!restarted_after_recorded_run(
            true,
            true,
            5400,
            Phase::Dead,
            0,
            Phase::Exploring
        ));
    }
}

/// Record a living Central Lab portal win once in lobby History so a later
/// saved exit or death preserves the earlier victory (#382).
fn should_record_living_victory(
    recorded_victory: bool,
    phase: Phase,
    victory: Option<crt_core::Victory>,
) -> bool {
    !recorded_victory && phase == Phase::Exploring && victory.is_some_and(|won| !won.sacrificed)
}

#[cfg(test)]
mod victory_history_tests {
    use super::should_record_living_victory;
    use crate::mission::Phase;

    /// What: `should_record_living_victory` records a surviving portal win
    /// once during `Phase::Exploring`, skipping sacrifices, already-recorded
    /// wins, and non-victory turns (#382).
    /// Why: lobby History previously recorded only terminal exits/deaths, so
    /// saving after a living Central Lab win hid the victory.
    /// How: assert all combinations of `recorded_victory`, `Phase`, and
    /// `Option<Victory>` built via `World::snapshot` round-trip.
    #[test]
    fn living_victory_records_once_and_skips_sacrifice() {
        let data = crt_core::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"white","move_cost":2},
                {"type":"terrain","id":"t_dimensional_portal","name":"portal","symbol":"O","color":"magenta","move_cost":2}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crt_core::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".O"],
            "fill_ter": "t_floor",
            "terrain": {"O": "t_dimensional_portal"}
        }))
        .unwrap();
        let mut live =
            crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 })
                .unwrap();
        live.enable_wave(crt_core::Wave::CURRENT).unwrap();
        let mut sac = live.clone();
        let mut live_snap = serde_json::to_value(live.snapshot().unwrap()).unwrap();
        live_snap["features"]["victory"] = serde_json::json!({"at": 0, "sacrificed": false});
        live.restore_snapshot(
            &serde_json::from_value(live_snap).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        let mut sac_snap = serde_json::to_value(sac.snapshot().unwrap()).unwrap();
        sac_snap["features"]["victory"] = serde_json::json!({"at": 0, "sacrificed": true});
        sac.restore_snapshot(
            &serde_json::from_value(sac_snap).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();

        assert!(should_record_living_victory(
            false,
            Phase::Exploring,
            live.victory()
        ));
        assert!(!should_record_living_victory(
            true,
            Phase::Exploring,
            live.victory()
        ));
        assert!(!should_record_living_victory(
            false,
            Phase::Exploring,
            sac.victory()
        ));
        assert!(!should_record_living_victory(
            false,
            Phase::Dead,
            live.victory()
        ));
        assert!(!should_record_living_victory(false, Phase::Exploring, None));
    }
}
