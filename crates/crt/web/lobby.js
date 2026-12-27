/**
 * Cataclysm: Bright Nights title front-page & WebTiles multi-user lobby controller (`lobby.html`).
 *
 * Uses safe DOM construction exclusively (`createElement` + `textContent`).
 * Uses CSS classes and ASCII bars instead of inline CSS properties or raw HTML sinks.
 * Supports guest live spectating, account register/login/logout, per-mode save
 * resume/fresh launch, ASCII 32-user capacity bar, BN menu hotkeys, MOTD modal,
 * tip of the day, lobby chat, and morgue feed.
 */

import {
  BN_TITLE_ART_SUB,
  BN_TITLE_ART_TOP,
  DEFAULT_MAX_USERS,
  filterRooms,
  formatCapacity,
  formatCapacityBar,
  formatClockTime,
  formatIdle,
  formatModeLabel,
  formatPhase,
  GAME_MODES,
  LOBBY_MENU_ITEMS,
  parseLobbyMessage,
  pickTipOfTheDay,
  resolveLobbyKeyAction,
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
  connBadge: document.getElementById('conn-badge'),
  capacityBar: document.getElementById('capacity-bar'),
  capacityLabel: document.getElementById('capacity-label'),
  roomsMeta: document.getElementById('rooms-meta'),
  fullWarning: document.getElementById('full-warning'),
  langToggle: document.getElementById('lang-toggle'),
  userPill: document.getElementById('user-pill'),
  btnLogout: document.getElementById('btn-logout'),
  bnTitleTop: document.getElementById('bn-title-top'),
  bnTitleSub: document.getElementById('bn-title-sub'),
  versionPrefix: document.getElementById('version-prefix'),
  versionBadge: document.getElementById('version-badge'),
  brandSub: document.getElementById('brand-sub'),
  bnMenuBar: document.getElementById('bn-menu-bar'),
  menuWatchCount: document.getElementById('menu-watch-count'),
  authCard: document.getElementById('auth-card'),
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
  playCard: document.getElementById('play-card'),
  playTitle: document.getElementById('play-title'),
  playSubhint: document.getElementById('play-subhint'),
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
  gamesPanel: document.getElementById('games-panel'),
  gamesTitle: document.getElementById('games-title'),
  gamesCount: document.getElementById('games-count'),
  gamesSubhint: document.getElementById('games-subhint'),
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
  chatPanel: document.getElementById('chat-panel'),
  chatTitle: document.getElementById('chat-title'),
  chatHint: document.getElementById('chat-hint'),
  chatLog: document.getElementById('chat-log'),
  chatInput: /** @type {HTMLInputElement} */ (document.getElementById('chat-input')),
  btnChatSend: /** @type {HTMLButtonElement} */ (document.getElementById('btn-chat-send')),
  chatError: document.getElementById('chat-error'),
  morguePanel: document.getElementById('morgue-panel'),
  morgueTitle: document.getElementById('morgue-title'),
  morgueLog: document.getElementById('morgue-log'),
  morgueEmpty: document.getElementById('morgue-empty'),
  motdText: document.getElementById('motd-text'),
  bnTipLine: document.getElementById('bn-tip-line'),
  motdModal: document.getElementById('motd-modal'),
  motdModalTitle: document.getElementById('motd-modal-title'),
  motdModalServerLabel: document.getElementById('motd-modal-server-label'),
  motdModalText: document.getElementById('motd-modal-text'),
  motdModalCapLabel: document.getElementById('motd-modal-cap-label'),
  motdModalCap: document.getElementById('motd-modal-cap'),
  motdModalKeysLabel: document.getElementById('motd-modal-keys-label'),
  motdModalKeys: document.getElementById('motd-modal-keys'),
  btnMotdClose: document.getElementById('btn-motd-close'),
};

const menuButtons = /** @type {HTMLButtonElement[]} */ (
  Array.from(els.bnMenuBar?.querySelectorAll('.bn-menu-btn') ?? [])
);

let lang = readStoredLang();
/** @type {'login' | 'register'} */
let authMode = 'login';
/** @type {{ id: string, name: string } | null} */
let currentUser = null;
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

// BN front-page navigation state.
let activeMenu = 'account';
let selectedModeIdx = 0;
/** @type {number | null} */
let hoveredModeIdx = null;
let motdOpen = false;
let tipIndex = new Date().getDate();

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

