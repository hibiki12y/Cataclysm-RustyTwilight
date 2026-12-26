/**
 * Pure, testable helpers for the DCSS WebTiles-inspired CRT lobby UI.
 */

export const DEFAULT_MAX_USERS = 32;

export const GAME_MODES = Object.freeze([
  Object.freeze({
    id: 'campaign',
    keyHint: 'a',
    labelKo: '캠페인 · 표준',
    labelEn: 'Campaign · Standard',
    descKo: '황혼 계곡과 다층 구조물에서 시작하는 표준 캠페인 (개인 저장 유지)',
    descEn: 'Standard multi-floor Dusk Valley campaign with persistent personal saves',
  }),
  Object.freeze({
    id: 'campaign_hordes',
    keyHint: 'b',
    labelKo: '캠페인 · 호드 & NPC',
    labelEn: 'Campaign · Hordes & NPCs',
    descKo: '배회하는 좀비 무리와 랜덤 생존자 NPC가 활성화됩니다',
    descEn: 'Wandering zombie hordes and random survivor NPCs enabled',
  }),
  Object.freeze({
    id: 'survival',
    keyHint: 'c',
    labelKo: '황혼 계곡 · 생존',
    labelEn: 'Dusk Valley · Survival',
    descKo: '배터리 확보 후 제한 시간 내 중계탑에 도달하는 빠른 세션',
    descEn: 'Timed survival run: recover a battery and reach the relay tower',
  }),
  Object.freeze({
    id: 'tutorial',
    keyHint: 'd',
    labelKo: '튜토리얼 · 입문',
    labelEn: 'Tutorial · Training',
    descKo: '이동·문·계단·전투·해체 조작을 단계별로 익히는 학습 모드',
    descEn: 'Guided lesson house covering movement, doors, stairs, combat, and crafting',
  }),
]);

const MODE_MAP = new Map(GAME_MODES.map((m) => [m.id, m]));
const USERNAME_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{1,23}$/;

/**
 * Validates a lobby username using the same rules enforced by `auth.rs`.
 * @param {unknown} raw
 * @returns {{ ok: boolean, errorKo?: string, errorEn?: string, value?: string }}
 */
export function validateUsernameClient(raw) {
  if (typeof raw !== 'string') {
    return {
      ok: false,
      errorKo: '아이디를 입력하세요.',
      errorEn: 'Enter a username.',
    };
  }
  const value = raw.trim();
  if (value.length < 2 || value.length > 24) {
    return {
      ok: false,
      errorKo: '아이디는 영문·숫자 2~24자여야 합니다.',
      errorEn: 'Username must be 2 to 24 ASCII characters.',
    };
  }
  if (!USERNAME_RE.test(value)) {
    return {
      ok: false,
      errorKo: '영문/숫자로 시작하며 영문, 숫자, _, - 만 사용할 수 있습니다.',
      errorEn: 'Start with letter/digit; only letters, digits, _ and - are allowed.',
    };
  }
  return { ok: true, value };
}

/**
 * Formats server capacity badge string.
 * @param {number} connected
 * @param {number} max
 * @param {string} lang
 * @returns {string}
 */
export function formatCapacity(connected, max, lang = 'ko') {
  const c = Math.max(0, Number.isFinite(connected) ? Math.floor(connected) : 0);
  const m = Math.max(1, Number.isFinite(max) ? Math.floor(max) : DEFAULT_MAX_USERS);
  return lang === 'ko' ? `${c} / ${m} 접속` : `${c} / ${m} online`;
}

/**
 * Formats idle duration compactly like DCSS WebTiles (`active`, `1m 20s`, `42s`).
 * @param {number} idleSecs
 * @param {boolean} playerConnected
 * @param {string} lang
 * @returns {string}
 */
export function formatIdle(idleSecs, playerConnected, lang = 'ko') {
  if (playerConnected) {
    return lang === 'ko' ? '활동 중' : 'active';
  }
  const s = Math.max(0, Number.isFinite(idleSecs) ? Math.floor(idleSecs) : 0);
  if (s < 60) {
    return lang === 'ko' ? `대기 ${s}초` : `idle ${s}s`;
  }
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return lang === 'ko' ? `대기 ${m}분 ${rem}초` : `idle ${m}m ${rem}s`;
}

