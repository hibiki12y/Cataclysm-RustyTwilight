/**
 * DOM panel renderers for HUD, sidebar, ListPanel, xterm-256 Screen,
 * save slot picker, and top-priority Question modal.
 *
 * Uses textContent everywhere (never innerHTML with game/mod data) so mod
 * strings containing markup cannot inject HTML or scripts.
 */

import {
  canSendCommand,
  cleanObjectiveLine,
  formatHudNeed,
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
  xtermColor,
  ZOOMS,
} from './protocol.js';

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
 * Formats Pace enum from view/snapshot.rs.
 * @param {any} pace
 * @param {'ko' | 'en'} lang
 * @returns {string}
 */
function formatPace(pace, lang) {
  if (!pace || typeof pace !== 'object') return '';
  switch (pace.by) {
    case 'running':
      return `${tr(lang, '달리기', 'Running')} ${pace.speed}`;
    case 'walking':
      return `${tr(lang, '걷기', 'Walking')} ${pace.speed}`;
    case 'passenger':
      return pace.speed
        ? `${tr(lang, '동승', 'Passenger')} ${pace.speed > 0 ? `+${pace.speed}` : pace.speed}`
        : tr(lang, '동승 중', 'Passenger');
    case 'driving': {
      const engine = pace.engine ? tr(lang, '시동 켬', 'ON') : tr(lang, '시동 끔', 'OFF');
      const spd = pace.speed > 0 ? `+${pace.speed}` : `${pace.speed}`;
      return `${tr(lang, '운전', 'Drive')} ${spd} · ${engine} · ${pace.charge}kJ`;
    }
    default:
      return '';
  }
}

/**
 * Formats a Screen Line (array of xterm-256 Spans) into a DocumentFragment.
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
    const fg = xtermColor(span?.fg);
    const bg = xtermColor(span?.bg);
    if (fg) node.style.color = fg;
    if (bg) node.style.backgroundColor = bg;
    frag.appendChild(node);
  }
  return frag;
}

export const MAX_MODAL_DOM_ROWS = 512;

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
 * Populates the tileset <select> once (defaulting to MSX++UnDeadPeopleEdition).
 * @param {HTMLSelectElement} select
 * @param {string[]} tilesets
 * @param {string} active
 */
export function syncTilesetOptions(select, tilesets, active) {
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
  if (select.value !== active) {
    select.value = active;
  }
}

/**
 * Populates the language <select> with all 13 BN locales, marking English fallbacks.
 * @param {HTMLSelectElement} select
 * @param {Array<{ id: string, name: string, available?: boolean }>} locales
 * @param {string} active
 */
