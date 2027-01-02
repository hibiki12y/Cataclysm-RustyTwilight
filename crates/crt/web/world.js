/** The setup of a new world, which comes before its survivor as in BN. It
 * edits a choice in the browser. The server loads the mods at the end. */
import { box, button, field, input, make, span } from './creation.js';
import { htmlLangTag, isKorean, normalizeLocale } from './protocol.js';
import {
  MOD_TABS, addMod, blockedMod, changedOptions, conflictsWith, creationRules, fixedOption, indexMods, isPlainWorld, listMods, loadMods,
  modCount, modTitle, moveMod, nameProblem, needsOf, newWorld, optionValue, parseOption, putWorld, readWorlds, removeMod, restoreWorld,
  showOption, stepOption, usableWorld, usesDefaultMods, withOption, worldError,
} from './world-model.js';

const PAGES = Object.freeze([
  ['mods', '모드', 'Mods'],
  ['options', '설정', 'Options'],
  ['finish', '마무리', 'Finish'],
]);

let catalog = null;
async function loadIndex() {
  if (!catalog) {
    const response = await fetch('/api/lobby/mods', { credentials: 'same-origin', redirect: 'error' });
    if (!response.ok) throw new Error('mods');
    catalog = indexMods(await response.json());
  }
  return catalog;
}

/** One of BN's names for a world, from the server. */
async function randomName(lang, signal) {
  const queryLang = isKorean(lang) ? 'ko' : 'en';
  const response = await fetch('/api/lobby/world-name?lang=' + queryLang, { credentials: 'same-origin', redirect: 'error', signal });
  if (!response.ok) throw new Error('name');
  return (await response.json()).name;
}

export class WorldMaker {
  /** `onDone` opens the character with the finished world: the `choice` of the
   * player, the `key` of its data and what the server needs to know of it.
   * `onAccount` takes a choice that needs a sign-in first. */
  constructor({ onDone, onAccount, onLanguage, onClose }) {
    Object.assign(this, { onDone, onAccount, onLanguage, onClose });
    this.dialog = make('dialog', 'cg wd');
    this.dialog.id = 'world-maker';
    this.dialog.setAttribute('aria-labelledby', 'wd-title');
    document.body.append(this.dialog);
    this.dialog.addEventListener('cancel', (event) => {
      event.preventDefault();
      this.escape();
    });
    this.dialog.addEventListener('keydown', (event) => this.key(event));
    // Its rows and tabs look like those of the character, which comes next.
    this.dialog.addEventListener('close', () => { if (!this.isOpen) this.dialog.replaceChildren(); });
    this.opening = 0;
  }

  get isOpen() { return this.dialog.open; }
  get busy() { return Boolean(this.loading); }
  get uiLang() { return isKorean(this.lang) ? 'ko' : 'en'; }
  text(map) { return map?.[this.lang] ?? map?.[this.uiLang]; }
  tr(ko, en) { return isKorean(this.lang) ? ko : en; }
  label(row) { return row[isKorean(this.lang) ? 1 : 2]; }

  /** `user` is the id of the account, or null for a guest. `resume` goes on
   * to the character at once, after a sign-in for example. `draft` says that a
   * character waits, which a player must not lose by accident. */
  async open({ lang, user = null, choice = null, resume = false, draft = false }) {
    const normalized = normalizeLocale(lang) ?? 'ko';
    this.lang = normalized;
    this.otherLang = isKorean(normalized) ? 'en' : normalized;
    this.user = user;
    this.draft = draft;
    this.leaving = false;
    this.unfolded = new Set();
    this.onlyChanged = false;
    this.tab = 'default';
    this.query = '';
    this.obsolete = false;
    this.side = 'all';
    this.cursor = { all: null, order: null, options: null };
    this.notice = '';
    this.problem = null;
    this.optionError = null;
    this.loading = null;
    const version = ++this.opening;
    this.wait(this.tr('모드 목록을 읽는 중…', 'Reading the list of mods…'));
    if (!this.isOpen) this.dialog.showModal();
    try {
      const index = await loadIndex();
      if (!this.isOpen || version !== this.opening) return;
      this.index = index;
      this.world = newWorld(index, choice);
      this.pages = PAGES.filter(([id]) => (id !== 'mods' || index.open) && (id !== 'options' || index.options.size));
      if (this.pages.length < 2) return this.finish(null);
      this.page = this.pages[0][0];
      this.shell();
      // A guest comes back to change the mods, which need an account.
      if (resume && (user || usesDefaultMods(index, this.world))) this.start();
    } catch {
      if (!this.isOpen || version !== this.opening) return;
      const error = make('p', 'cg-bad', this.tr('모드 목록을 불러오지 못했습니다.', 'Could not load the list of mods.'));
      error.id = 'wd-title';
      error.setAttribute('role', 'alert');
      this.dialog.replaceChildren(box('cg-loading', error,
        button(this.tr('다시 시도', 'Retry'), () => this.open({ lang: this.lang, user, choice, resume, draft }), 'cg-primary'),
        button(this.tr('닫기', 'Close'), () => this.close())));
      this.dialog.querySelector('button').focus();
    }
  }

  wait(message) {
    this.dialog.dataset.step = 'loading';
    const title = make('p', '', message);
    title.id = 'wd-title';
    title.setAttribute('role', 'status');
    this.dialog.replaceChildren(box('cg-loading', title,
      button(this.tr('취소', 'Cancel'), () => this.close(), 'cg-link')));
  }

  close() {
    ++this.opening;
    this.loading?.abort();
    this.loading = null;
    this.dialog.close();
    this.onClose?.();
  }

  /** Give the choice on without the menu taking the focus in between. */
  finish(key) {
    ++this.opening;
    this.loading = null;
    this.dialog.close();
    const { index, world } = this;
    const name = world.name.trim();
    const options = Object.fromEntries(changedOptions(index, world).map((id) => [id, world.options[id]]));
    this.onDone({
      choice: world, key, mods: key ? world.mods : null, rules: creationRules(index, world),
      count: modCount(index, world.mods), name,
      setup: isPlainWorld(index, world) ? null : { ...(name && { name }), ...(key && { mods: world.mods }), options },
    });
  }

