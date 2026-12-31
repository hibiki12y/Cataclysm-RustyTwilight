/**
 * Pure ES2022 parser and multi-sheet Canvas2D sprite atlas for Cataclysm-BN
 * tilesets, defaulting to MSX++UnDeadPeopleEdition.
 *
 * Mirrors crates/crt/src/graphics/atlas.rs and terrain.rs:
 * - One global row-major sprite index space across heterogeneous sheets
 * - Weighted deterministic variants keyed by terrain.rs variant(pos)
 * - 4-bit N/E/S/W autotiling via additional_tiles + rotation
 * - Color-key transparency (e.g. ASCIITileset) via offscreen canvas
 * - fallback.png CP437 ASCII glyph fallback when an id has no sprite
 */

export const DEFAULT_TILESET = 'MSX++UnDeadPeopleEdition';

export const MAX_ATLAS_SHEETS = 96;
export const MAX_SHEET_DIMENSION = 16384;
export const MAX_SHEET_PIXELS = 33_554_432;
export const MAX_TOTAL_ATLAS_PIXELS = 134_217_728;
export const MAX_COLORKEY_DIMENSION = 8192;
export const MAX_COLORKEY_PIXELS = 33_554_432;
export const MAX_MARGIN_TILES = 8;
export const MAX_ART_DEPTH = 2;
export const MAX_ART_NODES = 256;
export const MAX_CONCURRENT_SHEET_LOADS = 3;

const SAFE_SHEET_PATH_RE = /^[A-Za-z0-9._-]+(?:\/[A-Za-z0-9._-]+)*\.png$/i;

/** Order matches crates/crt/src/graphics/settings.rs TILESETS. */
export const TILESETS = Object.freeze([
  'UltimateCataclysm',
  'RetroDaysTileset',
  'RetroDays+Tileset',
  'HitButton_iso',
  'HoderTileset',
  'ChestHole16Tileset',
  'BrownLikeBears',
  'MSX++UnDeadPeopleEdition',
  'ASCIITileset',
]);

/**
 * Deterministic per-square hash identical to graphics/terrain.rs variant(pos).
 * @param {{ x: number, y: number }} pos
 * @returns {number} unsigned 32-bit integer
 */
export function variant(pos) {
  const x = pos.x & 0xffff;
  const y = pos.y & 0xffff;
  let n = (x | (y << 16)) >>> 0;
  n = Math.imul((n ^ (n >>> 16)) >>> 0, 0x7feb352d) >>> 0;
  n = Math.imul((n ^ (n >>> 15)) >>> 0, 0x846ca68b) >>> 0;
  return (n ^ (n >>> 16)) >>> 0;
}

/**
 * Maps a 4-bit N(1)/E(2)/S(4)/W(8) link mask to BN additional_tiles id and
 * pre-rotated sprite index. Identical to graphics/atlas.rs connection(mask).
 * @param {number} mask
 * @returns {[string, number]}
 */
export function connection(mask) {
  switch (mask & 0x0f) {
    case 0:
      // Furniture that stands alone turns to a wall or a workbench.
      return ['unconnected', (mask >> 4) & 3];
    case 15:
      return ['center', 0];
    case 5:
      return ['edge', 0];
    case 10:
      return ['edge', 1];
    case 4:
      return ['end_piece', 0];
    case 2:
      return ['end_piece', 1];
    case 1:
      return ['end_piece', 2];
    case 8:
      return ['end_piece', 3];
    case 6:
      return ['corner', 0];
    case 3:
      return ['corner', 1];
    case 9:
      return ['corner', 2];
    case 12:
      return ['corner', 3];
    case 14:
      return ['t_connection', 0];
    case 7:
      return ['t_connection', 1];
    case 11:
      return ['t_connection', 2];
    default:
      return ['t_connection', 3];
  }
}

/**
 * BN vehicle sprite lists are ordered north, west, south, east. A diagonal
 * vehicle leans to the north or the south, as in BN tileray::dir4.
 * Matches graphics/terrain.rs vehicle().
 * @param {string} facing
 * @returns {number}
 */
export function vehicleRotation(facing) {
  switch (facing) {
    case 'west':
      return 1;
    case 'south':
    case 'south_east':
    case 'south_west':
      return 2;
    case 'east':
      return 3;
    default:
      return 0;
  }
}

const average = (r, g, b) => (85 * (r + g + b)) >> 8;
const black = (r, g, b) => r === 0 && g === 0 && b === 0;

/**
 * The pixel functions of BN sdl_utils.cpp: `shadow` for squares at
 * `lit_level::LOW`, `memory` (sepia) for remembered ones, `veil` for the
 * haze over the sprites of lower floors.
 * @type {Readonly<Record<string, (r: number, g: number, b: number) => [number, number, number]>>}
 */
export const PIXEL_FILTERS = Object.freeze({
  shadow(r, g, b) {
    if (black(r, g, b)) return [r, g, b];
    // Lift non-black low-light pixels above lighting_hidden (~rgb(25,25,25))
    // while keeping smooth monotonic contrast and staying dimmer/desaturated
    // relative to full-lit sprites (avg 1..254 -> 38..177).
    const v = 38 + Math.round((average(r, g, b) / 255) ** 1.2 * 140);
    return [v, v, v];
  },
  memory(r, g, b) {
    if (black(r, g, b)) return [r, g, b];
    const light = Math.min(Math.round((average(r, g, b) / 255) ** 1.6 * 150), 100);
    const mix = (from, to) => Math.trunc((from * (100 - light) + to * light) / 100);
    return [mix(48, 241), mix(31, 220), mix(25, 163)];
  },
  veil: () => [128, 255, 255],
});

/**
 * The blend modes of the tints that ship with BN, for one channel of
 * `apply_surf_blend_effect`.
 * @type {Readonly<Record<string, (base: number, tint: number) => number>>}
 */
const BLENDS = Object.freeze({
  multiply: (base, tint) => Math.trunc((base * tint) / 256),
  softlight(base, tint) {
    const square = Math.trunc(((255 - 2 * tint) * base * base) / 256);
    return Math.max(0, Math.min(255, Math.trunc((square + 2 * tint * base) / 256)));
  },
});

/** @typedef {{ key: string, rgb: number[], blend: (base: number, tint: number) => number }} Tint */

/** Turns of `drawSprite`: BN quarter turns to the left, then a mirror image. */
export const MIRRORED = 4;
/**
 * The size of a canvas with altered sprites. A browser copies the whole
 * canvas when one that was just drawn from gets another sprite.
 */
const CACHE_PAGE = 256;
const MAX_CACHE_PAGES = 128;

/**
 * Validates that a sheet path from tile_config.json is a plain relative PNG path.
 * @param {unknown} file
 * @returns {string}
 */
export function validateSheetFile(file) {
  if (typeof file !== 'string' || file.length === 0 || file.length > 256) {
    throw new Error('missing sheet file');
  }
  if (!SAFE_SHEET_PATH_RE.test(file)) {
    throw new Error(`invalid sheet path: ${file}`);
  }
  const parts = file.split('/');
  if (parts.some((p) => p === '.' || p === '..')) {
    throw new Error(`invalid sheet path: ${file}`);
  }
  return file;
}

