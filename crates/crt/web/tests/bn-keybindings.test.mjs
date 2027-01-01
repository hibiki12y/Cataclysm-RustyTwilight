import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { bnAction, KeyRepeatGuard, resolveGameplayKey, translateDomKey } from '../protocol.js';

const root = new URL('../../../../', import.meta.url);
const data = JSON.parse(readFileSync(new URL('data/raw/keybindings/keybindings.json', root), 'utf8'));
const gameSource = new URL('src/game.cpp', root);
const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
const bn = { keymap: 'bn' };
const input = (key, state = {}) => translateDomKey(
  typeof key === 'string' ? { key } : key, { ...scenario, ...state }, bn,
);
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const char = char => press({ char });
const action = id => ({ kind: 'command', command: { cmd: 'action', id } });
const panel = id => ({ kind: 'command', command: { cmd: 'panel', id } });
const local = action => ({ kind: 'local', action });
const directions = ['UP', 'RIGHTUP', 'RIGHT', 'RIGHTDOWN', 'DOWN', 'LEFTDOWN', 'LEFT', 'LEFTUP'];

// The public guest checkout contains BN data and omits the C++ sources.
// Include inherited actions there as well as the DEFAULTMODE registrations.
function defaultActions() {
  if (existsSync(gameSource)) {
    const source = readFileSync(gameSource, 'utf8');
    const context = source.match(/input_context ctxt\( "DEFAULTMODE" \);([\s\S]*?)return ctxt;/);
    assert.ok(context, 'BN gameplay input context');
    return [...context[1].matchAll(/ctxt\.register_action\( "([^"]+)"/g)].map(match => match[1]);
  }
  return [
    ...directions, 'LEVEL_DOWN', 'LEVEL_UP', 'HELP_KEYBINDINGS', 'zoom_in', 'zoom_out', 'toggle_pixel_minimap',
    ...data.filter(row => row.category === 'DEFAULTMODE').map(row => row.id),
  ];
}

function keyboardBindings(id, context = 'DEFAULTMODE') {
  const row = data.find(row => row.category === context && row.id === id)
    ?? data.find(row => !row.category && row.id === id);
  return (row?.bindings ?? []).filter(entry => entry.input_method === 'keyboard').map(entry => entry.key);
}

function domEvent(name) {
  if (name.startsWith('NUMPAD_')) return { key: 'Unidentified', code: 'Numpad' + name.at(-1), location: 3 };
  if (name.startsWith('CTRL+')) return { key: name.at(-1).toLowerCase(), ctrlKey: true };
  if (name === 'BACKTAB') return { key: 'Tab', shiftKey: true };
  const keys = {
    UP: 'ArrowUp', DOWN: 'ArrowDown', LEFT: 'ArrowLeft', RIGHT: 'ArrowRight', RETURN: 'Enter',
    TAB: 'Tab', SPACE: ' ', HOME: 'Home', PPAGE: 'PageUp', NPAGE: 'PageDown', ESC: 'Escape',
  };
  return { key: keys[name] ?? name };
}

// BN answers a visible key without an action with `Unknown command`. Press
// free keys on the map, once and held, and one that the player unbound. A
// menu, a chord or a used key must never say so.
test('a key without an action is named to the player', () => {
  const unknown = key => ({ kind: 'command', command: { cmd: 'action', id: 'unknown/' + key } });
  for (const key of ['q', 'Q', 'é']) assert.deepEqual(input(key), unknown(key), key);
  assert.equal(input({ key: 'q', repeat: true }), null);
  assert.equal(input({ key: 'q', ctrlKey: true }), null);
  assert.notDeepEqual(input('i'), unknown('i'));
  assert.notDeepEqual(input('q', { list: { id: 'chat', rows: [] }, mode: 'panel', map: false }), unknown('q'));
});

// Exercise every registered BN keyboard binding and all of its aliases,
// including the default context inherited by src/game.cpp. A new command
// must be supported or explicitly inert instead of inheriting a CRT action.
test('BN gameplay keybindings and menu entries agree on the registered action', () => {
  const missing = new Set([
    'debug', 'lua_console',
  ]);
  const checked = new Set();
  for (const id of defaultActions()) {
    const keys = keyboardBindings(id);
    if (!keys.length) continue;
    // BN registers the wiki links after wield and move west on the same keys.
    if (id === 'open_hhg' || id === 'open_wiki') {
      assert.deepEqual(keys, [id === 'open_hhg' ? 'h' : 'w']);
      continue;
    }
    if (directions.includes(id)) {
      for (const key of keys) {
        const ev = domEvent(key);
        const expected = ev.key.startsWith('Arrow') ? press(ev.key.slice(5).toLowerCase())
          : char(key.startsWith('NUMPAD_') ? key.at(-1) : key);
        assert.deepEqual(input(ev), expected, id + ' ' + key);
      }
      continue;
    }
    const binding = bnAction(id, scenario);
    if (missing.has(id)) {
      assert.equal(binding, null, id);
      for (const key of keys) {
        assert.deepEqual(input(domEvent(key)), key === 'BACKTAB' ? local('noop') : null, key);
      }
      continue;
    }
    assert.ok(binding, id);
    const { key: shortcut, ...expected } = binding;
    const display = key => key === 'SPACE' ? 'Space' : key === 'BACKTAB' ? 'Shift+Tab' :
      key.startsWith('CTRL+') ? 'Ctrl+' + key.at(-1).toUpperCase() : domEvent(key).key;
    assert.ok(keys.some(key => display(key) === shortcut), id + ' menu shortcut ' + shortcut);
    for (const key of keys) assert.deepEqual(input(domEvent(key)), expected, id + ' ' + key);
    checked.add(id);
  }
  assert.ok(checked.size >= 81, 'registered keyboard actions must not silently disappear');
  for (const key of ['Delete', 'End', 'F12', '`']) assert.equal(input(key), null, key);
  for (const key of ['p', 'q', 'r', 'R', 'P', 'w', 's']) {
    for (const mod of ['ctrlKey', 'altKey', 'metaKey']) {
      if (mod === 'ctrlKey' && key.toLowerCase() === 'p') continue;
      assert.equal(input({ key, [mod]: true }), null);
    }
  }
});

// Assert the actual server intents independently of bnAction, so an incorrect
// implementation shared by the help, action menu and keyboard cannot pass.
test('BN item selectors, directions, powers, interaction and camera shortcuts are distinct', () => {
  const actions = {
    i: 'inventory', w: 'wield', W: 'wear', T: 'take_off', E: 'eat', R: 'read', d: 'drop', D: 'drop_adj',
    t: 'throw', '(': 'disassemble', '=': 'organize', A: 'apply_wielded', e: 'examine', X: 'peek', ',': 'pickup_all',
    V: 'listitems', I: 'compare', g: 'pickup', '\\': 'haul', '_': 'pick_style', '[': 'mutations',
    ']': 'cast_spell', p: 'bionics', v: 'morale', '"': 'open_movement', '$': 'sleep', '!': 'safemode',
    Tab: 'autoattack', F: 'select_fire_mode', '*': 'construct', o: 'open', c: 'close',
    r: 'reload_item', U: 'unload', a: 'apply', '^': 'control_vehicle',
    ' ': 'jump', "'": 'ignore_enemy', '~': 'whitelist_enemy', '&': 'craft', '-': 'recraft',
  };
  for (const [key, id] of Object.entries(actions)) assert.deepEqual(input(key), action(id), key);
  const panels = {
    '|': 'wait', C: 'chat',
    '%': 'item-actions', B: 'butchery', '/': 'transfer', '+': 'armor-layers',
    '#': 'factions', '{': 'default-ammo', Y: 'zones', Home: 'diary', ')': 'scoreboard', ';': 'look', x: 'look',
  };
  for (const [key, id] of Object.entries(panels)) assert.deepEqual(input(key), panel(id), key);
  assert.deepEqual(input({ key: 'p', ctrlKey: true }), panel('perks'));
  assert.deepEqual(input({ key: 'm', ctrlKey: true }), action('auto_travel_mode'));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }), action('toggle_manual_combat_mode'));
  const native = {
    f: '*', s: 'X',
    '@': '%', M: 'M', m: 'm', '<': ']', '>': '[', '.': '.', 5: '.',
  };
  for (const [key, value] of Object.entries(native)) assert.deepEqual(input(key), char(value), key);
  const camera = {
    H: 'pan_left', J: 'pan_down', K: 'pan_up', L: 'pan_right', ':': 'center_camera', z: 'zoom_in', Z: 'zoom_out',
    N: 'toggle_minimap', '}': 'sidebar_options', S: 'confirm_save_quit', P: 'toggle_log', '?': 'toggle_keybindings', '0': 'open_help', F1: 'toggle_help',
    Enter: 'toggle_action_menu', Escape: 'open_menu',
  };
  for (const [key, value] of Object.entries(camera)) assert.deepEqual(input(key), local(value), key);
});

