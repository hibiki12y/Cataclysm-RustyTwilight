import assert from 'node:assert/strict';
import test from 'node:test';
import { KeyRepeatGuard, menuWheelCommand, translateDomKey } from '../protocol.js';

const choose = (row, action) => ({ cmd: 'choose', panel: 'examine', row, action });
const press = key => ({ cmd: 'press', key });
const row = (shortcut, id, enabled = true) => ({ shortcut, id, enabled });
const menu = (rows, keys = []) => ({
  map: false, mode: 'panel', overmap_mini: { kind: 'scenario' },
  list: { id: 'examine', rows, actions: keys.map(key => ({ key, pick: choose(0, key) })) },
});
const input = (state, key, opts = {}) => translateDomKey(
  { key, ...opts }, state, { keymap: 'bn' },
)?.command ?? null;

function warning() {
  const state = menu(['Y', 'N'].map((key, index) => {
    const id = 2 ** 52 + 257 + index * 256;
    return { ...row(key, id), selected: index === 1, command: choose(id, '.') };
  }), ['.']);
  state.list.npc_confirmation = true;
  return state;
}

/// A neutral resident's warning uses YESNO, even though it is carried
/// by the examine panel. Never allow list navigation or a filter to select Yes.
test('NPC warnings use horizontal navigation and capital answers only', () => {
  const state = warning();
  for (const key of ['y', 'n', 'w', 's', 'j', 'k', '8', '2', '/', '.', 'ArrowUp', 'ArrowDown',
    'Home', 'End', 'PageUp', 'PageDown', 'Tab', ' ']) assert.equal(input(state, key), null, key);
  for (const key of ['ArrowLeft', 'h', '4']) assert.deepEqual(input(state, key), press('left'));
  for (const key of ['ArrowRight', 'l', '6']) assert.deepEqual(input(state, key), press('right'));
  for (const [code, name] of [['Numpad4', 'left'], ['Numpad6', 'right'], ['NumpadEnter', 'enter']]) {
    assert.deepEqual(input(state, 'Unidentified', { code }), press(name));
  }
  assert.equal(input(state, 'ArrowUp', { code: 'Numpad8' }), null);
  assert.equal(input(state, 'ArrowDown', { code: 'Numpad2' }), null);
  assert.deepEqual(input(state, 'Escape'), press('esc'));
  assert.deepEqual(input(state, 'Enter'), press('enter'));
  for (const entry of state.list.rows) {
    const key = entry.shortcut;
    assert.deepEqual(input(state, key), entry.command);
    const ime = { code: 'Key' + key, isComposing: true };
    assert.equal(input(state, 'Process', ime), null);
    assert.deepEqual(input(state, 'Process', { ...ime, shiftKey: true }), entry.command);
    assert.equal(input(state, key, { repeat: true }), null);
    entry.command = choose(entry.id + 1, '.');
    assert.equal(input(state, key), null);
  }
  assert.equal(input(state, 'Enter', { repeat: true }), null);
  assert.deepEqual(input({ ...state, map: true }, 'y'), press({ char: 'y' }));
});

/// Releasing Shift while N is held must not take a southeast step after
/// the prompt closes. Held arrows also stay consumed until physical keyup.
test('NPC warning answers and arrows stay consumed after returning to the map', () => {
  const state = warning();
  const map = { map: true, mode: 'move', overmap_mini: state.overmap_mini };
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  for (const [key, code] of [['N', 'KeyN'], ['ArrowLeft', 'ArrowLeft'], ['Enter', 'Enter']]) {
    assert.equal(guard.shouldIgnore({ key, code }, state, opts), false);
    const held = { key: key === 'N' ? 'n' : key, code, repeat: true };
    assert.equal(guard.shouldIgnore(held, state, opts), true);
    assert.equal(guard.shouldIgnore(held, map, opts), true);
    guard.onKeyUp(held);
    if (key !== 'Enter') assert.equal(guard.shouldIgnore(held, map, opts), false);
  }
});

