import assert from 'node:assert/strict';
import test from 'node:test';

import { GoalClock, LIT, PATIENCE, renderGoals } from '../goals.js';
import { indexCatalog, newDraft, suggestCharacter } from '../creation-model.js';
import { buildRoomEndpoints, loadTutorial, saveTutorial, tutorialRoom } from '../protocol.js';

/** As much of the DOM as the panel uses. */
class Node {
  constructor(tag) {
    Object.assign(this, { tag, children: [], dataset: {}, attributes: {}, className: '', hidden: false, text: '' });
    this.classList = {
      add: name => { this.className += ' ' + name; },
      toggle: (name, on) => { if (on) this.classList.add(name); },
    };
  }
  set textContent(value) { this.text = value; this.children = []; }
  get textContent() { return this.text + this.children.map(child => child.textContent).join(''); }
  append(...nodes) { this.children.push(...nodes); }
  prepend(...nodes) { this.children.unshift(...nodes); }
  appendChild(node) { this.children.push(node); return node; }
  replaceChildren(...nodes) { this.children = nodes; this.text = ''; }
  setAttribute(name, value) { this.attributes[name] = value; }
  addEventListener(type, fn) { this['on' + type] = fn; }
  focus() { document.activeElement = this; }
  contains(node) { return node === this || this.children.some(child => child.contains(node)); }
  querySelector(selector) {
    const [, id] = selector.match(/^\[data-goal-button="(\w+)"\]$/);
    return this.children.flatMap(child => [child, ...child.children]).find(node => node.dataset.goalButton === id);
  }
}
globalThis.document = { createElement: tag => new Node(tag), activeElement: null };

const snapshot = (goals = {}) => ({
  map: true, mode: 'move', overmap_mini: { kind: 'scenario' },
  actions: [{ key: 'd', label: 'Drop', pick: { cmd: 'action', id: 'drop' } }],
  goals: {
    chapter: 'pack', title: '짐 꾸리기', number: 2, of: 9, level: 0, finished: [],
    goals: [{ id: 'a', text: '첫째', done: true }, { id: 'b', text: '둘째', now: true }, { id: 'c', text: '셋째' }],
    text: '<press_drop> 키로 버립니다.', hints: ['먼저 이렇게', '표시된 칸입니다'], action: 'drop', ...goals,
  },
});
const draw = (root, frame, state = {}) => {
  const used = [];
  renderGoals(root, frame, { lang: 'ko', level: 0, canMutate: true, open: true, ...state }, {
    onToggle: () => used.push('toggle'), onChapters: () => used.push('chapters'), onAction: item => used.push(item.pick),
    onBack: () => used.push('back'),
  });
  return used;
};

/// Hints wait for the player, not for a command: they come after a time
/// without progress and start again when a goal is done. Move the clock past
/// each limit, then finish a goal.
test('hints come one after the other and progress starts them again', () => {
  const clock = new GoalClock();
  const goals = snapshot().goals;
  assert.equal(clock.level(goals, 1000), 0);
  assert.equal(clock.next(1000), PATIENCE[0]);
  PATIENCE.forEach((wait, i) => assert.equal(clock.level(goals, 1000 + wait), i + 1));
  assert.equal(clock.next(1000 + PATIENCE[2]), null, 'nothing is left to wait for');
  assert.equal(clock.level({ ...goals, level: 2 }, 1000), 2, 'the server counts commands beside the clock');
  const met = { ...goals, goals: goals.goals.map(goal => ({ ...goal, done: goal.id !== 'c' })) };
  assert.equal(clock.level(met, 200_000), 0);
  assert.equal(clock.level({ ...met, done: true }, 900_000), 0);
  assert.equal(clock.next(900_000), null, 'a finished chapter needs no hints');
});

/// The panel must name the key that the player has now, also after a change
/// of the key table, and the button must run the same action. Rebind Drop and
/// press the button.
test('the panel shows the goal of now with the key from the key table', () => {
  const root = new Node('section');
  const used = draw(root, snapshot(), { bindings: { drop: 'u', unload: 'd' } });
  const text = root.textContent;
  assert.match(text, /튜토리얼 2\/9 · 짐 꾸리기/);
  assert.match(text, /▶ 둘째/);
  assert.match(text, /✓ 첫째/);
  assert.match(text, /u 키로 버립니다/);
  assert.doesNotMatch(text, /셋째|힌트|press_/, 'later goals and hints stay out of the way');
  const button = root.querySelector('[data-goal-button="action"]');
  assert.equal(button.textContent, '[u] 버리기');
  button.onclick();
  root.querySelector('[data-goal-button="chapters"]').onclick();
  assert.deepEqual(used, [{ cmd: 'action', id: 'drop' }, 'chapters']);
});

