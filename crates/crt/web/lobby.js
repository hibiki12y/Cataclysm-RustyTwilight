/**
 * Cataclysm: Bright Nights main-menu style front page & WebTiles lobby controller (`lobby.html`).
 *
 * Mirrors `src/main_menu.cpp`: large ASCII title, single floating curses submenu
 * popup above the centered horizontal menu bar, and white-ruled footer with
 * notice + tip of the day (or yellow creation hint).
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
  formatSurvivor,
  formatPhase,
  NEW_GAME_ITEMS,
  LOBBY_MENU_ITEMS,
  parseLobbyMessage,
  pickTipOfTheDay,
  resolveLobbyKeyAction,
  serverError,
  sortRooms,
  validateUsernameClient,
} from './lobby-protocol.js?v=cg31';
import { CharacterCreator, renderCreationMenu } from './creation.js?v=cg31';
import { creationError } from './creation-model.js?v=cg31';
import { WorldMaker } from './world.js?v=cg31';
import { WorldRefused, loadMods, worldError } from './world-model.js?v=cg31';
import { horizon } from './horizon.js?v=cg31';
import {
  getSafeStorage, loadPreferences, loadTutorial, resolveInitialLanguage, savePreferences, saveTutorial,
  tutorialRoom, validSaveId,
} from './protocol.js?v=cg31';

const LANG_KEY = 'crt_lobby_lang';

function readStoredLang(server) {
  const storage = getSafeStorage(window);
  const prefs = loadPreferences(storage);
  try {
    const previous = storage?.getItem(LANG_KEY);
    if (!prefs.language && ['en', 'ko'].includes(previous)) prefs.language = previous;
  } catch {
    // Storage can be unavailable in private browsing.
  }
  return resolveInitialLanguage(prefs, server) === 'ko' ? 'ko' : 'en';
}

function storeLang(lang) {
  languageReady = true;
  try {
    window.localStorage.setItem(LANG_KEY, lang);
    const prefs = loadPreferences(window.localStorage);
    savePreferences(window.localStorage, { ...prefs, language: lang });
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
  btnReturnDraft: document.getElementById('btn-return-draft'),
  authHint: document.getElementById('auth-hint'),
  resumeCard: document.getElementById('resume-card'),
  resumeTitle: document.getElementById('resume-title'),
  resumeActiveBox: document.getElementById('resume-active-box'),
  resumeInfo: document.getElementById('resume-info'),
  btnResumeRoom: document.getElementById('btn-resume-room'),
  savedCharacters: document.getElementById('saved-characters'),
  loadError: document.getElementById('load-error'),
  tutorialCard: document.getElementById('tutorial-card'),
  tutorialTitle: document.getElementById('tutorial-title'),
  tutorialText: document.getElementById('tutorial-text'),
  tutorialError: document.getElementById('tutorial-error'),
  btnTutorialStart: document.getElementById('btn-tutorial-start'),
  btnTutorialCreate: document.getElementById('btn-tutorial-create'),
  tutorialOffer: document.getElementById('tutorial-offer'),
  tutorialOfferText: document.getElementById('tutorial-offer-text'),
  btnOfferStart: document.getElementById('btn-offer-start'),
  btnOfferDecline: document.getElementById('btn-offer-decline'),
  resumeEmpty: document.getElementById('resume-empty'),
  playCard: document.getElementById('play-card'),
  playTitle: document.getElementById('play-title'),
  playSubhint: document.getElementById('play-subhint'),
  playUserHint: document.getElementById('play-user-hint'),
  creationList: document.getElementById('creation-list'),
  playError: document.getElementById('play-error'),
  gamesPanel: document.getElementById('games-panel'),
  gamesTitle: document.getElementById('games-title'),
  gamesCount: document.getElementById('games-count'),
  gamesSubhint: document.getElementById('games-subhint'),
  filterInput: /** @type {HTMLInputElement} */ (document.getElementById('filter-input')),
  thPlayer: document.getElementById('th-player'),
  thSurvivor: document.getElementById('th-survivor'),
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
let languageReady = false;
/** @type {'login' | 'register'} */
let authMode = 'login';
/** @type {{ id: string, name: string } | null} */
let currentUser = null;
let statusReady = false;
let guestMinutes = 0;
let guestDraftUser;
let deleting = false;
/** @type {{ room_id: string, survivor: object, save_id?: string } | null} */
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
// Keep interrupted drafts in this tab. A different account can start its
// own character, but only the original account may resume a private draft.
// Each entry holds a character, or null before that, and its world.
const pendingDrafts = new Map();
// Guest saves are ephemeral, but presets belong to this browser. Keep the
// guest identity used for a launch separate from the preset collection.
const accountKey = () => guestMinutes ? 'public-guest' : currentUser ? 'account.' + currentUser.id : 'guest';
const hasDraft = () => pendingDrafts.has(accountKey());
let loadingSave = false;
let loadAfterLogin = false;
let tutorialAfterLogin = false;
let startingTutorial = false;
let statusVersion = 0;

