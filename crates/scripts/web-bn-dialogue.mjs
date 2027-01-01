// Seed 42 puts the shelter resident northwest of the unemployed survivor.
// Speak both at arm's length and one step beyond trading distance.
import assert from 'node:assert/strict';
import { waitFor } from './web-browser.mjs';
import { checkBnTrade } from './web-bn-trade.mjs';

export async function checkBnDialogue(page, messages, watch) {
  const current = () => messages.at(-1).snapshot;
  const watching = () => watch.messages.at(-1).snapshot;
  const row = key => current().list.rows.find(item => item.shortcut === key);
  const modal = page.locator('#list-modal');
  const dialogue = modal.locator('.dialogue');
  const options = dialogue.locator('.dialogue-options');
  const shortcuts = dialogue.locator('.dialogue-quick');
  const speech = dialogue.locator('.dialogue-speech');
  const counter = dialogue.locator('.dialogue-page');
  const viewport = page.viewportSize();
  const start = current();
  const step = async (key, ready = () => true) => {
    const before = messages.length;
    if (typeof key === 'string') await page.keyboard.press(key);
    else await key();
    await waitFor(() => messages.length > before && ready(current()), 'dialogue ' + key);
    assert.equal(messages.at(-1).reply, 'done', String(key));
    return current();
  };
  const talk = async () => {
    const snap = await step('t');
    assert.equal(snap.list?.id, 'talk');
    assert(row('a').selected && row('a').enabled);
    assert.equal(snap.list.passage.history?.length ?? 0, 0);
    await dialogue.locator('.dialogue-speech').waitFor();
    return snap;
  };
  const leave = async () => {
    const before = current();
    const map = await step('Escape');
    assert.equal(map.mode, 'move');
    assert.deepEqual(map.hud.clock, before.hud.clock);
    assert.deepEqual(map.scene.player.at, before.scene.player.at);
    await modal.waitFor({ state: 'hidden' });
  };

  assert.equal((await step('C')).list.id, 'chat');
  const first = await talk();
  assert.equal(first.hud.clock.second, start.hud.clock.second + 1);
  assert(row('e').enabled);
  const letters = first.list.rows.map(item => item.shortcut);
  assert.equal(letters.join(''), 'abcdefg');
  const spectator = watch.page.locator('#list-modal .dialogue');
  await spectator.waitFor();
  assert.equal(watching().hud.seed ?? null, null);
  assert.equal(await spectator.locator('.list-row:disabled').count(), letters.length);
  assert.equal(await spectator.locator('.dialogue-exit, .dialogue-controls').count(), 0);
  assert.deepEqual(await shortcuts.allTextContents(),
    ['[L] Look at', '[S] Size up stats', '[Y] Yell', '[O] Check opinion']);
  assert.equal(await counter.textContent(), '< Page 1/1 >');
  assert.equal(await speech.textContent(), `${first.list.title}: "At least we've got shelter."`);
  assert.equal(await spectator.locator('.dialogue-quick:disabled').count(), 4);
  const seen = watch.messages.length;
  await watch.page.keyboard.press('Y');
  await watch.page.keyboard.press('b');
  await page.bringToFront();

  // Both ends of the list must be reachable without scrolling the speech
  // off the screen. Check the actual hit target, not just the DOM selection.
  for (const [width, height] of [[320, 568], [568, 300]]) {
    await page.setViewportSize({ width, height });
    for (const [key, letter] of [['ArrowUp', 'g'], ['ArrowDown', 'a']]) {
      const snap = await step(key);
      assert(row(letter).selected);
      assert.equal(snap.action, first.action);
      const selected = options.locator('.selected[data-row-id="' + row(letter).id + '"]');
      await selected.waitFor();
      const header = dialogue.locator('.dialogue-quick, .dialogue-page, .dialogue-exit');
      assert(await header.evaluateAll(buttons => buttons.length === 6 && buttons.every(button => {
        const r = button.getBoundingClientRect();
        return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight &&
          button.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
      })), 'obscured dialogue controls at ' + width + 'x' + height);
      assert(await selected.evaluate(button => {
        const inside = r => r.width > 0 && r.height > 0 && r.left >= -1 && r.top >= -1 &&
          r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1;
        const answers = button.parentElement.getBoundingClientRect();
        const history = button.closest('.dialogue').querySelector('.dialogue-history').getBoundingClientRect();
        const r = button.getBoundingClientRect();
        return inside(history) && inside(answers) && r.top >= answers.top - 1 && r.bottom <= answers.bottom + 1 &&
          button.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
      }), 'hidden response ' + letter + ' at ' + width + 'x' + height);
    }
  }
  await waitFor(() => watch.messages.length > seen && watching().list?.rows.some(r => r.selected && r.shortcut === 'a'),
    'spectator following the dialogue cursor');
  assert(watch.messages.slice(seen).every(frame => frame.type !== 'refused' && frame.snapshot.action === first.action));

  // These are read-only views of the same visit. Switching topics must
  // neither change the reply ids nor put an extra Okay in the transcript.
  await step('L');
  await speech.filter({ hasText: first.list.title + ', ' }).waitFor();
  assert.equal(row('a').cells[0], 'Okay');
  assert.equal(await speech.textContent(), current().list.passage.paragraphs.join('\n\n'));
  await step(() => shortcuts.filter({ hasText: '[S]' }).click());
  await speech.filter({ hasText: /^Str \d+ - \d+$/ }).waitFor();
  await step('O');
  await speech.filter({ hasText: /Trust: 0.*Fear: 0.*Value: 0.*Anger: 0/ }).waitFor();
  const back = await step('Escape');
  assert.equal(back.action, first.action);
  assert.deepEqual(back.hud.clock, first.hud.clock);
  assert.deepEqual(back.list.rows, first.list.rows);
  assert.equal(back.list.passage.history, undefined);
  const tip = await step('b');
  assert.equal(tip.list.passage.history[0].reply, 'Any tips?');
  assert.equal(tip.list.rows.length, 1);
  await step('a');
  const past = dialogue.locator('.dialogue-past');
  await past.filter({ hasText: 'You: Thanks!' }).waitFor();
  const history = dialogue.locator('.dialogue-history');
  assert(await history.evaluate(box => {
    const speech = box.querySelector('.dialogue-speech').getBoundingClientRect();
    const visible = box.scrollTop > 0 && speech.top < box.getBoundingClientRect().bottom;
    box.scrollTop = 0;
    return visible && box.scrollTop === 0;
  }), 'the latest line and previous replies must both be reachable');
  const conversation = current();
  await step('F2', snap => snap.language === 'ko');
  await past.filter({ hasText: '당신: 조언 좀 해 줄래?' }).waitFor();
  await options.filter({ hasText: '이제 뭘 해야 할까?' }).waitFor();
  assert.deepEqual(current().list.rows.map(r => r.id), conversation.list.rows.map(r => r.id));
  assert.equal(current().list.passage.history.length, 2);
  assert.equal(await counter.textContent(), '< 쪽 1/1 >');
  assert.deepEqual(await shortcuts.allTextContents(), ['[L] 살펴보기', '[S] 능력치 가늠', '[Y] 외치기', '[O] 속마음 확인']);
  await step(() => shortcuts.filter({ hasText: '[O]' }).click());
  await speech.filter({ hasText: /신뢰: 0.*두려움: 0.*평가: 0.*분노: 0/ }).waitFor();
  const okay = await step('a');
  assert.equal(okay.list.passage.history.length, 2);
  assert.equal(okay.action, conversation.action);
  await step('F2', snap => snap.language === 'en');
  await past.filter({ hasText: 'You: Any tips?' }).waitFor();
  assert.deepEqual(current().list.passage.history, conversation.list.passage.history);
  assert.deepEqual(current().hud.clock, first.hud.clock);
  await leave();
  await page.setViewportSize(viewport);

  assert.equal((await step('e')).list.id, 'examine');
  assert.equal((await step('7')).list.id, 'examine');
  const examined = await talk();
  assert.equal(examined.list.title, first.list.title);
  const tips = row('b').id;
  const editor = modal.locator('input.edit-input');
  await step('/', snap => snap.list?.edit);
  await editor.fill('tips');
  // Submit the whole filter in one command and keep the original letter.
  const filtering = messages.length;
  await step(() => editor.press('Enter'), snap => !snap.list?.edit && snap.list?.filter === 'tips' &&
    snap.list.rows.length === 1 && snap.list.rows[0].id === tips);
  assert.equal(messages.length, filtering + 1);
  await options.locator('.dialogue-key').filter({ hasText: /^b$/ }).waitFor();
  assert.equal(current().list.rows[0].shortcut, 'b');
  await step('/', snap => snap.list?.edit);
  await step(() => editor.press('Escape'), snap => !snap.list?.edit && snap.list?.rows.length === letters.length);
  assert.equal(current().action, examined.action);
  assert(row('a').selected);
  const clicked = await step(() => options.locator('[data-row-id="' + tips + '"]').click());
  assert.equal(clicked.list.passage.history[0].reply, 'Any tips?');
  assert.deepEqual(clicked.hud.clock, examined.hud.clock);
  await leave();

  await checkBnTrade(page, messages, watch);

  const south = await step('2');
  assert.deepEqual(south.scene.player.at, { ...start.scene.player.at, y: start.scene.player.at.y + 1 });
  await step('C');
  const distant = await talk();
  assert.equal(distant.list.title, first.list.title);
  assert.equal(row('e').enabled, false);
  await step('e');
  assert(row('e').selected);
  await options.locator('.selected.locked .dialogue-detail').filter({ hasText: 'move closer' }).waitFor();
  assert.equal(current().action, distant.action);
  const locked = messages.length;
  await page.keyboard.press('Enter');
  const reply = await step('a');
  assert.equal(messages.length, locked + 1, 'Enter attempted a locked trade');
  assert.equal(reply.list.passage.history[0].reply, 'What should we do now?');
  assert.deepEqual(reply.hud.clock, distant.hud.clock);
  await speech.filter({ hasText: reply.list.title + ': "' }).waitFor();
  const yell = await step('Y');
  await speech.filter({ hasText: /^You yell\.$/ }).waitFor();
  assert.equal(yell.action, reply.action + 1);
  assert.equal(yell.hud.clock.second, reply.hud.clock.second + 1);
  await step(() => options.locator('.list-row').filter({ hasText: 'Okay' }).click());
  assert.deepEqual(current().list.rows, reply.list.rows);
  assert.deepEqual(current().hud.clock, yell.hud.clock);
  await leave();
}