export function syncLocaleOptions(select, locales, active) {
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
 * Updates top HUD bar and bottom footer bar.
 * @param {Record<string, HTMLElement>} els
 * @param {{
 *   snapshot: any,
 *   role: 'player' | 'watch',
 *   prefs: any,
 *   tilesets: string[],
 *   textOnly: boolean,
 *   locales: Array<{ id: string, name: string }>,
 *   lastRefused: string | null,
 *   connected: boolean,
 *   tilesetLoading: boolean,
 *   tilesetError: string | null,
 * }} state
 * @param {{
 *   onWalk: () => void,
 *   onStop: () => void,
 * }} handlers
 */
export function renderHud(els, state, handlers) {
  const { snapshot, role, prefs, tilesets, locales, lastRefused } = state;
  const lang = prefs.language;
  const canMutate = canSendCommand(role);

  els.appShell?.classList.toggle('is-watch', !canMutate);
  els.roleBadge.textContent = role === 'watch' ? tr(lang, '관전', 'WATCH') : tr(lang, '플레이', 'PLAYER');
  els.roleBadge.className = `badge ${role === 'watch' ? 'badge-watch' : 'badge-player'}`;

  syncTilesetOptions(/** @type {HTMLSelectElement} */ (els.tilesetSelect), tilesets, prefs.tileset);
  syncLocaleOptions(/** @type {HTMLSelectElement} */ (els.langSelect), locales, lang);
  els.tilesetSelect.title = tr(lang, '타일셋 (F6)', 'Tileset (F6)');
  els.langSelect.title = tr(lang, '언어 (F2: 한국어/영어 전환)', 'Language (F2: KO/EN toggle)');
  els.zoomOut.title = tr(lang, '축소', 'Zoom out');
  els.zoomIn.title = tr(lang, '확대', 'Zoom in');
  els.cameraToggle.title = tr(lang, '카메라 모드 (F5)', 'Camera mode (F5)');
  els.cameraCenter.title = tr(lang, '카메라 중앙 (Home)', 'Center camera (Home)');
  if (els.volumeControl) {
    els.volumeControl.title = tr(lang, '음량', 'Volume');
  }
  if (els.viewportPane) {
    els.viewportPane.setAttribute('aria-label', tr(lang, '게임 화면', 'Game viewport'));
  }
  els.zoomValue.textContent = `${ZOOMS[prefs.zoom] ?? 48}px`;
  els.cameraToggle.textContent = prefs.fixed_camera
    ? tr(lang, '고정 (F5)', 'Fixed (F5)')
    : tr(lang, '추적 (F5)', 'Follow (F5)');
  els.cameraCenter.textContent = tr(lang, '중앙', 'Center');
  els.volumeIcon.textContent = prefs.volume > 0 ? '♪' : '✕';
  if (/** @type {HTMLInputElement} */ (els.volumeSlider).value !== String(prefs.volume)) {
    /** @type {HTMLInputElement} */ (els.volumeSlider).value = String(prefs.volume);
  }

  if (!snapshot) {
    els.hudClock.textContent = '—';
    els.hudSeed.textContent = '';
    els.hudPace.textContent = '';
    els.hudObjective.textContent = state.connected
      ? tr(lang, '게임 상태를 불러오는 중…', 'Waiting for snapshot…')
      : tr(lang, '연결 대기 중…', 'Connecting…');
    els.hudWarnings.textContent = '';
    els.routeBar.hidden = true;
    return;
  }

  const hud = snapshot.hud;
  if (hud?.clock) {
    const c = hud.clock;
    const pad = (n) => String(n).padStart(2, '0');
    const day = isKorean(lang) ? `${c.day}일차` : `D${pad(c.day)}`;
    els.hudClock.textContent = `${day} ${pad(c.hour)}:${pad(c.minute)}:${pad(c.second)}`;
  } else if (hud?.approx_clock) {
    const a = hud.approx_clock;
    const pad = (n) => String(n).padStart(2, '0');
    const day = isKorean(lang) ? `${a.day}일차` : `D${pad(a.day)}`;
    els.hudClock.textContent = `${day} ${a.label}`;
  } else if (typeof hud?.countdown_seconds === 'number' && Number.isFinite(hud.countdown_seconds)) {
    const sec = Math.max(0, Math.trunc(hud.countdown_seconds));
    const mm = String(Math.floor(sec / 60)).padStart(2, '0');
    const ss = String(sec % 60).padStart(2, '0');
    els.hudClock.textContent = isKorean(lang) ? `남은 시간 ${mm}:${ss}` : `Time left ${mm}:${ss}`;
  } else {
    els.hudClock.textContent = '—';
  }
  els.hudSeed.textContent = hud?.seed != null ? `${tr(lang, '시드', 'SEED')} ${hud.seed}` : '';

  const hpVal = Number.isFinite(hud?.health?.value) ? hud.health.value : 0;
  const hpMax = Math.max(1, Number.isFinite(hud?.health?.max) ? hud.health.max : 1);
  const hpPct = Math.max(0, Math.min(100, Math.round((hpVal / hpMax) * 100)));
  if (hud?.vitals_only) {
    els.hpLabel.textContent = tr(lang, '급소', 'Vitals');
    els.hpValue.textContent = hud.worst_limb
      ? `${hpPct}% · ${hud.worst_limb.label} ${hud.worst_limb.value}/${hud.worst_limb.max}`
      : `${hpPct}%`;
    els.gaugeHp?.setAttribute('title', `${tr(lang, '급소', 'Vitals')} ${hpVal}/${hpMax}`);
  } else {
    els.hpLabel.textContent = tr(lang, '생명력', 'HP');
    els.hpValue.textContent = `${hpVal}/${hpMax}`;
    els.gaugeHp?.setAttribute('title', `${hpVal}/${hpMax}`);
  }
  els.hpFill.style.width = `${hpPct}%`;
  els.hpFill.className = `gauge-fill ${hpPct <= 25 ? 'fill-red' : 'fill-aqua'}`;

  if (hud?.stamina) {
    const stVal = Number.isFinite(hud.stamina.value) ? hud.stamina.value : 0;
    const stMax = Math.max(1, Number.isFinite(hud.stamina.max) && hud.stamina.max > 0 ? hud.stamina.max : 1);
    const stPct = Math.max(0, Math.min(100, Math.round((stVal / stMax) * 100)));
    els.gaugeStamina.hidden = false;
    els.staminaLabel.textContent = tr(lang, '지구력', 'STA');
    els.staminaValue.textContent = `${stPct}%`;
    els.gaugeStamina.title = `${stVal}/${stMax}`;
    els.staminaFill.style.width = `${stPct}%`;
  } else {
    els.gaugeStamina.hidden = true;
  }

  if (els.hudPower) {
    if (hud?.power && hud.power.max > 0) {
      els.hudPower.hidden = false;
      els.hudPower.textContent = `${tr(lang, '전력', 'PWR')} ${hud.power.value}/${hud.power.max}J`;
    } else {
      els.hudPower.hidden = true;
    }
  }
  if (els.hudMana) {
    if (hud?.mana && hud.mana.max > 0) {
      els.hudMana.hidden = false;
      els.hudMana.textContent = `${tr(lang, '마나', 'MP')} ${hud.mana.value}/${hud.mana.max}`;
    } else {
      els.hudMana.hidden = true;
    }
  }

  els.hudPace.textContent = formatPace(hud?.pace, lang);

  if (hud?.needs) {
    els.hudNeeds.hidden = false;
    const items = [
      [els.needHunger, formatHudNeed('hunger', hud.needs.hunger, lang, hud.needs.healthy_kcal)],
      [els.needThirst, formatHudNeed('thirst', hud.needs.thirst, lang)],
      [els.needFatigue, formatHudNeed('fatigue', hud.needs.fatigue, lang)],
    ];
    for (const [node, info] of items) {
      node.textContent = info.text;
      node.title = info.tooltip;
      node.className = `need-item mono${info.level === 'ok' ? '' : ` need-${info.level}`}`;
    }
  } else {
    els.hudNeeds.hidden = true;
  }

  const approxActive = Boolean(hud?.approx_clock && !hud?.clock);
  const rawObjective =
    plainLine(snapshot.screen?.objective).trim() ||
    plainLine(snapshot.screen?.body?.[0]?.line).trim();
  const objectiveLine = redactApproxClockText(cleanObjectiveLine(rawObjective), approxActive);
  els.hudObjective.textContent = objectiveLine;

  els.hudWarnings.textContent = '';
  const warnPairs = [
    [snapshot.grabbed, ''],
    [snapshot.flames, ''],
    [snapshot.trap, ''],
    [snapshot.injuries_alert, 'warn-amber'],
    [snapshot.blast_toll, 'warn-amber'],
    [snapshot.healing, 'warn-aqua'],
    [snapshot.guide, 'warn-aqua'],
    [snapshot.vehicle, 'warn-aqua'],
  ];
  for (const [text, extra] of warnPairs) {
    if (typeof text === 'string' && text.trim()) {
      els.hudWarnings.appendChild(el('span', `warning-pill ${extra}`.trim(), text.trim()));
    }
  }

  // Footer notice & route bar
  const refusedCode = snapshot.status?.refused ?? lastRefused;
  const rawNotice = plainLine(snapshot.screen?.notice).trim();
  const noticeLine =
    isTuiKeybindLine(rawNotice) || isRedundantVitalsNotice(rawNotice)
      ? ''
      : redactApproxClockText(rawNotice, approxActive);
  const rawFooterCandidate =
    snapshot.map && snapshot.mode === 'move'
      ? (snapshot.flames || snapshot.trap || snapshot.vehicle || hud?.message || '')
      : '';
  const rawMapFooter = typeof rawFooterCandidate === 'string' ? rawFooterCandidate.trim() : '';
  const mapFooter = isTuiKeybindLine(rawMapFooter)
    ? ''
    : redactApproxClockText(rawMapFooter, approxActive);
  let statusText = '';
  if (state.tilesetError) {
    statusText = state.tilesetError;
  } else if (refusedCode) {
    statusText = refusalText(refusedCode, lang);
  } else if (hud?.reported || !mapFooter) {
    statusText = noticeLine || mapFooter;
  } else {
    statusText = mapFooter;
  }
  els.noticeText.textContent = statusText;
  els.noticeText.className = `notice-text ${refusedCode || state.tilesetError ? 'is-refused' : ''}`;

  const route = snapshot.status?.route;
  if (role === 'watch') {
    els.hintText.textContent = tr(
      lang,
      '관전 모드 (읽기 전용): 마우스 호버로 칸을 살펴볼 수 있습니다.',
      'Watch mode (read-only): hover tiles to inspect. Mutating controls are disabled.',
    );
  } else if (route) {
    els.hintText.textContent = tr(
      lang,
      'Enter 또는 이동 시작으로 출발 · 우클릭 또는 Esc로 중지',
      'Enter or Walk to start · Right-click or Esc to stop',
    );
  } else if (snapshot.editing) {
    els.hintText.textContent = tr(
      lang,
      '입력 중 · Enter 완료 · Esc 취소',
      'Editing · Enter to submit · Esc to cancel',
    );
  } else if (!snapshot.map) {
    els.hintText.textContent = tr(
      lang,
      'Esc 돌아가기 · 항목 클릭 또는 단축키',
      'Esc back · Click row or press key',
    );
  } else if (snapshot.hud?.pace?.by === 'driving') {
    els.hintText.textContent = tr(
      lang,
      '↑ 가속 · ↓ 감속/후진 · ←/→ 조향 · 5 제동 · . 관성 주행 · $ 차량',
      'Up accel · Down reverse · Left/Right steer · 5 brake · . coast · $ vehicle',
    );
  } else {
    els.hintText.textContent = tr(
      lang,
      '방향키/클릭 이동 · 먼 칸 클릭 경로 · 우클릭 조사 · 휠 확대 · F5 카메라',
      'Arrows/click move · Far click route · Right-click inspect · Wheel zoom · F5 camera',
    ) + (state.textOnly ? '' : tr(lang, ' · F6 타일셋', ' · F6 tileset'));
  }

  if (route && Array.isArray(route.steps)) {
    els.routeBar.hidden = false;
    const target = route.target ?? { x: 0, y: 0 };
    els.routeText.textContent = `${tr(lang, '목표', 'To')} (${target.x},${target.y}) · ${route.steps.length} ${tr(lang, '행동', 'actions')}`;
    els.btnWalk.hidden = Boolean(route.moving);
    els.btnWalk.disabled = !canMutate;
    els.btnStop.disabled = !canMutate;
    els.btnWalk.textContent = tr(lang, '이동 시작', 'Walk');
    els.btnStop.textContent = tr(lang, 'Esc 중지', 'Stop');
    els.btnWalk.onclick = handlers.onWalk;
    els.btnStop.onclick = handlers.onStop;
  } else {
    els.routeBar.hidden = true;
  }
}

/**
 * Updates right sidebar (inspect, actions, log, save slots, system buttons).
 * @param {Record<string, HTMLElement>} els
 * @param {{
 *   snapshot: any,
 *   role: 'player' | 'watch',
 *   lang: 'ko' | 'en',
 *   inspect: { x: number, y: number, text: string } | null,
 *   logs: Array<{ kind: 'event' | 'msg' | 'refused', text: string }>,
 * }} state
 * @param {{
 *   onCommand: (cmd: Record<string, any>) => void,
 *   onSelectSlot: (index: number) => void,
 * }} handlers
 */
export function renderSidebar(els, state, handlers) {
  const { snapshot, role, lang, inspect, logs, usedSlots } = state;
  const canMutate = canSendCommand(role);

  els.inspectTitle.textContent = tr(lang, '살펴보기', 'INSPECT');
  if (inspect) {
    els.inspectCoords.textContent = `${inspect.x}, ${inspect.y}`;
    els.inspectText.textContent = inspect.text || '—';
  } else {
    els.inspectCoords.textContent = '';
    els.inspectText.textContent = '—';
  }

  els.actionsTitle.textContent = tr(lang, '행동', 'ACTIONS');
  if (snapshot?.scene?.player?.at) {
    const p = snapshot.scene.player.at;
    els.playerCoords.textContent = `X${p.x} Y${p.y} Z${snapshot.scene.floor ?? 0}`;
  } else {
    els.playerCoords.textContent = '';
  }

  els.actionsGrid.textContent = '';
  const actions = Array.isArray(snapshot?.actions) ? snapshot.actions : [];
  for (const item of actions) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'action-btn';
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
    btn.appendChild(el('span', 'action-label', label));
    btn.title = label;
    btn.addEventListener('click', () => {
      if (item.pick) {
        handlers.onCommand(item.pick);
      }
    });
    els.actionsGrid.appendChild(btn);
  }

  els.logTitle.textContent = tr(lang, '기록', 'LOG');
  els.messageLog.textContent = '';
  for (const entry of logs) {
    const cls =
      entry.kind === 'event' ? 'log-event' : entry.kind === 'refused' ? 'log-refused' : '';
    els.messageLog.appendChild(el('li', cls, entry.text));
  }
  els.messageLog.scrollTop = els.messageLog.scrollHeight;

  els.slotsTitle.textContent = tr(lang, '저장 슬롯 (F3)', 'SAVES (F3)');
  const slots = snapshot?.status?.slots;
  const active = slots?.active ?? 0;
  const selected = slots?.selected ?? null;
  const knownUsed = Array.isArray(slots?.used)
    ? slots.used
    : Array.isArray(usedSlots)
      ? usedSlots
      : null;
  els.slotsActive.textContent = `${tr(lang, '활성', 'Active')} #${active + 1}`;
  els.slotsRow.textContent = '';
  for (let i = 0; i < 4; i += 1) {
    const btn = document.createElement('button');
    btn.type = 'button';
    const classes = ['slot-btn'];
    if (i === active) classes.push('slot-active');
    if (i === selected) classes.push('slot-selected');
    btn.className = classes.join(' ');
    btn.disabled = !canMutate;
    const used = knownUsed ? (knownUsed[i] ? '●' : '○') : '';
    btn.textContent = `${i + 1}${i === active ? '*' : ''}${used ? ` ${used}` : ''}`;
    btn.title = `${tr(lang, '슬롯', 'Slot')} ${i + 1}`;
    btn.addEventListener('click', () => handlers.onSelectSlot(i));
    els.slotsRow.appendChild(btn);
  }

  if (slots?.pending === 'write') {
    els.slotsPending.hidden = false;
    els.slotsPending.textContent = tr(
      lang,
      '덮어쓰기 확인: 저장을 한 번 더 누르세요.',
      'Press Save again to overwrite this slot.',
    );
  } else if (slots?.pending === 'read') {
    els.slotsPending.hidden = false;
    els.slotsPending.textContent = tr(
      lang,
      '불러오기 확인: 불러오기를 한 번 더 누르세요.',
      'Press Load again to discard unsaved progress.',
    );
  } else {
    els.slotsPending.hidden = true;
  }

  els.btnSave.textContent = tr(lang, '저장', 'Save');
  els.btnLoad.textContent = tr(lang, '불러오기', 'Load');
  els.btnRestart.textContent = tr(lang, '다시 시작', 'Restart');
  els.btnQuit.textContent = tr(lang, '종료', 'Quit');

  const hasSnapshot = Boolean(snapshot);
  const selectedEmpty =
    selected !== null && Array.isArray(knownUsed) && knownUsed[selected] === false;
  els.btnSave.disabled = !canMutate || !hasSnapshot;
  els.btnLoad.disabled = !canMutate || !hasSnapshot || selected === null || selectedEmpty;
  els.btnRestart.disabled = !canMutate || !hasSnapshot;
  els.btnQuit.disabled = !canMutate || !hasSnapshot;
}

