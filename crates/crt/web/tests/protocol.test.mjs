import assert from 'node:assert/strict';
import test from 'node:test';

import { isSafeSoundpackId, resolveSoundEffect } from '../audio.js';

import {
  BN_COLORS,
  buildClientMessage,
  canSendCommand,
  classifyNeed,
  cleanObjectiveLine,
  cycleSidebarStyle,
  DEFAULT_HEALTHY_KCAL,
  DEFAULT_KEYMAP_MODE,
  DEFAULT_SIDEBAR_STYLE,
  DEFAULT_TILESET,
  DEFAULT_ZOOM_INDEX,
  detectStairUnderPlayer,
  edgeDirection,
  overmapOffset,
  formatHudNeed,
  formatShortcut,
  htmlLangTag,
  isKorean,
  isRedundantVitalsNotice,
  isTuiKeybindLine,
  isTuiModalFooterLine,
  KEYMAP_MODES,
  KeyRepeatGuard,
  loadPreferences,
  LOCALES,
  localizeInspectText,
  normalizeKeymapMode,
  normalizeLocale,
  normalizeServerLocales,
  normalizeSidebarStyle,
  parseRole,
  plainLine,
  prepareScreenModal,
  redactApproxClockSpans,
  redactApproxClockText,
  refusalText,
  resolveInitialLanguage,
  resolvePhysicalKey,
  resolveWatcherKeyAction,
  sanitizePreferences,
  savePreferences,
  SceneReconstructor,
  SIDEBAR_STYLES,
  SoundCursor,
  translateDomKey,
  utf8ByteLength,
  showColors,
  xtermColor,
  nextZoom,
  zoomPixels,
} from '../protocol.js';
import {
  asciiColorForTerrain,
  belowHaze,
  bresenhamLine,
  buildRenderLayers,
  directionArrow,
  ITEM_LOOKS_LIKE,
  MapRenderer,
  OPEN_AIR_TERRAINS,
  reprojectPan,
  resolveMemoryGlyphFallback,
  TERRAIN_LOOKS_LIKE,
  Viewport,
} from '../renderer.js';

test('key-to-Command mapping translates physical keys and client shortcuts', () => {
  const mapSnap = { map: true, mode: 'move', editing: false, question: null };

  assert.deepEqual(translateDomKey({ key: 'ArrowUp' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'up' },
  });
  assert.deepEqual(translateDomKey({ key: 'ArrowDown' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'down' },
  });
  assert.deepEqual(translateDomKey({ key: 'ArrowLeft' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'left' },
  });
  assert.deepEqual(translateDomKey({ key: 'ArrowRight' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'right' },
  });
  assert.deepEqual(translateDomKey({ key: 'Enter' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'enter' },
  });
  assert.deepEqual(translateDomKey({ key: 'Escape' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'esc' },
  });
  assert.deepEqual(translateDomKey({ key: 'Backspace' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'backspace' },
  });
  assert.deepEqual(translateDomKey({ key: 'PageUp' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'page_up' },
  });
  assert.deepEqual(translateDomKey({ key: 'PageDown' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'page_down' },
  });
  assert.deepEqual(translateDomKey({ key: 'End' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: 'end' },
  });
  assert.deepEqual(translateDomKey({ key: 'w' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: { char: 'w' } },
  });
  assert.deepEqual(translateDomKey({ key: 'r' }, mapSnap), {
    kind: 'command',
    command: { cmd: 'press', key: { char: 'r' } },
  });

  // Client-only function keys & Home recenter on map (but not inside list panel).
  assert.deepEqual(translateDomKey({ key: 'F2' }, mapSnap), { kind: 'local', action: 'toggle_language' });
  assert.deepEqual(translateDomKey({ key: 'F5' }, mapSnap), { kind: 'local', action: 'toggle_camera' });
  assert.deepEqual(translateDomKey({ key: 'F6' }, mapSnap), { kind: 'local', action: 'cycle_tileset' });
  assert.deepEqual(translateDomKey({ key: 'Home' }, mapSnap), { kind: 'local', action: 'center_camera' });
  assert.deepEqual(translateDomKey({ key: 'Home' }, { map: false, mode: 'panel', editing: false }), {
    kind: 'command',
    command: { cmd: 'press', key: 'home' },
  });

  // Modified keys and IME composition do not send stray commands.
  assert.equal(translateDomKey({ key: 'r', ctrlKey: true }, mapSnap), null);
  assert.equal(translateDomKey({ key: 'a', isComposing: true }, mapSnap), null);
  assert.equal(translateDomKey({ key: 'Shift' }, mapSnap), null);
});

test('Snapshot.question suppresses event.repeat and maps Y vs everything else', () => {
  const qSnap = {
    map: true,
    mode: 'move',
    question: { id: 'restart', title: 'Restart?', detail: '', answers: [], hint: '' },
  };

  // Held key repeats MUST send nothing!
  for (const key of ['y', 'Y', 'n', 'Enter', 'Escape', 'r', ' ']) {
    assert.equal(translateDomKey({ key, repeat: true }, qSnap), null, `repeat ${key}`);
  }

  // Bare modifiers are ignored so Shift+Y works.
  for (const mod of ['Shift', 'Control', 'Alt', 'Meta', 'CapsLock']) {
    assert.equal(translateDomKey({ key: mod, repeat: false }, qSnap), null, mod);
  }

  // Fresh Y / y confirms restart.
  assert.deepEqual(translateDomKey({ key: 'y', repeat: false }, qSnap), {
    kind: 'command',
    command: { cmd: 'answer', yes: true },
  });
  assert.deepEqual(translateDomKey({ key: 'Y', shiftKey: true, repeat: false }, qSnap), {
    kind: 'command',
    command: { cmd: 'answer', yes: true },
  });

  // Ctrl+Y, N, Esc, Enter, and any other key cancel.
  assert.deepEqual(translateDomKey({ key: 'y', ctrlKey: true, repeat: false }, qSnap), {
    kind: 'command',
    command: { cmd: 'answer', yes: false },
  });
  for (const key of ['n', 'Escape', 'Enter', 'x']) {
    assert.deepEqual(translateDomKey({ key, repeat: false }, qSnap), {
      kind: 'command',
      command: { cmd: 'answer', yes: false },
    });
  }
});

// What: the arrows and Enter reach the server at a question with a chosen
// answer. Why: BN's query_yn moves between Yes and No, and only the server
// knows the choice. How: translate keys with and without a choice.
test('a question with a chosen answer takes the arrows and Enter', () => {
  const asked = chosen => ({ map: false, mode: 'carried', question: { id: 'meal', title: '', detail: '', answers: [], hint: '', chosen } });
  const pressed = key => ({ kind: 'command', command: { cmd: 'press', key } });
  for (const chosen of [0, 1]) {
    assert.deepEqual(translateDomKey({ key: 'ArrowLeft' }, asked(chosen)), pressed('left'));
    assert.deepEqual(translateDomKey({ key: 'ArrowRight' }, asked(chosen)), pressed('right'));
    assert.deepEqual(translateDomKey({ key: '4', code: 'Numpad4' }, asked(chosen)), pressed('left'));
    assert.deepEqual(translateDomKey({ key: 'Enter' }, asked(chosen)), pressed('enter'));
    assert.deepEqual(translateDomKey({ key: 'Escape' }, asked(chosen)).command, { cmd: 'answer', yes: false });
    assert.equal(translateDomKey({ key: 'ArrowLeft', repeat: true }, asked(chosen)), null);
  }
  assert.deepEqual(translateDomKey({ key: 'ArrowLeft' }, asked(undefined)).command, { cmd: 'answer', yes: false });
});

test('KeyRepeatGuard suppresses held-key repeats after Snapshot.question closes', () => {
  const guard = new KeyRepeatGuard();
  const qSnap = {
    map: true,
    mode: 'move',
    question: { id: 'restart', title: 'Restart?', detail: '', answers: [], hint: '' },
  };
  const liveSnap = { map: true, mode: 'move', question: null };

  // Held ArrowRight cancels question, then repeats must remain ignored after question clears.
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: false }, qSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: true }, qSnap), true);
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: true }, liveSnap), true);

  // Releasing ArrowRight allows subsequent movement + held repeat.
  guard.onKeyUp({ key: 'ArrowRight', code: 'ArrowRight' });
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: false }, liveSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: true }, liveSnap), false);

  // Non-movement keys (r, p, q, y) never repeat outside questions; Shift+Y keeps code tracking.
  assert.equal(guard.shouldIgnore({ key: 'r', code: 'KeyR', repeat: false }, liveSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'r', code: 'KeyR', repeat: true }, liveSnap), true);
  assert.equal(guard.shouldIgnore({ key: 'Shift', code: 'ShiftLeft', repeat: false }, qSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'Y', code: 'KeyY', repeat: false }, qSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'y', code: 'KeyY', repeat: true }, liveSnap), true);
  guard.reset();
  assert.equal(guard.shouldIgnore({ key: 'ArrowLeft', code: 'ArrowLeft', repeat: true }, liveSnap), false);
});

