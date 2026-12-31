import assert from 'node:assert/strict';
import test from 'node:test';

import { alikeSquares, commandStep, inspectTarget, lookCursorFocus, mapClickCommand, mapSquare, packTileKey, pointedLookCommand, onFoot, restoreRepeats, SceneReconstructor, strideStep, translateDomKey, Unanswered, walksFreely } from '../protocol.js';
import { renderSidebar } from '../panels.js';
import { buildRenderLayers, MapRenderer, Viewport } from '../renderer.js';

function edge(zone, x, y, origin, floor = 0) {
  return { zone, floor, width: 240, height: 240, window: { padding: 60, origin },
    ids: ['t_grass', 'f_shrub'], player: { at: { x, y } }, cells: [] };
}

const shown = (x, y) => ({ seen: 'shown', at: { x, y }, terrain: { id: 0, glyph: '.' },
  furniture: { id: 1, glyph: 'b' }, contents: {} });

/// A direction prompt changes the mobile HUD height. Until the next
/// frame, clicking the stretched image must still pick the visible tile.
test('a canvas resize before repaint preserves the displayed hit targets', () => {
  for (const projection of ['square', 'isometric']) {
    const rect = { left: 3, top: 8, width: 568, height: 180 };
    const canvas = { getContext: () => ({}), getBoundingClientRect: () => rect };
    const renderer = new MapRenderer(canvas);
    renderer.viewport = new Viewport({ projection, width: 32, focus: { x: 90, y: 74 },
      rect: { x: 0, y: 0, w: 568, h: 262 } });
    renderer.mapSize = { width: 240, height: 240 };
    for (const at of [{ x: 91, y: 74 }, { x: 89, y: 73 }, { x: 90, y: 74 }]) {
      const tile = renderer.viewport.square(at);
      const pick = renderer.pickClient(rect.left + tile.x + tile.w / 2,
        rect.top + (tile.y + tile.h / 2) * rect.height / 262);
      assert.deepEqual(pick, at);
    }
    rect.width = 0;
    assert.equal(renderer.pickClient(0, 0), null);
  }
});

/// Bind the two mouse buttons to the displayed scene and preserve touch
/// movement. Old campaigns do not have a window or a scenario mouse mode.
test('scenario clicks identify their map, turn, mode and route intent', () => {
  const scene = edge('bn/start', 120, 120, [-60, 30], -1);
  const state = { map: true, mode: 'move', action: 34, scene };
  const at = { x: 121, y: 120 };
  const mouse = { button: 0, pointerType: 'mouse' };
  const expected = { cmd: 'map_click', origin: [-60, 30, -1], at: [121, 120], action: 34,
    mode: 'move', button: 'primary', travel: true };
  assert.deepEqual(mapClickCommand(state, at, mouse, 'bn'), expected);
  assert.deepEqual(mapClickCommand(state, at, { ...mouse, button: 2 }, 'bn'),
    { ...expected, button: 'secondary', travel: false });
  for (const mode of ['aim', 'panel', 'open', 'close']) {
    assert.deepEqual(mapClickCommand({ ...state, mode }, at, mouse, 'bn'), { ...expected, mode, travel: false });
  }
  assert.equal(mapClickCommand(state, at, { ...mouse, pointerType: 'touch' }, 'bn').travel, false);
  assert.equal(mapClickCommand(state, at, mouse, 'crt').travel, false);
  assert.equal(mapClickCommand({ ...state, question: {} }, at, mouse, 'bn'), null);
  assert.deepEqual(mapClickCommand({ ...state, scene: {} }, at, mouse, 'bn'), { cmd: 'click', ...at, button: 'primary' });
});

