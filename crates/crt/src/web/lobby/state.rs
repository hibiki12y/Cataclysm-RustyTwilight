//! Shared lobby state, 32-user capacity accounting, room registry, chat ring
//! buffer, morgue persistence, and per-user save discovery.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use super::{
    auth::{set_mode, unix_now, write_atomic_private},
    room::RoomEvent,
};
use crate::web::Outbound;

/// Default concurrent WebSocket user capacity for `crt --lobby` (DCSS-style).
pub(crate) const DEFAULT_MAX_USERS: usize = 32;
/// Hard ceiling on `--max-users`.
pub(crate) const MAX_LOBBY_USERS: usize = 32;
/// Upper bound on concurrent HTTP/WS sockets (leaves headroom for static assets
/// and API calls while all 32 persistent user sockets are active).
pub(super) const MAX_HTTP_CONNS: usize = 192;
/// Chat messages retained in memory for newly opened lobby tabs.
pub(super) const MAX_CHAT_HISTORY: usize = 100;
/// Recent ended/saved runs retained in `morgue.json`.
pub(super) const MAX_MORGUE_HISTORY: usize = 50;
/// Maximum chat message length in Unicode scalar values.
pub(super) const MAX_CHAT_CHARS: usize = 300;
/// Minimum interval between chat messages from the same account.
const CHAT_COOLDOWN: Duration = Duration::from_millis(800);
/// Idle duration without an attached player before a room flushes and exits.
pub(super) const ROOM_IDLE_REAP: Duration = Duration::from_secs(300);
/// Minimum interval between coalesced non-urgent `/ws/lobby` summary broadcasts.
pub(super) const LOBBY_BROADCAST_INTERVAL: Duration = Duration::from_millis(250);

/// Selectable game modes exposed on the DCSS-style lobby launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum GameMode {
    Campaign,
    CampaignHordes,
    Survival,
    Tutorial,
}

impl GameMode {
    pub(super) const ALL: [Self; 4] = [
        Self::Campaign,
        Self::CampaignHordes,
        Self::Survival,
        Self::Tutorial,
    ];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::CampaignHordes => "campaign_hordes",
            Self::Survival => "survival",
            Self::Tutorial => "tutorial",
        }
    }

    pub(super) fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "campaign" => Some(Self::Campaign),
            "campaign_hordes" => Some(Self::CampaignHordes),
            "survival" => Some(Self::Survival),
            "tutorial" => Some(Self::Tutorial),
            _ => None,
        }
    }
}

/// Public summary of a running room (never exposes RNG seeds or disk paths).
#[derive(Clone, Debug, Serialize)]
pub(super) struct RoomSummary {
    pub room_id: String,
    pub player: String,
    pub mode: GameMode,
    pub phase: String,
    pub hp: u32,
    pub max_hp: u32,
    pub day: u8,
    pub clock: String,
    pub turns: u64,
    pub place: String,
    pub spectators: usize,
    pub player_connected: bool,
    pub idle_secs: u64,
    pub started_epoch: u64,
}

/// Per-user save metadata returned for lobby launch buttons.
#[derive(Clone, Debug, Serialize)]
pub(super) struct UserSaveInfo {
    pub mode: GameMode,
    pub has_save: bool,
    pub updated_epoch: Option<u64>,
    pub active: bool,
}

/// Lobby chat line rendered via `textContent` on browsers.
#[derive(Clone, Debug, Serialize)]
pub(super) struct ChatMessage {
    pub seq: u64,
    pub user: String,
    pub text: String,
    pub timestamp_epoch: u64,
}

/// Persisted record of a finished or exited run shown in the lobby morgue.
#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub(super) struct MorgueEntry {
    pub player: String,
    pub mode: String,
    pub outcome: String,
    pub turns: u64,
    pub place: String,
    pub ended_epoch: u64,
}

/// Shared RAII token representing one occupied slot in `connected_users`.
pub(super) struct UserSlotGuard {
    state: Arc<LobbyState>,
    active: AtomicBool,
}

impl UserSlotGuard {
    fn new(state: Arc<LobbyState>) -> Self {
        Self {
            state,
            active: AtomicBool::new(true),
        }
    }

    /// Transfers ownership of this slot atomically without releasing it to a
    /// third party. Returns `None` if already released/transferred.
    pub(super) fn take(&self) -> Option<Self> {
        if self.active.swap(false, Ordering::AcqRel) {
            Some(Self::new(Arc::clone(&self.state)))
        } else {
            None
        }
    }
}

