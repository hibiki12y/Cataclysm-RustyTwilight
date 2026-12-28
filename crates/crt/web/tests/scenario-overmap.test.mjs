import assert from 'node:assert/strict';
import test from 'node:test';

import { openMapNote, renderScreenModal, renderSidebar } from '../panels.js';
import { overmapSelection, translateDomKey } from '../protocol.js';

function documentFor(t) {
  const create = (tag = '') => ({
    children: [], attributes: {}, handlers: {}, content: '', tagName: tag.toUpperCase(), value: '',
    get textContent() { return this.content; },
    set textContent(value) { this.content = value; this.children = []; },
    focus() { globalThis.document.activeElement = this; },
    showModal() { this.open = true; },
    close() { this.open = false; },
    remove() { this.parent.children = this.parent.children.filter(child => child !== this); },
    get childElementCount() { return this.children.length; },
    appendChild(child) { this.children.push(child); child.parent = this; },
    setAttribute(key, value) { this.attributes[key] = value; },
    addEventListener(type, fn) { this.handlers[type] = fn; },
    querySelector() { return null; },
  });
  const old = globalThis.document;
  globalThis.document = { createElement: create, createDocumentFragment: create };
  t.after(() => {
    if (old === undefined) delete globalThis.document;
    else globalThis.document = old;
  });
  return create;
}

const text = node => node.textContent + node.children.map(text).join('');
const find = (node, cls) => node.className?.split(' ').includes(cls) ? node :
  node.children.map(child => find(child, cls)).find(Boolean);

function pannedMap() {
  const grid = Array.from({ length: 29 }, () => ({ line: [{ text: '#'.repeat(63), fg: 8 }] }));
  // A bridge in the first column can be marked like a selected TUI list row.
  grid[0] = {
    selected: true,
    line: [
      { text: '>' + '#'.repeat(62), fg: 15 }, { text: '   ' },
      { text: '>', fg: 15 }, { text: ' bridge' },
    ],
  };
  grid[14] = { line: [
    { text: '#'.repeat(31), fg: 8 }, { text: '#', fg: 15, bg: 4 },
    { text: '#'.repeat(31), fg: 8 },
  ] };
  return {
    mode: 'overmap', overmap_mini: { kind: 'scenario', width: 9, height: 9 },
    hud: { place: { label: 'shelter', zone: 'bn/start', x: -11, y: -4, z: 0 } },
    screen: {
      title: [{ text: ' CATACLYSM  RUSTY TWILIGHT' }], notice: [{ text: 'Real notice' }],
      body: [
        { line: [{ text: 'OVERMAP  (-16,-4) Z-1  ×5  Unexplored', fg: 221 }] },
        ...grid, { line: [{ text: 'm / Esc close  Arrows pan  0 center  f fast  < > floor' }] },
      ],
    },
  };
}

test('BN overmap keys pan, change floors or close without triggering gameplay', () => {
  const snapshot = pannedMap();
  const input = (key, code) => translateDomKey({ key, code }, snapshot, { keymap: 'bn' });
  const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
  for (const key of 'hjklyubn123467890f<>mM.zZ') {
    assert.deepEqual(input(key), press({ char: key }), key);
  }
  for (const dir of ['Up', 'Down', 'Left', 'Right']) {
    assert.deepEqual(input('Arrow' + dir), press(dir.toLowerCase()));
  }
  assert.deepEqual(input('PageUp'), press({ char: '<' }));
  assert.deepEqual(input('PageDown'), press({ char: '>' }));
  assert.deepEqual(input('PageDown', 'Numpad3'), press({ char: '3' }));
  assert.deepEqual(input('Insert', 'Numpad0'), press({ char: '0' }));
  for (const key of ['Escape', 'q', 'Q', ' ']) assert.deepEqual(input(key), press('esc'));
  for (const key of ['g', 'G', 'r', 'p', '5', 'H', 'J', 'K', 'L']) assert.equal(input(key), null);
});

