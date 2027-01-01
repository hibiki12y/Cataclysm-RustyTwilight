/**
 * DCSS WebTiles-inspired mobile touch controls & virtual keyboard helper for
 * Cataclysm: Rusty Twilight.
 *
 * Pure state/mapping helpers are exported for DOM-free Node tests. All DOM
 * nodes are created strictly via createElement/textContent (no HTML sinks).
 */

import { canSendCommand, detectStairUnderPlayer, isKorean } from './protocol.js?v=cg35';

export const MOBILE_CONTROLS_MODES = Object.freeze(['auto', 'on', 'off']);
export const DEFAULT_MOBILE_CONTROLS = 'auto';
export const MOBILE_DOCKS = Object.freeze(['right', 'left']);
export const DEFAULT_MOBILE_DOCK = 'right';
export const DPAD_REPEAT_DELAY_MS = 170;
export const DPAD_REPEAT_INTERVAL_MS = 80;

const MODAL_DPAD_MAP = Object.freeze({
  7: Object.freeze({ key: 'PageUp', code: 'PageUp', glyph: '↑↑', labelKo: '이전 페이지', labelEn: 'Page up' }),
  8: Object.freeze({ key: 'ArrowUp', code: 'ArrowUp', glyph: '↑', labelKo: '위', labelEn: 'Up' }),
  9: Object.freeze({ key: 'PageUp', code: 'PageUp', glyph: '↑↑', labelKo: '이전 페이지', labelEn: 'Page up' }),
  4: Object.freeze({ key: 'ArrowLeft', code: 'ArrowLeft', glyph: '←', labelKo: '왼쪽', labelEn: 'Left' }),
  5: Object.freeze({ key: 'Enter', code: 'Enter', glyph: '⏎', labelKo: '선택', labelEn: 'Confirm' }),
  6: Object.freeze({ key: 'ArrowRight', code: 'ArrowRight', glyph: '→', labelKo: '오른쪽', labelEn: 'Right' }),
  1: Object.freeze({ key: 'PageDown', code: 'PageDown', glyph: '↓↓', labelKo: '다음 페이지', labelEn: 'Page down' }),
  2: Object.freeze({ key: 'ArrowDown', code: 'ArrowDown', glyph: '↓', labelKo: '아래', labelEn: 'Down' }),
  3: Object.freeze({ key: 'PageDown', code: 'PageDown', glyph: '↓↓', labelKo: '다음 페이지', labelEn: 'Page down' }),
});

export const DPAD_CELLS = Object.freeze([
  Object.freeze({ digit: '7', glyph: '↖', labelKo: '북서', labelEn: 'NW' }),
  Object.freeze({ digit: '8', glyph: '↑', labelKo: '북', labelEn: 'N' }),
  Object.freeze({ digit: '9', glyph: '↗', labelKo: '북동', labelEn: 'NE' }),
  Object.freeze({ digit: '4', glyph: '←', labelKo: '서', labelEn: 'W' }),
  Object.freeze({ digit: '5', glyph: '·', labelKo: '대기', labelEn: 'Wait' }),
  Object.freeze({ digit: '6', glyph: '→', labelKo: '동', labelEn: 'E' }),
  Object.freeze({ digit: '1', glyph: '↙', labelKo: '남서', labelEn: 'SW' }),
  Object.freeze({ digit: '2', glyph: '↓', labelKo: '남', labelEn: 'S' }),
  Object.freeze({ digit: '3', glyph: '↘', labelKo: '남동', labelEn: 'SE' }),
]);

const SHIFT_CHAR_MAP = Object.freeze({
  '`': '~',
  1: '!',
  2: '@',
  3: '#',
  4: '$',
  5: '%',
  6: '^',
  7: '&',
  8: '*',
  9: '(',
  0: ')',
  '-': '_',
  '=': '+',
  '[': '{',
  ']': '}',
  '\\': '|',
  ';': ':',
  "'": '"',
  ',': '<',
  '.': '>',
  '/': '?',
});

const PUNCT_CODES = Object.freeze({
  ' ': ['Space', false],
  '`': ['Backquote', false],
  '~': ['Backquote', true],
  '!': ['Digit1', true],
  '@': ['Digit2', true],
  '#': ['Digit3', true],
  $: ['Digit4', true],
  '%': ['Digit5', true],
  '^': ['Digit6', true],
  '&': ['Digit7', true],
  '*': ['Digit8', true],
  '(': ['Digit9', true],
  ')': ['Digit0', true],
  '-': ['Minus', false],
  _: ['Minus', true],
  '=': ['Equal', false],
  '+': ['Equal', true],
  '[': ['BracketLeft', false],
  '{': ['BracketLeft', true],
  ']': ['BracketRight', false],
  '}': ['BracketRight', true],
  '\\': ['Backslash', false],
  '|': ['Backslash', true],
  ';': ['Semicolon', false],
  ':': ['Semicolon', true],
  "'": ['Quote', false],
  '"': ['Quote', true],
  ',': ['Comma', false],
  '<': ['Comma', true],
  '.': ['Period', false],
  '>': ['Period', true],
  '/': ['Slash', false],
  '?': ['Slash', true],
});

const SPATIAL_LIST_IDS = new Set([
  'look',
  'examine',
  'pickup',
  'peek',
  'jump',
  'smash',
  'drop_adj',
  'vehicle-turrets',
]);

/**
 * Normalizes `prefs.mobile_controls` to `'auto' | 'on' | 'off'`.
 * @param {unknown} raw
 * @returns {'auto' | 'on' | 'off'}
 */
export function normalizeMobileControls(raw) {
  return typeof raw === 'string' && MOBILE_CONTROLS_MODES.includes(raw)
    ? /** @type {'auto' | 'on' | 'off'} */ (raw)
    : DEFAULT_MOBILE_CONTROLS;
}

