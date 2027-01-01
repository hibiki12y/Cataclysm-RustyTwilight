// Exercise both HTTP entry points in a real browser. No user data or fixed
// port is needed. Records from the first process must work in a second one.
import assert from 'node:assert/strict';
import {
  cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmdirSync, rmSync, statSync, symlinkSync,
  utimesSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { restoreRepeats, SceneReconstructor } from '../crt/web/protocol.js';
import { received, waitFor, withBrowsers, withServer } from './web-browser.mjs';
import { checkBnHelp, checkBnInput, checkBnTarget } from './web-bn-input.mjs';
import { checkShelterExamine } from './web-bn-shelter.mjs';
import { checkBnWait, checkImportedWait } from './web-bn-wait.mjs';
import { checkBnTravel } from './web-bn-travel.mjs';
import { checkBnWalking } from './web-bn-walking.mjs';
import { checkBnPickupRules } from './web-bn-pickup-rules.mjs';
import { checkBnDialogue } from './web-bn-dialogue.mjs';

// This shelter has a curtained window east and a neutral resident northwest.
const curtainSeed = '181';
const manual = 'character.json';
const automatic = 'autosave.json';
const load = path => JSON.parse(readFileSync(path, 'utf8')).game;
const noPresets = /캠페인[\s·]*표준|호드\s*[&+·/]?\s*NPC|(?:황혼|녹슨) 계곡|(?:Dusk|Twilight) Valley|Campaign.*Hordes/i;

async function visit(context, url) {
  const page = await context.newPage();
  const errors = [];
  const messages = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('websocket', socket => socket.on('framereceived', ({ payload }) => {
    if (typeof payload !== 'string') return;
    const message = received(page, payload);
    if (!message.snapshot) return;
    restoreRepeats(message.snapshot, messages.at(-1)?.snapshot);
    messages.push(message);
  }));
  await page.goto(url, { waitUntil: 'domcontentloaded' });
  const ready = async (name, role = 'player') => {
    await waitFor(() => messages.some(m => m.type === 'welcome' && m.role === role), 'welcome for ' + name);
    // Playwright's Firefox WebSocket trace exposes raw UTF-8 bytes as
    // Latin-1. Check the actual rendered name in every browser.
    await page.locator('#btn-character').filter({ hasText: name }).waitFor();
    await page.waitForFunction(() => document.querySelector('#status-banner')?.hidden &&
      document.querySelector('#map-canvas')?.width > 0);
    assert.doesNotMatch(await page.locator('body').innerText(), noPresets);
    assert.deepEqual(errors, []);
    return messages.at(-1).snapshot;
  };
  const turn = async () => {
    const before = messages.at(-1).snapshot.action;
    await page.keyboard.press('.');
    await waitFor(() => messages.at(-1).snapshot.action > before, 'a committed turn');
  };
  const quit = async () => {
    await page.locator('#hint-menu').click();
    await page.locator('#menu-modal .bn-pause-key').filter({ hasText: /^q$/ }).click();
    const game = messages.at(-1).snapshot;
    if (game.overmap_mini?.kind === 'scenario' && !game.hud?.finished) {
      await page.locator('#question-modal').waitFor();
      await page.keyboard.press('Y');
    }
    assert.deepEqual(errors, []);
  };
  return { page, ready, turn, quit, messages, errors };
}

async function opening(page, language) {
  await page.locator('html[lang=' + language + '] [data-creation=custom]').waitFor();
  assert.deepEqual(await page.locator('[data-creation]').evaluateAll(nodes => nodes.map(n => n.dataset.creation)),
    ['custom', 'preset', 'random', 'default', 'instant']);
  assert.doesNotMatch(await page.locator('body').innerText(), noPresets);
}

// In the lobby the world comes before its survivor. Take it as it is.
async function passWorld(page) {
  if (await page.locator('#world-maker').count()) await page.locator('#wd-next').click();
}

// A highlighted choice and the element that reacts to Enter must agree,
// even if the last focused button was the language toggle.
async function checkMenuFocus(page, lang) {
  await page.locator('#lang-toggle').focus();
  await page.keyboard.press('ArrowDown');
  await page.locator('[data-creation=preset].is-selected:focus').waitFor();
  await page.keyboard.press('Enter');
  await passWorld(page);
  await page.locator('#character-creator[data-step=preset][open]').waitFor();
  assert.equal(await page.locator('html').getAttribute('lang'), lang);
  await page.keyboard.press('Escape');
  await page.locator('[data-creation=preset]:focus').waitFor();
  await page.keyboard.press('ArrowUp');
  await page.locator('[data-creation=custom].is-selected:focus').waitFor();
}

// BN asks on every way out of creation, also when nothing was changed. The
// survivor must stay until the player explicitly leaves. Check the actual stat
// and preview after declining each exit.
async function checkDiscardDraft(page, lang) {
  const creator = page.locator('#character-creator');
  const strength = page.locator('[data-id=strength] .cg-value');
  const no = page.locator('#cg-discard-no:focus');
  const viewport = page.viewportSize();
  // The first step of the lobby leads back to the world instead of the menu.
  const leave = await page.locator('#world-maker').count() ? '#cg-close' : '#cg-back';
  await page.keyboard.press('u');
  await passWorld(page);
  await page.locator('#cg-tab-points[aria-current]').waitFor();
  await page.keyboard.press('Escape');
  await no.waitFor();
  assert.equal(await page.locator('#cg-discard-title').innerText(),
    lang === 'ko' ? '메인 메뉴로 돌아갑니까?' : 'Return to main menu?');
  await page.keyboard.press('N');
  assert(await creator.isVisible());
  await page.locator(leave).click();
  await no.waitFor();
  await page.keyboard.press('Y');
  await creator.waitFor({ state: 'hidden' });
  await page.keyboard.press('u');
  await passWorld(page);
  await page.locator('#cg-tab-points[aria-current]').waitFor();
  for (const key of ['4', '+', '3', '4', '8']) await page.keyboard.press(key);
  await page.locator('#cg-next:enabled').click();
  await page.locator('.cg-feedback').filter({ hasText: /unspent points|사용하지 않은 포인트/ }).waitFor();
  await page.keyboard.press('Escape');
  assert(!await page.locator('.cg-feedback:visible').count());
  await page.keyboard.press('4');
  await page.setViewportSize(lang === 'ko' ? { width: 320, height: 568 } : { width: 568, height: 300 });
  for (const cancel of ['N', 'Enter', 'Escape']) {
    await page.keyboard.press('Escape');
    assert(await no.isVisible(), 'Keep editing must be the default on Escape');
    assert.match(await no.innerText(), lang === 'ko' ? /아니요/ : /No/);
    await page.keyboard.press('1');
    await page.keyboard.press(cancel);
    await page.locator('#cg-tab-stats:focus').waitFor();
    assert.equal(await strength.innerText(), '9');
    assert.deepEqual(await page.locator('.cg-balance span:last-child').allTextContents(), ['5', '5', '7']);
  }
  await page.locator('#cg-close').click();
  await no.click();
  assert.equal(await strength.innerText(), '9');
  await page.keyboard.press('1');
  await page.locator(leave).click();
  await no.waitFor();
  await page.keyboard.press('y');
  assert(await no.isVisible(), 'Discard requires an explicit uppercase Y');
  await page.keyboard.press('Y');
  await creator.waitFor({ state: 'hidden' });
  await page.setViewportSize(viewport);
  await page.keyboard.press('u');
  await passWorld(page);
  await page.locator('#cg-tab-stats').click();
  assert.equal(await strength.innerText(), '8');
  await page.keyboard.press('+');
  await page.keyboard.press('-');
  await page.keyboard.press('Escape');
  await no.waitFor();
  await page.keyboard.press('Y');
  await creator.waitFor({ state: 'hidden' });
}

async function translateFocused(page, selector, lang) {
  await page.locator(selector + ':enabled').focus();
  await page.keyboard.press('F2');
  await page.locator('html[lang=' + lang + '] ' + selector + ':focus').waitFor();
}

// Check what will really be submitted after changing languages. A partially
// typed number must neither become an automatic value nor start a new game.
async function checkDraftFocus(page) {
  await page.keyboard.press('u');
  await passWorld(page);
  await page.locator('#cg-tab-scenario').click();
  await page.locator('#cg-filter').fill('infected');
  await page.keyboard.press('Enter');
  await page.locator('[data-id=infected].is-picked .cg-pick:focus').waitFor();
  await page.locator('#cg-tab-stats').click();
  const plus = '[data-id=dexterity] [data-action=plus]';
  await page.locator(plus).focus();
  await page.keyboard.press('F2');
  await page.locator('html[lang=ko] ' + plus + ':focus').waitFor();
  await page.keyboard.press('+');
  assert.equal(await page.locator('[data-id=dexterity] .cg-value').innerText(), '9');
  assert.equal(await page.locator('[data-id=strength] .cg-value').innerText(), '8');
  await page.locator('#cg-tab-overview').click();
  await page.locator('#cg-age').fill('2e');
  await page.keyboard.press('F2');
  await page.locator('html[lang=en] #cg-age:focus').waitFor();
  assert.equal(await page.inputValue('#cg-age'), '2e');
  assert(await page.isDisabled('#cg-next'));
  assert(await page.isDisabled('#cg-save-preset'));
  // Changing gender discards the previous preview. The trait catalog must
  // still work, and the preview's defaults must never overwrite raw edits.
  await page.locator('#cg-name').fill('');
  await page.locator('#cg-height').fill('14');
  await page.locator('#cg-seed').fill('7x');
  await page.locator('#cg-female').click();
  await page.locator('#cg-tab-traits').click();
  await page.locator('#cg-filter').fill('MYOPIC');
  // The preview rebuilds the focused row while the question is open.
  // Cancelling must return keyboard control to the replacement row.
  const updated = page.locator('.cg-page').filter({ hasText: /\d+ \/ \d+/ });
  await updated.waitFor();
  let pending;
  await page.route('**/api/creation/preview?*', route => { pending = route; }, { times: 1 });
  await page.locator('[data-id=MYOPIC] .cg-pick').focus();
  await page.keyboard.press('Enter');
  await waitFor(() => pending, 'delayed trait preview');
  await page.keyboard.press('Escape');
  await page.locator('#cg-discard-no:focus').waitFor();
  await pending.continue();
  await updated.waitFor();
  await page.keyboard.press('Escape');
  await page.locator('[data-id=MYOPIC] .cg-pick:focus').waitFor();
  await page.locator('#cg-tab-overview').click();
  await updated.waitFor();
  await page.keyboard.press('Enter');
  for (const [id, expected] of [['name', ''], ['age', '2e'], ['height', '14'], ['seed', '7x']]) {
    assert.equal(await page.inputValue('#cg-' + id), expected);
  }
  assert(await page.isDisabled('#cg-next'));
  assert(await page.isDisabled('#cg-save-preset'));
  await page.locator('#cg-name').fill('Robin');
  await page.locator('#cg-seed').fill('42');
  await page.locator('#cg-height').fill('175');
  await page.locator('#cg-age').fill('');
  await page.locator('#cg-next:enabled').waitFor();
  // Paste through the browser. A native maxlength can silently turn these
  // into a different survivor or a different, playable world.
  for (const [field, invalid, valid] of [
    ['#cg-name', '🌱'.repeat(33), 'Robin'],
    ['#cg-seed', '100000000000000000000', ' 18446744073709551615 '],
  ]) {
    const input = page.locator(field);
    await input.selectText();
    await page.keyboard.insertText(invalid);
    assert.equal(await input.inputValue(), invalid);
    assert.equal(await input.getAttribute('aria-invalid'), 'true');
    assert(await page.isDisabled('#cg-next'));
    assert(await page.isDisabled('#cg-save-preset'));
    await input.selectText();
    await page.keyboard.insertText(valid);
    await page.locator('#cg-next:enabled').waitFor();
    assert.equal(await input.getAttribute('aria-invalid'), 'false');
  }
  // F2 must keep Enter on the pending control instead of the launch tab.
  await translateFocused(page, '#cg-roll-name', 'ko');
  assert.equal(await page.inputValue('#cg-seed'), '18446744073709551615');
  await translateFocused(page, '#cg-roll-seed', 'en');
  await translateFocused(page, '#cg-save-preset', 'ko');
  await page.keyboard.press('Enter');
  await page.locator('.cg-feedback').filter({ hasText: /프리셋을 저장/ }).waitFor();
  await translateFocused(page, '#cg-next', 'en');
  await page.locator('#cg-close').click();
  await page.locator('#cg-discard-yes').click();
}

async function signIn(page, register) {
  if (register) await page.locator('#tab-register').click();
  else if (!await page.locator('#input-username').isVisible()) await page.locator('[data-menu=account]').click();
  await page.locator('#input-username').fill('playertest');
  await page.locator('#input-password').fill('only-for-the-test');
  if (!register) return page.locator('#btn-auth-submit').click();
  // Send a second Enter while the registration request is still in flight.
  // A held key must not submit the credentials twice.
  const requests = [];
  const count = request => {
    if (request.url().endsWith('/api/lobby/register')) requests.push(request);
  };
  page.on('request', count);
  await page.locator('#input-password').evaluate(field => {
    for (let i = 0; i < 2; ++i) field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  });
  await page.locator('#cg-next:enabled').waitFor();
  page.off('request', count);
  assert.equal(requests.length, 1);
}

async function sheet(page, text) {
  await page.locator('#btn-character').click();
  const current = page.locator('.char-sheet');
  await current.waitFor();
  for (const label of text) assert.match(await current.innerText(), label);
  await page.keyboard.press('Escape');
  await page.locator('#screen-modal').waitFor({ state: 'hidden' });
}

async function submitWithPoints(page) {
  await page.locator('#cg-next:enabled').click();
  await page.locator('.cg-feedback').filter({ hasText: /사용하지 않은 포인트/ }).waitFor();
  await page.locator('#cg-next').click();
}

// A restored trait alone is insufficient. Its chosen school must survive the
// new preview instead of falling back to the first martial art in the list.
async function checkJudo(page) {
  await page.locator('#cg-next:enabled').waitFor();
  assert.equal(await page.inputValue('#cg-style-0'), 'style_judo');
}

function checkSavedTraining(character) {
  assert.deepEqual([...character.traits].sort(), ['MARTIAL_ARTS', 'MYOPIC']);
  assert.deepEqual(character.styles, { MARTIAL_ARTS: 'style_judo' });
}

async function lobby(browser, dir) {
  const args = ['--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', 'ko'];
  const saves = join(dir, 'saves', 'playertest');
  const files = () => readdirSync(saves).filter(id => /^[0-9a-f]{16}$/.test(id));
  let first;
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, turn, quit, messages } = await visit(context, origin);
    await opening(page, 'ko');
    await checkMenuFocus(page, 'ko');
    await checkDiscardDraft(page, 'ko');
    await page.keyboard.press('u');
    await passWorld(page);
    await page.locator('#cg-tab-points[aria-current]').waitFor();
    assert.equal(await page.locator('.cg-tab').count(), 8);
    for (const key of ['2', 'ArrowDown', 'Enter', 'ArrowRight', '4', '+']) await page.keyboard.press(key);
    assert.equal(await page.locator('[data-id=strength] .cg-value').innerText(), '9');
    await page.keyboard.press('1');
    await page.locator('#cg-tab-points[aria-current]').waitFor();
    await page.keyboard.press('2');
    await page.keyboard.press('/');
    await page.fill('#cg-filter', '검색어');
    await page.keyboard.press('Escape');
    assert.equal(await page.inputValue('#cg-filter'), '');
    await page.keyboard.press('Escape');
    await page.keyboard.press('3');
    await page.locator('#cg-tab-profession[aria-current]').waitFor();
    await page.keyboard.press('2');
    await page.keyboard.press('s');
    assert.match(await page.locator('#cg-sort').innerText(), /이름순/);
    await page.locator('#cg-sort').click();
    assert.match(await page.locator('#cg-sort').innerText(), /포인트순/);
    await page.locator('[data-id=medieval] .cg-pick').click();
    assert.equal(await page.locator('#cg-tab-bionics').count(), 0);
    assert.equal(await page.locator('.cg-tab').count(), 7);
    await page.locator('[data-id=infected] .cg-pick').click();
    assert.match(await page.locator('.cg-right').innerText(), /감염/);
    assert.equal(await page.locator('#cg-tab-bionics').count(), 1);
    const before = await page.inputValue('#cg-location');
    await page.locator('#cg-roll-location').click();
    assert.notEqual(await page.inputValue('#cg-location'), before);
    await page.selectOption('#cg-location', 'sloc_school');
    await page.keyboard.press('F2');
    await page.locator('html[lang=en] #cg-tab-scenario[aria-current]').waitFor();
    assert.equal(await page.inputValue('#cg-location'), 'sloc_school');
    await page.keyboard.press('F2');
    await page.locator('html[lang=ko] #cg-tab-scenario[aria-current]').waitFor();
    await page.locator('[data-id=evacuee] .cg-pick').click();
    assert.equal(await page.inputValue('#cg-location'), 'sloc_shelter');
    await page.locator('#cg-tab-stats').click();
    const strength = page.locator('[data-id=strength]');
    for (let i = 0; i < 7; i++) await strength.locator('[data-action=plus]').click();
    await page.locator('.cg-feedback.cg-bad').waitFor();
    await page.locator('#cg-tab-overview').click();
    assert(await page.isDisabled('#cg-next'));
    assert(await page.isDisabled('#cg-save-preset'));
    await page.locator('#cg-tab-stats').click();
    for (let i = 0; i < 5; i++) await strength.locator('[data-action=minus]').click();
    await page.locator('#cg-tab-traits').click();
    await page.locator('#cg-filter').fill('근시');
    await page.locator('[data-id=MYOPIC] .cg-pick').click();
    await page.locator('#cg-filter').fill('무술 수련');
    await page.locator('[data-id=MARTIAL_ARTS] .cg-pick').click();
    assert.notEqual(await page.inputValue('#cg-style-0'), 'style_judo');
    await page.selectOption('#cg-style-0', 'style_judo');
    await page.locator('#cg-details .cg-copy').filter({ hasText: /유도는 잡기와 던지기/ }).waitFor();
    const techniques = page.locator('#cg-details .cg-detail').filter({ hasText: '무술 기술' });
    assert.deepEqual((await techniques.locator('span').last().innerText()).split(' · ').sort(),
      ['업어치기', '받아던지기', '무장 해제 던지기', '잡기 풀기', '던지기'].sort());
    await page.locator('#cg-tab-bionics').click();
    await page.locator('[data-id=bio_power_storage] .cg-pick').click();
    await page.locator('#cg-details .cg-detail').filter({ hasText: '100 kJ / 100 kJ' }).waitFor();
    await page.locator('#cg-tab-skills').click();
    await page.locator('[data-id=survival] [data-action=plus]').click();
    await page.locator('#cg-tab-overview').click();
    await page.locator('#cg-seed').fill(curtainSeed);
    await page.locator('#cg-name').fill('서윤');
    await page.locator('#cg-female').click();
    await page.locator('#cg-age').fill('26');
    await page.locator('#cg-height').fill('');
    await page.keyboard.press('F2');
    await page.locator('html[lang=en] #cg-height').waitFor();
    assert.equal(await page.inputValue('#cg-height'), '');
    assert(await page.isDisabled('#cg-next'));
    await page.keyboard.press('F2');
    await page.locator('html[lang=ko] #cg-height').waitFor();
    await page.locator('#cg-height').fill('201');
    assert(await page.isDisabled('#cg-next'));
    await page.locator('#cg-height').fill('168');
    await page.locator('#cg-save-preset:enabled').click();
    await page.locator('#cg-name').fill('예비');
    await page.locator('#cg-save-preset:enabled').click();
    await page.locator('#cg-close').click();
    await page.locator('#cg-discard-yes').click();
    await page.locator('[data-creation=preset]').click();
    await passWorld(page);
    const presets = '#character-creator[data-step=preset] .cg-row';
    const remove = presets + ':first-child .cg-link';
    await translateFocused(page, remove, 'en');
    await translateFocused(page, remove, 'ko');
    // Moving to another preset cancels deletion. Enter must load the
    // highlighted survivor even after translating and wrapping the list.
    await page.keyboard.press('Enter');
    assert.match(await page.locator(remove).innerText(), /삭제 확인/);
    await page.keyboard.press('ArrowDown');
    const second = presets + ':last-child .cg-pick';
    await page.locator(second + ':focus').filter({ hasText: '서윤' }).waitFor();
    assert.equal(await page.locator(remove).innerText(), '삭제');
    await page.keyboard.press('j');
    await page.locator(presets + ':first-child .cg-pick:focus').filter({ hasText: '예비' }).waitFor();
    await page.keyboard.press('k');
    await page.locator(second + ':focus').waitFor();
    await translateFocused(page, second, 'en');
    await translateFocused(page, second, 'ko');
    await page.keyboard.press('Enter');
    await page.locator('#cg-name').waitFor();
    assert.equal(await page.inputValue('#cg-name'), '서윤');
    await checkJudo(page);
    await page.locator('#cg-seed').fill(curtainSeed);
    await submitWithPoints(page);
    await page.locator('#input-username:focus').waitFor();
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await checkJudo(page);
    assert.equal(await page.inputValue('#cg-name'), '서윤');
    assert.equal(await page.inputValue('#cg-seed'), curtainSeed);
    await submitWithPoints(page);
    await signIn(page, true);
    await checkJudo(page);
    assert.equal(await page.inputValue('#cg-name'), '서윤');
    assert.equal(await page.inputValue('#cg-age'), '26');
    assert.equal(await page.inputValue('#cg-height'), '168');
    assert.equal(await page.inputValue('#cg-seed'), curtainSeed);
    // The cookie belongs to another account after a sign-in in a second tab.
    // Neither player should get a checkpoint until this draft is confirmed.
    const other = await context.request.post(origin + '/api/lobby/register', {
      headers: { Origin: origin }, data: { username: 'othertest', password: 'second-test-account' },
    });
    assert.equal(other.status(), 200);
    await submitWithPoints(page);
    await page.locator('#auth-error').filter({ hasText: /계정이 바뀌었습니다/ }).waitFor();
    // Let a real status refresh observe the second account. Its owner
    // must neither see the first player's draft nor lose the sign-in form.
    await page.locator('#user-pill').filter({ hasText: '@othertest' }).waitFor();
    await page.waitForResponse(response => response.url() === origin + '/api/lobby/status' && response.ok());
    await page.locator('#input-username').waitFor();
    assert(await page.isHidden('#btn-return-draft'));
    assert.equal(await page.locator('#cg-name').count(), 0);
    assert.equal(await page.locator('#character-creator[open]').count(), 0);
    assert(!existsSync(saves) || files().length === 0);
    const otherSaves = join(dir, 'saves', 'othertest');
    assert(!existsSync(otherSaves) || readdirSync(otherSaves).length === 0);
    await signIn(page, false);
    await checkJudo(page);
    assert.equal(await page.inputValue('#cg-name'), '서윤');
    assert.equal(await page.inputValue('#cg-seed'), curtainSeed);
    await submitWithPoints(page);
    const initial = await ready('서윤');
    const firstPlay = page.url();
    assert.equal(initial.hud.seed, Number(curtainSeed));
    assert.match(await page.locator('body').innerText(), /대피소/);
    await checkShelterExamine(page, messages, waitFor);
    await page.setViewportSize({ width: 390, height: 844 });
    await sheet(page, [/서윤/, /근시/, /무술 수련/, /생존/, /168 cm/, /전력 저장소/]);
    await turn();
    await quit();
    await page.waitForURL(origin + '/#load');
    await page.locator('#saved-characters button:enabled').waitFor();
    assert.equal(files().length, 1);
    first = files()[0];
    assert.equal(firstPlay, origin + '/play?room=playertest&role=player&save_id=' + first);
    const path = join(saves, first, manual);
    const bytes = readFileSync(path);
    const saved = load(path);
    assert.equal(saved.actions, '.');
    assert.equal(saved.character.stats.strength, 10);
    assert.equal(saved.character.skills.survival, 2);
    checkSavedTraining(saved.character);
    assert.equal(saved.character.female, true);
    assert.equal(saved.character.height_cm, 168);
    assert.deepEqual(saved.character.bionics, ['bio_power_storage']);
    messages.length = 0;
    await page.locator('[data-menu=play]').click();
    await page.locator('[data-creation=preset]').click();
    await passWorld(page);
    await page.locator('.cg-pick').filter({ hasText: '서윤' }).click();
    await checkJudo(page);
    await page.locator('#cg-close').click();
    await page.locator('#cg-discard-yes').click();
    await page.locator('[data-creation=random]').click();
    await passWorld(page);
    await page.locator('#cg-next:enabled').waitFor();
    assert.equal(await page.inputValue('#cg-name') === '', false);
    await page.locator('#cg-close').click();
    await page.locator('#cg-discard-yes').click();
    await page.locator('[data-creation=custom]').click();
    await passWorld(page);
    await page.locator('#cg-tab-overview').click();
    await page.locator('#cg-name').fill('서윤');
    await page.locator('#cg-seed').fill('43');
    await submitWithPoints(page);
    await ready('서윤');
    // Reopening the first survivor's private link must not attach a tab to
    // the namesake's room, even when the account cookie is unchanged.
    const delayed = await visit(context, firstPlay);
    await delayed.page.locator('.session-ended [role=alert]').waitFor();
    assert.deepEqual(delayed.messages, []);
    assert.deepEqual(delayed.errors, []);
    await delayed.page.close();
    assert.equal(new URL(page.url()).searchParams.get('save_id'), files().find(id => id !== first));
    await quit();
    await page.waitForURL(origin + '/#load');
    await page.locator('#saved-characters button:enabled').nth(1).waitFor();
    await stop();
    assert.equal(files().length, 2);
    assert(bytes.equals(readFileSync(path)), 'creating a namesake modified the first save');
    assert.equal(load(join(saves, files().find(f => f !== first), automatic)).seed, 43);
  });
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, turn, quit } = await visit(context, origin);
    await opening(page, 'ko');
    await signIn(page, false);
    // Login renders the saved rows before the account refresh has finished.
    // Wait for that refresh, then open Load without toggling an open menu shut.
    await page.waitForFunction(() => !document.querySelector('#btn-auth-submit').disabled &&
      document.querySelectorAll('#saved-characters button').length === 2);
    await page.keyboard.press('l');
    await page.locator('#resume-card').waitFor();
    const ids = await page.evaluate(async () => (await (await fetch('/api/lobby/status')).json()).saves.map(s => s.save_id));
    assert(ids.includes(first));
    // A namesake must retain keyboard focus across F2, even off the first row.
    const saved = id => '#saved-characters button[data-save-id="' + id + '"]';
    await translateFocused(page, saved(ids[1]), 'en');
    await translateFocused(page, saved(first), 'ko');
    await page.keyboard.press('Enter');
    const snapshot = await ready('서윤');
    assert.equal(new URL(page.url()).searchParams.get('save_id'), first);
    // The action sequence belongs to a connection. World time and the
    // replay commands must carry across the process restart.
    assert.equal(snapshot.hud.clock.second, 1);
    assert.equal(snapshot.hud.seed, Number(curtainSeed));
    await sheet(page, [/서윤/, /근시/, /무술 수련/, /생존/, /168 cm/, /전력 저장소/]);
    await turn();
    await quit();
    await page.waitForURL(origin + '/#load');
    await stop();
    const resumed = load(join(saves, first, automatic));
    assert.equal(resumed.actions, '..');
    checkSavedTraining(resumed.character);
  });
}

