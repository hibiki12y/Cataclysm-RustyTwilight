import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
  defaultPreferences, KeyRepeatGuard, loadPreferences, nextZoom, PREFS_STORAGE_KEY, rebindGameplay,
  resolveEffectiveRole, resolveWatcherKeyAction, savePreferences,
  targetWheelCommand, translateDomKey, zoomPixels,
} from '../protocol.js';
import { MapRenderer } from '../renderer.js';

// Each repeated keydown advances exactly one step. Gameplay remapping
// applies on the map only and must not make an unrelated action repeat.
test('held BN zoom respects local contexts, Korean key events and remapped actions', () => {
  const map = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  const guard = new KeyRepeatGuard();
  const bindings = rebindGameplay({}, 'zoom_in', 'e').bindings;
  const held = (snapshot, event, keys) => {
    const input = { ...event, repeat: true };
    if (guard.shouldIgnore(input, snapshot, { allowImePhysical: true, bindings: keys })) return null;
    return translateDomKey(input, snapshot, { keymap: 'bn', bindings: keys });
  };
  const ime = { key: 'Process', code: 'KeyZ', isComposing: true };
  for (const state of [map, { ...map, mode: 'aim' }, { ...map, mode: 'panel', list: { id: 'look' } }]) {
    let index = 2;
    for (const width of [64, 128, 8, 16, 32]) {
      const action = held(state, ime);
      assert.deepEqual(action, { kind: 'local', action: 'zoom_in' });
      index = nextZoom(index, 1, 1);
      assert.equal(zoomPixels(null, index), width);
    }
    assert.equal(held(state, { ...ime, shiftKey: true }).action, 'zoom_out');
  }
  assert.equal(held(map, { key: 'e' }, bindings).action, 'zoom_in');
  assert.equal(held(map, { key: 'z' }, bindings), null);
  const chord = rebindGameplay({}, 'zoom_out', 'Ctrl+P').bindings;
  assert.equal(held(map, { key: 'p', ctrlKey: true }, chord).action, 'zoom_out');
  assert.equal(held(map, { key: 'p' }, chord), null);
  assert.equal(held(map, { key: 'Z' }, chord), null);
  assert.equal(held({ ...map, mode: 'aim' }, { key: 'z' }, bindings).action, 'zoom_in');
  assert.equal(held({ ...map, mode: 'overmap', map: false }, { key: 'Z' }).command.key.char, 'Z');
  for (const state of [
    { ...map, mode: 'panel', map: false, list: { id: 'examine' } },
    { ...map, mode: 'panel', list: { id: 'pickup' } }, { ...map, editing: true }, { ...map, question: {} },
  ]) assert.equal(held(state, { key: 'z' }), null);
});

// A spectator can keep zooming with a Korean keyboard without repeating
// menus or claiming a browser shortcut, a prompt or a text editor.
test('BN spectators accept held and Korean zoom keys only on an available map', () => {
  const map = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  for (const [key, shiftKey, action] of [['z', false, 'zoom_in'], ['Z', true, 'zoom_out']]) {
    const press = { key, code: 'KeyZ', shiftKey };
    const ime = { ...press, key: 'Process', isComposing: true };
    assert.equal(resolveWatcherKeyAction(press, { map: true }), action);
    assert.equal(resolveWatcherKeyAction(press, map, 'crt'), action);
    assert.equal(resolveWatcherKeyAction({ ...press, repeat: true }, map, 'crt'), null);
    assert.equal(resolveWatcherKeyAction(ime, map, 'crt'), null);
    for (const event of [press, { ...press, repeat: true }, ime, { ...ime, repeat: true },
      { ...press, key: 'ㅋ' }, { ...press, key: 'Process' }]) {
      for (const state of [map, { ...map, mode: 'aim' }, { ...map, mode: 'panel', list: { id: 'look' } }]) {
        assert.equal(resolveWatcherKeyAction(event, state, 'bn'), action);
      }
      for (const change of [
        { map: false }, { editing: true }, { question: {} }, { lesson: {} },
        { status: { slots: { selected: 0 } } }, { mode: 'panel', list: { id: 'pickup' } },
        { actions: [{ key: 'y', pick: { cmd: 'key', key: 'y' } }] },
      ]) assert.equal(resolveWatcherKeyAction(event, { ...map, ...change }, 'bn'), null);
      for (const modifier of ['altKey', 'ctrlKey', 'metaKey']) {
        assert.equal(resolveWatcherKeyAction({ ...event, [modifier]: true }, map, 'bn'), null);
      }
    }
  }
  for (const key of ['F1', 'F2', 'F5', 'F6', 'Home', '?', 'P', '}', 'Escape']) {
    assert.equal(resolveWatcherKeyAction({ key, repeat: true }, map, 'bn'), null);
  }
  assert.equal(resolveWatcherKeyAction({ key: 'Process', code: 'KeyP', isComposing: true, shiftKey: true }, map, 'bn'), null);
});

