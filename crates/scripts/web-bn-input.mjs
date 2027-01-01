// Exercise the browser's actual key listeners, menu stack, camera and server
// dispatch on the English evacuee start in check-web-creation.mjs.
import assert from 'node:assert/strict';
import { DEFAULT_EDGE_SCROLL, PREFS_STORAGE_KEY } from '../crt/web/protocol.js';
import { chartSprites, waitFor } from './web-browser.mjs';
import { checkBnTransfer } from './web-bn-transfer.mjs';

// Sample the player and surrounding ground after the scheduled canvas draw.
// The camera must move independently of the player and return to its origin.
async function centerPixels(page) {
  return page.locator('#map-canvas').evaluate(async canvas => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const x = Math.floor(canvas.width / 2) - 48;
    const y = Math.floor(canvas.height / 2) - 48;
    const pixels = canvas.getContext('2d').getImageData(x, y, 96, 96).data;
    return new Uint32Array(pixels.buffer).reduce((sum, pixel) => (Math.imul(sum, 31) + pixel) | 0, 0);
  });
}

// A loaded survivor in the cemetery has several visible targets. Pick
// the exact center after each camera change to check both the map and
// the pointer projection. Only an explicit fire command can spend ammo.
export async function checkBnTarget(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const start = current();
  const player = start.scene.player.at;
  const key = value => page.keyboard.press(value);
  const input = async (label, send = () => key(label)) => {
    const count = messages.length;
    await send();
    await waitFor(() => messages.length > count, 'TARGET ' + label);
    assert.equal(messages.at(-1).reply, 'done', label);
    return current().scene.focus;
  };
  const canvas = page.locator('#map-canvas');
  const clickCenter = async (button = 'left') => {
    await centerPixels(page);
    const rect = await canvas.boundingBox();
    return input(button, () => page.mouse.click(rect.x + rect.width / 2, rect.y + rect.height / 2, { button }));
  };
  const zoom = () => page.locator('#zoom-value').textContent();
  const original = await centerPixels(page);
  assert.equal(start.hud.wielded.ammo, '15/15');
  const first = await input('f');
  assert.equal(current().mode, 'aim');
  assert(current().aim.target_hp > 0 && !current().aim.blocked);
  assert.notDeepEqual(first, player);
  const viewport = page.viewportSize();
  await page.locator('#utility-toggle').click();
  await page.locator('#utility-strip').waitFor();
  // A browser may deliver a tap to a nearby button even when a mouse
  // would hit the map. Check the actual cursor and ammunition after each tap.
  for (const [width, height] of [[320, 568], [568, 300], [360, 400], [730, 320]]) {
    await page.setViewportSize({ width, height });
    await centerPixels(page);
    const size = width + 'x' + height;
    const { x, y } = await canvas.evaluate(map => {
      const rect = map.getBoundingClientRect();
      return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    });
    const tile = parseInt(await zoom(), 10);
    for (const dy of [-1, 0]) {
      const target = y + dy * tile;
      assert(await canvas.evaluate((map, [x, y]) => document.elementFromPoint(x, y) === map,
        [x, target]), 'aim controls cover the map at ' + size);
      const focus = await input('aim tap at ' + size, () => page.touchscreen.tap(x, target));
      assert.equal(current().mode, 'aim', size);
      assert.equal(current().hud.wielded.ammo, '15/15', size);
      assert.deepEqual(focus, { ...player, y: player.y + dy }, size);
    }
    assert.deepEqual(await input('Tab'), first);
    assert(await page.locator('.aim-actions').evaluate(row =>
      [row.firstElementChild, row.lastElementChild].every(button => {
        const rect = button.getBoundingClientRect();
        return button.contains(document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2));
      })), 'Fire or Cancel is under the direction pad at ' + size);
  }
  await page.locator('#utility-toggle').click();
  await page.setViewportSize(viewport);
  // The next target reply is a barrier for the preceding key presses.
  // Even an ignored game command would produce its own snapshot.
  const aimed = messages.length;
  const sight = current().aim;
  // The starting M9 has no second firing mode.
  assert(!current().actions.some(item => item.key === 'm'));
  await key('r');
  await key('U');
  await key('s');
  await key('F');
  const second = await input('Tab');
  assert.equal(messages.length, aimed + 1, 'an unavailable gun action sent a game command while aiming');
  assert.equal(current().mode, 'aim');
  assert.equal(current().action, start.action);
  assert.deepEqual(current().hud.clock, start.hud.clock);
  assert.equal(current().hud.wielded.ammo, '15/15');
  assert.notDeepEqual(second, first);
  assert.deepEqual(await input('PageUp'), first);
  assert.deepEqual(current().aim, sight);
  const rect = await canvas.boundingBox();
  await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
  assert.deepEqual(await input('wheel down', () => page.mouse.wheel(0, 100)), second);
  assert.deepEqual(await input('wheel up', () => page.mouse.wheel(0, -100)), first);
  assert.equal(await zoom(), '32px');
  // The reticle starts away from the survivor but the camera stays put.
  assert.deepEqual(await clickCenter(), player);
  assert.deepEqual(await input('Tab'), first);
  const snap = page.getByRole('button', { name: '[*] Snap to target' });
  const shift = page.getByRole('button', { name: '[v] Move view' });
  await key('*');
  assert.equal(await snap.getAttribute('aria-pressed'), 'true');
  assert.deepEqual(await input('Tab'), second);
  await key('v');
  assert.equal(await snap.getAttribute('aria-pressed'), 'false');
  assert.equal(await shift.getAttribute('aria-pressed'), 'true');
  const count = messages.length;
  await key('ArrowRight');
  await key('z');
  assert.equal(await zoom(), '64px');
  const adjacent = { ...second, x: second.x + 1 };
  assert.deepEqual(await clickCenter(), adjacent);
  assert.equal(messages.length, count + 1, 'moving the view sent a cursor command');
  assert.deepEqual(await clickCenter(), adjacent, 'a repeated left click fired the weapon');
  await key('0');
  assert.deepEqual(await clickCenter(), player);
  await shift.click();
  assert.equal(await shift.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(await input('Tab'), first);
  await key('Z');
  await input('Escape');
  assert.equal(current().mode, 'move');
  await page.mouse.move(0, 0);
  assert.equal(await zoom(), '32px');
  assert.equal(await centerPixels(page), original, 'TARGET left a camera offset on the map');
  await checkNearbyAim(page, messages, input, first, clickCenter);
  assert.equal(await centerPixels(page), original, 'V or LOOK left a camera offset on the map');
  for (const { snapshot } of messages) {
    assert.equal(snapshot.action, start.action);
    assert.equal(snapshot.hud.wielded.ammo, '15/15');
    assert.deepEqual(snapshot.hud.clock, start.hud.clock);
    assert.deepEqual(snapshot.scene.player.at, player);
  }
  assert.deepEqual(await input('f'), first);
  await snap.click();
  await clickCenter('right');
  assert.equal(current().mode, 'move');
  assert(current().action > start.action);
  assert.equal(current().hud.wielded.ammo, '14/15');
  await checkNearbyRules(page, messages, input);
}

/// Open the safe mode manager through the pause menu. Once a custom rule
/// exists, the V creature shortcut and its button must edit the same rule.
async function checkNearbyRules(page, messages, input) {
  const current = () => messages.at(-1).snapshot;
  const start = current();
  const list = () => current().list;
  const selected = () => list().rows.find(row => row.selected);
  const offered = key => list().actions.find(action => action.key === key)?.pick;
  const creatures = async () => {
    await input('V');
    if (list().title === 'Nearby items') await input('Tab');
    assert.equal(list().title, 'Nearby creatures');
    assert(list().rows.length > 1);
  };
  const manager = async () => {
    await page.keyboard.press('Escape');
    await page.locator('#menu-modal').getByText('Safe Mode manager', { exact: true }).waitFor();
    await input('5');
    assert.equal(list().id, 'safe_mode');
  };
  await creatures();
  assert(!offered('a') && !offered('r'));
  await input('Escape');
  await manager();
  assert.deepEqual(list().tabs, { labels: ['Global', 'Character'], active: 0 });
  assert.deepEqual(list().rows, []);
  assert.match(list().empty, /Press ~ to add a default ruleset/);
  await input('a');
  const modal = page.locator('#list-modal');
  const editor = modal.locator('input.edit-input');
  await editor.fill('*probe*');
  await editor.press('Enter');
  await waitFor(() => !list()?.edit && list()?.rows.length === 1, 'first safe mode rule');
  await input('Escape');
  await creatures();
  await input('ArrowDown');
  const row = selected().id;
  assert.equal(offered('a')?.row, row);
  await input('a');
  assert.equal(selected().id, row);
  assert.equal(offered('r')?.row, row);
  assert.equal(offered('a'), undefined);
  const before = messages.length;
  await page.keyboard.press('R');
  await input('r');
  assert.equal(messages.length, before + 1, 'uppercase R removed a creature rule');
  assert.equal(selected().id, row);
  assert.equal(offered('a')?.row, row);
  await input('add rule', () => modal.getByRole('button', { name: /Add to safe mode blacklist/ }).click());
  assert.equal(offered('r')?.row, row);
  await input('Escape');
  await manager();
  assert.equal(list().rows.length, 1);
  assert.match(list().rows[0].cells.join(' '), /\*probe\*/);
  await input('Tab');
  assert.equal(list().tabs.active, 1);
  assert.equal(list().rows.length, 1);
  assert.deepEqual(selected().cells.slice(2), ['Any', '0', 'Blacklist', 'Hostile']);
  const pattern = selected().cells[1];
  await input('t');
  assert(list().title.includes(pattern));
  assert(!list().tabs && !list().actions.length);
  await input('Escape');
  assert.equal(selected().cells[1], pattern);
  await input('Escape');
  assert.equal(current().action, start.action + 4);
  assert.deepEqual(current().hud.clock, start.hud.clock);
  assert.equal(current().hud.wielded.ammo, start.hud.wielded.ammo);
}

