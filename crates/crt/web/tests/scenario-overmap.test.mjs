import assert from 'node:assert/strict';
import test from 'node:test';

import { openMapNote, renderScreenModal, renderSidebar } from '../panels.js';
import { translateDomKey } from '../protocol.js';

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
