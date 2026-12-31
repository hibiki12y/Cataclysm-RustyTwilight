import assert from 'node:assert/strict';
import test from 'node:test';
import {
  ageRange, availablePools, builtInBionics, creationError, description, displayName, filterRows, getPool, indexCatalog, purchasableIds,
  newDraft, normalize, replaceConflictingPerk, restorePreset, rollCharacter, rollLocation, rollTraits, selectScenario, setPool, skillProgress, sortedChoices, stepSkill, stepStat, stepsFor, validHeight, validName, validSeed,
} from '../creation-model.js';
import { CharacterCreator, formatStartingSpells, scenarioConditions } from '../creation.js';

const catalog = indexCatalog({
  scenarios: [
    { id: 'evacuee', points: 0, professions: ['student', 'unemployed'], locations: ['shelter'] },
    { id: 'missed', points: -1, professions: ['student', 'unemployed'], locations: ['park', 'bank'] },
    { id: 'flight', points: 1, professions: ['captain', 'pilot'], locations: ['field', 'park'] },
  ],
  professions: [
    { id: 'student', points: -1, age: { min: 16, max: 18 } },
    { id: 'unemployed', points: 0 },
    { id: 'captain', points: 12 },
    { id: 'pilot', points: 2, age: { min: 24, max: 42 } },
  ],
  bionics: [{ id: 'bio_power_storage' }],
  traits: [{ id: 'MYOPIC' }],
  skills: ['melee', 'rifle', 'survival', 'cooking', 'speech'].map((id) => ({ id })),
  locations: ['shelter', 'bank', 'park', 'field'].map((id) => ({ id })),
});

const training = indexCatalog({
  scenarios: ['evacuee', 'missed'].map((id) => ({
    id, points: 0, professions: ['unemployed', 'boxer'], locations: ['shelter'], locked: [],
  })),
  professions: [
    { id: 'unemployed', points: 0, locked: [] },
    { id: 'boxer', points: 2, locked: ['PROF_BOXER'] },
  ],
  traits: [{ id: 'MARTIAL_ARTS2' }, { id: 'PROF_BOXER' }, { id: 'MARTIAL_ARTS' }],
  skills: [{ id: 'unarmed' }],
  locations: [{ id: 'shelter' }],
});

test('a new draft uses BN defaults and exactly one point mode', () => {
  const draft = newDraft(catalog, '서윤', '18446744073709551615');
  const options = draft.character;
  assert.equal(draft.seed, '18446744073709551615');
  assert.equal(options.scenario, 'evacuee');
  assert.equal(options.profession, 'unemployed');
  assert.equal(options.location, 'shelter');
  assert.equal(getPool(options), 'multiple');
  for (const pool of ['single', 'free', 'multiple']) {
    setPool(options, pool);
    assert.equal(getPool(options), pool);
    assert(!(options.single_pool && options.freeform));
  }
  assert.throws(() => indexCatalog({}), /catalog/);
});

test('a world can restrict point modes without overwriting an unavailable preset', () => {
  const named = (source) => availablePools(source).map(([id]) => id);
  const saved = newDraft(catalog, 'Min', '42').character;
  const rules = { ...catalog.rules, freeform: false };
  const limited = { ...catalog, rules };
  assert.deepEqual(named(catalog), ['multiple', 'single', 'free']);
  assert.deepEqual(named(limited), ['multiple', 'single']);
  setPool(saved, 'free');
  assert.equal(restorePreset(limited, saved, '0'), null);
  assert.deepEqual(restorePreset(catalog, saved, '0').character, saved);
  setPool(saved, 'single');
  assert.deepEqual(restorePreset(limited, saved, '0').character, saved);
  rules.single_pool = false;
  assert.deepEqual(named(limited), ['multiple']);
  assert.equal(restorePreset(limited, saved, '0'), null);
  setPool(saved, 'multiple');
  assert.deepEqual(restorePreset(limited, saved, '0').character, saved);
});

