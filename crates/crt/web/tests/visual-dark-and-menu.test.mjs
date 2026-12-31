import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { parseTileConfig, PIXEL_FILTERS, variant } from '../atlas.js';
import { packTileKey, PREFS_STORAGE_KEY } from '../protocol.js';
import { Facing, MapRenderer, Viewport } from '../renderer.js';

function loadRealAtlasConfig(name) {
  const path = new URL(`../../../../gfx/${name}/tile_config.json`, import.meta.url);
  const raw = JSON.parse(readFileSync(path, 'utf8'));
  const [info] = raw.tile_info;
  return parseTileConfig(
    raw,
    () => ({ width: info.width * 16, height: info.height * 16, image: {} }),
    name,
  );
}

function makeDrawing(width = 32, projection = 'square') {
  const fills = [];
  const texts = [];
  const draws = [];
  const ctx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    font: '',
    textAlign: '',
    textBaseline: '',
    setTransform() {},
    fillRect(x, y, w, h) {
      fills.push({ x, y, w, h, color: this.fillStyle });
    },
    fillText(text, x, y) {
      texts.push({ text, x, y, color: this.fillStyle, font: this.font });
    },
    beginPath() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    fill() {},
    stroke() {},
    strokeRect() {},
  };
  const renderer = new MapRenderer({
    getContext: () => ctx,
    getBoundingClientRect: () => ({ width: 320, height: 240 }),
  });
  renderer.atlas = {
    name: 'MSX++UnDeadPeopleEdition',
    projection,
    baseWidth: width,
    baseHeight: width,
    pixelScale: 1,
    margin: () => 0,
    has: () => false,
    connected: () => false,
    isUnknownSprite: () => false,
    draw(_ctx, id, dst, seed = 0, mask = 0) {
      draws.push({ id, dst, seed, mask, filter: this.filter, mirrored: Boolean(this.mirrored) });
      return true;
    },
  };
  const view = new Viewport({ projection, focus: { x: 5, y: 5 }, width, rect: { x: 0, y: 0, w: 320, h: 240 } });
  return { renderer, ctx, fills, texts, draws, view };
}

// Monsters with an explicit seed keep the exact same sprite variant as they
// walk across coordinates; unseeded monsters fall back to tileVariant(pos).
test('drawMonster uses monster.seed when present and falls back to position', () => {
  const { renderer, draws, view } = makeDrawing();
  const scene = { ids: ['mon_zombie'], window: { origin: [100, 200] } };
  renderer.worldOrigin = [100, 200];

  const seeded = { id: 0, seed: 0xdeadbeef >>> 0 };
  const seedsSeen = [];
  for (let i = 0; i < 6; i += 1) {
    const pos = { x: 3 + i, y: 4 + (i % 2) };
    renderer.drawMonster(scene, pos, seeded, view.square(pos));
    seedsSeen.push(draws.at(-1).seed);
  }
  assert.deepEqual(seedsSeen, Array(6).fill(0xdeadbeef >>> 0));

  const signed = { id: 0, seed: -1 };
  renderer.drawMonster(scene, { x: 4, y: 4 }, signed, view.square({ x: 4, y: 4 }));
  assert.equal(draws.at(-1).seed, 0xffffffff);

  const unseeded = { id: 0 };
  const pos = { x: 7, y: 8 };
  renderer.drawMonster(scene, pos, unseeded, view.square(pos));
  assert.equal(draws.at(-1).seed, variant({ x: 107, y: 208 }));
});

// Two seeded zombies crossing paths must keep their own horizontal mirror
// facing instead of swapping via nearest-neighbor matching.
test('Facing.watch tracks seeded monsters across crossing paths', () => {
  const facing = new Facing();
  const makeScene = (ox, list) => ({
    window: { origin: [ox, 0] },
    player: { at: { x: 20 - ox, y: 5 } },
    npcs: [],
    monsters: list.map(([seed, id, x, y]) => ({ ...(seed !== null ? { seed } : {}), id, at: { x: x - ox, y } })),
  });
  const watch = (s) => {
    facing.watch(s, (id) => `mon_${id}`);
    return s.monsters.map((m) => facing.left.has(m));
  };

  // Seeded zombies start at x=10 and x=12, then cross to x=13 (east) and x=11 (west).
  assert.deepEqual(watch(makeScene(0, [[11, 1, 10, 2], [22, 1, 12, 2]])), [false, false]);
  assert.deepEqual(watch(makeScene(0, [[11, 1, 13, 2], [22, 1, 11, 2]])), [false, true]);
  // Reversed order + vertical move + scrolling origin preserves both facings.
  assert.deepEqual(watch(makeScene(5, [[22, 1, 11, 3], [11, 1, 13, 1]])), [true, false]);

  // Without seed, falls back to species heuristic without crashing.
  const fallback = new Facing();
  fallback.watch(makeScene(0, [[null, 1, 10, 2]]), (id) => `mon_${id}`);
  const moved = makeScene(0, [[null, 1, 9, 2]]);
  fallback.watch(moved, (id) => `mon_${id}`);
  assert.equal(fallback.left.has(moved.monsters[0]), true);
});

