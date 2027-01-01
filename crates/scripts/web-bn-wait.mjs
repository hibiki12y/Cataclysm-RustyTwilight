// The Play Now evacuee carries an alarm clock. Run after the other shelter
// checks because these choices advance the clock through real world turns.
import assert from 'node:assert/strict';
import { waitFor } from './web-browser.mjs';

function controls(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const time = () => {
    const { day, hour, minute, second } = current().hud.clock;
    return ((day * 24 + hour) * 60 + minute) * 60 + second;
  };
  const press = async key => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'wait key ' + key);
    assert.notEqual(messages.at(-1).reply, 'refused', key);
  };
  const keys = () => current().list.rows.map(row => row.cells[0]).join('');
  return { current, time, press, keys };
}

export async function checkBnWait(page, messages) {
  const { current, time, press, keys } = controls(page, messages);
  const open = async key => {
    await press('|');
    assert.equal(current().list.id, 'wait');
    assert.equal(keys(), 'wa');
    await press(key);
  };

  const start = time();
  await open('w');
  assert.match(keys(), /^w?123456cdnkmW$/);
  const modal = page.locator('#list-modal');
  await modal.locator('.list-row').filter({ hasText: 'Custom input' }).click();
  const input = modal.locator('input.edit-input');
  await input.fill('1h30m');
  await input.press('Enter');
  await modal.getByRole('alert').filter({ hasText: 'Invalid duration' }).waitFor();
  assert.equal(time(), start);
  await input.fill('10 S');
  await input.press('Enter');
  await waitFor(() => current().mode === 'move', 'custom wait');
  assert.equal(time() - start, 10);

  await open('w');
  await press('4');
  assert.equal(time() - start, 10 + 2 * 3600);
  await open('a');
  assert.equal(keys(), '0123456789dnkm');
  await press('0');
  assert.equal(time() - start, 10 + 2 * 3600);
  await open('w');
  await press('3');
  assert.equal(current().list?.id, 'interrupted');
  assert.equal(keys(), 'YNMI');
  await modal.filter({ hasText: 'Your alarm is going off. Stop waiting?' }).waitFor();
  const ring = time();
  assert.equal(ring - start, 10 + 2 * 3600 + 30 * 60);
  await press('y');
  assert.equal(current().mode, 'move');
  assert.equal(time(), ring);
}

// The older numbered menu is still used in a BN import. Each No resumes
// the same wait. Ignore must spend only the time left on its original clock.
export async function checkImportedWait(page, messages) {
  const { current, time, press, keys } = controls(page, messages);
  const start = time();
  // The same survivor can decline sleep before opening a numbered wait.
  await press('$');
  assert.equal(current().list?.id, 'sleep');
  assert.equal(keys(), 'YSN');
  const bedtime = page.locator('#list-modal[data-panel="sleep"]');
  await bedtime.waitFor();
  assert.equal(await bedtime.getAttribute('data-uilist'), 'true');
  assert.equal(time(), start);
  await press('n');
  assert.equal(current().mode, 'move');
  assert.equal(time(), start);
  await press('|');
  assert.equal(current().mode, 'rest');
  for (const [key, elapsed] of [['2', 1], ['n', 2]]) {
    await press(key);
    assert.equal(current().list?.id, 'interrupted');
    assert.equal(keys(), 'YNMI');
    assert.equal(time() - start, elapsed);
    await page.locator('#list-modal').filter({ hasText: 'The light turret is dangerously close! Stop waiting?' }).waitFor();
  }
  await press('i');
  assert.equal(current().mode, 'move');
  assert.equal(time() - start, 300);
}
