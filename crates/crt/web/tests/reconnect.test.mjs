import assert from 'node:assert/strict';
import test from 'node:test';

import { PREFS_STORAGE_KEY, rebindGameplay } from '../protocol.js';

// Exercise the app's own socket, keyboard and history handlers. Keep drawing
// and tileset downloads pending so the test can deliver each frame by hand.
async function client(t, prefs) {
  const sockets = [];
  const timers = new Set();
  let paint;
  const records = new Map();
  if (prefs) records.set(PREFS_STORAGE_KEY, JSON.stringify(prefs));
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
    constructor(url) {
      super();
      this.url = url;
      sockets.push(this);
    }
    open() { this.readyState = Socket.OPEN; this.emit('open'); }
    close(code = 1001) { this.readyState = 3; this.emit('close', { code }); }
    send(text) { this.sent.push(JSON.parse(text)); }
    receive(frame) { this.emit('message', { data: JSON.stringify(frame) }); }
  }
  class Node extends Events {
    dataset = {};
    children = [];
    set textContent(value) { this.children = []; this.text = value; }
    get textContent() { return this.text; }
    appendChild(child) { this.children.push(child); }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(name, value) { (this.attributes ??= {})[name] = value; }
    setPointerCapture() {}
    getContext() {
      return {
        setTransform() {}, fillRect() {}, fillText() {}, beginPath() {}, moveTo() {},
        lineTo() {}, closePath() {}, stroke() {}, strokeRect() {},
      };
    }
    getBoundingClientRect() { return { left: 11, top: 23, width: 480, height: 320 }; }
    contains(target) { return this === target || this.children.some(child => child.contains(target)); }
    focus() { document.activeElement = this; }
    showModal() { this.open = true; }
    close() { this.open = false; }
    scrollIntoView(options) { this.scrolled = options; }
    querySelector(selector) {
      for (const child of this.children) {
        if (selector === '.cs-box.cs-focused [aria-current="true"]' &&
          child.className?.split(' ').includes('cs-box') &&
          child.className?.split(' ').includes('cs-focused')) {
          const hit = child.querySelector('[aria-current="true"]');
          if (hit) return hit;
        }
        if (selector === '[aria-current="true"]' && child.attributes?.['aria-current'] === 'true') return child;
        if (selector === 'input.edit-input' && child.className === 'edit-input') return child;
        if (selector.startsWith('.') && child.className?.split(' ').includes(selector.slice(1))) return child;
        const found = child.querySelector(selector);
        if (found) return found;
      }
      return null;
    }
  }
  const elements = new Map([
    'map-canvas', 'cursor-banner', 'list-modal', 'screen-modal', 'slot-modal', 'goal-panel',
    'question-modal', 'status-banner', 'look-overlay', 'zoom-value', 'role-badge', 'btn-lobby',
  ].map(id => [id, new Node()]));
  const document = Object.assign(new Events(), {
    documentElement: { style: { setProperty() {}, removeProperty() {} } }, body: new Node(), getElementById: id => elements.get(id) ?? null,
    createElement: () => new Node(), createDocumentFragment: () => new Node(),
  });
  const window = Object.assign(new Events(), {
    location: { protocol: 'https:', host: 'test.invalid', search: '?room=lee&role=player&save_id=0123456789abcdef' },
    localStorage: { getItem: key => records.get(key), setItem: (key, value) => records.set(key, value) },
    setTimeout(fn, delay) { fn.delay = delay; timers.add(fn); return fn; },
    clearTimeout(fn) { timers.delete(fn); },
    requestAnimationFrame(fn) { paint = fn; return 1; }, cancelAnimationFrame() { paint = null; },
  });
  const globals = {
    window, document, WebSocket: Socket, fetch: () => new Promise(() => {}),
    HTMLElement: Node, HTMLButtonElement: Node, HTMLInputElement: Node,
    HTMLTextAreaElement: Node, HTMLSelectElement: Node,
  };
  for (const [name, value] of Object.entries(globals)) {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() => old ? Object.defineProperty(globalThis, name, old) : delete globalThis[name]);
  }
  await import('../app.js?' + encodeURIComponent(t.name));
  function open() {
    const socket = sockets.at(-1);
    assert.equal(socket.url, 'wss://test.invalid/ws/room/lee?role=player&save_id=0123456789abcdef');
    socket.open();
    return socket;
  }
  return {
    open, elements, records, timers, window, document,
    paint() { const next = paint; paint = null; next(0); },
    tick(delay = 30) {
      assert.equal(timers.size, 1, 'only one timer may run');
      const [tick] = timers;
      timers.delete(tick);
      assert.equal(tick.delay, delay);
      tick();
    },
    key: (key, fields = {}) => window.emit('keydown', { key, preventDefault() {}, ...fields }),
    restore() {
      window.emit('pagehide', { persisted: true });
      assert.equal(timers.size, 0, 'no route may keep running while the page is hidden');
      window.emit('pageshow', { persisted: true });
      return open();
    },
    reconnect() {
      sockets.at(-1).close();
      assert.equal(timers.size, 1);
      const [retry] = timers;
      timers.delete(retry);
      retry();
      return open();
    },
  };
}

const welcome = (role = 'player', fields = {}) => ({
  type: 'welcome', role, tilesets: [],
  snapshot: {
    language: 'en', mode: 'move', map: true, action: 7, overmap_mini: { kind: 'scenario' },
    scene: { width: 12, height: 12, zone: 'bn/start', floor: 0, cells: [], ids: [], player: { at: { x: 5, y: 4 } } },
    ...fields,
  },
});

/// Opening a menu ends any pinch already captured on the map, even if
/// neither finger moves until after the menu closes.
test('a captured pinch cannot zoom through a menu or resume after it closes', async t => {
  const app = await client(t);
  const socket = app.open();
  socket.receive(welcome());
  const canvas = app.elements.get('map-canvas');
  const width = () => app.elements.get('zoom-value').textContent;
  const finger = (name, pointerId, clientX) => canvas.emit(name, {
    pointerType: 'touch', pointerId, button: 0, clientX, clientY: 100,
  });
  const start = () => {
    finger('pointerdown', 1, 80);
    finger('pointerdown', 2, 120);
  };
  for (const moveBeforeClosing of [true, false]) {
    start();
    app.key('Escape');
    if (moveBeforeClosing) finger('pointermove', 2, 150);
    assert.equal(width(), '32px');
    app.key('Escape');
    finger('pointermove', 2, 200);
    finger('pointerup', 2, 200);
    finger('pointerup', 1, 80);
    assert.equal(width(), '32px');
    assert(!socket.sent.some(frame => frame.type === 'command'));
  }
  start();
  finger('pointermove', 2, 150);
  assert.equal(width(), '64px');
});

