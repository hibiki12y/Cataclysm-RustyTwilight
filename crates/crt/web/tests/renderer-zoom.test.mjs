import assert from 'node:assert/strict';
import test from 'node:test';

import { parseTileConfig } from '../atlas.js';
import { BN_COLORS, packTileKey } from '../protocol.js';
import { Facing, Flashes, MapRenderer, Viewport } from '../renderer.js';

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

// BN marks a pile, a loaded trunk and a watching creature with tiles of the
// tileset, which cover the square at any zoom. Record the tiles instead of
// pixels: HP bars, badges and field pips of older versions must not return.
test('marks on the map are the tiles of BN at every zoom', () => {
  const scene = { ids: ['rock', 'fd_smoke', 'mon_zombie', 'trunk'] };
  for (const projection of ['square', 'isometric']) {
    for (const width of [2, 5, 11, 32]) {
      const { renderer, fills, tile } = drawing(width, projection);
      const tiles = [];
      renderer.atlas.draw = (_ctx, id) => { tiles.push(id); return true; };
      renderer.atlas.resolveOriented = id => { tiles.push(id); return { bg: null, fg: 1 }; };
      renderer.atlas.isUnknownSprite = () => false;
      renderer.atlas.drawSprite = () => true;
      const drawn = paint => { tiles.length = 0; paint(); return [...tiles]; };
      const contents = has => drawn(() => renderer.drawContents(scene, at, has, tile));
      const monster = near => drawn(() => renderer.drawMonster(scene, at, { id: 2 }, tile, near));
      const vehicle = laden => drawn(() => renderer.drawVehicle(scene,
        { facing: 'east', part: 3, glyph: 'H', color: 1, seed: 0, laden }, tile));

      assert.deepEqual(contents({ item: 0 }), ['rock']);
      assert.deepEqual(contents({ item: 0, more_items: true }), ['rock', 'highlight_item']);
      const field = { id: 1, level: 3, tone: 'danger' };
      assert.deepEqual(contents({ item: 0, field }), ['fd_smoke', 'rock']);
      assert.deepEqual(contents({ item: 0, more_items: true, field: { ...field, covers: true } }), ['fd_smoke']);
      assert.deepEqual(monster({ hp: 1, max_hp: 10 }), ['mon_zombie']);
      assert.deepEqual(monster({ watches: 'hostile' }), ['mon_zombie', 'overlay_hostile_sees_player']);
      assert.deepEqual(vehicle(false), ['vp_trunk']);
      assert.deepEqual(vehicle(true), ['vp_trunk', 'highlight_item']);
      assert.deepEqual(drawn(() => renderer.drawRevival({ id: 2, rises: false }, tile)), []);
      assert.deepEqual(drawn(() => renderer.drawRevival({ id: 2, rises: true }, tile)),
        ['zombie_revival_indicator']);
      assert.deepEqual(fills, []);

      // Without the tile BN lays a blue veil over the whole square.
      renderer.atlas.draw = (_ctx, id) => id !== 'highlight_item';
      renderer.drawContents(scene, at, { item: 0, more_items: true }, tile);
      if (projection === 'square') {
        assert.deepEqual(fills, [{ ...tile, color: 'rgba(0, 0, 127, 0.5)' }]);
      }
    }
  }
});

// A tileset without a tile draws the one that BN's data names in its place,
// also on a remembered square after the scene has stopped naming the id.
test('missing tiles use the looks that the server names', () => {
  const { renderer, tile } = drawing(32, 'square');
  const tiles = [];
  renderer.atlas.draw = (_ctx, id) => { tiles.push(id); return id === 't_floor'; };
  renderer.learnLooks({ t_garage_floor: { tiles: ['t_missing', 't_floor'], glyph: '.', color: 7 } });
  renderer.learnLooks(undefined);
  assert.equal(renderer.drawNamedSprite('t_garage_floor', 0, '.', tile, at), true);
  assert.deepEqual(tiles, ['t_garage_floor', 't_missing', 't_floor']);
  assert.equal(renderer.drawNamedSprite('t_other', 0, '.', tile, at), false);
});

