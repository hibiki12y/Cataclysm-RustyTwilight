import assert from 'node:assert/strict';
import test from 'node:test';
import { KeyRepeatGuard, translateDomKey } from '../protocol.js';

const map = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
const pick = (row, action) => ({ cmd: 'choose', panel: 'talk', row, action });
const action = (key, row = 0) => ({ key, pick: pick(row, key) });
const command = command => ({ kind: 'command', command });
const press = key => command({ cmd: 'press', key });
const input = (snapshot, key, event = {}) => translateDomKey({ key, ...event }, snapshot, { keymap: 'bn' });

function dialogue(letters) {
  const rows = [...letters].map((shortcut, i) => {
    const id = 2 ** 52 + 7 * i + 1;
    return { id, shortcut, selected: !i, enabled: true, command: pick(id, '.') };
  });
  return { ...map, map: false, mode: 'panel', list: {
    id: 'talk', passage: { paragraphs: ['Hello.'] }, rows, actions: [action('x')],
  } };
}

/// Match the displayed reply letter and the original id even when a filter
/// hides earlier replies. The map's save, restart and quit keys must not win.
test('every lowercase dialogue reply takes precedence over global and list shortcuts', () => {
  const state = dialogue('abcdefghijklmnopqrstuvwxyz');
  for (const row of state.list.rows) {
    assert.deepEqual(input(state, row.shortcut), command(row.command));
    assert.equal(input(state, row.shortcut, { repeat: true }), null);
  }
  const exit = command(pick(0, 'x'));
  assert.deepEqual(input(state, 'Escape'), exit);
  const original = state.list.rows.find(row => row.shortcut === 'q');
  state.list.rows = [original];
  state.list.filter = 'goodbye';
  assert.deepEqual(input(state, 'q'), command(original.command));
  assert.deepEqual(input(state, 'Process', { code: 'KeyQ', isComposing: true }), command(original.command));
  assert.deepEqual(input(state, 'x'), exit);
  assert.equal(input(state, 'Enter'), null);
  original.selected = true;
  assert.deepEqual(input(state, 'Enter'), command(original.command));
  for (const key of ['a', 'p', 'r', 'j', 'k', 'y', 'Q', 'P', 'R', 'Y', '.', ' ', 'Tab', '[', ']', '5']) {
    assert.equal(input(state, key), null, key);
  }
  assert.equal(input(state, 'q', { ctrlKey: true }), null);
  assert.equal(input(state, 'Escape', { repeat: true }), null);
});

/// A warning and a lock can only be highlighted. The selected warning
/// needs its own live confirmation, and lowercase y is still a reply.
test('only uppercase Y confirms the selected enabled dangerous response', () => {
  const state = dialogue('jxy');
  const [warning, locked, yes] = state.list.rows;
  warning.danger = true;
  locked.enabled = false;
  for (const row of [warning, locked]) {
    row.command = pick(row.id, ' ');
    assert.deepEqual(input(state, row.shortcut), command(row.command));
  }
  assert.equal(input(state, 'Enter'), null);
  assert.equal(input(state, 'Y'), null);
  state.list.actions.push(action('y', warning.id));
  assert.deepEqual(input(state, 'Y'), command(pick(warning.id, 'y')));
  assert.deepEqual(input(state, 'y'), command(yes.command));
  assert.equal(input(state, 'Y', { repeat: true }), null);
  warning.selected = false;
  locked.selected = true;
  locked.danger = true;
  state.list.actions = [action('y', locked.id)];
  assert.equal(input(state, 'Y'), null);
  assert.equal(input(state, 'Enter'), null);
  assert.equal(input(state, 'Escape'), null);
});

