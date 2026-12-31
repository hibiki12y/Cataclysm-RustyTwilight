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
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::Serialize;

use super::{
    auth::{set_mode, unix_now, write_atomic_private},
    room::RoomEvent,
    worlds::WorldLabel,
};
use crate::{
    view::creation::{Label, RunInfo, Survivor},
    web::Outbound,
};

/// Default concurrent WebSocket user capacity for `crt --lobby` (DCSS-style).
pub(crate) const DEFAULT_MAX_USERS: usize = 32;
/// Hard ceiling on `--max-users`.
pub(crate) const MAX_LOBBY_USERS: usize = 32;
/// Upper bound on concurrent HTTP/WS sockets (leaves headroom for static assets
/// and API calls while all 32 persistent user sockets are active).
pub(super) const MAX_HTTP_CONNS: usize = 192;
/// Chat messages retained in memory for newly opened lobby tabs.
pub(super) const MAX_CHAT_HISTORY: usize = 100;
/// Recent ended/saved runs retained in `runs.json`.
pub(super) const MAX_MORGUE_HISTORY: usize = 50;
/// Maximum chat message length in Unicode scalar values.
pub(super) const MAX_CHAT_CHARS: usize = 300;
/// Minimum interval between chat messages from the same account.
const CHAT_COOLDOWN: Duration = Duration::from_millis(800);
/// Idle duration without an attached player before a room flushes and exits.
pub(super) const ROOM_IDLE_REAP: Duration = Duration::from_secs(300);
/// Minimum interval between coalesced non-urgent `/ws/lobby` summary broadcasts.
pub(super) const LOBBY_BROADCAST_INTERVAL: Duration = Duration::from_millis(250);

/// A server-issued, path-safe save key. A character's display name is never
/// used for a path, and selecting another user's key cannot cross accounts.
pub(super) fn valid_save_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The tutorial of a player has a room of its own beside the campaign. The
/// sign is in no account name.
const TUTORIAL: &str = "~tutorial";
/// Each player has one game of the tutorial, so it needs no key of its own.
pub(super) const TUTORIAL_SAVE: &str = "0000000000000000";

pub(super) fn tutorial_room(user: &str) -> String {
    format!("{user}{TUTORIAL}")
}

/// The player of a tutorial room.
pub(super) fn tutorial_player(room: &str) -> Option<&str> {
    room.strip_suffix(TUTORIAL)
}

#[derive(Serialize)]
pub(super) struct ActiveRoom {
    pub room_id: String,
    pub save_id: String,
    pub survivor: Survivor,
}

/// Public summary of a running room (never exposes RNG seeds or disk paths).
#[derive(Clone, Debug, Serialize)]
pub(super) struct RoomSummary {
    pub room_id: String,
    pub player: String,
    pub survivor: Survivor,
    #[serde(flatten)]
    pub run: RunInfo,
    pub spectators: usize,
    pub player_connected: bool,
    pub idle_secs: u64,
    pub started_epoch: u64,
}

/// Per-user save metadata returned for lobby launch buttons.
#[derive(Clone, Debug, Serialize)]
pub(super) struct UserSaveInfo {
    pub save_id: String,
    pub survivor: Survivor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<WorldLabel>,
    pub updated_epoch: u64,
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
    pub survivor: Survivor,
    pub outcome: String,
    pub turns: u64,
    pub place: Label,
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
    pub save_id: String,
    pub summary: RoomSummary,
    pub tx: SyncSender<RoomEvent>,
    pub player_connected: Arc<AtomicBool>,
    pub default_locale_id: &'static str,
}

/// Reserve the account and its room capacity before building a world. A
/// second tab must not load a stale checkpoint while the first is starting.
/// The room becomes visible only after its save storage is ready.
pub(super) struct RoomLease {
    lobby: Arc<LobbyState>,
    user: String,
}