  escape() {
    if (this.busy) this.stop();
    else if (this.query) this.unfilter();
    else this.leave();
  }

  /** Back to the menu. A waiting character is only given up on the second try. */
  leave() {
    if (this.draft && !this.leaving) {
      this.say(this.tr('만들던 캐릭터도 사라집니다. 메뉴로 돌아가려면 한 번 더 누르세요.',
        'This also discards your character. Press again to return to the menu.'), true);
      this.leaving = true;
    } else this.close();
  }

  shell() {
    const t = (ko, en) => this.tr(ko, en);
    this.dialog.dataset.step = this.page;
    const title = make('h1', '', t('월드 생성', 'World creation'));
    title.id = 'wd-title';
    this.identity = box('cg-identity');
    const nextLang = isKorean(this.lang) ? (this.otherLang ?? 'en') : 'ko';
    this.locale = button('F2  ' + htmlLangTag(nextLang).toUpperCase(), () => this.switchLanguage(), 'cg-link', 'wd-language');
    this.quit = button(t('닫기', 'Close'), () => this.leave(), 'cg-link', 'wd-close');
    this.quit.prepend(span('[Esc] ', 'cg-key'));
    const top = box('cg-top', span('@', 'cg-mark'), title, this.identity, this.locale, this.quit);
    this.tabs = make('nav', 'cg-tabs');
    this.tabs.setAttribute('aria-label', title.textContent);
    this.pages.forEach((page, i) => {
      const tab = button(this.label(page), () => this.go(page[0]), 'cg-tab', 'wd-tab-' + page[0]);
      tab.prepend(span(String(i + 1), 'cg-num'));
      this.tabs.append(tab);
    });
    this.tools = box('cg-budget wd-tools');
    this.body = box('cg-body');
    this.feedback = box('cg-feedback');
    this.feedback.setAttribute('role', 'status');
    this.previous = button('', () => this.back(), 'cg-prev', 'wd-back');
    this.forward = button('', () => this.start(), 'cg-primary', 'wd-next');
    this.keys = span('', 'cg-keys');
    this.dialog.replaceChildren(top, this.tabs, this.tools, this.body, this.feedback,
      box('cg-bottom', this.previous, this.keys, this.forward));
    this.render();
    // Enter alone goes on with the mods of the server.
    this.forward.focus({ preventScroll: true });
  }

  go(page) {
    if (this.busy) return;
    const restored = this.optionError?.before;
    this.optionError = null;
    this.page = page;
    this.query = '';
    this.notice = '';
    this.problem = null;
    this.render();
    if (restored !== undefined) {
      this.say(this.tr(`범위를 벗어나 이전 값(${restored})으로 되돌렸습니다.`, `Out of range; restored ${restored}.`), true);
    }
    document.getElementById('wd-tab-' + page).focus({ preventScroll: true });
  }

  get at() { return this.pages.findIndex(([id]) => id === this.page); }

  back() {
    if (this.busy) this.stop();
    else if (this.at > 0) this.go(this.pages[this.at - 1][0]);
    else this.leave();
  }

  /** Let the server load the mods, and go on to the character with them. This
   * works from every page, because a world is complete at any time. */
  async start() {
    if (this.busy) return;
    if (this.optionError && this.page === 'options') {
      const { min, max, percent, value } = this.optionError;
      const unit = percent ? '%' : '';
      this.say(this.tr(
        `설정 값이 올바르지 않습니다(${value}). ${min}${unit}–${max}${unit} 사이의 값을 입력하거나 Enter로 이전 값을 되돌리세요.`,
        `Invalid option value (${value}). Enter a value between ${min}${unit} and ${max}${unit}, or press Enter to restore the previous value.`,
      ), true);
      return document.getElementById('wd-value')?.focus();
    }
    this.optionError = null;
    if (nameProblem(this.world.name)) {
      if (this.page !== 'finish') this.go('finish');
      return document.getElementById('wd-name').focus();
    }
    if (isPlainWorld(this.index, this.world)) return this.finish(null);
    const plainMods = usesDefaultMods(this.index, this.world);
    if (!plainMods && !this.user) return this.needAccount();
    const loading = new AbortController();
    this.loading = loading;
    this.problem = null;
    this.ahead = 0;
    this.status();
    try {
      // As in BN, a world without a name gets one at the end. It can also do
      // without.
      if (!this.world.name.trim()) {
        const name = await randomName(this.lang, loading.signal).catch(() => '');
        if (this.loading !== loading) return;
        this.world.name = name;
      }
      const key = plainMods ? null : await loadMods(this.world.mods, {
        user: this.user, signal: loading.signal,
        onWait: (ahead) => {
          if (this.loading !== loading || ahead === this.ahead) return;
          this.ahead = ahead;
          this.status();
        },
      });
      if (this.loading === loading) this.finish(key);
    } catch (error) {
      if (this.loading !== loading) return;
      this.loading = null;
      if (error.message === 'auth' || error.message === 'account_changed') return this.needAccount();
      this.problem = error.answer ?? { error: 'offline' };
      // The server may have other mods than when this page was opened.
      if (['mods_missing', 'mods_obsolete', 'mods_scripts'].includes(this.problem.error)) catalog = null;
      this.status();
      this.forward.focus();
    }
  }

  needAccount() {
    ++this.opening;
    this.dialog.close();
    this.onAccount(this.world);
  }

  stop() {
    this.loading?.abort();
    this.loading = null;
    this.status();
    this.forward.focus();
  }

  switchLanguage() {
    if (!this.tabs?.isConnected) return;
    const current = normalizeLocale(this.lang) ?? 'ko';
    const other = isKorean(current) ? (this.otherLang ?? 'en') : current;
    this.otherLang = other;
    this.lang = isKorean(current) ? other : 'ko';
    this.onLanguage?.(this.lang);
    this.notice = '';
    this.optionError = null;
    const id = document.activeElement?.id;
    const inList = document.activeElement?.closest('.wd-list');
    this.shell();
    if (inList) this.focusRow();
    else if (id) document.getElementById(id)?.focus({ preventScroll: true });
  }