// Travel east across an area seam and return diagonally across a corner.
// Both projections must paint the destination before the current zone changes.
test('scenario map uses continuous absolute squares for projection, texture and camera', () => {
  for (const projection of ['square', 'isometric']) {
    for (const fixed of [true, false]) {
      const renderer = new MapRenderer({
        getContext: () => ({}), getBoundingClientRect: () => ({ left: 0, top: 0 }),
      });
      const wire = new SceneReconstructor();
      const initial = edge('bn/start', 179, 179, [-180, -180]);
      initial.cells = [shown(179, 179), shown(180, 179), shown(180, 180)];
      const first = wire.apply(initial);
      renderer.trackCamera(first, fixed, 5);
      const here = first.player.at;
      const adjacent = { x: 180, y: 179 };
      const texture = renderer.tileVariant(adjacent);
      const view = new Viewport({ projection, width: 32, focus: here, rect: { x: 0, y: 0, w: 400, h: 240 } });
      const positions = view.visible(first.width, first.height, 32);
      const layer = buildRenderLayers(first, positions, view, [0, 0], () => true, first.cellMap, null);
      const landing = layer.layers.filter(l => l.pos.x === 180 && l.pos.y === 179);
      assert.deepEqual(landing.map(l => l.kind), ['ground', 'objects']);
      assert.deepEqual(landing[0].data.at, adjacent);
      const rect = view.square(adjacent);
      assert.deepEqual(view.pick(rect.x + rect.w / 2, rect.y + rect.h / 2), adjacent);
      const next = wire.apply(edge('bn/east', 60, 179, [-60, -180]));
      renderer.viewport = view;
      renderer.mapSize = { width: first.width, height: first.height };
      const pick = scene => renderer.pickClient(rect.x + rect.w / 2, rect.y + rect.h / 2, scene);
      assert.deepEqual(pick(first), adjacent);
      assert.deepEqual(pick(next), next.player.at);
      assert.equal(pick({ ...next, floor: 1 }), null);
      assert.equal(pick(edge('bn/far', 60, 60, [600, 600])), null);
      renderer.trackCamera(next, fixed, 10);
      assert.equal(renderer.motion, null);
      assert.deepEqual(renderer.lastFocus, next.player.at);
      assert.equal(renderer.tileVariant(next.player.at), texture);
      assert.deepEqual(renderer.anchor, { x: 59, y: 179 });
      renderer.trackCamera(edge('bn/south', 179, 60, [-180, -60]), fixed, 150);
      assert.equal(renderer.motion, null);
      assert.deepEqual(renderer.lastFocus, { x: 179, y: 60 });
      assert.deepEqual(renderer.anchor, { x: 179, y: 59 });
      renderer.trackCamera(edge('bn/roof', 179, 60, [-180, -60], 1), fixed, 160);
      assert.equal(renderer.motion, null);
      assert.deepEqual(renderer.anchor, { x: 179, y: 60 });
    }
  }
});

// Full zone resets carry over the appearance of a remembered tile. A newly
// hidden or removed tile must never retain actors, item data or a visible sprite.
test('edge memories follow the server mask across full and incremental snapshots', () => {
  const renderer = new MapRenderer({ getContext: () => ({}) });
  const wire = new SceneReconstructor();
  const source = edge('bn/start', 179, 120, [0, 0]);
  source.cells = [shown(179, 120), shown(180, 120), shown(181, 120)];
  renderer.rememberShownCells(wire.apply(source), 1);
  const second = edge('bn/east', 60, 120, [120, 0]);
  second.cells = [{ seen: 'memory', at: { x: 59, y: 120 }, glyph: 'b' }, shown(60, 120)];
  const current = wire.apply(second);
  renderer.rememberShownCells(current, 2);
  assert.equal(current.cellMap.has(packTileKey(61, 120)), false);
  const memory = renderer.zoneMemory('bn/east', 0);
  assert.equal(memory.get(packTileKey(59, 120)).furniture.name, 'f_shrub');
  assert.equal(memory.has(packTileKey(61, 120)), false);
  const update = wire.apply({ ...second, delta: true, cells: [], removed: [[59, 120]] });
  renderer.rememberShownCells(update, 3);
  assert.equal(memory.has(packTileKey(59, 120)), false);
  assert.equal(update.cellMap.has(packTileKey(59, 120)), false);
  assert.equal(update.window.padding, 60);
});

