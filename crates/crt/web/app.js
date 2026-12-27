/**
 * Main browser client controller for Cataclysm: Rusty Twilight.
 *
 * Connects to /ws?role=player|watch, loads MSX++UnDeadPeopleEdition (default)
 * or any of the 9 BN tilesets, drives MapRenderer, manages panels/modals,
 * auto-walk Stride timer, SoundCursor dedup, and localStorage preferences.
 */

import { DEFAULT_TILESET, TileAtlas, TILESETS } from './atlas.js?v=cg2';
import { isSafeSoundpackId, SoundPackPlayer } from './audio.js?v=cg2';
import {
  buildPauseMenuItems,
  renderActionMenuModal,
  renderHelpModal,
  renderLessonModal,
  renderListModal,
  renderLogModal,
  renderMenuModal,
  renderQuestionModal,
  renderScreenModal,
  renderSidebar,
  renderSlotModal,
  renderUtilityBar,
} from './panels.js?v=cg2';
import {
  accessEndedMessage,
  buildClientMessage,
  buildRoomEndpoints,
  canSendCommand,
  computeReconnectDelayMs,
  cycleSidebarStyle,
  detectStairUnderPlayer,
  getSafeStorage,
  htmlLangTag,
  isFramedWindow,
  isKorean,
  isTuiKeybindLine,
  KeyRepeatGuard,
  loadPreferences,
  LOCALES,
  localizeInspectText,
  MAX_LOG_ENTRIES,
  MAX_RECONNECT_ATTEMPTS,
  normalizeKeymapMode,
  normalizeLocale,
  normalizeServerLocales,
  normalizeSidebarStyle,
  parseRole,
  parseServerMessage,
  planEditSubmission,
  redactApproxClockText,
  refusalText,
  resolveEffectiveRole,
  resolveInitialLanguage,
  resolveWatcherKeyAction,
  savePreferences,
  SceneReconstructor,
  selectPlayableSoundCues,
  SoundCursor,
  STRIDE_INTERVAL_MS,
  translateDomKey,
  ZOOMS,
} from './protocol.js?v=cg2';
import { MapRenderer } from './renderer.js?v=cg2';

const els = {
  appShell: document.getElementById('app'),
  utilityToggle: document.getElementById('utility-toggle'),
  utilityStrip: document.getElementById('utility-strip'),
  roleBadge: document.getElementById('role-badge'),
  hudSeed: document.getElementById('hud-seed'),
  tilesetSelect: /** @type {HTMLSelectElement | null} */ (document.getElementById('tileset-select')),
  langSelect: /** @type {HTMLSelectElement | null} */ (document.getElementById('lang-select')),
  zoomOut: document.getElementById('zoom-out'),
  zoomValue: document.getElementById('zoom-value'),
  zoomIn: document.getElementById('zoom-in'),
  cameraToggle: document.getElementById('camera-toggle'),
  cameraCenter: document.getElementById('camera-center'),
  volumeControl: document.getElementById('volume-control'),
  volumeIcon: document.getElementById('volume-icon'),
  volumeSlider: /** @type {HTMLInputElement | null} */ (document.getElementById('volume-slider')),
  btnStripMenu: document.getElementById('btn-strip-menu'),
  btnStripHelp: document.getElementById('btn-strip-help'),
  btnLobby: document.getElementById('btn-lobby'),
  btnLogout: /** @type {HTMLButtonElement | null} */ (document.getElementById('btn-logout')),
  viewportPane: document.getElementById('viewport-pane'),
  mapCanvas: /** @type {HTMLCanvasElement} */ (document.getElementById('map-canvas')),
  cursorBanner: document.getElementById('cursor-banner'),
  screenModal: document.getElementById('screen-modal'),
  listModal: document.getElementById('list-modal'),
  statusBanner: document.getElementById('status-banner'),
  viewportFooter: document.getElementById('viewport-footer'),
  noticeText: document.getElementById('notice-text'),
  routeBar: document.getElementById('route-bar'),
  routeText: document.getElementById('route-text'),
  btnWalk: document.getElementById('btn-walk'),
  btnStop: document.getElementById('btn-stop'),
  bnSidebar: document.getElementById('bn-sidebar'),
  bnHintRow: document.getElementById('bn-hint-row'),
  hintHelp: document.getElementById('hint-help'),
  hintLayout: document.getElementById('hint-layout'),
  hintMenu: document.getElementById('hint-menu'),
  survivorRow: document.getElementById('survivor-row'),
  btnCharacter: document.getElementById('btn-character'),
  btnActions: document.getElementById('btn-actions'),
  bnChar: document.getElementById('bn-char'),
  bnLocBlock: document.getElementById('bn-loc-block'),
  bnLocLines: document.getElementById('bn-loc-lines'),
  bnOvermap: document.getElementById('bn-overmap'),
  bnPlace: document.getElementById('bn-place'),
  bnCoords: document.getElementById('bn-coords'),
  bnLimbs: document.getElementById('bn-limbs'),
  bnStats: document.getElementById('bn-stats'),
  bnNeeds: document.getElementById('bn-needs'),
  bnWield: document.getElementById('bn-wield'),
  bnCarry: document.getElementById('bn-carry'),
  bnEnv: document.getElementById('bn-env'),
  bnAlerts: document.getElementById('bn-alerts'),
  lookOverlay: document.getElementById('look-overlay'),
  inspectTitle: document.getElementById('inspect-title'),
  inspectCoords: document.getElementById('inspect-coords'),
  inspectText: document.getElementById('inspect-text'),
  bnCompass: document.getElementById('bn-compass'),
  bnVehicle: document.getElementById('bn-vehicle'),
  logTitle: document.getElementById('log-title'),
  messageLog: document.getElementById('message-log'),
  slotModal: document.getElementById('slot-modal'),
  helpModal: document.getElementById('help-modal'),
  menuModal: document.getElementById('menu-modal'),
  logModal: document.getElementById('log-modal'),
  actionMenuModal: document.getElementById('action-menu-modal'),
  lessonModal: document.getElementById('lesson-modal'),
  questionModal: document.getElementById('question-modal'),
};

const framed = isFramedWindow(window);
const requestedRole = parseRole(window.location.search);
const roomEndpoints = buildRoomEndpoints(window.location.search, requestedRole);
let role = requestedRole;
const prefs = loadPreferences(getSafeStorage(window));
/** @type {string} */
let activeLang = prefs.language ?? 'ko';
document.documentElement.lang = htmlLangTag(activeLang);
if (els.appShell) {
  els.appShell.dataset.sidebarStyle = prefs.sidebar_style;
}
const renderer = new MapRenderer(els.mapCanvas);
const sceneReconstructor = new SceneReconstructor();
const soundCursor = new SoundCursor();
const keyRepeatGuard = new KeyRepeatGuard();