/// The last level lights the button up beside the second hint. A repeated
/// frame must not rebuild the panel, or the keyboard focus would be lost.
test('the last hint lights the button and a repeated frame keeps the focus', () => {
  const root = new Node('section');
  draw(root, snapshot(), { level: LIT });
  assert.match(root.textContent, /힌트 표시된 칸입니다/);
  const button = root.querySelector('[data-goal-button="action"]');
  assert.match(button.className, /is-lit/);
  button.focus();
  draw(root, snapshot(), { level: LIT });
  assert.equal(root.querySelector('[data-goal-button="action"]'), button);
  draw(root, snapshot(), { level: 0 });
  assert.equal(document.activeElement, root.querySelector('[data-goal-button="action"]'));
});

/// The look screen stays open after its goal is done, and a beginner does not
/// know the way out. The panel must offer it then, but not during the goal.
test('the panel leads out of the look screen when its goal is done', () => {
  const root = new Node('section');
  const looking = goals => ({ ...snapshot(goals), mode: 'panel', list: { id: 'look' } });
  draw(root, looking({ action: 'look' }));
  assert.equal(root.querySelector('[data-goal-button="back"]'), undefined);
  const used = draw(root, looking({ action: null }));
  root.querySelector('[data-goal-button="back"]').onclick();
  assert.deepEqual(used, ['back']);
});

/// A failed attempt says why, a finished chapter leads on, and a campaign has
/// no panel at all.
test('the panel tells why a chapter failed and leads to the next one', () => {
  const root = new Node('section');
  draw(root, snapshot({ failed: '해가 졌습니다.' }));
  assert.match(root.textContent, /해가 졌습니다/);
  const used = draw(root, snapshot({ done: true, action: null, goals: [{ id: 'a', text: '첫째', done: true }] }));
  root.querySelector('[data-goal-button="next"]').onclick();
  assert.deepEqual(used, ['chapters']);
  draw(root, { map: true });
  assert.equal(root.hidden, true);
  assert.equal(root.children.length, 0);
});

/// The room of the tutorial stands beside the campaign, for both accounts
/// and existing public guests (`guest-<16hex>`), and invented names fail.
test('tutorial rooms of accounts and guests are valid, invented ones are not', () => {
  const save = '&role=player&save_id=0000000000000000';
  for (const id of ['alice~tutorial', 'guest-0123456789abcdef~tutorial']) {
    const { roomId, invalid, wsPath } = buildRoomEndpoints(`?room=${encodeURIComponent(id)}${save}`, 'player');
    assert.deepEqual([roomId, invalid], [id, false]);
    assert.equal(wsPath, `/ws/room/${encodeURIComponent(id)}?role=player&save_id=0000000000000000`);
    assert.equal(tutorialRoom(id), true);
  }
  for (const id of ['~0123456789abcdef~tutorial', '~0123456789abcdef', 'alice~other', '~guest~tutorial', '~tutorial']) {
    assert.equal(buildRoomEndpoints(`?room=${encodeURIComponent(id)}${save}`, 'player').invalid, true, id);
  }
  assert.equal(tutorialRoom('alice'), false);
});

/// The browser keeps the finished chapters of a guest. Damaged or blocked
/// storage must count as a first visit instead of an error.
test('the progress of a guest survives in the browser', () => {
  const values = new Map();
  const storage = { getItem: key => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) };
  assert.deepEqual(loadTutorial(storage), { offered: false, done: [] });
  saveTutorial(storage, { offered: true, done: ['door'] });
  assert.deepEqual(loadTutorial(storage), { offered: true, done: ['door'] });
  values.set('crt_tutorial', '{"offered":1,"done":["door",7,"<b>"]}');
  assert.deepEqual(loadTutorial(storage), { offered: false, done: ['door'] });
  values.set('crt_tutorial', '{');
  assert.deepEqual(loadTutorial(storage), { offered: false, done: [] });
  assert.deepEqual(loadTutorial(null), { offered: false, done: [] });
});

/// The tutorial ends in character creation with a survivor that can start at
/// once: a real scenario and profession, and no more points than there are.
test('the suggested survivor is an evacuee with the pack of a camper', () => {
  const catalog = indexCatalog({
    scenarios: [{ id: 'evacuee', points: 0, professions: ['unemployed', 'camper'], locations: ['shelter'] }],
    professions: [{ id: 'unemployed', points: 0 }, { id: 'camper', points: 2, skills: { survival: 2 } }],
    traits: [{ id: 'QUICK' }], skills: [{ id: 'survival' }], locations: [{ id: 'shelter' }], rules: { initial: { stats: 6, traits: 0, skills: 2 } },
  });
  const { character } = newDraft(catalog, 'Kim', '1');
  suggestCharacter(catalog, character);
  assert.equal(character.scenario, 'evacuee');
  assert.equal(character.profession, 'camper');
  assert.equal(Object.values(character.stats).reduce((a, b) => a + b, 0), 8 * 4 + 6);
});
