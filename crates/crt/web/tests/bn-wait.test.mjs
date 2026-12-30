import assert from 'node:assert/strict';
import test from 'node:test';
import { translateDomKey } from '../protocol.js';

const map = { mode: 'move', map: true, overmap_mini: { kind: 'scenario' } };
const input = (state, key, options = {}) => translateDomKey({ key, ...options }, state, { keymap: 'bn' });
const cmd = command => ({ kind: 'command', command });
const press = key => cmd({ cmd: 'press', key });
function menu(keys) {
  const rows = [...keys].map((key, i) => ({ id: 100 + i, enabled: true, cells: [key, 'label'] }));
  return { ...map, mode: 'panel', map: false, scrollable: true, list: { id: 'wait', rows } };
}

// An imported world keeps its numbered waits. Only the sleep key opens
// the bedtime list, even when the keyboard reports the physical key.
test('an imported BN world separates sleep from the numbered wait', () => {
  const imported = { ...map, overmap_mini: { kind: 'bn' } };
  const sleep = cmd({ cmd: 'panel', id: 'sleep' });
  assert.deepEqual(input(imported, '$'), sleep);
  assert.deepEqual(input(imported, 'Process', { code: 'Digit4', shiftKey: true, isComposing: true }), sleep);
  assert.equal(input(imported, '$', { repeat: true }), null);
  assert.equal(input({ ...imported, hud: { finished: true } }, '$'), null);
  for (const guard of [{ editing: true }, { status: { slots: { selected: 0 } } }, { mode: 'rest' }]) {
    assert.notDeepEqual(input({ ...imported, ...guard }, '$'), sleep);
  }
  assert.deepEqual(input(imported, '|'), press({ char: '~' }));
  assert.deepEqual(input(imported, '^'), press({ char: '$' }));
  assert.deepEqual(input({ ...imported, map: false, mode: 'rest' }, 'Z'), press({ char: 'Z' }));
  assert.deepEqual(translateDomKey({ key: '$' }, imported, { keymap: 'crt' }), press({ char: '$' }));
  for (const kind of ['campaign', 'valley']) {
    assert.deepEqual(input({ ...map, overmap_mini: { kind } }, '$'), press({ char: '~' }));
  }
});

// What: g and the comma open the pickup window of BN in an imported world.
// Why: both opened the short list of the things nearby, which takes one
// thing at a time. How: press them on the map, with a stop in between, at
// the question for a square and in a valley, which keeps its list.
test('an imported BN world picks up in the window of a new game', () => {
  const imported = { ...map, overmap_mini: { kind: 'bn' } };
  assert.deepEqual(input(imported, 'g'), cmd({ cmd: 'action', id: 'pickup' }));
  assert.deepEqual(input(imported, ','), cmd({ cmd: 'action', id: 'pickup_all' }));
  for (const key of ['g', ',']) {
    assert.equal(input(imported, key, { repeat: true }), null);
    assert.equal(input({ ...imported, hud: { finished: true } }, key), null);
    assert.deepEqual(input({ ...map, overmap_mini: { kind: 'valley' } }, key), press({ char: ',' }));
  }
  const square = { ...imported, mode: 'panel', list: { id: 'pickup', rows: [] } };
  const asked = { ...square, overmap_mini: map.overmap_mini };
  for (const key of ['ArrowLeft', '7', 'l', '.', 'Escape']) {
    assert.deepEqual(input(square, key), input(asked, key), key);
  }
  const open = { ...imported, mode: 'nearby', map: false, inventory: { pickup: {}, rows: [] } };
  assert.deepEqual(input(open, 'a'), cmd({ cmd: 'action', id: 'pickup/key/a' }));
  assert.deepEqual(input(open, 'Enter'), cmd({ cmd: 'action', id: 'pickup/key/.' }));
});

