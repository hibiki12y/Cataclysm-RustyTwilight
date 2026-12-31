//! Pure-Node tests for `lobby-protocol.js`, room routing in `protocol.js`,
//! and strict CSP / DOM-sink security checks on `lobby.html` and `lobby*.js`.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import url from 'node:url';

import {
  BN_TITLE_ART_SUB,
  BN_TITLE_ART_TOP,
  DEFAULT_MAX_USERS,
  filterRooms,
  formatCapacity,
  formatCapacityBar,
  formatIdle,
  formatSurvivor,
  formatPhase,
  NEW_GAME_ITEMS,
  LOBBY_MENU_ITEMS,
  LOBBY_TIPS,
  parseLobbyMessage,
  pickTipOfTheDay,
  resolveLobbyKeyAction,
  serverError,
  sortRooms,
  validateUsernameClient,
} from '../lobby-protocol.js';
import { creationError } from '../creation-model.js';
import { buildRoomEndpoints, parseRoomId } from '../protocol.js';

const WEB_DIR = path.dirname(path.dirname(url.fileURLToPath(import.meta.url)));

test('lobby-protocol exposes 32-user default and BN character choices with bilingual labels', () => {
  assert.equal(DEFAULT_MAX_USERS, 32);
  assert.deepEqual(
    NEW_GAME_ITEMS.map((m) => m.id),
    ['custom', 'preset', 'random', 'default', 'instant'],
  );
  assert.equal(formatCapacity(32, 32, 'ko'), '32 / 32 접속');
  assert.equal(formatCapacity(5, 32, 'en'), '5 / 32 online');
  assert.equal(formatIdle(0, true, 'ko'), '활동 중');
  assert.equal(formatIdle(95, false, 'en'), 'idle 1m 35s');
  assert.equal(formatPhase('dead', 'ko'), '사망');
  assert.equal(formatPhase('saved_exit', 'en'), 'Saved exit');
  // A closed portal, see `outcome` in `view/creation.rs`.
  assert.equal(formatPhase('victory', 'ko'), '승리');
  assert.equal(formatPhase('sacrificed', 'en'), 'Won by sacrifice');
  for (const { ko, en, hintKo, hintEn } of NEW_GAME_ITEMS) {
    assert(ko && en && hintKo && hintEn);
  }
  const survivor = {
    name: '김하늘',
    profession: { ko: '소방관', en: 'Firefighter' },
    scenario: { ko: '피난민', en: 'Evacuee' },
  };
  assert.equal(formatSurvivor(survivor), '김하늘 · 소방관 · 피난민');
  assert.equal(formatSurvivor(survivor, 'en'), '김하늘 · Firefighter · Evacuee');
  assert.equal(formatSurvivor(null), '—');
});

test('BN front-page title art, menu items, capacity bar, and survival tips are valid', () => {
  assert.equal(BN_TITLE_ART_TOP.length, 6);
  assert.equal(BN_TITLE_ART_SUB.length, 8);
  for (const line of [...BN_TITLE_ART_TOP, ...BN_TITLE_ART_SUB]) {
    assert.ok(line.length <= 80, `ASCII art line exceeds 80 chars: ${line.length}`);
  }
  assert.deepEqual(
    LOBBY_MENU_ITEMS.map((i) => i.key),
    ['m', 'n', 't', 'l', 'w', 'c', 'h', 'a'],
  );
  assert.deepEqual(formatCapacityBar(0, 32, 20), {
    bar: '[....................]',
    pct: 0,
    level: 'good',
  });
  assert.deepEqual(formatCapacityBar(16, 32, 20), {
    bar: '[||||||||||..........]',
    pct: 50,
    level: 'good',
  });
  assert.equal(formatCapacityBar(24, 32, 20).level, 'warn');
  assert.deepEqual(formatCapacityBar(32, 32, 20), {
    bar: '[||||||||||||||||||||]',
    pct: 100,
    level: 'full',
  });
  assert.ok(LOBBY_TIPS.length >= 10);
  assert.equal(pickTipOfTheDay(0, 'ko'), pickTipOfTheDay(LOBBY_TIPS.length, 'ko'));
  assert.notEqual(pickTipOfTheDay(0, 'ko'), pickTipOfTheDay(0, 'en'));
});