/// Drag one pixel past a tile boundary, zoom through the smallest scale
/// and reopen LOOK. The original off-center tile must still be selected.
test('touch pan keeps the same LOOK square after a full zoom cycle', async t => {
  const app = await client(t, { keymap: 'bn' });
  const socket = app.open();
  const frame = welcome();
  const scene = { ...frame.snapshot.scene, width: 240, height: 240, player: { at: { x: 125, y: 124 } },
    window: { origin: [60, 140], padding: 60 } };
  frame.snapshot.scene = scene;
  socket.receive(frame);
  const look = (focus = scene.player.at) => {
    app.key('x');
    const command = focus === scene.player.at ? { cmd: 'panel', id: 'look' } : {
      cmd: 'start_look', origin: [60, 140, 0], at: [focus.x, focus.y], action: 7,
    };
    assert.deepEqual(socket.sent.at(-1).command, command);
    socket.receive({ type: 'snapshot', snapshot: {
      ...frame.snapshot, mode: 'panel', list: { id: 'look', title: 'Look' }, scene: { ...scene, focus },
    } });
    app.key('Escape');
    assert.deepEqual(socket.sent.at(-1).command, { cmd: 'press', key: 'esc' });
    socket.receive({ type: 'snapshot', snapshot: frame.snapshot });
  };
  look();
  const canvas = app.elements.get('map-canvas');
  const finger = (event, x) => canvas.emit(event, {
    pointerType: 'touch', pointerId: 1, button: 0, clientX: x, clientY: 70,
  });
  const drag = (from, to) => {
    finger('pointerdown', from);
    finger('pointermove', to);
    finger('pointerup', to);
  };
  drag(70, 87);
  const west = { x: 124, y: 124 };
  look(west);
  for (const pixels of [64, 128, 8, 16, 32]) {
    app.key('z');
    assert.equal(app.elements.get('zoom-value').textContent, pixels + 'px');
  }
  look(west);
  drag(87, 70);
  look();
  assert.equal(socket.sent.filter(msg => msg.type === 'command').length, 8);
});

function lookFrame() {
  const frame = welcome();
  frame.snapshot = { ...frame.snapshot, mode: 'panel', list: { id: 'look', title: 'Look' },
    scene: { ...frame.snapshot.scene, width: 240, height: 240, window: { origin: [-42, 60], padding: 60 },
      player: { at: { x: 100, y: 100 } }, focus: { x: 100, y: 100 } } };
  return frame;
}

const mouse = (x, y, fields) => ({
  pointerType: 'mouse', pointerId: 1, buttons: 0, clientX: 11 + x, clientY: 23 + y, ...fields,
});

/// Hover a tile, move to the edge and keep the mouse still. The old
/// inspection stays selected and the new center is picked after painting.
test('LOOK edge scrolling changes only the camera and preserves the last hovered tile for e', async t => {
  const app = await client(t);
  const socket = app.open();
  const frame = lookFrame();
  socket.receive(frame);
  const canvas = app.elements.get('map-canvas');
  const move = (...args) => canvas.emit('pointermove', mouse(...args));
  app.paint();
  move(240, 128);
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 100, y: 99 });
  const start = socket.sent.length;
  move(476, 160);
  move(478, 160);
  app.tick();
  app.paint();
  app.tick();
  app.paint();
  assert.equal(socket.sent.length, start, 'no server traffic for a camera pan');
  move(240, 160);
  assert.equal(app.timers.size, 0);
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 103, y: 100 });
  move(0, 1);
  app.tick();
  app.paint();
  app.key('e');
  assert.equal(app.timers.size, 0);
  assert.deepEqual(socket.sent.at(-1).command, { cmd: 'look_at', at: [103, 100], origin: [-42, 60, 0], key: 'e' });
  move(0, 1);
  assert.equal(app.timers.size, 0, 'do not restart while leaving LOOK');
});

/// At the smallest scale the map moves four squares per tick. After
/// reaching the window boundary, another timer must not keep repainting.
test('zoomed-out LOOK stops at the loaded edge and recenters on the reticle when zoomed', async t => {
  const app = await client(t, { edge_scroll: 10, zoom: 0, zoom_steps: 1 });
  const socket = app.open();
  const frame = lookFrame();
  frame.snapshot.scene.width = 113;
  socket.receive(frame);
  const canvas = app.elements.get('map-canvas');
  const move = x => canvas.emit('pointermove', mouse(x, 160));
  app.paint();
  move(479);
  app.tick(10);
  app.tick(10);
  app.tick(10);
  assert.equal(app.timers.size, 0);
  app.paint();
  move(240);
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 112, y: 100 });
  move(1);
  app.tick(10);
  app.paint();
  app.key('z');
  assert.equal(app.timers.size, 0);
  assert.deepEqual(socket.sent.at(-1).command, { cmd: 'look_at', at: [112, 100], origin: [-42, 60, 0], key: ' ' });
  const scene = { ...frame.snapshot.scene, focus: { x: 112, y: 100 } };
  socket.receive({ type: 'snapshot', snapshot: { ...frame.snapshot, scene } });
  app.paint();
  move(240);
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 112, y: 100 });
  move(240 - 16);
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 111, y: 100 });
});

/// Return the pointer to the last acknowledged square while the first
/// zoom is in flight. Details and travel must use the new selection.
test('a fresh LOOK pointer overrides an unacknowledged zoom even on the old focus', async t => {
  for (const key of ['e', 'T', 'Z']) {
    await t.test('after z then ' + key, async t => {
      const app = await client(t);
      const socket = app.open();
      const frame = lookFrame();
      socket.receive(frame);
      const canvas = app.elements.get('map-canvas');
      const move = x => canvas.emit('pointermove', mouse(x, 160));
      const commands = () => socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command);
      const pick = (x, key) => ({ cmd: 'look_at', at: [x, 100], origin: [-42, 60, 0], key });
      app.paint();
      move(240 + 3 * 32);
      app.key('z');
      app.paint();
      assert.deepEqual(commands(), [pick(103, ' ')]);
      move(240 - 3 * 64);
      app.key(key);
      assert.deepEqual(commands(), [pick(103, ' '), pick(100, key === 'Z' ? ' ' : key)]);
      if (key !== 'Z') return;
      const reply = x => {
        const scene = { ...frame.snapshot.scene, focus: { x, y: 100 } };
        socket.receive({ type: 'snapshot', snapshot: { ...frame.snapshot, scene } });
        app.paint();
      };
      reply(103);
      move(240 + 32);
      assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 101, y: 100 });
      reply(100);
      move(240);
      assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 100, y: 100 });
      app.key('T');
      assert.deepEqual(commands().at(-1), { cmd: 'press', key: { char: 'T' } });
    });
  }
});

