import assert from 'node:assert/strict';
import test from 'node:test';
import { buildActionMenuItems } from '../panels.js';
import { rebindGameplay, translateDomKey } from '../protocol.js';

const open = (key, label) => ({ label, pick: { cmd: 'open', key } });
const shelter = {
  map: true, mode: 'move', overmap_mini: { kind: 'scenario' },
  actions: [open('o', 'Open door'), open('c', 'Close door')],
  suggested_actions: ['examine', 'open'],
};

// The game offers both door commands even if no nearby door is in that
// state. Check suggestions against the actual targets and the remapped keys.
test('Enter uses the same localized actions and swapped keys as Interact and the map', () => {
  const { bindings } = rebindGameplay({}, 'examine', 'o');
  for (const [lang, labels] of [
    ['en', ['Examine nearby terrain', 'Open door']],
    ['ko_KR', ['주변 조사', '문 열기']],
  ]) {
    const menu = group => buildActionMenuItems(shelter, lang, group, 'bn', bindings);
    const rows = menu('');
    assert.deepEqual(rows.slice(0, 2).map(item => item.label), labels);
    assert.deepEqual(rows.slice(0, 2).map(item => item.key), ['o', 'e']);
    assert.deepEqual(rows.filter(row => row.category).map(row => row.key), [...'1234567']);
    assert(!rows.some(item => item.id === 'close'));
    for (const item of rows.slice(0, 2)) {
      assert.deepEqual(item, menu('interact').find(row => row.id === item.id));
      const direct = translateDomKey({ key: item.key }, shelter, { keymap: 'bn', bindings });
      assert.deepEqual(item.pick, direct.command);
    }
    assert.equal(menu('interact').find(row => row.id === 'close').key, 'c');
  }
});

// A panel unavailable in this save must not become reachable by a stale
// suggestion. Stair warnings should keep the server's exact contextual label.
test('only available suggestions precede the groups and terminal choices stay contextual', () => {
  const mixed = {
    ...shelter,
    actions: [...shelter.actions, open('[', 'Check blocked landing'), open(']', 'Ascend')],
    suggested_actions: ['control_vehicle', 'fire', 'butcher', 'examine', 'close', 'close', 'unknown'],
  };
  const rows = buildActionMenuItems(mixed, 'en');
  assert.deepEqual(rows.slice(0, 7).map(row => row.key), ['^', 'f', 'e', 'c', '<', '>', '1']);
  assert.equal(rows[5].label, 'Check blocked landing');
  assert.equal(rows[6].category, 'look');
  const unbound = rebindGameplay({}, 'examine', '').bindings;
  const first = buildActionMenuItems(shelter, 'en', '', 'bn', unbound)[0];
  assert.equal(first.key, '');
  assert.deepEqual(first.pick, { cmd: 'action', id: 'examine' });
  for (const state of [{ question: {} }, { lesson: {} }, { editing: true },
    { status: { route: {} } }, { status: { slots: { selected: 0 } } }]) {
    assert.deepEqual(buildActionMenuItems({ ...shelter, ...state }, 'en'), []);
  }
  const prompt = [{ key: 'y', label: 'Yes', pick: { cmd: 'key', key: 'y' } }];
  assert.deepEqual(buildActionMenuItems({ ...shelter, actions: prompt }, 'en'), prompt);
  assert.deepEqual(buildActionMenuItems(shelter, 'en', '', 'crt'), shelter.actions);
});
