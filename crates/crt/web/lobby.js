/**
 * Cataclysm: Bright Nights main-menu style front page & WebTiles lobby controller (`lobby.html`).
 *
 * Mirrors `src/main_menu.cpp`: large ASCII title, single floating curses submenu
 * popup above the centered horizontal menu bar, and white-ruled footer with
 * notice + tip of the day (or yellow selected mode hint).
 * Uses safe DOM construction exclusively (`createElement` + `textContent`).
 * Uses CSS classes and ASCII bars instead of inline CSS properties or raw HTML sinks.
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
} from './lobby-protocol.js?v=cbn2';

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
  menuLoadFlag: document.getElementById('menu-load-flag'),
  menuWatchCount: document.getElementById('menu-watch-count'),
  motdPanel: document.getElementById('motd-panel'),
  guestGuide: document.getElementById('guest-guide'),
  guestTitle: document.getElementById('guest-title'),
  guestNotice: document.getElementById('guest-notice'),
  guestResume: document.getElementById('guest-resume'),
  guestClear: document.getElementById('guest-clear'),
  guestShared: document.getElementById('guest-shared'),
  motdModalTitle: document.getElementById('motd-modal-title'),
  motdModalServerLabel: document.getElementById('motd-modal-server-label'),
  motdModalText: document.getElementById('motd-modal-text'),
  motdModalCapLabel: document.getElementById('motd-modal-cap-label'),
  motdModalCap: document.getElementById('motd-modal-cap'),
  motdModalKeysLabel: document.getElementById('motd-modal-keys-label'),
  motdModalKeys: document.getElementById('motd-modal-keys'),
  btnMotdClose: document.getElementById('btn-motd-close'),
  authCard: document.getElementById('auth-card'),
  authTitle: document.getElementById('auth-title'),
  authGuestView: document.getElementById('auth-guest-view'),
  authUserView: document.getElementById('auth-user-view'),
  authUserSummary: document.getElementById('auth-user-summary'),
  btnAccountLogout: document.getElementById('btn-account-logout'),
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
  resumeActiveBox: document.getElementById('resume-active-box'),
  resumeInfo: document.getElementById('resume-info'),
  btnResumeRoom: document.getElementById('btn-resume-room'),
  savedModesList: document.getElementById('saved-modes-list'),
  resumeEmpty: document.getElementById('resume-empty'),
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
};

const menuButtons = /** @type {HTMLButtonElement[]} */ (
  Array.from(els.bnMenuBar?.querySelectorAll('.bn-menu-btn') ?? [])
);

let lang = readStoredLang();
/** @type {'login' | 'register'} */
let authMode = 'login';
/** @type {{ id: string, name: string } | null} */
let currentUser = null;
let statusReady = false;
let guestMinutes = 0;
let launching = false;
/** @type {string | null} */
let launchingModeId = null;
let lastModesKey = '';
let lastResumeKey = '';
let accountChange = 0;
let initializedGuestPopup = false;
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

