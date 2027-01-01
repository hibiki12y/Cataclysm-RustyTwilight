// crossMapBoundary leaves Lee just west of a previously crossed boundary.
// Reuse that known outdoor route, keeping its original checkpoint intact.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { STRIDE_INTERVAL_MS } from '../crt/web/protocol.js';
import { waitFor, withServer } from './web-browser.mjs';

function position({ scene }, at = scene.player.at) {
  const [x, y] = scene.window.origin;
  return [x + at.x, y + at.y, scene.floor];
}

function seconds({ hud }) {
  const { day, hour, minute, second } = hud.clock;
  return ((day * 24 + hour) * 60 + minute) * 60 + second;
}

function unchanged(snapshot, reference) {
  assert.deepEqual(position(snapshot), position(reference));
  assert.deepEqual(snapshot.hud.place, reference.hud.place);
  assert.deepEqual(snapshot.hud.clock, reference.hud.clock);
  assert.equal(snapshot.action, reference.action);
}

function controls(page, messages) {
  return async (key, reply = 'done') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'overmap walk ' + key);
    // A busy browser may already have submitted the next timed step.
    const frame = messages[before];
    assert.equal(frame.type, 'snapshot', key);
    assert.equal(frame.reply, reply, key);
    return frame.snapshot;
  };
}

// Hold the third real timer request and the strides queued behind it until
// the player has confirmed the stop. No artificial stride or sleep is needed.
async function delayStride(page) {
  return page.evaluateHandle(() => {
    const send = WebSocket.prototype.send;
    let count = 0;
    const held = [];
    WebSocket.prototype.send = function (data) {
      const cmd = JSON.parse(data).command?.cmd;
      if (['stride', 'stride_ahead'].includes(cmd) && ++count >= 3) {
        held.push({ cmd, go: () => send.call(this, data) });
        return;
      }
      return send.call(this, data);
    };
    return {
      waiting: () => held.length >= 2,
      release() {
        for (const { go } of held) go();
        return held.map(({ cmd }) => cmd);
      },
      restore() { WebSocket.prototype.send = send; },
    };
  });
}

export async function checkBnWalking(browser, dir, visit) {
  const save = join(dir, 'walking.json');
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--save', save, '--load'];
  let stopped;
  await withServer(browser, dir, [...args, join(dir, 'character.json')], async ({ context, origin, stop }) => {
    await context.clock.install();
    const { page, messages, errors, ready } = await visit(context, origin);
    const press = controls(page, messages);
    const start = await ready('Lee');
    assert.equal(start.mode, 'move');
    assert.equal(start.hud.seed, 181);
    assert.equal(start.overmap_mini.kind, 'scenario');
    const { x, y, z } = start.hud.place;
    const target = [x + 1, y, z];
    await press('m');
    assert.deepEqual((await press('ArrowRight')).map_notes.center, target);
    for (const confirm of [false, true]) {
      const preview = await press('W');
      unchanged(preview, start);
      assert.equal(preview.mode, 'overmap');
      assert(!preview.status.route);
      const travel = preview.map_notes.travel;
      assert(!travel.error, travel.error);
      assert.deepEqual(travel.path, [target]);
      assert.equal(travel.confirm, confirm);
    }
    const dialog = page.locator('dialog.om-travel-dialog[open]');
    await dialog.waitFor();
    // Let each of the first two real steps finish before the next timer.
    // Otherwise a slow server can already be queuing stride_ahead at step three.
    await page.clock.pauseAt(new Date(Date.now() + 1000));
    const gate = await delayStride(page);
    try {
      const first = messages.length + 1;
      const approved = await press('Y');
      unchanged(approved, start);
      assert.equal(approved.mode, 'move');
      assert.equal(approved.status.route.moving, true);
      assert(approved.status.route.steps.length >= 3);
      for (let step = 1; step <= 2; ++step) {
        await page.clock.runFor(step === 1 ? 1 : STRIDE_INTERVAL_MS);
        await waitFor(() => messages.length >= first + step, 'scheduled step ' + step);
      }
      await page.clock.resume();
      await dialog.waitFor({ state: 'hidden' });
      await page.waitForFunction(gate => gate.waiting(), gate);
      await page.locator('#route-bar #btn-stop').waitFor();
      await page.locator('#btn-walk').waitFor({ state: 'hidden' });
      await waitFor(() => messages.length >= first + 2, 'two scheduled walking steps');
      assert.equal(messages.length, first + 2);
      for (let i = 0; i < 2; ++i) {
        const { type, reply, snapshot } = messages[first + i];
        assert.equal(type, 'snapshot');
        assert.equal(reply, 'done');
        assert.equal(snapshot.mode, 'move');
        assert.equal(snapshot.status.route.moving, true);
        assert.equal(snapshot.action, start.action + i + 1);
        assert.deepEqual(position(snapshot), position(approved, approved.status.route.steps[i]));
      }
      const walked = messages[first + 1].snapshot;
      assert.notDeepEqual(position(walked), position(start));
      assert(seconds(walked) > seconds(start));
      const paused = await press('Escape');
      unchanged(paused, walked);
      assert.equal(paused.status.route.moving, false);
      assert(Number.isInteger(paused.status.route.confirm_stop));
      assert.deepEqual(paused.status.route.steps, walked.status.route.steps);
      const question = page.getByRole('dialog', { name: 'Confirm: Cancel Auto-move?', exact: true });
      await question.waitFor();
      stopped = await press('Y');
      unchanged(stopped, paused);
      assert.equal(stopped.mode, 'move');
      assert(!stopped.status.route);
      await dialog.waitFor({ state: 'hidden' });
      await page.locator('#route-bar').waitFor({ state: 'hidden' });
      const before = messages.length;
      const [third, ...others] = await gate.evaluate(gate => gate.release());
      assert.equal(third, 'stride');
      assert(others.length && others.every(cmd => cmd === 'stride_ahead'), others.join());
      await waitFor(() => messages.length > before + others.length, 'late strides after stopping');
      const late = messages[before];
      assert.equal(late.type, 'refused');
      assert.equal(late.code, 'not_now');
      unchanged(late.snapshot, stopped);
      assert(!late.snapshot.status.route);
      for (const { type, reply, snapshot } of messages.slice(before + 1)) {
        assert.deepEqual([type, reply], ['snapshot', 'ignored']);
        unchanged(snapshot, stopped);
      }
    } finally {
      await gate.evaluate(gate => gate.restore());
      await gate.dispose();
    }
    await page.keyboard.press('S');
    await page.locator('#question-modal').waitFor();
    await press('Y', 'quit');
    await stop(false);
    assert.deepEqual(errors, []);
  });

  // A fresh process must recover the two committed steps without restoring
  // the walk, the preview or the confirmation. Action numbers are per session.
  await withServer(browser, dir, [...args, save], async ({ context, origin, stop }) => {
    const { page, messages, errors, ready, quit } = await visit(context, origin);
    const resumed = await ready('Lee');
    assert.equal(resumed.mode, 'move');
    assert.deepEqual(position(resumed), position(stopped));
    assert.deepEqual(resumed.hud.clock, stopped.hud.clock);
    assert.deepEqual(resumed.hud.place, stopped.hud.place);
    assert(!resumed.status.route);
    const press = controls(page, messages);
    const map = await press('m');
    assert.deepEqual(map.map_notes.travel.path, []);
    assert.equal(map.map_notes.travel.confirm, false);
    unchanged(await press('Escape'), resumed);
    await quit();
    await stop(false);
    assert.deepEqual(errors, []);
  });
}
