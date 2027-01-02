import assert from 'node:assert/strict';
import test from 'node:test';

import { defaultPreferences, savePreferences } from '../protocol.js';

class Events {
  listeners = new Map();
  addEventListener(name, handler) {
    if (!this.listeners.has(name)) this.listeners.set(name, []);
    this.listeners.get(name).push(handler);
  }
  emit(name, event = {}) {
    for (const handler of [...(this.listeners.get(name) ?? [])]) handler(event);
  }
}

class MockNode extends Events {
  constructor(tag = 'div') {
    super();
    this.tagName = tag.toUpperCase();
    this.className = '';
    this.id = '';
    this.hidden = false;
    this.disabled = false;
    this.dataset = {};
    this.attrs = new Map();
    this.children = [];
    this.style = { setProperty() {}, removeProperty() {} };
    this.classList = {
      set: new Set(),
      add(n) { this.set.add(n); },
      remove(n) { this.set.delete(n); },
      contains(n) { return this.set.has(n); },
      toggle(n, f) {
        const on = f === undefined ? !this.set.has(n) : Boolean(f);
        if (on) this.set.add(n);
        else this.set.delete(n);
        return on;
      },
    };
  }
  get options() { return this.children; }
  set textContent(value) {
    this.children = [];
    this._text = String(value);
  }
  get textContent() {
    if (this.children.length > 0) {
      return this.children.map((c) => (typeof c === 'string' ? c : c.textContent)).join('');
    }
    return this._text ?? '';
  }
  appendChild(child) {
    this.children.push(child);
    return child;
  }
  append(...nodes) {
    for (const n of nodes) this.appendChild(n);
  }
  replaceChildren(...nodes) {
    this.children = [];
    this.append(...nodes);
  }
  setAttribute(name, value) { this.attrs.set(name, String(value)); }
  getAttribute(name) { return this.attrs.get(name) ?? null; }
  setPointerCapture() {}
  blur() {}
  focus() {}
  scrollIntoView() {}
  getContext() {
    return {
      setTransform() {}, fillRect() {}, fillText() {}, beginPath() {}, moveTo() {},
      lineTo() {}, closePath() {}, stroke() {}, strokeRect() {},
    };
  }
  getBoundingClientRect() { return { left: 0, top: 0, width: 640, height: 400 }; }
  contains(target) { return this === target || this.children.some((c) => c?.contains?.(target)); }
  querySelector() { return null; }
  querySelectorAll() { return []; }
}

function makeResponse(status, body, headers = {}) {
  const map = new Map(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), v]));
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: (k) => map.get(k.toLowerCase()) ?? null },
    async json() {
      if (typeof body === 'string') return JSON.parse(body);
      if (body === undefined) throw new SyntaxError('empty body');
      return body;
    },
  };
}

async function flushMicrotasks() {
  for (let i = 0; i < 8; i += 1) {
    await new Promise((resolve) => setImmediate(resolve));
  }
}

