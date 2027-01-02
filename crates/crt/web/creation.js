/** Keyboard and pointer UI for a BN survivor. A draft never mutates a game. */
import {
  STATS, availablePools, ageRange, builtInBionics, rollLocation, stepsFor, totalPoints, validHeight, creationError, description, displayName, filterRows, getPool,
  indexCatalog, keepValid, newDraft, normalize, randomName, randomSeed, replaceConflictingPerk, restorePreset, rollCharacter, rollTraits,
  purchasableIds, selectScenario, setPool, skillProgress, sortedChoices, stepSkill, suggestCharacter, stepStat, validName, validSeed,
} from './creation-model.js';
import { horizon } from './horizon.js';
import { NEW_GAME_ITEMS } from './lobby-protocol.js';
import { htmlLangTag, isKorean, normalizeLocale, resolveGameplayKey } from './protocol.js';

export const make = (tag, css, text) => {
  const element = document.createElement(tag);
  if (css) element.className = css;
  if (text !== undefined) element.textContent = text;
  return element;
};
export const box = (css, ...children) => {
  const container = make('div', css);
  container.append(...children);
  return container;
};
export const span = (text, css) => make('span', css, text);
export const button = (text, action, css = '', id) => {
  const el = make('button', css, text);
  el.type = 'button';
  if (id) el.id = id;
  el.addEventListener('click', action);
  return el;
};
export const field = (label, control, ...others) => {
  const title = make('label', 'cg-field-name', label);
  title.htmlFor = control.id;
  return box('cg-field', title, box('cg-field-controls', control, ...others));
};
export const input = (id, value, placeholder) => {
  const el = make('input', 'cg-input');
  el.id = id;
  el.autocomplete = 'off';
  el.spellcheck = false;
  el.value = value;
  el.placeholder = placeholder;
  return el;
};
const inlineList = (items) => items.length ? items.join(' · ') : '—';
const price = (cost) => span(cost > 0 ? '−' + cost : cost < 0 ? '+' + -cost : '0',
  'cg-price ' + (cost > 0 ? 'cg-cost' : cost < 0 ? 'cg-gain' : ''));

const SEARCHABLE = new Set(['scenario', 'profession', 'traits', 'bionics', 'skills']);
const catalogs = new Map();
const MAX_CATALOGS = 6;

/** The language, the mods of the world, which the server has loaded, and the
 * options of the world that change what a character can choose. */
const address = (lang, world) => '?lang=' + lang + (world?.key ? '&mods=' + world.key : '') + (world?.rules ? '&rules=' + world.rules : '');

/** Mods that nobody used for a while are gone from the server. Load them once
 * more, since the player still works on a character for them. */
export async function creationFetch(path, lang, world, init) {
  const options = { credentials: 'same-origin', redirect: 'error', ...init };
  const response = await fetch(path + address(lang, world), options);
  if (response.status !== 409 || !world?.reload) return response;
  await world.reload(init?.signal);
  return fetch(path + address(lang, world), options);
}

async function loadCatalog(lang, world) {
  const id = address(lang, world);
  if (!catalogs.has(id)) {
    const response = await creationFetch('/api/creation', lang, world);
    if (!response.ok) throw new Error('catalog');
    catalogs.set(id, indexCatalog(await response.json()));
    // A player who tries out mods must not fill the memory of the browser.
    if (catalogs.size > MAX_CATALOGS) catalogs.delete(catalogs.keys().next().value);
  }
  return catalogs.get(id);
}

/** Formats starting spell rows as `Name (Lv N)` joined with middots. */
export function formatStartingSpells(rows) {
  return rows?.length ? inlineList(rows.map((s) => `${s.name} (Lv ${s.level})`)) : '';
}

/** Effective scenario conditions after world starting-NPC overrides. */
export function scenarioConditions(row, preview, world, lang) {
  if (preview?.conditions) return preview.conditions;
  const opts = world?.setup?.options;
  const lone = isKorean(lang) ? '추가 생존자 없음' : 'No extra survivor';
  if (opts?.STATIC_NPC === false || opts?.STARTING_NPC === 'never') {
    return row.conditions.includes(lone) ? row.conditions : [lone, ...row.conditions];
  }
  if (opts?.STARTING_NPC === 'always') {
    return row.conditions.filter((text) => text !== lone);
  }
  return row.conditions;
}

/** Both single-player and lobby starts use the same menu and keyboard hints. */
export function renderCreationMenu(list, lang, selected, open, hover, choices = NEW_GAME_ITEMS) {
  const focused = list.contains(document.activeElement);
  const labelKey = isKorean(lang) ? 'ko' : 'en';
  list.replaceChildren();
  choices.forEach((item, index) => {
    const current = index === selected;
    const btn = button('', () => open(index), 'choice-item' + (current ? ' is-selected' : ''));
    btn.dataset.creation = item.id;
    btn.tabIndex = current ? 0 : -1;
    btn.setAttribute('aria-keyshortcuts', item.key);
    const title = span('', 'choice-title');
    title.append(span(current ? '»' : ' ', 'choice-cursor'),
      span('[' + item.key.toUpperCase() + ']', 'choice-key'), item[labelKey]);
    btn.append(title);
    btn.addEventListener('focus', () => btn.scrollIntoView({ block: 'nearest' }));
    btn.addEventListener('mouseenter', () => hover(index));
    btn.addEventListener('mouseleave', () => hover(null));
    list.append(btn);
  });
  if (focused) list.children[selected]?.focus({ preventScroll: true });
  else if (choices[selected]?.id === 'resume') list.children[selected]?.scrollIntoView({ block: 'nearest' });
}

export class CharacterCreator {
  /** `onWorld` goes back to the setup of the world. `explain` words the
   * refusals that belong to it. */
  constructor({ onPlay, onLanguage, onClose, onWorld, explain }) {
    this.onPlay = onPlay;
    this.onWorld = onWorld;
    this.explain = explain;
    this.onLanguage = onLanguage;
    this.onClose = onClose;
    this.dialog = make('dialog', 'cg');
    this.dialog.id = 'character-creator';
    this.dialog.setAttribute('aria-labelledby', 'cg-title');
    document.body.append(this.dialog);
    this.dialog.addEventListener('cancel', (e) => {
      e.preventDefault();
      if (this.confirming) this.back();
      else this.requestClose();
    });
    this.dialog.addEventListener('keydown', (e) => this.key(e));
    // A phone keyboard can shrink the viewport after the input has
    // received focus. Keep it above the fixed navigation buttons.
    const revealInput = () => {
      const input = document.activeElement;
      if (this.isOpen && this.dialog.contains(input) && input.matches('input')) {
        input.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      }
    };
    window.addEventListener('resize', revealInput);
    window.visualViewport?.addEventListener('resize', revealInput);
    this.request = 0;
    this.loading = 0;
  }

  get isOpen() { return this.dialog.open; }
  get o() { return this.draft.character; }
  get steps() { return stepsFor(this.catalog, this.o); }
  get tab() { return this.steps.findIndex(([id]) => id === this.step); }
  get toggles() { return this.step === 'traits' || this.step === 'bionics'; }
  get scene() { return this.catalog.scenarios.get(this.o.scenario); }
  get job() { return this.catalog.professions.get(this.o.profession); }
  get presetKey() { return 'crt.survivors.v1.' + this.account; }
  get catalogLang() { return isKorean(this.lang) ? 'ko' : 'en'; }
  tr(ko, en) { return isKorean(this.lang) ? ko : en; }
  name(row) { return displayName(row, this.o.female); }
  label(row) { return row[isKorean(this.lang) ? 1 : 2]; }

