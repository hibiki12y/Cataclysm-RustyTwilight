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
  Object.freeze({ id: 'load', key: 'l', labelKo: '이어하기', labelEn: 'Load', hotIdxEn: 0 }),
  Object.freeze({ id: 'watch', key: 'w', labelKo: '실시간 관전', labelEn: 'Watch', hotIdxEn: 0 }),
  Object.freeze({ id: 'chat', key: 'c', labelKo: '로비 채팅', labelEn: 'Chat', hotIdxEn: 0 }),
  Object.freeze({ id: 'runs', key: 'r', labelKo: '최근 기록', labelEn: 'Runs', hotIdxEn: 0 }),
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

export const GAME_MODES = Object.freeze([
  Object.freeze({
    id: 'campaign',
    keyHint: 'a',
    labelKo: '캠페인 · 표준',
    labelEn: 'Campaign · Standard',
    descKo: '황혼 계곡과 다층 구조물에서 시작하는 표준 캠페인 (개인 저장 유지)',
    descEn: 'Standard multi-floor Dusk Valley campaign with persistent personal saves',
  }),
  Object.freeze({
    id: 'campaign_hordes',
    keyHint: 'b',
    labelKo: '캠페인 · 호드 & NPC',
    labelEn: 'Campaign · Hordes & NPCs',
    descKo: '배회하는 좀비 무리와 랜덤 생존자 NPC가 활성화됩니다',
    descEn: 'Wandering zombie hordes and random survivor NPCs enabled',
  }),
  Object.freeze({
    id: 'survival',
    keyHint: 'c',
    labelKo: '황혼 계곡 · 생존',
    labelEn: 'Dusk Valley · Survival',
    descKo: '배터리 확보 후 제한 시간 내 중계탑에 도달하는 빠른 세션',
    descEn: 'Timed survival run: recover a battery and reach the relay tower',
  }),
  Object.freeze({
    id: 'tutorial',
    keyHint: 'd',
    labelKo: '튜토리얼 · 입문',
    labelEn: 'Tutorial · Training',
    descKo: '이동·문·계단·전투·해체 조작을 단계별로 익히는 학습 모드',
    descEn: 'Guided lesson house covering movement, doors, stairs, combat, and crafting',
  }),
]);

const MODE_MAP = new Map(GAME_MODES.map((m) => [m.id, m]));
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
 * @param {{ inInput?: boolean, popupOpen?: boolean, motdOpen?: boolean, freshConfirmOpen?: boolean, activeMenu?: string }} state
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
    if (state.freshConfirmOpen) return { type: 'cancel_fresh' };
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
    if (key === 'ArrowUp' || lower === 'k') return { type: 'mode_step', delta: -1 };
    if (key === 'ArrowDown' || lower === 'j') return { type: 'mode_step', delta: 1 };
    if (key >= '1' && key <= '4') return { type: 'pick_mode', index: Number(key) - 1 };
    if (lower === 'b' || lower === 'd' || (state.guestMode && (lower === 'a' || lower === 'c'))) {
      return { type: 'pick_mode', index: 'abcd'.indexOf(lower) };
    }
  }

  if (key === 'Enter') {
    return state.popupOpen === false ? { type: 'open_popup' } : { type: 'activate_menu' };
  }

  const menuId = MENU_HOTKEY_MAP.get(lower);
  if (menuId) {
    return { type: 'select_menu', id: menuId };
  }

  return null;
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

/**
 * Formats a room mode identifier into a display label.
 * @param {unknown} modeId
 * @param {string} lang
 * @returns {string}
 */
export function formatModeLabel(modeId, lang = 'ko') {
  const found = typeof modeId === 'string' ? MODE_MAP.get(modeId) : null;
  if (!found) {
    return typeof modeId === 'string' && modeId ? modeId : '—';
  }
  return lang === 'ko' ? found.labelKo : found.labelEn;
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
    case 'find_battery':
      return lang === 'ko' ? '배터리 수색' : 'Find battery';
    case 'reach_relay':
      return lang === 'ko' ? '중계탑 이동' : 'Reach relay';
    case 'victory':
      return lang === 'ko' ? '생존 성공' : 'Victory';
    case 'timed_out':
      return lang === 'ko' ? '시간 초과' : 'Timed out';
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
 * Filters rooms by player name, mode label, or location substring.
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
      String(r.mode ?? ''),
      formatModeLabel(r.mode, lang),
      String(r.place ?? ''),
      formatPhase(r.phase, lang),
    ]
      .join(' ')
      .toLowerCase();
    return hay.includes(needle);
  });
}
