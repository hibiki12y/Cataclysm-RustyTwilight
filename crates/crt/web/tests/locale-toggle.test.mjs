import assert from 'node:assert/strict';
import test from 'node:test';

import { LOCALES, PREFS_STORAGE_KEY } from '../protocol.js';
import { CharacterCreator } from '../creation.js';
import { WorldMaker } from '../world.js';

function makeClassList(node) {
  const parts = () => String(node.className ?? '').split(/\s+/).filter(Boolean);
  return {
    contains(name) { return parts().includes(name); },
    add(...names) {
      const next = parts();
      for (const name of names) {
        if (!next.includes(name)) next.push(name);
      }
      node.className = next.join(' ');
    },
    remove(...names) {
      node.className = parts().filter((name) => !names.includes(name)).join(' ');
    },
    toggle(name, force) {
      const on = force === undefined ? !this.contains(name) : Boolean(force);
      if (on) this.add(name);
      else this.remove(name);
      return on;
    },
  };
}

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
    this.type = '';
    this.value = '';
    this.hidden = false;
    this.disabled = false;
    this.inert = false;
    this.open = false;
    this.tabIndex = 0;
    this.scrollTop = 0;
    this.dataset = {};
    this.attrs = new Map();
    this.children = [];
    this.parentNode = null;
    this.isConnected = true;
    this.style = { setProperty() {}, removeProperty() {} };
    this.classList = makeClassList(this);
  }
  get options() { return this.children; }
  set textContent(value) {
    for (const child of this.children) {
      if (child && typeof child === 'object') child.parentNode = null;
    }
    this.children = [];
    this._text = String(value);
  }
  get textContent() {
    if (this.children.length > 0) {
      return this.children.map((child) => (typeof child === 'string' ? child : child.textContent)).join('');
    }
    return this._text ?? '';
  }
  appendChild(child) {
    if (child && typeof child === 'object') child.parentNode = this;
    this.children.push(child);
    return child;
  }
  append(...nodes) {
    for (const node of nodes) this.appendChild(node);
  }
  prepend(...nodes) {
    for (const node of [...nodes].reverse()) {
      if (node && typeof node === 'object') node.parentNode = this;
      this.children.unshift(node);
    }
  }
  replaceChildren(...nodes) {
    for (const child of this.children) {
      if (child && typeof child === 'object') child.parentNode = null;
    }
    this.children = [];
    this.append(...nodes);
  }
  setAttribute(name, value) { this.attrs.set(name, String(value)); }
  getAttribute(name) { return this.attrs.get(name) ?? null; }
  removeAttribute(name) { this.attrs.delete(name); }
  setCustomValidity() {}
  setPointerCapture() {}
  blur() {}
  select() {}
  focus() {
    if (globalThis.document) globalThis.document.activeElement = this;
  }
  showModal() { this.open = true; }
  close() { this.open = false; }
  scrollIntoView() {}
  click() {
    this.emit('click', { target: this, preventDefault() {}, stopPropagation() {} });
  }
  getContext() {
    return {
      setTransform() {}, fillRect() {}, fillText() {}, beginPath() {}, moveTo() {},
      lineTo() {}, closePath() {}, stroke() {}, strokeRect() {},
    };
  }
  getBoundingClientRect() { return { left: 0, top: 0, width: 640, height: 400 }; }
  contains(target) { return this === target || this.children.some((child) => child?.contains?.(target)); }
  matches(selector) {
    return selector.split(',').map((s) => s.trim()).some((part) => {
      if (part === 'input') return this.tagName === 'INPUT';
      if (part === 'select') return this.tagName === 'SELECT';
      if (part === 'textarea') return this.tagName === 'TEXTAREA';
      if (part === 'button') return this.tagName === 'BUTTON';
      if (part.startsWith('.')) return this.classList.contains(part.slice(1));
      if (part === '[aria-current]') return this.attrs.has('aria-current');
      return false;
    });
  }
  closest(selector) {
    let cur = this;
    while (cur) {
      if (cur.matches?.(selector)) return cur;
      cur = cur.parentNode;
    }
    return null;
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] ?? null; }
  querySelectorAll(selector) {
    const out = [];
    const check = (node) => {
      if (!node || typeof node !== 'object') return false;
      if (selector.startsWith('#')) return node.id === selector.slice(1);
      if (selector.startsWith('.')) return node.classList?.contains(selector.slice(1));
      if (selector === '[data-tab]') return Boolean(node.dataset && Object.hasOwn(node.dataset, 'tab'));
      if (selector === '[aria-current]') return node.attrs?.has('aria-current');
      if (selector === '[aria-current="true"]') return node.attrs?.get('aria-current') === 'true';
      if (selector === 'button') return node.tagName === 'BUTTON';
      return false;
    };
    const walk = (node) => {
      for (const child of node.children ?? []) {
        if (check(child)) out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }
}

class SelectNode extends MockNode {
  constructor() { super('select'); }
}
class InputNode extends MockNode {
  constructor() { super('input'); }
}
class TextAreaNode extends MockNode {
  constructor() { super('textarea'); }
}
class ButtonNode extends MockNode {
  constructor() { super('button'); }
}

function installGlobals(t, overrides) {
  for (const [name, value] of Object.entries(overrides)) {
    const prev = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() => {
      if (prev) Object.defineProperty(globalThis, name, prev);
      else delete globalThis[name];
    });
  }
}