/// Pick a creature other than the gun's default target. The preview, LOOK
/// and TARGET must agree on that square, without ever shooting on selection.
async function checkNearbyAim(page, messages, input, first, clickCenter) {
  const current = () => messages.at(-1).snapshot;
  const list = () => current().list;
  const selected = () => list().rows.find(row => row.selected);
  const offered = key => list().actions.find(action => action.key === key)?.pick;
  const creatures = async () => {
    await input('V');
    assert.equal(list().id, 'listitems');
    if (list().title === 'Nearby items') await input('Tab');
    assert.equal(list().title, 'Nearby creatures');
    assert(list().rows.length > 1);
    assert.equal(offered('m'), undefined);
    assert.equal(offered('T'), undefined);
  };
  // A two-tile map offset must survive a temporary LOOK inside V,
  // even when LOOK recenters and changes the scale before aiming.
  const player = current().scene.player.at;
  const offset = { ...player, x: player.x + 2 };
  await page.keyboard.press('L');
  await page.keyboard.press('L');
  await creatures();
  // Search on the category so the chosen creature and the filter both
  // have to survive x, movement of the LOOK cursor and Escape.
  await input('/');
  const filter = page.locator('#list-modal input.edit-input');
  await filter.fill('Creature');
  await input('filter', () => filter.press('Enter'));
  assert.equal(list().filter, 'Creature');
  for (let i = 1; i < list().rows.length; i++) {
    const at = list().nearby.at;
    if (offered('f') && (at.x !== first.x || at.y !== first.y)) break;
    await input('ArrowDown');
  }
  const target = list().nearby.at;
  const row = selected().id;
  assert.notDeepEqual(target, first, 'a second in-range creature is needed');
  assert.equal(offered('x')?.row, row);
  assert.equal(offered('f')?.row, row);
  assert.deepEqual(await input('x'), target);
  assert.equal(list().id, 'look');
  await input('0');
  assert.deepEqual(current().scene.focus, current().scene.player.at);
  await page.keyboard.press('z');
  assert.equal(await page.locator('#zoom-value').textContent(), '64px');
  await input('Escape');
  assert.equal(list().title, 'Nearby creatures');
  assert.equal(list().filter, 'Creature');
  assert.equal(selected().id, row);
  assert.deepEqual(list().nearby.at, target);
  await page.locator(`#list-modal .list-row.selected[data-row-id="${row}"]`).waitFor();
  assert.deepEqual(await input('f'), target);
  assert.equal(current().mode, 'aim');
  assert(current().aim.target_hp > 0);
  assert.deepEqual(await clickCenter(), offset, 'TARGET inherited the temporary LOOK camera');
  await input('Escape');
  assert.equal(current().mode, 'move');
  await page.mouse.move(0, 0);
  await page.keyboard.press('Z');
  await page.keyboard.press(':');

  // Opening V from LOOK must not start another LOOK or a firing action.
  await input('x');
  const cursor = await input('ArrowLeft');
  await creatures();
  assert.equal(offered('x'), undefined);
  assert.equal(offered('f'), undefined);
  const before = messages.length;
  for (const key of ['x', 'f', 'm']) await page.keyboard.press(key);
  assert.deepEqual(await input('Escape'), cursor);
  assert.equal(messages.length, before + 1, 'a nested creature shortcut escaped V');
  assert.equal(list().id, 'look');
  await input('Escape');
  assert.equal(current().mode, 'move');
}

// BN cycles the MSX tile widths with z/Z. Wheel gestures must stop at
// either end, and a one-square pan must still be one square after zooming.
async function checkMapZoom(page, center) {
  const press = key => page.keyboard.press(key);
  const width = () => page.locator('#zoom-value').textContent();
  const step = async (key, pixels) => {
    await press(key);
    assert.equal(await width(), pixels + 'px', 'map zoom ' + key);
  };
  const wheel = async (delta, pixels) => {
    // Dispatch synchronously so an unchanged readout really tests the limit.
    const allowDefault = await page.locator('#map-canvas').evaluate((canvas, deltaY) =>
      canvas.dispatchEvent(new WheelEvent('wheel', { deltaY, cancelable: true })), delta);
    assert.equal(allowDefault, false, 'the map must consume wheel input');
    assert.equal(await width(), pixels + 'px', 'map wheel ' + delta);
  };
  assert.equal(await page.inputValue('#tileset-select'), 'MSX++UnDeadPeopleEdition');
  assert.equal(await width(), '32px');
  await step('z', 64);
  const enlarged = await centerPixels(page);
  assert.notEqual(enlarged, center);
  await step('Z', 32);
  await press('L');
  await step('z', 64);
  await press('H');
  assert.equal(await centerPixels(page), enlarged, 'one pan left undoes the pre-zoom pan right');
  // Keep the button held across a wheel tick. The first 32px drag is
  // now one 64px square, so continuing 64px back must center the player.
  await step('Z', 32);
  const box = await page.locator('#map-canvas').boundingBox();
  const cx = box.x + box.width / 2;
  const cy = box.y + box.height / 2;
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 32, cy);
  await wheel(-100, 64);
  await page.mouse.move(cx - 32, cy);
  await page.mouse.up();
  assert.equal(await centerPixels(page), enlarged, 'zoom during a drag keeps its updated scale');
  await step('z', 128);
  await wheel(-100, 128);
  await step('z', 8);
  await wheel(100, 8);
  await wheel(-100, 16);
  await step('Z', 8);
  await step('Z', 128);
  await wheel(100, 64);

  // Changing the number of steps preserves the current scale. Check the
  // intermediate width with the menu button and with the gameplay key.
  const configure = async (from, to, smaller) => {
    await press('Escape');
    await press('2');
    await page.locator('#menu-modal').getByRole('button', { name: 'Graphics' }).click();
    const steps = page.locator('#menu-zoom-steps');
    assert.equal(await steps.inputValue(), from);
    await steps.selectOption(to);
    assert.equal(await page.locator('#menu-zoom-value').textContent(), '64px');
    await page.locator('#menu-zoom-out').click();
    assert.equal(await page.locator('#menu-zoom-value').textContent(), smaller);
    await press('Escape');
    await press('Escape');
  };
  await configure('1', '2', '45px');
  await step('Z', 32);
  await step('z', 45);
  await step('z', 64);
  await configure('2', '1', '32px');
  assert.equal(await width(), '32px');
}

// Open a spectator tab on the same origin and reload it after zooming.
// Neither joining nor saving the spectator view may change the player's record.
async function checkWatchZoom(page) {
  const stored = () => page.evaluate(key => localStorage.getItem(key), PREFS_STORAGE_KEY);
  await page.keyboard.press('z');
  const player = await stored();
  assert.equal(JSON.parse(player).zoom, 3);
  const watch = await page.context().newPage();
  const ready = async () => {
    await watch.locator('#role-badge').waitFor();
    await watch.locator('#status-banner').waitFor({ state: 'hidden' });
    return watch.locator('#zoom-value').textContent();
  };
  try {
    await watch.goto(new URL('/?role=watch', page.url()).href);
    assert.equal(await ready(), '32px');
    await watch.keyboard.press('Z');
    assert.equal(await watch.locator('#zoom-value').textContent(), '16px');
    await watch.reload();
    assert.equal(await ready(), '16px');
    assert.equal(await stored(), player);
  } finally {
    await watch.close();
  }
  await page.keyboard.press('Z');
}

// Playwright's touchscreen only taps. Chromium can send two real contacts
// through pointer capture, including a partial lift and a cancelled pinch.
async function checkTouchZoom(page) {
  const context = page.context();
  if (context.browser().browserType().name() !== 'chromium') return;
  const original = page.viewportSize();
  const session = await context.newCDPSession(page);
  try {
    await page.setViewportSize({ width: 360, height: 640 });
    await session.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 2 });
    const box = await page.locator('#map-canvas').boundingBox();
    const finger = (id, dx) => ({ id, x: box.x + box.width / 2 + dx, y: box.y + box.height / 2 });
    const touch = (type, ...touchPoints) => session.send('Input.dispatchTouchEvent', { type, touchPoints });
    const pinch = (type, radius) => touch(type, finger(1, -radius), finger(2, radius));

    // Compare the centered player at every scale against keyboard zoom on
    // the same screen. Small finger jitter and both limits keep their scale.
    const centered = new Map();
    for (const width of [32, 64, 128, 8, 16]) {
      centered.set(width, await centerPixels(page));
      await page.keyboard.press('z');
    }
    const move = async (radius, width) => {
      await pinch('touchMove', radius);
      assert.equal(await centerPixels(page), centered.get(width), `pinch to ${radius * 2}px apart`);
      assert.equal(await page.locator('#zoom-value').textContent(), width + 'px');
    };
    await pinch('touchStart', 32);
    await move(35, 32);
    await move(44, 64);
    await move(60, 128);
    await move(84, 128);
    await touch('touchEnd');
    await pinch('touchStart', 84);
    await move(58, 64);
    await move(40, 32);
    await move(26, 16);
    await move(18, 8);
    await move(10, 8);
    await move(18, 16);
    await move(28, 32);

    // Lift the right finger, then drag the remaining one from -28 to +4.
    // The pan starts at its last position. Neither release counts as a tap.
    await touch('touchEnd', finger(2, 28));
    await touch('touchMove', finger(1, 4));
    await touch('touchEnd');
    const dragged = await centerPixels(page);
    assert.notEqual(dragged, centered.get(32));
    await page.keyboard.press('L');
    assert.equal(await centerPixels(page), centered.get(32), 'one tile undoes the drag after a pinch');
    await pinch('touchStart', 32);
    await touch('touchCancel');
    await touch('touchStart', finger(1, 0));
    await touch('touchMove', finger(1, 32));
    await touch('touchEnd');
    assert.equal(await centerPixels(page), dragged, 'a cancelled pinch leaves the next drag usable');
    await page.keyboard.press(':');
    // Opening the menu cancels all fingers, including a pinch held still
    // until the map has focus again. No remaining finger may pan or tap.
    for (const moveInMenu of [true, false]) {
      await pinch('touchStart', 32);
      await page.keyboard.press('Escape');
      await page.locator('#menu-modal').waitFor();
      if (moveInMenu) await pinch('touchMove', 60);
      assert.equal(await page.locator('#zoom-value').textContent(), '32px');
      await page.keyboard.press('Escape');
      await page.locator('#menu-modal').waitFor({ state: 'hidden' });
      await pinch('touchMove', 85);
      await touch('touchEnd');
      assert.equal(await centerPixels(page), centered.get(32), 'opening the menu drops captured touches');
      assert.equal(await page.locator('#zoom-value').textContent(), '32px');
    }
  } finally {
    await session.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await session.detach();
    await page.setViewportSize(original);
  }
}

