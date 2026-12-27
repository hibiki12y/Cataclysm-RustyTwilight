// Linux, Node 24+, OpenSSL and Playwright. Use a fresh CA, two client
// certificates and a disposable loopback world. No production inputs.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { X509Certificate } from 'node:crypto';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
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

async function verify(engine, policy) {
  const browserType = browsers.get(engine);
  assert(browserType, 'Choose chromium, firefox or webkit');
  const [, backend] = await launch(binary, [
    '--web', '127.0.0.1:0', '--lang', 'ko', '--seed', '42', '--data-dir', data,
    '--save', path(engine + '-manual.json'), '--autosave', path(engine + '-auto.json'),
  ], /listening on http:\/\/127\.0\.0\.1:(\d+)/);
  const socket = createServer();
  socket.listen(0, '127.0.0.1');
  await once(socket, 'listening');
  const authority = '127.0.0.1:' + socket.address().port;
  await new Promise(resolve => socket.close(resolve));
  await launch(gateway, ['-config', dir, '-world', 'browser', '-authority', authority,
    '-backend-port', backend, '-listen', authority], /gateway ready/);
  const origin = 'https://' + authority;
  const browser = await browserType.launch(engine === 'chromium' ? {
    chromiumSandbox: process.env.CRT_CHROMIUM_NO_SANDBOX !== '1', executablePath: process.env.CRT_CHROME_BIN,
    args: ['--disable-background-networking'],
  } : {});
  const errors = [];
  const signIn = async (name, watchLink = false) => {
    const context = await browser.newContext({
      locale: 'ko-KR', serviceWorkers: 'block',
      clientCertificates: [{ origin, certPath: path(name + '.crt'), keyPath: path(name + '.key') }],
    });
    await context.route('**/*', route => {
      const url = new URL(route.request().url());
      if (url.origin !== origin || /^\/(gfx|sound|api\/soundpack)\//.test(url.pathname)) {
        errors.push('unexpected external asset request');
        return route.abort();
      }
      if ((name === 'viewer' || watchLink) && url.pathname.startsWith('/api/creation')) {
        errors.push('spectator requested private character data');
        return route.abort();
      }
      return route.continue();
    });
    const page = await context.newPage();
    // WebKit splits fetch diagnostics at the scheme's colon. Keep the
    // endpoint and reason without printing an origin, query or credentials.
    page.on('pageerror', error => {
      const paths = ['/api/creation/preview', '/api/creation/start', '/api/creation', '/api/status', '/auth/logout'];
      const endpoint = paths.find(path => error.message.includes(path));
      const reason = error.message.includes('due to access control checks') ? 'access control' : 'fetch';
      errors.push(error.name.startsWith('Fetch API cannot load ')
        ? [name, reason, endpoint ?? 'unknown endpoint'].join(' ') : error.name);
    });
    const sockets = [];
    const statuses = [];
    page.on('response', response => {
      if (response.url() === origin + '/api/status') statuses.push(response.status());
    });
    page.on('websocket', socket => sockets.push(socket));
    const login = await page.goto(watchLink ? origin + '/?role=watch' : origin);
    assert.equal(login.status(), 401);
    await page.bringToFront();
    await page.locator('button[type=submit]').click();
    await page.locator('#btn-logout').waitFor({ timeout: 12000 });
    return { page, sockets, statuses, role: name === 'owner' && !watchLink ? 'player' : 'watch' };
  };
  const openDraft = async ({ page }) => {
    // Finish the initial preview before replacing it or changing policy.
    const preview = page.waitForResponse(response =>
      new URL(response.url()).pathname === '/api/creation/preview');
    await page.locator('[data-creation=custom]').click();
    const response = await preview;
    assert.equal(response.status(), 200);
    assert.equal(await response.finished(), null);
  };
  const playing = async ({ page, sockets, role }) => {
    // A new document has a blank canvas before the gateway welcome arrives.
    await page.bringToFront();
    await page.locator('#app #btn-logout').waitFor();
    await page.locator('#map-canvas').waitFor({ state: 'visible', timeout: 12000 });
    await page.waitForFunction(function glyphMapPainted() {
      const canvas = document.querySelector('#map-canvas');
      if (!document.querySelector('#status-banner')?.hidden || !canvas?.width || !canvas.height) return false;
      const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
      return new Uint32Array(pixels.buffer).some((pixel, _, all) => pixel !== all[0]);
    }, undefined, { timeout: 12000, polling: 100 });
    assert(await page.locator('#tileset-select').isHidden());
    assert.equal(sockets.length, 1);
    assert.equal(new URL(sockets[0].url()).search, '?role=' + role);
    if (role === 'watch') assert(await page.locator('#role-badge.badge-watch').isVisible());
    else assert(await page.locator('#role-badge').isHidden());
  };
  const ended = async ({ page, sockets, statuses }, status, message) => {
    await page.locator('.session-ended').waitFor({ timeout: 5000 });
    assert.match(await page.locator('[role=alert]').textContent(), message);
    assert.equal(await page.locator('#creation-list, #character-creator, #btn-logout').count(), 0);
    assert.equal(statuses.at(-1), status);
    const reads = statuses.length;
    await delay(1500);
    assert.equal(statuses.length, reads, 'status poll continued after loss of access');
    assert.equal(sockets.length, 0);
  };
  try {
    // A waiting spectator and an owner with a draft have no socket yet.
    const revoked = await signIn('viewer');
    policy(false);
    await ended(revoked, 403, /권한|access/);
    const draft = await signIn('owner');
    await openDraft(draft);
    await draft.page.locator('#cg-tab-overview').click();
    policy(null);
    await ended(draft, 503, /확인할 수 없|unavailable/);
    policy(true);
    const expired = await signIn('viewer');
    const tab = await expired.page.context().newPage();
    await tab.goto(origin);
    await tab.route(origin + '/auth/logout', route => route.abort(), { times: 1 });
    await tab.locator('#btn-logout').click();
    await tab.locator('#logout-error').waitFor();
    await tab.keyboard.press('F2');
    assert.equal(await tab.locator('#btn-logout').innerText(), 'Logout');
    await tab.locator('#btn-logout').click();
    await tab.locator('.session-ended').waitFor({ timeout: 5000 });
    await ended(expired, 401, /로그인|Sign in/);

    const viewer = await signIn('viewer');
    await viewer.page.locator('#play-subhint').filter({ hasText: /자동으로|join/ }).waitFor();
    await viewer.page.keyboard.press('u');
    assert.equal(await viewer.page.locator('[data-creation], #character-creator[open]').count(), 0);
    assert.equal(viewer.sockets.length, 0);
    // An owner can also follow a watch link while signed out. Logging in
    // must leave the player slot and the private draft in the other tab.
    const observer = await signIn('owner', true);
    assert.equal(new URL(observer.page.url()).search, '?role=watch');
    await observer.page.locator('#play-subhint').filter({ hasText: /자동으로|join/ }).waitFor();
    const owner = await signIn('owner');
    await openDraft(owner);
    await owner.page.locator('[data-id=free] .cg-pick').click();
    await owner.page.locator('#cg-tab-overview').click();
    await owner.page.locator('#cg-name').fill('서윤');
    // Hold the launch for a full poll interval and block the actual first save.
    // The draft must survive and access checks must resume before a retry.
    const blocked = path(engine + '-auto.json');
    mkdirSync(blocked);
    let pollingDuringStart = false;
    await owner.page.route(origin + '/api/creation/start', async route => {
      const count = request => {
        if (request.url() === origin + '/api/status') pollingDuringStart = true;
      };
      owner.page.on('request', count);
      await delay(1500);
      owner.page.off('request', count);
      await route.continue();
    }, { times: 1 });
    await owner.page.locator('#cg-next:enabled').click();
    await owner.page.locator('.cg-feedback').filter({ hasText: /저장할 수 없|Could not save/ }).waitFor();
    assert(!pollingDuringStart, 'poll during character creation');
    assert.equal(await owner.page.inputValue('#cg-name'), '서윤');
    assert.equal((await owner.page.waitForResponse(origin + '/api/status')).status(), 200);
    rmdirSync(blocked);
    await owner.page.locator('#cg-next:enabled').click();
    await Promise.all([playing(owner), playing(viewer), playing(observer)]);
    await observer.page.context().close();
    await owner.page.locator('#btn-character').filter({ hasText: '서윤' }).waitFor();
    const busy = await owner.page.context().newPage();
    await busy.goto(origin);
    await busy.locator('#status-banner .status-actions').waitFor({ timeout: 10000 });
    assert(await busy.locator('#btn-logout').isVisible());
    await busy.close();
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
    const next = await signIn('owner');
    await playing(next);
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
    console.log('PASS', engine, 'login, creation, waiting viewer, text map, busy owner, revocation, logout, policy outage, no reconnect');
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
  for (const engine of engines.length ? engines : browsers.keys()) {
    policy(true);
    try {
      await verify(engine, policy);
    } finally {
      for (const { proc, stopped } of processes.splice(0)) {
        if (proc.exitCode === null && proc.signalCode === null) proc.kill('SIGTERM');
        const timer = setTimeout(() => proc.kill('SIGKILL'), 12000);
        try { await stopped; } finally { clearTimeout(timer); }
      }
    }
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