// A profession can leave only one level of room for the usual two-level
// purchase, or start at the cap without buying any training.
async function checkProfessionSkillCaps(page) {
  await page.keyboard.press('u');
  await page.locator('[data-id=free] .cg-pick').click();
  await page.locator('#cg-tab-profession').click();
  await page.locator('[data-id=blackbelt] .cg-pick').click();
  await page.locator('#cg-tab-skills').click();
  const unarmed = page.locator('[data-id=unarmed]');
  await unarmed.locator('.cg-pick').click();
  assert.equal(await unarmed.locator('.cg-value').innerText(), '9');
  assert.match(await page.locator('#cg-details').innerText(), /\+1 level · 1 pt/);
  await unarmed.locator('[data-action=plus]').click();
  assert.equal(await unarmed.locator('.cg-value').innerText(), '10');
  assert(await unarmed.locator('[data-action=plus]').isDisabled());
  await page.locator('#cg-tab-overview').click();
  await page.locator('#cg-next:enabled').waitFor();
  assert.match(await page.locator('#cg-details').innerText(), /Unarmed Combat 10\b/);

  await page.locator('#cg-tab-profession').click();
  await page.locator('[data-id=worlds_greatest] .cg-pick').click();
  await page.locator('#cg-tab-skills').click();
  const swimming = page.locator('[data-id=swimming]');
  await swimming.locator('.cg-pick').click();
  assert.equal(await swimming.locator('.cg-value').innerText(), '10');
  assert(await swimming.locator('[data-action=plus]').isDisabled());
  assert(await swimming.locator('[data-action=minus]').isDisabled());
  await page.locator('#cg-tab-overview').click();
  await page.locator('#cg-next:enabled').waitFor();
  assert.match(await page.locator('#cg-details').innerText(), /Athletics 10\b/);
  await page.locator('#cg-close').click();
  await page.locator('#cg-discard-yes').click();
}

