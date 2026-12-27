/**
 * DOM panel renderers for the Cataclysm: Bright Nights-style web client:
 * collapsible utility strip, transient viewport footer, BN right sidebar
 * (`labels` / `compact` / `classic` / `narrow`), ListPanel, xterm-256 Screen,
 * save slot picker, Help, Esc Pause Menu, Message Log, Action Menu, Lesson,
 * and top-priority Question modal.
 *
 * Security invariants:
 * - Uses textContent everywhere (never innerHTML with game/mod data).
 * - Zero inline styles and zero element.style.* writes (strict CSP style-src 'self').
 * - Zero <form> creation; all modal/log rows strictly bounded.
 */

import {
  canSendCommand,
  classifyNeed,
  cleanObjectiveLine,
  formatShortcut,
  isKorean,
  isRedundantVitalsNotice,
  isTuiKeybindLine,
  LOCALES,
  MAX_EDIT_CHARS,
  normalizeLocale,
  plainLine,
  prepareScreenModal,
  redactApproxClockSpans,
  redactApproxClockText,
  refusalText,
  TILESETS,
  utf8ByteLength,
  ZOOMS,
} from './protocol.js';

export const MAX_MODAL_DOM_ROWS = 512;
export const MAX_LOG_DOM_ROWS = 200;

const SIDEBAR_STYLE_IDS = Object.freeze(['labels', 'compact', 'classic', 'narrow']);

/**
 * @param {string} lang
 * @param {string} ko
 * @param {string} en
 * @returns {string}
 */
function tr(lang, ko, en) {
  return isKorean(lang) ? ko : en;
}

/**
 * @param {string} tag
 * @param {string} [className]
 * @param {string} [text]
 */
function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

/**
 * @param {unknown} raw
 * @returns {'labels' | 'compact' | 'classic' | 'narrow'}
 */
function coerceSidebarStyle(raw) {
  return SIDEBAR_STYLE_IDS.includes(/** @type {any} */ (raw))
    ? /** @type {'labels' | 'compact' | 'classic' | 'narrow'} */ (raw)
    : 'labels';
}

/**
 * @param {'labels' | 'compact' | 'classic' | 'narrow'} id
 * @param {string} lang
 * @returns {string}
 */
function sidebarStyleLabel(id, lang) {
  switch (id) {
    case 'compact':
      return tr(lang, '압축 (compact)', 'Compact');
    case 'classic':
      return tr(lang, '클래식 (classic)', 'Classic');
    case 'narrow':
      return tr(lang, '좁게 (narrow)', 'Narrow');
    default:
      return tr(lang, '라벨 (labels)', 'Labels');
  }
}

/**
 * @param {unknown} tone
 * @returns {'plain' | 'good' | 'warn' | 'danger' | 'muted'}
 */
function safeTone(tone) {
  switch (tone) {
    case 'good':
    case 'warn':
    case 'danger':
    case 'muted':
      return tone;
    default:
      return 'plain';
  }
}

/**
 * Maps a BN/snapshot Tone to a BN 16-color foreground class.
 * @param {unknown} tone
 * @returns {string}
 */
function toneFgClass(tone) {
  return `bn-tone-${safeTone(tone)}`;
}

/**
 * Returns a discrete BN-style character bar (`|`, `:`, `.`) plus CSS color class.
 * @param {number} value
 * @param {number} max
 * @param {number} [width=5]
 * @returns {{ text: string, cls: string, pct: number }}
 */
function makeAsciiBar(value, max, width = 5) {
  const safeMax = Math.max(1, Number.isFinite(max) && max > 0 ? max : 1);
  const safeVal = Math.max(0, Math.min(safeMax, Number.isFinite(value) ? value : 0));
  const pct = Math.round((safeVal / safeMax) * 100);
  const filled = safeVal === 0 ? 0 : Math.max(1, Math.min(width, Math.round((safeVal / safeMax) * width)));
  const fillChar = pct >= 60 ? '|' : pct >= 25 ? ':' : '.';
  const emptyChar = ' ';
  const cls =
    pct >= 80
      ? 'bn-fg-lgreen'
      : pct >= 60
        ? 'bn-fg-green'
        : pct >= 35
          ? 'bn-fg-yellow'
          : pct > 0
            ? 'bn-fg-red'
            : 'bn-fg-dgray';
  return {
    text: `${fillChar.repeat(filled)}${emptyChar.repeat(Math.max(0, width - filled))}`,
    cls,
    pct,
  };
}

/**
 * Appends a BN discrete character bar element `[|||||]` (or bare `|||||`).
 * @param {number} value
 * @param {number} max
 * @param {number} [width=5]
 * @param {boolean} [bracketed=false]
 */
function renderBar(value, max, width = 5, bracketed = false) {
  const info = makeAsciiBar(value, max, width);
  const span = el('span', `bn-bar ${info.cls}`, bracketed ? `[${info.text}]` : info.text);
  return { node: span, pct: info.pct };
}

/**
 * Formats Pace enum from view/snapshot.rs.
 * @param {any} pace
 * @param {string} lang
 * @returns {string}
 */
function formatPace(pace, lang) {
  if (!pace || typeof pace !== 'object') return '';
  switch (pace.by) {
    case 'running':
      return `${tr(lang, '달리기', 'Run')} ${pace.speed}`;
    case 'walking':
      return `${tr(lang, '걷기', 'Walk')} ${pace.speed}`;
    case 'passenger':
      return pace.speed
        ? `${tr(lang, '동승', 'Pass')} ${pace.speed > 0 ? `+${pace.speed}` : pace.speed}`
        : tr(lang, '동승', 'Pass');
    case 'driving': {
      const engine = pace.engine ? tr(lang, '시동', 'ON') : tr(lang, '정지', 'OFF');
      const spd = pace.speed > 0 ? `+${pace.speed}` : `${pace.speed}`;
      return `${tr(lang, '운전', 'Drive')} ${spd} ${engine}`;
    }
    default:
      return '';
  }
}

/**
 * @param {number} morale
 * @returns {{ face: string, cls: string }}
 */
function moraleSmiley(morale) {
  if (morale >= 40) return { face: ':D', cls: 'bn-fg-lgreen' };
  if (morale >= 10) return { face: ':)', cls: 'bn-fg-green' };
  if (morale > -10) return { face: ':|', cls: 'bn-fg-gray' };
  if (morale > -40) return { face: ':(', cls: 'bn-fg-yellow' };
  return { face: 'D:', cls: 'bn-fg-red' };
}

/**
 * @param {number} dx
 * @param {number} dy
 * @returns {string}
 */
function compassArrow(dx, dy) {
  if (dx === 0 && dy === 0) return '·';
  const sx = dx > 0 ? 1 : dx < 0 ? -1 : 0;
  const sy = dy > 0 ? 1 : dy < 0 ? -1 : 0;
  const table = [
    ['↖', '↑', '↗'],
    ['←', '·', '→'],
    ['↙', '↓', '↘'],
  ];
  return table[sy + 1][sx + 1];
}

/**
 * @param {string} id
 * @param {string} fallback
 * @param {string} lang
 * @param {boolean} compact
 * @returns {string}
 */
function shortLimbLabel(id, fallback, lang, compact) {
  if (isKorean(lang)) {
    switch (id) {
      case 'head': return '머리';
      case 'torso': return '몸통';
      case 'arm_l': return '왼팔';
      case 'arm_r': return '오른팔';
      case 'leg_l': return '왼다리';
      case 'leg_r': return '오른다리';
      default: return fallback || id;
    }
  }
  switch (id) {
    case 'head': return 'HEAD';
    case 'torso': return compact ? 'TORS' : 'TORSO';
    case 'arm_l': return compact ? 'L.A' : 'L ARM';
    case 'arm_r': return compact ? 'R.A' : 'R ARM';
    case 'leg_l': return compact ? 'L.L' : 'L LEG';
    case 'leg_r': return compact ? 'R.L' : 'R LEG';
    default: return (fallback || id).toUpperCase();
  }
}

/**
 * @param {string} season
 * @param {string} lang
 * @returns {string}
 */
function seasonLabel(season, lang) {
  switch (season) {
    case 'spring': return tr(lang, '봄', 'Spring');
    case 'summer': return tr(lang, '여름', 'Summer');
    case 'autumn': return tr(lang, '가을', 'Autumn');
    case 'winter': return tr(lang, '겨울', 'Winter');
    default: return '';
  }
}

/**
 * Formats qualitative need label without raw kcal/number clutter in text.
 * @param {'hunger' | 'thirst' | 'fatigue'} kind
 * @param {number} value
 * @param {string} lang
 * @param {number | undefined} healthyKcal
 * @returns {{ text: string, level: 'ok' | 'warn' | 'danger', tooltip: string }}
 */
function qualitativeLegacyNeed(kind, value, lang, healthyKcal) {
  const info = classifyNeed(kind, value, lang, healthyKcal);
  let label = info.status;
  if (!label) {
    if (kind === 'hunger') label = tr(lang, '포만', 'Full');
    else if (kind === 'thirst') label = tr(lang, '수분 충분', 'Hydrated');
    else label = tr(lang, '양호', 'Rested');
  }
  return {
    text: label,
    level: info.level,
    tooltip: info.text,
  };
}

/**
 * Renders a Screen Line (array of xterm-256 Spans) using static CSS classes
 * (zero element.style.* mutations under strict CSP style-src 'self').
 * @param {Array<{ text: string, fg?: number, bg?: number }>} line
 * @param {boolean} [approxActive=false]
 * @returns {DocumentFragment}
 */
function renderSpans(line, approxActive = false) {
  const frag = document.createDocumentFragment();
  if (!Array.isArray(line)) return frag;
  const spans = redactApproxClockSpans(line, approxActive);
  for (const span of spans) {
    const node = document.createElement('span');
    node.textContent = span?.text ?? '';
    const classes = [];
    if (typeof span?.fg === 'number' && Number.isInteger(span.fg) && span.fg >= 0 && span.fg <= 255) {
      classes.push(`xt-fg-${span.fg}`);
    }
    if (typeof span?.bg === 'number' && Number.isInteger(span.bg) && span.bg >= 0 && span.bg <= 255) {
      classes.push(`xt-bg-${span.bg}`);
    }
    if (classes.length > 0) {
      node.className = classes.join(' ');
    }
    frag.appendChild(node);
  }
  return frag;
}

/**
 * Returns a bounded window of rows centered around selectedIndex so huge lists
 * cannot flood modal DOM construction.
 * @template T
 * @param {T[]} rows
 * @param {number} selectedIndex
 * @param {number} [maxRows=MAX_MODAL_DOM_ROWS]
 * @returns {T[]}
 */
export function windowedSlice(rows, selectedIndex, maxRows = MAX_MODAL_DOM_ROWS) {
  if (!Array.isArray(rows) || rows.length <= maxRows) {
    return Array.isArray(rows) ? rows : [];
  }
  const anchor = selectedIndex >= 0 ? selectedIndex : 0;
  const half = Math.floor(maxRows / 2);
  const start = Math.max(0, Math.min(rows.length - maxRows, anchor - half));
  return rows.slice(start, start + maxRows);
}

/**
 * Populates a tileset <select> cleanly.
 * @param {HTMLSelectElement} select
 * @param {string[]} tilesets
 * @param {string} active
 */