// Resume with the compact full-frame format and then cross the seam. New
// terrain and memory updates must replace the original cells exactly once.
test('full window memory survives a reconnect and later removal without overriding shown squares', () => {
  const wire = new SceneReconstructor();
  const scene = edge('bn/start', 179, 120, [0, 0]);
  scene.cells = [shown(179, 120)];
  scene.mem = [[0, 0, '木'], [239, 239, '#'], [179, 120, 'x'], [-1, 0, '#'], [240, 0, '#'], [0, 0, '2'], [1, 0, 5]];
  const first = wire.apply(scene);
  assert.equal(first.cellMap.size, 3);
  assert.equal(first.cells.length, 3);
  assert.equal(first.changedCells.length, 3);
  assert.equal(first.mem, undefined);
  assert.equal(first.cellMap.get(packTileKey(179, 120)).seen, 'shown');
  assert.deepEqual(first.cellMap.get(packTileKey(0, 0)), { seen: 'memory', at: { x: 0, y: 0 }, glyph: '木' });
  const next = wire.apply({ ...scene, delta: true, cells: [shown(0, 0)], mem: [[179, 120, 'b']], removed: [[239, 239]] });
  assert.equal(next.cellMap.size, 2);
  assert.equal(next.cellMap.get(packTileKey(179, 120)).seen, 'memory');
  assert.equal(next.cellMap.get(packTileKey(0, 0)).seen, 'shown');
  assert.equal(next.cellMap.has(packTileKey(239, 239)), false);
});

// The browser clears a pointer when changing screens or moving the cursor.
// The previous response must stay hidden even at the same action id.
test('scenario look follows the cursor through both margins and ignores late inspection replies', () => {
  const old = { x: -1, y: 119 };
  const scene = edge('bn/start', 179, 120, [3948, 6300]);
  const snapshot = { action: 66, map: true, mode: 'panel', list: { id: 'look' }, scene };
  const state = { snapshot, role: 'player' };
  const els = { lookOverlay: {}, inspectCoords: {}, inspectText: {} };
  for (const x of [179, 180, 181, 59, 0]) {
    scene.focus = { x, y: 120 };
    assert.deepEqual(inspectTarget(snapshot, state.role, old), scene.focus);
    assert.deepEqual(inspectTarget(snapshot, state.role, null), scene.focus);
    renderSidebar(els, state);
    assert.equal(els.lookOverlay.hidden, true);
    state.inspectState = { ...scene.focus, text: 'grass' };
    renderSidebar(els, state);
    assert.equal(els.lookOverlay.hidden, false);
    assert.equal(els.inspectCoords.textContent, x + ',120');
    assert.equal(els.inspectText.textContent, 'grass');
  }
});

// The scenario-only override must not expose an extra inspection panel
// to a spectator or change the controls for aiming and other prompts.
test('look inspection leaves viewers, other cursors and legacy scenes alone', () => {
  const hovered = { x: 12, y: 10 };
  const scene = { ...edge('bn/start', 179, 120, [3948, 6300]), focus: { x: 180, y: 120 } };
  const look = { map: true, mode: 'panel', list: { id: 'look' }, scene };
  const els = { lookOverlay: {} };
  assert.equal(inspectTarget({ ...look, scene: null }, 'player', hovered), null);
  for (const [role, snapshot] of [
    ['watch', look], [undefined, look], ['player', { ...look, scene: { ...scene, window: null } }],
    ['player', { ...look, list: { id: 'examine' } }], ['player', { ...look, list: { id: 'zones' } }],
    ['player', { ...look, list: { id: 'listitems' } }],
  ]) {
    assert.equal(lookCursorFocus(snapshot, role), null);
    assert.deepEqual(inspectTarget(snapshot, role, hovered), hovered);
    renderSidebar(els, { role, snapshot, inspectState: { ...scene.focus, text: 'grass' } });
    assert.equal(els.lookOverlay.hidden, true);
  }
  for (const modal of [{ map: false }, { question: {} }, { status: { slots: { selected: 0 } } }]) {
    const snapshot = { ...look, ...modal };
    assert.equal(lookCursorFocus(snapshot, 'player'), null);
    renderSidebar(els, { role: 'player', snapshot, inspectState: { ...scene.focus, text: 'grass' } });
    assert.equal(els.lookOverlay.hidden, true);
  }
  for (const mode of ['aim', 'move']) {
    const snapshot = { ...look, mode, list: null };
    assert.deepEqual(inspectTarget(snapshot, 'player', hovered), hovered);
    renderSidebar(els, { role: 'player', snapshot, inspectState: { ...hovered, text: 'grass' } });
    assert.equal(els.lookOverlay.hidden, false);
  }
});

