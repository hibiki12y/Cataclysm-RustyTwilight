import assert from 'node:assert/strict';
import test from 'node:test';

import { packTileKey, sanitizePreferences, toggleSidebarPanel } from '../protocol.js';
import { logLineClass, moveModeBadge, moveOption, renderMenuModal, renderSidebar } from '../panels.js';
import {
  azimuth, clockText, compassData, drawPixelMinimap, focusClass, headingIndex, hpBar, limbLabelClass, mendingBar,
  moodFace, moveSidebarCursor, nearbyOvermap, painLabel, panelShown, reserveClass, roundUp, SIDEBAR_PANELS, vehicleSpeed, weatherClass,
} from '../sidebar.js';

function fakeDocument(t) {
  const create = tag => ({
    tag, children: [], dataset: {}, attributes: {}, content: '', className: '',
    get textContent() { return this.content + this.children.map(child => child.textContent).join(''); },
    set textContent(value) { this.content = value; this.children = []; },
    get childNodes() { return this.children; },
    appendChild(child) { this.children.push(child); return child; },
    setAttribute(key, value) { this.attributes[key] = value; },
    addEventListener(type, run) { if (type === 'click') this.click = run; },
    querySelector() { return null; },
  });
  const old = globalThis.document;
  globalThis.document = { createElement: create, createDocumentFragment: create };
  t.after(() => { globalThis.document = old; });
  return create;
}

const find = (node, cls) => [node, ...node.children.flatMap(child => find(child, cls))]
  .filter((one, i) => i > 0 || one.className?.split(' ').includes(cls));

/// `move_mode_string` and `move_mode_color` name the mode also in a vehicle,
/// and `game_message::get_color` dims a line by its age. Compare each result
/// with the BN tables, because the server sends only names.
test('the movement mode and the age of a message take the BN colors', () => {
  assert.deepEqual(moveModeBadge({ gait: 'crouch', speed: 90, pace: { by: 'driving', speed: 3 } }),
    { code: 'C', speed: 90, cls: 'bn-fg-lblue' });
  assert.deepEqual(['walk', 'run', 'prone'].map(gait => moveModeBadge({ gait }).code + moveModeBadge({ gait }).cls),
    ['Wbn-fg-gray', 'Rbn-fg-red', 'Pbn-fg-brown']);
  assert.equal(logLineClass('plain', undefined), '');
  assert.equal(logLineClass('plain', 'old'), 'log-old');
  assert.equal(logLineClass('info', undefined), 'log-info');
  assert.equal(logLineClass('danger', 'recent'), 'log-danger log-recent');
});

/// The bars, colors and words must be the ones that BN prints. The expected
/// values come from get_hp_bar, morale_emotion, focus_color and print_wv_vols.
test('bars, colors and words follow the BN panels', () => {
  const bar = (value, max) => hpBar(value, max).map(({ text, cls }) => `${text}:${cls.slice(6)}`).join('|');
  assert.equal(bar(100, 100), '█████:green');
  assert.equal(bar(50, 100), '██▅:yellow|..:white');
  assert.equal(bar(1, 100), '▁:red|....:white');
  assert.equal(bar(0, 100), '-----:gray');
  assert.equal(mendingBar(45, 100)[0].text, '##===');
  assert.equal(mendingBar(45, 100)[0].cls, 'bn-fg-dgray');
  assert.equal(mendingBar(45, 100, true)[0].cls, 'bn-fg-blue');
  assert.equal(limbLabelClass({}), 'bn-fg-gray');
  assert.equal(limbLabelClass({ bleeding: 1 }), 'bn-fg-red');
  assert.equal(limbLabelClass({ bleeding: 1, infected: true }), 'bn-fg-yellow');
  assert.deepEqual([100, 10, 0, -10, -50, -101].map(m => moodFace(m).face), ['8D', ':)', ':|', ':|', '):', 'D8']);
  assert.deepEqual([24, 49, 74, 99, 100, 125].map(focusClass),
    ['red', 'lred', 'yellow', 'gray', 'white', 'green'].map(c => `bn-fg-${c}`));
  assert.equal(reserveClass({ value: 4, max: 10 }), 'bn-fg-yellow');
  assert.deepEqual(painLabel(41, 'en'), { text: 'Distressing pain', cls: 'bn-fg-lred' });
  assert.equal(painLabel(0, 'en').text, '');
  assert.equal(weatherClass('constructor'), 'bn-fg-white');
  assert.equal(clockText({ hour: 0, minute: 5, second: 9 }, 'en'), '12:05:09 AM');
  assert.equal(clockText({ hour: 13, minute: 0, second: 0 }, 'ko'), '오후 1:00:00');
  assert.equal(roundUp(24.01, 1), '24.1');
  assert.equal(roundUp(2, 1), '2.0');
});