// Move LOOK away from a fixed camera and drag it farther off center.
// A zoom must bring the inspected square back under the mouse at center.
async function checkLookZoom(page, messages) {
  assert.match(await page.locator('#camera-toggle').textContent(), /Fixed/);
  const { x, y } = messages.at(-1).snapshot.scene.player.at;
  assert.deepEqual(messages.at(-1).snapshot.scene.focus, { x: x - 1, y });
  await page.keyboard.press('ArrowRight');
  await waitFor(() => messages.at(-1).snapshot.scene?.focus?.x === x, 'LOOK returns to the player');
  await page.keyboard.press('ArrowRight');
  await waitFor(() => messages.at(-1).snapshot.scene?.focus?.x === x + 1, 'LOOK one square east');
  assert.deepEqual(messages.at(-1).snapshot.scene.focus, { x: x + 1, y });
  const coords = page.locator('#inspect-coords');
  await coords.filter({ hasText: `${x + 1},${y}` }).waitFor({ state: 'attached' });
  // Extended description is a temporary LOOK screen. Its own f must
  // select furniture and Esc must restore the same off-center square.
  const action = messages.at(-1).snapshot.action;
  await page.keyboard.press('e');
  const subjects = page.locator('#list-modal .bn-opt-tab');
  await subjects.first().waitFor();
  assert.deepEqual(await subjects.allTextContents(), ['[c] Creature', '[f] Furniture', '[t] Terrain']);
  await page.keyboard.press('f');
  await subjects.nth(1).and(page.locator('[aria-pressed=true]')).waitFor();
  await page.keyboard.press('Escape');
  await page.locator('#look-sheet .look-sheet-foot').waitFor();
  assert.deepEqual(messages.at(-1).snapshot.scene.focus, { x: x + 1, y });
  assert.equal(messages.at(-1).snapshot.action, action);
  const before = messages.length;
  const box = await page.locator('#map-canvas').boundingBox();
  const cx = box.x + box.width / 2;
  const cy = box.y + box.height / 2;
  const fixed = await centerPixels(page);
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 96, cy);
  await page.mouse.up();
  const dragged = await centerPixels(page);
  assert.notEqual(dragged, fixed, 'dragging moved the LOOK camera');
  for (const [key, width] of [['z', '64px'], ['Z', '32px']]) {
    await page.keyboard.press(key);
    assert.equal(await page.locator('#zoom-value').textContent(), width);
    assert.equal(await coords.innerText(), `${x + 1},${y}`);
  }
  assert.notEqual(await centerPixels(page), dragged, 'LOOK zoom cleared the drag offset');
  await page.mouse.move(cx, cy);
  await page.keyboard.press('.');
  await page.locator('#list-modal').filter({ hasText: '1 square E' }).waitFor();
  assert.equal(messages.length, before + 1, 'only the tile information request should reach the game');
}

/// Follow real mouse motion through the canvas and the server-owned chart.
/// Returning to the center and opening help must each end a stationary
/// scroll. Record the wire commands to catch saves and unintended steps.
async function checkEdgeScroll(page, messages) {
  const start = messages.at(-1).snapshot;
  const chart = start.mode === 'overmap';
  const surface = page.locator(chart ? '#screen-modal .om-interactive' : '#map-canvas');
  const box = await surface.boundingBox();
  const cx = Math.floor(box.x + box.width / 2);
  const cy = Math.floor(box.y + box.height / 2);
  const right = Math.floor(box.x + box.width) - 2;
  const coords = page.locator('#inspect-coords');
  const help = page.locator('#help-modal');
  const { x, y } = start.scene.player.at;
  await page.bringToFront();
  await page.waitForFunction(() => document.hasFocus() && !document.hidden);
  await page.mouse.move(cx, cy);
  if (!chart) await coords.filter({ hasText: new RegExp(`^${x},${y}$`) }).waitFor({ state: 'attached' });
  const trace = await page.evaluateHandle(() => {
    const send = WebSocket.prototype.send;
    const commands = [];
    WebSocket.prototype.send = function (data) {
      const frame = JSON.parse(data);
      if (frame.type === 'command') commands.push(frame.command);
      return send.call(this, data);
    };
    return { commands, restore() { WebSocket.prototype.send = send; } };
  });
  const before = messages.length;
  try {
    let center = start.map_notes?.center;
    let inspected;
    for (const menu of [false, true]) {
      const initial = chart ? null : await centerPixels(page);
      const first = messages.length;
      await page.mouse.move(right, cy);
      if (chart) {
        await waitFor(() => messages.length >= first + 2, 'stationary mouse panning the overmap');
      } else {
        // Wait for a paint, independent of display speed and engine timing.
        const deadline = Date.now() + 30000;
        while (await centerPixels(page) === initial) assert(Date.now() < deadline, 'LOOK camera did not scroll');
        assert.equal(await coords.innerText(), menu ? inspected : `${x},${y}`, 'the edge moved the LOOK reticle');
      }
      if (menu) {
        await page.keyboard.press('F1');
        await help.waitFor();
      } else {
        await page.mouse.move(cx, cy);
        if (!chart) {
          await page.waitForFunction(({ x, y }) => {
            const [px, py] = document.querySelector('#inspect-coords').textContent.split(',').map(Number);
            return px > x && py === y;
          }, { x, y });
          inspected = await coords.innerText();
        }
      }

      // One chart reply can still be in flight. Drain it by command count
      // before observing three idle intervals, including after closing help.
      const count = await trace.evaluate(log => log.commands.length);
      await waitFor(() => messages.length >= before + count, 'last overmap pan reply');
      if (chart) await page.locator('.om-travel:enabled').waitFor({ state: 'attached' });
      const still = chart ? null : await centerPixels(page);
      if (menu) {
        await page.keyboard.press('Escape');
        await help.waitFor({ state: 'hidden' });
      }
      await page.evaluate(rate => new Promise(done => setTimeout(done, rate * 3)), DEFAULT_EDGE_SCROLL);
      const sent = await trace.evaluate(log => log.commands);
      assert.equal(sent.length, count, 'the stopped edge kept sending commands');
      assert.equal(messages.length, before + count);
      if (!chart) {
        assert.deepEqual(sent, [], 'LOOK scrolling must be local');
        assert.equal(await centerPixels(page), still, 'the stopped LOOK camera kept moving');
      } else {
        for (let i = first; i < messages.length; i++) {
          const { snapshot, reply } = messages[i];
          const next = [center[0] + (i === first ? 4 : 2), center[1], center[2]];
          assert.deepEqual(sent[i - before], {
            cmd: 'map_note', at: next, action: { op: 'inspect', center, size: [63, 29] },
          });
          assert.equal(reply, 'done');
          assert.deepEqual(snapshot.map_notes.center, next);
          assert.deepEqual(snapshot.scene.player.at, start.scene.player.at);
          assert.deepEqual(snapshot.hud.clock, start.hud.clock);
          assert.deepEqual(snapshot.hud.place, start.hud.place);
          assert.equal(snapshot.action, start.action);
          assert.deepEqual(snapshot.status.slots, start.status.slots);
          center = next;
        }
      }
    }
    return inspected;
  } finally {
    await trace.evaluate(log => log.restore());
    await trace.dispose();
  }
}