// BN remembers a parked vehicle and forgets one under way.
test('the map memory keeps parked vehicles only', () => {
  const { renderer } = drawing(32, 'square');
  const cell = (x, moving) => ({ seen: 'shown', at: { x, y: 8 }, terrain: { id: 0, glyph: '.' },
    contents: { vehicle: { facing: 'west', part: 1, looks: [2], glyph: 'o', color: 8, seed: 3, moving } } });
  const cells = [cell(1, false), cell(2, true)];
  renderer.rememberShownCells({ zone: 'z', floor: 0, width: 9, height: 9, ids: ['t_dirt', 'wheel', 'vp_disc'],
    cells, changedCells: cells, cellMap: new Map(), isFull: true }, 1);
  const kept = [...renderer.memorySprites.values()].flatMap(mem => [...mem.values()]).map(m => m.vehicle);
  assert.deepEqual(kept, [{ tiles: ['vp_wheel', 'vp_disc'], facing: 'west', state: '', seed: 3,
    glyph: 'o', color: 8 }, null]);
});

// After a browser refresh memorySprites starts empty, so server-persisted
// vehicles on Cell::Memory must re-seed mem and Facing must follow server state.
test('refresh preserves server-remembered vehicles and player facing', () => {
  const { renderer } = drawing(32, 'square');
  const memCell = {
    seen: 'memory', at: { x: 2, y: 3 }, glyph: 'o',
    terrain: { id: 0, glyph: '.' },
    vehicle: { facing: 'west', part: 1, looks: [2], glyph: 'o', color: 8, seed: 3 },
  };
  const key = packTileKey(2, 3);
  const scene = {
    zone: 'z', floor: 0, width: 9, height: 9, ids: ['t_dirt', 'wheel', 'vp_disc'],
    cells: [memCell], changedCells: [memCell], cellMap: new Map([[key, memCell]]),
    isFull: true, player: { at: { x: 4, y: 4 }, facing: 'north', face_left: true },
  };
  renderer.rememberShownCells(scene, 10);
  const stored = renderer.zoneMemory('z', 0).get(key);
  assert.deepEqual(stored.vehicle, {
    tiles: ['vp_wheel', 'vp_disc'], facing: 'west', state: '', seed: 3, glyph: 'o', color: 8,
  });
  const facing = new Facing();
  facing.watch(scene, () => '');
  assert.equal(facing.player.left, true);
  assert.equal(facing.player.facing, 'north');
  facing.watch({ ...scene, player: { at: { x: 4, y: 4 }, facing: 'east' } }, () => '');
  assert.equal(facing.player.left, false);
  // Once the square is seen vacated, vehicle memory clears.
  const shownEmpty = { seen: 'shown', at: { x: 2, y: 3 }, terrain: { id: 0, glyph: '.' } };
  renderer.rememberShownCells({ ...scene, isFull: false, cells: [shownEmpty], changedCells: [shownEmpty] }, 11);
  assert.equal(renderer.zoneMemory('z', 0).get(key).vehicle, null);
});

