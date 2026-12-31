/** Data-only parts of the world setup: the rules of BN's mod_ui for the list
 * of mods, and of its options for their values. The server checks each choice
 * again before it loads or starts anything. */

export const MOD_TABS = Object.freeze([
  ['default', '기본', 'Default'],
  ['blacklist', '블랙리스트', 'Blacklist'],
  ['balance', '밸런스', 'Balance'],
]);

const refuse = (ko, en) => ({ error: { ko, en } });

/** Take the answer of /api/lobby/mods. The rows keep the order of BN's page. */
export function indexMods(data) {
  const defaults = data?.defaults;
  if (!Array.isArray(data?.mods) || !Array.isArray(defaults)) throw new Error('mods');
  const mods = new Map(data.mods.map((mod) => [mod.id, mod]));
  const options = new Map((data.options ?? []).map((option) => [option.id, option]));
  return { open: data.open === true && mods.size > 0, defaults, mods, options };
}

/** What a player chooses. `saved` is an earlier choice of this browser. */
export const newWorld = (index, saved) => ({
  name: saved?.name ?? '', mods: [...(saved?.mods ?? index.defaults)], options: { ...saved?.options },
});

/** A world that the player left as it is needs nothing from the server. */
export const isPlainWorld = (index, world) =>
  usesDefaultMods(index, world) && !world.name.trim() && !changedOptions(index, world).length;

const same = (a, b) => a.length === b.length && a.every((id, i) => id === b[i]);

/** A game with the mods of the server needs no other game data. */
export const usesDefaultMods = (index, world) => same(world.mods, index.defaults);

/** How many mods lie over the core. */
export const modCount = (index, list) => list.filter((id) => !index.mods.get(id)?.core).length;

/** Everything that a mod needs, in the order in which it has to load. */
export function needsOf(index, id) {
  const seen = new Set([id]);
  const found = [];
  const visit = (mod) => {
    for (const need of index.mods.get(mod)?.dependencies ?? []) {
      if (seen.has(need)) continue;
      seen.add(need);
      visit(need);
      found.push(need);
    }
  };
  visit(id);
  return found;
}

/** Everything that needs a mod. */
export const usersOf = (index, id) =>
  [...index.mods.keys()].filter((other) => other !== id && needsOf(index, other).includes(id));

const clash = (index, a, b) =>
  Boolean(index.mods.get(a)?.conflicts.includes(b) || index.mods.get(b)?.conflicts.includes(a));

/** The mods of a list that exclude this one, in either direction. */
export const conflictsWith = (index, id, list) => list.filter((other) => other !== id && clash(index, id, other));

/** "Name [id]", as BN names a mod. */
export function modTitle(index, id, lang) {
  const mod = index.mods.get(id);
  return mod ? mod.name[lang] + ' [' + id + ']' : '[' + id + ']';
}

/** Why a mod can never be on a list of this server, or null. */
export function blockedMod(index, id) {
  const needs = needsOf(index, id);
  const lacking = [id, ...needs].filter((need) => !index.mods.has(need)).map((need) => '[' + need + ']').join(', ');
  if (lacking) return refuse('필요한 모드가 없습니다: ' + lacking, 'Missing dependencies: ' + lacking).error;
  const cycle = needs.find((need) => needsOf(index, need).includes(id));
  if (cycle) return refuse('모드의 의존 관계가 순환합니다: ' + cycle, 'The mod depends on itself: ' + cycle).error;
  for (const need of [id, ...needs]) {
    const { blocked } = index.mods.get(need);
    if (blocked) return blocked;
  }
  return null;
}

/** mod_ui::try_add: append a mod after all that it needs. A core takes the
 * place of the one before it. */