export function syncTilesetOptions(select, tilesets, active) {
  if (!select) return;
  const list = Array.isArray(tilesets) && tilesets.length > 0 ? tilesets : TILESETS;
  const needsRebuild =
    select.options.length !== list.length ||
    list.some((name, i) => select.options[i]?.value !== name);
  if (needsRebuild) {
    select.textContent = '';
    for (const name of list) {
      const opt = document.createElement('option');
      opt.value = name;
      opt.textContent = name === 'HitButton_iso' ? 'HitButton_iso (ISO)' : name;
      select.appendChild(opt);
    }
  }
  if (active && select.value !== active) {
    select.value = active;
  }
}

/**
 * Populates a language <select> with all 13 BN locales, marking English fallbacks.
 * @param {HTMLSelectElement} select
 * @param {Array<{ id: string, name: string, available?: boolean }>} locales
 * @param {string} active
 */
export function syncLocaleOptions(select, locales, active) {
  if (!select) return;
  const list = Array.isArray(locales) && locales.length > 0 ? locales : LOCALES;
  const labelFor = (entry) =>
    entry.available === false ? `${entry.name} (EN)` : entry.name;
  const needsRebuild =
    select.options.length !== list.length ||
    list.some((entry, i) => {
      const value = normalizeLocale(entry.id) ?? entry.id;
      return (
        select.options[i]?.value !== value ||
        select.options[i]?.textContent !== labelFor(entry)
      );
    });
  if (needsRebuild) {
    select.textContent = '';
    for (const entry of list) {
      const value = normalizeLocale(entry.id) ?? entry.id;
      const opt = document.createElement('option');
      opt.value = value;
      opt.textContent = labelFor(entry);
      select.appendChild(opt);
    }
  }
  const value = normalizeLocale(active) ?? 'ko';
  if (select.value !== value) {
    select.value = value;
  }
}

/**
 * Syncs a generic <select> with `{ value, label }` options.
 * @param {HTMLSelectElement} select
 * @param {Array<{ value: string, label: string }>} options
 * @param {string} active
 */
function syncChoiceOptions(select, options, active) {
  const needsRebuild =
    select.options.length !== options.length ||
    options.some(
      (opt, i) =>
        select.options[i]?.value !== opt.value ||
        select.options[i]?.textContent !== opt.label,
    );
  if (needsRebuild) {
    select.textContent = '';
    for (const item of options) {
      const opt = document.createElement('option');
      opt.value = item.value;
      opt.textContent = item.label;
      select.appendChild(opt);
    }
  }
  if (select.value !== active) {
    select.value = active;
  }
}

/**
 * Updates the top-right corner chip, collapsible 1-line utility strip, and
 * transient floating viewport footer (hidden when idle on player map).
 * @param {Record<string, HTMLElement | null | undefined>} els
 * @param {{
 *   snapshot: any,
 *   role: 'player' | 'watch',
 *   prefs: any,
 *   tilesets: string[],
 *   locales: Array<{ id: string, name: string, available?: boolean }>,
 *   lastRefused: string | null,
 *   connected: boolean,
 *   tilesetLoading?: boolean,
 *   tilesetError: string | null,
 *   gateway?: boolean,
 *   roomId?: string | null,
 *   showLobby?: boolean,
 *   showLogout?: boolean,
 * }} state
 * @param {{
 *   onWalk?: () => void,
 *   onStop?: () => void,
 *   onToggleUtilityBar?: () => void,
 *   onOpenMenu?: () => void,
 *   onOpenHelp?: () => void,
 *   onLobby?: () => void,
 *   onLogout?: () => void,
 * }} [handlers={}]
 */
export function renderUtilityBar(els, state, handlers = {}) {
  const { snapshot, role, prefs, tilesets, locales, lastRefused } = state;
  const lang = prefs?.language ?? 'ko';
  const canMutate = canSendCommand(role);
  const showStrip = Boolean(prefs?.show_utility_bar);
  const sidebarStyle = coerceSidebarStyle(prefs?.sidebar_style);

  if (els.appShell) {
    els.appShell.classList.toggle('is-watch', !canMutate);
    els.appShell.dataset.sidebarStyle = sidebarStyle;
  }

  if (els.roleBadge) {
    els.roleBadge.textContent =
      role === 'watch' ? tr(lang, '관전', 'WATCH') : tr(lang, '플레이', 'PLAYER');
    els.roleBadge.className = `badge ${role === 'watch' ? 'badge-watch' : 'badge-player'}`;
  }

  const showLobby =
    state.showLobby !== undefined
      ? Boolean(state.showLobby)
      : state.roomId !== undefined && state.gateway !== undefined
        ? state.roomId !== null && !state.gateway
        : undefined;
  const showLogout =
    state.showLogout !== undefined
      ? Boolean(state.showLogout)
      : state.gateway !== undefined
        ? Boolean(state.gateway)
        : undefined;

  if (els.btnLobby) {
    els.btnLobby.textContent = tr(lang, '로비', 'Lobby');
    els.btnLobby.title = tr(lang, '로비로 이동', 'Return to lobby');
    if (showLobby !== undefined) {
      els.btnLobby.hidden = !showLobby;
    }
    if (handlers.onLobby) els.btnLobby.onclick = handlers.onLobby;
  }
  if (els.btnLogout) {
    els.btnLogout.textContent = tr(lang, '로그아웃', 'Logout');
    els.btnLogout.title = tr(lang, '로그아웃', 'Sign out');
    if (showLogout !== undefined) {
      els.btnLogout.hidden = !showLogout;
    }
    if (handlers.onLogout) els.btnLogout.onclick = handlers.onLogout;
  }

  if (els.utilityToggle) {
    els.utilityToggle.setAttribute('aria-expanded', showStrip ? 'true' : 'false');
    els.utilityToggle.title = tr(lang, '도구 모음 열기/닫기', 'Toggle toolbar');
    if (handlers.onToggleUtilityBar) {
      els.utilityToggle.onclick = handlers.onToggleUtilityBar;
    }
  }

  if (els.utilityStrip) {
    els.utilityStrip.hidden = !showStrip;
  }
  if (els.tilesetSelect) {
    syncTilesetOptions(/** @type {HTMLSelectElement} */ (els.tilesetSelect), tilesets, prefs?.tileset);
    els.tilesetSelect.title = tr(lang, '타일셋 (F6)', 'Tileset (F6)');
  }
  if (els.langSelect) {
    syncLocaleOptions(/** @type {HTMLSelectElement} */ (els.langSelect), locales, lang);
    els.langSelect.title = tr(lang, '언어 (F2)', 'Language (F2)');
  }
  if (els.zoomOut) els.zoomOut.title = tr(lang, '축소', 'Zoom out');
  if (els.zoomIn) els.zoomIn.title = tr(lang, '확대', 'Zoom in');
  if (els.zoomValue) els.zoomValue.textContent = `${ZOOMS[prefs?.zoom] ?? 48}px`;
  if (els.cameraToggle) {
    els.cameraToggle.title = tr(lang, '카메라 모드 (F5)', 'Camera mode (F5)');
    els.cameraToggle.textContent = prefs?.fixed_camera
      ? tr(lang, '고정 (F5)', 'Fixed (F5)')
      : tr(lang, '추적 (F5)', 'Follow (F5)');
  }
  if (els.cameraCenter) {
    els.cameraCenter.title = tr(lang, '카메라 중앙 (Home)', 'Center camera (Home)');
    els.cameraCenter.textContent = tr(lang, '중앙', 'Center');
  }
  if (els.volumeControl) els.volumeControl.title = tr(lang, '음량', 'Volume');
  if (els.volumeIcon) els.volumeIcon.textContent = (prefs?.volume ?? 0) > 0 ? '♪' : '✕';
  if (els.volumeSlider && /** @type {HTMLInputElement} */ (els.volumeSlider).value !== String(prefs?.volume ?? 50)) {
    /** @type {HTMLInputElement} */ (els.volumeSlider).value = String(prefs?.volume ?? 50);
  }
  if (els.btnStripHelp) {
    els.btnStripHelp.textContent = '?';
    els.btnStripHelp.title = tr(lang, '도움말 (?)', 'Help (?)');
    if (handlers.onOpenHelp) els.btnStripHelp.onclick = handlers.onOpenHelp;
  }
  if (els.btnStripMenu) {
    els.btnStripMenu.textContent = 'Esc';
    els.btnStripMenu.title = tr(lang, '메뉴 (Esc)', 'Menu (Esc)');
    if (handlers.onOpenMenu) els.btnStripMenu.onclick = handlers.onOpenMenu;
  }
  if (els.hudSeed) {
    const seed = snapshot?.hud?.seed;
    els.hudSeed.textContent = seed != null ? `${tr(lang, '시드', 'SEED')} ${seed}` : '';
  }
  if (els.viewportPane) {
    els.viewportPane.setAttribute('aria-label', tr(lang, '게임 화면', 'Game viewport'));
  }

  // Transient viewport footer (hidden when idle in player mode)
  const hud = snapshot?.hud;
  const approxActive = Boolean(hud?.approx_clock && !hud?.clock);
  const refusedCode = snapshot?.status?.refused ?? lastRefused;
  const rawNotice = plainLine(snapshot?.screen?.notice).trim();
  const noticeLine =
    isTuiKeybindLine(rawNotice) || isRedundantVitalsNotice(rawNotice)
      ? ''
      : redactApproxClockText(rawNotice, approxActive);

  let statusText = '';
  if (!snapshot) {
    statusText = state.connected
      ? tr(lang, '게임 상태를 불러오는 중…', 'Waiting for snapshot…')
      : tr(lang, '연결 대기 중…', 'Connecting…');
  } else if (state.tilesetError) {
    statusText = state.tilesetError;
  } else if (state.tilesetLoading) {
    statusText = tr(lang, '타일셋 로딩 중…', 'Loading tileset…');
  } else if (refusedCode) {
    statusText = refusalText(refusedCode, lang);
  } else if (snapshot.editing) {
    statusText = tr(lang, '입력 중 · Enter 완료 · Esc 취소', 'Editing · Enter submit · Esc cancel');
  } else if (noticeLine && hud?.reported) {
    statusText = noticeLine;
  } else if (role === 'watch') {
    statusText = tr(
      lang,
      '관전 모드 (읽기 전용)',
      'Watch mode (read-only)',
    );
  }

  const route = snapshot?.status?.route;
  const hasRoute = Boolean(route && Array.isArray(route.steps));

  if (els.noticeText) {
    els.noticeText.textContent = statusText;
    els.noticeText.className = `notice-text${refusedCode || state.tilesetError ? ' is-refused' : ''}`;
  }

  if (els.routeBar) {
    if (hasRoute) {
      els.routeBar.hidden = false;
      const target = route.target ?? { x: 0, y: 0 };
      if (els.routeText) {
        els.routeText.textContent = `${tr(lang, '목표', 'To')} (${target.x},${target.y}) · ${route.steps.length}`;
      }
      if (els.btnWalk) {
        els.btnWalk.hidden = Boolean(route.moving);
        els.btnWalk.disabled = !canMutate;
        els.btnWalk.textContent = tr(lang, '이동 시작', 'Walk');
        els.btnWalk.onclick = handlers.onWalk ?? null;
      }
      if (els.btnStop) {
        els.btnStop.disabled = !canMutate;
        els.btnStop.textContent = tr(lang, 'Esc 중지', 'Stop');
        els.btnStop.onclick = handlers.onStop ?? null;
      }
    } else {
      els.routeBar.hidden = true;
    }
  }

  if (els.viewportFooter) {
    els.viewportFooter.hidden = !statusText && !hasRoute;
  }
}

