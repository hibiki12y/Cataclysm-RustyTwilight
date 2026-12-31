import assert from 'node:assert/strict';
import test from 'node:test';

import { inspectTarget, nextZoom, pointedLookCommand, translateDomKey, zoomPixels } from '../protocol.js';
import { MapRenderer, reprojectPan } from '../renderer.js';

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

/// Pan with the bound keys, enlarge the map and walk east. Follow the
/// selected square across a seam, a chart visit and a moving aim target.
test('BN walking keeps the zoomed view offset until recentering or changing floors', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 2 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    const renderer = rendererFor(projection);
    const state = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
    let zoomIndex = 2;
    const width = () => zoomPixels(renderer.atlas, zoomIndex);
    const key = (key, snapshot = state) => translateDomKey({ key }, snapshot, { keymap: 'bn', projection });
    const paint = (scene, mode = 'move') => {
      renderer.render({ ...state, scene, mode }, { fixedCamera: false, zoomIndex, nowMs: 0 });
      return renderer.viewport.pick(bounds.width / 2, bounds.height / 2);
    };
    const here = floorView(0);
    const east = {
      ...here, zone: 'bn/east', window: { padding: 60, origin: [-60, 300] },
      player: { at: { x: 60, y: 120 } }, focus: null,
    };
    const moved = { ...here, player: { at: { x: 178, y: 120 } }, focus: null };
    const offset = scene => ({
      x: scene.player.at.x + 1, y: scene.player.at.y + (projection === 'isometric' ? 1 : 0),
    });
    assert.deepEqual(paint(moved), moved.player.at);
    renderer.panCamera(key('L').action, width());
    assert.deepEqual(paint(moved), offset(moved));
    const oldWidth = width();
    assert.equal(key('z').action, 'zoom_in');
    zoomIndex = nextZoom(zoomIndex, 1, 1);
    renderer.pan = reprojectPan(projection, renderer.pan, oldWidth, projection, width());
    assert.deepEqual(paint(here), offset(here), 'one step on the active map');
    assert.deepEqual(paint(east), offset(east), 'entering the neighboring map');
    assert.deepEqual(paint(here), offset(here), 'returning to the previous map');

    const chart = { ...state, mode: 'overmap', map: false };
    assert.deepEqual(key('z', chart).command, { cmd: 'press', key: { char: 'z' } });
    renderer.render(chart, { fixedCamera: false, zoomIndex, nowMs: 0 });
    assert.deepEqual(paint(here), offset(here));
    renderer.setLooking(true, width());
    const aim = { ...here, focus: target };
    renderer.setAiming(aim, false);
    renderer.moveAimView('aim_snap', aim);
    assert.deepEqual(paint(aim, 'aim'), target);
    const tracked = { ...aim, focus: { x: 181, y: 118 } };
    renderer.setAiming(tracked, false);
    assert.deepEqual(paint(tracked, 'aim'), tracked.focus);
    renderer.setLooking(false, width());
    renderer.setAiming(null, false);
    assert.deepEqual(paint(here), offset(here), 'tracking must not change the walking view');
    assert.equal(key(':').action, 'center_camera');
    renderer.centerCamera();
    assert.deepEqual(paint(here), here.player.at);
    renderer.panCamera(key('K').action, width());
    assert.notDeepEqual(paint(here), here.player.at);
    assert.deepEqual(paint(floorView(0, 2)), here.player.at, 'taking stairs resets the offset');
  }
});

/// Pan LOOK from a fractional drag on both projections, including
/// diagonal edge motion. Each move must be reversible at an odd width.
test('LOOK edge scrolling keeps the picked tile aligned on fixed and follow cameras', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1.5 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const scene = floorView(0);
      const home = scene.focus;
      const snapshot = { mode: 'panel', map: true, scene, list: { id: 'look' } };
      const paint = () => {
        renderer.render(snapshot, { zoomIndex: 5, zoomSteps: 2, fixedCamera, nowMs: 0 });
        return renderer.pickClient(bounds.left + bounds.width / 2, bounds.top + bounds.height / 2, scene);
      };
      paint();
      renderer.syncCursorCamera({ looking: true, trackLook: true, focus: home, width: 45, fixedCamera });
      renderer.pan = [2.5, -1.5];
      const at = paint();
      for (const [dx, dy] of [[2, 0], [0, -1], [1, -1], [-2, -2]]) {
        assert(renderer.scrollLook(scene, fixedCamera, 45, dx, dy));
        assert.deepEqual(paint(), {
          x: at.x + (projection === 'isometric' ? dx - dy : dx),
          y: at.y + (projection === 'isometric' ? dx + dy : dy),
        });
        assert.deepEqual(renderer.lookView.cursor, home);
        assert(renderer.scrollLook(scene, fixedCamera, 45, -dx, -dy));
        assert.deepEqual(paint(), at);
        assert.deepEqual(renderer.pan, [2.5, -1.5]);
      }
      renderer.syncCursorCamera({ looking: false, trackLook: false, focus: null, width: 45, fixedCamera });
      assert.deepEqual(paint(), home);
    }
  }
});

