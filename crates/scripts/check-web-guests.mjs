// Exercise the public guest flow with disposable lobbies and isolated browsers.
// No registration, permanent accounts, external host or fixed port is needed.
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { waitFor, withBrowsers, withServer } from './web-browser.mjs';

const guestId = /^guest-[0-9a-f]{16}$/;
const saveId = /^[0-9a-f]{16}$/;
const oldModes = /캠페인[\s·]*표준|호드\s*[&+·/]?\s*NPC|황혼 계곡|Dusk Valley|Campaign.*Hordes/i;
const load = path => JSON.parse(readFileSync(path, 'utf8')).game;
const args = dir => ['--lobby', '127.0.0.1:0', '--lobby-guests', '--lobby-dir', dir, '--lang', 'ko'];

async function status(page) {
  return page.evaluate(async () => (await fetch('/api/lobby/status', { cache: 'no-store' })).json());
}

async function lobby(context, origin, errors) {
  const page = await context.newPage();
  const starts = [];
  const frames = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (['/api/lobby/register', '/api/lobby/login'].includes(path)) errors.push(path);
    if (path === '/api/lobby/play') starts.push(request.postDataJSON());
  });
  page.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
    if (typeof payload !== 'string') return;
    const message = JSON.parse(payload);
    if (message.snapshot) frames.push(message);
  }));
  const res = await page.goto(origin, { waitUntil: 'domcontentloaded' });
  assert.equal(res.status(), 200);
  await page.locator('#conn-badge.status-live').waitFor();
  await page.locator('#guest-notice').filter({ hasText: /30/ }).waitFor();
  for (const selector of ['#auth-card', '#chat-panel', '[data-menu=account]', '[data-menu=chat]']) {
    assert(await page.locator(selector).isHidden(), selector);
  }
  assert.deepEqual(await page.locator('[data-creation]:enabled').evaluateAll(nodes =>
    nodes.map(node => node.dataset.creation)), ['custom', 'preset', 'random', 'default', 'instant']);
  const body = await page.locator('body').innerText();
  assert.doesNotMatch(body, oldModes);
  assert.doesNotMatch(body, /로그인|Sign in/i);
  return { page, starts, frames };
}

// The player badge is deliberately hidden. Wait for a fresh welcome and
// actual painted map pixels even when the page already has a canvas.
async function game({ page, frames }, role, name) {
  await page.waitForURL(url => url.pathname === '/play' && url.searchParams.get('role') === role);
  await waitFor(() => frames.some(m => m.type === 'welcome' && m.role === role), role + ' welcome');
  await page.locator('#role-badge.badge-' + role).waitFor({ state: role === 'watch' ? 'visible' : 'attached' });
  await page.locator('#btn-character').filter({ hasText: name }).waitFor();
  await page.waitForFunction(() => {
    if (!document.querySelector('#status-banner')?.hidden) return false;
    const canvas = document.querySelector('#map-canvas');
    if (!canvas?.width || !canvas.height || !canvas.getBoundingClientRect().width) return false;
    const data = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
    const pixels = new Uint32Array(data.buffer);
    for (let i = 1; i < pixels.length; i += 77) if (pixels[i] !== pixels[0]) return true;
    return false;
  });
  const query = new URL(page.url()).searchParams;
  const room = query.get('room');
  const key = query.get('save_id');
  assert.match(room, guestId);
  if (role === 'watch') {
    assert.equal(key, null);
    assert.equal(frames.at(-1).snapshot.hud.seed ?? null, null);
    assert(await page.locator('#btn-character').isDisabled());
  } else {
    assert.match(key, saveId);
    const reply = await status(page);
    assert.equal(reply.user.id, room);
    assert.equal(reply.active_room.save_id, key);
  }
  return { room, key };
}

const pauseKey = (page, key) => page.locator('#menu-modal .bn-pause-row').filter({
  has: page.locator('.bn-pause-key').filter({ hasText: new RegExp('^' + key + '$') }),
});

