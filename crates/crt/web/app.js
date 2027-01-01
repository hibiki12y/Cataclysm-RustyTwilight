/**
 * Main browser client controller for Cataclysm: Rusty Twilight.
 *
 * Connects to /ws?role=player|watch, loads MSX++UnDeadPeopleEdition (default)
 * or any of the 9 BN tilesets, drives MapRenderer, manages panels/modals,
 * auto-walk Stride timer, SoundCursor dedup, and localStorage preferences.
 */

import { DEFAULT_TILESET, TileAtlas, TILESETS } from './atlas.js?v=cg35';
import { isSafeSoundpackId, SoundPackPlayer } from './audio.js?v=cg35';
import { GoalClock, LIT, renderGoals } from './goals.js?v=cg35';
import { createMobileController } from './mobile.js?v=cg35';
import {
  OPTION_TABS,
  buildActionMenuItems,
  buildPauseMenuItems,
  captureBindingKey,
  moveCharacterFocus,
  powerInput,
  powerKey,
  ruleColumnKey,
  moveVehicleView,
  openMapNote,
  overmapScrollTarget,
  renderActionMenuModal,
  renderHelpModal,
  renderListModal,
  renderLookSheet,
  renderLogModal,
  moveOption,
  renderMenuModal,
  renderQuestionModal,
  renderScreenModal,
  renderSidebar,
  showNewestMessage,
  renderSlotModal,
  renderUtilityBar,
  resetTravelDialog,
  scrollSheetText,
  turnTextPage,
} from './panels.js?v=cg35';
import {
  accessEndedMessage,
  buildClientMessage,
  buildRoomEndpoints,
  canSendCommand,
  computeReconnectDelayMs,
  cycleSidebarStyle,
  toggleSidebarPanel,
  SIDEBAR_STYLES,
  detectStairUnderPlayer,
  edgeDirection,
  EDGE_SCROLL_RATES,
  getSafeStorage,
  htmlLangTag,
  inspectTarget,
  isFramedWindow,
  isKorean,
  KeyRepeatGuard,
  loadPreferences,
  loadTutorial,
  saveTutorial,
  tutorialRoom,
  LOCALES,
  localizeInspectText,
  lookCursorFocus,
  mapClickCommand,
  MAX_RECONNECT_ATTEMPTS,
  normalizeKeymapMode,
  normalizeLocale,
  normalizeServerLocales,
  normalizeSidebarStyle,
  overmapOffset,
  parseRole,
  parseServerMessage,
  planEditSubmission,
  pointedLookCommand,
  resolveEffectiveRole,
  resolveGameplayKey,
  resolveInitialLanguage,
  resolveWatcherKeyAction,
  savePreferences,
  commandStep,
  mapSquare,
  MAX_UNANSWERED_REPEATS,
  restoreRepeats,
  Unanswered,
  walksFreely,
  SceneReconstructor,
  selectPlayableSoundCues,
  SoundCursor,
  STRIDE_INTERVAL_MS,
  strideStep,
  onFoot,
  MAX_UNANSWERED_STRIDES,
  menuWheelCommand,
  targetWheelCommand,
  translateDomKey,
  MAX_ZOOM_STEPS,
  nextZoom,
  zoomPixels,
  zoomScale,
  showColors,
} from './protocol.js?v=cg35';
import { MapRenderer, REDRAW_MS, reprojectPan } from './renderer.js?v=cg35';
import { drawPixelMinimap, moveSidebarCursor, SIDEBAR_PANELS } from './sidebar.js?v=cg35';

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
  btnStripMobilePad: document.getElementById('btn-strip-mobile-pad'),
  btnLobby: document.getElementById('btn-lobby'),
  btnLogout: /** @type {HTMLButtonElement | null} */ (document.getElementById('btn-logout')),
  viewportPane: document.getElementById('viewport-pane'),
  mapCanvas: /** @type {HTMLCanvasElement} */ (document.getElementById('map-canvas')),
  cursorBanner: document.getElementById('cursor-banner'),
  mobileDpad: document.getElementById('mobile-dpad'),
  mobileDpadMin: document.getElementById('mobile-dpad-min'),
  mobileDock: document.getElementById('mobile-dock'),
  mobileActionBar: document.getElementById('mobile-action-bar'),
  mobileKbBar: document.getElementById('mobile-kb-bar'),
  mobileKbInput: /** @type {HTMLInputElement | null} */ (document.getElementById('mobile-kb-input')),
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
  btnMobilePad: document.getElementById('btn-mobile-pad'),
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
  bnMana: document.getElementById('bn-mana'),
  bnSound: document.getElementById('bn-sound'),
  lookSheet: document.getElementById('look-sheet'),
  goalPanel: document.getElementById('goal-panel'),
  bnMap: /** @type {HTMLCanvasElement | null} */ (document.getElementById('bn-map')),
  bnLogSection: document.getElementById('bn-log-section'),
  bnVehicle: document.getElementById('bn-vehicle'),
  logTitle: document.getElementById('log-title'),
  messageLog: document.getElementById('message-log'),
  slotModal: document.getElementById('slot-modal'),
  helpModal: document.getElementById('help-modal'),
  menuModal: document.getElementById('menu-modal'),
  logModal: document.getElementById('log-modal'),
  actionMenuModal: document.getElementById('action-menu-modal'),
  questionModal: document.getElementById('question-modal'),
};

const framed = isFramedWindow(window);
const requestedRole = parseRole(window.location.search);
const roomEndpoints = buildRoomEndpoints(window.location.search, requestedRole);
const inTutorial = tutorialRoom(roomEndpoints.roomId);
let role = requestedRole;
let prefs = loadPreferences(getSafeStorage(window), role);
/** @type {string} */
let activeLang = prefs.language ?? 'ko';
document.documentElement.lang = htmlLangTag(activeLang);
if (prefs.colors) showColors(prefs.colors, document.documentElement.style);
if (els.appShell) {
  els.appShell.dataset.sidebarStyle = prefs.sidebar_style;
}
const renderer = new MapRenderer(els.mapCanvas);
const sceneReconstructor = new SceneReconstructor();
const soundCursor = new SoundCursor();
const keyRepeatGuard = new KeyRepeatGuard();
const unanswered = new Unanswered();
const goalClock = new GoalClock();
const mobileController = createMobileController({
  win: window,
  doc: document,
  els,
  onVirtualKey: (spec) => dispatchVirtualKey(spec),
  onLocalAction: (action) => dispatchLocalAction(action),
  onPrefsChange: (patch) => updateMobilePrefs(patch),
  canRepeat: () => unanswered.count < MAX_UNANSWERED_REPEATS,
});
els.btnMobilePad?.addEventListener('click', () => mobileController.toggleMode(prefs));
els.btnStripMobilePad?.addEventListener('click', () => mobileController.toggleMode(prefs));
let goalTimer = null;
let goalLevel = 0;
// Wide pages have room for the finished goals.
let goalsOpen = !window.matchMedia?.('(max-width: 680px)').matches;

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
/** The mods of the game, which bring tiles of their own. @type {string[]} */
let worldMods = [];
let quitReceived = false;
let playerConflict = false;
let helpOpen = false;
let helpKeybindings = false;
let logOpen = false;
let showMinimap = true;
let localQuestion = null;
let actionMenuOpen = false;
let actionMenuIndex = 0;
let actionMenuCategory = '';
let menuOpen = false;
/** @type {'pause' | 'options'} */
let menuView = 'pause';
let sidebarCursor = { column: 0, row: 0 };
let menuIndex = 0;
/** @type {'ui' | 'gfx' | 'audio'} */
let optionsTab = 'ui';
/** @type {boolean[] | null} */
let cachedSlotsUsed = null;
let pendingStopSuppress = false;
let pendingRecipeKey = false;
/** @type {number | null} */
let pendingTravelSerial = null;
let edgeScroll = null;
let pendingChartStep = null;
// Ignore new edge gestures while a key, click or language change can
// still replace the chart. Each of these receives a snapshot.
let chartRepliesDue = 0;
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
let tilesetLoading = false;
let loadingTilesetName = '';
/** @type {string | null} */
let tilesetError = null;
let atlasLoadSeq = 0;
/** @type {AbortController | null} */
let atlasAbortController = null;
/** The pictures that the pack on the map still loads. @type {AbortController | null} */
let picturesAbortController = null;
/** Whether the banner tells about pictures for the next frame. */
let picturesBanner = false;
/** @type {number | null} */
let strideTimer = null;
/** When the last stride was sent, or the route was started. */
let strideAt = -Infinity;
/** @type {number | null} */
let rafId = null;
/** @type {number | null} */
let idleTimer = null;
/** Players who ask for less motion get a still map, as with BN's option. */
const calmMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)');
let renderDirty = true;
// Newer panels wait for the next frame to be measured.
let panelsDirty = true;
let mapRenderForced = true;
/** @type {Record<string, any> | null} */
let lastMapRenderState = null;

function sameJsonOrRef(a, b) {
  if (Object.is(a, b)) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
  return JSON.stringify(a) === JSON.stringify(b);
}

function sameSceneContent(a, b) {
  if (Object.is(a, b)) return true;
  if (!a || !b || b.isFull !== false) return false;
  if ((b.changedCells?.length ?? 0) > 0 || (b.removedKeys?.length ?? 0) > 0) return false;
  if (b.below !== a.below || (b.ids?.length ?? 0) !== (a.ids?.length ?? 0)) return false;
  if (b.looks && Object.keys(b.looks).length > 0) return false;
  return (
    a.zone === b.zone &&
    a.floor === b.floor &&
    a.width === b.width &&
    a.height === b.height &&
    a.guided === b.guided &&
    sameJsonOrRef(a.window, b.window) &&
    sameJsonOrRef(a.player, b.player) &&
    sameJsonOrRef(a.focus, b.focus) &&
    sameJsonOrRef(a.monsters, b.monsters) &&
    sameJsonOrRef(a.npcs, b.npcs) &&
    sameJsonOrRef(a.bodies, b.bodies) &&
    sameJsonOrRef(a.marks, b.marks) &&
    sameJsonOrRef(a.flashes, b.flashes)
  );
}

function captureMapRenderState() {
  const nearbyAt = snapshot?.list?.id === 'listitems' ? snapshot.list.nearby?.at : null;
  return {
    scene: snapshot?.scene ?? null,
    sceneIdsLen: snapshot?.scene?.ids?.length ?? 0,
    mode: snapshot?.mode ?? null,
    aim: snapshot?.aim ?? null,
    route: snapshot?.status?.route ?? null,
    slotSelected: snapshot?.status?.slots?.selected ?? null,
    question: snapshot?.question ?? null,
    nearbyX: nearbyAt?.x ?? null,
    nearbyY: nearbyAt?.y ?? null,
    zoom: prefs.zoom,
    zoomSteps: prefs.zoom_steps,
    fixedCamera: prefs.fixed_camera,
    tileset: prefs.tileset,
    atlas: renderer.atlas,
    coming: renderer.coming,
    held: Boolean(renderer.held),
    goalLevel,
    goalMark: snapshot?.goals?.mark ?? null,
    moving: Boolean(renderer.moving),
    map: Boolean(snapshot?.map),
    weather: snapshot?.env?.weather_id ?? '',
    season: snapshot?.env?.season ?? '',
    nearby: snapshot?.nearby ?? null,
  };
}

