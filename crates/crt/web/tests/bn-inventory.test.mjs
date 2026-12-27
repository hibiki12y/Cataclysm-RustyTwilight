import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { renderScreenModal } from '../panels.js';
import { buildClientMessage, translateDomKey } from '../protocol.js';

const file = new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url);
const bindings = JSON.parse(readFileSync(file, 'utf8'));
const list = { mode: 'carried', map: false, scrollable: true, overmap_mini: { kind: 'scenario' } };
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const input = (item_action, event, state = {}) => translateDomKey(
  typeof event === 'string' ? { key: event } : event, { ...list, item_action, ...state }, { keymap: 'bn' },
);

// The BN inventory context toggles categories. Page and endpoint inputs
// reach the server, which knows the displayed rows after a filter or sort.
test('BN inventory and disassembly use the selector for pages and category mode', () => {
  const category = bindings.find(row => row.category === 'INVENTORY' && row.id === 'CATEGORY_SELECTION');
  assert(category.bindings.some(binding => binding.key === 'TAB'));
  const keys = {
    PageUp: 'page_up', PageDown: 'page_down', Home: 'home', End: 'end',
    ArrowUp: 'up', ArrowDown: 'down', Enter: 'enter', Escape: 'esc',
  };
  for (const menu of ['inventory', 'disassemble', 'eat', 'read', 'drop', 'drop_adj']) {
    for (const [key, command] of Object.entries(keys)) {
      assert.deepEqual(input(menu, key), press(command), menu + ' ' + key);
    }
    for (const shiftKey of [false, true]) {
      const event = { key: 'Tab', shiftKey };
      const result = input(menu, event);
      assert.deepEqual(result, press({ char: '\t' }));
      assert.equal(buildClientMessage('watch', { type: 'command', command: result.command }), null);
      assert.deepEqual(input(menu, { ...event, repeat: true }), { kind: 'local', action: 'noop' });
    }
    // NumLock off on the numeric keypad still navigates one row at a time.
    assert.deepEqual(input(menu, { key: 'ArrowUp', code: 'Numpad8' }), press('up'));
    assert.deepEqual(input(menu, { key: 'ArrowDown', code: 'Numpad2' }), press('down'));
  }
  assert.deepEqual(input('inventory', 'ArrowRight'), press('enter'));
  for (const [key, intent] of [['ArrowRight', 'right'], ['ArrowLeft', 'left']]) {
    assert.deepEqual(input('disassemble', key), press(intent));
  }
  for (const key of ['h', 'l']) assert.deepEqual(input('disassemble', key), press({ char: key }));
});

// A submenu, letter prompt or old carried list must never receive the
// category key. Keep the two Tab bindings on the live map independent.
test('category navigation stays out of prompts, item actions, old lists and the map', () => {
  for (const shiftKey of [false, true]) {
    const tab = { key: 'Tab', shiftKey };
    assert.equal(input('inventory', tab, { editing: true }), null);
    assert.equal(input('inventory', tab, { status: { slots: { selected: 0 } } }), null);
    for (const menu of [undefined, 'inventory_item']) {
      assert.deepEqual(input(menu, tab), { kind: 'local', action: 'noop' });
    }
    const map = input(undefined, tab, { mode: 'move', map: true, scrollable: false });
    assert.equal(map.command.id, shiftKey ? 'toggle_manual_combat_mode' : 'autoattack');
  }
  assert.equal(input('inventory', 'Tab', { overmap_mini: null }), null);
});