/**
 * Normalizes `prefs.mobile_dock` to `'right' | 'left'`.
 * @param {unknown} raw
 * @returns {'right' | 'left'}
 */
export function normalizeMobileDock(raw) {
  return typeof raw === 'string' && MOBILE_DOCKS.includes(raw)
    ? /** @type {'right' | 'left'} */ (raw)
    : DEFAULT_MOBILE_DOCK;
}

/**
 * Detects whether the current viewport/pointer environment should show touch
 * controls when `prefs.mobile_controls === 'auto'`.
 * @param {any} win
 * @param {any} doc
 * @returns {boolean}
 */
export function detectMobileEnvironment(win, doc) {
  if (!win) return false;
  try {
    if (win.matchMedia?.('(pointer: coarse)')?.matches) return true;
    if (win.matchMedia?.('(max-width: 768px)')?.matches) return true;
    const width = Number.isFinite(win.innerWidth) ? win.innerWidth : Infinity;
    if (doc?.documentElement && 'ontouchstart' in doc.documentElement && width <= 1024) {
      return true;
    }
  } catch {
    return false;
  }
  return false;
}

/**
 * Computes whether the mobile overlay should be visible.
 * Always fails closed (hidden) for spectators, framed windows, and ended sessions.
 * @param {{ mobile_controls?: string } | null | undefined} prefs
 * @param {'player' | 'watch'} role
 * @param {{ window?: any, document?: any, envIsMobile?: boolean, framed?: boolean, accessEnded?: boolean }} [opts={}]
 * @returns {boolean}
 */
export function isMobileControlsActive(prefs, role, opts = {}) {
  if (!canSendCommand(role) || opts.framed || opts.accessEnded) {
    return false;
  }
  const mode = normalizeMobileControls(prefs?.mobile_controls);
  if (mode === 'on') return true;
  if (mode === 'off') return false;
  if (typeof opts.envIsMobile === 'boolean') return opts.envIsMobile;
  return detectMobileEnvironment(opts.window, opts.document);
}

/**
 * Computes the next `mobile_controls` preference when toggling `#btn-mobile-pad`.
 * Guarantees every tap visibly flips active <-> hidden.
 * @param {unknown} current
 * @param {boolean} envIsMobile
 * @returns {'on' | 'off'}
 */
export function nextMobileControlsMode(current, envIsMobile) {
  const mode = normalizeMobileControls(current);
  const currentlyActive = mode === 'on' || (mode === 'auto' && Boolean(envIsMobile));
  return currentlyActive ? 'off' : 'on';
}

/**
 * Maps a single ASCII character or special key name to DOM `code` and default `shiftKey`.
 * @param {string} key
 * @returns {{ code: string, shiftKey: boolean }}
 */
export function charToKeyMeta(key) {
  if (key === 'Enter' || key === 'Escape' || key === 'Tab' || key === 'Backspace' || key === 'Delete') {
    return { code: key, shiftKey: false };
  }
  if (key.startsWith('Arrow') || key === 'PageUp' || key === 'PageDown' || key === 'Home' || key === 'End') {
    return { code: key, shiftKey: false };
  }
  if (key.length === 1) {
    if (key >= 'a' && key <= 'z') return { code: `Key${key.toUpperCase()}`, shiftKey: false };
    if (key >= 'A' && key <= 'Z') return { code: `Key${key}`, shiftKey: true };
    if (key >= '0' && key <= '9') return { code: `Digit${key}`, shiftKey: false };
    if (Object.hasOwn(PUNCT_CODES, key)) {
      const [code, shiftKey] = PUNCT_CODES[key];
      return { code, shiftKey };
    }
  }
  return { code: '', shiftKey: false };
}

/**
 * Applies sticky one-shot virtual Shift/Ctrl modifiers to a typed character.
 * Preserves case and shifted punctuation when no sticky modifier is active.
 * @param {string} ch
 * @param {{ shift?: boolean, ctrl?: boolean }} [mods={}]
 * @returns {{ key: string, code: string, shiftKey: boolean, ctrlKey: boolean }}
 */
export function applyVirtualModifiers(ch, mods = {}) {
  const raw = typeof ch === 'string' ? ch : '';
  if (!raw) {
    return { key: '', code: '', shiftKey: false, ctrlKey: false };
  }
  if (mods.ctrl) {
    const base = raw.length === 1 && raw >= 'A' && raw <= 'Z' ? raw.toLowerCase() : raw;
    const meta = charToKeyMeta(base);
    return { key: base, code: meta.code, shiftKey: false, ctrlKey: true };
  }
  if (mods.shift) {
    let shifted = raw;
    if (raw.length === 1 && raw >= 'a' && raw <= 'z') {
      shifted = raw.toUpperCase();
    } else if (Object.hasOwn(SHIFT_CHAR_MAP, raw)) {
      shifted = SHIFT_CHAR_MAP[raw];
    }
    const meta = charToKeyMeta(shifted);
    return { key: shifted, code: meta.code, shiftKey: true, ctrlKey: false };
  }
  const meta = charToKeyMeta(raw);
  return { key: raw, code: meta.code, shiftKey: meta.shiftKey, ctrlKey: false };
}

/**
 * Translates keydown events fired inside `#mobile-kb-input`.
 * Mirrors DCSS WebTiles `game.js`: Backspace/Delete translate to Escape.
 * Returns null for IME composition or printable characters handled by `input`.
 * @param {{ key?: string, keyCode?: number, shiftKey?: boolean, isComposing?: boolean }} ev
 * @returns {{ key: string, code: string, shiftKey?: boolean } | null}
 */