function pickupFrame({ id = '18446744073709551615', marked = 4, quantity = 0 } = {}) {
  const row = { id, name: 'nail', source: 'ground', category: 'Parts', quantity: '×4',
    weight_mg: 16000, volume_ml: 10, selection: { hotkey: 'a', units: 4, marked },
    pick: { cmd: 'action', id: 'pickup/toggle/' + id } };
  return welcome('player', { mode: 'nearby', map: false, inventory: {
    title: 'Pick up', filter: '', selected: 0, offset: 0, total: 1, rows: [row],
    pickup: { marked, quantity, prefix: null, cargo: null },
  } });
}

/// Keep a quantity draft local until Apply. Delay the response and try a
/// second tap, then deliver a refusal and correct the original mark.
test('touch pickup sends one count for the physical stack and can retry a refusal', async t => {
  const app = await client(t);
  const socket = app.open();
  const screen = app.elements.get('screen-modal');
  const button = cls => screen.querySelector('.pickup-' + cls);
  const commands = () => socket.sent.filter(m => m.type === 'command').map(m => m.command);
  socket.receive(pickupFrame());
  button('quantity').emit('click');
  assert(button('amount')?.open, 'touch must open a quantity control');
  const input = button('count');
  assert.equal(input.inputMode, 'numeric');
  assert.equal(input.value, '4');
  button('less').emit('click');
  button('less').emit('click');
  assert.equal(input.value, '2');
  assert.deepEqual(commands(), []);
  const apply = button('apply');
  apply.emit('click');
  apply.emit('click');
  const pick = { cmd: 'action', id: 'pickup/quantity/18446744073709551615/2' };
  assert.deepEqual(commands(), [pick]);
  // Disabling the last control can move focus to the page. These keys
  // must not confirm, cancel or navigate the list behind the dialog.
  for (const key of ['Enter', 'Escape', 'ArrowDown']) app.key(key);
  assert.deepEqual(commands(), [pick]);
  socket.receive({ type: 'refused', code: 'not_now', snapshot: pickupFrame().snapshot });
  apply.emit('click');
  assert.deepEqual(commands(), [pick], 'a detached control cannot submit');
  button('quantity').emit('click');
  assert.equal(button('count').value, '4');
  button('less').emit('click');
  button('apply').emit('click');
  assert.deepEqual(commands(), [pick, { ...pick, id: 'pickup/quantity/18446744073709551615/3' }]);
  socket.receive({ type: 'snapshot', reply: 'done', snapshot: pickupFrame({ marked: 3 }).snapshot });
  assert(!button('amount')?.open);
  app.key('ArrowDown');
  assert.deepEqual(commands().at(-1), { cmd: 'action', id: 'pickup/key/j' });
});

/// A touch draft starts with the pending keyboard count. Invalid input,
/// Cancel and replacing the stack under an old dialog must send no command.
test('pickup validates the draft and drops it on cancel or a changed item', async t => {
  const app = await client(t);
  const socket = app.open();
  const screen = app.elements.get('screen-modal');
  const button = cls => screen.querySelector('.pickup-' + cls);
  socket.receive(pickupFrame({ quantity: 2 }));
  button('quantity').emit('click');
  const input = button('count');
  assert.equal(input.value, '2');
  for (const value of ['', '0', '5', '-1', '2.5', '2e0', ' 1']) {
    input.value = value;
    input.emit('input');
    assert(button('apply').disabled, value);
    button('apply').emit('click');
  }
  input.value = '1';
  input.emit('input');
  assert(button('less').disabled);
  for (let i = 0; i < 3; i++) button('more').emit('click');
  assert.equal(input.value, '4');
  assert(button('more').disabled);
  button('cancel').emit('click');
  assert(!button('amount').open);
  socket.receive({ type: 'snapshot', reply: 'done', snapshot: pickupFrame().snapshot });
  button('quantity').emit('click');
  button('less').emit('click');
  const old = button('apply');
  socket.receive({ type: 'snapshot', reply: 'done', snapshot: pickupFrame({ id: '2' }).snapshot });
  old.emit('click');
  assert.deepEqual(socket.sent.filter(m => m.type === 'command'), []);
});

/// A pending direction also moves the cursor. A held zoom with no
/// new pointer input must leave that move in the server's hands.
test('LOOK distinguishes a fresh pointer from a held zoom after a direction', async t => {
  const app = await client(t);
  const socket = app.open();
  socket.receive(lookFrame());
  app.paint();
  app.key('ArrowRight');
  app.key('z');
  app.key('z', { repeat: true });
  app.paint();
  const commands = () => socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command);
  assert.equal(commands().length, 1);
  app.elements.get('map-canvas').emit('pointermove', mouse(240, 160));
  app.key('e');
  assert.deepEqual(commands()[1], { cmd: 'look_at', at: [100, 100], origin: [-42, 60, 0], key: 'e' });
});

/// A stationary mouse cannot reclaim the view after keyboard, touch,
/// cancellation, blur, hiding the page, opening a menu or reconnecting.
test('LOOK edge scrolling ends with the active gesture and respects the speed option', async t => {
  const app = await client(t, { edge_scroll: 100, fixed_camera: true });
  const socket = app.open();
  const canvas = app.elements.get('map-canvas');
  const frame = lookFrame();
  const move = fields => canvas.emit('pointermove', mouse(479, 319, fields));
  socket.receive(frame);
  app.paint();
  for (const fields of [{ pointerType: 'touch' }, { pointerType: 'pen' }, { buttons: 1 }]) {
    move(fields);
    assert.equal(app.timers.size, 0);
  }
  document.hidden = true;
  move();
  document.hidden = false;
  document.hasFocus = () => false;
  move();
  assert.equal(app.timers.size, 0, 'ignore a hidden tab or an inactive window');
  document.hasFocus = () => true;
  canvas.emit('pointermove', mouse(240, 160));
  for (const cancel of [
    () => canvas.emit('pointerleave'), () => canvas.emit('pointercancel', mouse(479, 319)),
    () => window.emit('blur'), () => document.emit('visibilitychange'), () => window.emit('resize'),
    () => app.key('Z'), () => canvas.emit('wheel', { deltaY: -1, preventDefault() {} }),
    () => { app.key('F1'); app.key('F1'); },
  ]) {
    move();
    app.tick(100);
    cancel();
    assert.equal(app.timers.size, 0);
  }
  move();
  canvas.emit('pointerdown', mouse(479, 319, { button: 0, buttons: 1 }));
  move({ clientX: 10, buttons: 1 });
  canvas.emit('pointerup', mouse(10, 319, { button: 0 }));
  assert.equal(app.timers.size, 0);
  move();
  app.restore().receive(welcome());
  move();
  assert.equal(app.timers.size, 0, 'ordinary map movement has no edge timer');
});

/// A disabled edge is a normal inspection target. It must not eat a
/// hover or arm an interval in a scenario, including after a zoom.
test('disabling edge scrolling lets LOOK inspect the entire canvas', async t => {
  const app = await client(t, { edge_scroll: -1 });
  const socket = app.open();
  socket.receive(lookFrame());
  app.paint();
  app.elements.get('map-canvas').emit('pointermove', mouse(479, 160));
  assert.deepEqual(socket.sent.at(-1), { type: 'inspect', x: 107, y: 100 });
  assert.equal(app.timers.size, 0);
});