export const renderHud = renderUtilityBar;

/**
 * Returns true when an objective string only repeats the sidebar place/coords/pace.
 * @param {string} line
 * @param {string} placeLabel
 * @param {string} zoneLabel
 * @returns {boolean}
 */
function isRedundantObjectiveLine(line, placeLabel, zoneLabel) {
  const norm = (s) => String(s ?? '').replace(/\s+/g, ' ').trim();
  let rest = norm(line);
  if (!rest) return true;
  for (const token of [placeLabel, zoneLabel]) {
    const clean = norm(token);
    if (clean) {
      rest = norm(rest.split(clean).join(' '));
    }
  }
  rest = rest
    .replace(/\(\s*-?\d+\s*,\s*-?\d+\s*\)/g, ' ')
    .replace(/\bZ[+-]?\d+\b/gi, ' ')
    .replace(/\b(?:walking|running|walk|run|passenger|driving|drive)\b(?:\s+[+-]?\d+)?/gi, ' ')
    .replace(/(?:걷기|달리기|동승 중|동승|운전)(?:\s+[+-]?\d+)?/g, ' ')
    .replace(/[\s·\-:|/]+/g, '');
  return rest.length === 0;
}

/**
 * Renders the Cataclysm: BN right sidebar stack (`labels`/`compact`/`classic`/`narrow`).
 * Gracefully handles both current Snapshot payloads and additive P1 BN fields.
 * @param {Record<string, HTMLElement | null | undefined>} els
 * @param {{
 *   snapshot: any,
 *   role: 'player' | 'watch',
 *   prefs?: any,
 *   lang?: string,
 *   logs?: Array<{ kind?: string, tone?: string, count?: number, text: string }>,
 *   inspectState?: { x: number, y: number, text: string } | null,
 *   inspect?: { x: number, y: number, text: string } | null,
 *   tilesetLoading?: boolean,
 *   tilesetError?: string | null,
 * }} state
 * @param {{
 *   onOpenLog?: () => void,
 *   onCycleSidebarStyle?: () => void,
 * }} [handlers={}]
 */