export function translateMobileInputKeydown(ev) {
  if (!ev || ev.isComposing || ev.keyCode === 229 || typeof ev.key !== 'string') {
    return null;
  }
  if (ev.key === 'Backspace' || ev.key === 'Delete' || ev.key === 'Escape') {
    return { key: 'Escape', code: 'Escape' };
  }
  if (ev.key === 'Enter') {
    return { key: 'Enter', code: 'Enter' };
  }
  if (ev.key === 'Tab') {
    return { key: 'Tab', code: 'Tab', shiftKey: Boolean(ev.shiftKey) };
  }
  if (
    ev.key === 'ArrowUp' ||
    ev.key === 'ArrowDown' ||
    ev.key === 'ArrowLeft' ||
    ev.key === 'ArrowRight'
  ) {
    return { key: ev.key, code: ev.key };
  }
  return null;
}

/**
 * Returns true when the D-pad should dispatch 8-way numpad directions rather
 * than modal Arrow/Enter/Page navigation.
 * @param {any} snapshot
 * @param {boolean} [localOverlayOpen=false]
 * @returns {boolean}
 */
export function isDpadSpatialMode(snapshot, localOverlayOpen = false) {
  if (
    localOverlayOpen ||
    !snapshot ||
    snapshot.question ||
    snapshot.editing ||
    snapshot.status?.slots?.selected != null
  ) {
    return false;
  }
  const mode = snapshot.mode;
  if (mode === 'move' && snapshot.map && !snapshot.list) return true;
  if (mode === 'aim' || mode === 'open' || mode === 'close' || mode === 'reach' || mode === 'overmap') {
    return true;
  }
  if (mode === 'panel' && snapshot.map && SPATIAL_LIST_IDS.has(snapshot.list?.id)) {
    return true;
  }
  if (snapshot.list?.direction) return true;
  if (
    mode === 'homestead' &&
    (snapshot.construction?.placing || snapshot.actions?.some((r) => /^[1-46-9]$/.test(r?.key)))
  ) {
    return true;
  }
  if (
    (mode === 'carried' || mode === 'nearby') &&
    !snapshot.scrollable &&
    !snapshot.item_action &&
    Array.isArray(snapshot.actions) &&
    snapshot.actions.length === 8 &&
    snapshot.actions.every((r) => /^[1-46-9]$/.test(r?.key))
  ) {
    return true;
  }
  return false;
}

/**
 * Produces the synthetic key spec dispatched when tapping or holding a D-pad cell.
 * @param {string | number} digit
 * @param {any} snapshot
 * @param {boolean} [localOverlayOpen=false]
 * @returns {{ key: string, code: string, location?: number }}
 */
export function dpadKeySpec(digit, snapshot, localOverlayOpen = false) {
  const d = String(digit);
  if (isDpadSpatialMode(snapshot, localOverlayOpen)) {
    return { key: d, code: `Numpad${d}`, location: 3 };
  }
  const mapped = MODAL_DPAD_MAP[d];
  if (mapped) {
    return { key: mapped.key, code: mapped.code };
  }
  return { key: d, code: `Numpad${d}`, location: 3 };
}

/**
 * @param {any} snapshot
 * @returns {boolean}
 */
export function isDrivingSnapshot(snapshot) {
  return Boolean(
    snapshot?.status?.vehicle?.driving ||
      snapshot?.hud?.pace?.by === 'driving' ||
      snapshot?.mode === 'vehicle' ||
      snapshot?.list?.id === 'vehicle-controls',
  );
}

/**
 * @param {any} snapshot
 * @returns {boolean}
 */
export function isAimingSnapshot(snapshot) {
  return Boolean(snapshot?.mode === 'aim' || snapshot?.aim || snapshot?.in_aim_mode);
}

/**
 * Checks whether the player is aboard or adjacent to a vehicle tile.
 * @param {any} snapshot
 * @returns {boolean}
 */
export function hasNearbyOrBoardedVehicle(snapshot) {
  if (!snapshot) return false;
  if (snapshot.hud?.vehicle_hud || snapshot.status?.vehicle || snapshot.vehicle) {
    return true;
  }
  const scene = snapshot.scene;
  const at = scene?.player?.at;
  if (!at || typeof at.x !== 'number' || typeof at.y !== 'number') {
    return false;
  }
  const isNearVeh = (cell) => {
    if (!cell || cell.seen !== 'shown') return false;
    if (!(cell.vehicle || cell.contents?.vehicle)) return false;
    const cx = cell.at?.x;
    const cy = cell.at?.y;
    return (
      typeof cx === 'number' &&
      typeof cy === 'number' &&
      Math.abs(cx - at.x) <= 1 &&
      Math.abs(cy - at.y) <= 1
    );
  };
  if (scene.cellMap instanceof Map) {
    for (let dy = -1; dy <= 1; dy += 1) {
      for (let dx = -1; dx <= 1; dx += 1) {
        const x = at.x + dx;
        const y = at.y + dy;
        if (x < 0 || y < 0 || x >= 65536 || y >= 65536) continue;
        if (isNearVeh(scene.cellMap.get(y * 65536 + x))) return true;
      }
    }
    return false;
  }
  if (Array.isArray(scene.cells)) {
    return scene.cells.some(isNearVeh);
  }
  return false;
}

/**
 * Builds a single key action button descriptor.
 * @param {string} badge
 * @param {string} labelKo
 * @param {string} labelEn
 * @param {string} key
 * @param {boolean} ko
 * @param {{ highlight?: boolean, code?: string, shiftKey?: boolean, ctrlKey?: boolean }} [extra={}]
 */
function keyAction(badge, labelKo, labelEn, key, ko, extra = {}) {
  const meta = charToKeyMeta(key);
  return {
    id: `key:${key}:${badge}`,
    badge,
    label: ko ? labelKo : labelEn,
    highlight: Boolean(extra.highlight),
    spec: {
      key,
      code: extra.code ?? meta.code,
      shiftKey: extra.shiftKey ?? meta.shiftKey,
      ctrlKey: Boolean(extra.ctrlKey),
    },
  };
}

