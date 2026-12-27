// Exercise the browser's actual key listeners, menu stack, camera and server
// dispatch on the English evacuee start in check-web-creation.mjs.
import assert from 'node:assert/strict';
import { waitFor } from './web-browser.mjs';

// Sample the player and surrounding ground after the scheduled canvas draw.
// The camera must move independently of the player and return to its origin.
async function centerPixels(page) {
  return page.locator('#map-canvas').evaluate(async canvas => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const x = Math.floor(canvas.width / 2) - 48;
    const y = Math.floor(canvas.height / 2) - 48;
    const pixels = canvas.getContext('2d').getImageData(x, y, 96, 96).data;
    return new Uint32Array(pixels.buffer).reduce((sum, pixel) => (Math.imul(sum, 31) + pixel) | 0, 0);
  });
}

// Select the last entry before switching to touch rows. A second resize
// should keep the visible choice, scroll position and keyboard focus intact.
async function checkMenuResize(page, menu) {
  const original = page.viewportSize();
  await page.keyboard.press('End');
  const row = menu.locator('button[aria-current=true]');
  const read = () => row.evaluate(async button => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const list = button.parentElement;
    const rect = button.getBoundingClientRect();
    const bounds = list.getBoundingClientRect();
    return {
      visible: rect.top >= bounds.top - 1 && rect.bottom <= bounds.bottom + 1,
      text: button.textContent, focused: button === document.activeElement, scroll: list.scrollTop,
    };
  });
  const before = await read();
  await page.setViewportSize({ width: 320, height: 568 });
  const narrow = await read();
  assert(narrow.visible, before.text + ' scrolled out of view');
  assert.equal(narrow.text, before.text);
  assert.equal(narrow.focused, before.focused);
  await page.setViewportSize({ width: 340, height: 568 });
  assert.deepEqual(await read(), narrow);
  await page.setViewportSize(original);
}

