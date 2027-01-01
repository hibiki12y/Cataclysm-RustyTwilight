// The seed 42 shelter resident trades with a new survivor. Exercise live
// rows, not just keyboard shortcuts, and ensure that no edit spends a turn.
import assert from 'node:assert/strict';
import { waitFor } from './web-browser.mjs';

export async function checkBnTrade(page, messages, watch) {
  const viewport = page.viewportSize();
  const current = () => messages.at(-1).snapshot;
  const sheet = page.locator('#screen-modal .trade-sheet');
  const step = async action => {
    const before = messages.length;
    if (typeof action === 'string') await page.keyboard.press(action);
    else await action();
    await waitFor(() => messages.length > before, 'trade ' + action);
    assert.equal(messages.at(-1).reply, 'done', String(action));
    return current();
  };
  await page.setViewportSize({ width: 1280, height: 800 });
  await step('C');
  await step('t');
  const opened = await step('e');
  const start = opened.trade;
  assert.match(start.title, /Trading with/);
  assert.equal(start.panes.length, 2);
  assert(start.panes.every(pane => pane.rows.length > 0));
  const headings = sheet.locator('.trade-heading');
  await headings.first().waitFor();
  assert(await headings.evaluateAll(([a, b]) => {
    const left = a.getBoundingClientRect();
    const right = b.getBoundingClientRect();
    return left.width > 0 && right.width > 0 && left.top === right.top && left.right <= right.left;
  }), 'both inventories must be visible at once');
  if (watch) {
    await waitFor(() => watch.messages.at(-1).snapshot.mode === 'community', 'public trade screen');
    assert.equal(watch.messages.at(-1).snapshot.trade, undefined);
    assert.equal(await watch.page.locator('.trade-row').count(), 0);
  }

  const info = (await step('e')).trade.info;
  assert.match(info.lines.join(' '), /Volume:.*Weight:/);
  assert.deepEqual((await step('Enter')).trade, start);
  await step('ArrowRight');
  const knife = sheet.locator('.trade-pane').nth(1).locator('.trade-row').first();
  const focused = (await step(() => knife.click())).trade;
  assert(focused.panes[1].active && focused.panes[0].rows[0].chosen === 1);
  assert.equal(focused.panes[1].rows[0].chosen, 0);
  const balanced = (await step('=')).trade;
  assert.equal(balanced.panes[1].rows[0].chosen, 1);
  assert.match(balanced.refusal, /rest is lost/);
  // Even the longer second-confirmation warning must leave the current
  // row visible on a short phone. Cancelling the bid below clears it.
  const warning = (await step('Enter')).trade;
  assert.match(warning.refusal, /Enter again/);
  await page.setViewportSize({ width: 568, height: 300 });
  const price = sheet.locator('.trade-row.selected .trade-price');
  await price.waitFor();
  assert(await price.evaluate(node => {
    const r = node.getBoundingClientRect();
    return node.contains(document.elementFromPoint(r.right - 2, r.bottom - 2));
  }), 'surplus warning hides the selected price');
  await page.setViewportSize({ width: 1280, height: 800 });
  assert.equal((await step(';')).trade.category, true);
  await step('ArrowLeft');
  assert.equal((await step(';')).trade.category, false);
  await step('Shift+Tab');
  await step('ArrowLeft');
  assert.deepEqual(current().trade, start);
  await step('/');
  const editor = sheet.locator('.trade-search');
  await editor.fill('jerky');
  await step(() => editor.press('Enter'));
  assert.equal(current().trade.panes[0].rows.length, 1);
  await step('r');
  await step('F2');
  await sheet.locator('.trade-heading').first().filter({ hasText: '소지품' }).waitFor();
  for (const [width, height] of [[320, 568], [568, 300]]) {
    await page.setViewportSize({ width, height });
    await step('Tab');
    for (const selector of ['.trade-row.selected .trade-price', '.trade-controls [data-key="."]']) {
      const target = sheet.locator(selector);
      await target.waitFor();
      assert(await target.evaluate(node => {
        const r = node.getBoundingClientRect();
        return r.left >= -1 && r.right <= innerWidth + 1 && r.top >= -1 && r.bottom <= innerHeight + 1 &&
          node.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
      }), selector + ' is covered at ' + width + '×' + height);
    }
    await step(() => sheet.locator('.trade-command[data-key="e"]').click());
    await sheet.locator('.trade-examine .trade-heading').filter({ hasText: '물품 정보' }).waitFor();
    await step('Escape');
  }
  await step('F2');
  assert.equal(current().action, opened.action);
  assert.deepEqual(current().hud.clock, opened.hud.clock);
  assert.deepEqual(current().trade, start);
  assert.equal((await step('Escape')).mode, 'move');
  await page.setViewportSize(viewport);
}