// Overmap canvas renders horde markers when enabled and weather tint/glyph when active.
test('overmap canvas draws horde markers and weather overlay', () => {
  const { renderer, fills } = drawing(16, 'square');
  const drawn = [];
  const texts = [];
  renderer.atlas.has = id => id === 'overmap_horde_7' || id === 'unknown_terrain' || id === 'field';
  renderer.atlas.seeThrough = () => false;
  renderer.atlas.draw = (_ctx, id) => { drawn.push(id); return id === 'overmap_horde_7'; };
  renderer.atlas.drawOriented = () => false;
  renderer.drawCenteredText = (_dst, glyph, color) => { texts.push({ glyph, color }); };
  renderer.drawChartLabel = () => { drawn.push('city_label'); };
  const ctx = {
    setTransform() {}, save() {}, restore() {},
    fillRect(x, y, w, h) { fills.push({ x, y, w, h, alpha: this.globalAlpha ?? 1 }); },
    fillStyle: '', globalAlpha: 1, imageSmoothingEnabled: false,
  };
  const canvas = { getContext: () => ctx };
  const chart = {
    center: [0, 0, 0], size: [3, 3], looks: [{ looks: ['field'], glyph: '.', fg: 2 }],
    floors: [[1, 9]], cities: [[[0, 0], 'Town']], view: {},
    hordes: [{ at: [1, 0, 0], size: 7 }],
  };
  const clip = { x: 0, y: 0, w: 48, h: 48 };
  renderer.drawOvermap(canvas, { cell: 16, dpr: 1, clip }, chart, { map_notes: { explored: [] } }, {});
  assert.ok(drawn.includes('overmap_horde_7'));
  const sheet = { map_notes: { vehicles: { at: [[0, 1, 0]] } } };
  renderer.drawOvermap(canvas, { cell: 16, dpr: 1, clip }, chart, sheet, {});
  assert.ok(drawn.includes('overmap_remembered_vehicle'));
  assert.ok(drawn.includes('note_c_cyan'));
  assert.ok(texts.some(t => t.glyph === 'c'));
  drawn.length = 0;
  texts.length = 0;
  renderer.drawOvermap(canvas, { cell: 16, dpr: 1, clip }, chart, sheet, { bare: true });
  assert.ok(!drawn.includes('overmap_remembered_vehicle'));
  assert.ok(!texts.some(t => t.glyph === 'c'));
  assert.ok(drawn.includes('city_label'));

  drawn.length = 0;
  texts.length = 0;
  renderer.drawOvermap(canvas, { cell: 16, dpr: 1, clip }, {
    ...chart,
    view: { no_hordes: true, show_weather: true },
    weather: { id: 'rain', glyph: 'o', fg: 14, bg: 4, origin: [0, 0], range: 1 },
  }, { map_notes: { explored: [] } }, {});
  assert.ok(!drawn.includes('overmap_horde_7'));
  assert.ok(!drawn.includes('city_label'));
  assert.ok(texts.some(t => t.glyph === 'o'));
});