  async open({ lang, account = 'local', method = 'custom', draft = null, world = null, replaceSave = false }) {
    if (this.busy) return;
    const normalized = normalizeLocale(lang) ?? 'ko';
    this.lang = normalized;
    this.otherLang = isKorean(normalized) ? 'en' : normalized;
    const guest = this.account === 'guest' && method === 'resume' && draft && account.startsWith('account.');
    const playNow = method === 'default' || method === 'instant';
    const roll = playNow || method === 'random';
    // Play Now never authorizes replacing an existing single-player save.
    const direct = playNow && !replaceSave;
    const before = this.catalog;
    this.account = account;
    this.world = world;
    this.replaceSave = replaceSave;
    this.busy = false;
    this.pending = false;
    this.launchError = '';
    this.result = null;
    this.error = '';
    this.refusal = null;
    this.notice = this.lost = '';
    this.confirming = false;
    this.step = roll || ['resume', 'beginner'].includes(method) ? 'overview' : 'points';
    this.sortByName = { scenario: false, profession: false };
    this.pickingPreset = method === 'preset';
    this.resetSelection();
    this.progress(direct ? this.tr('생존자를 만드는 중…', 'Rolling a survivor…') :
      this.tr('캐릭터 생성 자료를 읽는 중…', 'Loading character data…'));
    if (!this.isOpen) this.dialog.showModal();
    const version = ++this.loading;
    try {
      const catalog = await loadCatalog(this.catalogLang, world);
      if (!this.isOpen || this.loading !== version) return;
      this.catalog = catalog;
      this.draft = draft ?? newDraft(catalog, randomName(this.catalogLang));
      const lost = draft ? keepValid(catalog, this.o, before) : [];
      if (lost.length) {
        this.notice = this.lost = this.tr('이 월드에 없어서 뺀 항목: ', 'Removed, because this world lacks it: ') + inlineList(lost);
      }
      if (guest) this.copyGuestPreset();
      if (roll) rollCharacter(catalog, this.draft, method === 'default');
      if (method === 'beginner') {
        suggestCharacter(catalog, this.draft.character);
        this.notice = this.tr('첫 생존자로 무난한 조합입니다. 무엇이든 바꿀 수 있습니다.',
          'A good first survivor. You can change anything.');
      }
      if (!direct) this.shell();
      this.refresh(0, roll, direct);
    } catch {
      if (!this.isOpen || this.loading !== version) return;
      const error = make('p', 'cg-bad', creationError('catalog', this.catalogLang));
      error.id = 'cg-title';
      error.setAttribute('role', 'alert');
      this.dialog.replaceChildren(box('cg-loading', error,
        button(this.tr('다시 시도', 'Retry'), () => this.open({ lang: this.lang, account, method, draft, world, replaceSave }), 'cg-primary'),
        button(this.tr('닫기', 'Close'), () => this.close())));
      this.dialog.querySelector('button').focus();
    }
  }

  progress(message) {
    this.dialog.dataset.step = 'loading';
    const title = make('p', '', message);
    title.id = 'cg-title';
    title.setAttribute('role', 'status');
    const panel = box('cg-loading', title);
    if (!this.busy) panel.append(button(this.tr('취소', 'Cancel'), () => this.close(), 'cg-link'));
    this.dialog.replaceChildren(panel);
  }

  requestClose() {
    if (this.busy || this.discard?.open) return;
    // Like BN, every tab asks, changed or not. The list of presets does not.
    if (!this.tabs?.isConnected || this.pickingPreset) return this.close();
    ++this.loading; // A pending language switch must not replace the question.
    this.discard.showModal();
  }

