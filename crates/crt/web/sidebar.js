/**
 * Rules of the Bright Nights sidebar (`src/panels.cpp`, `src/output.cpp`,
 * `game::mon_info`, `src/pixel_minimap.cpp`) that do not depend on the page,
 * and the sidebar options window that BN opens with `}`.
 */

import { isKorean, packTileKey, SIDEBAR_STYLES } from './protocol.js?v=cg33';

const tr = (lang, ko, en) => (isKorean(lang) ? ko : en);

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

const COLOR_CLASS = Object.freeze(Object.assign(Object.create(null), {
  red: 'bn-fg-red', green: 'bn-fg-green', brown: 'bn-fg-brown', blue: 'bn-fg-blue',
  magenta: 'bn-fg-magenta', cyan: 'bn-fg-cyan', light_gray: 'bn-fg-gray', dark_gray: 'bn-fg-dgray',
  light_red: 'bn-fg-lred', light_green: 'bn-fg-lgreen', yellow: 'bn-fg-yellow',
  light_blue: 'bn-fg-lblue', pink: 'bn-fg-lmagenta', light_cyan: 'bn-fg-lcyan', white: 'bn-fg-white',
}));

/** Class for a BN color name from the server. Unknown names stay white. */
export function bnColorClass(name) {
  return COLOR_CLASS[name] ?? 'bn-fg-white';
}

const BAR_SEGMENTS = '▁▂▃▄▅▆▇█';
const BAR_COLORS = ['bn-fg-green', 'bn-fg-lgreen', 'bn-fg-yellow', 'bn-fg-lred', 'bn-fg-red'];
const BAR_WIDTH = 5;

/**
 * `get_hp_bar` with the default "bar" health style: full blocks, one partial
 * block, then white dots. Returns the pieces from left to right.
 * @returns {Array<{ text: string, cls: string }>}
 */
export function hpBar(value, max) {
  const cur = Number.isFinite(value) ? value : 0;
  if (cur <= 0 || !(max > 0)) return [{ text: '-'.repeat(BAR_WIDTH), cls: 'bn-fg-gray' }];
  const status = Math.min(1, cur / max);
  const cls = BAR_COLORS[Math.min(BAR_COLORS.length - 1, Math.trunc((1 - status) * BAR_COLORS.length))];
  const scaled = status * BAR_WIDTH;
  const full = Math.trunc(scaled);
  const partial = full < BAR_WIDTH ? BAR_SEGMENTS[Math.trunc((scaled - full) * BAR_SEGMENTS.length)] : '';
  const pieces = [{ text: '█'.repeat(full) + partial, cls }];
  const rest = BAR_WIDTH - full - partial.length;
  if (rest > 0) pieces.push({ text: '.'.repeat(rest), cls: 'bn-fg-white' });
  return pieces;
}

/** A broken limb shows how far it has mended instead of its health. */
export function mendingBar(value, max, splinted = false) {
  const mended = Math.max(0, Math.min(BAR_WIDTH, Math.trunc((100 * value) / Math.max(1, max) / 20)));
  return [{ text: '#'.repeat(mended) + '='.repeat(BAR_WIDTH - mended), cls: splinted ? 'bn-fg-blue' : 'bn-fg-dgray' }];
}

const FACINGS = ['north', 'north_east', 'east', 'south_east', 'south', 'south_west', 'west', 'north_west'];

/** `tileray::to_string_azimuth_from_north` for the eight headings here. */
export function azimuth(facing) {
  return Math.max(0, FACINGS.indexOf(facing)) * 45;
}

/** `convert_velocity`: a tile per turn is 1.78816 m/s, cut to whole km/h. */
export function vehicleSpeed(tiles) {
  return Math.trunc((Number.isFinite(tiles) ? tiles : 0) * 1.78816 * 3.6);
}

export function barNode(pieces) {
  const wrap = el('span', 'bn-bar');
  for (const { text, cls } of pieces) wrap.appendChild(el('span', cls, text));
  return wrap;
}

