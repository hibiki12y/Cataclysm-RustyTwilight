import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { KeyRepeatGuard, resolveWatcherKeyAction, transferChoice, translateDomKey } from '../protocol.js';

const bindings = JSON.parse(readFileSync(new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url)));
const choose = (action, row = 0) => ({ cmd: 'choose', panel: 'transfer', action, row });
const command = command => ({ kind: 'command', command });
const press = key => command({ cmd: 'press', key });
const local = action => ({ kind: 'local', action });
const input = (state, key, extra = {}) => translateDomKey({ key, ...extra }, state, { keymap: 'bn' });
const itemKeys = '.mgeun';

function inventory(id = 42) {
  const actions = [...'hliavxo123456789z' + itemKeys].map(key => ({
    key, pick: choose(key, itemKeys.includes(key) ? id : 0),
  }));
  return {
    overmap_mini: { kind: 'scenario' }, mode: 'panel', map: false, scrollable: true,
    list: {
      id: 'transfer', actions, transfer: { active: 0, locations: ['i', '5'] },
      rows: [{ id, selected: true, enabled: true, command: choose(' ', id) }],
    },
  };
}

// Check both inherited and context-specific BN keys. In this menu the
// numeric keypad changes location even though the item list scrolls.
test('advanced inventory routes BN keys to the active pane and its offered item', () => {
  const state = inventory();
  const whole = {
    LEFT: 'h', RIGHT: 'l', TOGGLE_TAB: 'l', TOGGLE_VEH: 'v', ITEMS_INVENTORY: 'i',
    ITEMS_AROUND: 'a', ITEMS_NW: '7', ITEMS_N: '8', ITEMS_NE: '9', ITEMS_W: '4', ITEMS_CE: '5',
    ITEMS_E: '6', ITEMS_SW: '1', ITEMS_S: '2', ITEMS_SE: '3', RESET_FILTER: 'x', SORT: 'o', MOVE_ALL_ITEMS: 'z',
  };
  const item = {
    MOVE_SINGLE_ITEM: '.', MOVE_VARIABLE_ITEM: 'm', MOVE_ITEM_STACK: 'g',
    EXAMINE: 'e', TOGGLE_FAVORITE: 'u', TOGGLE_AUTO_PICKUP: 'n',
  };
  const expected = {
    ...Object.fromEntries(Object.entries(whole).map(([id, action]) => [id, command(choose(action))])),
    ...Object.fromEntries(Object.entries(item).map(([id, action]) => [id, command(choose(action, 42))])),
    FILTER: press({ char: '/' }), QUIT: press('esc'), HELP_KEYBINDINGS: local('toggle_keybindings'),
    PAGE_UP: press('page_up'), PAGE_DOWN: press('page_down'),
  };
  const names = {
    LEFT: 'ArrowLeft', RIGHT: 'ArrowRight', TAB: 'Tab', RETURN: 'Enter',
    ESC: 'Escape', SPACE: ' ', PPAGE: 'PageUp', NPAGE: 'PageDown',
  };
  for (const [id, result] of Object.entries(expected)) {
    const row = bindings.find(b => b.id === id && b.category === 'ADVANCED_INVENTORY')
      ?? bindings.find(b => b.id === id && !b.category);
    const keys = row?.bindings.filter(b => b.input_method === 'keyboard') ?? [];
    assert.ok(keys.length, id);
    for (const { key } of keys) {
      const actual = key.startsWith('NUMPAD_')
        ? input(state, 'Unidentified', { code: 'Numpad' + key.at(-1) })
        : input(state, names[key] ?? key);
      assert.deepEqual(actual, result, id + ' ' + key);
    }
  }
  state.list.transfer.active = 1;
  assert.deepEqual(input(state, 'Tab', { shiftKey: true }), command(choose('h')));
  assert.deepEqual(input(state, 'ArrowUp', { code: 'Numpad8' }), command(choose('8')));
  assert.deepEqual(input(state, 'Enter', { code: 'NumpadEnter' }), command(choose('.', 42)));
  assert.deepEqual(input(state, 'Process', { code: 'KeyF', isComposing: true }), press({ char: '/' }));
  for (const key of ['.', 'g', 'z', 'x', 'u', 'n', 'P', 'w', 'W', 'c', 'C', 'd', 'D', 't', 'T', '<', '>']) {
    assert.equal(input(state, key), null, key);
  }
});

