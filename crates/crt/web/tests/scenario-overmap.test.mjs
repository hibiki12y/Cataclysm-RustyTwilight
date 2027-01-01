import assert from 'node:assert/strict';
import test from 'node:test';

import { openMapNote, renderScreenModal, renderSidebar } from '../panels.js';
import { KeyRepeatGuard, overmapSelection, resolveWatcherKeyAction, translateDomKey } from '../protocol.js';

function documentFor(t) {
  const create = (tag = '') => ({
    children: [], attributes: {}, dataset: {}, handlers: {}, content: '', tagName: tag.toUpperCase(), value: '',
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
    scrollTop: 0,
    scrollIntoView(options) { this.scrolled = options; },
    querySelector(selector) {
      return ['.overmap-legend', '.om-waypoint', '.om-travel-status'].includes(selector)
        ? find(this, selector.slice(1)) ?? null : null;
    },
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

/// The switches of BN reach the server only if it knows them, blinking stays
/// in the browser, and the text map shows a city name and hides the overlays.
/// Wide letters take two squares, so the rows must keep their width.
test('the overmap switches reach the server and the text map follows them', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const input = key => translateDomKey({ key }, snapshot, { keymap: 'bn' });
  for (const key of 'BOACT') assert.equal(input(key), null, key);
  const at = dx => [-16 + dx, -4, -1];
  snapshot.map_notes = {
    center: at(0), player: at(-4), explored: [], path: [at(1)], mark_cells: [{ at: at(1), known: true }],
    entries: [{ coord: { x: at(2)[0], y: -4 }, z: -1, text: 'N:private', symbol: 'N' }],
  };
  snapshot.chart_tiles = { center: at(0), size: [63, 29], view: {}, cities: [[[-26, -4], '서울'], [[-16, -4], '부산']] };
  for (const key of 'OACTHw') {
    assert.deepEqual(input(key), { kind: 'command', command: { cmd: 'press', key: { char: key } } });
  }
  assert.deepEqual(input('B'), { kind: 'local', action: 'note_B' });
  const row = () => text(find(modal, 'om-wide').children[14]);
  const render = () => renderScreenModal(modal, snapshot, 'player', 'ko', { keymap: 'bn' });
  render();
  // The name under the cursor is left out.
  assert.equal(row(), '#'.repeat(19) + '서울' + '#'.repeat(9) + '!N' + '#'.repeat(29));
  snapshot.chart_tiles = {
    ...snapshot.chart_tiles,
    view: {},
    hordes: [{ at: at(3), size: 4 }, { at: at(4), size: 8 }],
  };
  snapshot.map_notes.mark_cells.push({ at: at(3), known: true }, { at: at(4), known: true });
  render();
  assert.equal(row().slice(32, 34), 'zZ');
  snapshot.chart_tiles = { ...snapshot.chart_tiles, view: { no_hordes: true } };
  render();
  assert.equal(row().slice(32, 34), '##');
  snapshot.chart_tiles = {
    ...snapshot.chart_tiles,
    weather: { id: 'rain', glyph: 'o', fg: 14, bg: 4, origin: [at(0)[0], -4], range: 2 },
  };
  // Underground (z = -1) hides weather overlay just like BN.
  render();
  assert.equal(row().slice(27, 32), '###!N');
  snapshot.chart_tiles = { ...snapshot.chart_tiles, center: [at(0)[0], -4, 0] };
  snapshot.map_notes = { ...snapshot.map_notes, center: [at(0)[0], -4, 0] };
  render();
  assert.equal(row().slice(27, 32), 'ooooo');
  snapshot.chart_tiles = { ...snapshot.chart_tiles, center: at(0), view: { bare: true }, cities: [], weather: undefined, hordes: [] };
  snapshot.map_notes = { ...snapshot.map_notes, center: at(0) };
  render();
  assert.equal(row(), '#'.repeat(63));
});

/// A raw press on the scenario map would run the terminal's mark shortcut.
/// CRT hides these controls and still uses P to save the current game.
test('CRT overmap keys save without changing private BN marks', () => {
  const map = pannedMap();
  const sheet = { center: [-16, -4, -1], explored: [], path: [], entries: [] };
  const input = (key, state = {}, event = {}) => translateDomKey(
    { key, ...event }, { ...map, map_notes: sheet, ...state }, { keymap: 'crt' },
  );
  const press = char => ({ kind: 'command', command: { cmd: 'press', key: { char } } });
  for (const map_notes of [sheet, null]) {
    assert.deepEqual(input('P', { map_notes }), { kind: 'command', command: { cmd: 'save' } });
    for (const key of 'Ec') assert.equal(input(key, { map_notes }), null);
  }
  for (const key of 'EPc') {
    assert.deepEqual(input(key, { editing: true }), press(key));
    assert.deepEqual(input(key, { status: { slots: { selected: 0 } } }), press(key));
    assert.deepEqual(input(key, { mode: 'move', map: true }), press(key));
    assert.deepEqual(input(key, { overmap_mini: { kind: 'valley' } }), press(key));
    assert.equal(input(key, {}, { ctrlKey: true }), null);
    assert.equal(resolveWatcherKeyAction({ key }, map, 'crt'), key === 'P' ? 'toggle_log' : null);
  }
  for (const key of 'p6mzZ') assert.deepEqual(input(key), press(key));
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

/// The sidebar shows the middle five by five tiles, as BN does.
test('the minimap retains the survivor, mission and fog without hidden tooltips', t => {
  const el = documentFor(t);
  const bnOvermap = el();
  const tiles = Array.from({ length: 81 }, () => ({ mapped: true, glyph: 'F', fg: 2, label: 'forest' }));
  const at = (x, y) => (y + 2) * 9 + x + 2;
  tiles[at(0, 0)] = { mapped: false, glyph: 'H', label: 'hidden house' };
  for (const [index, glyph] of [...'*^vH'].entries()) {
    tiles[at(index + 1, 0)] = { mapped: false, target: true, glyph, label: 'hidden house' };
  }
  tiles[at(0, 1)] = { mapped: true, target: true, glyph: '*', label: 'mission' };
  tiles[40] = { mapped: true, here: true, glyph: '@', label: 'shelter' };
  const snapshot = { hud: {}, overmap_mini: { kind: 'scenario', width: 9, height: 9, tiles } };
  renderSidebar({ bnOvermap }, { snapshot, prefs: { language: 'ko' } });
  assert.equal(bnOvermap.className, 'bn-overmap om-cols-5');
  assert.equal(bnOvermap.children.length, 25);
  assert.equal(bnOvermap.children[0].textContent, ' ');
  assert.equal(bnOvermap.children[0].title, undefined);
  assert.equal(bnOvermap.children.slice(1, 5).map(node => node.textContent).join(''), '*^v ');
  for (const tile of bnOvermap.children.slice(1, 5)) assert.equal(tile.title, undefined);
  assert.match(bnOvermap.children[5].className, /om-target/);
  assert.match(bnOvermap.children[12].className, /om-here/);
  assert.equal(bnOvermap.children[12].title, 'shelter');
  assert.equal(bnOvermap.children[24].title, 'forest');
  for (const glyph of ['^', 'v']) {
    tiles[40] = { here: true, target: true, glyph, label: 'shelter' };
    renderSidebar({ bnOvermap }, { snapshot, prefs: { language: 'ko' } });
    const center = bnOvermap.children[12];
    assert.equal(center.textContent, glyph);
    assert.match(center.className, /om-here/);
    assert.match(center.className, /om-target/);
    assert.equal(center.title, 'shelter');
  }
});

/// Overlay marks on a real chart row without changing its width or the
/// server's original colors. G only hides notes, and spectators see none.
test('explored terrain, paths and notes respect fog, actors, missions and floors', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const at = (dx, z = -1) => [-16 + dx, -4, z];
  snapshot.screen.body[15].line = [
    { text: '#'.repeat(27), fg: 8 }, { text: '@', fg: 221 }, { text: '*', fg: 1 },
    { text: '#', fg: 8 }, { text: 'F', fg: 2 }, { text: 'H', fg: 15, bg: 4 },
    { text: 'F', fg: 2 }, { text: '#'.repeat(30), fg: 8 },
  ];
  const sheet = snapshot.map_notes = {
    center: at(0), player: at(-4), explored: [at(-1), at(0)], path: [at(-4), at(-3), at(-2), at(0), at(1, 0), at(99)],
    mark_cells: [-4, -3, -2, -1, 0].map(dx => ({ at: at(dx), known: dx !== -2, target: dx === -3 })),
    entries: [-4, -3, 0].map(dx => ({ coord: { x: at(dx)[0], y: -4 }, z: -1, text: 'N:private', symbol: 'N' })),
    waypoint: at(3, 1),
  };
  const render = role => renderScreenModal(modal, snapshot, role, 'en', { keymap: 'bn' });
  const row = () => find(modal, 'om-wide').children[14];
  const center = () => find(row(), 'xt-bg-4');
  render('player');
  assert.equal(text(row()).length, 63);
  assert.equal(text(row()).slice(27, 34), '@*#FNF#');
  assert.equal(text(center()), 'N');
  assert.match(text(find(modal, 'om-waypoint')), /\(-13, -4\) Z\+1 · 7 tiles →/);
  openMapNote(modal, 'G');
  assert.equal(text(row()).slice(27, 34), '@*#F!F#');
  assert.match(center().className, /xt-fg-12/);
  assert(find(modal, 'om-waypoint'));
  sheet.path = [];
  render('player');
  assert.equal(text(center()), 'H');
  assert.match(center().className, /xt-fg-8\b/);
  render('watch');
  assert.equal(text(row()).slice(27, 34), '@*#FHF#');
  assert.match(center().className, /xt-fg-15/);
  assert.equal(find(modal, 'om-mark'), undefined);
  assert.doesNotMatch(text(modal), /private|Waypoint/);
});

/// The same glyph and palette can describe ordinary terrain, a protected
/// target or fog. Move the cursor across them and trust only marked cells.
test('overmap overlays use server visibility even when terrain looks like a special marker', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const at = dx => [-16 + dx, -4, -1];
  const line = snapshot.screen.body[15].line = [
    { text: '#'.repeat(28), fg: 8 }, { text: '@@', fg: 221 }, { text: '#', fg: 8 },
    { text: '#', fg: 15, bg: 4 }, { text: '**', fg: 1 }, { text: '#'.repeat(29), fg: 8 },
  ];
  const sheet = snapshot.map_notes = {
    center: at(0), player: at(-3), explored: [], path: [-3, -2, -1, 0, 1, 2, 3].map(at),
    mark_cells: [-3, -2, -1, 0, 1, 2, 3].map(dx => ({
      at: at(dx), known: dx !== -1 && dx !== 3, target: dx === 2,
    })),
    entries: [2, 3].map(dx => ({ coord: { x: at(dx)[0], y: -4 }, z: -1, text: 'N:private', symbol: 'N' })),
  };
  const render = role => renderScreenModal(modal, snapshot, role, 'en', { keymap: 'bn' });
  const row = () => find(modal, 'om-wide').children[14];
  render('player');
  assert.equal(text(row()).slice(28, 35), '@!#!!*N');
  assert.equal(text(find(row(), 'xt-bg-4')), '!');
  line[3].text = '*';
  render('player');
  assert.equal(text(find(row(), 'xt-bg-4')), '!');
  sheet.mark_cells[3].target = true;
  render('player');
  assert.equal(text(find(row(), 'xt-bg-4')), '*');
  sheet.mark_cells[3] = { at: at(0), known: false, target: false };
  line[3].text = '#';
  render('player');
  assert.equal(text(find(row(), 'xt-bg-4')), '#');
  render('watch');
  assert.equal(text(row()).slice(28, 35), '@@##**#');
});

/// Click the controls the player sees. The server owns their pressed
/// states and an old control cannot change a different cursor or role.
test('private overmap toggles follow the latest cursor and leave note editing alone', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const sheet = snapshot.map_notes = {
    center, explored: [center], path: [], waypoint: [6, 9, 0], player: [4, 1, 0],
    entries: [{ coord: { x: -16, y: -4 }, z: -1, text: '약국', symbol: 'N' }],
  };
  const sent = [];
  const render = (role = 'player', keymap = 'bn') => renderScreenModal(modal, snapshot, role, 'ko', {
    keymap, onCommand: cmd => sent.push(cmd),
  });
  const toggles = () => find(modal, 'om-note-tools').children.filter(n => n.attributes['aria-keyshortcuts']);
  render();
  const old = toggles();
  assert.deepEqual(old.map(text), ['E 탐색 완료', 'P 경로', 'c 경유지']);
  assert.deepEqual(old.map(b => b.attributes['aria-keyshortcuts']), ['Shift+E', 'Shift+P', 'c']);
  assert.deepEqual(old.map(b => b.attributes['aria-pressed']), ['true', 'false', 'true']);
  for (const button of old) button.handlers.click();
  assert.deepEqual(sent.splice(0), ['toggle_explored', 'toggle_path', 'toggle_waypoint'].map(op =>
    ({ cmd: 'map_note', at: center, action: { op } })));
  openMapNote(modal, 'L');
  find(modal, 'om-note-dialog').handlers.keydown({ key: 'E', preventDefault() {}, stopPropagation() {} });
  assert.equal(find(modal, 'om-note-text').value, '약국');
  old[0].handlers.click();
  const next = [1, 2, -1];
  snapshot.map_notes = { ...sheet, center: next, path: [next], waypoint: undefined };
  render();
  assert.deepEqual(toggles().map(b => b.attributes['aria-pressed']), ['false', 'true', 'false']);
  assert.equal(find(modal, 'om-waypoint'), undefined);
  old[1].handlers.click();
  const current = toggles();
  render('watch');
  current[2].handlers.click();
  assert.equal(find(modal, 'om-mark'), undefined);
  render('player', 'crt');
  assert.equal(find(modal, 'om-mark'), undefined);
  assert.deepEqual(sent, []);
});

/// A narrow legend must keep the player's scroll while marking terrain,
/// reveal a new waypoint once, and start a different view at the top.
test('overmap redraws preserve the scrolled controls until search or a role change', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const render = (changes = {}, role = 'player') => {
    snapshot.map_notes = { center, entries: [], explored: [], path: [], ...changes };
    renderScreenModal(modal, snapshot, role, 'en', { keymap: 'bn' });
    return find(modal, 'overmap-legend');
  };
  render().scrollTop = 83;
  assert.equal(render({ explored: [center] }).scrollTop, 83);
  assert.equal(render({ path: [center] }).scrollTop, 83);
  const marked = render({ waypoint: center });
  assert.equal(marked.scrollTop, 83);
  assert.deepEqual(find(marked, 'om-waypoint').scrolled, { block: 'nearest' });
  marked.scrollTop = 142;
  const again = render({ waypoint: center });
  assert.equal(again.scrollTop, 142);
  assert.equal(find(again, 'om-waypoint').scrolled, undefined);
  const results = render({ search: { term: 'bridge', origin: center, index: 0, count: 1 } });
  assert.equal(results.scrollTop, 0);
  results.scrollTop = 32;
  assert.equal(render().scrollTop, 0);
  render().scrollTop = 42;
  assert.equal(render({}, 'watch').scrollTop, 0);
});