let serverTilesets = [...TILESETS];
let serverSoundpacks = [];
let defaultSoundpack = '';
let audioUnlocked = false;
const soundPlayer = new SoundPackPlayer();
let serverLocales = normalizeServerLocales(LOCALES);
/** @type {any} */
let snapshot = null;
/** @type {WebSocket | null} */
let ws = null;
let connected = false;
let gateway = false;
let textOnly = false;
let accessEnded = false;
let welcomed = false;
let quitReceived = false;
let playerConflict = false;
let helpOpen = false;
let logOpen = false;
let actionMenuOpen = false;
let actionMenuIndex = 0;
let menuOpen = false;
/** @type {'pause' | 'options'} */
let menuView = 'pause';
let menuIndex = 0;
/** @type {'ui' | 'gfx' | 'audio'} */
let optionsTab = 'ui';
/** @type {boolean[] | null} */
let cachedSlotsUsed = null;
/** @type {number | null} */
let prevSnapshotAction = null;
let pendingStopSuppress = false;
let lastMode = null;
let hadModalOpen = false;
let reconnectAttempt = 0;
/** @type {number | null} */
let reconnectTimer = null;
/** @type {string | null} */
let lastRefused = null;
/** @type {{ x: number, y: number, text: string } | null} */
let inspectState = null;
let lastInspectKey = '';
/** @type {Array<{ kind: 'event' | 'msg' | 'refused', count: number, text: string }>} */
const logs = [];
let lastLogKey = '';
let tilesetLoading = false;
let loadingTilesetName = '';
/** @type {string | null} */
let tilesetError = null;
let atlasLoadSeq = 0;
/** @type {AbortController | null} */
let atlasAbortController = null;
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
  if (playerConflict) {
    return;
  }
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
  if (framed) {
    return false;
  }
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
  if (
    command &&
    snapshot?.status?.route?.moving === true &&
    (command.cmd === 'stop' ||
      command.cmd === 'back' ||
      (command.cmd === 'press' && command.key === 'esc'))
  ) {
    if (strideTimer !== null) {
      window.clearTimeout(strideTimer);
      strideTimer = null;
    }
    pendingStopSuppress = true;
  }
  return sendMessage({ type: 'command', command });
}

function activeSoundpackId() {
  if (prefs.soundpack === 'synth') return 'synth';
  if (prefs.soundpack && serverSoundpacks.some((p) => p.id === prefs.soundpack)) {
    return prefs.soundpack;
  }
  return defaultSoundpack || 'synth';
}

function syncMusicState() {
  soundPlayer.syncMusic({
    masterVol: prefs.volume,
    musicEnabled: prefs.music !== false,
    unlocked: audioUnlocked,
  });
}

function ensureAudioCtx() {
  const Ctx = window.AudioContext || /** @type {any} */ (window).webkitAudioContext;
  if (!Ctx) return null;
  if (!audioCtx) {
    try {
      audioCtx = new Ctx();
    } catch {
      return null;
    }
  }
  return audioCtx;
}

function unlockAudio() {
  const ctx = ensureAudioCtx();
  if (ctx && ctx.state === 'suspended') {
    ctx.resume().catch(() => {});
  }
  audioUnlocked = true;
  syncMusicState();
}

function playUiSound(id) {
  if (prefs.volume <= 0 || activeSoundpackId() === 'synth') return;
  const ctx = ensureAudioCtx();
  if (!ctx || ctx.state !== 'running') return;
  soundPlayer.playCue(ctx, id, 'default', 70, prefs.volume);
}

/**
 * Plays deduplicated heard sound cues via the active BN soundpack, falling
 * back to the lightweight Web Audio synthesizer for unmatched cues.
 * @param {Array<{ id: string, variant: string, volume: number }>} cues
 */
function playSoundCues(cues) {
  if (!Array.isArray(cues) || cues.length === 0 || !(prefs.volume > 0)) {
    return;
  }
  const ctx = ensureAudioCtx();
  if (!ctx || ctx.state === 'suspended') {
    return;
  }
  const activePack = activeSoundpackId();
  /** @type {Array<{ id: string, variant: string, volume: number }>} */
  const fallbackCues = [];
  for (const cue of cues.slice(0, 6)) {
    if (!cue || typeof cue.id !== 'string') continue;
    const handled =
      activePack !== 'synth' &&
      soundPlayer.playCue(ctx, cue.id, cue.variant, cue.volume, prefs.volume);
    if (!handled) {
      fallbackCues.push(cue);
    }
  }
  const playable = selectPlayableSoundCues(fallbackCues, prefs.volume);
  if (!playable.length) {
    return;
  }
  try {
    for (const { id, gainLevel } of playable) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      const now = ctx.currentTime;
      const freq =
        id === 'fire_gun'
          ? 140
          : id === 'deal_damage'
            ? 190
            : id === 'melee_hit_flesh'
              ? 260
              : id === 'environment'
                ? 95
                : 320;
      osc.type = id === 'pl_footstep' ? 'triangle' : 'square';
      osc.frequency.setValueAtTime(freq, now);
      osc.frequency.exponentialRampToValueAtTime(Math.max(45, freq * 0.5), now + 0.07);
      gain.gain.setValueAtTime(gainLevel, now);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.08);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.onended = () => {
        osc.disconnect();
        gain.disconnect();
      };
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
    ((snapshot.mode === 'panel' || snapshot.mode === 'aim' || Boolean(scene.focus)) && scene.focus) ||
    scene.player?.at;
  if (!target) return;
  const key = `${snapshot.action}:${activeLang}:${target.x},${target.y}`;
  if (!force && key === lastInspectKey) return;
  lastInspectKey = key;
  sendMessage({ type: 'inspect', x: target.x, y: target.y });
}

/**
 * Appends new event/message entries to the rolling sidebar log without duplicating
 * across zero-time modal toggles or language switches, collapsing repeats with ×N.
 * @param {any} snap
 */
function recordSnapshotLogs(snap) {
  if (!snap) return;
  if (
    prevSnapshotAction !== null &&
    typeof snap.action === 'number' &&
    snap.action < prevSnapshotAction
  ) {
    logs.length = 0;
    lastLogKey = '';
    pushLog('event', isKorean(activeLang) ? '--- 저장 상태 불러옴 ---' : '--- Loaded save ---');
  }
  if (typeof snap.action === 'number') {
    prevSnapshotAction = snap.action;
  }
  const rawEvent = typeof snap.hud?.event === 'string' ? snap.hud.event.trim() : '';
  const rawMsg = typeof snap.hud?.message === 'string' ? snap.hud.message.trim() : '';
  const event = isTuiKeybindLine(rawEvent) ? '' : rawEvent;
  const msg = isTuiKeybindLine(rawMsg) ? '' : rawMsg;
  // A text screen temporarily clears both lines without a new game action.
  if (!event && !msg) return;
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
  if (last && last.kind === kind && last.text === text) {
    last.count += 1;
    return;
  }
  logs.push({ kind, count: 1, text });
  if (logs.length > MAX_LOG_ENTRIES) {
    logs.splice(0, logs.length - MAX_LOG_ENTRIES);
  }
}

