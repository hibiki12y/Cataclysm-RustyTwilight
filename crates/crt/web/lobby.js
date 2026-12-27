/**
 * DCSS WebTiles-inspired multi-user lobby controller (`lobby.html`).
 *
 * Uses safe DOM construction exclusively (`createElement` + `textContent`).
 * Supports guest live spectating, account register/login/logout, per-mode save
 * resume/fresh launch, live 32-user capacity bar, lobby chat, and morgue feed.
 */

import {
  DEFAULT_MAX_USERS,
  filterRooms,
  formatCapacity,
  formatClockTime,
  formatIdle,
  formatModeLabel,
  formatPhase,
  GAME_MODES,
  parseLobbyMessage,
  sortRooms,
  validateUsernameClient,
} from './lobby-protocol.js';

const LANG_KEY = 'crt_lobby_lang';

function readStoredLang() {
  try {
    const val = window.localStorage.getItem(LANG_KEY);
    return val === 'en' ? 'en' : 'ko';
  } catch {
    return 'ko';
  }
}

function storeLang(lang) {
  try {
    window.localStorage.setItem(LANG_KEY, lang);
  } catch {
    // Ignore storage restriction errors.
  }
}

const els = {
  brandSub: document.getElementById('brand-sub'),
  versionBadge: document.getElementById('version-badge'),
  capacityLabel: document.getElementById('capacity-label'),
  roomsMeta: document.getElementById('rooms-meta'),
  capacityFill: document.getElementById('capacity-fill'),
  connBadge: document.getElementById('conn-badge'),
  langToggle: document.getElementById('lang-toggle'),
  userPill: document.getElementById('user-pill'),
  btnLogout: document.getElementById('btn-logout'),
  motdText: document.getElementById('motd-text'),
  fullWarning: document.getElementById('full-warning'),
  authCard: document.getElementById('auth-card'),
  guestGuide: document.getElementById('guest-guide'),
  guestTitle: document.getElementById('guest-title'),
  guestNotice: document.getElementById('guest-notice'),
  guestResume: document.getElementById('guest-resume'),
  guestClear: document.getElementById('guest-clear'),
  guestShared: document.getElementById('guest-shared'),
  chatCard: document.getElementById('chat-card'),
  authTitle: document.getElementById('auth-title'),
  tabLogin: document.getElementById('tab-login'),
  tabRegister: document.getElementById('tab-register'),
  labelUsername: document.getElementById('label-username'),
  inputUsername: /** @type {HTMLInputElement} */ (document.getElementById('input-username')),
  labelPassword: document.getElementById('label-password'),
  inputPassword: /** @type {HTMLInputElement} */ (document.getElementById('input-password')),
  authError: document.getElementById('auth-error'),
  btnAuthSubmit: document.getElementById('btn-auth-submit'),
  authHint: document.getElementById('auth-hint'),
  resumeCard: document.getElementById('resume-card'),
  resumeTitle: document.getElementById('resume-title'),
  resumeInfo: document.getElementById('resume-info'),
  btnResumeRoom: document.getElementById('btn-resume-room'),
  playTitle: document.getElementById('play-title'),
  playUserHint: document.getElementById('play-user-hint'),
  modeList: document.getElementById('mode-list'),
  labelSeed: document.getElementById('label-seed'),
  inputSeed: /** @type {HTMLInputElement} */ (document.getElementById('input-seed')),
  chkFresh: /** @type {HTMLInputElement} */ (document.getElementById('chk-fresh')),
  labelFresh: document.getElementById('label-fresh'),
  playError: document.getElementById('play-error'),
  freshConfirm: document.getElementById('fresh-confirm'),
  freshConfirmText: document.getElementById('fresh-confirm-text'),
  btnFreshYes: document.getElementById('btn-fresh-yes'),
  btnFreshNo: document.getElementById('btn-fresh-no'),
  gamesTitle: document.getElementById('games-title'),
  gamesCount: document.getElementById('games-count'),
  filterInput: /** @type {HTMLInputElement} */ (document.getElementById('filter-input')),
  thPlayer: document.getElementById('th-player'),
  thMode: document.getElementById('th-mode'),
  thStatus: document.getElementById('th-status'),
  thProgress: document.getElementById('th-progress'),
  thPlace: document.getElementById('th-place'),
  thWatch: document.getElementById('th-watch'),
  thIdle: document.getElementById('th-idle'),
  thAction: document.getElementById('th-action'),
  gamesTbody: document.getElementById('games-tbody'),
  gamesEmpty: document.getElementById('games-empty'),
  chatTitle: document.getElementById('chat-title'),
  chatHint: document.getElementById('chat-hint'),
  chatLog: document.getElementById('chat-log'),
  chatInput: /** @type {HTMLInputElement} */ (document.getElementById('chat-input')),
  btnChatSend: /** @type {HTMLButtonElement} */ (document.getElementById('btn-chat-send')),
  chatError: document.getElementById('chat-error'),
  morgueTitle: document.getElementById('morgue-title'),
  morgueLog: document.getElementById('morgue-log'),
  morgueEmpty: document.getElementById('morgue-empty'),
};