/** `limb_color`: wounds color the label, health does not. */
export function limbLabelClass(limb) {
  if (limb.bleeding) return limb.bitten ? 'bn-fg-magenta' : limb.infected ? 'bn-fg-yellow' : 'bn-fg-red';
  return limb.bitten ? 'bn-fg-blue' : limb.infected ? 'bn-fg-green' : 'bn-fg-gray';
}

/** `morale_emotion` with vertical faces. */
export function moodFace(morale) {
  const cls = morale >= 10 ? 'bn-fg-green' : morale <= -10 ? 'bn-fg-red' : 'bn-fg-white';
  const faces = [[100, '8D'], [50, ':D'], [10, ':)'], [-10, ':|'], [-50, '):'], [-100, 'D:']];
  return { face: faces.find(([from]) => morale >= from)?.[1] ?? 'D8', cls };
}

/** `focus_color`, which BN uses for both focus and speed. */
export function focusClass(value) {
  return value < 25 ? 'bn-fg-red' : value < 50 ? 'bn-fg-lred' : value < 75 ? 'bn-fg-yellow'
    : value < 100 ? 'bn-fg-gray' : value < 125 ? 'bn-fg-white' : 'bn-fg-green';
}

/** Color of a reserve: light blue from a half, yellow from a third. */
export function reserveClass({ value, max }) {
  return value >= max / 2 ? 'bn-fg-lblue' : value >= max / 3 ? 'bn-fg-yellow' : 'bn-fg-red';
}

/** `Creature::get_pain_description` with the colors of `Character`. */
export function painLabel(pain, lang) {
  const text = [
    [70, '극한의 고통', 'Severe pain'], [60, '극심한 고통', 'Intense pain'],
    [50, '심각한 고통', 'Unmanageable pain'], [40, '심한 고통', 'Distressing pain'],
    [30, '상당한 고통', 'Distracting pain'], [20, '중간 고통', 'Moderate pain'],
    [10, '약한 고통', 'Mild pain'], [0, '최저 고통', 'Minimal pain'],
  ].find(([above]) => pain > above);
  return {
    text: text ? tr(lang, text[1], text[2]) : '',
    cls: pain >= 60 ? 'bn-fg-red' : pain >= 40 ? 'bn-fg-lred' : 'bn-fg-yellow',
  };
}

const WEATHER_COLOR = Object.freeze(Object.assign(Object.create(null), {
  clear: 'cyan', sunny: 'yellow', cloudy: 'light_gray', light_drizzle: 'light_cyan', drizzle: 'cyan',
  rain: 'light_blue', heavy_rain: 'blue', thunder: 'dark_gray', lightning: 'yellow',
  acid_drizzle: 'light_green', acid_rain: 'green',
}));

export const weatherClass = id => bnColorClass(WEATHER_COLOR[id]);

/** `to_string_time_of_day` with BN's default twelve-hour clock. */
export function clockText({ hour, minute, second }, lang) {
  const pad = n => String(n).padStart(2, '0');
  const time = `${hour % 12 || 12}:${pad(minute)}:${pad(second)}`;
  return isKorean(lang) ? `${hour < 12 ? '오전' : '오후'} ${time}` : `${time} ${hour < 12 ? 'AM' : 'PM'}`;
}

/** `print_wv_vols` rounds the load up, never down. */
export function roundUp(value, places) {
  const scale = 10 ** places;
  return (Math.ceil(value * scale - 1e-6) / scale).toFixed(places);
}

// Index 8 is the survivor's own square, as in game::mon_info.
const HEADINGS = Object.freeze([
  ['n', '북쪽:', 'North:'], ['ne', '북동쪽:', 'NE:'], ['e', '동쪽:', 'East:'], ['se', '남동쪽:', 'SE:'],
  ['s', '남쪽:', 'South:'], ['sw', '남서쪽:', 'SW:'], ['w', '서쪽:', 'West:'], ['nw', '북서쪽:', 'NW:'],
]);

/** `direction_from`: a small sideways offset stays in the cardinal sector. */
export function headingIndex(dx, dy) {
  if (!dx && !dy) return 8;
  const x = Math.abs(dx);
  const y = Math.abs(dy);
  const cardinal = (x + y) ** 2 < 2 * Math.max(x, y) ** 2;
  const sx = cardinal && x < y ? 0 : Math.sign(dx);
  const sy = cardinal && y < x ? 0 : Math.sign(dy);
  return [[7, 0, 1], [6, 8, 2], [5, 4, 3]][sy + 1][sx + 1];
}