test('resolveLobbyKeyAction respects inputs, MOTD modal, F2, menus, and character creation', () => {
  // Typing in inputs ignores letters/hotkeys and only blurs on Escape.
  assert.equal(resolveLobbyKeyAction({ key: 'm' }, { inInput: true }), null);
  assert.equal(resolveLobbyKeyAction({ key: 'ArrowRight' }, { inInput: true }), null);
  assert.deepEqual(resolveLobbyKeyAction({ key: 'Escape' }, { inInput: true }), {
    type: 'blur_input',
  });
  assert.equal(resolveLobbyKeyAction({ key: 'r', ctrlKey: true }, {}), null);

  // Language toggle and horizontal menu / hotkeys.
  assert.deepEqual(resolveLobbyKeyAction({ key: 'F2' }, {}), { type: 'toggle_lang' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowLeft' }, {}), { type: 'menu_step', delta: -1 });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowRight' }, {}), { type: 'menu_step', delta: 1 });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'M' }, {}), { type: 'select_menu', id: 'motd' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'n' }, {}), { type: 'select_menu', id: 'play' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'l' }, {}), { type: 'select_menu', id: 'load' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'w' }, {}), { type: 'select_menu', id: 'watch' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'c' }, {}), { type: 'select_menu', id: 'chat' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'h' }, {}), { type: 'select_menu', id: 'runs' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'a' }, {}), { type: 'select_menu', id: 'account' });

  // Character selection works only when activeMenu === 'play' and popupOpen !== false.
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowDown' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'creation_step',
    delta: 1,
  });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowUp' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'creation_step',
    delta: -1,
  });
  assert.deepEqual(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'pick_creation',
    index: 2,
  });
  assert.equal(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'play', popupOpen: false }), null);
  assert.equal(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'watch' }), null);
  assert.deepEqual(resolveLobbyKeyAction({ key: 'Escape' }, { popupOpen: true }), {
    type: 'close_popup',
  });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'Enter' }, { popupOpen: false }), {
    type: 'open_popup',
  });

  // MOTD modal closes cleanly on Esc, Enter, Space, or m.
  for (const k of ['Escape', 'Enter', ' ', 'm']) {
    assert.deepEqual(resolveLobbyKeyAction({ key: k }, { motdOpen: true }), { type: 'close_motd' });
  }
  assert.equal(resolveLobbyKeyAction({ key: 'n' }, { motdOpen: true }), null);
  assert.equal(resolveLobbyKeyAction({ key: '6' }, { activeMenu: 'play' }), null);
  for (const [index, key] of ['U', 'p', 'R', 'd', 'O'].entries()) {
    assert.deepEqual(resolveLobbyKeyAction({ key }, { activeMenu: 'play' }), {
      type: 'open_creation', index,
    });
    assert.deepEqual(resolveLobbyKeyAction({ key: String(index + 1) }, { activeMenu: 'play' }), {
      type: 'pick_creation', index,
    });
    assert.equal(resolveLobbyKeyAction({ key }, { inInput: true, activeMenu: 'play' }), null);
    assert.equal(resolveLobbyKeyAction({ key }, { activeMenu: 'play', popupOpen: false }), null);
  }
});

test('guest shortcuts follow New Game and never open hidden account or chat panels', () => {
  const guest = { activeMenu: 'play', popupOpen: true, guestMode: true };
  for (const [index, key] of ['u', 'P', 'r', 'D', 'o'].entries()) {
    assert.deepEqual(resolveLobbyKeyAction({ key }, guest), { type: 'open_creation', index });
    assert.deepEqual(resolveLobbyKeyAction({ key: String(index + 1) }, guest), { type: 'pick_creation', index });
  }
  for (const key of ['a', 'B', 'C']) {
    assert.equal(resolveLobbyKeyAction({ key }, guest), null);
    assert.equal(resolveLobbyKeyAction({ key }, { ...guest, activeMenu: 'watch' }), null);
  }
  assert.deepEqual(resolveLobbyKeyAction({ key: 'l' }, guest), { type: 'select_menu', id: 'load' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'w' }, guest), { type: 'select_menu', id: 'watch' });
  const account = { ...guest, guestMode: false };
  assert.deepEqual(resolveLobbyKeyAction({ key: 'a' }, account), { type: 'select_menu', id: 'account' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'c' }, account), { type: 'select_menu', id: 'chat' });
});