/// A saved key swap still applies after the handshake. If access expires
/// during the next one, offer a return to the lobby and stop all retries.
test('reconnect keeps custom keys and respects a revoked room session', async t => {
  const app = await client(t, { bindings: { zoom_in: 'e', examine: 'z' } });
  app.open().receive(welcome());
  const second = app.reconnect();
  second.receive(welcome());
  app.key('e');
  assert.equal(app.elements.get('zoom-value').textContent, '64px');
  app.key('z');
  assert.deepEqual(second.sent.at(-1), { type: 'command', command: { cmd: 'action', id: 'examine' } });
  const revoked = app.reconnect();
  revoked.close(4401);
  app.key('z');
  assert.deepEqual(revoked.sent, []);
  assert.equal(app.timers.size, 0);
  const [end] = document.body.children;
  assert.equal(end.className, 'session-ended');
  assert.equal(end.children.at(-1).textContent, 'Back to Lobby');
});

/// The old map can remain visible between the transport opening and the
/// new role arriving. Never send a command from it, including after Back.
test('a new socket waits for its own welcome before accepting gameplay', async t => {
  const app = await client(t);
  const first = app.open();
  app.key('e');
  assert.deepEqual(first.sent, []);
  first.receive(welcome());
  app.key('z');
  const saved = app.records.get(PREFS_STORAGE_KEY);
  assert(saved);
  app.key('e');
  const examine = { type: 'command', command: { cmd: 'action', id: 'examine' } };
  assert.deepEqual(first.sent.at(-1), examine);

  const second = app.reconnect();
  app.key('e');
  assert.deepEqual(second.sent, []);
  second.receive(welcome('player', { status: { route: { moving: true, steps: [] } } }));
  app.key('e');
  assert.deepEqual(second.sent.at(-1), examine);

  const watch = app.restore();
  app.key('e');
  assert.deepEqual(watch.sent, []);
  watch.receive(welcome('watch'));
  app.key('e');
  app.key('z');
  assert.deepEqual(watch.sent, [{ type: 'inspect', x: 5, y: 4 }]);
  assert.equal(app.records.get(PREFS_STORAGE_KEY), saved);
});

/// Holding a direction through a door prompt and a reconnect must not
/// immediately walk through the door. A fresh press must work even if
/// the old keyup happened while a different tab had focus.
test('a prompt answer stays consumed across reconnect and history restore', async t => {
  const app = await client(t);
  let socket = app.open();
  for (const restart of [app.reconnect, app.restore]) {
    socket.receive(welcome('player', { mode: 'open' }));
    const direction = { code: 'ArrowRight' };
    app.key('ArrowRight', direction);
    assert.equal(socket.sent.at(-1)?.type, 'command');
    window.emit('blur', {});
    socket = restart();
    socket.receive(welcome());
    const before = socket.sent.length;
    assert(socket.sent.every(frame => frame.type === 'inspect'));
    app.key('ArrowRight', { ...direction, repeat: true });
    assert.equal(socket.sent.length, before);
    app.key('ArrowRight', direction);
    assert.equal(socket.sent.at(-1)?.type, 'command');
    assert.equal(socket.sent.length, before + 1);
  }
});

const center = [6, 4, 0];
const travelMap = (serial, path, confirm) => welcome('player', {
  mode: 'overmap', map: false, map_notes: {
    center, player: [5, 4, 0], entries: [], travel: { serial, path, confirm },
    mark_cells: [{ at: center, known: true }],
  },
  screen: { title: [{ text: 'OVERMAP  (6,4) Z0' }], body: [
    { line: [{ text: '@', fg: 221 }, { text: 'F', fg: 2, bg: 4 }, { text: 'F', fg: 2 }] },
    { line: [{ text: 'm / Esc  Close map' }] },
  ] },
});

function scrollChart(at) {
  const frame = travelMap(8, [], false);
  Object.assign(frame.snapshot.map_notes, { center: at, explored: [], path: [] });
  frame.snapshot.screen.body = [
    ...Array.from({ length: 15 }, () => ({ line: [{ text: 'F'.repeat(31), fg: 2 }] })),
    frame.snapshot.screen.body.at(-1),
  ];
  return frame;
}

/// The server owns the overmap center. A redraw may replace the entire
/// chart while the mouse stays still, but only one pan may be in flight.
test('overmap edge scrolling waits for the matching chart and never queues travel or marks', async t => {
  const app = await client(t);
  const socket = app.open();
  const modal = app.elements.get('screen-modal');
  const commands = () => socket.sent.filter(message => message.type === 'command').map(m => m.command);
  const move = fields => modal.emit('pointermove', mouse(479, 1, { target: modal.querySelector('.om-viewport'), ...fields }));
  const update = at => socket.receive({ type: 'snapshot', snapshot: scrollChart(at).snapshot });
  socket.receive(scrollChart(center));
  move();
  app.tick();
  const northEast = [10, 0, 0];
  assert.deepEqual(commands(), [{ cmd: 'map_note', at: northEast, action: { op: 'inspect', center, size: [31, 15] } }]);
  update(center);
  assert.equal(app.timers.size, 0, 'a delayed copy of the old map is not an acknowledgement');
  update(northEast);
  app.tick();
  assert.deepEqual(commands().at(-1), {
    cmd: 'map_note', at: [12, -2, 0], action: { op: 'inspect', center: northEast, size: [31, 15] },
  });
  move();
  for (const key of ['W', 'N', 'E', 'P', 'c', '/']) app.key(key);
  assert.equal(commands().length, 2);
  assert.equal(modal.querySelector('.om-note-dialog'), null);
  update([12, -2, 0]);
  assert.equal(app.timers.size, 0, 'the interrupted edge cannot restart on a late reply');
  app.key('W');
  assert.deepEqual(commands().at(-1), { cmd: 'map_note', at: [12, -2, 0], action: { op: 'travel', serial: 8 } });
  move();
  assert.equal(app.timers.size, 0, 'no pan while W is in flight');
  socket.receive({ type: 'snapshot', snapshot: travelMap(9, [center], true).snapshot });
  move();
  assert.equal(app.timers.size, 0, 'a travel question owns the chart');
});