let lang = readStoredLang();
/** @type {'login' | 'register'} */
let authMode = 'login';
/** @type {{ id: string, name: string } | null} */
let currentUser = null;
let statusReady = false;
let guestMinutes = 0;
let launching = false;
let accountChange = 0;
/** @type {{ room_id: string, mode: string } | null} */
let activeRoom = null;
let connectedUsers = 0;
let maxUsers = DEFAULT_MAX_USERS;
let motd = '';
/** @type {Array<Record<string, any>>} */
let rooms = [];
/** @type {Array<Record<string, any>>} */
let saves = [];
/** @type {Array<Record<string, any>>} */
let chatMessages = [];
/** @type {Array<Record<string, any>>} */
let morgueEntries = [];
/** @type {WebSocket | null} */
let lobbyWs = null;
let wsConnected = false;
/** @type {number | null} */
let reconnectTimer = null;
let reconnectAttempts = 0;
/** @type {string | null} */
let pendingFreshMode = null;

function tr(ko, en) {
  return lang === 'ko' ? ko : en;
}

function setBanner(el, text) {
  if (!text) {
    el.hidden = true;
    el.textContent = '';
    return;
  }
  el.textContent = text;
  el.hidden = false;
}

function clearElement(node) {
  while (node.firstChild) {
    node.removeChild(node.firstChild);
  }
}

