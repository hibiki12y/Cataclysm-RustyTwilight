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
  formatModeLabel,
  formatPhase,
  GAME_MODES,
  LOBBY_MENU_ITEMS,
  LOBBY_TIPS,
  parseLobbyMessage,
  pickTipOfTheDay,
  resolveLobbyKeyAction,
  sortRooms,
  validateUsernameClient,
} from '../lobby-protocol.js';
import { buildRoomEndpoints, parseRoomId } from '../protocol.js';

const WEB_DIR = path.dirname(path.dirname(url.fileURLToPath(import.meta.url)));

test('lobby-protocol exposes 32-user default and 4 modes with bilingual labels', () => {
  assert.equal(DEFAULT_MAX_USERS, 32);
  assert.deepEqual(
    GAME_MODES.map((m) => m.id),
    ['campaign', 'campaign_hordes', 'survival', 'tutorial'],
  );
  assert.equal(formatCapacity(32, 32, 'ko'), '32 / 32 접속');
  assert.equal(formatCapacity(5, 32, 'en'), '5 / 32 online');
  assert.equal(formatIdle(0, true, 'ko'), '활동 중');
  assert.equal(formatIdle(95, false, 'en'), 'idle 1m 35s');
  assert.equal(formatPhase('dead', 'ko'), '사망');
  assert.equal(formatPhase('saved_exit', 'en'), 'Saved exit');
  assert.match(formatModeLabel('campaign_hordes', 'ko'), /호드/);
});

test('BN front-page title art, menu items, capacity bar, and survival tips are valid', () => {
  assert.equal(BN_TITLE_ART_TOP.length, 6);
  assert.equal(BN_TITLE_ART_SUB.length, 8);
  for (const line of [...BN_TITLE_ART_TOP, ...BN_TITLE_ART_SUB]) {
    assert.ok(line.length <= 80, `ASCII art line exceeds 80 chars: ${line.length}`);
  }
  assert.deepEqual(
    LOBBY_MENU_ITEMS.map((i) => i.key),
    ['m', 'n', 'l', 'w', 'c', 'r', 'a'],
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

test('resolveLobbyKeyAction respects inputs, MOTD modal, F2, menus, and mode selection', () => {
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
  assert.deepEqual(resolveLobbyKeyAction({ key: 'r' }, {}), { type: 'select_menu', id: 'runs' });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'a' }, {}), { type: 'select_menu', id: 'account' });

  // Mode selection works only when activeMenu === 'play' and popupOpen !== false.
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowDown' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'mode_step',
    delta: 1,
  });
  assert.deepEqual(resolveLobbyKeyAction({ key: 'ArrowUp' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'mode_step',
    delta: -1,
  });
  assert.deepEqual(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'play', popupOpen: true }), {
    type: 'pick_mode',
    index: 2,
  });
  assert.equal(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'play', popupOpen: false }), null);
  assert.equal(resolveLobbyKeyAction({ key: '3' }, { activeMenu: 'watch' }), null);
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'a' }, { activeMenu: 'play', popupOpen: true, guestMode: true }),
    { type: 'pick_mode', index: 0 },
  );
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'b' }, { activeMenu: 'play', popupOpen: true, guestMode: true }),
    { type: 'pick_mode', index: 1 },
  );
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'c' }, { activeMenu: 'play', popupOpen: true, guestMode: true }),
    { type: 'pick_mode', index: 2 },
  );
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'd' }, { activeMenu: 'play', popupOpen: true, guestMode: true }),
    { type: 'pick_mode', index: 3 },
  );
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'a' }, { activeMenu: 'play', popupOpen: true, guestMode: false }),
    { type: 'select_menu', id: 'account' },
  );
  assert.deepEqual(
    resolveLobbyKeyAction({ key: 'c' }, { activeMenu: 'play', popupOpen: true, guestMode: false }),
    { type: 'select_menu', id: 'chat' },
  );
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
  assert.deepEqual(resolveLobbyKeyAction({ key: 'Escape' }, { freshConfirmOpen: true }), {
    type: 'cancel_fresh',
  });
});

test('validateUsernameClient blocks path traversal and malformed usernames', () => {
  assert.equal(validateUsernameClient('Alice_01').ok, true);
  assert.equal(validateUsernameClient('bob-2').ok, true);
  for (const bad of ['', 'a', '../etc', 'alice/bob', 'bob space', '-start', 'a'.repeat(25), null]) {
    assert.equal(validateUsernameClient(bad).ok, false, String(bad));
  }
});

test('sortRooms, filterRooms, and parseLobbyMessage handle live room feeds cleanly', () => {
  const sample = [
    { room_id: 'charlie', player: 'Charlie', mode: 'survival', phase: 'exploring', spectators: 0, player_connected: false, turns: 5, place: 'valley Z0' },
    { room_id: 'bob', player: 'Bob', mode: 'campaign', phase: 'exploring', spectators: 3, player_connected: true, turns: 10, place: 'shelter Z-1' },
    { room_id: 'alice', player: 'Alice', mode: 'campaign_hordes', phase: 'exploring', spectators: 1, player_connected: true, turns: 2, place: 'valley Z0' },
  ];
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
  assert.deepEqual(buildRoomEndpoints('?room=alice&role=player', 'player'), {
    roomId: 'alice',
    invalid: false,
    wsPath: '/ws/room/alice?role=player',
    statusPath: '/api/rooms/alice/status?role=player',
    watchHref: '/play?room=alice&role=watch',
  });
  assert.equal(buildRoomEndpoints('?room=../x', 'player').invalid, true);
});

test('lobby.html satisfies strict CSP and zero unsafe DOM/form/script surfaces', () => {
  const html = fs.readFileSync(path.join(WEB_DIR, 'lobby.html'), 'utf8');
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
  assert.match(html, /id="bn-menu-bar"/);
  assert.match(html, /id="motd-panel"/);
  assert.match(html, /id="bn-footer"/);
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  assert.equal(scripts.length, 1);
  assert.match(scripts[0][1], /\bsrc=["']lobby\.js(?:\?v=[A-Za-z0-9._-]+)?["']/);
  assert.equal(scripts[0][2].trim(), '');

  for (const name of ['lobby.js', 'lobby-protocol.js']) {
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
