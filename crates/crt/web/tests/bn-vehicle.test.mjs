import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { moveVehicleView, renderHelpModal, renderListModal } from '../panels.js';
import { KeyRepeatGuard, resolveWatcherKeyAction, translateDomKey, vehiclePlan } from '../protocol.js';

const keybindings = JSON.parse(readFileSync(new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url), 'utf8'));
const bindings = id => {
  const row = keybindings.find(item => item.id === id && item.category === 'VEH_INTERACT')
    ?? keybindings.find(item => item.id === id && !item.category);
  return row.bindings.filter(binding => binding.input_method === 'keyboard').map(binding => binding.key);
};
const panel = 'vehicle-inspection';
const selected = '9007199254741001';
const pick = (row, action = ' ') => ({ cmd: 'choose', panel, row, action });
const rowId = n => n === 5 ? selected : 3000 + n;
const input = (snapshot, key, extra = {}) => translateDomKey({ key, ...extra }, snapshot,
  { keymap: 'bn', projection: 'isometric', bindings: { zoom_in: 'e', examine: 'z' } });

function vehicle() {
  const mounts = [3, 8, 4, 2, 5, 1, 7, 9, 6].map(n => ({
    x: (n - 1) % 3 - 1, y: 1 - Math.floor((n - 1) / 3), row: rowId(n),
    symbol: n === 8 ? '^' : n === 5 ? '#' : 'o', condition: n === 5 ? 67 : n === 3 ? 0 : 100,
    parts: n === 5 ? [
      { name: 'Frame', hp: 280, max: 400, detail: 'Steel' },
      { name: 'Seat', hp: 55, max: 100, detail: 'Driver' },
    ] : [],
  }));
  return {
    mode: 'panel', map: false, overmap_mini: { kind: 'scenario' },
    list: {
      id: panel, title: 'Vehicle inspection',
      vehicle_plan: { name: 'Scout <4x4>', summary: ['Battery 45%', 'Fuel 12 L'], mounts },
      rows: mounts.map(({ row }) => ({ id: row, selected: row === selected, enabled: true, command: pick(row) })),
      actions: [...'eairomf'].map(key => ({ key, label: key === 'e' ? 'Rename' : 'Work ' + key, pick: pick(selected, key) })),
    },
  };
}

/// Use all eight BN directions on an unsorted plan. A map projection or a
/// keyboard with NumLock off must not rotate the vehicle's front away from up.
test('vehicle mounts follow screen directions and exact physical row ids', () => {
  const state = vehicle();
  const names = ['LEFTDOWN', 'DOWN', 'RIGHTDOWN', 'LEFT', null, 'RIGHT', 'LEFTUP', 'UP', 'RIGHTUP'];
  const arrows = { UP: 'ArrowUp', DOWN: 'ArrowDown', LEFT: 'ArrowLeft', RIGHT: 'ArrowRight' };
  for (const [i, name] of names.entries()) {
    if (!name) continue;
    const target = state.list.rows.find(row => row.id === rowId(i + 1)).command;
    for (const key of bindings(name)) {
      const keypad = key.startsWith('NUMPAD_');
      const event = keypad ? { code: 'Numpad' + key.at(-1) } : {};
      const result = input(state, keypad ? 'Unidentified' : arrows[key] ?? key, event);
      assert.equal(result.command, target, key);
    }
  }
  assert.equal(input(state, 'Process', { code: 'KeyK', isComposing: true }).command.row, rowId(8));
  const front = state.list.vehicle_plan.mounts.find(spot => spot.row === rowId(8));
  front.y = -4;
  assert.equal(input(state, 'ArrowUp').command.row, front.row);
  state.list.rows.find(row => row.id === front.row).command.action = '.';
  assert.equal(input(state, 'ArrowUp'), null);
  for (const key of ['5', '.', 'Enter', 'H', 'R', 'p', 'P']) assert.equal(input(state, key), null, key);
  for (const key of ['Escape', 'q', 'Q', ' ']) assert.deepEqual(input(state, key).command, { cmd: 'press', key: 'esc' });
});