  /** The mods of the world as the player reads them. */
  summary() {
    const count = modCount(this.index, this.world.mods);
    return usesDefaultMods(this.index, this.world) ? this.tr('기본 모드', 'Default mods') :
      count ? this.tr('모드 ' + count + '개', count + (count === 1 ? ' mod' : ' mods')) : this.tr('모드 없음', 'No mods');
  }

  status() {
    const t = (ko, en) => this.tr(ko, en);
    this.identity.replaceChildren(span(this.summary()));
    let message = this.notice;
    if (this.busy) {
      message = this.ahead > 0
        ? t(`다른 모드를 먼저 불러오고 있습니다. 앞에 ${this.ahead}개가 있습니다.`, `Other mods load first. ${this.ahead} before yours.`)
        : t('모드를 불러오는 중입니다. 잠시 기다리세요…', 'Loading your mods. This takes a moment…');
    } else if (this.problem) {
      message = worldError(this.problem, this.uiLang) ??
        t('서버에 연결할 수 없습니다. 다시 시도하세요.', 'Cannot reach the server. Please try again.');
    }
    this.feedback.hidden = !message;
    this.feedback.classList.toggle('cg-bad', Boolean(this.problem) || this.warned === message);
    this.feedback.replaceChildren(span(message));
    if (this.problem?.error === 'mods_full') {
      this.feedback.append(button(t('기본 모드로 계속', 'Use the default mods'), () => {
        this.world.mods = [...this.index.defaults];
        this.start();
      }, 'cg-link', 'wd-use-default'));
    }
    this.previous.textContent = this.busy ? t('취소', 'Cancel') : this.at > 0 ? t('‹ 이전', '‹ Previous') : t('‹ 돌아가기', '‹ Back');
    this.forward.textContent = this.busy ? t('불러오는 중…', 'Loading…') : this.problem ? t('다시 시도', 'Retry') :
      t('캐릭터 만들기 ›', 'Character ›');
    this.forward.disabled = this.busy;
    this.locale.disabled = this.busy;
    this.body.inert = this.tools.inert = this.tabs.inert = this.busy;
  }

  render() {
    this.dialog.dataset.step = this.page;
    for (const tab of this.tabs.children) {
      if (tab.id === 'wd-tab-' + this.page) tab.setAttribute('aria-current', 'step');
      else tab.removeAttribute('aria-current');
    }
    this.body.dataset.page = this.page;
    delete this.body.dataset.side;
    this.lists = {};
    this.search = null;
    this[this.page + 'Page']();
    this.status();
  }

  searchBox(placeholder) {
    this.search = input('wd-filter', this.query, placeholder);
    this.search.type = 'search';
    this.search.setAttribute('aria-label', placeholder);
    this.search.addEventListener('input', () => this.find(this.search.value));
    return box('cg-search', span('/', 'cg-key'), this.search);
  }

  panel(label) {
    this.right = box('cg-right wd-about');
    this.right.id = 'wd-about';
    this.right.tabIndex = 0;
    this.right.setAttribute('role', 'region');
    this.right.setAttribute('aria-label', label);
    return this.right;
  }

  modsPage() {
    const t = (ko, en) => this.tr(ko, en);
    const chips = box('cg-filters');
    for (const [id, ko, en] of MOD_TABS) {
      const chip = button(t(ko, en), () => this.setTab(id), 'cg-chip', 'wd-category-' + id);
      chip.dataset.tab = id;
      chips.append(chip);
    }
    this.old = button(t('폐기된 모드', 'Obsolete'), () => this.toggleObsolete(), 'cg-chip', 'wd-obsolete');
    this.old.setAttribute('aria-keyshortcuts', 'o');
    chips.append(this.old);
    this.tools.replaceChildren(chips, this.searchBox(t('모드 검색', 'Filter mods')));

    this.heads = {};
    const head = (side, text) => {
      this.heads[side] = button('', () => this.turn(side), 'wd-head', 'wd-head-' + side);
      this.heads[side].dataset.text = text;
      this.lists[side] = box('cg-list wd-list');
      this.lists[side].dataset.side = side;
      this.lists[side].setAttribute('role', 'group');
      this.lists[side].setAttribute('aria-labelledby', 'wd-head-' + side);
    };
    head('all', t('모드 목록', 'Mod List'));
    head('order', t('모드 적용 순서', 'Mod Load Order'));
    this.body.replaceChildren(this.heads.all, this.heads.order, this.lists.all, this.lists.order,
      this.panel(t('모드 설명', 'About the mod')));
    this.keys.textContent = t('Enter 넣기·빼기   ←→ 목록   +− 순서   /  검색', 'Enter Add / remove   ←→ List   +− Order   /  Filter');
    this.renderMods();
  }

  rows(side) {
    return side === 'all' ? listMods(this.index, this) : this.world.mods.map((id) => this.index.mods.get(id) ?? { id });
  }

  renderMods() {
    for (const chip of this.tools.querySelectorAll('[data-tab]')) {
      chip.setAttribute('aria-pressed', String(!this.query && chip.dataset.tab === this.tab));
    }
    this.old.setAttribute('aria-pressed', String(this.obsolete));
    this.body.dataset.side = this.side;
    for (const side of ['all', 'order']) this.renderList(side);
    this.about();
  }

