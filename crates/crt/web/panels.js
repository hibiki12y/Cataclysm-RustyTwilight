/**
 * DOM panel renderers matching Cataclysm: Bright Nights C++ UI:
 * - `src/panels.cpp`: exact sidebar widget order (`labels`, `compact`, `classic`, `narrow`)
 * - `src/inventory_ui.cpp` / `src/crafting_gui.cpp`: 2-pane fullscreen ListPanel modals
 * - `src/character_display.cpp`: 6-box fullscreen `@` character sheet
 * - `src/overmap/overmap_ui.cpp`: fullscreen overmap frame
 * - Single-column `Esc` Pause Menu + Tabbed `Options` screen
 *
 * Security invariants:
 * - Uses textContent everywhere (zero raw HTML sinks).
 * - Zero inline styles and zero inline JS style mutations (strict CSP style-src 'self').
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
} from './protocol.js?v=cg2';

export const MAX_MODAL_DOM_ROWS = 512;
export const MAX_LOG_DOM_ROWS = 200;

const SIDEBAR_STYLE_IDS = Object.freeze(['labels', 'compact', 'classic', 'narrow']);
const BN_LIMB_ORDER = Object.freeze(['head', 'torso', 'arm_l', 'arm_r', 'leg_l', 'leg_r']);

/**
 * @param {string} lang
 * @param {string} ko
 * @param {string} en
 * @returns {string}
 */
function tr(lang, ko, en) {
  return isKorean(lang) ? ko : en;
}

// A tooltip alone leaves a symbol button's accessible name as "+", "?" or "≡".
function labelControl(control, label) {
  if (!control) return;
  control.title = label;
  control.setAttribute('aria-label', label);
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

function toneFgClass(tone) {
  return `bn-tone-${safeTone(tone)}`;
}

/**
 * Builds an exact BN 5-char limb/stamina bar (`|||||` + white `.` trailing dots).
 * @param {number} value
 * @param {number} max
 * @param {number} [width=5]
 * @param {boolean} [fractured=false]
 */
function renderBnBar(value, max, width = 5, fractured = false) {
  const safeMax = Math.max(1, Number.isFinite(max) && max > 0 ? max : 1);
  const safeVal = Math.max(0, Math.min(safeMax, Number.isFinite(value) ? value : 0));
  const pct = Math.round((safeVal / safeMax) * 100);
  const wrap = el('span', 'bn-bar');

  if (fractured) {
    const filled = Math.max(0, Math.min(width, Math.floor((safeVal / safeMax) * width)));
    wrap.appendChild(el('span', 'bn-fg-dgray', '#'.repeat(filled) + '='.repeat(width - filled)));
    return { node: wrap, pct };
  }

  if (safeVal === 0) {
    wrap.appendChild(el('span', 'bn-fg-dgray', '-'.repeat(width)));
    return { node: wrap, pct: 0 };
  }

  const filled = Math.max(1, Math.min(width, Math.round((safeVal / safeMax) * width)));
  const fillChar = pct >= 60 ? '|' : pct >= 25 ? ':' : '.';
  const cls =
    pct >= 80
      ? 'bn-fg-lgreen'
      : pct >= 60
        ? 'bn-fg-green'
        : pct >= 35
          ? 'bn-fg-yellow'
          : 'bn-fg-red';
  wrap.appendChild(el('span', cls, fillChar.repeat(filled)));
  if (filled < width) {
    wrap.appendChild(el('span', 'bn-fg-white', '.'.repeat(width - filled)));
  }
  return { node: wrap, pct };
}

/**
 * Formats stamina bar matching `src/output.cpp` cyan -> yellow -> red ramp.
 */
function renderStaminaBar(value, max, width = 5) {
  const safeMax = Math.max(1, Number.isFinite(max) && max > 0 ? max : 1);
  const safeVal = Math.max(0, Math.min(safeMax, Number.isFinite(value) ? value : 0));
  const pct = Math.round((safeVal / safeMax) * 100);
  const filled = safeVal === 0 ? 0 : Math.max(1, Math.min(width, Math.round((safeVal / safeMax) * width)));
  const cls =
    pct >= 75
      ? 'bn-fg-lcyan'
      : pct >= 50
        ? 'bn-fg-cyan'
        : pct >= 30
          ? 'bn-fg-yellow'
          : 'bn-fg-red';
  const wrap = el('span', 'bn-bar');
  if (filled > 0) wrap.appendChild(el('span', cls, '|'.repeat(filled)));
  if (filled < width) wrap.appendChild(el('span', 'bn-fg-white', '.'.repeat(width - filled)));
  return { node: wrap, pct };
}

/**
 * @param {any} pace
 * @returns {{ code: string, speed: number, cls: string }}
 */
function paceMoveBadge(pace) {
  if (!pace || typeof pace !== 'object') return { code: 'W', speed: 100, cls: 'bn-fg-gray' };
  const spd = Number.isFinite(pace.speed) ? pace.speed : 100;
  switch (pace.by) {
    case 'running':
      return { code: 'R', speed: spd, cls: 'bn-fg-red' };
    case 'driving':
      return { code: 'D', speed: spd, cls: 'bn-fg-lcyan' };
    case 'passenger':
      return { code: 'P', speed: spd, cls: 'bn-fg-lblue' };
    default:
      return { code: 'W', speed: spd, cls: 'bn-fg-gray' };
  }
}

function moraleSmiley(morale) {
  if (morale >= 40) return { face: ':D', cls: 'bn-fg-lgreen' };
  if (morale >= 10) return { face: ':)', cls: 'bn-fg-green' };
  if (morale > -10) return { face: ':|', cls: 'bn-fg-gray' };
  if (morale > -40) return { face: ':(', cls: 'bn-fg-yellow' };
  return { face: 'D:', cls: 'bn-fg-red' };
}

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

function shortLimbLabel(id, fallback, lang) {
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
    case 'torso': return 'TORSO';
    case 'arm_l': return 'L ARM';
    case 'arm_r': return 'R ARM';
    case 'leg_l': return 'L LEG';
    case 'leg_r': return 'R LEG';
    default: return (fallback || id).toUpperCase();
  }
}

function seasonLabel(season, lang) {
  switch (season) {
    case 'spring': return tr(lang, '봄', 'Spring');
    case 'summer': return tr(lang, '여름', 'Summer');
    case 'autumn': return tr(lang, '가을', 'Autumn');
    case 'winter': return tr(lang, '겨울', 'Winter');
    default: return '';
  }
}

function sortLimbsHeadFirst(limbs) {
  return [...limbs].sort((a, b) => {
    const ia = BN_LIMB_ORDER.indexOf(a.id);
    const ib = BN_LIMB_ORDER.indexOf(b.id);
    return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
  });
}

// Wounds belong to body parts, independently of timed effects. Infection
// can affect a limb that still has all its HP, even on the first turn.
function limbConditions(limb, lang) {
  const labels = [];
  if (limb.bleeding) labels.push(tr(lang, '출혈', 'Bleeding') + ' ' + limb.bleeding);
  if (limb.fractured) labels.push(tr(lang, '골절', 'Fractured'));
  if (limb.bitten) labels.push(tr(lang, '물림', 'Bitten'));
  if (limb.infected) labels.push(tr(lang, '감염', 'Infected'));
  if (limb.hp < limb.max_hp && !labels.length) labels.push(tr(lang, '부상', 'Injured'));
  if (limb.bandaged) labels.push(tr(lang, '붕대', 'Bandaged'));
  if (limb.disinfected) labels.push(tr(lang, '소독', 'Disinfected'));
  return labels;
}

function formatCarryPair(carry) {
  if (!carry) return null;
  const wCur = (Number(carry.weight_mg) || 0) / 1_000_000;
  const wMax = Math.max(0.1, (Number(carry.capacity_mg) || 0) / 1_000_000);
  const vCur = (Number(carry.volume_ml) || 0) / 1000;
  const vMax = (Number(carry.storage_ml) || 0) / 1000;
  const wCls = wCur > wMax ? 'bn-fg-red' : wCur > wMax * 0.75 ? 'bn-fg-yellow' : 'bn-fg-gray';
  const vCls = vCur > vMax * 0.85 ? 'bn-fg-red' : vCur > vMax * 0.65 ? 'bn-fg-yellow' : 'bn-fg-gray';
  return {
    wText: `${wCur.toFixed(1)}/${wMax.toFixed(1)}`,
    wCls,
    vText: `${vCur.toFixed(2)}/${vMax.toFixed(2)}`,
    vCls,
  };
}

function lightLabel(light, lang) {
  if (typeof light !== 'number') return null;
  if (light >= 40) return { text: tr(lang, '밝음', 'bright'), cls: 'bn-fg-yellow' };
  if (light >= 15) return { text: tr(lang, '흐림', 'cloudy'), cls: 'bn-fg-white' };
  if (light >= 5) return { text: tr(lang, '어두컴컴', 'shady'), cls: 'bn-fg-gray' };
  if (light >= 1) return { text: tr(lang, '어두움', 'dark'), cls: 'bn-fg-dgray' };
  return { text: tr(lang, '칠흑', 'very dark'), cls: 'bn-fg-dgray' };
}

function formatPowerShort(power) {
  if (!power || !(power.max > 0)) return { text: '--', cls: 'bn-fg-gray' };
  const pct = (power.value / power.max) * 100;
  const cls = pct >= 50 ? 'bn-fg-lblue' : pct >= 33 ? 'bn-fg-yellow' : 'bn-fg-red';
  const text = power.value >= 1000 ? `${Math.round(power.value / 1000)}kJ` : `${power.value}J`;
  return { text, cls };
}

function kvCell(label, value, valueCls = 'bn-fg-white', nodeValue = null) {
  const cell = el('div', 'bn-cell');
  cell.appendChild(el('span', 'bn-lbl', label));
  if (nodeValue) {
    cell.appendChild(nodeValue);
  } else {
    cell.appendChild(el('span', `bn-val ${valueCls}`.trim(), value));
  }
  return cell;
}

