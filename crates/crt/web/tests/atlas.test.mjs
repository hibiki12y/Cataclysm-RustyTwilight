import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { zoomPixels } from '../protocol.js';

import {
  connection,
  DEFAULT_TILESET,
  MAX_CONCURRENT_SHEET_LOADS,
  parseTileConfig,
  MIRRORED,
  PIXEL_FILTERS,
  Sprites,
  TileAtlas,
  TILESETS,
  variant,
  vehicleRotation,
} from '../atlas.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '../../../..');
const GFX_ROOT = path.join(REPO_ROOT, 'gfx');

/**
 * Reads width/height directly from a PNG IHDR header with zero dependencies.
 * @param {string} filePath
 */
function readPngSize(filePath) {
  const buf = fs.readFileSync(filePath);
  assert.equal(buf.subarray(0, 8).toString('hex'), '89504e470d0a1a0a', `PNG signature: ${filePath}`);
  return {
    width: buf.readUInt32BE(16),
    height: buf.readUInt32BE(20),
  };
}

/**
 * Loads a real tileset folder through parseTileConfig.
 * @param {string} name
 */
function loadRealAtlas(name) {
  const folder = path.join(GFX_ROOT, name);
  const json = JSON.parse(fs.readFileSync(path.join(folder, 'tile_config.json'), 'utf8'));
  return parseTileConfig(json, (file) => readPngSize(path.join(folder, file)), name);
}

test('default tileset is MSX++UnDeadPeopleEdition and all 9 TILESETS are listed', () => {
  assert.equal(DEFAULT_TILESET, 'MSX++UnDeadPeopleEdition');
  assert.equal(TILESETS.length, 9);
  assert.deepEqual(TILESETS.slice(0, 3), [
    'UltimateCataclysm',
    'RetroDaysTileset',
    'RetroDays+Tileset',
  ]);
  assert.ok(TILESETS.includes('MSX++UnDeadPeopleEdition'));
  assert.ok(TILESETS.includes('HitButton_iso'));
  assert.ok(TILESETS.includes('ASCIITileset'));
});

test('MSX++UnDeadPeopleEdition parses all sheets with contiguous global sprite ranges', () => {
  const atlas = loadRealAtlas('MSX++UnDeadPeopleEdition');
  assert.equal(atlas.baseWidth, 32);
  assert.equal(atlas.baseHeight, 32);
  assert.equal(atlas.projection, 'square');
  assert.equal(atlas.sheets.length, 17);

  let expectedFirst = 0;
  for (const sheet of atlas.sheets) {
    assert.equal(sheet.first, expectedFirst, `${sheet.file} contiguous start`);
    const expectedCols = Math.floor(sheet.width / sheet.spriteWidth);
    const expectedRows = Math.floor(sheet.height / sheet.spriteHeight);
    assert.equal(sheet.columns, expectedCols);
    assert.equal(sheet.rows, expectedRows);
    assert.equal(sheet.end, expectedFirst + expectedCols * expectedRows);
    expectedFirst = sheet.end;
  }
  assert.equal(atlas.totalSprites, expectedFirst);

  // Verify heterogeneous sheet sizes & offsets (e.g. large_terrain.png 64x80 offset -16,-48).
  const largeTerrain = atlas.sheets.find((s) => s.file === 'large_terrain.png');
  assert.ok(largeTerrain);
  assert.equal(largeTerrain.spriteWidth, 64);
  assert.equal(largeTerrain.spriteHeight, 80);
  assert.equal(largeTerrain.offsetX, -16);
  assert.equal(largeTerrain.offsetY, -48);
  assert.ok(atlas.marginTiles >= 2);
});