/// A wheel moves selection only. Two rows clamp, longer lists skip
/// disabled choices after the jump, and an answer prompt never scrolls.
test('wheel selection stays on the displayed BN menu and cannot confirm a row', () => {
  const options = { role: 'player', keymap: 'bn' };
  const scroll = (state, deltaY, modifiers = {}, opts = options) =>
    menuWheelCommand({ deltaY, ...modifiers }, state, opts);
  const item = (key, id, enabled = true) => ({ ...row(key, id, enabled), command: choose(id, '.') });
  const curtain = menu([item('p', 11), item('t', 29)], ['p', 't']);
  curtain.list.rows[1].selected = true;
  assert.deepEqual(scroll(curtain, -120), choose(11, ' '));
  assert.equal(scroll(curtain, 120), null);
  assert.equal(scroll(curtain, -120, { ctrlKey: true }), null);
  assert.equal(scroll(curtain, -120, {}, { ...options, role: 'watch' }), null);
  assert.equal(scroll(warning(), -120), null);
  const id = '9223372036854775809';
  const state = menu([item('t', 1), item('s', 2, false), item('w', 3), item('r', 4, false), item('i', id)]);
  state.list.rows[0].selected = true;
  assert.deepEqual(scroll(state, 1), choose(id, ' '));
  state.list.rows[4].command.row = '9223372036854775810';
  assert.equal(scroll(state, 1), null);
  state.list.edit = {};
  assert.equal(scroll(state, 1), null);
});

/// A delayed action list must not resurrect a filtered or disabled shortcut.
test('curtain removal requires a visible enabled t with the exact case', () => {
  const peek = row('p', 11);
  const tear = row('t', 29);
  const curtain = menu([peek, tear], ['p', 't']);
  assert.deepEqual(input(curtain, 't'), choose(0, 't'));
  assert.equal(input(curtain, 'T', { shiftKey: true, code: 'KeyT' }), null);
  assert.equal(input(curtain, 't', { repeat: true }), null);
  const filtered = menu([peek], ['p', 't']);
  assert.deepEqual(input(filtered, 'p'), choose(0, 'p'));
  for (const key of ['t', 'T', 'P']) assert.equal(input(filtered, key), null, key);
  assert.equal(input(menu([], ['t']), 't'), null);
  assert.equal(input(menu([{ ...row('t', 29, false), detail: 'Unavailable' }], ['t']), 't'), null);
  assert.deepEqual(input({ ...filtered, editing: true }, 'T'), press({ char: 'T' }));
  const legacy = menu(undefined, ['p', 't']);
  assert.equal(input(legacy, 'T'), null);
  assert.deepEqual(input(legacy, 'p'), choose(0, 'p'));
});

/// A portable table offers both t and T. The physical key during IME
/// composition must preserve Shift, and filtering must not redirect it.
test('tourist table flip and take-down use distinct examine shortcuts', () => {
  const table = menu([row('g', 11), row('t', 12), row('T', 13), row('c', 14)], ['g', 't', 'T', 'c']);
  const shifted = { shiftKey: true, code: 'KeyT' };
  assert.deepEqual(input(table, 't'), choose(0, 't'));
  assert.deepEqual(input(table, 'T', shifted), choose(0, 'T'));
  assert.deepEqual(input(table, 'Process', { ...shifted, isComposing: true }), choose(0, 'T'));
  assert.equal(input(table, 'T', { ...shifted, repeat: true }), null);
  table.list.rows.splice(2, 1);
  assert.equal(input(table, 'T', shifted), null);
  assert.deepEqual(input(table, 't'), choose(0, 't'));
});

