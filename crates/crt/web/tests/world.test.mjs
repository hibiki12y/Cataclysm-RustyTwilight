import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { creationFetch } from '../creation.js';
import { indexCatalog, keepValid, newDraft } from '../creation-model.js';
import {
  addMod, blockedMod, changedOptions, creationRules, fixedOption, indexMods, listMods, loadMods, modCount, moveMod, nameProblem, needsOf,
  newWorld, optionValue, parseOption, putWorld, readWorlds, removeMod, restoreMods, restoreOptions, restoreWorld, stepOption, usableWorld,
  usesDefaultMods, withOption, worldError,
} from '../world-model.js';

const both = (text) => ({ ko: text, en: text });
const mod = (id, dependencies = ['bn'], more = {}) => ({
  id, name: both(id.toUpperCase()), description: both('about ' + id), category: 'content', category_name: both('CONTENT'),
  tab: 'default', authors: [], maintainers: [], version: '', dependencies, conflicts: [], core: false, obsolete: false,
  blocked: null, lacks: null, ...more,
});
const index = indexMods({
  open: true, defaults: ['bn'],
  mods: [
    mod('bn', [], { core: true }), mod('other', [], { core: true }),
    mod('ammo'), mod('guns', ['bn', 'ammo']), mod('war', ['guns', 'ammo']),
    mod('calm', ['bn'], { conflicts: ['guns'], tab: 'balance' }),
    mod('old', ['bn'], { obsolete: true }), mod('lua', ['bn'], { blocked: both('scripts') }), mod('needs_lua', ['lua']),
    mod('orphan', ['nowhere']), mod('a', ['b']), mod('b', ['a']),
  ],
});

// What: the list of mods follows BN's mod_ui. Why: the page answers at once,
// but the server refuses a list in a wrong order, so both must agree. How: add,
// move and remove mods that need each other and look at the whole list.
test('mods bring what they need, stay behind it and leave with it', () => {
  assert.deepEqual(needsOf(index, 'war'), ['bn', 'ammo', 'guns']);
  let list = addMod(index, ['bn'], 'war').list;
  assert.deepEqual(list, ['bn', 'ammo', 'guns', 'war']);
  assert(addMod(index, list, 'war').error);
  assert.match(moveMod(index, list, 'war', -1).error.en, /WAR \[war\] has to come after GUNS/);
  assert(moveMod(index, list, 'ammo', -1).error, 'the core stays first');
  assert(moveMod(index, list, 'war', 1).error, 'the last one stays last');
  const loose = addMod(index, ['bn', 'ammo'], 'other').list;
  assert.deepEqual(loose, ['other'], 'a new core takes the place of the old one and of all that needs it');
  assert.deepEqual(removeMod(index, list, 'ammo'), { list: ['bn'], removed: ['ammo', 'guns', 'war'] });
  list = [...addMod(index, ['bn'], 'ammo').list, 'calm'];
  assert.deepEqual(moveMod(index, list, 'calm', -1).list, ['bn', 'calm', 'ammo']);
  assert.deepEqual(list, ['bn', 'ammo', 'calm'], 'the list before is not changed');
  assert.equal(modCount(index, list), 2);
});

// What: mods that cannot be used are refused with the reason. Why: the server
// would refuse them after the wait for the load. How: try a conflict in both
// directions, a missing mod, a cycle, and a script mod behind another mod.
test('mods that exclude each other, lack a mod or need scripts are refused', () => {
  assert.match(addMod(index, ['bn', 'calm'], 'war').error.en, /GUNS \[guns\] conflicts with CALM/);
  assert.match(addMod(index, ['bn', 'ammo', 'guns'], 'calm').error.en, /CALM \[calm\] conflicts with GUNS/);
  assert.match(blockedMod(index, 'orphan').en, /nowhere/);
  assert.match(blockedMod(index, 'a').en, /itself/);
  assert.equal(addMod(index, ['bn'], 'needs_lua').error.en, 'scripts');
  assert.equal(blockedMod(index, 'guns'), null);
});

// What: the left list shows one tab, and a search looks through all of them.
// Why: BN hides obsolete mods, and nobody knows the tab of a mod by heart.
test('the list shows a tab, a search shows every tab, and obsolete mods wait for their switch', () => {
  const ids = (options) => listMods(index, options).map(({ id }) => id);
  assert.deepEqual(ids({ tab: 'balance' }), ['calm']);
  assert.deepEqual(ids({ tab: 'balance', query: ' GUN' }), ['guns']);
  assert.deepEqual(ids({ tab: 'default', query: 'about calm' }), ['calm']);
  assert(!ids({ tab: 'default' }).includes('old'));
  assert(ids({ tab: 'default', obsolete: true }).includes('old'));
});