// BN main-menu state: only one submenu popup visible above the menu bar; Esc reveals stark title.
let activeMenu = 'account';
let popupOpen = true;
let selectedModeIdx = 0;
/** @type {number | null} */
let hoveredModeIdx = null;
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
    'Bugs? Suggestions? Press M for MOTD — Cataclysm: Rusty Twilight WebTiles Lobby (up to 32 users)',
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
  els.btnLogout.textContent = guestMinutes
    ? tr('임시 저장 삭제', 'Delete temporary saves')
    : tr('로그아웃', 'Logout');
  els.btnAccountLogout.textContent = guestMinutes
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
  els.versionPrefix.textContent = tr('Version:', 'Version:');
  els.brandSub.textContent = tr('BRIGHT NIGHTS WEBTILES', 'BRIGHT NIGHTS WEBTILES');
  els.authTitle.textContent = tr('계정', 'ACCOUNT');
  els.tabLogin.textContent = tr('로그인', 'Sign in');
  els.tabRegister.textContent = tr('가입', 'Register');
  els.labelUsername.textContent = tr('아이디 (영문·숫자 2~24자)', 'Username (2-24 ASCII chars)');
  els.labelPassword.textContent = tr('비밀번호 (4자 이상)', 'Password (4+ chars)');
  els.btnAuthSubmit.textContent =
    authMode === 'login' ? tr('로그인', 'Sign in') : tr('계정 생성', 'Create account');
  els.authHint.textContent = tr(
    '게스트 상태에서도 실시간 관전과 채팅 열람이 가능합니다.',
    'Guests can watch live games and read lobby chat without signing in.',
  );
  els.resumeTitle.textContent = tr('이어하기', 'LOAD / RESUME');
  els.btnResumeRoom.textContent = tr('» 게임으로 복귀', '» Resume active game');
  els.resumeEmpty.textContent = tr('저장된 게임이 없습니다.', 'No saved games found.');
  els.playTitle.textContent = tr('새 게임', 'NEW GAME');
  els.playSubhint.textContent = guestMinutes
    ? tr('↑/↓ · a-d / 1-4 · Enter · 클릭', '↑/↓ · a-d / 1-4 · Enter · Click')
    : tr('↑/↓ 선택 · 1-4 · Enter', '↑/↓ pick · 1-4 · Enter');
  els.labelSeed.textContent = tr('시드', 'Seed');
  els.labelFresh.textContent = tr('기존 저장 삭제 후 새 게임', 'Erase save & start fresh');
  els.btnFreshYes.textContent = tr('확인', 'Confirm');
  els.btnFreshNo.textContent = tr('취소', 'Cancel');
  els.gamesTitle.textContent = tr('실시간 관전 · NOW PLAYING', 'NOW PLAYING');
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
    '현재 진행 중인 게임이 없습니다. 로그인 후 새 게임을 시작하세요.',
    'No games currently running. Sign in to start a run.',
  );
  els.chatTitle.textContent = tr('로비 채팅', 'LOBBY CHAT');
  els.btnChatSend.textContent = tr('전송', 'Send');
  els.morgueTitle.textContent = tr('최근 기록', 'RECENT RUNS');
  els.morgueEmpty.textContent = tr('아직 기록이 없습니다.', 'No recent runs yet.');
  els.motdModalTitle.textContent = tr('공지 · MOTD', 'MOTD');
  els.motdModalServerLabel.textContent = tr('서버 공지', 'Server notice');
  els.motdModalCapLabel.textContent = tr('접속 현황', 'Server capacity');
  els.motdModalKeysLabel.textContent = tr('단축키 안내', 'Keyboard shortcuts');
  els.btnMotdClose.textContent = tr('[Esc] 닫기', '[Esc] Close');
  els.bnTipLine.title = tr('클릭하여 다음 팁 보기', 'Click for next tip');
}

function renderHeader() {
  els.capacityLabel.textContent = `${connectedUsers}/${maxUsers}`;
  const totalSpecs = rooms.reduce((acc, r) => acc + (Number(r.spectators) || 0), 0);
  els.roomsMeta.textContent = tr(
    `방 ${rooms.length} · 관전 ${totalSpecs}`,
    `${rooms.length} rooms · ${totalSpecs} watching`,
  );

  const cap = formatCapacityBar(connectedUsers, maxUsers, 18);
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

  els.guestGuide.hidden = !guestMinutes;
  els.guestNotice.hidden = !guestMinutes;
  if (currentUser) {
    els.authGuestView.hidden = true;
    els.authUserView.hidden = false;
    els.authUserSummary.textContent = tr(
      `로그인 계정: @${currentUser.name}`,
      `Signed in as @${currentUser.name}`,
    );
    els.userPill.hidden = false;
    els.userPill.textContent = `@${currentUser.name}`;
    els.btnLogout.hidden = false;
    els.playUserHint.textContent = launching ? tr('방 생성 중…', 'Starting game…') : currentUser.name;
    els.chatInput.disabled = !wsConnected || Boolean(guestMinutes);
    els.btnChatSend.disabled = !wsConnected || Boolean(guestMinutes);
    els.chatInput.placeholder = tr('메시지를 입력하고 Enter…', 'Type a message and press Enter…');
    els.chatHint.textContent = currentUser.name;
  } else {
    els.authGuestView.hidden = false;
    els.authUserView.hidden = true;
    els.userPill.hidden = true;
    els.btnLogout.hidden = true;
    els.playUserHint.textContent = launching
      ? tr('방 생성 중…', 'Starting game…')
      : guestMinutes
        ? tr('가입 없이 플레이', 'No sign-up')
        : statusReady
          ? tr('로그인 필요', 'Sign in first')
          : '';
    els.chatInput.disabled = true;
    els.btnChatSend.disabled = true;
    els.chatInput.placeholder = tr('로그인 후 채팅할 수 있습니다.', 'Sign in to chat.');
    els.chatHint.textContent = tr('읽기 전용', 'Read-only');
  }
}

function renderPopupVisibility() {
  const show = (id) => popupOpen && activeMenu === id;
  els.motdPanel.hidden = !show('motd');
  els.playCard.hidden = !show('play');
  els.resumeCard.hidden = !show('load');
  els.gamesPanel.hidden = !show('watch');
  els.chatPanel.hidden = !show('chat') || !statusReady || Boolean(guestMinutes);
  els.morguePanel.hidden = !show('runs');
  els.authCard.hidden = !show('account') || !statusReady || Boolean(guestMinutes);
}

