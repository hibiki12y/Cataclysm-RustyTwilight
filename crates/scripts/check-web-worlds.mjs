// Set up worlds in the lobby of a real server and play in them. Set
// CRT_WORLD_SHOTS to a folder to keep a picture of each step.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { restoreRepeats } from '../crt/web/protocol.js';
import { received, waitFor, withBrowsers, withServer as serve } from './web-browser.mjs';

const shots = process.env.CRT_WORLD_SHOTS;
/** Keep a picture of what the player saw when a check failed. */
const withServer = (browser, dir, args, exercise) => serve(browser, dir, args, async server => {
  try {
    await exercise(server);
  } catch (error) {
    const pages = shots ? server.context.pages() : [];
    for (const [i, page] of pages.entries()) await page.screenshot({ path: join(shots, `failed-${i}.png`) });
    throw error;
  }
});

const lobby = (dir, lang, ...more) => ['--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', lang, ...more];

async function visit(context, url, lang, size) {
  const page = await context.newPage();
  const errors = [];
  const messages = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
    if (typeof payload !== 'string') return;
    const message = received(page, payload);
    if (message.type === 'welcome') messages.welcome = message;
    if (!message.snapshot) return;
    restoreRepeats(message.snapshot, messages.at(-1)?.snapshot);
    messages.push(message);
  }));
  if (size) await page.setViewportSize(size);
  await page.goto(url, { waitUntil: 'domcontentloaded' });
  await page.locator(`html[lang=${lang}] [data-creation=custom]`).waitFor();
  let step = 0;
  const { width } = page.viewportSize();
  /** No window may be wider than the screen, in any step. */
  const look = async name => {
    const [used, room] = await page.evaluate(() => {
      const node = document.querySelector('dialog[open]') ?? document.documentElement;
      return [node.scrollWidth, node.clientWidth];
    });
    assert(used <= room, `${name} is ${used} px wide in ${room} px`);
    assert.deepEqual(errors, []);
    if (shots) await page.screenshot({ path: join(shots, `${width}-${lang}-${++step}-${name}.png`) });
  };
  return { page, messages, look };
}

async function register(page, name) {
  await page.locator('#input-username').fill(name);
  await page.locator('#tab-register').click();
  await page.locator('#input-password').fill('correct horse');
  await page.locator('#btn-auth-submit').click();
}

const playing = async (page, messages) => {
  await waitFor(() => messages.length > 0 && messages.welcome, 'the first scene');
  await page.waitForFunction(() => document.querySelector('#status-banner')?.hidden && document.querySelector('#map-canvas')?.width > 0);
};

