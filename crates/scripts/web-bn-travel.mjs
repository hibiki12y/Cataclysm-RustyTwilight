// Exercise W without accepting a trip. This shares the English Play Now
// shelter with the pickup and wait checks, so take a fresh clock reading.
import assert from 'node:assert/strict';
import { chartSprites, waitFor } from './web-browser.mjs';

export async function checkBnTravel(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const sheet = () => current().map_notes;
  const travel = () => sheet().travel;
  const start = current();
  assert.equal(start.mode, 'move');
  assert.ok(start.hud.clock);
  const { x, y, z } = start.hud.place;
  const home = [x, y, z];
  const screen = page.locator('#screen-modal');
  const button = screen.locator('button.om-travel[aria-keyshortcuts="Shift+W"]');
  const status = screen.locator('.om-travel-status[role=status]');
  const dialog = screen.locator('dialog.om-travel-dialog[open]');
  const hidden = { state: 'hidden' };
  const press = async (key, mode = 'overmap') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'overmap travel ' + key);
    assert.notEqual(messages.at(-1).reply, 'refused', key);
    const snap = current();
    assert.equal(snap.mode, mode, key);
    assert.equal(snap.action, start.action, key);
    assert.deepEqual(snap.hud.clock, start.hud.clock, key);
    assert.deepEqual(snap.hud.place, start.hud.place, key);
    assert.deepEqual(snap.scene.player.at, start.scene.player.at, key);
    assert.deepEqual(snap.scene.window.origin, start.scene.window.origin, key);
    assert(!snap.status.route?.moving, key);
    if (mode === 'overmap') {
      assert.deepEqual(sheet().player, home);
      assert(Number.isInteger(travel().serial) && travel().serial >= 0 && travel().serial <= 0xffffffff);
    }
  };

  const failed = async () => {
    const { error, confirm } = travel();
    if (!error) return false;
    assert(['unreachable', 'blocked'].includes(error), error);
    assert.equal(confirm, false);
    await status.filter({ hasText: error === 'blocked'
      ? 'You cannot travel right now.' : 'No route to that destination.' }).waitFor();
    await dialog.waitFor(hidden);
    return true;
  };
  const preview = async target => {
    await button.waitFor();
    await press('W');
    assert.deepEqual(sheet().center, target);
    if (await failed()) return false;
    assert.equal(travel().confirm, false);
    assert.deepEqual(travel().path, [target]);
    assert.deepEqual(sheet().path, [], 'a preview created a manual path mark');
    await status.filter({ hasText: 'Press W again to confirm travel' }).waitFor();
    assert((await status.innerText()).includes(`Destination (${target[0]}, ${target[1]}) Z0 · 1 tile`));
    await screen.getByRole('button', { name: /Confirm travel/ }).waitFor();
    await dialog.waitFor(hidden);
    const glyph = await screen.locator('.scenario-chart .screen-pre').evaluate(grid => {
      const rows = grid.querySelectorAll('.screen-line');
      const line = Array.from(rows[Math.floor(rows.length / 2)].textContent);
      return line[Math.floor(line.length / 2)];
    });
    assert.equal(glyph, '!', 'the route must be painted under the cursor');
    return true;
  };

  const cancel = async (target, key) => {
    await press('W');
    if (await failed()) return false;
    assert.equal(travel().confirm, true);
    assert.deepEqual(travel().path, [target]);
    await dialog.getByText('Travel to this destination?', { exact: true }).waitFor();
    await dialog.locator('button:focus').filter({ hasText: 'N No' }).waitFor();
    assert((await dialog.locator('.om-travel-destination').innerText())
      .includes(`(${target[0]}, ${target[1]}) Z0`));
    // Neither map navigation nor a third W should escape the modal. Even
    // with Yes focused an explicit N or Escape must never start walking.
    const before = messages.length;
    await page.keyboard.press('W');
    await page.keyboard.press('ArrowLeft');
    await dialog.locator('button:focus').filter({ hasText: 'Y Yes' }).waitFor();
    assert.equal(messages.length, before);
    await press(key);
    await dialog.waitFor(hidden);
    assert.equal(travel().confirm, false);
    assert.deepEqual(sheet().center, target);
    assert.equal(await screen.locator('input.om-note-text').count(), 0);
    return true;
  };

  // The letters show the painted route in the text of the chart.
  await chartSprites(page, false);
  await press('m');
  assert.deepEqual(sheet().center, home);
  const neighbors = [
    ['ArrowRight', [x + 1, y, z]], ['ArrowDown', [x, y + 1, z]],
    ['ArrowLeft', [x - 1, y, z]], ['ArrowUp', [x, y - 1, z]],
  ];
  let first;
  for (const [key, target] of neighbors) {
    await press(key);
    assert.deepEqual(sheet().center, target);
    if (!sheet().dangerous && await preview(target) && await cancel(target, 'N')) {
      first = target;
      break;
    }
    await press('0');
  }
  assert(first, 'the shelter needs a reachable adjacent tile for W confirmation');
  if (!travel().path.length) assert(await preview(first));
  assert(await cancel(first, 'Escape'));

  // A different cursor needs a new preview. An obstruction can reject the
  // second heading but may never re-open a dialog for the first one.
  await press('0');
  const [key, other] = neighbors.find(([, target]) => target !== first);
  await press(key);
  assert.deepEqual(sheet().center, other);
  if (await preview(other)) await cancel(other, 'Escape');
  await press('Escape', 'move');
  await chartSprites(page, true);
  await screen.waitFor(hidden);
  assert.equal(current().map, true);
  assert.equal(current().map_notes, undefined);
}
