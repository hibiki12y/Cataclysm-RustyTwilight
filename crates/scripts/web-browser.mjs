import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { accessSync, constants } from 'node:fs';
import { createRequire } from 'node:module';
import { isAbsolute, resolve } from 'node:path';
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

export async function waitFor(ready, description) {
  const deadline = Date.now() + 30000;
  while (!ready()) {
    assert(Date.now() < deadline, description);
    await sleep(40);
  }
}

/** One disposable CRT process. Block browser traffic to any other origin. */
export async function withServer(browser, dir, args, exercise, { hasTouch = false } = {}) {
  const child = spawn(resolve(binary), [
    ...args, ...(args.includes('--data-dir') ? [] : ['--data-dir', data]),
  ], { cwd: dir, stdio: ['ignore', 'ignore', 'pipe'] });
  const stopped = once(child, 'close');
  let log = '';
  child.stderr.on('data', chunk => { log = (log + chunk).slice(-4096); });
  let context;
  try {
    const address = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
    await waitFor(() => address.test(log) || child.exitCode !== null, 'CRT startup');
    const origin = log.match(address)?.[1];
    assert(origin, 'Expected a local web listener. ' + log);
    context = await browser.newContext({
      viewport: { width: 1536, height: 960 },
      hasTouch,
      locale: 'ko-KR',
      serviceWorkers: 'block',
    });
    await context.route('**/*', route => new URL(route.request().url()).origin === origin
      ? route.continue() : route.abort());
    const stop = async (signal = true) => {
      if (signal) assert(child.kill('SIGTERM'));
      await waitFor(() => child.exitCode !== null || child.signalCode !== null, 'server exit');
      assert.deepEqual(await stopped, [0, null], log);
    };
    await exercise({ context, origin, stop });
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

export async function withBrowsers(exercise) {
  for (const name of engines.length ? engines : browsers.keys()) {
    assert(browsers.has(name), 'Choose chromium, firefox or webkit');
    const options = { headless: true };
    if (name === 'chromium') {
      options.chromiumSandbox = process.env.CRT_CHROMIUM_NO_SANDBOX !== '1';
      options.args = ['--disable-background-networking'];
      if (process.env.CRT_CHROME_BIN) options.executablePath = process.env.CRT_CHROME_BIN;
    }
    const browser = await browsers.get(name).launch(options);
    try {
      await exercise(browser, name);
    } finally {
      await browser.close();
    }
  }
}

/// Read one socket message. The trace of Playwright's Firefox gives the raw
/// UTF-8 bytes as Latin-1, so `…` would arrive as three other letters.
export const received = (page, payload) => JSON.parse(
  page.context().browser().browserType().name() === 'firefox'
    ? Buffer.from(payload, 'latin1').toString() : payload);

/// A tileset without overmap sprites keeps the letters and the buttons beside
/// the chart. Choose which of the two forms of the world map to draw next.
export const chartSprites = (page, enabled) => page.evaluate(async on => {
  const { MapRenderer } = await import('/renderer.js?v=cg32');
  const own = window.chartSprites ??= Object.getOwnPropertyDescriptor(MapRenderer.prototype, 'chartSprites');
  Object.defineProperty(MapRenderer.prototype, 'chartSprites', on ? own : { ...own, get: () => false });
}, enabled);