  discardPrompt() {
    const prompt = make('dialog', 'cg-discard');
    const title = make('h2', '', this.tr('메인 메뉴로 돌아갑니까?', 'Return to main menu?'));
    title.id = 'cg-discard-title';
    prompt.setAttribute('aria-labelledby', title.id);
    const keepEditing = () => {
      prompt.close();
      // A preview can replace the previously focused row while the prompt is open.
      if (prompt.contains(document.activeElement) || !this.dialog.contains(document.activeElement)) this.focusChoice();
    };
    const yes = button(this.tr('[Y] 예', '[Y] Yes'), () => this.close(), 'cg-prev', 'cg-discard-yes');
    const no = button(this.tr('[N] 아니요', '[N] No'), keepEditing, 'cg-prev', 'cg-discard-no');
    no.autofocus = true;
    prompt.append(title, box('cg-bottom', yes, no));
    prompt.addEventListener('cancel', (event) => {
      event.preventDefault();
      keepEditing();
    });
    prompt.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      // Under a Korean IME, Shift+Y/N can arrive as Process. Enter that
      // finishes text composition must never confirm a discard.
      const composing = event.isComposing || event.keyCode === 229 || event.key === 'Process';
      const shortcut = event.shiftKey && (event.code === 'KeyY' || event.code === 'KeyN');
      if (event.repeat || (composing && !shortcut)) return event.preventDefault();
      const key = resolveGameplayKey(event);
      if (key === 'F2') {
        event.preventDefault();
        this.switchLanguage();
      } else if (key === 'Y') yes.click();
      else if (key === 'N' || key === 'n') no.click();
      else if (key === 'ArrowLeft') yes.focus();
      else if (key === 'ArrowRight') no.focus();
    });
    return prompt;
  }

  close() {
    if (this.busy) return;
    ++this.loading;
    ++this.request;
    clearTimeout(this.timer);
    this.controller?.abort();
    this.discard?.close();
    this.dialog.close();
    this.onClose?.();
  }

  async switchLanguage() {
    if (this.busy || !this.tabs?.isConnected) return;
    const current = normalizeLocale(this.lang) ?? 'ko';
    const other = isKorean(current) ? (this.otherLang ?? 'en') : current;
    const lang = isKorean(current) ? other : 'ko';
    const version = ++this.loading;
    try {
      const catalog = await loadCatalog(isKorean(lang) ? 'ko' : 'en', this.world);
      if (!this.isOpen || this.busy || this.loading !== version) return;
      this.otherLang = other;
      this.lang = lang;
      this.catalog = catalog;
      this.onLanguage?.(lang);
      this.notice = '';
      const focus = document.activeElement;
      const inList = this.list?.contains(focus);
      const grant = focus?.dataset.grant;
      const focusId = focus?.dataset.returnFocus || focus?.id;
      const preset = this.pickingPreset && focus?.closest('.cg-row')?.querySelector('.cg-label')?.textContent;
      const caret = focus?.selectionStart == null ? null : [focus.selectionStart, focus.selectionEnd, focus.selectionDirection];
      if (this.query && !this.rows().some((row) => row.id === this.cursor)) {
        this.query = '';
        // Search can show a negative or cosmetic trait outside the active filter.
        const row = this.toggles && catalog[this.step].get(this.cursor);
        if (row && this.traitFilter !== 'selected') {
          this.traitFilter = row.points > 0 ? 'positive' : row.points < 0 ? 'negative' : 'neutral';
        }
      }
      const asking = this.discard.open;
      this.shell();
      this.refresh();
      if (asking) return this.requestClose();
      this.list?.querySelector('.is-current')?.scrollIntoView({ block: 'nearest' });
      const target = focusId ? document.getElementById(focusId) :
        focus?.matches('.cg-secondary') ? this.right.querySelector('.cg-secondary') : null;
      if (inList) this.focusChoice(focus.dataset.action);
      else if (preset) {
        // Other tabs can reorder or delete the saved presets while translating.
        const row = [...this.left.querySelectorAll('.cg-row')]
          .find((el) => el.querySelector('.cg-label').textContent === preset);
        const control = row?.querySelector(focus.matches('.cg-pick') ? '.cg-pick' : '.cg-link');
        (control ?? this.right).focus();
      } else if (grant || (target?.disabled && this.pending)) {
        // Wait off the launch tab while previewing translated style choices
        // and re-enabling Save preset and Start. A user focus change wins.
        const panel = this.right;
        const key = grant ? 'grant' : 'returnFocus';
        panel.dataset[key] = grant || focusId;
        panel.addEventListener('blur', () => { delete panel.dataset[key]; }, { once: true });
        panel.focus();
      } else {
        (target ?? this.right).focus();
        if (caret && focus.value === target?.value) target.setSelectionRange(...caret);
      }
    } catch {
      if (!this.isOpen || this.busy || this.loading !== version) return;
      this.notice = creationError('catalog', this.catalogLang);
      this.status();
    }
  }

  shell() {
    const t = (ko, en) => this.tr(ko, en);
    const title = make('h1', '', t('캐릭터 생성', 'Character creation'));
    title.id = 'cg-title';
    this.identity = box('cg-identity');
    this.quit = button(t('닫기', 'Close'), () => this.requestClose(), 'cg-link', 'cg-close');
    this.quit.prepend(span('[Esc] ', 'cg-key'));
    const nextLang = isKorean(this.lang) ? (this.otherLang ?? 'en') : 'ko';
    this.locale = button('F2  ' + htmlLangTag(nextLang).toUpperCase(), () => this.switchLanguage(), 'cg-link', 'cg-language');
    const top = box('cg-top', span('@', 'cg-mark'), title, this.identity, this.locale, this.quit);
    this.tabs = make('nav', 'cg-tabs');
    this.tabs.setAttribute('aria-label', title.textContent);
    this.tabs.addEventListener('focusin', (event) => {
      event.target.scrollIntoView({ inline: 'nearest', block: 'nearest' });
    });
    this.renderTabs();
    this.budget = box('cg-budget');
    this.budget.setAttribute('aria-live', 'polite');
    this.left = box('cg-left');
    this.right = box('cg-right');
    this.right.tabIndex = 0;
    this.right.id = 'cg-details';
    this.right.setAttribute('role', 'region');
    this.right.setAttribute('aria-label', t('선택 세부 정보', 'Selection details'));
    this.body = box('cg-body', this.left, this.right);
    this.feedback = box('cg-feedback');
    this.feedback.setAttribute('role', 'status');
    this.previous = button('', () => this.back(), 'cg-prev', 'cg-back');
    this.next = button('', () => this.advance(), 'cg-primary', 'cg-next');
    this.keys = span('', 'cg-keys');
    const bottom = box('cg-bottom', this.previous, this.keys, this.next);
    this.discard = this.discardPrompt();
    this.dialog.replaceChildren(top, this.tabs, this.budget, this.body, this.feedback, bottom, this.discard);
    this.render();
    this.focusStep();
  }

  // A replaced input or list row otherwise leaves focus on the document,
  // outside the modal's keyboard handler. Reveal the active tab on phones.
  focusStep() {
    const target = this.tabs.querySelector('[aria-current]') ?? this.left.querySelector('button') ?? this.next;
    target.focus({ preventScroll: true });
    target.scrollIntoView({ inline: 'nearest', block: 'nearest' });
  }

  renderTabs() {
    this.tabs.replaceChildren();
    this.steps.forEach((step, i) => {
      const tab = button(this.label(step), () => this.go(i), 'cg-tab', 'cg-tab-' + step[0]);
      tab.prepend(span(String(i + 1), 'cg-num'));
      this.tabs.append(tab);
    });
    if (!this.pickingPreset) this.tabs.children[this.tab].setAttribute('aria-current', 'step');
  }

  resetSelection() {
    this.query = '';
    this.traitFilter = 'positive';
    this.cursor = null;
    this.confirming = false;
  }

  go(index) {
    if (this.busy) return;
    this.pickingPreset = false;
    this.step = this.steps[Math.min(this.steps.length - 1, Math.max(0, index))][0];
    this.resetSelection();
    this.notice = '';
    this.render();
    this.focusStep();
    this.body.scrollTop = 0;
    this.right.scrollTop = 0;
    this.left.scrollTop = 0;
    this.list?.querySelector('.is-current')?.scrollIntoView({ block: 'nearest' });
  }

  back() {
    if (this.busy) return;
    if (this.confirming) {
      this.confirming = false;
      this.render();
    } else if (this.tab === 0 || this.pickingPreset) {
      if (this.world && this.onWorld) this.onWorld();
      else this.requestClose();
    } else this.go(this.tab - 1);
  }

  async advance() {
    if (this.busy) return;
    if (this.pickingPreset) return this.go(0);
    if (this.step !== 'overview') return this.go(this.tab + 1);
    if (this.next.disabled || this.problem()) return;
    // Lobby characters have separate directories. Solo games can reuse
    // the same save path, even when there are no unspent points.
    if (!this.confirming && (this.replaceSave || (!this.o.freeform && this.result.points.skills > 0))) {
      this.confirming = true;
      this.render();
      this.next.focus();
      return;
    }
    await this.launch();
  }

  async launch(direct = false) {
    this.busy = true;
    this.launchError = '';
    this.dialog.setAttribute('aria-busy', 'true');
    if (direct) this.progress(this.tr('세계를 생성하는 중…', 'Generating the world…'));
    else {
      this.status();
      this.body.inert = this.tabs.inert = true;
    }
    try {
      const draft = structuredClone(this.draft);
      draft.character.name = draft.character.name.trim();
      await this.onPlay(draft);
    } catch (error) {
      this.launchError = error.message || 'offline';
      this.refusal = error.answer;
      this.confirming = false;
    } finally {
      this.busy = false;
      this.dialog.removeAttribute('aria-busy');
      if (direct) {
        // Keep the same roll for a retry or a change of location or seed.
        if (this.isOpen && this.launchError) this.shell();
      } else {
        this.body.inert = this.tabs.inert = false;
        this.status();
        if (this.isOpen && this.launchError) this.focusStep();
      }
    }
  }

  validAge() {
    const { min, max } = ageRange(this.job);
    const age = this.o.age;
    return age === null || (Number.isInteger(age) && min <= age && age <= max);
  }

  problem() {
    if (!validSeed(this.draft.seed)) return 'invalid_seed';
    if (!validHeight(this.o.height_cm)) return 'invalid_height';
    if (!this.validAge()) return 'invalid_age';
    if (this.step === 'overview' && !validName(this.o.name)) return 'invalid_name';
    return '';
  }

  // Keep point balances and legal choices available during incomplete edits.
  // Only this preview copy gets defaults. Launch and presets use the draft.
  previewDraft() {
    const draft = structuredClone(this.draft);
    draft.character.name = null;
    if (!validSeed(draft.seed)) draft.seed = this.catalog.fixedSeed ?? '0';
    if (!validHeight(this.o.height_cm)) draft.character.height_cm = 175;
    if (!this.validAge()) draft.character.age = null;
    return draft;
  }

  refresh(delay = 0, roll = false, direct = false) {
    const request = ++this.request;
    clearTimeout(this.timer);
    this.controller?.abort();
    this.confirming = false;
    this.error = '';
    this.launchError = '';
    this.refusal = null;
    this.pending = true;
    if (!direct) this.status();
    this.timer = setTimeout(async () => {
      this.controller = new AbortController();
      const draft = this.previewDraft();
      // They decide on the first day.
      if (this.world?.setup) draft.options = this.world.setup.options;
      try {
        const response = await creationFetch('/api/creation/preview', this.catalogLang, this.world, {
          method: 'POST', signal: this.controller.signal,
          headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(draft),
        });
        const preview = await response.json();
        if (request !== this.request) return;
        if (!response.ok) throw new Error(preview.error);
        if (roll && !this.o.traits.length) {
          this.o.traits = rollTraits(this.catalog, preview);
          if (this.o.traits.length) return this.refresh(0, true, direct);
        } else if (roll && preview.traits.length === 1) {
          this.o.traits = replaceConflictingPerk(this.catalog, preview);
          return this.refresh(0, false, direct);
        }
        const removed = this.o.traits.filter((id) => !preview.traits.includes(id));
        const removedBionics = this.o.bionics.filter((id) => !preview.bionics.includes(id));
        if (removed.length || removedBionics.length) {
          const names = (ids, type) => inlineList(ids.map((id) => this.name(this.catalog[type].get(id))));
          this.notice = [
            this.lost,
            removed.length && this.tr('선택 조건이 바뀌어 해제된 특성 ', 'Removed incompatible traits ') + names(removed, 'traits'),
            removedBionics.length && this.tr('선택 조건이 바뀌어 해제된 바이오닉 ', 'Removed incompatible bionics ') +
              names(removedBionics, 'bionics'),
          ].filter(Boolean).join('  ');
        }
        this.lost = '';
        Object.assign(this.o, {
          traits: preview.traits,
          bionics: preview.bionics,
          styles: Object.fromEntries(preview.styles.map(({ grant, selected }) => [grant, selected])),
        });
        this.result = preview;
        this.previewLanguage = this.lang;
        this.pending = false;
        if (direct) {
          if (preview.valid && !this.problem()) return this.launch(true);
          return this.shell();
        }
        this.status();
        // Never replace focused text inputs on preview arrival.
        if (!this.pickingPreset) {
          if (this.toggles) this.renderList();
          if (this.step === 'overview') this.updateAge();
          if (this.step !== 'scenario') this.details();
        }
      } catch (err) {
        if (request !== this.request || err.name === 'AbortError') return;
        this.pending = false;
        this.error = err.message || 'offline';
        this.refusal = err.answer;
        if (direct) return this.shell();
        this.status();
      }
    }, delay);
  }

  status() {
    const t = (ko, en) => this.tr(ko, en);
    const p = this.result;
    const problem = this.problem();
    const { count: mods, name: world } = this.world ?? {};
    this.identity.replaceChildren(...(world ? [span(world), span(' / ', 'cg-dim')] : []), ...(mods ? [span(t('모드 ' + mods + '개', mods + (mods === 1 ? ' mod' : ' mods'))), span(' / ', 'cg-dim')] : []),
      span(this.name(this.scene)), span(' / ', 'cg-dim'), span(this.name(this.job)));
    this.budget.replaceChildren(span(t('남은 포인트', 'Points left'), 'cg-dim'));
    const add = (label, value) => this.budget.append(box('cg-balance', span(label), span(
      String(value ?? '…'), value < 0 ? 'cg-bad' : 'cg-gain',
    )));
    if (this.o.freeform) this.budget.append(span(t('자유 배분  ∞', 'Freeform  ∞'), 'cg-gain'));
    else if (this.o.single_pool) add(t('공용', 'Shared'), p?.points.skills);
    else {
      add(t('능력치', 'Stats'), p?.points.stats);
      add(t('특성', 'Traits'), p?.points.traits);
      add(t('기술', 'Skills'), p?.points.skills);
    }
    this.budget.append(span(this.pending ? t('계산 중…', 'Updating…') :
      this.pickingPreset ? t('프리셋', 'Presets') : (this.tab + 1) + ' / ' + this.steps.length, 'cg-page'));
    const limit = this.catalog.rules.trait_limit;
    const overTraits = p && (p.advantages > limit || p.disadvantages > limit);
    const invalid = p && !p.valid && !this.pending;
    let message = this.notice;
    if (invalid) message = overTraits
      ? t(`장점과 단점은 각각 최대 ${limit}포인트입니다.`, `Advantages and disadvantages each have a ${limit}-point limit.`)
      : t('포인트가 부족합니다. 빨간색으로 표시된 항목의 배분을 조정하세요.', 'Not enough points. Adjust the pools shown in red.');
    const failure = problem || this.error || this.launchError;
    if (failure === 'start_failed' && this.world?.rules?.includes('c')) {
      // Shelters and most buildings stand beside a city, as in BN.
      message = t('도시가 없는 월드에는 이 장소가 없을 수 있습니다. 다른 시작 위치나 시나리오를 고르세요.',
        'A world without cities may lack this place. Choose another location or scenario.');
    } else if (failure) message = (!problem && this.refusal && this.explain?.(this.refusal, this.catalogLang)) || creationError(failure, this.catalogLang);
    if (this.confirming && p) {
      const unspent = !this.o.freeform && p.points.skills > 0 ?
        t('사용하지 않은 포인트가 ' + p.points.skills + '점 있습니다. ', 'You have ' + p.points.skills + ' unspent points. ') : '';
      message = unspent + (this.replaceSave
        ? t('기존 저장을 새 캐릭터로 덮어쓸까요?', 'Replace the existing save with this character?')
        : t('그대로 시작할까요?', 'Start anyway?'));
    }
    if (this.busy) message = t('세계를 생성하는 중…', 'Generating the world…');
    this.feedback.hidden = !message;
    this.feedback.classList.toggle('cg-bad', Boolean(invalid || failure));
    this.feedback.replaceChildren(span(message));
    if (this.error && !this.busy && !problem) {
      this.feedback.append(button(t('다시 시도', 'Retry'), () => {
        this.focusStep();
        this.refresh();
      }, 'cg-link'));
    }
    const last = this.step === 'overview';
    this.previous.textContent = this.confirming ? t('취소', 'Cancel') : this.tab === 0 || this.pickingPreset
      ? (this.world && this.onWorld ? t('‹ 월드', '‹ World') : t('‹ 돌아가기', '‹ Back')) : t('‹ 이전', '‹ Previous');
    this.next.textContent = this.busy ? t('시작 중…', 'Starting…') : this.pickingPreset ? t('직접 만들기 ›', 'Customize ›') :
      this.confirming && this.replaceSave ? t('덮어쓰기', 'Replace save') :
      this.confirming ? t('그대로 시작', 'Start anyway') : last ? t('게임 시작', 'Start game') : this.label(this.steps[this.tab + 1]) + ' ›';
    this.next.disabled = this.busy || (last && (this.pending || !p?.valid || Boolean(problem) || Boolean(this.error)));
    this.previous.disabled = this.quit.disabled = this.locale.disabled = this.busy;
    const save = this.left.querySelector('#cg-save-preset');
    if (save) save.disabled = this.next.disabled;
    if (!this.pending && this.right.dataset.returnFocus && document.activeElement === this.right) {
      document.getElementById(this.right.dataset.returnFocus)?.focus();
    }
    if (this.pickingPreset) return;
    const hints = ['1–' + this.steps.length + t(' 단계 이동', ' Jump'), t('‹ › 이전·다음', '‹ › Back / next')];
    if (SEARCHABLE.has(this.step)) hints.push(t('/ 검색', '/ Search'));
    if (this.step === 'stats' || this.step === 'skills') hints.push(t('− + 조정', '− + Adjust'));
    this.keys.textContent = hints.join('   ');
  }

  render() {
    this.dialog.dataset.step = this.pickingPreset ? 'preset' : this.step;
    if (this.tabs.childElementCount !== this.steps.length) this.renderTabs();
    [...this.tabs.children].forEach((tab, i) => {
      if (i === this.tab && !this.pickingPreset) tab.setAttribute('aria-current', 'step');
      else tab.removeAttribute('aria-current');
    });
    this.status();
    this.left.replaceChildren();
    this.right.replaceChildren();
    this.list = null;
    this.search = null;
    this.sortButton = null;
    if (this.pickingPreset) return this.presets();
    if (this.step === 'overview') this.overview();
    else this.choices();
    this.details();
  }

  choices() {
    const t = (ko, en) => this.tr(ko, en);
    this.count = span('', 'cg-count');
    const heading = box('cg-section', make('h2', '', this.label(this.steps[this.tab])), this.count);
    if (this.step in this.sortByName) {
      this.sortButton = button('', () => this.toggleSort(), 'cg-link cg-sort', 'cg-sort');
      this.sortButton.setAttribute('aria-keyshortcuts', 's');
      this.updateSortButton();
      heading.append(this.sortButton);
    }
    this.left.append(heading);
    if (SEARCHABLE.has(this.step)) {
      this.search = input('cg-filter', this.query, t('이름 또는 설명 검색', 'Search names or text'));
      this.search.type = 'search';
      this.search.setAttribute('aria-label', this.search.placeholder);
      this.search.addEventListener('input', () => {
        this.filterChoices();
      });
      this.left.append(box('cg-search', span('/', 'cg-key'), this.search));
    }
    if (this.toggles) {
      const filters = box('cg-filters');
      for (const [key, ko, en] of [
        ['positive', '장점', 'Positive'], ['negative', '단점', 'Negative'],
        ['neutral', '외형·기타', 'Other'], ['selected', '선택함', 'Chosen'],
      ]) {
        const filter = button(t(ko, en), () => {
          this.traitFilter = key;
          this.search.value = '';
          for (const el of filters.children) el.setAttribute('aria-pressed', String(el === filter));
          this.filterChoices();
        }, 'cg-chip', 'cg-filter-' + key);
        filter.setAttribute('aria-pressed', String(this.traitFilter === key));
        filters.append(filter);
      }
      this.left.append(filters);
    }
    this.list = box('cg-list');
    // Tab reaches the +/- buttons of rows other than the current one.
    // Move the cursor in place so the focused button stays in the tab order.
    this.list.addEventListener('focusin', (event) => {
      const row = event.target.closest('[data-id]');
      if (!row || row.dataset.id === this.cursor) return;
      const previous = this.list.querySelector('.is-current');
      if (previous) {
        previous.classList.remove('is-current');
        previous.querySelector('.cg-pick').tabIndex = -1;
      }
      this.cursor = row.dataset.id;
      row.classList.add('is-current');
      row.querySelector('.cg-pick').tabIndex = 0;
      this.details();
    });
    this.left.append(this.list);
    this.renderList();
  }

  updateSortButton() {
    const byName = this.sortByName[this.step];
    const order = byName ? this.tr('이름순', 'By name') : this.tr('포인트순', 'By points');
    const action = byName ? this.tr('포인트순으로 정렬', 'Sort by points') : this.tr('이름순으로 정렬', 'Sort by name');
    this.sortButton.replaceChildren(span('[s] ', 'cg-key'), span(order));
    this.sortButton.title = action;
    this.sortButton.setAttribute('aria-label', order + '. ' + action);
  }

  toggleSort() {
    this.sortByName[this.step] = !this.sortByName[this.step];
    this.updateSortButton();
    this.renderList();
    this.positionCursor();
  }

  filterChoices() {
    this.query = this.search.value;
    this.cursor = null;
    this.renderList();
    this.details();
    this.positionCursor();
  }

  positionCursor() {
    // Only scroll the results. The search box must stay in view while the
    // player types, even when the selected profession is far down the list.
    const row = this.list.querySelector('.is-current');
    this.list.scrollTop = row ? row.offsetTop - this.list.firstElementChild.offsetTop : 0;
  }

  get locked() {
    if (this.step === 'bionics') return new Set(builtInBionics(this.result));
    return new Set([...this.scene.locked, ...this.job.locked]);
  }
  get selection() {
    switch (this.step) {
      case 'points': return getPool(this.o);
      case 'scenario': return this.o.scenario;
      case 'profession': return this.o.profession;
      default: return null;
    }
  }

  rows() {
    const t = (ko, en) => this.tr(ko, en);
    let rows;
    switch (this.step) {
      case 'points': {
        const hints = {
          multiple: t('기본 규칙', 'Default rules'), single: t('하나의 공용 잔액', 'One shared budget'),
          free: t('포인트 제한 없음', 'No point limits'),
        };
        return availablePools(this.catalog).map(pool => ({ id: pool[0], name: this.label(pool), hint: hints[pool[0]] }));
      }
      case 'stats':
        return STATS.map((stat) => ({ id: stat[0], name: this.label(stat), hint: stat[3] }));
      case 'scenario':
      case 'profession': {
        const scenario = this.step === 'scenario';
        const choices = scenario ? this.catalog.scenarios.values() :
          this.scene.professions.map((id) => this.catalog.professions.get(id));
        rows = sortedChoices(choices, {
          first: scenario ? 'evacuee' : 'unemployed', byName: this.sortByName[this.step],
          lang: htmlLangTag(this.lang), female: this.o.female,
        });
        break;
      }
      case 'skills':
        rows = [...this.catalog.skills.values()];
        break;
      case 'traits':
      case 'bionics': {
        const locked = this.locked;
        const available = purchasableIds(this.result, this.step);
        rows = [...this.catalog[this.step].values()].filter((row) => {
          const chosen = locked.has(row.id) || this.o[this.step].includes(row.id);
          if (this.traitFilter === 'selected') return chosen;
          if (!this.query && (row.points > 0 ? 'positive' : row.points < 0 ? 'negative' : 'neutral') !== this.traitFilter) return false;
          return chosen || available.has(row.id);
        });
        break;
      }
      default: rows = [];
    }
    return filterRows(rows, this.query, this.o.female);
  }

  renderList() {
    if (!this.list) return;
    const t = (ko, en) => this.tr(ko, en);
    const scroll = this.list.scrollTop;
    const active = document.activeElement;
    const focusId = this.list.contains(active) ? active.closest('[data-id]')?.dataset.id : null;
    const focusAction = active?.dataset?.action;
    const rows = this.rows();
    this.currentRows = rows;
    if (this.step === 'bionics') {
      const neutral = this.left.querySelector('#cg-filter-neutral');
      neutral.hidden = this.traitFilter !== 'neutral' &&
        ![...(this.result?.available_bionics ?? []), ...(this.result?.installed ?? [])]
          .some((id) => this.catalog.bionics.get(id)?.points === 0);
    }
    this.count.textContent = this.step === 'points' || this.step === 'stats' ? '' :
      t(rows.length + '개', String(rows.length));
    if (!rows.some((r) => r.id === this.cursor)) {
      this.cursor = this.query.trim() ? rows[0]?.id : rows.find((r) => r.id === this.selection)?.id ?? rows[0]?.id;
    }
    const nodes = document.createDocumentFragment();
    const locked = this.locked;
    for (const row of rows) {
      const id = row.id;
      const selected = this.selection === id || (this.toggles && (locked.has(id) || this.o[this.step].includes(id)));
      const container = box('cg-row');
      container.dataset.id = id;
      container.classList.toggle('is-current', id === this.cursor);
      container.classList.toggle('is-picked', selected);
      const pick = button('', () => this.pick(id), 'cg-pick');
      pick.dataset.action = 'pick';
      pick.tabIndex = id === this.cursor ? 0 : -1;
      pick.setAttribute('aria-label', this.name(row));
      pick.append(span(selected ? '◆' : this.toggles ? '◇' : '›', 'cg-marker'), span(this.name(row), 'cg-label'));
      if (row.hint) pick.append(span(row.hint, 'cg-hint'));
      if (this.step === 'stats' || this.step === 'skills') {
        const stat = this.step === 'stats';
        const value = stat ? this.o.stats[id] : (this.o.skills[id] ?? 0);
        const bonus = stat ? 0 : (this.job.skills[id] ?? 0);
        const { level, gain } = stat ? { level: value, gain: value < 20 } : skillProgress(bonus, value);
        if (bonus) pick.append(span(t('직업 ', 'Job ') + bonus, 'cg-gain'));
        const controls = box('cg-counter');
        for (const by of [-1, 1]) {
          const change = button(by < 0 ? '−' : '+', () => this.adjust(id, by), 'cg-adjust');
          change.dataset.action = by < 0 ? 'minus' : 'plus';
          change.setAttribute('aria-label', this.name(row) + ' ' + (by < 0 ? t('감소', 'decrease') : t('증가', 'increase')));
          change.disabled = by < 0 ? value <= (stat ? 4 : 0) : !gain;
          if (by > 0) controls.append(span(String(level), 'cg-value'));
          controls.append(change);
        }
        container.append(pick, controls);
      } else {
        pick.setAttribute('aria-pressed', String(selected));
        if (this.toggles && locked.has(id)) {
          pick.append(span(t('고정', 'Locked'), 'cg-hint'));
          pick.setAttribute('aria-disabled', 'true');
        } else if (row.points !== undefined) pick.append(price(row.points));
        container.append(pick);
      }
      nodes.append(container);
    }
    if (!rows.length) nodes.append(make('p', 'cg-empty', this.pending ? t('불러오는 중…', 'Loading…') :
      this.traitFilter === 'selected' && !this.query ? t('선택한 항목이 없습니다.', 'Nothing selected.') :
        t('검색 결과가 없습니다.', 'No matches.')));
    this.list.replaceChildren(nodes);
    this.list.scrollTop = scroll;
    if (focusId) this.focusChoice(focusId === this.cursor ? focusAction : 'pick');
  }

  pick(id) {
    this.notice = '';
    this.cursor = id;
    switch (this.step) {
      case 'points': setPool(this.o, id); break;
      case 'scenario':
        if (id !== this.o.scenario) this.result = null;
        selectScenario(this.catalog, this.o, id);
        break;
      case 'profession':
        if (id !== this.o.profession) {
          this.result = null;
          this.o.age = null;
        }
        this.o.profession = id;
        normalize(this.catalog, this.o);
        break;
      case 'traits':
      case 'bionics': {
        if (this.locked.has(id)) return;
        const selected = this.o[this.step];
        if (selected.includes(id)) this.o[this.step] = selected.filter((choice) => choice !== id);
        else selected.push(id);
        break;
      }
      default:
        this.renderList();
        this.details();
        return;
    }
    if (this.tabs.childElementCount !== this.steps.length) this.renderTabs();
    this.renderList();
    this.refresh();
    this.details();
  }

  adjust(id, by) {
    this.cursor = id;
    if (this.step === 'stats') stepStat(this.o, id, by);
    else stepSkill(this.o, id, by, this.job.skills[id]);
    this.renderList();
    this.refresh(60);
    this.details();
  }

  locations() {
    const select = make('select', 'cg-input');
    select.id = 'cg-location';
    for (const id of this.scene.locations) {
      const location = this.catalog.locations.get(id);
      const option = make('option', '', location.name);
      option.value = id;
      option.selected = id === this.o.location;
      select.append(option);
    }
    select.addEventListener('change', () => {
      this.o.location = select.value;
      this.refresh();
    });
    const roll = button(this.tr('무작위', 'Roll'), () => {
      select.value = rollLocation(this.scene, select.value);
      select.dispatchEvent(new Event('change'));
    }, 'cg-link', 'cg-roll-location');
    return field(this.tr('시작 위치', 'Start location'), select, ...(select.length > 1 ? [roll] : []));
  }

  gender() {
    const controls = box('cg-filters');
    for (const female of [false, true]) {
      const choice = button(female ? this.tr('여성', 'Female') : this.tr('남성', 'Male'), () => {
        if (this.o.female === female) return;
        this.o.female = female;
        this.result = null;
        if (this.query && !this.rows().some((row) => row.id === this.cursor)) this.query = '';
        this.render();
        if (this.list) this.positionCursor();
        this.refresh();
        this.dialog.querySelector('#' + choice.id)?.focus({ preventScroll: true });
      }, 'cg-chip', female ? 'cg-female' : 'cg-male');
      choice.setAttribute('aria-pressed', String(this.o.female === female));
      controls.append(choice);
    }
    return box('cg-field', span(this.tr('성별', 'Gender'), 'cg-field-name'), controls);
  }

  markValidity(control, valid, error) {
    control.setAttribute('aria-invalid', String(!valid));
    control.setCustomValidity(valid ? '' : creationError(error, this.catalogLang));
  }

  measurement(key, id, min, max, placeholder = '') {
    // A number input can silently erase an incomplete exponent on blur.
    // Keep the raw edit distinct from an empty (automatic) age on all engines.
    const control = input(id, this.o[key] ?? '', placeholder);
    control.inputMode = 'numeric';
    control.pattern = '[0-9]+';
    control.disabled = min === max;
    control.required = key === 'height_cm';
    const markValidity = () => {
      const n = this.o[key];
      const valid = n === null ? !control.required : Number.isInteger(n) && min <= n && n <= max;
      this.markValidity(control, valid, key === 'age' ? 'invalid_age' : 'invalid_height');
    };
    markValidity();
    control.addEventListener('input', () => {
      const raw = control.value;
      const value = Number(raw);
      this.o[key] = raw === '' ? null : /^[0-9]+$/.test(raw) && min <= value && value <= max ? value : raw;
      markValidity();
      this.refresh(180);
    });
    return control;
  }

  overview() {
    const t = (ko, en) => this.tr(ko, en);
    // Validate the whole paste. maxlength truncates before the input event,
    // which can turn an invalid name or seed into a different, valid one.
    const name = input('cg-name', this.o.name, t('생존자 이름', 'Survivor name'));
    this.markValidity(name, validName(this.o.name), 'invalid_name');
    name.addEventListener('input', () => {
      this.confirming = false;
      this.o.name = name.value;
      this.markValidity(name, validName(this.o.name), 'invalid_name');
      this.status();
      const heading = this.right.querySelector('h2');
      if (heading) heading.textContent = name.value.trim() || t('이름 없음', 'Unnamed');
    });
    const nameRoll = button(t('무작위', 'Roll'), () => {
      name.value = randomName(this.catalogLang);
      name.dispatchEvent(new Event('input'));
    }, 'cg-link', 'cg-roll-name');
    const { min, max } = ageRange(this.job);
    const age = this.measurement('age', 'cg-age', min, max);
    const height = this.measurement('height_cm', 'cg-height', 145, 200, '145 – 200');
    const seed = input('cg-seed', this.draft.seed, t('세계 시드', 'World seed'));
    seed.inputMode = 'numeric';
    this.markValidity(seed, validSeed(this.draft.seed), 'invalid_seed');
    seed.addEventListener('input', () => {
      this.draft.seed = seed.value.trim();
      this.markValidity(seed, validSeed(this.draft.seed), 'invalid_seed');
      this.refresh(180);
    });
    const seedRoll = button(t('새 시드', 'Reroll'), () => {
      seed.value = randomSeed();
      seed.dispatchEvent(new Event('input'));
    }, 'cg-link', 'cg-roll-seed');
    seed.readOnly = Boolean(this.catalog.fixedSeed);
    seedRoll.disabled = seed.readOnly;
    if (seed.readOnly) seedRoll.textContent = t('고정', 'Fixed');
    this.left.append(
      box('cg-section', make('h2', '', t('생존자 정보', 'Survivor details'))),
      field(t('이름', 'Name'), name, nameRoll),
      this.gender(),
      box('cg-measurements',
        field(t('나이', 'Age') + ' (' + (min === max ? t('고정', 'Fixed') : min + '–' + max) + ')', age),
        field(t('키 (cm)', 'Height (cm)'), height)),
      this.locations(),
      field(t('세계 시드', 'World seed'), seed, seedRoll),
      box('cg-tools',
        button(t('프리셋 저장', 'Save preset'), () => this.savePreset(), 'cg-link', 'cg-save-preset'),
        button(t('이 시나리오에서 다시 뽑기', 'Reroll in this scenario'), () => {
          rollCharacter(this.catalog, this.draft, true);
          this.o.name = randomName(this.catalogLang);
          this.notice = '';
          this.result = null;
          this.render();
          this.left.querySelector('#cg-reroll').focus({ preventScroll: true });
          this.refresh(0, true);
        }, 'cg-link', 'cg-reroll')),
    );
    this.left.querySelector('#cg-save-preset').disabled = this.next.disabled;
    this.updateAge();
  }

  updateAge() {
    const age = this.left.querySelector('#cg-age');
    if (age) age.placeholder = this.o.age === null && this.result ?
      this.tr('자동 · ', 'Auto · ') + this.result.age : '';
  }

  // Carry only the preset the guest actually chose through the sign-in
  // prompt. Never replace a namesake or copy other guests' templates.
  copyGuestPreset() {
    try {
      const matching = this.readPresets('crt.survivors.v1.guest')
        .some((row) => JSON.stringify(row) === JSON.stringify(this.o));
      if (!matching) return;
      const mine = this.readPresets();
      if (mine.some((row) => row?.name === this.o.name)) return;
      localStorage.setItem(this.presetKey, JSON.stringify([this.o, ...mine]));
    } catch { /* The draft and the original guest preset are still available. */ }
  }

  // Only filter for display. A different mod set can make saved characters
  // unavailable, and an unreadable collection must never be replaced with [].
  readPresets(key = this.presetKey) {
    const saved = JSON.parse(localStorage.getItem(key) ?? '[]');
    if (!Array.isArray(saved)) throw new Error('preset');
    return saved;
  }

  savePreset() {
    if (!this.result?.valid || this.problem() || this.pending || this.error) return;
    try {
      const name = this.o.name.trim();
      const presets = this.readPresets();
      const index = presets.findIndex((row) => row?.name === name);
      if (index >= 0) {
        if (!restorePreset(this.catalog, presets[index], '0')) {
          this.notice = this.tr('사용할 수 없는 프리셋과 이름이 같습니다. 다른 이름을 입력하세요.',
            'An unavailable preset has this name. Choose a different name.');
          this.status();
          return;
        }
        presets.splice(index, 1);
      }
      presets.unshift({ ...this.o, name });
      localStorage.setItem(this.presetKey, JSON.stringify(presets));
      this.notice = this.tr('이 브라우저에 프리셋을 저장했습니다.', 'Preset saved in this browser.');
    } catch { this.notice = creationError('preset', this.catalogLang); }
    this.status();
    if (document.activeElement?.id === 'cg-save-preset') document.activeElement.scrollIntoView({ block: 'nearest' });
  }

  presets() {
    const t = (ko, en) => this.tr(ko, en);
    this.left.append(box('cg-section', make('h2', '', t('프리셋', 'Presets'))));
    const list = box('cg-list');
    let presets = [];
    try {
      const saved = this.readPresets();
      presets = saved.filter((row) => restorePreset(this.catalog, row, '0'));
      if (!saved.length) list.append(make('p', 'cg-empty',
        t('이 브라우저에 저장한 프리셋이 없습니다.', 'No presets saved in this browser.')));
      if (presets.length < saved.length) list.append(make('p', 'cg-empty', t(
        '현재 게임 데이터로 불러올 수 없는 프리셋은 그대로 보관됩니다.',
        'Presets unavailable with the current game data are still saved.')));
    } catch {
      list.append(make('p', 'cg-empty', t('프리셋을 읽을 수 없습니다.', 'Could not read presets in this browser.')));
    }
    this.keys.textContent = presets.length ? t('↑/↓ 또는 j/k로 이동   Enter 불러오기', '↑/↓ or j/k to move   Enter to load') : '';
    for (const preset of presets) {
      const pick = button('', () => {
        this.draft = restorePreset(this.catalog, preset);
        this.result = null;
        this.go(this.steps.length - 1);
        this.refresh();
      }, 'cg-pick');
      pick.append(span(preset.name, 'cg-label'),
        span(displayName(this.catalog.professions.get(preset.profession), preset.female), 'cg-hint'));
      let confirming = false;
      const remove = button(t('삭제', 'Delete'), () => {
        if (!confirming) {
          // Some browsers do not focus a clicked button. Moving off it must cancel confirmation.
          remove.focus({ preventScroll: true });
          confirming = true;
          remove.textContent = t('삭제 확인', 'Confirm');
          return;
        }
        try {
          const saved = this.readPresets();
          // A second tab may have replaced this name since the list opened.
          const entry = JSON.stringify(preset);
          const index = saved.findIndex((row) => JSON.stringify(row) === entry);
          if (index >= 0) {
            saved.splice(index, 1);
            localStorage.setItem(this.presetKey, JSON.stringify(saved));
          }
          this.render();
          this.focusStep();
        } catch {
          this.error = 'preset';
          this.status();
        }
      }, 'cg-link');
      remove.addEventListener('blur', () => {
        confirming = false;
        remove.textContent = t('삭제', 'Delete');
      });
      list.append(box('cg-row', pick, remove));
    }
    this.left.append(list);
    this.right.append(horizon(), make('p', 'cg-copy', t(
      '개요에서 캐릭터를 프리셋으로 저장할 수 있습니다. 새 세계 시드로 시작하며 선택한 내용을 수정할 수 있습니다.',
      'Save a preset from Overview. You can edit the character and play with a new world seed.')));
  }

  details() {
    const t = (ko, en) => this.tr(ko, en);
    const panel = this.right;
    const row = this.currentRows?.find((item) => item.id === this.cursor);
    // Language changes retain the cursor and compatible IDs while the
    // localized equipment names and descriptions are requested again.
    const preview = this.previewLanguage === this.lang ? this.result : null;
    const traitNames = (ids) => inlineList(ids.map((id) => this.name(this.catalog.traits.get(id))));
    const bionicNames = (ids) => inlineList(ids.map((id) => this.name(this.catalog.bionics.get(id))));
    const skillNames = (skills) => inlineList(Object.entries(skills).map(([id, value]) =>
      this.name(this.catalog.skills.get(id)) + ' ' + value));
    const title = (text) => panel.append(make('h2', 'cg-detail-title', text));
    const copy = (text) => { if (text) panel.append(make('p', 'cg-copy', text)); };
    const detail = (label, text) => panel.append(box('cg-detail', span(label, 'cg-sub'), span(text)));
    const startingPower = () => {
      if (preview?.power_j > 0) {
        const power = preview.power_j % 1000 === 0 ? preview.power_j / 1000 + ' kJ' : preview.power_j + ' J';
        detail(t('시작 전력', 'Starting power'), power + ' / ' + power);
      }
    };
    const professionEffects = (job) => {
      if (job.addictions.length) detail(t('중독 강도', 'Addiction intensity'), inlineList(job.addictions));
      if (job.perks.length) detail(t('직업 특전', 'Perks'), inlineList(job.perks));
    };
    const martialArts = (onlyGrant) => {
      for (const [index, style] of (preview?.styles ?? []).entries()) {
        if (onlyGrant && style.grant !== onlyGrant) continue;
        const label = t('무술', 'Martial art') + ' · ' + this.name(this.catalog.traits.get(style.grant));
        if (style.choices.length === 1) {
          detail(label, style.choices[0].name);
        } else {
          const select = make('select', 'cg-input');
          select.id = 'cg-style-' + index;
          select.dataset.grant = style.grant;
          for (const choice of style.choices) {
            const option = make('option', '', choice.name);
            option.value = choice.id;
            option.selected = choice.id === style.selected;
            select.append(option);
          }
          select.addEventListener('change', () => {
            this.o.styles[style.grant] = select.value;
            this.refresh();
          });
          panel.append(field(label, select));
        }
        if (onlyGrant) {
          copy(style.description);
          if (style.techniques?.length) {
            detail(t('무술 기술', 'Techniques'), inlineList(style.techniques));
          }
        }
      }
    };
    const companions = (job) => {
      const group = job.pets.map((pet) => pet.name + (pet.count > 1 ? ' ×' + pet.count : ''));
      if (job.npc_count > 0) group.unshift(t('NPC ' + job.npc_count + '명', 'NPC ×' + job.npc_count));
      if (group.length) detail(t('시작 동료', 'Companions'), inlineList(group));
    };
    const equipment = () => {
      if (!preview) return;
      const list = box('cg-equipment');
      for (const item of preview.items) {
        list.append(span(item.name + (item.count > 1 ? ' ×' + item.count : '')));
      }
      panel.append(make('h3', 'cg-sub', t('시작 장비', 'Starting gear')), list);
      if (preview.items.length) copy(t('가방에 들어가지 않는 장비는 시작 위치의 바닥에 놓입니다.',
        'Gear that does not fit is left on the ground where you start.'));
    };
    const focused = panel.contains(document.activeElement) ? document.activeElement : null;
    if (this.detailId !== this.cursor) panel.scrollTop = 0;
    this.detailId = this.cursor;
    panel.replaceChildren();
    if (this.step !== 'overview' && !row) {
      copy(t('검색어나 필터를 변경해 보세요.', 'Try another filter or search term.'));
      if (focused) this.focusStep();
      return;
    }
    switch (this.step) {
      case 'points': {
        panel.append(horizon());
        title(row.name);
        if (row.id === 'multiple') {
          copy(t('능력치, 특성, 기술에 각각 포인트를 배분합니다. 남는 능력치 포인트는 특성과 기술에, 남는 특성 포인트는 기술에 쓸 수 있습니다.',
            'Stats, traits and skills have separate pools. Spare stat points can buy traits or skills. Spare trait points can buy skills.'));
          const { stats, traits, skills } = this.catalog.rules.initial;
          detail(t('기본 배분', 'Initial pools'), t(`능력치 ${stats}   +   특성 ${traits}   +   기술 ${skills}`,
            `Stats ${stats}   +   Traits ${traits}   +   Skills ${skills}`));
          copy(t('위에는 각 항목에서 지금 쓸 수 있는 최대치가 표시됩니다. 시나리오와 직업 비용은 기술 포인트에서 먼저 차감됩니다.',
            'The bar shows how much you can still spend in each pool. Scenario and profession costs come out of skills first.'));
        } else if (row.id === 'single') {
          const total = totalPoints(this.catalog);
          copy(t(`능력치, 특성, 기술이 ${total}포인트를 공유합니다. 시나리오와 직업을 고르면 같은 잔액에서 비용을 계산합니다.`,
            `Stats, traits and skills share a budget of ${total}. Your scenario and profession draw from this same pool.`));
        } else {
          copy(t('포인트 제한 없이 캐릭터를 구성합니다. 시나리오에서 허용하는 직업과 시작 위치, 특성 간의 충돌 조건은 유지됩니다.',
            'Create a character without a point budget. Scenario, location and trait compatibility rules still apply.'));
        }
        break;
      }
      case 'scenario': {
        title(this.name(row));
        copy(description(row, this.o.female));
        const conditions = scenarioConditions(row, row.id === this.scene.id ? preview : null, this.world, this.lang);
        if (conditions.length) detail(t('시작 조건', 'Start conditions'), inlineList(conditions));
        if (row.vehicle) detail(t('차량', 'Vehicle'), row.vehicle);
        detail(t('선택 가능 직업', 'Professions'), t(row.professions.length + '종', row.professions.length + ' available'));
        if (row.locked.length) detail(t('고정 특성', 'Locked traits'), traitNames(row.locked));
        if (row.id === this.scene.id) {
          panel.append(this.locations());
          detail(t('현재 직업', 'Profession'), this.name(this.job));
        } else {
          detail(t('시작 위치', 'Start locations'), inlineList(row.locations.map((id) => this.name(this.catalog.locations.get(id)))));
          panel.append(button(t('이 시나리오 선택', 'Choose scenario'), () => this.pick(row.id), 'cg-secondary'));
        }
        copy(t('시나리오를 바꾸면 직업과 나이가 다시 정해지고 포인트 배분이 초기화됩니다.',
          'Changing scenarios resets your profession, age and point allocation.'));
        break;
      }
      case 'profession': {
        title(this.name(row));
        copy(description(row, this.o.female));
        const { min, max } = ageRange(row);
        detail(t('나이', 'Age'), min === max ? String(min) : min + ' – ' + max);
        detail(t('직업 기술', 'Starting skills'), skillNames(row.skills));
        professionEffects(row);
        if (row.locked.length) detail(t('고정 특성', 'Locked traits'), traitNames(row.locked));
        if (row.spells?.length) detail(t('시작 주문', 'Starting spells'), formatStartingSpells(row.spells));
        if (row.vehicle && !this.scene.vehicle) detail(t('차량', 'Vehicle'), row.vehicle);
        companions(row);
        if (row.id === this.job.id) {
          const builtIn = builtInBionics(preview);
          if (builtIn.length) detail(t('기본 바이오닉', 'Built-in bionics'), bionicNames(builtIn));
          for (const id of row.locked) martialArts(id);
          panel.append(this.gender());
          equipment();
        } else panel.append(button(t('이 직업 선택', 'Choose profession'), () => this.pick(row.id), 'cg-secondary'));
        break;
      }
      case 'stats': {
        title(this.name(row) + '  ' + this.o.stats[row.id]);
        // The server counts the traits in. The last line has no number.
        const effects = preview?.stat_effects[row.id] ?? [];
        const marks = { good: 'cg-gain', bad: 'cg-bad' };
        panel.append(...effects.slice(0, -1).map(([text, mark]) => box('cg-effect', span(text, marks[mark] ?? ''))));
        copy(effects.at(-1)?.[0]);
        const scale = box('cg-scale');
        for (let i = 1; i <= 20; ++i) scale.append(span('', i <= this.o.stats[row.id] ? i > 14 ? 'cg-high' : 'cg-lit' : ''));
        panel.append(scale);
        detail(t('기본값', 'Base value'), '8');
        detail(t('조정 범위', 'Range'), '4 – 20');
        copy(t('14까지는 한 단계에 1포인트, 15부터는 2포인트가 필요합니다.', 'Each increase costs one point up to 14, then two points per level.'));
        break;
      }
      case 'traits': {
        title(this.name(row));
        copy(description(row, this.o.female));
        martialArts(row.id);
        if (this.locked.has(row.id)) {
          copy(t('시나리오 또는 직업이 부여한 특성입니다. 변경하거나 포인트로 바꿀 수 없습니다.', 'Granted by your scenario or profession. It cannot be removed or traded for points.'));
        } else {
          panel.append(button(this.o.traits.includes(row.id) ? t('특성 해제', 'Remove trait') : t('특성 선택', 'Choose trait'),
            () => this.pick(row.id), 'cg-secondary'));
        }
        if (preview) {
          detail(t('장점 / 단점', 'Positive / negative'), [preview.advantages, preview.disadvantages]
            .map((value) => String(value) + (this.o.freeform ? '' : ' / ' + this.catalog.rules.trait_limit)).join('   ·   '));
          detail(t('선택한 특성', 'Chosen traits'), traitNames(this.o.traits));
          if (this.locked.size) {
            detail(t('고정 특성', 'Locked traits'), traitNames([...this.locked]));
            if (!this.o.freeform) copy(t('고정 특성은 무료이며 장점과 단점 한도에는 포함됩니다.',
              'Locked traits are free and count toward the positive and negative limits.'));
          }
          copy(t('충돌하는 특성은 목록에서 제외됩니다. 외형을 고르지 않으면 자동으로 결정됩니다.',
            'Conflicting traits are hidden. Unspecified appearance traits are chosen automatically.'));
        }
        break;
      }
      case 'bionics': {
        title(this.name(row));
        copy(description(row, this.o.female));
        if (this.locked.has(row.id)) {
          copy(t('시나리오, 직업 또는 다른 바이오닉에 포함된 장치입니다. 추가 포인트가 들지 않으며 따로 해제할 수 없습니다.',
            'This device comes with your scenario, profession or another bionic. It costs no extra points and cannot be removed separately.'));
        } else {
          panel.append(button(this.o.bionics.includes(row.id) ? t('바이오닉 해제', 'Remove bionic') : t('바이오닉 선택', 'Choose bionic'),
            () => this.pick(row.id), 'cg-secondary'));
        }
        if (preview) {
          detail(t('선택한 장치', 'Chosen bionics'), bionicNames(this.o.bionics));
          if (this.locked.size) detail(t('기본 장치', 'Built in'), bionicNames([...this.locked]));
          startingPower();
          detail(t('장점 / 단점', 'Positive / negative'), [preview.advantages, preview.disadvantages]
            .map((value) => String(value) + (this.o.freeform ? '' : ' / ' + this.catalog.rules.trait_limit)).join('   ·   '));
        }
        copy(t('바이오닉은 특성 포인트를 사용합니다. 특성과 바이오닉의 장점 및 단점 한도는 각각 합산합니다.',
          'Bionics use trait points. Traits and bionics share the limits on advantages and disadvantages.'));
        break;
      }
      case 'skills': {
        const base = this.job.skills[row.id] ?? 0;
        const purchased = this.o.skills[row.id] ?? 0;
        const { level, gain } = skillProgress(base, purchased);
        title(this.name(row) + '  ' + level);
        copy(description(row, this.o.female));
        detail(t('직업 보너스', 'Profession bonus'), '+' + base);
        detail(t('구매 레벨', 'Purchased levels'), String(level - base));
        if (gain) {
          const cost = Math.max(1, Math.floor((purchased + 1) / 2));
          detail(t('다음 구매', 'Next purchase'), '+' + gain + t('레벨 · ', gain === 1 ? ' level · ' : ' levels · ') + cost + t('포인트', ' pt'));
        } else {
          detail(t('최대 레벨', 'Maximum level'), '10');
        }
        copy(t('첫 1포인트로 최대 2레벨을 얻습니다. 직업 보너스를 합해 10레벨까지 올릴 수 있습니다. 직업 보너스는 구매 비용에 영향을 주지 않습니다.',
          'The first point buys up to two levels. Your total including profession bonuses is capped at 10. Bonuses do not raise the cost.'));
        break;
      }
      case 'overview': {
        title(this.o.name.trim() || t('이름 없음', 'Unnamed'));
        detail(t('시나리오', 'Scenario'), this.name(this.scene));
        detail(t('직업', 'Profession'), this.name(this.job));
        if (!preview) break;
        detail(t('시작일', 'Start date'), preview.start);
        const conditions = scenarioConditions(this.scene, preview, this.world, this.lang);
        if (conditions.length) detail(t('시작 조건', 'Start conditions'), inlineList(conditions));
        for (const goal of preview.missions) detail(t('시작 임무', 'Starting mission'), goal);
        const vehicle = this.scene.vehicle || this.job.vehicle;
        if (vehicle) detail(t('차량', 'Vehicle'), vehicle);
        detail(t('능력치', 'Stats'), STATS.map((s) => this.label(s) + ' ' + this.o.stats[s[0]]).join('   '));
        detail(t('특성', 'Traits'), traitNames(preview.resolved_traits));
        professionEffects(this.job);
        martialArts();
        detail(t('기술', 'Skills'), skillNames(preview.skills));
        companions(this.job);
        if (preview.installed.length) detail(t('바이오닉', 'Bionics'), bionicNames(preview.installed));
        if (preview.spells?.length) detail(t('시작 주문', 'Starting spells'), formatStartingSpells(preview.spells));
        startingPower();
        equipment();
        break;
      }
    }
    if (focused) {
      if (focused.dataset.grant) {
        const select = [...panel.querySelectorAll('select')].find((el) => el.dataset.grant === focused.dataset.grant);
        (select ?? panel).focus();
      } else {
        const control = focused.id ? document.getElementById(focused.id) : panel.querySelector('.cg-secondary');
        if (control) control.focus({ preventScroll: true });
        else this.focusChoice();
      }
    }
  }

  focusChoice(action = 'pick') {
    const row = this.list?.querySelector('.is-current');
    if (!row) return this.focusStep();
    const control = row.querySelector('[data-action="' + action + '"]:not(:disabled)') ?? row.querySelector('.cg-pick');
    control.focus({ preventScroll: true });
    control.scrollIntoView({ block: 'nearest' });
  }

  movePreset(target, offset) {
    const rows = [...this.left.querySelectorAll('.cg-row')];
    if (!rows.length) return;
    const index = rows.indexOf(target.closest('.cg-row'));
    const next = index < 0 ? (offset > 0 ? 0 : rows.length - 1) : (index + offset + rows.length) % rows.length;
    // Always land on Load, even when the previous control was Delete.
    const pick = rows[next].querySelector('.cg-pick');
    pick.focus({ preventScroll: true });
    pick.scrollIntoView({ block: 'nearest' });
  }

  key(event) {
    if (!this.isOpen) return;
    event.stopPropagation();
    if (event.isComposing) {
      // In WebKit an Escape that cancels IME composition can also dismiss
      // the native dialog, losing the whole draft.
      if (event.key === 'Escape') event.preventDefault();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || this.busy) return;
    const key = event.key;
    if (key === 'F2') {
      event.preventDefault();
      this.switchLanguage();
      return;
    }
    if (event.target.matches('input, select')) {
      if (key === 'Escape') {
        event.preventDefault();
        if (event.target === this.search && this.query) {
          this.search.value = '';
          this.search.dispatchEvent(new Event('input'));
        } else this.focusChoice();
      } else if (event.target === this.search && (key === 'Enter' || key === 'ArrowDown')) {
        event.preventDefault();
        this.focusChoice();
        if (key === 'Enter' && this.cursor) this.pick(this.cursor);
      }
      return;
    }
    if (key === 'Escape') {
      event.preventDefault();
      if (this.confirming) this.back();
      else this.requestClose();
      return;
    }
    if (!this.tabs?.isConnected) return;
    if (event.target === this.right && ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(key)) {
      // A narrow screen scrolls both panes together. A wide screen has two
      // independent scroll areas. Keep vertical keys in the focused pane.
      event.preventDefault();
      const pane = this.body.scrollHeight > this.body.clientHeight ? this.body : this.right;
      if (key === 'Home') pane.scrollTop = 0;
      else if (key === 'End') pane.scrollTop = pane.scrollHeight;
      else {
        const offset = key.startsWith('Page') ? pane.clientHeight * 0.85 : 42;
        pane.scrollTop += key.endsWith('Up') ? -offset : offset;
      }
      return;
    }
    if (key === 's' && this.sortButton) {
      event.preventDefault();
      if (!event.repeat) this.toggleSort();
      return;
    }
    if (key === '/' && this.search) {
      event.preventDefault();
      this.search.select();
      this.search.focus();
      return;
    }
    if (/^[1-9]$/.test(key) && Number(key) <= this.steps.length) {
      event.preventDefault();
      this.go(Number(key) - 1);
      return;
    }
    const by = ['ArrowRight', '+', '=', '>', 'PageDown'].includes(key) ? 1 :
      ['ArrowLeft', '-', '<', 'PageUp'].includes(key) ? -1 : 0;
    if (by) {
      event.preventDefault();
      const row = event.target.closest('[data-id]');
      if (this.cursor && ['stats', 'skills'].includes(this.step) &&
          (['+', '=', '-'].includes(key) || (row && ['ArrowRight', 'ArrowLeft'].includes(key)))) {
        this.adjust(row?.dataset.id ?? this.cursor, by);
      } else if (this.tab + by >= 0 && this.tab + by < this.steps.length) {
        this.go(this.tab + by);
      }
    } else if ((this.list || this.pickingPreset) && ['ArrowUp', 'ArrowDown', 'j', 'k'].includes(key)) {
      event.preventDefault();
      const offset = ['ArrowUp', 'k'].includes(key) ? -1 : 1;
      if (this.pickingPreset) return this.movePreset(event.target, offset);
      const rows = this.currentRows;
      if (!rows.length) return;
      const index = rows.findIndex((row) => row.id === this.cursor);
      this.cursor = rows[(index + offset + rows.length) % rows.length].id;
      this.renderList();
      this.details();
      this.focusChoice();
    } else if (key === 'Enter' && (event.target.matches('.cg-tab[aria-current]') || event.target === this.dialog)) {
      event.preventDefault();
      if (!event.repeat) this.advance();
    } else if (key === 'Enter' && event.repeat) event.preventDefault();
  }
}