// Hovering moves the reticle, while the avatar and the center stay put.
// Exercise the same pointer with e, an arrow and z on the actual canvas.
async function checkLookPointer(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const first = current();
  const { x, y } = first.scene.player.at;
  const step = async (key, check) => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before && check(current()), 'LOOK pointer ' + key);
    assert.notEqual(messages.at(-1).reply, 'refused', key);
    assert.equal(current().action, first.action);
    assert.deepEqual(current().hud.place, first.hud.place);
  };
  const focus = (dx = 0, floor = 0) => snap => snap.map &&
    snap.scene?.focus?.x === x + dx && snap.scene.focus.y === y && snap.scene.floor === floor;
  // Switch the live atlas with LOOK open. The screen's up key should
  // reach world northeast in HitButton and north again on the square map.
  const tiles = page.locator('#tileset-select');
  const original = await tiles.inputValue();
  const hidden = await tiles.isHidden();
  const toggle = page.locator('#utility-toggle');
  // The look window covers the sidebar with its toolbar button.
  if (hidden) await toggle.click();
  await step('x', focus());
  const select = async name => {
    await tiles.selectOption(name);
    await page.waitForFunction(name => document.querySelector('#tileset-select').value === name &&
      document.querySelector('#status-banner').hidden, name);
  };
  const above = async (key, dx) => {
    await step(key, snap => snap.scene?.focus?.y === y - 1);
    assert.deepEqual(current().scene.focus, { x: x + dx, y: y - 1 });
    assert.deepEqual(current().scene.player.at, first.scene.player.at);
    await step('0', focus());
  };
  await select('HitButton_iso');
  await page.keyboard.press('?');
  const binding = key => page.locator('#help-modal .help-row')
    .filter({ has: page.getByText(key, { exact: true }) }).locator('span').innerText();
  assert.equal(await binding('k / 8 / ↑'), 'Northeast');
  assert.equal(await binding('e'), 'Extended description');
  await page.keyboard.press('Escape');
  await above('ArrowUp', 1);
  await above('7', 0);
  await select(original);
  if (hidden) {
    await step('Escape', snap => snap.mode === 'move');
    await toggle.click();
    await step('x', focus());
  }
  await above('ArrowUp', 0);
  const canvas = page.locator('#map-canvas');
  const coords = page.locator('#inspect-coords');
  const point = async (dx, center = 0) => {
    await centerPixels(page);
    const box = await canvas.boundingBox();
    const size = Number.parseInt(await page.locator('#zoom-value').textContent(), 10);
    const before = messages.length;
    await page.mouse.move(box.x + box.width / 2 + size * dx, box.y + box.height / 2);
    const expected = x + center + dx;
    const suffix = current().scene.window?.look_dz ? ',' + current().scene.floor : '';
    await coords.filter({ hasText: new RegExp('^' + expected + ',' + y + suffix + '$') }).waitFor({ state: 'attached' });
    assert.equal(messages.length, before, 'moving the mouse must only request inspection');
    return expected - x;
  };
  const inspected = await checkEdgeScroll(page, messages);
  const afterScroll = Number(inspected.split(',')[0]) - x;
  await step('e', snap => !snap.map && snap.list?.id === 'look');
  await step('Escape', focus(afterScroll));
  await step('0', focus());
  assert.deepEqual(current().hud.clock, first.hud.clock);
  assert.deepEqual(current().status.slots, first.status.slots);
  // A pointing device moves the reticle independently of the camera.
  // Changing scroll speed must not snap the center under that reticle.
  await point(3);
  await step('f', focus(3));
  await point(0);
  await step('f', focus());
  const east = await point(1);
  assert.equal(east, 1);
  // The look window describes the square under the mouse, not the camera's.
  const { at } = current().look_sheet;
  await page.locator('#look-sheet .look-sheet-at').filter({ hasText: `(${at[0] + 1},${at[1]},${at[2]})` }).waitFor();
  // F2 refreshes the server's description without moving its cursor.
  // Keep the preview on the same tile until e commits that exact square.
  const description = page.locator('#inspect-text');
  const english = await description.innerText();
  await page.keyboard.press('F2');
  await description.filter({ hasText: /[가-힣]/ }).waitFor({ state: 'attached' });
  assert.equal(await coords.innerText(), `${x + east},${y}`);
  await page.keyboard.press('F2');
  await description.filter({ hasText: english }).waitFor({ state: 'attached' });
  assert(focus()(current()));
  await step('e', snap => !snap.map && snap.list?.id === 'look');
  assert.notEqual(current().list.rows.find(row => row.selected).shortcut, 'c');
  await step('Escape', focus(east));
  // Esc restores the pointer one tile east and leaves the camera at home.
  const west = await point(-1);
  assert.equal(west, -1);
  await step('ArrowRight', focus());
  // Only the eastward key moved the camera. Zoom recenters on the pointer.
  const zoomTarget = await point(2, 1);
  await step('z', focus(zoomTarget));
  assert.equal(await page.locator('#zoom-value').textContent(), '64px');
  await point(0, zoomTarget);
  await page.keyboard.press('Z');
  await step('0', focus());

  // Hold both zoom commands until the cursor has returned to the first
  // square. Releasing the earlier one must not undo the later camera move.
  const delayed = await page.evaluateHandle(() => {
    const send = WebSocket.prototype.send;
    const held = [];
    WebSocket.prototype.send = function (data) {
      if (JSON.parse(data).type !== 'command') return send.call(this, data);
      held.push(() => send.call(this, data));
    };
    return { release() { held.shift()(); }, restore() { WebSocket.prototype.send = send; } };
  });
  try {
    const before = messages.length;
    await point(3);
    await page.keyboard.press('z');
    await point(-3, 3);
    await page.keyboard.press('Z');
    await page.keyboard.press('e');
    assert.equal(messages.length, before);
    await delayed.evaluate(queue => queue.release());
    await waitFor(() => messages.length > before && focus(3)(current()), 'first delayed zoom');
    await centerPixels(page);
    assert.equal(await coords.innerText(), `${x},${y}`);
    await point(1);
    await point(0);
    await delayed.evaluate(queue => queue.release());
    await waitFor(() => messages.length > before + 1 && focus()(current()), 'reverse zoom');
    await delayed.evaluate(queue => queue.release());
    await waitFor(() => !current().map && current().list?.id === 'look', 'details after reverse zoom');
  } finally {
    await delayed.evaluate(queue => queue.restore());
    await delayed.dispose();
  }
  await step('Escape', focus());

  // A floor that the avatar has never visited is dark, even directly
  // above the player. T has no authority here and 0 returns to the ground.
  await step('PageUp', focus(0, 1));
  assert.equal(current().scene.window.look_dz, 1);
  assert.equal(current().scene.cells.length, 0);
  await coords.filter({ hasText: x + ',' + y + ',1' }).waitFor({ state: 'attached' });
  assert.match(await page.locator('#inspect-text').innerText(), /out of sight/i);
  assert(await page.locator('#cursor-banner').getByRole('button', { name: /\[T\]/, includeHidden: true }).isDisabled());
  assert.equal(await point(-1), -1);
  const before = messages.length;
  await page.keyboard.press('T');
  await step('e', snap => !snap.map && snap.list?.id === 'look');
  assert.equal(messages.length, before + 1);
  assert.match(current().list.rows.find(row => row.selected).detail, /can't see the terrain/);
  await step('Escape', focus(-1, 1));
  // Do not reinterpret a press from the roof as a ground-floor click
  // when the new scene has finished drawing before the button goes up.
  await centerPixels(page);
  await page.mouse.down();
  await step('PageDown', focus(-1));
  await centerPixels(page);
  const down = messages.length;
  await page.mouse.up();
  await step('0', focus());
  assert.equal(messages.length, down + 1);
  await step('>', focus(0, -1));
  assert.equal(await point(1), 1);
  await page.mouse.down();
  const press = messages.length;
  await page.mouse.up();
  await waitFor(() => messages.length > press, 'confirm LOOK below the player floor');
  assert.equal(current().mode, 'move');
  assert.equal(current().scene.floor, first.scene.floor);
  assert.equal(current().scene.window.look_dz, undefined);
  assert.equal(current().action, first.action);
  await step(';', focus());
  await point(-1);
  await step('Enter', snap => snap.mode === 'move');
  assert.equal(current().action, first.action);
  assert.deepEqual(current().scene.player.at, first.scene.player.at);
}

/// Switch to touch rows with the last entry selected. An overflowing list
/// can contain the entire row even when the button is below the screen.
async function checkMenuResize(page, menu) {
  const original = page.viewportSize();
  await page.keyboard.press('End');
  const row = menu.locator('button[aria-current=true]');
  const read = () => row.evaluate(async button => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const list = button.parentElement;
    const rect = button.getBoundingClientRect();
    const bounds = list.getBoundingClientRect();
    return {
      visible: rect.top >= Math.max(0, bounds.top) - 1 && rect.bottom <= Math.min(innerHeight, bounds.bottom) + 1
        && button.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)),
      text: button.textContent, focused: button === document.activeElement, scroll: list.scrollTop,
    };
  });
  const before = await read();
  await page.setViewportSize({ width: 320, height: 568 });
  const narrow = await read();
  assert(narrow.visible, before.text + ' scrolled out of view');
  assert.equal(narrow.text, before.text);
  assert.equal(narrow.focused, before.focused);
  await page.setViewportSize({ width: 340, height: 568 });
  assert.deepEqual(await read(), narrow);

  // scrollIntoView also works with overflow: hidden. Check that a player can scroll back up.
  if (narrow.scroll > 0) {
    const { width, height } = page.viewportSize();
    await page.mouse.move(width / 2, height / 2);
    await page.mouse.wheel(0, -Math.ceil(narrow.scroll));
    await page.waitForFunction(button => button.parentElement.scrollTop < 1, await row.elementHandle());
  }
  await page.setViewportSize(original);
}

// BN's help is a menu of topics, on the map and in the main menu. Reading a
// topic scrolls in the browser, and its letters must not reach the map.
export async function checkBnHelp(page, messages) {
  const modal = page.locator('#list-modal[data-frame=help]');
  const start = messages.at(-1).snapshot;
  for (const path of [['0'], ['Escape', '0']]) {
    for (const key of path) await page.keyboard.press(key);
    await modal.getByText('Items overview', { exact: false }).waitFor();
    assert.equal(await modal.locator('.help-topic').count(), 23);
    await page.keyboard.press('n');
    const text = modal.locator('.help-page:focus');
    await text.waitFor();
    assert.match(await text.innerText(), /simply press g to pick up items/);
    await page.keyboard.press('PageDown');
    await page.waitForFunction(() => document.querySelector('.help-page').scrollTop > 0);
    await page.keyboard.press('j');
    await page.keyboard.press('Escape');
    await modal.locator('.help-topic.selected').getByText('Items overview', { exact: false }).waitFor();
    await page.keyboard.press('Escape');
    await modal.waitFor({ state: 'hidden' });
  }
  const end = messages.at(-1).snapshot;
  assert.deepEqual([end.mode, end.action, end.hud.clock], [start.mode, start.action, start.hud.clock]);
}