/// Cancel an automatic pan after it was sent. Deliver its reply on
/// either side of Esc and reconnect, and run an already queued timer.
test('a retired overmap timer and old socket cannot scroll a reopened map', async t => {
  const app = await client(t);
  const socket = app.open();
  const modal = app.elements.get('screen-modal');
  const move = fields => modal.emit('pointermove', mouse(1, 160, { target: modal.querySelector('.om-viewport'), ...fields }));
  const reply = at => socket.receive({ type: 'snapshot', snapshot: scrollChart(at).snapshot });
  socket.receive(scrollChart(center));
  for (const cancel of ['pointerleave', 'pointerdown', 'pointercancel', 'wheel']) {
    move();
    assert.equal(app.timers.size, 1);
    modal.emit(cancel);
    assert.equal(app.timers.size, 0);
  }
  for (const fields of [{ pointerType: 'touch' }, { buttons: 1 }, { target: modal.querySelector('.overmap-legend') }]) {
    move(fields);
    assert.equal(app.timers.size, 0);
  }
  move();
  const [retired] = app.timers;
  app.key('z');
  move();
  assert.equal(app.timers.size, 0, 'wait while the keyboard zoom is in flight');
  reply(center);
  move();
  app.tick();
  app.key('Escape');
  reply([2, 4, 0]);
  assert.equal(app.timers.size, 0, 'the last pan response must not undo Esc');
  socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
  reply([-30, 12, 1]);
  move();
  retired();
  assert.equal(app.timers.size, 1);
  app.tick();
  assert.deepEqual(socket.sent.at(-1).command.at, [-34, 12, 1]);
  const second = app.reconnect();
  second.receive(scrollChart([5, -2, 0]));
  reply([-34, 12, 1]);
  assert.equal(app.timers.size, 0);
  move();
  app.tick();
  assert.deepEqual(second.sent.at(-1).command, {
    cmd: 'map_note', at: [1, -2, 0], action: { op: 'inspect', center: [5, -2, 0], size: [31, 15] },
  });
  second.receive({ type: 'refused', code: 'not_now', snapshot: scrollChart([5, -2, 0]).snapshot });
  assert.equal(app.timers.size, 0, 'do not retry a rejected pan');
  app.key('E');
  assert.deepEqual(second.sent.at(-1).command, { cmd: 'map_note', at: [5, -2, 0], action: { op: 'toggle_explored' } });
});

/// Repeat pan and zoom on the chart, close it without releasing either
/// key and deliver the next repeats before and after the server reply.
test('ordinary overmap exits consume held pan and zoom until release or a fresh press', async t => {
  const app = await client(t);
  const socket = app.open();
  const width = () => app.elements.get('zoom-value').textContent;
  const commands = () => socket.sent.filter(frame => frame.type === 'command').map(frame => frame.command);
  const pan = { code: 'ArrowRight' };
  const zoom = { code: 'KeyZ', isComposing: true };
  const held = (repeat = true) => {
    app.key('ArrowRight', { ...pan, repeat });
    app.key('Process', { ...zoom, repeat });
  };
  const chart = travelMap(3, [], false);
  delete chart.snapshot.map_notes.travel;
  socket.receive(chart);
  for (const exit of ['Escape', 'm', 'touch']) {
    const start = commands().length;
    held(false);
    socket.receive({ type: 'snapshot', snapshot: chart.snapshot });
    held();
    const pair = [{ cmd: 'press', key: 'right' }, { cmd: 'press', key: { char: 'z' } }];
    assert.deepEqual(commands().slice(start), [...pair, ...pair]);
    assert.equal(width(), '32px');
    if (exit === 'touch') app.elements.get('screen-modal').querySelector('.modal-footer').children.at(-1).emit('click');
    else app.key(exit);
    assert.equal(commands().length, start + 5);
    held();
    assert.equal(commands().length, start + 5, 'the exit is still in flight');
    socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
    held();
    assert.equal(commands().length, start + 5, 'the survivor must not walk');
    assert.equal(width(), '32px');
    window.emit('keyup', pan);
    app.key('ArrowRight', { ...pan, repeat: true });
    assert.deepEqual(commands().at(-1), pair[0]);
    assert.equal(commands().length, start + 6);
    app.key('z', { code: 'KeyZ' });
    assert.equal(width(), '64px', 'a fresh keydown recovers a missed keyup');
    app.key('Z', { code: 'KeyZ', shiftKey: true });
    assert.equal(width(), '32px');
    window.emit('keyup', zoom);
    socket.receive({ type: 'snapshot', snapshot: chart.snapshot });
  }
});

/// Scrolling V remains repeatable in V. A close button, Escape, travel
/// and an unsolicited return must not turn the same key into movement.
test('nearby list scrolling ends before another map can accept a direction', async t => {
  const app = await client(t);
  const socket = app.open();
  const commands = () => socket.sent.filter(frame => frame.type === 'command').map(frame => frame.command);
  const pick = { cmd: 'choose', panel: 'listitems', row: 81, action: 'T' };
  const nearby = welcome('player', {
    map: false, mode: 'panel', scrollable: true,
    list: { id: 'listitems', title: 'Items', rows: [{ id: 81, selected: true, enabled: true, cells: ['Rock'] }],
      actions: [{ key: 'T', label: 'Travel', pick }], nearby: { at: { x: 7, y: 5 } } },
  });
  socket.receive(nearby);
  for (const [key, code, exit] of [
    ['ArrowDown', 'ArrowDown', 'Escape'], ['j', 'KeyJ', 'touch'],
    ['2', 'Digit2', 'T'], ['ArrowDown', 'Numpad2', 'server'],
  ]) {
    const scroll = repeat => app.key(key, { code, repeat });
    const start = commands().length;
    scroll(false);
    socket.receive({ type: 'snapshot', snapshot: nearby.snapshot });
    scroll(true);
    assert.deepEqual(commands().slice(start), Array(2).fill({ cmd: 'press', key: 'down' }));
    if (exit === 'touch') app.elements.get('list-modal').querySelector('.modal-footer').children.at(-1).emit('click');
    else if (exit !== 'server') app.key(exit);
    if (exit === 'T') assert.deepEqual(commands().at(-1), pick);
    const count = start + (exit === 'server' ? 2 : 3);
    if (exit !== 'server') scroll(true);
    assert.equal(commands().length, count, 'waiting for ' + exit);
    socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
    scroll(true);
    assert.equal(commands().length, count, exit);
    if (exit === 'T' || exit === 'Escape') {
      window.emit('keyup', { code });
      scroll(true);
    } else scroll(false);
    assert.equal(commands().length, count + 1, 'new movement key after ' + exit);
    window.emit('keyup', { code });
    socket.receive({ type: 'snapshot', snapshot: nearby.snapshot });
  }
});