function qualitativeLegacyNeed(kind, value, lang, healthyKcal) {
  const info = classifyNeed(kind, value, lang, healthyKcal);
  let label = info.status;
  if (!label) {
    if (kind === 'hunger') label = tr(lang, '보통', 'Full');
    else if (kind === 'thirst') label = tr(lang, '적정', 'Hydrated');
    else label = tr(lang, '양호', 'Rested');
  }
  const cls = info.level === 'danger' ? 'bn-fg-red' : info.level === 'warn' ? 'bn-fg-yellow' : 'bn-fg-gray';
  return { text: label, cls };
}

function xtermClasses(span) {
  const classes = [];
  if (Number.isInteger(span?.fg) && span.fg >= 0 && span.fg <= 255) classes.push(`xt-fg-${span.fg}`);
  if (Number.isInteger(span?.bg) && span.bg >= 0 && span.bg <= 255) classes.push(`xt-bg-${span.bg}`);
  return classes;
}

function renderSpans(line, approxActive = false) {
  const frag = document.createDocumentFragment();
  if (!Array.isArray(line)) return frag;
  const spans = redactApproxClockSpans(line, approxActive);
  for (const span of spans) {
    const node = document.createElement('span');
    node.textContent = span?.text ?? '';
    const classes = xtermClasses(span);
    if (classes.length > 0) {
      node.className = classes.join(' ');
    }
    frag.appendChild(node);
  }
  return frag;
}

export function windowedSlice(rows, selectedIndex, maxRows = MAX_MODAL_DOM_ROWS) {
  if (!Array.isArray(rows) || rows.length <= maxRows) {
    return Array.isArray(rows) ? rows : [];
  }
  const anchor = selectedIndex >= 0 ? selectedIndex : 0;
  const half = Math.floor(maxRows / 2);
  const start = Math.max(0, Math.min(rows.length - maxRows, anchor - half));
  return rows.slice(start, start + maxRows);
}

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