function mapRenderStateChanged(prev, next) {
  if (!prev) return true;
  if (
    prev.mode !== next.mode ||
    prev.slotSelected !== next.slotSelected ||
    prev.nearbyX !== next.nearbyX ||
    prev.nearbyY !== next.nearbyY ||
    prev.zoom !== next.zoom ||
    prev.zoomSteps !== next.zoomSteps ||
    prev.fixedCamera !== next.fixedCamera ||
    prev.tileset !== next.tileset ||
    prev.atlas !== next.atlas ||
    prev.coming !== next.coming ||
    prev.held !== next.held ||
    prev.goalLevel !== next.goalLevel ||
    prev.moving !== next.moving ||
    prev.map !== next.map ||
    prev.weather !== next.weather ||
    prev.season !== next.season
  ) {
    return true;
  }
  if (
    !sameJsonOrRef(prev.aim, next.aim) ||
    !sameJsonOrRef(prev.route, next.route) ||
    !sameJsonOrRef(prev.question, next.question) ||
    !sameJsonOrRef(prev.goalMark, next.goalMark) ||
    !sameJsonOrRef(prev.nearby, next.nearby)
  ) {
    return true;
  }
  if (prev.scene !== next.scene || prev.sceneIdsLen !== next.sceneIdsLen) {
    if (prev.sceneIdsLen !== next.sceneIdsLen) return true;
    return !sameSceneContent(prev.scene, next.scene);
  }
  return false;
}

const SELECTABLE_ROW_SELECTOR =
  '.list-row, .screen-row, .frame-row, .rules-row, .help-topic, .power-row, .inventory-row';
const OPTIMISTIC_NAV_KEYS = new Set([
  'ArrowUp',
  'ArrowDown',
  'PageUp',
  'PageDown',
  'Home',
  'End',
  'j',
  'k',
]);

function rowIsSelected(row) {
  if (row?.classList?.contains) return row.classList.contains('selected');
  return typeof row?.className === 'string' && row.className.split(/\s+/).includes('selected');
}

function setRowSelected(row, active) {
  if (!row) return;
  if (row.classList?.toggle) {
    row.classList.toggle('selected', active);
  } else if (typeof row.className === 'string') {
    const parts = row.className.split(/\s+/).filter(Boolean).filter((c) => c !== 'selected');
    if (active) parts.push('selected');
    row.className = parts.join(' ');
  }
  const ariaCurrent = row.getAttribute?.('aria-current');
  if (ariaCurrent === 'true' || ariaCurrent === 'false') {
    row.setAttribute('aria-current', active ? 'true' : 'false');
  }
  const ariaPressed = row.getAttribute?.('aria-pressed');
  if (ariaPressed === 'true' || ariaPressed === 'false') {
    row.setAttribute('aria-pressed', active ? 'true' : 'false');
  }
  const listCursor = row.querySelector?.('.list-cursor');
  if (listCursor) listCursor.textContent = active ? '»' : ' ';
  const rulesCursor = row.querySelector?.('.rules-cursor');
  if (rulesCursor) rulesCursor.textContent = active ? '>> ' : '   ';
}

/**
 * Moves the visual `.selected` highlight synchronously on keyboard navigation
 * inside open `listModal` / `screenModal` rows before WebSocket RTT arrives.
 * The next server snapshot reconciles the authoritative selection.
 * @param {KeyboardEvent} ev
 * @param {any} command
 */
function optimisticMoveSelection(ev, command) {
  const key = ev?.key;
  if (
    !OPTIMISTIC_NAV_KEYS.has(key) ||
    ev.ctrlKey ||
    ev.altKey ||
    ev.metaKey ||
    ev.shiftKey ||
    !snapshot ||
    snapshot.editing ||
    snapshot.question ||
    !command ||
    ['choose', 'action', 'panel', 'craft'].includes(command.cmd)
  ) {
    return;
  }
  if (
    (key === 'j' || key === 'k') &&
    (snapshot.inventory ||
      snapshot.list?.dialogue ||
      snapshot.list?.npc_confirmation ||
      snapshot.list?.id === 'fire' ||
      snapshot.list?.id === 'reload-item' ||
      snapshot.list?.rows?.some((r) => r?.shortcut === key))
  ) {
    return;
  }
  const modal =
    els.listModal && !els.listModal.hidden && snapshot.list
      ? els.listModal
      : els.screenModal && !els.screenModal.hidden && !snapshot.map
        ? els.screenModal
        : null;
  if (!modal || typeof modal.querySelectorAll !== 'function') return;
  const rows = Array.from(modal.querySelectorAll(SELECTABLE_ROW_SELECTOR));
  if (rows.length < 2) return;
  const cur = rows.findIndex(rowIsSelected);
  if (cur < 0) return;
  let next = cur;
  switch (key) {
    case 'ArrowDown':
    case 'j':
      next = Math.min(rows.length - 1, cur + 1);
      break;
    case 'ArrowUp':
    case 'k':
      next = Math.max(0, cur - 1);
      break;
    case 'PageDown':
      next = Math.min(rows.length - 1, cur + 10);
      break;
    case 'PageUp':
      next = Math.max(0, cur - 10);
      break;
    case 'Home':
      next = 0;
      break;
    case 'End':
      next = rows.length - 1;
      break;
  }
  if (next === cur) return;
  setRowSelected(rows[cur], false);
  setRowSelected(rows[next], true);
  rows[next].scrollIntoView?.({ block: 'nearest' });
}
/** @type {AudioContext | null} */
let audioCtx = null;

// A pinch owns both touches until they are lifted, including a cancelled one.
const pointers = new Map();
let pinchDistance = 0;
let pointerDragged = false;
let pointerStart = { x: 0, y: 0 };

// A server may downgrade a player request to read-only access. Only the
// effective role can select the preference record to write.
function storePreferences() {
  if (welcomed) savePreferences(getSafeStorage(window), prefs, role);
}

/** The letters of bionics and traits that `=` changed, and how to keep them. */
function powerLetters() {
  return {
    saved: prefs.power_letters,
    sort: prefs.bionic_sort ?? 'p',
    sortBy: key => {
      prefs.bionic_sort = key;
      storePreferences();
    },
    store: letters => {
      prefs.power_letters = { ...prefs.power_letters, ...letters };
      storePreferences();
    },
  };
}

/**
 * Shows a centered status overlay when connecting, loading tilesets, or closed.
 * @param {string | null} text
 * @param {boolean} [isError=false]
 */
function setStatusBanner(text, isError = false, loading = false) {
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
  els.statusBanner.className = `status-banner${isError ? ' error' : ''}${loading ? ' loading' : ''}`;
}

/**
 * Sends a protocol message through the role guard.
 * @param {Record<string, any>} message
 * @returns {boolean}
 */
function sendMessage(message) {
  // An open socket can still be waiting for its own role and map. Never
  // submit input from the previous view or queue it for the new one.
  if (framed || !welcomed) {
    return false;
  }
  const guarded = buildClientMessage(role, message);
  if (!guarded || !ws || ws.readyState !== WebSocket.OPEN) {
    return false;
  }
  ws.send(JSON.stringify(guarded));
  // Language changes also receive a snapshot. Inspections have their own reply.
  if (message.type === 'command' || message.type === 'language') {
    if (snapshot?.mode === 'overmap') chartRepliesDue++;
    const { cmd, key } = message.command ?? {};
    pendingRecipeKey = cmd === 'press' && snapshot?.mode === 'crafting' && snapshot.editing &&
      (key?.char != null || key === 'backspace');
    const stride = cmd === 'stride' || cmd === 'stride_ahead';
    if (stride || cmd === 'walk') strideAt = performance.now();
    const step = !onFoot(snapshot) ? null : stride ? strideStep(snapshot, unanswered.strides ?? Infinity)
      : walksFreely(snapshot) ? commandStep(message.command) : null;
    unanswered.sent(step, stride);
    // Take the step on the screen now. The reply corrects it if need be.
    if (step) scheduleRender();
    renderer.queueLookInput(message.command);
  }
  return true;
}

// Only a fresh pointer can change the starting square of a command.
// An unacknowledged zoom is a preview, not another mouse movement.
function lookCommand(command) {
  return pointedLookCommand(snapshot, role, renderer.hovered, command, Boolean(renderer.lookView?.pending.length));
}

/**
 * @param {Record<string, any>} command
 * @param {boolean} [scrolling]
 */
function sendCommand(command, scrolling = false) {
  if (!scrolling) stopEdgeScroll();
  if (scrollSheetText(els.screenModal, snapshot, command)) return true;
  // A chart command made for the old center cannot safely be replayed
  // at the next one. Keyboard navigation and closing remain available.
  if (pendingChartStep && command?.cmd === 'map_note') return false;
  if (command?.cmd === 'panel' && command.id === 'look' && prefs.keymap === 'bn' &&
      canSendCommand(role) && snapshot?.map && snapshot.mode === 'move' && snapshot.scene?.window) {
    const { scene, action } = snapshot;
    const center = renderer.lookStart(scene, prefs.fixed_camera, currentZoomWidth());
    if (center && (center.x !== scene.player.at.x || center.y !== scene.player.at.y)) {
      command = { cmd: 'start_look', origin: [...scene.window.origin, scene.floor],
        at: [center.x, center.y], action };
    }
  }
  if (renderer.hovered && lookCursorFocus(snapshot, role)) {
    command = lookCommand(command);
    // Do not reapply the mouse position to a repeated direction while the
    // first command is in flight. A fresh pointer movement can override it.
    renderer.hovered = null;
    // A hover reply can arrive before the click moves the server cursor.
    // It will be discarded against the old focus. Ask again when the new
    // snapshot arrives, even if it has exactly the same x, y and turn.
    lastInspectKey = '';
  }
  if (((command?.cmd === 'press' && command.key?.char === '0') ||
       (command?.cmd === 'key' && command.key === '0')) && !renderer.lookView && lookCursorFocus(snapshot, role)) {
    // LOOK resets both the server cursor and a manually panned or fixed camera.
    renderer.pan = [0, 0];
    renderer.anchor = { ...snapshot.scene.player.at };
    scheduleRender();
  }
  if (command?.cmd === 'action' && ['examine', 'pickup', 'jump', 'open', 'close'].includes(command.id) && !prefs.auto_select_target) {
    command = { ...command, id: command.id + '_manual' };
  }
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
  // Touch and keyboard share one W request. A copy of the old chart
  // can arrive before its reply, including during a language change.
  const travel = command?.cmd === 'map_note' && command.action?.op === 'travel';
  if (travel && pendingTravelSerial !== null) return false;
  const sent = sendMessage({ type: 'command', command });
  if (sent) keyRepeatGuard.onCommand(command);
  if (sent && travel) {
    pendingTravelSerial = command.action.serial;
    const button = els.screenModal.querySelector('.om-travel');
    if (button) button.disabled = true;
  }
  return sent;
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
      const boom = id === 'explosion' || id === 'flashbang';
      const length = boom ? 0.6 : 0.08;
      osc.type = id === 'pl_footstep' ? 'triangle' : boom ? 'sawtooth' : 'square';
      osc.frequency.setValueAtTime(boom ? 110 : id === 'bomb_ticking' ? 1100 : freq, now);
      osc.frequency.exponentialRampToValueAtTime(boom ? 28 : Math.max(45, freq * 0.5), now + length * 0.875);
      gain.gain.setValueAtTime(gainLevel, now);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + length);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.onended = () => {
        osc.disconnect();
        gain.disconnect();
      };
      osc.start(now);
      osc.stop(now + length + 0.005);
    }
  } catch {
    // Ignore audio errors in headless or restricted environments.
  }
}

