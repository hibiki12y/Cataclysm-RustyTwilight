// Linux, Node 24+, OpenSSL and Playwright. Use a fresh CA, two client
// certificates and a disposable loopback campaign. No production inputs.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { X509Certificate } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { isAbsolute, join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { setDefaultCACertificates } from 'node:tls';
import { fileURLToPath } from 'node:url';

const [binary, gateway, ...engines] = process.argv.slice(2);
const library = process.env.CRT_PLAYWRIGHT_DIR;
assert(binary && gateway && library && isAbsolute(library), 'Set CRT_PLAYWRIGHT_DIR and pass CRT and gateway binaries');
const { chromium, firefox, webkit } = createRequire(import.meta.url)(library);
const browsers = new Map([['chromium', chromium], ['firefox', firefox], ['webkit', webkit]]);
const data = fileURLToPath(new URL('../../data/json', import.meta.url));
process.umask(0o077);
const dir = mkdtempSync(join(tmpdir(), 'crt-gateway-'));
const path = (name) => join(dir, name);
const processes = [];
const openssl = (...args) => execFileSync('openssl', args, { cwd: dir, stdio: 'pipe' });

function certificate(name) {
  const purpose = name === 'server' ? 'serverAuth\nsubjectAltName=IP:127.0.0.1' : 'clientAuth';
  writeFileSync(path('purpose'), `basicConstraints=CA:FALSE\nextendedKeyUsage=${purpose}\n`);
  openssl('req', '-new', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes',
    '-keyout', name + '.key', '-out', name + '.csr', '-subj', '/CN=' + name);
  openssl('x509', '-req', '-in', name + '.csr', '-CA', 'clients.crt', '-CAkey', 'ca.key',
    '-CAcreateserial', '-days', '1', '-out', name + '.crt', '-extfile', 'purpose');
  return new X509Certificate(readFileSync(path(name + '.crt'))).fingerprint256.replaceAll(':', '').toLowerCase();
}

async function launch(bin, args, ready) {
  const proc = spawn(resolve(bin), args, { cwd: dir, stdio: ['ignore', 'ignore', 'pipe'] });
  const stopped = once(proc, 'close');
  processes.unshift({ proc, stopped });
  let startup = '';
  proc.stderr.on('data', chunk => { startup = (startup + chunk).slice(-4096); });
  const end = Date.now() + 45000;
  while (!ready.test(startup)) {
    assert(proc.exitCode === null && Date.now() < end, 'local test service did not start');
    await delay(50);
  }
  return startup.match(ready);
}

