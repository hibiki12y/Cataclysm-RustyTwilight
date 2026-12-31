import assert from 'node:assert/strict';
import test from 'node:test';
import { indexMods, newWorld } from '../world-model.js';
import { WorldMaker } from '../world.js';

function makeClassList(el) {
  const set = () => new Set((el.className || '').split(/\s+/).filter(Boolean));
  const save = (s) => { el.className = [...s].join(' '); };
  return {
    add(...names) { const s = set(); names.forEach((n) => s.add(n)); save(s); },
    remove(...names) { const s = set(); names.forEach((n) => s.delete(n)); save(s); },
    contains(name) { return set().has(name); },
    toggle(name, force) {
      const s = set();
      const on = force === undefined ? !s.has(name) : Boolean(force);
      if (on) s.add(name);
      else s.delete(name);
      save(s);
      return on;
    },
    toArray() { return [...set()]; },
  };
}

function makeElement(tag) {
  const el = {
    tagName: tag.toUpperCase(),
    className: '',
    textContent: '',
    id: '',
    type: '',
    value: '',
    hidden: false,
    disabled: false,
    tabIndex: 0,
    scrollTop: 0,
    dataset: {},
    attrs: new Map(),
    children: [],
    listeners: new Map(),
    parentNode: null,
    isConnected: true,
    classList: null,
    append(...nodes) {
      for (const node of nodes) {
        if (typeof node === 'object' && node) node.parentNode = this;
        this.children.push(node);
      }
    },
    prepend(...nodes) {
      for (const node of [...nodes].reverse()) {
        if (typeof node === 'object' && node) node.parentNode = this;
        this.children.unshift(node);
      }
    },
    replaceChildren(...nodes) {
      this.children.forEach((c) => { if (typeof c === 'object' && c) c.parentNode = null; });
      this.children = [];
      this.append(...nodes);
    },
    setAttribute(name, val) { this.attrs.set(name, String(val)); },
    getAttribute(name) { return this.attrs.get(name) ?? null; },
    removeAttribute(name) { this.attrs.delete(name); },
    addEventListener(type, fn) {
      const list = this.listeners.get(type) ?? [];
      list.push(fn);
      this.listeners.set(type, list);
    },
    dispatch(type, event = {}) {
      for (const fn of this.listeners.get(type) ?? []) fn(event);
    },
    click() {
      this.dispatch('click', { target: this, preventDefault() {}, stopPropagation() {} });
    },
    focus() {
      if (globalThis.document.activeElement === this) return;
      const prev = globalThis.document.activeElement;
      globalThis.document.activeElement = this;
      prev?.dispatch?.('blur', { target: prev });
      this.dispatch('focus', { target: this });
    },
    select() {},
    getBoundingClientRect() { return { top: 0, bottom: 100 }; },
    matches(selector) {
      return selector.split(',').map((s) => s.trim()).some((part) => {
        if (part === 'input') return this.tagName === 'INPUT';
        if (part === 'select') return this.tagName === 'SELECT';
        if (part === 'textarea') return this.tagName === 'TEXTAREA';
        if (part === 'button') return this.tagName === 'BUTTON';
        if (part === '.cg-pick') return this.className.split(/\s+/).includes('cg-pick');
        if (part === '.cg-tab[aria-current]') {
          return this.className.split(/\s+/).includes('cg-tab') && this.attrs.has('aria-current');
        }
        return false;
      });
    },
    closest(selector) {
      let cur = this;
      while (cur) {
        if (selector === '.wd-list' && cur.className?.split(/\s+/).includes('wd-list')) return cur;
        cur = cur.parentNode;
      }
      return null;
    },
    querySelector(selector) {
      const found = this.querySelectorAll(selector);
      return found[0] ?? null;
    },
    querySelectorAll(selector) {
      const matches = [];
      const check = (node) => {
        if (typeof node !== 'object' || !node) return false;
        if (selector.startsWith('#')) return node.id === selector.slice(1);
        if (selector.startsWith('.')) return node.className?.split(/\s+/).includes(selector.slice(1));
        if (selector === '[data-tab]') return node.dataset && Object.hasOwn(node.dataset, 'tab');
        if (selector === 'button') return node.tagName === 'BUTTON';
        return false;
      };
      const walk = (node) => {
        for (const child of node.children ?? []) {
          if (check(child)) matches.push(child);
          walk(child);
        }
      };
      walk(this);
      return matches;
    },
  };
  el.classList = makeClassList(el);
  return el;
}