test('watcher read-only role guard blocks all command messages', () => {
  assert.equal(parseRole('?role=watch'), 'watch');
  assert.equal(parseRole('?role=player'), 'player');
  assert.equal(parseRole(''), 'player');
  assert.equal(parseRole('?foo=bar'), 'player');

  assert.equal(canSendCommand('player'), true);
  assert.equal(canSendCommand('watch'), false);

  const cmdMsg = { type: 'command', command: { cmd: 'press', key: 'up' } };
  assert.deepEqual(buildClientMessage('player', cmdMsg), cmdMsg);
  assert.equal(buildClientMessage('watch', cmdMsg), null);

  // Read-only inspect and per-connection language remain allowed for watchers.
  const inspectMsg = { type: 'inspect', x: 5, y: 7 };
  const langMsg = { type: 'language', language: 'en' };
  assert.deepEqual(buildClientMessage('watch', inspectMsg), inspectMsg);
  assert.deepEqual(buildClientMessage('watch', langMsg), langMsg);
});

test('SoundCursor skips first snapshot, repeated action, and older action', () => {
  const cursor = new SoundCursor();
  const shot = { action: 7, sounds: [{ id: 'fire_gun', variant: 'default', volume: 95 }] };

  // First snapshot plays nothing even if it carries sounds.
  assert.deepEqual(cursor.take(shot), []);
  // Equal action (language switch, save, paging) plays nothing.
  assert.deepEqual(cursor.take(shot), []);
  // Older action (loading older save) plays nothing.
  assert.deepEqual(cursor.take({ action: 5, sounds: shot.sounds }), []);
  // Strictly newer action plays once.
  const next = { action: 8, sounds: shot.sounds };
  assert.deepEqual(cursor.take(next), shot.sounds);
  assert.deepEqual(cursor.take(next), []);
  // Action jump with empty sounds advances cursor without throwing.
  assert.deepEqual(cursor.take({ action: 10 }), []);
  assert.deepEqual(cursor.take({ action: 10, sounds: shot.sounds }), []);
});

test('localStorage preferences default to MSX++UnDeadPeopleEdition and sanitize bad values', () => {
  const map = new Map();
  const storage = {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, v),
  };

  const defaults = loadPreferences(storage);
  assert.equal(defaults.tileset, DEFAULT_TILESET);
  assert.equal(defaults.zoom, DEFAULT_ZOOM_INDEX);
  assert.equal(defaults.fixed_camera, false);
  assert.equal(defaults.language, null);
  assert.equal(defaults.volume, 50);
  assert.equal(defaults.soundpack, null);
  assert.equal(defaults.music, true);
  assert.equal(defaults.sidebar_style, DEFAULT_SIDEBAR_STYLE);
  assert.equal(defaults.keymap, DEFAULT_KEYMAP_MODE);
  assert.equal(defaults.show_utility_bar, false);
  assert.equal(resolveInitialLanguage(defaults, 'en'), 'en');
  assert.equal(resolveInitialLanguage(defaults, 'ko'), 'ko');
  assert.equal(resolveInitialLanguage(defaults, undefined), 'ko');

  savePreferences(storage, {
    tileset: 'HitButton_iso',
    zoom: 6,
    zoom_steps: 2,
    edge_scroll: 100,
    auto_select_target: false,
    fixed_camera: true,
    language: 'en',
    volume: 80,
    soundpack: null,
    music: true,
    sidebar_style: 'compact',
    keymap: 'crt',
    show_utility_bar: true,
  });
  assert.deepEqual(loadPreferences(storage), {
    tileset: 'HitButton_iso',
    zoom: 6,
    zoom_steps: 2,
    edge_scroll: 100,
    auto_select_target: false,
    fixed_camera: true,
    language: 'en',
    volume: 80,
    soundpack: null,
    music: true,
    sidebar_style: 'compact',
    keymap: 'crt',
    show_utility_bar: true,
  });
  assert.equal(resolveInitialLanguage(loadPreferences(storage), 'ko'), 'en');

  const clean = sanitizePreferences({
    tileset: '../evil',
    zoom: 99,
    fixed_camera: 'yes',
    language: 'xx',
    volume: 250,
    soundpack: '../evil',
    music: 'yes',
    sidebar_style: 'bogus',
    keymap: 'vim',
    show_utility_bar: 'yes',
  });
  assert.deepEqual(clean, {
    tileset: DEFAULT_TILESET,
    zoom: DEFAULT_ZOOM_INDEX,
    zoom_steps: 1,
    edge_scroll: 30,
    auto_select_target: true,
    fixed_camera: false,
    language: null,
    volume: 100,
    soundpack: null,
    music: true,
    sidebar_style: DEFAULT_SIDEBAR_STYLE,
    keymap: DEFAULT_KEYMAP_MODE,
    show_utility_bar: false,
  });
});

/// The active rectangle is the CSS viewport. A clipped chart or monitor
/// scale must not turn a point outside it into an edge command.
test('the outer one percent scrolls in screen coordinates and clamps short chart rows', () => {
  const bounds = { left: 11, top: 23, width: 800, height: 300 };
  const at = (x, y) => edgeDirection(bounds, 11 + x, 23 + y);
  assert.deepEqual(at(8, 3), { dx: -1, dy: -1 });
  assert.deepEqual(at(792, 297), { dx: 1, dy: 1 });
  assert.deepEqual(at(793, 70), { dx: 1, dy: 0 });
  for (const [x, y] of [[9, 4], [791, 296], [800, 0], [-1, 299], [0, 300], [0, -1]]) assert.equal(at(x, y), null);
  assert.deepEqual(overmapOffset([-9, 6, -2], [15, 7], -4, 4).at, [-13, 9, -2]);
  assert.equal(overmapOffset([2147483647, 6, -2], [31, 15], 2, 0), null);
  assert.equal(overmapOffset([0, 0, -2], [30, 15], 2, 0), null);
});

/// Old profiles and malformed values use the normal 30 ms interval. Check
/// the disabled choice and both ends of the speed selector separately.
test('edge scrolling accepts only intervals from BN options', () => {
  for (const edge_scroll of [-1, 100, 30, 10]) {
    assert.equal(sanitizePreferences({ edge_scroll }).edge_scroll, edge_scroll);
  }
  for (const edge_scroll of [undefined, null, 0, -2, 1, 20, 1000, '10']) {
    assert.equal(sanitizePreferences({ edge_scroll }).edge_scroll, 30);
  }
});

test('BN zoom wraps by keyboard, clamps on the wheel and migrates old saved defaults', () => {
  const saved = zoom => loadPreferences({ getItem: () => JSON.stringify({ zoom, language: 'en' }) });
  assert.equal(saved(4).zoom, 2);
  assert.equal(saved(6).zoom, 3);
  assert.equal(saved(0).zoom, 1);
  assert.equal(saved(4).language, 'en');
  assert.deepEqual([0, 1, 2, 3, 4].map(i => zoomPixels(null, i)), [8, 16, 32, 64, 128]);
  assert.deepEqual([0, 1, 2, 3, 4, 5, 6, 7, 8].map(i => zoomPixels(null, i, 2)),
    [8, 11, 16, 22, 32, 45, 64, 90, 128]);
  for (let count = 1; count <= 7; count++) {
    let index = 0;
    const last = 4 * count;
    for (let i = 0; i <= last; i++) {
      assert.equal(index, i);
      index = nextZoom(index, count, 1);
      assert.equal(nextZoom(index, count, -1), i);
    }
    assert.equal(index, 0);
    assert.equal(nextZoom(last, count, 1, false), last);
    assert.equal(nextZoom(0, count, -1, false), 0);
  }
  for (const zoom_steps of [-1, 0, null, 2.5, 8, 999, '2']) {
    assert.equal(sanitizePreferences({ zoom_steps }).zoom_steps, 1);
  }
});

test('Viewport square and isometric projection round-trip picking matches projection.rs', () => {
  const rect = { x: 0, y: 0, w: 924, h: 600 };
  const focus = { x: 16, y: 35 };

  for (const zoom of [8, 11, 16, 22, 32, 45, 64, 90, 128]) {
    for (const projection of ['square', 'isometric']) {
      const view = new Viewport({
        projection,
        focus,
        width: zoom,
        rect,
        pan: [13, -8],
        motion: [-11, 4],
        fixed: false,
      });
      for (const [dx, dy] of [
        [0, 0],
        [1, 0],
        [-1, 0],
        [0, 1],
        [0, -1],
        [1, 1],
        [-1, -1],
      ]) {
        const p = { x: focus.x + dx, y: focus.y + dy };
        const sq = view.square(p);
        const cx = sq.x + Math.trunc(sq.w / 2);
        const cy = sq.y + Math.trunc(sq.h / 2);
        assert.deepEqual(view.pick(cx, cy), p);
      }
    }
  }

  // Isometric basis orientation: east goes up-right, south goes down-right.
  const iso = new Viewport({
    projection: 'isometric',
    focus: { x: 0, y: 0 },
    width: 48,
    rect,
  });
  const cx = Math.trunc(rect.w / 2);
  const cy = Math.trunc(rect.h / 2);
  assert.deepEqual(iso.pick(cx + 24, cy - 12), { x: 1, y: 0 });
  assert.deepEqual(iso.pick(cx + 24, cy + 12), { x: 0, y: 1 });
  assert.deepEqual(iso.pick(cx + 24, cy), { x: 1, y: 1 });
  assert.deepEqual(iso.pick(cx - 24, cy), { x: 0, y: 0 });
  assert.equal(iso.pick(cx - 25, cy), null);
  assert.equal(directionArrow('north', 'square'), '↑');
  assert.equal(directionArrow('north', 'isometric'), '↖');
  assert.deepEqual(reprojectPan('square', [48, 0], 48, 'isometric', 48), [24, -12]);
});