// A reloaded page knows only the letters of remembered squares. The dirt in
// sight must lend its picture to the dirt around it, but not to a room behind
// a wall, and a guess must not count as a square that the page saw.
test('remembered squares take the picture of the known ground they touch', () => {
  const { renderer } = drawing(32, 'square');
  const shown = (x, id, glyph) => ({ seen: 'shown', at: { x, y: 0 }, terrain: { id, glyph } });
  const old = (x, glyph) => ({ seen: 'memory', at: { x, y: 0 }, glyph });
  const cells = [shown(0, 0, '.'), old(1, '.'), old(2, '.'), old(3, '#'), old(4, '.')];
  const scene = { zone: 'z', floor: 0, width: 9, height: 9, ids: ['t_dirt'], cells, changedCells: cells,
    cellMap: new Map(cells.map(c => [c.at.x, c])), isFull: true };
  renderer.rememberShownCells(scene, 1);
  assert.deepEqual([...renderer.guessed].map(([x, { terrain }]) => [x, terrain.name, terrain.links]),
    [[1, 't_dirt', 10], [2, 't_dirt', 8]]);
  assert.deepEqual([...renderer.zoneMemory('z', 0).keys()], [0]);
  // One floor among much dirt lends nothing.
  const rare = [...Array(5)].map((_, x) => shown(x, 0, '.')).concat(shown(5, 1, '.'), old(6, '.'));
  renderer.rememberShownCells({ ...scene, zone: 'y', ids: ['t_dirt', 't_floor'], cells: rare, changedCells: rare,
    cellMap: new Map(rare.map(c => [c.at.x, c])) }, 2);
  assert.equal(renderer.guessed.size, 0);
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
      // A tileset without the tiles of BN for them.
      renderer.atlas.draw = (_ctx, id) => !/^(cursor|line_target|animation_line)$/.test(id);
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

// BN points with tiles of the tileset: the line of a shot with its target and
// the cursor on top, squares to choose from, steps and warmth out of sight.
// Record the tiles of a whole frame and expect no brackets or dots with them.
test('cursor, lines and senses are the tiles of BN', (t) => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  const { renderer, strokes } = drawing(32, 'square');
  const tiles = [];
  renderer.atlas.draw = (_ctx, id) => { if (id !== 'lighting_hidden') tiles.push(id); return true; };
  renderer.atlas.has = () => true;
  const frame = (snapshot, scene = {}) => {
    tiles.length = 0;
    renderer.render({ status: {}, ...snapshot,
      scene: { width: 16, height: 16, cells: [], player: { at: { x: 8, y: 8 } }, marks: [], ...scene } },
    { zoomIndex: 2, fixedCamera: false, nowMs: 0 });
    return tiles.filter((id) => !id.startsWith('player_'));
  };
  assert.deepEqual(frame({ mode: 'aim' }, { focus: { x: 11, y: 8 } }),
    ['animation_line', 'animation_line', 'line_target', 'cursor']);
  assert.deepEqual(frame({ mode: 'look' }, { focus: { x: 11, y: 8 } }), ['cursor']);
  assert.deepEqual(frame({ status: { route: { steps: [{ x: 9, y: 8 }, { x: 10, y: 8 }], target: { x: 10, y: 8 } } } }),
    ['animation_line', 'line_target']);
  const mark = (shape, tone, glyph) => ({ at: { x: 9, y: 9 }, shape, tone, glyph });
  assert.deepEqual(frame({ mode: 'open' }, { marks: [mark('fill', 'good')] }), ['highlight']);
  assert.deepEqual(frame({}, { marks: [mark({ dot: { size: 6 } }, 'warn', '?'), mark('frame', 'danger', '?')] }),
    ['footstep', 'infrared_creature']);
  assert.deepEqual(strokes, []);
});

// BN colors the sprites of a dark or remembered square, but keeps its marks
// bright. Draw one square of each kind and note the filter of every tile.
test('dark and remembered squares use the filters of BN', (t) => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  const { renderer } = drawing(32, 'square');
  const tiles = [];
  renderer.atlas.draw = function draw(_ctx, id) {
    if (id !== 'lighting_hidden') tiles.push([id, this.filter]);
    return true;
  };
  const cell = (x, dim) => ({ seen: 'shown', at: { x, y: 8 }, terrain: { id: 0, glyph: '.' }, ...(dim && { dim }) });
  const scene = (cells) => ({
    zone: 'a', floor: 0, width: 24, height: 24, ids: ['t_floor', 'mon_zombie', 'fd_web'], cells,
    monsters: [{ at: { x: 10, y: 8 }, id: 1, glyph: 'Z' }],
    player: { at, female: false, worn: [] },
  });
  const web = { ...cell(8), contents: { field: { id: 2, level: 1, links: 0 } } };
  const nearby = [{ dx: 1, dy: 0, watches: 'hostile' }];
  const options = { zoomIndex: 0, fixedCamera: false, nowMs: 0 };
  renderer.render({ action: 1, nearby, scene: scene([web, cell(9), cell(10, true)]) }, options);
  tiles.length = 0;
  renderer.render({ action: 2, nearby, scene: scene([{ seen: 'memory', at: { x: 8, y: 8 }, glyph: '.' }, cell(9), cell(10, true)]) }, options);
  const of = (id) => tiles.filter(([name]) => name === id).map(([, filter]) => filter);
  assert.deepEqual(of('t_floor'), ['memory', '', 'shadow']);
  assert.deepEqual(of('fd_web'), ['memory'], 'BN remembers the last thing drawn on a square');
  assert.deepEqual(of('mon_zombie'), ['shadow']);
  assert.deepEqual(of('overlay_hostile_sees_player'), ['']);
  assert.deepEqual(of('player_male'), ['']);
});

// BN turns a vehicle part that has one picture for all sides. Draw one part
// for each direction and note the turn that reaches the sprite.
test('a vehicle part with a single picture turns with the vehicle', () => {
  const atlas = parseTileConfig({
    tile_info: [{ width: 32, height: 32 }],
    'tiles-new': [{ file: 'a.png', tiles: [{ id: 'vp_seat', fg: 1, bg: 0, rotates: true }] }],
  }, () => ({ width: 64, height: 32, image: 'sheet' }));
  const { renderer } = drawing(32, 'square');
  renderer.atlas = atlas;
  const turns = [];
  atlas.drawSprite = (_ctx, sprite, _dst, turn) => { turns.push([sprite, turn]); return true; };
  for (const facing of ['north', 'west', 'south_east', 'east']) {
    renderer.drawVehiclePart({ tiles: ['vp_seat'], facing, state: '', seed: 0, glyph: 'h', color: 7 },
      { x: 0, y: 0, w: 32, h: 32 });
  }
  assert.deepEqual(turns, [0, 1, 2, 3].flatMap(turn => [[0, turn], [1, turn]]));
});

