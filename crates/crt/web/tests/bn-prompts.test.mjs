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

// Only the style picker offers the information action. A held h that
// toggles the preference must not become a westward step after dismissal.
test('style details own F1 and the hands-free shortcut ends on keyup', () => {
  const tactics = { ...map, mode: 'tactics', map: false, actions: [choice('s')] };
  const styles = { ...tactics, actions: [choice('h'), choice('i')] };
  assert.deepEqual(input(tactics, 'F1'), { kind: 'local', action: 'toggle_help' });
  assert.deepEqual(input(styles, 'F1'), direct('i'));
  assert.equal(input(styles, 'F1', { repeat: true }), null);
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  const key = { key: 'h', code: 'KeyH' };
  assert.equal(guard.shouldIgnore(key, styles, opts), false);
  assert.deepEqual(input(styles, 'h'), { kind: 'command', command: { cmd: 'press', key: { char: 'h' } } });
  assert.equal(guard.shouldIgnore({ ...key, repeat: true }, map, opts), true);
  guard.onKeyUp(key);
  assert.equal(guard.shouldIgnore(key, map, opts), false);
});

/// BN accepts the player's own square for doors. Reach still requires
/// a direction and holding the center key must never wait after dismissal.
test('door prompts send a single center key for period, 5 and keypad 5', () => {
  const opts = { allowImePhysical: true };
  const guard = new KeyRepeatGuard();
  const center = { kind: 'command', command: { cmd: 'press', key: { char: '.' } } };
  for (const mode of ['open', 'close']) {
    const prompt = { ...map, mode };
    for (const event of [{ key: '.', code: 'Period' }, { key: '5', code: 'Digit5' },
      { key: 'Clear', code: 'Numpad5' }]) {
      assert.equal(guard.shouldIgnore(event, prompt, opts), false);
      assert.deepEqual(input(prompt, event.key, event), center);
      const held = { ...event, repeat: true };
      assert.equal(input(prompt, event.key, held), null);
      assert.equal(guard.shouldIgnore(held, map, opts), true);
      guard.onKeyUp(event);
      assert.equal(input({ ...map, mode: 'reach' }, event.key, event), null);
    }
  }
});

// Opening or closing a claimed vehicle can ask about theft before the
// direction prompt goes away. A held answer must not also walk or act.
test('door ownership answers take priority over directions, including IME and isometric keys', () => {
  const guard = new KeyRepeatGuard();
  const actions = Array.from('ynav', key => choice(key));
  for (const mode of ['open', 'close']) {
    const prompt = { ...map, mode, map: false, actions };
    const direction = { ...map, mode };
    assert.equal(scenarioMoveChoices(prompt), actions);
    for (const projection of ['square', 'isometric']) {
      const send = event => translateDomKey(event, prompt, { ...bn, projection });
      for (const key of 'ynav') {
        const code = 'Key' + key.toUpperCase();
        for (const event of [{ key, code }, { key: key.toUpperCase(), code, shiftKey: true },
          { key: 'Process', code, isComposing: true }]) {
          const opts = { allowImePhysical: true };
          assert.equal(guard.shouldIgnore(event, prompt, opts), false);
          assert.deepEqual(send(event), direct(key));
          const held = { key, code, repeat: true };
          assert.equal(send(held), null);
          assert.equal(guard.shouldIgnore(held, direction, opts), true);
          assert.equal(guard.shouldIgnore(held, map, opts), true);
          guard.onKeyUp(event);
          if (key === 'y' || key === 'n') assert.equal(guard.shouldIgnore(held, map, opts), false);
        }
        assert.equal(send({ key, ctrlKey: true }), null);
      }
      for (const key of ['5', '.', 'h', 'ArrowRight', 'Home', 'End']) assert.equal(send({ key }), null);
      assert.deepEqual(send({ key: 'Enter' }).command, { cmd: 'press', key: 'enter' });
      assert.equal(send({ key: 'Enter', repeat: true }), null);
      for (const key of ['Escape', 'q', 'Q', ' ']) assert.deepEqual(send({ key }).command, { cmd: 'press', key: 'esc' });
    }
    // The direction controls, save slots and legacy input remain separate.
    assert.deepEqual(translateDomKey({ key: 'y' }, direction, { ...bn, projection: 'isometric' }).command,
      { cmd: 'press', key: { char: '8' } });
    assert.equal(input({ ...prompt, status: { slots: { selected: 0 } } }, 'a'), null);
    assert.equal(input({ ...prompt, editing: true }, 'Process', { isComposing: true, code: 'KeyY' }), null);
    const raw = { cmd: 'press', key: { char: 'a' } };
    assert.deepEqual(translateDomKey({ key: 'a' }, prompt, { keymap: 'crt' }).command, raw);
    assert.deepEqual(input({ ...prompt, overmap_mini: { kind: 'campaign' } }, 'a').command, raw);
    for (const rows of [[], actions.slice(1), [...actions.slice(1), choice('a')],
      [...actions.slice(1), { key: 'y', pick: { cmd: 'key', key: 'v' } }]]) {
      const stale = { ...prompt, actions: rows };
      assert.equal(scenarioMoveChoices(stale), null);
      assert.equal(input(stale, 'y'), null);
      assert.equal(input(stale, '5'), null);
    }
  }
});

