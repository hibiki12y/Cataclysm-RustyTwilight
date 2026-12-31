import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { translateDomKey } from '../protocol.js';

const bindings = JSON.parse(readFileSync(
  new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url), 'utf8',
));
const scenario = { map: false, mode: 'crafting', overmap_mini: { kind: 'scenario' } };
const input = (key, keys = ['b', 'e'], options = {}) => translateDomKey(
  typeof key === 'string' ? { key } : key,
  { ...scenario, actions: keys.map(key => ({ key })), ...options },
  { keymap: 'bn' },
);
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const char = char => press({ char });

test('BN crafting binds tabs, subcategories, batch, recipe details and actual filter aliases', () => {
  const globalKeys = { FILTER: '/', RESET_FILTER: '=' };
  const craftKeys = {
    SCROLL_RECIPE_INFO_UP: 'a', SCROLL_RECIPE_INFO_DOWN: 'd', HELP_RECIPE: 'e',
    CYCLE_BATCH: 'b', TOGGLE_RECIPE_UNREAD: 'v', TOGGLE_FAVORITE: '*', HIDE_SHOW_RECIPE: '!', TOGGLE_UNAVAILABLE: 'u',
  };
  for (const [id, expected] of Object.entries({ ...globalKeys, ...craftKeys })) {
    const binding = bindings.find(row => row.id === id && row.category === (id in globalKeys ? undefined : 'CRAFTING'));
    assert(binding, id);
    for (const { key } of binding.bindings) {
      for (const k of [key].flat()) assert.deepEqual(input(k), char(expected), id + ' ' + k);
    }
  }
  assert.deepEqual(input('Tab'), char(']'));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }), char('['));
  for (const [key, expected] of Object.entries({
    ArrowLeft: 'h', ArrowRight: 'l', ArrowUp: 'k', ArrowDown: 'j', PageUp: '{', PageDown: '}',
  })) assert.deepEqual(input(key), char(expected));
  for (const key of ['q', 'Q', 'Escape', ' ']) assert.deepEqual(input(key), press('esc'));
  assert.deepEqual(input('Enter'), press('enter'));
  for (const key of ['P', 'p', 'd', 'a', '.', '&', 'B', 'S', 'I']) assert.equal(input(key), null);
  // BN `TOGGLE_RECIPE_UNREAD` for all recipes, and `TOGGLE_UNREAD_RECIPES_FIRST`.
  for (const key of ['V', 'U']) assert.deepEqual(input(key), char(key));
});

test('BN crafting returns from the result, preserves typed letters, and resumes a paused job', () => {
  for (const editing of [true, false]) {
    assert.deepEqual(input({ key: 'Enter', repeat: true }, ['b', 'e'], { editing }), { kind: 'local', action: 'noop' });
  }
  for (const key of ['e', 'E', 'Enter']) assert.deepEqual(input(key, ['e']), char('e'));
  assert.equal(input('b', ['e']), null);
  for (const key of ['q', 'Escape']) assert.deepEqual(input(key, ['e']), press('esc'));
  for (const key of ['r', 'R', 'q', 'b', 'p', 's', 'f']) {
    assert.deepEqual(input(key, ['.'], { editing: true }), char(key));
  }
  assert.deepEqual(input('Escape', ['.'], { editing: true }), press('esc'));
  assert.deepEqual(input('Enter', ['>']), char('>'));
  assert.deepEqual(input('*', ['[', ']']), char('*'));
  assert.equal(input('r', ['[', ']']), null);
});