export async function checkBnInput(page, messages) {
  const before = messages.length;
  const initial = messages.at(-1).snapshot;
  const press = key => page.keyboard.press(key);
  const modal = page.locator('#action-menu-modal');
  const menu = page.locator('#menu-modal');
  const confirm = page.locator('#question-modal');
  const hidden = { state: 'hidden' };

  const center = await centerPixels(page);
  for (const [first, reverse] of [['H', 'L'], ['K', 'J']]) {
    await press(first);
    assert.notEqual(await centerPixels(page), center, first + ' pans the camera');
    await press(reverse);
    assert.equal(await centerPixels(page), center, reverse + ' undoes the pan');
  }
  await press('L');
  await press(':');
  assert.equal(await centerPixels(page), center);
  const zoom = () => page.locator('#zoom-value').textContent().then(text => Number.parseInt(text, 10));
  const width = await zoom();
  await press('z');
  assert(await zoom() > width);
  await press('Z');
  assert.equal(await zoom(), width);

  const minimap = page.locator('#bn-overmap');
  await minimap.waitFor();
  await press('N');
  await minimap.waitFor(hidden);
  // An IME may send Process with the physical key, even outside editable fields.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent('keydown', {
    key: 'Process', code: 'KeyN', shiftKey: true, isComposing: true, cancelable: true,
  })));
  await minimap.waitFor();
  await press('}');
  await page.locator('#menu-sidebar-style:focus').waitFor();
  await press('Escape');
  await menu.locator('.bn-pause-row').first().waitFor();
  await press('Escape');
  await menu.waitFor(hidden);

  // The game must not receive movement, waits, P-as-save, or Q-as-quit.
  await press('?');
  const help = page.locator('#help-modal .help-grid');
  await help.waitFor();
  await press('End');
  assert(await help.evaluate(grid => grid.scrollHeight <= grid.clientHeight || grid.scrollTop > 0));
  await press('Home');
  assert.equal(await help.evaluate(grid => grid.scrollTop), 0);
  await press('ArrowRight');
  await press('.');
  const filter = page.locator('#help-filter');
  await press('/');
  await page.locator('#help-filter:focus').waitFor();
  await page.keyboard.type('P q');
  assert.equal(await filter.inputValue(), 'P q');
  await help.locator('.help-empty').waitFor();
  await filter.fill('M');
  const match = help.locator('.help-row:visible');
  assert.equal(await match.count(), 1);
  assert.match(await match.innerText(), /Missions/);
  await filter.fill('m');
  assert.equal(await match.count(), 1);
  assert.match(await match.innerText(), /Map/);
  await press('Escape');
  await help.waitFor(hidden);
  await press('0');
  await help.waitFor();
  assert.equal(await filter.count(), 0);
  assert.match(await help.innerText(), /Choose a book to read/);
  await press('Escape');
  await help.waitFor(hidden);
  await press('P');
  await page.locator('#log-modal').waitFor();
  await press('j');
  await press('.');
  await press('P');
  await page.locator('#log-modal').waitFor(hidden);
  await press('q');
  await press('Q');
  // The pause-menu shortcut must not bypass the save/exit confirmation.
  await press('Escape');
  await menu.waitFor();
  await checkMenuResize(page, menu);
  await press('q');
  await confirm.filter({ hasText: /Quit game|Save and quit/i }).waitFor();
  await press('Escape');
  await confirm.waitFor(hidden);
  await menu.waitFor(hidden);
  assert.equal(messages.length, before, 'cancelled menu quit reached the server');
  await press('S');
  await confirm.filter({ hasText: /Save and quit/i }).waitFor();
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent('keydown', {
    key: 'Y', code: 'KeyY', repeat: true, cancelable: true,
  })));
  assert(await confirm.isVisible(), 'a held key must not confirm Save and quit');
  await press('n');
  await confirm.waitFor(hidden);

  await press('Enter');
  await modal.locator('.action-menu-row').filter({ hasText: 'Inventory' }).waitFor();
  await press('3');
  await modal.locator('.action-menu-row').filter({ hasText: 'Open inventory' }).waitFor();
  await checkMenuResize(page, modal);
  await press('Escape');
  await modal.locator('.action-menu-row').filter({ hasText: 'Interact' }).waitFor();
  await press('Escape');
  await modal.waitFor(hidden);
  assert.equal(messages.length, before, 'client-only keys sent a game command');

  await checkOvermapKeys(page, messages);
  const open = async (key, id) => {
    const count = messages.length;
    await press(key);
    await waitFor(() => messages.length > count, 'BN panel ' + id);
    const snapshot = messages.at(-1).snapshot;
    assert.equal(snapshot.list?.id, id);
    assert.equal(snapshot.action, initial.action);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
    await page.locator(snapshot.map ? '#cursor-banner' : '#list-modal').waitFor();
  };
  const close = async key => {
    const count = messages.length;
    await press(key);
    await waitFor(() => messages.length > count, 'closing BN panel');
    assert.equal(messages.at(-1).snapshot.mode, 'move');
    assert.equal(messages.at(-1).snapshot.action, initial.action);
  };
  // All six BN categories are reachable. Check both DOM focus and the
  // authoritative skill cursor without spending XP or advancing a turn.
  const sheet = page.locator('#screen-modal .char-sheet');
  const focus = sheet.locator('.cs-focused > .cs-box-title');
  await press('@');
  await focus.filter({ hasText: 'STATS' }).waitFor();
  for (const section of ['ENCUMBRANCE', 'SKILLS']) {
    await press('Tab');
    await focus.filter({ hasText: section }).waitFor();
  }
  const selected = sheet.locator('.cs-focused .cs-row[aria-current=true]');
  const first = await selected.innerText();
  await press('ArrowDown');
  await waitFor(() => messages.at(-1).snapshot.character_sheet?.offset === 1, 'second skill');
  await selected.filter({ hasNotText: first }).waitFor();
  assert.notEqual(await selected.innerText(), first);
  for (const section of ['TRAITS', 'BIONICS', 'EFFECTS', 'STATS']) {
    await press('Tab');
    await focus.filter({ hasText: section }).waitFor();
  }
  await press('Shift+Tab');
  await focus.filter({ hasText: 'EFFECTS' }).waitFor();
  // A touch on a different section should select that exact skill without
  // toggling training or requiring a second touch to move the cursor.
  await sheet.locator('.char-sheet-grid > .cs-box').nth(2).locator('.cs-row').nth(4).click();
  await waitFor(() => messages.at(-1).snapshot.character_sheet?.offset === 4, 'touched skill');
  await focus.filter({ hasText: 'SKILLS' }).waitFor();
  await close('Escape');
  await open(')', 'scoreboard');
  const tabs = page.locator('#list-modal .modal-title-wrap .bn-opt-tab');
  assert.deepEqual(await tabs.allTextContents(), ['ACHIEVEMENTS', 'SCORES', 'KILLS']);
  await tabs.last().click();
  await waitFor(() => messages.at(-1).snapshot.list?.tabs?.active === 2, 'kill tab');
  await press('Shift+Tab');
  await waitFor(() => messages.at(-1).snapshot.list?.tabs?.active === 1, 'score tab');
  await close('Escape');
  await checkInventoryKeys(page, messages);
  await open('"', 'movement-mode');
  assert.match(await page.locator('#list-modal').innerText(), /Crouch/);
  await close('w'); // Keep walking. Do not consume a turn to reselect the active mode.
  for (const [key, id] of [['e', 'examine'], ['X', 'peek'], ['V', 'listitems'], ['v', 'morale'], ['r', 'reload-item'], ['U', 'unload-item']]) {
    await open(key, id);
    await close('Escape');
  }
  await checkRecipeBrowser(page, messages);
  await checkConstructionBrowser(page, messages);
}

