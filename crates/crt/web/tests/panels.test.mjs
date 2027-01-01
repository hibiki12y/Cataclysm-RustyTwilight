import assert from 'node:assert/strict';
import test from 'node:test';
import { translateDomKey } from '../protocol.js';
import { buildActionMenuItems, buildPauseMenuItems, moveCharacterFocus, renderActionMenuModal, renderHelpModal, renderListModal, renderMenuModal, renderScreenModal, renderSidebar, renderUtilityBar } from '../panels.js';

function withDocument(t) {
  const element = () => ({
    children: [], textContent: '', attributes: {}, dataset: {},
    get childElementCount() { return this.children.length; },
    get childNodes() { return this.children; },
    appendChild(child) { this.children.push(child); },
    setAttribute(key, value) { this.attributes[key] = value; },
    addEventListener(event, handler) {
      if (event === 'click') this.click = handler;
    },
    scrollIntoView(options) { this.scrolled = options; },
    querySelector(selector) {
      if (!['.action-menu-row.selected', '.bn-pause-row.selected'].includes(selector)) return null;
      return this.children.find(row => row.className?.startsWith(selector.slice(1).replace('.', ' ')));
    },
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

test('only the sound panel reports noise or deafness, and its switch hides both', t => {
  const { element, text } = withDocument(t);
  for (const [language, label, deafLabel] of [['en', 'Sound:', 'Deaf!'], ['ko', '소리:', '귀먹음!']]) {
    for (const sidebar_style of ['labels', 'classic', 'compact', 'narrow']) {
      for (const deaf of [false, true]) {
        for (const hidden of [false, true]) {
          const els = { bnChar: element(), bnSound: element() };
          const prefs = { language, sidebar_style, hidden_panels: { [sidebar_style]: hidden ? ['sound'] : [] } };
          renderSidebar(els, { snapshot: { hud: { sound: 3, deaf } }, prefs });
          assert.equal(text(els.bnChar).includes(label), false);
          assert.equal(els.bnSound.hidden, hidden);
          assert.equal(els.bnSound.children.length, 1);
          const [name, value] = els.bnSound.children[0].children;
          assert.equal(name.textContent, label);
          assert.equal(value.textContent, deaf ? deafLabel : '3');
          assert.ok(value.className.includes(deaf ? 'bn-fg-red' : 'bn-fg-yellow'));
        }
      }
    }
  }
});

test('the scenario compass uses the same directional sectors as nearby creatures', (t) => {
  const { element } = withDocument(t);
  const headings = kind => {
    const bnCompass = element();
    const nearby = [[-8, 3], [-8, 4], [1, -6], [4, -6], [7, 1], [0, 0]]
      .map(([dx, dy], i) => ({ dx, dy, glyph: 'abcdef'[i], name: `zombie ${i}` }));
    renderSidebar({ bnCompass }, { snapshot: { hud: {}, overmap_mini: { kind }, nearby }, prefs: { language: 'en' } });
    const [rose, names] = bnCompass.children;
    assert.equal(names.children.length, 6);
    return rose.children.map(cell => cell.children.map(node => node.textContent).join(''));
  };
  // game::mon_info uses the same sectors in every kind of game.
  for (const kind of ['scenario', 'campaign']) {
    assert.deepEqual(headings(kind), ['North:c', 'NE:d', 'East:e', 'SE:', 'South:', 'SW:b', 'West:a', 'NW:']);
  }
});

test('aim banner shows max range and omits recoil for throws (#389)', (t) => {
  const { element, text } = withDocument(t);
  const cursorBanner = element();
  const snapshot = {
    map: {},
    aim: { weapon: 'dynamite (lit)', fire_mode: 'Throw', distance: 8, max_range: 12, blocked: false, hint: 'path' },
  };
  renderListModal(element(), cursorBanner, snapshot, 'player', 'en', {});
  const en = text(cursorBanner);
  assert.match(en, /Dist 8\/12/);
  assert.doesNotMatch(en, /Recoil/);

  renderListModal(element(), cursorBanner, snapshot, 'player', 'ko', {});
  const ko = text(cursorBanner);
  assert.match(ko, /거리 8\/12/);
  assert.doesNotMatch(ko, /반동/);
});

test('mech sidebar alert strips redundant place, coordinates, Z, and safe mode (#390)', (t) => {
  const { element, text } = withDocument(t);
  const bnAlerts = element();
  renderSidebar({ bnAlerts }, {
    prefs: { language: 'ko' },
    snapshot: {
      hud: { place: { label: '광산' }, status_words: ['안전'] },
      screen: { objective: [{ text: '광산 (-16,-93) Z-3 안전 로봇 전력 11887' }] },
    },
  });
  assert.equal(text(bnAlerts).trim(), '로봇 전력 11887');

  const enAlerts = element();
  renderSidebar({ bnAlerts: enAlerts }, {
    prefs: { language: 'en' },
    snapshot: {
      hud: { place: { label: 'Mine' }, status_words: ['SAFE'] },
      screen: { objective: [{ text: 'Mine (-16,-93) Z-3 SAFE Mech power 11887' }] },
    },
  });
  assert.equal(text(enAlerts).trim(), 'Mech power 11887');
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
    ['ko', '숲', 'Enter / m / Esc / q / Q / Space  지도 닫기'],
    ['en', 'forest', 'Enter / m / Esc / q / Q / Space  Close map'],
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
    const classic = element();
    renderScreenModal(classic, snapshot, 'player', lang, { keymap: 'crt' });
    assert.match(text(classic), /m \/ Esc  /);
    assert.doesNotMatch(text(classic), /Enter|Space/);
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
  assert.equal(unseen.textContent, ' ');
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
  const navigation = [{ key: 'M', label: 'Missions', pick: { cmd: 'key', key: 'M' } }];
  renderScreenModal(modal, { mode: 'overmap', screen, navigation, overmap_mini: { kind: 'scenario' } }, 'player', 'en', {});
  const [viewport, legend] = modal.children[1].children;
  const [grid] = viewport.children;
  assert.equal(viewport.className, 'om-viewport');
  assert.equal(grid.children.length, 2);
  assert(text(grid).includes('─┴─') && !text(grid).includes('forest'));
  assert(text(legend).includes('forest'));
  assert.equal(text(modal).match(/m \/ Esc/g)?.length, 1);
  assert.match(text(modal.children.at(-1)), /\[M\]\s+Missions/);
});

test('the map, mission journal and survivor conversation have separate shortcuts', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, missions, talk] of [
    ['ko', '임무', '주변 생존자와 대화'],
    ['en', 'Missions', 'Talk to a nearby survivor'],
  ]) {
    for (const [mode, chatKey] of [['bn', 'C'], ['crt', '"']]) {
      const help = element();
      renderHelpModal(help, true, lang, mode, { scenario: true });
      const hints = help.children[0].children[1].children.map(row => text(row).trim());
      assert(hints.includes('M ' + missions));
      const chat = lang === 'ko' ? '대화, 외치기, 동료 지시' : 'Chat, yell or give orders';
      assert(hints.includes(chatKey + ' ' + (mode === 'bn' ? chat : talk)));
      if (mode === 'bn') assert(text(help).includes('> / <'));
    }
    const legacy = element();
    renderHelpModal(legacy, true, lang, 'bn', {});
    assert(!text(legacy).includes(missions) && !text(legacy).includes(talk));
    const menu = element();
    const actions = [{ key: 'm', label: 'Map' }, { key: 'M', label: missions }, { key: 'C', label: talk }];
    renderActionMenuModal(menu, true, { actions, overmap_mini: { kind: 'scenario' } }, 'player', lang, 0, {});
    assert(text(menu).includes('m Map'));
    assert(text(menu).includes('M ' + missions));
    assert(text(menu).includes('C ' + talk));
  }
});

