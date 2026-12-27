import assert from 'node:assert/strict';
import test from 'node:test';
import { indexCatalog, newDraft } from '../creation-model.js';
import { CharacterCreator } from '../creation.js';

const catalog = indexCatalog({
  scenarios: [{ id: 'evacuee', professions: ['unemployed'], locations: ['shelter'] }],
  professions: [{ id: 'unemployed' }, { id: 'pilot' }],
  traits: [{ id: 'MYOPIC' }],
  skills: [{ id: 'melee' }],
  locations: [{ id: 'shelter' }],
});
const survivor = newDraft(catalog, 'Robin', '42').character;
const hidden = [
  { ...survivor, name: 'Alex', scenario: 'mod_start' },
  { ...survivor, name: 'Min', profession: 'mod_job' },
  { ...survivor, name: 'Sam', profession: 'pilot' },
];

// Exercise the real preset buttons without drawing the decorative canvas.
function element() {
  return {
    children: [],
    append(...nodes) { this.children.push(...nodes); },
    addEventListener(type, handler) { this[type] = handler; },
    focus() {
      if (document.activeElement === this) return;
      document.activeElement?.blur?.();
      document.activeElement = this;
    },
    scrollIntoView() {},
    matches() { return false; },
    setAttribute() {},
    getContext() { return null; },
  };
}

function setup(t) {
  const data = new Map();
  const globals = {
    localStorage: { getItem: (key) => data.get(key) ?? null, setItem: (key, value) => data.set(key, value) },
    document: { createElement: element },
  };
  for (const [key, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => {
      if (original) Object.defineProperty(globalThis, key, original);
      else delete globalThis[key];
    });
  }
  const creator = Object.assign(Object.create(CharacterCreator.prototype), {
    catalog, account: 'account.player', lang: 'en', step: 'overview',
    draft: newDraft(catalog, 'Lee', '42'), result: { valid: true },
    left: element(), right: element(), keys: element(), status() {}, render() {}, focusStep() {}, refresh() {}, go() {},
  });
  const write = (rows) => data.set(creator.presetKey, JSON.stringify(rows));
  const read = () => JSON.parse(data.get(creator.presetKey));
  const rows = () => {
    creator.presets();
    const list = creator.left.children.find((child) => child.className === 'cg-list');
    return list.children.filter((child) => child.className === 'cg-row');
  };
  write([survivor, ...hidden]);
  return { creator, data, write, read, rows };
}

// Use the rendered controls and their blur handlers. A focused button gets
// its normal Enter activation only if the dialog did not consume the key.
function picker(t, saved) {
  const { creator, read, write, rows } = setup(t);
  write(saved);
  Object.assign(creator, { dialog: { open: true }, tabs: { isConnected: true }, pickingPreset: true });
  const available = rows();
  creator.left.querySelectorAll = (selector) => selector === '.cg-row' ? available : [];
  for (const row of available) {
    row.querySelector = (selector) => row.children.find((child) => '.' + child.className === selector);
    for (const control of row.children) control.closest = (selector) => selector === '.cg-row' ? row : null;
  }
  const press = (key) => {
    const target = document.activeElement;
    let prevented = false;
    creator.key({ key, target, stopPropagation() {}, preventDefault() { prevented = true; } });
    if (!prevented && key === 'Enter') target.click();
    return document.activeElement;
  };
  return { creator, read, available, press };
}

/// Wrap past unavailable presets in both directions. Only Enter should
/// replace the draft with the survivor whose button holds focus.
test('preset arrows and j/k wrap between available survivors and Enter loads the focused one', (t) => {
  const sky = { ...survivor, name: 'Sky' };
  const { creator, available, press } = picker(t, [survivor, ...hidden, sky, { ...survivor, name: 'Casey' }]);
  const [[first], [second], [last]] = available.map((row) => row.children);
  first.focus();
  assert.equal(press('ArrowUp'), last);
  assert.equal(press('j'), first);
  assert.equal(press('k'), last);
  assert.equal(press('ArrowDown'), first);
  assert.equal(press('ArrowDown'), second);
  assert.equal(creator.o.name, 'Lee');
  press('Enter');
  assert.deepEqual(creator.o, sky);
});