test('guest save and session errors explain recovery in both languages', () => {
  assert.match(creationError('cookie_required', 'ko'), /쿠키.*허용/);
  assert.match(creationError('cookie_required', 'en'), /Allow cookies/);
  assert.match(creationError('guest_changed', 'ko'), /다른 창.*새로고침/);
  assert.match(creationError('guest_changed', 'en'), /another tab.*Reload/);
  assert.match(creationError('guest_save_limit', 'ko'), /4개.*이어.*모두 삭제/);
  assert.match(creationError('guest_save_limit', 'en'), /4 temporary.*Resume.*delete all/);
  assert.match(creationError('guest_expired', 'ko'), /만료.*새 게임/);
  assert.match(creationError('guest_expired', 'en'), /expired.*new game/);
});

test('validateUsernameClient blocks path traversal and malformed usernames', () => {
  assert.equal(validateUsernameClient('Alice_01').ok, true);
  assert.equal(validateUsernameClient('bob-2').ok, true);
  for (const bad of ['', 'a', '../etc', 'alice/bob', 'bob space', '-start', 'a'.repeat(25), null]) {
    assert.equal(validateUsernameClient(bad).ok, false, String(bad));
  }
});

// What: a Korean page has Korean words for what the lobby server refuses.
// Why: the server answers in English, and a changed sentence there would show
// up untranslated. How: read each refusal from the source of the server.
test('the refusals of the lobby server have Korean words', () => {
  const source = ['auth.rs', 'state.rs', 'mod.rs']
    .map(name => fs.readFileSync(path.join(WEB_DIR, '../src/web/lobby', name), 'utf8')).join('');
  for (const text of ['Invalid username or password.', 'Too many failed login attempts. Please wait a moment.',
    'That username is already registered.', 'Password must be between 4 and 128 characters.', 'Account limit reached.',
    'Too many active sessions.', 'Sign in to chat in the lobby.', 'Message cannot be empty.',
    'Message is too long (max 300 characters).', 'Please wait before sending another message.']) {
    assert(source.includes('"' + text + '"'), 'the server no longer says: ' + text);
    assert.match(serverError(text, 'ko'), /[가-힣]/);
    assert.equal(serverError(text, 'en'), text);
  }
  assert.equal(serverError('Something new.', 'ko'), 'Something new.');
  assert.equal(serverError(undefined, 'ko'), undefined);
});

test('sortRooms, filterRooms, and parseLobbyMessage handle live room feeds cleanly', () => {
  const sample = [
    { room_id: 'charlie', player: 'Charlie', phase: 'exploring', spectators: 0, player_connected: false, turns: 5, place: { en: 'Field' } },
    { room_id: 'bob', player: 'Bob', phase: 'exploring', spectators: 3, player_connected: true, turns: 10, place: { en: 'Shelter Z-1' } },
    { room_id: 'alice', player: 'Alice', phase: 'exploring', spectators: 1, player_connected: true, turns: 2,
      survivor: { name: '서윤', profession: { ko: '연구원' }, scenario: { en: 'Lab Staff' }, location: { ko: '연구소' } } },
  ];
  for (const [query, lang] of [['서윤', 'ko'], ['연구원', 'ko'], ['연구소', 'ko'], ['lab staff', 'en']]) {
    assert.deepEqual(filterRooms(sample, query, lang).map((r) => r.room_id), ['alice']);
  }
  assert.deepEqual(
    sortRooms(sample, 'alice').map((r) => r.room_id),
    ['alice', 'bob', 'charlie'],
  );
  assert.deepEqual(
    filterRooms(sample, 'shelter', 'en').map((r) => r.room_id),
    ['bob'],
  );
  assert.equal(parseLobbyMessage('not-json'), null);
  assert.equal(parseLobbyMessage('[]'), null);
  assert.deepEqual(parseLobbyMessage('{"type":"chat","message":{"text":"hi"}}'), {
    type: 'chat',
    message: { text: 'hi' },
  });
});