/// Stale commands must not pick a different answer, trigger a whole-list
/// action, or let a reply named x accidentally end the conversation.
test('dialogue checks the panel, row and action of each offered command', () => {
  const state = dialogue('x');
  const [row] = state.list.rows;
  for (const stale of [undefined, { cmd: 'quit' }, pick(row.id + 1, '.'), pick(row.id, ' '),
    { ...pick(row.id, '.'), panel: 'chat' }, pick(0, 'x')]) {
    row.command = stale;
    assert.equal(input(state, 'x'), null);
    assert.equal(input(state, 'Enter'), null);
  }
  row.danger = true;
  row.command = pick(row.id, '.');
  assert.equal(input(state, 'x'), null);
  for (const key of ['x', 'y']) {
    for (const stale of [pick(row.id + 1, key), pick(0, '.'), { cmd: 'save' }]) {
      state.list.actions = [{ key, pick: stale }];
      assert.equal(input(state, key === 'x' ? 'Escape' : 'Y'), null);
    }
  }
});

/// Movement letters can close a conversation. Keep them consumed until
/// keyup while allowing the four navigation keys to scroll repeatedly.
test('holding a dialogue choice cannot walk or zoom on the following map', () => {
  const state = dialogue('hjklbyunz');
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  for (const key of 'hjklbyunz') {
    const code = 'Key' + key.toUpperCase();
    const held = { key, code, repeat: true };
    assert.equal(guard.shouldIgnore({ key: 'Process', code, isComposing: true }, state, opts), false);
    assert.equal(guard.shouldIgnore(held, state, opts), true);
    assert.equal(guard.shouldIgnore(held, map, opts), true);
    guard.onKeyUp(held);
    assert.equal(guard.shouldIgnore(held, map, opts), false);
  }
  for (const [key, wire] of Object.entries({
    ArrowUp: 'up', ArrowDown: 'down', PageUp: 'page_up', PageDown: 'page_down',
  })) {
    assert.equal(guard.shouldIgnore({ key, repeat: true }, state, opts), false);
    assert.deepEqual(input(state, key, { repeat: true }), press(wire));
  }
});

/// Only the scenario's live conversation owns response letters. A search
/// field, the partner picker and older games keep their existing input.
test('dialogue preserves filters, partner selection, legacy games and CRT controls', () => {
  const state = dialogue('qprx');
  assert.deepEqual(input(state, '/'), press({ char: '/' }));
  assert.deepEqual(input(state, '?'), { kind: 'local', action: 'toggle_keybindings' });
  for (const char of 'qprxY./') assert.deepEqual(input({ ...state, editing: true }, char), press({ char }));
  assert.deepEqual(input({ ...state, overmap_mini: null }, 'x'), press({ char: 'x' }));
  assert.deepEqual(translateDomKey({ key: 'x' }, state, { keymap: 'crt' }), press({ char: 'x' }));
  delete state.list.passage;
  assert.deepEqual(input(state, 'q'), press('esc'));
  assert.deepEqual(input(state, 'Enter'), press('enter'));
});

/// The four BN shortcuts act on the conversation. Reject repeats, stale
/// commands and any attempt to substitute a yell for a selected warning.
test('dialogue quick keys use only live whole-list commands', () => {
  const state = dialogue('lsyo');
  for (const key of 'LSYO') {
    const offered = action(key);
    state.list.actions.push(offered);
    assert.deepEqual(input(state, key), command(pick(0, key)));
    assert.equal(input(state, key, { repeat: true }), null);
    const reply = state.list.rows.find(r => r.shortcut === key.toLowerCase());
    assert.deepEqual(input(state, reply.shortcut), command(reply.command));
    for (const invalid of [pick(reply.id, key), pick(0, 'x'), { cmd: 'quit' }]) {
      offered.pick = invalid;
      assert.equal(input(state, key), null);
    }
    offered.pick = pick(0, key);
  }
  const danger = state.list.rows[0];
  danger.danger = true;
  danger.command = pick(danger.id, ' ');
  assert.equal(input(state, 'Y'), null);
  state.list.actions.push(action('y', danger.id));
  assert.deepEqual(input(state, 'Y'), command(pick(danger.id, 'y')));
  state.list.rows = [];
  assert.deepEqual(input(state, 'L'), command(pick(0, 'L')));
});