/// A delayed W can replace the whole chart. Do not start a draft it
/// would discard, or submit the same revision again while waiting.
test('a pending travel request guards keyboard and touch until a reply or reconnect', async t => {
  const app = await client(t, { keymap: 'bn' });
  const socket = app.open();
  const preview = travelMap(7, [center], false);
  socket.receive(preview);
  const modal = app.elements.get('screen-modal');
  const route = () => modal.querySelector('.om-travel');
  const search = () => modal.querySelector('.om-search-open').emit('click');
  const dialog = () => modal.querySelector('.om-note-dialog');
  app.key('W');
  app.key('W');
  route().emit('click');
  assert.equal(socket.sent.filter(msg => msg.type === 'command').length, 1);
  assert(route().disabled);
  app.key('/');
  assert.equal(dialog(), null);
  socket.receive({ type: 'snapshot', snapshot: preview.snapshot });
  assert(route().disabled);
  search();
  assert.equal(dialog(), null);
  socket.receive({ type: 'refused', code: 'not_now', snapshot: preview.snapshot });
  assert(!route().disabled);
  route().emit('click');
  assert.equal(socket.sent.filter(msg => msg.type === 'command').length, 2);
  app.key('N');
  assert.equal(dialog(), null);
  app.reconnect().receive(preview);
  assert(!route().disabled);
  search();
  assert(dialog().open);
});

/// Rebind both zoom keys, then accept by touch between key repeats. The
/// keys held on the overmap must wait for release before moving or zooming.
test('travel consumes held overmap keys before restoring gameplay bindings', async t => {
  const first = rebindGameplay({}, 'zoom_in', 'e');
  const { bindings } = rebindGameplay(first.bindings, 'zoom_out', 'W');
  const app = await client(t, { keymap: 'bn', bindings });
  const socket = app.open();
  const width = () => app.elements.get('zoom-value').textContent;
  const commands = () => socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command);
  const ime = { isComposing: true, code: 'KeyW', shiftKey: true };
  socket.receive(travelMap(1, [center], false));
  for (const key of ['z', 'Z']) {
    app.key(key, { code: 'KeyZ', shiftKey: key === 'Z' });
    assert.deepEqual(commands().at(-1), { cmd: 'press', key: { char: key } });
  }
  app.key('ArrowRight', { code: 'ArrowRight' });
  app.key('e', { code: 'KeyE' });
  app.key('Process', ime);
  assert.deepEqual(commands().at(-1), { cmd: 'map_note', at: center, action: { op: 'travel', serial: 1 } });
  assert.equal(width(), '32px');
  socket.receive({ type: 'snapshot', snapshot: travelMap(2, [center], true).snapshot });
  const modal = app.elements.get('screen-modal');
  modal.querySelector('.om-note-actions').children[0].emit('click');
  assert.equal(commands().at(-1).action.yes, true);
  socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
  const count = commands().length;
  app.key('Process', { ...ime, repeat: true });
  assert.equal(width(), '32px');
  app.key('e', { code: 'KeyE', repeat: true });
  assert.equal(width(), '32px');
  app.key('ArrowRight', { code: 'ArrowRight', repeat: true });
  assert.equal(commands().length, count);
  for (const code of ['KeyW', 'KeyE', 'KeyZ', 'ArrowRight']) window.emit('keyup', { code });
  app.key('Process', { ...ime, repeat: true });
  assert.equal(width(), '16px');
  app.key('e', { code: 'KeyE', repeat: true });
  assert.equal(width(), '32px');
  app.key('ArrowRight', { code: 'ArrowRight', repeat: true });
  assert.equal(commands().length, count + 1);
  app.key('z', { code: 'KeyZ' });
  app.key('Z', { code: 'KeyZ', shiftKey: true });
  assert.deepEqual(commands().slice(-2), [{ cmd: 'action', id: 'examine' }, { cmd: 'action', id: 'wear' }]);
});

/// Pause the real stride timer during an overmap stop question. Keep No
/// focused across redraws and never send an old button's answer twice.
test('overmap stop asks once and resumes the same route only after No', async t => {
  const app = await client(t, { keymap: 'bn' });
  const socket = app.open();
  const frame = confirm_stop => welcome('player', { status: {
    route: { moving: confirm_stop == null, confirm_stop, stop_question: `Stop ${confirm_stop}?`, steps: [{ x: 4, y: 4 }] },
  } });
  const show = serial => socket.receive({ type: 'snapshot', snapshot: frame(serial).snapshot });
  const dialog = () => app.elements.get('screen-modal').querySelector('.om-travel-dialog');
  const commands = () => socket.sent.filter(m => m.type === 'command').map(m => m.command);
  socket.receive(frame());
  assert.equal(app.timers.size, 1);
  app.key('Escape');
  assert.deepEqual(commands(), [{ cmd: 'stop' }]);
  assert.equal(app.timers.size, 0);
  show(7);
  const first = dialog();
  assert(first?.open);
  assert.equal(first.querySelector('.dialog-title').textContent, 'Stop 7?', 'the server names the reason');
  const [yes, no] = first.querySelector('.om-note-actions').children;
  assert.equal(document.activeElement, no);
  show(7);
  assert.equal(dialog(), first);
  assert.equal(app.timers.size, 0);
  no.emit('click');
  yes.emit('click');
  assert.deepEqual(commands().slice(1), [{ cmd: 'answer_stop', serial: 7, yes: false }]);
  assert.equal(app.timers.size, 0);
  show();
  assert.equal(first.open, false);
  assert.equal(dialog(), null);
  assert.equal(app.timers.size, 1);
  app.key('Escape');
  show(8);
  yes.emit('click');
  dialog().emit('keydown', {
    key: 'Y', code: 'KeyY', shiftKey: true, preventDefault() {}, stopPropagation() {},
  });
  assert.deepEqual(commands().slice(2), [{ cmd: 'stop' }, { cmd: 'answer_stop', serial: 8, yes: true }]);
  socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
  assert.equal(dialog(), null);
  assert.equal(app.timers.size, 0);
  app.key('y', { code: 'KeyY', repeat: true });
  assert.equal(commands().length, 4, 'holding the answer must not move diagonally');
});

