// Run with node crates/scripts/web-bn-vehicle-live.mjs PATH_TO_CRT [chromium firefox webkit].
import assert from 'node:assert/strict';
import {
  cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { restoreRepeats, SceneReconstructor } from '../crt/web/protocol.js';
import { received, waitFor, withBrowsers, withServer } from './web-browser.mjs';

/// Open the page and collect what the server and the page say.
async function connect(context, origin) {
  const page = await context.newPage();
  const errors = [];
  const messages = [];
  const commands = [];
  const scenes = new SceneReconstructor();
  page.on('pageerror', error => errors.push(error.message));
  page.on('websocket', socket => {
    socket.on('framereceived', ({ payload }) => {
      const frame = received(page, payload);
      if (!frame.snapshot) return;
      // Measure the incoming scene before expanding its delta into a full map.
      frame.sceneBytes = Buffer.byteLength(JSON.stringify(frame.snapshot.scene ?? null));
      restoreRepeats(frame.snapshot, messages.at(-1)?.snapshot);
      frame.snapshot.scene = scenes.apply(frame.snapshot.scene);
      messages.push(frame);
    });
    socket.on('framesent', ({ payload }) => {
      const frame = JSON.parse(payload);
      if (frame.type === 'command') commands.push(frame.command);
    });
  });
  await page.goto(origin, { waitUntil: 'domcontentloaded' });
  return { page, messages, commands, errors };
}

/// Start a new character in an open field, where seed 42 parks the vehicle of
/// the profession.
async function create(context, origin, scenario = 'wilderness', profession = 'biker') {
  const { page, messages, commands, errors } = await connect(context, origin);
  await page.locator('html[lang=en] [data-creation=custom]').waitFor();
  await page.keyboard.press('u');
  await page.locator('[data-id=free] .cg-pick').click();
  await page.locator('#cg-tab-scenario').click();
  await page.locator(`[data-id=${scenario}] .cg-pick`).click();
  await page.selectOption('#cg-location', 'sloc_field');
  await page.locator('#cg-tab-profession').click();
  await page.locator(`[data-id=${profession}] .cg-pick`).click();
  await page.locator('#cg-tab-overview').click();
  await page.fill('#cg-name', 'Rider');
  await page.locator('#cg-next:enabled').click();
  await waitFor(() => messages.some(m => m.type === 'welcome' && m.role === 'player'), `${profession} welcome`);
  await page.locator('#btn-character').filter({ hasText: 'Rider' }).waitFor();
  await page.locator('#status-banner').waitFor({ state: 'hidden' });
  return { page, messages, commands, errors };
}

/// The helicopter pilot of BN's last flight walks aboard, takes off, flies
/// east and lands. The buttons and the panel must show what the keys do, the
/// ground must stay in sight, and a step in the air must stay a small frame.
async function fly(context, origin) {
  const { page, errors, messages } = await create(context, origin, 'last_flight', 'heli_pilot_scenario');
  const current = () => messages.at(-1).snapshot;
  const press = async key => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'flight input ' + key);
    return current();
  };
  // Approach through the sliding door, then move right onto the pilot's seat.
  for (const key of [...Array(3).fill('ArrowLeft'), ...Array(9).fill('ArrowUp'), 'ArrowRight', '^']) await press(key);
  assert.equal(current().hud.vehicle_hud.cruise, undefined, 'aircraft use direct throttle');
  const craft = () => current().hud.vehicle_hud.flight;
  assert.equal(craft().altitude, 0);
  assert.ok(craft().lift > 100, 'the rotors must carry the craft');
  assert.deepEqual(['<', '>'].filter(key => !current().actions.some(a => a.key === key)), [], 'buttons for touch');
  await press('<');
  await press('<');
  assert.deepEqual([current().scene.floor, craft().altitude, craft().flying], [2, 2, true]);
  await page.getByText(/altitude/i).first().waitFor();
  const sizes = [];
  for (let i = 0; i < 3; i++) {
    const { scene } = await press('ArrowUp');
    assert.equal(scene.floor, 2);
    sizes.push(messages.at(-1).sceneBytes);
  }
  assert.ok(Math.max(...sizes) < 200_000, `frames in the air: ${sizes}`);
  assert.equal(current().hud.vehicle_hud.speed, 3);
  for (let i = 0; i < 4 && current().hud.vehicle_hud.speed; i++) await press('Space');
  await press('>');
  await press('>');
  assert.deepEqual([current().scene.floor, craft().altitude, craft().flying], [0, 0, false]);
  const { action } = current();
  await press('>');
  assert.equal(current().action, action, 'a refused descent takes no turn');
  await page.getByText('You are already landed!').filter({ visible: true }).first().waitFor();
  assert.deepEqual(errors, []);
}

