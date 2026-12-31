/** Data-only parts of the BN character creator. Rust resolves prices, gear,
 * mandatory traits and legal combinations before any game can start. */
export const STEPS = Object.freeze([
  ['points', '포인트', 'Points'],
  ['scenario', '시나리오', 'Scenario'],
  ['profession', '직업', 'Profession'],
  ['stats', '능력치', 'Stats'],
  ['traits', '특성', 'Traits'],
  ['bionics', '바이오닉', 'Bionics'],
  ['skills', '기술', 'Skills'],
  ['overview', '개요', 'Overview'],
]);

export function stepsFor(catalog, options) {
  return !catalog.bionics?.size || catalog.scenarios.get(options.scenario)?.forbids_bionics ||
    catalog.professions.get(options.profession)?.forbids_bionics
    ? STEPS.filter(([id]) => id !== 'bionics') : STEPS;
}

export function validHeight(height) {
  return Number.isInteger(height) && height >= 145 && height <= 200;
}

/** A server preview describes one revision of the draft. Compare its
 * installed and paid implants together even as the next edit is pending. */
export function builtInBionics(preview) {
  return preview ? preview.installed.filter((id) => !preview.bionics.includes(id)) : [];
}

/** The server excludes purchased rows from "available". Keep those rows
 * visible while a removal is being priced so the player can undo it. */
export function purchasableIds(preview, type) {
  return new Set(preview ? [...preview['available_' + type], ...preview[type]] : []);
}

export const STATS = Object.freeze([
  ['strength', '근력', 'Strength', 'STR'],
  ['dexterity', '민첩성', 'Dexterity', 'DEX'],
  ['intelligence', '지능', 'Intelligence', 'INT'],
  ['perception', '지각', 'Perception', 'PER'],
]);

const POOLS = Object.freeze([
  ['multiple', '개별 선택제', 'Multiple pools'],
  ['single', '단일 선택제', 'Single pool'],
  ['free', '자유 선택제', 'Freeform'],
]);

const DEFAULT_RULES = Object.freeze({
  initial: Object.freeze({ stats: 6, traits: 0, skills: 2 }),
  trait_limit: 12, single_pool: true, freeform: true, enforce_profession_age: true,
});

export function availablePools({ rules }) {
  return POOLS.filter(([id]) => id === 'multiple' || (id === 'single' ? rules.single_pool : rules.freeform));
}

export function totalPoints({ rules: { initial } }) {
  return initial.stats + initial.traits + initial.skills;
}

export function randomSeed() {
  return crypto.getRandomValues(new BigUint64Array(1))[0].toString();
}

export function validSeed(seed) {
  return typeof seed === 'string' && /^[0-9]{1,20}$/.test(seed) && BigInt(seed) <= 0xffffffffffffffffn;
}

