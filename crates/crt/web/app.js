/**
 * Main browser client controller for Cataclysm: Rusty Twilight.
 *
 * Connects to /ws?role=player|watch, loads MSX++UnDeadPeopleEdition (default)
 * or any of the 9 BN tilesets, drives MapRenderer, manages panels/modals,
 * auto-walk Stride timer, SoundCursor dedup, and localStorage preferences.
 */

import { DEFAULT_TILESET, TileAtlas, TILESETS } from './atlas.js';
import {
  renderHud,
  renderLessonModal,
  renderListModal,
  renderQuestionModal,
  renderScreenModal,
  renderSidebar,
  renderSlotModal,
} from './panels.js';
import {
  buildClientMessage,
  canSendCommand,
  htmlLangTag,
  isKorean,
  isTuiKeybindLine,
  KeyRepeatGuard,
  loadPreferences,
  LOCALES,
  localizeInspectText,
  normalizeLocale,
  parseRole,
  plainLine,
  refusalText,
  resolveInitialLanguage,
  savePreferences,
  SceneReconstructor,
  SoundCursor,
  STRIDE_INTERVAL_MS,
  translateDomKey,
  ZOOMS,
} from './protocol.js';
import { MapRenderer } from './renderer.js';

const els = {
  roleBadge: document.getElementById('role-badge'),
  hudClock: document.getElementById('hud-clock'),
  hudSeed: document.getElementById('hud-seed'),
  hpLabel: document.getElementById('hp-label'),
  hpValue: document.getElementById('hp-value'),
  hpFill: document.getElementById('hp-fill'),
  gaugeStamina: document.getElementById('gauge-stamina'),
  staminaLabel: document.getElementById('stamina-label'),
  staminaValue: document.getElementById('stamina-value'),
  staminaFill: document.getElementById('stamina-fill'),
  hudPace: document.getElementById('hud-pace'),
  hudNeeds: document.getElementById('hud-needs'),
  needHunger: document.getElementById('need-hunger'),
  needThirst: document.getElementById('need-thirst'),
  needFatigue: document.getElementById('need-fatigue'),
  tilesetSelect: /** @type {HTMLSelectElement} */ (document.getElementById('tileset-select')),
  langSelect: /** @type {HTMLSelectElement} */ (document.getElementById('lang-select')),
  zoomOut: document.getElementById('zoom-out'),
  zoomValue: document.getElementById('zoom-value'),
  zoomIn: document.getElementById('zoom-in'),
  cameraToggle: document.getElementById('camera-toggle'),
  cameraCenter: document.getElementById('camera-center'),
  volumeControl: document.getElementById('volume-control'),
  volumeIcon: document.getElementById('volume-icon'),
  volumeSlider: /** @type {HTMLInputElement} */ (document.getElementById('volume-slider')),
  hudObjective: document.getElementById('hud-objective'),
  hudWarnings: document.getElementById('hud-warnings'),
  viewportPane: document.getElementById('viewport-pane'),
  mapCanvas: /** @type {HTMLCanvasElement} */ (document.getElementById('map-canvas')),
  cursorBanner: document.getElementById('cursor-banner'),
  screenModal: document.getElementById('screen-modal'),
  listModal: document.getElementById('list-modal'),
  statusBanner: document.getElementById('status-banner'),
  inspectTitle: document.getElementById('inspect-title'),
  inspectCoords: document.getElementById('inspect-coords'),
  inspectText: document.getElementById('inspect-text'),
  actionsTitle: document.getElementById('actions-title'),
  playerCoords: document.getElementById('player-coords'),
  actionsGrid: document.getElementById('actions-grid'),
  logTitle: document.getElementById('log-title'),
  messageLog: document.getElementById('message-log'),
  slotsTitle: document.getElementById('slots-title'),
  slotsActive: document.getElementById('slots-active'),
  slotsRow: document.getElementById('slots-row'),
  slotsPending: document.getElementById('slots-pending'),
  btnSave: document.getElementById('btn-save'),
  btnLoad: document.getElementById('btn-load'),
  btnRestart: document.getElementById('btn-restart'),
  btnQuit: document.getElementById('btn-quit'),
  noticeText: document.getElementById('notice-text'),
  hintText: document.getElementById('hint-text'),
  routeBar: document.getElementById('route-bar'),
  routeText: document.getElementById('route-text'),
  btnWalk: document.getElementById('btn-walk'),
  btnStop: document.getElementById('btn-stop'),
  slotModal: document.getElementById('slot-modal'),
  lessonModal: document.getElementById('lesson-modal'),
  questionModal: document.getElementById('question-modal'),
};