// BN main-menu state: only one submenu popup visible above the menu bar; Esc reveals stark title.
let activeMenu = {
  '#load': 'load', '#runs': 'runs', '#watch': 'watch', '#tutorial': 'tutorial',
}[window.location.hash] ?? 'play';
let popupOpen = true;
let selectedChoice = 0;
/** @type {number | null} */
let hoveredChoice = null;
let tipIndex = new Date().getDate();
const creator = new CharacterCreator({
  onLanguage(value) {
    lang = value;
    storeLang(value);
    renderAll();
  },
  onClose() {
    els.creationList.querySelector('.is-selected')?.focus();
  },
  onWorld: () => openWorld(creator.draft, creator.world.choice),
  explain: worldError,
  async onPlay(draft) {
    if (guestMinutes) {
      if (guestDraftUser !== currentUser?.id) throw new Error('guest_changed');
      if (activeRoom) throw new Error('room_active');
      return requestGame({ action: 'new', draft, world: creator.world?.setup ?? undefined });
    }
    if (!currentUser) return requireAccount(draft);
    if (creator.account !== accountKey()) return requireAccount(draft, true);
    // A guest can sign in to an account that already has a live survivor.
    if (activeRoom) throw new Error('room_active');
    try {
      await requestGame({ action: 'new', draft, world: creator.world?.setup ?? undefined });
    } catch (error) {
      if (error.message === 'auth' || error.message === 'account_changed') return requireAccount(draft, error.message === 'account_changed');
      throw error;
    }
  },
});
/** The character that waits while the player goes back to the world. */
let waitingDraft = null;
let creationMethod = 'custom';
const maker = new WorldMaker({
  onLanguage: creator.onLanguage,
  onClose: creator.onClose,
  onAccount(choice) {
    creator.account = accountKey();
    creator.world = { choice };
    requireAccount(waitingDraft);
  },
  onDone(world) {
    const user = currentUser?.id;
    openCharacter(waitingDraft, {
      ...world,
      reload: world.key && ((signal) => loadMods(world.mods, { user, signal })),
    });
  },
});
document.getElementById('bn-title-hero').append(horizon());

function openWorld(draft = null, choice = null, resume = false) {
  waitingDraft = draft;
  if (creator.isOpen) creator.dialog.close();
  maker.open({ lang, user: currentUser?.id ?? null, choice, resume, draft: Boolean(draft), allowGuest: Boolean(guestMinutes) });
}

function openCharacter(draft, world) {
  creator.open({ lang, account: accountKey(), method: draft ? 'resume' : creationMethod, draft, world });
}

function tr(ko, en) {
  return lang === 'ko' ? ko : en;
}

/** What each open banner says, to say it again after a change of language. */
const banners = new Map();