/// A mouse preview can change the selected target across a seam. Commit it
/// with the following key, while the camera and the original data stay put.
test('a LOOK pointer supplies the square for details, travel, directions and zoom only in its own window', () => {
  const scene = edge('bn/start', 179, 119, [-180, 300], -1);
  const focus = { x: 179, y: 119 };
  const hover = { x: 182, y: 118 };
  const snapshot = { mode: 'panel', map: true, list: { id: 'look' }, scene: { ...scene, focus } };
  const pointed = (key, role = 'player', target = hover) =>
    pointedLookCommand(snapshot, role, target, { cmd: 'press', key });
  assert.deepEqual(inspectTarget(snapshot, 'player', hover), hover);
  for (const [key, expected] of [['right', '6'], ['enter', '.'], ...[...'efvT. <>'].map(char => [{ char }, char])]) {
    assert.deepEqual(pointed(key), { cmd: 'look_at', origin: [-180, 300, -1], at: [182, 118], key: expected });
    assert.deepEqual(pointed(key, 'watch'), { cmd: 'press', key });
    assert.deepEqual(pointed(key, 'player', focus), { cmd: 'press', key });
  }
  for (const target of [null, { x: 1.1, y: 4 }, { x: 240, y: 1 }, { x: 6, y: -1 }]) {
    assert.deepEqual(pointed({ char: 'e' }, 'player', target), { cmd: 'press', key: { char: 'e' } });
  }
  for (const key of ['esc', { char: '0' }, { char: 'Q' }]) assert.deepEqual(pointed(key), { cmd: 'press', key });
  const els = { lookOverlay: {}, inspectCoords: {}, inspectText: {} };
  const draw = at => renderSidebar(els, {
    snapshot, role: 'player', hovered: hover, inspectState: { ...at, text: 'stone' },
  });
  draw(focus);
  assert.equal(els.lookOverlay.hidden, true);
  draw(hover);
  assert.equal(els.lookOverlay.hidden, false);
  assert.equal(els.inspectCoords.textContent, '182,118');
  assert.deepEqual(snapshot.scene.focus, focus);
});

/// The floor keys only move the camera. Keep the player at their real level
/// and prevent a remembered tile on another floor from starting a walk.
test('LOOK floor keys work independently of travel and never paint a duplicate avatar', () => {
  const scene = edge('bn/start', 100, 99, [120, 240], -1);
  scene.window.look_dz = -1;
  scene.focus = { ...scene.player.at };
  const snapshot = { mode: 'panel', map: true, list: { id: 'look' }, scene, overmap_mini: { kind: 'scenario' } };
  const key = k => translateDomKey({ key: k }, snapshot, { keymap: 'bn' });
  for (const [name, char] of [['PageUp', '<'], ['PageDown', '>'], ['<', '<'], ['>', '>']]) {
    assert.deepEqual(key(name).command, { cmd: 'press', key: { char } });
  }
  assert.equal(key('T')?.command, undefined);
  const els = { lookOverlay: {}, inspectCoords: {} };
  renderSidebar(els, { snapshot, role: 'player', inspectState: { ...scene.focus, text: 'Out of sight' } });
  assert.equal(els.inspectCoords.textContent, '100,99,-1');
  const view = new Viewport({ projection: 'square', width: 32, focus: scene.focus, rect: { x: 0, y: 0, w: 400, h: 240 } });
  const layers = () => buildRenderLayers(scene, [], view, [0, 0], () => true, new Map(), null).layers;
  assert.equal(layers().length, 0);
  delete scene.window.look_dz;
  assert.deepEqual(layers().map(l => l.kind), ['player']);
});

