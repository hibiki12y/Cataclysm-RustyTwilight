/**
 * Shared pure ES2022 protocol, input mapping, sound deduplication, preferences,
 * and xterm-256 color helpers for the CRT browser client.
 *
 * Kept DOM-free so Node tests exercise the exact production logic.
 */

import { DEFAULT_TILESET, TILESETS } from './atlas.js';

export { DEFAULT_TILESET, TILESETS };

/** Matches crates/crt/src/translate.rs LOCALES (13 BN languages). */
export const LOCALES = Object.freeze([
  Object.freeze({ id: 'en_US', name: 'English' }),
  Object.freeze({ id: 'de_DE', name: 'Deutsch' }),
  Object.freeze({ id: 'es_AR', name: 'Español (Argentina)' }),
  Object.freeze({ id: 'es_ES', name: 'Español (España)' }),
  Object.freeze({ id: 'fr_FR', name: 'Français' }),
  Object.freeze({ id: 'hu_HU', name: 'Magyar' }),
  Object.freeze({ id: 'ja_JP', name: '日本語' }),
  Object.freeze({ id: 'ko_KR', name: '한국어' }),
  Object.freeze({ id: 'pl_PL', name: 'Polski' }),
  Object.freeze({ id: 'pt_BR', name: 'Português (Brasil)' }),
  Object.freeze({ id: 'ru_RU', name: 'Русский' }),
  Object.freeze({ id: 'zh_CN', name: '中文 (天朝)' }),
  Object.freeze({ id: 'zh_TW', name: '中文 (台灣)' }),
]);

/**
 * Returns true when screen UI chrome should render in Korean.
 * @param {string | null | undefined} lang
 * @returns {boolean}
 */
export function isKorean(lang) {
  return lang === 'ko' || lang === 'ko_KR';
}

/**
 * Normalizes a locale identifier into the canonical wire code used by
 * `Snapshot.language` (`'ko'`, `'en'`, or full BN locale ID like `'ja_JP'`).
 * Returns null for invalid values.
 * @param {unknown} raw
 * @returns {string | null}
 */
export function normalizeLocale(raw) {
  if (typeof raw !== 'string' || !raw) return null;
  if (raw === 'ko' || raw === 'ko_KR') return 'ko';
  if (raw === 'en' || raw === 'en_US') return 'en';
  const exact = LOCALES.find((entry) => entry.id === raw);
  if (exact) return exact.id;
  const shortMatches = LOCALES.filter((entry) => entry.id.split('_')[0] === raw);
  if (shortMatches.length === 1) {
    const id = shortMatches[0].id;
    return id === 'ko_KR' ? 'ko' : id === 'en_US' ? 'en' : id;
  }
  return null;
}

/**
 * Converts a canonical wire language code to a BCP-47 `<html lang>` tag.
 * @param {string | null | undefined} lang
 * @returns {string}
 */
export function htmlLangTag(lang) {
  const norm = normalizeLocale(lang) ?? 'ko';
  if (norm === 'ko' || norm === 'en') return norm;
  if (norm === 'zh_CN' || norm === 'zh_TW' || norm === 'pt_BR' || norm === 'es_AR' || norm === 'es_ES') {
    return norm.replace('_', '-');
  }
  return norm.split('_')[0];
}

// BN starts at scale 16, two doublings from 4 in either direction.
// Keep the step index, not a rounded pixel width, across tileset changes.
export const DEFAULT_ZOOM_INDEX = 2;
export const MAX_ZOOM_STEPS = 7;
export const EDGE_SCROLL_RATES = Object.freeze([-1, 100, 30, 10]);
export const DEFAULT_EDGE_SCROLL = 30;

// BN uses the outer one percent of each axis. Work in CSS pixels so
// canvas backing scale and the overmap's clipped grid do not affect it.
export function edgeDirection(bounds, clientX, clientY) {
  const { left, top, width, height } = bounds;
  const x = clientX - left;
  const y = clientY - top;
  if (!(x >= 0 && x < width && y >= 0 && y < height)) return null;
  const axis = (n, size) => n <= Math.floor(size / 100) ? -1 : n >= size - Math.floor(size / 100) ? 1 : 0;
  const dx = axis(x, width);
  const dy = axis(y, height);
  return dx || dy ? { dx, dy } : null;
}

function zoomSteps(value) {
  return Number.isInteger(value) && value >= 1 && value <= MAX_ZOOM_STEPS ? value : 1;
}

export function zoomScale(index, steps = 1) {
  const count = zoomSteps(steps);
  if (!Number.isInteger(index) || index < 0 || index > 4 * count) return 1;
  return 2 ** (index / count - 2);
}

export function zoomPixels(atlas, index, steps = 1) {
  const normal = (atlas?.baseWidth ?? 32) * (atlas?.pixelScale ?? 1);
  return Math.max(1, Math.min(256, Math.trunc(normal * zoomScale(index, steps))));
}

/** Keyboard and menu actions wrap. A continuous wheel or pinch stops at the limit. */
export function nextZoom(index, steps, direction, wrap = true) {
  const last = 4 * zoomSteps(steps);
  const next = index + Math.sign(direction);
  if (wrap) return (next + last + 1) % (last + 1);
  return Math.max(0, Math.min(last, next));
}
export const STRIDE_INTERVAL_MS = 28;
export const PREFS_STORAGE_KEY = 'crt.web.prefs.v1';
const WATCH_PREFS_STORAGE_KEY = 'crt.web.watch.prefs.v1';
export const SIDEBAR_STYLES = Object.freeze(['labels', 'compact', 'classic', 'narrow']);
export const DEFAULT_SIDEBAR_STYLE = 'labels';
export const KEYMAP_MODES = Object.freeze(['bn', 'crt']);
export const DEFAULT_KEYMAP_MODE = 'bn';

/** Exact Cataclysm: Bright Nights 16-color curses palette (`data/raw/colors.json`). */
export const BN_COLORS = Object.freeze({
  BLACK: '#000000',
  RED: '#ff0000',
  GREEN: '#006e00',
  BROWN: '#61381c',
  BLUE: '#0a0adc',
  MAGENTA: '#8b3a62',
  CYAN: '#0096b4',
  GRAY: '#969696',
  DGRAY: '#636363',
  LRED: '#ff9696',
  LGREEN: '#00ff00',
  YELLOW: '#ffff00',
  LBLUE: '#6464ff',
  LMAGENTA: '#fe00fe',
  LCYAN: '#00f0ff',
  WHITE: '#ffffff',
});

/** The colours of text in BN's color manager, by the name of our CSS variable. */
export const TEXT_COLORS = Object.freeze({
  white: 'c_white', gray: 'c_light_gray', dgray: 'c_dark_gray', red: 'c_red', green: 'c_green', blue: 'c_blue',
  cyan: 'c_cyan', magenta: 'c_magenta', brown: 'c_brown', lred: 'c_light_red', lgreen: 'c_light_green',
  lblue: 'c_light_blue', lcyan: 'c_light_cyan', lmagenta: 'c_pink', yellow: 'c_yellow',
});

/** The colours that the player shows in place of others. */
function cleanColors(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const known = id => typeof id === 'string' && Object.hasOwn(TEXT_COLORS, id);
  const entries = Object.entries(raw).filter(([from, to]) => known(from) && known(to) && from !== to);
  return entries.length ? Object.fromEntries(entries) : null;
}

const shownColors = {};

/** Applies the player's colours to the text of the page and of its canvases. */
export function showColors(colors, style) {
  for (const id of Object.keys(TEXT_COLORS)) {
    const custom = colors?.[id];
    if (custom) style.setProperty(`--bn-${id}`, BN_COLORS[custom.toUpperCase()]);
    else style.removeProperty(`--bn-${id}`);
    shownColors[BN_COLORS[id.toUpperCase()]] = custom && BN_COLORS[custom.toUpperCase()];
  }
}

/**
 * Normalizes a sidebar style name to one of SIDEBAR_STYLES.
 * @param {unknown} raw
 * @returns {'labels' | 'compact' | 'classic' | 'narrow'}
 */
export function normalizeSidebarStyle(raw) {
  return typeof raw === 'string' && SIDEBAR_STYLES.includes(raw)
    ? /** @type {'labels' | 'compact' | 'classic' | 'narrow'} */ (raw)
    : DEFAULT_SIDEBAR_STYLE;
}

/**
 * Advances to the next sidebar layout style (`}` key).
 * @param {unknown} current
 * @returns {'labels' | 'compact' | 'classic' | 'narrow'}
 */
export function cycleSidebarStyle(current) {
  const idx = SIDEBAR_STYLES.indexOf(normalizeSidebarStyle(current));
  return SIDEBAR_STYLES[(idx + 1) % SIDEBAR_STYLES.length];
}

/**
 * Normalizes a keymap mode to `'bn'` or `'crt'`.
 * @param {unknown} raw
 * @returns {'bn' | 'crt'}
 */
export function normalizeKeymapMode(raw) {
  return typeof raw === 'string' && KEYMAP_MODES.includes(raw)
    ? /** @type {'bn' | 'crt'} */ (raw)
    : DEFAULT_KEYMAP_MODE;
}
export const MAX_WS_MESSAGE_CHARS = 4 * 1024 * 1024;
export const MAX_SCENE_IDS = 8192;
export const MAX_SCENE_CELLS = 65536;
export const MAX_EDIT_CHARS = 512;
export const MAX_EDIT_BYTES = 1024;
export const MAX_DIARY_EDIT_BYTES = 2048;
export const MAX_SOUND_CUES_PER_TICK = 8;
export const RECONNECT_BASE_MS = 1000;
export const RECONNECT_CAP_MS = 30_000;
export const MAX_RECONNECT_ATTEMPTS = 10;

const WATCHER_ALLOWED_TYPES = new Set(['inspect', 'language']);

/**
 * Parses the connection role from a query string (?role=watch or player).
 * Fails closed to read-only 'watch' on unknown, ambiguous, or duplicate ?role=
 * parameters; only missing ?role= or a single explicit 'player' yields 'player'.
 * @param {string} [search='']
 * @returns {'player' | 'watch'}
 */
export function parseRole(search = '') {
  if (typeof search !== 'string') {
    return 'watch';
  }
  const params = new URLSearchParams(search.startsWith('?') ? search : `?${search}`);
  const values = [];
  for (const [k, v] of params.entries()) {
    if (k.toLowerCase() === 'role') {
      values.push(v.trim().toLowerCase());
    }
  }
  if (values.length === 0) {
    return 'player';
  }
  return values.length === 1 && values[0] === 'player' ? 'player' : 'watch';
}

/**
 * Reconciles the requested URL role with the server's authoritative welcome.role.
 * Watchers never escalate; 'watch' or unrecognized server roles downgrade to 'watch'.
 * @param {'player' | 'watch'} requestedRole
 * @param {unknown} serverRole
 * @returns {'player' | 'watch'}
 */
export function resolveEffectiveRole(requestedRole, serverRole) {
  if (requestedRole !== 'player') {
    return 'watch';
  }
  if (serverRole === undefined || serverRole === null) {
    return 'player';
  }
  return serverRole === 'player' ? 'player' : 'watch';
}

/**
 * Watchers may inspect tiles and change their own display language, but must
 * never send mutating `command` messages.
 * @param {'player' | 'watch'} role
 * @returns {boolean}
 */
export function canSendCommand(role) {
  return role === 'player';
}

/**
 * Filters outbound WebSocket messages according to connection role.
 * Watchers use a strict allowlist ('inspect' | 'language'); unknown roles/types fail closed.
 * @param {'player' | 'watch'} role
 * @param {Record<string, any>} message
 * @returns {Record<string, any> | null}
 */
export function buildClientMessage(role, message) {
  if (!message || typeof message !== 'object' || typeof message.type !== 'string') {
    return null;
  }
  if (canSendCommand(role)) {
    return message;
  }
  if (role === 'watch' && WATCHER_ALLOWED_TYPES.has(message.type)) {
    return message;
  }
  return null;
}

/**
 * Returns true when running inside an iframe/frame or when cross-origin frame access throws.
 * @param {{ self?: unknown, top?: unknown } | null | undefined} win
 * @returns {boolean}
 */
export function isFramedWindow(win) {
  if (!win) {
    return false;
  }
  try {
    return win.self !== win.top;
  } catch {
    return true;
  }
}

/**
 * Safely reads `win.localStorage`, returning null if a strict browser throws SecurityError.
 * @param {{ localStorage?: Storage } | null | undefined} [win=globalThis]
 * @returns {Storage | null}
 */
export function getSafeStorage(win = globalThis) {
  try {
    return win?.localStorage ?? null;
  } catch {
    return null;
  }
}

/**
 * Parses an inbound WebSocket text payload under a hard length cap before JSON.parse.
 * @param {unknown} raw
 * @param {number} [maxChars=MAX_WS_MESSAGE_CHARS]
 * @returns {Record<string, any> | null}
 */
