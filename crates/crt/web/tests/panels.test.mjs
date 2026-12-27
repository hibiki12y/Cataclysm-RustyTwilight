import assert from 'node:assert/strict';
import test from 'node:test';
import { buildPauseMenuItems, renderActionMenuModal, renderHelpModal, renderScreenModal, renderSidebar, renderUtilityBar } from '../panels.js';

function withDocument(t) {
  const element = () => ({
    children: [], textContent: '', attributes: {},
    get childElementCount() { return this.children.length; },
    appendChild(child) { this.children.push(child); },
    setAttribute(key, value) { this.attributes[key] = value; },
    addEventListener() {},
    querySelector() { return null; },
  });
  const previous = globalThis.document;
  globalThis.document = { createElement: element, createDocumentFragment: element };
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const text = node => [node.textContent, ...node.children.map(text)].join(' ');
  return { element, text };
}

test('switching language updates toolbar names, tooltips and both states of safe mode', (t) => {
  const { element, text } = withDocument(t);
  const els = Object.fromEntries([
    'viewportPane', 'bnSidebar', 'hintHelp', 'hintLayout', 'hintMenu', 'logTitle',
    'utilityToggle', 'utilityStrip', 'zoomIn', 'zoomOut', 'btnStripHelp', 'btnStripMenu',
    'cameraToggle', 'cameraCenter', 'volumeControl', 'volumeSlider',
  ].map(key => [key, element()]));
  for (const [language, zoom, help, sidebar, volume, on, off] of [
    ['ko', '확대', '도움말 (?)', '상태 사이드바', '효과음 음량', '켬', '끔'],
    ['en', 'Zoom in', 'Help (?)', 'Status sidebar', 'Sound volume', 'On', 'Off'],
    ['ko_KR', '확대', '도움말 (?)', '상태 사이드바', '효과음 음량', '켬', '끔'],
  ]) {
    const state = { role: 'player', prefs: { language, show_utility_bar: true } };
    renderUtilityBar(els, state);
    assert.equal(els.hintHelp.title, help);
    assert.equal(els.btnStripHelp.attributes['aria-label'], help);
    assert.equal(els.zoomIn.title, zoom);
    assert.equal(els.zoomIn.attributes['aria-label'], zoom);
    assert.equal(els.bnSidebar.attributes['aria-label'], sidebar);
    assert.equal(els.volumeSlider.attributes['aria-label'], volume);
    assert.equal(els.volumeControl.title, volume);
    for (const enabled of [false, true]) {
      els.bnStats = element();
      state.snapshot = { hud: { stats: {}, safe_mode: { enabled } } };
      renderSidebar(els, state);
      assert.equal(text(els.bnStats.children.at(-1).children.at(-1)), enabled ? on : off);
    }
  }
});

test('a role change clears the exact world seed but keeps the survivor visible', () => {
  const els = { survivorRow: {}, btnCharacter: {}, btnActions: {}, hudSeed: {} };
  const seed = '18446744073709551615';
  const snapshot = { mode: 'move', hud: { seed, survivor: '서윤 · 소방관' } };
  for (const [language, label] of [['ko', '시드'], ['en', 'SEED']]) {
    const state = { snapshot, prefs: { language }, role: 'player' };
    renderUtilityBar(els, state);
    assert.equal(els.hudSeed.textContent, label + ' ' + seed);
    assert.equal(els.btnCharacter.disabled, false);
    assert.equal(els.btnActions.hidden, false);
    renderUtilityBar(els, { ...state, role: 'watch' });
    assert.equal(els.hudSeed.textContent, '');
    assert.equal(els.survivorRow.hidden, false);
    assert(els.btnCharacter.textContent.includes(snapshot.hud.survivor));
    assert.equal(els.btnCharacter.disabled, true);
    assert.equal(els.btnActions.hidden, true);
  }
});