/**
 * Validates a sheet's optional color-key transparency object before pixel allocation.
 * @param {unknown} raw
 * @param {string} file
 * @returns {{ R: number, G: number, B: number } | null}
 */
export function parseTransparency(raw, file = 'sheet') {
  if (raw === null || raw === undefined) {
    return null;
  }
  if (typeof raw !== 'object' || Array.isArray(raw)) {
    throw new Error(`invalid transparent color in ${file}`);
  }
  const obj = /** @type {Record<string, unknown>} */ (raw);
  const r = Object.hasOwn(obj, 'R') ? obj.R : undefined;
  const g = Object.hasOwn(obj, 'G') ? obj.G : undefined;
  const b = Object.hasOwn(obj, 'B') ? obj.B : undefined;
  if (
    Number.isInteger(r) &&
    Number.isInteger(g) &&
    Number.isInteger(b) &&
    /** @type {number} */ (r) >= 0 &&
    /** @type {number} */ (r) <= 255 &&
    /** @type {number} */ (g) >= 0 &&
    /** @type {number} */ (g) <= 255 &&
    /** @type {number} */ (b) >= 0 &&
    /** @type {number} */ (b) <= 255
  ) {
    return {
      R: /** @type {number} */ (r),
      G: /** @type {number} */ (g),
      B: /** @type {number} */ (b),
    };
  }
  throw new Error(`invalid transparent color in ${file}`);
}

/**
 * Validates pixel dimensions for a sprite sheet against safe memory caps.
 * @param {unknown} width
 * @param {unknown} height
 * @param {string} file
 * @param {number} [maxDim=MAX_SHEET_DIMENSION]
 * @param {number} [maxPixels=MAX_SHEET_PIXELS]
 * @returns {{ width: number, height: number, pixels: number }}
 */
function validateSheetDimensions(
  width,
  height,
  file,
  maxDim = MAX_SHEET_DIMENSION,
  maxPixels = MAX_SHEET_PIXELS,
) {
  if (
    typeof width !== 'number' ||
    typeof height !== 'number' ||
    !Number.isInteger(width) ||
    !Number.isInteger(height) ||
    width < 1 ||
    height < 1 ||
    width > maxDim ||
    height > maxDim
  ) {
    throw new Error(`sheet dimensions out of bounds in ${file}`);
  }
  const pixels = width * height;
  if (!Number.isSafeInteger(pixels) || pixels > maxPixels) {
    throw new Error(`sheet pixel budget exceeded in ${file}`);
  }
  return { width, height, pixels };
}

function makeAbortError() {
  const err = new Error('Tileset load aborted');
  err.name = 'AbortError';
  return err;
}

/**
 * @param {unknown} value
 * @param {number} fallback
 * @returns {number}
 */
function parseDimension(value, fallback) {
  const n = typeof value === 'number' && Number.isInteger(value) ? value : fallback;
  if (!Number.isInteger(n) || n < 1 || n > 2048) {
    throw new Error(`invalid tile size: ${String(value)}`);
  }
  return n;
}

/**
 * @param {unknown} value
 * @returns {number}
 */
function parseOffset(value) {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return 0;
  }
  const n = Math.trunc(value);
  return Math.max(-2048, Math.min(2048, n));
}

/**
 * @param {unknown} value
 * @param {number} start the sprite that the record counts from
 * @returns {number[]}
 */
function readSpriteIds(value, start) {
  if (Array.isArray(value)) {
    const out = [];
    for (const item of value) {
      if (typeof item === 'number' && Number.isInteger(item) && item >= 0 && item <= 0xffffffff) {
        out.push(start + item);
      }
    }
    return out;
  }
  if (typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 0xffffffff) {
    return [start + value];
  }
  return [];
}

/**
 * @typedef {{ weight: number, sprites: number[] }} SpriteVariant
 */

/**
 * Weighted sprite list matching graphics/atlas.rs Sprites.
 */
export class Sprites {
  /**
   * @param {SpriteVariant[]} variants
   */
  constructor(variants = []) {
    this.variants = variants;
    let total = 0;
    for (const v of variants) {
      total += v.weight;
    }
    this.totalWeight = total;
  }

  /**
   * @param {unknown} value
   * @param {number} [start=0]
   * @returns {Sprites}
   */
  static read(value, start = 0) {
    if (value === null || value === undefined) {
      return new Sprites([]);
    }
    const variants = [];
    if (
      Array.isArray(value) &&
      value.length > 0 &&
      typeof value[0] === 'object' &&
      value[0] !== null &&
      !Array.isArray(value[0])
    ) {
      for (const entry of value) {
        if (!entry || typeof entry !== 'object') {
          continue;
        }
        const rawWeight =
          typeof entry.weight === 'number' && Number.isInteger(entry.weight) && entry.weight >= 0
            ? entry.weight
            : 1;
        const weight = Math.min(65535, rawWeight);
        const sprites = readSpriteIds(entry.sprite, start);
        if (weight > 0 && sprites.length > 0) {
          variants.push({ weight, sprites });
        }
      }
    } else {
      const sprites = readSpriteIds(value, start);
      if (sprites.length > 0) {
        variants.push({ weight: 1, sprites });
      }
    }
    return new Sprites(variants);
  }

  /**
   * Picks a sprite index deterministically using seed and rotation.
   * @param {number} seed
   * @param {number} [rotation=0]
   * @returns {number | null}
   */
  pick(seed = 0, rotation = 0) {
    const sprites = this.choose(seed);
    return sprites ? sprites[(rotation >>> 0) % sprites.length] : null;
  }

  /**
   * The turn of the picture itself. A list has one picture for each side.
   * @param {number} [seed=0]
   * @param {number} [rotation=0]
   */
  turn(seed = 0, rotation = 0) {
    return this.choose(seed)?.length === 1 ? rotation : 0;
  }

  /**
   * @param {number} seed
   * @returns {number[] | null}
   */
  choose(seed) {
    if (this.totalWeight <= 0) {
      return null;
    }
    let pick = (seed >>> 0) % this.totalWeight;
    for (const v of this.variants) {
      if (pick < v.weight) {
        return v.sprites;
      }
      pick -= v.weight;
    }
    return null;
  }

  get empty() {
    return this.totalWeight <= 0;
  }
}

/** BN multitile_keys. The background of these parts never turns. */
const MULTITILE_KEYS = new Set(['center', 'corner', 'edge', 't_connection', 'end_piece',
  'unconnected', 'open', 'broken']);

/**
 * Iteratively parses a tile entry and its additional_tiles with strict depth and node caps.
 * @param {Record<string, any>} rootTile
 * @param {number} start the sprite that its record counts from
 */
