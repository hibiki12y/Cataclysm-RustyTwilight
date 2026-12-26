// Linux, Node 20+ and a local Playwright installation. Drive the actual CRT
// executable so the caller's exit handler runs after the web loop returns.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { accessSync, constants, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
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
accessSync(resolve(binary), constants.X_OK);
process.umask(0o077);

async function waitFor(ready, description) {
  const deadline = Date.now() + 30000;
  while (!ready()) {
    assert(Date.now() < deadline, description);
    await sleep(40);
  }
}

async function check(browser, slot, exit) {
  const dir = mkdtempSync(join(tmpdir(), 'crt-slot-'));
  const manual = join(dir, 'manual.json');
  const selected = manual + '.slot' + slot;
  const auto = join(dir, 'auto.json');
  const load = file => JSON.parse(readFileSync(file, 'utf8')).game;
  const child = spawn(resolve(binary), [
    '--web', '127.0.0.1:0', '--campaign', '--lang', 'ko', '--data-dir', data,
    '--save', manual, '--autosave', auto,
  ], { cwd: dir, stdio: ['ignore', 'ignore', 'pipe'] });
  const stopped = once(child, 'close');
  let log = '';
  child.stderr.on('data', chunk => { log += chunk; });
  let context;
  try {
    const address = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
    await waitFor(() => address.test(log) || child.exitCode !== null, 'CRT startup');
    const origin = log.match(address)?.[1];
    assert(origin, 'Expected a local web listener');
    context = await browser.newContext({
      viewport: { width: 1536, height: 960 },
      locale: 'ko-KR',
      serviceWorkers: 'block',
    });
    await context.route('**/*', route => new URL(route.request().url()).origin === origin
      ? route.continue() : route.abort());
    const page = await context.newPage();
    let action;
    let frames = 0;
    page.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
      if (typeof payload === 'string') {
        const snapshot = JSON.parse(payload).snapshot;
        if (snapshot) {
          action = snapshot.action;
          frames++;
        }
      }
    }));
    await page.goto(origin, { waitUntil: 'domcontentloaded' });
    await page.bringToFront();
    await waitFor(() => Number.isInteger(action), 'first snapshot');
    // A welcome frame can arrive before the tileset overlay has closed.
    await page.waitForFunction(() => document.querySelector('#status-banner')?.hidden &&
      document.querySelector('#role-badge')?.classList.contains('badge-player') &&
      document.querySelector('#btn-save')?.disabled === false &&
      document.querySelector('#map-canvas')?.width > 0);
    const before = frames;
    await page.locator('#btn-save').click();
    await waitFor(() => frames > before, 'first manual save reply');
    await waitFor(() => existsSync(manual), 'first manual save file');
    const initial = readFileSync(manual);
    const waitTurn = async () => {
      const previous = action;
      await page.keyboard.press('5');
      await waitFor(() => action > previous, 'next turn');
    };
    await waitTurn();
    await page.locator('#slots-row .slot-btn').nth(slot - 1).click();
    await page.locator('#slot-modal .btn-accent').click();
    await page.locator('#slot-modal').waitFor({ state: 'hidden' });
    assert((await page.locator('#slots-active').textContent()).includes('#' + slot));
    assert.equal(load(selected).actions, '5');
    assert(initial.equals(readFileSync(manual)), 'primary changed during selection');
    await waitTurn();
    if (exit === 'quit') {
      await page.locator('#btn-quit').click();
    } else {
      if (exit === 'disconnect') {
        await context.close();
        context = undefined;
        await waitFor(() => existsSync(auto), 'disconnect flush');
        assert(initial.equals(readFileSync(manual)), 'primary changed on disconnect');
        assert.equal(load(selected).actions, '55');
      }
      assert(child.kill('SIGTERM'));
    }
    await waitFor(() => child.exitCode !== null || child.signalCode !== null, 'server exit');
    assert.deepEqual(await stopped, [0, null]);
    assert(initial.equals(readFileSync(manual)), 'primary changed on process exit');
    assert(!existsSync(manual + '.bak'), 'unexpected primary backup rotation');
    assert.equal(load(selected).actions, '55');
    assert.deepEqual(load(selected), load(auto));
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
    const timer = setTimeout(() => child.kill('SIGKILL'), 12000);
    try { await stopped; }
    finally {
      clearTimeout(timer);
      if (context) await context.close();
      rmSync(dir, { recursive: true, force: true });
    }
  }
}

for (const name of engines.length ? engines : browsers.keys()) {
  assert(browsers.has(name), 'Choose chromium, firefox or webkit');
  const options = { headless: true };
  if (name === 'chromium') {
    options.chromiumSandbox = true;
    options.args = ['--disable-background-networking'];
    if (process.env.CRT_CHROME_BIN) options.executablePath = process.env.CRT_CHROME_BIN;
  }
  const browser = await browsers.get(name).launch(options);
  try {
    for (const slot of [2, 3, 4]) {
      for (const exit of ['disconnect', 'quit', 'signal']) {
        await check(browser, slot, exit);
        console.log('PASS', name, 'slot', slot, exit);
      }
    }
  } finally {
    await browser.close();
  }
}