async function confirmRoll(page) {
  await page.locator('#cg-next:enabled').click();
  const confirm = page.locator('#cg-next').filter({ hasText: 'Start anyway' });
  if (await confirm.isVisible()) await confirm.click();
}

// A guest's roll survives registration. Only the player's confirmation in
// the overview may create a save under the newly signed-in account.
async function guestRoll(browser, dir) {
  const args = ['--lobby', '127.0.0.1:0', '--lobby-dir', dir, '--lang', 'en'];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const { page, ready, quit } = await visit(context, origin);
    await opening(page, 'en');
    await page.evaluate(() => { Math.random = () => 0.42; });
    const starts = [];
    let preview;
    page.on('request', request => {
      if (request.url().startsWith(origin + '/api/creation/preview?')) preview = request.postDataJSON();
      if (request.url() === origin + '/api/lobby/play') starts.push(request.postDataJSON());
    });
    await page.keyboard.press('o');
    await page.locator('#input-username:focus').waitFor();
    const roll = preview;
    assert.equal(roll.character.scenario, 'alone');
    assert.equal(roll.character.name, null);
    await signIn(page, true);
    assert.equal(await page.inputValue('#cg-seed'), roll.seed);
    assert((await page.inputValue('#cg-name')).trim());
    assert.equal(preview.character.profession, roll.character.profession);
    assert.deepEqual(starts, []);
    await page.fill('#cg-name', 'Morgan');
    await confirmRoll(page);
    await ready('Morgan');
    assert.equal(starts.length, 1);
    assert.equal(starts[0].expected_user, 'playertest');
    assert.equal(starts[0].draft.character.scenario, roll.character.scenario);
    assert.equal(starts[0].draft.seed, roll.seed);
    const id = new URL(page.url()).searchParams.get('save_id');
    assert.equal(load(join(dir, 'saves', 'playertest', id, automatic)).character.name, 'Morgan');
    await quit();
    await page.waitForURL(origin + '/#load');
  });
}

// Check the first playable frame as well as the submitted draft. A shelter
// drawn on top of a campaign map used to pass the draft check alone.
async function checkShelter(page, messages, initial) {
  assert.equal(initial.hud.place.label, 'evac shelter');
  assert.equal(initial.hud.place.zone, 'bn/start');
  assert.equal(initial.hud.place.z, 0);
  assert.equal(initial.overmap_mini.kind, 'scenario');
  assert(!initial.guide);
  await checkBnInput(page, messages);
  await checkBnHelp(page, messages);
  const press = async (key, mode) => {
    const before = messages.length;
    await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'shelter key ' + key);
    const { snapshot } = messages.at(-1);
    assert.equal(snapshot.mode, mode);
    assert.equal(snapshot.action, initial.action);
    assert.deepEqual(snapshot.hud.place, initial.hud.place);
    assert.doesNotMatch(await page.locator('body').innerText(), noPresets);
  };
  for (const [key, mode] of [
    ['m', 'overmap'], ['M', 'community'], ['C', 'panel'],
    ['p', 'powers'], ['[', 'powers'], ['R', 'carried'], ['s', 'panel'],
  ]) {
    await press(key, mode);
    const modal = page.locator('#screen-modal');
    if (key === 'M') {
      await modal.filter({ hasText: 'MISSIONS' }).waitFor();
      assert.match(await modal.innerText(), /You have no active missions!/);
      await press('ArrowRight', 'community');
      await modal.filter({ hasText: "You haven't completed any missions!" }).waitFor();
      await press('ArrowLeft', 'community');
      await modal.filter({ hasText: 'You have no active missions!' }).waitFor();
    } else if (key === 'C') {
      const list = () => messages.at(-1).snapshot.list;
      assert.equal(list().id, 'chat');
      const dialog = page.locator('#list-modal .examine-dialog');
      await dialog.filter({ hasText: 'Yell a sentence' }).waitFor();
      const labels = await dialog.locator('.list-cell-first').allTextContents();
      for (const label of ['Yell', 'Yell a sentence', 'Monologue', 'Emote']) assert(labels.includes(label));
      assert(!(await modal.isVisible()));
      await press('E', 'panel');
      assert.equal(list().id, 'chat');
      assert.equal(list().rows.length, 22);
      assert.equal(list().rows[0].cells[0], 'Clear');
      await press('Escape', 'panel');
      assert.equal(list().rows.find(row => row.selected)?.shortcut, 'E');
      await press('b', 'panel');
      assert.equal(list().edit.char_limit, 128);
      const input = dialog.locator('input.edit-input');
      await input.waitFor();
      const originalSize = page.viewportSize();
      await page.setViewportSize({ width: 320, height: 568 });
      assert(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
      assert((await input.boundingBox()).width >= 80);
      const blank = messages.length;
      const text = '한'.repeat(127) + '😀';
      await input.fill(text);
      assert.equal(await input.inputValue(), text);
      assert.equal(await dialog.locator('.edit-count').textContent(), '128/128');
      assert.equal(await input.getAttribute('aria-invalid'), 'false');
      await input.dispatchEvent('compositionstart');
      assert(await dialog.locator('.btn-accent').isDisabled());
      await input.press('Enter');
      await input.dispatchEvent('compositionend');
      assert(await dialog.locator('.btn-accent').isEnabled());
      await input.fill(text + '글');
      assert.equal(await dialog.locator('.edit-count').textContent(), '129/128');
      assert.equal(await input.getAttribute('aria-invalid'), 'true');
      assert(await dialog.locator('.btn-accent').isDisabled());
      await input.press('Enter');
      await press('Escape', 'panel');
      assert.equal(messages.length, blank + 1);
      assert.equal(list().id, 'chat');
      assert(!list().edit);
      await page.setViewportSize(originalSize);
    } else if (key === 's') {
      const { snapshot } = messages.at(-1);
      assert.equal(snapshot.list?.id, 'smash');
      assert(snapshot.map);
      await page.locator('#cursor-banner').filter({ hasText: 'Smash where?' }).waitFor();
    }
    await press('Escape', 'move');
  }
  await checkShelterInteractions(page, messages);
  await checkBnWait(page, messages);
  await checkBnPickupRules(page, messages);
  await checkBnTravel(page, messages);
}

