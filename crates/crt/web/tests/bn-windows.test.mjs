import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { buildPauseMenuItems, messageAge, powerInput, powerKey, renderListModal, renderScreenModal, ruleColumnKey, scrollSheetText } from '../panels.js';
import { noItemsToShow, sanitizePreferences, translateDomKey } from '../protocol.js';

const scenario = { map: false, overmap_mini: { kind: 'scenario' } };
const press = (snapshot, key, extra = {}) => translateDomKey({ key, ...extra }, snapshot, { keymap: 'bn' });

function withDocument(t) {
  const node = () => ({
    className: '', children: [], dataset: {}, attributes: {}, handlers: {}, content: '',
    get textContent() { return this.content + this.children.map(child => child.textContent).join(''); },
    set textContent(value) { this.children = []; this.content = value; },
    get childElementCount() { return this.children.length; },
    appendChild(child) { this.children.push(child); },
    setAttribute(name, value) { this.attributes[name] = value; },
    addEventListener(name, handler) { this.handlers[name] = handler; },
    all(cls) {
      return this.children.flatMap(child => [
        ...(child.className.split(' ').includes(cls) ? [child] : []), ...child.all(cls),
      ]);
    },
    querySelector() { return null; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: node, createDocumentFragment: node };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  return node;
}

const row = (at, name, active, page = 'b') => ({ page, at, id: name.replaceAll(' ', '_'), name, active, fg: 9, notes: [] });
const bionics = {
  kind: 'bionics', page: 'b', at: 1, detail: 'Burns ethanol.', aiming: false,
  power: ['500kJ', '500kJ'],
  rows: [row(0, 'Zapper', false), row(1, 'Ethanol Burner', true), row(2, 'Alarm', true)],
};

// What: letters, arrows and Tab in the bionics window. Why: BN works an
// implant by its letter, but the server only knows a cursor and `.`; a wrong
// step would switch another implant. A passive one has no letter
// (`add_bionic`). How: the commands for each key.
test('a bionic letter selects its own row and only switches an active one', () => {
  const root = {};
  const use = { cmd: 'key', key: '.' };
  assert.deepEqual(powerKey(root, bionics, 'a'), [use]);
  assert.deepEqual(powerKey(root, bionics, 'b'), [{ cmd: 'scroll', rows: 1 }, use]);
  assert.deepEqual(powerKey(root, bionics, 'c'), []);
  assert.deepEqual(powerKey(root, bionics, ' '), []);
  assert.deepEqual(powerKey(root, bionics, 'tab'), [{ cmd: 'scroll', rows: -1 }]);
  assert.deepEqual(powerKey(root, bionics, 'down'), [{ cmd: 'scroll', rows: 1 }]);
  // Examining never switches anything.
  assert.equal(powerKey(root, bionics, 'examine'), null);
  assert.deepEqual(powerKey(root, bionics, 'b'), [{ cmd: 'scroll', rows: 1 }]);
});

// What: `=` gives a bionic another letter. Why: BN swaps the letters of two
// bionics, Space takes one away and Escape changes nothing; nothing may be
// switched on the way. How: the answers one after the other, with a store
// that keeps what the browser would keep, and the settings that read it back.
test('a bionic takes a new letter and swaps it with the one that had it', () => {
  const root = {};
  const keep = { saved: {}, store: letters => Object.assign(keep.saved, letters) };
  const answer = (...keys) => keys.forEach(key => assert.equal(powerKey(root, bionics, key, keep), null, key));
  const input = () => powerInput(root, bionics, keep);
  assert.deepEqual(input(), { prompt: false, letters: 'ab' });
  answer('reassign');
  assert(input().prompt);
  answer('a', '1', 'b');
  assert.deepEqual(keep.saved, { Ethanol_Burner: 'b', Alarm: 'a' });
  // The entry under the cursor, also when it has no letter.
  answer('reassign', 'confirm', ';');
  assert.equal(keep.saved.Ethanol_Burner, ';');
  answer('reassign', 'a', ' ');
  assert.equal(keep.saved.Alarm, ' ');
  answer('reassign', ';', 'cancel', 'reassign', ' ');
  assert.deepEqual(input(), { prompt: false, letters: ';' });
  assert.deepEqual(sanitizePreferences({ power_letters: { ...keep.saved, '<b>': 'a', bio_x: 'xy' } }).power_letters, keep.saved);
});

// What: a usable trait is on another server page than the passive ones.
// Why: the cursor starts at its first row there. How: from the passive page.
test('a usable trait opens its own page before the cursor moves', () => {
  const sheet = {
    kind: 'mutations', page: 'v', at: 2, detail: '', aiming: false,
    rows: [row(0, 'Far-Sighted', false, 'v'), row(0, 'Wings', true, 'a'), row(1, 'Glow', true, 'a')],
  };
  assert.deepEqual(powerKey({}, sheet, 'c'),
    [{ cmd: 'key', key: 'a' }, { cmd: 'scroll', rows: 1 }, { cmd: 'key', key: '.' }]);
});

// What: the key map of the window. Why: CRT's other pages use letters that BN
// gives to implants, and a module that aims needs its plain keys.
test('power letters stay local and capitals open the other pages', () => {
  const state = { ...scenario, mode: 'powers', powers: bionics };
  assert.deepEqual(press(state, 'c'), { kind: 'local', action: 'power_c' });
  assert.deepEqual(press(state, 'Tab'), { kind: 'local', action: 'power_tab' });
  assert.deepEqual(press(state, 'V').command, { cmd: 'press', key: { char: 'v' } });
  assert.equal(press(state, 'c', { repeat: true }), null);
  assert.deepEqual(press(state, '='), { kind: 'local', action: 'power_reassign' });
  // A letter that the player gave wins, and an open question takes every key.
  const mapped = (key, powers) => translateDomKey({ key }, state, { keymap: 'bn', powers })?.action;
  assert.equal(mapped('V', { prompt: false, letters: 'V' }), 'power_V');
  assert.deepEqual(['Escape', 'Enter', ' ', 'V', ';'].map(key => mapped(key, { prompt: true, letters: '' })),
    ['power_cancel', 'power_confirm', 'power_ ', 'power_V', 'power_;']);
  const aiming = { ...state, powers: { ...bionics, aiming: true } };
  assert.notEqual(press(aiming, 'c')?.kind, 'local');
});

// What: a watcher gets the bionics window without a control that works.
test('a watcher cannot switch a bionic', t => {
  const modal = withDocument(t)();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  const state = { ...scenario, mode: 'powers', powers: bionics, actions: [] };
  renderScreenModal(modal, state, 'player', 'en', handlers);
  assert.equal(modal.dataset.frame, 'powers');
  assert.match(modal.textContent, /BIONICS.*Bionic Power: 500kJ\/500kJ.*ACTIVE \(2\)PASSIVE \(1\)/);
  assert(modal.all('power-row').every(button => !button.disabled));
  renderScreenModal(modal, state, 'watch', 'en', handlers);
  assert(modal.all('power-row').every(button => button.disabled));
  assert.deepEqual(sent, []);
});

// What: mutations hide bionic-only [TAB]/[I]/[F]/[X]/[G] controls (#236),
// selected power rows keep white contrast, and look-sheet/scores footers stay
// clear of scrollable content (#237, #242). How: render mutations + check CSS.
test('mutations omit bionic actions and footers do not overlap content', async t => {
  const { readFileSync } = await import('node:fs');
  const modal = withDocument(t)();
  const mutations = { ...bionics, kind: 'mutations', power: null, parts: [] };
  const actions = [
    { key: 'I', label: 'Install', id: 'install', pick: { cmd: 'key', key: 'I' } },
    { key: 'F', label: 'Fuel', id: 'fuel', pick: { cmd: 'key', key: 'F' } },
    { key: 'X', label: 'Remove', id: 'remove', pick: { cmd: 'key', key: 'X' } },
    { key: 'G', label: 'Grid', id: 'grid', pick: { cmd: 'key', key: 'G' } },
    { key: 'V', label: 'Bionics', id: 'bionics', pick: { cmd: 'key', key: 'V' } },
  ];
  renderScreenModal(modal, { ...scenario, mode: 'powers', powers: mutations, actions }, 'player', 'en',
    { keymap: 'bn', onCommand() {}, onBack() {} });
  assert.doesNotMatch(modal.textContent, /Switch tabs|Install|Fuel|Remove|Grid/);
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.power-row\.selected \{ background: var\(--bn-select\); color: var\(--bn-white\); \}/);
  assert.match(css, /\[data-frame="scores"\]\) \.frame-body \{ padding-bottom: 24px; \}/);
  assert.doesNotMatch(css, /\.look-sheet-foot \{[^}]*position:\s*absolute/);
});

