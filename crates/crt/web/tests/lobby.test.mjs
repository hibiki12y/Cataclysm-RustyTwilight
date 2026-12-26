//! Pure-Node tests for `lobby-protocol.js`, room routing in `protocol.js`,
//! and strict CSP / DOM-sink security checks on `lobby.html` and `lobby*.js`.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import url from 'node:url';

import {
  DEFAULT_MAX_USERS,
  filterRooms,
  formatCapacity,
  formatIdle,
  formatModeLabel,
  formatPhase,
  GAME_MODES,
  parseLobbyMessage,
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
  assert.doesNotMatch(html, /<style\b/i, 'no inline <style>');
  assert.doesNotMatch(html, /<form\b/i, 'no <form> navigation surface');
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  assert.equal(scripts.length, 1);
  assert.match(scripts[0][1], /\bsrc=["']lobby\.js["']/);
  assert.equal(scripts[0][2].trim(), '');

  const css = fs.readFileSync(path.join(WEB_DIR, 'lobby.css'), 'utf8');
  assert.match(css, /\[hidden\]\s*\{\s*display:\s*none\s*!important;/);
});