/// What: a guest builds a world, signs in on the way, makes its survivor, goes
/// back for other mods, plays, saves and opens the save on a new server. Why:
/// each part has its own tests, but only this shows that the pages, the loaded
/// mods and the save fit together. How: a real server, in both languages, on a
/// wide and on a small screen.
async function wholeWay(browser, dir, lang, size) {
  const t = (ko, en) => lang === 'ko' ? ko : en;
  let save;
  await withServer(browser, dir, lobby(dir, lang), async ({ context, origin, stop }) => {
    const { page, messages, look } = await visit(context, origin, lang, size);
    await page.locator('[data-creation=custom]').click();
    const row = id => page.locator(`.wd-list [data-id="${id}"]:visible .cg-pick`).first();
    await page.locator('#wd-filter').waitFor();
    await look('mods');
    await page.fill('#wd-filter', 'speedydex');
    await row('speedydex').click();
    await page.locator('#wd-about').filter({ hasText: t('스크립트', 'scripts') }).waitFor();
    await look('scripts');
    await page.fill('#wd-filter', 'fuji_mpp');
    await page.locator('#wd-filter').press('Enter');
    await page.keyboard.press('Enter');
    await look('needs');
    await page.keyboard.press('2');
    await page.fill('#wd-filter', 'CITY_SIZE');
    await page.locator('#wd-filter').press('Enter');
    for (let i = 0; i < 8; i++) await page.keyboard.press('ArrowLeft');
    await look('options');
    await page.keyboard.press('Escape');
    await page.keyboard.press('3');
    await page.locator('#wd-roll').click();
    await page.waitForFunction(() => document.querySelector('#wd-name').value);
    await page.fill('#wd-name', t('새 터전', 'New Ground'));
    await page.locator('#wd-save-preset').click();
    await look('finish');
    await page.locator('#wd-next').click();
    // Mods need an account, and the world waits for it.
    await page.locator('#input-username').waitFor();
    await look('account');
    await register(page, 'walker');
    await page.locator('#cg-tab-scenario').waitFor({ timeout: 120000 });
    await page.locator('.cg-identity').filter({ hasText: t('새 터전', 'New Ground') }).waitFor({ state: 'attached' });
    await look('character');
    assert.equal(await page.locator('[data-id=evacuee]').count(), 0, 'a world without cities has no evacuee');
    await page.locator('#cg-tab-scenario').click();
    await page.locator('[data-id=summer_advanced_start] .cg-pick').click();
    await page.locator('#cg-tab-profession').click();
    await page.locator('#cg-filter').waitFor();
    await page.locator('[data-id=mil_sniper] .cg-pick').click();
    await look('profession');
    // Other mods take the profession away, and the page says so.
    await page.locator('#cg-tab-points').click();
    await page.locator('#cg-back').click();
    await page.locator('#wd-tab-mods').click();
    await page.fill('#wd-filter', 'fuji_mpp');
    await page.locator('#wd-filter').press('Enter');
    await page.keyboard.press('Enter');
    await page.fill('#wd-filter', 'MMA');
    await page.locator('#wd-filter').press('Enter');
    await page.keyboard.press('Enter');
    await page.locator('#wd-next').click();
    await page.locator('.cg-feedback').filter({ hasText: t('이 월드에 없어서 뺀 항목', 'this world lacks it') }).waitFor({ timeout: 120000 });
    await look('lost');
    // No shelter stands in a world without cities. The page names the reason.
    const start = async place => {
      await page.locator('#cg-tab-overview').click();
      await page.fill('#cg-name', 'Morgan');
      await page.selectOption('#cg-location', place);
      await page.locator('#cg-next:enabled').click();
      await page.locator('#cg-next:enabled').filter({ hasText: t('그대로', 'anyway') }).click();
    };
    await start('sloc_shelter');
    await page.locator('.cg-feedback').filter({ hasText: t('도시가 없는 월드', 'without cities') }).waitFor({ timeout: 60000 });
    await page.locator('#cg-tab-scenario').click();
    await page.locator('[data-id=wilderness] .cg-pick').click();
    await start('sloc_field');
    await page.waitForURL(/\/play/, { timeout: 60000 });
    await playing(page, messages);
    assert(messages.welcome.mods.includes('MMA') && messages.welcome.mods.includes('exotic_ammo'), messages.welcome.mods);
    await look('play');
    const watcher = await visit(context, origin, lang);
    await watcher.page.goto(origin + '/play?room=walker&role=watch');
    await playing(watcher.page, watcher.messages);
    assert.deepEqual(watcher.messages.welcome.mods, messages.welcome.mods);
    await watcher.page.close();
    save = new URL(page.url()).searchParams.get('save_id');
    await page.close();
    await stop();
    const game = JSON.parse(readFileSync(join(dir, 'saves', 'walker', save, 'autosave.json'), 'utf8')).game;
    assert.deepEqual(game.world, { name: t('새 터전', 'New Ground'), options: { CITY_SIZE: 0 } });
    assert.deepEqual(game.compatibility.mods.ids, ['bn', 'exotic_ammo', 'MMA']);
  });
  await withServer(browser, dir, lobby(dir, lang), async ({ context, origin }) => {
    const { page, messages, look } = await visit(context, origin, lang, size);
    await page.locator('[data-menu=account]').click();
    await page.locator('#input-username').fill('walker');
    await page.locator('#input-password').fill('correct horse');
    await page.locator('#btn-auth-submit').click();
    const button = page.locator(`#saved-characters button[data-save-id="${save}"]`);
    await button.waitFor({ state: 'attached' });
    if (!await button.isVisible()) await page.locator('[data-menu=load]').click();
    await page.locator('#saved-characters').filter({ hasText: t('새 터전 · 모드 2개', 'New Ground · 2 mods') }).waitFor();
    await look('saves');
    await button.click();
    await page.waitForURL(/\/play/, { timeout: 120000 });
    await playing(page, messages);
    assert.deepEqual(messages.welcome.mods, ['bn', 'exotic_ammo', 'MMA']);
    await look('resumed');
  });
}