test('the mission journal and conversations keep their own titles in the shared community mode', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, missions, survivors] of [['ko', '임무', '생존자'], ['en', 'MISSIONS', 'SURVIVORS']]) {
    for (const heading of [missions, survivors]) {
      const modal = element();
      const screen = {
        title: [{ text: ' CATACLYSM  RUSTY TWILIGHT' }],
        body: [
          { line: [{ text: '  ' + heading, fg: 209 }] },
          { line: [{ text: '  > 1 ...' }], selected: true, pick: { cmd: 'scroll', rows: 0 } },
        ],
      };
      const navigation = ['[', ']', 'k', 'j'].map(key => ({ key, label: '', pick: { cmd: 'key', key } }));
      renderScreenModal(modal, { mode: 'community', screen, navigation }, 'player', lang, {});
      assert.equal(text(modal.children[0]).trim(), heading);
      const keys = modal.children.at(-1).children.map(btn => text(btn.children[0]));
      assert.deepEqual(keys, ["'['", "']'", '[K]', '[J]', '[Esc]']);
    }
  }
});

test('scenario help describes direct BN selectors instead of legacy inventory actions', (t) => {
  const { element, text } = withDocument(t);
  for (const [lang, hints] of [
    ['ko', ['C 대화, 외치기, 동료 지시', 'p / [ 바이오닉 / 변이', 'R 읽을 책 선택', 's 강타']],
    ['en', ['C Chat, yell or give orders', 'p / [ Bionics / mutations', 'R Choose a book to read', 's Smash']],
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

// Selection is server-owned on the skill page. A touch or Enter while
// the page or cursor is changing must never act on the old row.
test('character tabs preserve the server cursor, training choice and explicit skill offer', t => {
  const { element, text } = withDocument(t);
  const modal = element();
  const commands = [];
  const offers = [];
  const handlers = {
    onCommand: command => commands.push(command),
    onSkillOffer: sheet => offers.push(sheet.skill_prompt.question),
  };
  const frame = (offset, extra = {}) => ({
    mode: 'character', overmap_mini: { kind: 'scenario' }, hud: {},
    character_sheet: {
      page: offset == null ? 0 : 1, offset: offset ?? 0, can_train: true,
      skills: ['Archery', 'Cooking'].map(name => ({ name, training: true, level: 0, practice: 0, required: 100 })),
      ...extra,
    },
  });
  const render = (snapshot, role = 'player') => {
    modal.children = [];
    renderScreenModal(modal, snapshot, role, 'en', handlers);
    // The speed and the strip of notes cannot have the focus.
    const order = ['stats', 'encumbrance', 'skills', 'traits', 'bionics', 'effects'];
    const all = modal.children[0].children[1].children;
    return order.map(name => all.find(box => box.attributes['data-box'] === name)).filter(Boolean);
  };
  const move = action => moveCharacterFocus(modal, 'sheet_' + action);
  const start = frame();
  let boxes = render(start);
  assert.equal(boxes.length, 6);
  const focused = i => assert.equal(boxes[i].children[0].attributes['aria-pressed'], 'true');
  focused(0);
  move('next');
  focused(1);
  // One click requests the page, then the actual clicked row.
  boxes[2].children[1].children[1].click();
  assert.deepEqual(commands.splice(0), [{ cmd: 'key', key: ']' }]);
  render(start);
  boxes = render(frame(0));
  focused(2);
  move('confirm');
  assert.deepEqual(commands.splice(0), [{ cmd: 'scroll', rows: 1 }]);
  boxes = render(frame(1));
  assert.equal(boxes[2].children[1].children[1].attributes['aria-current'], 'true');
  assert.match(text(modal), /Pause training/);
  move('confirm');
  move('confirm');
  assert.deepEqual(commands.splice(0), [{ cmd: 'key', key: 't' }]);
  const offer = frame(1, { skill_prompt: { lines: ['XP 50'], question: 'Spend 25 XP on Cooking?' } });
  render(offer);
  assert.match(text(modal), /Spend 25 XP on Cooking/);
  move('confirm');
  assert.deepEqual(offers.splice(0), ['Spend 25 XP on Cooking?']);
  move('home');
  render(offer);
  move('confirm');
  assert.deepEqual(commands.splice(0), [{ cmd: 'scroll', rows: -1 }]);
  for (const snapshot of [frame(1, { can_train: false }), frame(1, { skill_prompt: { lines: ['Locked'] } })]) {
    render(snapshot);
    move('confirm');
    assert.doesNotMatch(text(modal), /\[Enter\]/);
  }
  render(offer, 'watch');
  move('next');
  move('confirm');
  assert.doesNotMatch(text(modal), /25 XP|Pause training|Spend XP/);
  assert.deepEqual(offers, []);
  assert.deepEqual(commands, []);
});

// The same localized labels can come from a mod. Only the server's rating
// and palette entries should change the row, with older snapshots still legible.
test('character sheet pairs combat ratings with levels and keeps trait colors in order', t => {
  const { element } = withDocument(t);
  for (const [lang, dodge, unarmed] of [['en', 'Dodging', 'Unarmed Combat'], ['ko', '회피', '비무장전투']]) {
    for (const scenario of [true, false]) {
      const modal = element();
      renderScreenModal(modal, {
        mode: 'character', overmap_mini: { kind: scenario ? 'scenario' : 'campaign' }, hud: {},
        character_sheet: {
          traits: ['Deft', 'Asthmatic', 'Skater', 'Older row'], trait_colors: [10, 9, 15],
          skills: [
            { name: dodge, rating: '5.8', level: 3, practice: 7, required: 100 },
            { name: unarmed, rating: '0', level: 0, practice: 0, required: 100 },
            { name: dodge, level: 1, practice: 0, required: 100 },
          ],
        },
      }, 'player', lang, {});
      const boxes = modal.children[0].children[1].children;
      const rows = name => boxes.find(box => box.attributes['data-box'] === name).children[1].children;
      assert.deepEqual(rows('skills').map(row => row.children[1].textContent), scenario
        ? ['5.8/3 ( 7%)', '0/0 ( 0%)', '1 ( 0%)']
        : ['5.8/3 (7/100)', '0/0 (0/100)', '1 (0/100)']);
      assert.deepEqual(rows('traits').map(row => row.className), ['xt-fg-10', 'xt-fg-9', 'xt-fg-15', 'bn-fg-white']);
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
    ['ko', '감염됨', '부상', '없음'],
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

// What: BN's `X+Y` in the encumbrance rows. Why: the Y shows which part two
// garments of one layer hinder. How: a new row, and one of an older game.
test('the character sheet separates the penalty of the layers', (t) => {
  const { element, text } = withDocument(t);
  const screen = element();
  renderScreenModal(screen, { mode: 'character', hud: { limbs: [] }, character_sheet: { traits: [], encumbrance: [
    { label: 'Torso', encumb: 12, layers: 4 }, { label: 'Head', encumb: 7 },
  ] } }, 'player', 'en', {});
  assert.match(text(screen), /Torso\s*8\+4\s*Head\s*7/);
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

function actionSnapshot() {
  const panels = ['look', 'zones', 'transfer', 'armor-layers', 'butchery', 'use-item', 'diary',
    'safe_mode', 'pickup-rules', 'scoreboard', 'achievements', 'statistics', 'scores', 'reload-item', 'unload-item'];
  return {
    map: true, mode: 'move', overmap_mini: { kind: 'scenario' }, hud: { finished: false },
    actions: [
      { key: 'm', label: 'Overmap', pick: { cmd: 'open', key: 'm' } },
      { key: 'M', label: 'Missions', pick: { cmd: 'open', key: 'M' } },
      { key: 'C', label: 'Chat', pick: { cmd: 'panel', id: 'chat' } },
      { key: 'r', label: 'Restart', pick: { cmd: 'restart' } },
      ...panels.map(id => ({ label: id, pick: { cmd: 'panel', id } })),
    ],
  };
}

/// Short displays can clip the last row of either menu. Render each end
/// of the list and verify that only the selected row requests scrolling.
test('pause and action menus keep their selected row in view after wrapping', t => {
  const { element } = withDocument(t);
  const snapshot = actionSnapshot();
  for (const language of ['ko', 'en']) {
    const state = { open: true, role: 'player', snapshot, prefs: { language, keymap: 'bn' } };
    const check = (count, render) => {
      for (const index of [count - 1, 0]) {
        const modal = element();
        render(modal, index);
        const rows = modal.children[0].children[1].children;
        assert.equal(rows.length, count);
        assert.equal(rows[index].attributes['aria-current'], 'true');
        assert.deepEqual(rows[index].scrolled, { block: 'nearest' });
        assert.equal(rows.filter(row => row.scrolled).length, 1);
      }
    };
    check(buildPauseMenuItems(state, {}).length, (modal, menuIndex) =>
      renderMenuModal(modal, { ...state, menuIndex }));
    check(buildActionMenuItems(snapshot, language).length, (modal, index) =>
      renderActionMenuModal(modal, true, snapshot, 'player', language, index, { keymap: 'bn' }));
  }
});

test('the seven BN action groups keep their order, case and direct keyboard commands', () => {
  const snapshot = actionSnapshot();
  const categories = ['look', 'interact', 'inventory', 'combat', 'craft', 'info', 'misc'];
  for (const lang of ['en', 'ko']) {
    const menu = category => buildActionMenuItems(snapshot, lang, category);
    const groups = menu().filter(row => row.category);
    assert.deepEqual(groups.map(row => row.category), categories);
    assert.deepEqual(groups.map(row => row.key), ['1', '2', '3', '4', '5', '6', '7']);
    assert.equal(menu().find(row => row.key === 'S').local, 'confirm_save_quit');
    assert.equal(menu().find(row => row.key === '0').local, 'open_help');
    for (const group of categories) {
      const rows = menu(group);
      const keys = rows.map(row => row.key).filter(Boolean);
      assert.equal(new Set(keys).size, keys.length, group);
      assert.equal(rows.at(-1).back, true);
      assert.equal(rows.at(-1).key, 'Esc');
      for (const item of rows.filter(row => row.id)) {
        const event = {
          Space: { key: ' ' }, 'Shift+Tab': { key: 'Tab', shiftKey: true },
          'Ctrl+P': { key: 'p', ctrlKey: true }, 'Ctrl+M': { key: 'm', ctrlKey: true },
        }[item.key] ?? { key: item.key };
        const direct = translateDomKey(event, snapshot, { keymap: 'bn' });
        assert.deepEqual(direct, item.pick
          ? { kind: 'command', command: item.pick }
          : { kind: 'local', action: item.local }, group + ' ' + item.id);
      }
    }
    const choose = (group, key) => menu(group).find(row => row.key === key);
    assert.equal(choose('look', 'm').id, 'map');
    assert.equal(choose('interact', 'C').id, 'chat');
    assert.equal(choose('interact', 'c').id, 'close');
    assert.equal(choose('inventory', '/').pick.id, 'transfer');
    assert.equal(choose('inventory', 'W').id, 'wear');
    assert.equal(choose('inventory', 'w').id, 'wield');
    assert.equal(choose('combat', 'r').pick.id, 'reload_item');
    assert.equal(choose('inventory', 'U').pick.id, 'unload');
    assert.equal(choose('craft', '&').id, 'craft');
    assert.equal(choose('info', 'M').id, 'missions');
    assert.equal(choose('info', 'Home').pick.id, 'diary');
    assert.equal(choose('misc', 'z').local, 'zoom_in');
    assert.equal(choose('misc', 'Z').local, 'zoom_out');
    assert.equal(choose('info', ')').pick.id, 'scoreboard');
    assert.equal(menu('info').filter(row => ['scoreboard', 'scores', 'achievements'].includes(row.pick?.id)).length, 1);
  }
});

test('the action menu suggests usable stairs, preserves prompts and hides unavailable panels', () => {
  const snapshot = actionSnapshot();
  snapshot.actions.push({ key: '>', label: 'Descend', pick: { cmd: 'open', key: '[' } });
  assert.equal(buildActionMenuItems(snapshot, 'en')[0].id, 'LEVEL_DOWN');
  snapshot.actions = snapshot.actions.filter(row => row.pick.id !== 'armor-layers');
  assert(!buildActionMenuItems(snapshot, 'en', 'inventory').some(row => row.pick?.id === 'armor-layers'));
  assert.deepEqual(buildActionMenuItems(snapshot, 'en', '', 'crt'), snapshot.actions);
  assert.deepEqual(buildActionMenuItems({ ...snapshot, overmap_mini: null }, 'en'), snapshot.actions);
  const confirm = [{ key: 'y', label: 'Yes', pick: { cmd: 'key', key: 'y' } }];
  assert.deepEqual(buildActionMenuItems({ ...snapshot, actions: confirm }, 'en'), confirm);
});

test('pointer selection enters a category, picks the named command or returns without acting', (t) => {
  const { element, text } = withDocument(t);
  const snapshot = actionSnapshot();
  for (const [lang, title, action] of [['ko', '정보', '임무'], ['en', 'Info', 'Missions']]) {
    const picked = [];
    const show = (category, role = 'player') => {
      const dialog = element();
      renderActionMenuModal(dialog, true, snapshot, role, lang, 0, { category, onPick: item => picked.push(item) });
      return dialog.children[0];
    };
    const click = (card, key) => card.children[1].children.find(row => text(row.children[0]) === key).click();
    click(show(''), '6');
    assert.equal(picked[0].category, 'info');
    const info = show(picked[0].category);
    assert(text(info.children[0]).includes(title));
    assert(text(info).includes('M ' + action));
    click(info, 'M');
    assert.equal(picked[1].id, 'missions');
    click(info, 'Esc');
    assert.equal(picked[2].back, true);
    click(show('info', 'watch'), 'M');
    assert.equal(picked.length, 3);
  }
});

test('Esc exposes rule managers before saving and never runs game commands for a watcher', () => {
  const snapshot = actionSnapshot();
  const chosen = [];
  const handlers = { onPanel: id => chosen.push(id), onActions: () => chosen.push('actions') };
  const menu = role => buildPauseMenuItems({ role, snapshot }, handlers);
  const items = menu('player');
  assert.deepEqual(items.slice(0, 8).map(row => row.key), ['0', '1', '2', '3', '5', '7', '9', 'a']);
  for (const key of ['3', '5', '9']) items.find(row => row.key === key).run();
  assert.deepEqual(chosen, ['pickup-rules', 'safe_mode', 'actions']);
  const watch = menu('watch');
  for (const key of ['3', '5', '9', 'a', 'S', 'F3', 'l', 'r', 'q']) {
    assert(!watch.some(row => row.key === key && !row.disabled), key);
  }
  assert(watch.some(row => row.key === '2' && !row.disabled));
});

// The recipe prompt shares its syntax with the native clients. Preserve
// both lines verbatim, including the two meanings of Q and the operators.
test('the recipe editor reads all filter help from the active sheet', t => {
  const { element, text } = withDocument(t);
  const help = ['Q:required quality  q:result quality', 's:재봉<6,Q:절단>=1'];
  const recipes = { tabs: [], subcategories: [], rows: [], filter: '', total: 0, filter_help: help };
  for (const editing of [true, false]) {
    const modal = element();
    renderScreenModal(modal, { mode: 'crafting', map: false, editing, recipes }, 'player', 'en', {});
    for (const line of help) assert.equal(text(modal).includes(line), editing);
  }
});

test('crafting separates selection from confirmation and locks stale picks in a filter or watch view', t => {
  const { element, text } = withDocument(t);
  const chosen = [];
  const handlers = {
    keymap: 'bn', onCommand: command => chosen.push(command),
    onEditSubmit: (prev, next) => chosen.push({ prev, next }), onBack: () => {},
  };
  const command = { cmd: 'action', id: 'recipe/row/pointy_stick' };
  const details = {
    name: 'pointy stick', amount: '1',
    requirements: [[['> ', 7], ['stick', 2], [' OR ', 15], ['plank', 8]], [['> ', 7], ['1 tool with cutting', 1]]],
  };
  const render = (role, editing = false, problem = null) => {
    const modal = element();
    renderScreenModal(modal, {
      mode: 'crafting', map: false, editing, overmap_mini: { kind: 'scenario' },
      recipes: {
        tabs: [{ label: 'WEAPON', active: true, pick: { cmd: 'action', id: 'recipe/tab/CC_WEAPON' } }],
        subcategories: [], rows: [{ index: 0, label: details.name, favorite: true, pick: command }],
        total: 1, selected: 0, details: { ...details, problem }, filter: '',
      },
    }, role, 'en', handlers);
    const flatten = node => [node, ...node.children.flatMap(flatten)];
    const nodes = flatten(modal);
    const find = css => nodes.find(n => n.className?.split(' ').includes(css));
    return { nodes, body: text(modal), row: find('screen-row'), craft: find('recipe-start'), tab: find('recipe-tab') };
  };
  const player = render('player');
  assert.match(player.body, /★ pointy stick/);
  assert.match(player.body, /stick.* OR .*plank.*1 tool with cutting/);
  assert.deepEqual(player.nodes.filter(n => /^xt-fg-/.test(n.className)).map(n => n.className),
    [7, 2, 15, 8, 7, 1].map(fg => 'xt-fg-' + fg));
  player.row.click();
  assert.deepEqual(chosen, [command]);
  player.craft.click();
  assert.deepEqual(chosen.at(-1), { cmd: 'press', key: 'enter' });
  const blocked = render('player', false, 'Too dark to craft this.');
  assert.match(blocked.body, /Too dark/);
  assert(blocked.craft.disabled);
  blocked.craft.click();
  for (const { row, craft, tab } of [render('player', true), render('watch')]) {
    for (const button of [row, craft, tab]) {
      assert(button.disabled);
      button.click();
    }
  }
  assert.equal(chosen.length, 2);
});

// What: a long text, such as a newspaper, has the whole width of the list
// window. Why: beside an empty pane its lines ended in dots on a phone. How: a
// page of text rows, and a list whose row has a detail of its own.
test('a page of text in the list of things in view has no pane beside it', (t) => {
  const { element } = withDocument(t);
  const split = (rows) => {
    const modal = element();
    const list = { id: 'listitems', title: 'newspaper page', rows, actions: [] };
    renderListModal(modal, element(), { mode: 'panel', list, actions: [] }, 'player', 'en', {});
    return modal.children.find(node => node.className?.startsWith('list-split-body')).className;
  };
  const line = (id, detail = '') => ({ id, cells: ['CRACKDOWN ON CLINICS.'], detail, enabled: true, selected: id === 1 });
  assert(split([line(1), line(2)]).includes('is-text'));
  assert(!split([line(1), line(2, 'A page.')]).includes('is-text'));
});

// What: the names of the limbs fill five columns, as in BN, and the Korean
// legs have its short names. Why: a longer name pushed its bar out of the
// window. How: read the labels of six limbs in both languages.
test('the names of the limbs leave room for their bars', (t) => {
  const { element } = withDocument(t);
  const limbs = ['head', 'torso', 'arm_l', 'arm_r', 'leg_l', 'leg_r'].map(id => ({ id, hp: 84, max_hp: 84 }));
  for (const [language, names] of [
    ['ko', ['머리 :', '상체 :', '왼팔 :', '오른팔:', '좌다리:', '우다리:']],
    ['en', ['HEAD :', 'TORSO:', 'L ARM:', 'R ARM:', 'L LEG:', 'R LEG:']],
  ]) {
    const bnLimbs = element();
    renderSidebar({ bnLimbs }, { snapshot: { hud: { limbs } }, prefs: { language } });
    assert.deepEqual(bnLimbs.children.map(row => row.children[0].textContent), names);
  }
});

test('controlling a companion omits empty profession separator in character header (#304)', (t) => {
  const { element } = withDocument(t);
  const modal = element();
  renderScreenModal(
    modal,
    {
      mode: 'character',
      overmap_mini: { kind: 'scenario' },
      hud: {},
      character_sheet: {
        name: 'Jackson West',
        profession: '',
        scenario: 'Evacuee',
        location: 'Evac Shelter',
        sex: 'Controlling companion',
        age: 23,
        total_xp: 0,
        stats: { strength: 7, dexterity: 6, intelligence: 8, perception: 8 },
        encumbrance: [],
        speed: { current_speed: 100, move_cost: 100 },
        skills: [],
        traits: [],
        bionics: [],
        effects: [],
        notes: { stats: [] },
      },
    },
    'player',
    'en',
    {},
  );
  const flatten = (node) => [node, ...node.children.flatMap(flatten)];
  const top = flatten(modal).find((n) => n.className === 'char-sheet-top');
  assert.equal(top.children[0].textContent, 'Jackson West | Controlling companion');
});

// What: sidebar HUD and character sheet display effective stats and color them
// relative to `*_base` (red when lowered, green when boosted, white when equal).
// Why: issue #180 — verify both panels honor effective-vs-base stat fields from
// `/ws` snapshots in English and Korean.
// How: render `renderSidebar` and `renderScreenModal` (`mode: 'character'`) with
// modified and unmodified `StatBlock` values and inspect text and CSS classes.
test('sidebar HUD and character sheet display and color effective vs base stats', (t) => {
  const { element } = withDocument(t);
  const stats = {
    strength: 7,
    strength_base: 8,
    dexterity: 10,
    dexterity_base: 8,
    intelligence: 7,
    intelligence_base: 8,
    perception: 8,
  };
  const bnStats = element();
  renderSidebar(
    { bnStats },
    { snapshot: { hud: { stats, safe_mode: { enabled: false } } }, prefs: { language: 'en' } },
  );
  // Cells: Str, Dex, Power, Int, Per, Safe.
  const cell = (idx) => {
    const val = bnStats.children[idx].children[1];
    return [val.textContent, val.className];
  };
  assert.deepEqual(cell(0), ['7', 'bn-val bn-fg-red']);
  assert.deepEqual(cell(1), ['10', 'bn-val bn-fg-green']);
  assert.deepEqual(cell(3), ['7', 'bn-val bn-fg-red']);
  assert.deepEqual(cell(4), ['8', 'bn-val bn-fg-white']);

  const modal = element();
  renderScreenModal(
    modal,
    {
      mode: 'character',
      overmap_mini: { kind: 'scenario' },
      hud: { stats },
      character_sheet: {
        name: 'Tweaker',
        profession: 'Tweaker',
        scenario: 'Evacuee',
        location: 'Evac Shelter',
        sex: 'Male',
        age: 25,
        total_xp: 0,
        stats,
        encumbrance: [],
        speed: { current_speed: 100, move_cost: 100 },
        skills: [],
        traits: [],
        bionics: [],
        effects: [],
        notes: { stats: [] },
      },
    },
    'player',
    'en',
    {},
  );
  const flatten = (node) => [node, ...node.children.flatMap(flatten)];
  const statsBox = flatten(modal).find((n) => n.attributes?.['data-box'] === 'stats');
  const rows = statsBox.children[1].children.slice(0, 4).map((row) => [
    row.children[0].textContent,
    row.children[1].textContent,
    row.children[1].className,
  ]);
  assert.deepEqual(rows, [
    ['Strength:', '7 (8)', 'bn-fg-red'],
    ['Dexterity:', '10 (8)', 'bn-fg-lgreen'],
    ['Intelligence:', '7 (8)', 'bn-fg-red'],
    ['Perception:', '8 (8)', 'bn-fg-white'],
  ]);
});

// What: when STATS_THROUGH_KILLS grants free points, the STATS box title shows
// (+N) and clicking [Enter] Upgrade stat sends key '1'..'4' matching the
// selected stat row. Why: #257 left players unable to spend points in web UI.
// How: render a sheet with stat_points: 2 and click the upgrade button.
test('character sheet exposes STATS_THROUGH_KILLS upgrade button and sends key 1..4', (t) => {
  const { element } = withDocument(t);
  const sent = [];
  const modal = element();
  const stats = { strength: 8, dexterity: 8, intelligence: 8, perception: 8 };
  renderScreenModal(
    modal,
    {
      mode: 'character',
      overmap_mini: { kind: 'scenario' },
      hud: { stats },
      character_sheet: {
        can_train: true,
        name: 'Hunter',
        profession: 'Survivor',
        scenario: 'Evacuee',
        location: 'Evac Shelter',
        sex: 'Male',
        age: 25,
        total_xp: 0,
        stat_points: 2,
        stats,
        encumbrance: [],
        speed: { current_speed: 100, move_cost: 100 },
        skills: [],
        traits: [],
        bionics: [],
        effects: [],
        notes: { stats: [] },
      },
    },
    'player',
    'en',
    { onCommand: (cmd) => sent.push(cmd) },
  );
  const flatten = (node) => [node, ...node.children.flatMap(flatten)];
  const statsBox = flatten(modal).find((n) => n.attributes?.['data-box'] === 'stats');
  assert.match(statsBox.children[0].textContent, /STATS \(\+2\)/);
  const upgrade = flatten(modal).find((n) => n.className === 'legend-btn' && /Upgrade stat/.test(n.textContent));
  assert(upgrade && !upgrade.hidden);
  upgrade.click();
  assert.deepEqual(sent, [{ cmd: 'key', key: '1' }]);
});