/// A guess may only cross open ground in plain sight. Put one obstacle at a
/// time on the next square but one and expect the survivor in front of it.
test('steps ahead stop before anything that is not open ground', () => {
  const renderer = new MapRenderer({ getContext: () => ({}) });
  const street = (extra = {}, at4 = {}) => {
    const scene = { ...edge('bn/start', 2, 0, [0, 0]), ids: ['t_street', 't_wall', 'f_chair', 'f_shelf'],
      looks: { t_street: { color: 7, walk: true }, t_wall: { color: 7 }, f_chair: { color: 7, walk: true }, f_shelf: { color: 7 } },
      cells: [2, 3, 4, 5].map(x => ({ seen: 'shown', at: { x, y: 0 }, terrain: { id: 0, glyph: '.' }, ...(x === 4 ? at4 : {}) })),
      ...extra };
    const read = new SceneReconstructor().apply(scene);
    renderer.lastRememberedScene = null;
    renderer.rememberShownCells(read, null);
    return read;
  };
  const reach = scene => renderer.walkAhead(scene, [[1, 0], [1, 0], [1, 0]]).x;
  assert.equal(reach(street()), 5);
  assert.equal(reach(street({}, { furniture: { id: 2, glyph: '#' } })), 5);
  for (const cell of [
    { terrain: { id: 1, glyph: '#' } }, { furniture: { id: 3, glyph: '#' } }, { seen: 'memory', glyph: '.' },
    { contents: { vehicle: {} } }, { contents: { trap: {} } }, { contents: { field: {} } },
  ]) assert.equal(reach(street({}, cell)), 3, JSON.stringify(cell));
  for (const kind of ['monsters', 'npcs']) assert.equal(reach(street({ [kind]: [{ at: { x: 4, y: 0 } }] })), 3, kind);
  const aboard = street();
  aboard.cellMap.get(packTileKey(2, 0)).contents = { vehicle: {} };
  assert.equal(reach(aboard), 2);
});

/// At night most of the way is out of sight, but the browser has seen it. Show
/// a street, then only remember it. The survivor may walk ahead up to a wall,
/// a parked car or a square that this browser never saw.
test('steps ahead cross squares that were seen before', () => {
  const renderer = new MapRenderer({ getContext: () => ({}) });
  const reader = new SceneReconstructor();
  const base = { ...edge('bn/start', 0, 0, [0, 0]), width: 9, ids: ['t_street', 't_wall'],
    looks: { t_street: { color: 7, walk: true }, t_wall: { color: 7 } } };
  const reach = way => {
    const at = x => ({ x, y: 0 });
    renderer.resetMemory();
    reader.reset();
    const cells = way.map((extra, x) => extra && { seen: 'shown', at: at(x), terrain: { id: 0, glyph: '.' }, ...extra });
    renderer.rememberShownCells(reader.apply({ ...base, cells: cells.filter(Boolean) }), 1);
    const night = reader.apply({ ...base, delta: true, ids: undefined, cells: [], mem: way.map((_, x) => [x, 0, '.']).slice(1) });
    renderer.rememberShownCells(night, 2);
    return renderer.walkAhead(night, [[1, 0], [1, 0], [1, 0], [1, 0]]).x;
  };
  assert.equal(reach([{}, {}, {}, {}, {}]), 4);
  assert.equal(reach([{}, {}, {}, { terrain: { id: 1, glyph: '#' } }, {}]), 2);
  assert.equal(reach([{}, {}, { contents: { vehicle: { id: 0, glyph: 'o' } } }, {}, {}]), 1);
  assert.equal(reach([{}, {}, {}, null, {}]), 2);
});

