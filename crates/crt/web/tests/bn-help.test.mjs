import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { buildActionMenuItems, captureBindingKey, markedText, renderHelpModal, renderListModal, renderLogModal, renderScreenModal, renderSidebar, renderUtilityBar } from '../panels.js';
import { bnAction, rebindGameplay, translateDomKey } from '../protocol.js';

const scenario = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };

function documentFor(t) {
  const create = () => ({
    children: [], attributes: {}, handlers: {}, dataset: {}, content: '',
    set textContent(value) { this.content = value; this.children = []; },
    get textContent() { return this.content + this.children.map(node => node.textContent).join(''); },
    get childElementCount() { return this.children.length; },
    appendChild(child) { this.children.push(child); },
    setAttribute(name, value) { this.attributes[name] = value; },
    removeAttribute(name) { delete this.attributes[name]; },
    addEventListener(name, fn) { this.handlers[name] = fn; },
    focus() { globalThis.document.activeElement = this; },
    querySelector(selector) {
      if (selector === 'input.edit-input') return find(this, 'edit-input');
      return selector.endsWith('-search') ? find(this, selector.slice(1)) : null;
    },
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
  const labels = ['도전과제', '점수', '처치'];
  const actions = ['b', 't'].map(key => ({
    key, label: key, pick: { cmd: 'choose', panel: 'scoreboard', row: 0, action: key },
  }));
  const render = (active, role, available = actions) => {
    const list = { id: 'scoreboard', title: '점수', rows: [], tabs: { active, labels }, actions: available };
    const modal = el();
    renderListModal(modal, el(), { ...scenario, map: false, mode: 'panel', list }, role, 'ko', handlers);
    const heading = find(modal, 'frame-tabs');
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

/// Every web editor shares the same submit path. A local redraw reuses the
/// snapshot, while a server refusal must let the player edit and try again.
test('editor IME, retries and double submits follow the server snapshot', async t => {
  const create = documentFor(t);
  const sheet = { rows: [], tabs: [], total: 0, filter: '철' };
  const edit = { label: '검색', text: '철', limit: 64 };
  for (const fields of [
    { mode: 'homestead', construction: sheet },
    { mode: 'crafting', recipes: { ...sheet, subcategories: [] } },
    { mode: 'carried', inventory: { ...sheet, title: 'Inventory' } },
    { mode: 'community', trade_edit: edit, screen: { body: [] } },
    { mode: 'panel', list: { id: 'zones', title: 'Zones', rows: [], edit } },
  ]) {
    const state = { ...scenario, ...fields, map: false, editing: true };
    const modal = create();
    modal.querySelectorAll = () => [];
    const sent = [];
    const handlers = {
      keymap: 'bn', onBack: () => assert.fail('IME Escape left the editor'),
      onEditSubmit(before, after) {
        sent.push([before, after]);
        return sent.length > 1;
      },
    };
    const show = snapshot => {
      if (snapshot.list) renderListModal(modal, create(), snapshot, 'player', 'ko', handlers);
      else renderScreenModal(modal, snapshot, 'player', 'ko', handlers);
      const bar = find(modal, snapshot.inventory ? 'inventory-tools' : 'edit-form');
      const input = find(bar, 'edit-input');
      const apply = find(bar, snapshot.inventory ? 'inventory-tool' : 'btn-accent');
      const press = (key, extra) => input.handlers.keydown({ key, ...extra, preventDefault() {}, stopPropagation() {} });
      return { input, apply, press };
    };
    const { input, apply, press } = show(state);
    await Promise.resolve();
    input.focus();
    input.handlers.compositionstart();
    input.value = '철ㅅ';
    assert.equal(show(state).input, input, state.mode);
    press('Enter');
    press('Escape');
    apply.handlers.click();
    input.value = '철사';
    input.handlers.compositionend();
    for (const event of [{ repeat: true }, { isComposing: true }, { keyCode: 229 }]) press('Enter', event);
    assert.deepEqual(sent, [], state.mode);
    press('Enter'); // First transport attempt failed.
    assert(!apply.disabled);
    apply.focus();
    apply.handlers.click();
    assert.equal(document.activeElement, input);
    input.handlers.input();
    press('Enter');
    apply.handlers.click();
    const redraw = show(state);
    assert(redraw.apply.disabled);
    redraw.press('Enter');
    redraw.apply.handlers.click();
    assert.deepEqual(sent, [['철', '철사'], ['철', '철사']], state.mode);
    const retry = show({ ...state, status: { refused: 'not_now' } });
    assert(!retry.apply.disabled);
    retry.input.value = '철판';
    retry.input.handlers.input();
    retry.press('Enter');
    retry.apply.handlers.click();
    assert.deepEqual(sent.slice(2), [['철', '철판']], state.mode);
  }
});

/// A translated label can change while the player is typing. Only keep
/// the draft if the server still identifies the same field and old value.
test('a draft survives translation but never moves to another editor or draft', async t => {
  const create = documentFor(t);
  const modal = create();
  const render = async (editor, text, label) => {
    renderListModal(modal, create(), {
      ...scenario, mode: 'panel', map: false, editing: true,
      list: { id: 'zones', title: 'Zones', rows: [], edit: { editor, text, label, limit: 64 } },
    }, 'player', 'ko', { keymap: 'bn', onEditSubmit: () => assert.fail('unexpected submit') });
    await Promise.resolve();
    return find(modal, 'edit-input');
  };
  const first = await render('zones:1:name', '집', '이름');
  first.value = '우리 집';
  const translated = await render('zones:1:name', '집', 'Name');
  assert.equal(translated.value, '우리 집');
  translated.handlers.compositionstart();
  const second = await render('zones:2:name', '집', 'Name');
  assert.equal(second.value, '집');
  second.value = '대피소';
  assert.equal((await render('zones:2:name', '창고', 'Name')).value, '창고');
});

/// A construction filter accepts 100 Unicode scalars even if the browser
/// needs two UTF-16 units per character. The next character must be rejected.
test('construction counts Unicode characters and refuses an oversize paste', t => {
  const create = documentFor(t);
  const modal = create();
  const sent = [];
  renderScreenModal(modal, {
    ...scenario, map: false, editing: true, mode: 'homestead',
    construction: { filter: '', tabs: [], rows: [], total: 0 },
  }, 'player', 'ko', { keymap: 'bn', onEditSubmit: (before, after) => sent.push([before, after]) });
  const input = find(modal, 'construction-search');
  const apply = find(find(modal, 'edit-form'), 'btn-accent');
  const full = '🧱'.repeat(100);
  assert(input.maxLength >= full.length);
  input.value = full + '벽';
  input.handlers.input();
  assert.equal(find(modal, 'edit-count').textContent, '101/100');
  assert.equal(input.attributes['aria-invalid'], 'true');
  apply.handlers.click();
  assert.deepEqual(sent, []);
  input.value = full;
  input.handlers.input();
  assert.equal(find(modal, 'edit-count').textContent, '100/100');
  assert.equal(input.attributes['aria-invalid'], 'false');
  apply.handlers.click();
  assert.deepEqual(sent, [['', full]]);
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

/// Match each visible shortcut to its world direction. The camera can
/// switch projections while the same player and cursor stay on screen.
test('isometric key legends follow the active map and keep button commands in world coordinates', t => {
  const el = documentFor(t);
  const modal = el();
  const names = {
    en: ['North', 'Northeast', 'East', 'Southeast', 'South', 'Southwest', 'West', 'Northwest'],
    ko: ['북쪽', '북동쪽', '동쪽', '남동쪽', '남쪽', '남서쪽', '서쪽', '북서쪽'],
  };
  for (const lang of ['ko', 'en']) {
    const show = (state, projection = 'isometric') => {
      renderHelpModal(modal, true, lang, 'bn', { snapshot: { ...scenario, ...state }, projection, keybindings: true });
      return new Map(bindings(modal));
    };
    const digits = '89632147';
    const actions = [...digits].map((key, i) => ({ key, label: names[lang][i], pick: { cmd: 'key', key } }));
    for (const state of [
      {}, { mode: 'aim' }, { mode: 'open', actions },
      { mode: 'panel', list: { id: 'look' } }, { mode: 'panel', list: { id: 'examine' } },
    ]) {
      const rows = show(state);
      assert.deepEqual([...rows.values()].filter(label => names[lang].includes(label)), names[lang]);
      for (const [key, label] of rows) {
        const world = digits[names[lang].indexOf(label)];
        if (!world) continue;
        for (const alias of key.split(' / ')) {
          const event = { key: { '↑': 'ArrowUp', '→': 'ArrowRight', '↓': 'ArrowDown', '←': 'ArrowLeft' }[alias] ?? alias };
          const result = translateDomKey(event, { ...scenario, ...state }, { keymap: 'bn', projection: 'isometric' });
          assert.equal(result.command.key.char, world, key);
        }
      }
      assert.equal(rows.get('k / 8 / ↑'), names[lang][1]);
      assert.equal(show(state, 'square').get('k / 8 / ↑'), names[lang][0]);
    }
    const drive = show({ hud: { pace: { by: 'driving' } } });
    assert.equal(drive.get('k / 8 / ↑'), names[lang][0]);
    assert(!drive.has('u / 9'));
    assert.equal(show({}).get('K'), lang === 'ko' ? '화면을 위로' : 'Pan view up');
    renderHelpModal(modal, true, lang, 'bn', { snapshot: scenario, projection: 'isometric' });
    assert.equal(new Map(bindings(modal)).get('y u b n'), lang === 'ko'
      ? '왼쪽 위 / 오른쪽 위 / 왼쪽 아래 / 오른쪽 아래' : 'Up-left / up-right / down-left / down-right');
    const drop = { ...scenario, map: false, mode: 'carried', scrollable: false, actions, screen: { body: [] } };
    assert.equal(show(drop).get('8'), names[lang][1]);
    const screen = el();
    const sent = [];
    const handlers = { keymap: 'bn', projection: 'isometric', onCommand: cmd => sent.push(cmd), onBack() {} };
    renderScreenModal(screen, drop, 'player', lang, handlers);
    const button = find(screen, 'scenario-controls').children.find(btn => btn.textContent.startsWith('[8]'));
    assert.equal(button.textContent, '[8] ' + names[lang][1]);
    button.handlers.click();
    assert.deepEqual(sent.pop(), { cmd: 'key', key: '9' });
    const site = { key: '9', arrow: '↗', label: names[lang][1], target: 'floor' };
    const plan = {
      ...scenario, map: false, mode: 'homestead', actions: [actions[1]],
      construction: {
        placing: true, tabs: [], rows: [], selected: 0, total: 1,
        details: { name: 'Wall', stage: 1, stages: 1, category: 'Furniture', directions: [site], requirements: [] },
      },
    };
    assert.equal(show(plan).get('8'), site.label);
    renderScreenModal(screen, plan, 'player', lang, handlers);
    const target = find(screen, 'construction-site');
    assert.equal(target.textContent, '8 ↑ ' + site.label + ' · floor');
    target.handlers.click();
    assert.deepEqual(sent.pop(), actions[1].pick);
  }
});

/// A free LOOK cursor owns e. A nearby item or creature uses both e and
/// E for details. Neither is the time-consuming peek on a legacy list.
test('LOOK and nearby keybindings keep the visible detail action ahead of a background peek', t => {
  const modal = documentFor(t)();
  for (const lang of ['ko', 'en']) {
    const details = lang === 'ko' ? '자세히' : 'Details';
    const peek = lang === 'ko' ? '엿보기 (2초)' : 'Peek (2 s)';
    for (const id of ['look', 'listitems']) {
      const actions = [['.', details], ['e', peek]].map(([key, label]) => ({
        key, label, pick: { cmd: 'choose', panel: id, row: 21, action: key },
      }));
      const snapshot = { ...scenario, map: id === 'look', mode: 'panel', list: { id, actions } };
      renderHelpModal(modal, true, lang, 'bn', { snapshot, keybindings: true });
      const rows = new Map(bindings(modal));
      assert(![...rows.values()].includes(peek));
      if (id === 'look') {
        assert.equal(rows.get('e'), lang === 'ko' ? '칸 상세 정보' : 'Extended description');
      } else {
        assert.equal(rows.get('e / E / Enter'), details);
        for (const key of ['e', 'E']) {
          assert.deepEqual(translateDomKey({ key }, snapshot, { keymap: 'bn' }).command, actions[0].pick);
        }
      }
    }
  }
});

/// The same V legend drives touch and help in both languages. Redraw it
/// with a new tab to make sure a stale touch cannot act on the previous row.
test('nearby touch buttons and help use only the current tab and its offered choices', t => {
  const el = documentFor(t);
  const modal = el();
  const help = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack: () => sent.push('back') };
  for (const lang of ['ko', 'en']) {
    const labels = lang === 'ko' ? ['주변 물품', '주변 생물', '주변 차량'] : ['Nearby items', 'Nearby creatures', 'Nearby vehicles'];
    const names = lang === 'ko'
      ? { T: '물품 옆까지 이동', '<': '이전 위치', '>': '다음 위치', x: '둘러보기', f: '조준', m: '지도에서 보기', t: '다음 탭', b: '이전 탭' }
      : { T: 'Travel next to item', '<': 'Previous location', '>': 'Next location', x: 'Look around', f: 'Aim', m: 'Show on map', t: 'Next tab', b: 'Previous tab' };
    Object.assign(names, lang === 'ko' ? { r: '검색 초기화', '/': '검색', o: '분류순 정렬' }
      : { r: 'Reset filter', '/': 'Filter', o: 'Sort by category' });
    const rules = lang === 'ko' ? { a: '안전모드 차단 목록에 추가', r: '안전모드 차단 목록에서 제거' }
      : { a: 'Add to safemode blacklist', r: 'Remove from safemode blacklist' };
    const render = (active, keys, role = 'player') => {
      const id = [179, 52, '18446744073709551590'][active];
      const labelsByKey = active === 1 ? { ...names, ...rules } : names;
      const whole = active === 0 ? 'btor' : 'bto';
      const choice = key => ({ key, label: labelsByKey[key],
        pick: { cmd: 'choose', panel: 'listitems', row: whole.includes(key) ? 0 : id, action: key } });
      const actions = [...keys, 'b', 't'].map(choice);
      // An old row and a command from another panel are not nearby actions.
      actions.push({ key: 'e', label: 'Peek', pick: { ...choice('x').pick, action: 'e' } },
        { key: 'i', label: 'Stale', pick: { ...choice('i').pick, row: 176 } },
        { key: 'n', label: 'Unrelated', pick: { ...choice('n').pick, panel: 'look' } });
      const list = { id: 'listitems', title: labels[active], tabs: { active, labels }, nearby: {}, actions,
        filter: keys.includes('r') ? ['nail', '좀비'][active] : '',
        rows: [{ id, selected: true, enabled: true, cells: ['row'] }] };
      const snapshot = { ...scenario, mode: 'panel', map: false, list,
        navigation: [{ key: 'T', label: 'Raw key', pick: { cmd: 'key', key: 'T' } },
          { key: '/', label: names['/'], pick: { cmd: 'key', key: '/' } }] };
      renderListModal(modal, el(), snapshot, role, lang, handlers);
      renderHelpModal(help, true, lang, 'bn', { snapshot, role, keybindings: true });
      const rows = new Map(bindings(help));
      renderHelpModal(help, true, lang, 'bn', { snapshot, role, keybindings: false });
      assert.deepEqual(new Map(bindings(help)), rows);
      const controls = find(modal, 'scenario-controls') ?? find(modal, 'modal-footer');
      assert.doesNotMatch(controls.textContent + help.textContent, /Peek|Stale|Unrelated|Raw key/);
      assert.doesNotMatch(controls.textContent, /\[[<>tbm]\]/);
      const button = key => controls.children.find(node => node.textContent.endsWith(labelsByKey[key]));
      return { rows, button, choice };
    };
    const items = render(0, '<>Tmor');
    assert.equal(items.rows.get('f F /'), names['/']);
    assert.equal(items.rows.get('r / R'), names.r);
    assert.equal(items.button('r').attributes['aria-keyshortcuts'], 'R Shift+R');
    items.button('r').handlers.click();
    assert.deepEqual(sent.pop(), items.choice('r').pick);
    for (const [key, hint, helpKey] of [['T', 'T', 'T'], ['<', '←', '← / h / 4'], ['>', '→', '→ / l / 6'],
      ['b', 'Shift+Tab', 'Shift+Tab'], ['t', 'Tab', 'Tab']]) {
      assert.equal(items.rows.get(helpKey), names[key]);
      const btn = items.button(key);
      assert.equal(btn.textContent, '[' + hint + '] ' + names[key]);
      btn.handlers.click();
      assert.deepEqual(sent.pop(), items.choice(key).pick);
    }
    assert(!items.rows.has('x') && !items.rows.has('f'));
    assert.equal(items.button('m').textContent.trim(), names.m);
    items.button('m').handlers.click();
    assert.deepEqual(sent.pop(), items.choice('m').pick);
    const tabs = find(modal, 'modal-title-wrap').children;
    tabs[1].handlers.click();
    tabs[2].handlers.click();
    assert.deepEqual(sent.splice(0), [items.choice('t').pick, items.choice('b').pick]);
    const creatures = render(1, 'xf');
    assert(!creatures.rows.has('r / R') && !creatures.rows.has('f F /'));
    items.button('T').handlers.click();
    tabs[1].handlers.click();
    assert.deepEqual(sent, []);
    assert(!creatures.rows.has('T') && !creatures.rows.has('← / h / 4'));
    for (const key of ['x', 'f']) {
      assert.equal(creatures.rows.get(key), names[key]);
      creatures.button(key).handlers.click();
      creatures.button(key).handlers.click();
      assert.deepEqual(sent.pop(), creatures.choice(key).pick);
      assert.deepEqual(sent, []);
    }
    const noRule = render(1, '');
    for (const key of 'xfar') assert(!noRule.rows.has(key) && !noRule.button(key));
    // Entering V from LOOK disables targeting but can offer a safety rule.
    // A late click must expire when the server sends the opposite choice.
    for (const key of 'ar') {
      const fromLook = render(1, key);
      assert(!fromLook.rows.has('x') && !fromLook.rows.has('f') && !fromLook.rows.has('r / R'));
      assert.equal(fromLook.rows.get(key), rules[key]);
      assert(!fromLook.rows.has(key === 'a' ? 'r' : 'a'));
      const control = fromLook.button(key);
      assert.equal(control.textContent, '[' + key + '] ' + rules[key]);
      assert.equal(control.attributes['aria-keyshortcuts'], key.toUpperCase());
      control.handlers.click();
      control.handlers.click();
      assert.deepEqual(sent.splice(0), [fromLook.choice(key).pick]);
      const stale = render(1, key).button(key);
      render(1, key === 'a' ? 'r' : 'a');
      stale.handlers.click();
      const watch = render(1, key, 'watch');
      assert(!watch.rows.has(key) && watch.button(key).disabled);
      watch.button(key).handlers.click();
      assert.deepEqual(sent, []);
    }
    const vehicles = render(2, 'm');
    assert(!vehicles.rows.has('x') && !vehicles.rows.has('T'));
    vehicles.button('m').handlers.click();
    assert.deepEqual(sent.pop(), vehicles.choice('m').pick);
    const watcher = render(1, 'xf', 'watch');
    for (const key of ['x', 'f']) {
      assert(!watcher.rows.has(key));
      assert(watcher.button(key).disabled);
      watcher.button(key).handlers.click?.();
    }
    assert.deepEqual(sent, []);
  }
});

/// Priority changes the item name color, while the selected row and all
/// locations retain their usual contrast. Exercise the same buttons as touch.
test('V marks priority groups, active rules and only the current editor choices', t => {
  const el = documentFor(t);
  const modal = el();
  const help = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack() {} };
  for (const lang of ['ko', 'en']) {
    const high = lang === 'ko' ? '높은 우선순위' : 'HIGH PRIORITY';
    const low = lang === 'ko' ? '낮은 우선순위' : 'LOW PRIORITY';
    const actions = [['o', 'Sort'], ['+', high], ['-', low]].map(([key, label]) =>
      ({ key, label, pick: { cmd: 'choose', panel: 'listitems', row: 0, action: key } }));
    const rows = ['high', 'high', undefined, 'low'].map((priority, index) => ({
      id: index + 1, enabled: true, selected: index === 0, priority,
      cells: [priority === 'high' ? high : priority === 'low' ? low : 'Tools', 'Item ' + index, '2', '1 N'],
    }));
    const render = (active, nearby, role = 'player') => {
      const list = { id: 'listitems', title: 'V', tabs: { active }, actions, rows, nearby };
      const snapshot = { ...scenario, mode: 'panel', map: false, list };
      renderListModal(modal, el(), snapshot, role, lang, handlers);
      renderHelpModal(help, true, lang, 'bn', { snapshot, role, keybindings: true });
      const controls = find(modal, 'scenario-controls') ?? find(modal, 'modal-footer');
      return key => controls.children.find(node => node.textContent.startsWith('[' + key + ']'));
    };
    const items = render(0, { categories: true, high_priority: true });
    const content = find(modal, 'list-scroll-wrap').children;
    assert.deepEqual(content.filter(row => row.className.includes('nearby-category bn-fg-magenta'))
      .map(row => row.textContent), [high, 'Tools', low]);
    const buttons = content.filter(row => row.dataset.rowId);
    assert.deepEqual(buttons.map(row => row.dataset.priority), rows.map(row => row.priority));
    assert.equal(buttons[0].attributes['aria-description'].toUpperCase(), high);
    assert.equal(buttons.at(-1).attributes['aria-description'].toUpperCase(), low);
    assert.deepEqual(buttons.map(row => find(row, 'list-cell-first').className),
      ['list-cell-first', 'list-cell-first bn-fg-yellow', 'list-cell-first', 'list-cell-first bn-fg-red']);
    for (const row of buttons) assert.equal(row.children.at(-1).className, 'list-cell-rest');
    assert(items('+').textContent.endsWith('✓'));
    assert(items('+').attributes['aria-label'].includes(high));
    assert(!items('-').textContent.endsWith('✓'));
    for (const { key, label, pick } of actions.slice(1)) {
      assert.equal(new Map(bindings(help)).get(key), label);
      items(key).handlers.click();
      items(key).handlers.click();
      assert.deepEqual(sent.splice(0), [pick]);
    }
    const previous = render(0, { low_priority: true });
    assert(previous('-').textContent.endsWith('✓'));
    assert(!find(modal, 'nearby-category'));
    for (const active of [1, 2]) {
      const other = render(active, {});
      assert(!find(modal, 'list-scroll-wrap').children.some(row => row.dataset.priority));
      for (const key of '+-') {
        assert(!other(key) && !new Map(bindings(help)).has(key));
        previous(key).handlers.click();
      }
    }
    assert.deepEqual(sent, []);
    const watcher = render(0, {}, 'watch');
    assert(watcher('+').disabled && watcher('-').disabled);
  }
});

/// Ctrl+U and the clear button edit only the local V draft. Preserve the
/// original rule for submission, including an IME redraw or canceled edit.
test('V clears a search or priority draft without sending or losing the previous rule', async t => {
  const el = documentFor(t);
  const modal = el();
  const help = el();
  const sent = [];
  const handlers = { keymap: 'bn', onBack: () => sent.push('back'),
    onEditSubmit: (previous, text) => sent.push([previous, text]) };
  const draw = async (field, props = {}) => {
    const edit = { editor: 'listitems:179:' + field, text: '못', label: '우선순위', limit: 1024, char_limit: 256 };
    const list = { id: 'listitems', title: '주변 물품', nearby: {}, edit, rows: [], ...props };
    const snapshot = { ...scenario, mode: 'panel', map: false, editing: true, list };
    renderListModal(modal, el(), snapshot, 'player', 'ko', handlers);
    renderHelpModal(help, true, 'ko', 'bn', { snapshot, keybindings: true });
    await Promise.resolve();
    return find(modal, 'edit-input');
  };
  const press = (input, key, extra = {}) => {
    let handled = 0;
    input.handlers.keydown({ key, preventDefault() { handled++; }, stopPropagation() { handled++; }, ...extra });
    return handled;
  };
  for (const field of ['nearby-high', 'nearby-low', '/']) {
    const input = await draw(field);
    const clear = find(modal, 'nearby-clear');
    assert.equal(clear.attributes['aria-keyshortcuts'], 'Control+U');
    assert.equal(new Map(bindings(help)).get('Ctrl+U'), '입력 지우기');
    assert.equal(document.activeElement, input);
    for (const extra of [{ ctrlKey: false }, { metaKey: true }, { altKey: true }, { shiftKey: true },
      { isComposing: true }, { keyCode: 229 }]) {
      assert.equal(press(input, 'u', { ctrlKey: true, ...extra }), 0);
    }
    input.handlers.compositionstart();
    assert.equal(press(input, 'u', { ctrlKey: true }), 0);
    clear.handlers.click();
    input.handlers.compositionend();
    assert.equal(input.value, '못');
    input.value = '끈'.repeat(257);
    input.handlers.input();
    assert.equal(input.attributes['aria-invalid'], 'true');
    assert.equal(press(input, 'ㅕ', { ctrlKey: true, code: 'KeyU' }), 2);
    assert.equal(input.value, '');
    assert.equal(find(modal, 'edit-count').textContent, '0/256');
    assert.equal(input.attributes['aria-invalid'], 'false');
    assert(clear.disabled);
    assert.deepEqual(sent, []);
    assert.equal(press(input, 'Escape'), 2);
    assert.deepEqual(sent.splice(0), ['back']);
    renderListModal(modal, el(), { ...scenario, mode: 'panel', map: false,
      list: { id: 'listitems', title: '주변 물품', nearby: {}, rows: [] } }, 'player', 'ko', handlers);
    const again = await draw(field);
    assert.equal(again.value, '못');
    press(input, 'Enter');
    assert.deepEqual(sent, []);
    find(modal, 'nearby-clear').handlers.click();
    assert.equal(again.value, '');
    assert.equal(document.activeElement, again);
    press(again, 'Enter');
    press(again, 'Enter');
    assert.deepEqual(sent.splice(0), [['못', '']]);
  }
  renderListModal(modal, el(), scenario, 'player', 'ko', handlers);
  for (const props of [{ id: 'inventory' }, { nearby: undefined }]) {
    const other = await draw('/', props);
    assert(!find(modal, 'nearby-clear'));
    assert.equal(press(other, 'u', { ctrlKey: true }), 0);
    assert.equal(other.value, '못');
  }
});

/// Keep a Korean V search on its real input through a HUD redraw. Neither
/// command letters nor the Enter ending composition may act on a list row.
test('a V filter keeps IME text separate from travel, look, aim and safemode', async t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const list = {
    id: 'listitems', title: '주변 물품', nearby: {}, rows: [{ id: 179, selected: true, enabled: true }],
    edit: { editor: 'listitems/filter', text: '', label: '검색', limit: 64 },
    actions: [...'Txfar'].map(key => ({ key, label: key, pick: { cmd: 'choose', panel: 'listitems', row: 179, action: key } })),
  };
  const draw = () => renderListModal(modal, el(), { ...scenario, mode: 'panel', map: false, editing: true, list },
    'player', 'ko', { keymap: 'bn', onCommand: cmd => sent.push(cmd), onEditSubmit: (old, text) => sent.push([old, text]),
      onBack: () => sent.push('back') });
  draw();
  await Promise.resolve();
  const field = find(modal, 'edit-input');
  assert.equal(document.activeElement, field);
  assert.equal(find(modal, 'scenario-controls').children.length, 0);
  field.handlers.compositionstart();
  field.value = 'TxfarR 한글';
  draw();
  assert.equal(find(modal, 'edit-input'), field);
  const key = (key, more) => field.handlers.keydown({ key, preventDefault() {}, stopPropagation() {}, ...more });
  for (const char of 'TxfarR') key(char);
  key('Enter', { isComposing: true, keyCode: 229 });
  field.handlers.compositionend();
  key('Enter', { repeat: true });
  assert.deepEqual(sent, []);
  key('Enter');
  assert.deepEqual(sent, [['', 'TxfarR 한글']]);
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

/// A Korean IME reports Process even for shortcut keys. Start from the
/// rendered action button and verify that only the active editor consumes it.
test('binding and confirming physical keys works under IME without intercepting the filter', t => {
  const modal = documentFor(t)();
  const changes = [];
  renderHelpModal(modal, true, 'ko', 'bn', {
    snapshot: scenario, role: 'player', keybindings: true,
    onBindings: (keys, id) => changes.push([keys, id]),
  });
  const filter = find(modal, 'help-filter');
  const examine = find(modal, 'help-grid').children.find(row => row.attributes['data-binding'] === 'examine');
  const key = (code, fields = {}) => captureBindingKey(modal, { key: 'Process', code, isComposing: true, ...fields });
  assert(!key('KeyE', { target: filter }));
  assert(!key('Enter', { key: 'Enter', target: filter }));
  assert(!filter.disabled);
  for (const [code, fields, shortcut] of [
    ['KeyZ', {}, 'z'], ['KeyZ', { shiftKey: true }, 'Z'], ['KeyV', { shiftKey: true, key: 'ㅍ' }, 'V'],
    ['KeyP', { shiftKey: true }, 'P'], ['KeyP', { ctrlKey: true }, 'Ctrl+P'],
  ]) {
    examine.handlers.click();
    assert(key(code, fields));
    assert.match(find(modal, 'binding-hint').textContent, /두 키를 바꿀까요/);
    assert(key('KeyY', { repeat: true }));
    assert(key('KeyY', { ctrlKey: true }));
    assert(key('KeyN', { isComposing: false }));
    assert(!filter.disabled);
    assert.deepEqual(changes, []);
    examine.handlers.click();
    assert(key(code, fields));
    assert(key('KeyY', { shiftKey: true }));
    assert.deepEqual(changes.splice(0), [[rebindGameplay({}, 'examine', shortcut).bindings, 'examine']]);
    assert(!filter.disabled);
  }
  examine.handlers.click();
  assert(key('KeyH'));
  assert.match(find(modal, 'binding-hint').textContent, /사용할 수 없습니다/);
  assert(key('Escape'));
  assert(!filter.disabled);
  assert.deepEqual(changes, []);
});

/// Map bindings are local to gameplay. Open quick help in each context
/// after swapping zoom with examine and nearby, then compare it to ?.
test('F1 shows the current zoom, examine and nearby keys in both languages', t => {
  const modal = documentFor(t)();
  const changed = rebindGameplay(rebindGameplay({}, 'zoom_in', 'e').bindings, 'zoom_out', 'V').bindings;
  for (const lang of ['en', 'ko']) {
    const zoom = lang === 'ko' ? '확대 / 축소' : 'Zoom in / out';
    const show = (snapshot, overrides, keybindings = false) => {
      renderHelpModal(modal, true, lang, 'bn', { snapshot, bindings: overrides, keybindings, projection: 'isometric' });
      return new Map(bindings(modal));
    };
    assert.equal(show(scenario).get('z / Z'), zoom);
    const map = show(scenario, changed);
    assert.equal(map.get('e / V'), zoom);
    assert.equal(map.get('z'), lang === 'ko' ? '주변 조사' : 'Examine nearby terrain');
    assert(!map.has('z / Z'));
    for (const context of [
      { mode: 'panel', list: { id: 'look' } },
      { mode: 'aim' },
      { mode: 'overmap', map: false },
      { mode: 'panel', list: { id: 'examine' } },
    ]) {
      const snapshot = { ...scenario, ...context };
      const quick = show(snapshot, changed);
      assert.deepEqual(quick, show(snapshot, changed, true));
      assert(!quick.has('e / V') && !quick.has('S'));
      if (snapshot.mode === 'overmap') {
        assert.equal(quick.get('z / Z'), lang === 'ko' ? '지도 확대 / 축소' : 'Zoom map in / out');
      } else {
        assert.equal(quick.get('k / 8 / ↑'), lang === 'ko' ? '북동쪽' : 'Northeast');
        if (snapshot.list?.id === 'examine') {
          assert(!quick.has('z / Z') && !quick.has('e') && !quick.has('V'));
          assert.equal(quick.get('Enter / 5 / .'), lang === 'ko' ? '현재 칸' : 'Current tile');
        } else assert.equal(quick.get('z / Z'), zoom);
        if (snapshot.list?.id === 'look') {
          assert.equal(quick.get('e'), lang === 'ko' ? '칸 상세 정보' : 'Extended description');
          assert.equal(quick.get('V'), lang === 'ko' ? '주변 물품과 생물, 차량' : 'List items, creatures and vehicles');
        }
      }
    }
  }
});

/// F3 covers the map. Loading requires an occupied slot and Enter only
/// confirms an existing request, so neither should be offered unconditionally.
test('save slot help follows selection and confirmation over a live or finished game', t => {
  const modal = documentFor(t)();
  for (const lang of ['en', 'ko']) {
    const show = (selected, pending, dead = false) => {
      const status = { slots: { selected, pending, used: [false, true, false, false] } };
      const snapshot = { ...scenario, status, hud: { finished: dead, health: { value: dead ? 0 : 50 } } };
      renderHelpModal(modal, true, lang, 'bn', { snapshot });
      const keys = new Map(bindings(modal));
      assert(!keys.has('e') && !keys.has('z / Z'));
      assert(keys.has('↑ / ↓') && keys.has('1 – 4') && keys.has('Esc'));
      return keys;
    };
    const empty = show(0, null);
    assert(empty.has('P / p') && !empty.has('L / l') && !empty.has('Enter'));
    const write = show(1, 'write');
    assert(write.has('P / p') && write.has('L / l'));
    assert.equal(write.get('Enter'), lang === 'ko' ? '덮어쓰기 확인' : 'Confirm overwrite');
    const read = show(1, 'read', true);
    assert(read.has('L / l') && !read.has('P / p'));
    assert.equal(read.get('Enter'), lang === 'ko' ? '불러오기 확인' : 'Confirm load');
  }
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
  const atlas = show({ mode: 'overmap', map_notes: {} });
  assert.equal(atlas.get('/'), 'Search known terrain and notes');
  assert(!atlas.has('W'));
  const travel = { path: [[3, 4, 0]], serial: 9, confirm: false };
  const route = { mode: 'overmap', map_notes: { center: [3, 4, 0], travel } };
  assert.equal(show(route).get('W'), 'Preview route · Press again to confirm travel');
  assert(!show({ ...route, map_notes: { ...route.map_notes, search: { count: 1 } } }).has('W'));
  const question = show({ ...route, map_notes: { ...route.map_notes, travel: { ...travel, confirm: true } } });
  assert.equal(question.get('Y'), 'Yes');
  assert.equal(question.get('N / Esc'), 'No');
  assert(!question.has('W') && !question.has('/') && !question.has('z / Z'));
  const results = show({ mode: 'overmap', map_notes: { search: { count: 3 } } });
  assert.equal(results.get('Shift+Tab'), 'Previous result');
  assert.equal(results.get('Tab'), 'Next result');
  assert.equal(results.get('Enter'), 'Select location');
  assert.equal(results.get('Esc / q / Q / Space'), 'Cancel search');
  assert(!results.has('0') && !results.has('N'));
  const empty = show({ mode: 'overmap', map_notes: { search: { count: 0 } } });
  assert.equal(empty.get('/'), 'Search again');
  assert.equal(empty.get('Enter / Esc / q / Q / Space'), 'Back to map');
  for (const key of ['Tab', 'Shift+Tab', 'Enter', 'Enter, /', '0', 'N']) assert(!empty.has(key));
  for (const key of 'EPc') assert(!map.has(key));
  const marked = show({ mode: 'overmap', map_notes: { center: [3, -4, 2], explored: [], path: [] } });
  assert.equal(marked.get('E'), 'Toggle explored terrain');
  assert.equal(marked.get('P'), 'Mark or unmark travel path');
  assert.equal(marked.get('c'), 'Set or clear custom waypoint');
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
  assert(!shortcuts.has('s / F'));
  const thrown = show({ ...aim, actions: [keyItem('.', 'Throw')] });
  assert.equal(thrown.get('f / Enter'), 'Throw');
  assert(!thrown.has('. / 5') && !thrown.has('s / F'));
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

/// TARGET accepts a change of ammunition or firing mode. Reload and unload
/// belong to the map even when the shared CRT snapshot offers both actions.
test('BN aiming hides legacy reload and unload controls without hiding switch ammo', t => {
  const el = documentFor(t);
  for (const [lang, reload, unload, ammo, mode] of [
    ['en', 'Reload', 'Unload', 'Switch ammo', 'Fire mode'],
    ['ko', '재장전', '비우기', '탄약 전환', '사격 모드'],
  ]) {
    const actions = [[':', reload], ['-', unload], ['o', ammo], ['m', mode]].map(([key, label]) =>
      ({ key, label, pick: { cmd: 'key', key } }));
    const aim = { ...scenario, mode: 'aim', aim: { distance: 2 }, actions };
    const shortcuts = snapshot => {
      const modal = el();
      renderHelpModal(modal, true, lang, 'bn', { snapshot, keybindings: true });
      return new Map(bindings(modal));
    };
    const keys = shortcuts(aim);
    for (const key of ['r', 'U', ':', '-']) assert(!keys.has(key), key);
    assert.equal(keys.get('o'), ammo);
    assert.equal(keys.get('s / F'), mode);
    const map = shortcuts(scenario);
    assert.equal(map.get('r'), reload);
    assert(map.has('U'));
    const banner = el();
    renderListModal(el(), banner, aim, 'player', lang, { keymap: 'bn', onBack() {} });
    assert(!banner.textContent.includes(reload) && !banner.textContent.includes(unload));
    assert(banner.textContent.includes('[o] ' + ammo));
    assert.deepEqual(buildActionMenuItems(aim, lang), actions.slice(2));
    assert.deepEqual(buildActionMenuItems(aim, lang, '', 'crt'), actions);
    assert.deepEqual(buildActionMenuItems({ ...aim, overmap_mini: null }, lang), actions);
  }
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
  assert.equal(els.hintLayout.children.at(-1).textContent, 'Sidebar options');
  assert.equal(els.logTitle.title, 'Message log');
  prefs.bindings = {};
  paint(frame);
  assert.equal(els.logTitle.title, 'Message log (P)');
  assert.equal(els.cameraCenter.title, 'Center camera (:)');
});

/// A blocked step has no action number. Keep its current shortcuts visible
/// in the map footer when the sidebar is hidden, and in the full log on P.
test('a repeated safe-mode warning follows reassigned keys on the map and in the log', t => {
  const el = documentFor(t);
  const els = { noticeText: el(), viewportFooter: el(), messageLog: el() };
  const prefs = { language: 'en', keymap: 'bn', sidebar_style: 'labels',
    bindings: { safemode: 'm', ignore_enemy: 'i' } };
  const raw = "Spotted hazmat zombie--safe mode is on! (Press ! to turn it off, Press ' to ignore monster)";
  const display = "Spotted hazmat zombie--safe mode is on! (Press m to turn it off, Press i to ignore monster)";
  const snapshot = { ...scenario, hud: { reported: true }, screen: { notice: [{ text: raw }] },
    messages: [{ tone: 'warn', text: raw, count: 2 }] };
  const state = { snapshot, role: 'player', prefs };
  renderUtilityBar(els, state);
  renderSidebar(els, state);
  assert.equal(els.noticeText.textContent, display);
  assert.equal(els.noticeText.className, 'notice-text is-warning');
  assert.equal(els.messageLog.textContent, display + ' x 2');
  assert.equal(els.viewportFooter.attributes['data-logged'], 'true');
  prefs.hidden_panels = { labels: ['log'] };
  renderUtilityBar(els, state);
  assert.equal(els.viewportFooter.attributes['data-logged'], 'false');
  assert.equal(els.viewportFooter.hidden, false);
  const log = el();
  renderLogModal(log, true, snapshot.messages, 'en', false, prefs);
  assert.equal(find(log, 'log-warn').textContent, display + ' x 2');
  assert.equal(snapshot.messages[0].text, raw);
});

/// What: `/` in the message window finds messages by their text, or by BN's
/// name of a type and a colon. Why: a long log hides an old event. How: type
/// into the field of a window with three messages, in both languages.
test('the message window filters by text and by type', t => {
  const log = documentFor(t)();
  const entries = [
    { text: 'You bleed', tone: 'danger', count: 2 },
    { text: 'You feel well', tone: 'good' },
    { text: 'You wait: done', tone: 'plain' },
  ];
  const search = (value, lang = 'en') => {
    renderLogModal(log, true, entries, lang, false, {});
    const filter = find(log, 'help-filter');
    filter.value = value;
    filter.handlers.input();
    return find(log, 'log-modal-list').children.map(row => row.textContent);
  };
  assert.equal(search('').length, 3);
  assert.deepEqual(search('FEEL'), ['You feel well']);
  assert.deepEqual(search('bad:'), ['You bleed x 2']);
  assert.deepEqual(search('부정적:x 2', 'ko'), ['You bleed x 2']);
  assert.deepEqual(search('good:bleed'), ['No matching messages.']);
  // Without a type before it, BN looks only for what follows the colon.
  assert.deepEqual(search('wait: done'), ['You wait: done']);
});

/// An imported game starts without any message. The page then wrote its own
/// log from the status line, which gained a copy with each change of language
/// and told of a window when only its curtains moved. Give the sidebar such a
/// frame in both languages and expect an empty log.
test('the log of a game without messages does not repeat the status line', t => {
  const el = documentFor(t);
  const els = { messageLog: el() };
  for (const [language, message] of [['en', 'Opened the window.  1.00 s'], ['ko', '창문을 열었습니다.  1.00 s']]) {
    const snapshot = { ...scenario, hud: { event: 'V vehicle   $ controls', message } };
    renderSidebar(els, { snapshot, role: 'player', prefs: { language }, logs: [{ kind: 'msg', count: 1, text: message }] });
    assert.equal(els.messageLog.textContent, '');
  }
});

// The terminal saves default hints in both languages. Rebinding can
// change the browser display without mutating history or spectator text.
test('safe-mode notices and logs name the current keys in both languages', t => {
  const el = documentFor(t);
  const els = { messageLog: el(), noticeText: el() };
  for (const [language, raw, display] of [
    ['ko', "좀비(을)를 발견하여 안전모드가 활성화되었습니다! (끄려면 입력 !, 적을 무시하려면 입력 ')",
      '좀비(을)를 발견하여 안전모드가 활성화되었습니다! (끄려면 시도, 적을 무시하려면 입력 q)'],
    ['en', "Spotted zombie--safe mode is on! (Press ! to turn it off, Press ' to ignore monster)",
      'Spotted zombie--safe mode is on! (Try to turn it off, Press q to ignore monster)'],
    // A saved history can still hold the warnings of older versions.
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

// Adjacent actions fire on the first direction. Smash can target a corpse
// underfoot. Free look still moves a cursor before confirming.
test('adjacent action prompts never offer to jump or peek in place', t => {
  const el = documentFor(t);
  const banner = el();
  const modal = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  for (const id of ['examine', 'pickup', 'peek', 'jump', 'smash', 'drop_adj', 'look']) {
    const snapshot = { ...scenario, mode: 'panel', list: { id, title: id } };
    const here = ['examine', 'pickup', 'smash', 'drop_adj'].includes(id);
    renderListModal(el(), banner, snapshot, 'player', 'en', handlers);
    renderHelpModal(modal, true, 'en', 'bn', { snapshot, keybindings: true });
    const keys = new Map(bindings(modal));
    if (id === 'look') {
      assert.match(banner.textContent, /Enter .*left click.*finish/i);
      assert(keys.has('Enter / Esc'));
      assert.equal(keys.get('5 / .'), 'Tile information');
      assert(!keys.has('Enter / 5 / .'));
      assert.match(find(banner, 'btn-accent').textContent, /Tile information/);
      for (const key of ['0', 'f', 'T', 'V', 'N', 'z / Z', 'e']) assert(keys.has(key), key);
      const actions = find(banner, 'look-actions').children;
      for (const key of ['e', 'f', '0', 'V', 'T']) {
        actions.find(button => button.textContent.startsWith('[' + key + ']')).handlers.click();
        assert.deepEqual(sent.pop(), translateDomKey({ key }, snapshot, { keymap: 'bn' }).command);
      }
      continue;
    }
    assert.match(banner.textContent, /immediately/);
    assert.doesNotMatch(banner.textContent, /Enter/);
    assert.equal(keys.has('Enter / 5 / .'), here && id !== 'smash');
    assert.equal(keys.has('5 / .'), id === 'smash');
    const button = find(banner, 'btn-accent');
    assert.equal(Boolean(button), here);
    if (here) {
      assert.equal(button.textContent, 'Here (5)');
      button.handlers.click();
      assert.deepEqual(sent.pop(), { cmd: 'key', key: '.' });
    }
  }
});

/// Drawing by number uses the shortcut of each visible gun. After filtering,
/// the only remaining pistol can still be number 2, even in the first row.
test('the draw menu displays the original digits on both sides of a filter', t => {
  const el = documentFor(t);
  const modal = el();
  const rows = ['M24', 'USP .45'].map((name, index) => ({
    id: 2 ** 52 + 100 + index, shortcut: String(index + 1), enabled: true, cells: [name],
  }));
  for (const filter of ['', 'USP']) {
    const shown = rows.slice(filter ? 1 : 0).map((row, index) => ({ ...row, selected: index === 0 }));
    const list = { id: 'fire', title: 'Do what?', filter, rows: shown };
    const snapshot = { ...scenario, map: false, mode: 'panel', list };
    renderListModal(modal, el(), snapshot, 'player', 'en', { keymap: 'bn', onBack() {} });
    const buttons = find(modal, 'list-scroll-wrap').children;
    assert.equal(modal.dataset.uilist, 'true');
    assert.deepEqual(buttons.map(b => find(b, 'list-shortcut')?.textContent), filter ? ['2'] : ['1', '2']);
    assert.deepEqual(translateDomKey({ key: '2' }, snapshot, { keymap: 'bn' }).command,
      { cmd: 'press', key: { char: '2' } });
  }
});

/// Ejection uses the same item list as reload. Keep the disabled store row
/// visible, and send the drop command with its exact large id by touch.
test('the reload prompt keeps the ejection digits and the selected physical pair', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const rows = ['Store in inventory', 'Drop item', 'Wear item'].map((label, i) => {
    const raw = BigInt(i + 1) * (1n << 52n) + 15904801009n;
    const id = i === 0 ? Number(raw) : String(raw);
    const enabled = i === 1;
    const command = { cmd: 'choose', panel: 'reload-item', row: id, action: enabled ? '.' : ' ' };
    return { id, shortcut: String(i + 1), enabled, selected: enabled, cells: [label], command };
  });
  const list = { id: 'reload-item', title: 'Eject magazine?', rows };
  const snapshot = { ...scenario, map: false, mode: 'panel', list };
  renderListModal(modal, el(), snapshot, 'player', 'en',
    { keymap: 'bn', onBack() {}, onCommand: command => sent.push(command) });
  const buttons = find(modal, 'list-scroll-wrap').children;
  assert.deepEqual(buttons.map(b => find(b, 'list-shortcut')?.textContent), ['1', '2', '3']);
  assert.match(buttons[0].className, /disabled-row/);
  buttons[1].handlers.click();
  assert.deepEqual(sent, [rows[1].command]);
  assert.deepEqual(translateDomKey({ key: '2' }, snapshot, { keymap: 'bn' }).command,
    { cmd: 'press', key: { char: '2' } });
});

/// NPC and vehicle menus can carry shortcuts on individual rows only.
/// Show their exact case and send the same choice for touch and keyboard.
test('examine rows show shortcuts even without a whole-menu action', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  const rows = ['s', 'S', 'w', 'i'].map((shortcut, index) => {
    const id = 2 ** 52 + 1048576 + shortcut.charCodeAt(0);
    const enabled = index < 3;
    const command = { cmd: 'choose', panel: 'examine', row: id, action: enabled ? '.' : ' ' };
    return { shortcut, id, enabled, cells: [['Swap', 'Steal', 'Examine wounds', 'Use item'][index]], command };
  });
  const snapshot = { ...scenario, map: false, mode: 'panel', list: { id: 'examine', title: 'Lee', rows } };
  for (const role of ['player', 'watch']) {
    renderListModal(modal, el(), snapshot, role, 'en', handlers);
    const buttons = find(modal, 'list-scroll-wrap').children;
    assert.deepEqual(buttons.map(b => find(b, 'list-cursor').textContent), ['s', 'S', 'w', 'i']);
    for (const [i, button] of buttons.entries()) {
      const { shortcut, enabled, command } = rows[i];
      assert.equal(button.disabled, role === 'watch' || !enabled);
      if (button.disabled) {
        assert.equal(button.handlers.click, undefined);
        continue;
      }
      button.handlers.click();
      assert.deepEqual(sent.pop(), command);
      assert.deepEqual(translateDomKey({ key: shortcut }, snapshot, { keymap: 'bn' }).command, command);
    }
  }
});

/// Narrow and widen the same draft without sending keystrokes. Disabled
/// matches cannot displace an enabled choice after the original selection.
test('examine previews translated action names and submits only the final filter', async t => {
  const create = documentFor(t);
  const modal = create();
  const edits = [];
  const handlers = {
    keymap: 'bn', onBack: () => assert.fail('unexpected back'),
    onCommand: () => assert.fail('a preview has no command'),
    onEditSubmit: (previous, text) => edits.push([previous, text]),
  };
  const choices = ['Talk', 'Swap positions', 'Examine wounds', 'Steal'].map((label, id) => {
    const ko = ['대화', '자리 바꾸기', '부상 상태', '훔치기'][id];
    return { id, cells: [ko, 'shared location'], enabled: id !== 1, selected: id === 2,
      labels: [label, ko], shortcut: ['t', 's', 'w', 'S'][id], detail: 'shared hint' };
  });
  const list = {
    id: 'examine', title: 'Lee', rows: [], filter: 'missing', empty: 'Nothing found.',
    filter_choices: choices, edit: { editor: 'examine:1', label: '검색', limit: 64, text: 'missing' },
  };
  const show = role => renderListModal(modal, create(),
    { ...scenario, mode: 'panel', map: false, editing: true, list }, role, 'ko', handlers);
  show('player');
  await Promise.resolve();
  const input = find(modal, 'edit-input');
  const selected = () => find(find(modal, 'selected'), 'list-cursor').textContent;
  const search = text => {
    input.value = text;
    input.handlers.input();
    const rows = find(modal, 'list-scroll-wrap').children;
    assert(rows.every(row => row.disabled || row.className.includes('list-empty')));
    assert.equal(input, document.activeElement);
  };
  assert(find(modal, 'list-empty'));
  search('');
  assert.equal(selected(), 'w');
  search('shared');
  assert(find(modal, 'list-empty'));
  search('"talk"');
  assert(find(modal, 'list-empty'));
  search('"Talk"');
  assert.equal(selected(), 't');
  search('w');
  assert.equal(selected(), 'w');
  search('swap');
  assert.equal(selected(), 's');
  input.handlers.compositionstart();
  search('훔');
  show('player');
  assert.equal(find(modal, 'edit-input'), input);
  assert.equal(selected(), 'S');
  input.handlers.compositionend();
  assert.deepEqual(edits, []);
  find(modal, 'btn-accent').handlers.click();
  assert.deepEqual(edits, [['missing', '훔']]);
  show('watch');
  assert(!find(modal, 'examine-results'));
  assert(find(modal, 'edit-input').disabled);
});

/// The two NPC buttons show the same capital letters as the shortcuts.
/// A spectator sees the selection without access to either command.
test('NPC warning shows the selected answer and omits filter and vertical navigation', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const rows = ['Y', 'N'].map((shortcut, i) => {
    const id = 2 ** 52 + 257 + i * 256;
    return { id, shortcut, selected: i === 1, enabled: true, cells: [i ? '아니요' : '예'],
      command: { cmd: 'choose', panel: 'examine', row: id, action: '.' } };
  });
  const snapshot = { ...scenario, map: false, mode: 'panel', list: {
    id: 'examine', title: '계속하시겠습니까?', rows, npc_confirmation: true,
  } };
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack() {} };
  for (const role of ['player', 'watch']) {
    renderListModal(modal, el(), snapshot, role, 'ko', handlers);
    const dialog = find(modal, 'npc-confirmation');
    const buttons = find(dialog, 'list-scroll-wrap').children;
    assert.deepEqual(buttons.map(b => b.attributes['aria-current']), ['false', 'true']);
    assert.deepEqual(buttons.map(b => find(b, 'list-cursor').textContent), ['Y', 'N']);
    if (role === 'player') {
      assert.match(dialog.textContent, /← → 선택.*Enter 확인.*대문자 Y\/N/);
      for (const button of buttons) button.handlers.click();
      assert.deepEqual(sent, rows.map(row => row.command));
    } else {
      assert(buttons.every(b => b.disabled && !b.handlers.click));
      assert.equal(find(dialog, 'list-detail'), undefined);
    }
  }
  renderHelpModal(modal, true, 'en', 'bn', { snapshot, role: 'player', keybindings: true });
  const keys = new Map(bindings(modal));
  assert.equal(keys.get('← / →'), 'Select answer');
  assert.equal(keys.get('Enter'), 'Confirm selected answer');
  assert.equal(keys.get('Y'), '예');
  assert.equal(keys.get('N'), '아니요');
  assert(!keys.has('/') && !keys.has('↑ / ↓'));
});

/// The compact chat prompt counts Unicode characters. A full-width
/// Korean sentence survives a refresh and commits only after composition.
test('chat preserves composition and submits at most 128 printable characters once', async t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const handlers = {
    keymap: 'bn', onBack: () => sent.push('back'), onCommand: () => assert.fail('unexpected command'),
    onEditSubmit: (old, value) => sent.push([old, value]),
  };
  const edit = { text: '초안', label: '외칠 문장을 입력하세요', limit: 512, char_limit: 128 };
  const list = { id: 'chat', title: '무엇을 하시겠습니까?', edit,
    rows: [{ shortcut: 'b', selected: true, cells: ['문장 외치기'] }] };
  const state = { ...scenario, map: false, mode: 'panel', editing: true, list };
  const show = role => renderListModal(modal, el(), state, role, 'ko', handlers);
  show('player');
  await Promise.resolve();
  const prompt = find(modal, 'examine-dialog');
  assert.equal(find(prompt, 'modal-title').textContent, '문장 외치기');
  assert.equal(find(prompt, 'passage-box'), undefined);
  const input = find(prompt, 'edit-input');
  const submit = find(prompt, 'btn-accent');
  const counter = find(prompt, 'edit-count');
  const press = (key, extra = {}) =>
    input.handlers.keydown({ key, ...extra, preventDefault() {}, stopPropagation() {} });
  assert.equal(input, document.activeElement);
  assert.equal(input.value, '초안');
  assert.equal(input.attributes['aria-label'], edit.label);
  assert.equal(counter.textContent, '2/128');
  input.handlers.compositionstart();
  input.value = '대피ㅅ';
  show('player');
  assert.equal(find(modal, 'edit-input'), input);
  press('Enter');
  press('Escape', { isComposing: true });
  submit.handlers.click();
  input.handlers.compositionend();
  const sentence = '한'.repeat(127) + '😀';
  for (const text of [sentence + '글', '숨김\u202e글', '\u061c', '\u2068', '\u2028', '앞\t뒤']) {
    input.value = text;
    input.handlers.input();
    assert.equal(input.attributes['aria-invalid'], 'true', text);
    assert(submit.disabled);
    press('Enter');
    submit.handlers.click();
  }
  input.value = sentence;
  input.handlers.input();
  assert.equal(counter.textContent, '128/128');
  assert(!submit.disabled);
  press('Enter', { repeat: true });
  press('Enter', { keyCode: 229 });
  assert.deepEqual(sent, []);
  press('Enter');
  press('Enter');
  submit.handlers.click();
  assert.deepEqual(sent.splice(0), [['초안', sentence]]);
  list.rows = [{ shortcut: 'O', selected: true, cells: ['독백'] }];
  list.edit = { ...edit, text: '', label: '독백' };
  show('player');
  assert.equal(find(modal, 'modal-title').textContent, '독백');
  assert.match(find(modal, 'passage-box').textContent, /혼합.*경고/);
  assert.equal(find(modal, 'edit-input').value, '');
  show('watch');
  const observer = find(modal, 'edit-input');
  assert(observer.disabled);
  observer.handlers.keydown({ key: 'Enter' });
  find(modal, 'btn-accent').handlers.click();
  assert.deepEqual(sent, []);
});

/// What: an amount that the examine key asks for is a small prompt, and the
/// text above a machine keeps BN's colours. Why: the whole list of work stood
/// behind the prompt. How: draw both lists of the server.
test('a machine asks in a small prompt and shows the colours of BN', t => {
  const el = documentFor(t);
  const modal = el();
  const handlers = { keymap: 'bn', onCommand() {}, onBack() {} };
  const rows = [{ id: 4, selected: true, enabled: true, cells: ['diesel [5]'] }];
  const edit = { editor: 'work:4:amount-looked', label: 'Dispense how many units?', text: '1', limit: 20 };
  const show = list => renderListModal(modal, el(), {
    phase: 'active', overmap_mini: { kind: 'scenario' }, mode: 'panel', editing: Boolean(list.edit), list,
  }, 'player', 'en', handlers);
  show({ id: 'work', title: 'Nearby work', rows, actions: [], edit });
  const prompt = find(modal, 'examine-dialog');
  assert.equal(find(prompt, 'edit-label').textContent, edit.label);
  assert.equal(find(prompt, 'modal-title').textContent, 'diesel [5]');
  assert.equal(find(prompt, 'list-row'), undefined);
  show({ id: 'work', title: 'Nearby work', rows, actions: [], edit: { ...edit, editor: 'work:4:amount' } });
  assert.equal(find(modal, 'examine-dialog'), undefined);
  show({ id: 'examine', title: 'Autodoc', rows, actions: [],
    passage: { paragraphs: [' WARNING'], marked: ['<color_red> WARNING</color>'] } });
  assert.equal(find(find(modal, 'passage-box'), 'bn-fg-red').textContent, ' WARNING');
});

/// A tap addresses the printed row even if the current selection uses
/// another accelerator. A disabled curtain shortcut stays read only.
test('chat and examination show the same actions for touch and keyboard', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack() {} };
  for (const id of ['chat', 'examine']) {
    const rows = (id === 'chat' ? ['q', 'r', 'p'] : ['p', 't']).map((shortcut, i) => ({
      id: i + 1, shortcut, enabled: id === 'chat' || i > 0, selected: i === 1, cells: [shortcut],
      command: { cmd: 'choose', panel: id, row: i + 1, action: '.' },
    }));
    const state = { ...scenario, map: false, mode: 'panel', list: { id, title: id, rows } };
    for (const role of ['watch', 'player']) {
      renderListModal(modal, el(), state, role, 'ko', handlers);
      const buttons = find(modal, 'list-scroll-wrap').children;
      for (const [i, button] of buttons.entries()) {
        const row = rows[i];
        assert.equal(find(button, 'list-cursor').textContent, row.shortcut);
        if (!row.enabled || role === 'watch') {
          assert(button.disabled);
          assert.equal(button.handlers.click, undefined);
        } else {
          button.handlers.click();
          assert.deepEqual(sent.pop(), translateDomKey({ key: row.shortcut }, state, { keymap: 'bn' }).command);
        }
      }
    }
  }
});

// Aiming, looking and watching all zoom locally. The overmap zooms its
// own chart, and the extended description accepts only its tabs and exit.
test('zoom and Enter hints follow the current view in Korean and English', t => {
  const modal = documentFor(t)();
  for (const [lang, zoom, mapZoom, here, detail, back] of [
    ['ko', '확대 / 축소', '지도 확대 / 축소', '현재 칸', '칸 상세 정보', '둘러보기로 돌아가기'],
    ['en', 'Zoom in / out', 'Zoom map in / out', 'Current tile', 'Extended description', 'Back to look around'],
  ]) {
    const show = (state, role = 'player') => {
      renderHelpModal(modal, true, lang, 'bn', { snapshot: { ...scenario, ...state }, role, keybindings: true });
      return new Map(bindings(modal));
    };
    const aim = { mode: 'aim', aim: { blocked: true }, actions: [
      { key: 'a', label: 'aim', pick: { cmd: 'key', key: 'z' } },
      { key: 'o', label: 'ammo', pick: { cmd: 'key', key: 'o' } },
    ] };
    assert.equal(show(aim).get('z / Z'), zoom);
    assert(!show(aim).has('a'));
    assert.equal(show(aim).get('o'), 'ammo');
    assert.equal(show({}, 'watch').get('z / Z'), zoom);
    assert(!show({ map: false }, 'watch').has('z / Z'));
    const overmap = show({ map: false, mode: 'overmap' });
    assert.equal(overmap.get('z / Z'), mapZoom);
    assert.equal(overmap.get('Enter / m / Esc / q / Q / Space'), lang === 'ko' ? '지도 닫기' : 'Close map');
    const empty = show({ map: false, mode: 'overmap', map_notes: { search: { count: 0 } } });
    assert.equal(empty.get('/'), lang === 'ko' ? '다시 검색' : 'Search again');
    assert.equal(empty.get('Enter / Esc / q / Q / Space'), lang === 'ko' ? '지도로 돌아가기' : 'Back to map');
    const look = { mode: 'panel', list: { id: 'look' } };
    assert.equal(show(look).get('z / Z'), zoom);
    assert.equal(show(look).get('e'), detail);
    assert(!show(look, 'watch').has('Home'));
    const tabs = [...'cft'].map(shortcut => ({ shortcut, cells: [shortcut] }));
    const extended = show({ ...look, map: false, list: { id: 'look', rows: tabs } });
    assert.equal(extended.get('Enter / Esc'), back);
    for (const key of ['z / Z', 'e', 'T', 'V']) assert(!extended.has(key));
    for (const id of ['examine', 'pickup', 'jump', 'peek', 'smash']) {
      const state = { ...scenario, mode: 'panel', list: { id } };
      const keys = show(state);
      assert.equal(keys.get('Enter / 5 / .'), ['examine', 'pickup'].includes(id) ? here : undefined);
      assert.equal(keys.get('5 / .'), id === 'smash' ? here : undefined);
      for (const key of ['e', 'g', 'z / Z']) assert(!keys.has(key));
    }
  }
});

// The picker owns letters that normally perform gameplay actions. The
// source and extended-shortcut prompts replace all stack commands.
test('pickup help follows marking, source selection and two-letter input', t => {
  const modal = documentFor(t)();
  for (const [lang, pick, wield, wear, cargo, ground, filter, scroll] of [
    ['ko', '선택한 물품 줍기', '들기', '착용', '화물', '지면', '필터', '상세 정보 스크롤'],
    ['en', 'Pick up marked items', 'Wield', 'Wear', 'Cargo', 'Ground', 'Filter', 'Scroll item details'],
  ]) {
    const show = pickup => {
      const rows = ['e', 'g', 'z', 'Z', '`aa'].map(hotkey => ({ name: 'Item ' + hotkey, selection: { hotkey } }));
      const snapshot = { ...scenario, mode: 'nearby', map: false, inventory: { pickup, rows },
        navigation: [{ key: '.', label: 'legacy' }] };
      renderHelpModal(modal, true, lang, 'bn', { snapshot, keybindings: true });
      return new Map(bindings(modal));
    };
    const keys = show({});
    assert.equal(keys.get('Enter / .'), pick);
    assert.equal(keys.get('w'), wield);
    assert.equal(keys.get('W'), wear);
    assert.equal(keys.get('f F /'), filter);
    assert.equal(keys.get('PgUp / PgDn'), scroll);
    for (const key of ['e', 'g', 'z', 'Z', '`aa']) assert(keys.get(key).endsWith('Item ' + key));
    for (const key of [',', '← / h', '→ / l', 'Shift+Tab / Tab', 'Backspace', '0–9']) assert(keys.has(key));
    const search = find(modal, 'help-filter');
    search.value = '2';
    search.handlers.input();
    assert.deepEqual(bindings(modal).map(([key]) => key), ['0–9']);
    for (const chooseCargo of [true, false]) {
      const source = show({ cargo: chooseCargo });
      assert.equal(source.get('1 / a'), cargo);
      assert.equal(source.get('2 / b'), ground);
      assert(!source.has('w') && !source.has('0–9') && !source.has('z'));
    }
    for (const prefix of ['', 'a']) {
      const extended = show({ prefix });
      assert(extended.has('Esc / Enter / .'));
      assert(extended.has('Backspace'));
      assert(!extended.has('Enter / .') && !extended.has('W') && !extended.has(','));
    }
  }
});

// The same wait shortcut can mean different things on consecutive pages.
// Only the live panel's enabled choices can be offered for immediate use.
test('the wait key table changes with the current question and keeps Enter', t => {
  const modal = documentFor(t)();
  for (const [lang, select, clock, stamina, weather] of [
    ['ko', '선택', '잠시 기다리기', '지구력 회복', '날씨 변화'],
    ['en', 'Select', 'Wait a while', 'Recover stamina', 'Weather change'],
  ]) {
    const show = answers => {
      const rows = answers.map(([key, label, enabled = true], id) => ({ id, cells: [key, label], enabled }));
      const snapshot = { ...scenario, map: false, mode: 'panel', scrollable: true, list: { id: 'wait', rows } };
      renderHelpModal(modal, true, lang, 'bn', { snapshot, keybindings: true });
      return new Map(bindings(modal));
    };
    const choose = show([['w', clock], ['W', weather, false]]);
    assert.equal(choose.get('w'), clock);
    assert(!choose.has('W'));
    const times = show([['w', stamina], ['W', weather]]);
    assert.equal(times.get('w'), stamina);
    assert.equal(times.get('W'), weather);
    assert.equal(times.get('Enter'), select);
    for (const key of ['|', '#', '9', 'z / Z']) assert(!times.has(key));
  }
});

/// Render description tabs in BN order regardless of the initial subject,
/// then verify that only a player may send the server-supplied selections.
test('LOOK extended descriptions switch subjects and remain read-only for spectators', t => {
  const el = documentFor(t);
  const modal = el();
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: command => sent.push(command), onBack() {} };
  const rows = ['t', 'c', 'f'].map((shortcut, index) => ({
    shortcut, cells: [shortcut, 'title'], detail: 'text ' + shortcut, selected: index === 0,
    command: { cmd: 'choose', panel: 'look', row: index + 1, action: ' ' },
  }));
  const snapshot = { ...scenario, map: false, mode: 'panel', list: { id: 'look', rows } };
  renderListModal(modal, el(), snapshot, 'player', 'en', handlers);
  const [creature, furniture, terrain] = find(modal, 'modal-title-wrap').children;
  assert(terrain.disabled);
  assert.equal(find(modal, 'list-detail').textContent, 'text t');
  creature.handlers.click();
  furniture.handlers.click();
  assert.deepEqual(sent, [rows[1].command, rows[2].command]);
  renderListModal(modal, el(), snapshot, 'watch', 'en', handlers);
  for (const button of find(modal, 'modal-title-wrap').children.slice(0, 3)) {
    assert(button.disabled);
    assert.equal(button.handlers.click, undefined);
  }
});

// What: BN's marks in the help. Why: a player who moved an action to another
// key must read that key, and an unknown mark must not vanish silently.
// How: a page with colours, a changed key, a renamed action and plain `<`.
test('a help topic shows the keys of the player and the colours of the text', t => {
  documentFor(t);
  const nodes = markedText('Press <press_pickup> or <press_construction>. <color_light_green>^>v<</color> <token>',
    { overmap_mini: { kind: 'scenario' }, hud: {} }, { pickup: 'Q' }).children;
  assert.deepEqual(nodes.map(node => [node.className ?? '', node.textContent]), [
    ['', 'Press '], ['bn-fg-lblue', 'Q'], ['', ' or '], ['bn-fg-lblue', '*'], ['', '. '],
    ['bn-fg-lgreen', '^>v<'], ['', ' <token>'],
  ]);
  // A topic opens by its letter, also `j`; a letter without a topic does nothing.
  const list = { id: 'help', rows: [{ id: 10, cells: ['j', 'Radioactivity and mutation'] }] };
  const state = { ...scenario, map: false, mode: 'panel', list };
  assert.deepEqual(translateDomKey({ key: 'J' }, state, { keymap: 'bn' }).command,
    { cmd: 'choose', panel: 'help', row: 10, action: '.' });
  assert.equal(translateDomKey({ key: 'z' }, state, { keymap: 'bn' }), null);
});

// What: q opens the last topic of the help and closes the page of a topic.
// Why: BN looks for a topic before it reads q as quit, and the list names q.
// How: the key in the list, held down, and on the page that has no rows.
test('q opens its help topic and still closes the text of a topic', () => {
  const state = rows => ({ ...scenario, map: false, mode: 'panel', list: { id: 'help', rows } });
  const list = state([{ id: 17, cells: ['q', 'Survival tips'] }]);
  for (const key of ['q', 'Q']) {
    assert.deepEqual(translateDomKey({ key }, list, { keymap: 'bn' }).command,
      { cmd: 'choose', panel: 'help', row: 17, action: '.' });
  }
  assert.equal(translateDomKey({ key: 'q', repeat: true }, list, { keymap: 'bn' }), null);
  assert.equal(translateDomKey({ key: 'q' }, state([]), { keymap: 'bn' }).command.key, 'esc');
});

// What: BN's capital letters answer the sleep question, and so do small ones.
// Why: `s` moves a cursor and `n` walks elsewhere, but here they are answers.
// How: the three rows of the question, and a letter that has none.
test('the sleep question takes its letters in both cases', () => {
  const rows = [['Y', 10], ['S', 12], ['N', 11]].map(([key, id]) => ({ id, enabled: true, cells: [key, ''] }));
  const state = { ...scenario, map: false, mode: 'panel', list: { id: 'sleep', rows } };
  for (const [key, row] of [['Y', 10], ['s', 12], ['S', 12], ['n', 11]]) {
    assert.deepEqual(translateDomKey({ key }, state, { keymap: 'bn' }).command,
      { cmd: 'choose', panel: 'sleep', row, action: '.' });
  }
  assert.equal(translateDomKey({ key: 'w' }, state, { keymap: 'bn' }), null);
});

/// The sleep retry menu should name both ways to confirm and let a player
/// tap any displayed answer without changing the highlighted row first.
test('sleep retry shows its confirmation keys and sends the tapped answer', t => {
  const el = documentFor(t);
  const sent = [];
  const handlers = { keymap: 'bn', onCommand: cmd => sent.push(cmd), onBack() {} };
  const id = 'sleep-question';
  const rows = ['Get up', 'Keep trying', 'Do not ask again'].map((label, i) => ({
    id: i + 1, selected: i === 1, enabled: true, cells: [label],
    command: { cmd: 'choose', panel: id, row: i + 1, action: '.' },
  }));
  const actions = [{ key: '.', label: 'Choose', pick: rows[1].command }];
  const state = { ...scenario, map: false, mode: 'panel', list: { id, title: 'Keep trying?', rows, actions } };
  const modal = el();
  renderListModal(modal, el(), state, 'player', 'en', handlers);
  const confirm = find(find(modal, 'scenario-controls'), 'legend-btn');
  assert.equal(confirm.textContent, '[Enter / .] Choose');
  confirm.handlers.click();
  for (const button of find(modal, 'list-scroll-wrap').children) button.handlers.click();
  assert.deepEqual(sent, [rows[1].command, ...rows.map(row => row.command)]);
  for (const [key, input] of [['Enter', 'enter'], ['.', { char: '.' }]]) {
    assert.deepEqual(translateDomKey({ key }, state, { keymap: 'bn' }).command, { cmd: 'press', key: input });
  }
});

/// Esc gets up only at the retry question. Check the footer and F1 in
/// both languages, including an active search and the first sleep prompt.
test('sleep retry names Get up on Escape in the footer and help', t => {
  const el = documentFor(t);
  for (const [lang, getUp] of [['en', 'Get up'], ['ko', '일어나기']]) {
    const labels = (id, editing = false, escape) => {
      const list = { id, title: 'Sleep', rows: [], actions: [], escape };
      if (editing) list.edit = { editor: 'sleep-question/filter', text: '', label: 'Filter', limit: 80 };
      const snapshot = { ...scenario, mode: 'panel', map: false, editing, list };
      const modal = el();
      let picks = 0;
      renderListModal(modal, el(), snapshot, 'player', lang, { keymap: 'bn', onBack() { picks++; } });
      assert.equal(list.escape, escape);
      const action = find(modal, 'modal-footer').children.at(-1);
      action.handlers.click();
      assert.equal(picks, 1);
      const help = el();
      renderHelpModal(help, true, lang, 'bn', { snapshot, role: 'player' });
      return [action.textContent, new Map(bindings(help)).get('Esc')];
    };
    const ordinary = labels('sleep');
    assert.notEqual(ordinary[0], '[Esc] ' + getUp);
    assert.deepEqual(labels('sleep-question', true), ordinary);
    assert.deepEqual(labels('sleep-question'), ['[Esc] ' + getUp, getUp]);
    const cancel = lang === 'ko' ? '취소' : 'Cancel';
    assert.deepEqual(labels('sleep', false, cancel), ['[Esc] ' + cancel, cancel]);
  }
});