export function addMod(index, list, id) {
  if (list.includes(id)) return refuse('모드가 이미 목록에 있습니다.', 'The mod is already on the list.');
  const blocked = blockedMod(index, id);
  if (blocked) return { error: blocked };
  const wanted = [...needsOf(index, id), id];
  const pairs = wanted.flatMap((a) => conflictsWith(index, a, [...list, ...wanted]).map((b) => [a, b]));
  if (pairs.length) {
    const [a, b] = pairs[0];
    return refuse(`${modTitle(index, a, 'ko')}은(는) ${modTitle(index, b, 'ko')}와(과) 함께 쓸 수 없습니다.`,
      `${modTitle(index, a, 'en')} conflicts with ${modTitle(index, b, 'en')}.`);
  }
  const isCore = (other) => index.mods.get(other)?.core;
  const added = wanted.filter((other) => !list.includes(other));
  const core = added.find(isCore);
  let next = list;
  if (core) {
    if (isCore(next[0])) next = removeMod(index, next, next[0]).list;
    next = [core, ...next];
  }
  return { list: [...next, ...added.filter((other) => other !== core)], added };
}

/** mod_ui::try_rem: take a mod out together with all that need it. */
export function removeMod(index, list, id) {
  const gone = new Set([id, ...usersOf(index, id)]);
  return { list: list.filter((other) => !gone.has(other)), removed: list.filter((other) => gone.has(other)) };
}

/** mod_ui::try_shift: swap a mod with its neighbour. The core stays first, and
 * a mod stays behind all that it needs. */
export function moveMod(index, list, id, by) {
  const at = list.indexOf(id);
  const upper = by < 0 ? at - 1 : at;
  if (at < 0 || upper < 0) return refuse('이미 목록의 맨 앞에 있습니다.', 'The mod is at the top already.');
  if (upper + 1 >= list.length) return refuse('이미 목록의 맨 뒤에 있습니다.', 'The mod is at the bottom already.');
  const [first, second] = [list[upper], list[upper + 1]];
  if (index.mods.get(first)?.core) {
    return refuse('핵심 게임 데이터는 항상 맨 앞에 있습니다.', 'The core game data always comes first.');
  }
  if (needsOf(index, second).includes(first)) {
    return refuse(`${modTitle(index, second, 'ko')}은(는) ${modTitle(index, first, 'ko')} 뒤에 있어야 합니다.`,
      `${modTitle(index, second, 'en')} has to come after ${modTitle(index, first, 'en')}.`);
  }
  const next = [...list];
  [next[upper], next[upper + 1]] = [second, first];
  return { list: next };
}

/** The rows of the left list. A search looks through all tabs, because the
 * player seldom knows the category of a mod. */
export function listMods(index, { tab, query = '', obsolete = false }) {
  const needle = query.trim().toLowerCase();
  return [...index.mods.values()].filter((mod) => {
    if (mod.obsolete && !obsolete) return false;
    if (!needle) return mod.tab === tab;
    return [mod.id, mod.name.ko, mod.name.en, mod.description.ko, mod.description.en]
      .some((text) => text.toLowerCase().includes(needle));
  });
}

/** Keep of a stored list what this server can still load, in its order. */
export function restoreMods(index, saved) {
  let list = index.defaults.slice(0, 1);
  const lost = [];
  for (const id of Array.isArray(saved) ? saved : []) {
    if (typeof id !== 'string' || list.includes(id)) continue;
    const next = addMod(index, list, id);
    if (next.list) list = next.list;
    else lost.push(id);
  }
  return { list, lost };
}

/** The value that a mod of the list sets above every choice, or null. The last
 * mod wins, as in the load order. */
export function fixedOption(index, world, id) {
  for (const by of [...world.mods].reverse()) {
    const fixes = index.mods.get(by)?.fixes;
    if (fixes && Object.hasOwn(fixes, id)) return { by, value: fixes[id] };
  }
  const core = index.options.get(id)?.fixed;
  return core ? { by: null, value: core.value } : null;
}

export const optionValue = (index, world, id) =>
  fixedOption(index, world, id)?.value ?? world.options[id] ?? index.options.get(id).default;

/** The options that differ from BN and count in this world, in their order. */
export const changedOptions = (index, world) =>
  [...index.options.keys()].filter((id) => Object.hasOwn(world.options, id) && !fixedOption(index, world, id));

const hundredths = (value) => Math.round(value * 100) / 100;

/** The nearest value that an option takes, or null for one of a wrong type. */
export function fitOption({ kind, choices }, value) {
  switch (kind.type) {
    case 'bool': return typeof value === 'boolean' ? value : null;
    case 'choice': return choices.some(({ id }) => id === value) ? value : null;
    default: {
      if (typeof value !== 'number' || !Number.isFinite(value)) return null;
      const round = kind.type === 'int' ? Math.round : hundredths;
      return Math.max(kind.min, Math.min(kind.max, round(value)));
    }
  }
}