async function play(visitor, begin, scenario, owner = null) {
  const { page, starts, frames } = visitor;
  const before = starts.length;
  frames.length = 0;
  const [response] = await Promise.all([
    page.waitForResponse(res => new URL(res.url()).pathname === '/api/lobby/play'),
    begin(),
  ]);
  assert.equal(response.status(), 200);
  assert.equal(response.headers()['cache-control'], 'no-store');
  assert.equal(starts.length, before + 1);
  const { action, draft, expected_user } = starts.at(-1);
  assert.equal(action, 'new');
  assert.equal(expected_user, owner);
  assert.equal(draft.character.scenario, scenario);
  const result = await game(visitor, 'player', draft.character.name);
  if (owner) assert.equal(result.room, owner);
  const [cookie] = (await page.context().cookies()).filter(c => c.name === 'crt_guest');
  assert(cookie?.httpOnly && cookie.sameSite === 'Strict' && cookie.expires === -1);
  assert(!cookie.secure);
  assert(!(await page.content()).includes(cookie.value));
  assert(!page.url().includes(cookie.value));
  return result;
}

// R and U both open world setup first. Accept the default world. Cancelling a
// roll and previewing a custom survivor must leave guest storage and cookies empty.
async function customize(visitor, saves) {
  const { page, starts } = visitor;
  await page.evaluate(() => { Math.random = () => 0.42; });
  await page.keyboard.press('r');
  await page.locator('#wd-next').click();
  await page.locator('#cg-next:enabled').waitFor();
  await page.fill('#cg-name', '미리보기');
  await page.locator('#cg-close').click();
  await page.locator('#cg-discard-yes').click();
  await page.keyboard.press('u');
  await page.locator('#wd-next').click();
  await page.locator('[data-id=free] .cg-pick').click();
  await page.locator('#cg-tab-scenario').click();
  await page.locator('[data-id=infected] .cg-pick').click();
  await page.selectOption('#cg-location', 'sloc_school');
  await page.locator('#cg-tab-profession').click();
  await page.locator('[data-id=firefighter] .cg-pick').click();
  await page.locator('#cg-tab-overview').click();
  await page.fill('#cg-seed', '42');
  await page.fill('#cg-name', '한서진');
  await page.locator('#cg-next:enabled').waitFor();
  assert.deepEqual(starts, []);
  assert.equal((await page.context().cookies()).length, 0);
  assert.deepEqual(readdirSync(saves), []);
  return play(visitor, () => page.locator('#cg-next').click(), 'infected');
}

async function turn({ page, frames }) {
  await page.bringToFront();
  const before = frames.at(-1).snapshot.action;
  await page.keyboard.press('.');
  await waitFor(() => frames.at(-1).snapshot.action > before, 'guest turn');
}

// Check both a reconnect to a running room and a new room restored from
// disk. The connection action counter resets but the world clock continues.
async function resume(visitor, id, dir) {
  const { page, frames, starts } = visitor;
  const manual = join(dir, 'character.json');
  await turn(visitor);
  await page.locator('#hint-menu').click();
  await pauseKey(page, 'a').click();
  await waitFor(() => existsSync(manual), 'manual guest save');
  assert.equal(load(manual).actions, '.');
  await page.locator('#btn-lobby').click();
  await page.locator('#btn-resume-room:enabled').waitFor();
  await page.waitForFunction(async () => {
    const reply = await (await fetch('/api/lobby/status')).json();
    return reply.rooms.some(r => r.room_id === reply.user.id && !r.player_connected);
  });
  frames.length = 0;
  await page.locator('#btn-resume-room').click();
  assert.deepEqual(await game(visitor, 'player', '한서진'), id);
  assert.equal(frames.at(-1).snapshot.hud.clock.second, 1);
  await turn(visitor);
  await page.locator('#hint-menu').click();
  await pauseKey(page, 'q').click();
  await page.locator('#question-modal').filter({ hasText: /저장 후 종료|Save and quit/i }).waitFor();
  await page.keyboard.press('Y');
  await page.locator('#saved-characters button[data-save-id="' + id.key + '"]:enabled').waitFor();
  assert.equal(load(manual).actions, '..');
  frames.length = 0;
  await page.locator('#saved-characters button:enabled').click();
  assert.deepEqual(await game(visitor, 'player', '한서진'), id);
  assert.equal(frames.at(-1).snapshot.hud.clock.second, 2);
  assert.deepEqual(starts.slice(1), Array(2).fill({
    action: 'resume', save_id: id.key, expected_user: id.room,
  }));
}

