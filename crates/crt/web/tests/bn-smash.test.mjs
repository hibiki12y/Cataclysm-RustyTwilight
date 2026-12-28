import assert from 'node:assert/strict';
import test from 'node:test';
import { KeyRepeatGuard, translateDomKey } from '../protocol.js';

const map = { mode: 'move', map: true, overmap_mini: { kind: 'scenario' } };
const prompt = { ...map, mode: 'panel', list: { id: 'smash', title: 'Smash where?' } };
const input = (state, key, event) => translateDomKey({ key, ...event }, state, { keymap: 'bn' });
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const char = char => press({ char });

// The browser's s sends the dedicated scenario key. At the prompt, the
// eight vi keys belong to directions, including h and l from the work menu.
test('BN smash takes a direction, a specific current tile, or cancel', () => {
  assert.deepEqual(input(map, 's'), char('X'));
  assert.deepEqual(input(map, 'Process', { code: 'KeyS', isComposing: true }), char('X'));
  for (const key of 'hjklyubn12346789') assert.deepEqual(input(prompt, key), char(key), key);
  for (const key of ['Left', 'Up', 'Right', 'Down']) {
    assert.deepEqual(input(prompt, 'Arrow' + key), press(key.toLowerCase()));
  }
  for (const digit of '12346789') {
    assert.deepEqual(input(prompt, 'Unidentified', { code: 'Numpad' + digit }), char(digit));
  }
  assert.deepEqual(input(prompt, 'Process', { code: 'KeyL', isComposing: true }), char('l'));
  for (const key of ['.', '5']) assert.deepEqual(input(prompt, key), char('.'));
  for (const key of ['Escape', 'q', 'Q', ' ']) assert.deepEqual(input(prompt, key), press('esc'));
  for (const key of ['s', 'a', 'd', 'w', 'x', 'r', 'p', 'Enter']) assert.equal(input(prompt, key), null, key);
  assert.equal(input(prompt, '?').action, 'toggle_keybindings');
});

// A held direction answers exactly once, even when the server has already
// sent the next map. A fresh press after release can move normally again.
test('a held smash answer cannot turn into movement or another strike', () => {
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  for (const event of [
    { key: 'l', code: 'KeyL' },
    { key: 'ArrowRight' },
    { key: 'Home', code: 'Numpad7' },
    { key: 'Process', code: 'KeyJ', isComposing: true },
  ]) {
    const held = { ...event, repeat: true };
    assert.equal(guard.shouldIgnore(event, prompt, opts), false);
    assert.equal(input(prompt, event.key, held), null);
    assert.equal(guard.shouldIgnore(held, prompt, opts), true);
    assert.equal(guard.shouldIgnore(held, map, opts), true);
    guard.onKeyUp(event);
    assert.equal(guard.shouldIgnore(event, map, opts), false);
    assert.equal(guard.shouldIgnore(held, map, opts), false);
  }
});