function parseArt(rootTile, start) {
  /**
   * @typedef {{
   *   fg: Sprites,
   *   bg: Sprites,
   *   rotates: boolean,
   *   subtile?: boolean,
   *   animated?: boolean,
   *   seeThrough?: boolean,
   *   connections: Map<string, ArtEntry>,
   * }} ArtEntry
   */
  /** @type {ArtEntry} */
  const root = {
    fg: Sprites.read(rootTile.fg, start),
    bg: Sprites.read(rootTile.bg, start),
    // BN tileset_loader::load_tilejson_from_file: a multitile turns by default.
    rotates: typeof rootTile.rotates === 'boolean' ? rootTile.rotates : rootTile.multitile === true,
    animated: rootTile.animated === true,
    seeThrough: rootTile.has_om_transparency === true,
    connections: new Map(),
  };
  /** @type {Array<{ src: Record<string, any>, dst: ArtEntry, depth: number }>} */
  const stack = [{ src: rootTile, dst: root, depth: 0 }];
  let nodes = 1;
  while (stack.length > 0) {
    const { src, dst, depth } = /** @type {{ src: Record<string, any>, dst: ArtEntry, depth: number }} */ (
      stack.pop()
    );
    if (!Array.isArray(src.additional_tiles)) {
      continue;
    }
    for (const sub of src.additional_tiles) {
      if (!sub || typeof sub !== 'object' || typeof sub.id !== 'string') {
        continue;
      }
      const nextDepth = depth + 1;
      if (nextDepth > MAX_ART_DEPTH) {
        throw new Error('additional_tiles nesting too deep');
      }
      nodes += 1;
      if (nodes > MAX_ART_NODES) {
        throw new Error('additional_tiles node limit exceeded');
      }
      /** @type {ArtEntry} */
      const child = {
        fg: Sprites.read(sub.fg, start),
        bg: Sprites.read(sub.bg, start),
        rotates: true,
        subtile: MULTITILE_KEYS.has(sub.id),
        animated: sub.animated === true,
        connections: new Map(),
      };
      dst.connections.set(sub.id, child);
      if (Array.isArray(sub.additional_tiles) && sub.additional_tiles.length > 0) {
        stack.push({ src: sub, dst: child, depth: nextDepth });
      }
    }
  }
  return root;
}

/**
 * @typedef {{
 *   file: string,
 *   width: number,
 *   height: number,
 *   spriteWidth: number,
 *   spriteHeight: number,
 *   offsetX: number,
 *   offsetY: number,
 *   columns: number,
 *   rows: number,
 *   first: number,
 *   end: number,
 *   transparency: { R: number, G: number, B: number } | null,
 *   image: any,
 * }} AtlasSheet
 */

/**
 * Parses a BN tile_config.json together with known sheet pixel dimensions.
 * Pure function so Node tests can validate real packs without DOM APIs.
 *
 * @param {any} json parsed tile_config.json
 * @param {(file: string, page: any) => { width: number, height: number, image?: any }} getSheetInfo
 * @param {string} [tilesetName=DEFAULT_TILESET]
 * @param {any[]} [extra=[]] BN `mod_tileset` records. Each one counts its
 *   sprites from zero, and its tiles replace those that came before.
 */
export function parseTileConfig(json, getSheetInfo, tilesetName = DEFAULT_TILESET, extra = []) {
  if (!json || typeof json !== 'object') {
    throw new Error('invalid tile_config.json');
  }
  const info = Array.isArray(json.tile_info) ? json.tile_info[0] : null;
  if (!info || typeof info !== 'object') {
    throw new Error('missing tile_info');
  }
  const baseWidth = parseDimension(info.width, 0);
  const baseHeight = parseDimension(info.height, 0);
  const pixelScale = Number.isFinite(info.pixelscale) && info.pixelscale > 0 ? info.pixelscale : 1;
  const projection = info.iso === true ? 'isometric' : 'square';

  const pages = Object.hasOwn(json, 'tiles-new') ? json['tiles-new'] : null;
  if (!Array.isArray(pages) || pages.length === 0) {
    throw new Error('missing sprite sheets');
  }
  const planned = [pages, ...extra.map(sheetsOf)]
    .flatMap((list, record) => list.map((page) => ({ page, record })));
  if (planned.length > MAX_ATLAS_SHEETS) {
    throw new Error('too many sprite sheets');
  }

  /** @type {AtlasSheet[]} */
  const sheets = [];
  /** @type {Map<string, number>} */
  const index = new Map();
  /** @type {ReturnType<typeof parseArt>[]} */
  const art = [];

  let first = 0;
  let margin = 0;
  let totalPixels = 0;
  /** @type {number | null} */
  let asciiOffset = null;
  /** @type {Map<string, number>} */
  const asciiColors = new Map();
  /** @type {number | null} */
  let unknownIndex = null;

  let start = 0;
  let last = 0;
  for (const { page, record } of planned) {
    if (record !== last) start = first;
    last = record;
    if (!page || typeof page !== 'object') {
      throw new Error('invalid sheet entry');
    }
    const file = validateSheetFile(page.file);
    const spriteWidth = parseDimension(page.sprite_width, baseWidth);
    const spriteHeight = parseDimension(page.sprite_height, baseHeight);
    const offsetX = parseOffset(page.sprite_offset_x);
    const offsetY = parseOffset(page.sprite_offset_y);
    const transparency = Object.hasOwn(page, 'transparency')
      ? parseTransparency(page.transparency, file)
      : null;

    const sheetInfo = getSheetInfo(file, page);
    const dims = validateSheetDimensions(
      sheetInfo?.width,
      sheetInfo?.height,
      file,
      transparency ? MAX_COLORKEY_DIMENSION : MAX_SHEET_DIMENSION,
      transparency ? MAX_COLORKEY_PIXELS : MAX_SHEET_PIXELS,
    );
    totalPixels += dims.pixels;
    if (totalPixels > MAX_TOTAL_ATLAS_PIXELS) {
      throw new Error(`atlas pixel budget exceeded at ${file}`);
    }
    const columns = Math.floor(dims.width / spriteWidth);
    const rows = Math.floor(dims.height / spriteHeight);
    if (columns <= 0 || rows <= 0) {
      throw new Error(`empty sprite sheet: ${file}`);
    }
    const count = columns * rows;
    const end = first + count;
    if (!Number.isSafeInteger(end)) {
      throw new Error('atlas index overflow');
    }

    if (Array.isArray(page.ascii)) {
      for (const row of page.ascii) {
        if (!row || typeof row.color !== 'string') {
          continue;
        }
        const offset = row.offset;
        if (Number.isInteger(offset) && offset >= 0 && offset + 256 <= count) {
          const isBold = row.bold === true;
          const colorKey = `${row.color}:${isBold ? 'bold' : 'normal'}`;
          asciiColors.set(colorKey, first + offset);
          if (row.color === 'WHITE' && isBold) {
            asciiOffset = first + offset;
          }
        }
      }
    }

    // Track overhang margin in base tile widths/heights (matches atlas.rs), clamped safely.
    for (const [offset, size, base] of [
      [offsetX, spriteWidth, baseWidth],
      [offsetY, spriteHeight, baseHeight],
    ]) {
      const before = Math.max(0, -offset);
      const after = Math.max(0, offset + size - base);
      const tiles = Math.ceil(Math.max(before, after) / base);
      margin = Math.min(MAX_MARGIN_TILES, Math.max(margin, tiles));
    }

    sheets.push({
      file,
      width: dims.width,
      height: dims.height,
      spriteWidth,
      spriteHeight,
      offsetX,
      offsetY,
      columns,
      rows,
      first,
      end,
      transparency,
      image: sheetInfo.image ?? null,
    });
    first = end;

    if (Array.isArray(page.tiles)) {
      for (const tile of page.tiles) {
        if (!tile || typeof tile !== 'object') {
          continue;
        }
        const artIndex = art.length;
        const ids = Array.isArray(tile.id) ? tile.id : [tile.id];
        for (const id of ids) {
          // BN tileset::create_tile_type: the last entry of an id wins.
          if (typeof id === 'string' && id.length > 0) {
            index.set(id, artIndex);
          }
        }
        const parsed = parseArt(tile, start);
        if (unknownIndex === null && ids.includes('unknown')) {
          const fg = parsed.fg.pick(0, 0);
          if (fg !== null) {
            unknownIndex = fg;
          }
        }
        art.push(parsed);
      }
    }
  }

  if (index.size === 0) {
    throw new Error('empty tileset');
  }

  return new TileAtlas({
    name: tilesetName,
    sheets,
    index,
    art,
    baseWidth,
    baseHeight,
    pixelScale,
    projection,
    margin,
    asciiOffset,
    asciiColors,
    unknownIndex,
    totalSprites: first,
    ...parseTints([json, ...extra]),
  });
}