export function parseServerMessage(raw, maxChars = MAX_WS_MESSAGE_CHARS) {
  if (typeof raw !== 'string' || raw.length === 0 || raw.length > maxChars) {
    return null;
  }
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === 'object' ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * Extracts a validated lower-case lobby room ID from `?room=...`.
 * Returns `null` when absent (standalone `crt --web`), `''` when malformed.
 * @param {string} [search='']
 * @returns {string | null}
 */
export function parseRoomId(search = '') {
  if (typeof search !== 'string' || !search) {
    return null;
  }
  const params = new URLSearchParams(search.startsWith('?') ? search : `?${search}`);
  const values = [];
  for (const [k, v] of params.entries()) {
    if (k.toLowerCase() === 'room') {
      values.push(v.trim().toLowerCase());
    }
  }
  if (values.length === 0) {
    return null;
  }
  if (values.length !== 1) {
    return '';
  }
  const id = values[0];
  // The tutorial has a room of its own beside the campaign, for both accounts
  // and existing public guests (`guest-<16hex>`).
  return /^[a-z0-9][a-z0-9_-]{1,23}(?:~tutorial)?$/.test(id) ? id : '';
}

/** Whether a room is a tutorial. Its game is not a campaign. */
export function tutorialRoom(id) {
  return typeof id === 'string' && id.endsWith('~tutorial');
}

const TUTORIAL_KEY = 'crt_tutorial';

/**
 * What this browser knows of the tutorial: the finished chapters, and
 * whether it was offered. The lobby can lose a guest at any time.
 * @param {Storage | null} storage
 * @returns {{ offered: boolean, done: string[] }}
 */
export function loadTutorial(storage) {
  let raw = null;
  try {
    raw = JSON.parse(storage?.getItem(TUTORIAL_KEY) ?? 'null');
  } catch {
    // Damaged or blocked storage counts as a first visit.
  }
  const done = Array.isArray(raw?.done) ? raw.done : [];
  return {
    offered: raw?.offered === true,
    done: done.filter(id => typeof id === 'string' && /^[a-z-]{1,24}$/.test(id)).slice(0, 32),
  };
}

export function saveTutorial(storage, state) {
  try {
    storage?.setItem(TUTORIAL_KEY, JSON.stringify(state));
  } catch {
    // Without storage the offer comes back on the next visit.
  }
}

/** The lobby issues an opaque, lowercase hexadecimal key for each survivor. */
export function validSaveId(id) {
  return typeof id === 'string' && /^[0-9a-f]{16}$/.test(id);
}

/**
 * A player follows one save through every reconnect. Public watch links
 * follow the room and never include the private save key.
 * @param {string} search
 * @param {'player' | 'watch'} role
 * @returns {{ roomId: string | null, invalid: boolean, wsPath: string | null, statusPath: string | null, watchHref: string }}
 */
export function buildRoomEndpoints(search, role) {
  const roomId = parseRoomId(search);
  const safeRole = role === 'player' ? 'player' : 'watch';
  if (roomId === null) {
    return {
      roomId: null,
      invalid: false,
      wsPath: `/ws?role=${encodeURIComponent(safeRole)}`,
      statusPath: `/api/status?role=${encodeURIComponent(safeRole)}`,
      watchHref: '?role=watch',
    };
  }
  const ids = new URLSearchParams(search).getAll('save_id');
  if (roomId === '' || (safeRole === 'player' ? ids.length !== 1 || !validSaveId(ids[0]) : ids.length !== 0)) {
    return {
      roomId: '',
      invalid: true,
      wsPath: null,
      statusPath: null,
      watchHref: '/',
    };
  }
  const encRoom = encodeURIComponent(roomId);
  const query = safeRole === 'player' ? `role=player&save_id=${ids[0]}` : 'role=watch';
  return {
    roomId,
    invalid: false,
    wsPath: `/ws/room/${encRoom}?${query}`,
    statusPath: `/api/rooms/${encRoom}/status?${query}`,
    watchHref: `/play?room=${encRoom}&role=watch`,
  };
}

/**
 * Browsers hide the HTTP status of a failed upgrade. The gateway sends
 * the same decision through the authenticated status endpoint or a WS close.
 * @param {number} status
 * @param {string} lang
 * @returns {string | null}
 */
export function accessEndedMessage(status, lang) {
  const ko = isKorean(lang);
  switch (status) {
    case 401:
    case 4401:
      return ko ? '세션이 종료되었습니다. 다시 로그인하세요.' : 'Your session ended. Sign in again.';
    case 403:
    case 4403:
      return ko ? '이 월드에 대한 권한이 없습니다.' : 'You do not have access to this world.';
    case 503:
    case 4503:
      return ko ? '접근 권한을 확인할 수 없습니다. 잠시 후 다시 시도하세요.'
        : 'Access checks are unavailable. Try again later.';
    default:
      return null;
  }
}

/**
 * Computes full-jitter exponential backoff delay (ms) for WS reconnect attempts.
 * Returns null once attempt reaches MAX_RECONNECT_ATTEMPTS.
 * @param {number} attempt 0-based retry attempt index
 * @param {() => number} [random=Math.random]
 * @returns {number | null}
 */
export function computeReconnectDelayMs(attempt, random = Math.random) {
  if (!Number.isInteger(attempt) || attempt < 0 || attempt >= MAX_RECONNECT_ATTEMPTS) {
    return null;
  }
  const ceiling = Math.min(RECONNECT_CAP_MS, RECONNECT_BASE_MS * 2 ** attempt);
  const r = typeof random === 'function' ? random() : Math.random();
  const unit = typeof r === 'number' && Number.isFinite(r) ? Math.max(0, Math.min(1, r)) : 0.5;
  return Math.round(unit * ceiling);
}

/**
 * Resolves local-only keyboard shortcuts permitted in read-only watch mode.
 * Returns null for all other keys so watcher tabs never hijack player modals
 * (`question`) or browser shortcuts.
 * @param {{ key?: string, code?: string, location?: number, shiftKey?: boolean, ctrlKey?: boolean, altKey?: boolean, metaKey?: boolean, repeat?: boolean, isComposing?: boolean }} event
 * @param {{ map?: boolean, mode?: string, editing?: boolean, question?: any, list?: any, status?: any } | null} snapshot
 * @param {'bn' | 'crt'} [keymap]
 * @returns {'toggle_help' | 'toggle_log' | 'toggle_language' | 'toggle_camera' | 'cycle_tileset' | 'cycle_sidebar_style' | 'center_camera' | 'zoom_in' | 'zoom_out' | 'escape' | null}
 */
export function resolveWatcherKeyAction(event, snapshot, keymap = DEFAULT_KEYMAP_MODE) {
  if (!event || typeof event.key !== 'string' || event.ctrlKey || event.altKey || event.metaKey) {
    return null;
  }
  // Only BN zoom accepts repeats or a physical key from the IME. Keep
  // all other spectator controls on their original single key press.
  const single = !event.isComposing && !event.repeat;
  const zoomKey = keymap === 'bn' ? resolveGameplayKey(event) : single ? event.key : null;
  const mode = snapshot?.mode ?? 'move';
  if ((zoomKey === 'z' || zoomKey === 'Z') && snapshot?.map && !snapshot.editing &&
      !snapshot.question && snapshot.status?.slots?.selected == null &&
      ((mode === 'move' && !snapshot.list && !scenarioMoveChoices(snapshot)) ||
       mode === 'aim' || (mode === 'panel' && snapshot.list?.id === 'look'))) {
    return zoomKey === 'z' ? 'zoom_in' : 'zoom_out';
  }
  if (!single) return null;
  if (event.key === 'F1') return 'toggle_help';
  if (event.key === 'F2') return 'toggle_language';
  if (event.key === 'F5') return 'toggle_camera';
  if (event.key === 'F6') return 'cycle_tileset';
  if (
    event.key === 'Home' &&
    event.code !== 'Numpad7' &&
    event.location !== 3 &&
    snapshot?.map &&
    snapshot.mode !== 'panel' &&
    !snapshot.editing
  ) {
    return 'center_camera';
  }
  if (event.key === '}' && !snapshot?.editing && !snapshot?.question) {
    return 'cycle_sidebar_style';
  }
  if (event.key === '?' && !snapshot?.editing && !snapshot?.question) {
    return 'toggle_help';
  }
  if (event.key === 'P' && !snapshot?.editing && !snapshot?.question) {
    return 'toggle_log';
  }
  if (event.key === 'Escape' && !snapshot?.question) {
    return 'escape';
  }
  return null;
}

/**
 * Packs validated 16-bit non-negative integer tile coordinates into a collision-free key,
 * returning null if out of [0, maxW) x [0, maxH) or [0, 65535].
 * @param {unknown} x
 * @param {unknown} y
 * @param {number} [maxW=65536]
 * @param {number} [maxH=65536]
 * @returns {number | null}
 */
export function packTileKey(x, y, maxW = 65536, maxH = 65536) {
  if (
    typeof x !== 'number' ||
    typeof y !== 'number' ||
    !Number.isInteger(x) ||
    !Number.isInteger(y) ||
    x < 0 ||
    y < 0 ||
    x > 0xffff ||
    y > 0xffff ||
    x >= maxW ||
    y >= maxH
  ) {
    return null;
  }
  return y * 65536 + x;
}

const BARE_MODIFIERS = new Set([
  'Shift',
  'Control',
  'Alt',
  'Meta',
  'CapsLock',
  'NumLock',
  'ScrollLock',
  'OS',
  'AltGraph',
]);

const REPEATABLE_KEYS = new Set([
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'Backspace',
]);

const REPEATABLE_MOVE_CHARS = new Set([
  'h', 'j', 'k', 'l', 'y', 'u', 'b', 'n',
  '1', '2', '3', '4', '6', '7', '8', '9',
]);

const REPEATABLE_NUMPAD_CODES = new Set([
  'Numpad1', 'Numpad2', 'Numpad3', 'Numpad4',
  'Numpad6', 'Numpad7', 'Numpad8', 'Numpad9',
]);

const CODE_TO_PUNCT = Object.freeze({
  Backquote: ['`', '~'],
  Digit0: ['0', ')'],
  Digit1: ['1', '!'],
  Digit2: ['2', '@'],
  Digit3: ['3', '#'],
  Digit4: ['4', '$'],
  Digit5: ['5', '%'],
  Digit6: ['6', '^'],
  Digit7: ['7', '&'],
  Digit8: ['8', '*'],
  Digit9: ['9', '('],
  Minus: ['-', '_'],
  Equal: ['=', '+'],
  BracketLeft: ['[', '{'],
  BracketRight: [']', '}'],
  Backslash: ['\\', '|'],
  Semicolon: [';', ':'],
  Quote: ["'", '"'],
  Comma: [',', '<'],
  Period: ['.', '>'],
  Slash: ['/', '?'],
  Space: [' ', ' '],
});

const CODE_TO_NUMPAD = Object.freeze({
  Numpad0: '0',
  Numpad1: '1',
  Numpad2: '2',
  Numpad3: '3',
  Numpad4: '4',
  Numpad5: '5',
  Numpad6: '6',
  Numpad7: '7',
  Numpad8: '8',
  Numpad9: '9',
  NumpadDecimal: '.',
  NumpadAdd: '+',
  NumpadSubtract: '-',
  NumpadMultiply: '*',
  NumpadDivide: '/',
  NumpadEnter: 'Enter',
});

const CODE_TO_NAMED = Object.freeze({
  ArrowUp: 'ArrowUp',
  ArrowDown: 'ArrowDown',
  ArrowLeft: 'ArrowLeft',
  ArrowRight: 'ArrowRight',
  Enter: 'Enter',
  Escape: 'Escape',
  Backspace: 'Backspace',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Home: 'Home',
  End: 'End',
  Tab: 'Tab',
  F1: 'F1',
  F2: 'F2',
  F3: 'F3',
  F4: 'F4',
  F5: 'F5',
  F6: 'F6',
  F7: 'F7',
  F8: 'F8',
  F9: 'F9',
  F10: 'F10',
  F11: 'F11',
  F12: 'F12',
});

/**
 * Resolves a physical keyboard event (`event.code` + `shiftKey`) into a US key
 * string so Korean IME (`isComposing` / `'Process'`) and NumLock-off numpad
 * keys remain usable during gameplay outside text inputs.
 * @param {{ key?: string, code?: string, shiftKey?: boolean }} event
 * @returns {string | null}
 */
export function resolvePhysicalKey(event) {
  const code = event?.code;
  if (typeof code !== 'string' || !code) {
    return null;
  }
  if (Object.hasOwn(CODE_TO_NUMPAD, code)) {
    return CODE_TO_NUMPAD[code];
  }
  if (Object.hasOwn(CODE_TO_NAMED, code)) {
    return CODE_TO_NAMED[code];
  }
  if (/^Key[A-Z]$/.test(code)) {
    const letter = code.slice(3);
    return event.shiftKey ? letter : letter.toLowerCase();
  }
  if (Object.hasOwn(CODE_TO_PUNCT, code)) {
    const pair = CODE_TO_PUNCT[code];
    return event.shiftKey ? pair[1] : pair[0];
  }
  return null;
}

/**
 * Detects whether the player's current square contains stairs/ladders/hatches
 * matching the requested direction so BN `>`/`<` sends `[`/`]` on stairs and
 * preserves exit/sector travel elsewhere.
 * @param {any} scene
 * @param {'down' | 'up'} direction
 * @returns {boolean}
 */
export function detectStairUnderPlayer(scene, direction) {
  const at = scene?.player?.at;
  if (!at || typeof at.x !== 'number' || typeof at.y !== 'number') {
    return false;
  }
  const key = packTileKey(at.x, at.y);
  if (key === null) {
    return false;
  }
  const cell =
    scene.cellMap instanceof Map
      ? scene.cellMap.get(key)
      : Array.isArray(scene.cells)
        ? scene.cells.find((c) => c?.at?.x === at.x && c?.at?.y === at.y)
        : null;
  if (!cell || cell.seen !== 'shown') {
    return false;
  }
  const targetGlyph = direction === 'down' ? '>' : '<';
  const ids = Array.isArray(scene.ids) ? scene.ids : [];
  // Stairs and ladders between the decks of a vehicle. The server says why
  // when one of them leads nowhere.
  const part = ids[(cell.vehicle ?? cell.contents?.vehicle)?.part];
  if (typeof part === 'string' && (part.startsWith('vehicle_ladder')
    || part === (direction === 'down' ? 'vehicle_stair_landing' : 'vehicle_stairs'))) return true;
  for (const sprite of [cell.terrain, cell.furniture]) {
    if (!sprite) continue;
    if (sprite.glyph === targetGlyph) return true;
    const rawId = Number.isInteger(sprite.id) && sprite.id >= 0 && sprite.id < ids.length ? ids[sprite.id] : '';
    const name = typeof rawId === 'string' ? rawId : '';
    if (direction === 'down' && (name.includes('stairs_down') || name.includes('ladder_d'))) {
      return true;
    }
    if (direction === 'up' && (name.includes('stairs_up') || name.includes('ladder_u'))) {
      return true;
    }
  }
  return false;
}

/**
 * The BN client reads physical keys when the OS reports a Korean IME event
 * or a keypad direction with NumLock off. Only use this outside text entry
 * and check case and composition separately for yes/no questions.
 * @param {{key: string, code?: string, shiftKey?: boolean, isComposing?: boolean}} event
 * @returns {string | null}
 */
export function resolveGameplayKey(event) {
  if (event.isComposing || event.key === 'Process') return resolvePhysicalKey(event);
  if (
    Object.hasOwn(CODE_TO_NUMPAD, event.code ?? '') ||
    (event.key.length === 1 && event.key.charCodeAt(0) > 0x7f)
  ) {
    return resolvePhysicalKey(event) ?? event.key;
  }
  return event.key;
}

// Adjacent actions accept a single direction. In a list, the same physical
// key can either choose a row or scroll, depending on its current shortcuts.
function answersScenarioPrompt(snapshot, key, code) {
  const { map, mode, list } = snapshot;
  if (snapshot.editing || snapshot.status?.slots?.selected != null) return false;
  if (mode === 'overmap') return travelQuestion(snapshot.map_notes);
  if (mode === 'tactics' && (key === 'h' || key === 'H')) return snapshot.actions?.some(item => item.key === 'h');
  if (mode === 'move') return snapshot.status?.route?.confirm_stop != null || Boolean(scenarioMoveChoices(snapshot));
  if (mode === 'open' || mode === 'close' || mode === 'reach') return true;
  if (mode !== 'panel') return false;
  if (map) return ['examine', 'pickup', 'peek', 'jump', 'smash', 'drop_adj'].includes(list?.id) || Boolean(list?.direction);
  if (list?.id === 'listitems') return !NEARBY_SCROLL.has(key);
  if (list?.id === 'examine' && list.npc_confirmation) return true;
  if (list?.id === 'jump') return list.actions?.some(item => item.key === key);
  if (!['examine', 'chat', 'sleep-question'].includes(list?.id) && !dialogueReplies(list)) return false;
  // Resolve a fresh press so repeated shortcuts cannot become navigation.
  return scenarioKey(key, { code }, snapshot, {})?.command?.cmd === 'choose';
}

const isZoom = action => action === 'zoom_in' || action === 'zoom_out';

// Respect the current binding, including Ctrl chords, without treating a
// literal z in an editor or a submenu as a map zoom.
function repeatsZoom(event, snapshot, bindings) {
  const mapped = translateDomKey(event, snapshot, { keymap: 'bn', bindings });
  return isZoom(mapped?.action) ||
    (snapshot.mode === 'overmap' && ['z', 'Z'].includes(mapped?.command?.key?.char));
}

/** Keep each physical answer consumed until release, even after the map returns. */
export class KeyRepeatGuard {
  constructor() {
    /** @type {Set<string>} */
    this.answered = new Set();
    this.navigationHeld = new Set();
    this.navigation = null;
  }

  // A pan, zoom or list selection may repeat only in the view where it
  // started. This also covers a touch response between physical keydowns.
  consumeNavigation() {
    for (const id of this.navigationHeld) this.answered.add(id);
    this.navigationHeld.clear();
  }

  onSnapshot(snapshot) {
    const next = snapshot?.mode === 'overmap' ? 'overmap'
      : snapshot?.mode === 'panel' && !snapshot.map && snapshot.list?.id === 'listitems' ? 'listitems' : null;
    if (this.navigation !== next) this.consumeNavigation();
    this.navigation = next;
  }

  // A repeated direction sent after Esc could already be a walk on the
  // server even while the browser is still displaying the previous view.
  onCommand(command) {
    if (!this.navigationHeld.size) return;
    const key = command.cmd === 'key' ? command.key : command.cmd === 'press' ? command.key?.char : null;
    if (command.cmd === 'back' || (command.cmd === 'press' && command.key === 'esc') ||
        (this.navigation === 'overmap' && (key === 'm' || key === 'M')) ||
        (command.cmd === 'choose' && command.panel === 'listitems' &&
          ['T', 'x', 'f', 'm', '.', 'c', '+', '-'].includes(command.action))) this.consumeNavigation();
  }

  /**
   * @param {{ key: string, code?: string, repeat?: boolean, isComposing?: boolean }} event
   * @param {{ question?: any, map?: boolean, mode?: string, editing?: boolean, list?: any, overmap_mini?: { kind?: string } | null } | null} snapshot
   * @param {{ allowImePhysical?: boolean, bindings?: Record<string, string> }} [opts={}]
   * @returns {boolean} true if this keydown must be dropped without sending a command
   */
  shouldIgnore(event, snapshot, opts = {}) {
    if (!event || typeof event.key !== 'string') {
      return true;
    }
    const covered = Boolean(snapshot?.question);
    const imeFallback =
      Boolean(opts?.allowImePhysical) &&
      !covered &&
      !snapshot?.editing &&
      resolvePhysicalKey(event) !== null;
    if (event.isComposing && !imeFallback) {
      return true;
    }
    const id = event.code || event.key;
    const repeat = Boolean(event.repeat);
    const bn = opts.allowImePhysical && snapshot?.overmap_mini?.kind === 'scenario';
    if (bn) this.onSnapshot(snapshot);
    const onLiveMap = snapshot?.map && snapshot.mode === 'move';
    const cursor = bn && (snapshot.mode === 'overmap' || (snapshot.map && ['aim', 'panel'].includes(snapshot.mode)));
    const key = imeFallback ? resolveGameplayKey(event) : event.key;
    // Diagram navigation and zoom repeat only in this panel. In particular,
    // holding z while closing it must never resize the gameplay map.
    if (bn && !covered && !snapshot.editing && snapshot.status?.slots?.selected == null &&
        snapshot.mode === 'panel' && !snapshot.map && inspectingVehicle(snapshot.list)) {
      if (!BARE_MODIFIERS.has(event.key)) this.answered.add(id);
      return repeat && !Object.hasOwn(MAP_DIGITS, key) && !Object.hasOwn(VEHICLE_VIEW_KEYS, key);
    }
    const asked = covered || (bn && answersScenarioPrompt(snapshot, key, event.code));
    if (bn && this.navigation && !BARE_MODIFIERS.has(event.key)) {
      this.navigationHeld.add(id);
      if (asked) this.answered.add(id);
    } else if (!repeat) this.navigationHeld.delete(id);
    if (!repeat) {
      if (asked && !BARE_MODIFIERS.has(event.key)) this.answered.add(id);
      else this.answered.delete(id);
      return false;
    }
    if (asked || this.answered.has(id)) return true;
    const repeatable =
      REPEATABLE_KEYS.has(key) ||
      (bn && !snapshot.editing && !snapshot.map && snapshot.mode === 'panel' &&
        ((snapshot.list?.id === 'transfer' && TRANSFER_SCROLL.has(key)) ||
          (snapshot.list?.id === 'listitems' && NEARBY_SCROLL.has(key)) ||
          (dialogueReplies(snapshot.list) && DIALOGUE_SCROLL.has(key)) ||
          (['chat', 'examine'].includes(snapshot.list?.id) && (key === 'j' || key === 'k')))) ||
      (!snapshot?.editing && (onLiveMap || cursor) &&
        (REPEATABLE_MOVE_CHARS.has(key) ||
          (bn && /^[HJKL]$/.test(key)) ||
          REPEATABLE_NUMPAD_CODES.has(event.code ?? ''))) ||
      (bn && !snapshot.editing && repeatsZoom(event, snapshot, opts.bindings));
    return !repeatable;
  }

  /**
   * @param {{ key: string, code?: string }} event
   */
  onKeyUp(event) {
    if (!event) return;
    const id = event.code || event.key;
    this.answered.delete(id);
    this.navigationHeld.delete(id);
  }

  reset() {
    this.answered.clear();
    this.navigationHeld.clear();
    this.navigation = null;
  }
}

/**
 * Converts a DOM KeyboardEvent-like object into a client/keys.rs Input value.
 * Handles numpad digits regardless of NumLock state via `event.code`.
 * @param {{ key: string, code?: string }} event
 */
export function domKeyToInput(event) {
  if (typeof event.code === 'string' && Object.hasOwn(CODE_TO_NUMPAD, event.code)) {
    const numKey = CODE_TO_NUMPAD[event.code];
    return numKey === 'Enter' ? 'enter' : { char: numKey };
  }
  switch (event.key) {
    case 'ArrowUp':
      return 'up';
    case 'ArrowDown':
      return 'down';
    case 'ArrowLeft':
      return 'left';
    case 'ArrowRight':
      return 'right';
    case 'Enter':
      return 'enter';
    case 'Escape':
      return 'esc';
    case 'Backspace':
      return 'backspace';
    case 'PageUp':
      return 'page_up';
    case 'PageDown':
      return 'page_down';
    case 'Home':
      return 'home';
    case 'End':
      return 'end';
    default:
      if (typeof event.key === 'string' && event.key.length === 1) {
        return { char: event.key };
      }
      return null;
  }
}

const command = (value) => ({ kind: 'command', command: value });
const local = (action) => ({ kind: 'local', action });
const press = (key) => command({ cmd: 'press', key });
const character = (char) => press({ char });
const panel = (id) => command({ cmd: 'panel', id });

// The action menu, the key list and the keyboard share BN's action ids.
// Only the transport needs to know which existing CRT commands implement
// the same action. Missing entries must never fall through to a CRT key.
const BN_ACTIONS = new Map([
  ['pause', '.', character('.')],
  ['LEVEL_DOWN', '>', character('[')],
  ['LEVEL_UP', '<', character(']')],
  ['center', ':', local('center_camera')],
  ['shift_n', 'K', local('pan_up')],
  ['shift_e', 'L', local('pan_right')],
  ['shift_s', 'J', local('pan_down')],
  ['shift_w', 'H', local('pan_left')],
  ['open_movement', '"'],
  ['open', 'o'],
  ['close', 'c'],
  ['smash', 's', character('X')],
  ['loot', 'O', panel('zone-activities')],
  ['examine', 'e'],
  ['jump', 'Space'],
  ['advinv', '/', panel('transfer')],
  ['pickup', 'g'],
  ['pickup_all', ','],
  ['grab', 'G', character('G')],
  ['haul', '\\'],
  ['butcher', 'B', panel('butchery')],
  ['chat', 'C', panel('chat')],
  ['look', ';', panel('look')],
  ['peek', 'X'],
  ['listitems', 'V'],
  ['zones', 'Y', panel('zones')],
  ['inventory', 'i'],
  ['compare', 'I'],
  ['organize', '='],
  ['apply', 'a'],
  ['apply_wielded', 'A'],
  ['wear', 'W'],
  ['take_off', 'T'],
  ['eat', 'E'],
  ['read', 'R'],
  ['wield', 'w'],
  ['pick_style', '_'],
  ['reload_item', 'r'],
  ['unload', 'U'],
  ['throw', 't'],
  ['fire', 'f', character('*')],
  ['cast_spell', ']'],
  ['select_fire_mode', 'F'],
  ['select_default_ammo', '{', panel('default-ammo')],
  ['drop', 'd'],
  ['drop_adj', 'D'],
  ['bionics', 'p'],
  ['mutations', '['],
  ['perks', 'Ctrl+P', panel('perks')],
  ['sort_armor', '+', panel('armor-layers')],
  ['wait', '|', panel('wait')],
  ['craft', '&'],
  ['recraft', '-'],
  ['construct', '*'],
  ['disassemble', '('],
  ['sleep', '$'],
  ['control_vehicle', '^'],
  ['auto_travel_mode', 'Ctrl+M'],
  ['safemode', '!'],
  ['ignore_enemy', "'"],
  ['whitelist_enemy', '~'],
  ['toggle_manual_combat_mode', 'Shift+Tab'],
  ['autoattack', 'Tab'],
  ['save', 'S', local('confirm_save_quit')],
  ['player_data', '@', character('%')],
  ['map', 'm', character('m')],
  ['missions', 'M', character('M')],
  ['factions', '#', panel('factions')],
  ['scores', ')', panel('scoreboard')],
  ['morale', 'v'],
  ['messages', 'P', local('toggle_log')],
  ['help', '0', local('open_help')],
  ['HELP_KEYBINDINGS', '?', local('toggle_keybindings')],
  ['zoom_out', 'Z', local('zoom_out')],
  ['zoom_in', 'z', local('zoom_in')],
  ['toggle_pixel_minimap', 'N', local('toggle_minimap')],
  ['toggle_panel_adm', '}', local('sidebar_options')],
  ['diary', 'Home', panel('diary')],
  ['action_menu', 'Enter', local('toggle_action_menu')],
  ['main_menu', 'Escape', local('open_menu')],
  ['item_action_menu', '%', panel('item-actions')],
].map(([id, key, mapping]) => [id, { key, ...(mapping ?? command({ cmd: 'action', id })) }]));

const BN_KEYS = new Map(Array.from(BN_ACTIONS, ([id, { key }]) => [key, id]));
BN_KEYS.set('PageDown', 'LEVEL_DOWN');
BN_KEYS.set('PageUp', 'LEVEL_UP');
BN_KEYS.set('x', 'look');
BN_KEYS.set('5', 'pause');
BN_KEYS.set(' ', 'jump');

// A browser preference only changes primary gameplay keys. Movement,
// aliases, modal navigation and the way back to this editor stay available.
const editableKey = key => typeof key === 'string' &&
  ((/^[!-~]$/.test(key) && !REPEATABLE_MOVE_CHARS.has(key) && !['?', 'x', '5'].includes(key))
    || key === 'Ctrl+P' || key === 'Ctrl+M');

export function editableBinding(id) {
  return editableKey(BN_ACTIONS.get(id)?.key);
}

function primaryKey(id, overrides) {
  return overrides && Object.hasOwn(overrides, id) ? overrides[id] : BN_ACTIONS.get(id)?.key;
}

// A tampered or stale preference must never introduce an arbitrary command,
// collide with a protected shortcut, or hide an action behind another one.
function cleanBindings(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const keys = new Set();
  const result = {};
  for (const [id, action] of BN_ACTIONS) {
    const key = primaryKey(id, raw);
    if (key !== action.key) {
      if (!editableBinding(id) || (key !== '' && !editableKey(key))) return {};
      result[id] = key;
    }
    if (key && keys.has(key)) return {};
    if (key) keys.add(key);
  }
  return result;
}

function mappedAction(key, overrides) {
  if (overrides) {
    for (const id of Object.keys(overrides)) {
      if (overrides[id] === key && key && editableBinding(id)) return id;
    }
  }
  const id = BN_KEYS.get(key);
  // Secondary keys such as x, 5, PageUp and PageDown stay in effect.
  return id && BN_ACTIONS.get(id).key === key && primaryKey(id, overrides) !== key ? null : id;
}

/** Preview a change. Occupied shortcuts trade places only after confirmation. */
export function rebindGameplay(overrides, id, key) {
  if (!editableBinding(id) || (key !== '' && !editableKey(key))) return null;
  const next = cleanBindings(overrides);
  const other = key ? mappedAction(key, next) : null;
  const conflict = other && other !== id ? other : null;
  if (conflict) next[conflict] = primaryKey(id, next);
  next[id] = key;
  return { bindings: cleanBindings(next), conflict };
}

/** The shortcut and the action behind a BN menu entry in a playable scenario. */
export function bnAction(id, snapshot, overrides) {
  if (snapshot?.overmap_mini?.kind !== 'scenario' || snapshot.hud?.finished) return null;
  const binding = BN_ACTIONS.get(id);
  if (!binding) return null;
  const key = primaryKey(id, overrides);
  if (id === 'pause' && snapshot.hud?.pace?.by === 'driving') return { key, ...character('.') };
  if (id === 'jump' && snapshot.hud?.pace?.by === 'driving') return { key, ...character('5') };
  return binding.key === key ? binding : { ...binding, key };
}

function pressDomKey(key) {
  const input = domKeyToInput({ key });
  return input === null ? null : press(input);
}

function campaignMap(snapshot) {
  const kind = snapshot?.overmap_mini?.kind;
  return kind === 'bn' || kind === 'campaign';
}

// The server also sends a sheet while the player edits its filter, when
// item_action is absent. A plain carried list still uses the CRT controls.
export function campaignItemWindow(snapshot) {
  if (!campaignMap(snapshot) || !snapshot.inventory) return false;
  if (snapshot.mode === 'nearby') return !!snapshot.inventory.pickup;
  return snapshot.mode === 'carried' &&
    (snapshot.item_action === 'eat' || snapshot.item_action === 'apply' || !!snapshot.editing);
}

/** An item list that BN would answer with a popup in place of a window. */
export function noItemsToShow(snapshot) {
  const sheet = snapshot?.inventory;
  return Boolean(snapshot?.item_action && sheet && !sheet.pickup && sheet.total === 0 && !sheet.filter &&
    !sheet.details && !snapshot.editing && !snapshot.question && !snapshot.status?.refused);
}

const ARROWS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']);
// BN's zone manager binds both cases. The same table labels each button.
export const ZONE_KEYS = Object.freeze({
  a: 'A', x: 'R', e: 'E', d: 'D', u: '+', n: '-', f: 'S', o: 'O', g: 'G', m: 'M',
});
// These aliases keep old replay commands separate from BN's manager keys.
// Only dispatch an action advertised by the current page of the list.
export const PICKUP_RULE_KEYS = Object.freeze({
  o: 's', a: 'a', x: 'r', c: 'c', e: 'e', d: 'd', u: '+', n: '-', v: 't', g: 'm', m: '', h: 'h', i: 'i',
});
// The attitude, distance and list columns have no letter in BN: the cursor
// picks the column and Enter changes it.
export const SAFE_RULE_KEYS = Object.freeze({
  t: 's', a: 'a', x: 'r', g: 'c', e: 'e', d: 'd', u: '+', n: '-', f: '~', c: 'i', y: 't', 0: 'm',
  b: '', h: '', m: '', z: '', l: 'Tab', o: 'Shift+Tab',
});
// SORT_ARMOR keeps its own bindings, including the distinction between
// selecting a garment (s) and sorting everything into natural order (S).
export const ARMOR_KEYS = Object.freeze({
  '.': 's', u: 'u', i: '↑', o: '↓', b: '←', t: '→', z: 'S', c: 'c',
  v: 'H', a: 'r', e: 'e', f: 'E', g: 'F1', y: 'y', n: 'n',
});

// Auto notes uses row zero for the global switch only. A filtered or
// undiscovered extra cannot be enabled, disabled or toggled.
export function autoNoteChoice(list, action) {
  if (list?.id !== 'auto_notes' || list.edit) return null;
  const row = action === 't' ? 0 : list.rows?.find(item => item.selected && item.enabled)?.id;
  const pick = list.actions?.find(item => item.key === action)?.pick;
  return row != null && pick?.cmd === 'choose' && pick.panel === list.id &&
    pick.action === action && pick.row === row ? pick : null;
}

/** The key table of a rules manager, or null on its other pages. */
export function ruleManagerKeys(list) {
  const offers = key => list?.actions?.some(item => item.key === key);
  if (list?.id === 'pickup-rules' && offers('o')) return PICKUP_RULE_KEYS;
  return list?.id === 'safe_mode' && offers('f') ? SAFE_RULE_KEYS : null;
}

// Safe mode retains t for the switch and b for the attitude in old replays.
export function tabChoice(list, previous) {
  const key = list.id === 'safe_mode' ? (previous ? 'o' : 'l') : (previous ? 'b' : 't');
  return list.actions?.find(item => item.key === key)?.pick;
}

function armorKey(key, event, list) {
  const actions = list.actions ?? [];
  const main = actions.some(item => item.key === 'z');
  const direction = {
    ArrowUp: 'i', k: 'i', 8: 'i', ArrowDown: 'o', j: 'o', 2: 'o',
    ArrowLeft: 'b', h: 'b', 4: 'b', ArrowRight: 't', l: 't', 6: 't',
  };
  const step = Object.hasOwn(direction, key) ? direction[key] : null;
  if (event.repeat && !step) return null;
  if (key === '/' && !actions.some(a => a.key === 'n')) return character('/');
  if (step && !actions.some(a => a.key === step)) {
    if (step === 'i' || step === 'o') return press(step === 'i' ? 'up' : 'down');
    return null;
  }
  const action = actions.find(item => {
    if (!Object.hasOwn(ARMOR_KEYS, item.key)) return false;
    if (step) return item.key === step;
    // A question has no row to confirm. BN's starts on No.
    if (key === 'Enter') return item.key === (actions.some(a => a.key === 'y') ? 'n' : '.');
    if (item.key === 'y' || item.key === 'n') return key.toLowerCase() === item.key;
    return main && ARMOR_KEYS[item.key] === key;
  });
  const pick = action?.pick;
  if (pick?.cmd !== 'choose' || pick.panel !== list.id || pick.action !== action.key) return null;
  if (['b', 't', 'z', 'e', 'f', 'g'].includes(action.key)) {
    if (pick.row !== 0) return null;
  } else {
    const row = list.rows?.find(item => item.selected);
    if (!row?.enabled || row.danger || row.id !== pick.row) return null;
  }
  return command(pick);
}
const SLOT_KEYS = new Set(['ArrowUp', 'ArrowDown', 'Enter', 'Escape', '1', '2', '3', '4', 'p', 'P', 'l', 'L']);
const LIST_DIRECTIONS = new Map([['8', 'up'], ['2', 'down'], ['4', 'left'], ['6', 'right']]);

const TRANSFER_SCROLL = new Set(['ArrowUp', 'ArrowDown', 'j', 'k', 'PageUp', 'PageDown']);
const TRANSFER_ACTIONS = Object.freeze({
  h: 'h', ArrowLeft: 'h', l: 'l', ArrowRight: 'l', v: 'v', V: 'v',
  i: 'i', I: 'i', 0: 'i', a: 'a', A: 'a', r: 'x', R: 'x', s: 'o', S: 'o',
  Enter: '.', m: 'm', M: 'g', ',': 'z', e: 'e', E: 'e', '*': 'u', p: 'n',
});
const TRANSFER_CHOICES = new Set([...Object.values(TRANSFER_ACTIONS), ...'123456789']);

// Keep the exact decimal spelling of ids beyond JavaScript's safe integer
// range, including vehicles in the nearby list.
function panelRowId(id) {
  if (Number.isSafeInteger(id)) return id > 0;
  if (typeof id !== 'string' || !/^[1-9]\d{0,19}$/.test(id)) return false;
  const value = BigInt(id);
  return value > Number.MAX_SAFE_INTEGER && value < 2n ** 64n;
}

// The server uses odd ids for whole places and even ids for items.
function transferItemId(id) {
  return panelRowId(id) && BigInt(id) % 2n === 0n;
}

/** Both clicks and keys require an offered choice for the current pane. */
export function transferChoice(list, action) {
  if (list?.id !== 'transfer' || list.edit || ![0, 1].includes(list.transfer?.active) ||
      !TRANSFER_CHOICES.has(action) || !Array.isArray(list.actions)) return null;
  const pick = list.actions.find(item => item?.key === action)?.pick;
  if (pick?.cmd !== 'choose' || pick.panel !== 'transfer' || pick.action !== action) return null;
  if (['.', 'm', 'g', 'z', 'e', 'u', 'n'].includes(action)) {
    const row = Array.isArray(list.rows) && list.rows.find(item => item?.selected);
    if (!row?.enabled || row.danger || !transferItemId(row.id)) return null;
    // Move all prompts for confirmation on the pane, but requires a
    // visible selection just like a move of the current stack.
    if (pick.row !== (action === 'z' ? 0 : row.id)) return null;
  } else if (pick.row !== 0) return null;
  return pick;
}

// ADVANCED_INVENTORY assigns the keypad to locations, including NumLock
// off. A legacy transfer panel instead uses f, h and v to move or haul.
// Never fall through to those commands when a pane or choice is missing.
function transferKey(key, list) {
  if (TRANSFER_SCROLL.has(key)) return pressDomKey(key);
  if (list.passage && !list.transfer) return key === 'Enter' ? press('esc') : null;
  if (['f', 'F', '/'].includes(key)) return character('/');
  const action = key === 'Tab' ? (list.transfer?.active === 0 ? 'l' : 'h')
    : /^[1-9]$/.test(key) ? key
      : Object.hasOwn(TRANSFER_ACTIONS, key) ? TRANSFER_ACTIONS[key] : null;
  const pick = transferChoice(list, action);
  return pick ? command(pick) : null;
}

const NEARBY_SCROLL = new Set(['ArrowUp', 'ArrowDown', 'k', 'j', '8', '2', 'PageUp', 'PageDown', 'Home', 'End']);
const NEARBY_ACTIONS = Object.freeze({
  Enter: '.', e: '.', E: '.', I: 'c', c: 'c', C: 'c', s: 'o', S: 'o', r: 'r', R: 'r',
  ArrowLeft: '<', h: '<', 4: '<', ArrowRight: '>', l: '>', 6: '>',
  T: 'T', x: 'x', f: 'f', a: 'a', i: 'i', n: 'n', '+': '+', '-': '-',
});
const NEARBY_CHOICES = new Set([...Object.values(NEARBY_ACTIONS), 'b', 't', 'm', 'l']);

// V uses the selected physical row for both keyboard and touch. A filtered
// row number, a paid peek on e or an old map button on m cannot replace it.
export function nearbyChoice(list, action) {
  if (list?.id !== 'listitems' || list.edit || !NEARBY_CHOICES.has(action) || !Array.isArray(list.actions)) return null;
  const pick = list.actions.find(item => item?.key === action)?.pick;
  if (pick?.cmd !== 'choose' || pick.panel !== list.id || pick.action !== action) return null;
  if (['b', 't', 'o'].includes(action)) return pick.row === 0 ? pick : null;
  // Priority rules apply to all nearby items, even with no search hits.
  // A single tab has no strip. Only the item tab offers a sort command.
  if (action === '+' || action === '-') {
    return pick.row === 0 && (!list.tabs || list.tabs.active === 0) && nearbyChoice(list, 'o') ? pick : null;
  }
  // A whole-list r resets the item filter. A creature's a/r changes only
  // the selected row's safemode rule, even when V has just one tab.
  if (action === 'r' && pick.row === 0) return list.filter && nearbyChoice(list, 'o') ? pick : null;
  if ((action === 'a' || action === 'r') && (!Array.isArray(list.rows) || nearbyChoice(list, 'o'))) return null;
  if (action === 'i' && pick.row === 0) return pick;
  if (!panelRowId(pick.row)) return null;
  const row = Array.isArray(list.rows) && list.rows.find(entry => entry?.selected);
  if (list.rows !== undefined && (!row?.enabled || row.danger || row.id !== pick.row)) return null;
  return pick;
}

function nearbyKey(key, event, list) {
  if (list.edit) return null;
  if (NEARBY_SCROLL.has(key)) {
    if (['k', '8'].includes(key)) return press('up');
    if (['j', '2'].includes(key)) return press('down');
    return pressDomKey(key);
  }
  if (event.repeat) return null;
  // Only LIST_ITEMS offers a whole-list sort, including on an empty
  // search. LIST_MONSTERS reserves lowercase f for the live aim choice.
  if (key === '/' || ((key === 'f' || key === 'F') && nearbyChoice(list, 'o'))) return character('/');
  const action = key === 'Tab' ? (event.shiftKey ? 'b' : 't')
    : Object.hasOwn(NEARBY_ACTIONS, key) ? NEARBY_ACTIONS[key] : null;
  const pick = nearbyChoice(list, action);
  // Only RESET_FILTER also accepts uppercase R.
  return pick && (key !== 'R' || pick.row === 0) ? command(pick) : null;
}

// BN rotates the eight local map directions clockwise by one step in
// isometric tiles. The server and the replay both use world directions.
const MAP_DIGITS = Object.freeze({
  ArrowUp: '8', k: '8', 8: '8', u: '9', 9: '9',
  ArrowRight: '6', l: '6', 6: '6', n: '3', 3: '3',
  ArrowDown: '2', j: '2', 2: '2', b: '1', 1: '1',
  ArrowLeft: '4', h: '4', 4: '4', y: '7', 7: '7',
});
const ISO_STEPS = Object.freeze({ 8: '9', 9: '6', 6: '3', 3: '2', 2: '1', 1: '4', 4: '7', 7: '8' });

const VEHICLE_VIEW_KEYS = Object.freeze({
  z: 'vehicle_zoom_in', Z: 'vehicle_zoom_out',
  '-': 'vehicle_parts_up', '=': 'vehicle_parts_down', '^': 'vehicle_parts_up', V: 'vehicle_parts_down',
  '<': 'vehicle_parts_up', '>': 'vehicle_parts_down',
  '[': 'vehicle_summary_up', ']': 'vehicle_summary_down', '{': 'vehicle_summary_up', '}': 'vehicle_summary_down',
});
const VEHICLE_WORK_KEYS = new Set('eairomfdspwc<>');
// LEVEL_UP and LEVEL_DOWN of BN. Without decks < and > still scroll the parts.
const VEHICLE_DECK_KEYS = Object.freeze({ '<': '<', '>': '>', PageUp: '<', PageDown: '>' });

export function inspectingVehicle(list) {
  return list?.id === 'vehicle-inspection' && Boolean(list.vehicle_plan) && !list.edit;
}

// The deck in view. Its outline shows the squares of the deck below that have
// no part here, so none of them can hide or replace a mount.
function deckView(deck, taken) {
  if (typeof deck?.name !== 'string' || typeof deck.below !== 'string') return null;
  const drawn = new Set(taken);
  const outline = (Array.isArray(deck.outline) ? deck.outline.slice(0, 512) : []).filter(at => {
    if (!Array.isArray(at) || !at.every(Number.isSafeInteger) || at.length !== 2 || drawn.has(at.join())) return false;
    drawn.add(at.join());
    return true;
  });
  return { name: deck.name, below: deck.below, outline };
}

// Match each spot on the front-up diagram to the server's physical row.
// Never derive a command from the order of the mounts or from the glyph.
export function vehiclePlan(list) {
  if (!inspectingVehicle(list) || !Array.isArray(list.rows) || list.rows.length > 512) return null;
  const plan = list.vehicle_plan;
  if (!Array.isArray(plan.mounts) || !plan.mounts.length || plan.mounts.length > 512) return null;
  const rows = new Map(list.rows.map(row => [row?.id, row]));
  if (rows.size !== list.rows.length) return null;
  const mounts = [];
  const seen = new Set();
  let selected = null;
  for (const spot of plan.mounts) {
    const row = rows.get(spot?.row);
    if (!spot || !row || !Number.isSafeInteger(spot.x) || !Number.isSafeInteger(spot.y) ||
        !Number.isFinite(spot.condition) || spot.condition < 0 || spot.condition > 100 ||
        !Array.isArray(spot.parts) || typeof spot.symbol !== 'string') return null;
    const at = spot.x + ',' + spot.y;
    if (seen.has(at)) return null;
    seen.add(at);
    rows.delete(spot.row);
    const id = spot.row;
    const pick = row.command;
    const enabled = panelRowId(id) && row.enabled !== false && !row.danger && pick?.cmd === 'choose' &&
      pick.panel === list.id && pick.action === ' ' && pick.row === id;
    const mount = { ...spot, pick: enabled ? pick : null };
    mounts.push(mount);
    if (row.selected) {
      if (selected) return null;
      selected = mount;
    }
  }
  if (!selected) return null;
  const actions = [];
  if (selected.pick && Array.isArray(list.actions)) {
    for (const item of list.actions.slice(0, 512)) {
      const pick = item?.pick;
      if (VEHICLE_WORK_KEYS.has(item?.key) && pick?.cmd === 'choose' && pick.panel === list.id &&
          pick.action === item.key && pick.row === selected.row && !actions.some(a => a.key === item.key)) {
        actions.push(item);
      }
    }
  }
  return { name: plan.name, summary: plan.summary, overview: plan.overview, mounts, selected, actions, deck: deckView(plan.deck, seen) };
}

function vehicleKey(key, event, list) {
  if (['Escape', 'q', 'Q', ' '].includes(key)) return event.repeat ? null : press('esc');
  const plan = vehiclePlan(list);
  if (!plan) return null;
  if (plan.deck && Object.hasOwn(VEHICLE_DECK_KEYS, key)) {
    const step = plan.actions.find(action => action.key === VEHICLE_DECK_KEYS[key]);
    return step && !event.repeat ? command(step.pick) : null;
  }
  if (Object.hasOwn(VEHICLE_VIEW_KEYS, key)) return local(VEHICLE_VIEW_KEYS[key]);
  if (Object.hasOwn(MAP_DIGITS, key)) {
    // The plan axes are independent of the world's isometric projection.
    const index = Number(MAP_DIGITS[key]) - 1;
    const dx = index % 3 - 1;
    const dy = 1 - Math.floor(index / 3);
    let nearest;
    let distance = Infinity;
    for (const mount of plan.mounts) {
      const x = mount.x - plan.selected.x;
      const y = mount.y - plan.selected.y;
      if (!mount.pick || Math.sign(x) !== dx || Math.sign(y) !== dy) continue;
      const gap = x * x + y * y;
      if (gap < distance) {
        nearest = mount;
        distance = gap;
      }
    }
    return nearest ? command(nearest.pick) : null;
  }
  const item = plan.actions.find(action => action.key === key);
  return item && !event.repeat ? command(item.pick) : null;
}

function worldDigit(key, projection) {
  if (!Object.hasOwn(MAP_DIGITS, key)) return null;
  const digit = MAP_DIGITS[key];
  return projection === 'isometric' ? ISO_STEPS[digit] : digit;
}

// Direction labels and buttons arrive in world coordinates. Display the
// matching physical keypad key without changing the button's command.
const ISO_DIGITS = new Map([...'12346789'].map(key => [ISO_STEPS[key], key]));
export function screenDirection(world, projection) {
  return projection === 'isometric' ? ISO_DIGITS.get(world) ?? world : world;
}

function directionKey(key, projection = 'square', driving = false) {
  if (!driving && projection === 'isometric' && Object.hasOwn(MAP_DIGITS, key)) return character(worldDigit(key, projection));
  if (ARROWS.has(key)) return pressDomKey(key);
  if (!REPEATABLE_MOVE_CHARS.has(key)) return null;
  if (!driving) return character(key);
  // Driving takes four cardinal arrows plus four diagonal steer+throttle keys.
  const diagonal = { 7: '7', y: '7', 9: '9', u: '9', 1: '1', b: '1', 3: '3', n: '3' }[key];
  if (diagonal) return character(diagonal);
  const direction = LIST_DIRECTIONS.get(key) ?? { k: 'up', j: 'down', h: 'left', l: 'right' }[key];
  return direction ? press(direction) : null;
}

function hasMoveChoicePrompt(snapshot) {
  const rows = snapshot?.actions;
  return Array.isArray(rows) && rows.length > 0 && rows.every(row =>
    row?.pick?.cmd === 'key' && typeof row.key === 'string' &&
    row.key.length === 1 && row.key !== '$' && row.key === row.pick.key);
}

// Local map movement and direction prompts outside scenario worlds share the
// same isometric screen axes as scenarioKey, while driving, overmap, menus,
// lists, text entry and direct answer prompts keep their own axes.
function rotatesLocalDirection(snapshot) {
  if (!snapshot || snapshot.editing || snapshot.question || snapshot.status?.slots?.selected != null) {
    return false;
  }
  const { mode, map } = snapshot;
  if (mode === 'move') {
    return Boolean(
      map &&
        !snapshot.list &&
        !snapshot.hud?.finished &&
        snapshot.hud?.pace?.by !== 'driving' &&
        !snapshot.status?.vehicle?.driving &&
        !hasMoveChoicePrompt(snapshot),
    );
  }
  if (mode === 'aim' || mode === 'open' || mode === 'close' || mode === 'reach') {
    return map !== false;
  }
  if (mode === 'panel') return Boolean(map);
  if (mode === 'homestead') {
    return Boolean(
      snapshot.construction?.placing ||
        snapshot.actions?.some(row => /^[1-46-9]$/.test(row?.key)),
    );
  }
  if ((mode === 'carried' || mode === 'nearby') && !snapshot.scrollable && !snapshot.item_action) {
    return snapshot.actions?.length === 8 &&
      snapshot.actions.every(row => /^[1-46-9]$/.test(row?.key));
  }
  return false;
}

/** BN names a visible key that has no action, and where to see the keys. */
function unknownKey(key) {
  // The backquote opens the Lua console of BN, which no browser has.
  return key !== '`' && /^[\p{L}\p{N}\p{P}\p{S}]$/u.test(key) ? command({ cmd: 'action', id: 'unknown/' + key }) : null;
}

function targetKey(key, event, snapshot, projection, shiftView = false) {
  if (shiftView) {
    if (key === '0') return local('aim_center');
    const digit = worldDigit(key, projection);
    if (digit) return local('aim_pan_' + digit);
  }
  switch (key) {
    case '*': return local(event.repeat ? 'noop' : 'aim_snap');
    case 'v': return local(event.repeat ? 'noop' : 'aim_shift');
    case 'Tab': return character(event.shiftKey ? '[' : ']');
    case 'PageUp': return character('[');
    case 'PageDown': return character(']');
    case '0': return character('0');
    case 'Enter':
    case 'f': return character('.');
    case '.':
    case '5':
    case 's':
    case 'F': {
      // Throws have no AIM, and a single-mode gun cannot switch modes.
      const action = key === '.' || key === '5' ? '+' : 'm';
      const pick = snapshot.actions?.find(row => row.key === action)?.pick;
      return pick?.cmd === 'key' && pick.key === action ? character(action) : null;
    }
    case 'a':
    case 'c':
    case 'p':
    case 'o': {
      // The server offers only the sight modes and ammo picker of this
      // weapon. A raw 'p' press saves, and the legacy 'a' cursor moves west.
      if (event.repeat || (snapshot.aim?.blocked && key !== 'o')) return null;
      const pick = snapshot.actions?.find(row => row.key === key)?.pick;
      return pick?.cmd === 'key' && pick.key === (key === 'a' ? 'z' : key)
        ? command(pick) : null;
    }
    default: return directionKey(key, projection);
  }
}

// TARGET binds the vertical wheel to the same actions as PageUp/PageDown.
// Browsers report a trackpad pinch as Ctrl+wheel, which still zooms the map.
export function targetWheelCommand(event, snapshot, { role, keymap }) {
  if (!event.deltaY || event.ctrlKey || !canSendCommand(role) || keymap !== 'bn' ||
      snapshot?.overmap_mini?.kind !== 'scenario' || snapshot.mode !== 'aim') return null;
  return targetKey(event.deltaY < 0 ? 'PageUp' : 'PageDown', event, snapshot).command;
}

// The same examine panel also carries read-only wound reports and YESNO
// questions. Only ordinary BN choice lists use UILIST's filter and Esc.
export function examineUilist(list) {
  if (list?.id !== 'examine' || list.npc_confirmation || list.passage) return false;
  const rows = list.rows;
  if (!rows?.length) return Boolean(list.filter || list.edit);
  if (rows.length === 2 && rows[0].shortcut === 'y' && rows[1].shortcut === 'n') return false;
  return rows.some(row => row.shortcut);
}

// BN UILIST moves three physical rows per wheel event. Clamp at the
// boundary before skipping disabled entries. Never execute a row here.
export function menuWheelCommand(event, snapshot, { role, keymap }) {
  const list = snapshot?.list;
  const rows = list?.rows;
  if (!Number.isFinite(event.deltaY) || !event.deltaY || event.ctrlKey || event.metaKey ||
      !canSendCommand(role) || keymap !== 'bn' || snapshot?.overmap_mini?.kind !== 'scenario' ||
      snapshot.mode !== 'panel' || snapshot.map || snapshot.editing || snapshot.question ||
      !['examine', 'chat'].includes(list?.id) || list.npc_confirmation || list.edit || list.passage ||
      !Array.isArray(rows) || !rows.some(row => row?.shortcut) ||
      (rows.length === 2 && rows[0]?.shortcut === 'y' && rows[1]?.shortcut === 'n')) return null;
  const start = rows.findIndex(row => row?.selected);
  if (start < 0) return null;
  const dir = Math.sign(event.deltaY);
  let index = Math.max(0, Math.min(rows.length - 1, start + dir * 3));
  for (let n = 0; n < rows.length; n++) {
    const row = rows[index];
    if (row?.enabled) {
      const pick = row.command;
      if (index === start || pick?.cmd !== 'choose' || pick.panel !== list.id || pick.row !== row.id) return null;
      return { cmd: 'choose', panel: list.id, row: row.id, action: ' ' };
    }
    index = (index + dir + rows.length) % rows.length;
  }
  return null;
}

function validChartSize(size) {
  return Array.isArray(size) && size.length === 2 &&
    size.every(n => Number.isInteger(n) && n > 0 && n <= 255 && n % 2 === 1);
}

// The overmap is centered on the inspected tile, not on the survivor.
// Its outer rows may be clipped on a small display. Use the complete
// rendered grid, in CSS pixels, so a resize needs no cached scale.
export function overmapSelection(center, size, bounds, x, y) {
  if (!validChartSize(size) || !bounds || !(bounds.width > 0 && bounds.height > 0)) return null;
  const [cols, rows] = size;
  const col = Math.floor((x - bounds.left) * cols / bounds.width);
  const row = Math.floor((y - bounds.top) * rows / bounds.height);
  if (!(col >= 0 && row >= 0 && col < cols && row < rows)) return null;
  return overmapOffset(center, size, col - (cols >> 1), row - (rows >> 1));
}

// Pointer clicks and edge scrolling share the server's chart revision
// check. The highest zoom has only three rows above and below the cursor.
export function overmapOffset(center, size, dx, dy) {
  const signed = n => Number.isInteger(n) && n >= -2147483648 && n <= 2147483647;
  if (!Array.isArray(center) || center.length !== 3 || !center.every(signed) ||
      !validChartSize(size) || !signed(dx) || !signed(dy)) return null;
  const limit = (delta, extent) => Math.sign(delta) * Math.min(Math.abs(delta), extent >> 1);
  const at = [center[0] + limit(dx, size[0]), center[1] + limit(dy, size[1]), center[2]];
  if (!at.every(signed) || at.every((v, i) => v === center[i])) return null;
  return { cmd: 'map_note', at, action: { op: 'inspect', center, size } };
}

// The NPC warning is a BN YESNO popup. Resolve a direct answer against
// the displayed resident and action, so a late key cannot answer another.
function npcConfirmationKey(key, event, list) {
  if (event.repeat) return null;
  if (key === 'Escape') return press('esc');
  if (key === 'Enter') return press('enter');
  if (key === 'ArrowLeft' || key === 'h' || key === '4') return press('left');
  if (key === 'ArrowRight' || key === 'l' || key === '6') return press('right');
  if (key !== 'Y' && key !== 'N') return key === '/' ? local('noop') : null;
  const row = list.rows?.find(entry => entry.shortcut === key);
  const pick = row?.command;
  return row?.enabled && pick?.cmd === 'choose' && pick.panel === 'examine' &&
    pick.row === row.id && pick.action === '.' ? command(pick) : null;
}

// Chat, companion orders and the emote picker have independent letters.
// An emote can even have q, p, r or a vi direction as its shortcut.
function chatKey(key, event, list) {
  const row = list.rows?.find(entry => entry.shortcut === key);
  if (row) {
    const pick = row.command;
    return !event.repeat && row.enabled && !row.danger && pick?.cmd === 'choose' &&
      pick.panel === 'chat' && pick.row === row.id && pick.action === '.' ? command(pick) : null;
  }
  if (['Escape', 'q', 'Q', ' '].includes(key)) return press('esc');
  if (key === 'ArrowUp' || key === 'k' || event.code === 'Numpad8') return press('up');
  if (key === 'ArrowDown' || key === 'j' || event.code === 'Numpad2') return press('down');
  if (key === 'PageUp' || key === 'PageDown') return pressDomKey(key);
  if (!event.repeat && (key === 'Enter' || key === '/')) return pressDomKey(key);
  return null;
}

// The partner picker also uses "talk", but only an ongoing exchange has
// a passage and reply letters. A filter can leave gaps in those letters.
const dialogueReplies = list => list?.id === 'talk' && Boolean(list.passage);
const DIALOGUE_SCROLL = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown']);

// The header, keyboard and help share the same live, whole-list choices.
// A selected warning reserves uppercase Y for its explicit confirmation.
export function dialogueQuickActions(list) {
  const warning = list.rows?.some(row => row.selected && row.danger);
  return [...'LSYO'].filter(key => key !== 'Y' || !warning).map(key =>
    list.actions?.find(item => item.key === key && item.pick?.cmd === 'choose' &&
      item.pick.panel === 'talk' && item.pick.row === 0 && item.pick.action === key)).filter(Boolean);
}

function dialogueKey(key, event, list) {
  if (DIALOGUE_SCROLL.has(key)) return pressDomKey(key);
  if (event.repeat) return null;
  if (key === '/') return pressDomKey(key);

  const choose = (pick, id, action) => pick?.cmd === 'choose' && pick.panel === 'talk' &&
    pick.row === id && pick.action === action ? command(pick) : null;
  const action = (letter, id) => choose(list.actions?.find(item => item.key === letter)?.pick, id, letter);
  const row = key === 'Enter' || key === 'Y' ? list.rows?.find(item => item.selected)
    : /^[a-z]$/.test(key) && list.rows?.find(item => item.shortcut === key);
  if (key === 'Escape' || (key === 'x' && !row)) return action('x', 0);
  const quick = dialogueQuickActions(list).find(item => item.key === key);
  if (quick) return command(quick.pick);
  if (!row || !Number.isSafeInteger(row.id) || row.id <= 0) return null;

  // A direct shortcut can highlight a locked or dangerous reply. Only
  // uppercase Y may confirm the currently selected, enabled warning.
  if (key === 'Y') return row.enabled && row.danger ? action('y', row.id) : null;
  if (row.enabled && !row.danger) return choose(row.command, row.id, '.');
  return key === 'Enter' ? null : choose(row.command, row.id, ' ');
}

// A result belongs to the private search that supplied this cursor. Send
// the same term and index back on keyboard and pointer actions.
export function overmapSearchCommand(sheet, op) {
  const { term, index } = sheet.search;
  return { cmd: 'map_note', at: sheet.center, action: { op, term, index } };
}

function overmapSearchKey(key, event, sheet) {
  const { count } = sheet.search;
  if (event.repeat) return local('noop');
  if (['Escape', 'q', 'Q', ' '].includes(key)) return command(overmapSearchCommand(sheet, 'search_cancel'));
  if (!count && key === '/') return local('note_/');
  // With no match, Enter dismisses the message and keeps the original map cursor.
  if (key === 'Enter') return command(overmapSearchCommand(sheet, count ? 'search_confirm' : 'search_cancel'));
  if (key === 'Tab' && count > 1) {
    return command(overmapSearchCommand(sheet, event.shiftKey ? 'search_prev' : 'search_next'));
  }
  // Keep Tab on this result and prevent Firefox Quick Find.
  return key === 'Tab' || key === '/' ? local('noop') : null;
}

function overmapPoint(at) {
  return Array.isArray(at) && at.length === 3 &&
    at.every(n => Number.isInteger(n) && n >= -2147483648 && n <= 2147483647) && Math.abs(at[2]) <= 10;
}

export function overmapTravel(sheet) {
  const travel = sheet?.travel;
  if (!travel || typeof travel.confirm !== 'boolean' || !overmapPoint(sheet.center) ||
      !Number.isInteger(travel.serial) || travel.serial < 0 || travel.serial > 0xffffffff ||
      !Array.isArray(travel.path) || !travel.path.every(overmapPoint)) return null;
  return travel;
}

// Skip validating a long preview on every pan key when no question is open.
function travelQuestion(sheet) {
  return Boolean(sheet?.travel?.confirm && overmapTravel(sheet));
}

export function atTravelDestination(sheet) {
  return !sheet.travel.error && sheet.travel.path.at(-1)?.every((v, i) => v === sheet.center[i]);
}

// A preview and its answer both belong to the displayed cursor and
// revision. Only the server can advance a second W to the question.
export function overmapTravelCommand(sheet, yes) {
  const travel = overmapTravel(sheet);
  if (!travel) return null;
  const { serial, confirm } = travel;
  if (yes === undefined && !confirm && !sheet.search) {
    return { cmd: 'map_note', at: sheet.center, action: { op: 'travel', serial } };
  }
  if (!confirm || typeof yes !== 'boolean' || (yes && !atTravelDestination(sheet))) return null;
  return { cmd: 'map_note', at: sheet.center, action: { op: 'travel_answer', serial, yes } };
}

// The owner's visible marks are also the capability signal. Older servers
// only send notes. Never forward these keys as ordinary gameplay actions.
const OVERMAP_MARKS = Object.freeze({ E: 'toggle_explored', P: 'toggle_path', c: 'toggle_waypoint' });
export function overmapMarkCommand(sheet, key) {
  if (!Object.hasOwn(OVERMAP_MARKS, key) || sheet?.search || travelQuestion(sheet) ||
      !Array.isArray(sheet?.explored) || !Array.isArray(sheet.path)) return null;
  const at = sheet.center;
  if (!overmapPoint(at)) return null;
  return { cmd: 'map_note', at, action: { op: OVERMAP_MARKS[key] } };
}

function overmapKey(key, snapshot, event) {
  // BN discards the confirmed position when viewing the ordinary map.
  if (key === 'Enter') return press('esc');
  if (key === 'W') {
    const travel = !event.repeat && !snapshot.map && !snapshot.list && overmapTravelCommand(snapshot.map_notes);
    return travel ? command(travel) : null;
  }
  const mark = overmapMarkCommand(snapshot.map_notes, key);
  if (mark) return event.repeat ? null : command(mark);
  if (snapshot.map_notes && ['N', 'L', 'D', 'G', '/'].includes(key)) return local('note_' + key);
  // An older server knows none of these switches.
  if (snapshot.chart_tiles?.view) {
    if (key === 'B' && snapshot.map_notes) return local('note_B');
    if (['O', 'A', 'C', 'T', 'H', 'w'].includes(key)) return event.repeat ? local('noop') : character(key);
  }
  if (key === 'PageUp') return character('<');
  if (key === 'PageDown') return character('>');
  if (['0', '.', '<', '>', 'f', 'm', 'M', 'z', 'Z'].includes(key)) return character(key);
  // H and L are overmap actions in BN, not west and east.
  return directionKey(key);
}

// Interrupted animal work keeps the map open. Stair, theft and Lua
// questions cover it. Both replace the entire set of movement actions.
// Vehicle controls also use direct keys, but always include the $ menu.
export function scenarioMoveChoices(snapshot) {
  const rows = snapshot?.actions;
  if (snapshot?.overmap_mini?.kind !== 'scenario' ||
      snapshot.list || snapshot.editing || snapshot.hud?.finished || snapshot.question ||
      snapshot.status?.slots?.selected != null || !Array.isArray(rows) || !rows.length) return null;
  // Claiming a vehicle door keeps its original direction mode while the
  // theft question covers the map. Its y and n are answers in every projection.
  if (snapshot.mode !== 'move' && !(snapshot.map === false &&
      (snapshot.mode === 'open' || snapshot.mode === 'close') && rows.length === 4 &&
      ['y', 'n', 'a', 'v'].every(key => rows.some(row => row?.key === key)))) return null;
  return rows.every(row => row?.pick?.cmd === 'key' && typeof row.key === 'string' &&
    row.key.length === 1 && row.key !== '$' && row.key === row.pick.key) ? rows : null;
}

// A held answer must not become a movement command when the prompt closes.
function scenarioSmashPrompt(snapshot) {
  return snapshot?.overmap_mini?.kind === 'scenario' && snapshot.mode === 'panel' &&
    snapshot.map && snapshot.list?.id === 'smash';
}

/** Translate a BN key in its current input context, without touching text. */
function scenarioKey(key, event, snapshot, { bindings: overrides, projection, shiftAimView, powers }) {
  const { mode, map, hud, status } = snapshot;
  if (status?.slots?.selected != null) return SLOT_KEYS.has(key) ? pressDomKey(key) : null;
  const transfer = mode === 'panel' && !map && snapshot.list?.id === 'transfer';
  if (transfer && event.repeat && !(snapshot.editing ? key === 'Backspace' : TRANSFER_SCROLL.has(key))) {
    return local('noop');
  }
  // Holding Enter to finish a recipe filter must not start the first match.
  if (mode === 'crafting' && key === 'Enter' && event.repeat) return local('noop');
  if (snapshot.editing) return pressDomKey(key);
  if (scenarioSmashPrompt(snapshot) && (event.repeat || key === 'Enter')) return null;
  if (key === '?') return local('toggle_keybindings');
  if (!map && mode === 'panel' && inspectingVehicle(snapshot.list)) return vehicleKey(key, event, snapshot.list);
  if (mode === 'overmap' && snapshot.map_notes?.search) return overmapSearchKey(key, event, snapshot.map_notes);

  if (mode === 'crafting') {
    // A restored CRT menu still accepts its own numeric batch entry. Only
    // the BN recipe browser advertises these choices.
    const offers = shortcut => snapshot.actions?.some(row => row.key === shortcut);
    const cancel = ['Escape', 'q', 'Q', ' '].includes(key);
    if (offers('e') && !offers('b')) {
      if (cancel) return press('esc');
      return ['Enter', 'e', 'E'].includes(key) ? character('e') : null;
    }
    if (offers('b')) {
      if (cancel) return press('esc');
      if (key === 'Enter') return press('enter');
      if (key === 'Tab') return character(event.shiftKey ? '[' : ']');
      const recipe = {
        ArrowUp: 'k', ArrowDown: 'j', ArrowLeft: 'h', ArrowRight: 'l',
        '8': 'k', '2': 'j', '4': 'h', '6': 'l', k: 'k', j: 'j', h: 'h', l: 'l',
        f: '/', F: '/', '/': '/', r: '=', R: '=', b: 'b', u: 'u', '*': '*', s: '!', e: 'e', E: 'e',
        v: 'v', V: 'V', U: 'U',
        '[': 'a', ']': 'd', PageUp: '{', PageDown: '}',
      };
      return Object.hasOwn(recipe, key) ? character(recipe[key]) : null;
    }
    if (offers('>') && key === 'Enter') return character('>');
  }

  if (mode === 'character' && snapshot.character_sheet) {
    if (['Escape', '@', 'q', 'Q', ' '].includes(key)) return press('esc');
    if (key === 'Tab') return local(event.shiftKey ? 'sheet_prev' : 'sheet_next');
    const moves = {
      ArrowLeft: 'prev', ArrowRight: 'next', h: 'prev', l: 'next', '[': 'prev', ']': 'next',
      ArrowUp: 'up', ArrowDown: 'down', k: 'up', j: 'down', '8': 'up', '2': 'down',
      PageUp: 'pgup', PageDown: 'pgdn', Home: 'home', End: 'end', Enter: 'confirm',
    };
    if (event.repeat && key === 'Enter') return local('noop');
    return Object.hasOwn(moves, key) ? local('sheet_' + moves[key]) : null;
  }

  // BN's bionics and mutations: a letter works the entry at once. The pages
  // that only CRT has take the capital letter of their own key.
  if (snapshot.powers && !snapshot.list && powers?.prompt) {
    // `=` waits for an entry and then for its letter: every key is an answer.
    const name = { Escape: 'cancel', Enter: 'confirm', ArrowUp: 'up', ArrowDown: 'down' }[key] ?? key;
    return event.repeat || BARE_MODIFIERS.has(key) ? local('noop') : local('power_' + name);
  }
  if (snapshot.powers && !snapshot.list && !['Escape', 'Enter'].includes(key)) {
    if (snapshot.powers.kind === 'bionics' && /^[SHAs]$/.test(key)) {
      return event.repeat ? null : local('power_' + key);
    }
    const move = { ArrowUp: 'up', ArrowDown: 'down', Tab: 'tab', '!': 'examine' }[key];
    if (move) return local('power_' + move);
    if (!snapshot.powers.aiming) {
      if (powers?.letters?.includes(key)) return event.repeat ? null : local('power_' + key);
      if (key === '=') return event.repeat ? null : local('power_reassign');
      if (/^[a-z]$/.test(key)) return event.repeat ? null : local('power_' + key);
      if (/^[A-Z]$/.test(key)) return character(key.toLowerCase());
    }
  }

  const choices = scenarioMoveChoices(snapshot);
  if (choices) {
    if (event.repeat) return null;
    // Enter answers the stair and theft questions. The server knows that BN
    // starts them on No.
    const asks = ['yn', 'ynav'].includes(choices.map(row => row.key).join(''));
    if (asks && key === 'Enter') return press('enter');
    if (map && key === 'Enter') return local('toggle_action_menu');
    if (map && key === 'Escape') return local('open_menu');
    if (!map && ['Escape', 'q', 'Q', ' '].includes(key)) return press('esc');
    const choice = choices.find(row => row.key === key) ??
      choices.find(row => row.key === key.toLowerCase());
    return choice ? command(choice.pick) : null;
  }

  if (map && mode === 'move' && !snapshot.list) {
    // A click previews a path. Confirming it must not open the action menu.
    if (status?.route && (key === 'Enter' || key === ' ')) return pressDomKey(key);
    if (key === 'Escape') return status?.route ? command({ cmd: 'stop' }) : local('open_menu');
    if (hud?.finished) return key === 'r' || key === 'R' ? command({ cmd: 'restart' }) : null;
    if (key === 'Tab' && event.shiftKey) key = 'Shift+Tab';
    const id = mappedAction(key, overrides);
    // Holding a rebound camera key cannot repeat a newly assigned action.
    if (event.repeat && id && overrides?.[id] === key && !id.startsWith('shift_') && !isZoom(id)) return local('noop');
    const binding = bnAction(id, snapshot, overrides);
    if (binding) return binding.kind === 'local' ? local(binding.action) : command(binding.command);
    return directionKey(key, projection, hud?.pace?.by === 'driving') ??
      (id || event.repeat ? null : unknownKey(key));
  }

  if (!map && mode === 'panel' && snapshot.list?.id === 'examine' && snapshot.list.npc_confirmation) {
    return npcConfirmationKey(key, event, snapshot.list);
  }
  if (!map && mode === 'panel' && snapshot.list?.id === 'chat') {
    return chatKey(key, event, snapshot.list);
  }
  if (!map && mode === 'panel' && dialogueReplies(snapshot.list)) {
    return dialogueKey(key, event, snapshot.list);
  }

  if (!map && mode === 'panel' && snapshot.list?.id === 'vehicle-controls') {
    if (event.repeat) return local('noop');
    if (key === 'Escape' || key === ' ') return press('esc');
    const row = snapshot.list.rows?.find(entry => entry.shortcut === key)
      ?? snapshot.list.rows?.find(entry => entry.shortcut === key.toLowerCase());
    if (row) return row.enabled ? command({ cmd: 'choose', panel: 'vehicle-controls', row: row.id, action: '.' }) : local('noop');
    if (['q', 'Q'].includes(key)) return press('esc');
    if (['ArrowUp', 'ArrowDown', 'Enter', 'j', 'k'].includes(key)) return pressDomKey(key);
    return null;
  }

  if (!map && mode === 'panel' && snapshot.list?.id === 'interrupted') {
    // CANCEL_ACTIVITY_OR_IGNORE_QUERY has Y, N, M and I in either case, and
    // Esc is No. A held key must not answer the next question as well.
    const letter = key === 'Escape' ? 'N' : key.toUpperCase();
    const row = snapshot.list.rows?.find(entry => entry.cells?.[0] === letter);
    if (event.repeat) return local('noop');
    if (row) return command({ cmd: 'choose', panel: 'interrupted', row: row.id, action: '.' });
    return ['Enter', 'ArrowUp', 'ArrowDown'].includes(key) ? pressDomKey(key) : null;
  }

  // A modal's BN QUIT is not the server's Quit command. The server also
  // reserves p and r for saving and restarting outside an editor.
  if (key === 'Escape') return press('esc');
  // `help::display_help` looks for a topic before it reads q as quit.
  const topic = mode === 'panel' && snapshot.list?.id === 'help' &&
    snapshot.list.rows?.find(row => row.cells?.[0] === key.toLowerCase());
  if (topic) return event.repeat ? null : command({ cmd: 'choose', panel: 'help', row: topic.id, action: '.' });
  if (['q', 'Q', ' '].includes(key)) {
    if (mode === 'community') return null;
    if (map || mode !== 'panel' || !examineUilist(snapshot.list)) return press('esc');
    // A treatment menu can offer a real q row when no limb would benefit.
    if (!snapshot.list.rows?.some(row => row.shortcut === key)) return null;
  }
  if (transfer) return transferKey(key, snapshot.list);
  if (mode === 'panel' && !map && snapshot.list?.id === 'armor-layers') {
    return armorKey(key, event, snapshot.list);
  }
  // Dropping next to the player and deploying an item ask for all eight
  // directions in the item menu. Quantity entry also offers 0 and 5.
  if ((mode === 'carried' || mode === 'nearby') && !snapshot.scrollable && !snapshot.item_action &&
      Object.hasOwn(MAP_DIGITS, key) &&
      snapshot.actions?.length === 8 && snapshot.actions.every(row => /^[1-46-9]$/.test(row.key))) {
    return directionKey(key, projection);
  }
  if (mode === 'nearby' && snapshot.inventory?.pickup) {
    if (snapshot.inventory.pickup.overflow) {
      const choice = snapshot.actions?.find(row => row.key === key);
      return !event.repeat && choice ? command(choice.pick) : local('noop');
    }
    const nav = {
      Enter: '.', ArrowUp: 'k', ArrowDown: 'j', ArrowLeft: 'h', ArrowRight: 'l',
      Tab: event.shiftKey ? '[' : ']', Backspace: '\b', Home: '{', End: '}',
    };
    if (key === 'PageUp' || key === 'PageDown') return local(key === 'PageUp' ? 'pickup_up' : 'pickup_down');
    const keypad = event.code?.startsWith('Numpad') && { 8: 'k', 2: 'j', 4: 'h', 6: 'l' }[key];
    const step = keypad || (Object.hasOwn(nav, key) ? nav[key] : /^[a-zA-Z0-9:,;/.\x60]$/.test(key) ? key : null);
    if (event.repeat && !['k', 'j'].includes(step)) return local('noop');
    return step ? command({ cmd: 'action', id: 'pickup/key/' + step }) : null;
  }
  if (mode === 'homestead') {
    const offers = shortcut => snapshot.actions?.some(row => row.key === shortcut);
    if (snapshot.construction?.placing || snapshot.actions?.some(row => /^[1-46-9]$/.test(row.key))) {
      return event.repeat ? null : directionKey(key, projection);
    }
    if (offers('*')) {
      if (key === 'Enter') return event.repeat ? null : press('enter');
      if (key === 'Tab') return character(event.shiftKey ? '[' : ']');
      if (key === '>' || key === '-') return offers(key) && !event.repeat ? character(key) : null;
      if (key === '[' || key === ']') return local(key === '[' ? 'text_up' : 'text_down');
      const construction = {
        ArrowUp: 'k', ArrowDown: 'j', ArrowLeft: '[', ArrowRight: ']',
        '8': 'k', '2': 'j', '4': '[', '6': ']', k: 'k', j: 'j', h: '[', l: ']',
        f: '/', F: '/', '/': '/', r: '!', R: '!', '*': '*', ';': ';',
        PageUp: 'a', PageDown: 'd',
      };
      return Object.hasOwn(construction, key) ? character(construction[key]) : null;
    }
  }
  if (mode === 'overmap') return overmapKey(key, snapshot, event);
  if (mode === 'community' && snapshot.trade && !snapshot.editing) {
    if (event.repeat && ['e', '=', ';', 'Enter', '.', 'Tab'].includes(key)) return local('noop');
    if (snapshot.trade.info) {
      if (key === 'PageUp' || key === '<') return local('text_up');
      if (key === 'PageDown' || key === '>') return local('text_down');
      if (!['Escape', 'Enter', '.', 'e', 'j', 'k', 'ArrowUp', 'ArrowDown'].includes(key)) return null;
    } else if (key === 'Tab') {
      return character(event.shiftKey ? '[' : ']');
    }
    if (['e', '=', ';'].includes(key) && !snapshot.trade.info) {
      const item = snapshot.actions?.find(row => row.key === key);
      return item?.pick ? command(item.pick) : null;
    }
  }
  // Only the new trade browser offers a filter in the community menu.
  // BN's NPC_TRADE assigns keypad 6 to Page Up, not to selecting all.
  if (mode === 'community' && snapshot.navigation?.some(row => row.key === '/')) {
    if (key === 'r' || key === 'R') return character('!');
    if (key === '!' || key === '*' || key === '-') return null;
    if (event.code === 'Numpad6' || key === '<') return press('page_up');
    if (key === '>') return press('page_down');
    if (event.repeat && (key === 'Enter' || key === '.')) return null;
  }
  // LOOK and TARGET register zoom independently of the main gameplay keymap.
  // In particular the physical 'a' must still send the aimed-shot command.
  if (mode === 'aim' || (map && mode === 'panel' && snapshot.list?.id === 'look')) {
    if (key === 'z') return local('zoom_in');
    if (key === 'Z') return local('zoom_out');
  }
  if (mode === 'aim') return targetKey(key, event, snapshot, projection, shiftAimView);
  if (mode === 'open' || mode === 'close') {
    // Incomplete or stale prompt rows must not turn into directions.
    if (map === false) return null;
    if (key === '.' || key === '5') return event.repeat ? null : character('.');
  }
  if (mode === 'open' || mode === 'close' || mode === 'reach') return directionKey(key, projection);
  if (mode === 'panel' && map) {
    // BN's free LOOK discards the returned position. Confirm closes the
    // cursor, including when it belongs to a peek or the nearby list.
    if (key === 'Enter' && snapshot.list?.id === 'look') return event.repeat ? local('noop') : press('esc');
    if (key === 'Enter' || key === '5' || key === '.') return character('.');
    if (snapshot.list?.id === 'look') {
      if (event.repeat && ['e', 'f', 'V', 'T', 'N'].includes(key)) return local('noop');
      if (key === 'V') return character('v');
      if (key === 'N') return local('toggle_minimap');
      if (snapshot.scene?.window) {
        if (key === '<' || key === 'PageUp') return character('<');
        if (key === '>' || key === 'PageDown') return character('>');
        if (key === 'T' && snapshot.scene.window.look_dz) return local('noop');
      }
      if (key === '0' || key === 'f' || key === 'T' || key === 'e') return character(key);
    }
    if (key === 't' && snapshot.list?.id === 'vehicle-turrets') return event.repeat ? local('noop') : character('t');
    return directionKey(key, projection);
  }

  if (mode === 'panel' && snapshot.list?.id === 'look' && snapshot.list.rows?.some(row => row.shortcut === 't')) {
    if (key === 'Enter') return press('esc');
    return snapshot.list.rows.some(row => row.shortcut === key) ? character(key) : null;
  }
  if (mode === 'panel' && snapshot.list?.id === 'scoreboard') {
    if (key === 'Enter') return press('esc');
    if (key === 'h' || key === '4') key = 'ArrowLeft';
    if (key === 'l' || key === '6') key = 'ArrowRight';
    if (key === '8' || key === '2') return press(LIST_DIRECTIONS.get(key));
  }
  if (mode === 'panel' && snapshot.list?.id === 'listitems') return nearbyKey(key, event, snapshot.list);
  if (mode === 'panel' && ['factions', 'perks', 'scoreboard', 'options'].includes(snapshot.list?.id)) {
    const keys = snapshot.list?.actions?.map(a => a.key);
    // In the options of BN the arrows belong to the value of a row.
    const arrows = snapshot.list.id === 'options' ? [] : ['ArrowLeft', 'ArrowRight'];
    if (['Tab', '[', ']', ...arrows].includes(key)) {
      const previous = key === '[' || key === 'ArrowLeft' || (key === 'Tab' && event.shiftKey);
      const tab = previous ? 'b' : 't';
      if (!keys || keys.includes(tab)) return character(tab);
    }
    if (key === 's' && snapshot.list.id === 'factions' && keys?.includes('o')) return character('o');
  }
  // BN's popup of an empty list closes on any key.
  if (noItemsToShow(snapshot)) return event.repeat ? local('noop') : press('esc');
  if (mode === 'carried' && snapshot.item_action) {
    const detail = snapshot.item_action === 'inventory_item';
    // Only a BN inventory with server-issued actions may claim these keys.
    // A missing choice must not turn w into a scroll or * into a drop count.
    if (snapshot.item_action === 'inventory' && Array.isArray(snapshot.inventory?.shortcuts) &&
        ['w', 'W', '*'].includes(key)) {
      const item = snapshot.inventory.shortcuts.find(entry => entry.key === key);
      return event.repeat || !item?.pick ? local('noop') : command(item.pick);
    }
    // INVENTORY has two navigation modes. Forward and reverse both toggle
    // them, without invoking the map's autoattack or manual combat bindings.
    if (!detail && key === 'Tab') return event.repeat ? local('noop') : character('\t');
    // b, : and . are internal replay codes for Read, Reload and Confirm.
    // Only the actual INVENTORY_ITEM bindings may request these actions.
    if (detail && ['b', ':', '.'].includes(key)) return null;
    if (detail && (key === 'r' || key === 'R')) return event.repeat ? null : character(key);
    // In BN the key that opened this list takes the wielded item.
    if (key === 'r' && snapshot.item_action === 'reload_item') return event.repeat ? local('noop') : character(key);
    if (key === 'ArrowRight' && snapshot.item_action === 'inventory') return press('enter');
    if (key === 'ArrowLeft' && detail) return press('esc');
    // `examine_item_menu::run`: the page keys move the information, and Right
    // confirms. A held key must not run what the last one selected.
    if (detail) {
      if (key === 'PageUp' || key === 'PageDown') return local(key === 'PageUp' ? 'info_up' : 'info_down');
      if (event.repeat && !['ArrowUp', 'ArrowDown', 'j', 'k'].includes(key)) return local('noop');
      if (key === 'ArrowRight') return press('enter');
      if (key === '+' || key === '-') return character(key);
    }
    // BN moves both windows by one line, with the page keys too.
    if (snapshot.inventory?.compared) {
      if (['ArrowUp', 'k', 'PageUp'].includes(key)) return local('compared_up');
      if (['ArrowDown', 'j', 'PageDown'].includes(key)) return local('compared_down');
      return key === 'Escape' && !event.repeat ? press('esc') : local('noop');
    }
    // A held key must not turn a mark on and off, or drop what it just marked.
    if (event.repeat && snapshot.inventory?.chosen &&
        !['ArrowUp', 'ArrowDown', 'j', 'k', 'PageUp', 'PageDown', 'Backspace'].includes(key)) return local('noop');
  }
  if (key === 'Tab') {
    if (snapshot.list?.tabs && ruleManagerKeys(snapshot.list)) {
      const tab = tabChoice(snapshot.list, event.shiftKey);
      return !event.repeat && tab ? command(tab) : local('noop');
    }
    const page = event.shiftKey ? '[' : ']';
    if (snapshot.navigation?.some(item => item.key === page) || snapshot.list?.passage) {
      return character(page);
    }
    return local('noop');
  }
  if (event.code?.startsWith('Numpad') && LIST_DIRECTIONS.has(key) && snapshot.scrollable) {
    return press(LIST_DIRECTIONS.get(key));
  }
  if (mode === 'character') {
    if (key === 'ArrowLeft' || key === 'h') return character('[');
    if (key === 'ArrowRight' || key === 'l') return character(']');
    if (key === '@') return press('esc');
  }
  if (mode === 'rest') {
    if (key === 'w') return character('9');
    if (key === 'W') return character('#');
  }
  if (mode === 'panel') {
    const id = snapshot.list?.id;
    if (id === 'item-actions') {
      if (event.repeat && (key === 'Enter' || key === '.')) return null;
      // The ITEM_ACTIONS bindings override CRT's w/s navigation. Match by
      // the physical row in this frame, including a disabled bound action.
      if (['s', 'w', 'f', 'h'].includes(key)) {
        const row = snapshot.list.rows?.find(entry => entry.shortcut === key);
        if (!row || event.repeat) return null;
        return command({ cmd: 'choose', panel: id, row: row.id, action: row.enabled ? '.' : ' ' });
      }
    }
    if (id === 'examine') {
      // UILIST confirms with Enter. A literal period must never send the
      // server's internal confirm action for the currently selected row.
      if (key === '.' || (key === 'Enter' && event.repeat)) return null;
      const rows = snapshot.list.rows;
      if ((key === 'Y' || key === 'N') && rows?.length === 2 &&
          rows.every(row => ['y', 'n'].includes(row.shortcut))) {
        key = key.toLowerCase();
      }
      // Only a visible, enabled shortcut can run a whole-menu action. A
      // stale t or an unbound T must never tear down a curtain.
      const row = rows?.find(entry => entry.shortcut === key);
      if (row && !row.enabled) return null;
      const shortcut = /^[a-z0-9]$/i.test(key);
      if (!rows || !shortcut || row?.enabled) {
        const pick = snapshot.list.actions?.find(action => action.key === key)?.pick;
        if (pick?.cmd === 'choose' && pick.panel === id && pick.action === key) {
          return event.repeat ? null : command(pick);
        }
      }
      if (row) return event.repeat ? null : command({ cmd: 'choose', panel: id, row: row.id, action: '.' });
      // Unbound letters must not become CRT list navigation. On a closed
      // curtain even one step from Peek selects Tear down.
      if (shortcut) return null;
    }
    if (id === 'help' && /^[a-z0-9]$/i.test(key)) return null;
    if (id === 'auto_notes') {
      // Only S and Enter may issue the server's 't' and '.' commands.
      if (key === 't' || key === '.') return null;
      if (key === 'Enter' || /^[eds]$/i.test(key)) {
        const action = key === 'Enter' ? '.' : key.toLowerCase() === 's' ? 't' : key.toLowerCase();
        const pick = autoNoteChoice(snapshot.list, action);
        return pick && !event.repeat ? command(pick) : null;
      }
    }
    if (id === 'zones') {
      const actions = snapshot.list.actions ?? [];
      const manager = actions.some(item => item.key === 'a');
      if (manager) {
        const action = actions.find(item => ZONE_KEYS[item.key] === key.toUpperCase());
        if (action) return character(action.key);
        // A missing action must not invoke its transport key by accident.
        if (/^[a-z+-]$/i.test(key) && key !== 'j' && key !== 'k') return null;
      } else if (/^[1-5]$/.test(key)) {
        const row = snapshot.list.rows?.find(entry => entry.id === Number(key) && entry.cells?.[0] === key);
        if (row) return command({ cmd: 'choose', panel: id, row: row.id, action: row.enabled ? '.' : ' ' });
      }
    }
    const retry = id === 'sleep-question';
    if (id === 'movement-mode' || id === 'zone-activities' || id === 'wait' || id === 'sleep' || retry) {
      // Match case-sensitive BN menu accelerators against the actual rows.
      // Dispatch by id, bypassing CRT's save keys and ignoring disabled jobs.
      // BN prints Y, S and N in the sleep question. A plain y is as clear.
      const row = snapshot.list.rows?.find(entry => entry.cells?.[0] === key) ??
        (id === 'sleep' ? snapshot.list.rows?.find(entry => entry.cells?.[0] === key.toUpperCase()) : undefined);
      if (id === 'wait' || id === 'sleep' || retry) {
        if (event.repeat && (row || key === 'Enter' || key === '.')) return null;
        // A filtered retry answer cannot fall through to navigation. Keep
        // lowercase s for scrolling and a for the original confirm key.
        if (retry) {
          if (!row && ['S', 'c', 'C'].includes(key)) return null;
        } else if (!row && /^[0-9a-z]$/i.test(key) && key !== 'j') return null;
      }
      if (row && Number.isSafeInteger(row.id)) {
        // Select an unavailable job without running it to show why it is disabled.
        if (!row.enabled && id !== 'zone-activities') return null;
        return command({ cmd: 'choose', panel: id, row: row.id, action: row.enabled ? '.' : ' ' });
      }
    }
    const ruleKeys = ruleManagerKeys(snapshot.list);
    if (ruleKeys) {
      const column = { ArrowLeft: 'left', ArrowRight: 'right', Enter: 'edit' }[key];
      if (column) return local(event.repeat && column === 'edit' ? 'noop' : 'rules_' + column);
      const action = snapshot.list.actions.find(item => ruleKeys[item.key] === key.toLowerCase());
      if (action) {
        if (event.repeat) return local('noop');
        const pick = action.pick;
        return pick?.cmd === 'choose' && pick.panel === id && pick.action === action.key
          ? command(pick) : character(action.key);
      }
      // Do not let a hidden action (or its transport key) move or delete a rule.
      if (/^[a-z0-9+~-]$/i.test(key) && key !== 'j' && key !== 'k') return null;
    } else if (id === 'safe_mode' || id === 'pickup-rules') {
      const offered = action => !snapshot.list.actions && id === 'safe_mode' || snapshot.list.actions?.some(item => item.key === action);
      if (key === 's' || key === 'S') return offered('t') ? character('t') : null;
      if (key === 'r' || key === 'R') return offered('x') ? character('x') : null;
    }
  }
  if (snapshot.hud?.finished && snapshot.list?.id === 'victory' && (key === 'r' || key === 'R')) {
    return command({ cmd: 'restart' });
  }
  if (['p', 'P', 'r', 'R'].includes(key)) return null;
  return pressDomKey(key);
}

/**
 * Maps a DOM KeyboardEvent-like object to a game Command or local UI action.
 *
 * Defaults `opts.keymap` to `'crt'` when omitted so existing callers keep
 * legacy behavior; `app.js` passes `{ keymap: prefs.keymap }` (default `'bn'`).
 *
 * Per outputs/crt-port/client-boundary.md:
 * - While `snapshot.question` is set, repeats of a held key MUST be ignored
 *   and send nothing.
 * - Bare modifier presses are ignored so Shift+Y can be pressed cleanly.
 * - Modified keys (Ctrl/Alt/Meta) cancel an open question and do not fire
 *   in-game letter shortcuts.
 *
 * @param {{
 *   key: string,
 *   code?: string,
 *   location?: number,
 *   ctrlKey?: boolean,
 *   altKey?: boolean,
 *   metaKey?: boolean,
 *   shiftKey?: boolean,
 *   repeat?: boolean,
 *   isComposing?: boolean,
 * }} event
 * @param {{ question?: any, map?: boolean, mode?: string, editing?: boolean, list?: any, hud?: any, status?: any, overmap_mini?: { kind?: string } | null } | null} snapshot
 * @param {{ keymap?: 'bn' | 'crt', projection?: 'square' | 'isometric', shiftAimView?: boolean, onStairsDown?: boolean, onStairsUp?: boolean, bindings?: Record<string, string> }} [opts={}]
 * @returns {{ kind: 'command', command: Record<string, any> } | { kind: 'local', action: string } | null}
 */
export function translateDomKey(event, snapshot, opts = {}) {
  if (!event || typeof event.key !== 'string') {
    return null;
  }
  const keymap = normalizeKeymapMode(opts?.keymap ?? 'crt');
  const hasModifier = Boolean(event.ctrlKey || event.altKey || event.metaKey);

  const scenario = keymap === 'bn' && snapshot?.overmap_mini?.kind === 'scenario';
  const importedWorld = keymap === 'bn' && snapshot?.overmap_mini?.kind === 'bn';
  const isNumpad = Object.hasOwn(CODE_TO_NUMPAD, event.code ?? '') || event.location === 3;
  const gameKey = keymap === 'bn' && !snapshot?.editing && !snapshot?.question;
  if (!gameKey && (event.isComposing || event.key === 'Process')) return null;
  const effectiveKey = gameKey ? resolveGameplayKey(event)
    : isNumpad && Object.hasOwn(CODE_TO_NUMPAD, event.code) ? CODE_TO_NUMPAD[event.code] : event.key;
  if (effectiveKey === null) return null;

  // Top-priority confirmation modal: suppress key repeats unconditionally.
  if (snapshot?.question) {
    if (event.repeat) {
      return null;
    }
    if (BARE_MODIFIERS.has(event.key)) {
      return null;
    }
    // The server moves the choice of this question and knows what Enter means.
    if (Number.isInteger(snapshot.question.chosen) && !hasModifier) {
      if (['ArrowLeft', 'h', '4'].includes(effectiveKey)) return press('left');
      if (['ArrowRight', 'l', '6'].includes(effectiveKey)) return press('right');
      if (effectiveKey === 'Enter') return press('enter');
    }
    const yes = !hasModifier && (effectiveKey === 'y' || effectiveKey === 'Y');
    return { kind: 'command', command: { cmd: 'answer', yes } };
  }

  // The native travel dialog owns input until the server accepts an answer.
  if (scenario && snapshot.mode === 'overmap' && travelQuestion(snapshot.map_notes) &&
      snapshot.status?.slots?.selected == null) return null;

  // BN's two Ctrl shortcuts apply on an unobstructed play map only.
  if (scenario && event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey &&
      snapshot?.map && snapshot.mode === 'move' && !snapshot.list && !snapshot.editing &&
      !snapshot.hud?.finished && snapshot.status?.slots?.selected == null &&
      /^[pm]$/i.test(effectiveKey)) {
    return scenarioKey('Ctrl+' + effectiveKey.toUpperCase(), event, snapshot, opts);
  }

  // Client-only function shortcuts outside modal questions.
  if (!hasModifier) {
    if (effectiveKey === 'F1') {
      if (snapshot?.mode === 'tactics' && snapshot.status?.slots?.selected == null) {
        const info = snapshot.actions?.find(item => item.key === 'i')?.pick;
        if (info) return event.repeat ? null : command(info);
      }
      if (scenario && snapshot.mode === 'panel' && snapshot.list?.id === 'armor-layers' && !snapshot.editing) {
        return armorKey(effectiveKey, event, snapshot.list);
      }
      return { kind: 'local', action: 'toggle_help' };
    }
    if (effectiveKey === 'F2') {
      return { kind: 'local', action: 'toggle_language' };
    }
    if (effectiveKey === 'F3') {
      return { kind: 'local', action: 'toggle_slots' };
    }
    if (effectiveKey === 'F5') {
      return { kind: 'local', action: 'toggle_camera' };
    }
    if (effectiveKey === 'F6') {
      return { kind: 'local', action: 'cycle_tileset' };
    }
    if (scenario || (keymap === 'bn' && campaignItemWindow(snapshot))) {
      return scenarioKey(effectiveKey, event, snapshot, opts);
    }
    if (snapshot?.mode === 'overmap' && effectiveKey === 'W' && !snapshot.editing &&
        snapshot.status?.slots?.selected == null) return null;
    // Raw presses on a scenario overmap invoke the terminal's BN marks.
    // CRT has no mark controls and keeps P for saving.
    if (keymap === 'crt' && snapshot?.mode === 'overmap' && snapshot.overmap_mini?.kind === 'scenario' &&
        !snapshot.editing && snapshot.status?.slots?.selected == null && Object.hasOwn(OVERMAP_MARKS, effectiveKey)) {
      return effectiveKey === 'P' ? command({ cmd: 'save' }) : null;
    }
    if (keymap === 'bn' && snapshot?.map && !snapshot.editing && snapshot.status?.slots?.selected == null &&
        ((snapshot.mode === 'move' && !snapshot.list) || snapshot.mode === 'aim' ||
         (snapshot.mode === 'panel' && snapshot.list?.id === 'look'))) {
      if (effectiveKey === 'z') return local('zoom_in');
      if (effectiveKey === 'Z') return local('zoom_out');
    }
    if (importedWorld && snapshot.mode === 'panel' && snapshot.list?.id === (snapshot.map ? 'pickup' : 'sleep')) {
      return scenarioKey(effectiveKey, event, snapshot, opts);
    }
    if (
      effectiveKey === 'Home' &&
      !isNumpad &&
      snapshot?.map &&
      snapshot.mode !== 'panel' &&
      !snapshot.editing
    ) {
      return { kind: 'local', action: 'center_camera' };
    }
    if (effectiveKey === '}' && !snapshot?.editing) {
      return { kind: 'local', action: 'cycle_sidebar_style' };
    }
    if (keymap === 'bn' && !snapshot?.editing) {
      if (effectiveKey === '?') {
        return { kind: 'local', action: 'toggle_help' };
      }
      if (effectiveKey === 'P') {
        return { kind: 'local', action: 'toggle_log' };
      }
    }
  }

  if (BARE_MODIFIERS.has(event.key) || hasModifier) {
    return null;
  }

  // Earlier games retain their original map and command scheme.
  const onIdleMap = Boolean(
    keymap === 'bn' &&
      snapshot?.map &&
      snapshot.mode === 'move' &&
      !snapshot?.list &&
      !snapshot?.editing &&
      snapshot?.status?.slots?.selected == null,
  );
  if (onIdleMap) {
    // Imported worlds keep | for numbered waits, but $ asks about sleep first.
    if (importedWorld && effectiveKey === '$') {
      return event.repeat || snapshot.hud?.finished ? null : panel('sleep');
    }
    if (importedWorld && (effectiveKey === 'g' || effectiveKey === ',')) {
      return event.repeat || snapshot.hud?.finished ? null : command({ cmd: 'action', id: BN_KEYS.get(effectiveKey) });
    }
    if (effectiveKey === 'Tab') {
      return { kind: 'local', action: 'noop' };
    }
    if (effectiveKey === 'Enter') {
      return { kind: 'local', action: 'toggle_action_menu' };
    }
    if (effectiveKey === 'Escape') {
      return { kind: 'local', action: 'open_menu' };
    }
    if (effectiveKey === 'S') {
      return { kind: 'local', action: 'toggle_slots' };
    }
    if (effectiveKey === '.' || effectiveKey === '5') {
      return { kind: 'command', command: { cmd: 'press', key: { char: '.' } } };
    }
    if (effectiveKey === ' ' && snapshot?.hud?.pace?.by === 'driving') {
      return character('5');
    }
    if (effectiveKey === '>') return character(opts.onStairsDown ? '[' : '>');
    if (effectiveKey === '<') return character(opts.onStairsUp ? ']' : '<');
    if (effectiveKey === 'x' || effectiveKey === ';' || effectiveKey === 'e') {
      return { kind: 'command', command: { cmd: 'panel', id: 'look' } };
    }
    // The generic carried list confirms a drop. Open the matching selector
    // for both kinds of import without changing the other campaign keys.
    if (campaignMap(snapshot) && (effectiveKey === 'E' || effectiveKey === 'a')) {
      if (event.repeat || snapshot.hud?.finished) return null;
      return command({ cmd: 'action', id: BN_KEYS.get(effectiveKey) });
    }
    if (Object.hasOwn(BN_IDLE_KEY_MAP, effectiveKey)) return character(BN_IDLE_KEY_MAP[effectiveKey]);
  }

  if (
    keymap === 'bn' &&
    opts?.projection === 'isometric' &&
    Object.hasOwn(MAP_DIGITS, effectiveKey) &&
    rotatesLocalDirection(snapshot)
  ) {
    return character(worldDigit(effectiveKey, opts.projection));
  }

  const input = domKeyToInput({ key: effectiveKey, code: event.code });
  if (input === null) {
    return null;
  }
  return { kind: 'command', command: { cmd: 'press', key: input } };
}

const BN_IDLE_KEY_MAP = Object.freeze(
  Object.assign(Object.create(null), {
    i: ';',
    g: ',',
    '@': '%',
    '&': '+',
    '*': '|',
    s: '|',
    f: '*',
    t: '*',
    B: '@',
    '|': '~',
    $: '~',
    '^': '$',
    '"': '!',
    a: ';',
    E: ';',
    w: ';',
    W: ';',
    T: ';',
    d: ';',
    r: ';',
  }),
);

/**
 * Deduplicates sound cues by monotonically increasing `heard.action`.
 * Matches crates/crt/src/client/sounds.rs SoundCursor:
 * - Never plays anything on the very first snapshot.
 * - Never replays an equal or older action number (e.g. language switch,
 *   save, paging, or loading an older save).
 */
export class SoundCursor {
  constructor() {
    /** @type {number | null} */
    this.seen = null;
  }

  /**
   * @param {{ action: number, sounds?: Array<{ id: string, variant: string, volume: number }> } | null | undefined} heard
   * @returns {Array<{ id: string, variant: string, volume: number }>}
   */
  take(heard) {
    if (!heard || typeof heard.action !== 'number') {
      return [];
    }
    if (this.seen === null) {
      this.seen = heard.action;
      return [];
    }
    if (heard.action > this.seen) {
      this.seen = heard.action;
      return Array.isArray(heard.sounds) ? heard.sounds : [];
    }
    return [];
  }

  reset() {
    this.seen = null;
  }
}

/**
 * @typedef {{
 *   tileset: string,
 *   zoom: number,
 *   zoom_steps: number,
 *   edge_scroll: number,
 *   auto_select_target: boolean,
 *   fixed_camera: boolean,
 *   language: string | null,
 *   volume: number,
 *   sidebar_style: 'labels' | 'compact' | 'classic' | 'narrow',
 *   hidden_panels?: Record<string, string[]>,
 *   keymap: 'bn' | 'crt',
 *   show_utility_bar: boolean,
 *   bindings?: Record<string, string>,
 * }} ClientPrefs
 */

/**
 * Returns default client preferences. `language` stays null until the user
 * explicitly picks one so the client respects the server's CLI --lang flag.
 * @returns {ClientPrefs}
 */
export function defaultPreferences() {
  return {
    tileset: DEFAULT_TILESET,
    zoom: DEFAULT_ZOOM_INDEX,
    zoom_steps: 1,
    edge_scroll: DEFAULT_EDGE_SCROLL,
    auto_select_target: true,
    fixed_camera: false,
    language: null,
    volume: 50,
    sidebar_style: DEFAULT_SIDEBAR_STYLE,
    keymap: DEFAULT_KEYMAP_MODE,
    show_utility_bar: false,
  };
}

/**
 * Resolves the active display language from explicit user preference or server
 * welcome snapshot language.
 * @param {ClientPrefs} prefs
 * @param {string | null | undefined} serverLang
 * @returns {string}
 */
export function resolveInitialLanguage(prefs, serverLang) {
  const prefLang = normalizeLocale(prefs?.language);
  if (prefLang) {
    return prefLang;
  }
  const srvLang = normalizeLocale(serverLang);
  if (srvLang) {
    return srvLang;
  }
  return 'ko';
}

/** Panels that the player turned off, separately for each sidebar layout. */
function cleanHiddenPanels(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const entries = SIDEBAR_STYLES.flatMap(style => {
    const ids = Array.isArray(raw[style]) ? raw[style].filter(id => typeof id === 'string' && /^[a-z]{1,16}$/.test(id)) : [];
    return ids.length ? [[style, [...new Set(ids)].slice(0, 32)]] : [];
  });
  return entries.length ? Object.fromEntries(entries) : null;
}

/** `bionic_chars` and `mutation_chars`. */
export const POWER_CHARS = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"#&()*+./:;@[\\]^_{|}';

/** The letters that the player gave to bionics and traits, by their id. */
function cleanPowerLetters(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const entries = Object.entries(raw).filter(([id, letter]) => /^\w[\w.:-]{0,79}$/.test(id) &&
    typeof letter === 'string' && letter.length === 1 && (letter === ' ' || POWER_CHARS.includes(letter)));
  return entries.length ? Object.fromEntries(entries.slice(-512)) : null;
}

/** Turns one panel of the current layout on or off. */
export function toggleSidebarPanel(prefs, id) {
  const hidden = { ...prefs.hidden_panels };
  const ids = hidden[prefs.sidebar_style] ?? [];
  hidden[prefs.sidebar_style] = ids.includes(id) ? ids.filter(other => other !== id) : [...ids, id];
  return cleanHiddenPanels(hidden) ?? undefined;
}

/**
 * Sanitizes untrusted preference values loaded from localStorage.
 * @param {any} raw
 * @returns {ClientPrefs}
 */
export function sanitizePreferences(raw) {
  const base = defaultPreferences();
  if (!raw || typeof raw !== 'object') {
    return base;
  }
  const tileset =
    typeof raw.tileset === 'string' && TILESETS.includes(raw.tileset) ? raw.tileset : base.tileset;
  const zoom_steps = zoomSteps(raw.zoom_steps);
  const zoom = Number.isInteger(raw.zoom) && raw.zoom >= 0 && raw.zoom <= 4 * zoom_steps
    ? raw.zoom : DEFAULT_ZOOM_INDEX * zoom_steps;
  const edge_scroll = EDGE_SCROLL_RATES.includes(raw.edge_scroll) ? raw.edge_scroll : DEFAULT_EDGE_SCROLL;
  const auto_select_target = raw.auto_select_target !== false;
  const fixed_camera = typeof raw.fixed_camera === 'boolean' ? raw.fixed_camera : base.fixed_camera;
  const language = normalizeLocale(raw.language);
  const volume =
    typeof raw.volume === 'number' && Number.isFinite(raw.volume)
      ? Math.max(0, Math.min(100, Math.round(raw.volume)))
      : base.volume;
  const sidebar_style = normalizeSidebarStyle(raw.sidebar_style);
  const keymap = normalizeKeymapMode(raw.keymap);
  const show_utility_bar =
    typeof raw.show_utility_bar === 'boolean' ? raw.show_utility_bar : base.show_utility_bar;
  const prefs = { tileset, zoom, zoom_steps, edge_scroll, auto_select_target, fixed_camera, language, volume, sidebar_style, keymap, show_utility_bar };
  const bindings = cleanBindings(raw.bindings);
  if (Object.keys(bindings).length) prefs.bindings = bindings;
  const hidden = cleanHiddenPanels(raw.hidden_panels);
  if (hidden) prefs.hidden_panels = hidden;
  const letters = cleanPowerLetters(raw.power_letters);
  if (letters) prefs.power_letters = letters;
  if (['p', 'n', 'i', 'o'].includes(raw.bionic_sort)) prefs.bionic_sort = raw.bionic_sort;
  const colors = cleanColors(raw.colors);
  if (colors) prefs.colors = colors;
  if (raw.mobile_controls === 'on' || raw.mobile_controls === 'off') {
    prefs.mobile_controls = raw.mobile_controls;
  }
  if (raw.mobile_dock === 'left') {
    prefs.mobile_dock = 'left';
  }
  if (raw.mobile_minimized === true) {
    prefs.mobile_minimized = true;
  }
  return prefs;
}

// The old client stored an index into a fixed pixel list regardless of
// tileset. Use the bundled tile widths at migration, including pixelscale.
function migrateZoom(tileset, index) {
  const pixels = [20, 24, 32, 40, 48, 56, 64][index];
  if (!pixels || pixels === 48) return DEFAULT_ZOOM_INDEX; // Implicit default.
  const normal = tileset === 'ASCIITileset' ? 10
    : ['HoderTileset', 'ChestHole16Tileset'].includes(tileset) ? 16
    : ['RetroDaysTileset', 'RetroDays+Tileset', 'BrownLikeBears'].includes(tileset) ? 20 : 32;
  let nearest = DEFAULT_ZOOM_INDEX;
  const distance = i => Math.abs(pixels - normal * zoomScale(i));
  for (let i = 0; i <= 4; i++) {
    if (distance(i) < distance(nearest)) nearest = i;
  }
  return nearest;
}

/**
 * @param {{ getItem: (k: string) => string | null } | null | undefined} storage
 * @param {'player' | 'watch'} role
 * @returns {ClientPrefs}
 */
export function loadPreferences(storage, role = 'player') {
  try {
    const raw = storage?.getItem(canSendCommand(role) ? PREFS_STORAGE_KEY : WATCH_PREFS_STORAGE_KEY);
    if (!raw) {
      return defaultPreferences();
    }
    const saved = JSON.parse(raw);
    if (saved && !Object.hasOwn(saved, 'zoom_steps') && Number.isInteger(saved.zoom)) {
      saved.zoom = migrateZoom(saved.tileset, saved.zoom);
    }
    return sanitizePreferences(saved);
  } catch {
    return defaultPreferences();
  }
}

/**
 * @param {{ setItem: (k: string, v: string) => void } | null | undefined} storage
 * @param {ClientPrefs} prefs
 * @param {'player' | 'watch'} role
 */
export function savePreferences(storage, prefs, role = 'player') {
  try {
    const key = canSendCommand(role) ? PREFS_STORAGE_KEY : WATCH_PREFS_STORAGE_KEY;
    storage?.setItem(key, JSON.stringify(sanitizePreferences(prefs)));
  } catch {
    // Ignore quota/privacy storage errors.
  }
}

const ANSI_16 = Object.freeze([
  BN_COLORS.BLACK,
  BN_COLORS.RED,
  BN_COLORS.GREEN,
  BN_COLORS.BROWN,
  BN_COLORS.BLUE,
  BN_COLORS.MAGENTA,
  BN_COLORS.CYAN,
  BN_COLORS.GRAY,
  BN_COLORS.DGRAY,
  BN_COLORS.LRED,
  BN_COLORS.LGREEN,
  BN_COLORS.YELLOW,
  BN_COLORS.LBLUE,
  BN_COLORS.LMAGENTA,
  BN_COLORS.LCYAN,
  BN_COLORS.WHITE,
]);

const CUBE_LEVELS = Object.freeze([0, 95, 135, 175, 215, 255]);

/**
 * Converts an xterm-256 palette index to a CSS #rrggbb color string.
 * @param {number | null | undefined} index
 * @returns {string | null}
 */
export function xtermColor(index) {
  if (typeof index !== 'number' || !Number.isInteger(index) || index < 0 || index > 255) {
    return null;
  }
  if (index < 16) {
    return shownColors[ANSI_16[index]] ?? ANSI_16[index];
  }
  if (index < 232) {
    const i = index - 16;
    const r = CUBE_LEVELS[Math.floor(i / 36)];
    const g = CUBE_LEVELS[Math.floor((i % 36) / 6)];
    const b = CUBE_LEVELS[i % 6];
    return `#${r.toString(16).padStart(2, '0')}${g.toString(16).padStart(2, '0')}${b.toString(16).padStart(2, '0')}`;
  }
  const gray = 8 + (index - 232) * 10;
  const h = gray.toString(16).padStart(2, '0');
  return `#${h}${h}${h}`;
}

/**
 * Joins a Screen Line (array of Span objects) into plain text.
 * @param {Array<{ text: string }> | null | undefined} line
 * @returns {string}
 */
export function plainLine(line) {
  if (!Array.isArray(line)) {
    return '';
  }
  return line.map((span) => (typeof span?.text === 'string' ? span.text : '')).join('');
}

/**
 * Formats an ActionItem key label cleanly. A list that gives g and G to
 * different actions keeps the case of both.
 * @param {string | null | undefined} key
 * @param {Array<{ key?: string | null }>} [actions]
 * @returns {string}
 */
export function formatShortcut(key, actions = []) {
  if (!key) {
    return '';
  }
  if (key === '\b' || key === '\u0008') {
    return '←';
  }
  if (key === '\n') {
    return '↵';
  }
  const upper = key.toUpperCase();
  const other = key === upper ? key.toLowerCase() : upper;
  return other !== key && actions.some((item) => item.key === other) ? key : upper;
}

/**
 * Localized human-readable label for a server refusal code (never raw paths).
 * @param {string} code
 * @param {string} lang
 * @returns {string}
 */
export function refusalText(code, lang) {
  const ko = isKorean(lang);
  switch (code) {
    case 'not_now':
      return ko ? '지금은 할 수 없는 행동입니다.' : 'That cannot be done right now.';
    case 'unreachable':
      return ko ? '그 칸으로 가는 알려진 경로가 없습니다.' : 'No known route to that square.';
    case 'walk_stopped':
      return ko ? '앞길이 바뀌어 이동을 멈췄습니다.' : 'Auto-walk stopped because the way ahead changed.';
    case 'slot':
      return ko ? '저장 슬롯을 읽거나 쓸 수 없습니다.' : 'Could not read or write that save slot.';
    case 'text':
      return ko ? '입력이 거부되었습니다.' : 'Input text was rejected.';
    case 'gone':
      return ko ? '대상이 이미 사라졌거나 목록이 닫혔습니다.' : 'That row or list is no longer available.';
    case 'no_vehicle_to_grab':
      return ko ? '주변에 잡을 수 있는 차량이 없습니다.' : 'No vehicle is close enough to grab.';
    case 'no_way_down':
      return ko ? '여기에는 내려갈 계단이나 사다리가 없습니다.' : 'No stairs or ladders lead down from here.';
    case 'no_way_up':
      return ko ? '여기에는 올라갈 계단이나 사다리가 없습니다.' : 'No stairs or ladders lead up from here.';
    case 'read_only':
      return ko ? '관전자 모드에서는 조작할 수 없습니다.' : 'Watch mode is read-only.';
    default:
      return ko ? `거절됨: ${code}` : `Refused: ${code}`;
  }
}

/**
 * Counts UTF-8 bytes of a string (for Step::Text byte limit indicators).
 * @param {string} text
 * @returns {number}
 */
export function utf8ByteLength(text) {
  let bytes = 0;
  for (let i = 0; i < text.length; i += 1) {
    const code = text.codePointAt(i);
    if (code <= 0x7f) {
      bytes += 1;
    } else if (code <= 0x7ff) {
      bytes += 2;
    } else if (code <= 0xffff) {
      bytes += 3;
    } else {
      bytes += 4;
      i += 1;
    }
  }
  return bytes;
}

/**
 * Detects TUI-only footer keybind legend lines (e.g. `[,] Nearby 0 [;] @ ...`
 * or `@ tactics @C corpses ...`) so they never spam the Web LOG or footer.
 * @param {string | null | undefined} text
 * @returns {boolean}
 */
export function isTuiKeybindLine(text) {
  if (typeof text !== 'string') return false;
  const s = text.trim();
  if (!s) return false;
  return (
    /^\[.\]\s/.test(s) ||
    /\[;\]\s/.test(s) ||
    /\s\[!\]\s/.test(s) ||
    /^@\s+(?:tactics\b|전술)/.test(s) ||
    /(?:^|\s)@C\s+(?:corpses\b|시체)/.test(s) ||
    /\bP\s+save\s+R\s+restart\s+Q\s+quit\b/i.test(s) ||
    /P\s+저장\s+R\s+(?:다시시작|재시작)\s+Q\s+종료/.test(s)
  );
}

/**
 * Normalizes a TUI objective header line for the Web HUD by collapsing padding
 * whitespace and stripping the redundant `[!] Run` key hint.
 * @param {string | null | undefined} text
 * @returns {string}
 */
export function cleanObjectiveLine(text) {
  if (typeof text !== 'string') return '';
  return text
    .replace(/\[!\][ \t]{0,32}(?:Run\b|Walk\b|달리기|걷기)/g, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

/**
 * Truncates a string to at most `maxBytes` UTF-8 bytes without splitting surrogate pairs.
 * @param {string} text
 * @param {number} maxBytes
 * @returns {string}
 */
export function truncateToUtf8Bytes(text, maxBytes) {
  if (typeof text !== 'string' || !Number.isFinite(maxBytes) || maxBytes <= 0) {
    return '';
  }
  let bytes = 0;
  let out = '';
  for (const ch of text) {
    const b = utf8ByteLength(ch);
    if (bytes + b > maxBytes) {
      break;
    }
    bytes += b;
    out += ch;
  }
  return out;
}

/**
 * One complete edit, including the previous value. A reconnect can restore
 * hundreds of characters. Sending one Backspace per character would overflow
 * the connection's input queue and leave a partially erased value.
 * @param {Record<string, any>} snapshot
 * @param {string} previous
 * @param {string} text
 * @returns {Record<string, any> | null}
 */
export function planEditSubmission(snapshot, previous, text) {
  if (!snapshot?.editing || typeof previous !== 'string' || typeof text !== 'string') return null;
  const field = snapshot.list?.edit ?? snapshot.trade_edit;
  const mode = snapshot.mode;
  const inventory = mode === 'carried' || mode === 'nearby';
  const editor = field?.editor ?? (inventory ? snapshot.inventory?.editor : mode);
  if (!editor || (inventory && snapshot.inventory?.filter !== previous)) return null;
  if (field ? field.text !== previous || !field.editor :
      !['carried', 'nearby', 'crafting', 'homestead'].includes(mode)) return null;
  const diary = typeof editor === 'string' && editor.startsWith('diary:');
  const maxBytes = diary ? MAX_DIARY_EDIT_BYTES : MAX_EDIT_BYTES;
  const maxChars = diary ? MAX_DIARY_EDIT_BYTES : MAX_EDIT_CHARS;
  const limit = field?.limit ?? (mode === 'homestead' ? 400 : 64);
  const chars = field?.char_limit ?? (mode === 'homestead' ? 100 : maxChars);
  if (previous.length > 2048 || text.length > maxChars * 2 ||
      !Number.isInteger(limit) || limit <= 0 || utf8ByteLength(text) > Math.min(limit, maxBytes) ||
      Array.from(text).length > chars) return null;
  return { cmd: 'submit_edit', editor, previous, text };
}

/**
 * Selects deduplicated, finite-gain playable sound cues capped per tick.
 * @param {unknown} cues
 * @param {number} volume 0..100
 * @param {number} [maxCues=MAX_SOUND_CUES_PER_TICK]
 * @returns {Array<{ id: string, gainLevel: number }>}
 */
export function selectPlayableSoundCues(cues, volume, maxCues = MAX_SOUND_CUES_PER_TICK) {
  if (!Array.isArray(cues) || !Number.isFinite(volume) || volume <= 0 || maxCues <= 0) {
    return [];
  }
  const master = Math.min(100, Math.max(0, volume)) / 100;
  const seen = new Set();
  /** @type {Array<{ id: string, gainLevel: number }>} */
  const out = [];
  for (const cue of cues) {
    if (out.length >= maxCues) {
      break;
    }
    if (!cue || typeof cue.id !== 'string' || !Number.isFinite(cue.volume)) {
      continue;
    }
    // BN keeps many unlike sounds under `misc`.
    const id = cue.id === 'misc' ? cue.variant : cue.id;
    if (seen.has(id)) {
      continue;
    }
    const gainLevel = Math.min(0.18, (Math.max(0, cue.volume) / 100) * master * 0.14);
    if (!Number.isFinite(gainLevel) || gainLevel <= 0.001) {
      continue;
    }
    seen.add(id);
    out.push({ id, gainLevel });
  }
  return out;
}

const APPROX_ELAPSED_CORE_RE =
  /(?:Elapsed|경과)[ \t]{1,32}\d+(?:(?:\.\d+[ \t]{0,8}s)|(?::\d{2}(?::\d{2})?))/gi;

/**
 * Finds elapsed timestamp intervals (including leading horizontal spaces) in O(N) time
 * without polynomial leading-\s* regex backtracking.
 * @param {string} text
 * @returns {Array<[number, number]>}
 */
function findApproxElapsedRanges(text) {
  /** @type {Array<[number, number]>} */
  const ranges = [];
  APPROX_ELAPSED_CORE_RE.lastIndex = 0;
  let match;
  while ((match = APPROX_ELAPSED_CORE_RE.exec(text)) !== null) {
    let start = match.index;
    while (start > 0 && (text[start - 1] === ' ' || text[start - 1] === '\t')) {
      start -= 1;
    }
    const stop = match.index + match[0].length;
    if (ranges.length > 0 && start <= ranges[ranges.length - 1][1]) {
      ranges[ranges.length - 1][1] = Math.max(ranges[ranges.length - 1][1], stop);
    } else {
      ranges.push([start, stop]);
    }
  }
  return ranges;
}

/**
 * Strips exact second-level elapsed timestamps when `approx_clock` is active.
 * @param {string | null | undefined} text
 * @param {boolean} approxActive
 * @returns {string}
 */
export function redactApproxClockText(text, approxActive) {
  if (!approxActive || typeof text !== 'string' || !text) return text ?? '';
  const ranges = findApproxElapsedRanges(text);
  if (ranges.length === 0) return text;
  let out = '';
  let pos = 0;
  for (const [start, stop] of ranges) {
    if (start > pos) {
      out += text.slice(pos, start);
    }
    pos = Math.max(pos, stop);
  }
  if (pos < text.length) {
    out += text.slice(pos);
  }
  let end = out.length;
  while (end > 0 && (out[end - 1] === ' ' || out[end - 1] === '\t')) {
    end -= 1;
  }
  return out.length - end >= 2 ? out.slice(0, end) : out;
}

/**
 * Redacts exact elapsed timestamps across a styled Screen Line without losing
 * xterm-256 span colors (handles timestamps split across adjacent spans) in O(N).
 * @param {Array<{ text: string, fg?: number, bg?: number }>} line
 * @param {boolean} approxActive
 * @returns {Array<{ text: string, fg?: number, bg?: number }>}
 */
export function redactApproxClockSpans(line, approxActive) {
  if (!approxActive || !Array.isArray(line) || line.length === 0) {
    return Array.isArray(line) ? line : [];
  }
  const full = plainLine(line);
  const ranges = findApproxElapsedRanges(full);
  if (ranges.length === 0) {
    return line;
  }
  const out = [];
  let cursor = 0;
  let rIdx = 0;
  for (const span of line) {
    const text = typeof span?.text === 'string' ? span.text : '';
    const end = cursor + text.length;
    while (rIdx < ranges.length && ranges[rIdx][1] <= cursor) {
      rIdx += 1;
    }
    let pos = cursor;
    let kept = '';
    let j = rIdx;
    while (j < ranges.length && ranges[j][0] < end) {
      const [start, stop] = ranges[j];
      if (start > pos) {
        kept += text.slice(pos - cursor, start - cursor);
      }
      pos = Math.max(pos, Math.min(end, stop));
      if (stop <= end) {
        j += 1;
      } else {
        break;
      }
    }
    if (pos < end) {
      kept += text.slice(pos - cursor);
    }
    if (kept.length > 0) {
      out.push({ ...span, text: kept });
    }
    cursor = end;
  }
  return out;
}

// A delayed click can arrive after a direction prompt has closed, a
// weapon has entered TARGET, or the player has crossed an area boundary.
// Include the scene the player actually clicked so the server can tell.
export function mapClickCommand(snapshot, at, event, keymap) {
  if (!snapshot?.map || snapshot.question ||
      snapshot.status?.slots?.selected != null || ![0, 2].includes(event.button)) return null;
  const button = event.button === 2 ? 'secondary' : 'primary';
  const { window, floor } = snapshot.scene ?? {};
  if (!window) return { cmd: 'click', x: at.x, y: at.y, button };
  if (!Array.isArray(window.origin) || window.origin.length !== 2 ||
      !window.origin.every(Number.isSafeInteger) || !Number.isInteger(floor) ||
      !Number.isSafeInteger(snapshot.action)) return null;
  const travel = keymap === 'bn' && event.pointerType === 'mouse' &&
    button === 'primary' && snapshot.mode === 'move';
  return {
    cmd: 'map_click', origin: [...window.origin, floor], at: [at.x, at.y],
    mode: snapshot.mode, action: snapshot.action, button, travel,
  };
}

// Only the player can move a scenario's free look cursor. Other map
// prompts and spectators keep their own pointer inspection behavior.
export function lookCursorFocus(snapshot, role, hovered = null) {
  if (!canSendCommand(role) || !snapshot?.map || snapshot.mode !== 'panel' ||
      snapshot.list?.id !== 'look' || !snapshot.scene?.window || !snapshot.scene.focus ||
      snapshot.question || snapshot.status?.slots?.selected != null) return null;
  const scene = snapshot.scene;
  return hovered && Number.isInteger(hovered.x) && Number.isInteger(hovered.y) &&
    hovered.x >= 0 && hovered.x < scene.width && hovered.y >= 0 && hovered.y < scene.height
    ? hovered : scene.focus;
}

// Pointer motion leaves the camera and the game alone. Include the selected
// tile in the next LOOK command so no click, extra turn or round trip is needed.
export function pointedLookCommand(snapshot, role, hovered, command, pending = false) {
  const at = lookCursorFocus(snapshot, role, hovered);
  if (!at || at !== hovered) return command;
  const { focus, floor, window } = snapshot.scene;
  // The server may already be moving away from the last received focus.
  // Keep the pointer's origin and floor so it cannot act on another level.
  if (!pending && at.x === focus.x && at.y === focus.y) return command;
  const directions = { up: '8', right: '6', down: '2', left: '4', enter: '.' };
  const key = command?.cmd === 'key' ? command.key :
    command?.cmd === 'press' ? command.key?.char ?? directions[command.key] : null;
  if (!REPEATABLE_MOVE_CHARS.has(key) && !['.', 'e', 'v', 'T', 'f', '<', '>', ' '].includes(key)) return command;
  if (!Array.isArray(window.origin) || window.origin.length !== 2 ||
      !window.origin.every(Number.isSafeInteger) || !Number.isInteger(floor)) return command;
  return { cmd: 'look_at', origin: [...window.origin, floor], at: [at.x, at.y], key };
}

// Use scene coordinates throughout. The server already added the window
// padding to focus, including squares across a map boundary.
export function inspectTarget(snapshot, role, hovered) {
  const scene = snapshot?.scene;
  if (!scene) return null;
  return lookCursorFocus(snapshot, role, hovered) ||
    (snapshot.map && !snapshot.question && hovered) ||
    scene.focus || scene.player?.at || null;
}

/**
 * Fixes known bilingual terrain tokens in Korean View::inspect output (e.g.
 * `낭떠러지 / open air` -> `낭떠러지 / 허공`).
 * @param {string | null | undefined} text
 * @param {string} lang
 * @returns {string}
 */
export function localizeInspectText(text, lang) {
  if (typeof text !== 'string' || !text) return '';
  if (!isKorean(lang)) return text;
  return text
    .replace(/\bopen air \(roofed outside\)\b/gi, '처마 아래 허공')
    .replace(/\bopen air \(roofed\)\b/gi, '지붕 아래 허공')
    .replace(/\bopen air\b/gi, '허공')
    .replace(/\bwalkway\b/gi, '보도');
}

/** Baseline seven-day calorie reserve matching crt-core/src/world/needs.rs CAPACITY. */
export const DEFAULT_HEALTHY_KCAL = 17500;

/**
 * Classifies Hunger / Thirst / Fatigue values using crt-core & view/needs.rs thresholds:
 * - Hunger (`needs.rs:73-76`): `stored_kcal / healthy_kcal < 0.50` Starving
 *   (`deficit * 2 > healthy_kcal`, > 8750 at 17,500), `< 0.70` Hungry
 *   (`deficit * 10 > healthy_kcal * 3`, > 5250 at 17,500).
 * - Thirst: speed penalty > 240 (`>= 241` Dehydrated, `>= 80` Thirsty).
 * - Fatigue: sleep threshold >= 192 (`>= 384` Exhausted, `>= 192` Tired).
 * @param {'hunger' | 'thirst' | 'fatigue'} kind
 * @param {number} value
 * @param {'ko' | 'en'} lang
 * @param {number | null | undefined} [healthyKcal]
 * @returns {{ label: string, text: string, status: string, level: 'ok' | 'warn' | 'danger', tooltip: string }}
 */
export function classifyNeed(kind, value, lang, healthyKcal = DEFAULT_HEALTHY_KCAL) {
  const ko = isKorean(lang);
  const n = typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : 0;
  let label = '';
  let status = ko ? '보통' : 'OK';
  /** @type {'ok' | 'warn' | 'danger'} */
  let level = 'ok';

  if (kind === 'hunger') {
    label = ko ? '허기' : 'Hunger';
    const cap =
      typeof healthyKcal === 'number' && Number.isFinite(healthyKcal) && healthyKcal > 0
        ? Math.trunc(healthyKcal)
        : DEFAULT_HEALTHY_KCAL;
    if (n * 2 > cap) {
      level = 'danger';
      status = ko ? '굶주림' : 'Starving';
    } else if (n * 10 > cap * 3) {
      level = 'warn';
      status = ko ? '배고픔' : 'Hungry';
    }
  } else if (kind === 'thirst') {
    label = ko ? '갈증' : 'Thirst';
    if (n >= 241) {
      level = 'danger';
      status = ko ? '탈수' : 'Dehydrated';
    } else if (n >= 80) {
      level = 'warn';
      status = ko ? '목마름' : 'Thirsty';
    }
  } else {
    label = ko ? '피로' : 'Fatigue';
    if (n >= 384) {
      level = 'danger';
      status = ko ? '탈진' : 'Exhausted';
    } else if (n >= 192) {
      level = 'warn';
      status = ko ? '피곤함' : 'Tired';
    }
  }

  const text = `${label} ${n}`;
  const tooltip = ko ? `${label}: ${n} (${status})` : `${label}: ${n} (${status})`;
  return { label, text, status, level, tooltip };
}

/**
 * Formats HUD need chips for players while delegating severity classification
 * directly to `classifyNeed` so threshold rules stay single-sourced.
 * - Hunger displays fullness percentage (`포만 N%` / `Full N%`).
 * - Negative thirst values display `수분 충분` / `Hydrated` rather than `-20`.
 * @param {'hunger' | 'thirst' | 'fatigue'} kind
 * @param {number} value
 * @param {string} lang
 * @param {number | null | undefined} [healthyKcal]
 * @returns {{ label: string, text: string, status: string, level: 'ok' | 'warn' | 'danger', tooltip: string }}
 */
export function formatHudNeed(kind, value, lang, healthyKcal = DEFAULT_HEALTHY_KCAL) {
  const ko = isKorean(lang);
  const info = classifyNeed(kind, value, lang, healthyKcal);
  const n = typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : 0;
  if (kind === 'hunger') {
    const cap =
      typeof healthyKcal === 'number' && Number.isFinite(healthyKcal) && healthyKcal > 0
        ? Math.trunc(healthyKcal)
        : DEFAULT_HEALTHY_KCAL;
    const pct = Math.max(0, Math.min(100, Math.round(((cap - n) / cap) * 100)));
    return {
      ...info,
      text: ko ? `포만 ${pct}%` : `Full ${pct}%`,
      tooltip: ko ? `${info.label} ${n} kcal · ${info.status} (${pct}%)` : `${info.label} ${n} kcal · ${info.status} (${pct}%)`,
    };
  }
  if (kind === 'thirst' && n <= 0) {
    return {
      ...info,
      text: ko ? '물에 불음' : 'Turgid',
      tooltip: ko ? `갈증: ${n} (물에 불음)` : `Thirst: ${n} (Turgid)`,
    };
  }
  if (kind === 'fatigue' && info.level !== 'ok') {
    return {
      ...info,
      text: `${info.label} ${info.status}`,
    };
  }
  return info;
}

/**
 * Normalizes `welcome.locales` accepting either `{ id, name, available }` objects
 * (current server wire format) or legacy string locale ids.
 * @param {unknown} raw
 * @returns {Array<{ id: string, name: string, available: boolean }>}
 */
export function normalizeServerLocales(raw) {
  const fallback = LOCALES.map((entry) => ({
    id: entry.id,
    name: entry.name,
    available: entry.id === 'en_US' || entry.id === 'ko_KR',
  }));
  if (!Array.isArray(raw) || raw.length === 0) {
    return fallback;
  }
  /** @type {Array<{ id: string, name: string, available: boolean }>} */
  const out = [];
  const seen = new Set();
  for (const item of raw) {
    let id = null;
    let name = null;
    let available = true;
    if (typeof item === 'string') {
      const known = LOCALES.find((entry) => entry.id === item);
      if (known) {
        id = known.id;
        name = known.name;
        available = known.id === 'en_US' || known.id === 'ko_KR';
      }
    } else if (item && typeof item === 'object' && typeof item.id === 'string') {
      const known = LOCALES.find((entry) => entry.id === item.id);
      if (known) {
        id = known.id;
        name = typeof item.name === 'string' && item.name.trim() ? item.name : known.name;
        available =
          typeof item.available === 'boolean'
            ? item.available
            : known.id === 'en_US' || known.id === 'ko_KR';
      }
    }
    if (id && name && !seen.has(id)) {
      seen.add(id);
      out.push({ id, name, available });
    }
  }
  return out.length > 0 ? out : fallback;
}

/**
 * Detects the redundant TUI vitals summary notice (`Vitals 100% Kills 0 ...`).
 * @param {string | null | undefined} text
 * @returns {boolean}
 */
export function isRedundantVitalsNotice(text) {
  if (typeof text !== 'string') return false;
  return /^(?:Vitals|생명력|급소)\s+\d+%\s+(?:Kills|처치)\s+\d+/i.test(text.trim());
}

/**
 * Detects trailing TUI-only save/restart/quit footer hint rows inside modals.
 * @param {string | null | undefined} text
 * @returns {boolean}
 */
export function isTuiModalFooterLine(text) {
  if (typeof text !== 'string') return false;
  const s = text.trim();
  if (!s) return false;
  return (
    /\bP\s+save\s+R\s+restart\s+Q\s+quit\b/i.test(s) ||
    /P\s+저장\s+R\s+(?:다시시작|재시작)\s+Q\s+종료/.test(s)
  );
}

const MODE_TITLES = Object.freeze(
  Object.assign(Object.create(null), {
    carried: ['소지품', 'CARRIED'],
    nearby: ['주변 물품', 'NEARBY'],
    inventory: ['소지품 요약', 'INVENTORY'],
    character: ['캐릭터', 'CHARACTER'],
    crafting: ['제작', 'CRAFTING'],
    homestead: ['거점', 'HOMESTEAD'],
    community: ['이웃', 'COMMUNITY'],
    mobility: ['이동 방식', 'MOBILITY'],
    vehicle: ['차량', 'VEHICLE'],
    powers: ['능력', 'POWERS'],
    tactics: ['전술', 'TACTICS'],
    weather: ['날씨', 'WEATHER'],
    combat: ['전투 기록', 'COMBAT LOG'],
    overmap: ['지역 지도', 'OVERMAP'],
    rest: ['휴식', 'REST'],
    treat: ['치료', 'TREAT WOUNDS'],
  }),
);

/**
 * Prepares a `!snapshot.map` xterm-256 Screen for the Web modal by replacing
 * the redundant `CATACLYSM RUSTY TWILIGHT ... Seed N` title banner and `84×24`
 * badge with the real panel heading, stripping duplicate objective/vitals/TUI
 * save-quit footer lines while preserving every clickable row and real notice.
 *
 * @param {any} snapshot
 * @param {'ko' | 'en'} lang
 * @returns {{
 *   titleSpans: Array<{ text: string, fg?: number, bg?: number }>,
 *   noticeSpans: Array<{ text: string, fg?: number, bg?: number }> | null,
 *   rows: Array<any>,
 * }}
 */
export function prepareScreenModal(snapshot, lang) {
  const screen = snapshot?.screen ?? {};
  const rawTitle = Array.isArray(screen.title) ? screen.title : [];
  const rawBody = Array.isArray(screen.body) ? screen.body : [];
  const titlePlain = plainLine(rawTitle).trim();
  const isBanner = /^CATACLYSM\b/i.test(titlePlain);

  let titleSpans = rawTitle;
  let startIdx = 0;

  if (isBanner) {
    // Promote the first non-empty, non-clickable body row (e.g. `POWERS / Mutations`)
    // into the Web modal header so the panel names itself cleanly.
    const firstIdx = rawBody.findIndex((row) => plainLine(row?.line).trim().length > 0);
    if (firstIdx >= 0 && !rawBody[firstIdx]?.pick && !rawBody[firstIdx]?.selected) {
      titleSpans = rawBody[firstIdx].line;
      startIdx = firstIdx + 1;
    } else {
      const mode = typeof snapshot?.mode === 'string' ? snapshot.mode : '';
      const pair = Object.hasOwn(MODE_TITLES, mode) ? MODE_TITLES[mode] : null;
      const fallback = pair ? (isKorean(lang) ? pair[0] : pair[1]) : titlePlain;
      titleSpans = [{ text: fallback }];
    }
  }

  let noticeSpans = null;
  if (Array.isArray(screen.notice) && screen.notice.length > 0) {
    const noticePlain = plainLine(screen.notice).trim();
    if (noticePlain && !isRedundantVitalsNotice(noticePlain) && !isTuiKeybindLine(noticePlain)) {
      noticeSpans = screen.notice;
    }
  }

  // Strip non-clickable trailing TUI save/restart/quit hint rows & trailing blanks.
  const rows = [];
  for (let i = startIdx; i < rawBody.length; i += 1) {
    const row = rawBody[i];
    if (!row) continue;
    if (!row.pick && !row.selected && isTuiModalFooterLine(plainLine(row.line))) {
      continue;
    }
    rows.push(row);
  }
  while (rows.length > 0 && !rows[rows.length - 1].pick && plainLine(rows[rows.length - 1].line).trim() === '') {
    rows.pop();
  }

  return { titleSpans, noticeSpans, rows };
}

/**
 * Reconstructs full `Scene` state from initial full snapshots and subsequent
 * per-connection incremental scene deltas (`scene.delta === true`).
 *
 * Maintains an append-only `ids` table and coordinate-keyed `cellMap` so
 * 120×120 updates touch only changed/removed cells while keeping full-scene
 * parity for MapRenderer and any consumer reading `scene.cells`.
 */
/** Snapshot fields that the server may leave out when they did not change. */
const REPEATED_FIELDS = Object.freeze(['actions', 'overmap_mini']);

/**
 * Puts back the parts that a frame names in `same` instead of repeating them.
 * @param {any} next
 * @param {any} previous
 */
export function restoreRepeats(next, previous) {
  if (!Array.isArray(next?.same)) return next;
  for (const field of REPEATED_FIELDS) {
    if (next.same.includes(field) && previous?.[field] !== undefined) next[field] = previous[field];
  }
  delete next.same;
  return next;
}

const STEPS = Object.freeze(Object.assign(Object.create(null), {
  up: [0, -1], down: [0, 1], left: [-1, 0], right: [1, 0],
  k: [0, -1], j: [0, 1], h: [-1, 0], l: [1, 0], y: [-1, -1], u: [1, -1], b: [-1, 1], n: [1, 1],
  8: [0, -1], 2: [0, 1], 4: [-1, 0], 6: [1, 0], 7: [-1, -1], 9: [1, -1], 1: [-1, 1], 3: [1, 1],
}));

/**
 * The square offset of a walking command, or null for any other command.
 * @param {any} command
 * @returns {[number, number] | null}
 */
export function commandStep(command) {
  const key = command?.cmd === 'key' ? command.key
    : command?.cmd === 'press' ? command.key?.char ?? command.key : null;
  return typeof key === 'string' && key in STEPS ? STEPS[key] : null;
}

/**
 * The step of the stride that follows `ahead` others on a started route.
 * @param {any} snapshot
 * @param {number} ahead
 * @returns {[number, number] | null}
 */
export function strideStep(snapshot, ahead) {
  const steps = snapshot?.status?.route?.steps;
  const from = ahead ? steps?.[ahead - 1] : snapshot?.scene?.player?.at;
  const to = steps?.[ahead];
  if (!from || !to) return null;
  const step = [to.x - from.x, to.y - from.y];
  return step.some(Boolean) && step.every(n => Math.abs(n) <= 1) ? step : null;
}

/** Whether a direction key is a plain step on foot in this view. */
export function walksFreely(snapshot) {
  return onFoot(snapshot) && snapshot.status?.route?.moving !== true;
}

/** Whether steps, of the keys or of a route, are plain steps in this view. */
export function onFoot(snapshot) {
  return Boolean(snapshot?.map && snapshot.mode === 'move' && !snapshot.list && !snapshot.editing &&
    !snapshot.question && !snapshot.grabbed && !snapshot.hud?.finished &&
    snapshot.status?.slots?.selected == null && !snapshot.scene?.window?.look_dz &&
    ['walking', 'running'].includes(snapshot.hud?.pace?.by));
}

/** Key repeats wait once this many commands have no reply yet. */
export const MAX_UNANSWERED_REPEATS = 10;
/** An auto-walk waits once this many of its strides have no reply yet. */
export const MAX_UNANSWERED_STRIDES = 10;
/** A reply that takes longer than this no longer moves the picture ahead. */
const REPLY_PATIENCE_MS = 5000;

/**
 * Commands on their way to the server. Every command gets one reply, in order.
 * Over a distant connection the picture takes the steps among them at once;
 * the server still decides, and each reply replaces the guess.
 */
export class Unanswered {
  constructor(now = () => performance.now()) {
    this.now = now;
    this.reset();
  }

  reset() {
    /** @type {Array<{ step: [number, number] | null, stride: boolean, at: number }>} */
    this.commands = [];
    // Set by a wrong guess, e.g. in safe mode, until a step succeeds.
    this.unsure = false;
  }

  /**
   * @param {[number, number] | null} step
   * @param {boolean} [stride] a step of a route
   */
  sent(step, stride = false) {
    this.commands.push({ step, stride, at: this.now() });
  }

  /** Strides on their way, or null if any other command is, too. */
  get strides() {
    return this.commands.every(({ stride }) => stride) ? this.commands.length : null;
  }

  /** @returns {number} */
  get count() {
    const since = this.now() - REPLY_PATIENCE_MS;
    return this.commands.reduce((n, { at }) => n + (at > since ? 1 : 0), 0);
  }

  /** Whether the survivor is still on the way to another square. */
  get walking() {
    return this.count > 0 && this.commands.some(({ step }) => step);
  }

  /** The steps that the next replies should confirm. */
  steps() {
    if (this.unsure || this.count < this.commands.length) return [];
    const end = this.commands.findIndex(({ step }) => !step);
    return this.commands.slice(0, end < 0 ? undefined : end).map(({ step }) => step);
  }

  /** The step that the next reply answers. */
  next() {
    return this.commands[0]?.step ?? null;
  }

  /**
   * @param {boolean | null} right whether the guess held; null without a guess
   */
  answered(right) {
    this.commands.shift();
    if (right !== null) this.unsure = !right;
  }
}

/** A square that keeps its name when the loaded window moves. */
export function mapSquare(scene, at = scene?.player?.at) {
  if (!at) return '';
  const origin = scene.window?.origin;
  return Array.isArray(origin) ? `${at.x + origin[0]},${at.y + origin[1]}` : `${scene.zone}:${at.x},${at.y}`;
}

/**
 * The squares that a scene entry names together, counted along the rows of
 * the map. A number from zero up goes that many squares on from the last one
 * and names the square there. A negative one names that many next to it too.
 * @param {any} squares
 * @param {number} width
 * @param {number} height
 * @returns {Array<{ x: number, y: number }>}
 */
export function alikeSquares(squares, width, height) {
  const out = [];
  if (!Array.isArray(squares) || !(width > 0)) return out;
  const end = Math.min(width * height, MAX_SCENE_CELLS);
  let index = 0;
  const name = () => out.push({ x: index % width, y: Math.floor(index / width) });
  for (const n of squares) {
    if (!Number.isInteger(n)) break;
    if (n >= 0) {
      index += n;
      if (index >= end) break;
      name();
    } else {
      for (let left = -n; left > 0 && index + 1 < end; left -= 1) {
        index += 1;
        name();
      }
    }
  }
  return out;
}

/** Every square of `cells`, one by one. */
function* eachCell(cells, width, height) {
  if (!Array.isArray(cells)) return;
  for (const cell of cells) {
    if (!Array.isArray(cell?.squares)) {
      if (cell && typeof cell === 'object' && cell.at) yield cell;
      continue;
    }
    const { squares, ...look } = cell;
    for (const at of alikeSquares(squares, width, height)) yield { seen: 'shown', at, ...look };
  }
}

/** Every square of `below`, one by one. */
function* eachLower(below, width, height) {
  if (!Array.isArray(below)) return;
  for (const square of below) {
    if (!Array.isArray(square?.squares)) {
      if (square && typeof square === 'object' && square.at) yield square;
      continue;
    }
    const { squares, ...look } = square;
    for (const at of alikeSquares(squares, width, height)) yield { at, ...look };
  }
}

/**
 * Every remembered square of `mem`, one by one: `[x, y, glyph]` or
 * `[glyph, squares]`, then the ground and the furniture where they are known.
 * A 0 in their place keeps those that `cellAt` has for the square.
 */
function* eachMemory(entries, width, height, cellAt) {
  if (!Array.isArray(entries)) return;
  for (const entry of entries) {
    if (!Array.isArray(entry)) continue;
    const alone = typeof entry[0] === 'number';
    const [glyph, terrain, furniture, vehicle] = alone ? entry.slice(2) : [entry[0], ...entry.slice(2)];
    if (typeof glyph !== 'string' || (terrain && typeof terrain.id !== 'number') || (terrain === null && !vehicle)) continue;
    const kind = (ground, object) => (ground ? { terrain: ground, ...(object ? { furniture: object } : {}) } : {});
    const car = vehicle && typeof vehicle === 'object' && typeof vehicle.part === 'number' ? { vehicle } : {};
    const squares = alone ? [{ x: entry[0], y: entry[1] }] : alikeSquares(entry[1], width, height);
    for (const { x, y } of squares) {
      const old = terrain === 0 ? cellAt(x, y) : null;
      const oldCar = old?.vehicle ? { vehicle: old.vehicle } : {};
      yield { seen: 'memory', at: { x, y }, glyph, ...(old ? { ...kind(old.terrain, old.furniture), ...oldCar } : { ...kind(terrain, furniture), ...car }) };
    }
  }
}

export class SceneReconstructor {
  constructor() {
    this.zone = '';
    this.floor = 0;
    this.width = 0;
    this.height = 0;
    /** @type {string[]} */
    this.ids = [];
    /** @type {Map<number, any>} */
    this.cellMap = new Map();
    /** Lower floors in sight. @type {Map<number, any>} */
    this.belowMap = new Map();
    /** The same squares, a new list only when one changes. @type {any[]} */
    this.below = [];
    this.initialized = false;
  }

  reset() {
    this.zone = '';
    this.floor = 0;
    this.width = 0;
    this.height = 0;
    this.ids = [];
    this.cellMap = new Map();
    this.belowMap = new Map();
    this.below = [];
    this.initialized = false;
  }

  // Both deltas and full, extensively explored windows can carry compact
  // memories. A conflicting memory must never erase a visible full cell.
  readMemory(entries, width, height, cells, isFull) {
    const cellAt = (x, y) => this.cellMap.get(packTileKey(x, y, width, height));
    for (const memory of eachMemory(entries, width, height, cellAt)) {
      const key = packTileKey(memory.at.x, memory.at.y, width, height);
      if (key === null || (isFull && this.cellMap.has(key))) continue;
      if (!this.cellMap.has(key) && this.cellMap.size >= MAX_SCENE_CELLS) continue;
      this.cellMap.set(key, memory);
      cells.push(memory);
    }
  }

  // From the air the ground is most of the frame, and a move changes little.
  readBelow(entries, removed, width, height) {
    let changed = false;
    for (const { x, y } of alikeSquares(removed, this.width, this.height)) {
      const key = packTileKey(x, y, width, height);
      if (key !== null && this.belowMap.delete(key)) changed = true;
    }
    for (const square of eachLower(entries, this.width, this.height)) {
      const key = packTileKey(square.at.x, square.at.y, width, height);
      if (key === null) continue;
      if (!this.belowMap.has(key) && this.belowMap.size >= MAX_SCENE_CELLS) continue;
      this.belowMap.set(key, square);
      changed = true;
    }
    if (changed) this.below = Array.from(this.belowMap.values());
  }

  /**
   * Applies an incoming wire scene (full or delta) and returns a normalized
   * scene object with `ids`, `cellMap`, `changedCells`, `removedKeys`, and
   * `cells` (materialized lazily for deltas so normal turns stay O(delta)).
   * @param {any} incoming
   * @returns {any}
   */
  apply(incoming) {
    if (!incoming || typeof incoming !== 'object') {
      return incoming;
    }

    const nextZone = typeof incoming.zone === 'string' ? incoming.zone : '';
    const nextFloor = Number.isInteger(incoming.floor) ? incoming.floor : 0;
    const nextWidth =
      typeof incoming.width === 'number' && Number.isInteger(incoming.width) && incoming.width >= 0
        ? Math.min(65536, incoming.width)
        : 0;
    const nextHeight =
      typeof incoming.height === 'number' && Number.isInteger(incoming.height) && incoming.height >= 0
        ? Math.min(65536, incoming.height)
        : 0;

    if (!incoming.delta) {
      this.zone = nextZone;
      this.floor = nextFloor;
      this.width = nextWidth;
      this.height = nextHeight;
      this.ids = [];
      if (Array.isArray(incoming.ids)) {
        for (const name of incoming.ids) {
          if (this.ids.length >= MAX_SCENE_IDS) break;
          this.ids.push(typeof name === 'string' ? name : '');
        }
      }
      this.cellMap = new Map();
      const limitW = this.width > 0 ? this.width : 65536;
      const limitH = this.height > 0 ? this.height : 65536;
      const cells = [];
      for (const cell of eachCell(incoming.cells, this.width, this.height)) {
        const key = packTileKey(cell.at.x, cell.at.y, limitW, limitH);
        if (key === null) continue;
        if (!this.cellMap.has(key) && this.cellMap.size >= MAX_SCENE_CELLS) continue;
        this.cellMap.set(key, cell);
        cells.push(cell);
      }
      this.readMemory(incoming.mem, limitW, limitH, cells, true);
      this.belowMap = new Map();
      this.below = [];
      this.readBelow(incoming.below, null, limitW, limitH);
      this.initialized = true;
      const result = {
        ...incoming,
        zone: this.zone,
        floor: this.floor,
        width: this.width,
        height: this.height,
        ids: this.ids,
        below: this.below,
        cells,
        cellMap: this.cellMap,
        changedCells: cells,
        removedKeys: null,
        isFull: true,
      };
      delete result.mem;
      return result;
    }

    if (
      !this.initialized ||
      this.zone !== nextZone ||
      this.floor !== nextFloor ||
      this.width !== nextWidth ||
      this.height !== nextHeight
    ) {
      this.zone = nextZone;
      this.floor = nextFloor;
      this.width = nextWidth;
      this.height = nextHeight;
      this.ids = [];
      this.cellMap = new Map();
      this.belowMap = new Map();
      this.below = [];
      this.initialized = true;
    }

    const limitW = this.width > 0 ? this.width : 65536;
    const limitH = this.height > 0 ? this.height : 65536;

    if (Array.isArray(incoming.ids_append) && incoming.ids_append.length > 0) {
      for (const name of incoming.ids_append) {
        if (this.ids.length >= MAX_SCENE_IDS) break;
        this.ids.push(typeof name === 'string' ? name : '');
      }
    }

    /** @type {number[] | null} */
    let removedKeys = null;
    if (Array.isArray(incoming.removed) && incoming.removed.length > 0) {
      removedKeys = [];
      for (const pt of incoming.removed) {
        let x;
        let y;
        if (Array.isArray(pt) && pt.length === 2) {
          [x, y] = pt;
        } else if (pt && typeof pt === 'object' && !Array.isArray(pt)) {
          ({ x, y } = pt);
        } else {
          continue;
        }
        const key = packTileKey(x, y, limitW, limitH);
        if (key === null) continue;
        this.cellMap.delete(key);
        removedKeys.push(key);
      }
    }

    this.readBelow(incoming.below, incoming.below_removed, limitW, limitH);
    const changedCells = [];
    this.readMemory(incoming.mem, limitW, limitH, changedCells, false);
    for (const cell of eachCell(incoming.cells, this.width, this.height)) {
      const key = packTileKey(cell.at.x, cell.at.y, limitW, limitH);
      if (key === null) continue;
      if (!this.cellMap.has(key) && this.cellMap.size >= MAX_SCENE_CELLS) continue;
      this.cellMap.set(key, cell);
      changedCells.push(cell);
    }

    const out = {
      ...incoming,
      zone: this.zone,
      floor: this.floor,
      width: this.width,
      height: this.height,
      ids: this.ids,
      below: this.below,
      cellMap: this.cellMap,
      changedCells,
      removedKeys,
      isFull: false,
    };
    delete out.delta;
    delete out.ids_append;
    delete out.mem;
    delete out.removed;
    delete out.below_removed;
    /** @type {Array<any> | null} */
    let cachedCells = null;
    const cellMapRef = this.cellMap;
    Object.defineProperty(out, 'cells', {
      enumerable: true,
      configurable: true,
      get() {
        if (cachedCells === null) {
          cachedCells = Array.from(cellMapRef.values()).sort((a, b) =>
            a.at.y !== b.at.y ? a.at.y - b.at.y : a.at.x - b.at.x,
          );
        }
        return cachedCells;
      },
    });
    return out;
  }
}