// ITEM_ACTIONS assigns s and w to repairs even when the tools are missing.
// Match only the visible server row so a key cannot scroll to another item.
test('BN item action shortcuts use the advertised row and never repeat a use', () => {
  const id = 'item-actions';
  const bindings = data.filter(entry => entry.category === 'ITEM_ACTIONS' &&
    ['holster', 'repair_fabric', 'repair_metal', 'firestarter'].includes(entry.id));
  const rows = bindings.map((entry, i) => ({
    shortcut: entry.bindings[0].key, id: 300 + i, enabled: entry.id === 'holster',
  }));
  const state = { mode: 'panel', map: false, list: { id, rows } };
  assert.deepEqual(rows.map(r => r.shortcut).sort(), ['f', 'h', 's', 'w']);
  for (const row of rows) {
    const key = row.shortcut;
    assert.deepEqual(input(key, state), {
      kind: 'command', command: { cmd: 'choose', panel: id, row: row.id, action: row.enabled ? '.' : ' ' },
    });
    assert.equal(input({ key, repeat: true }, state), null);
    assert.equal(input(key, { ...state, list: { id, rows: [] } }), null);
  }
  for (const key of ['.', 'Enter']) assert.equal(input({ key, repeat: true }, state), null);
  assert.deepEqual(input('ArrowDown', state), press('down'));
  assert.deepEqual(input('Escape', state), press('esc'));
  assert.deepEqual(input('w', { ...state, list: { id: 'use-item', rows } }), char('w'));
});

test('the BN character sheet keeps navigation and confirmation inside the active section', () => {
  const sheet = { mode: 'character', map: false, character_sheet: {} };
  for (const [key, op] of [
    ['Tab', 'next'], ['ArrowLeft', 'prev'], ['ArrowRight', 'next'], ['ArrowDown', 'down'],
    ['8', 'up'], ['2', 'down'], ['PageUp', 'pgup'], ['PageDown', 'pgdn'],
    ['Home', 'home'], ['End', 'end'], ['Enter', 'confirm'],
  ]) assert.deepEqual(input(key, sheet), local('sheet_' + op), key);
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, sheet), local('sheet_prev'));
  assert.deepEqual(input({ key: 'Enter', repeat: true }, sheet), local('noop'));
  for (const k of ['q', 'Q', 'Escape', '@', ' ']) assert.deepEqual(input(k, sheet), press('esc'));
  for (const k of ['t', 'y', '.', 'S']) assert.equal(input(k, sheet), null);
});

test('the BN score screen changes tabs, pages through results and closes without a game action', () => {
  const menu = { mode: 'panel', map: false, list: { id: 'scoreboard', actions: [{ key: 'b' }, { key: 't' }] } };
  for (const key of ['Tab', 'ArrowRight', 'l', '6']) assert.deepEqual(input(key, menu), char('t'));
  for (const key of [{ key: 'Tab', shiftKey: true }, 'ArrowLeft', 'h', '4']) assert.deepEqual(input(key, menu), char('b'));
  for (const key of ['Enter', 'Escape', 'q', ' ']) assert.deepEqual(input(key, menu), press('esc'));
  for (const [key, command] of [['8', 'up'], ['2', 'down'], ['PageUp', 'page_up'], ['PageDown', 'page_down']]) {
    assert.deepEqual(input(key, menu), press(command));
  }
  assert.deepEqual(input('h', { ...menu, editing: true }), char('h'));
});

/// Tab turns the pages of the options as in BN. An arrow must not, because it
/// changes a value there. Press both on the General page.
test('Tab turns the pages of the game options and the arrows do not', () => {
  const menu = { mode: 'panel', map: false, list: { id: 'options', actions: [{ key: 'b' }, { key: 't' }] } };
  assert.deepEqual(input('Tab', menu), char('t'));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, menu), char('b'));
  for (const key of ['ArrowRight', 'ArrowLeft']) {
    assert.notDeepEqual(input(key, menu), char('t'));
    assert.notDeepEqual(input(key, menu), char('b'));
  }
});

// Use the context-specific bindings. NPC_TRADE gives keypad 6 a different
// meaning from both the ordinary inventory and the top-row quantity keys.
test('trading keeps the BN filter and paging controls local to a draft', () => {
  const trade = {
    mode: 'community', map: false, scrollable: true,
    navigation: ['[', ']', '/', '!', '<', '>'].map(key => ({ key })),
  };
  const expected = {
    SWITCH_LISTS: char(']'), FILTER: char('/'), RESET_FILTER: char('!'),
    UP: press('up'), DOWN: press('down'), LEFT: press('left'), RIGHT: press('right'),
    PAGE_UP: press('page_up'), PAGE_DOWN: press('page_down'), QUIT: press('esc'),
  };
  for (const [id, result] of Object.entries(expected)) {
    const bindings = keyboardBindings(id, 'NPC_TRADE');
    assert(bindings.length > 0, id);
    for (const key of bindings) assert.deepEqual(input(domEvent(key), trade), result, id + ' ' + key);
  }
  for (const key of '0123456789') assert.deepEqual(input(key, trade), char(key));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, trade), char('['));
  assert.deepEqual(input('Enter', trade), press('enter'));
  assert.equal(input({ key: 'Enter', repeat: true }, trade), null);
  assert.equal(input('r', { ...trade, navigation: [{ key: ']' }] }), null);
  for (const key of 'qpr./') assert.deepEqual(input(key, { ...trade, editing: true }), char(key));
});

// Only offer the actual NPC_TRADE commands, and keep a held key from
// toggling a category or confirming the draft after closing the inspector.
test('trade examination, category select and balance use the offered commands', () => {
  const trade = {
    mode: 'community', map: false, trade: {}, navigation: [{ key: ']' }, { key: '/' }],
    actions: ['e', '=', ';'].map(key => ({ key, pick: { cmd: 'key', key } })),
  };
  for (const id of ['EXAMINE', 'AUTOBALANCE', 'CATEGORY_SELECTION']) {
    const [key] = keyboardBindings(id, 'NPC_TRADE');
    assert.deepEqual(input(key, trade), { kind: 'command', command: { cmd: 'key', key } });
    assert.deepEqual(input({ key, repeat: true }, trade), local('noop'));
    assert.deepEqual(input(key, { ...trade, editing: true }), char(key));
  }
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, trade), char('['));
  const info = { ...trade, trade: { info: {} }, navigation: [] };
  assert.deepEqual(input('PageDown', info), local('text_down'));
  assert.deepEqual(input('PageUp', info), local('text_up'));
  assert.deepEqual(input('Escape', info), press('esc'));
  assert.deepEqual(input('Enter', info), press('enter'));
  assert.deepEqual(input({ key: 'Enter', repeat: true }, trade), local('noop'));
  for (const key of ['=', ';', 'ArrowRight', 'Tab']) assert.equal(input(key, info), null);
});