export async function checkBnInput(page, messages) {
  let before = messages.length;
  const initial = messages.at(-1).snapshot;
  const press = key => page.keyboard.press(key);
  const modal = page.locator('#action-menu-modal');
  const menu = page.locator('#menu-modal');
  const confirm = page.locator('#question-modal');
  const hidden = { state: 'hidden' };

  const center = await centerPixels(page);
  for (const [first, reverse] of [['H', 'L'], ['K', 'J']]) {
    await press(first);
    assert.notEqual(await centerPixels(page), center, first + ' pans the camera');
    await press(reverse);
    assert.equal(await centerPixels(page), center, reverse + ' undoes the pan');
  }
  await press('L');
  await press(':');
  assert.equal(await centerPixels(page), center);
  await checkMapZoom(page, center);
  await checkTouchZoom(page);
  assert.equal(messages.length, before, 'pan and zoom gestures must not generate a map click');
  await checkWatchZoom(page);

  const minimap = page.locator('#bn-overmap');
  await minimap.waitFor();
  await press('N');
  await minimap.waitFor(hidden);
  // An IME may send Process with the physical key, even outside editable fields.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent('keydown', {
    key: 'Process', code: 'KeyN', shiftKey: true, isComposing: true, cancelable: true,
  })));
  await minimap.waitFor();
  await press('}');
  // The window opens on the panels. TAB hides one, and TAB shows it again.
  await menu.locator('.sidebar-option.selected').waitFor();
  await press('ArrowDown');
  await press('Tab');
  await page.locator('#bn-limbs').waitFor(hidden);
  await press('Tab');
  await page.locator('#bn-limbs').waitFor();
  await press('Escape');
  await menu.waitFor(hidden);

  // The game must not receive movement, waits, P-as-save, or Q-as-quit.
  await press('?');
  const help = page.locator('#help-modal .help-grid');
  await help.waitFor();
  await press('End');
  assert(await help.evaluate(grid => grid.scrollHeight <= grid.clientHeight || grid.scrollTop > 0));
  await press('Home');
  assert.equal(await help.evaluate(grid => grid.scrollTop), 0);
  await press('ArrowRight');
  await press('.');
  const filter = page.locator('#help-filter');
  await press('/');
  await page.locator('#help-filter:focus').waitFor();
  await page.keyboard.type('P q');
  assert.equal(await filter.inputValue(), 'P q');
  await help.locator('.help-empty').waitFor();
  await filter.fill('M');
  const match = help.locator('.help-row:visible');
  assert.equal(await match.count(), 1);
  assert.match(await match.innerText(), /Missions/);
  await filter.fill('m');
  assert.equal(await match.count(), 1);
  assert.match(await match.innerText(), /Map/);
  await press('Escape');
  await help.waitFor(hidden);
  await press('F1');
  await help.waitFor();
  assert.equal(await filter.count(), 0);
  assert.match(await help.innerText(), /Choose a book to read/);
  // The last direction must stay with the other three even in a font
  // that uses double-width glyphs for arrows.
  const arrows = help.getByText('← ↑ ↓ →', { exact: true }).first();
  assert(await arrows.evaluate(node =>
    node.getBoundingClientRect().height <= Math.ceil(parseFloat(getComputedStyle(node).lineHeight))));
  await press('Escape');
  await help.waitFor(hidden);
  await press('P');
  await page.locator('#log-modal').waitFor();
  await press('j');
  await press('.');
  await press('P');
  await page.locator('#log-modal').waitFor(hidden);
  // Neither key has an action, so the log names it and nothing else happens.
  for (const key of ['q', 'Q']) {
    await press(key);
    before += 1;
    await waitFor(() => messages.length === before, 'the answer to an unknown key');
    const { action, messages: log } = messages.at(-1).snapshot;
    assert.equal(action, 0);
    assert(log.some(line => line.text.startsWith('Unknown command: "' + key + '"')));
  }
  // The pause-menu shortcut must not bypass the save/exit confirmation.
  await press('Escape');
  await menu.waitFor();
  await checkMenuResize(page, menu);
  await press('q');
  await confirm.filter({ hasText: /Quit game|Save and quit/i }).waitFor();
  await press('Escape');
  await confirm.waitFor(hidden);
  await menu.waitFor(hidden);
  assert.equal(messages.length, before, 'cancelled menu quit reached the server');
  await press('S');
  await confirm.filter({ hasText: /Save and quit/i }).waitFor();
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent('keydown', {
    key: 'Y', code: 'KeyY', repeat: true, cancelable: true,
  })));
  assert(await confirm.isVisible(), 'a held key must not confirm Save and quit');
  await press('n');
  await confirm.waitFor(hidden);

  await press('Enter');
  await modal.locator('.action-menu-row').filter({ hasText: 'Inventory' }).waitFor();
  const rows = modal.locator('.action-menu-row');
  assert.deepEqual((await rows.locator('.action-key').allTextContents()).slice(0, 4), ['e', 'o', '1', '2']);
  assert.match(await rows.first().innerText(), /Examine nearby terrain/);
  assert.match(await rows.nth(1).innerText(), /Open door/);
  await press('3');
  await modal.locator('.action-menu-row').filter({ hasText: 'Open inventory' }).waitFor();
  await checkMenuResize(page, modal);
  await press('Escape');
  await modal.locator('.action-menu-row').filter({ hasText: 'Interact' }).waitFor();
  await press('Escape');
  await modal.waitFor(hidden);
  assert.equal(messages.length, before, 'client-only keys sent a game command');

  // Read the marks from the letters first, then check that the sprites
  // follow the cursor.
  await chartSprites(page, false);
  await checkOvermapKeys(page, messages);
  await chartSprites(page, true);
  await checkOvermapSprites(page, messages);
  const open = async (key, id) => {
    const count = messages.length;
    await press(key);
    await waitFor(() => messages.length > count, 'BN panel ' + id);
    const snapshot = messages.at(-1).snapshot;
    assert.equal(snapshot.list?.id, id);
    assert.equal(snapshot.action, initial.action);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
    await page.locator(snapshot.map ? ':is(#cursor-banner, #look-sheet):visible' : '#list-modal').first().waitFor();
  };
  const close = async key => {
    const count = messages.length;
    await press(key);
    await waitFor(() => messages.length > count, 'closing BN panel');
    assert.equal(messages.at(-1).snapshot.mode, 'move');
    assert.equal(messages.at(-1).snapshot.action, initial.action);
  };
  // An item window of BN: open it, take its rows and leave without a choice.
  const itemList = async (key, id) => {
    const count = messages.length;
    await press(key);
    await waitFor(() => messages.length > count, 'BN item list ' + id);
    const snapshot = messages.at(-1).snapshot;
    assert.equal(snapshot.item_action, id);
    await close('Escape');
    return snapshot.inventory.rows;
  };
  // Run the suggestion through the same server prompt as a direct e.
  await press('Enter');
  await modal.waitFor();
  await open('e', 'examine');
  await modal.waitFor(hidden);
  assert.equal(messages.at(-1).snapshot.suggested_actions, undefined);
  await close('Escape');
  await press('H');
  const panned = await centerPixels(page);
  await press('F5');
  await open('x', 'look');
  await checkLookZoom(page, messages);
  await close('Escape');
  assert.equal(await centerPixels(page), panned, 'leaving LOOK restores the fixed camera');
  await press('F5');
  // Follow mode must return to the same panned square at the new scale.
  await press('z');
  const enlargedPan = await centerPixels(page);
  await press('Z');
  await open(';', 'look');
  const player = messages.at(-1).snapshot.scene.player.at;
  assert.deepEqual(messages.at(-1).snapshot.scene.focus, { x: player.x - 1, y: player.y });
  await press('ArrowRight');
  await page.locator('#inspect-coords').filter({ hasText: `${player.x},${player.y}` }).waitFor({ state: 'attached' });
  await press('z');
  await close('Escape');
  assert.equal(await centerPixels(page), enlargedPan, 'leaving LOOK keeps zoom and restores the follow offset');
  await press('Z');
  await press(':');
  await checkLookPointer(page, messages);
  // All six BN categories are reachable. Check both DOM focus and the
  // authoritative skill cursor without spending XP or advancing a turn.
  const sheet = page.locator('#screen-modal .char-sheet');
  const focus = sheet.locator('.cs-focused > .cs-box-title');
  await press('@');
  await focus.filter({ hasText: 'STATS' }).waitFor();
  for (const section of ['ENCUMBRANCE', 'SKILLS']) {
    await press('Tab');
    await focus.filter({ hasText: section }).waitFor();
  }
  const selected = sheet.locator('.cs-focused .cs-row[aria-current=true]');
  const first = await selected.innerText();
  await press('ArrowDown');
  await waitFor(() => messages.at(-1).snapshot.character_sheet?.offset === 1, 'second skill');
  await selected.filter({ hasNotText: first }).waitFor();
  assert.notEqual(await selected.innerText(), first);
  for (const section of ['TRAITS', 'BIONICS', 'EFFECTS', 'STATS']) {
    await press('Tab');
    await focus.filter({ hasText: section }).waitFor();
  }
  await press('Shift+Tab');
  await focus.filter({ hasText: 'EFFECTS' }).waitFor();
  // A touch on a different section should select that exact skill without
  // toggling training or requiring a second touch to move the cursor.
  await sheet.locator('[data-box=skills] .cs-row').nth(4).click();
  await waitFor(() => messages.at(-1).snapshot.character_sheet?.offset === 4, 'touched skill');
  await focus.filter({ hasText: 'SKILLS' }).waitFor();
  await close('Escape');
  await open(')', 'scoreboard');
  const tabs = page.locator('#list-modal .frame-tab');
  assert.deepEqual(await tabs.allTextContents(), ['ACHIEVEMENTS', 'SCORES', 'KILLS']);
  await tabs.last().click();
  await waitFor(() => messages.at(-1).snapshot.list?.tabs?.active === 2, 'kill tab');
  await press('Shift+Tab');
  await waitFor(() => messages.at(-1).snapshot.list?.tabs?.active === 1, 'score tab');
  await close('Escape');
  await checkInventoryKeys(page, messages);
  await checkBnTransfer(page, messages);
  // Apply lists physical items. The action menu names each usable action
  // first and omits refused uses, while retaining unavailable BN bindings.
  const uses = await itemList('a', 'apply');
  await open('Shift+Digit5', 'item-actions');
  const actions = messages.at(-1).snapshot.list;
  // A refused use has a reason in the item list and no row in the action menu.
  // An item with several actions shows `…` in the list and a row for each here.
  const named = use => actions.rows.filter(row => row.enabled && row.cells[1] === use.name);
  const same = (row, use) => named(use).includes(row)
    && (use.figures[0] === '…' ? named(use).length > 1 : row.cells[0].endsWith(use.figures[0]));
  assert(uses.some(use => !use.denial && actions.rows.some(row => same(row, use))));
  assert(!actions.rows.some(row => uses.some(use => use.denial && same(row, use))));
  const fire = actions.rows.find(row => row.shortcut === 'f');
  assert(fire);
  await press('f');
  const current = () => messages.at(-1).snapshot;
  if (fire.enabled) {
    await waitFor(() => current().map && current().mode === 'panel', 'firestarter target');
    await press('Escape');
  }
  await waitFor(() => !current().map && current().list?.rows.some(row =>
    row.id === fire.id && row.selected), 'selected firestarter action');
  assert.deepEqual(current().hud.clock, initial.hud.clock);
  await close('Escape');
  await open('"', 'movement-mode');
  assert.match(await page.locator('#list-modal').innerText(), /Crouch/);
  await close('w'); // Keep walking. Do not consume a turn to reselect the active mode.
  for (const [key, id] of [['e', 'examine'], ['X', 'peek'], ['V', 'listitems'], ['v', 'morale']]) {
    await open(key, id);
    await close('Escape');
  }
  for (const [key, id] of [['r', 'reload_item'], ['U', 'unload']]) await itemList(key, id);
  await checkRecipeBrowser(page, messages);
  await checkConstructionBrowser(page, messages);
}

