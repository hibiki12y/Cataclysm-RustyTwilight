// Run with node crates/scripts/web-bn-vehicle-live.mjs PATH_TO_CRT [chromium firefox webkit].
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { restoreRepeats } from '../crt/web/protocol.js';
import { received, waitFor, withBrowsers, withServer } from './web-browser.mjs';

/// Start a new character of one scenario and profession in an open field.
async function begin(context, origin, scenario, profession) {
  const page = await context.newPage();
  const errors = [];
  const messages = [];
  const commands = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('websocket', socket => {
    socket.on('framereceived', ({ payload }) => {
      const frame = received(page, payload);
      if (!frame.snapshot) return;
      restoreRepeats(frame.snapshot, messages.at(-1)?.snapshot);
      messages.push(frame);
    });
    socket.on('framesent', ({ payload }) => {
      const frame = JSON.parse(payload);
      if (frame.type === 'command') commands.push(frame.command);
    });
  });
  await page.goto(origin, { waitUntil: 'domcontentloaded' });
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
  return { page, errors, messages, commands, current: () => messages.at(-1).snapshot };
}

/// The helicopter pilot of BN's last flight walks aboard, takes off, flies
/// east and lands. The buttons and the panel must show what the keys do, the
/// ground must stay in sight, and a step in the air must stay a small frame.
async function fly(context, origin) {
  const { page, errors, messages, current } = await begin(context, origin, 'last_flight', 'heli_pilot_scenario');
  const press = async key => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'flight input ' + key);
    return current();
  };
  for (const key of ['ArrowLeft', 'ArrowLeft', ...Array(7).fill('ArrowUp'), '^', 'b', '^', 'e']) await press(key);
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
    sizes.push(JSON.stringify(scene).length);
  }
  assert.ok(Math.max(...sizes) < 200_000, `frames in the air: ${sizes}`);
  for (let i = 0; i < 4 && current().hud.vehicle_hud.speed; i++) await press('5');
  await press('>');
  await press('>');
  assert.deepEqual([current().scene.floor, craft().altitude, craft().flying], [0, 0, false]);
  const { action } = current();
  await press('>');
  assert.equal(current().action, action, 'a refused descent takes no turn');
  await page.getByText('You are already landed!').filter({ visible: true }).first().waitFor();
  assert.deepEqual(errors, []);
}

/// Seed 42 parks the biker's motorcycle in an open field. Approach just the
/// front wheel so the two e presses test automatic targeting and the actual
/// examine menu. Only the walk should cost time or leave replay commands.
async function inspect(context, origin) {
  const { page, errors, messages, commands, current } = await begin(context, origin, 'wilderness', 'biker');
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
    const flight = join(dir, 'flight.json');
    await withServer(browser, dir, args.map(a => a === save ? flight : a), async ({ context, origin, stop }) => {
      await fly(context, origin);
      await stop();
    });
    const { game: pilot } = JSON.parse(readFileSync(flight, 'utf8'));
    assert.equal(pilot.character.profession, 'heli_pilot_scenario');
    console.log(engine, 'helicopter flight OK');
  } finally {
    rmSync(dir, { recursive: true });
  }
});