// Ground and lower-floor corpses use deterministic per-square variant seeds
// rather than hardcoded seed 0.
test('drawBody passes per-square tileVariant seed', () => {
  const { renderer, draws, view } = makeDrawing();
  const scene = { ids: ['mon_zombie'], window: { origin: [10, 20] } };
  renderer.worldOrigin = [10, 20];

  const posA = { x: 2, y: 3 };
  const posB = { x: 6, y: 7 };
  renderer.drawBody(scene, { id: 0, at: posA }, view.square(posA));
  const seedA = draws.at(-1).seed;
  assert.equal(seedA, variant({ x: 12, y: 23 }));

  renderer.drawBody(scene, { id: 0 }, view.square(posB), posB);
  const seedB = draws.at(-1).seed;
  assert.equal(seedB, variant({ x: 16, y: 27 }));
  assert.notEqual(seedA, seedB);
});

// Unseen squares pass per-coordinate tileVariant seeds to lighting_hidden so
// all 6 weighted variants dither instead of repeating sprite 9283. Missing
// sprites and non-square projections fill #191919 consistently.
test('drawUnseen dithers lighting_hidden seeds and fills #191919 fallback', () => {
  const { renderer, draws, fills, view } = makeDrawing(32, 'square');
  const atlas = loadRealAtlasConfig('MSX++UnDeadPeopleEdition');
  const scene = { width: 10, height: 10, window: { origin: [50, 60] } };
  renderer.worldOrigin = [50, 60];
  renderer.drawUnseen(new Map([[packTileKey(5, 5), {}]]), scene, view);

  assert.ok(draws.length > 0);
  const picked = new Set();
  for (const call of draws) {
    assert.equal(call.id, 'lighting_hidden');
    assert.equal(call.mask, 0);
    picked.add(atlas.resolve('lighting_hidden', call.seed, 0).fg);
  }
  assert.ok(picked.size >= 4, `expected dithered lighting_hidden variants, got ${picked.size}`);

  // When lighting_hidden is missing, every unseen square gets #191919 fill.
  fills.length = 0;
  renderer.atlas.draw = () => false;
  renderer.drawUnseen(new Map([[packTileKey(5, 5), {}]]), scene, view);
  assert.ok(fills.length > 0);
  assert.ok(fills.every((f) => f.color === '#191919'));

  // Non-square projection fills the viewport rect with #191919.
  const iso = makeDrawing(32, 'isometric');
  iso.renderer.drawUnseen(new Map(), scene, iso.view);
  assert.deepEqual(iso.fills, [{ x: 0, y: 0, w: 320, h: 240, color: '#191919' }]);
});

// PIXEL_FILTERS.shadow and memory lift all non-black colors above unseen fog
// rgb(25,25,25), stay monotonic across 1..255, and preserve pure black.
test('PIXEL_FILTERS.shadow and memory keep monotonic contrast above rgb(25,25,25)', () => {
  const { shadow, memory } = PIXEL_FILTERS;
  assert.deepEqual(shadow(0, 0, 0), [0, 0, 0]);
  assert.deepEqual(memory(0, 0, 0), [0, 0, 0]);

  let prevS = 0;
  let prevM = 0;
  for (let c = 1; c <= 255; c += 1) {
    const [sr, sg, sb] = shadow(c, c, c);
    assert.equal(sr, sg);
    assert.equal(sg, sb);
    assert.ok(sr >= 38 && sr <= 178, `shadow(${c})=${sr} out of 38..178`);
    assert.ok(sr >= prevS, `shadow not monotonic at ${c}`);
    prevS = sr;

    const [mr, mg, mb] = memory(c, c, c);
    const luma = (mr + mg + mb) / 3;
    assert.ok(luma > 30, `memory(${c}) luma=${luma} too dark`);
    assert.ok(luma >= prevM, `memory not monotonic at ${c}`);
    prevM = luma;
  }
  assert.ok(shadow(40, 40, 40)[0] >= 50, 't_door_metal_c-like avg=40 stays well above unseen 25');
});

