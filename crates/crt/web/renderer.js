/**
 * Crisp pixel-art HTML5 Canvas2D map renderer for CRT.
 *
 * Projection, viewport picking, painter's order, overlays, and layer order
 * match crates/crt/src/graphics/projection.rs and terrain.rs:
 *   below (dimmed, if present) -> memory -> shown ground terrain -> furniture
 *   -> traps -> fields -> floor items (highlighted pile) -> Body
 *   -> VehicleTile (its one displayed part) -> Resident -> Creature (burning)
 *   -> Avatar (player_male/female + worn + wielded) -> revival indicators
 *   -> Status.route -> Mark
 *   -> hover/focus reticle.
 */

import { connection, variant, vehicleRotation } from './atlas.js?v=cg35';
import { hpBar } from './sidebar.js?v=cg35';
import { BN_COLORS, packTileKey, xtermColor, zoomPixels, zoomScale } from './protocol.js?v=cg35';

export const MAX_VISIBLE_SPAN = 256;
export const MAX_MEMORY_ZONES = 24;
export const MAX_ZONE_MEMORY_CELLS = 32768;
const MAX_LOOKS = 16384;

/**
 * Who looks to the left. BN turns a creature when it steps west or east, and
 * the server does not tell of it, so two following scenes are compared.
 */
export class Facing {
  constructor() {
    this.player = { x: NaN, left: false };
    this.left = new WeakSet();
    this.seen = [];
    this.place = null;
    this.monsters = null;
    this.npcs = null;
  }

  /**
   * @param {any} scene
   * @param {(id: number) => string} name
   */
  watch(scene, name) {
    const [ox, oy] = windowOrigin(scene) ?? [0, 0];
    const place = scene.window ? '' : scene.zone;
    const x = scene.player.at.x + ox;
    if (scene.player.facing !== undefined) {
      this.player.left = Boolean(scene.player.face_left);
      this.player.facing = scene.player.facing;
    } else if (place === this.place && x !== this.player.x) {
      this.player.left = x < this.player.x;
    }
    this.player.x = x;
    if (this.monsters === scene.monsters && this.npcs === scene.npcs) return;
    const old = place === this.place ? this.seen : [];
    const now = [];
    for (const npc of scene.npcs ?? []) now.push({ who: npc, key: npc.seed, at: npc.at });
    for (const m of scene.monsters ?? []) {
      now.push({ who: m, key: Number.isInteger(m.seed) ? `m:${m.seed}` : name(m.id), at: m.at });
    }
    for (const one of now) {
      one.x = one.at.x + ox;
      one.y = one.at.y + oy;
    }
    // Monsters have no name: one that is gone from its square is the nearest
    // new one of its kind. First those that did not move.
    const last = new Map(old.map(one => [`${one.x},${one.y},${one.key}`, one]));
    const moved = [];
    for (const one of now) {
      const before = last.get(`${one.x},${one.y},${one.key}`);
      if (before) {
        one.left = before.left;
        before.found = true;
      } else {
        moved.push(one);
      }
    }
    const rest = old.filter(one => !one.found);
    for (const one of moved) {
      const far = before => Math.max(Math.abs(before.x - one.x), Math.abs(before.y - one.y));
      const near = rest.filter(before => !before.found && before.key === one.key && far(before) <= 4)
        .sort((a, b) => far(a) - far(b))[0];
      one.left = Boolean(near && (near.x === one.x ? near.left : one.x < near.x));
      if (near) near.found = true;
    }
    this.left = new WeakSet(now.filter(one => one.left).map(one => one.who));
    this.seen = now.map(({ key, x: cx, y: cy, left }) => ({ key, x: cx, y: cy, left }));
    this.place = place;
    this.monsters = scene.monsters;
    this.npcs = scene.npcs;
  }
}

// Only new scenario scenes use absolute map-square origins. Do not assume
// that an arbitrary zone/floor transition is a walk to a neighboring area.
function windowOrigin(scene) {
  const pair = scene?.window?.origin;
  return Array.isArray(pair) && pair.length === 2 && pair.every(Number.isSafeInteger) ? pair : null;
}

// LOOK moves the view between floors without moving the survivor.
function playerFloor(scene) {
  return Number.isInteger(scene.floor) ? scene.floor - (scene.window?.look_dz ?? 0) : 0;
}

const FONT_MONO = '"JetBrains Mono", "Noto Sans Mono CJK KR", "Unifont", monospace';
const PALETTE = Object.freeze({
  bg: BN_COLORS.BLACK,
  unseenBg: '#191919',
  openAirBg: '#0d1926',
  openAirEdge: 'rgba(0, 240, 255, 0.14)',
  memoryFill: '#1f1713',
  memoryGlyph: '#9c8468',
  memoryBg: '#211915',
  fallbackGround: '#242424',
  white: BN_COLORS.WHITE,
  amber: BN_COLORS.YELLOW,
  aqua: BN_COLORS.LCYAN,
  red: BN_COLORS.RED,
  green: BN_COLORS.LGREEN,
  blue: BN_COLORS.LBLUE,
  magenta: BN_COLORS.LMAGENTA,
  muted: BN_COLORS.GRAY,
});

// The color blocks of a tileset's fallback.png, in the order of the palette.
const ASCII_COLORS = ['BLACK', 'RED', 'GREEN', 'YELLOW', 'BLUE', 'MAGENTA', 'CYAN', 'WHITE'];

// At low zoom the normal badges can be larger than the whole tile.
// For diamonds use the inscribed rectangle, rounded to whole pixels.
function compactMarkerBox(r) {
  if (r.h >= 12) return null;
  if (r.w === r.h) return r;
  const w = Math.max(1, Math.floor(r.w / 2));
  const h = Math.max(1, Math.floor(r.h / 2));
  return { x: r.x + Math.round((r.w - w) / 2), y: r.y + Math.round((r.h - h) / 2), w, h };
}

function drawMapDot(ctx, r, size) {
  const box = compactMarkerBox(r);
  if (box) {
    const side = Math.max(1, Math.min(size, Math.floor(box.h / 3)));
    ctx.fillRect(box.x + Math.floor((box.w - side) / 2), box.y + Math.floor((box.h - side) / 2), side, side);
    return;
  }
  const side = Math.min(size, r.h - 2);
  const half = Math.trunc(side / 2);
  ctx.fillRect(Math.round(r.x + r.w / 2 - half), Math.round(r.y + r.h / 2 - half), side, side);
}

/**
 * Open-air terrain ids whose MSX++ sprites are opaque black (rgba 0,0,0,253).
 * Skipped so lower floors and recessed sky void remain visible instead of black.
 */
export const OPEN_AIR_TERRAINS = Object.freeze(
  new Set(['t_open_air', 't_open_air_rooved', 't_open_air_rooved_outside']),
);

/** The time between two pictures of BN's idle map, in milliseconds. */
export const REDRAW_MS = 125;

/** A square and the eight around it. */
const NEAR = Object.freeze([-1, 0, 1].flatMap((dy) => [-1, 0, 1].map((dx) => [dx, dy])));

const falls = (tile, share) => ({ tile, share });
/** The `animation` of BN weather_type.json: what falls and on how many squares. */
const WEATHER_FALL = Object.freeze({
  light_drizzle: falls('weather_rain_drop', 0.01),
  drizzle: falls('weather_rain_drop', 0.01),
  rain: falls('weather_rain_drop', 0.02),
  heavy_rain: falls('weather_rain_drop', 0.02),
  thunder: falls('weather_rain_drop', 0.02),
  lightning: falls('weather_rain_drop', 0.04),
  acid_drizzle: falls('weather_acid_drop', 0.01),
  acid_rain: falls('weather_acid_drop', 0.02),
  light_flurries: falls('weather_snowflake', 0.01),
  flurries: falls('weather_snowflake', 0.01),
  snowing: falls('weather_snowflake', 0.02),
  snowstorm: falls('weather_snowflake', 0.04),
});

/** Prototype-safe sprite fallback aliases for tiles missing from smaller packs. */
export const TERRAIN_LOOKS_LIKE = Object.freeze(
  Object.assign(Object.create(null), {
    t_mud: ['t_dirt', 't_floor'],
    t_walkway: ['t_sidewalk', 't_pavement', 't_floor'],
  }),
);

/** Prototype-safe sprite fallback aliases for items missing from smaller packs. */
export const ITEM_LOOKS_LIKE = Object.freeze(
  Object.assign(Object.create(null), {
    bat_metal_bolted: ['bat_metal', 'bat'],
    medium_battery_cell: ['battery', 'light_battery_cell'],
    heavy_battery_cell: ['battery'],
  }),
);

/**
 * Semantic ASCII color name for `ASCIITileset` terrain/glyph cells.
 * @param {string} id
 * @param {string} glyph
 * @returns {string}
 */
export function asciiColorForTerrain(id, glyph) {
  if (
    id.includes('water') ||
    id.includes('river') ||
    id.includes('pool') ||
    glyph === '~'
  ) {
    return 'BLUE';
  }
  if (
    id.includes('grass') ||
    id.includes('tree') ||
    id.includes('shrub') ||
    id.includes('bush') ||
    id.includes('forest') ||
    id.includes('hedge') ||
    glyph === ',' ||
    glyph === '1' ||
    glyph === '4' ||
    glyph === '7' ||
    glyph === 'T' ||
    glyph === '♣'
  ) {
    return 'GREEN';
  }
  if (
    id.includes('dirt') ||
    id.includes('mud') ||
    id.includes('sand') ||
    id.includes('wood') ||
    id.includes('door') ||
    id.includes('stair') ||
    id.includes('window') ||
    glyph === '+' ||
    glyph === "'" ||
    glyph === '"' ||
    glyph === '<' ||
    glyph === '>' ||
    glyph === ';' ||
    glyph === ':'
  ) {
    return 'YELLOW';
  }
  return 'WHITE';
}

/**
 * Integer Bresenham line between tile coordinates (inclusive), bounded to
 * avoid pathological inputs. Used for ranged aim sightlines.
 * @param {{ x: number, y: number }} from
 * @param {{ x: number, y: number }} to
 * @param {number} [maxSteps=256]
 * @returns {Array<{ x: number, y: number }>}
 */
export function bresenhamLine(from, to, maxSteps = 256) {
  if (
    !from ||
    !to ||
    !Number.isFinite(from.x) ||
    !Number.isFinite(from.y) ||
    !Number.isFinite(to.x) ||
    !Number.isFinite(to.y)
  ) {
    return [];
  }
  let x0 = Math.trunc(from.x);
  let y0 = Math.trunc(from.y);
  const x1 = Math.trunc(to.x);
  const y1 = Math.trunc(to.y);
  const dx = Math.abs(x1 - x0);
  const dy = -Math.abs(y1 - y0);
  const sx = x0 < x1 ? 1 : -1;
  const sy = y0 < y1 ? 1 : -1;
  let err = dx + dy;
  const pts = [];
  for (let i = 0; i < maxSteps; i += 1) {
    pts.push({ x: x0, y: y0 });
    if (x0 === x1 && y0 === y1) break;
    const e2 = 2 * err;
    if (e2 >= dy) {
      err += dy;
      x0 += sx;
    }
    if (e2 <= dx) {
      err += dx;
      y0 += sy;
    }
  }
  return pts;
}

/**
 * @param {string} color
 * @returns {string}
 */
function asciiCssColor(color) {
  switch (color) {
    case 'GREEN':
      return PALETTE.green;
    case 'BLUE':
      return PALETTE.blue;
    case 'YELLOW':
      return PALETTE.amber;
    case 'CYAN':
      return PALETTE.aqua;
    case 'RED':
      return PALETTE.red;
    case 'MAGENTA':
      return PALETTE.magenta;
    default:
      return PALETTE.white;
  }
}

const WALL_GLYPHS = Object.freeze(
  new Set(['#', '|', '─', '│', '┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼']),
);

/**
 * Maps a remembered ASCII glyph (`Cell::Memory`) to representative BN sprite
 * candidates when a tile was already out of FOV before this tab observed it
 * (e.g. loaded save or late-joining watcher). Never inspects unseen tiles.
 */
const MEMORY_GLYPH_MAP = Object.freeze(
  Object.assign(Object.create(null), {
    '.': { terrain: ['t_floor'] },
    ',': { terrain: ['t_grass', 't_dirt'] },
    ';': { terrain: ['t_dirt', 't_floor'] },
    ':': { terrain: ['t_dirt', 't_floor'] },
    '+': { terrain: ['t_door_c'] },
    "'": { terrain: ['t_door_o'] },
    '"': { terrain: ['t_window', 't_window_domestic'] },
    '{': { terrain: ['t_floor'], furniture: ['f_rack', 'f_locker', 'f_bookcase'] },
    h: { terrain: ['t_floor'], furniture: ['f_chair'] },
    H: { terrain: ['t_floor'], furniture: ['f_bench', 'f_table'] },
    c: { terrain: ['t_floor'], furniture: ['f_counter'] },
    '6': { terrain: ['t_floor'], furniture: ['f_console'] },
    O: { terrain: ['t_floor'], furniture: ['f_crate_c'] },
    '>': { terrain: ['t_stairs_down', 't_wood_stairs_down'] },
    '<': { terrain: ['t_stairs_up', 't_wood_stairs_up'] },
    '~': { terrain: ['t_water_sh'] },
    '1': { terrain: ['t_tree_young', 't_tree'] },
    '4': { terrain: ['t_tree'] },
    '7': { terrain: ['t_tree'] },
    T: { terrain: ['t_tree'] },
    '♣': { terrain: ['t_tree'] },
    '0': { terrain: ['t_shrub', 't_window'] },
    '=': { terrain: ['t_fence', 't_chainfence'] },
  }),
);

/**
 * Checks whether an already-known cell (shown or memory) looks like a wall so
 * remembered wall tiles compute 4-bit autotile links cleanly without FoW leaks.
 * @param {any} cell
 * @param {any} scene
 * @returns {boolean}
 */
function isKnownWallCell(cell, scene) {
  if (!cell) return false;
  if (cell.seen === 'memory') {
    return WALL_GLYPHS.has(cell.glyph);
  }
  if (cell.seen === 'shown' && cell.terrain) {
    if (WALL_GLYPHS.has(cell.terrain.glyph)) return true;
    const tid = cell.terrain.id;
    const raw =
      Array.isArray(scene?.ids) && Number.isInteger(tid) && tid >= 0 && tid < scene.ids.length
        ? scene.ids[tid]
        : '';
    const name = typeof raw === 'string' ? raw : '';
    return name.startsWith('t_wall') || name.endsWith('_wall') || name === 't_rock';
  }
  return false;
}

/**
 * Resolves a fallback sprite description for an uncached `Cell::Memory` glyph
 * using only the current tile's glyph and known neighbors in `cellMap`.
 * @param {string} glyph
 * @param {Map<number, any> | null} cellMap
 * @param {any} scene
 * @param {{ x: number, y: number }} pos
 * @param {{ has: (id: string) => boolean, name?: string } | null} atlas
 * @returns {{ terrain: { name: string, links: number, glyph: string }, furniture: { name: string, links: number, glyph: string } | null } | null}
 */
export function resolveMemoryGlyphFallback(glyph, cellMap, scene, pos, atlas) {
  if (!atlas || atlas.name === 'ASCIITileset' || typeof glyph !== 'string') {
    return null;
  }
  const pick = (list) => {
    if (!Array.isArray(list)) return null;
    for (const id of list) {
      if (atlas.has(id)) return id;
    }
    return null;
  };
  if (WALL_GLYPHS.has(glyph)) {
    const wallId = pick(['t_wall', 't_concrete_wall', 't_rock']);
    if (!wallId) return null;
    let links = 0;
    if (cellMap && pos && Number.isInteger(pos.x) && Number.isInteger(pos.y)) {
      const dirs = [
        [0, -1, 1],
        [1, 0, 2],
        [0, 1, 4],
        [-1, 0, 8],
      ];
      for (const [dx, dy, bit] of dirs) {
        const key = packTileKey(pos.x + dx, pos.y + dy);
        if (key !== null) {
          const neighbor = cellMap.get(key);
          if (isKnownWallCell(neighbor, scene)) {
            links |= bit;
          }
        }
      }
    }
    return { terrain: { name: wallId, links, glyph }, furniture: null };
  }
  const entry = Object.hasOwn(MEMORY_GLYPH_MAP, glyph) ? MEMORY_GLYPH_MAP[glyph] : null;
  if (!entry) return null;
  const terrainId = pick(entry.terrain);
  if (!terrainId) return null;
  const furnId = entry.furniture ? pick(entry.furniture) : null;
  return {
    terrain: { name: terrainId, links: 0, glyph },
    furniture: furnId ? { name: furnId, links: 0, glyph } : null,
  };
}

