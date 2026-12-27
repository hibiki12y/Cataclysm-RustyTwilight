// Exercise a disposable account-free lobby through two independent browsers.
// Use the installed Playwright from crates/scripts/ci like check-web-slots.mjs.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { isAbsolute, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const [binary, ...engines] = process.argv.slice(2);
const library = process.env.CRT_PLAYWRIGHT_DIR;
assert(binary && library && isAbsolute(library), 'Set CRT_PLAYWRIGHT_DIR and pass a CRT binary');
const { chromium, firefox, webkit } = createRequire(import.meta.url)(library);
const browsers = new Map([['chromium', chromium], ['firefox', firefox], ['webkit', webkit]]);
const data = fileURLToPath(new URL('../../data/json', import.meta.url));
process.umask(0o077);

async function lobby(context, origin) {
  const page = await context.newPage();
  const res = await page.goto(origin, { waitUntil: 'domcontentloaded' });
  assert.equal(res.status(), 200);
  await page.locator('#guest-notice').waitFor();
  await page.locator('#conn-badge.badge-live').waitFor();
  assert(await page.locator('#auth-card').isHidden());
  assert(await page.locator('#chat-card').isHidden());
  assert.match(await page.locator('#guest-notice').innerText(), /30/);
  return page;
}

async function status(page) {
  return page.evaluate(async () => (await fetch('/api/lobby/status', { cache: 'no-store' })).json());
}

async function game(page, role) {
  await page.waitForURL(url => url.pathname === '/play' && url.searchParams.get('role') === role);
  await page.locator('#role-badge.badge-' + role).waitFor();
  await page.waitForFunction(() => {
    if (!document.querySelector('#status-banner')?.hidden) return false;
    const canvas = document.querySelector('#map-canvas');
    if (!canvas?.width || !canvas.height || !canvas.getBoundingClientRect().width) return false;
    const data = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
    const pixels = new Uint32Array(data.buffer);
    for (let i = 1; i < pixels.length; i += 77) if (pixels[i] !== pixels[0]) return true;
    return false;
  });
  return new URL(page.url()).searchParams.get('room');
}

async function start(page) {
  await page.locator('#input-seed').fill('77');
  const [response] = await Promise.all([
    page.waitForResponse(res => new URL(res.url()).pathname === '/api/lobby/play'),
    page.locator('.mode-item').first().click(),
  ]);
  assert.equal(response.status(), 200);
  assert.equal(response.headers()['cache-control'], 'no-store');
  const id = await game(page, 'player');
  assert.match(id, /^guest-[0-9a-f]{16}$/);
  assert.equal((await status(page)).user.id, id);
  return id;
}

async function verify(browser, origin) {
  const errors = [];
  const visits = [];
  async function visitor() {
    const context = await browser.newContext({ locale: 'ko-KR', serviceWorkers: 'block' });
    visits.push(context);
    await context.route('**/*', route => new URL(route.request().url()).origin === origin
      ? route.continue() : route.abort());
    context.on('page', page => {
      page.on('pageerror', e => errors.push(e.message));
      page.on('request', request => {
        const path = new URL(request.url()).pathname;
        if (['/api/lobby/register', '/api/lobby/login'].includes(path)) errors.push(path);
      });
    });
    return context;
  }
  try {
    const first = await visitor();
    const second = await visitor();
    const player = await lobby(first, origin);
    const other = await lobby(second, origin);
    assert.equal((await status(player)).user, null);
    assert.equal((await first.cookies()).length, 0);
    assert.equal(await player.locator('.mode-item:enabled').count(), 4);
    assert.doesNotMatch(await player.locator('body').innerText(), /로그인|Sign in/);
    assert.match(await player.locator('#motd-text').innerText(), /관전/);
    await other.locator('#lang-toggle').click();
    assert.match(await other.locator('#motd-text').innerText(), /Anyone can watch/);
    assert.match(await other.locator('#guest-notice').innerText(), /play now/);
    const room = await start(player);
    const [cookie] = (await first.cookies()).filter(c => c.name.endsWith('crt_guest'));
    assert(cookie?.httpOnly && cookie.sameSite === 'Strict' && cookie.expires === -1);
    assert.equal(cookie.secure, origin.startsWith('https:'));
    assert(!(await player.content()).includes(cookie.value));
    assert(!player.url().includes(cookie.value));
    assert.equal((await status(other)).user, null);

    await other.locator('#games-tbody tr').filter({ hasText: room }).locator('button').last().click();
    assert.equal(await game(other, 'watch'), room);
    assert(await other.locator('#btn-save').isDisabled());
    await other.locator('#btn-lobby').click();
    await other.locator('#guest-notice').waitFor();
    const otherRoom = await start(other);
    assert.notEqual(room, otherRoom);

    await player.locator('#btn-save').click();
    await player.waitForFunction(async () => {
      const reply = await (await fetch('/api/lobby/status')).json();
      return reply.saves.some(save => save.has_save);
    });
    assert(!(await status(other)).saves.some(save => save.has_save));
    await player.locator('#btn-lobby').click();
    await player.locator('#btn-resume-room').waitFor();
    await player.waitForFunction(async () => {
      const reply = await (await fetch('/api/lobby/status')).json();
      return reply.rooms.some(r => r.room_id === reply.user.id && !r.player_connected);
    });
    await player.locator('#btn-resume-room').click();
    assert.equal(await game(player, 'player'), room);

    const control = await lobby(first, origin);
    control.once('dialog', dialog => dialog.dismiss());
    await control.locator('#btn-logout').click();
    assert.equal((await status(control)).user.id, room);
    control.once('dialog', dialog => dialog.accept());
    await control.locator('#btn-logout').click();
    await control.locator('#btn-logout').waitFor({ state: 'hidden' });
    await player.locator('.session-ended').waitFor();
    assert.equal((await status(control)).user, null);
    assert.equal((await status(other)).user.id, otherRoom);
    assert(!((await first.cookies()).some(c => c.name.endsWith('crt_guest'))));
    assert.deepEqual(errors, []);
  } finally {
    for (const context of visits) await context.close();
  }
}

for (const name of engines.length ? engines : browsers.keys()) {
  assert(browsers.has(name), 'Choose chromium, firefox or webkit');
  const options = name === 'chromium'
    ? { chromiumSandbox: true, executablePath: process.env.CRT_CHROME_BIN, args: ['--disable-background-networking'] }
    : {};
  const browser = await browsers.get(name).launch({ ...options, headless: true });
  const dir = mkdtempSync(join(tmpdir(), 'crt-guests-'));
  const child = spawn(resolve(binary), [
    '--lobby', '127.0.0.1:0', '--lobby-guests', '--lobby-dir', dir, '--lang', 'ko', '--data-dir', data,
  ], { cwd: dir, stdio: ['ignore', 'ignore', 'pipe'] });
  const stopped = once(child, 'close');
  let log = '';
  child.stderr.on('data', chunk => { log = (log + chunk).slice(-4096); });
  try {
    const address = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
    const deadline = Date.now() + 30_000;
    while (!address.test(log)) {
      assert(Date.now() < deadline && child.exitCode === null, 'Expected a local lobby');
      await sleep(50);
    }
    await verify(browser, log.match(address)[1]);
    assert(child.kill('SIGTERM'));
    assert.deepEqual(await stopped, [0, null]);
    assert.deepEqual(readdirSync(dir), [], 'guest files left on shutdown');
    console.log('PASS', name, 'guest start, watch, save, resume, isolation, deletion and shutdown');
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    await stopped;
    await browser.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