/// A preview should not cover the player, mission, fog or a visible note.
/// Compare the same atlas row across search, floor, keymap and role changes.
test('travel paints a private blue path on the viewed floor and respects map overlays', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const at = (dx, z = -1) => [-16 + dx, -4, z];
  const line = snapshot.screen.body[15].line = [
    { text: '#'.repeat(25), fg: 8 }, { text: '@', fg: 221 }, { text: '*', fg: 1 },
    { text: '#', fg: 8 }, { text: 'FFF', fg: 2 }, { text: 'H', fg: 15, bg: 4 },
    { text: 'F', fg: 2 }, { text: '#'.repeat(30), fg: 8 },
  ];
  const path = [-6, -5, -4, -3, -2, 0].map(dx => at(dx));
  const sheet = snapshot.map_notes = {
    center: at(0), player: at(-6), explored: [at(-2)], path: [at(-2), at(1)],
    travel: { path, serial: 2, confirm: false },
    entries: [{ coord: { x: -19, y: -4 }, z: -1, text: 'N:Camp', symbol: 'N' }],
  };
  const render = (z, role = 'player', keymap = 'bn') => {
    sheet.center = at(0, z);
    sheet.mark_cells = [-6, -5, -4, -3, -2, 0, 1].map(dx => ({
      at: at(dx, z), known: dx !== -4, target: dx === -5,
    }));
    renderScreenModal(modal, snapshot, role, 'en', { keymap });
    return find(modal, 'om-wide').children[14];
  };
  const row = render(-1);
  assert.equal(text(row).length, 63);
  assert.equal(text(row).slice(25, 33), '@*#N!F!!');
  assert.equal(text(find(row, 'xt-fg-4')), '!');
  assert.equal(text(find(row, 'xt-fg-12')), '!');
  assert.match(find(row, 'xt-bg-4').className, /xt-fg-4\b/);
  assert.equal(line[5].text, 'H');
  sheet.search = { term: 'house', count: 1, index: 0, origin: at(-2) };
  assert.equal(text(find(render(-1), 'xt-bg-4')), 'H');
  assert.ok(find(modal, 'om-search-results'));
  assert.equal(find(modal, 'om-travel'), undefined);
  delete sheet.search;
  assert.equal(text(find(render(0), 'xt-bg-4')), 'v');
  assert.equal(text(find(render(-2), 'xt-bg-4')), '^');
  assert.equal(text(find(render(-1), 'xt-bg-4')), '!');
  for (const [role, keymap] of [['watch', 'bn'], ['player', 'crt']]) {
    assert.equal(text(render(-1, role, keymap)).slice(25, 33), '@*#FFFHF');
    assert.equal(find(modal, 'om-travel'), undefined);
    assert.equal(find(modal, 'om-travel-status'), undefined);
  }
});