function renderStaticText() {
  document.documentElement.lang = lang;
  els.langToggle.textContent = lang === 'ko' ? 'EN' : 'KO';
  els.btnLogout.textContent = guestMinutes
    ? tr('임시 저장 삭제', 'Delete temporary saves')
    : tr('로그아웃', 'Logout');
  els.guestTitle.textContent = tr('임시 저장 안내', 'TEMPORARY SAVES');
  els.guestNotice.textContent = tr(
    `원하는 모드를 눌러 바로 시작하세요. 연결 종료 후 ${guestMinutes}분 동안 이 브라우저에서 이어할 수 있습니다.`,
    `Choose a mode to play now. Return in this browser within ${guestMinutes} minutes of disconnecting.`,
  );
  els.guestResume.textContent = tr(
    '회원 가입은 필요 없습니다. 이 브라우저의 쿠키로 내 게임을 찾습니다.',
    'No account needed. A cookie in this browser identifies your game.',
  );
  els.guestClear.textContent = tr(
    `플레이 연결이 끊긴 뒤 ${guestMinutes}분이 지나거나 서버가 재시작되면 저장이 삭제됩니다. 쿠키를 지우면 다시 접근할 수 없습니다.`,
    `Saves are deleted ${guestMinutes} minutes after disconnecting or on server restart. Clearing cookies loses access.`,
  );
  els.guestShared.textContent = tr(
    '공용 기기에서는 플레이를 마친 뒤 상단의 ‘임시 저장 삭제’를 눌러 주세요.',
    'On a shared device, choose “Delete temporary saves” at the top when you finish.',
  );
  els.authTitle.textContent = tr('계정 입장', 'ACCOUNT');
  els.tabLogin.textContent = tr('로그인', 'Sign in');
  els.tabRegister.textContent = tr('가입', 'Register');
  els.labelUsername.textContent = tr('아이디 (영문·숫자 2~24자)', 'Username (2-24 ASCII chars)');
  els.labelPassword.textContent = tr('비밀번호 (4자 이상)', 'Password (4+ chars)');
  els.btnAuthSubmit.textContent =
    authMode === 'login' ? tr('로그인', 'Sign in') : tr('계정 생성', 'Create account');
  els.authHint.textContent = tr(
    '게스트 상태에서도 진행 중인 게임을 실시간 관전하고 채팅을 볼 수 있습니다.',
    'Guests can watch live games and read lobby chat without signing in.',
  );
  els.resumeTitle.textContent = tr('진행 중인 내 게임', 'YOUR ACTIVE GAME');
  els.btnResumeRoom.textContent = tr('게임으로 복귀', 'Resume game');
  els.playTitle.textContent = tr('게임 시작 · PLAY NOW', 'PLAY NOW');
  els.labelSeed.textContent = tr('시드 (선택, 새 게임용 숫자)', 'Seed (optional integer)');
  els.labelFresh.textContent = tr('기존 저장 삭제 후 새 게임', 'Erase save & start fresh');
  els.btnFreshYes.textContent = tr('확인', 'Confirm');
  els.btnFreshNo.textContent = tr('취소', 'Cancel');
  els.gamesTitle.textContent = tr('현재 플레이 중 · NOW PLAYING', 'NOW PLAYING');
  els.filterInput.placeholder = tr('플레이어 / 모드 / 위치 검색', 'Filter player / mode / place');
  els.thPlayer.textContent = tr('플레이어', 'Player');
  els.thMode.textContent = tr('모드', 'Mode');
  els.thStatus.textContent = tr('HP / 상태', 'HP / Status');
  els.thProgress.textContent = tr('일차 · 턴', 'Day · Turns');
  els.thPlace.textContent = tr('위치', 'Place');
  els.thWatch.textContent = tr('관전', 'Watch');
  els.thIdle.textContent = tr('활동', 'Idle');
  els.thAction.textContent = tr('입장', 'Join');
  els.chatTitle.textContent = tr('로비 채팅 · LOBBY CHAT', 'LOBBY CHAT');
  els.morgueTitle.textContent = tr('최근 기록 · RECENT RUNS', 'RECENT RUNS');
  els.morgueEmpty.textContent = tr('아직 기록이 없습니다.', 'No recent runs yet.');
}

function renderHeader() {
  els.capacityLabel.textContent = formatCapacity(connectedUsers, maxUsers, lang);
  const totalSpecs = rooms.reduce((acc, r) => acc + (Number(r.spectators) || 0), 0);
  els.roomsMeta.textContent = tr(
    `방 ${rooms.length} · 관전 ${totalSpecs}`,
    `${rooms.length} rooms · ${totalSpecs} watching`,
  );
  const pct = Math.min(100, Math.round((connectedUsers / Math.max(1, maxUsers)) * 100));
  els.capacityFill.style.width = `${pct}%`;
  els.capacityFill.classList.toggle('warn', pct >= 75 && pct < 100);
  els.capacityFill.classList.toggle('full', connectedUsers >= maxUsers);

  els.connBadge.textContent = wsConnected ? tr('실시간', 'LIVE') : tr('연결 중', 'CONNECTING');
  els.connBadge.className = wsConnected ? 'badge badge-live' : 'badge badge-idle';

  const watchNotice = tr(
    '누구나 진행 중인 게임을 관전할 수 있습니다. 게임은 본인만 조작할 수 있습니다.',
    'Anyone can watch your game. Only you can control it.',
  );
  els.motdText.textContent = guestMinutes
    ? [watchNotice, motd].filter(Boolean).join(' · ')
    : motd || tr(
      `Cataclysm: Rusty Twilight 다중 접속 로비 — 최대 ${maxUsers}명 동시 접속 지원`,
      `Cataclysm: Rusty Twilight WebTiles Lobby — up to ${maxUsers} concurrent users`,
    );
  if (connectedUsers >= maxUsers) {
    setBanner(
      els.fullWarning,
      tr(
        `정원 가득 참 (${connectedUsers}/${maxUsers}) — 빈 자리가 나면 접속됩니다`,
        `Server full (${connectedUsers}/${maxUsers}) — waiting for open slot`,
      ),
    );
  } else {
    setBanner(els.fullWarning, '');
  }

  els.guestGuide.hidden = !guestMinutes;
  els.guestNotice.hidden = !guestMinutes;
  els.chatCard.hidden = !statusReady || Boolean(guestMinutes);
  els.authCard.hidden = !statusReady || Boolean(guestMinutes) || Boolean(currentUser);
  if (currentUser) {
    els.userPill.hidden = false;
    els.userPill.textContent = currentUser.name;
    els.btnLogout.hidden = false;
    els.playUserHint.textContent = currentUser.name;
    els.chatInput.disabled = !wsConnected || Boolean(guestMinutes);
    els.btnChatSend.disabled = !wsConnected || Boolean(guestMinutes);
    els.chatInput.placeholder = tr('메시지를 입력하고 Enter…', 'Type a message and press Enter…');
    els.chatHint.textContent = currentUser.name;
  } else {
    els.userPill.hidden = true;
    els.btnLogout.hidden = true;
    els.playUserHint.textContent = guestMinutes
      ? tr('가입 없이 플레이', 'No sign-up')
      : statusReady ? tr('로그인 필요', 'Sign in first') : '';
    els.chatInput.disabled = true;
    els.btnChatSend.disabled = true;
    els.chatInput.placeholder = tr('로그인 후 채팅할 수 있습니다.', 'Sign in to chat.');
    els.chatHint.textContent = tr('읽기 전용', 'Read-only');
  }
}

