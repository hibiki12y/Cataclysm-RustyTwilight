// Run with node crates/scripts/web-bn-vehicle-layout.mjs [web-root] [chromium firefox webkit].
// Serve the real app and a deterministic bicycle entirely through Playwright routes.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const playwright = createRequire(import.meta.url)(process.env.CRT_PLAYWRIGHT_DIR || 'playwright');
const web = process.argv[2] || fileURLToPath(new URL('../crt/web/', import.meta.url));
const engines = process.argv.length > 3 ? process.argv.slice(3) : ['chromium'];
const screens = [[1280, 800], [320, 568], [568, 300]];
const assets = new Set(['index.html', 'style.css', 'mobile.css', 'mobile.js', 'atlas.js', 'app.js', 'renderer.js', 'audio.js', 'goals.js', 'panels.js', 'protocol.js',
  'sidebar.js', 'fonts/terminus.woff2', 'fonts/unifont-ko.woff2']);
const origin = 'https://vehicle.invalid';
const panel = 'vehicle-inspection';
const center = '9007199254741001';
const pick = (row, action = ' ') => ({ cmd: 'choose', panel, row, action });
const mounts = [
  { row: 91, x: 0, y: 1, symbol: 'o', condition: 96, parts: [{ name: 'Rear wheel', hp: 96, max: 100 }] },
  { row: 25, x: 1, y: 0, symbol: 'u', condition: 33, parts: [{ name: 'Basket', hp: 33, max: 100 }] },
  { row: center, x: 0, y: 0, symbol: '#', condition: 67, parts: [
    { name: 'Frame', hp: 200, max: 300, detail: 'Light steel bicycle frame' },
    { name: 'Saddle', hp: 67, max: 100, detail: 'Adjustable seat' },
    { name: 'Pedals', hp: 80, max: 100, detail: 'Human powered' },
  ] },
  { row: 72, x: 0, y: -1, symbol: '^', condition: 88, parts: [{ name: 'Front wheel', hp: 88, max: 100 }] },
];
const actions = { e: 'Rename', a: 'Label', i: 'Install', r: 'Repair', o: 'Remove', m: 'Mend', f: 'Refill' };
const summary = ['Mass: 17 kg', 'Wheels: 2', 'Cargo 5 L', 'Safe/Top Speed: 16/27 km/h', 'Status: dented',
  'Air drag: 0.42', 'Rolling drag: 0.19', 'Static drag: 0', 'Acceleration: 0 km/h/s', 'Offroad: 40%'];
const overview = [
  { heading: 'Engines: Safe 0.1 kW · Max 0.2 kW', lines: ['Pedals · muscle · enabled'] },
  { heading: 'Seats · Crew', lines: ['Saddle (+0,+0) · unassigned'] },
];