function creatureClass(ent) {
  if (ent.kind === 'npc') return ent.attitude === 'hostile' ? 'bn-fg-red' : ent.follower ? 'bn-fg-lgreen' : 'bn-fg-lmagenta';
  return ent.attitude === 'hostile' ? 'bn-fg-lred' : ent.attitude === 'friendly' ? 'bn-fg-lgreen' : 'bn-fg-yellow';
}

/**
 * Groups visible creatures the way `mon_info` prints them: one symbol for each
 * resident and for each kind of monster per heading, and one name per kind.
 */
export function compassData(nearby) {
  const sectors = Array.from({ length: 9 }, () => ({ symbols: [], kinds: new Set(), danger: false }));
  const kinds = new Map();
  for (const ent of nearby) {
    const sector = sectors[headingIndex(ent.dx ?? 0, ent.dy ?? 0)];
    const symbol = { glyph: ent.glyph ?? 'M', cls: creatureClass(ent) };
    if (ent.attitude === 'hostile') sector.danger = true;
    if (ent.kind === 'npc') {
      sector.symbols.push(symbol);
      continue;
    }
    if (!sector.kinds.has(ent.name)) {
      sector.kinds.add(ent.name);
      sector.symbols.push(symbol);
    }
    const kind = kinds.get(ent.name);
    if (kind) kind.count += 1;
    else kinds.set(ent.name, { ...symbol, name: ent.name ?? '', count: 1, danger: bnColorClass(ent.danger ?? 'light_gray') });
  }
  return { sectors, names: [...kinds.values()] };
}

/** Each heading has a third of the panel, less a space on each side. */
export function renderCompass(box, nearby, lang, columns = 44) {
  box.textContent = '';
  const { sectors, names } = compassData(nearby);
  const rose = el('div', 'compass-rose');
  HEADINGS.forEach(([id, ko, en], index) => {
    const { symbols, danger } = sectors[index];
    const cell = el('div', `compass-cell compass-${id}`);
    cell.appendChild(el('span', symbols.length ? (danger ? 'bn-fg-lred' : 'bn-fg-gray') : 'bn-fg-dgray', tr(lang, ko, en)));
    const label = isKorean(lang) ? ko.length * 2 - 1 : en.length;
    const room = Math.max(1, Math.trunc(columns / 3) - label - 2);
    const over = symbols.length > room;
    for (const { glyph, cls } of over ? symbols.slice(0, room - 1) : symbols) {
      cell.appendChild(el('span', cls, glyph));
    }
    if (over) cell.appendChild(el('span', 'bn-fg-white', '+'));
    rose.appendChild(cell);
  });
  box.appendChild(rose);
  const list = el('div', 'compass-names');
  for (const { glyph, cls, name, count, danger } of names) {
    const entry = el('span', 'compass-name');
    entry.appendChild(el('span', cls, glyph));
    entry.appendChild(el('span', danger, ` ${count > 1 ? `${count} ` : ''}${name}`));
    list.appendChild(entry);
  }
  box.appendChild(list);
}

const MINI_SIDE = 5;

/**
 * BN shows five by five overmap tiles beside the location. The server sends a
 * wider square, so keep its middle and move a target outside it to the edge.
 * @returns {Array<any>}
 */
export function nearbyOvermap(mini) {
  const side = mini.width;
  if (side <= MINI_SIDE || mini.tiles.length !== side * side) return mini.tiles;
  const cut = (side - MINI_SIDE) / 2;
  const middle = (side - 1) / 2;
  const reach = (MINI_SIDE - 1) / 2;
  const cells = [];
  for (let y = 0; y < MINI_SIDE; y += 1) {
    for (let x = 0; x < MINI_SIDE; x += 1) cells.push(mini.tiles[(y + cut) * side + x + cut]);
  }
  mini.tiles.forEach((tile, index) => {
    const dx = (index % side) - middle;
    const dy = Math.floor(index / side) - middle;
    const far = Math.max(Math.abs(dx), Math.abs(dy));
    if (!tile.target || far <= reach) return;
    const at = offset => reach + Math.sign(offset) * Math.round((Math.abs(offset) * reach) / far);
    const slot = at(dy) * MINI_SIDE + at(dx);
    if (!cells[slot].here) cells[slot] = { target: true, mapped: false, glyph: ['^', 'v'].includes(tile.glyph) ? tile.glyph : '*' };
  });
  return cells;
}