function renderResumeCard() {
  if (!currentUser || !activeRoom) {
    els.resumeCard.hidden = true;
    return;
  }
  els.resumeCard.hidden = false;
  els.resumeInfo.textContent = `${formatModeLabel(activeRoom.mode, lang)} · /play?room=${activeRoom.room_id}`;
}

function renderModes() {
  clearElement(els.modeList);
  const saveMap = new Map(saves.map((s) => [s.mode, s]));
  for (const mode of GAME_MODES) {
    const info = saveMap.get(mode.id);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'mode-item';
    btn.disabled = launching || (!currentUser && !guestMinutes);

    const head = document.createElement('div');
    head.className = 'mode-head';

    const title = document.createElement('span');
    title.className = 'mode-title';
    const key = document.createElement('span');
    key.className = 'mode-key';
    key.textContent = `${mode.keyHint})`;
    title.appendChild(key);
    title.appendChild(document.createTextNode(tr(mode.labelKo, mode.labelEn)));

    const badge = document.createElement('span');
    if (info?.active) {
      badge.className = 'badge badge-live';
      badge.textContent = tr('실행 중', 'ACTIVE');
    } else if (info?.has_save) {
      badge.className = 'badge badge-idle';
      badge.textContent = tr('이어하기', 'RESUME');
    } else {
      badge.className = 'badge badge-dim';
      badge.textContent = tr('새 게임', 'NEW');
    }

    head.appendChild(title);
    head.appendChild(badge);

    const desc = document.createElement('div');
    desc.className = 'mode-desc';
    desc.textContent = guestMinutes && mode.id === 'campaign'
      ? tr('황혼 계곡과 다층 구조물에서 시작하는 표준 캠페인', 'Standard multi-floor Dusk Valley campaign')
      : tr(mode.descKo, mode.descEn);

    btn.appendChild(head);
    btn.appendChild(desc);
    btn.addEventListener('click', () => onSelectMode(mode.id));
    els.modeList.appendChild(btn);
  }
}