/// What: a personal waypoint never fills the line of the active mission. Why:
/// BN measures that line to the mission only (`get_active_mission_target`), so
/// a waypoint without a mission must not name one. How: draw the wide sidebar
/// with a waypoint, first without and then with a mission.
test('the overmap sidebar measures the active mission and never the waypoint', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, 0];
  snapshot.map_notes = { center, entries: [], explored: [], path: [], player: center, waypoint: [-13, -4, 0] };
  const render = mission => {
    snapshot.chart_tiles = { center, size: [63, 29], ...(mission && { mission }) };
    renderScreenModal(modal, snapshot, 'player', 'en', { keymap: 'bn', onCommand() {}, drawChart() {} });
    return text(find(modal, 'om-bn'));
  };
  assert.doesNotMatch(render(), /active mission|tiles/);
  assert.match(text(find(modal, 'om-waypoint')), /Waypoint \(-13, -4\) Z0 · 3 tiles/);
  assert.match(render([-9, -4, 1]), /Distance to active mission:7 tilesAbove us/);
});

/// What: the wide overmap sidebar exposes a clickable W route/confirm button
/// because `.modal-footer` is hidden in landscape `.om-bn-side` layouts (#308).
/// Why: rotating a touch tablet hid `[W] Travel` with no way to tap confirm.
/// How: render `overmapSidebar` with preview/destination/pending/watch states.
test('the wide overmap sidebar keeps a clickable W travel button (#308)', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, 0];
  const sent = [];
  let pending = false;
  const render = (travel, role = 'player', lang = 'en') => {
    snapshot.map_notes = { center, entries: [], explored: [], path: [], player: [-15, -4, 0], travel };
    snapshot.chart_tiles = { center, size: [63, 29] };
    renderScreenModal(modal, snapshot, role, lang, {
      keymap: 'bn', onCommand: cmd => sent.push(cmd), drawChart() {}, travelPending: () => pending,
    });
    return find(modal, 'om-bn-travel');
  };
  assert.equal(render(), undefined);
  const preview = render({ serial: 4, path: [], confirm: false });
  assert.equal(text(preview), 'W - Preview route');
  assert.equal(preview.attributes['aria-keyshortcuts'], 'Shift+W');
  const confirm = render({ serial: 5, path: [center], confirm: false }, 'player', 'ko');
  assert.equal(text(confirm), 'W - 이동 확인');
  assert.match(confirm.className, /\bom-bn-on\b/);
  confirm.handlers.click();
  confirm.handlers.click();
  assert.deepEqual(sent, [{ cmd: 'map_note', at: center, action: { op: 'travel', serial: 5 } }]);
  pending = true;
  assert.equal(render({ serial: 5, path: [center], confirm: false }).disabled, true);
  assert.equal(render({ serial: 5, path: [center], confirm: false }, 'watch'), undefined);
});