test('a world without cities or profession age limits uses the first available scenario and standard ages', () => {
  const rural = indexCatalog({
    rules: { ...catalog.rules, enforce_profession_age: false },
    scenarios: [catalog.scenarios.get('missed')],
    professions: [{ id: 'student', points: -1, age: null }, catalog.professions.get('unemployed')],
    traits: [...catalog.traits.values()], locations: [...catalog.locations.values()], skills: [...catalog.skills.values()],
  });
  const draft = newDraft(rural, 'Min', '42');
  assert.equal(draft.character.scenario, 'missed');
  Object.assign(draft.character, { profession: 'student', age: 30 });
  normalize(rural, draft.character);
  assert.equal(draft.character.age, 30);
  assert.equal(restorePreset(rural, newDraft(catalog, 'Min', '42').character, '0'), null);
});

test('random rolls respect separate stat funds, a zero trait limit and a costly fixed scenario', () => {
  const rules = { ...catalog.rules, initial: { stats: 0, traits: 2, skills: 2 }, trait_limit: 0 };
  const traits = new Map([['pro', { id: 'pro', points: 1, random: true }], ['con', { id: 'con', points: -1, random: true }]]);
  const local = { ...catalog, rules, traits };
  const draft = newDraft(local, 'Min', '42');
  const o = draft.character;
  rollCharacter(local, draft, true, () => 0);
  assert.deepEqual(Object.values(o.stats), [8, 8, 8, 8]);
  assert.equal(Object.keys(o.skills).length, 4);
  setPool(o, 'single');
  rollCharacter(local, draft, true, () => 0);
  assert.deepEqual(Object.values(o.stats), [10, 8, 8, 8]);
  assert.equal(Object.keys(o.skills).length, 2);
  const preview = { advantages: 0, disadvantages: 0, available_traits: ['pro', 'con'] };
  assert.deepEqual(rollTraits(local, preview), []);
  rules.trait_limit = 1;
  assert.deepEqual(rollTraits(local, preview), ['con', 'pro']);
  assert.deepEqual(rollTraits(local, { ...preview, advantages: 1 }), []);
  rules.initial = { stats: 0, traits: 0, skills: 0 };
  setPool(o, 'multiple');
  selectScenario(local, o, 'flight', () => 0);
  rollCharacter(local, draft, true, () => 0);
  assert.deepEqual([o.scenario, o.profession], ['flight', 'pilot']);
  assert.deepEqual(Object.values(o.stats), [5, 8, 8, 8]);
  assert.deepEqual(o.skills, {});
  // A zero-point world can roll the paid scenario without pinning it.
  selectScenario(local, o, 'evacuee');
  rollCharacter(local, draft, false, () => 0.99);
  assert.deepEqual([o.scenario, o.profession], ['flight', 'pilot']);
  assert.deepEqual(Object.values(o.stats), [8, 8, 8, 5]);
});

test('normalizing a draft retains possible selections and clamps age only when needed', () => {
  const { character: o } = newDraft(catalog, 'Min', '42');
  assert.deepEqual(ageRange(catalog.professions.get('unemployed')), { min: 16, max: 55 });
  Object.assign(o, { profession: 'student', age: 50, scenario: 'missed', location: 'park' });
  normalize(catalog, o);
  assert.deepEqual([o.age, o.profession, o.location], [18, 'student', 'park']);
  o.scenario = 'flight';
  normalize(catalog, o);
  assert.deepEqual([o.age, o.profession, o.location], [24, 'pilot', 'park']);
  o.scenario = 'evacuee';
  normalize(catalog, o);
  assert.deepEqual([o.age, o.profession, o.location], [24, 'unemployed', 'shelter']);
});

test('changing scenarios resets even a permitted job and preserves the survivor and hair', () => {
  const choices = { ...catalog, traits: new Map([...catalog.traits, ['hair_long', { hair: true }]]) };
  const o = newDraft(choices, '윤', '42').character;
  Object.assign(o, { profession: 'student', female: true, height_cm: 160, age: 18, single_pool: true,
    traits: ['MYOPIC', 'hair_long'], bionics: ['bio_power_storage'], skills: { melee: 2 } });
  stepStat(o, 'strength', 1);
  selectScenario(choices, o, 'evacuee');
  assert.equal(o.stats.strength, 9);
  selectScenario(choices, o, 'missed', () => 0.8);
  assert.deepEqual([o.profession, o.location, o.age], ['unemployed', 'bank', null]);
  assert.deepEqual([o.name, o.female, o.height_cm, getPool(o)], ['윤', true, 160, 'single']);
  assert.deepEqual([o.stats.strength, o.skills, o.traits, o.bionics], [8, {}, ['hair_long'], []]);
});

