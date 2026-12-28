import assert from 'node:assert/strict';
import test from 'node:test';

import { inspectTarget, pointedLookCommand, translateDomKey } from '../protocol.js';
import { MapRenderer } from '../renderer.js';

const bounds = { left: 11, top: 23, width: 480, height: 320 };
const target = { x: 180, y: 119 };

function rendererFor(projection) {
  const ctx = {
    setTransform() {}, fillRect() {}, fillText() {},
    beginPath() {}, moveTo() {}, lineTo() {}, closePath() {}, stroke() {},
  };
  const renderer = new MapRenderer({
    getContext: () => ctx,
    getBoundingClientRect: () => bounds,
  });
  renderer.atlas = {
    projection, baseWidth: 32, baseHeight: 32, pixelScale: 1,
    margin: () => 0, draw: () => false,
  };
  return renderer;
}

function floorView(dz, playerFloor = 1) {
  const at = { x: 179, y: 120 };
  const window = { padding: 60, origin: [-180, 300] };
  if (dz) window.look_dz = dz;
  return {
    zone: 'bn/start', floor: playerFloor + dz, width: 240, height: 240,
    player: { at }, focus: at, window, cells: [],
  };
}

// V can point at a creature beyond the boundary without moving the avatar
// or losing the current pan. Check both projections and both camera modes.
test('V previews the selected square and leaves the original camera intact', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const scene = floorView(0);
      const paint = list => {
        renderer.render({ scene, map: !list, mode: list ? 'panel' : 'move', list },
          { fixedCamera, zoomIndex: 2, nowMs: 0 });
        return renderer.viewport.pick(bounds.width / 2, bounds.height / 2);
      };
      paint();
      renderer.pan = [64, -16];
      const prior = paint();
      const preview = at => paint({ id: 'listitems', nearby: { at } });
      assert.deepEqual(preview(target), target);
      assert.deepEqual(preview({ x: 207, y: 119 }), { x: 207, y: 119 });
      assert.deepEqual(preview({ x: -1, y: 119 }), prior);
      assert.deepEqual(preview(null), prior);
      assert.deepEqual(paint(), prior);
      assert.deepEqual(renderer.pan, [64, -16]);
      assert.deepEqual(renderer.lastFocus, scene.player.at);
    }
  }
});

// A pan can arrive between animation frames. Resolve its tile using the
// same camera projection as the canvas, then restore it at the new zoom.
test('LOOK starts once at the panned center and restores that view across zoom', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 2 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const scene = floorView(0);
      const paint = (ctrl, zoomIndex = 2) => {
        renderer.render({ scene: ctrl, map: true, mode: 'move' }, { fixedCamera, zoomIndex, nowMs: 0 });
        return renderer.viewport.pick(bounds.width / 2, bounds.height / 2);
      };
      const home = paint(scene);
      renderer.pan = [32, 0];
      const at = renderer.lookStart(scene, fixedCamera, 32);
      assert.deepEqual(at, { x: home.x - 1, y: home.y - (projection === 'isometric' ? 1 : 0) });
      assert.deepEqual(paint(scene), at);
      renderer.setLookCursor(true, at);
      renderer.setLooking(true, 32);
      renderer.centerLook(at);
      assert.deepEqual(paint({ ...scene, focus: at }), at);
      renderer.zoomLook(at);
      assert.deepEqual(paint({ ...scene, focus: at }, 3), at);
      renderer.setLookCursor(false, null);
      renderer.setLooking(false, 64);
      assert.deepEqual(paint(scene, 3), at);
      renderer.pan = [65536, 0];
      assert.equal(renderer.lookStart(scene, fixedCamera, 64).x, 0);
      assert.equal(renderer.lookStart({ ...scene, window: null }, fixedCamera, 64), null);
    }
  }
});