test('the overmap only suggests exit travel to players on the surface after closing the map', (t) => {
  const { element, text } = withDocument(t);
  const show = (lang, role, z) => {
    const screen = element();
    const snapshot = { mode: 'overmap', hud: { survivor: 'Robin', place: { z }, env: { weather: 'Rain' } }, screen: {} };
    renderScreenModal(screen, snapshot, role, lang, {});
    return text(screen);
  };
  for (const [lang, close, guide, walk] of [
    ['ko', 'M / Esc  지도 닫기', 'G  출구 선택', '>  선택한 출구로 이동'],
    ['en', 'M / Esc  Close map', 'G  Cycle exits', '>  Walk to selected exit'],
  ]) {
    const surface = show(lang, 'player', 0);
    assert(surface.includes(close) && surface.includes(guide) && surface.includes(walk));
    assert(surface.includes('Rain'));
    assert.doesNotMatch(surface, /방향키|Arrows|Enter/);
    const below = show(lang, 'player', -1);
    assert(below.includes(close) && !below.includes(guide));
    assert(!below.includes('Rain') && below.includes(lang === 'ko' ? '지하' : 'Underground'));
    assert(!show(lang, 'watch', 0).includes(guide));
  }
});

test('a generated overmap shows signed coordinates and no legacy exit controls', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, label, close] of [
    ['ko', '숲', 'm / Esc  지도 닫기'],
    ['en', 'forest', 'm / Esc  Close map'],
  ]) {
    const screen = element();
    const snapshot = {
      mode: 'overmap', screen: {}, overmap_mini: { kind: 'scenario' },
      hud: { survivor: 'Robin', place: { label, zone: 'valley', x: -31, y: 2, z: 0 } },
    };
    renderScreenModal(screen, snapshot, 'player', lang, {});
    const content = text(screen);
    assert(content.includes(label) && content.includes('X:-31 Y:2 Z:0') && content.includes(close));
    assert.doesNotMatch(content, /valley|출구|exit|M \/ Esc/);
  }
});

test('the minimap uses terrain colors without hiding the player, objectives or fog', (t) => {
  const { element } = withDocument(t);
  const bnOvermap = element();
  const tiles = [
    { glyph: '─', label: 'bridge', fg: 15 },
    { glyph: 'H', label: 'house', fg: 0, bg: 9 },
    { glyph: '@', here: true, fg: 221 },
    { glyph: '*', target: true, fg: 209 },
    { mapped: false, fg: 15 },
    { glyph: 'X', fg: -1, bg: '9 om-target', tone: 'plain' },
  ];
  const snapshot = { hud: {}, overmap_mini: { kind: 'scenario', width: 5, tiles } };
  renderSidebar({ bnOvermap }, { snapshot, prefs: { language: 'en' } });
  const [bridge, house, player, target, unseen, invalid] = bnOvermap.children;
  assert.equal(bridge.className, 'om-cell xt-fg-15');
  assert.equal(bridge.textContent, '─');
  assert.equal(house.className, 'om-cell xt-fg-0 xt-bg-9');
  assert.equal(house.title, 'house');
  assert.equal(player.className, 'om-cell om-here');
  assert.equal(target.className, 'om-cell om-target');
  assert.equal(unseen.className, 'om-cell om-unmapped');
  assert.equal(unseen.textContent, '#');
  assert.doesNotMatch(invalid.className, /xt-|om-target/);
});

test('the web overmap separates the colored terrain key and shows the close hint once', (t) => {
  const { element, text } = withDocument(t);
  const modal = element();
  const screen = {
    title: [{ text: 'OVERMAP' }],
    body: [
      { line: [{ text: 'F@F', fg: 2 }, { text: '   ' }, { text: 'F', fg: 2 }, { text: ' forest' }] },
      { line: [{ text: '─┴─', fg: 8 }] },
      { line: [{ text: 'm / Esc  Close map   M missions' }] },
    ],
  };
  renderScreenModal(modal, { mode: 'overmap', screen, overmap_mini: { kind: 'scenario' } }, 'player', 'en', {});
  const [grid, legend] = modal.children[1].children;
  assert.equal(grid.children.length, 2);
  assert(text(grid).includes('─┴─') && !text(grid).includes('forest'));
  assert(text(legend).includes('forest'));
  assert.equal(text(modal).match(/m \/ Esc/g)?.length, 1);
});