async function check(browser, engine, width, height) {
  const tag = engine + '-' + width + 'x' + height;
  const touch = width < 700;
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch,
    locale: 'ko-KR', serviceWorkers: 'block' });
  const errors = [];
  const commands = [];
  let selected = center;
  let name = 'Bicycle';
  let editing = false;
  let open = true;
  let socket;
  function snapshot() {
    const base = { language: 'en', mode: open ? 'panel' : 'move', map: !open, action: 7,
      overmap_mini: { kind: 'scenario' },
      scene: { width: 12, height: 12, zone: 'bn/start', floor: 0, cells: [], ids: [], player: { at: { x: 5, y: 4 } } } };
    if (!open) return base;
    const list = { id: panel, title: 'Vehicle inspection', rows: [] };
    if (editing) list.edit = { editor: 'vehicle/name', text: name, label: 'Vehicle name', limit: 64 };
    else {
      list.vehicle_plan = { name, mounts, summary, overview };
      list.rows = mounts.map(({ row }) => ({ id: row, enabled: true, selected: selected === row, command: pick(row) }));
      list.actions = Object.entries(actions).map(([key, label]) => ({ key, label, pick: pick(selected, key) }));
    }
    return { ...base, editing, list };
  }
  const refresh = () => socket.send(JSON.stringify({ type: 'snapshot', reply: 'done', snapshot: snapshot() }));
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    const file = url.pathname.slice(1) || 'index.html';
    if (url.origin !== origin || !assets.has(file)) {
      errors.push('Unexpected request ' + url.href);
      return route.abort();
    }
    return route.fulfill({ path: join(web, file) });
  });
  await context.routeWebSocket(/.*/, ws => {
    socket = ws;
    ws.onMessage(data => {
      const frame = JSON.parse(data);
      if (frame.type === 'inspect') return;
      if (frame.type !== 'command') return errors.push('Unexpected frame ' + data);
      const c = frame.command;
      commands.push(c);
      if (c.cmd === 'choose' && c.action === ' ') selected = c.row;
      else if (c.cmd === 'choose' && c.action === 'e') editing = true;
      else if (c.cmd === 'choose' && c.action === 'f') return refresh();
      else if (c.cmd === 'submit_edit') { name = c.text; editing = false; }
      else if (c.cmd === 'back' && editing) editing = false;
      else if (c.cmd === 'back' || (c.cmd === 'press' && c.key === 'esc')) open = false;
      else errors.push('Unexpected command ' + data);
      refresh();
    });
    ws.send(JSON.stringify({ type: 'welcome', role: 'player', gateway: true, tilesets: [], snapshot: snapshot() }));
  });
  const page = await context.newPage();
  page.setDefaultTimeout(3500);
  page.on('pageerror', e => errors.push(e.stack || e.message));
  const locate = selector => page.locator(selector);
  const modal = locate('#list-modal');
  const mount = row => locate('.vehicle-mount[data-row-id="' + row + '"]');
  const input = locate('.vehicle-editor .edit-input');
  const activate = target => touch ? target.tap() : target.click();
  const press = key => page.keyboard.press(key);
  const mapZoom = () => locate('#zoom-value').textContent();
  const shot = async label => {
    if (process.env.CRT_VEHICLE_SCREENSHOTS) await page.screenshot({
      path: join(process.env.CRT_VEHICLE_SCREENSHOTS, tag + '-' + label + '.png') });
  };
  async function hit(target) {
    const result = await target.evaluate(el => {
      const { x, y, width, height } = el.getBoundingClientRect();
      const top = document.elementFromPoint(x + width / 2, y + height / 2);
      return { x, y, width, height, hit: el.contains(top) };
    });
    assert.ok(result.hit, target + ' obscured ' + JSON.stringify(result));
    return result;
  }
  async function chosen(row) {
    await locate('.vehicle-mount.selected[data-row-id="' + row + '"]').waitFor();
    assert.equal(await locate('.vehicle-mount[aria-pressed="true"]').count(), 1);
    assert.match(await locate('.vehicle-parts').textContent(), new RegExp(mounts.find(m => m.row === row).parts[0].name));
    return hit(mount(row));
  }
  async function zoom(percent) {
    await locate('.vehicle-grid[data-zoom="' + percent + '"]').waitFor();
    assert.equal(await locate('.vehicle-scale').textContent(), percent + '%');
    assert.equal(await mapZoom(), '32px');
    const cell = await hit(locate('.vehicle-mount.selected'));
    assert.equal(cell.width, (touch ? 40 : 32) * percent / 100);
    assert.equal(cell.height, cell.width);
    assert.equal(await locate('.vehicle-tools button').first().isDisabled(), percent === 50);
    assert.equal(await locate('.vehicle-tools button').last().isDisabled(), percent === 400);
  }
  async function checkPane(name, label, down, up) {
    const pane = locate(name);
    const [top, max] = await pane.evaluate(el => [el.scrollTop, el.scrollHeight - el.clientHeight]);
    assert.equal(top, 0);
    const first = pane.locator(label).first();
    const heading = await hit(pane.locator('.vehicle-section-title').first());
    assert.ok((await hit(first)).y >= heading.y + heading.height - 1);
    if (max <= 0) return;
    for (let n = 0; n < Math.ceil(max / 32); n++) await press(down);
    assert.ok(Math.abs(await pane.evaluate(el => el.scrollTop) - max) <= 1);
    await hit(pane.locator(label).last());
    for (let n = 0; n < Math.ceil(max / 32); n++) await press(up);
    assert.equal(await pane.evaluate(el => el.scrollTop), 0);
  }
  try {
    await page.goto(origin + '/?role=player');
    await locate('#list-modal[data-panel="vehicle-inspection"] .vehicle-grid').waitFor();
    await shot('start');
    const pad = locate('#mobile-dpad');
    if (touch) assert(await pad.isHidden(), tag + ' pad covers the vehicle plan');
    const initial = await chosen(center);
    const dimensions = await page.evaluate(() => {
      const size = name => {
        const field = document.querySelector(name);
        return [field.clientWidth, field.clientHeight, field.scrollWidth, field.scrollHeight];
      };
      return { modal: size('#list-modal'), plan: size('.vehicle-viewport'), parts: size('.vehicle-parts'),
        summary: size('.vehicle-summary'), actions: size('.vehicle-actions') };
    });
    console.log(tag, JSON.stringify(dimensions));
    for (const key of ['modal', 'plan', 'parts', 'summary']) assert.ok(dimensions[key][2] <= dimensions[key][0] + 1, key);
    assert.ok(dimensions.modal[3] <= dimensions.modal[1] + 1);
    await checkPane('.vehicle-parts', '.vehicle-part-name', '=', '-');
    const compact = await locate('.vehicle-data').evaluate(el => el.clientHeight > 0);
    await checkPane(compact ? '.vehicle-data' : '.vehicle-summary', '.list-detail', ']', '[');
    const equipmentPane = locate('.vehicle-overview');
    assert.match(await equipmentPane.textContent(), /Safe.*muscle.*Seats.*unassigned/);
    if (!compact) {
      const drawing = await locate('.vehicle-drawing').boundingBox();
      const equipment = await equipmentPane.boundingBox();
      const parts = await locate('.vehicle-parts').boundingBox();
      assert.ok(drawing.x + drawing.width <= equipment.x && equipment.x + equipment.width <= parts.x);
      await hit(equipmentPane.locator('.list-detail').last());
    }
    const front = await mount(72).boundingBox();
    const rear = await mount(91).boundingBox();
    assert.ok(front.y < initial.y && initial.y < rear.y && front.x === initial.x && rear.x === initial.x);
    assert.equal((await mount(25).boundingBox()).x - initial.x, initial.width);
    await hit(locate('.vehicle-header .control-btn'));
    await hit(locate('.vehicle-action[data-action="e"]'));
    await zoom(100);
    for (const [key, percent] of [['z', 200], ['z', 400], ['z', 400], ['Shift+KeyZ', 200],
      ['Shift+KeyZ', 100], ['Shift+KeyZ', 50], ['Shift+KeyZ', 50], ['z', 100]]) {
      await press(key);
      await zoom(percent);
    }
    const tools = locate('.vehicle-tools button');
    await activate(tools.last());
    await zoom(200);
    await activate(tools.first());
    await zoom(100);
    assert.deepEqual(commands, []);
    for (const [key, row] of [['ArrowUp', 72], ['ArrowDown', center], ['ArrowRight', 25], ['ArrowLeft', center]]) {
      await press(key);
      await chosen(row);
      assert.deepEqual(commands.pop(), pick(row));
    }
    // On narrow touch screens the basket used to be under the direction pad.
    await activate(mount(25));
    await chosen(25);
    assert.deepEqual(commands.pop(), pick(25));
    await activate(mount(91));
    await chosen(91);
    assert.deepEqual(commands.pop(), pick(91));
    await activate(mount(center));
    await chosen(center);
    assert.deepEqual(commands.pop(), pick(center));
    await activate(locate('.vehicle-action[data-action="f"]'));
    await locate('.vehicle-action[data-action="f"]:enabled').waitFor();
    assert.deepEqual(commands.pop(), pick(center, 'f'));
    await press('z');
    await zoom(200);
    await press('ArrowUp');
    await chosen(72);
    await zoom(200);
    assert.deepEqual(commands.pop(), pick(72));
    await press('ArrowDown');
    await chosen(center);
    await zoom(200);
    assert.deepEqual(commands.pop(), pick(center));
    await activate(locate('.vehicle-action[data-action="e"]'));
    await input.waitFor();
    assert.deepEqual(commands.pop(), pick(center, 'e'));
    await shot('edit');
    if (touch) assert(await pad.isHidden(), tag + ' pad covers the vehicle editor');
    await hit(input);
    await hit(locate('.vehicle-editor .btn-accent'));
    assert.ok(await input.evaluate(el => document.activeElement === el));
    await input.fill('자전거 ');
    await page.keyboard.type('zZ');
    assert.equal(await input.inputValue(), '자전거 zZ');
    await press('Enter');
    await zoom(200);
    assert.deepEqual(commands.pop(), { cmd: 'submit_edit', editor: 'vehicle/name', previous: 'Bicycle', text: '자전거 zZ' });
    assert.equal(await locate('.vehicle-header .modal-title').textContent(), '자전거 zZ');
    await press('e');
    await input.waitFor();
    assert.deepEqual(commands.pop(), pick(center, 'e'));
    await input.fill('discard');
    await press('Escape');
    await zoom(200);
    assert.deepEqual(commands.pop(), { cmd: 'back' });
    assert.equal(await locate('.vehicle-header .modal-title').textContent(), '자전거 zZ');
    await press('Escape');
    await modal.waitFor({ state: 'hidden' });
    if (touch) await pad.waitFor();
    assert.deepEqual(commands.pop(), { cmd: 'press', key: 'esc' });
    assert.equal(await mapZoom(), '32px');
    open = true;
    refresh();
    await zoom(100);
    await activate(locate('.vehicle-header .control-btn'));
    await modal.waitFor({ state: 'hidden' });
    if (touch) await pad.waitFor();
    assert.deepEqual(commands.pop(), { cmd: 'back' });
    await press('z');
    assert.notEqual(await mapZoom(), '32px');
    await press('Shift+KeyZ');
    assert.equal(await mapZoom(), '32px');
    assert.deepEqual(commands, []);
    assert.deepEqual(errors, []);
    console.log(tag, 'OK');
  } catch (error) {
    await shot('failed');
    console.error(tag, errors, commands);
    throw error;
  } finally {
    await context.close();
  }
}

for (const engine of engines) {
  const browser = await playwright[engine].launch({ headless: true, ...(engine === 'chromium' ? {
    chromiumSandbox: process.env.CRT_CHROMIUM_NO_SANDBOX !== '1',
    executablePath: process.env.CRT_CHROME_BIN || undefined, args: ['--disable-background-networking'],
  } : {}) });
  try {
    for (const [width, height] of screens) {
      try { await check(browser, engine, width, height); }
      catch (error) { console.error(error); process.exitCode = 1; }
    }
  } finally {
    await browser.close();
  }
}