function renderMenuBar() {
  for (const btn of menuButtons) {
    const id = btn.dataset.menu || '';
    const item = LOBBY_MENU_ITEMS.find((m) => m.id === id);
    if (!item) continue;
    const hideForGuest = Boolean(guestMinutes) && (id === 'chat' || id === 'account');
    btn.hidden = hideForGuest;
    const isActive = activeMenu === id;
    btn.classList.toggle('is-active', isActive);
    btn.setAttribute('aria-pressed', isActive && popupOpen ? 'true' : 'false');
    const hotkey = btn.querySelector('.bn-hotkey');
    const label = btn.querySelector('.bn-menu-label');
    if (hotkey) hotkey.textContent = `[${item.key.toUpperCase()}]`;
    if (label) label.textContent = tr(item.labelKo, item.labelEn);
  }
  if (els.menuWatchCount) {
    els.menuWatchCount.textContent = `(${rooms.length})`;
  }
  if (els.menuLoadFlag) {
    els.menuLoadFlag.hidden = !activeRoom;
  }
  renderPopupVisibility();
}

function renderFooter() {
  const watchNotice = tr(
    '누구나 진행 중인 게임을 관전할 수 있습니다. 게임은 본인만 조작할 수 있습니다.',
    'Anyone can watch your game. Only you can control it.',
  );
  els.motdText.textContent = guestMinutes
    ? [watchNotice, motd].filter(Boolean).join(' · ')
    : motd || defaultMotdText();
  const modeHintIdx =
    hoveredModeIdx !== null
      ? hoveredModeIdx
      : popupOpen && activeMenu === 'play'
        ? selectedModeIdx
        : null;
  if (modeHintIdx !== null && GAME_MODES[modeHintIdx]) {
    const mode = GAME_MODES[modeHintIdx];
    const modeDesc =
      guestMinutes && mode.id === 'campaign'
        ? tr('황혼 계곡과 다층 구조물에서 시작하는 표준 캠페인', 'Standard multi-floor Dusk Valley campaign')
        : tr(mode.descKo, mode.descEn);
    els.bnTipLine.textContent = `${mode.keyHint}) ${modeDesc}`;
    els.bnTipLine.classList.add('is-mode-hint');
  } else {
    els.bnTipLine.textContent = `${tr('오늘의 팁', 'Tip of the day')}: ${pickTipOfTheDay(tipIndex, lang)}`;
    els.bnTipLine.classList.remove('is-mode-hint');
  }
}