export function renderSidebar(els, state, handlers = {}) {
  const { snapshot, prefs } = state;
  const lang = prefs?.language ?? state.lang ?? 'ko';
  const sidebarStyle = coerceSidebarStyle(prefs?.sidebar_style);
  const compact = sidebarStyle === 'compact' || sidebarStyle === 'narrow';
  const inspect = state.inspectState ?? state.inspect ?? null;
  const hud = snapshot?.hud;
  const approxActive = Boolean(hud?.approx_clock && !hud?.clock);

  if (els.appShell) {
    els.appShell.dataset.sidebarStyle = sidebarStyle;
  }

  // 1) Mini-overmap + Place / Z-level / Coords
  const placeLabel =
    hud?.place?.label ||
    hud?.place?.zone ||
    snapshot?.scene?.zone ||
    tr(lang, '생존', 'SURVIVAL');
  const zoneLabel = hud?.place?.zone || snapshot?.scene?.zone || '';

  if (els.bnOvermap) {
    const om = snapshot?.overmap_mini;
    if (om && Array.isArray(om.tiles) && om.tiles.length > 0) {
      const cols = [3, 5, 7, 9].includes(om.width) ? om.width : 5;
      const visibleCount = om.tiles.filter((t) => t.mapped !== false || t.here || t.target).length;
      const sparse = visibleCount <= 1;
      els.bnOvermap.hidden = false;
      els.bnOvermap.className = `bn-overmap om-cols-${cols}${sparse ? ' om-sparse' : ''}`;
      els.bnOvermap.textContent = '';
      for (const tile of om.tiles) {
        const cls = ['om-cell'];
        if (tile.here) cls.push('om-here');
        else if (tile.target) cls.push('om-target');
        else if (tile.mapped === false) cls.push('om-unmapped');
        else cls.push(toneFgClass(tile.tone));
        const cell = el('span', cls.join(' '), tile.mapped === false && !tile.here ? ' ' : (tile.glyph ?? ' '));
        if (tile.label) {
          cell.title = redactApproxClockText(String(tile.label), approxActive);
        }
        els.bnOvermap.appendChild(cell);
      }
    } else {
      els.bnOvermap.hidden = true;
      els.bnOvermap.textContent = '';
    }
  }

  if (els.bnPlace) {
    els.bnPlace.textContent = placeLabel;
    els.bnPlace.title = tr(lang, '클릭 또는 } 키로 사이드바 스타일 전환', 'Click or press } to cycle sidebar style');
    els.bnPlace.onclick = handlers.onCycleSidebarStyle ?? null;
  }
  if (els.bnCoords) {
    if (hud?.place) {
      els.bnCoords.textContent = `${hud.place.x},${hud.place.y} Z${hud.place.z}`;
    } else if (snapshot?.scene?.player?.at) {
      const p = snapshot.scene.player.at;
      els.bnCoords.textContent = `${p.x},${p.y} Z${snapshot.scene.floor ?? 0}`;
    } else {
      els.bnCoords.textContent = '';
    }
  }

  // 2) 6-limb HP bars (graceful fallback to health / worst_limb)
  if (els.bnLimbs) {
    els.bnLimbs.textContent = '';
    const limbs = Array.isArray(hud?.limbs) ? hud.limbs : [];
    if (limbs.length > 0) {
      for (const limb of limbs) {
        const row = el('div', 'limb-row');
        const hp = Number.isFinite(limb.hp) ? limb.hp : 0;
        const maxHp = Math.max(1, Number.isFinite(limb.max_hp) ? limb.max_hp : 1);
        const pct = Math.round((hp / maxHp) * 100);
        const labelCls = `limb-label${pct <= 25 ? ' is-crit' : pct < 75 ? ' is-hurt' : ''}`;
        row.appendChild(el('span', labelCls, shortLimbLabel(limb.id, limb.label, lang, compact)));
        const bar = renderBar(hp, maxHp, compact ? 4 : 5, false);
        row.appendChild(bar.node);
        const flags = el('span', 'limb-flags');
        if (limb.bleeding) flags.appendChild(el('span', 'bn-fg-red', 'B'));
        if (limb.fractured) flags.appendChild(el('span', 'bn-fg-lred', 'F'));
        if (limb.infected) flags.appendChild(el('span', 'bn-fg-lmagenta', 'I'));
        else if (limb.bitten) flags.appendChild(el('span', 'bn-fg-lblue', '!'));
        if (limb.bandaged) flags.appendChild(el('span', 'bn-fg-lgreen', '+'));
        if (limb.disinfected) flags.appendChild(el('span', 'bn-fg-lcyan', 'd'));
        if (limb.thermal?.label) {
          flags.appendChild(el('span', toneFgClass(limb.thermal.tone), '°'));
        }
        if (flags.childNodes.length > 0) row.appendChild(flags);
        row.appendChild(el('span', 'limb-val', `${hp}`));
        const tipParts = [`${limb.label ?? limb.id}: ${hp}/${maxHp}`];
        if (limb.bleeding) tipParts.push(tr(lang, '출혈', 'Bleed'));
        if (limb.fractured) tipParts.push(tr(lang, '골절', 'Fractured'));
        if (limb.bitten) tipParts.push(tr(lang, '물림', 'Bitten'));
        if (limb.infected) tipParts.push(tr(lang, '감염', 'Infected'));
        if (limb.bandaged) tipParts.push(tr(lang, '붕대', 'Bandaged'));
        if (limb.disinfected) tipParts.push(tr(lang, '소독', 'Disinfected'));
        if (limb.thermal?.label) tipParts.push(limb.thermal.label);
        row.title = tipParts.join(' · ');
        els.bnLimbs.appendChild(row);
      }
    } else if (hud?.health) {
      const row = el('div', 'limb-row limb-fallback');
      const hpVal = Number.isFinite(hud.health.value) ? hud.health.value : 0;
      const hpMax = Math.max(1, Number.isFinite(hud.health.max) ? hud.health.max : 1);
      row.appendChild(el('span', 'limb-label', hud.vitals_only ? tr(lang, '급소', 'VITALS') : 'HP'));
      row.appendChild(renderBar(hpVal, hpMax, 10, true).node);
      row.appendChild(el('span', 'limb-val', `${hpVal}/${hpMax}`));
      els.bnLimbs.appendChild(row);
      if (hud.worst_limb) {
        const wRow = el('div', 'limb-row limb-fallback');
        wRow.appendChild(el('span', 'limb-label is-hurt', hud.worst_limb.label));
        wRow.appendChild(renderBar(hud.worst_limb.value, hud.worst_limb.max, 5, false).node);
        wRow.appendChild(el('span', 'limb-val', `${hud.worst_limb.value}/${hud.worst_limb.max}`));
        els.bnLimbs.appendChild(wRow);
      }
    }
  }

  // 3) Vitals & combat row
  if (els.bnVitals) {
    els.bnVitals.textContent = '';
    const grid = el('div', 'bn-kv-grid');
    const addKv = (k, v, cls = '', wide = false) => {
      const cell = el('div', `bn-kv${wide ? ' bn-kv-wide' : ''}`);
      cell.appendChild(el('span', 'bn-k', k));
      cell.appendChild(el('span', `bn-v ${cls}`.trim(), v));
      grid.appendChild(cell);
    };

    if (hud?.stamina) {
      const cell = el('div', 'bn-kv bn-kv-wide');
      cell.appendChild(el('span', 'bn-k', tr(lang, '지구', 'STA')));
      const bar = renderBar(hud.stamina.value, hud.stamina.max, compact ? 8 : 12, true);
      cell.appendChild(bar.node);
      cell.appendChild(el('span', 'bn-v bn-fg-gray', `${bar.pct}%`));
      grid.appendChild(cell);
    }
    if (hud?.power && hud.power.max > 0) {
      addKv(tr(lang, '전력', 'PWR'), `${hud.power.value}/${hud.power.max}J`, 'bn-fg-lcyan');
    }
    if (hud?.mana && hud.mana.max > 0) {
      addKv(tr(lang, '마나', 'MP'), `${hud.mana.value}/${hud.mana.max}`, 'bn-fg-lblue');
    }
    if (hud?.deaf) {
      addKv(tr(lang, '소리', 'SND'), tr(lang, '청각상실', 'DEAF'), 'bn-fg-red');
    } else if (typeof hud?.sound === 'number') {
      const sCls = hud.sound >= 40 ? 'bn-fg-red' : hud.sound >= 15 ? 'bn-fg-yellow' : '';
      addKv(tr(lang, '소리', 'SND'), `${hud.sound}`, sCls);
    }
    if (typeof hud?.focus === 'number') {
      const eff = typeof hud.effective_focus === 'number' ? hud.effective_focus : hud.focus;
      const fCls = eff < 50 ? 'bn-fg-yellow' : eff >= 100 ? 'bn-fg-lgreen' : '';
      addKv(tr(lang, '집중', 'FOC'), `${eff}`, fCls);
    }
    if (typeof hud?.pain === 'number') {
      const pCls = hud.pain >= 40 ? 'bn-fg-red' : hud.pain > 0 ? 'bn-fg-yellow' : 'bn-fg-gray';
      addKv(tr(lang, '통증', 'PAIN'), `${hud.pain}`, pCls);
    }
    const paceStr = formatPace(hud?.pace, lang);
    if (paceStr) {
      const pCls = hud?.pace?.by === 'running' ? 'bn-fg-yellow' : hud?.pace?.by === 'driving' ? 'bn-fg-lcyan' : '';
      addKv(tr(lang, '속도', 'SPD'), paceStr, pCls);
    }
    if (typeof hud?.move_cost === 'number') {
      addKv(tr(lang, '이동', 'MOV'), `${hud.move_cost}`, '');
    }
    if (hud?.safe_mode) {
      const sm = hud.safe_mode;
      const text = sm.enabled
        ? sm.ignored > 0 ? `ON(${sm.ignored})` : 'ON'
        : 'OFF';
      addKv('SAFE', text, sm.enabled ? 'bn-fg-lgreen' : 'bn-fg-red');
    }
    if (grid.childNodes.length > 0) {
      els.bnVitals.hidden = false;
      els.bnVitals.appendChild(grid);
    } else {
      els.bnVitals.hidden = true;
    }
  }

  // 4) Stats & Morale smiley
  if (els.bnStats) {
    els.bnStats.textContent = '';
    const st = hud?.stats;
    const hasMorale = typeof hud?.morale === 'number';
    if (st || hasMorale) {
      els.bnStats.hidden = false;
      const row = el('div', 'bn-stats-row');
      if (st) {
        const pairs = [
          [tr(lang, '근', 'Str'), st.strength, st.strength_base],
          [tr(lang, '민', 'Dex'), st.dexterity, st.dexterity_base],
          [tr(lang, '지', 'Int'), st.intelligence, st.intelligence_base],
          [tr(lang, '감', 'Per'), st.perception, st.perception_base],
        ];
        for (const [k, v, base] of pairs) {
          if (typeof v !== 'number') continue;
          const pair = el('span', 'stat-pair');
          pair.appendChild(el('span', 'bn-k', k));
          const cls =
            typeof base === 'number'
              ? v > base ? 'bn-fg-lgreen' : v < base ? 'bn-fg-red' : 'bn-fg-white'
              : 'bn-fg-white';
          pair.appendChild(el('span', cls, `${v}`));
          row.appendChild(pair);
        }
      }
      if (hasMorale) {
        const m = moraleSmiley(hud.morale);
        const mEl = el('span', m.cls, `${m.face} ${hud.morale >= 0 ? `+${hud.morale}` : hud.morale}`);
        mEl.title = tr(lang, `기분: ${hud.morale}`, `Morale: ${hud.morale}`);
        row.appendChild(mEl);
      }
      els.bnStats.appendChild(row);
    } else {
      els.bnStats.hidden = true;
    }
  }

  // 5) Qualitative Needs (no raw kcal clutter)
  if (els.bnNeeds) {
    els.bnNeeds.textContent = '';
    const ns = hud?.needs_status;
    const addNeed = (text, level, tooltip) => {
      const cls =
        level === 'danger' ? 'need-item need-danger'
          : level === 'warn' ? 'need-item need-warn'
            : 'need-item need-ok';
      const node = el('span', cls, text);
      if (tooltip) node.title = tooltip;
      els.bnNeeds.appendChild(node);
    };
    const toneToLevel = (tone) => (tone === 'danger' ? 'danger' : tone === 'warn' ? 'warn' : 'ok');

    if (ns) {
      if (ns.hunger_label) addNeed(ns.hunger_label, toneToLevel(ns.hunger_tone), '');
      if (ns.thirst_label) addNeed(ns.thirst_label, toneToLevel(ns.thirst_tone), '');
      if (ns.fatigue_label) addNeed(ns.fatigue_label, toneToLevel(ns.fatigue_tone), '');
      if (ns.body_temp_label) addNeed(ns.body_temp_label, toneToLevel(ns.body_temp_tone), '');
      if (ns.wetness_label) addNeed(ns.wetness_label, ns.wetness >= 60 ? 'warn' : 'ok', '');
      if (ns.ill_label) addNeed(ns.ill_label, 'danger', '');
      if (ns.drunk_label) addNeed(ns.drunk_label, 'warn', '');
    } else if (hud?.needs) {
      const h = qualitativeLegacyNeed('hunger', hud.needs.hunger, lang, hud.needs.healthy_kcal);
      const t = qualitativeLegacyNeed('thirst', hud.needs.thirst, lang, undefined);
      const f = qualitativeLegacyNeed('fatigue', hud.needs.fatigue, lang, undefined);
      addNeed(h.text, h.level, h.tooltip);
      addNeed(t.text, t.level, t.tooltip);
      addNeed(f.text, f.level, f.tooltip);
    }
    els.bnNeeds.hidden = els.bnNeeds.childNodes.length === 0;
  }

  // 6) Wielded weapon + martial style
  if (els.bnWield) {
    els.bnWield.textContent = '';
    const w = hud?.wielded;
    if (w?.name) {
      const line = el('div', 'bn-wield-line');
      line.appendChild(el('span', w.dry ? 'bn-fg-gray' : 'bn-fg-white', w.name));
      if (w.ammo) {
        line.appendChild(el('span', 'bn-fg-lcyan', ` (${w.ammo})`));
      } else if (w.ranged && w.dry) {
        line.appendChild(el('span', 'bn-fg-red', tr(lang, ' (탄 없음)', ' (EMPTY)')));
      }
      if (w.fire_mode) {
        line.appendChild(el('span', 'bn-fg-yellow', ` [${w.fire_mode}]`));
      }
      els.bnWield.appendChild(line);
    }
    if (hud?.martial_style || hud?.martial_technique) {
      const parts = [];
      if (hud.martial_style) parts.push(hud.martial_style);
      if (hud.martial_technique) parts.push(hud.martial_technique);
      if (hud.martial_buffs > 0) parts.push(`+${hud.martial_buffs}`);
      els.bnWield.appendChild(el('div', 'bn-wield-line bn-fg-gray', parts.join(' · ')));
    }
    els.bnWield.hidden = els.bnWield.childNodes.length === 0;
  }

  // 7) Environment (strictly honors approx_clock / has_watch redaction)
  if (els.bnEnv) {
    els.bnEnv.textContent = '';
    const env = hud?.env;
    const pad = (n) => String(n).padStart(2, '0');
    let clockLine = '';
    if (hud?.clock && (!env || env.has_watch !== false)) {
      const c = hud.clock;
      const prefix = env?.season
        ? `${seasonLabel(env.season, lang)} ${env.day ?? c.day}${tr(lang, '일', '')}`
        : isKorean(lang) ? `${c.day}일차` : `D${pad(c.day)}`;
      clockLine = `${prefix} ${pad(c.hour)}:${pad(c.minute)}:${pad(c.second)}`;
    } else if (hud?.approx_clock) {
      const a = hud.approx_clock;
      const day = isKorean(lang) ? `${a.day}일차` : `D${pad(a.day)}`;
      clockLine = `${day} ${a.label}`;
    } else if (env?.time_of_day) {
      const prefix = env.season
        ? `${seasonLabel(env.season, lang)} ${env.day ?? 1}${tr(lang, '일', '')} `
        : '';
      clockLine = `${prefix}${env.time_of_day}`;
    } else if (typeof hud?.countdown_seconds === 'number' && Number.isFinite(hud.countdown_seconds)) {
      const sec = Math.max(0, Math.trunc(hud.countdown_seconds));
      const mm = String(Math.floor(sec / 60)).padStart(2, '0');
      const ss = String(sec % 60).padStart(2, '0');
      clockLine = `${tr(lang, '남은 시간', 'LEFT')} ${mm}:${ss}`;
    }

    if (clockLine) {
      els.bnEnv.appendChild(el('div', 'bn-wield-line bn-fg-lcyan', clockLine));
    }
    if (env) {
      const meta = [];
      if (env.weather) meta.push(env.weather);
      if (typeof env.temp_c === 'number' && Number.isFinite(env.temp_c)) {
        meta.push(`${Math.round(env.temp_c)}°C`);
      }
      if (typeof env.wind_kmh === 'number') {
        meta.push(`${tr(lang, '바람', 'Wind')} ${env.wind_kmh}km/h`);
      }
      if (env.moon) meta.push(env.moon);
      if (env.sheltered) meta.push(tr(lang, '실내', 'Shelter'));
      if (meta.length > 0) {
        els.bnEnv.appendChild(
          el('div', `bn-wield-line ${env.acidic ? 'bn-fg-lmagenta' : 'bn-fg-gray'}`, meta.join(' · ')),
        );
      }
    }
    els.bnEnv.hidden = els.bnEnv.childNodes.length === 0;
  }

  // 8) Alerts / objective pills (suppress pure place+pace duplicate)
  if (els.bnAlerts) {
    els.bnAlerts.textContent = '';
    const rawObjective =
      plainLine(snapshot?.screen?.objective).trim() ||
      plainLine(snapshot?.screen?.body?.[0]?.line).trim();
    const cleanedObjective = redactApproxClockText(cleanObjectiveLine(rawObjective), approxActive);
    const objectiveLine = isRedundantObjectiveLine(cleanedObjective, placeLabel, zoneLabel)
      ? ''
      : cleanedObjective;
    const pills = [
      [snapshot?.grabbed, ''],
      [snapshot?.flames, ''],
      [snapshot?.trap, ''],
      [snapshot?.injuries_alert, 'warn-amber'],
      [snapshot?.blast_toll, 'warn-amber'],
      [snapshot?.healing, 'warn-aqua'],
      [snapshot?.guide, 'warn-aqua'],
      [snapshot?.vehicle, 'warn-aqua'],
      [objectiveLine, 'warn-amber'],
    ];
    for (const [text, extra] of pills) {
      if (typeof text === 'string' && text.trim()) {
        const clean = redactApproxClockText(text.trim(), approxActive);
        els.bnAlerts.appendChild(el('span', `warning-pill ${extra}`.trim(), clean));
      }
    }
    els.bnAlerts.hidden = els.bnAlerts.childNodes.length === 0;
  }

  // 9) Active tile inspect (hidden when empty)
  if (els.bnInspect) {
    if (inspect?.text) {
      els.bnInspect.hidden = false;
      if (els.inspectTitle) els.inspectTitle.textContent = tr(lang, '살펴보기', 'LOOK');
      if (els.inspectCoords) els.inspectCoords.textContent = `${inspect.x},${inspect.y}`;
      if (els.inspectText) els.inspectText.textContent = inspect.text;
    } else {
      els.bnInspect.hidden = true;
      if (els.inspectCoords) els.inspectCoords.textContent = '';
      if (els.inspectText) els.inspectText.textContent = '';
    }
  }

  // 10) Compass / nearby visible entities (hidden when empty)
  if (els.bnCompass) {
    els.bnCompass.textContent = '';
    const nearby = Array.isArray(snapshot?.nearby) ? snapshot.nearby : [];
    if (nearby.length > 0) {
      els.bnCompass.hidden = false;
      for (const ent of nearby.slice(0, 12)) {
        const row = el('div', 'compass-row');
        const attCls =
          ent.attitude === 'hostile'
            ? 'bn-fg-lred'
            : ent.attitude === 'friendly'
              ? 'bn-fg-lgreen'
              : 'bn-fg-yellow';
        row.appendChild(el('span', 'bn-fg-gray', compassArrow(ent.dx ?? 0, ent.dy ?? 0)));
        row.appendChild(el('span', attCls, ent.glyph ?? 'M'));
        row.appendChild(el('span', `compass-name ${attCls}`, ent.name ?? ''));
        if (ent.burning) row.appendChild(el('span', 'bn-fg-red', '*'));
        row.appendChild(el('span', 'bn-fg-gray', `${ent.dist ?? 0}`));
        els.bnCompass.appendChild(row);
      }
    } else {
      els.bnCompass.hidden = true;
    }
  }

  // 11) Vehicle HUD (hidden when null)
  if (els.bnVehicle) {
    els.bnVehicle.textContent = '';
    const veh = hud?.vehicle_hud;
    if (veh) {
      els.bnVehicle.hidden = false;
      const head = el('div', 'bn-row-head');
      head.appendChild(el('span', 'bn-fg-lcyan', veh.name ?? tr(lang, '차량', 'Vehicle')));
      head.appendChild(
        el(
          'span',
          veh.engine_on ? 'bn-fg-lgreen' : 'bn-fg-gray',
          veh.engine_on ? tr(lang, '시동', 'ON') : tr(lang, '정지', 'OFF'),
        ),
      );
      els.bnVehicle.appendChild(head);
      const line1 = [`${tr(lang, '속도', 'Spd')} ${veh.speed ?? 0}`];
      if (typeof veh.cruise === 'number') line1.push(`C:${veh.cruise}`);
      if (veh.lights_on) line1.push(tr(lang, '전조등', 'LGT'));
      if (veh.locked) line1.push(tr(lang, '잠김', 'LCK'));
      if (veh.alarm) line1.push(tr(lang, '경보', 'ALM'));
      els.bnVehicle.appendChild(el('div', 'bn-wield-line', line1.join(' · ')));
      if (typeof veh.capacity === 'number' && veh.capacity > 0) {
        const ch = el('div', 'bn-kv');
        ch.appendChild(el('span', 'bn-k', tr(lang, '배터리', 'CHG')));
        ch.appendChild(renderBar(veh.charge ?? 0, veh.capacity, 8, true).node);
        ch.appendChild(el('span', 'bn-v', `${veh.charge ?? 0}`));
        els.bnVehicle.appendChild(ch);
      }
      const watts = [];
      if (veh.solar_w) watts.push(`S:${veh.solar_w}W`);
      if (veh.wind_w) watts.push(`W:${veh.wind_w}W`);
      if (veh.water_w) watts.push(`H:${veh.water_w}W`);
      if (veh.reactor_w) watts.push(`R:${veh.reactor_w}W`);
      if (watts.length > 0) {
        els.bnVehicle.appendChild(el('div', 'bn-fg-gray', watts.join(' ')));
      }
    } else {
      els.bnVehicle.hidden = true;
    }
  }

  // 12) Tall colored Message Log (oldest-first, bounded)
  if (els.logTitle) {
    els.logTitle.textContent = tr(lang, '기록 (P)', 'LOG (P)');
    els.logTitle.title = tr(lang, '전체 기록 열기 (P)', 'Open message log (P)');
    els.logTitle.onclick = handlers.onOpenLog ?? null;
  }
  if (els.messageLog) {
    const serverMsgs = Array.isArray(snapshot?.messages) && snapshot.messages.length > 0
      ? snapshot.messages
      : null;
    const rawEntries = serverMsgs ?? (Array.isArray(state.logs) ? state.logs : []);
    const slice =
      rawEntries.length > MAX_LOG_DOM_ROWS
        ? rawEntries.slice(rawEntries.length - MAX_LOG_DOM_ROWS)
        : rawEntries;
    els.messageLog.textContent = '';
    for (const entry of slice) {
      const li = document.createElement('li');
      const tone = entry.tone
        ? safeTone(entry.tone)
        : entry.kind === 'event'
          ? 'warn'
          : entry.kind === 'refused'
            ? 'danger'
            : 'plain';
      li.className = tone === 'plain' ? '' : `log-${tone}`;
      li.appendChild(el('span', '', redactApproxClockText(String(entry.text ?? ''), approxActive)));
      if (typeof entry.count === 'number' && entry.count > 1) {
        li.appendChild(el('span', 'log-count', `(x${entry.count})`));
      }
      els.messageLog.appendChild(li);
    }
    els.messageLog.scrollTop = els.messageLog.scrollHeight;
  }
}

