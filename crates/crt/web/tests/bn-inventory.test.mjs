import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { fitInventoryColumns, renderScreenModal } from '../panels.js';
import { buildClientMessage, translateDomKey } from '../protocol.js';

const file = new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url);
const bindings = JSON.parse(readFileSync(file, 'utf8'));
const list = { mode: 'carried', map: false, scrollable: true, overmap_mini: { kind: 'scenario' } };
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const input = (item_action, event, state = {}) => translateDomKey(
  typeof event === 'string' ? { key: event } : event, { ...list, item_action, ...state }, { keymap: 'bn' },
);

/// Press the two BN item keys on both import paths. They must request
/// the named selector, while explicit drops and modal answers stay local.
test('imported games distinguish eat and apply from the ordinary carried list', () => {
  for (const kind of ['bn', 'campaign']) {
    const map = { mode: 'move', map: true, overmap_mini: { kind } };
    for (const [key, id] of [['E', 'eat'], ['a', 'apply']]) {
      const expected = { kind: 'command', command: { cmd: 'action', id } };
      assert.deepEqual(input(undefined, key, map), expected);
      assert.deepEqual(translateDomKey({ key }, map, { keymap: 'crt' }), press({ char: key }));
      assert.equal(input(undefined, { key, ctrlKey: true }, map), null);
      assert.equal(input(undefined, { key, repeat: true }, map), null);
      for (const guard of [{ editing: true }, { list: {} }, { status: { slots: { selected: 0 } } },
        { hud: { finished: true } }, { question: {} }, { mode: 'aim' }]) {
        assert.notDeepEqual(input(undefined, key, { ...map, ...guard }), expected);
      }
    }
    for (const key of ['i', 'd', 'w', 'r']) assert.deepEqual(input(undefined, key, map), press({ char: ';' }));
    assert.deepEqual(input(undefined, 'F', map), press({ char: 'F' }));
  }
});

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
    className: '', children: [], dataset: {}, attributes: {}, handlers: {}, content: '',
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
    querySelector(selector) { return this.all(selector.split('.').at(-1))[0]; },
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
const details = { cursor: null, count: null, description: 'A manual.', notes: ['Not equipped'],
  sections: [['Material: <color_light_blue>Paper</color>', 'Volume: <color_yellow>0.250</color> L'], ['A manual.']] };
const inventory = {
  title: 'Inventory', order: 'id', filter: '', selected: 4, offset: 4, total: 5,
  by_category: true, rows: [book], details,
};
const examine = { key: '.', label: 'Examine', pick: { cmd: 'key', key: '.' } };
const snapshot = { ...list, inventory, item_action: 'inventory', actions: [examine] };

/// Imported consume and apply lists need the same row clicks, navigation
/// and empty-list cancellation as scenarios. Exercise the rendered sheet.
test('imported item windows select a physical row without acting on it', t => {
  const { modal, sent, show } = inventoryPanel(t);
  for (const kind of ['bn', 'campaign']) {
    for (const item_action of ['eat', 'apply']) {
      const pick = { cmd: 'action', id: 'inventory/' + item_action + '/' + id };
      const state = { ...snapshot, item_action, overmap_mini: { kind },
        inventory: { ...inventory, rows: [{ ...book, pick }] } };
      show(state);
      assert.equal(modal.all('inventory-row').length, 1);
      modal.all('inventory-row')[0].handlers.click();
      assert.deepEqual(sent.at(-1), pick);
      assert.deepEqual(input(item_action, 'Tab', state), press({ char: '\t' }));
      assert.deepEqual(input(item_action, 'q', state), press('esc'));
      const editor = { ...state, editing: true, item_action: null,
        inventory: { ...state.inventory, editor: 'carried:' + item_action + ':area' } };
      show(editor);
      assert.equal(modal.all('inventory-row').length, 1);
      assert.deepEqual(input(null, 'q', editor), press({ char: 'q' }));
      show(state, 'en', 'watch');
      assert.equal(modal.all('inventory-row').length, 0);
      show(state, 'en', 'player', 'crt');
      assert.equal(modal.all('inventory-row').length, 0);
      const empty = { ...state, inventory: { total: 0, rows: [] } };
      assert.deepEqual(input(item_action, 'Enter', empty), press('esc'));
    }
  }
});