function hasLocalOverlay() {
  return helpOpen || logOpen || menuOpen || actionMenuOpen || Boolean(localQuestion);
}

function canUseMapPointer() {
  return snapshot?.map && !hasLocalOverlay() && !snapshot.question &&
    snapshot.status?.route?.confirm_stop == null &&
    snapshot.status?.slots?.selected == null;
}

// Reading a menu must not silently spend turns on an outstanding route.
function canStride() {
  return canSendCommand(role) && connected && welcomed && !quitReceived && !pendingStopSuppress &&
    !hasLocalOverlay() && !snapshot?.question &&
    snapshot?.status?.slots?.selected == null && snapshot?.status?.route?.moving === true;
}

/**
 * Schedules or cancels the auto-walk Stride timer. Over a distant connection
 * the next strides go out before the first reply. The server checks each one
 * against the danger it finds then, and drops the rest once the route ends.
 */
function syncStrideTimer() {
  const ahead = unanswered.strides;
  const shouldWalk = canStride() && ahead !== null &&
    ahead < Math.min(snapshot.status.route.steps?.length || 1, MAX_UNANSWERED_STRIDES);

  if (shouldWalk && strideTimer === null) {
    strideTimer = window.setTimeout(() => {
      strideTimer = null;
      if (canStride() && unanswered.strides !== null) {
        sendCommand({ cmd: unanswered.strides ? 'stride_ahead' : 'stride' });
        syncStrideTimer();
      }
    }, Math.max(0, strideAt + STRIDE_INTERVAL_MS - performance.now()));
  } else if (!shouldWalk && strideTimer !== null) {
    window.clearTimeout(strideTimer);
    strideTimer = null;
  }
}

/** BN's look window, for the square under the mouse if there is one. */
function paintLookSheet() {
  if (!els.lookSheet) return;
  const pointed = lookCursorFocus(snapshot, role, renderer.visiblePointer(snapshot?.scene));
  renderLookSheet(els.lookSheet, snapshot, role, activeLang, {
    pointed: pointed && inspectState?.x === pointed.x && inspectState.y === pointed.y ? inspectState : null,
    onCommand: sendCommand, onToggleMinimap: () => dispatchLocalAction('toggle_minimap'),
  });
}

/**
 * Requests read-only View::inspect for the hovered tile, list cursor, or player.
 * @param {boolean} [force=false]
 */
function requestInspect(force = false) {
  if (!snapshot || !connected) return;
  const target = inspectTarget(snapshot, role, renderer.visiblePointer(snapshot?.scene));
  if (!target) return;
  // The reply to the last step asks again. A description of a square that
  // the survivor is about to leave would only delay the next step.
  if (!force && unanswered.walking) return;
  const key = `${snapshot.action}:${activeLang}:${snapshot.scene.floor}:${target.x},${target.y}`;
  if (!force && key === lastInspectKey) return;
  lastInspectKey = key;
  sendMessage({ type: 'inspect', x: target.x, y: target.y });
}

function approxClockActive() {
  return Boolean(snapshot?.hud?.approx_clock && !snapshot?.hud?.clock);
}

function sidebarState() {
  return {
    snapshot,
    showMinimap,
    role,
    prefs: { ...prefs, language: activeLang },
    inspectState,
    hovered: renderer.visiblePointer(snapshot?.scene),
    tilesetLoading,
    tilesetError,
  };
}

const sidebarHandlers = {
  onOpenLog: () => toggleLog(),
  onCycleSidebarStyle: () => cycleSidebarStyleLocal(),
};

/**
 * The parts of the sidebar that need its layout. Measuring in each reply
 * made the browser lay out the page again for pictures nobody saw.
 */
function finishPanels() {
  panelsDirty = false;
  showNewestMessage(els);
  if (els.bnMap?.clientHeight) drawPixelMinimap(els.bnMap, snapshot?.scene, renderer.atlas);
}

/**
 * Triggers a Canvas2D frame draw (looping only while camera easing is active).
 * @param {boolean} [map] false when only the panels changed
 */
function scheduleRender(map = true) {
  if (framed || accessEnded) return;
  renderDirty ||= map;
  if (rafId !== null) return;
  const frame = (nowMs) => {
    rafId = null;
    if (panelsDirty) finishPanels();
    if (!renderDirty) return;
    renderDirty = false;
    const animating = renderer.render(snapshot, {
      zoomIndex: prefs.zoom,
      zoomSteps: prefs.zoom_steps,
      fixedCamera: prefs.fixed_camera,
      lookPointer: lookCursorFocus(snapshot, role, renderer.visiblePointer(snapshot?.scene)),
      goal: goalLevel >= LIT ? snapshot?.goals?.mark : null,
      steps: onFoot(snapshot) ? unanswered.steps() : [],
      still: calmMotion?.matches === true,
      nowMs,
    });
    followPictures();
    // Fire, water and rain move on while the player looks at the map.
    if (renderer.moving && snapshot?.map && idleTimer === null) {
      idleTimer = window.setTimeout(() => {
        idleTimer = null;
        scheduleRender();
      }, REDRAW_MS);
    }
    if (animating) {
      renderDirty = true;
      rafId = window.requestAnimationFrame(frame);
    }
  };
  rafId = window.requestAnimationFrame(frame);
}

/** Hints come by the clock, so the panel wakes itself up for the next one. */
function paintGoals() {
  const goals = snapshot?.goals;
  if (goalTimer !== null) window.clearTimeout(goalTimer);
  goalTimer = null;
  const now = performance.now();
  goalLevel = goalClock.level(goals, now);
  renderGoals(els.goalPanel, snapshot, {
    lang: activeLang,
    level: goalLevel,
    bindings: prefs.bindings,
    canMutate: canSendCommand(role) && connected,
    open: goalsOpen,
  }, {
    onToggle: () => {
      goalsOpen = !goalsOpen;
      paintGoals();
    },
    onChapters: () => sendCommand({ cmd: 'panel', id: 'tutorial' }),
    onAction: (item) => {
      if (item.local) dispatchLocalAction(item.local);
      else sendCommand(item.pick);
    },
    onBack: () => sendCommand({ cmd: 'back' }),
  });
  if (!goals) return;
  const wait = goalClock.next(now);
  if (wait !== null) {
    goalTimer = window.setTimeout(() => {
      paintGoals();
      scheduleRender();
    }, wait + 50);
  }
  const storage = getSafeStorage(window);
  const known = loadTutorial(storage);
  if (goals.finished.some(id => !known.done.includes(id))) {
    saveTutorial(storage, { offered: true, done: [...new Set([...known.done, ...goals.finished])] });
  }
}

/**
 * Re-renders all DOM panels and schedules canvas redraw.
 */