/**
 * Computes the context-aware quick-action bar items for the current game state.
 * @param {any} snapshot
 * @param {{ lang?: string, localOverlayOpen?: boolean, localQuestion?: any }} [opts={}]
 * @returns {{ context: 'question' | 'vehicle' | 'aim' | 'look' | 'modal' | 'survival', actions: Array<any> }}
 */
export function buildMobileActionContext(snapshot, opts = {}) {
  const ko = isKorean(opts.lang ?? snapshot?.language ?? 'ko');
  const prompt = opts.localQuestion?.question ?? snapshot?.question ?? null;
  const scene = snapshot?.scene;

  if (prompt) {
    const actions = [];
    if (Array.isArray(prompt.answers) && prompt.answers.length > 0) {
      for (const ans of prompt.answers) {
        if (!ans || typeof ans.key !== 'string' || !ans.key) continue;
        const low = ans.key.toLowerCase();
        const defaultLabel = low === 'y' ? (ko ? '예' : 'Yes') : low === 'n' ? (ko ? '아니오' : 'No') : ans.key;
        actions.push(
          keyAction(ans.key, ans.label || defaultLabel, ans.label || defaultLabel, low, ko, {
            highlight: low === 'y',
          }),
        );
      }
    } else {
      actions.push(keyAction('y', '예', 'Yes', 'y', ko, { highlight: true }));
      actions.push(keyAction('n', '아니오', 'No', 'n', ko));
    }
    actions.push(keyAction('Esc', '취소', 'Cancel', 'Escape', ko));
    return { context: 'question', actions };
  }

  if (isDrivingSnapshot(snapshot)) {
    if (snapshot?.mode === 'vehicle' && snapshot?.list?.id !== 'vehicle-controls') {
      const boarded = Boolean(snapshot?.hud?.vehicle_hud);
      return {
        context: 'vehicle',
        actions: [
          keyAction('B', boarded ? '하차' : '승하차', boarded ? 'Exit' : 'Board', 'b', ko, { highlight: !boarded }),
          keyAction('E', '시동', 'Engine', 'e', ko, { highlight: boarded && !snapshot?.hud?.vehicle_hud?.engine_on }),
          keyAction('L', '조명', 'Lights', 'l', ko),
          keyAction('.', '관성', 'Coast', '.', ko),
          keyAction('5', '제동', 'Brake', '5', ko),
          keyAction('Esc', '닫기', 'Close', 'Escape', ko),
        ],
      };
    }
    const actions = [];
    if (snapshot?.list?.id === 'vehicle-controls') {
      actions.push(keyAction('⏎', '선택', 'OK', 'Enter', ko, { highlight: true }));
    }
    const speed = snapshot?.hud?.vehicle_hud?.speed ?? snapshot?.status?.vehicle?.speed ?? 0;
    actions.push(keyAction('SPC', '브레이크', 'Brake', ' ', ko, { highlight: speed > 0 }));
    actions.push(keyAction('.', '관성', 'Coast', '.', ko));
    actions.push(keyAction('^', '조종', 'Ctrl', '^', ko));
    actions.push(keyAction('e', '조사', 'Exam', 'e', ko));
    actions.push(keyAction('m', '지도', 'Map', 'm', ko));
    if (detectStairUnderPlayer(scene, 'up')) {
      actions.push(keyAction('<', '위층', 'Up', '<', ko, { highlight: true }));
    }
    if (detectStairUnderPlayer(scene, 'down')) {
      actions.push(keyAction('>', '아래층', 'Down', '>', ko, { highlight: true }));
    }
    actions.push(keyAction('Esc', '해제', 'Exit', 'Escape', ko));
    return { context: 'vehicle', actions };
  }

  if (isAimingSnapshot(snapshot)) {
    return {
      context: 'aim',
      actions: [
        keyAction('f', '발사', 'Fire', 'f', ko, { highlight: true }),
        keyAction('a', '조준', 'Aim', 'a', ko),
        keyAction('c', '신중', 'Careful', 'c', ko),
        keyAction('p', '정밀', 'Precise', 'p', ko),
        keyAction('Tab', '표적', 'Next', 'Tab', ko),
        keyAction('s', '사격모드', 'Mode', 's', ko),
        keyAction('Esc', '취소', 'Cancel', 'Escape', ko),
      ],
    };
  }

  if (snapshot?.list?.id === 'look') {
    return {
      context: 'look',
      actions: [
        keyAction(';', '둘러보기', 'Look', ';', ko),
        keyAction('e', '조사', 'Exam', 'e', ko),
        keyAction('V', '상세', 'Info', 'V', ko, { shiftKey: true }),
        keyAction('<', '위층', 'Up', '<', ko),
        keyAction('>', '아래층', 'Down', '>', ko),
        keyAction('Esc', '닫기', 'Close', 'Escape', ko),
      ],
    };
  }

  if (snapshot?.mode === 'community' && snapshot.trade && !opts.localOverlayOpen && !snapshot.editing) {
    const actions = [
      keyAction('↑', '이전', 'Previous', 'ArrowUp', ko),
      keyAction('↓', '다음', 'Next', 'ArrowDown', ko),
    ];
    if (snapshot.trade.info) {
      actions.push(keyAction('PgUp', '위로', 'Page up', 'PageUp', ko),
        keyAction('PgDn', '아래로', 'Page down', 'PageDown', ko));
    } else {
      if (!snapshot.trade.category) actions.push(keyAction('e', '정보', 'Examine', 'e', ko));
      actions.push(keyAction('=', '자동 정산', 'Autobalance', '=', ko),
        keyAction(';', '분류', 'Category', ';', ko),
        keyAction('/', '검색', 'Filter', '/', ko));
    }
    return { context: 'modal', actions };
  }

  const modalOpen = Boolean(
    opts.localOverlayOpen ||
      (snapshot &&
        (snapshot.map === false ||
          snapshot.list ||
          (snapshot.mode && snapshot.mode !== 'move') ||
          snapshot.status?.slots?.selected != null)),
  );
  if (modalOpen) {
    return {
      context: 'modal',
      actions: [
        keyAction('⏎', '선택', 'OK', 'Enter', ko, { highlight: true }),
        keyAction('Esc', '닫기', 'Back', 'Escape', ko),
        keyAction('Tab', '탭', 'Tab', 'Tab', ko),
        keyAction('[', '이전', 'Prev', '[', ko),
        keyAction(']', '다음', 'Next', ']', ko),
        keyAction('/', '검색', 'Filter', '/', ko),
        keyAction('SPC', '체크', 'Mark', ' ', ko),
      ],
    };
  }

  const actions = [];
  if (detectStairUnderPlayer(scene, 'up')) {
    actions.push(keyAction('<', '올라가기', 'Up', '<', ko, { highlight: true }));
  }
  if (detectStairUnderPlayer(scene, 'down')) {
    actions.push(keyAction('>', '내려가기', 'Down', '>', ko, { highlight: true }));
  }
  if (hasNearbyOrBoardedVehicle(snapshot)) {
    actions.push(keyAction('^', '운전', 'Drive', '^', ko, { highlight: true }));
  }
  actions.push(
    keyAction('Tab', '전투', 'Fight', 'Tab', ko),
    keyAction('g', '줍기', 'Get', 'g', ko),
    keyAction('e', '조사', 'Exam', 'e', ko),
    keyAction('i', '가방', 'Inv', 'i', ko),
    keyAction('f', '사격', 'Fire', 'f', ko),
    keyAction('r', '장전', 'Reload', 'r', ko),
    keyAction('w', '장비', 'Wield', 'w', ko),
    keyAction('a', '사용', 'Use', 'a', ko),
    keyAction('x', '보기', 'Look', 'x', ko),
    keyAction('m', '지도', 'Map', 'm', ko),
    keyAction('"', '걸음', 'Gait', '"', ko),
    keyAction('&', '제작', 'Craft', '&', ko),
    keyAction('*', '건설', 'Build', '*', ko),
    keyAction('V', '주변', 'Near', 'V', ko, { shiftKey: true }),
    keyAction('@', '상태', 'Char', '@', ko),
    {
      id: 'local:toggle_action_menu',
      badge: '…',
      label: ko ? '동작…' : 'Actions…',
      highlight: false,
      localAction: 'toggle_action_menu',
    },
  );
  return { context: 'survival', actions };
}

