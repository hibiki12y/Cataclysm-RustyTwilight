import assert from 'node:assert/strict';
import test from 'node:test';

import { DEFAULT_TILESET, TileAtlas } from '../atlas.js';
import { MapRenderer } from '../renderer.js';

const DST = { x: 0, y: 0, w: 32, h: 32 };
const settle = () => new Promise((resolve) => setImmediate(resolve));

/** A pack of four sheets on a server whose pictures arrive when a test says so. */
async function pack(t, onPicture, versions = {}) {
  const names = ['large', 'middle', 'small', 'huge'];
  const sheets = names.map((id, fg) => ({ file: `${id}.png`, tiles: [{ id, fg }] }));
  const answers = {
    'tile_config.json': {
      tile_info: [{ width: 32, height: 32 }],
      'tiles-new': sheets,
    },
    'mod_tilesets.json': [],
    'sheet_sizes.json': { 'small.png': [32, 32], 'middle.png': [32, 63], 'large.png': [63, 63], 'huge.png': [63, 64] },
  };
  for (const [file, names] of Object.entries(versions)) answers['sheet_sizes.json'][file].push(...names);
  const { fetch, Image } = globalThis;
  t.after(() => Object.assign(globalThis, { fetch, Image }));
  globalThis.fetch = async (url) => ({ ok: true, status: 200, json: async () => answers[url.split('/').pop()] });
  const requests = [];
  globalThis.Image = class {
    set src(url) {
      const [file, again] = url.split('/').pop().split('?');
      [this.naturalWidth, this.naturalHeight] = answers['sheet_sizes.json'][file.replace('.webp', '.png')];
      requests.push({ file, again, arrive: () => this.onload(), fail: () => this.onerror() });
    }
  };
  return { atlas: await TileAtlas.load(DEFAULT_TILESET, { onPicture }), requests };
}

// What: a pack is ready before its pictures. Why: a first game waited for all
// 46 of them (#196). How: draw a tile whose sheet is missing, which must claim
// its place without a picture, and draw it again when the sheet is there.
test('a tile without its picture draws nothing, asks for the sheet and draws later', async (t) => {
  const told = [];
  const { atlas, requests } = await pack(t, (...news) => told.push(news));
  const drawn = [];
  const ctx = { drawImage: (image) => drawn.push(image) };
  assert.deepEqual(requests, []);

  assert.equal(atlas.draw(ctx, 'large', DST), true, 'no other tile may take the place');
  assert.equal(atlas.draw(ctx, 'large', DST), true);
  assert.equal(atlas.incomplete, true);
  assert.equal(atlas.pictures.waits, true);
  assert.deepEqual(drawn, []);
  assert.deepEqual(requests.map((it) => it.file), ['large.png'], 'one request for each sheet');

  requests[0].arrive();
  await settle();
  assert.deepEqual(told, [[true, undefined]]);
  assert.equal(atlas.pictures.waits, false, 'nobody waits for the other sheets');
  atlas.incomplete = false;
  assert.equal(atlas.draw(ctx, 'large', DST), true);
  assert.equal(drawn.length, 1);
  assert.equal(atlas.incomplete, false);
  assert.equal(atlas.draw(ctx, 'nothing', DST), false);
});

// What: the pictures that nobody asked for follow two at a time, the smallest
// first, and a tile in sight goes before them. Why: they share one line. How:
// start the rest, ask for the largest sheet and look at the requests.
test('the other pictures follow a few at a time and never before one in sight', async (t) => {
  const { atlas, requests } = await pack(t);
  const files = () => requests.map((it) => it.file);
  atlas.pictures.rest();
  assert.deepEqual(files(), ['small.png', 'middle.png']);
  atlas.draw({}, 'large', DST);
  assert.deepEqual(files(), ['small.png', 'middle.png', 'large.png']);
  requests[0].arrive();
  await settle();
  assert.deepEqual(files(), ['small.png', 'middle.png', 'large.png', 'huge.png']);
  for (const { arrive } of requests.slice(1)) arrive();
  await settle();
  assert.equal(atlas.pictures.left.size, 0);
  assert.ok(atlas.sheets.every((sheet) => sheet.image));
});

