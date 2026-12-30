// Linux, Node 20+ and a local Playwright installation. Drive the actual CRT
// executable so the caller's exit handler runs after the web loop returns.
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, rmdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { received, waitFor, withBrowsers, withServer } from './web-browser.mjs';

// A successful character launch promises a recoverable game, even before
// the first WebSocket connects. A failed write must leave the editor usable.
async function firstCheckpoint(browser) {
  const dir = mkdtempSync(join(tmpdir(), 'crt-new-slot-'));
  try {
    const manual = join(dir, 'new.json');
    const automatic = join(dir, 'auto.json');
    const args = ['--web', '127.0.0.1:0', '--save', manual];
    const launch = ({ context, origin }) => context.request.post(origin + '/api/creation/start', {
      headers: { Origin: origin }, data: { seed: '42', character: { name: 'Keeper' } },
    });
    const rejected = async server => {
      const response = await launch(server);
      assert.equal(response.status(), 422);
      assert.deepEqual(await response.json(), { ok: false, error: 'save_failed' });
      const status = await server.context.request.get(server.origin + '/api/status');
      assert.equal((await status.json()).creating, true);
      assert(!existsSync(manual));
    };
    await withServer(browser, dir, [...args, '--autosave', manual + '.slot2'], async server => {
      await rejected(server);
      assert(!existsSync(manual + '.slot2'));
      await server.stop();
    });
    await withServer(browser, dir, [...args, '--autosave', automatic], async server => {
      mkdirSync(automatic);
      await rejected(server);
      rmdirSync(automatic);
      assert.equal((await launch(server)).status(), 200);
      assert.equal(JSON.parse(readFileSync(automatic, 'utf8')).game.character.name, 'Keeper');
      assert(!existsSync(manual), 'the first autosave wrote the primary manual slot');
      await server.stop();
    });
    const single = join(dir, 'single.json');
    await withServer(browser, dir, ['--web', '127.0.0.1:0', '--save', single], async server => {
      assert.equal((await launch(server)).status(), 200);
      assert.equal(JSON.parse(readFileSync(single, 'utf8')).game.character.name, 'Keeper');
      await server.stop();
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function visit(browser, dir, resume, exercise) {
  const manual = join(dir, 'manual.json');
  const auto = join(dir, 'auto.json');
  await withServer(browser, dir, [
    '--web', '127.0.0.1:0', ...(resume ? ['--load', auto] : ['--campaign']),
    '--lang', 'ko', '--save', manual, '--autosave', auto,
  ], async ({ context, origin, stop: stopServer }) => {
    const page = await context.newPage();
    let action;
    let active;
    let frames = 0;
    page.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
      if (typeof payload === 'string') {
        const snapshot = received(page, payload).snapshot;
        if (snapshot) {
          action = snapshot.action;
          active = snapshot.status?.slots?.active;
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
      document.querySelector('#hint-menu')?.disabled === false &&
      document.querySelector('#map-canvas')?.width > 0);
    const pause = async key => {
      await page.locator('#hint-menu').click();
      await page.locator('#menu-modal .bn-pause-key').filter({ hasText: new RegExp('^' + key + '$') }).click();
    };
    const save = async () => {
      const before = frames;
      await pause('s');
      await waitFor(() => frames > before, 'manual save reply');
      await waitFor(() => existsSync(manual), 'manual save file');
    };
    const waitTurn = async () => {
      const previous = action;
      // BN's wait key (including 5) is recorded as a period.
      await page.keyboard.press('.');
      await waitFor(() => action > previous, 'next turn');
    };
    const stop = async (exit, disconnected) => {
      if (exit === 'quit') {
        await pause('q');
      } else {
        if (exit === 'disconnect') {
          await page.close();
          // Only another player's welcome guarantees that disconnect saving
          // is finished. The autosave could already exist before this turn.
          const reconnect = await context.newPage();
          let welcomed = false;
          reconnect.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
            if (typeof payload === 'string' && received(reconnect, payload).type === 'welcome') welcomed = true;
          }));
          await reconnect.goto(origin, { waitUntil: 'domcontentloaded' });
          await waitFor(() => welcomed, 'player reconnect after disconnect flush');
          disconnected();
        }
      }
      await stopServer(exit !== 'quit');
    };
    await exercise({ page, waitTurn, save, stop, activeSlot: () => active });
  });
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
    await page.keyboard.press('F3');
    const card = page.locator('#slot-modal .slot-card').nth(index - 1);
    await card.click();
    await page.waitForFunction(i => document.querySelectorAll('#slot-modal .slot-card')[i]?.classList.contains('selected'), index - 1);
  };
  const write = page => page.locator('#slot-modal .btn-accent').click();
  const done = page => page.locator('#slot-modal').waitFor({ state: 'hidden' });
  const prior = exit === 'backup';
  let initial;
  let previous;
  try {
    await visit(browser, dir, false, async ({ page, waitTurn, save, stop, activeSlot }) => {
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
      assert.equal(activeSlot(), slot - 1);
      assert.equal(load(selected).actions, prior ? '..' : '.');
      keep(manual, initial);
      await waitTurn();
      await stop(exit, () => {
        keep(manual, initial);
        assert.equal(load(selected).actions, '..');
      });
    });
    keep(manual, initial);
    assert.equal(load(selected).actions, prior ? '...' : '..');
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
    assert.equal(load(auto).actions, '....');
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
    assert.equal(load(selected).actions, '....');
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
    assert.equal(load(manual).actions, '....');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

await withBrowsers(async (browser, name) => {
  await firstCheckpoint(browser);
  console.log('PASS', name, 'creation checkpoint, path conflicts and retry');
  for (const slot of [2, 3, 4]) {
    for (const exit of ['disconnect', 'quit', 'signal', 'backup']) {
      await check(browser, slot, exit);
      console.log('PASS', name, 'slot', slot, exit);
    }
  }
});
