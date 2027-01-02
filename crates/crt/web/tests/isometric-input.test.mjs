import assert from 'node:assert/strict';
import test from 'node:test';
import { pointedLookCommand, translateDomKey } from '../protocol.js';
import { projectionOffset } from '../renderer.js';

const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
const panel = id => ({ mode: 'panel', list: { id } });
const actions = keys => [...keys].map(key => ({ key }));
const press = key => ({ kind: 'command', command: { cmd: 'press', key } });
const char = char => press({ char });
const input = (key, state = {}, projection = 'isometric') => translateDomKey(
  typeof key === 'string' ? { key } : key, { ...scenario, ...state }, { keymap: 'bn', projection },
);

/// Use the renderer to check where the server's world step appears on the
/// screen, including number keys, both NumLock states and IME fallback.
test('all eight BN movement directions follow the visible isometric axes', () => {
  const delta = digit => [(digit - 1) % 3 - 1, 1 - Math.floor((digit - 1) / 3)];
  for (const [digit, vi, numOff, world] of [
    ['8', 'k', 'ArrowUp', '9'], ['9', 'u', 'PageUp', '6'],
    ['6', 'l', 'ArrowRight', '3'], ['3', 'n', 'PageDown', '2'],
    ['2', 'j', 'ArrowDown', '1'], ['1', 'b', 'End', '4'],
    ['4', 'h', 'ArrowLeft', '7'], ['7', 'y', 'Home', '8'],
  ]) {
    const code = 'Numpad' + digit;
    const events = [
      { key: digit, code: 'Digit' + digit }, { key: digit, code }, { key: numOff, code },
      { key: vi }, { key: 'Process', code: 'Key' + vi.toUpperCase(), isComposing: true },
    ];
    if (numOff.startsWith('Arrow')) events.push({ key: numOff });
    for (const event of events) {
      assert.deepEqual(input(event), char(world), JSON.stringify(event));
      assert.deepEqual(input(event, {}, 'square'), translateDomKey(event, scenario, { keymap: 'bn' }));
    }
    assert.deepEqual(projectionOffset('isometric', 32, ...delta(world)).map(Math.sign), delta(digit));
  }
});

/// Looking, aiming, interacting and choosing an adjacent square use the
/// same local coordinates even when an item menu covers the terrain.
test('local prompts rotate once and follow tileset changes while open', () => {
  for (const state of [
    ...['aim', 'open', 'close', 'reach'].map(mode => ({ mode })),
    ...['look', 'examine', 'pickup', 'peek', 'jump', 'smash', 'zones', 'item-actions'].map(panel),
    { mode: 'homestead', map: false, construction: { placing: true } },
    { mode: 'homestead', map: false, actions: actions('19') },
    ...['carried', 'nearby'].map(mode => ({ mode, map: false, scrollable: false, actions: actions('78946123') })),
  ]) {
    assert.deepEqual(input('ArrowUp', state), char('9'), JSON.stringify(state));
    assert.deepEqual(input('ArrowUp', state, 'square'), press('up'));
    assert.deepEqual(input('h', state), char('7'));
    assert.deepEqual(input('Escape', state), press('esc'));
  }
  const scene = { width: 40, height: 40, floor: 0, focus: { x: 3, y: 8 }, window: { origin: [120, 240] } };
  const look = { ...scenario, ...panel('look'), scene };
  assert.deepEqual(pointedLookCommand(look, 'player', { x: 8, y: 9 }, input('ArrowUp', look).command),
    { cmd: 'look_at', origin: [120, 240, 0], at: [8, 9], key: '9' });
  assert.deepEqual(input('PageUp', look), char('<'));
  assert.deepEqual(input('5', look), char('.'));
  assert.deepEqual(input('5', { mode: 'aim', actions: [{ key: '+', pick: { cmd: 'key', key: '+' } }] }), char('+'));
  assert.deepEqual(input('PageUp', { mode: 'aim' }), char('['));
});