/**
 * Pictures for the remembered squares that this page never saw itself, as
 * after a reload. The nearest known ground of the same letter lends its
 * picture along touching squares of that letter, so dirt stays dirt and a
 * room behind a wall does not take it over. Ground that is rare among the
 * known squares of its letter lends nothing, or one floor would run out of
 * an open house over the fields. It reads only what is known.
 * @param {Map<number, any>} cellMap
 * @param {Map<number, any>} mem
 * @returns {Map<number, { terrain: { name: string, links: number, glyph: string }, furniture: null }>}
 */
export function guessMemory(cellMap, mem) {
  const kind = (glyph) => (WALL_GLYPHS.has(glyph) ? '#' : glyph);
  const steps = [[0, -1, 1], [1, 0, 2], [0, 1, 4], [-1, 0, 8]];
  const beside = (key, dx, dy) => packTileKey((key % 65536) + dx, Math.floor(key / 65536) + dy);
  const open = (key) => cellMap.get(key)?.seen === 'memory' && !mem.has(key);
  const names = new Map();
  let edge = [];
  const count = new Map();
  const most = new Map();
  for (const [key, { terrain, furniture }] of mem) {
    if (furniture || !terrain.name) continue;
    const letter = kind(terrain.glyph);
    const n = (count.get(terrain.name) ?? 0) + 1;
    count.set(terrain.name, n);
    most.set(letter, Math.max(most.get(letter) ?? 0, n));
    edge.push([key, terrain.name, letter]);
  }
  edge = edge.filter(([, name, letter]) => letter === '#' || count.get(name) * 4 >= most.get(letter));
  while (edge.length > 0) {
    const next = [];
    for (const [key, name, letter] of edge) {
      for (const [dx, dy] of steps) {
        const to = beside(key, dx, dy);
        if (to === null || names.has(to) || !open(to) || kind(cellMap.get(to).glyph) !== letter) continue;
        names.set(to, name);
        next.push([to, name, letter]);
      }
    }
    edge = next;
  }
  const guesses = new Map();
  for (const [key, name] of names) {
    const { glyph } = cellMap.get(key);
    let links = 0;
    for (const [dx, dy, bit] of steps) {
      const to = beside(key, dx, dy);
      const known = mem.get(to)?.terrain;
      const joined = WALL_GLYPHS.has(glyph)
        ? WALL_GLYPHS.has(known?.glyph ?? cellMap.get(to)?.glyph)
        : (known?.name ?? names.get(to)) === name;
      if (joined) links |= bit;
    }
    guesses.set(key, { terrain: { name, links, glyph }, furniture: null });
  }
  return guesses;
}

/**
 * Maps a Mark Tone string to CSS RGB/hex.
 * @param {string} tone
 * @returns {string}
 */
export function toneColor(tone) {
  switch (tone) {
    case 'good':
      return PALETTE.aqua;
    case 'warn':
      return PALETTE.amber;
    case 'danger':
      return PALETTE.red;
    case 'muted':
      return PALETTE.muted;
    default:
      return PALETTE.white;
  }
}

/**
 * @param {string} hex
 * @param {number} alpha
 * @returns {string}
 */
