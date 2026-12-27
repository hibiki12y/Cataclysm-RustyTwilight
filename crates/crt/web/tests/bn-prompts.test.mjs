import assert from 'node:assert/strict';
import test from 'node:test';
import { buildActionMenuItems, renderHelpModal, renderListModal, renderUtilityBar } from '../panels.js';
import { KeyRepeatGuard, scenarioMoveChoices, translateDomKey } from '../protocol.js';

const bn = { keymap: 'bn' };
const map = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
const choice = (key, label = key) => ({ key, label, pick: { cmd: 'key', key } });
const task = { ...map, actions: [choice('_', 'Pet transfer'), choice('m', 'Map')] };
const input = (snapshot, key, event) => translateDomKey({ key, ...event }, snapshot, bn);
const direct = key => ({ kind: 'command', command: { cmd: 'key', key } });

// The server accepts only the work menu and the map until this task ends.
// The usual martial arts binding would leave the player unable to continue.
test('pending work takes priority over ordinary movement and action bindings', () => {
  assert.deepEqual(input(task, '_'), direct('_'));
  assert.deepEqual(input(task, 'Process', { code: 'Minus', shiftKey: true, isComposing: true }), direct('_'));
  assert.deepEqual(input(task, 'm'), direct('m'));
  assert.deepEqual(buildActionMenuItems(task, 'en'), task.actions);
  for (const key of ['.', 'h', 'ArrowRight', 'v', 'Y', 'N', 'S', '0', 'r', 'P']) {
    assert.equal(input(task, key), null, key);
  }
  for (const key of ['p', 'm']) assert.equal(input(task, key, { ctrlKey: true }), null);
  assert.equal(input(task, 'Enter').action, 'toggle_action_menu');
  assert.equal(input(task, 'Escape').action, 'open_menu');
  assert.equal(input(task, '?').action, 'toggle_keybindings');
  assert.equal(input(map, '_').command.id, 'pick_style');
  const vehicle = { ...map, actions: [choice('w'), choice('$'), choice('m')] };
  assert.equal(scenarioMoveChoices(vehicle), null);
  assert.deepEqual(input(vehicle, 'ArrowUp').command, { cmd: 'press', key: 'up' });
  assert.equal(scenarioMoveChoices({ ...task, status: { slots: { selected: 0 } } }), null);
  assert.equal(scenarioMoveChoices({ ...task, overmap_mini: null }), null);
  assert.equal(scenarioMoveChoices({ ...task, actions: [choice('m'), { pick: { cmd: 'open', key: 'i' } }] }), null);
});

// The other move-state prompts cover the map. Choosing Y or cancelling with
// N must not also open a zone manager, hide the minimap or move diagonally.
test('stair, ownership and numbered questions use the offered responses once', () => {
  const guard = new KeyRepeatGuard();
  for (const keys of ['yn', 'ynav', '120']) {
    const question = { ...map, map: false, actions: Array.from(keys, key => choice(key)) };
    for (const key of keys) {
      assert.deepEqual(input(question, key), direct(key));
      assert.deepEqual(input(question, key.toUpperCase()), direct(key));
      assert.equal(input(question, key, { repeat: true }), null);
      const event = { key, code: 'Key' + key.toUpperCase() };
      assert.equal(guard.shouldIgnore(event, question, { allowImePhysical: true }), false);
      assert.equal(guard.shouldIgnore({ ...event, repeat: true }, map, { allowImePhysical: true }), true);
      guard.onKeyUp(event);
    }
    assert.equal(input(question, 'g'), null);
    assert.deepEqual(input(question, 'Escape').command, { cmd: 'press', key: 'esc' });
  }
});

// A touch player must be able to reopen the interrupted job. Verify the
// same choices in the banner, help and direct-key path in both languages.
test('pending work offers clickable controls and contextual help only to the player', t => {
  const el = () => ({
    children: [], dataset: {}, content: '', handlers: {},
    get textContent() { return this.content + this.children.map(node => node.textContent).join(''); },
    set textContent(text) { this.content = text; this.children = []; },
    appendChild(child) { this.children.push(child); },
    setAttribute() {},
    addEventListener(name, handler) { this.handlers[name] = handler; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: el };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const snapshot = { ...task, hud: { survivor: 'Kim' } };
  const els = { survivorRow: el(), btnCharacter: el(), btnActions: el() };
  renderUtilityBar(els, { snapshot, role: 'player', prefs: bn });
  assert(els.btnCharacter.disabled);
  assert(!els.btnActions.disabled);
  const sent = [];
  const handlers = { ...bn, onCommand: command => sent.push(command) };
  const banner = el();
  renderListModal(el(), banner, snapshot, 'player', 'en', handlers);
  for (const button of banner.children[0].children) button.handlers.click();
  assert.deepEqual(sent, task.actions.map(item => item.pick));
  renderListModal(el(), banner, snapshot, 'watch', 'en', handlers);
  assert(banner.hidden);
  for (const lang of ['ko', 'en']) {
    const help = el();
    renderHelpModal(help, true, lang, 'bn', { snapshot, role: 'player', keybindings: true });
    assert.match(help.textContent, /_Pet transfer/);
    assert.doesNotMatch(help.textContent, /Martial arts|무술 선택|Inventory|소지품/);
  }
});