/// Approach just the front wheel of the motorcycle so the two e presses test
/// automatic targeting and the actual examine menu. Only the walk should cost
/// time or leave replay commands.
async function inspect(context, origin) {
  const { page, messages, commands, errors } = await create(context, origin);
  const current = () => messages.at(-1).snapshot;
  const start = current().scene;
  const wheel = start.cells.find(c => start.ids[c.contents?.vehicle?.part] === 'wheel_motorbike');
  assert.ok(wheel, 'the new biker must see the front wheel');
  const press = key => page.keyboard.press(key);
  let parked;
  async function step(input, panel) {
    const before = messages.length;
    if (typeof input === 'string') await press(input);
    else await input();
    await waitFor(() => messages.length > before, 'motorcycle input ' + input);
    const state = current();
    assert.equal(messages.at(-1).reply, 'done', String(input));
    assert.equal(state.mode, panel ? 'panel' : 'move', String(input));
    assert.equal(state.list?.id, panel, String(input));
    if (parked) {
      assert.equal(state.action, parked.action);
      assert.deepEqual(state.hud.clock, parked.hud.clock);
      assert.deepEqual(state.scene.player.at, parked.scene.player.at);
      assert.deepEqual(state.scene.window.origin, parked.scene.window.origin);
    }
    return state;
  }
  await step('9');
  for (let i = 0; i < 6; i++) await step('ArrowUp');
  parked = current();
  assert.deepEqual(parked.scene.player.at, { x: wheel.at.x + 1, y: wheel.at.y + 1 });
  const modal = page.locator('#list-modal');
  const panel = 'vehicle-inspection';
  const scale = async percent => {
    await modal.locator('.vehicle-grid[data-zoom="' + percent + '"]').waitFor();
    assert.equal(await modal.locator('.vehicle-scale').textContent(), percent + '%');
    assert.equal(await page.locator('#zoom-value').textContent(), '32px');
  };
  const open = async () => {
    const examine = await step('e', 'examine');
    assert.equal(examine.map, false);
    assert.ok(examine.list.rows.some(row => row.shortcut === 'e' && row.enabled));
    const { list } = await step('e', panel);
    const plan = list.vehicle_plan;
    assert.equal(plan.name, 'Motorcycle');
    assert.equal(plan.mounts.length, 4);
    const front = plan.mounts.find(m => m.y === -2);
    assert.ok(front.parts.some(p => p.name === 'motorbike wheel'));
    assert.equal(list.rows.find(r => r.selected).id, front.row);
    await scale(100);
    assert.equal(await modal.locator('.vehicle-mount').count(), plan.mounts.length);
    assert.equal(await modal.locator('.vehicle-mount.selected').getAttribute('data-row-id'), String(front.row));
    await modal.locator('.vehicle-parts').filter({ hasText: 'motorbike wheel' }).waitFor();
    assert.match(await modal.locator('.vehicle-parts').textContent(), /Description:/);
    assert.match(await modal.locator('.vehicle-overview').textContent(), /Engines: Safe.*Max.*gasoline.*Batteries: [+-]\d+ W/);
    const status = await modal.locator('.vehicle-summary').textContent();
    for (const label of ['Safe/Top Speed:', 'Acceleration:', 'Air drag:', 'Rolling drag:', 'Static drag:', 'Offroad:', 'Fuel:']) {
      assert.ok(status.includes(label), label);
    }
    return plan;
  };
  const plan = await open();
  const before = commands.length;
  for (const [key, percent] of [['z', 200], ['Shift+KeyZ', 100], ['z', 200]]) {
    await press(key);
    await scale(percent);
  }
  const handle = plan.mounts.find(m => m.y === -1);
  const next = await step('ArrowDown', panel);
  assert.equal(next.list.rows.find(r => r.selected).id, handle.row);
  assert.deepEqual(commands.slice(before), [{ cmd: 'choose', panel, row: handle.row, action: ' ' }]);
  await scale(200);
  await modal.locator('.vehicle-parts').filter({ hasText: 'headlight' }).waitFor();

  const editor = await step('e', panel);
  assert.ok(editor.list.edit);
  const field = modal.locator('.vehicle-editor .edit-input');
  await field.fill('임시 이름 ');
  await page.keyboard.type('zZ');
  assert.equal(await field.inputValue(), '임시 이름 zZ');
  const cancelled = await step('Escape', panel);
  assert.equal(cancelled.list.vehicle_plan.name, plan.name);
  await scale(200);
  await step('Escape');
  await modal.waitFor({ state: 'hidden' });
  await open();
  await step(() => modal.locator('.vehicle-header .control-btn').click());
  await modal.waitFor({ state: 'hidden' });
  assert.equal(current().map, true);
  assert.deepEqual(errors, []);
}