// Show the page position and keep physical ids out of player-facing labels.
// A tap selects that copy without invoking its action, even past 2^53.
test('inventory shows a bounded page and sends the physical pick before any action', t => {
  const { modal, sent, show } = inventoryPanel(t);
  show(snapshot);
  assert.match(modal.textContent, /5\/5.*Category mode.*BOOKS/);
  const row = modal.all('inventory-row')[0];
  assert.equal(row.attributes['aria-current'], 'true');
  assert(!modal.textContent.includes(id));
  assert.equal(row.children[0].textContent, '5');
  assert.equal(modal.all('inventory-source')[0].textContent, 'Carried  /  BOOKS');
  assert(!row.attributes['aria-label'].includes(id));
  assert.equal(row.title, row.attributes['aria-label']);
  assert.match(row.textContent, /★ \[A\] Book.*1.25 kg.*500 ml/);
  assert.match(modal.textContent, /Material: PaperVolume: 0\.250 LA manual\.Not equipped/);
  assert.equal(modal.all('bn-fg-yellow').at(-1).textContent, '0.250');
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
  assert.equal(modal.all('inventory-detail')[0].dataset.item, id);
  assert(!modal.textContent.includes(id));
  assert.equal(modal.all('inventory-primary').length, 0);
  assert.match(modal.textContent, /읽을 수 없습니다\..*읽기/);
  const action = modal.all('inventory-action')[0];
  assert.equal(action.attributes['aria-current'], 'true');
  action.handlers.click();
  assert.deepEqual(sent.at(-1), read.pick);
});