const role = parseRole(window.location.search);
const prefs = loadPreferences(window.localStorage);
/** @type {string} */
let activeLang = prefs.language ?? 'ko';
document.documentElement.lang = htmlLangTag(activeLang);
const renderer = new MapRenderer(els.mapCanvas);
const sceneReconstructor = new SceneReconstructor();
const soundCursor = new SoundCursor();
const keyRepeatGuard = new KeyRepeatGuard();

let serverTilesets = [...TILESETS];
let serverLocales = [...LOCALES];
/** @type {any} */
let snapshot = null;
/** @type {WebSocket | null} */
let ws = null;
let connected = false;
let quitReceived = false;
/** @type {string | null} */
let lastRefused = null;
/** @type {{ x: number, y: number, text: string } | null} */
let inspectState = null;
let lastInspectKey = '';
/** @type {Array<{ kind: 'event' | 'msg' | 'refused', text: string }>} */
const logs = [];
let lastLogKey = '';
let tilesetLoading = false;
let loadingTilesetName = '';
/** @type {string | null} */
let tilesetError = null;
let atlasLoadSeq = 0;
/** @type {number | null} */
let strideTimer = null;
/** @type {number | null} */
let rafId = null;
let renderDirty = true;
/** @type {AudioContext | null} */
let audioCtx = null;

// Drag-pan pointer tracking.
let pointerDown = false;
let pointerDragged = false;
let pointerStart = { x: 0, y: 0 };
let panStart = [0, 0];

/**
 * Shows a centered status overlay when connecting, loading tilesets, or closed.
 * @param {string | null} text
 * @param {boolean} [isError=false]
 */
function setStatusBanner(text, isError = false) {
  if (!text) {
    els.statusBanner.hidden = true;
    els.statusBanner.textContent = '';
    return;
  }
  els.statusBanner.hidden = false;
  els.statusBanner.textContent = text;
  els.statusBanner.className = `status-banner${isError ? ' error' : ''}`;
}

/**
 * Sends a protocol message through the role guard.
 * @param {Record<string, any>} message
 * @returns {boolean}
 */
function sendMessage(message) {
  const guarded = buildClientMessage(role, message);
  if (!guarded || !ws || ws.readyState !== WebSocket.OPEN) {
    return false;
  }
  ws.send(JSON.stringify(guarded));
  return true;
}

/**
 * @param {Record<string, any>} command
 */
function sendCommand(command) {
  return sendMessage({ type: 'command', command });
}

/**
 * Lightweight Web Audio synthesizer for deduplicated heard sound cues.
 * @param {Array<{ id: string, variant: string, volume: number }>} cues
 */
function playSoundCues(cues) {
  if (!cues.length || prefs.volume <= 0) {
    return;
  }
  const Ctx = window.AudioContext || /** @type {any} */ (window).webkitAudioContext;
  if (!Ctx) {
    return;
  }
  try {
    if (!audioCtx) {
      audioCtx = new Ctx();
    }
    if (audioCtx.state === 'suspended') {
      return;
    }
    const master = prefs.volume / 100;
    for (const cue of cues) {
      const gainLevel = Math.min(0.18, (cue.volume / 100) * master * 0.14);
      if (gainLevel <= 0.001) continue;
      const osc = audioCtx.createOscillator();
      const gain = audioCtx.createGain();
      const now = audioCtx.currentTime;
      const freq =
        cue.id === 'fire_gun'
          ? 140
          : cue.id === 'deal_damage'
            ? 190
            : cue.id === 'melee_hit_flesh'
              ? 260
              : cue.id === 'environment'
                ? 95
                : 320;
      osc.type = cue.id === 'pl_footstep' ? 'triangle' : 'square';
      osc.frequency.setValueAtTime(freq, now);
      osc.frequency.exponentialRampToValueAtTime(Math.max(45, freq * 0.5), now + 0.07);
      gain.gain.setValueAtTime(gainLevel, now);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.08);
      osc.connect(gain);
      gain.connect(audioCtx.destination);
      osc.start(now);
      osc.stop(now + 0.085);
    }
  } catch {
    // Ignore audio errors in headless or restricted environments.
  }
}