/// What: a colour from the color manager replaces another one in the text, on a
/// canvas too, and only known colours are kept. Why: a value from the storage
/// of the browser must not reach a style sheet. How: clean a mixed record,
/// show it on a recorded style, then take it back.
test('the color manager replaces one colour of the game by another', () => {
  const colors = { dgray: 'gray', red: 'red', blue: 'url(x)', nope: 'white', lblue: 'lcyan' };
  assert.deepEqual(sanitizePreferences({ colors }).colors, { dgray: 'gray', lblue: 'lcyan' });
  assert(!('colors' in sanitizePreferences({ colors: { red: 'red' } })));
  const set = new Map();
  const style = { setProperty: (id, value) => set.set(id, value), removeProperty: id => set.delete(id) };
  showColors({ dgray: 'gray' }, style);
  assert.deepEqual([...set], [['--bn-dgray', '#969696']]);
  assert.deepEqual([xtermColor(8), xtermColor(7)], ['#969696', '#969696']);
  showColors(undefined, style);
  assert.equal(set.size, 0);
  assert.equal(xtermColor(8), '#636363');
});

test('xtermColor, text helpers, and refusal messages work cleanly', () => {
  assert.equal(xtermColor(0), '#000000');
  assert.equal(xtermColor(15), '#ffffff');
  assert.equal(xtermColor(196), '#ff0000');
  assert.equal(xtermColor(232), '#080808');
  assert.equal(xtermColor(255), '#eeeeee');
  assert.equal(xtermColor(256), null);
  assert.equal(plainLine([{ text: 'CAT' }, { text: 'ACLYSM' }]), 'CATACLYSM');
  assert.equal(formatShortcut('\u0008'), '←');
  assert.equal(formatShortcut('e'), 'E');
  // BN pours all on the ground with g and a part of it with G.
  const pours = [{ key: 'e' }, { key: 'g' }, { key: 'G' }];
  assert.deepEqual(pours.map(({ key }) => formatShortcut(key, pours)), ['E', 'g', 'G']);
  assert.equal(utf8ByteLength('한글'), 6);
  assert.equal(utf8ByteLength('abc'), 3);
  assert.match(refusalText('unreachable', 'en'), /No known route/);
  assert.match(refusalText('unreachable', 'ko'), /경로/);
});

test('Snapshot.lesson closes only on Enter/Space/Esc and suppresses repeats', () => {
  const lessonSnap = {
    map: true,
    mode: 'move',
    question: null,
    lesson: { title: 'Tutorial', text: 'Welcome!', hint: 'Enter: Close' },
  };
  const liveSnap = { map: true, mode: 'move', question: null, lesson: null };
  const guard = new KeyRepeatGuard();

  for (const key of ['Enter', ' ', 'Escape']) {
    assert.deepEqual(translateDomKey({ key, repeat: false }, lessonSnap), {
      kind: 'command',
      command: { cmd: 'back' },
    });
    assert.equal(translateDomKey({ key, repeat: true }, lessonSnap), null);
  }
  for (const key of ['ArrowRight', 'w', 'r', 'q', 'F5']) {
    assert.equal(translateDomKey({ key, repeat: false }, lessonSnap), null);
  }
  assert.equal(guard.shouldIgnore({ key: ' ', code: 'Space', repeat: false }, lessonSnap), false);
  assert.equal(guard.shouldIgnore({ key: ' ', code: 'Space', repeat: true }, liveSnap), true);
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: false }, lessonSnap), false);
  assert.equal(guard.shouldIgnore({ key: 'ArrowRight', code: 'ArrowRight', repeat: true }, liveSnap), true);
});

test('scene.below renders after ground with furniture, contents, actors, and depth shade', () => {
  const rect = { x: 0, y: 0, w: 400, h: 400 };
  const pos = { x: 5, y: 5 };
  const key = (pos.y << 16) | pos.x;
  const below = {
    at: pos,
    depth: 2,
    terrain: { id: 0, glyph: '.' },
    furniture: { id: 1, glyph: 'h' },
    vehicle: { facing: 'north', part: 2, glyph: 'V', color: 7, seed: 0 },
    item: 3,
    more_items: true,
    body: { at: pos, id: 4, rises: true },
    npc: { at: pos, seed: 7, hostile: true },
    monster: { at: pos, id: 5, glyph: 'Z', burning: true },
  };
  const scene = {
    zone: 'valley',
    floor: 1,
    width: 10,
    height: 10,
    ids: ['t_floor', 'f_chair', 'frame', 'rock', 'mon_zombie', 'mon_zombie'],
    cells: [{ seen: 'shown', at: pos, terrain: { id: 0, glyph: ' ' }, furniture: { id: 1, glyph: '+' } }],
    below: [below],
    bodies: [],
    npcs: [],
    monsters: [],
    player: { at: { x: 5, y: 6 }, female: false, worn: [], wielded: null },
  };
  const cellMap = new Map([[key, scene.cells[0]]]);
  const belowMap = new Map([[key, below]]);

  // Verify ground -> below -> objects order in both square and isometric projections.
  for (const projection of ['square', 'isometric']) {
    const view = new Viewport({ projection, focus: pos, width: 48, rect });
    const { layers } = buildRenderLayers(scene, [pos], view, [0, 0], () => true, cellMap, belowMap);
    const cellKinds = layers.filter((l) => l.pos.x === pos.x && l.pos.y === pos.y).map((l) => l.kind);
    assert.deepEqual(cellKinds, ['ground', 'below', 'objects'], projection);
  }

  // Verify drawBelow renders terrain, furniture, vehicle, item, body, npc, monster, and depth shade.
  const fills = [];
  const texts = [];
  const fakeCtx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    font: '',
    textAlign: '',
    textBaseline: '',
    fillRect(x, y, w, h) {
      fills.push({ style: this.fillStyle, x, y, w, h });
    },
    strokeRect() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    fill() {
      fills.push({ style: this.fillStyle });
    },
    stroke() {},
    fillText(text) {
      texts.push(text);
    },
  };
  const fakeCanvas = { getContext: () => fakeCtx };
  const renderer = new MapRenderer(fakeCanvas);
  renderer.drawBelow(scene, below, { x: 0, y: 0, w: 48, h: 48 });

  assert.ok(texts.includes('.'), 'below terrain glyph');
  assert.ok(texts.includes('h'), 'below furniture glyph (no seen gate)');
  assert.ok(texts.includes('V'), 'below vehicle');
  assert.ok(texts.includes('*'), 'below item');
  assert.ok(texts.includes('%'), 'below body');
  assert.ok(texts.includes('@'), 'below npc');
  assert.ok(texts.includes('Z'), 'below monster');
  assert.ok(texts.includes('▲'), 'below burning monster flame');

  // BN hazes each sprite, 24 for a floor and once more for the first.
  assert.equal(belowHaze(1), 48 / 255);
  assert.equal(belowHaze(2), 72 / 255);
  assert.equal(belowHaze(9), 192 / 255);
});

test('BUG-02 style.css enforces [hidden] and orders .dialog-card-wide after .dialog-card', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const url = await import('node:url');
  const cssPath = path.join(path.dirname(url.fileURLToPath(import.meta.url)), '../style.css');
  const css = fs.readFileSync(cssPath, 'utf8');
  assert.match(css, /\[hidden\]\s*\{\s*display:\s*none\s*!important;\s*\}/);
  const cardIdx = css.indexOf('.dialog-card {');
  const wideIdx = css.indexOf('.dialog-card-wide {');
  assert.ok(cardIdx >= 0 && wideIdx > cardIdx, '.dialog-card-wide must follow .dialog-card');
});

test('BUG-07 memorySprites preserves dimmed tileset sprites for out-of-FOV cells', () => {
  const drawn = [];
  const fills = [];
  const texts = [];
  const fakeCtx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    font: '',
    textAlign: '',
    textBaseline: '',
    fillRect(x, y, w, h) {
      fills.push({ style: this.fillStyle, x, y, w, h });
    },
    beginPath() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    fill() {
      fills.push({ style: this.fillStyle });
    },
    stroke() {},
    fillText(t) {
      texts.push(t);
    },
  };
  const renderer = new MapRenderer({ getContext: () => fakeCtx });
  renderer.atlas = {
    projection: 'square',
    connected: () => true,
    draw(_ctx, id, _dst, _seed, mask) {
      drawn.push({ id, mask });
      return true;
    },
    drawGlyph() {
      return false;
    },
  };

  const pos = { x: 3, y: 4 };
  const shownScene = {
    zone: 'valley',
    floor: 0,
    ids: ['t_floor', 'f_chair'],
    cells: [
      {
        seen: 'shown',
        at: pos,
        terrain: { id: 0, glyph: '.', links: 5 },
        furniture: { id: 1, glyph: 'h', links: 0 },
      },
    ],
  };
  renderer.rememberShownCells(shownScene, 1);

  // Even after scene.ids changes completely, cached string id names draw cleanly.
  const memScene = { zone: 'valley', floor: 0, ids: ['mon_zombie'], cells: [] };
  const memCell = { seen: 'memory', at: pos, glyph: 'h' };
  const memEntry = renderer.zoneMemory('valley', 0).get((pos.y << 16) | pos.x);
  renderer.drawGround(memScene, memCell, pos, { x: 0, y: 0, w: 48, h: 48 }, memEntry, false);

  assert.deepEqual(drawn, [
    { id: 't_floor', mask: 5 },
    { id: 'f_chair', mask: 0 },
  ]);
  // BN colors the sprites themselves. No veil lies over the square.
  assert.deepEqual(fills, []);
  assert.equal(texts.length, 0);

  // Action reset clears memory cache (e.g. restart / older save load).
  renderer.rememberShownCells({ zone: 'valley', floor: 0, ids: [], cells: [] }, 0);
  assert.equal(renderer.zoneMemory('valley', 0).size, 0);
});

