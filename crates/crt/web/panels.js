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
  autoNoteChoice,
  bnAction,
  dialogueQuickActions,
  editableBinding,
  examineUilist,
  rebindGameplay,
  resolveGameplayKey,
  resolveWatcherKeyAction,
  ZONE_KEYS,
  ruleManagerKeys,
  tabChoice,
  ARMOR_KEYS,
  campaignItemWindow,
  canSendCommand,
  classifyNeed,
  cleanObjectiveLine,
  formatShortcut,
  inspectingVehicle,
  isKorean,
  isRedundantVitalsNotice,
  isTuiKeybindLine,
  LOCALES,
  lookCursorFocus,
  MAX_DIARY_EDIT_BYTES,
  MAX_EDIT_BYTES,
  MAX_EDIT_CHARS,
  nearbyChoice,
  noItemsToShow,
  normalizeLocale,
  plainLine,
  prepareScreenModal,
  redactApproxClockSpans,
  redactApproxClockText,
  refusalText,
  scenarioMoveChoices,
  screenDirection,
  TEXT_COLORS,
  TILESETS,
  transferChoice,
  translateDomKey,
  utf8ByteLength,
  vehiclePlan,
  MAX_ZOOM_STEPS,
  EDGE_SCROLL_RATES,
  DEFAULT_EDGE_SCROLL,
  overmapSearchCommand,
  POWER_CHARS,
  overmapMarkCommand,
  atTravelDestination,
  overmapTravel,
  overmapTravelCommand,
  overmapSelection,
} from './protocol.js?v=cg35';
import {
  barNode, bnColorClass, clockText, focusClass, hpBar, limbLabelClass, mendingBar, moodFace, nearbyOvermap,
  azimuth, painLabel, panelShown, renderCompass, renderSidebarOptions, reserveClass, roundUp, vehicleSpeed, weatherClass,
} from './sidebar.js?v=cg35';

export const MAX_MODAL_DOM_ROWS = 512;
export const MAX_LOG_DOM_ROWS = 200;

const SIDEBAR_STYLE_IDS = Object.freeze(['labels', 'compact', 'classic', 'narrow']);
const BN_LIMB_ORDER = Object.freeze(['head', 'torso', 'arm_l', 'arm_r', 'leg_l', 'leg_r']);
// Same control, line break and direction characters as view::screen::unprintable.
const UNPRINTABLE = /[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/u;

/**
 * @param {string} lang
 * @param {string} ko
 * @param {string} en
 * @returns {string}
 */
function tr(lang, ko, en) {
  return isKorean(lang) ? ko : en;
}

function keyHint(key) {
  return key ? ' (' + key + ')' : '';
}

// The same saved warning is used by the terminal and by every browser.
// Substitute only its fixed key legend when a player changes a primary key.
function warningKeys(text, bindings) {
  if (!bindings || (bindings.ignore_enemy == null && bindings.safemode == null)) return text;
  const ignore = bindings.ignore_enemy ?? "'";
  const disable = bindings.safemode ?? '!';
  // `press_x` of Bright Nights says "Try" where no key is bound.
  for (const [tail, now] of [
    [" (Press ! to turn it off, Press ' to ignore monster)", (off, skip) =>
      ` (${off ? 'Press ' + off : 'Try'} to turn it off, ${skip ? 'Press ' + skip : 'Try'} to ignore monster)`],
    [" (끄려면 입력 !, 적을 무시하려면 입력 ')", (off, skip) =>
      ` (끄려면 ${off ? '입력 ' + off : '시도'}, 적을 무시하려면 ${skip ? '입력 ' + skip : '시도'})`],
  ]) {
    if (text.endsWith(tail)) return text.slice(0, -tail.length) + now(disable, ignore);
  }
  // Older saves keep the legend that their warnings had.
  const action = (key, label) => key ? '  ' + key + ' ' + label : '';
  for (const [prefix, ignoreLabel, disableLabel] of [
    ['안전 모드 · ', '무시', '끄기'],
    ['Safe mode: spotted ', 'Ignore', 'Disable'],
  ]) {
    if (!text.startsWith(prefix)) continue;
    const tail = action("'", ignoreLabel) + action('!', disableLabel);
    if (text.endsWith(tail)) return text.slice(0, -tail.length)
      + action(ignore, ignoreLabel) + action(disable, disableLabel);
  }
  return text;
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
 * @returns {'plain' | 'good' | 'warn' | 'danger' | 'muted' | 'info'}
 */
function safeTone(tone) {
  switch (tone) {
    case 'good':
    case 'warn':
    case 'danger':
    case 'muted':
    case 'info':
      return tone;
    default:
      return 'plain';
  }
}

/**
 * The colour of a line of the sidebar log: its kind and its age.
 * @param {string} tone
 * @param {string | undefined} age
 */
export function logLineClass(tone, age) {
  const kind = tone === 'plain' ? '' : `log-${tone}`;
  return age === 'recent' || age === 'old' ? `${kind} log-${age}`.trim() : kind;
}

function toneFgClass(tone) {
  return `bn-tone-${safeTone(tone)}`;
}

/**
 * `move_mode_string` and `move_mode_color`: the letter of the mode, also on
 * board a vehicle.
 * @param {any} hud
 * @returns {{ code: string, speed: number, cls: string }}
 */
export function moveModeBadge(hud) {
  const speed = Number.isFinite(hud?.speed) ? hud.speed : 100;
  switch (hud?.gait) {
    case 'run':
      return { code: 'R', speed, cls: 'bn-fg-red' };
    case 'crouch':
      return { code: 'C', speed, cls: 'bn-fg-lblue' };
    case 'prone':
      return { code: 'P', speed, cls: 'bn-fg-brown' };
    default:
      return { code: 'W', speed, cls: 'bn-fg-gray' };
  }
}

function compassArrow(dx, dy, scenario) {
  if (dx === 0 && dy === 0) return '·';
  // Match BN direction_from and the V list. A small sideways offset
  // still falls within the cardinal direction's 45-degree sector.
  const x = Math.abs(dx);
  const y = Math.abs(dy);
  const cardinal = scenario && (x + y) ** 2 < 2 * Math.max(x, y) ** 2;
  const sx = cardinal && x < y ? 0 : Math.sign(dx);
  const sy = cardinal && y < x ? 0 : Math.sign(dy);
  const table = [
    ['↖', '↑', '↗'],
    ['←', '·', '→'],
    ['↙', '↓', '↘'],
  ];
  return table[sy + 1][sx + 1];
}

/** `body_part_hp_bar_ui_text`, which BN fills up to five columns. */
function shortLimbLabel(id, fallback, lang) {
  if (isKorean(lang)) {
    switch (id) {
      case 'head': return '머리';
      case 'torso': return '상체';
      case 'arm_l': return '왼팔';
      case 'arm_r': return '오른팔';
      case 'leg_l': return '좌다리';
      case 'leg_r': return '우다리';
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
  if (limb.infected) labels.push(tr(lang, '감염됨', 'Infected'));
  if (limb.hp < limb.max_hp && !labels.length) labels.push(tr(lang, '부상', 'Injured'));
  if (limb.bandaged) labels.push(tr(lang, '붕대 감음', 'Bandaged'));
  if (limb.disinfected) labels.push(tr(lang, '상처를 소독함', 'Disinfected'));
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
    wText: `${roundUp(wCur, 1)}/${roundUp(wMax, 1)}`,
    wCls,
    vText: `${roundUp(vCur, 2)}/${roundUp(vMax, 2)}`,
    vCls,
  };
}

const LIGHT_STEPS = [
  ['밝음', 'bright', 'bn-fg-yellow'], ['흐림', 'cloudy', 'bn-fg-white'], ['그늘짐', 'shady', 'bn-fg-gray'],
  ['어두움', 'dark', 'bn-fg-dgray'], ['캄캄함', 'very dark', 'bn-inverse'],
];

/** `get_light_level`: the server sends the step from 1 to 5. */
function lightLabel(step, lang) {
  const found = LIGHT_STEPS[step - 1];
  return found ? { text: tr(lang, found[0], found[1]), cls: found[2] } : null;
}

function formatPowerShort(power) {
  if (!power || !(power.max > 0)) return { text: '--', cls: 'bn-fg-gray' };
  const text = power.value >= 1000 ? `${Math.trunc(power.value / 1000)}kJ` : `${power.value}J`;
  return { text, cls: reserveClass(power) };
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
    if (kind === 'hunger') label = tr(lang, '배부름', 'Full');
    else if (kind === 'thirst') label = tr(lang, '수분있음', 'Hydrated');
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

// Older terminal frames can end in a different legend for each submenu.
// Require a whole sequence so a message about saving or quitting survives.
function isTerminalLegend(text) {
  return /(?:^|\s)(?:F1\s+(?:menu|actions?|행동|메뉴)\s+P\s+(?:save|저장)\s+Esc\s+(?:close|닫기)|P\s+(?:save|저장)\s+(?:R\s+(?:reset|restart|리셋|재시작|다시\s*시작)\s+)?Q\s+(?:quit|종료))\s*$/i.test(text);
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
  const scenario = canMutate && prefs?.keymap !== 'crt' && snapshot?.overmap_mini?.kind === 'scenario';
  const prompt = scenario && snapshot.question;
  const choices = scenario && scenarioMoveChoices(snapshot);
  const blockedKeys = snapshot?.editing || snapshot?.status?.slots?.selected != null;
  const shortcut = scenario && snapshot.map && snapshot.mode === 'move' && !snapshot.list &&
    !prompt && !choices && !blockedKeys && !snapshot.hud?.finished;
  const gameplayKey = id => shortcut ? bnAction(id, snapshot, prefs.bindings)?.key : '';
  const menuShortcut = !scenario || translateDomKey({ key: 'Escape' }, snapshot, { keymap: 'bn' })?.action === 'open_menu';
  const helpKey = prompt ? '' : canMutate && (prefs?.keymap === 'crt' || blockedKeys) ? 'F1' : '?';
  const keys = scenario && helpKey === '?';
  const helpLabel = keys ? tr(lang, '단축키', 'Keys') : tr(lang, '도움말', 'Help');
  const help = helpLabel + (helpKey ? ' (' + helpKey + ')' : '');
  const menuLabel = tr(lang, '메뉴', 'Menu');
  const menu = menuLabel + (menuShortcut ? ' (Esc)' : '');
  if (els.hintHelp) {
    els.hintHelp.textContent = helpKey || '?';
    els.hintHelp.setAttribute('aria-label', help);
    els.hintHelp.title = help;
    els.hintHelp.onclick = (keys ? handlers.onOpenKeybindings : handlers.onOpenHelp) ?? null;
  }
  if (els.hintLayout) {
    // BN's sidebar keeps this line while a window is open.
    const layoutKey = scenario ? gameplayKey('toggle_panel_adm') ||
      (canMutate && prefs?.keymap === 'bn' ? prefs.bindings?.toggle_panel_adm ?? '}' : '') : '}';
    // draw_hint: the key is light green, the rest is white.
    els.hintLayout.textContent = '';
    if (layoutKey) els.hintLayout.appendChild(el('span', 'bn-fg-lgreen', tr(lang, `${layoutKey} 키: `, `Press ${layoutKey} `)));
    els.hintLayout.appendChild(el('span', 'bn-fg-white', layoutKey
      ? tr(lang, '사이드바 설정 켜기', 'to open sidebar options') : tr(lang, '사이드바 설정', 'Sidebar options')));
    els.hintLayout.title = scenario
      ? tr(lang, '사이드바 설정', 'Sidebar options') + keyHint(layoutKey)
      : tr(lang, '사이드바 레이아웃 변경 (})', 'Cycle sidebar layout (})');
    els.hintLayout.onclick = (scenario ? handlers.onSidebarOptions : handlers.onCycleSidebarStyle) ?? null;
  }
  if (els.hintMenu) {
    els.hintMenu.textContent = 'Esc';
    els.hintMenu.setAttribute('aria-label', menu);
    els.hintMenu.title = menu;
    if (handlers.onOpenMenu) els.hintMenu.onclick = handlers.onOpenMenu;
  }

  if (els.survivorRow) {
    const survivor = snapshot?.hud?.survivor;
    els.survivorRow.hidden = !survivor;
    if (survivor) {
      const blocked = !canMutate || snapshot.question || snapshot.status?.slots?.selected != null ||
        (scenario && (snapshot.editing || snapshot.hud.finished));
      els.btnCharacter.disabled = Boolean(blocked || choices || !['move', 'character'].includes(snapshot.mode));
      const charKey = scenario && els.btnCharacter.disabled ? '' : prefs?.keymap === 'crt' ? '%'
        : scenario && snapshot.mode !== 'character' ? gameplayKey('player_data') : '@';
      els.btnCharacter.textContent = (charKey ? charKey + '\u00a0' : '') + survivor;
      els.btnCharacter.title = tr(lang, '캐릭터 정보', 'Character sheet') + keyHint(charKey);
      els.btnCharacter.onclick = handlers.onCharacter;
      els.btnActions.textContent = tr(lang, '행동', 'Actions');
      els.btnActions.title = els.btnActions.textContent + ((shortcut || (choices && snapshot.map)) && !snapshot.status?.route ? ' (Enter)' : '');
      els.btnActions.hidden = !canMutate;
      els.btnActions.disabled = Boolean(blocked || snapshot.mode !== 'move' || (choices && !snapshot.map));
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
  const cursorZoom = scenario && snapshot.map && !prompt && !blockedKeys &&
    (snapshot.mode === 'aim' || snapshot.list?.id === 'look' && snapshot.mode === 'panel');
  labelControl(els.zoomOut, tr(lang, '축소', 'Zoom out') + keyHint(cursorZoom ? 'Z' : gameplayKey('zoom_out')));
  labelControl(els.zoomIn, tr(lang, '확대', 'Zoom in') + keyHint(cursorZoom ? 'z' : gameplayKey('zoom_in')));
  if (els.zoomValue) els.zoomValue.textContent = `${state.zoomWidth ?? 32}px`;
  if (els.cameraToggle) {
    els.cameraToggle.title = tr(lang, '카메라 추적 / 고정 (F5)', 'Toggle follow camera (F5)');
    els.cameraToggle.textContent = prefs?.fixed_camera
      ? tr(lang, '고정 (F5)', 'Fixed (F5)')
      : tr(lang, '추적 (F5)', 'Follow (F5)');
  }
  if (els.cameraCenter) {
    els.cameraCenter.textContent = tr(lang, '중앙', 'Center');
    const centerKey = scenario ? keyHint(gameplayKey('center')) : ' (Home)';
    els.cameraCenter.title = tr(lang, '카메라 중앙 정렬', 'Center camera') + centerKey;
  }
  const volume = tr(lang, '효과음 음량', 'Sound volume');
  if (els.volumeControl) els.volumeControl.title = volume;
  els.volumeSlider?.setAttribute('aria-label', volume);
  if (els.volumeIcon) els.volumeIcon.textContent = (prefs?.volume ?? 0) > 0 ? '♪' : '✕';
  if (els.volumeSlider && /** @type {HTMLInputElement} */ (els.volumeSlider).value !== String(prefs?.volume ?? 50)) {
    /** @type {HTMLInputElement} */ (els.volumeSlider).value = String(prefs?.volume ?? 50);
  }
  const stripHint = prompt ? '' : keyHint(gameplayKey('help') || 'F1');
  labelControl(els.btnStripHelp, scenario ? tr(lang, '도움말', 'Help') + stripHint : help);
  if (els.btnStripHelp) els.btnStripHelp.textContent = scenario ? tr(lang, '도움말', 'Help') : helpKey;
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
    isTuiKeybindLine(rawNotice) || isRedundantVitalsNotice(rawNotice) || (scenario && isTerminalLegend(rawNotice))
      ? ''
      : redactApproxClockText(warningKeys(rawNotice, scenario && prefs?.bindings), approxActive);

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
    statusText = noticeLine || refusalText(refusedCode, lang);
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
  // Compare the stored text before replacing shortcuts with this browser's keys.
  const latest = snapshot?.messages?.at(-1);
  const logged = statusText && statusText === noticeLine && latest?.text?.trim() === rawNotice;

  if (els.noticeText) {
    els.noticeText.textContent = statusText;
    const refused = refusedCode || state.tilesetError || isDead(snapshot);
    const warning = logged && latest.tone === 'warn';
    els.noticeText.className = 'notice-text' + (refused ? ' is-refused' : warning ? ' is-warning' : '');
  }
  if (els.routeBar) {
    if (hasRoute) {
      els.routeBar.hidden = false;
      const target = route.target ?? { x: 0, y: 0 };
      if (els.routeText) {
        els.routeText.textContent = `${tr(lang, '목표', 'To')} (${target.x},${target.y}) · ${route.steps.length}`;
      }
      if (els.btnWalk) {
        els.btnWalk.hidden = Boolean(route.moving || route.confirm_stop != null);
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
    const inSidebar = scenario && !hasRoute && panelShown(prefs, 'log') && logged;
    els.viewportFooter.setAttribute?.('data-logged', String(Boolean(inSidebar)));
  }
}

export const renderHud = renderUtilityBar;

function isRedundantObjectiveLine(line, known) {
  const norm = (s) => String(s ?? '').replace(/\s+/g, ' ').trim();
  let rest = norm(line);
  if (!rest) return true;
  for (const token of known) {
    const clean = norm(token);
    if (clean) rest = norm(rest.split(clean).join(' '));
  }
  rest = rest
    .replace(/\(\s*-?\d+\s*,\s*-?\d+\s*\)/g, ' ')
    .replace(/\bZ[+-]?\d+\b/gi, ' ')
    .replace(/[\s·\-:|/]+/g, '');
  return rest.length === 0;
}

/** Scrolls the log to its end. Reads the layout, so call it once per frame. */
export function showNewestMessage({ messageLog }) {
  if (messageLog) messageLog.scrollTop = messageLog.scrollHeight;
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
        row.appendChild(el('span', `limb-label ${limbLabelClass(limb)}`, `${shortLimbLabel(limb.id, limb.label, lang).padEnd(isKorean(lang) ? 3 : 5)}:`));
        row.appendChild(barNode(limb.fractured ? mendingBar(hp, maxHp, limb.splinted) : hpBar(hp, maxHp)));
        row.title = [`${limb.label ?? limb.id}: ${hp}/${maxHp}`, ...limbConditions(limb, lang)].join(' · ');
        els.bnLimbs.appendChild(row);
      }
    } else if (hud?.health) {
      const row = el('div', 'limb-row limb-fallback');
      row.appendChild(el('span', 'limb-label bn-fg-gray', hud.vitals_only ? tr(lang, '생명력:', 'HP:') : 'HP:'));
      row.appendChild(barNode(hpBar(hud.health.value, hud.health.max)));
      row.appendChild(el('span', 'bn-fg-gray', `${hud.health.value}/${hud.health.max}`));
      els.bnLimbs.appendChild(row);
    }
  }

  // Sound has its own panel and visibility switch.
  if (els.bnChar) {
    els.bnChar.textContent = '';
    const moraleVal = typeof hud?.morale === 'number' ? hud.morale : 0;
    const mInfo = moodFace(moraleVal);
    const moodNode = el('span', `bn-val ${mInfo.cls}`, mInfo.face);
    moodNode.title = tr(lang, `기분: ${moraleVal}`, `Morale: ${moraleVal}`);
    const focus = hud?.focus ?? hud?.effective_focus ?? 100;
    const stamNode = hud?.stamina
      ? barNode(hpBar(hud.stamina.value, hud.stamina.max))
      : el('span', 'bn-val bn-fg-gray', '-----');
    const pace = moveModeBadge(hud);
    const moveCost = typeof hud?.move_cost === 'number' ? hud.move_cost : 0;

    els.bnChar.appendChild(kvCell(tr(lang, '기분 :', 'Mood :'), '', '', moodNode));
    els.bnChar.appendChild(kvCell(tr(lang, '집중:', 'Focus:'), `${focus}`, focusClass(focus)));
    els.bnChar.appendChild(kvCell(tr(lang, '지구 :', 'Stam :'), '', '', stamNode));
    els.bnChar.appendChild(kvCell(tr(lang, '속도:', 'Speed:'), `${pace.speed}`, focusClass(pace.speed)));
    els.bnChar.appendChild(kvCell(tr(lang, '이속 :', 'Move :'), `${moveCost}(${pace.code})`, pace.cls));
  }

  // Mana is a row of its own once the survivor has a reserve.
  if (els.bnMana) {
    els.bnMana.textContent = '';
    const mana = panelShown(prefs, 'mana') && hud?.mana;
    els.bnMana.hidden = !mana;
    if (mana) {
      els.bnMana.appendChild(kvCell(tr(lang, '마나:', 'Mana :'), `${mana.value}`, reserveClass(mana)));
      els.bnMana.appendChild(kvCell(tr(lang, '최대 마나:', 'Max Mana :'), `${mana.max}`, 'bn-fg-lblue'));
    }
  }

  // 3) Stats block (`draw_stat_wide`: Str/Dex/Power and Int/Per/Safe)
  if (els.bnStats) {
    els.bnStats.textContent = '';
    const st = hud?.stats;
    if (st) {
      els.bnStats.hidden = false;
      const statCls = (cur, base) =>
        typeof base === 'number' ? (cur > base ? 'bn-fg-green' : cur < base ? 'bn-fg-red' : 'bn-fg-white') : 'bn-fg-white';
      const pwr = formatPowerShort(hud?.power);
      const safeOn = Boolean(hud?.safe_mode?.enabled);
      els.bnStats.appendChild(kvCell(tr(lang, '근력 :', 'Str  :'), `${st.strength}`, statCls(st.strength, st.strength_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '민첩 :', 'Dex  :'), `${st.dexterity}`, statCls(st.dexterity, st.dexterity_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '전력:', 'Power:'), pwr.text, pwr.cls));
      els.bnStats.appendChild(kvCell(tr(lang, '지능 :', 'Int  :'), `${st.intelligence}`, statCls(st.intelligence, st.intelligence_base)));
      els.bnStats.appendChild(kvCell(tr(lang, '지각 :', 'Per  :'), `${st.perception}`, statCls(st.perception, st.perception_base)));
      els.bnStats.appendChild(
        kvCell(
          tr(lang, '안전 :', 'Safe :'),
          hud?.safe_mode ? (safeOn ? tr(lang, '켬', 'On') : tr(lang, '끔', 'Off')) : '—',
          hud?.safe_mode ? (safeOn ? 'bn-fg-green' : 'bn-fg-red') : 'bn-fg-gray',
        ),
      );
    } else {
      els.bnStats.hidden = true;
    }
  }

  // 4) Location block (`draw_loc_wide_map`: 6 rows left + inline 5x5 ASCII overmap right)
  if (els.bnPlace) {
    els.bnPlace.textContent = '';
    els.bnPlace.appendChild(el('span', 'bn-lbl', tr(lang, '지역 : ', 'Place: ')));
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
        isUnder ? 'bn-fg-gray' : weatherClass(env?.weather_id),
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
    const yearNum = env?.year ?? hud?.clock?.year ?? hud?.approx_clock?.year ?? null;
    const seasonDate = env?.season
      ? `${seasonLabel(env.season, lang)}, ${tr(lang, `${dayNum}일`, `day ${dayNum}`)}`
      : null;
    const dateText = seasonDate
      ? yearNum != null
        ? tr(lang, `${yearNum}년차 ${seasonDate}`, `Year ${yearNum}, ${seasonDate}`)
        : seasonDate
      : tr(lang, `${dayNum}일차`, `day ${dayNum}`);
    dateRow.appendChild(el('span', 'bn-fg-gray', dateText));
    els.bnEnv.appendChild(dateRow);

    const timeRow = el('div', 'bn-loc-row');
    timeRow.appendChild(el('span', 'bn-lbl', tr(lang, '시간:', 'Time : ')));
    let timeText = '???';
    if (hud?.clock && (!env || env.has_watch !== false)) {
      timeText = clockText(hud.clock, lang);
    } else if (hud?.approx_clock) {
      timeText = isUnder ? '???' : hud.approx_clock.label;
    } else if (env?.time_of_day) {
      timeText = env.time_of_day;
    } else if (typeof hud?.countdown_seconds === 'number') {
      const sec = Math.max(0, Math.trunc(hud.countdown_seconds));
      timeText = `${pad(Math.floor(sec / 60))}:${pad(sec % 60)}`;
    }
    timeRow.appendChild(el('span', 'bn-fg-gray', timeText));
    els.bnEnv.appendChild(timeRow);
  }

  if (els.bnOvermap) {
    const om = state.showMinimap === false ? null : snapshot?.overmap_mini;
    if (om && Array.isArray(om.tiles) && om.tiles.length > 0) {
      const tiles = nearbyOvermap(om);
      const cols = [3, 5, 7, 9].find(side => side * side === tiles.length) ?? 5;
      els.bnOvermap.hidden = false;
      els.bnOvermap.className = `bn-overmap om-cols-${cols}`;
      els.bnOvermap.textContent = '';
      for (const tile of tiles) {
        const cls = ['om-cell'];
        if (tile.here) {
          cls.push('om-here');
          if (om.kind === 'scenario' && tile.target) cls.push('om-target');
        } else if (tile.target) cls.push('om-target');
        else if (tile.mapped === false) cls.push('om-unmapped');
        else {
          const colors = xtermClasses(tile);
          if (colors.length) cls.push(...colors);
          else cls.push(toneFgClass(tile.tone));
        }
        // A private waypoint can point into fog without identifying terrain.
        const waypoint = om.kind === 'scenario' && tile.target && ['*', '^', 'v'].includes(tile.glyph);
        const ch = tile.mapped === false && !tile.here && !waypoint
          ? ' ' : (tile.glyph ?? ' ');
        const cell = el('span', cls.join(' '), ch);
        if (tile.label && (tile.mapped !== false || tile.here)) {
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
    wRow.appendChild(el('span', 'bn-lbl', tr(lang, '장비: ', 'Wield: ')));
    if (w?.name) {
      // print_gun_mode: rounds first, then a mode other than the default.
      const mode = w.fire_mode && !/^(semi|semi-auto|default)$/i.test(w.fire_mode) ? `[${w.fire_mode}] ` : '';
      const text = w.ranged ? `(${w.ammo ?? 0}) ${mode}${w.name}` : w.name;
      wRow.appendChild(el('span', 'bn-fg-gray bn-trunc', text));
    } else {
      wRow.appendChild(el('span', 'bn-fg-gray', tr(lang, '주먹', 'fists')));
    }
    els.bnWield.appendChild(wRow);

    const sRow = el('div', 'bn-loc-row');
    sRow.appendChild(el('span', 'bn-lbl', tr(lang, '무술:', 'Style: ')));
    sRow.appendChild(
      el(
        'span',
        'bn-fg-gray bn-trunc',
        hud?.martial_style ?? tr(lang, '무술없음', 'No style'),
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
      els.bnCarry.appendChild(kvCell(tr(lang, '무게 :', 'Wgt  :'), pair.wText, pair.wCls));
      els.bnCarry.appendChild(kvCell(tr(lang, '부피:', 'Volume:'), pair.vText, pair.vCls));
    } else {
      els.bnCarry.hidden = true;
    }
  }

  // 7) Needs (`draw_needs_labels`: colon-aligned plain BN text, zero green pill chips)
  if (els.bnNeeds) {
    els.bnNeeds.textContent = '';
    const ns = hud?.needs_status;
    const { text: painText, cls: painCls } = painLabel(typeof hud?.pain === 'number' ? hud.pain : 0, lang);
    const need = (label, value) => kvCell(label, value?.text ?? '', bnColorClass(value?.color));

    if (ns) {
      els.bnNeeds.appendChild(kvCell(tr(lang, '고통 :', 'Pain :'), painText, painCls));
      els.bnNeeds.appendChild(need(tr(lang, '갈증:', 'Thirst:'), ns.thirst));
      els.bnNeeds.appendChild(need(tr(lang, '피로 :', 'Rest :'), ns.fatigue));
      els.bnNeeds.appendChild(need(tr(lang, '허기:', 'Hunger:'), ns.hunger));
      els.bnNeeds.appendChild(need(tr(lang, '체온 :', 'Heat :'), ns.heat));
      // BN names wetness and sickness only among the effects. Show them
      // here while they matter, and keep the panel as short as BN's otherwise.
      if (ns.wetness > 0) {
        els.bnNeeds.appendChild(kvCell(tr(lang, '습기:', 'Wet  :'), ns.wetness_label, ns.wetness >= 60 ? 'bn-fg-lblue' : 'bn-fg-cyan'));
      }
      if (ns.ill_label) {
        els.bnNeeds.appendChild(kvCell(tr(lang, '질병:', 'Ill  :'), ns.ill_label, 'bn-fg-red'));
      }
    } else if (hud?.needs) {
      const h = qualitativeLegacyNeed('hunger', hud.needs.hunger, lang, hud.needs.healthy_kcal);
      const t = qualitativeLegacyNeed('thirst', hud.needs.thirst, lang, undefined);
      const f = qualitativeLegacyNeed('fatigue', hud.needs.fatigue, lang, undefined);
      els.bnNeeds.appendChild(kvCell(tr(lang, '고통 :', 'Pain :'), painText, painCls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '갈증:', 'Thirst:'), t.text, t.cls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '피로 :', 'Rest :'), f.text, f.cls));
      els.bnNeeds.appendChild(kvCell(tr(lang, '허기:', 'Hunger:'), h.text, h.cls));
    }
  }

  // draw_sound_labels
  if (els.bnSound) {
    els.bnSound.textContent = '';
    els.bnSound.hidden = !hud || !panelShown(prefs, 'sound');
    els.bnSound.appendChild(kvCell(tr(lang, '소리:', 'Sound:'),
      hud?.deaf ? tr(lang, '귀먹음!', 'Deaf!') : `${hud?.sound ?? 0}`, hud?.deaf ? 'bn-fg-red' : 'bn-fg-yellow'));
  }

  // 8) Real warnings/alerts only (suppress pure place+pace duplicate)
  if (els.bnAlerts) {
    els.bnAlerts.textContent = '';
    // The panel of the tutorial shows the goal already.
    const rawObjective = snapshot?.goals ? '' :
      plainLine(snapshot?.screen?.objective).trim() ||
      plainLine(snapshot?.screen?.body?.[0]?.line).trim();
    const cleanedObjective = redactApproxClockText(cleanObjectiveLine(rawObjective), approxActive);
    const knownHeader = [
      placeLabel, zoneLabel, ...(hud?.status_words ?? []), ...(hud?.oxygen ? [hud.oxygen] : []),
    ];
    let objectiveLine = isRedundantObjectiveLine(cleanedObjective, knownHeader)
      ? '' : cleanedObjective;
    const mechMatch = objectiveLine.match(/^(.*?)\s+((?:로봇 전력|Mech power)\s+\d+.*)$/i);
    if (mechMatch && isRedundantObjectiveLine(mechMatch[1], knownHeader)) {
      objectiveLine = mechMatch[2];
    }
    const pills = [
      [hud?.oxygen, ''],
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
    const focus = lookCursorFocus(snapshot, state.role, state.hovered);
    const atCursor = focus && inspect?.x === focus.x && inspect?.y === focus.y;
    // BN describes a square only when the player looks at it. The square
    // under the survivor is what the client asks for in between.
    const here = snapshot?.scene?.player?.at;
    const idle = !focus && !state.hovered && !snapshot?.list && here && inspect?.x === here.x && inspect?.y === here.y;
    if (inspect?.text && snapshot?.map && !idle && (!snapshot.list || atCursor)) {
      els.lookOverlay.hidden = false;
      if (els.inspectTitle) els.inspectTitle.textContent = tr(lang, '살펴보기', 'LOOK');
      if (els.inspectCoords) {
        const floor = snapshot.scene?.window?.look_dz ? `,${snapshot.scene.floor}` : '';
        els.inspectCoords.textContent = `${inspect.x},${inspect.y}${floor}`;
      }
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
      // draw_veh_padding: heading and speed, then the needle of the fuel.
      const speeds = el('div', 'bn-wield-line');
      speeds.appendChild(el('span', 'bn-fg-gray', `${azimuth(veh.facing)}°`.padEnd(6) + 'km/h : '));
      const over = typeof veh.speed_limit === 'number' && Math.abs(veh.speed) > veh.speed_limit;
      speeds.appendChild(el('span', over ? 'bn-fg-lred' : 'bn-fg-lblue', `${vehicleSpeed(veh.speed)}`));
      if (typeof veh.cruise === 'number') {
        speeds.appendChild(el('span', 'bn-fg-gray', ' > '));
        speeds.appendChild(el('span', 'bn-fg-lgreen', `${vehicleSpeed(veh.cruise)}`));
      }
      els.bnVehicle.appendChild(speeds);
      if (veh.fuel) {
        const tank = el('div', 'bn-wield-line');
        tank.appendChild(el('span', 'bn-fg-gray', tr(lang, '연료: ', 'fuel: ')));
        const [needle, color] = veh.fuel;
        tank.appendChild(el('span', 'bn-fg-gray', 'E...F'.slice(0, needle)));
        tank.appendChild(el('span', bnColorClass(color), 'E\\|/F'[needle]));
        tank.appendChild(el('span', 'bn-fg-gray', 'E...F'.slice(needle + 1)));
        els.bnVehicle.appendChild(tank);
      }
      const air = veh.flight;
      if (air) {
        const row = el('div', 'bn-wield-line');
        row.appendChild(el('span', 'bn-fg-gray', tr(lang, '고도: ', 'altitude: ')));
        row.appendChild(el('span', air.flying ? 'bn-fg-lcyan' : 'bn-fg-gray', `${air.altitude}`));
        row.appendChild(el('span', 'bn-fg-gray', tr(lang, '  양력: ', '  lift: ')));
        row.appendChild(el('span', air.lift > 100 ? 'bn-fg-lgreen' : 'bn-fg-lred', `${air.lift}%`));
        row.title = [`${tr(lang, '공중 안전/최고 속도', 'Air Safe/Top Speed')}: ${air.safe}/${air.top} km/h`,
          air.takeoff > 0 && `${tr(lang, '이륙 속도', 'Liftoff Speed')}: ${air.takeoff} km/h`].filter(Boolean).join(' · ');
        els.bnVehicle.appendChild(row);
      }
      // BN has no room for these. The tooltip keeps them.
      els.bnVehicle.title = [veh.name, veh.engine_on ? tr(lang, '시동', 'Engine on') : tr(lang, '정지', 'Engine off'),
        veh.lights_on && tr(lang, '전조등', 'Lights'), veh.locked && tr(lang, '잠김', 'Locked'),
        veh.alarm && tr(lang, '경보', 'Alarm')].filter(Boolean).join(' · ');
    } else {
      els.bnVehicle.hidden = true;
    }
  }

  // 11) Clean borderless Message Log (`draw_messages`)
  if (els.logTitle) {
    // The message log has a fixed spectator key. Player shortcuts only
    // apply on the map, never inside a selector, editor or direction prompt.
    const available = translateDomKey({ key: 'P' }, snapshot, { keymap: 'bn' })?.action === 'toggle_log';
    const key = !canSendCommand(state.role) ? ' (P)'
      : prefs?.keymap === 'crt' || snapshot?.editing ? ''
      : snapshot?.overmap_mini?.kind !== 'scenario' ? ' (P)'
      : available ? keyHint(bnAction('messages', snapshot, prefs?.bindings)?.key) : '';
    els.logTitle.textContent = tr(lang, '로그', 'Log') + key;
    els.logTitle.title = tr(lang, '전체 기록', 'Message log') + key;
    els.logTitle.onclick = handlers.onOpenLog ?? null;
  }
  if (els.messageLog) {
    // Only what the server logged. The status line repeats hints and results that BN keeps out of the log.
    const rawEntries = Array.isArray(snapshot?.messages) ? snapshot.messages : [];
    const bindings = canSendCommand(state.role) && prefs?.keymap !== 'crt' &&
      snapshot?.overmap_mini?.kind === 'scenario' && prefs?.bindings;
    const slice =
      rawEntries.length > MAX_LOG_DOM_ROWS ? rawEntries.slice(rawEntries.length - MAX_LOG_DOM_ROWS) : rawEntries;
    els.messageLog.textContent = '';
    for (const entry of slice) {
      const li = document.createElement('li');
      const tone = entry.tone ? safeTone(entry.tone) : 'plain';
      li.className = logLineClass(tone, entry.age);
      const message = warningKeys(String(entry.text ?? ''), bindings);
      li.appendChild(el('span', '', redactApproxClockText(message, approxActive)));
      if (typeof entry.count === 'number' && entry.count > 1) {
        li.appendChild(el('span', 'log-count', ` x ${entry.count}`));
      }
      els.messageLog.appendChild(li);
    }
  }

  // 12) Compass (`draw_compass_padding`): headings, symbols and names
  if (els.bnCompass) {
    els.bnCompass.hidden = !hud || !panelShown(prefs, 'compass');
    renderCompass(els.bnCompass, Array.isArray(snapshot?.nearby) ? snapshot.nearby : [], lang,
      ['compact', 'narrow'].includes(prefs?.sidebar_style) ? 32 : 44);
  }

  for (const [panel, node] of [
    ['hint', els.hintLayout], ['limbs', els.bnLimbs], ['movement', els.bnChar], ['stats', els.bnStats],
    ['vehicle', els.bnVehicle], ['location', els.bnLocBlock], ['weapon', els.bnWield], ['wgtvol', els.bnCarry],
    ['needs', els.bnNeeds], ['log', els.bnLogSection], ['map', els.bnMap],
  ]) {
    if (node?.dataset) node.dataset.panelOff = String(!panelShown(prefs, panel));
  }
}

// Adjacent interactions execute on a direction. The free look cursor and
// area selection still move first and use a separate confirmation.
function directionPrompt(snapshot) {
  const { list } = snapshot;
  return ['pickup', 'examine', 'peek', 'jump', 'smash', 'drop_adj'].includes(list?.id) || Boolean(list?.direction);
}

function allowsHere(id) {
  return !['peek', 'jump'].includes(id);
}

function directionQuestion(mode, lang) {
  switch (mode) {
    case 'open': return tr(lang, '어느 방향으로 여시겠습니까?', 'Open in which direction?');
    case 'close': return tr(lang, '어느 방향으로 닫으시겠습니까?', 'Close in which direction?');
    case 'reach': return tr(lang, '어느 방향으로 공격하시겠습니까?', 'Attack in which direction?');
    default: return '';
  }
}

/** `choose_direction`: a bare popup at the top. Small screens keep the longer help. */
function directionPopup(question, hint, lang) {
  const popup = el('span', 'adjacent-prompt direction-popup');
  popup.appendChild(el('span', '', question + ' '));
  popup.appendChild(el('span', 'direction-short', tr(lang, '(방향키)', '(Direction button)')));
  popup.appendChild(el('span', 'direction-long', hint));
  return popup;
}

function cancelBannerButton(lang, canMutate, onBack, answer) {
  const button = el('button', 'control-btn', answer ? 'Esc ' + answer : tr(lang, 'Esc 취소', 'Esc Cancel'));
  button.type = 'button';
  button.disabled = !canMutate;
  button.addEventListener('click', onBack);
  return button;
}

// The nearby list can remain open while the player changes rows or tabs.
// A touch on the previous frame must not start a trip or aim at its row.
const nearbyViews = new WeakMap();

function nearbyEditor(snapshot) {
  const { list } = snapshot;
  if (!snapshot.editing || snapshot.overmap_mini?.kind !== 'scenario' || list?.id !== 'listitems' ||
      !list.nearby || snapshot.question || snapshot.status?.slots?.selected != null) return null;
  return /^listitems:\d+:(\/|nearby-high|nearby-low)$/.exec(list.edit?.editor)?.[1] ?? null;
}

function nearbyEntries(snapshot) {
  const { list, navigation } = snapshot;
  if (snapshot.editing || list.edit || snapshot.question ||
      snapshot.status?.slots?.selected != null) return [];
  const choices = Array.isArray(list.actions) ? list.actions.filter(item =>
    item?.pick && nearbyChoice(list, item.key) === item.pick) : [];
  const controls = Array.isArray(navigation) ? navigation.filter(item =>
    ['k', 'j', '/'].includes(item?.key) && item.pick?.cmd === 'key' && item.pick.key === item.key) : [];
  return [...choices, ...controls];
}

// With at most three tabs both neighbours can be selected in a single
// command. Keep the terminal heading for longer strips and older saves.
function listHeading(list, canMutate, handlers) {
  const wrap = el('div', 'modal-title-wrap');
  const { labels, active } = list.tabs ?? {};
  if (!Array.isArray(labels) || labels.length < 2 || labels.length > 3 ||
      !Number.isInteger(active) || active < 0 || active >= labels.length) {
    wrap.appendChild(el('span', 'modal-title', list.title));
  } else {
    wrap.setAttribute('role', 'group');
    wrap.setAttribute('aria-label', list.title);
    labels.forEach((label, index) => {
      const current = index === active;
      const key = index === (active + 1) % labels.length ? 't' : 'b';
      const pick = list.id === 'listitems' && handlers.keymap === 'bn'
        ? nearbyChoice(list, key) : list.actions?.find(item => item.key === key)?.pick;
      const button = el('button', 'bn-opt-tab' + (current ? ' active' : ''), label);
      button.type = 'button';
      button.setAttribute('aria-pressed', String(current));
      button.disabled = current || !canMutate || Boolean(list.edit) || !pick;
      if (!button.disabled) button.addEventListener('click', () => handlers.onCommand(pick));
      wrap.appendChild(button);
    });
  }
  // The screen, the tiles, the sound and the keys belong to this browser.
  if (list.id === 'options' && handlers.onClientOptions) {
    const own = el('button', 'bn-opt-tab', tr(handlers.lang, '화면과 소리', 'Screen and sound'));
    own.type = 'button';
    own.addEventListener('click', handlers.onClientOptions);
    wrap.appendChild(own);
  }
  if (list.filter) wrap.appendChild(el('span', 'modal-meta bn-fg-yellow', ` / ${list.filter}`));
  return wrap;
}

// Windows that BN draws in the middle of the terminal, with a white frame.
const FRAMES = { 'armor-layers': 'armor', scoreboard: 'scores', factions: 'columns', morale: 'morale',
  safe_mode: 'rules', 'pickup-rules': 'rules', auto_notes: 'rules', zones: 'zones', help: 'help', 'world-mods': 'mods' };

// BN `draw_tabs`: boxes that stand on the frame, the open one between < and >.
function frameTabs(labels, active, choose) {
  const wrap = el('div', 'frame-tabs');
  wrap.setAttribute('role', 'group');
  labels.forEach((label, index) => {
    const current = index === active;
    const button = el('button', 'frame-tab' + (current ? ' active' : ''), label);
    button.type = 'button';
    button.setAttribute('aria-pressed', String(current));
    const pick = current ? null : choose(index);
    button.disabled = !pick;
    if (pick) button.addEventListener('click', pick);
    wrap.appendChild(button);
  });
  return wrap;
}

function sheetLine(line) {
  const row = el('div', 'frame-line');
  row.appendChild(el('span', 'xt-fg-' + line.fg, line.text));
  if (line.mid) row.appendChild(el('span', 'frame-mid xt-fg-' + line.mid[1], line.mid[0]));
  if (line.right) row.appendChild(el('span', 'xt-fg-' + line.right[1], line.right[0]));
  return row;
}

function listFrameTabs(list, canMutate, handlers) {
  const { labels, active } = list.tabs;
  return frameTabs(labels, active, index => {
    const forward = index === (active + 1) % labels.length;
    const adjacent = forward || index === (active + labels.length - 1) % labels.length;
    const pick = canMutate && !list.edit && adjacent && tabChoice(list, !forward);
    return pick && (() => handlers.onCommand(pick));
  });
}

/** `scores_ui.cpp`, `faction.cpp` and `morale.cpp` on a wide screen. */
function renderFrame(root, snapshot, canMutate, lang, handlers, keepValue) {
  const { list } = snapshot;
  if (list.tabs?.labels?.length) root.appendChild(listFrameTabs(list, canMutate, handlers));
  else root.appendChild(el('div', 'frame-title bn-fg-white', list.title));
  const body = el('div', 'frame-body');
  const rowsWrap = el('div', 'frame-rows');
  const rows = list.rows ?? [];
  const selected = rows.find(row => row.selected);
  const frame = listFrame(list, snapshot, handlers);
  const columns = frame === 'columns';
  const armor = frame === 'armor';
  const caption = (left, right) => {
    const line = el('div', 'frame-line bn-fg-gray');
    line.appendChild(el('span', '', left));
    line.appendChild(el('span', '', right));
    return line;
  };
  if (armor) rowsWrap.appendChild(caption(tr(lang, '(가장 안쪽)', '(Innermost)'), tr(lang, '수납 (L)', 'Storage (L)')));
  for (const row of windowedSlice(rows, rows.indexOf(selected), MAX_MODAL_DOM_ROWS)) {
    const block = el('button', 'frame-row' + (row.selected ? ' selected' : ''));
    block.type = 'button';
    block.dataset.rowId = String(row.id);
    block.disabled = !canMutate || Boolean(list.edit);
    const lines = row.lines ?? [];
    if (armor && lines.length) block.appendChild(sheetLine(lines[0]));
    else if (lines.length) lines.forEach(line => block.appendChild(sheetLine(line)));
    else {
      block.appendChild(el('span', '', row.cells[0]));
      if (row.cells.length > 1) block.appendChild(el('span', 'frame-cell', row.cells.slice(1).join('  ')));
    }
    if (row.command) block.addEventListener('click', () => handlers.onCommand(row.command));
    rowsWrap.appendChild(block);
  }
  const empty = () => el('div', 'frame-empty', list.empty ?? tr(lang, '항목이 없습니다.', 'No entries.'));
  if (!rows.length && !columns) rowsWrap.appendChild(empty());
  body.appendChild(rowsWrap);
  if (armor) {
    const notes = el('div', 'frame-notes');
    const about = el('div', 'armor-about');
    selected?.lines?.slice(1).forEach(line => about.appendChild(sheetLine(line)));
    notes.appendChild(about);
    const burden = el('div', 'armor-burden');
    list.foot.forEach(line => burden.appendChild(sheetLine(line)));
    notes.appendChild(burden);
    body.appendChild(notes);
    const parts = el('div', 'frame-notes armor-parts');
    parts.appendChild(caption(tr(lang, '(가장 안쪽)', '(Innermost)'), tr(lang, '방해도', 'Encumbrance')));
    list.side.forEach(line => parts.appendChild(sheetLine(line)));
    body.appendChild(parts);
  }
  if (columns) {
    const notes = el('div', 'frame-notes');
    if (!rows.length) notes.appendChild(empty());
    else if (selected) {
      notes.appendChild(el('div', 'bn-fg-white', selected.cells[0]));
      notes.appendChild(el('div', 'list-detail', selected.detail || selected.cells.slice(1).join('  ')));
    }
    body.appendChild(notes);
  }
  root.appendChild(body);
  if (list.foot?.length && !armor) {
    const foot = el('div', 'frame-foot');
    list.foot.forEach(line => foot.appendChild(sheetLine(line)));
    root.appendChild(foot);
  }
  appendListEditor(root, snapshot, canMutate, lang, handlers, keepValue);
  root.appendChild(menuLegend(snapshot, canMutate, lang, handlers));
  rowsWrap.querySelector('.selected')?.scrollIntoView?.({ block: list.id === 'scoreboard' ? 'start' : 'nearest' });
}

// `safemode::show` and `auto_pickup::user_interface`: the cells of a rule and
// the action that changes each one. The first cell is only its number.
const RULE_COLUMNS = {
  safe_mode: { edits: ['', '.', 'b', 'h', 'm', 'z'], cells: row => row.cells },
  'pickup-rules': { edits: ['', '.', 'm'], cells: row => row.cells.slice(0, 3) },
};
const ruleColumns = new WeakMap();

function ruleColumn(root, list) {
  const kept = ruleColumns.get(root);
  return kept?.id === list.id ? kept.column : 1;
}

/** Left and Right move the column cursor; Enter changes the cell under it. */
export function ruleColumnKey(root, list, action) {
  const edits = RULE_COLUMNS[list?.id]?.edits;
  if (!edits || list.edit) return null;
  const last = list.id === 'safe_mode' && !list.tabs ? 4 : edits.length - 1;
  const column = ruleColumn(root, list);
  if (action === 'edit') return list.actions?.find(item => item.key === edits[column])?.pick ?? null;
  const next = action === 'left' ? (column === 1 ? last : column - 1) : column === last ? 1 : column + 1;
  ruleColumns.set(root, { id: list.id, column: next });
  return null;
}

// BN auto_note_manager_gui keeps the global switch available before the
// first discovery. Row actions always refer to a visible, selected extra.
function renderAutoNotes(root, snapshot, canMutate, lang, handlers, keepValue) {
  const { list } = snapshot;
  const can = canMutate && !list.edit;
  const title = tr(lang, '자동 메모 관리자', 'AUTO NOTES MANAGER');
  root.appendChild(el('div', 'frame-title rules-title bn-fg-lred', title));
  const hint = shortcutHints(list, can, lang, handlers, autoNoteChoice);
  const head = el('div', 'rules-head');
  const hints = el('div', 'rules-hints');
  hint(hints, 'e', 'E', '활성화', 'nable');
  hint(hints, 'd', 'D', '비활성화', 'isable');
  hint(hints, '.', 'Enter', '전환', ' - Toggle');
  head.appendChild(hints);
  const option = el('div', 'rules-option');
  option.appendChild(el('span', 'bn-fg-white', tr(lang, '자동 메모 설정:', 'Auto notes enabled:')));
  option.appendChild(el('span', list.switched ? 'bn-fg-lgreen' : 'bn-fg-lred',
    list.switched ? tr(lang, '켬', 'True') : tr(lang, '끔', 'False')));
  hint(option, 't', 'S', '전환', 'witch');
  head.appendChild(option);
  root.appendChild(head);

  const rows = list.rows ?? [];
  const selected = rows.findIndex(row => row.selected);
  const wrap = el('div', 'frame-rows auto-notes-wrap');
  const table = el('table', 'auto-notes-table');
  table.setAttribute('aria-label', title);
  const header = el('thead');
  const caption = el('tr', 'rules-caption');
  for (const label of [tr(lang, '특이한 지역', 'Map Extra'), tr(lang, '기호', 'Symbol'), tr(lang, '활성화', 'Enabled')]) {
    const column = el('th', '', label);
    column.setAttribute('scope', 'col');
    caption.appendChild(column);
  }
  header.appendChild(caption);
  table.appendChild(header);
  const body = el('tbody');
  if (!rows.length) {
    const empty = el('tr');
    const cell = el('td', 'frame-empty', list.empty);
    cell.colSpan = 3;
    empty.appendChild(cell);
    body.appendChild(empty);
  }
  for (const row of windowedSlice(rows, selected, MAX_MODAL_DOM_ROWS)) {
    const line = el('tr', 'auto-note-row' + (row.selected ? ' selected' : ''));
    const name = el('td');
    const button = el('button', 'auto-note-name');
    button.type = 'button';
    button.setAttribute('aria-pressed', String(row.tone !== 'muted'));
    button.dataset.rowId = String(row.id);
    button.disabled = !can || !row.enabled || !row.command;
    button.appendChild(el('span', 'rules-cursor bn-fg-yellow', row.selected ? '>> ' : '   '));
    button.appendChild(el('span', row.selected ? 'rules-current' : '', row.cells[0]));
    if (!button.disabled) button.addEventListener('click', () => handlers.onCommand(row.command));
    name.appendChild(button);
    line.appendChild(name);
    line.appendChild(el('td', 'bn-fg-lblue', row.cells[1]));
    line.appendChild(el('td', row.tone === 'muted' ? 'bn-fg-red' : 'bn-fg-green', row.cells[2]));
    body.appendChild(line);
  }
  table.appendChild(body);
  wrap.appendChild(table);
  root.appendChild(wrap);
  if (rows[selected]?.detail) root.appendChild(el('div', 'auto-note-detail', rows[selected].detail));
  if (list.filter) root.appendChild(el('div', 'bn-fg-yellow', '/ ' + list.filter));
  appendListEditor(root, snapshot, canMutate, lang, handlers, keepValue);
  root.appendChild(menuLegend({ ...snapshot, list: { ...list, actions: [] } }, can, lang, handlers));
  wrap.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

function renderRules(root, snapshot, canMutate, lang, handlers, keepValue) {
  const { list } = snapshot;
  const safe = list.id === 'safe_mode';
  const { edits, cells } = RULE_COLUMNS[list.id];
  const can = canMutate && !list.edit;
  const pickOf = key => list.actions?.find(item => item.key === key)?.pick;
  root.appendChild(el('div', 'frame-title rules-title bn-fg-lred', safe
    ? tr(lang, '안전모드 관리자', 'SAFE MODE MANAGER') : tr(lang, '자동 줍기 관리자', 'AUTO PICKUP MANAGER')));

  const head = el('div', 'rules-head');
  const hints = el('div', 'rules-hints');
  const scoped = list.tabs?.labels?.length === 2;
  const hint = shortcutHints(list, can, lang, handlers, scoped ? (_, key) => pickOf(key) : undefined);
  hint(hints, 'a', 'A', '추가', 'dd');
  hint(hints, 'x', 'R', '제거', 'emove');
  hint(hints, safe ? 'g' : 'c', 'C', '복사', 'opy');
  if (scoped) hint(hints, safe ? '0' : 'g', 'M', '이동', 'ove');
  hint(hints, 'e', 'E', '활성', 'nable');
  hint(hints, 'd', 'D', '비활성', 'isable');
  if (safe) hint(hints, 'f', '~', '기본 규칙', ' Default rule');
  if (!safe || scoped) hint(hints, safe ? 'y' : 'v', 'T', '테스트', 'est');
  hint(hints, 'u', '+', '아래로', ' Move down');
  hint(hints, 'n', '-', '위로', ' Move up');
  if (safe && pickOf('c')) hint(hints, 'c', 'I', '무시한 적 잊기', ' Forget ignored');
  if (!safe) hint(hints, 'i', 'I', '물품에서 추가', ' Add from item');
  const edit = pickOf(edits[ruleColumn(root, list)]);
  if (edit) {
    const button = el('button', 'rules-hint');
    button.type = 'button';
    button.disabled = !can;
    button.appendChild(el('span', 'bn-fg-lgreen', 'Enter'));
    button.appendChild(el('span', '', tr(lang, ' 수정', '-Edit')));
    button.addEventListener('click', () => handlers.onCommand(ruleColumnKey(root, list, 'edit')));
    hints.appendChild(button);
  }
  head.appendChild(hints);
  const option = el('div', 'rules-option');
  option.appendChild(el('span', 'bn-fg-white', safe
    ? tr(lang, '안전모드 작동:', 'Safe Mode enabled:') : tr(lang, '자동 줍기 설정:', 'Auto pickup enabled:')));
  option.appendChild(el('span', list.switched ? 'bn-fg-lgreen' : 'bn-fg-lred',
    list.switched ? tr(lang, '켬', 'True') : tr(lang, '끔', 'False')));
  hint(option, safe ? 't' : 'o', 'S', '전환', 'witch');
  head.appendChild(option);
  root.appendChild(head);

  if (scoped) {
    const tabs = listFrameTabs(list, can, handlers);
    tabs.appendChild(el('span', 'rules-tab-key bn-fg-lgreen', tr(lang, 'Tab-페이지 전환', 'Tab-Switch Page')));
    root.appendChild(tabs);
  }
  const table = el('div', 'frame-body rules-table');
  const caption = el('div', 'rules-row rules-caption bn-fg-white');
  for (const text of ['#', tr(lang, '규칙', 'Rules'), ...safe
    ? [tr(lang, '태도', 'Attitude'), tr(lang, '범위', 'Dist'), 'B/W', ...(scoped ? [tr(lang, '분류', 'Cat')] : [])] : ['I/E']]) caption.appendChild(el('span', '', text));
  table.appendChild(caption);
  const rows = list.rows ?? [];
  const wrap = el('div', 'frame-rows');
  if (!rows.length) wrap.appendChild(el('div', 'frame-empty bn-fg-white', list.empty ?? tr(lang, '항목이 없습니다.', 'No entries.')));
  for (const row of windowedSlice(rows, rows.findIndex(item => item.selected), MAX_MODAL_DOM_ROWS)) {
    const line = el('button', 'rules-row ' + (row.tone ? 'bn-fg-gray' : 'bn-fg-white') + (row.selected ? ' selected' : ''));
    line.type = 'button';
    line.dataset.rowId = String(row.id);
    line.disabled = !can;
    cells(row).forEach((text, column) => {
      const cell = el('span', '');
      if (column === 1) cell.appendChild(el('span', 'bn-fg-yellow rules-cursor', row.selected ? '>> ' : '   '));
      const current = row.selected && column === ruleColumn(root, list);
      const value = el('span', current ? 'rules-current' : '', text);
      cell.appendChild(value);
      // A click on a cell of the chosen rule changes it, as Enter does.
      if (row.selected && column) cell.addEventListener('click', event => {
        if (!can) return;
        event.stopPropagation();
        ruleColumns.set(root, { id: list.id, column });
        const pick = ruleColumnKey(root, list, 'edit');
        if (pick) handlers.onCommand(pick);
      });
      line.appendChild(cell);
    });
    if (row.command) line.addEventListener('click', () => handlers.onCommand(row.command));
    wrap.appendChild(line);
  }
  table.appendChild(wrap);
  root.appendChild(table);
  if (scoped) root.appendChild(el('div', 'rules-scope bn-fg-gray', safe ? tr(lang,
    '전역 규칙은 이 저장 파일에서만 사용합니다. 전역 규칙 다음에 캐릭터 규칙을 적용합니다.',
    'Global rules apply only to this save. They run before Character rules.') : tr(lang,
    '전역 규칙은 이 저장 파일에서만 사용합니다. 전역 규칙 다음에 캐릭터 규칙을 적용하며 마지막으로 일치한 규칙이 우선합니다.',
    'Global rules apply only to this save. They run before Character rules. The last match wins.')));
  appendListEditor(root, snapshot, canMutate, lang, handlers, keepValue);
  root.appendChild(frameBack(canMutate, lang, handlers));
  wrap.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

function frameBack(canMutate, lang, handlers) {
  const foot = el('div', 'modal-footer');
  const back = el('button', 'legend-btn');
  back.type = 'button';
  back.disabled = !canMutate;
  back.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  back.appendChild(el('span', '', tr(lang, ' 뒤로', ' Back')));
  back.addEventListener('click', handlers.onBack);
  foot.appendChild(back);
  return foot;
}

// `<press_...>` marks of the help and the actions of the key table.
const HELP_KEYS = { construction: 'construct', reload: 'reload_item' };
const HELP_INKS = { light_gray: 'gray', pink: 'lmagenta' };
const HELP_ARROWS = { UP: '↑', DOWN: '↓', LEFT: '←', RIGHT: '→' };

/** Text with BN's marks for colours and keys, as nodes. */
export function markedText(text, snapshot, bindings) {
  const line = el('div', 'help-text');
  let color = '';
  for (const part of text.split(/(<press_\w+>|<color_\w+>|<\/color>)/)) {
    const [, kind, name] = part.match(/^<(press|color)_(\w+)>$/) ?? [];
    if (kind === 'color') color = 'bn-fg-' + (HELP_INKS[name] ?? name.replace('light_', 'l').replace('dark_', 'd'));
    else if (part === '</color>') color = '';
    else if (kind) {
      const key = HELP_ARROWS[name] ?? bnAction(HELP_KEYS[name] ?? name, snapshot, bindings)?.key;
      line.appendChild(el('span', 'bn-fg-lblue', key || '?'));
    } else if (part) line.appendChild(el('span', color, part));
  }
  return line;
}

/** `help::display_help`: the topics in two columns, then one long text. */
function renderTopics(root, snapshot, canMutate, lang, handlers, keepValue) {
  const { list } = snapshot;
  const can = canMutate && !list.edit;
  root.appendChild(el('div', 'frame-title rules-title help-title', tr(lang, '도움말', 'HELP')));
  if (list.passage) {
    const text = el('div', 'frame-body help-page');
    text.tabIndex = 0;
    text.appendChild(el('div', 'bn-fg-lblue', list.title));
    (list.passage.marked ?? list.passage.paragraphs).forEach(paragraph =>
      text.appendChild(markedText(paragraph, snapshot, handlers.bindings)));
    // One scrolling text: the keys must not move a cursor on the server.
    text.addEventListener('keydown', event => {
      if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(event.key)) event.stopPropagation();
    });
    root.appendChild(text);
    root.appendChild(frameBack(canMutate, lang, handlers));
    if (canMutate && !snapshot.question) text.focus?.();
    return;
  }
  const body = el('div', 'frame-body help-topics');
  body.appendChild(el('div', 'help-intro bn-fg-white', tr(lang,
    '다음 항목 중 도움말을 보고 싶은 주제에 해당하는 키를 누르세요:\n게임으로 돌아가려면 ESC를 누르세요.',
    'Please press one of the following for help on that topic:\nPress ESC to return to the game.')));
  const columns = el('div', 'help-columns');
  for (const row of list.rows) {
    const topic = el('button', 'help-topic bn-fg-white' + (row.selected ? ' selected' : ''));
    topic.type = 'button';
    topic.dataset.rowId = String(row.id);
    topic.disabled = !can;
    topic.appendChild(el('span', 'bn-fg-lblue', row.cells[0]));
    topic.appendChild(el('span', '', ': ' + row.cells[1]));
    topic.addEventListener('click', () => handlers.onCommand({ cmd: 'choose', panel: list.id, row: row.id, action: '.' }));
    columns.appendChild(topic);
  }
  body.appendChild(columns);
  root.appendChild(body);
  appendListEditor(root, snapshot, canMutate, lang, handlers, keepValue);
  root.appendChild(frameBack(canMutate, lang, handlers));
  columns.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

const zoneManager = list => Boolean(list.actions?.some(item => item.key === 'g'));

/** `game::zones_manager`: beside the map, where the sidebar stands. */
function renderZones(root, snapshot, canMutate, lang, handlers, keepValue) {
  const { list } = snapshot;
  const can = canMutate && !list.edit;
  root.appendChild(el('div', 'frame-title bn-fg-white', tr(lang, '영역 관리자', 'Zones manager')));
  const body = el('div', 'frame-body');
  const wrap = el('div', 'frame-rows');
  const rows = list.rows ?? [];
  const selected = rows.find(row => row.selected);
  if (!rows.length) {
    wrap.appendChild(el('div', 'frame-empty', list.filter ? tr(lang, '항목이 없습니다.', 'No entries.')
      : tr(lang, '정의된 영역이 없습니다.', 'No Zones defined.')));
  }
  for (const row of windowedSlice(rows, rows.indexOf(selected), MAX_MODAL_DOM_ROWS)) {
    const current = row === selected;
    const line = el('button', 'zone-row bn-fg-' +
      (current ? (row.tone ? 'green' : 'lgreen') : row.tone ? 'gray' : 'white') + (current ? ' selected' : ''));
    line.type = 'button';
    line.dataset.rowId = String(row.id);
    line.disabled = !can;
    line.appendChild(el('span', 'bn-fg-yellow', current ? '>>' : ''));
    line.appendChild(el('span', 'zone-name', row.cells[1]));
    line.appendChild(el('span', '', row.cells[3]));
    if (row.command) line.addEventListener('click', () => handlers.onCommand(row.command));
    wrap.appendChild(line);
  }
  body.appendChild(wrap);
  root.appendChild(body);
  const about = el('div', 'zone-about');
  const options = el('div', 'zone-options');
  if (selected) {
    options.appendChild(el('div', 'bn-fg-white', selected.cells[2]));
    options.appendChild(el('div', 'bn-fg-gray', selected.detail));
  }
  about.appendChild(options);
  const hint = shortcutHints(list, can, lang, handlers);
  const hints = el('div', 'rules-hints');
  hint(hints, 'a', 'A', '추가', 'dd');
  hint(hints, 'x', 'R', '제거', 'emove');
  hint(hints, 'e', 'E', '활성', 'nable');
  hint(hints, 'd', 'D', '비활성', 'isable');
  hint(hints, 'u', '+', '아래로', ' Move down');
  hint(hints, 'n', '-', '위로', ' Move up');
  hint(hints, '.', 'Enter', '수정', '-Edit');
  hint(hints, 'm', 'M', '지도', 'ap');
  // These three say what they do next.
  for (const [action, key] of [['f', 'S'], ['o', 'O'], ['g', 'G']]) {
    const label = list.actions.find(item => item.key === action)?.label;
    if (label) hint(hints, action, key, label, ' ' + label);
  }
  about.appendChild(hints);
  root.appendChild(about);
  appendListEditor(root, snapshot, canMutate, lang, handlers, keepValue);
  root.appendChild(frameBack(canMutate, lang, handlers));
  wrap.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

// BN prints "<A>dd" with a green A; Korean puts the key before the word.
function shortcutHints(list, can, lang, handlers, choice) {
  return (into, action, key, ko, en) => {
    const item = list.actions?.find(entry => entry.key === action);
    // Rule managers keep unavailable shortcuts visible on an empty list.
    if (!item && !choice) return;
    const pick = choice ? choice(list, action) : item.pick;
    const button = el('button', 'rules-hint');
    button.type = 'button';
    button.disabled = !can || !pick;
    button.setAttribute('data-key', action);
    if (item?.label) labelControl(button, item.label);
    button.appendChild(el('span', 'bn-fg-lgreen', key));
    button.appendChild(el('span', '', tr(lang, ' ' + ko, en)));
    if (!button.disabled) button.addEventListener('click', () => handlers.onCommand(pick));
    into.appendChild(button);
  };
}

function listFrame(list, snapshot, handlers) {
  // The dialogs of the armor list and a companion's list have no columns.
  if (list.id === 'armor-layers' && !list.side?.length) return '';
  // The type picker and the editor of a zone are plain menus in BN.
  if (list.id === 'zones' && !zoneManager(list)) return '';
  // Neither have the item pages of the pickup rules.
  if (['safe_mode', 'pickup-rules', 'auto_notes'].includes(list.id) && list.switched == null) return '';
  return handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario' && FRAMES[list.id] || '';
}

const powerNotes = new WeakMap();
// What `=` waits for: 'pick' for an entry, then the id of that entry.
const powerPrompts = new WeakMap();
// A sort is local to the browser. The game owns a pending start threshold.
const powerChoices = new WeakMap();
const bionicSorts = [
  ['p', '전력 사용량', 'Power usage'], ['n', '이름', 'Name'],
  ['i', '수동 (단축키)', 'Manual (shortcut)'], ['o', '없음', 'None'],
];
const bionicStarts = [
  ['o', '전력 소진 시', 'No Power Left'], ['t', '25% 미만', 'Below 25 %'],
  ['f', '50% 미만', 'Below 50 %'], ['s', '75% 미만', 'Below 75 %'], ['a', '99% 미만', 'Below 99 %'],
];

function powerChoice(root, sheet) {
  if (sheet.kind !== 'bionics') return null;
  const choice = powerChoices.get(root);
  if (sheet.choosing_start) return { options: bionicStarts, at: choice?.start ?? 0 };
  return choice?.sort != null ? { options: bionicSorts, at: choice.sort } : null;
}

function answerPowerChoice(root, sheet, action, keep, { options, at }) {
  if (action === 'up' || action === 'down') {
    const next = (at + (action === 'up' ? -1 : 1) + options.length) % options.length;
    powerChoices.set(root, sheet.choosing_start ? { start: next } : { sort: next });
    return null;
  }
  const key = action === 'confirm' ? options[at][0] : action;
  const cancel = key === 'cancel' || key === ' ';
  if (!cancel && !options.some(([letter]) => letter === key)) return null;
  powerChoices.delete(root);
  if (sheet.choosing_start) return [{ cmd: 'key', key: cancel ? '0' : key }];
  if (!cancel) keep.sortBy(key);
  return null;
}

/**
 * BN gives a letter to each trait and to each bionic that can be switched
 * (`add_bionic`), except the letters that the bionics window reads as actions.
 */
function powerOrder(sheet, { saved, sort = 'p' } = {}) {
  const bionics = sheet.kind === 'bionics';
  const letters = new Map();
  const used = new Set();
  for (const row of sheet.rows) {
    const letter = saved?.[row.id];
    if (!letter || used.has(letter) || letter === ' ' && !bionics || bionics && 'sSHA'.includes(letter)) continue;
    letters.set(row, letter);
    if (letter !== ' ') used.add(letter);
  }
  const free = [...POWER_CHARS].filter(letter => !used.has(letter) && !(bionics && 'qsQSHA'.includes(letter)));
  for (const row of sheet.rows) {
    if (!letters.has(row)) letters.set(row, (bionics && !row.active ? null : free.shift()) ?? ' ');
  }
  // Only the presentation changes. Commands still use the server's row.
  const compare = (a, b) => {
    if (!bionics) return POWER_CHARS.indexOf(letters.get(a)) - POWER_CHARS.indexOf(letters.get(b));
    if (sort === 'o') return a.at - b.at;
    if (sort === 'i') return letters.get(a).charCodeAt(0) - letters.get(b).charCodeAt(0);
    const power = sort === 'p' ? (a.sort_power ?? 0) - (b.sort_power ?? 0) : 0;
    return power || a.name.localeCompare(b.name);
  };
  const rows = [...sheet.rows].sort((a, b) => a.active - b.active || compare(a, b));
  const selected = rows.find(row => row.page === sheet.page && row.at === sheet.at) ?? null;
  return { rows, letters, selected, active: selected?.active ?? true };
}

/** What the keyboard needs to know: the letters in use, and an open prompt. */
export function powerInput(root, sheet, keep) {
  const { letters } = powerOrder(sheet, keep);
  const prompt = powerPrompts.has(root) || Boolean(powerChoice(root, sheet));
  return { prompt, letters: [...letters.values()].filter(letter => letter !== ' ').join('') };
}

/** The answers to `=`: an entry, then its new letter. */
function powerAnswer(root, sheet, action, keep, { rows, letters, selected }) {
  const waiting = powerPrompts.get(root);
  if (waiting === 'pick') {
    const row = action === 'confirm' ? selected : rows.find(entry => action !== ' ' && letters.get(entry) === action);
    if (row) powerPrompts.set(root, row.id);
    else powerPrompts.delete(root);
    return null;
  }
  const row = rows.find(entry => entry.id === waiting);
  if (row && action !== 'cancel') {
    // A key that is no letter leaves the question open.
    if (action.length !== 1 || action !== ' ' && !POWER_CHARS.includes(action)) return null;
    if (sheet.kind === 'bionics' && 'sSHA'.includes(action)) return null;
    const other = action !== ' ' && rows.find(entry => entry !== row && letters.get(entry) === action);
    if (other) letters.set(other, letters.get(row));
    letters.set(row, action);
    // Every letter of the window stays, also the ones that BN gave itself.
    keep.store(Object.fromEntries(rows.filter(entry => letters.get(entry) !== ' ' || entry.active || keep.saved?.[entry.id])
      .map(entry => [entry.id, letters.get(entry)])));
  }
  powerPrompts.delete(root);
  return null;
}

/**
 * The commands that move the server's cursor to `row`. The usable traits are
 * another page there.
 */
function powerSteps(sheet, row) {
  const steps = [];
  if (row.page !== sheet.page) steps.push({ cmd: 'key', key: row.page });
  const from = row.page === sheet.page ? sheet.at : 0;
  if (row.at !== from) steps.push({ cmd: 'scroll', rows: row.at - from });
  return steps;
}

/** A key of the bionics or mutations window. Returns the commands to send. */
export function powerKey(root, sheet, action, keep) {
  const choice = powerChoice(root, sheet);
  if (choice) return answerPowerChoice(root, sheet, action, keep, choice);
  const order = powerOrder(sheet, keep);
  const { rows, letters, selected, active } = order;
  if (action === 'reassign') {
    powerPrompts.set(root, 'pick');
    return null;
  }
  const moving = ['up', 'down', 'tab'].includes(action);
  if (powerPrompts.has(root) && !(moving && powerPrompts.get(root) === 'pick')) {
    return powerAnswer(root, sheet, action, keep, order);
  }
  if (sheet.kind === 'bionics') {
    if (action === 's') {
      const sort = bionicSorts.findIndex(([letter]) => letter === keep?.sort);
      powerChoices.set(root, { sort: Math.max(0, sort) });
      return null;
    }
    if (/^[SHA]$/.test(action)) return selected ? [{ cmd: 'key', key: action }] : [];
  }
  if (action === 'examine') {
    powerNotes.set(root, !powerNotes.get(root));
    return null;
  }
  const tab = sheet.kind === 'bionics' ? rows.filter(row => row.active === active) : rows;
  if (action === 'tab') {
    const other = rows.find(row => row.active !== active);
    return other ? powerSteps(sheet, other) : [];
  }
  if (action === 'up' || action === 'down') {
    if (!tab.length) return [];
    const at = tab.indexOf(selected);
    const next = tab[(at + (action === 'up' ? tab.length - 1 : 1)) % tab.length];
    return powerSteps(sheet, next);
  }
  const row = rows.find(entry => action !== ' ' && letters.get(entry) === action);
  if (!row) return [];
  const steps = powerSteps(sheet, row);
  // Examining only shows the text. A passive one has nothing to switch.
  if (!powerNotes.get(root) && row.active) steps.push({ cmd: 'key', key: '.' });
  return steps;
}

/** BN's popup for the new letter, with the letters to touch. */
function powerLetterPrompt(row, can, lang, act, bionics) {
  const box = el('div', 'power-prompt');
  box.setAttribute('role', 'dialog');
  box.appendChild(el('div', '', tr(lang,
    `${row.name}; 할당할 새 키를 누르세요. 스페이스 바를 누르면 초기화되며, Esc 키를 누르면 취소됩니다.`,
    `${row.name}; enter new letter.  Space to clear.  Esc to cancel.`)));
  const keys = el('div', 'power-letters');
  const letters = [...POWER_CHARS].filter(letter => !(bionics && 'sSHA'.includes(letter)));
  for (const [action, label] of [...letters.map(letter => [letter, letter]),
    [' ', tr(lang, '초기화', 'Clear')], ['cancel', tr(lang, '취소', 'Cancel')]]) {
    const button = el('button', 'power-letter', label);
    button.type = 'button';
    button.disabled = !can;
    button.addEventListener('click', act(action));
    keys.appendChild(button);
  }
  box.appendChild(keys);
  return box;
}

function powerChoicePrompt(choice, can, lang, act) {
  const box = el('div', 'power-prompt power-options');
  box.setAttribute('role', 'dialog');
  box.appendChild(el('div', 'bn-fg-white', choice.options === bionicSorts
    ? tr(lang, '바이오닉 정렬 기준', 'Sort bionics by:')
    : tr(lang, '자동 시동 전력 기준', 'Choose Start Power Level Threshold')));
  choice.options.forEach(([key, ko, en], index) => {
    const button = el('button', 'power-letter' + (choice.at === index ? ' selected' : ''), '[' + key + '] ' + tr(lang, ko, en));
    button.type = 'button';
    button.disabled = !can;
    button.addEventListener('click', act(key));
    box.appendChild(button);
  });
  const cancel = el('button', 'power-letter', tr(lang, '[Esc] 취소', '[Esc] Cancel'));
  cancel.type = 'button';
  cancel.disabled = !can;
  cancel.addEventListener('click', act('cancel'));
  box.appendChild(cancel);
  return box;
}

/** `bionics_ui.cpp` and `mutation_ui.cpp`. */
function renderPowers(root, snapshot, role, lang, handlers) {
  const sheet = snapshot.powers;
  const choice = powerChoice(root, sheet);
  const can = canSendCommand(role) && !choice;
  const bionics = sheet.kind === 'bionics';
  const examining = Boolean(powerNotes.get(root));
  const { rows, letters, selected, active } = powerOrder(sheet, handlers.powerLetters);
  const waiting = powerPrompts.get(root);
  const renamed = waiting && rows.find(row => row.id === waiting);
  if (waiting && waiting !== 'pick' && !renamed) powerPrompts.delete(root);
  const act = action => () => handlers.onLocal?.('power_' + action);
  root.hidden = false;
  root.textContent = '';
  root.dataset.frame = 'powers';
  root.appendChild(el('div', 'power-title bn-fg-lred', bionics
    ? tr(lang, '바이오닉', 'BIONICS') : tr(lang, '돌연변이', 'MUTATIONS')));
  const head = el('div', 'power-head');
  const help = el('div', 'power-help bn-fg-white');
  if (waiting) {
    help.appendChild(el('span', '', bionics
      ? tr(lang, '단축키 변경 중. 단축키를 변경하고 싶은 바이오닉을 선택하거나, 스페이스 바를 눌러 취소합니다.',
        'Reassigning.  Select a bionic to reassign or press SPACE to cancel.')
      : tr(lang, '재지정  단축키를 변경하고 싶은 돌연변이를 선택하거나, 스페이스 바를 눌러 취소합니다.',
        'Reassigning.  Select a mutation to reassign or press SPACE to cancel.')));
  } else {
    help.appendChild(el('span', examining ? 'bn-fg-lblue' : 'bn-fg-green',
      examining ? tr(lang, '확인중', 'Examining') : tr(lang, '활성화', 'Activating')));
    const [, ko, en] = bionicSorts.find(([key]) => key === handlers.powerLetters?.sort) ?? bionicSorts[0];
    for (const [key, label, action] of [
      ['!', examining ? tr(lang, '사용하기', 'Activate') : tr(lang, '조사', 'Examine'), 'examine'],
      ['=', tr(lang, '재배정', 'Reassign'), 'reassign'],
      ...(bionics ? [
        ['TAB', tr(lang, '탭 전환', 'Switch tabs'), 'tab'],
        ['S', tr(lang, '연료 절약 모드 전환', 'Toggle fuel saving mode'), 'S'],
        ['H', tr(lang, '스프라이트 표시 전환', 'Toggle sprite visibility'), 'H'],
        ['A', tr(lang, '자동 시동 모드 전환', 'Toggle auto start mode'), 'A'],
        ['s', tr(lang, '정렬: ', 'Sort: ') + tr(lang, ko, en), 's'],
      ] : []),
    ]) {
      const button = el('button', 'power-key', ' [');
      button.type = 'button';
      button.disabled = !can || !selected && /^[SHA]$/.test(key);
      button.appendChild(el('span', 'bn-fg-yellow', key));
      button.appendChild(el('span', '', `] ${label}`));
      button.addEventListener('click', act(action));
      help.appendChild(button);
    }
  }
  if (sheet.warning) help.appendChild(el('div', 'bn-fg-lred', sheet.warning));
  head.appendChild(help);
  if (sheet.power) {
    const store = el('div', 'power-store');
    store.appendChild(el('span', '', tr(lang, '생체공학 전력: ', 'Bionic Power: ')));
    store.appendChild(el('span', 'bn-fg-lblue', sheet.power[0]));
    store.appendChild(el('span', '', '/'));
    store.appendChild(el('span', 'bn-fg-lblue', sheet.power[1]));
    head.appendChild(store);
  }
  root.appendChild(head);
  const send = action => () => {
    const steps = powerKey(root, sheet, action, handlers.powerLetters);
    if (steps) steps.forEach(step => handlers.onCommand(step));
  };
  if (bionics) {
    const count = kind => rows.filter(row => row.active === kind).length;
    root.appendChild(frameTabs(
      [`${tr(lang, '활성', 'ACTIVE')} (${count(true)})`, `${tr(lang, '패시브', 'PASSIVE')} (${count(false)})`],
      active ? 0 : 1, () => can && count(!active) > 0 && send('tab')));
  }
  const body = el('div', 'frame-body power-body');
  const column = (kind, title) => {
    const list = el('div', 'power-rows');
    if (title) list.appendChild(el('div', 'power-caption bn-fg-lblue', title));
    const shown = rows.filter(row => row.active === kind);
    if (!shown.length) list.appendChild(el('div', 'power-none', tr(lang, '없음', 'None')));
    for (const row of shown) {
      const text = [row.name, ...row.notes].join(bionics ? ', ' : ' - ');
      const button = el('button', 'power-row xt-fg-' + row.fg + (row === selected ? ' selected' : ''),
        `${letters.get(row)} ${text}`);
      button.type = 'button';
      button.disabled = !can;
      button.addEventListener('click', () => {
        if (powerPrompts.has(root)) {
          powerPrompts.set(root, row.id);
          act('noop')();
          return;
        }
        const steps = powerSteps(sheet, row);
        if (row === selected && row.active && !examining) steps.push({ cmd: 'key', key: '.' });
        steps.forEach(step => handlers.onCommand(step));
      });
      list.appendChild(button);
    }
    return list;
  };
  if (bionics) body.appendChild(column(active));
  else {
    body.appendChild(column(false, tr(lang, '지속형:', 'Passive:')));
    body.appendChild(column(true, tr(lang, '발동형:', 'Active:')));
  }
  if (examining && bionics) body.appendChild(el('div', 'power-detail', sheet.detail));
  else if (sheet.parts?.length) {
    const parts = el('div', 'power-parts');
    sheet.parts.forEach(([name, used, total], index) => {
      const taken = selected?.slots?.find(([part]) => part === index)?.[1];
      const line = el('div', taken ? 'bn-fg-yellow' : '');
      line.appendChild(el('span', 'power-slot', taken ? `(${taken})──< ` : ''));
      line.appendChild(el('span', '', `${name}: ${used}/${total}`));
      parts.appendChild(line);
    });
    body.appendChild(parts);
  }
  root.appendChild(body);
  if (examining && !bionics) root.appendChild(el('div', 'power-detail power-under bn-fg-lblue', sheet.detail));
  if (renamed) root.appendChild(powerLetterPrompt(renamed, can, lang, act, bionics));
  if (choice) root.appendChild(powerChoicePrompt(choice, canSendCommand(role), lang, act));
  const omit = bionics ? ['v', 'd', 'a', 'y', 's'] : ['i', 'f', 'x', 'g'];
  const visible = item => !omit.includes(String(item?.key ?? '').toLowerCase());
  const legendSnap = {
    ...snapshot,
    actions: (snapshot.actions ?? []).filter(visible),
    list: snapshot.list ? {
      ...snapshot.list,
      actions: (snapshot.list.actions ?? []).filter(visible),
    } : snapshot.list,
  };
  root.appendChild(menuLegend(legendSnap, can, lang, handlers));
  body.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

/** `mission_ui.cpp`: the accepted jobs and the text of one of them. */
function renderJournal(root, snapshot, role, lang, handlers) {
  const { journal } = snapshot;
  const can = canSendCommand(role);
  const press = key => () => handlers.onCommand({ cmd: 'key', key });
  root.hidden = false;
  root.textContent = '';
  root.dataset.frame = 'columns';
  root.appendChild(frameTabs(journal.tabs, journal.active, index =>
    can && press(index === (journal.active + 1) % journal.tabs.length ? ']' : '[')));
  const body = el('div', 'frame-body');
  const rows = el('div', 'frame-rows');
  const notes = el('div', 'frame-notes');
  journal.names.forEach((name, index) => {
    const row = el('button', 'frame-row' + (index === journal.selected ? ' selected' : ''), name);
    row.type = 'button';
    row.disabled = !can;
    const step = index - journal.selected;
    row.addEventListener('click', () => step && handlers.onCommand({ cmd: 'scroll', rows: step }));
    rows.appendChild(row);
  });
  if (journal.names.length) {
    notes.appendChild(el('div', 'bn-fg-white', journal.names[journal.selected]));
    notes.appendChild(el('div', '', '\u00a0'));
    journal.notes.forEach(note => notes.appendChild(el('div', 'bn-fg-white', note)));
  } else notes.appendChild(el('div', 'frame-empty', journal.empty));
  body.appendChild(rows);
  body.appendChild(notes);
  root.appendChild(body);
  root.appendChild(menuLegend(snapshot, can, lang, handlers));
  rows.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

// Panels that are a plain `uilist` in BN: a small framed menu over the map.
// A narrow or coarse screen keeps the full panel with its larger targets.
const UILISTS = new Set([
  'animals', 'default-ammo', 'distractions', 'dormant-effects', 'fire', 'interrupted', 'item-actions', 'manual-attack', 'movement-mode', 'reload-item',
  'sample', 'tool-mods', 'unfinished-craft', 'unload-item', 'use-item', 'vehicle-devices', 'vehicle-handling',
  'sleep', 'sleep-question', 'vehicle-turrets', 'wait', 'water-extract', 'work', 'zone-activities',
]);

// Imported worlds use the BN menu and key legend for the sleep question.
function usesBnMenu(snapshot, keymap) {
  const kind = snapshot.overmap_mini?.kind;
  return keymap === 'bn' && (kind === 'scenario' || (kind === 'bn' && snapshot.list?.id === 'sleep'));
}

/**
 * Renders the fullscreen BN 2-pane `ListPanel` (Inventory `i`, Crafting `&`,
 * Nearby `,`, Homestead `*`, Vehicle `^`, etc.) matching `src/inventory_ui.cpp`
 * and `src/crafting_gui.cpp`.
 */
export function renderListModal(listModal, cursorBanner, snapshot, role, lang, handlers) {
  const list = snapshot?.list ?? null;
  const canMutate = canSendCommand(role);
  if (list?.id !== 'listitems' || snapshot.map) nearbyViews.delete(listModal);
  if (list?.id !== 'vehicle-inspection' || snapshot.map || handlers.keymap !== 'bn' ||
      snapshot.overmap_mini?.kind !== 'scenario') vehicleViews.delete(listModal);

  if (!list) {
    listModal.hidden = true;
    listModal.textContent = '';
    listModal.dataset.editKey = '';
    const choices = canMutate && handlers.keymap === 'bn' && snapshot?.map && scenarioMoveChoices(snapshot);
    if (choices) {
      cursorBanner.hidden = false;
      cursorBanner.textContent = '';
      const row = el('div', 'modal-btn-row');
      for (const item of choices.slice(0, MAX_MODAL_DOM_ROWS)) {
        const button = el('button', 'control-btn', `[${item.key}] ${item.label}`);
        button.type = 'button';
        button.addEventListener('click', () => handlers.onCommand(item.pick));
        row.appendChild(button);
      }
      cursorBanner.appendChild(row);
      return;
    }
    const question = canMutate && handlers.keymap === 'bn' && snapshot?.overmap_mini?.kind === 'scenario' &&
      snapshot.map && directionQuestion(snapshot.mode, lang);
    if (question) {
      cursorBanner.hidden = false;
      cursorBanner.textContent = '';
      cursorBanner.appendChild(directionPopup(question,
        tr(lang, '방향키 또는 인접한 칸 선택', 'Use a direction key or tap a nearby tile.'), lang));
      const cancel = el('div', 'modal-btn-row');
      cancel.appendChild(cancelBannerButton(lang, canMutate, handlers.onBack));
      cursorBanner.appendChild(cancel);
      return;
    }
    const aim = snapshot?.aim;
    if (aim && snapshot?.map) {
      cursorBanner.hidden = false;
      cursorBanner.textContent = '';
      const parts = [];
      if (aim.weapon) parts.push(aim.weapon);
      if (aim.ammo) parts.push(aim.ammo);
      if (aim.fire_mode) parts.push(aim.fire_mode);
      const dist = typeof aim.max_range === 'number'
        ? `${aim.distance}/${aim.max_range}`
        : `${aim.distance}`;
      parts.push(`${tr(lang, '거리', 'Dist')} ${dist}`);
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
      const fire = snapshot.actions?.find(item => item.key === '.')?.label ?? tr(lang, '발사', 'Fire');
      const fireKey = handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario' ? 'f / Enter' : '.';
      const fireBtn = el('button', 'control-btn btn-accent', fire + ' (' + fireKey + ')');
      fireBtn.type = 'button';
      fireBtn.disabled = !canMutate;
      fireBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'key', key: '.' }));
      btnRow.appendChild(fireBtn);
      if (handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario') {
        btnRow.className += ' aim-actions';
        for (const key of ['a', 'c', 'p', 'o']) {
          const item = snapshot.actions?.find(row => row.key === key);
          if (item?.pick?.cmd !== 'key') continue;
          const button = el('button', 'control-btn', `[${item.key}] ${item.label}`);
          button.type = 'button';
          button.disabled = !canMutate || (aim.blocked === true && item.key !== 'o');
          if (!button.disabled) button.addEventListener('click', () => handlers.onCommand(item.pick));
          btnRow.appendChild(button);
        }
        if (canMutate && handlers.aimView) {
          for (const [mode, key, label] of [
            ['snap', '*', tr(lang, '대상 자동지정', 'Snap to target')],
            ['shift', 'v', tr(lang, '시점 이동', 'Move view')],
          ]) {
            const button = el('button', 'control-btn', `[${key}] ${label}`);
            button.type = 'button';
            button.setAttribute('aria-pressed', String(handlers.aimView === mode));
            button.addEventListener('click', () => handlers.onAimView('aim_' + mode));
            btnRow.appendChild(button);
          }
        }
      }
      btnRow.appendChild(cancelBannerButton(lang, canMutate, handlers.onBack));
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
    const adjacent = directionPrompt(snapshot);
    const look = list.id === 'look' && snapshot.overmap_mini?.kind === 'scenario' && handlers.keymap === 'bn';
    const hint = adjacent
      ? tr(lang, '방향키나 옆 칸을 눌러 바로 실행', 'Press a direction or tap a tile to act immediately.')
      : look ? tr(lang, 'Enter 또는 왼쪽 클릭으로 종료', 'Enter or left click to finish')
      : tr(lang, '지도에서 칸 선택 (Enter 확인 · Esc 취소)', 'Select square on map (Enter confirm · Esc cancel)');
    if (adjacent && (snapshot.overmap_mini?.kind === 'scenario' || list.id === 'pickup') && handlers.keymap === 'bn') {
      cursorBanner.appendChild(directionPopup(list.title, hint, lang));
    } else {
      cursorBanner.appendChild(el('span', adjacent ? 'bn-fg-yellow adjacent-prompt' : 'bn-fg-yellow', list.title + ' — ' + hint));
    }
    const btnRow = el('div', 'modal-btn-row');
    if (!adjacent || allowsHere(list.id)) {
      const choose = adjacent ? tr(lang, '현재 칸 (5)', 'Here (5)')
        : look ? tr(lang, '칸 정보 (.)', 'Tile information (.)') : tr(lang, '선택', 'Choose');
      const confirmBtn = el('button', 'control-btn btn-accent', choose);
      confirmBtn.type = 'button';
      confirmBtn.disabled = !canMutate;
      confirmBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'key', key: '.' }));
      btnRow.appendChild(confirmBtn);
    }
    if (look) {
      btnRow.className += ' look-actions';
      for (const [key, label] of [
        ['e', tr(lang, '상세', 'Details')], ['f', tr(lang, '빠름', 'Fast')],
        ['0', tr(lang, '복귀', 'Center')], ['V', tr(lang, '목록', 'List')], ['T', tr(lang, '이동', 'Travel')],
        ['<', tr(lang, '위층', 'Up')], ['>', tr(lang, '아래층', 'Down')],
      ]) {
        const button = el('button', 'control-btn', '[' + key + '] ' + label);
        button.type = 'button';
        button.disabled = !canMutate || Boolean(key === 'T' && snapshot.scene?.window?.look_dz);
        if (!button.disabled) button.addEventListener('click', () => handlers.onCommand({ cmd: 'press', key: { char: key === 'V' ? 'v' : key } }));
        btnRow.appendChild(button);
      }
    }
    const cancelBtn = el('button', 'control-btn', tr(lang, '취소', 'Cancel'));
    cancelBtn.type = 'button';
    cancelBtn.disabled = !canMutate;
    cancelBtn.addEventListener('click', handlers.onBack);
    btnRow.appendChild(cancelBtn);
    cursorBanner.appendChild(btnRow);
    return;
  }

  cursorBanner.hidden = true;
  cursorBanner.textContent = '';
  listModal.hidden = false;

  const editKey = list.edit ? list.edit.editor ?? `${list.id}:${list.edit.label}` : '';
  const prevInput = listModal.dataset.editKey === editKey
    ? matchingEditor(listModal.querySelector('input.edit-input'), list.edit) : null;
  const keepValue = canMutate && prevInput && document.activeElement === prevInput ? prevInput.value : null;
  // Replacing a live input here would commit the unfinished Korean syllable.
  if (canMutate && composingDraft(prevInput, snapshot)) return;

  listModal.textContent = '';
  listModal.dataset.editKey = editKey;
  listModal.dataset.panel = list.id;
  const nearby = list.id === 'listitems' && list.nearby;
  listModal.dataset.nearby = nearby ? 'true' : 'false';
  listModal.dataset.uilist = String((UILISTS.has(list.id) || list.id === 'zones' && !zoneManager(list)) &&
    !list.passage && !list.edit && usesBnMenu(snapshot, handlers.keymap));
  if (list.id === 'listitems' && handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario') {
    const view = {};
    nearbyViews.set(listModal, view);
    const { onCommand, onBack, onEditSubmit } = handlers;
    const active = () => nearbyViews.get(listModal) === view && canMutate &&
      !snapshot.question && snapshot.status?.slots?.selected == null;
    handlers = {
      ...handlers,
      onCommand: pick => {
        if (!active() || list.edit || snapshot.editing) return false;
        if (['T', '<', '>', 'x', 'f', 'a', 'r', '+', '-'].includes(pick.action) &&
            nearbyChoice(list, pick.action) !== pick) return false;
        return onCommand(pick);
      },
      onEditSubmit: (previous, value) => active() && onEditSubmit(previous, value),
      onBack: () => active() && onBack(),
    };
  } else nearbyViews.delete(listModal);

  if (list.id === 'vehicle-inspection' && handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario') {
    if (inspectingVehicle(list) && !snapshot.editing) {
      renderVehiclePlan(listModal, snapshot, canMutate, lang, handlers);
      return;
    }
    // Keep the diagram size while the normal text editor owns the input.
    vehicleViews.set(listModal, { zoom: vehicleViews.get(listModal)?.zoom });
    if (list.edit) {
      const box = el('div', 'examine-dialog vehicle-editor');
      const header = el('div', 'modal-header');
      header.appendChild(el('div', 'modal-title', list.title));
      header.appendChild(cancelBannerButton(lang, canMutate, handlers.onBack));
      box.appendChild(header);
      appendListEditor(box, snapshot, canMutate, lang, handlers, keepValue);
      listModal.appendChild(box);
      return;
    }
  }

  const frame = listFrame(list, snapshot, handlers);
  listModal.dataset.frame = frame;
  if (frame === 'help') {
    renderTopics(listModal, snapshot, canMutate, lang, handlers, keepValue);
    return;
  }
  if (frame === 'zones') {
    renderZones(listModal, snapshot, canMutate, lang, handlers, keepValue);
    return;
  }
  if (frame === 'rules' && list.id === 'auto_notes') {
    renderAutoNotes(listModal, snapshot, canMutate, lang, handlers, keepValue);
    return;
  }
  if (frame === 'rules') {
    renderRules(listModal, snapshot, canMutate, lang, handlers, keepValue);
    return;
  }
  if (frame) {
    renderFrame(listModal, snapshot, canMutate, lang, handlers, keepValue);
    return;
  }

  if (list.id === 'talk' && list.passage && !list.edit && !snapshot.editing &&
      handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario') {
    renderDialogue(listModal, list, canMutate, lang, handlers);
    return;
  }

  if (list.id === 'transfer' && list.transfer) {
    renderTransfer(listModal, snapshot, canMutate, lang, handlers);
    appendListEditor(listModal, snapshot, canMutate, lang, handlers, keepValue);
    listModal.querySelector('.list-row.selected')?.scrollIntoView?.({ block: 'nearest' });
    return;
  }
  if (list.id === 'transfer' && list.passage) {
    const header = el('div', 'modal-header');
    header.appendChild(el('span', 'modal-title', list.title));
    const close = el('button', 'control-btn', tr(lang, 'Esc 뒤로', 'Esc Back'));
    close.type = 'button';
    close.disabled = !canMutate;
    if (canMutate) close.addEventListener('click', handlers.onBack);
    header.appendChild(close);
    listModal.appendChild(header);
    const description = el('div', 'list-detail-pane');
    description.tabIndex = 0;
    for (const paragraph of list.passage.paragraphs) description.appendChild(el('p', 'list-detail', paragraph));
    // The description is one scrolling document, with no item rows to move.
    description.addEventListener('keydown', ev => {
      if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(ev.key)) ev.stopPropagation();
    });
    listModal.appendChild(description);
    if (canMutate && !snapshot.question &&
        (!document.activeElement || document.activeElement === document.body)) description.focus();
    return;
  }

  if (list.id === 'look' && list.rows?.some(row => row.shortcut === 't')) {
    const header = el('div', 'modal-title-wrap');
    for (const key of ['c', 'f', 't']) {
      const row = list.rows.find(entry => entry.shortcut === key);
      if (!row) continue;
      const button = el('button', 'bn-opt-tab' + (row.selected ? ' active' : ''), '[' + key + '] ' + row.cells[0]);
      button.type = 'button';
      button.disabled = row.selected || !canMutate;
      button.setAttribute('aria-pressed', String(Boolean(row.selected)));
      if (!button.disabled) button.addEventListener('click', () => handlers.onCommand(row.command));
      header.appendChild(button);
    }
    header.appendChild(cancelBannerButton(lang, canMutate, handlers.onBack));
    listModal.appendChild(header);
    const active = list.rows.find(row => row.selected) ?? list.rows[0];
    const description = el('div', 'list-scroll-wrap');
    description.appendChild(el('h3', 'modal-title', active.cells.slice(1).join(' · ') || active.cells[0]));
    description.appendChild(el('div', 'list-detail', active.detail));
    listModal.appendChild(description);
    return;
  }

  const speech = list.id === 'chat' && list.edit?.char_limit != null;
  // A field that the examine key opened is BN's `string_input_popup`.
  const asked = list.id === 'work' && Boolean(list.edit?.editor?.endsWith('-looked'));
  const promptRow = (speech || asked) && list.rows?.find(row => row.selected);
  if ((asked || ['examine', 'chat'].includes(list.id)) && handlers.keymap === 'bn' &&
      snapshot.overmap_mini?.kind === 'scenario' &&
      (list.id === 'examine' || asked || speech || !list.edit && list.rows?.length && !list.filter)) {
    const box = el('div', list.npc_confirmation ? 'examine-dialog npc-confirmation' : 'examine-dialog');
    const heading = el('div', 'modal-header');
    heading.appendChild(speech || asked ? el('span', 'modal-title', promptRow?.cells?.[0] ?? list.title)
      : listHeading(list, canMutate, handlers));
    const filter = !list.edit && examineUilist(list) && snapshot.navigation?.find(item => item.key === '/');
    if (filter?.pick) {
      const button = el('button', 'control-btn examine-filter', '/ ' + filter.label);
      button.type = 'button';
      button.disabled = !canMutate;
      if (canMutate) button.addEventListener('click', () => handlers.onCommand(filter.pick));
      heading.appendChild(button);
    }
    heading.appendChild(cancelBannerButton(lang, canMutate, handlers.onBack, list.escape));
    box.appendChild(heading);
    listModal.appendChild(box);
    if (speech && promptRow?.shortcut === 'O') {
      box.appendChild(el('div', 'passage-box', tr(lang,
        '독백은 소리를 내지 않습니다. 문장 앞에 좋음, 나쁨, 혼합, 경고, 정보, 중립 중 하나와 쌍점을 붙이면 말투를 지정합니다.',
        'A monologue makes no sound. To set the tone, start with good, bad, mixed, warning, info or neutral followed by a colon.')));
    }
    const preview = canMutate && list.edit && list.id === 'examine' && list.filter_choices?.length
      ? examineFilterPreview(box, list.filter_choices, lang) : null;
    if (!speech && !asked && !preview) renderExamineChoices(box, list, canMutate && !list.edit, handlers);
    if (list.edit) appendListEditor(box, snapshot, canMutate, lang, handlers, keepValue, preview);
    if (list.npc_confirmation && canMutate) {
      box.appendChild(el('div', 'list-detail', tr(lang,
        '← → 선택 · Enter 확인 · 대문자 Y/N', '← → Select · Enter Confirm · Uppercase Y/N')));
    }
    return;
  }

  // Header (`LINE_OXOX` rule below + right-aligned BN Weight/Volume stats)
  const header = el('div', 'modal-header');
  header.appendChild(listHeading(list, canMutate, handlers));

  const rightHeader = el('div', 'modal-header-right');
  const showCarry = ['carried', 'inventory', 'nearby', 'items'].includes(snapshot.mode) || /소지품|휴대|주변|Inventory|Carried|Nearby/i.test(list.title ?? '');
  const carryPair = showCarry && !nearby ? formatCarryPair(snapshot.hud?.carry) : null;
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
    for (const para of list.passage.marked ?? list.passage.paragraphs) passage.appendChild(markedText(para || '\u00a0'));
    listModal.appendChild(passage);
  }

  // BN 2-pane split body: left scrollable list + right detail inspector
  const split = el('div', 'list-split-body');
  const rowsWrap = el('div', 'list-scroll-wrap');
  const rows = Array.isArray(list.rows) ? list.rows : [];
  // The text of one thing, a line per row. No row has more to tell.
  if (['look', 'listitems', 'victory'].includes(list.id) && rows.length && rows.every(row => !row.detail && row.cells?.length === 1)) {
    split.className += ' is-text';
  }
  const editor = handlers.keymap === 'bn' && nearbyEditor(snapshot);
  const itemTab = nearby && (!list.tabs || list.tabs.active === 0) && (editor || nearbyChoice(list, 'o'));
  const visibleRows = windowedSlice(rows, selectedIndex, MAX_MODAL_DOM_ROWS);
  if (rows.length === 0) {
    rowsWrap.appendChild(el('div', 'muted list-empty', list.empty ?? tr(lang, '항목이 없습니다.', 'No entries.')));
  } else {
    let category;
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
      const shortcut = (list.id === 'fire' || list.id === 'reload-item') && row.shortcut;
      // The desktop uilist hides the cursor but must show the key.
      btn.appendChild(shortcut ? el('span', 'list-shortcut bn-fg-lgreen', shortcut)
        : el('span', 'list-cursor', row.selected ? '»' : ' '));
      const cells = Array.isArray(row.cells) ? row.cells : [];
      // In V, give the name the wide column. The location stays visible
      // on the right and each sorted category gets a single heading.
      if (nearby?.categories && cells[0] && cells[0] !== category) {
        category = cells[0];
        rowsWrap.appendChild(el('div', 'nearby-category bn-fg-magenta', category));
      }
      const values = nearby && cells.length === 4 ? cells.slice(1) : cells;
      const priority = itemTab && (row.priority === 'high' || row.priority === 'low') && row.priority;
      if (priority) {
        btn.dataset.priority = priority;
        btn.setAttribute('aria-description', priority === 'high'
          ? tr(lang, '높은 우선순위', 'High priority') : tr(lang, '낮은 우선순위', 'Low priority'));
      }
      values.forEach((cellText, idx) => {
        let cls = idx === 0 ? 'list-cell-first' : 'list-cell-rest';
        if (idx === 0 && priority && !row.selected) cls += priority === 'high' ? ' bn-fg-yellow' : ' bn-fg-red';
        btn.appendChild(el('span', cls, cellText));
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
  if (editor && editor !== '/') {
    const hint = editor === 'nearby-high'
      ? tr(lang, '목록 맨 위로 보낼 물품 이름의 일부를 입력하세요.', 'Enter part of an item name to move it to the top.')
      : tr(lang, '목록 맨 아래로 보낼 물품 이름의 일부를 입력하세요.', 'Enter part of an item name to move it to the bottom.');
    detailPane.appendChild(el('div', 'detail-pane-title bn-fg-yellow', hint));
    detailPane.appendChild(el('div', 'list-detail', tr(lang,
      '쉼표로 조건을 구분하고 제외할 조건 앞에는 -를 붙이세요. 예를 들어 “못,긴 끈,-나사”를 입력하세요.',
      'Separate terms with commas. Prefix exclusions with -. Try nail,string,-screw.')));
  } else {
    detailPane.appendChild(el('div', 'detail-pane-title bn-fg-yellow', tr(lang, '상세 정보', 'INFO')));
    if (selectedRow?.cells?.length) {
      detailPane.appendChild(el('div', 'detail-item-name bn-fg-white', selectedRow.cells.join('  ')));
    }
    if (selectedRow?.detail) {
      detailPane.appendChild(el('div', 'list-detail', selectedRow.detail));
    } else if (rows.length > 0) {
      detailPane.className += ' is-empty';
      detailPane.appendChild(el('div', 'muted', tr(lang, '선택 항목의 세부 정보가 없습니다.', 'No additional details.')));
    }
  }
  split.appendChild(detailPane);
  listModal.appendChild(split);

  // The editor and legend reduce the space available for the selected row.
  appendListEditor(listModal, snapshot, canMutate, lang, handlers, keepValue);
  const escape = sleepEscapeLabel(snapshot, lang);
  const legend = escape ? { ...snapshot, list: { ...list, escape } } : snapshot;
  listModal.appendChild(menuLegend(legend, canMutate, lang, handlers));
  const selectedRowEl = rowsWrap.querySelector('.list-row.selected');
  if (selectedRowEl && typeof selectedRowEl.scrollIntoView === 'function') {
    selectedRowEl.scrollIntoView({ block: 'nearest' });
  }
}

// A local redraw can reuse the server snapshot while a submission is in
// flight. A fresh snapshot, including a refusal, opens the editor again.
const submittedEdits = new WeakMap();
const editorSources = new WeakMap();

// A language change can relabel a field. A different stack, side of a
// trade or pickup square can have the same label as the previous field.
function matchingEditor(input, edit) {
  const source = input && editorSources.get(input);
  return source && edit && source.editor === edit.editor && source.previous === (edit.text ?? edit.filter)
    ? input : null;
}

function composingDraft(input, snapshot) {
  return input?.dataset?.composing && input === document.activeElement && !snapshot.question;
}

function bindEditor(input, apply, snapshot, edit, handlers, counter, preview, clear, onWaitState) {
  const construction = edit === snapshot.construction;
  const diary = typeof edit.editor === 'string' && edit.editor.startsWith('diary:');
  const maxBytes = diary ? MAX_DIARY_EDIT_BYTES : MAX_EDIT_BYTES;
  const maxChars = diary ? MAX_DIARY_EDIT_BYTES : MAX_EDIT_CHARS;
  const charLimit = edit.char_limit ?? (construction ? 100 : null);
  const byteLimit = edit.limit ?? (construction ? 400 : 64);
  const byteCap = Math.min(byteLimit, maxBytes);
  const previous = edit.text ?? edit.filter;
  editorSources.set(input, { editor: edit.editor, previous });
  const validate = () => {
    const bytes = utf8ByteLength(input.value);
    const chars = Array.from(input.value).length;
    if (counter) counter.textContent = charLimit == null ? bytes + '/' + byteCap : chars + '/' + charLimit;
    const invalid = bytes > byteCap || UNPRINTABLE.test(input.value) ||
      chars > (charLimit ?? maxChars);
    input.setAttribute('aria-invalid', String(invalid));
    const waitLocked = Boolean(snapshot.list?.id === 'wait' && submittedEdits.get(snapshot) === edit);
    const locked = Boolean(input.disabled || input.dataset?.composing || submittedEdits.get(snapshot) === edit);
    input.readOnly = waitLocked;
    apply.disabled = locked || invalid;
    if (clear) clear.disabled = locked || !input.value;
    if (onWaitState) onWaitState(waitLocked);
    preview?.(input.value);
  };
  const clearDraft = () => {
    if (!clear || clear.disabled) return;
    input.value = '';
    input.focus();
    validate();
  };
  clear?.addEventListener('click', clearDraft);
  const submit = () => {
    validate();
    if (apply.disabled) return;
    const waitEditor = snapshot.list?.id === 'wait';
    submittedEdits.set(snapshot, edit);
    // Disabling a focused button would send the next Enter to the map.
    if (document.activeElement === apply) input.focus();
    if (waitEditor) {
      input.readOnly = true;
      input.closest?.('.edit-form')?.setAttribute('data-waiting', '1');
      if (onWaitState) onWaitState(true);
    }
    apply.disabled = true;
    if (clear) clear.disabled = true;
    if (handlers.onEditSubmit(previous, input.value) === false) {
      submittedEdits.delete(snapshot);
      if (waitEditor) {
        input.readOnly = false;
        input.closest?.('.edit-form')?.removeAttribute('data-waiting');
      }
      validate();
    }
  };
  input.addEventListener('compositionstart', () => {
    input.dataset.composing = '1';
    apply.disabled = true;
    if (clear) clear.disabled = true;
  });
  input.addEventListener('compositionend', () => {
    delete input.dataset.composing;
    validate();
  });
  input.addEventListener('input', validate);
  input.addEventListener('keydown', ev => {
    if (input.disabled || input.dataset?.composing || ev.isComposing || ev.keyCode === 229) return;
    // Once a wait duration is submitted, keep Escape and editor keys scoped
    // here so they cannot queue a map-mode Back that opens the menu (#357).
    if (snapshot.list?.id === 'wait' && submittedEdits.get(snapshot) === edit) {
      if (['Escape', 'Enter'].includes(ev.key) || (!ev.ctrlKey && !ev.metaKey && !ev.altKey)) {
        ev.preventDefault();
        ev.stopPropagation();
      }
      return;
    }
    // Ctrl+U edits only the local line. Esc can still restore the old rule.
    const erase = clear && ev.ctrlKey && !ev.shiftKey && !ev.altKey && !ev.metaKey &&
      /^[uU]$/.test(resolveGameplayKey(ev));
    if (!erase && !['Escape', 'Enter'].includes(ev.key)) return;
    ev.preventDefault();
    ev.stopPropagation();
    if (ev.repeat) return;
    if (erase) clearDraft();
    else if (ev.key === 'Escape') handlers.onBack();
    else submit();
  });
  apply.addEventListener('click', submit);
  validate();
}

function appendListEditor(listModal, snapshot, canMutate, lang, handlers, keepValue, preview) {
  const { list } = snapshot;
  if (list.edit) {
    if (list.id === 'wait' && snapshot.status?.refused) {
      const notice = el('div', 'bn-fg-lred', plainLine(snapshot.screen?.notice).trim() ||
        refusalText(snapshot.status.refused, lang));
      notice.setAttribute('role', 'alert');
      listModal.appendChild(notice);
    }
    const form = el('div', 'edit-form');
    const label = el('label', 'edit-label', list.edit.label);
    let clear;
    if (handlers.keymap === 'bn' && nearbyEditor(snapshot)) {
      const heading = el('div', 'nearby-edit-header');
      heading.appendChild(label);
      clear = el('button', 'legend-btn nearby-clear', tr(lang, '[Ctrl+U] 지우기', '[Ctrl+U] Clear'));
      clear.type = 'button';
      clear.setAttribute('aria-keyshortcuts', 'Control+U');
      heading.appendChild(clear);
      form.appendChild(heading);
    } else form.appendChild(label);
    const input = document.createElement('input');
    input.type = 'text';
    input.className = 'edit-input';
    const diary = typeof list.edit.editor === 'string' && list.edit.editor.startsWith('diary:');
    // HTML counts UTF-16 units. Use the outer bound from planEditSubmission
    // so bindEditor can validate the full draft in Unicode scalars and bytes.
    input.maxLength = diary ? MAX_DIARY_EDIT_BYTES : MAX_EDIT_CHARS * 2;
    input.value = keepValue !== null ? keepValue : list.edit.text;
    input.disabled = !canMutate;
    input.setAttribute('aria-label', list.edit.label);
    const prompt = list.transfer?.prompt;
    if (prompt === 'amount') input.inputMode = 'numeric';
    if (prompt) input.placeholder = { all: 'Y', destination: '5', destination_amount: '2 5', destination_all: 'Y 5' }[prompt] ?? '';
    const counter = el('span', 'edit-count mono');
    const submitBtn = el('button', 'control-btn btn-accent', tr(lang, '확인', 'OK'));
    submitBtn.type = 'button';
    const waitingHint = el('span', 'edit-waiting-hint bn-fg-yellow');
    waitingHint.hidden = true;
    const waitMsg = tr(lang, '대기 중… 응답을 기다립니다', 'Waiting… please wait for response');
    let prevNotice = null;
    const onWaitState = waiting => {
      waitingHint.hidden = !waiting;
      waitingHint.textContent = waiting ? waitMsg : '';
      const notice = typeof document !== 'undefined' ? document.getElementById?.('notice-text') : null;
      if (notice) {
        if (waiting) {
          if (prevNotice === null) prevNotice = notice.textContent;
          notice.textContent = waitMsg;
        } else if (prevNotice !== null) {
          notice.textContent = prevNotice;
          prevNotice = null;
        }
      }
      const root = listModal.closest?.('.viewport-modal') ?? listModal;
      if (root?.querySelectorAll) {
        for (const btn of root.querySelectorAll('button')) {
          if (btn !== submitBtn && /^(\[?Esc\]?|\[?Enter\]?)\s/.test(btn.textContent || '')) {
            btn.disabled = waiting || !canMutate;
          }
        }
      }
    };
    bindEditor(input, submitBtn, snapshot, list.edit, handlers, counter, preview, clear, onWaitState);
    form.appendChild(input);
    form.appendChild(counter);
    form.appendChild(submitBtn);
    form.appendChild(waitingHint);
    listModal.appendChild(form);
    if (canMutate && !snapshot.question) {
      queueMicrotask(() => input.focus());
    }
  }
}

// VEH_INTERACT has a front-up preview with its own scale. Closing the
// panel drops this state without touching the map camera or preferences.
const vehicleViews = new WeakMap();
const VEHICLE_ZOOM = [50, 100, 200, 400];

export function moveVehicleView(modal, action) {
  vehicleViews.get(modal)?.move?.(action);
}

function vehicleCondition(percent) {
  if (percent <= 0) return 'bn-fg-lred broken';
  if (percent < 40) return 'bn-fg-lred';
  return percent < 80 ? 'bn-fg-yellow' : 'bn-fg-lgreen';
}

// Preserve empty squares between mounts. For extreme, sparse coordinates
// keep all occupied lines without ever allocating a coordinate-sized DOM.
function vehicleAxis(mounts, axis) {
  const used = [...new Set(mounts.map(spot => spot[axis]))].sort((a, b) => a - b);
  const span = used.at(-1) - used[0] + 1;
  if (span > 128) return used;
  return Array.from({ length: span }, (_, index) => used[0] + index);
}

function vehicleDiagram(plan, t, button) {
  const grid = el('table', 'vehicle-grid');
  grid.setAttribute('aria-label', t('차량 도면 · 앞쪽이 위', 'Vehicle plan · Front at top'));
  const below = (plan.deck?.outline ?? []).map(([x, y]) => ({ x, y, below: true }));
  const xs = vehicleAxis([...plan.mounts, ...below], 'x');
  const ys = vehicleAxis([...plan.mounts, ...below], 'y');
  const columns = el('colgroup');
  for (const x of xs) columns.appendChild(el('col', x === plan.selected.x ? 'vehicle-guide' : ''));
  grid.appendChild(columns);
  const body = el('tbody');
  const lines = new Map(ys.map(y => [y, []]));
  for (const spot of [...plan.mounts, ...below]) lines.get(spot.y).push(spot);
  let selected;
  for (const [y, spots] of lines) {
    const line = el('tr', y === plan.selected.y ? 'vehicle-guide' : '');
    let index = 0;
    const space = end => {
      if (end <= index) return;
      const gap = el('td', 'vehicle-gap');
      gap.colSpan = end - index;
      line.appendChild(gap);
      index = end;
    };
    for (const spot of spots.sort((a, b) => a.x - b.x)) {
      space(xs.indexOf(spot.x));
      if (spot.below) {
        const mark = el('td', 'vehicle-below', ':');
        mark.setAttribute('aria-hidden', 'true');
        line.appendChild(mark);
        index++;
        continue;
      }
      const active = spot === plan.selected;
      const cls = 'vehicle-mount ' + vehicleCondition(spot.condition) + (active ? ' selected' : '');
      const cell = button(cls, spot.symbol || '·', spot.pick);
      cell.tabIndex = active ? 0 : -1;
      cell.dataset.rowId = String(spot.row);
      cell.setAttribute('aria-pressed', String(active));
      const names = spot.parts.slice(0, 8).map(part => part?.name).filter(Boolean).join(', ');
      labelControl(cell, [names, '(' + spot.x + ', ' + spot.y + ')', spot.condition + '%'].filter(Boolean).join(' · '));
      if (active) selected = cell;
      const td = el('td');
      td.appendChild(cell);
      line.appendChild(td);
      index++;
    }
    space(xs.length);
    body.appendChild(line);
  }
  grid.appendChild(body);
  return { grid, selected };
}

function vehicleParts(spot, t) {
  const pane = el('section', 'vehicle-parts');
  pane.setAttribute('aria-live', 'polite');
  const title = el('div', 'vehicle-section-title');
  title.appendChild(el('span', 'bn-fg-lcyan', t('선택 위치의 부품', 'Parts here') + ' (' + spot.x + ', ' + spot.y + ')'));
  title.appendChild(el('span', vehicleCondition(spot.condition), spot.condition + '%'));
  pane.appendChild(title);
  const parts = spot.parts.slice(0, MAX_MODAL_DOM_ROWS);
  if (!parts.length) pane.appendChild(el('div', 'muted', t('설치된 부품이 없습니다.', 'No parts installed.')));
  for (const part of parts) {
    if (!part || typeof part.name !== 'string') continue;
    const entry = el('div', 'vehicle-part');
    const heading = el('div', 'vehicle-part-name');
    heading.appendChild(el('span', 'bn-fg-white', part.name));
    if (Number.isFinite(part.hp) && Number.isFinite(part.max) && part.max > 0) {
      const pct = Math.max(0, Math.min(100, part.hp / part.max * 100));
      const hp = el('span', 'vehicle-hp ' + vehicleCondition(pct), part.hp + '/' + part.max);
      hp.setAttribute('aria-label', t('내구도 ', 'Durability ') + hp.textContent);
      heading.appendChild(hp);
    }
    entry.appendChild(heading);
    if (typeof part.detail === 'string' && part.detail) entry.appendChild(el('div', 'list-detail', part.detail));
    pane.appendChild(entry);
  }
  return pane;
}

// Long equipment lists on buses and ships share the same DOM budget as
// other modal rows. Display names and descriptions always remain plain text.
function vehicleOverview(groups, t) {
  if (!Array.isArray(groups) || !groups.length) return null;
  const pane = el('section', 'vehicle-overview');
  pane.tabIndex = 0;
  pane.setAttribute('aria-label', t('차량 개요', 'Vehicle overview'));
  let budget = MAX_MODAL_DOM_ROWS;
  for (const section of groups.slice(0, MAX_MODAL_DOM_ROWS)) {
    if (!budget) break;
    if (typeof section?.heading !== 'string' || !Array.isArray(section.lines)) continue;
    const group = el('div', 'vehicle-group');
    group.appendChild(el('div', 'vehicle-section-title bn-fg-lcyan', section.heading));
    for (const text of section.lines.slice(0, budget)) {
      if (typeof text === 'string') group.appendChild(el('div', 'list-detail', text));
      budget--;
    }
    if (group.children.length > 1) pane.appendChild(group);
  }
  return pane.children.length ? pane : null;
}

function renderVehiclePlan(modal, snapshot, canMutate, lang, handlers) {
  const t = (ko, en) => tr(lang, ko, en);
  const plan = vehiclePlan(snapshot.list);
  const previous = vehicleViews.get(modal);
  const view = { zoom: previous?.zoom ?? 1 };
  vehicleViews.set(modal, view);
  const enabled = canMutate && !snapshot.question && snapshot.status?.slots?.selected == null;
  const active = () => enabled && vehicleViews.get(modal) === view;
  const button = (cls, label, command) => {
    const control = el('button', cls, label);
    control.type = 'button';
    control.disabled = !enabled || !command;
    if (!control.disabled) control.addEventListener('click', () => {
      if (!active() || control.disabled) return;
      if (typeof command === 'function') command();
      else if (handlers.onCommand(command) !== false && command.action !== ' ') control.disabled = true;
    });
    return control;
  };

  const header = el('div', 'modal-header vehicle-header');
  const name = el('div', 'modal-title', plan?.name || snapshot.list.title || t('차량 정비', 'Vehicle inspection'));
  name.title = name.textContent;
  header.appendChild(name);
  header.appendChild(button('control-btn', t('Esc 닫기', 'Esc Close'), handlers.onBack));
  modal.appendChild(header);
  if (!plan) {
    modal.appendChild(el('div', 'list-empty muted', t('차량 도면을 표시할 수 없습니다.', 'Vehicle plan unavailable.')));
    return;
  }

  const actions = el('div', 'vehicle-actions');
  actions.setAttribute('role', 'group');
  actions.setAttribute('aria-label', t('차량 정비', 'Vehicle work'));
  const decks = { '<': null, '>': null };
  for (const item of plan.actions) {
    const control = button('control-btn vehicle-action', '', item.pick);
    if (plan.deck && Object.hasOwn(decks, item.key)) decks[item.key] = control;
    control.dataset.action = item.key;
    control.setAttribute('aria-keyshortcuts', item.key);
    control.appendChild(el('span', 'bn-fg-yellow', '[' + item.key + ']'));
    control.appendChild(el('span', '', ' ' + item.label));
    if (!Object.values(decks).includes(control)) actions.appendChild(control);
  }
  if (actions.children.length) modal.appendChild(actions);

  const body = el('div', 'vehicle-workspace');
  const drawing = el('section', 'vehicle-drawing');
  if (plan.deck) {
    const row = el('div', 'vehicle-tools vehicle-decks');
    row.setAttribute('role', 'group');
    row.setAttribute('aria-label', t('차량의 층', 'Vehicle decks'));
    const text = el('span', '');
    text.appendChild(el('span', 'bn-fg-white', plan.deck.name));
    text.appendChild(el('span', 'muted', ' ' + plan.deck.below));
    row.appendChild(text);
    for (const [key, label] of [['<', t('위층', 'Up')], ['>', t('아래층', 'Down')]]) {
      let control = decks[key];
      if (!control) {
        control = button('control-btn vehicle-action', '', null);
        control.appendChild(el('span', 'bn-fg-yellow', '[' + key + ']'));
        control.appendChild(el('span', '', ' ' + label));
      }
      row.appendChild(control);
    }
    drawing.appendChild(row);
  }
  const tools = el('div', 'vehicle-tools');
  tools.appendChild(el('span', 'bn-fg-lcyan', t('▲ 차량 앞쪽', '▲ Front')));
  const zoomOut = button('control-btn', 'Z −', () => view.move('vehicle_zoom_out'));
  const zoomIn = button('control-btn', 'z +', () => view.move('vehicle_zoom_in'));
  labelControl(zoomOut, t('도면 축소 (Z)', 'Zoom out of plan (Z)'));
  labelControl(zoomIn, t('도면 확대 (z)', 'Zoom in on plan (z)'));
  zoomOut.setAttribute('aria-keyshortcuts', 'Shift+Z');
  zoomIn.setAttribute('aria-keyshortcuts', 'z');
  const size = el('span', 'vehicle-scale');
  size.setAttribute('role', 'status');
  tools.appendChild(zoomOut);
  tools.appendChild(size);
  tools.appendChild(zoomIn);
  drawing.appendChild(tools);
  const viewport = el('div', 'vehicle-viewport');
  const { grid, selected } = vehicleDiagram(plan, t, button);
  viewport.appendChild(grid);
  drawing.appendChild(viewport);
  drawing.appendChild(el('div', 'vehicle-hint muted',
    t('방향키 · 숫자패드 · 칸을 눌러 선택', 'Select with arrows, keypad or touch')));
  body.appendChild(drawing);

  const info = el('div', 'vehicle-info');
  const parts = vehicleParts(plan.selected, t);
  info.appendChild(parts);
  const summary = el('section', 'vehicle-summary');
  summary.appendChild(el('div', 'vehicle-section-title bn-fg-lcyan', t('차량 상태', 'Vehicle status')));
  if (Array.isArray(plan.summary)) {
    for (const line of plan.summary.slice(0, MAX_MODAL_DOM_ROWS)) {
      if (typeof line === 'string') summary.appendChild(el('div', 'list-detail', line));
    }
  }
  const overview = vehicleOverview(plan.overview, t);
  const data = overview ? el('div', 'vehicle-data') : info;
  data.appendChild(summary);
  if (overview) {
    data.appendChild(overview);
    info.appendChild(data);
  }
  body.appendChild(info);
  modal.appendChild(body);

  const zoom = delta => {
    view.zoom = Math.max(0, Math.min(VEHICLE_ZOOM.length - 1, view.zoom + delta));
    grid.dataset.zoom = String(VEHICLE_ZOOM[view.zoom]);
    size.textContent = grid.dataset.zoom + '%';
    zoomOut.disabled = !enabled || view.zoom === 0;
    zoomIn.disabled = !enabled || view.zoom === VEHICLE_ZOOM.length - 1;
    selected.scrollIntoView?.({ block: 'center', inline: 'center' });
  };
  view.move = action => {
    if (!active()) return;
    if (action === 'vehicle_zoom_out' || action === 'vehicle_zoom_in') zoom(action === 'vehicle_zoom_in' ? 1 : -1);
    else {
      // On a phone the two reports share one scroll area below the parts.
      const stats = overview && data.clientHeight ? data : summary;
      const pane = action.startsWith('vehicle_parts_') ? parts : stats;
      pane.scrollTop += action.endsWith('_up') ? -32 : 32;
    }
  };
  zoom(0);
}

// BN uses the two panes as source and destination. Only a move button can
// transfer anything. Choosing a location or an item never doubles as Enter.
const TRANSFER_KEYS = { '.': 'Enter', g: 'M', z: ',', o: 's', u: '*', n: 'p', x: 'r', '/': 'f' };

function transferChoices(list) {
  const choices = new Map();
  for (const item of list.actions ?? []) {
    if (transferChoice(list, item.key) === item.pick && item.pick) choices.set(item.key, item);
  }
  return choices;
}

/** The weight and the volume of a pane. BN colours those of the survivor. */
function transferLoad(load) {
  const line = el('div', 'transfer-load');
  // BN rounds a volume up, but not a weight.
  const part = (now, most, unit, text) => {
    const cls = load.capacity_mg == null ? '' : now > most ? 'bn-fg-red' : 'bn-fg-lgreen';
    const span = el('span', '');
    span.appendChild(el('span', cls, text(now)));
    span.appendChild(el('span', '', (most == null ? '' : '/' + text(most)) + ' ' + unit));
    line.appendChild(span);
  };
  part(load.weight_mg, load.capacity_mg, 'kg', mg => (mg / 1e6).toFixed(1));
  part(load.volume_ml, load.capacity_ml, 'L', ml => roundUp(ml / 1000, 2));
  return line;
}

function renderTransfer(modal, snapshot, canMutate, lang, handlers) {
  const { list } = snapshot;
  const { active, labels, locations, other = [], other_filter: otherFilter, sorts = [], loads = [] } = list.transfer;
  const t = (ko, en) => tr(lang, ko, en);
  const bn = handlers.keymap === 'bn';
  const choices = transferChoices(list);
  const button = (cls, key, text, pick) => {
    const btn = el('button', cls);
    btn.type = 'button';
    btn.disabled = !canMutate || Boolean(list.edit) || !pick;
    if (key) {
      const shortcut = bn ? TRANSFER_KEYS[key] ?? key : key;
      btn.appendChild(el('span', 'bn-fg-yellow', '[' + shortcut + ']'));
      btn.dataset.action = key;
    }
    if (text) btn.appendChild(el('span', '', text));
    if (!btn.disabled) {
      btn.addEventListener('keydown', ev => {
        if (ev.repeat && ['Enter', ' '].includes(ev.key)) ev.preventDefault();
      });
      btn.addEventListener('click', () => {
        if (btn.disabled) return;
        btn.blur?.();
        if (key && '.mgz'.includes(key)) btn.disabled = true;
        handlers.onCommand(pick);
      });
    }
    return btn;
  };
  const header = el('div', 'modal-header transfer-header');
  header.appendChild(el('span', 'modal-title', list.title));
  const carry = formatCarryPair(snapshot.hud?.carry);
  if (carry) {
    const load = el('span', 'modal-carry-stats');
    load.appendChild(el('span', carry.wCls, carry.wText + ' kg'));
    load.appendChild(el('span', carry.vCls, ' · ' + carry.vText + ' L'));
    header.appendChild(load);
  }
  const close = el('button', 'control-btn', list.edit ? t('Esc 취소', 'Esc Cancel') : t('Esc 닫기', 'Esc Close'));
  close.type = 'button';
  close.disabled = !canMutate;
  if (canMutate) close.addEventListener('click', handlers.onBack);
  header.appendChild(close);
  modal.appendChild(header);

  const body = el('div', 'transfer-panes' + (active === 1 ? ' is-right' : ''));
  const index = list.rows.findIndex(row => row.selected);
  const preview = other.slice(0, MAX_MODAL_DOM_ROWS / 2);
  const rows = windowedSlice(list.rows, index, MAX_MODAL_DOM_ROWS - preview.length);
  for (const side of [0, 1]) {
    const current = side === active;
    const key = side === 0 ? 'h' : 'l';
    const pane = el('div', 'transfer-pane' + (current ? ' active' : ''));
    const heading = button('transfer-heading', key, labels[side], !current && choices.get(key)?.pick);
    heading.setAttribute('aria-pressed', String(current));
    const role = current ? t('출발', 'From') : t('도착', 'To');
    heading.appendChild(el('span', 'transfer-role', role));
    const count = current ? (index + 1) + '/' + list.rows.length : other.length;
    heading.appendChild(el('span', 'modal-meta', String(count)));
    pane.appendChild(heading);
    if (loads[side]) pane.appendChild(transferLoad(loads[side]));
    const around = locations[side] === 'a';
    const titles = el('div', 'transfer-columns' + (around ? ' has-origin' : ''));
    titles.setAttribute('aria-hidden', 'true');
    for (const name of [t('물품 이름 (충전량)', 'Name (charges)'), ...(around ? [t('칸', 'src')] : []),
      t('양', 'amt'), t('무게', 'weight'), t('부피', 'vol')]) titles.appendChild(el('span', '', name));
    pane.appendChild(titles);
    if (sorts[side]) pane.appendChild(el('span', 'transfer-legend', '< [s] ' + t('정렬', 'Sort') + ': ' + sorts[side] + ' >'));
    const filter = current ? list.filter : otherFilter;
    if (filter) pane.appendChild(el('div', 'transfer-filter bn-fg-yellow', '/ ' + filter));
    const items = el('div', 'list-scroll-wrap');
    const entries = current ? rows : preview;
    if (!entries.length) {
      const empty = current ? list.empty : null;
      items.appendChild(el('div', 'muted list-empty', empty ??
        (filter ? t('검색 결과 없음', 'No matches') : t('비어 있음', 'Empty'))));
    }
    for (const row of entries) {
      const cells = current ? row.cells : row;
      const pick = row.command;
      const select = pick?.cmd === 'choose' && pick.panel === list.id && pick.row === row.id && pick.action === ' ';
      const kind = around ? ' has-origin' : '';
      const item = current ? button('list-row' + (row.selected ? ' selected' : '') + kind, '', '', select && pick)
        : el('div', 'transfer-preview' + kind);
      if (current) {
        item.dataset.rowId = String(row.id);
        item.setAttribute('aria-pressed', String(row.selected));
        item.appendChild(el('span', 'list-cursor', row.selected ? '»' : ' '));
      }
      item.appendChild(el('span', 'list-cell-first', cells[0]));
      if (around) item.appendChild(el('span', 'transfer-origin', cells[2]));
      item.appendChild(el('span', 'list-cell-rest' + (cells[1] === '×1' ? ' is-single' : ''), cells[1]));
      for (const figure of cells.slice(3, 5)) item.appendChild(el('span', 'transfer-figure', figure));
      items.appendChild(item);
    }
    pane.appendChild(items);
    body.appendChild(pane);
  }
  modal.appendChild(body);

  const refused = snapshot.status?.refused;
  const rawNotice = plainLine(prepareScreenModal(snapshot, lang).noticeSpans).trim();
  const notice = isTerminalLegend(rawNotice) ? ''
    : redactApproxClockText(rawNotice, snapshot.hud?.approx_clock && !snapshot.hud?.clock);
  if (refused || notice) {
    const message = el('div', 'transfer-notice ' + (refused ? 'bn-fg-lred' : 'bn-fg-gray'),
      notice || refusalText(refused, lang));
    message.setAttribute('role', refused ? 'alert' : 'status');
    modal.appendChild(message);
  }
  if (!list.edit && canMutate) {
    const tools = el('div', 'transfer-tools');
    const group = (label, cls) => {
      const section = el('div', cls);
      section.setAttribute('role', 'group');
      section.setAttribute('aria-label', label);
      tools.appendChild(section);
      return section;
    };
    const action = (key, cls = 'transfer-action') => {
      const entry = choices.get(key);
      return button(cls, key, entry?.label, entry?.pick);
    };
    const where = group(t('위치 선택', 'Choose location'), 'transfer-locations');
    where.appendChild(el('div', 'bn-fg-lcyan', t('장소', 'Location')));
    const location = locations[active];
    for (const key of 'iav') {
      if (!choices.has(key)) continue;
      const btn = action(key);
      btn.setAttribute('aria-pressed', String(location.startsWith(key)));
      where.appendChild(btn);
    }
    const keypad = group(t('주변 칸 선택', 'Choose a nearby square'), 'transfer-keypad');
    for (const digit of '789456123') {
      const entry = choices.get(digit);
      const btn = button('transfer-action', digit, '', entry?.pick);
      if (entry) labelControl(btn, digit + ' ' + entry.label);
      btn.setAttribute('aria-pressed', String(location.endsWith(digit)));
      keypad.appendChild(btn);
    }
    const view = group(t('목록 조작', 'List controls'), 'transfer-options');
    view.appendChild(button('transfer-action', '/', t('필터', 'Filter'), { cmd: 'press', key: { char: '/' } }));
    for (const key of 'xoeun') if (choices.has(key)) view.appendChild(action(key));
    modal.appendChild(tools);

    const moves = el('div', 'transfer-moves');
    moves.appendChild(el('span', 'transfer-path bn-fg-lcyan', labels[active] + ' → ' + labels[1 - active]));
    for (const key of '.mgz') if (choices.has(key)) moves.appendChild(action(key, 'transfer-action control-btn'));
    if (bn) moves.appendChild(el('span', 'transfer-tip muted', t('Tab 창 전환', 'Tab switch panes')));
    modal.appendChild(moves);
  }
}

// Reply letters can have gaps after filtering. A pointer targets the row's
// stable id, never its position or the action bound to its letter.
function dialogueChoices(list) {
  const valid = (pick, id, action) => pick?.cmd === 'choose' && pick.panel === 'talk' &&
    pick.row === id && pick.action === action;
  const control = (key, id) => list.actions?.find(item => item.key === key && valid(item.pick, id, key));
  const rows = list.rows ?? [];
  const replies = windowedSlice(rows, rows.findIndex(row => row.selected)).map(row => {
    // Beyond a–z the first tap moves the cursor, as in the server's list.
    const key = /^[a-z]$/.test(row.shortcut) ? row.shortcut : '';
    const action = row.enabled && !row.danger && (key || row.selected) ? '.' : ' ';
    const pick = Number.isSafeInteger(row.id) && row.id > 0 && valid(row.command, row.id, action)
      ? row.command : null;
    return { row, pick, key };
  });
  const current = replies.find(entry => entry.row.selected);
  const confirm = current?.pick && current.row.enabled && current.row.danger && control('y', current.row.id);
  return { replies, current, confirm, leave: control('x', 0), quick: dialogueQuickActions(list) };
}

// BN keeps the conversation and the possible replies in separate panes.
// Scrolling the dialogue must never displace the selected response.
function renderDialogue(modal, list, canMutate, lang, handlers) {
  const t = (ko, en) => tr(lang, ko, en);
  const { replies, current, confirm, leave, quick } = dialogueChoices(list);
  const button = (cls, pick) => {
    const btn = el('button', cls);
    btn.type = 'button';
    btn.disabled = !canMutate || !pick;
    if (!btn.disabled) {
      btn.addEventListener('keydown', ev => {
        // A focused confirmation button must not turn Enter into a physical Y.
        if ((ev.repeat || pick.action === 'y') && ['Enter', ' '].includes(ev.key)) ev.preventDefault();
      });
      btn.addEventListener('click', () => {
        if (btn.disabled) return;
        btn.disabled = true;
        handlers.onCommand(pick);
      });
    }
    return btn;
  };
  const dialogue = el('div', 'dialogue');
  const header = el('div', 'modal-header');
  const title = el('h2', 'dialogue-title', t('대화: ', 'Dialogue: '));
  title.appendChild(el('span', 'bn-fg-lgreen', list.title));
  header.appendChild(title);
  if (leave && canMutate) {
    const exit = button('control-btn dialogue-exit', leave.pick);
    exit.textContent = '[Esc] ' + leave.label;
    header.appendChild(exit);
  }
  if (quick.length) {
    const shortcuts = el('div', 'dialogue-shortcuts');
    for (const { key, label, pick } of quick) {
      const shortcut = button('control-btn dialogue-quick', pick);
      shortcut.textContent = '[' + key + '] ' + label;
      shortcuts.appendChild(shortcut);
    }
    header.appendChild(shortcuts);
  }
  dialogue.appendChild(header);

  const body = el('div', 'dialogue-body');
  const history = el('section', 'dialogue-history');
  history.setAttribute('aria-label', t('대화 내역', 'Dialogue history'));
  history.tabIndex = 0;
  const previous = list.passage.history ?? [];
  if (previous.length) {
    const you = t('당신', 'You');
    history.appendChild(el('div', 'dialogue-past', previous.map(turn =>
      turn.speech + '\n' + you + ': ' + turn.reply).join('\n\n')));
  }
  // The same formatted line as the text client, including unquoted actions.
  const speech = el('div', 'dialogue-speech', list.passage.paragraphs.join('\n\n'));
  history.appendChild(speech);
  body.appendChild(history);

  const answers = el('section', 'dialogue-answers');
  const heading = el('h3', 'dialogue-title', t('대답:', 'Your response:'));
  if (list.filter) heading.appendChild(el('span', 'bn-fg-yellow', ' / ' + list.filter));
  const pages = list.passage.pages ?? [];
  const index = list.rows.findIndex(row => row.selected);
  const page = pages.findIndex(range => range.start <= index && index < range.end);
  if (page >= 0) {
    const word = list.passage.words?.[1] ?? t('쪽', 'Page');
    heading.appendChild(el('span', 'dialogue-page', `< ${word} ${page + 1}/${pages.length} >`));
  }
  answers.appendChild(heading);
  const options = el('div', 'dialogue-options');
  let selected;
  for (const { row, key, pick } of replies) {
    const btn = button('list-row' + (row.selected ? ' selected' : '') +
      (!row.enabled ? ' locked' : row.danger ? ' danger' : ''), pick);
    btn.dataset.rowId = String(row.id);
    if (row.selected) {
      btn.setAttribute('aria-current', 'true');
      selected = btn;
    }
    btn.appendChild(el('span', 'dialogue-key', key || (row.selected ? '»' : '')));
    const text = el('span', 'dialogue-reply', row.cells.join('  '));
    if (row.detail) text.appendChild(el('span', 'dialogue-detail', row.detail));
    btn.appendChild(text);
    options.appendChild(btn);
  }
  if (!replies.length) options.appendChild(el('div', 'muted list-empty', list.empty ?? t('답변 없음', 'No responses')));
  answers.appendChild(options);
  body.appendChild(answers);
  dialogue.appendChild(body);

  if (canMutate) {
    const footer = el('div', 'dialogue-controls');
    footer.appendChild(el('span', '', t('↑ ↓ 선택 · PgUp/PgDn 쪽 이동 · / 검색', '↑ ↓ Select · PgUp/PgDn Page · / Filter')));
    if (confirm) {
      const warning = button('control-btn btn-danger dialogue-confirm', confirm.pick);
      warning.textContent = '[Y] ' + confirm.label;
      footer.appendChild(warning);
    } else if (current?.pick?.action === '.') {
      footer.appendChild(el('span', 'bn-fg-white', t('Enter 답변', 'Enter Reply')));
    }
    dialogue.appendChild(footer);
  }
  modal.appendChild(dialogue);
  // Start at the first line of a long current speech or a multi-line reply.
  if (previous.length) history.scrollTop = speech.offsetTop;
  selected?.scrollIntoView?.({ block: selected.offsetHeight > options.clientHeight ? 'start' : 'nearest' });
}

// Match the same translated action labels and starting row as the server.
// Never use these temporary rows to send a command. The first Enter applies
// the filter and only a subsequent choice can execute a confirmed row.
function examineFilterPreview(box, choices, lang) {
  const results = el('div', 'examine-results');
  results.setAttribute('aria-live', 'polite');
  box.appendChild(results);
  const start = Math.max(0, choices.findIndex(row => row.selected));
  let last;
  return draft => {
    const query = draft.trim();
    if (query === last) return;
    last = query;
    const exact = query.startsWith('"') && query.endsWith('"');
    const text = exact ? query.replaceAll('"', '') : query.toLowerCase();
    const matches = label => exact ? label === text : label.toLowerCase().includes(text);
    let selected;
    const shown = choices.filter((row, index) => {
      if (query && !row.labels.some(matches)) return false;
      if (!selected && index >= start && row.enabled) selected = row;
      return true;
    });
    selected ??= shown[0];
    results.textContent = '';
    renderExamineChoices(results, {
      rows: shown.map(row => ({ ...row, selected: row === selected })),
      empty: tr(lang, '아무것도 찾지 못했습니다.', 'Nothing found.'),
    }, false);
  };
}

// The direction and the selected object are distinct prompts. Keep the map
// visible behind BN's short object menu and use the server's exact choices.
function renderExamineChoices(box, list, canMutate, handlers) {
  // `uilist::text` is one block, whatever the number of its lines.
  if (list.passage?.paragraphs.length) {
    const passage = el('div', 'passage-box');
    for (const text of list.passage.marked ?? list.passage.paragraphs) passage.appendChild(markedText(text || '\u00a0'));
    box.appendChild(passage);
  }
  const rows = el('div', 'list-scroll-wrap');
  if (!list.rows.length && list.empty) rows.appendChild(el('div', 'muted list-empty', list.empty));
  for (const row of windowedSlice(list.rows, list.rows.findIndex(r => r.selected), MAX_MODAL_DOM_ROWS)) {
    const btn = el('button', 'list-row' + (row.selected ? ' selected' : '') + (row.enabled ? '' : ' disabled-row'));
    btn.type = 'button';
    btn.dataset.rowId = String(row.id);
    if (list.npc_confirmation) btn.setAttribute('aria-current', String(row.selected));
    const pick = row.enabled && row.shortcut && !row.danger &&
      list.actions?.find(item => item.key === row.shortcut)?.pick;
    const command = pick || row.command;
    // A disabled choice can explain why it is unavailable. Allow a touch
    // to select that row, never to attempt the action or another row.
    const explain = row.detail && command?.cmd === 'choose' && command.panel === list.id &&
      command.row === row.id && command.action === ' ';
    btn.disabled = !canMutate || !command || (!row.enabled && !explain);
    if (!row.enabled && row.detail) btn.title = row.detail;
    btn.appendChild(el('span', 'list-cursor', row.shortcut || (row.selected ? '»' : ' ')));
    btn.appendChild(el('span', 'list-cell-first', row.cells[0]));
    if (row.cells.length > 1) btn.appendChild(el('span', 'list-cell-rest', row.cells.slice(1).join('  ')));
    if (!btn.disabled) btn.addEventListener('click', () => handlers.onCommand(command));
    rows.appendChild(btn);
  }
  box.appendChild(rows);
  // BN's row has only the name. A wide window says the rest under the rows.
  const active = list.rows.find(row => row.selected);
  const rest = list.npc_confirmation ? '' : active?.cells.slice(1).filter(cell => cell && !active.detail?.includes(cell)).join('  ');
  if (active?.detail || rest) {
    const detail = el('div', 'list-detail' + (active.detail ? '' : ' rest-only'));
    if (rest) detail.appendChild(el('div', 'examine-rest', rest));
    if (active.detail) detail.appendChild(el('div', '', active.detail));
    box.appendChild(detail);
  }
  rows.querySelector('.selected')?.scrollIntoView?.({ block: 'nearest' });
}

// Screen snapshots may also carry the main menu's open/panel/restart
// commands. Only the current submenu's choices belong in its key legend.
function isContextAction(item) {
  return item.pick?.cmd === 'key' || item.pick?.cmd === 'choose' ||
    (item.pick?.cmd === 'press' && item.pick.key?.char === item.key);
}

// Escape answers the sleep question, except while the filter owns the key.
function sleepEscapeLabel(snapshot, lang) {
  if (snapshot.list?.id === 'sleep-question' && !snapshot.list.edit && !snapshot.editing) {
    return tr(lang, '일어나기', 'Get up');
  }
}

function menuLegend(snapshot, canMutate, lang, handlers, overmap) {
  const bn = canMutate && usesBnMenu(snapshot, handlers.keymap);
  const footer = el('div', 'modal-footer bn-legend-bar' + (bn ? ' scenario-legend' : ''));
  const controls = bn ? el('div', 'scenario-controls') : footer;
  const nearby = handlers.keymap === 'bn' && snapshot.overmap_mini?.kind === 'scenario' &&
    snapshot.list?.id === 'listitems';
  const entries = nearby ? nearbyEntries(snapshot)
    : [...(snapshot.list?.actions ?? []), ...(snapshot.navigation ?? [])];
  if (bn && !snapshot.list && snapshot.mode !== 'overmap' && !snapshot.editing) {
    // The wait dialog already presents the times as clickable rows.
    const choices = new Set(snapshot.screen?.body?.filter(row => row?.pick?.cmd === 'key').map(row => row.pick.key));
    for (const item of snapshot.actions ?? []) {
      if (!isContextAction(item) || choices.has(item.key)) continue;
      const index = entries.findIndex(entry => entry.key === item.key);
      // Prefer the concrete command label (e.g. "Start talking") to "Confirm".
      if (index < 0) entries.push(item);
      else if (item.key === '.') entries[index] = item;
    }
  }
  const shown = new Set();
  // Keep the route shortcut next to Back so it stays reachable while
  // scrolling the phone legend without displacing any of the mark buttons.
  const travel = bn && overmapTravelCommand(overmap);
  if (travel) {
    const repeat = atTravelDestination(overmap);
    const label = repeat ? tr(lang, '이동 확인', 'Confirm travel') : tr(lang, '경로 미리보기', 'Preview route');
    const short = repeat ? tr(lang, '이동 확인', 'Travel') : tr(lang, '경로 보기', 'Route');
    const button = el('button', 'legend-btn om-travel', '[W] ' + short);
    button.type = 'button';
    button.disabled = Boolean(handlers.travelPending?.());
    labelControl(button, '[W] ' + label);
    button.setAttribute('aria-keyshortcuts', 'Shift+W');
    button.addEventListener('click', () => {
      if (!button.disabled && handlers.onCommand(travel) !== false) button.disabled = true;
    });
    controls.appendChild(button);
  }
  for (const item of entries.slice(0, MAX_MODAL_DOM_ROWS)) {
    if (snapshot.mode === 'overmap' && item.key === 'W') continue;
    if (bn && snapshot.list?.id === 'armor-layers' && item.pick?.cmd === 'key' &&
        (shown.has('n') || shown.has('i') && (item.key === 'k' || item.key === 'j'))) continue;
    if (bn && item.key && shown.has(item.key)) continue;
    shown.add(item.key);
    const btn = el('button', 'legend-btn');
    btn.type = 'button';
    btn.disabled = !canMutate;
    btn.setAttribute('data-key', item.key ?? '');
    appendLegendKey(btn, item, snapshot, handlers);
    btn.appendChild(el('span', '', ` ${item.label}`));
    if (nearby && ((item.key === '+' && snapshot.list.nearby?.high_priority) ||
        (item.key === '-' && snapshot.list.nearby?.low_priority))) {
      btn.appendChild(el('span', 'bn-fg-lgreen', ' ✓'));
      labelControl(btn, item.label + tr(lang, ' (적용됨)', ' (active)'));
    }
    btn.addEventListener('click', () => {
      if (btn.disabled || !item.pick) return;
      if (handlers.onCommand(item.pick) !== false && nearby &&
          ['T', 'x', 'f', 'a', 'r', '+', '-'].includes(item.key)) btn.disabled = true;
    });
    controls.appendChild(btn);
  }
  if (bn) footer.appendChild(controls);
  const backBtn = el('button', 'legend-btn');
  backBtn.type = 'button';
  backBtn.disabled = !canMutate;
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${snapshot.list?.escape ?? tr(lang, '뒤로', 'Back')}`));
  backBtn.addEventListener('click', handlers.onBack);
  footer.appendChild(backBtn);
  return footer;
}

function appendLegendKey(button, item, snapshot, { keymap, projection }) {
  if (!item.key) return;
  const k = usesBnMenu(snapshot, keymap)
    ? contextKey(item.key, snapshot, projection) : formatShortcut(item.key, snapshot.list?.actions);
  if (!k) return;
  if (keymap === 'bn' && snapshot.list?.id === 'listitems') {
    const shortcut = { T: 'Shift+T', '<': 'ArrowLeft H 4', '>': 'ArrowRight L 6',
      x: 'X', f: 'F', a: 'A', r: item.pick?.row === 0 ? 'R Shift+R' : 'R', '+': 'Plus', '-': '-' }[item.key];
    if (shortcut) button.setAttribute('aria-keyshortcuts', shortcut);
  }
  const badge = k === '[' || k === ']' ? `'${k}'` : `[${k}]`;
  button.appendChild(el('span', 'bn-fg-yellow', badge));
}

// The BN display has six focusable sections. Skills and traits use the
// session's cursor, so a purchase always refers to the row the server drew.
const sheetNav = new WeakMap();
const sheetPages = [0, 0, 1, 2, 0, 0];

export function moveCharacterFocus(modal, action) {
  sheetNav.get(modal)?.move(action);
}

function attachCharacterFocus(modal, boxes, snapshot, lang, handlers, foot, strip) {
  const cs = snapshot.character_sheet;
  const previous = sheetNav.get(modal);
  const page = cs.page ?? 0;
  const sameFrame = previous?.snapshot === snapshot;
  const tab = sameFrame || sheetPages[previous?.tab] === page ? previous.tab : sheetPages.indexOf(page);
  const state = {
    tab: Math.max(0, tab),
    row: page ? (cs.offset ?? 0) : previous?.tab === tab ? previous.row : 0,
    snapshot,
    pending: sameFrame && previous.pending,
    requestedRow: sameFrame ? previous.requestedRow : null,
    move,
  };
  sheetNav.set(modal, state);
  // Wait for the authoritative cursor before accepting a training command.
  // Local repaints (language, resizing, sound) must not clear the guard.
  const send = command => {
    if (state.pending || sheetNav.get(modal) !== state) return;
    state.pending = handlers.onCommand(command) !== false;
  };
  const rowsOf = section => Array.from(boxes[section].body.children)
    .filter(row => !/\b(cs-group|cs-power)\b/.test(row.className));
  const mark = () => {
    for (const [i, section] of boxes.entries()) {
      const focus = i === state.tab;
      section.box.className = 'cs-box' + (focus ? ' cs-focused' : '');
      section.title.setAttribute('aria-pressed', String(focus));
      rowsOf(i).forEach((row, index) => {
        const selected = focus && index === state.row;
        row.setAttribute('aria-current', String(selected));
        if (selected) row.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
      });
    }
    if (statBtn) statBtn.hidden = !(state.tab === 0 && state.row < 4);
    paintSheetNote(strip, boxes[state.tab].notes[state.row]);
  };
  const select = (i, index = 0) => {
    if (state.pending || i === state.tab) return;
    state.tab = i;
    state.row = 0;
    const nextPage = sheetPages[i];
    if (nextPage !== page) {
      state.requestedRow = index;
      send({ cmd: 'key', key: (nextPage - page + 3) % 3 === 1 ? ']' : '[' });
    } else mark();
  };
  const setRow = i => {
    if (state.pending || sheetPages[state.tab] !== page) return;
    const length = rowsOf(state.tab).length;
    if (!length) return;
    i = (i + length) % length;
    if (page && i !== state.row) {
      send({ cmd: 'scroll', rows: i - state.row });
    } else {
      state.row = i;
      mark();
    }
  };
  for (const [i, section] of boxes.entries()) {
    section.title.addEventListener('click', () => { section.title.blur?.(); select(i); });
    for (const [index, row] of rowsOf(i).entries()) {
      row.addEventListener('click', () => {
        select(i, index);
        if (sheetPages[i] === page) setRow(index);
      });
    }
  }

  const hint = el('span', 'bn-fg-gray', tr(lang, 'Tab / Shift+Tab 항목 전환 · ↑↓ 선택', 'Tab / Shift+Tab switch section · ↑↓ select'));
  foot.appendChild(hint);
  let confirm;
  let upgradeStat;
  let statBtn;
  if (page === 0 && cs.stat_points > 0 && !snapshot.hud?.finished && cs.can_train !== false) {
    statBtn = el('button', 'legend-btn', '[Enter] ' + tr(lang, '능력치 강화', 'Upgrade stat'));
    statBtn.type = 'button';
    upgradeStat = () => {
      if (state.pending || sheetNav.get(modal) !== state || state.tab !== 0 || state.row >= 4) return;
      send({ cmd: 'key', key: String(state.row + 1) });
    };
    statBtn.addEventListener('click', upgradeStat);
    foot.appendChild(statBtn);
  }
  if (page === 1 && cs.skills?.[cs.offset] && !snapshot.hud?.finished && cs.can_train !== false) {
    const offer = cs.skill_prompt;
    if (offer) {
      const panel = el('div', 'cs-offer');
      for (const line of (offer.lines ?? []).slice(0, MAX_MODAL_DOM_ROWS)) {
        panel.appendChild(el('div', 'bn-fg-lcyan', line));
      }
      if (offer.question) panel.appendChild(el('div', 'bn-fg-yellow', offer.question));
      boxes[2].box.appendChild(panel);
    }
    if (!offer || offer.question) {
      const label = offer ? tr(lang, '경험치 사용', 'Spend XP')
        : cs.skills[cs.offset].training === false ? tr(lang, '훈련 재개', 'Resume training') : tr(lang, '훈련 중지', 'Pause training');
      const button = el('button', 'legend-btn', '[Enter] ' + label);
      button.type = 'button';
      confirm = () => {
        if (state.pending || sheetNav.get(modal) !== state) return;
        if (offer) handlers.onSkillOffer?.(cs);
        else send({ cmd: 'key', key: 't' });
      };
      button.addEventListener('click', confirm);
      foot.appendChild(button);
    }
  }
  function move(action) {
    if (sheetPages[state.tab] !== page) return;
    const count = rowsOf(state.tab).length;
    switch (action) {
      case 'sheet_next': select((state.tab + 1) % boxes.length); break;
      case 'sheet_prev': select((state.tab + boxes.length - 1) % boxes.length); break;
      case 'sheet_up': setRow(state.row - 1); break;
      case 'sheet_down': setRow(state.row + 1); break;
      case 'sheet_home': setRow(0); break;
      case 'sheet_end': setRow(count - 1); break;
      case 'sheet_pgup': setRow(Math.max(0, state.row - 8)); break;
      case 'sheet_pgdn': setRow(Math.min(count - 1, state.row + 8)); break;
      case 'sheet_confirm':
        if (state.tab === 2) confirm?.();
        else if (state.tab === 0) upgradeStat?.();
        break;
    }
  }
  mark();
  // A single click on a different section selects the clicked row once
  // the server has opened that page, including on touch screens.
  if (!sameFrame && previous?.requestedRow && previous.tab === state.tab) setRow(previous.requestedRow);
}

/** `warmth::bodytemp_color` over the printed scale. */
function warmthClass(n) {
  if (n == null) return 'bn-fg-gray';
  if (n > 90) return 'bn-fg-red';
  if (n > 60) return 'bn-fg-lred';
  if (n > 30) return 'bn-fg-yellow';
  if (n > -30) return 'bn-fg-green';
  if (n > -60) return 'bn-fg-lblue';
  return n > -90 ? 'bn-fg-cyan' : 'bn-fg-blue';
}

/** The strip between the boxes: what the selected row does. */
function paintSheetNote(strip, note) {
  strip.textContent = '';
  if (!note) return;
  if (note.lead) strip.appendChild(el('div', 'bn-fg-magenta', note.lead));
  if (note.text) {
    const line = el('div', 'bn-fg-gray');
    if (note.name) {
      line.appendChild(el('span', 'bn-fg-white', note.name));
      line.appendChild(el('span', '', ': '));
    }
    line.appendChild(el('span', '', note.text));
    strip.appendChild(line);
  }
  for (const [label, value] of note.rows ?? []) {
    const line = el('div', 'bn-fg-gray', label + ': ');
    line.appendChild(el('span', 'bn-fg-white', value));
    strip.appendChild(line);
  }
}

/**
 * Renders the authentic BN 6-box `@` character sheet (`src/character_display.cpp`).
 */
function renderCharacterSheet(screenModal, snapshot, role, lang, handlers) {
  const cs = snapshot.character_sheet;
  const canMutate = canSendCommand(role);
  const scenario = handlers.keymap !== 'crt' && snapshot.overmap_mini?.kind === 'scenario';
  const interactive = canMutate && scenario;
  screenModal.hidden = false;
  screenModal.textContent = '';

  const shell = el('div', 'char-sheet' + (scenario ? ' is-scenario' : ''));
  const top = el('div', 'char-sheet-top');
  const charTitle = scenario
    ? [cs.name, cs.sex, cs.profession].filter(Boolean).join(' | ')
    : cs.profession && cs.profession !== cs.name && !cs.profession.startsWith(`${cs.name} (`)
      ? `${cs.name} (${cs.profession})`
      : cs.profession || cs.name;
  top.appendChild(el('span', 'bn-fg-white', charTitle));
  const height = cs.height_cm ? ' · ' + cs.height_cm + ' cm' : '';
  top.appendChild(el('span', 'cs-extra bn-fg-gray', `${cs.sex} · ${tr(lang, '나이', 'Age')} ${cs.age}${height} · ${cs.scenario} / ${cs.location}`));
  top.appendChild(el('span', 'cs-extra bn-fg-lcyan', `XP ${cs.total_xp}`));
  shell.appendChild(top);

  const grid = el('div', 'char-sheet-grid');

  const mkBox = (name, title, focusable = interactive) => {
    const box = el('section', 'cs-box');
    box.setAttribute('data-box', name);
    const heading = el(focusable ? 'button' : 'div', 'cs-box-title', title);
    if (focusable) heading.type = 'button';
    box.appendChild(heading);
    const body = el('div', 'cs-box-body');
    box.appendChild(body);
    return { box, body, title: heading, notes: [] };
  };
  const notes = scenario ? cs.notes ?? {} : {};
  // One text for the strip under the boxes, for the row that was just added.
  const describe = (section, note) => section.notes.push(note);
  const pair = (body, label, value, cls, labelCls = 'bn-fg-gray') => {
    const row = el('div', 'cs-row');
    row.appendChild(el('span', labelCls, label));
    row.appendChild(typeof value === 'string' ? el('span', cls, value) : value);
    body.appendChild(row);
    return row;
  };
  const colon = scenario ? ':' : '';

  // 1) STATS
  const bStats = mkBox('stats', cs.stat_points > 0
    ? tr(lang, `능력치 (+${cs.stat_points})`, `STATS (+${cs.stat_points})`)
    : tr(lang, '능력치', 'STATS'));
  const s = cs.stats ?? {};
  for (const [i, [label, cur, base]] of [
    [tr(lang, '근력', 'Strength'), s.strength, s.strength_base ?? s.strength],
    [tr(lang, '민첩성', 'Dexterity'), s.dexterity, s.dexterity_base ?? s.dexterity],
    [tr(lang, '지능', 'Intelligence'), s.intelligence, s.intelligence_base ?? s.intelligence],
    [tr(lang, '지각', 'Perception'), s.perception, s.perception_base ?? s.perception],
  ].entries()) {
    const cls = cur > base ? 'bn-fg-lgreen' : cur < base ? 'bn-fg-red' : 'bn-fg-white';
    pair(bStats.body, label + colon, `${cur} (${base})`, cls);
    describe(bStats, notes.stats?.[i]);
  }
  if (scenario) {
    if (cs.height_cm) {
      pair(bStats.body, tr(lang, '키:', 'Height:'), `${cs.height_cm} cm`, 'bn-fg-gray');
      describe(bStats, { lead: tr(lang, '키. 얼마나 크냐하는 수치입니다.', 'Your height.  Simply how tall you are.') });
    }
    pair(bStats.body, tr(lang, '나이:', 'Age:'), tr(lang, `${cs.age}세`, `${cs.age} years`), 'bn-fg-gray');
    describe(bStats, { lead: tr(lang, '몇 살인가 하는 수치입니다.', 'This is how old you are.') });
  }
  grid.appendChild(bStats.box);

  // 2) ENCUMBRANCE AND WARMTH
  const bEnc = mkBox('encumbrance', tr(lang, '방해도와 보온도', 'ENCUMBRANCE AND WARMTH'));
  for (const [i, p] of (cs.encumbrance ?? []).entries()) {
    const eCls = p.encumb >= 70 ? 'bn-fg-red' : p.encumb >= 40 ? 'bn-fg-lred' : p.encumb >= 10 ? 'bn-fg-yellow' : 'bn-fg-gray';
    const right = el('span', 'cs-burden');
    // `print_encumbrance`: the garments, then what their layers add.
    right.appendChild(el('span', eCls, p.layers == null ? `${p.encumb}` : `${Math.max(p.encumb - p.layers, 0)}+${p.layers}`));
    if (scenario) {
      right.appendChild(el('span', warmthClass(p.warmth), `(${String(p.warmth ?? 0).padStart(3)})`));
    } else if (p.warmth_label) {
      right.appendChild(el('span', ` ${toneFgClass(p.warmth_tone)}`, ` ${p.warmth_label}`));
    }
    pair(bEnc.body, p.label, right);
    describe(bEnc, notes.encumbrance?.[i]);
  }
  grid.appendChild(bEnc.box);

  // 3) SPEED
  const bSpd = mkBox('speed', tr(lang, '속도', 'SPEED'), false);
  const sp = cs.speed ?? {};
  const pace = sp.current_speed ?? 100;
  const cost = sp.move_cost ?? 100;
  const speedRows = scenario ? [
    [tr(lang, '이동시 요구 포인트:', 'Base Move Cost:'), `${cost}`, cost <= 100 ? 'bn-fg-green' : 'bn-fg-red'],
    [tr(lang, '현재 행동 속도:', 'Current Speed:'), `${pace}`, pace >= 100 ? 'bn-fg-green' : 'bn-fg-red'],
    ...(sp.speed_penalty > 0 ? [[tr(lang, '속도 감소', 'Speed penalty'), `-${sp.speed_penalty}%`, 'bn-fg-red']] : []),
  ] : [
    [tr(lang, '현재 속도', 'Current speed'), `${pace}`, pace < 100 ? 'bn-fg-red' : 'bn-fg-lgreen'],
    [tr(lang, '이동 포인트', 'Move cost'), `${cost}`, 'bn-fg-white'],
    [tr(lang, '고통', 'Pain'), `${sp.pain ?? 0}`, (sp.pain ?? 0) > 0 ? 'bn-fg-yellow' : 'bn-fg-gray'],
    [tr(lang, '속도 감소', 'Speed penalty'), `${sp.speed_penalty ?? 0}`, (sp.speed_penalty ?? 0) > 0 ? 'bn-fg-red' : 'bn-fg-gray'],
    [tr(lang, '의욕', 'Morale'), `${(sp.morale ?? 0) >= 0 ? `+${sp.morale ?? 0}` : sp.morale}`, (sp.morale ?? 0) >= 0 ? 'bn-fg-lgreen' : 'bn-fg-red'],
    [tr(lang, '집중력', 'Focus'), `${sp.focus ?? 100} (${sp.effective_focus ?? 100})`, 'bn-fg-lcyan'],
  ];
  for (const [k, v, cls] of speedRows) pair(bSpd.body, k, v, cls);
  grid.appendChild(bSpd.box);
  const strip = el('div', 'cs-notes');
  strip.setAttribute('aria-live', 'polite');
  if (interactive) grid.appendChild(strip);

  // 4) TRAITS & BIONICS
  const bTraits = mkBox('traits', scenario ? tr(lang, '특성', 'TRAITS') : tr(lang, '특성 · 특전 · 바이오닉', 'TRAITS, PERKS & BIONICS'));
  const bBionics = scenario ? mkBox('bionics', tr(lang, '바이오닉', 'BIONICS')) : bTraits;
  if (!scenario && !cs.traits?.length && !cs.bionics?.length && !cs.perks?.length && !snapshot.hud?.martial_style) {
    bTraits.body.appendChild(el('div', 'muted', tr(lang, '없음', 'None')));
  } else {
    for (const [i, t] of (cs.traits ?? []).entries()) {
      const color = xtermClasses({ fg: cs.trait_colors?.[i] })[0] ?? 'bn-fg-white';
      bTraits.body.appendChild(el('div', color, scenario ? t : `• ${t}`));
      describe(bTraits, { name: t, text: notes.traits?.[i] });
    }
    if (snapshot.hud?.martial_style && !scenario) {
      bTraits.body.appendChild(el('div', 'bn-fg-lcyan', tr(lang, '사용 중인 무술', 'Active style') + ' · ' + snapshot.hud.martial_style));
    }
    for (const perk of cs.perks ?? []) {
      bTraits.body.appendChild(el('div', 'bn-fg-lgreen', scenario ? perk : '◆ ' + perk));
      describe(bTraits, { text: perk });
    }
  }
  if (scenario) {
    const power = el('div', 'cs-power bn-fg-white', tr(lang, '바이오닉 전력: ', 'Bionic Power: '));
    const gauge = snapshot.hud?.power ?? { value: 0, max: 0 };
    power.appendChild(el('span', 'bn-fg-lblue', `${Math.floor(gauge.value / 1000)}`));
    power.appendChild(el('span', '', ' / '));
    power.appendChild(el('span', 'bn-fg-lblue', `${Math.floor(gauge.max / 1000)}`));
    bBionics.body.appendChild(power);
  }
  for (const [i, b] of (cs.bionics ?? []).entries()) {
    const count = b.count > 1 ? (scenario ? ` (${b.count})` : ` ×${b.count}`) : '';
    const text = `${b.name}${count}${b.active ? ' [ON]' : ''}`;
    bBionics.body.appendChild(el('div', scenario ? (b.active ? 'bn-fg-lcyan' : 'bn-fg-cyan') : b.active ? 'bn-fg-lcyan' : 'bn-fg-gray', scenario ? text : `+ ${text}`));
    const installed = b.count > 1 ? '\n\n' + tr(lang, `이 바이오닉이 ${b.count}개 설치되어 있습니다.`, `You have ${b.count} instances of this bionic installed.`) : '';
    describe(bBionics, { text: (notes.bionics?.[i] ?? '') + installed });
  }
  if (!scenario) grid.appendChild(bTraits.box);

  // 5) SKILLS
  const bSkills = mkBox('skills', tr(lang, '기술', 'SKILLS'));
  if ((cs.skills?.length ?? 0) === 0) {
    bSkills.body.appendChild(el('div', 'muted', tr(lang, '익힌 기술이 없습니다.', 'No skills yet.')));
  } else {
    let group;
    for (const [i, sk] of cs.skills.entries()) {
      if (scenario && sk.group && sk.group !== group) {
        group = sk.group;
        bSkills.body.appendChild(el('div', 'cs-group bn-fg-yellow', group));
      }
      const value = sk.rating == null ? sk.level : `${sk.rating}/${sk.level}`;
      if (scenario) {
        // BN paints the whole row, and a paused skill in the darker blue.
        const cls = sk.level >= 10 ? 'bn-fg-white' : sk.training === false ? 'bn-fg-blue' : 'bn-fg-lblue';
        const share = sk.level >= 10 || !sk.required ? 0 : Math.min(100, Math.floor(100 * sk.practice / sk.required));
        pair(bSkills.body, sk.name + ':', `${value} (${String(share).padStart(2)}%)`, cls, cls);
      } else {
        const prog = sk.training === false ? tr(lang, '훈련 중지', 'Paused') : sk.level >= 10 ? 'MAX' : `${sk.practice}/${sk.required}`;
        pair(bSkills.body, sk.name, `${value} (${prog})`, sk.practice > 0 ? 'bn-fg-lgreen' : 'bn-fg-gray', 'bn-fg-white');
      }
      describe(bSkills, { text: notes.skills?.[i] });
    }
  }
  grid.appendChild(bSkills.box);
  if (scenario) {
    grid.appendChild(bTraits.box);
    grid.appendChild(bBionics.box);
  }

  // 6) EFFECTS. BN keeps the causes of the mood in a window of their own.
  const bEff = mkBox('effects', scenario ? tr(lang, '효과', 'EFFECTS') : tr(lang, '효과 및 기분', 'EFFECTS & MORALE'));
  const moods = scenario ? [] : cs.morale_causes ?? [];
  for (const limb of sortLimbsHeadFirst(snapshot.hud?.limbs ?? [])) {
    const labels = limbConditions(limb, lang);
    if (!labels.length) continue;
    const color = limb.bleeding || limb.fractured || limb.infected ? 'bn-fg-lred' : 'bn-fg-yellow';
    const hp = `${limb.label} ${limb.hp}/${limb.max_hp}`;
    const text = [hp, ...labels].join(' · ');
    bEff.body.appendChild(el('div', color, text));
    describe(bEff, { text });
  }
  if (!scenario && !bEff.body.childElementCount && !cs.effects?.length && !moods.length) {
    bEff.body.appendChild(el('div', 'muted', tr(lang, '없음', 'None')));
  } else {
    for (const ef of cs.effects ?? []) {
      const label = ef.part ? `${ef.name} (${ef.part})` : ef.name;
      const duration = ef.duration ? ' · ' + ef.duration : '';
      const text = `${label} [${ef.intensity}]${duration}`;
      bEff.body.appendChild(el('div', scenario ? 'bn-fg-gray' : 'bn-fg-yellow', scenario ? label : text));
      describe(bEff, { text });
    }
    for (const mc of moods) {
      pair(bEff.body, mc.label, `${mc.points >= 0 ? `+${mc.points}` : mc.points}`, mc.points >= 0 ? 'bn-fg-lgreen' : 'bn-fg-red');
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
  backBtn.appendChild(el('span', '', ` ${tr(lang, '뒤로', 'Back')}`));
  backBtn.addEventListener('click', handlers.onBack);
  foot.appendChild(backBtn);
  shell.appendChild(foot);

  screenModal.appendChild(shell);
  if (interactive) {
    attachCharacterFocus(screenModal, [bStats, bEnc, bSkills, bTraits, bBionics, bEff], snapshot, lang, handlers, foot, strip);
  } else sheetNav.delete(screenModal);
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
  let width = 0;
  for (const row of rows.slice(0, -1)) {
    // A terrain glyph at the left edge can look like the TUI's ">" selector.
    if (row.pick || !Array.isArray(row.line)) return null;
    const gutter = row.line.findIndex(span => span?.fg == null && span?.text === '   ');
    const line = gutter < 0 ? row.line : row.line.slice(0, gutter);
    if (!line.length || !line.every(span => Number.isInteger(span?.fg) &&
        span.fg >= 0 && span.fg <= 255 && typeof span.text === 'string')) return null;
    const cols = Array.from(plainLine(line)).length;
    if (!cols || (width && cols !== width)) return null;
    width = cols;
    grid.push({ line });
    if (gutter >= 0) legend.push(row.line.slice(gutter + 1));
  }
  return { grid, legend, width };
}

const BN_OVERMAP_CLOSE = 'Enter / m / Esc / q / Q / Space';

// The server supplies only the owner's notes. Apply their symbols after
// splitting the chart so no player text or marker reaches a spectator.
const mapNotes = new WeakMap();

function noteAt(note) {
  return [note.coord.x, note.coord.y, note.z ?? 0];
}

// src/color.cpp's case-sensitive note codes, indexed by the chart's xterm palette.
const noteColors = [
  null, ['R', 'red', '빨강'], ['G', 'green', '초록'], ['br', 'brown', '갈색'],
  ['B', 'blue', '파랑'], ['m', 'magenta', '자홍'], ['C', 'cyan', '청록'],
  ['lg', 'light_gray', '밝은 회색'], ['dg', 'dark_gray', '어두운 회색'],
  ['r', 'light_red', '밝은 빨강'], ['g', 'light_green', '밝은 초록'], ['Y', 'yellow', '노랑'],
  ['b', 'light_blue', '밝은 파랑'], ['P', 'pink', '분홍'], ['c', 'light_cyan', '밝은 청록'],
  ['W', 'white', '흰색'],
];

function noteInk(note) {
  const index = noteColors.findIndex(color => color && color[1] === note.color);
  return index < 0 ? 11 : index;
}

function noteCaption(note) {
  const body = note.display ?? note.text;
  if (!note.label) return body;
  const content = body.replace(/(^|[ :;])LABEL:[^;]*;?/g, ' ').trim();
  return [note.label, content].filter(Boolean).join(' · ');
}

function noteSummary(parent, note, t) {
  const line = el('div', 'om-note-current');
  if (note.display != null) line.appendChild(el('span', 'xt-fg-' + noteInk(note), '[' + note.symbol + '] '));
  line.appendChild(el('span', '', noteCaption(note)));
  parent.appendChild(line);
  if (note.danger_radius != null) {
    const r = note.danger_radius;
    parent.appendChild(el('div', 'om-note-warning bn-fg-lred',
      t(`위험 구역 · 반경 ${r}칸`, `Danger · radius ${r}`)));
  } else if (note.dangerous) {
    parent.appendChild(el('div', 'om-note-warning bn-fg-yellow', t('위험 구역 안', 'Inside danger area')));
  }
}

function markChart(chart, sheet, showNotes, travel, tiles) {
  const [x, y, z] = sheet.center;
  const marks = new Map();
  const bare = tiles?.view?.bare;
  // Known terrain can have the same glyph and color as fog or a mission.
  // The cursor also repaints these colors, so use the atlas's own verdict.
  const cells = new Map((sheet.mark_cells ?? []).map(cell => [cell.at.join(','), cell]));
  const mark = (at, paint) => {
    const [nx, ny, nz] = at;
    const row = ny - y + Math.floor(chart.grid.length / 2);
    const col = nx - x + Math.floor(chart.width / 2);
    if (nz !== z || !chart.grid[row] || col < 0 || col >= chart.width) return;
    const cell = cells.get(at.join(','));
    if (cell?.target || at.every((v, i) => v === sheet.player?.[i])) return;
    if (!paint.note && !cell?.known) return;
    if (!marks.has(row)) marks.set(row, new Map());
    marks.get(row).set(col, paint);
  };
  // BN overlays the manual path on explored terrain. Only player notes
  // can cover fog. The survivor and mission target take priority.
  for (const at of sheet.explored ?? []) mark(at, { fg: 8 });
  const weather = tiles?.weather;
  if (weather && z >= 0) {
    const [wx, wy] = weather.origin;
    const r2 = weather.range * weather.range;
    const halfW = Math.floor(chart.width / 2);
    const halfH = Math.floor(chart.grid.length / 2);
    for (let row = 0; row < chart.grid.length; row += 1) {
      const ny = y + row - halfH;
      for (let col = 0; col < chart.width; col += 1) {
        const nx = x + col - halfW;
        const dx = nx - wx;
        const dy = ny - wy;
        if (dx * dx + dy * dy > r2) continue;
        if (sheet.player && nx === sheet.player[0] && ny === sheet.player[1] && z === sheet.player[2]) continue;
        if (!marks.has(row)) marks.set(row, new Map());
        marks.get(row).set(col, { fg: weather.fg, text: weather.glyph, ...(weather.bg != null ? { bg: weather.bg } : {}) });
      }
    }
  }
  for (const at of bare ? [] : sheet.vehicles?.at ?? []) mark(at, { fg: 6, text: 'c' });
  if (!bare && !tiles?.view?.no_hordes) {
    for (const horde of tiles?.hordes ?? []) {
      mark(horde.at, { fg: 2, text: horde.size > 6 ? 'Z' : 'z' });
    }
  }
  for (const at of bare ? [] : sheet.path ?? []) mark(at, { fg: 12, text: '!' });
  // A travel preview takes precedence over manual path marks. Use the
  // viewed floor's visibility and leave a highlighted search result intact.
  for (const [px, py, pz] of bare ? [] : travel?.path ?? []) {
    if (sheet.search && px === x && py === y) continue;
    mark([px, py, z], { fg: 4, text: pz === z ? '!' : pz > z ? '^' : 'v' });
  }
  if (showNotes && !bare) {
    for (const note of sheet.entries) mark(noteAt(note), { fg: noteInk(note), text: note.symbol, note: true });
  }
  for (const [[cx, cy], name] of tiles?.cities ?? []) {
    // A wide letter covers two squares. The second one then holds nothing.
    const letters = [...name].flatMap(text => /[\u1100-\uffdc]/.test(text) ? [text, ''] : [text]);
    const from = cx - Math.floor(letters.length / 2);
    const taken = letters.some((_, i) => {
      const at = [from + i, cy, z].join(',');
      return cells.get(at)?.target || at === sheet.player?.join(',') || at === sheet.center.join(',');
    });
    const left = from - x + Math.floor(chart.width / 2);
    if (taken || left < 0 || left + letters.length > chart.width) continue;
    letters.forEach((text, i) => mark([from + i, cy, z], { fg: 11, text, note: true }));
  }
  for (const [row, columns] of marks) {
    let i = 0;
    // Keep runs of one color compact even at the 255-column zoom level.
    const line = [];
    for (const span of chart.grid[row].line) {
      for (const glyph of span.text) {
        const paint = columns.get(i++);
        const text = paint?.text ?? glyph;
        const fg = paint?.fg ?? span.fg;
        const bg = paint?.bg ?? span.bg;
        const last = line.at(-1);
        if (last && last.fg === fg && last.bg === bg) last.text += text;
        else line.push({ ...span, fg, bg, text });
      }
    }
    chart.grid[row].line = line;
  }
}

// Keep the raw note as the only editable value. The controls replace just
// their own prefix, preserving spacing, sprite ids and the rest of the text.
function notePrefixes(raw) {
  const parts = {};
  let end = 0;
  for (let i = 0; i < 3; i++) {
    const token = /^[ :;]*([^ :;]+)([:;])/.exec(raw.slice(end));
    if (!token) break;
    const [, key, delimiter] = token;
    const next = end + token[0].length;
    if (!parts.sprite && key === 'SPRITE' && delimiter === ':') {
      const sprite = /^([^ :;]+)[ :;]*/.exec(raw.slice(next));
      if (!sprite) break;
      parts.sprite = sprite[1];
      end = next + sprite[0].length;
      continue;
    }
    const field = delimiter === ';' ? 'color' : 'symbol';
    if (parts[field] || (field === 'symbol' && !noteGlyph(key))) break;
    parts[field] = { key, start: next - key.length - 1, end: next };
    end = next;
  }
  const body = raw.slice(end).trimStart();
  const label = /(?:^|[ :;])LABEL:([^;]+)/.exec(body)?.[1].trim();
  return { ...parts, body: noteCaption({ display: body, label }) };
}

// The server checks terminal cell width. Exclude wide and combining glyphs
// in the preview too, especially when Korean prose starts with a colon.
function noteGlyph(key) {
  return /^[^:;\s\p{C}\p{M}\p{Script=Hangul}\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Emoji_Presentation}\uFF01-\uFF60]$/u.test(key);
}

function noteField(parent, name, input) {
  const label = el('label', 'om-note-field', name);
  label.appendChild(input);
  parent.appendChild(label);
  return input;
}

function noteEditor({ dialog, commands, button, t, current, sheet, commit, remove }) {
  const input = el('input', 'edit-input om-note-text');
  input.type = 'text';
  input.value = current?.text ?? '';
  input.placeholder = t('R;!: 위험한 교차로', 'R;!: Dangerous crossing');
  input.setAttribute('aria-label', t('지도 메모', 'Map note'));
  dialog.appendChild(input);
  const fields = el('div', 'om-note-fields');
  const symbol = noteField(fields, t('기호', 'Symbol'), el('input', 'edit-input om-note-symbol'));
  symbol.placeholder = 'N';
  symbol.addEventListener('focus', () => symbol.select());
  const color = noteField(fields, t('색상', 'Color'), el('select', 'edit-input om-note-color'));
  for (const [code, name, ko] of noteColors.slice(1)) {
    const option = el('option', '', code + ' · ' + t(ko, name.replace('_', ' ')));
    option.value = code;
    color.appendChild(option);
  }
  dialog.appendChild(fields);
  const preview = el('div', 'om-note-preview');
  dialog.appendChild(preview);
  const count = el('div', 'edit-count');
  dialog.appendChild(count);
  const save = () => {
    if (apply.disabled) return;
    if (!input.value && current) remove();
    else commit({ op: 'set', previous: current?.text ?? null, text: input.value });
  };
  const apply = button(commands, '', save);
  apply.className += ' btn-accent';
  const refresh = () => {
    const parts = notePrefixes(input.value);
    symbol.value = parts.symbol?.key ?? '';
    const ink = noteColors.findIndex(c => c && c[0] === parts.color?.key);
    color.value = noteColors[ink < 0 ? 11 : ink][0];
    preview.textContent = '';
    preview.appendChild(el('span', 'xt-fg-' + (ink < 0 ? 11 : ink), '[' + (symbol.value || 'N') + '] '));
    preview.appendChild(el('span', '', parts.body));
    const bytes = utf8ByteLength(input.value);
    const deleting = current && !input.value;
    count.textContent = bytes + '/' + sheet.limit + t(' 바이트', ' bytes');
    apply.textContent = deleting ? t('Enter 삭제 확인', 'Enter Review deletion') : t('Enter 저장', 'Enter Save');
    apply.disabled = (!deleting && !input.value.trim()) || bytes > sheet.limit || /\p{Cc}/u.test(input.value);
    count.className = bytes > sheet.limit ? 'edit-count bn-fg-lred' : 'edit-count';
  };
  const replace = (key, value) => {
    const part = notePrefixes(input.value)[key];
    const tag = value ? value + (key === 'color' ? ';' : ':') : '';
    input.value = input.value.slice(0, part?.start ?? 0) + tag + input.value.slice(part?.end ?? 0);
    refresh();
  };
  symbol.addEventListener('input', () => {
    if (symbol.value && !noteGlyph(symbol.value)) {
      apply.disabled = true;
      count.textContent = t('한 칸 너비의 기호 한 자를 입력하세요. 예시 !, $, *',
        'Use a single map symbol such as !, $ or *');
      return;
    }
    replace('symbol', symbol.value);
  });
  color.addEventListener('change', () => replace('color', color.value === 'Y' ? '' : color.value));
  input.addEventListener('input', refresh);
  refresh();
  return {
    focus: input,
    handle(event, key) {
      if (key !== 'Enter' || (event.target !== input && event.target !== symbol)) return false;
      save();
      return true;
    },
  };
}

function noteDanger({ dialog, commands, button, t, current, commit }) {
  noteSummary(dialog, current, t);
  const previous = current.danger_radius ?? null;
  const input = noteField(dialog, t('위험 반경 (0–20칸)', 'Danger radius (0–20 squares)'),
    el('input', 'edit-input om-note-radius'));
  input.type = 'text';
  input.inputMode = 'numeric';
  input.value = String(previous ?? 0);
  input.addEventListener('focus', () => input.select());
  const description = t('0은 이 칸만 표시합니다. 같은 층에만 적용됩니다.',
    '0 marks only this square. Only this floor is affected.');
  const hint = el('div', 'muted', description);
  hint.setAttribute('aria-live', 'polite');
  dialog.appendChild(hint);
  const change = radius => commit({ op: 'danger', previous: current.text, previous_radius: previous, radius });
  const save = () => { if (!apply.disabled) change(Number(input.value)); };
  const apply = button(commands, t('Enter 표시', 'Enter Mark'), save);
  apply.className += ' btn-accent';
  if (previous != null) button(commands, t('위험 표시 해제', 'Clear mark'), () => change(null));
  input.addEventListener('input', () => {
    apply.disabled = !/^\d{1,2}$/.test(input.value) || Number(input.value) > 20;
    input.setAttribute('aria-invalid', String(apply.disabled));
    hint.className = apply.disabled ? 'bn-fg-lred' : 'muted';
    hint.textContent = apply.disabled ? t('0부터 20까지 정수를 입력하세요.', 'Enter a whole number from 0 to 20.') : description;
  });
  return {
    focus: input,
    handle(event, key) {
      if (key !== 'Enter' || event.target !== input) return false;
      save();
      return true;
    },
  };
}

function noteList({ dialog, commands, button, t, current, sheet, manager, choose }) {
  const input = el('input', 'edit-input om-note-search');
  input.type = 'search';
  input.placeholder = t('/ 검색', '/ Filter');
  input.value = manager?.filter ?? '';
  input.setAttribute('aria-label', t('메모 검색', 'Filter notes'));
  dialog.appendChild(input);
  const list = el('div', 'om-note-list');
  dialog.appendChild(list);
  const player = sheet.player ?? sheet.center;
  const rows = sheet.entries.slice(0, MAX_MODAL_DOM_ROWS).map(note => {
    const [x, y, z] = noteAt(note);
    const dx = x - player[0];
    const dy = y - player[1];
    const distance = Math.max(Math.abs(dx), Math.abs(dy), Math.abs(z - player[2]));
    const arrow = dx || dy ? '→↘↓↙←↖↑↗'[(Math.round(4 * Math.atan2(dy, dx) / Math.PI) + 8) % 8] : '';
    const coordinates = `(${x}, ${y}) Z${z > 0 ? '+' : ''}${z}`;
    const name = noteCaption(note);
    return { note, x, y, z, distance, name, location: `${coordinates} · ${distance} ${arrow}` };
  });
  const byDistance = (a, b) => a.distance - b.distance || a.x - b.x || a.y - b.y || a.z - b.z;
  const byName = (a, b) => a.name.localeCompare(b.name) || byDistance(a, b);
  const bySymbol = (a, b) => a.note.symbol.codePointAt(0) - b.note.symbol.codePointAt(0) || byName(a, b);
  const modes = [
    [t('이름순', 'Name'), byName], [t('거리순', 'Distance'), byDistance], [t('기호순', 'Symbol'), bySymbol],
  ];
  let sort = manager?.sort ?? 0;
  let selected = manager?.selected ?? 0;
  let visible = [];
  const select = index => {
    list.children[selected]?.setAttribute('aria-current', 'false');
    selected = Math.max(0, Math.min(index, visible.length - 1));
    const row = list.children[selected];
    if (visible.length) {
      row.setAttribute('aria-current', 'true');
      row.scrollIntoView?.({ block: 'nearest' });
    }
  };
  const run = key => {
    const item = visible[selected];
    if (item) choose(key, item.note, { sort, selected, filter: input.value });
  };
  const actions = [
    ['Enter', t('위치 보기', 'Center')], ['E', t('수정', 'Edit')],
    ['M', t('위험 구역', 'Danger')], ['D', t('삭제', 'Delete')],
  ].map(([key, name]) => button(commands, key + ' ' + name, () => run(key)));
  const order = () => {
    sort = (sort + 1) % modes.length;
    draw(visible[selected]?.note);
  };
  const sortButton = button(commands, '', order);
  const reset = () => { input.value = ''; draw(); };
  button(commands, t('R 검색 해제', 'R Clear filter'), reset);
  const draw = keep => {
    const q = input.value.trim().toLowerCase();
    visible = rows.filter(r => (r.note.symbol + ' ' + r.name).toLowerCase().includes(q)).sort(modes[sort][1]);
    sortButton.textContent = 'S ' + modes[sort][0];
    list.textContent = '';
    for (const action of actions) action.disabled = !visible.length;
    if (!visible.length) list.appendChild(el('div', 'muted', t('메모가 없습니다.', 'No notes.')));
    for (const [i, item] of visible.entries()) {
      const row = button(list, '', () => select(i));
      row.addEventListener('focus', () => select(i));
      row.addEventListener('dblclick', () => run('Enter'));
      noteSummary(row, item.note, t);
      row.appendChild(el('div', 'om-note-position', item.location));
      row.setAttribute('aria-current', 'false');
    }
    const kept = visible.findIndex(item => item.note === keep);
    select(kept >= 0 ? kept : selected);
  };
  input.addEventListener('input', () => { selected = 0; draw(); });
  draw(current);
  return {
    focus: dialog,
    handle(event, key) {
      if (key === 'Enter' && (event.target?.tagName !== 'BUTTON' || event.target.parentElement === list)) {
        run('Enter');
      } else if (key === 'ArrowUp' || key === 'ArrowDown') {
        select(selected + (key === 'ArrowUp' ? -1 : 1));
        if (event.target !== input) dialog.focus();
      } else if (event.target === input) return false;
      else if (key === '/') input.focus();
      else if (key === 'S') order();
      else if (key === 'R') reset();
      else if (['E', 'M', 'D'].includes(key)) run(key);
      else if (['j', 'k', 'PageUp', 'PageDown'].includes(key)) {
        select(selected + ({ j: 1, k: -1, PageUp: -10, PageDown: 10 })[key]);
        dialog.focus();
      } else return false;
      return true;
    },
  };
}

// The server searches the discovered terrain and the full notes on this
// floor. The browser only has a clipped chart and abbreviated note titles.
function overmapSearchEditor({ dialog, commands, button, t, sheet, commit }) {
  const input = el('input', 'edit-input om-search-input');
  input.type = 'search';
  input.enterKeyHint = 'search';
  input.autocomplete = 'off';
  input.value = sheet.search?.term ?? '';
  input.placeholder = t('대피소,병원,-폐허', 'shelter,hospital,-ruins');
  input.setAttribute('aria-label', t('지도 검색어', 'Map search term'));
  dialog.appendChild(input);
  dialog.appendChild(el('div', 'om-search-hint', t(
    '이 층에서 발견한 지형과 메모를 검색합니다. 검색어는 쉼표로 구분하고 제외할 단어 앞에는 -를 붙이세요.',
    'Search known terrain and notes on this floor. Separate terms with commas. Put - before a term to exclude it.')));
  const count = el('div', 'edit-count');
  dialog.appendChild(count);
  const submit = () => {
    if (!apply.disabled) commit({ op: 'search', term: input.value.trim() });
  };
  const apply = button(commands, t('Enter 검색', 'Enter Search'), submit);
  apply.className += ' btn-accent';
  const validate = () => {
    const term = input.value.trim();
    const length = Array.from(term).length;
    const empty = !term.split(',').some(s => s.trim().replace(/^-/, '').trim());
    const invalid = length > 80 || UNPRINTABLE.test(term) || (term && empty);
    count.textContent = length + '/80';
    count.className = invalid ? 'edit-count bn-fg-lred' : 'edit-count';
    input.setAttribute('aria-invalid', String(Boolean(invalid)));
    apply.disabled = Boolean(input.dataset?.composing || invalid || empty);
  };
  input.addEventListener('compositionstart', () => { input.dataset.composing = '1'; validate(); });
  input.addEventListener('compositionend', () => { delete input.dataset.composing; validate(); });
  input.addEventListener('input', validate);
  input.addEventListener('focus', () => input.select());
  validate();
  return {
    focus: input,
    handle(event, key) {
      if (key !== 'Enter' || event.target !== input) return false;
      submit();
      return true;
    },
  };
}

function overmapResults({ sheet, button, t, show, handlers }) {
  const { term, count, index, origin } = sheet.search;
  const results = el('section', 'om-search-results');
  results.setAttribute('aria-label', t('지도 검색 결과', 'Map search results'));
  const status = el('div', 'om-search-status');
  status.setAttribute('role', 'status');
  status.appendChild(el('div', 'om-search-term bn-fg-yellow', term));
  if (count) {
    // BN measures from the survivor, even on a different inspection floor.
    const [px, py] = sheet.player ?? origin;
    const dx = sheet.center[0] - px;
    const dy = sheet.center[1] - py;
    const distance = Math.trunc(Math.hypot(dx, dy));
    status.appendChild(el('div', 'om-search-count',
      `${index + 1}/${count} · ${distance}${t('칸', ' sq')} ${compassArrow(dx, dy, true)}`));
  } else {
    status.appendChild(el('div', 'om-search-empty', t('검색 결과 없음.', 'No results found.')));
  }
  results.appendChild(status);
  const control = (op, hint, label) => {
    const b = button(results, hint, () => handlers.onCommand(overmapSearchCommand(sheet, op)));
    labelControl(b, label);
  };
  if (count > 1) {
    control('search_prev', '⇧Tab ←', t('이전 결과', 'Previous result'));
    control('search_next', 'Tab →', t('다음 결과', 'Next result'));
  }
  if (count) {
    control('search_confirm', t('Enter 선택', 'Enter Select'), t('이 위치 선택', 'Select location'));
    control('search_cancel', t('Esc 취소', 'Esc Cancel'), t('검색 취소', 'Cancel search'));
  } else {
    const retry = t('다시 검색', 'Search again');
    labelControl(button(results, '/ ' + retry, () => show('/')), retry);
    const back = t('지도로 돌아가기', 'Back to map');
    control('search_cancel', 'Enter / Esc ' + back, back);
  }
  return results;
}

/** Keyboard and touch activate the same note commands. */
export function openMapNote(modal, key) {
  mapNotes.get(modal)?.open?.(key);
}

// A new owner connection may resume the same question. Retire its old
// buttons and pending answer without disturbing a note or search draft.
export function resetTravelDialog(modal) {
  const state = mapNotes.get(modal);
  if (!state?.confirming) return;
  if (state.dialog?.open) state.dialog.close();
  mapNotes.delete(modal);
}

function travelStatus(sheet, t) {
  const { path, error } = sheet.travel;
  if (error === 'blocked') return t('지금은 이동할 수 없습니다.', 'You cannot travel right now.');
  if (error === 'dangerous') {
    return t('목적지가 직접 표시한 위험 구역 안에 있습니다.', 'That destination is inside a danger area you marked.');
  }
  if (error === 'unreachable') return t('목적지까지 가는 경로가 없습니다.', 'No route to that destination.');
  if (!path.length) return '';
  const [x, y, z] = path.at(-1);
  const destination = `(${x}, ${y}) Z${z > 0 ? '+' : ''}${z}`;
  const distance = t(`${path.length}칸`, path.length === 1 ? '1 tile' : `${path.length} tiles`);
  return `${t('목적지', 'Destination')} ${destination} · ${distance}`;
}

// A native modal makes the map and toolbar inert, including on touch
// screens. Keep it open until a fresh server snapshot resolves the answer.
function travelDialog(modal, snapshot, lang, handlers) {
  const state = mapNotes.get(modal);
  const { sheet } = state;
  const t = (ko, en) => tr(lang, ko, en);
  const title = sheet ? t('목적지까지 이동하시겠습니까?', 'Travel to this destination?')
    : snapshot.status.route.stop_question;
  const commandFor = yes => sheet ? overmapTravelCommand(sheet, yes)
    : { cmd: 'answer_stop', serial: state.stop, yes };
  const dialog = el('dialog', 'om-note-dialog om-travel-dialog');
  dialog.setAttribute('aria-label', title);
  dialog.appendChild(el('h2', 'dialog-title', title));
  if (sheet?.travel.overburdened === true) {
    const warning = el('p', 'om-travel-warning bn-fg-lred', t(
      '짐이 너무 무겁습니다. 계속 걸으면 고통이 생길 수 있습니다.',
      'You are overburdened. Walking may be painful.'));
    warning.id = 'om-travel-warning';
    dialog.setAttribute('aria-describedby', warning.id);
    dialog.appendChild(warning);
  }
  if (sheet) dialog.appendChild(el('div', 'om-travel-destination', travelStatus(sheet, t)));
  const choices = el('div', 'om-note-actions');
  const answer = yes => {
    if (mapNotes.get(modal) !== state || state.sent || !dialog.open) return;
    const command = commandFor(yes);
    if (!command || handlers.onCommand(command) === false) return;
    state.sent = true;
    dialog.setAttribute('aria-busy', 'true');
    for (const button of choices.children) button.disabled = true;
  };
  const choice = (yes, label) => {
    const button = el('button', 'control-btn', label);
    button.type = 'button';
    button.setAttribute('aria-keyshortcuts', yes ? 'Shift+Y' : 'Shift+N Escape');
    button.disabled = !commandFor(yes);
    button.addEventListener('click', () => answer(yes));
    choices.appendChild(button);
    return button;
  };
  const yes = choice(true, t('Y 예', 'Y Yes'));
  const no = choice(false, t('N 아니요', 'N No'));
  no.autofocus = true;
  dialog.appendChild(choices);
  dialog.appendChild(el('div', 'muted', sheet
    ? t('← → 선택 · Enter 확인 · 대문자 Y/N · Esc 취소', '← → Choose · Enter Confirm · Uppercase Y/N · Esc Cancel')
    : t('← → 선택 · Enter 확인 · 대문자 Y/N · Esc 계속 이동', '← → Choose · Enter Confirm · Uppercase Y/N · Esc Continue')));
  dialog.addEventListener('keydown', event => {
    event.stopPropagation();
    if (mapNotes.get(modal) !== state || !dialog.open) return;
    const held = handlers.keyRepeatGuard?.shouldIgnore(event, snapshot, { allowImePhysical: true });
    if (event.key === 'Tab') return;
    if (event.altKey || event.ctrlKey || event.metaKey) {
      if (event.key === 'Enter' || event.key === ' ') event.preventDefault();
      return;
    }
    event.preventDefault();
    if (state.sent || held || event.repeat) return;
    // BN defaults to FORCE_CAPITAL_YN. An IME can report Shift+Y/N as
    // Process, but Enter ending an earlier composition is never an answer.
    if ((event.isComposing || event.keyCode === 229 || event.key === 'Process') &&
        !(event.shiftKey && (event.code === 'KeyY' || event.code === 'KeyN'))) return;
    const key = resolveGameplayKey(event);
    if (['ArrowLeft', 'ArrowRight', 'h', 'l', '4', '6'].includes(key)) {
      (document.activeElement === no ? yes : no).focus();
    } else if (key === 'Enter') answer(document.activeElement === yes);
    else if (key === 'Y') answer(true);
    else if (key === 'N' || key === 'Escape') answer(false);
  });
  dialog.addEventListener('cancel', event => { event.preventDefault(); answer(false); });
  state.dialog = dialog;
  handlers.keyRepeatGuard?.consumeNavigation();
  modal.appendChild(dialog);
  dialog.showModal();
  no.focus();
}

function noteTools(modal, snapshot, role, lang, handlers, chart) {
  const sheet = snapshot.map_notes;
  const last = mapNotes.get(modal);
  const travel = overmapTravel(sheet);
  const state = { hidden: last?.hidden ?? false, blink: last?.blink ?? false, sheet, lang, confirming: travel?.confirm };
  mapNotes.set(modal, state);
  const active = () => mapNotes.get(modal) === state && !state.confirming;
  const center = sheet.center;
  const current = sheet.entries.find(n => noteAt(n).every((v, i) => v === center[i]));
  const t = (ko, en) => tr(lang, ko, en);
  const tools = el('div', 'om-note-tools');
  const button = (parent, label, run, disabled = false) => {
    const b = el('button', 'control-btn', label);
    b.type = 'button';
    b.disabled = disabled;
    b.addEventListener('click', () => { if (active() && !b.disabled) run(); });
    parent.appendChild(b);
    return b;
  };
  markChart(chart, sheet, !state.hidden, travel, snapshot.chart_tiles);
  if (!state.hidden) {
    if (current) noteSummary(tools, current, t);
    else if (sheet.dangerous) tools.appendChild(el('div', 'om-note-warning bn-fg-lred', t('위험 구역', 'Dangerous area')));
  }
  const close = () => {
    if (!state.dialog) return;
    state.dialog.close();
    state.dialog.remove();
    state.dialog = null;
  };
  const send = (at, action, next) => {
    if (!active() || !state.dialog || handlers.onCommand({ cmd: 'map_note', at, action }) === false) return;
    state.pending = next && { ...next, at };
    close();
  };
  const show = (key, manager) => {
    // A W reply would tear down a newly opened dialog mid-composition.
    if (!active() || handlers.travelPending?.() || (['D', 'M', 'E'].includes(key) && !current)) return;
    if (sheet.search && (sheet.search.count || key !== '/')) return;
    state.pending = null;
    if (key === 'G') {
      state.hidden = !state.hidden;
      renderScreenModal(modal, snapshot, role, lang, handlers);
      return;
    }
    if (key === 'B') {
      state.blink = !state.blink;
      renderScreenModal(modal, snapshot, role, lang, handlers);
      return;
    }
    close();
    const dialog = el('dialog', 'om-note-dialog');
    const title = key === '/' ? t('지도 검색', 'Search map')
      : key === 'L' ? t('지도 메모 목록', 'Map notes')
      : key === 'D' ? t('메모를 삭제할까요?', 'Delete note?')
      : key === 'M' ? t('위험 구역 표시', 'Mark danger area') : t('지도 메모', 'Map note');
    dialog.setAttribute('aria-label', title);
    dialog.appendChild(el('h2', 'dialog-title', title));
    const commands = el('div', 'om-note-actions');
    const back = () => key !== 'L' && manager ? show('L', manager) : close();
    const cancel = button(commands, key !== 'L' && manager ? t('Esc 목록', 'Esc List') : t('Esc 닫기', 'Esc Close'), back);
    const commit = action => send(center, action, manager && { key: 'L', manager });
    const ui = { dialog, commands, button, t, current, sheet, commit };
    let focus = cancel;
    let handle;
    if (key === '/') {
      ({ focus, handle } = overmapSearchEditor(ui));
    } else if (key === 'L') {
      // Away from the cursor the server only sends a short title. Wait for
      // the selected floor and its full note before any edit or deletion.
      const choose = (action, note, list) => {
        if (action === 'Enter') send(noteAt(note), { op: 'locate' });
        else if (note === current) show(action, list);
        else send(noteAt(note), { op: 'locate' }, { key: action, manager: list });
      };
      ({ focus, handle } = noteList({ ...ui, manager, choose }));
    } else if (key === 'M') {
      ({ focus, handle } = noteDanger(ui));
    } else if (key === 'D') {
      noteSummary(dialog, current, t);
      const remove = () => commit({
        op: 'remove', previous: current.text,
        ...(current.danger_radius != null ? { previous_radius: current.danger_radius } : {}),
      });
      button(commands, t('Y 삭제', 'Y Delete'), remove).className += ' btn-danger';
      handle = (_, k) => {
        if (k === 'y' || k === 'Y') remove();
        else if (k === 'n' || k === 'N') back();
        else return false;
        return true;
      };
    } else if (sheet.full && !current) {
      dialog.appendChild(el('div', 'muted', t('새 메모를 추가하려면 기존 메모를 삭제하세요.', 'Delete a note before adding another.')));
    } else {
      ({ focus, handle } = noteEditor({ ...ui, remove: () => show('D', manager) }));
    }
    dialog.appendChild(commands);
    dialog.addEventListener('keydown', event => {
      event.stopPropagation();
      if (!active() || state.dialog !== dialog) return;
      if (event.altKey || event.metaKey || event.ctrlKey) return;
      const shortcut = key === 'L' && event.target?.tagName !== 'INPUT';
      if (!shortcut && (event.isComposing || event.key === 'Process' || event.keyCode === 229 ||
          event.target?.dataset?.composing)) return;
      const pressed = shortcut ? resolveGameplayKey(event) : event.key;
      if (event.repeat && !['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown'].includes(pressed)) {
        if (pressed === 'Enter') event.preventDefault();
        return;
      }
      if (pressed === 'Escape') {
        event.preventDefault();
        back();
      } else if (handle?.(event, pressed)) event.preventDefault();
    });
    dialog.addEventListener('cancel', event => { event.preventDefault(); back(); });
    state.dialog = dialog;
    modal.appendChild(dialog);
    dialog.showModal();
    focus.focus();
    dialog.querySelector?.('[aria-current="true"]')?.scrollIntoView({ block: 'nearest' });
  };
  state.open = show;
  if (sheet.search) {
    tools.appendChild(overmapResults({ sheet, button, t, show, handlers }));
    return tools;
  }
  if (travel) {
    const status = travelStatus(sheet, t);
    if (status) {
      const line = el('div', 'om-travel-status ' + (sheet.travel.error ? 'bn-fg-lred' : 'bn-fg-lcyan'), status);
      line.setAttribute('role', 'status');
      if (atTravelDestination(sheet) && !state.confirming) {
        line.appendChild(el('div', '', t('W를 다시 눌러 이동 확인', 'Press W again to confirm travel')));
      }
      tools.appendChild(line);
    }
  }
  for (const [key, label] of [
    ['N', t('메모', 'Note')], ['L', t('목록', 'List')],
    ['D', t('삭제', 'Delete')], ['G', state.hidden ? t('표시', 'Show') : t('숨김', 'Hide')],
  ]) button(tools, key + ' ' + label, () => show(key), key === 'D' && !current);
  button(tools, t('/ 검색', '/ Search'), () => show('/')).className += ' om-search-open';
  if (overmapMarkCommand(sheet, 'E')) {
    const here = at => at.every((v, i) => v === center[i]);
    for (const [key, label, pressed] of [
      ['E', t('탐색 완료', 'Explored'), sheet.explored.some(here)],
      ['P', t('경로', 'Path'), sheet.path.some(here)],
      ['c', t('경유지', 'Waypoint'), Boolean(sheet.waypoint)],
    ]) {
      const control = button(tools, key + ' ' + label, () => {
        if (!state.dialog && !state.pending) handlers.onCommand(overmapMarkCommand(sheet, key));
      });
      control.className += ' om-mark';
      control.setAttribute('aria-keyshortcuts', key === 'c' ? key : 'Shift+' + key);
      control.setAttribute('aria-pressed', String(pressed));
    }
    if (sheet.waypoint) {
      const [x, y, z] = sheet.waypoint;
      const [px, py, pz] = sheet.player ?? center;
      const distance = Math.max(Math.abs(x - px), Math.abs(y - py), Math.abs(z - pz));
      const arrow = compassArrow(x - px, y - py, true);
      const position = `(${x}, ${y}) Z${z > 0 ? '+' : ''}${z}`;
      const distanceLabel = t(`${distance}칸`, distance === 1 ? '1 tile' : `${distance} tiles`);
      const waypoint = el('div', 'om-waypoint bn-fg-lred',
        `${t('경유지', 'Waypoint')} ${position} · ${distanceLabel} ${arrow}`);
      waypoint.setAttribute('role', 'status');
      tools.appendChild(waypoint);
    }
  }
  return tools;
}

// Use the same commands as the keyboard. A touch screen has no number pad.
function overmapControls(lang, handlers) {
  const pad = el('div', 'om-controls');
  pad.setAttribute('role', 'group');
  pad.setAttribute('aria-label', tr(lang, '지도 이동', 'Pan map'));
  const controls = [
    ['7', '↖', '북서', 'Northwest'], ['8', '↑', '북', 'North'], ['9', '↗', '북동', 'Northeast'],
    ['4', '←', '서', 'West'], ['0', '0', '현재 위치', 'Recenter'], ['6', '→', '동', 'East'],
    ['1', '↙', '남서', 'Southwest'], ['2', '↓', '남', 'South'], ['3', '↘', '남동', 'Southeast'],
    ['<', '<', '위층', 'Level up'], ['f', 'f', '고속 이동 전환', 'Toggle fast scroll'], ['>', '>', '아래층', 'Level down'],
    ['Z', '−', '지도 축소', 'Zoom map out'], ['.', 'Z0', '지상과 현재 층 전환', 'Toggle ground level and current floor'],
    ['z', '+', '지도 확대', 'Zoom map in'],
  ];
  for (const [key, symbol, ko, en] of controls) {
    const button = el('button', 'om-control', symbol);
    button.type = 'button';
    labelControl(button, tr(lang, ko, en));
    button.addEventListener('click', () => handlers.onCommand({ cmd: 'key', key }));
    pad.appendChild(button);
  }
  return pad;
}

// A new chart can replace the viewport while the mouse stays still.
// Always inspect the current sheet and decline hidden or modal charts.
export function overmapScrollTarget(modal) {
  const state = mapNotes.get(modal);
  if (!state?.viewport || state.dialog || state.pending || state.confirming || state.sheet.search) return null;
  return { viewport: state.viewport, center: state.sheet.center, size: state.size };
}

// Keep the chart at its own scale inside a clipped viewport. A pointer
// selects an exact tile even while fast keyboard scrolling is enabled.
function overmapViewport(modal, grid, chart, sheet, lang, handlers) {
  const viewport = el('div', 'om-viewport');
  viewport.appendChild(grid);
  const state = mapNotes.get(modal);
  if (sheet && !sheet.search && !state.confirming) {
    const size = [chart.width, chart.grid.length];
    state.viewport = viewport;
    state.size = size;
    viewport.className += ' om-interactive';
    viewport.setAttribute('aria-label', tr(lang, '지도를 눌러 위치 확인', 'Select a map tile to inspect it'));
    viewport.addEventListener('click', event => {
      if (state !== mapNotes.get(modal) || state.dialog || state.pending || event.button !== 0) return;
      const select = overmapSelection(sheet.center, size, grid.getBoundingClientRect(), event.clientX, event.clientY);
      if (select) handlers.onCommand(select);
    });
  }
  return viewport;
}

// BN draws 32-pixel tiles at zoom 16. A chart that would leave a gap in
// a tall or wide window uses larger tiles.
const chartZooms = new Map([[15, 64], [31, 32], [63, 16], [127, 8], [255, 4]]);

/**
 * BN `draw_om_sidebar`. A wide window shows this list in place of the touch
 * controls. A row presses the control that already guards against stale
 * charts, so both layouts send the same commands.
 */
function overmapSidebar(modal, snapshot, tools, lang, handlers) {
  const { chart_tiles: tiles, map_notes: sheet } = snapshot;
  const t = (ko, en) => tr(lang, ko, en);
  const [cx, cy, z] = tiles.center;
  const side = el('div', 'om-bn');
  const line = (cls, text) => side.appendChild(el('div', cls, text));
  if (tiles.place) line('bn-fg-white', tiles.place);
  else line('bn-fg-dgray', t('# 조사되지 않음', '# Unexplored'));
  for (const name of sheet.vehicles?.names ?? []) line('bn-fg-cyan', name);
  // The waypoint has its own line beside the controls, as in BN.
  const target = tiles.mission;
  if (target) {
    line('bn-fg-white om-bn-gap', t('활성화된 임무까지 거리', 'Distance to active mission:'));
    const distance = Math.max(Math.abs(target[0] - cx), Math.abs(target[1] - cy), Math.abs(target[2] - z));
    line('bn-fg-white', t(`${distance}칸`, `${distance} tiles`));
    const up = target[2] - (sheet.player ?? tiles.center)[2];
    if (up) line('bn-fg-white', up > 0 ? t('우리 위', 'Above us') : t('우리 아래', 'Below us'));
  }
  const hints = el('div', 'om-bn-keys');
  for (const text of [
    t('이동키로 맵 이동.', 'Use movement keys to pan.'),
    t('경로를 미리 보려면 W를 누르십시오.', 'Press W to preview route.'),
    t('확인하려면 다시 누르십시오.', 'Press again to confirm.'),
  ]) hints.appendChild(el('div', 'om-bn-hint', text));
  const here = at => at.every((v, i) => v === tiles.center[i]);
  const state = mapNotes.get(modal);
  const travel = overmapTravelCommand(sheet);
  if (travel) {
    const repeat = atTravelDestination(sheet);
    const label = repeat
      ? t('이동 확인', 'Confirm travel')
      : t('경로 미리보기', 'Preview route');
    const row = el('button', 'om-bn-key om-bn-travel' + (repeat ? ' om-bn-on' : ''), `W - ${label}`);
    row.type = 'button';
    row.tabIndex = -1;
    row.disabled = Boolean(handlers.travelPending?.());
    row.setAttribute('aria-keyshortcuts', 'Shift+W');
    row.addEventListener('click', () => {
      if (!row.disabled && !state?.dialog && handlers.onCommand(travel) !== false) row.disabled = true;
    });
    hints.appendChild(row);
  }
  const press = key => () => handlers.onCommand({ cmd: 'key', key });
  // Stay in step with a note tool that is missing or disabled.
  const tool = key => {
    const button = [...tools.children].find(b => b.tagName === 'BUTTON' && b.textContent.startsWith(key + ' '));
    return button && !button.disabled ? () => button.click() : null;
  };
  for (const [keys, label, run, on] of [
    ['PPAGE, <', t('위로 이동', 'Go Up'), press('<')],
    ['NPAGE, >', t('아래로 이동', 'Go Down'), press('>')],
    ['0', t('캐릭터를 중심으로', 'Center On Character'), press('0')],
    ['/', t('찾기', 'Search'), tool('/')],
    ['N', t('메모 생성/수정', 'Create/Edit Note'), tool('N')],
    ['D', t('메모 삭제', 'Delete Note'), tool('D')],
    ['L', t('메모 리스트', 'List Notes'), tool('L')],
    ['M', t('퀘스트 보기', 'View Missions'), press('M')],
    ['G', t('맵 메모 설정', 'Toggle Map Notes'), tool('G'), !state?.hidden],
    ['E', t('탐사 완료 설정', 'Toggle Explored'), tool('E'), sheet.explored.some(here)],
    ['f', t('고속 이동 전환', 'Toggle Fast Scroll'), press('f')],
    ['P', t('여행 경로 기록/해제', 'Mark/unmark Travel Path'), tool('P'), sheet.path.some(here)],
    ...(tiles.view ? [
      ['B', t('깜빡임 설정', 'Toggle Blinking'), state && (() => state.open('B')), state?.blink],
      ['O', t('오버레이 설정', 'Toggle Overlays'), press('O'), !tiles.view.bare],
      ['A', t('지형 코드 사용 설정', 'Toggle Land Use Codes'), press('A'), tiles.view.land_use],
      ['C', t('도시 라벨 설정', 'Toggle City Labels'), press('C'), !tiles.view.no_cities],
      ['T', t('숲속 오솔길 표시', 'Toggle Forest Trails'), press('T'), !tiles.view.no_trails],
      ['H', t('무리 표시 설정', 'Toggle Hordes'), press('H'), !tiles.view.no_hordes],
      ['w', t('보이는 날씨 표시', 'Toggle Visible Weather'), press('w'), Boolean(tiles.view.show_weather)],
    ] : []),
    ['.', t('지도 기본 레벨 0 고정 토글', 'Toggle Map Defaulting to Level 0'), press('.')],
    ['c', t('커스텀 웨이포인트 활성화/비활성화', 'Toggle Custom Waypoint'), tool('c'), Boolean(sheet.waypoint)],
    ['z, Z', t('확대/축소', 'Zoom In/Out'), press('z')],
    ['ESC, q, Q, SPACE', t('화면 닫기', 'Exit screen'), () => handlers.onBack?.()],
  ]) {
    const row = el('button', 'om-bn-key' + (on ? ' om-bn-on' : ''), `${keys} - ${label}`);
    row.type = 'button';
    row.tabIndex = -1;
    row.disabled = !run;
    row.addEventListener('click', () => { if (!row.disabled) run(); });
    hints.appendChild(row);
  }
  side.appendChild(hints);
  const foot = el('div', 'om-bn-foot');
  foot.appendChild(el('div', 'bn-fg-cyan', t('뉴 잉글랜드', 'New England')));
  foot.appendChild(el('div', 'bn-fg-red', t(`${z}층, ${cx}, ${cy}`, `LEVEL ${z}, ${cx}, ${cy}`)));
  side.appendChild(foot);
  return side;
}

/** BN `get_light_level` of the light on one square. */
function squareLight(light, lang) {
  const step = Math.min(5, Math.max(1, Math.ceil(11 - light)));
  const [ko, en, cls] = [
    ['밝음', 'bright', 'bn-fg-yellow'], ['흐림', 'cloudy', 'bn-fg-white'], ['그늘짐', 'shady', 'bn-fg-gray'],
    ['어두움', 'dark', 'bn-fg-dgray'], ['캄캄함', 'very dark', 'bn-inverse'],
  ][step - 1];
  return el('span', cls, tr(lang, ko, en));
}

/**
 * BN `game::look_around`: its window covers the panels of the sidebar. On a
 * narrow screen the sidebar has no room, and the cursor banner stays.
 */
export function renderLookSheet(root, snapshot, role, lang, handlers) {
  const sheet = snapshot?.map && snapshot.list?.id === 'look' && snapshot.look_sheet;
  root.hidden = !sheet;
  root.textContent = '';
  if (!sheet) return;
  // The mouse can point at another square than the cursor of the server.
  const { focus } = snapshot.scene;
  const seen = handlers.pointed;
  const aside = seen && focus && (seen.x !== focus.x || seen.y !== focus.y);
  const at = aside ? [sheet.at[0] + seen.x - focus.x, sheet.at[1] + seen.y - focus.y, sheet.at[2]] : sheet.at;
  const lines = aside ? seen.text.split('\n').map(text => ({ text, fg: 7 })) : sheet.lines;
  root.appendChild(el('div', 'look-sheet-title', `< ${tr(lang, '주변 둘러보기', 'Look Around')} >`));
  root.appendChild(el('div', 'look-sheet-at bn-fg-white',
    `${tr(lang, '커서 위치:', 'Cursor At:')} (${at.join(',')})`));
  const body = el('div', 'look-sheet-body');
  lines.forEach((line, i) => {
    const row = el('div', 'look-sheet-line');
    const text = el('span', 'xt-fg-' + line.fg, line.text);
    if (Number.isInteger(line.bar)) {
      const name = el('span', 'look-sheet-name');
      name.appendChild(barNode(hpBar(line.bar, 10)));
      name.appendChild(text);
      row.appendChild(name);
    } else row.appendChild(text);
    if (line.right) row.appendChild(el('span', 'look-sheet-right xt-fg-' + line.right[1], line.right[0]));
    // The second line of a seen square is its terrain.
    else if (!aside && i === 1 && Number.isFinite(sheet.light)) {
      const light = squareLight(sheet.light, lang);
      light.className += ' look-sheet-right';
      row.appendChild(light);
    }
    body.appendChild(row);
  });
  root.appendChild(body);
  const can = canSendCommand(role);
  const key = (cls, char, label) => {
    const button = el('button', cls, `${char} - ${label}`);
    button.type = 'button';
    button.tabIndex = -1;
    button.disabled = !can;
    button.addEventListener('click', () => handlers.onCommand({ cmd: 'press', key: { char } }));
    return button;
  };
  root.appendChild(key('look-sheet-more', 'e', tr(lang, '자세한 설명 보기', 'Show extended description')));
  const foot = el('div', 'look-sheet-foot');
  foot.appendChild(key(sheet.fast ? 'bn-fg-lgreen' : 'bn-fg-green', 'f', tr(lang, '고속 이동 전환', 'Toggle Fast Scroll')));
  const map = el('button', 'bn-fg-lgreen', 'N - ' + tr(lang, '미니맵 활성화/비활성화', 'Toggle Minimap'));
  map.type = 'button';
  map.tabIndex = -1;
  map.addEventListener('click', () => handlers.onToggleMinimap?.());
  foot.appendChild(map);
  root.appendChild(foot);
}

/** Paint the clipped chart, and again when its window changes size. */
function chartCanvas(snapshot, showNotes, handlers) {
  const { chart_tiles: tiles, map_notes: sheet } = snapshot;
  const canvas = el('canvas', 'om-canvas');
  const [cols, rows] = tiles.size;
  const path = overmapTravel(sheet)?.path ?? [];
  const overlay = {
    bare: tiles.view?.bare,
    path,
    marked: sheet?.path ?? [],
    notes: showNotes ? (sheet?.entries ?? []).map(note => ({
      at: noteAt(note), symbol: note.symbol, color: note.color, ink: noteInk(note), sprite: note.sprite, label: note.label,
    })) : [],
  };
  const paint = () => {
    const box = canvas.parentElement;
    if (!box?.clientWidth || !box.clientHeight) return;
    const [w, h] = [box.clientWidth, box.clientHeight];
    const cell = Math.max(2 * (chartZooms.get(cols) ?? 16), Math.ceil(w / cols), Math.ceil(h / rows));
    const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
    canvas.width = cols * cell * dpr;
    canvas.height = rows * cell * dpr;
    canvas.style.width = cols * cell + 'px';
    canvas.style.height = rows * cell + 'px';
    const clip = { x: Math.max(0, (cols * cell - w) / 2), y: Math.max(0, (rows * cell - h) / 2), w, h };
    handlers.drawChart(canvas, { cell, dpr, clip }, tiles, snapshot, overlay);
  };
  /** BN hides the overlays on every other beat. */
  const beat = () => {
    overlay.bare = !overlay.bare;
    paint();
  };
  return { canvas, paint, beat };
}

let chartResize = null;
let chartBlink = 0;

function paintChart({ canvas, paint, beat }, blink) {
  paint();
  clearInterval(chartBlink);
  if (blink) {
    chartBlink = setInterval(() => canvas.isConnected ? beat() : clearInterval(chartBlink), 300);
  }
  chartResize?.disconnect();
  if (typeof ResizeObserver !== 'function') return;
  let size = '';
  chartResize = new ResizeObserver(([entry]) => {
    const { width, height } = entry.contentRect;
    const next = `${Math.round(width)}x${Math.round(height)}`;
    if (size && size !== next) paint();
    size = next;
  });
  chartResize.observe(canvas.parentElement);
}

// Category, recipe and batch picks only move the server cursor. Crafting
// requires a separate confirmation after the work site preview is known.
/** Coloured text of BN: each line is a list of [text, colour]. */
function textLine(parts) {
  const line = el('div', 'bn-text');
  for (const [text, fg] of parts) line.appendChild(el('span', 'xt-fg-' + fg, text));
  return line;
}

const TEXT_PANES = '.recipe-detail, .recipe-needs, .recipe-product, .construction-detail, .trade-info';

/** Move the long text of an open information window by one page. */
export function turnTextPage(modal, down) {
  for (const pane of modal.querySelectorAll(TEXT_PANES)) {
    pane.scrollTop += pane.clientHeight * (down ? 1 : -1);
  }
}

/**
 * BN's keys for the text of a recipe or of a construction. Only this page
 * knows how many lines fit, so it moves the text itself. A construction with
 * another stage still asks the server for that stage.
 */
export function scrollSheetText(modal, snapshot, command) {
  const key = command?.cmd === 'key' ? command.key : command?.cmd === 'press' ? command.key?.char : null;
  const down = key === 'd' || key === '}';
  if (!down && key !== 'a' && key !== '{' || snapshot?.editing) return false;
  const build = snapshot?.mode === 'homestead' && snapshot.construction;
  const stage = build?.details;
  if (build ? !stage || build.placing || (down ? stage.stage < stage.stages : stage.stage > 1)
    : snapshot?.mode !== 'crafting' || !snapshot.recipes) return false;
  turnTextPage(modal, down);
  return true;
}

/** Keep the place in the text while the same entry is drawn again. */
function keepTextPlace(modal, entry) {
  const name = JSON.stringify(entry);
  const tops = modal.dataset.entry === name
    ? [...modal.querySelectorAll(TEXT_PANES)].map(pane => pane.scrollTop) : [];
  modal.dataset.entry = name;
  return () => {
    if (!tops.length) return false;
    for (const [i, pane] of [...modal.querySelectorAll(TEXT_PANES)].entries()) pane.scrollTop = tops[i] ?? 0;
    return true;
  };
}

function renderRecipeSheet(modal, snapshot, role, lang, handlers) {
  const sheet = snapshot.recipes;
  const info = sheet.details;
  const canMutate = canSendCommand(role);
  const browsing = !snapshot.editing && !sheet.result;
  const title = (ko, en) => tr(lang, ko, en);
  const key = key => ({ cmd: 'key', key });
  const pick = (style, text, command, enabled = true) => {
    const button = el('button', style, text);
    button.type = 'button';
    button.disabled = !canMutate || !enabled || !command;
    button.addEventListener('click', () => {
      if (!button.disabled) handlers.onCommand(command);
    });
    return button;
  };
  const oldInput = matchingEditor(modal.querySelector('.recipe-search'), sheet);
  const helpTop = modal.querySelector('.recipe-filter-help')?.scrollTop ?? 0;
  if (canMutate && snapshot.editing && composingDraft(oldInput, snapshot)) return;
  const retainDraft = oldInput && document.activeElement === oldInput;
  const restore = keepTextPlace(modal, ['recipe', sheet.result, sheet.batch || sheet.selected, info?.name, info?.detail]);
  modal.hidden = false;
  modal.textContent = '';
  const tabs = sheet.tabs.slice(0, 64);
  const subs = sheet.subcategories.slice(0, 64);
  const sub = subs.find(tab => tab.active)?.label;
  const header = el('div', 'modal-header recipe-header');
  const heading = sheet.result ? title('제작 결과', 'Recipe result')
    : sheet.batch ? title('수량 선택', 'Select quantity') : title('제작', 'CRAFTING');
  header.appendChild(el('div', 'modal-title', heading +
    (sheet.show_all ? '  ·  ' + title('미습득 포함', 'Include unknown') : '')));
  if (!sheet.result && !snapshot.editing) {
    header.appendChild(pick('legend-btn recipe-filter', '[f] ' + title('필터', 'Filter'), key('/')));
  }
  if (info?.pace) header.appendChild(el('span', 'pace pace-' + info.pace[1], info.pace[0]));
  if (!sheet.result && !snapshot.editing) {
    const n = sheet.hidden;
    header.appendChild(el('span', 'recipe-hidden ' + (n ? 'bn-fg-red' : 'bn-fg-green'), n
      ? title(`* 숨긴 제작법 ${n}개 - 카테고리 내 제작법 ${sheet.total}개 *`,
        `* ${n} hidden recipe${n > 1 ? 's' : ''} - ${sheet.total} in category *`)
      : title(`* 숨긴 제작법 없음 - 카테고리에 제작법 ${sheet.total} 개 *`,
        `* No hidden recipe - ${sheet.total} in category *`)));
  }
  header.appendChild(el('span', 'modal-meta',
    (info ? sheet.selected + 1 : 0) + '/' + sheet.total));
  modal.appendChild(header);

  const strip = (className, label, items) => {
    const bar = el('div', 'recipe-tabs ' + className);
    bar.setAttribute('role', 'group');
    bar.setAttribute('aria-label', label);
    let active;
    for (const tab of items) {
      const button = pick('recipe-tab', tab.label, tab.pick, browsing && !sheet.batch);
      button.setAttribute('aria-pressed', String(tab.active));
      if (tab.unread) button.appendChild(el('span', 'recipe-new', '⁺'));
      if (tab.active) active = button;
      bar.appendChild(button);
    }
    modal.appendChild(bar);
    active?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  };
  if (!sheet.result && !sheet.batch) {
    strip('recipe-categories', title('제작 분류', 'Recipe categories'), tabs);
    if (!sheet.filter && !snapshot.editing) {
      strip('recipe-subcategories', title('하위 분류', 'Recipe subcategories'), subs);
    }
  }
  if (snapshot.editing) {
    const row = el('div', 'edit-form');
    const input = el('input', 'edit-input recipe-search');
    input.type = 'text';
    input.maxLength = 64;
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.disabled = !canMutate;
    input.value = retainDraft ? oldInput.value : sheet.filter;
    labelControl(input, title('제작법 검색', 'Filter recipes'));
    const counter = el('span', 'edit-count mono');
    const apply = el('button', 'control-btn btn-accent', title('적용', 'Apply'));
    apply.type = 'button';
    bindEditor(input, apply, snapshot, sheet, handlers, counter);
    row.appendChild(el('span', 'edit-label', title('필터', 'Filter')));
    row.appendChild(input);
    row.appendChild(counter);
    row.appendChild(apply);
    modal.appendChild(row);
    if (sheet.filter_help?.length) {
      const help = el('div', 'recipe-hint recipe-filter-help bn-fg-gray');
      help.id = 'recipe-filter-help';
      help.tabIndex = 0;
      input.setAttribute('aria-describedby', help.id);
      for (const line of sheet.filter_help) help.appendChild(el('div', '', line));
      modal.appendChild(help);
      help.scrollTop = helpTop;
    }
    if (canMutate && !snapshot.question) queueMicrotask(() => input.focus?.());
  } else if (!sheet.result && sheet.filter) {
    modal.appendChild(el('div', 'recipe-hint bn-fg-lcyan', title('필터', 'Filter') + ' · ' + sheet.filter));
  }

  const split = el('div', 'list-split-body recipe-split' + (sheet.result ? ' recipe-result' : ''));
  const rows = el('div', 'list-scroll-wrap recipe-list');
  const detail = el('div', 'list-detail-pane recipe-detail');
  let current;
  let target;
  if (!sheet.result) {
    for (const row of sheet.rows.slice(0, 51)) {
      const selected = row.index === sheet.selected;
      const button = pick('screen-row' + (selected ? ' selected' : ''), undefined, row.pick, browsing);
      button.setAttribute('aria-current', String(selected));
      if (!sheet.batch) button.appendChild(el('span', 'recipe-index', String(row.index + 1)));
      button.appendChild(el('span', row.ready ? 'recipe-ready' : 'recipe-lacking', (row.favorite ? '★ ' : '') + row.label));
      if (row.unread) button.appendChild(el('span', 'recipe-new', title('신규!', 'NEW!')));
      rows.appendChild(button);
      if (selected) current = button;
    }
    if (!info && sheet.personal && !snapshot.editing) {
      rows.appendChild(el('div', 'detail-pane-title bn-fg-lcyan', title('분류별 제작법', 'Browse recipes by category')));
      for (const tab of tabs.filter(tab => tab.count > 0)) {
        const button = pick('screen-row recipe-category-link', undefined, tab.pick);
        button.appendChild(el('span', '', tab.label));
        button.appendChild(el('span', 'bn-fg-lcyan', String(tab.count)));
        rows.appendChild(button);
      }
      detail.appendChild(el('div', 'detail-pane-title bn-fg-yellow', sub));
      detail.appendChild(el('div', 'list-detail', title(
        '현재 목록이 비어 있습니다. 분류를 선택하거나 [f]로 제작법을 검색하세요.',
        'This list is empty. Choose a category or press [f] to find a recipe.')));
      detail.appendChild(el('div', 'list-detail', title(
        '[*] 즐겨찾기 전환   [s] 숨김 전환',
        '[*] Toggle favorite   [s] Hide or show a recipe')));
      detail.appendChild(el('div', 'list-detail', title(
        '[Tab] 다음 분류   [← →] 하위 분류',
        '[Tab] Next category   [← →] Subcategory')));
    } else if (!info) {
      rows.appendChild(el('div', 'list-empty muted', title('일치하는 제작법이 없습니다.', 'No matching recipes.')));
    }
    split.appendChild(rows);
  }
  if (info) {
    const needs = el('div', 'recipe-needs');
    needs.appendChild(el('div', 'detail-pane-title bn-fg-yellow', info.name + '  ×' + info.amount));
    for (const [index, parts] of info.requirements.slice(0, 256).entries()) {
      const line = textLine(parts);
      needs.appendChild(line);
      if (!sheet.result && info.detail && info.detail === index) target = line;
    }
    needs.appendChild(el('div', 'recipe-verdict ' + (info.problem ? 'bn-fg-lred' : 'bn-fg-lgreen'),
      info.problem || title('제작 가능', 'Ready to craft')));
    if (!sheet.result) {
      needs.appendChild(pick('recipe-start', '[Enter] ' + title('제작', 'Craft'),
        { cmd: 'press', key: 'enter' }, browsing && !info.problem));
    }
    const product = el('div', 'recipe-product');
    product.appendChild(el('div', 'recipe-product-name', info.name));
    if (info.size) product.appendChild(el('div', 'bn-fg-lcyan', info.size));
    if (info.description) product.appendChild(el('div', 'recipe-description', info.description));
    detail.appendChild(needs);
    detail.appendChild(product);
  }
  split.appendChild(detail);
  modal.appendChild(split);
  current?.scrollIntoView?.({ block: 'nearest' });
  if (!restore()) target?.scrollIntoView?.({ block: 'start' });

  const visible = item => {
    if (snapshot.editing) return false;
    if (sheet.result) return item.key === 'e';
    if (item.key === '=') return Boolean(sheet.filter);
    if (item.key === 'u') return true;
    if (!info) return false;
    return ['b', 'e', '*', '!', 'v', 'V', 'U', 'a', 'd', 'j', 'k'].includes(item.key);
  };
  modal.appendChild(menuLegend({
    ...snapshot,
    navigation: (snapshot.navigation ?? []).filter(visible),
    actions: (snapshot.actions ?? []).filter(visible),
  }, canMutate, lang, handlers));
}

// BN's picker has item columns and a separate action menu. The web view
// keeps the selected physical copy visible while those actions have focus.
// BN `item::durability_indicator`, from intact to nearly destroyed.
const WEAR_MARKS = [['||', 'green'], ['|\\', 'lgreen'], ['|.', 'yellow'], ['\\.', 'lred'], ['..', 'red']];

/** Lists whose figures tell what the choice will do. */
const NOTED = new Set(['apply', 'read', 'disassemble']);

/** BN's sign before a thing that lies with a bag, in the colour that says
 * whether the bag takes it along. */
const TIES = { whole: 'lblue', part: 'yellow', loose: 'dgray' };
const tieSign = tie => el('span', 'pickup-tie bn-fg-' + TIES[tie], '\\');

/** An inventory row as BN writes it: letter, condition, name and figures. */
function inventoryName(row, mark, figures) {
  const line = el('span', 'inventory-bn');
  const name = el('span', 'inventory-bn-name');
  name.appendChild(el('span', 'inventory-bn-letter', row.selection?.hotkey || row.letter || ' '));
  if (TIES[row.selection?.tie]) name.appendChild(tieSign(row.selection.tie));
  if (mark) {
    const color = row.selection?.hotkey ? '' : mark === '-' ? ' bn-fg-dgray' : ' bn-fg-lgreen';
    name.appendChild(el('span', 'inventory-bn-mark' + color, mark + ' '));
  }
  if (row.foreign) name.appendChild(el('span', 'bn-fg-lred', '! '));
  const wear = WEAR_MARKS[row.wear];
  if (wear) name.appendChild(el('span', 'bn-fg-' + wear[1], wear[0] + ' '));
  const count = /^×(\d+)$/.exec(row.quantity);
  // Only a pickup row, which has a hotkey, does not carry its copies in the name.
  const units = Number(count ? count[1] : row.selection?.hotkey ? row.selection.units : 1);
  name.appendChild(el('span', '', (units > 1 ? units + ' ' : '') + row.name));
  if (!count && row.quantity) name.appendChild(el('span', 'bn-fg-green', ' (' + row.quantity + ')'));
  if (row.favorite) name.appendChild(el('span', 'bn-fg-white', ' *'));
  line.appendChild(name);
  // BN leaves only the name of a refused item, and the reason in red.
  if (row.denial) line.appendChild(el('span', 'inventory-denial', row.denial));
  else for (const { i } of figures) line.appendChild(el('span', 'inventory-figure', row.figures?.[i] ?? ''));
  return line;
}

/** The first line of `pick_up_from_items`: the load with all marked items. */
function pickupHead(load, lang) {
  const line = el('div', 'pickup-head');
  const carry = formatCarryPair(load);
  if (!carry) return line;
  const pair = (text, over) => {
    const [now, room] = text.split('/');
    line.appendChild(el('span', over ? 'bn-fg-red' : 'bn-fg-white', now));
    line.appendChild(el('span', '', '/' + room));
  };
  line.appendChild(el('span', '', tr(lang, '집기 무게 ', 'PICK Wgt ')));
  pair(carry.wText, load.weight_mg > load.capacity_mg);
  line.appendChild(el('span', '', tr(lang, ' 부피 ', '  Vol ')));
  pair(carry.vText, load.volume_ml > load.storage_ml);
  return line;
}

/// Keep the draft local until Apply. The two buttons work without a soft
/// keyboard, and the field also accepts a large count in one edit.
function pickupAmountDialog(modal, snapshot, row, t, handlers) {
  const { marked, units } = row.selection;
  const title = t('수량', 'Quantity') + ' · ' + row.name;
  if (modal.querySelector('.pickup-amount')?.open) return;
  const dialog = el('dialog', 'pickup-amount');
  dialog.setAttribute('aria-label', title);
  dialog.appendChild(el('h2', 'dialog-title', title));
  const fields = el('div', 'edit-form');
  const button = (box, cls, label) => {
    const control = el('button', 'control-btn pickup-' + cls, label);
    control.type = 'button';
    box.appendChild(control);
    return control;
  };
  const less = button(fields, 'less', '−');
  labelControl(less, t('수량 줄이기', 'Decrease quantity'));
  const input = el('input', 'edit-input pickup-count');
  input.type = 'text';
  input.inputMode = 'numeric';
  input.autocomplete = 'off';
  input.value = String(snapshot.inventory.pickup.quantity || marked || 1);
  labelControl(input, title + ' (1–' + units + ')');
  fields.appendChild(input);
  fields.appendChild(el('span', 'edit-count', '/ ' + units));
  const more = button(fields, 'more', '+');
  labelControl(more, t('수량 늘리기', 'Increase quantity'));
  dialog.appendChild(fields);
  const actions = el('div', 'dialog-actions');
  const cancel = button(actions, 'cancel', t('취소', 'Cancel'));
  cancel.autofocus = true;
  const apply = button(actions, 'apply', t('적용', 'Apply'));
  dialog.appendChild(actions);
  const validate = () => {
    const n = Number(input.value);
    const invalid = !/^\d{1,10}$/.test(input.value) || n < 1 || n > units;
    input.setAttribute('aria-invalid', String(invalid));
    less.disabled = invalid || n === 1;
    more.disabled = invalid || n === units;
    apply.disabled = invalid;
  };
  const adjust = delta => {
    input.value = String(Number(input.value) + delta);
    validate();
  };
  const submit = () => {
    if (!dialog.open || !modal.contains(dialog) || input.disabled) return;
    validate();
    if (apply.disabled) return;
    const n = Number(input.value);
    if (n === marked && !snapshot.inventory.pickup.quantity) return dialog.close();
    if (handlers.onCommand({ cmd: 'action', id: 'pickup/quantity/' + row.id + '/' + n }) === false) return;
    dialog.setAttribute('aria-busy', 'true');
    for (const control of [input, apply, cancel, less, more]) control.disabled = true;
  };
  less.addEventListener('click', () => adjust(-1));
  more.addEventListener('click', () => adjust(1));
  input.addEventListener('focus', () => input.select());
  input.addEventListener('input', validate);
  cancel.addEventListener('click', () => dialog.close());
  apply.addEventListener('click', submit);
  dialog.addEventListener('close', () => dialog.remove());
  dialog.addEventListener('cancel', event => { if (input.disabled) event.preventDefault(); });
  dialog.addEventListener('keydown', event => {
    event.stopPropagation();
    if (event.key !== 'Enter' || event.target !== input || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (!event.repeat) submit();
  });
  validate();
  modal.appendChild(dialog);
  dialog.showModal();
}

/** Its two lines of keys, and a third one for a mouse and a typed number. */
function pickupKeys(pickup, filter, lang, pick, command, amountButton) {
  const t = (ko, en) => tr(lang, ko, en);
  const box = el('div', 'pickup-keys');
  const pending = pickup.prefix != null ? '`' + pickup.prefix : pickup.quantity || '';
  for (const [name, label, action] of [
    ['h', t('해제', 'Unmark'), command('h')], ['/', filter || t('필터', 'Filter'), command('/')], ['l', t('표시', 'Mark'), command('l')],
    ['BACKTAB', t('이전', 'Prev'), command('[')], [',', t('전부', 'All'), command(',')], ['TAB', t('다음', 'Next'), command(']')],
    ['ESC', t('취소', 'Cancel'), { cmd: 'back' }], ['', pending && pending + '_', null],
    ['RETURN', t('줍기', 'Pick up') + ' (' + pickup.marked + ')', command('.')],
  ]) {
    const text = name ? '[' + name + '] ' + label : label;
    box.appendChild(action ? pick('pickup-key', text, action) : amountButton(text, 'bn-fg-yellow'));
  }
  return box;
}

/** The last column of BN's multiselectors: what was chosen, and how much. */
function chosenColumn(chosen) {
  const box = el('div', 'inventory-source-column inventory-chosen');
  box.appendChild(el('div', 'inventory-heading', chosen.title));
  for (const row of chosen.rows.slice(0, 200)) {
    const color = row.source === 'wielded' ? ' bn-fg-lblue' : row.source === 'worn' ? ' bn-fg-cyan' : '';
    box.appendChild(el('div', 'inventory-chosen-row' + color, (row.automatic ? '\\ ' : '') + row.name));
  }
  return box;
}

/**
 * BN `inventory_selector::rearrange_columns`: columns that do not fit beside
 * each other go below each other, from the last one, so the keys still move
 * through the rows as they stand. What was chosen makes room next. A single
 * column that is still too wide shortens its names, never its numbers.
 */
export function fitInventoryColumns(list) {
  const wide = () => list.scrollWidth > list.clientWidth;
  const columns = [...list.querySelectorAll('.inventory-source-column:not(.inventory-chosen)')];
  while (columns.length > 1 && wide()) {
    const last = columns.pop();
    columns.at(-1).append(...last.childNodes);
    last.remove();
  }
  if (!wide()) return;
  list.querySelector('.inventory-chosen')?.remove();
  if (wide()) list.classList.add('is-tight');
}

/** Two items as BN draws them, each in one half of the screen. */
function renderComparedItems(modal, items, lang, handlers) {
  const scrolled = [...(modal.querySelectorAll?.('.compared-item') ?? [])].map(box => box.scrollTop);
  modal.textContent = '';
  modal.hidden = false;
  modal.dataset.frame = 'compared';
  const root = el('div', 'compared-items');
  const boxes = items.slice(0, 2).map(item => {
    const box = el('div', 'compared-item');
    box.appendChild(el('div', 'compared-name', item.name));
    if (item.kind) box.appendChild(el('div', '', item.kind));
    if (item.description) box.appendChild(el('div', 'compared-text', item.description));
    for (const line of item.lines.slice(0, 16)) box.appendChild(el('div', '', line));
    for (const figure of item.figures.slice(0, 80)) {
      const line = el('div', 'compared-figure');
      line.appendChild(el('span', '', figure.name + ': '));
      line.appendChild(el('span', { better: 'bn-fg-lgreen', worse: 'bn-fg-lred', equal: 'bn-fg-gray' }[figure.verdict] ??
        'bn-fg-yellow', figure.value));
      box.appendChild(line);
    }
    root.appendChild(box);
    return box;
  });
  modal.appendChild(root);
  const back = el('button', 'compared-back', '[Esc] ' + tr(lang, '뒤로', 'Back'));
  back.type = 'button';
  back.addEventListener('click', () => handlers.onCommand({ cmd: 'back' }));
  modal.appendChild(back);
  boxes.forEach((box, i) => { box.scrollTop = scrolled[i] ?? 0; });
}

/** What BN says in place of a list with no items (`inv_internal`). */
function emptyItems(action, lang) {
  const text = {
    inventory: ['가진 물건이 없습니다.', 'Your inventory is empty.'],
    wear: ['입을 것이 없습니다.', 'You have nothing to wear.'],
    take_off: ['입고 있는 물건이 없습니다.', "You're not wearing anything."],
    eat: ['섭취할 수 있는 것이 없습니다.', 'You have nothing to consume.'],
    read: ['읽을 것이 없습니다.', 'You have nothing to read.'],
    wield: ['손에 들 물건이 없습니다.', 'You have nothing to wield.'],
    drop: ['버릴만한 것이 없습니다.', 'You have nothing to drop.'],
    drop_adj: ['버릴만한 것이 없습니다.', 'You have nothing to drop.'],
    throw: ['던질 것이 없습니다.', "You don't have any items to throw."],
    apply: ['사용할 수 있는 물건이 없습니다.', "You don't have any items you can use."],
    reload_item: ['장전할 것이 없습니다.', 'You have nothing to reload.'],
    unload: ['회수할만한 것이 없습니다.', 'You have nothing to unload.'],
    compare: ['비교할만한 것이 없습니다.', 'There are no items to compare.'],
    disassemble: ['분해할 수 있는 물건이 없습니다.', "You don't have any items you could disassemble."],
  }[action] ?? ['가진 물건이 없습니다.', 'Your inventory is empty.'];
  return tr(lang, ...text);
}

function renderInventorySheet(modal, snapshot, lang, handlers) {
  const sheet = snapshot.inventory;
  if (noItemsToShow(snapshot)) {
    modal.textContent = '';
    modal.dataset.frame = 'popup';
    modal.hidden = false;
    const button = el('button', 'bn-popup', emptyItems(snapshot.item_action, lang));
    button.type = 'button';
    button.addEventListener('click', () => handlers.onCommand({ cmd: 'back' }));
    modal.appendChild(button);
    return;
  }
  if (sheet.compared) return renderComparedItems(modal, sheet.compared, lang, handlers);
  delete modal.dataset.frame;
  const info = sheet.details;
  const pickup = sheet.pickup;
  const picking = pickup && pickup.cargo == null && !pickup.overflow;
  if (picking) modal.dataset.frame = 'pickup';
  if (snapshot.item_action === 'inventory_item') modal.dataset.frame = 'item';
  // The choice of an action must not move the information back to its start.
  const oldInfo = modal.querySelector('.is-details .inventory-detail');
  const oldItem = oldInfo?.dataset.item;
  const read = oldInfo?.scrollTop;
  const chosen = sheet.chosen;
  const pickupKey = key => ({ cmd: 'action', id: 'pickup/key/' + key });
  const detail = snapshot.item_action === 'inventory_item';
  const editing = snapshot.editing;
  const oldInput = matchingEditor(modal.querySelector('.inventory-search'), sheet);
  if (editing && composingDraft(oldInput, snapshot)) return;
  const keepDraft = oldInput && oldInput === document.activeElement;
  const t = (ko, en) => tr(lang, ko, en);
  const actions = snapshot.actions ?? [];
  const key = key => ({ cmd: 'key', key });
  const press = key => ({ cmd: 'press', key });
  const pick = (className, text, command) => {
    const button = el('button', className, text);
    button.type = 'button';
    button.disabled = !command;
    button.addEventListener('click', () => {
      if (!button.disabled) handlers.onCommand(command);
    });
    return button;
  };
  const shortcut = (name, label, command, cls = 'inventory-tool') => {
    const button = pick(cls, undefined, command);
    button.appendChild(el('span', 'inventory-key', '[' + name + ']'));
    button.appendChild(el('span', '', label));
    return button;
  };
  const amountButton = (text, cls = 'inventory-tool pickup-quantity') => {
    const row = sheet.rows[sheet.selected - sheet.offset];
    const button = el('button', cls, text || t('수량', 'Quantity'));
    button.type = 'button';
    button.disabled = pickup.prefix != null || sheet.selected == null || !row?.pick || (row.selection?.units ?? 0) < 2;
    if (!button.disabled) button.title = t('숫자로 수량 지정', 'Type a quantity') + ' · ' + row.name;
    button.setAttribute('aria-haspopup', 'dialog');
    button.addEventListener('click', () => {
      if (!button.disabled && modal.contains(button)) pickupAmountDialog(modal, snapshot, row, t, handlers);
    });
    return button;
  };
  const location = source => ({
    bag: t('소지', 'Carried'), ground: pickup ? t('지면', 'Ground') : t('근처', 'Nearby'),
    cargo: t('화물', 'Cargo'),
    wielded: t('손에 들고 있음', 'Wielded'), worn: t('착용 장비', 'Worn equipment'),
  })[source] ?? t('기타', 'Other');
  const weight = row => {
    const grams = Number(row.weight_mg) / 1000;
    return grams >= 1000 ? +(grams / 1000).toFixed(2) + ' kg' : +grams.toFixed(1) + ' g';
  };
  const volume = row => row.volume_ml >= 1000 ? +(row.volume_ml / 1000).toFixed(2) + ' L' : row.volume_ml + ' ml';

  modal.hidden = false;
  modal.textContent = '';
  const root = el('div', 'inventory-sheet' + (detail ? ' is-details' : pickup ? ' is-pickup' : chosen ? ' is-multi' : ''));
  const header = el('div', 'inventory-header');
  const title = el('div', 'inventory-title', sheet.title);
  if (!pickup || picking) {
    title.appendChild(el('span', 'inventory-position',
      ' ' + (sheet.selected == null ? 0 : sheet.selected + 1) + '/' + sheet.total));
  }
  header.appendChild(title);
  const carry = formatCarryPair(pickup?.load ?? chosen?.load ?? snapshot.hud?.carry);
  if (carry) {
    // BN `inv_internal` hides the load where the choice does not change it.
    if (!pickup && !['inventory', 'drop', 'drop_adj', 'compare'].includes(snapshot.item_action)) root.className += ' is-pick';
    const load = el('div', 'inventory-capacity');
    load.appendChild(el('span', carry.wCls, t('무게 (kg): ', 'Weight (kg): ') + carry.wText));
    load.appendChild(el('span', carry.vCls, t('부피 (L): ', 'Volume (L): ') + carry.vText));
    header.appendChild(load);
  }
  if (!pickup?.overflow) header.appendChild(shortcut('Esc', t('뒤로', 'Back'), { cmd: 'back' }, 'inventory-back'));
  if (picking) root.appendChild(pickupHead(pickup.load, lang));
  root.appendChild(header);
  if (snapshot.item_action === 'inventory') {
    const letters = sheet.rows.filter(row => row.letter).length;
    header.appendChild(el('div', 'inventory-hint',
      t('물품 단축키 배정: ', 'Item hotkeys assigned: ') + letters + '/72'));
  }

  if (chosen) header.appendChild(el('div', 'inventory-hint', chosen.hint));

  // `get_consume_needs_hint`
  const needs = snapshot.item_action === 'eat' && snapshot.hud?.needs_status;
  if (needs) {
    const pain = painLabel(snapshot.hud.pain ?? 0, lang);
    const line = el('div', 'inventory-hint inventory-needs');
    [
      [t('허기 :', 'Food :'), needs.hunger?.text, bnColorClass(needs.hunger?.color)],
      [t('갈증 :', 'Drink:'), needs.thirst?.text, bnColorClass(needs.thirst?.color)],
      [t('고통 :', 'Pain :'), pain.text, pain.cls],
      [t('피로 :', 'Rest :'), needs.fatigue?.text, bnColorClass(needs.fatigue?.color)],
    ].forEach(([label, value, cls], i) => {
      line.appendChild(el('span', '', (i ? ' │ ' : '') + label + ' '));
      line.appendChild(el('span', cls, value ?? ''));
    });
    header.appendChild(line);
  }

  const refused = snapshot.status?.refused;
  const notice = prepareScreenModal(snapshot, lang).noticeSpans;
  if (refused || notice) {
    const message = el('div', 'inventory-notice');
    message.setAttribute('role', 'status');
    if (refused) message.textContent = refusalText(refused, lang);
    else message.appendChild(renderSpans(notice, snapshot.hud?.approx_clock && !snapshot.hud?.clock));
    root.appendChild(message);
  }

  if (pickup?.overflow) {
    const choices = el('div', 'pickup-sources');
    choices.appendChild(el('div', 'bn-fg-yellow', pickup.overflow));
    // BN `uilist` shows an answer that is not possible in dark grey.
    for (const answer of pickup.answers ?? []) {
      const action = answer.enabled && actions.find(item => item.key === answer.key);
      const choice = shortcut(answer.key, answer.label, action?.pick, 'inventory-action');
      if (answer.moves) choice.appendChild(el('span', 'pickup-moves', answer.moves));
      choices.appendChild(choice);
    }
    choices.appendChild(shortcut('Esc', t('줍기 취소', 'Cancel pickup'), { cmd: 'back' }, 'inventory-tool pickup-cancel'));
    root.appendChild(choices);
    modal.appendChild(root);
    return;
  }

  if (pickup?.cargo != null) {
    const choices = el('div', 'pickup-sources');
    choices.appendChild(el('div', 'bn-fg-yellow', t('어디에서 주우시겠습니까?', 'Pick up from where?')));
    for (const [key, label] of [['1', location('cargo')], ['2', location('ground')]]) {
      const option = shortcut(key, label, pickupKey(key), 'inventory-action');
      option.setAttribute('aria-current', String(pickup.cargo === (key === '1')));
      choices.appendChild(option);
    }
    root.appendChild(choices);
    modal.appendChild(root);
    return;
  }

  if (editing) {
    const bar = el('div', 'inventory-tools');
    const input = el('input', 'edit-input inventory-search');
    input.type = 'text';
    input.maxLength = 64;
    input.autocomplete = 'off';
    input.spellcheck = false;
    input.value = keepDraft ? oldInput.value : sheet.filter;
    input.placeholder = t('이름, ID, c:분류, m:재료', 'Name, ID, c:category, m:material');
    labelControl(input, t('물품 검색', 'Filter items'));
    const apply = el('button', 'inventory-tool', t('적용', 'Apply'));
    apply.type = 'button';
    bindEditor(input, apply, snapshot, sheet, handlers);
    bar.appendChild(el('span', 'bn-fg-yellow', t('필터', 'Filter')));
    bar.appendChild(input);
    bar.appendChild(apply);
    root.appendChild(bar);
    if (!snapshot.question) queueMicrotask(() => input.focus());
  } else if (pickup) {
    const bar = el('div', 'inventory-tools');
    bar.appendChild(shortcut('/', t('필터', 'Filter'), pickupKey('/')));
    bar.appendChild(shortcut(',', t('전체 선택·해제', 'All / none'), pickupKey(',')));
    bar.appendChild(shortcut('←', t('해제', 'Deselect'), pickupKey('h')));
    bar.appendChild(shortcut('→', t('선택', 'Select'), pickupKey('l')));
    if (sheet.filter) bar.appendChild(el('div', 'inventory-filter', sheet.filter));
    const pending = pickup.prefix != null ? '`' + pickup.prefix : pickup.quantity || '';
    const amount = amountButton(pending ? t('입력 ', 'Input ') + pending + '_' : '');
    amount.setAttribute('aria-live', 'polite');
    bar.appendChild(amount);
    root.appendChild(bar);
  } else if (!detail) {
    const bar = el('div', 'inventory-tools');
    const sort = { id: 'ID', name: t('이름', 'Name'), weight: t('무게', 'Weight'), volume: t('부피', 'Volume') };
    bar.appendChild(shortcut('/', t('필터', 'Filter'), key('/')));
    bar.appendChild(shortcut('t', t('정렬 ', 'Sort ') + sort[sheet.order], key('t')));
    const category = shortcut('Tab', sheet.by_category ? t('분류별 이동', 'Category mode') :
      t('분류', 'Category'), key('\t'));
    category.setAttribute('aria-pressed', String(sheet.by_category));
    bar.appendChild(category);
    if (chosen) {
      const confirm = actions.find(item => item.key === '.');
      if (confirm) bar.appendChild(shortcut('Enter', confirm.label + ' (' + chosen.rows.length + ')', confirm.pick));
      bar.appendChild(shortcut('→', t('고르기', 'Mark'), press('right')));
      if (chosen.load) bar.appendChild(shortcut(',', t('전부', 'All'), key(',')));
      const amount = el('div', 'pickup-quantity', chosen.quantity == null ? '' : t('수량 ', 'Count ') + chosen.quantity + '_');
      amount.setAttribute('aria-live', 'polite');
      bar.appendChild(amount);
    }
    if (sheet.filter) bar.appendChild(el('div', 'inventory-filter', sheet.filter));
    root.appendChild(bar);
  }

  const area = el('div', 'inventory-workspace');
  const list = el('div', 'inventory-list');
  // BN gives the bag, the worn gear and the squares nearby one column each.
  // The wrappers have no box of their own where there is no room for that.
  const columns = new Map();
  const column = source => {
    const side = pickup ? '' : source === 'wielded' ? 'worn' : source;
    if (!columns.has(side)) {
      const box = el('div', 'inventory-source-column');
      columns.set(side, box);
      list.appendChild(box);
    }
    return columns.get(side);
  };
  const figures = (sheet.columns ?? []).map((name, i) => ({ name, i }))
    .filter(({ i }) => sheet.rows.some(row => row.figures?.[i]));
  let heading;
  const labels = el('div', 'inventory-columns inventory-labels');
  for (const label of [pickup ? t('단축키', 'Key') : '#', t('물품', 'Item'), t('수량', 'Qty'), t('무게', 'Weight'), t('부피', 'Volume')]) {
    labels.appendChild(el('span', '', label));
  }
  list.appendChild(labels);
  let selected;
  let current;
  let group;
  // Keep the order sent by the server. Reordering in the DOM would make
  // arrow keys, page boundaries and click targets disagree.
  for (const [i, row] of sheet.rows.slice(0, 34).entries()) {
    const active = i + sheet.offset === sheet.selected;
    const section = pickup ? row.category : location(row.source) + ((sheet.by_category && row.source === 'bag') || row.source === 'ground'
      ? '  ·  ' + row.category : '');
    if (group !== section) {
      group = section;
      column(row.source).appendChild(el('div', 'inventory-section', group));
    }
    const place = pickup || row.source === 'bag' ? row.category
      : row.source === 'worn' ? t('장비 물품', 'ITEMS WORN')
      : row.source === 'wielded' ? t('장비 무기', 'WEAPON HELD') : row.category;
    if (heading !== row.source + place) {
      heading = row.source + place;
      const box = el('div', 'inventory-heading');
      box.appendChild(el('span', '', place));
      // Refused rows alone leave no figures to name.
      const told = sheet.rows.some(it => it.source === row.source && !it.denial);
      for (const { name } of figures) box.appendChild(el('span', 'inventory-figure', told ? name : ''));
      box.setAttribute('aria-hidden', 'true');
      column(row.source).appendChild(box);
    }
    const button = pick('inventory-columns inventory-row' + (active ? ' selected' : '') + (row.denial ? ' is-refused' : ''), undefined,
      editing ? null : row.pick);
    button.setAttribute('aria-current', String(active));
    const name = (row.favorite ? '★ ' : '') + (row.letter ? '[' + row.letter + '] ' : '') + row.name;
    const choice = row.selection;
    const mark = !choice?.marked ? '-' : choice.marked === choice.units ? '+' : '#';
    if (choice) button.setAttribute('aria-pressed', String(choice.marked > 0));
    // The row number follows the displayed order. The command keeps the physical id.
    const position = pickup ? choice?.hotkey : String(sheet.offset + i + 1);
    const values = [position, choice ? mark + ' ' + name : name,
      choice?.marked ? choice.marked + '/' + choice.units : row.quantity, weight(row), volume(row)];
    for (const value of values) button.appendChild(el('span', '', value));
    if (TIES[choice?.tie]) button.children[1].prepend(tieSign(choice.tie), ' ');
    // A narrow screen has no columns for the figures. They go below the name.
    const note = row.denial ?? (figures.length && NOTED.has(snapshot.item_action)
      ? figures.map(({ i }) => row.figures?.[i]).filter(Boolean).join(' · ') : '');
    if (note) button.children[1].appendChild(el('span', 'inventory-note', note));
    button.appendChild(inventoryName(row, choice && mark, figures));
    labelControl(button, section + ' · ' + values.join('  ') + (note ? '  ' + note : ''));
    column(row.source).appendChild(button);
    if (active) {
      selected = row;
      current = button;
    }
  }
  if (chosen) list.appendChild(chosenColumn(chosen));
  if (!sheet.rows.length) {
    list.appendChild(el('div', 'inventory-empty', t('표시할 물품이 없습니다.', 'No matching items.')));
  }
  area.appendChild(list);

  const inspector = el('div', pickup ? 'inventory-detail pickup-detail' : 'inventory-detail');
  let activeAction;
  if (selected && info) {
    inspector.appendChild(el('div', 'inventory-source', location(selected.source) + '  /  ' + selected.category));
    inspector.appendChild(el('div', 'inventory-name', selected.name));
    const count = info.count == null ? selected.quantity : '×' + info.count;
    inspector.appendChild(el('div', 'inventory-measures', [count, weight(selected), volume(selected)].join('   ·   ')));
    if (detail) {
      const choices = el('div', 'inventory-actions');
      for (const [i, action] of actions.slice(0, 32).entries()) {
        if (!isContextAction(action)) continue;
        const button = pick('inventory-action', undefined, action.pick);
        button.appendChild(el('span', 'inventory-key', action.key));
        // `hint_rating`: what the item allows now, what it may allow, and never.
        button.appendChild(el('span', { good: 'bn-fg-lgreen', iffy: 'bn-fg-lred', cant: 'bn-fg-gray' }[info.ratings?.[i]] ?? '',
          action.label));
        if (info.ratings?.[i] === 'cant') button.className += ' is-cant';
        button.setAttribute('aria-current', String(i === info.cursor));
        if (i === info.cursor) activeAction = button;
        choices.appendChild(button);
      }
      inspector.appendChild(choices);
    } else if (pickup && !editing) {
      inspector.appendChild(shortcut('w', t('들기', 'Wield'), pickupKey('w')));
      inspector.appendChild(shortcut('W', t('착용', 'Wear'), pickupKey('W')));
    } else if (!editing) {
      const confirm = actions.find(item => item.key === '.');
      if (confirm && !chosen) inspector.appendChild(shortcut('Enter', confirm.label, confirm.pick, 'inventory-primary'));
      if (snapshot.item_action === 'inventory') {
        for (const item of (sheet.shortcuts ?? []).slice(0, 3)) {
          inspector.appendChild(shortcut(item.key, item.label, item.pick, 'inventory-tool inventory-shortcut'));
        }
      }
    }
    for (const lines of info.sections.slice(0, 24)) {
      const section = el('div', 'inventory-stat');
      for (const line of lines.slice(0, 40)) section.appendChild(markedText(line, snapshot));
      inspector.appendChild(section);
    }
    if (info.notes.length) inspector.appendChild(el('div', 'inventory-stat', info.notes.slice(0, 16).join('\n')));
  } else {
    inspector.appendChild(el('div', 'inventory-empty', sheet.rows.length ?
      t('목록에서 물품을 선택하세요.', 'Choose an item from this list.') :
      t('검색어를 바꿔 보세요.', 'Try a different filter.')));
  }
  area.appendChild(inspector);
  if (pickup && !editing) root.appendChild(pickupKeys(pickup, sheet.filter, lang, pick, pickupKey, amountButton));
  root.appendChild(area);

  if (!editing) {
    const nav = el('div', 'inventory-nav');
    if (pickup) {
      nav.appendChild(shortcut('Enter', t('줍기', 'Pick up') + ' (' + pickup.marked + ')', pickupKey('.'), 'inventory-primary'));
      nav.appendChild(shortcut('↑', t('이전', 'Up'), pickupKey('k')));
      nav.appendChild(shortcut('↓', t('다음', 'Down'), pickupKey('j')));
      if (sheet.total > sheet.rows.length) {
        nav.appendChild(shortcut('Shift+Tab', t('페이지 올리기', 'Page up'), pickupKey('[')));
        nav.appendChild(shortcut('Tab', t('페이지 내리기', 'Page down'), pickupKey(']')));
      }
    } else {
      nav.appendChild(shortcut('↑', t('이전', 'Up'), press('up')));
      nav.appendChild(shortcut('↓', t('다음', 'Down'), press('down')));
    }
    if (detail) {
      const selectedAction = actions[info?.cursor];
      if (selectedAction) nav.appendChild(shortcut('Enter', selectedAction.label, selectedAction.pick));
    } else if (!pickup) {
      if (sheet.total > sheet.rows.length) {
        nav.appendChild(shortcut('PgUp', t('페이지 올리기', 'Page up'), press('page_up')));
        nav.appendChild(shortcut('PgDn', t('페이지 내리기', 'Page down'), press('page_down')));
      }
      for (const item of actions.filter(item => ["'", '*', '+', '-'].includes(item.key)).slice(0, 4)) {
        nav.appendChild(shortcut(item.key, item.label, item.pick));
      }
    }
    root.appendChild(nav);
  }
  modal.appendChild(root);
  if (!pickup && list.scrollWidth > list.clientWidth) fitInventoryColumns(list);
  current?.scrollIntoView?.({ block: 'nearest' });
  activeAction?.scrollIntoView?.({ block: 'nearest' });
  if (detail && selected) {
    inspector.dataset.item = selected.id;
    if (read && oldItem === String(selected.id)) inspector.scrollTop = read;
  }
}

// The terminal crops its construction details to the available line count.
// Web clients can scroll the projects and the full requirements independently.
function renderConstructionSheet(modal, snapshot, role, lang, handlers) {
  const sheet = snapshot.construction;
  const info = sheet.details;
  const canMutate = canSendCommand(role);
  const choosing = !snapshot.editing && !sheet.placing;
  const oldInput = matchingEditor(modal.querySelector('.construction-search'), sheet);
  if (canMutate && snapshot.editing && composingDraft(oldInput, snapshot)) return;
  const editingHere = oldInput && document.activeElement === oldInput;
  const title = (ko, en) => tr(lang, ko, en);
  const pick = (className, label, command, enabled = true) => {
    const button = el('button', className, label);
    button.type = 'button';
    button.disabled = !canMutate || !enabled || !command;
    button.addEventListener('click', () => {
      if (!button.disabled) handlers.onCommand(command);
    });
    return button;
  };
  const key = key => ({ cmd: 'key', key });
  const restore = keepTextPlace(modal, ['construction', sheet.selected, sheet.placing, info?.name, info?.detail]);
  modal.hidden = false;
  modal.textContent = '';
  const header = el('div', 'modal-header');
  const categories = sheet.tabs.slice(0, 13);
  const category = categories.find(tab => tab.active)?.label ?? title('검색 결과', 'Filter');
  const available = sheet.ready_only ? ' · ' + title('가능한 작업만', 'Available only') : '';
  header.appendChild(el('div', 'modal-title bn-fg-yellow',
    title('건설', 'CONSTRUCTION') + '  ‹ ' + category + ' ›' + available));
  if (info?.pace) header.appendChild(el('span', 'pace pace-' + info.pace[1], info.pace[0]));
  header.appendChild(el('span', 'modal-meta', (info ? sheet.selected + 1 : 0) + '/' + sheet.total));
  modal.appendChild(header);

  const tabs = el('div', 'construction-tabs');
  tabs.setAttribute('role', 'group');
  tabs.setAttribute('aria-label', title('건설 분류', 'Construction categories'));
  for (const tab of categories) {
    const button = pick('construction-tab', tab.label, tab.pick, choosing);
    button.setAttribute('aria-pressed', String(tab.active));
    tabs.appendChild(button);
  }
  modal.appendChild(tabs);
  tabs.querySelector('[aria-pressed=true]')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  if (sheet.active_job) {
    modal.appendChild(el('div', 'passage-box bn-fg-yellow',
      title('진행 중인 건설', 'Work in progress') + ' · ' + sheet.active_job));
  }

  if (snapshot.editing) {
    const row = el('div', 'edit-form');
    const input = el('input', 'edit-input construction-search');
    input.type = 'text';
    // HTML maxlength counts UTF-16 units. Validate the 100 Unicode scalars
    // separately so an astral character uses just one place in this filter.
    input.maxLength = MAX_EDIT_CHARS;
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.value = editingHere ? oldInput.value : sheet.filter;
    input.disabled = !canMutate;
    labelControl(input, title('건설 검색', 'Filter constructions'));
    const counter = el('span', 'edit-count mono');
    const apply = el('button', 'control-btn btn-accent', title('적용', 'Apply'));
    apply.type = 'button';
    bindEditor(input, apply, snapshot, sheet, handlers, counter);
    row.appendChild(el('span', 'edit-label', title('필터', 'Filter')));
    row.appendChild(input);
    row.appendChild(counter);
    row.appendChild(apply);
    modal.appendChild(row);
    modal.appendChild(el('div', 'construction-hint bn-fg-gray', title(
      'c:재료  t:도구  Q:기능  p:주 기술  s:기술  d:설명',
      'c:component  t:tool  Q:quality  p:primary skill  s:skill  d:description')));
    // A hardware keyboard already edits the session's live filter. Tapping
    // the input also supports local drafts and IME composition on touchscreens.
    if (canMutate && (editingHere || globalThis.matchMedia?.('(pointer: coarse)').matches)) {
      queueMicrotask(() => input.focus());
    }
  } else if (sheet.filter) {
    modal.appendChild(el('div', 'construction-hint bn-fg-lcyan', title('필터', 'Filter') + ' · ' + sheet.filter));
  }

  const split = el('div', 'list-split-body construction-split');
  const rows = el('div', 'list-scroll-wrap construction-projects');
  let current;
  let target;
  for (const project of sheet.rows.slice(0, 51)) {
    const selected = project.index === sheet.selected;
    const button = pick('screen-row' + (selected ? ' selected' : ''), undefined, project.pick, choosing);
    button.setAttribute('aria-current', String(selected));
    button.appendChild(el('span', 'construction-number', String(project.index + 1)));
    button.appendChild(el('span', '', (project.favorite ? '★ ' : '') + project.label));
    rows.appendChild(button);
    if (selected) current = button;
  }
  if (!info) {
    rows.appendChild(el('div', 'muted list-empty', title('표시할 건설 작업이 없습니다.', 'No matching constructions.')));
  }
  split.appendChild(rows);

  const detail = el('div', 'list-detail-pane construction-detail');
  if (info) {
    detail.appendChild(el('div', 'detail-pane-title bn-fg-yellow', info.name));
    const category = el('div', 'construction-category', title('분류: ', 'Category: '));
    category.appendChild(el('span', 'xt-fg-5', info.category));
    detail.appendChild(category);
    if (info.problem) detail.appendChild(el('div', 'bn-fg-lred', info.problem));
    const projection = snapshot.overmap_mini?.kind === 'scenario' ? handlers.projection : 'square';
    const sites = info.directions.slice(0, 8).map(dir => {
      const digit = screenDirection(dir.key, projection);
      const arrow = digit === dir.key ? dir.arrow : { 1: '↙', 2: '↓', 3: '↘', 4: '←', 6: '→', 7: '↖', 8: '↑', 9: '↗' }[digit];
      return { dir, digit, arrow };
    });
    if (sheet.placing) {
      detail.appendChild(el('div', 'bn-fg-yellow', title('어디에 건설하시겠습니까?', 'Where to build?')));
      for (const { dir, digit, arrow } of sites) {
        const choice = snapshot.actions.find(row => row.key === dir.key);
        const label = [digit, arrow, dir.label, '·', dir.target].join(' ');
        detail.appendChild(pick('construction-site', label, choice?.pick));
      }
    } else if (sites.length) {
      const arrows = sites.map(site => site.arrow).join(' ');
      detail.appendChild(pick('construction-site', '[Enter] ' + title('건설', 'Build') + '  ' + arrows,
        key('.'), choosing));
    }
    for (const [index, parts] of info.requirements.slice(0, 256).entries()) {
      const line = textLine(parts);
      detail.appendChild(line);
      if (info.detail && info.detail === index) target = line;
    }
  }
  split.appendChild(detail);
  modal.appendChild(split);
  current?.scrollIntoView?.({ block: 'nearest' });
  if (!restore()) target?.scrollIntoView?.({ block: 'start' });

  const visible = item => {
    if (!choosing || ['[', ']', '.'].includes(item.key)) return false;
    if (item.key === 'a') return info?.stage > 1;
    if (item.key === 'd') return info?.stage < info?.stages;
    if (item.key === 'r') return Boolean(sheet.filter);
    return info || !['*', 'j', 'k'].includes(item.key);
  };
  modal.appendChild(menuLegend({
    ...snapshot,
    navigation: (snapshot.navigation ?? []).filter(visible),
    actions: (snapshot.actions ?? []).filter(visible),
  }, canMutate, lang, handlers));
}

// Use a real input for IME and paste. Only an explicit submit syncs its
// final value with the open server editor. Escape keeps the old search.
function tradeFilter(snapshot, keepValue, lang, handlers) {
  const edit = snapshot.trade_edit;
  const row = el('div', 'edit-form');
  const input = el('input', 'edit-input trade-search');
  input.type = 'text';
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.value = keepValue ?? edit.text;
  input.placeholder = edit.label;
  labelControl(input, edit.label);
  const counter = el('span', 'edit-count mono');
  const apply = el('button', 'control-btn btn-accent', tr(lang, '필터', 'Filter'));
  apply.type = 'button';
  bindEditor(input, apply, snapshot, edit, handlers, counter);
  row.appendChild(input);
  row.appendChild(counter);
  row.appendChild(apply);
  queueMicrotask(() => input.focus());
  return row;
}

// Trading uses the same two cursors and filtered rows as the terminal.
// Only the server can change the offer. A tap merely focuses a good.
function renderTrade(modal, snapshot, lang, handlers, typed) {
  const sheet = snapshot.trade;
  const title = (ko, en) => tr(lang, ko, en);
  const actions = [...(snapshot.navigation ?? []), ...(snapshot.actions ?? [])];
  const button = (style, text, action) => {
    const btn = el('button', style, text);
    btn.type = 'button';
    btn.disabled = !action;
    btn.addEventListener('click', () => {
      if (btn.disabled || !modal.contains(btn)) return;
      if (action() !== false) btn.disabled = true;
    });
    return btn;
  };
  const control = (key, hint, label) => {
    const item = actions.find(row => row.key === key);
    const send = item?.pick && (() => handlers.onCommand(item.pick));
    const btn = button('trade-command', '', key === 'Escape' ? handlers.onBack : send);
    btn.dataset.key = key;
    labelControl(btn, label ?? item?.label ?? hint ?? key);
    btn.appendChild(el('span', 'bn-fg-yellow', '[' + (hint ?? key) + ']'));
    if (label ?? item?.label) btn.appendChild(el('span', '', ' ' + (label ?? item.label)));
    return btn;
  };
  const root = el('div', 'trade-sheet' + (sheet.info ? ' examining' : ''));
  modal.appendChild(root);
  const header = el('div', 'trade-header');
  header.appendChild(el('strong', 'bn-fg-yellow', sheet.title));
  header.appendChild(el('span', 'bn-fg-lgreen', '< ' + sheet.credit + ' >'));
  root.appendChild(header);
  const summary = el('div', 'trade-summary');
  for (const line of sheet.totals) summary.appendChild(el('span', '', line));
  root.appendChild(summary);
  if (snapshot.trade_edit) root.appendChild(tradeFilter(snapshot, typed, lang, handlers));
  const panes = el('div', 'trade-panes');
  root.appendChild(panes);
  const browsing = !snapshot.editing && !sheet.info;
  let current;
  for (const pane of sheet.panes) {
    if (sheet.info && !pane.active) {
      const info = el('section', 'trade-pane trade-examine');
      info.appendChild(el('strong', 'trade-heading', sheet.info.title));
      const body = el('div', 'trade-info');
      for (const line of sheet.info.lines.slice(0, MAX_MODAL_DOM_ROWS)) body.appendChild(el('div', '', line));
      info.appendChild(body);
      panes.appendChild(info);
      continue;
    }
    const section = el('section', 'trade-pane' + (pane.active ? ' active' : ''));
    const heading = el('div', 'trade-heading');
    heading.appendChild(el('strong', '', pane.title));
    heading.appendChild(el('span', '', (pane.total ? pane.cursor + 1 : 0) + '/' + pane.total));
    section.appendChild(heading);
    if (pane.filter) section.appendChild(el('div', 'trade-note', '/ ' + pane.filter));
    const list = el('div', 'trade-list');
    if (!pane.rows.length) list.appendChild(el('div', 'trade-note', pane.empty));
    for (const row of pane.rows.slice(0, MAX_MODAL_DOM_ROWS)) {
      const focused = pane.active && pane.cursor === row.index;
      const classes = 'trade-row' + (focused ? ' selected' : row.marked ? ' grouped' : row.chosen ? ' chosen' : '');
      const btn = button(classes, '', browsing && (() => handlers.onCommand(row.pick)));
      if (focused) {
        current = btn;
        btn.setAttribute('aria-current', 'true');
      }
      btn.appendChild(el('span', 'trade-count', '[' + row.chosen + ']'));
      btn.appendChild(el('span', 'trade-name', row.name));
      btn.appendChild(el('span', '', '×' + row.available));
      btn.appendChild(el('span', 'trade-price', row.price + '¢'));
      list.appendChild(btn);
    }
    section.appendChild(list);
    for (const note of pane.notes) section.appendChild(el('div', 'trade-note', note));
    panes.appendChild(section);
  }
  const focus = sheet.panes.find(pane => pane.active);
  const selected = focus.rows.find(row => row.index === focus.cursor);
  if (selected && browsing) {
    root.appendChild(el('div', 'trade-focus', selected.group + ' · ' + selected.name));
  }
  if (sheet.refusal && !sheet.info) root.appendChild(el('div', 'trade-refusal', sheet.refusal));
  if (browsing) {
    const tools = el('div', 'trade-tools');
    if (!sheet.category) tools.appendChild(control('e'));
    for (const key of ['=', ';', '/', '!', '<', '>', 'b', 's', 'd', 'i', 'm']) {
      tools.appendChild(control(key, { '!': 'r', '<': 'PgUp', '>': 'PgDn' }[key]));
    }
    if (!sheet.category) tools.appendChild(el('span', 'trade-note', title('0–9 수량', '0–9 count')));
    root.appendChild(tools);
  }
  const footer = el('div', 'trade-controls');
  if (browsing) {
    footer.appendChild(control(']', 'Tab', title('전환', 'Switch')));
    footer.appendChild(control('h', '←', title('해제', 'Clear')));
    footer.appendChild(control('l', '→', title('선택', 'Select')));
    footer.appendChild(control('.', 'Enter', title('거래', 'Trade')));
  } else if (sheet.info) {
    footer.appendChild(el('span', 'trade-note', title('PgUp/PgDn 넘기기', 'PgUp/PgDn scroll')));
    footer.appendChild(control('.', 'Enter', title('닫기', 'Close')));
  }
  footer.appendChild(control('Escape', 'Esc', title('뒤로', 'Back')));
  root.appendChild(footer);
  current?.scrollIntoView?.({ block: 'nearest' });
}

/**
 * Renders the xterm-256 Screen fallback (plus dedicated 6-box Character Sheet
 * and fullscreen Overmap wrapper).
 */
export function renderScreenModal(screenModal, snapshot, role, lang, handlers) {
  // The same private question can survive a redraw or reconnect, but
  // its buttons must not act on a later stop, even on the same route.
  const stop = canSendCommand(role) && !handlers.deferTravel ? snapshot?.status?.route?.confirm_stop : null;
  const previous = mapNotes.get(screenModal);
  if (stop != null) {
    if (previous?.stop === stop && (previous.sent || previous.lang === lang)) return;
    resetTravelDialog(screenModal);
    screenModal.hidden = false;
    screenModal.textContent = '';
    screenModal.dataset.frame = 'travel-stop';
    mapNotes.set(screenModal, { stop, lang, confirming: true });
    travelDialog(screenModal, snapshot, lang, handlers);
    return;
  }
  if (previous?.stop != null) resetTravelDialog(screenModal);
  const showNotes = snapshot?.mode === 'overmap' && snapshot.overmap_mini?.kind === 'scenario' &&
    snapshot.map_notes && handlers.keymap !== 'crt' && canSendCommand(role) && !snapshot.map && !snapshot.list &&
    !snapshot.question && snapshot.status?.slots?.selected == null;
  const notes = mapNotes.get(screenModal);
  // An atlas load can redraw the previous snapshot before Locate returns.
  // Only consume a pending dialog when a fresh note sheet arrives.
  if (showNotes && notes?.pending && notes.sheet === snapshot.map_notes) return;
  // A delayed copy or a translation of the same question must not
  // re-enable a submitted answer while another response is in flight.
  if (showNotes && notes?.sent && snapshot.map_notes.travel?.confirm &&
      notes.sheet.travel.serial === snapshot.map_notes.travel.serial &&
      notes.sheet.center.every((v, i) => v === snapshot.map_notes.center?.[i])) return;
  // Keep a live IME composition and an unsubmitted draft through HUD updates.
  if (showNotes && notes?.dialog &&
      (!notes.confirming || (!handlers.deferTravel && notes.lang === lang)) &&
      JSON.stringify(notes.sheet) === JSON.stringify(snapshot.map_notes)) return;
  if (notes?.confirming && notes.dialog?.open) notes.dialog.close();
  if (!showNotes) mapNotes.delete(screenModal);
  if (snapshot?.mode !== 'character' || !snapshot.character_sheet) sheetNav.delete(screenModal);
  if (snapshot?.powers?.kind !== 'bionics' || snapshot.map || snapshot.list) powerChoices.delete(screenModal);
  if (!snapshot || snapshot.map || snapshot.list) {
    powerPrompts.delete(screenModal);
    screenModal.hidden = true;
    screenModal.textContent = '';
    return;
  }
  screenModal.dataset.frame = '';
  if (!snapshot.powers) powerPrompts.delete(screenModal);
  if (snapshot.journal && handlers.keymap === 'bn') {
    renderJournal(screenModal, snapshot, role, lang, handlers);
    return;
  }
  if (snapshot.powers && handlers.keymap === 'bn') {
    renderPowers(screenModal, snapshot, role, lang, handlers);
    return;
  }
  powerNotes.delete(screenModal);
  if (snapshot.mode === 'crafting' && snapshot.recipes && handlers.keymap !== 'crt') {
    renderRecipeSheet(screenModal, snapshot, role, lang, handlers);
    return;
  }
  if ((snapshot.mode === 'carried' || snapshot.mode === 'nearby' && snapshot.inventory?.pickup) &&
      snapshot.inventory && handlers.keymap === 'bn' &&
      (snapshot.overmap_mini?.kind === 'scenario' || campaignItemWindow(snapshot)) && canSendCommand(role)) {
    renderInventorySheet(screenModal, snapshot, lang, handlers);
    return;
  }
  if (snapshot.mode === 'homestead' && snapshot.construction && handlers.keymap !== 'crt') {
    renderConstructionSheet(screenModal, snapshot, role, lang, handlers);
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
  const noteButtons = chart && showNotes ? noteTools(screenModal, snapshot, role, lang, handlers, chart) : null;
  const searching = noteButtons && snapshot.map_notes.search;
  // The CRT keymap has no note tools but still has the vehicle menus.
  const vehicles = canMutate && chart && !snapshot.chart_tiles?.view?.bare && snapshot.map_notes?.vehicles;
  if (vehicles && !noteButtons) {
    markChart(chart, { ...snapshot.map_notes, path: [], explored: [] }, false);
  }
  if (!chart) {
    // A changed terminal layout can leave only the raw rows. A server
    // question must still be answerable on that fallback screen.
    const sheet = snapshot.map_notes;
    if (showNotes && overmapTravel(sheet)?.confirm) mapNotes.set(screenModal, { sheet, lang, confirming: true });
    else mapNotes.delete(screenModal);
  }
  const state = mapNotes.get(screenModal);
  // A touch can start on a direction or Back before the server opens
  // the question. Stale controls must not act on the new map.
  const enabled = () => state === mapNotes.get(screenModal) && !state.dialog && !state.pending && !state.confirming;
  const controls = state ? {
    ...handlers,
    onCommand: command => enabled() && handlers.onCommand(command),
    onBack: () => enabled() && handlers.onBack?.(),
  } : handlers;
  // The phone legend scrolls independently. Keep the controls under the
  // player's finger across redraws, but open a new result list at its top.
  const keepLegend = noteButtons && notes && !searching && !notes.sheet.search;
  const legendTop = keepLegend ? screenModal.querySelector('.overmap-legend')?.scrollTop : 0;
  const tradeEdit = canMutate && snapshot.mode === 'community' && snapshot.editing &&
    !snapshot.question && snapshot.trade_edit;
  const oldSearch = tradeEdit && matchingEditor(screenModal.querySelector('.trade-search'), tradeEdit);
  if (composingDraft(oldSearch, snapshot)) return;
  const typed = oldSearch && oldSearch === document.activeElement ? oldSearch.value : null;
  screenModal.hidden = false;
  screenModal.textContent = '';
  if (canMutate && snapshot.mode === 'community' && snapshot.trade && !snapshot.question) {
    renderTrade(screenModal, snapshot, lang, handlers, typed);
    return;
  }

  const header = el('div', 'modal-header');
  const titleEl = el('div', 'modal-title');
  titleEl.appendChild(renderSpans(prepared.titleSpans, approxActive));
  header.appendChild(titleEl);
  screenModal.appendChild(header);
  if (tradeEdit) screenModal.appendChild(tradeFilter(snapshot, typed, lang, handlers));

  const bodyWrap = el('div', isOvermap ? 'overmap-split' : 'screen-body-wrap');
  if (chart) bodyWrap.className += ' scenario-chart';
  const pre = el('div', 'screen-pre');
  if (chart && chart.width <= 15) pre.className += ' om-near';
  if (chart && chart.width > 31) pre.className += ' om-wide';
  if (chart && chart.width > 63) pre.className += ' om-distant';
  if (chart && chart.width > 127) pre.className += ' om-overview';
  if (prepared.noticeSpans && !chart) {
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
      btn.addEventListener('click', () => controls.onCommand(row.pick));
      pre.appendChild(btn);
    } else {
      const div = el('div', `screen-line${row.selected ? ' selected' : ''}`);
      div.appendChild(renderSpans(row.line, approxActive));
      pre.appendChild(div);
    }
  }
  const painted = chart && handlers.drawChart && snapshot.chart_tiles &&
    chartCanvas(snapshot, state && !state.hidden, handlers);
  if (painted) bodyWrap.className += ' om-tiles';
  bodyWrap.appendChild(chart ? overmapViewport(screenModal, painted ? painted.canvas : pre, chart,
    noteButtons && snapshot.map_notes, lang, handlers) : pre);

  if (isOvermap) {
    const side = el('aside', 'overmap-legend');
    const location = chart ? el('div', 'om-location') : side;
    if (chart) side.appendChild(location);
    if (painted && noteButtons && !searching) {
      bodyWrap.className += ' om-bn-side';
      side.appendChild(overmapSidebar(screenModal, snapshot, noteButtons, lang, controls));
    }
    location.appendChild(el('div', 'detail-pane-title bn-fg-yellow',
      chart ? tr(lang, '현재 위치', 'YOUR POSITION') : tr(lang, '오버맵 정보', 'OVERMAP')));
    const place = snapshot.hud?.place;
    if (place) {
      const name = place.label || (scenario ? tr(lang, '미확인', 'Unknown') : place.zone);
      location.appendChild(el('div', 'bn-fg-white', chart ? `@ ${name}` : name));
      location.appendChild(el('div', 'bn-fg-gray', `X:${place.x} Y:${place.y} Z:${place.z}`));
    }
    for (const name of vehicles?.names ?? []) location.appendChild(el('div', 'bn-fg-cyan', name));
    if (place?.z < 0) {
      location.appendChild(el('div', 'bn-fg-gray', tr(lang, '지하', 'Underground')));
    } else if (snapshot.hud?.env?.weather) {
      location.appendChild(el('div', 'bn-fg-lcyan', snapshot.hud.env.weather));
    }
    if (chart) {
      if (prepared.noticeSpans) {
        const notice = el('div', 'om-notice');
        notice.appendChild(renderSpans(prepared.noticeSpans, approxActive));
        location.appendChild(notice);
      }
      if (searching) {
        side.appendChild(noteButtons);
      } else if (canMutate) {
        side.appendChild(overmapControls(lang, controls));
        if (noteButtons) side.appendChild(noteButtons);
        const select = noteButtons ? tr(lang, '지도를 눌러 위치 확인\n', 'Select a tile to inspect it\n') : '';
        side.appendChild(el('div', 'om-control-hint bn-fg-gray', select +
          tr(lang, '방향키 이동 · 0 현재 위치\nf 고속 이동 · < > 층 전환\nz 확대 · Z 축소',
            'Arrows pan · 0 recenter\nf fast scroll · < > floor\nz zoom in · Z zoom out')));
      }
      const key = el('div', 'om-terrain-key');
      key.appendChild(el('div', 'detail-pane-title bn-fg-yellow', tr(lang, '지도 범례', 'LEGEND')));
      for (const line of chart.legend) {
        const entry = el('div', 'om-terrain-label');
        entry.appendChild(renderSpans(line, approxActive));
        key.appendChild(entry);
      }
      side.appendChild(key);
    }
    if (canMutate && !searching) {
      const exit = !scenario ? 'M / Esc' : handlers.keymap === 'crt' ? 'm / Esc' : BN_OVERMAP_CLOSE;
      const keys = [exit + '  ' + tr(lang, '지도 닫기', 'Close map')];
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

  if (!searching) screenModal.appendChild(menuLegend(snapshot, canMutate, lang, controls, state?.sheet));
  if (painted) paintChart(painted, state?.blink && !snapshot.chart_tiles.view?.bare);
  if (legendTop) screenModal.querySelector('.overmap-legend').scrollTop = legendTop;
  if (state?.confirming) {
    // A delayed second W must not take keyboard focus from Help or Options.
    if (!handlers.deferTravel) travelDialog(screenModal, snapshot, lang, handlers);
    return;
  }
  if (keepLegend && state.sheet.travel && notes.sheet.travel?.serial !== state.sheet.travel.serial) {
    noteButtons.querySelector('.om-travel-status')?.scrollIntoView({ block: 'nearest' });
  }
  if (keepLegend && !notes.sheet.waypoint && snapshot.map_notes.waypoint) {
    noteButtons.querySelector('.om-waypoint')?.scrollIntoView({ block: 'nearest' });
  }
  const pending = notes?.pending;
  if (noteButtons && pending && !snapshot.status?.refused &&
      pending.at.every((v, i) => v === snapshot.map_notes.center[i])) {
    mapNotes.get(screenModal).open(pending.key, pending.manager);
  }
}

function isDead(snapshot) {
  return Boolean(snapshot?.hud?.finished && snapshot.hud.health?.value === 0);
}

export function renderSlotModal(slotModal, snapshot, role, lang, handlers) {
  const slots = snapshot?.status?.slots;
  if (!slots || slots.selected == null || snapshot?.question) {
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
  const saveBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'P 저장', 'P Save'));
  saveBtn.type = 'button';
  saveBtn.disabled = !canMutate || isDead(snapshot);
  saveBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'save' }));
  const loadBtn = el('button', 'control-btn dialog-btn', tr(lang, 'L 불러오기', 'L Load'));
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
  if (prompt.detail) card.appendChild(el('p', 'dialog-detail', prompt.detail));

  const actions = el('div', 'dialog-actions');
  const answers = Array.isArray(prompt.answers) ? prompt.answers : [];
  answers.forEach((ans, idx) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    // Enter answers No, as in BN's query_yn, until an arrow chooses Yes.
    const chosen = idx === (prompt.chosen ?? 1);
    btn.className = `control-btn dialog-btn ${idx === 0 ? 'btn-danger' : 'btn-accent'}${chosen ? ' is-chosen' : ''}`;
    btn.disabled = !canMutate;
    const prefix = ans.key ? `${formatShortcut(ans.key)} ` : '';
    btn.textContent = `${prefix}${ans.label ?? ''}`;
    btn.addEventListener('click', () => {
      if (ans.pick) handlers.onCommand(ans.pick);
    });
    actions.appendChild(btn);
  });
  card.appendChild(actions);
  if (prompt.hint) card.appendChild(el('p', 'dialog-hint', prompt.hint));
  questionModal.appendChild(card);
}

function webShortcuts(lang, watch) {
  return [
    ['F1', tr(lang, '도움말', 'Help')],
    ['F2', tr(lang, '언어 전환', 'Change language')],
    ...(!watch ? [['F3', tr(lang, '저장 슬롯', 'Save slots')]] : []),
    ['F5', tr(lang, '카메라 추적 / 고정', 'Follow / fix camera')],
    ['F6', tr(lang, '타일셋 전환', 'Cycle tileset')],
  ];
}

// The quick guide explains the most common actions. The full key list
// below shares its labels with the action menu and its keys with gameplay.
function scenarioGuide(lang, snapshot, bindings) {
  const keys = (...ids) => ids.map(id => bnAction(id, snapshot, bindings)?.key || '—').join(' / ');
  return [
    [tr(lang, '이동과 탐색', 'Moving and exploring'), [
      ['← ↑ ↓ →', tr(lang, '이동 · 적을 향해 이동하면 근접 공격', 'Move into a hostile creature to attack')],
      ['h j k l', tr(lang, '왼쪽 / 아래 / 위 / 오른쪽', 'Left / down / up / right')],
      ['y u b n', tr(lang, '왼쪽 위 / 오른쪽 위 / 왼쪽 아래 / 오른쪽 아래', 'Up-left / up-right / down-left / down-right')],
      [keys('pause') + ' / 5', tr(lang, '한 턴 대기', 'Wait one turn')],
      [keys('open_movement'), tr(lang, '이동 방식 선택', 'Choose a movement mode')],
      [keys('LEVEL_DOWN', 'LEVEL_UP'), tr(lang, '계단 내려가기 / 올라가기', 'Stairs down / up')],
      [keys('open', 'close'), tr(lang, '방향을 골라 문 열기 / 닫기', 'Open / close a door in a direction')],
      [keys('look') + ' / x', tr(lang, '둘러보기', 'Look around')],
      [keys('zoom_in', 'zoom_out'), tr(lang, '확대 / 축소', 'Zoom in / out')],
      [keys('listitems'), tr(lang, '주변 물품과 생물, 차량 목록', 'List nearby items, creatures and vehicles')],
      [keys('examine'), tr(lang, '주변 조사', 'Examine nearby terrain')],
      [keys('map'), tr(lang, '지도', 'Map')],
      [keys('chat'), tr(lang, '대화, 외치기, 동료 지시', 'Chat, yell or give orders')],
      [keys('missions'), tr(lang, '임무', 'Missions')],
    ]],
    [tr(lang, '물품과 생존', 'Items and survival'), [
      [keys('pickup', 'pickup_all'), tr(lang, '한 칸 / 주변 모든 칸에서 줍기', 'Pick up from one tile / all nearby tiles')],
      [keys('inventory'), tr(lang, '소지품에서 물품을 고르고 Enter로 행동 선택', 'Choose an item and press Enter for actions')],
      [keys('apply', 'eat'), tr(lang, '물품 사용 / 먹기·마시기', 'Use an item / eat or drink')],
      [keys('wield', 'wear', 'take_off'), tr(lang, '손에 들기 / 착용 / 벗기', 'Wield / wear / take off')],
      [keys('read'), tr(lang, '읽을 책 선택', 'Choose a book to read')],
      [keys('drop', 'drop_adj'), tr(lang, '발밑 / 옆 칸에 놓기', 'Drop here / on an adjacent tile')],
      [keys('smash'), tr(lang, '강타', 'Smash')],
      [keys('fire', 'throw'), tr(lang, '사격 / 던지기', 'Fire / throw')],
      [keys('safemode'), tr(lang, '안전모드 전환', 'Toggle safe mode')],
      [keys('bionics', 'mutations'), tr(lang, '바이오닉 / 변이', 'Bionics / mutations')],
      [keys('craft'), tr(lang, '제작', 'Craft')],
      [keys('construct'), tr(lang, '건설', 'Construction')],
      [keys('wait', 'sleep'), tr(lang, '기다리기 / 수면', 'Wait / sleep')],
      [keys('control_vehicle'), tr(lang, '차량 조종', 'Control vehicle')],
    ]],
    [tr(lang, '정보와 메뉴', 'Information and menus'), [
      [keys('player_data'), tr(lang, '캐릭터 정보', 'Player info')],
      [keys('messages'), tr(lang, '메시지 기록', 'Message log')],
      [keys('action_menu'), tr(lang, '행동 메뉴', 'Action menu')],
      [keys('HELP_KEYBINDINGS'), tr(lang, '현재 화면의 단축키 검색', 'Search keybindings for this screen')],
      [keys('save'), tr(lang, '저장 후 종료', 'Save and quit')],
      ['Esc', tr(lang, '뒤로 / 게임 메뉴', 'Back / game menu')],
    ]],
  ];
}

function directionBindings(lang, projection, driving = false) {
  const directions = {
    8: ['k / 8 / ↑', '북쪽', 'North'], 9: ['u / 9', '북동쪽', 'Northeast'],
    6: ['l / 6 / →', '동쪽', 'East'], 3: ['n / 3', '남동쪽', 'Southeast'],
    2: ['j / 2 / ↓', '남쪽', 'South'], 1: ['b / 1', '남서쪽', 'Southwest'],
    4: ['h / 4 / ←', '서쪽', 'West'], 7: ['y / 7', '북서쪽', 'Northwest'],
  };
  return [...(driving ? '8624' : '89632147')].map(world => {
    const key = driving ? world : screenDirection(world, projection);
    const [, ko, en] = directions[world];
    return [directions[key][0], tr(lang, ko, en)];
  });
}

function gameplayBindings(lang, snapshot, { bindings, projection }) {
  const rows = entries => entries.flatMap(([id, ko, en]) => {
    if (id === 'jump' && snapshot.status?.route) return [];
    const binding = bnAction(id, snapshot, bindings);
    if (!binding) return [];
    const aliases = { pause: ' / 5', look: ' / x', LEVEL_DOWN: ' / PgDn', LEVEL_UP: ' / PgUp' };
    const key = binding.key === 'Escape' ? 'Esc' : binding.key;
    return [[(key || '—') + (aliases[id] ?? ''), tr(lang, ko, en), id]];
  });
  const menu = [
    ['action_menu', '행동 메뉴', 'Action menu'],
    ['main_menu', '게임 메뉴', 'Game menu'],
    ['save', '저장 후 종료', 'Save and quit'],
    ['help', '도움말', 'Help'],
    ['HELP_KEYBINDINGS', '단축키', 'Keybindings'],
  ];
  const driving = snapshot.hud?.pace?.by === 'driving';
  const movement = [
    ...directionBindings(lang, projection, driving),
    ...rows([
      driving ? ['pause', '제동', 'Brake'] : ['pause', '한 턴 대기', 'Wait one turn'],
      ['shift_w', '화면을 왼쪽으로', 'Pan view left'],
      ['shift_s', '화면을 아래로', 'Pan view down'],
      ['shift_n', '화면을 위로', 'Pan view up'],
      ['shift_e', '화면을 오른쪽으로', 'Pan view right'],
      ['center', '화면 중앙 정렬', 'Center view'],
    ]),
  ];
  const route = snapshot.status?.route;
  const commands = route ? [
    ['Enter / Space', tr(lang, '경로 따라가기', 'Follow route')],
    ['Esc', tr(lang, '경로 취소', 'Cancel route')],
    ...rows(menu.slice(2)),
  ] : rows(menu);
  return [
    [tr(lang, '이동과 시야', 'Movement and view'), movement],
    ...ACTION_GROUPS.map(([id, ko, en, items]) => {
      const entries = rows(items);
      // BN binds both actions directly, outside its combat submenu.
      if (id === 'combat') entries.push(...rows([
        ['toggle_manual_combat_mode', '수동 전투 모드 전환', 'Toggle manual combat mode'],
        ['whitelist_enemy', '안전모드에서 적 무시 허용', 'Whitelist enemy in safe mode'],
      ]));
      return [tr(lang, ko, en), entries];
    }),
    [tr(lang, '메뉴', 'Menus'), commands],
  ];
}

// Only name a physical key that still reaches this command. In particular
// r/R and p/P are not generic shortcuts in list dialogs, and case matters.
function contextKey(key, snapshot, projection) {
  if (!key) return '';
  if (projection === 'isometric' && /^[1-46-9]$/.test(key)) {
    // Numeric menus and amount prompts never rotate. Check the same
    // dispatcher the player will use before printing a rotated shortcut.
    const digit = screenDirection(key, projection);
    const pressed = translateDomKey({ key: digit }, snapshot, { keymap: 'bn', projection });
    if (pressed?.command?.key?.char === key) return digit;
  }
  if (snapshot.mode === 'community' && snapshot.navigation?.some(row => row.key === '/')) {
    return {
      '[': 'Shift+Tab', ']': 'Tab', '<': 'PgUp / <', '>': 'PgDn / >',
      k: '↑', j: '↓', h: '←', l: '→', '!': 'r', '.': 'Enter',
    }[key] ?? key;
  }
  if (snapshot.mode === 'homestead' && !snapshot.editing &&
      (snapshot.construction || snapshot.actions?.some(row => row.key === '*'))) {
    return {
      '[': '← / Shift+Tab', ']': '→ / Tab', k: '↑', j: '↓', a: 'PgUp', d: 'PgDn',
      '/': 'f F /', r: 'r / R', '.': 'Enter',
    }[key] ?? key;
  }
  if (snapshot.mode === 'crafting' && snapshot.actions?.some(row => row.key === 'b' || row.key === 'e')) {
    return {
      '[': 'Shift+Tab', ']': 'Tab', h: '←', l: '→', k: '↑', j: '↓', a: '[', d: ']',
      '/': 'f F /', '=': 'r / R', '!': 's', e: 'e / E', '.': 'Enter',
    }[key] ?? key;
  }
  if (snapshot.mode === 'aim') {
    if (['0', 'a', 'c', 'p', 'o'].includes(key)) return key;
    return { '[': 'Shift+Tab', ']': 'Tab', '.': 'f / Enter', '+': '. / 5', m: 's / F' }[key] ?? '';
  }
  if (key === '\b') return 'Backspace';
  if (key === '\n') return 'Enter';
  if (['listitems', 'factions', 'perks', 'scoreboard'].includes(snapshot.list?.id)) {
    if (key === 't') return 'Tab';
    if (key === 'b') return 'Shift+Tab';
    if (key === 'o' && snapshot.list.id === 'factions') return 's';
    if (snapshot.list.id === 'listitems') {
      if (key === '.') return 'e / E / Enter';
      if (key === 'c') return 'I / c / C';
      if (key === 'o') return 's / S';
      if (key === '/' && nearbyChoice(snapshot.list, 'o')) return 'f F /';
      if (key === 'r' && nearbyChoice(snapshot.list, 'r')?.row === 0) return 'r / R';
      if (key === '<') return '←';
      if (key === '>') return '→';
      if (key === 'k' || key === 'j') return key === 'k' ? '↑' : '↓';
      if (['m', 'l', 'e'].includes(key)) return '';
    }
  }
  if (snapshot.list?.id === 'auto_notes' && key === 't') return 's / S';
  if (snapshot.list?.id === 'zones' && snapshot.list.actions?.some(item => item.key === 'a') &&
      Object.hasOwn(ZONE_KEYS, key)) return ZONE_KEYS[key];
  if (snapshot.list?.id === 'armor-layers') {
    if (key === 'k' || key === 'j') return key === 'k' ? '↑' : '↓';
    if (key === '.') return snapshot.list.actions?.some(item => item.key === 'z') ? 's / Enter' : 'Enter';
    if (Object.hasOwn(ARMOR_KEYS, key)) return ARMOR_KEYS[key];
  }
  const ruleKeys = ruleManagerKeys(snapshot.list);
  if (ruleKeys) {
    if (Object.hasOwn(ruleKeys, key)) return ruleKeys[key];
  } else if (['safe_mode', 'pickup-rules'].includes(snapshot.list?.id)) {
    if (key === 't') return 's';
    if (key === 'x') return 'r';
  }
  if (snapshot.powers && !snapshot.powers.aiming && /^[a-z]$/.test(key)) return key.toUpperCase();
  if (snapshot.mode === 'rest' && (key === '9' || key === '#')) return key === '9' ? 'w' : 'W';
  if (snapshot.list?.id === 'sleep-question' && key === '.') return 'Enter / .';
  if (snapshot.list?.id === 'wait' && (key === 'k' || key === 'j')) return key === 'k' ? '↑' : '↓';
  if (key === '.' && ['panel', 'community', 'carried', 'nearby', 'crafting', 'powers', 'tactics', 'vehicle', 'homestead'].includes(snapshot.mode)) return 'Enter';
  if (['[', ']'].includes(key) && snapshot.navigation?.some(row => row.key === key)) {
    return key === '[' ? 'Shift+Tab' : 'Tab';
  }
  const pressed = translateDomKey({ key }, snapshot, { keymap: 'bn', projection });
  if (pressed?.command?.cmd === 'key' && pressed.command.key === key) return key;
  if (pressed?.command?.cmd === 'choose' && pressed.command.action === key) return key;
  return pressed?.command?.key?.char === key ? key : '';
}

// Pickup sends pickup/key/... commands instead of ordinary inventory keys.
// The source chooser and the two-letter prompt each own their input.
function pickupBindings(lang, sheet) {
  const t = (ko, en) => tr(lang, ko, en);
  const { cargo, prefix } = sheet.pickup;
  if (cargo != null) {
    return [
      ['1 / a', t('화물', 'Cargo')],
      ['2 / b', t('지면', 'Ground')],
      ['← ↑ ↓ →', t('위치 변경', 'Switch source')],
      ['Enter / .', t('선택한 위치에서 줍기', 'Choose pickup source')],
      ['Esc', t('취소', 'Cancel')],
    ];
  }
  if (prefix != null) {
    return [
      [t('글자', 'Letter'), prefix ? t('두 번째 글자 입력', 'Enter the second letter') : t('첫 번째 글자 입력', 'Enter the first letter')],
      ['Backspace', t('첫 번째 글자 지우기', 'Clear the first letter')],
      ['Esc / Enter / .', t('두 글자 입력 취소', 'Cancel two-letter input')],
    ];
  }
  const rows = [
    ['↑ / k', t('이전 물품', 'Previous item')],
    ['↓ / j', t('다음 물품', 'Next item')],
    ['← / h', t('선택 해제', 'Deselect')],
    ['→ / l', t('선택', 'Select')],
    [',', t('전체 선택·해제', 'Select all / none')],
    ['0–9', t('숫자 줄로 수량 지정', 'Set quantity with the number row')],
    ['Backspace', t('수량 한 자리 지우기', 'Remove the last quantity digit')],
    ['`', t('두 글자 단축키 입력', 'Start a two-letter shortcut')],
    ['f F /', t('필터', 'Filter')],
    ['w', t('들기', 'Wield')],
    ['W', t('착용', 'Wear')],
    ['Home / End', t('처음 / 마지막 물품', 'First / last item')],
    ['Shift+Tab / Tab', t('이전 / 다음 쪽', 'Previous / next page')],
    ['PgUp / PgDn', t('상세 정보 스크롤', 'Scroll item details')],
    ['Enter / .', t('선택한 물품 줍기', 'Pick up marked items')],
    ['Esc', t('취소', 'Cancel')],
  ];
  for (const item of sheet.rows ?? []) {
    if (rows.length >= MAX_MODAL_DOM_ROWS - 10) break;
    const key = item.selection?.hotkey;
    if (key && item.name) rows.push([key, t('선택·해제 ', 'Toggle ') + item.name]);
  }
  return rows;
}

function screenBindings(lang, snapshot, projection) {
  if (nearbyEditor(snapshot)) {
    return [
      ['Ctrl+U', tr(lang, '입력 지우기', 'Clear line')],
      ['Enter', tr(lang, '저장', 'Save')],
      ['Esc', tr(lang, '취소', 'Cancel')],
    ];
  }
  if (inspectingVehicle(snapshot.list)) {
    const plan = vehiclePlan(snapshot.list);
    const close = ['Esc / q / Q / Space', tr(lang, '차량 도면 닫기', 'Close the vehicle plan')];
    if (!plan) return [close];
    return [
      ['← ↑ ↓ →', tr(lang, '장착 위치 선택', 'Select a mount')],
      ['h j k l / y u b n', tr(lang, '도면에서 가로·세로·대각선 이동', 'Move across the plan, including diagonals')],
      ['1–4 / 6–9', tr(lang, '숫자패드 방향으로 선택', 'Select by keypad direction')],
      ['z / Z', tr(lang, '차량 도면 확대 / 축소', 'Zoom in / out of the vehicle plan')],
      ...plan.actions.map(item => [item.key, item.label]),
      ['- / = · < / >', tr(lang, '부품 설명 스크롤', 'Scroll parts and descriptions')],
      ['[ / ] · { / }', tr(lang, '차량 상태 스크롤', 'Scroll vehicle status')],
      close,
    ];
  }
  if (snapshot.list?.id === 'talk' && snapshot.list.passage && !snapshot.list.edit && !snapshot.editing) {
    const { replies, current, confirm, leave, quick } = dialogueChoices(snapshot.list);
    const rows = [
      ['↑ / ↓', tr(lang, '답변 선택', 'Select a response')],
      ['PgUp / PgDn', tr(lang, '이전 / 다음 쪽', 'Previous / next page')],
      ['/', tr(lang, '답변 검색', 'Filter responses')],
    ];
    if (current?.pick?.action === '.') rows.push(['Enter', tr(lang, '선택한 답변 말하기', 'Say the selected response')]);
    for (const item of quick) rows.push([item.key, item.label]);
    if (confirm) rows.push(['Y', confirm.label]);
    if (leave) rows.push(['Esc', leave.label]);
    for (const { row, key, pick } of replies) {
      if (pick && key) rows.push([key, row.cells.join('  ') + (row.detail ? ' · ' + row.detail : '')]);
    }
    return rows;
  }
  if (snapshot.list?.id === 'transfer' && snapshot.list.passage) {
    return [['PgUp / PgDn', tr(lang, '설명 스크롤', 'Scroll description')],
      ['Enter / Esc', tr(lang, '고급 소지품으로', 'Back to advanced inventory')]];
  }
  if (snapshot.list?.id === 'transfer' && snapshot.list.transfer) {
    const t = (ko, en) => tr(lang, ko, en);
    const choices = transferChoices(snapshot.list);
    const aliases = {
      h: '← / h', l: '→ / l', i: 'i / I / 0', a: 'a / A', v: 'v / V',
      o: 's / S', e: 'e / E', x: 'r / R',
    };
    const rows = [
      ['↑ / k · ↓ / j', t('물품 선택', 'Select an item')],
      ['PgUp / PgDn', t('쪽 이동', 'Scroll a page')],
      ['Tab / Shift+Tab', t('출발 창 전환', 'Switch source pane')],
      ['f F /', t('현재 창 검색', 'Filter the active pane')],
    ];
    for (const [key, item] of choices) {
      rows.push([aliases[key] ?? TRANSFER_KEYS[key] ?? key, item.label]);
    }
    rows.push(['Esc / q / Q / Space', t('닫기', 'Close')]);
    return rows;
  }
  if (snapshot.mode === 'nearby' && snapshot.inventory?.pickup) {
    return pickupBindings(lang, snapshot.inventory);
  }
  if (snapshot.list?.id === 'look' && snapshot.list.rows?.some(row => row.shortcut === 't')) {
    return [...snapshot.list.rows.map(row => [row.shortcut, row.cells[0]]),
      ['Enter / Esc', tr(lang, '둘러보기로 돌아가기', 'Back to look around')]];
  }
  if (snapshot.map && directionPrompt(snapshot)) {
    const rows = [['← ↑ ↓ →', tr(lang, '방향을 고르면 즉시 실행', 'Act immediately in a direction')]];
    rows.push(...directionBindings(lang, projection));
    if (allowsHere(snapshot.list.id)) {
      const keys = snapshot.list.id === 'smash' ? '5 / .' : 'Enter / 5 / .';
      rows.push([keys, tr(lang, '현재 칸', 'Current tile')]);
    }
    rows.push(['Esc', tr(lang, '취소', 'Cancel')]);
    return rows;
  }
  if (snapshot.mode === 'overmap') {
    const search = snapshot.map_notes?.search;
    if (overmapTravel(snapshot.map_notes)?.confirm) return [
      ['Y', tr(lang, '예', 'Yes')],
      ['N / Esc', tr(lang, '아니오', 'No')],
      ['← / →', tr(lang, '응답 선택', 'Choose an answer')],
      ['Enter', tr(lang, '선택한 응답 확인', 'Confirm selected answer')],
    ];
    if (search) {
      if (!search.count) return [
        ['/', tr(lang, '다시 검색', 'Search again')],
        ['Enter / Esc / q / Q / Space', tr(lang, '지도로 돌아가기', 'Back to map')],
      ];
      return [
        ...(search.count > 1 ? [
          ['Tab', tr(lang, '다음 결과', 'Next result')],
          ['Shift+Tab', tr(lang, '이전 결과', 'Previous result')],
        ] : []),
        ['Enter', tr(lang, '이 위치 선택', 'Select location')],
        ['Esc / q / Q / Space', tr(lang, '검색 취소', 'Cancel search')],
      ];
    }
    return [
      ['← ↑ ↓ →', tr(lang, '지도 이동', 'Pan map')],
      ['f', tr(lang, '고속 이동 전환', 'Toggle fast scroll')],
      ['0', tr(lang, '현재 위치로', 'Recenter on player')],
      ['< / >', tr(lang, '위층 / 아래층', 'Floor above / below')],
      ['.', tr(lang, '지상과 현재 층 전환', 'Toggle ground level and current floor')],
      ['z / Z', tr(lang, '지도 확대 / 축소', 'Zoom map in / out')],
      ...(overmapTravelCommand(snapshot.map_notes) ? [
        ['W', tr(lang, '경로 미리보기 · 다시 눌러 이동 확인', 'Preview route · Press again to confirm travel')],
      ] : []),
      ...(overmapMarkCommand(snapshot.map_notes, 'E') ? [
        ['E', tr(lang, '탐색 완료 표시 전환', 'Toggle explored terrain')],
        ['P', tr(lang, '경로 표시 전환', 'Mark or unmark travel path')],
        ['c', tr(lang, '개인 경유지 지정 또는 해제', 'Set or clear custom waypoint')],
      ] : []),
      ...(snapshot.map_notes ? [
        ['/', tr(lang, '발견한 지형과 메모 검색', 'Search known terrain and notes')],
        ['N', tr(lang, '지도 메모 작성 또는 수정', 'Create or edit a map note')],
        ['D', tr(lang, '지도 메모 삭제', 'Delete a map note')],
        ['L', tr(lang, '메모 목록 · E 수정 · M 위험 구역 · D 삭제', 'Map notes · E edit · M danger · D delete')],
        ['G', tr(lang, '지도 메모 표시 전환', 'Toggle map notes')],
      ] : []),
      ...(snapshot.chart_tiles?.view ? [
        ...(snapshot.map_notes ? [['B', tr(lang, '깜빡임 설정', 'Toggle blinking')]] : []),
        ['O', tr(lang, '오버레이 설정', 'Toggle overlays')],
        ['A', tr(lang, '지형 코드 사용 설정', 'Toggle land use codes')],
        ['C', tr(lang, '도시 라벨 설정', 'Toggle city labels')],
        ['T', tr(lang, '숲속 오솔길 표시', 'Toggle forest trails')],
        ['H', tr(lang, '무리 표시 설정', 'Toggle hordes')],
        ['w', tr(lang, '보이는 날씨 표시', 'Toggle visible weather')],
      ] : []),
      ['M', tr(lang, '임무', 'Missions')],
      [BN_OVERMAP_CLOSE, tr(lang, '지도 닫기', 'Close map')],
    ];
  }
  const rows = new Map();
  if (snapshot.mode === 'panel' && snapshot.map) {
    rows.set('← ↑ ↓ →', tr(lang, '칸 선택', 'Select a square'));
    for (const [key, label] of directionBindings(lang, projection)) rows.set(key, label);
    if (snapshot.list?.id === 'look') {
      rows.set('e', tr(lang, '칸 상세 정보', 'Extended description'));
      rows.set('5 / .', tr(lang, '칸 정보', 'Tile information'));
      rows.set('f', tr(lang, '고속 이동 전환', 'Toggle fast scroll'));
      rows.set('0', tr(lang, '현재 위치로', 'Recenter on player'));
      rows.set('V', tr(lang, '주변 물품과 생물, 차량', 'List items, creatures and vehicles'));
      if (!snapshot.scene?.window?.look_dz) rows.set('T', tr(lang, '선택한 칸 옆까지 이동', 'Travel next to the selected square'));
      if (snapshot.scene?.window) {
        rows.set('< / PgUp', tr(lang, '위층 살펴보기', 'Look one level up'));
        rows.set('> / PgDn', tr(lang, '아래층 살펴보기', 'Look one level down'));
      }
      rows.set('z / Z', tr(lang, '확대 / 축소', 'Zoom in / out'));
      rows.set('N', tr(lang, '미니맵 전환', 'Toggle minimap'));
      // The underlying list can offer a paid peek on e. The active LOOK
      // cursor opens its own extended description at no action cost.
      rows.set('Enter / Esc', tr(lang, '둘러보기 종료', 'Finish looking'));
      return [...rows];
    }
    rows.set('Enter / 5 / .', tr(lang, '확인', 'Confirm'));
    if (snapshot.list?.id === 'vehicle-turrets') rows.set('t', tr(lang, '사격 경로 표시 전환', 'Toggle turret lines of fire'));
  } else if (['open', 'close', 'reach', 'aim'].includes(snapshot.mode)) {
    rows.set('← ↑ ↓ →', tr(lang, '방향 선택', 'Choose a direction'));
    for (const [key, label] of directionBindings(lang, projection)) rows.set(key, label);
    if (snapshot.mode === 'aim') {
      rows.set('z / Z', tr(lang, '확대 / 축소', 'Zoom in / out'));
      rows.set('*', tr(lang, '표적 추적 전환', 'Toggle snap to target'));
      rows.set('v', tr(lang, '시점 이동과 조준점 이동 전환', 'Toggle moving view or cursor'));
      rows.set(tr(lang, '휠 위 / 아래', 'Wheel up / down'), tr(lang, '이전 / 다음 표적', 'Previous / next target'));
    }
  } else if (['movement-mode', 'zone-activities', 'wait', 'sleep'].includes(snapshot.list?.id)) {
    for (const row of snapshot.list.rows ?? []) {
      if (row.enabled && row.cells?.length >= 2) rows.set(row.cells[0], row.cells[1]);
    }
  } else if (['examine', 'chat'].includes(snapshot.list?.id)) {
    for (const row of snapshot.list.rows ?? []) {
      if (row.enabled && row.shortcut && row.cells?.[0]) rows.set(row.shortcut, row.cells[0]);
    }
    if (snapshot.list.npc_confirmation) {
      rows.set('← / →', tr(lang, '답 선택', 'Select answer'));
      rows.set('Enter', tr(lang, '선택한 답 확인', 'Confirm selected answer'));
      rows.set('Esc', tr(lang, '취소', 'Cancel'));
      return [...rows];
    }
  }
  if (snapshot.scrollable) rows.set('↑ / ↓', tr(lang, '항목 선택', 'Select entry'));
  if (['wait', 'sleep'].includes(snapshot.list?.id)) rows.set('Enter', tr(lang, '선택', 'Select'));
  if (snapshot.list?.id === 'scoreboard') {
    rows.set('← / →', tr(lang, '탭 전환', 'Switch tab'));
    rows.set('PgUp / PgDn', tr(lang, '쪽 이동', 'Scroll a page'));
    rows.set('Enter', tr(lang, '닫기', 'Close'));
  }
  if (snapshot.item_action === 'inventory') rows.set('→ / Enter', tr(lang, '물품 행동', 'Item actions'));
  if (snapshot.item_action === 'inventory_item') rows.set('←', tr(lang, '소지품으로', 'Back to inventory'));
  const actions = snapshot.list?.actions ?? snapshot.actions ?? [];
  const nearby = snapshot.list?.id === 'listitems';
  const entries = nearby ? nearbyEntries(snapshot) : [...(snapshot.navigation ?? []), ...actions];
  for (const item of entries) {
    if (item.pick && !isContextAction(item)) continue;
    if (snapshot.map && ['open', 'close', 'reach'].includes(snapshot.mode) && /^[1-46-9]$/.test(item.key)) continue;
    if (snapshot.mode === 'aim' && snapshot.aim?.blocked && ['a', 'c', 'p'].includes(item.key)) continue;
    const key = nearby && item.key === '<' ? '← / h / 4' : nearby && item.key === '>' ? '→ / l / 6'
      : contextKey(item.key, snapshot, projection);
    if (key && item.label) rows.set(key, item.label);
    if (rows.size >= MAX_MODAL_DOM_ROWS - 10) break;
  }
  if (snapshot.map && scenarioMoveChoices(snapshot)) {
    rows.set('Enter', tr(lang, '행동', 'Actions'));
    rows.set('Esc', tr(lang, '메뉴', 'Menu'));
  } else {
    rows.set('Esc', sleepEscapeLabel(snapshot, lang) ?? snapshot.list?.escape ?? tr(lang, '뒤로', 'Back'));
  }
  return [...rows];
}

function addHelpFilter(card, grid, lang, sections) {
  const filter = el('input', 'help-filter');
  filter.type = 'search';
  filter.id = 'help-filter';
  filter.autocomplete = 'off';
  filter.maxLength = 80;
  filter.placeholder = tr(lang, '/ 행동 또는 단축키 검색', '/ Filter actions or keys');
  filter.setAttribute('aria-label', tr(lang, '단축키 검색', 'Filter keybindings'));
  card.appendChild(filter);
  const empty = el('div', 'help-empty muted', tr(lang, '일치하는 단축키가 없습니다.', 'No matching keybindings.'));
  empty.setAttribute('role', 'status');
  empty.hidden = true;
  grid.appendChild(empty);
  filter.addEventListener('input', () => {
    const query = filter.value.trim();
    let found = false;
    for (const [heading, rows] of sections) {
      let visible = false;
      for (const [row, key, label] of rows) {
        const matches = /^[!-~]$/.test(query)
          ? (key === '0–9' && /^\d$/.test(query)) || key.split(' / ').some(part => part.split(' ').includes(query))
          : label.toLowerCase().includes(query.toLowerCase()) || key.toLowerCase().includes(query.toLowerCase());
        row.hidden = !matches;
        if (matches) visible = true;
      }
      heading.hidden = !visible;
      if (visible) found = true;
    }
    empty.hidden = found;
    grid.scrollTop = 0;
  });
  return filter;
}

// Capture a single local key only while the player is editing the gameplay
// list. A server prompt, a different menu or closing help discards the edit.
export function captureBindingKey(modal, event) {
  return openHelp.get(modal)?.capture?.(event) ?? false;
}

function bindingEditor(card, active, buttons, filter, lang, cb) {
  const labels = new Map(buttons.map(({ id, label }) => [id, label]));
  const bar = el('div', 'binding-bar');
  const status = el('span', 'binding-hint');
  status.setAttribute('role', 'status');
  const reset = el('button', 'control-btn', tr(lang, '기본값 복원', 'Restore defaults'));
  reset.type = 'button';
  reset.disabled = !Object.keys(cb.bindings ?? {}).length;
  const cancel = el('button', 'control-btn', tr(lang, '취소', 'Cancel'));
  cancel.type = 'button';
  const yes = el('button', 'control-btn btn-accent', tr(lang, '확인', 'Confirm'));
  yes.type = 'button';
  bar.appendChild(status);
  for (const button of [yes, cancel, reset]) bar.appendChild(button);
  card.appendChild(bar);
  let selected;
  let proposal;
  const idle = () => {
    selected?.button.removeAttribute('aria-pressed');
    selected = proposal = null;
    status.textContent = tr(lang, '행동을 선택해 이 브라우저의 단축키 변경 · + 지정 · − 해제',
      'Choose an action to edit this browser’s keys · + bind · − clear');
    reset.hidden = false;
    cancel.hidden = yes.hidden = true;
    filter.disabled = false;
  };
  const start = (row, clear = false) => {
    idle();
    selected = row;
    filter.disabled = true;
    reset.hidden = true;
    cancel.hidden = false;
    row.button.setAttribute('aria-pressed', 'true');
    row.button.focus();
    status.textContent = row.label + tr(lang, ' · 새 키를 누르세요. Esc 취소', ' · Press a new key. Esc cancels');
    if (clear) {
      proposal = rebindGameplay(cb.bindings, row.id, '');
      status.textContent = row.label + tr(lang, ' · 주 단축키를 해제할까요? Y / N', ' · Clear primary shortcut? Y / N');
      yes.hidden = false;
    }
  };
  const commit = () => {
    if (!proposal) return;
    const changes = proposal.bindings;
    const id = selected?.id;
    idle();
    cb.onBindings(changes, id);
  };
  reset.addEventListener('click', () => {
    idle();
    proposal = { bindings: {} };
    status.textContent = tr(lang, '플레이 단축키를 모두 초기화할까요? Y / N', 'Restore all gameplay shortcuts? Y / N');
    filter.disabled = reset.hidden = true;
    yes.hidden = cancel.hidden = false;
    cancel.focus();
  });
  yes.addEventListener('click', commit);
  cancel.addEventListener('click', idle);
  for (const row of buttons) row.button.addEventListener('click', () => start(row));
  active.capture = event => {
    if (event.altKey || event.metaKey || ['Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) return false;
    if (!selected && !proposal) {
      if (event.isComposing || event.key === 'Process') return false;
      const enter = event.target === filter && event.key === 'Enter';
      if (!enter && (event.target === filter || !['+', '-'].includes(event.key))) return false;
      if (event.ctrlKey || event.repeat) return false;
      const row = buttons.find(item => item.button === event.target && !item.button.hidden)
        ?? buttons.find(item => !item.button.hidden);
      if (row) start(row, event.key === '-');
      return true;
    }
    if (event.repeat) return true;
    // The search field is disabled while binding or confirming a key.
    // Use the same physical key as gameplay when an IME reports Process.
    const pressed = resolveGameplayKey(event);
    if (pressed === 'Escape') {
      idle();
      return true;
    }
    if (proposal) {
      if (!event.ctrlKey && /^[yY]$/.test(pressed)) commit();
      else if (!event.ctrlKey && /^[nN]$/.test(pressed)) idle();
      return true;
    }
    const key = event.ctrlKey ? (!event.shiftKey && /^[pm]$/i.test(pressed) ? 'Ctrl+' + pressed.toUpperCase() : null)
      : pressed;
    const change = rebindGameplay(cb.bindings, selected.id, key);
    if (!change) {
      status.textContent = tr(lang, '이 키는 사용할 수 없습니다. 다른 키를 누르세요. Esc 취소',
        'That key is reserved. Try another key or press Esc');
      return true;
    }
    proposal = change;
    if (change.conflict) {
      const other = labels.get(change.conflict) ?? change.conflict;
      status.textContent = selected.label + ' ↔ ' + other + tr(lang, ' · 두 키를 바꿀까요? Y / N', ' · Swap keys? Y / N');
      yes.hidden = false;
    } else commit();
    return true;
  };
  idle();
}

// A status update while the player is typing must keep the same input
// element, IME composition and scroll position.
const openHelp = new WeakMap();

function renderScenarioHelp(modal, lang, cb) {
  const snapshot = cb.snapshot ?? { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  const keys = Boolean(cb.keybindings);
  const watch = cb.role === 'watch';
  const slots = snapshot.status?.slots;
  const title = watch ? tr(lang, '관전 도움말', 'Spectator controls')
    : keys ? tr(lang, '단축키', 'Keybindings') : tr(lang, '도움말', 'Help');
  let groups;
  if (watch) {
    groups = [[tr(lang, '관전', 'Spectating'), [
      ['?', tr(lang, '도움말', 'Help')],
      ['P', tr(lang, '메시지 기록', 'Message log')],
      ['Home', tr(lang, '화면 중앙 정렬', 'Center view')],
      ['z / Z', tr(lang, '확대 / 축소', 'Zoom in / out')],
      ['}', tr(lang, '사이드바 스타일 전환', 'Cycle sidebar style')],
      ['Esc', tr(lang, '메뉴', 'Menu')],
    ].filter(([key]) => resolveWatcherKeyAction({ key: key === 'Esc' ? 'Escape' : key.split(' / ')[0] }, snapshot))]];
  } else if (slots?.selected != null && !snapshot.question) {
    const entries = [
      ['↑ / ↓', tr(lang, '이전 / 다음 슬롯', 'Previous / next slot')],
      ['1 – 4', tr(lang, '슬롯 선택', 'Select a slot')],
    ];
    if (!isDead(snapshot)) entries.push(['P / p', tr(lang, '저장', 'Save')]);
    if (slots.used?.[slots.selected]) entries.push(['L / l', tr(lang, '불러오기', 'Load')]);
    if (slots.pending === 'write') entries.push(['Enter', tr(lang, '덮어쓰기 확인', 'Confirm overwrite')]);
    if (slots.pending === 'read') entries.push(['Enter', tr(lang, '불러오기 확인', 'Confirm load')]);
    entries.push(['Esc', tr(lang, '저장 슬롯 닫기', 'Close save slots')]);
    groups = [[tr(lang, '저장 슬롯', 'Save slots'), entries]];
  } else if (snapshot.hud?.finished) {
    groups = [[tr(lang, '게임 종료', 'Game over'), [
      ['r / R', tr(lang, '다시 시작', 'Restart')],
      ['Esc', tr(lang, '메뉴', 'Menu')],
    ]]];
  } else if (inspectingVehicle(snapshot.list)) {
    groups = [[snapshot.list.title || tr(lang, '차량 정비', 'Vehicle inspection'), screenBindings(lang, snapshot)]];
  } else if (scenarioMoveChoices(snapshot)) {
    groups = [[tr(lang, '현재 선택지', 'Current choices'), screenBindings(lang, snapshot)]];
  } else if (snapshot.mode === 'move' && snapshot.map && !snapshot.list) {
    groups = keys ? gameplayBindings(lang, snapshot, cb) : scenarioGuide(lang, snapshot, cb.bindings);
  } else {
    groups = [[snapshot.list?.title || tr(lang, '현재 화면', 'Current screen'), screenBindings(lang, snapshot, cb.projection)]];
  }
  groups.push([tr(lang, '웹 조작', 'Browser controls'), webShortcuts(lang, watch).filter(([key]) => !cb.textOnly || key !== 'F6')]);
  const edit = keys && !watch && cb.onBindings && groups.some(([, entries]) => entries.some(([, , id]) => editableBinding(id)));
  const signature = JSON.stringify([title, keys, groups, Boolean(edit)]);
  const previous = openHelp.get(modal);
  if (previous?.signature === signature) {
    previous.close = cb.onClose;
    return;
  }
  const active = { signature, close: cb.onClose };
  openHelp.set(modal, active);
  modal.hidden = false;
  modal.textContent = '';
  const card = el('div', 'dialog-card dialog-card-wide help-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-label', title);
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', title));
  const grid = el('div', 'help-grid');
  const sections = [];
  const buttons = [];
  for (const [caption, entries] of groups) {
    if (!entries.length) continue;
    const heading = el('h3', 'help-heading', caption);
    grid.appendChild(heading);
    const rows = [];
    for (const [key, label, id] of entries) {
      const bind = edit && editableBinding(id);
      const row = el(bind ? 'button' : 'div', 'help-row');
      if (bind) {
        row.type = 'button';
        row.setAttribute('data-binding', id);
        if (cb.bindings && Object.hasOwn(cb.bindings, id)) row.setAttribute('data-modified', 'true');
        buttons.push({ button: row, id, label });
      }
      row.appendChild(el('kbd', 'action-key', key));
      row.appendChild(el('span', '', label));
      grid.appendChild(row);
      rows.push([row, key, label]);
    }
    sections.push([heading, rows]);
  }
  const filter = keys && !watch ? addHelpFilter(card, grid, lang, sections) : null;
  if (edit) bindingEditor(card, active, buttons, filter, lang, cb);
  card.appendChild(grid);
  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'Esc 닫기', 'Esc Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => active.close?.());
  card.appendChild(closeBtn);
  modal.appendChild(card);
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
  if (open && (cb?.role === 'watch' || (mode === 'bn' && (cb?.scenario || cb?.snapshot?.overmap_mini?.kind === 'scenario')))) {
    renderScenarioHelp(helpModal, lang, { ...cb, textOnly });
    return;
  }
  openHelp.delete(helpModal);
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
  const survivorKeys = cb?.scenario ? [
    ['M', tr(lang, '임무', 'Missions')],
    ['"', tr(lang, '주변 생존자와 대화', 'Talk to a nearby survivor')],
  ] : [];
  const entries = mode === 'bn'
    ? [
        ['hjklyubn / 1-9', tr(lang, '8방향 이동 (방향키/넘패드)', '8-way move (Arrows/Numpad)')],
        ['. / 5', tr(lang, '대기 (운전 중 제동)', 'Wait (brake when driving)')],
        ['> / <', tr(lang, '계단 내려가기 / 올라가기', 'Stairs down / up')],
        ['i', tr(lang, '소지품 (상호작용 목록)', 'Inventory (interactive list)')],
        ['g / ,', tr(lang, '주변 줍기', 'Pick up / Nearby')],
        ['x / ; / e', tr(lang, '살펴보기 / 조사 모드', 'Look / Examine')],
        ['m', tr(lang, '오버맵', 'Overmap')],
        ['@', tr(lang, '캐릭터 정보 (6-박스)', 'Character sheet (6-box)')],
        ['&', tr(lang, '제작', 'Crafting')],
        ['* / s', tr(lang, '건설 / 거점', 'Construction / Homestead')],
        ['f / t', tr(lang, '조준 / 발사', 'Aim / Fire')],
        ['B', tr(lang, '전술', 'Tactics')],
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
        ['F1', tr(lang, '도움말 열기/닫기', 'Toggle help')],
        ['F2', tr(lang, '한국어 / 영어 전환', 'Toggle KO / EN')],
        ['F3', tr(lang, '저장 슬롯 열기/닫기', 'Toggle save slots')],
        ['F5', tr(lang, '카메라 추적 / 고정', 'Follow / Fixed camera')],
        ['F6', tr(lang, '타일셋 순환 전환', 'Cycle tileset')],
        ['Home', tr(lang, '카메라 중앙 정렬', 'Center camera')],
        ['}', tr(lang, '사이드바 스타일 순환', 'Cycle sidebar style')],
        ['!', tr(lang, '걷기 / 달리기 전환', 'Toggle Walk / Run')],
        ['i / ; / ,', tr(lang, '소지품 / 휴대품 / 주변', 'Inventory / Carried / Nearby')],
        ['* / + / m', tr(lang, '조준 / 제작 / 오버맵', 'Aim / Craft / Overmap')],
        ...survivorKeys,
        ['@ / % / |', tr(lang, '전술 / 캐릭터 / 건설', 'Tactics / Character / Build')],
        ['o / c / .', tr(lang, '문 열기 / 닫기 / 대기', 'Open / Close / Wait')],
        ['P', tr(lang, '저장', 'Save')],
        ['Esc', tr(lang, '뒤로', 'Back')],
      ];
  for (const [k, desc] of entries) {
    if (textOnly && k === 'F6') continue;
    const row = el('div', 'help-row');
    row.appendChild(el('span', 'action-key', k));
    row.appendChild(el('span', '', desc));
    grid.appendChild(row);
  }
  card.appendChild(grid);
  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'Esc 닫기', 'Esc Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => cb?.onClose?.());
  card.appendChild(closeBtn);
  helpModal.appendChild(card);
}

/** `to_string_clipped`: the largest unit alone, with the units aligned. */
export function messageAge(seconds, lang) {
  const [size, ko, en] = [
    [91 * 86400, '계절', 'season'], [7 * 86400, '주', 'week'], [86400, '일', 'day'],
    [3600, '시간', 'hour'], [60, '분', 'minute'], [1, '초', 'second'],
  ].find(([unit]) => seconds >= unit) ?? [1, '초', 'second'];
  const n = Math.floor(Math.max(0, seconds) / size);
  return isKorean(lang) ? `${n}${ko}` : `${n} ${(n === 1 ? en : en + 's').padStart(7)}`;
}

// BN `msg_type_and_names`, for the tones that a message has here.
const MESSAGE_TYPES = {
  good: ['good', '긍정적'],
  danger: ['bad', '부정적'],
  warn: ['warning', '경고'],
  info: ['info', '정보'],
  plain: ['neutral', '일반'],
};

/** `Messages::dialog::do_filter`: a text, or a type and a colon before it. */
export function messageMatches(entry, query) {
  const colon = query.indexOf(':');
  const name = query.slice(0, Math.max(colon, 0)).trim().toLowerCase();
  const type = Object.keys(MESSAGE_TYPES).find(tone => MESSAGE_TYPES[tone].includes(name));
  if (type && (entry.tone ?? 'plain') !== type) return false;
  const text = String(entry.text ?? '') + (entry.count > 1 ? ` x ${entry.count}` : '');
  return text.toLowerCase().includes(query.slice(colon + 1).trim().toLowerCase());
}

export function renderLogModal(logModal, open, entries, lang, approxActive, handlers) {
  if (!logModal) return;
  if (!open) {
    logModal.hidden = true;
    logModal.textContent = '';
    return;
  }
  // A new message draws the window again, also while the player types.
  const typed = logModal.querySelector('#log-filter');
  const editing = typed && document.activeElement === typed && [typed.selectionStart, typed.selectionEnd];
  const query = typed?.value ?? '';
  logModal.hidden = false;
  logModal.textContent = '';

  const card = el('div', 'dialog-card dialog-card-wide log-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  const logKey = handlers?.keymap === 'crt' ? '' : ' (P)';
  card.appendChild(el('h2', 'dialog-title', tr(lang, '메시지 기록', 'Message Log') + logKey));

  const ul = el('ul', 'log-modal-list');
  const list = Array.isArray(entries) ? entries : [];
  const show = text => {
    ul.textContent = '';
    const found = list.filter(entry => messageMatches(entry, text)).slice(-MAX_MODAL_DOM_ROWS);
    if (found.length === 0) {
      ul.appendChild(el('li', 'muted', list.length
        ? tr(lang, '일치하는 메시지가 없습니다.', 'No matching messages.')
        : tr(lang, '기록이 없습니다.', 'No messages yet.')));
    }
    let before = '';
    for (const entry of found) {
      const li = document.createElement('li');
      if (typeof handlers?.now === 'number' && typeof entry.at === 'number') {
        // `Messages::dialog::show` writes an age once for each moment.
        const age = messageAge(handlers.now - entry.at, lang);
        li.appendChild(el('span', 'log-age bn-fg-lblue', age === before ? '' : age));
        before = age;
      }
      const tone = entry.tone ? safeTone(entry.tone) : 'plain';
      li.className = tone === 'plain' ? '' : `log-${tone}`;
      const message = warningKeys(String(entry.text ?? ''), handlers?.bindings);
      li.appendChild(el('span', '', redactApproxClockText(message, approxActive)));
      if (typeof entry.count === 'number' && entry.count > 1) {
        li.appendChild(el('span', 'log-count', ` x ${entry.count}`));
      }
      ul.appendChild(li);
    }
    ul.scrollTop = ul.scrollHeight;
  };
  card.appendChild(ul);

  const filter = el('input', 'help-filter');
  filter.type = 'search';
  filter.id = 'log-filter';
  filter.autocomplete = 'off';
  filter.maxLength = 80;
  filter.value = query;
  filter.placeholder = tr(lang, '/ 검색 (예: 부정적:출혈)', '/ to filter (bad:bleed)');
  filter.setAttribute('aria-label', tr(lang, '메시지 검색', 'Filter messages'));
  filter.addEventListener('input', () => show(filter.value));
  card.appendChild(filter);

  const closeKey = handlers?.keymap === 'crt' ? 'Esc' : 'Esc / P';
  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', closeKey + tr(lang, ' 닫기', ' Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', () => handlers?.onClose?.());
  card.appendChild(closeBtn);
  logModal.appendChild(card);
  show(query);
  if (editing) {
    filter.focus();
    filter.setSelectionRange(...editing);
  }
}

// src/action.cpp::handle_action_menu gives each group its order. The labels
// here are independent of the wire commands, which also serve older saves.
const ACTION_GROUPS = [
  ['look', '보기', 'Look', [
    ['look', '둘러보기', 'Look around'],
    ['peek', '모퉁이 너머 엿보기', 'Peek around a corner'],
    ['listitems', '주변 물품과 생물, 차량 목록', 'List nearby items, creatures and vehicles'],
    ['zones', '영역 설정', 'Manage zones'],
    ['map', '지도', 'Map'],
    ['sky', '하늘 보기', 'Look at the sky'],
  ]],
  ['interact', '상호작용', 'Interact', [
    ['examine', '주변 조사', 'Examine nearby terrain'],
    ['jump', '뛰어넘기', 'Jump'],
    ['smash', '강타', 'Smash'],
    ['LEVEL_DOWN', '아래층으로', 'Descend stairs'],
    ['LEVEL_UP', '위층으로', 'Ascend stairs'],
    ['open', '문 열기', 'Open door'],
    ['close', '문 닫기', 'Close door'],
    ['chat', '대화 또는 외치기', 'Chat or yell'],
    ['pickup', '한 칸에서 줍기', 'Pick up from one tile'],
    ['pickup_all', '주변 모든 칸에서 줍기', 'Pick up from nearby tiles'],
    ['grab', '붙잡기', 'Grab'],
    ['haul', '물품 끌기', 'Haul items'],
    ['butcher', '시체 해체', 'Butcher'],
    ['loot', '영역 행동', 'Zone activities'],
  ]],
  ['inventory', '소지품', 'Inventory', [
    ['inventory', '소지품 열기', 'Open inventory'],
    ['advinv', '고급 소지품 관리', 'Advanced inventory'],
    ['sort_armor', '옷 겹침 순서', 'Sort armor and clothing'],
    ['drop_adj', '옆 칸에 놓기', 'Drop in an adjacent tile'],
    ['drop', '버리기', 'Drop'],
    ['compare', '물품 비교', 'Compare items'],
    ['organize', '소지품 단축키 변경', 'Reassign inventory letters'],
    ['apply', '물품 사용', 'Apply or use item'],
    ['apply_wielded', '손에 든 물품 사용', 'Use wielded item'],
    ['wear', '착용', 'Wear'],
    ['take_off', '벗기', 'Take off'],
    ['eat', '먹기·마시기', 'Eat or drink'],
    ['read', '읽기', 'Read'],
    ['wield', '들기', 'Wield'],
    ['unload', '비우기', 'Unload'],
  ]],
  ['combat', '전투', 'Combat', [
    ['open_movement', '이동 방식', 'Movement mode'],
    ['fire', '사격', 'Fire'],
    ['reload_item', '재장전', 'Reload'],
    ['cast_spell', '주문 시전', 'Cast a spell'],
    ['select_fire_mode', '사격 모드 전환', 'Change fire mode'],
    ['select_default_ammo', '기본 탄약 선택', 'Select default ammo'],
    ['throw', '던지기', 'Throw'],
    ['pick_style', '무술 선택', 'Select martial arts style'],
    ['auto_travel_mode', '자동 이동 모드 전환', 'Toggle auto travel mode'],
    ['safemode', '안전모드 전환', 'Toggle safe mode'],
    ['ignore_enemy', '주변 적 무시', 'Ignore nearby enemy'],
    ['autoattack', '자동공격', 'Autoattack'],
  ]],
  ['craft', '제작', 'Craft', [
    ['craft', '물품 제작', 'Craft items'],
    ['recraft', '가장 최근에 한 제작 반복하기', 'Recraft last recipe'],
    ['construct', '건설', 'Construction'],
    ['disassemble', '물건 분해하기', 'Disassemble items'],
  ]],
  ['info', '정보', 'Info', [
    ['player_data', '캐릭터 정보', 'Player info'],
    ['missions', '임무', 'Missions'],
    ['scores', '도전과제·통계·죽인 목록', 'Achievements, scores and kills'],
    ['factions', '팩션', 'Factions'],
    ['morale', '의욕', 'Morale'],
    ['messages', '메시지 기록', 'Message log'],
    ['diary', '일지', 'Diary'],
  ]],
  ['misc', '잡다', 'Misc', [
    ['wait', '기다리기', 'Wait'],
    ['sleep', '수면', 'Sleep'],
    ['bionics', '바이오닉', 'Bionics'],
    ['mutations', '변이', 'Mutations'],
    ['perks', '특전', 'Perks'],
    ['control_vehicle', '차량 조종', 'Control vehicle'],
    ['item_action_menu', '물품 행동 메뉴', 'Item action menu'],
    ['zoom_out', '축소', 'Zoom out'],
    ['zoom_in', '확대', 'Zoom in'],
    ['toggle_pixel_minimap', '미니맵 전환', 'Toggle minimap'],
    ['toggle_panel_adm', '사이드바 설정', 'Sidebar options'],
  ]],
];

// Suggestions share their labels, binding overrides and commands with the
// corresponding submenu. Only known BN actions can become shortcuts.
const ACTION_BY_ID = new Map(ACTION_GROUPS.flatMap(group => group[3].map(entry => [entry[0], entry])));

// Some server menus are only offered in specific situations. Keep them
// reachable without advertising a replay letter as a BN keyboard shortcut.
const EXTRA_PANELS = {
  interact: ['orders', 'companion-gear', 'terminal', 'animals', 'arrest-order', 'water-extract'],
  inventory: ['containers', 'put-in', 'tool-mods'],
  combat: ['throws', 'vehicle-turrets'],
  craft: ['unfinished-craft', 'work'],
  info: ['statistics', 'dormant-effects', 'blood-analysis'],
  misc: ['distractions', 'body-powers', 'vehicle-devices', 'sleep-question', 'minirose', 'translocator'],
};
const EXTRA_ACTIONS = { look: ['#'], interact: ['&'], combat: ['!', '/', 'f'], info: ['?'], misc: ['^', '.'] };

function boundAction(snapshot, lang, [id, ko, en], bindings) {
  const binding = bnAction(id, snapshot, bindings);
  if (!binding) return null;
  const { key, command: pick, action: local } = binding;
  if (pick?.cmd === 'panel' && !snapshot.actions.some(row => row.pick?.id === pick.id)) return null;
  return { id, key, label: tr(lang, ko, en), pick, local };
}

/** One entry of the menu, for a front end part that names an action. */
export function gameAction(id, snapshot, lang, bindings) {
  const entry = ACTION_BY_ID.get(id);
  return entry ? boundAction(snapshot, lang, entry, bindings) : null;
}

/** The active level of the menu, shared by pointer and keyboard navigation. */
export function buildActionMenuItems(snapshot, lang, category = '', keymap = 'bn', bindings) {
  const actions = Array.isArray(snapshot?.actions) ? snapshot.actions : [];
  // The shared snapshot also carries CRT's reload and unload commands.
  // Only offer actions with a binding in the active BN TARGET context.
  if (keymap === 'bn' && snapshot?.mode === 'aim' && snapshot.overmap_mini?.kind === 'scenario') {
    return actions.filter(item => contextKey(item.key, snapshot));
  }
  // Keep prompts (including theft, blocked stairs and driving) contextual.
  if (keymap !== 'bn' || !snapshot?.map || snapshot.mode !== 'move' || !bnAction('action_menu', snapshot)
    || !actions.length || actions.some(row => row.pick?.cmd === 'key')) return actions;
  if (snapshot.question || snapshot.editing || snapshot.status?.slots?.selected != null
    || snapshot.status?.route) return [];

  const bind = entry => boundAction(snapshot, lang, entry, bindings);
  const group = ACTION_GROUPS.find(([id]) => id === category);
  if (!group) {
    const items = [];
    const suggested = new Set(Array.isArray(snapshot.suggested_actions) ? snapshot.suggested_actions : []);
    if (snapshot.hud?.vehicle_hud) suggested.add('control_vehicle');
    for (const id of suggested) {
      const entry = ACTION_BY_ID.get(id);
      if (entry) items.push(bind(entry));
    }
    // Keep warnings and companion information from the server's stair rows.
    for (const [id, key] of [['LEVEL_UP', ']'], ['LEVEL_DOWN', '[']]) {
      const row = actions.find(action => action.pick?.cmd === 'open' && action.pick.key === key);
      if (row && !suggested.has(id)) items.push(bind([id, row.label, row.label]));
    }
    // uilist assigns free numbers to the unnamed category shortcuts.
    ACTION_GROUPS.forEach(([id, ko, en], i) => {
      items.push({ category: id, key: String(i + 1), label: tr(lang, ko, en) + '…' });
    });
    items.push(bind(['save', '저장 후 종료', 'Save and quit']), bind(['help', '도움말…', 'Help…']));
    return items.filter(Boolean);
  }
  const items = group[3].map(bind).filter(Boolean);
  for (const row of actions) {
    const { pick } = row;
    if (pick?.cmd === 'panel') {
      if (!EXTRA_PANELS[category]?.includes(pick.id) || items.some(item => item.pick?.id === pick.id)) continue;
    } else if (pick?.cmd !== 'open' || !EXTRA_ACTIONS[category]?.includes(pick.key)) continue;
    const label = pick.key === '!' && snapshot.hud?.pace?.by === 'running'
      ? tr(lang, '걷기', 'Walk') : row.label;
    items.push({ label, pick, key: null });
  }
  items.push({ back: true, key: 'Esc', label: tr(lang, '뒤로…', 'Back…') });
  return items;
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

  const card = el('div', 'dialog-card bn-action-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  const group = ACTION_GROUPS.find(([id]) => id === handlers?.category);
  const title = tr(lang, '행동', 'Actions') + (group ? ' · ' + tr(lang, group[1], group[2]) : '');
  card.setAttribute('aria-label', title);
  card.appendChild(el('h2', 'dialog-title', title));

  const listWrap = el('div', 'action-menu-list');
  const actions = buildActionMenuItems(snapshot, lang, handlers?.category, handlers?.keymap, handlers?.bindings);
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
      if (item.category) btn.setAttribute('aria-haspopup', 'menu');
      if (idx === selectedIndex) btn.setAttribute('aria-current', 'true');
      const key = item.key === ' ' ? 'Space' : item.key;
      const direct = snapshot.overmap_mini?.kind === 'scenario';
      btn.appendChild(el('span', 'action-key', key ? (direct ? key : formatShortcut(key, actions)) : ''));
      btn.appendChild(el('span', '', item.label ?? ''));
      btn.addEventListener('click', () => {
        if (!canMutate) return;
        if (handlers?.onPick) handlers.onPick(item);
        else if (item.pick) handlers?.onCommand?.(item.pick);
      });
      listWrap.appendChild(btn);
    });
  }
  card.appendChild(listWrap);
  if (!group) {
    const closeBtn = el('button', 'control-btn dialog-btn', tr(lang, 'Esc 닫기', 'Esc Close'));
    closeBtn.type = 'button';
    closeBtn.addEventListener('click', () => handlers?.onClose?.());
    card.appendChild(closeBtn);
  }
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
  if (zoomVal) zoomVal.textContent = `${state.zoomWidth ?? 32}px`;
  const steps = menuModal.querySelector('#menu-zoom-steps');
  if (steps) steps.value = String(prefs?.zoom_steps ?? 1);
  const edgeScroll = menuModal.querySelector('#menu-edge-scroll');
  if (edgeScroll) edgeScroll.value = String(prefs?.edge_scroll ?? DEFAULT_EDGE_SCROLL);
  const autoSelect = menuModal.querySelector('#menu-auto-select-target');
  if (autoSelect) {
    const enabled = prefs?.auto_select_target !== false;
    autoSelect.textContent = enabled ? tr(lang, '켬', 'On') : tr(lang, '끔', 'Off');
    autoSelect.setAttribute('aria-pressed', String(enabled));
  }

  for (const id of Object.keys(TEXT_COLORS)) {
    const color = menuModal.querySelector(`#menu-color-${id}`);
    if (color) color.value = prefs?.colors?.[id] ?? '';
  }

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

  const game = state.snapshot;
  const interactive = canMutate && hasSnapshot && !game.question && slots?.selected == null;
  const available = id => game?.actions?.some(row => row.pick?.cmd === 'panel' && row.pick.id === id);
  // BN puts help, configuration and game actions before saving. Keep the
  // server's account and save-slot controls together below the game menu.
  const separateBindings = (state.keymapMode ?? state.prefs?.keymap) !== 'crt' && bnAction('HELP_KEYBINDINGS', game);
  // `handle_main_menu` numbers its entries. The numbers of the managers that
  // CRT has no page for stay free, so the others keep the key BN gives them.
  const bn = separateBindings && game.overmap_mini?.kind === 'scenario';
  const items = separateBindings ? [
    { key: '0', label: tr(lang, '도움말 보기', 'View Help'), submenu: true, run: handlers.onHelp },
    { key: bn ? '1' : '?', label: tr(lang, '단축키 설정', 'Display keybindings menu'), submenu: true, run: handlers.onKeybindings },
  ] : [
    { key: '?', label: tr(lang, '도움말과 단축키', 'Help and keybindings'), submenu: true, run: handlers.onHelp },
  ];
  items.push({ key: bn ? '2' : 'o', label: tr(lang, '설정', 'Options'), submenu: true, run: handlers.onOpenOptions });
  for (const [id, key, ko, en] of [
    ['pickup-rules', bn ? '3' : '1', '자동줍기 관리자', 'Autopickup manager'],
    ['auto_notes', bn ? '4' : 'n', '자동 메모 관리자', 'Auto notes manager'],
    ['safe_mode', bn ? '5' : '2', '안전모드 관리자', 'Safe Mode manager'],
    ['distractions', bn ? '6' : '4', '작업 중단 설정 관리자', 'Distractions manager'],
    ['colors', bn ? '7' : 'c', '색상 관리자', 'Color manager'],
    ['world-mods', bn ? '8' : '3', '활성화된 모드 목록', 'Active World Mods'],
  ]) {
    if (id === 'colors') {
      items.push({ key, label: tr(lang, ko, en), submenu: true, run: handlers.onColors });
    } else if (interactive && available(id)) {
      items.push({ key, label: tr(lang, ko, en), submenu: true, run: () => handlers.onPanel?.(id) });
    }
  }
  if (interactive && game.map && game.mode === 'move') {
    items.push({ key: bn ? '9' : 'a', label: tr(lang, '행동 메뉴', 'Action Menu'), submenu: true, run: handlers.onActions });
  }
  items.push(
    { key: bn ? 'a' : 's', label: tr(lang, `빠른 저장 (#${activeSlot + 1})`, `Quicksave (#${activeSlot + 1})`),
      disabled: !canMutate || !hasSnapshot || isDead(game), run: handlers.onSave },
  );
  if (interactive && !game.hud?.finished && !showLobby) {
    items.push({ key: 'S', label: tr(lang, '저장 후 나가기', 'Save and Quit'), run: handlers.onSaveQuit });
  }
  items.push(
    { key: 'P', label: tr(lang, '메시지 기록', 'Message log'), section: true, run: handlers.onLog },
    { key: 'F3', label: tr(lang, '저장 슬롯', 'Save slots'), disabled: !canMutate || !hasSnapshot, run: handlers.onSlots },
    { key: 'l', label: tr(lang, '불러오기', 'Load'), disabled: !canMutate || !hasSnapshot || !canLoad, run: handlers.onLoad },
  );
  if (showLobby) items.push({ key: 'b', label: tr(lang, '로비로 돌아가기', 'Return to lobby'), run: handlers.onLobby });
  if (showLogout) items.push({ key: 'x', label: tr(lang, '로그아웃', 'Logout'), run: handlers.onLogout });
  items.push({ key: 'r', label: tr(lang, '다시 시작', 'Restart'), disabled: !canMutate || !hasSnapshot, cls: 'bn-fg-yellow', run: handlers.onRestart });
  const quitLabel = showLobby && !game?.hud?.finished
    ? tr(lang, '저장 후 종료', 'Save and quit') : tr(lang, '종료', 'Quit');
  items.push({ key: 'q', label: quitLabel, disabled: !canMutate || !hasSnapshot, cls: 'bn-fg-red', run: handlers.onQuit });
  items.push({ key: 'Esc', label: tr(lang, '게임으로 돌아가기', 'Resume'), section: true, run: handlers.onResume });
  return items;
}

/**
 * `options_manager::show`: up and down choose a row, left and right change its
 * value. Returns whether the key belongs to the options window.
 */
export function moveOption(menuModal, key) {
  const rows = [...menuModal.querySelectorAll('.menu-field')];
  if (!rows.length) return false;
  const at = Math.max(0, rows.findIndex(row => row.classList.contains('selected')));
  const step = { ArrowUp: -1, k: -1, ArrowDown: 1, j: 1 }[key];
  if (step) {
    const row = rows[(at + step + rows.length) % rows.length];
    row.querySelector('select, input, button')?.focus();
    return true;
  }
  const control = rows[at].querySelector('select, input');
  if ((key === 'R' || key === 'r') && control?.id.startsWith('menu-color-')) {
    control.value = '';
    control.dispatchEvent(new Event('change'));
    return true;
  }
  const change = { ArrowLeft: -1, h: -1, ArrowRight: 1, l: 1, Enter: 1 }[key];
  if (!change) return false;
  if (!control) {
    const buttons = [...rows[at].querySelectorAll('button')];
    (change < 0 ? buttons[0] : buttons.at(-1))?.click();
  } else if (control.tagName === 'SELECT') {
    const count = control.options.length;
    if (count) control.selectedIndex = (control.selectedIndex + change + count) % count;
    control.dispatchEvent(new Event('change'));
  } else {
    if (change < 0) control.stepDown(); else control.stepUp();
    control.dispatchEvent(new Event('input'));
  }
  return true;
}

/** The tabs of the settings that stay in this browser. */
export const OPTION_TABS = ['ui', 'gfx', 'audio', 'colors'];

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
  if (state.menuView === 'sidebar') {
    menuModal.hidden = false;
    menuModal.dataset.structKey = '';
    renderSidebarOptions(menuModal, { prefs: { ...state.prefs, language: lang }, cursor: state.sidebarCursor }, handlers);
    return;
  }
  const view = state.menuView === 'options' ? 'options' : 'pause';
  const tab = OPTION_TABS.includes(state.optionsTab) ? state.optionsTab : 'ui';
  const menuIndex = Number.isInteger(state.menuIndex) ? state.menuIndex : 0;

  menuModal.hidden = false;

  if (view === 'pause') {
    menuModal.dataset.structKey = '';
    menuModal.textContent = '';
    const card = el('div', 'dialog-card bn-pause-card');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    const title = tr(lang, '메인 메뉴', 'MAIN MENU');
    card.setAttribute('aria-label', title);
    card.appendChild(el('h2', 'dialog-title', title));

    const list = el('div', 'bn-pause-list');
    const items = buildPauseMenuItems(state, handlers);
    items.forEach((item, idx) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bn-pause-row${idx === menuIndex ? ' selected' : ''}${item.section ? ' section' : ''} ${item.cls ?? ''}`.trim();
      if (item.submenu) btn.setAttribute('aria-haspopup', 'dialog');
      if (idx === menuIndex) btn.setAttribute('aria-current', 'true');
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
  const binding = (id, fallback) => state.keymapMode === 'bn' && canSendCommand(state.role)
    ? bnAction(id, state.snapshot, state.prefs?.bindings)?.key ?? fallback : fallback;
  const layoutKey = binding('toggle_panel_adm', '}');
  const centerKey = binding('center', 'Home');
  const gameTab = Boolean(state.snapshot?.actions?.some(row => row.pick?.cmd === 'panel' && row.pick.id === 'options'));
  const structKey = `options|${lang}|${tab}|${state.textOnly ? 1 : 0}|${packCount}|${layoutKey}|${centerKey}|${gameTab}`;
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

  const about = el('div', 'bn-opt-help');
  card.appendChild(about);
  const tabs = el('div', 'bn-opt-tabs');
  for (const [id, label] of [
    ['ui', tr(lang, '인터페이스', 'Interface')],
    ['gfx', tr(lang, '그래픽', 'Graphics')],
    ['audio', tr(lang, '오디오 / 조작', 'Audio / Keys')],
    ['colors', tr(lang, '색상', 'Colors')],
  ]) {
    const tBtn = el('button', `bn-opt-tab${tab === id ? ' active' : ''}`, label);
    tBtn.type = 'button';
    tBtn.addEventListener('click', () => handlers.onOptionsTab?.(id));
    tabs.appendChild(tBtn);
  }
  // What the game keeps in its save: General, Current world and Debug.
  if (gameTab && handlers.onGameOptions && canSendCommand(state.role)) {
    const game = el('button', 'bn-opt-tab', tr(lang, '게임', 'Game'));
    game.type = 'button';
    game.addEventListener('click', handlers.onGameOptions);
    tabs.prepend(game);
  }
  card.appendChild(tabs);

  const body = el('div', 'bn-opt-body');
  const fields = [];
  const choose = row => {
    for (const field of fields) field.row.className = 'menu-field' + (field.row === row ? ' selected' : '');
    about.textContent = fields.find(field => field.row === row)?.help ?? '';
  };
  const addField = (label, control, help = '', color = '') => {
    const row = el('div', 'menu-field');
    fields.push({ row, help });
    row.addEventListener('focusin', () => choose(row));
    row.addEventListener('pointerenter', () => choose(row));
    const caption = el(control.id ? 'label' : 'span', 'menu-field-label', color ? '' : label);
    if (color) caption.appendChild(el('span', `bn-fg-${color}`, label));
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
    addField(tr(lang, '언어 (F2)', 'Language (F2)'), langSel,
      tr(lang, '언어 변경', 'Switch Language.'));

    const sideSel = document.createElement('select');
    sideSel.id = 'menu-sidebar-style';
    sideSel.className = 'control-select menu-select';
    sideSel.addEventListener('change', () => handlers.onSidebarStyle?.(sideSel.value));
    addField(tr(lang, '사이드바 스타일', 'Sidebar Style') + keyHint(layoutKey), sideSel,
      tr(lang, '오른쪽 상태창의 배치를 바꿉니다.', 'Choose the layout of the sidebar.'));

    const stripBtn = el('button', 'control-btn', '');
    stripBtn.id = 'menu-utility-toggle';
    stripBtn.type = 'button';
    stripBtn.addEventListener('click', () => handlers.onToggleUtilityBar?.());
    addField(tr(lang, '상단 도구줄', 'Utility Bar'), stripBtn,
      tr(lang, '화면 위에 도구 단추를 표시합니다.', 'Show the row of tools at the top.'));

    if (canSendCommand(state.role) && state.snapshot?.overmap_mini?.kind === 'scenario') {
      const edgeScroll = el('select', 'control-select menu-select');
      edgeScroll.id = 'menu-edge-scroll';
      const rates = [tr(lang, '사용 안함', 'Disabled'), tr(lang, '느림', 'Slow'),
        tr(lang, '보통', 'Normal'), tr(lang, '빠름', 'Fast')];
      EDGE_SCROLL_RATES.forEach((rate, index) => {
        const option = el('option', '', rates[index]);
        option.value = String(rate);
        edgeScroll.appendChild(option);
      });
      edgeScroll.addEventListener('change', () => handlers.onEdgeScroll?.(Number(edgeScroll.value)));
      addField(tr(lang, '엣지 스크롤', 'Edge scrolling'), edgeScroll,
      tr(lang, '마우스로 가장자리에서 스크롤 할 수 있습니다.', 'Edge scrolling with the mouse.'));

      const autoSelect = el('button', 'control-btn', '');
      autoSelect.id = 'menu-auto-select-target';
      autoSelect.type = 'button';
      autoSelect.addEventListener('click', () => handlers.onAutoSelectTarget?.());
      addField(tr(lang, '가능한 대상이 하나면 자동 선택', 'Auto-select a single valid target'), autoSelect,
        tr(lang, '이 설정을 켜면 방향을 지정하는 특정 행동 ("조사", "열기", "줍기")은 만약 해당 행동이 가능한 대상이 하나일 경우 해당 대상을 자동으로 선택합니다.',
          'If true, directional actions ( like "Examine", "Open", "Pickup" ) will autoselect an adjacent tile if there is exactly one valid target.'));
    }
  } else if (tab === 'gfx') {
    if (!state.textOnly) {
      const tilesetSel = document.createElement('select');
      tilesetSel.id = 'menu-tileset-select';
      tilesetSel.className = 'control-select menu-select';
      tilesetSel.addEventListener('change', () => handlers.onTileset?.(tilesetSel.value));
      addField(tr(lang, '타일셋 (F6)', 'Tileset (F6)'), tilesetSel,
        tr(lang, '사용하고 싶은 타일셋을 선택할 수 있습니다.', 'Choose the tileset you want to use.'));
    }

    const zoomGroup = el('div', 'control-group');
    const zOut = el('button', 'control-btn icon-btn', '−');
    labelControl(zOut, tr(lang, '축소', 'Zoom out'));
    zOut.id = 'menu-zoom-out';
    zOut.type = 'button';
    zOut.addEventListener('click', () => handlers.onZoomOut?.());
    const zVal = el('span', 'zoom-readout mono', '');
    zVal.id = 'menu-zoom-value';
    const zIn = el('button', 'control-btn icon-btn', '+');
    labelControl(zIn, tr(lang, '확대', 'Zoom in'));
    zIn.id = 'menu-zoom-in';
    zIn.type = 'button';
    zIn.addEventListener('click', () => handlers.onZoomIn?.());
    zoomGroup.appendChild(zOut);
    zoomGroup.appendChild(zVal);
    zoomGroup.appendChild(zIn);
    addField(tr(lang, '확대 / 축소', 'Zoom'), zoomGroup,
      tr(lang, '지도 타일의 크기를 바꿉니다.', 'Change the size of the map tiles.'));

    const steps = document.createElement('select');
    steps.id = 'menu-zoom-steps';
    steps.className = 'control-select menu-select';
    for (let value = 1; value <= MAX_ZOOM_STEPS; value++) {
      const option = el('option', '', String(value));
      option.value = String(value);
      steps.appendChild(option);
    }
    steps.addEventListener('change', () => handlers.onZoomSteps?.(Number(steps.value)));
    addField(tr(lang, '두 배 확대까지의 단계 수', 'Zoom steps per doubling'), steps,
      tr(lang, '확대 수준별 단계입니다.', 'Number of steps between zoom levels.'));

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
    addField(tr(lang, '카메라', 'Camera') + keyHint(centerKey ? 'F5 / ' + centerKey : 'F5'), camRow,
      tr(lang, '지도가 생존자를 따라갈지 정합니다.', 'Choose if the map follows the survivor.'));
  } else if (tab === 'colors') {
    // `color_manager::show_gui`: another color of the game for each name.
    for (const [id, name] of Object.entries(TEXT_COLORS)) {
      const select = el('select', 'control-select menu-select');
      select.id = `menu-color-${id}`;
      for (const [value, label] of [['', tr(lang, '기본값', 'Default')], ...Object.entries(TEXT_COLORS)]) {
        if (value === id) continue;
        const option = el('option', '', label);
        option.value = value;
        select.appendChild(option);
      }
      select.addEventListener('change', () => handlers.onColor?.(id, select.value));
      addField(name, select, tr(lang, '[R] 사용자 정의색 제거. 글자의 색만 바뀌고 타일 그림은 그대로입니다.',
        '[R] Remove custom color. This changes text, not the pictures of the tiles.'), id);
    }
  } else {
    const keySel = document.createElement('select');
    keySel.id = 'menu-keymap-select';
    keySel.className = 'control-select menu-select';
    keySel.addEventListener('change', () => handlers.onKeymapMode?.(keySel.value));
    addField(tr(lang, '키맵 모드', 'Keymap Mode'), keySel,
      tr(lang, '사용할 단축키 묶음을 고릅니다.', 'Choose the set of keys.'));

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
    addField(volume, volWrap,
      tr(lang, '게임에서 사용되는 효과음의 음량을 설정합니다.', 'Adjust the volume of sound effects being played by the game.'));

    if (packCount > 0) {
      const spSel = document.createElement('select');
      spSel.id = 'menu-soundpack-select';
      spSel.className = 'control-select menu-select';
      spSel.addEventListener('change', () => handlers.onSoundpack?.(spSel.value));
      addField(tr(lang, '사운드팩', 'Soundpack'), spSel,
        tr(lang, '사용하고 싶은 사운드팩을 선택할 수 있습니다.', 'Choose the soundpack you want to use.'));

      const musicBtn = document.createElement('button');
      musicBtn.id = 'menu-music-toggle';
      musicBtn.type = 'button';
      musicBtn.className = 'control-btn';
      musicBtn.addEventListener('click', () => handlers.onToggleMusic?.());
      addField(tr(lang, '배경 음악', 'Background Music'), musicBtn,
        tr(lang, '사운드팩의 배경 음악을 켜거나 끕니다.', 'Turn the music of the soundpack on or off.'));
    }
  }

  choose(fields[0]?.row);
  card.appendChild(body);

  const foot = el('div', 'modal-footer bn-legend-bar');
  const backBtn = document.createElement('button');
  backBtn.type = 'button';
  backBtn.className = 'legend-btn';
  backBtn.appendChild(el('span', 'bn-fg-yellow', '[Esc]'));
  backBtn.appendChild(el('span', '', ` ${tr(lang, '주 메뉴로', 'Back to menu')}`));
  backBtn.addEventListener('click', () => handlers.onBackToPause?.());
  foot.appendChild(backBtn);
  const tabHint = el('span', 'muted', tr(lang, '[↑/↓] 선택  [←/→] 값 변경  [Tab] 탭 전환',
    '[↑/↓] Choose  [←/→] Change value  [Tab] Switch tab'));
  foot.appendChild(tabHint);
  card.appendChild(foot);

  menuModal.appendChild(card);
  syncOptionsValues(menuModal, state);
}