// A direction acts immediately in an adjacent prompt. It must not turn
// into another step when the answer closes the prompt on a slow link.
test('one direction cannot both answer a prompt and walk on the next map', () => {
  const opts = { allowImePhysical: true };
  const guard = new KeyRepeatGuard();
  const prompts = [
    ...['open', 'close', 'reach'].map(mode => ({ ...map, mode })),
    ...['examine', 'pickup', 'peek', 'jump', 'smash', 'drop_adj'].map(id => ({ ...map, mode: 'panel', list: { id } })),
  ];
  for (const prompt of prompts) {
    for (const event of [
      { key: 'ArrowUp' }, { key: 'l', code: 'KeyL' },
      { key: 'Home', code: 'Numpad7' }, { key: 'Process', code: 'KeyJ', isComposing: true },
    ]) {
      const held = { ...event, repeat: true };
      assert.equal(guard.shouldIgnore(event, prompt, opts), false);
      assert.equal(input(prompt, event.key, event)?.kind, 'command');
      assert.equal(guard.shouldIgnore(held, prompt, opts), true);
      assert.equal(guard.shouldIgnore(held, map, opts), true);
      guard.onKeyUp(event);
      assert.equal(guard.shouldIgnore(held, map, opts), false);
    }
  }
});

// A held n after declining an attack or a held chat shortcut must not
// walk the survivor. The same keys can still navigate unbound lists.
test('examine and chat shortcuts stay consumed until physical key release', () => {
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  const menu = (id, keys) => ({ ...map, mode: 'panel', map: false, list: {
    id, rows: [...keys].map((shortcut, i) => ({
      shortcut, enabled: true, id: i + 1,
      command: { cmd: 'choose', panel: id, row: i + 1, action: '.' },
    })),
  } });
  for (const [prompt, key] of [
    [menu('examine', 'yn'), 'n'], [menu('examine', 'yn'), 'Y'],
    [menu('examine', 'Jj'), 'j'], [menu('chat', 'jb'), 'b'], [menu('chat', 'jk'), 'k'],
  ]) {
    const event = { key, code: 'Key' + key.toUpperCase() };
    assert.equal(input(prompt, key, event)?.command.cmd, 'choose');
    assert.equal(guard.shouldIgnore(event, prompt, opts), false);
    guard.shouldIgnore({ key: 'Shift', code: 'ShiftLeft' }, map, opts);
    const held = { ...event, key: key.toLowerCase(), repeat: true };
    assert.equal(guard.shouldIgnore(held, map, opts), true);
    guard.onKeyUp(event);
    assert.equal(guard.shouldIgnore(held, map, opts), false);
  }
  for (const id of ['examine', 'chat']) {
    const prompt = menu(id, 'yn');
    for (const key of ['ArrowDown', 'ArrowUp', 'j', 'k']) {
      assert.equal(guard.shouldIgnore({ key }, prompt, opts), false);
      assert.equal(guard.shouldIgnore({ key, repeat: true }, prompt, opts), false);
    }
  }
  const look = { ...map, mode: 'panel', list: { id: 'look' } };
  for (const key of ['j', 'k', 'ArrowDown', 'n', '8']) {
    assert.equal(guard.shouldIgnore({ key, repeat: true }, look, opts), false);
  }
});

// Pressing another key during a server round trip must not release the
// earlier answer. Track the physical key across IME and Shift changes.
test('two overlapping answers are released independently', () => {
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  const prompt = { ...map, mode: 'panel', list: { id: 'examine' } };
  const east = { key: 'Process', code: 'KeyL', isComposing: true };
  const north = { key: 'ArrowUp', code: 'ArrowUp' };
  assert.equal(guard.shouldIgnore(east, prompt, opts), false);
  assert.equal(guard.shouldIgnore(north, prompt, opts), false);
  guard.onKeyUp(north);
  assert.equal(guard.shouldIgnore({ ...north, repeat: true }, map, opts), false);
  assert.equal(guard.shouldIgnore({ key: 'l', code: 'KeyL', repeat: true }, map, opts), true);
  guard.reset();
  assert.equal(guard.shouldIgnore({ key: 'l', code: 'KeyL', repeat: true }, map, opts), false);
});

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
    // Enter says No to a yes or no question. A numbered one needs its number.
    if (keys === '120') assert.equal(input(question, 'Enter'), null);
    else {
      for (const map of [false, true]) {
        assert.deepEqual(input({ ...question, map }, 'Enter').command, { cmd: 'press', key: 'enter' });
      }
    }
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