// Pan away from the player before zooming so an implicit recenter is visible.
// Finding, hiding and deleting a note must leave the survivor in place.
async function checkOvermapKeys(page, messages) {
  const initial = messages.at(-1).snapshot;
  const notes = () => messages.at(-1).snapshot.map_notes;
  const press = key => page.keyboard.press(key);
  const step = async key => {
    const before = messages.length;
    await press(key);
    await waitFor(() => messages.length > before, 'overmap key ' + key);
    const { snapshot, reply } = messages.at(-1);
    assert.notEqual(reply, 'refused', key);
    assert.equal(snapshot.mode, key === 'Escape' ? 'move' : 'overmap');
    assert.equal(snapshot.action, initial.action);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await step('m');
  await page.locator('#screen-modal .om-note-tools').waitFor();
  const [x, y, z] = notes().center;
  await step('ArrowRight');
  const lines = page.locator('.scenario-chart .screen-pre .screen-line');
  for (const [key, width, height] of [['Z', 95, 45], ['z', 63, 29], ['z', 31, 15], ['Z', 63, 29]]) {
    await step(key);
    assert.deepEqual(notes().center, [x + 1, y, z]);
    await page.waitForFunction(n => document.querySelectorAll('.scenario-chart .screen-pre .screen-line').length === n, height);
    const middle = await lines.nth(Math.floor(height / 2)).textContent();
    assert.equal(Array.from(middle).length, width);
    assert.equal(middle.indexOf('@'), Math.floor(width / 2) - 1);
  }
  await press('N');
  await page.locator('input.om-note-text').fill('Shelter entrance');
  await step('Enter');
  const current = page.locator('.om-note-tools .om-note-current');
  await current.filter({ hasText: 'Shelter entrance' }).waitFor();
  await press('G');
  await current.waitFor({ state: 'hidden' });
  await press('G');
  await current.waitFor();
  await step('0');
  assert.deepEqual(notes().center, [x, y, z]);
  await press('L');
  await page.locator('input.om-note-search').fill('entrance');
  assert.equal(await page.locator('.om-note-list button').count(), 1);
  await step('Enter');
  assert.deepEqual(notes().center, [x + 1, y, z]);
  const dialog = page.locator('dialog.om-note-dialog[open]');
  await press('D');
  await dialog.waitFor();
  await press('n');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal(notes().entries.length, 1);
  await press('D');
  await dialog.waitFor();
  await step('Y');
  assert.deepEqual(notes().entries, []);
  await step('Escape');
}

// Remap a pair of occupied gameplay keys, then use the new inventory
// shortcut. Category mode, touches and item actions all share the same row.
async function checkInventoryKeys(page, messages) {
  const start = messages.at(-1).snapshot;
  const press = key => page.keyboard.press(key);
  const binding = page.locator('#help-modal [data-binding=inventory]');
  const help = page.locator('#help-modal');
  const initial = messages.length;
  await press('?');
  await binding.click();
  await press('m');
  await help.locator('.binding-hint').filter({ hasText: 'Swap keys' }).waitFor();
  await press('n');
  assert.equal(await binding.locator('kbd').innerText(), 'i');
  await binding.click();
  await press('m');
  await press('Y');
  await binding.locator('kbd').filter({ hasText: /^m$/ }).waitFor();
  await press('Escape');
  await help.waitFor({ state: 'hidden' });
  assert.equal(messages.length, initial);

  await press('m');
  const sheet = page.locator('#screen-modal .inventory-sheet');
  const rows = sheet.locator('.inventory-row');
  await rows.first().waitFor();
  const state = () => messages.at(-1).snapshot;
  assert.equal(state().item_action, 'inventory');
  await press('Tab');
  await sheet.locator('.inventory-tools [aria-pressed=true]').waitFor();
  // Grouping by category can reorder the items on this page.
  const second = state().inventory.rows[1];
  await rows.nth(1).click();
  await sheet.locator('.inventory-detail .inventory-name').filter({ hasText: second.name }).waitFor();
  assert.equal(state().inventory.selected, 1);
  await press('Enter');
  await sheet.locator('.inventory-action').first().waitFor();
  assert.equal(state().item_action, 'inventory_item');
  await press('Escape');
  await sheet.locator('.inventory-tools').waitFor();
  assert.equal(state().inventory.selected, 1);
  await press('Escape');
  await sheet.waitFor({ state: 'hidden' });
  assert.equal(state().mode, 'move');
  assert.equal(state().action, start.action);
  assert.deepEqual(state().hud.place, start.hud.place);
  await press('?');
  await help.getByText('Restore defaults', { exact: true }).click();
  await press('Y');
  await binding.locator('kbd').filter({ hasText: /^i$/ }).waitFor();
  await press('Escape');
  await help.waitFor({ state: 'hidden' });
}

// The filtered recipe and its batch cursor must survive the result dialog.
// All of these commands are free, including r to clear a search.
async function checkRecipeBrowser(page, messages) {
  const initial = messages.at(-1).snapshot;
  const screen = page.locator('#screen-modal');
  const press = async (key, mode = 'crafting') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'crafting shortcut ' + key);
    const { snapshot } = messages.at(-1);
    assert.equal(snapshot.mode, mode, key);
    assert.equal(snapshot.action, initial.action, key);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await press('&');
  const active = screen.locator('.recipe-categories [aria-pressed=true]');
  const subtab = screen.locator('.recipe-subcategories [aria-pressed=true]');
  const rows = screen.locator('.recipe-list .screen-row');
  const detail = screen.locator('.recipe-detail');
  await subtab.filter({ hasText: /^FAVORITE$/i }).waitFor();
  await screen.locator('.recipe-category-link').filter({ hasText: /WEAPON/i }).click();
  await active.filter({ hasText: /^WEAPON$/i }).waitFor();
  await screen.locator('.recipe-subcategories .recipe-tab').filter({ hasText: /^PIERCING$/i }).click();
  await subtab.filter({ hasText: /^PIERCING$/i }).waitFor();
  assert(await rows.count() <= 51);
  await rows.filter({ hasText: /\d+\s*pointy stick$/i }).click();
  await detail.locator('.detail-pane-title').filter({ hasText: /^pointy stick\s+×1$/i }).waitFor();
  await detail.filter({ hasText: /Quality 1/i }).waitFor();
  assert.equal(await detail.locator('.recipe-start').isDisabled(),
    Boolean(messages.at(-1).snapshot.recipes.details.problem));
  await press('*');
  await press('Shift+Tab');
  await rows.filter({ hasText: /★ pointy stick/i }).waitFor();
  await press('*');
  await press('Tab');
  await active.filter({ hasText: /^WEAPON$/i }).waitFor();
  await press('f');
  await screen.locator('.recipe-search').waitFor();
  assert.equal(await screen.locator('.recipe-list .screen-row:enabled').count(), 0);
  for (const key of 'pointy_stick') await press(key);
  await press('Enter');
  await screen.filter({ hasText: /pointy stick/i }).waitFor();
  await press('b');
  await press('ArrowDown');
  await screen.filter({ hasText: /2\s*\/\s*50/ }).waitFor();
  await press('e');
  await screen.filter({ hasText: /Recipe result/i }).waitFor();
  await press('Escape');
  await screen.filter({ hasText: /2\s*\/\s*50/ }).waitFor();
  await rows.nth(2).click();
  await screen.filter({ hasText: /3\s*\/\s*50/ }).waitFor();
  await detail.locator('.detail-pane-title').filter({ hasText: /pointy stick\s+×3/i }).waitFor();
  await press('b');
  await press('r');
  await active.filter({ hasText: /^WEAPON$/i }).waitFor();
  assert.equal(messages.at(-1).snapshot.recipes.filter, '');
  await press('Escape', 'move');
}


