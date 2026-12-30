import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { renderListModal } from '../panels.js';
import { translateDomKey } from '../protocol.js';

const id = 'armor-layers';
const physical = '9007199254740995';
const pick = action => ({
  cmd: 'choose', panel: id, row: 'btzefg'.includes(action) ? 0 : physical, action,
});
function armor(keys) {
  const rows = [{ id: physical, selected: true, enabled: true, cells: ['jacket'], command: pick('.') }];
  const actions = [...keys].map(key => ({ key, label: 'action ' + key, pick: pick(key) }));
  return {
    overmap_mini: { kind: 'scenario' }, mode: 'panel', map: false,
    navigation: ['k', 'j', '/'].map(key => ({ key, label: 'nav ' + key, pick: { cmd: 'key', key } })),
    list: { id, title: 'Sort Armor', rows, actions },
  };
}
const input = (snapshot, key, extra) => translateDomKey({ key, ...extra }, snapshot, { keymap: 'bn' })?.command;

// Check the actual SORT_ARMOR bindings. Uppercase S sorts all garments,
// whereas s and Enter select the current physical copy for moving.
test('SORT_ARMOR uses the original bindings on the selected garment', () => {
  const data = JSON.parse(readFileSync(new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url)));
  const main = armor('.ucvabtzefg');
  const keys = {
    MOVE_ARMOR: '.', SORT_ARMOR: 'z', REMOVE_ARMOR: 'u', CHANGE_SIDE: 'c', TOGGLE_CLOTH: 'v',
    EQUIP_ARMOR: 'e', EQUIP_ARMOR_HERE: 'f', ASSIGN_INVLETS: 'a', USAGE_HELP: 'g',
  };
  for (const [name, action] of Object.entries(keys)) {
    const binding = data.find(row => row.category === 'SORT_ARMOR' && row.id === name);
    assert(binding, name);
    for (const { key } of binding.bindings.filter(b => b.input_method === 'keyboard')) {
      const dom = key === 'RETURN' ? 'Enter' : key;
      assert.deepEqual(input(main, dom), pick(action), name);
      assert.equal(input(main, dom, { repeat: true }), undefined, name);
    }
  }
  assert.deepEqual(input(main, 'ㄴ', { code: 'KeyS' }), pick('.'));
  assert.deepEqual(input(main, 'ㅕ', { code: 'KeyU' }), pick('u'));
  assert.deepEqual(input(main, 'ArrowDown'), { cmd: 'press', key: 'down' });
  const moving = armor('.uiobtzefg');
  for (const [action, names] of Object.entries({ i: ['ArrowUp', 'k', '8'], o: ['ArrowDown', 'j', '2'],
    b: ['ArrowLeft', 'h', '4'], t: ['ArrowRight', 'l', '6'] })) {
    for (const name of names) assert.deepEqual(input(moving, name), pick(action), name);
  }
  assert.deepEqual(input(moving, 'ArrowDown', { code: 'Numpad2' }), pick('o'));
});

// The question owns y/n alone, and Enter says No as in BN. Repeating u or
// receiving stale labels cannot remove, sort or swap another item.
test('equipment questions and the wear list never inherit layer shortcuts', () => {
  const confirm = armor('yn');
  for (const key of ['y', 'Y', 'n', 'N']) {
    assert.deepEqual(input(confirm, key), pick(key.toLowerCase()));
    assert.equal(input(confirm, key, { repeat: true }), undefined);
  }
  for (const key of ['s', 'S', 'u', 'd', 'r', 'H', 'e', 'E', 'c', 'F1', '/']) {
    assert.equal(input(confirm, key), undefined, key);
  }
  assert.deepEqual(input(confirm, 'Enter'), pick('n'));
  assert.equal(input(confirm, 'Enter', { repeat: true }), undefined);
  assert.deepEqual(input(confirm, 'Escape'), { cmd: 'press', key: 'esc' });
  const wear = armor('.');
  assert.deepEqual(input(wear, 'Enter'), pick('.'));
  assert.equal(input(wear, 's'), undefined);
  const stale = armor('uz');
  stale.list.actions[0].pick.row = 123;
  assert.equal(input(stale, 'u'), undefined);
  assert.equal(input(armor('ud'), 'u'), undefined);
  for (const key of ['d', 'z', 'v', 'i', 'o', 'a', 'b', 't', 'g', 'f']) {
    assert.equal(input(armor('.ucvabtzefg'), key), undefined, key);
  }
});

