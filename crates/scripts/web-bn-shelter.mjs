// Seed 42 places a closed curtain east and a survivor northwest of an
// unemployed evacuee. Use the same Korean room on the web and in the lobby.
import assert from 'node:assert/strict';

export async function checkShelterExamine(page, frames, waitFor) {
  const viewport = page.viewportSize();
  const current = () => frames.at(-1).snapshot;
  const initial = current();
  const player = initial.scene.player.at;
  const step = async (input, mode, panel) => {
    const count = frames.length;
    if (typeof input === 'string') await page.keyboard.press(input);
    else await input();
    await waitFor(() => frames.length > count, 'shelter input ' + input);
    const view = current();
    assert.notEqual(frames.at(-1).reply, 'refused', String(input));
    assert.equal(view.mode, mode, String(input));
    assert.equal(view.list?.id, panel);
    assert.equal(view.action, initial.action);
    assert.deepEqual(view.hud.clock, initial.hud.clock);
    assert.deepEqual(view.scene.player.at, player);
    return view;
  };
  const zoom = page.locator('#zoom-value');
  assert.equal(await zoom.textContent(), '32px');
  // The second down before release is a real repeat, one more zoom step.
  for (const value of ['64px', '128px']) {
    await page.keyboard.down('z');
    assert.equal(await zoom.textContent(), value);
  }
  await page.keyboard.up('z');
  for (const value of ['64px', '32px']) {
    await page.keyboard.press('Z');
    assert.equal(await zoom.textContent(), value);
  }
  for (const [key, dz] of [['x', 0], ['PageUp', 1], ['PageDown', 0], ['>', -1], ['0', 0]]) {
    const view = await step(key, 'panel', 'look');
    assert.equal(view.scene.floor, initial.scene.floor + dz);
    assert.equal(view.scene.window.look_dz ?? 0, dz);
    assert.deepEqual(view.scene.focus, player);
  }
  await step('Escape', 'move');
  const prompt = await step('e', 'panel', 'examine');
  assert(prompt.map);
  const targets = prompt.scene.marks.filter(m => m.tone === 'good' && m.shape === 'fill');
  for (const [dx, dy] of [[1, 0], [-1, -1]]) {
    assert(targets.some(m => m.at.x === player.x + dx && m.at.y === player.y + dy));
  }
  await page.locator('#cursor-banner .adjacent-prompt').waitFor();
  // The old banner covered up to six squares at this size. Check the
  // actual hit targets, including with an open toolbar, then tap east.
  let east;
  for (const [width, height, toolbar] of [[320, 568, false], [320, 568, true], [568, 300, true], [568, 300, false]]) {
    await page.setViewportSize({ width, height });
    if (await page.locator('#utility-strip').isVisible() !== toolbar) await page.locator('#utility-toggle').click();
    east = await page.locator('#map-canvas').evaluate(async canvas => {
      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      const banner = document.querySelector('#cursor-banner').getBoundingClientRect();
      if (document.querySelector('#utility-strip').getBoundingClientRect().bottom > banner.top) return null;
      const rect = canvas.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      const tile = parseInt(document.querySelector('#zoom-value').textContent, 10);
      for (const dx of [-1, 0, 1]) {
        for (const dy of [-1, 0, 1]) {
          if (document.elementFromPoint(x + dx * tile, y + dy * tile) !== canvas) return null;
        }
      }
      return [x + tile, y];
    });
    assert(east, 'an adjacent square is covered at ' + width + 'x' + height);
  }
  const curtain = await step(() => page.mouse.click(...east), 'panel', 'examine');
  assert.deepEqual(curtain.list.rows.map(row => row.shortcut), ['p', 't']);
  const rows = page.locator('#list-modal .examine-dialog .list-row');
  await rows.filter({ hasText: '커튼 떼어내기' }).waitFor();
  assert.deepEqual(await rows.locator('.list-cursor').allTextContents(), ['p', 't']);
  await step('Escape', 'move');
  // The adjacent window is also a direct right-click target. It must
  // open the same menu without toggling the curtain or spending a turn.
  await page.locator('#list-modal').waitFor({ state: 'hidden' });
  // The mobile HUD returns when the prompt closes. Recompute the east
  // square from the normal map, which is now shorter than the prompt.
  const onMap = await page.locator('#map-canvas').evaluate(async canvas => {
    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
    const rect = canvas.getBoundingClientRect();
    return [rect.left + rect.width / 2 + parseInt(document.querySelector('#zoom-value').textContent, 10),
      rect.top + rect.height / 2];
  });
  const shortcut = await step(() => page.mouse.click(...onMap, { button: 'right' }), 'panel', 'examine');
  assert.deepEqual(shortcut.list.rows.map(row => row.shortcut), ['p', 't']);
  await rows.filter({ hasText: '커튼 떼어내기' }).waitFor();
  await step('Escape', 'move');
  // A single left click on a walkable neighbor previews the route, even
  // one step away. The right button cancels it before examining anything.
  await page.locator('#list-modal').waitFor({ state: 'hidden' });
  const south = await page.locator('#map-canvas').evaluate(async canvas => {
    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
    const rect = canvas.getBoundingClientRect();
    return [rect.left + rect.width / 2,
      rect.top + rect.height / 2 + parseInt(document.querySelector('#zoom-value').textContent, 10)];
  });
  const preview = await step(() => page.mouse.click(...south), 'move');
  assert.deepEqual(preview.status.route.target, { x: player.x, y: player.y + 1 });
  assert.equal(preview.status.route.moving, false);
  const cancelled = await step(() => page.mouse.click(...south, { button: 'right' }), 'move');
  assert(!cancelled.status.route);
  await page.setViewportSize(viewport);

  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  const wound = rows.filter({ hasText: '상처 살피기' });
  await wound.waitFor();
  assert.equal((await rows.locator('.list-cursor').allTextContents()).join(''), 'tspwiradS');
  const expectChoice = async shortcut => {
    const selected = current().list.rows.filter(row => row.selected);
    assert.deepEqual(selected.map(row => row.shortcut), [shortcut]);
    await page.locator('#list-modal .examine-dialog .list-row.selected .list-cursor')
      .filter({ hasText: new RegExp(`^${shortcut}$`) }).waitFor();
  };
  // Talk and Steal are the two ends. The neutral survivor cannot swap
  // or be pushed, so both arrows must skip s and p on the way to wounds.
  await expectChoice('t');
  assert.deepEqual(current().list.rows.slice(1, 3).map(row => [row.shortcut, row.enabled]),
    [['s', false], ['p', false]]);
  for (const [key, shortcut] of [['ArrowUp', 'S'], ['ArrowDown', 't'], ['ArrowDown', 'w']]) {
    await step(key, 'panel', 'examine');
    await expectChoice(shortcut);
  }
  // A literal period must not confirm the highlighted row. Use the next
  // arrow's reply on the same socket to check this without a timed delay.
  const beforePeriod = frames.length;
  await page.keyboard.press('.');
  await step('ArrowUp', 'panel', 'examine');
  await expectChoice('t');
  assert.equal(frames.length, beforePeriod + 1, 'period sent an NPC examine command');
  await step('ArrowDown', 'panel', 'examine');
  await expectChoice('w');
  await step('Enter', 'panel', 'examine');
  const woundsTitle = page.locator('.examine-dialog .modal-title').filter({ hasText: '부상 상태' });
  await woundsTitle.waitFor();
  await step('Escape', 'move');

  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  const swap = rows.filter({ hasText: '자리 바꾸기' });
  await step(() => swap.click(), 'panel', 'examine');
  await expectChoice('s');
  await page.locator('.examine-dialog .list-detail').filter({ hasText: '동료' }).waitFor();
  await step(() => wound.click(), 'panel', 'examine');
  await woundsTitle.waitFor();
  await step('Escape', 'move');
  for (const cancel of ['Escape', () => page.keyboard.down('n')]) {
    await step('e', 'panel', 'examine');
    await step('7', 'panel', 'examine');
    await step('a', 'panel', 'examine');
    await step(cancel, 'move');
  }
  // Keep n held until the declined attack has closed. The next e reply
  // must be the only new frame, with no southeast step or elapsed turn.
  await page.locator('#list-modal').waitFor({ state: 'hidden' });
  const afterCancel = frames.length;
  await page.keyboard.down('n');
  await page.keyboard.up('n');
  await step('e', 'panel', 'examine');
  assert.equal(frames.length, afterCancel + 1, 'holding n moved after declining an attack');
  await step('7', 'panel', 'examine');
  await step('S', 'panel', 'examine');
  assert.equal(current().list.rows.find(r => r.selected).shortcut, 'n');
  await step('N', 'move');
}
