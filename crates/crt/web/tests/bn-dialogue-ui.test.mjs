import assert from 'node:assert/strict';
import test from 'node:test';
import { MAX_MODAL_DOM_ROWS, renderHelpModal, renderListModal } from '../panels.js';

const pick = (row, action) => ({ cmd: 'choose', panel: 'talk', row, action });
const id = 2 ** 52 + 17;
function conversation(active = 0) {
  const reply = (index, shortcut, text, enabled = true, danger = false, detail = '') => ({
    id: id + index, shortcut, cells: [text], detail, selected: active === index, enabled, danger,
    command: pick(id + index, enabled && !danger ? '.' : ' '),
  });
  const rows = [
    reply(0, 'a', '[PERSUADE 50%] ' + 'Tell me more. '.repeat(60)),
    reply(1, 'd', 'Trade with me.', false, false, 'You need $2.00 more credit.'),
    reply(2, 'x', 'Fight me!', true, true, 'You may be attacked. Press Y to say it anyway.'),
    reply(3, 'y', 'No thanks.'),
  ];
  const actions = [{ key: 'x', label: 'End the talk', pick: pick(0, 'x') }];
  if (rows[active].danger) actions.push({ key: 'y', label: 'Say it anyway', pick: pick(id + active, 'y') });
  return {
    mode: 'panel', map: false, overmap_mini: { kind: 'scenario' },
    list: {
      id: 'talk', title: 'Avery', rows, actions,
      passage: { paragraphs: ['Avery: "<Hello!>', 'A long story. '.repeat(90) + '"'] },
    },
  };
}