impl RoomLease {
    pub(super) fn publish(&self, handle: RoomHandle) {
        let update = {
            let mut inner = self.lobby.inner.lock().expect("lobby lock");
            assert_eq!(self.user, handle.room_id);
            assert!(inner.starting.remove(&self.user));
            inner.rooms.insert(self.user.clone(), handle);
            LobbyState::take_update_snapshot_locked(&mut inner)
        };
        let frame = self.lobby.encode_update_snapshot(update);
        self.lobby.broadcast_frame(&frame);
    }
}

impl Drop for RoomLease {
    fn drop(&mut self) {
        let update = {
            let Ok(mut inner) = self.lobby.inner.lock() else {
                return;
            };
            if inner.starting.remove(&self.user) {
                return;
            }
            inner.rooms.remove(&self.user);
            LobbyState::take_update_snapshot_locked(&mut inner)
        };
        let frame = self.lobby.encode_update_snapshot(update);
        self.lobby.broadcast_frame(&frame);
    }
}

struct UpdateSnapshot {
    connected_users: usize,
    rooms: Vec<RoomSummary>,
    morgue: Vec<MorgueEntry>,
}

struct Inner {
    connected_users: usize,
    starting: BTreeSet<String>,
    rooms: BTreeMap<String, RoomHandle>,
    subscribers: BTreeMap<u64, LobbySubscriber>,
    next_sub_id: u64,
    chat: VecDeque<ChatMessage>,
    next_chat_seq: u64,
    chat_last: BTreeMap<String, Instant>,
    morgue: VecDeque<MorgueEntry>,
    last_broadcast: Option<Instant>,
    dirty_broadcast: bool,
}

impl Inner {
    /// The games that the lobby shows. Nobody watches a learner.
    fn public(&self) -> impl Iterator<Item = &RoomSummary> {
        let rooms = self.rooms.values().map(|room| &room.summary);
        rooms.filter(|room| tutorial_player(&room.room_id).is_none())
    }

    /// Resolve a player's save and its room under the same lock. A delayed
    /// browser tab must never be redirected to the account's next survivor.
    fn room(&self, id: &str, save_id: Option<&str>) -> Option<&RoomHandle> {
        self.rooms
            .get(id)
            .filter(|room| save_id.map_or(true, |save| room.save_id == save))
    }
}

/// Central synchronized state shared across all HTTP threads, lobby WS
/// subscribers, and game room threads.
pub(super) struct LobbyState {
    pub max_users: usize,
    pub lobby_dir: PathBuf,
    pub motd: String,
    morgue_path: PathBuf,
    morgue_writer: Mutex<()>,
    inner: Mutex<Inner>,
}