function createElementByTag(tag) {
  if (tag === 'select') return new SelectNode();
  if (tag === 'input') return new InputNode();
  if (tag === 'textarea') return new TextAreaNode();
  if (tag === 'button') return new ButtonNode();
  return new MockNode(tag);
}

async function bootWebApp(t, { records = new Map(), suffix = '' } = {}) {
  const sockets = [];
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

  const ids = [
    'map-canvas', 'cursor-banner', 'list-modal', 'screen-modal', 'slot-modal', 'goal-panel',
    'question-modal', 'status-banner', 'look-overlay', 'zoom-value', 'role-badge', 'btn-lobby',
    'menu-modal', 'action-menu-modal', 'help-modal', 'log-modal', 'lang-select',
  ];
  const elements = new Map(ids.map((id) => [id, id === 'lang-select' ? new SelectNode() : new MockNode()]));
  const document = Object.assign(new Events(), {
    documentElement: { lang: '', style: { setProperty() {}, removeProperty() {} } },
    body: new MockNode('body'),
    activeElement: null,
    getElementById: (id) => elements.get(id) ?? null,
    createElement: createElementByTag,
    createDocumentFragment: () => new MockNode('fragment'),
  });
  const window = Object.assign(new Events(), {
    location: { protocol: 'http:', host: '127.0.0.1:8080', search: '?role=player' },
    localStorage: {
      getItem: (key) => records.get(key) ?? null,
      setItem: (key, value) => records.set(key, String(value)),
    },
    setTimeout: () => 1,
    clearTimeout() {},
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
  });

  installGlobals(t, {
    window,
    document,
    WebSocket: Socket,
    fetch: () => new Promise(() => {}),
    HTMLElement: MockNode,
    HTMLButtonElement: ButtonNode,
    HTMLInputElement: InputNode,
    HTMLTextAreaElement: TextAreaNode,
    HTMLSelectElement: SelectNode,
  });

  const query = encodeURIComponent(`${t.name}:${suffix}:${Math.random()}`);
  await import(`../app.js?${query}`);
  const socket = sockets.at(-1);
  socket.open();

  return {
    socket,
    document,
    elements,
    records,
    storedLanguage() {
      const raw = records.get(PREFS_STORAGE_KEY);
      return raw ? JSON.parse(raw).language : null;
    },
    sentLanguages() {
      return socket.sent.filter((msg) => msg.type === 'language').map((msg) => msg.language);
    },
    pressKey(key) {
      window.emit('keydown', { key, code: key, preventDefault() {}, stopPropagation() {} });
    },
    pressF2() {
      window.emit('keydown', { key: 'F2', code: 'F2', preventDefault() {}, stopPropagation() {} });
    },
    selectLang(value) {
      const sel = elements.get('lang-select');
      sel.value = value;
      sel.emit('change', { target: sel });
    },
  };
}

function makeWelcome(language) {
  return {
    type: 'welcome',
    role: 'player',
    tilesets: [],
    locales: LOCALES.map((entry) => ({ ...entry, available: true })),
    snapshot: {
      language,
      mode: 'move',
      map: true,
      action: 1,
      overmap_mini: { kind: 'scenario' },
      scene: {
        width: 12,
        height: 12,
        zone: 'shelter',
        floor: 0,
        cells: [],
        ids: [],
        player: { at: { x: 5, y: 5 } },
      },
    },
  };
}