function approxClockActive() {
  return Boolean(snapshot?.hud?.approx_clock && !snapshot?.hud?.clock);
}

/**
 * Prefers server-backed colored `snapshot.messages` (oldest-first) when present
 * and falls back to the client rolling log buffer.
 * @returns {Array<{ id?: number, kind?: string, tone?: string, count?: number, text: string }>}
 */
function effectiveLogs() {
  const approx = approxClockActive();
  if (Array.isArray(snapshot?.messages) && snapshot.messages.length > 0) {
    return snapshot.messages.slice(-MAX_LOG_ENTRIES).map((entry) => ({
      id: entry.id,
      tone: entry.tone,
      count: entry.count ?? 1,
      text: redactApproxClockText(entry.text ?? '', approx),
    }));
  }
  return logs.map((entry) => ({
    kind: entry.kind,
    tone: entry.kind === 'refused' ? 'danger' : entry.kind === 'event' ? 'good' : 'neutral',
    count: entry.count,
    text: redactApproxClockText(entry.text, approx),
  }));
}

function sidebarState() {
  return {
    snapshot,
    role,
    prefs: { ...prefs, language: activeLang },
    logs: effectiveLogs(),
    inspectState,
    tilesetLoading,
    tilesetError,
  };
}

const sidebarHandlers = {
  onOpenLog: () => toggleLog(),
  onCycleSidebarStyle: () => cycleSidebarStyleLocal(),
};

/**
 * Triggers a Canvas2D frame draw (looping only while camera easing is active).
 */