/** The options of a world with one changed. A default leaves no trace. */
export function withOption(index, options, id, value) {
  const option = index.options.get(id);
  const next = { ...options };
  const fit = fitOption(option, value);
  if (fit === null) return next;
  if (fit === option.default) delete next[id];
  else next[id] = fit;
  return next;
}

/** What one key press makes of a value. */
export function stepOption({ kind, choices }, value, by) {
  if (kind.type === 'bool') return !value;
  if (kind.type === 'choice') {
    const at = choices.findIndex(({ id }) => id === value);
    return choices[(at + by + choices.length) % choices.length].id;
  }
  return fitOption({ kind }, value + by * (kind.type === 'int' ? 1 : kind.step));
}

/** Read what a player typed for a number, or null. */
export function parseOption({ kind }, text) {
  const plain = text.trim().replace(/%$/, '').replace(',', '.');
  const pattern = kind.type === 'int' ? /^-?\d+$/ : /^-?\d*\.?\d+$|^-?\d+\.$/;
  const value = pattern.test(plain) ? Number(plain) : NaN;
  return kind.min <= value && value <= kind.max ? value : null;
}

export function showOption({ kind, choices }, value, lang) {
  switch (kind.type) {
    case 'bool': return lang === 'ko' ? (value ? '예' : '아니요') : value ? 'Yes' : 'No';
    case 'choice': return choices.find(({ id }) => id === value)?.name[lang] ?? String(value);
    case 'int': return value + (kind.percent ? '%' : '');
    default: return value.toFixed(2);
  }
}

/** Keep of stored options what this server still knows. */
export function restoreOptions(index, saved) {
  let options = {};
  for (const [id, value] of Object.entries(saved && typeof saved === 'object' ? saved : {})) {
    if (index.options.has(id)) options = withOption(index, options, id, value);
  }
  return options;
}

/** A stored world for this server, and the names of its mods that are gone. */
export function restoreWorld(index, saved) {
  const { list, lost } = restoreMods(index, saved.mods);
  return { world: { name: saved.name, mods: list, options: restoreOptions(index, saved.options) }, lost };
}

/** The stored worlds of a player. A broken storage throws, so that nobody
 * overwrites it, and a broken entry is left out of the view alone. */
export function readWorlds(text) {
  const saved = JSON.parse(text ?? '[]');
  if (!Array.isArray(saved)) throw new Error('preset');
  return saved;
}

export const usableWorld = (saved) => typeof saved?.name === 'string' && Array.isArray(saved.mods);

/** The stored worlds with this one first. It takes the place of its namesake. */
export const putWorld = (saved, { mods, options }, name) =>
  [{ name, mods: [...mods], options: { ...options } }, ...saved.filter((other) => other?.name !== name)];

export const MAX_WORLD_NAME = 32;

