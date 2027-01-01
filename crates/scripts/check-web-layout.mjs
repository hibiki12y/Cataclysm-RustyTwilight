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
async function game(browser, dir, view, exercise, mods) {
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--seed', '42', '--save', join(dir, 'game.json')];
  if (mods) args.push('--mods', mods);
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

/// The latest action must stay visible above the touch controls. Translate a
/// real movement message and rotate the phone without scrolling the sidebar.
async function newestMessage(browser, dir) {
  await game(browser, dir, phone, async page => {
    await page.keyboard.press('"');
    await page.locator('#list-modal[data-panel="movement-mode"]').waitFor();
    await page.keyboard.press('r');
    for (const size of [phone, { width: 568, height: 320 }]) {
      await page.setViewportSize(size);
      for (const toolbar of [false, true]) {
        if (toolbar) await page.locator('#utility-toggle').tap();
        for (const [lang, message] of [['ko', '달리기 시작합니다.'], ['en', 'You start running.']]) {
          await language(page, lang);
          // F2 sets html.lang before the translated snapshot arrives. The
          // sidebar then finishes scrolling on the next render.
          const place = await page.waitForFunction(message => {
            const log = document.querySelector('#message-log');
            const line = log.lastElementChild;
            if (line?.textContent !== message || log.scrollHeight - log.clientHeight - log.scrollTop > 1) return;
            const box = line.getBoundingClientRect();
            const strip = document.querySelector('#utility-strip');
            const controls = strip.hidden ? document.querySelector('#mobile-dock') : strip;
            const hit = document.elementFromPoint(box.left + 8, box.top + box.height / 2);
            const actions = document.querySelector('#btn-actions');
            const button = actions.getBoundingClientRect();
            const reachable = actions.contains(document.elementFromPoint(button.x + button.width / 2, button.y + button.height / 2));
            return { seen: line.contains(hit), reachable, bottom: box.bottom, limit: controls.getBoundingClientRect().top,
              count: log.childElementCount, toolbar: !strip.hidden };
          }, message);
          const row = await place.jsonValue();
          assert(row.toolbar === toolbar && row.count > 1 && row.seen && row.reachable && row.bottom <= row.limit,
            size.width + ' ' + message + ' ' + JSON.stringify(row));
        }
        if (toolbar) await page.locator('#utility-toggle').tap();
      }
    }
  });
}

/// Rotating with Resume selected used to leave it behind the mobile Tab
/// button. Check the visible menu rows, then tap Resume on both orientations.
async function pauseAboveDock(browser, dir) {
  await game(browser, dir, phone, async page => {
    const menu = page.locator('#menu-modal');
    const resume = menu.locator('.bn-pause-row[aria-current=true]');
    for (const lang of ['ko', 'en']) {
      await language(page, lang);
      for (const size of [phone, { width: 568, height: 300 }]) {
        await page.setViewportSize(desk);
        await page.keyboard.press('Escape');
        await menu.waitFor();
        await page.keyboard.press('End');
        assert.equal(await resume.locator('.bn-pause-key').textContent(), 'Esc');
        await page.setViewportSize(size);
        const clear = await resume.evaluate(async button => {
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
          const list = button.parentElement.getBoundingClientRect();
          const dock = document.querySelector('#mobile-dock').getBoundingClientRect();
          if (!dock.height || list.bottom > dock.top || button.getBoundingClientRect().bottom > list.bottom + 1) return false;
          return [...button.parentElement.children].every(row => {
            const rect = row.getBoundingClientRect();
            const y = rect.top + rect.height / 2;
            return y < list.top || y > list.bottom || [0.1, 0.5, 0.9].every(f =>
              row.contains(document.elementFromPoint(rect.left + f * rect.width, y)));
          });
        });
        assert(clear, lang + ' pause menu covered at ' + size.width);
        await resume.tap();
        await menu.waitFor({ state: 'hidden' });
        await page.locator('#mobile-dpad').waitFor();
      }
    }
  });
}

// Check the actual controls. A fixed header box could stay clear of the
// strip while its filter and speed overflowed onto the last category.
async function checkRecipeTabs(page) {
  const covered = await page.locator('#screen-modal').evaluate(async modal => {
    await document.fonts.ready;
    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
    const categories = innerWidth >= 1280 ? '.recipe-categories button' : '.recipe-categories [aria-pressed=true]';
    const nodes = modal.querySelectorAll(categories + ', .recipe-subcategories [aria-pressed=true], ' +
      '.recipe-header > :is(.recipe-filter, .pace, .recipe-hidden, .modal-meta)');
    return [...nodes].filter(node => {
      const box = node.getBoundingClientRect();
      const row = (node.closest('.recipe-tabs') ?? modal).getBoundingClientRect();
      if (!box.width || !box.height || box.left < row.left - 1 || box.right > row.right + 1 ||
          box.top < row.top - 1 || box.bottom > row.bottom + 1) return true;
      return [0.1, 0.5, 0.9].some(f =>
        !node.contains(document.elementFromPoint(box.x + f * box.width, box.y + box.height / 2)));
    }).map(node => node.textContent);
  });
  assert.deepEqual(covered, [], 'covered crafting controls at ' + page.viewportSize().width);
}

/// Cycle all unmodded tabs. Construction puts the counter beside the strip,
/// while crafting shares the header row between the filter and speed.
async function tabsBesideHeader(browser, dir) {
  await game(browser, dir, desk, async page => {
    for (const lang of ['ko', 'en']) {
      await language(page, lang);
      for (const [key, name] of [['*', '.construction-tabs'], ['&', '.recipe-categories']]) {
        await page.keyboard.press(key);
        const tabs = page.locator(name);
        await tabs.waitFor();
        const count = await tabs.locator('button').count();
        if (key === '&') assert.equal(count, 9);
        for (let i = 0; i < count; i++) {
          const place = await tabs.evaluate(row => {
            const box = node => { const { left, right } = node.getBoundingClientRect(); return { left, right }; };
            const chosen = row.querySelector('[aria-pressed=true]');
            return { tab: chosen.textContent, row: box(row), chosen: box(chosen),
              header: box(row.parentElement.querySelector('.modal-header')) };
          });
          const said = lang + ' ' + JSON.stringify(place);
          if (key === '&') await checkRecipeTabs(page);
          else assert(place.row.right <= place.header.left + 1, said);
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

/// Arcana adds a tenth category. Click it after a recipe adds its speed
/// label, rotate the phone with it selected and open the actual filter.
async function modRecipeTabs(browser, dir) {
  await game(browser, dir, desk, async page => {
    const tabs = page.locator('.recipe-categories button');
    const filter = page.locator('.recipe-filter');
    for (const lang of ['en', 'ko']) {
      await page.setViewportSize(desk);
      await language(page, lang);
      await page.keyboard.press('&');
      await tabs.first().waitFor();
      assert.equal(await tabs.count(), 10);
      assert.match(await tabs.last().textContent(), lang === 'en' ? /^ARCANA/ : /^신비학/);
      await checkRecipeTabs(page);
      await tabs.nth(1).click();
      await page.locator('.recipe-categories button:nth-child(2)[aria-pressed=true]').waitFor();
      await page.locator('.recipe-header .pace').waitFor();
      await checkRecipeTabs(page);
      await tabs.last().click();
      await page.locator('.recipe-categories button:last-child[aria-pressed=true]').waitFor();
      for (const size of [desk, { width: 1100, height: 521 }, phone, { width: 568, height: 300 }]) {
        await page.setViewportSize(size);
        await checkRecipeTabs(page);
      }
      await filter.click();
      await page.locator('.recipe-search').waitFor();
      const help = page.locator('.recipe-filter-help');
      assert.match(await help.innerText(), lang === 'en' ? /q:result quality/ : /q:완성품의 기능/);
      for (const size of [{ width: 568, height: 300 }, phone, desk]) {
        await page.setViewportSize(size);
        const readable = await help.evaluate(async box => {
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
          box.scrollTop = box.scrollHeight;
          const last = box.lastElementChild.getBoundingClientRect();
          const end = document.elementFromPoint(last.x + 5, last.bottom - 5);
          return box.lastElementChild.contains(end) && box.scrollWidth <= box.clientWidth + 1
            && document.querySelector('.recipe-split').clientHeight >= 16;
        });
        assert(readable, lang + ' recipe filter help or results clipped at ' + size.width);
      }
      await page.keyboard.press('Escape');
      await filter.waitFor();
      await page.keyboard.press('Escape');
      await tabs.first().waitFor({ state: 'detached' });
    }
  }, 'bn,Arcana');
}

/// What: every sidebar layout fits its column. Why: compact and narrow labels
/// have 32 columns, and two values in a row ran over the edge there. How: set
/// each layout and look for an element with more text than room.
async function sidebarLayouts(browser, dir) {
  await game(browser, dir, desk, async page => {
    for (const lang of ['ko', 'en']) {
      await language(page, lang);
      for (const style of ['classic', 'compact', 'narrow', 'labels']) {
        const cut = await page.evaluate(style => {
          document.querySelector('.app-shell').dataset.sidebarStyle = style;
          return [...document.querySelectorAll('#bn-sidebar *')]
            .filter(node => node.clientWidth && node.scrollWidth > node.clientWidth + 1)
            .map(node => [node.className, node.textContent.slice(0, 40), node.scrollWidth, node.clientWidth]);
        }, style);
        assert.deepEqual(cut, [], lang + ' ' + style);
      }
    }
  });
}

/// What: F2 changes the language in every window of the page. Why: the main
/// menu, the lists of keys and the log are drawn by the browser alone, and
/// they took the key without an answer. How: open each one and press F2 twice.
async function languageInWindows(browser, dir) {
  await game(browser, dir, desk, async page => {
    const open = page.locator('.overlay-backdrop:visible');
    for (const key of ['Escape', '}', '?', 'F1', 'Enter', 'P']) {
      await page.keyboard.press(key);
      await open.waitFor();
      for (const lang of ['en', 'ko']) {
        await page.keyboard.press('F2');
        await page.waitForFunction(lang => document.documentElement.lang === lang, lang, { timeout: 5000 })
          .catch(() => assert.fail(`F2 does nothing in the window of ${key}`));
      }
      await page.keyboard.press('Escape');
      await open.waitFor({ state: 'hidden' });
    }
  });
}

/// What: F2 also translates the question that Escape asks in the character
/// creation. Why: the question took every key for itself. How: open it, press
/// F2 and answer No, which must return to the same character.
async function languageInQuestion(browser, dir) {
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--save', join(dir, 'game.json')];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const page = await context.newPage();
    await page.goto(origin);
    await page.locator('[data-creation=custom]').click();
    await page.locator('.cg-tabs').waitFor();
    await page.keyboard.press('Escape');
    const question = page.locator('.cg-discard[open] h2');
    await question.filter({ hasText: '메인 메뉴로' }).waitFor();
    await page.keyboard.press('F2');
    await question.filter({ hasText: 'Return to main menu?' }).waitFor({ timeout: 5000 });
    await page.keyboard.press('Shift+N');
    await question.waitFor({ state: 'detached' });
    assert(await page.locator('.cg-tabs').isVisible());
  });
}

/// The menu must stay under the pointer when a different panel opens.
/// Cycle through the real panels, wrap the selection in a short window,
/// and dismiss the panel. Solo creation shares this stylesheet.
async function lobbyMenuPosition(browser, dir, guests = false) {
  const args = [...(guests ? ['--lobby-guests'] : []), '--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', 'ko'];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const page = await context.newPage();
    await page.goto(origin);
    await page.locator('#conn-badge.status-live').waitFor();
    const menu = page.locator('#bn-menu-bar');
    const open = page.locator('#bn-submenu-stage > section:visible');
    const position = () => page.evaluate(() => {
      const rect = id => document.getElementById(id).getBoundingClientRect();
      return [rect('bn-title-hero').top, rect('bn-menu-bar').top,
        rect('bn-submenu-stage').height, rect('bn-footer').top, window.scrollY];
    });
    for (const view of [desk, { width: 390, height: 844 }, phone, { width: 568, height: 320 }]) {
      await page.setViewportSize(view);
      for (const lang of ['ko', 'en']) {
        await language(page, lang);
        const play = menu.locator('[data-menu=play]');
        if (await play.getAttribute('aria-pressed') !== 'true') await play.click();
        await page.locator('#creation-list button').first().waitFor();
        const start = await position();
        const where = view.width + 'px ' + lang;
        // Focusing a wrapped button must not pull the whole page up.
        assert(await menu.evaluate(bar => bar.getBoundingClientRect().bottom <= innerHeight), where);
        assert.equal(start[4], 0, where);
        const visited = new Set();
        const count = await menu.locator('button:visible').count();
        for (let i = 0; i < count; i++) {
          visited.add(await open.getAttribute('id'));
          assert.deepEqual(await position(), start, where);
          assert(Math.abs((await open.boundingBox()).height - start[2]) < 0.1, where);
          if (i + 1 < count) await page.keyboard.press('ArrowRight');
        }
        assert.equal(visited.size, count, where);
        await play.click();
        await page.keyboard.press('1');
        await page.keyboard.press('ArrowUp');
        const last = page.locator('#creation-list button:last-child:focus');
        await last.waitFor();
        assert(await last.evaluate(button => {
          const b = button.getBoundingClientRect();
          const pane = button.closest('.popup-scroll').getBoundingClientRect();
          return b.top >= pane.top - 1 && b.bottom <= pane.bottom + 1 &&
            button.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2));
        }), where);
        await page.keyboard.press('Escape');
        assert.equal(await open.count(), 0);
        assert.deepEqual(await position(), start, where);
      }
    }
  });
}

async function guestMenuPosition(browser, dir) {
  await lobbyMenuPosition(browser, dir, true);
}

/// What: a refusal of the lobby follows the language of the page. Why: it kept
/// the words of the moment it appeared, and the server only knows English.
/// How: have the page and then the server refuse, and change the language.
async function lobbyRefusal(browser, dir) {
  const args = ['--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', 'ko'];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const page = await context.newPage();
    await page.goto(origin);
    await page.locator('[data-menu=account]').click();
    await page.locator('#input-username').fill('walker');
    const refused = async (password, ko, en) => {
      await page.locator('#input-password').fill(password);
      await page.locator('#btn-auth-submit').click();
      for (const text of [ko, en, ko]) {
        await page.locator('#auth-error').filter({ hasText: text }).waitFor({ timeout: 5000 });
        await page.locator('#lang-toggle').click();
      }
      await page.locator('#lang-toggle').click();
    };
    await refused('12', '비밀번호는 4자 이상', 'Password must be');
    await refused('correct horse', '아이디 또는 비밀번호가', 'Invalid username or password.');
  });
}