// Hover, clicks and taps all use pickClient. Exercise the real viewport
// on either side of a floor change, including the gap before the next paint.
test('LOOK picks only the rendered floor and keeps the camera on the survivor’s floor', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1.5 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const paint = scene => renderer.render({ scene, map: true, mode: 'panel' },
        { fixedCamera, zoomIndex: 2, nowMs: 0 });
      const pick = scene => {
        const rect = renderer.viewport.square(target);
        return renderer.pickClient(bounds.left + rect.x + rect.w / 2,
          bounds.top + rect.y + rect.h / 2, scene);
      };
      let last = floorView(0);
      paint(last);
      renderer.pan = [12, -8];
      renderer.setLooking(true, 32);
      for (const dz of [-1, -2, 1, 0]) {
        const scene = floorView(dz);
        assert.equal(pick(scene), null, 'server changed floors before the canvas repainted');
        paint(scene);
        assert.deepEqual(pick(scene), target);
        assert.equal(pick(last), null, 'a click from the previous floor must not carry over');
        assert.deepEqual(renderer.pan, [12, -8]);
        assert.equal(renderer.floor, 1);
        const snapshot = { scene, map: true, mode: 'panel', list: { id: 'look' } };
        assert.deepEqual(inspectTarget(snapshot, 'player', pick(scene)), target);
        assert.deepEqual(pointedLookCommand(snapshot, 'player', pick(scene), { cmd: 'key', key: 'e' }),
          { cmd: 'look_at', origin: [-180, 300, scene.floor], at: [180, 119], key: 'e' });
        const across = { ...scene, zone: 'bn/east', window: { ...scene.window, origin: [-60, 300] } };
        assert.deepEqual(pick(across), { x: 60, y: 119 }, 'same-floor area crossing');
        if (dz) assert.equal(pick(floorView(0, scene.floor)), null, 'stairs changed the physical floor');
        last = scene;
      }
      renderer.setLooking(false, 32);
      assert.deepEqual(renderer.pan, [12, -8]);
      renderer.resetMemory();
      assert.equal(renderer.pickClient(251, 183, last), null, 'reconnect before the first paint');
      paint(last);
      assert.deepEqual(pick(last), target);
    }
  }
});

/// LOOK uses separate coordinates for the camera and the mouse. Render the
/// actual view on each reply, including a covered map and two inputs in flight.
test('LOOK moves the camera only by the accepted scroll after a mouse preview', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const scene = floorView(0);
      const home = scene.player.at;
      const pointer = { x: home.x + 5, y: home.y - 1 };
      const snapshot = { mode: 'panel', map: true, list: { id: 'look' }, scene, overmap_mini: { kind: 'scenario' } };
      const paint = () => {
        renderer.render(snapshot, { fixedCamera, zoomIndex: 2, nowMs: 0 });
        return renderer.viewport.pick(bounds.width / 2, bounds.height / 2);
      };
      const send = (key, hover = null) => {
        const { command } = translateDomKey({ key }, snapshot, { keymap: 'bn' });
        renderer.queueLookInput(pointedLookCommand(snapshot, 'player', hover, command));
      };
      const reply = (point, dz = 0) => {
        snapshot.scene = { ...floorView(dz), focus: point };
        renderer.setLookCursor(true, point);
        return paint();
      };
      paint();
      renderer.setLooking(true, 32);
      renderer.setLookCursor(true, home);
      send('f', pointer);
      assert.deepEqual(paint(), home, 'the old snapshot is still on screen');
      assert.deepEqual(reply(pointer), home);
      send('PageUp', target);
      assert.deepEqual(reply(target, 1), home);
      send('PageDown', pointer);
      assert.deepEqual(reply(pointer), home);
      send('PageUp', target);
      renderer.setLookCursor(true, pointer, true);
      assert.deepEqual(paint(), home, 'an ignored pick cannot move the camera');
      for (const [key, id, at] of [['e', 'look', target], ['V', 'listitems', pointer]]) {
        send(key, at);
        snapshot.map = false;
        snapshot.list = { id, nearby: { at } };
        reply(null);
        send('Escape');
        snapshot.map = true;
        snapshot.list = { id: 'look' };
        assert.deepEqual(reply(at), home, key);
      }
      renderer.pan = [32, 0];
      const dragged = paint();
      send('ArrowRight', target);
      send('ArrowRight');
      assert.deepEqual(reply({ x: target.x + 3, y: target.y }),
        fixedCamera ? dragged : { x: dragged.x + 3, y: dragged.y });
      assert.deepEqual(reply({ x: target.x + 4, y: target.y }),
        fixedCamera ? dragged : { x: dragged.x + 4, y: dragged.y });
      assert.deepEqual(renderer.pan, [32, 0]);
      const edge = { x: 239, y: target.y };
      const prior = paint();
      send('ArrowRight', edge);
      assert.deepEqual(reply(edge), prior, 'clamped at the east edge');
      renderer.queueLookInput(pointedLookCommand(snapshot, 'player', pointer, { cmd: 'key', key: ' ' }));
      renderer.zoomLook(pointer);
      assert.deepEqual(paint(), pointer);
      renderer.zoomLook(edge);
      assert.deepEqual(paint(), pointer, 'held zoom before the pointer reply');
      assert.deepEqual(reply(pointer), pointer);
      renderer.pan = [64, -32];
      const peek = { x: home.x, y: home.y + 1 };
      send('0');
      assert.deepEqual(reply(peek), peek, 'the server restores the peek position');
      assert.deepEqual(renderer.pan, [0, 0]);
      send('Enter', pointer);
      renderer.setLookCursor(false, null);
      renderer.setLooking(false, 32);
      snapshot.scene = scene;
      assert.deepEqual(paint(), home);
      assert.equal(renderer.lookView, null);
    }
  }
});