// The item window of examine_item_menu stands at the left edge, which its frame
// name tells the style sheet. Each action has the colour of its rating, and the
// information of the same item keeps its place when another action is chosen.
test('item actions show their ratings and keep the information where it was', t => {
  const { modal, show } = inventoryPanel(t);
  const pick = key => ({ cmd: 'key', key });
  const actions = ['a', 'R', 'd'].map(key => ({ key, label: 'Do ' + key, pick: pick(key) }));
  const open = (cursor, ratings) => show({
    ...snapshot, item_action: 'inventory_item', actions,
    inventory: { ...inventory, details: { ...details, cursor, ratings } },
  });
  open(0, ['iffy', 'cant', 'good']);
  assert.equal(modal.dataset.frame, 'item');
  const rows = modal.all('inventory-action');
  assert.deepEqual(rows.map(row => row.children[1].className), ['bn-fg-lred', 'bn-fg-gray', 'bn-fg-lgreen']);
  assert.deepEqual(rows.map(row => row.className.includes('is-cant')), [false, true, false]);
  modal.all('inventory-detail')[0].scrollTop = 96;
  open(1, ['iffy', 'cant', 'good']);
  assert.equal(modal.all('inventory-detail')[0].scrollTop, 96);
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

// What: the list of drops shows marks, BN's third column and the load after
// the drop, and a click, the arrow and Enter work on the marks.
// Why: BN drops many items at once and says in advance what is left.
// How: render one marked and one unmarked row and use each control.
test('the drop list has a column with the chosen items', t => {
  const { modal, sent, show } = inventoryPanel(t);
  const row = (id, name, marked, units) => ({
    ...book, id, name, quantity: '×' + units, favorite: false, letter: null,
    selection: { hotkey: '', marked, units },
    pick: { cmd: 'action', id: 'inventory/drop/' + id + '/mark' },
  });
  const drop = { key: '.', label: 'Drop item', pick: { cmd: 'key', key: '.' } };
  const chosen = {
    hint: 'To drop x items, type a number before selecting.', title: 'ITEMS TO DROP', quantity: 7,
    rows: [{ name: '3 of 9 nail', source: 'bag' }, { name: 'rock', source: 'worn', automatic: true }],
    load: { weight_mg: 1000000, capacity_mg: 30000000, volume_ml: 500, storage_ml: 2000 },
  };
  const state = {
    ...snapshot, item_action: 'drop', actions: [drop],
    inventory: { ...inventory, total: 2, selected: 0, offset: 0, chosen, rows: [row('3', 'nail', 3, 9), row('4', 'rag', 0, 1)] },
  };
  show(state, 'en');
  assert.equal(modal.all('inventory-hint')[0].textContent, chosen.hint);
  const column = modal.all('inventory-chosen')[0];
  assert.deepEqual(column.children.map(line => line.textContent), ['ITEMS TO DROP', '3 of 9 nail', '\\ rock']);
  assert.deepEqual(modal.all('inventory-bn-mark').map(mark => mark.textContent), ['# ', '- ']);
  assert.deepEqual(modal.all('inventory-row').map(row => row.children[0].textContent), ['1', '2']);
  // The name of a line of drops has its copies, so a pack shows its nails once.
  const pack = { ...row('5', 'nail', 0, 9), quantity: '9' };
  assert.match(modal.all('inventory-capacity')[0].textContent, /1\.0\/30\.0/);
  assert.match(modal.all('pickup-quantity')[0].textContent, /7_/);
  modal.all('inventory-row')[1].handlers.click();
  assert.deepEqual(sent.pop(), { cmd: 'action', id: 'inventory/drop/4/mark' });
  for (const button of modal.all('inventory-tool').filter(b => /Enter|→/.test(b.textContent))) button.handlers.click();
  assert.deepEqual(sent.splice(-2), [drop.pick, { cmd: 'press', key: 'right' }]);
  assert.deepEqual(input('drop', 'ArrowRight', state), press('right'));
  for (const key of ['ArrowRight', 'Enter', ',']) {
    assert.deepEqual(input('drop', { key, repeat: true }, state), { kind: 'local', action: 'noop' });
  }
  show({ ...state, inventory: { ...state.inventory, rows: [pack] } }, 'en');
  assert.match(modal.all('inventory-bn-name')[0].textContent, /- nail \(9\)$/);
});

// What: a comparison fills the screen with two item windows, each figure in
// the colour of its verdict, and the arrows scroll without a command.
// Why: BN shows both descriptions together, green for the better figure.
// How: render a pair, read the colours, press the keys and the back button.
test('two compared items stand side by side', t => {
  const { modal, sent, show } = inventoryPanel(t);
  const item = (name, verdict) => ({
    name, description: 'About ' + name, lines: ['Material  Wood'],
    figures: [{ name: 'Bash', value: '12', verdict }, { name: 'Storage', value: '1.00 L', verdict: '' }],
  });
  const state = {
    ...snapshot, item_action: 'compare', actions: [],
    inventory: { ...inventory, compared: [item('bat', 'better'), { ...item('rock', 'worse'), kind: 'stone' }] },
  };
  show(state, 'en');
  assert.equal(modal.dataset.frame, 'compared');
  const boxes = modal.all('compared-item');
  assert.deepEqual(boxes.map(box => box.children[0].textContent), ['bat', 'rock']);
  assert.equal(boxes[1].children[1].textContent, 'stone');
  const colors = boxes.map(box => box.all('compared-figure').map(line => line.children[1].className));
  assert.deepEqual(colors, [['bn-fg-lgreen', 'bn-fg-yellow'], ['bn-fg-lred', 'bn-fg-yellow']]);
  modal.all('compared-back')[0].handlers.click();
  assert.deepEqual(sent.pop(), { cmd: 'back' });
  for (const [key, action] of [['ArrowUp', 'compared_up'], ['PageDown', 'compared_down'], ['Enter', 'noop'], ['d', 'noop']]) {
    assert.deepEqual(input('compare', key, state), { kind: 'local', action });
  }
  assert.deepEqual(input('compare', 'Escape', state), press('esc'));
});

function pickupRow(id, hotkey, name, units, marked, source = 'ground') {
  return {
    ...book, id, name, source, category: '의료품', quantity: '×' + units, favorite: false, letter: null,
    selection: { hotkey, units, marked }, pick: { cmd: 'action', id: 'pickup/toggle/' + id },
  };
}

const pickup = {
  ...list, mode: 'nearby',
  hud: { carry: { weight_mg: 1000000, capacity_mg: 30000000, volume_ml: 500, storage_ml: 2000 } },
  inventory: {
    ...inventory, title: '물품 줍기', selected: 1, offset: 0, total: 3,
    rows: [
      pickupRow(id, 'a', '붕대', 5, 2),
      pickupRow('13', 'b', '소독약', 1, 1, 'cargo'),
      pickupRow('14', 'c', '거즈', 3, 0),
    ],
    pickup: {
      cargo: null, quantity: 2, prefix: null, marked: 3,
      load: { weight_mg: 3500000, capacity_mg: 30000000, volume_ml: 2200, storage_ml: 2000 },
    },
  },
};
const pickupKey = key => ({ cmd: 'action', id: 'pickup/key/' + key });

// BN shows partial (#), whole (+) and untouched (-) stacks separately.
// The server also counts marks outside the current filter and predicts load.
test('pickup renders multiple marks, quantities and the projected load in Korean', t => {
  const { modal, sent, show } = inventoryPanel(t);
  show(pickup, 'ko');
  const rows = modal.all('inventory-row');
  assert.equal(rows.length, 3);
  assert.deepEqual(rows.map(row => row.attributes['aria-pressed']), ['true', 'true', 'false']);
  assert.deepEqual(rows.map(row => row.attributes['aria-current']), ['false', 'true', 'false']);
  assert.match(rows[0].textContent, /^a# 붕대2\/5/);
  assert.match(rows[1].textContent, /^b\+ 소독약1\/1/);
  assert.match(rows[2].textContent, /^c- 거즈×3/);
  assert.match(modal.all('inventory-source')[0].textContent, /화물.*의료품/);
  assert.equal(modal.all('pickup-quantity')[0].textContent, '입력 2_');
  const carry = modal.all('inventory-capacity')[0];
  assert.equal(carry.textContent, '무게 (kg): 3.5/30.0부피 (L): 2.20/2.00');
  assert.equal(carry.all('bn-fg-red')[0].textContent, '부피 (L): 2.20/2.00');
  assert.equal(modal.all('inventory-primary')[0].textContent, '[Enter]줍기 (3)');
  assert(!modal.textContent.includes(id));
  for (const row of rows) row.handlers.click();
  assert.deepEqual(sent, pickup.inventory.rows.map(row => row.pick));
  const sheet = pickup.inventory;
  show({ ...pickup, inventory: {
    ...sheet, filter: '붕대', rows: [sheet.rows[0]], total: 1, selected: 0,
    pickup: { ...sheet.pickup, quantity: 0, prefix: 'a' },
  } });
  assert.equal(modal.all('pickup-quantity')[0].textContent, 'Input `a_');
  assert.equal(modal.all('inventory-primary')[0].textContent, '[Enter]Pick up (3)');
  modal.all('inventory-primary')[0].handlers.click();
  assert.deepEqual(sent.at(-1), pickupKey('.'));
});

// What: the first line, the key lines and the red mark of the pickup window.
// Why: BN `pick_up_from_items` shows the load with all marks, over the limit
// in red, and `!` before the things of others. How: render one foreign stack
// over the volume limit and use the keys by click. Two phones with one line
// keep their number before the name and their charge behind it.
test('pickup has the lines of the Bright Nights window', t => {
  const { modal, sent, show } = inventoryPanel(t);
  const sheet = pickup.inventory;
  const rows = [{ ...sheet.rows[0], foreign: true }, ...sheet.rows.slice(1)];
  const phones = { ...rows[1], name: 'phone', quantity: '9/20', selection: { hotkey: 'b', units: 2, marked: 0 } };
  show({ ...pickup, inventory: { ...sheet, rows: [rows[0], phones] } }, 'en');
  assert.match(modal.all('inventory-bn-name')[1].textContent, /^b- 2 phone \(9\/20\)/);
  show({ ...pickup, inventory: { ...sheet, rows } }, 'en');
  assert.equal(modal.dataset.frame, 'pickup');
  const head = modal.all('pickup-head')[0];
  assert.equal(head.textContent, 'PICK Wgt 3.5/30.0  Vol 2.20/2.00');
  assert.equal(head.all('bn-fg-red')[0].textContent, '2.20');
  const names = modal.all('inventory-bn-name').map(name => name.textContent);
  assert.match(names[0], /^a# ! 5 붕대/);
  assert.match(names[1], /^b\+ 소독약/);
  const keys = modal.all('pickup-key');
  assert.deepEqual(keys.map(item => item.textContent), ['[h] Unmark', '[/] Filter', '[l] Mark',
    '[BACKTAB] Prev', '[,] All', '[TAB] Next', '[ESC] Cancel', '[RETURN] Pick up (3)']);
  for (const item of keys) item.handlers.click();
  assert.deepEqual(sent, [...'h/l[,]'].map(pickupKey).concat({ cmd: 'back' }, pickupKey('.')));
  assert.equal(modal.all('pickup-keys')[0].all('bn-fg-yellow')[0].textContent, '2_');
});

// Buttons and physical keys use the same picker commands, including the
// separate casing for wearing and wielding. Page keys scroll details locally.
test('pickup sends BN mark, filter, gear and page choices by keyboard and click', t => {
  const { modal, sent, show } = inventoryPanel(t);
  const state = { ...pickup, inventory: { ...pickup.inventory, total: 19, offset: 16, selected: 17 } };
  show(state, 'ko');
  const buttons = modal.all('inventory-tool');
  for (const [binding, key, label, value] of [
    ['SELECT_ALL', ',', '[,]전체 선택·해제', ','],
    ['LEFT', 'ArrowLeft', '[←]해제', 'h'], ['RIGHT', 'ArrowRight', '[→]선택', 'l'],
    ['UP', 'ArrowUp', '[↑]이전', 'k'], ['DOWN', 'ArrowDown', '[↓]다음', 'j'],
    ['WEAR', 'W', '[W]착용', 'W'], ['WIELD', 'w', '[w]들기', 'w'],
    [null, '/', '[/]필터', '/'], [null, 'Tab', '[Tab]페이지 내리기', ']'],
    [null, { key: 'Tab', shiftKey: true }, '[Shift+Tab]페이지 올리기', '['],
  ]) {
    if (binding) {
      const def = bindings.find(row => row.category === 'PICKUP' && row.id === binding);
      assert(def.bindings.some(entry => entry.input_method === 'keyboard' && entry.key === value));
    }
    const button = buttons.find(item => item.textContent === label);
    assert(button, label);
    button.handlers.click();
    assert.deepEqual(sent.at(-1), pickupKey(value));
    assert.deepEqual(input(null, key, state), { kind: 'command', command: sent.at(-1) });
  }
  for (const key of ['2', 'e', 'z', 'Z', '`', ':', ';']) {
    assert.deepEqual(input(null, key, state), { kind: 'command', command: pickupKey(key) });
  }
  for (const key of [',', 'W', 'a', 'ArrowRight', 'Tab']) {
    assert.deepEqual(input(null, { key, repeat: true }, state), { kind: 'local', action: 'noop' });
  }
  for (const [key, action] of [['PageUp', 'pickup_up'], ['PageDown', 'pickup_down']]) {
    assert.deepEqual(input(null, key, state), { kind: 'local', action });
  }
});

// Two sources on one square require an explicit choice before a stack can
// be marked. Spectators never receive an actionable pickup menu.
test('pickup chooses between cargo and ground before listing any rows', t => {
  const { modal, sent, show } = inventoryPanel(t);
  for (const cargo of [true, false]) {
    const state = { ...pickup, inventory: {
      ...pickup.inventory, rows: [], total: 0, selected: null, details: null,
      pickup: { ...pickup.inventory.pickup, cargo, marked: 0, quantity: 0 },
    } };
    show(state, 'ko');
    assert.match(modal.textContent, /어디에서 주우시겠습니까\?/);
    assert.equal(modal.all('inventory-row').length, 0);
    assert.equal(modal.all('inventory-primary').length, 0);
    const choices = modal.all('inventory-action');
    assert.deepEqual(choices.map(row => row.textContent), ['[1]화물', '[2]지면']);
    assert.deepEqual(choices.map(row => row.attributes['aria-current']), [String(cargo), String(!cargo)]);
    const choice = cargo ? '1' : '2';
    choices[cargo ? 0 : 1].handlers.click();
    assert.deepEqual(sent.at(-1), pickupKey(choice));
    assert.deepEqual(input(null, choice, state), { kind: 'command', command: sent.at(-1) });
    assert.equal(buildClientMessage('watch', { type: 'command', command: sent.at(-1) }), null);
  }
  show({ ...pickup, screen: { title: [{ text: 'Items' }], body: [] } }, 'ko', 'watch');
  assert.equal(modal.all('inventory-sheet').length, 0);
  assert.doesNotMatch(modal.textContent, /붕대|소독약/);
});

// What: the "Use item" window with a refused row. Why: BN keeps only the name
// and a red reason, and takes the ACTION column of the others. How: render one
// row of each kind, and check the key that takes the wielded item in r.
test('refused items keep their name and the reason in place of the figures', t => {
  const { modal, show } = inventoryPanel(t);
  const row = (id, rest) => ({ id, name: 'Item ' + id, source: 'bag', category: 'TOOLS', quantity: '×1',
    weight_mg: 1000, volume_ml: 250, favorite: false, letter: null, figures: ['Light fuse'], pick: null, ...rest });
  show({ ...list, item_action: 'apply', actions: [], inventory: {
    title: 'Use item', order: 'id', filter: '', total: 2, selected: null, offset: 0, columns: ['ACTION'],
    rows: [row('1'), row('2', { denial: 'You need a source of fire!' })], details: null,
  } }, 'en');
  const [usable, refused] = modal.all('inventory-row');
  assert.equal(usable.all('inventory-figure')[0].textContent, 'Light fuse');
  assert.equal(usable.all('inventory-note')[0].textContent, 'Light fuse');
  assert.equal(refused.all('inventory-figure').length, 0);
  assert.equal(refused.all('inventory-denial')[0].textContent, 'You need a source of fire!');
  assert.match(refused.attributes['aria-label'], /You need a source of fire!/);
  assert.deepEqual(input('reload_item', 'r'), press({ char: 'r' }));
});

/// A second Enter or held key must never equip an overflowing item. Both
/// input methods send the exact action of this physical copy and prompt.
test('capacity and weapon disposal choices use physical ids and have no default action', t => {
  const { modal, sent, show } = inventoryPanel(t);
  for (const [overflow, keys] of [['Not enough capacity to stash sheet.', 'Ww'], ['Dispose of knife?', '12']]) {
    const actions = [...keys].map(key => ({
      key, label: 'Choose ' + key, pick: { cmd: 'action', id: 'pickup/overflow/' + id + '/237/' + key },
    }));
    const state = { ...pickup, actions, inventory: {
      ...pickup.inventory, rows: [], total: 0, selected: null, details: null,
      pickup: { ...pickup.inventory.pickup, overflow, marked: 0, quantity: 0, answers: [
        ...actions.map(({ key, label }) => ({ key, label, moves: '1.00s (100)', enabled: true })),
        { key: '3', label: 'Wear item', enabled: false },
      ] },
    } };
    show(state, 'en');
    assert(modal.textContent.includes(overflow));
    assert.equal(modal.all('inventory-row').length, 0);
    assert.equal(modal.all('inventory-primary').length, 0);
    const choices = modal.all('inventory-action');
    // The impossible answer is there, in grey, and does nothing.
    assert.equal(choices.length, 3);
    assert.deepEqual(choices.map(choice => choice.disabled), [false, false, true]);
    assert(choices[0].textContent.includes('1.00s (100)'));
    assert.deepEqual(input(null, '3', state), { kind: 'local', action: 'noop' });
    for (const [index, choice] of actions.entries()) {
      choices[index].handlers.click();
      assert.deepEqual(sent.at(-1), choice.pick);
      assert.deepEqual(input(null, choice.key, state), { kind: 'command', command: choice.pick });
      assert.deepEqual(input(null, { key: choice.key, repeat: true }, state), { kind: 'local', action: 'noop' });
    }
    for (const key of ['Enter', '.', 'ArrowRight', keys === '12' ? 'w' : '2']) {
      assert.deepEqual(input(null, key, state), { kind: 'local', action: 'noop' });
    }
    assert.deepEqual(input(null, 'Escape', state), press('esc'));
    modal.all('pickup-cancel')[0].handlers.click();
    assert.deepEqual(sent.at(-1), { cmd: 'back' });
  }
});

// What: a wield window that is too narrow for its three columns. Why: BN puts
// the last columns below the others and then shortens the names, but never a
// number, by which the player compares weapons. How: columns that report the
// sum of their widths, in windows for three, two and one of them and less.
test('inventory columns that do not fit go below each other', () => {
  const picture = (room, widths) => {
    const columns = widths.map(([name, width]) => ({ name, width, childNodes: [name],
      append(...rows) { this.childNodes.push(...rows); },
      remove() { shown.splice(shown.indexOf(this), 1); } }));
    const shown = [...columns];
    const classes = [];
    fitInventoryColumns({
      clientWidth: room,
      get scrollWidth() { return shown.reduce((sum, column) => sum + column.width, 0); },
      querySelectorAll: () => columns.filter(column => column.name !== 'chosen'),
      querySelector: () => columns.find(column => column.name === 'chosen'),
      classList: { add: name => classes.push(name) },
    });
    return [shown.map(column => column.childNodes.join('+')), classes];
  };
  const three = [['bag', 40], ['ground', 40], ['worn', 40]];
  assert.deepEqual(picture(120, three), [['bag', 'ground', 'worn'], []]);
  assert.deepEqual(picture(100, three), [['bag', 'ground+worn'], []]);
  assert.deepEqual(picture(50, three), [['bag+ground+worn'], []]);
  assert.deepEqual(picture(30, three), [['bag+ground+worn'], ['is-tight']]);
  const chosen = [...three, ['chosen', 20]];
  assert.deepEqual(picture(60, chosen), [['bag+ground+worn', 'chosen'], []]);
  assert.deepEqual(picture(50, chosen), [['bag+ground+worn'], []]);
});

// What: the styles of the two lists that once cut the text a player needs.
// Why: no unit test has a layout, and one word in the style brings the fault
// back. How: numbers must keep their full width, and a narrow list must wrap.
test('numbers of the inventory and names of a narrow list are never cut', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.inventory-source-column \{[^}]*grid-template-columns: auto repeat\(11, max-content\);/);
  const narrow = css.slice(css.indexOf('/* A narrow list keeps the whole name.')).split('\n}\n')[0];
  assert.match(narrow, /max-width: 680px/);
  assert.match(narrow, /\.list-row \{ flex-wrap: wrap;/);
  assert.match(narrow, /\.list-cell-first \{ flex: 1 0 auto;[^}]*white-space: normal;/);
});

// What: selected inventory/multidrop/dialogue rows and active crafting/building
// tabs keep white foreground contrast on --bn-select, and scrolling tabs leave
// a clear gap before the header badge. Why: regressions (#221, #226) painted
// dark gray/green text on saturated blue and clipped tab labels against the
// speed readout. How: assert the exact rules in style.css.
test('selected highlights keep legible contrast and tabs clear the speed badge', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.inventory-sheet \.inventory-row\.selected > \.inventory-bn \* \{ color: inherit; \}/);
  assert.match(css, /\.dialogue-options \.selected \.dialogue-key \{ color: var\(--bn-white\); \}/);
  assert.match(css, /\.viewport-modal > :is\(\.recipe-categories, \.construction-tabs\) \{ margin-right: calc\(var\(--header\) \+ 1ch\); border-right: 1px solid var\(--bn-dgray\); \}/);
  assert.match(css, /:is\(\.recipe-categories \.recipe-tab, \.construction-tab\)\[aria-pressed=true\] \{ background: var\(--bn-select\); color: var\(--bn-white\); \}/);
});

// What: wide character sheet notes/bionics clear borders without clipping
// long Korean bionic names, and crafting category/subcategory tabs fit
// ANIMALS and MAGAZINES at 1280x800 with clean arrows and white active tab.
// Why: regressions (#262, #263) overlapped stat descriptions on Encumbrance,
// clipped bionic names, and truncated crafting tab labels. How: assert the
// exact rules in style.css.
test('character sheet and crafting tabs reserve room for KO bionics and full tab names', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.char-sheet\.is-scenario \{ width: 90ch; gap: 0; \}/);
  assert.match(css, /"skills bionics \." minmax\(0, 1fr\) \/ 29ch 34ch 27ch;/);
  assert.match(css, /\.is-scenario > \.char-sheet-grid > \.cs-box \{[^}]*padding-bottom: 4px;/);
  assert.match(css, /\.cs-notes \{[^}]*padding: 4px 1ch;/);
  assert.match(css, /\.viewport-modal:has\(> \.recipe-categories\) \{ --header: 22ch; \}/);
  assert.match(css, /\.viewport-modal > \.recipe-categories \{ gap: 1ch; padding: 0 1ch; \}/);
  assert.match(css, /\.recipe-subcategories \{ gap: 0\.5ch; margin-right: 39ch; padding: 0 0\.5ch; border: 0; \}/);
  assert.match(css, /\.recipe-subcategories \.recipe-tab\[aria-pressed=true\] \{ background: var\(--bn-select\); color: var\(--bn-white\); box-shadow: none; \}/);
});