/// NPC actions keep distinct letter cases. Only a two-answer yes/no
/// prompt accepts uppercase aliases, and unrelated navigation still works.
test('examine shortcuts preserve NPC choices, confirmation aliases and navigation', () => {
  const npc = menu([row('s', 10), row('S', 12), row('w', 15), { ...row('i', 20, false), detail: 'Unavailable' }]);
  assert.deepEqual(input(npc, 's'), choose(10, '.'));
  assert.deepEqual(input(npc, 'S'), choose(12, '.'));
  assert.deepEqual(input(npc, 'w'), choose(15, '.'));
  assert.equal(input(npc, 'i'), null);
  assert.equal(input(npc, 'S', { repeat: true }), null);
  assert.equal(input(menu([row('s', 10)]), 'S'), null);
  const filtered = menu([row('w', 15)], ['w', 's']);
  assert.equal(input(filtered, 's'), null);
  assert.deepEqual(input(filtered, 'w'), choose(0, 'w'));
  const confirm = menu([row('y', 11), row('n', 12)], ['y', 'n']);
  assert.deepEqual(input(confirm, 'Y'), choose(0, 'y'));
  assert.deepEqual(input(confirm, 'N'), choose(0, 'n'));
  assert.equal(input(menu([row('y', 11)]), 'Y'), null);
  for (const key of 'jkws') assert.equal(input(confirm, key), null, key);
  assert.deepEqual(input(confirm, '/'), press({ char: '/' }));
  for (const [key, name] of [['ArrowDown', 'down'], ['ArrowUp', 'up'], ['Escape', 'esc'], ['Enter', 'enter']]) {
    assert.deepEqual(input(confirm, key), press(name));
  }
  assert.deepEqual(input({ ...confirm, map: true }, 'y'), press({ char: 'y' }));
});

/// A disabled hotkey cannot select its row or leak into save, restart
/// or quit. A body-part prompt can explicitly offer q to cancel.
test('examine ignores disabled and unbound keys but honors a displayed q', () => {
  const npc = menu([row('t', 1), row('s', 2, false), row('p', 3, false), row('r', 4, false)]);
  for (const key of ['s', 'p', 'r', 'q', 'Q', ' ']) assert.equal(input(npc, key), null, key);
  assert.deepEqual(input(npc, 'Escape'), press('esc'));
  const body = menu([row('1', 5), row('q', 6)]);
  assert.deepEqual(input(body, 'q'), choose(6, '.'));
  for (const key of ['Q', ' ']) assert.equal(input(body, key), null, key);
});

/// CRT's list keys would wrap from Peek to Tear down before Enter.
/// Only BN navigation or a visible shortcut may change that selection.
test('unbound examine letters cannot move the cursor onto curtain removal', () => {
  const peek = { ...row('p', 11), selected: true };
  const curtain = { ...menu([peek, row('t', 29)], ['.', 'p', 't']), scrollable: true };
  for (const key of 'wsjkWSJK28') assert.equal(input(curtain, key), null, key);
  assert.equal(input(curtain, 'Process', { code: 'KeyW', isComposing: true }), null);
  assert.equal(input(curtain, 'ㄴ', { code: 'KeyS' }), null);
  assert.deepEqual(input(curtain, 'Process', { code: 'KeyP', isComposing: true }), choose(0, 'p'));
  assert.deepEqual(input(curtain, 'ArrowDown'), press('down'));
  assert.deepEqual(input(curtain, 'ArrowUp'), press('up'));
  assert.deepEqual(input(curtain, 'ArrowDown', { code: 'Numpad2' }), press('down'));
  assert.deepEqual(input(curtain, '8', { code: 'Numpad8' }), press('up'));
  assert.deepEqual(input(curtain, 'Enter'), press('enter'));
  assert.deepEqual(input({ ...curtain, editing: true }, 'w'), press({ char: 'w' }));
  assert.deepEqual(translateDomKey({ key: 'w' }, curtain, { keymap: 'crt' })?.command, press({ char: 'w' }));
});

/// BN's confirm key is Enter. Neither a literal full stop nor a disabled
/// peek may select or commit the tear-down command on an open window.
test('unbound keys in the curtain menu cannot choose the current action', () => {
  const opened = menu([row('p', 11, false), { ...row('t', 29), selected: true }], ['.', 't']);
  assert.deepEqual(input(opened, 'Enter'), press('enter'));
  for (const key of ['.', 'p', 'P', 'T']) assert.equal(input(opened, key), null, key);
  assert.equal(input(opened, 'Enter', { repeat: true }), null);
  assert.deepEqual(input({ ...opened, editing: true }, '.'), press({ char: '.' }));
  assert.deepEqual(input({ ...opened, map: true }, '.'), press({ char: '.' }));
});