/** A color per tile and tileset, taken from the middle of its sprite. */
const tileColors = new WeakMap();

function tileColor(atlas, id) {
  let known = tileColors.get(atlas);
  if (!known) tileColors.set(atlas, known = { colors: new Map(), ctx: null });
  if (known.colors.has(id)) return known.colors.get(id);
  const size = 8;
  if (!known.ctx) {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = size;
    known.ctx = canvas.getContext('2d', { willReadFrequently: true });
  }
  const { ctx } = known;
  ctx.clearRect(0, 0, size, size);
  let color = null;
  atlas.incomplete = false;
  if (atlas.draw(ctx, id, { x: 0, y: 0, w: size, h: size })) {
    // The picture is on its way. Ask again for the next map.
    if (atlas.incomplete) return null;
    const { data } = ctx.getImageData(0, 0, size, size);
    const sum = [0, 0, 0, 0];
    for (let i = 0; i < data.length; i += 4) {
      for (let c = 0; c < 3; c += 1) sum[c] += data[i + c] * data[i + 3];
      sum[3] += data[i + 3];
    }
    if (sum[3]) color = `rgb(${sum.slice(0, 3).map(v => Math.round(v / sum[3])).join(' ')})`;
  }
  known.colors.set(id, color);
  return color;
}

/** The squares near the survivor. Listing a whole wide map takes far longer. */
function* cellsAround(scene, reach) {
  const { cellMap, player: { at } } = scene;
  if (!(cellMap instanceof Map)) {
    yield* scene.cells ?? [];
    return;
  }
  for (let y = at.y - reach; y <= at.y + reach; y += 1) {
    for (let x = at.x - reach; x <= at.x + reach; x += 1) yield cellMap.get(packTileKey(x, y));
  }
}

/**
 * `pixel_minimap` in its "dots" mode: one dot for each visible square around
 * the survivor and a larger beacon for each visible creature. Remembered
 * squares stay black, as in BN.
 */
export function drawPixelMinimap(canvas, scene, atlas) {
  const side = canvas.width;
  const ctx = canvas.getContext('2d');
  ctx.clearRect(0, 0, side, side);
  const here = scene?.player?.at;
  if (!here || !atlas) return;
  const step = 3;
  const place = at => [
    Math.floor(side / 2) + (at.x - here.x) * step,
    Math.floor(side / 2) + (at.y - here.y) * step,
  ];
  const shown = ([x, y]) => x >= 0 && y >= 0 && x < side && y < side;
  for (const cell of cellsAround(scene, Math.ceil(side / 2 / step))) {
    if (cell?.seen !== 'shown') continue;
    const at = place(cell.at);
    if (!shown(at)) continue;
    const id = scene.ids?.[(cell.furniture ?? cell.terrain)?.id];
    const color = id && tileColor(atlas, id);
    if (!color) continue;
    ctx.fillStyle = color;
    ctx.fillRect(at[0], at[1], step - 1, step - 1);
  }
  const beacon = (at, color) => {
    if (!at || !shown(place(at))) return;
    const [x, y] = place(at);
    ctx.fillStyle = color;
    ctx.fillRect(x - 1, y - 1, step + 1, step + 1);
  };
  for (const npc of scene.npcs ?? []) beacon(npc.at, npc.hostile ? '#ff0000' : '#fe00fe');
  for (const monster of scene.monsters ?? []) beacon(monster.at, '#ff0000');
  beacon(here, '#ffffff');
}