function renderRooms() {
  const sorted = sortRooms(rooms, currentUser?.id ?? null);
  const filtered = filterRooms(sorted, els.filterInput.value, lang);
  els.gamesCount.textContent = String(rooms.length);
  clearElement(els.gamesTbody);
  els.gamesEmpty.hidden = filtered.length > 0;
  if (filtered.length === 0 && rooms.length > 0) {
    els.gamesEmpty.textContent = tr('검색 조건에 맞는 방이 없습니다.', 'No matching rooms.');
  } else if (!statusReady) {
    els.gamesEmpty.textContent = tr('로비에 연결하고 있습니다.', 'Connecting to the lobby.');
  } else if (filtered.length === 0) {
    els.gamesEmpty.textContent = guestMinutes
      ? tr('아직 진행 중인 게임이 없습니다. 모드를 골라 시작하세요.', 'No active games yet. Choose a mode to start.')
      : tr(
        '현재 진행 중인 게임이 없습니다. 로그인 후 왼쪽에서 새 게임을 시작하세요.',
        'No games currently running. Sign in on the left to start a run.',
      );
  }

  for (const room of filtered) {
    const row = document.createElement('tr');
    const isSelf = currentUser !== null && room.room_id === currentUser.id;
    if (isSelf) row.className = 'is-self';

    const tdPlayer = document.createElement('td');
    tdPlayer.className = 'mono';
    tdPlayer.textContent = isSelf ? `${room.player} ★` : String(room.player ?? room.room_id);
    row.appendChild(tdPlayer);

    const tdMode = document.createElement('td');
    tdMode.textContent = formatModeLabel(room.mode, lang);
    row.appendChild(tdMode);

    const tdStatus = document.createElement('td');
    const hpVal = Number(room.hp) || 0;
    const hpMax = Math.max(1, Number(room.max_hp) || 1);
    const ratio = hpVal / hpMax;
    const hpSpan = document.createElement('span');
    hpSpan.className = `mono ${ratio >= 0.7 ? 'hp-good' : ratio >= 0.35 ? 'hp-warn' : 'hp-low'}`;
    hpSpan.textContent = `${hpVal}/${Number(room.max_hp) || 0}`;
    tdStatus.appendChild(hpSpan);
    tdStatus.appendChild(document.createTextNode(` · ${formatPhase(room.phase, lang)}`));
    row.appendChild(tdStatus);

    const tdProg = document.createElement('td');
    tdProg.className = 'mono';
    tdProg.textContent = tr(
      `D${room.day ?? 1} ${room.clock ?? '—'} · ${room.turns ?? 0}턴`,
      `D${room.day ?? 1} ${room.clock ?? '—'} · T${room.turns ?? 0}`,
    );
    row.appendChild(tdProg);

    const tdPlace = document.createElement('td');
    tdPlace.className = 'mono';
    tdPlace.textContent = String(room.place ?? '—');
    row.appendChild(tdPlace);

    const tdWatch = document.createElement('td');
    tdWatch.className = 'mono';
    tdWatch.textContent = String(Number(room.spectators) || 0);
    row.appendChild(tdWatch);

    const tdIdle = document.createElement('td');
    const badge = document.createElement('span');
    badge.className = room.player_connected ? 'badge badge-live' : 'badge badge-idle';
    badge.textContent = formatIdle(room.idle_secs, Boolean(room.player_connected), lang);
    tdIdle.appendChild(badge);
    row.appendChild(tdIdle);

    const tdAction = document.createElement('td');
    if (isSelf) {
      const btnPlay = document.createElement('button');
      btnPlay.type = 'button';
      btnPlay.className = 'btn btn-accent btn-sm';
      btnPlay.textContent = tr('복귀', 'Play');
      btnPlay.addEventListener('click', () => {
        navigateTo(`/play?room=${encodeURIComponent(room.room_id)}&role=player`);
      });
      tdAction.appendChild(btnPlay);
    }
    const btnWatch = document.createElement('button');
    btnWatch.type = 'button';
    btnWatch.className = 'btn btn-sm';
    btnWatch.textContent = tr('관전', 'Watch');
    btnWatch.addEventListener('click', () => {
      navigateTo(`/play?room=${encodeURIComponent(room.room_id)}&role=watch`);
    });
    tdAction.appendChild(document.createTextNode(isSelf ? ' ' : ''));
    tdAction.appendChild(btnWatch);
    row.appendChild(tdAction);

    els.gamesTbody.appendChild(row);
  }
}