/** @param {any} record @returns {any[]} */
function sheetsOf(record) {
  return Array.isArray(record?.['tiles-new']) ? record['tiles-new'] : [];
}

/**
 * BN `tints` color the overlay of a mutation. With `tint_pairs` the overlay
 * of one type takes the color of a mutation of another type.
 * @param {any[]} records
 */
function parseTints(records) {
  /** @type {Map<string, Tint>} */
  const tints = new Map();
  /** @type {Map<string, string>} */
  const tintPairs = new Map();
  for (const record of records) {
    for (const row of Array.isArray(record.tints) ? record.tints : []) {
      const rgb = typeof row?.fg === 'string' ? /^#([0-9a-f]{6})$/i.exec(row.fg) : null;
      if (typeof row?.id !== 'string' || !rgb || !Object.hasOwn(BLENDS, row.blend_mode)) continue;
      const value = Number.parseInt(rgb[1], 16);
      tints.set(row.id, {
        key: `${row.blend_mode}${rgb[1]}`,
        rgb: [value >> 16, (value >> 8) & 255, value & 255],
        blend: BLENDS[row.blend_mode],
      });
    }
    for (const row of Array.isArray(record.tint_pairs) ? record.tint_pairs : []) {
      if (typeof row?.source_type === 'string' && typeof row.target_type === 'string') {
        tintPairs.set(row.target_type, row.source_type);
      }
    }
  }
  return { tints, tintPairs };
}

/**
 * Applies a color key to an image using an offscreen canvas so transparent
 * background pixels (e.g. ASCIITileset black) become alpha = 0.
 * Validates transparency RGB and <= 8192x8192 canvas dimensions before RGBA allocation.
 * @param {HTMLImageElement | { naturalWidth?: number, naturalHeight?: number, width?: number, height?: number }} img
 * @param {unknown} key
 * @param {string} [file='sheet']
 * @returns {HTMLCanvasElement | HTMLImageElement | any}
 */
export function applyColorKey(img, key, file = 'sheet') {
  const validKey = parseTransparency(key, file);
  if (!validKey) {
    throw new Error(`invalid transparent color in ${file}`);
  }
  const width = img?.naturalWidth || img?.width;
  const height = img?.naturalHeight || img?.height;
  const dims = validateSheetDimensions(
    width,
    height,
    file,
    MAX_COLORKEY_DIMENSION,
    MAX_COLORKEY_PIXELS,
  );
  if (typeof document === 'undefined') {
    return img;
  }
  const canvas = document.createElement('canvas');
  canvas.width = dims.width;
  canvas.height = dims.height;
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    return img;
  }
  ctx.drawImage(/** @type {HTMLImageElement} */ (img), 0, 0);
  const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const data = imgData.data;
  const { R, G, B } = validKey;
  for (let i = 0; i < data.length; i += 4) {
    if (data[i] === R && data[i + 1] === G && data[i + 2] === B) {
      data[i + 3] = 0;
    }
  }
  ctx.putImageData(imgData, 0, 0);
  return canvas;
}

/**
 * The tiles that BN adds to a pack from `data/json/external_tileset`. A server
 * without them leaves the pack as it is. `world` is the query that names the
 * mods of the game.
 * @param {string} prefix
 * @param {AbortSignal | undefined} signal
 * @param {string} world
 * @returns {Promise<any[]>}
 */
async function loadExtra(prefix, signal, world) {
  try {
    const res = await fetch(`${prefix}/mod_tilesets.json${world}`, signal ? { signal } : undefined);
    const records = res.ok ? await res.json() : [];
    if (!Array.isArray(records)) return [];
    for (const page of records.flatMap(sheetsOf)) validateSheetFile(page?.file);
    return records;
  } catch (error) {
    if (signal?.aborted) throw error;
    return [];
  }
}

/** The version of a picture in its address. */
const VERSION_RE = /^[0-9a-f]{1,64}$/;

/**
 * The width and height of each sheet of the pack. With them the game starts
 * before the pictures arrive. A server without them makes it wait for all.
 * The version of the PNG follows, and that of its WebP if there is one.
 * @param {string} prefix
 * @param {AbortSignal | undefined} signal
 * @param {string} world
 * @returns {Promise<Map<string, { width: number, height: number, png?: string, webp?: string }>>}
 */
async function loadSizes(prefix, signal, world) {
  try {
    const res = await fetch(`${prefix}/sheet_sizes.json${world}`, signal ? { signal } : undefined);
    const sizes = res.ok ? await res.json() : null;
    return new Map(Object.entries(sizes ?? {})
      .filter(([, row]) => Array.isArray(row) && row.length >= 2)
      .map(([file, [width, height, ...versions]]) => {
        const [png, webp] = versions.map((it) => (VERSION_RE.test(it) ? String(it) : undefined));
        return [file, { width, height, png, webp }];
      }));
  } catch (error) {
    if (signal?.aborted) throw error;
    return new Map();
  }
}

/**
 * The address of a picture. With its version a cache may keep it for good. The
 * first attempt takes the small WebP. The next ones take the PNG under a name
 * of their own, past a broken answer in a cache.
 * @param {string} prefix
 * @param {string} file
 * @param {{ png?: string, webp?: string }} [versions]
 * @param {number} [attempt=0]
 */