/**
 * Renders the open ListPanel modal (or a compact cursor banner when the list
 * wants the player to pick squares directly on the visible map).
 * @param {HTMLElement} listModal
 * @param {HTMLElement} cursorBanner
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {string} lang
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 *   onEditSubmit: (prevText: string, nextText: string) => void,
 *   onBack: () => void,
 * }} handlers
 */
export function renderListModal(listModal, cursorBanner, snapshot, role, lang, handlers) {
  const list = snapshot?.list ?? null;
  const canMutate = canSendCommand(role);

  if (!list) {
    listModal.hidden = true;
    listModal.textContent = '';
    listModal.dataset.editKey = '';
    const aim = snapshot?.aim;
    if (aim && snapshot?.map) {
      cursorBanner.hidden = false;
      cursorBanner.textContent = '';
      const parts = [];
      if (aim.weapon) parts.push(aim.weapon);
      if (aim.ammo) parts.push(aim.ammo);
      if (aim.fire_mode) parts.push(aim.fire_mode);
      parts.push(`${tr(lang, '거리', 'Dist')} ${aim.distance}`);
      if (typeof aim.recoil === 'number') parts.push(`${tr(lang, '반동', 'Recoil')} ${aim.recoil}`);
      if (aim.target_name) {
        parts.push(
          aim.target_hp != null
            ? `${aim.target_name} (${aim.target_hp} HP)`
            : aim.target_name,
        );
      }
      if (aim.blocked) {
        parts.push(tr(lang, '사선 차단', 'Line blocked'));
      }
      const wrap = el('div', '');
      wrap.appendChild(el('span', 'mono bn-fg-yellow', parts.join(' · ')));
      if (aim.hint) {
        wrap.appendChild(el('span', 'muted', ` — ${aim.hint}`));
      }
      cursorBanner.appendChild(wrap);
      const btnRow = el('div', 'modal-btn-row');
      const fireBtn = el('button', 'control-btn btn-accent', tr(lang, '발사 (.)', 'Fire (.)'));
      fireBtn.type = 'button';
      fireBtn.disabled = !canMutate;
      fireBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'key', key: '.' }));
      const cancelBtn = el('button', 'control-btn', tr(lang, 'Esc 취소', 'Esc Cancel'));
      cancelBtn.type = 'button';
      cancelBtn.disabled = !canMutate;
      cancelBtn.addEventListener('click', handlers.onBack);
      btnRow.appendChild(fireBtn);
      btnRow.appendChild(cancelBtn);
      cursorBanner.appendChild(btnRow);
      return;
    }
    cursorBanner.hidden = true;
    cursorBanner.textContent = '';
    return;
  }

  if (snapshot.map) {
    listModal.hidden = true;
    listModal.textContent = '';
    listModal.dataset.editKey = '';
    cursorBanner.hidden = false;
    cursorBanner.textContent = '';
    cursorBanner.appendChild(
      el(
        'span',
        'bn-fg-yellow',
        `${list.title} — ${tr(lang, '지도에서 칸 선택 (Enter 확인 · Esc 취소)', 'Select square on map (Enter confirm · Esc cancel)')}`,
      ),
    );
    const btnRow = el('div', 'modal-btn-row');
    const confirmBtn = el('button', 'control-btn btn-accent', tr(lang, '선택', 'Choose'));
    confirmBtn.type = 'button';
    confirmBtn.disabled = !canMutate;
    confirmBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'key', key: '.' }));
    const cancelBtn = el('button', 'control-btn', tr(lang, '취소', 'Cancel'));
    cancelBtn.type = 'button';
    cancelBtn.disabled = !canMutate;
    cancelBtn.addEventListener('click', handlers.onBack);
    btnRow.appendChild(confirmBtn);
    btnRow.appendChild(cancelBtn);
    cursorBanner.appendChild(btnRow);
    return;
  }

  cursorBanner.hidden = true;
  cursorBanner.textContent = '';
  listModal.hidden = false;

  const editKey = list.edit ? `${list.id}:${list.edit.label}` : '';
  const prevInput =
    listModal.dataset.editKey === editKey ? listModal.querySelector('input.edit-input') : null;
  const keepValue = prevInput && document.activeElement === prevInput ? prevInput.value : null;

  listModal.textContent = '';
  listModal.dataset.editKey = editKey;

  const header = el('div', 'modal-header');
  const titleWrap = el('div', '');
  titleWrap.appendChild(el('span', 'modal-title', list.title));
  if (list.filter) {
    titleWrap.appendChild(el('span', 'modal-meta mono', ` / ${list.filter}`));
  }
  header.appendChild(titleWrap);
  const selectedIndex = Array.isArray(list.rows) ? list.rows.findIndex((r) => r.selected) : -1;
  const countText = `${selectedIndex >= 0 ? selectedIndex + 1 : 0}/${list.rows?.length ?? 0}`;
  const scrollMeta = el('div', 'modal-btn-row');
  scrollMeta.appendChild(el('span', 'modal-meta mono', countText));
  const upBtn = el('button', 'control-btn icon-btn', '▲');
  upBtn.type = 'button';
  upBtn.title = tr(lang, '위로 스크롤', 'Scroll up');
  upBtn.disabled = !canMutate || !snapshot.scrollable;
  upBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'scroll', rows: -5 }));
  const downBtn = el('button', 'control-btn icon-btn', '▼');
  downBtn.type = 'button';
  downBtn.title = tr(lang, '아래로 스크롤', 'Scroll down');
  downBtn.disabled = !canMutate || !snapshot.scrollable;
  downBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'scroll', rows: 5 }));
  scrollMeta.appendChild(upBtn);
  scrollMeta.appendChild(downBtn);
  header.appendChild(scrollMeta);
  listModal.appendChild(header);

  if (list.passage && Array.isArray(list.passage.paragraphs) && list.passage.paragraphs.length > 0) {
    const passage = el('div', 'passage-box');
    for (const para of list.passage.paragraphs) {
      passage.appendChild(el('div', '', para));
    }
    listModal.appendChild(passage);
  }

  const rowsWrap = el('div', 'list-scroll-wrap');
  const rows = Array.isArray(list.rows) ? list.rows : [];
  const visibleRows = windowedSlice(rows, selectedIndex, MAX_MODAL_DOM_ROWS);
  if (rows.length === 0) {
    rowsWrap.appendChild(
      el('div', 'muted', list.empty ?? tr(lang, '항목이 없습니다.', 'No entries.')),
    );
  } else {
    for (const row of visibleRows) {
      const btn = document.createElement('button');
      btn.type = 'button';
      const classes = ['list-row'];
      if (row.selected) classes.push('selected');
      if (row.danger) classes.push('danger');
      if (!row.enabled) classes.push('disabled-row');
      btn.className = classes.join(' ');
      btn.dataset.rowId = String(row.id);
      btn.disabled = !canMutate || Boolean(list.edit);
      const cells = Array.isArray(row.cells) ? row.cells : [];
      cells.forEach((cellText, idx) => {
        btn.appendChild(el('span', idx === 0 ? 'list-cell-first' : '', cellText));
      });
      btn.addEventListener('click', () => {
        if (row.command) handlers.onCommand(row.command);
      });
      rowsWrap.appendChild(btn);
    }
  }
  listModal.appendChild(rowsWrap);

  const selectedRowEl = rowsWrap.querySelector('.list-row.selected');
  if (selectedRowEl && typeof selectedRowEl.scrollIntoView === 'function') {
    selectedRowEl.scrollIntoView({ block: 'nearest' });
  }

  const selectedRow = selectedIndex >= 0 ? rows[selectedIndex] : null;
  if (selectedRow?.detail) {
    listModal.appendChild(el('div', 'list-detail', selectedRow.detail));
  }

  if (list.edit) {
    const form = el('div', 'edit-form');
    form.appendChild(el('label', 'edit-label', list.edit.label));
    const input = document.createElement('input');
    input.type = 'text';
    input.className = 'edit-input';
    input.maxLength = MAX_EDIT_CHARS;
    input.value = keepValue !== null ? keepValue : list.edit.text;
    input.disabled = !canMutate;
    const counter = el('span', 'edit-count mono', `${utf8ByteLength(input.value)}/${list.edit.limit}`);
    const submitEdit = () => {
      if (!canMutate) return;
      handlers.onEditSubmit(list.edit.text, input.value);
    };
    input.addEventListener('input', () => {
      counter.textContent = `${utf8ByteLength(input.value)}/${list.edit.limit}`;
    });
    input.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape') {
        ev.preventDefault();
        ev.stopPropagation();
        handlers.onBack();
      } else if (ev.key === 'Enter' && !ev.isComposing) {
        ev.preventDefault();
        ev.stopPropagation();
        submitEdit();
      }
    });
    const submitBtn = el('button', 'control-btn btn-accent', tr(lang, '확인', 'OK'));
    submitBtn.type = 'button';
    submitBtn.disabled = !canMutate;
    submitBtn.addEventListener('click', submitEdit);
    form.appendChild(input);
    form.appendChild(counter);
    form.appendChild(submitBtn);
    listModal.appendChild(form);
    if (canMutate && !snapshot.question && !snapshot.lesson) {
      queueMicrotask(() => input.focus());
    }
  }

  const footer = el('div', 'modal-footer');
  const actionRow = el('div', 'modal-btn-row');
  for (const item of list.actions ?? []) {
    const btn = el('button', 'control-btn');
    btn.type = 'button';
    btn.disabled = !canMutate;
    const prefix = item.key ? `${formatShortcut(item.key)} ` : '';
    btn.textContent = `${prefix}${item.label}`;
    btn.addEventListener('click', () => {
      if (item.pick) handlers.onCommand(item.pick);
    });
    actionRow.appendChild(btn);
  }
  footer.appendChild(actionRow);

  const navRow = el('div', 'modal-btn-row');
  for (const item of snapshot.navigation ?? []) {
    const btn = el('button', 'control-btn');
    btn.type = 'button';
    btn.disabled = !canMutate;
    const prefix = item.key ? `${formatShortcut(item.key)} ` : '';
    btn.textContent = `${prefix}${item.label}`;
    btn.addEventListener('click', () => {
      if (item.pick) handlers.onCommand(item.pick);
    });
    navRow.appendChild(btn);
  }
  const backBtn = el('button', 'control-btn', tr(lang, 'Esc 돌아가기', 'Esc Back'));
  backBtn.type = 'button';
  backBtn.disabled = !canMutate;
  backBtn.addEventListener('click', handlers.onBack);
  navRow.appendChild(backBtn);
  footer.appendChild(navRow);
  listModal.appendChild(footer);
}