/// Only a currently available vehicle action may consume its letter. Test
/// real bindings, the Korean IME and stale choices that could otherwise restart.
test('vehicle work uses offered choices for the selected mount, including rename and repair', () => {
  const state = vehicle();
  for (const name of ['INSTALL', 'REPAIR', 'MEND', 'REFILL', 'REMOVE', 'RENAME', 'RELABEL']) {
    const [key] = bindings(name);
    const offered = state.list.actions.find(item => item.key === key);
    assert.equal(input(state, key).command, offered.pick);
    const ime = { code: 'Key' + key.toUpperCase(), isComposing: true, keyCode: 229 };
    assert.equal(input(state, 'Process', ime).command, offered.pick);
    assert.equal(input(state, 'Process', { ...ime, shiftKey: true }), null);
    assert.equal(input(state, key, { repeat: true }), null);
    assert.equal(input(state, key, { ctrlKey: true }), null);
    assert.equal(input(state, key.toUpperCase()), null);
    for (const bad of [null, { cmd: 'key', key }, pick(3004, key), pick(selected, ' '),
      { ...offered.pick, panel: 'examine' }, { ...offered.pick, row: 0 }]) {
      const list = { ...state.list, actions: [{ key, pick: bad }] };
      assert.equal(input({ ...state, list }, key), null);
    }
  }
  state.list.actions = [];
  for (const key of 'eairomf') assert.equal(input(state, key), null);
  assert.equal(input({ ...state, editing: true }, 'Process', { code: 'KeyR', isComposing: true }), null);
});

/// Closing the plan while a key is held must not move or zoom the game.
/// Both shortcuts should repeat again after the physical key is released.
test('vehicle zoom is local and held navigation stops on return to the map', () => {
  const state = vehicle();
  const map = { mode: 'move', map: true, overmap_mini: state.overmap_mini };
  const guard = new KeyRepeatGuard();
  const opts = { allowImePhysical: true };
  for (const [name, action] of [['ZOOM_IN', 'vehicle_zoom_in'], ['ZOOM_OUT', 'vehicle_zoom_out']]) {
    const [key] = bindings(name);
    const event = { key: 'Process', isComposing: true, shiftKey: key === 'Z', code: 'KeyZ' };
    assert.deepEqual(input(state, key), { kind: 'local', action });
    assert.deepEqual(input(state, 'Process', event), { kind: 'local', action });
    assert.equal(resolveWatcherKeyAction({ key }, state, 'bn'), null);
    assert.equal(guard.shouldIgnore(event, state, opts), false);
    assert.equal(guard.shouldIgnore({ ...event, repeat: true }, state, opts), false);
    assert(guard.shouldIgnore({ ...event, repeat: true }, map, opts));
    guard.onKeyUp(event);
    assert.equal(guard.shouldIgnore({ ...event, repeat: true }, map, opts), false);
  }
  const right = { key: 'ArrowRight', code: 'ArrowRight' };
  assert.equal(guard.shouldIgnore(right, state, opts), false);
  assert(guard.shouldIgnore({ ...right, repeat: true }, map, opts));
  guard.onKeyUp(right);
  assert.equal(guard.shouldIgnore({ ...right, repeat: true }, map, opts), false);
});