export function pictureUrl(prefix, file, { png, webp } = {}, attempt = 0) {
  const small = webp && !attempt;
  const name = small ? file.replace(/\.png$/i, '.webp') : file;
  const version = small ? webp : png;
  const query = [version && `v=${version}`, attempt && `r=${attempt}`].filter(Boolean).join('&');
  return `${prefix}/${name.split('/').map(encodeURIComponent).join('/')}${query && `?${query}`}`;
}

/** The waits in milliseconds before a picture that failed is asked for again. */
const RETRY_MS = Object.freeze([500, 2000]);
/** Pictures that load at once while nobody waits for them. */
const SPARE_LANES = 2;

/**
 * Runs at most `count` works at once and the others in the order they came. A
 * tunnel in front of the server resets some of many large answers.
 * @param {number} count
 * @returns {<T>(work: () => Promise<T>) => Promise<T>}
 */
function lanes(count) {
  let free = count;
  /** @type {Array<(value?: any) => void>} */
  const queue = [];
  return async (work) => {
    if (free > 0) free -= 1;
    else await new Promise((resolve) => queue.push(resolve));
    try {
      return await work();
    } finally {
      const next = queue.shift();
      if (next) next();
      else free += 1;
    }
  };
}

/**
 * Brings a picture, and again after each of the waits while it fails.
 * @param {(file: string, attempt: number) => Promise<any>} bring
 * @param {string} file
 * @param {readonly number[]} waits
 * @param {AbortSignal} [signal]
 */
async function persist(bring, file, waits, signal) {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await bring(file, attempt);
    } catch (error) {
      if (signal?.aborted || attempt >= waits.length) throw error;
      await new Promise((resolve) => setTimeout(resolve, waits[attempt]));
      if (signal?.aborted) throw makeAbortError();
    }
  }
}

/**
 * The pictures of a pack that arrive while the game runs. What a frame needs
 * comes at once, and the others follow a few at a time.
 */
export class Pictures {
  /**
   * @param {AtlasSheet[]} sheets
   * @param {(file: string) => Promise<any>} bring Tries again by itself.
   * @param {(needed: boolean, error?: Error) => void} [arrived]
   * @param {AbortSignal} [signal]
   */
  constructor(sheets, bring, arrived = () => {}, signal = undefined) {
    this.sheets = sheets;
    this.bring = bring;
    this.arrived = arrived;
    this.signal = signal;
    /** Files without a picture yet, the smallest first. */
    this.left = new Set(sheets.filter((sheet) => !sheet.image)
      .sort((a, b) => a.width * a.height - b.width * b.height)
      .map((sheet) => sheet.file));
    /** @type {Set<string>} */
    this.asked = new Set();
    /** Files that a drawing had to do without. @type {Set<string>} */
    this.needed = new Set();
    /** @type {Set<string>} */
    this.lost = new Set();
  }

  /** Whether the picture of this sheet is still to come. A drawing asks. */
  awaits(sheet) {
    if (!this.left.has(sheet.file)) return false;
    this.needed.add(sheet.file);
    this.ask(sheet.file);
    return true;
  }

  /** Whether a drawing still lacks a picture. */
  get waits() {
    return [...this.needed].some((file) => this.left.has(file));
  }

  /** How many pictures the drawings had to wait for. */
  get wanted() {
    return this.needed.size;
  }

  /** How many of these are here. */
  get here() {
    return [...this.needed].filter((file) => !this.left.has(file)).length;
  }

  /** Loads the pictures that nobody asked for yet. */
  rest() {
    for (let lane = 0; lane < SPARE_LANES; lane += 1) this.follow();
  }

  /** @returns {Promise<void>} */
  async follow() {
    for (const file of this.left) {
      if (!this.asked.has(file)) await this.ask(file);
      if (this.signal?.aborted) return;
    }
  }

  /** @param {string} file */
  async ask(file) {
    if (this.asked.has(file)) return;
    this.asked.add(file);
    let error;
    try {
      const image = await this.bring(file);
      for (const sheet of this.sheets) if (sheet.file === file) sheet.image = image;
    } catch (reason) {
      error = reason;
    }
    if (this.signal?.aborted) return;
    this.left.delete(file);
    if (error) this.lost.add(file);
    this.arrived(this.needed.has(file), error);
  }
}

/**
 * Loads a single HTMLImageElement from URL with AbortSignal cancellation.
 * @param {string} url
 * @param {AbortSignal} [signal]
 * @returns {Promise<HTMLImageElement>}
 */
function loadImage(url, signal) {
  if (signal?.aborted) {
    return Promise.reject(makeAbortError());
  }
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.decoding = 'async';
    const cleanup = () => {
      img.onload = null;
      img.onerror = null;
      if (signal) {
        signal.removeEventListener('abort', onAbort);
      }
    };
    const onAbort = () => {
      cleanup();
      img.src = '';
      reject(makeAbortError());
    };
    img.onload = () => {
      cleanup();
      resolve(img);
    };
    img.onerror = () => {
      cleanup();
      reject(new Error(`failed to load image: ${url}`));
    };
    if (signal) {
      signal.addEventListener('abort', onAbort, { once: true });
    }
    img.src = url;
  });
}

/**
 * Multi-sheet sprite atlas with deterministic lookup and Canvas2D drawing.
 */
export class TileAtlas {
  /**
   * @param {{
   *   name: string,
   *   sheets: AtlasSheet[],
   *   index: Map<string, number>,
   *   art: ReturnType<typeof parseArt>[],
   *   baseWidth: number,
   *   baseHeight: number,
   *   pixelScale?: number,
   *   projection: 'square' | 'isometric',
   *   margin: number,
   *   asciiOffset: number | null,
   *   asciiColors?: Map<string, number>,
   *   unknownIndex?: number | null,
   *   totalSprites: number,
   *   tints?: Map<string, Tint>,
   *   tintPairs?: Map<string, string>,
   * }} data
   */
  constructor(data) {
    this.name = data.name;
    this.sheets = data.sheets;
    this.index = data.index;
    /** The entry of every id in the current season. */
    this.lookup = data.index;
    this.season = '';
    this.art = data.art;
    this.baseWidth = data.baseWidth;
    this.baseHeight = data.baseHeight;
    this.pixelScale = data.pixelScale ?? 1;
    this.projection = data.projection;
    this.marginTiles = Math.max(
      0,
      Math.min(MAX_MARGIN_TILES, Number.isFinite(data.margin) ? Math.trunc(data.margin) : 0),
    );
    this.asciiOffset = data.asciiOffset;
    this.asciiColors = data.asciiColors instanceof Map ? data.asciiColors : new Map();
    this.unknownIndex = Number.isInteger(data.unknownIndex) ? data.unknownIndex : null;
    this.totalSprites = data.totalSprites;
    this.tints = data.tints ?? new Map();
    this.tintPairs = data.tintPairs ?? new Map();
    /** The color over the front of every tile drawn from now on. */
    this.tint = /** @type {Tint | null} */ (null);
    /** The look of every sprite drawn from now on, a key of PIXEL_FILTERS. */
    this.filter = '';
    /** Whether creatures drawn from now on look to the left. */
    this.mirrored = false;
    /** The picture of animated tiles, 60 for each second. Null stops them. */
    this.frame = /** @type {number | null} */ (0);
    /** Whether an animated tile was drawn since this was last cleared. */
    this.moving = false;
    /** The pictures still to come. @type {Pictures | null} */
    this.pictures = null;
    /** Whether a drawing missed a picture since this was last cleared. */
    this.incomplete = false;
    /** The strength of the haze over the sprites of a lower floor, 0 to 1. */
    this.haze = 0;
    /** @type {Map<string, { image: any, x: number, y: number, w: number, h: number } | null>} */
    this.altered = new Map();
    /** @type {Array<{ canvas: any, ctx: any, x: number, y: number, row: number }>} */
    this.pages = [];
    /** @type {any} */
    this.workbench = null;
  }