/// From the inspected front wheel, mount up and set 12 km/h. The speed
/// line, game clock and rider position must agree before the first turn.
async function cruise(context, origin) {
  const { page, messages, errors } = await connect(context, origin);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.locator('#btn-character').filter({ hasText: 'Rider' }).waitFor();
  await page.locator('#status-banner').waitFor({ state: 'hidden' });
  const press = async key => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'driving input ' + key);
    assert.equal(messages.at(-1).reply, 'done', key);
    return messages.at(-1).snapshot;
  };
  for (const key of ['ArrowLeft', 'ArrowLeft', 'ArrowLeft', 'ArrowUp']) await press(key);
  const parked = await press('^');
  assert.equal(parked.hud.vehicle_hud.cruise, 0);
  for (const target of [1, 2]) {
    const { hud, scene } = await press('k');
    assert.deepEqual([hud.vehicle_hud.speed, hud.vehicle_hud.cruise], [0, target]);
    assert.deepEqual(hud.clock, parked.hud.clock);
    assert.deepEqual(scene.player.at, parked.scene.player.at);
  }
  await page.locator('#bn-vehicle .bn-wield-line').filter({ hasText: 'km/h : 0 > 12' }).waitFor();
  assert.equal((await press('.')).hud.vehicle_hud.speed, 1);
  assert.equal((await press('5')).hud.vehicle_hud.speed, 2);
  await press('^');
  assert.equal((await press('c')).hud.vehicle_hud.cruise, undefined);
  assert.equal((await press('k')).hud.vehicle_hud.speed, 3);
  assert.deepEqual(errors, []);
}

/// The same biker owns a double-decker bus here. The survivor walks to its
/// door, and the BN keys < and > climb the stairs on the map and change the
/// deck in view in the vehicle window, where a touch on the buttons does the
/// same. On a narrow screen the buttons must stay in the window.
async function climb(context, origin, shots) {
  const { page, messages, errors } = await create(context, origin);
  const current = () => messages.at(-1).snapshot;
  const step = async input => {
    const before = messages.length;
    if (typeof input === 'string') await page.keyboard.press(input);
    else await input();
    await waitFor(() => messages.length > before, 'bus input ' + input);
    assert.equal(messages.at(-1).reply, 'done', String(input));
    return current();
  };
  const shot = async name => {
    if (shots) await page.screenshot({ path: join(shots, name + '.png') });
  };
  const part = at => {
    const { ids, cells } = current().scene;
    const parts = cells.filter(c => c.contents?.vehicle);
    return ids[parts.find(c => c.at.x === at.x && c.at.y === at.y)?.contents.vehicle.part];
  };
  const under = () => [current().scene.floor, part(current().scene.player.at)];
  const deck = state => state.list.vehicle_plan.deck.name;

  // The bus stands north-west of the survivor. Its rear door is next to the stairs.
  const { ids, cells } = current().scene;
  const stairs = cells.find(c => ids[c.contents?.vehicle?.part] === 'vehicle_stairs').at;
  assert.equal(part({ x: stairs.x, y: stairs.y + 1 }), 'door');
  while (current().scene.player.at.y > stairs.y + 2) await step('7');
  while (current().scene.player.at.x > stairs.x) await step('ArrowLeft');
  while (current().scene.player.at.y > stairs.y) await step('ArrowUp');
  assert.deepEqual(under(), [0, 'vehicle_stairs']);
  await shot('lower');
  await step('<');
  assert.deepEqual(under(), [1, 'vehicle_stair_landing']);
  assert.deepEqual(current().scene.player.at, stairs);
  await shot('upper');

  await step('e');
  await step('4');
  assert.equal(deck(await step('e')), 'Deck +1');
  const label = page.locator('#list-modal .vehicle-decks');
  await label.filter({ hasText: 'Deck +1' }).waitFor();
  await shot('window-upper');
  assert.equal(deck(await step('>')), 'Deck +0');
  await label.filter({ hasText: 'Deck +0' }).waitFor();
  const up = () => label.getByRole('button').first().click();
  const above = await step(up);
  assert.equal(deck(above), 'Deck +1');
  // The mirrors of the lower deck stick out.
  assert.equal(above.list.vehicle_plan.deck.outline.length, 2);
  await page.setViewportSize({ width: 320, height: 568 });
  for (const button of await label.getByRole('button').all()) {
    const { x, width } = await button.boundingBox();
    assert.ok(x >= 0 && x + width <= 320, 'the deck buttons fit a narrow screen');
  }
  await shot('window-narrow');
  const empty = await step(up);
  assert.equal(deck(empty), 'Deck +2');
  assert.ok(empty.list.vehicle_plan.mounts.every(mount => mount.parts.length === 0));
  await shot('window-empty');
  while (current().list) await step('Escape');
  await step('>');
  assert.deepEqual(under(), [0, 'vehicle_stairs']);
  await step('<');
  await step('e');
  await step('4');
  await step('e');
  assert.equal(deck(await step('<')), 'Deck +2');
  assert.deepEqual(errors, []);
}