test('new survivors can distinguish m for the map from M for missions in the menu and help', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, missions] of [['ko', '임무와 이웃'], ['en', 'Missions & community']]) {
    const help = element();
    renderHelpModal(help, true, lang, 'bn', { scenario: true });
    assert(text(help).includes(missions));
    assert(text(help).includes('> / <'));
    const legacy = element();
    renderHelpModal(legacy, true, lang, 'bn', {});
    assert(!text(legacy).includes(missions));
    const menu = element();
    const actions = [{ key: 'm', label: 'Map' }, { key: 'M', label: missions }];
    renderActionMenuModal(menu, true, { actions, overmap_mini: { kind: 'scenario' } }, 'player', lang, 0, {});
    assert(text(menu).includes('m Map'));
    assert(text(menu).includes('M ' + missions));
  }
});

test('scenario help explains the follow-up keys for reading, powers and smashing', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, hints] of [
    ['ko', ['C 주변 생존자와 대화', 'p / [ 능력 (B 바이오닉, V 변이)', 'R 소지품에서 책을 고른 뒤 B로 읽기',
      's 강타 (방향을 고른 뒤 Enter)']],
    ['en', ['C Talk to a nearby survivor', 'p / [ Powers (B bionics, V mutations)', 'R Select a book in inventory, then B to read',
      's Smash (choose a direction, then Enter)']],
  ]) {
    for (const [mode, scenario] of [['bn', true], ['bn', false], ['crt', true]]) {
      const help = element();
      renderHelpModal(help, true, lang, mode, { scenario });
      const content = text(help);
      for (const hint of hints) assert.equal(content.includes(hint), mode === 'bn' && scenario, hint);
      assert.equal(content.includes('* / s'), mode === 'bn' && !scenario);
      if (mode === 'bn' && scenario) assert(content.includes(lang === 'ko' ? '* 건설' : '* Construction'));
    }
  }
});

test('the character sheet lists momentary effects, profession benefits and wounds even at full HP', (t) => {
  const { element, text } = withDocument(t);
  const show = (lang, limbs, extra = {}) => {
    const screen = element();
    const snapshot = { mode: 'character', hud: { limbs }, character_sheet: { traits: ['Runner'], ...extra } };
    renderScreenModal(screen, snapshot, 'player', lang, {});
    return text(screen);
  };
  for (const [lang, infected, injured, empty] of [
    ['ko', '감염', '부상', '특이 사항 없음'],
    ['en', 'Infected', 'Injured', 'None'],
  ]) {
    const arm = { id: 'arm_l', label: 'L', hp: 80, max_hp: 80 };
    assert(show(lang, [arm]).includes(empty));
    const wound = show(lang, [{ ...arm, infected: true }]);
    assert(wound.includes('L 80/80 · ' + infected) && !wound.includes(empty));
    const sheet = show(lang, [{ ...arm, hp: 38 }], {
      perks: ['Dungeon Master'], effects: [{ name: 'Lucidity', intensity: 1, duration: '72h' }],
    });
    for (const item of ['L 38/80 · ' + injured, 'Dungeon Master', 'Lucidity [1] · 72h']) {
      assert(sheet.includes(item), sheet);
    }
  }
});

test('a named survivor’s death stays visible above a scrolling sidebar', () => {
  for (const [language, cause, dead] of [
    ['ko', '탈수로 사망했습니다. R 재시작', '사망'],
    ['en', 'Died of dehydration. R to restart.', 'Dead'],
  ]) {
    const snapshot = {
      map: true,
      hud: { survivor: 'Alex', finished: true, health: { value: 0 } },
      screen: { objective: [{ text: ' ' }, { text: cause }, { text: '     ' }, { text: dead }] },
    };
    const els = { viewportFooter: {}, noticeText: {} };
    const state = { role: 'player', prefs: { language }, snapshot };
    renderUtilityBar(els, state);
    assert.equal(els.viewportFooter.hidden, false);
    assert.equal(els.noticeText.textContent, cause);
    const save = () => buildPauseMenuItems(state, {}).find(item => item.key === 's');
    assert.equal(save().disabled, true);
    snapshot.hud.health.value = 100;
    assert.equal(save().disabled, false);
    renderUtilityBar(els, state);
    assert.equal(els.viewportFooter.hidden, true);
  }
});

test('Load can open another occupied slot when the active one is empty', () => {
  const slots = { active: 0, used: [false, true, false, false] };
  const state = { role: 'player', snapshot: { status: { slots } } };
  const load = () => buildPauseMenuItems(state, {}).find(item => item.key === 'l');
  assert.equal(load().disabled, false);
  slots.used[1] = false;
  assert.equal(load().disabled, true);
});