  renderList(side) {
    const list = this.lists[side];
    const rows = this.rows(side);
    const active = side === this.side;
    if (!rows.some((mod) => mod.id === this.cursor[side])) this.cursor[side] = rows[0]?.id ?? null;
    const count = side === 'order' ? modCount(this.index, this.world.mods) : rows.length;
    const head = this.heads[side];
    // BN frames the title of the active list with red angle brackets.
    head.replaceChildren(span('< ', 'wd-mark'), span(head.dataset.text), span(' ' + count, 'cg-count'), span(' >', 'wd-mark'));
    head.setAttribute('aria-pressed', String(active));
    const scroll = list.scrollTop;
    const nodes = [];
    let category = null;
    for (const mod of rows) {
      const name = this.text(mod.category_name) ?? this.tr('없는 모드', 'MISSING MODS');
      if (name !== category) {
        category = name;
        nodes.push(make('div', 'wd-group', name));
      }
      nodes.push(this.row(side, mod, active));
    }
    if (!rows.length) {
      nodes.push(make('p', 'cg-empty', this.query ? this.tr('검색 결과가 없습니다.', '--NO MATCHES--') :
        this.tr('사용할 수 있는 모드가 없습니다.', '--NO AVAILABLE MODS--')));
    }
    list.replaceChildren(...nodes);
    list.scrollTop = scroll;
  }

  row(side, mod, active) {
    const t = (ko, en) => this.tr(ko, en);
    const { id } = mod;
    const current = id === this.cursor[side];
    const chosen = this.world.mods.includes(id);
    const row = box('cg-row');
    row.dataset.id = id;
    row.classList.toggle('is-current', current && active);
    row.classList.toggle('is-picked', side === 'all' && chosen);
    row.classList.toggle('is-off', side === 'all' && !chosen && Boolean(mod.obsolete || blockedMod(this.index, id)));
    const pick = button('', () => this.point(side, id), 'cg-pick');
    pick.tabIndex = current ? 0 : -1;
    pick.append(span(current && active ? '»' : side === 'all' && chosen ? '◆' : ' ', 'cg-marker'),
      span((this.text(mod.name) ?? 'N/A') + (mod.obsolete ? ' *' : ''), 'cg-label'));
    if (side === 'all' && chosen) pick.append(span(t('적용', 'Active'), 'cg-hint'));
    row.append(pick);
    const act = (text, name, action, off = false) => {
      const control = button(text, action, 'cg-adjust');
      control.setAttribute('aria-label', (this.text(mod.name) ?? id) + ' ' + name);
      control.title = name;
      control.disabled = off;
      control.tabIndex = current ? 0 : -1;
      row.append(control);
    };
    if (side === 'order') {
      act('▲', t('위로', 'Move up'), () => this.shift(id, -1), Boolean(moveMod(this.index, this.world.mods, id, -1).error));
      act('▼', t('아래로', 'Move down'), () => this.shift(id, 1), Boolean(moveMod(this.index, this.world.mods, id, 1).error));
    }
    if (!(mod.core && chosen)) {
      act(chosen ? '−' : '+', chosen ? t('빼기', 'Remove') : t('넣기', 'Add'), () => {
        this.cursor[side] = id;
        this.side = side;
        this.toggle(id);
      }, !chosen && Boolean(blockedMod(this.index, id) || mod.obsolete));
    }
    return row;
  }

  /** Move the cursor to a row, and the focus with it. */
  point(side, id) {
    this.side = side;
    this.cursor[side] = id;
    this.say('');
    this.renderMods();
    this.focusRow();
  }

  focusRow() {
    const list = this.lists.options ?? this.lists[this.side];
    const row = list.querySelector('.is-current');
    if (!row) return (this.heads?.[this.side] ?? this.search).focus({ preventScroll: true });
    row.querySelector('.cg-pick').focus({ preventScroll: true });
    // Only the list scrolls, and it shows the category of its first mod.
    const above = row.previousElementSibling;
    const top = above?.matches('.wd-group') ? above : row;
    const place = list.getBoundingClientRect();
    const [from, to] = [top.getBoundingClientRect().top, row.getBoundingClientRect().bottom];
    if (from < place.top) list.scrollTop -= place.top - from;
    else if (to > place.bottom) list.scrollTop += to - place.bottom;
  }

  turn(side) {
    this.side = side;
    this.renderMods();
    this.focusRow();
  }

  setTab(id) {
    this.tab = id;
    this.query = this.search.value = '';
    this.side = 'all';
    this.cursor.all = null;
    this.renderMods();
    this.lists.all.scrollTop = 0;
  }

  toggleObsolete() {
    this.obsolete = !this.obsolete;
    this.renderMods();
  }

  find(text) {
    this.query = text;
    this.say('');
    if (this.search.value !== text) this.search.value = text;
    if (this.page === 'options') {
      this.cursor.options = null;
      return this.renderOptions();
    }
    this.side = 'all';
    this.cursor.all = null;
    this.renderMods();
    this.lists.all.scrollTop = 0;
  }

  /** Show the whole list again around the row that the search found. */
  unfilter() {
    const { side, cursor } = this;
    const found = { ...cursor };
    const inList = document.activeElement?.closest('.wd-list');
    const mod = found[side];
    this.find('');
    if (!inList) return;
    if (this.page === 'options') {
      const group = this.index.options.get(found.options)?.group;
      if (group) this.unfolded.add(group.id);
      return this.pointOption(found.options);
    }
    const about = this.index.mods.get(mod);
    if (side === 'all' && about) this.tab = about.tab;
    if (this.rows(side).some(({ id }) => id === mod)) this.point(side, mod);
    else this.focusRow();
  }

  say(message, bad = false) {
    this.leaving = false;
    this.problem = null;
    this.notice = message;
    this.warned = bad ? message : null;
    this.status();
  }

  names(ids) { return ids.map((id) => this.text(this.index.mods.get(id)?.name) ?? id).join(', '); }

  toggle(id) {
    const list = this.world.mods;
    const chosen = list.includes(id);
    if (chosen && this.index.mods.get(id)?.core) {
      return this.say(this.tr('핵심 게임 데이터는 뺄 수 없습니다.', 'The core game data has to stay.'), true);
    }
    const old = !chosen && this.index.mods.get(id)?.obsolete;
    const next = chosen ? removeMod(this.index, list, id) : old ? {
      error: { ko: '폐기된 모드는 새 월드에 넣을 수 없습니다.', en: 'A new world cannot use an obsolete mod.' },
    } : addMod(this.index, list, id);
    if (next.error) return this.say(this.text(next.error), true);
    this.world.mods = next.list;
    const others = (next.added ?? next.removed).filter((other) => other !== id);
    if (chosen && this.side === 'order') {
      // Stay at the same place of the list instead of its start.
      this.cursor.order = next.list[Math.min(list.indexOf(id), next.list.length - 1)];
    }
    this.renderMods();
    this.say(!others.length ? '' : chosen
      ? this.tr('이 모드가 필요한 모드도 뺐습니다: ', 'Also removed, because they need it: ') + this.names(others)
      : this.tr('필요한 모드도 넣었습니다: ', 'Also added, because it needs them: ') + this.names(others));
    this.focusRow();
  }