/** @param {string | (() => string)} say */
function setBanner(el, say) {
  const text = typeof say === 'function' ? say() : say;
  banners.set(el, say);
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
  if (guestMinutes) return tr(
    '누구나 진행 중인 게임을 관전할 수 있습니다. 게임은 본인만 조작할 수 있습니다.',
    'Anyone can watch your game. Only you can control it.',
  );
  return tr(
    '새 게임에서 시나리오와 캐릭터를 선택하세요. 로그인하면 캐릭터마다 진행 상황이 따로 저장됩니다.',
    'Choose your scenario and character in New Game. Sign in to keep a separate save for each survivor.',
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
  for (const [el, say] of banners) setBanner(el, say);
  els.langToggle.textContent = lang === 'ko' ? 'F2: EN' : 'F2: KO';
  els.btnLogout.textContent = guestMinutes
    ? tr('임시 저장 삭제', 'Delete temporary saves')
    : tr('로그아웃', 'Logout');
  els.btnAccountLogout.textContent = els.btnLogout.textContent;
  els.guestTitle.textContent = tr('임시 저장 안내', 'TEMPORARY SAVES');
  els.guestNotice.textContent = tr(
    `연결 종료 후 ${guestMinutes}분 동안 이 브라우저에서 이어할 수 있습니다.`,
    `Return in this browser within ${guestMinutes} minutes of disconnecting.`,
  );
  els.guestResume.textContent = tr(
    '가입 없이 이 브라우저의 쿠키로 캐릭터를 최대 4명까지 저장할 수 있습니다.',
    'A cookie in this browser gives you access to up to four temporary saves. No account is needed.',
  );
  els.guestClear.textContent = tr(
    `플레이 연결이 끊긴 뒤 ${guestMinutes}분이 지나거나 서버가 재시작되면 저장이 삭제됩니다. 쿠키를 지우면 다시 접근할 수 없습니다.`,
    `Saves are deleted ${guestMinutes} minutes after disconnecting or on server restart. Clearing cookies loses access.`,
  );
  els.guestShared.textContent = tr(
    '공용 기기에서는 상단의 ‘임시 저장 삭제’를 누르고 브라우저에 저장한 프리셋도 별도로 삭제하세요.',
    'On a shared device, choose “Delete temporary saves” and separately remove any presets saved in this browser.',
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
  els.resumeTitle.textContent = tr('이어하기', 'LOAD / RESUME');
  els.btnResumeRoom.textContent = tr('» 게임으로 복귀', '» Resume active game');
  els.resumeEmpty.textContent = tr('저장된 게임이 없습니다.', 'No saved games found.');
  els.playTitle.textContent = tr('새 게임', 'NEW GAME');
  els.playSubhint.textContent = statusReady
    ? tr('↑/↓ 선택 · Enter 확인', '↑/↓ Choose · Enter Confirm')
    : tr('로비에 연결하고 있습니다.', 'Connecting to the lobby.');
  els.gamesTitle.textContent = tr('실시간 관전 · NOW PLAYING', 'NOW PLAYING');
  els.gamesSubhint.textContent = tr('실시간 관전', 'Live watch');
  els.filterInput.placeholder = tr('플레이어 / 캐릭터 / 위치 검색', 'Filter by player, character or place');
  els.thPlayer.textContent = tr('플레이어', 'Player');
  els.thSurvivor.textContent = tr('캐릭터 · 직업 · 시나리오', 'Character · Profession · Scenario');
  els.thStatus.textContent = tr('HP / 상태', 'HP / Status');
  els.thProgress.textContent = tr('일차 · 턴', 'Day · Turns');
  els.thPlace.textContent = tr('위치', 'Place');
  els.thWatch.textContent = tr('관전', 'Watch');
  els.thIdle.textContent = tr('활동', 'Idle');
  els.thAction.textContent = tr('입장', 'Join');
  els.chatTitle.textContent = tr('로비 채팅', 'LOBBY CHAT');
  els.btnChatSend.textContent = tr('전송', 'Send');
  els.morgueTitle.textContent = tr('최근 기록', 'RECENT RUNS');
  els.morgueEmpty.textContent = tr('아직 기록이 없습니다.', 'No recent runs yet.');
  els.motdModalTitle.textContent = tr('오늘의 메시지', 'MOTD');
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

  // A status poll can discover a different cookie while the player is
  // signing back in. Update the live identity and keep the login form usable.
  els.guestGuide.hidden = !guestMinutes;
  els.guestNotice.hidden = !guestMinutes;
  const resumable = hasDraft();
  const needsOwner = pendingDrafts.size > 0 && !resumable;
  els.authGuestView.hidden = Boolean(currentUser) && !needsOwner;
  els.authUserView.hidden = !els.authGuestView.hidden;
  els.btnReturnDraft.hidden = !resumable;
  const onlyWorld = resumable && !pendingDrafts.get(accountKey()).draft;
  els.btnReturnDraft.textContent = onlyWorld ? tr('[Esc] 월드로 돌아가기', '[Esc] Back to the world') :
    tr('[Esc] 캐릭터로 돌아가기', '[Esc] Back to character');
  els.authHint.textContent = needsOwner ? tr(
    '만들던 캐릭터를 이어서 편집하려면 원래 계정으로 로그인하세요.',
    'Sign in to the original account to continue editing your character.',
  ) : onlyWorld ? tr(
    '고른 모드를 불러오려면 계정이 필요합니다. 로그인하거나 가입하면 이어집니다.',
    'Loading your mods needs an account. Sign in or register to go on.',
  ) : resumable ? tr(
    '로그인하거나 가입하면 만들던 캐릭터로 돌아갑니다.',
    'Sign in or register to return to your character.',
  ) : tr(
    '로그인 없이도 캐릭터를 만들고 다른 사람의 게임을 관전할 수 있습니다.',
    'Guests can create characters and watch live games without signing in.',
  );
  if (currentUser) {
    els.authUserSummary.textContent = tr(
      `로그인 계정: @${currentUser.name}`,
      `Signed in as @${currentUser.name}`,
    );
    els.userPill.hidden = false;
    els.userPill.textContent = `@${currentUser.name}`;
    els.btnLogout.hidden = false;
    els.playUserHint.textContent = currentUser.name;
    els.chatInput.disabled = !wsConnected || Boolean(guestMinutes);
    els.btnChatSend.disabled = els.chatInput.disabled;
    els.chatInput.placeholder = tr('메시지를 입력하고 Enter…', 'Type a message and press Enter…');
    els.chatHint.textContent = currentUser.name;
  } else {
    els.userPill.hidden = true;
    els.btnLogout.hidden = true;
    els.playUserHint.textContent = guestMinutes ? tr('가입 없이 플레이', 'No sign-up') :
      statusReady ? tr('게임 시작 시 로그인', 'Sign in to play') : '';
    els.chatInput.disabled = true;
    els.btnChatSend.disabled = true;
    els.chatInput.placeholder = tr('로그인 후 채팅할 수 있습니다.', 'Sign in to chat.');
    els.chatHint.textContent = tr('읽기 전용', 'Read-only');
  }
}

function menuVisible(id) {
  return (id !== 'chat' && id !== 'account') || (statusReady && !guestMinutes);
}

function renderPopupVisibility() {
  const show = (id) => popupOpen && activeMenu === id;
  els.motdPanel.hidden = !show('motd');
  els.playCard.hidden = !show('play');
  els.resumeCard.hidden = !show('load');
  els.tutorialCard.hidden = !show('tutorial');
  els.gamesPanel.hidden = !show('watch');
  els.chatPanel.hidden = !show('chat') || !menuVisible('chat');
  els.morguePanel.hidden = !show('runs');
  els.authCard.hidden = !show('account') || !menuVisible('account');
}

function renderMenuBar() {
  for (const btn of menuButtons) {
    const id = btn.dataset.menu || '';
    const item = LOBBY_MENU_ITEMS.find((m) => m.id === id);
    if (!item) continue;
    btn.hidden = !menuVisible(id);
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
    els.menuLoadFlag.hidden = !activeRoom && saves.length === 0;
  }
  renderPopupVisibility();
}

function renderFooter() {
  els.motdText.hidden = !guestMinutes && !motd;
  els.motdText.textContent = guestMinutes ? [defaultMotdText(), motd].filter(Boolean).join(' · ') : motd;
  const choiceHintIdx =
    hoveredChoice !== null
      ? hoveredChoice
      : popupOpen && activeMenu === 'play'
        ? selectedChoice
        : null;
  if (choiceHintIdx !== null && NEW_GAME_ITEMS[choiceHintIdx]) {
    const choice = NEW_GAME_ITEMS[choiceHintIdx];
    els.bnTipLine.textContent = tr(choice.hintKo, choice.hintEn);
    els.bnTipLine.classList.add('is-choice-hint');
  } else {
    els.bnTipLine.textContent = `${tr('오늘의 팁', 'Tip of the day')}: ${pickTipOfTheDay(tipIndex, lang)}`;
    els.bnTipLine.classList.remove('is-choice-hint');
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
    ['N', tr('새 게임 · 캐릭터 생성', 'New Game / Character creation')],
    ['T', tr('튜토리얼', 'Tutorial')],
    ['L', tr('이어하기 / 방 복귀', 'Load / resume room')],
    ['W', tr('실시간 관전 목록', 'Live games list')],
    ['C', tr('로비 채팅 입력', 'Lobby chat')],
    ['H', tr('최근 기록', 'Recent runs')],
    ['A', tr('계정 로그인 / 로그아웃', 'Account / sign out')],
    ['↑/↓ 1–' + NEW_GAME_ITEMS.length, tr('캐릭터 생성 방법 선택', 'Select creation method')],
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
  els.resumeActiveBox.hidden = !currentUser || !activeRoom;
  els.btnResumeRoom.dataset.saveId = activeRoom?.save_id ?? '';
  els.btnResumeRoom.disabled = !activeRoom?.save_id || loadingSave;
  if (activeRoom) els.resumeInfo.textContent = formatSurvivor(activeRoom.survivor, lang);
  // F2 rebuilds the list. Losing focus would make Enter load the newest
  // character, even if a different save with the same name was selected.
  const focused = els.savedCharacters.contains(document.activeElement) ? document.activeElement.dataset.saveId : null;
  clearElement(els.savedCharacters);
  for (const info of saves) {
    if (info.save_id === activeRoom?.save_id) continue;
    const btn = document.createElement('button');
    btn.className = 'choice-item';
    btn.type = 'button';
    btn.dataset.saveId = info.save_id;
    btn.disabled = Boolean(activeRoom) || loadingSave;
    const title = document.createElement('span');
    title.className = 'choice-title';
    title.textContent = formatSurvivor(info.survivor, lang);
    const details = document.createElement('span');
    details.className = 'save-detail';
    const mods = info.world?.mods;
    const world = [info.world?.name, mods && tr(`모드 ${mods}개`, mods === 1 ? '1 mod' : `${mods} mods`)];
    const time = new Date(info.updated_epoch * 1000).toLocaleString(lang === 'ko' ? 'ko-KR' : 'en-US');
    details.textContent = [...world, info.survivor?.location?.[lang], time].filter(Boolean).join(' · ');
    btn.append(title, details);
    btn.addEventListener('click', () => resume(info.save_id));
    els.savedCharacters.append(btn);
    if (info.save_id === focused) btn.focus();
  }
  els.resumeEmpty.hidden = Boolean(activeRoom) || saves.length > 0;
  if (!statusReady || currentUser || guestMinutes) {
    els.resumeEmpty.textContent = tr('저장된 게임이 없습니다.', 'No saved games found.');
  } else {
    els.resumeEmpty.hidden = false;
    const login = document.createElement('button');
    login.type = 'button';
    login.className = 'btn btn-accent';
    login.textContent = tr('로그인하여 저장 불러오기', 'Sign in to load a character');
    login.addEventListener('click', signInToLoad);
    els.resumeEmpty.replaceChildren(login);
  }
}

/** The way into the tutorial. */
function renderTutorial() {
  const { offered, done } = loadTutorial(getSafeStorage(window));
  els.tutorialTitle.textContent = tr('튜토리얼', 'TUTORIAL');
  els.tutorialText.textContent = guestMinutes
    ? tr(
      '걷기부터 살아남기까지, 짧은 장으로 나누어 직접 해 보며 배웁니다. 가입하지 않아도 되고, 여기서는 죽어도 잃는 것이 없습니다.',
      'From the first steps to staying alive, in short chapters that you play yourself. No account needed, and nothing is lost when you die here.',
    )
    : tr(
      '걷기부터 살아남기까지, 짧은 장으로 나누어 직접 해 보며 배웁니다. 여기서는 죽어도 잃는 것이 없습니다.',
      'From the first steps to staying alive, in short chapters that you play yourself. Nothing is lost when you die here.',
    );
  els.btnTutorialStart.textContent = startingTutorial ? tr('여는 중…', 'Opening…')
    : done.length ? tr('이어서 배우기', 'Go on learning') : tr('튜토리얼 시작', 'Start the tutorial');
  els.btnTutorialCreate.textContent = tr('내 캐릭터 만들기', 'Make my own survivor');
  // Only a browser without any trace of a campaign gets the first-visit offer.
  els.tutorialOffer.hidden = offered || Boolean(activeRoom) || saves.length > 0 || pendingDrafts.size > 0;
  els.tutorialOfferText.textContent = guestMinutes
    ? tr('이 게임이 처음인가요? 가입 없이 바로 배울 수 있습니다.',
      'New to this game? You can learn it right away, without an account.')
    : tr('이 게임이 처음인가요? 짧은 튜토리얼로 조작을 익힐 수 있습니다.',
      'New to this game? Learn the controls in short tutorial chapters.');
  els.btnOfferStart.textContent = startingTutorial ? tr('여는 중…', 'Opening…') : tr('튜토리얼 시작', 'Start the tutorial');
  els.btnOfferDecline.textContent = tr('괜찮습니다', 'No, thanks');
  els.btnTutorialStart.disabled = els.btnOfferStart.disabled = startingTutorial;
}

function declineTutorial() {
  const storage = getSafeStorage(window);
  saveTutorial(storage, { ...loadTutorial(storage), offered: true });
  renderTutorial();
  els.creationList.querySelector('.is-selected')?.focus();
}

function signInForTutorial() {
  tutorialAfterLogin = true;
  loadAfterLogin = false;
  setAuthMode('login');
  selectMenu('account', true);
}

async function startTutorial() {
  if (startingTutorial || creator.isOpen) return;
  if (!currentUser && !guestMinutes) return signInForTutorial();
  startingTutorial = true;
  setBanner(els.tutorialError, '');
  selectMenu('tutorial');
  const storage = getSafeStorage(window);
  const known = loadTutorial(storage);
  saveTutorial(storage, { ...known, offered: true });
  renderTutorial();
  try {
    const res = await fetch('/api/lobby/play', {
      method: 'POST', credentials: 'same-origin', redirect: 'error',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ action: 'tutorial', done: known.done, expected_user: currentUser?.id ?? null }),
    });
    const data = await res.json().catch(() => ({}));
    if (res.status === 401 && !guestMinutes) {
      startingTutorial = false;
      currentUser = null;
      await fetchStatus();
      return signInForTutorial();
    }
    if (guestMinutes && res.status === 503) throw new Error('lobby_full');
    if (!res.ok || !data.ok || !tutorialRoom(data.room_id) || !validSaveId(data.save_id)) {
      throw new Error(data.error || 'offline');
    }
    navigateTo(`/play?room=${encodeURIComponent(data.room_id)}&role=player&save_id=${data.save_id}`);
  } catch (error) {
    if (error.message === 'account_changed') fetchStatus();
    setBanner(els.tutorialError, () => (['account_changed', 'lobby_full'].includes(error.message)
      ? creationError(error.message, lang)
      : tr('튜토리얼을 열지 못했습니다. 잠시 후 다시 시도하세요.', 'Could not open the tutorial. Please try again later.')));
  } finally {
    startingTutorial = false;
    renderTutorial();
  }
}

/** After the tutorial: a survivor that is good for a beginner. */
function openSuggestion() {
  if (activeRoom || hasDraft()) return openCreation(0);
  guestDraftUser = currentUser?.id;
  creator.open({ lang, account: accountKey(), method: 'beginner' });
}

function renderChoices() {
  if (!statusReady) return;
  renderCreationMenu(els.creationList, lang, selectedChoice, openCreation, (index) => {
    hoveredChoice = index;
    renderFooter();
  });
}

function openCreation(index) {
  const choice = NEW_GAME_ITEMS[index];
  if (!statusReady || !choice || creator.isOpen || maker.isOpen || els.btnAuthSubmit.disabled || loadingSave || deleting) return;
  if (hasDraft()) return returnToDraft();
  selectedChoice = index;
  hoveredChoice = null;
  setBanner(els.playError, '');
  if (activeRoom) {
    selectMenu('load');
    setBanner(els.loadError, () => creationError('room_active', lang));
    return;
  }
  renderChoices();
  renderFooter();
  guestDraftUser = currentUser?.id;
  creationMethod = choice.id;
  // Play Now takes the world of the server and asks nothing.
  if (choice.id === 'default' || choice.id === 'instant') openCharacter(null, null);
  else openWorld();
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
    els.gamesEmpty.textContent = guestMinutes ? tr(
      '진행 중인 게임이 없습니다. 새 게임에서 캐릭터를 만들어 보세요.',
      'No active games yet. Choose New Game to create a character.',
    ) : tr(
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

    const tdSurvivor = document.createElement('td');
    tdSurvivor.textContent = formatSurvivor(room.survivor, lang);
    row.appendChild(tdSurvivor);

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
      `D${room.day ?? 1} ${room.clock?.[lang] ?? '—'} · ${room.turns ?? 0}턴`,
      `D${room.day ?? 1} ${room.clock?.[lang] ?? '—'} · T${room.turns ?? 0}`,
    );
    row.appendChild(tdProg);

    const tdPlace = document.createElement('td');
    tdPlace.className = 'mono';
    tdPlace.textContent = room.place?.[lang] ?? '—';
    row.appendChild(tdPlace);

    const tdWatch = document.createElement('td');
    tdWatch.dataset.label = tr('관전', 'Watch');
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
      btnPlay.dataset.saveId = activeRoom?.save_id ?? '';
      btnPlay.disabled = !activeRoom?.save_id;
      btnPlay.addEventListener('click', resumeRoom);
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
    left.textContent = `${entry.player} · ${formatSurvivor(entry.survivor, lang)}`;

    const right = document.createElement('span');
    const outClass =
      entry.outcome === 'dead'
        ? 'morgue-outcome-dead'
        : ['victory', 'sacrificed'].includes(entry.outcome)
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
  renderTutorial();
  renderMenuBar();
  renderChoices();
  renderRooms();
  renderChat();
  renderMorgue();
  renderMotdContent();
  renderFooter();
}

function selectMenu(id, activate = false, toggleIfSame = false) {
  if (!menuVisible(id)) return;
  if (toggleIfSame && activeMenu === id && popupOpen) {
    popupOpen = false;
    renderMenuBar();
    renderFooter();
    return;
  }
  activeMenu = id;
  popupOpen = true;
  if (id === 'load' && activate) {
    if (activeRoom) return resumeRoom();
    if (currentUser && saves.length) return resume(saves[0].save_id);
    if (!currentUser && menuVisible('account')) return signInToLoad();
  }
  if (id === 'play' && activate) return openCreation(selectedChoice);
  if (id === 'tutorial' && activate) return startTutorial();
  renderMenuBar();
  renderFooter();
  if (id === 'watch' && activate) {
    queueMicrotask(() => els.filterInput.focus());
  } else if (id === 'chat' && activate && !els.chatInput.disabled) {
    queueMicrotask(() => els.chatInput.focus());
  } else if (id === 'account' && activate) {
    // WebKit can still treat the page as inert in the microtask after a
    // modal closes. Wait for layout without taking focus back from the user.
    const previous = document.activeElement;
    requestAnimationFrame(() => {
      if (els.authCard.hidden || creator.isOpen ||
          (document.activeElement !== previous && document.activeElement !== document.body)) return;
      if (!els.authGuestView.hidden) els.inputUsername.focus();
      else if (hasDraft()) els.btnReturnDraft.focus();
      else els.btnAccountLogout.focus();
    });
  }
}

function stepMenu(delta) {
  const visible = LOBBY_MENU_ITEMS.filter((m) => menuVisible(m.id));
  const idx = visible.findIndex((m) => m.id === activeMenu);
  const base = idx >= 0 ? idx : 0;
  const next = (base + delta + visible.length) % visible.length;
  activeMenu = visible[next].id;
  popupOpen = true;
  hoveredChoice = null;
  renderMenuBar();
  menuButtons.find((btn) => btn.dataset.menu === activeMenu)?.focus();
  renderFooter();
}

function selectChoice(index) {
  selectedChoice = index;
  hoveredChoice = null;
  renderChoices();
  els.creationList.children[index]?.focus();
  renderFooter();
}

async function fetchStatus() {
  const version = ++statusVersion;
  try {
    const res = await fetch('/api/lobby/status', {
      cache: 'no-store',
      credentials: 'same-origin',
      redirect: 'error',
    });
    if (!res.ok) return;
    const data = await res.json();
    if (version !== statusVersion) return;
    const minutes = Number.isFinite(data.guest_idle_seconds) && data.guest_idle_seconds > 0
      ? Math.ceil(data.guest_idle_seconds / 60) : 0;
    const refreshMenu = !statusReady || minutes !== guestMinutes;
    statusReady = true;
    guestMinutes = minutes;
    if (!languageReady && !creator.isOpen) {
      languageReady = true;
      lang = readStoredLang(data.lang);
    }
    if (refreshMenu) {
      renderStaticText();
      renderChoices();
    }
    if (typeof data.version === 'string') {
      els.versionBadge.textContent = `v${data.version}`;
    }
    connectedUsers = Number(data.connected_users) || 0;
    maxUsers = Number(data.max_users) || DEFAULT_MAX_USERS;
    motd = typeof data.motd === 'string' ? data.motd : '';
    const previousUser = currentUser?.id;
    currentUser = data.user && typeof data.user.id === 'string' ? data.user : null;
    // A login in another tab changes the shared cookie, not the identity
    // bound to the existing lobby socket. Disable chat until it reconnects.
    if (previousUser !== currentUser?.id && lobbyWs) {
      els.chatInput.value = '';
      setBanner(els.chatError, '');
      connectLobbyWs();
    }
    if (guestMinutes) {
      if (!menuVisible(activeMenu)) activeMenu = 'play';
    } else if (currentUser && !previousUser && activeMenu === 'account' && !pendingDrafts.size) {
      activeMenu = loadAfterLogin ? 'load' : 'play';
      loadAfterLogin = false;
    } else if (!currentUser && previousUser) {
      activeMenu = 'account';
      setAuthMode('login');
    }
    const previousSave = activeRoom?.save_id;
    activeRoom = data.active_room && typeof data.active_room.room_id === 'string' ? data.active_room : null;
    rooms = Array.isArray(data.rooms) ? data.rooms : [];
    saves = Array.isArray(data.saves) ? data.saves : [];
    if (!guestMinutes && creator.isOpen && !creator.busy && creator.account !== 'guest' && creator.account !== accountKey()) {
      if (creator.tabs?.isConnected) requireAccount(creator.draft, true);
      else creator.close();
    }
    if (maker.isOpen && maker.user && maker.user !== currentUser?.id) maker.close();
    renderHeader();
    renderTutorial();
    renderMenuBar();
    renderRooms();
    if (!els.resumeCard.contains(document.activeElement) || previousUser !== currentUser?.id ||
        previousSave !== activeRoom?.save_id) renderResumeCard();
    renderMotdContent();
    renderFooter();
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
      if (!statusReady && msg.type === 'welcome') fetchStatus();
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
        // Public updates have no private save key. On a room transition,
        // fetch the owner's current save before enabling the Play button.
        if (Boolean(own) !== Boolean(activeRoom)) {
          activeRoom = own ? { room_id: own.room_id, survivor: own.survivor } : null;
          fetchStatus();
        }
      } else {
        activeRoom = null;
      }
      renderHeader();
      if (!els.resumeCard.contains(document.activeElement)) renderResumeCard();
      renderMenuBar();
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
      setBanner(els.chatError, () => serverError(msg.error, lang));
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

function setAuthMode(mode) {
  authMode = mode;
  els.tabLogin.classList.toggle('active', mode === 'login');
  els.tabRegister.classList.toggle('active', mode === 'register');
  els.inputPassword.autocomplete = mode === 'login' ? 'current-password' : 'new-password';
  els.inputPassword.value = '';
  setBanner(els.authError, '');
  renderStaticText();
}

function signInToLoad() {
  loadAfterLogin = true;
  tutorialAfterLogin = false;
  setAuthMode('login');
  selectMenu('account', true);
}

function returnToDraft() {
  const owner = accountKey();
  const pending = pendingDrafts.get(owner);
  if (!pending) return;
  pendingDrafts.delete(owner);
  loadAfterLogin = false;
  tutorialAfterLogin = false;
  activeMenu = 'play';
  popupOpen = true;
  setAuthMode('login');
  renderAll();
  // The mods load again, because their place may be gone by now. A guest
  // chose them before the account could load them.
  if (pending.world) openWorld(pending.draft, pending.world.choice, true);
  else openCharacter(pending.draft, null);
}

async function submitAuth() {
  if (!menuVisible('account') || els.btnAuthSubmit.disabled) return;
  setBanner(els.authError, '');
  const uCheck = validateUsernameClient(els.inputUsername.value);
  if (!uCheck.ok) {
    setBanner(els.authError, () => tr(uCheck.errorKo, uCheck.errorEn));
    return;
  }
  const password = els.inputPassword.value;
  if (password.length < 4) {
    setBanner(els.authError, () => tr('비밀번호는 4자 이상 입력하세요.', 'Password must be at least 4 characters.'));
    return;
  }
  els.btnAuthSubmit.disabled = els.tabLogin.disabled = els.tabRegister.disabled = true;
  els.btnReturnDraft.disabled = true;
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
      setBanner(els.authError, () => serverError(data.error, lang) || tr('인증에 실패했습니다.', 'Authentication failed.'));
      return;
    }
    ++statusVersion;
    closeLobbySocket();
    currentUser = data.user;
    // Only an explicit sign-in claims a guest's work. Pin it before the
    // status request, which may already reflect a login in another tab.
    if (currentUser && pendingDrafts.has('guest') && !hasDraft()) {
      pendingDrafts.set(accountKey(), pendingDrafts.get('guest'));
      pendingDrafts.delete('guest');
    }
    setAuthMode('login');
    const launchTutorial = tutorialAfterLogin && !hasDraft();
    activeMenu = launchTutorial ? 'tutorial' : loadAfterLogin ? 'load' : 'play';
    loadAfterLogin = false;
    tutorialAfterLogin = false;
    popupOpen = true;
    saves = Array.isArray(data.saves) ? data.saves : [];
    activeRoom = data.active_room ?? null;
    renderAll();
    await fetchStatus();
    connectLobbyWs();
    if (launchTutorial && currentUser) {
      startTutorial();
    } else if (hasDraft() && currentUser) {
      returnToDraft();
    } else if (activeRoom) selectMenu('load');
  } catch {
    setBanner(els.authError, () => tr('서버에 연결할 수 없습니다.', 'Cannot reach server.'));
  } finally {
    els.btnAuthSubmit.disabled = els.tabLogin.disabled = els.tabRegister.disabled = false;
    els.btnReturnDraft.disabled = false;
  }
}