function setupWorldMaker(t, { options = [], draft = false } = {}) {
  const storage = new Map();
  const root = makeElement('body');
  const document = {
    body: root,
    activeElement: null,
    createElement: makeElement,
    getElementById(id) {
      return root.querySelector('#' + id);
    },
  };
  const globals = {
    document,
    localStorage: {
      getItem: (key) => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value),
    },
  };
  for (const [key, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => {
      if (original) Object.defineProperty(globalThis, key, original);
      else delete globalThis[key];
    });
  }
  const index = indexMods({
    open: true,
    defaults: ['bn'],
    mods: [{
      id: 'bn',
      name: { ko: 'BN', en: 'BN' },
      description: { ko: '', en: '' },
      category: 'core',
      category_name: { ko: 'CORE', en: 'CORE' },
      tab: 'default',
      authors: [],
      maintainers: [],
      version: '',
      dependencies: [],
      conflicts: [],
      core: true,
      obsolete: false,
      blocked: null,
      lacks: null,
    }],
    options,
  });
  let closed = 0;
  let done = null;
  const maker = new WorldMaker({
    onDone: (result) => { done = result; },
    onAccount: () => {},
    onLanguage: () => {},
    onClose: () => { closed += 1; },
  });
  maker.dialog.showModal = function () { this.open = true; };
  maker.dialog.close = function () { this.open = false; };
  maker.lang = 'en';
  maker.user = null;
  maker.draft = draft;
  maker.leaving = false;
  maker.unfolded = new Set();
  maker.onlyChanged = false;
  maker.tab = 'default';
  maker.query = '';
  maker.obsolete = false;
  maker.side = 'all';
  maker.cursor = { all: null, order: null, options: null };
  maker.notice = '';
  maker.problem = null;
  maker.optionError = null;
  maker.loading = null;
  maker.index = index;
  maker.world = newWorld(index);
  maker.pages = [
    ['mods', '모드', 'Mods'],
    ['options', '설정', 'Options'],
    ['finish', '마무리', 'Finish'],
  ];
  maker.page = 'options';
  maker.dialog.open = true;
  maker.shell();
  const press = (key, target, repeat = false) => {
    let prevented = false;
    const event = {
      key,
      target,
      repeat,
      isComposing: false,
      ctrlKey: false,
      metaKey: false,
      altKey: false,
      preventDefault() { prevented = true; },
      stopPropagation() {},
    };
    maker.key(event);
    return prevented;
  };
  return {
    maker,
    storage,
    press,
    closed: () => closed,
    done: () => done,
  };
}

const initialTimeOption = {
  id: 'INITIAL_TIME',
  section: 0,
  group: null,
  name: { ko: '시작 시각', en: 'Initial time' },
  description: { ko: '', en: '' },
  kind: { type: 'int', min: 0, max: 23, percent: false },
  choices: [],
  default: 8,
  requires: null,
  fixed: null,
};

const citySizeOption = {
  id: 'CITY_SIZE',
  section: 0,
  group: null,
  name: { ko: '도시 크기', en: 'City size' },
  description: { ko: '', en: '' },
  kind: { type: 'int', min: 0, max: 16, percent: false },
  choices: [],
  default: 8,
  requires: null,
  fixed: null,
};

test('held Escape repeat only arms character discard warning and requires a fresh press', (t) => {
  const { maker, press, closed } = setupWorldMaker(t, { options: [initialTimeOption], draft: true });
  press('Escape', maker.dialog, false);
  assert.equal(maker.leaving, true);
  assert.equal(closed(), 0);
  press('Escape', maker.dialog, true);
  assert.equal(maker.leaving, true);
  assert.equal(closed(), 0);
  press('Escape', maker.dialog, false);
  assert.equal(closed(), 1);
});