/// What: the page of a full server names the wait and offers the default mods.
/// Why: a refusal that leads nowhere is worse than none. How: a server with
/// room for one set, which another player takes first.
async function noRoom(browser, dir) {
  await withServer(browser, dir, lobby(dir, 'en', '--lobby-mod-sets', '1'), async ({ context, origin }) => {
    const post = (path, data) => context.request.post(origin + path, { headers: { Origin: origin }, data });
    assert.equal((await post('/api/lobby/register', { username: 'first', password: 'correct horse' })).status(), 200);
    for (let tries = 0; (await post('/api/lobby/mods', { mods: ['bn', 'MMA'] })).status() !== 200; tries++) {
      assert(tries < 600, 'the first set never came');
      await new Promise(resolve => setTimeout(resolve, 200));
    }
    await context.clearCookies();
    const { page, look } = await visit(context, origin, 'en');
    await page.locator('[data-menu=account]').click();
    await register(page, 'second');
    await page.locator('#btn-logout').waitFor();
    await page.locator('[data-creation=custom]').click();
    await page.fill('#wd-filter', 'fuji_mpp');
    await page.locator('#wd-filter').press('Enter');
    await page.keyboard.press('Enter');
    await page.locator('#wd-next').click();
    await page.locator('.cg-feedback').filter({ hasText: /Try again in about/ }).waitFor();
    await look('full');
    await page.locator('#wd-use-default').click();
    await page.locator('#cg-tab-scenario').waitFor();
  });
}

/// What: a server without other sets starts as before. Why: an operator can
/// turn the choice of mods off, and the options must still work. How: ask for
/// a new game there and look for the tabs of the world.
async function modsOff(browser, dir) {
  await withServer(browser, dir, lobby(dir, 'en', '--lobby-mod-sets', '0'), async ({ context, origin }) => {
    const { page } = await visit(context, origin, 'en');
    await page.locator('[data-creation=custom]').click();
    await page.locator('#wd-tab-options').waitFor();
    assert.equal(await page.locator('#wd-tab-mods').count(), 0);
    await page.locator('#wd-next').click();
    await page.locator('#cg-tab-scenario').waitFor();
  });
}

const wide = { width: 1280, height: 800 };
const phone = { width: 320, height: 568 };
const checks = [
  ['wide Korean', (browser, dir) => wholeWay(browser, dir, 'ko', wide)],
  ['small English', (browser, dir) => wholeWay(browser, dir, 'en', phone)],
  ['small Korean', (browser, dir) => wholeWay(browser, dir, 'ko', phone)],
  ['wide English', (browser, dir) => wholeWay(browser, dir, 'en', wide)],
  ['no room', noRoom],
  ['mods off', modsOff],
];
await withBrowsers(async (browser, name) => {
  for (const [title, check] of checks) {
    const dir = mkdtempSync(join(tmpdir(), 'crt-worlds-'));
    try {
      await check(browser, dir);
      console.log('PASS', name, title);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});