function requireAccount(draft, changed = false) {
  ++statusVersion;
  pendingDrafts.set(creator.account, { draft, world: creator.world });
  loadAfterLogin = false;
  if (creator.busy) creator.dialog.close();
  else if (creator.isOpen) creator.close();
  creator.dialog.replaceChildren();
  // A rejected launch invalidates the old identity. A status poll that
  // already found the replacement user has fresh permissions and saves.
  if (currentUser && creator.account === accountKey()) {
    currentUser = null;
    activeRoom = null;
    saves = [];
    fetchStatus();
  }
  setAuthMode('login');
  renderHeader();
  renderResumeCard();
  selectMenu('account', true);
  if (changed) setBanner(els.authError, () => creationError('account_changed', lang));
}

async function requestGame(payload) {
  const expected = currentUser?.id ?? null;
  if (!expected && (!guestMinutes || payload.action !== 'new')) {
    throw new Error(guestMinutes ? 'guest_expired' : 'auth');
  }
  const res = await fetch('/api/lobby/play', {
    method: 'POST', credentials: 'same-origin', redirect: 'error',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ ...payload, expected_user: expected }),
  });
  const data = await res.json().catch(() => ({}));
  if (guestMinutes && (res.status === 401 || data.error === 'account_changed')) {
    await fetchStatus();
    throw new Error(currentUser ? 'guest_changed' : 'guest_expired');
  }
  if (res.status === 401) throw new Error('auth');
  if (guestMinutes && res.status === 503) throw new Error('lobby_full');
  if (!res.ok || !data.ok || !validSaveId(data.save_id) ||
      (payload.action === 'resume' && data.save_id !== payload.save_id)) throw new WorldRefused(data);
  if (expected) {
    if (data.room_id !== expected) throw new Error('offline');
  } else {
    // Check that the browser accepted the secure guest cookie before
    // discarding the draft. Never navigate to a room from a different tab.
    const status = await fetch('/api/lobby/status', {
      cache: 'no-store', credentials: 'same-origin', redirect: 'error',
    });
    if (!status.ok) throw new Error('offline');
    const owner = (await status.json()).user?.id;
    if (!owner) throw new Error('cookie_required');
    if (owner !== data.room_id) throw new Error('guest_changed');
  }
  navigateTo(`/play?room=${encodeURIComponent(data.room_id)}&role=player&save_id=${data.save_id}`);
}