test('repeated location slots affect rolls while the menu and presets keep one choice', () => {
  const scene = { ...catalog.scenarios.get('missed'), locations: ['park', 'bank', 'field'],
    weighted_locations: ['park', 'bank', 'park', 'field'] };
  const local = { ...catalog, scenarios: new Map(catalog.scenarios).set(scene.id, scene) };
  const draft = newDraft(local, 'Lee', '42');
  selectScenario(local, draft.character, scene.id, () => 0.6);
  assert.equal(draft.character.location, 'park');
  for (const [index, id] of scene.weighted_locations.entries()) {
    rollCharacter(local, draft, true, () => (index + 0.5) / scene.weighted_locations.length);
    assert.equal(draft.character.location, id);
  }
  assert.deepEqual(scene.locations, ['park', 'bank', 'field']);
  assert.equal(rollLocation(scene, 'bank', () => 0.55), 'park');
  assert.equal(rollLocation(scene, 'park', () => 0.55), 'field');
  assert.equal(rollLocation(catalog.scenarios.get('missed'), null, () => 0.6), 'bank');
  assert.equal(rollLocation(catalog.scenarios.get('evacuee'), 'shelter'), 'shelter');
  draft.character.location = 'bank';
  assert.equal(restorePreset(local, draft.character, '19').character.location, 'bank');
});

test('preview, launch, and retry send the same rolled or explicitly selected location', async () => {
  const submissions = [];
  const creator = Object.assign(Object.create(CharacterCreator.prototype), {
    catalog, draft: newDraft(catalog, 'Lee', '42'), dialog: { setAttribute() {}, removeAttribute() {} },
    tabs: {}, body: {}, status() {}, onPlay(draft) { submissions.push(draft.character.location); },
  });
  selectScenario(catalog, creator.o, 'missed', () => 0.9);
  for (const id of ['bank', 'park']) {
    if (id === 'park') creator.o.location = id;
    assert.equal(creator.previewDraft().character.location, id);
    await creator.launch();
    await creator.launch();
  }
  assert.deepEqual(submissions, ['bank', 'bank', 'park', 'park']);
});

test('skill levels skip one in both directions and stat bounds have no wraparound', () => {
  const o = newDraft(catalog, 'Robin', '5').character;
  for (const expected of [2, 3, 4, 5, 6, 7, 8, 9, 10, 10]) {
    stepSkill(o, 'melee', 1);
    assert.equal(o.skills.melee, expected);
  }
  for (const expected of [9, 8, 7, 6, 5, 4, 3, 2, undefined, undefined]) {
    stepSkill(o, 'melee', -1);
    assert.equal(o.skills.melee, expected);
  }
  assert.deepEqual(o.skills, {});
  for (let i = 0; i < 22; i++) stepStat(o, 'strength', 1);
  assert.equal(o.stats.strength, 20);
  for (let i = 0; i < 22; i++) stepStat(o, 'strength', -1);
  assert.equal(o.stats.strength, 4);
});

test('preset loading gives each character a fresh seed and discards stale fields', () => {
  const saved = newDraft(catalog, ' 박이현 ', '42').character;
  Object.assign(saved, {
    stale: true, map_start: true, height_cm: 168, bionics: ['bio_power_storage', 'unknown'], location: 'field', traits: ['gone', 'MYOPIC'],
    skills: { cooking: 2, speech: 1, future: 9, survival: 11 }, freeform: true,
  });
  const next = restorePreset(catalog, saved, '95');
  assert.equal(next.seed, '95');
  assert.equal(next.character.name, '박이현');
  assert.deepEqual(next.character.traits, ['MYOPIC']);
  assert.deepEqual(next.character.bionics, ['bio_power_storage']);
  assert.equal(next.character.height_cm, 168);
  assert.deepEqual(next.character.skills, { cooking: 2 });
  assert.equal(next.character.location, 'shelter');
  assert.equal(next.character.map_start, undefined);
  assert.equal(next.character.stale, undefined);
  assert.equal(getPool(next.character), 'free');
  assert.equal(restorePreset(catalog, { ...saved, profession: 'pilot' }, '1'), null);
  assert.equal(restorePreset(catalog, { ...saved, stats: {} }, '1'), null);
  assert.equal(restorePreset(catalog, null, '1'), null);
});

