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
    await page.waitForFunction(() => document.querySelector('#status-banner')?.hidden &&
      document.querySelector('#map-canvas')?.width > 0);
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

const checks = [newestMessage];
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