// What: a stored list keeps what this server still has. Why: a browser can hold
// lists from before a change of the mods, or anything else. How: restore a list
// with unknown, blocked, repeated and wrong entries.
test('a stored list of mods keeps what can still be loaded', () => {
  assert.deepEqual(restoreMods(index, ['bn', 'guns', 'gone', 'lua', 'guns', 7]), { list: ['bn', 'ammo', 'guns'], lost: ['gone', 'lua'] });
  assert.deepEqual(restoreMods(index, 'guns').list, ['bn']);
  assert(usesDefaultMods(index, newWorld(index)));
  assert.throws(() => indexMods({}), /mods/);
  assert.equal(indexMods({ open: false, defaults: ['bn'], mods: [] }).open, false);
});

// What: a character keeps what the new mods still offer. Why: a player goes
// back and changes the mods, and the rest of the work must not be lost. How: fit
// a character with things of a mod to a catalog without them.
test('a character moves to other mods without the things that are gone', () => {
  const rows = (...ids) => ids.map((id) => ({ id, name: id.toUpperCase(), points: 0 }));
  const core = {
    scenarios: [{ id: 'evacuee', professions: ['unemployed', 'cook'], locations: ['shelter'] },
      { id: 'missed', professions: ['cook', 'pilot'], locations: ['park'] }],
    professions: rows('unemployed', 'cook', 'pilot'), traits: rows('QUICK'), skills: rows('melee'), locations: rows('shelter', 'park'),
  };
  const modded = indexCatalog({
    ...core,
    scenarios: [...core.scenarios, { id: 'castle', name: 'CASTLE', professions: ['mage', 'pilot'], locations: ['shelter'] }],
    professions: [...core.professions, ...rows('mage')], traits: rows('QUICK', 'MANA'), skills: rows('melee', 'magic'),
    bionics: rows('orb'),
  });
  const o = newDraft(modded, 'Lee', '1').character;
  Object.assign(o, {
    scenario: 'castle', profession: 'mage', traits: ['QUICK', 'MANA'], bionics: ['orb'], skills: { melee: 3, magic: 2 },
    stats: { ...o.stats, strength: 11 }, styles: { MANA: 'style' },
  });
  const plain = indexCatalog(core);
  assert.deepEqual(keepValid(plain, o, modded), ['CASTLE', 'MAGE', 'MANA', 'ORB', 'MAGIC']);
  assert.deepEqual([o.scenario, o.profession, o.location, o.name, o.stats.strength], ['evacuee', 'unemployed', 'shelter', 'Lee', 11]);
  assert.deepEqual([o.traits, o.bionics, o.skills, o.styles], [['QUICK'], [], { melee: 3 }, {}]);
  assert.deepEqual(keepValid(plain, o, modded), [], 'a second look finds nothing more');
  Object.assign(o, { scenario: 'castle', profession: 'pilot' });
  assert.deepEqual(keepValid(plain, o, modded), ['CASTLE']);
  assert.deepEqual([o.scenario, o.profession], ['missed', 'pilot'], 'the job outlives its scenario');
});

// What: the page asks until the mods are there and tells how many come first.
// Why: a load takes seconds and others may wait too. How: answer twice with a
// queue and then with the address, and once with each kind of refusal.
test('loading mods asks again until they are ready and passes refusals on', async (t) => {
  const { fetch } = globalThis;
  t.after(() => Object.assign(globalThis, { fetch }));
  const answers = [[202, { ok: true, ready: false, ahead: 2 }], [202, { ok: true, ready: false, ahead: 0 }], [200, { ok: true, ready: true, key: 'k' }]];
  const sent = [];
  globalThis.fetch = async (url, init) => {
    sent.push([url, JSON.parse(init.body)]);
    const [status, body] = answers.shift();
    return { ok: status < 300, status, json: async () => body };
  };
  const ahead = [];
  assert.equal(await loadMods(['bn', 'guns'], { user: 'lee', onWait: (n) => ahead.push(n), pause: 0 }), 'k');
  assert.deepEqual(ahead, [2, 0]);
  assert.deepEqual(sent[2], ['/api/lobby/mods', { mods: ['bn', 'guns'], expected_user: 'lee' }]);
  answers.push([503, { ok: false, error: 'mods_full', wait: 200 }]);
  const refused = await loadMods(['bn'], { pause: 0 }).catch((error) => error);
  assert.match(worldError(refused.answer, 'en'), /about 4 minutes/);
  answers.push([401, {}]);
  await assert.rejects(loadMods(['bn'], { pause: 0 }), /auth/);
  const gone = new AbortController();
  answers.push([202, { ok: true, ready: false, ahead: 0 }]);
  await assert.rejects(loadMods(['bn'], { pause: 0, signal: gone.signal, onWait: () => gone.abort() }), { name: 'AbortError' });
  assert.deepEqual(answers, []);
});