test('app F2 remembers a non-English starting locale (ja_JP) across toggles and reload', async (t) => {
  const storage = new Map();
  const app = await bootWebApp(t, { records: storage, suffix: 'ja-initial' });
  app.socket.receive(makeWelcome('ja_JP'));

  assert.equal(app.document.documentElement.lang, 'ja');
  assert.equal(app.elements.get('lang-select').value, 'ja_JP');
  assert.equal(app.storedLanguage(), null);

  // F2 #1: ja_JP -> ko
  app.pressF2();
  assert.equal(app.document.documentElement.lang, 'ko');
  assert.equal(app.elements.get('lang-select').value, 'ko');
  assert.equal(app.storedLanguage(), 'ko');

  // F2 #2: ko -> ja_JP (must NOT drop ja_JP for en)
  app.pressF2();
  assert.equal(app.document.documentElement.lang, 'ja');
  assert.equal(app.elements.get('lang-select').value, 'ja_JP');
  assert.equal(app.storedLanguage(), 'ja_JP');

  // Reloading while on ja_JP preserves ja_JP and still toggles ja_JP <-> ko.
  const reloadedJa = await bootWebApp(t, { records: storage, suffix: 'ja-reload-ja' });
  reloadedJa.socket.receive(makeWelcome('ja_JP'));
  assert.equal(reloadedJa.document.documentElement.lang, 'ja');
  assert.equal(reloadedJa.elements.get('lang-select').value, 'ja_JP');
  assert.equal(reloadedJa.storedLanguage(), 'ja_JP');

  // F2 #3: ja_JP -> ko
  reloadedJa.pressF2();
  assert.equal(reloadedJa.document.documentElement.lang, 'ko');
  assert.equal(reloadedJa.elements.get('lang-select').value, 'ko');
  assert.equal(reloadedJa.storedLanguage(), 'ko');

  // Reloading while on ko against a --lang ja_JP server still remembers ja_JP for F2.
  const reloadedKo = await bootWebApp(t, { records: storage, suffix: 'ja-reload-ko' });
  reloadedKo.socket.receive(makeWelcome('ja_JP'));
  assert.equal(reloadedKo.document.documentElement.lang, 'ko');
  assert.equal(reloadedKo.elements.get('lang-select').value, 'ko');
  reloadedKo.pressF2();
  assert.equal(reloadedKo.document.documentElement.lang, 'ja');
  assert.equal(reloadedKo.elements.get('lang-select').value, 'ja_JP');
  assert.equal(reloadedKo.storedLanguage(), 'ja_JP');
  // F2 while a local overlay (help modal) is open also toggles ja_JP <-> ko.
  reloadedKo.document.activeElement = null;
  reloadedKo.pressKey('F1');
  assert.equal(reloadedKo.elements.get('help-modal').hidden, false);
  reloadedKo.pressF2();
  assert.equal(reloadedKo.document.documentElement.lang, 'ko');
  assert.equal(reloadedKo.elements.get('lang-select').value, 'ko');
  reloadedKo.pressF2();
  assert.equal(reloadedKo.document.documentElement.lang, 'ja');
  assert.equal(reloadedKo.elements.get('lang-select').value, 'ja_JP');
  assert.deepEqual(app.sentLanguages(), ['ko', 'ja_JP']);
});

test('app F2 remembers a dropdown-selected locale (fr_FR) and keeps en <-> ko defaults', async (t) => {
  // Starting in Korean toggles ko <-> en.
  const koApp = await bootWebApp(t, { suffix: 'start-ko' });
  koApp.socket.receive(makeWelcome('ko'));
  assert.equal(koApp.document.documentElement.lang, 'ko');
  koApp.pressF2();
  assert.equal(koApp.document.documentElement.lang, 'en');
  assert.equal(koApp.elements.get('lang-select').value, 'en');
  koApp.pressF2();
  assert.equal(koApp.document.documentElement.lang, 'ko');

  // Selecting fr_FR updates the alternate F2 locale to fr_FR.
  koApp.selectLang('fr_FR');
  assert.equal(koApp.document.documentElement.lang, 'fr');
  assert.equal(koApp.elements.get('lang-select').value, 'fr_FR');
  koApp.pressF2();
  assert.equal(koApp.document.documentElement.lang, 'ko');
  koApp.pressF2();
  assert.equal(koApp.document.documentElement.lang, 'fr');
  assert.equal(koApp.elements.get('lang-select').value, 'fr_FR');

  // Starting in English toggles en <-> ko.
  const enApp = await bootWebApp(t, { suffix: 'start-en' });
  enApp.socket.receive(makeWelcome('en'));
  assert.equal(enApp.document.documentElement.lang, 'en');
  enApp.pressF2();
  assert.equal(enApp.document.documentElement.lang, 'ko');
  enApp.pressF2();
  assert.equal(enApp.document.documentElement.lang, 'en');
});