test('BUG-08, BUG-16, and BUG-24 clean TUI legends, open-air void/labels, and approx_clock', () => {
  assert.equal(isTuiKeybindLine('[,] 주변 0 [;] @ 투척 + 제작 | 거점 _ 이동'), true);
  assert.equal(isTuiKeybindLine('[,] Nearby 0 [;] @ throw + craft | site _ move'), true);
  assert.equal(isTuiKeybindLine('@ 전술·무술 @C 시체 0 변이·생체공학'), true);
  assert.equal(isTuiKeybindLine('@ tactics @C corpses 0 mutations / CBMs'), true);
  assert.equal(isTuiKeybindLine('[,] Pick up battery'), true);
  assert.equal(isTuiKeybindLine('P save R restart Q quit'), true);
  assert.equal(isTuiKeybindLine('Spotted ledge 8,15'), false);
  assert.equal(isTuiKeybindLine('함정 발견 낭떠러지 8,15'), false);
  assert.equal(isTuiKeybindLine('Moved 0.91 s'), false);
  assert.equal(isTuiKeybindLine('이동 0.91 s'), false);
  assert.equal(isTuiKeybindLine('You hit the zombie for 12 damage.'), false);

  assert.equal(
    cleanObjectiveLine('Tutorial                                                           Walking  [!] Run'),
    'Tutorial Walking',
  );
  assert.equal(
    cleanObjectiveLine('도시 (1,0) Z+4 water_tower 걷기 [!] 달리기'),
    '도시 (1,0) Z+4 water_tower 걷기',
  );

  // BUG-16 open air skips opaque black sprite and translates Korean inspect tokens.
  assert.equal(OPEN_AIR_TERRAINS.has('t_open_air'), true);
  assert.equal(OPEN_AIR_TERRAINS.has('t_open_air_rooved'), true);
  let drewSprite = false;
  const fills = [];
  const fakeCtx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    fillRect() {
      fills.push(this.fillStyle);
    },
    beginPath() {},
    moveTo() {},
    lineTo() {},
    stroke() {},
  };
  const r = new MapRenderer({ getContext: () => fakeCtx });
  r.atlas = {
    projection: 'square',
    connected: () => false,
    draw() {
      drewSprite = true;
      return true;
    },
  };
  r.drawGround(
    { ids: ['t_open_air'] },
    { seen: 'shown', at: { x: 1, y: 1 }, terrain: { id: 0, glyph: ' ' } },
    { x: 1, y: 1 },
    { x: 0, y: 0, w: 48, h: 48 },
    null,
    true,
  );
  assert.equal(drewSprite, false);
  assert.equal(fills[0], '#0d1926');
  assert.equal(localizeInspectText('낭떠러지 / open air', 'ko'), '낭떠러지 / 허공');
  assert.equal(localizeInspectText('walkway', 'ko'), '보도');
  assert.equal(localizeInspectText('ledge / open air', 'en'), 'ledge / open air');

  // BUG-24 redacts exact elapsed seconds when approx_clock is active (incl. split spans).
  assert.equal(redactApproxClockText('Vitals 100%  Kills 0  Elapsed 6.37s', true), 'Vitals 100%  Kills 0');
  assert.equal(redactApproxClockText('급소 100%  처치 0  경과 6.37s', true), '급소 100%  처치 0');
  assert.equal(redactApproxClockText('Vitals 100%  Kills 0  Elapsed 6.37s', false), 'Vitals 100%  Kills 0  Elapsed 6.37s');
  assert.deepEqual(
    redactApproxClockSpans(
      [
        { text: 'Vitals 100%  ', fg: 114 },
        { text: 'Elapsed ', fg: 244 },
        { text: '6.37s', fg: 209 },
      ],
      true,
    ),
    [{ text: 'Vitals 100%', fg: 114 }],
  );
});

test('LPB-15 memory glyph fallback renders dimmed sprites without ASCII boxes for uncached FoW', () => {
  const knownIds = new Set(['t_wall', 't_floor', 't_grass', 'f_rack', 't_door_c', 't_tree_young', 't_tree']);
  const treeOnlyIds = new Set(['t_tree']);
  const msxAtlas = { name: 'MSX++UnDeadPeopleEdition', has: (id) => knownIds.has(id) };
  const treeOnlyAtlas = { name: 'MSX++UnDeadPeopleEdition', has: (id) => treeOnlyIds.has(id) };
  const asciiAtlas = { name: 'ASCIITileset', has: (id) => knownIds.has(id) };

  const pos = { x: 4, y: 5 };
  const cellMap = new Map([
    [((pos.y - 1) << 16) | pos.x, { seen: 'memory', at: { x: 4, y: 4 }, glyph: '#' }],
    [(pos.y << 16) | (pos.x + 1), { seen: 'shown', at: { x: 5, y: 5 }, terrain: { id: 0, glyph: '#' } }],
  ]);
  const scene = { ids: ['t_wall'] };

  // Wall box-drawing glyphs resolve to t_wall with N(1)|E(2)=3 links computed strictly from known neighbors.
  const wall = resolveMemoryGlyphFallback('├', cellMap, scene, pos, msxAtlas);
  assert.deepEqual(wall, { terrain: { name: 't_wall', links: 3, glyph: '├' }, furniture: null });

  // Shelf `{` resolves to t_floor + f_rack; `.` -> t_floor; `,` -> t_grass; `1` -> t_tree_young (fallback t_tree).
  assert.deepEqual(resolveMemoryGlyphFallback('{', cellMap, scene, pos, msxAtlas), {
    terrain: { name: 't_floor', links: 0, glyph: '{' },
    furniture: { name: 'f_rack', links: 0, glyph: '{' },
  });
  assert.equal(resolveMemoryGlyphFallback('.', cellMap, scene, pos, msxAtlas).terrain.name, 't_floor');
  assert.equal(resolveMemoryGlyphFallback(',', cellMap, scene, pos, msxAtlas).terrain.name, 't_grass');
  assert.deepEqual(resolveMemoryGlyphFallback('1', cellMap, scene, pos, msxAtlas), {
    terrain: { name: 't_tree_young', links: 0, glyph: '1' },
    furniture: null,
  });
  assert.deepEqual(resolveMemoryGlyphFallback('1', cellMap, scene, pos, treeOnlyAtlas), {
    terrain: { name: 't_tree', links: 0, glyph: '1' },
    furniture: null,
  });

  // ASCIITileset intentionally stays on ASCII glyphs.
  assert.equal(resolveMemoryGlyphFallback('{', cellMap, scene, pos, asciiAtlas), null);
  assert.equal(resolveMemoryGlyphFallback('1', cellMap, scene, pos, asciiAtlas), null);

  // Drawing an uncached memory tile (e.g. loaded save or late watcher) draws sprites, zero ASCII text.
  const drawn = [];
  const fills = [];
  const texts = [];
  const fakeCtx = {
    fillStyle: '',
    fillRect() {
      fills.push(this.fillStyle);
    },
    fillText(t) {
      texts.push(t);
    },
  };
  const renderer = new MapRenderer({ getContext: () => fakeCtx });
  renderer.atlas = {
    name: 'MSX++UnDeadPeopleEdition',
    projection: 'square',
    has: (id) => knownIds.has(id),
    connected: (id) => id === 't_wall',
    draw(_ctx, id, _dst, _seed, mask) {
      drawn.push({ id, mask });
      return true;
    },
  };
  renderer.drawGround(
    scene,
    { seen: 'memory', at: pos, glyph: '{' },
    pos,
    { x: 0, y: 0, w: 48, h: 48 },
    null,
    false,
    cellMap,
  );
  renderer.drawGround(
    scene,
    { seen: 'memory', at: { x: 6, y: 7 }, glyph: '1' },
    { x: 6, y: 7 },
    { x: 0, y: 0, w: 48, h: 48 },
    null,
    false,
    cellMap,
  );
  assert.deepEqual(drawn, [
    { id: 't_floor', mask: 0 },
    { id: 'f_rack', mask: 0 },
    { id: 't_tree_young', mask: 0 },
  ]);
  assert.deepEqual(fills, []);
  assert.equal(texts.length, 0);
});