// Search has a separate BN key context. In particular, Return and Escape
// leave the map open and operate on the result the player actually saw.
test('OVERMAP_SEARCH uses the BN search, cycling, confirm and quit bindings', () => {
  const center = [-2, 3, -1];
  const map = { map: false, mode: 'overmap', map_notes: { center } };
  for (const key of keyboardBindings('SEARCH', 'OVERMAP')) {
    assert.deepEqual(input(domEvent(key), map), local('note_/'));
  }
  assert.deepEqual(input({ key: 'Process', isComposing: true, code: 'Slash' }, map), local('note_/'));
  const term = '병원,약국,-폐허';
  map.map_notes.search = { term, index: 2, count: 3, origin: [4, 2, -1] };
  for (const [id, op] of [
    ['NEXT_TAB', 'search_next'], ['PREV_TAB', 'search_prev'],
    ['CONFIRM', 'search_confirm'], ['QUIT', 'search_cancel'],
  ]) {
    const keys = keyboardBindings(id, 'OVERMAP_SEARCH');
    assert.ok(keys.length, id);
    for (const key of keys) {
      assert.deepEqual(input(domEvent(key), map), {
        kind: 'command', command: { cmd: 'map_note', at: center, action: { op, term, index: 2 } },
      }, key);
    }
  }
  for (const key of ['ArrowLeft', 'm', 'M', 'z', 'N', 'G', '.', 'PageUp']) assert.equal(input(key, map), null);
  assert.deepEqual(input('/', map), local('noop'));
  assert.deepEqual(input({ key: 'Enter', repeat: true }, map), local('noop'));
  assert.deepEqual(input('?', map), local('toggle_keybindings'));
  map.map_notes.search = { term, index: 0, count: 0, origin: center };
  assert.deepEqual(input('/', map), local('note_/'));
  assert.deepEqual(input('Tab', map), local('noop'));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, map), local('noop'));
  for (const id of ['CONFIRM', 'QUIT']) {
    for (const key of keyboardBindings(id, 'OVERMAP_SEARCH')) {
      assert.deepEqual(input(domEvent(key), map), {
        kind: 'command', command: { cmd: 'map_note', at: center, action: { op: 'search_cancel', term, index: 0 } },
      }, key);
    }
  }
  for (const key of ['/', 'Enter', 'Escape']) assert.deepEqual(input({ key, repeat: true }, map), local('noop'));
  for (const key of ['m', 'M', 'N', 'ArrowLeft']) assert.equal(input(key, map), null);
});

test('the overmap and missions have their own directional and tab controls', () => {
  const map = { map: false, mode: 'overmap' };
  for (const key of 'hjklbyun123467890fM<>.') assert.deepEqual(input(key, map), char(key));
  // Uppercase keys belong to OVERMAP commands, never to the movement aliases.
  for (const key of 'HJKL') assert.equal(input(key, map), null);
  for (const key of ['PageUp', 'PageDown']) assert.deepEqual(input(key, map), char(key === 'PageUp' ? '<' : '>'));
  for (const key of ['P', 's', 'w', 'D', 'R', 'i', 'B', 'N']) assert.equal(input(key, map), null, key);
  for (const id of ['CONFIRM', 'QUIT']) {
    const keys = keyboardBindings(id, 'OVERMAP');
    assert.ok(keys.length, id);
    for (const key of keys) assert.deepEqual(input(domEvent(key), map), press('esc'), key);
  }
  assert.deepEqual(input('m', map), char('m'));
  assert.deepEqual(input({ key: 'Insert', code: 'Numpad0' }, map), char('0'));
  const mission = { map: false, mode: 'community', navigation: [{ key: '[' }, { key: ']' }] };
  assert.deepEqual(input('Tab', mission), char(']'));
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, mission), char('['));
  assert.deepEqual(input('ArrowRight', mission), press('right'));
  assert.deepEqual(input('ArrowUp', mission), press('up'));
  assert.equal(input('Tab', { map: false, mode: 'panel', list: { id: 'listitems' } }), null);
});

/// Pressing Space, q or Q in Trade (`mode: 'community'`) must not silently
/// send `esc` and discard the open draft (BN only exits on CONFIRM/QUIT).
test('trade ignores Space, q and Q instead of exiting silently', () => {
  const trade = {
    mode: 'community', map: false, scrollable: true,
    navigation: ['[', ']', '/', '!', '<', '>'].map(key => ({ key })),
  };
  for (const key of [' ', 'q', 'Q']) {
    assert.equal(input(key, trade), null, key);
  }
  assert.deepEqual(input('Escape', trade), press('esc'));
});

/// Both presses of BN's destination shortcut request the inspected square.
/// No held key, legacy client or background shortcut can accept a trip.
test('OVERMAP W uses a server preview and yields all keys to its travel question', () => {
  const center = [-20, 507, -2];
  const sheet = { center, player: [700, 2, 0], explored: [], path: [], entries: [] };
  const map = { map: false, mode: 'overmap', map_notes: sheet };
  assert.deepEqual(keyboardBindings('CHOOSE_DESTINATION', 'OVERMAP'), ['W']);
  assert.equal(input('W', map), null);
  for (const [serial, path] of [[0, []], [0xffffffff, [center]]]) {
    sheet.travel = { serial, path, confirm: false };
    const expected = { kind: 'command', command: { cmd: 'map_note', at: center, action: { op: 'travel', serial } } };
    assert.deepEqual(input('W', map), expected);
    assert.deepEqual(input({ key: 'Process', code: 'KeyW', shiftKey: true, isComposing: true }, map), expected);
    assert.equal(input('w', map), null);
    for (const field of ['repeat', 'ctrlKey', 'altKey', 'metaKey']) assert.equal(input({ key: 'W', [field]: true }, map), null);
    assert.equal(translateDomKey({ key: 'W' }, { ...scenario, ...map }, { keymap: 'crt' }), null);
    assert.equal(input('W', { ...map, overmap_mini: { kind: 'valley' } }), null);
    assert.equal(input('W', { ...map, map_notes: { ...sheet, search: { count: 1 } } }), null);
    assert.deepEqual(input('/', map), local('note_/'));
    assert.deepEqual(input('N', map), local('note_N'));
  }
  for (const serial of [-1, 1.2, 0x100000000, null, '3']) {
    assert.equal(input('W', { ...map, map_notes: { ...sheet, travel: { ...sheet.travel, serial } } }), null);
  }
  for (const at of [[1, 2], [1, 2, 11], [1, 0x80000000, 0]]) {
    assert.equal(input('W', { ...map, map_notes: { ...sheet, center: at } }), null);
  }
  sheet.travel = { serial: 7, path: [center], confirm: true };
  for (const key of [...'WNLDEPGc/mMZz?0<>qQ ', 'Tab', 'ArrowUp', 'ArrowRight', 'Enter', 'Escape', 'F3']) {
    assert.equal(input(key, map), null, key);
  }
});