/// Interpolate through odd widths, then undo a one-square view shift at
/// a different zoom. Only the painted grid should use whole pixels.
test('isometric K and J cancel after repeated fine zooms in either direction', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1.5 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  const scene = floorView(0);
  const renderer = rendererFor('isometric');
  for (const steps of [2, 3, 4, 5, 6, 7]) {
    let zoomIndex = 2 * steps;
    const width = () => zoomPixels(renderer.atlas, zoomIndex, steps);
    const paint = () => {
      renderer.render({ scene, map: true, mode: 'move' },
        { fixedCamera: false, zoomIndex, zoomSteps: steps, nowMs: 0 });
      const tile = renderer.viewport.square(scene.player.at);
      assert(Number.isInteger(tile.x) && Number.isInteger(tile.y));
      assert.deepEqual(renderer.viewport.pick(tile.x + tile.w / 2, tile.y + tile.h / 2), scene.player.at);
      return tile;
    };
    const home = paint();
    for (const sign of [1, -1]) {
      const shift = sign > 0 ? 'pan_up' : 'pan_down';
      const undo = sign > 0 ? 'pan_down' : 'pan_up';
      const zoom = direction => {
        const before = width();
        zoomIndex = nextZoom(zoomIndex, steps, direction);
        renderer.pan = reprojectPan('isometric', renderer.pan, before, 'isometric', width());
      };
      renderer.panCamera(shift, width());
      for (let i = 0; i < steps; i++) {
        zoom(sign);
        paint();
      }
      renderer.panCamera(undo, width());
      assert.deepEqual(renderer.pan, [0, 0], 'opposite shift after ' + steps + ' steps');
      renderer.panCamera(shift, width());
      for (const direction of [sign, -sign]) {
        for (let i = 0; i < 4 * steps + 1; i++) {
          zoom(direction);
          assert.equal(renderer.pan[1], sign * width() / 2, 'held zoom through wraparound');
        }
      }
      for (let i = 0; i < steps; i++) zoom(-sign);
      renderer.panCamera(undo, width());
      assert.deepEqual(paint(), home);
    }
  }
});

/// A touch drag can end between tiles. Switch projections at a fractional
/// scale and return to the original view without discarding that precision.
test('changing tileset preserves the unrounded drag offset', () => {
  const renderer = rendererFor('square');
  const square = renderer.atlas;
  const iso = { ...square, projection: 'isometric' };
  renderer.pan = [17, -13];
  for (let i = 0; i < 4; i++) {
    renderer.setAtlas(iso, 5, 2);
    assert.deepEqual(renderer.pan, [2, -7.5]);
    renderer.setAtlas(square, 5, 2);
    assert.deepEqual(renderer.pan, [17, -13]);
  }
});

/// Without an absolute scenario window the original follow camera still
/// recenters after each step. Its fixed mode keeps its independent anchor.
test('legacy movement keeps its original follow and fixed camera behavior', () => {
  for (const fixed of [false, true]) {
    const renderer = rendererFor('square');
    const scene = { ...floorView(0), window: null, focus: null };
    renderer.trackCamera(scene, fixed, 0);
    renderer.panCamera('pan_down', 32);
    renderer.trackCamera({ ...scene, player: { at: target } }, fixed, 1);
    assert.deepEqual(renderer.pan, fixed ? [0, -32] : [0, 0]);
    assert.deepEqual(renderer.anchor, scene.player.at);
  }
});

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

/// A V creature can lead to LOOK and then directly to TARGET. Zoom in
/// LOOK, return to V and compare the center picked in TARGET with the
/// panned map before opening the list. Neither * nor Esc may lose it.
test('V restores the original map camera between creature LOOK and TARGET', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 2 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  for (const projection of ['square', 'isometric']) {
    for (const fixedCamera of [false, true]) {
      const renderer = rendererFor(projection);
      const home = floorView(0);
      const other = { x: target.x + 4, y: target.y - 3 };
      let zoomIndex = 2;
      const width = () => zoomPixels(renderer.atlas, zoomIndex);
      const draw = (id, at = null) => {
        const looking = id === 'look';
        const nearby = id === 'listitems';
        const aiming = id === 'aim';
        const scene = { ...home, focus: nearby ? null : at };
        const list = nearby ? { id, nearby: { at } } : looking ? { id } : null;
        renderer.syncCursorCamera({
          looking, trackLook: looking || nearby, focus: looking ? at : null, width: width(),
          aimScene: aiming ? scene : null, fixedCamera,
        });
        renderer.render({ mode: list ? 'panel' : id, list, map: !nearby, scene },
          { fixedCamera, zoomIndex, nowMs: 0 });
        return renderer.viewport.pick(bounds.width / 2, bounds.height / 2);
      };
      draw('move');
      renderer.panCamera('pan_right', width());
      renderer.panCamera('pan_right', width());
      const original = draw('move');
      assert.notDeepEqual(original, home.player.at);
      assert.deepEqual(draw('listitems', target), target);
      assert.deepEqual(draw('look', target), target);
      zoomIndex = nextZoom(zoomIndex, 1, 1);
      renderer.zoomLook(other);
      assert.deepEqual(draw('listitems', target), target);
      assert.deepEqual(draw('aim', target), original);
      renderer.moveAimView('aim_snap', { ...home, focus: target });
      assert.deepEqual(draw('aim', target), target);
      assert.deepEqual(draw('move'), original);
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
      assert.deepEqual(renderer.visiblePointer(snapshot.scene), pointer);
      assert.equal(renderer.visiblePointer(floorView(1)), null, 'zoom preview belongs to the original floor');
      const adjacent = { ...scene, window: { ...scene.window, origin: [-60, 300] } };
      assert.equal(renderer.visiblePointer(adjacent), null, 'the same local tile in a new area is a different square');
      renderer.zoomLook(edge);
      assert.deepEqual(paint(), pointer, 'held zoom before the pointer reply');
      assert.deepEqual(reply(pointer), pointer);
      assert.equal(renderer.visiblePointer(snapshot.scene), null, 'the acknowledged cursor owns the tile again');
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