/**
 * Renders the open ListPanel modal (or a compact cursor banner when the list
 * wants the player to pick squares directly on the visible map).
 * @param {HTMLElement} listModal
 * @param {HTMLElement} cursorBanner
 * @param {any} snapshot
 * @param {'player' | 'watch'} role
 * @param {'ko' | 'en'} lang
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
      const summary = parts.join('  ·  ');
      const wrap = el('div', '');
      wrap.appendChild(el('span', 'mono', summary));
      if (aim.hint) {
        wrap.appendChild(el('span', 'muted', `  —  ${aim.hint}`));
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

  // If the map stays visible (Step::Square / Step::Area cursor), show a compact banner.
  if (snapshot.map) {
    listModal.hidden = true;
    listModal.textContent = '';
    listModal.dataset.editKey = '';
    cursorBanner.hidden = false;
    cursorBanner.textContent = '';
    cursorBanner.appendChild(
      el(
        'span',
        '',
        `${list.title} — ${tr(lang, '지도에서 칸을 선택하세요 (Enter 확인 · Esc 취소)', 'Select square on map (Enter confirm · Esc cancel)')}`,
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

  // Preserve an active Step::Text input across snapshot updates so IME works smoothly.
  const editKey = list.edit ? `${list.id}:${list.edit.label}` : '';
  const prevInput = listModal.dataset.editKey === editKey ? listModal.querySelector('input.edit-input') : null;
  const keepValue = prevInput && document.activeElement === prevInput ? prevInput.value : null;

  listModal.textContent = '';
  listModal.dataset.editKey = editKey;

  const header = el('div', 'modal-header');
  const titleWrap = el('div', '');
  titleWrap.appendChild(el('span', 'modal-title', list.title));
  if (list.filter) {
    titleWrap.appendChild(el('span', 'modal-meta mono', `  / ${list.filter}`));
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
        if (row.command) {
          handlers.onCommand(row.command);
        }
      });
      rowsWrap.appendChild(btn);
    }
  }
  listModal.appendChild(rowsWrap);

  // Scroll selected row into view gently.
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
 * @param {'ko' | 'en'} lang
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
 * @param {'ko' | 'en'} lang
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
  card.appendChild(el('h2', 'dialog-title', tr(lang, '저장 슬롯', 'Save slots')));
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
        'dialog-detail',
        tr(lang, '기존 저장을 덮어쓸까요? 저장을 다시 누르세요.', 'Overwrite this save? Press Save again to confirm.'),
      ),
    );
  } else if (slots.pending === 'read') {
    card.appendChild(
      el(
        'p',
        'dialog-detail',
        tr(lang, '저장하지 않은 진행이 사라집니다. 불러오기를 다시 누르세요.', 'Discard unsaved progress? Press Load again to confirm.'),
      ),
    );
  }

  const actions = el('div', 'dialog-actions');
  const saveBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'P 저장', 'P Save'));
  saveBtn.type = 'button';
  saveBtn.disabled = !canMutate;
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
  closeBtn.disabled = !canMutate;
  closeBtn.addEventListener('click', () => handlers.onCommand({ cmd: 'slot', index: null }));
  card.appendChild(closeBtn);
  slotModal.appendChild(card);
}

/**
 * Renders the tutorial lesson card modal (Snapshot.lesson) over the game.
 * Matches graphics/draw.rs lesson(): title, wrapped body, and one Back button.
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
 * Must cover every other modal and control.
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
    const prefix = ans.key ? `${formatShortcut(ans.key)}  ` : '';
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
 * Renders the keyboard shortcut help modal (`F1`).
 * @param {HTMLElement | null} helpModal
 * @param {boolean} open
 * @param {string} lang
 * @param {{ onClose: () => void }} handlers
 * @param {boolean} [textOnly]
 */