test('presets keep both purchased and profession styles without making locked training a purchase', () => {
  const saved = newDraft(training, 'Lee', '42').character;
  assert.deepEqual(saved.styles, {});
  saved.profession = 'boxer';
  saved.traits = ['MARTIAL_ARTS2'];
  saved.styles = {
    PROF_BOXER: 'style_boxing', MARTIAL_ARTS2: 'style_capoeira',
    removed_trait: 'style_karate', MARTIAL_ARTS: ['style_judo'],
  };
  const restored = restorePreset(training, saved, '43').character;
  assert.deepEqual(restored.traits, ['MARTIAL_ARTS2']);
  assert.deepEqual(restored.styles, { PROF_BOXER: 'style_boxing', MARTIAL_ARTS2: 'style_capoeira' });
  restored.styles.MARTIAL_ARTS2 = 'style_wingchun';
  assert.equal(saved.styles.MARTIAL_ARTS2, 'style_capoeira');
  delete saved.styles;
  assert.deepEqual(restorePreset(training, saved, '44').character.styles, {});
});

test('changing scenarios or rerolling clears training while revisiting the same scenario keeps it', () => {
  const draft = newDraft(training, 'Lee', '42');
  const options = draft.character;
  options.traits = ['MARTIAL_ARTS2'];
  options.styles.MARTIAL_ARTS2 = 'style_capoeira';
  selectScenario(training, options, 'evacuee');
  assert.equal(options.styles.MARTIAL_ARTS2, 'style_capoeira');
  selectScenario(training, options, 'missed', () => 0);
  assert.deepEqual(options.styles, {});
  for (const sameScenario of [true, false]) {
    options.profession = 'boxer';
    options.styles.PROF_BOXER = 'style_boxing';
    rollCharacter(training, draft, sameScenario, () => 0);
    assert.equal(options.profession, 'unemployed');
    assert.deepEqual(options.styles, {});
  }
});

test('the editor applies the server’s replacement for overlapping training and drops removed grants', async (t) => {
  const creator = Object.assign(Object.create(CharacterCreator.prototype), {
    catalog: training, draft: newDraft(training, 'Lee', '42'), lang: 'en', request: 0,
    renderList() {}, details() {},
  });
  creator.tabs = { childElementCount: creator.steps.length };
  creator.o.traits = ['MARTIAL_ARTS2'];
  creator.o.styles.MARTIAL_ARTS2 = 'style_boxing';
  // Only the server decides which remaining style the additional training teaches.
  const boxing = { grant: 'PROF_BOXER', selected: 'style_boxing' };
  const classes = { grant: 'MARTIAL_ARTS2', selected: 'style_krav_maga' };
  let preview, submitted;
  t.mock.method(globalThis, 'fetch', async (_url, { body }) => {
    submitted = JSON.parse(body).character;
    return { ok: true, json: async () => preview };
  });
  async function pick(step, id, traits, styles) {
    creator.step = step;
    preview = { traits, styles, bionics: [] };
    await new Promise((resolve) => {
      creator.status = () => { if (!creator.pending) resolve(); };
      creator.pick(id);
    });
    assert.equal(creator.error, '');
    assert.deepEqual(submitted.traits, traits);
    if (step === 'profession') assert.equal(submitted.profession, id);
  }
  await pick('profession', 'boxer', ['MARTIAL_ARTS2'], [classes, boxing]);
  assert.deepEqual(submitted.styles, { MARTIAL_ARTS2: 'style_boxing' });
  assert.deepEqual(creator.o.styles, { MARTIAL_ARTS2: 'style_krav_maga', PROF_BOXER: 'style_boxing' });
  await pick('traits', 'MARTIAL_ARTS2', [], [boxing]);
  assert.deepEqual(creator.o.styles, { PROF_BOXER: 'style_boxing' });
  await pick('profession', 'unemployed', [], []);
  assert.deepEqual(creator.o.styles, {});
});

test('random creation and a scenario reroll always offer a valid location and job', () => {
  const draft = newDraft(catalog, 'Lee', '2');
  for (const fraction of [0, 0.31, 0.6, 0.99]) {
    rollCharacter(catalog, draft, false, () => fraction);
    const o = draft.character;
    const scene = catalog.scenarios.get(o.scenario);
    assert(scene.professions.includes(o.profession) && scene.locations.includes(o.location));
    assert.notEqual(o.profession, 'captain');
    assert.equal(o.age, null);
    assert(validHeight(o.height_cm));
    assert(Object.values(o.stats).every((v) => v >= 8 && v <= 14));
    assert(Object.values(o.skills).every((v) => v === 2));
    rollCharacter(catalog, draft, true, () => 0);
    assert.equal(o.scenario, scene.id);
    assert.equal(draft.seed, '2');
  }
});

