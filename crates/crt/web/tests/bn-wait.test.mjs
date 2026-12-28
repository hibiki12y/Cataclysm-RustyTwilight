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