// What: an empty item list. Why: BN shows one sentence and closes on any key;
// a search with no match must keep its window. How: both states and a key.
test('an empty item list is a popup that any key closes', t => {
  const inventory = { total: 0, filter: '', rows: [], title: 'Read', order: 'id' };
  const state = { ...scenario, mode: 'carried', item_action: 'read', inventory };
  assert(noItemsToShow(state));
  assert.deepEqual(press(state, 'g').command, { cmd: 'press', key: 'esc' });
  assert(!noItemsToShow({ ...state, inventory: { ...inventory, filter: 'x' } }));
  assert(!noItemsToShow({ ...state, inventory: { ...inventory, total: 1 } }));
  assert(!noItemsToShow({ ...state, editing: true }));
  const modal = withDocument(t)();
  renderScreenModal(modal, state, 'player', 'en', { keymap: 'bn', onCommand() {}, onBack() {} });
  assert.equal(modal.textContent, 'You have nothing to read.');
});

// What: the missions window and the direction question. Why: both replaced a
// full panel with BN's own shape. How: their text, on one screen each.
test('missions and directions use the BN windows', t => {
  const node = withDocument(t);
  const modal = node();
  const journal = {
    tabs: ['ACTIVE MISSIONS', 'COMPLETED MISSIONS'], active: 0, names: [], selected: null, notes: [],
    empty: 'You have no active missions!',
  };
  const handlers = { keymap: 'bn', onCommand() {}, onBack() {} };
  renderScreenModal(modal, { ...scenario, mode: 'community', journal, actions: [] }, 'player', 'en', handlers);
  assert.match(modal.textContent, /ACTIVE MISSIONS.*You have no active missions!/);
  const banner = node();
  const list = { id: 'examine', title: 'Examine where?', rows: [], actions: [] };
  renderListModal(node(), banner, { ...scenario, map: true, mode: 'panel', list }, 'player', 'en', handlers);
  assert.match(banner.textContent, /^Examine where\? \(Direction button\)/);
});

