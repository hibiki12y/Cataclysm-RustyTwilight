import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  applyColorKey,
  DEFAULT_TILESET,
  MAX_ART_DEPTH,
  MAX_ART_NODES,
  MAX_ATLAS_SHEETS,
  MAX_COLORKEY_DIMENSION,
  MAX_MARGIN_TILES,
  parseTileConfig,
  parseTransparency,
  TileAtlas,
  validateSheetFile,
} from '../atlas.js';
import { MAX_MODAL_DOM_ROWS, windowedSlice } from '../panels.js';
import {
  accessEndedMessage,
  buildClientMessage,
  computeReconnectDelayMs,
  getSafeStorage,
  isFramedWindow,
  loadPreferences,
  MAX_EDIT_BYTES,
  MAX_EDIT_CHARS,
  MAX_RECONNECT_ATTEMPTS,
  MAX_SCENE_CELLS,
  MAX_SCENE_IDS,
  MAX_SOUND_CUES_PER_TICK,
  MAX_WS_MESSAGE_CHARS,
  packTileKey,
  parseRole,
  parseServerMessage,
  planEditSubmission,
  prepareScreenModal,
  RECONNECT_CAP_MS,
  redactApproxClockSpans,
  redactApproxClockText,
  resolveEffectiveRole,
  resolveWatcherKeyAction,
  sanitizePreferences,
  SceneReconstructor,
  selectPlayableSoundCues,
  truncateToUtf8Bytes,
  utf8ByteLength,
} from '../protocol.js';
import {
  directionArrow,
  MapRenderer,
  MAX_MEMORY_ZONES,
  MAX_VISIBLE_SPAN,
  resolveMemoryGlyphFallback,
  Viewport,
} from '../renderer.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, '..');

test('WEB-CLIENT-01: parseRole fails closed, welcome.role downgrades, and watcher allowlist blocks unknown types', () => {
  assert.equal(parseRole(''), 'player');
  assert.equal(parseRole('?foo=bar'), 'player');
  assert.equal(parseRole('?role=player'), 'player');
  assert.equal(parseRole('?ROLE=PLAYER'), 'player');
  assert.equal(parseRole('?role=%20player%20'), 'player');

  // Case variants, whitespace, unknown values, empty values, duplicates, and non-strings fail closed to 'watch'.
  for (const query of [
    '?role=watch',
    '?role=WATCH',
    '?role=Watch ',
    '?role=spectator',
    '?role=readonly',
    '?role=',
    '?role=player&role=watch',
    '?role=watch&role=player',
    '?role=player&role=player',
    '?ROLE=player&role=player',
  ]) {
    assert.equal(parseRole(query), 'watch', query);
  }
  assert.equal(parseRole(/** @type {any} */ (null)), 'watch');
  assert.equal(parseRole(/** @type {any} */ (123)), 'watch');

  // Authoritative welcome.role downgrade: watchers never escalate, player downgrades on 'watch' or unknown.
  assert.equal(resolveEffectiveRole('player', 'player'), 'player');
  assert.equal(resolveEffectiveRole('player', 'watch'), 'watch');
  assert.equal(resolveEffectiveRole('player', 'unexpected'), 'watch');
  assert.equal(resolveEffectiveRole('player', undefined), 'player');
  assert.equal(resolveEffectiveRole('watch', 'player'), 'watch');
  assert.equal(resolveEffectiveRole('watch', 'watch'), 'watch');

  // Strict watcher allowlist permits only 'inspect' and 'language'.
  assert.equal(buildClientMessage('watch', { type: 'command', command: { cmd: 'quit' } }), null);
  assert.equal(buildClientMessage('watch', { type: 'admin_reset' }), null);
  assert.equal(buildClientMessage('watch', { type: '' }), null);
  assert.equal(buildClientMessage('watch', /** @type {any} */ ({ foo: 1 })), null);
  assert.equal(buildClientMessage(/** @type {any} */ ('admin'), { type: 'inspect', x: 1, y: 1 }), null);
  assert.deepEqual(buildClientMessage('watch', { type: 'inspect', x: 1, y: 2 }), {
    type: 'inspect',
    x: 1,
    y: 2,
  });
  assert.deepEqual(buildClientMessage('watch', { type: 'language', language: 'en' }), {
    type: 'language',
    language: 'en',
  });
});