export function syncLocaleOptions(select, locales, active) {
  if (!select) return;
  const list = Array.isArray(locales) && locales.length > 0 ? locales : LOCALES;
  const labelFor = (entry) => (entry.available === false ? `${entry.name} (EN)` : entry.name);
  const needsRebuild =
    select.options.length !== list.length ||
    list.some((entry, i) => {
      const value = normalizeLocale(entry.id) ?? entry.id;
      return select.options[i]?.value !== value || select.options[i]?.textContent !== labelFor(entry);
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

function syncChoiceOptions(select, options, active) {
  const needsRebuild =
    select.options.length !== options.length ||
    options.some((opt, i) => select.options[i]?.value !== opt.value || select.options[i]?.textContent !== opt.label);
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
 * Updates the collapsible utility strip, sidebar hint-row buttons, and
 * transient floating viewport footer (zero floating chrome over the map when idle).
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

  els.viewportPane?.setAttribute('aria-label', tr(lang, '게임 화면', 'Game viewport'));
  els.bnSidebar?.setAttribute('aria-label', tr(lang, '상태 사이드바', 'Status sidebar'));
  const helpKey = canMutate && prefs?.keymap === 'crt' ? 'F1' : '?';
  const helpLabel = tr(lang, '도움말', 'Help');
  const help = helpLabel + ' (' + helpKey + ')';
  const menu = tr(lang, '메뉴 (Esc)', 'Menu (Esc)');
  if (els.hintHelp) {
    els.hintHelp.textContent = helpKey + ' ' + helpLabel;
    els.hintHelp.title = help;
    if (handlers.onOpenHelp) els.hintHelp.onclick = handlers.onOpenHelp;
  }
  if (els.hintLayout) {
    els.hintLayout.textContent = tr(lang, '} 레이아웃', '} Layout');
    els.hintLayout.title = tr(lang, '사이드바 레이아웃 변경 (})', 'Cycle sidebar layout (})');
    if (handlers.onCycleSidebarStyle) els.hintLayout.onclick = handlers.onCycleSidebarStyle;
  }
  if (els.hintMenu) {
    els.hintMenu.textContent = tr(lang, 'Esc 메뉴', 'Esc Menu');
    els.hintMenu.title = menu;
    if (handlers.onOpenMenu) els.hintMenu.onclick = handlers.onOpenMenu;
  }

  if (els.survivorRow) {
    const survivor = snapshot?.hud?.survivor;
    els.survivorRow.hidden = !survivor;
    if (survivor) {
      const blocked = !canMutate || snapshot.question || snapshot.lesson || snapshot.status?.slots?.selected != null;
      els.btnCharacter.textContent = '@\u00a0' + survivor;
      const shortcut = prefs?.keymap === 'crt' ? '%' : '@';
      els.btnCharacter.title = tr(lang, '캐릭터 정보', 'Character sheet') + ' (' + shortcut + ')';
      els.btnCharacter.disabled = Boolean(blocked || !['move', 'character'].includes(snapshot.mode));
      els.btnCharacter.onclick = handlers.onCharacter;
      els.btnActions.textContent = tr(lang, '행동', 'Actions');
      els.btnActions.hidden = !canMutate;
      els.btnActions.disabled = Boolean(blocked || snapshot.mode !== 'move');
      els.btnActions.onclick = handlers.onActions;
    }
  }

  if (els.roleBadge) {
    const isWatch = role === 'watch';
    els.roleBadge.hidden = !isWatch;
    els.roleBadge.textContent = tr(lang, '관전', 'WATCH');
    els.roleBadge.className = `badge ${isWatch ? 'badge-watch' : 'badge-player'}`;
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
    if (showLobby !== undefined) els.btnLobby.hidden = !showLobby;
    if (handlers.onLobby) els.btnLobby.onclick = handlers.onLobby;
  }
  if (els.btnLogout) {
    els.btnLogout.textContent = tr(lang, '로그아웃', 'Logout');
    if (showLogout !== undefined) els.btnLogout.hidden = !showLogout;
    if (handlers.onLogout) els.btnLogout.onclick = handlers.onLogout;
  }

  if (els.utilityToggle) {
    els.utilityToggle.setAttribute('aria-expanded', showStrip ? 'true' : 'false');
    labelControl(els.utilityToggle, tr(lang, '도구 모음 열기/닫기', 'Toggle toolbar'));
    if (handlers.onToggleUtilityBar) els.utilityToggle.onclick = handlers.onToggleUtilityBar;
  }

  if (els.utilityStrip) {
    els.utilityStrip.hidden = !showStrip;
    els.utilityStrip.setAttribute('aria-label', tr(lang, '도구 모음', 'Toolbar'));
  }
  if (els.tilesetSelect) {
    labelControl(els.tilesetSelect, tr(lang, '타일셋 (F6)', 'Tileset (F6)'));
    syncTilesetOptions(/** @type {HTMLSelectElement} */ (els.tilesetSelect), tilesets, prefs?.tileset);
  }
  if (els.langSelect) {
    labelControl(els.langSelect, tr(lang, '언어 (F2)', 'Language (F2)'));
    syncLocaleOptions(/** @type {HTMLSelectElement} */ (els.langSelect), locales, lang);
  }
  labelControl(els.zoomOut, tr(lang, '축소', 'Zoom out'));
  labelControl(els.zoomIn, tr(lang, '확대', 'Zoom in'));
  if (els.zoomValue) els.zoomValue.textContent = `${ZOOMS[prefs?.zoom] ?? 48}px`;
  if (els.cameraToggle) {
    els.cameraToggle.title = tr(lang, '카메라 추적 / 고정 (F5)', 'Toggle follow camera (F5)');
    els.cameraToggle.textContent = prefs?.fixed_camera
      ? tr(lang, '고정 (F5)', 'Fixed (F5)')
      : tr(lang, '추적 (F5)', 'Follow (F5)');
  }
  if (els.cameraCenter) {
    els.cameraCenter.textContent = tr(lang, '중앙', 'Center');
    els.cameraCenter.title = tr(lang, '카메라 중앙 정렬 (Home)', 'Center camera (Home)');
  }
  const volume = tr(lang, '효과음 음량', 'Sound volume');
  if (els.volumeControl) els.volumeControl.title = volume;
  els.volumeSlider?.setAttribute('aria-label', volume);
  if (els.volumeIcon) els.volumeIcon.textContent = (prefs?.volume ?? 0) > 0 ? '♪' : '✕';
  if (els.volumeSlider && /** @type {HTMLInputElement} */ (els.volumeSlider).value !== String(prefs?.volume ?? 50)) {
    /** @type {HTMLInputElement} */ (els.volumeSlider).value = String(prefs?.volume ?? 50);
  }
  labelControl(els.btnStripHelp, help);
  labelControl(els.btnStripMenu, menu);
  if (els.btnStripHelp && handlers.onOpenHelp) els.btnStripHelp.onclick = handlers.onOpenHelp;
  if (els.btnStripMenu && handlers.onOpenMenu) els.btnStripMenu.onclick = handlers.onOpenMenu;
  if (els.hudSeed) {
    const seed = canMutate ? snapshot?.hud?.seed : null;
    els.hudSeed.textContent = seed != null ? `${tr(lang, '시드', 'SEED')} ${seed}` : '';
  }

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
  } else if (snapshot.map && hud?.survivor && isDead(snapshot)) {
    // On a phone the sidebar's objective is below the fold.
    statusText = snapshot.screen?.objective?.find(span => span.text?.trim())?.text.trim()
      || tr(lang, '사망했습니다.', 'You died.');
  } else if (snapshot.editing) {
    statusText = tr(lang, '입력 중 · Enter 완료 · Esc 취소', 'Editing · Enter submit · Esc cancel');
  } else if (noticeLine && hud?.reported) {
    statusText = noticeLine;
  } else if (role === 'watch') {
    statusText = tr(lang, '관전 모드 (읽기 전용)', 'Watch mode (read-only)');
  }

  const route = snapshot?.status?.route;
  const hasRoute = Boolean(route && Array.isArray(route.steps));

  if (els.noticeText) {
    els.noticeText.textContent = statusText;
    els.noticeText.className = `notice-text${refusedCode || state.tilesetError || isDead(snapshot) ? ' is-refused' : ''}`;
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

function isRedundantObjectiveLine(line, placeLabel, zoneLabel) {
  const norm = (s) => String(s ?? '').replace(/\s+/g, ' ').trim();
  let rest = norm(line);
  if (!rest) return true;
  for (const token of [placeLabel, zoneLabel]) {
    const clean = norm(token);
    if (clean) rest = norm(rest.split(clean).join(' '));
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
 * Renders the Cataclysm: BN sidebar matching `src/panels.cpp` row-for-row,
 * plus the floating `#look-overlay` box inside `#viewport-pane`.
 */
export function renderSidebar(els, state, handlers = {}) {
  const { snapshot, prefs } = state;
  const lang = prefs?.language ?? state.lang ?? 'ko';
  const sidebarStyle = coerceSidebarStyle(prefs?.sidebar_style);
  const inspect = state.inspectState ?? state.inspect ?? null;
  const hud = snapshot?.hud;
  const approxActive = Boolean(hud?.approx_clock && !hud?.clock);

  if (els.appShell) {
    els.appShell.dataset.sidebarStyle = sidebarStyle;
  }

  const placeLabel =
    hud?.place?.label || hud?.place?.zone || snapshot?.scene?.zone || tr(lang, '생존', 'SURVIVAL');
  const zoneLabel = hud?.place?.zone || snapshot?.scene?.zone || '';

  // 1) Limbs (HEAD first, 2x3 in labels, 3x2 in compact/narrow, 6-row in classic)
  if (els.bnLimbs) {
    els.bnLimbs.textContent = '';
    const limbs = Array.isArray(hud?.limbs) ? sortLimbsHeadFirst(hud.limbs) : [];
    if (limbs.length > 0) {
      for (const limb of limbs) {
        const row = el('div', 'limb-row');
        const hp = Number.isFinite(limb.hp) ? limb.hp : 0;
        const maxHp = Math.max(1, Number.isFinite(limb.max_hp) ? limb.max_hp : 1);
        const pct = Math.round((hp / maxHp) * 100);
        const labelCls = limb.bleeding
          ? 'limb-label bn-fg-red'
          : limb.infected
            ? 'limb-label bn-fg-lmagenta'
            : limb.bitten
              ? 'limb-label bn-fg-lblue'
              : limb.bandaged
                ? 'limb-label bn-fg-lgreen'
                : pct <= 25
                  ? 'limb-label bn-fg-red'
                  : pct < 75
                    ? 'limb-label bn-fg-yellow'
                    : 'limb-label bn-fg-gray';
        row.appendChild(el('span', labelCls, `${shortLimbLabel(limb.id, limb.label, lang)}:`));
        row.appendChild(renderBnBar(hp, maxHp, 5, Boolean(limb.fractured)).node);
        row.title = [`${limb.label ?? limb.id}: ${hp}/${maxHp}`, ...limbConditions(limb, lang)].join(' · ');
        els.bnLimbs.appendChild(row);
      }
    } else if (hud?.health) {
      const row = el('div', 'limb-row limb-fallback');
      row.appendChild(el('span', 'limb-label bn-fg-gray', hud.vitals_only ? tr(lang, '생명력:', 'HP:') : 'HP:'));
      row.appendChild(renderBnBar(hud.health.value, hud.health.max, 5, false).node);
      row.appendChild(el('span', 'bn-fg-gray', `${hud.health.value}/${hud.health.max}`));
      els.bnLimbs.appendChild(row);
    }
  }

  // 2) Char block (`draw_char_wide`: Sound/Mood/Focus and Stam/Speed/Move)
  if (els.bnChar) {
    els.bnChar.textContent = '';
    const sndNode = hud?.deaf
      ? el('span', 'bn-val bn-fg-red', tr(lang, '상실', 'DEAF'))
      : el('span', `bn-val ${(hud?.sound ?? 0) > 0 ? 'bn-fg-yellow' : 'bn-fg-gray'}`, `${hud?.sound ?? 0}`);
    const moraleVal = typeof hud?.morale === 'number' ? hud.morale : 0;
    const mInfo = moraleSmiley(moraleVal);
    const moodNode = el('span', `bn-val ${mInfo.cls}`, mInfo.face);
    moodNode.title = tr(lang, `기분: ${moraleVal}`, `Morale: ${moraleVal}`);
    const effFocus = typeof hud?.effective_focus === 'number' ? hud.effective_focus : hud?.focus ?? 100;
    const focusCls = effFocus < 25 ? 'bn-fg-red' : effFocus < 50 ? 'bn-fg-lred' : effFocus < 75 ? 'bn-fg-yellow' : effFocus < 100 ? 'bn-fg-gray' : effFocus < 125 ? 'bn-fg-white' : 'bn-fg-lgreen';
    const stamNode = hud?.stamina
      ? renderStaminaBar(hud.stamina.value, hud.stamina.max, 5).node
      : el('span', 'bn-val bn-fg-gray', '-----');
    const pace = paceMoveBadge(hud?.pace);
    const speedCls = pace.speed >= 75 ? 'bn-fg-lgreen' : pace.speed >= 50 ? 'bn-fg-yellow' : pace.speed >= 25 ? 'bn-fg-red' : 'bn-fg-lmagenta';
    const moveCost = typeof hud?.move_cost === 'number' ? hud.move_cost : 100;

    els.bnChar.appendChild(kvCell(tr(lang, '소리:', 'Sound:'), '', '', sndNode));
    els.bnChar.appendChild(kvCell(tr(lang, '기분:', 'Mood :'), '', '', moodNode));
    els.bnChar.appendChild(kvCell(tr(lang, '집중:', 'Focus:'), `${effFocus}`, focusCls));
    els.bnChar.appendChild(kvCell(tr(lang, '지구:', 'Stam :'), '', '', stamNode));
    els.bnChar.appendChild(kvCell(tr(lang, '속도:', 'Speed:'), `${pace.speed}`, speedCls));
    els.bnChar.appendChild(kvCell(tr(lang, '이동:', 'Move :'), `${moveCost}(${pace.code})`, pace.cls));
  }

  // 3) Stats block (`draw_stat_wide`: Str/Dex/Power and Int/Per/Safe)
  if (els.bnStats) {
    els.bnStats.textContent = '';
    const st = hud?.stats;
    if (st) {
      els.bnStats.hidden = false;
      const statCls = (cur, base) =>
        typeof base === 'number' ? (cur > base ? 'bn-fg-lgreen' : cur < base ? 'bn-fg-red' : 'bn-fg-white') : 'bn-fg-white';
      const pwr = formatPowerShort(hud?.power);
      const safeOn = Boolean(hud?.safe_mode?.enabled);
      els.bnStats.appendChild(kvCell(tr(lang, '근  :', 'Str  :'), `${st.strength}`, statCls(st.strength, st.strength_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '민  :', 'Dex  :'), `${st.dexterity}`, statCls(st.dexterity, st.dexterity_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '전력:', 'Power:'), pwr.text, pwr.cls));
      els.bnStats.appendChild(kvCell(tr(lang, '지  :', 'Int  :'), `${st.intelligence}`, statCls(st.intelligence, st.intelligence_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '감  :', 'Per  :'), `${st.perception}`, statCls(st.perception, st.perception_base)));
      els.bnStats.appendChild(
        kvCell(
          tr(lang, '안전:', 'Safe :'),
          hud?.safe_mode ? (safeOn ? tr(lang, '켬', 'On') : tr(lang, '끔', 'Off')) : '—',
          hud?.safe_mode ? (safeOn ? 'bn-fg-lgreen' : 'bn-fg-red') : 'bn-fg-gray',
        ),
      );
    } else {
      els.bnStats.hidden = true;
    }
  }

  // 4) Location block (`draw_loc_wide_map`: 6 rows left + inline 5x5 ASCII overmap right)
  if (els.bnPlace) {
    els.bnPlace.textContent = '';
    els.bnPlace.appendChild(el('span', 'bn-lbl', tr(lang, '장소:', 'Place: ')));
    els.bnPlace.appendChild(el('span', 'bn-fg-white bn-trunc', placeLabel));
  }
  if (els.bnCoords) {
    els.bnCoords.textContent = '';
    els.bnCoords.appendChild(el('span', 'bn-lbl', 'X,Y,Z: '));
    const xyz = hud?.place
      ? `${hud.place.x}, ${hud.place.y}, ${hud.place.z}`
      : snapshot?.scene?.player?.at
        ? `${snapshot.scene.player.at.x}, ${snapshot.scene.player.at.y}, ${snapshot.scene.floor ?? 0}`
        : '—';
    els.bnCoords.appendChild(el('span', 'bn-fg-white', xyz));
  }
  if (els.bnEnv) {
    els.bnEnv.textContent = '';
    const env = hud?.env;
    const isUnder = (hud?.place?.z ?? snapshot?.scene?.floor ?? 0) < 0;
    const skyRow = el('div', 'bn-loc-row');
    skyRow.appendChild(el('span', 'bn-lbl', tr(lang, '하늘:', 'Sky  : ')));
    skyRow.appendChild(
      el(
        'span',
        isUnder ? 'bn-fg-gray' : env?.acidic ? 'bn-fg-lmagenta' : 'bn-fg-white',
        isUnder ? tr(lang, '지하', 'Underground') : env?.weather ?? '—',
      ),
    );
    els.bnEnv.appendChild(skyRow);

    const light = lightLabel(hud?.light, lang);
    const lightRow = el('div', 'bn-loc-row');
    lightRow.appendChild(el('span', 'bn-lbl', tr(lang, '빛  :', 'Light: ')));
    lightRow.appendChild(el('span', light ? light.cls : 'bn-fg-gray', light ? light.text : '—'));
    els.bnEnv.appendChild(lightRow);

    const pad = (n) => String(n).padStart(2, '0');
    const dateRow = el('div', 'bn-loc-row');
    dateRow.appendChild(el('span', 'bn-lbl', tr(lang, '날짜:', 'Date : ')));
    const dayNum = env?.day ?? hud?.clock?.day ?? hud?.approx_clock?.day ?? 1;
    const dateText = env?.season
      ? `${seasonLabel(env.season, lang)}, ${dayNum}${tr(lang, '일', '')}`
      : tr(lang, `${dayNum}일차`, `day ${dayNum}`);
    dateRow.appendChild(el('span', 'bn-fg-gray', dateText));
    els.bnEnv.appendChild(dateRow);

    const timeRow = el('div', 'bn-loc-row');
    timeRow.appendChild(el('span', 'bn-lbl', tr(lang, '시간:', 'Time : ')));
    let timeText = '???';
    if (hud?.clock && (!env || env.has_watch !== false)) {
      timeText = `${pad(hud.clock.hour)}:${pad(hud.clock.minute)}:${pad(hud.clock.second)}`;
    } else if (hud?.approx_clock) {
      timeText = isUnder ? '???' : hud.approx_clock.label;
    } else if (env?.time_of_day) {
      timeText = env.time_of_day;
    } else if (typeof hud?.countdown_seconds === 'number') {
      const sec = Math.max(0, Math.trunc(hud.countdown_seconds));
      timeText = `${pad(Math.floor(sec / 60))}:${pad(sec % 60)}`;
    }
    timeRow.appendChild(el('span', 'bn-fg-white', timeText));
    els.bnEnv.appendChild(timeRow);
  }

  if (els.bnOvermap) {
    const om = snapshot?.overmap_mini;
    if (om && Array.isArray(om.tiles) && om.tiles.length > 0) {
      const cols = [3, 5, 7, 9].includes(om.width) ? om.width : 5;
      els.bnOvermap.hidden = false;
      els.bnOvermap.className = `bn-overmap om-cols-${cols}`;
      els.bnOvermap.textContent = '';
      for (const tile of om.tiles) {
        const cls = ['om-cell'];
        if (tile.here) cls.push('om-here');
        else if (tile.target) cls.push('om-target');
        else if (tile.mapped === false) cls.push('om-unmapped');
        else {
          const colors = xtermClasses(tile);
          if (colors.length) cls.push(...colors);
          else cls.push(toneFgClass(tile.tone));
        }
        const ch = tile.mapped === false && !tile.here
          ? (om.kind === 'scenario' ? '#' : '·') : (tile.glyph ?? ' ');
        const cell = el('span', cls.join(' '), ch);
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

  // 5) Wield & Style (`draw_weapon_labels`, always rendered)
  if (els.bnWield) {
    els.bnWield.textContent = '';
    const w = hud?.wielded;
    const wRow = el('div', 'bn-loc-row');
    wRow.appendChild(el('span', 'bn-lbl', tr(lang, '무기:', 'Wield: ')));
    if (w?.name) {
      const text = w.ammo
        ? `${w.name} (${w.ammo})`
        : w.ranged && w.dry
          ? `${w.name} (${tr(lang, '없음', 'EMPTY')})`
          : w.name;
      wRow.appendChild(el('span', w.dry ? 'bn-fg-gray bn-trunc' : 'bn-fg-white bn-trunc', text));
    } else {
      wRow.appendChild(el('span', 'bn-fg-gray', tr(lang, '맨손', 'None')));
    }
    els.bnWield.appendChild(wRow);

    const sRow = el('div', 'bn-loc-row');
    sRow.appendChild(el('span', 'bn-lbl', tr(lang, '무술:', 'Style: ')));
    sRow.appendChild(
      el(
        'span',
        hud?.martial_style ? 'bn-fg-gray bn-trunc' : 'bn-fg-dgray',
        hud?.martial_style ?? tr(lang, '없음', 'None'),
      ),
    );
    els.bnWield.appendChild(sRow);
  }

  // 6) Wgt / Vol (`draw_weightvolume_labels`)
  if (els.bnCarry) {
    els.bnCarry.textContent = '';
    const pair = formatCarryPair(hud?.carry);
    if (pair) {
      els.bnCarry.hidden = false;
      els.bnCarry.appendChild(kvCell(tr(lang, '무게:', 'Wgt  :'), pair.wText, pair.wCls));
      els.bnCarry.appendChild(kvCell(tr(lang, '부피:', 'Vol  :'), pair.vText, pair.vCls));
    } else {
      els.bnCarry.hidden = true;
    }
  }

  // 7) Needs (`draw_needs_labels`: colon-aligned plain BN text, zero green pill chips)
  if (els.bnNeeds) {
    els.bnNeeds.textContent = '';
    const ns = hud?.needs_status;
    const toneCls = (t) => (t === 'danger' ? 'bn-fg-red' : t === 'warn' ? 'bn-fg-yellow' : 'bn-fg-gray');
    const painVal = typeof hud?.pain === 'number' ? hud.pain : 0;
    const painText =
      painVal >= 60 ? tr(lang, '극심함', 'Agony')
        : painVal >= 40 ? tr(lang, '매우 아픔', 'Very painful')
          : painVal > 0 ? `${tr(lang, '통증', 'Pain')} ${painVal}`
            : '';
    const painCls = painVal >= 60 ? 'bn-fg-red' : painVal >= 40 ? 'bn-fg-lred' : painVal > 0 ? 'bn-fg-yellow' : 'bn-fg-gray';

    if (ns) {
      els.bnNeeds.appendChild(kvCell(tr(lang, '통증:', 'Pain :'), painText, painCls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '갈증:', 'Thirst:'), ns.thirst_label ?? '', toneCls(ns.thirst_tone)));
      els.bnNeeds.appendChild(kvCell(tr(lang, '피로:', 'Rest :'), ns.fatigue_label ?? '', toneCls(ns.fatigue_tone)));
      els.bnNeeds.appendChild(kvCell(tr(lang, '허기:', 'Hunger:'), ns.hunger_label ?? '', toneCls(ns.hunger_tone)));
      els.bnNeeds.appendChild(kvCell(tr(lang, '체온:', 'Heat :'), ns.body_temp_label ?? tr(lang, '쾌적', 'Comfy'), toneCls(ns.body_temp_tone)));
      if (ns.wetness_label) {
        els.bnNeeds.appendChild(kvCell(tr(lang, '습기:', 'Wet  :'), ns.wetness_label, ns.wetness >= 60 ? 'bn-fg-lblue' : 'bn-fg-cyan'));
      }
      if (ns.ill_label) {
        els.bnNeeds.appendChild(kvCell(tr(lang, '질병:', 'Ill  :'), ns.ill_label, 'bn-fg-red'));
      }
    } else if (hud?.needs) {
      const h = qualitativeLegacyNeed('hunger', hud.needs.hunger, lang, hud.needs.healthy_kcal);
      const t = qualitativeLegacyNeed('thirst', hud.needs.thirst, lang, undefined);
      const f = qualitativeLegacyNeed('fatigue', hud.needs.fatigue, lang, undefined);
      els.bnNeeds.appendChild(kvCell(tr(lang, '통증:', 'Pain :'), painText, painCls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '갈증:', 'Thirst:'), t.text, t.cls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '피로:', 'Rest :'), f.text, f.cls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '허기:', 'Hunger:'), h.text, h.cls));
    }
  }

  // 8) Real warnings/alerts only (suppress pure place+pace duplicate)
  if (els.bnAlerts) {
    els.bnAlerts.textContent = '';
    const rawObjective =
      plainLine(snapshot?.screen?.objective).trim() ||
      plainLine(snapshot?.screen?.body?.[0]?.line).trim();
    const cleanedObjective = redactApproxClockText(cleanObjectiveLine(rawObjective), approxActive);
    const objectiveLine = isRedundantObjectiveLine(cleanedObjective, placeLabel, zoneLabel) ? '' : cleanedObjective;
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
        els.bnAlerts.appendChild(
          el('span', `warning-pill ${extra}`.trim(), redactApproxClockText(text.trim(), approxActive)),
        );
      }
    }
    els.bnAlerts.hidden = els.bnAlerts.childNodes.length === 0;
  }

  // 9) Floating Look overlay inside viewport (never consumes sidebar height)
  if (els.lookOverlay) {
    if (inspect?.text && snapshot?.map && !snapshot?.list) {
      els.lookOverlay.hidden = false;
      if (els.inspectTitle) els.inspectTitle.textContent = tr(lang, '살펴보기', 'LOOK');
      if (els.inspectCoords) els.inspectCoords.textContent = `${inspect.x},${inspect.y}`;
      if (els.inspectText) els.inspectText.textContent = inspect.text;
    } else {
      els.lookOverlay.hidden = true;
    }
  }

  // 10) Vehicle HUD (only when driving/passenger)
  if (els.bnVehicle) {
    els.bnVehicle.textContent = '';
    const veh = hud?.vehicle_hud;
    if (veh) {
      els.bnVehicle.hidden = false;
      const head = el('div', 'bn-row-head');
      head.appendChild(el('span', 'bn-fg-lcyan', veh.name ?? tr(lang, '차량', 'Vehicle')));
      head.appendChild(
        el('span', veh.engine_on ? 'bn-fg-lgreen' : 'bn-fg-gray', veh.engine_on ? tr(lang, '시동', 'ON') : tr(lang, '정지', 'OFF')),
      );
      els.bnVehicle.appendChild(head);
      const line1 = [`${tr(lang, '속도', 'Spd')} ${veh.speed ?? 0}`];
      if (typeof veh.cruise === 'number') line1.push(`C:${veh.cruise}`);
      if (veh.lights_on) line1.push(tr(lang, '전조등', 'LGT'));
      if (veh.locked) line1.push(tr(lang, '잠김', 'LCK'));
      if (veh.alarm) line1.push(tr(lang, '경보', 'ALM'));
      els.bnVehicle.appendChild(el('div', 'bn-wield-line', line1.join(' · ')));
    } else {
      els.bnVehicle.hidden = true;
    }
  }

  // 11) Clean borderless Message Log (`draw_messages`)
  if (els.logTitle) {
    const key = canSendCommand(state.role) && prefs?.keymap === 'crt' ? '' : ' (P)';
    els.logTitle.textContent = tr(lang, '기록', 'Log') + key;
    els.logTitle.title = tr(lang, '전체 기록', 'Message log') + key;
    els.logTitle.onclick = handlers.onOpenLog ?? null;
  }
  if (els.messageLog) {
    const serverMsgs = Array.isArray(snapshot?.messages) && snapshot.messages.length > 0 ? snapshot.messages : null;
    const rawEntries = serverMsgs ?? (Array.isArray(state.logs) ? state.logs : []);
    const slice =
      rawEntries.length > MAX_LOG_DOM_ROWS ? rawEntries.slice(rawEntries.length - MAX_LOG_DOM_ROWS) : rawEntries;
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
        li.appendChild(el('span', 'log-count', ` x${entry.count}`));
      }
      els.messageLog.appendChild(li);
    }
    els.messageLog.scrollTop = els.messageLog.scrollHeight;
  }

  // 12) Bottom Compass (`draw_compass_padding`, hidden when empty)
  if (els.bnCompass) {
    els.bnCompass.textContent = '';
    const nearby = Array.isArray(snapshot?.nearby) ? snapshot.nearby : [];
    if (nearby.length > 0) {
      els.bnCompass.hidden = false;
      for (const ent of nearby.slice(0, 8)) {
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
}

/**
 * Renders the fullscreen BN 2-pane `ListPanel` (Inventory `;`, Crafting `&`,
 * Nearby `,`, Homestead `*`, Vehicle `^`, etc.) matching `src/inventory_ui.cpp`
 * and `src/crafting_gui.cpp`.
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
        parts.push(aim.target_hp != null ? `${aim.target_name} (${aim.target_hp} HP)` : aim.target_name);
      }
      if (aim.blocked) parts.push(tr(lang, '사선 차단', 'Line blocked'));
      const wrap = el('div', '');
      wrap.appendChild(el('span', 'mono bn-fg-yellow', parts.join(' · ')));
      if (aim.hint) wrap.appendChild(el('span', 'muted', ` — ${aim.hint}`));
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
  const prevInput = listModal.dataset.editKey === editKey ? listModal.querySelector('input.edit-input') : null;
  const keepValue = prevInput && document.activeElement === prevInput ? prevInput.value : null;

  listModal.textContent = '';
  listModal.dataset.editKey = editKey;

  // Header (`LINE_OXOX` rule below + right-aligned BN Weight/Volume stats)
  const header = el('div', 'modal-header');
  const titleWrap = el('div', 'modal-title-wrap');
  titleWrap.appendChild(el('span', 'modal-title', list.title));
  if (list.filter) titleWrap.appendChild(el('span', 'modal-meta bn-fg-yellow', ` / ${list.filter}`));
  header.appendChild(titleWrap);

  const rightHeader = el('div', 'modal-header-right');
  const showCarry = ['carried', 'inventory', 'nearby', 'items'].includes(snapshot.mode) || /소지품|휴대|주변|Inventory|Carried|Nearby/i.test(list.title ?? '');
  const carryPair = showCarry ? formatCarryPair(snapshot.hud?.carry) : null;
  if (carryPair) {
    const stat = el('span', 'modal-carry-stats');
    stat.appendChild(el('span', 'bn-fg-gray', tr(lang, '무게(kg): ', 'Weight(kg): ')));
    stat.appendChild(el('span', carryPair.wCls, carryPair.wText));
    stat.appendChild(el('span', 'bn-fg-gray', tr(lang, '   부피(L): ', '   Vol(L): ')));
    stat.appendChild(el('span', carryPair.vCls, carryPair.vText));
    rightHeader.appendChild(stat);
  }
  const selectedIndex = Array.isArray(list.rows) ? list.rows.findIndex((r) => r.selected) : -1;
  rightHeader.appendChild(el('span', 'modal-meta mono', `${selectedIndex >= 0 ? selectedIndex + 1 : 0}/${list.rows?.length ?? 0}`));
  const upBtn = el('button', 'legend-btn', '▲');
  upBtn.type = 'button';
  upBtn.disabled = !canMutate || !snapshot.scrollable;
  upBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'scroll', rows: -5 }));
  const downBtn = el('button', 'legend-btn', '▼');
  downBtn.type = 'button';
  downBtn.disabled = !canMutate || !snapshot.scrollable;
  downBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'scroll', rows: 5 }));
  rightHeader.appendChild(upBtn);
  rightHeader.appendChild(downBtn);
  header.appendChild(rightHeader);
  listModal.appendChild(header);

  if (list.passage && Array.isArray(list.passage.paragraphs) && list.passage.paragraphs.length > 0) {
    const passage = el('div', 'passage-box');
    for (const para of list.passage.paragraphs) passage.appendChild(el('div', '', para));
    listModal.appendChild(passage);
  }

  // BN 2-pane split body: left scrollable list + right detail inspector
  const split = el('div', 'list-split-body');
  const rowsWrap = el('div', 'list-scroll-wrap');
  const rows = Array.isArray(list.rows) ? list.rows : [];
  const visibleRows = windowedSlice(rows, selectedIndex, MAX_MODAL_DOM_ROWS);
  if (rows.length === 0) {
    rowsWrap.appendChild(el('div', 'muted list-empty', list.empty ?? tr(lang, '항목이 없습니다.', 'No entries.')));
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
      btn.appendChild(el('span', 'list-cursor', row.selected ? '»' : ' '));
      const cells = Array.isArray(row.cells) ? row.cells : [];
      cells.forEach((cellText, idx) => {
        btn.appendChild(el('span', idx === 0 ? 'list-cell-first' : 'list-cell-rest', cellText));
      });
      btn.addEventListener('click', () => {
        if (row.command) handlers.onCommand(row.command);
      });
      rowsWrap.appendChild(btn);
    }
  }
  split.appendChild(rowsWrap);

  const selectedRow = selectedIndex >= 0 ? rows[selectedIndex] : null;
  const detailPane = el('div', 'list-detail-pane');
  detailPane.appendChild(el('div', 'detail-pane-title bn-fg-yellow', tr(lang, '상세 정보', 'INFO')));
  if (selectedRow?.cells?.length) {
    detailPane.appendChild(el('div', 'detail-item-name bn-fg-white', selectedRow.cells.join('  ')));
  }
  if (selectedRow?.detail) {
    detailPane.appendChild(el('div', 'list-detail', selectedRow.detail));
  } else if (rows.length > 0) {
    detailPane.appendChild(el('div', 'muted', tr(lang, '선택 항목의 세부 정보가 없습니다.', 'No additional details.')));
  }
  split.appendChild(detailPane);
  listModal.appendChild(split);

  const selectedRowEl = rowsWrap.querySelector('.list-row.selected');
  if (selectedRowEl && typeof selectedRowEl.scrollIntoView === 'function') {
    selectedRowEl.scrollIntoView({ block: 'nearest' });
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

  // Bottom 1-line BN key legend footer
  const footer = el('div', 'modal-footer bn-legend-bar');
  const addLegend = (item) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'legend-btn';
    btn.disabled = !canMutate;
    if (item.key) btn.appendChild(el('span', 'bn-fg-yellow', formatLegendBadge(item.key)));
    btn.appendChild(el('span', '', ` ${item.label}`));
    btn.addEventListener('click', () => {
      if (item.pick) handlers.onCommand(item.pick);
    });
    footer.appendChild(btn);
  };
  for (const item of list.actions ?? []) addLegend(item);
  for (const item of snapshot.navigation ?? []) addLegend(item);
  const backBtn = document.createElement('button');
  backBtn.type = 'button';
  backBtn.className = 'legend-btn';
  backBtn.disabled = !canMutate;
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${tr(lang, '돌아가기', 'Back')}`));
  backBtn.addEventListener('click', handlers.onBack);
  footer.appendChild(backBtn);
  listModal.appendChild(footer);
}

function formatLegendBadge(key) {
  const k = formatShortcut(key);
  return k === '[' || k === ']' ? `'${k}'` : `[${k}]`;
}

/**
 * Renders the authentic BN 6-box `@` character sheet (`src/character_display.cpp`).
 */
function renderCharacterSheet(screenModal, snapshot, role, lang, handlers) {
  const cs = snapshot.character_sheet;
  const canMutate = canSendCommand(role);
  screenModal.hidden = false;
  screenModal.textContent = '';

  const shell = el('div', 'char-sheet');
  const top = el('div', 'char-sheet-top');
  top.appendChild(el('span', 'bn-fg-white', `${cs.name} (${cs.profession})`));
  const height = cs.height_cm ? ' · ' + cs.height_cm + ' cm' : '';
  top.appendChild(el('span', 'bn-fg-gray', `${cs.sex} · ${tr(lang, '나이', 'Age')} ${cs.age}${height} · ${cs.scenario} / ${cs.location}`));
  top.appendChild(el('span', 'bn-fg-lcyan', `XP ${cs.total_xp}`));
  shell.appendChild(top);

  const grid = el('div', 'char-sheet-grid');

  const mkBox = (title) => {
    const box = el('section', 'cs-box');
    box.appendChild(el('div', 'cs-box-title', title));
    const body = el('div', 'cs-box-body');
    box.appendChild(body);
    return { box, body };
  };

  // 1) STATS
  const bStats = mkBox(tr(lang, '능력치 · STATS', 'STATS'));
  const s = cs.stats ?? {};
  for (const [label, cur, base] of [
    [tr(lang, '근력', 'Strength'), s.strength, s.strength_base ?? s.strength],
    [tr(lang, '민첩', 'Dexterity'), s.dexterity, s.dexterity_base ?? s.dexterity],
    [tr(lang, '지능', 'Intelligence'), s.intelligence, s.intelligence_base ?? s.intelligence],
    [tr(lang, '지각', 'Perception'), s.perception, s.perception_base ?? s.perception],
  ]) {
    const row = el('div', 'cs-row');
    row.appendChild(el('span', 'bn-fg-gray', label));
    const cls = cur > base ? 'bn-fg-lgreen' : cur < base ? 'bn-fg-red' : 'bn-fg-white';
    row.appendChild(el('span', cls, `${cur} (${base})`));
    bStats.body.appendChild(row);
  }
  grid.appendChild(bStats.box);

  // 2) ENCUMBRANCE AND WARMTH
  const bEnc = mkBox(tr(lang, '구속도 및 체온 · ENCUMBRANCE', 'ENCUMBRANCE AND WARMTH'));
  for (const p of cs.encumbrance ?? []) {
    const row = el('div', 'cs-row');
    row.appendChild(el('span', 'bn-fg-gray', p.label));
    const eCls = p.encumb >= 70 ? 'bn-fg-red' : p.encumb >= 40 ? 'bn-fg-lred' : p.encumb >= 10 ? 'bn-fg-yellow' : 'bn-fg-gray';
    const right = el('span', '');
    right.appendChild(el('span', eCls, `${p.encumb}`));
    if (p.warmth_label) {
      right.appendChild(el('span', ` ${toneFgClass(p.warmth_tone)}`, ` ${p.warmth_label}`));
    }
    row.appendChild(right);
    bEnc.body.appendChild(row);
  }
  grid.appendChild(bEnc.box);

  // 3) SPEED
  const bSpd = mkBox(tr(lang, '속도 · SPEED', 'SPEED'));
  const sp = cs.speed ?? {};
  for (const [k, v, cls] of [
    [tr(lang, '현재 속도', 'Current speed'), `${sp.current_speed ?? 100}`, (sp.current_speed ?? 100) < 100 ? 'bn-fg-red' : 'bn-fg-lgreen'],
    [tr(lang, '이동 비용', 'Move cost'), `${sp.move_cost ?? 100}`, 'bn-fg-white'],
    [tr(lang, '통증', 'Pain'), `${sp.pain ?? 0}`, (sp.pain ?? 0) > 0 ? 'bn-fg-yellow' : 'bn-fg-gray'],
    [tr(lang, '감소 패널티', 'Speed penalty'), `${sp.speed_penalty ?? 0}`, (sp.speed_penalty ?? 0) > 0 ? 'bn-fg-red' : 'bn-fg-gray'],
    [tr(lang, '사기', 'Morale'), `${(sp.morale ?? 0) >= 0 ? `+${sp.morale ?? 0}` : sp.morale}`, (sp.morale ?? 0) >= 0 ? 'bn-fg-lgreen' : 'bn-fg-red'],
    [tr(lang, '집중력', 'Focus'), `${sp.focus ?? 100} (${sp.effective_focus ?? 100})`, 'bn-fg-lcyan'],
  ]) {
    const row = el('div', 'cs-row');
    row.appendChild(el('span', 'bn-fg-gray', k));
    row.appendChild(el('span', cls, v));
    bSpd.body.appendChild(row);
  }
  grid.appendChild(bSpd.box);

  // 4) TRAITS & BIONICS
  const bTraits = mkBox(tr(lang, '특성 · 특전 · 바이오닉', 'TRAITS, PERKS & BIONICS'));
  if (!cs.traits?.length && !cs.bionics?.length && !cs.perks?.length && !snapshot.hud?.martial_style) {
    bTraits.body.appendChild(el('div', 'muted', tr(lang, '없음', 'None')));
  } else {
    if (snapshot.hud?.martial_style) {
      bTraits.body.appendChild(el('div', 'bn-fg-lcyan', tr(lang, '사용 중인 무술', 'Active style') + ' · ' + snapshot.hud.martial_style));
    }
    for (const perk of cs.perks ?? []) bTraits.body.appendChild(el('div', 'bn-fg-lgreen', '◆ ' + perk));
    for (const t of cs.traits ?? []) bTraits.body.appendChild(el('div', 'bn-fg-white', `• ${t}`));
    for (const b of cs.bionics ?? []) {
      const text = `${b.name}${b.count > 1 ? ` ×${b.count}` : ''}${b.active ? ' [ON]' : ''}`;
      bTraits.body.appendChild(el('div', b.active ? 'bn-fg-lcyan' : 'bn-fg-gray', `+ ${text}`));
    }
  }
  grid.appendChild(bTraits.box);

  // 5) SKILLS
  const bSkills = mkBox(tr(lang, '기술 · SKILLS', 'SKILLS'));
  if ((cs.skills?.length ?? 0) === 0) {
    bSkills.body.appendChild(el('div', 'muted', tr(lang, '익힌 기술이 없습니다.', 'No skills yet.')));
  } else {
    for (const sk of cs.skills) {
      const row = el('div', 'cs-row');
      row.appendChild(el('span', 'bn-fg-white', sk.name));
      const prog = sk.level >= 10 ? 'MAX' : `${sk.practice}/${sk.required}`;
      row.appendChild(el('span', sk.practice > 0 ? 'bn-fg-lgreen' : 'bn-fg-gray', `${sk.level} (${prog})`));
      bSkills.body.appendChild(row);
    }
  }
  grid.appendChild(bSkills.box);

  // 6) EFFECTS & MORALE CAUSES
  const bEff = mkBox(tr(lang, '효과 및 기분 · EFFECTS & MORALE', 'EFFECTS & MORALE'));
  for (const limb of sortLimbsHeadFirst(snapshot.hud?.limbs ?? [])) {
    const labels = limbConditions(limb, lang);
    if (!labels.length) continue;
    const color = limb.bleeding || limb.fractured || limb.infected ? 'bn-fg-lred' : 'bn-fg-yellow';
    const hp = `${limb.label} ${limb.hp}/${limb.max_hp}`;
    bEff.body.appendChild(el('div', color, [hp, ...labels].join(' · ')));
  }
  if (!bEff.body.childElementCount && !cs.effects?.length && !cs.morale_causes?.length) {
    bEff.body.appendChild(el('div', 'muted', tr(lang, '특이 사항 없음', 'None')));
  } else {
    for (const ef of cs.effects ?? []) {
      const label = ef.part ? `${ef.name} (${ef.part})` : ef.name;
      const duration = ef.duration ? ' · ' + ef.duration : '';
      bEff.body.appendChild(el('div', 'bn-fg-yellow', `${label} [${ef.intensity}]${duration}`));
    }
    for (const mc of cs.morale_causes ?? []) {
      const row = el('div', 'cs-row');
      row.appendChild(el('span', 'bn-fg-gray', mc.label));
      row.appendChild(el('span', mc.points >= 0 ? 'bn-fg-lgreen' : 'bn-fg-red', `${mc.points >= 0 ? `+${mc.points}` : mc.points}`));
      bEff.body.appendChild(row);
    }
  }
  grid.appendChild(bEff.box);

  shell.appendChild(grid);

  const foot = el('div', 'modal-footer bn-legend-bar');
  const backBtn = document.createElement('button');
  backBtn.type = 'button';
  backBtn.className = 'legend-btn';
  backBtn.disabled = !canMutate;
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${tr(lang, '돌아가기', 'Back')}`));
  backBtn.addEventListener('click', handlers.onBack);
  foot.appendChild(backBtn);
  shell.appendChild(foot);

  screenModal.appendChild(shell);
}

// The terminal puts the terrain key after an unpainted gutter on each
// chart row. Move those spans into the web legend without a second copy
// of the atlas on the wire. Keep unrecognized screens intact.
function scenarioChart(rows) {
  const last = rows.at(-1);
  if (rows.length < 2 || rows.length > MAX_MODAL_DOM_ROWS || last.pick ||
      !plainLine(last.line).trimStart().startsWith('m / Esc ')) return null;
  const grid = [];
  const legend = [];
  for (const row of rows.slice(0, -1)) {
    if (row.pick || row.selected || !Array.isArray(row.line)) return null;
    const gutter = row.line.findIndex(span => span?.fg == null && span?.text === '   ');
    const line = gutter < 0 ? row.line : row.line.slice(0, gutter);
    if (!line.length || !line.every(span => Number.isInteger(span?.fg))) return null;
    grid.push({ line });
    if (gutter >= 0) legend.push(row.line.slice(gutter + 1));
  }
  return { grid, legend };
}

/**
 * Renders the xterm-256 Screen fallback (plus dedicated 6-box Character Sheet
 * and fullscreen Overmap wrapper).
 */
export function renderScreenModal(screenModal, snapshot, role, lang, handlers) {
  if (!snapshot || snapshot.map || snapshot.list) {
    screenModal.hidden = true;
    screenModal.textContent = '';
    return;
  }
  if (snapshot.mode === 'character' && snapshot.character_sheet) {
    renderCharacterSheet(screenModal, snapshot, role, lang, handlers);
    return;
  }

  const canMutate = canSendCommand(role);
  const approxActive = Boolean(snapshot.hud?.approx_clock && !snapshot.hud?.clock);
  const prepared = prepareScreenModal(snapshot, lang);
  const isOvermap = snapshot.mode === 'overmap';
  const scenario = isOvermap && snapshot.overmap_mini?.kind === 'scenario';
  const chart = scenario ? scenarioChart(prepared.rows) : null;
  screenModal.hidden = false;
  screenModal.textContent = '';

  const header = el('div', 'modal-header');
  const titleEl = el('div', 'modal-title');
  titleEl.appendChild(renderSpans(prepared.titleSpans, approxActive));
  header.appendChild(titleEl);
  screenModal.appendChild(header);

  const bodyWrap = el('div', isOvermap ? 'overmap-split' : 'screen-body-wrap');
  if (chart) bodyWrap.className += ' scenario-chart';
  const pre = el('div', 'screen-pre');
  if (prepared.noticeSpans) {
    const noticeRow = el('div', 'screen-line');
    noticeRow.appendChild(renderSpans(prepared.noticeSpans, approxActive));
    pre.appendChild(noticeRow);
  }
  const rows = chart?.grid ?? prepared.rows;
  const screenSelectedIdx = rows.findIndex((r) => r.selected);
  for (const row of windowedSlice(rows, screenSelectedIdx, MAX_MODAL_DOM_ROWS)) {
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
  bodyWrap.appendChild(pre);

  if (isOvermap) {
    const side = el('aside', 'overmap-legend');
    side.appendChild(el('div', 'detail-pane-title bn-fg-yellow',
      chart ? tr(lang, '지도 범례', 'LEGEND') : tr(lang, '오버맵 정보', 'OVERMAP')));
    const place = snapshot.hud?.place;
    if (place) {
      side.appendChild(el('div', 'bn-fg-white', place.label || place.zone));
      side.appendChild(el('div', 'bn-fg-gray', `X:${place.x} Y:${place.y} Z:${place.z}`));
    }
    if (place?.z < 0) {
      side.appendChild(el('div', 'bn-fg-gray', tr(lang, '지하', 'Underground')));
    } else if (snapshot.hud?.env?.weather) {
      side.appendChild(el('div', 'bn-fg-lcyan', snapshot.hud.env.weather));
    }
    if (chart) {
      const key = el('div', 'om-terrain-key');
      for (const line of chart.legend) {
        const entry = el('div', 'om-terrain-label');
        entry.appendChild(renderSpans(line, approxActive));
        key.appendChild(entry);
      }
      side.appendChild(key);
    }
    if (canMutate) {
      const keys = [scenario ? tr(lang, 'm / Esc  지도 닫기', 'm / Esc  Close map')
        : tr(lang, 'M / Esc  지도 닫기', 'M / Esc  Close map')];
      if (!scenario && snapshot.hud?.survivor && !snapshot.hud.finished && place?.z === 0 && !snapshot.hud.vehicle_hud) {
        keys.push(tr(lang, '지도를 닫은 뒤', 'After closing the map'),
          tr(lang, 'G  출구 선택', 'G  Cycle exits'),
          tr(lang, '>  선택한 출구로 이동', '>  Walk to selected exit'));
      }
      side.appendChild(el('div', 'om-legend-sep muted', keys.join('\n')));
    }
    bodyWrap.appendChild(side);
  }
  screenModal.appendChild(bodyWrap);

  const footer = el('div', 'modal-footer bn-legend-bar');
  for (const item of snapshot.navigation ?? []) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'legend-btn';
    btn.disabled = !canMutate;
    if (item.key) btn.appendChild(el('span', 'bn-fg-yellow', formatLegendBadge(item.key)));
    btn.appendChild(el('span', '', ` ${item.label}`));
    btn.addEventListener('click', () => {
      if (item.pick) handlers.onCommand(item.pick);
    });
    footer.appendChild(btn);
  }
  const backBtn = document.createElement('button');
  backBtn.type = 'button';
  backBtn.className = 'legend-btn';
  backBtn.disabled = !canMutate;
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${tr(lang, '돌아가기', 'Back')}`));
  backBtn.addEventListener('click', handlers.onBack);
  footer.appendChild(backBtn);
  screenModal.appendChild(footer);
}

function isDead(snapshot) {
  return Boolean(snapshot?.hud?.finished && snapshot.hud.health?.value === 0);
}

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
    card.appendChild(el('p', 'dialog-detail bn-fg-yellow', tr(lang, '기존 저장을 덮어쓸까요? 저장을 다시 누르세요.', 'Overwrite this save? Press Save again to confirm.')));
  } else if (slots.pending === 'read') {
    card.appendChild(el('p', 'dialog-detail bn-fg-yellow', tr(lang, '저장하지 않은 진행이 사라집니다. 불러오기를 다시 누르세요.', 'Discard unsaved progress? Press Load again to confirm.')));
  }

  const actions = el('div', 'dialog-actions');
  const saveBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'P 저장', 'Save'));
  saveBtn.type = 'button';
  saveBtn.disabled = !canMutate || isDead(snapshot);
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