/**
 * Schedules or cancels the auto-walk Stride timer.
 */
function syncStrideTimer() {
  const shouldWalk =
    canSendCommand(role) &&
    connected &&
    !quitReceived &&
    snapshot &&
    !snapshot.question &&
    !snapshot.lesson &&
    snapshot.status?.route?.moving === true;

  if (shouldWalk && strideTimer === null) {
    strideTimer = window.setTimeout(() => {
      strideTimer = null;
      if (
        canSendCommand(role) &&
        connected &&
        snapshot &&
        !snapshot.question &&
        !snapshot.lesson &&
        snapshot.status?.route?.moving === true
      ) {
        sendCommand({ cmd: 'stride' });
      }
    }, STRIDE_INTERVAL_MS);
  } else if (!shouldWalk && strideTimer !== null) {
    window.clearTimeout(strideTimer);
    strideTimer = null;
  }
}

/**
 * Requests read-only View::inspect for the hovered tile, list cursor, or player.
 * @param {boolean} [force=false]
 */
function requestInspect(force = false) {
  if (!snapshot || !connected) return;
  const scene = snapshot.scene;
  if (!scene) return;
  const target =
    (snapshot.map && !snapshot.question && !snapshot.lesson && renderer.hovered) ||
    (snapshot.mode === 'panel' && scene.focus) ||
    scene.player?.at;
  if (!target) return;
  const key = `${snapshot.action}:${activeLang}:${target.x},${target.y}`;
  if (!force && key === lastInspectKey) return;
  lastInspectKey = key;
  sendMessage({ type: 'inspect', x: target.x, y: target.y });
}

/**
 * Appends new event/message entries to the rolling sidebar log without duplicating
 * across language toggles or unchanged snapshots.
 * @param {any} snap
 */
function recordSnapshotLogs(snap) {
  if (!snap) return;
  const rawEvent = (snap.hud?.event ?? '').trim();
  const rawMsg = (snap.hud?.message ?? '').trim();
  const event = isTuiKeybindLine(rawEvent) ? '' : rawEvent;
  const msg = isTuiKeybindLine(rawMsg) ? '' : rawMsg;
  const key = `${snap.action}|${event}|${msg}`;
  if (key === lastLogKey) return;
  lastLogKey = key;
  if (event) pushLog('event', event);
  if (msg && msg !== event) pushLog('msg', msg);
}

/**
 * @param {'event' | 'msg' | 'refused'} kind
 * @param {string} text
 */
function pushLog(kind, text) {
  if (!text) return;
  const last = logs[logs.length - 1];
  if (last && last.kind === kind && last.text === text) return;
  logs.push({ kind, text });
  if (logs.length > 60) {
    logs.splice(0, logs.length - 60);
  }
}

/**
 * Triggers a Canvas2D frame draw (looping only while camera easing is active).
 */
function scheduleRender() {
  renderDirty = true;
  if (rafId !== null) return;
  const frame = (nowMs) => {
    rafId = null;
    if (!renderDirty && !renderer.motion) return;
    renderDirty = false;
    const animating = renderer.render(snapshot, {
      zoomIndex: prefs.zoom,
      fixedCamera: prefs.fixed_camera,
      nowMs,
    });
    if (animating) {
      rafId = window.requestAnimationFrame(frame);
    }
  };
  rafId = window.requestAnimationFrame(frame);
}

/**
 * Re-renders all DOM panels and schedules canvas redraw.
 */
