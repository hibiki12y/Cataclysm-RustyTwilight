/**
 * Pure, testable helpers for the Cataclysm: BN front-page style CRT lobby UI.
 */

export const DEFAULT_MAX_USERS = 32;

/** Exact 6-line CATACLYSM ASCII art from `data/title/en.title` (<= 80 chars/line). */
export const BN_TITLE_ART_TOP = Object.freeze([
  '   _________            __                   .__                                ',
  '   \\_   ___ \\ _____   _/  |_ _____     ____  |  |   ___.__   ______  _____      ',
  '   /    \\  \\/ \\__  \\  \\   __\\\\__  \\  _/ ___\\ |  |  <   |  | /  ___/ /     \\     ',
  '   \\     \\____ / __ \\_ |  |   / __ \\_\\  \\___ |  |__ \\___  | \\___ \\ |  Y Y  \\    ',
  '    \\______  /(____  / |__|  (____  / \\___  >|____/ / ____|/____  >|__|_|  /    ',
  '           \\/      \\/             \\/      \\/        \\/          \\/       \\/     ',
]);

/** Matching 8-line Rusty Twilight subtitle ASCII art (<= 80 chars/line). */
export const BN_TITLE_ART_SUB = Object.freeze([
  '     _____           _           _____          _ _ _       _     _             ',
  '    |  __ \\         | |         |_   _|        (_) (_)     | |   | |            ',
  '    | |__) |   _ ___| |_ _   _    | |__      __ _| |_  __ _| |__ | |_           ',
  "    |  _  / | | / __| __| | | |   | |\\ \\ /\\ / /| | | |/ _` | '_ \\| __|          ",
  '    | | \\ \\ |_| \\__ \\ |_| |_| |   | | \\ V  V / | | | | (_| | | | | |_           ',
  '    |_|  \\_\\__,_|___/\\__|\\__, |   \\_/  \\_/\\_/  |_|_|_|\\__, |_| |_|\\__|          ',
  '                          __/ |                        __/ |                    ',
  '                         |___/                        |___/                     ',
]);

/** Horizontal BN main menu items matching `src/main_menu.cpp:487-495`. */
export const LOBBY_MENU_ITEMS = Object.freeze([
  Object.freeze({ id: 'motd', key: 'm', labelKo: '공지', labelEn: 'MOTD', hotIdxEn: 0 }),
  Object.freeze({ id: 'play', key: 'n', labelKo: '새 게임', labelEn: 'New Game', hotIdxEn: 0 }),
  Object.freeze({ id: 'tutorial', key: 't', labelKo: '튜토리얼', labelEn: 'Tutorial', hotIdxEn: 0 }),
  Object.freeze({ id: 'load', key: 'l', labelKo: '이어하기', labelEn: 'Load', hotIdxEn: 0 }),
  Object.freeze({ id: 'watch', key: 'w', labelKo: '실시간 관전', labelEn: 'Watch', hotIdxEn: 0 }),
  Object.freeze({ id: 'chat', key: 'c', labelKo: '로비 채팅', labelEn: 'Chat', hotIdxEn: 0 }),
  Object.freeze({ id: 'runs', key: 'h', labelKo: '최근 기록', labelEn: 'History', hotIdxEn: 0 }),
  Object.freeze({ id: 'account', key: 'a', labelKo: '계정', labelEn: 'Account', hotIdxEn: 0 }),
]);

/** Bilingual survival tips adapted from `data/raw/tips.json`. */
export const LOBBY_TIPS = Object.freeze([
  Object.freeze({
    ko: '불은 특히 연료가 많은 곳에서 쉽게 번집니다.',
    en: 'Fires can spread easily, especially with abundance of fuel.',
  }),
  Object.freeze({
    ko: '빛 자체는 좀비를 끌어들이지 않습니다. 시야, 소음, 냄새가 원인입니다.',
    en: "Light itself doesn't draw zombies, it's sight, noise or smell.",
  }),
  Object.freeze({
    ko: '차가운 음식은 더 오래 보관됩니다. 서늘한 지하실을 찾아 활용하세요.',
    en: 'Cold food lasts longer. Find a cool basement or make a root cellar.',
  }),
  Object.freeze({
    ko: '죽음도 경험의 일부입니다. 배운 것으로 다시 도전하세요.',
    en: "Dying is part of the experience. Try again with what you've learned.",
  }),
  Object.freeze({
    ko: '지하 공간(지하실, 동굴)은 일 년 내내 서늘한 온도를 유지합니다.',
    en: 'Underground spaces like basements or caves stay cool year-round.',
  }),
  Object.freeze({
    ko: '불리한 싸움은 피하세요. 살아남기 위해 도망치는 것은 부끄러운 일이 아닙니다.',
    en: "Don't fight against the odds. There's no shame in running to survive.",
  }),
  Object.freeze({
    ko: '대부분의 장소에는 문 말고도 드나들 수 있는 길이 있습니다.',
    en: 'A door is not the only way in or out of most places.',
  }),
  Object.freeze({
    ko: '생존의 우선순위: 은신처, 물, 식량, 그리고 나머지 전부.',
    en: 'Survival order: shelter, water, food, then everything else.',
  }),
  Object.freeze({
    ko: '방어구와 구속도의 균형을 맞추세요. 배낭을 내려두는 것만으로도 근접전이 쉬워집니다.',
    en: 'Balance armor versus encumbrance. Even dropping a backpack can help in melee.',
  }),
  Object.freeze({
    ko: '근접전이 두렵다면 물건을 던지거나 창 같은 리치 무기를 활용하세요.',
    en: 'Scared of melee? Throw some things at enemies and use reach weapons like spears.',
  }),
  Object.freeze({
    ko: '상처는 시간이 지나면 낫습니다. 붕대와 소독약을 쓰면 훨씬 빨라집니다.',
    en: 'Wounds heal over time. Bandages and antiseptic speed that up.',
  }),
  Object.freeze({
    ko: '좀비에게 붙잡히지 마세요. 물린 상처는 감염될 수 있습니다.',
    en: "Don't get grabbed by zombies. Their bites can be infectious.",
  }),
]);