export function renderHelpModal(helpModal, open, lang, keymapMode = 'bn', handlers, textOnly = false) {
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
  card.appendChild(el('h2', 'dialog-title', tr(lang, `조작 도움말 (${modeLabel})`, `Controls & Keybindings (${modeLabel})`)));
  const grid = el('div', 'help-grid');
  const entries = mode === 'bn'
    ? [
        ['hjklyubn / 1-9', tr(lang, '8방향 이동 (방향키/넘패드)', '8-way move (Arrows/Numpad)')],
        ['. / 5', tr(lang, '대기 (운전 중 제동)', 'Wait (brake when driving)')],
        ['> / <', tr(lang, '계단 내려가기 / 올라가기', 'Stairs down / up')],
        ['i', tr(lang, '소지품 (상호작용 목록)', 'Inventory (interactive list)')],
        ['g / ,', tr(lang, '주변 줍기', 'Pick up / Nearby')],
        ...(cb?.scenario ? [['G', tr(lang, '근처 차량 잡기 / 이동', 'Grab / move a nearby vehicle')]] : []),
        ['x / ; / e', tr(lang, '살펴보기 / 조사 모드', 'Look / Examine')],
        ['m', tr(lang, '오버맵', 'Overmap')],
        ...(cb?.scenario ? [
          ['M', tr(lang, '임무와 이웃', 'Missions & community')],
          ['C', tr(lang, '주변 생존자와 대화', 'Talk to a nearby survivor')],
          ['p / [', tr(lang, '능력 (B 바이오닉, V 변이)', 'Powers (B bionics, V mutations)')],
          ['R', tr(lang, '소지품에서 책을 고른 뒤 B로 읽기', 'Select a book in inventory, then B to read')],
        ] : []),
        ['@', tr(lang, '캐릭터 정보 (6-박스)', 'Character sheet (6-box)')],
        ['&', tr(lang, '제작', 'Crafting')],
        [cb?.scenario ? '*' : '* / s', tr(lang, '건설 / 거점', 'Construction / Homestead')],
        ...(cb?.scenario ? [['s', tr(lang, '강타 (방향을 고른 뒤 Enter)', 'Smash (choose a direction, then Enter)')]] : []),
        ['f / t', tr(lang, '조준 / 발사', 'Aim / Fire')],
        ['B', tr(lang, '전술 / 해체', 'Tactics / Butcher')],
        ['o / c', tr(lang, '문 열기 / 닫기', 'Open / Close door')],
        ['| / $', tr(lang, '휴식 / 수면', 'Wait / Sleep')],
        ['^', tr(lang, '차량 조작', 'Vehicle menu')],
        ['"', tr(lang, '걷기 / 달리기 전환', 'Walk / Run toggle')],
        ['P', tr(lang, '메시지 기록', 'Message log')],
        ['S / F3', tr(lang, '저장 슬롯', 'Save slots')],
        ['}', tr(lang, '사이드바 스타일 순환', 'Cycle sidebar style')],
        ['Enter', tr(lang, '행동 메뉴', 'Action menu')],
        ['? / F1', tr(lang, '도움말 열기/닫기', 'Toggle help')],
        [textOnly ? 'F2 / F5' : 'F2 / F5 / F6', textOnly ? tr(lang, '언어 / 카메라', 'Language / Camera') : tr(lang, '언어 / 카메라 / 타일셋', 'Language / Camera / Tileset')],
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
        ...(cb?.scenario ? [['M', tr(lang, '임무와 이웃', 'Missions & community')]] : []),
        ['@ / % / |', tr(lang, '전술 / 캐릭터 / 건설', 'Tactics / Character / Build')],
        ['o / c / .', tr(lang, '문 열기 / 닫기 / 대기', 'Open / Close / Wait')],
        ['P', tr(lang, '메시지 기록', 'Message log')],
        ['Esc', tr(lang, '창 닫기 / 메뉴', 'Back / Game menu')],
      ];
  for (const [k, desc] of entries) {
    if (textOnly && k === 'F6') continue;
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
  const slice = list.length > MAX_MODAL_DOM_ROWS ? list.slice(list.length - MAX_MODAL_DOM_ROWS) : list;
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
        li.appendChild(el('span', 'log-count', ` x${entry.count}`));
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
      // The generated game's menu handles m and M as distinct shortcuts.
      if (item.key) {
        const direct = snapshot.overmap_mini?.kind === 'scenario' && /^[a-z]$/.test(item.key);
        btn.appendChild(el('span', 'action-key', direct ? item.key : formatShortcut(item.key)));
      }
      let label = item.label ?? '';
      if (item.key === '!' && snapshot?.map && snapshot?.mode === 'move') {
        label = snapshot.hud?.pace?.by === 'running' ? tr(lang, '걷기', 'Walk') : tr(lang, '달리기', 'Run');
      }
      btn.appendChild(el('span', '', label));
      btn.addEventListener('click', () => {
        if (item.pick) handlers?.onCommand?.(item.pick);
      });
      listWrap.appendChild(btn);
    });
  }
  card.appendChild(listWrap);

  const closeBtn = el('button', 'control-btn dialog-btn', tr(lang, 'Esc 닫기', 'Esc Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => handlers?.onClose?.());
  card.appendChild(closeBtn);
  actionMenuModal.appendChild(card);
  listWrap.querySelector('.action-menu-row.selected')?.scrollIntoView?.({ block: 'nearest' });
}

function syncOptionsValues(menuModal, state) {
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
    camBtn.textContent = prefs?.fixed_camera ? tr(lang, '고정 (F5)', 'Fixed (F5)') : tr(lang, '추적 (F5)', 'Follow (F5)');
  }

  const volIcon = menuModal.querySelector('#menu-volume-icon');
  if (volIcon) volIcon.textContent = (prefs?.volume ?? 0) > 0 ? '♪' : '✕';

  const volSlider = /** @type {HTMLInputElement | null} */ (menuModal.querySelector('#menu-volume-slider'));
  if (volSlider && document.activeElement !== volSlider && volSlider.value !== String(prefs?.volume ?? 50)) {
    volSlider.value = String(prefs?.volume ?? 50);
  }

  const spSel = /** @type {HTMLSelectElement | null} */ (menuModal.querySelector('#menu-soundpack-select'));
  if (spSel) {
    const packs = Array.isArray(state.soundpacks) ? state.soundpacks : [];
    const options = [
      ...packs.map((p) => ({ value: p.id, label: p.view || p.name || p.id })),
      { value: 'synth', label: tr(lang, '내장 신스 (Synth)', 'Built-in Synth') },
    ];
    const activePack = state.activeSoundpack || state.defaultSoundpack || 'synth';
    syncChoiceOptions(spSel, options, activePack);
  }

  const musicBtn = menuModal.querySelector('#menu-music-toggle');
  if (musicBtn) {
    const musicOn = prefs?.music !== false;
    musicBtn.textContent = musicOn ? tr(lang, '켜짐', 'On') : tr(lang, '꺼짐', 'Off');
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
 * Returns the compact single-column BN Esc Pause Menu entries.
 */
export function buildPauseMenuItems(state, handlers) {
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
  const canLoad = used ? used.some(Boolean) : hasSnapshot;
  const showLobby =
    state.showLobby !== undefined ? Boolean(state.showLobby) : state.roomId != null && !state.gateway;
  const showLogout = state.showLogout !== undefined ? Boolean(state.showLogout) : Boolean(state.gateway);

  const items = [
    { key: 'Esc', label: tr(lang, '계속하기', 'Resume'), disabled: false, cls: '', run: handlers.onResume },
    { key: 'o', label: tr(lang, '설정...', 'Options...'), disabled: false, cls: '', run: handlers.onOpenOptions },
    { key: '?', label: tr(lang, '단축키 / 도움말', 'Help / Keybindings'), disabled: false, cls: '', run: handlers.onHelp },
    { key: 'P', label: tr(lang, '메시지 기록', 'Message Log'), disabled: false, cls: '', run: handlers.onLog },
    { key: 'F3', label: tr(lang, '저장 슬롯', 'Save Slots'), disabled: !canMutate || !hasSnapshot, cls: '', run: handlers.onSlots },
    { key: 's', label: tr(lang, `저장 (#${activeSlot + 1})`, `Save (#${activeSlot + 1})`), disabled: !canMutate || !hasSnapshot || isDead(state.snapshot), cls: '', run: handlers.onSave },
    { key: 'l', label: tr(lang, '불러오기', 'Load'), disabled: !canMutate || !hasSnapshot || !canLoad, cls: '', run: handlers.onLoad },
  ];
  if (showLobby) items.push({ key: 'b', label: tr(lang, '로비로 돌아가기', 'Return to Lobby'), disabled: false, cls: '', run: handlers.onLobby });
  if (showLogout) items.push({ key: 'x', label: tr(lang, '로그아웃', 'Logout'), disabled: false, cls: '', run: handlers.onLogout });
  items.push({ key: 'r', label: tr(lang, '다시 시작', 'Restart'), disabled: !canMutate || !hasSnapshot, cls: 'bn-fg-yellow', run: handlers.onRestart });
  const quitLabel = showLobby && !state.snapshot?.hud?.finished
    ? tr(lang, '저장 후 종료', 'Save and quit') : tr(lang, '종료', 'Quit');
  items.push({ key: 'q', label: quitLabel, disabled: !canMutate || !hasSnapshot, cls: 'bn-fg-red', run: handlers.onQuit });
  return items;
}

/**
 * Renders the single-column BN `Esc` Pause Menu OR the tabbed BN `Options` screen.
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
  const view = state.menuView === 'options' ? 'options' : 'pause';
  const tab = ['ui', 'gfx', 'audio'].includes(state.optionsTab) ? state.optionsTab : 'ui';
  const menuIndex = Number.isInteger(state.menuIndex) ? state.menuIndex : 0;

  menuModal.hidden = false;

  if (view === 'pause') {
    menuModal.dataset.structKey = '';
    menuModal.textContent = '';
    const card = el('div', 'dialog-card bn-pause-card');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    card.appendChild(el('h2', 'dialog-title', tr(lang, '일시 정지', 'Main Menu')));

    const list = el('div', 'bn-pause-list');
    const items = buildPauseMenuItems(state, handlers);
    items.forEach((item, idx) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bn-pause-row${idx === menuIndex ? ' selected' : ''} ${item.cls}`.trim();
      btn.disabled = Boolean(item.disabled);
      btn.appendChild(el('span', 'bn-pause-key', item.key));
      btn.appendChild(el('span', 'bn-pause-label', item.label));
      btn.addEventListener('click', () => item.run?.());
      list.appendChild(btn);
    });
    card.appendChild(list);
    menuModal.appendChild(card);
    list.querySelector('.bn-pause-row.selected')?.scrollIntoView?.({ block: 'nearest' });
    return;
  }

  // Tabbed BN Options screen
  const packCount = Array.isArray(state.soundpacks) ? state.soundpacks.length : 0;
  const structKey = `options|${lang}|${tab}|${state.textOnly ? 1 : 0}|${packCount}`;
  if (menuModal.dataset.structKey === structKey && menuModal.firstChild) {
    syncOptionsValues(menuModal, state);
    return;
  }
  menuModal.dataset.structKey = structKey;
  menuModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide bn-options-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '환경 설정 · OPTIONS', 'OPTIONS')));

  const tabs = el('div', 'bn-opt-tabs');
  for (const [id, label] of [
    ['ui', tr(lang, '인터페이스', 'Interface')],
    ['gfx', tr(lang, '그래픽', 'Graphics')],
    ['audio', tr(lang, '오디오 / 조작', 'Audio / Keys')],
  ]) {
    const tBtn = el('button', `bn-opt-tab${tab === id ? ' active' : ''}`, label);
    tBtn.type = 'button';
    tBtn.addEventListener('click', () => handlers.onOptionsTab?.(id));
    tabs.appendChild(tBtn);
  }
  card.appendChild(tabs);

  const body = el('div', 'bn-opt-body');
  const addField = (label, control) => {
    const row = el('div', 'menu-field');
    const caption = el(control.id ? 'label' : 'span', 'menu-field-label', label);
    if (control.id) caption.htmlFor = control.id;
    row.appendChild(caption);
    row.appendChild(control);
    body.appendChild(row);
  };

  if (tab === 'ui') {
    const langSel = document.createElement('select');
    langSel.id = 'menu-lang-select';
    langSel.className = 'control-select menu-select';
    langSel.addEventListener('change', () => handlers.onLanguage?.(langSel.value));
    addField(tr(lang, '언어 (F2)', 'Language (F2)'), langSel);

    const sideSel = document.createElement('select');
    sideSel.id = 'menu-sidebar-style';
    sideSel.className = 'control-select menu-select';
    sideSel.addEventListener('change', () => handlers.onSidebarStyle?.(sideSel.value));
    addField(tr(lang, '사이드바 스타일 (})', 'Sidebar Style (})'), sideSel);

    const stripBtn = el('button', 'control-btn', '');
    stripBtn.id = 'menu-utility-toggle';
    stripBtn.type = 'button';
    stripBtn.addEventListener('click', () => handlers.onToggleUtilityBar?.());
    addField(tr(lang, '상단 도구줄', 'Utility Bar'), stripBtn);
  } else if (tab === 'gfx') {
    if (!state.textOnly) {
      const tilesetSel = document.createElement('select');
      tilesetSel.id = 'menu-tileset-select';
      tilesetSel.className = 'control-select menu-select';
      tilesetSel.addEventListener('change', () => handlers.onTileset?.(tilesetSel.value));
      addField(tr(lang, '타일셋 (F6)', 'Tileset (F6)'), tilesetSel);
    }

    const zoomGroup = el('div', 'control-group');
    const zOut = el('button', 'control-btn icon-btn', '−');
    labelControl(zOut, tr(lang, '축소', 'Zoom out'));
    zOut.id = 'menu-zoom-out';
    zOut.type = 'button';
    zOut.addEventListener('click', () => handlers.onZoomOut?.());
    const zVal = el('span', 'zoom-readout mono', `${ZOOMS[state.prefs?.zoom] ?? 48}px`);
    zVal.id = 'menu-zoom-value';
    const zIn = el('button', 'control-btn icon-btn', '+');
    labelControl(zIn, tr(lang, '확대', 'Zoom in'));
    zIn.id = 'menu-zoom-in';
    zIn.type = 'button';
    zIn.addEventListener('click', () => handlers.onZoomIn?.());
    zoomGroup.appendChild(zOut);
    zoomGroup.appendChild(zVal);
    zoomGroup.appendChild(zIn);
    addField(tr(lang, '확대 / 축소', 'Zoom'), zoomGroup);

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
    addField(tr(lang, '카메라 (F5 / Home)', 'Camera (F5 / Home)'), camRow);
  } else {
    const keySel = document.createElement('select');
    keySel.id = 'menu-keymap-select';
    keySel.className = 'control-select menu-select';
    keySel.addEventListener('change', () => handlers.onKeymapMode?.(keySel.value));
    addField(tr(lang, '키맵 모드', 'Keymap Mode'), keySel);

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
    const volume = tr(lang, '효과음 음량', 'Sound volume');
    volSlider.setAttribute('aria-label', volume);
    addField(volume, volWrap);

    if (packCount > 0) {
      const spSel = document.createElement('select');
      spSel.id = 'menu-soundpack-select';
      spSel.className = 'control-select menu-select';
      spSel.addEventListener('change', () => handlers.onSoundpack?.(spSel.value));
      addField(tr(lang, '사운드팩', 'Soundpack'), spSel);

      const musicBtn = document.createElement('button');
      musicBtn.id = 'menu-music-toggle';
      musicBtn.type = 'button';
      musicBtn.className = 'control-btn';
      musicBtn.addEventListener('click', () => handlers.onToggleMusic?.());
      addField(tr(lang, '배경 음악', 'Background Music'), musicBtn);
    }
  }

  card.appendChild(body);

  const foot = el('div', 'modal-footer bn-legend-bar');
  const backBtn = document.createElement('button');
  backBtn.type = 'button';
  backBtn.className = 'legend-btn';
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${tr(lang, '일시 정지 메뉴로', 'Back to Menu')}`));
  backBtn.addEventListener('click', () => handlers.onBackToPause?.());
  foot.appendChild(backBtn);
  const tabHint = el('span', 'muted', tr(lang, '[←/→ / Tab] 탭 전환', '[←/→ / Tab] Switch tab'));
  foot.appendChild(tabHint);
  card.appendChild(foot);

  menuModal.appendChild(card);
  syncOptionsValues(menuModal, state);
}
