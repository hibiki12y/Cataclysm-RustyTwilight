// The animation of a blast: BN's order and timing, and the squares only.
import assert from 'node:assert/strict';
import test from 'node:test';
import { blastFrames, MapRenderer } from '../renderer.js';

const square = (cx, cy, r) => {
  const all = [];
  for (let y = cy - r; y <= cy + r; y += 1) for (let x = cx - r; x <= cx + r; x += 1) all.push([x, y]);
  return all;
};

// What: fragments fly before the pressure, which walks outward by 100 ms a
// square, and every fire ends. Why: BN's `init_event_queue` and `blast_tile`.
// How: read the frames of a grenade.
test('fragments come first and the fire walks outward', () => {
  const blast = {
    kind: 'fire', at: [10, 10], radius: 2, shards: 7, level: 3,
    squares: square(10, 10, 2), hits: square(10, 10, 7),
  };
  const frames = blastFrames(blast);
  assert.deepEqual(frames, blastFrames(blast), 'no frame may flicker');
  const of = (what) => frames.filter((it) => it.what === what);
  assert.equal(of('shard').length, 225);
  assert.equal(of('fire').length, 25);
  assert.ok(of('shard').every((it) => it.from <= 300));
  const start = (x, y) => of('fire').find((it) => it.x === x && it.y === y).from;
  assert.equal(start(10, 10), 350);
  assert.equal(start(12, 10), 550);
  assert.ok(of('fire').every((it) => it.to > it.from && it.to < 1500 && it.level === 3));
});

// What: a pulse is a ring without fire. Why: BN's `draw_explosion` in light
// blue for an EMP. How: the squares of one ring start together, all end at once.
test('a pulse widens as a ring', () => {
  const frames = blastFrames({ kind: 'emp', at: [5, 5], radius: 2, squares: square(5, 5, 2) });
  assert.equal(frames.length, 24);
  assert.ok(frames.every((it) => it.what === 'emp'));
  assert.deepEqual([...new Set(frames.map((it) => it.from))].sort((a, b) => a - b), [0, 70]);
  assert.deepEqual([...new Set(frames.map((it) => it.to))], [140]);
});

// What: running squares stay at their place while the window moves, lie under
// the creatures and end. Why: the next step shifts the map during the fire.
// How: start a blast, then lay it with another origin and a later time.
test('a running blast keeps its place under the creatures', () => {
  const renderer = Object.create(MapRenderer.prototype);
  renderer.blasts = [];
  const scene = (x) => ({ window: { origin: [x, 0] }, floor: 0, width: 30, height: 30 });
  renderer.startBlasts(scene(100), [{
    kind: 'fire', at: [10, 10], radius: 1, level: 1, squares: [[10, 10]],
  }], 1000);
  const view = { projection: 'square', square: (p) => ({ x: p.x, y: p.y, w: 1, h: 1 }) };
  const layers = [{ kind: 'ground' }, { kind: 'monster' }];
  assert.equal(renderer.layBlasts(scene(101), view, layers, 1060), true);
  assert.deepEqual(layers.map((it) => it.kind), ['ground', 'blast', 'monster']);
  assert.deepEqual(layers[1].pos, { x: 9, y: 10 });
  assert.equal(renderer.layBlasts({ ...scene(101), floor: 1 }, view, [], 1060), true);
  const later = [{ kind: 'monster' }];
  assert.equal(renderer.layBlasts(scene(101), view, later, 9000), false);
  assert.equal(later.length, 1);
});

// What: no blast starts for a player who asks for less motion. Why: the map
// stays still then, as with BN's option. How: start one with and without it.
test('a blast stays away with less motion', () => {
  const map = Object.assign(Object.create(MapRenderer.prototype), { blasts: [] });
  const blast = { kind: 'emp', at: [3, 3], radius: 1, squares: square(3, 3, 1) };
  map.startBlasts({}, [blast], 0, true);
  assert.equal(map.blasts.length, 0);
  map.startBlasts({}, [blast], 0);
  assert.equal(map.blasts.length, 8);
});

// What: the texts of a hit and of a place are drawn. Why: their font had no
// definition, so the first hit of a blast stopped the drawing of the map.
// How: draw both on a canvas that only keeps the words.
test('texts over the map have a font', () => {
  const drawn = [];
  const ctx = {
    save() {}, restore() {}, fillRect() {}, strokeRect() {},
    measureText: (text) => ({ width: text.length * 8 }),
    fillText: (text) => drawn.push([text, ctx.font]),
  };
  const map = Object.assign(Object.create(MapRenderer.prototype), { ctx });
  const place = { x: 0, y: 0, w: 32, h: 32 };
  map.drawCombatText({ at: [1, 1], side: 0, words: [{ text: '24', color: '#f00' }] }, { square: () => place });
  map.drawChartLabel(place, 'Town');
  assert.deepEqual([...new Set(drawn.map(([text]) => text))], ['24', 'Town']);
  assert.ok(drawn.every(([, font]) => /^16px .*monospace$/.test(font)));
});