/// The game was saved upstairs with the window on the deck above. Both must
/// be there again.
async function resume(context, origin) {
  const { page, messages, errors } = await connect(context, origin);
  await page.locator('#list-modal .vehicle-decks').filter({ hasText: 'Deck +2' }).waitFor();
  const { scene, list } = messages.at(-1).snapshot;
  assert.equal(list.vehicle_plan.deck.name, 'Deck +2');
  assert.equal(scene.floor, 1);
  assert.deepEqual(errors, []);
}

/// A mod that gives the biker the double-decker bus, next to a copy of the
/// data, because the game looks for mods beside its JSON.
function busMod(root) {
  const source = process.env.CRT_BN_TEST_DATA_DIR
    ? pathToFileURL(resolve(process.env.CRT_BN_TEST_DATA_DIR))
    : new URL('../../data/json', import.meta.url);
  const data = join(root, 'data', 'json');
  const mods = join(root, 'data', 'mods');
  cpSync(source, data, { recursive: true });
  cpSync(new URL('../../data/mods/bn', import.meta.url), join(mods, 'bn'), { recursive: true });
  mkdirSync(join(mods, 'bus'));
  writeFileSync(join(mods, 'bus', 'modinfo.json'), JSON.stringify([
    { type: 'MOD_INFO', id: 'bus', name: 'Bus', dependencies: ['bn'] },
    { type: 'profession', id: 'biker', 'copy-from': 'biker', vehicle: 'bus_double_decker' },
  ]));
  // The server finds the page and the tiles relative to the data.
  mkdirSync(join(root, 'crates', 'crt'), { recursive: true });
  symlinkSync(new URL('../crt/web', import.meta.url), join(root, 'crates', 'crt', 'web'), 'junction');
  symlinkSync(new URL('../../gfx', import.meta.url), join(root, 'gfx'), 'junction');
  return ['--data-dir', data, '--mods-dir', mods, '--mods', 'bus'];
}

await withBrowsers(async (browser, engine) => {
  const dir = mkdtempSync(join(tmpdir(), 'crt-bike-'));
  try {
    const save = join(dir, 'manual.json');
    const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', '42', '--save', save];
    if (process.env.CRT_BN_TEST_DATA_DIR) args.push('--data-dir', process.env.CRT_BN_TEST_DATA_DIR);
    await withServer(browser, dir, args, async ({ context, origin, stop }) => {
      await inspect(context, origin);
      await stop();
    });
    const { game } = JSON.parse(readFileSync(save, 'utf8'));
    assert.equal(game.character.profession, 'biker');
    assert.equal(game.actions, '9wwwwww');
    console.log(engine, 'motorcycle examination OK');
    const ride = ['--web', '127.0.0.1:0', '--lang', 'en', '--save', save, '--load', save];
    if (process.env.CRT_BN_TEST_DATA_DIR) ride.push('--data-dir', process.env.CRT_BN_TEST_DATA_DIR);
    await withServer(browser, dir, ride, ({ context, origin }) => cruise(context, origin));
    console.log(engine, 'motorcycle cruise control OK');
    const flight = join(dir, 'flight.json');
    await withServer(browser, dir, args.map(a => a === save ? flight : a), async ({ context, origin, stop }) => {
      await fly(context, origin);
      await stop();
    });
    const { game: pilot } = JSON.parse(readFileSync(flight, 'utf8'));
    assert.equal(pilot.character.profession, 'heli_pilot_scenario');
    console.log(engine, 'helicopter flight OK');
    const upstairs = join(dir, 'upstairs.json');
    const bus = ['--web', '127.0.0.1:0', '--lang', 'en', '--save', upstairs, ...busMod(join(dir, 'bus'))];
    await withServer(browser, dir, [...bus, '--seed', '42'], async ({ context, origin, stop }) => {
      await climb(context, origin, process.env.CRT_SHOTS);
      await stop();
    });
    await withServer(browser, dir, [...bus, '--load', upstairs], ({ context, origin }) => resume(context, origin));
    console.log(engine, 'double-decker bus OK');
  } finally {
    rmSync(dir, { recursive: true });
  }
});