function defaultMotdText() {
  return tr(
    '버그·제안은 공지(M)를 확인하세요 — Cataclysm: Rusty Twilight 다중 접속 로비 (최대 32명)',
    'Check MOTD (M) for notices — Cataclysm: Rusty Twilight WebTiles Lobby (up to 32 users)',
  );
}

function renderTitleArt() {
  if (els.bnTitleTop) {
    els.bnTitleTop.textContent = BN_TITLE_ART_TOP.join('\n');
  }
  if (els.bnTitleSub) {
    els.bnTitleSub.textContent = BN_TITLE_ART_SUB.join('\n');
  }
}

function renderStaticText() {
  document.documentElement.lang = lang;
  els.langToggle.textContent = lang === 'ko' ? 'F2: EN' : 'F2: KO';
  els.btnLogout.textContent = tr('로그아웃', 'Logout');
  els.versionPrefix.textContent = tr('버전:', 'Version:');
  els.brandSub.textContent = tr('BRIGHT NIGHTS WEBTILES 로비', 'BRIGHT NIGHTS WEBTILES LOBBY');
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
  els.playTitle.textContent = tr('새 게임 · NEW GAME', 'NEW GAME');
  els.playSubhint.textContent = tr('↑/↓ 선택 · 1-4 · Enter', '↑/↓ pick · 1-4 · Enter');
  els.labelSeed.textContent = tr('시드 (선택, 새 게임용 숫자)', 'Seed (optional integer)');
  els.labelFresh.textContent = tr('기존 저장 삭제 후 새 게임', 'Erase save & start fresh');
  els.btnFreshYes.textContent = tr('확인', 'Confirm');
  els.btnFreshNo.textContent = tr('취소', 'Cancel');
  els.gamesTitle.textContent = tr('현재 플레이 중 · NOW PLAYING', 'NOW PLAYING');
  els.gamesSubhint.textContent = tr('실시간 관전', 'Live watch');
  els.filterInput.placeholder = tr('플레이어 / 모드 / 위치 검색', 'Filter player / mode / place');
  els.thPlayer.textContent = tr('플레이어', 'Player');
  els.thMode.textContent = tr('모드', 'Mode');
  els.thStatus.textContent = tr('HP / 상태', 'HP / Status');
  els.thProgress.textContent = tr('일차 · 턴', 'Day · Turns');
  els.thPlace.textContent = tr('위치', 'Place');
  els.thWatch.textContent = tr('관전', 'Watch');
  els.thIdle.textContent = tr('활동', 'Idle');
  els.thAction.textContent = tr('입장', 'Join');
  els.gamesEmpty.textContent = tr(
    '현재 진행 중인 게임이 없습니다. 로그인 후 왼쪽에서 새 게임을 시작하세요.',
    'No games currently running. Sign in on the left to start a run.',
  );
  els.chatTitle.textContent = tr('로비 채팅 · LOBBY CHAT', 'LOBBY CHAT');
  els.btnChatSend.textContent = tr('전송', 'Send');
  els.morgueTitle.textContent = tr('최근 기록 · RECENT RUNS', 'RECENT RUNS');
  els.morgueEmpty.textContent = tr('아직 기록이 없습니다.', 'No recent runs yet.');
  els.motdModalTitle.textContent = tr('공지 · MOTD', 'MOTD');
  els.motdModalServerLabel.textContent = tr('서버 공지', 'Server notice');
  els.motdModalCapLabel.textContent = tr('접속 현황', 'Server capacity');
  els.motdModalKeysLabel.textContent = tr('단축키 안내', 'Keyboard shortcuts');
  els.btnMotdClose.textContent = tr('Esc / Enter 닫기', 'Esc / Enter Close');
  els.bnTipLine.title = tr('클릭하여 다음 팁 보기', 'Click for next tip');
}

function renderMenuBar() {
  for (const btn of menuButtons) {
    const id = btn.dataset.menu || '';
    const item = LOBBY_MENU_ITEMS.find((m) => m.id === id);
    if (!item) continue;
    const isActive = activeMenu === id;
    btn.classList.toggle('is-active', isActive);
    btn.setAttribute('aria-pressed', isActive ? 'true' : 'false');
    const hotkey = btn.querySelector('.bn-hotkey');
    const label = btn.querySelector('.bn-menu-label');
    if (hotkey) hotkey.textContent = `[${item.key.toUpperCase()}]`;
    if (label) label.textContent = tr(item.labelKo, item.labelEn);
  }
  if (els.menuWatchCount) {
    els.menuWatchCount.textContent = `(${rooms.length})`;
  }

  // Highlight focused BN curses frame matching the active menu tab.
  els.authCard.classList.toggle('is-focused', activeMenu === 'account' && !currentUser);
  els.resumeCard.classList.toggle('is-focused', activeMenu === 'load' && Boolean(activeRoom));
  els.playCard.classList.toggle('is-focused', activeMenu === 'play');
  els.gamesPanel.classList.toggle('is-focused', activeMenu === 'watch');
  els.chatPanel.classList.toggle('is-focused', activeMenu === 'chat');
  els.morguePanel.classList.toggle('is-focused', activeMenu === 'runs');
}