test('MSX++UnDeadPeopleEdition resolves core gameplay ids across multiple sheets', () => {
  const atlas = loadRealAtlas('MSX++UnDeadPeopleEdition');

  for (const id of [
    't_grass',
    't_wall',
    't_floor',
    'mon_zombie',
    'player_male',
    'player_female',
    'npc_male',
    'corpse',
    'fd_fire',
  ]) {
    assert.equal(atlas.has(id), true, `missing id ${id}`);
    const resolved = atlas.resolve(id, 0, 0);
    assert.ok(resolved, `resolve failed for ${id}`);
    assert.ok(resolved.fg !== null || resolved.bg !== null, `empty art for ${id}`);
    if (resolved.fg !== null) {
      const src = atlas.source(resolved.fg);
      assert.ok(src, `fg sprite out of bounds for ${id}: ${resolved.fg}`);
    }
    if (resolved.bg !== null) {
      const src = atlas.source(resolved.bg);
      assert.ok(src, `bg sprite out of bounds for ${id}: ${resolved.bg}`);
    }
  }

  // Cross-sheet global index check: t_grass bg (9131) is on normal_stuff.png while fg is on normal_terrain.png.
  const grass = atlas.resolve('t_grass', 0, 15);
  assert.equal(atlas.source(grass.bg).sheet.file, 'normal_stuff.png');
  assert.equal(atlas.source(grass.fg).sheet.file, 'normal_terrain.png');

  // Mon_zombie resolves weighted variants deterministically.
  const zombieVariants = new Set();
  for (let x = 0; x < 30; x += 1) {
    const seed = variant({ x, y: 7 });
    const r1 = atlas.resolve('mon_zombie', seed, 0);
    const r2 = atlas.resolve('mon_zombie', seed, 0);
    assert.deepEqual(r1, r2);
    assert.equal(atlas.source(r1.fg).sheet.file, 'normal_monsters.png');
    zombieVariants.add(r1.fg);
  }
  assert.ok(zombieVariants.size > 5, `expected multiple zombie variants, got ${zombieVariants.size}`);

  // Player male/female resolve on normal_character.png.
  assert.equal(atlas.source(atlas.resolve('player_male', 0, 0).fg).sheet.file, 'normal_character.png');
  assert.equal(atlas.source(atlas.resolve('player_female', 0, 0).fg).sheet.file, 'normal_character.png');
});

test('4-bit autotiling connection masks match graphics/atlas.rs on t_wall', () => {
  const atlas = loadRealAtlas('MSX++UnDeadPeopleEdition');
  assert.equal(atlas.connected('t_wall'), true);

  const expected = [
    [0, 'unconnected', 0],
    [1, 'end_piece', 2],
    [2, 'end_piece', 1],
    [3, 'corner', 1],
    [4, 'end_piece', 0],
    [5, 'edge', 0],
    [6, 'corner', 0],
    [7, 't_connection', 1],
    [8, 'end_piece', 3],
    [9, 'corner', 2],
    [10, 'edge', 1],
    [11, 't_connection', 2],
    [12, 'corner', 3],
    [13, 't_connection', 3],
    [14, 't_connection', 0],
    [15, 'center', 0],
  ];
  for (const [mask, name, rot] of expected) {
    assert.deepEqual(connection(mask), [name, rot]);
    const res = atlas.resolve('t_wall', 0, mask);
    assert.equal(res.artName, name, `mask ${mask}`);
    assert.equal(res.rotation, rot, `mask ${mask}`);
    assert.ok(atlas.source(res.fg), `valid wall sprite for mask ${mask}`);
  }
  // Vertical (N+S = 5) and horizontal (E+W = 10) edges select distinct sprites.
  assert.notEqual(atlas.resolve('t_wall', 0, 5).fg, atlas.resolve('t_wall', 0, 10).fg);

  // When a tile lacks a requested additional_tiles id, resolve falls back cleanly to base.
  const partial = parseTileConfig(
    {
      tile_info: [{ width: 32, height: 32 }],
      'tiles-new': [
        {
          file: 'sheet.png',
          tiles: [
            {
              id: 't_partial',
              fg: 0,
              additional_tiles: [{ id: 'center', fg: 1 }],
            },
          ],
        },
      ],
    },
    () => ({ width: 64, height: 32 }),
  );
  assert.equal(partial.resolve('t_partial', 0, 15).artName, 'center');
  assert.equal(partial.resolve('t_partial', 0, 15).fg, 1);
  assert.equal(partial.resolve('t_partial', 0, 5).artName, 'base');
  assert.equal(partial.resolve('t_partial', 0, 5).fg, 0);
  // The two bits above turn furniture that stands alone.
  assert.deepEqual(connection(2 << 4), ['unconnected', 2]);
});