// Match both halves of each shipped TARGET binding. The watcher and
// trackpad paths must keep zoom local without moving the player's sights.
test('only a BN player aiming with the wheel cycles targets', () => {
  const source = new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url);
  const bindings = JSON.parse(readFileSync(source, 'utf8'));
  const aim = { mode: 'aim', map: true, overmap_mini: { kind: 'scenario' } };
  const player = { role: 'player', keymap: 'bn' };
  for (const [id, wheel, deltaY, page, key] of [
    ['PREV_TARGET', 'SCROLL_UP', -100, 'PPAGE', 'PageUp'],
    ['NEXT_TARGET', 'SCROLL_DOWN', 100, 'NPAGE', 'PageDown'],
  ]) {
    const row = bindings.find(b => b.category === 'TARGET' && b.id === id);
    assert(row.bindings.some(b => b.input_method === 'mouse' && b.key === wheel), id);
    assert(row.bindings.some(b => b.input_method === 'keyboard' && b.key === page), id);
    const expected = translateDomKey({ key }, aim, player);
    assert.equal(expected.kind, 'command');
    assert.deepEqual(targetWheelCommand({ deltaY }, aim, player), expected.command);
    assert.equal(targetWheelCommand({ deltaY, ctrlKey: true }, aim, player), null);
    assert.equal(targetWheelCommand({ deltaY }, aim, { ...player, role: 'watch' }), null);
    assert.equal(targetWheelCommand({ deltaY }, aim, { ...player, keymap: 'crt' }), null);
    assert.equal(targetWheelCommand({ deltaY }, { ...aim, mode: 'move' }, player), null);
    assert.equal(targetWheelCommand({ deltaY }, { ...aim, overmap_mini: null }, player), null);
  }
  assert.equal(targetWheelCommand({ deltaY: 0 }, aim, player), null);
});

function preferences() {
  const records = new Map();
  return {
    getItem: key => records.get(key) ?? null,
    setItem: (key, value) => records.set(key, value),
  };
}

// A camera change is local to one TARGET session. Toggling tracking off
// freezes the last center, and closing TARGET restores the original pan.
test('TARGET keeps the survivor centered until snap is enabled and restores the map after zoom', () => {
  const player = { at: { x: 48, y: 45 } };
  const scene = { zone: 'bn/start', window: { origin: [0, 0] }, player, width: 240, height: 240 };
  const renderer = new MapRenderer({ getContext: () => ({}) });
  renderer.trackCamera(scene, false, 0);
  renderer.pan = [-32, 0];
  renderer.setLooking(true, 32);
  scene.focus = { x: 54, y: 41 };
  renderer.setAiming(scene, false);
  renderer.trackCamera(scene, false, 1);
  assert.deepEqual(renderer.pan, [-32, 0]);
  assert.deepEqual(renderer.aimView.center, player.at);
  renderer.moveAimView('aim_snap', scene);
  assert.deepEqual(renderer.pan, [0, 0]);
  assert.deepEqual(renderer.aimView.center, scene.focus);
  scene.focus = { x: 45, y: 42 };
  renderer.setAiming(scene, false);
  assert.deepEqual(renderer.aimView.center, scene.focus);
  renderer.moveAimView('aim_shift', scene);
  scene.focus = { x: 52, y: 43 };
  renderer.setAiming(scene, false);
  assert.deepEqual(renderer.aimView.center, { x: 45, y: 42 });
  renderer.moveAimView('aim_pan_9', scene);
  assert.deepEqual(renderer.aimView.center, { x: 46, y: 41 });
  renderer.moveAimView('aim_center', scene);
  assert.deepEqual(renderer.aimView.center, player.at);
  renderer.setLooking(false, 64);
  renderer.setAiming(null, false);
  renderer.trackCamera({ ...scene, focus: null }, false, 2);
  assert.deepEqual(renderer.pan, [-64, 0]);
  assert.equal(renderer.aimView, null);
});