function renderFooter() {
  els.motdText.textContent = motd || defaultMotdText();
  const modeHintIdx = hoveredModeIdx !== null ? hoveredModeIdx : activeMenu === 'play' ? selectedModeIdx : null;
  if (modeHintIdx !== null && GAME_MODES[modeHintIdx]) {
    const mode = GAME_MODES[modeHintIdx];
    els.bnTipLine.textContent = `${mode.keyHint}) ${tr(mode.descKo, mode.descEn)}`;
    els.bnTipLine.classList.add('is-mode-hint');
  } else {
    els.bnTipLine.textContent = `${tr('오늘의 팁', 'Tip of the day')}: ${pickTipOfTheDay(tipIndex, lang)}`;
    els.bnTipLine.classList.remove('is-mode-hint');
  }
}

function renderMotdModal() {
  els.motdModal.hidden = !motdOpen;
  if (!motdOpen) return;
  els.motdModalText.textContent = motd || defaultMotdText();
  const cap = formatCapacityBar(connectedUsers, maxUsers, 20);
  const totalSpecs = rooms.reduce((acc, r) => acc + (Number(r.spectators) || 0), 0);
  els.motdModalCap.textContent = `${cap.bar}  ${formatCapacity(connectedUsers, maxUsers, lang)}  (${tr(
    `방 ${rooms.length} · 관전 ${totalSpecs}`,
    `${rooms.length} rooms · ${totalSpecs} watching`,
  )})`;

  clearElement(els.motdModalKeys);
  const shortcuts = [
    ['← / →', tr('메뉴 이동', 'Move menu')],
    ['M', tr('공지 열기 / 닫기', 'Open / close MOTD')],
    ['N', tr('새 게임 · 모드 선택', 'New Game / modes')],
    ['L', tr('이어하기 / 방 복귀', 'Load / resume room')],
    ['W', tr('실시간 관전 목록', 'Live games list')],
    ['C', tr('로비 채팅 입력', 'Focus lobby chat')],
    ['R', tr('최근 기록 패널', 'Recent runs panel')],
    ['A', tr('계정 로그인 / 로그아웃', 'Account / sign out')],
    ['↑/↓ 1-4', tr('게임 모드 선택', 'Select game mode')],
    ['F2', tr('한국어 / English', 'Toggle KO / EN')],
    ['Esc', tr('창 닫기 / 입력 해제', 'Close / blur input')],
  ];
  for (const [k, desc] of shortcuts) {
    const row = document.createElement('div');
    row.className = 'motd-key-row';
    const badge = document.createElement('span');
    badge.className = 'motd-key-badge';
    badge.textContent = k;
    const text = document.createElement('span');
    text.textContent = desc;
    row.appendChild(badge);
    row.appendChild(text);
    els.motdModalKeys.appendChild(row);
  }
}