/// Marking a tile must use the overmap cursor, even while another floor
/// is open. Only the current owner's mark sheet enables these BN keys.
test('OVERMAP marks use the inspected coordinate and leave gameplay keys alone', () => {
  const center = [-20, 507, -2];
  const sheet = { center, player: [700, 2, 0], explored: [], path: [], entries: [] };
  const map = { map: false, mode: 'overmap', map_notes: sheet };
  for (const [id, op] of [
    ['TOGGLE_EXPLORED', 'toggle_explored'], ['TOGGLE_MARK_PATH', 'toggle_path'],
    ['SET_CUSTOM_WAYPOINT', 'toggle_waypoint'],
  ]) {
    const keys = keyboardBindings(id, 'OVERMAP');
    assert.ok(keys.length, id);
    for (const key of keys) {
      const expected = { kind: 'command', command: { cmd: 'map_note', at: center, action: { op } } };
      assert.deepEqual(input(domEvent(key), map), expected);
      assert.deepEqual(input({ key: 'Process', code: 'Key' + key.toUpperCase(), isComposing: true,
        shiftKey: key !== 'c' }, map), expected);
      assert.equal(input({ key, repeat: true }, map), null);
      assert.equal(input({ key, ctrlKey: true }, map), null);
      assert.deepEqual(input(key, { ...map, editing: true }), char(key));
      for (const map_notes of [null, { center }, { ...sheet, center: [1, 2] }, { ...sheet, center: [0, 0, 11] }]) {
        assert.equal(input(key, { ...map, map_notes }), null, key);
      }
    }
  }
  for (const key of 'epC') assert.equal(input(key, map), null, key);
  assert.deepEqual(input('E'), action('eat'));
  assert.deepEqual(input('P'), local('toggle_log'));
  assert.deepEqual(input('c'), action('close'));
});

/// A nearby item can be peeked past. Reading it must still be free and
/// target the physical item selected on the current (possibly filtered) tab.
test('nearby item shortcuts choose details, comparison and sorting without paying for a peek', () => {
  const choose = action => ({ cmd: 'choose', panel: 'listitems', row: action === 'o' ? 0 : 179, action });
  const actions = [...'ec.om'].map(key => ({ key, pick: choose(key) }));
  const menu = { map: false, mode: 'panel', list: { id: 'listitems', actions } };
  for (const [id, action] of [['EXAMINE', '.'], ['COMPARE', 'c'], ['SORT', 'o']]) {
    const keys = keyboardBindings(id, 'LIST_ITEMS');
    assert.ok(keys.length);
    for (const key of keys) {
      assert.deepEqual(input(key, menu), { kind: 'command', command: choose(action) });
      assert.equal(input({ key, repeat: true }, menu), null);
      assert.equal(input(key, { ...menu, list: { ...menu.list, actions: actions.slice(0, 1) } }), null);
    }
  }
  assert.equal(input('x', menu), null, 'the item map button does not bind creature look');
});

/// A search with no hits still offers an item-wide sort and reset. Neither
/// key may fall through to creature aim, a raw restart or an old detail page.
test('V distinguishes item filtering and reset from creature aim and restart', () => {
  const pick = (key, row = 0) => ({ key, pick: { cmd: 'choose', panel: 'listitems', row, action: key } });
  const menu = (actions, filter = '없는 물품') => ({
    map: false, mode: 'panel', list: { id: 'listitems', rows: [], filter, actions },
  });
  const empty = menu([pick('o'), pick('r')]);
  for (const key of keyboardBindings('FILTER', 'LIST_ITEMS')) {
    assert.deepEqual(input(key, empty), char('/'));
    assert.deepEqual(input(key, menu([pick('o')], '')), char('/'));
    assert.equal(input({ key, repeat: true }, empty), null);
    assert.deepEqual(input(key, { ...empty, editing: true }), char(key));
  }
  for (const key of keyboardBindings('RESET_FILTER', 'LIST_ITEMS')) {
    assert.deepEqual(input(key, empty), { kind: 'command', command: pick('r').pick });
    assert.equal(input({ key, repeat: true }, empty), null);
    assert.deepEqual(input(key, { ...empty, editing: true }), char(key));
    for (const stale of [menu([]), menu([pick('o')]), menu([pick('r')]),
      menu([pick('o'), pick('r', 42)]), menu([pick('o'), pick('r')], '')]) {
      assert.equal(input(key, stale), null);
    }
  }
  for (const key of 'fF') assert.equal(input(key, menu([])), null);
  for (const [code, wanted] of [['KeyR', { kind: 'command', command: pick('r').pick }], ['KeyF', char('/')]]) {
    for (const shiftKey of [false, true]) {
      const event = { key: 'Process', isComposing: true, keyCode: 229, code, shiftKey };
      assert.deepEqual(input(event, empty), wanted);
      assert.equal(input(event, { ...empty, editing: true }), null);
    }
  }
});

/// Use the game's LIST_MONSTERS keys with a filtered creature and a large
/// edge row id. Only an offered lower-case action may change its rule.
test('V creature safemode actions cannot reset a filter or act on a stale row', () => {
  const choice = (key, row) => ({ key, pick: { cmd: 'choose', panel: 'listitems', row, action: key } });
  const menu = (rows, actions, extra = {}) => ({
    ...scenario, map: false, mode: 'panel', list: { id: 'listitems', rows, actions, ...extra },
  });
  for (const [binding, key, id, hangul] of [
    ['SAFEMODE_BLACKLIST_ADD', 'a', 52, 'ㅁ'],
    ['SAFEMODE_BLACKLIST_REMOVE', 'r', '18446744073709551590', 'ㄱ'],
  ]) {
    assert.deepEqual(keyboardBindings(binding, 'LIST_MONSTERS'), [key]);
    const row = { id, enabled: true, selected: true };
    const offer = choice(key, id);
    const expected = { kind: 'command', command: offer.pick };
    const code = 'Key' + key.toUpperCase();
    for (const state of [menu([row], [offer]), menu([row], [offer], { filter: '좀비', tabs: { active: 1 } })]) {
      const ime = { key: 'Process', code, isComposing: true, keyCode: 229 };
      assert.deepEqual(input(key, state), expected);
      assert.deepEqual(input({ key: hangul, code }, state), expected);
      assert.deepEqual(input(ime, state), expected);
      assert.equal(input({ ...ime, shiftKey: true }, state), null);
      assert.equal(input(ime, { ...state, editing: true }), null);
      assert.deepEqual(input(key, { ...state, editing: true }), char(key));
      for (const mod of ['repeat', 'ctrlKey', 'altKey', 'metaKey']) assert.equal(input({ key, [mod]: true }, state), null);
      for (const other of 'aArR') if (other !== key) assert.equal(input(other, state), null);
    }
    for (const rows of [undefined, [], [{ ...row, id: 42 }], [{ ...row, enabled: false }],
      [{ ...row, danger: true }], [{ ...row, selected: false }]]) {
      assert.equal(input(key, menu(rows, [offer])), null);
    }
    assert.equal(input(key, menu([row], [offer], { edit: {} })), null);
    for (const actions of [[], [choice(key, 0)], [choice(key, 42)], [offer, choice('o', 0)],
      [{ key, pick: { ...offer.pick, panel: 'look' } }], [{ key, pick: { cmd: 'key', key } }]]) {
      assert.equal(input(key, menu([row], actions, { filter: '좀비' })), null);
    }
  }
});