function resumeRoom(event) {
  const id = event ? event.currentTarget.dataset.saveId : activeRoom?.save_id;
  if (validSaveId(id)) return resume(id);
}

async function resume(saveId) {
  if (loadingSave || deleting || creator.isOpen) return;
  loadingSave = true;
  setBanner(els.loadError, '');
  renderResumeCard();
  try {
    await requestGame({ action: 'resume', save_id: saveId });
  } catch (error) {
    if (error.message === 'auth' || error.message === 'account_changed') {
      await fetchStatus();
      if (!currentUser) signInToLoad();
      else setBanner(els.loadError, () => creationError('account_changed', lang));
    }
    else {
      if (error.message === 'room_active') await fetchStatus();
      setBanner(els.loadError, () => worldError(error.answer, lang) ?? creationError(error.message, lang));
    }
  } finally {
    loadingSave = false;
    renderResumeCard();
  }
}

function sendChat() {
  setBanner(els.chatError, '');
  if (guestMinutes || !currentUser || !lobbyWs || lobbyWs.readyState !== WebSocket.OPEN) {
    return;
  }
  const text = els.chatInput.value.trim();
  if (!text) return;
  lobbyWs.send(JSON.stringify({ type: 'chat', text, expected_user: currentUser.id }));
  els.chatInput.value = '';
}