test('LUX-03 & LUX-04 widen tileset select and align hunger thresholds with view/needs.rs', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const url = await import('node:url');
  const cssPath = path.join(path.dirname(url.fileURLToPath(import.meta.url)), '../style.css');
  const css = fs.readFileSync(cssPath, 'utf8');
  assert.match(css, /\.control-select\s*\{[^}]*min-width:\s*214px;[^}]*max-width:\s*248px;/s);
  assert.match(css, /\.need-item\.need-warn\b/);
  assert.match(css, /\.need-item\.need-danger\b/);

  // Baseline healthy_kcal = 17,500: Hungry when stored < 70% (deficit > 5250),
  // Starving when stored < 50% (deficit > 8750), matching view/needs.rs:73-76.
  assert.equal(DEFAULT_HEALTHY_KCAL, 17500);
  assert.equal(classifyNeed('hunger', 100, 'en').level, 'ok');
  assert.equal(classifyNeed('hunger', 1393, 'en').level, 'ok');
  assert.equal(classifyNeed('hunger', 5250, 'en').level, 'ok');
  assert.equal(classifyNeed('hunger', 5251, 'en').level, 'warn');
  assert.equal(classifyNeed('hunger', 6759, 'en').level, 'warn');
  assert.equal(classifyNeed('hunger', 6759, 'en').status, 'Hungry');
  assert.equal(classifyNeed('hunger', 6759, 'en').text, 'Hunger 6759');
  assert.equal(classifyNeed('hunger', 6759, 'ko').text, '허기 6759');
  assert.equal(classifyNeed('hunger', 6759, 'ko').status, '배고픔');
  assert.equal(classifyNeed('hunger', 8750, 'en').level, 'warn');
  assert.equal(classifyNeed('hunger', 8751, 'en').level, 'danger');
  assert.equal(classifyNeed('hunger', 8751, 'en').status, 'Starving');
  assert.equal(classifyNeed('hunger', 12979, 'en').level, 'danger');
  assert.equal(classifyNeed('hunger', 12979, 'ko').status, '굶주림');

  // Custom healthy_kcal (e.g. +30% calorie reserve mutation = 22,750) scales exact boundaries.
  assert.equal(classifyNeed('hunger', 6825, 'en', 22750).level, 'ok');
  assert.equal(classifyNeed('hunger', 6826, 'en', 22750).level, 'warn');
  assert.equal(classifyNeed('hunger', 11375, 'en', 22750).level, 'warn');
  assert.equal(classifyNeed('hunger', 11376, 'en', 22750).level, 'danger');
  assert.equal(classifyNeed('hunger', 6759, 'en', null).level, 'warn');

  assert.equal(classifyNeed('thirst', 0, 'en').level, 'ok');
  assert.equal(classifyNeed('thirst', 150, 'en').level, 'warn');
  assert.equal(classifyNeed('thirst', 250, 'en').level, 'danger');

  assert.equal(classifyNeed('fatigue', 150, 'en').level, 'ok');
  assert.equal(classifyNeed('fatigue', 200, 'en').level, 'warn');
  assert.equal(classifyNeed('fatigue', 400, 'en').level, 'danger');
});

test('prepareScreenModal strips raw CATACLYSM/Seed headers, vitals notice, and TUI save/quit footers', () => {
  assert.equal(isRedundantVitalsNotice('  Vitals 100%  Kills 0  Elapsed 14.40s'), true);
  assert.equal(isRedundantVitalsNotice('  생명력 100%  처치 0  경과 14.40s'), true);
  assert.equal(isRedundantVitalsNotice('  급소 100%  처치 0  경과 14.40s'), true);
  assert.equal(isRedundantVitalsNotice('You cannot do that now.'), false);
  assert.equal(isTuiModalFooterLine('  Esc cancel   P save   R restart   Q quit'), true);
  assert.equal(isTuiModalFooterLine('  P save   R restart   Q quit'), true);
  assert.equal(isTuiModalFooterLine('  Esc 취소   P 저장   R 재시작   Q 종료'), true);
  assert.equal(isTuiModalFooterLine('  Esc 취소   P 저장   R 다시시작   Q 종료'), true);
  assert.equal(isTuiModalFooterLine('  Enter / . drop   D direction   E equip'), false);

  const powersSnap = {
    mode: 'powers',
    screen: {
      cols: 84,
      rows: 24,
      title: [{ text: ' CATACLYSM  RUSTY TWILIGHT  Spring 16 17:00:14  Seed 42' }],
      objective: [{ text: '  Dusk Valley  (0,0)  Z+0   Walking' }],
      notice: [{ text: '  Vitals 100%  Kills 0  Elapsed 14.40s' }],
      body: [
        { line: [{ text: '  POWERS / Mutations   PAUSED', fg: 215 }], selected: false },
        { line: [{ text: '  > 1  BIOLUM1  A ability', fg: 81 }], selected: true, pick: { cmd: 'scroll', rows: 0 } },
        { line: [{ text: '  P save   R restart   Q quit' }], selected: false },
        { line: [{ text: '   ' }], selected: false },
      ],
    },
  };
  const prep = prepareScreenModal(powersSnap, 'en');
  assert.equal(plainLine(prep.titleSpans).trim(), 'POWERS / Mutations   PAUSED');
  assert.equal(prep.noticeSpans, null);
  assert.equal(prep.rows.length, 1);
  assert.equal(prep.rows[0].selected, true);

  // Real notice lines (e.g. refusal/feedback) and Lua start menu titles are preserved.
  const refusalSnap = {
    mode: 'carried',
    screen: {
      title: [{ text: ' CATACLYSM  RUSTY TWILIGHT  Seed 42' }],
      notice: [{ text: 'You cannot drop that.' }],
      body: [{ line: [{ text: '  > #1  Bat' }], selected: true, pick: { cmd: 'scroll', rows: 0 } }],
    },
  };
  const prepRef = prepareScreenModal(refusalSnap, 'en');
  assert.equal(plainLine(prepRef.titleSpans), 'CARRIED');
  assert.equal(plainLine(prepRef.noticeSpans), 'You cannot drop that.');
  assert.equal(prepRef.rows.length, 1);

  const luaStartSnap = {
    mode: 'move',
    screen: {
      title: [{ text: 'Choose Starting Mod Option' }],
      body: [{ line: [{ text: '  1  Option A' }], selected: false, pick: { cmd: 'key', key: '1' } }],
    },
  };
  const prepLua = prepareScreenModal(luaStartSnap, 'en');
  assert.equal(plainLine(prepLua.titleSpans), 'Choose Starting Mod Option');
  assert.equal(prepLua.rows.length, 1);
});

test('SceneReconstructor merges incremental deltas, ids_append, removals, and zone resets identically', () => {
  const recon = new SceneReconstructor();
  const baseScene = {
    zone: 'valley',
    floor: 0,
    width: 10,
    height: 10,
    ids: ['t_grass', 't_floor', 'f_chair'],
    cells: [
      { seen: 'memory', at: { x: 0, y: 0 }, glyph: ',' },
      { seen: 'shown', at: { x: 1, y: 0 }, terrain: { id: 0, glyph: '.' } },
      { seen: 'shown', at: { x: 2, y: 1 }, terrain: { id: 1, glyph: '.' }, furniture: { id: 2, glyph: 'h' } },
    ],
    bodies: [],
    npcs: [],
    monsters: [],
    player: { at: { x: 1, y: 0 }, female: false, worn: [], wielded: null },
    marks: [],
    guided: 0,
  };

  const full = recon.apply(baseScene);
  assert.equal(full.isFull, true);
  assert.deepEqual(full.ids, ['t_grass', 't_floor', 'f_chair']);
  assert.equal(full.cellMap.size, 3);
  assert.equal(full.cells.length, 3);

  const renderer = new MapRenderer({ getContext: () => ({}) });
  renderer.rememberShownCells(full, 1);
  assert.equal(renderer.zoneMemory('valley', 0).size, 2);

  // Delta appends a new id, transitions (2,1) to compact memory tuple, adds (3,1) shown, and removes (0,0).
  const delta1 = recon.apply({
    delta: true,
    zone: 'valley',
    floor: 0,
    width: 10,
    height: 10,
    ids_append: ['t_tree_young'],
    cells: [{ seen: 'shown', at: { x: 3, y: 1 }, terrain: { id: 3, glyph: '1' } }],
    mem: [[2, 1, 'h']],
    removed: [[0, 0]],
    bodies: [],
    npcs: [],
    monsters: [],
    player: { at: { x: 2, y: 0 }, female: false, worn: [], wielded: null },
    marks: [],
    guided: 0,
  });

  assert.equal(delta1.isFull, false);
  assert.equal('delta' in delta1, false);
  assert.equal('mem' in delta1, false);
  assert.deepEqual(delta1.ids, ['t_grass', 't_floor', 'f_chair', 't_tree_young']);
  assert.equal(delta1.cellMap.size, 3);
  assert.equal(delta1.cellMap.has(0), false);
  assert.equal(delta1.cellMap.get(1).seen, 'shown');
  assert.equal(delta1.cellMap.get((1 << 16) | 2).seen, 'memory');
  assert.equal(delta1.cellMap.get((1 << 16) | 3).terrain.id, 3);
  assert.deepEqual(
    delta1.cells.map((c) => [c.at.x, c.at.y, c.seen]),
    [
      [1, 0, 'shown'],
      [2, 1, 'memory'],
      [3, 1, 'shown'],
    ],
  );

  // Renderer records newly shown (3,1) and preserves cached memory sprite for (2,1).
  renderer.rememberShownCells(delta1, 2);
  assert.equal(renderer.zoneMemory('valley', 0).get((1 << 16) | 3).terrain.name, 't_tree_young');
  assert.equal(renderer.zoneMemory('valley', 0).get((1 << 16) | 2).furniture.name, 'f_chair');

  // Same-zone full reset (e.g. restart where action did not drop) prunes unseen sprites.
  const resetFull = recon.apply({
    zone: 'valley',
    floor: 0,
    width: 10,
    height: 10,
    ids: ['t_grass'],
    cells: [{ seen: 'shown', at: { x: 1, y: 0 }, terrain: { id: 0, glyph: '.' } }],
    bodies: [],
    npcs: [],
    monsters: [],
    player: { at: { x: 1, y: 0 }, female: false, worn: [], wielded: null },
    marks: [],
    guided: 0,
  });
  renderer.rememberShownCells(resetFull, 3);
  assert.equal(renderer.zoneMemory('valley', 0).size, 1);
  assert.equal(renderer.zoneMemory('valley', 0).has((1 << 16) | 3), false);

  // Zone/floor change replaces ids and cellMap cleanly.
  const nextZone = recon.apply({
    zone: 'shelter',
    floor: -1,
    width: 24,
    height: 24,
    ids: ['t_floor'],
    cells: [{ seen: 'shown', at: { x: 5, y: 5 }, terrain: { id: 0, glyph: '.' } }],
    bodies: [],
    npcs: [],
    monsters: [],
    player: { at: { x: 5, y: 5 }, female: false, worn: [], wielded: null },
    marks: [],
    guided: 0,
  });
  assert.equal(nextZone.isFull, true);
  assert.deepEqual(nextZone.ids, ['t_floor']);
  assert.equal(nextZone.cellMap.size, 1);
  assert.equal(nextZone.cellMap.has((5 << 16) | 5), true);
});