test('weighted sprites, rotates arrays, and deterministic variant(pos) match Rust', () => {
  const sprites = Sprites.read([
    { weight: 2, sprite: [4, 5] },
    { weight: 1, sprite: 9 },
  ]);
  assert.equal(sprites.pick(0, 1), 5);
  assert.equal(sprites.pick(1, 2), 4);
  assert.equal(sprites.pick(2, 3), 9);
  assert.equal(sprites.pick(3, 1), 5);
  assert.equal(Sprites.read(null).pick(0, 0), null);

  // Compute exact Rust u32 reference hash using BigInt masking.
  const rustVariant = (x, y) => {
    const mask = 0xffffffffn;
    let n = (BigInt(x & 0xffff) | (BigInt(y & 0xffff) << 16n)) & mask;
    n = (((n ^ (n >> 16n)) & mask) * 0x7feb352dn) & mask;
    n = (((n ^ (n >> 15n)) & mask) * 0x846ca68bn) & mask;
    return Number((n ^ (n >> 16n)) & mask);
  };
  for (const pos of [
    { x: 0, y: 0 },
    { x: 1, y: 0 },
    { x: 0, y: 1 },
    { x: 12, y: 34 },
    { x: 255, y: 511 },
    { x: 65535, y: 65535 },
  ]) {
    assert.equal(variant(pos), rustVariant(pos.x, pos.y));
  }

  // BN tileray::dir4: a diagonal vehicle leans to the north or the south.
  for (const [facing, rotation] of [
    ['north', 0], ['north_east', 0], ['north_west', 0], ['west', 1],
    ['south', 2], ['south_east', 2], ['south_west', 2], ['east', 3],
  ]) assert.equal(vehicleRotation(facing), rotation, facing);
});

test('fallback.png ASCII glyph lookup resolves printable characters', () => {
  const atlas = loadRealAtlas('MSX++UnDeadPeopleEdition');
  assert.notEqual(atlas.asciiOffset, null);
  const hashIdx = atlas.glyphIndex('#');
  const atIdx = atlas.glyphIndex('@');
  assert.ok(hashIdx !== null);
  assert.ok(atIdx !== null);
  assert.equal(atlas.source(hashIdx).sheet.file, 'fallback.png');
  assert.equal(atIdx - hashIdx, '@'.charCodeAt(0) - '#'.charCodeAt(0));
  assert.equal(atlas.glyphIndex(' '), null);
  assert.equal(atlas.glyphIndex('한'), null);
});

test('all 9 shipped tilesets parse cleanly including HitButton_iso and ASCIITileset', () => {
  const isoPacks = [];
  const widths = {
    HitButton_iso: 32, UltimateCataclysm: 32, [DEFAULT_TILESET]: 32,
    'RetroDays+Tileset': 20, RetroDaysTileset: 20, BrownLikeBears: 20,
    ChestHole16Tileset: 16, HoderTileset: 16, ASCIITileset: 10,
  };
  for (const name of TILESETS) {
    const atlas = loadRealAtlas(name);
    assert.ok(atlas.index.size > 0, name);
    assert.ok(atlas.totalSprites > 0, name);
    assert.equal(zoomPixels(atlas, 2), widths[name], name);
    assert.equal(zoomPixels(atlas, 0), Math.trunc(widths[name] / 4), name);
    assert.equal(zoomPixels(atlas, 4), widths[name] * 4, name);
    if (atlas.projection === 'isometric') {
      isoPacks.push(name);
    }
  }
  assert.deepEqual(isoPacks, ['HitButton_iso']);

  const ascii = loadRealAtlas('ASCIITileset');
  assert.deepEqual(ascii.sheets[0].transparency, { R: 0, G: 0, B: 0 });
  assert.notEqual(ascii.asciiOffset, null);
});

test('parseTileConfig rejects path traversal in sheet filenames', () => {
  assert.throws(
    () =>
      parseTileConfig(
        {
          tile_info: [{ width: 32, height: 32 }],
          'tiles-new': [{ file: '../secret.png', tiles: [{ id: 't_grass', fg: 0 }] }],
        },
        () => ({ width: 32, height: 32 }),
      ),
    /invalid sheet path/,
  );
});

test('HitButton_iso captures unknownIndex and ASCIITileset parses multiple ASCII color blocks', () => {
  const iso = loadRealAtlas('HitButton_iso');
  assert.notEqual(iso.unknownIndex, null);
  assert.equal(iso.isUnknownSprite(iso.unknownIndex), true);
  assert.equal(iso.isUnknownSprite(iso.unknownIndex + 1), false);

  const ascii = loadRealAtlas('ASCIITileset');
  assert.ok(ascii.asciiColors.size >= 8, `expected multi-color blocks, got ${ascii.asciiColors.size}`);
  const green = ascii.glyphIndexColor(',', 'GREEN', false);
  const red = ascii.glyphIndexColor('Z', 'RED', true);
  const white = ascii.glyphIndex('#');
  assert.ok(green !== null && red !== null && white !== null);
  assert.notEqual(green, white);
  assert.notEqual(red, white);
});