async function doLogout() {
  if (!currentUser || deleting || loadingSave || creator.isOpen) return;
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
  deleting = true;
  ++statusVersion;
  try {
    const res = await fetch('/api/lobby/logout', {
      method: 'POST',
      credentials: 'same-origin',
      redirect: 'error',
      ...(guestMinutes ? {
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ expected_user: currentUser.id }),
      } : {}),
    });
    if (guestMinutes && res.status === 409) {
      await fetchStatus();
      selectMenu('play');
      setBanner(els.playError, creationError(currentUser ? 'guest_changed' : 'guest_expired', lang));
      return;
    }
    if (guestMinutes) {
      if (!res.ok || !(await res.json()).ok) throw new Error('offline');
    } else if (!res.ok && res.status !== 401) throw new Error('offline');
  } catch {
    if (guestMinutes) {
      selectMenu('play');
      setBanner(els.playError, tr('임시 저장 삭제를 확인하지 못했습니다. 다시 시도하세요.', 'Could not confirm deletion. Please try again.'));
    } else {
      selectMenu('account');
      els.authUserSummary.textContent = tr('로그아웃하지 못했습니다. 다시 시도하세요.', 'Could not sign out. Try again.');
    }
    return;
  } finally {
    deleting = false;
  }
  ++statusVersion;
  currentUser = null;
  activeRoom = null;
  activeMenu = guestMinutes ? 'play' : 'account';
  popupOpen = true;
  saves = [];
  setBanner(els.playError, '');
  setBanner(els.loadError, '');
  loadAfterLogin = false;
  setAuthMode('login');
  renderAll();
  connectLobbyWs();
}