impl Drop for UserSlotGuard {
    fn drop(&mut self) {
        if self.active.swap(false, Ordering::AcqRel) {
            self.state.release_slot();
        }
    }
}

pub(super) struct LobbySubscriber {
    pub user: Option<String>,
    pub out_tx: SyncSender<Outbound>,
    pub slot: Arc<UserSlotGuard>,
}

pub(super) struct RoomHandle {
    pub room_id: String,
    pub mode: GameMode,
    pub summary: RoomSummary,
    pub tx: SyncSender<RoomEvent>,
    pub player_connected: Arc<AtomicBool>,
    pub default_locale_id: &'static str,
}

/// Reserve capacity and one writer per user before loading or clearing
/// files. A failed or panicking startup also releases its reservation.
pub(super) struct RoomStart<'a> {
    lobby: &'a Arc<LobbyState>,
    id: &'a str,
}

/// A writer owns its registration until its thread has finished, including
/// early errors, unwinding and failure to spawn the thread.
pub(super) struct RegisteredRoom {
    lobby: Arc<LobbyState>,
    id: String,
}

impl Drop for RegisteredRoom {
    fn drop(&mut self) {
        self.lobby.remove_room(&self.id);
    }
}

impl RoomStart<'_> {
    pub(super) fn publish(self, handle: RoomHandle) -> Result<RegisteredRoom, &'static str> {
        let update = {
            let mut inner = self.lobby.inner.lock().map_err(|_| "Lobby lock error.")?;
            debug_assert_eq!(handle.room_id, self.id);
            inner.starting.remove(self.id);
            inner.rooms.insert(handle.room_id.clone(), handle);
            LobbyState::take_update_snapshot_locked(&mut inner)
        };
        let registration = RegisteredRoom {
            lobby: Arc::clone(self.lobby),
            id: self.id.to_owned(),
        };
        let frame = self.lobby.encode_update_snapshot(update);
        self.lobby.broadcast_frame(&frame);
        Ok(registration)
    }
}

impl Drop for RoomStart<'_> {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.lobby.inner.lock() {
            inner.starting.remove(self.id);
        }
    }
}

struct UpdateSnapshot {
    connected_users: usize,
    rooms: Vec<RoomSummary>,
    morgue: Vec<MorgueEntry>,
}

struct Inner {
    connected_users: usize,
    rooms: BTreeMap<String, RoomHandle>,
    starting: BTreeSet<String>,
    subscribers: BTreeMap<u64, LobbySubscriber>,
    next_sub_id: u64,
    chat: VecDeque<ChatMessage>,
    next_chat_seq: u64,
    chat_last: BTreeMap<String, Instant>,
    morgue: VecDeque<MorgueEntry>,
    last_broadcast: Option<Instant>,
    dirty_broadcast: bool,
}

/// Central synchronized state shared across all HTTP threads, lobby WS
/// subscribers, and game room threads.
pub(super) struct LobbyState {
    pub max_users: usize,
    pub lobby_dir: PathBuf,
    pub motd: String,
    morgue_path: PathBuf,
    inner: Mutex<Inner>,
}

impl LobbyState {
    pub(super) fn new(lobby_dir: PathBuf, max_users: usize, motd: String) -> Self {
        let _ = fs::create_dir_all(&lobby_dir);
        set_mode(&lobby_dir, 0o700);
        let saves_root = lobby_dir.join("saves");
        let _ = fs::create_dir_all(&saves_root);
        set_mode(&saves_root, 0o700);
        let morgue_path = lobby_dir.join("morgue.json");
        let morgue: VecDeque<MorgueEntry> = fs::read(&morgue_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            max_users: max_users.clamp(1, MAX_LOBBY_USERS),
            lobby_dir,
            motd,
            morgue_path,
            inner: Mutex::new(Inner {
                connected_users: 0,
                rooms: BTreeMap::new(),
                starting: BTreeSet::new(),
                subscribers: BTreeMap::new(),
                next_sub_id: 1,
                chat: VecDeque::new(),
                next_chat_seq: 1,
                chat_last: BTreeMap::new(),
                morgue,
                last_broadcast: None,
                dirty_broadcast: false,
            }),
        }
    }

