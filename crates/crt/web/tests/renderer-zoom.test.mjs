import assert from 'node:assert/strict';
import test from 'node:test';

import { BN_COLORS } from '../protocol.js';
import { MapRenderer, Viewport } from '../renderer.js';

const bounds = { x: 0, y: 0, w: 240, h: 160 };
const at = { x: 9, y: 8 };

function drawing(width, projection) {
  const fills = [];
  const strokes = [];
  let points;
  const ctx = {
    setTransform() {},
    fillRect(x, y, w, h) { fills.push({ x, y, w, h, color: this.fillStyle }); },
    beginPath() { points = []; },
    moveTo(x, y) { points.push([x, y]); },
    lineTo(x, y) { points.push([x, y]); },
    closePath() {}, fill() {},
    stroke() { strokes.push({ points, color: this.strokeStyle, width: this.lineWidth }); },
  };
  const renderer = new MapRenderer({
    getContext: () => ctx,
    getBoundingClientRect: () => ({ width: bounds.w, height: bounds.h }),
  });
  renderer.atlas = {
    projection, baseWidth: width, baseHeight: width, pixelScale: 1,
    margin: () => 0, draw: () => true, connected: () => false,
  };
  const view = new Viewport({ projection, focus: at, width, rect: bounds });
  return { renderer, fills, strokes, tile: view.square(at) };
}

// The corners of the isometric bounding box belong to neighboring squares.
// Check the centers of painted pixels against the actual ground diamond.
function inside(tile, rect) {
  const { x, y, w, h } = rect;
  const label = JSON.stringify({ tile, rect });
  assert.ok(w > 0 && h > 0 && x >= tile.x && y >= tile.y &&
    x + w <= tile.x + tile.w && y + h <= tile.y + tile.h, label);
  if (tile.w === tile.h) return;
  for (const px of [x + 0.5, x + w - 0.5]) {
    for (const py of [y + 0.5, y + h - 0.5]) {
      const dx = Math.abs((px - tile.x) / tile.w - 0.5);
      const dy = Math.abs((py - tile.y) / tile.h - 0.5);
      assert.ok(dx + dy <= 0.5, label);
    }
  }
}

// Use the actual monster and contents painters. Even a one-pixel indicator
// must distinguish low HP from full HP and a stack from a single item.
test('small map badges remain legible and fit their square or diamond', () => {
  const scene = { ids: ['rock', 'fd_smoke', 'mon_zombie'] };
  for (const projection of ['square', 'isometric']) {
    for (const width of [2, 3, 4, 5, 6, 7, 8, 9, 10, 11]) {
      const { renderer, fills, tile } = drawing(width, projection);
      const capture = paint => {
        fills.length = 0;
        paint();
        assert.ok(fills.length);
        for (const rect of fills) inside(tile, rect);
        return [...fills];
      };
      const monster = hp => capture(() => renderer.drawMonster(scene, at,
        { id: 2, burning: true }, tile, { hp, max_hp: 10 }));
      const full = monster(10).find(r => r.color === BN_COLORS.LGREEN);
      const low = monster(1).find(r => r.color === BN_COLORS.RED);
      assert.ok(full && low);
      assert.ok(full.w > low.w || (tile.w < 4 && projection === 'isometric'));
      const item = more_items => capture(() => renderer.drawContents(scene, at, { item: 0, more_items }, tile));
      assert.notDeepEqual(item(false), item(true));
      const pips = capture(() => renderer.drawContents(scene, at,
        { field: { id: 1, level: 3, tone: 'danger' } }, tile));
      if (projection === 'square' || width >= 6) assert.equal(pips.length, 3);
      capture(() => renderer.drawBody(scene, { id: 2, rises: true }, tile));
    }
  }
});

// Regular zoom keeps the outlined HP meter, all three field pips and the
// black-backed plus badge for a stack on both projections.
test('normal zoom retains the original badge sizes and positions', () => {
  const scene = { ids: ['rock', 'fd_smoke', 'mon_zombie'] };
  for (const projection of ['square', 'isometric']) {
    const { renderer, fills, tile } = drawing(32, projection);
    renderer.drawMonster(scene, at, { id: 2 }, tile, { hp: 10, max_hp: 10 });
    renderer.drawContents(scene, at, {
      item: 0, more_items: true, field: { id: 1, level: 3, tone: 'danger' },
    }, tile);
    assert.deepEqual(fills.map(r => [r.x - tile.x, r.y - tile.y, r.w, r.h]), [
      [7, tile.h - 5, 19, 4], [8, tile.h - 4, 17, 2],
      [24, tile.h - 5, 6, 3], [24, 1, 7, 7], [27, 2, 1, 5], [25, 4, 5, 1],
      [2, 2, 2, 2], [5, 2, 2, 2], [8, 2, 2, 2],
    ]);
  }
});

// Paint a full frame so the real viewport, sight line, target brackets,
// suggested route and server-supplied mark all use the same projected cell.
test('zoomed-out route, aim and server dots stay in the selected cell', t => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  const scene = {
    width: 16, height: 16, cells: [], player: { at: { x: 8, y: 8 } }, focus: { x: 10, y: 8 },
    marks: [{ at, shape: { dot: { size: 6 } } }],
  };
  for (const projection of ['square', 'isometric']) {
    for (const width of [2, 5, 8, 10, 32]) {
      const { renderer, fills, strokes } = drawing(width, projection);
      renderer.render({
        scene, mode: 'aim', aim: { blocked: true }, status: { route: { steps: [at], target: at } },
      }, { zoomIndex: 2, fixedCamera: false, nowMs: 0 });
      const tile = renderer.viewport.square(at);
      inside(tile, fills.find(r => r.color === BN_COLORS.RED));
      inside(tile, fills.find(r => r.color === BN_COLORS.WHITE));
      if (width < 32) {
        assert.equal(strokes.length, 0);
        for (const color of [BN_COLORS.LCYAN, BN_COLORS.YELLOW]) {
          const marks = fills.filter(r => r.color === color);
          assert.ok(marks.length);
          for (const rect of marks) inside(tile, rect);
        }
      } else {
        const route = strokes.find(r => r.color === BN_COLORS.LCYAN);
        const x = tile.x + tile.w / 2;
        const y = tile.y + tile.h / 2;
        assert.equal(route.width, 2);
        assert.deepEqual(route.points, [[x, y - 6], [x + 6, y], [x, y + 6], [x - 6, y]]);
      }
    }
  }
});