test('TileAtlas.load caps concurrent sheet loads and retries transient failures', async () => {
  const origFetch = globalThis.fetch;
  const origImage = globalThis.Image;
  const sheets = ['sheet0.png', 'sheet1.png', 'sheet2.png', 'sheet3.png', 'sheet4.png'];
  let inFlight = 0;
  let maxInFlight = 0;
  const seenUrls = [];
  let sheet2FirstAttemptFailed = false;

  globalThis.fetch = async (url) => {
    assert.match(String(url), /\/tile_config\.json$/);
    return {
      ok: true,
      status: 200,
      async json() {
        return {
          tile_info: [{ width: 32, height: 32 }],
          'tiles-new': sheets.map((file, idx) => ({
            file,
            tiles: [{ id: `tile_${idx}`, fg: idx }],
          })),
        };
      },
    };
  };

  globalThis.Image = class FakeImage {
    constructor() {
      this.naturalWidth = 32;
      this.naturalHeight = 32;
      this.width = 32;
      this.height = 32;
      this.onload = null;
      this.onerror = null;
      this.decoding = '';
    }
    set src(url) {
      if (!url) return;
      seenUrls.push(url);
      inFlight += 1;
      maxInFlight = Math.max(maxInFlight, inFlight);
      queueMicrotask(() => {
        inFlight -= 1;
        if (url.includes('sheet2.png') && !url.includes('?r=')) {
          sheet2FirstAttemptFailed = true;
          this.onerror?.(new Error('transient QUIC reset'));
          return;
        }
        this.onload?.();
      });
    }
  };

  try {
    const atlas = await TileAtlas.load(DEFAULT_TILESET, {
      retryDelaysMs: [1, 1, 1],
    });
    assert.equal(atlas.sheets.length, 5);
    assert.equal(sheet2FirstAttemptFailed, true);
    assert.ok(seenUrls.some((u) => u.includes('sheet2.png?r=1')));
    assert.ok(maxInFlight <= MAX_CONCURRENT_SHEET_LOADS, `expected <= ${MAX_CONCURRENT_SHEET_LOADS}, got ${maxInFlight}`);
    assert.ok(atlas.sheets.every((sheet) => sheet.image), 'a server without sizes makes the game wait for all');
  } finally {
    globalThis.fetch = origFetch;
    globalThis.Image = origImage;
  }
});

// Shadow and memory lift dark non-black pixels cleanly above lighting_hidden
// (~rgb(25,25,25)) so dark walls/doors/zombies stay distinguishable from unseen
// fog while preserving monotonic contrast and dimmer/sepia grading.
// (Previously asserted BN sdl_utils.cpp's ((avg * 5) >> 3), which crushed
// avg=40 sprites such as t_door_metal_c down to 25.)
test('pixel filters keep contrast above unseen fog', () => {
  const { shadow, memory, veil } = PIXEL_FILTERS;
  assert.deepEqual(shadow(0, 0, 0), [0, 0, 0]);
  assert.deepEqual(shadow(255, 255, 255), [177, 177, 177]);
  assert.deepEqual(shadow(1, 1, 0), [38, 38, 38], 'lifted above lighting_hidden');
  assert.deepEqual(memory(0, 0, 0), [0, 0, 0]);
  assert.deepEqual(memory(255, 255, 255), [241, 220, 163]);
  assert.deepEqual(memory(128, 128, 128), [142, 123, 92]);
  assert.deepEqual(memory(1, 1, 0), [48, 31, 25], 'sepia floor above #191919');
  assert.deepEqual(veil(10, 20, 30), [128, 255, 255]);
});

