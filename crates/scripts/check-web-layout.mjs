// Check in a real browser that nothing covers or cuts what the player needs.
// Node cannot measure a page, so each check reads the boxes that it draws.
// Usage: CRT_PLAYWRIGHT_DIR=... node check-web-layout.mjs CRT-BINARY [ENGINE]
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { withBrowsers, withServer } from './web-browser.mjs';

const phone = { width: 320, height: 568 };
const desk = { width: 1280, height: 800 };

/** Give `exercise` the page of a new game with the default character. */
async function game(browser, dir, view, exercise) {
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--seed', '42', '--save', join(dir, 'game.json')];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.setViewportSize(view);
    await page.goto(origin);
    await page.locator('[data-creation=default]').click();
    // The name comes with the first state of the game. Keys do nothing before.
    await page.locator('#btn-character').filter({ hasText: /\S/ }).waitFor();
    await page.locator('#status-banner').waitFor({ state: 'hidden' });
    await exercise(page);
    assert.deepEqual(errors, []);
  }, { hasTouch: view === phone });
}

async function language(page, lang) {
  if (await page.locator('html').getAttribute('lang') !== lang) await page.keyboard.press('F2');
  await page.locator(`html[lang=${lang}]`).waitFor();
}

/// What: the newest message is on the first screen of a phone. Why: the pane
/// under the map shows only a part of the sidebar, and a player who has to
/// swipe misses what an action did. How: start to run, which adds a line below the
/// story, then ask the page which element stands at the middle of that line.
async function newestMessage(browser, dir) {
  await game(browser, dir, phone, async page => {
    const lines = page.locator('#message-log > li');
    await lines.first().waitFor({ state: 'attached' });
    // The pace goes round. One of its steps is to run.
    for (let i = 0; i < 4 && await lines.count() < 2; i++) {
      await page.keyboard.press('"');
      await page.waitForTimeout(500);
    }
    assert(await lines.count() > 1, 'a message below the story');
    for (const lang of ['ko', 'en']) {
      await language(page, lang);
      const place = await page.locator('#message-log').evaluate(log => {
        const line = log.lastElementChild;
        const box = line.getBoundingClientRect();
        const x = box.left + 8;
        const y = box.top + Math.min(box.height, 16) / 2;
        return { seen: line.contains(document.elementFromPoint(x, y)), y, screen: innerHeight, text: line.textContent };
      });
      assert(place.seen && place.y < place.screen, lang + ' newest message: ' + JSON.stringify(place));
    }
  });
}

/// What: the counter and the speed of the building and crafting windows never
/// cover a tab, and the chosen tab is always in sight. Why: they stand in the
/// row of the tabs, and English has the longer names. How: go through all tabs
/// and compare the box of the row with the box of the header.
async function tabsBesideHeader(browser, dir) {
  await game(browser, dir, desk, async page => {
    for (const lang of ['ko', 'en']) {
      await language(page, lang);
      for (const [key, name] of [['*', '.construction-tabs'], ['&', '.recipe-categories']]) {
        await page.keyboard.press(key);
        const tabs = page.locator(name);
        await tabs.waitFor();
        const count = await tabs.locator('button').count();
        for (let i = 0; i < count; i++) {
          const place = await tabs.evaluate(row => {
            const box = node => { const { left, right } = node.getBoundingClientRect(); return { left, right }; };
            const chosen = row.querySelector('[aria-pressed=true]');
            return { tab: chosen.textContent, row: box(row), chosen: box(chosen),
              header: box(row.parentElement.querySelector('.modal-header')) };
          });
          const said = lang + ' ' + JSON.stringify(place);
          assert(place.row.right <= place.header.left + 1, said);
          assert(place.chosen.left >= place.row.left - 1 && place.chosen.right <= place.row.right + 1, said);
          await page.keyboard.press('Tab');
          await page.waitForFunction(([name, old]) =>
            document.querySelector(name + ' [aria-pressed=true]')?.textContent !== old, [name, place.tab]);
        }
        await page.keyboard.press('Escape');
        await tabs.waitFor({ state: 'detached' });
      }
    }
  });
}

const checks = [newestMessage, tabsBesideHeader];
await withBrowsers(async (browser, name) => {
  for (const check of checks) {
    const dir = mkdtempSync(join(tmpdir(), 'crt-layout-'));
    try {
      await check(browser, dir);
      console.log('PASS', name, check.name);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});
