/**
 * Shared pure ES2022 protocol, input mapping, sound deduplication, preferences,
 * and xterm-256 color helpers for the CRT browser client.
 *
 * Kept DOM-free so Node tests exercise the exact production logic.
 */

import { DEFAULT_TILESET, TILESETS } from './atlas.js';

export { DEFAULT_TILESET, TILESETS };

/** Matches crates/crt/src/graphics/settings.rs ZOOMS. */
export const ZOOMS = Object.freeze([20, 24, 32, 40, 48, 56, 64]);
export const DEFAULT_ZOOM_INDEX = 4; // 48px
export const STRIDE_INTERVAL_MS = 165;
export const PREFS_STORAGE_KEY = 'crt.web.prefs.v1';

/**
 * Parses the connection role from a query string (?role=watch or player).
 * @param {string} [search='']
 * @returns {'player' | 'watch'}
 */
export function parseRole(search = '') {
  const params = new URLSearchParams(search.startsWith('?') ? search : `?${search}`);
  return params.get('role') === 'watch' ? 'watch' : 'player';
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
 * Returns null if the message is forbidden for the current role.
 * @param {'player' | 'watch'} role
 * @param {Record<string, any>} message
 * @returns {Record<string, any> | null}
 */
export function buildClientMessage(role, message) {
  if (!message || typeof message !== 'object') {
    return null;
  }
  if (message.type === 'command' && !canSendCommand(role)) {
    return null;
  }
  return message;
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

/**
 * Tracks a held key that answered Snapshot.question and suppresses its repeats
 * even after the question closes (matching graphics/mod.rs key_down()).
 * Outside questions, only movement arrows and Backspace repeat while held.
 */
export class KeyRepeatGuard {
  constructor() {
    /** @type {string | null} */
    this.answered = null;
  }

  /**
   * @param {{ key: string, code?: string, repeat?: boolean, isComposing?: boolean }} event
   * @param {{ question?: any } | null} snapshot
   * @returns {boolean} true if this keydown must be dropped without sending a command
   */
  shouldIgnore(event, snapshot) {
    if (!event || typeof event.key !== 'string' || event.isComposing) {
      return true;
    }
    const id = event.code || event.key;
    const asked = Boolean(snapshot?.question || snapshot?.lesson);
    const repeat = Boolean(event.repeat);
    if (repeat && (asked || this.answered === id || !REPEATABLE_KEYS.has(event.key))) {
      return true;
    }
    if (!repeat) {
      if (asked && !BARE_MODIFIERS.has(event.key)) {
        this.answered = id;
      } else if (!asked) {
        this.answered = null;
      }
    }
    return false;
  }

  /**
   * @param {{ key: string, code?: string }} event
   */
  onKeyUp(event) {
    if (!event) return;
    const id = event.code || event.key;
    if (this.answered === id) {
      this.answered = null;
    }
  }

  reset() {
    this.answered = null;
  }
}

/**
 * Converts a DOM KeyboardEvent-like object into a client/keys.rs Input value.
 * @param {{ key: string, code?: string }} event
 */
export function domKeyToInput(event) {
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

/**
 * Maps a DOM KeyboardEvent-like object to a game Command or local UI action.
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
 *   ctrlKey?: boolean,
 *   altKey?: boolean,
 *   metaKey?: boolean,
 *   shiftKey?: boolean,
 *   repeat?: boolean,
 *   isComposing?: boolean,
 * }} event
 * @param {{ question?: any, map?: boolean, mode?: string, editing?: boolean } | null} snapshot
 * @returns {{ kind: 'command', command: Record<string, any> } | { kind: 'local', action: string } | null}
 */
export function translateDomKey(event, snapshot) {
  if (!event || typeof event.key !== 'string') {
    return null;
  }
  if (event.isComposing) {
    return null;
  }
  const hasModifier = Boolean(event.ctrlKey || event.altKey || event.metaKey);

  // Top-priority confirmation modal: suppress key repeats unconditionally.
  if (snapshot?.question) {
    if (event.repeat) {
      return null;
    }
    if (BARE_MODIFIERS.has(event.key)) {
      return null;
    }
    const yes = !hasModifier && (event.key === 'y' || event.key === 'Y');
    return { kind: 'command', command: { cmd: 'answer', yes } };
  }

  // Tutorial lesson card: matches graphics/mod.rs (Enter/Space/Esc close it).
  if (snapshot?.lesson) {
    if (event.repeat || BARE_MODIFIERS.has(event.key) || hasModifier) {
      return null;
    }
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Escape') {
      return { kind: 'command', command: { cmd: 'back' } };
    }
    return null;
  }

  // Client-only function shortcuts outside modal questions.
  if (!hasModifier) {
    if (event.key === 'F2') {
      return { kind: 'local', action: 'toggle_language' };
    }
    if (event.key === 'F5') {
      return { kind: 'local', action: 'toggle_camera' };
    }
    if (event.key === 'F6') {
      return { kind: 'local', action: 'cycle_tileset' };
    }
    if (event.key === 'Home' && snapshot?.map && snapshot.mode !== 'panel' && !snapshot.editing) {
      return { kind: 'local', action: 'center_camera' };
    }
  }

  if (BARE_MODIFIERS.has(event.key) || hasModifier) {
    return null;
  }

  const input = domKeyToInput(event);
  if (input === null) {
    return null;
  }
  return { kind: 'command', command: { cmd: 'press', key: input } };
}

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
 *   fixed_camera: boolean,
 *   language: 'ko' | 'en',
 *   volume: number,
 * }} ClientPrefs
 */