/// The W button belongs in the footer so the phone's pan and mark rows do
/// not move. Only a fresh server preview should scroll the legend to it.
test('overmap travel reuses the shown serial and leaves the phone legend in place', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const sheet = { center, entries: [], explored: [], path: [], player: [-14, -4, -1] };
  const sent = [];
  const get = cls => find(modal, cls);
  const render = (travel, changes = {}, lang = 'en') => {
    snapshot.map_notes = { ...sheet, travel, ...changes };
    renderScreenModal(modal, snapshot, 'player', lang, { keymap: 'bn', onCommand: cmd => sent.push(cmd) });
    return get('om-travel');
  };
  const layout = () => ['om-controls', 'om-note-tools'].map(cls => get(cls).children.map(text));
  assert.equal(render(), undefined);
  const original = layout();
  get('overmap-legend').scrollTop = 112;
  const empty = { serial: 0, path: [], confirm: false };
  const first = render(empty);
  assert.equal(text(first), '[W] Route');
  assert.equal(first.attributes['aria-label'], '[W] Preview route');
  assert.equal(first.attributes['aria-keyshortcuts'], 'Shift+W');
  assert.equal(first.parent, get('scenario-controls'));
  assert.deepEqual(layout(), original);
  assert.equal(get('om-travel-status'), undefined);
  assert.equal(get('overmap-legend').scrollTop, 112);
  first.handlers.click();
  first.handlers.click();
  assert.equal(sent.length, 1);
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: center, action: { op: 'travel', serial: 0 } });
  const route = { serial: 11, path: [[-15, -4, -1], center], confirm: false };
  const again = render(route);
  assert.equal(text(again), '[W] Travel');
  assert.equal(again.attributes['aria-label'], '[W] Confirm travel');
  assert.match(text(get('om-travel-status')), /Destination \(-16, -4\) Z-1 · 2 tiles.*Press W again/);
  assert.deepEqual(get('om-travel-status').scrolled, { block: 'nearest' });
  first.handlers.click();
  again.handlers.click();
  assert.deepEqual(sent.splice(0), [{ cmd: 'map_note', at: center, action: { op: 'travel', serial: 11 } }]);
  get('overmap-legend').scrollTop = 166;
  const moved = render(route, { center: [-16, -4, 0] });
  assert.equal(text(moved), '[W] Route');
  assert.equal(get('overmap-legend').scrollTop, 166);
  assert.equal(get('om-travel-status').scrolled, undefined);
  assert.doesNotMatch(text(get('om-travel-status')), /Press W again/);
  openMapNote(modal, 'N');
  moved.handlers.click();
  assert.deepEqual(sent, []);
  for (const [error, ko, en] of [
    ['blocked', '지금은 이동할 수 없습니다.', 'You cannot travel right now.'],
    ['dangerous', '목적지가 직접 표시한 위험 구역 안에 있습니다.', 'That destination is inside a danger area you marked.'],
    ['unreachable', '목적지까지 가는 경로가 없습니다.', 'No route to that destination.'],
  ]) {
    for (const [lang, message] of [['ko', ko], ['en', en]]) {
      render({ ...empty, serial: 12, error }, {}, lang);
      assert.equal(text(get('om-travel-status')), message);
      assert.equal(get('om-travel-dialog'), undefined);
    }
  }
});