/// Deliver a travel question to the actual client, disconnect while it
/// is open and make sure the answer cannot become a movement on return.
test('travel confirmation waits for a welcome and consumes a held answer across the map change', async t => {
  const app = await client(t, { keymap: 'bn' });
  const first = app.open();
  const command = action => ({ type: 'command', command: { cmd: 'map_note', at: center, action } });
  first.receive(travelMap(0, [], false));
  app.key('W');
  assert.deepEqual(first.sent.at(-1), command({ op: 'travel', serial: 0 }));
  first.receive({ type: 'snapshot', snapshot: travelMap(1, [center], false).snapshot });
  const modal = app.elements.get('screen-modal');
  modal.querySelector('.om-travel').emit('click');
  assert.deepEqual(first.sent.at(-1), command({ op: 'travel', serial: 1 }));
  const prompt = travelMap(2, [center], true);
  app.key('F1');
  first.receive({ type: 'snapshot', snapshot: prompt.snapshot });
  const dialog = () => modal.querySelector('.om-travel-dialog');
  assert.equal(dialog(), null, 'Help keeps its focus until it closes');
  app.key('Escape');
  const original = dialog();
  const key = (target = dialog()) => target.emit('keydown', {
    key: 'Process', code: 'KeyY', shiftKey: true, isComposing: true, keyCode: 229,
    preventDefault() {}, stopPropagation() {},
  });
  const next = app.reconnect();
  key();
  assert.deepEqual(next.sent, []);
  next.receive(prompt);
  assert.equal(original.open, false);
  key(original);
  assert(!next.sent.some(frame => frame.type === 'command'));
  key();
  assert.deepEqual(next.sent.at(-1), command({ op: 'travel_answer', serial: 2, yes: true }));
  const rejected = dialog();
  next.receive({ type: 'snapshot', snapshot: prompt.snapshot });
  key();
  assert.equal(next.sent.filter(frame => frame.type === 'command').length, 1);
  next.receive({ type: 'refused', code: 'not_now', snapshot: prompt.snapshot });
  assert.equal(rejected.open, false);
  assert.equal(document.activeElement, dialog().querySelector('.om-note-actions').children[1]);
  key();
  assert.equal(next.sent.filter(frame => frame.type === 'command').length, 2);
  const submitted = dialog();
  const restored = app.restore();
  restored.receive(prompt);
  assert.equal(submitted.open, false);
  const no = dialog().querySelector('.om-note-actions').children[1];
  assert.equal(document.activeElement, no);
  assert(!no.disabled);
  key();
  assert.deepEqual(restored.sent.at(-1), command({ op: 'travel_answer', serial: 2, yes: true }));
  restored.receive({ type: 'snapshot', snapshot: welcome().snapshot });
  assert.equal(dialog(), null);
  const before = restored.sent.length;
  app.key('y', { code: 'KeyY', repeat: true });
  assert.equal(restored.sent.length, before);
  app.key('y', { code: 'KeyY' });
  assert.equal(restored.sent.length, before + 1);
});

async function recipeFilter(t, filter = '') {
  const app = await client(t, { keymap: 'bn' });
  const socket = app.open();
  const modal = app.elements.get('screen-modal');
  modal.querySelectorAll = () => [];
  const recipes = { tabs: [], subcategories: [], rows: [], filter, total: 0 };
  const frame = welcome('player', { mode: 'crafting', map: false, editing: true, recipes });
  socket.receive(frame);
  await Promise.resolve();
  return { app, socket, modal, frame, field: modal.querySelector('.recipe-search') };
}

/// Open the recipe filter without clicking. The browser needs a focused
/// field to paste or compose Korean, and Enter during composition must
/// leave the filter open until the player submits the finished text.
test('the recipe filter accepts Korean input as soon as it opens', async t => {
  const { socket, modal, frame, field } = await recipeFilter(t);
  assert.equal(document.activeElement, field);
  const enter = extra => field.emit('keydown', { key: 'Enter', preventDefault() {}, stopPropagation() {}, ...extra });
  field.emit('compositionstart');
  field.value = '못';
  field.emit('input');
  socket.receive({ type: 'snapshot', snapshot: frame.snapshot });
  assert.equal(modal.querySelector('.recipe-search'), field);
  enter({ isComposing: true, keyCode: 229 });
  field.emit('compositionend');
  assert.equal(modal.querySelector('.edit-count').textContent, '3/64');
  assert(!socket.sent.some(msg => msg.type === 'command'));
  enter();
  assert.deepEqual(socket.sent.at(-1).command, { cmd: 'submit_edit', editor: 'crafting', previous: '', text: '못' });
});

/// A plain letter at the end of the current filter updates the results
/// immediately. The browser still owns a paste and edits to its local draft.
test('the focused recipe filter keeps live desktop typing', async t => {
  const { app, socket, field } = await recipeFilter(t, 'nail');
  const key = (key, extra = {}) => app.key(key, { target: field, ...extra });
  field.selectionStart = field.selectionEnd = 4;
  key('v', { ctrlKey: true });
  key('Process', { isComposing: true, code: 'KeyA' });
  field.selectionStart = 0;
  key('x');
  field.selectionStart = field.selectionEnd = 2;
  key('a');
  field.value = '못';
  field.selectionStart = field.selectionEnd = 1;
  key('a');
  field.value = 'nail';
  field.selectionStart = field.selectionEnd = 4;
  key('b');
  // Submit before the server echoes the letter. Keep it in the final query.
  field.emit('keydown', { key: 'Enter', preventDefault() {}, stopPropagation() {} });
  assert.deepEqual(socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command), [
    { cmd: 'press', key: { char: 'b' } },
    { cmd: 'press', key: 'enter' },
  ]);
});

/// A delayed Escape closes the filter. Sending a raw Enter behind it
/// would activate the first recipe instead of submitting a text field.
test('an unanswered recipe cancellation does not turn Enter into a craft command', async t => {
  const { socket, field } = await recipeFilter(t);
  const key = key => field.emit('keydown', { key, preventDefault() {}, stopPropagation() {} });
  key('Escape');
  key('Enter');
  assert.deepEqual(socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command), [{ cmd: 'back' }]);
});

/// A submit between reconnect and welcome must leave the draft editable.
/// Only a fresh Enter in the restored editor may send the replacement.
test('a pending editor survives reconnect without replaying Enter', async t => {
  const app = await client(t);
  const edit = { editor: 'chat/say', text: '기존', label: 'Say', limit: 512, char_limit: 128 };
  const frame = welcome('player', {
    mode: 'panel', map: false, editing: true, list: { id: 'chat', title: 'Chat', rows: [], edit },
  });
  const field = () => app.elements.get('list-modal').querySelector('input.edit-input');
  const submit = () => field().emit('keydown', { key: 'Enter', preventDefault() {}, stopPropagation() {} });
  app.open().receive(frame);
  await Promise.resolve();
  field().value = '보내지 않은 문장';
  const second = app.reconnect();
  await Promise.resolve();
  submit();
  assert.deepEqual(second.sent, []);
  second.receive(frame);
  await Promise.resolve();
  assert.equal(field().value, '보내지 않은 문장');
  assert.equal(second.sent.some(msg => msg.type === 'command'), false);
  submit();
  assert.deepEqual(second.sent.at(-1), {
    type: 'command',
    command: { cmd: 'submit_edit', editor: edit.editor, previous: edit.text, text: '보내지 않은 문장' },
  });
});