export function validName(name) {
  return typeof name === 'string' && name.trim() !== '' && [...name.trim()].length <= 32 &&
    !/[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/u.test(name);
}

export function choose(list, random = Math.random) {
  return list[Math.floor(random() * list.length)];
}

/** The menu lists a location once, but each BN slot gets a draw. A location
 * reroll excludes every copy of the current choice. Older catalogs only
 * provide the menu list. */
export function rollLocation(scene, current = null, random = Math.random) {
  const slots = scene.weighted_locations ?? scene.locations;
  const choices = current === null ? slots : slots.filter((id) => id !== current);
  return choices.length ? choose(choices, random) : current;
}

export function randomName(lang) {
  if (lang === 'ko') {
    return choose(['김', '박', '정', '한', '윤', '최', '강', '서', '오', '이']) +
      choose(['하늘', '은수', '이현', '서진', '지우', '시온', '도윤', '선우', '유진', '수현', '민재', '재희']);
  }
  return choose(['Alex', 'Robin', 'Jamie', 'Lee', 'Morgan', 'Quinn', 'Charlie', 'Sam', 'Chris', 'Jesse']) +
    ' ' + choose(['Walker', 'Reed', 'Lee', 'Taylor', 'Butler', 'Kim', 'Wright', 'Park', 'Patel', 'Nguyen']);
}

export function indexCatalog(data) {
  const result = {
    fixedSeed: validSeed(data?.fixed_seed) ? data.fixed_seed : null,
    rules: data?.rules ?? DEFAULT_RULES,
  };
  for (const key of ['scenarios', 'professions', 'traits', 'skills', 'locations']) {
    const rows = data?.[key];
    if (!Array.isArray(rows) || rows.length === 0) throw new Error('catalog');
    result[key] = new Map(rows.map((row) => [row.id, row]));
  }
  result.bionics = new Map((data.bionics ?? []).map((row) => [row.id, row]));
  return result;
}

export function displayName(row, female) {
  return (female && row?.female_name) || row?.name || '—';
}

/** BN pins the generic choice above both sorts. Always start from the
 * catalog so switching back to points restores declaration order on ties. */
export function sortedChoices(rows, { first, byName, lang, female }) {
  const collator = byName ? new Intl.Collator(lang) : null;
  return [...rows].sort((a, b) => {
    const priority = Number(b.id === first) - Number(a.id === first);
    return priority || (collator
      ? collator.compare(displayName(a, female), displayName(b, female))
      : a.points - b.points);
  });
}

export function description(row, female) {
  return (female && row?.female_description) || row?.description || '';
}

export function getPool(options) {
  return options.freeform ? 'free' : options.single_pool ? 'single' : 'multiple';
}

export function setPool(options, pool) {
  options.freeform = pool === 'free';
  options.single_pool = pool === 'single';
}

export function ageRange(job) {
  return job.age ?? { min: 16, max: 55 };
}

/** Keep choices that are still legal. Prefer a plain survivor, then the
 * cheapest permitted job. Changing the order of translations changes nothing. */
export function normalize(catalog, options) {
  // A world without cities has no evacuees.
  const scene = catalog.scenarios.get(options.scenario) ?? catalog.scenarios.get('evacuee') ?? catalog.scenarios.get('wilderness') ??
    catalog.scenarios.values().next().value;
  options.scenario = scene.id;
  if (!scene.professions.includes(options.profession)) {
    options.profession = scene.professions.includes('unemployed') ? 'unemployed' :
      scene.professions.reduce((a, b) => catalog.professions.get(a).points <= catalog.professions.get(b).points ? a : b);
  }
  if (!scene.locations.includes(options.location)) options.location = scene.locations[0];
  const job = catalog.professions.get(options.profession);
  const bounds = ageRange(job);
  if (Number.isInteger(options.age)) options.age = Math.max(bounds.min, Math.min(bounds.max, options.age));
  for (const [id, level] of Object.entries(options.skills)) {
    const max = skillLimit(job.skills?.[id] ?? 0);
    if (!max) delete options.skills[id];
    else if (level > max) options.skills[id] = max;
  }
  return options;
}

/** Fit a character to the data of another world. This keeps all that is still
 * there and returns the names of the rest, from the data `before`. */
export function keepValid(catalog, options, before) {
  const lost = [];
  const lose = (type, id) => lost.push(displayName(before?.[type].get(id) ?? { name: id }, options.female));
  if (!catalog.scenarios.has(options.scenario)) lose('scenarios', options.scenario);
  if (!catalog.professions.has(options.profession)) lose('professions', options.profession);
  else if (!catalog.scenarios.has(options.scenario)) {
    // The job may only be open in a scenario other than the default one.
    const scene = [...catalog.scenarios.values()].find((row) => row.id === 'evacuee' && row.professions.includes(options.profession)) ??
      [...catalog.scenarios.values()].find((row) => row.professions.includes(options.profession));
    if (scene) options.scenario = scene.id;
  }
  for (const type of ['traits', 'bionics']) {
    options[type] = options[type].filter((id) => catalog[type].has(id) || void lose(type, id));
  }
  for (const id of Object.keys(options.skills)) {
    if (catalog.skills.has(id)) continue;
    lose('skills', id);
    delete options.skills[id];
  }
  for (const id of Object.keys(options.styles)) if (!catalog.traits.has(id)) delete options.styles[id];
  const pools = availablePools(catalog).map(([id]) => id);
  if (!pools.includes(getPool(options))) setPool(options, pools[0]);
  const job = options.profession;
  normalize(catalog, options);
  if (options.profession !== job && catalog.professions.has(job)) lose('professions', job);
  return lost;
}

export function newDraft(catalog, name, seed = randomSeed()) {
  return {
    seed: catalog.fixedSeed ?? seed,
    character: normalize(catalog, {
      name, scenario: 'evacuee', profession: 'unemployed', female: false, age: null, height_cm: 175, location: null,
      stats: { strength: 8, dexterity: 8, intelligence: 8, perception: 8 },
      traits: [], bionics: [], skills: {}, styles: {}, freeform: false, single_pool: false,
    }),
  };
}

/** What suits the first campaign after the tutorial: an evacuee in a shelter
 * with the full pack of a camper. The player can change all of it. */
export function suggestCharacter(catalog, options) {
  selectScenario(catalog, options, 'evacuee');
  if (catalog.scenarios.get(options.scenario).professions.includes('camper')) options.profession = 'camper';
  normalize(catalog, options);
  const { initial } = catalog.rules;
  const free = getPool(options) === 'multiple' ? initial.stats
    : totalPoints(catalog) - catalog.professions.get(options.profession).points;
  for (let i = 0; i < Math.min(free, 8); ++i) stepStat(options, STATS[i % STATS.length][0], 1);
}

/** BN resets purchases, age and occupation when changing scenarios. The
 * player's identity, hair and choice of point system survive the change. */
export function selectScenario(catalog, options, id, random = Math.random) {
  if (id === options.scenario) return;
  const scene = catalog.scenarios.get(id);
  Object.assign(options, {
    scenario: id, profession: null, age: null, location: rollLocation(scene, null, random),
    traits: options.traits.filter((trait) => catalog.traits.get(trait)?.hair),
    bionics: [], skills: {}, styles: {}, stats: { strength: 8, dexterity: 8, intelligence: 8, perception: 8 },
  });
  normalize(catalog, options);
}

/** Keep the two-rank first purchase intact even when a profession only
 * leaves room for one trained rank. No points can be spent past level 10. */
function skillLimit(bonus) {
  return bonus >= 10 ? 0 : Math.max(2, 10 - bonus);
}

export function skillProgress(bonus, purchased) {
  const level = Math.min(10, bonus + purchased);
  const gain = Math.min(10 - level, purchased ? 1 : 2);
  return { level, gain };
}

export function stepSkill(options, id, by, bonus = 0) {
  const level = options.skills[id] ?? 0;
  const next = by > 0 ? Math.min(skillLimit(bonus), level === 0 ? 2 : level + 1) : level <= 2 ? 0 : level - 1;
  if (next === 0) delete options.skills[id];
  else options.skills[id] = next;
}

export function stepStat(options, id, by) {
  options.stats[id] = Math.max(4, Math.min(20, options.stats[id] + by));
}

/** A playable starting roll. Points left after the scenario and profession
 * buy a mix of stats and basic training, then the server verifies the result. */
export function rollCharacter(catalog, draft, sameScenario = false, random = Math.random) {
  const pick = (rows) => choose(rows, random);
  const options = draft.character;
  const budget = totalPoints(catalog);
  const cost = (id) => catalog.professions.get(id).points;
  // A low starting budget still permits paid scenarios. Lowering each
  // stat from 8 to 4 can refund up to sixteen points.
  const maximum = options.freeform ? Infinity : budget + STATS.length * (8 - 4);
  const scenes = [...catalog.scenarios.values()].filter((s) =>
    !s.challenge && s.professions.some((id) => cost(id) + s.points <= maximum));
  const scene = sameScenario || !scenes.length ? catalog.scenarios.get(options.scenario) : pick(scenes);
  if (!scene) return;
  const jobs = scene.professions.filter((id) => cost(id) + scene.points <= budget);
  // On a low-budget reroll the chosen scenario may require a paid job.
  // Keep that scenario and refund stat points only as far as needed.
  if (!jobs.length) jobs.push(scene.professions.reduce((a, b) => cost(a) <= cost(b) ? a : b));
  // BN favors the generic survivor, then weights occupations by point cost.
  const weight = (id) => 2 / (2 + Math.abs(cost(id)));
  let roll = random() * jobs.reduce((sum, id) => sum + weight(id), 0);
  const job = jobs.includes('unemployed') && random() < 1 / 3 ? 'unemployed' :
    jobs.find((id) => (roll -= weight(id)) < 0) ?? jobs[jobs.length - 1];
  Object.assign(options, {
    scenario: scene.id, profession: job, location: rollLocation(scene, null, random),
    female: random() < 0.5, age: null, height_cm: 145 + Math.floor(random() * 56), traits: [], bionics: [], skills: {}, styles: {},
    stats: { strength: 8, dexterity: 8, intelligence: 8, perception: 8 },
  });
  let remaining = budget - scene.points - cost(job);
  while (remaining < 0 && !options.freeform) {
    const refundable = STATS.filter(([id]) => options.stats[id] > 4);
    if (!refundable.length) break;
    stepStat(options, pick(refundable)[0], -1);
    remaining++;
  }
  // Six increases still cost one point each even if they all hit one stat.
  const statBudget = getPool(options) === 'multiple' ? catalog.rules.initial.stats : remaining;
  const onStats = Math.max(0, Math.min(6, statBudget, Math.ceil(remaining / 2)));
  for (let i = 0; i < onStats; ++i) stepStat(options, pick(STATS)[0], 1);
  const bonuses = catalog.professions.get(job).skills ?? {};
  const skills = [...catalog.skills.keys()].filter((id) => skillLimit(bonuses[id] ?? 0) > 0);
  for (let i = onStats; i < remaining && skills.length; ++i) {
    const skill = pick(skills);
    stepSkill(options, skill, 1, bonuses[skill]);
    skills.splice(skills.indexOf(skill), 1);
  }
}

/** Balance a random disadvantage with an advantage at the same cost.
 * The first preview knows the profession and mandatory traits. */
export function rollTraits(catalog, preview, random = Math.random) {
  const limit = catalog.rules?.trait_limit ?? DEFAULT_RULES.trait_limit;
  const room = Math.min(4, limit - preview.advantages, limit - preview.disadvantages);
  const rows = preview.available_traits.map((id) => catalog.traits.get(id)).filter((row) => row?.random);
  const good = rows.filter((row) => row.points > 0 && row.points <= room);
  const bad = rows.filter((row) => row.points < 0 && good.some((g) => g.points === -row.points));
  if (!bad.length) return [];
  const drawback = choose(bad, random);
  const perk = choose(good.filter((row) => row.points === -drawback.points), random);
  return [drawback.id, perk.id];
}

/** After the server resolves a conflict, its new list includes only traits
 * compatible with the surviving drawback. If none match, undo the pair. */
export function replaceConflictingPerk(catalog, preview, random = Math.random) {
  const [drawback] = preview.traits;
  const cost = -catalog.traits.get(drawback)?.points;
  const candidates = preview.available_traits.filter((id) => {
    const trait = catalog.traits.get(id);
    return trait?.random && trait.points === cost;
  });
  return cost > 0 && candidates.length ? [drawback, choose(candidates, random)] : [];
}

/** Rebuild a local template from known fields. Never reuse its seed or pass
 * stale item ids, extra object keys or unsupported levels through to play. */
export function restorePreset(catalog, saved, seed = randomSeed()) {
  if (!saved || !validName(saved.name) || !catalog.scenarios.has(saved.scenario) ||
      !availablePools(catalog).some(([id]) => id === getPool(saved)) ||
      !catalog.scenarios.get(saved.scenario).professions.includes(saved.profession)) return null;
  const draft = newDraft(catalog, saved.name.trim(), seed);
  const o = draft.character;
  Object.assign(o, {
    scenario: saved.scenario, profession: saved.profession, location: saved.location,
    age: Number.isInteger(saved.age) ? saved.age : null,
    female: saved.female === true,
    height_cm: validHeight(saved.height_cm) ? saved.height_cm : 175,
    bionics: Array.isArray(saved.bionics) ? saved.bionics.filter((id) => catalog.bionics.has(id)) : [],
    traits: Array.isArray(saved.traits) ? saved.traits.filter((id) => catalog.traits.has(id)) : [],
    styles: Object.fromEntries(Object.entries(saved.styles ?? {}).filter(([id, style]) =>
      catalog.traits.has(id) && typeof style === 'string')),
  });
  setPool(o, getPool(saved));
  for (const [id] of STATS) {
    const value = saved.stats?.[id];
    if (!Number.isInteger(value) || value < 4 || value > 20) return null;
    o.stats[id] = value;
  }
  for (const [id, value] of Object.entries(saved.skills ?? {})) {
    if (catalog.skills.has(id) && Number.isInteger(value) && value >= 2 && value <= 10) o.skills[id] = value;
  }
  normalize(catalog, o);
  return draft;
}

export function filterRows(rows, query, female) {
  const needle = query.trim().toLowerCase();
  if (!needle) return rows;
  // Enter confirms the first hit. Keep the chosen sort order within each
  // group, but prefer the actual scenario over a mention in another story.
  const exact = [], prefix = [], partial = [], details = [];
  for (const row of rows) {
    const names = [displayName(row, female).toLowerCase(), row.id.toLowerCase()];
    if (names.includes(needle)) exact.push(row);
    else if (names.some((name) => name.startsWith(needle))) prefix.push(row);
    else if (names.some((name) => name.includes(needle))) partial.push(row);
    else if (description(row, female).toLowerCase().includes(needle)) details.push(row);
  }
  return [...exact, ...prefix, ...partial, ...details];
}

export function creationError(code, lang) {
  const messages = {
    catalog: ['캐릭터 생성 자료를 불러오지 못했습니다.', 'Could not load character data.'],
    invalid_character: ['선택한 조건을 확인하세요. 나이, 특성 또는 포인트가 올바르지 않습니다.', 'Check the age, traits, and remaining points.'],
    invalid_seed: ['시드는 0부터 18446744073709551615까지의 정수입니다.', 'Enter a seed from 0 to 18446744073709551615.'],
    invalid_name: ['이름을 1~32자로 입력하세요.', 'Enter a name of 1–32 characters.'],
    invalid_height: ['키는 145~200 cm 사이의 정수로 입력하세요.', 'Enter a height from 145 to 200 cm in whole centimeters.'],
    invalid_age: ['직업에 맞는 나이를 입력하세요.', 'Choose an age in the profession’s range.'],
    room_active: ['진행 중인 게임이 있습니다. 이어하기로 복귀한 뒤 저장하고 종료하세요.', 'Resume your active game and save and quit before starting another.'],
    account_changed: ['다른 창에서 로그인 계정이 바뀌었습니다. 사용할 계정을 확인하세요.', 'The signed-in account changed in another tab. Check which account to use.'],
    cookie_required: ['임시 저장을 사용하려면 이 사이트의 쿠키를 허용하세요.', 'Allow cookies for this site to use temporary saves.'],
    guest_changed: ['다른 창에서 게스트가 변경되었습니다. 새로고침한 뒤 다시 시도하세요.', 'The guest session changed in another tab. Reload and try again.'],
    guest_save_limit: ['임시 저장은 최대 4개입니다. 기존 캐릭터로 이어하거나 임시 저장을 모두 삭제하세요.', 'You can keep 4 temporary characters. Resume a character or delete all temporary saves.'],
    guest_expired: ['임시 저장이 만료되었습니다. 새 게임을 시작하세요.', 'Your temporary saves have expired. Start a new game.'],
    lobby_full: ['로비가 가득 찼습니다. 잠시 후 다시 시도하세요.', 'The lobby is full. Please try again later.'],
    save_missing: ['저장된 캐릭터를 찾을 수 없습니다.', 'This saved character is no longer available.'],
    save_exists: ['저장된 게임이 있습니다. 새로고침한 뒤 이어하기를 선택하세요.', 'A save already exists. Reload the page to continue.'],
    save_failed: ['캐릭터를 저장할 수 없습니다.', 'Could not save this character.'],
    load_failed: ['저장을 불러올 수 없습니다. 원본 파일은 유지됩니다.', 'Could not restore this save. Its files are unchanged.'],
    start_failed: ['이 시작 지점을 생성할 수 없습니다. 위치나 시드를 바꿔 보세요.', 'Could not generate this start. Try a different location or seed.'],
    conflict: ['다른 창에서 이미 게임을 시작했습니다. 페이지를 새로고침하세요.', 'Another window started the game. Reload this page.'],
    offline: ['서버에 연결할 수 없습니다. 다시 시도하세요.', 'Cannot reach the server. Please try again.'],
    preset: ['이 브라우저에 프리셋을 저장할 수 없습니다.', 'This browser cannot save a preset.'],
  };
  return (Object.hasOwn(messages, code) ? messages[code] : messages.offline)[lang === 'ko' ? 0 : 1];
}