/// mon_info groups monsters by kind but shows every resident, and names only
/// monsters. The headings must agree with direction_from.
test('the compass groups creatures by heading as BN does', () => {
  assert.deepEqual([[0, -5], [2, -5], [3, -5], [5, 0], [-4, -4], [0, 0]].map(([x, y]) => headingIndex(x, y)), [0, 0, 1, 2, 7, 8]);
  const zombie = { kind: 'monster', name: 'zombie', glyph: 'Z', attitude: 'hostile', danger: 'light_gray', dy: 0 };
  const { sectors, names } = compassData([
    { ...zombie, dx: 3 }, { ...zombie, dx: 5 }, { ...zombie, dx: -5 },
    { kind: 'npc', name: 'Robin', glyph: '@', attitude: 'neutral', dx: 2, dy: 0 },
  ]);
  assert.equal(sectors[2].symbols.map(s => s.glyph).join(''), 'Z@');
  assert.equal(sectors[2].danger, true);
  assert.equal(sectors[6].symbols.length, 1);
  assert.deepEqual(names.map(n => [n.name, n.count, n.danger]), [['zombie', 3, 'bn-fg-gray']]);
});

/// The server sends nine by nine tiles and BN shows five by five. A mission
/// outside that square must move to its edge, not disappear.
test('the sidebar map keeps the middle and moves a far target to the edge', () => {
  const tiles = Array.from({ length: 81 }, (_, i) => ({ mapped: true, glyph: String(i) }));
  tiles[40] = { here: true, mapped: true, glyph: '+' };
  tiles[4] = { target: true, mapped: true, glyph: '*', label: 'hidden house' };
  const cells = nearbyOvermap({ width: 9, tiles });
  assert.equal(cells.length, 25);
  assert.equal(cells[0].glyph, '20');
  assert.equal(cells[12].here, true);
  assert.deepEqual(cells[2], { target: true, mapped: false, glyph: '*' });
});

/// The pixel map may only use squares in sight. A remembered square and one
/// beyond the edge must not paint anything.
test('the pixel minimap paints visible squares only', t => {
  const painted = [];
  const ctx = {
    clearRect() {}, set fillStyle(color) { this.color = color; },
    fillRect(...at) { painted.push([this.color, ...at]); },
    getImageData: () => ({ data: new Uint8ClampedArray([10, 20, 30, 255]) }),
  };
  const canvas = { width: 30, height: 30, getContext: () => ctx };
  const old = globalThis.document;
  globalThis.document = { createElement: () => canvas };
  t.after(() => { globalThis.document = old; });
  const terrain = { id: 0 };
  drawPixelMinimap(canvas, {
    ids: ['t_floor'], player: { at: { x: 9, y: 9 } }, npcs: [], monsters: [{ at: { x: 10, y: 9 } }],
    cells: [
      { seen: 'shown', at: { x: 9, y: 9 }, terrain }, { seen: 'memory', at: { x: 8, y: 9 }, glyph: '#' },
      { seen: 'shown', at: { x: 90, y: 9 }, terrain },
    ],
  }, { draw: () => true });
  assert.deepEqual(painted.map(([color]) => color), ['rgb(10 20 30)', '#ff0000', '#ffffff']);
  // A frame from the server has a map of squares. Its list is built and
  // sorted on demand, for tens of thousands of squares, so leave it alone.
  const listed = painted.splice(0);
  canvas.width = canvas.height = 30;
  const cells = [[9, 9, 'shown'], [8, 9, 'memory'], [90, 9, 'shown']].map(([x, y, seen]) => [packTileKey(x, y), { seen, at: { x, y }, terrain }]);
  drawPixelMinimap(canvas, {
    ids: ['t_floor'], player: { at: { x: 9, y: 9 } }, npcs: [], monsters: [{ at: { x: 10, y: 9 } }],
    cellMap: new Map(cells), get cells() { throw new Error('listed every square'); },
  }, { draw: () => true });
  assert.deepEqual(painted, listed);
});