async function bootLobbyPlay(t, { search, fetchImpl, records = new Map(), suffix = '' }) {
  const sockets = [];
  const fetched = [];
  class Socket extends Events {
    static OPEN = 1;
    sent = [];
    constructor(url) {
      super();
      this.url = url;
      sockets.push(this);
    }
    close(code = 1006) {
      this.readyState = 3;
      this.emit('close', { code });
    }
    send(text) { this.sent.push(JSON.parse(text)); }
  }

  const ids = [
    'map-canvas', 'cursor-banner', 'list-modal', 'screen-modal', 'slot-modal', 'goal-panel',
    'question-modal', 'status-banner', 'look-overlay', 'zoom-value', 'role-badge', 'btn-lobby',
    'menu-modal', 'action-menu-modal', 'help-modal', 'log-modal', 'lang-select',
  ];
  const elements = new Map(ids.map((id) => [id, new MockNode()]));
  const document = Object.assign(new Events(), {
    documentElement: { lang: '', style: { setProperty() {}, removeProperty() {} } },
    body: new MockNode('body'),
    activeElement: null,
    getElementById: (id) => elements.get(id) ?? null,
    createElement: (tag) => new MockNode(tag),
    createDocumentFragment: () => new MockNode('fragment'),
  });
  const window = Object.assign(new Events(), {
    location: { protocol: 'http:', host: '127.0.0.1:8080', search },
    localStorage: {
      getItem: (key) => records.get(key) ?? null,
      setItem: (key, value) => records.set(key, String(value)),
    },
    setTimeout: () => 1,
    clearTimeout() {},
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
  });

  const globals = {
    window,
    document,
    WebSocket: Socket,
    fetch: async (url, opts) => {
      fetched.push(url);
      return fetchImpl(url, opts);
    },
    HTMLElement: MockNode,
    HTMLButtonElement: MockNode,
    HTMLInputElement: MockNode,
    HTMLTextAreaElement: MockNode,
    HTMLSelectElement: MockNode,
  };
  for (const [name, value] of Object.entries(globals)) {
    const prev = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() => {
      if (prev) Object.defineProperty(globalThis, name, prev);
      else delete globalThis[name];
    });
  }

  const query = encodeURIComponent(`${t.name}:${suffix}:${Math.random()}`);
  await import(`../app.js?${query}`);
  return { sockets, fetched, document, elements };
}

function readEndedScreen(document) {
  const [panel] = document.body.children;
  assert.ok(panel, 'expected session-ended panel in document.body');
  assert.equal(panel.className, 'session-ended');
  return {
    htmlLang: document.documentElement.lang,
    notice: panel.children[0]?.textContent,
    buttons: panel.children.slice(1).map((b) => b.textContent),
  };
}

/// Pre-welcome `/play` 404 (`ghostroom999`) and 401/403 (`alice`) status errors
/// must adopt the server's configured language (`lang` in the error payload)
/// instead of rendering Korean on `--lobby --lang en`, while keeping Korean
/// lobbies in Korean and respecting saved user preferences.
test('lobby /play 404, 401, and 403 error screens follow server lang on --lang en and --lang ko', async (t) => {
  // 404 missing/closed watch room on --lobby --lang en
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=ghostroom999&role=watch',
      suffix: '404-en',
      fetchImpl: async (url) => {
        assert.equal(url, '/api/rooms/ghostroom999/status?role=watch');
        return makeResponse(404, { ok: false, error: 'Room not active.', lang: 'en_US' });
      },
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'en',
      notice: 'This room has closed or does not exist.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
    assert.deepEqual(app.fetched, ['/api/rooms/ghostroom999/status?role=watch']);
  }

  // 401 unauthorized player room on --lobby --lang en
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=alice&role=player&save_id=0000000000000001',
      suffix: '401-en',
      fetchImpl: async (url) => {
        assert.equal(url, '/api/rooms/alice/status?role=player&save_id=0000000000000001');
        return makeResponse(401, { ok: false, error: 'Unauthorized', lang: 'en_US' });
      },
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'en',
      notice: 'Your session ended. Sign in again.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
  }

  // 403 forbidden player room on --lobby --lang en
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=alice&role=player&save_id=0000000000000001',
      suffix: '403-en',
      fetchImpl: async () => makeResponse(403, { ok: false, error: 'Forbidden', lang: 'en_US' }),
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'en',
      notice: 'You do not have access to this world.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
  }

  // Korean lobby (--lang ko) keeps Korean on both 404 and 401.
  for (const [suffix, search, status, expectedNotice] of [
    ['404-ko', '?room=ghostroom999&role=watch', 404, '방이 종료되었거나 존재하지 않습니다.'],
    ['401-ko', '?room=alice&role=player&save_id=0000000000000001', 401, '세션이 종료되었습니다. 다시 로그인하세요.'],
  ]) {
    const app = await bootLobbyPlay(t, {
      search,
      suffix,
      fetchImpl: async () => makeResponse(status, { ok: false, error: 'err', lang: 'ko_KR' }),
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'ko',
      notice: expectedNotice,
      buttons: ['다시 접속', '로비로 돌아가기'],
    });
  }

  // Non-English, non-Korean lobby (--lang ja_JP) sets html[lang]="ja" and avoids Korean.
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=ghostroom999&role=watch',
      suffix: '404-ja',
      fetchImpl: async () => makeResponse(404, { ok: false, error: 'Room not active.', lang: 'ja_JP' }),
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'ja',
      notice: 'This room has closed or does not exist.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
  }

  // Explicit user preference in localStorage overrides server default in both directions.
  {
    const koRecords = new Map();
    savePreferences(
      { setItem: (k, v) => koRecords.set(k, v) },
      { ...defaultPreferences(), language: 'ko' },
      'watch',
    );
    const koApp = await bootLobbyPlay(t, {
      search: '?room=ghostroom999&role=watch',
      suffix: 'pref-ko-on-en',
      records: koRecords,
      fetchImpl: async () => makeResponse(404, { ok: false, error: 'Room not active.', lang: 'en_US' }),
    });
    koApp.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(koApp.document), {
      htmlLang: 'ko',
      notice: '방이 종료되었거나 존재하지 않습니다.',
      buttons: ['다시 접속', '로비로 돌아가기'],
    });

    const enRecords = new Map();
    savePreferences(
      { setItem: (k, v) => enRecords.set(k, v) },
      { ...defaultPreferences(), language: 'en' },
      'player',
    );
    const enApp = await bootLobbyPlay(t, {
      search: '?room=alice&role=player&save_id=0000000000000001',
      suffix: 'pref-en-on-ko',
      records: enRecords,
      fetchImpl: async () => makeResponse(401, { ok: false, error: 'Unauthorized', lang: 'ko_KR' }),
    });
    enApp.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(enApp.document), {
      htmlLang: 'en',
      notice: 'Your session ended. Sign in again.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
  }
});