// What: the main menu. Why: `handle_main_menu` numbers its entries, and CRT
// leaves out the managers it lacks. How: one key must never name two entries.
test('the main menu keeps the BN keys without a clash', () => {
  const snapshot = {
    ...scenario, map: true, mode: 'move', hud: { finished: false },
    actions: ['pickup-rules', 'safe_mode', 'distractions', 'world-mods'].map(id => ({ pick: { cmd: 'panel', id } })),
  };
  const items = buildPauseMenuItems({ role: 'player', snapshot, prefs: { language: 'en', keymap: 'bn' } }, {});
  const keys = items.map(item => item.key);
  assert.equal(new Set(keys).size, keys.length);
  const label = key => items.find(item => item.key === key)?.label;
  assert.equal(label('5'), 'Safe Mode manager');
  assert.equal(label('6'), 'Distractions manager');
  assert.equal(label('8'), 'Active World Mods');
  assert.equal(label('9'), 'Action Menu');
  assert.match(label('a'), /^Quicksave/);
});

// What: ages in the message log. Why: BN clips an age to its largest unit and
// lines the units up. How: one value on each side of a unit's limit.
test('a message age keeps only its largest unit', () => {
  assert.equal(messageAge(0, 'en'), '0 seconds');
  assert.equal(messageAge(1, 'en'), '1  second');
  assert.equal(messageAge(3599, 'en'), '59 minutes');
  assert.equal(messageAge(3600, 'en'), '1    hour');
  assert.equal(messageAge(14 * 86400, 'en'), '2   weeks');
  assert.equal(messageAge(90, 'ko'), '1분');
  assert.equal(messageAge(-5, 'ko'), '0초');
});

// What: the three columns of Sort Armor. Why: a companion's list and the
// dialogs share its id but carry no columns, and must stay plain lists.
// How: draw the same list with and without the columns.
test('sort armor draws its columns only when the server sends them', t => {
  const node = withDocument(t);
  const line = (text, right) => ({ text, fg: 7, right: right && [right, 7] });
  const list = {
    id: 'armor-layers', title: 'Sort Armor', total: 1, selected: 0, filter: '', actions: [],
    rows: [{ selected: true, id: 1, text: 'jeans', lines: [line('jeans', '0.50'), line('    Warmth:', '20')] }],
  };
  const draw = extra => {
    const modal = node();
    const snapshot = { ...scenario, mode: 'panel', list: { ...list, ...extra } };
    renderListModal(modal, node(), snapshot, 'player', 'en', { keymap: 'bn', onCommand() {}, onBack() {} });
    return modal;
  };
  const wide = draw({ side: [line('Legs:')], foot: [{ ...line('Legs', '( 20)'), mid: ['16', 11] }] });
  assert.equal(wide.dataset.frame, 'armor');
  assert.equal(wide.all('armor-parts').length, 1);
  assert.match(wide.all('armor-about')[0].textContent, /Warmth:20/);
  assert.equal(wide.all('frame-mid')[0].textContent, '16');
  const plain = draw({});
  assert.notEqual(plain.dataset.frame, 'armor');
  assert.equal(plain.all('armor-parts').length, 0);
});