// Square terrains without a bg sprite receive #242424 (shown) or #211915
// (memory) undercoat so transparent pixels never expose #000000. Glyph-only
// memory tiles use lifted #1f1713 fill and #9c8468 glyph at 0.68 scale.
test('drawGround paints undercoat for transparent-bg terrains and lifted glyph memory', () => {
  const atlas = loadRealAtlasConfig('MSX++UnDeadPeopleEdition');
  const { renderer, fills, texts, view } = makeDrawing(32, 'square');
  renderer.atlas.resolve = (id, seed, mask) => atlas.resolve(id, seed, mask);

  const scene = { ids: ['t_portcullis', 't_floor', 't_open_air'] };
  const dst = view.square({ x: 5, y: 5 });

  // Transparent-bg terrain (shown, e.g. t_portcullis with bg: null) -> #242424 undercoat.
  renderer.drawGround(scene, { seen: 'shown', terrain: { id: 0, glyph: '#', links: 0 } }, { x: 5, y: 5 }, dst);
  assert.deepEqual(fills.map((f) => f.color), ['#242424']);

  // Transparent-bg terrain (memory) -> #211915 sepia undercoat.
  fills.length = 0;
  renderer.drawGround(
    scene,
    { seen: 'memory', glyph: '#' },
    { x: 5, y: 5 },
    dst,
    { terrain: { name: 't_portcullis', links: 0, glyph: '#' }, furniture: null },
  );
  assert.deepEqual(fills.map((f) => f.color), ['#211915']);

  // Terrain with opaque bg (t_floor) skips extra undercoat.
  fills.length = 0;
  renderer.drawGround(scene, { seen: 'shown', terrain: { id: 1, glyph: '.', links: 0 } }, { x: 5, y: 5 }, dst);
  assert.equal(fills.length, 0);

  // Open air keeps its recessed backdrop instead of terrain undercoat.
  fills.length = 0;
  renderer.drawGround(scene, { seen: 'shown', terrain: { id: 2, glyph: ' ', links: 0 } }, { x: 5, y: 5 }, dst);
  assert.deepEqual(fills.map((f) => f.color), ['#0d1926']);

  // Uncached glyph-only Cell::Memory uses lifted #1f1713 fill and #9c8468 at 0.68 scale.
  fills.length = 0;
  texts.length = 0;
  renderer.drawGround(scene, { seen: 'memory', glyph: '+' }, { x: 5, y: 5 }, dst);
  assert.deepEqual(fills.map((f) => f.color), ['#1f1713']);
  assert.equal(texts.at(-1).color, '#9c8468');
  assert.equal(texts.at(-1).font, `700 ${Math.round(32 * 0.68)}px "JetBrains Mono", "Noto Sans Mono CJK KR", "Unifont", monospace`);
});