// One picture for all four sides is turned by the game, a list of pictures is
// not. Real entries of the pack show both, and that a background stays put.
test('a single picture of a connected tile turns as in BN', () => {
  const atlas = loadRealAtlas('MSX++UnDeadPeopleEdition');
  const eastWest = 10;
  const bags = atlas.resolve('f_earthbag_wall', 0, eastWest);
  assert.deepEqual([bags.fg, bags.fgTurn], [11173, 1]);
  const wall = atlas.resolve('t_wall', 0, eastWest);
  assert.equal(wall.fgTurn, 0);
  assert.equal(atlas.resolve('t_floor', 0, eastWest).fgTurn, 0, 'a tile without `rotates` never turns');
  for (const id of atlas.index.keys()) {
    const { artName, bgTurn } = atlas.resolve(id, 0, eastWest);
    if (artName !== 'base') assert.equal(bgTurn, 0, id);
  }
});

// BN lets the last entry of an id win. The pack names `sks` twice.
test('the last entry of a tile id is the one that is drawn', () => {
  const atlas = parseTileConfig({
    tile_info: [{ width: 32, height: 32 }],
    'tiles-new': [{ file: 'a.png', tiles: [{ id: 'sks', fg: 1 }, { id: 'sks', fg: 2 }] }],
  }, () => ({ width: 64, height: 64 }));
  assert.equal(atlas.resolve('sks').fg, 2);
});

// A turned, mirrored or colored sprite is made once and then only copied. The
// fake canvas counts how often pixels are read and where the copy lands.
test('altered sprites are kept and drawn around the middle of their square', () => {
  const made = [];
  globalThis.document = {
    createElement() {
      const canvas = { width: 0, height: 0 };
      const ctx = {
        canvas, transforms: [], reads: 0,
        setTransform(...m) { this.transforms.push(m); }, clearRect() {}, drawImage() {},
        getImageData(_x, _y, w, h) { this.reads += 1; return { data: new Uint8ClampedArray(w * h * 4).fill(255) }; },
        putImageData(pixels, x, y) { made.push([[...pixels.data.slice(0, 4)], x, y]); },
      };
      canvas.getContext = () => ctx;
      return canvas;
    },
  };
  try {
    const atlas = parseTileConfig({
      tile_info: [{ width: 32, height: 32 }],
      'tiles-new': [{ file: 'a.png', sprite_width: 32, sprite_height: 64, sprite_offset_y: -32, tiles: [{ id: 'x', fg: 0 }] }],
    }, () => ({ width: 64, height: 64, image: 'sheet' }));
    const drawn = [];
    const ctx = { drawImage: (...args) => drawn.push(args) };
    const dst = { x: 100, y: 100, w: 32, h: 32 };
    atlas.drawSprite(ctx, 0, dst);
    assert.deepEqual(drawn.pop(), ['sheet', 0, 0, 32, 64, 100, 68, 32, 64]);
    atlas.drawSprite(ctx, 0, dst, 1);
    assert.deepEqual(drawn.pop().slice(1), [0, 0, 64, 32, 84, 84, 64, 32], 'turned around the center');
    atlas.filter = 'memory';
    for (let i = 0; i < 3; i += 1) atlas.drawSprite(ctx, 0, dst, MIRRORED);
    assert.equal(drawn.length, 3);
    assert.deepEqual(made, [[[255, 255, 255, 255], 0, 0], [[241, 220, 163, 255], 64, 0]]);
  } finally {
    delete globalThis.document;
  }
});

// BN shows a bare tree in spring. The tileset has one entry for a season next
// to the plain one, so look one tile up in several seasons.
test('tiles follow the season of the year', () => {
  const atlas = parseTileConfig({
    tile_info: [{ width: 32, height: 32 }],
    'tiles-new': [{ file: 'a.png', tiles: [
      { id: 't_tree_season_spring', fg: 1 }, { id: 't_tree', fg: 0 }, { id: 't_ice_season_winter', fg: 2 },
    ] }],
  }, () => ({ width: 96, height: 32 }));
  const tree = () => atlas.resolve('t_tree').fg;
  assert.equal(tree(), 0);
  atlas.setSeason('spring');
  assert.equal(tree(), 1);
  assert.equal(atlas.has('t_ice'), false);
  atlas.setSeason('winter');
  assert.equal(tree(), 0, 'a season without its own tile shows the plain one');
  assert.equal(atlas.has('t_ice'), true);
});