// What: the rules managers of safe mode and auto pickup. Why: Left and Right
// choose a column and Enter changes only that one, so a wrong column would
// change another part of the rule. How: the keys, the window and its clicks.
test('a rules manager changes the column under the cursor', t => {
  withDocument(t);
  const act = (key, at = 1) => ({ key, label: key, pick: { cmd: 'choose', panel: 'safe_mode', row: at, action: key } });
  const list = {
    id: 'safe_mode', title: 'Safe mode ON', switched: true,
    rows: [{ id: 1, cells: ['1', 'zombie*', 'Hostile', '0', 'Blacklist'], enabled: true, selected: true,
      command: { cmd: 'choose', panel: 'safe_mode', row: 1, action: '.' } }],
    actions: [act('t', 0), act('a', 0), act('f', 0), ...['.', 'b', 'h', 'm', 'x', 'g', 'e', 'd', 'u', 'n'].map(key => act(key))],
  };
  const snapshot = { ...scenario, mode: 'panel', list };
  for (const [key, action] of [['s', 't'], ['a', 'a'], ['~', 'f'], ['r', 'x'], ['c', 'g'], ['+', 'u'], ['-', 'n']]) {
    assert.deepEqual(press(snapshot, key).command, list.actions.find(item => item.key === action).pick, key);
  }
  // The transport letters of the server are not keys of the window.
  for (const key of ['t', 'g', 'b', 'h', 'x', 'u', 'n']) assert.equal(press(snapshot, key), null, key);
  assert.deepEqual(press(snapshot, 'ArrowRight'), { kind: 'local', action: 'rules_right' });
  assert.deepEqual(press(snapshot, 'Enter'), { kind: 'local', action: 'rules_edit' });
  assert.deepEqual(press(snapshot, 'Enter', { repeat: true }), { kind: 'local', action: 'noop' });

  const node = document.createElement('div');
  const chosen = () => ruleColumnKey(node, list, 'edit').action;
  assert.equal(chosen(), '.');
  for (const action of ['b', 'h', 'm', '.']) {
    assert.equal(ruleColumnKey(node, list, 'right'), null);
    assert.equal(chosen(), action);
  }
  ruleColumnKey(node, list, 'left');
  assert.equal(chosen(), 'm');

  const sent = [];
  const handlers = { keymap: 'bn', onCommand: pick => sent.push(pick.action), onBack() {} };
  const banner = document.createElement('div');
  renderListModal(node, banner, snapshot, 'player', 'en', handlers);
  assert.equal(node.dataset.frame, 'rules');
  assert.match(node.textContent, /SAFE MODE MANAGERAddRemoveCopyEnableDisable~ Default rule/);
  assert.match(node.textContent, /Safe Mode enabled:TrueSwitch#RulesAttitudeDistB\/W1>> zombie\*Hostile0Blacklist/);
  // A click on a cell of the chosen rule changes that cell.
  const [, line] = node.all('rules-row');
  line.children[2].handlers.click({ stopPropagation() {} });
  assert.deepEqual(sent, ['b']);
  // A watcher sees the rules but cannot change them.
  renderListModal(node, banner, snapshot, 'spectator', 'en', handlers);
  assert(node.all('rules-hint').every(button => button.disabled));
  // The item pages of the pickup rules keep the ordinary list.
  const items = { ...snapshot, list: { id: 'pickup-rules', title: 'Items', rows: [], actions: [] } };
  renderListModal(node, banner, items, 'player', 'en', handlers);
  assert.equal(node.dataset.frame, '');
});

// The evacuee knows no extras. A crash survivor can change the discovered
// marker without switching off the whole manager or acting as a watcher.
test('auto notes shows the map extra table and only acts on discovered rows', t => {
  const node = withDocument(t);
  const root = node();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: pick => sent.push(pick), onBack() {} };
  const pick = (action, row) => ({ cmd: 'choose', panel: 'auto_notes', row, action });
  const state = row => ({
    ...scenario, mode: 'panel',
    list: {
      id: 'auto_notes', title: 'Auto notes manager · Auto notes enabled: True', switched: true,
      rows: row ? [row] : [], empty: 'Discover more special encounters to populate this list',
      actions: (row ? ['.', 'e', 'd', 't'] : ['e', 'd', 't']).map(key =>
        ({ key, label: key, pick: pick(key, key === 't' ? 0 : row?.id ?? 0) })),
    },
  });
  const show = (snapshot, role = 'player', lang = 'en') =>
    renderListModal(root, node(), snapshot, role, lang, handlers);
  const empty = state();
  show(empty);
  assert.equal(root.dataset.frame, 'rules');
  assert.equal(root.all('list-detail-pane').length, 0);
  assert.match(root.textContent, /AUTO NOTES MANAGER.*Auto notes enabled:TrueSwitch/);
  assert.deepEqual(root.all('rules-caption')[0].children.map(cell => cell.textContent), ['Map Extra', 'Symbol', 'Enabled']);
  assert.equal(root.all('frame-empty')[0].textContent, empty.list.empty);
  assert.equal(root.all('auto-note-row').length, 0);
  const button = key => root.all('rules-hint').find(el => el.attributes['data-key'] === key);
  assert(button('e').disabled && button('d').disabled);
  for (const key of ['E', 'd', 'Enter']) assert.equal(press(empty, key), null);
  button('t').handlers.click();
  assert.deepEqual(sent.pop(), pick('t', 0));

  const row = { id: 17, selected: true, enabled: true, cells: ['Helicopter Crash', 'X', 'yes'],
    command: pick('.', 17), detail: 'A helicopter crashed here.' };
  const crash = state(row);
  show(crash);
  assert.equal(root.all('frame-empty').length, 0);
  const line = root.all('auto-note-row')[0];
  assert.deepEqual(line.children.map(cell => cell.textContent), ['>> Helicopter Crash', 'X', 'yes']);
  assert(root.textContent.includes(row.detail));
  line.all('auto-note-name')[0].handlers.click();
  button('d').handlers.click();
  button('e').handlers.click();
  button('.').handlers.click();
  assert.deepEqual(sent, [row.command, pick('d', 17), pick('e', 17), row.command]);
  for (const [key, action] of [['e', 'e'], ['E', 'e'], ['d', 'd'], ['D', 'd'], ['Enter', '.'], ['s', 't'], ['S', 't']]) {
    assert.deepEqual(press(crash, key).command, pick(action, action === 't' ? 0 : 17), key);
    assert.equal(press(crash, key, { repeat: true }), null);
  }
  for (const key of ['t', '.']) assert.equal(press(crash, key), null);
  const filtered = { ...crash, list: { ...crash.list, rows: [], filter: 'other', empty: 'Nothing found.' } };
  show(filtered);
  assert.equal(root.all('frame-empty')[0].textContent, 'Nothing found.');
  assert.equal(root.all('auto-note-row').length, 0);
  assert(button('e').disabled && button('d').disabled && button('.').disabled);
  assert.equal(press(filtered, 'Enter'), null);
  assert.deepEqual(press(filtered, 's').command, pick('t', 0));
  const disabled = state({ ...row, cells: ['헬리콥터 추락사고', 'X', '아니오'], tone: 'muted' });
  disabled.list.switched = false;
  show(disabled, 'player', 'ko');
  assert.match(root.textContent, /자동 메모 관리자.*자동 메모 설정:끔/);
  assert.deepEqual(root.all('rules-caption')[0].children.map(cell => cell.textContent), ['특이한 지역', '기호', '활성화']);
  assert.equal(root.all('auto-note-row')[0].children[2].textContent, '아니오');
  assert.equal(root.all('auto-note-name')[0].disabled, false);
  assert.equal(root.all('auto-note-name')[0].attributes['aria-pressed'], 'false');
  show(disabled, 'watch', 'ko');
  assert(root.all('rules-hint').every(item => item.disabled));
  assert(root.all('auto-note-name')[0].disabled);
});

