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

async function visit(browser, dir, resume, exercise) {
  const manual = join(dir, 'manual.json');
  const auto = join(dir, 'auto.json');
  const child = spawn(resolve(binary), [
    '--web', '127.0.0.1:0', ...(resume ? ['--load', auto] : ['--campaign']),
    '--lang', 'ko', '--data-dir', data,
    '--save', manual, '--autosave', auto,
  ], { cwd: dir, stdio: ['ignore', 'ignore', 'pipe'] });
  const stopped = once(child, 'close');
  let log = '';
  child.stderr.on('data', chunk => { log = (log + chunk).slice(-4096); });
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
    const save = async () => {
      const before = frames;
      await page.locator('#btn-save').click();
      await waitFor(() => frames > before, 'manual save reply');
      await waitFor(() => existsSync(manual), 'manual save file');
    };
    const waitTurn = async () => {
      const previous = action;
      await page.keyboard.press('5');
      await waitFor(() => action > previous, 'next turn');
    };
    const stop = async (exit, disconnected) => {
      if (exit === 'quit') {
        await page.locator('#btn-quit').click();
      } else {
        if (exit === 'disconnect') {
          await context.close();
          context = undefined;
          await waitFor(() => existsSync(auto), 'disconnect flush');
          disconnected();
        }
        assert(child.kill('SIGTERM'));
      }
      await waitFor(() => child.exitCode !== null || child.signalCode !== null, 'server exit');
      assert.deepEqual(await stopped, [0, null]);
    };
    await exercise({ page, waitTurn, save, stop });
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
    const timer = setTimeout(() => child.kill('SIGKILL'), 12000);
    try { await stopped; }
    finally {
      clearTimeout(timer);
      if (context) await context.close();
    }
  }
}

// Give every case a private set of paths. The backup case starts four
// separate processes against the same files, with no state shared in memory.
async function check(browser, slot, exit) {
  const dir = mkdtempSync(join(tmpdir(), 'crt-slot-'));
  const manual = join(dir, 'manual.json');
  const backup = manual + '.bak';
  const selected = manual + '.slot' + slot;
  const auto = join(dir, 'auto.json');
  const load = file => JSON.parse(readFileSync(file, 'utf8')).game;
  const keep = (file, bytes) => assert(bytes.equals(readFileSync(file)), 'inactive generation changed');
  const select = async (page, index) => {
    await page.locator('#slots-row .slot-btn').nth(index - 1).click();
    await page.locator('#slot-modal').waitFor();
  };
  const write = page => page.locator('#slot-modal .btn-accent').click();
  const done = page => page.locator('#slot-modal').waitFor({ state: 'hidden' });
  const prior = exit === 'backup';
  let initial;
  let previous;
  try {
    await visit(browser, dir, false, async ({ page, waitTurn, save, stop }) => {
      await save();
      initial = readFileSync(manual);
      await waitTurn();
      if (prior) {
        // A real, distinct primary must rotate to .bak before slot selection.
        previous = initial;
        await sleep(300);
        await save();
        keep(backup, previous);
        initial = readFileSync(manual);
        assert(!previous.equals(initial));
        await waitTurn();
      }
      await select(page, slot);
      await write(page);
      await done(page);
      assert((await page.locator('#slots-active').textContent()).includes('#' + slot));
      assert.equal(load(selected).actions, prior ? '55' : '5');
      keep(manual, initial);
      await waitTurn();
      await stop(exit, () => {
        keep(manual, initial);
        assert.equal(load(selected).actions, '55');
      });
    });
    keep(manual, initial);
    assert.equal(load(selected).actions, prior ? '555' : '55');
    assert.deepEqual(load(selected), load(auto));
    if (!prior) {
      assert(!existsSync(backup), 'unexpected primary backup rotation');
      return;
    }
    keep(backup, previous);
    const inactive = readFileSync(selected);
    await visit(browser, dir, true, async ({ page, waitTurn, stop }) => {
      await waitTurn();
      await select(page, 1);
      await write(page);
      await page.locator('#slot-modal .dialog-detail').waitFor();
      keep(manual, initial);
      keep(backup, previous);
      await stop('signal');
    });
    keep(manual, initial);
    keep(backup, previous);
    keep(selected, inactive);
    assert.equal(load(auto).actions, '5555');
    await visit(browser, dir, true, async ({ page, waitTurn, stop }) => {
      await select(page, slot);
      const read = page.locator('#slot-modal .dialog-actions button').nth(1);
      await read.click();
      await page.locator('#slot-modal .dialog-detail').waitFor();
      await read.click();
      await done(page);
      await waitTurn();
      await stop('signal');
    });
    keep(manual, initial);
    keep(backup, previous);
    assert.equal(load(selected).actions, '5555');
    assert.deepEqual(load(selected), load(auto));
    // The same action confirmed twice should finally replace slot one.
    await visit(browser, dir, true, async ({ page, stop }) => {
      await select(page, 1);
      await write(page);
      await page.locator('#slot-modal .dialog-detail').waitFor();
      keep(manual, initial);
      keep(backup, previous);
      await write(page);
      await done(page);
      keep(backup, initial);
      await stop('signal');
    });
    keep(backup, initial);
    assert.deepEqual(load(manual), load(auto));
    assert.equal(load(manual).actions, '5555');
  } finally {
    rmSync(dir, { recursive: true, force: true });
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
      for (const exit of ['disconnect', 'quit', 'signal', 'backup']) {
        await check(browser, slot, exit);
        console.log('PASS', name, 'slot', slot, exit);
      }
    }
  } finally {
    await browser.close();
  }
}