/**
 * Renders the xterm-256 Screen fallback modal when !snapshot.map and no ListPanel.
 * @param {HTMLElement} screenModal
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {string} lang
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 *   onBack: () => void,
 * }} handlers
 */
export function renderScreenModal(screenModal, snapshot, role, lang, handlers) {
  if (!snapshot || snapshot.map || snapshot.list) {
    screenModal.hidden = true;
    screenModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  const approxActive = Boolean(snapshot.hud?.approx_clock && !snapshot.hud?.clock);
  const prepared = prepareScreenModal(snapshot, lang);
  screenModal.hidden = false;
  screenModal.textContent = '';

  const header = el('div', 'modal-header');
  const titleEl = el('div', 'modal-title');
  titleEl.appendChild(renderSpans(prepared.titleSpans, approxActive));
  header.appendChild(titleEl);
  screenModal.appendChild(header);

  const pre = el('div', 'screen-pre');
  if (prepared.noticeSpans) {
    const noticeRow = el('div', 'screen-line');
    noticeRow.appendChild(renderSpans(prepared.noticeSpans, approxActive));
    pre.appendChild(noticeRow);
  }
  const screenSelectedIdx = prepared.rows.findIndex((r) => r.selected);
  for (const row of windowedSlice(prepared.rows, screenSelectedIdx, MAX_MODAL_DOM_ROWS)) {
    if (row.pick) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `screen-row${row.selected ? ' selected' : ''}`;
      btn.disabled = !canMutate;
      btn.appendChild(renderSpans(row.line, approxActive));
      btn.addEventListener('click', () => handlers.onCommand(row.pick));
      pre.appendChild(btn);
    } else {
      const div = el('div', `screen-line${row.selected ? ' selected' : ''}`);
      div.appendChild(renderSpans(row.line, approxActive));
      pre.appendChild(div);
    }
  }
  screenModal.appendChild(pre);

  const footer = el('div', 'modal-footer');
  const navRow = el('div', 'modal-btn-row');
  for (const item of snapshot.navigation ?? []) {
    const btn = el('button', 'control-btn');
    btn.type = 'button';
    btn.disabled = !canMutate;
    const prefix = item.key ? `${formatShortcut(item.key)} ` : '';
    btn.textContent = `${prefix}${item.label}`;
    btn.addEventListener('click', () => {
      if (item.pick) handlers.onCommand(item.pick);
    });
    navRow.appendChild(btn);
  }
  footer.appendChild(navRow);

  const backBtn = el('button', 'control-btn', tr(lang, 'Esc 돌아가기', 'Esc Back'));
  backBtn.type = 'button';
  backBtn.disabled = !canMutate;
  backBtn.addEventListener('click', handlers.onBack);
  footer.appendChild(backBtn);
  screenModal.appendChild(footer);
}

/**
 * Renders the save slot picker modal when status.slots.selected is set.
 * @param {HTMLElement} slotModal
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {string} lang
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 * }} handlers
 */