/**
 * @returns {ClientPrefs}
 */
export function defaultPreferences() {
  return {
    tileset: DEFAULT_TILESET,
    zoom: DEFAULT_ZOOM_INDEX,
    fixed_camera: false,
    language: 'ko',
    volume: 50,
  };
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
  const zoom =
    typeof raw.zoom === 'number' &&
    Number.isInteger(raw.zoom) &&
    raw.zoom >= 0 &&
    raw.zoom < ZOOMS.length
      ? raw.zoom
      : base.zoom;
  const fixed_camera = typeof raw.fixed_camera === 'boolean' ? raw.fixed_camera : base.fixed_camera;
  const language = raw.language === 'en' || raw.language === 'ko' ? raw.language : base.language;
  const volume =
    typeof raw.volume === 'number' && Number.isFinite(raw.volume)
      ? Math.max(0, Math.min(100, Math.round(raw.volume)))
      : base.volume;
  return { tileset, zoom, fixed_camera, language, volume };
}

/**
 * @param {{ getItem: (k: string) => string | null } | null | undefined} storage
 * @returns {ClientPrefs}
 */
export function loadPreferences(storage) {
  try {
    const raw = storage?.getItem(PREFS_STORAGE_KEY);
    if (!raw) {
      return defaultPreferences();
    }
    return sanitizePreferences(JSON.parse(raw));
  } catch {
    return defaultPreferences();
  }
}

/**
 * @param {{ setItem: (k: string, v: string) => void } | null | undefined} storage
 * @param {ClientPrefs} prefs
 */
export function savePreferences(storage, prefs) {
  try {
    storage?.setItem(PREFS_STORAGE_KEY, JSON.stringify(sanitizePreferences(prefs)));
  } catch {
    // Ignore quota/privacy storage errors.
  }
}

const ANSI_16 = Object.freeze([
  '#000000',
  '#800000',
  '#008000',
  '#808000',
  '#000080',
  '#800080',
  '#008080',
  '#c0c0c0',
  '#808080',
  '#ff0000',
  '#00ff00',
  '#ffff00',
  '#5c5cff',
  '#ff00ff',
  '#00ffff',
  '#ffffff',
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
    return ANSI_16[index];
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
 * Formats an ActionItem key label cleanly.
 * @param {string | null | undefined} key
 * @returns {string}
 */
export function formatShortcut(key) {
  if (!key) {
    return '';
  }
  if (key === '\b' || key === '\u0008') {
    return '←';
  }
  if (key === '\n') {
    return '↵';
  }
  return key.toUpperCase();
}

/**
 * Localized human-readable label for a server refusal code (never raw paths).
 * @param {string} code
 * @param {'ko' | 'en'} lang
 * @returns {string}
 */
export function refusalText(code, lang) {
  const ko = lang === 'ko';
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