/** What is wrong with a name, by the rules of the server. None is fine. */
export function nameProblem(raw) {
  const name = raw.trim();
  if ([...name].length > MAX_WORLD_NAME) {
    return { ko: `월드 이름은 ${MAX_WORLD_NAME}자까지입니다.`, en: `A world name has at most ${MAX_WORLD_NAME} characters.` };
  }
  if (/[\p{Cc}\u00ad\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(name)) {
    return { ko: '월드 이름에 보이지 않는 문자가 있습니다.', en: 'The world name holds an invisible character.' };
  }
  if (['save', 'TUTORIAL', 'DEFENSE'].includes(name)) {
    return { ko: '게임이 쓰는 이름입니다. 다른 이름을 고르세요.', en: 'This is a reserved name. Choose another one.' };
  }
  return null;
}

/** Which choices of a character depend on the options, as the address of the
 * creation data spells them: no cities, the pools of points, any age. */
export function creationRules(index, world) {
  const value = (id) => index.options.has(id) ? optionValue(index, world, id) : null;
  return (value('CITY_SIZE') === 0 ? 'c' : '') +
    ({ multi_pool: 'm', no_freeform: 'n' }[value('CHARACTER_POINT_POOLS')] ?? '') +
    (value('ENFORCE_PROFESSION_AGE_RANGE') === false ? 'a' : '');
}

const seconds = (n, lang) => n > 90
  ? Math.ceil(n / 60) + (lang === 'ko' ? '분' : ' minutes')
  : n + (lang === 'ko' ? '초' : ' seconds');

/** What the server answered instead of a world. Null for another error. */
export function worldError({ error, wait, mods = [], text } = {}, lang) {
  if (error === 'world_invalid' && typeof text?.[lang] === 'string') return text[lang];
  const ids = mods.map((id) => '[' + id + ']').join(', ');
  const time = Number.isInteger(wait) ? seconds(wait, lang) : null;
  const messages = {
    mods_closed: ['이 서버에서는 모드를 고를 수 없습니다.', 'This server does not let players choose mods.'],
    mods_full: time ? [
      `다른 플레이어들이 모드 자리를 모두 쓰고 있습니다. 약 ${time} 뒤에 다시 시도하거나 기본 모드로 시작하세요.`,
      `Other players use every place for mods. Try again in about ${time}, or play with the default mods.`,
    ] : [
      '다른 플레이어들이 모드 자리를 모두 쓰고 있습니다. 그중 한 게임이 끝나면 자리가 납니다. 기본 모드로는 지금 시작할 수 있습니다.',
      'Other players use every place for mods. One is free when a game ends. You can play with the default mods now.',
    ],
    mods_too_often: [
      `모드를 너무 자주 바꿨습니다. ${time ?? '1분'} 뒤에 다시 시도하세요.`,
      `You changed the mods too often. Try again in ${time ?? 'a minute'}.`,
    ],
    mods_broken: ['이 조합의 모드는 불러올 수 없습니다. 모드를 하나씩 빼 보세요.',
      'These mods cannot be loaded together. Try to take one of them out.'],
    mods_slow: ['모드를 불러오는 데 시간이 너무 오래 걸립니다. 잠시 후 다시 시도하세요.',
      'Loading the mods takes too long. Please try again in a moment.'],
    mods_invalid: ['이 모드 목록은 사용할 수 없습니다.', 'This list of mods cannot be used.'],
    mods_changed: ['저장한 뒤에 서버의 모드가 바뀌어 이 게임을 열 수 없습니다. 저장 파일은 그대로 있습니다.',
      'The mods of the server have changed since this game was saved, so it cannot be opened. Its files are unchanged.'],
    mods_missing: [`서버에 없는 모드입니다: ${ids}`, `The server lacks these mods: ${ids}`],
    mods_obsolete: [`더 이상 쓰지 않는 모드는 새 월드에 넣을 수 없습니다: ${ids}`, `A new world cannot use an obsolete mod: ${ids}`],
    mods_conflict: [`함께 쓸 수 없는 모드입니다: ${ids}`, `These mods conflict: ${ids}`],
    mods_scripts: [`이 서버에서 실행하지 않는 스크립트가 필요한 모드입니다: ${ids}`,
      `These mods need scripts, which this server does not run: ${ids}`],
    mods_unloaded: ['고른 모드가 서버에서 내려갔습니다. 다시 시도하면 새로 불러옵니다.',
      'The server has put your mods away. Try again to load them once more.'],
  };
  return Object.hasOwn(messages, error) ? messages[error][lang === 'ko' ? 0 : 1] : null;
}

/** An error with the whole answer, for worldError. */
export class WorldRefused extends Error {
  constructor(answer) {
    super(answer.error || 'offline');
    this.answer = answer;
  }
}

/** Ask the server for the mods until they are loaded. This gives the address
 * of the game data for the character. `onWait` hears how many loads come first. */
export async function loadMods(mods, { user, signal, onWait, pause = 700 } = {}) {
  for (;;) {
    const response = await fetch('/api/lobby/mods', {
      method: 'POST', credentials: 'same-origin', redirect: 'error', signal,
      headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ mods, expected_user: user }),
    });
    const answer = await response.json().catch(() => ({}));
    if (response.status === 401) throw new Error('auth');
    if (!response.ok || !answer.ok) throw new WorldRefused(answer);
    if (answer.ready) return answer.key;
    onWait?.(answer.ahead);
    await new Promise((resolve) => setTimeout(resolve, pause));
    signal?.throwIfAborted();
  }
}