/// A panel is switched off for the current layout only, and a saved value from
/// another version or a damaged store must not break the sidebar.
test('panels are remembered for each layout', () => {
  const prefs = sanitizePreferences({ sidebar_style: 'labels', hidden_panels: { labels: ['log', 'log', 7, '<b>'], bad: ['map'] } }, 'player');
  assert.deepEqual(prefs.hidden_panels, { labels: ['log'] });
  assert.equal(panelShown(prefs, 'log'), false);
  assert.equal(panelShown({ ...prefs, sidebar_style: 'compact' }, 'log'), true);
  assert.equal(toggleSidebarPanel(prefs, 'log'), undefined);
  assert.deepEqual(toggleSidebarPanel(prefs, 'map'), { labels: ['log', 'map'] });
});

/// `}` opens BN's window: the cursor moves between the panels and the layouts,
/// and a click does the same as TAB or RETURN.
test('the sidebar options list panels and layouts', t => {
  const modal = fakeDocument(t)();
  const calls = [];
  const cursor = moveSidebarCursor({ column: 0, row: 0 }, 'ArrowUp');
  assert.deepEqual(cursor, { column: 0, row: SIDEBAR_PANELS.length - 1 });
  assert.deepEqual(moveSidebarCursor(cursor, 'ArrowRight'), { column: 1, row: 0 });
  assert.equal(moveSidebarCursor(cursor, 'x'), null);
  const prefs = { language: 'en', sidebar_style: 'labels', hidden_panels: { labels: ['log'] } };
  renderMenuModal(modal, { open: true, menuView: 'sidebar', sidebarCursor: cursor, prefs },
    { onTogglePanel: id => calls.push(id), onSidebarStyle: id => calls.push(id) });
  const rows = find(modal, 'sidebar-option').filter(node => node.tag === 'button' && node.className.includes('sidebar-option '));
  assert.equal(rows.length, SIDEBAR_PANELS.length + 4);
  assert.match(rows[SIDEBAR_PANELS.length - 1].textContent, /^>> Map$/);
  const log = rows.find(row => row.textContent.trim() === 'Log');
  assert.equal(log.attributes['aria-pressed'], 'false');
  assert.match(log.className, /bn-fg-dgray/);
  log.click();
  rows.at(-1).click();
  assert.deepEqual(calls, ['log', 'narrow']);
});

/// What: the keys of BN's options window. Why: a focused value kept the arrow
/// keys, so the cursor and the tabs stood still. How: move over two rows that
/// record the focus, then change a list and a button in both directions.
test('the options choose a row and change its value with the arrow keys', () => {
  const calls = [];
  const row = (selected, control) => ({
    classList: { contains: () => selected },
    querySelector: css => css === 'select, input' && control.tagName === 'BUTTON' ? null : control,
    querySelectorAll: () => [control],
  });
  const select = {
    tagName: 'SELECT', options: ['a', 'b', 'c'], selectedIndex: 0,
    focus: () => calls.push('select'), dispatchEvent: ev => calls.push(ev.type),
  };
  const button = { tagName: 'BUTTON', focus: () => calls.push('button'), click: () => calls.push('click') };
  const modal = first => ({ querySelectorAll: () => [row(first, select), row(!first, button)] });
  assert(moveOption(modal(true), 'ArrowDown'));
  assert(moveOption(modal(false), 'ArrowDown'));
  assert(moveOption(modal(true), 'ArrowLeft'));
  assert.equal(select.selectedIndex, 2);
  assert(moveOption(modal(false), 'ArrowRight'));
  assert.deepEqual(calls, ['button', 'select', 'change', 'click']);
  assert.equal(moveOption(modal(true), 'Tab'), false);
  assert.equal(moveOption({ querySelectorAll: () => [] }, 'ArrowDown'), false);
});

/// Every option explains itself above the tabs, first the chosen row.
test('the options show the help of the first row', t => {
  const modal = fakeDocument(t)();
  renderMenuModal(modal, { open: true, menuView: 'options', prefs: { language: 'en' } }, {});
  assert.equal(find(modal, 'bn-opt-help')[0].textContent, 'Switch Language.');
  assert.deepEqual(find(modal, 'menu-field').filter(node => /^menu-field( |$)/.test(node.className))
    .map(node => node.className), ['menu-field selected', 'menu-field', 'menu-field']);
});