// A note and its danger radius push the last row below a phone's fold.
// Scroll once, then hit the controls at their visible coordinates without
// Playwright scrolling them back into view after each server redraw.
async function checkOvermapTouch(page, step) {
  const context = page.context();
  const session = context.browser().browserType().name() === 'chromium' ? await context.newCDPSession(page) : null;
  const mark = key => '.om-mark[aria-keyshortcuts="' + (key === 'c' ? key : 'Shift+' + key) + '"]';
  const position = locator => locator.evaluate(node => {
    const legend = node.closest('.overmap-legend');
    const bounds = legend.getBoundingClientRect();
    const rect = node.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    const visible = rect.top >= bounds.top - 1 && rect.bottom <= bounds.bottom + 1 &&
      node.contains(document.elementFromPoint(x, y));
    return { x, y, visible, scroll: legend.scrollTop };
  });
  try {
    await session?.send('Emulation.setTouchEmulationEnabled', { enabled: true });
    await page.locator('dialog.om-note-dialog[open]').waitFor({ state: 'hidden' });
    await page.locator('.om-note-tools .om-note-warning').filter({ hasText: 'radius 1' }).waitFor();
    const last = page.locator(mark('c'));
    await last.evaluate(node => node.scrollIntoView({ block: 'end' }));
    const start = await position(last);
    assert(start.scroll > 0 && start.visible, 'phone legend did not scroll to the waypoint control');
    for (const key of ['E', 'P', 'c']) {
      const before = await position(page.locator(mark(key)));
      assert(before.visible, 'overmap button is clipped before tapping ' + key);
      await step(key, 'overmap', async () => {
        const { x, y } = before;
        if (!session) return page.mouse.click(x, y);
        await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
        await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      });
      const pressed = page.locator(mark(key) + '[aria-pressed="true"]');
      await pressed.waitFor();
      const after = await position(pressed);
      assert(after.visible, 'lost the pressed overmap button ' + key);
      if (key !== 'c') assert(Math.abs(after.y - before.y) < 2, 'overmap button moved after tapping ' + key);
    }
    const waypoint = page.locator('.om-waypoint').filter({ hasText: '1 tile →' });
    assert((await position(waypoint)).visible, 'the new waypoint is below the phone legend');
  } finally {
    await session?.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await session?.detach();
  }
}

// The sprite chart must stay painted at every size and select the clicked tile.
async function checkOvermapSprites(page, messages) {
  const center = () => messages.at(-1).snapshot.map_notes.center;
  const canvas = page.locator('.scenario-chart canvas.om-canvas');
  const send = async activate => {
    const before = messages.length;
    await activate();
    await waitFor(() => messages.length > before, 'overmap sprites');
  };
  const original = page.viewportSize();
  await send(() => page.keyboard.press('m'));
  const [x, y, z] = center();
  for (const size of [original, { width: 320, height: 568 }, { width: 568, height: 300 }]) {
    await page.setViewportSize(size);
    await canvas.waitFor();
    assert.equal(await page.locator('.scenario-chart .screen-pre').count(), 0);
    const picture = () => canvas.evaluate(node => new Promise(resolve => requestAnimationFrame(() => {
      const box = node.closest('.om-viewport').getBoundingClientRect();
      const [px, py] = [node.width >> 1, node.height >> 1];
      const data = node.getContext('2d').getImageData(px - 40, py - 40, 80, 80).data;
      const colors = new Set();
      for (let i = 0; i < data.length; i += 4) colors.add(data[i] << 16 | data[i + 1] << 8 | data[i + 2]);
      const cell = node.getBoundingClientRect().width / Math.round(window.chartColumns);
      resolve({ colors: colors.size, cell, at: [box.x + box.width / 2, box.y + box.height / 2] });
    })));
    await page.evaluate(columns => { window.chartColumns = columns; }, messages.at(-1).snapshot.chart_tiles.size[0]);
    const { colors, cell, at } = await picture();
    assert(colors > 4, `overmap sprites at ${size.width}×${size.height}: ${colors} colors`);
    await send(() => page.mouse.click(at[0] + cell, at[1]));
    assert.deepEqual(center(), [x + 1, y, z]);
    // A phone must still pan with the map controls beside its markers.
    if (size === original) await send(() => page.keyboard.press('0'));
    else await send(() => page.locator('.om-controls').getByRole('button', { name: 'West', exact: true }).click());
    assert.deepEqual(center(), [x, y, z]);
  }
  await page.setViewportSize(original);
  await send(() => page.keyboard.press('Escape'));
}