// What: desktop inventory/drop and examine modals stay inside #viewport-pane
// instead of covering the right sidebar, and phone overmap keeps all 8 note
// buttons visible without clipping the last row. Why: #207 overlapped the KO
// sidebar at 1440x900, examine-dialog clipped sidebar text (#297), and 192px
// cut off the bottom button row at 390x844. How: assert the style.css rules.
test('desktop modals stay inside viewport-pane and mobile overmap shows all controls', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.viewport-modal:has\(> \.examine-dialog\) \{ position: absolute; inset: 0; padding: 16px; pointer-events: none; \}/);
  assert.match(css, /\.viewport-modal:has\(> \.inventory-sheet\) \{\s*position: absolute;[^}]*max-width: calc\(100% - 16px\);[^}]*max-height: calc\(100% - 32px\);/);
  assert.match(css, /\.overmap-split\.scenario-chart:has\(\.om-note-tools\) \{\s*grid-template-rows: minmax\(0, 1fr\) min\(45%, 240px\);/);
});

// What: Crafting (.recipe-tabs) and Options (.bn-options-card) stay clear of
// the desktop right sidebar, and map-mode refusal status prefers noticeLine
// over the generic refusal fallback. Why: #404 and #410 overlapped the right
// sidebar at 1280x800, and #628 masked Said/DriveRefusal notices behind
// refusalText(). How: assert the style.css and panels.js rules.
test('crafting and options clear sidebar and refusal banner keeps noticeLine', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  const panels = readFileSync(new URL('../panels.js', import.meta.url), 'utf8');
  assert.match(css, /\.viewport-modal:is\(:has\(> \.recipe-tabs\), :has\(> \.construction-tabs\)\) \{\s*position: absolute; inset: 0 auto 0 50%; transform: translateX\(-50%\);/);
  assert.match(css, /\.viewport-modal:has\(> \.recipe-tabs\) \{\s*width: min\(calc\(26\.7ch \+ 66\.7vw\), calc\(100% - 16px\)\);/);
  assert.match(css, /\.bn-options-card \{[^}]*calc\(\(100vw - var\(--opt-side, 352px\)\) \/ 2\)[^}]*max-width: calc\(100vw - var\(--opt-side, 352px\) - 16px\);/);
  assert.match(panels, /else if \(refusedCode\) \{\s*statusText = noticeLine \|\| refusalText\(refusedCode, lang\);/);
});