test('the web overmap keeps the cursor, notice, legend and survivor position separate', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  renderScreenModal(modal, pannedMap(), 'player', 'en', { onCommand: cmd => sent.push(cmd) });
  const grid = find(modal, 'om-wide');
  assert.equal(grid.children.length, 29);
  assert(grid.children.every(row => Array.from(text(row)).length === 63));
  assert.equal(text(find(grid.children[14], 'xt-bg-4')), '#');
  assert.match(text(find(modal, 'modal-title')), /\(-16,-4\) Z-1  ×5  Unexplored/);
  assert.doesNotMatch(text(grid), /notice|bridge|shelter/);
  const legend = find(modal, 'overmap-legend');
  assert.match(text(legend), /@ shelterX:-11 Y:-4 Z:0/);
  assert.match(text(legend), /Real notice/);
  assert.match(text(legend), /bridge/);
  assert.doesNotMatch(text(legend), /bn\/start|valley|exits/i);
  const pad = find(legend, 'om-controls');
  for (const button of pad.children) {
    assert(button.attributes['aria-label']);
    button.handlers.click();
  }
  assert.deepEqual(sent, Array.from('789406123<f>Z.z', key => ({ cmd: 'key', key })));
  assert.equal(text(modal).match(/m \/ Esc/g)?.length, 1);

  const spectator = el();
  renderScreenModal(spectator, pannedMap(), 'watch', 'ko', {});
  assert.equal(find(spectator, 'om-controls'), undefined);
  assert.equal(find(spectator, 'om-wide').children.length, 29);
});

// A clipped chart may start outside the browser window. Even at fractional
// pixel sizes, each edge of the displayed chart belongs to one tile only.
test('overmap selections use the full grid and keep the inspected floor at every scale', () => {
  for (const size of [[15, 7], [31, 15], [63, 29], [127, 59], [255, 119]]) {
    const [cols, rows] = size;
    const bounds = { left: 160 - cols * 3.125, top: 120 - rows * 5.25, width: cols * 6.25, height: rows * 10.5 };
    const center = [-16, -4, -1];
    const select = (x, y) => overmapSelection(center, size, bounds, x, y);
    assert.equal(select(160, 120), null);
    assert.deepEqual(select(160 + 6.25, 120 - 10.5), {
      cmd: 'map_note', at: [-15, -5, -1], action: { op: 'inspect', center, size },
    });
    const { left, top, width, height } = bounds;
    assert.deepEqual(select(left, top).at, [-16 - (cols >> 1), -4 - (rows >> 1), -1]);
    assert.deepEqual(select(left + width - 0.1, top + height - 0.1).at,
      [-16 + (cols >> 1), -4 + (rows >> 1), -1]);
    for (const [x, y] of [[left - 0.1, top], [left, top - 0.1], [left + width, top], [left, top + height]]) {
      assert.equal(select(x, y), null);
    }
    assert.equal(overmapSelection([2147483647, 0, 0], size, bounds, 166.25, 120), null);
  }
});

// The map and note dialog share a cursor. A stale click after redraw,
// a role change or a switch to the note editor must not move it.
test('only the current player chart accepts primary clicks, including after resize', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  snapshot.map_notes = { center: [-16, -4, -1], entries: [], limit: 2048 };
  const sent = [];
  const render = role => renderScreenModal(modal, snapshot, role, 'ko', {
    keymap: 'bn', onCommand: cmd => sent.push(cmd),
  });
  const click = (chart, button = 0) => chart.handlers.click({ button, clientX: 170, clientY: 140 });
  render('player');
  const first = find(modal, 'om-viewport');
  const grid = find(first, 'screen-pre');
  let bounds = { left: -155, top: -5, width: 630, height: 290 };
  grid.getBoundingClientRect = () => bounds;
  assert.match(first.attributes['aria-label'], /위치 확인/);
  click(first, 2);
  assert.deepEqual(sent, []);
  click(first);
  assert.deepEqual(sent.pop().at, [-15, -4, -1]);
  bounds = { ...bounds, left: -175, top: 5 };
  click(first);
  assert.deepEqual(sent.pop().at, [-13, -5, -1]);
  render('player');
  click(first);
  const current = find(modal, 'om-viewport');
  find(current, 'screen-pre').getBoundingClientRect = () => bounds;
  openMapNote(modal, 'N');
  click(current);
  render('watch');
  click(current);
  assert.equal(find(modal, 'om-viewport').handlers.click, undefined);
  assert.deepEqual(sent, []);
});