test('random characters avoid challenge starts and pair compatible costs from the current preview', () => {
  const draft = newDraft(catalog, 'Lee', '42');
  const scenes = new Map(catalog.scenarios);
  scenes.set('challenge', { id: 'challenge', challenge: true, professions: ['unemployed'], locations: ['park'], points: -8 });
  const traits = new Map([['low', -1], ['good', 1], ['high', 5], ['other', -2]]
    .map(([id, points]) => [id, { id, points, random: true }]));
  const choices = { ...catalog, scenarios: scenes, traits };
  rollCharacter(choices, draft, false, () => 0.999);
  assert.equal(draft.character.scenario, 'flight');
  const preview = { available_traits: ['low', 'good', 'high', 'other'], advantages: 11, disadvantages: 11 };
  assert.deepEqual(rollTraits(choices, preview), ['low', 'good']);
  assert.deepEqual(rollTraits(choices, { ...preview, available_traits: ['good', 'other'] }), []);
  assert.deepEqual(rollTraits(choices, { ...preview, advantages: 12 }), []);
  assert.deepEqual(rollTraits(choices, { ...preview, disadvantages: 12 }), []);
  traits.get('low').random = false;
  assert.deepEqual(rollTraits(choices, preview), []);
  draft.character.scenario = 'challenge';
  rollCharacter(choices, draft, true, () => 0);
  assert.equal(draft.character.scenario, 'challenge');
});

test('a conflicting random pair skips manual-only traits when replacing its perk', () => {
  const traits = new Map([['TAIL_CATTLE', -1], ['TAIL_THICK', 1], ['DEFT', 1], ['QUICK', 3]]
    .map(([id, points]) => [id, { id, points, random: true }]));
  traits.get('TAIL_THICK').random = false;
  const preview = { traits: ['TAIL_CATTLE'], available_traits: ['QUICK', 'TAIL_THICK', 'DEFT'] };
  assert.deepEqual(replaceConflictingPerk({ traits }, preview), ['TAIL_CATTLE', 'DEFT']);
  preview.available_traits.pop();
  assert.deepEqual(replaceConflictingPerk({ traits }, preview), []);
});

test('search honors the displayed name, gendered description, and stable id', () => {
  const job = { id: 'household', name: 'Butler', female_name: '메이드', description: 'Tea', female_description: '커피' };
  assert.equal(displayName(job, true), '메이드');
  assert.equal(description(job, false), 'Tea');
  assert.deepEqual(filterRows([job], '  BUTLER ', false), [job]);
  assert.deepEqual(filterRows([job], '커피', true), [job]);
  assert.deepEqual(filterRows([job], '커피', false), []);
  assert.deepEqual(filterRows([job], 'household', true), [job]);
});

test('Enter on a search prefers the exact scenario, keeping point order for equal hits', () => {
  const rows = [
    { id: 'bad_day', name: 'Really Bad Day', description: 'You are infected.' },
    { id: 'other', name: 'An Infected Survivor' },
    { id: 'infected_start', name: 'Infected Soldier' },
    { id: 'infected', name: '감염됨' },
    { id: 'fire', name: 'Fire', description: 'An infected wound' },
  ];
  assert.deepEqual(filterRows(rows, ' InFeCtEd ', false), [rows[3], rows[2], rows[1], rows[0], rows[4]]);
  assert.equal(filterRows(rows, '감염됨', false)[0], rows[3]);
  assert.equal(filterRows(rows, '   ', false), rows);
});

test('both sorts pin the generic scenario and restore declaration order on equal costs', () => {
  const scenes = [
    { id: 'z', name: 'Zombie', points: -1 },
    { id: 'a', name: 'Alone', points: -1 },
    { id: 'evacuee', name: 'Evacuee', points: 0 },
    { id: 'fire', name: 'Fire', points: -2 },
  ];
  const order = (byName) => sortedChoices(scenes.values(), { first: 'evacuee', byName, lang: 'en' }).map((s) => s.id);
  assert.deepEqual(order(true), ['evacuee', 'a', 'fire', 'z']);
  assert.deepEqual(order(false), ['evacuee', 'fire', 'z', 'a']);
  assert.deepEqual(scenes.map((s) => s.id), ['z', 'a', 'evacuee', 'fire']);
});