/// The server alone opens the question. Verify the default answer and
/// both ways of choosing, then reuse a stale button after the next reply.
test('the travel dialog defaults to No and sends a single answer for the current preview', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const sheet = { center, entries: [], explored: [], path: [], player: [-14, -4, -1] };
  const sent = [];
  const keyRepeatGuard = new KeyRepeatGuard();
  const get = cls => find(modal, cls);
  const draw = (lang = 'en', role = 'player') => renderScreenModal(modal, snapshot, role, lang, {
    keymap: 'bn', keyRepeatGuard, onCommand: cmd => sent.push(cmd), onBack: () => sent.push('back'),
  });
  const render = (serial, confirm, lang) => {
    const travel = { serial, confirm, path: [[-15, -4, -1], center] };
    snapshot.map_notes = { ...sheet, travel };
    draw(lang);
    return get('om-travel-dialog');
  };
  const press = (key, extra = {}) => {
    let stopped = false;
    get('om-travel-dialog').handlers.keydown({
      key, ...extra, stopPropagation() { stopped = true; }, preventDefault() {},
    });
    assert(stopped, key);
  };
  const answer = (serial, yes) => {
    assert.deepEqual(sent.splice(0), [{ cmd: 'map_note', at: center, action: { op: 'travel_answer', serial, yes } }]);
  };
  assert.equal(render(15, false), undefined);
  const previous = [get('om-travel'), get('om-search-open'), get('om-controls').children[0],
    get('modal-footer').children.at(-1), get('om-mark')];
  const dialog = render(16, true, 'ko');
  assert.equal(dialog.open, true);
  assert.equal(dialog.attributes['aria-label'], '목적지까지 이동하시겠습니까?');
  const [yes, no] = get('om-note-actions').children;
  assert.deepEqual([text(yes), text(no)], ['Y 예', 'N 아니요']);
  assert.deepEqual([yes, no].map(b => b.attributes['aria-keyshortcuts']), ['Shift+Y', 'Shift+N Escape']);
  assert.match(text(dialog), /대문자 Y\/N/);
  assert.equal(get('om-travel-warning'), undefined);
  assert.equal(document.activeElement, no);
  assert.equal(get('om-viewport').handlers.click, undefined);
  assert.equal(get('om-travel'), undefined);
  for (const button of [...previous, get('om-controls').children[1], get('om-search-open'),
    get('modal-footer').children.at(-1)]) button.handlers.click();
  for (const key of ['N', '/', 'L', 'G']) openMapNote(modal, key);
  for (const key of ['W', '/', 'm', 'q', 'G', 'L', 'P', 'E', '0', 'ArrowUp', ' ', 'y', 'n']) press(key);
  for (const key of ['Enter', 'ArrowLeft', 'Y', 'N', 'Escape']) press(key, { repeat: true });
  for (const extra of [{ ctrlKey: true }, { isComposing: true }, { keyCode: 229 }]) press('Y', extra);
  for (const code of ['KeyY', 'KeyN', 'Enter', 'NumpadEnter']) {
    press('Process', { isComposing: true, keyCode: 229, code });
  }
  press('Enter', { isComposing: true, code: 'Enter' });
  press('Enter', { keyCode: 229, code: 'Enter' });
  assert.deepEqual(sent, []);
  assert.equal(get('om-travel-dialog'), dialog);
  assert.equal(document.activeElement, no);
  press('Enter');
  yes.handlers.click();
  press('Y');
  dialog.handlers.cancel({ preventDefault() {} });
  answer(16, false);
  assert(yes.disabled && no.disabled);
  render(16, true, 'ko');
  snapshot.map_notes = { ...snapshot.map_notes, full: false };
  draw('en');
  assert.equal(get('om-travel-dialog'), dialog);
  press('Y');
  assert.deepEqual(sent, []);

  const next = render(17, true);
  assert.equal(dialog.open, false);
  assert.equal(next.attributes['aria-label'], 'Travel to this destination?');
  assert.match(text(next), /Uppercase Y\/N/);
  const [accept, decline] = get('om-note-actions').children;
  assert.deepEqual([text(accept), text(decline)], ['Y Yes', 'N No']);
  press('ArrowLeft');
  assert.equal(document.activeElement, accept);
  draw();
  assert.equal(document.activeElement, accept);
  press('ArrowRight');
  assert.equal(document.activeElement, decline);
  for (const [key, code] of [['h'], ['l'], ['4'], ['6'], ['ArrowLeft', 'Numpad4']]) {
    const before = document.activeElement;
    press(key, { code });
    assert.equal(document.activeElement, before === accept ? decline : accept);
  }
  press('Enter', { code: 'NumpadEnter' });
  answer(17, true);
  let serial = 18;
  for (const [key, expected] of [['Y', true], ['N', false], ['Escape', false]]) {
    render(serial, true);
    press(key);
    answer(serial++, expected);
    assert(keyRepeatGuard.shouldIgnore({ key, repeat: true }, { ...snapshot, map_notes: sheet }, { allowImePhysical: true }));
  }
  for (const code of ['KeyY', 'KeyN']) {
    render(serial, true);
    press('Process', { code, shiftKey: true, isComposing: true, keyCode: 229 });
    answer(serial++, code === 'KeyY');
    assert(keyRepeatGuard.shouldIgnore({ key: code.at(-1).toLowerCase(), code, repeat: true },
      { ...snapshot, map_notes: sheet }, { allowImePhysical: true }));
  }
  for (const yes of [false, true]) {
    render(serial, true);
    get('om-note-actions').children[yes ? 0 : 1].handlers.click();
    answer(serial++, yes);
  }
  render(serial, true).handlers.cancel({ preventDefault() {} });
  answer(serial++, false);
  render(serial++, true);
  const old = get('om-note-actions').children[0];
  render(serial, true);
  old.handlers.click();
  const latest = get('om-note-actions').children[0];
  draw('en', 'watch');
  latest.handlers.click();
  assert.deepEqual(sent, []);
  assert.equal(get('om-travel-dialog'), undefined);
  assert.equal(resolveWatcherKeyAction({ key: 'W' }, snapshot, 'bn'), null);
});