// A fifth launch must leave each of the four survivors recoverable, even
// with duplicate names. Resume the oldest one using its private key.
async function checkLimit(visitor, first, guest) {
  const { page, starts, frames } = visitor;
  const name = starts[0].draft.character.name;
  const keys = new Set();
  let current = first;
  for (let i = 1; i <= 4; i++) {
    keys.add(current.key);
    await page.locator('#hint-menu').click();
    await pauseKey(page, 'q').click();
    await page.locator('#question-modal').filter({ hasText: /저장 후 종료|Save and quit/i }).waitFor();
    await page.keyboard.press('Y');
    await page.locator('#saved-characters button[data-save-id="' + current.key + '"]:enabled').waitFor();
    assert.equal(keys.size, i);
    assert.equal(await page.locator('#saved-characters button').count(), i);
    await page.locator('[data-menu=play]').click();
    await page.locator('[data-creation=default]').waitFor();
    await page.evaluate(() => { Math.random = () => 0.42; });
    if (i < 4) current = await play(visitor, () => page.keyboard.press('d'), 'evacuee', first.room);
  }
  const checkpoints = [...keys].flatMap(key => ['character.json', 'autosave.json'].map(file => {
    const path = join(guest, key, file);
    return [path, readFileSync(path)];
  }));
  const denied = page.waitForResponse(res => new URL(res.url()).pathname === '/api/lobby/play');
  await page.keyboard.press('d');
  assert.equal((await denied).status(), 409);
  await page.locator('.cg-feedback.cg-bad').filter({ hasText: /4/ }).waitFor();
  assert.deepEqual(new Set(readdirSync(guest)), keys);
  for (const [path, bytes] of checkpoints) {
    assert(bytes.equals(readFileSync(path)), 'fifth launch modified a previous survivor');
  }
  assert.equal((await status(page)).active_room, null);
  await page.locator('#cg-close').click();
  await page.locator('#cg-discard-yes').click();
  await page.locator('[data-menu=load]').click();
  frames.length = 0;
  await page.locator('#saved-characters button[data-save-id="' + first.key + '"]').click();
  assert.deepEqual(await game(visitor, 'player', name), first);
}

// A background tab may miss the session change until after the player
// confirms deletion. Block only its status reads until the request begins.
async function staleTab(context, origin, errors) {
  const { page } = await lobby(context, origin, errors);
  let deleting = false;
  await page.route('**/api/lobby/status', route => deleting ? route.continue() : route.abort());
  page.on('request', req => {
    if (req.url() === origin + '/api/lobby/logout') deleting = true;
  });
  return async (oldRoom, newRoom) => {
    page.once('dialog', dialog => dialog.accept());
    const rejected = page.waitForResponse(res => res.url() === origin + '/api/lobby/logout');
    await page.locator('#btn-logout').click();
    const response = await rejected;
    assert.equal(response.request().postDataJSON().expected_user, oldRoom);
    assert.equal(response.status(), 409);
    await page.locator('#play-error').filter({ hasText: /다른 창|another tab/ }).waitFor();
    assert.equal((await status(page)).user.id, newRoom);
    await page.close();
  };
}