test('parseRoomId and buildRoomEndpoints preserve standalone mode and fail closed', () => {
  assert.equal(parseRoomId(''), null);
  assert.equal(parseRoomId('?role=watch'), null);
  assert.equal(parseRoomId('?room=Alice_1&role=player'), 'alice_1');
  assert.equal(parseRoomId('?room=../bad'), '');
  assert.equal(parseRoomId('?room=a&room=b'), '');

  assert.deepEqual(buildRoomEndpoints('?role=player', 'player'), {
    roomId: null,
    invalid: false,
    wsPath: '/ws?role=player',
    statusPath: '/api/status?role=player',
    watchHref: '?role=watch',
  });
  const saveId = 'abc1234567890def';
  assert.deepEqual(buildRoomEndpoints(`?room=alice&role=player&save_id=${saveId}`, 'player'), {
    roomId: 'alice',
    invalid: false,
    wsPath: `/ws/room/alice?role=player&save_id=${saveId}`,
    statusPath: `/api/rooms/alice/status?role=player&save_id=${saveId}`,
    watchHref: '/play?room=alice&role=watch',
  });
  assert.deepEqual(buildRoomEndpoints('?room=alice&role=watch', 'watch'), {
    roomId: 'alice',
    invalid: false,
    wsPath: '/ws/room/alice?role=watch',
    statusPath: '/api/rooms/alice/status?role=watch',
    watchHref: '/play?room=alice&role=watch',
  });
  for (const suffix of ['', '&save_id=', '&save_id=123', '&save_id=' + saveId.toUpperCase(),
    `&save_id=${saveId}&save_id=${saveId}`]) {
    const endpoints = buildRoomEndpoints('?room=alice&role=player' + suffix, 'player');
    assert.equal(endpoints.invalid, true);
    assert.equal(endpoints.wsPath, null);
  }
  assert.equal(buildRoomEndpoints(`?room=alice&role=watch&save_id=${saveId}`, 'watch').invalid, true);
  assert.equal(buildRoomEndpoints('?room=../x', 'player').invalid, true);
});

test('both new-game pages use strict CSP and avoid unsafe DOM/form/script surfaces', () => {
  for (const entry of ['lobby', 'create']) {
    const html = fs.readFileSync(path.join(WEB_DIR, entry + '.html'), 'utf8');
    assert.match(html, /<meta\s+name="referrer"\s+content="no-referrer"\s*\/>/i);
    assert.match(
      html,
      /http-equiv="Content-Security-Policy"\s+content="default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'"/,
    );
    assert.doesNotMatch(html, /\son[a-z]+\s*=/i, 'no inline event handlers');
    assert.doesNotMatch(html, /\sstyle\s*=/i, 'no inline style attributes');
    assert.doesNotMatch(html, /<style\b/i, 'no inline <style>');
    assert.doesNotMatch(html, /<form\b/i, 'no <form> navigation surface');
    assert.match(html, /id="bn-title-hero"/);
    if (entry === 'lobby') {
      assert.match(html, /id="bn-menu-bar"/);
      assert.match(html, /id="guest-notice"/);
      assert.match(html, /id="motd-panel"/);
      assert.match(html, /id="bn-footer"/);
    }
    assert.match(html, /id="creation-list"/);
    const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
    assert.equal(scripts.length, 1);
    const src = scripts[0][1].match(/\bsrc=["']([^"']+)["']/)?.[1];
    assert.equal(src?.replace(/\?v=[A-Za-z0-9._-]+$/, ''), entry + '.js');
    assert.equal(scripts[0][2].trim(), '');
  }

  for (const name of ['lobby.js', 'create.js', 'lobby-protocol.js', 'creation.js', 'creation-model.js', 'horizon.js', 'goals.js']) {
    const src = fs.readFileSync(path.join(WEB_DIR, name), 'utf8');
    assert.doesNotMatch(
      src,
      /\b(innerHTML|outerHTML|insertAdjacentHTML|document\.write|eval)\b/,
      `${name} must avoid unsafe HTML/eval sinks`,
    );
    assert.doesNotMatch(
      src,
      /\.style\.[a-zA-Z]/,
      `${name} must avoid inline element.style writes`,
    );
  }

  const css = fs.readFileSync(path.join(WEB_DIR, 'lobby.css'), 'utf8');
  assert.match(css, /\[hidden\]\s*\{\s*display:\s*none\s*!important;/);
});