/// Only the server can mark a travel question as overburdened. Check both
/// translations and the screen reader description on the actual dialog.
test('travel warns about pain in both languages only when overburdened', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const travel = { serial: 9, confirm: true, path: [center], overburdened: true };
  const draw = (lang, overburdened) => {
    snapshot.map_notes = { center, entries: [], travel: { ...travel, overburdened } };
    renderScreenModal(modal, snapshot, 'player', lang, { keymap: 'bn' });
    return find(modal, 'om-travel-dialog');
  };
  for (const [lang, warning] of [['ko', /짐이 너무 무겁습니다.*고통/], ['en', /overburdened.*painful/]]) {
    const dialog = draw(lang, true);
    const line = find(dialog, 'om-travel-warning');
    assert.match(text(line), warning);
    assert.equal(dialog.attributes['aria-describedby'], line.id);
    assert.equal(document.activeElement, find(dialog, 'om-note-actions').children[1]);
    for (const value of [false, undefined, 'false']) {
      const normal = draw(lang, value);
      assert.equal(find(normal, 'om-travel-warning'), undefined);
      assert.equal(normal.attributes['aria-describedby'], undefined);
    }
  }
});

/// A changed terminal layout must still let the player cancel. Never
/// accept a route whose endpoint has drifted away from the shown cursor.
test('travel refuses mismatched endpoints and permits cancellation on the raw overmap', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const center = [-16, -4, -1];
  const sent = [];
  const render = travel => {
    snapshot.map_notes = { center, entries: [], travel };
    renderScreenModal(modal, snapshot, 'player', 'en', { keymap: 'bn', onCommand: cmd => sent.push(cmd) });
  };
  for (const path of [null, [null], [[1, 2]], [[1, 2, 12]]]) {
    render({ serial: 0, confirm: false, path });
    assert.equal(find(modal, 'om-travel'), undefined);
    assert.equal(find(modal, 'om-travel-status'), undefined);
  }
  snapshot.screen.body[2].pick = { cmd: 'key', key: 'm' };
  render({ serial: 1, confirm: true, path: [[-16, -4, 0]] });
  assert.equal(find(modal, 'om-viewport'), undefined);
  assert.equal(find(modal, 'om-travel-dialog').open, true);
  const [yes, no] = find(modal, 'om-note-actions').children;
  assert(yes.disabled && !no.disabled);
  find(modal, 'screen-row').handlers.click();
  yes.handlers.click();
  no.handlers.click();
  assert.deepEqual(sent, [{ cmd: 'map_note', at: center, action: { op: 'travel_answer', serial: 1, yes: false } }]);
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

// Composition, a HUD redraw and an overlong paste must all preserve the
// original draft. Only a valid complete query reaches the game.
test('map search accepts 80 Unicode characters and guards Korean IME submission', t => {
  const { key, click, get, sent, redraw, sheet, render } = noteSession(t, [], 'ko');
  get('om-search-open').handlers.click();
  const input = get('om-search-input');
  assert.equal(input, document.activeElement);
  assert.match(text(get('om-search-hint')), /쉼표/);
  for (const invalid of ['   ', ' , - , ', '가\t나', '🗺'.repeat(81)]) {
    input.value = invalid;
    input.handlers.input();
    key('Enter', input);
    click('Enter 검색');
  }
  assert.deepEqual(sent, []);
  assert.equal(text(get('edit-count')), '81/80');
  const term = '병원,약국,-폐허';
  input.handlers.compositionstart();
  input.value = '  ' + term + '  ';
  input.handlers.input();
  redraw();
  assert.equal(get('om-search-input'), input);
  key('Enter', input);
  click('Enter 검색');
  input.handlers.compositionend();
  key('Enter', input, { keyCode: 229 });
  key('Enter', input, { isComposing: true });
  assert.deepEqual(sent, []);
  key('Enter', input);
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: sheet.center, action: { op: 'search', term } });
  assert.equal(get('om-note-dialog'), undefined);
  sheet.search = { term, count: 0, index: 0, origin: sheet.center };
  render();
  assert.equal(text(get('om-search-empty')), '검색 결과 없음.');
  assert.equal(get('om-controls'), undefined);
  get('om-search-results').children.find(b => text(b) === '/ 다시 검색').handlers.click();
  const retry = get('om-search-input');
  assert.equal(retry.value, term);
  retry.value = '-' + '🗺'.repeat(79);
  retry.handlers.input();
  click('Enter 검색');
  assert.deepEqual(sent.pop(), { cmd: 'map_note', at: sheet.center, action: { op: 'search', term: retry.value } });
});

