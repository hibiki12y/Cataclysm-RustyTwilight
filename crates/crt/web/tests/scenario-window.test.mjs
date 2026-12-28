import assert from 'node:assert/strict';
import test from 'node:test';

import { inspectTarget, lookCursorFocus, packTileKey, pointedLookCommand, SceneReconstructor, translateDomKey } from '../protocol.js';
import { renderSidebar } from '../panels.js';
import { buildRenderLayers, MapRenderer, Viewport } from '../renderer.js';

function edge(zone, x, y, origin, floor = 0) {
  return { zone, floor, width: 240, height: 240, window: { padding: 60, origin },
    ids: ['t_grass', 'f_shrub'], player: { at: { x, y } }, cells: [] };
}

const shown = (x, y) => ({ seen: 'shown', at: { x, y }, terrain: { id: 0, glyph: '.' },
  furniture: { id: 1, glyph: 'b' }, contents: {} });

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
  for (const modal of [{ map: false }, { question: {} }, { lesson: {} }, { status: { slots: { selected: 0 } } }]) {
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