export function renderHelpModal(helpModal, open, lang, handlers, textOnly = false) {
  if (!helpModal) return;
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
  card.appendChild(el('h2', 'dialog-title', tr(lang, '조작 도움말 (F1)', 'Controls & Shortcuts (F1)')));
  const grid = el('div', 'help-grid');
  const entries = [
    ['F1', tr(lang, '도움말 열기/닫기', 'Toggle help')],
    ['F2', tr(lang, '한국어 / 영어 전환', 'Toggle KO / EN')],
    ['F3', tr(lang, '저장 슬롯 열기/닫기', 'Toggle save slots')],
    ['F5', tr(lang, '카메라 추적 / 고정', 'Follow / Fixed camera')],
    ['F6', tr(lang, '타일셋 순환 전환', 'Cycle tileset')],
    ['Home', tr(lang, '카메라 중앙 정렬', 'Center camera')],
    ['!', tr(lang, '걷기 / 달리기 전환', 'Toggle Walk / Run')],
    ['i / ; / ,', tr(lang, '소지품 / 장비 / 주변', 'Inventory / Gear / Nearby')],
    ['* / + / m', tr(lang, '조준 / 정밀조준 / 발사 모드', 'Aim / Precise / Fire mode')],
    ['@ / 0', tr(lang, '전술·부상 / 능력·마법', 'Tactics / Powers')],
    ['o / c / .', tr(lang, '문 열기 / 닫기 / 대기', 'Open / Close / Wait')],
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
  const closeBtn = el('button', 'control-btn dialog-btn btn-accent', tr(lang, 'Esc / F1 닫기', 'Esc / F1 Close'));
  closeBtn.type = 'button';
  closeBtn.addEventListener('click', handlers.onClose);
  card.appendChild(closeBtn);
  helpModal.appendChild(card);
}

/**
 * Renders the game menu opened by pressing Escape while idle on the map.
 * @param {HTMLElement | null} menuModal
 * @param {boolean} open
 * @param {'player' | 'watch'} role
 * @param {string} lang
 * @param {{
 *   onResume: () => void,
 *   onSlots: () => void,
 *   onHelp: () => void,
 *   onRestart: () => void,
 *   onQuit: () => void,
 * }} handlers
 */
export function renderMenuModal(menuModal, open, role, lang, handlers) {
  if (!menuModal) return;
  if (!open) {
    menuModal.hidden = true;
    menuModal.textContent = '';
    return;
  }
  const canMutate = canSendCommand(role);
  menuModal.hidden = false;
  menuModal.textContent = '';
  const card = el('div', 'dialog-card');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.appendChild(el('h2', 'dialog-title', tr(lang, '게임 메뉴', 'Game Menu')));
  const list = el('div', 'menu-actions');
  const items = [
    [tr(lang, '계속하기 (Esc)', 'Resume (Esc)'), 'btn-accent', false, handlers.onResume],
    [tr(lang, '저장 슬롯 (F3)', 'Save slots (F3)'), '', !canMutate, handlers.onSlots],
    [tr(lang, '도움말 (F1)', 'Help (F1)'), '', false, handlers.onHelp],
    [tr(lang, '다시 시작', 'Restart'), 'btn-warn', !canMutate, handlers.onRestart],
    [tr(lang, '종료', 'Quit'), 'btn-danger', !canMutate, handlers.onQuit],
  ];
  for (const [label, extra, disabled, fn] of items) {
    const btn = el('button', `control-btn dialog-btn ${extra}`.trim(), label);
    btn.type = 'button';
    btn.disabled = disabled;
    btn.addEventListener('click', fn);
    list.appendChild(btn);
  }
  card.appendChild(list);
  menuModal.appendChild(card);
}