// What: no more than three pictures load at once. Why: a tunnel in front of the
// public server resets some of many large answers. How: draw all four sheets,
// which is one request more than allowed, and let the first picture arrive.
test('at most three pictures load at once', async (t) => {
  const { atlas, requests } = await pack(t);
  for (const id of ['large', 'middle', 'small', 'huge']) atlas.draw({}, id, DST);
  assert.equal(requests.length, 3);
  requests[0].arrive();
  await settle();
  assert.deepEqual(requests.map((it) => it.file), ['large.png', 'middle.png', 'small.png', 'huge.png']);
  assert.deepEqual([atlas.pictures.here, atlas.pictures.wanted], [1, 4]);
});

// What: a picture that fails is asked for again, and after three failures its
// tiles get a letter. Why: one lost answer must not leave a hole in the map.
// How: fail all requests for a sheet with a false clock.
test('a lost picture is asked for three times and then given up', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const told = [];
  const { atlas, requests } = await pack(t, (...news) => told.push(news));
  atlas.draw({}, 'small', DST);
  for (const wait of [500, 2000, 0]) {
    requests.at(-1).fail();
    await settle();
    t.mock.timers.tick(wait);
    await settle();
  }
  assert.deepEqual(requests.map((it) => it.again), [undefined, 'r=1', 'r=2'], 'past a broken answer in a cache');
  assert.match(told[0][1].message, /small\.png/);
  assert.equal(atlas.draw({}, 'small', DST), false, 'the letter of the tile may take its place');
});

// What: the address of a picture has the version of its content, and the small
// WebP goes before the PNG. Why: a cache in front of the server then keeps the
// picture over many releases (#197), and a browser that cannot read the WebP
// still gets its tiles. How: give one sheet both versions and one only that of
// the PNG, look at the requests, and let the WebP fail.
test('pictures come by version, as WebP first and then as PNG', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { atlas, requests } = await pack(t, undefined, { 'small.png': ['a1', 'b2'], 'huge.png': ['c3'] });
  for (const id of ['small', 'huge', 'large']) atlas.draw({}, id, DST);
  const asked = () => requests.map(({ file, again }) => [file, again]);
  assert.deepEqual(asked(), [['small.webp', 'v=b2'], ['huge.png', 'v=c3'], ['large.png', undefined]]);
  requests[0].fail();
  await settle();
  t.mock.timers.tick(500);
  await settle();
  assert.deepEqual(asked().at(-1), ['small.png', 'v=a1&r=1']);
  requests.at(-1).arrive();
  await settle();
  assert.equal(atlas.pictures.left.has('small.png'), false);
});

// What: the canvas never shows a frame with missing tiles. Why: a hole can hide
// a monster. How: count what the canvas shows while a new pack loads (the one
// before stays) and while a later frame lacks a picture (the last frame stays).
test('an incomplete frame stays off the canvas', (t) => {
  const { document } = globalThis;
  t.after(() => { globalThis.document = document; });
  let shown = '';
  let kept = '';
  const canvas = { width: 9, height: 9, getContext: () => ({
    setTransform() {}, drawImage: () => { shown = kept; },
  }) };
  globalThis.document = { createElement: () => ({ getContext: () => ({ drawImage: () => { kept = shown; } }) }) };
  const renderer = new MapRenderer(canvas);
  const make = (name) => ({ name, projection: 'square', baseWidth: 32, pixelScale: 1, incomplete: false,
    lacks: true, pictures: { left: new Set(['a.png']) } });
  renderer.paint = () => {
    renderer.viewport = shown = `${renderer.atlas?.name ?? 'letters'} ${renderer.turn}`;
    if (renderer.atlas) renderer.atlas.incomplete = renderer.atlas.lacks;
    return false;
  };
  const frame = (turn) => {
    renderer.turn = turn;
    renderer.render({}, { zoomIndex: 2 });
    return [shown, renderer.held];
  };
  const atlas = renderer.coming = make('pack');
  assert.deepEqual(frame(1), ['letters 1', false]);
  assert.deepEqual(frame(2), ['letters 2', false]);
  atlas.lacks = false;
  assert.deepEqual(frame(3), ['pack 3', false]);
  assert.equal(renderer.coming, null);
  atlas.lacks = true;
  assert.deepEqual(frame(4), ['pack 3', true]);
  assert.equal(renderer.viewport, 'pack 3', 'a click must hit the square that is shown');
  atlas.lacks = false;
  assert.deepEqual(frame(5), ['pack 5', false]);
});