  shift(id, by) {
    this.side = 'order';
    this.cursor.order = id;
    const next = moveMod(this.index, this.world.mods, id, by);
    if (next.list) this.world.mods = next.list;
    this.renderMods();
    this.say(this.text(next.error) ?? '', true);
    this.focusRow();
  }

  about() {
    const t = (ko, en) => this.tr(ko, en);
    const mod = this.index.mods.get(this.cursor[this.side]);
    this.right.scrollTop = 0;
    this.right.replaceChildren();
    if (!mod) return;
    const title = make('h2', 'cg-detail-title', this.text(mod.name));
    title.append(span(' [' + mod.id + ']', 'cg-count'));
    this.right.append(title);
    const chosen = this.world.mods.includes(mod.id);
    const warn = (text, css = 'cg-bad') => this.right.append(make('p', 'wd-note ' + css, text));
    const blocked = blockedMod(this.index, mod.id);
    if (mod.obsolete) warn(t('폐기된 모드입니다. 새 월드에는 넣을 수 없습니다.', 'This mod is obsolete. A new world cannot use it.'));
    else if (blocked) warn(this.text(blocked));
    else if (mod.lacks) warn(this.text(mod.lacks), 'cg-cost');
    this.right.append(make('p', 'cg-copy', this.text(mod.description)));
    const detail = (label, text, css = '') => {
      if (text) this.right.append(box('cg-detail', span(label, 'cg-sub'), span(text, css)));
    };
    const titles = (ids) => ids.map((id) => modTitle(this.index, id, this.uiLang)).join(', ');
    detail(t('필요한 모드', 'Dependencies'), titles(needsOf(this.index, mod.id).filter((id) => !this.index.mods.get(id)?.core)));
    const others = conflictsWith(this.index, mod.id, [...this.index.mods.keys()]);
    const now = others.some((id) => this.world.mods.includes(id));
    detail(t('충돌하는 모드', 'Conflicts'), titles(others), !chosen && now ? 'cg-bad' : '');
    detail(t('만든 이', 'Authors'), mod.authors.join(', '));
    detail(t('관리', 'Maintainers'), mod.maintainers.join(', '));
    detail(t('버전', 'Version'), mod.version);
  }