/** Ways to build a survivor. All enter the same BN scenario resolver. */
export const NEW_GAME_ITEMS = Object.freeze([
  { id: 'custom', key: 'u', ko: '직접 만들기', en: 'Custom character',
    hintKo: '시나리오와 직업을 고르고 능력치, 특성, 바이오닉, 기술을 설정합니다.',
    hintEn: 'Choose a scenario and profession, then set stats, traits, bionics and skills.' },
  { id: 'preset', key: 'p', ko: '프리셋 불러오기', en: 'Preset character',
    hintKo: '이 브라우저에 저장한 캐릭터로 새 세계에서 시작합니다.',
    hintEn: 'Use a character saved in this browser to start in a new world.' },
  { id: 'random', key: 'r', ko: '무작위 캐릭터', en: 'Random character',
    hintKo: '시나리오와 캐릭터를 무작위로 뽑은 뒤 수정할 수 있습니다.',
    hintEn: 'Roll a scenario and survivor, then review or edit the result.' },
  { id: 'default', key: 'd', ko: '바로 시작 · 기본 시나리오', en: 'Play now · Default scenario',
    hintKo: '이 세계의 기본 시나리오에서 무작위 생존자로 바로 시작합니다.',
    hintEn: 'Start immediately with a random survivor in this world’s default scenario.' },
  { id: 'instant', key: 'o', ko: '바로 시작 · 무작위 시나리오', en: 'Play now · Random scenario',
    hintKo: '시나리오와 생존자를 모두 무작위로 뽑아 바로 시작합니다.',
    hintEn: 'Start immediately with a random scenario and survivor.' },
].map(Object.freeze));

const MENU_HOTKEY_MAP = new Map(LOBBY_MENU_ITEMS.map((item) => [item.key, item.id]));
const USERNAME_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{1,23}$/;

/**
 * Picks a deterministic survival tip in the active language.
 * @param {number} seedIndex
 * @param {string} [lang='ko']
 * @returns {string}
 */
export function pickTipOfTheDay(seedIndex, lang = 'ko') {
  const n = LOBBY_TIPS.length;
  const idx = Number.isFinite(seedIndex) ? ((Math.trunc(seedIndex) % n) + n) % n : 0;
  const entry = LOBBY_TIPS[idx];
  return lang === 'ko' ? entry.ko : entry.en;
}

/**
 * Builds an ASCII capacity gauge bar (`[|||.................]`) without inline styles.
 * @param {number} connected
 * @param {number} max
 * @param {number} [width=20]
 * @returns {{ bar: string, pct: number, level: 'good' | 'warn' | 'full' }}
 */
export function formatCapacityBar(connected, max, width = 20) {
  const c = Math.max(0, Number.isFinite(connected) ? Math.floor(connected) : 0);
  const m = Math.max(1, Number.isFinite(max) ? Math.floor(max) : DEFAULT_MAX_USERS);
  const w = Math.max(4, Number.isFinite(width) ? Math.floor(width) : 20);
  const clamped = Math.min(c, m);
  const pct = Math.min(100, Math.round((clamped / m) * 100));
  const filled = c >= m ? w : Math.min(w, Math.round((clamped / m) * w));
  const level = c >= m ? 'full' : pct >= 75 ? 'warn' : 'good';
  return {
    bar: `[${'|'.repeat(filled)}${'.'.repeat(w - filled)}]`,
    pct,
    level,
  };
}