// Seed 214 puts an empty floor beside the east window. The curtains
// and southwest resident give e more than one candidate.
async function checkShelterInteractions(page, messages) {
  const current = () => messages.at(-1).snapshot;
  const start = current();
  const { x, y } = start.scene.player.at;
  const step = async (key, mode, paid = false) => {
    const before = messages.length;
    const action = current().action;
    if (typeof key === 'function') await key();
    else await page.keyboard.press(key);
    await waitFor(() => messages.length > before, 'shelter interaction ' + key);
    assert.notEqual(messages.at(-1).reply, 'refused', String(key));
    assert.equal(current().mode, mode, String(key));
    if (paid) assert(current().action > action, String(key));
    else assert.equal(current().action, action, String(key));
    assert.deepEqual(current().scene.player.at, { x, y });
  };
  const directions = async (key, id) => {
    await step(key, 'panel');
    assert.equal(current().list?.id, id);
    assert(current().map);
    await page.locator(':is(#cursor-banner, #look-sheet):visible').first().waitFor();
  };
  const toggle = async enabled => {
    await page.keyboard.press('Escape');
    await page.keyboard.press('2');
    await page.locator('#menu-modal').getByRole('button', { name: 'Interface' }).click();
    const setting = page.locator('#menu-auto-select-target');
    assert.equal(await setting.getAttribute('aria-pressed'), String(!enabled));
    await setting.click();
    assert.equal(await setting.getAttribute('aria-pressed'), String(enabled));
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await page.locator('#menu-modal').waitFor({ state: 'hidden' });
  };
  const seen = text => page.locator('#message-log').filter({ hasText: text }).waitFor();
  await directions('e', 'examine');
  const targets = current().scene.marks.filter(mark => mark.tone === 'good' && mark.shape === 'fill');
  assert(targets.length >= 2);
  assert(targets.some(mark => mark.at.x === x + 1 && mark.at.y === y));
  assert(!targets.some(mark => mark.at.x === x && mark.at.y === y));
  await step('5', 'move');
  await seen('wooden floor');
  await page.keyboard.press('P');
  await page.locator('#log-modal').filter({ hasText: 'wooden floor' }).waitFor();
  await page.keyboard.press('Escape');
  for (const key of ['g', ',']) {
    await step(key, 'move');
    assert.match(current().messages.at(-1).text, /nothing to pick up/i);
  }
  await toggle(false);
  await directions('g', 'pickup');
  await step('Escape', 'move');
  await step('o', 'open');
  await step('Escape', 'move');
  for (const key of ['.', '5']) {
    await step('o', 'open');
    await step(key, 'move');
    await seen('No door there.');
  }
  await toggle(true);

  const curtains = async click => {
    await directions('e', 'examine');
    if (click) {
      const rect = await page.locator('#map-canvas').boundingBox();
      const width = Number.parseInt(await page.locator('#zoom-value').textContent(), 10);
      await step(() => page.mouse.click(rect.x + rect.width / 2 + width, rect.y + rect.height / 2), 'panel');
    } else {
      await step('ArrowRight', 'panel');
    }
    assert.equal(current().list?.id, 'examine');
    assert(!current().map);
    await page.locator('#list-modal').filter({ hasText: 'Tear down the curtains' }).waitFor();
  };
  await curtains(false);
  assert(current().list.actions.some(item => item.key === 'p'));
  const choices = page.locator('#list-modal .examine-dialog .list-row');
  assert.deepEqual(await choices.locator('.list-cursor').allTextContents(), ['p', 't']);
  const dialog = await page.locator('#list-modal .examine-dialog').boundingBox();
  assert(dialog.height < page.viewportSize().height / 2);
  // Uppercase T has no binding. Filtering to the peek row must also
  // remove the destructive lowercase t from both the legend and input.
  const curtainStart = messages.length;
  for (const key of ['T', 'w', 's', 'j', 'k']) await page.keyboard.press(key);
  await step('/', 'panel');
  assert.equal(messages.length, curtainStart + 1);
  const filter = page.locator('#list-modal .edit-input');
  await filter.fill('peek');
  await filter.press('Enter');
  await waitFor(() => !current().editing && current().list?.filter === 'peek', 'curtain filter');
  assert.deepEqual(current().list.rows.map(row => row.shortcut), ['p']);
  assert(!current().list.actions.some(action => action.key === 't'));
  const filtered = messages.length;
  await page.keyboard.press('t');
  await step('Escape', 'move');
  assert.equal(messages.length, filtered + 1);
  await curtains(false);
  const beforePeek = current().hud.clock.second;
  const selectedKey = () => current().list.rows.find(row => row.selected)?.shortcut;
  assert.equal(selectedKey(), 'p');
  await step('ArrowDown', 'panel');
  assert.equal(selectedKey(), 't');
  const beforePeriod = messages.length;
  await page.keyboard.press('.');
  await step('ArrowDown', 'panel');
  assert.equal(messages.length, beforePeriod + 1);
  assert.equal(selectedKey(), 'p');
  await step('End', 'panel');
  assert.equal(selectedKey(), 'p');
  await step('Enter', 'panel', true);
  assert.equal(current().list?.id, 'look');
  assert.equal(current().hud.clock.second, beforePeek + 2);
  assert.deepEqual(current().scene.focus, { x: x + 1, y });
  await step('ArrowLeft', 'panel');
  assert.deepEqual(current().scene.focus, { x, y });
  await step('0', 'panel');
  assert.deepEqual(current().scene.focus, { x: x + 1, y });
  assert.deepEqual(current().scene.player.at, { x, y });
  await step('Escape', 'move');
  await curtains(false);
  await step('p', 'panel', true);
  assert.equal(current().list?.id, 'look');
  assert.equal(current().hud.clock.second, beforePeek + 4);
  await step('Escape', 'move');
  await step('o', 'move', true);
  await curtains(true);
  assert(!current().list.actions.some(item => item.key === 'p'));
  assert.deepEqual(await choices.locator('.list-cursor').allTextContents(), ['p', 't']);
  assert(await choices.first().isDisabled());
  const beforeDisabled = messages.length;
  await page.keyboard.press('p');
  await step('ArrowDown', 'panel');
  assert.equal(messages.length, beforeDisabled + 1);
  assert.equal(selectedKey(), 't');
  await step('Escape', 'move');
  await step('c', 'move', true);
  await curtains(false);
  await step('t', 'move', true);

  // The loose materials and the resident are both in sight. Looking at
  // either from V must never invoke the two-second corner peek.
  const clock = current().hud.clock;
  const selected = () => current().list.rows.find(row => row.selected);
  await step('V', 'panel');
  assert.equal(current().list.title, 'Nearby items');
  assert(current().list.rows.some(row => row.cells.includes('nail')));
  assert.deepEqual(current().list.nearby.at, { x, y });
  const originalSize = page.viewportSize();
  const panel = page.locator('#list-modal[data-nearby=true]');
  await panel.waitFor();
  // Keep the last item visible through rotation and after a fresh selection
  // in landscape, where the command legend takes space from the list.
  await step('End', 'panel');
  const last = current().list.rows.at(-1).id;
  const checkLast = async () => {
    assert.equal(selected().id, last);
    const row = panel.locator(`.list-row.selected[data-row-id="${last}"]`);
    assert(await row.evaluate(async button => {
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const rect = button.getBoundingClientRect();
      const bounds = button.parentElement.getBoundingClientRect();
      const y = rect.top + rect.height / 2;
      return rect.top >= bounds.top - 1 && rect.bottom <= bounds.bottom + 1 &&
        [0.1, 0.5, 0.9].every(f => button.contains(document.elementFromPoint(rect.x + rect.width * f, y)));
    }), 'selected V row clipped or covered at ' + page.viewportSize().width);
  };
  for (const size of [{ width: 320, height: 568 }, { width: 568, height: 300 }, originalSize]) {
    await page.setViewportSize(size);
    const canvas = await page.locator('#map-canvas').boundingBox();
    const list = await panel.boundingBox();
    assert(canvas.width >= 120 && canvas.height >= 120, 'visible map at ' + size.width);
    assert(canvas.x + canvas.width <= list.x + 1 || canvas.y + canvas.height <= list.y + 1);
    assert(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    await checkLast();
    if (size.width === 568) {
      await step('Home', 'panel');
      await step('End', 'panel');
      await checkLast();
    }
  }
  await step('Home', 'panel');
  await step('s', 'panel');
  /// Put salvaged nails first and string last. Editing, canceling and
  /// removing a rule must leave the current turn and ordinary filter alone.
  const originalOrder = current().list.rows.map(row => row.id);
  const priorities = [['Shift+Equal', 'high', 'nail'], ['-', 'low', 'long string']];
  for (const [key, priority, name] of priorities) {
    await step(key, 'panel');
    assert(current().list.edit.editor.endsWith(':nearby-' + priority));
    assert.equal(current().list.edit.char_limit, 256);
    // A full rule can occupy 512 UTF-16 units. Keep an extra character
    // visible as an error instead of silently accepting a truncated rule.
    const full = '🔧'.repeat(256);
    await filter.fill(full);
    assert.equal(await filter.inputValue(), full);
    assert.equal(await filter.getAttribute('aria-invalid'), 'false');
    await filter.fill(full + '못');
    assert.equal(await filter.getAttribute('aria-invalid'), 'true');
    await filter.fill(name);
    await step('Enter', 'panel');
    assert(current().list.nearby[priority + '_priority']);
    const row = current().list.rows.at(priority === 'high' ? 0 : -1);
    assert.equal(row.priority, priority);
    assert.equal(row.cells[1], name);
    await panel.locator('.nearby-category').filter({ hasText: priority.toUpperCase() + ' PRIORITY' }).waitFor();
  }
  await step('Home', 'panel');
  await step('ArrowDown', 'panel');
  await panel.locator('[data-priority=high] .list-cell-first.bn-fg-yellow').filter({ hasText: 'nail' }).waitFor();
  await panel.locator('[data-priority=low] .list-cell-first.bn-fg-red').filter({ hasText: 'long string' }).waitFor();
  await step('F', 'panel');
  await filter.fill('no such curtain material');
  await step('Enter', 'panel');
  assert.equal(current().list.rows.length, 0);
  await step(() => panel.locator('.legend-btn').filter({ hasText: '[+]' }).click(), 'panel');
  assert.equal(await filter.inputValue(), 'nail');
  const beforeClear = messages.length;
  await filter.press('Control+u');
  assert.equal(await filter.inputValue(), '');
  await step('Escape', 'panel');
  assert.equal(messages.length, beforeClear + 1);
  assert.equal(current().list.filter, 'no such curtain material');
  await step('R', 'panel');
  assert(!current().list.filter);
  assert(current().list.nearby.high_priority && current().list.nearby.low_priority);
  assert.equal(current().list.rows[0].priority, 'high');
  assert.equal(current().list.rows.at(-1).priority, 'low');
  for (const [key, priority, name] of priorities) {
    await step(key, 'panel');
    assert.equal(await filter.inputValue(), name);
    await panel.locator('.nearby-clear').click();
    assert.equal(await filter.inputValue(), '');
    await step('Enter', 'panel');
    assert(!current().list.nearby[priority + '_priority']);
    assert(!current().list.rows.some(row => row.priority === priority));
  }
  assert.deepEqual(current().list.rows.map(row => row.id), originalOrder);
  await step('Home', 'panel');
  const material = selected();
  assert.notEqual(material.cells[0], 'Item');
  await panel.locator('.nearby-category').filter({ hasText: material.cells[0] }).first().waitFor();
  for (const key of ['e', 'E', 'I', 'c', 'C']) {
    await step(key, 'panel');
    const title = current().list.title;
    assert(title.includes(material.cells[1]), title);
    assert.equal(title.startsWith('Compare'), !['e', 'E'].includes(key));
    await step('Escape', 'panel');
    assert.equal(selected().id, material.id);
  }
  await step('Tab', 'panel');
  assert.equal(current().list.title, 'Nearby creatures');
  const resident = selected().id;
  const gear = selected().detail;
  assert.match(gear, /Wielding: .*Wearing: /);
  const preview = current().list.nearby.at;
  await step('x', 'panel');
  assert.equal(current().list.id, 'look');
  assert(current().map);
  const target = current().scene.focus;
  assert.deepEqual(target, preview);
  assert.notDeepEqual(target, { x, y });
  for (const [key, width] of [['z', '64px'], ['Z', '32px']]) {
    await page.keyboard.press(key);
    assert.equal(await page.locator('#zoom-value').textContent(), width);
  }
  await step('e', 'panel');
  assert.equal(selected().shortcut, 'c');
  assert.equal(selected().detail, gear);
  await step('Escape', 'panel');
  assert.deepEqual(current().scene.focus, target);
  await step('0', 'panel');
  assert.deepEqual(current().scene.focus, { x, y });
  await step('Enter', 'panel');
  assert.equal(current().list.title, 'Nearby creatures');
  assert.equal(selected().id, resident);
  await step('Shift+Tab', 'panel');
  assert.equal(current().list.title, 'Nearby items');
  // The web dictionary and filter must agree even without an installed
  // catalog. A language change should keep the same physical stack.
  const string = current().list.rows.find(row => row.cells.includes('long string'));
  assert(string);
  await step('F2', 'panel');
  await panel.locator('.list-row').filter({ hasText: '긴 끈' }).first().waitFor();
  await step('/', 'panel');
  await filter.fill('긴 끈');
  await step('Enter', 'panel');
  assert.equal(selected().id, string.id);
  await step('F2', 'panel');
  assert.equal(selected().id, string.id);
  assert.equal(selected().cells[1], 'long string');
  for (const key of ['e', 'E', 'I', 'Enter']) {
    await step(key, 'panel');
    assert(current().list.title.includes('long string'));
    await step('Escape', 'panel');
    assert.equal(current().list.id, 'listitems');
    // Firefox's WebSocket trace can expose UTF-8 bytes as Latin-1.
    // Check the filter shown to the player in all three engines.
    await panel.locator('.modal-meta').filter({ hasText: '/ 긴 끈' }).waitFor();
    assert.deepEqual(current().list.rows.map(row => row.id), [string.id]);
    assert.equal(selected().id, string.id);
  }
  await step('Escape', 'move');
  assert.deepEqual(current().hud.clock, clock);

  // The materials dropped at our feet form a single pickup target. g
  // chooses that square but still requires a selection and confirmation.
  await step('g', 'nearby');
  const sheet = page.locator('#screen-modal .is-pickup');
  await sheet.waitFor();
  assert.equal(current().inventory.pickup.marked, 0);
  assert(current().inventory.total >= 4);
  await step('ArrowRight', 'nearby');
  assert(current().inventory.pickup.marked > 0);
  await step('ArrowLeft', 'nearby');
  assert.equal(current().inventory.pickup.marked, 0);
  await step('Escape', 'move');
  await step(',', 'nearby');
  await step('/', 'nearby');
  const search = sheet.locator('input.inventory-search');
  await search.fill('nail');
  await search.press('Enter');
  await waitFor(() => !current().editing && current().inventory?.total === 1, 'filter to nails');
  await step('2', 'nearby');
  await step(() => sheet.locator('.inventory-row').click(), 'nearby');
  assert.equal(current().inventory.pickup.marked, 2);
  await step('Enter', 'move', true);
  await step('g', 'nearby');
  const nails = current().inventory.rows.find(row => /nail/i.test(row.name));
  assert.equal(nails.selection.units, 2);
  await step('Escape', 'move');
  await checkNearbyPlaces(page, messages, step);
}

/// The curtain left two nails on the floor and two in the bag. Put the
/// carried pair one tile south so V has two real locations for the same row.
async function checkNearbyPlaces(page, messages, step) {
  const current = () => messages.at(-1).snapshot;
  const list = () => current().list;
  const selected = () => list().rows.find(row => row.selected);
  const filter = async key => {
    await step(key, 'panel');
    const field = page.locator('#list-modal input.edit-input');
    await field.fill('nail');
    await step(() => field.press('Enter'), 'panel');
    assert.equal(list().filter, 'nail');
    assert.equal(list().rows.length, 1);
  };
  await step('/', 'panel');
  await step('Numpad2', 'panel');
  await step('Tab', 'panel');
  assert.deepEqual(list().transfer.locations, ['2', 'i']);
  await filter('f');
  await step('M', 'panel', true);
  await step('Escape', 'move');

  const start = current();
  const { x, y } = start.scene.player.at;
  await step('V', 'panel');
  await filter('/');
  const at = async (index, id) => {
    assert.equal(list().title, 'Nearby items');
    assert.equal(list().filter, 'nail');
    assert.equal(selected().id, id);
    assert.equal(selected().cells[1], 'nail');
    assert.deepEqual(list().nearby.at, { x, y: y + index - 1 });
    // Read the multiplication sign from the DOM even when Firefox's
    // WebSocket trace has decoded the UTF-8 bytes as Latin-1.
    const row = page.locator(`#list-modal .list-row.selected[data-row-id="${id}"]`);
    await row.filter({ hasText: `[${index}/2] ×2/4` }).waitFor();
    const offered = key => list().actions.find(action => action.key === key)?.pick;
    assert.equal(offered(index === 1 ? '>' : '<').row, id);
    assert.equal(offered(index === 1 ? '<' : '>'), undefined);
    assert.equal(offered('T').row, id);
    assert.equal(offered('x'), undefined);
    assert.deepEqual(current().hud.clock, start.hud.clock);
  };
  const here = selected().id;
  await at(1, here);
  await step('f', 'panel');
  const editor = page.locator('#list-modal input.edit-input');
  assert.equal(await editor.inputValue(), 'nail');
  await editor.fill('no match');
  await step(() => editor.press('Escape'), 'panel');
  await at(1, here);
  const before = messages.length;
  for (const key of ['ArrowLeft', 'x', 'm']) await page.keyboard.press(key);
  await step('ArrowRight', 'panel');
  assert.equal(messages.length, before + 1, 'unavailable item commands escaped the list');
  const south = selected().id;
  assert.notEqual(south, here);
  await at(2, south);
  await step('Shift+Equal', 'panel');
  assert(list().edit.editor.endsWith(':nearby-high'));
  await editor.fill('nail');
  await step(() => editor.press('Escape'), 'panel');
  assert(!list().nearby.high_priority);
  await at(2, south);
  await step('e', 'panel');
  assert.match(list().title, /nail/i);
  await step('Escape', 'panel');
  await at(2, south);
  for (const [left, right] of [['h', 'l'], ['Numpad4', 'Numpad6']]) {
    await step(left, 'panel');
    await at(1, here);
    await step(right, 'panel');
    await at(2, south);
  }
  await step('ArrowLeft', 'panel');
  await at(1, here);
  await step('R', 'panel');
  assert.equal(list().filter, undefined);
  assert(list().rows.length > 1);
  await filter('F');
  await at(1, here);
  await step('Escape', 'move');
  assert.equal(current().action, start.action);
  assert.deepEqual(current().hud.clock, start.hud.clock);
}

// The same random draw opens an editable survivor with R, keeps the default
// scenario with D, and goes straight to the rolled scenario with O.
async function playNow(browser, dir) {
  for (const [key, scenario] of [['d', 'evacuee'], ['o', 'alone']]) {
    const save = join(dir, key + '.json');
    const worldSeed = key === 'd' ? '214' : '42';
    const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', worldSeed, '--save', save];
    const auto = join(dir, automatic);
    if (key === 'o') args.push('--autosave', auto);
    await withServer(browser, dir, args, async ({ context, origin, stop }) => {
      const { page, ready, quit, messages } = await visit(context, origin);
      await opening(page, 'en');
      await page.evaluate(() => { Math.random = () => 0.42; });
      const starts = [];
      page.on('request', request => {
        if (request.url() === origin + '/api/creation/start') starts.push(request.postDataJSON());
      });
      // Escape during a slow roll must cancel any later automatic launch.
      let pending;
      await page.route('**/api/creation/preview?*', route => { pending = route; }, { times: 1 });
      await page.keyboard.press(key);
      await waitFor(() => pending, 'delayed random preview');
      await page.keyboard.press('Escape');
      await page.locator('#character-creator').waitFor({ state: 'hidden' });
      await pending.continue();
      await page.keyboard.press('r');
      await page.locator('#cg-next:enabled').waitFor();
      assert(await page.locator('#cg-name').isEditable());
      await page.locator('#cg-close').click();
      await page.locator('#cg-discard-yes').click();
      assert.deepEqual(starts, []);
      assert(!existsSync(save));

      // Block the first automatic checkpoint with a real filesystem error.
      // Retrying must submit exactly the survivor the player saw on failure.
      if (key === 'o') mkdirSync(auto);
      await page.keyboard.press(key);
      await waitFor(() => starts.length > 0, 'Play Now launch');
      const { character, seed } = starts[0];
      assert.equal(character.scenario, scenario);
      if (key === 'd') assert.equal(character.location, 'sloc_shelter');
      assert.equal(seed, worldSeed);
      if (key === 'o') {
        await page.locator('.cg-feedback.cg-bad').filter({ hasText: 'Could not save' }).waitFor();
        assert(!existsSync(save));
        assert.equal(await page.inputValue('#cg-name'), character.name);
        assert.equal(await page.inputValue('#cg-seed'), seed);
        rmdirSync(auto);
        await confirmRoll(page);
      }
      const initial = await ready(character.name);
      if (key === 'd') await checkShelter(page, messages, initial);
      assert.equal(starts.length, key === 'o' ? 2 : 1);
      assert.deepEqual(starts.at(-1), starts[0]);
      const saved = load(key === 'o' ? auto : save);
      assert.equal(saved.pickup, 'manual');
      assert.equal(saved.character.scenario, scenario);
      assert.equal(saved.character.name, character.name);
      await quit();
      await stop(false);
      if (key === 'd') {
        const restored = load(save);
        assert.equal(restored.pickup, 'manual');
        // Include both mode taps, both scope changes and the final column edit.
        assert.equal(restored.actions.match(/\{pickup-rules:/g)?.length, 15);
        assert.doesNotMatch(restored.actions, /nearby-(high|low)/);
        assert.equal(restored.state.scenario_controls?.nearby_high, undefined);
        assert.equal(restored.state.scenario_controls?.nearby_low, undefined);
      }
    });
  }
}

async function solo(browser, dir) {
  const save = join(dir, manual);
  const auto = join(dir, automatic);
  const args = ['--web', '127.0.0.1:0', '--save', save, '--autosave', auto, '--lang', 'en'];
  // Leaving the pre-game screen must not silently create a default character.
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page } = await visit(context, origin);
    await opening(page, 'en');
    await checkMenuFocus(page, 'en');
    await checkDiscardDraft(page, 'en');
    await checkDraftFocus(page);
    await checkProfessionSkillCaps(page);
    await page.keyboard.press('r');
    await page.locator('#cg-next:enabled').waitFor();
    await page.setViewportSize({ width: 320, height: 568 });
    await page.locator('#cg-reroll').focus();
    await page.keyboard.press('Tab');
    await page.locator('#cg-details:focus').waitFor();
    await page.keyboard.press('End');
    await page.waitForFunction(() => {
      const pane = document.querySelector('.cg-body');
      return pane.scrollTop > 0 && pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 1;
    });
    await page.keyboard.press('Home');
    assert.equal(await page.locator('.cg-body').evaluate(el => el.scrollTop), 0);
    await stop();
  });
  assert(!existsSync(save) && !existsSync(auto));
  let field;
  await withServer(browser, dir, [...args, '--seed', '42'], async ({ context, origin, stop }) => {
    const watch = await visit(context, origin + '/?role=watch');
    await watch.page.locator('#play-subhint').filter({ hasText: 'creating a character' }).waitFor();
    assert.equal(await watch.page.locator('[data-creation]').count(), 0);
    const { page, ready, turn, quit } = await visit(context, origin);
    await opening(page, 'en');
    for (const [from, seed, status] of [['https://example.invalid', '42', 403], [origin, '41', 400]]) {
      const response = await context.request.post(origin + '/api/creation/start', {
        headers: { Origin: from }, data: { seed, character: { name: 'Unexpected' } },
      });
      assert.equal(response.status(), status);
    }
    await page.keyboard.press('u');
    await page.locator('#cg-tab-scenario').click();
    await page.fill('#cg-filter', 'Last Flight');
    await page.locator('[data-id=last_flight] .cg-pick').click();
    await page.selectOption('#cg-location', 'sloc_field');
    await page.locator('#cg-tab-profession').click();
    assert.equal(await page.locator('[data-id=unemployed]').count(), 0);
    await page.locator('[data-id=medic_pilot] .cg-pick').click();
    await page.locator('#cg-tab-points').click();
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Madison');
    assert.equal(await page.inputValue('#cg-location'), 'sloc_field');
    assert.equal(await page.inputValue('#cg-seed'), '42');
    assert(!await page.isEditable('#cg-seed'));
    await page.locator('#cg-next:enabled').waitFor();
    assert.match(await page.locator('.cg-right').innerText(), /private airport/);
    await page.locator('#cg-next').click();
    const game = await ready('Madison');
    field = game.hud.place;
    assert.equal(field.label, 'field');
    assert.equal(field.zone, 'bn/start');
    assert.equal(field.z, 0);
    assert(Number.isInteger(field.x) && Number.isInteger(field.y));
    assert.equal(game.overmap_mini.kind, 'scenario');
    assert(!game.guide);
    assert.match(game.hud.survivor, /Medevac Pilot/);
    const spectating = await watch.ready('Madison', 'watch');
    assert.equal(spectating.hud.seed ?? null, null);
    assert.deepEqual(spectating.hud.place, field);
    assert(await watch.page.locator('#btn-character').isDisabled());
    await page.bringToFront();
    await sheet(page, [/Madison/, /Driving/, /First Aid/i]);
    await turn();
    await quit();
    await stop(false);
  });
  assert.equal(load(save).character.profession, 'medic_pilot');
  assert.equal(load(save).character.location, 'sloc_field');
  assert.equal(load(save).scenario_world, true);
  assert.equal(load(save).state.world.active, 'bn/start');
  assert(load(save).state.world.zones.every(zone => zone.id !== 'valley'));
  assert.equal(load(auto).character.name, 'Madison');
  assert.equal(load(save).actions, '.');
  await withServer(browser, dir, [...args, '--load', save], async ({ context, origin, stop }) => {
    const { page, ready, turn, quit } = await visit(context, origin);
    const loaded = await ready('Madison');
    assert.equal(loaded.hud.seed, 42);
    assert.deepEqual(loaded.hud.place, field);
    assert.equal(await page.locator('#creation-list').count(), 0);
    await turn();
    await quit();
    await stop(false);
    assert.equal(load(save).actions, '..');
  });
  // Without --load, cancelling a new game must leave both checkpoints
  // untouched. Only the player can resume the previous world from the menu.
  const checkpoints = [save, auto].map(path => [path, readFileSync(path)]);
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const watch = await visit(context, origin + '/?role=watch');
    await watch.page.locator('#play-subhint').filter({ hasText: 'creating a character' }).waitFor();
    assert.equal(await watch.page.locator('[data-creation=resume]').count(), 0);
    const { page, ready, turn, quit } = await visit(context, origin);
    const resume = page.locator('html[lang=en] [data-creation=resume]');
    await resume.filter({ hasText: '[L]' }).waitFor();
    // Continue is the sixth row. It must fit inside the frame on a small
    // phone and stay visible when the player wraps to it in landscape.
    await page.setViewportSize({ width: 320, height: 568 });
    assert(await resume.evaluate(button => button.getBoundingClientRect().bottom <=
      button.closest('.bn-popup').getBoundingClientRect().bottom));
    await page.setViewportSize({ width: 568, height: 300 });
    await page.keyboard.press('1');
    await page.keyboard.press('ArrowUp');
    await page.waitForFunction(() => {
      const button = document.querySelector('[data-creation=resume]:focus');
      const rect = button?.getBoundingClientRect();
      return rect && rect.top >= 0 && rect.bottom <= innerHeight &&
        button.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    // Old clients cannot overwrite an existing save by posting a fresh
    // draft. The menu never accepts a path from a browser, even on resume.
    for (const data of [
      { seed: '42', character: { name: 'Unexpected' } },
      { action: 'resume', path: 'unrelated.json' },
    ]) {
      const response = await context.request.post(origin + '/api/creation/start', {
        headers: { Origin: origin }, data,
      });
      assert.equal(response.status(), 409);
      assert.equal((await response.json()).error, 'save_exists');
    }
    const starts = [];
    page.on('request', request => {
      if (request.method() === 'POST' && request.url() === origin + '/api/creation/start') {
        starts.push(request.postDataJSON());
      }
    });
    // Neither Play Now shortcut can replace an existing checkpoint.
    for (const key of ['d', 'o']) {
      await page.keyboard.press(key);
      await page.locator('#cg-next:enabled').click();
      await page.locator('.cg-feedback').filter({ hasText: /replace/i }).waitFor();
      await page.locator('#cg-close').click();
      await page.locator('#cg-discard-yes').click();
    }
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Taylor');
    await page.locator('#cg-next:enabled').click();
    const warning = page.locator('.cg-feedback').filter({ hasText: /replace/i });
    await warning.waitFor();
    await page.locator('#cg-back').filter({ hasText: 'Cancel' }).click();
    await warning.waitFor({ state: 'hidden' });
    await page.locator('#cg-tab-overview[aria-current]').waitFor();
    await page.keyboard.press('Escape');
    await page.locator('#cg-discard-yes').click();
    await page.locator('#character-creator').waitFor({ state: 'hidden' });
    await resume.waitFor();
    assert.deepEqual(starts, []);
    for (const [path, bytes] of checkpoints) {
      assert(bytes.equals(readFileSync(path)), 'cancelled replacement modified ' + path);
    }
    await page.keyboard.press('l');
    const resumed = await ready('Madison');
    assert.deepEqual(starts, [{ action: 'resume' }]);
    assert.equal(resumed.hud.seed, 42);
    assert.equal(resumed.hud.clock.second, 2);
    assert.match(resumed.hud.survivor, /Medevac Pilot/);
    assert.equal((await watch.ready('Madison', 'watch')).hud.seed ?? null, null);
    await page.bringToFront();
    await turn();
    await quit();
    await stop(false);
    // Resuming from the newer autosave leaves manual slots alone on exit.
    assert.equal(load(auto).actions, '...');
  });
  // Confirm replacement in the menu. The first checkpoint backs up the
  // previous survivor before the first turn or a player disconnect.
  const priorAuto = readFileSync(auto);
  const priorManual = readFileSync(save);
  let replacement;
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, quit } = await visit(context, origin);
    await page.locator('[data-creation=resume]').waitFor();
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Taylor');
    await page.fill('#cg-seed', '42');
    await page.locator('#cg-next:enabled').click();
    const request = page.waitForRequest(origin + '/api/creation/start');
    await page.locator('#cg-next').filter({ hasText: 'Replace save' }).click();
    replacement = (await request).postDataJSON();
    await ready('Taylor');
    assert.equal(load(auto).character.name, 'Taylor');
    assert.equal(load(auto).actions, '');
    assert(priorAuto.equals(readFileSync(auto + '.bak')));
    assert(priorManual.equals(readFileSync(save)));
    await quit();
    await stop(false);
    assert.equal(load(save).character.name, 'Taylor');
    assert(priorManual.equals(readFileSync(save + '.bak')));
  });
  // Recreate the files left by an interruption before the first manual
  // save. A second identical replacement must win the next resume even
  // when manual saves win ties. Check the files before shutdown saves again.
  const initial = readFileSync(auto);
  writeFileSync(save, priorManual);
  const tie = new Date('2025-01-01T00:00:00Z');
  for (const path of [save, auto]) utimesSync(path, tie, tie);
  const modified = path => statSync(path, { bigint: true }).mtimeNs;
  assert.equal(modified(auto), modified(save));
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const response = await context.request.post(origin + '/api/creation/start', {
      headers: { Origin: origin }, data: replacement,
    });
    assert.equal(response.status(), 200);
    assert(initial.equals(readFileSync(auto)));
    assert(priorManual.equals(readFileSync(save)));
    assert(priorAuto.equals(readFileSync(auto + '.bak')));
    assert(modified(auto) > modified(save), 'identical replacement would resume the old survivor');
  });
}