    pub(super) fn save_dir(&self, canonical_user: &str, mode: GameMode) -> PathBuf {
        self.lobby_dir
            .join("saves")
            .join(canonical_user)
            .join(mode.id())
    }

    /// Acquires one of the `max_users` concurrent WebSocket slots.
    ///
    /// When `transfer_user` is provided and the lobby is full (`32/32`), an
    /// open `/ws/lobby` socket owned by that same user is retired atomically
    /// so transitioning from lobby to `/play` never hits a false `503`.
    pub(super) fn try_acquire_slot(
        self: &Arc<Self>,
        transfer_user: Option<&str>,
    ) -> Option<UserSlotGuard> {
        let mut inner = self.inner.lock().ok()?;
        if inner.connected_users < self.max_users {
            inner.connected_users += 1;
            return Some(UserSlotGuard::new(Arc::clone(self)));
        }
        if let Some(user) = transfer_user {
            let sub_id = inner
                .subscribers
                .iter()
                .find(|(_, s)| s.user.as_deref() == Some(user))
                .map(|(&id, _)| id);
            if let Some(id) = sub_id {
                if let Some(sub) = inner.subscribers.remove(&id) {
                    if let Some(transferred) = sub.slot.take() {
                        let _ = sub
                            .out_tx
                            .try_send(Outbound::Close(1000, "switching to game"));
                        return Some(transferred);
                    }
                }
            }
        }
        None
    }