function renderMotdContent() {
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
    ['M', tr('공지 열기', 'Open MOTD')],
    ['N', tr('새 게임 · 모드 선택', 'New Game / modes')],
    ['L', tr('이어하기 / 방 복귀', 'Load / resume room')],
    ['W', tr('실시간 관전 목록', 'Live games list')],
    ['C', tr('로비 채팅 입력', 'Lobby chat')],
    ['R', tr('최근 기록', 'Recent runs')],
    ['A', tr('계정 로그인 / 로그아웃', 'Account / sign out')],
    ['↑/↓ 1-4', tr('게임 모드 선택', 'Select game mode')],
    ['F2', tr('한국어 / English', 'Toggle KO / EN')],
    ['Esc', tr('팝업 닫기 (타이틀 화면)', 'Hide popup (title)')],
  ];
  for (const [k, desc] of shortcuts) {
    if (guestMinutes && (k === 'C' || k === 'A')) continue;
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

function renderResumeCard() {
  if (currentUser && activeRoom) {
    els.resumeActiveBox.hidden = false;
    els.resumeInfo.textContent = `${formatModeLabel(activeRoom.mode, lang)} · /play?room=${activeRoom.room_id}`;
  } else {
    els.resumeActiveBox.hidden = true;
  }

  const saved = saves.filter((s) => s.has_save || s.active);
  const resumeKey = `${lang}|${guestMinutes}|${Boolean(currentUser)}|${launching}|${JSON.stringify(saved)}`;
  els.resumeEmpty.hidden = Boolean(currentUser && activeRoom) || saved.length > 0;
  if (resumeKey === lastResumeKey) {
    return;
  }
  lastResumeKey = resumeKey;

  clearElement(els.savedModesList);
  for (const info of saved) {
    const mode = GAME_MODES.find((m) => m.id === info.mode);
    if (!mode) continue;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'mode-item';
    btn.disabled = launching || (!currentUser && !guestMinutes);
    const head = document.createElement('div');
    head.className = 'mode-head';
    const title = document.createElement('span');
    title.className = 'mode-title';
    title.appendChild(document.createTextNode(`» ${tr(mode.labelKo, mode.labelEn)}`));
    const badge = document.createElement('span');
    badge.className = info.active ? 'badge badge-live' : 'badge badge-idle';
    badge.textContent = info.active ? tr('실행 중', 'ACTIVE') : tr('저장됨', 'SAVED');
    head.appendChild(title);
    head.appendChild(badge);
    btn.appendChild(head);
    btn.addEventListener('click', () => launchMode(mode.id, false));
    els.savedModesList.appendChild(btn);
  }
}

function renderModes() {
  const modesKey = `${lang}|${guestMinutes}|${Boolean(currentUser)}|${launching}|${launchingModeId ?? ''}|${selectedModeIdx}|${JSON.stringify(saves)}`;
  if (modesKey === lastModesKey) {
    return;
  }
  lastModesKey = modesKey;

  clearElement(els.modeList);
  const saveMap = new Map(saves.map((s) => [s.mode, s]));
  GAME_MODES.forEach((mode, idx) => {
    const info = saveMap.get(mode.id);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `mode-item${idx === selectedModeIdx ? ' is-selected' : ''}`;
    btn.disabled = launching || (!currentUser && !guestMinutes);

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
    if (launching && launchingModeId === mode.id) {
      badge.className = 'badge badge-live';
      badge.textContent = tr('시작 중…', 'STARTING…');
    } else if (info?.active) {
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
    btn.appendChild(head);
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
      popupOpen = true;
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
  } else if (!statusReady) {
    els.gamesEmpty.textContent = tr('로비에 연결하고 있습니다.', 'Connecting to the lobby.');
  } else if (filtered.length === 0) {
    els.gamesEmpty.textContent = guestMinutes
      ? tr('아직 진행 중인 게임이 없습니다. 모드를 골라 시작하세요.', 'No active games yet. Choose a mode to start.')
      : tr(
          '현재 진행 중인 게임이 없습니다. 로그인 후 새 게임을 시작하세요.',
          'No games currently running. Sign in to start a run.',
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
  renderMotdContent();
  renderFooter();
}

function selectMenu(id, activate = false, toggleIfSame = false) {
  if (guestMinutes && (id === 'chat' || id === 'account')) {
    return;
  }
  if (toggleIfSame && activeMenu === id && popupOpen) {
    popupOpen = false;
    renderMenuBar();
    renderFooter();
    return;
  }
  activeMenu = id;
  popupOpen = true;
  if (id === 'load' && activate) {
    if (activeRoom) {
      navigateTo(`/play?room=${encodeURIComponent(activeRoom.room_id)}&role=player`);
      return;
    }
    const savedMode = GAME_MODES.find((m) => saves.some((s) => s.mode === m.id && s.has_save));
    if (savedMode && (currentUser || guestMinutes)) {
      onSelectMode(savedMode.id);
      return;
    }
  }
  if (id === 'play' && activate) {
    const mode = GAME_MODES[selectedModeIdx];
    if ((currentUser || guestMinutes) && mode) {
      onSelectMode(mode.id);
      return;
    }
    if (!currentUser && !guestMinutes) {
      setBanner(els.playError, tr('먼저 로그인하세요.', 'Sign in first.'));
      activeMenu = 'account';
      renderMenuBar();
      renderFooter();
      queueMicrotask(() => els.inputUsername.focus());
      return;
    }
  }
  renderMenuBar();
  renderFooter();
  if (id === 'watch' && activate) {
    queueMicrotask(() => els.filterInput.focus());
  } else if (id === 'chat' && activate && !els.chatInput.disabled) {
    queueMicrotask(() => els.chatInput.focus());
  } else if (id === 'account' && activate) {
    queueMicrotask(() => {
      if (!currentUser) els.inputUsername.focus();
      else els.btnAccountLogout.focus();
    });
  }
}

function stepMenu(delta) {
  const visible = LOBBY_MENU_ITEMS.filter((m) => !guestMinutes || (m.id !== 'chat' && m.id !== 'account'));
  if (visible.length === 0) return;
  const idx = visible.findIndex((m) => m.id === activeMenu);
  const base = idx >= 0 ? idx : 0;
  const next = (base + delta + visible.length) % visible.length;
  activeMenu = visible[next].id;
  popupOpen = true;
  hoveredModeIdx = null;
  renderMenuBar();
  renderFooter();
}

function stepMode(delta) {
  selectedModeIdx = (selectedModeIdx + delta + GAME_MODES.length) % GAME_MODES.length;
  renderModes();
  renderFooter();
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
    guestMinutes =
      Number.isFinite(data.guest_idle_seconds) && data.guest_idle_seconds > 0
        ? Math.ceil(data.guest_idle_seconds / 60)
        : 0;
    if (guestMinutes > 0 && !initializedGuestPopup) {
      initializedGuestPopup = true;
      activeMenu = 'play';
      popupOpen = true;
    }
    if (typeof data.version === 'string') {
      els.versionBadge.textContent = `v${data.version}`;
    }
    connectedUsers = Number(data.connected_users) || 0;
    maxUsers = Number(data.max_users) || DEFAULT_MAX_USERS;
    motd = typeof data.motd === 'string' ? data.motd : '';
    const wasSignedIn = currentUser !== null;
    currentUser = data.user && typeof data.user.id === 'string' ? data.user : null;
    if (guestMinutes) {
      if (activeMenu === 'chat' || activeMenu === 'account') {
        activeMenu = 'play';
      }
    } else if (currentUser && !wasSignedIn && activeMenu === 'account') {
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
      renderMotdContent();
      renderFooter();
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
    activeMenu = 'play';
    popupOpen = true;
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
  launchingModeId = modeId;
  renderHeader();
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
      const message =
        guestMinutes && res.status === 503
          ? tr('현재 빈자리가 없습니다. 잠시 후 다시 시도하세요.', 'No free slots right now. Please try again shortly.')
          : data.error || tr('방을 시작하지 못했습니다.', 'Failed to start room.');
      setBanner(els.playError, message);
      return;
    }
    if (guestMinutes) {
      const status = await fetch('/api/lobby/status', { cache: 'no-store', credentials: 'same-origin' });
      if (!status.ok || (await status.json()).user?.id !== data.room_id) {
        setBanner(
          els.playError,
          tr('임시 저장을 사용하려면 이 사이트의 쿠키를 허용하세요.', 'Allow cookies for this site to use temporary saves.'),
        );
        return;
      }
    }
    navigateTo(data.play_url);
  } catch {
    setBanner(els.playError, tr('서버에 연결할 수 없습니다.', 'Cannot reach server.'));
  } finally {
    launching = false;
    launchingModeId = null;
    renderHeader();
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

async function doLogout() {
  if (
    guestMinutes &&
    !window.confirm(
      tr(
        '이 브라우저의 게임을 종료하고 모든 임시 저장을 삭제할까요? 복구할 수 없습니다.',
        'End this game and delete all temporary saves in this browser? This cannot be undone.',
      ),
    )
  ) {
    return;
  }
  try {
    const response = await fetch('/api/lobby/logout', {
      method: 'POST',
      credentials: 'same-origin',
      redirect: 'error',
    });
    if (!response.ok || !(await response.json()).ok) throw new Error('logout failed');
  } catch {
    setBanner(
      els.playError,
      tr('요청을 확인하지 못했습니다. 다시 시도하세요.', 'Request not confirmed. Please try again.'),
    );
    return;
  }
  accountChange += 1;
  currentUser = null;
  activeRoom = null;
  activeMenu = guestMinutes ? 'play' : 'account';
  popupOpen = true;
  saves = [];
  els.freshConfirm.hidden = true;
  pendingFreshMode = null;
  renderAll();
  connectLobbyWs();
}

for (const btn of menuButtons) {
  btn.addEventListener('click', () => {
    const id = btn.dataset.menu || '';
    if (!id) return;
    selectMenu(id, false, id !== 'play');
  });
}

els.bnTipLine.addEventListener('click', () => {
  if (hoveredModeIdx !== null || (popupOpen && activeMenu === 'play')) return;
  tipIndex = (tipIndex + 1) % 1000;
  renderFooter();
});

els.btnMotdClose.addEventListener('click', () => {
  popupOpen = false;
  renderMenuBar();
  renderFooter();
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

els.btnLogout.addEventListener('click', doLogout);
els.btnAccountLogout.addEventListener('click', doLogout);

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
    popupOpen,
    motdOpen: popupOpen && activeMenu === 'motd',
    freshConfirmOpen: !els.freshConfirm.hidden,
    activeMenu,
    guestMode: Boolean(guestMinutes),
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
    case 'close_popup':
      popupOpen = false;
      hoveredModeIdx = null;
      renderMenuBar();
      renderFooter();
      break;
    case 'open_popup':
      popupOpen = true;
      renderMenuBar();
      renderFooter();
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
      selectMenu(action.id, action.id === 'chat');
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