/// When a lobby room error response omits `lang` (non-JSON/proxy error) or the
/// `/play` room link is malformed before any socket opens, fall back to
/// `/api/lobby/status` so `--lang en` lobbies still render in English.
test('lobby /play falls back to /api/lobby/status when room error omits lang or link is invalid', async (t) => {
  // Non-JSON 404 without lang falls back to /api/lobby/status.
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=ghostroom999&role=watch',
      suffix: 'fallback-404',
      fetchImpl: async (url) => {
        if (url === '/api/rooms/ghostroom999/status?role=watch') {
          return makeResponse(404, 'Not Found');
        }
        assert.equal(url, '/api/lobby/status');
        return makeResponse(200, { lang: 'en_US' });
      },
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'en',
      notice: 'This room has closed or does not exist.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
    assert.deepEqual(app.fetched, ['/api/rooms/ghostroom999/status?role=watch', '/api/lobby/status']);
  }

  // Invalid room link (missing save_id) consults /api/lobby/status before rendering error.
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=alice&role=player',
      suffix: 'invalid-en',
      fetchImpl: async (url) => {
        assert.equal(url, '/api/lobby/status');
        return makeResponse(200, { lang: 'en_US' });
      },
    });
    await flushMicrotasks();
    assert.equal(app.sockets.length, 0);
    assert.deepEqual(readEndedScreen(app.document), {
      htmlLang: 'en',
      notice: 'Invalid room link. Enter from the lobby.',
      buttons: ['Reconnect', 'Back to Lobby'],
    });
  }

  // Non-gateway 503 with lang adopts server locale for the reconnecting banner.
  {
    const app = await bootLobbyPlay(t, {
      search: '?room=alice&role=watch',
      suffix: '503-en',
      fetchImpl: async () => makeResponse(503, { ok: false, error: 'busy', lang: 'en_US' }),
    });
    app.sockets.at(-1).close(1006);
    await flushMicrotasks();
    assert.equal(app.document.documentElement.lang, 'en');
    assert.match(app.elements.get('status-banner').textContent, /Disconnected from server\. Reconnecting/);
  }
});
