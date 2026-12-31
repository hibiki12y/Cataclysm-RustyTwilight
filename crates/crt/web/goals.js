/** The panel of the tutorial: the goal of now, how to do it, and the hints. */
import { gameAction, markedText } from './panels.js?v=cg30';
import { isKorean } from './protocol.js?v=cg30';

/** Milliseconds without progress before each hint. The last one lights up the
 * square on the map and the button of the action. */
export const PATIENCE = Object.freeze([25_000, 60_000, 100_000]);
export const LIT = PATIENCE.length;

/** Counts the time since the last progress. The server counts commands. */
export class GoalClock {
  /** @returns {number} how many hints are due */
  level(goals, now) {
    if (!goals || goals.done) {
      this.key = null;
      return 0;
    }
    const met = goals.goals.filter(goal => goal.done).length;
    const key = `${goals.chapter} ${met}`;
    if (key !== this.key) {
      this.key = key;
      this.since = now;
    }
    const waited = PATIENCE.filter(wait => now - this.since >= wait).length;
    return Math.max(waited, goals.level ?? 0);
  }

  /** Milliseconds until the next hint, or null without one. */
  next(now) {
    if (this.key == null) return null;
    const wait = PATIENCE.find(wait => now - this.since < wait);
    return wait === undefined ? null : this.since + wait - now;
  }
}

function node(tag, className, text) {
  const made = document.createElement(tag);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
}

function button(id, className, text, onClick, disabled) {
  const made = node('button', className, text);
  made.type = 'button';
  made.dataset.goalButton = id;
  made.disabled = disabled;
  made.addEventListener('click', onClick);
  return made;
}

/**
 * @param {HTMLElement} root
 * @param {any} snapshot
 * @param {{ lang: string, level: number, bindings?: object, canMutate: boolean, open: boolean }} state
 * @param {{ onToggle: () => void, onChapters: () => void, onAction: (item: any) => void, onBack: () => void }} handlers
 */
export function renderGoals(root, snapshot, state, handlers) {
  const goals = snapshot?.goals;
  if (!goals) {
    root.hidden = true;
    root.replaceChildren();
    delete root.dataset.shown;
    return;
  }
  const { lang, level, canMutate, bindings, open } = state;
  // The look screen stays open when its goal is done. Show the way out.
  const looking = snapshot.list?.id === 'look' && goals.action !== 'look';
  const item = !looking && goals.action && gameAction(goals.action, snapshot, lang, bindings);
  // The same frame arrives with every step. Keep the focus and the words
  // that a screen reader is reading until something has changed.
  const shown = JSON.stringify([goals, lang, level, canMutate, open, bindings, item, looking]);
  if (root.dataset.shown === shown) return;
  root.dataset.shown = shown;
  const tr = (ko, en) => (isKorean(lang) ? ko : en);
  const focused = root.contains(document.activeElement) ? document.activeElement.dataset.goalButton : null;
  const met = goals.goals.filter(goal => goal.done);
  const now = goals.goals.find(goal => goal.now);

  const head = node('div', 'goal-head');
  head.append(
    node('span', 'goal-chapter', `${tr('튜토리얼', 'Tutorial')} ${goals.number}/${goals.of} · ${goals.title}`),
    button('list', 'hint-btn', `${met.length}/${goals.goals.length} ${open ? '▴' : '▾'}`, handlers.onToggle, false),
    button('chapters', 'hint-btn', tr('장 고르기', 'Chapters'), handlers.onChapters, !canMutate),
  );
  const toggle = head.querySelector('[data-goal-button="list"]');
  toggle.setAttribute('aria-expanded', String(open));
  toggle.setAttribute('aria-label', tr(`끝낸 목표 ${met.length}개, 모두 ${goals.goals.length}개`,
    `${met.length} of ${goals.goals.length} goals done`));
  const parts = [head];
  if (goals.failed) parts.push(node('p', 'goal-failed', goals.failed));
  if (open && met.length) {
    const list = node('ul', 'goal-list');
    list.append(...met.map(goal => node('li', '', `✓ ${goal.text}`)));
    parts.push(list);
  }
  const live = node('div', 'goal-now');
  live.setAttribute('role', 'status');
  live.append(node('p', 'goal-text', now ? `▶ ${now.text}` : tr('이 장을 마쳤습니다', 'Chapter complete')));
  for (const line of goals.text.split('\n')) live.append(markedText(line, snapshot, bindings));
  const hint = goals.hints?.[Math.min(level, goals.hints.length) - 1];
  if (hint) {
    const line = markedText(hint, snapshot, bindings);
    line.classList.add('goal-hint');
    line.prepend(node('span', 'goal-hint-mark', tr('힌트 ', 'Hint ')));
    live.append(line);
  }
  parts.push(live);
  if (goals.done) {
    parts.push(button('next', 'control-btn btn-accent', tr('다음으로', 'What is next'), handlers.onChapters, !canMutate));
  } else if (looking) {
    parts.push(button('back', 'hint-btn goal-action', `[Esc] ${tr('둘러보기 끝내기', 'Stop looking around')}`,
      handlers.onBack, !canMutate));
  } else if (item) {
    const run = button('action', 'hint-btn goal-action', item.key ? `[${item.key}] ${item.label}` : item.label,
      () => handlers.onAction(item), !canMutate || !snapshot.map || Boolean(snapshot.question || snapshot.list));
    run.classList.toggle('is-lit', level >= LIT);
    parts.push(run);
  }
  root.replaceChildren(...parts);
  root.setAttribute('aria-label', tr('튜토리얼 목표', 'Tutorial goals'));
  root.hidden = false;
  if (focused) root.querySelector(`[data-goal-button="${focused}"]`)?.focus();
}