// Rotate while examining a carried item. Both the full pad and its small
// restore button used to cover the card. Closing it must keep the pad setting.
async function checkInventoryPad(page, messages) {
  const sheet = page.locator('#screen-modal .inventory-sheet');
  const examine = sheet.locator('.inventory-detail .inventory-primary');
  const pad = page.locator('#mobile-dpad');
  const mini = page.locator('#mobile-dpad-min');
  const original = page.viewportSize();
  for (const control of [pad, mini]) {
    await page.setViewportSize({ width: 390, height: 844 });
    if (control === mini) await page.locator('#mobile-dpad-min-btn').tap();
    await control.waitFor();
    await page.keyboard.press('i');
    await examine.waitFor();
    const { selected, rows } = messages.at(-1).snapshot.inventory;
    const next = selected === 0 ? 1 : 0;
    await sheet.locator('.inventory-row').nth(next).tap();
    await sheet.locator('.inventory-name').filter({ hasText: rows[next].name }).waitFor();
    for (const [width, height] of [[390, 844], [844, 390]]) {
      await page.setViewportSize({ width, height });
      assert(!await pad.isVisible() && !await mini.isVisible(), 'pad on inventory at ' + width);
      await examine.scrollIntoViewIfNeeded();
      assert(await examine.evaluate(button => {
        const box = button.getBoundingClientRect();
        return [0.1, 0.5, 0.9].every(x => button.contains(document.elementFromPoint(
          box.left + box.width * x, box.top + box.height / 2)));
      }), 'Examine covered at ' + width);
    }
    await examine.tap();
    await sheet.locator('.inventory-action').first().waitFor();
    assert(!await pad.isVisible() && !await mini.isVisible(), 'pad over item actions');
    await sheet.locator('.inventory-back').tap();
    await examine.waitFor();
    await sheet.locator('.inventory-back').tap();
    await sheet.waitFor({ state: 'hidden' });
    await control.waitFor();
  }
  await mini.tap();
  await pad.waitFor();
  await page.setViewportSize(original);
}

