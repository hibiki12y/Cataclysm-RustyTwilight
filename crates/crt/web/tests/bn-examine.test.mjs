import assert from 'node:assert/strict';
import test from 'node:test';
import { translateDomKey } from '../protocol.js';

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
  assert.deepEqual(input(menu([{ ...row('t', 29, false), detail: 'Unavailable' }], ['t']), 't'), choose(29, ' '));
  assert.deepEqual(input({ ...filtered, editing: true }, 'T'), press({ char: 'T' }));
  const legacy = menu(undefined, ['p', 't']);
  assert.equal(input(legacy, 'T'), null);
  assert.deepEqual(input(legacy, 'p'), choose(0, 'p'));
});

/// NPC actions keep distinct letter cases. Only a two-answer yes/no
/// prompt accepts uppercase aliases, and unrelated navigation still works.
test('examine shortcuts preserve NPC choices, confirmation aliases and navigation', () => {
  const npc = menu([row('s', 10), row('S', 12), row('w', 15), { ...row('i', 20, false), detail: 'Unavailable' }]);
  assert.deepEqual(input(npc, 's'), choose(10, '.'));
  assert.deepEqual(input(npc, 'S'), choose(12, '.'));
  assert.deepEqual(input(npc, 'w'), choose(15, '.'));
  assert.deepEqual(input(npc, 'i'), choose(20, ' '));
  assert.equal(input(npc, 'S', { repeat: true }), null);
  assert.equal(input(menu([row('s', 10)]), 'S'), null);
  const confirm = menu([row('y', 11), row('n', 12)], ['y', 'n']);
  assert.deepEqual(input(confirm, 'Y'), choose(0, 'y'));
  assert.deepEqual(input(confirm, 'N'), choose(0, 'n'));
  assert.equal(input(menu([row('y', 11)]), 'Y'), null);
  for (const key of 'jkws/') assert.deepEqual(input(confirm, key), press({ char: key }));
  for (const [key, name] of [['ArrowDown', 'down'], ['ArrowUp', 'up'], ['Escape', 'esc'], ['Enter', 'enter']]) {
    assert.deepEqual(input(confirm, key), press(name));
  }
  assert.deepEqual(input({ ...confirm, map: true }, 'y'), press({ char: 'y' }));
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