/// BN edits a rule for the whole list, including an empty search. Check
/// keyboard, IME and keypad inputs without letting a stale row open it.
test('V opens the offered high and low item priority editors exactly once', () => {
  const action = (key, row = 0) => ({ key, pick: { cmd: 'choose', panel: 'listitems', row, action: key } });
  const menu = (actions, props = {}) => ({
    ...scenario, mode: 'panel', map: false, list: { id: 'listitems', actions, rows: [], ...props },
  });
  const sort = action('o');
  for (const [name, key, code, numpad] of [
    ['PRIORITY_INCREASE', '+', 'Equal', 'NumpadAdd'], ['PRIORITY_DECREASE', '-', 'Minus', 'NumpadSubtract'],
  ]) {
    assert.deepEqual(keyboardBindings(name, 'LIST_ITEMS'), [key]);
    const choice = action(key);
    const actions = [sort, choice];
    const items = menu(actions, { tabs: { active: 0 }, rows: [{ id: 42, selected: true, enabled: true }] });
    const empty = menu(actions, { filter: '없는 물품' });
    for (const event of [{ key }, { key: 'Unidentified', code: numpad, location: 3 },
      { key: 'Process', code, isComposing: true, shiftKey: key === '+' }]) {
      for (const state of [items, empty]) {
        assert.deepEqual(input(event, state), { kind: 'command', command: choice.pick });
        for (const mod of ['repeat', 'ctrlKey', 'altKey', 'metaKey']) {
          assert.equal(input({ ...event, [mod]: true }, state), null);
        }
      }
    }
    for (const state of [menu([choice]), menu([sort]), menu([sort, action(key, 42)]),
      menu([sort, action(key, '0')]), menu(actions, { edit: {} }),
      menu(actions, { tabs: { active: 1 } }), menu(actions, { tabs: { active: 2 } })]) {
      assert.equal(input(key, state), null);
    }
    assert.deepEqual(input(key, { ...items, editing: true }), char(key));
    const guard = new KeyRepeatGuard();
    const opts = { allowImePhysical: true };
    const down = { key: 'ArrowDown' };
    assert(!guard.shouldIgnore(down, items, opts));
    assert(!guard.shouldIgnore({ ...down, repeat: true }, items, opts));
    guard.onCommand(choice.pick);
    assert(guard.shouldIgnore({ ...down, repeat: true }, items, opts));
    guard.onKeyUp(down);
    assert(!guard.shouldIgnore(down, items, opts));
  }
});

/// Follow the shipped item and creature bindings against explicit server
/// choices. A hidden action, old tab or held shortcut must send nothing.
test('V separates item positions, travel, creature actions and tab keys', () => {
  const id = '18446744073709551590';
  const choose = action => ({ cmd: 'choose', panel: 'listitems', row: 'bto'.includes(action) ? 0 : id, action });
  const menu = keys => ({
    mode: 'panel', map: false, scrollable: true,
    list: { id: 'listitems', rows: [{ id: 13, enabled: true }, { id, enabled: true, selected: true }],
      actions: [...keys].map(key => ({ key, pick: choose(key) })) },
  });
  const items = menu('.<>Tmbto');
  const creatures = menu('.xfbt');
  const vehicles = menu('.mbt');
  for (const [state, context, bindings] of [
    [items, 'LIST_ITEMS', [['TRAVEL_TO', 'T'], ['LEFT', '<'], ['RIGHT', '>']]],
    [creatures, 'LIST_MONSTERS', [['look', 'x'], ['fire', 'f']]],
    [vehicles, 'LIST_ITEMS', []],
  ]) {
    for (const [name, code] of [...bindings, ['NEXT_TAB', 't'], ['PREV_TAB', 'b']]) {
      const keys = keyboardBindings(name, context);
      assert(keys.length, name);
      for (const key of keys) {
        const event = domEvent(key);
        const choice = { kind: 'command', command: choose(code) };
        assert.deepEqual(input(event, state), choice, key);
        assert.deepEqual(translateDomKey(event, { ...scenario, ...state }, { ...bn, projection: 'isometric' }), choice);
        assert.equal(input({ ...event, repeat: true }, state), null);
        assert.equal(input({ ...event, ctrlKey: true }, state), null);
        assert.equal(input(event, menu('')), null);
      }
    }
    for (const key of 'tBbXmM<>[].oOLH') assert.equal(input(key, state), null, key);
    for (const key of ['ArrowUp', 'k', '8']) assert.deepEqual(input(key, state), press('up'));
    for (const key of ['ArrowDown', 'j', '2']) assert.deepEqual(input(key, state), press('down'));
    assert.deepEqual(input('PageDown', state), press('page_down'));
    assert.deepEqual(input('/', state), char('/'));
    assert.deepEqual(input('Escape', state), press('esc'));
  }
  for (const state of [creatures, vehicles]) {
    for (const key of ['T', 'ArrowLeft', 'ArrowRight', 'h', 'l', '4', '6']) assert.equal(input(key, state), null);
  }
  assert.equal(input('x', items), null);
  assert.equal(input('F', creatures), null);
  for (const key of ['f', 'F']) assert.deepEqual(input(key, items), char('/'));
  for (const key of ['x', 'f', 'F']) assert.equal(input(key, vehicles), null);
  for (const [state, code, shiftKey, action] of [
    [items, 'KeyT', true, 'T'], [creatures, 'KeyX', false, 'x'], [creatures, 'KeyF', false, 'f'],
  ]) {
    const event = { key: 'Process', code, isComposing: true, keyCode: 229, shiftKey };
    assert.deepEqual(input(event, state), { kind: 'command', command: choose(action) });
    assert.equal(input({ ...event, shiftKey: !shiftKey }, state), null);
    assert.equal(input(event, { ...state, editing: true }), null);
    assert.equal(input(event, { ...state, list: { ...state.list, edit: {} } }), null);
    const guard = new KeyRepeatGuard();
    const opts = { allowImePhysical: true };
    assert.equal(guard.shouldIgnore(event, { ...scenario, ...state }, opts), false);
    assert(guard.shouldIgnore({ ...event, repeat: true }, { ...scenario, ...state }, opts));
    assert(guard.shouldIgnore({ ...event, repeat: true }, { ...scenario, mode: 'aim' }, opts));
  }
});

/// A delayed or malformed choice must never select another physical row,
/// including large identifiers whose decimal representation must survive.
test('V rejects stale, disabled, mismatched and imprecise row choices', () => {
  const choose = { cmd: 'choose', panel: 'listitems', row: 179, action: 'T' };
  const current = { id: 179, selected: true, enabled: true };
  const travel = (pick, row = current) => input('T', {
    mode: 'panel', map: false, list: { id: 'listitems', rows: [row], actions: [{ key: 'T', pick }] },
  });
  assert.deepEqual(travel(choose), { kind: 'command', command: choose });
  for (const pick of [undefined, { cmd: 'key', key: 'T' }, { ...choose, panel: 'look' },
    { ...choose, action: 't' }, { ...choose, row: 195 }, { ...choose, row: 0 }]) assert.equal(travel(pick), null);
  for (const bad of [{ selected: false }, { enabled: false }, { danger: true }]) {
    assert.equal(travel(choose, { ...current, ...bad }), null);
  }
  for (const id of [0, -1, null, 1.5, 2 ** 53, '179', '018446744073709551590', '18446744073709551616']) {
    assert.equal(travel({ ...choose, row: id }, { ...current, id }), null);
  }
});

test('movement mode choices follow the displayed BN row ids, including p and r', () => {
  const rows = ['r', 'w', 'c', 'p', '"'].map((key, i) => ({ cells: [key, 'title'], id: i + 1, enabled: true }));
  const menu = { map: false, mode: 'panel', list: { id: 'movement-mode', rows: [...rows].reverse() } };
  for (const row of rows) {
    assert.deepEqual(input(row.cells[0], menu), {
      kind: 'command', command: { cmd: 'choose', panel: 'movement-mode', row: row.id, action: '.' },
    });
  }
  rows[0].enabled = false;
  assert.equal(input('r', menu), null);
  assert.deepEqual(input('Enter', menu), press('enter'));
  assert.deepEqual(input('ArrowUp', menu), press('up'));
});