test('unrecognized overmap rows keep the original screen and its actions', t => {
  const el = documentFor(t);
  for (const change of [
    row => { row.line[0].text = 'short'; },
    row => { row.line[0].fg = 256; },
    row => { row.pick = { cmd: 'key', key: 'm' }; },
  ]) {
    const snapshot = pannedMap();
    change(snapshot.screen.body[2]);
    const modal = el();
    renderScreenModal(modal, snapshot, 'player', 'en', {});
    assert.equal(find(modal, 'om-wide'), undefined);
    assert.equal(find(modal, 'om-controls'), undefined);
    assert.match(text(find(modal, 'screen-pre')), /Arrows pan/);
  }
});

test('the nine by nine minimap retains the survivor, mission and fog without hidden tooltips', t => {
  const el = documentFor(t);
  const bnOvermap = el();
  const tiles = Array.from({ length: 81 }, () => ({ mapped: true, glyph: 'F', fg: 2, label: 'forest' }));
  tiles[0] = { mapped: false, glyph: 'H', label: 'hidden house' };
  tiles[19] = { mapped: true, target: true, glyph: '*', label: 'mission' };
  tiles[40] = { mapped: true, here: true, glyph: '@', label: 'shelter' };
  const snapshot = { hud: {}, overmap_mini: { kind: 'scenario', width: 9, height: 9, tiles } };
  renderSidebar({ bnOvermap }, { snapshot, prefs: { language: 'ko' } });
  assert.equal(bnOvermap.className, 'bn-overmap om-cols-9');
  assert.equal(bnOvermap.children.length, 81);
  assert.equal(bnOvermap.children[0].textContent, '#');
  assert.equal(bnOvermap.children[0].title, undefined);
  assert.match(bnOvermap.children[19].className, /om-target/);
  assert.match(bnOvermap.children[40].className, /om-here/);
  assert.equal(bnOvermap.children[40].title, 'shelter');
  assert.equal(bnOvermap.children[80].title, 'forest');
});

// Use the real chart rendering path. A map note belongs to exactly one
// inspection floor and must disappear entirely for a spectator.
test('map notes are private, floor-specific and have separate overmap shortcuts', t => {
  const el = documentFor(t);
  const modal = el();
  const snapshot = pannedMap();
  snapshot.map_notes = {
    center: [-16, -4, -1], limit: 2048,
    entries: [
      { coord: { x: -16, y: -4 }, z: -1, symbol: '!', text: '!: 응급 처치' },
      { coord: { x: -15, y: -4 }, symbol: 'X', text: 'visible only on the surface' },
    ],
  };
  const input = key => translateDomKey({ key }, snapshot, { keymap: 'bn' });
  for (const key of 'NLDG') assert.deepEqual(input(key), { kind: 'local', action: 'note_' + key });
  assert.equal(input('H'), null);
  const sent = [];
  const handlers = { onCommand: cmd => sent.push(cmd) };
  renderScreenModal(modal, snapshot, 'player', 'ko', handlers);
  assert.equal(text(find(modal, 'om-wide').children[14]).slice(31, 33), '!#');
  assert.equal(text(find(modal, 'om-note-current')), '!: 응급 처치');
  openMapNote(modal, 'G');
  assert.equal(text(find(modal, 'om-wide').children[14]).slice(31, 33), '##');
  assert.equal(find(modal, 'om-note-current'), undefined);
  openMapNote(modal, 'G');
  renderScreenModal(modal, snapshot, 'watch', 'ko', handlers);
  assert.equal(find(modal, 'om-note-tools'), undefined);
  assert.doesNotMatch(text(modal), /응급 처치|surface/);
  openMapNote(modal, 'N');
  assert.equal(find(modal, 'om-note-dialog'), undefined);
  assert.deepEqual(sent, []);
});