    fn release_slot(&self) {
        let update = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.connected_users = inner.connected_users.saturating_sub(1);
            Self::take_update_snapshot_locked(&mut inner)
        };
        let frame = self.encode_update_snapshot(update);
        self.broadcast_frame(&frame);
    }

    pub(super) fn add_subscriber(
        &self,
        user: Option<String>,
        out_tx: SyncSender<Outbound>,
        slot: Arc<UserSlotGuard>,
        mut handshake: Vec<u8>,
    ) -> Option<u64> {
        let (id, update) = {
            let mut inner = self.inner.lock().ok()?;
            let id = inner.next_sub_id;
            inner.next_sub_id += 1;
            let rooms: Vec<&RoomSummary> = inner.rooms.values().map(|r| &r.summary).collect();
            let chat: Vec<&ChatMessage> = inner.chat.iter().collect();
            let morgue: Vec<&MorgueEntry> = inner.morgue.iter().collect();
            let payload = serde_json::json!({
                "type": "welcome",
                "connected_users": inner.connected_users,
                "max_users": self.max_users,
                "motd": self.motd,
                "rooms": rooms,
                "chat": chat,
                "morgue": morgue,
            })
            .to_string();
            // Enqueue the HTTP upgrade and first message before publishing
            // this sender. A concurrent update must never precede the 101.
            handshake.extend_from_slice(&crate::web::ws::encode_text(&payload));
            out_tx.try_send(Outbound::Raw(handshake)).ok()?;
            inner
                .subscribers
                .insert(id, LobbySubscriber { user, out_tx, slot });
            let update = Self::take_update_snapshot_locked(&mut inner);
            (id, update)
        };
        let frame = self.encode_update_snapshot(update);
        self.broadcast_frame_except(&frame, Some(id));
        Some(id)
    }

    pub(super) fn remove_subscriber(&self, id: u64) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.subscribers.remove(&id);
        }
    }

    pub(super) fn snapshot_counts(&self) -> (usize, usize, usize, Vec<RoomSummary>) {
        let Ok(inner) = self.inner.lock() else {
            return (0, 0, 0, Vec::new());
        };
        let rooms: Vec<RoomSummary> = inner.rooms.values().map(|r| r.summary.clone()).collect();
        let specs: usize = rooms.iter().map(|r| r.spectators).sum();
        (inner.connected_users, rooms.len(), specs, rooms)
    }

    pub(super) fn room_sender(&self, room_id: &str) -> Option<(SyncSender<RoomEvent>, String)> {
        let inner = self.inner.lock().ok()?;
        inner
            .rooms
            .get(room_id)
            .map(|r| (r.tx.clone(), r.room_id.clone()))
    }

    pub(super) fn room_status(&self, room_id: &str) -> Option<serde_json::Value> {
        let inner = self.inner.lock().ok()?;
        let r = inner.rooms.get(room_id)?;
        Some(serde_json::json!({
            "room_id": r.room_id,
            "player_connected": r.player_connected.load(Ordering::Acquire),
            "lang": r.default_locale_id,
            "spectators": r.summary.spectators,
            "room_active": true,
            "connected_users": inner.connected_users,
            "max_users": self.max_users,
        }))
    }

    pub(super) fn active_room_for(&self, canonical_user: &str) -> Option<(String, GameMode)> {
        let inner = self.inner.lock().ok()?;
        inner
            .rooms
            .get(canonical_user)
            .map(|r| (r.room_id.clone(), r.mode))
    }

    pub(super) fn reserve_room<'a>(
        self: &'a Arc<Self>,
        id: &'a str,
    ) -> Result<RoomStart<'a>, &'static str> {
        let mut inner = self.inner.lock().map_err(|_| "Lobby lock error.")?;
        if inner.rooms.contains_key(id) || inner.starting.contains(id) {
            return Err("Room already exists or is starting.");
        }
        if inner.rooms.len() + inner.starting.len() >= self.max_users {
            return Err("Lobby server is full.");
        }
        inner.starting.insert(id.to_owned());
        Ok(RoomStart { lobby: self, id })
    }

    /// Updates a room's summary immediately for HTTP/welcome reads and either
    /// broadcasts now (if `urgent` or cooldown elapsed) or marks dirty for
    /// coalesced flush via [`Self::flush_dirty_broadcast`].
    pub(super) fn update_room(&self, summary: RoomSummary, urgent: bool) {
        let update = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if let Some(room) = inner.rooms.get_mut(&summary.room_id) {
                room.summary = summary;
            }
            let due = urgent
                || inner
                    .last_broadcast
                    .map_or(true, |t| t.elapsed() >= LOBBY_BROADCAST_INTERVAL);
            if due {
                Some(Self::take_update_snapshot_locked(&mut inner))
            } else {
                inner.dirty_broadcast = true;
                None
            }
        };
        if let Some(update) = update {
            let frame = self.encode_update_snapshot(update);
            self.broadcast_frame(&frame);
        }
    }

    /// Emits a coalesced lobby update once `LOBBY_BROADCAST_INTERVAL` has
    /// elapsed after trailing non-urgent room updates.
    pub(super) fn flush_dirty_broadcast(&self) {
        let update = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let due = inner.dirty_broadcast
                && inner
                    .last_broadcast
                    .map_or(true, |t| t.elapsed() >= LOBBY_BROADCAST_INTERVAL);
            if due {
                Some(Self::take_update_snapshot_locked(&mut inner))
            } else {
                None
            }
        };
        if let Some(update) = update {
            let frame = self.encode_update_snapshot(update);
            self.broadcast_frame(&frame);
        }
    }

    fn remove_room(&self, room_id: &str) {
        let update = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.rooms.remove(room_id);
            Self::take_update_snapshot_locked(&mut inner)
        };
        let frame = self.encode_update_snapshot(update);
        self.broadcast_frame(&frame);
    }

    pub(super) fn push_chat(
        &self,
        user: &str,
        raw_text: &str,
    ) -> Result<ChatMessage, &'static str> {
        let clean: String = raw_text
            .chars()
            .filter(|c| !c.is_control() || *c == ' ')
            .collect();
        let trimmed = clean.trim();
        let len = trimmed.chars().count();
        if len == 0 {
            return Err("Message cannot be empty.");
        }
        if len > MAX_CHAT_CHARS {
            return Err("Message is too long (max 300 characters).");
        }
        let now_inst = Instant::now();
        let msg = {
            let mut inner = self.inner.lock().map_err(|_| "Lobby lock error.")?;
            if let Some(&last) = inner.chat_last.get(user) {
                if now_inst.duration_since(last) < CHAT_COOLDOWN {
                    return Err("Please wait before sending another message.");
                }
            }
            inner.chat_last.insert(user.to_owned(), now_inst);
            let seq = inner.next_chat_seq;
            inner.next_chat_seq += 1;
            let msg = ChatMessage {
                seq,
                user: user.to_owned(),
                text: trimmed.to_owned(),
                timestamp_epoch: unix_now(),
            };
            if inner.chat.len() >= MAX_CHAT_HISTORY {
                inner.chat.pop_front();
            }
            inner.chat.push_back(msg.clone());
            msg
        };
        let payload = serde_json::json!({ "type": "chat", "message": msg }).to_string();
        let frame = Arc::from(crate::web::ws::encode_text(&payload));
        self.broadcast_frame(&frame);
        Ok(msg)
    }

    pub(super) fn record_morgue(&self, entry: MorgueEntry) {
        let (bytes, update) = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if inner.morgue.len() >= MAX_MORGUE_HISTORY {
                inner.morgue.pop_back();
            }
            inner.morgue.push_front(entry);
            let bytes = serde_json::to_vec_pretty(&inner.morgue).ok();
            let update = Self::take_update_snapshot_locked(&mut inner);
            (bytes, update)
        };
        if let Some(bytes) = bytes {
            let _ = write_atomic_private(&self.morgue_path, &bytes);
        }
        let frame = self.encode_update_snapshot(update);
        self.broadcast_frame(&frame);
    }

    pub(super) fn scan_user_saves(&self, canonical_user: &str) -> Vec<UserSaveInfo> {
        let active_mode = self.active_room_for(canonical_user).map(|(_, m)| m);
        let mut out = Vec::with_capacity(GameMode::ALL.len());
        for mode in GameMode::ALL {
            let dir = self.save_dir(canonical_user, mode);
            let mut latest: Option<SystemTime> = None;
            for name in ["campaign.json", "autosave.json"] {
                if let Ok(meta) = fs::metadata(dir.join(name)) {
                    if meta.is_file() && meta.len() > 0 {
                        if let Ok(mt) = meta.modified() {
                            latest = match latest {
                                Some(cur) if cur >= mt => Some(cur),
                                _ => Some(mt),
                            };
                        } else if latest.is_none() {
                            latest = Some(UNIX_EPOCH);
                        }
                    }
                }
            }
            let updated_epoch =
                latest.map(|t| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
            out.push(UserSaveInfo {
                mode,
                has_save: latest.is_some(),
                updated_epoch,
                active: active_mode == Some(mode),
            });
        }
        out
    }

    fn take_update_snapshot_locked(inner: &mut Inner) -> UpdateSnapshot {
        inner.dirty_broadcast = false;
        inner.last_broadcast = Some(Instant::now());
        UpdateSnapshot {
            connected_users: inner.connected_users,
            rooms: inner.rooms.values().map(|r| r.summary.clone()).collect(),
            morgue: inner.morgue.iter().cloned().collect(),
        }
    }

    fn encode_update_snapshot(&self, snap: UpdateSnapshot) -> Arc<[u8]> {
        let payload = serde_json::json!({
            "type": "update",
            "connected_users": snap.connected_users,
            "max_users": self.max_users,
            "motd": self.motd,
            "rooms": snap.rooms,
            "morgue": snap.morgue,
        })
        .to_string();
        Arc::from(crate::web::ws::encode_text(&payload))
    }

    fn broadcast_frame(&self, frame: &Arc<[u8]>) {
        self.broadcast_frame_except(frame, None);
    }

    fn broadcast_frame_except(&self, frame: &Arc<[u8]>, exclude_id: Option<u64>) {
        let targets: Vec<(u64, SyncSender<Outbound>)> = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            inner
                .subscribers
                .iter()
                .filter(|(&id, _)| exclude_id != Some(id))
                .map(|(&id, s)| (id, s.out_tx.clone()))
                .collect()
        };
        let mut stale = Vec::new();
        for (id, tx) in targets {
            match tx.try_send(Outbound::Frame(Arc::clone(frame))) {
                Ok(()) | Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => stale.push(id),
            }
        }
        if !stale.is_empty() {
            if let Ok(mut inner) = self.inner.lock() {
                for id in stale {
                    inner.subscribers.remove(&id);
                }
            }
        }
    }

    pub(super) fn disconnect_all_subscribers(&self) {
        let txs: Vec<SyncSender<Outbound>> = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            std::mem::take(&mut inner.subscribers)
                .into_values()
                .map(|s| s.out_tx)
                .collect()
        };
        for tx in txs {
            let _ = tx.try_send(Outbound::Close(1000, "closing"));
        }
    }

    pub(super) fn notify_all_rooms_shutdown(&self) {
        let senders: Vec<SyncSender<RoomEvent>> = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            inner.rooms.values().map(|r| r.tx.clone()).collect()
        };
        for tx in senders {
            let _ = tx.try_send(RoomEvent::Shutdown);
        }
    }
}