  /**
   * BN tileset::find_tile_type_by_season: a tile with the name of the season
   * goes before the plain one, also for an id with nothing but such tiles.
   * @param {string} season spring, summer, autumn or winter
   */
  setSeason(season) {
    if (season === this.season) return;
    this.season = season;
    this.lookup = this.index;
    if (!season) return;
    const suffix = `_season_${season}`;
    this.lookup = new Map(this.index);
    for (const [id, art] of this.index) {
      if (id.endsWith(suffix)) this.lookup.set(id.slice(0, -suffix.length), art);
    }
  }

  /**
   * A sprite in the colors of `filter`, turned or mirrored. Each one is made
   * once, so that a frame of remembered squares only copies pictures.
   * @param {number} spriteIndex
   * @param {NonNullable<ReturnType<TileAtlas['source']>>} src
   * @param {string} filter
   * @param {number} turn
   * @param {Tint | null} [tint=null]
   */
  alter(spriteIndex, src, filter, turn, tint = null) {
    const key = `${filter}:${turn}:${spriteIndex}${tint ? `:${tint.key}` : ''}`;
    const known = this.altered.get(key);
    if (known !== undefined) return known;
    if (typeof document === 'undefined') return null;
    const { sheet, sx, sy, sw, sh } = src;
    const across = turn === 1 || turn === 3;
    const w = across ? sh : sw;
    const h = across ? sw : sh;
    const bench = (this.workbench ??= document.createElement('canvas')
      .getContext('2d', { willReadFrequently: true }));
    if (!bench) return null;
    if (bench.canvas.width !== w || bench.canvas.height !== h) {
      bench.canvas.width = w;
      bench.canvas.height = h;
    }
    bench.setTransform(1, 0, 0, 1, 0, 0);
    bench.clearRect(0, 0, w, h);
    if (turn === 1) bench.setTransform(0, -1, 1, 0, 0, h);
    else if (turn === 2) bench.setTransform(-1, 0, 0, -1, w, h);
    else if (turn === 3) bench.setTransform(0, 1, -1, 0, w, 0);
    else if (turn === MIRRORED) bench.setTransform(-1, 0, 0, 1, w, 0);
    bench.drawImage(sheet.image, sx, sy, sw, sh, 0, 0, sw, sh);
    const pixels = bench.getImageData(0, 0, w, h);
    const paint = PIXEL_FILTERS[filter];
    if (paint || tint) {
      const { data } = pixels;
      for (let i = 0; i < data.length; i += 4) {
        if (data[i + 3] === 0) continue;
        if (tint) {
          for (let c = 0; c < 3; c += 1) data[i + c] = tint.blend(data[i + c], tint.rgb[c]);
        }
        if (!paint) continue;
        [data[i], data[i + 1], data[i + 2]] = paint(data[i], data[i + 1], data[i + 2]);
      }
    }
    const slot = this.slot(w, h);
    if (!slot) return null;
    slot.page.ctx.putImageData(pixels, slot.x, slot.y);
    const made = { image: slot.page.canvas, x: slot.x, y: slot.y, w, h };
    this.altered.set(key, made);
    return made;
  }

  /** Room for one more altered sprite, in rows. Full pages start over. */
  slot(w, h) {
    let page = this.pages.at(-1);
    if (page && page.x + w > page.canvas.width) {
      page.x = 0;
      page.y += page.row;
      page.row = 0;
    }
    if (!page || page.x + w > page.canvas.width || page.y + h > page.canvas.height) {
      if (this.pages.length >= MAX_CACHE_PAGES) {
        this.pages.length = 0;
        this.altered.clear();
      }
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(CACHE_PAGE, w);
      canvas.height = Math.max(CACHE_PAGE, h);
      const ctx = canvas.getContext('2d');
      if (!ctx) return null;
      page = { canvas, ctx, x: 0, y: 0, row: 0 };
      this.pages.push(page);
    }
    const at = { page, x: page.x, y: page.y };
    page.x += w;
    page.row = Math.max(page.row, h);
    return at;
  }