// Vary the dock side and toolbar independently. A diagonal next to the
// survivor must take a real tap even at twice the starting zoom.
async function touchNeighbors(browser, dir) {
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--seed', '42', '--save', join(dir, manual)];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const { page, messages, errors } = await visit(context, origin);
    await page.setViewportSize({ width: 320, height: 568 });
    await page.locator('[data-creation=default]').click();
    await page.locator('#btn-character').filter({ hasText: /\S/ }).waitFor();
    await page.locator('#status-banner').waitFor({ state: 'hidden' });
    const map = page.locator('#map-canvas');
    const toggle = page.locator('#utility-toggle');
    const inspect = async tile => map.evaluate(async (canvas, size) => {
      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      const rect = canvas.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      const covered = [];
      for (const dx of [-size, 0, size]) {
        for (const dy of [-size, 0, size]) {
          if (document.elementFromPoint(x + dx, y + dy) !== canvas) covered.push([dx, dy]);
        }
      }
      return { covered, x, y };
    }, tile);
    const position = () => messages.at(-1).snapshot.scene.player.at;
    for (const [lang, dx] of [['ko', 1], ['en', -1]]) {
      if (dx < 0) {
        await page.keyboard.press('F2');
        await page.locator('html[lang=en]').waitFor();
        await page.locator('#mobile-dpad-dock').tap();
        await page.locator('#mobile-dpad[data-dock=left]').waitFor();
      }
      const action = messages.at(-1).snapshot.action;
      await checkInventoryPad(page, messages);
      assert.equal(messages.at(-1).snapshot.action, action, 'browsing inventory took a turn');
      await toggle.tap();
      await page.locator('#zoom-in').tap();
      assert.equal(await page.locator('#zoom-value').textContent(), '64px');
      const { covered, x, y } = await inspect(64);
      assert.deepEqual(covered, [], lang + ' open toolbar');
      const from = position();
      const count = messages.length;
      await page.touchscreen.tap(x + dx * 64, y + 64);
      await waitFor(() => messages.length > count, lang + ' tap on the diagonal by the pad');
      assert.deepEqual(position(), { x: from.x + dx, y: from.y + 1 });
      await toggle.tap();
      assert.deepEqual((await inspect(64)).covered, [], lang + ' closed toolbar');
      await toggle.tap();
      await page.locator('#zoom-out').tap();
      await page.keyboard.press('e');
      await page.locator('#cursor-banner .adjacent-prompt').waitFor();
      await page.locator('#mobile-dpad[data-mode=spatial]').waitFor();
      for (const [width, height] of [[320, 568], [568, 300]]) {
        await page.setViewportSize({ width, height });
        assert.deepEqual((await inspect(32)).covered, [], lang + ' direction prompt at ' + width);
      }
      await page.keyboard.press('Escape');
      await page.locator('#cursor-banner').waitFor({ state: 'hidden' });
      await toggle.tap();
      await page.setViewportSize({ width: 320, height: 568 });
    }
    assert.deepEqual(errors, []);
  }, { hasTouch: true });
}