// Pan away from the player before zooming so an implicit recenter is visible.
// Finding, hiding and deleting a note must leave the survivor in place.
async function checkOvermapKeys(page, messages) {
  const initial = messages.at(-1).snapshot;
  const notes = () => messages.at(-1).snapshot.map_notes;
  const press = key => page.keyboard.press(key);
  const step = async (key, mode = 'overmap', activate = press) => {
    const before = messages.length;
    await activate(key);
    await waitFor(() => messages.length > before, 'overmap key ' + key);
    const { snapshot, reply } = messages.at(-1);
    assert.notEqual(reply, 'refused', key);
    assert.equal(snapshot.mode, mode, key);
    assert.equal(snapshot.action, initial.action);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await step('m');
  await page.locator('#screen-modal .om-note-tools').waitFor();
  const [x, y, z] = notes().center;
  await checkEdgeScroll(page, messages);
  await step('0');
  assert.deepEqual(notes().center, [x, y, z]);
  await step('ArrowRight');
  const lines = page.locator('.scenario-chart .screen-pre .screen-line');
  const checkChart = async (width = 63, height = 29) => {
    assert.deepEqual(notes().center, [x + 1, y, z]);
    const column = Math.floor(width / 2);
    const index = Math.floor(height / 2);
    await page.waitForFunction(({ height, index, column }) => {
      const rows = document.querySelectorAll('.scenario-chart .screen-pre .screen-line');
      return rows.length === height && Array.from(rows[index].textContent)[column - 1] === '@';
    }, { height, index, column });
    const middle = lines.nth(index);
    const row = Array.from(await middle.textContent());
    assert.equal(row.length, width);
    // A narrow viewport clips the chart around its cursor, while the
    // actual characters retain a readable minimum size at every scale.
    const bounds = await middle.evaluate(line => {
      const grid = line.parentElement;
      const viewport = grid.closest('.om-viewport');
      const box = viewport.getBoundingClientRect();
      const legend = viewport.parentElement.querySelector('.overmap-legend').getBoundingClientRect();
      const visible = box.width > 0 && box.height > 0 &&
        (box.right <= legend.left + 1 || box.bottom <= legend.top + 1);
      // A police station or pond can have the cursor's blue background.
      // Inspect the span actually under the reticle, even in a run of cells.
      const cell = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      const centered = line.contains(cell) && cell.matches('.xt-bg-4');
      const fg = Number(cell?.className.match(/\bxt-fg-(\d+)\b/)?.[1]);
      return { visible, centered, fg, font: parseFloat(getComputedStyle(line).fontSize) };
    });
    assert(bounds.visible && bounds.centered && bounds.font >= 10,
      `overmap ${width}×${height} keeps the cursor clear of the legend: ${JSON.stringify(bounds)}`);
    return { glyph: row[column], fg: bounds.fg };
  };
  const clickRelative = async (dx, dy, expected) => {
    const point = await page.locator('.scenario-chart .screen-pre').evaluate((grid, [dx, dy]) => {
      const box = grid.getBoundingClientRect();
      const rows = grid.querySelectorAll('.screen-line');
      const width = Array.from(rows[0].textContent).length;
      return [box.x + box.width * (0.5 + dx / width), box.y + box.height * (0.5 + dy / rows.length)];
    }, [dx, dy]);
    const before = messages.length;
    await page.mouse.click(...point);
    await waitFor(() => messages.length > before, 'select overmap tile');
    assert.deepEqual(notes().center, expected);
    assert.equal(messages.at(-1).snapshot.action, initial.action);
    assert.deepEqual(messages.at(-1).snapshot.hud.place, initial.hud.place);
  };
  const original = page.viewportSize();
  await checkChart(63, 29);
  // Go all the way around the scale in each direction. Both wrap points
  // must keep the cursor visible on short and narrow displays.
  for (const [key, viewport, sizes] of [
    ['Z', { width: 320, height: 568 }, [[127, 59], [255, 119], [15, 7], [31, 15], [63, 29]]],
    ['z', { width: 568, height: 300 }, [[31, 15], [15, 7], [255, 119], [127, 59], [63, 29]]],
  ]) {
    await page.setViewportSize(viewport);
    for (const [width, height] of sizes) {
      await step(key);
      await checkChart(width, height);
      if (width === 255 || width === 15) {
        await clickRelative(1, -1, [x + 2, y - 1, z]);
        await clickRelative(-1, 1, [x + 1, y, z]);
      }
    }
  }
  await page.setViewportSize(original);
  await press('N');
  const note = page.locator('input.om-note-text');
  await note.fill('Shelter entrance 89Q');
  await page.locator('input.om-note-symbol').fill('!');
  await page.locator('select.om-note-color').selectOption('r');
  assert.equal(await note.inputValue(), 'r;!:Shelter entrance 89Q');
  await note.focus();
  await step('Enter');
  const current = page.locator('.om-note-tools .om-note-current');
  await current.filter({ hasText: 'Shelter entrance' }).waitFor();
  assert.deepEqual(await checkChart(), { glyph: '!', fg: 9 });
  await press('G');
  await current.waitFor({ state: 'hidden' });
  await press('G');
  await current.waitFor();
  await step('0');
  assert.deepEqual(notes().center, [x, y, z]);
  // Use two unique private notes so nearby terrain cannot change the
  // result count. Escape restores the origin and Enter keeps the match.
  await press('N');
  await note.fill('Supply annex 89Q');
  await step('Enter');
  await page.setViewportSize({ width: 320, height: 568 });
  const query = page.locator('input.om-search-input');
  const missing = '89q,-annex,-entrance';
  const searchMissing = async () => {
    await page.locator('.om-search-open').click();
    await query.fill(missing);
    await step('Enter');
    await page.locator('.om-search-empty').waitFor();
    assert(await page.locator('#mobile-dpad').isVisible(), 'overmap search has no pan buttons of its own');
    assert.equal(notes().search.count, 0);
  };
  // Dismissing a failed search must preserve the inspected square even
  // away from the survivor. Only slash should reopen the previous query.
  await step('ArrowRight');
  for (const key of ['Enter', 'Escape']) {
    await searchMissing();
    await step(key);
    await page.locator('.om-search-open').waitFor();
    assert.equal(notes().search, undefined);
    assert.deepEqual(notes().center, [x + 1, y, z]);
    assert.equal(await query.count(), 0);
  }
  await step('0');
  await searchMissing();
  await press('/');
  assert.equal(await query.inputValue(), missing);
  await press('Escape');
  await query.waitFor({ state: 'hidden' });
  await page.getByRole('button', { name: 'Search again' }).click();
  assert.equal(await query.inputValue(), missing);
  const term = 'annex 89q,shelter entrance 89q,-road';
  await query.fill(term);
  await step('Enter');
  const results = page.locator('.om-search-results');
  await results.filter({ hasText: '1/2' }).waitFor();
  assert.deepEqual(notes().search.origin, [x, y, z]);
  assert.equal(notes().search.term, term);
  assert.equal(await page.locator('.scenario-chart .om-interactive').count(), 0);
  await step('Shift+Tab');
  assert.deepEqual(notes().center, [x + 1, y, z]);
  assert.equal(notes().search.index, 1);
  await step('Escape');
  assert.deepEqual(notes().center, [x, y, z]);
  await results.waitFor({ state: 'hidden' });
  await press('/');
  await query.fill(term);
  await step('Enter');
  await results.filter({ hasText: '1/2' }).waitFor();
  await step('Tab');
  await results.filter({ hasText: '2/2' }).waitFor();
  await step('Enter');
  await results.waitFor({ state: 'hidden' });
  assert.deepEqual(notes().center, [x + 1, y, z]);
  await step('0');
  await press('D');
  await step('Y');
  assert.equal(notes().entries.length, 1);
  await press('L');
  await page.locator('input.om-note-search').fill('entrance');
  assert.equal(await page.locator('.om-note-list button').count(), 1);
  // The manager locates a remote note before asking for its danger radius.
  await page.setViewportSize({ width: 320, height: 568 });
  const dialog = page.locator('dialog.om-note-dialog[open]');
  await dialog.getByRole('button', { name: 'M Danger' }).click();
  const radius = dialog.locator('input.om-note-radius');
  await radius.waitFor();
  assert.deepEqual(notes().center, [x + 1, y, z]);
  await radius.fill('21');
  assert(await dialog.getByRole('button', { name: 'Enter Mark' }).isDisabled());
  await radius.fill('1');
  await step('Enter');
  assert.equal(notes().entries[0].danger_radius, 1);
  await dialog.locator('.om-note-list .om-note-warning').filter({ hasText: 'radius 1' }).waitFor();
  assert.equal(await dialog.locator('input.om-note-search').inputValue(), 'entrance');
  await step('Enter');
  await step('0');
  assert.equal(notes().dangerous, true);
  await page.locator('.om-note-tools .om-note-warning').filter({ hasText: 'Dangerous area' }).waitFor();
  await press('L');
  await step('Enter');
  assert.deepEqual(notes().center, [x + 1, y, z]);
  await checkOvermapTouch(page, step);
  assert.deepEqual(notes().explored, [[x + 1, y, z]]);
  assert.deepEqual(notes().path, [[x + 1, y, z]]);
  assert.deepEqual(notes().waypoint, [x + 1, y, z]);
  // The note still covers the path. Clear all three marks with the keys.
  assert.deepEqual(await checkChart(), { glyph: '!', fg: 9 });
  for (const key of ['c', 'P', 'E']) await step(key);
  await page.setViewportSize(original);
  await press('D');
  await dialog.waitFor();
  await press('n');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal(notes().entries.length, 1);
  await press('D');
  await dialog.waitFor();
  await step('Y');
  assert.deepEqual(notes().entries, []);
  await current.waitFor({ state: 'hidden' });
  // The cursor is still one tile east of the shelter. A mark must not
  // spend a turn, move the survivor, or replace the underlying terrain.
  const at = [x + 1, y, z];
  assert.deepEqual(notes().center, at);
  const terrain = await checkChart();
  await step('E');
  assert.deepEqual(notes().explored, [at]);
  await page.locator('.om-mark[aria-keyshortcuts="Shift+E"][aria-pressed="true"]').waitFor();
  assert.deepEqual(await checkChart(), { glyph: terrain.glyph, fg: 8 });
  await step('P');
  assert.deepEqual(notes().path, [at]);
  await page.locator('.om-mark[aria-keyshortcuts="Shift+P"][aria-pressed="true"]').waitFor();
  assert.deepEqual(await checkChart(), { glyph: '!', fg: 12 });
  await step('c');
  assert.deepEqual(notes().waypoint, at);
  await page.locator('.om-waypoint').filter({ hasText: '1 tile →' }).waitFor();
  await step('0');
  assert.deepEqual(notes().center, [x, y, z]);
  await page.locator('.om-mark[aria-keyshortcuts="Shift+E"][aria-pressed="false"]').waitFor();
  await page.locator('.om-mark[aria-keyshortcuts="c"][aria-pressed="true"]').waitFor();
  // BN clears an existing waypoint even when the cursor has moved.
  await step('c');
  assert.equal(notes().waypoint, undefined);
  await step('ArrowRight');
  await step('P');
  assert.deepEqual(notes().path, []);
  await step('E');
  assert.deepEqual(notes().explored, []);
  await page.locator('.om-mark[aria-keyshortcuts="Shift+E"][aria-pressed="false"]').waitFor();
  assert.deepEqual(await checkChart(), terrain);
  await step('Escape', 'move');
  // A waypoint on these stairs must remain visible after the chart closes,
  // including when its horizontal coordinates are the same as the player's.
  for (const [level, glyph] of [['<', '^'], ['>', 'v']]) {
    await step('m');
    await step('0');
    await step(level);
    await step('c');
    assert.deepEqual(notes().waypoint, [x, y, z + (level === '<' ? 1 : -1)]);
    await step('Escape', 'move');
    await page.waitForFunction(want =>
      document.querySelector('.bn-overmap .om-here.om-target')?.textContent === want, glyph);
    await step('m');
    await step('c');
    await step('Escape', 'move');
    await page.waitForFunction(() => document.querySelector('.bn-overmap .om-here')?.textContent.trim() !== '');
  }
  // Ordinary map shortcuts all close the map without travelling.
  for (const key of ['Enter', 'm', 'q', 'Q', 'Space']) {
    await step('m');
    await step('ArrowRight');
    await step(key, 'move');
  }
}

// Remap a pair of occupied gameplay keys, then use the new inventory
// shortcut. Category mode, touches and item actions all share the same row.
async function checkInventoryKeys(page, messages) {
  const start = messages.at(-1).snapshot;
  const press = key => page.keyboard.press(key);
  const binding = page.locator('#help-modal [data-binding=inventory]');
  const help = page.locator('#help-modal');
  const initial = messages.length;
  await press('?');
  await binding.click();
  await press('m');
  await help.locator('.binding-hint').filter({ hasText: 'Swap keys' }).waitFor();
  await press('n');
  assert.equal(await binding.locator('kbd').innerText(), 'i');
  await binding.click();
  await press('m');
  await press('Y');
  await binding.locator('kbd').filter({ hasText: /^m$/ }).waitFor();
  await press('Escape');
  await help.waitFor({ state: 'hidden' });
  assert.equal(messages.length, initial);

  await press('m');
  const sheet = page.locator('#screen-modal .inventory-sheet');
  const rows = sheet.locator('.inventory-row');
  await rows.first().waitFor();
  const state = () => messages.at(-1).snapshot;
  assert.equal(state().item_action, 'inventory');
  await press('Tab');
  await sheet.locator('.inventory-tools [aria-pressed=true]').waitFor();
  // Grouping by category can reorder the items on this page.
  const second = state().inventory.rows[1];
  await rows.nth(1).click();
  await sheet.locator('.inventory-detail .inventory-name').filter({ hasText: second.name }).waitFor({ state: 'attached' });
  assert.equal(state().inventory.selected, 1);
  // The phone shows the card below the rows. A wider phone also shows
  // the position column. Neither should print the item's physical id.
  const wide = page.viewportSize();
  for (const width of [390, 520]) {
    await page.setViewportSize({ width, height: 844 });
    await sheet.locator('.inventory-source').waitFor();
    assert.equal(await sheet.locator('.inventory-name').innerText(), second.name);
    assert.doesNotMatch(await sheet.innerText(), /#\d+/);
  }
  await page.setViewportSize(wide);
  await press('Enter');
  const choices = sheet.locator('.inventory-action');
  await choices.first().waitFor();
  assert.equal(state().item_action, 'inventory_item');
  // Replay uses b, : and . for read, reload and confirm. Physical keys
  // must leave the action list alone. Esc is the only expected reply.
  const detail = messages.length;
  const actions = await choices.allTextContents();
  for (const key of ['b', ':', '.']) {
    await press(key);
    assert.deepEqual(await choices.allTextContents(), actions, key);
    assert.equal(messages.length, detail, key);
  }
  await press('Escape');
  await sheet.locator('.inventory-tools').waitFor();
  assert.equal(messages.length, detail + 1, 'a replay shortcut reached the server');
  assert.equal(state().item_action, 'inventory');
  assert.equal(state().action, start.action);
  assert.deepEqual(state().hud.clock, start.hud.clock);
  assert.equal(state().inventory.selected, 1);
  assert.equal(state().inventory.rows[1].id, second.id);
  await press('Escape');
  await sheet.waitFor({ state: 'hidden' });
  assert.equal(state().mode, 'move');
  assert.equal(state().action, start.action);
  assert.deepEqual(state().hud.place, start.hud.place);
  await press('?');
  await help.getByText('Restore defaults', { exact: true }).click();
  await press('Y');
  await binding.locator('kbd').filter({ hasText: /^i$/ }).waitFor();
  await press('Escape');
  await help.waitFor({ state: 'hidden' });
}

// The filtered recipe and its batch cursor must survive the result dialog.
// All of these commands are free, including r to clear a search.
async function checkRecipeBrowser(page, messages) {
  const initial = messages.at(-1).snapshot;
  const screen = page.locator('#screen-modal');
  const press = async (key, mode = 'crafting') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'crafting shortcut ' + key);
    const { snapshot } = messages.at(-1);
    assert.equal(snapshot.mode, mode, key);
    assert.equal(snapshot.action, initial.action, key);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await press('&');
  const active = screen.locator('.recipe-categories [aria-pressed=true]');
  const subtab = screen.locator('.recipe-subcategories [aria-pressed=true]');
  const rows = screen.locator('.recipe-list .screen-row');
  const detail = screen.locator('.recipe-detail');
  await subtab.filter({ hasText: /^FAVORITE$/i }).waitFor();
  await screen.locator('.recipe-category-link').filter({ hasText: /WEAPON/i }).click();
  await active.filter({ hasText: /^WEAPON\b/i }).waitFor();
  await screen.locator('.recipe-subcategories .recipe-tab').filter({ hasText: /^PIERCING\b/i }).click();
  await subtab.filter({ hasText: /^PIERCING\b/i }).waitFor();
  assert(await rows.count() <= 51);
  await rows.filter({ hasText: /pointy stick/i, hasNotText: /long/i }).click();
  // A wide window shows the name over the product, as BN does. The column of
  // the requirements has no title there, and a phone shows it with the number.
  const name = detail.locator('.recipe-product-name').filter({ hasText: /^pointy stick$/i });
  const title = detail.locator('.detail-pane-title');
  await name.waitFor();
  await title.waitFor({ state: 'hidden' });
  await detail.getByText(/1 tool with cutting of 1 or more\./).waitFor();
  await detail.getByText(/1 broom OR/).waitFor();
  assert.equal(await detail.locator('.recipe-start').isDisabled(),
    Boolean(messages.at(-1).snapshot.recipes.details.problem));
  await press('*');
  await press('Shift+Tab');
  await rows.filter({ hasText: /★ pointy stick/i }).waitFor();
  await press('*');
  await press('Tab');
  await active.filter({ hasText: /^WEAPON\b/i }).waitFor();
  await press('f');
  await screen.locator('.recipe-search').waitFor();
  assert.equal(await screen.locator('.recipe-list .screen-row:enabled').count(), 0);
  for (const key of 'pointy_stick') await press(key);
  await press('Enter');
  await screen.filter({ hasText: /pointy stick/i }).waitFor();
  await press('b');
  await press('ArrowDown');
  await screen.filter({ hasText: /2\s*\/\s*50/ }).waitFor();
  await press('e');
  await screen.filter({ hasText: /Recipe result/i }).waitFor();
  await press('Escape');
  await screen.filter({ hasText: /2\s*\/\s*50/ }).waitFor();
  await rows.nth(2).click();
  await screen.filter({ hasText: /3\s*\/\s*50/ }).waitFor();
  await screen.locator('.recipe-list .screen-row.selected').filter({ hasText: /^×3\s+pointy stick$/i }).waitFor();
  await name.waitFor();
  await detail.getByText(/3 broom OR/).waitFor();
  const wide = page.viewportSize();
  for (const [width, height] of [[390, 844], [320, 568]]) {
    await page.setViewportSize({ width, height });
    await title.filter({ hasText: /^pointy stick\s+×3$/i }).waitFor();
  }
  await page.setViewportSize(wide);
  await press('b');
  await press('r');
  await active.filter({ hasText: /^WEAPON\b/i }).waitFor();
  assert.equal(messages.at(-1).snapshot.recipes.filter, '');
  await press('Escape', 'move');
}


// Selecting a building is free. The second Escape leaves the list after
// the first one cancels placement, with neither action changing the map.
async function checkConstructionBrowser(page, messages) {
  const initial = messages.at(-1).snapshot;
  const screen = page.locator('#screen-modal');
  const press = async (key, mode = 'homestead') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'construction shortcut ' + key);
    const { snapshot } = messages.at(-1);
    assert.equal(snapshot.mode, mode, key);
    assert.equal(snapshot.action, initial.action, key);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await press('*');
  await screen.filter({ hasText: /CONSTRUCTION\s+‹ All ›/ }).waitFor();
  await press('Tab');
  await screen.filter({ hasText: /‹ Constructions ›/ }).waitFor();
  await press('Shift+Tab');
  await press('f');
  for (const key of 'crafting_spot') await press(key);
  await press('Enter');
  await screen.filter({ hasText: /Make crafting spot/i }).waitFor();
  await press('*');
  await screen.filter({ hasText: /★ Make crafting spot/i }).waitFor();
  await press('r');
  await press('ArrowLeft');
  await screen.filter({ hasText: /‹ Favorite ›/ }).waitFor();
  await press('Enter');
  await screen.filter({ hasText: /Where to build/i }).waitFor();
  await press('Escape');
  await screen.filter({ hasText: /‹ Favorite ›/ }).waitFor();
  await press('*');
  await screen.filter({ hasText: /No matching constructions/ }).waitFor();
  // A touch pick selects a stable project id. Only a subsequent direction
  // would start work, so this browser check can safely cancel and continue.
  const rows = screen.locator('.construction-projects .screen-row');
  await screen.locator('.construction-tab').filter({ hasText: /^All$/ }).click();
  await rows.nth(1).waitFor();
  assert(await rows.count() <= 51);
  await rows.nth(1).click();
  await waitFor(() => messages.at(-1).snapshot.construction?.selected === 1, 'second construction');
  const project = messages.at(-1).snapshot.construction.details;
  assert.equal(await screen.locator('.construction-detail .detail-pane-title').innerText(), project.name);
  await screen.locator('.legend-btn').filter({ hasText: /Toggle unavailable/ }).click();
  await waitFor(() => messages.at(-1).snapshot.construction?.ready_only, 'available projects');
  const beforeProject = messages.length;
  await rows.filter({ hasText: /Make crafting spot/i }).click();
  await waitFor(() => messages.length > beforeProject &&
    /Make crafting spot/i.test(messages.at(-1).snapshot.construction?.details?.name), 'select crafting spot');
  await screen.locator('.construction-site').filter({ hasText: /Build/ }).click();
  await screen.filter({ hasText: /Where to build/i }).waitFor();
  const directions = messages.at(-1).snapshot.construction.details.directions;
  assert(directions.length > 0);
  assert.equal(await screen.locator('.construction-site:enabled').count(), directions.length);
  await press('Escape');
  await press('Escape', 'move');
}