// Keep a Korean draft during a refresh, delete only on explicit confirmation,
// and select the saved coordinates from the filtered multi-floor list.
test('new, edited and deleted notes carry their original cursor and prior text', t => {
  const el = documentFor(t);
  const modal = el();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  snapshot.map_notes = { center, entries: [], limit: 12 };
  const sent = [];
  const render = () => renderScreenModal(modal, snapshot, 'player', 'ko', { onCommand: cmd => sent.push(cmd) });
  const key = (key, target, isComposing = false) => find(modal, 'om-note-dialog').handlers.keydown({
    key, target, isComposing, preventDefault() {}, stopPropagation() {},
  });
  render();
  openMapNote(modal, 'N');
  const input = find(modal, 'om-note-text');
  input.value = '한글로긴메모';
  input.handlers.input();
  key('Enter', input);
  assert.deepEqual(sent, []);
  input.value = '지하';
  input.handlers.input();
  key('Enter', input, true);
  render();
  assert.equal(find(modal, 'om-note-text'), input);
  assert.deepEqual(sent, []);
  key('Enter', input);
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: center, action: { op: 'set', previous: null, text: '지하' } });
  snapshot.map_notes.entries = [
    { coord: { x: -16, y: -4 }, z: -1, symbol: 'N', text: '지하' },
    { coord: { x: -16, y: -4 }, symbol: 'N', text: '지상' },
  ];
  render();
  openMapNote(modal, 'N');
  const edit = find(modal, 'om-note-text');
  assert.equal(edit.value, '지하');
  edit.value = '창고';
  edit.handlers.input();
  key('Enter', edit);
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: center, action: { op: 'set', previous: '지하', text: '창고' } });
  openMapNote(modal, 'D');
  key('n');
  assert.deepEqual(sent, []);
  openMapNote(modal, 'D');
  key('Y');
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: center, action: { op: 'remove', previous: '지하' } });
  openMapNote(modal, 'L');
  const filter = find(modal, 'om-note-search');
  filter.value = '지상';
  filter.handlers.input();
  key('Enter', filter);
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: [-16, -4, 0], action: { op: 'locate' } });
});

function noteSession(t, entries, lang = 'en') {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const sheet = { center: [-16, -4, -1], player: [-11, -4, 0], entries, limit: 2048 };
  const sent = [];
  const redraw = (role = 'player') => renderScreenModal(modal, snapshot, role, lang, {
    keymap: 'bn', onCommand: cmd => sent.push(cmd),
  });
  const render = (role = 'player') => {
    snapshot.map_notes = { ...sheet };
    redraw(role);
  };
  const get = cls => find(modal, cls);
  const key = (key, target, extra) => get('om-note-dialog').handlers.keydown({
    key, target, preventDefault() {}, stopPropagation() {}, ...extra,
  });
  const click = label => get('om-note-actions').children.find(b => text(b) === label).handlers.click();
  render();
  return { sheet, sent, render, redraw, get, key, click, open: key => openMapNote(modal, key) };
}