function setupDialogDom(t, fetchImpl) {
  const storage = new Map();
  const root = new MockNode('body');
  const document = Object.assign(new Events(), {
    body: root,
    activeElement: null,
    createElement: createElementByTag,
    getElementById(id) { return root.querySelector('#' + id); },
  });
  const window = Object.assign(new Events(), {
    localStorage: {
      getItem: (key) => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, String(value)),
    },
    setTimeout: () => 1,
    clearTimeout() {},
  });
  installGlobals(t, {
    window,
    document,
    localStorage: window.localStorage,
    fetch: fetchImpl,
    HTMLElement: MockNode,
    HTMLButtonElement: ButtonNode,
    HTMLInputElement: InputNode,
    HTMLTextAreaElement: TextAreaNode,
    HTMLSelectElement: SelectNode,
  });
  return { document, window };
}

test('CharacterCreator F2 toggles ja_JP <-> ko without dropping ja_JP and keeps en <-> ko', async (t) => {
  const fetchedUrls = [];
  const sampleCatalog = (lang) => ({
    rules: { initial: { stats: 6, traits: 0, skills: 2 }, trait_limit: 12, single_pool: true, freeform: true },
    scenarios: [{ id: 'evacuee', name: lang === 'ko' ? '대피자' : 'Evacuee', points: 0, professions: ['unemployed'], locations: ['shelter'], conditions: [] }],
    professions: [{ id: 'unemployed', name: lang === 'ko' ? '생존자' : 'Survivor', points: 0 }],
    traits: [{ id: 'MYOPIC', name: 'Myopic', points: -2 }],
    bionics: [],
    skills: [{ id: 'survival', name: 'Survival' }],
    locations: [{ id: 'shelter', name: 'Evac shelter' }],
  });

  setupDialogDom(t, async (url) => {
    fetchedUrls.push(url);
    if (url.startsWith('/api/creation/preview')) {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          valid: true,
          start: 'Day 1',
          points: { stats: 0, traits: 0, skills: 0 },
          conditions: [],
          missions: [],
          styles: [],
          installed: [],
          bionics: [],
          available_traits: [],
          available_bionics: [],
          traits: [],
        }),
      };
    }
    const lang = url.includes('lang=ko') ? 'ko' : url.includes('lang=en') ? 'en' : null;
    if (!lang) return { ok: false, status: 400, json: async () => ({ error: 'invalid_language' }) };
    return { ok: true, status: 200, json: async () => sampleCatalog(lang) };
  });

  const seen = [];
  const creator = new CharacterCreator({
    onPlay() {},
    onLanguage: (lang) => seen.push(lang),
    onClose() {},
  });

  await creator.open({ lang: 'ja_JP' });
  assert.equal(creator.lang, 'ja_JP');
  assert.equal(creator.locale.textContent, 'F2  KO');
  assert.ok(fetchedUrls.every((url) => !url.includes('lang=ja_JP')), 'server creation API only accepts ko/en');

  // Sort by name must not throw on ja_JP (Intl.Collator requires BCP-47 tag).
  creator.step = 'scenario';
  creator.sortByName.scenario = true;
  assert.doesNotThrow(() => creator.rows());

  // F2 #1: ja_JP -> ko
  await creator.switchLanguage();
  assert.equal(creator.lang, 'ko');
  assert.equal(creator.locale.textContent, 'F2  JA');

  // F2 #2: ko -> ja_JP
  await creator.switchLanguage();
  assert.equal(creator.lang, 'ja_JP');
  assert.equal(creator.locale.textContent, 'F2  KO');

  // F2 #3: ja_JP -> ko
  await creator.switchLanguage();
  assert.equal(creator.lang, 'ko');
  assert.deepEqual(seen, ['ko', 'ja_JP', 'ko']);
  creator.close();

  // Starting in Korean still toggles ko <-> en.
  seen.length = 0;
  await creator.open({ lang: 'ko' });
  assert.equal(creator.lang, 'ko');
  assert.equal(creator.locale.textContent, 'F2  EN');
  await creator.switchLanguage();
  assert.equal(creator.lang, 'en');
  assert.equal(creator.locale.textContent, 'F2  KO');
  await creator.switchLanguage();
  assert.equal(creator.lang, 'ko');
  assert.deepEqual(seen, ['en', 'ko']);
  creator.close();
});