/// A page that opens later never saw the squares that the survivor remembers.
/// Only their letters came, so a brick wall became a plain one. Send a kind
/// with one square and with a group, and expect these pictures. Memory entries
/// carrying a vehicle keep it; one omitting a vehicle clears any stale ghost
/// once the server forgets it behind a bulkhead (#291).
test('remembered squares bring their ground and furniture', () => {
  const renderer = new MapRenderer({ getContext: () => ({}) });
  const reader = new SceneReconstructor();
  const base = { ...edge('bn/start', 0, 0, [0, 0]), width: 9, ids: ['t_brick_wall', 't_floor', 'f_oven'] };
  const at = (x) => renderer.zoneMemory('bn/start', 0).get(packTileKey(x, 0));
  const wall = { id: 0, glyph: '#', links: 10 };
  const floor = { id: 1, glyph: '.' };
  const mem = [['#', [1, -1], wall], [3, 0, 'O', floor, { id: 2, glyph: 'O' }], [4, 0, '.']];
  renderer.rememberShownCells(reader.apply({ ...base, cells: [], mem }), 1);
  for (const x of [1, 2]) assert.deepEqual(at(x).terrain, { name: 't_brick_wall', links: 10, glyph: '#' });
  assert.equal(at(3).furniture.name, 'f_oven');
  assert.equal(at(4), undefined);
  const step = (action, change) => renderer.rememberShownCells(
    reader.apply({ ...base, delta: true, ids: undefined, cells: [], ...change }), action);
  const veh = { facing: 'west', part: 2, looks: [], glyph: 'o', color: 8, seed: 3 };
  const car = { seen: 'shown', at: { x: 5, y: 0 }, terrain: floor, contents: { vehicle: veh } };
  step(2, { cells: [car] });
  step(3, { mem: [[5, 0, 'o', floor, null, veh]] });
  assert.ok(at(5).vehicle);
  step(4, { mem: [[5, 0, '.', floor]] });
  assert.equal(at(5).terrain.name, 't_floor');
  assert.equal(at(5).vehicle, null);
  step(5, { mem: [[5, 0, 'o', floor, null, veh]] });
  assert.ok(at(5).vehicle);
  step(6, { mem: [[5, 0, '#', wall]] });
  assert.equal(at(5).terrain.name, 't_brick_wall');
  assert.equal(at(5).vehicle, null);
});

/// The server sends a 0 for ground that the page has. Let a square with an oven
/// and two of plain floor fall out of view, and expect their ground and
/// furniture back, but nothing for a square that the page never had.
test('a remembered square keeps the ground that was sent before', () => {
  const reader = new SceneReconstructor();
  const base = { ...edge('bn/start', 0, 0, [0, 0]), width: 9, ids: ['t_floor', 'f_oven'] };
  const floor = { id: 0, glyph: '.', links: 5 };
  const oven = { id: 1, glyph: 'O' };
  const shown = (x, furniture) => ({ seen: 'shown', at: { x, y: 0 }, terrain: floor, ...furniture, contents: {}, dim: true });
  reader.apply({ ...base, cells: [shown(1, { furniture: oven }), shown(2), shown(3)] });
  const { changedCells } = reader.apply({ ...base, delta: true, ids: undefined, cells: [],
    mem: [[1, 0, 'O', 0], ['.', [2, -1], 0], [7, 0, '#', 0]] });
  const past = (x, glyph, kind) => ({ seen: 'memory', at: { x, y: 0 }, glyph, ...kind });
  assert.deepEqual(changedCells, [past(1, 'O', { terrain: floor, furniture: oven }),
    past(2, '.', { terrain: floor }), past(3, '.', { terrain: floor }), past(7, '#')]);
});