// Edit a real raw BN note from both controls and the text field. Its custom
// label and sprite must survive, while the chart keeps its one-cell cursor.
test('BN symbols, colors and labels stay in sync without rewriting the note body', t => {
  const original = 'SPRITE:toolbox;R;!: LABEL:약국;남쪽 선반';
  const note = {
    coord: { x: -16, y: -4 }, z: -1, symbol: '!', text: original,
    color: 'red', display: 'LABEL:약국;남쪽 선반', sprite: 'toolbox', label: '약국',
  };
  const { open, key, sent, get } = noteSession(t, [note], 'ko');
  const cursor = find(get('om-wide'), 'xt-bg-4');
  assert.equal(text(cursor), '!');
  assert.match(cursor.className, /xt-fg-1\b/);
  assert.equal(text(get('om-note-current')), '[!] 약국 · 남쪽 선반');
  open('N');
  const input = get('om-note-text');
  const color = get('om-note-color');
  const symbol = get('om-note-symbol');
  assert.equal(input.value, original);
  assert.equal(color.value, 'R');
  assert.equal(symbol.value, '!');
  assert.equal(color.children.length, 15);
  assert.match(text(color), /밝은 빨강/);
  color.value = 'r';
  color.handlers.change();
  assert.equal(input.value, 'SPRITE:toolbox;r;!: LABEL:약국;남쪽 선반');
  assert.equal(text(find(get('om-note-preview'), 'xt-fg-9')), '[!] ');
  symbol.value = '약';
  symbol.handlers.input();
  key('Enter', symbol);
  assert.deepEqual(sent, []);
  symbol.value = '$';
  symbol.handlers.input();
  assert.equal(text(get('om-note-preview')), '[$] 약국 · 남쪽 선반');
  key('Enter', input);
  assert.deepEqual(sent.pop(), {
    cmd: 'map_note', at: [-16, -4, -1],
    action: { op: 'set', previous: original, text: 'SPRITE:toolbox;r;$: LABEL:약국;남쪽 선반' },
  });
  open('N');
  const raw = get('om-note-text');
  raw.value = '*:br;식량';
  raw.handlers.input();
  assert.equal(get('om-note-symbol').value, '*');
  assert.equal(get('om-note-color').value, 'br');
  assert.equal(text(get('om-note-preview')), '[*] 식량');
  raw.value = '약: 3개';
  raw.handlers.input();
  assert.equal(text(get('om-note-preview')), '[N] 약: 3개');
  raw.value = 'SPRITE:toolbox; 약국';
  raw.handlers.input();
  assert.equal(text(get('om-note-preview')), '[N] 약국');
});

// A remote entry is an abbreviated title. Locate it before requesting a
// change, and use the full text from the returned floor as the stale guard.
test('map notes sort by name, distance and symbol and edit the selected floor', t => {
  const remote = {
    coord: { x: -11, y: -4 }, symbol: 'Z', text: 'Z:Depot…', display: 'Depot…', color: 'yellow',
  };
  const here = { coord: { x: -16, y: -4 }, z: -1, symbol: '!', text: '!:Alert', display: 'Alert' };
  const other = { coord: { x: -14, y: -4 }, symbol: '#', text: '#:Water', display: 'Water' };
  const { open, key, sheet, render, redraw, sent, get, click } = noteSession(t, [other, remote, here]);
  const rows = () => get('om-note-list').children;
  const symbols = () => rows().map(row => text(row)[1]).join('');
  open('L');
  assert.equal(symbols(), '!Z#');
  key('S');
  assert.equal(symbols(), 'Z#!');
  assert.equal(rows()[2].attributes['aria-current'], 'true');
  key('S');
  assert.equal(symbols(), '!#Z');
  rows()[2].handlers.click();
  click('E Edit');
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: [-11, -4, 0], action: { op: 'locate' } });
  // The tileset can finish loading before the WebSocket reply arrives.
  redraw();
  assert.equal(get('om-note-text'), undefined);
  const full = 'Z:Depot ' + 'x'.repeat(100);
  sheet.center = [-11, -4, 0];
  sheet.entries = [other, { ...remote, text: full, display: full.slice(2) }, here];
  render();
  const edit = get('om-note-text');
  assert.equal(edit.value, full);
  edit.value = 'Edited depot';
  edit.handlers.input();
  key('Enter', edit);
  assert.deepEqual(sent.pop(), {
    cmd: 'map_note', at: sheet.center, action: { op: 'set', previous: full, text: 'Edited depot' },
  });
  sheet.entries = [other, { ...remote, text: 'Edited depot', display: 'Edited depot', symbol: 'N' }, here];
  render();
  assert.equal(symbols(), '!#N');
  assert.equal(rows()[2].attributes['aria-current'], 'true');
  const input = get('om-note-search');
  input.value = 'no such note';
  input.handlers.input();
  for (const k of ['E', 'D', 'M', 'Enter']) key(k, input);
  assert.equal(text(get('om-note-list')), 'No notes.');
  assert.deepEqual(sent, []);
});