/**
 * Formats a room mode identifier into a display label.
 * @param {unknown} modeId
 * @param {string} lang
 * @returns {string}
 */
export function formatModeLabel(modeId, lang = 'ko') {
  const found = typeof modeId === 'string' ? MODE_MAP.get(modeId) : null;
  if (!found) {
    return typeof modeId === 'string' && modeId ? modeId : '—';
  }
  return lang === 'ko' ? found.labelKo : found.labelEn;
}

/**
 * Formats a room/morgue phase string for display.
 * @param {unknown} phase
 * @param {string} lang
 * @returns {string}
 */
export function formatPhase(phase, lang = 'ko') {
  switch (phase) {
    case 'exploring':
      return lang === 'ko' ? '탐험' : 'Exploring';
    case 'find_battery':
      return lang === 'ko' ? '배터리 수색' : 'Find battery';
    case 'reach_relay':
      return lang === 'ko' ? '중계탑 이동' : 'Reach relay';
    case 'victory':
      return lang === 'ko' ? '생존 성공' : 'Victory';
    case 'timed_out':
      return lang === 'ko' ? '시간 초과' : 'Timed out';
    case 'dead':
      return lang === 'ko' ? '사망' : 'Dead';
    case 'saved_exit':
      return lang === 'ko' ? '저장 종료' : 'Saved exit';
    default:
      return typeof phase === 'string' && phase ? phase : '—';
  }
}

/**
 * Formats a Unix epoch timestamp as local `HH:MM`.
 * @param {number} epochSecs
 * @returns {string}
 */
export function formatClockTime(epochSecs) {
  if (!Number.isFinite(epochSecs) || epochSecs <= 0) {
    return '--:--';
  }
  const d = new Date(epochSecs * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

/**
 * Safely parses a WebSocket frame emitted by `/ws/lobby`.
 * @param {unknown} raw
 * @returns {Record<string, any> | null}
 */
export function parseLobbyMessage(raw) {
  if (typeof raw !== 'string') {
    return null;
  }
  try {
    const obj = JSON.parse(raw);
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
      return null;
    }
    if (typeof obj.type !== 'string') {
      return null;
    }
    return obj;
  } catch {
    return null;
  }
}

/**
 * Sorts rooms like DCSS WebTiles: current user first, active players next,
 * higher spectators, then highest turn count.
 * @param {Array<Record<string, any>>} rooms
 * @param {string | null} currentUserId
 * @returns {Array<Record<string, any>>}
 */
export function sortRooms(rooms, currentUserId = null) {
  if (!Array.isArray(rooms)) {
    return [];
  }
  return [...rooms].sort((a, b) => {
    const aSelf = currentUserId !== null && a.room_id === currentUserId ? 1 : 0;
    const bSelf = currentUserId !== null && b.room_id === currentUserId ? 1 : 0;
    if (aSelf !== bSelf) return bSelf - aSelf;
    const aLive = a.player_connected ? 1 : 0;
    const bLive = b.player_connected ? 1 : 0;
    if (aLive !== bLive) return bLive - aLive;
    const specDiff = (Number(b.spectators) || 0) - (Number(a.spectators) || 0);
    if (specDiff !== 0) return specDiff;
    return (Number(b.turns) || 0) - (Number(a.turns) || 0);
  });
}

/**
 * Filters rooms by player name, mode label, or location substring.
 * @param {Array<Record<string, any>>} rooms
 * @param {string} query
 * @param {string} lang
 * @returns {Array<Record<string, any>>}
 */
export function filterRooms(rooms, query, lang = 'ko') {
  if (!Array.isArray(rooms)) {
    return [];
  }
  const needle = typeof query === 'string' ? query.trim().toLowerCase() : '';
  if (!needle) {
    return rooms;
  }
  return rooms.filter((r) => {
    const hay = [
      String(r.player ?? ''),
      String(r.room_id ?? ''),
      String(r.mode ?? ''),
      formatModeLabel(r.mode, lang),
      String(r.place ?? ''),
      formatPhase(r.phase, lang),
    ]
      .join(' ')
      .toLowerCase();
    return hay.includes(needle);
  });
}