// A number can set an alarm only on its own page. Neither 2 nor Z should
// start a five-minute wait while answering the sleep question.
test('an imported sleep question accepts only the displayed bedtime choices', () => {
  for (const keys of ['YSN', 'N3456789']) {
    const state = menu(keys);
    state.overmap_mini = { kind: 'bn' };
    state.list.id = 'sleep';
    for (const row of state.list.rows) {
      for (const key of [row.cells[0], row.cells[0].toLowerCase()]) {
        assert.deepEqual(input(state, key), cmd({ cmd: 'choose', panel: 'sleep', row: row.id, action: '.' }));
        assert.equal(input(state, key, { repeat: true }), null);
      }
    }
    for (const key of 'zZ012') assert.equal(input(state, key), null);
    assert.deepEqual(input(state, 'Escape'), press('esc'));
    assert.deepEqual(input({ ...state, editing: true }, 'n'), press({ char: 'n' }));
  }
});

// Only the live question can bind a wait key. The next page reuses w for
// stamina and the alarm page reuses the digits with different durations.
test('scenario wait shortcuts use the displayed case-sensitive BN rows, never raw history keys', () => {
  assert.deepEqual(input(map, '|'), cmd({ cmd: 'panel', id: 'wait' }));
  for (const keys of ['wa', '123456c', 'w123456cdnkmW', '0123456789dnkmx']) {
    const state = menu(keys);
    for (const { cells, id } of state.list.rows) {
      assert.deepEqual(input(state, cells[0]), cmd({ cmd: 'choose', panel: 'wait', row: id, action: '.' }));
      assert.equal(input(state, cells[0], { repeat: true }), null);
    }
    for (const key of 'wWackdmnx0123456789z') {
      if (!keys.includes(key)) assert.equal(input(state, key), null, key);
    }
    assert.deepEqual(input(state, 'Enter'), press('enter'));
    assert.deepEqual(input(state, 'Escape'), press('esc'));
    assert.deepEqual(input(state, 'ArrowDown'), press('down'));
    assert.equal(input(state, 'Enter', { repeat: true }), null);
  }
});

// Both NumLock states navigate the list. The top row chooses a waiting
// time. In the text field all of these keystrokes belong to the editor.
test('wait duration input and numeric keypad navigation leave the wait menu shortcuts alone', () => {
  const state = menu('123456cdnkmW');
  assert.deepEqual(input(state, '2', { code: 'Numpad2' }), press('down'));
  assert.deepEqual(input(state, 'ArrowUp', { code: 'Numpad8' }), press('up'));
  assert.deepEqual(input(state, '2', { code: 'Digit2' }), cmd({ cmd: 'choose', panel: 'wait', row: 101, action: '.' }));
  for (const char of '1HmDsWc') {
    assert.deepEqual(input({ ...state, editing: true }, char), press({ char }));
  }
  assert.deepEqual(input({ ...map, overmap_mini: undefined }, '|'), press({ char: '~' }));
  assert.deepEqual(input({ ...map, mode: 'rest', map: false }, '4'), press({ char: '4' }));
});

// BN asks before it stops a disturbed wait. Send its four letters in either
// case and Esc, which means No there. A held key must not answer the next
// question, and no other key may close this one.
test('the question of a disturbed wait takes the keys of BN', () => {
  const rows = ['Y', 'N', 'M', 'I'].map((key, at) => ({ id: at + 1, enabled: true, selected: !at, cells: [key, key] }));
  const asked = { mode: 'panel', map: false, overmap_mini: { kind: 'scenario' }, list: { id: 'interrupted', rows } };
  const input = event => translateDomKey(event, asked, { keymap: 'bn' });
  for (const [key, row] of [['y', 1], ['Y', 1], ['n', 2], ['Escape', 2], ['m', 3], ['i', 4]]) {
    assert.deepEqual(input({ key }).command, { cmd: 'choose', panel: 'interrupted', row, action: '.' }, key);
    assert.deepEqual(input({ key, repeat: true }), { kind: 'local', action: 'noop' });
  }
  for (const key of ['q', ' ', 'p', 'r']) assert.equal(input({ key }), null, key);
});