// Render real legend buttons with a minimal DOM. Touch and keyboard must
// produce the same command, even when the physical id exceeds 2^53.
test('armor legend buttons show the BN key and use its exact command', t => {
  const node = () => ({
    dataset: {}, children: [], handlers: {}, text: '',
    get textContent() { return this.text + this.children.map(item => item.textContent).join(''); },
    set textContent(text) { this.text = text; this.children = []; },
    appendChild(item) { this.children.push(item); },
    addEventListener(key, handler) { this.handlers[key] = handler; },
    setAttribute() {}, querySelector() { return null; },
  });
  const old = globalThis.document;
  globalThis.document = { createElement: node, createDocumentFragment: node };
  t.after(() => { if (old === undefined) delete globalThis.document; else globalThis.document = old; });
  const sent = [];
  const handlers = { keymap: 'bn', onCommand(cmd) { sent.push(cmd); }, onBack() {} };
  const find = (el, cls) => el.className?.split(' ').includes(cls)
    ? el : el.children.map(child => find(child, cls)).find(Boolean);
  const show = snapshot => {
    const modal = node();
    renderListModal(modal, node(), snapshot, 'player', 'en', handlers);
    return find(modal, 'scenario-controls').children;
  };
  const main = armor('.ucvabtzefgio');
  const buttons = show(main);
  assert(!buttons.some(button => /nav [jk]/.test(button.textContent)));
  assert.deepEqual(show(armor('yn')).map(button => button.textContent), ['[y] action y', '[n] action n']);
  for (const [label, key] of [['s / Enter', 's'], ['u', 'u'], ['S', 'S'], ['e', 'e'], ['E', 'E'],
    ['H', 'H'], ['c', 'c'], ['r', 'r'], ['F1', 'F1'], ['↑', 'ArrowUp'], ['↓', 'ArrowDown'],
    ['←', 'ArrowLeft'], ['→', 'ArrowRight']]) {
    const button = buttons.find(b => b.textContent.startsWith('[' + label + ']'));
    assert(button && !button.disabled, label);
    button.handlers.click();
    assert.deepEqual(sent.pop(), input(main, key), key);
  }
  assert.match(show(armor('.'))[0].textContent, /^\[Enter\]/);
  // Esc answers some questions with No. The button must not say Back then.
  for (const [escape, label] of [[undefined, '[Esc] Back'], ['No', '[Esc] No']]) {
    const snapshot = armor('.');
    snapshot.list.escape = escape;
    const modal = node();
    renderListModal(modal, node(), snapshot, 'player', 'en', handlers);
    assert.equal(find(modal, 'modal-footer').children.at(-1).textContent, label);
  }
});

// Use only the actions offered for this ally's outfit. A garment can
// move, come off or be put back on without changing the player's bindings.
test('companion armor uses only the offered BN layer controls', () => {
  const list = armor('.ubtzefg');
  for (const key of ['s', 'Enter']) assert.deepEqual(input(list, key), pick('.'));
  assert.deepEqual(input(list, 'S'), pick('z'));
  assert.deepEqual(input(list, 'F1'), pick('g'));
  assert.deepEqual(input(list, 'Escape'), { cmd: 'press', key: 'esc' });
  for (const [key, action] of [['u', 'u'], ['e', 'e'], ['E', 'f']]) {
    assert.deepEqual(input(list, key), pick(action));
    assert.equal(input(list, key, { repeat: true }), undefined);
    assert.equal(input(armor('.btzg'), key), undefined);
  }
  for (const key of ['c', 'r', 'H']) assert.equal(input(list, key), undefined, key);
  const moving = armor('.iobtzuefg');
  assert.deepEqual(input(moving, 'ArrowDown'), pick('o'));
  assert.deepEqual(input(moving, 'ArrowUp'), pick('i'));
});

// In the adjacent NPC menu r selects the physical resident. Once inside
// the companion list it must neither assign letters nor restart the game.
test('examine r opens the visible ally armor row only once', () => {
  const row = 2 ** 52 + 23 * 2 ** 20 + 'r'.charCodeAt(0);
  const sort = { cmd: 'choose', panel: 'examine', row, action: '.' };
  const menu = {
    ...armor(''),
    list: { id: 'examine', actions: [], rows: [{ id: row, shortcut: 'r', enabled: true, command: sort }] },
  };
  assert.deepEqual(input(menu, 'r'), sort);
  assert.deepEqual(input(menu, 'ㄱ', { code: 'KeyR' }), sort);
  assert.equal(input(menu, 'r', { repeat: true }), undefined);
  assert.equal(input(menu, 'R'), undefined);
  menu.list.rows = [];
  assert.equal(input(menu, 'r'), undefined);
});
