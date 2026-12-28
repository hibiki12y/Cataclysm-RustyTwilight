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
  for (const [key, value] of [['z', '64px'], ['Z', '32px']]) {
    await page.keyboard.press(key);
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
  await step(() => page.mouse.click(...east), 'panel', 'examine');
  const rows = page.locator('#list-modal .examine-dialog .list-row');
  await rows.filter({ hasText: '커튼 떼어내기' }).waitFor();
  assert.deepEqual(await rows.locator('.list-cursor').allTextContents(), ['p', 't']);
  await step('Escape', 'move');
  await page.setViewportSize(viewport);

  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  const wound = rows.filter({ hasText: '상처 살피기' });
  await wound.waitFor();
  assert.equal((await rows.locator('.list-cursor').allTextContents()).join(''), 'tspwiradS');
  const swap = rows.filter({ hasText: '자리 바꾸기' });
  await step(() => swap.click(), 'panel', 'examine');
  assert.equal(current().list.rows.find(r => r.selected).shortcut, 's');
  await page.locator('.examine-dialog .list-detail').filter({ hasText: '동료' }).waitFor();
  await step(() => wound.click(), 'panel', 'examine');
  await page.locator('.examine-dialog .modal-title').filter({ hasText: '부상 상태' }).waitFor();
  await step('Escape', 'move');
  for (const cancel of ['Escape', 'n']) {
    await step('e', 'panel', 'examine');
    await step('7', 'panel', 'examine');
    await step('a', 'panel', 'examine');
    await step(cancel, 'move');
  }
  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  await step('S', 'panel', 'examine');
  assert.equal(current().list.rows.find(r => r.selected).shortcut, 'n');
  await step('N', 'move');
}