// What: a character goes on after the server has put its mods away. Why: that
// happens to a player who takes a long break in the middle. How: answer the
// first request with "unloaded" and look for one load and a second request.
test('a character whose mods were unloaded loads them once more', async (t) => {
  const { fetch } = globalThis;
  t.after(() => Object.assign(globalThis, { fetch }));
  const urls = [];
  globalThis.fetch = async (url) => {
    urls.push(url);
    return { status: urls.length === 1 ? 409 : 200 };
  };
  let loads = 0;
  const world = { key: 'k', reload: async () => { loads += 1; } };
  assert.equal((await creationFetch('/api/creation', 'ko', world)).status, 200);
  assert.deepEqual(urls, ['/api/creation?lang=ko&mods=k', '/api/creation?lang=ko&mods=k']);
  await creationFetch('/api/creation', 'en', { key: null });
  assert.equal(urls.at(-1), '/api/creation?lang=en', 'the mods of the server need no address');
  assert.equal(loads, 1);
});

// What: every refusal of the server has words in both languages. Why: an
// unknown code shows as "cannot reach the server". How: read the codes from the
// Rust sources and ask for their text.
test('each refusal of the server is explained in both languages', () => {
  const folder = new URL('../../src/web/lobby/', import.meta.url);
  const text = ['worlds.rs', 'packs.rs', 'mod.rs'].map((file) => fs.readFileSync(new URL(file, folder), 'utf8')).join('');
  const codes = new Set(text.match(/"mods_[a-z_]+"/g).map((code) => code.slice(1, -1)));
  assert(codes.size >= 10);
  for (const error of codes) {
    for (const lang of ['ko', 'en']) assert(worldError({ error, mods: ['x'] }, lang), error);
  }
  assert.equal(worldError({ error: 'lobby_full' }, 'en'), null);
  assert.equal(worldError(undefined, 'en'), null);
});

const row = (id, kind, more = {}) => ({ id, section: 0, group: null, name: { ko: id, en: id }, description: { ko: '', en: '' }, kind, choices: [],
  default: 1, requires: null, fixed: null, ...more });
const cities = row('CITY_SIZE', { type: 'int', min: 0, max: 16, percent: false }, { default: 8 });
const loot = row('ITEM_SPAWNRATE', { type: 'float', min: 0.01, max: 10, step: 0.01 });
const pools = row('CHARACTER_POINT_POOLS', { type: 'choice' }, { default: 'any',
  choices: ['any', 'multi_pool', 'no_freeform'].map((id) => ({ id, name: { ko: id, en: id } })) });
const ages = row('ENFORCE_PROFESSION_AGE_RANGE', { type: 'bool' }, { default: true });
const optionIndex = () => indexMods({ ok: true, open: true, defaults: ['bn'], options: [cities, loot, pools, ages],
  mods: [mod('bn', [], { core: true }), mod('wild', ['bn'], { fixes: { CITY_SIZE: 0 } }), mod('dense', ['bn'], { fixes: { CITY_SIZE: 12 } })] });