/// Steering and the overmap have their own axes. Lists, quantities, and
/// text or confirmation prompts must keep their ordinary keys as well.
test('isometric tiles leave driving, menus, answers and camera commands unchanged', () => {
  for (const state of [
    { hud: { pace: { by: 'driving' } } }, { mode: 'overmap', map: false },
    { ...panel('examine'), map: false }, { ...panel('armor-layers'), map: false },
    { mode: 'carried', map: false, scrollable: true, item_action: 'drop_adj' },
    { mode: 'carried', map: false, scrollable: false, actions: actions('0123456789.') },
    { mode: 'nearby', map: false, inventory: { pickup: {} } },
    { mode: 'homestead', map: false, actions: actions('*;[]') },
    { editing: true }, { question: {} }, { status: { slots: { selected: 1 } } },
    { actions: actions('yn').map(({ key }) => ({ key, pick: { cmd: 'key', key } })) },
  ]) {
    for (const key of ['ArrowUp', 'k', '8', 'y', 'n', '5', { key: 'ArrowUp', code: 'Numpad8' }]) {
      assert.deepEqual(input(key, state), input(key, state, 'square'), JSON.stringify({ state, key }));
    }
  }
  for (const key of ['K', 'J', 'H', 'L', '5', '.', 'PageUp', 'PageDown', 'Enter']) {
    assert.deepEqual(input(key), input(key, {}, 'square'));
  }
  assert.deepEqual(translateDomKey({ key: 'ArrowUp' }, scenario, { keymap: 'crt', projection: 'isometric' }), press('up'));
});

/// Non-scenario worlds (campaign, survival/valley, imported BN saves and
/// tutorial snapshots without overmap_mini) render the same isometric axes
/// in HitButton_iso and must rotate all eight BN movement inputs identically.
test('non-scenario worlds rotate all eight BN movement directions in isometric projection', () => {
  const nonScenarioWorlds = [
    ['campaign', { map: true, mode: 'move', overmap_mini: { kind: 'campaign' } }],
    ['valley', { map: true, mode: 'move', overmap_mini: { kind: 'valley' } }],
    ['bn', { map: true, mode: 'move', overmap_mini: { kind: 'bn' } }],
    ['tutorial', { map: true, mode: 'move' }],
  ];
  const delta = digit => [(digit - 1) % 3 - 1, 1 - Math.floor((digit - 1) / 3)];
  for (const [label, base] of nonScenarioWorlds) {
    for (const [digit, vi, numOff, world] of [
      ['8', 'k', 'ArrowUp', '9'], ['9', 'u', 'PageUp', '6'],
      ['6', 'l', 'ArrowRight', '3'], ['3', 'n', 'PageDown', '2'],
      ['2', 'j', 'ArrowDown', '1'], ['1', 'b', 'End', '4'],
      ['4', 'h', 'ArrowLeft', '7'], ['7', 'y', 'Home', '8'],
    ]) {
      const code = 'Numpad' + digit;
      const events = [
        { key: digit, code: 'Digit' + digit },
        { key: digit, code, location: 3 },
        { key: numOff, code },
        { key: vi },
        { key: 'Process', code: 'Key' + vi.toUpperCase(), isComposing: true },
      ];
      if (numOff.startsWith('Arrow')) events.push({ key: numOff });
      for (const event of events) {
        assert.deepEqual(
          translateDomKey(event, base, { keymap: 'bn', projection: 'isometric' }),
          char(world),
          `${label} ${JSON.stringify(event)}`,
        );
        assert.deepEqual(
          translateDomKey(event, base, { keymap: 'bn', projection: 'square' }),
          translateDomKey(event, base, { keymap: 'bn' }),
          `${label} square ${JSON.stringify(event)}`,
        );
      }
      assert.deepEqual(projectionOffset('isometric', 32, ...delta(world)).map(Math.sign), delta(digit));
    }
    // CRT keymap stays unrotated even on isometric tilesets.
    assert.deepEqual(
      translateDomKey({ key: 'ArrowUp' }, base, { keymap: 'crt', projection: 'isometric' }),
      press('up'),
      `${label} crt keymap`,
    );
    // Plain non-numpad Home still centers the camera.
    assert.deepEqual(
      translateDomKey({ key: 'Home', code: 'Home' }, base, { keymap: 'bn', projection: 'isometric' }),
      { kind: 'local', action: 'center_camera' },
      `${label} Home`,
    );
  }
});