test('WEB-CLIENT-02: frame-busting detects iframes, index.html satisfies strict CSP, and zero unsafe sinks exist', () => {
  const topWin = {};
  topWin.self = topWin;
  topWin.top = topWin;
  assert.equal(isFramedWindow(topWin), false);

  const framedWin = { self: {}, top: {} };
  assert.equal(isFramedWindow(framedWin), true);

  const crossOriginWin = {
    self: {},
    get top() {
      throw new DOMException('Blocked a frame', 'SecurityError');
    },
  };
  assert.equal(isFramedWindow(crossOriginWin), true);

  const html = fs.readFileSync(path.join(WEB_DIR, 'index.html'), 'utf8');
  assert.match(html, /<meta\s+name="referrer"\s+content="no-referrer"\s*\/>/i);
  assert.match(html, /http-equiv="Content-Security-Policy"/i);
  assert.match(
    html,
    /http-equiv="Content-Security-Policy"\s+content="default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'"/,
  );
  assert.doesNotMatch(html, /\son[a-z]+\s*=/i, 'no inline event handlers');
  assert.doesNotMatch(html, /<style\b/i, 'no inline <style>');
  assert.doesNotMatch(html, /<form\b/i, 'no <form> navigation surface');
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  assert.equal(scripts.length, 1);
  assert.match(scripts[0][1], /\bsrc=["']app\.js(?:\?v=[A-Za-z0-9._-]+)?["']/);
  assert.equal(scripts[0][2].trim(), '');

  // Verify zero dangerous DOM/eval sinks across all web JS modules and no <form> creation in panels.js.
  const modules = fs.readdirSync(WEB_DIR).filter((file) => file.endsWith('.js'));
  assert.ok(modules.includes('app.js'));
  for (const file of modules) {
    const src = fs.readFileSync(path.join(WEB_DIR, file), 'utf8');
    assert.doesNotMatch(
      src,
      /\.(?:innerHTML|outerHTML)\b|insertAdjacentHTML\s*\(|document\.write\s*\(|\beval\s*\(|new\s+Function\s*\(/,
      `forbidden sink in ${file}`,
    );
    assert.doesNotMatch(
      src,
      /\b(?:setTimeout|setInterval)\s*\(\s*['"`]/,
      `string timer in ${file}`,
    );
  }
  const panelsSrc = fs.readFileSync(path.join(WEB_DIR, 'panels.js'), 'utf8');
  assert.doesNotMatch(panelsSrc, /createElement\s*\(\s*['"]form['"]\s*\)/);
});

test('the lobby, character creator and game use one revision for all linked scripts and styles', () => {
  const read = name => fs.readFileSync(path.join(WEB_DIR, name), 'utf8');
  const revision = read('index.html').match(/src="app\.js(\?v=[A-Za-z0-9._-]+)"/)?.[1];
  assert(revision);
  const check = (owner, asset) => {
    assert(asset.endsWith(revision), owner + ' references a stale asset ' + asset);
    assert(fs.existsSync(path.join(WEB_DIR, asset.slice(0, -revision.length))), asset);
  };
  for (const page of ['index.html', 'lobby.html', 'create.html']) {
    const assets = [...read(page).matchAll(/(?:href|src)="([^"]+\.(?:css|js)(?:\?[^"]*)?)"/g)];
    assert(assets.length >= 2);
    for (const [, asset] of assets) check(page, asset);
  }
  for (const file of fs.readdirSync(WEB_DIR).filter(name => name.endsWith('.js'))) {
    for (const [, asset] of read(file).matchAll(/\bfrom\s+['"](\.\/[^'"]+)['"]/g)) check(file, asset);
  }
});

test('WEB-CLIENT-03: Viewport.visible, atlas limits, iterative parseArt, AbortController, memorySprites, and WS size cap', async () => {
  // Huge map dimensions and huge margin stay strictly bounded.
  const view = new Viewport({
    projection: 'square',
    focus: { x: 500, y: 500 },
    width: 20,
    rect: { x: 0, y: 0, w: 800, h: 600 },
  });
  const t0 = performance.now();
  const vis = view.visible(1_000_000, 1_000_000, 500_000);
  assert.ok(vis.length <= MAX_VISIBLE_SPAN * MAX_VISIBLE_SPAN);
  assert.ok(performance.now() - t0 < 100);

  // Huge rect still honors MAX_VISIBLE_SPAN per axis.
  const hugeRectView = new Viewport({
    projection: 'square',
    focus: { x: 2000, y: 2000 },
    width: 1,
    rect: { x: 0, y: 0, w: 100_000, h: 100_000 },
  });
  const hugeVis = hugeRectView.visible(10_000, 10_000, 10_000);
  assert.ok(hugeVis.length <= MAX_VISIBLE_SPAN * MAX_VISIBLE_SPAN);

  // atlas.marginTiles is clamped to MAX_MARGIN_TILES even on extreme sprite overhang.
  const overhangAtlas = parseTileConfig(
    {
      tile_info: [{ width: 1, height: 1 }],
      'tiles-new': [
        {
          file: 'huge.png',
          sprite_width: 2048,
          sprite_height: 2048,
          sprite_offset_x: -2048,
          sprite_offset_y: -2048,
          tiles: [{ id: 't_giant', fg: 0 }],
        },
      ],
    },
    () => ({ width: 2048, height: 2048 }),
  );
  assert.equal(overhangAtlas.marginTiles, MAX_MARGIN_TILES);

  // Too many sheets rejected before parsing.
  assert.throws(
    () =>
      parseTileConfig(
        {
          tile_info: [{ width: 32, height: 32 }],
          'tiles-new': Array.from({ length: MAX_ATLAS_SHEETS + 1 }, (_, i) => ({
            file: `s${i}.png`,
            tiles: [{ id: `t_${i}`, fg: 0 }],
          })),
        },
        () => ({ width: 32, height: 32 }),
      ),
    /too many sprite sheets/,
  );

  // Color-key transparency & canvas dimension <= 8192x8192 validated before RGBA allocation.
  assert.throws(() => parseTransparency({ R: 256, G: 0, B: 0 }, 'a.png'), /invalid transparent color/);
  assert.throws(() => parseTransparency({ R: -1, G: 0, B: 0 }, 'a.png'), /invalid transparent color/);
  assert.throws(() => parseTransparency('black', 'a.png'), /invalid transparent color/);
  assert.throws(
    () => applyColorKey({ naturalWidth: MAX_COLORKEY_DIMENSION + 1, naturalHeight: 64 }, { R: 0, G: 0, B: 0 }, 'a.png'),
    /sheet dimensions out of bounds/,
  );
  assert.throws(
    () => applyColorKey({ naturalWidth: 8192, naturalHeight: 8192 }, { R: 0, G: 0, B: 0 }, 'a.png'),
    /sheet pixel budget exceeded/,
  );
  assert.throws(
    () => applyColorKey({ naturalWidth: 64, naturalHeight: 64 }, { R: '0', G: 0, B: 0 }, 'a.png'),
    /invalid transparent color/,
  );

  // Iterative parseArt rejects deep nesting without overflowing call stack and enforces MAX_ART_NODES.
  let deep = { id: 'leaf', fg: 0 };
  for (let i = 0; i < MAX_ART_DEPTH + 100; i += 1) {
    deep = { id: 'center', fg: 0, additional_tiles: [deep] };
  }
  assert.throws(
    () =>
      parseTileConfig(
        { tile_info: [{ width: 32, height: 32 }], 'tiles-new': [{ file: 'ok.png', tiles: [deep] }] },
        () => ({ width: 32, height: 32 }),
      ),
    /nesting too deep/,
  );

  const wide = {
    id: 't_wide',
    fg: 0,
    additional_tiles: Array.from({ length: MAX_ART_NODES + 5 }, (_, i) => ({ id: `sub_${i}`, fg: 0 })),
  };
  assert.throws(
    () =>
      parseTileConfig(
        { tile_info: [{ width: 32, height: 32 }], 'tiles-new': [{ file: 'ok.png', tiles: [wide] }] },
        () => ({ width: 32, height: 32 }),
      ),
    /node limit exceeded/,
  );

  // TileAtlas.load respects AbortController both before fetch and mid-flight during image decode.
  const ac = new AbortController();
  ac.abort();
  await assert.rejects(
    () => TileAtlas.load(DEFAULT_TILESET, { signal: ac.signal }),
    (err) => err?.name === 'AbortError',
  );

  const origFetch = globalThis.fetch;
  const origImage = globalThis.Image;
  const midAc = new AbortController();
  let lastImgSrc = null;
  globalThis.fetch = async () =>
    /** @type {any} */ ({
      ok: true,
      status: 200,
      json: async () => ({
        tile_info: [{ width: 32, height: 32 }],
        'tiles-new': [{ file: 'sheet.png', tiles: [{ id: 't_floor', fg: 0 }] }],
      }),
    });
  globalThis.Image = /** @type {any} */ (
    class MockImage {
      set src(val) {
        lastImgSrc = val;
        if (val) {
          queueMicrotask(() => midAc.abort());
        }
      }
    }
  );
  try {
    await assert.rejects(
      () => TileAtlas.load(DEFAULT_TILESET, { signal: midAc.signal }),
      (err) => err?.name === 'AbortError',
    );
    assert.equal(lastImgSrc, '', 'aborting mid-load must clear img.src');
  } finally {
    globalThis.fetch = origFetch;
    if (origImage === undefined) {
      delete globalThis.Image;
    } else {
      globalThis.Image = origImage;
    }
  }

  // MapRenderer.memorySprites enforces LRU zone cap.
  const renderer = new MapRenderer({ getContext: () => ({}) });
  for (let z = 0; z < MAX_MEMORY_ZONES + 20; z += 1) {
    renderer.rememberShownCells(
      {
        zone: `zone_${z}`,
        floor: 0,
        ids: ['t_floor'],
        cells: [{ seen: 'shown', at: { x: 1, y: 1 }, terrain: { id: 0, glyph: '.' } }],
      },
      z + 1,
    );
  }
  assert.equal(renderer.memorySprites.size, MAX_MEMORY_ZONES);
  assert.equal(renderer.memorySprites.has('zone_0:0'), false);
  assert.equal(renderer.memorySprites.has(`zone_${MAX_MEMORY_ZONES + 19}:0`), true);

  // WS frame cap rejects messages > 4 MiB before JSON.parse.
  assert.equal(MAX_WS_MESSAGE_CHARS, 4 * 1024 * 1024);
  assert.equal(parseServerMessage('{"type":"snapshot"}')?.type, 'snapshot');
  assert.equal(parseServerMessage('x'.repeat(MAX_WS_MESSAGE_CHARS + 1)), null);
  assert.equal(parseServerMessage('{"a":"' + 'x'.repeat(100) + '"}', 50), null);
  assert.equal(parseServerMessage(new Uint8Array([1, 2, 3])), null);

  // SceneReconstructor caps ids and cells.
  const recon = new SceneReconstructor();
  const manyIds = Array.from({ length: MAX_SCENE_IDS + 50 }, (_, i) => `id_${i}`);
  const full = recon.apply({
    zone: 'big',
    floor: 0,
    width: 512,
    height: 512,
    ids: manyIds,
    cells: [],
  });
  assert.equal(full.ids.length, MAX_SCENE_IDS);
  const overflowCells = [];
  for (let y = 0; y < 260; y += 1) {
    for (let x = 0; x < 260; x += 1) {
      overflowCells.push({ seen: 'memory', at: { x, y }, glyph: '.' });
    }
  }
  const capped = recon.apply({
    delta: true,
    zone: 'big',
    floor: 0,
    width: 512,
    height: 512,
    cells: overflowCells,
  });
  assert.equal(capped.cellMap.size, MAX_SCENE_CELLS);
});

test('WEB-CLIENT-04 & 05: throwing localStorage getter and Object.prototype keys never break client logic', () => {
  // Throwing localStorage getter returns null instead of crashing module boot.
  const hostileWindow = {
    get localStorage() {
      throw new DOMException('Access denied', 'SecurityError');
    },
  };
  assert.equal(getSafeStorage(hostileWindow), null);
  const fallbackPrefs = loadPreferences(getSafeStorage(hostileWindow));
  assert.equal(fallbackPrefs.tileset, DEFAULT_TILESET);

  // Zero direct window.localStorage references remain in app.js.
  const appSrc = fs.readFileSync(path.join(WEB_DIR, 'app.js'), 'utf8');
  assert.doesNotMatch(appSrc, /\bwindow\.localStorage\b/);

  const protoKeys = ['__proto__', 'constructor', 'prototype', 'toString', 'valueOf', 'hasOwnProperty'];
  const atlas = parseTileConfig(
    {
      tile_info: [{ width: 32, height: 32 }],
      'tiles-new': [{ file: 'ok.png', tiles: [{ id: 't_wall', fg: 0 }] }],
    },
    () => ({ width: 32, height: 32 }),
  );

  for (const key of protoKeys) {
    assert.equal(directionArrow(key, 'square'), '↑', `directionArrow(${key})`);
    assert.equal(directionArrow(key, 'isometric'), '↖', `directionArrow(${key}, iso)`);
    assert.equal(resolveMemoryGlyphFallback(key, null, { ids: [] }, { x: 0, y: 0 }, atlas), null);
    assert.equal(atlas.has(key), false, `atlas.has(${key})`);
    assert.equal(atlas.connected(key), false, `atlas.connected(${key})`);
    assert.equal(atlas.resolve(key), null, `atlas.resolve(${key})`);
    assert.equal(atlas.resolveOriented('t_wall', 0, key, 0)?.artName, 'base');

    const modal = prepareScreenModal(
      {
        mode: key,
        screen: {
          title: [{ text: 'CATACLYSM RUSTY TWILIGHT' }],
          body: [{ line: [{ text: 'row' }], selected: true, pick: { cmd: 'key', key: '1' } }],
        },
      },
      'en',
    );
    assert.equal(modal.titleSpans[0].text, 'CATACLYSM RUSTY TWILIGHT', `prepareScreenModal(${key})`);
  }

  // Renderer idName rejects prototype property names passed as numeric-looking ids.
  const renderer = new MapRenderer({ getContext: () => ({}) });
  assert.equal(renderer.idName({ ids: ['t_floor'] }, /** @type {any} */ ('toString')), '');
  assert.equal(renderer.idName({ ids: [12345] }, 0), '');

  // Poisoned localStorage JSON with __proto__ never pollutes Object.prototype.
  const pollutedStorage = {
    getItem: () => '{"__proto__":{"polluted":true},"tileset":"__proto__"}',
  };
  const prefs = loadPreferences(pollutedStorage);
  assert.equal(({}).polluted, undefined);
  assert.equal(sanitizePreferences({ tileset: 'constructor' }).tileset, DEFAULT_TILESET);
  assert.equal(prefs.tileset, DEFAULT_TILESET);
});

test('WEB-CLIENT-06: packTileKey & SceneReconstructor reject out-of-range and malformed tuple coordinates', () => {
  assert.equal(packTileKey(0, 0), 0);
  assert.equal(packTileKey(2, 1), 65538);
  assert.equal(packTileKey(65535, 65535), 65535 * 65536 + 65535);
  assert.equal(packTileKey(-1, 0), null);
  assert.equal(packTileKey(0, -1), null);
  assert.equal(packTileKey(65536, 0), null);
  assert.equal(packTileKey(0, 65536), null);
  assert.equal(packTileKey(1.5, 0), null);
  assert.equal(packTileKey(NaN, 0), null);
  assert.equal(packTileKey('0', 0), null);

  const recon = new SceneReconstructor();
  recon.apply({
    zone: 'valley',
    floor: 0,
    width: 132,
    height: 132,
    ids: ['t_floor'],
    cells: [
      { seen: 'shown', at: { x: 0, y: 0 }, terrain: { id: 0, glyph: '.' } },
      { seen: 'shown', at: { x: 0, y: 1 }, terrain: { id: 0, glyph: '+' } },
    ],
  });

  // Out-of-bounds (65536, 0), (-1, 5), wrong-arity tuples, and non-string glyphs cannot alias or corrupt (0,0)/(0,1).
  const next = recon.apply({
    delta: true,
    zone: 'valley',
    floor: 0,
    width: 132,
    height: 132,
    cells: [
      { seen: 'memory', at: { x: 65536, y: 0 }, glyph: 'X' },
      { seen: 'memory', at: { x: 132, y: 0 }, glyph: 'Y' },
    ],
    mem: [
      ['bad', 'coord', 'Z'],
      [-1, 5, 'Q'],
      [0, 0, 12345],
      [0, 0, '.', 'extra'],
      [0, 0],
    ],
    removed: [[65536, 0], [-1, 0], [0, 0, 'extra'], ['0', '0']],
  });

  assert.equal(next.cells.length, 2);
  assert.equal(next.cells[0].terrain.glyph, '.');
  assert.equal(next.cells[1].terrain.glyph, '+');
});

test('WEB-CLIENT-07: linear approx-clock redaction, bounded edit submit, bounded sound cues, and windowed modal rows', () => {
  // Linear-time redaction resists polynomial whitespace backtracking.
  const padded = `${' '.repeat(40_000)}Vitals 100%  Elapsed 12.34s`;
  const noMatch = `${' '.repeat(40_000)}No timestamp here`;
  const t0 = performance.now();
  const outText = redactApproxClockText(padded, true);
  const outSpans = redactApproxClockSpans([{ text: padded, fg: 114 }], true);
  const outNoMatch = redactApproxClockText(noMatch, true);
  const elapsedMs = performance.now() - t0;

  assert.ok(!outText.includes('Elapsed'));
  assert.ok(!outSpans[0].text.includes('Elapsed'));
  assert.equal(outNoMatch, noMatch);
  assert.ok(elapsedMs < 50, `expected <50ms linear redaction, took ${elapsedMs.toFixed(1)}ms`);

  // A 512-byte replacement must be a single guarded command. Invalid
  // submissions never lose a suffix or leave partial Backspaces behind.
  assert.equal(truncateToUtf8Bytes('한글abc', 5), '한');
  const previous = '🌕'.repeat(128);
  const text = '한'.repeat(127) + '🦊';
  const editor = 'chat:98:chat-yell';
  const field = { editor, text: previous, limit: 512, char_limit: 128 };
  const draft = { mode: 'panel', list: { edit: field }, editing: true };
  const command = planEditSubmission(draft, previous, text);
  assert.deepEqual(command, { cmd: 'submit_edit', editor, previous, text });
  assert.equal(buildClientMessage('watch', { type: 'command', command }), null);
  assert.equal(planEditSubmission(draft, '', text), null);
  assert.equal(planEditSubmission(draft, previous, text + '!'), null);
  assert.equal(planEditSubmission(draft, previous, '한'.repeat(2000)), null);
  assert.equal(planEditSubmission({ ...draft, editing: false }, previous, ''), null);
  const search = { mode: 'crafting', editing: true };
  assert.equal(planEditSubmission(search, 'old', 'a'.repeat(65)), null);
  assert.deepEqual(planEditSubmission(search, 'old', ''), {
    cmd: 'submit_edit', editor: 'crafting', previous: 'old', text: '',
  });
  for (const mode of ['carried', 'nearby']) {
    const editor = mode + ':source:1';
    const inventory = { editor, filter: '바닥' };
    const state = { mode, editing: true, inventory };
    assert.deepEqual(planEditSubmission(state, '바닥', '못'), {
      cmd: 'submit_edit', editor, previous: '바닥', text: '못',
    });
    assert.equal(planEditSubmission(state, '', '못'), null);
    assert.equal(planEditSubmission({ ...state, inventory: { filter: '바닥' } }, '바닥', '못'), null);
  }
  const large = { editing: true, list: { edit: { editor, text: '', limit: 2048 } } };
  assert.equal(planEditSubmission(large, '', 'x'.repeat(MAX_EDIT_CHARS + 1)), null);
  assert.equal(planEditSubmission(large, '', '🌘'.repeat(MAX_EDIT_BYTES / 4 + 1)), null);
  // Diary editors accept up to their full 2,048-byte limit in ASCII and UTF-8 Korean (#416).
  const diary = { editing: true, list: { edit: { editor: 'diary:1:body', text: '', limit: 2048 } } };
  assert.deepEqual(planEditSubmission(diary, '', 'x'.repeat(513)), {
    cmd: 'submit_edit', editor: 'diary:1:body', previous: '', text: 'x'.repeat(513),
  });
  assert.deepEqual(planEditSubmission(diary, '', '가'.repeat(342)), {
    cmd: 'submit_edit', editor: 'diary:1:body', previous: '', text: '가'.repeat(342),
  });
  assert.deepEqual(planEditSubmission(diary, '', '가'.repeat(682)), {
    cmd: 'submit_edit', editor: 'diary:1:body', previous: '', text: '가'.repeat(682),
  });
  assert.equal(planEditSubmission(diary, '', '가'.repeat(683)), null);
  assert.equal(planEditSubmission(diary, '', 'x'.repeat(2049)), null);

  // Sound cues are deduplicated by id, finite-checked, and capped per tick.
  const floodCues = Array.from({ length: 50 }, (_, i) => ({
    id: i < 5 ? 'dup_step' : `cue_${i}`,
    variant: 'default',
    volume: i === 6 ? Number.NaN : i === 7 ? -10 : 80,
  }));
  const selected = selectPlayableSoundCues(floodCues, 50);
  assert.equal(selected.length, MAX_SOUND_CUES_PER_TICK);
  assert.equal(new Set(selected.map((c) => c.id)).size, selected.length);
  assert.ok(selected.every((c) => Number.isFinite(c.gainLevel) && c.gainLevel > 0.001));

  // Modal DOM row windowing bounds huge lists while keeping selected row visible.
  const rows = Array.from({ length: 2000 }, (_, i) => ({ id: i, selected: i === 1500 }));
  const slice = windowedSlice(rows, 1500, MAX_MODAL_DOM_ROWS);
  assert.equal(slice.length, MAX_MODAL_DOM_ROWS);
  assert.ok(slice.some((r) => r.id === 1500));
});

test('WEB-CLIENT-08: watcher keyboard shortcuts never hijack modals/browser keys and style.css fixes watch cursor', () => {
  const modalSnap = { map: true, mode: 'move', question: { title: 'Quit?' } };

  // Local shortcuts remain available for watch tabs even while player modals are open.
  assert.equal(resolveWatcherKeyAction({ key: 'F2' }, modalSnap), 'toggle_language');
  assert.equal(resolveWatcherKeyAction({ key: 'F5' }, modalSnap), 'toggle_camera');
  assert.equal(resolveWatcherKeyAction({ key: 'F6' }, modalSnap), 'cycle_tileset');
  assert.equal(resolveWatcherKeyAction({ key: 'Home' }, modalSnap), 'center_camera');

  // Browser shortcuts, arrows, Space, Enter, Escape, and repeats return null (never preventDefault).
  for (const ev of [
    { key: 'r', ctrlKey: true },
    { key: 'l', ctrlKey: true },
    { key: 'w', ctrlKey: true },
    { key: 'F12' },
    { key: 'F2', repeat: true },
    { key: 'F2', ctrlKey: true },
    { key: 'ArrowUp' },
    { key: ' ' },
    { key: 'Enter' },
    { key: 'Escape' },
    { key: 'y' },
  ]) {
    assert.equal(resolveWatcherKeyAction(ev, modalSnap), null, JSON.stringify(ev));
  }

  const css = fs.readFileSync(path.join(WEB_DIR, 'style.css'), 'utf8');
  assert.match(css, /\.app-shell\.is-watch\s+#map-canvas\s*\{[^}]*cursor:\s*grab;/s);
  assert.match(css, /\.app-shell\.is-watch\s+#map-canvas:active\s*\{[^}]*cursor:\s*grabbing;/s);
});

test('WEB-CLIENT-09, 10, & 11: sheet filename hardening, malformed snapshot resilience, and capped jittered reconnect', () => {
  // validateSheetFile rejects traversal, double slashes, backslashes, percent-escapes, and non-PNGs.
  assert.equal(validateSheetFile('normal_terrain.png'), 'normal_terrain.png');
  assert.equal(validateSheetFile('sub/sheet_01.png'), 'sub/sheet_01.png');
  for (const badFile of [
    '',
    '../a.png',
    'a//b.png',
    'a\\b.png',
    '%2e%2e/a.png',
    'sheet.svg',
    'http://x/a.png',
    'a/./b.png',
    'a/../b.png',
    'a\u0000.png',
  ]) {
    assert.throws(() => validateSheetFile(badFile), /invalid sheet path|missing sheet file/, badFile);
  }

  // MapRenderer.render handles missing scene.player.at and null arrow shapes without throwing.
  const fakeCtx = {
    setTransform() {},
    fillRect() {},
    strokeRect() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    fill() {},
    stroke() {},
    fillText() {},
    imageSmoothingEnabled: true,
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    font: '',
    textAlign: '',
    textBaseline: '',
  };
  const fakeCanvas = {
    width: 400,
    height: 300,
    getContext: () => fakeCtx,
    getBoundingClientRect: () => ({ width: 400, height: 300, left: 0, top: 0 }),
  };
  const renderer = new MapRenderer(/** @type {any} */ (fakeCanvas));
  const origWindow = globalThis.window;
  globalThis.window = /** @type {any} */ ({ devicePixelRatio: 1 });
  try {
    assert.equal(renderer.render({ scene: { width: 10, height: 10, ids: [], cells: [] } }, { zoomIndex: 4, fixedCamera: false }), false);
    assert.doesNotThrow(() =>
      renderer.drawMarks(
        new Viewport({ projection: 'square', focus: { x: 0, y: 0 }, width: 32, rect: { x: 0, y: 0, w: 320, h: 320 } }),
        [null, { at: null }, { at: { x: 0, y: 0 }, shape: { arrow: null } }],
      ),
    );
  } finally {
    if (origWindow === undefined) {
      delete globalThis.window;
    } else {
      globalThis.window = origWindow;
    }
  }

  // Exponential backoff + jitter + cap on WS reconnect.
  const maxAt0 = computeReconnectDelayMs(0, () => 1);
  const maxAt1 = computeReconnectDelayMs(1, () => 1);
  const maxAt2 = computeReconnectDelayMs(2, () => 1);
  const maxAt8 = computeReconnectDelayMs(8, () => 1);
  assert.equal(maxAt0, 1000);
  assert.equal(maxAt1, 2000);
  assert.equal(maxAt2, 4000);
  assert.equal(maxAt8, RECONNECT_CAP_MS);
  assert.equal(computeReconnectDelayMs(0, () => 0), 0);
  assert.equal(computeReconnectDelayMs(3, () => 0.5), 4000);
  assert.equal(computeReconnectDelayMs(MAX_RECONNECT_ATTEMPTS, () => 0.5), null);
  assert.equal(computeReconnectDelayMs(-1, () => 0.5), null);
});

test('access decisions stop retries in both languages without treating network errors as revocations', () => {
  for (const lang of ['ko_KR', 'en_US']) {
    const decisions = [401, 403, 503].map((status) => {
      const text = accessEndedMessage(status, lang);
      assert.ok(text);
      assert.equal(accessEndedMessage(4000 + status, lang), text);
      return text;
    });
    assert.equal(new Set(decisions).size, 3);
    for (const status of [200, 409, 502, 1000, 1001, 1006, 1011, 4409]) {
      assert.equal(accessEndedMessage(status, lang), null);
    }
  }
  assert.match(accessEndedMessage(4401, 'ko'), /로그인/);
  assert.match(accessEndedMessage(401, 'en'), /Sign in/);
});