function fixture(t) {
  const create = tag => ({
    tag, className: '', children: [], attrs: {}, dataset: {}, handlers: {}, content: '',
    set textContent(value) { this.content = value; this.children = []; },
    get textContent() { return this.content + this.children.map(node => node.textContent).join(''); },
    setAttribute(name, value) { this.attrs[name] = value; },
    addEventListener(name, fn) { this.handlers[name] = fn; },
    appendChild(child) { this.children.push(child); },
    focus() { document.activeElement = this; },
    scrollIntoView(options) { this.scrolled = options; },
    all(cls) {
      return this.children.flatMap(node =>
        node.tag === cls || node.className.split(' ').includes(cls) ? [node, ...node.all(cls)] : node.all(cls));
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
  const show = (state, role = 'player', lang = 'en', keymap = 'bn') =>
    renderListModal(modal, create('div'), state, role, lang, {
      keymap, onCommand: cmd => sent.push(cmd), onBack: () => sent.push('back'),
      onEditSubmit: (old, text) => sent.push([old, text]),
    });
  const help = snapshot => {
    const dialog = create('div');
    renderHelpModal(dialog, true, 'en', 'bn', { snapshot, role: 'player', keybindings: true });
    return new Map(dialog.all('help-row').map(row => row.children.map(node => node.textContent)));
  };
  return { show, sent, modal, help };
}

/// Long speech and reply text must be readable in full. Reply x and y are
/// different from ending the conversation and confirming a dangerous reply.
test('dialogue renders complete exchanges and sends the exact reply under the pointer', t => {
  const { show, sent, modal } = fixture(t);
  const state = conversation();
  show(state);
  assert.equal(modal.all('dialogue-speech')[0].textContent,
    'Avery: "<Hello!>\n\n' + 'A long story. '.repeat(90) + '"');
  assert.equal(modal.all('dialogue-past').length, 0);
  assert.equal(modal.all('dialogue-history')[0].scrollTop, undefined);
  assert.equal(modal.all('dialogue-reply')[0].textContent, state.list.rows[0].cells[0]);
  assert.deepEqual(modal.all('dialogue-key').map(el => el.textContent), ['a', 'd', 'x', 'y']);
  const rows = modal.all('list-row');
  assert.equal(rows[0].attrs['aria-current'], 'true');
  assert(rows[0].scrolled);
  assert.match(rows[1].textContent, /more credit/);
  assert.match(rows[2].textContent, /may be attacked/);
  assert.equal(modal.all('dialogue-confirm').length, 0);
  for (const row of rows) row.handlers.click();
  modal.all('dialogue-exit')[0].handlers.click();
  assert.deepEqual(sent, [...state.list.rows.map(row => row.command), pick(0, 'x')]);
  state.list.passage.history = [{ speech: 'Avery: "누구세요?"', reply: '생존자입니다.' }, { speech: 'Avery: "혼자요?"', reply: '네.' }];
  show(state, 'player', 'ko');
  assert.equal(modal.all('dialogue-past')[0].textContent,
    'Avery: "누구세요?"\n당신: 생존자입니다.\n\nAvery: "혼자요?"\n당신: 네.');
  assert.match(modal.textContent, /답변/);
});

/// Clicking a warning only selects it. The separate Y control must match
/// the current row, reject keyboard activation by Enter and submit only once.
test('only the current enabled warning can offer the explicit confirmation', t => {
  const { show, sent, modal, help } = fixture(t);
  const state = conversation(2);
  show(state);
  const warning = modal.all('dialogue-confirm')[0];
  assert.equal(warning.textContent, '[Y] Say it anyway');
  let prevented = 0;
  for (const key of ['Enter', ' ']) warning.handlers.keydown({ key, preventDefault() { prevented++; } });
  assert.equal(prevented, 2);
  modal.all('selected')[0].handlers.click();
  warning.handlers.click();
  warning.handlers.click();
  assert.deepEqual(sent, [pick(id + 2, ' '), pick(id + 2, 'y')]);
  const bindings = help(state);
  assert(!bindings.has('Enter'));
  assert.equal(bindings.get('Y'), 'Say it anyway');
  assert.equal(bindings.get('y'), 'No thanks.');
  assert.match(bindings.get('x'), /Fight me!/);
  assert.equal(bindings.get('Esc'), 'End the talk');
  const danger = state.list.rows[2];
  danger.enabled = false;
  show(state);
  assert.equal(modal.all('dialogue-confirm').length, 0);
  danger.enabled = true;
  state.list.actions[1].pick = pick(id, 'y');
  state.list.actions[0].pick = pick(id, 'x');
  show(state);
  assert.equal(modal.all('dialogue-confirm').length, 0);
  assert.equal(modal.all('dialogue-exit').length, 0);
});

/// The filter preserves server letters and removes hidden responses from
/// help. Malformed or missing command data cannot make a reply actionable.
test('dialogue help follows filtered rows and stale commands fail closed', t => {
  const { show, modal, help } = fixture(t);
  const state = conversation(3);
  state.list.filter = 'thanks';
  state.list.rows = state.list.rows.slice(3);
  show(state);
  assert.match(modal.textContent, /thanks/);
  const bindings = help(state);
  for (const key of ['↑ / ↓', 'PgUp / PgDn', '/', 'Enter', 'y', 'Esc']) assert(bindings.has(key), key);
  for (const key of ['a', 'd', 'x', 'Y']) assert(!bindings.has(key), key);
  const row = state.list.rows[0];
  for (const invalid of [null, pick(id, '.'), pick(row.id, 'y'), { ...pick(row.id, '.'), panel: 'chat' }]) {
    row.command = invalid;
    show(state);
    const button = modal.all('list-row')[0];
    assert(button.disabled);
    assert.equal(button.handlers.click, undefined);
  }
  state.list.rows = [];
  state.list.empty = 'Nothing found.';
  show(state);
  assert.match(modal.textContent, /Nothing found/);
  assert(!help(state).has('Enter'));
});

/// Reading as a spectator cannot send commands. A partner picker, a CRT
/// session and a filter editor must keep their existing list controls.
test('the dialogue layout applies only to a live BN conversation outside the editor', async t => {
  const { show, modal, sent } = fixture(t);
  const state = conversation(2);
  show(state, 'watch');
  assert.equal(modal.all('dialogue-speech').length, 1);
  for (const button of modal.all('button')) {
    assert(button.disabled);
    assert.equal(button.handlers.click, undefined);
  }
  assert.equal(modal.all('dialogue-confirm').length, 0);
  for (const [snapshot, keymap] of [
    [{ ...state, list: { ...state.list, passage: null } }, 'bn'],
    [{ ...state, overmap_mini: null }, 'bn'],
    [state, 'crt'],
  ]) {
    show(snapshot, 'player', 'en', keymap);
    assert.equal(modal.all('dialogue').length, 0);
    assert.equal(modal.all('list-split-body').length, 1);
  }
  state.editing = true;
  state.list.edit = { label: '검색', text: '', limit: 80 };
  show(state, 'player', 'ko');
  await Promise.resolve();
  const input = modal.all('edit-input')[0];
  assert.equal(document.activeElement, input);
  input.value = 'Y답변/x';
  input.handlers.keydown({ key: 'Enter', preventDefault() {}, stopPropagation() {} });
  assert.deepEqual(sent, [['', 'Y답변/x']]);
});

/// The web client bounds row nodes around the selection even with a
/// larger server list. No unassigned reply letter is inferred from its index.
test('a long response list keeps the selected row and its original id', t => {
  const { show, modal, sent } = fixture(t);
  const state = conversation();
  state.list.rows = Array.from({ length: MAX_MODAL_DOM_ROWS + 20 }, (_, i) => ({
    id: id + i, cells: ['Reply ' + i], enabled: true, command: pick(id + i, ' '),
  }));
  state.list.rows.at(-1).selected = true;
  state.list.rows.at(-1).command.action = '.';
  show(state);
  const rows = modal.all('list-row');
  assert.equal(rows.length, MAX_MODAL_DOM_ROWS);
  assert.equal(modal.all('selected')[0].dataset.rowId, String(state.list.rows.at(-1).id));
  assert.equal(modal.all('dialogue-key').at(-1).textContent, '»');
  rows.at(-2).handlers.click();
  assert.deepEqual(sent, [pick(state.list.rows.at(-2).id, ' ')]);
});

/// What: the menu of `e` keeps what BN's row does not say, and says it once.
/// Why: a wide window prints only the name in a row, so the place must stand
/// below. How: a row whose detail already names the time but not the place.
test('the examine menu says the place of the choice under the rows', t => {
  const { show, modal } = fixture(t);
  const row = { id: 1, enabled: true, selected: true, shortcut: 'p', cells: ['Peek', 'East window', '2.00s'], detail: 'time 2.00s' };
  const state = { mode: 'panel', overmap_mini: { kind: 'scenario' }, list: { id: 'examine', title: 'Curtains', rows: [row], actions: [] } };
  show(state);
  assert.equal(modal.all('list-detail')[0].textContent, 'East windowtime 2.00s');
  row.detail = '';
  row.cells = ['Peek'];
  show(state);
  assert.equal(modal.all('list-detail').length, 0);
});

/// Use the server's reply ranges, including filtered lists and the last
/// partial page. Every header button sends its exact action only once.
test('dialogue header and help follow the offered quick keys and current page', t => {
  const { show, sent, modal, help } = fixture(t);
  const state = conversation(3);
  const actions = [...'LSYO'].map((key, i) => ({
    key, label: ['Look at', 'Size up stats', 'Yell', 'Check opinion'][i], pick: pick(0, key),
  }));
  state.list.actions.push(...actions);
  state.list.passage.pages = [{ start: 0, end: 3 }, { start: 3, end: 4 }];
  show(state);
  const buttons = modal.all('dialogue-quick');
  assert.deepEqual(buttons.map(btn => btn.textContent), actions.map(item => '[' + item.key + '] ' + item.label));
  const bindings = help(state);
  for (const item of actions) assert.equal(bindings.get(item.key), item.label);
  for (const btn of buttons) {
    btn.handlers.click();
    btn.handlers.click();
  }
  assert.deepEqual(sent, actions.map(item => item.pick));
  assert.equal(modal.all('dialogue-page')[0].textContent, '< Page 2/2 >');
  state.list.rows = state.list.rows.slice(3);
  state.list.passage.pages = [{ start: 0, end: 1 }];
  show(state, 'watch', 'ko');
  assert.equal(modal.all('dialogue-page')[0].textContent, '< 쪽 1/1 >');
  for (const button of modal.all('button')) {
    assert(button.disabled);
    assert.equal(button.handlers.click, undefined);
  }
  show(state);
  assert.equal(modal.all('dialogue-page')[0].textContent, '< Page 1/1 >');
  state.list.rows[0].danger = true;
  state.list.rows[0].command = pick(id + 3, ' ');
  state.list.actions.push({ key: 'y', label: 'Say it anyway', pick: pick(id + 3, 'y') });
  actions[0].pick = pick(2, 'L');
  show(state);
  assert.deepEqual(modal.all('dialogue-quick').map(b => b.textContent), ['[S] Size up stats', '[O] Check opinion']);
  assert.equal(help(state).get('Y'), 'Say it anyway');
  state.list.rows = [];
  state.list.passage.pages = [];
  show(state);
  assert.equal(modal.all('dialogue-page').length, 0);
});
