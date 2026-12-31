import assert from 'node:assert/strict';
import test from 'node:test';
import { buildActionMenuItems } from '../panels.js';
import {
  bnAction, defaultPreferences, loadPreferences, rebindGameplay, sanitizePreferences,
  savePreferences, translateDomKey,
} from '../protocol.js';

const map = { overmap_mini: { kind: 'scenario' }, map: true, mode: 'move', actions: [{ pick: { cmd: 'open' } }] };
const input = (key, bindings, snapshot = map) => translateDomKey(
  typeof key === 'string' ? { key } : key, snapshot, { keymap: 'bn', bindings },
);

// Only primary keys move. Restore each mapping without rewriting the
// command or the static BN keyboard map shared by other browser sessions.
test('a local BN shortcut and its menu label move together and persist through a reload', () => {
  const prefs = defaultPreferences();
  const store = new Map();
  const storage = { getItem: key => store.get(key), setItem: (key, value) => store.set(key, value) };
  const moved = rebindGameplay(undefined, 'inventory', 'q');
  assert.equal(moved.conflict, null);
  savePreferences(storage, { ...prefs, bindings: moved.bindings });
  const { bindings } = loadPreferences(storage);
  assert.deepEqual(bindings, { inventory: 'q' });
  assert.deepEqual(input('q', bindings), input('i'));
  // BN names a key that no longer has an action.
  const unknown = key => ({ kind: 'command', command: { cmd: 'action', id: 'unknown/' + key } });
  assert.deepEqual(input('i', bindings), unknown('i'));
  assert.equal(bnAction('inventory', map, bindings).key, 'q');
  assert.equal(bnAction('inventory', map).key, 'i');
  const items = buildActionMenuItems(map, 'en', 'inventory', 'bn', bindings);
  assert.equal(items.find(item => item.id === 'inventory')?.key, 'q');
  const cleared = rebindGameplay(bindings, 'inventory', '').bindings;
  assert.deepEqual(input('i', cleared), unknown('i'));
  assert.deepEqual(input('q', cleared), unknown('q'));
  assert.deepEqual(bnAction('inventory', map, cleared).command, input('i').command);
  const restored = rebindGameplay(cleared, 'inventory', 'i');
  savePreferences(storage, { ...prefs, bindings: restored.bindings });
  assert.deepEqual(loadPreferences(storage), prefs);
});

// Swapping two primary keys is atomic. Context actions, protected movement,
// text fields, confirmations, legacy games and repeats use their own rules.
test('a remap does not capture a modal or enable repeated actions', () => {
  const change = rebindGameplay({}, 'inventory', 'm');
  assert.deepEqual(change, { conflict: 'map', bindings: { map: 'i', inventory: 'm' } });
  assert.deepEqual(input('m', change.bindings), input('i'));
  assert.deepEqual(input('i', change.bindings), input('m'));
  assert.deepEqual(rebindGameplay(change.bindings, 'inventory', 'i').bindings, {});
  for (const snapshot of [
    { ...map, question: { title: 'Continue?' } }, { ...map, editing: true },
    { ...map, actions: [{ key: 'm', pick: { cmd: 'key', key: 'm' } }] },
    { ...map, overmap_mini: undefined }, { ...map, map: false, mode: 'carried', item_action: 'inventory' },
    { ...map, status: { slots: { selected: 1 } } },
  ]) {
    assert.deepEqual(input('m', change.bindings, snapshot), input('m', undefined, snapshot));
  }
  const pan = rebindGameplay({}, 'inventory', 'H').bindings;
  assert.deepEqual(input({ key: 'H', repeat: true }, pan), { kind: 'local', action: 'noop' });
  const aim = rebindGameplay({}, 'pause', 'q').bindings;
  assert.deepEqual(input('5', aim), input('.'));
  assert.deepEqual(input('q', aim), input('.'));
  const swapped = rebindGameplay({}, 'inventory', 'Ctrl+P').bindings;
  assert.deepEqual(input({ key: 'p', ctrlKey: true }, swapped), input('i'));
  assert.deepEqual(input('i', swapped), input({ key: 'p', ctrlKey: true }));
});

test('invalid stored keys and assignments cannot replace directions or UI escape keys', () => {
  for (const key of ['?', 'x', 'k', '7', '5', ' ', 'Enter', 'Escape', 'Tab', 'Alt+F4', 'Ctrl+C', 'F12', null, [], {}]) {
    assert.equal(rebindGameplay({}, 'inventory', key), null);
    assert.equal(sanitizePreferences({ bindings: { inventory: key } }).bindings, undefined);
  }
  for (const id of ['HELP_KEYBINDINGS', 'action_menu', 'main_menu', 'LEFT', 'autoattack', 'constructor', '__proto__']) {
    assert.equal(rebindGameplay({}, id, 'q'), null);
  }
  for (const bindings of [[], { inventory: 'm' }, { map: 'q', inventory: 'q' }, { debug: 'q' }]) {
    assert.equal(sanitizePreferences({ bindings }).bindings, undefined);
  }
});