// Stairs, fire and smoke move in BN. The weight of a picture is the number
// of frames it stays, so step through two pictures of three and one frames.
test('an animated tile shows its pictures one after the other', () => {
  const atlas = parseTileConfig({
    tile_info: [{ width: 32, height: 32 }],
    'tiles-new': [{ file: 'a.png', tiles: [
      { id: 'fd_fire', animated: true, fg: [{ weight: 3, sprite: 0 }, { weight: 1, sprite: 1 }] },
      { id: 't_dirt', fg: [{ weight: 3, sprite: 0 }, { weight: 1, sprite: 1 }] },
    ] }],
  }, () => ({ width: 64, height: 32 }));
  const at = (id, frame, seed = 0) => { atlas.frame = frame; return atlas.resolve(id, seed).fg; };
  assert.deepEqual([0, 1, 2, 3, 4].map(f => at('t_dirt', f)), [0, 0, 0, 0, 0]);
  assert.equal(atlas.moving, false);
  assert.deepEqual([0, 1, 2, 3, 4].map(f => at('fd_fire', f)), [0, 0, 0, 1, 0]);
  assert.equal(at('fd_fire', 0, 3), 1, 'the seed keeps two fires out of step');
  assert.equal(atlas.moving, true);
  assert.equal(at('fd_fire', null, 3), 0, 'a still map shows the first picture');
});

/**
 * BN reads more tiles for this pack from data/json/external_tileset. Each
 * record counts its sprites from zero, and a later tile replaces an earlier
 * one. The real files show both: hair exists nowhere else, and the vehicle
 * parts of the pack are painted anew.
 */
test('the tiles of external_tileset join the pack and replace its own', () => {
  const folder = path.join(GFX_ROOT, 'MSX++UnDeadPeopleEdition');
  const data = path.join(GFX_ROOT, '..', 'data', 'json');
  const json = JSON.parse(fs.readFileSync(path.join(folder, 'tile_config.json'), 'utf8'));
  const extra = ['External_Tileset_DP_Hair', 'vehicle_parts'].flatMap((name) =>
    JSON.parse(fs.readFileSync(path.join(data, 'external_tileset', `${name}.json`), 'utf8')));
  const size = (file) => readPngSize(path.join(file.startsWith('external_') ? data : folder, file));
  const atlas = parseTileConfig(json, size, 'MSX++UnDeadPeopleEdition', extra);

  const sheetOf = (id) => atlas.source(atlas.resolve(id, 0, 0).fg)?.sheet.file;
  assert.equal(atlas.source(atlas.resolve('overlay_female_mutation_hair_long', 0, 0).fg).sheet.first,
    atlas.sheets.find(({ file }) => file.endsWith('_Hair.png')).first);
  assert.match(sheetOf('overlay_female_mutation_hair_long'), /External_Tileset_DP_Hair\.png$/);
  assert.equal(sheetOf('vp_board'), 'external_tileset/vehicle_parts.png');
  assert.equal(sheetOf('t_floor'), loadRealAtlas('MSX++UnDeadPeopleEdition').source(
    atlas.resolve('t_floor', 0, 0).fg)?.sheet.file);
});

/**
 * BN get_mutation_color: the color of the hair tints the style and any fur,
 * and a tone of the skin tints itself.
 */
test('a tint pair lends the color of one mutation to another', () => {
  const atlas = parseTileConfig(
    { tile_info: [{ width: 32, height: 32 }], 'tiles-new': [{ file: 'a.png', tiles: [{ id: 'x', fg: 0 }] }] },
    () => ({ width: 32, height: 32 }), 'test', [{
      tints: [{ id: 'hair_red', fg: '#a73d10', blend_mode: 'multiply' },
        { id: 'PALE', fg: '#ffccb5', blend_mode: 'softlight' }],
      tint_pairs: [{ source_type: 'hair_color', target_type: 'hair_style', override: true },
        { source_type: 'hair_color', target_type: 'FURRY', override: true }],
    }]);
  const body = [{ id: 'hair_red', kinds: ['hair_color'] }];
  assert.deepEqual(atlas.tintOf('hair_long', ['hair_style'], body)?.rgb, [167, 61, 16]);
  assert.equal(atlas.tintOf('TAIL_FLUFFY', ['TAIL', 'FURRY'], body)?.key, 'multiplya73d10');
  assert.equal(atlas.tintOf('hair_long', ['hair_style'], []), null);
  assert.equal(atlas.tintOf('PALE', ['skin_tone'], body)?.blend(128, 255), 191);
  assert.equal(atlas.tintOf('hair_red', ['hair_color'], body)?.blend(255, 167), 166);
});