/**
 * Checks whether a real editable field outside `#mobile-kb-input` holds focus.
 * @param {any} doc
 * @param {any} kbInput
 * @returns {boolean}
 */
export function isExternalInputFocused(doc, kbInput) {
  const active = doc?.activeElement;
  if (!active || active === kbInput || active === doc?.body || active === doc?.documentElement) {
    return false;
  }
  const tag = String(active.tagName ?? '').toUpperCase();
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  return Boolean(active.isContentEditable);
}

/**
 * Creates the DOM controller for `#mobile-dpad`, `#mobile-dock`, `#mobile-action-bar`,
 * `#mobile-kb-bar`, and `#btn-mobile-pad` / `#btn-strip-mobile-pad`.
 *
 * Gracefully degrades to a no-op controller when mount nodes are absent (e.g.
 * minimal Node unit-test DOM harnesses importing `app.js`).
 */
export function createMobileController(deps) {
  const {
    win,
    doc,
    els,
    onVirtualKey,
    onLocalAction,
    onPrefsChange,
    canRepeat = () => true,
  } = deps;

  let active = false;
  let currentLang = 'ko';
  let currentSnapshot = null;
  let currentLocalOverlay = false;
  let currentLocalQuestion = null;
  let currentDock = DEFAULT_MOBILE_DOCK;
  let currentMinimized = false;
  let currentSpatial = true;
  let lastActionSig = '';

  let stickyShift = false;
  let stickyCtrl = false;
  let kbComposing = false;
  let wasFocusedOnPointerDown = false;

  /** @type {number | null} */
  let repeatDelayTimer = null;
  /** @type {number | null} */
  let repeatIntervalTimer = null;
  /** @type {number | null} */
  let activePointerId = null;
  /** @type {HTMLElement | null} */
  let activeDpadBtn = null;

  /** @type {Map<string, { btn: HTMLButtonElement, glyph: HTMLElement, sub: HTMLElement, cell: any }>} */
  const dpadCells = new Map();
  /** @type {HTMLButtonElement | null} */
  let shiftBtn = null;
  /** @type {HTMLButtonElement | null} */
  let ctrlBtn = null;
  /** @type {HTMLButtonElement | null} */
  let tabBtn = null;
  /** @type {HTMLButtonElement | null} */
  let enterBtn = null;
  /** @type {HTMLButtonElement | null} */
  let escBtn = null;
  /** @type {HTMLButtonElement | null} */
  let dockSwapBtn = null;
  /** @type {HTMLButtonElement | null} */
  let minBtn = null;

  const setPressed = (btn, pressed) => {
    if (!btn) return;
    btn.setAttribute('aria-pressed', pressed ? 'true' : 'false');
    btn.classList?.toggle('is-active', pressed);
  };

  function clearModifiers() {
    stickyShift = false;
    stickyCtrl = false;
    setPressed(shiftBtn, false);
    setPressed(ctrlBtn, false);
  }

  function stopRepeat() {
    if (repeatDelayTimer !== null) {
      win.clearTimeout(repeatDelayTimer);
      repeatDelayTimer = null;
    }
    if (repeatIntervalTimer !== null) {
      win.clearInterval(repeatIntervalTimer);
      repeatIntervalTimer = null;
    }
    if (activeDpadBtn) {
      activeDpadBtn.classList?.remove('is-pressed');
      activeDpadBtn = null;
    }
    activePointerId = null;
  }

  function updateKbPlaceholder() {
    const input = els.mobileKbInput;
    if (!input) return;
    const ko = isKorean(currentLang);
    const focused = doc.activeElement === input;
    input.placeholder = focused
      ? ko ? '탭하여 키보드 닫기' : 'Tap here to close keyboard'
      : ko ? '탭하여 키보드 입력' : 'Tap here for keyboard input';
    input.setAttribute('aria-label', ko ? '가상 키보드 입력' : 'Virtual keyboard input');
  }

  function buildDpad() {
    const root = els.mobileDpad;
    if (!root) return;
    root.textContent = '';

    const head = doc.createElement('div');
    head.className = 'mobile-dpad-head';

    dockSwapBtn = doc.createElement('button');
    dockSwapBtn.type = 'button';
    dockSwapBtn.className = 'mobile-mini-btn';
    dockSwapBtn.id = 'mobile-dpad-dock';
    dockSwapBtn.textContent = '⇄';
    dockSwapBtn.addEventListener('pointerdown', (ev) => ev.preventDefault());
    dockSwapBtn.addEventListener('click', () => {
      const next = currentDock === 'right' ? 'left' : 'right';
      onPrefsChange({ mobile_dock: next });
    });

    minBtn = doc.createElement('button');
    minBtn.type = 'button';
    minBtn.className = 'mobile-mini-btn';
    minBtn.id = 'mobile-dpad-min-btn';
    minBtn.textContent = '−';
    minBtn.addEventListener('pointerdown', (ev) => ev.preventDefault());
    minBtn.addEventListener('click', () => {
      stopRepeat();
      onPrefsChange({ mobile_minimized: true });
    });

    head.append(dockSwapBtn, minBtn);

    const grid = doc.createElement('div');
    grid.className = 'mobile-dpad-grid';

    for (const cell of DPAD_CELLS) {
      const btn = doc.createElement('button');
      btn.type = 'button';
      btn.className = cell.digit === '5' ? 'mobile-dpad-btn is-center' : 'mobile-dpad-btn';
      btn.dataset.digit = cell.digit;

      const glyph = doc.createElement('span');
      glyph.className = 'mobile-dpad-glyph';
      glyph.textContent = cell.glyph;

      const sub = doc.createElement('span');
      sub.className = 'mobile-dpad-sub';
      sub.textContent = cell.digit;

      btn.append(glyph, sub);

      btn.addEventListener('contextmenu', (ev) => ev.preventDefault());
      btn.addEventListener('pointerdown', (ev) => {
        if (ev.pointerType === 'mouse' && ev.button !== 0) return;
        ev.preventDefault();
        stopRepeat();
        activePointerId = ev.pointerId;
        activeDpadBtn = btn;
        btn.classList?.add('is-pressed');
        try {
          btn.setPointerCapture?.(ev.pointerId);
        } catch {
          // Ignore unsupported pointer capture in synthetic events.
        }
        const dispatchStep = (repeat) => {
          if (!active) {
            stopRepeat();
            return;
          }
          if (repeat && !canRepeat()) return;
          const spec = dpadKeySpec(cell.digit, currentSnapshot, currentLocalOverlay);
          onVirtualKey({ ...spec, repeat });
        };
        dispatchStep(false);
        repeatDelayTimer = win.setTimeout(() => {
          repeatDelayTimer = null;
          if (!active || activeDpadBtn !== btn) return;
          repeatIntervalTimer = win.setInterval(() => {
            dispatchStep(true);
          }, DPAD_REPEAT_INTERVAL_MS);
        }, DPAD_REPEAT_DELAY_MS);
      });

      const endRepeat = (ev) => {
        if (activePointerId !== null && ev.pointerId !== undefined && ev.pointerId !== activePointerId) {
          return;
        }
        stopRepeat();
      };
      btn.addEventListener('pointerup', endRepeat);
      btn.addEventListener('pointercancel', endRepeat);
      btn.addEventListener('pointerleave', endRepeat);
      btn.addEventListener('lostpointercapture', endRepeat);
      btn.addEventListener('click', (ev) => {
        // Keyboard activation (detail === 0) falls through; pointer taps already fired on pointerdown.
        if (ev.detail === 0 && active) {
          const spec = dpadKeySpec(cell.digit, currentSnapshot, currentLocalOverlay);
          onVirtualKey({ ...spec, repeat: false });
        }
      });

      dpadCells.set(cell.digit, { btn, glyph, sub, cell });
      grid.appendChild(btn);
    }

    root.append(head, grid);

    if (els.mobileDpadMin) {
      els.mobileDpadMin.textContent = '🎮';
      els.mobileDpadMin.addEventListener('pointerdown', (ev) => ev.preventDefault());
      els.mobileDpadMin.addEventListener('click', () => {
        onPrefsChange({ mobile_minimized: false });
      });
    }
  }

  function makeKbButton(id, label, onTap, extraClass = '') {
    const btn = doc.createElement('button');
    btn.type = 'button';
    btn.id = id;
    btn.className = extraClass ? `mobile-kb-btn ${extraClass}` : 'mobile-kb-btn';
    btn.textContent = label;
    btn.addEventListener('pointerdown', (ev) => ev.preventDefault());
    btn.addEventListener('click', onTap);
    return btn;
  }

  function buildKbBar() {
    const bar = els.mobileKbBar;
    const input = els.mobileKbInput;
    if (!bar || !input) return;

    input.addEventListener('focus', () => updateKbPlaceholder());
    input.addEventListener('blur', () => updateKbPlaceholder());
    input.addEventListener('pointerdown', () => {
      wasFocusedOnPointerDown = doc.activeElement === input;
    });
    input.addEventListener('click', () => {
      if (wasFocusedOnPointerDown) {
        wasFocusedOnPointerDown = false;
        input.blur();
      }
    });

    input.addEventListener('compositionstart', () => {
      kbComposing = true;
    });
    input.addEventListener('compositionend', (ev) => {
      kbComposing = false;
      const text = typeof ev.data === 'string' && ev.data ? ev.data : input.value;
      input.value = '';
      if (!active || !text) return;
      for (const ch of text) {
        if (ch >= ' ' && ch <= '~') {
          const spec = applyVirtualModifiers(ch, { shift: stickyShift, ctrl: stickyCtrl });
          clearModifiers();
          onVirtualKey({ ...spec, repeat: false });
        }
      }
    });

    input.addEventListener('keydown', (ev) => {
      if (!active || kbComposing) return;
      const special = translateMobileInputKeydown(ev);
      if (!special) return;
      ev.preventDefault();
      if (ev.key === 'Backspace' || ev.key === 'Delete' || ev.key === 'Escape') {
        clearModifiers();
      }
      onVirtualKey({
        key: special.key,
        code: special.code,
        shiftKey: Boolean(special.shiftKey || stickyShift),
        ctrlKey: stickyCtrl,
        repeat: Boolean(ev.repeat),
      });
      if (special.key === 'Tab' || special.key === 'Enter') {
        clearModifiers();
      }
    });

    input.addEventListener('input', (ev) => {
      if (kbComposing || ev.isComposing) return;
      const text = input.value;
      input.value = '';
      if (!active || !text) return;
      for (const ch of text) {
        if (ch >= ' ' && ch <= '~') {
          const spec = applyVirtualModifiers(ch, { shift: stickyShift, ctrl: stickyCtrl });
          clearModifiers();
          onVirtualKey({ ...spec, repeat: false });
        }
      }
    });

    shiftBtn = makeKbButton(
      'mobile-mod-shift',
      '⇧',
      () => {
        stickyShift = !stickyShift;
        if (stickyShift) stickyCtrl = false;
        setPressed(shiftBtn, stickyShift);
        setPressed(ctrlBtn, stickyCtrl);
      },
      'is-mod',
    );
    setPressed(shiftBtn, false);

    ctrlBtn = makeKbButton(
      'mobile-mod-ctrl',
      '^',
      () => {
        stickyCtrl = !stickyCtrl;
        if (stickyCtrl) stickyShift = false;
        setPressed(shiftBtn, stickyShift);
        setPressed(ctrlBtn, stickyCtrl);
      },
      'is-mod',
    );
    setPressed(ctrlBtn, false);

    tabBtn = makeKbButton('mobile-key-tab', 'Tab', () => {
      const shift = stickyShift;
      const ctrl = stickyCtrl;
      clearModifiers();
      onVirtualKey({ key: 'Tab', code: 'Tab', shiftKey: shift, ctrlKey: ctrl, repeat: false });
    });

    enterBtn = makeKbButton('mobile-key-enter', '⏎', () => {
      const shift = stickyShift;
      const ctrl = stickyCtrl;
      clearModifiers();
      onVirtualKey({ key: 'Enter', code: 'Enter', shiftKey: shift, ctrlKey: ctrl, repeat: false });
    });

    escBtn = makeKbButton('mobile-key-esc', 'Esc', () => {
      clearModifiers();
      onVirtualKey({ key: 'Escape', code: 'Escape', repeat: false });
    });

    const keys = doc.createElement('div');
    keys.className = 'mobile-kb-keys';
    keys.append(shiftBtn, ctrlBtn, tabBtn, enterBtn, escBtn);
    bar.appendChild(keys);
    updateKbPlaceholder();
  }

  function renderActionBar() {
    const bar = els.mobileActionBar;
    if (!bar) return;
    const { context, actions } = buildMobileActionContext(currentSnapshot, {
      lang: currentLang,
      localOverlayOpen: currentLocalOverlay,
      localQuestion: currentLocalQuestion,
    });
    const sig = `${context}|${currentLang}|${actions.map((a) => `${a.id}:${a.label}:${a.highlight ? 1 : 0}`).join(',')}`;
    if (sig === lastActionSig) return;
    lastActionSig = sig;
    bar.dataset.context = context;
    bar.textContent = '';

    for (const item of actions) {
      const btn = doc.createElement('button');
      btn.type = 'button';
      btn.className = item.highlight ? 'mobile-action-btn is-highlight' : 'mobile-action-btn';
      btn.dataset.actionId = item.id;

      const badge = doc.createElement('span');
      badge.className = 'mobile-action-key';
      badge.textContent = item.badge;

      const label = doc.createElement('span');
      label.className = 'mobile-action-label';
      label.textContent = item.label;

      btn.append(badge, label);
      btn.addEventListener('pointerdown', (ev) => ev.preventDefault());
      btn.addEventListener('click', () => {
        if (!active) return;
        if (item.localAction) {
          onLocalAction(item.localAction);
        } else if (item.spec) {
          const mods = stickyShift || stickyCtrl ? { shift: stickyShift, ctrl: stickyCtrl } : null;
          if (mods) {
            const spec = applyVirtualModifiers(item.spec.key, mods);
            clearModifiers();
            onVirtualKey({
              key: item.spec.key.length === 1 ? spec.key : item.spec.key,
              code: item.spec.key.length === 1 ? spec.code : item.spec.code,
              shiftKey: item.spec.key.length === 1 ? spec.shiftKey : mods.shift || Boolean(item.spec.shiftKey),
              ctrlKey: mods.ctrl || Boolean(item.spec.ctrlKey),
              repeat: false,
            });
          } else {
            onVirtualKey({ ...item.spec, repeat: false });
          }
        }
      });
      bar.appendChild(btn);
    }
  }

  function renderDpadLabels() {
    const ko = isKorean(currentLang);
    if (dockSwapBtn) {
      const dockLabel = currentDock === 'right'
        ? ko ? '왼쪽으로 이동' : 'Dock left'
        : ko ? '오른쪽으로 이동' : 'Dock right';
      dockSwapBtn.setAttribute('aria-label', dockLabel);
      dockSwapBtn.title = dockLabel;
    }
    if (minBtn) {
      const minLabel = ko ? '방향패드 접기' : 'Minimize pad';
      minBtn.setAttribute('aria-label', minLabel);
      minBtn.title = minLabel;
    }
    if (els.mobileDpadMin) {
      const expLabel = ko ? '방향패드 펼치기' : 'Expand pad';
      els.mobileDpadMin.setAttribute('aria-label', expLabel);
      els.mobileDpadMin.title = expLabel;
    }
    for (const [digit, entry] of dpadCells) {
      if (currentSpatial) {
        entry.glyph.textContent = entry.cell.glyph;
        entry.sub.textContent = digit;
        entry.sub.hidden = false;
        const label = ko ? entry.cell.labelKo : entry.cell.labelEn;
        entry.btn.setAttribute('aria-label', label);
        entry.btn.title = label;
      } else {
        const mapped = MODAL_DPAD_MAP[digit];
        entry.glyph.textContent = mapped.glyph;
        entry.sub.textContent = '';
        entry.sub.hidden = true;
        const label = ko ? mapped.labelKo : mapped.labelEn;
        entry.btn.setAttribute('aria-label', label);
        entry.btn.title = label;
      }
    }
    if (shiftBtn) {
      shiftBtn.setAttribute('aria-label', 'Shift');
      shiftBtn.title = 'Shift';
    }
    if (ctrlBtn) {
      ctrlBtn.setAttribute('aria-label', 'Ctrl');
      ctrlBtn.title = 'Ctrl';
    }
    if (tabBtn) {
      tabBtn.setAttribute('aria-label', 'Tab');
      tabBtn.title = 'Tab';
    }
    if (enterBtn) {
      enterBtn.setAttribute('aria-label', 'Enter');
      enterBtn.title = 'Enter';
    }
    if (escBtn) {
      escBtn.setAttribute('aria-label', 'Escape');
      escBtn.title = 'Escape';
    }
  }

  function syncToggleButtons(canToggle, isActive, lang) {
    const ko = isKorean(lang);
    const label = ko ? '패드' : 'Pad';
    const tip = isActive
      ? ko ? '모바일 터치 패드 숨기기' : 'Hide mobile touch pad'
      : ko ? '모바일 터치 패드 표시' : 'Show mobile touch pad';
    for (const btn of [els.btnMobilePad, els.btnStripMobilePad]) {
      if (!btn) continue;
      btn.hidden = !canToggle;
      btn.textContent = label;
      btn.setAttribute('aria-label', tip);
      btn.setAttribute('aria-pressed', isActive ? 'true' : 'false');
      btn.title = tip;
      btn.classList?.toggle('is-active', isActive);
    }
  }

  if (els.mobileDpad) buildDpad();
  if (els.mobileKbBar && els.mobileKbInput) buildKbBar();

  const onWindowBlur = () => stopRepeat();
  const onVisibilityChange = () => {
    if (doc.hidden) stopRepeat();
  };
  win.addEventListener?.('blur', onWindowBlur);
  doc.addEventListener?.('visibilitychange', onVisibilityChange);

  return {
    update(state) {
      const {
        prefs,
        role,
        lang,
        snapshot,
        localOverlayOpen = false,
        localQuestion = null,
        framed = false,
        accessEnded = false,
      } = state;
      const envIsMobile = detectMobileEnvironment(win, doc);
      const canToggle = canSendCommand(role) && !framed && !accessEnded;
      const nextActive = isMobileControlsActive(prefs, role, { envIsMobile, framed, accessEnded });

      currentLang = lang;
      currentSnapshot = snapshot;
      currentLocalOverlay = Boolean(localOverlayOpen);
      currentLocalQuestion = localQuestion;
      currentDock = normalizeMobileDock(prefs?.mobile_dock);
      currentMinimized = Boolean(prefs?.mobile_minimized);
      currentSpatial = isDpadSpatialMode(snapshot, currentLocalOverlay);

      syncToggleButtons(canToggle, nextActive, lang);

      if (!nextActive && active) {
        stopRepeat();
        clearModifiers();
      }
      active = nextActive;

      if (els.appShell) {
        els.appShell.dataset.mobileControls = active ? 'on' : 'off';
        els.appShell.dataset.mobileDock = currentDock;
        els.appShell.classList?.toggle('has-mobile-controls', active);
      }

      if (els.mobileDock) {
        els.mobileDock.hidden = !active;
      }
      // Trade rows and their prices occupy the full width. Its dock
      // carries the cursor keys while the sheet provides left and right.
      const trade = snapshot?.mode === 'community' && snapshot.trade && !localOverlayOpen;
      if (trade && activeDpadBtn) stopRepeat();
      if (els.mobileDpad) {
        els.mobileDpad.hidden = !active || currentMinimized || Boolean(trade);
        els.mobileDpad.dataset.dock = currentDock;
        els.mobileDpad.dataset.mode = currentSpatial ? 'spatial' : 'modal';
      }
      if (els.mobileDpadMin) {
        els.mobileDpadMin.hidden = !active || !currentMinimized || Boolean(trade);
        els.mobileDpadMin.dataset.dock = currentDock;
      }

      if (!active) return;

      renderActionBar();
      renderDpadLabels();
      updateKbPlaceholder();
    },
    toggleMode(prefs) {
      const envIsMobile = detectMobileEnvironment(win, doc);
      const next = nextMobileControlsMode(prefs?.mobile_controls, envIsMobile);
      onPrefsChange({ mobile_controls: next });
    },
    stopRepeat,
    isExternalInputFocused: () => isExternalInputFocused(doc, els.mobileKbInput),
  };
}