// Old widths were absolute pixels. Check real tile metadata so migration
// keeps a user's chosen size even on the smaller and pixel-scaled sets.
test('legacy zoom picks the closest available width on the saved tileset exactly once', () => {
  for (const [tileset, zoom, expected] of [
    ['MSX++UnDeadPeopleEdition', 1, 32], ['MSX++UnDeadPeopleEdition', 4, 32],
    ['HoderTileset', 2, 32], ['ChestHole16Tileset', 6, 64],
    ['RetroDaysTileset', 0, 20], ['RetroDays+Tileset', 3, 40], ['BrownLikeBears', 5, 40],
    ['ASCIITileset', 0, 20], ['ASCIITileset', 6, 40], ['HitButton_iso', 6, 64],
  ]) {
    const config = new URL(`../../../../gfx/${tileset}/tile_config.json`, import.meta.url);
    const [info] = JSON.parse(readFileSync(config, 'utf8')).tile_info;
    const storage = preferences();
    storage.setItem(PREFS_STORAGE_KEY, JSON.stringify({ tileset, zoom, language: 'en' }));
    const prefs = loadPreferences(storage);
    assert.equal(zoomPixels({ baseWidth: info.width, pixelScale: info.pixelscale }, prefs.zoom), expected, tileset);
    assert.equal(prefs.language, 'en');
    savePreferences(storage, prefs);
    assert.deepEqual(loadPreferences(storage), prefs);
  }
});

// Two tabs can share an origin. A server downgrade must select the same
// private preferences as a watch link without overwriting the player.
test('watcher preferences survive reload independently of the player', () => {
  const storage = preferences();
  const player = { ...defaultPreferences(), zoom: 6, zoom_steps: 2, language: 'ko' };
  savePreferences(storage, player);
  const role = resolveEffectiveRole('player', 'watch');
  assert.deepEqual(loadPreferences(storage, role), defaultPreferences());
  const watcher = { ...defaultPreferences(), zoom: 0, language: 'en', fixed_camera: true };
  savePreferences(storage, watcher, role);
  assert.deepEqual(loadPreferences(storage), player);
  savePreferences(storage, { ...player, zoom: 4 });
  assert.deepEqual(loadPreferences(storage, 'watch'), watcher);
});

// Leaving LOOK restores the previous map square in both camera modes,
// including after zooming and changing projection while inspecting a tile.
test('LOOK restores the original offset in the new projection and zoom', () => {
  for (const fixed of [true, false]) {
    const renderer = new MapRenderer({ getContext: () => ({}) });
    const at = { x: 40, y: 50 };
    const scene = { zone: 'bn/start', window: { origin: [0, 0] }, player: { at } };
    renderer.trackCamera(scene, fixed, 0);
    renderer.pan = [32, 0];
    renderer.setLooking(true, 32);
    renderer.trackCamera({ ...scene, focus: { x: 44, y: 55 } }, fixed, 1);
    renderer.centerCamera();
    renderer.setLooking(true, 64);
    renderer.setAtlas({ projection: 'isometric', baseWidth: 32 }, 3);
    renderer.setLooking(false, 64);
    renderer.trackCamera(scene, fixed, 2);
    assert.deepEqual(renderer.anchor, at);
    assert.deepEqual(renderer.pan, [32, -16]);
    assert.deepEqual(renderer.lastFocus, at);

    renderer.setLooking(true, 64);
    renderer.resetMemory();
    renderer.setLooking(false, 64);
    assert.deepEqual(renderer.pan, [0, 0], 'a reconnect must discard the previous camera');
    assert.equal(renderer.anchor, null);
  }
});