// Selecting a building is free. The second Escape leaves the list after
// the first one cancels placement, with neither action changing the map.
async function checkConstructionBrowser(page, messages) {
  const initial = messages.at(-1).snapshot;
  const screen = page.locator('#screen-modal');
  const press = async (key, mode = 'homestead') => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'construction shortcut ' + key);
    const { snapshot } = messages.at(-1);
    assert.equal(snapshot.mode, mode, key);
    assert.equal(snapshot.action, initial.action, key);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
  };
  await press('*');
  await screen.filter({ hasText: /CONSTRUCTION\s+‹ All ›/ }).waitFor();
  await press('Tab');
  await screen.filter({ hasText: /‹ Constructions ›/ }).waitFor();
  await press('Shift+Tab');
  await press('f');
  for (const key of 'crafting_spot') await press(key);
  await press('Enter');
  await screen.filter({ hasText: /Make crafting spot/i }).waitFor();
  await press('*');
  await screen.filter({ hasText: /★ Make crafting spot/i }).waitFor();
  await press('r');
  await press('ArrowLeft');
  await screen.filter({ hasText: /‹ Favorite ›/ }).waitFor();
  await press('Enter');
  await screen.filter({ hasText: /Where to build/i }).waitFor();
  await press('Escape');
  await screen.filter({ hasText: /‹ Favorite ›/ }).waitFor();
  await press('*');
  await screen.filter({ hasText: /No matching constructions/ }).waitFor();
  // A touch pick selects a stable project id. Only a subsequent direction
  // would start work, so this browser check can safely cancel and continue.
  const rows = screen.locator('.construction-projects .screen-row');
  await screen.locator('.construction-tab').filter({ hasText: /^All$/ }).click();
  await rows.nth(1).waitFor();
  assert(await rows.count() <= 51);
  await rows.nth(1).click();
  await waitFor(() => messages.at(-1).snapshot.construction?.selected === 1, 'second construction');
  const project = messages.at(-1).snapshot.construction.details;
  assert.equal(await screen.locator('.construction-detail .detail-pane-title').innerText(), project.name);
  await screen.locator('.legend-btn').filter({ hasText: /Toggle unavailable/ }).click();
  await waitFor(() => messages.at(-1).snapshot.construction?.ready_only, 'available projects');
  const beforeProject = messages.length;
  await rows.filter({ hasText: /Make crafting spot/i }).click();
  await waitFor(() => messages.length > beforeProject &&
    /Make crafting spot/i.test(messages.at(-1).snapshot.construction?.details?.name), 'select crafting spot');
  await screen.locator('.construction-site').filter({ hasText: /Build/ }).click();
  await screen.filter({ hasText: /Where to build/i }).waitFor();
  const directions = messages.at(-1).snapshot.construction.details.directions;
  assert(directions.length > 0);
  assert.equal(await screen.locator('.construction-site:enabled').count(), directions.length);
  await press('Escape');
  await press('Escape', 'move');
}