async function verify(browser, dir, { context: first, origin, stop }) {
  const errors = [];
  const second = await browser.newContext({ locale: 'ko-KR', serviceWorkers: 'block' });
  await second.route('**/*', route => new URL(route.request().url()).origin === origin
    ? route.continue() : route.abort());
  try {
    const player = await lobby(first, origin, errors);
    const other = await lobby(second, origin, errors);
    const initial = await status(player.page);
    assert.equal(initial.user, null);
    assert.equal(initial.guest_idle_seconds, 1800);
    const saves = join(dir, readdirSync(dir).find(name => guestId.test(name)), 'saves');
    await other.page.keyboard.press('F2');
    await other.page.locator('html[lang=en] #guest-notice').filter({ hasText: /30/ }).waitFor();
    await other.page.locator('[data-menu=motd]').click();
    await other.page.locator('#guest-guide').waitFor();
    assert.match(await other.page.locator('#motd-text').innerText(), /watch/i);
    const id = await customize(player, saves);
    const guest = join(saves, id.room);
    const slot = join(guest, id.key);
    const saved = load(join(slot, 'autosave.json'));
    assert.equal(saved.actions, '');
    assert.equal(saved.seed, 42);
    assert.equal(saved.character.name, '한서진');
    assert.equal(saved.character.profession, 'firefighter');
    assert.equal(saved.character.location, 'sloc_school');
    assert.equal((await status(other.page)).user, null);

    await other.page.locator('[data-menu=watch]').click();
    await other.page.locator('#games-tbody tr').filter({ hasText: '한서진' }).getByRole('button', { name: 'Watch' }).click();
    assert.deepEqual(await game(other, 'watch', '한서진'), { room: id.room, key: null });
    await other.page.locator('#hint-menu').click();
    assert(await pauseKey(other.page, 'a').isDisabled());
    await pauseKey(other.page, 'b').click();
    await other.page.locator('#conn-badge.status-live').waitFor();
    assert.equal((await second.cookies()).length, 0);
    await other.page.locator('[data-menu=play]').click();
    await other.page.locator('[data-creation=default]').waitFor();
    await other.page.evaluate(() => { Math.random = () => 0.42; });
    const another = await play(other, () => other.page.keyboard.press('d'), 'evacuee');
    assert.notEqual(another.room, id.room);
    await resume(player, id, slot);
    assert.deepEqual((await status(other.page)).saves.map(s => s.save_id), [another.key]);

    const staleDelete = await staleTab(first, origin, errors);
    const { page: control } = await lobby(first, origin, errors);
    control.once('dialog', dialog => dialog.dismiss());
    await control.locator('#btn-logout').click();
    assert.equal((await status(control)).user.id, id.room);
    control.once('dialog', dialog => dialog.accept());
    await control.locator('#btn-logout').click();
    await control.locator('#btn-logout').waitFor({ state: 'hidden' });
    await player.page.locator('.session-ended').waitFor();
    await waitFor(() => !existsSync(guest), 'temporary guest files deleted');
    assert.equal((await status(control)).user, null);
    assert.equal((await status(other.page)).user.id, another.room);
    assert(!(await first.cookies()).some(c => c.name.endsWith('crt_guest')));
    const fresh = await lobby(first, origin, errors);
    await fresh.page.evaluate(() => { Math.random = () => 0.42; });
    const rolled = await play(fresh, () => fresh.page.keyboard.press('o'), 'alone');
    assert.notEqual(rolled.room, id.room);
    await staleDelete(id.room, rolled.room);
    await checkLimit(fresh, rolled, join(saves, rolled.room));
    assert.deepEqual(errors, []);
  } finally {
    await second.close();
  }
  await stop();
}

// Model the HTTPS proxy's original Origin header at the loopback listener.
// A request from the plain HTTP page cannot obtain a secure guest cookie.
async function checkSecure({ context, origin, stop }) {
  const post = (path, source, data) => context.request.post(origin + '/api/lobby/' + path, {
    headers: { Origin: source }, data,
  });
  const https = origin.replace('http:', 'https:');
  const draft = { action: 'new', draft: { seed: '42', character: { name: 'Walker' } }, expected_user: null };
  for (const path of ['register', 'login']) assert.equal((await post(path, https, {})).status(), 404);
  const denied = await post('play', origin, draft);
  assert.equal(denied.status(), 403);
  assert(!denied.headers()['set-cookie']);
  const response = await post('play', https, draft);
  assert.equal(response.status(), 200);
  const header = response.headers()['set-cookie'];
  assert(header?.startsWith('__Host-crt_guest='));
  assert(header.includes('Path=/; HttpOnly; SameSite=Strict; Secure'));
  assert(!/Max-Age|Domain=/.test(header));
  await stop();
}

await withBrowsers(async (browser, name) => {
  const dir = mkdtempSync(join(tmpdir(), 'crt-guests-'));
  try {
    await withServer(browser, dir, args(dir), server => verify(browser, dir, server));
    assert.deepEqual(readdirSync(dir), [], 'guest files left on shutdown');
    await withServer(browser, dir, [...args(dir), '--lobby-secure-cookie'], checkSecure);
    assert.deepEqual(readdirSync(dir), [], 'secure guest files left on shutdown');
    console.log('PASS', name, 'guest creation, quick play, watch, resume, deletion, stale tab, save limit, secure cookies and shutdown');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