function renderHeader() {
  els.capacityLabel.textContent = formatCapacity(connectedUsers, maxUsers, lang);
  const totalSpecs = rooms.reduce((acc, r) => acc + (Number(r.spectators) || 0), 0);
  els.roomsMeta.textContent = tr(
    `방 ${rooms.length} · 관전 ${totalSpecs}`,
    `${rooms.length} rooms · ${totalSpecs} watching`,
  );

  const cap = formatCapacityBar(connectedUsers, maxUsers, 20);
  els.capacityBar.textContent = cap.bar;
  els.capacityBar.className = `capacity-bar mono cap-${cap.level}`;

  els.connBadge.textContent = wsConnected ? tr('[● 실시간]', '[● LIVE]') : tr('[○ 연결 중]', '[○ CONNECTING]');
  els.connBadge.className = wsConnected ? 'status-conn status-live' : 'status-conn status-idle';

  if (connectedUsers >= maxUsers) {
    setBanner(
      els.fullWarning,
      tr(`정원 가득 참 (${connectedUsers}/${maxUsers})`, `Server full (${connectedUsers}/${maxUsers})`),
    );
  } else {
    setBanner(els.fullWarning, '');
  }

  if (currentUser) {
    els.authCard.hidden = true;
    els.userPill.hidden = false;
    els.userPill.textContent = `@${currentUser.name}`;
    els.btnLogout.hidden = false;
    els.playUserHint.textContent = currentUser.name;
    els.chatInput.disabled = !wsConnected;
    els.btnChatSend.disabled = !wsConnected;
    els.chatInput.placeholder = tr('메시지를 입력하고 Enter…', 'Type a message and press Enter…');
    els.chatHint.textContent = currentUser.name;
  } else {
    els.authCard.hidden = false;
    els.userPill.hidden = true;
    els.btnLogout.hidden = true;
    els.playUserHint.textContent = tr('로그인 필요', 'Sign in first');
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
  GAME_MODES.forEach((mode, idx) => {
    const info = saveMap.get(mode.id);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `mode-item${idx === selectedModeIdx ? ' is-selected' : ''}`;
    btn.disabled = !currentUser;

    const head = document.createElement('div');
    head.className = 'mode-head';

    const title = document.createElement('span');
    title.className = 'mode-title';
    const cursor = document.createElement('span');
    cursor.className = 'mode-cursor';
    cursor.textContent = idx === selectedModeIdx ? '»' : ' ';
    title.appendChild(cursor);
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
    desc.textContent = tr(mode.descKo, mode.descEn);

    btn.appendChild(head);
    btn.appendChild(desc);
    btn.addEventListener('mouseenter', () => {
      hoveredModeIdx = idx;
      renderFooter();
    });
    btn.addEventListener('mouseleave', () => {
      hoveredModeIdx = null;
      renderFooter();
    });
    btn.addEventListener('click', () => {
      selectedModeIdx = idx;
      activeMenu = 'play';
      onSelectMode(mode.id);
      renderMenuBar();
      renderModes();
      renderFooter();
    });
    els.modeList.appendChild(btn);
  });
}

function renderRooms() {
  const sorted = sortRooms(rooms, currentUser?.id ?? null);
  const filtered = filterRooms(sorted, els.filterInput.value, lang);
  els.gamesCount.textContent = String(rooms.length);
  clearElement(els.gamesTbody);
  els.gamesEmpty.hidden = filtered.length > 0;
  if (filtered.length === 0 && rooms.length > 0) {
    els.gamesEmpty.textContent = tr('검색 조건에 맞는 방이 없습니다.', 'No matching rooms.');
  } else if (filtered.length === 0) {
    els.gamesEmpty.textContent = tr(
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
  renderTitleArt();
  renderStaticText();
  renderHeader();
  renderResumeCard();
  renderMenuBar();
  renderModes();
  renderRooms();
  renderChat();
  renderMorgue();
  renderFooter();
  renderMotdModal();
}

function selectMenu(id, activate = false) {
  activeMenu = id;
  if (id === 'motd') {
    motdOpen = true;
    renderMenuBar();
    renderMotdModal();
    return;
  }
  if (id === 'load' && activate) {
    if (activeRoom) {
      navigateTo(`/play?room=${encodeURIComponent(activeRoom.room_id)}&role=player`);
      return;
    }
    const savedMode = GAME_MODES.find((m) => saves.some((s) => s.mode === m.id && s.has_save));
    if (savedMode && currentUser) {
      onSelectMode(savedMode.id);
      return;
    }
  }
  if (id === 'play' && activate) {
    const mode = GAME_MODES[selectedModeIdx];
    if (currentUser && mode) {
      onSelectMode(mode.id);
      return;
    }
    if (!currentUser) {
      setBanner(els.playError, tr('먼저 로그인하세요.', 'Sign in first.'));
      els.inputUsername.focus();
    }
  }
  if (id === 'watch' && activate) {
    els.filterInput.focus();
  }
  if (id === 'chat' && activate && !els.chatInput.disabled) {
    els.chatInput.focus();
  }
  if (id === 'account' && activate) {
    if (!currentUser) els.inputUsername.focus();
    else els.btnLogout.focus();
  }
  renderMenuBar();
  renderFooter();
}

function stepMenu(delta) {
  const idx = LOBBY_MENU_ITEMS.findIndex((m) => m.id === activeMenu);
  const base = idx >= 0 ? idx : 0;
  const next = (base + delta + LOBBY_MENU_ITEMS.length) % LOBBY_MENU_ITEMS.length;
  activeMenu = LOBBY_MENU_ITEMS[next].id;
  renderMenuBar();
  renderFooter();
}

function stepMode(delta) {
  selectedModeIdx = (selectedModeIdx + delta + GAME_MODES.length) % GAME_MODES.length;
  renderModes();
  renderFooter();
}

async function fetchStatus() {
  try {
    const res = await fetch('/api/lobby/status', {
      cache: 'no-store',
      credentials: 'same-origin',
      redirect: 'error',
    });
    if (!res.ok) return;
    const data = await res.json();
    if (typeof data.version === 'string') {
      els.versionBadge.textContent = `v${data.version}`;
    }
    connectedUsers = Number(data.connected_users) || 0;
    maxUsers = Number(data.max_users) || DEFAULT_MAX_USERS;
    motd = typeof data.motd === 'string' ? data.motd : '';
    const wasSignedIn = currentUser !== null;
    currentUser = data.user && typeof data.user.id === 'string' ? data.user : null;
    if (currentUser && !wasSignedIn && activeMenu === 'account') {
      activeMenu = 'play';
    } else if (!currentUser && wasSignedIn) {
      activeMenu = 'account';
    }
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
      renderMenuBar();
      renderModes();
      renderRooms();
      renderMorgue();
      renderFooter();
      renderMotdModal();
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
    currentUser = data.user;
    activeMenu = 'play';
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
  try {
    const res = await fetch('/api/lobby/play', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ mode: modeId, seed, fresh }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.ok) {
      setBanner(els.playError, data.error || tr('방을 시작하지 못했습니다.', 'Failed to start room.'));
      return;
    }
    navigateTo(data.play_url);
  } catch {
    setBanner(els.playError, tr('서버에 연결할 수 없습니다.', 'Cannot reach server.'));
  }
}

function onSelectMode(modeId) {
  if (!currentUser) {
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
  if (!currentUser || !lobbyWs || lobbyWs.readyState !== WebSocket.OPEN) {
    return;
  }
  const text = els.chatInput.value.trim();
  if (!text) return;
  lobbyWs.send(JSON.stringify({ type: 'chat', text }));
  els.chatInput.value = '';
}

for (const btn of menuButtons) {
  btn.addEventListener('click', () => {
    const id = btn.dataset.menu || '';
    if (!id) return;
    selectMenu(id, id === 'load');
  });
}

els.bnTipLine.addEventListener('click', () => {
  if (hoveredModeIdx !== null || activeMenu === 'play') return;
  tipIndex = (tipIndex + 1) % 1000;
  renderFooter();
});

els.btnMotdClose.addEventListener('click', () => {
  motdOpen = false;
  renderMotdModal();
});

els.motdModal.addEventListener('click', (e) => {
  if (e.target === els.motdModal) {
    motdOpen = false;
    renderMotdModal();
  }
});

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
  try {
    await fetch('/api/lobby/logout', {
      method: 'POST',
      credentials: 'same-origin',
    });
  } catch {
    // Proceed to clear local state cleanly.
  }
  currentUser = null;
  activeRoom = null;
  activeMenu = 'account';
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

window.addEventListener('keydown', (e) => {
  const target = /** @type {HTMLElement | null} */ (e.target);
  const tag = target?.tagName?.toUpperCase() ?? '';
  const inInput = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
  const action = resolveLobbyKeyAction(e, {
    inInput,
    motdOpen,
    freshConfirmOpen: !els.freshConfirm.hidden,
    activeMenu,
  });
  if (!action) return;

  e.preventDefault();
  switch (action.type) {
    case 'blur_input':
      target?.blur();
      break;
    case 'toggle_lang':
      lang = lang === 'ko' ? 'en' : 'ko';
      storeLang(lang);
      renderAll();
      break;
    case 'close_motd':
      motdOpen = false;
      renderMotdModal();
      break;
    case 'cancel_fresh':
      pendingFreshMode = null;
      els.freshConfirm.hidden = true;
      break;
    case 'menu_step':
      stepMenu(action.delta);
      break;
    case 'mode_step':
      stepMode(action.delta);
      break;
    case 'pick_mode':
      if (action.index >= 0 && action.index < GAME_MODES.length) {
        selectedModeIdx = action.index;
        renderModes();
        renderFooter();
      }
      break;
    case 'select_menu':
      selectMenu(action.id, action.id === 'load' || action.id === 'chat');
      break;
    case 'activate_menu':
      selectMenu(activeMenu, true);
      break;
    default:
      break;
  }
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
