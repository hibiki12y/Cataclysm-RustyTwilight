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
 *   language: string | null,
 *   volume: number,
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
    fixed_camera: false,
    language: null,
    volume: 50,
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
  const language = normalizeLocale(raw.language);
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
    .replace(/\s*\[!\]\s*(?:Run\b|달리기)/g, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

const APPROX_ELAPSED_RE = /\s*(?:Elapsed|경과)\s+\d+(?:(?:\.\d+\s*s)|(?::\d{2}(?::\d{2})?))/gi;

/**
 * Strips exact second-level elapsed timestamps when `approx_clock` is active.
 * @param {string | null | undefined} text
 * @param {boolean} approxActive
 * @returns {string}
 */
export function redactApproxClockText(text, approxActive) {
  if (!approxActive || typeof text !== 'string' || !text) return text ?? '';
  return text.replace(APPROX_ELAPSED_RE, '').replace(/\s{2,}$/g, '');
}

/**
 * Redacts exact elapsed timestamps across a styled Screen Line without losing
 * xterm-256 span colors (handles timestamps split across adjacent spans).
 * @param {Array<{ text: string, fg?: number, bg?: number }>} line
 * @param {boolean} approxActive
 * @returns {Array<{ text: string, fg?: number, bg?: number }>}
 */
export function redactApproxClockSpans(line, approxActive) {
  if (!approxActive || !Array.isArray(line) || line.length === 0) {
    return Array.isArray(line) ? line : [];
  }
  const full = plainLine(line);
  const ranges = [];
  APPROX_ELAPSED_RE.lastIndex = 0;
  let match;
  while ((match = APPROX_ELAPSED_RE.exec(full)) !== null) {
    ranges.push([match.index, match.index + match[0].length]);
  }
  if (ranges.length === 0) {
    return line;
  }
  const out = [];
  let cursor = 0;
  for (const span of line) {
    const text = typeof span?.text === 'string' ? span.text : '';
    const end = cursor + text.length;
    let kept = '';
    for (let i = 0; i < text.length; i += 1) {
      const pos = cursor + i;
      const hidden = ranges.some(([start, stop]) => pos >= start && pos < stop);
      if (!hidden) {
        kept += text[i];
      }
    }
    if (kept.length > 0) {
      out.push({ ...span, text: kept });
    }
    cursor = end;
  }
  return out;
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

const MODE_TITLES = Object.freeze({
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
});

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
      const pair = MODE_TITLES[snapshot?.mode];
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
    this.initialized = false;
  }

  reset() {
    this.zone = '';
    this.floor = 0;
    this.width = 0;
    this.height = 0;
    this.ids = [];
    this.cellMap = new Map();
    this.initialized = false;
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

    if (!incoming.delta) {
      this.zone = incoming.zone ?? '';
      this.floor = incoming.floor ?? 0;
      this.width = incoming.width ?? 0;
      this.height = incoming.height ?? 0;
      this.ids = Array.isArray(incoming.ids) ? [...incoming.ids] : [];
      this.cellMap = new Map();
      const cells = Array.isArray(incoming.cells) ? incoming.cells : [];
      for (const cell of cells) {
        if (cell?.at) {
          this.cellMap.set((cell.at.y << 16) | cell.at.x, cell);
        }
      }
      this.initialized = true;
      return {
        ...incoming,
        ids: this.ids,
        cells,
        cellMap: this.cellMap,
        changedCells: cells,
        removedKeys: null,
        isFull: true,
      };
    }

    if (
      !this.initialized ||
      this.zone !== (incoming.zone ?? '') ||
      this.floor !== (incoming.floor ?? 0) ||
      this.width !== (incoming.width ?? 0) ||
      this.height !== (incoming.height ?? 0)
    ) {
      this.zone = incoming.zone ?? '';
      this.floor = incoming.floor ?? 0;
      this.width = incoming.width ?? 0;
      this.height = incoming.height ?? 0;
      this.ids = [];
      this.cellMap = new Map();
      this.initialized = true;
    }

    if (Array.isArray(incoming.ids_append) && incoming.ids_append.length > 0) {
      for (const name of incoming.ids_append) {
        this.ids.push(name);
      }
    }

    /** @type {number[] | null} */
    let removedKeys = null;
    if (Array.isArray(incoming.removed) && incoming.removed.length > 0) {
      removedKeys = [];
      for (const pt of incoming.removed) {
        let x;
        let y;
        if (Array.isArray(pt) && pt.length >= 2) {
          [x, y] = pt;
        } else if (pt && typeof pt.x === 'number' && typeof pt.y === 'number') {
          ({ x, y } = pt);
        } else {
          continue;
        }
        const key = (y << 16) | x;
        this.cellMap.delete(key);
        removedKeys.push(key);
      }
    }

    if (Array.isArray(incoming.mem) && incoming.mem.length > 0) {
      for (const entry of incoming.mem) {
        if (Array.isArray(entry) && entry.length >= 3) {
          const [x, y, glyph] = entry;
          this.cellMap.set((y << 16) | x, { seen: 'memory', at: { x, y }, glyph });
        }
      }
    }

    const changedCells = Array.isArray(incoming.cells) ? incoming.cells : [];
    for (const cell of changedCells) {
      if (cell?.at) {
        this.cellMap.set((cell.at.y << 16) | cell.at.x, cell);
      }
    }

    const out = {
      ...incoming,
      ids: this.ids,
      cellMap: this.cellMap,
      changedCells,
      removedKeys,
      isFull: false,
    };
    delete out.delta;
    delete out.ids_append;
    delete out.mem;
    delete out.removed;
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