/// In weak light a wall comes into view square by square, and each square joins
/// only what is in view with it. Such a wall stayed in pieces until the page was
/// loaded again. Show a square alone, let it fall out of sight with the joints
/// that the server then sends, and expect these joints and the old mark.
test('remembered walls join the squares that were seen before', () => {
  const renderer = new MapRenderer({ getContext: () => ({}) });
  const reader = new SceneReconstructor();
  const base = { ...edge('bn/start', 0, 0, [0, 0]), width: 9, ids: ['t_brick_wall', 'f_bench', 'fd_blood'] };
  const wall = (links) => ({ id: 0, glyph: '#', links });
  const bench = (links) => ({ id: 1, glyph: '=', links });
  const shown = { seen: 'shown', at: { x: 2, y: 0 }, terrain: wall(0), furniture: bench(0), contents: { field: { id: 2, glyph: '%' } } };
  renderer.rememberShownCells(reader.apply({ ...base, cells: [shown] }), 1);
  renderer.rememberShownCells(reader.apply({ ...base, delta: true, ids: undefined, cells: [],
    mem: [[2, 0, '=', wall(10), bench(2)]] }), 2);
  const past = renderer.zoneMemory('bn/start', 0).get(packTileKey(2, 0));
  assert.deepEqual([past.terrain.links, past.furniture.links, past.marks.names], [10, 2, ['fd_blood']]);
  assert.equal(past.told, undefined);
});

/// The queue holds what the server has not answered. Steps after another
/// command stay out of the picture, and so does everything after a stall.
test('only confirmed kinds of steps count as steps ahead', () => {
  let now = 0;
  const queue = new Unanswered(() => now);
  assert.deepEqual(commandStep({ cmd: 'press', key: 'up' }), [0, -1]);
  assert.deepEqual(commandStep({ cmd: 'press', key: { char: 'n' } }), [1, 1]);
  assert.equal(commandStep({ cmd: 'press', key: { char: 'toString' } }), null);
  assert.equal(commandStep({ cmd: 'panel', id: 'look' }), null);
  queue.sent([1, 0]);
  queue.sent(null);
  queue.sent([1, 0]);
  assert.deepEqual(queue.steps(), [[1, 0]]);
  queue.answered(true);
  assert.deepEqual(queue.steps(), []);
  assert.equal(queue.next(), null);
  queue.answered(null);
  assert.deepEqual(queue.steps(), [[1, 0]]);
  now = 6000;
  assert.deepEqual([queue.steps(), queue.count, queue.walking], [[], 0, false]);
  // Crossing into the next area renames the square but does not move it.
  assert.equal(mapSquare({ window: { origin: [0, 0] }, player: { at: { x: 180, y: 5 } } }),
    mapSquare({ window: { origin: [120, 0] }, player: { at: { x: 60, y: 5 } } }));
});

/// A direction key drives a car, moves the LOOK cursor or answers a question.
test('only a survivor on foot walks ahead', () => {
  const free = { map: true, mode: 'move', hud: { pace: { by: 'walking' } }, scene: {} };
  assert.equal(walksFreely(free), true);
  for (const change of [
    { mode: 'panel' }, { map: false }, { question: {} }, { list: { id: 'look' } }, { grabbed: 'zombie' },
    { hud: { pace: { by: 'driving' } } }, { hud: { pace: { by: 'passenger' } } }, { hud: { ...free.hud, finished: true } },
    { status: { route: { moving: true } } }, { status: { slots: { selected: 0 } } }, { scene: { window: { look_dz: 1 } } },
  ]) assert.equal(walksFreely({ ...free, ...change }), false, JSON.stringify(change));
});

/// The server names the parts it left out. Take them from the last frame.
test('repeated parts of a frame come from the previous one', () => {
  const last = { actions: [1], overmap_mini: { kind: 'scenario' }, secret: 1 };
  assert.deepEqual(restoreRepeats({ action: 2, same: ['actions', 'overmap_mini', 'secret'] }, last),
    { action: 2, actions: [1], overmap_mini: { kind: 'scenario' } });
  assert.deepEqual(restoreRepeats({ actions: [2] }, last), { actions: [2] });
});