test('WorldMaker F2 toggles ja_JP <-> ko without dropping ja_JP and keeps en <-> ko', async (t) => {
  const modsPayload = {
    open: true,
    defaults: ['bn'],
    mods: [
      {
        id: 'bn',
        core: true,
        tab: 'default',
        name: { ko: '브라이트 나이츠', en: 'Bright Nights' },
        description: { ko: '기본 모드', en: 'Core mod' },
        category_name: { ko: '핵심', en: 'Core' },
        dependencies: [],
        conflicts: [],
        authors: ['BN'],
        maintainers: ['BN'],
        version: '1.0',
        obsolete: false,
      },
    ],
    options: [
      {
        id: 'CITY_SIZE',
        section: 'world',
        group: {
          id: 'world_gen',
          name: { ko: '월드 생성', en: 'World generation' },
          description: { ko: '월드 생성 설정입니다.', en: 'World generation settings.' },
        },
        name: { ko: '도시 크기', en: 'City size' },
        description: { ko: '도시의 크기입니다.', en: 'Size of cities.' },
        kind: { type: 'int', min: 0, max: 16, step: 1, percent: false },
        default: 4,
      },
    ],
  };

  setupDialogDom(t, async (url) => {
    if (url === '/api/lobby/mods') {
      return { ok: true, status: 200, json: async () => modsPayload };
    }
    return { ok: true, status: 200, json: async () => ({ name: 'New England' }) };
  });

  const seen = [];
  const maker = new WorldMaker({
    onDone() {},
    onAccount() {},
    onLanguage: (lang) => seen.push(lang),
    onClose() {},
  });

  await maker.open({ lang: 'ja_JP' });
  assert.equal(maker.lang, 'ja_JP');
  assert.equal(maker.locale.textContent, 'F2  KO');
  assert.match(maker.dialog.textContent, /Bright Nights/);
  assert.doesNotMatch(maker.dialog.textContent, /\bN\/A\b|\bundefined\b/);

  // F2 #1: ja_JP -> ko
  maker.switchLanguage();
  assert.equal(maker.lang, 'ko');
  assert.equal(maker.locale.textContent, 'F2  JA');
  assert.match(maker.dialog.textContent, /브라이트 나이츠/);

  // F2 #2: ko -> ja_JP
  maker.switchLanguage();
  assert.equal(maker.lang, 'ja_JP');
  assert.equal(maker.locale.textContent, 'F2  KO');
  assert.match(maker.dialog.textContent, /Bright Nights/);

  // Options and Finish pages also render cleanly under ja_JP without undefined/N/A.
  maker.go('options');
  assert.match(maker.dialog.textContent, /World generation/);
  assert.doesNotMatch(maker.dialog.textContent, /\bundefined\b/);
  maker.go('finish');
  assert.match(maker.dialog.textContent, /Bright Nights \[bn\]/);
  assert.doesNotMatch(maker.dialog.textContent, /\bundefined\b/);

  // F2 #3: ja_JP -> ko
  maker.switchLanguage();
  assert.equal(maker.lang, 'ko');
  assert.deepEqual(seen, ['ko', 'ja_JP', 'ko']);
  maker.close();

  // Starting in Korean still toggles ko <-> en.
  seen.length = 0;
  await maker.open({ lang: 'ko' });
  assert.equal(maker.lang, 'ko');
  assert.equal(maker.locale.textContent, 'F2  EN');
  maker.switchLanguage();
  assert.equal(maker.lang, 'en');
  assert.equal(maker.locale.textContent, 'F2  KO');
  maker.switchLanguage();
  assert.equal(maker.lang, 'ko');
  assert.deepEqual(seen, ['en', 'ko']);
  maker.close();
});