function updateUI() {
  renderHud(
    els,
    {
      snapshot,
      role,
      prefs: { ...prefs, language: activeLang },
      tilesets: serverTilesets,
      locales: serverLocales,
      lastRefused,
      connected,
      tilesetLoading,
      tilesetError,
    },
    {
      onWalk: () => sendCommand({ cmd: 'walk' }),
      onStop: () => sendCommand({ cmd: 'stop' }),
    },
  );

  renderSidebar(
    els,
    {
      snapshot,
      role,
      lang: activeLang,
      inspect: inspectState,
      logs,
    },
    {
      onCommand: sendCommand,
      onSelectSlot: (index) => sendCommand({ cmd: 'slot', index }),
    },
  );

  renderListModal(els.listModal, els.cursorBanner, snapshot, role, activeLang, {
    onCommand: sendCommand,
    onEditSubmit: submitEditText,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  renderScreenModal(els.screenModal, snapshot, role, activeLang, {
    onCommand: sendCommand,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  renderSlotModal(els.slotModal, snapshot, role, activeLang, {
    onCommand: sendCommand,
  });

  renderLessonModal(els.lessonModal, snapshot, role, {
    onCommand: sendCommand,
  });

  renderQuestionModal(els.questionModal, snapshot, role, {
    onCommand: sendCommand,
  });

  scheduleRender();
}

/**
 * Syncs a Step::Text edit field's final value with the server and submits '\n'.
 * @param {string} prevText
 * @param {string} nextText
 */
function submitEditText(prevText, nextText) {
  if (!canSendCommand(role)) return;
  const prevChars = Array.from(prevText);
  const nextChars = Array.from(nextText);
  let common = 0;
  while (
    common < prevChars.length &&
    common < nextChars.length &&
    prevChars[common] === nextChars[common]
  ) {
    common += 1;
  }
  const eraseCount = prevChars.length - common;
  for (let i = 0; i < eraseCount; i += 1) {
    sendCommand({ cmd: 'key', key: '\u0008' });
  }
  const added = nextChars.slice(common).join('');
  if (added.length > 0) {
    sendCommand({ cmd: 'text', text: added });
  }
  sendCommand({ cmd: 'key', key: '\n' });
}

/**
 * Loads a tileset asynchronously, discarding stale completions if switched again.
 * @param {string} name
 */
async function loadTileset(name) {
  const chosen = serverTilesets.includes(name) ? name : DEFAULT_TILESET;
  if (tilesetLoading && loadingTilesetName === chosen) {
    return;
  }
  if (!tilesetLoading && renderer.atlas?.name === chosen) {
    return;
  }
  const seq = ++atlasLoadSeq;
  tilesetLoading = true;
  loadingTilesetName = chosen;
  tilesetError = null;
  const ko = isKorean(activeLang);
  setStatusBanner(ko ? `타일셋 로딩 중: ${chosen}…` : `Loading tileset: ${chosen}…`);
  updateUI();
  try {
    const atlas = await TileAtlas.load(chosen, {
      onProgress: (done, total) => {
        if (seq !== atlasLoadSeq) return;
        setStatusBanner(
          ko
            ? `타일셋 로딩 중: ${chosen} (${done}/${total})`
            : `Loading tileset: ${chosen} (${done}/${total})`,
        );
      },
    });
    if (seq !== atlasLoadSeq) return;
    renderer.setAtlas(atlas, prefs.zoom);
    prefs.tileset = chosen;
    savePreferences(window.localStorage, prefs);
    tilesetLoading = false;
    loadingTilesetName = '';
    if (connected) {
      setStatusBanner(null);
    }
    updateUI();
  } catch (err) {
    if (seq !== atlasLoadSeq) return;
    tilesetLoading = false;
    loadingTilesetName = '';
    tilesetError = isKorean(activeLang)
      ? `타일셋 불러오기 실패 (${chosen}): ${err?.message ?? err}`
      : `Tileset load failed (${chosen}): ${err?.message ?? err}`;
    setStatusBanner(tilesetError, true);
    updateUI();
  }
}

/**
 * Switches display language for this connection (supports all 13 BN locales).
 * @param {string} nextLang
 */
function setLanguage(nextLang) {
  const normalized = normalizeLocale(nextLang);
  if (!normalized) return;
  activeLang = normalized;
  prefs.language = activeLang;
  document.documentElement.lang = htmlLangTag(activeLang);
  savePreferences(window.localStorage, prefs);
  sendMessage({ type: 'language', language: activeLang });
  requestInspect(true);
  updateUI();
}

function toggleLanguage() {
  setLanguage(isKorean(activeLang) ? 'en' : 'ko');
}

function toggleCamera() {
  prefs.fixed_camera = !prefs.fixed_camera;
  if (prefs.fixed_camera && snapshot?.scene?.player?.at) {
    renderer.anchor = { ...(snapshot.scene.focus ?? snapshot.scene.player.at) };
  }
  savePreferences(window.localStorage, prefs);
  updateUI();
}

function centerCamera() {
  renderer.centerCamera();
  scheduleRender();
}

function cycleTileset() {
  const idx = serverTilesets.indexOf(prefs.tileset);
  const next = serverTilesets[(idx + 1) % serverTilesets.length] ?? DEFAULT_TILESET;
  loadTileset(next);
}

/**
 * @param {number} delta
 */
function zoomBy(delta) {
  const next = Math.max(0, Math.min(ZOOMS.length - 1, prefs.zoom + Math.sign(delta)));
  if (next === prefs.zoom) return;
  prefs.zoom = next;
  savePreferences(window.localStorage, prefs);
  updateUI();
}

/**
 * Applies a newly received Snapshot and runs sound dedup, logs, inspect, and stride timer.
 * @param {any} nextSnapshot
 * @param {string | null} [refusedCode=null]
 */
function applySnapshot(nextSnapshot, refusedCode = null) {
  snapshot =
    nextSnapshot && typeof nextSnapshot === 'object' && nextSnapshot.scene
      ? { ...nextSnapshot, scene: sceneReconstructor.apply(nextSnapshot.scene) }
      : nextSnapshot;
  lastRefused = refusedCode;
  // Record shown sprites synchronously on every WS snapshot so backgrounded
  // tabs (e.g. ?role=watch with throttled rAF) stay 100% synced with Player.
  renderer.rememberShownCells(snapshot?.scene, snapshot?.action);
  if (refusedCode) {
    pushLog('refused', refusalText(refusedCode, activeLang));
  }
  recordSnapshotLogs(snapshot);
  const cues = soundCursor.take(snapshot?.heard);
  playSoundCues(cues);
  syncStrideTimer();
  requestInspect(false);
  updateUI();
}

/**
 * Handles one parsed JSON frame from the CRT WebSocket server.
 * @param {any} msg
 */
function handleServerMessage(msg) {
  if (!msg || typeof msg !== 'object') return;
  switch (msg.type) {
    case 'welcome': {
      if (Array.isArray(msg.tilesets) && msg.tilesets.length > 0) {
        serverTilesets = msg.tilesets;
      }
      if (Array.isArray(msg.locales) && msg.locales.length > 0) {
        serverLocales = msg.locales;
      }
      const preferredTileset = serverTilesets.includes(prefs.tileset)
        ? prefs.tileset
        : (msg.default_tileset || DEFAULT_TILESET);
      if (preferredTileset !== prefs.tileset) {
        prefs.tileset = preferredTileset;
        savePreferences(window.localStorage, prefs);
      }
      soundCursor.reset();
      sceneReconstructor.reset();
      renderer.resetMemory();
      activeLang = resolveInitialLanguage(prefs, msg.snapshot?.language);
      document.documentElement.lang = htmlLangTag(activeLang);
      applySnapshot(msg.snapshot, null);
      if (prefs.language !== null && msg.snapshot?.language && msg.snapshot.language !== prefs.language) {
        sendMessage({ type: 'language', language: prefs.language });
      }
      if (renderer.atlas?.name !== preferredTileset && loadingTilesetName !== preferredTileset) {
        loadTileset(preferredTileset);
      } else if (!tilesetLoading) {
        setStatusBanner(null);
      }
      break;
    }
    case 'snapshot': {
      if (msg.reply === 'quit') {
        quitReceived = true;
        syncStrideTimer();
        sceneReconstructor.reset();
        renderer.resetMemory();
        setStatusBanner(
          isKorean(activeLang) ? '게임이 종료되었습니다.' : 'Session ended.',
        );
      }
      applySnapshot(msg.snapshot, null);
      break;
    }
    case 'refused': {
      applySnapshot(msg.snapshot, msg.code ?? 'not_now');
      break;
    }
    case 'inspect': {
      inspectState = {
        x: msg.x,
        y: msg.y,
        text: localizeInspectText(msg.text ?? '', activeLang),
      };
      els.inspectCoords.textContent = `${inspectState.x}, ${inspectState.y}`;
      els.inspectText.textContent = inspectState.text || '—';
      break;
    }
  }
}

function connect() {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const url = `${proto}//${window.location.host}/ws?role=${encodeURIComponent(role)}`;
  setStatusBanner(isKorean(activeLang) ? '서버에 연결 중…' : 'Connecting to server…');
  ws = new WebSocket(url);

  ws.addEventListener('open', () => {
    connected = true;
    quitReceived = false;
    if (!tilesetLoading && !tilesetError) {
      setStatusBanner(null);
    }
    updateUI();
  });

  ws.addEventListener('message', (ev) => {
    if (typeof ev.data !== 'string') return;
    try {
      handleServerMessage(JSON.parse(ev.data));
    } catch {
      // Ignore malformed server frames.
    }
  });

  ws.addEventListener('close', () => {
    connected = false;
    syncStrideTimer();
    sceneReconstructor.reset();
    if (!quitReceived) {
      setStatusBanner(
        isKorean(activeLang)
          ? '연결이 끊어졌습니다. 페이지를 새로고침하세요.'
          : 'Disconnected from server. Reload the page to reconnect.',
        true,
      );
    }
    updateUI();
  });

  ws.addEventListener('error', () => {
    connected = false;
    syncStrideTimer();
  });
}

// Unlock Web Audio on first user interaction.
window.addEventListener(
  'pointerdown',
  () => {
    if (audioCtx && audioCtx.state === 'suspended') {
      audioCtx.resume().catch(() => {});
    }
  },
  { passive: true },
);

// Top HUD controls
els.tilesetSelect.addEventListener('change', () => {
  loadTileset(els.tilesetSelect.value);
  els.tilesetSelect.blur();
});
els.langSelect.addEventListener('change', () => {
  setLanguage(els.langSelect.value);
  els.langSelect.blur();
});
els.zoomOut.addEventListener('click', () => zoomBy(-1));
els.zoomIn.addEventListener('click', () => zoomBy(1));
els.cameraToggle.addEventListener('click', toggleCamera);
els.cameraCenter.addEventListener('click', centerCamera);
els.volumeSlider.addEventListener('input', () => {
  prefs.volume = Math.max(0, Math.min(100, Number(els.volumeSlider.value) || 0));
  savePreferences(window.localStorage, prefs);
  els.volumeIcon.textContent = prefs.volume > 0 ? '♪' : '✕';
});

// Sidebar system buttons
els.btnSave.addEventListener('click', () => sendCommand({ cmd: 'save' }));
els.btnLoad.addEventListener('click', () => sendCommand({ cmd: 'load' }));
els.btnRestart.addEventListener('click', () => sendCommand({ cmd: 'restart' }));
els.btnQuit.addEventListener('click', () => sendCommand({ cmd: 'quit' }));

// Canvas pointer interactions (hover inspect, drag-pan, click, wheel-zoom)
els.mapCanvas.addEventListener('contextmenu', (ev) => ev.preventDefault());

els.mapCanvas.addEventListener('pointerdown', (ev) => {
  if (!snapshot?.map || snapshot.question || snapshot.lesson || snapshot.status?.slots?.selected != null) {
    return;
  }
  if (ev.button === 0 || ev.button === 1) {
    pointerDown = true;
    pointerDragged = false;
    pointerStart = { x: ev.clientX, y: ev.clientY };
    panStart = [...renderer.pan];
    els.mapCanvas.setPointerCapture(ev.pointerId);
  }
});

els.mapCanvas.addEventListener('pointermove', (ev) => {
  if (pointerDown) {
    const dx = ev.clientX - pointerStart.x;
    const dy = ev.clientY - pointerStart.y;
    if (Math.hypot(dx, dy) > 5) {
      pointerDragged = true;
    }
    if (pointerDragged) {
      renderer.pan = [Math.round(panStart[0] + dx), Math.round(panStart[1] + dy)];
      scheduleRender();
      return;
    }
  }
  const picked = renderer.pickClient(ev.clientX, ev.clientY);
  const changed =
    picked?.x !== renderer.hovered?.x || picked?.y !== renderer.hovered?.y;
  if (changed) {
    renderer.hovered = picked;
    requestInspect(false);
    scheduleRender();
  }
});

els.mapCanvas.addEventListener('pointerup', (ev) => {
  const wasDrag = pointerDragged;
  if (pointerDown) {
    pointerDown = false;
    pointerDragged = false;
    try {
      els.mapCanvas.releasePointerCapture(ev.pointerId);
    } catch {
      // Ignore if capture was already released.
    }
  }
  if (wasDrag) return;
  if (!snapshot?.map || snapshot.question || snapshot.lesson || snapshot.status?.slots?.selected != null) {
    return;
  }
  if (ev.button !== 0 && ev.button !== 2) return;
  const picked = renderer.pickClient(ev.clientX, ev.clientY);
  if (!picked) return;
  sendCommand({
    cmd: 'click',
    x: picked.x,
    y: picked.y,
    button: ev.button === 2 ? 'secondary' : 'primary',
  });
});

els.mapCanvas.addEventListener('pointerleave', () => {
  if (renderer.hovered) {
    renderer.hovered = null;
    requestInspect(false);
    scheduleRender();
  }
});

els.mapCanvas.addEventListener(
  'wheel',
  (ev) => {
    ev.preventDefault();
    if (ev.deltaY < 0) zoomBy(1);
    else if (ev.deltaY > 0) zoomBy(-1);
  },
  { passive: false },
);

// Blur mouse-clicked HUD/sidebar/footer buttons so Enter/Space stay on the game.
document.addEventListener('click', (ev) => {
  if (ev.detail > 0 && ev.target instanceof Element) {
    const btn = ev.target.closest('button');
    if (btn && (btn.closest('.hud-bar') || btn.closest('.sidebar') || btn.closest('.footer-bar'))) {
      btn.blur();
    }
  }
});

window.addEventListener('keyup', (ev) => {
  keyRepeatGuard.onKeyUp(ev);
});

window.addEventListener('blur', () => {
  keyRepeatGuard.reset();
});

// Keyboard handling with strict Snapshot.question repeat suppression.
window.addEventListener('keydown', (ev) => {
  const target = ev.target;
  const inInput =
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement;

  // Top-priority confirmation modal always intercepts keys, ignoring repeats.
  if (snapshot?.question) {
    ev.preventDefault();
    if (keyRepeatGuard.shouldIgnore(ev, snapshot)) {
      return;
    }
    const mapped = translateDomKey(ev, snapshot);
    if (mapped?.kind === 'command') {
      sendCommand(mapped.command);
    }
    return;
  }

  // Tutorial lesson card intercepts Enter/Space/Esc and ignores repeats.
  if (snapshot?.lesson) {
    ev.preventDefault();
    if (keyRepeatGuard.shouldIgnore(ev, snapshot)) {
      return;
    }
    const mapped = translateDomKey(ev, snapshot);
    if (mapped?.kind === 'command') {
      sendCommand(mapped.command);
    }
    return;
  }

  if (inInput) {
    return;
  }
  if (target instanceof HTMLButtonElement && (ev.key === 'Enter' || ev.key === ' ')) {
    return;
  }
  if (keyRepeatGuard.shouldIgnore(ev, snapshot)) {
    return;
  }

  const mapped = translateDomKey(ev, snapshot);
  if (!mapped) return;

  if (mapped.kind === 'local') {
    ev.preventDefault();
    switch (mapped.action) {
      case 'toggle_language':
        toggleLanguage();
        break;
      case 'toggle_camera':
        toggleCamera();
        break;
      case 'cycle_tileset':
        cycleTileset();
        break;
      case 'center_camera':
        centerCamera();
        break;
    }
    return;
  }

  if (ev.key.startsWith('Arrow') || ev.key === ' ' || ev.key === 'PageUp' || ev.key === 'PageDown' || ev.key === 'Home' || ev.key === 'End' || ev.key === 'Escape' || ev.key === 'Backspace') {
    ev.preventDefault();
  }
  sendCommand(mapped.command);
});

window.addEventListener('resize', () => {
  scheduleRender();
});

// Start tileset load (default MSX++UnDeadPeopleEdition) & WebSocket immediately in parallel.
updateUI();
connect();
loadTileset(prefs.tileset);