test('held Enter or Space repeat cannot confirm deleting a world preset', (t) => {
  const { maker, storage, press } = setupWorldMaker(t, { options: [initialTimeOption] });
  storage.set(maker.presetKey, JSON.stringify([{
    name: 'Early Morning',
    mods: ['bn'],
    options: { INITIAL_TIME: 9 },
  }]));
  maker.go('finish');
  const remove = maker.dialog.querySelector('.wd-presets').querySelector('.cg-link');
  assert.ok(remove);
  remove.focus();
  // First Enter arms confirmation.
  assert.equal(press('Enter', remove, false), false);
  remove.click();
  assert.equal(remove.classList.contains('cg-bad'), true);
  // Repeated Enter and Space must be suppressed.
  assert.equal(press('Enter', remove, true), true);
  assert.equal(press(' ', remove, true), true);
  assert.equal(JSON.parse(storage.get(maker.presetKey)).length, 1);
  // A fresh click/Enter confirms deletion.
  assert.equal(press('Enter', remove, false), false);
  remove.click();
  assert.equal(JSON.parse(storage.get(maker.presetKey)).length, 0);
});

test('arrow-key repeat navigation remains active in world setup options', (t) => {
  const { maker, press } = setupWorldMaker(t, { options: [initialTimeOption, citySizeOption] });
  assert.equal(maker.cursor.options, 'INITIAL_TIME');
  assert.equal(press('ArrowDown', maker.dialog, true), true);
  assert.equal(maker.cursor.options, 'CITY_SIZE');
  assert.equal(press('ArrowUp', maker.dialog, true), true);
  assert.equal(maker.cursor.options, 'INITIAL_TIME');
});

test('typing 24 and pasting 24 both keep previous INITIAL_TIME and block starting', async (t) => {
  for (const sequence of [['2', '24'], ['24']]) {
    const { maker, done } = setupWorldMaker(t, { options: [initialTimeOption] });
    const edit = document.getElementById('wd-value');
    edit.focus();
    for (const val of sequence) {
      edit.value = val;
      edit.dispatch('input', { target: edit });
    }
    assert.equal(edit.value, '24');
    assert.equal(edit.getAttribute('aria-invalid'), 'true');
    assert.equal(maker.world.options.INITIAL_TIME, undefined);
    assert.equal(maker.dialog.querySelector('.is-current').querySelector('.wd-value').textContent, '8');
    await maker.start();
    assert.equal(done(), null);
    assert.equal(document.activeElement, edit);
    assert.equal(maker.world.options.INITIAL_TIME, undefined);
    // Switching tabs discards the invalid editor without committing the prefix digit.
    maker.go('finish');
    assert.equal(maker.optionError, null);
    assert.equal(maker.world.options.INITIAL_TIME, undefined);
  }
});

test('invalid edit reverts to a previously committed value and valid hours still launch', async (t) => {
  const { maker, done, press } = setupWorldMaker(t, { options: [initialTimeOption] });
  let edit = document.getElementById('wd-value');
  edit.focus();
  edit.value = '12';
  edit.dispatch('input', { target: edit });
  assert.equal(maker.world.options.INITIAL_TIME, 12);
  // Commit 12 in a separate editing session, then type 2 then 4.
  press('Enter', edit, false);
  edit = document.getElementById('wd-value');
  edit.focus();
  edit.value = '2';
  edit.dispatch('input', { target: edit });
  edit.value = '24';
  edit.dispatch('input', { target: edit });
  assert.equal(maker.world.options.INITIAL_TIME, 12);
  assert.equal(edit.getAttribute('aria-invalid'), 'true');
  await maker.start();
  assert.equal(done(), null);
  // Pressing Enter restores the committed value and unblocks starting.
  press('Enter', edit, false);
  assert.equal(maker.world.options.INITIAL_TIME, 12);
  assert.equal(maker.optionError, null);
  edit = document.getElementById('wd-value');
  edit.focus();
  edit.value = '2';
  edit.dispatch('input', { target: edit });
  edit.value = '23';
  edit.dispatch('input', { target: edit });
  assert.equal(edit.getAttribute('aria-invalid'), 'false');
  assert.equal(maker.world.options.INITIAL_TIME, 23);
  await maker.start();
  assert.equal(done().setup.options.INITIAL_TIME, 23);
});