function scheduleRender() {
  if (framed || accessEnded) return;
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
  if (accessEnded) return;
  if (els.appShell) {
    els.appShell.dataset.sidebarStyle = prefs.sidebar_style;
  }
  const showLobby = roomEndpoints.roomId !== null && !gateway;
  const showLogout = gateway;
  const approx = approxClockActive();
  const logEntries = effectiveLogs();

  if (els.tilesetSelect) {
    els.tilesetSelect.hidden = textOnly || !welcomed;
  }
  renderUtilityBar(
    els,
    {
      snapshot,
      role,
      prefs: { ...prefs, language: activeLang },
      tilesets: serverTilesets,
      textOnly,
      locales: serverLocales,
      lastRefused,
      connected,
      tilesetLoading,
      tilesetError,
      gateway,
      welcomed,
      showLobby,
      showLogout,
      showUtilityBar: prefs.show_utility_bar,
    },
    {
      onWalk: () => sendCommand({ cmd: 'walk' }),
      onStop: () => sendCommand({ cmd: 'stop' }),
      onToggleUtilityBar: () => toggleUtilityBar(),
      onOpenMenu: () => toggleMenu(),
      onCharacter: () => sendCommand(snapshot?.mode === 'character' ? { cmd: 'back' } : { cmd: 'key', key: '%' }),
      onActions: () => toggleActionMenu(),
      onOpenHelp: () => toggleHelp(),
      onCycleSidebarStyle: () => cycleSidebarStyleLocal(),
      onLobby: () => performLobbyNav(),
      onLogout: () => performLogout(),
    },
  );

  renderSidebar(els, sidebarState(), sidebarHandlers);

  // The server translates the entries. Switch the surrounding labels in
  // the same frame so a slow F2 reply never leaves a two-language sheet.
  const snapshotLang = normalizeLocale(snapshot?.language) ?? activeLang;
  renderListModal(els.listModal, els.cursorBanner, snapshot, role, snapshotLang, {
    onCommand: sendCommand,
    onEditSubmit: submitEditText,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  renderScreenModal(els.screenModal, snapshot, role, snapshotLang, {
    onCommand: sendCommand,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  renderSlotModal(els.slotModal, snapshot, role, snapshotLang, {
    onCommand: sendCommand,
  });

  renderHelpModal(els.helpModal, helpOpen, activeLang, prefs.keymap, {
    scenario: snapshot?.overmap_mini?.kind === 'scenario',
    onClose: () => {
      helpOpen = false;
      updateUI();
    },
  }, textOnly);

  renderLogModal(els.logModal, logOpen, logEntries, activeLang, approx, {
    onClose: () => {
      logOpen = false;
      updateUI();
    },
  });

  renderActionMenuModal(
    els.actionMenuModal,
    actionMenuOpen && !snapshot?.question && !snapshot?.lesson && canSendCommand(role),
    snapshot,
    role,
    activeLang,
    actionMenuIndex,
    {
      onClose: () => {
        actionMenuOpen = false;
        updateUI();
      },
      onSelect: (index) => {
        actionMenuIndex = index;
        updateUI();
      },
      onCommand: (cmd) => {
        actionMenuOpen = false;
        sendCommand(cmd);
        updateUI();
      },
    },
  );

  const menuState = {
    open: menuOpen && !snapshot?.question && !snapshot?.lesson,
    menuView,
    menuIndex,
    optionsTab,
    role,
    prefs: { ...prefs, language: activeLang },
    tilesets: serverTilesets,
    textOnly,
    soundpacks: serverSoundpacks,
    defaultSoundpack,
    activeSoundpack: activeSoundpackId(),
    locales: serverLocales,
    sidebarStyle: prefs.sidebar_style,
    keymapMode: prefs.keymap,
    showUtilityBar: prefs.show_utility_bar,
    gateway,
    roomId: roomEndpoints.roomId,
    showLobby,
    showLogout,
    connected,
    usedSlots: cachedSlotsUsed,
    snapshot,
  };
  const menuHandlers = {
    onResume: () => {
      menuOpen = false;
      menuView = 'pause';
      updateUI();
    },
    onOpenOptions: () => {
      menuView = 'options';
      updateUI();
    },
    onBackToPause: () => {
      menuView = 'pause';
      updateUI();
    },
    onOptionsTab: (tab) => {
      if (tab === 'ui' || tab === 'gfx' || tab === 'audio') {
        optionsTab = tab;
        updateUI();
      }
    },
    onSlots: () => {
      menuOpen = false;
      menuView = 'pause';
      toggleSlots();
    },
    onSave: () => {
      menuOpen = false;
      menuView = 'pause';
      sendCommand({ cmd: 'save' });
      updateUI();
    },
    onLoad: () => {
      menuOpen = false;
      menuView = 'pause';
      // Loading requires a selected slot and a second, explicit confirmation.
      sendCommand({ cmd: 'slot', index: snapshot?.status?.slots?.active ?? 0 });
      updateUI();
    },
    onHelp: () => {
      menuOpen = false;
      menuView = 'pause';
      helpOpen = true;
      updateUI();
    },
    onLog: () => {
      menuOpen = false;
      menuView = 'pause';
      logOpen = true;
      updateUI();
    },
    onRestart: () => {
      menuOpen = false;
      menuView = 'pause';
      sendCommand({ cmd: 'restart' });
      updateUI();
    },
    onQuit: () => {
      menuOpen = false;
      menuView = 'pause';
      sendCommand({ cmd: showLobby ? 'save_quit' : 'quit' });
      updateUI();
    },
    onLobby: () => performLobbyNav(),
    onLogout: () => performLogout(),
    onTileset: (name) => loadTileset(name),
    onLanguage: (nextLang) => setLanguage(nextLang),
    onZoomIn: () => zoomBy(1),
    onZoomOut: () => zoomBy(-1),
    onCameraToggle: () => toggleCamera(),
    onCameraCenter: () => centerCamera(),
    onVolume: (nextVol) => setVolume(nextVol),
    onSoundpack: (nextPack) => setSoundpack(nextPack),
    onToggleMusic: () => toggleMusic(),
    onSidebarStyle: (next) =>
      typeof next === 'string' ? setSidebarStyle(next) : cycleSidebarStyleLocal(),
    onKeymapMode: (next) =>
      typeof next === 'string'
        ? setKeymapMode(next)
        : setKeymapMode(prefs.keymap === 'bn' ? 'crt' : 'bn'),
    onToggleUtilityBar: () => toggleUtilityBar(),
  };
  lastMenuState = menuState;
  lastMenuHandlers = menuHandlers;
  renderMenuModal(els.menuModal, menuState, menuHandlers);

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
  const { eraseCount, added } = planEditSubmission(prevText, nextText, snapshot?.list?.edit?.limit);
  for (let i = 0; i < eraseCount; i += 1) {
    sendCommand({ cmd: 'key', key: '\u0008' });
  }
  if (added.length > 0) {
    sendCommand({ cmd: 'text', text: added });
  }
  sendCommand({ cmd: 'key', key: '\n' });
}

/**
 * Loads a tileset asynchronously, cancelling any superseded load with AbortController.
 * @param {string} name
 */
async function loadTileset(name) {
  if (framed || !welcomed || textOnly || accessEnded) return;
  const chosen = serverTilesets.includes(name) ? name : DEFAULT_TILESET;
  if (tilesetLoading && loadingTilesetName === chosen) {
    return;
  }
  if (!tilesetLoading && renderer.atlas?.name === chosen) {
    return;
  }
  if (atlasAbortController) {
    atlasAbortController.abort();
  }
  const controller = new AbortController();
  atlasAbortController = controller;
  const seq = ++atlasLoadSeq;
  tilesetLoading = true;
  loadingTilesetName = chosen;
  tilesetError = null;
  const ko = isKorean(activeLang);
  setStatusBanner(ko ? `타일셋 로딩 중: ${chosen}…` : `Loading tileset: ${chosen}…`);
  updateUI();
  try {
    const atlas = await TileAtlas.load(chosen, {
      signal: controller.signal,
      onProgress: (done, total) => {
        if (seq !== atlasLoadSeq || controller.signal.aborted) return;
        setStatusBanner(
          ko
            ? `타일셋 로딩 중: ${chosen} (${done}/${total})`
            : `Loading tileset: ${chosen} (${done}/${total})`,
        );
      },
    });
    if (seq !== atlasLoadSeq || controller.signal.aborted) return;
    atlasAbortController = null;
    renderer.setAtlas(atlas, prefs.zoom);
    prefs.tileset = chosen;
    savePreferences(getSafeStorage(window), prefs);
    tilesetLoading = false;
    loadingTilesetName = '';
    if (connected) {
      setStatusBanner(null);
    }
    updateUI();
  } catch (err) {
    if (seq !== atlasLoadSeq || controller.signal.aborted) return;
    atlasAbortController = null;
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
  savePreferences(getSafeStorage(window), prefs);
  sendMessage({ type: 'language', language: activeLang });
  requestInspect(true);
  updateUI();
}

function toggleHelp() {
  helpOpen = !helpOpen;
  if (helpOpen) {
    menuOpen = false;
    logOpen = false;
    actionMenuOpen = false;
  }
  updateUI();
}

function toggleLog() {
  logOpen = !logOpen;
  if (logOpen) {
    menuOpen = false;
    helpOpen = false;
    actionMenuOpen = false;
  }
  updateUI();
}

function toggleMenu() {
  menuOpen = !menuOpen;
  if (menuOpen) {
    helpOpen = false;
    logOpen = false;
    actionMenuOpen = false;
  }
  updateUI();
}

function toggleActionMenu() {
  if (!canSendCommand(role) || !snapshot?.map || snapshot?.mode !== 'move') return;
  actionMenuOpen = !actionMenuOpen;
  if (actionMenuOpen) {
    actionMenuIndex = 0;
    menuOpen = false;
    helpOpen = false;
    logOpen = false;
  }
  updateUI();
}

function toggleSlots() {
  if (!canSendCommand(role) || !snapshot) return;
  const open = snapshot.status?.slots?.selected != null;
  const target = open ? null : (snapshot.status?.slots?.active ?? 0);
  helpOpen = false;
  logOpen = false;
  actionMenuOpen = false;
  menuOpen = false;
  sendCommand({ cmd: 'slot', index: target });
}

function setSidebarStyle(next) {
  prefs.sidebar_style = normalizeSidebarStyle(next);
  if (els.appShell) {
    els.appShell.dataset.sidebarStyle = prefs.sidebar_style;
  }
  savePreferences(getSafeStorage(window), prefs);
  updateUI();
  scheduleRender();
}

function cycleSidebarStyleLocal() {
  setSidebarStyle(cycleSidebarStyle(prefs.sidebar_style));
}

function setKeymapMode(next) {
  prefs.keymap = normalizeKeymapMode(next);
  savePreferences(getSafeStorage(window), prefs);
  updateUI();
}

function toggleUtilityBar() {
  prefs.show_utility_bar = !prefs.show_utility_bar;
  savePreferences(getSafeStorage(window), prefs);
  updateUI();
  scheduleRender();
}

function setSoundpack(nextPack) {
  if (nextPack === 'synth') {
    prefs.soundpack = 'synth';
  } else if (typeof nextPack === 'string' && isSafeSoundpackId(nextPack)) {
    prefs.soundpack = nextPack;
  } else {
    prefs.soundpack = null;
  }
  savePreferences(getSafeStorage(window), prefs);
  soundPlayer.load(activeSoundpackId()).then(() => syncMusicState());
  updateUI();
}

function toggleMusic() {
  prefs.music = prefs.music === false;
  savePreferences(getSafeStorage(window), prefs);
  syncMusicState();
  updateUI();
}

function setVolume(raw) {
  prefs.volume = Math.max(0, Math.min(100, Number(raw) || 0));
  savePreferences(getSafeStorage(window), prefs);
  if (els.volumeIcon) {
    els.volumeIcon.textContent = prefs.volume > 0 ? '♪' : '✕';
  }
  if (els.volumeSlider && els.volumeSlider.value !== String(prefs.volume)) {
    els.volumeSlider.value = String(prefs.volume);
  }
  syncMusicState();
}

function showPlayerConflictBanner() {
  if (atlasAbortController) {
    atlasAbortController.abort();
    atlasAbortController = null;
    tilesetLoading = false;
    loadingTilesetName = '';
  }
  els.statusBanner.hidden = false;
  els.statusBanner.className = 'status-banner error';
  els.statusBanner.textContent = '';
  const msg = document.createElement('div');
  msg.textContent = isKorean(activeLang)
    ? '다른 플레이어가 이미 접속 중입니다. 관전 모드로 보거나 연결이 해제된 뒤 다시 시도하세요.'
    : 'Another player is already connected. Open watch mode or retry after they disconnect.';
  const actions = document.createElement('div');
  actions.className = 'status-actions';
  const watchBtn = document.createElement('button');
  watchBtn.type = 'button';
  watchBtn.className = 'control-btn btn-accent';
  watchBtn.textContent = isKorean(activeLang) ? '관전 모드로 열기' : 'Open Watch Mode';
  watchBtn.addEventListener('click', () => {
    window.location.assign(roomEndpoints.watchHref);
  });
  const retryBtn = document.createElement('button');
  retryBtn.type = 'button';
  retryBtn.className = 'control-btn';
  retryBtn.textContent = isKorean(activeLang) ? '다시 시도' : 'Retry';
  retryBtn.addEventListener('click', () => {
    playerConflict = false;
    reconnectAttempt = 0;
    connect();
  });
  actions.appendChild(watchBtn);
  actions.appendChild(retryBtn);
  els.statusBanner.appendChild(msg);
  els.statusBanner.appendChild(actions);
}

function toggleLanguage() {
  setLanguage(isKorean(activeLang) ? 'en' : 'ko');
}

function toggleCamera() {
  prefs.fixed_camera = !prefs.fixed_camera;
  if (prefs.fixed_camera && snapshot?.scene?.player?.at) {
    renderer.anchor = { ...(snapshot.scene.focus ?? snapshot.scene.player.at) };
  }
  savePreferences(getSafeStorage(window), prefs);
  updateUI();
}

function centerCamera() {
  renderer.centerCamera();
  scheduleRender();
}

function cycleTileset() {
  if (textOnly) return;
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
  savePreferences(getSafeStorage(window), prefs);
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
  if (Array.isArray(snapshot?.status?.slots?.used)) {
    cachedSlotsUsed = snapshot.status.slots.used.slice(0, 4);
  }
  const modalOpen = Boolean(
    !snapshot?.map ||
      snapshot?.list ||
      snapshot?.question ||
      snapshot?.lesson ||
      snapshot?.status?.slots?.selected != null,
  );
  if (
    (lastMode !== null && lastMode !== snapshot?.mode) ||
    modalOpen !== hadModalOpen
  ) {
    if (
      document.activeElement instanceof HTMLElement &&
      els.bnSidebar?.contains(document.activeElement)
    ) {
      document.activeElement.blur();
    }
    actionMenuOpen = false;
  }
  lastMode = snapshot?.mode ?? null;
  hadModalOpen = modalOpen;
  if (!snapshot?.map || snapshot?.question || snapshot?.lesson) {
    renderer.hovered = null;
  }
  if (snapshot?.status?.route?.moving === true) {
    pendingStopSuppress = false;
  }
  lastRefused = refusedCode;
  // Record shown sprites synchronously on every WS snapshot so backgrounded
  // tabs (e.g. ?role=watch with throttled rAF) stay 100% synced with Player.
  renderer.rememberShownCells(snapshot?.scene, snapshot?.action);
  if (refusedCode) {
    pushLog('refused', refusalText(refusedCode, activeLang));
    playUiSound('menu_error');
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
      reconnectAttempt = 0;
      playerConflict = false;
      helpOpen = false;
      logOpen = false;
      actionMenuOpen = false;
      actionMenuIndex = 0;
      menuOpen = false;
      pendingStopSuppress = false;
      prevSnapshotAction = null;
      cachedSlotsUsed = null;
      logs.length = 0;
      lastLogKey = '';
      role = resolveEffectiveRole(requestedRole, msg.role);
      welcomed = true;
      gateway = msg.gateway === true;
      textOnly = gateway || (Array.isArray(msg.tilesets) && msg.tilesets.length === 0);
      if (textOnly) {
        // The gateway and media-free lobbies use canvas glyphs. Preserve
        // the user's local preference without requesting a sprite sheet.
        atlasAbortController?.abort();
        renderer.atlas = null;
        tilesetLoading = false;
        tilesetError = null;
      }
      if (!textOnly && Array.isArray(msg.tilesets)) {
        const allowed = msg.tilesets.filter((t) => typeof t === 'string' && TILESETS.includes(t));
        serverTilesets = allowed.length > 0 ? allowed : [...TILESETS];
      }
      serverSoundpacks = Array.isArray(msg.soundpacks)
        ? msg.soundpacks.filter((p) => p && typeof p.id === 'string' && isSafeSoundpackId(p.id))
        : [];
      defaultSoundpack =
        typeof msg.default_soundpack === 'string' && isSafeSoundpackId(msg.default_soundpack)
          ? msg.default_soundpack
          : '';
      soundPlayer.load(activeSoundpackId()).then(() => syncMusicState());
      if (Array.isArray(msg.locales)) {
        serverLocales = normalizeServerLocales(msg.locales);
      }
      const fallbackTileset =
        typeof msg.default_tileset === 'string' && serverTilesets.includes(msg.default_tileset)
          ? msg.default_tileset
          : serverTilesets.includes(DEFAULT_TILESET)
            ? DEFAULT_TILESET
            : serverTilesets[0];
      const preferredTileset = serverTilesets.includes(prefs.tileset)
        ? prefs.tileset
        : fallbackTileset;
      if (!textOnly && preferredTileset !== prefs.tileset) {
        prefs.tileset = preferredTileset;
        savePreferences(getSafeStorage(window), prefs);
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
      if (!textOnly && renderer.atlas?.name !== preferredTileset && loadingTilesetName !== preferredTileset) {
        loadTileset(preferredTileset);
      } else if (!tilesetLoading) {
        setStatusBanner(null);
      }
      break;
    }
    case 'snapshot': {
      if (msg.reply === 'menu') {
        menuOpen = !menuOpen;
        if (menuOpen) {
          helpOpen = false;
          logOpen = false;
          actionMenuOpen = false;
        }
        applySnapshot(msg.snapshot, null);
        break;
      }
      if (msg.reply === 'quit') {
        if (roomEndpoints.roomId !== null && !gateway) {
          const target = role === 'watch' || msg.snapshot?.hud?.finished ? '/#runs' : '/#load';
          performLobbyNav(target);
          return;
        }
        quitReceived = true;
        menuOpen = false;
        helpOpen = false;
        logOpen = false;
        actionMenuOpen = false;
        if (reconnectTimer !== null) {
          window.clearTimeout(reconnectTimer);
          reconnectTimer = null;
        }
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
      const code = msg.code ?? 'not_now';
      if (gateway && role === 'watch' && code === 'read_only' && !msg.snapshot) {
        lastRefused = code;
        updateUI();
        break;
      }
      if (
        pendingStopSuppress &&
        code === 'not_now' &&
        !msg.snapshot?.status?.route?.moving
      ) {
        pendingStopSuppress = false;
        applySnapshot(msg.snapshot, null);
        break;
      }
      pendingStopSuppress = false;
      applySnapshot(msg.snapshot, code);
      break;
    }
    case 'inspect': {
      inspectState = {
        x: msg.x,
        y: msg.y,
        text: localizeInspectText(msg.text ?? '', activeLang),
      };
      renderSidebar(els, sidebarState(), sidebarHandlers);
      break;
    }
  }
}

/** Remove the old game from sight and keep this page disconnected. */
function endAccess(message) {
  if (accessEnded) return;
  accessEnded = true;
  if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
  atlasAbortController?.abort();
  soundPlayer.stop();
  connected = false;
  const socket = ws;
  ws = null;
  socket?.close();
  snapshot = null;
  inspectState = null;
  cachedSlotsUsed = null;
  logs.length = 0;
  if (rafId !== null) window.cancelAnimationFrame(rafId);
  rafId = null;
  renderDirty = false;
  syncStrideTimer();
  sceneReconstructor.reset();
  renderer.resetMemory();
  els.mapCanvas.width = 0;
  const panel = document.createElement('main');
  panel.className = 'session-ended';
  const notice = document.createElement('p');
  notice.setAttribute('role', 'alert');
  notice.textContent = message;
  const retry = document.createElement('button');
  retry.className = 'control-btn';
  retry.textContent = isKorean(activeLang) ? '다시 접속' : 'Reconnect';
  retry.addEventListener('click', () => window.location.reload());
  panel.append(notice, retry);
  if (roomEndpoints.roomId !== null) {
    const back = document.createElement('button');
    back.className = 'control-btn btn-accent';
    back.textContent = isKorean(activeLang) ? '로비로 돌아가기' : 'Back to Lobby';
    back.addEventListener('click', () => window.location.assign('/'));
    panel.append(back);
  }
  document.body.replaceChildren(panel);
}

function performLobbyNav(target = role === 'watch' ? '/#watch' : '/#load') {
  quitReceived = true;
  if (reconnectTimer !== null) {
    window.clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (ws) {
    const prev = ws;
    ws = null;
    if (prev.readyState === WebSocket.OPEN || prev.readyState === WebSocket.CONNECTING) {
      prev.close();
    }
  }
  window.location.replace(target);
}

async function performLogout() {
  if (!gateway || accessEnded) return;
  if (els.btnLogout) els.btnLogout.disabled = true;
  try {
    const result = await fetch('/auth/logout', {
      method: 'POST', cache: 'no-store', redirect: 'error', referrerPolicy: 'same-origin',
    });
    const message = accessEndedMessage(result.ok ? 401 : result.status, activeLang);
    if (message) {
      endAccess(message);
      return;
    }
  } catch {
    // A lost request is not proof that the server retired this session.
  }
  if (els.btnLogout) els.btnLogout.disabled = false;
  setStatusBanner(isKorean(activeLang) ? '로그아웃을 확인하지 못했습니다. 다시 시도하세요.'
    : 'Could not confirm sign-out. Try again.', true);
}

// A history restore must authenticate again before drawing private state.
window.addEventListener('pagehide', (event) => {
  if (event.persisted && gateway) {
    endAccess(accessEndedMessage(401, activeLang));
    return;
  }
  if (!gateway && roomEndpoints.roomId !== null) {
    if (reconnectTimer !== null) {
      window.clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (ws) {
      const prev = ws;
      ws = null;
      if (prev.readyState === WebSocket.OPEN || prev.readyState === WebSocket.CONNECTING) {
        prev.close();
      }
    }
  }
});

window.addEventListener('pageshow', (event) => {
  if (event.persisted && !gateway && roomEndpoints.roomId !== null && !ws && !accessEnded && !quitReceived) {
    connect();
  }
});

function connect() {
  if (framed || quitReceived || accessEnded) {
    return;
  }
  if (roomEndpoints.invalid || !roomEndpoints.wsPath) {
    endAccess(
      isKorean(activeLang)
        ? '잘못된 방 주소입니다. 로비에서 다시 입장하세요.'
        : 'Invalid room link. Enter from the lobby.',
    );
    return;
  }
  if (reconnectTimer !== null) {
    window.clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (ws) {
    const prev = ws;
    ws = null;
    if (prev.readyState === WebSocket.OPEN || prev.readyState === WebSocket.CONNECTING) {
      prev.close();
    }
  }
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const url = `${proto}//${window.location.host}${roomEndpoints.wsPath}`;
  setStatusBanner(isKorean(activeLang) ? '서버에 연결 중…' : 'Connecting to server…');
  const socket = new WebSocket(url);
  ws = socket;
  let opened = false;

  socket.addEventListener('open', () => {
    if (ws !== socket) return;
    opened = true;
    connected = true;
    quitReceived = false;
    playerConflict = false;
    if (!tilesetLoading && !tilesetError) {
      setStatusBanner(null);
    }
    updateUI();
  });

  socket.addEventListener('message', (ev) => {
    if (ws !== socket) return;
    const msg = parseServerMessage(ev.data);
    if (msg) {
      handleServerMessage(msg);
    }
  });

  socket.addEventListener('close', async (event) => {
    if (ws !== socket) return;
    ws = null;
    connected = false;
    pointerDown = false;
    pointerDragged = false;
    syncStrideTimer();
    sceneReconstructor.reset();
    renderer.resetMemory();
    keyRepeatGuard.reset();
    const ended = event.code === 4401 && roomEndpoints.roomId !== null && !gateway
      ? (isKorean(activeLang) ? '플레이 세션이 종료되었습니다. 로비로 돌아가세요.' : 'This session ended. Return to the lobby.')
      : accessEndedMessage(event.code, activeLang);
    if (ended) {
      endAccess(ended);
      return;
    }
    if (!quitReceived && !framed && (!opened || gateway)) {
      try {
        const res = await fetch(roomEndpoints.statusPath, {
          cache: 'no-store', redirect: 'error', signal: AbortSignal.timeout(5000),
        });
        if (accessEnded || ws !== null) return;
        // No welcome arrives when the owner slot is busy. Keep sign-out
        // available on that page without treating local capacity as logout.
        if (res.headers.get('X-CRT-Gateway') === '1') gateway = true;
        if (!gateway && roomEndpoints.roomId !== null && res.status === 404) {
          endAccess(
            isKorean(activeLang)
              ? '방이 종료되었거나 존재하지 않습니다.'
              : 'This room has closed or does not exist.',
          );
          return;
        }
        const message = gateway || res.status !== 503
          ? accessEndedMessage(res.status, activeLang) : null;
        if (message) {
          endAccess(message);
          return;
        }
        if (res.ok) {
          const st = await res.json();
          if (prefs.language === null) {
            const srvLang = normalizeLocale(st?.lang);
            if (srvLang) {
              activeLang = srvLang;
              document.documentElement.lang = htmlLangTag(activeLang);
            }
          }
          if (!opened && requestedRole === 'player' && st?.player_connected === true) {
            playerConflict = true;
            showPlayerConflictBanner();
            updateUI();
            return;
          }
          if (
            !opened
            && roomEndpoints.roomId !== null
            && Number.isFinite(st?.connected_users)
            && Number.isFinite(st?.max_users)
            && st.connected_users >= st.max_users
          ) {
            endAccess(
              isKorean(activeLang)
                ? `서버 정원이 가득 찼습니다 (${st.connected_users}/${st.max_users}). 잠시 후 다시 시도하세요.`
                : `Server is full (${st.connected_users}/${st.max_users}). Please retry shortly.`,
            );
            return;
          }
        }
      } catch {
        // Fall through to standard reconnect backoff.
      }
    }
    if (!quitReceived && !framed && !playerConflict && !accessEnded && ws === null) {
      const delay = computeReconnectDelayMs(reconnectAttempt);
      if (delay !== null) {
        reconnectAttempt += 1;
        setStatusBanner(
          isKorean(activeLang)
            ? `연결이 끊어졌습니다. 다시 연결 중… (${reconnectAttempt}/${MAX_RECONNECT_ATTEMPTS})`
            : `Disconnected from server. Reconnecting… (${reconnectAttempt}/${MAX_RECONNECT_ATTEMPTS})`,
          true,
        );
        reconnectTimer = window.setTimeout(() => {
          reconnectTimer = null;
          connect();
        }, delay);
      } else {
        setStatusBanner(
          isKorean(activeLang)
            ? '연결이 끊어졌습니다. 페이지를 새로고침하세요.'
            : 'Disconnected from server. Reload the page to reconnect.',
          true,
        );
      }
    }
    updateUI();
  });

  socket.addEventListener('error', () => {
    if (ws !== socket) return;
    connected = false;
    syncStrideTimer();
  });
}

// Unlock Web Audio and start optional BGM stream on first user interaction.
window.addEventListener('pointerdown', unlockAudio, { passive: true });
window.addEventListener('keydown', unlockAudio, { passive: true });
window.addEventListener('pagehide', () => soundPlayer.stop());

// Utility strip controls (toggle/menu/help/lobby/logout wired via renderUtilityBar .onclick)
els.tilesetSelect?.addEventListener('change', () => {
  if (!els.tilesetSelect) return;
  loadTileset(els.tilesetSelect.value);
  els.tilesetSelect.blur();
});
els.langSelect?.addEventListener('change', () => {
  if (!els.langSelect) return;
  setLanguage(els.langSelect.value);
  els.langSelect.blur();
});
els.zoomOut?.addEventListener('click', () => zoomBy(-1));
els.zoomIn?.addEventListener('click', () => zoomBy(1));
els.cameraToggle?.addEventListener('click', toggleCamera);
els.cameraCenter?.addEventListener('click', centerCamera);
els.volumeSlider?.addEventListener('input', () => {
  if (!els.volumeSlider) return;
  setVolume(els.volumeSlider.value);
});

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

// Blur mouse-clicked utility/sidebar/footer buttons so Enter/Space stay on the game.
document.addEventListener('click', (ev) => {
  if (ev.detail > 0 && ev.target instanceof Element) {
    const btn = ev.target.closest('button');
    if (
      btn &&
      (btn.closest('.utility-strip') ||
        btn.closest('.corner-bar') ||
        btn.closest('.utility-corner') ||
        btn.closest('.viewport-footer') ||
        btn.closest('.bn-sidebar') ||
        btn.closest('.sidebar') ||
        btn.closest('.hud-bar') ||
        btn.closest('.footer-bar'))
    ) {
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

function closeTopLocalOverlay() {
  if (helpOpen) {
    helpOpen = false;
    updateUI();
    return true;
  }
  if (logOpen) {
    logOpen = false;
    updateUI();
    return true;
  }
  if (actionMenuOpen) {
    actionMenuOpen = false;
    updateUI();
    return true;
  }
  if (menuOpen) {
    if (menuView === 'options') {
      menuView = 'pause';
      updateUI();
      return true;
    }
    menuOpen = false;
    menuView = 'pause';
    updateUI();
    return true;
  }
  return false;
}

/** @type {any} */
let lastMenuState = null;
/** @type {any} */
let lastMenuHandlers = null;

/**
 * Keyboard navigation inside the BN Esc Pause Menu & Tabbed Options screen.
 * @param {KeyboardEvent} ev
 */
function handleMenuKey(ev) {
  if (ev.key === 'Escape') {
    ev.preventDefault();
    closeTopLocalOverlay();
    return;
  }
  if (menuView === 'options') {
    const order = ['ui', 'gfx', 'audio'];
    if (ev.key === 'Tab' || ev.key === 'ArrowRight') {
      ev.preventDefault();
      optionsTab = order[(order.indexOf(optionsTab) + 1) % order.length];
      updateUI();
    } else if (ev.key === 'ArrowLeft') {
      ev.preventDefault();
      optionsTab = order[(order.indexOf(optionsTab) + order.length - 1) % order.length];
      updateUI();
    }
    return;
  }
  if (!lastMenuState || !lastMenuHandlers) return;
  const items = buildPauseMenuItems(lastMenuState, lastMenuHandlers);
  if (ev.key === 'ArrowUp' || ev.key === 'k') {
    ev.preventDefault();
    menuIndex = (menuIndex - 1 + items.length) % items.length;
    playUiSound('menu_move');
    updateUI();
    return;
  }
  if (ev.key === 'ArrowDown' || ev.key === 'j') {
    ev.preventDefault();
    menuIndex = (menuIndex + 1) % items.length;
    playUiSound('menu_move');
    updateUI();
    return;
  }
  if (ev.key === 'Enter' || ev.key === ' ') {
    ev.preventDefault();
    const chosen = items[menuIndex];
    if (chosen && !chosen.disabled) chosen.run?.();
    return;
  }
  if (ev.key.length === 1 && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
    const hit = items.find((i) => !i.disabled && i.key === ev.key);
    if (hit) {
      ev.preventDefault();
      hit.run?.();
    }
  }
}

/**
 * Handles keyboard navigation when the local Enter Action Menu is open.
 * @param {KeyboardEvent} ev
 */
function handleActionMenuKey(ev) {
  const actions = Array.isArray(snapshot?.actions) ? snapshot.actions : [];
  if (ev.key === 'Escape') {
    ev.preventDefault();
    actionMenuOpen = false;
    updateUI();
    return;
  }
  if (ev.key === 'ArrowUp' || ev.key === 'k') {
    ev.preventDefault();
    if (actions.length > 0) {
      actionMenuIndex = (actionMenuIndex - 1 + actions.length) % actions.length;
      playUiSound('menu_move');
      updateUI();
    }
    return;
  }
  if (ev.key === 'ArrowDown' || ev.key === 'j') {
    ev.preventDefault();
    if (actions.length > 0) {
      actionMenuIndex = (actionMenuIndex + 1) % actions.length;
      playUiSound('menu_move');
      updateUI();
    }
    return;
  }
  if (ev.key === 'Enter' || ev.key === '.') {
    ev.preventDefault();
    const chosen = actions[actionMenuIndex];
    actionMenuOpen = false;
    if (chosen?.pick) {
      sendCommand(chosen.pick);
    }
    updateUI();
    return;
  }
  if (ev.key.length === 1 && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
    const matched = actions.find((a) => a?.key === ev.key);
    if (matched?.pick) {
      ev.preventDefault();
      actionMenuOpen = false;
      sendCommand(matched.pick);
      updateUI();
    }
  }
}

function dispatchLocalAction(action) {
  switch (action) {
    case 'toggle_help':
      toggleHelp();
      break;
    case 'toggle_log':
      toggleLog();
      break;
    case 'toggle_action_menu':
      toggleActionMenu();
      break;
    case 'open_menu':
      toggleMenu();
      break;
    case 'toggle_language':
      toggleLanguage();
      break;
    case 'toggle_slots':
      toggleSlots();
      break;
    case 'toggle_camera':
      toggleCamera();
      break;
    case 'cycle_tileset':
      cycleTileset();
      break;
    case 'cycle_sidebar_style':
      cycleSidebarStyleLocal();
      break;
    case 'center_camera':
      centerCamera();
      break;
    case 'noop':
      break;
  }
}

// Keyboard handling with strict Snapshot.question repeat suppression.
window.addEventListener('keydown', (ev) => {
  if (framed) {
    return;
  }
  const target = ev.target;
  const inInput =
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement;

  // Read-only watchers only intercept explicit local shortcuts so modals and
  // browser shortcuts (Ctrl+R, F12, Arrow/Space scroll) are never hijacked.
  if (!canSendCommand(role)) {
    if (inInput) {
      return;
    }
    const action = resolveWatcherKeyAction(ev, snapshot);
    if (!action) {
      return;
    }
    ev.preventDefault();
    if (action === 'escape') {
      if (!closeTopLocalOverlay()) {
        menuOpen = true;
        menuView = 'pause';
        menuIndex = 0;
        updateUI();
      }
      return;
    }
    dispatchLocalAction(action);
    return;
  }

  // Top-priority confirmation modal always intercepts keys, ignoring repeats.
  if (snapshot?.question) {
    ev.preventDefault();
    if (keyRepeatGuard.shouldIgnore(ev, snapshot)) {
      return;
    }
    const mapped = translateDomKey(ev, snapshot, { keymap: prefs.keymap });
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
    const mapped = translateDomKey(ev, snapshot, { keymap: prefs.keymap });
    if (mapped?.kind === 'command') {
      sendCommand(mapped.command);
    }
    return;
  }

  if (inInput) {
    return;
  }

  // Local Action Menu navigation (opened via Enter on idle map in BN mode).
  if (actionMenuOpen) {
    handleActionMenuKey(ev);
    return;
  }

  // Unified cancel stack for client-owned overlays before server commands.
  if (helpOpen || logOpen || menuOpen) {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      closeTopLocalOverlay();
      return;
    }
    if (ev.key === 'F1' || (prefs.keymap === 'bn' && ev.key === '?')) {
      ev.preventDefault();
      toggleHelp();
      return;
    }
    if (prefs.keymap === 'bn' && ev.key === 'P') {
      ev.preventDefault();
      toggleLog();
      return;
    }
    if (ev.key === '}') {
      ev.preventDefault();
      cycleSidebarStyleLocal();
      return;
    }
    if (menuOpen) {
      handleMenuKey(ev);
      return;
    }
  }

  if (target instanceof HTMLButtonElement && (ev.key === 'Enter' || ev.key === ' ')) {
    return;
  }
  if (
    keyRepeatGuard.shouldIgnore(ev, snapshot, {
      allowImePhysical: prefs.keymap === 'bn',
    })
  ) {
    return;
  }

  // On Escape with active slot modal or auto-walk route, cancel those before menu.
  if (ev.key === 'Escape') {
    if (snapshot?.status?.slots?.selected != null) {
      ev.preventDefault();
      sendCommand({ cmd: 'slot', index: null });
      return;
    }
    if (snapshot?.status?.route?.moving === true) {
      ev.preventDefault();
      sendCommand({ cmd: 'stop' });
      return;
    }
  }

  const mapped = translateDomKey(ev, snapshot, {
    keymap: prefs.keymap,
    onStairsDown: detectStairUnderPlayer(snapshot?.scene, 'down'),
    onStairsUp: detectStairUnderPlayer(snapshot?.scene, 'up'),
  });
  if (!mapped) return;

  if (mapped.kind === 'local') {
    ev.preventDefault();
    dispatchLocalAction(mapped.action);
    return;
  }

  if (
    ev.key.startsWith('Arrow') ||
    ev.key === ' ' ||
    ev.key === 'PageUp' ||
    ev.key === 'PageDown' ||
    ev.key === 'Home' ||
    ev.key === 'End' ||
    ev.key === 'Escape' ||
    ev.key === 'Backspace' ||
    ev.key === 'Tab'
  ) {
    ev.preventDefault();
  }
  sendCommand(mapped.command);
});

window.addEventListener('resize', () => {
  scheduleRender();
});

if (typeof ResizeObserver === 'function') {
  if (els.viewportPane) {
    const vpResizeObserver = new ResizeObserver(() => {
      scheduleRender();
    });
    vpResizeObserver.observe(els.viewportPane);
  }
  if (els.messageLog) {
    const logResizeObserver = new ResizeObserver(() => {
      els.messageLog.scrollTop = els.messageLog.scrollHeight;
    });
    logResizeObserver.observe(els.messageLog);
  }
}

// Refuse interactive gameplay & WebSocket connections when embedded in a frame.
if (framed) {
  document.body.textContent = '';
  const blocked = document.createElement('div');
  blocked.className = 'status-banner error';
  blocked.textContent = isKorean(activeLang)
    ? '차단됨: 프레임(iframe) 내 실행은 허용되지 않습니다.'
    : 'Blocked: framing is not permitted.';
  document.body.appendChild(blocked);
} else {
  // Wait for the authenticated welcome before asking for any tileset.
  updateUI();
  connect();
}