// Harness importing the real app.js to verify updateUI repaint skipping and
// optimistic instant selection feedback on keyboard list navigation.
async function bootApp(t, prefs = { keymap: 'bn', tileset: 'ASCIITileset' }) {
  const sockets = [];
  let rafQueue = [];
  const records = new Map([[PREFS_STORAGE_KEY, JSON.stringify(prefs)]]);
  let canvasDraws = 0;

  class ClassList {
    constructor(node) { this.node = node; }
    parts() { return String(this.node.className ?? '').split(/\s+/).filter(Boolean); }
    contains(name) { return this.parts().includes(name); }
    add(name) {
      const p = this.parts();
      if (!p.includes(name)) p.push(name);
      this.node.className = p.join(' ');
    }
    remove(name) {
      this.node.className = this.parts().filter((c) => c !== name).join(' ');
    }
    toggle(name, force) {
      const want = force ?? !this.contains(name);
      if (want) this.add(name);
      else this.remove(name);
      return want;
    }
  }

  class Events {
    listeners = new Map();
    addEventListener(name, handler) {
      if (!this.listeners.has(name)) this.listeners.set(name, []);
      this.listeners.get(name).push(handler);
    }
    emit(name, event = {}) {
      for (const handle of this.listeners.get(name) ?? []) handle(event);
    }
  }

  class Socket extends Events {
    static OPEN = 1;
    sent = [];
    constructor() { super(); sockets.push(this); }
    open() { this.readyState = Socket.OPEN; this.emit('open'); }
    close() { this.readyState = 3; }
    send(text) { this.sent.push(JSON.parse(text)); }
    receive(frame) { this.emit('message', { data: JSON.stringify(frame) }); }
  }

  function matches(node, selector) {
    return selector.split(',').some((part) => {
      const s = part.trim();
      if (s.startsWith('.')) return node.classList.contains(s.slice(1));
      return false;
    });
  }

  class Node extends Events {
    dataset = {};
    attrs = new Map();
    children = [];
    hidden = false;
    className = '';
    classList = new ClassList(this);
    set textContent(value) { this.children = []; this.text = String(value); }
    get textContent() { return this.text ?? ''; }
    appendChild(child) { this.children.push(child); return child; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(k, v) { this.attrs.set(k, String(v)); }
    getAttribute(k) { return this.attrs.get(k) ?? null; }
    setPointerCapture() {}
    getContext() {
      return {
        setTransform() {},
        fillRect() { canvasDraws += 1; },
        fillText() {},
        beginPath() {},
        moveTo() {},
        lineTo() {},
        closePath() {},
        stroke() {},
        strokeRect() {},
      };
    }
    getBoundingClientRect() { return { left: 0, top: 0, width: 320, height: 240 }; }
    contains(target) { return this === target || this.children.some((c) => c.contains?.(target)); }
    focus() {}
    showModal() { this.open = true; }
    close() { this.open = false; }
    scrollIntoView() {}
    querySelector(selector) {
      return this.querySelectorAll(selector)[0] ?? null;
    }
    querySelectorAll(selector) {
      const out = [];
      const walk = (n) => {
        for (const c of n.children ?? []) {
          if (c instanceof Node) {
            if (matches(c, selector)) out.push(c);
            walk(c);
          }
        }
      };
      walk(this);
      return out;
    }
  }

  const ids = [
    'map-canvas', 'cursor-banner', 'list-modal', 'screen-modal', 'slot-modal', 'goal-panel',
    'question-modal', 'status-banner', 'look-overlay', 'zoom-value', 'role-badge', 'btn-lobby',
    'menu-modal', 'action-menu-modal', 'help-modal', 'log-modal',
  ];
  const elements = new Map(ids.map((id) => [id, new Node()]));
  const document = Object.assign(new Events(), {
    documentElement: { style: { setProperty() {}, removeProperty() {} } },
    body: new Node(),
    getElementById: (id) => elements.get(id) ?? null,
    createElement: () => new Node(),
    createDocumentFragment: () => new Node(),
  });
  const window = Object.assign(new Events(), {
    location: { protocol: 'http:', host: '127.0.0.1:1', search: '?role=player' },
    localStorage: { getItem: (k) => records.get(k), setItem: (k, v) => records.set(k, v) },
    setTimeout: () => 1,
    clearTimeout() {},
    requestAnimationFrame(fn) { rafQueue.push(fn); return rafQueue.length; },
    cancelAnimationFrame() { rafQueue = []; },
  });
  class InputNode extends Node {}
  class TextAreaNode extends Node {}
  class SelectNode extends Node {}
  class ButtonNode extends Node {}
  const globals = {
    window, document, WebSocket: Socket,
    fetch: () => new Promise(() => {}),
    HTMLElement: Node, HTMLButtonElement: ButtonNode, HTMLInputElement: InputNode,
    HTMLTextAreaElement: TextAreaNode, HTMLSelectElement: SelectNode,
  };
  for (const [name, value] of Object.entries(globals)) {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() => (old ? Object.defineProperty(globalThis, name, old) : delete globalThis[name]));
  }
  await import(`../app.js?${encodeURIComponent(t.name)}`);
  const flushRaf = () => {
    const jobs = rafQueue;
    rafQueue = [];
    for (const fn of jobs) fn(16);
  };
  const socket = sockets.at(-1);
  socket.open();
  return {
    socket,
    window,
    elements,
    flushRaf,
    resetDraws: () => { canvasDraws = 0; },
    getDraws: () => canvasDraws,
  };
}

function makeListSnapshot(selectedIdx, action = 1, delta = false) {
  const rows = [0, 1, 2, 3].map((i) => ({
    id: i,
    enabled: true,
    selected: i === selectedIdx,
    cells: [`Item ${i}`],
    command: { cmd: 'press', key: 'enter' },
  }));
  const scene = delta
    ? {
        delta: true,
        zone: 'shelter',
        floor: 0,
        width: 5,
        height: 5,
        window: { origin: [0, 0] },
        player: { at: { x: 2, y: 2 } },
        monsters: [],
        npcs: [],
        marks: [],
        cells: [],
      }
    : {
        zone: 'shelter',
        floor: 0,
        width: 5,
        height: 5,
        ids: ['t_floor'],
        window: { origin: [0, 0] },
        player: { at: { x: 2, y: 2 } },
        monsters: [],
        npcs: [],
        marks: [],
        cells: [{ seen: 'shown', at: { x: 2, y: 2 }, terrain: { id: 0, glyph: '.', links: 0 } }],
      };
  return {
    action,
    mode: 'panel',
    map: true,
    language: 'en',
    list: { id: 'examine', title: 'Items', rows },
    scene,
    status: { route: null, slots: { active: 0, selected: null, used: [false, false, false, false] } },
    hud: {},
  };
}