  /**
   * Loads a tileset from the server's /gfx/<name>/ static route. The pictures
   * come later, when a drawing needs them, see [`Pictures`].
   * @param {string} [tilesetName=DEFAULT_TILESET]
   * @param {{ baseUrl?: string, signal?: AbortSignal, onPicture?: (needed: boolean, error?: Error) => void, retryDelaysMs?: readonly number[] }} [options={}]
   * @returns {Promise<TileAtlas>}
   */
  static async load(tilesetName = DEFAULT_TILESET, options = {}) {
    const signal = options.signal;
    if (signal?.aborted) {
      throw makeAbortError();
    }
    const baseUrl = options.baseUrl ?? '/gfx';
    const safeName = TILESETS.includes(tilesetName) ? tilesetName : DEFAULT_TILESET;
    const prefix = `${baseUrl}/${encodeURIComponent(safeName)}`;
    const world = options.mods?.length ? `?mods=${options.mods.map(encodeURIComponent).join(',')}` : '';
    const [res, extra, sizes] = await Promise.all([
      fetch(`${prefix}/tile_config.json`, signal ? { signal } : undefined),
      loadExtra(prefix, signal, world),
      loadSizes(prefix, signal, world),
    ]);
    if (!res.ok) {
      throw new Error(`failed to load ${safeName}/tile_config.json (${res.status})`);
    }
    const json = await res.json();
    if (signal?.aborted) {
      throw makeAbortError();
    }
    const pages = json && typeof json === 'object' && Object.hasOwn(json, 'tiles-new') ? json['tiles-new'] : null;
    if (!Array.isArray(pages) || pages.length === 0) {
      throw new Error('missing sprite sheets');
    }
    if (pages.length > MAX_ATLAS_SHEETS) {
      throw new Error('too many sprite sheets');
    }

    if (pages.length + extra.flatMap(sheetsOf).length > MAX_ATLAS_SHEETS) extra.length = 0;
    // Pre-validate every sheet path and transparency key before starting image loads.
    const sheets = new Map([...pages, ...extra.flatMap(sheetsOf)].map((page) => [page?.file, page]));
    const planned = [...sheets.values()].map((page) => {
      if (!page || typeof page !== 'object') {
        throw new Error('invalid sheet entry');
      }
      const file = validateSheetFile(page.file);
      const transparency = Object.hasOwn(page, 'transparency')
        ? parseTransparency(page.transparency, file)
        : null;
      return { file, transparency };
    });

    const keys = new Map(planned.map(({ file, transparency }) => [file, transparency]));
    /** @type {Map<string, { width: number, height: number, image: any }>} */
    const images = new Map([...sizes].map(([file, size]) => [file, { ...size, image: null }]));
    const lane = lanes(MAX_CONCURRENT_SHEET_LOADS);
    /**
     * @param {string} file
     * @param {number} attempt
     */
    const once = (file, attempt) => lane(async () => {
      if (signal?.aborted) {
        throw makeAbortError();
      }
      const transparency = keys.get(file) ?? null;
      const img = await loadImage(pictureUrl(prefix, file, sizes.get(file), attempt), signal);
      if (signal?.aborted) {
        throw makeAbortError();
      }
      const dims = validateSheetDimensions(
        img.naturalWidth || img.width,
        img.naturalHeight || img.height,
        file,
        transparency ? MAX_COLORKEY_DIMENSION : MAX_SHEET_DIMENSION,
        transparency ? MAX_COLORKEY_PIXELS : MAX_SHEET_PIXELS,
      );
      const size = sizes.get(file);
      if (size && (size.width !== dims.width || size.height !== dims.height)) {
        throw new Error(`${file} has changed`);
      }
      return { ...dims, image: transparency ? applyColorKey(img, transparency, file) : img };
    });
    /** @param {string} file */
    const bring = (file) => persist(once, file, options.retryDelaysMs ?? RETRY_MS, signal);
    await Promise.all(planned.filter(({ file }) => !sizes.has(file))
      .map(async ({ file }) => images.set(file, await bring(file))));
    if (signal?.aborted) {
      throw makeAbortError();
    }
    let totalPixels = 0;
    for (const { file } of planned) {
      const { width, height } = images.get(file);
      totalPixels += width * height;
      if (totalPixels > MAX_TOTAL_ATLAS_PIXELS) {
        throw new Error(`atlas pixel budget exceeded at ${file}`);
      }
    }

    const atlas = parseTileConfig(
      json,
      (file) => {
        const entry = images.get(file);
        if (!entry) {
          throw new Error(`missing loaded sheet: ${file}`);
        }
        return entry;
      },
      safeName,
      extra,
    );
    atlas.pictures = new Pictures(atlas.sheets, async (file) => (await bring(file)).image,
      options.onPicture, signal);
    return atlas;
  }

  /**
   * BN `get_mutation_color`: the color of a mutation with these types and
   * flags on somebody who has all of `others`.
   * @param {string} id
   * @param {string[]} kinds
   * @param {Array<{ id: string, kinds: string[] }>} others
   * @returns {Tint | null}
   */
  tintOf(id, kinds, others) {
    for (const kind of kinds) {
      const source = this.tintPairs.get(kind);
      const from = source && others.find((other) => other.kinds.includes(source) && this.tints.has(other.id));
      if (from) return this.tints.get(from.id) ?? null;
    }
    return this.tints.get(id) ?? null;
  }

  /**
   * Pixel overhang margin matching graphics/atlas.rs margin(width).
   * @param {number} tileWidth
   * @returns {number}
   */
  margin(tileWidth) {
    return (this.marginTiles + (this.projection === 'isometric' ? 1 : 0)) * tileWidth;
  }

  /**
   * Returns true if the given id exists in the atlas.
   * @param {string} id
   * @returns {boolean}
   */
  has(id) {
    return typeof id === 'string' && this.lookup.has(id);
  }

  /**
   * An overmap roof or open air whose sprite shows the floor below it.
   * @param {string} id
   * @returns {boolean}
   */
  seeThrough(id) {
    const idx = this.lookup.get(id);
    return idx !== undefined && this.art[idx].seeThrough === true;
  }

  /**
   * Returns true if the given id has autotiling additional_tiles.
   * @param {string} id
   * @returns {boolean}
   */
  connected(id) {
    if (typeof id !== 'string') {
      return false;
    }
    const idx = this.lookup.get(id);
    if (idx === undefined) {
      return false;
    }
    return this.art[idx].connections.size > 0;
  }

