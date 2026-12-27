import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { renderHelpModal, renderListModal, renderScreenModal, renderSidebar, renderUtilityBar } from '../panels.js';
import { bnAction, translateDomKey } from '../protocol.js';

const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };

function documentFor(t) {
  const create = () => ({
    children: [], attributes: {}, handlers: {}, dataset: {}, content: '',
    set textContent(value) { this.content = value; this.children = []; },
    get textContent() { return this.content + this.children.map(node => node.textContent).join(''); },
    get childElementCount() { return this.children.length; },
    appendChild(child) { this.children.push(child); },
    setAttribute(name, value) { this.attributes[name] = value; },
    addEventListener(name, fn) { this.handlers[name] = fn; },
    focus() { globalThis.document.activeElement = this; },
    querySelector() { return null; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: create, createDocumentFragment: create };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  return create;
}

function find(node, cls) {
  if (node.className?.split(' ').includes(cls)) return node;
  return node.children.map(child => find(child, cls)).find(Boolean);
}

function bindings(modal) {
  return find(modal, 'help-grid').children
    .filter(row => row.className === 'help-row' && !row.hidden)
    .map(row => row.children.map(cell => cell.textContent));
}

// Every inactive score tab is one server action away, including the wrap
// from achievements to kills. The read-only viewer must send no command.
test('score tab headings use the translated labels and the supplied picks', t => {
  const el = documentFor(t);
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  const labels = ['업적', '점수', '처치'];
  const actions = ['b', 't'].map(key => ({
    key, label: key, pick: { cmd: 'choose', panel: 'scoreboard', row: 0, action: key },
  }));
  const render = (active, role, available = actions) => {
    const list = { id: 'scoreboard', title: '점수', rows: [], tabs: { active, labels }, actions: available };
    const modal = el();
    renderListModal(modal, el(), { ...scenario, map: false, mode: 'panel', list }, role, 'ko', handlers);
    const heading = find(modal, 'modal-title-wrap');
    assert.equal(heading.attributes.role, 'group');
    assert.deepEqual(heading.children.map(tab => tab.textContent), labels);
    return heading.children;
  };
  for (const active of [0, 1, 2]) {
    const tabs = render(active, 'player');
    assert(tabs[active].disabled);
    assert.equal(tabs[active].attributes['aria-pressed'], 'true');
    tabs[(active + 2) % 3].handlers.click();
    tabs[(active + 1) % 3].handlers.click();
    assert.deepEqual(sent.splice(0), actions.map(item => item.pick));
    for (const button of render(active, 'watch')) {
      assert(button.disabled);
      assert.equal(button.handlers.click, undefined);
    }
  }
  assert(render(0, 'player', [actions[0]])[1].disabled);
});

// Use the same IME completion and byte limit as the server's editor.
// A query containing command letters must reach the text handler intact.
test('the trade filter handles Korean composition and never submits for spectators', async t => {
  const el = documentFor(t);
  const screen = el();
  const sent = [];
  const handlers = {
    keymap: 'bn', onCommand: () => assert.fail('no item or gameplay command'),
    onEditSubmit: (old, value) => sent.push([old, value]), onBack: () => sent.push('back'),
  };
  const state = {
    ...scenario, mode: 'community', map: false, editing: true, screen: { body: [] },
    trade_edit: { label: '거래 물품 검색', text: '칼', limit: 12 },
  };
  renderScreenModal(screen, state, 'player', 'ko', handlers);
  const input = find(screen, 'trade-search');
  await Promise.resolve();
  assert.equal(document.activeElement, input);
  assert.equal(input.value, '칼');
  assert.equal(input.attributes['aria-label'], '거래 물품 검색');
  const press = (key, isComposing = false) =>
    input.handlers.keydown({ key, isComposing, preventDefault() {}, stopPropagation() {} });
  input.value = '한글검색초과';
  input.handlers.input();
  press('Enter');
  assert.equal(input.attributes['aria-invalid'], 'true');
  input.value = '칼/q.pr';
  input.handlers.input();
  press('Enter', true);
  assert.deepEqual(sent, []);
  press('Enter');
  press('Escape');
  assert.deepEqual(sent, [['칼', '칼/q.pr'], 'back']);
  renderScreenModal(screen, state, 'watch', 'ko', handlers);
  assert.equal(find(screen, 'trade-search'), undefined);
});

// Check the actual visible rows against BN's data and invoke the same
// dispatcher as a physical key. Several keys differ only by case.
test('the keybindings table includes every supported BN gameplay action', t => {
  const modal = documentFor(t)();
  const data = JSON.parse(readFileSync(new URL('../../../../data/raw/keybindings/keybindings.json', import.meta.url), 'utf8'));
  for (const lang of ['en', 'ko']) {
    renderHelpModal(modal, true, lang, 'bn', { snapshot: scenario, role: 'player', keybindings: true });
    const rows = bindings(modal);
    const shown = new Set(rows.flatMap(([keys]) => keys.split(' / ')));
    const covered = new Set();
    for (const { id } of data) {
      const action = bnAction(id, scenario);
      if (!action) continue;
      const { key, ...dispatch } = action;
      assert(shown.has(key === 'Escape' ? 'Esc' : key), id + ' ' + key);
      const event = {
        Space: { key: ' ' }, 'Shift+Tab': { key: 'Tab', shiftKey: true },
        'Ctrl+P': { key: 'p', ctrlKey: true }, 'Ctrl+M': { key: 'm', ctrlKey: true },
      }[key] ?? { key };
      assert.deepEqual(translateDomKey(event, scenario, { keymap: 'bn' }), dispatch, id);
      covered.add(id);
    }
    assert(covered.size >= 81);
    assert.notEqual(new Map(rows).get('S'), new Map(rows).get('F3'));
    for (const key of ['x', ...'123456789hjklyubn', 'PgUp', 'PgDn']) assert(shown.has(key));
  }
});

test('help is separate from keybindings, preserves Korean input on updates and filters a single physical key', t => {
  const modal = documentFor(t)();
  const props = { snapshot: scenario, role: 'player', keybindings: true };
  renderHelpModal(modal, true, 'en', 'bn', props);
  assert.equal(find(modal, 'dialog-title').textContent, 'Keybindings');
  const filter = find(modal, 'help-filter');
  const search = value => {
    filter.value = value;
    filter.handlers.input();
    return bindings(modal);
  };
  assert.deepEqual(search('m'), [['m', 'Map']]);
  assert.deepEqual(search('M'), [['M', 'Missions']]);
  assert.deepEqual(search('/'), [['/', 'Advanced inventory']]);
  assert.deepEqual(search('RELOAD'), [['r', 'Reload']]);
  assert.deepEqual(search('abcde'), []);
  assert(!find(modal, 'help-empty').hidden);
  assert(search('').length > 70);
  assert(find(modal, 'help-empty').hidden);
  renderHelpModal(modal, true, 'ko', 'bn', props);
  const korean = find(modal, 'help-filter');
  korean.value = '임무';
  korean.handlers.input();
  renderHelpModal(modal, true, 'ko', 'bn', { ...props, snapshot: { ...scenario, action: 12 } });
  assert.equal(find(modal, 'help-filter'), korean);
  assert.deepEqual(bindings(modal), [['M', '임무']]);
  renderHelpModal(modal, true, 'ko', 'bn', { ...props, keybindings: false });
  assert.equal(find(modal, 'dialog-title').textContent, '도움말');
  assert.equal(find(modal, 'help-filter'), undefined);
  assert.equal(new Map(bindings(modal)).get('S'), '저장 후 종료');
  renderHelpModal(modal, false, 'ko', 'bn', props);
  assert(modal.hidden && !modal.children.length);
});

test('the active screen controls the table, legends and command sent by a click', t => {
  const el = documentFor(t);
  const modal = el();
  const show = state => {
    renderHelpModal(modal, true, 'en', 'bn', { snapshot: { ...scenario, map: false, ...state }, keybindings: true });
    return new Map(bindings(modal));
  };
  const map = show({ mode: 'overmap' });
  assert.equal(map.get('0'), 'Recenter on player');
  assert.equal(map.get('f'), 'Toggle fast scroll');
  assert(!map.has('i') && !map.has('S'));
  const keyItem = (key, label) => ({ key, label, pick: { cmd: 'key', key } });
  const journal = {
    ...scenario, map: false, mode: 'community', screen: { body: [] },
    navigation: [keyItem('[', 'Prev tab'), keyItem(']', 'Next tab'), keyItem('k', 'Up'), keyItem('j', 'Down')],
  };
  const local = show(journal);
  assert.equal(local.get('Tab'), 'Next tab');
  assert.equal(local.get('Shift+Tab'), 'Prev tab');
  assert.equal(local.get('k'), 'Up');
  assert(!local.has('K'));
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack() {} };
  const screen = el();
  renderScreenModal(screen, journal, 'player', 'en', handlers);
  assert.match(screen.textContent, /\[Shift\+Tab\] Prev tab\[Tab\] Next tab\[k\] Up\[j\] Down/);
  find(screen, 'scenario-controls').children[1].handlers.click();
  assert.deepEqual(sent.pop(), { cmd: 'key', key: ']' });
  const banner = el();
  const aim = { ...scenario, mode: 'aim', aim: { distance: 2 }, actions: [
    keyItem('.', 'Fire'), keyItem('+', 'Aim'), { ...keyItem('z', 'Aimed shot'), key: 'a' },
    keyItem('c', 'Careful shot'), keyItem('p', 'Precise shot'), keyItem('o', 'Switch ammo'),
  ] };
  const shortcuts = show(aim);
  assert.equal(shortcuts.get('. / 5'), 'Aim');
  for (const item of aim.actions.slice(2)) assert.equal(shortcuts.get(item.key), item.label);
  renderListModal(el(), banner, aim, 'player', 'en', handlers);
  assert.match(banner.textContent, /Fire \(f \/ Enter\)/);
  find(banner, 'btn-accent').handlers.click();
  assert.deepEqual(sent.pop(), { cmd: 'key', key: '.' });
  const buttons = () => find(banner, 'modal-btn-row').children.slice(1, -1);
  assert.equal(buttons().length, 4);
  buttons().forEach(button => button.handlers.click());
  assert.deepEqual(sent.splice(0), aim.actions.slice(2).map(item => item.pick));
  aim.aim.blocked = true;
  renderListModal(el(), banner, aim, 'player', 'en', handlers);
  assert.deepEqual(buttons().map(button => button.disabled), [true, true, true, false]);
  renderListModal(el(), banner, aim, 'watch', 'en', handlers);
  assert(buttons().every(button => button.disabled && !button.handlers.click));
  renderListModal(el(), banner, aim, 'player', 'en', { ...handlers, keymap: 'crt' });
  assert.match(banner.textContent, /Fire \(\.\)/);
  assert.equal(buttons().length, 0);
});

test('toolbar distinguishes keybindings, help, camera and sidebar options from legacy or watch controls', t => {
  const el = documentFor(t);
  const els = Object.fromEntries(['hintHelp', 'hintLayout', 'btnStripHelp', 'cameraCenter', 'zoomIn', 'zoomOut'].map(name => [name, el()]));
  const prefs = { language: 'en', keymap: 'bn' };
  const calls = [];
  const handlers = {
    onOpenKeybindings: () => calls.push('keys'), onOpenHelp: () => calls.push('help'),
    onSidebarOptions: () => calls.push('options'), onCycleSidebarStyle: () => calls.push('cycle'),
  };
  renderUtilityBar(els, { snapshot: scenario, role: 'player', prefs }, handlers);
  assert.equal(els.hintHelp.title, 'Keys (?)');
  assert.equal(els.btnStripHelp.title, 'Help (0)');
  assert.equal(els.cameraCenter.title, 'Center camera (:)');
  assert.equal(els.zoomIn.title, 'Zoom in (z)');
  assert.equal(els.zoomOut.title, 'Zoom out (Z)');
  els.hintHelp.onclick();
  els.btnStripHelp.onclick();
  els.hintLayout.onclick();
  renderUtilityBar(els, { snapshot: scenario, role: 'watch', prefs }, handlers);
  assert.equal(els.cameraCenter.title, 'Center camera (Home)');
  els.hintHelp.onclick();
  els.hintLayout.onclick();
  assert.deepEqual(calls, ['keys', 'help', 'options', 'help', 'cycle']);
  const modal = el();
  renderHelpModal(modal, true, 'en', 'bn', { snapshot: scenario, role: 'watch' });
  assert.equal(find(modal, 'dialog-title').textContent, 'Spectator controls');
  assert(!new Map(bindings(modal)).has('F3'));
  assert.doesNotMatch(modal.textContent, /save|quit|attack|inventory/i);
});

// Change the map controls without leaving stale button tooltips. Spectators
// and character-sheet navigation keep their own keys, including after a reset.
test('the HUD and utility strip follow assigned and cleared gameplay keys', t => {
  const el = documentFor(t);
  const els = Object.fromEntries(['hintLayout', 'btnStripHelp', 'cameraCenter', 'zoomIn', 'zoomOut',
    'btnCharacter', 'survivorRow', 'btnActions', 'logTitle'].map(name => [name, el()]));
  const frame = { ...scenario, hud: { survivor: 'Lee' } };
  const prefs = { language: 'en', keymap: 'bn', bindings: {
    center: '}', toggle_panel_adm: ':', help: '', player_data: 'P', messages: '@',
    zoom_in: 'Z', zoom_out: 'z',
  } };
  const paint = (snapshot, role = 'player') => {
    renderUtilityBar(els, { snapshot, role, prefs });
    renderSidebar(els, { snapshot, role, prefs });
  };
  paint(frame);
  assert.equal(els.btnStripHelp.title, 'Help (F1)');
  assert.equal(els.cameraCenter.title, 'Center camera (})');
  assert.equal(els.hintLayout.title, 'Sidebar options (:)');
  assert.equal(els.zoomIn.title, 'Zoom in (Z)');
  assert.equal(els.zoomOut.title, 'Zoom out (z)');
  assert.equal(els.btnCharacter.title, 'Character sheet (P)');
  assert.equal(els.logTitle.title, 'Message log (@)');
  paint({ ...frame, mode: 'character', map: false, character_sheet: {} });
  assert.equal(els.btnCharacter.title, 'Character sheet (@)');
  assert.equal(els.logTitle.title, 'Message log');
  paint(frame, 'watch');
  assert.equal(els.cameraCenter.title, 'Center camera (Home)');
  assert.equal(els.logTitle.title, 'Message log (P)');
  prefs.bindings = { center: '', toggle_panel_adm: '', messages: '' };
  paint(frame);
  assert.equal(els.cameraCenter.title, 'Center camera');
  assert.equal(els.hintLayout.textContent, 'Layout');
  assert.equal(els.logTitle.title, 'Message log');
  prefs.bindings = {};
  paint(frame);
  assert.equal(els.logTitle.title, 'Message log (P)');
  assert.equal(els.cameraCenter.title, 'Center camera (:)');
});

// The terminal saves default hints in both languages. Rebinding can
// change the browser display without mutating history or spectator text.
test('safe-mode notices and logs name the current keys in both languages', t => {
  const el = documentFor(t);
  const els = { messageLog: el(), noticeText: el() };
  for (const [language, raw, display] of [
    ['ko', "안전 모드 · 좀비 발견!  ' 무시  ! 끄기", '안전 모드 · 좀비 발견!  q 무시'],
    ['en', "Safe mode: spotted zombie!  ' Ignore  ! Disable", 'Safe mode: spotted zombie!  q Ignore'],
  ]) {
    const prefs = { language, keymap: 'bn', bindings: { ignore_enemy: 'q', safemode: '' } };
    const snapshot = { ...scenario, hud: { reported: true }, messages: [{ text: raw }],
      screen: { notice: [{ text: raw }] } };
    renderUtilityBar(els, { snapshot, role: 'player', prefs });
    renderSidebar(els, { snapshot, role: 'player', prefs });
    assert.equal(els.noticeText.textContent, display);
    assert.equal(els.messageLog.textContent, display);
    renderSidebar(els, { snapshot, role: 'watch', prefs });
    assert.equal(els.messageLog.textContent, raw);
    assert.equal(snapshot.messages[0].text, raw);
  }
});

// Adjacent actions fire on the first direction. Only examine and pickup
// accept the player's tile. Free look still moves a cursor before confirming.
test('adjacent action prompts never offer to jump or peek in place', t => {
  const el = documentFor(t);
  const banner = el();
  const modal = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  for (const id of ['examine', 'pickup', 'peek', 'jump', 'look']) {
    const snapshot = { ...scenario, mode: 'panel', list: { id, title: id } };
    const here = ['examine', 'pickup'].includes(id);
    renderListModal(el(), banner, snapshot, 'player', 'en', handlers);
    renderHelpModal(modal, true, 'en', 'bn', { snapshot, keybindings: true });
    const keys = new Map(bindings(modal));
    if (id === 'look') {
      assert.match(banner.textContent, /Enter confirm/);
      assert(keys.has('Enter / 5'));
      continue;
    }
    assert.match(banner.textContent, /immediately/);
    assert.doesNotMatch(banner.textContent, /Enter/);
    assert.equal(keys.has('5 / .'), here);
    const button = find(banner, 'btn-accent');
    assert.equal(Boolean(button), here);
    if (here) {
      assert.equal(button.textContent, 'Here (5)');
      button.handlers.click();
      assert.deepEqual(sent.pop(), { cmd: 'key', key: '.' });
    }
  }
});
