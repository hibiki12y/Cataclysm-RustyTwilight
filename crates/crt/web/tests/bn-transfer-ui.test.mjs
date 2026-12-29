import assert from 'node:assert/strict';
import test from 'node:test';
import { MAX_MODAL_DOM_ROWS, renderHelpModal, renderListModal } from '../panels.js';

const choose = (action, row = 0) => ({ cmd: 'choose', panel: 'transfer', action, row });
const id = '18446744073709551614';
const row = (id, name, selected = false) => ({
  id, cells: [name, '×4', 'SE'], selected, enabled: true, command: choose(' ', id),
});

function scenario() {
  const labels = { '.': 'Move one', g: 'Move stack', m: 'Move amount', z: 'Move all', n: 'Auto-pickup' };
  const actions = [...'hlia12345689vxo.mgzeun'].map(key => ({
    key, label: labels[key] ?? key, pick: choose(key, '.mgeun'.includes(key) ? id : 0),
  }));
  return {
    mode: 'panel', map: false, overmap_mini: { kind: 'scenario' }, scrollable: true,
    list: {
      id: 'transfer', title: 'Advanced inventory', filter: 'nail', actions,
      rows: [row(4, 'Nail gun'), row(id, 'Nails', true)],
      transfer: { active: 0, locations: ['a', 'i'], labels: ['Nearby', 'Inventory'],
        other_filter: 'water', other: [['Water', '×1', 'Bag']] },
    },
  };
}