/// Aiming, looking, interacting and local direction prompts outside scenario
/// worlds must rotate in isometric projection while preserving square input.
test('non-scenario local prompts rotate in isometric projection', () => {
  const worlds = [
    { map: true, mode: 'move', overmap_mini: { kind: 'campaign' } },
    { map: true, mode: 'move', overmap_mini: { kind: 'valley' } },
    { map: true, mode: 'move', overmap_mini: { kind: 'bn' } },
    { map: true, mode: 'move' },
  ];
  const promptStates = [
    ...['aim', 'open', 'close', 'reach'].map(mode => ({ mode })),
    ...['look', 'examine', 'pickup', 'peek', 'jump', 'smash', 'zones', 'item-actions'].map(panel),
    { mode: 'homestead', map: false, construction: { placing: true } },
    { mode: 'homestead', map: false, actions: actions('19') },
    ...['carried', 'nearby'].map(mode => ({ mode, map: false, scrollable: false, actions: actions('78946123') })),
  ];
  for (const base of worlds) {
    for (const state of promptStates) {
      const snap = { ...base, ...state };
      assert.deepEqual(
        translateDomKey({ key: 'ArrowRight' }, snap, { keymap: 'bn', projection: 'isometric' }),
        char('3'),
        JSON.stringify(snap),
      );
      assert.deepEqual(
        translateDomKey({ key: 'ArrowUp' }, snap, { keymap: 'bn', projection: 'isometric' }),
        char('9'),
        JSON.stringify(snap),
      );
      assert.deepEqual(
        translateDomKey({ key: 'ArrowUp' }, snap, { keymap: 'bn', projection: 'square' }),
        press('up'),
        JSON.stringify(snap),
      );
      assert.deepEqual(
        translateDomKey({ key: 'h' }, snap, { keymap: 'bn', projection: 'isometric' }),
        char('7'),
        JSON.stringify(snap),
      );
      assert.deepEqual(
        translateDomKey({ key: 'Escape' }, snap, { keymap: 'bn', projection: 'isometric' }),
        press('esc'),
        JSON.stringify(snap),
      );
    }
  }
  const scene = { width: 40, height: 40, floor: 0, focus: { x: 3, y: 8 }, window: { origin: [120, 240] } };
  const look = { map: true, overmap_mini: { kind: 'campaign' }, ...panel('look'), scene };
  const rotated = translateDomKey({ key: 'ArrowUp' }, look, { keymap: 'bn', projection: 'isometric' });
  assert.deepEqual(
    pointedLookCommand(look, 'player', { x: 8, y: 9 }, rotated.command),
    { cmd: 'look_at', origin: [120, 240, 0], at: [8, 9], key: '9' },
  );
});

/// Outside scenario worlds, driving, overmap, non-map panels, text editing,
/// questions, slot pickers, menus and non-directional keys stay unrotated.
test('non-scenario driving, overmap, modals, editing and non-directional keys stay unrotated', () => {
  const worlds = [
    { map: true, mode: 'move', overmap_mini: { kind: 'campaign' } },
    { map: true, mode: 'move', overmap_mini: { kind: 'valley' } },
    { map: true, mode: 'move', overmap_mini: { kind: 'bn' } },
    { map: true, mode: 'move' },
  ];
  const unrotatedStates = [
    { hud: { pace: { by: 'driving' } } },
    { status: { vehicle: { driving: true } } },
    { hud: { finished: true } },
    { list: { id: 'wait' } },
    { mode: 'overmap', map: false },
    { mode: 'open', map: false },
    { mode: 'close', map: false },
    { mode: 'rest', map: false },
    { mode: 'crafting', map: false },
    { mode: 'community', map: false },
    { mode: 'mobility', map: false },
    { ...panel('examine'), map: false },
    { ...panel('armor-layers'), map: false },
    { ...panel('wait'), map: false },
    { ...panel('sleep'), map: false },
    { mode: 'carried', map: false, scrollable: true, item_action: 'drop_adj' },
    { mode: 'carried', map: false, scrollable: false, actions: actions('0123456789.') },
    { mode: 'nearby', map: false, inventory: { pickup: {} } },
    { mode: 'homestead', map: false, actions: actions('*;[]') },
    { editing: true },
    { question: {} },
    { status: { slots: { selected: 1 } } },
    { actions: actions('yn').map(({ key }) => ({ key, pick: { cmd: 'key', key } })) },
  ];
  for (const base of worlds) {
    for (const state of unrotatedStates) {
      const snap = { ...base, ...state };
      for (const key of ['ArrowUp', 'ArrowRight', 'k', 'l', '8', '6', 'y', 'n', '5', { key: 'ArrowUp', code: 'Numpad8' }]) {
        const event = typeof key === 'string' ? { key } : key;
        assert.deepEqual(
          translateDomKey(event, snap, { keymap: 'bn', projection: 'isometric' }),
          translateDomKey(event, snap, { keymap: 'bn', projection: 'square' }),
          JSON.stringify({ snap, event }),
        );
      }
    }
    for (const key of ['K', 'J', 'H', 'L', '5', '.', 'PageUp', 'PageDown', 'Enter', 'Escape', 'i', 'g', 'x', 'z', 'Z']) {
      assert.deepEqual(
        translateDomKey({ key }, base, { keymap: 'bn', projection: 'isometric' }),
        translateDomKey({ key }, base, { keymap: 'bn', projection: 'square' }),
        JSON.stringify({ base, key }),
      );
    }
  }
});