test('13-locale support, BCP-47 tags, Korean prose keep-all, and R 재시작 footer parity', async () => {
  assert.equal(LOCALES.length, 13);
  assert.equal(normalizeLocale('ko'), 'ko');
  assert.equal(normalizeLocale('ko_KR'), 'ko');
  assert.equal(normalizeLocale('en'), 'en');
  assert.equal(normalizeLocale('en_US'), 'en');
  assert.equal(normalizeLocale('ja_JP'), 'ja_JP');
  assert.equal(normalizeLocale('ja'), 'ja_JP');
  assert.equal(normalizeLocale('fr_FR'), 'fr_FR');
  assert.equal(normalizeLocale('zh_CN'), 'zh_CN');
  assert.equal(normalizeLocale('zh'), null); // ambiguous between zh_CN and zh_TW
  assert.equal(normalizeLocale('es'), null); // ambiguous between es_AR and es_ES
  assert.equal(normalizeLocale('xx_NOPE'), null);

  assert.equal(isKorean('ko'), true);
  assert.equal(isKorean('ko_KR'), true);
  assert.equal(isKorean('en'), false);
  assert.equal(isKorean('ja_JP'), false);

  assert.equal(htmlLangTag('ko'), 'ko');
  assert.equal(htmlLangTag('en'), 'en');
  assert.equal(htmlLangTag('ja_JP'), 'ja');
  assert.equal(htmlLangTag('zh_CN'), 'zh-CN');
  assert.equal(htmlLangTag('pt_BR'), 'pt-BR');

  assert.equal(resolveInitialLanguage({ language: null }, 'ja_JP'), 'ja_JP');
  assert.equal(resolveInitialLanguage({ language: 'fr_FR' }, 'ko'), 'fr_FR');
  assert.equal(sanitizePreferences({ language: 'ja_JP' }).language, 'ja_JP');
  assert.equal(sanitizePreferences({ language: 'ko_KR' }).language, 'ko');
  assert.equal(isTuiKeybindLine('P 저장 R 재시작 Q 종료'), true);
  assert.equal(isTuiKeybindLine('P 저장 R 다시시작 Q 종료'), true);

  const fs = await import('node:fs');
  const path = await import('node:path');
  const url = await import('node:url');
  const cssPath = path.join(path.dirname(url.fileURLToPath(import.meta.url)), '../style.css');
  const css = fs.readFileSync(cssPath, 'utf8');
  assert.match(css, /:lang\(ko\)\s+\.dialog-detail[^}]*word-break:\s*keep-all;/s);
});