test('profession sorting uses the displayed name and keeps filtered or locked choices intact', () => {
  const jobs = [
    { id: 'maid', name: 'Butler', female_name: 'Maid', points: 1 },
    { id: 'cook', name: 'Cook', points: -1, disabled: true },
    { id: 'unemployed', name: 'Survivor', points: 0 },
  ];
  const order = (rows, female) => sortedChoices(rows, { first: 'unemployed', byName: true, lang: 'en', female });
  assert.deepEqual(order(jobs, false), [jobs[2], jobs[0], jobs[1]]);
  assert.deepEqual(order(jobs, true), [jobs[2], jobs[1], jobs[0]]);
  assert.deepEqual(order(filterRows(jobs, 'oo', true), true), [jobs[1]]);
  const restricted = [{ id: 'pilot', name: '조종사' }, { id: 'miner', name: '광부' }];
  assert.deepEqual(sortedChoices(restricted, { first: 'unemployed', byName: true, lang: 'ko' }),
    [restricted[1], restricted[0]]);
});

test('names count Unicode scalars and seeds retain the full unsigned range', () => {
  for (const name of ['민서', 'Alex Reed', '🌱'.repeat(32)]) assert(validName(name));
  for (const bad of ['', ' ', '\u0000', 'A\u202eB', 'A\nB', '🌱'.repeat(33), null]) assert(!validName(bad));
  for (const seed of ['0', '42', '18446744073709551615']) assert(validSeed(seed));
  for (const bad of [42, '', '-1', '99.5', '5e2', '0x12', '18446744073709551616']) assert(!validSeed(bad));
  assert.match(creationError('invalid_name', 'ko'), /이름/);
  assert.match(creationError('lobby_full', 'ko'), /로비가 가득/);
  assert.match(creationError('lobby_full', 'en'), /lobby is full/);
  assert.equal(creationError('constructor', 'en'), creationError('offline', 'en'));
});

test('incomplete overview edits use safe preview values and never authorize a launch', async () => {
  const creator = Object.assign(Object.create(CharacterCreator.prototype), {
    catalog, draft: newDraft(catalog, 'Lee', '42'), step: 'overview', next: { disabled: false },
    onPlay() { assert.fail('invalid game start'); },
  });
  creator.o.freeform = true;
  creator.draft.seed = '7x';
  Object.assign(creator.o, { age: '2e', height_cm: null, name: '' });
  const original = structuredClone(creator.draft);
  const preview = creator.previewDraft();
  assert.equal(preview.seed, '0');
  assert.deepEqual([preview.character.age, preview.character.height_cm, preview.character.name], [null, 175, null]);
  assert.deepEqual(creator.draft, original);
  for (const [key, value] of [['seed', '42'], ['height_cm', 165], ['age', 20], ['name', 'Lee']]) {
    assert(creator.problem());
    await creator.advance();
    if (key === 'seed') creator.draft.seed = value;
    else creator.o[key] = value;
  }
  assert.equal(creator.problem(), '');
  assert.deepEqual(creator.previewDraft().character, { ...creator.o, name: null });
});

test('creation follows scenario and profession restrictions on bionics and BN height limits', () => {
  const options = newDraft(catalog, 'Min', '42').character;
  const ids = data => stepsFor(data, options).map(([id]) => id);
  assert.deepEqual(ids(catalog), ['points', 'scenario', 'profession', 'stats', 'traits', 'bionics', 'skills', 'overview']);
  for (const group of ['scenarios', 'professions']) {
    const data = { ...catalog, [group]: new Map(catalog[group]) };
    const id = group === 'scenarios' ? options.scenario : options.profession;
    data[group].set(id, { ...data[group].get(id), forbids_bionics: true });
    assert.deepEqual(ids(data).slice(4), ['traits', 'skills', 'overview']);
  }
  for (const height of [145, 173, 200]) assert(validHeight(height));
  for (const height of [144, 201, 167.25, null, NaN]) assert(!validHeight(height));
});