function renderChat() {
  clearElement(els.chatLog);
  for (const m of chatMessages) {
    const li = document.createElement('li');
    li.className = 'chat-entry';
    const time = document.createElement('span');
    time.className = 'chat-time mono';
    time.textContent = formatClockTime(Number(m.timestamp_epoch));
    const user = document.createElement('span');
    user.className = 'chat-user mono';
    user.textContent = `${String(m.user ?? '')}:`;
    const text = document.createElement('span');
    text.textContent = String(m.text ?? '');
    li.appendChild(time);
    li.appendChild(user);
    li.appendChild(text);
    els.chatLog.appendChild(li);
  }
  els.chatLog.scrollTop = els.chatLog.scrollHeight;
}

function renderMorgue() {
  clearElement(els.morgueLog);
  els.morgueEmpty.hidden = morgueEntries.length > 0;
  for (const entry of morgueEntries) {
    const li = document.createElement('li');
    li.className = 'morgue-entry';

    const left = document.createElement('span');
    left.className = 'mono';
    left.textContent = `${entry.player} · ${formatModeLabel(entry.mode, lang)}`;

    const right = document.createElement('span');
    const outClass =
      entry.outcome === 'dead'
        ? 'morgue-outcome-dead'
        : entry.outcome === 'victory'
          ? 'morgue-outcome-victory'
          : 'morgue-outcome-saved';
    right.className = `mono ${outClass}`;
    right.textContent = `${formatPhase(entry.outcome, lang)} · T${entry.turns ?? 0}`;

    li.appendChild(left);
    li.appendChild(right);
    els.morgueLog.appendChild(li);
  }
}

function renderAll() {
  renderStaticText();
  renderHeader();
  renderResumeCard();
  renderModes();
  renderRooms();
  renderChat();
  renderMorgue();
}

async function fetchStatus() {
  const revision = accountChange;
  try {
    const res = await fetch('/api/lobby/status', {
      cache: 'no-store',
      credentials: 'same-origin',
      redirect: 'error',
    });
    if (!res.ok) return;
    const data = await res.json();
    if (revision !== accountChange) return;
    statusReady = true;
    guestMinutes = Number.isFinite(data.guest_idle_seconds) && data.guest_idle_seconds > 0
      ? Math.ceil(data.guest_idle_seconds / 60) : 0;
    if (typeof data.version === 'string') {
      els.versionBadge.textContent = `v${data.version}`;
    }
    connectedUsers = Number(data.connected_users) || 0;
    maxUsers = Number(data.max_users) || DEFAULT_MAX_USERS;
    motd = typeof data.motd === 'string' ? data.motd : '';
    currentUser = data.user && typeof data.user.id === 'string' ? data.user : null;
    activeRoom = data.active_room && typeof data.active_room.room_id === 'string' ? data.active_room : null;
    rooms = Array.isArray(data.rooms) ? data.rooms : [];
    saves = Array.isArray(data.saves) ? data.saves : [];
    renderAll();
  } catch {
    // Ignore transient offline errors; WS retry will update.
  }
}