export function renderSlotModal(slotModal, snapshot, role, lang, handlers) {
  const slots = snapshot?.status?.slots;
  if (!slots || slots.selected == null || snapshot?.question || snapshot?.lesson) {
    slotModal.hidden = true;
    slotModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  slotModal.hidden = false;
  slotModal.textContent = '';

  const card = el('div', 'dialog-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '저장 슬롯', 'Save Slots')));
  const list = el('div', 'slot-modal-list');
  const used = Array.isArray(slots.used) ? slots.used : [];
  for (let i = 0; i < 4; i += 1) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `slot-card${slots.selected === i ? ' selected' : ''}`;
    btn.disabled = !canMutate;
    const label = `${tr(lang, '슬롯', 'Slot')} ${i + 1}${i === slots.active ? tr(lang, ' · 활성', ' · Active') : ''}`;
    const state = used[i] ? tr(lang, '저장됨', 'Saved') : tr(lang, '비어 있음', 'Empty');
    btn.appendChild(el('span', 'mono', label));
    btn.appendChild(el('span', 'muted', state));
    btn.addEventListener('click', () => handlers.onCommand({ cmd: 'slot', index: i }));
    list.appendChild(btn);
  }
  card.appendChild(list);

  if (slots.pending === 'write') {
    card.appendChild(
      el(
        'p',
        'dialog-detail bn-fg-yellow',
        tr(lang, '기존 저장을 덮어쓸까요? 저장을 다시 누르세요.', 'Overwrite this save? Press Save again to confirm.'),
      ),
    );
  } else if (slots.pending === 'read') {
    card.appendChild(
      el(
        'p',
        'dialog-detail bn-fg-yellow',
        tr(lang, '저장하지 않은 진행이 사라집니다. 불러오기를 다시 누르세요.', 'Discard unsaved progress? Press Load again to confirm.'),
      ),
    );
  }

  const actions = el('div', 'dialog-actions');
  const saveBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'P 저장', 'Save'));
  saveBtn.type = 'button';
  saveBtn.disabled = !canMutate;
  saveBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'save' }));
  const loadBtn = el('button', 'control-btn dialog-btn', tr(lang, 'L 불러오기', 'Load'));
  loadBtn.type = 'button';
  loadBtn.disabled = !canMutate || !used[slots.selected];
  loadBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'load' }));
  actions.appendChild(saveBtn);
  actions.appendChild(loadBtn);
  card.appendChild(actions);

  const closeBtn = el('button', 'control-btn', tr(lang, 'Esc 닫기', 'Esc Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'slot', index: null }));
  card.appendChild(closeBtn);
  slotModal.appendChild(card);
}

/**
 * Renders the tutorial lesson card modal (Snapshot.lesson).
 * @param {HTMLElement} lessonModal
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 * }} handlers
 */
export function renderLessonModal(lessonModal, snapshot, role, handlers) {
  const lesson = snapshot?.lesson;
  if (!lesson || snapshot?.question) {
    lessonModal.hidden = true;
    lessonModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  lessonModal.hidden = false;
  lessonModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', lesson.title ?? ''));
  card.appendChild(el('p', 'dialog-detail dialog-body-wrap', lesson.text ?? ''));

  const actions = el('div', 'dialog-single-action');
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'control-btn dialog-btn btn-accent';
  btn.disabled = !canMutate;
  btn.textContent = lesson.hint ?? '';
  btn.addEventListener('click', () => handlers.onCommand({ cmd: 'back' }));
  actions.appendChild(btn);
  card.appendChild(actions);
  lessonModal.appendChild(card);
}

/**
 * Renders the top-priority confirmation modal (Snapshot.question).
 * @param {HTMLElement} questionModal
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 * }} handlers
 */
export function renderQuestionModal(questionModal, snapshot, role, handlers) {
  const prompt = snapshot?.question;
  if (!prompt) {
    questionModal.hidden = true;
    questionModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  questionModal.hidden = false;
  questionModal.textContent = '';

  const card = el('div', 'dialog-card');
  card.setAttribute('role', 'alertdialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', prompt.title ?? ''));
  card.appendChild(el('p', 'dialog-detail', prompt.detail ?? ''));

  const actions = el('div', 'dialog-actions');
  const answers = Array.isArray(prompt.answers) ? prompt.answers : [];
  answers.forEach((ans, idx) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `control-btn dialog-btn ${idx === 0 ? 'btn-danger' : 'btn-accent'}`;
    btn.disabled = !canMutate;
    const prefix = ans.key ? `${formatShortcut(ans.key)} ` : '';
    btn.textContent = `${prefix}${ans.label ?? ''}`;
    btn.addEventListener('click', () => {
      if (ans.pick) handlers.onCommand(ans.pick);
    });
    actions.appendChild(btn);
  });
  card.appendChild(actions);
  card.appendChild(el('p', 'dialog-hint', prompt.hint ?? ''));
  questionModal.appendChild(card);
}

/**
 * Renders the keyboard shortcut help modal (`?` or `F1`).
 * @param {HTMLElement | null} helpModal
 * @param {boolean} open
 * @param {string} lang
 * @param {'bn' | 'crt' | { onClose?: () => void }} [keymapMode='bn']
 * @param {{ onClose: () => void }} [handlers]
 */
export function renderHelpModal(helpModal, open, lang, keymapMode = 'bn', handlers) {
  if (!helpModal) return;
  let mode = 'bn';
  let cb = handlers;
  if (keymapMode && typeof keymapMode === 'object') {
    cb = keymapMode;
  } else if (keymapMode === 'crt') {
    mode = 'crt';
  }
  if (!open) {
    helpModal.hidden = true;
    helpModal.textContent = '';
    return;
  }
  helpModal.hidden = false;
  helpModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  const modeLabel = mode === 'bn' ? 'BN' : 'CRT';
  card.appendChild(
    el('h2', 'dialog-title', tr(lang, `조작 도움말 (${modeLabel})`, `Controls & Keybindings (${modeLabel})`)),
  );
  const grid = el('div', 'help-grid');
  const entries = mode === 'bn'
    ? [
        ['hjklyubn / 1-9', tr(lang, '8방향 이동 (방향키/넘패드)', '8-way move (Arrows/Numpad)')],
        ['. / 5', tr(lang, '대기 (운전 중 제동)', 'Wait (brake when driving)')],
        ['> / <', tr(lang, '계단 내려가기 / 올라가기', 'Stairs down / up')],
        ['i', tr(lang, '소지품', 'Inventory')],
        ['g / ,', tr(lang, '주변 줍기', 'Pick up / Nearby')],
        ['x / ; / e', tr(lang, '살펴보기 / 조사 모드', 'Look / Examine')],
        ['m', tr(lang, '오버맵', 'Overmap')],
        ['@', tr(lang, '캐릭터 정보', 'Character')],
        ['&', tr(lang, '제작', 'Crafting')],
        ['* / s', tr(lang, '건설 / 거점', 'Construction / Homestead')],
        ['f / t', tr(lang, '조준 / 발사', 'Aim / Fire')],
        ['B', tr(lang, '전술 / 해체', 'Tactics / Butcher')],
        ['o / c', tr(lang, '문 열기 / 닫기', 'Open / Close door')],
        ['| / $', tr(lang, '휴식 / 수면', 'Wait / Sleep')],
        ['^', tr(lang, '차량 조작', 'Vehicle menu')],
        ['"', tr(lang, '걷기 / 달리기 전환', 'Walk / Run toggle')],
        ['a E w W T d r', tr(lang, '휴대품 목록', 'Carried items')],
        ['P', tr(lang, '메시지 기록', 'Message log')],
        ['S / F3', tr(lang, '저장 슬롯', 'Save slots')],
        ['}', tr(lang, '사이드바 스타일 순환', 'Cycle sidebar style')],
        ['Enter', tr(lang, '행동 메뉴', 'Action menu')],
        ['? / F1', tr(lang, '도움말 열기/닫기', 'Toggle help')],
        ['F2 / F5 / F6', tr(lang, '언어 / 카메라 / 타일셋', 'Language / Camera / Tileset')],
        ['Esc', tr(lang, '취소 / 일시정지 메뉴', 'Cancel / Pause menu')],
      ]
    : [
        ['F1 / ?', tr(lang, '도움말 열기/닫기', 'Toggle help')],
        ['F2', tr(lang, '한국어 / 영어 전환', 'Toggle KO / EN')],
        ['F3', tr(lang, '저장 슬롯 열기/닫기', 'Toggle save slots')],
        ['F5', tr(lang, '카메라 추적 / 고정', 'Follow / Fixed camera')],
        ['F6', tr(lang, '타일셋 순환 전환', 'Cycle tileset')],
        ['Home', tr(lang, '카메라 중앙 정렬', 'Center camera')],
        ['}', tr(lang, '사이드바 스타일 순환', 'Cycle sidebar style')],
        ['!', tr(lang, '걷기 / 달리기 전환', 'Toggle Walk / Run')],
        ['i / ; / ,', tr(lang, '소지품 / 휴대품 / 주변', 'Inventory / Carried / Nearby')],
        ['* / + / m', tr(lang, '조준 / 제작 / 오버맵', 'Aim / Craft / Overmap')],
        ['@ / % / |', tr(lang, '전술 / 캐릭터 / 건설', 'Tactics / Character / Build')],
        ['o / c / .', tr(lang, '문 열기 / 닫기 / 대기', 'Open / Close / Wait')],
        ['P', tr(lang, '메시지 기록', 'Message log')],
        ['Esc', tr(lang, '창 닫기 / 메뉴', 'Back / Game menu')],
      ];
  for (const [k, desc] of entries) {
    const row = el('div', 'help-row');
    row.appendChild(el('span', 'action-key', k));
    row.appendChild(el('span', '', desc));
    grid.appendChild(row);
  }
  card.appendChild(grid);
  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'Esc / ? 닫기', 'Esc / ? Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => cb?.onClose?.());
  card.appendChild(closeBtn);
  helpModal.appendChild(card);
}

/**
 * Renders the scrollable message log history modal (`P`).
 * @param {HTMLElement | null} logModal
 * @param {boolean} open
 * @param {Array<{ kind?: string, tone?: string, count?: number, text: string }>} entries
 * @param {string} lang
 * @param {boolean} approxActive
 * @param {{ onClose: () => void }} handlers
 */
export function renderLogModal(logModal, open, entries, lang, approxActive, handlers) {
  if (!logModal) return;
  if (!open) {
    logModal.hidden = true;
    logModal.textContent = '';
    return;
  }
  logModal.hidden = false;
  logModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '메시지 기록 (P)', 'Message Log (P)')));

  const ul = el('ul', 'log-modal-list');
  const list = Array.isArray(entries) ? entries : [];
  const slice =
    list.length > MAX_MODAL_DOM_ROWS ? list.slice(list.length - MAX_MODAL_DOM_ROWS) : list;
  if (slice.length === 0) {
    ul.appendChild(el('li', 'muted', tr(lang, '기록이 없습니다.', 'No messages yet.')));
  } else {
    for (const entry of slice) {
      const li = document.createElement('li');
      const tone = entry.tone
        ? safeTone(entry.tone)
        : entry.kind === 'event'
          ? 'warn'
          : entry.kind === 'refused'
            ? 'danger'
            : 'plain';
      li.className = tone === 'plain' ? '' : `log-${tone}`;
      li.appendChild(el('span', '', redactApproxClockText(String(entry.text ?? ''), approxActive)));
      if (typeof entry.count === 'number' && entry.count > 1) {
        li.appendChild(el('span', 'log-count', `(x${entry.count})`));
      }
      ul.appendChild(li);
    }
  }
  card.appendChild(ul);

  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'Esc / P 닫기', 'Esc / P Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => handlers?.onClose?.());
  card.appendChild(closeBtn);
  logModal.appendChild(card);
  ul.scrollTop = ul.scrollHeight;
}

/**
 * Renders the BN Action Menu modal (`Enter`).
 * @param {HTMLElement | null} actionMenuModal
 * @param {boolean} open
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {string} lang
 * @param {number} selectedIndex
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 *   onClose: () => void,
 * }} handlers
 */