/// Exercise the actual app dispatcher across a mount change and an exit.
/// Diagram zoom must never update the map zoom or the saved preferences.
test('vehicle plan zoom and held keys stay inside the inspection panel', async t => {
  const app = await client(t, { keymap: 'bn' });
  const socket = app.open();
  const panel = 'vehicle-inspection';
  const choose = (row, action) => ({ cmd: 'choose', panel, row, action });
  const inspection = selected => welcome('player', {
    mode: 'panel', map: false, list: {
      id: panel, title: 'Vehicle', rows: [101, 205].map(id => ({
        id, enabled: true, selected: id === selected, command: choose(id, ' '),
      })),
      actions: [{ key: 'r', label: 'Repair', pick: choose(selected, 'r') }],
      vehicle_plan: { name: 'Car', summary: [], mounts: [101, 205].map((row, x) =>
        ({ x, y: 0, row, symbol: 'o', condition: 50, parts: [] })) },
    },
  });
  socket.receive(inspection(101));
  const prefs = app.records.get(PREFS_STORAGE_KEY);
  const scale = () => app.elements.get('list-modal').querySelector('.vehicle-grid')?.dataset.zoom;
  const width = () => app.elements.get('zoom-value').textContent;
  const commands = () => socket.sent.filter(msg => msg.type === 'command').map(msg => msg.command);
  assert.equal(scale(), '100');
  app.key('Process', { code: 'KeyZ', isComposing: true });
  assert.equal(scale(), '200');
  app.key('z', { code: 'KeyZ', repeat: true });
  assert.equal(scale(), '400');
  app.key('Z', { code: 'KeyZ', shiftKey: true });
  assert.equal(scale(), '200');
  assert.equal(width(), '32px');
  assert.deepEqual(commands(), []);
  app.key('ArrowRight', { code: 'ArrowRight' });
  assert.deepEqual(commands(), [choose(205, ' ')]);
  socket.receive({ type: 'snapshot', snapshot: inspection(205).snapshot });
  assert.equal(scale(), '200');
  app.key('r', { code: 'KeyR' });
  app.key('r', { code: 'KeyR', repeat: true });
  assert.deepEqual(commands(), [choose(205, ' '), choose(205, 'r')]);
  app.key('Escape');
  assert.deepEqual(commands().at(-1), { cmd: 'press', key: 'esc' });
  socket.receive({ type: 'snapshot', snapshot: welcome().snapshot });
  assert.equal(scale(), undefined);
  app.key('z', { code: 'KeyZ', repeat: true });
  app.key('ArrowRight', { code: 'ArrowRight', repeat: true });
  assert.equal(width(), '32px');
  assert.equal(commands().length, 3);
  assert.equal(app.records.get(PREFS_STORAGE_KEY), prefs);
  window.emit('keyup', { code: 'KeyZ' });
  app.key('z', { code: 'KeyZ' });
  assert.equal(width(), '64px');
});

/// A street seen in full. A crate stands on it, and water beyond the end.
function streetFrame(fields = {}) {
  const frame = welcome('player', { hud: { pace: { by: 'walking' } }, actions: [{ key: 'o', label: 'Open' }], ...fields });
  const cells = [];
  for (let x = 90; x < 112; x += 1) {
    cells.push({ seen: 'shown', at: { x, y: 100 }, terrain: { id: x === 111 ? 1 : 0, glyph: '.' } });
  }
  frame.snapshot.scene = { ...frame.snapshot.scene, width: 240, height: 240, window: { origin: [-42, 60], padding: 60 },
    ids: ['t_street', 't_water'], looks: { t_street: { color: 7, walk: true }, t_water: { color: 4 } },
    cells, player: { at: { x: 100, y: 100 } } };
  return frame;
}

/// Answer a step the way the server does: a delta that names what it left out.
const stepReply = (frame, x, fields = {}) => ({ type: 'snapshot', snapshot: {
  ...frame.snapshot, action: frame.snapshot.action + x, actions: undefined, overmap_mini: undefined,
  same: ['actions', 'overmap_mini'], ...fields,
  scene: { ...frame.snapshot.scene, delta: true, ids: undefined, looks: undefined, cells: [], player: { at: { x, y: 100 } } },
} });

/// The square in the middle of the view is the one that the survivor is drawn
/// on. A click there names it, so the test can tell where that is.
function drawnAt(app, socket) {
  app.paint();
  const canvas = app.elements.get('map-canvas');
  canvas.emit('pointerdown', mouse(240, 160, { button: 0, buttons: 1 }));
  canvas.emit('pointerup', mouse(240, 160, { button: 0 }));
  const { command } = socket.sent.at(-1);
  assert.equal(command.cmd, 'map_click');
  return command.at[0];
}

/// Over a distant connection a step appears with the key press, and late
/// replies confirm it without moving the picture back.
test('steps are drawn at once and each reply confirms one of them', async t => {
  const app = await client(t);
  const socket = app.open();
  const frame = streetFrame();
  socket.receive(frame);
  app.paint();
  app.key('l');
  app.key('ArrowRight');
  app.key('l');
  socket.receive(stepReply(frame, 101));
  assert.equal(drawnAt(app, socket), 103);
  socket.receive(stepReply(frame, 102));
  socket.receive(stepReply(frame, 103));
  assert.equal(drawnAt(app, socket), 103);
});

/// Safe mode refuses a step. The picture returns to the survivor and no
/// longer runs ahead, until a step succeeds again.
test('a refused step returns the view and stops guessing until one succeeds', async t => {
  const app = await client(t);
  const socket = app.open();
  const frame = streetFrame();
  socket.receive(frame);
  app.paint();
  app.key('l');
  socket.receive({ ...stepReply(frame, 100), type: 'refused', code: 'not_now' });
  app.key('l');
  app.key('l');
  socket.receive(stepReply(frame, 101));
  // The first of the two succeeded, so the second is drawn ahead again.
  assert.equal(drawnAt(app, socket), 102);
});

/// Holding a key repeats faster than a slow server answers. Past the limit
/// the client waits, and a fresh press still goes out. Walking asks for no
/// descriptions of squares on the way.
test('a held key leaves a bounded number of steps unanswered', async t => {
  const app = await client(t);
  const socket = app.open();
  const frame = streetFrame();
  socket.receive(frame);
  const before = socket.sent.length;
  app.key('l');
  for (let i = 0; i < 30; i += 1) app.key('l', { repeat: true });
  assert.equal(socket.sent.length - before, 10);
  assert(socket.sent.slice(before).every(message => message.type === 'command'));
  socket.receive(stepReply(frame, 101));
  app.key('l', { repeat: true });
  app.key('l', { repeat: true });
  assert.equal(socket.sent.length - before, 11);
  app.key('l');
  assert.equal(socket.sent.length - before, 12);
});

/// Rotating a phone resizes the window while the character sheet is open.
/// The focused skill row stays visible on resize, and hidden sheets stay untouched (#326).
test('resizing keeps the focused character sheet row in view', async t => {
  const app = await client(t);
  const screen = app.elements.get('screen-modal');
  const box = app.document.createElement('section');
  box.className = 'cs-box cs-focused';
  const row = app.document.createElement('div');
  row.setAttribute('aria-current', 'true');
  box.append(row);
  screen.append(box);

  screen.hidden = true;
  app.window.emit('resize');
  assert.equal(row.scrolled, undefined);

  screen.hidden = false;
  app.window.emit('resize');
  assert.deepEqual(row.scrolled, { block: 'nearest', inline: 'nearest' });
});