function updateUI() {
  if (accessEnded) return;
  // A captured touch can outlive a dialog, even without a move while it is open.
  if (pointers.size && !canUseMapPointer()) resetPointers();
  syncStrideTimer();
  if (els.appShell) {
    els.appShell.dataset.sidebarStyle = prefs.sidebar_style;
  }
  const showLobby = roomEndpoints.roomId !== null && !gateway;
  const showLogout = gateway;
  const approx = approxClockActive();

  if (els.tilesetSelect) {
    els.tilesetSelect.hidden = textOnly || !welcomed;
  }
  renderUtilityBar(
    els,
    {
      snapshot,
      role,
      prefs: { ...prefs, language: activeLang },
      zoomWidth: currentZoomWidth(),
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
      onOpenKeybindings: () => toggleHelp(true),
      onSidebarOptions: () => dispatchLocalAction('sidebar_options'),
      onCycleSidebarStyle: () => cycleSidebarStyleLocal(),
      onLobby: () => performLobbyNav(),
      onLogout: () => performLogout(),
    },
  );

  paintGoals();
  renderSidebar(els, sidebarState(), sidebarHandlers);
  paintLookSheet();
  panelsDirty = true;

  // The server translates the entries. Switch the surrounding labels in
  // the same frame so a slow F2 reply never leaves a two-language sheet.
  const snapshotLang = normalizeLocale(snapshot?.language) ?? activeLang;
  const projection = renderer.atlas?.projection ?? 'square';
  const onEditSubmit = submitEditText.bind(null, snapshot);
  renderListModal(els.listModal, els.cursorBanner, snapshot, role, snapshotLang, {
    keymap: prefs.keymap,
    bindings: prefs.bindings,
    aimView: renderer.aimView?.mode,
    onAimView: dispatchLocalAction,
    lang: snapshotLang,
    onClientOptions: () => {
      sendCommand({ cmd: 'back' });
      menuOpen = true;
      menuView = 'options';
      updateUI();
    },
    onCommand: sendCommand,
    onEditSubmit,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  renderScreenModal(els.screenModal, snapshot, role, snapshotLang, {
    keymap: prefs.keymap,
    keyRepeatGuard,
    deferTravel: hasLocalOverlay(),
    travelPending: () => pendingTravelSerial !== null || pendingChartStep !== null,
    projection,
    drawChart: renderer.chartSprites ? (...args) => renderer.drawOvermap(...args) : null,
    onCommand: sendCommand,
    onSkillOffer: askSkillPurchase,
    onLocal: dispatchLocalAction,
    powerLetters: powerLetters(),
    onEditSubmit,
    onBack: () => sendCommand({ cmd: 'back' }),
  });

  if (edgeScroll) scheduleEdgeScroll();

  renderSlotModal(els.slotModal, snapshot, role, snapshotLang, {
    onCommand: sendCommand,
  });

  renderHelpModal(els.helpModal, helpOpen, activeLang, prefs.keymap, {
    snapshot,
    role,
    keybindings: helpKeybindings,
    projection,
    bindings: prefs.bindings,
    onBindings: changeGameplayKeys,
    scenario: snapshot?.overmap_mini?.kind === 'scenario',
    onClose: () => {
      helpOpen = false;
      updateUI();
    },
  }, textOnly);

  renderLogModal(els.logModal, logOpen, snapshot?.messages, activeLang, approx, {
    now: snapshot?.log_now,
    keymap: prefs.keymap,
    bindings: canSendCommand(role) && prefs.keymap === 'bn' && snapshot?.overmap_mini?.kind === 'scenario' && prefs.bindings,
    onClose: () => {
      logOpen = false;
      updateUI();
    },
  });

  renderActionMenuModal(
    els.actionMenuModal,
    actionMenuOpen && !snapshot?.question && canSendCommand(role),
    snapshot,
    role,
    activeLang,
    actionMenuIndex,
    {
      category: actionMenuCategory,
      keymap: prefs.keymap,
      bindings: prefs.bindings,
      onClose: backFromActionMenu,
      onPick: pickActionMenuItem,
    },
  );

  const menuState = {
    open: menuOpen && !snapshot?.question,
    menuView,
    sidebarCursor,
    menuIndex,
    optionsTab,
    role,
    prefs: { ...prefs, language: activeLang },
    zoomWidth: currentZoomWidth(),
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
    onTogglePanel: togglePanel,
    onResume: () => {
      menuOpen = false;
      menuView = 'pause';
      updateUI();
    },
    onActions: toggleActionMenu,
    onPanel: (id) => {
      menuOpen = false;
      sendCommand({ cmd: 'panel', id });
      updateUI();
    },
    onSaveQuit: () => dispatchLocalAction('confirm_save_quit'),
    onOpenOptions: () => {
      menuView = 'options';
      updateUI();
    },
    onColors: () => {
      menuView = 'options';
      optionsTab = 'colors';
      updateUI();
    },
    onColor: (id, color) => {
      prefs.colors = { ...prefs.colors, [id]: color || undefined };
      storePreferences();
      showColors(prefs.colors, document.documentElement.style);
      updateUI();
    },
    onGameOptions: () => {
      menuOpen = false;
      menuView = 'pause';
      sendCommand({ cmd: 'panel', id: 'options' });
      updateUI();
    },
    onBackToPause: () => {
      menuView = 'pause';
      updateUI();
    },
    onOptionsTab: (tab) => {
      if (OPTION_TABS.includes(tab)) {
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
    onHelp: () => openHelpTopics(),
    onKeybindings: () => toggleHelp(true),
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
      const cmd = showLobby ? 'save_quit' : 'quit';
      if (prefs.keymap === 'bn' && snapshot?.overmap_mini?.kind === 'scenario' && !snapshot.hud?.finished) {
        askQuit(cmd);
        return;
      }
      menuOpen = false;
      menuView = 'pause';
      sendCommand({ cmd });
      updateUI();
    },
    onLobby: () => performLobbyNav(),
    onLogout: () => performLogout(),
    onTileset: (name) => loadTileset(name),
    onLanguage: (nextLang) => setLanguage(nextLang),
    onZoomIn: () => zoomBy(1),
    onZoomOut: () => zoomBy(-1),
    onZoomSteps: steps => {
      if (Number.isInteger(steps) && steps >= 1 && steps <= MAX_ZOOM_STEPS) {
        setZoom(Math.round(prefs.zoom * steps / prefs.zoom_steps), steps);
      }
    },
    onEdgeScroll: rate => {
      if (!EDGE_SCROLL_RATES.includes(rate)) return;
      prefs.edge_scroll = rate;
      storePreferences();
      updateUI();
    },
    onAutoSelectTarget: () => {
      prefs.auto_select_target = !prefs.auto_select_target;
      storePreferences();
      updateUI();
    },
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

  renderQuestionModal(els.questionModal, localQuestion ?? snapshot, role, {
    onCommand: localQuestion ? answerLocalQuestion : sendCommand,
  });

  mobileController.update({
    prefs,
    role,
    lang: activeLang,
    snapshot,
    localOverlayOpen: hasLocalOverlay(),
    localQuestion,
    framed,
    accessEnded,
  });

  const nextMapState = captureMapRenderState();
  if (mapRenderForced || mapRenderStateChanged(lastMapRenderState, nextMapState)) {
    mapRenderForced = false;
    lastMapRenderState = nextMapState;
    scheduleRender(true);
  } else {
    scheduleRender(false);
  }
}

/**
 * @param {any} rendered
 * @param {string} prevText
 * @param {string} nextText
 */
function submitEditText(rendered, prevText, nextText) {
  if (!canSendCommand(role)) return false;
  // Queue Enter behind a live recipe key if the new filter has not arrived.
  // Never queue it behind Escape, where it would start crafting.
  if (rendered === snapshot && rendered?.editing && rendered.recipes && unanswered.count) {
    return pendingRecipeKey && prevText === nextText && sendCommand({ cmd: 'press', key: 'enter' });
  }
  const command = planEditSubmission(rendered, prevText, nextText);
  return !!command && sendCommand(command);
}

/**
 * Loads a tileset asynchronously, cancelling any superseded load with AbortController.
 * @param {string} name
 * @param {boolean} [again] load a pack once more, for a game with other mods
 */
async function loadTileset(name, again = false) {
  if (framed || !welcomed || textOnly || accessEnded) return;
  const chosen = serverTilesets.includes(name) ? name : DEFAULT_TILESET;
  if (!again && tilesetLoading && loadingTilesetName === chosen) {
    return;
  }
  if (!again && !tilesetLoading && renderer.atlas?.name === chosen) {
    return;
  }
  if (atlasAbortController) {
    atlasAbortController.abort();
  }
  const controller = new AbortController();
  atlasAbortController = controller;
  renderer.coming = null;
  const seq = ++atlasLoadSeq;
  tilesetLoading = true;
  loadingTilesetName = chosen;
  tilesetError = null;
  const ko = isKorean(activeLang);
  setStatusBanner(ko ? `타일셋 로딩 중: ${chosen}…` : `Loading tileset: ${chosen}…`, false, true);
  updateUI();
  try {
    const atlas = await TileAtlas.load(chosen, {
      signal: controller.signal,
      mods: worldMods,
      onPicture: (needed, error) => {
        if (controller.signal.aborted) return;
        if (error) return failTileset(chosen, error);
        // The panels hold pictures too: the small map and the chart.
        const { waits } = (renderer.coming ?? renderer.atlas).pictures;
        if (needed && !waits) {
          mapRenderForced = true;
          updateUI();
        }
        else followPictures();
      },
    });
    if (seq !== atlasLoadSeq || controller.signal.aborted) return;
    renderer.coming = atlas;
    mapRenderForced = true;
    updateUI();
  } catch (err) {
    if (seq !== atlasLoadSeq || controller.signal.aborted) return;
    failTileset(chosen, err);
  }
}

/** A pack or one of its pictures cannot be loaded. The pack before stays. */
function failTileset(name, err) {
  if (tilesetLoading && loadingTilesetName === name) {
    atlasAbortController?.abort();
    atlasAbortController = null;
    renderer.coming = null;
    tilesetLoading = false;
    loadingTilesetName = '';
  }
  tilesetError = isKorean(activeLang)
    ? `타일셋 불러오기 실패 (${name}): ${err?.message ?? err}`
    : `Tileset load failed (${name}): ${err?.message ?? err}`;
  picturesBanner = false;
  setStatusBanner(tilesetError, true);
  updateUI();
}

/** After a frame: tell what it waits for, or bring the rest of a new pack. */
function followPictures() {
  const atlas = renderer.coming ?? renderer.atlas;
  if (renderer.coming || renderer.held) {
    if (!connected) return;
    const { here, wanted } = atlas.pictures;
    const count = `${atlas.name} (${here}/${wanted})`;
    picturesBanner = true;
    setStatusBanner(isKorean(activeLang) ? `타일셋 로딩 중: ${count}` : `Loading tileset: ${count}`, false, true);
    return;
  }
  if (tilesetLoading && atlas?.name === loadingTilesetName) {
    picturesAbortController?.abort();
    picturesAbortController = atlasAbortController;
    atlasAbortController = null;
    clearHover();
    prefs.tileset = atlas.name;
    storePreferences();
    tilesetLoading = false;
    loadingTilesetName = '';
    picturesBanner = true;
    atlas.pictures?.rest();
    updateUI();
  }
  if (picturesBanner && connected) {
    picturesBanner = false;
    setStatusBanner(null);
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
  storePreferences();
  sendMessage({ type: 'language', language: activeLang });
  requestInspect(true);
  updateUI();
}

function changeGameplayKeys(bindings, id) {
  if (!helpOpen || !helpKeybindings || !canSendCommand(role)) return;
  const query = els.helpModal.querySelector('#help-filter')?.value;
  const scroll = els.helpModal.querySelector('.help-grid')?.scrollTop;
  prefs.bindings = bindings;
  storePreferences();
  updateUI();
  const filter = els.helpModal.querySelector('#help-filter');
  if (filter && query) {
    filter.value = query;
    filter.dispatchEvent(new Event('input'));
  }
  const list = els.helpModal.querySelector('.help-grid');
  if (list && scroll) list.scrollTop = scroll;
  if (id) {
    const row = Array.from(list?.querySelectorAll('button[data-binding]') ?? [])
      .find(node => node.dataset.binding === id && !node.hidden);
    (row ?? filter)?.focus();
  }
}

// BN's help is a menu of topics. A watcher and the older campaigns have only
// the overview of the keys.
function openHelpTopics() {
  const pick = canSendCommand(role) && prefs.keymap === 'bn' &&
    snapshot?.actions?.find(item => item.pick?.cmd === 'panel' && item.pick.id === 'help')?.pick;
  if (!pick) {
    toggleHelp();
    return;
  }
  menuOpen = logOpen = helpOpen = actionMenuOpen = false;
  menuView = 'pause';
  sendCommand(pick);
  updateUI();
}

function toggleHelp(keybindings = false) {
  helpOpen = !helpOpen || helpKeybindings !== keybindings;
  helpKeybindings = keybindings;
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
    menuIndex = 0;
    menuView = 'pause';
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
    actionMenuCategory = '';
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
  storePreferences();
  updateUI();
  scheduleRender();
}

function togglePanel(id) {
  prefs.hidden_panels = toggleSidebarPanel(prefs, id);
  storePreferences();
  updateUI();
  scheduleRender();
}

function cycleSidebarStyleLocal() {
  setSidebarStyle(cycleSidebarStyle(prefs.sidebar_style));
}

function setKeymapMode(next) {
  prefs.keymap = normalizeKeymapMode(next);
  syncCursorCamera();
  storePreferences();
  mapRenderForced = true;
  updateUI();
}

function toggleUtilityBar() {
  prefs.show_utility_bar = !prefs.show_utility_bar;
  storePreferences();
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
  storePreferences();
  soundPlayer.load(activeSoundpackId()).then(() => syncMusicState());
  updateUI();
}

function toggleMusic() {
  prefs.music = prefs.music === false;
  storePreferences();
  syncMusicState();
  updateUI();
}

function setVolume(raw) {
  prefs.volume = Math.max(0, Math.min(100, Number(raw) || 0));
  storePreferences();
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
    renderer.coming = null;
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
    renderer.anchor = { ...(renderer.lookView?.center ?? snapshot.scene.focus ?? snapshot.scene.player.at) };
  }
  storePreferences();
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

function currentZoomWidth() {
  return zoomPixels(renderer.atlas, prefs.zoom, prefs.zoom_steps);
}

function clearHover() {
  if (!renderer.hovered) return;
  renderer.hovered = null;
  requestInspect();
}

function zoomBy(delta, wrap = true) {
  setZoom(nextZoom(prefs.zoom, prefs.zoom_steps, delta, wrap), prefs.zoom_steps);
}

function setZoom(index, steps) {
  stopEdgeScroll();
  if (index === prefs.zoom && steps === prefs.zoom_steps) return;
  const projection = renderer.atlas?.projection ?? 'square';
  const width = currentZoomWidth();
  prefs.zoom = index;
  prefs.zoom_steps = steps;
  const focus = lookCursorFocus(snapshot, role, renderer.visiblePointer(snapshot?.scene));
  if (focus) {
    const pick = lookCommand({ cmd: 'key', key: ' ' });
    if (pick.cmd === 'look_at') sendCommand(pick);
    renderer.zoomLook(focus);
  } else {
    renderer.pan = reprojectPan(projection, renderer.pan, width, projection, currentZoomWidth());
  }
  clearHover();
  storePreferences();
  updateUI();
}

function syncCursorCamera(rejected = false) {
  const player = canSendCommand(role);
  // An extended description temporarily covers the map but belongs to LOOK.
  const looking = player && snapshot?.mode === 'panel' && snapshot.list?.id === 'look';
  const aiming = player && prefs.keymap === 'bn' && snapshot?.mode === 'aim' &&
    snapshot.overmap_mini?.kind === 'scenario';
  const nearby = player && snapshot?.mode === 'panel' && snapshot.list?.id === 'listitems';
  renderer.syncCursorCamera({
    looking, trackLook: prefs.keymap === 'bn' && (looking || nearby) && !!snapshot.scene?.window,
    focus: lookCursorFocus(snapshot, role), rejected, width: currentZoomWidth(),
    aimScene: aiming ? snapshot.scene : null, fixedCamera: prefs.fixed_camera,
  });
}

/**
 * Applies a newly received Snapshot and runs sound dedup, inspect, and stride timer.
 * @param {any} nextSnapshot
 * @param {string | null} [refusedCode=null]
 * @param {boolean} [ignored=false]
 */
function applySnapshot(nextSnapshot, refusedCode = null, ignored = false) {
  keyRepeatGuard.onSnapshot(nextSnapshot);
  chartRepliesDue = nextSnapshot?.mode === 'overmap' ? Math.max(0, chartRepliesDue - 1) : 0;
  if (pendingChartStep) {
    const sheet = nextSnapshot?.mode === 'overmap' && nextSnapshot.map_notes;
    const center = !sheet?.travel?.confirm && !sheet?.search && sheet?.center;
    const same = at => at.every((n, i) => center?.[i] === n);
    // A language refresh can repeat the old chart before the pan reply.
    if (refusedCode || ignored || !same(pendingChartStep.action.center)) {
      if (refusedCode || ignored || !same(pendingChartStep.at)) stopEdgeScroll();
      pendingChartStep = null;
    }
  }
  // A refused answer can leave the same revision open for another try.
  if (refusedCode || ignored) resetTravelDialog(els.screenModal);
  if (refusedCode || ignored || nextSnapshot?.map_notes?.travel?.serial !== pendingTravelSerial) {
    pendingTravelSerial = null;
  }
  if (localQuestion?.skill || nextSnapshot?.question || nextSnapshot?.hud?.finished) {
    localQuestion = null;
  }
  const previousOrigin = snapshot?.scene?.window?.origin;
  const nextOrigin = nextSnapshot?.scene?.window?.origin;
  if (snapshot?.scene?.zone !== nextSnapshot?.scene?.zone ||
      snapshot?.scene?.floor !== nextSnapshot?.scene?.floor ||
      previousOrigin?.[0] !== nextOrigin?.[0] || previousOrigin?.[1] !== nextOrigin?.[1] ||
      Boolean(lookCursorFocus(snapshot, role)) !== Boolean(lookCursorFocus(nextSnapshot, role)) ||
      snapshot?.mode !== nextSnapshot?.mode || snapshot?.action !== nextSnapshot?.action) {
    // A held click belongs to the map where the press began.
    stopEdgeScroll();
    resetPointers();
    renderer.hovered = null;
    inspectState = null;
    lastInspectKey = '';
  }
  const step = onFoot(snapshot) ? unanswered.next() : null;
  // The scene keeps one cell map. Ask before the new frame changes it.
  const guess = step ? renderer.walkAhead(snapshot.scene, [step]) : null;
  const guessed = guess && guess !== snapshot.scene.player.at ? mapSquare(snapshot.scene, guess) : null;
  snapshot =
    nextSnapshot && typeof nextSnapshot === 'object' && nextSnapshot.scene
      ? { ...nextSnapshot, scene: sceneReconstructor.apply(nextSnapshot.scene) }
      : nextSnapshot;
  unanswered.answered(guessed && mapSquare(snapshot?.scene) === guessed);
  syncCursorCamera(ignored || !!refusedCode);
  if (Array.isArray(snapshot?.status?.slots?.used)) {
    cachedSlotsUsed = snapshot.status.slots.used.slice(0, 4);
  }
  const modalOpen = Boolean(
    !snapshot?.map ||
      snapshot?.list ||
      snapshot?.question ||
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
  // sendCommand already consumed the previous LOOK preview. A language
  // refresh or a delayed reply must keep any newer pointer on this map.
  if (!snapshot?.map || snapshot?.question || snapshot.status?.slots?.selected != null) {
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
    playUiSound('menu_error');
  }
  // Blasts play once, like the sounds, and never for the first snapshot.
  if (soundCursor.seen !== null && snapshot?.heard?.action > soundCursor.seen) {
    renderer.startBlasts(snapshot.scene, snapshot.heard.blasts, performance.now(), calmMotion?.matches === true);
  }
  const cues = soundCursor.take(snapshot?.heard);
  playSoundCues(cues);
  requestInspect(false);
  updateUI();
}

/**
 * Handles one parsed JSON frame from the CRT WebSocket server.
 * @param {any} msg
 */
function handleServerMessage(msg) {
  if (!msg || typeof msg !== 'object') return;
  restoreRepeats(msg.snapshot, msg.type === 'welcome' ? null : snapshot);
  switch (msg.type) {
    case 'welcome': {
      unanswered.reset();
      reconnectAttempt = 0;
      connected = true;
      resetEdgeInput();
      resetPointers();
      resetTravelDialog(els.screenModal);
      pendingTravelSerial = null;
      // A fresh socket may resume the same turn, zone and cursor position.
      inspectState = null;
      lastInspectKey = '';
      localQuestion = null;
      playerConflict = false;
      helpOpen = false;
      logOpen = false;
      actionMenuOpen = false;
      actionMenuIndex = 0;
      menuOpen = false;
      pendingStopSuppress = false;
      cachedSlotsUsed = null;
      const effective = resolveEffectiveRole(requestedRole, msg.role);
      if (role !== effective) {
        role = effective;
        prefs = loadPreferences(getSafeStorage(window), role);
        showColors(prefs.colors, document.documentElement.style);
      }
      welcomed = true;
      gateway = msg.gateway === true;
      textOnly = gateway || (Array.isArray(msg.tilesets) && msg.tilesets.length === 0);
      if (textOnly) {
        // The gateway and media-free lobbies use canvas glyphs. Preserve
        // the user's local preference without requesting a sprite sheet.
        atlasAbortController?.abort();
        picturesAbortController?.abort();
        renderer.coming = null;
        renderer.atlas = null;
        tilesetLoading = false;
        tilesetError = null;
      }
      const mods = Array.isArray(msg.mods) ? msg.mods.filter((id) => typeof id === 'string') : [];
      const otherMods = mods.join() !== worldMods.join();
      worldMods = mods;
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
        storePreferences();
      }
      soundCursor.reset();
      sceneReconstructor.reset();
      renderer.resetMemory();
      mapRenderForced = true;
      activeLang = resolveInitialLanguage(prefs, msg.snapshot?.language);
      document.documentElement.lang = htmlLangTag(activeLang);
      applySnapshot(msg.snapshot, null);
      if (prefs.language !== null && msg.snapshot?.language && msg.snapshot.language !== prefs.language) {
        sendMessage({ type: 'language', language: prefs.language });
      }
      if (!textOnly && (otherMods || (renderer.atlas?.name !== preferredTileset && loadingTilesetName !== preferredTileset))) {
        loadTileset(preferredTileset, otherMods);
      } else if (!tilesetLoading) {
        setStatusBanner(null);
      }
      break;
    }
    case 'snapshot': {
      if (msg.reply === 'menu') {
        menuOpen = !menuOpen;
        if (menuOpen) {
          menuIndex = 0;
          menuView = 'pause';
          helpOpen = false;
          logOpen = false;
          actionMenuOpen = false;
        }
        applySnapshot(msg.snapshot, null);
        break;
      }
      if (msg.reply === 'quit') {
        if (roomEndpoints.roomId !== null && !gateway) {
          const exit = msg.snapshot?.goals?.exit;
          const target = exit ? (exit === 'create' ? '/#create' : '/#tutorial') : role === 'watch' || msg.snapshot?.hud?.finished ? '/#runs' : '/#load';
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
      applySnapshot(msg.snapshot, null, msg.reply === 'ignored');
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
      // Never replace a newer cursor description with a delayed hover reply.
      const focus = inspectTarget(snapshot, role, renderer.visiblePointer(snapshot?.scene));
      if (!focus || focus.x !== msg.x || focus.y !== msg.y) break;
      inspectState = {
        x: msg.x,
        y: msg.y,
        text: localizeInspectText(msg.text ?? '', activeLang),
      };
      renderSidebar(els, sidebarState(), sidebarHandlers);
      paintLookSheet();
      panelsDirty = true;
      scheduleRender(false);
      break;
    }
  }
}

/** Remove the old game from sight and keep this page disconnected. */
function endAccess(message) {
  if (accessEnded) return;
  // A guest has no account to sign in to, and loses nothing.
  if (inTutorial) message = isKorean(activeLang) ? '튜토리얼 연결이 끊겼습니다. 로비에서 이어서 할 수 있습니다.'
    : 'The tutorial was disconnected. You can go on from the lobby.';
  accessEnded = true;
  mobileController.stopRepeat();
  mobileController.update({ prefs, role, lang: activeLang, snapshot: null, framed, accessEnded: true });
  stopEdgeScroll();
  if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
  atlasAbortController?.abort();
  soundPlayer.stop();
  picturesAbortController?.abort();
  connected = false;
  const socket = ws;
  ws = null;
  socket?.close();
  snapshot = null;
  inspectState = null;
  cachedSlotsUsed = null;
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

function performLobbyNav(target = role === 'watch' ? '/#watch' : inTutorial ? '/#tutorial' : '/#load') {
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

// History navigation detaches the socket before its close handler can run.
// Keep the editor and its draft, but retire input tied to this connection.
function pauseInput() {
  mobileController.stopRepeat();
  resetEdgeInput();
  connected = false;
  welcomed = false;
  resetPointers();
  syncStrideTimer();
  // A held prompt answer is still the same physical key after reconnect.
  // Its keyup or a fresh non-repeating keydown releases the guard.
}

// A history restore must authenticate again before drawing private state.
window.addEventListener('pagehide', (event) => {
  stopEdgeScroll();
  if (event.persisted && gateway) {
    endAccess(accessEndedMessage(401, activeLang));
    return;
  }
  if (!gateway && roomEndpoints.roomId !== null) {
    pauseInput();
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
    pauseInput();
    localQuestion = null;
    sceneReconstructor.reset();
    renderer.resetMemory();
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

// Only a mouse hovering over free LOOK or the interactive chart can arm
// edge scrolling. A keyboard action or a different gesture ends it.
function stopEdgeScroll() {
  if (edgeScroll?.timer != null) window.clearTimeout(edgeScroll.timer);
  edgeScroll = null;
}

function resetEdgeInput() {
  stopEdgeScroll();
  pendingChartStep = null;
  chartRepliesDue = 0;
}

function edgeTarget(chart) {
  if (prefs.keymap !== 'bn' || prefs.edge_scroll < 0 || !connected || !welcomed || quitReceived ||
      document.hidden || document.hasFocus?.() === false || pointers.size || hasLocalOverlay() ||
      !canSendCommand(role) || snapshot?.overmap_mini?.kind !== 'scenario' || snapshot.hud?.finished || snapshot.editing) return null;
  if (chart) {
    if (snapshot.mode !== 'overmap' || pendingTravelSerial !== null ||
        chartRepliesDue > (pendingChartStep ? 1 : 0)) return null;
    return overmapScrollTarget(els.screenModal);
  }
  if (!lookCursorFocus(snapshot, role) || !renderer.lookView || renderer.lookView.pending.length) return null;
  return { viewport: els.mapCanvas };
}

function scheduleEdgeScroll() {
  const state = edgeScroll;
  if (!edgeTarget(state.chart)) return stopEdgeScroll();
  if (state.timer != null || pendingChartStep) return;
  state.timer = window.setTimeout(() => {
    if (state !== edgeScroll) return;
    state.timer = null;
    const target = edgeTarget(state.chart);
    const direction = target && edgeDirection(target.viewport.getBoundingClientRect(), state.x, state.y);
    if (!direction) return stopEdgeScroll();
    const speed = state.chart ? 2 : Math.max(1, Math.trunc(1 / zoomScale(prefs.zoom, prefs.zoom_steps)));
    const step = speed * (state.moved ? 2 : 1);
    state.moved = false;
    const dx = direction.dx * step;
    const dy = direction.dy * step;
    if (state.chart) {
      // Wait for the new chart before starting another interval. A slow
      // connection must never accumulate a queue of cursor commands.
      const command = overmapOffset(target.center, target.size, dx, dy);
      if (!command || !sendCommand(command, true)) return stopEdgeScroll();
      pendingChartStep = command;
      const travel = els.screenModal.querySelector('.om-travel');
      if (travel) travel.disabled = true;
      return;
    }
    if (!renderer.scrollLook(snapshot.scene, prefs.fixed_camera, currentZoomWidth(), dx, dy)) return stopEdgeScroll();
    scheduleRender();
    scheduleEdgeScroll();
  }, prefs.edge_scroll);
}

function moveAtEdge(ev, chart) {
  const target = ev.pointerType === 'mouse' && !ev.buttons && edgeTarget(chart);
  const { clientX: x, clientY: y } = ev;
  if (!target || (chart && !target.viewport.contains(ev.target)) ||
      !edgeDirection(target.viewport.getBoundingClientRect(), x, y)) {
    stopEdgeScroll();
    return false;
  }
  if (edgeScroll?.chart !== chart) {
    stopEdgeScroll();
    edgeScroll = { chart, moved: true };
  }
  if (edgeScroll.x !== x || edgeScroll.y !== y) edgeScroll.moved = true;
  edgeScroll.x = x;
  edgeScroll.y = y;
  scheduleEdgeScroll();
  return true;
}

document.addEventListener('visibilitychange', stopEdgeScroll);
els.screenModal.addEventListener('pointermove', ev => moveAtEdge(ev, true));
for (const event of ['pointerleave', 'pointercancel', 'pointerdown', 'lostpointercapture', 'wheel']) {
  els.screenModal.addEventListener(event, stopEdgeScroll, { passive: true });
}

// Canvas pointer interactions (hover inspect, drag-pan, click, wheel-zoom)
els.mapCanvas.addEventListener('contextmenu', (ev) => ev.preventDefault());

function resetPointers() {
  pointers.clear();
  pinchDistance = 0;
  pointerDragged = false;
}

function fingerDistance() {
  const [a, b] = pointers.values();
  return Math.hypot(a.x - b.x, a.y - b.y);
}

els.mapCanvas.addEventListener('pointerdown', (ev) => {
  stopEdgeScroll();
  if (!canUseMapPointer()) return;
  if (ev.button === 0 || ev.button === 1 || ev.button === 2) {
    pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });
    els.mapCanvas.setPointerCapture(ev.pointerId);
    if (pointers.size > 1) {
      pointerDragged = true;
      pinchDistance = fingerDistance();
      return;
    }
    pointerDragged = false;
    pointerStart = { x: ev.clientX, y: ev.clientY };
  }
});

els.mapCanvas.addEventListener('pointermove', (ev) => {
  if (!canUseMapPointer() || (renderer.lookView && moveAtEdge(ev, false))) return;
  const previous = pointers.get(ev.pointerId);
  if (previous) {
    pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });
    if (pointers.size >= 2) {
      const distance = fingerDistance();
      // Cross a perceptible distance before changing a discrete zoom step.
      if (Math.abs(distance - pinchDistance) >= Math.max(12, pinchDistance * 0.25)) {
        zoomBy(distance - pinchDistance, false);
        pinchDistance = distance;
      }
      return;
    }
    // Once dragging, apply only the latest pointer delta to the current
    // pan. A wheel event or zoom key may have changed its scale mid-drag.
    const start = pointerDragged ? previous : pointerStart;
    if (pointerDragged || Math.hypot(ev.clientX - start.x, ev.clientY - start.y) > 5) {
      pointerDragged = true;
      clearHover();
      renderer.pan = [
        renderer.pan[0] + Math.round(ev.clientX) - Math.round(start.x),
        renderer.pan[1] + Math.round(ev.clientY) - Math.round(start.y),
      ];
      scheduleRender();
      return;
    }
  }
  // A mouse may preview a square without dragging the camera. Touch
  // contacts and captured buttons commit only through pointerup.
  if (previous || ev.pointerType === 'touch') return;
  const picked = renderer.pickClient(ev.clientX, ev.clientY, snapshot?.scene);
  const changed =
    picked?.x !== renderer.hovered?.x || picked?.y !== renderer.hovered?.y;
  if (changed) {
    renderer.hovered = picked;
    const target = lookCursorFocus(snapshot, role, picked);
    if (target && (target.x !== inspectState?.x || target.y !== inspectState?.y)) els.lookOverlay.hidden = true;
    requestInspect(false);
    scheduleRender();
  }
});

function releasePointer(ev) {
  stopEdgeScroll();
  if (!pointers.delete(ev.pointerId)) return false;
  if (pointers.size) {
    pointerDragged = true;
    if (pointers.size >= 2) pinchDistance = fingerDistance();
    return false;
  }
  const clicked = !pointerDragged;
  resetPointers();
  return clicked;
}
els.mapCanvas.addEventListener('pointercancel', releasePointer);
els.mapCanvas.addEventListener('lostpointercapture', releasePointer);
els.mapCanvas.addEventListener('pointerup', (ev) => {
  if (!releasePointer(ev) || !canUseMapPointer()) return;
  if (ev.button !== 0 && ev.button !== 2) return;
  const picked = renderer.pickClient(ev.clientX, ev.clientY, snapshot.scene);
  if (!picked) return;
  // A mouse previews the square on hover, so SELECT finishes free LOOK.
  // Touch still needs a tap to put the cursor on a square before using e.
  if (ev.pointerType === 'mouse' && ev.button === 0 && prefs.keymap === 'bn' && lookCursorFocus(snapshot, role)) {
    sendCommand({ cmd: 'press', key: 'esc' });
    return;
  }
  const command = mapClickCommand(snapshot, picked, ev, prefs.keymap);
  if (command) sendCommand(command);
});

els.mapCanvas.addEventListener('pointerleave', () => {
  stopEdgeScroll();
  // Keep the last LOOK square available to the action buttons beside the map.
  if (lookCursorFocus(snapshot, role)) return;
  if (renderer.hovered) {
    renderer.hovered = null;
    requestInspect(false);
    scheduleRender();
  }
});

els.mapCanvas.addEventListener(
  'wheel',
  (ev) => {
    stopEdgeScroll();
    if (!canUseMapPointer()) return;
    ev.preventDefault();
    const target = targetWheelCommand(ev, snapshot, { role, keymap: prefs.keymap });
    if (target) sendCommand(target);
    else if (ev.deltaY) zoomBy(-ev.deltaY, false);
  },
  { passive: false },
);

els.listModal.addEventListener('wheel', (ev) => {
  if (hasLocalOverlay() || ev.target?.closest?.('.list-detail, .passage-box, .edit-input')) return;
  const selection = menuWheelCommand(ev, snapshot, { role, keymap: prefs.keymap });
  if (selection) {
    ev.preventDefault();
    sendCommand(selection);
  }
}, { passive: false });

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
  stopEdgeScroll();
  resetPointers();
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

// Treat the keys displayed on the current menu as local bindings. In
// particular, moving across a disabled save or loading row never runs it.
function menuNavigation(items, current, key) {
  const indices = items.flatMap((item, index) => item.disabled ? [] : [index]);
  if (!indices.length) return null;
  const i = Math.max(0, indices.indexOf(current));
  switch (key) {
    case 'ArrowDown': case 'j': return indices[(i + 1) % indices.length];
    case 'ArrowUp': case 'k': return indices[(i + indices.length - 1) % indices.length];
    case 'PageDown': return indices[Math.min(i + 10, indices.length - 1)];
    case 'PageUp': return indices[Math.max(i - 10, 0)];
    case 'Home': return indices[0];
    case 'End': return indices.at(-1);
    default: return null;
  }
}

function handleMenuKey(ev, key = ev.key) {
  if (key === 'Escape' || (menuView === 'pause' && key === 'ArrowLeft')) {
    ev.preventDefault();
    closeTopLocalOverlay();
    return;
  }
  if (menuView === 'sidebar') {
    if (key === 'F1' || ev.ctrlKey || ev.altKey || ev.metaKey) return;
    ev.preventDefault();
    const moved = moveSidebarCursor(sidebarCursor, key);
    if (moved) sidebarCursor = moved;
    else if (['q', 'Q', ' '].includes(key)) return void closeTopLocalOverlay();
    else if (key === 'Tab' && sidebarCursor.column === 0) return togglePanel(SIDEBAR_PANELS[sidebarCursor.row][0]);
    else if (key === 'Enter' && sidebarCursor.column === 1) return setSidebarStyle(SIDEBAR_STYLES[sidebarCursor.row]);
    updateUI();
    return;
  }
  if (menuView === 'options') {
    if (moveOption(els.menuModal, key)) ev.preventDefault();
    else if (key === 'Tab') {
      ev.preventDefault();
      const step = ev.shiftKey ? -1 : 1;
      optionsTab = OPTION_TABS[(OPTION_TABS.indexOf(optionsTab) + step + OPTION_TABS.length) % OPTION_TABS.length];
      updateUI();
    }
    return;
  }
  if (!lastMenuState || !lastMenuHandlers) return;
  const items = buildPauseMenuItems(lastMenuState, lastMenuHandlers);
  const next = menuNavigation(items, menuIndex, key);
  if (next != null) {
    ev.preventDefault();
    menuIndex = next;
    playUiSound('menu_move');
    updateUI();
    return;
  }
  if (key === 'S' && canSendCommand(role)) {
    ev.preventDefault();
    dispatchLocalAction('confirm_save_quit');
    return;
  }
  if (key === 'F1' || key === '0') {
    ev.preventDefault();
    if (key === '0') openHelpTopics();
    else toggleHelp();
    return;
  }
  const index = ['Enter', ' ', 'ArrowRight'].includes(key) ? menuIndex : items.findIndex(item => item.key === key);
  const chosen = items[index];
  if (!chosen || chosen.disabled) return;
  ev.preventDefault();
  // A right arrow enters a submenu. Never use it to save or end a game.
  if (key === 'ArrowRight' && !chosen.submenu) return;
  menuIndex = index;
  chosen.run?.();
}

function actionMenuItems() {
  return buildActionMenuItems(snapshot, activeLang, actionMenuCategory, prefs.keymap, prefs.bindings);
}

function backFromActionMenu() {
  if (actionMenuCategory) {
    const parent = actionMenuCategory;
    actionMenuCategory = '';
    actionMenuIndex = Math.max(0, actionMenuItems().findIndex(item => item.category === parent));
  } else {
    actionMenuOpen = false;
  }
  updateUI();
}

function pickActionMenuItem(item) {
  if (!actionMenuOpen || !item || !canSendCommand(role)) return;
  if (item.back) {
    backFromActionMenu();
  } else if (item.category) {
    actionMenuCategory = item.category;
    actionMenuIndex = 0;
    updateUI();
  } else {
    actionMenuOpen = false;
    if (item.local) dispatchLocalAction(item.local);
    else if (item.pick) sendCommand(item.pick);
    updateUI();
  }
}

function handleActionMenuKey(ev, key = ev.key) {
  if (key === 'Escape' || key === 'ArrowLeft') {
    ev.preventDefault();
    backFromActionMenu();
    return;
  }
  if (key === '?' || key === 'F1') {
    ev.preventDefault();
    toggleHelp(key === '?' && prefs.keymap === 'bn' && snapshot?.overmap_mini?.kind === 'scenario');
    return;
  }
  const items = actionMenuItems();
  // Home is BN's diary binding when the Info category is open.
  const label = key === ' ' ? 'Space' : key === 'Tab' && ev.shiftKey ? 'Shift+Tab' : key;
  const shortcut = items.find(item => item.key === label);
  const next = shortcut ? null : menuNavigation(items, actionMenuIndex, key);
  if (next != null) {
    ev.preventDefault();
    actionMenuIndex = next;
    playUiSound('menu_move');
    updateUI();
    return;
  }
  const chosen = shortcut ?? (['Enter', ' ', '.', 'ArrowRight'].includes(key) ? items[actionMenuIndex] : null);
  if (!chosen) return;
  ev.preventDefault();
  if (key !== 'ArrowRight' || chosen.category) pickActionMenuItem(chosen);
}

// Both forms of quitting end the session immediately. Confirm locally so
// cancelling cannot write a slot or answer a server-side question.
function askQuit(cmd) {
  if (!canSendCommand(role) || !connected || localQuestion || !snapshot || snapshot.question ||
      snapshot.hud?.finished || snapshot.status?.slots?.selected != null) return;
  const ko = isKorean(activeLang);
  helpOpen = logOpen = menuOpen = actionMenuOpen = false;
  menuView = 'pause';
  const save = cmd === 'save_quit';
  askLocalQuestion(
    save ? (ko ? '저장 후 종료' : 'Save and quit') : (ko ? '게임 종료' : 'Quit game'),
    save ? (ko ? '진행 상황을 저장하고 게임을 종료할까요?' : 'Save your progress and quit the game?')
      : (ko ? '현재 게임을 종료할까요?' : 'Quit the current game?'),
    { exit: cmd },
  );
}

// The cost can change when the selected row changes. Only the frame that
// supplied this offer may authorize the purchase, even across a reconnect.
function askSkillPurchase(sheet) {
  if (!canSendCommand(role) || !connected || localQuestion || snapshot?.character_sheet !== sheet ||
      snapshot.question || snapshot.hud?.finished || !sheet.can_train ||
      sheet.page !== 1 || !sheet.skill_prompt?.question || !sheet.skills?.[sheet.offset]) return;
  askLocalQuestion(sheet.skills[sheet.offset].name, sheet.skill_prompt.question, { skill: sheet });
}

function askLocalQuestion(title, detail, { skill, exit }) {
  const ko = isKorean(activeLang);
  localQuestion = {
    skill, exit,
    question: {
      title,
      detail,
      answers: [
        { key: 'Y', label: ko ? '예' : 'Yes', pick: { cmd: 'answer', yes: true } },
        { key: 'N', label: ko ? '아니요' : 'No', pick: { cmd: 'answer', yes: false } },
      ],
      hint: ko ? 'Esc 취소' : 'Esc Cancel',
    },
  };
  updateUI();
}

function answerLocalQuestion(command) {
  if (!localQuestion || command.cmd !== 'answer') return;
  const { skill, exit } = localQuestion;
  localQuestion = null;
  if (command.yes === true) {
    if (exit) sendCommand({ cmd: exit });
    else if (skill && skill === snapshot?.character_sheet) sendCommand({ cmd: 'key', key: 'y' });
  }
  updateUI();
}

function dispatchLocalAction(action) {
  if (action.startsWith('vehicle_')) {
    moveVehicleView(els.listModal, action);
    return;
  }
  if (action.startsWith('aim_')) {
    if (!canSendCommand(role) || !renderer.aimView) return;
    renderer.moveAimView(action, snapshot.scene);
    clearHover();
    mapRenderForced = true;
    updateUI();
    return;
  }
  if (action === 'text_up' || action === 'text_down') {
    turnTextPage(els.screenModal, action === 'text_down');
    return;
  }
  if (action === 'pickup_up' || action === 'pickup_down') {
    const detail = els.screenModal.querySelector('.pickup-detail');
    if (detail) detail.scrollTop += detail.clientHeight * (action === 'pickup_up' ? -1 : 1);
    return;
  }
  if (action === 'info_up' || action === 'info_down') {
    const info = els.screenModal.querySelector('.is-details .inventory-detail');
    if (info) info.scrollTop += action === 'info_up' ? -48 : 48;
    return;
  }
  if (action === 'compared_up' || action === 'compared_down') {
    for (const box of els.screenModal.querySelectorAll('.compared-item')) {
      box.scrollTop += action === 'compared_up' ? -16 : 16;
    }
    return;
  }
  if (action.startsWith('note_')) {
    if (canSendCommand(role)) openMapNote(els.screenModal, action.slice(5));
    return;
  }
  if (action.startsWith('power_')) {
    if (!canSendCommand(role) || !snapshot?.powers) return;
    const steps = powerKey(els.screenModal, snapshot.powers, action.slice(6), powerLetters());
    if (steps) steps.forEach(step => sendCommand(step));
    else updateUI();
    return;
  }
  if (action.startsWith('rules_')) {
    if (!canSendCommand(role) || !snapshot?.list) return;
    const pick = ruleColumnKey(els.listModal, snapshot.list, action.slice(6));
    if (pick) sendCommand(pick);
    else updateUI();
    return;
  }
  if (action.startsWith('sheet_')) {
    moveCharacterFocus(els.screenModal, action);
    return;
  }
  switch (action) {
    case 'toggle_keybindings':
      toggleHelp(true);
      break;
    case 'open_help':
      openHelpTopics();
      break;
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
    case 'confirm_save_quit':
      askQuit('save_quit');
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
    case 'sidebar_options':
      menuOpen = true;
      menuView = 'sidebar';
      sidebarCursor = { column: 0, row: 0 };
      updateUI();
      break;
    case 'toggle_minimap':
      showMinimap = !showMinimap;
      renderSidebar(els, sidebarState(), sidebarHandlers);
      panelsDirty = true;
      scheduleRender(false);
      break;
    case 'zoom_in':
      zoomBy(1);
      break;
    case 'zoom_out':
      zoomBy(-1);
      break;
    case 'pan_left':
    case 'pan_right':
    case 'pan_up':
    case 'pan_down':
      renderer.panCamera(action, currentZoomWidth());
      scheduleRender();
      break;
    case 'center_camera':
      centerCamera();
      break;
    case 'noop':
      break;
  }
}

// UILIST uses the same navigation with NumLock on and off. A top-row
// digit is still a menu shortcut, so only translate the physical keypad.
function overlayKey(ev) {
  switch (ev.code) {
    case 'Numpad8': return 'ArrowUp';
    case 'Numpad2': return 'ArrowDown';
    case 'Numpad4': return 'ArrowLeft';
    case 'Numpad6': return 'ArrowRight';
  }
  return prefs.keymap === 'bn' ? resolveGameplayKey(ev) : ev.key;
}

function handleReadingKey(ev, key) {
  if (['Escape', 'q', 'Q', ' '].includes(key)) {
    ev.preventDefault();
    closeTopLocalOverlay();
  } else if (key === '/' && helpOpen && helpKeybindings) {
    ev.preventDefault();
    els.helpModal.querySelector('#help-filter')?.focus();
  } else if (logOpen && ['/', 'r', 'R'].includes(key)) {
    ev.preventDefault();
    const filter = els.logModal.querySelector('#log-filter');
    if (key === '/') {
      filter?.focus();
    } else if (filter?.value) {
      filter.value = '';
      filter.dispatchEvent(new Event('input'));
    }
  } else if (key === 'F1' || (prefs.keymap === 'bn' && (key === '?' || key === '0'))) {
    ev.preventDefault();
    toggleHelp(key === '?' && snapshot?.overmap_mini?.kind === 'scenario');
  } else if (prefs.keymap === 'bn' && key === 'P') {
    ev.preventDefault();
    toggleLog();
  } else {
    const list = helpOpen
      ? els.helpModal.querySelector('.help-grid')
      : els.logModal.querySelector('.log-modal-list');
    if (!list) return;
    const page = list.clientHeight;
    switch (key) {
      case 'ArrowUp': case 'k': list.scrollTop -= 32; break;
      case 'ArrowDown': case 'j': list.scrollTop += 32; break;
      case 'PageUp': list.scrollTop -= page; break;
      case 'PageDown': list.scrollTop += page; break;
      case 'Home': list.scrollTop = 0; break;
      case 'End': list.scrollTop = list.scrollHeight; break;
      default: return;
    }
    ev.preventDefault();
  }
}

// A local overlay owns the keyboard for both players and watchers. In
// particular, a help or message window cannot pass commands to the map.
function handleOverlayKey(ev) {
  if (ev.altKey || ev.metaKey) return;
  let key = overlayKey(ev);
  if (!key) return;
  // Only a visible shortcut in the active category may claim a browser
  // chord. In particular Ctrl+P outside the Perks menu still prints.
  if (ev.ctrlKey) {
    if (!actionMenuOpen || ev.shiftKey || !/^[pm]$/i.test(key)) return;
    key = 'Ctrl+' + key.toUpperCase();
    if (!actionMenuItems().some(item => item.key === key)) return;
  }
  if (ev.repeat && !['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'j', 'k'].includes(key)) {
    ev.preventDefault();
    return;
  }
  if (ev.target instanceof HTMLButtonElement && (key === 'Enter' || key === ' ')) {
    const dialog = helpOpen ? els.helpModal : logOpen ? els.logModal : menuOpen ? els.menuModal : els.actionMenuModal;
    if (dialog.contains(ev.target)) return;
    ev.preventDefault();
  }
  if (helpOpen || logOpen) handleReadingKey(ev, key);
  else if (menuOpen) handleMenuKey(ev, key);
  else if (actionMenuOpen) handleActionMenuKey(ev, key);
}

// A desktop key at the end of the current recipe filter updates the list
// immediately. Leave composition, clipboard shortcuts and drafts to the input.
function liveRecipeKey(event) {
  const field = event.target;
  if (!snapshot?.editing || !snapshot.recipes || field !== els.screenModal.querySelector('.recipe-search') ||
      window.matchMedia?.('(pointer: coarse)').matches) return false;
  if (field.dataset.composing || event.isComposing || event.keyCode === 229 ||
      event.ctrlKey || event.altKey || event.metaKey) return false;
  return field.value === snapshot.recipes.filter && field.selectionStart === field.value.length &&
    (event.key === 'Backspace' || /^[ -~]$/.test(event.key));
}

function updateMobilePrefs(patch) {
  if (!patch || typeof patch !== 'object') return;
  if ('mobile_controls' in patch) {
    if (patch.mobile_controls === 'on' || patch.mobile_controls === 'off') {
      prefs.mobile_controls = patch.mobile_controls;
    } else {
      delete prefs.mobile_controls;
    }
  }
  if ('mobile_dock' in patch) {
    if (patch.mobile_dock === 'left') prefs.mobile_dock = 'left';
    else delete prefs.mobile_dock;
  }
  if ('mobile_minimized' in patch) {
    if (patch.mobile_minimized === true) prefs.mobile_minimized = true;
    else delete prefs.mobile_minimized;
  }
  storePreferences();
  updateUI();
  scheduleRender();
}

/**
 * Feeds virtual touch-pad, quick-action, and virtual-keyboard keys through
 * the exact same dispatch path as physical `keydown` events.
 * @param {{ key: string, code?: string, location?: number, ctrlKey?: boolean, altKey?: boolean, metaKey?: boolean, shiftKey?: boolean, repeat?: boolean }} spec
 */
function dispatchVirtualKey(spec) {
  if (!spec || typeof spec.key !== 'string' || !spec.key) return;
  const synthetic = {
    key: spec.key,
    code: spec.code ?? '',
    location: spec.location ?? 0,
    ctrlKey: Boolean(spec.ctrlKey),
    altKey: Boolean(spec.altKey),
    metaKey: Boolean(spec.metaKey),
    shiftKey: Boolean(spec.shiftKey),
    repeat: Boolean(spec.repeat),
    isComposing: false,
    defaultPrevented: false,
    target: document.body,
    preventDefault() {
      this.defaultPrevented = true;
    },
  };
  handleKeyCommand(synthetic);
}

// Keyboard handling with strict Snapshot.question repeat suppression.
function handleKeyCommand(ev) {
  stopEdgeScroll();
  if (framed || accessEnded || ev.defaultPrevented) return;
  // While Apply awaits a reply, all controls are disabled and the browser
  // can deliver the next key to the page instead of the quantity dialog.
  if (snapshot?.inventory?.pickup && els.screenModal.querySelector('.pickup-amount')?.open) return;

  const player = canSendCommand(role);
  const prompt = localQuestion ?? snapshot;
  if (player && prompt?.question) {
    ev.preventDefault();
    if (keyRepeatGuard.shouldIgnore(ev, prompt)) return;
    const mapped = translateDomKey(ev, prompt, { keymap: prefs.keymap });
    if (mapped?.kind === 'command') {
      if (localQuestion) answerLocalQuestion(mapped.command);
      else sendCommand(mapped.command);
    }
    return;
  }

  if (player && helpOpen && helpKeybindings && captureBindingKey(els.helpModal, ev)) {
    ev.preventDefault();
    return;
  }
  // The windows of this page change the language like the map does.
  if (ev.key === 'F2' && hasLocalOverlay() && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
    ev.preventDefault();
    if (!ev.repeat) toggleLanguage();
    return;
  }
  const target = ev.target;
  const inInput =
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement ||
    (target instanceof HTMLElement && target.isContentEditable);
  if (inInput && ((menuOpen && els.menuModal.contains(target)) ||
      (helpOpen && els.helpModal.contains(target)))) {
    if (ev.key === 'Escape' && !ev.isComposing && !ev.repeat) {
      ev.preventDefault();
      closeTopLocalOverlay();
    } else if (menuOpen && menuView === 'options' && !ev.altKey && !ev.ctrlKey && !ev.metaKey &&
        (ev.key === 'Tab' || ev.key.startsWith('Arrow'))) {
      // The value of the chosen row has the focus, but the window owns these keys.
      handleMenuKey(ev);
    }
    return;
  }
  if (inInput && logOpen && els.logModal.contains(target)) {
    // The filter works while typing. These keys give the list the keyboard.
    if (['Enter', 'Escape'].includes(ev.key) && !ev.isComposing) {
      ev.preventDefault();
      target.blur();
    }
    return;
  }
  if (hasLocalOverlay()) {
    handleOverlayKey(ev);
    return;
  }
  if (inInput && !liveRecipeKey(ev)) return;

  // Watchers use local shortcuts only. Preserve normal browser shortcuts.
  if (!player) {
    const action = resolveWatcherKeyAction(ev, snapshot, prefs.keymap);
    if (!action) return;
    ev.preventDefault();
    if (action === 'escape') {
      menuOpen = true;
      menuView = 'pause';
      menuIndex = 0;
      updateUI();
    } else {
      dispatchLocalAction(action);
    }
    return;
  }

  if (target instanceof HTMLButtonElement && (ev.key === 'Enter' || ev.key === ' ')) {
    if (!snapshot?.list?.npc_confirmation || !els.listModal.contains(target)) return;
    // Tab focus must not let the browser click Yes while No is selected.
    ev.preventDefault();
    if (ev.key === ' ') return;
  }
  if (keyRepeatGuard.shouldIgnore(ev, snapshot, { allowImePhysical: prefs.keymap === 'bn', bindings: prefs.bindings })) return;

  // Cancel a slot selection or an active walk before opening a menu.
  if (ev.key === 'Escape' && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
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
    bindings: prefs.bindings,
    shiftAimView: renderer.aimView?.mode === 'shift',
    projection: renderer.atlas?.projection ?? 'square',
    onStairsDown: detectStairUnderPlayer(snapshot?.scene, 'down'),
    onStairsUp: detectStairUnderPlayer(snapshot?.scene, 'up'),
    powers: snapshot?.powers && powerInput(els.screenModal, snapshot.powers, powerLetters()),
  });
  if (!mapped) return;

  // In particular, / and apostrophe must not open Firefox Quick Find.
  ev.preventDefault();
  if (mapped.kind === 'local') dispatchLocalAction(mapped.action);
  // A held key must not pile up steps on a slow connection.
  else if (!ev.repeat || unanswered.count < MAX_UNANSWERED_REPEATS) {
    if (sendCommand(mapped.command)) optimisticMoveSelection(ev, mapped.command);
  }
}

window.addEventListener('keydown', handleKeyCommand);

window.addEventListener('resize', () => {
  stopEdgeScroll();
  mobileController.update({
    prefs,
    role,
    lang: activeLang,
    snapshot,
    localOverlayOpen: hasLocalOverlay(),
    localQuestion,
    framed,
    accessEnded,
  });
  scheduleRender();
  // Switching to taller touch rows can push the current choice below the list.
  const menu = actionMenuOpen ? els.actionMenuModal : menuOpen && menuView === 'pause' ? els.menuModal : null;
  const selected = menu?.querySelector('button[aria-current="true"]') ??
    els.listModal?.querySelector(':scope[data-nearby="true"] .list-row.selected, .vehicle-mount.selected') ??
    (!els.screenModal?.hidden ? els.screenModal?.querySelector('.cs-box.cs-focused [aria-current="true"]') : null);
  selected?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  // Each crafting strip scrolls independently when a phone rotates.
  if (snapshot?.mode === 'crafting' && !els.screenModal.hidden) {
    for (const tab of els.screenModal.querySelectorAll('.recipe-tabs [aria-pressed="true"]')) {
      tab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }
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
      showNewestMessage(els);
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