// BN draws rain on squares in sight under the open sky, not on creatures.
// Let it storm for many moments over a yard with a roofed room and collect
// the wet squares. The wall of the room touches the yard, so it gets wet too.
test('rain falls on open squares in sight and starts again every moment', (t) => {
  const previous = globalThis.window;
  globalThis.window = { devicePixelRatio: 1 };
  t.after(() => {
    if (previous === undefined) delete globalThis.window;
    else globalThis.window = previous;
  });
  const { renderer } = drawing(32, 'square');
  const wet = new Set();
  renderer.atlas.has = id => id === 'weather_rain_drop';
  renderer.atlas.draw = (_ctx, id, dst) => {
    if (id === 'weather_rain_drop') {
      const at = renderer.viewport.pick(dst.x + 1, dst.y + 1);
      wet.add(`${at.x},${at.y}`);
    }
    return true;
  };
  const cells = [];
  for (let y = 0; y < 24; y += 1) for (let x = 0; x < 24; x += 1) {
    cells.push({ seen: 'shown', at: { x, y }, terrain: { id: x > 9 ? 1 : 0, glyph: '.' }, ...(y !== 9 && { contents: {} }) });
  }
  const scene = {
    zone: 'a', floor: 0, width: 24, height: 24, ids: ['t_grass', 't_floor'], cells,
    looks: { t_grass: { tiles: [], color: 2 }, t_floor: { tiles: [], color: 7, roof: true } },
    player: { at, female: false, worn: [] },
  };
  const options = { zoomIndex: 0, fixedCamera: false };
  const storm = (more) => {
    wet.clear();
    for (let i = 0; i < 4000; i += 1) {
      renderer.render({ action: 1, env: { weather_id: 'lightning' }, scene, ...more }, { ...options, ...more, nowMs: i * 125 });
    }
    return [...wet].map(key => key.split(',').map(Number));
  };
  const squares = storm({});
  assert.equal(renderer.moving, true);
  assert.ok(squares.some(([x]) => x < 10) && squares.some(([x]) => x === 10));
  assert.ok(squares.every(([x, y]) => x <= 10 && y !== 9), 'no rain in the room or out of sight');
  assert.equal(wet.has(`${at.x},${at.y}`), false, 'no rain on the survivor');
  assert.deepEqual(storm({ still: true }), []);
  assert.deepEqual(storm({ scene: { ...scene, floor: -1 } }), []);
  assert.equal(renderer.moving, false);
});

// BN `Character::get_overlay_ids` and `find_overlay_looks_like`: the body, its
// effects and mutations, the clothes, the weapon and the pace, each with the
// sprite for the sex first and else the one of the thing it looks like.
// Record the tiles in the order in which they are drawn.
test('a person wears what the server names, in the order of BN', () => {
  const { renderer, tile } = drawing(32, 'square');
  const has = new Set(['npc_female', 'overlay_effect_onfire', 'overlay_mutation_TAIL_LONG',
    'overlay_mutation_bio_blade', 'overlay_worn_jeans', 'overlay_female_worn_jeans',
    'overlay_worn_coat', 'overlay_wielded_knife', 'overlay_crouch']);
  const drawn = [];
  renderer.atlas.has = id => has.has(id);
  renderer.atlas.draw = (_ctx, id) => {
    if (has.has(id)) drawn.push([id, Boolean(renderer.atlas.mirrored)]);
    return has.has(id);
  };
  const scene = {
    ids: ['effect_onfire', 'mutation_TAIL_LONG', 'mutation_active_bio_blade', 'jeans', 'parka',
      'shiv', 'unknown'],
    looks: { parka: { tiles: ['jacket', 'coat'] }, shiv: { tiles: ['knife'] } },
  };
  renderer.learnLooks(scene.looks);
  const npc = { at, seed: 7, female: true, overlays: [0, 1, 2], worn: [3, 4, 6], wielded: 5, pace: 'crouch' };
  renderer.facing.left = new WeakSet([npc]);
  renderer.drawNpc(scene, npc, tile);
  assert.deepEqual(drawn, ['npc_female', 'overlay_effect_onfire', 'overlay_mutation_TAIL_LONG',
    'overlay_mutation_bio_blade', 'overlay_female_worn_jeans', 'overlay_worn_coat',
    'overlay_wielded_knife', 'overlay_crouch'].map(id => [id, true]));
  assert.equal(renderer.atlas.mirrored, false, 'the next sprite is not turned');
});