function inventoryPanel(t) {
  const node = () => ({
    className: '', children: [], attributes: {}, handlers: {}, content: '',
    get textContent() { return this.content + this.children.map(child => child.textContent).join(''); },
    set textContent(value) { this.children = []; this.content = value; },
    appendChild(child) { this.children.push(child); },
    setAttribute(name, value) { this.attributes[name] = value; },
    addEventListener(name, handler) { this.handlers[name] = handler; },
    focus() { document.activeElement = this; },
    all(cls) {
      return this.children.flatMap(child => [
        ...(child.className.split(' ').includes(cls) ? [child] : []), ...child.all(cls),
      ]);
    },
    querySelector(selector) { return this.all(selector.slice(1))[0]; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: node, createDocumentFragment: node };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const modal = node();
  const sent = [];
  const show = (snapshot, lang = 'en', role = 'player', keymap = 'bn') =>
    renderScreenModal(modal, snapshot, role, lang, {
      keymap,
      onCommand: command => sent.push(command),
      onBack: () => sent.push({ cmd: 'back' }),
      onEditSubmit: (before, after) => sent.push({ before, after }),
    });
  return { modal, sent, show };
}

const id = '18446744073709551615';
const book = {
  id, name: 'Book', source: 'bag', category: 'BOOKS', quantity: '×1',
  weight_mg: 1250000, volume_ml: 500, letter: 'A', favorite: true,
  pick: { cmd: 'action', id: 'inventory/inventory/' + id },
};
const details = { cursor: null, count: null, description: 'A manual.', lines: ['Material  Paper'] };
const inventory = {
  title: 'Inventory', order: 'id', filter: '', selected: 4, offset: 4, total: 5,
  by_category: true, rows: [book], details,
};
const examine = { key: '.', label: 'Examine', pick: { cmd: 'key', key: '.' } };
const snapshot = { ...list, inventory, item_action: 'inventory', actions: [examine] };

// Selecting a row never invokes its action. Check the exact decimal id,
// page offset, choice labels and uppercase Read command after opening it.
test('inventory shows a bounded page and sends the physical pick before any action', t => {
  const { modal, sent, show } = inventoryPanel(t);
  show(snapshot);
  assert.match(modal.textContent, /5\/5.*Category mode.*BOOKS/);
  const row = modal.all('inventory-row')[0];
  assert.equal(row.attributes['aria-current'], 'true');
  assert(row.textContent.includes('#' + id));
  assert.match(row.textContent, /★ \[A\] Book.*1.25 kg.*500 ml/);
  assert.match(modal.textContent, /A manual\.Material  Paper/);
  row.handlers.click();
  assert.deepEqual(sent, [book.pick]);
  modal.all('inventory-primary')[0].handlers.click();
  assert.deepEqual(sent.at(-1), examine.pick);
  const read = { key: 'R', label: '읽기', pick: { cmd: 'press', key: { char: 'R' } } };
  show({
    ...snapshot, item_action: 'inventory_item', actions: [read],
    inventory: { ...inventory, rows: Array(100).fill(book), details: { ...details, cursor: 0 } },
    screen: { notice: [{ text: '읽을 수 없습니다.' }] },
  }, 'ko');
  assert.equal(modal.all('inventory-row').length, 34);
  assert.equal(modal.all('inventory-primary').length, 0);
  assert.match(modal.textContent, /읽을 수 없습니다\..*읽기/);
  const action = modal.all('inventory-action')[0];
  assert.equal(action.attributes['aria-current'], 'true');
  action.handlers.click();
  assert.deepEqual(sent.at(-1), read.pick);
});

// While composing, neither Enter nor Escape should leak to the game.
// The server has a 64-byte field and rejects directional control marks.
test('inventory filter preserves an IME draft, rejects long input and submits once', async t => {
  const { modal, sent, show } = inventoryPanel(t);
  const editing = { ...snapshot, editing: true, item_action: null };
  show(editing, 'ko');
  await Promise.resolve();
  const input = modal.all('inventory-search')[0];
  assert.equal(document.activeElement, input);
  assert(modal.all('inventory-row')[0].disabled);
  const event = { key: 'Enter', preventDefault() {}, stopPropagation() {} };
  for (const value of ['가'.repeat(22), 'abc\u202e']) {
    input.value = value;
    input.handlers.input();
    assert.equal(input.attributes['aria-invalid'], 'true');
    input.handlers.keydown(event);
  }
  input.value = '사과';
  input.handlers.input();
  input.handlers.keydown({ ...event, isComposing: true });
  input.handlers.keydown({ ...event, repeat: true });
  assert.deepEqual(sent, []);
  show(editing, 'ko');
  await Promise.resolve();
  const next = modal.all('inventory-search')[0];
  assert.equal(next.value, '사과');
  next.handlers.keydown(event);
  next.handlers.keydown(event);
  assert.deepEqual(sent, [{ before: '', after: '사과' }]);
  next.handlers.keydown({ ...event, key: 'Escape' });
  assert.deepEqual(sent.at(-1), { cmd: 'back' });
});

// Only a scenario player using the BN keymap gets private item details.
// Legacy clients and spectators keep their ordinary terminal screen.
test('watchers and older carried lists keep the terminal fallback', t => {
  const { modal, sent, show } = inventoryPanel(t);
  for (const [patch, role, keymap] of [
    [{}, 'watch', 'bn'], [{}, 'player', 'crt'], [{ inventory: null }, 'player', 'bn'],
    [{ overmap_mini: null }, 'player', 'bn'],
  ]) {
    show({ ...snapshot, ...patch, screen: { title: [{ text: 'Items' }], body: [] } }, 'en', role, keymap);
    assert.equal(modal.all('inventory-sheet').length, 0);
    assert.match(modal.textContent, /Items/);
    assert.doesNotMatch(modal.textContent, /A manual/);
  }
  assert.deepEqual(sent, []);
});

// The physical keyboard and touch buttons share the exact action advertised
// by the server. Holding a key cannot reverse the mark or equip another row.
test('BN inventory offers W, w and * only for the selected physical copy', t => {
  const { modal, sent, show } = inventoryPanel(t);
  for (const [binding, key, verb] of [
    ['WEAR', 'W', 'wear'], ['WIELD', 'w', 'wield'], ['TOGGLE_FAVORITE', '*', 'favorite'],
  ]) {
    const definition = bindings.find(row => row.category === 'INVENTORY' && row.id === binding);
    assert(definition.bindings.some(entry => entry.key === key));
    const pick = { cmd: 'action', id: book.pick.id + '/' + verb };
    const shortcuts = [{ key, label: verb, pick }];
    const state = { inventory: { ...inventory, shortcuts } };
    assert.deepEqual(input('inventory', key, state), { kind: 'command', command: pick });
    assert.deepEqual(input('inventory', { key, repeat: true }, state), { kind: 'local', action: 'noop' });
    assert.deepEqual(input('inventory', key, { inventory: { shortcuts: [] } }), { kind: 'local', action: 'noop' });
    assert.equal(buildClientMessage('watch', { type: 'command', command: pick }), null);
    show({ ...snapshot, ...state });
    const button = modal.all('inventory-shortcut')[0];
    assert.equal(button.textContent, '[' + key + ']' + verb);
    button.handlers.click();
    assert.deepEqual(sent.at(-1), pick);
    assert.deepEqual(input('inventory', 'ArrowUp', state), press('up'));
    assert.deepEqual(input('inventory', 'ArrowDown', state), press('down'));
    assert.deepEqual(input('inventory', key), press({ char: key }));
    for (const action of ['drop', 'drop_adj', 'inventory_item', undefined]) {
      assert.deepEqual(input(action, key, state), press({ char: key }));
    }
    assert.deepEqual(input('inventory', key, { ...state, editing: true }), press({ char: key }));
  }
});