/**
 * Pure keyboard dispatcher for the BN-style lobby front page.
 * @param {{ key?: string, ctrlKey?: boolean, metaKey?: boolean, altKey?: boolean }} event
 * @param {{ inInput?: boolean, popupOpen?: boolean, motdOpen?: boolean, activeMenu?: string, guestMode?: boolean }} state
 * @returns {Record<string, any> | null}
 */
export function resolveLobbyKeyAction(event, state = {}) {
  const key = typeof event?.key === 'string' ? event.key : '';
  if (!key) return null;

  if (state.inInput) {
    return key === 'Escape' ? { type: 'blur_input' } : null;
  }

  if (event.ctrlKey || event.metaKey || event.altKey) {
    return null;
  }

  if (key === 'F2') {
    return { type: 'toggle_lang' };
  }

  if (key === 'Escape') {
    if (state.motdOpen) return { type: 'close_motd' };
    if (state.popupOpen) return { type: 'close_popup' };
    return null;
  }

  const lower = key.toLowerCase();

  if (state.motdOpen) {
    if (key === 'Enter' || key === ' ' || lower === 'm') {
      return { type: 'close_motd' };
    }
    return null;
  }

  if (key === 'ArrowLeft') return { type: 'menu_step', delta: -1 };
  if (key === 'ArrowRight') return { type: 'menu_step', delta: 1 };

  const inPlay = state.activeMenu === 'play' && state.popupOpen !== false;
  if (inPlay) {
    if (key === 'ArrowUp' || lower === 'k') return { type: 'creation_step', delta: -1 };
    if (key === 'ArrowDown' || lower === 'j') return { type: 'creation_step', delta: 1 };
    const index = NEW_GAME_ITEMS.findIndex((entry) => entry.key === lower);
    if (index >= 0) return { type: 'open_creation', index };
    if (/^[1-9]$/.test(key) && Number(key) <= NEW_GAME_ITEMS.length) {
      return { type: 'pick_creation', index: Number(key) - 1 };
    }
  }

  if (key === 'Enter') {
    return state.popupOpen === false ? { type: 'open_popup' } : { type: 'activate_menu' };
  }

  const menuId = MENU_HOTKEY_MAP.get(lower);
  if (state.guestMode && (menuId === 'account' || menuId === 'chat')) return null;
  if (menuId) {
    return { type: 'select_menu', id: menuId };
  }

  return null;
}

// The lobby server answers in English. These are its refusals.
const SERVER_ERRORS_KO = new Map([
  ['Invalid username or password.', '아이디 또는 비밀번호가 올바르지 않습니다.'],
  ['Too many failed login attempts. Please wait a moment.', '로그인에 여러 번 실패했습니다. 잠시 후 다시 시도하세요.'],
  ['That username is already registered.', '이미 등록된 아이디입니다.'],
  ['Password must be between 4 and 128 characters.', '비밀번호는 4~128자여야 합니다.'],
  ['Account limit reached.', '더 이상 계정을 만들 수 없습니다.'],
  ['Too many active sessions.', '접속한 곳이 너무 많습니다.'],
  ['Sign in to chat in the lobby.', '채팅하려면 로그인하세요.'],
  ['Message cannot be empty.', '메시지를 입력하세요.'],
  ['Message is too long (max 300 characters).', '메시지는 300자까지 쓸 수 있습니다.'],
  ['Please wait before sending another message.', '잠시 후에 다시 보내세요.'],
]);

/** A refusal of the server in the language of the page. */
export function serverError(text, lang = 'ko') {
  return (lang === 'ko' && SERVER_ERRORS_KO.get(text)) || text;
}

/**
 * Validates a lobby username using the same rules enforced by `auth.rs`.
 * @param {unknown} raw
 * @returns {{ ok: boolean, errorKo?: string, errorEn?: string, value?: string }}
 */
export function validateUsernameClient(raw) {
  if (typeof raw !== 'string') {
    return {
      ok: false,
      errorKo: '아이디를 입력하세요.',
      errorEn: 'Enter a username.',
    };
  }
  const value = raw.trim();
  if (value.length < 2 || value.length > 24) {
    return {
      ok: false,
      errorKo: '아이디는 영문·숫자 2~24자여야 합니다.',
      errorEn: 'Username must be 2 to 24 ASCII characters.',
    };
  }
  if (!USERNAME_RE.test(value)) {
    return {
      ok: false,
      errorKo: '영문/숫자로 시작하며 영문, 숫자, _, - 만 사용할 수 있습니다.',
      errorEn: 'Start with letter/digit; only letters, digits, _ and - are allowed.',
    };
  }
  return { ok: true, value };
}

/**
 * Formats server capacity badge string.
 * @param {number} connected
 * @param {number} max
 * @param {string} lang
 * @returns {string}
 */