for (const [lang, retry, back] of [
  ['ko', '다시 검색', '지도로 돌아가기'],
  ['en', 'Search again', 'Back to map'],
]) {
  /// An empty search has no selectable result. Dismiss it by touch at a
  /// panned cursor and check that the ordinary controls return on refresh.
  test('dismissing an empty search returns to the inspected map square in ' + lang, t => {
    const { sheet, get, render, sent } = noteSession(t, [], lang);
    const term = 'Missing';
    sheet.search = { term, count: 0, index: 0, origin: sheet.center };
    render();
    const buttons = get('om-search-results').children.filter(b => b.tagName === 'BUTTON');
    assert.deepEqual(buttons.map(text), ['/ ' + retry, 'Enter / Esc ' + back]);
    assert.deepEqual(buttons.map(b => b.attributes['aria-label']), [retry, back]);
    buttons[1].handlers.click();
    assert.deepEqual(sent, [{ cmd: 'map_note', at: sheet.center, action: { op: 'search_cancel', term, index: 0 } }]);
    assert.equal(get('om-note-dialog'), undefined);
    delete sheet.search;
    render();
    assert.equal(get('om-search-results'), undefined);
    assert.ok(get('om-controls'));
    assert.ok(get('om-search-open'));
  });
}

// A private result disables normal map interaction. Reusing the same
// viewport as a watcher must also invalidate every old touch control.
test('map search buttons preserve the displayed cursor, index and private term', t => {
  const { get, sent, open, render, sheet, key } = noteSession(t, []);
  const term = 'Private <camp>';
  sheet.search = { term, index: 1, count: 3, origin: [-14, -6, -1] };
  render();
  assert.match(text(get('om-search-count')), /2\/3 · 5 sq ←/);
  assert.equal(text(get('om-search-term')), term);
  assert.equal(get('om-viewport').handlers.click, undefined);
  for (const cls of ['om-controls', 'om-search-open', 'om-legend-sep', 'modal-footer']) assert.equal(get(cls), undefined);
  for (const shortcut of ['N', 'L', '/', 'G']) open(shortcut);
  assert.equal(get('om-note-dialog'), undefined);
  const buttons = get('om-search-results').children.filter(b => b.tagName === 'BUTTON');
  assert.deepEqual(buttons.map(b => b.attributes['aria-label']),
    ['Previous result', 'Next result', 'Select location', 'Cancel search']);
  for (const b of buttons) b.handlers.click();
  assert.deepEqual(sent.splice(0), ['search_prev', 'search_next', 'search_confirm', 'search_cancel'].map(op => ({
    cmd: 'map_note', at: sheet.center, action: { op, term, index: 1 },
  })));
  render('watch');
  assert.equal(get('om-search-results'), undefined);
  assert.doesNotMatch(text(get('overmap-legend')), /Private|camp|results/);
  for (const b of buttons) b.handlers.click();
  open('/');
  assert.deepEqual(sent, []);
  assert.equal(get('om-search-input'), undefined);
  delete sheet.search;
  render();
  assert.ok(get('om-viewport').handlers.click);
  open('/');
  key('Escape', get('om-search-input'));
  assert.equal(get('om-note-dialog'), undefined);
  assert.deepEqual(sent, []);
});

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