function closeLobbySocket() {
  if (reconnectTimer !== null) {
    window.clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (lobbyWs) {
    const prev = lobbyWs;
    lobbyWs = null;
    if (prev.readyState === WebSocket.OPEN || prev.readyState === WebSocket.CONNECTING) {
      prev.close();
    }
  }
  wsConnected = false;
}

function navigateTo(url) {
  closeLobbySocket();
  window.location.assign(url);
}

function connectLobbyWs() {
  closeLobbySocket();
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const socket = new WebSocket(`${proto}//${window.location.host}/ws/lobby`);
  lobbyWs = socket;

  socket.addEventListener('open', () => {
    if (lobbyWs !== socket) return;
    wsConnected = true;
    reconnectAttempts = 0;
    renderHeader();
  });

  socket.addEventListener('message', (ev) => {
    if (lobbyWs !== socket) return;
    const msg = parseLobbyMessage(ev.data);
    if (!msg) return;
    if (msg.type === 'welcome' || msg.type === 'update') {
      connectedUsers = Number(msg.connected_users) || 0;
      maxUsers = Number(msg.max_users) || DEFAULT_MAX_USERS;
      if (typeof msg.motd === 'string') motd = msg.motd;
      if (Array.isArray(msg.rooms)) rooms = msg.rooms;
      if (Array.isArray(msg.morgue)) morgueEntries = msg.morgue;
      if (msg.type === 'welcome' && Array.isArray(msg.chat)) {
        chatMessages = msg.chat;
      }
      if (currentUser) {
        const own = rooms.find((r) => r.room_id === currentUser.id);
        activeRoom = own ? { room_id: own.room_id, mode: own.mode } : null;
      } else {
        activeRoom = null;
      }
      renderHeader();
      renderResumeCard();
      renderModes();
      renderRooms();
      renderMorgue();
      if (msg.type === 'welcome') renderChat();
    } else if (msg.type === 'chat' && msg.message) {
      chatMessages.push(msg.message);
      if (chatMessages.length > 100) chatMessages.shift();
      renderChat();
    } else if (msg.type === 'error' && typeof msg.error === 'string') {
      setBanner(els.chatError, msg.error);
    }
  });

  socket.addEventListener('close', () => {
    if (lobbyWs !== socket) return;
    lobbyWs = null;
    wsConnected = false;
    renderHeader();
    const delay = Math.min(15_000, 1000 * 2 ** Math.min(reconnectAttempts, 4));
    reconnectAttempts += 1;
    reconnectTimer = window.setTimeout(() => {
      reconnectTimer = null;
      connectLobbyWs();
    }, delay);
  });
}

async function submitAuth() {
  if (guestMinutes) return;
  setBanner(els.authError, '');
  const uCheck = validateUsernameClient(els.inputUsername.value);
  if (!uCheck.ok) {
    setBanner(els.authError, tr(uCheck.errorKo, uCheck.errorEn));
    return;
  }
  const password = els.inputPassword.value;
  if (password.length < 4) {
    setBanner(els.authError, tr('비밀번호는 4자 이상 입력하세요.', 'Password must be at least 4 characters.'));
    return;
  }
  els.btnAuthSubmit.disabled = true;
  try {
    const endpoint = authMode === 'login' ? '/api/lobby/login' : '/api/lobby/register';
    const res = await fetch(endpoint, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ username: uCheck.value, password }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.ok) {
      setBanner(els.authError, data.error || tr('인증에 실패했습니다.', 'Authentication failed.'));
      return;
    }
    els.inputPassword.value = '';
    accountChange += 1;
    currentUser = data.user;
    saves = Array.isArray(data.saves) ? data.saves : [];
    activeRoom = data.active_room ?? null;
    await fetchStatus();
    connectLobbyWs();
  } catch {
    setBanner(els.authError, tr('서버에 연결할 수 없습니다.', 'Cannot reach server.'));
  } finally {
    els.btnAuthSubmit.disabled = false;
  }
}

async function launchMode(modeId, fresh) {
  if (launching) return;
  setBanner(els.playError, '');
  let seed = null;
  const seedText = els.inputSeed.value.trim();
  if (seedText.length > 0) {
    if (!/^[0-9]+$/.test(seedText)) {
      setBanner(els.playError, tr('시드는 음이 아닌 정수로 입력하세요.', 'Seed must be a non-negative integer.'));
      return;
    }
    seed = Number(seedText);
  }
  launching = true;
  renderModes();
  try {
    const res = await fetch('/api/lobby/play', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ mode: modeId, seed, fresh }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.ok) {
      const message = guestMinutes && res.status === 503
        ? tr('현재 빈자리가 없습니다. 잠시 후 다시 시도하세요.', 'No free slots right now. Please try again shortly.')
        : data.error || tr('방을 시작하지 못했습니다.', 'Failed to start room.');
      setBanner(els.playError, message);
      return;
    }
    if (guestMinutes) {
      const status = await fetch('/api/lobby/status', { cache: 'no-store', credentials: 'same-origin' });
      if (!status.ok || (await status.json()).user?.id !== data.room_id) {
        setBanner(els.playError, tr('임시 저장을 사용하려면 이 사이트의 쿠키를 허용하세요.', 'Allow cookies for this site to use temporary saves.'));
        return;
      }
    }
    navigateTo(data.play_url);
  } catch {
    setBanner(els.playError, tr('서버에 연결할 수 없습니다.', 'Cannot reach server.'));
  } finally {
    launching = false;
    renderModes();
  }
}