test('pickup quantity uses the number row while the keypad moves and letters cannot save or restart', () => {
  const pickup = { mode: 'nearby', map: false, inventory: { pickup: {} } };
  for (const key of 'pPrR820,fW') assert.deepEqual(input(key, pickup), action('pickup/key/' + key));
  assert.deepEqual(input({ key: '8', code: 'Numpad8' }, pickup), action('pickup/key/k'));
  assert.deepEqual(input('Enter', pickup), action('pickup/key/.'));
  assert.deepEqual(input({ key: 'Enter', repeat: true }, pickup), local('noop'));
  assert.deepEqual(input('Escape', pickup), press('esc'));
  assert.deepEqual(input('p', { ...pickup, editing: true }), char('p'));
});

/// In a free LOOK, selecting a position returns to the caller. Only an
/// adjacent action needs Enter to act on the current square.
test('LOOK confirmation exits without opening details or examining the player tile', () => {
  const look = { mode: 'panel', list: { id: 'look' } };
  for (const id of ['CONFIRM', 'QUIT']) {
    const keys = keyboardBindings(id, 'LOOK');
    assert(keys.length > 0, id);
    for (const key of keys) assert.deepEqual(input(domEvent(key), look), press('esc'), key);
  }
  assert.deepEqual(input({ key: 'Enter', repeat: true }, look), local('noop'));
  assert.deepEqual(input('Enter', { ...look, list: { id: 'examine' } }), char('.'));
  assert.deepEqual(input('Enter', { ...look, list: { id: 'zones' } }), char('.'));
  for (const key of ['.', '5']) assert.deepEqual(input(key, look), char('.'));
});

/// Check LOOK's actual BN bindings, keeping text and adjacent prompts independent.
test('LOOK owns fast scrolling, recentering, nearby lists and travel', () => {
  const look = { mode: 'panel', list: { id: 'look' } };
  for (const [id, expected] of [
    ['TOGGLE_FAST_SCROLL', char('f')], ['CENTER', char('0')], ['TRAVEL_TO', char('T')],
    ['LIST_ITEMS', char('v')], ['EXTENDED_DESCRIPTION', char('e')],
    ['toggle_pixel_minimap', local('toggle_minimap')],
  ]) {
    const keys = keyboardBindings(id, 'LOOK');
    assert.ok(keys.length > 0, id);
    for (const name of keys) {
      assert.deepEqual(input(domEvent(name), look), expected, id);
      assert.deepEqual(input(name, { ...look, editing: true }), char(name), id);
      assert.equal(input(name, { mode: 'panel', list: { id: 'examine' } }), null, id);
    }
  }
  assert.deepEqual(input({ key: 'Insert', code: 'Numpad0' }, look), char('0'));
  for (const key of ['f', 'V', 'N', 'T']) assert.deepEqual(input({ key, repeat: true }, look), local('noop'));
  for (const key of ['F', 'v', 't']) assert.equal(input(key, look), null, key);
  const description = { ...look, map: false, list: { id: 'look', rows: [...'cft'].map(shortcut => ({ shortcut })) } };
  for (const id of ['CREATURE', 'FURNITURE', 'TERRAIN']) {
    for (const key of keyboardBindings(id, 'EXTENDED_DESCRIPTION')) assert.deepEqual(input(key, description), char(key));
  }
  for (const key of ['V', 'T', '0', '/', 'e']) assert.equal(input(key, description), null, key);
  for (const key of ['Escape', 'Enter']) assert.deepEqual(input(key, description), press('esc'));
});

test('LOOK and TARGET zoom locally while the overmap, text and adjacent prompts own their own keys', () => {
  for (const key of ['z', 'Z']) {
    const zoom = local(key === 'z' ? 'zoom_in' : 'zoom_out');
    for (const mode of [{ mode: 'aim' }, { mode: 'panel', list: { id: 'look' } }]) {
      assert.deepEqual(input(key, mode), zoom);
      assert.deepEqual(input({ key: 'Process', code: 'KeyZ', isComposing: true, shiftKey: key === 'Z' }, mode), zoom);
    }
    assert.deepEqual(input(key, { map: false, mode: 'overmap' }), char(key));
    assert.deepEqual(input(key, { editing: true }), char(key));
    assert.equal(input(key, { mode: 'panel', list: { id: 'examine' } }), null);
  }
  assert.equal(input('e', { mode: 'panel', list: { id: 'examine' } }), null);
  const pick = { cmd: 'choose', panel: 'examine', row: 0, action: 'p' };
  const curtain = { map: false, mode: 'panel', list: { id: 'examine', actions: [{ key: 'p', pick }] } };
  assert.deepEqual(input('p', curtain), { kind: 'command', command: pick });
  assert.equal(input({ key: 'p', repeat: true }, curtain), null);
});

test('aim and square prompts keep their keys local and cannot trigger global save, quit or restart', () => {
  const aim = { mode: 'aim', actions: ['+', 'm'].map(key => ({ key, pick: { cmd: 'key', key } })) };
  for (const [id, key] of [
    ['NEXT_TARGET', ']'], ['PREV_TARGET', '['], ['FIRE', '.'], ['AIM', '+'], ['SWITCH_MODE', 'm'], ['CENTER', '0'],
  ]) {
    const source = keyboardBindings(id, 'TARGET');
    assert.ok(source.length > 0, id);
    for (const name of source) assert.deepEqual(input(domEvent(name), aim), char(key), name);
  }
  for (const key of ['p', 'P', 'R', 'a']) assert.equal(input(key, aim), null, key);
  for (const id of ['examine', 'peek', 'pickup']) {
    const select = { mode: 'panel', list: { id } };
    for (const key of ['.', '5', 'Enter']) assert.deepEqual(input(key, select), char('.'));
    for (const key of 'hjklbyun12346789') assert.deepEqual(input(key, select), char(key));
    assert.deepEqual(input('ArrowDown', select), press('down'));
    assert.deepEqual(input('Escape', select), press('esc'));
    for (const key of ['P', 'p', 'R', 'r', 'i', 'C', 's', 'V']) assert.equal(input(key, select), null, key);
  }
});

/// Throws and single-mode guns share TARGET's cursor but expose different
/// actions. Check both BN aliases without sending unsupported server keys.
test('TARGET only aims or switches mode when the current weapon offers it', () => {
  const target = keys => ({ mode: 'aim', actions: [...keys].map(key => ({ key, pick: { cmd: 'key', key } })) });
  const thrown = target('[]0.');
  const pistol = target('[]0+.');
  for (const id of ['AIM', 'SWITCH_MODE']) {
    const keys = keyboardBindings(id, 'TARGET');
    assert.ok(keys.length, id);
    for (const key of keys) {
      const event = domEvent(key);
      assert.equal(input(event, thrown), null, key);
      assert.equal(input(event, { mode: 'aim' }), null, key);
      assert.deepEqual(input(event, pistol), id === 'AIM' ? char('+') : null, key);
    }
  }
  for (const key of keyboardBindings('FIRE', 'TARGET')) assert.deepEqual(input(domEvent(key), thrown), char('.'));
  const stale = target('+m');
  for (const row of stale.actions) row.pick.key = '.';
  for (const key of '.5sF') assert.equal(input(key, stale), null);
});

// TARGET uses the same eight directions to move either the cursor or
// the view. Moving the view must never send a shot or change the cursor.
test('TARGET toggles view movement and target tracking independently of the F5 camera', () => {
  const aim = { ...scenario, mode: 'aim' };
  for (const [id, action] of [['TOGGLE_SNAP_TO_TARGET', 'aim_snap'], ['TOGGLE_MOVE_CURSOR_VIEW', 'aim_shift']]) {
    const [key] = keyboardBindings(id, 'TARGET');
    assert.deepEqual(input(key, aim), local(action));
    assert.deepEqual(input({ key, repeat: true }, aim), local('noop'));
  }
  const shifted = (key, projection) => translateDomKey({ key }, aim, { ...bn, shiftAimView: true, projection });
  for (const [i, digit] of [...'89632147'].entries()) {
    const key = 'kulnjbhy'[i];
    for (const physical of [key, digit]) {
      assert.deepEqual(shifted(physical, 'square'), local('aim_pan_' + digit));
      assert.deepEqual(shifted(physical, 'isometric'), local('aim_pan_' + '96321478'[i]));
    }
  }
  assert.deepEqual(shifted('0'), local('aim_center'));
  assert.deepEqual(shifted('PageDown'), char(']'));
  assert.deepEqual(shifted('z'), local('zoom_in'));
  assert.deepEqual(shifted('Escape'), press('esc'));
});