// A world sends only what differs from BN, so a value that returns to its
// default must leave no trace. Values stay in their range, and each kind of
// option steps in its own way.
test('an option steps in its range and its default leaves no trace', () => {
  const index = optionIndex();
  let options = withOption(index, {}, 'CITY_SIZE', 99);
  assert.deepEqual(options, { CITY_SIZE: 16 });
  options = withOption(index, options, 'CITY_SIZE', 8);
  assert.deepEqual(options, {});
  assert.deepEqual(withOption(index, {}, 'CITY_SIZE', '3'), {});
  assert.equal(stepOption(loot, 0.29, 1), 0.3);
  assert.equal(stepOption(loot, 0.01, -1), 0.01);
  assert.equal(stepOption(pools, 'any', -1), 'no_freeform');
  assert.equal(stepOption(ages, true, 1), false);
  assert.equal(parseOption(loot, ' 2,5 '), 2.5);
  for (const text of ['', '-1', '11', '1e1', 'x', '0x1']) assert.equal(parseOption(loot, text), null, text);
  assert.equal(parseOption(cities, '1.5'), null);
});

// A mod can set an option above every choice, and the last one in the order
// wins. The choice of the player must stay for when the mod leaves again, but
// must not be sent or shown as changed meanwhile.
test('a mod fixes an option above the choice of the player', () => {
  const index = optionIndex();
  const world = { ...newWorld(index), options: { CITY_SIZE: 3 } };
  assert.deepEqual(changedOptions(index, world), ['CITY_SIZE']);
  world.mods = ['bn', 'dense', 'wild'];
  assert.deepEqual(fixedOption(index, world, 'CITY_SIZE'), { by: 'wild', value: 0 });
  assert.equal(optionValue(index, world, 'CITY_SIZE'), 0);
  assert.deepEqual(changedOptions(index, world), []);
  world.mods = ['bn'];
  assert.equal(optionValue(index, world, 'CITY_SIZE'), 3);
});

// Some options decide what a character can choose. The address of that data
// names them in one spelling, which the server checks. A mod that fixes one
// already is part of the loaded data, but asking for it again does no harm.
test('the address of the character names the options that count for it', () => {
  const index = optionIndex();
  const rules = (options) => creationRules(index, { ...newWorld(index), options });
  assert.equal(rules({}), '');
  assert.equal(rules({ CITY_SIZE: 3, ITEM_SPAWNRATE: 2 }), '');
  assert.equal(rules({ CITY_SIZE: 0, CHARACTER_POINT_POOLS: 'no_freeform', ENFORCE_PROFESSION_AGE_RANGE: false }), 'cna');
});

// The server refuses the same names, but only after the whole character is
// made, so the page has to know them. Try each kind of bad name.
test('a world name follows the rules of the server', () => {
  for (const name of ['', '  ', '새 터전', 'a'.repeat(32), '🌲'.repeat(32), ' trimmed ']) assert.equal(nameProblem(name), null, name);
  for (const name of ['a'.repeat(33), 'save', 'TUTORIAL', 'a\u202eb', 'a\nb']) assert.ok(nameProblem(name).ko, name);
});

// Stored options can come from an older server or from a broken storage. Keep
// what still fits and drop the rest without an error.
test('stored options keep what the server still knows', () => {
  const index = optionIndex();
  assert.deepEqual(restoreOptions(index, { CITY_SIZE: 40, GONE: 1, CHARACTER_POINT_POOLS: 'old', ENFORCE_PROFESSION_AGE_RANGE: false }),
    { CITY_SIZE: 16, ENFORCE_PROFESSION_AGE_RANGE: false });
  for (const bad of [null, 'x', undefined]) assert.deepEqual(restoreOptions(index, bad), {});
});

// A player keeps worlds in the browser. Saving under the same name replaces
// the old one, and a server with other mods must say which ones it left out.
test('stored worlds are replaced by name and lose only what is gone', () => {
  const index = optionIndex();
  const world = { ...newWorld(index), mods: ['bn', 'wild'], options: { ITEM_SPAWNRATE: 0.5 } };
  let saved = putWorld(readWorlds(null), world, 'A');
  saved = putWorld(saved, newWorld(index), 'B');
  saved = putWorld(saved, { ...world, mods: ['bn', 'gone', 'wild'] }, 'A');
  assert.deepEqual(saved.map(({ name }) => name), ['A', 'B']);
  const [first] = readWorlds(JSON.stringify(saved));
  assert.deepEqual(restoreWorld(index, first), { world: { name: 'A', mods: ['bn', 'wild'], options: { ITEM_SPAWNRATE: 0.5 } }, lost: ['gone'] });
  for (const text of ['{}', 'x', '"a"']) assert.throws(() => readWorlds(text), text);
  assert.deepEqual([null, 1, {}, { name: 1, mods: [] }, { name: 'x' }, first].map(usableWorld), [false, false, false, false, false, true]);
});
