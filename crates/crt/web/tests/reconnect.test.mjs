import assert from 'node:assert/strict';
import test from 'node:test';

import { PREFS_STORAGE_KEY } from '../protocol.js';

// Exercise the app's own socket, keyboard and history handlers. Keep drawing
// and tileset downloads pending so the test can deliver each frame by hand.
async function client(t, prefs) {
  const sockets = [];
  const timers = new Set();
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
    setAttribute() {}
    getContext() { return {}; }
    focus() { document.activeElement = this; }
    querySelector(selector) {
      for (const child of this.children) {
        if (selector === 'input.edit-input' && child.className === 'edit-input') return child;
        const found = child.querySelector(selector);
        if (found) return found;
      }
      return null;
    }
  }
  const elements = new Map([
    'map-canvas', 'cursor-banner', 'list-modal', 'screen-modal', 'slot-modal', 'lesson-modal',
    'question-modal', 'status-banner', 'zoom-value', 'role-badge', 'btn-lobby',
  ].map(id => [id, new Node()]));
  const document = Object.assign(new Events(), {
    documentElement: {}, body: new Node(), getElementById: id => elements.get(id) ?? null,
    createElement: () => new Node(),
  });
  const window = Object.assign(new Events(), {
    location: { protocol: 'https:', host: 'test.invalid', search: '?room=lee&role=player&save_id=0123456789abcdef' },
    localStorage: { getItem: key => records.get(key), setItem: (key, value) => records.set(key, value) },
    setTimeout(fn) { timers.add(fn); return fn; },
    clearTimeout(fn) { timers.delete(fn); },
    requestAnimationFrame: () => 1, cancelAnimationFrame() {},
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
    open, elements, records, timers,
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