// BN shows every operation even with no rules. Only the other tab
// accepts a click, and the letter T must still test the selected rule.
test('auto pickup tabs and scoped actions stay distinct on empty and populated pages', t => {
  withDocument(t);
  const root = document.createElement('div');
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: pick => sent.push(pick), onBack() {} };
  const act = (key, row = 0) => ({ key, label: key, pick: { cmd: 'choose', panel: 'pickup-rules', row, action: key } });
  const list = {
    id: 'pickup-rules', title: 'Auto pickup OFF', switched: false,
    tabs: { labels: ['Global', 'Character'], active: 0 },
    rows: [], actions: ['o', 'a', 'i', 'b', 't'].map(key => act(key)),
  };
  const snapshot = { ...scenario, mode: 'panel', list };
  const draw = (role = 'player') => renderListModal(root, document.createElement('div'), snapshot, role, 'en', handlers);
  draw();
  const [global, character] = root.all('frame-tab');
  assert.equal(global.textContent, 'Global');
  assert.equal(global.disabled, true);
  assert.equal(character.textContent, 'Character');
  assert.equal(character.disabled, false);
  character.handlers.click();
  assert.deepEqual(sent, [act('t').pick]);
  for (const [key, shiftKey] of [['t', false], ['b', true]]) {
    assert.deepEqual(press(snapshot, 'Tab', { shiftKey }).command, act(key).pick);
  }
  assert.equal(press(snapshot, 'Tab', { repeat: true }).action, 'noop');
  const button = label => root.all('rules-hint').find(item => item.textContent === label);
  for (const label of ['Copy', 'Move', 'Test', 'Remove', 'Enable', 'Disable']) {
    assert(button(label)?.disabled, label);
    assert(!button(label).handlers.click);
  }
  list.rows.push({ id: 2, cells: ['1', 'rag', 'Include', 'Enabled'], enabled: true, selected: true });
  list.actions.push(...['.', 'm', 'c', 'g', 'v'].map(key => act(key, 2)));
  draw();
  for (const [label, key] of [['Copy', 'c'], ['Move', 'g'], ['Test', 'v']]) {
    assert.equal(button(label).disabled, false);
    button(label).handlers.click();
    assert.deepEqual(sent.at(-1), act(key, 2).pick);
    assert.deepEqual(press(snapshot, label[0]).command, act(key, 2).pick);
  }
  ruleColumnKey(root, list, 'right');
  assert.deepEqual(ruleColumnKey(root, list, 'edit'), act('m', 2).pick);
  draw('spectator');
  assert(root.all('frame-tab').every(item => item.disabled));
  assert(root.all('rules-hint').every(item => item.disabled));
});

// What: the zones manager and its menus. Why: BN keeps the map in view, so
// the manager is a side panel, but its type and edit menus are plain menus;
// `+` moves a zone down the list there. How: the frame, the text and a click.
test('the zones manager stands beside the map and its menus stay menus', t => {
  withDocument(t);
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: pick => sent.push(pick), onBack() {} };
  const act = key => ({ key, label: key, pick: { cmd: 'choose', panel: 'zones', row: 2, action: key } });
  const zone = (id, name, more) => ({ id, cells: ['on', name, 'Auto Eat', '← 1'], detail: '1×1 squares', enabled: true,
    command: { cmd: 'choose', panel: 'zones', row: id, action: ' ' }, ...more });
  const snapshot = { ...scenario, mode: 'panel', list: { id: 'zones', title: 'Zone manager',
    rows: [zone(1, 'Kitchen', { tone: 'muted' }), zone(2, 'Pantry', { selected: true })],
    actions: ['a', 'x', 'd', 'u', 'n', '.', 'm', 'f', 'o', 'g'].map(act) } };
  const root = document.createElement('div');
  const banner = document.createElement('div');
  renderListModal(root, banner, snapshot, 'player', 'en', handlers);
  assert.equal(root.dataset.frame, 'zones');
  assert.equal(root.dataset.uilist, 'false');
  assert.match(root.textContent, /^Zones managerKitchen← 1>>Pantry← 1Auto Eat1×1 squaresAddRemoveDisable\+ Move down- Move up/);
  const [off, on] = root.all('zone-row');
  assert.match(off.className, /bn-fg-gray/);
  assert.match(on.className, /bn-fg-lgreen/);
  off.handlers.click();
  assert.deepEqual(sent, [snapshot.list.rows[0].command]);
  const types = { ...snapshot, list: { id: 'zones', title: 'Select zone type', rows: [], actions: [act('.')] } };
  renderListModal(root, banner, types, 'player', 'en', handlers);
  assert.equal(root.dataset.frame, '');
  assert.equal(root.dataset.uilist, 'true');
});

// What: the keys that move the text of a recipe or of a construction. Why:
// only the page knows how many lines fit, so a request to the server left the
// last lines out of reach. How: a pane of 100 points that is 1000 long.
test('the text of a recipe and of a construction moves by one page', () => {
  const pane = { scrollTop: 0, clientHeight: 100, scrollHeight: 1000 };
  const modal = { querySelectorAll: () => [pane] };
  const key = key => ({ cmd: 'key', key });
  const recipe = { mode: 'crafting', recipes: {} };
  assert.equal(scrollSheetText(modal, recipe, { cmd: 'press', key: { char: 'd' } }), true);
  assert.equal(pane.scrollTop, 100);
  assert.equal(scrollSheetText(modal, recipe, key('a')), true);
  assert.equal(pane.scrollTop, 0);
  // These letters are text in a filter, and orders in another window.
  assert.equal(scrollSheetText(modal, { ...recipe, editing: true }, key('d')), false);
  assert.equal(scrollSheetText(modal, { mode: 'move' }, key('d')), false);
  assert.equal(scrollSheetText(modal, recipe, key('j')), false);
  // The server moves to the next stage while there is one.
  const build = stage => ({ mode: 'homestead', construction: { details: { stage, stages: 2 } } });
  assert.equal(scrollSheetText(modal, build(1), key('d')), false);
  assert.equal(scrollSheetText(modal, build(2), key('d')), true);
  assert.equal(pane.scrollTop, 100);
});