/** Panels in the order of BN's "labels" layout. */
export const SIDEBAR_PANELS = Object.freeze([
  ['hint', '힌트', 'Hint'], ['limbs', '사지', 'Limbs'], ['movement', '이동', 'Movement'],
  ['mana', '마나', 'Mana'], ['stats', '능력치', 'Stats'], ['vehicle', '차량', 'Vehicle'],
  ['location', '장소', 'Location'], ['weapon', '무기', 'Weapon'], ['wgtvol', '무게/용량', 'Wgt/Vol'],
  ['needs', '욕구', 'Needs'], ['sound', '소리', 'Sound'], ['log', '로그', 'Log'],
  ['compass', '나침반', 'Compass'], ['map', '지도', 'Map'],
].map(Object.freeze));

const STYLE_NAMES = Object.freeze({
  labels: ['라벨', 'labels'], compact: ['압축', 'compact'], classic: ['고전', 'classic'], narrow: ['라벨-좁게', 'labels-narrow'],
});

/** Is this panel on in the current layout? */
export function panelShown(prefs, id) {
  return !prefs?.hidden_panels?.[prefs.sidebar_style]?.includes(id);
}

/** Moves the cursor of the options window. Column 0 lists panels, 1 layouts. */
export function moveSidebarCursor({ column, row }, key) {
  const rows = [SIDEBAR_PANELS.length, SIDEBAR_STYLES.length];
  switch (key) {
    case 'ArrowDown': case 'j': return { column, row: (row + 1) % rows[column] };
    case 'ArrowUp': case 'k': return { column, row: (row + rows[column] - 1) % rows[column] };
    case 'ArrowLeft': case 'h': case 'ArrowRight': case 'l': return { column: 1 - column, row: 0 };
    default: return null;
  }
}

/** The SIDEBAR OPTIONS window: panels, keys and layouts side by side. */
export function renderSidebarOptions(modal, state, handlers) {
  const { prefs, cursor } = state;
  const lang = prefs?.language ?? 'ko';
  const title = tr(lang, '사이드바 설정', 'SIDEBAR OPTIONS');
  modal.textContent = '';
  const card = el('div', 'dialog-card sidebar-options');
  card.setAttribute('role', 'dialog');
  card.setAttribute('aria-modal', 'true');
  card.setAttribute('aria-label', title);
  card.appendChild(el('h2', 'dialog-title', title));
  const body = el('div', 'sidebar-options-body');
  const row = (column, index, text, cls, pressed, run) => {
    const active = cursor.column === column && cursor.row === index;
    const button = el('button', `sidebar-option ${cls}${active ? ' selected' : ''}`, `${active ? '>> ' : '   '}${text}`);
    button.type = 'button';
    button.setAttribute('aria-pressed', String(pressed));
    button.addEventListener('click', run);
    return button;
  };
  const panels = el('div', 'sidebar-options-panels');
  SIDEBAR_PANELS.forEach(([id, ko, en], index) => {
    const on = panelShown(prefs, id);
    panels.appendChild(row(0, index, tr(lang, ko, en), on ? 'bn-fg-white' : 'bn-fg-dgray', on, () => handlers.onTogglePanel?.(id)));
  });
  const help = el('div', 'sidebar-options-help');
  for (const [key, ko, en] of [
    ['TAB:', '패널 활성화/비활성화', 'Toggle panels on/off'],
    ['RETURN:', '배치 선택', 'Select a layout'],
    ['ESC, q, Q, SPACE:', '닫기', 'Exit'],
  ]) {
    help.appendChild(el('div', 'bn-fg-lgreen', key));
    help.appendChild(el('div', 'bn-fg-white', tr(lang, ko, en)));
  }
  const layouts = el('div', 'sidebar-options-layouts');
  SIDEBAR_STYLES.forEach((id, index) => {
    const on = prefs?.sidebar_style === id;
    layouts.appendChild(row(1, index, tr(lang, ...STYLE_NAMES[id]), on ? 'bn-fg-lblue' : 'bn-fg-white', on, () => handlers.onSidebarStyle?.(id)));
  });
  for (const column of [panels, help, layouts]) body.appendChild(column);
  card.appendChild(body);
  const close = el('button', 'control-btn sidebar-options-close', tr(lang, '[Esc] 닫기', '[Esc] Exit'));
  close.type = 'button';
  close.addEventListener('click', () => handlers.onResume?.());
  card.appendChild(close);
  modal.appendChild(card);
}