impl LobbyState {
    pub(super) fn new(lobby_dir: PathBuf, max_users: usize, motd: String) -> Self {
        let _ = fs::create_dir_all(&lobby_dir);
        set_mode(&lobby_dir, 0o700);
        let saves_root = lobby_dir.join("saves");
        let _ = fs::create_dir_all(&saves_root);
        set_mode(&saves_root, 0o700);
        let morgue_path = lobby_dir.join("runs.json");
        let morgue: VecDeque<MorgueEntry> = fs::read(&morgue_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            max_users: max_users.clamp(1, MAX_LOBBY_USERS),
            lobby_dir,
            motd,
            morgue_path,
            morgue_writer: Mutex::new(()),
            inner: Mutex::new(Inner {
                connected_users: 0,
                starting: BTreeSet::new(),
                rooms: BTreeMap::new(),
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

    /// Where the tutorial of a player is kept inside their save folder, under
    /// a fixed non-hex name so [`Self::scan_user_saves`] never lists it or
    /// counts it toward a guest's 4-save limit, and a guest's temporary folder
    /// cleans it up automatically on expiry.
    pub(super) fn tutorial_save_dir(&self, user: &str) -> PathBuf {
        self.user_saves(user).join("tutorial")
    }

    pub(super) fn user_saves(&self, canonical_user: &str) -> PathBuf {
        self.lobby_dir.join("saves").join(canonical_user)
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
            let rooms: Vec<&RoomSummary> = inner.public().collect();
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
        let rooms: Vec<RoomSummary> = inner.public().cloned().collect();
        let specs: usize = rooms.iter().map(|r| r.spectators).sum();
        (inner.connected_users, rooms.len(), specs, rooms)
    }

    pub(super) fn room_sender(
        &self,
        room_id: &str,
        save_id: Option<&str>,
    ) -> Option<SyncSender<RoomEvent>> {
        let inner = self.inner.lock().ok()?;
        Some(inner.room(room_id, save_id)?.tx.clone())
    }

    pub(super) fn room_status(
        &self,
        room_id: &str,
        save_id: Option<&str>,
    ) -> Option<serde_json::Value> {
        let inner = self.inner.lock().ok()?;
        let r = inner.room(room_id, save_id)?;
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

    pub(super) fn active_room_for(&self, canonical_user: &str) -> Option<ActiveRoom> {
        let inner = self.inner.lock().ok()?;
        inner.rooms.get(canonical_user).map(|r| ActiveRoom {
            room_id: r.room_id.clone(),
            save_id: r.save_id.clone(),
            survivor: r.summary.survivor.clone(),
        })
    }

    pub(super) fn reserve_room(self: &Arc<Self>, user: &str) -> Result<RoomLease, &'static str> {
        let mut inner = self.inner.lock().map_err(|_| "offline")?;
        if inner.rooms.contains_key(user) || inner.starting.contains(user) {
            return Err("room_active");
        }
        if inner.rooms.len() + inner.starting.len() >= self.max_users {
            return Err("lobby_full");
        }
        // Learners never take the last places of those who have a campaign.
        let rooms = inner.rooms.keys().chain(&inner.starting);
        let learners = rooms.filter(|id| tutorial_player(id).is_some()).count();
        if tutorial_player(user).is_some() && learners >= self.max_users.div_ceil(2) {
            return Err("lobby_full");
        }
        inner.starting.insert(user.to_owned());
        Ok(RoomLease {
            lobby: Arc::clone(self),
            user: user.to_owned(),
        })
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
        // Order concurrent exits through the rename, without holding the
        // main lobby lock during disk I/O. An older snapshot must not win.
        let _writer = self.morgue_writer.lock().unwrap_or_else(|e| e.into_inner());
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
            if let Err(err) = write_atomic_private(&self.morgue_path, &bytes) {
                eprintln!("crt --lobby could not save recent runs: {err:#}");
            }
        }
        let frame = self.encode_update_snapshot(update);
        self.broadcast_frame(&frame);
    }

    /// Non-16-hex entries (such as `tutorial/` or `*.recovery.json` quarantine
    /// sidecars) are ignored so guest 4-save limits are never affected.
    pub(super) fn scan_user_saves(&self, canonical_user: &str) -> Vec<UserSaveInfo> {
        let Ok(entries) = fs::read_dir(self.user_saves(canonical_user)) else {
            return Vec::new();
        };
        let mut saves = entries
            .flatten()
            .filter_map(|entry| {
                let save_id = entry.file_name().into_string().ok()?;
                if !valid_save_id(&save_id) || !entry.file_type().ok()?.is_dir() {
                    return None;
                }
                let dir = entry.path();
                let (_, modified) = super::room::latest_save(&dir)?;
                let survivor = super::room::read_survivor(&dir).ok()?;
                let updated_epoch = modified
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                Some((
                    modified,
                    UserSaveInfo {
                        save_id,
                        survivor,
                        world: WorldLabel::read(&dir),
                        updated_epoch,
                    },
                ))
            })
            .collect::<Vec<_>>();
        saves.sort_by(|(ta, a), (tb, b)| tb.cmp(ta).then_with(|| a.save_id.cmp(&b.save_id)));
        saves.into_iter().map(|(_, save)| save).collect()
    }

    fn take_update_snapshot_locked(inner: &mut Inner) -> UpdateSnapshot {
        inner.dirty_broadcast = false;
        inner.last_broadcast = Some(Instant::now());
        UpdateSnapshot {
            connected_users: inner.connected_users,
            rooms: inner.public().cloned().collect(),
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