/// The Place and Movement rows already show the status line of the classic
/// screen. It must not come back as a warning, but an objective must. The
/// server names the words of that line, so no language is known here.
test('the status line does not repeat as a warning', t => {
  const create = fakeDocument(t);
  const alerts = (line, status_words) => {
    const bnAlerts = create();
    renderSidebar({ bnAlerts }, {
      prefs: { language: 'en' },
      snapshot: { hud: { place: { label: 'evac shelter', z: 0 }, status_words }, screen: { objective: [{ text: line }] } },
    });
    return bnAlerts.children.map(node => node.textContent);
  };
  assert.deepEqual(alerts('evac shelter (169,267) Z+0  SAFE  Walking', ['SAFE', 'Walking']), []);
  // The Move row has the letter of a crouching or lying survivor.
  for (const pace of ['Crouching', 'Prone', '앉기', '엎드리기']) {
    assert.deepEqual(alerts(`evac shelter (169,267) Z+0  ${pace}`, [pace, 'Walking']), []);
  }
  assert.equal(alerts('evac shelter (169,267) Z+0  O₂ 30s', ['Walking']).length, 1);
  assert.equal(alerts('Find the lab', ['Walking']).length, 1);
  const bnAlerts = create();
  renderSidebar({ bnAlerts }, {
    prefs: { language: 'ko' },
    snapshot: {
      hud: { place: { label: '선착장', z: 0 }, status_words: ['걷기'], oxygen: 'O₂ 46s' },
      screen: { objective: [{ text: '선착장 (10,515) Z+0  O₂ 46s' }] },
    },
  });
  assert.deepEqual(bnAlerts.children.map(node => node.textContent), ['O₂ 46s']);
});

/// BN has no description box while the survivor simply stands there. Pointing
/// at the same square must still open it.
test('the look box stays closed until the player points at a square', t => {
  const lookOverlay = fakeDocument(t)();
  const show = hovered => {
    renderSidebar({ lookOverlay }, {
      role: 'player', prefs: { language: 'en' }, hovered, inspectState: { x: 3, y: 4, text: 'wooden floor' },
      snapshot: { map: true, mode: 'move', hud: {}, scene: { width: 9, height: 9, player: { at: { x: 3, y: 4 } } } },
    });
    return !lookOverlay.hidden;
  };
  assert.equal(show(null), false);
  assert.equal(show({ x: 3, y: 4 }), true);
});

/// draw_veh_padding prints the heading in degrees, the speed in km/h with the
/// cruise speed behind it, and one needle on a gauge. Draw a car that turns
/// east at three tiles a turn with a tank that is over half full, then leave
/// it: the panel must go away with the vehicle.
test('the vehicle panel is the one of BN', t => {
  const create = fakeDocument(t);
  assert.deepEqual(['north', 'north_east', 'west'].map(azimuth), [0, 45, 270]);
  assert.deepEqual([0, 1, 3, 4, -1].map(vehicleSpeed), [0, 6, 19, 25, -6]);
  const els = { bnVehicle: create('section') };
  const vehicle_hud = { name: 'Car', facing: 'east', speed: 3, cruise: 4, engine_on: true, fuel: [3, 'light_red'] };
  const draw = hud => renderSidebar(els, { lang: 'en', prefs: {}, snapshot: { hud } });
  draw({ vehicle_hud });
  assert.deepEqual(els.bnVehicle.children.map(line => line.textContent), ['90°   km/h : 19 > 25', 'fuel: E../F']);
  assert.equal(find(els.bnVehicle, 'bn-fg-lred').at(-1).textContent, '/');
  assert.equal(els.bnVehicle.title, 'Car · Engine on');
  draw({ vehicle_hud: { name: 'Bicycle', facing: 'north', speed: 0, engine_on: false, fuel: null } });
  assert.deepEqual(els.bnVehicle.children.map(line => line.textContent), ['0°    km/h : 0']);
  draw({});
  assert.equal(els.bnVehicle.hidden, true);
});

/// get_light_level names how well the survivor can see fine work. The server
/// sends BN's step, so each one must have the word and the color of its table,
/// and a game without senses shows a dash.
test('the light in the sidebar has the five steps of BN', t => {
  const create = fakeDocument(t);
  const els = { bnEnv: create('section') };
  const shown = light => {
    renderSidebar(els, { lang: 'en', prefs: {}, snapshot: { hud: { light } } });
    const { textContent, className } = els.bnEnv.children[1].children[1];
    return `${textContent}:${className}`;
  };
  assert.deepEqual([1, 2, 3, 4, 5, undefined].map(shown), ['bright:bn-fg-yellow', 'cloudy:bn-fg-white',
    'shady:bn-fg-gray', 'dark:bn-fg-dgray', 'very dark:bn-inverse', '—:bn-fg-gray']);
});