test('Phase 4 helpers cover F1/F3, Walk strip, read_only, formatHudNeed, locales, LOOKS_LIKE, unknown vehicle skip, and screen-line', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const url = await import('node:url');
  const webDir = path.dirname(url.fileURLToPath(import.meta.url));
  const panelsSrc = fs.readFileSync(path.join(webDir, '../panels.js'), 'utf8');

  const mapSnap = { map: true, mode: 'move', editing: false, question: null };
  assert.deepEqual(translateDomKey({ key: 'F1' }, mapSnap), { kind: 'local', action: 'toggle_help' });
  assert.deepEqual(translateDomKey({ key: 'F3' }, mapSnap), { kind: 'local', action: 'toggle_slots' });

  assert.equal(cleanObjectiveLine('Tutorial  Running  [!] Walk'), 'Tutorial Running');
  assert.equal(cleanObjectiveLine('튜토리얼  달리기  [!] 걷기'), '튜토리얼 달리기');
  assert.match(refusalText('read_only', 'en'), /read-only/i);
  assert.match(refusalText('read_only', 'ko'), /관전자/);

  assert.equal(formatHudNeed('hunger', 0, 'ko').text, '포만 100%');
  assert.equal(formatHudNeed('hunger', 8750, 'en').text, 'Full 50%');
  assert.equal(formatHudNeed('thirst', -20, 'ko').text, '수분 충분');
  assert.equal(formatHudNeed('thirst', -20, 'en').text, 'Hydrated');
  assert.equal(formatHudNeed('fatigue', 250, 'en').text, 'Fatigue Tired');

  const normalized = normalizeServerLocales([
    { id: 'en_US', name: 'English', available: true },
    { id: 'de_DE', name: 'Deutsch', available: false },
  ]);
  assert.deepEqual(normalized, [
    { id: 'en_US', name: 'English', available: true },
    { id: 'de_DE', name: 'Deutsch', available: false },
  ]);
  assert.equal(normalizeServerLocales(['ko_KR'])[0].available, true);

  assert.deepEqual(TERRAIN_LOOKS_LIKE.t_mud, ['t_dirt', 't_floor']);
  assert.deepEqual(ITEM_LOOKS_LIKE.bat_metal_bolted, ['bat_metal', 'bat']);
  assert.equal(asciiColorForTerrain('t_grass', ','), 'GREEN');
  assert.equal(asciiColorForTerrain('t_water_sh', '~'), 'BLUE');
  assert.equal(asciiColorForTerrain('t_dirt', '.'), 'YELLOW');

  // A part whose tile is the unknown sprite (HitButton_iso ???) gets the next stand-in.
  const drawnSprites = [];
  const fakeCtx = {
    fillStyle: '',
    fillRect() {},
    font: '',
    textAlign: '',
    textBaseline: '',
    fillText() {},
  };
  const r = new MapRenderer({ getContext: () => fakeCtx });
  r.atlas = {
    projection: 'isometric',
    connected: () => false,
    resolveOriented(id) {
      if (id === 'vp_missing') return { bg: null, fg: 7 };
      return { bg: null, fg: 42 };
    },
    isUnknownSprite: (idx) => idx === 7,
    drawSprite(_ctx, idx) {
      drawnSprites.push(idx);
      return true;
    },
  };
  r.drawVehicle(
    { ids: ['missing', 'vp_wheel'] },
    { facing: 'north', part: 0, looks: [1], glyph: 'o', color: 8, seed: 0 },
    { x: 0, y: 0, w: 48, h: 24 },
  );
  assert.deepEqual(drawnSprites, [42]);

  // Non-clickable screen rows use .screen-line while clickable buttons use .screen-row.
  assert.match(panelsSrc, /el\('div',\s*'screen-line'/);
  assert.match(panelsSrc, /el\('div',\s*`screen-line\$\{/);
  assert.match(panelsSrc, /btn\.className\s*=\s*`screen-row\$\{/);
});

test('BN Classic keymap, Korean IME physical fallback, numpad, sidebar cycling, and watcher guards', () => {
  assert.deepEqual(SIDEBAR_STYLES, ['labels', 'compact', 'classic', 'narrow']);
  assert.equal(normalizeSidebarStyle('compact'), 'compact');
  assert.equal(normalizeSidebarStyle('bad'), 'labels');
  assert.equal(cycleSidebarStyle('labels'), 'compact');
  assert.equal(cycleSidebarStyle('compact'), 'classic');
  assert.equal(cycleSidebarStyle('classic'), 'narrow');
  assert.equal(cycleSidebarStyle('narrow'), 'labels');

  assert.deepEqual(KEYMAP_MODES, ['bn', 'crt']);
  assert.equal(normalizeKeymapMode('crt'), 'crt');
  assert.equal(normalizeKeymapMode('other'), 'bn');

  assert.equal(BN_COLORS.BLACK, '#000000');
  assert.equal(BN_COLORS.DGRAY, '#636363');
  assert.equal(xtermColor(0), BN_COLORS.BLACK);
  assert.equal(xtermColor(12), BN_COLORS.LBLUE);
  assert.equal(xtermColor(14), BN_COLORS.LCYAN);
  assert.equal(xtermColor(15), BN_COLORS.WHITE);

  const idleMap = { map: true, mode: 'move', editing: false, question: null, lesson: null, hud: { pace: { by: 'walking' } } };
  const drivingMap = { ...idleMap, hud: { pace: { by: 'driving', speed: 2 } } };
  const bn = { keymap: 'bn' };

  // Local actions & BN bindings on idle map.
  assert.deepEqual(translateDomKey({ key: '}' }, idleMap, bn), { kind: 'local', action: 'cycle_sidebar_style' });
  assert.deepEqual(translateDomKey({ key: '?' }, idleMap, bn), { kind: 'local', action: 'toggle_help' });
  assert.deepEqual(translateDomKey({ key: 'P' }, idleMap, bn), { kind: 'local', action: 'toggle_log' });
  assert.deepEqual(translateDomKey({ key: 'S' }, idleMap, bn), { kind: 'local', action: 'toggle_slots' });
  assert.deepEqual(translateDomKey({ key: 'Enter' }, idleMap, bn), { kind: 'local', action: 'toggle_action_menu' });
  assert.deepEqual(translateDomKey({ key: 'Tab' }, idleMap, bn), { kind: 'local', action: 'noop' });
  assert.deepEqual(translateDomKey({ key: 'Escape' }, idleMap, bn), { kind: 'local', action: 'open_menu' });

  // Wait / brake / stairs vs exit.
  assert.deepEqual(translateDomKey({ key: '.' }, idleMap, bn), { kind: 'command', command: { cmd: 'press', key: { char: '.' } } });
  assert.deepEqual(translateDomKey({ key: '5' }, idleMap, bn), { kind: 'command', command: { cmd: 'press', key: { char: '.' } } });
  assert.deepEqual(translateDomKey({ key: 'Clear', code: 'Numpad5', location: 3 }, idleMap, bn), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '.' } },
  });
  assert.deepEqual(translateDomKey({ key: '5' }, drivingMap, bn), { kind: 'command', command: { cmd: 'press', key: { char: '5' } } });
  assert.deepEqual(translateDomKey({ key: '>' }, idleMap, { keymap: 'bn', onStairsDown: true }), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '[' } },
  });
  assert.deepEqual(translateDomKey({ key: '>' }, idleMap, { keymap: 'bn', onStairsDown: false }), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '>' } },
  });
  assert.deepEqual(translateDomKey({ key: '<' }, idleMap, { keymap: 'bn', onStairsUp: true }), {
    kind: 'command',
    command: { cmd: 'press', key: { char: ']' } },
  });

  // NumLock-off Numpad7 must NOT trigger Home / center_camera.
  assert.deepEqual(translateDomKey({ key: 'Home', code: 'Numpad7', location: 3 }, idleMap, bn), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '7' } },
  });

  // BN -> CRT remaps on idle map.
  for (const [bnKey, expected] of [
    ['i', { cmd: 'press', key: { char: ';' } }],
    ['g', { cmd: 'press', key: { char: ',' } }],
    ['x', { cmd: 'panel', id: 'look' }],
    [';', { cmd: 'panel', id: 'look' }],
    ['e', { cmd: 'panel', id: 'look' }],
    ['@', { cmd: 'press', key: { char: '%' } }],
    ['&', { cmd: 'press', key: { char: '+' } }],
    ['*', { cmd: 'press', key: { char: '|' } }],
    ['s', { cmd: 'press', key: { char: '|' } }],
    ['f', { cmd: 'press', key: { char: '*' } }],
    ['t', { cmd: 'press', key: { char: '*' } }],
    ['B', { cmd: 'press', key: { char: '@' } }],
    ['|', { cmd: 'press', key: { char: '~' } }],
    ['$', { cmd: 'press', key: { char: '~' } }],
    ['^', { cmd: 'press', key: { char: '$' } }],
    ['"', { cmd: 'press', key: { char: '!' } }],
    ['a', { cmd: 'press', key: { char: ';' } }],
    ['r', { cmd: 'press', key: { char: ';' } }],
    ['m', { cmd: 'press', key: { char: 'm' } }],
    ['o', { cmd: 'press', key: { char: 'o' } }],
    ['c', { cmd: 'press', key: { char: 'c' } }],
    ['h', { cmd: 'press', key: { char: 'h' } }],
  ]) {
    assert.deepEqual(translateDomKey({ key: bnKey }, idleMap, bn), { kind: 'command', command: expected }, bnKey);
  }

  // Modals keep native keys (no BN idle-map remapping).
  const invSnap = { map: false, mode: 'inventory', editing: false, question: null, lesson: null };
  assert.deepEqual(translateDomKey({ key: 'r' }, invSnap, bn), { kind: 'command', command: { cmd: 'press', key: { char: 'r' } } });
  assert.deepEqual(translateDomKey({ key: 'Escape' }, invSnap, bn), { kind: 'command', command: { cmd: 'press', key: 'esc' } });

  // Korean IME physical code fallback works outside inputs/editing and stays blocked when editing.
  assert.equal(resolvePhysicalKey({ code: 'KeyH', shiftKey: false }), 'h');
  assert.equal(resolvePhysicalKey({ code: 'BracketRight', shiftKey: true }), '}');
  assert.equal(resolvePhysicalKey({ code: 'Slash', shiftKey: true }), '?');
  assert.deepEqual(
    translateDomKey({ key: 'Process', code: 'KeyH', isComposing: true }, idleMap, bn),
    { kind: 'command', command: { cmd: 'press', key: { char: 'h' } } },
  );
  assert.deepEqual(
    translateDomKey({ key: 'Process', code: 'BracketRight', shiftKey: true, isComposing: true }, idleMap, bn),
    { kind: 'local', action: 'cycle_sidebar_style' },
  );
  assert.equal(
    translateDomKey({ key: 'Process', code: 'KeyH', isComposing: true }, { ...idleMap, editing: true }, bn),
    null,
  );

  // Stair detection helper.
  assert.equal(
    detectStairUnderPlayer(
      { player: { at: { x: 2, y: 3 } }, ids: ['t_stairs_down'], cells: [{ seen: 'shown', at: { x: 2, y: 3 }, terrain: { id: 0, glyph: '>' } }] },
      'down',
    ),
    true,
  );
  assert.equal(
    detectStairUnderPlayer(
      { player: { at: { x: 2, y: 3 } }, ids: ['t_floor'], cells: [{ seen: 'shown', at: { x: 2, y: 3 }, terrain: { id: 0, glyph: '.' } }] },
      'down',
    ),
    false,
  );

  // Vi-keys & numpad repeat on live map only.
  const guard = new KeyRepeatGuard();
  assert.equal(guard.shouldIgnore({ key: 'h', code: 'KeyH', repeat: true }, idleMap), false);
  assert.equal(guard.shouldIgnore({ key: 'ArrowUp', code: 'Numpad8', repeat: true }, idleMap), false);
  assert.equal(guard.shouldIgnore({ key: 'h', code: 'KeyH', repeat: true }, invSnap), true);

  // Watcher local read-only shortcuts work on idle map while respecting player modals.
  assert.equal(resolveWatcherKeyAction({ key: '}' }, idleMap), 'cycle_sidebar_style');
  assert.equal(resolveWatcherKeyAction({ key: '?' }, idleMap), 'toggle_help');
  assert.equal(resolveWatcherKeyAction({ key: 'P' }, idleMap), 'toggle_log');
  assert.equal(resolveWatcherKeyAction({ key: 'Escape' }, idleMap), 'escape');
  assert.equal(resolveWatcherKeyAction({ key: 'Escape' }, { ...idleMap, question: { title: 'Quit?' } }), null);
});

test('scenario refusals name the missing vehicle or stair direction in both languages', () => {
  for (const [code, ko, en] of [
    ['no_vehicle_to_grab', /잡을 수 있는 차량/, /vehicle.*grab/],
    ['no_way_down', /내려갈 계단/, /stairs.*down/],
    ['no_way_up', /올라갈 계단/, /stairs.*up/],
  ]) {
    assert.match(refusalText(code, 'ko'), ko);
    assert.match(refusalText(code, 'en'), en);
  }
  assert.match(refusalText('gone', 'en'), /row or list/);
});