/// The server names squares of one look together. Take a frame of single
/// entries and the same frame in groups, and expect the same map from both.
/// A list from a broken server must stop at the edge of the map.
test('squares named together equal squares named one by one', () => {
  const floor = { terrain: { id: 0, glyph: '.' }, contents: {} };
  const base = { zone: 'z', floor: 0, width: 5, height: 3, ids: ['t_floor'], player: { at: { x: 0, y: 0 } }, window: { origin: [0, 0] } };
  const at = [[3, 0], [4, 0], [0, 1], [2, 2]];
  const read = frame => new SceneReconstructor().apply({ ...base, ...frame }).cellMap;
  const alone = read({ cells: at.map(([x, y]) => ({ seen: 'shown', at: { x, y }, ...floor })), mem: [[1, 1, '#'], [2, 1, '#']] });
  const together = read({ cells: [{ ...floor, squares: [3, -2, 7] }], mem: [['#', [6, -1]]] });
  const sorted = map => [...map].sort(([a], [b]) => a - b);
  assert.equal(together.size, 6);
  assert.deepEqual(sorted(together), sorted(alone));
  assert.equal(alikeSquares([0, -1e12], 5, 3).length, 15);
  assert.deepEqual(alikeSquares([14, 1, -3], 5, 3), [{ x: 4, y: 2 }]);
  for (const bad of [null, 'x', [1.5], [NaN]]) assert.deepEqual(alikeSquares(bad, 5, 3), []);
});

/// An auto-walk sends strides before the first reply. Each needs its own step
/// from the route, a door opens before it is entered, and any other command
/// on its way must hold back the next stride.
test('strides ahead follow the route of the last reply', () => {
  const at = (x, y) => ({ x, y });
  const walk = { map: true, mode: 'move', hud: { pace: { by: 'walking' } }, scene: { player: { at: at(5, 5) } },
    status: { route: { moving: true, steps: [at(6, 5), at(7, 6), at(7, 6), at(9, 6)] } } };
  assert.deepEqual([0, 1, 2, 3, 4, Infinity].map(n => strideStep(walk, n)), [[1, 0], [1, 1], null, null, null, null]);
  assert.equal(strideStep({ ...walk, status: {} }, 0), null);
  assert.equal(onFoot(walk), true);
  assert.equal(walksFreely(walk), false);
  const queue = new Unanswered(() => 0);
  assert.equal(queue.strides, 0);
  queue.sent([1, 0], true);
  queue.sent([1, 1], true);
  assert.deepEqual([queue.strides, queue.steps()], [2, [[1, 0], [1, 1]]]);
  queue.sent(null);
  assert.equal(queue.strides, null);
  for (let i = 0; i < 3; i += 1) queue.answered(null);
  assert.equal(queue.strides, 0);
});

/// From the air the ground fills the frame, so later frames name only what
/// changed. Send a row of ground, nothing, one new square with two hidden ones
/// and a new floor. The browser must hold what a full frame would show, and
/// keep the same list while nothing changes, because the map caches it.
test('ground below is kept between frames', () => {
  const wire = new SceneReconstructor();
  const frame = extra => ({ ...edge('bn/start', 2, 0, [0, 0]), width: 10, height: 10, ids: ['t_grass'], cells: [], ...extra });
  const ground = { depth: 2, terrain: { id: 0, glyph: '.' } };
  const at = scene => scene.below.map(b => `${b.at.x},${b.at.y},${b.depth}`).sort();
  const full = wire.apply(frame({ below: [{ ...ground, squares: [10, -3] }] }));
  assert.deepEqual(at(full), ['0,1,2', '1,1,2', '2,1,2', '3,1,2']);
  const same = wire.apply(frame({ delta: true }));
  assert.equal(same.below, full.below);
  const step = wire.apply(frame({ delta: true, below: [{ ...ground, depth: 1, at: { x: 0, y: 1 } }], below_removed: [12, -1] }));
  assert.deepEqual(at(step), ['0,1,1', '1,1,2']);
  assert.equal('below_removed' in step, false);
  assert.deepEqual(at(wire.apply(frame({}))), []);
});