/// What: a watcher on a phone sees every live game with its button. Why: the
/// table was 850 px wide and the button stood at its end. How: register,
/// start a game, and read the list in a second, small page in both languages.
async function liveGamesOnPhone(browser, dir) {
  const args = ['--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', 'ko'];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const player = await context.newPage();
    await player.goto(origin);
    await player.locator('[data-menu=account]').click();
    await player.locator('#input-username').fill('walker');
    await player.locator('#tab-register').click();
    await player.locator('#input-password').fill('correct horse');
    await player.locator('#btn-auth-submit').click();
    await player.locator('#btn-logout').waitFor();
    await player.locator('[data-creation=default]').click();
    await player.waitForURL(/room=walker/);

    const watcher = await context.newPage();
    await watcher.goto(origin);
    await watcher.locator('[data-menu=watch]').click();
    for (const view of [phone, { width: 390, height: 844 }]) {
      await watcher.setViewportSize(view);
      for (const lang of ['ko', 'en']) {
        if (await watcher.locator('html').getAttribute('lang') !== lang) await watcher.locator('#lang-toggle').click();
        const button = watcher.locator('#games-tbody button').last();
        await button.filter({ hasText: lang === 'ko' ? '관전' : 'Watch' }).waitFor();
        const place = await button.evaluate(node => {
          const { left, right, top, bottom } = node.getBoundingClientRect();
          const table = node.closest('.table-wrap');
          return { left, right, top, bottom, room: table.clientWidth, used: table.scrollWidth,
            seen: node.contains(document.elementFromPoint((left + right) / 2, (top + bottom) / 2)) };
        });
        assert(place.seen && place.used <= place.room, `${view.width} ${lang} ${JSON.stringify(place)}`);
      }
    }
  });
}

const checks = [newestMessage, pauseAboveDock, tabsBesideHeader, modRecipeTabs, languageInWindows, languageInQuestion, sidebarLayouts, lobbyMenuPosition, guestMenuPosition, lobbyRefusal, liveGamesOnPhone];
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