// Stale snapshots must not turn a pane switch, filter, or a missing item
// into a move of the legacy "everything" row. Preserve exact 64-bit ids.
test('transfer rejects missing and stale choices, hidden rows and whole-place item commands', () => {
  const id = '18446744073709551614';
  const state = inventory(id);
  assert.deepEqual(input(state, 'M'), command(choose('g', id)));
  for (const row of [0, 1, 3, -2, 2 ** 53, '2', '18446744073709551615', '18446744073709551616', 'bad2']) {
    const place = inventory(row);
    for (const key of ['Enter', 'm', 'M', ',', 'e', 'p', '*']) assert.equal(input(place, key), null, key);
  }
  const move = state.list.actions.find(action => action.key === '.');
  for (const pick of [null, { cmd: 'restart' }, choose('.', 6), choose('g', id), { ...choose('.', id), panel: 'wait' }]) {
    move.pick = pick;
    assert.equal(input(state, 'Enter'), null);
  }
  state.list.actions.find(a => a.key === 'v').pick = choose('v', id);
  assert.equal(input(state, 'V'), null);
  state.list.rows[0].enabled = false;
  assert.equal(input(state, 'M'), null);
  state.list.rows = [];
  assert.equal(input(state, 'm'), null);
  assert.equal(input(state, ','), null);
  assert.deepEqual(input(state, 'h'), command(choose('h')));
  state.list.actions = [];
  for (const key of ['M', 'm', 'h', 'v', 'f', 'R', 'p', 'Enter', '5', ',']) {
    assert.deepEqual(input(state, key), key === 'f' ? press({ char: '/' }) : null, key);
  }
  const legacy = inventory(1);
  delete legacy.list.transfer;
  legacy.list.actions = [...'.xchvbf'].map(key => ({ key, pick: choose(key, 1) }));
  for (const key of ['h', 'l', 'v', 'V', 'Enter', '.', 'b', 'c', 'x', ',', '5']) {
    assert.equal(input(legacy, key), null, key);
  }
  for (const key of ['f', 'F', '/']) assert.deepEqual(input(legacy, key), press({ char: '/' }));
  legacy.list.passage = { paragraphs: ['Detail'] };
  assert.deepEqual(input(legacy, 'Enter'), press('esc'));
  assert.deepEqual(input(legacy, 'Escape'), press('esc'));
});

// Buttons and the help panel must never advertise a choice that its key
// would refuse. Open prompts and dangerous or missing rows disable moves.
test('transfer clicks and keyboard share the same choice validation', () => {
  const { list } = inventory();
  assert.equal(transferChoice(list, '.'), list.actions.find(item => item.key === '.').pick);
  for (const partial of [
    { rows: null }, { actions: null }, { transfer: { active: 2 } }, { edit: { label: 'Count' } },
    { rows: [{ ...list.rows[0], danger: true }] }, { rows: [{ ...list.rows[0], selected: false }] },
  ]) {
    assert.equal(transferChoice({ ...list, ...partial }, '.'), null);
  }
  list.actions.push({ key: 'b', pick: choose('b') });
  assert.equal(transferChoice(list, 'b'), null);
});

// A held Enter can outlive the quantity editor. Only scrolling should
// repeat in the list, and composition belongs to the active text editor.
test('transfer repeats, editors, map cursors and old campaigns keep separate input contexts', () => {
  const state = inventory();
  const editor = { ...state, editing: true };
  const guard = new KeyRepeatGuard();
  for (const key of ['j', 'k', 'ArrowUp', 'ArrowDown', 'PageUp', 'PageDown']) {
    const ev = { key, repeat: true };
    assert.equal(guard.shouldIgnore(ev, state, { allowImePhysical: true }), false, key);
    assert.equal(input(state, key, ev).command.cmd, 'press');
  }
  for (const key of ['Enter', 'm', 'M', ',', 'p', '*', 'h', 'l', 'v', 'Tab', '4', 'f', 'r', 'q', 'Escape', ' ']) {
    assert.deepEqual(input(state, key, { repeat: true }), local('noop'), key);
    assert.equal(resolveWatcherKeyAction({ key }, state), key === 'Escape' ? 'escape' : null, key);
  }
  for (const key of '123fh/rvMq,p*') assert.deepEqual(input(editor, key), press({ char: key }));
  assert.equal(input(editor, 'Process', { isComposing: true, code: 'KeyM' }), null);
  assert.deepEqual(input(editor, 'Enter'), press('enter'));
  assert.deepEqual(input(editor, 'Enter', { repeat: true }), local('noop'));
  assert.deepEqual(input(editor, 'Escape'), press('esc'));
  assert.deepEqual(input({ ...state, map: true }, '5'), press({ char: '.' }));
  assert.deepEqual(input({ ...state, overmap_mini: undefined }, 'f'), press({ char: 'f' }));
  assert.deepEqual(translateDomKey({ key: 'h' }, state, { keymap: 'crt' }), press({ char: 'h' }));
  assert.equal(input(state, 'm', { ctrlKey: true }), null);
});