for (const btn of menuButtons) {
  btn.addEventListener('click', () => {
    const id = btn.dataset.menu || '';
    if (!id) return;
    // One click is all it takes to start learning.
    if (id === 'tutorial') return startTutorial();
    selectMenu(id, false, id !== 'play');
  });
}

els.bnTipLine.addEventListener('click', () => {
  if (hoveredChoice !== null || (popupOpen && activeMenu === 'play')) return;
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

els.tabLogin.addEventListener('click', () => setAuthMode('login'));
els.tabRegister.addEventListener('click', () => setAuthMode('register'));
els.btnReturnDraft.addEventListener('click', returnToDraft);

els.btnAuthSubmit.addEventListener('click', submitAuth);
els.inputUsername.addEventListener('keydown', (e) => {
  if (!e.isComposing && !e.repeat && e.key === 'Enter') submitAuth();
});
els.inputPassword.addEventListener('keydown', (e) => {
  if (!e.isComposing && !e.repeat && e.key === 'Enter') submitAuth();
});

els.btnLogout.addEventListener('click', doLogout);
els.btnAccountLogout.addEventListener('click', doLogout);

els.btnResumeRoom.addEventListener('click', resumeRoom);
els.btnTutorialStart.addEventListener('click', startTutorial);
els.btnTutorialCreate.addEventListener('click', openSuggestion);
els.btnOfferStart.addEventListener('click', startTutorial);
els.btnOfferDecline.addEventListener('click', declineTutorial);

els.filterInput.addEventListener('input', renderRooms);
els.btnChatSend.addEventListener('click', sendChat);
els.chatInput.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') sendChat();
});