function onSelectMode(modeId) {
  if (!currentUser && !guestMinutes) {
    setBanner(els.playError, tr('먼저 로그인하세요.', 'Sign in first.'));
    return;
  }
  const info = saves.find((s) => s.mode === modeId);
  if (els.chkFresh.checked && info?.has_save) {
    pendingFreshMode = modeId;
    els.freshConfirmText.textContent = tr(
      `${formatModeLabel(modeId, lang)}의 기존 저장 파일을 삭제하고 새 게임을 시작할까요?`,
      `Erase existing save for ${formatModeLabel(modeId, lang)} and start fresh?`,
    );
    els.freshConfirm.hidden = false;
    return;
  }
  els.freshConfirm.hidden = true;
  pendingFreshMode = null;
  launchMode(modeId, Boolean(els.chkFresh.checked));
}

function sendChat() {
  setBanner(els.chatError, '');
  if (guestMinutes || !currentUser || !lobbyWs || lobbyWs.readyState !== WebSocket.OPEN) {
    return;
  }
  const text = els.chatInput.value.trim();
  if (!text) return;
  lobbyWs.send(JSON.stringify({ type: 'chat', text }));
  els.chatInput.value = '';
}

els.langToggle.addEventListener('click', () => {
  lang = lang === 'ko' ? 'en' : 'ko';
  storeLang(lang);
  renderAll();
});

els.tabLogin.addEventListener('click', () => {
  authMode = 'login';
  els.tabLogin.classList.add('active');
  els.tabRegister.classList.remove('active');
  els.inputPassword.autocomplete = 'current-password';
  setBanner(els.authError, '');
  renderStaticText();
});

els.tabRegister.addEventListener('click', () => {
  authMode = 'register';
  els.tabRegister.classList.add('active');
  els.tabLogin.classList.remove('active');
  els.inputPassword.autocomplete = 'new-password';
  setBanner(els.authError, '');
  renderStaticText();
});

els.btnAuthSubmit.addEventListener('click', submitAuth);
els.inputUsername.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') submitAuth();
});
els.inputPassword.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') submitAuth();
});

els.btnLogout.addEventListener('click', async () => {
  if (guestMinutes && !window.confirm(tr(
    '이 브라우저의 게임을 종료하고 모든 임시 저장을 삭제할까요? 복구할 수 없습니다.',
    'End this game and delete all temporary saves in this browser? This cannot be undone.',
  ))) return;
  try {
    const response = await fetch('/api/lobby/logout', {
      method: 'POST',
      credentials: 'same-origin',
      redirect: 'error',
    });
    if (!response.ok || !(await response.json()).ok) throw new Error('logout failed');
  } catch {
    setBanner(els.playError, tr('요청을 확인하지 못했습니다. 다시 시도하세요.', 'Request not confirmed. Please try again.'));
    return;
  }
  accountChange += 1;
  currentUser = null;
  activeRoom = null;
  saves = [];
  els.freshConfirm.hidden = true;
  pendingFreshMode = null;
  renderAll();
  connectLobbyWs();
});

els.btnResumeRoom.addEventListener('click', () => {
  if (!activeRoom) return;
  navigateTo(`/play?room=${encodeURIComponent(activeRoom.room_id)}&role=player`);
});

els.btnFreshYes.addEventListener('click', () => {
  const modeId = pendingFreshMode;
  pendingFreshMode = null;
  els.freshConfirm.hidden = true;
  if (modeId) launchMode(modeId, true);
});

els.btnFreshNo.addEventListener('click', () => {
  pendingFreshMode = null;
  els.freshConfirm.hidden = true;
});

els.filterInput.addEventListener('input', renderRooms);
els.btnChatSend.addEventListener('click', sendChat);
els.chatInput.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') sendChat();
});

window.addEventListener('pagehide', closeLobbySocket);
window.addEventListener('pageshow', (e) => {
  if (e.persisted) {
    fetchStatus().then(() => connectLobbyWs());
  }
});

renderAll();
fetchStatus().then(() => connectLobbyWs());
window.setInterval(fetchStatus, 15_000);