function fixture(t) {
  const create = tag => ({
    tag, children: [], dataset: {}, attrs: {}, handlers: {}, content: '', className: '',
    set textContent(text) { this.content = text; this.children = []; },
    get textContent() { return this.content + this.children.map(node => node.textContent).join(''); },
    appendChild(node) { this.children.push(node); },
    addEventListener(type, fn) { this.handlers[type] = fn; },
    setAttribute(key, value) { this.attrs[key] = value; },
    focus() { document.activeElement = this; },
    all(cls) {
      return this.children.flatMap(child => [
        ...(child.className.split(' ').includes(cls) || child.tag === cls ? [child] : []), ...child.all(cls),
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
  const modal = create('div');
  const sent = [];
  const show = (snapshot, role = 'player', lang = 'en') =>
    renderListModal(modal, create('div'), snapshot, role, lang, {
      keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack: () => sent.push('back'),
      onEditSubmit: (before, after) => sent.push([before, after]),
    });
  const action = key => modal.all('button').find(node => node.dataset.action === key);
  return { modal, sent, show, action };
}

// Both panes show their own items and filters. Only the buttons below
// the location keypad may move items, using the server's full physical id.
test('advanced inventory separates pane, location and row selection from the move commands', t => {
  const { modal, sent, show, action } = fixture(t);
  const state = scenario();
  show(state);
  const [left, right] = modal.all('transfer-pane');
  assert.match(left.textContent, /Nearby.*nail.*Nails/);
  assert.match(right.textContent, /Inventory.*water.*Water/);
  assert.equal(right.all('list-row').length, 0);
  assert.equal(modal.all('transfer-path')[0].textContent, 'Nearby → Inventory');
  assert(action('7').disabled);
  assert(action('h').disabled);
  assert.equal(action('a').attrs['aria-pressed'], 'true');
  assert.deepEqual(modal.all('transfer-keypad')[0].children.map(node => node.dataset.action), [...'789456123']);
  for (const key of ['l', 'i', '8', 'v', 'x', '/']) action(key).handlers.click();
  for (const item of left.all('list-row')) item.handlers.click();
  assert.deepEqual(sent.splice(0), [
    ...[...'li8vx'].map(key => choose(key)), { cmd: 'press', key: { char: '/' } }, choose(' ', 4), choose(' ', id),
  ]);
  for (const key of '.mgz') {
    const move = action(key);
    move.handlers.click();
    move.handlers.click();
  }
  assert.deepEqual(sent, [choose('.', id), choose('m', id), choose('g', id), choose('z')]);
  Object.assign(state.list.transfer, { active: 1, locations: ['i', 'v5'] });
  show(state, 'player', 'ko');
  assert.equal(action('5').attrs['aria-pressed'], 'true');
  assert.equal(action('v').attrs['aria-pressed'], 'true');
  assert.match(modal.textContent, /위치 선택/);
  assert(action('l').disabled);
  assert(!action('h').disabled);
});

// A missing, stale or bulk row must not get a fallback action. An
// observer may read both panes but has no handlers that change the game.
test('advanced inventory ignores stale picks and remains read-only when watched', t => {
  const { modal, show, action } = fixture(t);
  const state = scenario();
  show(state, 'watch');
  for (const btn of modal.all('button')) {
    assert(btn.disabled);
    assert.equal(btn.handlers.click, undefined);
  }
  assert.equal(modal.all('transfer-panes').length, 1);
  state.list.rows[1].command = choose('.', id);
  state.list.actions.find(item => item.key === 'g').pick = choose('g', 4);
  show(state);
  assert(modal.all('list-row')[1].disabled);
  assert(!action('g'));
  state.list.rows = [];
  state.list.actions = state.list.actions.filter(item => item.key !== 'z');
  show(state);
  assert(modal.all('list-empty').length);
  for (const key of '.mgzeun') assert(!action(key));
  assert(!action('5').disabled);
});

// Enter IME completion and repeats never submit a partial quantity.
// Refused values keep a visible message and Esc dismisses only the prompt.
test('transfer editors preserve Korean input and reject oversized pastes before sending', async t => {
  const { modal, sent, show } = fixture(t);
  const state = scenario();
  state.list.edit = { text: '', label: '옮길 수량', limit: 6 };
  state.list.transfer.prompt = 'amount';
  state.status = { refused: 'not_now' };
  state.screen = { notice: [{ text: '수량을 확인하세요.' }] };
  show(state, 'player', 'ko');
  await Promise.resolve();
  const input = modal.all('edit-input')[0];
  assert.equal(input, document.activeElement);
  assert.equal(input.inputMode, 'numeric');
  assert.equal(modal.all('transfer-notice')[0].attrs.role, 'alert');
  assert.equal(modal.all('transfer-moves').length, 0);
  const key = (key, extra) => input.handlers.keydown({ key, ...extra, preventDefault() {}, stopPropagation() {} });
  input.value = '1234567';
  input.handlers.input();
  assert.equal(input.attrs['aria-invalid'], 'true');
  key('Enter');
  input.value = '2';
  input.handlers.input();
  key('Enter', { repeat: true });
  key('Enter', { isComposing: true });
  key('Escape', { isComposing: true });
  assert.deepEqual(sent, []);
  key('Enter');
  key('Enter');
  key('Escape');
  assert.deepEqual(sent, [['', '2'], 'back']);

  state.list.edit = { text: '', label: '검색', limit: 10 };
  state.list.transfer.prompt = 'filter';
  show(state, 'player', 'ko');
  await Promise.resolve();
  const filter = modal.all('edit-input')[0];
  filter.handlers.compositionstart();
  filter.value = '한ㄱ';
  show(state, 'player', 'ko');
  assert.equal(modal.all('edit-input')[0], filter);
  filter.handlers.compositionend();
  filter.value = '한글./';
  filter.handlers.input();
  filter.handlers.keydown({ key: 'Enter', preventDefault() {}, stopPropagation() {} });
  assert.deepEqual(sent.at(-1), ['', '한글./']);
  state.list.transfer.prompt = 'destination_all';
  state.list.edit = { text: '', label: '확인', limit: 5 };
  show(state, 'watch');
  const observer = modal.all('edit-input')[0];
  assert(observer.disabled);
  assert.equal(observer.placeholder, 'Y 5');
  observer.handlers.keydown({ key: 'Enter' });
  assert.equal(sent.length, 3);
});

// A long description is a document, so navigation scrolls its text and
// closing it returns to the panes without selecting or moving another item.
test('examining a transfer stack gives the description its own scroll area', t => {
  const { modal, show, sent } = fixture(t);
  const state = scenario();
  state.list = { id: 'transfer', title: 'Aspirin', rows: [], actions: [],
    passage: { paragraphs: ['50 g · 100 ml', 'Description. '.repeat(300)] } };
  show(state);
  const detail = modal.all('list-detail-pane')[0];
  assert.equal(document.activeElement, detail);
  assert.equal(detail.textContent, state.list.passage.paragraphs.join(''));
  assert.equal(modal.all('list-empty').length, 0);
  let stopped = 0;
  for (const key of ['PageDown', 'Enter', 'Escape']) {
    detail.handlers.keydown({ key, stopPropagation() { stopped++; } });
  }
  assert.equal(stopped, 1);
  modal.all('button')[0].handlers.click();
  assert.deepEqual(sent, ['back']);
});

// Check both panes together: a full inactive preview must not displace
// the selected row or exceed the shared limit on item nodes.
test('both inventory panes share the modal row budget and the help shows BN key names', t => {
  const { modal, show } = fixture(t);
  const state = scenario();
  state.list.rows = Array.from({ length: 700 }, (_, i) => row(i * 2 + 2, 'Item ' + i));
  state.list.rows.push(row(id, 'Last match', true));
  state.list.transfer.other = Array.from({ length: 800 }, () => ['Water', '×1', 'Bag']);
  show(state);
  assert.equal(modal.all('list-row').length + modal.all('transfer-preview').length, MAX_MODAL_DOM_ROWS);
  assert.match(modal.all('selected')[0].textContent, /Last match/);
  renderHelpModal(modal, true, 'en', 'bn', { snapshot: state, keybindings: true, role: 'player' });
  const bindings = new Map(modal.all('help-row').map(node => node.children.map(c => c.textContent)));
  assert.equal(bindings.get('Enter'), 'Move one');
  assert.equal(bindings.get('M'), 'Move stack');
  assert.equal(bindings.get('m'), 'Move amount');
  assert.equal(bindings.get(','), 'Move all');
  assert.equal(bindings.get('p'), 'Auto-pickup');
  assert(!bindings.has('g'));
  assert(!bindings.has('7'));
});

// What: the columns and totals of a pane. Why: BN tells the source, amount,
// weight and volume of each row, and the limit only where one exists. How:
// render a pane of several squares beside the survivor's inventory.
test('advanced inventory shows the figures of rows and the load of both panes', t => {
  const { modal, show } = fixture(t);
  const state = scenario();
  state.list.rows[1].cells.push('12.50', '0.08');
  Object.assign(state.list.transfer, { sorts: ['name', 'weight'], loads: [
    { weight_mg: 12_500_000, volume_ml: 80, capacity_mg: null, capacity_ml: null },
    { weight_mg: 50_000_000, volume_ml: 500, capacity_mg: 45_000_000, capacity_ml: 650 },
  ] });
  show(state);
  const [left, right] = modal.all('transfer-pane');
  assert.deepEqual(left.all('transfer-figure').map(node => node.textContent), ['12.50', '0.08']);
  assert.equal(left.all('transfer-load')[0].textContent, '12.5 kg0.08 L');
  assert.equal(right.all('transfer-load')[0].textContent, '50.0/45.0 kg0.50/0.65 L');
  assert.equal(right.all('bn-fg-red').length, 1);
  assert.match(left.all('transfer-columns')[0].textContent, /srcamtweightvol/);
  assert.match(right.all('transfer-legend')[0].textContent, /Sort: weight/);
});