window.addEventListener('keydown', (e) => {
  if (creator.isOpen || maker.isOpen || e.defaultPrevented || e.isComposing) return;
  const target = /** @type {HTMLElement | null} */ (e.target);
  const tag = target?.tagName?.toUpperCase() ?? '';
  const inInput = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
  const action = resolveLobbyKeyAction(e, {
    inInput,
    popupOpen,
    motdOpen: popupOpen && activeMenu === 'motd',
    activeMenu,
    guestMode: Boolean(guestMinutes),
  });
  if (!action || (e.key === 'Enter' && target?.tagName === 'BUTTON' && !target.classList.contains('bn-menu-btn'))) return;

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
      if (activeMenu === 'account' && hasDraft()) {
        if (!els.btnAuthSubmit.disabled) returnToDraft();
        break;
      }
      loadAfterLogin = false;
      popupOpen = false;
      hoveredChoice = null;
      renderMenuBar();
      renderFooter();
      break;
    case 'open_popup':
      popupOpen = true;
      renderMenuBar();
      renderFooter();
      break;
    case 'open_creation':
      if (!e.repeat) openCreation(action.index);
      break;
    case 'menu_step':
      stepMenu(action.delta);
      break;
    case 'creation_step':
      selectChoice((selectedChoice + action.delta + NEW_GAME_ITEMS.length) % NEW_GAME_ITEMS.length);
      break;
    case 'pick_creation':
      if (action.index >= 0 && action.index < NEW_GAME_ITEMS.length) {
        selectChoice(action.index);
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
fetchStatus().then(() => {
  connectLobbyWs();
  if (window.location.hash !== '#create') return;
  // A reload must not throw away what the player has changed since.
  window.history.replaceState(null, '', '/');
  openSuggestion();
});
window.setInterval(fetchStatus, 15_000);