// What: framed desktop modals (rules/AUTO PICKUP MANAGER, help, armor, powers,
// uilist, popup) stay inside #viewport-pane instead of positioning off 50vw.
// Why: at 1280x800, position: fixed centered on 50vw sliced 32px of the right
// sidebar under AUTO PICKUP MANAGER. How: assert the style.css rules.
test('framed desktop modals anchor inside viewport-pane without covering the sidebar', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.viewport-modal\[data-uilist="true"\] \{\s*inset: 50% auto auto 50%;\s*position: absolute;/);
  assert.match(css, /\.viewport-modal:is\(\[data-frame="columns"\], \[data-frame="scores"\], \[data-frame="morale"\], \[data-frame="powers"\], \[data-frame="armor"\], \[data-frame="rules"\], \[data-frame="help"\], \[data-frame="mods"\]\) \{\s*position: absolute;\s*inset: 50% auto auto 50%;/);
  assert.match(css, /\.viewport-modal\[data-frame="armor"\] \{ width: min\(calc\(20ch \+ 75vw\), calc\(100% - 16px\)\);/);
  assert.match(css, /\.viewport-modal\[data-frame="powers"\] \{ width: min\(calc\(40ch \+ 50vw\), calc\(100% - 16px\)\);/);
  assert.match(css, /\.viewport-modal\[data-frame="popup"\] \{\s*position: absolute; inset: auto; top: 50%; left: 50%;/);
});

// What: Construction tabs fit Digging and Mining inside #viewport-pane with a
// thin scrollbar, Message log and Keybindings stop overlapping the sidebar, and
// phones hide the desktop `} 키:` prefix. Why: #281, Pass 4/5/8 polish (#399).
// How: assert the style.css rules.
test('construction tabs, log/keybindings overlays, and mobile sidebar hint stay clean', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.viewport-modal:has\(> \.construction-tabs\) \{\s*position: absolute; inset: 0 auto 0 50%; transform: translateX\(-50%\);\s*width: min\(max\(80ch, 66\.7vw\), calc\(100% - 16px\)\);/);
  assert.match(css, /\.viewport-modal > \.construction-tabs \{\s*gap: 1ch; padding: 0 1ch; scrollbar-width: thin;/);
  assert.match(css, /\.overlay-log, \.overlay-help \{ right: var\(--sidebar-w\); \}/);
  assert.match(css, /\.overlay-log > \.log-card, \.overlay-help > \.help-card \{ max-width: calc\(100% - 16px\); \}/);
  assert.match(css, /#hint-layout \.bn-fg-lgreen \{ display: none; \}/);
});

// What: Spectator WATCH badge wraps the sidebar hint row cleanly instead of
// clipping "Press } to open sidebar options" mid-word, and submitted wait/list
// editors lock Escape/Enter with a waiting hint until the server responds.
// Why: #500 clipped the hint to "opti" at 1280x800, and #357 let Escape queue
// a map-mode Back that opened the main menu after a long wait.
// How: assert the CSS wrap rule and panels.js bindEditor waiting guard.
test('watch sidebar hint wraps and submitted editor consumes Escape with waiting hint', () => {
  const css = readFileSync(new URL('../style.css', import.meta.url), 'utf8');
  assert.match(css, /\.bn-hint-row:has\(\.badge-watch:not\(\[hidden\]\)\),\s*\.bn-hint-row:has\(#btn-mobile-pad:not\(\[hidden\]\)\)\s*\{\s*flex-wrap:\s*wrap;\s*\}/);
  assert.match(css, /\.bn-hint-row:has\(\.badge-watch:not\(\[hidden\]\)\)\s+\.bn-hint-links,\s*\.bn-hint-row:has\(#btn-mobile-pad:not\(\[hidden\]\)\)\s+\.bn-hint-links\s*\{\s*flex-basis:\s*100%;\s*\}/);
  const panels = readFileSync(new URL('../panels.js', import.meta.url), 'utf8');
  assert.match(panels, /if \(snapshot\.list\?\.id === 'wait' && submittedEdits\.get\(snapshot\) === edit\)\s*\{\s*if \(\['Escape', 'Enter'\]\.includes\(ev\.key\)/);
  assert.match(panels, /Waiting… please wait for response/);
  assert.match(panels, /대기 중… 응답을 기다립니다/);
  assert.match(panels, /input\.readOnly = waitLocked;/);
});

// What: R/Shift+R opens the restart confirmation while the scenario Victory
// panel is open (#494), instead of being dropped by the panel handler.
// Why: the sidebar advertises "R to restart" / "R 재시작" while Victory is open.
// How: call translateDomKey directly on a finished scenario Victory snapshot.
test('R triggers restart while scenario Victory panel is open', async () => {
  const { translateDomKey } = await import('../protocol.js');
  const victory = {
    overmap_mini: { kind: 'scenario' },
    hud: { finished: true },
    map: false,
    mode: 'panel',
    list: { id: 'victory', rows: [] },
  };
  for (const ev of [
    { key: 'R', code: 'KeyR', shiftKey: true },
    { key: 'r', code: 'KeyR', shiftKey: false },
  ]) {
    assert.deepEqual(translateDomKey(ev, victory, { keymap: 'bn' }), {
      kind: 'command',
      command: { cmd: 'restart' },
    });
  }
  const unfinished = { ...victory, hud: { finished: false } };
  assert.equal(
    translateDomKey({ key: 'R', code: 'KeyR', shiftKey: true }, unfinished, { keymap: 'bn' }),
    null,
  );
});

// Open both scopes of the BN manager. Tab must not change safe mode, and the
// Cat cell, Move and Test must target the selected physical rule, even in Korean.
test('safe mode switches scope, tests patterns and edits the category', t => {
  const node = withDocument(t);
  const root = node();
  const sent = [];
  const handlers = { keymap: 'bn', onBack() {}, onCommand: pick => sent.push(pick) };
  const pick = (action, row = 0) => ({ cmd: 'choose', panel: 'safe_mode', action, row });
  const action = (key, row) => ({ key, label: key, pick: pick(key, row) });
  const empty = {
    ...scenario, mode: 'panel',
    list: {
      id: 'safe_mode', title: 'Safe mode ON', switched: true,
      tabs: { labels: ['Global', 'Character'], active: 0 },
      actions: ['a', 't', 'f', 'l', 'o'].map(key => action(key, 0)),
      empty: 'Press ~ to add a default ruleset to get started.', rows: [],
    },
  };
  const render = (snapshot, role = 'player', lang = 'en') =>
    renderListModal(root, node(), snapshot, role, lang, handlers);
  render(empty);
  assert.deepEqual(root.all('frame-tab').map(tab => tab.textContent), ['Global', 'Character']);
  assert.match(root.textContent, /Tab-Switch Page/);
  assert.match(root.textContent, /Press ~ to add/);
  assert.deepEqual(root.all('rules-caption')[0].children.map(c => c.textContent), ['#', 'Rules', 'Attitude', 'Dist', 'B/W', 'Cat']);
  const hint = key => root.all('rules-hint').find(el => el.attributes['data-key'] === key);
  assert(hint('y').disabled);
  assert(hint('0').disabled);
  assert.equal(press(empty, 'T'), null);
  assert.deepEqual(press(empty, 'Tab').command, pick('l'));
  assert.deepEqual(press(empty, 'Tab', { shiftKey: true }).command, pick('o'));
  assert.notEqual(press(empty, 'Tab', { repeat: true })?.kind, 'command');
  root.all('frame-tab')[1].handlers.click();
  assert.deepEqual(sent.pop(), pick('l'));
  const row = { selected: true, enabled: true, id: 9, cells: ['1', 'z*', 'Hostile', '0', 'Blacklist', 'Hostile'],
    command: pick('.', 9) };
  const snapshot = { ...empty, list: { ...empty.list, rows: [row],
    actions: [...empty.list.actions, ...['.', 'b', 'm', 'h', 'z', '0', 'y'].map(key => action(key, row.id))] } };
  render(snapshot);
  for (const [key, action] of [['T', 'y'], ['t', 'y'], ['m', '0'], ['M', '0'], ['S', 't']]) {
    assert.deepEqual(press(snapshot, key).command, pick(action, action === 't' ? 0 : row.id));
    assert.notEqual(press(snapshot, key, { repeat: true })?.kind, 'command');
  }
  hint('y').handlers.click();
  hint('0').handlers.click();
  ruleColumnKey(root, snapshot.list, 'left');
  assert.deepEqual(ruleColumnKey(root, snapshot.list, 'edit'), pick('z', row.id));
  root.all('rules-row')[1].children[5].handlers.click({ stopPropagation() {} });
  assert.deepEqual(sent, [pick('y', row.id), pick('0', row.id), pick('z', row.id)]);
  render(snapshot, 'watch', 'ko');
  assert(root.textContent.includes('분류'));
  assert(root.all('rules-hint').every(button => button.disabled));
  assert(root.all('frame-tab').every(tab => tab.disabled));
  // The preview shares the panel id, but cannot run a rule or change tabs.
  const preview = { ...snapshot, list: { id: 'safe_mode', title: '1 monster matches: zombie',
    rows: [{ id: 1, selected: true, cells: ['1', 'zombie'] }], actions: [] } };
  render(preview);
  assert.equal(root.dataset.frame, '');
  assert.equal(root.all('frame-tab').length, 0);
  assert.notEqual(press(preview, 's')?.command?.key?.char, 't');
});

// The empty shelter needs BN's zero-power readout and all four header keys.
// Sort remains usable with no implants, and a watcher cannot change anything.
test('the bionics header keeps the empty power bank and its controls', t => {
  const root = withDocument(t)();
  const powers = { ...bionics, at: 0, rows: [], power: ['0J', '0kJ'] };
  const state = { ...scenario, mode: 'powers', powers, actions: [] };
  const actions = [];
  const handlers = { keymap: 'bn', onLocal: action => actions.push(action) };
  renderScreenModal(root, state, 'player', 'en', handlers);
  assert.match(root.textContent, /Bionic Power: 0J\/0kJ/);
  const header = root.all('power-key').slice(-4);
  assert.deepEqual(header.map(button => button.textContent.trim()), [
    '[S] Toggle fuel saving mode', '[H] Toggle sprite visibility', '[A] Toggle auto start mode', '[s] Sort: Power usage',
  ]);
  assert(header.slice(0, 3).every(button => button.disabled));
  assert(!header.at(-1).disabled);
  header.at(-1).handlers.click();
  assert.deepEqual(actions, ['power_s']);
  renderScreenModal(root, state, 'watch', 'ko', handlers);
  assert(root.all('power-key').every(button => button.disabled));
  assert.match(root.textContent, /생체공학 전력: 0J\/0kJ/);
  assert.match(root.textContent, /\[s\] 정렬: 전력 사용량/);
});

// Menu keys must never fire the CBM, even when a previous preference used a
// reserved letter. The threshold popup owns its letters, arrows and Escape.
test('fuel, sprite and auto-start use distinct commands and preserve the target', t => {
  const root = withDocument(t)();
  const keep = { saved: { Alarm: 'S', Ethanol_Burner: 'H' } };
  const state = { ...scenario, mode: 'powers', powers: bionics, actions: [] };
  const input = key => translateDomKey({ key }, state, { keymap: 'bn', powers: powerInput(root, state.powers, keep) });
  const send = key => powerKey(root, state.powers, input(key).action.slice(6), keep);
  const command = key => [{ cmd: 'key', key }];
  const sent = [];
  const handlers = { keymap: 'bn', powerLetters: keep, onLocal: action => sent.push(action) };
  const show = (role = 'player') => renderScreenModal(root, state, role, 'en', handlers);
  show();
  assert.equal(powerInput(root, bionics, keep).letters, 'ab');
  for (const key of 'SHA') {
    assert.deepEqual(send(key), command(key));
    assert.equal(press(state, key, { repeat: true }), null);
    const button = root.all('power-key').find(b => b.textContent.includes('[' + key + ']'));
    assert(!button.disabled);
    button.handlers.click();
  }
  assert.deepEqual(sent, ['power_S', 'power_H', 'power_A']);
  state.powers = { ...bionics, choosing_start: true };
  show();
  assert.match(root.textContent, /Choose Start Power Level Threshold.*No Power Left.*25 %.*50 %.*75 %.*99 %/);
  for (const key of 'otfsa') assert.deepEqual(send(key), command(key));
  assert.equal(send('ArrowUp'), null);
  assert.deepEqual(send('Enter'), command('a'));
  assert.deepEqual(send('Escape'), command('0'));
  assert.equal(send('H'), null);
  show('watch');
  assert(root.all('power-letter').every(button => button.disabled));
  assert(root.all('power-row').every(button => button.disabled));
  state.powers = { ...bionics, kind: 'mutations', rows: [row(0, 'Wings', true, 'a')] };
  show();
  assert.doesNotMatch(root.textContent, /Toggle fuel|Toggle sprite|Toggle auto|Sort:/);
  assert.equal(input('S').command.key.char, 's');
});

// The same sort changes the visual list and arrow navigation. No menu choice
// should issue an activation or select a different server row by accident.
test('bionic sorting keeps server row numbers under all four modes', t => {
  const root = withDocument(t)();
  const keep = { saved: { Alarm: 'b', Burner: 'c', Lamp: 'a' }, sort: 'p', sortBy: key => { keep.sort = key; } };
  const powers = {
    ...bionics, at: 0, rows: [
      { ...row(0, 'Alarm', true), sort_power: 2000 },
      { ...row(1, 'Lamp', true), sort_power: 10 },
      { ...row(2, 'Burner', true), sort_power: -500 },
    ],
  };
  const state = { ...scenario, mode: 'powers', powers, actions: [
    { key: 'v', label: 'Traits' }, { key: 'd', label: 'Doses' }, { key: 's', label: 'Spells' },
  ] };
  const key = action => powerKey(root, powers, action, keep);
  const show = () => renderScreenModal(root, state, 'player', 'en', { keymap: 'bn', powerLetters: keep, onLocal: a => key(a.slice(6)) });
  const order = () => root.all('power-row').map(button => button.textContent.slice(2));
  for (const [mode, label, names, step] of [
    ['p', 'Power usage', ['Burner', 'Lamp', 'Alarm'], 2],
    ['n', 'Name', ['Alarm', 'Burner', 'Lamp'], 2],
    ['i', 'Manual (shortcut)', ['Lamp', 'Alarm', 'Burner'], 2],
    ['o', 'None', ['Alarm', 'Lamp', 'Burner'], 1],
  ]) {
    assert.equal(key('s'), null);
    assert.equal(powerInput(root, powers, keep).prompt, true);
    show();
    root.all('power-letter').find(button => button.textContent.startsWith('[' + mode + ']')).handlers.click();
    assert.equal(powerInput(root, powers, keep).prompt, false);
    show();
    assert.deepEqual(order(), names);
    assert(root.textContent.includes('[s] Sort: ' + label));
    assert.doesNotMatch(root.textContent, /Traits|Doses|Spells/);
    assert.deepEqual(key('down'), [{ cmd: 'scroll', rows: step }]);
    assert.deepEqual(key('c'), [{ cmd: 'scroll', rows: 2 }, { cmd: 'key', key: '.' }]);
    assert.equal(sanitizePreferences({ bionic_sort: mode }).bionic_sort, mode);
  }
  assert.equal(sanitizePreferences({ bionic_sort: 'z' }).bionic_sort, undefined);
  key('s');
  key('cancel');
  assert.equal(keep.sort, 'o');
  key('s');
  key('down');
  key('confirm');
  assert.equal(keep.sort, 'p');
});