  /**
   * Finds the owning sheet and source rectangle for a global sprite index.
   * Uses binary search because sheets are strictly ordered and contiguous.
   * @param {number} spriteIndex
   */
  source(spriteIndex) {
    if (!Number.isInteger(spriteIndex) || spriteIndex < 0 || spriteIndex >= this.totalSprites) {
      return null;
    }
    let lo = 0;
    let hi = this.sheets.length - 1;
    let sheet = null;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const candidate = this.sheets[mid];
      if (spriteIndex < candidate.first) {
        hi = mid - 1;
      } else if (spriteIndex >= candidate.end) {
        lo = mid + 1;
      } else {
        sheet = candidate;
        break;
      }
    }
    if (!sheet) {
      return null;
    }
    const local = spriteIndex - sheet.first;
    const col = local % sheet.columns;
    const row = Math.floor(local / sheet.columns);
    return {
      sheet,
      sx: col * sheet.spriteWidth,
      sy: row * sheet.spriteHeight,
      sw: sheet.spriteWidth,
      sh: sheet.spriteHeight,
      offsetX: sheet.offsetX,
      offsetY: sheet.offsetY,
    };
  }

  /**
   * Resolves a tile id with an explicit additional_tiles name and rotation.
   * @param {string} id
   * @param {number} [seed=0]
   * @param {string} [connectionName='']
   * @param {number} [rotation=0]
   */
  resolveOriented(id, seed = 0, connectionName = '', rotation = 0) {
    if (typeof id !== 'string') {
      return null;
    }
    const idx = this.lookup.get(id);
    if (idx === undefined) {
      return null;
    }
    const base = this.art[idx];
    const sub =
      typeof connectionName === 'string' && connectionName
        ? base.connections.get(connectionName)
        : undefined;
    const chosen = sub ?? base;
    // BN idle_animation_manager: the weight of a picture is the number of
    // frames it stays, and the seed keeps equal tiles out of step.
    const { fg, bg } = chosen;
    if (chosen.animated && Math.max(fg.variants.length, bg.variants.length) > 1) {
      const loop = fg.totalWeight === 1 ? bg.totalWeight : fg.totalWeight;
      seed = this.frame === null || loop < 1 ? 0 : (this.frame + (seed >>> 0)) % loop;
      this.moving ||= this.frame !== null;
    }
    // BN cata_tiles::draw_from_id_string and draw_sprite_at.
    const turn = chosen.rotates ? rotation : 0;
    return {
      bg: bg.pick(seed, rotation),
      fg: fg.pick(seed, rotation),
      bgTurn: chosen.subtile ? 0 : bg.turn(seed, turn),
      fgTurn: fg.turn(seed, turn),
      artName: sub ? connectionName : 'base',
      rotation,
      rotates: base.rotates,
    };
  }

  /**
   * Resolves a tile id using a 4-bit N/E/S/W autotiling link mask.
   * @param {string} id
   * @param {number} [seed=0]
   * @param {number} [mask=0]
   */
  resolve(id, seed = 0, mask = 0) {
    const [name, rotation] = connection(mask);
    return this.resolveOriented(id, seed, name, rotation);
  }

  /**
   * Returns true when a sprite index refers to the tileset's placeholder "unknown" tile.
   * @param {number | null | undefined} spriteIndex
   * @returns {boolean}
   */
  isUnknownSprite(spriteIndex) {
    return this.unknownIndex !== null && spriteIndex === this.unknownIndex;
  }

  /**
   * Resolves a printable ASCII character to a color/bold fallback.png sprite index.
   * Falls back to bold/normal WHITE when the requested color block is absent.
   * @param {string} ch
   * @param {string} [color='WHITE']
   * @param {boolean} [bold=true]
   * @returns {number | null}
   */
  glyphIndexColor(ch, color = 'WHITE', bold = true) {
    if (typeof ch !== 'string' || ch.length !== 1) {
      return null;
    }
    const code = ch.charCodeAt(0);
    if (code < 0x21 || code > 0x7e) {
      return null;
    }
    const base =
      this.asciiColors.get(`${color}:${bold ? 'bold' : 'normal'}`) ??
      this.asciiColors.get(`${color}:${bold ? 'normal' : 'bold'}`) ??
      this.asciiColors.get(`${color}:normal`) ??
      this.asciiOffset;
    if (base === null || base === undefined) {
      return null;
    }
    const idx = base + code;
    return idx < this.totalSprites ? idx : null;
  }

  /**
   * Resolves a printable ASCII character to its fallback.png sprite index.
   * @param {string} ch
   * @returns {number | null}
   */
  glyphIndex(ch) {
    if (this.asciiOffset === null || typeof ch !== 'string' || ch.length !== 1) {
      return null;
    }
    const code = ch.charCodeAt(0);
    if (code < 0x21 || code > 0x7e) {
      return null;
    }
    const idx = this.asciiOffset + code;
    return idx < this.totalSprites ? idx : null;
  }

  /**
   * Draws a single global sprite index into dst, preserving sheet offsets
   * and isometric footprints (matches graphics/atlas.rs sprite()).
   * @param {CanvasRenderingContext2D} ctx
   * @param {number} spriteIndex
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {number} [turn=0] quarter turns to the left, or MIRRORED
   * @returns {boolean}
   */
  drawSprite(ctx, spriteIndex, dst, turn = 0, tint = null) {
    const src = this.source(spriteIndex);
    if (!src) return false;
    if (!src.sheet.image) {
      // Nothing else may take the place of a picture that is on its way.
      if (!this.pictures?.awaits(src.sheet)) return false;
      this.incomplete = true;
      return true;
    }
    const { sheet, sx, sy, sw, sh, offsetX, offsetY } = src;
    const iso = this.projection === 'isometric' && dst.h === Math.trunc(dst.w / 2);
    const height = iso ? dst.spriteHeight ?? Math.trunc((dst.w * this.baseHeight) / this.baseWidth) : dst.h;
    const dx = dst.x + Math.trunc((offsetX * dst.w) / this.baseWidth);
    const dy = dst.y + dst.h - height + Math.trunc((offsetY * height) / this.baseHeight);
    const dw = Math.trunc((sw * dst.w) / this.baseWidth);
    const dh = Math.trunc((sh * height) / this.baseHeight);
    // BN never turns the tiles of an isometric set.
    const turned = this.projection === 'isometric' && turn !== MIRRORED ? 0 : turn;
    const altered = this.filter || turned || tint
      ? this.alter(spriteIndex, src, this.filter, turned, tint)
      : null;
    const haze = this.haze > 0 ? this.alter(spriteIndex, src, 'veil', turned) : null;
    if (!altered && !haze) {
      ctx.drawImage(sheet.image, sx, sy, sw, sh, dx, dy, dw, dh);
      return true;
    }
    // SDL turns a sprite around the center of its place.
    const across = turned === 1 || turned === 3;
    const w = across ? dh : dw;
    const h = across ? dw : dh;
    const x = dx + Math.trunc((dw - w) / 2);
    const y = dy + Math.trunc((dh - h) / 2);
    if (altered) ctx.drawImage(altered.image, altered.x, altered.y, altered.w, altered.h, x, y, w, h);
    else ctx.drawImage(sheet.image, sx, sy, sw, sh, dx, dy, dw, dh);
    if (haze) {
      ctx.globalAlpha = this.haze;
      ctx.drawImage(haze.image, haze.x, haze.y, haze.w, haze.h, x, y, w, h);
      ctx.globalAlpha = 1;
    }
    return true;
  }

  /**
   * Draws a tile by id with a 4-bit autotile mask.
   * @param {CanvasRenderingContext2D} ctx
   * @param {string} id
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {number} [seed=0]
   * @param {number} [mask=0]
   * @returns {boolean}
   */
  draw(ctx, id, dst, seed = 0, mask = 0) {
    const [name, rotation] = connection(mask);
    return this.drawOriented(ctx, id, dst, seed, name, rotation);
  }

  /**
   * Draws a tile by id with explicit sub-art name and rotation.
   * @param {CanvasRenderingContext2D} ctx
   * @param {string} id
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {number} [seed=0]
   * @param {string} [connectionName='']
   * @param {number} [rotation=0]
   * @returns {boolean}
   */
  drawOriented(ctx, id, dst, seed = 0, connectionName = '', rotation = 0) {
    const resolved = this.resolveOriented(id, seed, connectionName, rotation);
    if (!resolved) {
      return false;
    }
    let rendered = false;
    if (resolved.bg !== null) {
      rendered = this.drawSprite(ctx, resolved.bg, dst, this.mirrored ? (resolved.rotates ? MIRRORED : 0) : resolved.bgTurn) || rendered;
    }
    if (resolved.fg !== null) {
      rendered = this.drawSprite(ctx, resolved.fg, dst, this.mirrored ? MIRRORED : resolved.fgTurn, this.tint) || rendered;
    }
    return rendered;
  }

  /**
   * Draws a printable ASCII fallback glyph from fallback.png using a semantic color block.
   * @param {CanvasRenderingContext2D} ctx
   * @param {string} ch
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @param {string} [color='WHITE']
   * @param {boolean} [bold=true]
   * @returns {boolean}
   */
  drawGlyphColor(ctx, ch, dst, color = 'WHITE', bold = true) {
    const idx = this.glyphIndexColor(ch, color, bold);
    if (idx === null) {
      return false;
    }
    return this.drawSprite(ctx, idx, dst);
  }

  /**
   * Draws a printable ASCII fallback glyph from fallback.png when present.
   * @param {CanvasRenderingContext2D} ctx
   * @param {string} ch
   * @param {{ x: number, y: number, w: number, h: number }} dst
   * @returns {boolean}
   */
  drawGlyph(ctx, ch, dst) {
    const idx = this.glyphIndex(ch);
    if (idx === null) {
      return false;
    }
    return this.drawSprite(ctx, idx, dst);
  }
}