/// Return to Delete after moving to a different row. The next Enter must
/// ask for confirmation again instead of removing a survivor.
test('moving away from a preset deletion cancels confirmation and focuses Load', (t) => {
  const saved = [survivor, { ...survivor, name: 'Sky' }];
  const { available, read, press } = picker(t, saved);
  const [, remove] = available[0].children;
  remove.focus();
  press('Enter');
  assert.equal(remove.textContent, 'Confirm');
  assert.equal(press('j'), available[1].children[0]);
  assert.equal(remove.textContent, 'Delete');
  remove.focus();
  press('Enter');
  assert.equal(remove.textContent, 'Confirm');
  assert.deepEqual(read(), saved);
});

/// With only one survivor the row stays the same, but leaving Delete must still disarm it.
test('a single preset wraps from Delete to Load and cancels confirmation', (t) => {
  const { available, read, press } = picker(t, [survivor]);
  const [load, remove] = available[0].children;
  remove.click();
  assert.equal(press('ArrowUp'), load);
  assert.equal(remove.textContent, 'Delete');
  assert.deepEqual(read(), [survivor]);
});

/// Unavailable presets leave a notice in the list. A movement key must not try to focus it.
test('preset navigation leaves focus in place if no saved character is available', (t) => {
  const { creator, press } = picker(t, hidden);
  creator.right.focus();
  assert.equal(press('j'), creator.right);
});

test('saving and editing a preset retains unavailable scenarios, professions and pairs', (t) => {
  const { creator, read } = setup(t);
  creator.savePreset();
  assert.deepEqual(read(), [creator.o, survivor, ...hidden]);
  creator.o.height_cm = 180;
  creator.savePreset();
  assert.deepEqual(read(), [creator.o, survivor, ...hidden]);
  creator.o.name = ' Alex ';
  creator.savePreset();
  assert.match(creator.notice, /different name/);
  assert.equal(read().length, 5);
  assert.deepEqual(read().slice(1), [survivor, ...hidden]);
});

test('only compatible presets can be picked, and confirmed deletion leaves the others intact', (t) => {
  const { creator, read, rows } = setup(t);
  const available = rows();
  assert.equal(available.length, 1);
  const [pick, remove] = available[0].children;
  pick.click();
  assert.deepEqual(creator.o, survivor);
  remove.click();
  assert.deepEqual(read(), [survivor, ...hidden]);
  remove.click();
  assert.deepEqual(read(), hidden);
});

test('deletion cannot erase a newer version saved from another tab', (t) => {
  const { read, write, rows } = setup(t);
  const remove = rows()[0].children[1];
  remove.click();
  const newer = [{ ...survivor, height_cm: 163 }, ...hidden];
  write(newer);
  remove.click();
  assert.deepEqual(read(), newer);
});

test('guest sign-in copies only the selected preset and protects unavailable namesakes', (t) => {
  const { creator, data, read } = setup(t);
  const guest = 'crt.survivors.v1.guest';
  const original = JSON.stringify([creator.o, { ...creator.o, name: 'Alex' }, { ...creator.o, name: 'Sky' }]);
  data.set(guest, original);
  creator.copyGuestPreset();
  const expected = [structuredClone(creator.o), survivor, ...hidden];
  assert.deepEqual(read(), expected);
  creator.o.name = 'Alex';
  creator.copyGuestPreset();
  assert.deepEqual(read(), expected);
  assert.equal(data.get(guest), original);
});

test('an unreadable preset collection survives both manual save and guest sign-in', (t) => {
  const { creator, data } = setup(t);
  data.set('crt.survivors.v1.guest', JSON.stringify([creator.o]));
  for (const raw of ['[broken', '{}', 'null']) {
    data.set(creator.presetKey, raw);
    creator.savePreset();
    assert.match(creator.notice, /cannot save/i);
    creator.copyGuestPreset();
    assert.equal(data.get(creator.presetKey), raw);
  }
});