test('removing a purchase during a delayed preview keeps it selectable and preserves built-in implants', () => {
  const preview = {
    installed: ['bio_power_storage', 'bio_ankles'], bionics: ['bio_ankles'],
    available_bionics: ['bio_memory'], traits: ['MYOPIC'], available_traits: ['STRONGSTOMACH'],
  };
  assert.deepEqual(builtInBionics(preview), ['bio_power_storage']);
  assert.deepEqual([...purchasableIds(preview, 'bionics')], ['bio_memory', 'bio_ankles']);
  assert.deepEqual([...purchasableIds(preview, 'traits')], ['STRONGSTOMACH', 'MYOPIC']);
  assert.deepEqual(builtInBionics(null), []);
  assert.equal(purchasableIds(null, 'bionics').size, 0);
});

test('profession bonuses cap training, refund excess purchases and leave the last rank buyable', () => {
  const professions = new Map(catalog.professions);
  professions.set('student', { id: 'student', points: 0, skills: { melee: 9, rifle: 10, survival: 6 } });
  const data = { ...catalog, professions };
  const o = newDraft(data, 'Robin', '42').character;
  assert.deepEqual(skillProgress(9, 0), { level: 9, gain: 1 });
  stepSkill(o, 'melee', 1, 9);
  stepSkill(o, 'melee', 1, 9);
  stepSkill(o, 'rifle', 1, 10);
  assert.deepEqual(o.skills, { melee: 2 });
  assert.deepEqual(skillProgress(9, o.skills.melee), { level: 10, gain: 0 });
  stepSkill(o, 'melee', -1, 9);
  assert.deepEqual(o.skills, {});
  o.skills = { melee: 7, rifle: 4, survival: 6 };
  o.profession = 'student';
  const preset = restorePreset(data, o, '8').character;
  normalize(data, o);
  assert.deepEqual(o.skills, { melee: 2, survival: 4 });
  assert.deepEqual(preset.skills, o.skills);
  const draft = { character: o, seed: '42' };
  data.scenarios = new Map([['evacuee', { ...data.scenarios.get('evacuee'), professions: ['student'] }]]);
  rollCharacter(data, draft, true, () => 0);
  assert.deepEqual(o.skills, { melee: 2, survival: 2, cooking: 2, speech: 2 });
});

test('scenario start conditions reflect STARTING_NPC and STATIC_NPC overrides before and after preview', () => {
  const lone = { id: 'wilderness', conditions: ['No extra survivor'] };
  const loneKo = { id: 'wilderness', conditions: ['추가 생존자 없음'] };
  const evac = { id: 'evacuee', conditions: [] };
  const evacKo = { id: 'evacuee', conditions: [] };
  const always = { setup: { options: { STARTING_NPC: 'always' } } };
  const never = { setup: { options: { STARTING_NPC: 'never' } } };
  const noStaticAlways = { setup: { options: { STATIC_NPC: false, STARTING_NPC: 'always' } } };
  assert.deepEqual(scenarioConditions(lone, null, null, 'en'), ['No extra survivor']);
  assert.deepEqual(scenarioConditions(lone, null, always, 'en'), []);
  assert.deepEqual(scenarioConditions(loneKo, null, always, 'ko'), []);
  assert.deepEqual(scenarioConditions(lone, { conditions: [] }, null, 'en'), []);
  assert.deepEqual(scenarioConditions(evac, null, never, 'en'), ['No extra survivor']);
  assert.deepEqual(scenarioConditions(evacKo, null, never, 'ko'), ['추가 생존자 없음']);
  assert.deepEqual(scenarioConditions(evac, null, noStaticAlways, 'en'), ['No extra survivor']);
  assert.deepEqual(scenarioConditions(lone, { conditions: ['No extra survivor', 'Surrounded'] }, always, 'en'),
    ['No extra survivor', 'Surrounded']);
});

test('starting spells render name and level on creation cards', () => {
  assert.equal(formatStartingSpells([]), '');
  assert.equal(formatStartingSpells(undefined), '');
  assert.equal(
    formatStartingSpells([
      { id: 'create_rune_stormshaper', name: 'Stormshaper Rune', level: 0 },
      { id: 'lightning_bolt', name: 'Lightning Bolt', level: 1 },
    ]),
    'Stormshaper Rune (Lv 0) · Lightning Bolt (Lv 1)',
  );
});