  key(event) {
    event.stopPropagation();
    if (event.isComposing) {
      if (event.key === 'Escape') event.preventDefault();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const { key, target } = event;
    if (key === 'Escape') {
      event.preventDefault();
      if (!event.repeat) this.escape();
      return;
    }
    if (!this.tabs?.isConnected || this.busy) return;
    if (key === 'F2') {
      event.preventDefault();
      return this.switchLanguage();
    }
    if (target.matches('input, select, textarea')) {
      if (['Enter', 'ArrowDown'].includes(key) && (target === this.search || (key === 'Enter' && target.id === 'wd-value'))) {
        event.preventDefault();
        const restored = key === 'Enter' && target.id === 'wd-value' ? this.optionError?.before : undefined;
        this.optionError = null;
        if (this.page === 'options') this.renderOptions();
        if (restored !== undefined) {
          this.say(this.tr(`범위를 벗어나 이전 값(${restored})으로 되돌렸습니다.`, `Out of range; restored ${restored}.`), true);
        }
        this.focusRow();
      } else if (key === 'Enter' && target.id === 'wd-name' && !event.repeat) {
        event.preventDefault();
        this.start();
      }
      return;
    }
    if (/^[1-9]$/.test(key) && Number(key) <= this.pages.length) {
      event.preventDefault();
      return this.go(this.pages[Number(key) - 1][0]);
    }
    if (event.repeat && (key === 'Enter' || key === ' ') && target.matches('button')) {
      event.preventDefault();
      return;
    }
    if (key === 'Enter' && (target.matches('.cg-tab[aria-current]') || target === this.dialog)) {
      event.preventDefault();
      if (!event.repeat) this.start();
    } else if (this.page === 'finish') return;
    else if (key === '/') {
      event.preventDefault();
      this.search.focus();
      this.search.select();
    } else if (key === 'v') {
      event.preventDefault();
      this.right.focus();
    } else if (this.page === 'mods') this.modKey(event, key, target);
    else this.optionKey(event, key, target);
  }

  /** The place that a cursor key leads to, or null for another key. */
  moved(key, length, at) {
    const steps = { ArrowDown: 1, j: 1, ArrowUp: -1, k: -1, PageDown: 10, PageUp: -10, Home: -Infinity, End: Infinity };
    if (!Object.hasOwn(steps, key) || !length) return null;
    const by = steps[key];
    // One step wraps around like in BN. A page stops at the end.
    return Math.abs(by) === 1 ? (at + by + length) % length : Math.max(0, Math.min(length - 1, at + by));
  }

  modKey(event, key, target) {
    const row = target.closest?.('.wd-list');
    if (target === this.right && ['ArrowDown', 'ArrowUp', 'PageDown', 'PageUp'].includes(key)) return;
    const take = () => event.preventDefault();
    const rows = this.rows(this.side);
    const next = this.moved(key, rows.length, rows.findIndex((mod) => mod.id === this.cursor[this.side]));
    if (next !== null) {
      take();
      this.point(this.side, rows[next].id);
    } else if (key === 'ArrowLeft' || key === 'ArrowRight') {
      take();
      this.turn(key === 'ArrowLeft' ? 'all' : 'order');
    } else if (key === '<' || key === '>') {
      take();
      const at = MOD_TABS.findIndex(([id]) => id === this.tab);
      this.setTab(MOD_TABS[(at + (key === '>' ? 1 : -1) + MOD_TABS.length) % MOD_TABS.length][0]);
      this.focusRow();
    } else if ((key === '+' || key === '=' || key === '-') && this.side === 'order') {
      take();
      this.shift(this.cursor.order, key === '-' ? 1 : -1);
    } else if (key === 'o') {
      take();
      if (!event.repeat) this.toggleObsolete();
      this.focusRow();
    } else if (key === 'Enter') {
      if (event.repeat) take();
      else if (row && target.matches('.cg-pick') && this.cursor[this.side]) {
        take();
        this.toggle(this.cursor[this.side]);
      }
    }
  }

  optionsPage() {
    const t = (ko, en) => this.tr(ko, en);
    this.changed = button(t('바꾼 설정만', 'Changed only'), () => {
      this.onlyChanged = !this.onlyChanged;
      this.renderOptions();
    }, 'cg-chip', 'wd-changed');
    this.reset = button(t('모두 기본값으로', 'Reset all'), () => {
      this.world.options = {};
      this.renderOptions();
      this.say(t('모든 설정을 기본값으로 되돌렸습니다.', 'All options have their defaults again.'));
    }, 'cg-chip', 'wd-reset');
    this.tools.replaceChildren(box('cg-filters', this.changed, this.reset), this.searchBox(t('설정 검색', 'Filter options')));
    this.lists.options = box('cg-list wd-list');
    this.lists.options.setAttribute('role', 'group');
    this.lists.options.setAttribute('aria-label', t('월드 설정', 'World options'));
    this.body.replaceChildren(this.lists.options, this.panel(t('설정 설명', 'About the option')));
    this.keys.textContent = t('←→ 값 바꾸기   Enter 입력·펼치기   r 기본값   / 검색', '←→ Change   Enter Edit / unfold   r Default   / Filter');
    this.renderOptions();
  }

  /** The visible rows. The title of a group is a row that folds it. */
  optionRows() {
    const needle = this.query.trim().toLowerCase();
    const changed = this.onlyChanged && new Set(changedOptions(this.index, this.world));
    const rows = [];
    let group = null;
    for (const option of this.index.options.values()) {
      if (changed && !changed.has(option.id)) continue;
      if (needle && ![option.id, option.name.ko, option.name.en, option.group?.name.ko, option.group?.name.en]
        .some((text) => text?.toLowerCase().includes(needle))) continue;
      const open = needle || changed || !option.group || this.unfolded.has(option.group.id);
      if (option.group && option.group.id !== group) rows.push({ id: option.group.id, title: option.group, section: option.section, open });
      group = option.group?.id ?? null;
      if (open) rows.push({ id: option.id, option, section: option.section });
    }
    return rows;
  }

  renderOptions() {
    this.optionError = null;
    const t = (ko, en) => this.tr(ko, en);
    const rows = this.optionRows();
    const list = this.lists.options;
    this.changed.setAttribute('aria-pressed', String(this.onlyChanged));
    this.reset.disabled = !changedOptions(this.index, this.world).length;
    if (!rows.some(({ id }) => id === this.cursor.options)) this.cursor.options = rows[0]?.id ?? null;
    const nodes = [];
    rows.forEach((entry, i) => {
      const { id, option, title } = entry;
      const current = id === this.cursor.options;
      const row = box('cg-row');
      row.dataset.id = id;
      row.classList.toggle('is-current', current);
      // BN leaves an empty line between the parts of the page.
      if (i && rows[i - 1].section !== entry.section) row.classList.add('wd-gap');
      if (option?.group) row.classList.add('wd-inner');
      const pick = button('', () => {
        const again = this.cursor.options === id;
        this.pointOption(id);
        if (title && (again || !entry.open)) this.fold(id);
      }, 'cg-pick');
      pick.tabIndex = current ? 0 : -1;
      if (title) {
        pick.setAttribute('aria-expanded', String(Boolean(entry.open)));
        pick.append(span(entry.open ? '[-]' : '[+]', 'cg-marker wd-fold'), span(this.text(title.name), 'cg-label'));
      } else {
        const fixed = fixedOption(this.index, this.world, id);
        const value = optionValue(this.index, this.world, id);
        const other = !fixed && Object.hasOwn(this.world.options, id);
        row.classList.toggle('is-picked', other);
        row.classList.toggle('is-off', this.idle(option));
        pick.append(span(current ? '»' : other ? '◆' : ' ', 'cg-marker'), span(this.text(option.name), 'cg-label'));
        const show = span(showOption(option, value, this.uiLang), 'wd-value');
        if (fixed) pick.append(span(t('모드 고정', 'Set by mod'), 'cg-hint'), show);
        else {
          const act = (text, name, by) => {
            const control = button(text, () => {
              this.cursor.options = id;
              this.change(id, stepOption(option, value, by));
            }, 'cg-adjust');
            control.tabIndex = -1;
            control.setAttribute('aria-label', this.text(option.name) + ' ' + name);
            return control;
          };
          row.append(pick, act('‹', t('이전 값', 'previous value'), -1), show, act('›', t('다음 값', 'next value'), 1));
        }
        pick.setAttribute('aria-label', this.text(option.name) + ': ' + showOption(option, value, this.uiLang));
      }
      if (!pick.parentNode) row.append(pick);
      nodes.push(row);
    });
    if (!rows.length) {
      nodes.push(make('p', 'cg-empty', this.onlyChanged && !this.query ? t('바꾼 설정이 없습니다.', 'No option is changed.') :
        t('검색 결과가 없습니다.', 'No matches.')));
    }
    const scroll = list.scrollTop;
    list.replaceChildren(...nodes);
    list.scrollTop = scroll;
    this.aboutOption();
  }

  /** An option that has no effect, because another one is off. */
  idle(option) { return Boolean(option.requires) && optionValue(this.index, this.world, option.requires) !== true; }

  pointOption(id) {
    this.cursor.options = id;
    this.say('');
    this.renderOptions();
    this.focusRow();
  }

  fold(id) {
    if (!this.unfolded.delete(id)) this.unfolded.add(id);
    this.renderOptions();
    this.focusRow();
  }

  change(id, value) {
    if (fixedOption(this.index, this.world, id)) return;
    this.world.options = withOption(this.index, this.world.options, id, value);
    this.say('');
    this.renderOptions();
    this.focusRow();
  }

  aboutOption() {
    const t = (ko, en) => this.tr(ko, en);
    const id = this.cursor.options;
    const option = this.index.options.get(id);
    const { title } = this.optionRows().find((row) => row.id === id) ?? {};
    this.right.replaceChildren();
    if (!option && !title) return;
    this.right.append(make('h2', 'cg-detail-title', this.text((option ?? title).name)));
    this.right.append(make('p', 'cg-copy', this.text((option ?? title).description)));
    if (!option) return;
    const { kind } = option;
    const fixed = fixedOption(this.index, this.world, id);
    const value = optionValue(this.index, this.world, id);
    if (fixed) {
      this.right.append(make('p', 'wd-note cg-cost', t(`${modTitle(this.index, fixed.by, 'ko')} 모드가 정한 값입니다.`,
        `The mod ${modTitle(this.index, fixed.by, 'en')} sets this value.`)));
    } else if (this.idle(option)) {
      this.right.append(make('p', 'wd-note cg-cost', t(`'${this.index.options.get(option.requires).name.ko}'을(를) 켜야 적용됩니다.`,
        `This only counts while "${this.index.options.get(option.requires).name.en}" is on.`)));
    }
    if (kind.type === 'int' || kind.type === 'float') {
      const unit = kind.percent ? '%' : '';
      const edit = input('wd-value', String(value), '');
      edit.inputMode = kind.min < 0 ? 'text' : kind.type === 'int' ? 'numeric' : 'decimal';
      edit.disabled = Boolean(fixed);
      const error = make('p', 'cg-bad wd-note');
      error.id = 'wd-value-error';
      error.setAttribute('role', 'alert');
      error.hidden = true;
      edit.setAttribute('aria-describedby', error.id);
      const snapshot = () => ({
        has: Object.hasOwn(this.world.options, id),
        value: this.world.options[id],
      });
      let before = snapshot();
      edit.addEventListener('focus', () => {
        if (!this.optionError || this.optionError.id !== id) before = snapshot();
      });
      const syncRow = () => {
        const row = this.lists.options.querySelector('.is-current');
        if (!row) return;
        const text = showOption(option, optionValue(this.index, this.world, id), this.uiLang);
        row.querySelector('.wd-value').textContent = text;
        row.querySelector('.cg-pick').setAttribute('aria-label', this.text(option.name) + ': ' + text);
        row.classList.toggle('is-picked', Object.hasOwn(this.world.options, id));
        if (this.reset) this.reset.disabled = !changedOptions(this.index, this.world).length;
      };
      edit.addEventListener('input', () => {
        const typed = parseOption(option, edit.value);
        edit.setAttribute('aria-invalid', String(typed === null));
        if (typed === null) {
          if (before.has) this.world.options = { ...this.world.options, [id]: before.value };
          else if (Object.hasOwn(this.world.options, id)) {
            const next = { ...this.world.options };
            delete next[id];
            this.world.options = next;
          }
          syncRow();
          const kept = showOption(option, optionValue(this.index, this.world, id), this.uiLang);
          this.optionError = { id, value: edit.value, before: kept, min: kind.min, max: kind.max, percent: kind.percent };
          error.hidden = false;
          error.textContent = t(
            `${kind.min}${unit}–${kind.max}${unit} 사이의 값을 입력하세요. 현재 적용 값: ${kept}`,
            `Enter a value between ${kind.min}${unit} and ${kind.max}${unit}. Current value: ${kept}`,
          );
          return;
        }
        this.optionError = null;
        error.hidden = true;
        error.textContent = '';
        this.world.options = withOption(this.index, this.world.options, id, typed);
        syncRow();
      });
      this.right.append(field(t('값', 'Value') + ' (' + kind.min + ' – ' + kind.max + unit + ')', edit), error);
    } else if (kind.type === 'choice') {
      this.right.append(box('cg-filters', ...option.choices.map((choice) => {
        const pick = button(this.text(choice.name), () => this.change(id, choice.id), 'cg-chip');
        pick.setAttribute('aria-pressed', String(choice.id === value));
        pick.disabled = Boolean(fixed);
        return pick;
      })));
    }
    this.right.append(box('cg-detail', span(t('기본값', 'Default'), 'cg-sub'), span(showOption(option, option.default, this.uiLang))));
    if (!fixed && Object.hasOwn(this.world.options, id)) {
      this.right.append(button(t('기본값으로', 'Use the default'), () => this.change(id, option.default), 'cg-secondary', 'wd-default'));
    }
  }

  optionKey(event, key, target) {
    if (target === this.right && ['ArrowDown', 'ArrowUp', 'PageDown', 'PageUp'].includes(key)) return;
    const take = () => event.preventDefault();
    const rows = this.optionRows();
    const at = rows.findIndex(({ id }) => id === this.cursor.options);
    const next = this.moved(key, rows.length, at);
    const row = rows[at];
    if (next !== null) {
      take();
      this.pointOption(rows[next].id);
    } else if (!row) return;
    else if (['ArrowLeft', 'ArrowRight', '+', '=', '-'].includes(key)) {
      take();
      const by = ['ArrowLeft', '-'].includes(key) ? -1 : 1;
      if (row.option) this.change(row.id, stepOption(row.option, optionValue(this.index, this.world, row.id), by));
      else if (by > 0 !== Boolean(row.open)) this.fold(row.id);
    } else if (key === 'r' && row.option) {
      take();
      this.change(row.id, row.option.default);
    } else if (key === 'Enter' && target.matches('.cg-pick')) {
      take();
      if (event.repeat) return;
      if (row.title) this.fold(row.id);
      else if (['bool', 'choice'].includes(row.option.kind.type)) {
        this.change(row.id, stepOption(row.option, optionValue(this.index, this.world, row.id), 1));
      } else {
        const edit = document.getElementById('wd-value');
        edit?.focus();
        edit?.select();
      }
    }
  }

  finishPage() {
    const t = (ko, en) => this.tr(ko, en);
    const { index, world } = this;
    // The row stays, because the rows of the window are counted.
    this.tools.replaceChildren();
    this.keys.textContent = '';
    const left = box('cg-left');
    const name = input('wd-name', world.name, t('비워 두면 무작위로 정합니다', 'Left empty, it is chosen at random'));
    const error = make('p', 'cg-bad wd-note');
    error.id = 'wd-name-error';
    error.setAttribute('role', 'alert');
    const check = () => {
      const problem = nameProblem(name.value);
      name.setAttribute('aria-invalid', String(Boolean(problem)));
      error.hidden = !problem;
      error.textContent = this.text(problem) ?? '';
    };
    name.setAttribute('aria-describedby', error.id);
    name.addEventListener('input', () => {
      world.name = name.value;
      check();
    });
    const roll = button(t('무작위', 'Roll'), async () => {
      try {
        const found = await randomName(this.lang);
        if (!name.isConnected) return;
        name.value = world.name = found;
        check();
      } catch {
        this.say(t('서버에 연결할 수 없습니다. 다시 시도하세요.', 'Cannot reach the server. Please try again.'), true);
      }
    }, 'cg-link', 'wd-roll');
    check();
    const mods = box('wd-summary');
    for (const id of world.mods) mods.append(make('p', '', modTitle(index, id, this.uiLang)));
    left.append(field(t('월드 이름', 'World name'), name, roll), error,
      box('cg-section', make('h2', '', t('모드 적용 순서', 'Mod Load Order')), span(this.summary(), 'cg-count')), mods);
    left.append(...this.presets(name));
    const right = this.panel(t('바꾼 설정', 'Changed options'));
    const changed = changedOptions(index, world);
    right.append(box('cg-section', make('h2', 'cg-sub', t('바꾼 설정', 'Changed options')), span(String(changed.length), 'cg-count')));
    if (!changed.length) right.append(make('p', 'cg-empty', t('모든 설정이 기본값입니다.', 'Every option has its default.')));
    for (const id of changed) {
      const option = index.options.get(id);
      right.append(box('cg-detail', span(this.text(option.name), 'cg-sub'), span(showOption(option, world.options[id], this.uiLang) +
        '  (' + t('기본 ', 'default ') + showOption(option, option.default, this.uiLang) + ')')));
    }
    this.body.replaceChildren(left, right);
  }

  get presetKey() { return 'crt.worlds.v1.' + (this.user ?? 'guest'); }
  readPresets() { return readWorlds(localStorage.getItem(this.presetKey)); }

  /** Worlds that the player keeps in this browser, like the presets of a
   * character. The field for the name gives a new one its name. */
  presets(field) {
    const t = (ko, en) => this.tr(ko, en);
    const broken = () => this.say(t('이 브라우저의 프리셋을 읽거나 쓸 수 없습니다.', 'Could not read or write the presets in this browser.'), true);
    const save = button(t('프리셋으로 저장', 'Save as a preset'), () => {
      const name = field.value.trim();
      if (!name || nameProblem(name)) {
        this.say(t('프리셋으로 저장하려면 월드 이름을 먼저 정하세요.', 'Name the world to save it as a preset.'), true);
        return field.focus();
      }
      try {
        localStorage.setItem(this.presetKey, JSON.stringify(putWorld(this.readPresets(), this.world, name)));
      } catch { return broken(); }
      this.render();
      this.say(t(`'${name}' 프리셋을 이 브라우저에 저장했습니다.`, `Saved the preset "${name}" in this browser.`));
      document.getElementById('wd-save-preset').focus();
    }, 'cg-secondary', 'wd-save-preset');
    const list = box('cg-list wd-presets');
    let saved = [];
    try {
      saved = this.readPresets();
    } catch { list.append(make('p', 'cg-empty', t('프리셋을 읽을 수 없습니다.', 'Could not read presets in this browser.'))); }
    for (const preset of saved.filter(usableWorld)) {
      const pick = button('', () => {
        const { world, lost } = restoreWorld(this.index, preset);
        this.world = world;
        this.render();
        this.say(lost.length ? t('이 서버에서 쓸 수 없어서 뺀 모드: ', 'Left out, because this server cannot use them: ') + lost.join(', ') :
          t(`'${preset.name}' 프리셋을 불러왔습니다.`, `Loaded the preset "${preset.name}".`), lost.length > 0);
        document.getElementById('wd-name').focus({ preventScroll: true });
      }, 'cg-pick');
      const count = preset.mods.filter((id) => !this.index.mods.get(id)?.core).length;
      const changed = Object.keys(preset.options ?? {}).length;
      pick.append(span(preset.name, 'cg-label'), span(t(`모드 ${count} · 설정 ${changed}`, `Mods ${count} · Options ${changed}`), 'cg-hint'));
      const remove = button(t('삭제', 'Delete'), () => {
        if (!remove.classList.contains('cg-bad')) {
          // Some browsers do not focus a clicked button. Leaving it cancels.
          remove.focus({ preventScroll: true });
          remove.classList.add('cg-bad');
          remove.textContent = t('삭제 확인', 'Confirm');
          return;
        }
        try {
          const entry = JSON.stringify(preset);
          localStorage.setItem(this.presetKey, JSON.stringify(this.readPresets().filter((other) => JSON.stringify(other) !== entry)));
        } catch { return broken(); }
        this.render();
        document.getElementById('wd-save-preset').focus();
      }, 'cg-link');
      remove.addEventListener('blur', () => {
        remove.classList.remove('cg-bad');
        remove.textContent = t('삭제', 'Delete');
      });
      list.append(box('cg-row', pick, remove));
    }
    return [box('cg-section', make('h2', '', t('프리셋', 'Presets')), save), list];
  }
}