test('tracked vehicles share a marker, list names at the cursor and respect private overlays', t => {
  const modal = documentFor(t)();
  const snapshot = pannedMap();
  const at = dx => [dx, 4, 0];
  snapshot.map_notes = {
    center: at(0), player: at(-1), explored: [], path: [], entries: [],
    vehicles: { at: [-1, 0, 1, 2, 3].map(at), names: ['My bicycle', 'Cart'] },
    mark_cells: [-1, 0, 1, 2, 3].map(dx => ({ at: at(dx), known: dx !== 1, target: dx === 2 })),
  };
  snapshot.chart_tiles = { center: at(0), size: [63, 29], view: {} };
  const render = (role, keymap) => {
    renderScreenModal(modal, snapshot, role, 'en', { keymap });
    return text(find(modal, 'om-wide').children[14]).slice(30, 35);
  };
  for (const keymap of ['bn', 'crt']) {
    assert.equal(render('player', keymap), '#c##c');
    assert.match(text(find(modal, 'om-location')), /My bicycleCart/);
    assert.equal(render('watch', keymap), '#####');
    assert.doesNotMatch(text(modal), /My bicycle|Cart/);
  }
  snapshot.chart_tiles.view.bare = true;
  assert.equal(render('player', 'bn'), '#####');
  assert.doesNotMatch(text(modal), /My bicycle|Cart/);
});