async function verify(engine, origin, policy) {
  const browserType = browsers.get(engine);
  assert(browserType, 'Choose chromium, firefox or webkit');
  const browser = await browserType.launch(engine === 'chromium' ? {
    chromiumSandbox: true, executablePath: process.env.CRT_CHROME_BIN,
    args: ['--disable-background-networking'],
  } : {});
  const errors = [];
  const connect = async (name) => {
    const context = await browser.newContext({
      locale: 'ko-KR', serviceWorkers: 'block',
      clientCertificates: [{ origin, certPath: path(name + '.crt'), keyPath: path(name + '.key') }],
    });
    await context.route('**/*', route => {
      const url = new URL(route.request().url());
      if (url.origin !== origin || /^\/(gfx|sound)\//.test(url.pathname)) {
        errors.push('unexpected external asset request');
        return route.abort();
      }
      return route.continue();
    });
    const page = await context.newPage();
    page.on('pageerror', error => errors.push(error.name));
    const sockets = [];
    page.on('websocket', socket => sockets.push(socket));
    const login = await page.goto(origin);
    assert.equal(login.status(), 401);
    await page.bringToFront();
    await page.locator('button[type=submit]').click();
    await page.locator('#btn-logout').waitFor({ timeout: 12000 });
    // The welcome message hides the banner before the first animation frame.
    // Even a blank canvas has a default size of 300 by 150.
    await page.locator('#map-canvas').waitFor({ state: 'visible', timeout: 12000 });
    await page.waitForFunction(function glyphMapPainted() {
      const canvas = document.querySelector('#map-canvas');
      if (!document.querySelector('#status-banner')?.hidden || !canvas?.width || !canvas.height) return false;
      const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
      return new Uint32Array(pixels.buffer).some((pixel, _, all) => pixel !== all[0]);
    }, undefined, { timeout: 12000, polling: 100 });
    assert(await page.locator('#tileset-select').isHidden());
    assert.equal(sockets.length, 1);
    const role = name === 'owner' ? 'player' : 'watch';
    assert.equal(new URL(sockets[0].url()).search, '?role=' + role);
    assert(await page.locator('#role-badge.badge-' + role).isVisible());
    return { page, sockets };
  };
  try {
    policy(true);
    const owner = await connect('owner');
    const busy = await owner.page.context().newPage();
    await busy.goto(origin);
    await busy.locator('#status-banner .status-actions').waitFor({ timeout: 10000 });
    assert(await busy.locator('#btn-logout').isVisible());
    await busy.close();
    const viewer = await connect('viewer');
    policy(false);
    await viewer.page.locator('.session-ended').waitFor({ timeout: 5000 });
    assert.match(await viewer.page.locator('[role=alert]').textContent(), /권한|access/);
    assert.equal(await viewer.page.locator('#app').count(), 0);
    assert(await owner.page.locator('#btn-logout').isVisible());
    await owner.page.locator('#btn-logout').click();
    await owner.page.locator('.session-ended').waitFor({ timeout: 5000 });
    assert.match(await owner.page.locator('[role=alert]').textContent(), /로그인|Sign in/);
    await delay(1500);
    assert.equal(viewer.sockets.length, 1);
    assert.equal(owner.sockets.length, 1);
    const next = await connect('owner');
    policy(null);
    await next.page.locator('.session-ended').waitFor({ timeout: 5000 });
    assert.match(await next.page.locator('[role=alert]').textContent(), /확인할 수 없|unavailable/);
    assert.equal(await next.page.locator('#map-canvas').count(), 0);
    await delay(1500);
    assert.equal(next.sockets.length, 1);
    policy(true);
    const reload = await next.page.reload();
    assert.equal(reload.status(), 401);
    assert.deepEqual(errors, []);
    console.log('PASS', engine, 'login, text map, busy owner, revocation, logout, policy outage, no reconnect');
  } finally {
    await browser.close();
  }
}

try {
  openssl('req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes',
    '-keyout', 'ca.key', '-out', 'clients.crt', '-days', '1', '-subj', '/CN=CRT test issuer',
    '-addext', 'basicConstraints=critical,CA:true');
  setDefaultCACertificates([readFileSync(path('clients.crt'), 'utf8')]);
  certificate('server');
  const owner = certificate('owner');
  const viewer = certificate('viewer');
  const policy = enabled => {
    const expiry = new Date(Date.now() + 3600000).toISOString();
    writeFileSync(path('access.new'), enabled === null ? '' : 'world browser\nowner ' + owner + ' owner -\n' +
      (enabled ? 'watch ' + viewer + ' invite ' + expiry + '\n' : ''));
    renameSync(path('access.new'), path('access'));
  };
  policy(true);
  const [, backend] = await launch(binary, [
    '--web', '127.0.0.1:0', '--campaign', '--lang', 'ko', '--data-dir', data,
    '--save', path('manual.json'), '--autosave', path('auto.json'),
  ], /listening on http:\/\/127\.0\.0\.1:(\d+)/);
  const socket = createServer();
  socket.listen(0, '127.0.0.1');
  await once(socket, 'listening');
  const authority = '127.0.0.1:' + socket.address().port;
  await new Promise(resolve => socket.close(resolve));
  await launch(gateway, ['-config', dir, '-world', 'browser', '-authority', authority,
    '-backend-port', backend, '-listen', authority], /gateway ready/);
  for (const engine of engines.length ? engines : browsers.keys()) {
    await verify(engine, 'https://' + authority, policy);
  }
} finally {
  for (const { proc, stopped } of processes) {
    if (proc.exitCode === null && proc.signalCode === null) proc.kill('SIGTERM');
    const timer = setTimeout(() => proc.kill('SIGKILL'), 12000);
    try { await stopped; } finally { clearTimeout(timer); }
  }
  rmSync(dir, { recursive: true, force: true });
}