export function formatCapacity(connected, max, lang = 'ko') {
  const c = Math.max(0, Number.isFinite(connected) ? Math.floor(connected) : 0);
  const m = Math.max(1, Number.isFinite(max) ? Math.floor(max) : DEFAULT_MAX_USERS);
  return lang === 'ko' ? `${c} / ${m} 접속` : `${c} / ${m} online`;
}

/**
 * Formats idle duration compactly like DCSS WebTiles (`active`, `1m 20s`, `42s`).
 * @param {number} idleSecs
 * @param {boolean} playerConnected
 * @param {string} lang
 * @returns {string}
 */
export function formatIdle(idleSecs, playerConnected, lang = 'ko') {
  if (playerConnected) {
    return lang === 'ko' ? '활동 중' : 'active';
  }
  const s = Math.max(0, Number.isFinite(idleSecs) ? Math.floor(idleSecs) : 0);
  if (s < 60) {
    return lang === 'ko' ? `대기 ${s}초` : `idle ${s}s`;
  }
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return lang === 'ko' ? `대기 ${m}분 ${rem}초` : `idle ${m}m ${rem}s`;
}

/** Show the character, not the account or a server-side save key. */
export function formatSurvivor(survivor, lang = 'ko') {
  return [survivor?.name, survivor?.profession?.[lang], survivor?.scenario?.[lang]]
    .filter((text) => typeof text === 'string' && text.length).join(' · ') || '—';
}

/**
 * Formats a room/morgue phase string for display.
 * @param {unknown} phase
 * @param {string} lang
 * @returns {string}
 */
export function formatPhase(phase, lang = 'ko') {
  switch (phase) {
    case 'exploring':
      return lang === 'ko' ? '탐험' : 'Exploring';
    case 'victory':
      return lang === 'ko' ? '승리' : 'Victory';
    case 'sacrificed':
      return lang === 'ko' ? '희생으로 승리' : 'Won by sacrifice';
    case 'dead':
      return lang === 'ko' ? '사망' : 'Dead';
    case 'saved_exit':
      return lang === 'ko' ? '저장 종료' : 'Saved exit';
    default:
      return typeof phase === 'string' && phase ? phase : '—';
  }
}

/**
 * Formats a Unix epoch timestamp as local `HH:MM`.
 * @param {number} epochSecs
 * @returns {string}
 */
export function formatClockTime(epochSecs) {
  if (!Number.isFinite(epochSecs) || epochSecs <= 0) {
    return '--:--';
  }
  const d = new Date(epochSecs * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

/**
 * Safely parses a WebSocket frame emitted by `/ws/lobby`.
 * @param {unknown} raw
 * @returns {Record<string, any> | null}
 */
export function parseLobbyMessage(raw) {
  if (typeof raw !== 'string') {
    return null;
  }
  try {
    const obj = JSON.parse(raw);
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
      return null;
    }
    if (typeof obj.type !== 'string') {
      return null;
    }
    return obj;
  } catch {
    return null;
  }
}

/**
 * Sorts rooms like DCSS WebTiles: current user first, active players next,
 * higher spectators, then highest turn count.
 * @param {Array<Record<string, any>>} rooms
 * @param {string | null} currentUserId
 * @returns {Array<Record<string, any>>}
 */
export function sortRooms(rooms, currentUserId = null) {
  if (!Array.isArray(rooms)) {
    return [];
  }
  return [...rooms].sort((a, b) => {
    const aSelf = currentUserId !== null && a.room_id === currentUserId ? 1 : 0;
    const bSelf = currentUserId !== null && b.room_id === currentUserId ? 1 : 0;
    if (aSelf !== bSelf) return bSelf - aSelf;
    const aLive = a.player_connected ? 1 : 0;
    const bLive = b.player_connected ? 1 : 0;
    if (aLive !== bLive) return bLive - aLive;
    const specDiff = (Number(b.spectators) || 0) - (Number(a.spectators) || 0);
    if (specDiff !== 0) return specDiff;
    return (Number(b.turns) || 0) - (Number(a.turns) || 0);
  });
}

/**
 * Filters rooms by account, survivor, scenario, profession, or location substring.
 * @param {Array<Record<string, any>>} rooms
 * @param {string} query
 * @param {string} lang
 * @returns {Array<Record<string, any>>}
 */
export function filterRooms(rooms, query, lang = 'ko') {
  if (!Array.isArray(rooms)) {
    return [];
  }
  const needle = typeof query === 'string' ? query.trim().toLowerCase() : '';
  if (!needle) {
    return rooms;
  }
  return rooms.filter((r) => {
    const hay = [
      String(r.player ?? ''),
      String(r.room_id ?? ''),
      formatSurvivor(r.survivor, lang),
      r.survivor?.location?.[lang] ?? '',
      r.place?.[lang] ?? '',
      formatPhase(r.phase, lang),
    ]
      .join(' ')
      .toLowerCase();
    return hay.includes(needle);
  });
}
