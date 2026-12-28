import assert from 'node:assert/strict';
import test from 'node:test';

import { inspectTarget, pointedLookCommand } from '../protocol.js';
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