test('scenario keys keep missions distinct from the map and use stairs without an exit guide', () => {
  const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  const bn = { keymap: 'bn', onStairsUp: false, onStairsDown: false };
  const press = (key) => ({ kind: 'command', command: { cmd: 'press', key } });
  const char = (key) => press({ char: key });
  for (const [key, action] of [
    ['m', 'm'], ['M', 'M'], ['G', 'G'],
    ['>', '['], ['<', ']'], ['PageDown', '['], ['PageUp', ']'],
    ['h', 'h'], ['j', 'j'], ['k', 'k'], ['l', 'l'],
  ]) {
    assert.deepEqual(translateDomKey({ key }, scenario, bn), char(action), key);
  }
  const overmap = { ...scenario, mode: 'overmap', map: false };
  assert.deepEqual(translateDomKey({ key: 'M' }, overmap, bn), char('M'));
  assert.deepEqual(translateDomKey({ key: 'Escape' }, overmap, bn), press('esc'));
  assert.deepEqual(translateDomKey({ key: 'Enter' }, { ...overmap, map_notes: {} }, bn), press('esc'));
  assert.deepEqual(translateDomKey({ key: 'Enter' }, { ...overmap, editing: true }, bn), press('enter'));
  assert.deepEqual(translateDomKey({ key: 'Enter' }, overmap, { keymap: 'crt' }), press('enter'));
  assert.deepEqual(
    translateDomKey({ key: 'Process', code: 'KeyM', shiftKey: true, isComposing: true }, overmap, bn),
    char('M'),
  );
  for (const dir of ['Up', 'Down', 'Left', 'Right']) {
    assert.deepEqual(translateDomKey({ key: `Arrow${dir}` }, scenario, bn), press(dir.toLowerCase()));
  }
  assert.deepEqual(translateDomKey({ key: 'PageDown', code: 'Numpad3' }, scenario, bn), char('3'));
  assert.deepEqual(translateDomKey({ key: 'PageDown' }, overmap, bn), char('>'));
  assert.deepEqual(translateDomKey({ key: '>' }, { ...scenario, mode: 'panel' }, bn), null);
  assert.deepEqual(translateDomKey({ key: 'PageUp' }, scenario, { keymap: 'crt' }), press('page_up'));
  for (const kind of ['bn', 'campaign', 'valley']) {
    const legacy = { ...scenario, overmap_mini: { kind } };
    assert.deepEqual(translateDomKey({ key: '>' }, legacy, bn), char('>'));
    assert.deepEqual(translateDomKey({ key: '<' }, legacy, bn), char('<'));
    assert.deepEqual(translateDomKey({ key: 'PageDown' }, legacy, bn), press('page_down'));
  }
});

test('only a live scenario on the BN map uses named actions, case-sensitive bindings and safe save shortcuts', () => {
  const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  const input = (key, snapshot = scenario, keymap = 'bn') =>
    translateDomKey(typeof key === 'string' ? { key } : key, snapshot, { keymap });
  const press = char => ({ kind: 'command', command: { cmd: 'press', key: { char } } });
  const action = id => ({ kind: 'command', command: { cmd: 'action', id } });
  for (const [key, code, shiftKey, expected] of [
    ['C', 'KeyC', true, { kind: 'command', command: { cmd: 'panel', id: 'chat' } }], ['p', 'KeyP', false, action('bionics')],
    ['[', 'BracketLeft', false, action('mutations')], ['R', 'KeyR', true, action('read')],
    ['s', 'KeyS', false, press('X')], ['g', 'KeyG', false, action('pickup')],
  ]) {
    assert.deepEqual(input(key), expected, key);
    assert.deepEqual(input({ key: 'Process', code, shiftKey, isComposing: true }), expected, code);
    assert.deepEqual(input(key, scenario, 'crt'), press(key));
    assert.deepEqual(input(key, { ...scenario, editing: true }), press(key));
  }
  assert.deepEqual(input('c'), action('close'));
  assert.deepEqual(input('P'), { kind: 'local', action: 'toggle_log' });
  assert.deepEqual(input('>'), press('['));
  assert.deepEqual(input('"'), action('open_movement'));
  assert.deepEqual(input('*'), action('construct'));
  assert.deepEqual(input('S'), { kind: 'local', action: 'confirm_save_quit' });
  assert.deepEqual(input('s', { ...scenario, mode: 'homestead', map: false }), press('s'));
  for (const kind of ['campaign', 'bn', 'valley']) {
    const legacy = { ...scenario, overmap_mini: { kind } };
    assert.deepEqual(input('s', legacy), press('|'));
    for (const key of ['C', 'p', '[', 'R']) assert.deepEqual(input(key, legacy), press(key));
  }
});

test('MapRenderer renders pure black void, floor-reset camera, focus reticle, and aim sightline', () => {
  const fills = [];
  const fakeCtx = {
    setTransform() {},
    fillRect(x, y, w, h) {
      fills.push({ style: this.fillStyle, x, y, w, h });
    },
    strokeRect() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    fill() {
      fills.push({ style: this.fillStyle });
    },
    stroke() {},
    fillText() {},
    imageSmoothingEnabled: true,
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    font: '',
    textAlign: '',
    textBaseline: '',
  };
  const fakeCanvas = {
    width: 400,
    height: 300,
    getContext: () => fakeCtx,
    getBoundingClientRect: () => ({ width: 400, height: 300, left: 0, top: 0 }),
  };
  const renderer = new MapRenderer(/** @type {any} */ (fakeCanvas));
  const origWindow = globalThis.window;
  globalThis.window = /** @type {any} */ ({ devicePixelRatio: 1 });
  try {
    assert.deepEqual(bresenhamLine({ x: 0, y: 0 }, { x: 3, y: 0 }), [
      { x: 0, y: 0 },
      { x: 1, y: 0 },
      { x: 2, y: 0 },
      { x: 3, y: 0 },
    ]);

    const snap = {
      action: 1,
      map: true,
      mode: 'aim',
      aim: { blocked: true },
      nearby: [{ kind: 'monster', attitude: 'friendly', dx: 2, dy: 0, hp: 5, max_hp: 10 }],
      scene: {
        zone: 'shelter',
        floor: 0,
        width: 10,
        height: 10,
        ids: ['t_floor', 'mon_dog'],
        cells: [{ seen: 'shown', at: { x: 5, y: 5 }, terrain: { id: 0, glyph: '.' } }],
        bodies: [],
        npcs: [],
        monsters: [{ at: { x: 7, y: 5 }, id: 1, glyph: 'd', burning: false }],
        player: { at: { x: 5, y: 5 }, female: false, worn: [], wielded: null },
        focus: { x: 8, y: 5 },
        marks: [],
        guided: 0,
      },
    };
    renderer.pan = [24, -12];
    renderer.render(snap, { zoomIndex: 4, fixedCamera: false, nowMs: 100 });
    assert.equal(fills[0].style, '#000000');
    assert.equal(fills.some((f) => f.style === '#0f161a'), false, 'checkerboard void must be gone');
    assert.equal(fills.some((f) => f.style === BN_COLORS.RED), true, 'blocked aim sightline uses red');
    assert.equal(fills.some((f) => f.style === BN_COLORS.YELLOW), false, 'BN draws no HP bar on the map');

    // Floor change resets camera pan cleanly.
    renderer.pan = [32, 16];
    renderer.render(
      { ...snap, scene: { ...snap.scene, floor: -1 } },
      { zoomIndex: 4, fixedCamera: false, nowMs: 200 },
    );
    assert.deepEqual(renderer.pan, [0, 0]);
    assert.equal(renderer.floor, -1);
  } finally {
    if (origWindow === undefined) {
      delete globalThis.window;
    } else {
      globalThis.window = origWindow;
    }
  }
});

test('audio.js resolves @\'s soundpack aliases and protocol.js sanitizes soundpack/music prefs', () => {
  const manifest = {
    effects: {
      plmove: {
        walk_tarmac: { volume: 35, files: ['env/walk/tarmac.ogg'] },
      },
      deal_damage: {
        hurt_m: { volume: 85, files: ['player/hurt_m.ogg'] },
      },
      environment: {
        WEATHER_RAINY: { volume: 60, files: ['env/rain.ogg'] },
        thunder_near: { volume: 95, files: ['env/thunder.ogg'] },
      },
      fire_gun: {
        brass_eject: { volume: 40, files: ['guns/brass.ogg'] },
        weapon_fire_suppressed: { volume: 50, files: ['guns/suppressed.ogg'] },
      },
    },
  };
  assert.deepEqual(resolveSoundEffect(manifest, 'pl_footstep', 'default'), {
    volume: 35,
    files: ['env/walk/tarmac.ogg'],
  });
  assert.deepEqual(resolveSoundEffect(manifest, 'deal_damage', 'hurt_s'), {
    volume: 85,
    files: ['player/hurt_m.ogg'],
  });
  assert.deepEqual(resolveSoundEffect(manifest, 'environment', 'rain'), {
    volume: 60,
    files: ['env/rain.ogg'],
  });
  assert.deepEqual(resolveSoundEffect(manifest, 'environment', 'thunder_near'), {
    volume: 95,
    files: ['env/thunder.ogg'],
  });
  assert.deepEqual(resolveSoundEffect(manifest, 'fire_gun', 'default'), {
    volume: 50,
    files: ['guns/suppressed.ogg'],
  });
  assert.equal(resolveSoundEffect(manifest, 'unknown_event', 'default'), null);

  assert.equal(isSafeSoundpackId('ats-soundpack'), true);
  assert.equal(isSafeSoundpackId("@'s soundpack"), true);
  assert.equal(isSafeSoundpackId('../evil'), false);
  assert.equal(isSafeSoundpackId('a/b'), false);

  assert.equal(sanitizePreferences({ soundpack: 'ats-soundpack', music: false }).soundpack, 'ats-soundpack');
  assert.equal(sanitizePreferences({ soundpack: 'ats-soundpack', music: false }).music, false);
  assert.equal(sanitizePreferences({ soundpack: '../bad', music: 'nope' }).soundpack, null);
  assert.equal(sanitizePreferences({ soundpack: '../bad', music: 'nope' }).music, true);
});
