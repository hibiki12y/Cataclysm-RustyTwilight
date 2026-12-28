// Changing a rule is recorded even when the clock stands still. Run this
// after the seed 42 shelter checks that compare against the opening action.
import assert from 'node:assert/strict';
import { waitFor } from './web-browser.mjs';

export async function checkBnPickupRules(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const start = current();
  assert.equal(start.mode, 'move');
  const list = () => current().list;
  const modal = page.locator('#list-modal[data-panel=pickup-rules]');
  const input = modal.locator('input.edit-input');
  const selected = () => list().rows.find(row => row.selected);
  const manager = () => list()?.id === 'pickup-rules' && list().actions.some(item => item.key === 'o');
  const unchangedWorld = () => {
    assert.deepEqual(current().hud.clock, start.hud.clock);
    assert.deepEqual(current().hud.place, start.hud.place);
  };
  const press = async (key, changes = false) => {
    const before = messages.length;
    const action = current().action;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'auto pickup key ' + key);
    assert.notEqual(messages.at(-1).reply, 'refused', key);
    assert.equal(current().action, action + Number(changes), key);
    unchangedWorld();
  };
  const submit = async (value, changes) => {
    const action = current().action;
    await input.fill(value);
    await input.press('Enter');
    // Text and confirmation arrive in separate snapshots.
    await waitFor(() => list() && !list().edit, 'auto pickup entry ' + value);
    assert.notEqual(messages.at(-1).reply, 'refused', value);
    assert.equal(current().action, action + Number(changes), value);
    unchangedWorld();
  };
  const open = async () => {
    await page.keyboard.press('Escape');
    await page.locator('#menu-modal').getByText('Auto pickup manager', { exact: true }).waitFor();
    await press('1');
    await modal.waitFor();
    assert(manager());
    assert.equal(list().title, 'Auto pickup OFF');
    assert.deepEqual(list().rows, []);
  };

  await open();
  await press('s', true);
  assert.match(list().title, /^Auto pickup ON .*no include rules$/);
  await press('a');
  await input.fill('*rag*');
  await press('Escape');
  assert(manager());
  assert.deepEqual(list().rows, []);
  await press('a');
  await submit('*rock*', true);
  assert.deepEqual(selected().cells, ['1', '*rock*', 'Include', 'Enabled']);
  assert.match(list().title, /included items$/);

  // Neither a cancelled edit nor a search within the item preview edits
  // the rule. The preview's catalog ids must never become rule ids.
  await press('Enter');
  assert.equal(await input.inputValue(), '*rock*');
  await input.fill('smartphone');
  await press('Escape');
  assert.equal(selected().cells[1], '*rock*');
  await press('t');
  assert.match(list().title, /^Matching items /);
  assert(list().rows.some(row => row.cells[1] === 'rock'));
  const matches = list().rows.length;
  await press('/');
  await submit('rocket', false);
  assert(list().rows.length > 0 && list().rows.length < matches);
  assert(list().rows.some(row => /rocket/i.test(row.cells[1])));
  await press('/');
  await submit('no-such-catalog-item', false);
  assert.deepEqual(list().rows, []);
  await modal.getByText('Nothing found.', { exact: true }).waitFor();
  await press('Escape');
  assert(manager());
  assert.equal(selected().id, 1);
  assert(!list().filter);

  await press('d', true);
  assert.equal(selected().cells[3], 'Disabled');
  assert.match(list().title, /no include rules$/);
  await press('e', true);
  assert.equal(selected().cells[3], 'Enabled');
  await press('c', true);
  assert.equal(list().rows.length, 2);
  await press('m', true);
  assert.deepEqual(selected().cells, ['2', '*rock*', 'Exclude', 'Enabled']);
  await press('-', true);
  assert.deepEqual(selected().cells, ['1', '*rock*', 'Exclude', 'Enabled']);
  await press('+', true);
  assert.deepEqual(selected().cells, ['2', '*rock*', 'Exclude', 'Enabled']);
  await press('r', true);
  assert.deepEqual(selected().cells, ['1', '*rock*', 'Include', 'Enabled']);
  await press('r', true);
  assert.deepEqual(list().rows, []);
  await press('s', true);
  assert.equal(list().title, 'Auto pickup OFF');
  await press('Escape');
  await modal.waitFor({ state: 'hidden' });
  assert.equal(current().mode, 'move');

  // Reopen through the actual pause menu to verify the restored defaults.
  await open();
  await press('Escape');
  await modal.waitFor({ state: 'hidden' });
  assert.equal(current().mode, 'move');
  assert.deepEqual(current().scene.player.at, start.scene.player.at);
}