// Use the BN target bindings against real snapshot command shapes. Precise
// fire must bypass the save shortcut and the old cursor's 'a' still means west.
test('aim-and-shoot and switch ammo require the active sight to offer the action', () => {
  const aim = { mode: 'aim', actions: [] };
  for (const [id, wire] of [
    ['AIMED_SHOT', 'z'], ['CAREFUL_SHOT', 'c'], ['PRECISE_SHOT', 'p'], ['SWITCH_AMMO', 'o'],
  ]) {
    const keys = keyboardBindings(id, 'TARGET');
    assert.equal(keys.length, 1, id);
    const key = keys[0];
    assert.equal(input(key, aim), null);
    const pick = { cmd: 'key', key: wire };
    aim.actions.push({ key, pick });
    assert.deepEqual(input(domEvent(key), aim), { kind: 'command', command: pick });
    assert.deepEqual(input(key, { ...aim, aim: { blocked: true } }), key === 'o' ? { kind: 'command', command: pick } : null);
    assert.equal(input({ key, repeat: true }, aim), null);
    assert.equal(input(key.toUpperCase(), aim), null);
    assert.equal(input(key, { mode: 'aim', actions: [{ key: '.', label: 'Throw' }] }), null);
  }
  assert.equal(input('p', { mode: 'aim', actions: [{ key: 'p', pick: { cmd: 'save' } }] }), null);
  assert.deepEqual(input('h', aim), char('h'));
});

test('inventory item actions are case-sensitive, while slots and text editors keep their own keys', () => {
  const list = { mode: 'carried', map: false, item_action: 'inventory' };
  const item = { ...list, item_action: 'inventory_item' };
  for (const key of ['r', 'R', 'd', 'D', 'W', 'w', 'T', 'E', '=', 'a', 'f', 't']) {
    assert.deepEqual(input(key, item), char(key), key);
  }
  for (const key of ['p', 'P', 'r', 'R']) assert.equal(input(key, list), null);
  for (const key of ['q', 'Q', ' ']) assert.deepEqual(input(key, list), press('esc'));
  for (const key of ['q', 'Q', 'p', 'P', 'R', 'r', '?', '}', ' ']) {
    assert.deepEqual(input(key, { ...list, editing: true }), char(key));
  }
  const slots = { status: { slots: { selected: 0 } } };
  for (const key of ['P', 'L', 'p', 'l', '1', '4']) assert.deepEqual(input(key, slots), char(key));
  for (const key of ['q', 'Q', 'r', 'R', 't', 's', 'S', 'Tab']) assert.equal(input(key, slots), null, key);
  assert.deepEqual(input('F3', slots), local('toggle_slots'));
  assert.deepEqual(input('Escape', slots), press('esc'));
  assert.deepEqual(input('R', { hud: { finished: true } }), { kind: 'command', command: { cmd: 'restart' } });
  assert.equal(input('p', { hud: { finished: true } }), null);
  const route = { status: { route: { moving: false } } };
  assert.deepEqual(input('Enter', route), press('enter'));
  assert.deepEqual(input(' ', route), char(' '));
  assert.deepEqual(input('Escape', route), { kind: 'command', command: { cmd: 'stop' } });
});

test('Korean IME and NumLock preserve camera controls, movement, editing and question suppression', () => {
  const ime = { key: 'Process', code: 'KeyH', shiftKey: true, isComposing: true };
  assert.equal(resolveGameplayKey(ime), 'H');
  assert.deepEqual(input(ime), local('pan_left'));
  assert.deepEqual(input({ key: 'ㅗ', code: 'KeyH' }), char('h'));
  assert.equal(input(ime, { editing: true }), null);
  assert.equal(input(ime, { question: {} }), null);
  assert.deepEqual(input({ key: 'Home', code: 'Numpad7' }), char('7'));
  const guard = new KeyRepeatGuard();
  const allow = { allowImePhysical: true };
  for (const key of 'HJKL') assert.equal(guard.shouldIgnore({ key, repeat: true }, scenario, allow), false);
  assert.equal(guard.shouldIgnore({ ...ime, repeat: true }, scenario, allow), false);
  assert.equal(guard.shouldIgnore({ ...ime, repeat: true }, { ...scenario, question: {} }, allow), true);
  assert.equal(guard.shouldIgnore({ key: 's', repeat: true }, scenario, allow), true);
  assert.equal(guard.shouldIgnore({ key: 'H', repeat: true }, scenario), true);
});

test('O chooses a zone activity while Y edits zones and disabled tasks only show their reason', () => {
  assert.deepEqual(input('O'), panel('zone-activities'));
  assert.deepEqual(input('Y'), panel('zones'));
  const rows = [...'ofcmCPvVBDM'].map(key => ({ cells: [key], id: key.charCodeAt(0), enabled: true }));
  const shown = { map: false, mode: 'panel', list: { id: 'zone-activities', rows } };
  for (const row of rows) {
    assert.deepEqual(input(row.cells[0], shown),
      { kind: 'command', command: { cmd: 'choose', panel: 'zone-activities', row: row.id, action: '.' } });
  }
  rows[0].enabled = false;
  assert.deepEqual(input('o', shown),
    { kind: 'command', command: { cmd: 'choose', panel: 'zone-activities', row: rows[0].id, action: ' ' } });
});


test('the zone manager only dispatches current BN shortcuts and never saves or restarts', () => {
  const keys = { A: 'a', R: 'x', E: 'e', D: 'd', '+': 'u', '-': 'n', S: 'f', O: 'o', G: 'g', M: 'm' };
  const list = { id: 'zones', actions: Object.values(keys).map(key => ({ key })) };
  const menu = { map: false, mode: 'panel', list };
  for (const [key, cmd] of Object.entries(keys)) {
    assert.deepEqual(input(key, menu), char(cmd));
    assert.deepEqual(input(key.toLowerCase(), menu), char(cmd));
  }
  list.actions = [{ key: 'a' }];
  for (const key of ['R', 'r', 'D', 'E', 'n', 'x', 'f', 'S']) assert.equal(input(key, menu), null);
  list.actions = [{ key: '.' }];
  list.rows = [{ cells: ['2', 'Edit type'], id: 2, enabled: true }];
  assert.deepEqual(input('2', menu), { kind: 'command', command: { cmd: 'choose', panel: 'zones', row: 2, action: '.' } });
  assert.deepEqual(input('R', { ...menu, editing: true }), char('R'));
});