// BN `monster::move` turns a creature by the last step to the west or east.
// The scenes carry no facing, so walk three creatures and compare. The window
// moves along with the player and must not count as a step.
test('creatures look where they last walked', () => {
  const facing = new Facing();
  const scene = (ox, player, npc, ...monsters) => ({
    window: { origin: [ox, 0] },
    player: { at: { x: player - ox, y: 5 } },
    npcs: [{ seed: 4, at: { x: npc - ox, y: 1 } }],
    monsters: monsters.map(([id, x, y]) => ({ id, at: { x: x - ox, y } })),
  });
  const look = now => {
    facing.watch(now, id => `mon${id}`);
    return [facing.player.left, ...[...now.npcs, ...now.monsters].map(who => facing.left.has(who))];
  };
  assert.deepEqual(look(scene(0, 20, 30, [1, 10, 2], [1, 12, 2])), [false, false, false, false]);
  assert.deepEqual(look(scene(0, 19, 31, [1, 9, 2], [1, 13, 2])), [true, false, true, false]);
  assert.deepEqual(look(scene(10, 19, 30, [1, 13, 2], [1, 9, 3])), [true, true, false, true],
    'a step north or south and the order of the list change nothing');
});

// BN shows a blow for a moment and lets its text drift for eight steps. Hit a
// creature in the east, scroll the window by one square and look at both. The
// same action, the first picture and a still map must play nothing.
test('combat pictures play once and stay on their place in the world', () => {
  const window = { origin: [100, 200] };
  const scene = (origin = window.origin) => ({
    floor: 0, width: 24, height: 24, window: { ...window, origin },
    flashes: {
      hits: [{ x: 5, y: 5 }],
      texts: [
        { at: { x: 5, y: 5 }, to: [1, 0], bar: 5, kind: 'critical', word: 'Critical!' },
        { at: { x: 5, y: 5 }, to: [1, 0], bar: 10, kind: 'left', word: 'hp' },
      ],
    },
  });
  const flashes = new Flashes();
  flashes.watch(scene(), 1, 0, false);
  assert.deepEqual(flashes.at(scene(), 0).hits, [], 'nothing plays for the first picture');
  flashes.watch(scene(), 2, 1000, false);
  const first = flashes.at(scene(), 1000);
  assert.deepEqual(first.hits, [{ x: 5, y: 5 }]);
  assert.deepEqual(first.texts.map(({ at: place }) => place), [{ x: 6, y: 4 }, { x: 7, y: 5 }]);
  assert.deepEqual(first.texts[0].words.map(({ color }) => color), [BN_COLORS.LGREEN, BN_COLORS.YELLOW]);
  flashes.watch(scene(), 2, 1600, false);
  const later = flashes.at(scene([101, 200]), 1600);
  assert.deepEqual(later.hits, []);
  assert.deepEqual(later.texts.map(({ at: place }) => place), [{ x: 9, y: 0 }, { x: 6, y: 5 }]);
  assert.equal(later.texts[0].words[1].color, BN_COLORS.BROWN);
  assert.deepEqual(flashes.at(scene(), 2100).texts, []);
  flashes.watch(scene(), 3, 3000, true);
  assert.deepEqual(flashes.at(scene(), 3000).texts, [], 'a still map');
});