// Walk from the shelter to the east edge. Check the visible cells,
// click path and actual position in world coordinates on both sides of a
// process restart. The local coordinates change when the active map changes.
async function crossMapBoundary(browser, dir) {
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--seed', curtainSeed, '--save', join(dir, manual)];
  let saved;
  for (const dx of [3, -5]) {
    await withServer(browser, dir, args, async ({ context, origin, stop }) => {
      const { page, ready, messages, errors } = await visit(context, origin);
      if (!saved) {
        await opening(page, 'ko');
        await page.locator('[data-creation=custom]').click();
        await page.locator('#cg-tab-scenario').click();
        await page.locator('[data-id=evacuee].is-picked').waitFor();
        assert.equal(await page.inputValue('#cg-location'), 'sloc_shelter');
        await page.locator('#cg-tab-overview').click();
        await page.fill('#cg-name', 'Lee');
        await submitWithPoints(page);
      } else {
        await page.locator('html[lang=ko] [data-creation=resume]').waitFor();
        await page.keyboard.press('l');
      }
      await ready('Lee');
      if (!saved) await checkShelterExamine(page, messages, waitFor);
      const stream = new SceneReconstructor();
      let scene;
      let consumed = 0;
      const update = () => {
        while (consumed < messages.length) scene = stream.apply(messages[consumed++].snapshot.scene);
      };
      update();
      const position = (at = scene.player.at) => [at.x + scene.window.origin[0], at.y + scene.window.origin[1]];
      const shown = at => scene.cells.some(cell =>
        cell.seen === 'shown' && cell.at.x === at.x && cell.at.y === at.y);
      const route = () => messages.at(-1).snapshot.status?.route;
      const act = async (send, label) => {
        const before = messages.length;
        await send();
        await waitFor(() => messages.length > before, label);
        update();
      };
      const key = k => act(() => page.keyboard.press(k), 'boundary key ' + k);
      if (!saved) {
        // Step south, open the curtain and window, then climb out to the northeast.
        for (const k of '2999' + '6'.repeat(50)) await key(k);
        assert.equal(scene.player.at.x, scene.width - scene.window.padding - 1);
        assert(shown({ x: scene.player.at.x + 1, y: scene.player.at.y }));
      } else {
        assert.deepEqual(position(), saved);
        assert(shown({ x: scene.window.padding - 1, y: scene.player.at.y }));
      }
      const from = position();
      const goal = [from[0] + dx, from[1]];
      // A wire frame may arrive before the new viewport is painted.
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const box = await page.locator('#map-canvas').boundingBox();
      const zoom = Number.parseInt(await page.locator('#zoom-value').textContent(), 10);
      const click = () => act(() => page.mouse.click(
        box.x + box.width / 2 + dx * zoom, box.y + box.height / 2), 'cross-boundary click');
      // Look through the boundary in both directions. The visible cursor
      // and tile information must refer to the same neighboring tile.
      const action = messages.at(-1).snapshot.action;
      await key(saved ? ';' : 'x');
      await page.locator(':is(#cursor-banner, #look-sheet):visible').first().waitFor();
      if (saved) {
        // Deliver the hover inspection only once the tap has cleared
        // that preview. Its reply precedes the cursor snapshot on the same
        // socket. Dropping the stale reply must not hide the new description.
        await page.evaluate(() => {
          const send = WebSocket.prototype.send;
          let hover;
          WebSocket.prototype.send = function (data) {
            const request = JSON.parse(data);
            if (request.type === 'inspect') {
              hover = data;
              return;
            }
            if (request.command?.cmd === 'map_click') {
              WebSocket.prototype.send = send;
              window.boundaryHover = hover && JSON.parse(hover);
              if (hover) send.call(this, hover);
            }
            send.call(this, data);
          };
        });
        await page.mouse.move(box.x + box.width / 2 + dx * zoom, box.y + box.height / 2);
        await act(() => page.touchscreen.tap(
          box.x + box.width / 2 + dx * zoom, box.y + box.height / 2), 'pin LOOK across the boundary');
        assert.deepEqual(await page.evaluate(() => window.boundaryHover), { type: 'inspect', ...scene.focus });
      } else for (let i = 0; i < dx; ++i) await key('ArrowRight');
      assert.equal(messages.at(-1).snapshot.list.id, 'look');
      assert.deepEqual(position(scene.focus), goal);
      assert(!route());
      const coords = scene.focus.x + ',' + scene.focus.y;
      await page.locator('#inspect-coords').filter({ hasText: coords }).waitFor({ state: 'attached' });
      await key('.');
      await page.locator('#list-modal').waitFor();
      const detail = messages.at(-1).snapshot.list;
      assert(detail.title.includes(String(Math.abs(dx))));
      assert(detail.rows.length && detail.rows.every(row => !row.enabled));
      await key('Escape');
      assert.equal(messages.at(-1).snapshot.mode, 'move');
      assert.equal(messages.at(-1).snapshot.action, action);
      assert.deepEqual(position(), from);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      await click();
      assert(route() && !route().moving);
      assert.deepEqual(position(route().target), goal);
      assert.deepEqual(position(route().steps.at(-1)), goal);
      assert(route().steps.every(shown));
      await key('Escape');
      assert(!route());
      assert.deepEqual(position(), from);
      await click();
      assert(route() && !route().moving);
      const preview = messages.length;
      if (saved) await key('Enter');
      else await click();
      await waitFor(() => !route(), 'cross-boundary walk');
      update();
      assert(messages.slice(preview).some(m => m.snapshot.status?.route?.moving));
      assert.deepEqual(position(), goal);
      assert.equal(scene.zone === 'bn/start', Boolean(saved));
      saved = position();
      await page.keyboard.press('S');
      await page.locator('#question-modal').waitFor();
      await key('Y');
      assert.equal(messages.at(-1).reply, 'quit');
      await stop(false);
      assert.deepEqual(errors, []);
    }, { hasTouch: true });
  }
  await checkBnWalking(browser, dir, visit);
}

// Keep BN's core and the test mod together so the browser and the game
// read the same options without changing the checkout's installed mods.
async function modSettings(browser, dir) {
  const data = join(dir, 'data', 'json');
  const mods = join(dir, 'data', 'mods');
  const pack = join(mods, 'creation_settings');
  cpSync(new URL('../../data/json', import.meta.url), data, { recursive: true });
  cpSync(new URL('../../data/mods/bn', import.meta.url), join(mods, 'bn'), { recursive: true });
  mkdirSync(pack);
  writeFileSync(join(pack, 'modinfo.json'), JSON.stringify([
    { type: 'MOD_INFO', id: 'creation_settings', name: 'Creation settings', dependencies: ['bn'] },
    { type: 'EXTERNAL_OPTION', name: 'CHARACTER_POINT_POOLS', stype: 'string', value: 'no_freeform' },
    { type: 'EXTERNAL_OPTION', name: 'INITIAL_STAT_POINTS', stype: 'int', value: 3 },
    { type: 'EXTERNAL_OPTION', name: 'INITIAL_TRAIT_POINTS', stype: 'int', value: 2 },
    { type: 'EXTERNAL_OPTION', name: 'INITIAL_SKILL_POINTS', stype: 'int', value: 1 },
    { type: 'EXTERNAL_OPTION', name: 'MAX_TRAIT_POINTS', stype: 'int', value: 4 },
    { type: 'EXTERNAL_OPTION', name: 'CITY_SIZE', stype: 'int', value: 0 },
    { type: 'EXTERNAL_OPTION', name: 'ENFORCE_PROFESSION_AGE_RANGE', stype: 'bool', value: false },
  ]));
  // The HTTP server locates web and tileset assets relative to data/json.
  mkdirSync(join(dir, 'crates', 'crt'), { recursive: true });
  symlinkSync(new URL('../crt/web', import.meta.url), join(dir, 'crates', 'crt', 'web'), 'junction');
  symlinkSync(new URL('../../gfx', import.meta.url), join(dir, 'gfx'), 'junction');

  const save = join(dir, manual);
  // The largest supported seed must stay exact from the draft to the game.
  const seed = '18446744073709551615';
  const args = ['--web', '127.0.0.1:0', '--lang', 'ko', '--seed', seed, '--data-dir', data,
    '--mods-dir', mods, '--mods', 'creation_settings', '--save', save, '--autosave', join(dir, automatic)];
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, turn, quit } = await visit(context, origin);
    await opening(page, 'ko');
    await page.keyboard.press('u');
    await page.locator('#cg-tab-points[aria-current]').waitFor();
    await page.locator('.cg-page').filter({ hasText: /\d+ \/ \d+/ }).waitFor();
    const rows = page.locator('.cg-list .cg-row');
    assert.deepEqual(await rows.evaluateAll(list => list.map(row => row.dataset.id)), ['multiple', 'single']);
    // With no cities there are no evacuees. The free Wilderness takes over.
    const balances = page.locator('.cg-balance span:last-child');
    assert.deepEqual(await balances.allTextContents(), ['3', '5', '6']);

    await page.locator('#cg-tab-scenario').click();
    assert.equal(await rows.count(), 15);
    assert.equal(await page.locator('[data-id=evacuee]').count(), 0);
    assert.equal(await page.locator('.cg-list .is-picked').getAttribute('data-id'), 'wilderness');
    await page.selectOption('#cg-location', 'sloc_field');
    await page.locator('.cg-page').filter({ hasText: /2 \/ \d+/ }).waitFor();
    assert.deepEqual(await balances.allTextContents(), ['3', '5', '6']);
    await page.locator('#cg-tab-profession').click();
    await page.locator('[data-id=student] .cg-pick').click();
    for (const tab of ['traits', 'bionics']) {
      await page.locator('#cg-tab-' + tab).click();
      await page.locator('#cg-details').filter({ hasText: /0\s*\/\s*4\s*·\s*0\s*\/\s*4/ }).waitFor();
    }
    // A student normally has to be 14–18. The mod permits an adult.
    await page.locator('#cg-tab-overview').click();
    assert.equal(await page.inputValue('#cg-seed'), seed);
    await page.fill('#cg-name', '박서호');
    await page.fill('#cg-age', '30');
    await submitWithPoints(page);
    const started = await ready('박서호');
    assert.equal(started.hud.seed, seed);
    assert.equal(await page.locator('#hud-seed').textContent(), '시드 ' + seed);
    await turn();
    await quit();
    await stop(false);
    const saved = load(save);
    assert.equal(saved.actions, '.');
    assert.equal(saved.character.scenario, 'wilderness');
    assert.equal(saved.character.profession, 'student');
    assert.equal(saved.character.age, 30);
  });
}