function hexRgba(hex, alpha) {
  const n = parseInt(hex.slice(1), 16);
  const r = (n >> 16) & 0xff;
  const g = (n >> 8) & 0xff;
  const b = n & 0xff;
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

/**
 * Euclidean division matching Rust i32::div_euclid for positive divisor.
 * @param {number} a
 * @param {number} b
 * @returns {number}
 */
function divEuclid(a, b) {
  return Math.floor(a / b);
}

/**
 * BN player_to_screen basis matching graphics/projection.rs.
 * @param {'square' | 'isometric'} projection
 * @param {number} width
 * @param {number} x
 * @param {number} y
 * @param {boolean} [alignPixels] Set to false to keep fractional camera offsets.
 * @returns {[number, number]}
 */
export function projectionOffset(projection, width, x, y, alignPixels = true) {
  if (projection === 'isometric') {
    const dx = ((x + y) * width) / 2;
    const dy = ((y - x) * width) / 4;
    return alignPixels ? [Math.trunc(dx), Math.trunc(dy)] : [dx, dy];
  }
  return [x * width, y * width];
}

/**
 * @param {'square' | 'isometric'} projection
 * @param {number} x
 * @param {number} y
 * @returns {[number, number]}
 */
export function unproject(projection, x, y) {
  if (projection === 'isometric') {
    return [x - 2 * y, x + 2 * y];
  }
  return [x, y];
}

/**
 * Preserves screen-relative camera pan when switching between square and iso.
 * @param {'square' | 'isometric'} from
 * @param {[number, number]} pan
 * @param {number} width
 * @param {'square' | 'isometric'} to
 * @param {number} nextWidth
 * @returns {[number, number]}
 */
export function reprojectPan(from, pan, width, to, nextWidth) {
  // A vertical step in an odd-width isometric tile spans half a pixel
  // beyond the integer grid. Keep it through every zoom and tileset change.
  const [x, y] = from === to ? pan : projectionOffset(to, 1, ...unproject(from, pan[0], pan[1]), false);
  const resize = value => Math.max(-65536, Math.min(65536, value * nextWidth / width));
  return [resize(x), resize(y)];
}

/**
 * Exact isometric/square viewport transform matching graphics/projection.rs.
 */
export class Viewport {
  /**
   * @param {{
   *   projection: 'square' | 'isometric',
   *   focus: { x: number, y: number },
   *   width: number,
   *   spriteHeight?: number,
   *   rect: { x: number, y: number, w: number, h: number },
   *   pan?: [number, number],
   *   motion?: [number, number],
   *   fixed?: boolean,
   * }} opts
   */
  constructor(opts) {
    this.projection = opts.projection;
    this.width =
      typeof opts.width === 'number' && Number.isFinite(opts.width) && opts.width > 0
        ? Math.min(256, Math.trunc(opts.width))
        : 32;
    this.spriteHeight = opts.spriteHeight;
    this.rect = opts.rect;
    this.motion = opts.motion ?? [0, 0];
    const cx = opts.rect.x + Math.trunc(opts.rect.w / 2);
    const cy = opts.rect.y + Math.trunc(opts.rect.h / 2);
    const [fx, fy] = projectionOffset(opts.projection, this.width, opts.focus.x, opts.focus.y);
    const pan = opts.pan ?? [0, 0];
    const drift = opts.fixed ? [0, 0] : this.motion;
    // Painting and pointer selection share the same pixel-aligned origin.
    this.originX = cx - fx + Math.round(pan[0]) + drift[0];
    this.originY = cy - fy + Math.round(pan[1]) + drift[1];
  }

  /**
   * @param {{ x: number, y: number }} pos
   * @returns {{ x: number, y: number, w: number, h: number }}
   */
  square(pos) {
    const [ox, oy] = projectionOffset(this.projection, this.width, pos.x, pos.y);
    const h = this.projection === 'isometric' ? Math.trunc(this.width / 2) : this.width;
    const rect = {
      x: this.originX + ox - Math.trunc(this.width / 2),
      y: this.originY + oy - Math.trunc(h / 2),
      w: this.width,
      h,
    };
    if (this.spriteHeight) rect.spriteHeight = this.spriteHeight;
    return rect;
  }

  /**
   * @param {number} px
   * @param {number} py
   * @returns {[number, number]}
   */
  local(px, py) {
    const [ux, uy] = unproject(this.projection, px - this.originX, py - this.originY);
    const half = Math.trunc(this.width / 2);
    return [divEuclid(ux + half, this.width), divEuclid(uy + half, this.width)];
  }

  /**
   * @param {number} px
   * @param {number} py
   * @returns {{ x: number, y: number } | null}
   */
  pick(px, py) {
    const r = this.rect;
    if (px < r.x || px >= r.x + r.w || py < r.y || py >= r.y + r.h) {
      return null;
    }
    const [x, y] = this.local(px, py);
    if (x < 0 || y < 0 || x > 65535 || y > 65535) {
      return null;
    }
    return { x, y };
  }

  /**
   * Returns bounding tile coordinates intersecting the padded viewport clip rect.
   * @param {number} mapWidth
   * @param {number} mapHeight
   * @param {number} margin
   * @returns {Array<{ x: number, y: number }>}
   */
  visible(mapWidth, mapHeight, margin) {
    const safeW =
      typeof mapWidth === 'number' && Number.isFinite(mapWidth)
        ? Math.max(0, Math.min(65536, Math.trunc(mapWidth)))
        : 0;
    const safeH =
      typeof mapHeight === 'number' && Number.isFinite(mapHeight)
        ? Math.max(0, Math.min(65536, Math.trunc(mapHeight)))
        : 0;
    if (safeW === 0 || safeH === 0) {
      return [];
    }
    const maxMargin = Math.max(this.width * 10, 640);
    const safeMargin =
      typeof margin === 'number' && Number.isFinite(margin)
        ? Math.max(0, Math.min(margin, maxMargin))
        : 0;
    const left = this.rect.x - safeMargin;
    const top = this.rect.y - safeMargin;
    const right = this.rect.x + this.rect.w + safeMargin;
    const bottom = this.rect.y + this.rect.h + safeMargin;
    const corners = [
      this.local(left, top),
      this.local(left, bottom),
      this.local(right, top),
      this.local(right, bottom),
    ];
    let minX = corners[0][0];
    let maxX = corners[0][0];
    let minY = corners[0][1];
    let maxY = corners[0][1];
    for (let i = 1; i < corners.length; i += 1) {
      const [cx, cy] = corners[i];
      if (cx < minX) minX = cx;
      if (cx > maxX) maxX = cx;
      if (cy < minY) minY = cy;
      if (cy > maxY) maxY = cy;
    }
    let x0 = Math.max(0, Math.min(safeW, minX));
    let x1 = Math.max(0, Math.min(safeW, maxX + 1));
    let y0 = Math.max(0, Math.min(safeH, minY));
    let y1 = Math.max(0, Math.min(safeH, maxY + 1));
    if (x1 - x0 > MAX_VISIBLE_SPAN) {
      const midX = Math.floor((x0 + x1) / 2);
      x0 = Math.max(0, midX - Math.floor(MAX_VISIBLE_SPAN / 2));
      x1 = Math.min(safeW, x0 + MAX_VISIBLE_SPAN);
    }
    if (y1 - y0 > MAX_VISIBLE_SPAN) {
      const midY = Math.floor((y0 + y1) / 2);
      y0 = Math.max(0, midY - Math.floor(MAX_VISIBLE_SPAN / 2));
      y1 = Math.min(safeH, y0 + MAX_VISIBLE_SPAN);
    }
    const out = [];
    for (let y = y0; y < y1; y += 1) {
      for (let x = x0; x < x1; x += 1) {
        const sq = this.square({ x, y });
        if (sq.x < right && sq.x + sq.w > left && sq.y < bottom && sq.y + sq.h > top) {
          out.push({ x, y });
        }
      }
    }
    return out;
  }
}

const ARROW_RING = Object.freeze(['↑', '↗', '→', '↘', '↓', '↙', '←', '↖']);
const DIR_STEP = Object.freeze(
  Object.assign(Object.create(null), {
    north: 0,
    north_east: 1,
    east: 2,
    south_east: 3,
    south: 4,
    south_west: 5,
    west: 6,
    north_west: 7,
  }),
);

/**
 * Matches graphics/terrain.rs arrow(to, projection).
 * @param {string} to
 * @param {'square' | 'isometric'} projection
 * @returns {string}
 */
export function directionArrow(to, projection) {
  const step = typeof to === 'string' && Object.hasOwn(DIR_STEP, to) ? DIR_STEP[to] : 0;
  const turn = projection === 'isometric' ? 7 : 0;
  return ARROW_RING[(step + turn) % 8];
}

/**
 * The haze of BN over the sprites of a lower floor: `base_overlay_alpha` for
 * each floor in cata_tiles::draw_from_id_string, and once more for the first.
 * @param {number} depth
 * @returns {number} alpha in 0..1
 */
export function belowHaze(depth) {
  const floors = Math.max(1, Math.trunc(depth ?? 1));
  return Math.min(192, 24 * (floors + 1)) / 255;
}

/** BN shows one square of a blast in 100 ms with ANIMATION_DELAY 10. */
const BLAST_STEP_MS = 100;
/** `explosion_animation` waits 7 times ANIMATION_DELAY for each ring. */
const RING_STEPS = 0.7;
/** The fragments take the time of three squares, then the pressure starts. */
const SHARD_STEPS = 3;

/** A fixed number from 0 to 1 for a square, so that no frame flickers. */
function squareDraw(x, y, salt) {
  let n = Math.imul(x + 1, 374761393) ^ Math.imul(y + 1, 668265263) ^ Math.imul(salt + 1, 2147483629);
  n = Math.imul(n ^ (n >>> 13), 1274126177);
  return ((n ^ (n >>> 16)) >>> 0) / 4294967296;
}

/**
 * When each square of a blast shows what, in ms from its start, after BN
 * `ExplosionProcess::init_event_queue`, `blast_tile` and `draw_explosion`.
 * @param {{ kind: string, at: number[], radius: number, shards?: number, level?: number,
 *   squares?: number[][], hits?: number[][] }} blast
 * @returns {Array<{ x: number, y: number, from: number, to: number, what: string, level: number }>}
 */
export function blastFrames(blast) {
  const frames = [];
  const [cx, cy] = blast.at;
  const distance = ([x, y]) => Math.hypot(x - cx, y - cy);
  const add = (what, [x, y], from, to, level = 0) => frames.push({
    x, y, what, level, from: from * BLAST_STEP_MS, to: to * BLAST_STEP_MS,
  });
  const hits = blast.hits ?? [];
  const squares = blast.squares ?? [];
  if (blast.kind !== 'fire') {
    // One ring more every 70 ms, and all of them vanish together.
    for (const at of squares) {
      const d = Math.max(Math.abs(at[0] - cx), Math.abs(at[1] - cy));
      if (d > 0) add(blast.kind, at, (d - 1) * RING_STEPS, blast.radius * RING_STEPS);
    }
    return frames;
  }
  for (const at of hits) {
    const part = distance(at) / Math.max(1, blast.shards ?? 1) + squareDraw(at[0], at[1], 1) * 0.4 - 0.2;
    const from = SHARD_STEPS * Math.min(1, Math.max(0, part));
    add('shard', at, from, from + 0.8);
  }
  const start = hits.length ? SHARD_STEPS : 0;
  for (const at of squares) {
    const from = start + distance(at);
    const part = distance(at) / Math.max(1, blast.radius);
    const burns = 1 + (2 + 2 * squareDraw(at[0], at[1], 2)) * Math.max(0.1, 1.1 - part);
    add('fire', at, from + 0.5, from + 0.5 + burns, blast.level ?? 1);
    const thin = 2 * part - 1;
    const smokes = thin > 0 ? blast.radius * squareDraw(at[0], at[1], 3) * Math.max(0, 1.1 - thin) : 0;
    add('smoke', at, from, from + 0.5 + smokes);
  }
  return frames;
}

/**
 * Builds the painter-order layer list matching graphics/terrain.rs terrain().
 * `below` sits immediately after `ground` so it is never painted over by
 * t_open_air/fallback ground, and isometric sorts keep ground -> below ->
 * objects -> actors order within each checkerboard cell.
 * @param {any} scene
 * @param {Array<{ x: number, y: number }>} visiblePositions
 * @param {Viewport} view
 * @param {[number, number]} motion
 * @param {(r: { x: number, y: number, w: number, h: number }) => boolean} inBounds
 * @param {Map<number, any>} cellMap
 * @param {Map<number, any> | null} belowMap
 */
export function buildRenderLayers(scene, visiblePositions, view, motion, inBounds, cellMap, belowMap) {
  /** @type {Array<{ sortY: number, sortX: number, order: number, pos: any, dst: any, kind: string, data: any }>} */
  const layers = [];
  /** @type {Array<{ sortY: number, sortX: number, order: number, pos: any, dst: any, kind: string, data: any }>} */
  const objects = [];
  let seq = 0;

  for (const pos of visiblePositions) {
    const key = packTileKey(pos.x, pos.y);
    if (key === null) continue;
    const dst = view.square(pos);
    const cell = cellMap.get(key) ?? null;
    layers.push({
      sortY: dst.y + dst.h,
      sortX: dst.x,
      order: seq++,
      pos,
      dst,
      kind: 'ground',
      data: cell,
    });
    const belowCell = belowMap ? belowMap.get(key) : null;
    if (belowCell) {
      layers.push({
        sortY: dst.y + dst.h,
        sortX: dst.x,
        order: seq++,
        pos,
        dst,
        kind: 'below',
        data: belowCell,
      });
    }
    if (cell && cell.seen === 'shown' && (cell.furniture || cell.contents)) {
      objects.push({
        sortY: dst.y + dst.h,
        sortX: dst.x,
        order: seq++,
        pos,
        dst,
        kind: 'objects',
        data: cell,
      });
    }
  }

  for (const obj of objects) {
    obj.order = seq++;
    layers.push(obj);
  }
  for (const body of scene.bodies ?? []) {
    if (!body?.at || typeof body.at.x !== 'number' || typeof body.at.y !== 'number') continue;
    const dst = view.square(body.at);
    if (inBounds(dst)) {
      layers.push({ sortY: dst.y + dst.h, sortX: dst.x, order: seq++, pos: body.at, dst, kind: 'body', data: body });
    }
  }
  // BN draws the displayed vehicle part over the items, corpses included.
  for (const { pos, dst, data } of objects) {
    const vehicle = data.contents?.vehicle;
    if (vehicle) {
      layers.push({ sortY: dst.y + dst.h, sortX: dst.x, order: seq++, pos, dst, kind: 'vehicle', data: vehicle });
    }
  }
  for (const npc of scene.npcs ?? []) {
    if (!npc?.at || typeof npc.at.x !== 'number' || typeof npc.at.y !== 'number') continue;
    const dst = view.square(npc.at);
    if (inBounds(dst)) {
      layers.push({ sortY: dst.y + dst.h, sortX: dst.x, order: seq++, pos: npc.at, dst, kind: 'npc', data: npc });
    }
  }
  for (const monster of scene.monsters ?? []) {
    if (!monster?.at || typeof monster.at.x !== 'number' || typeof monster.at.y !== 'number') continue;
    const dst = view.square(monster.at);
    if (inBounds(dst)) {
      layers.push({ sortY: dst.y + dst.h, sortX: dst.x, order: seq++, pos: monster.at, dst, kind: 'monster', data: monster });
    }
  }

  const revivals = layers.filter((layer) => layer.kind === 'body' && layer.data.rises);
  const playerDst = view.square(scene.player.at);
  playerDst.x -= motion[0];
  playerDst.y -= motion[1];
  if (!scene.window?.look_dz) layers.push({
    sortY: playerDst.y + playerDst.h,
    sortX: playerDst.x,
    order: seq++,
    pos: scene.player.at,
    dst: playerDst,
    kind: 'player',
    data: scene.player,
  });

  for (const body of revivals) {
    layers.push({ ...body, order: seq++, kind: 'revival' });
  }

  if (view.projection === 'isometric') {
    layers.sort((a, b) => {
      if (a.sortY !== b.sortY) return a.sortY - b.sortY;
      if (a.sortX !== b.sortX) return a.sortX - b.sortX;
      return a.order - b.order;
    });
  }

  return { layers, playerDst };
}

/**
 * Builds a fast coordinate-keyed lookup map for cells in one Scene.
 * @param {Array<any>} cells
 * @returns {Map<number, any>}
 */
function indexCells(cells) {
  const map = new Map();
  if (!Array.isArray(cells)) {
    return map;
  }
  for (const cell of cells) {
    if (!cell?.at) continue;
    const key = packTileKey(cell.at.x, cell.at.y);
    if (key !== null) {
      map.set(key, cell);
    }
  }
  return map;
}

/**
 * The tile that BN draws for a mark of the server, or null for a sign that BN
 * does not have.
 * @param {{ shape?: any, tone?: string, glyph?: string | null }} mark
 * @param {boolean} targeting the squares of an open question for a direction
 */
function markTile({ shape, tone, glyph }, targeting) {
  if (glyph === '?') return shape === 'frame' ? 'infrared_creature' : 'footstep';
  if (glyph) return null;
  if (shape === 'frame') return 'cursor';
  return shape === 'fill' && targeting && tone === 'good' ? 'highlight' : null;
}

/** BN shows a blow for one picture. */
const HIT_MS = 60;
/** `scrollingcombattext::iMaxSteps`, one step for each `REDRAW_MS`. */
const TEXT_STEPS = 8;
// The new and the old color of the bar and of the word, `msgtype_to_color`.
const [GOOD, BAD, PLAIN] = [['LGREEN', 'GREEN'], ['LRED', 'RED'], ['WHITE', 'GRAY']];
const TEXT_COLORS = {
  dealt: [GOOD, GOOD],
  critical: [GOOD, ['YELLOW', 'BROWN']],
  grazing: [GOOD, ['LBLUE', 'BLUE']],
  left: [GOOD, PLAIN],
  taken: [BAD, PLAIN],
};

/**
 * Plays `scene.flashes` once for each new action. Squares are kept in the
 * coordinates of the world, for the window moves while a text drifts.
 */
export class Flashes {
  constructor() {
    this.action = null;
    this.floor = 0;
    this.start = -Infinity;
    this.now = {};
    this.texts = [];
  }

  watch(scene, action, nowMs, still) {
    if (typeof action !== 'number' || action === this.action) return;
    const fresh = this.action !== null && action > this.action;
    this.action = action;
    if (!fresh || this.floor !== scene.floor) this.texts = [];
    this.floor = scene.floor;
    this.now = {};
    if (!fresh || still || !scene.flashes) return;
    const [ox, oy] = windowOrigin(scene) ?? [0, 0];
    const abs = ({ x, y }) => ({ x: x + ox, y: y + oy });
    const { hits = [], shots = [], texts = [] } = scene.flashes;
    this.start = nowMs;
    this.now = {
      hits: hits.map(abs),
      shots: shots.map((shot) => ({ ...shot, path: shot.path.map(({ at, to }) => ({ at: abs(at), to })) })),
    };
    this.texts = this.texts.filter(({ start }) => nowMs - start < TEXT_STEPS * REDRAW_MS);
    for (const text of texts) this.add({ ...text, at: abs(text.at), start: nowMs });
  }

  /** `scrollingcombattext::add`: later texts push the older ones ahead. */
  add(text) {
    let [dx, dy] = text.to;
    if (text.kind === 'left') {
      this.texts = this.texts.filter(({ kind }) => kind !== 'left');
      [dx, dy] = [dx < 0 ? -1 : 1, 0];
    } else if (dy === 0) {
      // The two sides belong to the health of the creature.
      [dx, dy] = [dx || -1, this.action % 2 ? 1 : -1];
    }
    let ahead = 0;
    for (const old of [...this.texts].reverse()) {
      const step = Math.floor((text.start - old.start) / REDRAW_MS) + old.ahead;
      if (old.dx === dx && old.dy === dy && step === ahead) {
        ahead += 1;
        old.ahead += 1;
      }
    }
    this.texts.push({ ...text, dx, dy, ahead: 0 });
  }

  /** What to draw at this time, in the squares of `scene`. */
  at(scene, nowMs) {
    const [ox, oy] = windowOrigin(scene) ?? [0, 0];
    const here = ({ x, y }) => ({ x: x - ox, y: y - oy });
    const { hits = [], shots = [] } = this.now;
    const brief = nowMs - this.start < HIT_MS;
    const texts = [];
    for (const { at, dx, dy, ahead, start, kind, bar, word } of this.texts) {
      const step = Math.floor(Math.max(0, nowMs - start) / REDRAW_MS) + 1;
      if (step > TEXT_STEPS) continue;
      const [first, second] = TEXT_COLORS[kind] ?? TEXT_COLORS.dealt;
      const old = Number(step >= TEXT_STEPS / 2);
      const words = [{ text: hpBar(bar, 10)[0].text, color: BN_COLORS[first[old]] }];
      if (word) {
        const color = BN_COLORS[second[old]];
        if (dx < 0) words.unshift({ text: `${word} `, color });
        else words.push({ text: ` ${word}`, color });
      }
      const way = kind === 'left' ? ahead + 1 : ahead + step;
      const { x, y } = here(at);
      texts.push({
        at: { x: x + dx * way + (dx < 0 ? 1 : 0) + (dy === 0 ? dx : 0), y: y + dy * way + (dx === 0 ? dy : 0) },
        side: dx,
        words,
      });
    }
    return {
      hits: brief ? hits.map(here) : [],
      shots: brief ? shots.map((shot) => ({ ...shot, path: shot.path.map(({ at, to }) => ({ at: here(at), to })) })) : [],
      texts,
    };
  }
}

/**
 * Renders the game Scene on an HTML5 Canvas2D element with crisp pixel art.
 */
export class MapRenderer {
  /**
   * @param {HTMLCanvasElement} canvas
   */
  constructor(canvas) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d', { alpha: false });
    /** @type {import('./atlas.js').TileAtlas | null} */
    this.atlas = null;
    /** A pack that takes over once it has every picture of the frame. @type {import('./atlas.js').TileAtlas | null} */
    this.coming = null;
    /** Whether the canvas still shows an older frame, for want of a picture. */
    this.held = false;
    /** @type {HTMLCanvasElement | null} */
    this.lastFrame = null;
    /** @type {Viewport | null} */
    this.viewport = null;
    this.mapSize = { width: 0, height: 0 };
    this.logicalWidth = 800;
    this.logicalHeight = 600;
    this.dpr = 1;

    // Camera state owned by the front end.
    this.zone = '';
    this.floor = 0;
    this.renderedFloor = 0;
    /** @type {number[] | null} */
    this.worldOrigin = null;
    /** @type {{ x: number, y: number } | null} */
    this.anchor = null;
    /** @type {[number, number]} */
    this.pan = [0, 0];
    this.beforeLook = null;
    this.lookView = null;
    this.aimView = null;
    /** @type {{ start: number, dx: number, dy: number } | null} */
    this.motion = null;
    /** Squares of running blasts at absolute positions. */
    this.blasts = [];
    /** @type {{ x: number, y: number } | null} */
    this.lastFocus = null;
    /** @type {{ x: number, y: number } | null} */
    this.hovered = null;
    /** @type {{ width: number, height: number, cellsRef: any, map: Map<number, any> } | null} */
    this.cellCache = null;
    /** @type {{ ref: any, map: Map<number, any> } | null} */
    this.belowCache = null;
    /**
     * Client-side sprite memory per `zone:floor` containing only terrain and
     * furniture already revealed in `Cell::Shown` during this session.
     * Stores string id names so reordering `scene.ids` never mis-maps sprites.
     * @type {Map<string, Map<number, { terrain: { name: string, links: number, glyph: string }, furniture: { name: string, links: number, glyph: string } | null }>>}
     */
    this.memorySprites = new Map();
    /** Pictures of `guessMemory` for the current zone and floor. */
    this.guessed = new Map();
    /** @type {Map<string, { tiles: string[], glyph: string, color: number }>} */
    this.looks = new Map();
    this.facing = new Facing();
    this.flashes = new Flashes();
    /** @type {number | null} */
    this.lastAction = null;
    /** @type {any} */
    this.lastRememberedScene = null;
  }

  /**
   * Clears cached out-of-FOV sprites (e.g. on restart, new session, or reconnect).
   */
  resetMemory() {
    this.memorySprites.clear();
    this.guessed = new Map();
    this.flashes = new Flashes();
    this.lastAction = null;
    this.lastRememberedScene = null;
    this.viewport = null;
    this.worldOrigin = null;
    this.lastFocus = null;
    this.anchor = null;
    this.beforeLook = null;
    this.lookView = null;
    this.aimView = null;
    this.pan = [0, 0];
    this.motion = null;
    this.blasts = [];
    this.hovered = null;
  }

  /**
   * Starts the blasts of one action. They run one after the other, as BN
   * drains its queue, but a long chain overlaps.
   * @param {any} scene
   * @param {any[]} blasts
   * @param {number} nowMs
   * @param {boolean} [still] The player asks for less motion.
   */
  startBlasts(scene, blasts, nowMs, still = false) {
    if (still) return;
    const [ox, oy] = scene?.window?.origin ?? [0, 0];
    const floor = scene?.floor ?? 0;
    const zone = scene?.window ? '' : scene?.zone ?? '';
    let start = nowMs;
    for (const blast of blasts ?? []) {
      let end = 0;
      for (const frame of blastFrames(blast)) {
        end = Math.max(end, frame.to);
        this.blasts.push({
          ...frame, x: frame.x + ox, y: frame.y + oy, floor, zone,
          from: start + frame.from, to: start + frame.to,
        });
      }
      start += Math.min(end, blasts.length > 3 ? 150 : end * 0.6);
    }
  }

  /**
   * Puts the burning squares of running blasts under the creatures.
   * @param {any} scene
   * @param {Viewport} view
   * @param {any[]} layers
   * @param {number} nowMs
   * @returns {boolean} whether another frame follows
   */
  layBlasts(scene, view, layers, nowMs) {
    if (!this.blasts.length) return false;
    this.blasts = this.blasts.filter((it) => it.to > nowMs);
    const [ox, oy] = scene.window?.origin ?? [0, 0];
    const zone = scene.window ? '' : scene.zone ?? '';
    const found = [];
    for (const it of this.blasts) {
      const pos = { x: it.x - ox, y: it.y - oy };
      if (it.from > nowMs || it.floor !== (scene.floor ?? 0) || it.zone !== zone ||
          pos.x < 0 || pos.y < 0 || pos.x >= scene.width || pos.y >= scene.height) continue;
      found.push({ pos, dst: view.square(pos), kind: 'blast', data: it });
    }
    // Smoke lies under fire, and both under fragments.
    const rank = { smoke: 0, fire: 1 };
    found.sort((a, b) => (rank[a.data.what] ?? 2) - (rank[b.data.what] ?? 2));
    const actors = new Set(['body', 'vehicle', 'npc', 'monster', 'player', 'revival']);
    const at = layers.findIndex((it) => actors.has(it.kind));
    layers.splice(view.projection === 'isometric' || at < 0 ? layers.length : at, 0, ...found);
    return this.blasts.length > 0;
  }

  /**
   * @param {{ x: number, y: number }} pos
   * @param {{ what: string, level: number }} blast
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawBlast(pos, blast, dst) {
    const seed = this.tileVariant(pos);
    const draw = (ids) => this.atlas && ids.some((id) => this.atlas.draw(this.ctx, id, dst, seed, 0));
    switch (blast.what) {
      case 'fire':
        if (!draw(['fd_fire_int' + blast.level, 'fd_fire'])) {
          this.drawCenteredText(dst, '^', blast.level > 1 ? PALETTE.red : PALETTE.amber, 0.8);
        }
        break;
      case 'smoke':
        if (!draw(['fd_smoke_int3', 'fd_smoke'])) this.drawCenteredText(dst, '%', PALETTE.muted, 0.7);
        break;
      case 'shard':
        this.ctx.fillStyle = PALETTE.white;
        drawMapDot(this.ctx, dst, Math.max(2, Math.floor(dst.w / 8)));
        break;
      default: {
        const color = { emp: PALETTE.blue, flash: PALETTE.white }[blast.what] ?? PALETTE.aqua;
        if (!draw(['explosion'])) this.drawCenteredText(dst, '*', color, 0.7);
      }
    }
  }

  /**
   * Returns (creating if needed) the bounded LRU sprite memory map for a zone and floor.
   * @param {string} zone
   * @param {number} floor
   */
  zoneMemory(zone, floor) {
    const safeZone = typeof zone === 'string' ? zone.slice(0, 128) : String(zone ?? '').slice(0, 128);
    const safeFloor = Number.isInteger(floor) ? floor : 0;
    const key = `${safeZone}:${safeFloor}`;
    let map = this.memorySprites.get(key);
    if (map) {
      this.memorySprites.delete(key);
      this.memorySprites.set(key, map);
      return map;
    }
    if (this.memorySprites.size >= MAX_MEMORY_ZONES) {
      const oldestKey = this.memorySprites.keys().next().value;
      if (oldestKey !== undefined) {
        this.memorySprites.delete(oldestKey);
      }
    }
    map = new Map();
    this.memorySprites.set(key, map);
    return map;
  }

  /**
   * Records static terrain/furniture sprites from already-shown cells only.
   * When `scene` comes from `SceneReconstructor`, only scans `changedCells`
   * and prunes keys removed by restarts/loads in O(delta).
   * @param {any} scene
   * @param {number | null | undefined} action
   */
  rememberShownCells(scene, action) {
    if (!scene || this.lastRememberedScene === scene) {
      return;
    }
    // Several frames can arrive before the next drawing.
    this.learnLooks(scene.looks);
    const previous = this.lastRememberedScene;
    this.lastRememberedScene = scene;
    if (typeof action === 'number') {
      if (this.lastAction !== null && action < this.lastAction) {
        this.memorySprites.clear();
      }
      this.lastAction = action;
    }
    const mem = this.zoneMemory(scene.zone ?? '', scene.floor ?? 0);
    if (scene.isFull && scene.cellMap instanceof Map) {
      // A known square in the old area is now in the new area's margin.
      // Only transfer sprites where the server explicitly reports memory.
      const from = windowOrigin(previous);
      const to = windowOrigin(scene);
      if (from && to && previous.floor === scene.floor && previous.zone !== scene.zone) {
        const prior = this.zoneMemory(previous.zone, previous.floor);
        for (const [key, cell] of scene.cellMap) {
          if (cell.seen !== 'memory' || mem.size >= MAX_ZONE_MEMORY_CELLS) continue;
          const priorKey = packTileKey(cell.at.x + to[0] - from[0], cell.at.y + to[1] - from[1],
            previous.width, previous.height);
          const entry = priorKey === null ? null : prior.get(priorKey);
          if (entry) mem.set(key, entry);
        }
      }
      for (const key of mem.keys()) {
        if (!scene.cellMap.has(key)) {
          mem.delete(key);
        }
      }
    } else if (Array.isArray(scene.removedKeys)) {
      for (const key of scene.removedKeys) {
        mem.delete(key);
      }
    }
    const source = Array.isArray(scene.changedCells)
      ? scene.changedCells
      : Array.isArray(scene.cells)
        ? scene.cells
        : null;
    if (!source) {
      return;
    }
    const named = (sprite) => sprite
      ? { name: this.idName(scene, sprite.id), links: sprite.links ?? 0, glyph: sprite.glyph ?? '' }
      : null;
    for (const cell of source) {
      if (!cell?.at || !cell.terrain) {
        continue;
      }
      const key = packTileKey(cell.at.x, cell.at.y);
      if (key === null) {
        continue;
      }
      const past = mem.get(key);
      if (!past && mem.size >= MAX_ZONE_MEMORY_CELLS) {
        continue;
      }
      const terrain = named(cell.terrain);
      const furniture = named(cell.furniture);
      if (cell.seen === 'shown') {
        mem.set(key, { terrain, ...this.rememberedTop(scene, cell, furniture) });
      } else if (cell.vehicle) {
        mem.set(key, { terrain, furniture, marks: null, vehicle: this.vehicleLook(scene, cell.vehicle), told: true });
      } else if (past?.terrain.name === terrain.name && !past.vehicle &&
          past.furniture?.name === furniture?.name) {
        // In view it joined only the neighbors in view. Now it joins all that
        // the survivor remembers.
        mem.set(key, { ...past, terrain, furniture });
      } else {
        // This page never saw the square as the survivor remembers it, or the
        // server cleared a remembered vehicle here. A car or a trap may stand
        // there, so steps ahead do not cross it.
        mem.set(key, { terrain, furniture, marks: null, vehicle: null, told: true });
      }
    }
    if (scene.isFull && scene.cellMap instanceof Map) this.guessed = guessMemory(scene.cellMap, mem);
  }

  /**
   * BN avatar::memorize_tile keeps the ground and the last thing drawn on it.
   * A vehicle under way leaves no picture.
   */
  rememberedTop(scene, { contents }, furniture) {
    const none = { furniture: null, marks: null, vehicle: null };
    if (contents?.vehicle && !contents.vehicle.moving) {
      return { ...none, vehicle: this.vehicleLook(scene, contents.vehicle) };
    }
    const mark = contents?.field ?? contents?.trap;
    if (!mark) return { ...none, furniture };
    const ids = [mark.id, mark.fallback].filter((id) => id !== undefined && id !== null);
    return { ...none, furniture, marks: { names: ids.map((id) => this.idName(scene, id)), links: mark.links ?? 0 } };
  }

  /**
   * @param {import('./atlas.js').TileAtlas} nextAtlas
   * @param {number} zoomIndex
   * @param {number} [steps]
   */
  setAtlas(nextAtlas, zoomIndex, steps = 1) {
    this.pan = reprojectPan(this.atlas?.projection ?? 'square', this.pan,
      zoomPixels(this.atlas, zoomIndex, steps), nextAtlas.projection, zoomPixels(nextAtlas, zoomIndex, steps));
    this.atlas = nextAtlas;
  }

  centerCamera() {
    this.pan = [0, 0];
    this.anchor = this.lastFocus ? { ...this.lastFocus } : null;
    if (this.aimView && this.anchor && this.aimView.mode !== 'snap') {
      this.aimView.center = this.anchor;
    }
  }

  // BN's default MOVE_VIEW_OFFSET is one square. In an isometric view
  // the corresponding diagonal spans one tile width or half its height.
  panCamera(action, width) {
    const height = this.atlas?.projection === 'isometric' ? width / 2 : width;
    const [x, y] = this.pan;
    switch (action) {
      case 'pan_left': this.pan = [x + width, y]; break;
      case 'pan_right': this.pan = [x - width, y]; break;
      case 'pan_up': this.pan = [x, y + height]; break;
      case 'pan_down': this.pan = [x, y - height]; break;
    }
  }

  // A pan key and LOOK can arrive before the next animation frame. Use
  // the current view transform instead of the last painted viewport.
  lookStart(scene, fixedCamera, width) {
    if (!scene?.window || !scene.player?.at || !(scene.width > 0 && scene.height > 0)) return null;
    this.trackCamera(scene, fixedCamera, 0);
    const [x, y] = this.cameraTile(scene, fixedCamera, width);
    return {
      x: Math.max(0, Math.min(scene.width - 1, x)),
      y: Math.max(0, Math.min(scene.height - 1, y)),
    };
  }

  cameraTile(scene, fixedCamera, width) {
    const focus = (fixedCamera && this.anchor) || this.lookView?.center || scene.focus || scene.player.at;
    const viewport = new Viewport({
      projection: this.atlas?.projection ?? 'square', focus, pan: this.pan, width,
      rect: { x: 0, y: 0, w: 2, h: 2 },
    });
    return viewport.local(1, 1);
  }

  // Edge scrolling changes the camera alone. Preserve any fractional
  // drag, stop at the loaded window and leave the LOOK reticle in place.
  scrollLook(scene, fixedCamera, width, dx, dy) {
    if (!this.lookView) return false;
    const projection = this.atlas?.projection ?? 'square';
    if (projection === 'isometric') [dx, dy] = [dx - dy, dx + dy];
    const [x, y] = this.cameraTile(scene, fixedCamera, width);
    const step = (n, delta, size) => delta < 0
      ? Math.min(0, Math.max(-n, delta)) : Math.max(0, Math.min(size - 1 - n, delta));
    const [px, py] = projectionOffset(projection, width, step(x, dx, scene.width), step(y, dy, scene.height), false);
    if (!px && !py) return false;
    this.pan = [this.pan[0] - px, this.pan[1] - py];
    return true;
  }

  // A V list can temporarily cover LOOK. When V opens TARGET instead,
  // restore the map offset before TARGET saves its own starting camera.
  syncCursorCamera({ looking, trackLook, focus, rejected, width, aimScene, fixedCamera }) {
    const entering = !this.lookView;
    if (aimScene && this.lookView) this.setLooking(false, width);
    this.setLookCursor(trackLook, focus, rejected);
    this.setLooking(looking || aimScene || this.lookView, width);
    // Save the old pan first. The new server cursor includes that offset.
    if (entering && this.lookView) this.centerLook(this.lookView.center);
    this.setAiming(aimScene, fixedCamera);
  }

  // BN restores the original view offset on leaving LOOK or TARGET, at the newly
  // selected scale. Preserve the fixed anchor and the follow camera's
  // previous focus so the first frame back won't reset a restored pan.
  setLooking(active, width) {
    const projection = this.atlas?.projection ?? 'square';
    if (active) {
      this.beforeLook ??= {
        anchor: this.anchor, focus: this.lastFocus, pan: this.pan,
        zone: this.zone, floor: this.floor, projection, width,
      };
    } else if (this.beforeLook) {
      const saved = this.beforeLook;
      this.beforeLook = null;
      if (saved.zone !== this.zone || saved.floor !== this.floor) return;
      this.anchor = saved.anchor;
      this.lastFocus = saved.focus;
      this.pan = reprojectPan(saved.projection, saved.pan, saved.width, projection, width);
      this.motion = null;
    }
  }

  // The server moves the cursor from the pointed tile, not from the previous
  // focus. Match each reply to that starting tile, even during key repeat.
  queueLookInput(command) {
    const view = this.lookView;
    if (!view) return;
    const pointed = command?.cmd === 'look_at' || (command?.cmd === 'map_click' && command.button === 'primary');
    const at = pointed ? command.at : null;
    const reset = command?.cmd === 'key' ? command.key === '0' : command?.key?.char === '0';
    view.pending.push({ point: at ? { x: at[0], y: at[1] } : null, reset, origin: pointed ? command.origin : null });
  }

  // A zoom is painted before the server confirms the cursor. Match the
  // reticle and description to it only on the map that supplied the pick.
  visiblePointer(scene) {
    const zoom = this.lookView?.zoomInput;
    if (this.hovered || !zoom?.origin || !scene?.window?.origin) return this.hovered;
    const [x, y, floor] = zoom.origin;
    return scene.floor === floor && scene.window.origin[0] === x && scene.window.origin[1] === y
      ? zoom.point : null;
  }

  // A mouse move changes the cursor only. A direction then moves both the
  // cursor and the center by the actual distance, including at map edges.
  setLookCursor(active, focus, rejected = false) {
    if (!active) {
      this.lookView = null;
      return;
    }
    const view = this.lookView;
    if (!view) {
      if (focus) this.lookView = { center: focus, cursor: focus, pending: [], zoomInput: null };
      return;
    }
    const input = view.pending.shift();
    if (input === view.zoomInput) view.zoomInput = null;
    if (rejected) {
      // A stale floor pick did not move the cursor. An optimistic zoom may
      // already have painted the pointed square before the reply arrived.
      if (focus) view.cursor = focus;
      if (focus && !view.zoomInput && input?.reset && input.point) this.centerLook(focus);
      return;
    }
    const from = input?.point ?? view.cursor;
    view.cursor = focus ?? from;
    // e and V cover the map until Esc restores its original cursor.
    // Earlier replies still advance the server cursor. Only the latest
    // pointed zoom may replace the center already shown to the player.
    if (!focus || view.zoomInput) return;
    if (input?.reset) {
      this.centerLook(focus);
    } else {
      view.center = { x: view.center.x + focus.x - from.x, y: view.center.y + focus.y - from.y };
    }
  }

  // A second zoom can arrive before the server acknowledges the first
  // pointed tile. Keep the same center until the final cursor is known.
  zoomLook(focus) {
    const input = this.lookView?.pending.at(-1);
    if (input) input.reset = true;
    if (input?.point) this.lookView.zoomInput = input;
    this.centerLook(this.lookView?.zoomInput?.point ?? focus);
  }

  centerLook(focus) {
    if (this.lookView) this.lookView.center = focus;
    this.anchor = { ...focus };
    this.pan = [0, 0];
  }

  // By default the reticle moves over a stationary map. Only * follows
  // a target. Switching back keeps the square at the center of the view.
  setAiming(scene, fixedCamera) {
    if (!scene?.player?.at) {
      this.aimView = null;
      return;
    }
    this.aimView ??= { mode: 'cursor', center: fixedCamera && this.anchor || scene.player.at };
    if (this.aimView.mode === 'snap' && scene.focus) {
      const { center } = this.aimView;
      if (center.x !== scene.focus.x || center.y !== scene.focus.y) this.pan = [0, 0];
      this.aimView.center = scene.focus;
    }
  }

  moveAimView(action, scene) {
    const view = this.aimView;
    if (!view || !scene?.player?.at) return;
    if (action === 'aim_snap') {
      view.mode = view.mode === 'snap' ? 'cursor' : 'snap';
      if (view.mode === 'snap') {
        view.center = scene.focus ?? scene.player.at;
        this.pan = [0, 0];
      }
    } else if (action === 'aim_shift') {
      view.mode = view.mode === 'shift' ? 'cursor' : 'shift';
    } else if (view.mode === 'shift' && action === 'aim_center') {
      view.center = scene.player.at;
      this.pan = [0, 0];
    } else if (view.mode === 'shift' && /^aim_pan_[1-46-9]$/.test(action)) {
      const step = Number(action.at(-1)) - 1;
      view.center = {
        x: Math.max(0, Math.min(scene.width - 1, view.center.x + step % 3 - 1)),
        y: Math.max(0, Math.min(scene.height - 1, view.center.y + 1 - Math.floor(step / 3))),
      };
    }
  }

  /**
   * Updates camera tracking when focus or zone changes.
   * @param {any} scene
   * @param {boolean} fixedCamera
   * @param {number} nowMs
   */
  trackCamera(scene, fixedCamera, nowMs) {
    if (!scene) {
      return;
    }
    const target = this.aimView ? scene.player?.at : this.lookView?.center ?? scene.focus ?? scene.player?.at;
    if (!target || typeof target.x !== 'number' || typeof target.y !== 'number') {
      return;
    }
    // A LOOK floor is still the same camera. Only using real stairs
    // changes the player's floor or invalidates the saved view offset.
    const nextFloor = playerFloor(scene);
    const from = this.worldOrigin;
    const to = windowOrigin(scene);
    this.worldOrigin = to;
    if (this.zone !== scene.zone && this.floor === nextFloor && from && to && this.lastFocus) {
      const shiftX = from[0] - to[0];
      const shiftY = from[1] - to[1];
      const next = { x: this.lastFocus.x + shiftX, y: this.lastFocus.y + shiftY };
      if (Math.max(Math.abs(target.x - next.x), Math.abs(target.y - next.y)) <= 2) {
        this.zone = scene.zone;
        this.lastFocus = next;
        if (this.anchor) this.anchor = { x: this.anchor.x + shiftX, y: this.anchor.y + shiftY };
      }
    }
    if (this.zone !== scene.zone || this.floor !== nextFloor) {
      this.zone = scene.zone;
      this.floor = nextFloor;
      this.pan = [0, 0];
      this.anchor = { ...target };
      this.lastFocus = { ...target };
      this.motion = null;
      return;
    }
    if (!this.lastFocus) {
      this.lastFocus = { ...target };
      if (fixedCamera && !this.anchor) {
        this.anchor = { ...target };
      }
      return;
    }
    const dx = target.x - this.lastFocus.x;
    const dy = target.y - this.lastFocus.y;
    if (dx !== 0 || dy !== 0) {
      if (fixedCamera) {
        if (!this.anchor) {
          this.anchor = { ...this.lastFocus };
        }
      } else if (!this.lookView && !to) {
        // BN keeps its view offset relative to the walking survivor.
        // Only legacy maps recenter on every step.
        this.pan = [0, 0];
      }
      // In a BN world the tile under a click must match the new center
      // immediately, even when the next input follows the step in one frame.
      if (!to && Math.max(Math.abs(dx), Math.abs(dy)) <= 2) {
        this.motion = { start: nowMs, dx, dy };
      } else {
        this.motion = null;
      }
      this.lastFocus = { ...target };
    }
  }

  /** Keep the texture of a square stable while the active map changes. */
  tileVariant(pos) {
    return this.worldOrigin
      ? variant({ x: pos.x + this.worldOrigin[0], y: pos.y + this.worldOrigin[1] })
      : variant(pos);
  }

  /**
   * @param {'square' | 'isometric'} projection
   * @param {number} zoom
   * @param {number} nowMs
   * @returns {{ offset: [number, number], active: boolean }}
   */
  motionOffset(projection, zoom, nowMs) {
    if (!this.motion) {
      return { offset: [0, 0], active: false };
    }
    const progress = Math.min(1, (nowMs - this.motion.start) / 135);
    if (progress >= 1) {
      this.motion = null;
      return { offset: [0, 0], active: false };
    }
    const [dx, dy] = projectionOffset(projection, zoom, this.motion.dx, this.motion.dy);
    const left = (1 - progress) * (1 - progress);
    return {
      offset: [Math.round(dx * left), Math.round(dy * left)],
      active: true,
    };
  }

  /**
   * Resizes backing buffer to match CSS container cleanly at device DPR.
   */
  resize() {
    const rect = this.canvas.getBoundingClientRect();
    const w = Math.max(1, Math.floor(rect.width));
    const h = Math.max(1, Math.floor(rect.height));
    const dpr = Math.max(1, Math.min(2, window.devicePixelRatio || 1));
    if (
      w !== this.logicalWidth ||
      h !== this.logicalHeight ||
      dpr !== this.dpr ||
      this.canvas.width !== Math.round(w * dpr) ||
      this.canvas.height !== Math.round(h * dpr)
    ) {
      this.logicalWidth = w;
      this.logicalHeight = h;
      this.dpr = dpr;
      this.canvas.width = Math.round(w * dpr);
      this.canvas.height = Math.round(h * dpr);
    }
  }

  /**
   * Converts DOM client coordinates into map tile coordinates using the last drawn viewport.
   * @param {number} clientX
   * @param {number} clientY
   * @param {any} [scene] Current server scene, which can be ahead of the canvas.
   * @returns {{ x: number, y: number } | null}
   */
  pickClient(clientX, clientY, scene) {
    if (!this.viewport) {
      return null;
    }
    const rect = this.canvas.getBoundingClientRect();
    // Until the next paint the browser stretches the old canvas into the
    // new HUD rectangle. Pick the tile on that image, including on mobile
    // when opening or closing a direction prompt changes the map height.
    const { w, h } = this.viewport.rect;
    const width = rect.width ?? w;
    const height = rect.height ?? h;
    if (width <= 0 || height <= 0) return null;
    const px = Math.floor((clientX - rect.left) * w / width);
    const py = Math.floor((clientY - rect.top) * h / height);
    const picked = this.viewport.pick(px, py);
    if (!picked || picked.x >= this.mapSize.width || picked.y >= this.mapSize.height) {
      return null;
    }
    // A crossing can rebase the server's window between painting and
    // pointerup. Preserve the world square the player actually clicked.
    if (scene && this.worldOrigin) {
      const origin = windowOrigin(scene);
      // A LOOK change can leave the camera on the same physical floor,
      // while stairs can put the survivor on the previously previewed floor.
      if (!origin || (scene.floor ?? 0) !== this.renderedFloor || playerFloor(scene) !== this.floor) return null;
      const x = picked.x + this.worldOrigin[0] - origin[0];
      const y = picked.y + this.worldOrigin[1] - origin[1];
      return x >= 0 && x < scene.width && y >= 0 && y < scene.height ? { x, y } : null;
    }
    return picked;
  }

  /**
   * @param {any} scene
   * @param {number} id
   * @returns {string}
   */
  idName(scene, id) {
    if (!Array.isArray(scene?.ids) || typeof id !== 'number' || !Number.isInteger(id) || id < 0 || id >= scene.ids.length) {
      return '';
    }
    const v = scene.ids[id];
    return typeof v === 'string' ? v : '';
  }

  /**
   * @param {{ x: number, y: number, w: number, h: number }} r
   * @param {string} color
   */
  fillGround(r, color) {
    const ctx = this.ctx;
    ctx.fillStyle = color;
    if (!this.atlas || this.atlas.projection === 'square') {
      ctx.fillRect(r.x, r.y, r.w, r.h);
      return;
    }
    const cx = r.x + r.w / 2;
    const cy = r.y + r.h / 2;
    ctx.beginPath();
    ctx.moveTo(cx, r.y);
    ctx.lineTo(r.x + r.w, cy);
    ctx.lineTo(cx, r.y + r.h);
    ctx.lineTo(r.x, cy);
    ctx.closePath();
    ctx.fill();
  }

  /**
   * @param {{ x: number, y: number, w: number, h: number }} r
   * @param {string} color
   * @param {number} [lineWidth=1]
   */
  strokeOutline(r, color, lineWidth = 1) {
    const ctx = this.ctx;
    const box = compactMarkerBox(r);
    if (box && r.w !== r.h) {
      // A stroked diamond has mitered corners that spill into the next tile.
      ctx.fillStyle = color;
      const x = box.x + Math.floor(box.w / 2);
      const y = box.y + Math.floor(box.h / 2);
      ctx.fillRect(x, box.y, 1, 1);
      ctx.fillRect(x, box.y + box.h - 1, 1, 1);
      ctx.fillRect(box.x, y, 1, 1);
      ctx.fillRect(box.x + box.w - 1, y, 1, 1);
      return;
    }
    ctx.strokeStyle = color;
    ctx.lineWidth = box ? 1 : lineWidth;
    if (!this.atlas || this.atlas.projection === 'square') {
      ctx.strokeRect(r.x + 0.5, r.y + 0.5, Math.max(0, r.w - 1), Math.max(0, r.h - 1));
      return;
    }
    const cx = r.x + r.w / 2;
    const cy = r.y + r.h / 2;
    ctx.beginPath();
    ctx.moveTo(cx, r.y + 0.5);
    ctx.lineTo(r.x + r.w - 0.5, cy);
    ctx.lineTo(cx, r.y + r.h - 0.5);
    ctx.lineTo(r.x + 0.5, cy);
    ctx.closePath();
    ctx.stroke();
  }

  /**
   * Corner brackets matching graphics/terrain.rs brackets().
   * @param {{ x: number, y: number, w: number, h: number }} r
   * @param {string} color
   * @param {number} [thickness]
   */
  drawBrackets(r, color, thickness) {
    const t = thickness ?? (r.w <= 24 ? 1 : 2);
    if (this.atlas?.projection === 'isometric') {
      this.strokeOutline(r, color, t);
      return;
    }
    const ctx = this.ctx;
    ctx.fillStyle = color;
    const len = Math.min(Math.ceil(r.w / 2), Math.max(4, Math.floor(r.w / 4)));
    // Top-left
    ctx.fillRect(r.x, r.y, len, t);
    ctx.fillRect(r.x, r.y, t, len);
    // Top-right
    ctx.fillRect(r.x + r.w - len, r.y, len, t);
    ctx.fillRect(r.x + r.w - t, r.y, t, len);
    // Bottom-left
    ctx.fillRect(r.x, r.y + r.h - t, len, t);
    ctx.fillRect(r.x, r.y + r.h - len, t, len);
    // Bottom-right
    ctx.fillRect(r.x + r.w - len, r.y + r.h - t, len, t);
    ctx.fillRect(r.x + r.w - t, r.y + r.h - len, t, len);
  }

  /**
   * @param {{ x: number, y: number, w: number, h: number }} r
   * @param {string} text
   * @param {string} color
   * @param {number} [scale=0.55]
   */
  drawCenteredText(r, text, color, scale = 0.55) {
    if (!text) {
      return;
    }
    const ctx = this.ctx;
    ctx.fillStyle = color;
    const box = compactMarkerBox(r);
    if (box && box.h < 4) {
      if (text !== ' ') drawMapDot(ctx, r, 1);
      return;
    }
    const px = box
      ? Math.floor(box.h * 0.85)
      : Math.min(r.w, Math.max(10, Math.round(Math.min(r.w, Math.max(r.h, r.w * 0.65)) * scale)));
    ctx.font = `700 ${px}px ${FONT_MONO}`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    if (box) ctx.fillText(text, box.x + box.w / 2, box.y + box.h / 2, box.w);
    else ctx.fillText(text, Math.round(r.x + r.w / 2), Math.round(r.y + r.h / 2 + 1));
  }

  /**
   * Draws a sprite id or its prototype-safe fallback aliases from `aliasTable`.
   * @param {string} id
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {number} seed
   * @param {number} links
   * @param {Record<string, string[]> | null} [aliasTable=null]
   * @returns {boolean}
   */
  drawWithAliases(id, dst, seed, links = 0, aliasTable = null) {
    if (!this.atlas || !id) {
      return false;
    }
    if (this.atlas.draw(this.ctx, id, dst, seed, links)) {
      return true;
    }
    const alternatives = [...(this.looks.get(id)?.tiles ?? []),
      ...(aliasTable && Object.hasOwn(aliasTable, id) ? aliasTable[id] : [])];
    for (const alt of alternatives) {
      if (this.atlas.draw(this.ctx, alt, dst, seed, links)) {
        return true;
      }
    }
    return false;
  }

  /**
   * Keep BN's stand-ins for missing tiles. The server names each id once,
   * and remembered squares outlive the scene that showed them.
   * @param {any} looks
   */
  learnLooks(looks) {
    if (!looks || typeof looks !== 'object') return;
    if (this.looks.size > MAX_LOOKS) this.looks.clear();
    for (const [id, look] of Object.entries(looks)) {
      if (!look || typeof look !== 'object') continue;
      this.looks.set(id, {
        tiles: Array.isArray(look.tiles) ? look.tiles.filter((name) => typeof name === 'string') : [],
        glyph: typeof look.glyph === 'string' ? look.glyph : '',
        color: look.color,
        walk: look.walk === true,
        roof: look.roof === true,
        kinds: Array.isArray(look.kinds) ? look.kinds : [],
      });
    }
  }

  /**
   * BN generate_weather_anim_frame: new drops on random squares under the
   * open sky, eight times a second. Nothing falls on a creature.
   * @param {string | undefined} weather
   * @param {any} scene
   * @param {Array<{ x: number, y: number }>} squares
   * @param {Map<number, any>} cellMap
   * @param {Viewport} view
   * @param {number} nowMs
   * @returns {boolean} whether something falls in this weather
   */
  drawWeather(weather, scene, squares, cellMap, view, nowMs) {
    const fall = weather && Object.hasOwn(WEATHER_FALL, weather) ? WEATHER_FALL[weather] : null;
    if (!fall || (scene.floor ?? 0) < 0 || !this.atlas?.has(fall.tile)) return false;
    const taken = new Set([scene.player, ...(scene.monsters ?? []), ...(scene.npcs ?? [])]
      .map(({ at }) => packTileKey(at.x, at.y)));
    const open = (cell) => cell?.seen === 'shown' &&
      this.looks.get(this.idName(scene, cell.terrain.id))?.roof !== true;
    const turn = Math.floor(nowMs / REDRAW_MS);
    for (let i = Math.floor(squares.length * fall.share); i > 0; i -= 1) {
      const at = squares[variant({ x: turn, y: i }) % squares.length];
      const key = packTileKey(at.x, at.y);
      const cell = cellMap.get(key);
      if (!cell?.contents || taken.has(key)) continue;
      // BN submap::rebuild_outside_cache: one open square next to it is enough.
      if (NEAR.some(([dx, dy]) => open(cellMap.get(packTileKey(at.x + dx, at.y + dy))))) {
        this.atlas.draw(this.ctx, fall.tile, view.square(at));
      }
    }
    return true;
  }

  /**
   * Where these steps lead over open ground. Stops before anything that
   * could turn a step into something else. Squares out of sight, as at night,
   * count as this browser last saw them, and unknown ones end the walk.
   * @param {any} scene
   * @param {Array<[number, number]>} steps
   * @returns {{ x: number, y: number }}
   */
  walkAhead(scene, steps) {
    let { at } = scene.player;
    if (!(scene.cellMap instanceof Map)) return at;
    const walk = name => this.looks.get(name)?.walk === true;
    const open = sprite => walk(this.idName(scene, sprite.id));
    const past = this.zoneMemory(scene.zone ?? '', scene.floor ?? 0);
    const free = (cell, key) => {
      if (cell?.seen === 'memory') {
        const seen = past.get(key);
        return Boolean(seen) && !seen.told && walk(seen.terrain.name) && (!seen.furniture || walk(seen.furniture.name)) && !seen.vehicle;
      }
      return cell?.seen === 'shown' && open(cell.terrain) && (!cell.furniture || open(cell.furniture)) &&
        !cell.contents?.vehicle && !cell.contents?.trap && !cell.contents?.field;
    };
    const others = [...(scene.monsters ?? []), ...(scene.npcs ?? [])];
    if (scene.cellMap.get(packTileKey(at.x, at.y))?.contents?.vehicle) return at;
    for (const [dx, dy] of steps) {
      const next = { x: at.x + dx, y: at.y + dy };
      const key = packTileKey(next.x, next.y);
      if (!free(scene.cellMap.get(key), key) ||
          others.some((other) => other.at?.x === next.x && other.at?.y === next.y)) break;
      at = next;
    }
    return at;
  }

  /** The letter of a tile that no tileset entry covers, in its BN color. */
  drawLetter(id, glyph, dst) {
    const look = this.looks.get(id);
    const color = look?.color ?? 7;
    this.drawSymbol(glyph || look?.glyph || '?', dst, xtermColor(color) ?? PALETTE.white,
      ASCII_COLORS[color % 8], color >= 8);
  }

  /**
   * @param {any} scene
   * @param {{ id: number, glyph: string, links?: number }} sprite
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {{ x: number, y: number }} pos
   * @param {Record<string, string[]> | null} [aliasTable=null]
   * @returns {boolean}
   */
  drawSpriteObj(scene, sprite, dst, pos, aliasTable = null) {
    if (!this.atlas) {
      return false;
    }
    const id = this.idName(scene, sprite.id);
    const links = sprite.links ?? 0;
    return this.drawWithAliases(id, dst, this.tileVariant(pos), links, aliasTable);
  }

  /**
   * Draws an ASCII symbol via fallback.png (strictly for ASCIITileset) or colored text.
   * Graphical packs never pull opaque black squares from fallback.png.
   * @param {string} glyph
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {string} [color=PALETTE.white]
   * @param {string} [asciiColor='WHITE']
   * @param {boolean} [bold=true]
   */
  drawSymbol(glyph, dst, color = PALETTE.white, asciiColor = 'WHITE', bold = true) {
    if (this.atlas && this.atlas.name === 'ASCIITileset') {
      if (
        typeof this.atlas.drawGlyphColor === 'function' &&
        this.atlas.drawGlyphColor(this.ctx, glyph, dst, asciiColor, bold)
      ) {
        return;
      }
      if (this.atlas.drawGlyph(this.ctx, glyph, dst)) {
        return;
      }
    }
    this.drawCenteredText(dst, glyph, color, 0.55);
  }

  /**
   * A person with everything on them, as BN `draw_entity_with_overlays`.
   * @param {any} scene
   * @param {{ female?: boolean, overlays?: number[], worn?: number[], wielded?: number, pace?: string }} figure
   * @param {string} kind `player` or `npc`
   * @returns {boolean} false without a sprite for the body
   */
  drawFigure(scene, figure, kind, dst, seed, left) {
    const atlas = this.atlas;
    const sex = figure.female ? 'female' : 'male';
    if (!atlas) return false;
    atlas.mirrored = left;
    if (!atlas.draw(this.ctx, `${kind}_${sex}`, dst, seed, 0)) {
      atlas.mirrored = false;
      return false;
    }
    const over = (slot, id) => {
      const sprite = this.overlaySprite(sex, slot, this.idName(scene, id));
      if (sprite) atlas.draw(this.ctx, sprite, dst, seed, 0);
    };
    const body = (figure.overlays ?? []).map((id) => {
      const name = this.idName(scene, id);
      return { name, id: name.replace(/^mutation_(active_)?/, ''), kinds: this.looks.get(name)?.kinds ?? [] };
    });
    for (const { name, id, kinds } of body) {
      // Without a tint the color is a part of the name, as in hair_red_long.
      const dye = kinds.includes('hair_style') && !atlas.tintPairs?.has('hair_style')
        ? body.find((other) => other.kinds.includes('hair_color')) : null;
      const sprite = (dye && this.overlaySprite(sex, 'mutation_', id.replace('hair', dye.id))) ||
        this.overlaySprite(sex, '', name);
      if (!sprite) continue;
      atlas.tint = atlas.tintOf?.(id, kinds, body) ?? null;
      atlas.draw(this.ctx, sprite, dst, seed, 0);
      atlas.tint = null;
    }
    for (const id of figure.worn ?? []) over('worn_', id);
    if (figure.wielded != null) over('wielded_', figure.wielded);
    if (figure.pace) atlas.draw(this.ctx, `overlay_${figure.pace}`, dst, seed, 0);
    atlas.mirrored = false;
    return true;
  }

  /**
   * BN `find_overlay_looks_like`: the sprite of one garment, weapon, mutation
   * or effect, or else that of the thing it looks like.
   */
  overlaySprite(sex, kind, name) {
    if (!name) return null;
    const names = [name, ...(this.looks.get(name)?.tiles ?? [])];
    if (name.startsWith('mutation_active_')) names.push(`mutation_${name.slice(16)}`);
    for (const look of names) {
      for (const id of [`overlay_${sex}_${kind}${look}`, `overlay_${kind}${look}`]) {
        if (this.atlas.has(id)) return id;
      }
    }
    return null;
  }

  /**
   * Draws a recessed open-air backdrop instead of opaque black sprites.
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {boolean} hasBelow
   */
  drawOpenAir(dst, hasBelow) {
    this.fillGround(dst, PALETTE.openAirBg);
    if (hasBelow || dst.h < 4) {
      return;
    }
    const ctx = this.ctx;
    if (!this.atlas || this.atlas.projection === 'square') {
      ctx.strokeStyle = PALETTE.openAirEdge;
      ctx.lineWidth = 1;
      ctx.beginPath();
      const inset = Math.min(4, Math.floor(dst.w / 3));
      ctx.moveTo(dst.x + inset, dst.y + dst.h - inset);
      ctx.lineTo(dst.x + dst.w - inset, dst.y + inset);
      ctx.stroke();
    } else {
      this.strokeOutline(dst, PALETTE.openAirEdge, 1);
    }
  }

  /**
   * Covers unknown squares with the tileset's `lighting_hidden`, as
   * `cata_tiles::apply_vision_effects` does. Squares outside the map count too.
   */
  drawUnseen(cellMap, scene, view) {
    const { rect } = view;
    if (this.atlas?.projection !== 'square') {
      // Non-square projections (e.g. isometric or missing atlas) still tint
      // unseen space consistently rather than leaving indistinguishable #000.
      this.ctx.fillStyle = PALETTE.unseenBg;
      this.ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
      return;
    }
    const [minX, minY] = view.local(rect.x, rect.y);
    const [maxX, maxY] = view.local(rect.x + rect.w, rect.y + rect.h);
    for (let y = minY; y <= maxY; y += 1) {
      for (let x = minX; x <= maxX; x += 1) {
        const inside = x >= 0 && y >= 0 && x < scene.width && y < scene.height;
        if (inside && cellMap.has(packTileKey(x, y))) continue;
        const pos = { x, y };
        const dst = view.square(pos);
        if (!this.atlas.draw(this.ctx, 'lighting_hidden', dst, this.tileVariant(pos), 0)) {
          this.fillGround(dst, PALETTE.unseenBg);
        }
      }
    }
  }

  /** BN draws a mark at `lit_level::LIT` on dark and remembered squares too. */
  drawLit(id, dst) {
    if (!this.atlas) return false;
    const { filter } = this.atlas;
    this.atlas.filter = '';
    const drawn = this.atlas.draw(this.ctx, id, dst, 0, 0);
    this.atlas.filter = filter;
    return drawn;
  }

  /**
   * @param {string} name
   * @param {number} links
   * @param {string} glyph
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {{ x: number, y: number }} pos
   * @returns {boolean}
   */
  drawNamedSprite(name, links, glyph, dst, pos) {
    if (!this.atlas || !name) {
      return false;
    }
    return this.drawWithAliases(name, dst, this.tileVariant(pos), links, TERRAIN_LOOKS_LIKE);
  }

  /**
   * Returns true when a square-projection terrain sprite lacks a `bg` layer
   * so transparent pixels would otherwise expose pitch-black `#000000`.
   * @param {string} id
   * @param {number} links
   * @param {{ x: number, y: number }} pos
   * @param {Record<string, string[]> | null} [aliasTable=TERRAIN_LOOKS_LIKE]
   * @returns {boolean}
   */
  terrainNeedsUndercoat(id, links, pos, aliasTable = TERRAIN_LOOKS_LIKE) {
    if (
      !this.atlas ||
      this.atlas.projection !== 'square' ||
      this.atlas.name === 'ASCIITileset' ||
      typeof this.atlas.resolve !== 'function' ||
      !id
    ) {
      return false;
    }
    const seed = this.tileVariant(pos);
    const candidates = [
      id,
      ...(this.looks.get(id)?.tiles ?? []),
      ...(aliasTable && Object.hasOwn(aliasTable, id) ? aliasTable[id] : []),
    ];
    for (const candidate of candidates) {
      const art = this.atlas.resolve(candidate, seed, links);
      if (!art || (art.bg === null && art.fg === null)) continue;
      const hasBg =
        art.bg !== null &&
        art.bg !== undefined &&
        !(typeof this.atlas.isUnknownSprite === 'function' && this.atlas.isUnknownSprite(art.bg));
      return !hasBg;
    }
    return false;
  }

  /**
   * @param {any} scene
   * @param {any} cell
   * @param {{ x: number, y: number }} pos
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {{ terrain: { name: string, links: number, glyph: string }, furniture: { name: string, links: number, glyph: string } | null } | null} [memEntry=null]
   * @param {boolean} [hasBelow=false]
   * @param {Map<number, any> | null} [cellMap=null]
   */
  drawGround(scene, cell, pos, dst, memEntry = null, hasBelow = false, cellMap = null) {
    if (!cell) {
      return;
    }
    if (cell.seen === 'memory') {
      const resolved =
        memEntry?.terrain && this.atlas
          ? memEntry
          : resolveMemoryGlyphFallback(cell.glyph, cellMap, scene, pos, this.atlas);
      if (resolved?.terrain && this.atlas) {
        if (OPEN_AIR_TERRAINS.has(resolved.terrain.name)) {
          this.drawOpenAir(dst, hasBelow);
        } else {
          if (this.terrainNeedsUndercoat(resolved.terrain.name, resolved.terrain.links, pos)) {
            this.fillGround(dst, PALETTE.memoryBg);
          }
          if (
            !this.drawNamedSprite(
              resolved.terrain.name,
              resolved.terrain.links,
              resolved.terrain.glyph,
              dst,
              pos,
            )
          ) {
            this.fillGround(dst, PALETTE.fallbackGround);
            this.drawSymbol(resolved.terrain.glyph || cell.glyph, dst, PALETTE.muted);
          }
        }
        const marked = resolved.marks?.names.some((name) =>
          this.drawWithAliases(name, dst, this.tileVariant(pos), resolved.marks.links));
        if (!marked && resolved.furniture) {
          if (
            !this.drawNamedSprite(
              resolved.furniture.name,
              resolved.furniture.links,
              resolved.furniture.glyph,
              dst,
              pos,
            )
          ) {
            this.drawSymbol(resolved.furniture.glyph, dst, PALETTE.muted);
          }
        }
        const keptVehicle = resolved.vehicle ?? (cell.vehicle ? this.vehicleLook(scene, cell.vehicle) : null);
        if (keptVehicle) this.drawVehiclePart(keptVehicle, dst);
        return;
      }
      this.fillGround(dst, PALETTE.memoryFill);
      if (cell.vehicle) this.drawVehiclePart(this.vehicleLook(scene, cell.vehicle), dst);
      else this.drawCenteredText(dst, cell.glyph, PALETTE.memoryGlyph, 0.68);
      return;
    }
    const terrainName = this.idName(scene, cell.terrain.id);
    if (OPEN_AIR_TERRAINS.has(terrainName)) {
      this.drawOpenAir(dst, hasBelow);
      return;
    }
    if (this.atlas?.name === 'ASCIITileset') {
      this.fillGround(dst, PALETTE.bg);
      const col = asciiColorForTerrain(terrainName, cell.terrain.glyph);
      this.drawSymbol(cell.terrain.glyph, dst, asciiCssColor(col), col, false);
      return;
    }
    if (this.terrainNeedsUndercoat(terrainName, cell.terrain.links ?? 0, pos)) {
      this.fillGround(dst, PALETTE.fallbackGround);
    }
    if (!this.drawSpriteObj(scene, cell.terrain, dst, pos, TERRAIN_LOOKS_LIKE)) {
      this.fillGround(dst, PALETTE.fallbackGround);
      this.drawLetter(terrainName, cell.terrain.glyph, dst);
    }
  }

  /**
   * The names that draw one displayed part, for this frame or the map memory.
   * @param {any} scene
   * @param {any} vehicle
   */
  vehicleLook(scene, vehicle) {
    return {
      tiles: [`vp_${this.idName(scene, vehicle.part)}`,
        ...(vehicle.looks ?? []).map((id) => this.idName(scene, id))],
      facing: vehicle.facing,
      state: vehicle.open ? 'open' : vehicle.broken ? 'broken' : '',
      seed: vehicle.seed ?? 0,
      glyph: vehicle.glyph ?? '',
      color: vehicle.color ?? 7,
    };
  }

  /**
   * BN cata_tiles::draw_vpart: the server names the one part that shows on
   * the square. A tileset without its tile gets a similar one, then a letter.
   * @param {ReturnType<MapRenderer['vehicleLook']>} look
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawVehiclePart(look, dst) {
    const rotation = vehicleRotation(look.facing);
    const usable = (idx) => idx !== null && !this.atlas.isUnknownSprite(idx);
    for (const tile of this.atlas ? look.tiles : []) {
      const art = this.atlas.resolveOriented(tile, look.seed, look.state, rotation);
      if (!art) continue;
      let drew = false;
      if (usable(art.bg)) drew = this.atlas.drawSprite(this.ctx, art.bg, dst, art.bgTurn);
      if (usable(art.fg)) drew = this.atlas.drawSprite(this.ctx, art.fg, dst, art.fgTurn) || drew;
      if (drew) return;
    }
    this.drawSymbol(look.glyph, dst, xtermColor(look.color) ?? PALETTE.white,
      ASCII_COLORS[look.color % 8], look.color >= 8);
  }

  /**
   * @param {any} scene
   * @param {any} vehicle
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawVehicle(scene, vehicle, dst) {
    this.drawVehiclePart(this.vehicleLook(scene, vehicle), dst);
    if (vehicle.laden) this.drawItemHighlight(dst);
  }

  /**
   * @param {any} scene
   * @param {{ x: number, y: number }} pos
   * @param {any} field
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawField(scene, pos, field, dst) {
    const color = toneColor(field.tone);
    const seed = this.tileVariant(pos);
    const ids = [this.idName(scene, field.id)];
    if (field.fallback !== undefined && field.fallback !== null) {
      ids.push(this.idName(scene, field.fallback));
    }
    const connected = this.atlas ? ids.some((id) => this.atlas.connected(id)) : false;
    const links = connected ? (field.links ?? 0) : 0;
    let drawn = false;
    if (this.atlas) {
      for (const id of ids) {
        if (id && this.atlas.draw(this.ctx, id, dst, seed, links)) {
          drawn = true;
          break;
        }
      }
    }
    if (!drawn) {
      this.drawCenteredText(dst, field.glyph, color, 0.65);
    }
  }

  /**
   * BN cata_tiles::draw_item_highlight: a pile, or a vehicle part with cargo.
   * A tileset without the tile gets BN's default, a blue veil.
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawItemHighlight(dst) {
    if (!this.drawLit('highlight_item', dst)) {
      this.fillGround(dst, 'rgba(0, 0, 127, 0.5)');
    }
  }

  /**
   * The trap, the field and the items of a square from the bottom to the top.
   * A vehicle lies above them and above corpses, see buildRenderLayers.
   * @param {any} scene
   * @param {{ x: number, y: number }} pos
   * @param {any} contents
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawContents(scene, pos, contents, dst) {
    const seed = this.tileVariant(pos);
    if (contents.trap) {
      const trap = contents.trap;
      const id = this.idName(scene, trap.id);
      if (!this.drawWithAliases(id, dst, seed)) {
        this.drawCenteredText(dst, trap.glyph, trap.dangerous ? PALETTE.red : PALETTE.amber, 0.65);
      }
    }
    if (contents.field) {
      this.drawField(scene, pos, contents.field, dst);
    }
    if (contents.item !== undefined && contents.item !== null && !contents.field?.covers) {
      const id = this.idName(scene, contents.item);
      if (this.atlas?.name === 'ASCIITileset' ||
          !this.drawWithAliases(id, dst, seed, 0, ITEM_LOOKS_LIKE)) {
        this.drawLetter(id, this.looks.get(id)?.glyph || '*', dst);
      }
      if (contents.more_items) this.drawItemHighlight(dst);
    }
  }

  /**
   * @param {{ x: number, y: number }} pos
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawFlame(pos, dst) {
    const box = compactMarkerBox(dst);
    if (box) {
      // Reserve the last row for the HP indicator.
      if (box.h > 1) {
        this.ctx.fillStyle = PALETTE.amber;
        this.ctx.fillRect(box.x + box.w - 1, box.y, 1, 1);
      }
      return;
    }
    const seed = this.tileVariant(pos);
    const half = Math.max(8, Math.floor(dst.w / 2));
    const corner = { x: dst.x + dst.w - half, y: dst.y, w: half, h: half };
    if (
      !this.atlas ||
      (!this.atlas.draw(this.ctx, 'overlay_effect_onfire', dst, seed, 0) &&
        !this.atlas.draw(this.ctx, 'fd_fire', corner, seed, 0))
    ) {
      this.drawCenteredText(corner, '▲', PALETTE.amber, 0.7);
    }
  }

  /**
   * @param {any} scene
   * @param {any} avatar
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawAvatar(scene, avatar, dst) {
    if (this.atlas?.name === 'ASCIITileset') {
      this.drawSymbol('@', dst, PALETTE.amber, 'YELLOW', true);
    } else if (!this.drawFigure(scene, avatar, 'player', dst, 0, this.facing.player.left)) {
      this.drawCenteredText(dst, '@', PALETTE.amber, 0.7);
    }
  }

  /** Some tilesets have no overmap sprites. Their chart keeps its letters. */
  get chartSprites() {
    return Boolean(this.atlas?.has('unknown_terrain') && this.atlas.has('field') &&
      this.atlas.projection !== 'isometric');
  }

  /**
   * BN `cata_tiles::draw_om`. The canvas holds the whole chart, one square
   * tile per cell. Only cells inside `clip` are painted.
   * @param {HTMLCanvasElement} canvas
   * @param {{ cell: number, dpr: number, clip: { x: number, y: number, w: number, h: number } }} view
   * @param {any} chart snapshot.chart_tiles
   * @param {any} snapshot
   * @param {{ bare?: boolean, notes?: Array<any>, marked?: Array<number[]>, path?: Array<number[]> }} overlay
   */
  drawOvermap(canvas, { cell, dpr, clip }, chart, snapshot, overlay = {}) {
    const ctx = canvas.getContext('2d', { alpha: false });
    if (!ctx || !this.chartSprites) return false;
    const [cols, rows] = chart.size;
    const [cx, cy, z] = chart.center;
    const [west, north] = [cx - (cols >> 1), cy - (rows >> 1)];
    const floors = chart.floors.map(runs => {
      const cells = new Uint32Array(cols * rows);
      let at = 0;
      for (let i = 0; i + 1 < runs.length; i += 2) {
        cells.fill(runs[i], at, at + runs[i + 1]);
        at += runs[i + 1];
      }
      return cells;
    });
    const names = chart.looks.map(look => look.looks.find(id => this.atlas.has(id)));
    const explored = new Set((snapshot.map_notes?.explored ?? []).filter(at => at[2] === z)
      .map(([x, y]) => `${x},${y}`));
    const old = this.ctx;
    this.ctx = ctx;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = '#000';
    ctx.fillRect(clip.x, clip.y, clip.w, clip.h);
    const square = (x, y) => ({ x: (x - west) * cell, y: (y - north) * cell, w: cell, h: cell });
    const shown = ([x, y]) => x >= west && y >= north && x < west + cols && y < north + rows;
    const sprite = (id, at) => this.atlas.draw(ctx, id, square(at[0], at[1]), 0, 0);
    const air = value => value && chart.looks[Math.floor((value - 1) / 20)]?.looks[0] === 'open_air';
    const terrain = (index, floor, dst, seed) => {
      const value = floors[floor][index];
      if (!value) return;
      const look = Math.floor((value - 1) / 20);
      const turn = (value - 1) % 20;
      const id = names[look];
      // The survivor may know a roof and not the floor under it.
      if (floor + 1 < floors.length && id && this.atlas.seeThrough(id)) terrain(index, floor + 1, dst, seed);
      const [part, rotation] = turn < 4 ? ['', turn] : connection(turn - 4);
      if (id && this.atlas.drawOriented(ctx, id, dst, seed, part, rotation)) return;
      const { glyph, fg } = chart.looks[look];
      this.drawSymbol(glyph, dst, xtermColor(fg) ?? PALETTE.white, ASCII_COLORS[fg % 8], fg >= 8);
    };
    const weather = chart.weather && z >= 0 ? chart.weather : null;
    const weatherR2 = weather ? weather.range * weather.range : -1;
    const first = (start, size) => Math.max(0, Math.floor(start / size));
    const last = (end, size, limit) => Math.min(limit, Math.ceil(end / size));
    for (let row = first(clip.y, cell); row < last(clip.y + clip.h, cell, rows); row += 1) {
      for (let col = first(clip.x, cell); col < last(clip.x + clip.w, cell, cols); col += 1) {
        const [x, y] = [west + col, north + row];
        const dst = square(x, y);
        const index = row * cols + col;
        if (!floors[0][index]) {
          this.atlas.draw(ctx, 'unknown_terrain', dst, 0, 0);
        } else {
          let floor = 0;
          while (air(floors[floor][index]) && floors[floor + 1]?.[index]) floor += 1;
          terrain(index, floor, dst, (x + y * 65536) >>> 0);
          // BN draws explored squares with its gray filter.
          if (explored.has(`${x},${y}`)) {
            ctx.save();
            ctx.globalCompositeOperation = 'saturation';
            ctx.fillStyle = '#808080';
            ctx.fillRect(dst.x, dst.y, cell, cell);
            ctx.globalCompositeOperation = 'source-over';
            ctx.fillStyle = 'rgb(0 0 0 / 35%)';
            ctx.fillRect(dst.x, dst.y, cell, cell);
            ctx.restore();
          }
        }
        if (weather) {
          const dx = x - weather.origin[0];
          const dy = y - weather.origin[1];
          if (dx * dx + dy * dy <= weatherR2) {
            if (weather.bg != null) {
              ctx.save();
              ctx.globalAlpha = 0.35;
              ctx.fillStyle = xtermColor(weather.bg) ?? PALETTE.cyan;
              ctx.fillRect(dst.x, dst.y, cell, cell);
              ctx.restore();
            }
            if (weather.glyph && weather.glyph !== ' ') {
              this.drawCenteredText(dst, weather.glyph, xtermColor(weather.fg) ?? PALETTE.white, 0.72);
            }
          }
        }
      }
    }
    const here = snapshot.map_notes?.player;
    const { notes = [], marked = [], path = [] } = overlay.bare ? {} : overlay;
    for (const at of overlay.bare ? [] : snapshot.map_notes?.vehicles?.at ?? []) {
      if (at[2] !== z || !shown(at)) continue;
      if (sprite('overmap_remembered_vehicle', at) || sprite('note_c_cyan', at)) continue;
      this.drawCenteredText(square(at[0], at[1]), 'c', xtermColor(6) ?? PALETTE.cyan, 0.8);
    }
    if (!overlay.bare && !chart.view?.no_hordes) {
      for (const horde of chart.hordes ?? []) {
        if (!Array.isArray(horde?.at) || horde.at[2] !== z || !shown(horde.at)) continue;
        const size = Math.max(1, Math.min(90, Math.trunc(horde.size || 0)));
        if (sprite(`overmap_horde_${size}`, horde.at)) continue;
        if (sprite('mon_zombie', horde.at)) continue;
        this.drawCenteredText(square(horde.at[0], horde.at[1]), size > 6 ? 'Z' : 'z',
          xtermColor(2) ?? '#55ff55', 0.8);
      }
    }
    for (const note of notes) {
      if (note.at[2] !== z || !shown(note.at) || note.label) continue;
      if (note.sprite && sprite(note.sprite, note.at)) continue;
      if (sprite(`note_${note.symbol}_${note.color}`, note.at)) continue;
      this.drawCenteredText(square(note.at[0], note.at[1]), note.symbol,
        xtermColor(note.ink) ?? PALETTE.yellow, 0.75);
    }
    for (const at of marked) if (at[2] === z && shown(at)) sprite('overmap_path', at);
    if (here?.[2] === z && shown(here) && snapshot.scene?.player) {
      this.drawAvatar(snapshot.scene, snapshot.scene.player, square(here[0], here[1]));
    }
    if (!sprite('cursor', chart.center)) this.drawBrackets(square(cx, cy), PALETTE.white);
    for (const at of path) {
      if (!shown(at)) continue;
      sprite(at[2] === z ? 'overmap_path' : at[2] > z ? 'overmap_path_above' : 'overmap_path_below', at);
    }
    const target = snapshot.map_notes?.waypoint ?? chart.mission;
    if (target && !overlay.bare) this.drawMissionArrow(target, chart.center, square, {
      left: west + Math.ceil(clip.x / cell), top: north + Math.ceil(clip.y / cell),
      right: west + Math.floor((clip.x + clip.w) / cell) - 1,
      bottom: north + Math.floor((clip.y + clip.h) / cell) - 1,
    });
    if (!weather) {
      for (const [at, name] of chart.cities ?? []) if (shown(at)) this.drawChartLabel(square(at[0], at[1]), name);
    }
    for (const note of notes) {
      if (note.label && note.at[2] === z && shown(note.at)) this.drawChartLabel(square(note.at[0], note.at[1]), note.label);
    }
    this.ctx = old;
    return true;
  }

  /** BN `get_mission_arrow`: on the target, or on the edge of the view towards it. */
  drawMissionArrow([tx, ty, tz], [cx, cy, z], square, { left, top, right, bottom }) {
    const inside = (x, y) => x >= left && x <= right && y >= top && y <= bottom;
    let id = 'mission_cursor';
    let [x, y] = [tx, ty];
    if (inside(tx, ty)) {
      if (tz !== z) id = tz > z ? 'mission_arrow_up' : 'mission_arrow_down';
    } else {
      const line = bresenhamLine({ x: cx, y: cy }, { x: tx, y: ty });
      const edge = line.filter(p => inside(p.x, p.y)).at(-1);
      if (!edge) return;
      ({ x, y } = edge);
      const turn = Math.round(Math.atan2(ty - cy, tx - cx) / (Math.PI / 4));
      id = 'mission_arrow_' + ['e', 'se', 's', 'sw', 'w', 'nw', 'n', 'ne'][(turn + 8) % 8];
    }
    const dst = square(x, y);
    if (!this.atlas.draw(this.ctx, id, dst, 0, 0)) this.drawCenteredText(dst, '*', PALETTE.red, 0.8);
  }

  /**
   * The short pictures of a shot and a blow, and the texts that drift away
   * from whoever is hit. Returns whether the next one is due soon.
   */
  drawFlashes(scene, view, cellMap, nowMs) {
    const { hits, shots, texts } = this.flashes.at(scene, nowMs);
    if (texts.length > 0) this.moving = true;
    if (this.atlas) {
      for (const { item, flame, path } of shots) {
        const names = [item && `animation_bullet_${item}`, item, flame && 'animation_bullet_flame', 'animation_bullet_normal_0deg', 'animation_bullet_normal'];
        const name = names.find((id) => id && this.atlas.has(id));
        if (name) for (const { at, to } of path) this.drawTurned(name, view.square(at), Math.atan2(to[0], -to[1]));
      }
      for (const at of hits) this.drawLit('animation_hit', view.square(at));
    }
    for (const text of texts) this.drawCombatText(text, view);
    return hits.length > 0 || shots.length > 0;
  }

  /** @param {number} angle clockwise from the north, in radians */
  drawTurned(id, dst, angle) {
    const ctx = this.ctx;
    if (!angle || this.atlas.projection === 'isometric') return this.drawLit(id, dst);
    ctx.save();
    ctx.translate(dst.x + dst.w / 2, dst.y + dst.h / 2);
    ctx.rotate(angle);
    const drawn = this.drawLit(id, { ...dst, x: -dst.w / 2, y: -dst.h / 2 });
    ctx.restore();
    return drawn;
  }

  /** BN prints the two words of a text in the font of the map. */
  drawCombatText({ at, side, words }, view) {
    const ctx = this.ctx;
    const place = view.square(at);
    ctx.save();
    ctx.font = `16px ${FONT_MONO}`;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'top';
    const widths = words.map(({ text }) => ctx.measureText(text).width);
    const width = widths.reduce((sum, one) => sum + one, 0);
    let x = Math.round(place.x - (side < 0 ? width - 8 : side > 0 ? 0 : width / 2));
    words.forEach(({ text, color }, i) => {
      ctx.fillStyle = '#000';
      for (const [dx, dy] of [[1, 0], [0, -1], [-1, 0], [0, 1]]) ctx.fillText(text, x + dx, place.y + dy);
      ctx.fillStyle = color;
      ctx.fillText(text, x, place.y);
      x += widths[i];
    });
    ctx.restore();
  }

  /** BN writes a place label in yellow on a black box. */
  drawChartLabel(dst, label) {
    const ctx = this.ctx;
    ctx.save();
    ctx.font = `16px ${FONT_MONO}`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    const width = ctx.measureText(label).width;
    const [x, y] = [dst.x + dst.w / 2, dst.y + dst.h / 2];
    ctx.fillStyle = '#000';
    ctx.fillRect(x - width / 2, y - 8, width, 16);
    ctx.fillStyle = xtermColor(11);
    ctx.fillText(label, x, y);
    ctx.restore();
  }

  /**
   * @param {Viewport} view
   * @param {Array<any>} marks
   */
  drawMarks(view, marks, targeting = false) {
    const ctx = this.ctx;
    const panel = view.rect;
    for (const mark of marks) {
      if (!mark?.at || typeof mark.at.x !== 'number' || typeof mark.at.y !== 'number') {
        continue;
      }
      const r = view.square(mark.at);
      if (
        r.x >= panel.x + panel.w ||
        r.x + r.w <= panel.x ||
        r.y >= panel.y + panel.h ||
        r.y + r.h <= panel.y
      ) {
        continue;
      }
      const color = toneColor(mark.tone);
      let glyph = mark.glyph ?? null;
      const shape = mark.shape;
      const tile = markTile(mark, targeting);
      if (tile && this.drawLit(tile, r)) continue;
      if (shape && typeof shape === 'object') {
        if ('dot' in shape) {
          const size = Math.max(2, shape.dot?.size ?? 6);
          ctx.fillStyle = color;
          drawMapDot(ctx, r, size);
        } else if ('arrow' in shape && shape.arrow && typeof shape.arrow === 'object') {
          this.fillGround(r, 'rgba(10, 36, 42, 0.63)');
          if (!glyph) {
            glyph = directionArrow(shape.arrow.to, view.projection);
          }
        }
      } else if (shape === 'frame') {
        this.drawBrackets(r, color);
      } else if (shape === 'fill') {
        // For tilesets without BN's `highlight` tile.
        if (targeting && mark.tone === 'good') this.drawBrackets(r, PALETTE.amber);
        // BN draw_zone_overlay: half a light green over a chosen area.
        else if (mark.tone === 'muted') this.fillGround(r, hexRgba(color, 0.27));
        else this.fillGround(r, hexRgba(BN_COLORS.LGREEN, 0.5));
      }
      if (glyph) {
        this.drawCenteredText(r, glyph, color, 0.62);
      }
    }
  }

  /**
   * @param {any} scene
   * @param {any} body
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {{ x: number, y: number } | null} [pos=body?.at]
   */
  drawBody(scene, body, dst, pos = body?.at) {
    const id = `corpse_${this.idName(scene, body.id)}`;
    const where = body?.at ?? pos;
    const seed = where && Number.isInteger(where.x) && Number.isInteger(where.y)
      ? this.tileVariant(where)
      : 0;
    if (this.atlas?.name === 'ASCIITileset') {
      this.drawSymbol('%', dst, PALETTE.magenta, 'MAGENTA', true);
    } else if (
      !this.atlas ||
      (!this.atlas.draw(this.ctx, id, dst, seed, 0) &&
        !this.atlas.draw(this.ctx, 'corpse', dst, seed, 0))
    ) {
      this.drawCenteredText(dst, '%', PALETTE.amber, 0.58);
    }
  }

  /** BN draw_zombie_revival_indicators. Few tilesets have the mark. */
  drawRevival(body, dst) {
    if (body.rises) this.drawLit('zombie_revival_indicator', dst);
  }

  /**
   * BN marks a creature that sees the survivor with the color of its attitude.
   * @param {{ watches?: string } | null} nearbyInfo
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawWatching(nearbyInfo, dst) {
    if (nearbyInfo?.watches) {
      this.drawLit(`overlay_${nearbyInfo.watches}_sees_player`, dst);
    }
  }

  /**
   * @param {any} npc
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawNpc(scene, npc, dst, nearbyInfo = null) {
    const color = npc.hostile ? PALETTE.red : PALETTE.green;
    if (this.atlas?.name === 'ASCIITileset') {
      this.drawSymbol('@', dst, color, npc.hostile ? 'RED' : 'GREEN', true);
    } else if (!this.drawFigure(scene, npc, 'npc', dst, npc.seed, this.facing.left.has(npc))) {
      this.drawCenteredText(dst, '@', color, 0.65);
    }
    this.drawWatching(nearbyInfo, dst);
  }

  /**
   * @param {any} scene
   * @param {{ x: number, y: number }} pos
   * @param {any} monster
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {{ attitude?: string, watches?: string } | null} [nearbyInfo=null]
   */
  drawMonster(scene, pos, monster, dst, nearbyInfo = null) {
    const id = this.idName(scene, monster.id);
    const attitude = nearbyInfo?.attitude ?? 'hostile';
    const attColor =
      attitude === 'friendly'
        ? PALETTE.green
        : attitude === 'neutral'
          ? PALETTE.amber
          : PALETTE.red;
    const asciiAtt =
      attitude === 'friendly' ? 'GREEN' : attitude === 'neutral' ? 'YELLOW' : 'RED';
    if (this.atlas?.name === 'ASCIITileset') {
      this.drawSymbol(monster.glyph || 'Z', dst, attColor, asciiAtt, true);
    } else {
      if (this.atlas) this.atlas.mirrored = this.facing.left.has(monster);
      const seed = (Number.isInteger(monster.seed) ? monster.seed : this.tileVariant(pos)) >>> 0;
      const drawn = this.drawWithAliases(id, dst, seed);
      if (this.atlas) this.atlas.mirrored = false;
      if (!drawn) this.drawCenteredText(dst, monster.glyph || 'Z', attColor, 0.65);
    }
    this.drawWatching(nearbyInfo, dst);
    if (monster.burning) {
      this.drawFlame(pos, dst);
    }
  }

  /**
   * Renders a lower-floor Below tile in place of open air, in BN's haze.
   * @param {any} scene
   * @param {any} below
   * @param {{ x: number, y: number, w: number, h: number }} dst
   */
  drawBelow(scene, below, dst) {
    const pos = below.at;
    if (this.atlas) this.atlas.haze = belowHaze(below.depth);
    for (const [idx, sprite] of [below.terrain, below.furniture].entries()) {
      if (!sprite) continue;
      if (this.atlas?.name === 'ASCIITileset') {
        const name = this.idName(scene, sprite.id);
        const col = idx === 1 ? 'YELLOW' : asciiColorForTerrain(name, sprite.glyph);
        this.drawSymbol(sprite.glyph, dst, asciiCssColor(col), col, idx === 1);
      } else if (!this.drawSpriteObj(scene, sprite, dst, pos, idx === 0 ? TERRAIN_LOOKS_LIKE : null)) {
        this.drawLetter(this.idName(scene, sprite.id), sprite.glyph, dst);
      }
    }
    if (below.item != null) {
      this.drawContents(
        scene,
        pos,
        {
          item: below.item,
          more_items: Boolean(below.more_items),
        },
        dst,
      );
    }
    if (below.body) {
      this.drawBody(scene, below.body, dst, pos);
    }
    if (below.vehicle) {
      this.drawVehicle(scene, below.vehicle, dst);
    }
    if (below.body) this.drawRevival(below.body, dst);
    if (below.npc) {
      this.drawNpc(scene, below.npc, dst);
    }
    if (below.monster) {
      this.drawMonster(scene, pos, below.monster, dst);
    }
    if (this.atlas) this.atlas.haze = 0;
  }

  /**
   * Shows the next frame. Pictures of the pack can still be on their way: the
   * pack before stays until a new one has all of the frame, and later the last
   * whole frame stays, so that no tile is missing or looks like another one.
   * @param {any} snapshot
   * @param {{ zoomIndex: number, zoomSteps?: number, fixedCamera: boolean, lookPointer?: {x: number, y: number} | null, nowMs?: number }} opts
   * @returns {boolean}
   */
  render(snapshot, opts) {
    this.held = false;
    const { coming } = this;
    // One drawing asks for all pictures of the frame.
    if (coming && !coming.pictures?.waits) {
      const before = { atlas: this.atlas, pan: this.pan };
      this.setAtlas(coming, opts.zoomIndex, opts.zoomSteps);
      const animating = this.paint(snapshot, opts);
      if (!coming.incomplete) {
        this.coming = null;
        return animating;
      }
      this.atlas = before.atlas;
      this.pan = before.pan;
    }
    if (!this.atlas?.pictures?.left.size) return this.paint(snapshot, opts);

    const { canvas, viewport } = this;
    const kept = (this.lastFrame ??= document.createElement('canvas'));
    if (kept.width !== canvas.width) kept.width = canvas.width;
    if (kept.height !== canvas.height) kept.height = canvas.height;
    kept.getContext('2d', { alpha: false })?.drawImage(canvas, 0, 0);
    const animating = this.paint(snapshot, opts);
    if (this.atlas.incomplete) {
      this.held = true;
      this.viewport = viewport;
      this.ctx.setTransform(1, 0, 0, 1, 0, 0);
      this.ctx.drawImage(kept, 0, 0);
    }
    return animating;
  }

  /**
   * Draws one complete frame. Returns true if camera easing needs another frame.
   * @param {any} snapshot
   * @param {{ zoomIndex: number, zoomSteps?: number, fixedCamera: boolean, lookPointer?: {x: number, y: number} | null, nowMs?: number }} opts
   * @returns {boolean}
   */
  paint(snapshot, opts) {
    if (this.atlas) this.atlas.incomplete = false;
    this.resize();
    const ctx = this.ctx;
    if (!ctx) {
      return false;
    }
    const nowMs = opts.nowMs ?? performance.now();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = PALETTE.bg;
    ctx.fillRect(0, 0, this.logicalWidth, this.logicalHeight);

    const received = snapshot?.scene;
    if (
      !received ||
      !received.player?.at ||
      typeof received.player.at.x !== 'number' ||
      typeof received.player.at.y !== 'number'
    ) {
      this.viewport = null;
      return false;
    }
    this.rememberShownCells(received, snapshot.action);
    const ahead = opts.steps?.length ? this.walkAhead(received, opts.steps) : received.player.at;
    const scene = ahead === received.player.at ? received : Object.create(received, {
      player: { value: { ...received.player, at: ahead } },
    });

    this.facing.watch(scene, this.idName.bind(this, scene));
    if (this.atlas) {
      this.atlas.setSeason?.(snapshot.env?.season ?? '');
      this.atlas.frame = opts.still ? null : Math.floor(nowMs / 17);
      this.atlas.moving = false;
    }
    const projection = this.atlas?.projection ?? 'square';
    const zoom = zoomPixels(this.atlas, opts.zoomIndex, opts.zoomSteps);
    this.trackCamera(scene, opts.fixedCamera, nowMs);
    const { offset: motion, active: animating } = this.motionOffset(projection, zoom, nowMs);
    // V overlays a read-only marker. Keep the player's camera, including
    // any fixed anchor and drag offset, intact when the list closes.
    const point = snapshot.list?.id === 'listitems' && snapshot.list.nearby?.at;
    const nearby = point && Number.isInteger(point.x) && Number.isInteger(point.y) &&
        point.x >= 0 && point.y >= 0 && point.x < scene.width && point.y < scene.height ? point : null;
    const focus = nearby ?? this.aimView?.center ?? (opts.fixedCamera
      ? (this.anchor ?? scene.player.at)
      : (this.lookView?.center ?? scene.focus ?? scene.player.at));

    const rect = { x: 0, y: 0, w: this.logicalWidth, h: this.logicalHeight };
    const view = new Viewport({
      projection,
      focus,
      width: zoom,
      spriteHeight: projection === 'isometric'
        ? Math.trunc(this.atlas.baseHeight * this.atlas.pixelScale * zoomScale(opts.zoomIndex, opts.zoomSteps))
        : undefined,
      rect,
      pan: nearby ? [0, 0] : this.pan,
      motion: nearby ? [0, 0] : motion,
      fixed: opts.fixedCamera,
    });
    this.viewport = view;
    this.renderedFloor = scene.floor ?? 0;
    this.mapSize = { width: scene.width, height: scene.height };

    let cellMap;
    if (scene.cellMap instanceof Map) {
      cellMap = scene.cellMap;
    } else {
      if (!this.cellCache || this.cellCache.cellsRef !== scene.cells) {
        this.cellCache = {
          width: scene.width,
          height: scene.height,
          cellsRef: scene.cells,
          map: indexCells(scene.cells),
        };
      }
      cellMap = this.cellCache.map;
    }
    const zoneMem = this.zoneMemory(scene.zone ?? '', scene.floor ?? 0);

    let belowMap = null;
    if (Array.isArray(scene.below) && scene.below.length > 0) {
      if (!this.belowCache || this.belowCache.ref !== scene.below) {
        this.belowCache = { ref: scene.below, map: indexCells(scene.below) };
      }
      belowMap = this.belowCache.map;
    }

    const margin = this.atlas ? this.atlas.margin(zoom) : zoom;
    const minX = -margin;
    const minY = -margin;
    const maxX = rect.w + margin;
    const maxY = rect.h + margin;
    const inBounds = (r) => r.x < maxX && r.x + r.w > minX && r.y < maxY && r.y + r.h > minY;

    const visiblePositions = view.visible(scene.width, scene.height, margin);
    const { layers, playerDst } = buildRenderLayers(
      scene,
      visiblePositions,
      view,
      motion,
      inBounds,
      cellMap,
      belowMap,
    );

    const exploding = this.layBlasts(scene, view, layers, nowMs);

    // Index visible nearby metadata (attitude, who sees the survivor) by tile coordinate.
    /** @type {Map<number, any> | null} */
    let nearbyMap = null;
    const otherFloor = Boolean(scene.window?.look_dz);
    if (!otherFloor && Array.isArray(snapshot.nearby) && snapshot.nearby.length > 0) {
      nearbyMap = new Map();
      for (const entry of snapshot.nearby) {
        if (!entry || !Number.isFinite(entry.dx) || !Number.isFinite(entry.dy)) {
          continue;
        }
        const key = packTileKey(received.player.at.x + Math.trunc(entry.dx), received.player.at.y + Math.trunc(entry.dy));
        if (key !== null && !nearbyMap.has(key)) {
          nearbyMap.set(key, entry);
        }
      }
    }

    const nearbyAt = (at) => nearbyMap?.get(packTileKey(at.x, at.y)) ?? null;

    this.drawUnseen(cellMap, scene, view);

    for (const item of layers) {
      const { pos, dst, kind, data } = item;
      if (this.atlas) {
        const cell = kind === 'ground' ? data : cellMap.get(packTileKey(pos.x, pos.y));
        this.atlas.filter = cell?.seen === 'memory' ? 'memory' : cell?.dim ? 'shadow' : '';
      }
      switch (kind) {
        case 'below':
          this.drawBelow(scene, data, dst);
          break;
        case 'ground': {
          const key = packTileKey(pos.x, pos.y);
          this.drawGround(
            scene,
            data,
            pos,
            dst,
            key !== null ? (zoneMem.get(key) ?? this.guessed.get(key) ?? null) : null,
            Boolean(key !== null && belowMap?.has(key)),
            cellMap,
          );
          break;
        }
        case 'objects':
          if (data.furniture) {
            if (this.atlas?.name === 'ASCIITileset') {
              this.drawSymbol(data.furniture.glyph, dst, PALETTE.amber, 'YELLOW', true);
            } else if (!this.drawSpriteObj(scene, data.furniture, dst, pos)) {
              this.drawLetter(this.idName(scene, data.furniture.id), data.furniture.glyph, dst);
            }
          }
          if (data.contents) {
            this.drawContents(scene, pos, data.contents, dst);
          }
          break;
        case 'blast':
          this.drawBlast(pos, data, dst);
          break;
        case 'body':
          this.drawBody(scene, data, dst, pos);
          break;
        case 'vehicle':
          this.drawVehicle(scene, data, dst);
          break;
        case 'npc':
          this.drawNpc(scene, data, dst, nearbyAt(pos));
          break;
        case 'monster':
          this.drawMonster(scene, pos, data, dst, nearbyAt(pos));
          break;
        case 'revival':
          this.drawRevival(data, dst);
          break;
        case 'player':
          this.drawAvatar(scene, data, dst);
          break;
      }
    }

    if (this.atlas) this.atlas.filter = '';
    const falling = !opts.still && !otherFloor &&
      this.drawWeather(snapshot.env?.weather_id, scene, visiblePositions, cellMap, view, nowMs);
    /** Whether the next picture differs without any input. */
    this.moving = falling || Boolean(this.atlas?.moving);
    this.flashes.watch(received, snapshot.action, nowMs, opts.still);
    const flashing = !otherFloor && this.drawFlashes(scene, view, cellMap, nowMs);

    // BN's mouse cursor moves independently of the center of the view.
    const cursor = nearby ?? opts.lookPointer ?? scene.focus;
    const hasDistinctFocus = Boolean(cursor &&
      (otherFloor || cursor.x !== scene.player.at.x || cursor.y !== scene.player.at.y));
    // A sprite needs no frame, as in BN. Letters do.
    if (!otherFloor && !this.atlas) {
      this.drawBrackets(playerDst, hasDistinctFocus ? PALETTE.muted : PALETTE.amber);
    }

    // Draw a trail to the selected nearby object or the aimed square. BN
    // shows an object of the list with nothing but the end of the line.
    let pointed = false;
    if (hasDistinctFocus && (nearby || snapshot.mode === 'aim' || snapshot.aim)) {
      const blocked = snapshot.aim?.blocked === true;
      const lineColor = nearby ? PALETTE.aqua : blocked ? PALETTE.red : PALETTE.amber;
      const line = bresenhamLine(scene.player.at, cursor);
      const dotSize = zoom <= 24 ? 3 : 4;
      ctx.fillStyle = lineColor;
      for (let i = 1; i < line.length - 1; i += 1) {
        const pr = view.square(line[i]);
        if (pr.x < rect.w && pr.x + pr.w > 0 && pr.y < rect.h && pr.y + pr.h > 0) {
          if (!this.drawLit('animation_line', pr)) drawMapDot(ctx, pr, dotSize);
        }
      }
      pointed = this.drawLit('line_target', view.square(cursor)) && Boolean(nearby);
    }

    // Status.route preview hides the first `guided` suggested-route marks.
    const route = otherFloor ? null : snapshot.status?.route;
    let marks = Array.isArray(scene.marks) ? scene.marks : [];
    const last = marks.at(-1);
    if (opts.lookPointer && cursor !== scene.focus && last?.shape === 'frame' &&
        last.at.x === scene.focus?.x && last.at.y === scene.focus?.y) {
      marks = [...marks.slice(0, -1), { ...last, at: cursor }];
    }
    if (route && Array.isArray(route.steps)) {
      const guided = typeof scene.guided === 'number' ? scene.guided : 0;
      marks = marks.slice(guided);
      // Leave out what the survivor on the screen has walked already.
      const walked = scene === received ? -1
        : route.steps.findLastIndex(step => step.x === ahead.x && step.y === ahead.y);
      for (const step of route.steps.slice(walked + 1)) {
        const sr = view.square(step);
        if (sr.x < rect.w && sr.x + sr.w > 0 && sr.y < rect.h && sr.y + sr.h > 0) {
          const end = route.target && step.x === route.target.x && step.y === route.target.y;
          if (this.drawLit(end ? 'line_target' : 'animation_line', sr)) continue;
          if (sr.h < 16) {
            ctx.fillStyle = PALETTE.aqua;
            drawMapDot(ctx, sr, 4);
          } else {
            const cx = Math.round(sr.x + sr.w / 2);
            const cy = Math.round(sr.y + sr.h / 2);
            ctx.beginPath();
            ctx.moveTo(cx, cy - 6);
            ctx.lineTo(cx + 6, cy);
            ctx.lineTo(cx, cy + 6);
            ctx.lineTo(cx - 6, cy);
            ctx.closePath();
            ctx.fillStyle = 'rgba(0, 0, 0, 0.72)';
            ctx.fill();
            ctx.strokeStyle = PALETTE.aqua;
            ctx.lineWidth = 2;
            ctx.stroke();
          }
          if (end) {
            this.drawBrackets(sr, PALETTE.amber);
          }
        }
      }
    }

    const targeting = ['open', 'close'].includes(snapshot.mode) ||
      (snapshot.map && ['examine', 'pickup', 'jump'].includes(snapshot.list?.id));
    this.drawMarks(view, marks, targeting);

    if (hasDistinctFocus) {
      const focusRect = view.square(cursor);
      const reticleColor = snapshot.aim?.blocked
        ? PALETTE.red
        : snapshot.mode === 'aim'
          ? PALETTE.amber
          : PALETTE.aqua;
      if (!pointed && !this.drawLit('cursor', focusRect)) {
        this.drawBrackets(focusRect, reticleColor);
      }
    }

    if (opts.goal && !otherFloor) this.drawBrackets(view.square(opts.goal), PALETTE.amber, 3);

    if (
      this.hovered &&
      !opts.lookPointer &&
      snapshot.map &&
      !snapshot.question &&
      snapshot.status?.slots?.selected == null
    ) {
      this.strokeOutline(view.square(this.hovered), PALETTE.white, 1.5);
    }

    return animating || exploding || flashing;
  }
}