test('construction tabs and placement use their own keys without restarting or building on a repeat', () => {
  const list = {
    map: false, mode: 'homestead',
    actions: ['*', ';', 'r', '[', ']'].map(key => ({ key })),
  };
  assert.deepEqual(input('*'), action('construct'));
  for (const [key, value] of [
    ['Tab', ']'], ['ArrowRight', ']'], ['ArrowLeft', '['], ['ArrowUp', 'k'], ['ArrowDown', 'j'],
    ['*', '*'], [';', ';'], ['r', '!'], ['R', '!'], ['f', '/'], ['F', '/'], ['/', '/'],
    ['PageUp', 'a'], ['PageDown', 'd'],
  ]) assert.deepEqual(input(key, list), char(value), key);
  assert.deepEqual(input({ key: 'Tab', shiftKey: true }, list), char('['));
  assert.deepEqual(input('Enter', list), press('enter'));
  assert.deepEqual(input('r', { ...list, editing: true }), char('r'));
  const placing = { ...list, actions: ['8', '9', '1'].map(key => ({ key })) };
  assert.deepEqual(input('ArrowUp', placing), press('up'));
  assert.deepEqual(input('b', placing), char('b'));
  assert.deepEqual(input('Escape', placing), press('esc'));
  for (const key of ['r', 'Enter', ';', '*']) assert.equal(input(key, placing), null);
  assert.equal(input({ key: 'ArrowUp', repeat: true }, placing), null);
});

// Use the real AUTO_PICKUP context so the manager distinguishes the
// global switch from a row's enabled bit and the rule test from removal.
test('auto pickup manager dispatches advertised BN actions only once', () => {
  const keys = {
    SWITCH_AUTO_PICKUP_OPTION: 'o', ADD_RULE: 'a', REMOVE_RULE: 'x', COPY_RULE: 'c', SWAP_RULE_GLOBAL_CHAR: 'g',
    ENABLE_RULE: 'e', DISABLE_RULE: 'd', MOVE_RULE_UP: 'u', MOVE_RULE_DOWN: 'n', TEST_RULE: 'v',
  };
  const actions = Object.values(keys).map(key => ({
    key, pick: { cmd: 'choose', panel: 'pickup-rules', row: key === 'o' || key === 'a' ? 0 : 2, action: key },
  }));
  const state = { map: false, mode: 'panel', list: { id: 'pickup-rules', actions } };
  for (const [id, target] of Object.entries(keys)) {
    const aliases = keyboardBindings(id, 'AUTO_PICKUP');
    assert(aliases.length, id);
    const pick = actions.find(item => item.key === target).pick;
    for (const key of aliases) {
      assert.deepEqual(input(key, state), { kind: 'command', command: pick }, id + key);
      assert.deepEqual(input({ key, repeat: true }, state), local('noop'));
    }
  }
  for (const key of 'xunvo') assert.equal(input(key, state), null);
  const empty = { ...state, list: { ...state.list, actions: actions.slice(0, 2) } };
  for (const key of 'rRcCmMtTeEdD+-') assert.equal(input(key, empty), null);
  for (const actions of [[], [{ key: '.' }]]) {
    const child = { ...state, list: { ...state.list, actions } };
    for (const key of 'sSrR') assert.equal(input(key, child), null);
  }
  assert.deepEqual(input('s', { ...state, editing: true }), char('s'));
  assert.deepEqual(input('s', { ...state, list: { id: 'safe_mode' } }), char('t'));
});

/// TARGET has no ordinary reload or unload shortcut. Internal aliases for
/// reloading, reading and confirming must not escape an item action menu. The
/// page keys of that menu move the information, Right confirms, and a held key
/// does not run another action.
test('BN target and inventory prompts cannot invoke internal action letters', () => {
  const aim = { mode: 'aim', actions: [{ key: ':' }, { key: '-' }] };
  const item = { mode: 'carried', map: false, item_action: 'inventory_item' };
  for (const key of ['r', 'U', ':', '-']) assert.equal(input(key, aim), null, key);
  for (const key of ['b', ':', '.']) {
    assert.equal(input(key, item), null, key);
    assert.deepEqual(input(key, { ...item, editing: true }), char(key));
  }
  for (const action of ['RELOAD', 'READ', 'UNLOAD']) {
    for (const key of keyboardBindings(action, 'INVENTORY_ITEM')) {
      assert.deepEqual(input(key, item), char(key));
    }
  }
  assert.deepEqual(input('Enter', item), press('enter'));
  assert.deepEqual(input('ArrowLeft', item), press('esc'));
  assert.deepEqual(input('ArrowRight', item), press('enter'));
  assert.deepEqual(input('PageUp', item), local('info_up'));
  assert.deepEqual(input('PageDown', item), local('info_down'));
  for (const key of ['+', '-', 'c']) assert.deepEqual(input(key, item), char(key));
  for (const key of ['Enter', 'ArrowRight', 'd']) {
    assert.deepEqual(input({ key, repeat: true }, item), local('noop'), key);
  }
  assert.deepEqual(input('r'), action('reload_item'));
  assert.deepEqual(input('U'), action('unload'));
});

/// The three retry letters use their displayed case and row even after
/// filtering. A held key must not act again when the next screen arrives.
test('sleep retry shortcuts choose visible answers by case and ignore repeats', () => {
  const id = 'sleep-question';
  const rows = ['S', 'c', 'C'].map((key, i) => ({
    id: i + 1, enabled: true, selected: i === 1, cells: [key, 'Answer'],
    command: { cmd: 'choose', panel: id, row: i + 1, action: '.' },
  }));
  const state = { ...scenario, mode: 'panel', map: false, list: { id, rows } };
  const send = (key, snapshot = state, repeat = false) =>
    translateDomKey({ key, repeat }, snapshot, { keymap: 'bn' });
  for (const row of rows) {
    const key = row.cells[0];
    assert.deepEqual(send(key).command, row.command);
    assert.equal(send(key, state, true), null);
    const filtered = rows.filter(other => other !== row);
    assert.equal(send(key, { ...state, list: { id, rows: filtered } }), null);
    assert.equal(send(key, { ...state, list: { id, rows: [{ ...row, enabled: false }] } }), null);
    assert.deepEqual(send(key, { ...state, editing: true }).command, { cmd: 'press', key: { char: key } });
    assert.deepEqual(send(key, { ...state, question: { kind: 'restart' } }).command, { cmd: 'answer', yes: false });
    const guard = new KeyRepeatGuard();
    const opts = { allowImePhysical: true };
    const code = 'Key' + key.toUpperCase();
    assert.equal(guard.shouldIgnore({ key, code }, state, opts), false);
    assert(guard.shouldIgnore({ key: key.toLowerCase(), code, repeat: true }, scenario, opts));
  }
  for (const key of ['s', 'a']) {
    assert.deepEqual(send(key).command, { cmd: 'press', key: { char: key } });
  }
});

/// Chat and emotes use their own letters, including q to select an emote.
/// Only a currently offered row may run, never a legacy save or restart key.
test('C opens the chat menu with case-sensitive actions and no map shortcuts', () => {
  assert.deepEqual(input('C'), panel('chat'));
  const row = (shortcut, id, enabled = true) => ({
    shortcut, id, enabled,
    command: { cmd: 'choose', panel: 'chat', row: id, action: '.' },
  });
  const rows = [...'tabOEwGDrqjkp'].map((key, i) => row(key, i + 1));
  const chat = { mode: 'panel', map: false, list: { id: 'chat', rows } };
  for (const entry of rows) {
    assert.deepEqual(input(entry.shortcut, chat), { kind: 'command', command: entry.command });
    assert.equal(input({ key: entry.shortcut, repeat: true }, chat), null);
  }
  for (const key of ['.', 'R', 'P', 'g', 'e']) assert.equal(input(key, chat), null);
  assert.deepEqual(input('ArrowDown', chat), press('down'));
  assert.deepEqual(input('Escape', chat), press('esc'));
  assert.deepEqual(input('Enter', chat), press('enter'));
  assert.deepEqual(input('q', { ...chat, editing: true }), char('q'));
  const other = row('a', 3);
  other.command.row = 5;
  const stale = { ...chat, list: { id: 'chat', rows: [other, row('b', 4, false)] } };
  for (const key of ['a', 'b', 't', 'p', 'r']) assert.equal(input(key, stale), null);
});