// Use an ordinary shelter and a second independent browser page. The
// spectator should receive speech, and never an unsent draft or its editor.
async function dialogue(browser, dir) {
  const save = join(dir, manual);
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', '42', '--save', save];
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, messages, errors, quit } = await visit(context, origin);
    await opening(page, 'en');
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-scenario').click();
    await page.selectOption('#cg-location', 'sloc_shelter');
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Sky');
    await page.locator('#cg-next:enabled').click();
    await ready('Sky');
    const watch = await visit(context, origin + '/?role=watch');
    await watch.ready('Sky', 'watch');
    await checkBnDialogue(page, messages, watch);
    assert.deepEqual(watch.errors, []);
    assert.deepEqual(errors, []);
    await quit();
    await stop(false);
    const game = load(save);
    assert.equal(game.character.profession, 'unemployed');
    assert.match(game.actions, /\{chat:\d+:\.\}/);
  });
}

// Recruit the actual shelter resident and change their outfit. Reopen the
// same save in a fresh server and compare physical ids, including their order.
async function companionArmor(browser, dir) {
  const save = join(dir, manual);
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--save', save];
  const controls = ({ page, messages }) => {
    const current = () => messages.at(-1).snapshot;
    const ids = () => current().list.rows.map(row => row.id);
    const press = async key => {
      const count = messages.length;
      await page.keyboard.press(key);
      await waitFor(() => messages.length > count, 'companion armor ' + key);
      assert.equal(messages.at(-1).reply, 'done', key);
      return current();
    };
    const examine = async () => {
      await press('e');
      const npc = await press('7');
      assert(npc.list.rows.some(row => row.shortcut === 'r' && row.enabled));
      const layers = await press('r');
      assert.equal(layers.list.id, 'armor-layers');
      return layers;
    };
    return { current, ids, press, examine };
  };
  let savedOrder;
  await withServer(browser, dir, [...args, '--seed', '42'], async ({ context, origin, stop }) => {
    const player = await visit(context, origin);
    const { page, ready, quit } = player;
    await opening(page, 'en');
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-scenario').click();
    await page.selectOption('#cg-location', 'sloc_shelter');
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Sky');
    await page.locator('#cg-next:enabled').click();
    await ready('Sky');
    const { current, ids, press, examine } = controls(player);
    for (const key of ['C', 't', 'd', 'a', 'Escape']) await press(key);
    const initial = await examine();
    const original = ids();
    assert(original.length > 1);
    assert.match(initial.list.rows[0].cells[0], /bandana/i);
    const garment = original[0];
    const viewport = page.viewportSize();
    await page.setViewportSize({ width: 320, height: 568 });
    assert.match((await press('u')).list.title, /Remove selected armor\?$/);
    // Firefox may transcribe a UTF-8 separator as Latin-1 in a socket
    // trace. Check the actual title including the wearer in the page.
    await page.locator('#list-modal .modal-title').filter({ hasText: /.+ · +Remove selected armor\?$/ }).waitFor();
    await press('n');
    assert.deepEqual(ids(), original);
    assert.equal(current().action, initial.action);
    await press('u');
    await press('y');
    assert.deepEqual(ids(), original.slice(1));
    await press('E');
    assert(ids().includes(garment));
    for (let i = 0; i < ids().length && !current().list.rows.find(r => r.selected && r.id === garment); i++) {
      await press('ArrowDown');
    }
    assert.equal(current().list.rows.find(r => r.selected).id, garment);
    await press('Enter');
    assert.deepEqual(ids(), original);
    await press('s');
    await press('ArrowUp');
    savedOrder = ids();
    assert.equal(savedOrder.at(-1), garment);
    assert.deepEqual(current().hud.clock, initial.hud.clock);
    const exit = await press('Escape');
    assert.equal(exit.mode, 'move');
    assert.equal(exit.hud.clock.second, initial.hud.clock.second + 1);
    await page.setViewportSize(viewport);
    await quit();
    await stop(false);
    assert.match(load(save).actions, /\{armor-layers:/);
  });
  await withServer(browser, dir, [...args, '--load', save], async ({ context, origin, stop }) => {
    const player = await visit(context, origin);
    await player.ready('Sky');
    const { ids, press, examine } = controls(player);
    await examine();
    assert.deepEqual(ids(), savedOrder);
    await press('Escape');
    await player.quit();
    await stop(false);
  });
}

// Pick an armed profession and a location with multiple visible targets
// through the normal character editor. No inventory fixtures are needed.
async function targeting(browser, dir) {
  const save = join(dir, manual);
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', '42', '--save', save];
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, messages, quit } = await visit(context, origin);
    await opening(page, 'en');
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-scenario').click();
    await page.locator('[data-id=surrounded] .cg-pick').click();
    await page.selectOption('#cg-location', 'sloc_cemetery');
    await page.locator('#cg-tab-profession').click();
    await page.locator('[data-id=marsoc] .cg-pick').click();
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Sky');
    await page.locator('#cg-next:enabled').click();
    await ready('Sky');
    await checkBnTarget(page, messages);
    await quit();
    await stop(false);
    assert.equal(load(save).character.profession, 'marsoc');
  }, { hasTouch: true });
}

// A medical resident has actual BN bandages. Open the healthy shelter
// survivor's body window through a physical item and cancel it without
// consuming a single dose or recording a treatment.
async function examinePatient(browser, dir) {
  const save = join(dir, manual);
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', '42', '--save', save];
  await withServer(browser, dir, args, async ({ context, origin, stop }) => {
    const { page, ready, messages, quit } = await visit(context, origin);
    await opening(page, 'en');
    await page.keyboard.press('u');
    await page.locator('[data-id=free] .cg-pick').click();
    await page.locator('#cg-tab-scenario').click();
    await page.selectOption('#cg-location', 'sloc_shelter');
    await page.locator('#cg-tab-profession').click();
    await page.locator('[data-id=medic] .cg-pick').click();
    await page.locator('#cg-tab-overview').click();
    await page.fill('#cg-name', 'Sky');
    await page.locator('#cg-next:enabled').click();
    const initial = await ready('Sky');
    const step = async input => {
      const count = messages.length;
      if (typeof input === 'string') await page.keyboard.press(input);
      else await input();
      await waitFor(() => messages.length > count, 'patient menu ' + input);
      const { snapshot, reply } = messages.at(-1);
      assert.notEqual(reply, 'refused');
      assert.equal(snapshot.action, initial.action);
      assert.deepEqual(snapshot.hud.clock, initial.hud.clock);
      return snapshot;
    };
    for (const method of ['click', 'shortcut']) {
      await step('e');
      await step('7');
      const items = await step('i');
      assert.equal(items.list.title, 'Use which item?');
      const bandage = items.list.rows.find(row => /bandage/i.test(row.cells[0]));
      assert(bandage?.shortcut);
      assert.equal(typeof bandage.id, 'string');
      const button = page.locator('#list-modal .list-row[data-row-id="' + bandage.id + '"]');
      const body = await step(method === 'click' ? () => button.click() : bandage.shortcut);
      assert.equal(body.list.title, 'No limb would benefit from it.');
      assert.deepEqual(body.list.rows.slice(0, 6).map(row => row.cells[0]),
        ['Head', 'Torso', 'L arm', 'R arm', 'L leg', 'R leg']);
      assert.deepEqual(body.list.rows.filter(row => row.enabled).map(row => row.shortcut), ['q']);
      assert.equal((await step(method === 'click' ? 'q' : 'Escape')).mode, 'move');
    }
    await quit();
    await stop(false);
    const game = load(save);
    assert.equal(game.character.profession, 'medic');
    assert.doesNotMatch(game.actions, /\{examine:/);
  });
}

// A BN map with a visible, disabled turret isolates proximity from damage.
async function importedWait(browser, dir) {
  const save = join(dir, 'bn', 'test.sav');
  const maps = join(dir, 'bn', 'maps', '0.0.0');
  mkdirSync(maps, { recursive: true });
  const world = {
    turn: 43200,
    player: {
      name: 'Rowan', abs_pos: [2, 2, 0], str_max: 8, dex_max: 8, int_max: 8, per_max: 8,
      stamina: 8000, worn: [{ typeid: 'wristwatch' }],
    },
    active_monsters: [{
      typeid: 'mon_turret_light', pos_abs: [3, 2, 0], hp: 15,
      special_attacks: { gun: { enabled: false, cooldown: 0 } },
    }],
  };
  writeFileSync(save, '# version 30\n' + JSON.stringify(world));
  writeFileSync(join(maps, '0.0.0.map'), JSON.stringify([
    { version: 30, coordinates: [0, 0, 0], terrain: [['t_floor', 144]] },
  ]));
  const args = ['--web', '127.0.0.1:0', '--lang', 'en', '--seed', '42', '--import-bn-world', save];
  await withServer(browser, dir, args, async ({ context, origin }) => {
    const { page, messages, errors } = await visit(context, origin);
    await waitFor(() => messages.at(-1)?.snapshot.hud?.clock, 'imported clock');
    await checkImportedWait(page, messages);
    assert.deepEqual(errors, []);
  });
}

await withBrowsers(async (browser, name) => {
  for (const test of [lobby, solo, playNow, guestRoll, touchNeighbors, crossMapBoundary, modSettings, targeting, dialogue, examinePatient, companionArmor, importedWait]) {
    const dir = mkdtempSync(join(tmpdir(), 'crt-creation-'));
    try {
      await test(browser, dir);
      console.log('PASS', name, test.name, 'character creation, play and reload');
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});