export function renderActionMenuModal(actionMenuModal, open, snapshot, role, lang, selectedIndex, handlers) {
  if (!actionMenuModal) return;
  if (!open) {
    actionMenuModal.hidden = true;
    actionMenuModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  actionMenuModal.hidden = false;
  actionMenuModal.textContent = '';

  const card = el('div', 'dialog-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '행동 메뉴 (Enter)', 'Action Menu (Enter)')));

  const listWrap = el('div', 'action-menu-list');
  const actions = Array.isArray(snapshot?.actions) ? snapshot.actions : [];
  const visible = windowedSlice(actions, selectedIndex, MAX_MODAL_DOM_ROWS);
  if (visible.length === 0) {
    listWrap.appendChild(el('div', 'muted', tr(lang, '사용 가능한 행동이 없습니다.', 'No actions available.')));
  } else {
    visible.forEach((item) => {
      const idx = actions.indexOf(item);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `action-menu-row${idx === selectedIndex ? ' selected' : ''}`;
      btn.disabled = !canMutate;
      if (item.key) {
        btn.appendChild(el('span', 'action-key', formatShortcut(item.key)));
      }
      let label = item.label ?? '';
      if (item.key === '!' && snapshot?.map && snapshot?.mode === 'move') {
        label =
          snapshot.hud?.pace?.by === 'running'
            ? tr(lang, '걷기', 'Walk')
            : tr(lang, '달리기', 'Run');
      }
      btn.appendChild(el('span', '', label));
      btn.addEventListener('click', () => {
        if (item.pick) handlers?.onCommand?.(item.pick);
      });
      listWrap.appendChild(btn);
    });
  }
  card.appendChild(listWrap);

  const selectedEl = listWrap.querySelector('.action-menu-row.selected');
  if (selectedEl && typeof selectedEl.scrollIntoView === 'function') {
    selectedEl.scrollIntoView({ block: 'nearest' });
  }

  const closeBtn = el('button', 'control-btn dialog-btn', tr(lang, 'Esc 닫기', 'Esc Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => handlers?.onClose?.());
  card.appendChild(closeBtn);
  actionMenuModal.appendChild(card);
}

/**
 * Updates live values inside an already-mounted #menu-modal without tearing
 * down focused <select> or <input type="range"> controls.
 * @param {HTMLElement} menuModal
 * @param {any} state
 */
function syncMenuValues(menuModal, state) {
  const { prefs, tilesets, locales, sidebarStyle, keymapMode, showUtilityBar } = state;
  const lang = prefs?.language ?? 'ko';

  const tilesetSel = /** @type {HTMLSelectElement | null} */ (menuModal.querySelector('#menu-tileset-select'));
  if (tilesetSel) syncTilesetOptions(tilesetSel, tilesets, prefs?.tileset);

  const langSel = /** @type {HTMLSelectElement | null} */ (menuModal.querySelector('#menu-lang-select'));
  if (langSel) syncLocaleOptions(langSel, locales, lang);

  const zoomVal = menuModal.querySelector('#menu-zoom-value');
  if (zoomVal) zoomVal.textContent = `${ZOOMS[prefs?.zoom] ?? 48}px`;

  const camBtn = menuModal.querySelector('#menu-camera-toggle');
  if (camBtn) {
    camBtn.textContent = prefs?.fixed_camera
      ? tr(lang, '고정 (F5)', 'Fixed (F5)')
      : tr(lang, '추적 (F5)', 'Follow (F5)');
  }

  const volIcon = menuModal.querySelector('#menu-volume-icon');
  if (volIcon) volIcon.textContent = (prefs?.volume ?? 0) > 0 ? '♪' : '✕';

  const volSlider = /** @type {HTMLInputElement | null} */ (menuModal.querySelector('#menu-volume-slider'));
  if (volSlider && document.activeElement !== volSlider && volSlider.value !== String(prefs?.volume ?? 50)) {
    volSlider.value = String(prefs?.volume ?? 50);
  }

  const sideSel = /** @type {HTMLSelectElement | null} */ (menuModal.querySelector('#menu-sidebar-style'));
  if (sideSel) {
    syncChoiceOptions(
      sideSel,
      SIDEBAR_STYLE_IDS.map((id) => ({ value: id, label: sidebarStyleLabel(id, lang) })),
      coerceSidebarStyle(sidebarStyle ?? prefs?.sidebar_style),
    );
  }

  const keySel = /** @type {HTMLSelectElement | null} */ (menuModal.querySelector('#menu-keymap-select'));
  if (keySel) {
    syncChoiceOptions(
      keySel,
      [
        { value: 'bn', label: tr(lang, 'BN 클래식', 'BN Classic') },
        { value: 'crt', label: tr(lang, 'CRT 레거시', 'CRT Legacy') },
      ],
      (keymapMode ?? prefs?.keymap) === 'crt' ? 'crt' : 'bn',
    );
  }

  const stripBtn = menuModal.querySelector('#menu-utility-toggle');
  if (stripBtn) {
    const active = Boolean(showUtilityBar ?? prefs?.show_utility_bar);
    stripBtn.textContent = active ? tr(lang, '표시 중', 'Shown') : tr(lang, '숨김', 'Hidden');
  }
}

/**
 * Renders the BN `Esc` Pause & Settings Menu.
 * Houses tileset, language, zoom, camera, volume, sidebar style, keymap mode,
 * utility strip toggle, save slots/save/load, log, help, lobby, logout,
 * restart, and quit. Local preference controls stay active in Watch mode.
 * @param {HTMLElement | null} menuModal
 * @param {{
 *   open: boolean,
 *   role: 'player' | 'watch',
 *   prefs: any,
 *   tilesets: string[],
 *   locales: Array<{ id: string, name: string, available?: boolean }>,
 *   sidebarStyle?: string,
 *   keymapMode?: string,
 *   showUtilityBar?: boolean,
 *   gateway?: boolean,
 *   roomId?: string | null,
 *   connected?: boolean,
 *   usedSlots?: boolean[] | null,
 *   snapshot?: any,
 * }} state
 * @param {{
 *   onResume?: () => void,
 *   onSlots?: () => void,
 *   onSave?: () => void,
 *   onLoad?: () => void,
 *   onHelp?: () => void,
 *   onLog?: () => void,
 *   onRestart?: () => void,
 *   onQuit?: () => void,
 *   onLobby?: () => void,
 *   onLogout?: () => void,
 *   onTileset?: (name: string) => void,
 *   onLanguage?: (lang: string) => void,
 *   onZoomIn?: () => void,
 *   onZoomOut?: () => void,
 *   onCameraToggle?: () => void,
 *   onCameraCenter?: () => void,
 *   onVolume?: (vol: number) => void,
 *   onSidebarStyle?: (style: string) => void,
 *   onKeymapMode?: (mode: string) => void,
 *   onToggleUtilityBar?: () => void,
 * }} handlers
 */
export function renderMenuModal(menuModal, state, handlers = {}) {
  if (!menuModal) return;
  if (!state?.open) {
    menuModal.hidden = true;
    menuModal.textContent = '';
    menuModal.dataset.structKey = '';
    return;
  }

  const lang = state.prefs?.language ?? 'ko';
  const canMutate = canSendCommand(state.role);
  const hasSnapshot = Boolean(state.snapshot);
  const slots = state.snapshot?.status?.slots;
  const activeSlot = slots?.active ?? 0;
  const used = Array.isArray(slots?.used)
    ? slots.used
    : Array.isArray(state.usedSlots)
      ? state.usedSlots
      : null;
  const canLoadActive = used ? Boolean(used[activeSlot]) : hasSnapshot;
  const showLobby =
    state.showLobby !== undefined
      ? Boolean(state.showLobby)
      : state.roomId != null && !state.gateway;
  const showLogout =
    state.showLogout !== undefined
      ? Boolean(state.showLogout)
      : Boolean(state.gateway);
  const structKey = [
    lang,
    state.role,
    showLobby,
    showLogout,
    hasSnapshot,
    canLoadActive,
    activeSlot,
  ].join('|');

  menuModal.hidden = false;
  if (menuModal.dataset.structKey === structKey && menuModal.firstChild) {
    syncMenuValues(menuModal, state);
    return;
  }
  menuModal.dataset.structKey = structKey;
  menuModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '일시 정지 · 설정', 'Pause & Settings')));

  const sections = el('div', 'menu-sections');

  // Left column: Game & Session actions
  const actGroup = el('div', 'menu-group');
  actGroup.appendChild(el('div', 'menu-group-title', tr(lang, '게임', 'GAME')));
  const actList = el('div', 'menu-actions');
  const mkBtn = (label, extra, disabled, fn) => {
    const b = el('button', `control-btn dialog-btn ${extra}`.trim(), label);
    b.type = 'button';
    b.disabled = Boolean(disabled);
    b.addEventListener('click', () => fn?.());
    return b;
  };
  actList.appendChild(mkBtn(tr(lang, '계속하기 (Esc)', 'Resume (Esc)'), 'btn-accent', false, handlers.onResume));
  actList.appendChild(mkBtn(tr(lang, '저장 슬롯 (F3)', 'Save Slots (F3)'), '', !canMutate || !hasSnapshot, handlers.onSlots));

  const slRow = el('div', 'menu-actions-row');
  slRow.appendChild(mkBtn(tr(lang, `저장 (#${activeSlot + 1})`, `Save (#${activeSlot + 1})`), '', !canMutate || !hasSnapshot, handlers.onSave));
  slRow.appendChild(mkBtn(tr(lang, '불러오기', 'Load'), '', !canMutate || !hasSnapshot || !canLoadActive, handlers.onLoad));
  actList.appendChild(slRow);

  const infoRow = el('div', 'menu-actions-row');
  infoRow.appendChild(mkBtn(tr(lang, '기록 (P)', 'Log (P)'), '', false, handlers.onLog));
  infoRow.appendChild(mkBtn(tr(lang, '도움말 (?)', 'Help (?)'), '', false, handlers.onHelp));
  actList.appendChild(infoRow);

  if (showLobby && showLogout) {
    const gwRow = el('div', 'menu-actions-row');
    gwRow.appendChild(mkBtn(tr(lang, '로비', 'Lobby'), '', false, handlers.onLobby));
    gwRow.appendChild(mkBtn(tr(lang, '로그아웃', 'Logout'), '', false, handlers.onLogout));
    actList.appendChild(gwRow);
  } else if (showLobby) {
    actList.appendChild(mkBtn(tr(lang, '로비', 'Lobby'), '', false, handlers.onLobby));
  } else if (showLogout) {
    actList.appendChild(mkBtn(tr(lang, '로그아웃', 'Logout'), '', false, handlers.onLogout));
  }

  const endRow = el('div', 'menu-actions-row');
  endRow.appendChild(mkBtn(tr(lang, '다시 시작', 'Restart'), 'btn-warn', !canMutate || !hasSnapshot, handlers.onRestart));
  endRow.appendChild(mkBtn(tr(lang, '종료', 'Quit'), 'btn-danger', !canMutate || !hasSnapshot, handlers.onQuit));
  actList.appendChild(endRow);

  actGroup.appendChild(actList);
  sections.appendChild(actGroup);

  // Right column: Local preferences (always active even in Watch mode)
  const prefGroup = el('div', 'menu-group');
  prefGroup.appendChild(el('div', 'menu-group-title', tr(lang, '환경 설정', 'OPTIONS')));

  const addField = (label, control) => {
    const row = el('div', 'menu-field');
    row.appendChild(el('span', 'menu-field-label', label));
    row.appendChild(control);
    prefGroup.appendChild(row);
  };

  const tilesetSel = document.createElement('select');
  tilesetSel.id = 'menu-tileset-select';
  tilesetSel.className = 'control-select menu-select';
  tilesetSel.addEventListener('change', () => handlers.onTileset?.(tilesetSel.value));
  addField(tr(lang, '타일셋', 'Tileset'), tilesetSel);

  const langSel = document.createElement('select');
  langSel.id = 'menu-lang-select';
  langSel.className = 'control-select menu-select';
  langSel.addEventListener('change', () => handlers.onLanguage?.(langSel.value));
  addField(tr(lang, '언어', 'Language'), langSel);

  const zoomGroup = el('div', 'control-group');
  const zOut = el('button', 'control-btn icon-btn', '−');
  zOut.id = 'menu-zoom-out';
  zOut.type = 'button';
  zOut.addEventListener('click', () => handlers.onZoomOut?.());
  const zVal = el('span', 'zoom-readout mono', `${ZOOMS[state.prefs?.zoom] ?? 48}px`);
  zVal.id = 'menu-zoom-value';
  const zIn = el('button', 'control-btn icon-btn', '+');
  zIn.id = 'menu-zoom-in';
  zIn.type = 'button';
  zIn.addEventListener('click', () => handlers.onZoomIn?.());
  zoomGroup.appendChild(zOut);
  zoomGroup.appendChild(zVal);
  zoomGroup.appendChild(zIn);
  addField(tr(lang, '확대', 'Zoom'), zoomGroup);

  const camRow = el('div', 'modal-btn-row');
  const camToggle = el('button', 'control-btn', '');
  camToggle.id = 'menu-camera-toggle';
  camToggle.type = 'button';
  camToggle.addEventListener('click', () => handlers.onCameraToggle?.());
  const camCenter = el('button', 'control-btn', tr(lang, '중앙', 'Center'));
  camCenter.id = 'menu-camera-center';
  camCenter.type = 'button';
  camCenter.addEventListener('click', () => handlers.onCameraCenter?.());
  camRow.appendChild(camToggle);
  camRow.appendChild(camCenter);
  addField(tr(lang, '카메라', 'Camera'), camRow);

  const volWrap = el('label', 'volume-control');
  const volIcon = el('span', '', (state.prefs?.volume ?? 0) > 0 ? '♪' : '✕');
  volIcon.id = 'menu-volume-icon';
  volIcon.setAttribute('aria-hidden', 'true');
  const volSlider = document.createElement('input');
  volSlider.id = 'menu-volume-slider';
  volSlider.type = 'range';
  volSlider.min = '0';
  volSlider.max = '100';
  volSlider.step = '5';
  volSlider.value = String(state.prefs?.volume ?? 50);
  volSlider.addEventListener('input', () => {
    const v = Number(volSlider.value);
    volIcon.textContent = v > 0 ? '♪' : '✕';
    handlers.onVolume?.(v);
  });
  volWrap.appendChild(volIcon);
  volWrap.appendChild(volSlider);
  addField(tr(lang, '음량', 'Volume'), volWrap);

  const sideSel = document.createElement('select');
  sideSel.id = 'menu-sidebar-style';
  sideSel.className = 'control-select menu-select';
  sideSel.addEventListener('change', () => handlers.onSidebarStyle?.(sideSel.value));
  addField(tr(lang, '사이드바 (})', 'Sidebar (})'), sideSel);

  const keySel = document.createElement('select');
  keySel.id = 'menu-keymap-select';
  keySel.className = 'control-select menu-select';
  keySel.addEventListener('change', () => handlers.onKeymapMode?.(keySel.value));
  addField(tr(lang, '키맵', 'Keymap'), keySel);

  const stripBtn = el('button', 'control-btn', '');
  stripBtn.id = 'menu-utility-toggle';
  stripBtn.type = 'button';
  stripBtn.addEventListener('click', () => handlers.onToggleUtilityBar?.());
  addField(tr(lang, '상단 도구줄', 'Utility Bar'), stripBtn);

  sections.appendChild(prefGroup);
  card.appendChild(sections);
  menuModal.appendChild(card);

  syncMenuValues(menuModal, state);
}