// updateUI skips full Canvas2D map repaints on pure menu cursor moves (both
// server empty-delta snapshots and local pause menu navigation), and still
// repaints when map/overlay state changes.
test('updateUI skips full canvas repaint on pure menu cursor moves', async (t) => {
  const app = await bootApp(t);
  app.socket.receive({ type: 'welcome', role: 'player', gateway: true, snapshot: makeListSnapshot(0, 1, false) });
  app.flushRaf();
  assert.ok(app.getDraws() > 0, 'welcome must paint the map');

  // Empty-delta server snapshot that only moves the list cursor skips repaint.
  app.resetDraws();
  app.socket.receive({ type: 'snapshot', snapshot: makeListSnapshot(1, 2, true) });
  app.flushRaf();
  assert.equal(app.getDraws(), 0, 'pure list cursor delta must not repaint the map');

  // Changing mode/route triggers a map repaint again.
  app.resetDraws();
  const moved = makeListSnapshot(1, 3, true);
  moved.mode = 'aim';
  app.socket.receive({ type: 'snapshot', snapshot: moved });
  app.flushRaf();
  assert.ok(app.getDraws() > 0, 'mode change must repaint the map');

  // Empty-cell delta adding a corpse in scene.bodies must still repaint.
  app.resetDraws();
  const withBody = makeListSnapshot(1, 4, true);
  withBody.mode = 'aim';
  withBody.scene.bodies = [{ id: 0, at: { x: 2, y: 2 }, rises: false }];
  app.socket.receive({ type: 'snapshot', snapshot: withBody });
  app.flushRaf();
  assert.ok(app.getDraws() > 0, 'scene.bodies change must repaint the map');
});

// Keyboard cursor navigation updates .selected and .list-cursor immediately
// (< 1 ms, before any WebSocket reply) and reconciles on the server snapshot.
test('optimistic cursor highlight moves immediately and reconciles on snapshot', async (t) => {
  const app = await bootApp(t);
  const openList = (sel, action, delta) => ({ ...makeListSnapshot(sel, action, delta), map: false });
  app.socket.receive({ type: 'welcome', role: 'player', gateway: true, snapshot: openList(0, 1, false) });
  app.flushRaf();

  const rows = () => app.elements.get('list-modal').querySelectorAll('.list-row');
  assert.equal(rows().length, 4);
  assert.ok(rows()[0].classList.contains('selected'));

  const press = (key) =>
    app.window.emit('keydown', {
      key,
      code: key,
      ctrlKey: false,
      altKey: false,
      metaKey: false,
      shiftKey: false,
      repeat: false,
      preventDefault() {},
      target: app.elements.get('list-modal'),
    });

  press('ArrowDown');
  assert.ok(!rows()[0].classList.contains('selected'));
  assert.ok(rows()[1].classList.contains('selected'));
  assert.equal(rows()[1].querySelector('.list-cursor').textContent, '»');

  press('End');
  assert.ok(!rows()[1].classList.contains('selected'));
  assert.ok(rows()[3].classList.contains('selected'));

  press('ArrowUp');
  assert.ok(rows()[2].classList.contains('selected'));

  press('Home');
  assert.ok(rows()[0].classList.contains('selected'));

  // Server snapshot reconciles authoritatively (e.g. server says row 2 is selected).
  app.socket.receive({ type: 'snapshot', snapshot: openList(2, 2, true) });
  assert.ok(!rows()[0].classList.contains('selected'));
  assert.ok(rows()[2].classList.contains('selected'));

  // Dialogue letter shortcuts (j/k) must not optimistically move the cursor.
  const dlg = openList(0, 3, true);
  dlg.list.dialogue = { speaker: 'NPC', lines: ['hi'] };
  dlg.list.rows = dlg.list.rows.map((r, i) => ({ ...r, shortcut: ['a', 'j', 'k', 'b'][i] }));
  app.socket.receive({ type: 'snapshot', snapshot: dlg });
  press('j');
  assert.ok(rows()[0].classList.contains('selected'));
});
