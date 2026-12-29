// Seed 42 places a closed curtain east and a survivor northwest of an
// unemployed evacuee. Use the same Korean room on the web and in the lobby.
import assert from 'node:assert/strict';

/// Before a direction prompt, the full sidebar and toolbar must leave all
/// eight neighboring tiles tappable even one zoom step above the default.
async function checkMobileToolbar(page) {
  const original = page.viewportSize();
  const canvas = page.locator('#map-canvas');
  const toggle = page.locator('#utility-toggle');
  const strip = page.locator('#utility-strip');
  const open = await strip.isVisible();
  if (open) await toggle.click();
  for (const [width, height] of [[320, 568], [568, 300]]) {
    await page.setViewportSize({ width, height });
    const before = await canvas.boundingBox();
    await toggle.click();
    await page.locator('#zoom-in').click();
    assert.deepEqual(await canvas.boundingBox(), before);
    assert(await canvas.evaluate(async map => {
      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      const tile = parseInt(document.querySelector('#zoom-value').textContent, 10);
      const bar = document.querySelector('#utility-strip').getBoundingClientRect();
      const hud = document.querySelector('#bn-sidebar').getBoundingClientRect();
      if (tile !== 64 || bar.top < hud.bottom || bar.bottom > innerHeight) return false;
      const rect = map.getBoundingClientRect();
      for (const dx of [-tile, 0, tile]) {
        for (const dy of [-tile, 0, tile]) {
          if (document.elementFromPoint(rect.left + rect.width / 2 + dx, rect.top + rect.height / 2 + dy) !== map) return false;
        }
      }
      return true;
    }), 'mobile toolbar covers a neighbor or the sidebar at ' + width + 'x' + height);
    await page.locator('#zoom-out').click();
    await toggle.click();
    assert.deepEqual(await canvas.boundingBox(), before);
  }
  await page.setViewportSize(original);
  if (open) await toggle.click();
}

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
  await checkMobileToolbar(page);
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
  // A two-row menu pages by one, but its wheel jumps clamp to an edge.
  // Neither input may invoke the selected row.
  const wheel = delta => async () => {
    await rows.first().hover();
    await page.mouse.wheel(0, delta);
  };
  for (const [input, key] of [['PageDown', 't'], ['PageDown', 'p'], [wheel(80), 't'], [wheel(-80), 'p']]) {
    const changed = await step(input, 'panel', 'examine');
    assert.equal(changed.list.rows.find(r => r.selected).shortcut, key);
  }
  // Both rows name the same window in the location column. Only Peek
  // mentions 'closed' in its action. Start on Tear down and filter by touch.
  await page.setViewportSize({ width: 320, height: 568 });
  const filterButton = page.locator('.examine-dialog .examine-filter');
  await filterButton.waitFor();
  const targetsFit = await rows.evaluateAll(buttons => buttons.every(button => {
    const first = button.querySelector('.list-cell-first');
    const bounds = button.getBoundingClientRect();
    const hit = document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
    return bounds.height >= 44 && bounds.x >= 0 && bounds.right <= innerWidth &&
      first.clientWidth >= 100 && first.scrollWidth <= first.clientWidth && button.contains(hit);
  }));
  assert(targetsFit, 'a curtain action is clipped or covered');
  assert((await filterButton.boundingBox()).height >= 44);
  await step('ArrowDown', 'panel', 'examine');
  const editing = await step(() => filterButton.click(), 'panel', 'examine');
  assert(editing.list.edit);
  const field = page.locator('.examine-dialog input.edit-input');
  const drafts = frames.length;
  await field.fill('no such action');
  await page.locator('.examine-results .list-empty').waitFor();
  await field.fill('떼어');
  assert.deepEqual(await rows.locator('.list-cursor').allTextContents(), ['t']);
  await field.fill('closed');
  assert.deepEqual(await rows.locator('.list-cursor').allTextContents(), ['p']);
  assert(await rows.first().isDisabled());
  assert.equal(frames.length, drafts, 'preview must not submit a search or action');
  assert((await field.boundingBox()).width >= 100);
  const narrowed = await step(() => field.press('Enter'), 'panel', 'examine');
  assert.deepEqual(narrowed.list.rows.map(row => [row.shortcut, row.selected]), [['p', true]]);
  assert.deepEqual(await rows.locator('.list-cursor').allTextContents(), ['p']);
  await step('Escape', 'move');
  await page.setViewportSize({ width: 568, height: 300 });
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
  const wound = rows.filter({ hasText: '부상 조사하기' });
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
  const beforeDisabled = frames.length;
  for (const key of ['s', 'p', 'r', 'q', 'Q', 'Space']) await page.keyboard.press(key);
  for (const [key, shortcut] of [['ArrowUp', 'S'], ['ArrowDown', 't'], ['ArrowDown', 'w']]) {
    await step(key, 'panel', 'examine');
    await expectChoice(shortcut);
  }
  assert.equal(frames.length, beforeDisabled + 3, 'an inactive shortcut sent an NPC command');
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
  assert.equal(current().list.rows.slice(0, 6).length, 6);
  await step('Escape', 'move');

  // This evacuee has no medical supplies. BN still offers i, then returns
  // to the map for free. A neutral resident cannot be asked to sort armor.
  await step('e', 'panel', 'examine');
  const patient = await step('7', 'panel', 'examine');
  assert.equal(patient.list.rows.find(r => r.shortcut === 'i').enabled, true);
  assert.equal(patient.list.rows.find(r => r.shortcut === 'r').enabled, false);
  await step('i', 'move');

  // The w filter has a disabled first hit ("Swap positions"). The cursor
  // should move forward to "Examine wounds" before Enter is pressed.
  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  await step('/', 'panel', 'examine');
  const query = page.locator('#list-modal input.edit-input');
  await query.fill('w');
  assert.equal(await page.locator('.examine-results .selected .list-cursor').textContent(), 'w');
  const result = await step(() => query.press('Enter'), 'panel', 'examine');
  assert.equal(result.list.rows.find(r => r.selected).shortcut, 'w');
  await step('Enter', 'panel', 'examine');
  await woundsTitle.waitFor();
  await step('Escape', 'move');

  await step('e', 'panel', 'examine');
  await step('7', 'panel', 'examine');
  const swap = rows.filter({ hasText: '위치 바꾸기' });
  await step(() => swap.click(), 'panel', 'examine');
  await expectChoice('s');
  await page.locator('.examine-dialog .list-detail').filter({ hasText: '동료' }).waitFor();
  await step(() => wound.click(), 'panel', 'examine');
  await woundsTitle.waitFor();
  await step('Escape', 'move');
  for (const cancel of ['Escape', () => page.keyboard.down('N')]) {
    await step('e', 'panel', 'examine');
    await step('7', 'panel', 'examine');
    await step('a', 'panel', 'examine');
    const warning = page.locator('#list-modal .npc-confirmation');
    await warning.waitFor();
    const answer = () => current().list.rows.find(r => r.selected).shortcut;
    assert.equal(answer(), 'N');
    const before = frames.length;
    for (const key of ['y', 'n', 'ArrowUp', 'ArrowDown', '.', '/']) await page.keyboard.press(key);
    await step('ArrowLeft', 'panel', 'examine');
    assert.equal(frames.length, before + 1, 'unbound warning key sent a command');
    assert.equal(answer(), 'Y');
    await step('ArrowRight', 'panel', 'examine');
    assert.equal(answer(), 'N');
    const positions = await warning.locator('.list-row').evaluateAll(buttons =>
      buttons.map(button => button.getBoundingClientRect()).map(({ left, right, top }) => ({ left, right, top })));
    assert.equal(positions.length, 2);
    assert.equal(positions[0].top, positions[1].top);
    assert(positions[0].right <= positions[1].left);
    await step(cancel, 'move');
  }
  // Keep N held until the declined attack has closed. The next e reply
  // must be the only new frame, with no southeast step or elapsed turn.
  await page.locator('#list-modal').waitFor({ state: 'hidden' });
  const afterCancel = frames.length;
  await page.keyboard.down('N');
  await page.keyboard.up('N');
  await step('e', 'panel', 'examine');
  assert.equal(frames.length, afterCancel + 1, 'holding N moved after declining an attack');
  await step('7', 'panel', 'examine');
  await step('S', 'panel', 'examine');
  assert.equal(current().list.rows.find(r => r.selected).shortcut, 'N');
  await step('N', 'move');
}