function fixture(t) {
  const create = tag => ({
    tag, children: [], dataset: {}, attrs: {}, handlers: {}, content: '', className: '', scrollTop: 0,
    set textContent(value) { this.content = value; this.children = []; },
    get textContent() { return this.content + this.children.map(child => child.textContent).join(''); },
    appendChild(child) { this.children.push(child); },
    setAttribute(key, value) { this.attrs[key] = value; },
    addEventListener(name, handler) { this.handlers[name] = handler; },
    scrollIntoView(options) { this.scrolled = options; },
    focus() { document.activeElement = this; },
    all(cls) {
      return this.children.flatMap(child => [
        ...(child.tag === cls || child.className.split(' ').includes(cls) ? [child] : []), ...child.all(cls),
      ]);
    },
    querySelector(selector) { return this.all(selector.split('.').at(-1))[0]; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: create, createDocumentFragment: create };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const sent = [];
  const modal = create('div');
  const help = create('div');
  const show = (state, lang = 'en', role = 'player') => {
    renderListModal(modal, create('div'), state, role, lang, {
      keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack: () => sent.push('back'),
      onEditSubmit: (old, text) => sent.push([old, text]),
    });
  };
  const keys = (state, lang, keybindings) => {
    renderHelpModal(help, true, lang, 'bn', { snapshot: state, keybindings, role: 'player' });
    return new Map(help.all('help-row').map(row => row.children.map(child => child.textContent)));
  };
  const get = cls => modal.all(cls)[0];
  return { modal, sent, show, keys, get };
}

/// Real BN work letters stay scoped to the selected physical mount. Keep
/// equipment separate from the selected part and reject malformed groups.
test('vehicle equipment, crew, shape and unloading follow the live plan', t => {
  const state = vehicle();
  const { show, get, modal, sent } = fixture(t);
  state.list.vehicle_plan.overview = [
    { heading: 'Engines: Safe 71 kW · Max 93 kW', lines: ['Inline-4 · gasoline · enabled'] },
    { heading: 'Batteries: +120 W · Charge 73%', lines: ['Car battery · 3000 kJ · Durability 99%'] },
    { heading: 'Turrets', lines: ['Rifle · 5.56 ×30'] },
    { heading: 'Seats · Crew', lines: ['Seat (+1,+0) · River <first>'] },
    { heading: 'Bad', lines: 'invalid' }, null,
  ];
  for (const name of ['UNLOAD', 'ASSIGN_CREW', 'CHANGE_SHAPE']) {
    const [key] = bindings(name);
    state.list.actions.push({ key, label: name, pick: pick(selected, key) });
    assert.deepEqual(input(state, key).command, pick(selected, key));
    assert.equal(input(state, key, { repeat: true }), null);
  }
  show(state);
  assert.equal(get('vehicle-overview').all('vehicle-group').length, 4);
  assert.match(get('vehicle-overview').textContent, /Engines: Safe.*gasoline.*Batteries: \+120 W · Charge 73%.*Durability 99%.*5.56 ×30.*River <first>/);
  assert.doesNotMatch(get('vehicle-parts').textContent, /gasoline/);
  const shape = modal.all('vehicle-action').find(button => button.dataset.action === 'p');
  shape.handlers.click();
  assert.deepEqual(sent.pop(), pick(selected, 'p'));
  show(state, 'ko', 'watch');
  assert.equal(get('vehicle-overview').attrs['aria-label'], '차량 개요');
  assert.ok(modal.all('vehicle-action').every(button => button.disabled));
  assert.equal(sent.length, 0);
});

/// Drive the actual modal through a new server selection, translation and
/// close. Pointer actions must retire with their original physical row.
test('the vehicle preview, part details and work buttons follow the server selection', t => {
  const state = vehicle();
  const { modal, sent, show, keys, get } = fixture(t);
  show(state);
  assert.equal(get('modal-title').textContent, 'Scout <4x4>');
  const grid = get('vehicle-grid');
  assert.deepEqual(grid.all('tr').map(line => line.all('vehicle-mount').map(btn => btn.dataset.rowId)),
    [[7, 8, 9], [4, 5, 6], [1, 2, 3]].map(line => line.map(n => String(rowId(n)))));
  assert.equal(get('selected').attrs['aria-pressed'], 'true');
  assert.deepEqual(get('selected').scrolled, { block: 'center', inline: 'center' });
  assert.match(get('selected').attrs['aria-label'], /Frame, Seat.*67%/);
  assert.match(get('vehicle-parts').textContent, /Parts here.*67%.*Frame.*280\/400.*Steel.*Seat.*55\/100.*Driver/);
  assert.match(get('vehicle-summary').textContent, /Vehicle status.*Battery 45%.*Fuel 12 L/);
  const action = key => modal.all('vehicle-action').find(button => button.dataset.action === key);
  const oldRepair = action('r');
  const oldFront = grid.all('vehicle-mount')[1];
  oldFront.handlers.click();
  assert.equal(sent.pop(), state.list.rows.find(row => row.id === rowId(8)).command);
  action('e').handlers.click();
  action('e').handlers.click();
  assert.deepEqual(sent.splice(0), [pick(selected, 'e')]);
  for (const keybindings of [false, true]) {
    const en = keys(state, 'en', keybindings);
    assert.equal(en.get('e'), 'Rename');
    assert.match(en.get('z / Z'), /vehicle plan/);
    assert.match(keys(state, 'ko', keybindings).get('z / Z'), /차량 도면/);
  }
  moveVehicleView(modal, 'vehicle_zoom_in');
  assert.equal(grid.dataset.zoom, '200');
  assert.equal(get('vehicle-scale').textContent, '200%');
  const controls = get('vehicle-tools').all('button');
  controls[1].handlers.click();
  assert.equal(grid.dataset.zoom, '400');
  assert(controls[1].disabled);
  moveVehicleView(modal, 'vehicle_zoom_in');
  assert.equal(grid.dataset.zoom, '400');
  for (let i = 0; i < 8; i++) controls[0].handlers.click();
  assert.equal(grid.dataset.zoom, '50');
  assert(controls[0].disabled);
  moveVehicleView(modal, 'vehicle_summary_down');
  assert.equal(get('vehicle-summary').scrollTop, 32);
  assert.equal(get('vehicle-parts').scrollTop, 0);
  const next = structuredClone(state);
  for (const row of next.list.rows) row.selected = row.id === rowId(8);
  next.list.actions = [{ key: 'a', label: '위치 라벨', pick: pick(rowId(8), 'a') }];
  show(next, 'ko');
  assert.equal(get('vehicle-grid').dataset.zoom, '50');
  assert.match(get('vehicle-parts').textContent, /설치된 부품이 없습니다/);
  assert.match(get('vehicle-summary').textContent, /차량 상태/);
  assert.equal(action('a').textContent, '[a] 위치 라벨');
  oldFront.handlers.click();
  oldRepair.handlers.click();
  controls[1].handlers.click();
  assert.deepEqual(sent, []);
  assert.equal(get('vehicle-grid').dataset.zoom, '50');
  action('a').handlers.click();
  assert.deepEqual(sent.pop(), pick(rowId(8), 'a'));
  get('vehicle-header').all('button')[0].handlers.click();
  assert.equal(sent.pop(), 'back');
  show({ mode: 'move', map: true });
  moveVehicleView(modal, 'vehicle_zoom_in');
  show(state);
  assert.equal(get('vehicle-grid').dataset.zoom, '100');
});

/// Confirm that the regular editor retains an unfinished Korean name and
/// that neither a redraw nor the Enter ending composition starts work.
test('vehicle name editing owns the keyboard and preserves the diagram scale', async t => {
  const state = vehicle();
  const { modal, get, show, sent } = fixture(t);
  show(state);
  moveVehicleView(modal, 'vehicle_zoom_out');
  const oldButton = get('vehicle-action');
  const editing = structuredClone(state);
  editing.editing = true;
  delete editing.list.vehicle_plan;
  editing.list.edit = { editor: 'vehicle/name', text: 'Scout', label: '차량 이름', limit: 400, char_limit: 100 };
  show(editing, 'ko');
  await Promise.resolve();
  const field = get('edit-input');
  assert.equal(document.activeElement, field);
  assert(!get('vehicle-grid'));
  assert(!get('scenario-controls')?.children.length);
  oldButton.handlers.click();
  const full = '🚙'.repeat(100);
  assert(field.maxLength >= full.length + 1);
  field.value = full;
  field.handlers.input();
  assert.equal(get('edit-count').textContent, '100/100');
  assert.equal(field.attrs['aria-invalid'], 'false');
  field.value += '차';
  field.handlers.input();
  assert.equal(field.attrs['aria-invalid'], 'true');
  field.handlers.compositionstart();
  field.value = '정찰차 zZre';
  show(editing, 'ko');
  assert.equal(get('edit-input'), field);
  const enter = more => field.handlers.keydown({ key: 'Enter', ...more, preventDefault() {}, stopPropagation() {} });
  enter({ keyCode: 229, isComposing: true });
  field.handlers.compositionend();
  enter({ repeat: true });
  assert.deepEqual(sent, []);
  enter();
  enter();
  assert.deepEqual(sent, [['Scout', '정찰차 zZre']]);
  show(state);
  assert.equal(get('vehicle-grid').dataset.zoom, '50');
});

/// A missing choice, read-only player or damaged plan may be inspected
/// but must not send a command. Extreme sparse inputs must stay bounded.
test('vehicle inspection guards unavailable actions, malformed coordinates and spectators', t => {
  const { modal, get, sent, show } = fixture(t);
  const state = vehicle();
  show(state, 'en', 'watch');
  assert(get('vehicle-grid'));
  for (const btn of modal.all('button')) {
    assert(btn.disabled);
    assert.equal(btn.handlers.click, undefined);
  }
  moveVehicleView(modal, 'vehicle_zoom_in');
  assert.equal(get('vehicle-grid').dataset.zoom, '100');
  for (const cover of [{ question: {} }, { status: { slots: { selected: 0 } } }]) {
    show({ ...state, ...cover });
    assert(modal.all('button').every(btn => btn.disabled));
  }
  const invalid = vehicle();
  invalid.list.rows.find(row => row.selected).command.row = 99;
  show(invalid);
  assert(!get('vehicle-action'));
  assert(get('selected').disabled);
  assert.equal(input(invalid, 'r'), null);
  for (const change of [
    list => { list.rows = []; },
    list => { list.rows[0].selected = true; },
    list => { list.vehicle_plan.mounts[0].condition = -1; },
    list => { list.vehicle_plan.mounts[0].x = Infinity; },
    list => { list.vehicle_plan.mounts[0].row = selected; },
    list => { list.vehicle_plan.mounts[0].x = 0; },
    list => { list.vehicle_plan.mounts[0] = null; },
    list => { list.vehicle_plan.mounts = Array(10000).fill(list.vehicle_plan.mounts[0]); },
  ]) {
    const broken = vehicle();
    change(broken.list);
    show(broken);
    assert.equal(vehiclePlan(broken.list), null);
    assert.equal(input(broken, 'ArrowDown'), null);
    assert.equal(input(broken, 'r'), null);
    assert.match(modal.textContent, /Vehicle plan unavailable/);
    assert(!get('vehicle-grid'));
  }
  Object.assign(state.list.vehicle_plan.mounts[0], { x: 2147483647, y: -2147483648 });
  show(state);
  assert.equal(modal.all('vehicle-mount').length, 9);
  assert(modal.all('td').length < 32);
  assert.deepEqual(sent, []);
});

/// BN 10803 changes the deck with LEVEL_UP and LEVEL_DOWN and scrolls the
/// parts with ^ and V. The outline of the deck below cannot be chosen, and a
/// vehicle of an older game keeps < and > for the parts.
test('deck keys and buttons follow the server and the outline is only a picture', t => {
  const { modal, get, sent, show } = fixture(t);
  const state = vehicle();
  assert.equal(input(state, '<').action, 'vehicle_parts_up');
  const { mounts } = state.list.vehicle_plan;
  state.list.vehicle_plan.deck = {
    name: '갑판 +1', below: '아래 +0: 참고용',
    outline: [[2, 0], [2, 0], [mounts[0].x, mounts[0].y], ['x', 1], null],
  };
  state.list.actions.push({ key: '>', label: '아래층', pick: pick(selected, '>') });
  for (const key of ['>', 'PageDown']) assert.deepEqual(input(state, key).command, pick(selected, '>'));
  for (const key of ['<', 'PageUp']) assert.equal(input(state, key), null);
  assert.equal(input(state, '>', { repeat: true }), null);
  assert.equal(input(state, '^').action, 'vehicle_parts_up');
  assert.equal(input(state, 'V').action, 'vehicle_parts_down');
  show(state, 'ko');
  assert.equal(modal.all('vehicle-mount').length, 9);
  assert.deepEqual(modal.all('vehicle-below').map(cell => cell.textContent), [':']);
  const [up, down] = get('vehicle-decks').all('button');
  assert.match(get('vehicle-decks').textContent, /갑판 \+1.*아래 \+0: 참고용/);
  assert(up.disabled);
  down.handlers.click();
  assert.deepEqual(sent, [pick(selected, '>')]);
});