// Radius zero is a real mark. Check maximum, invalid and cleared values and
// ensure a Korean physical key inside the list never bypasses confirmation.
test('danger radius validates input, survives refresh and clears separately from deletion', t => {
  const note = { coord: { x: -16, y: -4 }, z: -1, symbol: 'N', text: '교차로', display: '교차로' };
  const { open, key, sheet, render, sent, get, click } = noteSession(t, [note], 'ko');
  const danger = (previous_radius, radius) => ({
    cmd: 'map_note', at: sheet.center, action: { op: 'danger', previous: '교차로', previous_radius, radius },
  });
  open('L');
  key('Process', get('om-note-dialog'), { isComposing: true, code: 'KeyM', shiftKey: true });
  const input = get('om-note-radius');
  assert.equal(input.value, '0');
  for (const bad of ['-1', '21', '0.1', '1e1', '']) {
    input.value = bad;
    input.handlers.input();
    key('Enter', input);
  }
  assert.deepEqual(sent, []);
  input.value = '0';
  input.handlers.input();
  key('Enter', input, { isComposing: true });
  render();
  assert.equal(get('om-note-radius'), input);
  key('Enter', input);
  assert.deepEqual(sent.pop(), danger(null, 0));
  sheet.entries = [{ ...note, danger_radius: 0, dangerous: true }];
  render();
  assert.match(text(get('om-note-list')), /반경 0칸/);
  click('M 위험 구역');
  const radius = get('om-note-radius');
  radius.value = '20';
  radius.handlers.input();
  click('Enter 표시');
  assert.deepEqual(sent.pop(), danger(0, 20));
  sheet.entries = [{ ...note, danger_radius: 20, dangerous: true }];
  render();
  key('D');
  key('Y', null, { repeat: true });
  assert.deepEqual(sent, []);
  key('n');
  key('M');
  click('위험 표시 해제');
  assert.deepEqual(sent.pop(), danger(20, null));
  sheet.entries = [{ ...note, dangerous: true }];
  render();
  assert.match(text(get('om-note-list')), /위험 구역 안/);
  key('M');
  assert.doesNotMatch(text(get('om-note-dialog')), /위험 표시 해제/);
  key('Escape');
  key('Escape');
  sheet.entries = [{ ...note, danger_radius: 0, dangerous: true }];
  render();
  open('D');
  key('Y');
  assert.deepEqual(sent.pop(), {
    cmd: 'map_note', at: sheet.center, action: { op: 'remove', previous: '교차로', previous_radius: 0 },
  });
});

// A pending cross-floor dialog belongs to one player and cursor. A mismatched
// location or role downgrade must discard it without saving.
test('private danger warnings and pending note controls never reach a watcher', t => {
  const note = { coord: { x: -11, y: -4 }, symbol: '!', text: 'private', danger_radius: 20 };
  const { open, key, sheet, render, sent, get } = noteSession(t, [note]);
  sheet.dangerous = true;
  render();
  assert.match(text(get('om-note-warning')), /Dangerous area/);
  open('G');
  assert.equal(get('om-note-warning'), undefined);
  open('G');
  open('L');
  key('M');
  sheet.center = [-12, -4, 0];
  render();
  assert.equal(get('om-note-dialog'), undefined);
  open('L');
  key('M');
  sheet.center = [-11, -4, 0];
  render('watch');
  for (const cls of ['om-note-tools', 'om-note-dialog', 'om-note-warning']) assert.equal(get(cls), undefined);
  assert.doesNotMatch(text(get('om-wide')), /[!]/);
  render();
  assert.equal(get('om-note-dialog'), undefined);
  open('L');
  key('M');
  const stale = get('om-note-dialog');
  render('watch');
  stale.handlers.keydown({ key: 'Enter', stopPropagation() {} });
  assert.deepEqual(sent.map(cmd => cmd.action.op), ['locate', 'locate']);
});
