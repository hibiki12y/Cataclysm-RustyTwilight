import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buildClientMessage,
  canSendCommand,
  DEFAULT_TILESET,
  DEFAULT_ZOOM_INDEX,
  formatShortcut,
  KeyRepeatGuard,
  loadPreferences,
  parseRole,
  plainLine,
  refusalText,
  sanitizePreferences,
  savePreferences,
  SoundCursor,
  translateDomKey,
  utf8ByteLength,
  xtermColor,
  ZOOMS,
} from '../protocol.js';
import {
  belowShadeAlpha,
  buildRenderLayers,
  directionArrow,
  MapRenderer,
  reprojectPan,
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
  assert.equal(defaults.language, 'ko');
  assert.equal(defaults.volume, 50);

  savePreferences(storage, {
    tileset: 'HitButton_iso',
    zoom: 6,
    fixed_camera: true,
    language: 'en',
    volume: 80,
  });
  assert.deepEqual(loadPreferences(storage), {
    tileset: 'HitButton_iso',
    zoom: 6,
    fixed_camera: true,
    language: 'en',
    volume: 80,
  });

  const clean = sanitizePreferences({
    tileset: '../evil',
    zoom: 99,
    fixed_camera: 'yes',
    language: 'xx',
    volume: 250,
  });
  assert.deepEqual(clean, {
    tileset: DEFAULT_TILESET,
    zoom: DEFAULT_ZOOM_INDEX,
    fixed_camera: false,
    language: 'ko',
    volume: 100,
  });
});

test('Viewport square and isometric projection round-trip picking matches projection.rs', () => {
  const rect = { x: 0, y: 0, w: 924, h: 600 };
  const focus = { x: 16, y: 35 };

  for (const zoom of ZOOMS) {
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
    vehicle: { facing: 'north', parts: [{ id: 2, broken: false, open: false }], origin: true },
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

  const expectedAlpha = belowShadeAlpha(2);
  assert.equal(expectedAlpha, (70 + 40) / 255);
  assert.equal(belowShadeAlpha(9), (70 + 80) / 255);
  const lastFill = fills[fills.length - 1];
  assert.equal(lastFill.style, `rgba(12, 24, 40, ${expectedAlpha.toFixed(4)})`);
});
