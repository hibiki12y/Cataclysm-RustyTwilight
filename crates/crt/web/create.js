/** Single-player startup. Spectators wait here without opening a draft. */
import { CharacterCreator, renderCreationMenu } from './creation.js?v=cg30';
import { creationError } from './creation-model.js?v=cg30';
import { horizon } from './horizon.js?v=cg30';
import { BN_TITLE_ART_TOP, BN_TITLE_ART_SUB, NEW_GAME_ITEMS, resolveLobbyKeyAction } from './lobby-protocol.js?v=cg30';
import { accessEndedMessage, getSafeStorage, loadPreferences, parseRole, resolveInitialLanguage, savePreferences } from './protocol.js?v=cg30';

const storage = getSafeStorage(window);
const role = parseRole(location.search);
const prefs = loadPreferences(storage, role);
const watching = role === 'watch';
const list = document.getElementById('creation-list');
const toggle = document.getElementById('lang-toggle');
const logout = document.getElementById('btn-logout');
const logoutError = document.getElementById('logout-error');
const help = document.getElementById('play-subhint');
const resumeItem = {
  id: 'resume', key: 'l', ko: '이어하기', en: 'Continue',
  hintKo: '가장 최근에 저장한 게임을 이어서 플레이합니다.',
  hintEn: 'Continue from the latest manual save or autosave.',
};
let choices = NEW_GAME_ITEMS;
let canResume = false;
let loading = false;
let loadError = '';
let selected = 0;
let lang = prefs.language === 'en' ? 'en' : 'ko';
let ready = false;
let gateway = false;
let accessEnded = false;
let poll;
let statusRequest;
document.getElementById('bn-title-top').textContent = BN_TITLE_ART_TOP.join('\n');
document.getElementById('bn-title-sub').textContent = BN_TITLE_ART_SUB.join('\n');
document.getElementById('bn-title-hero').append(horizon());

const tr = (ko, en) => lang === 'ko' ? ko : en;
const creator = new CharacterCreator({
  onLanguage: setLanguage,
  onClose() {
    list.querySelector('.is-selected')?.focus({ preventScroll: true });
  },
  onPlay: draft => launch(canResume ? { action: 'replace', draft } : draft),
});

function stopPolling() {
  window.clearTimeout(poll);
  statusRequest?.abort();
  statusRequest = null;
}

async function launch(request) {
  // World creation can take longer than a status interval. The POST owns
  // this transition, including the decision to retry or leave the editor.
  stopPolling();
  try {
    await submitStart(request);
  } catch (error) {
    if (gateway && !accessEnded) poll = window.setTimeout(connect, 1200);
    throw error;
  }
}

async function submitStart(request) {
  const response = await fetch('/api/creation/start', {
    method: 'POST', credentials: 'same-origin', redirect: 'error',
    headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(request),
  });
  if (gateway && !response.ok) endAccess(response.status);
  const result = await response.json().catch(() => ({}));
  if (accessEnded) return;
  if (!response.ok || !result.ok) {
    const status = await readStatus();
    if (accessEnded) return;
    if (!status.creating) return location.reload();
    throw new Error(result.error || 'offline');
  }
  location.reload();
}

function setLanguage(next) {
  lang = next;
  prefs.language = next;
  savePreferences(storage, prefs, role);
  render();
}

async function start(index) {
  if (!ready || watching || creator.isOpen || logout.disabled || loading) return;
  selected = index;
  const method = choices[index].id;
  loadError = '';
  loading = method === 'resume';
  render();
  if (!loading) return creator.open({ lang, method, replaceSave: canResume });
  try {
    await launch({ action: 'resume' });
  } catch (error) {
    if (accessEnded) return;
    loading = false;
    loadError = error.message || 'offline';
    render();
    list.children[selected]?.focus();
  }
}

function hint(index) {
  const item = choices[index ?? selected];
  document.getElementById('hint').textContent = tr(item.hintKo, item.hintEn);
}

function render() {
  document.documentElement.lang = lang;
  toggle.textContent = tr('F2: EN', 'F2: KO');
  logout.hidden = !gateway;
  logout.textContent = tr('로그아웃', 'Logout');
  logoutError.textContent = tr('로그아웃을 확인하지 못했습니다. 다시 시도하세요.', 'Could not confirm sign-out. Try again.');
  document.getElementById('play-title').textContent = watching ? tr('관전', 'Watch') :
    canResume ? tr('게임 시작', 'Play') : tr('새 게임', 'New Game');
  if (watching) {
    help.textContent = tr('플레이어가 캐릭터를 만들고 있습니다. 시작하면 자동으로 연결됩니다.',
      'The player is creating a character. You will join when the game starts.');
  } else if (ready) {
    help.textContent = loading ? tr('저장을 불러오는 중…', 'Loading save…') :
      loadError ? creationError(loadError, lang) : tr('↑/↓ 선택 · Enter 확인', '↑/↓ Choose · Enter Confirm');
    list.inert = loading;
    renderCreationMenu(list, lang, selected, start, hint, choices);
    hint(selected);
  }
}

toggle.addEventListener('click', () => setLanguage(tr('en', 'ko')));
window.addEventListener('keydown', (event) => {
  if (accessEnded || creator.isOpen || event.defaultPrevented || event.isComposing || event.repeat) return;
  if (event.key === 'Enter' && event.target.tagName === 'BUTTON') return;
  const action = resolveLobbyKeyAction(event, { activeMenu: 'play', popupOpen: true });
  if (!action) return;
  if (action.type === 'toggle_lang') {
    event.preventDefault();
    toggle.click();
    return;
  }
  if (watching || !ready || loading) return;
  event.preventDefault();
  if (action.type === 'open_creation') start(action.index);
  else if (action.type === 'select_menu' && action.id === 'load' && canResume) start(choices.length - 1);
  else if (action.type === 'activate_menu') start(selected);
  else if (action.type === 'creation_step' || action.type === 'pick_creation') {
    const count = choices.length;
    selected = action.index ?? (selected + action.delta + count) % count;
    render();
    list.children[selected]?.focus();
  }
});

function endAccess(status) {
  const message = accessEndedMessage(status, lang);
  if (!message || accessEnded) return;
  accessEnded = true;
  stopPolling();
  if (creator.isOpen) creator.close();
  const panel = document.createElement('main');
  panel.className = 'session-ended lobby-shell bn-front-stage';
  const notice = document.createElement('p');
  notice.setAttribute('role', 'alert');
  notice.textContent = message;
  const retry = document.createElement('button');
  retry.className = 'btn';
  retry.textContent = tr('다시 접속', 'Reconnect');
  retry.addEventListener('click', () => location.reload());
  panel.append(notice, retry);
  document.body.replaceChildren(panel);
}

window.addEventListener('pagehide', (event) => {
  if (event.persisted && gateway) endAccess(401);
});

logout.addEventListener('click', async () => {
  if (!gateway || accessEnded) return;
  logout.disabled = true;
  logoutError.hidden = true;
  try {
    const response = await fetch('/auth/logout', {
      method: 'POST', cache: 'no-store', redirect: 'error', referrerPolicy: 'same-origin',
    });
    endAccess(response.ok ? 401 : response.status);
  } catch {
    // Keep sign-out available until the server confirms it.
  }
  if (accessEnded) return;
  logout.disabled = false;
  logoutError.hidden = false;
});

async function readStatus(signal = AbortSignal.timeout(5000)) {
  const response = await fetch('/api/status', {
    cache: 'no-store', redirect: 'error', signal,
  });
  if (response.headers.get('X-CRT-Gateway') === '1') gateway = true;
  if (!response.ok) {
    // Local capacity errors also use 503 and can be retried.
    if (gateway || response.status !== 503) endAccess(response.status);
    throw new Error('offline');
  }
  return response.json();
}

async function connect() {
  const request = new AbortController();
  statusRequest = request;
  const timeout = window.setTimeout(() => request.abort(), 5000);
  try {
    const status = await readStatus(request.signal);
    if (accessEnded || request !== statusRequest) return;
    if (!status.creating) {
      if (!logout.disabled && !creator.busy && !loading) return location.replace(watching ? '/?role=watch' : '/');
    } else if (!ready) {
      document.getElementById('version-badge').textContent = 'v' + status.version;
      lang = resolveInitialLanguage(prefs, status.lang) === 'ko' ? 'ko' : 'en';
      canResume = !watching && status.can_resume === true;
      choices = canResume ? [...NEW_GAME_ITEMS, resumeItem] : NEW_GAME_ITEMS;
      selected = canResume ? choices.length - 1 : 0;
      ready = true;
      render();
    }
    // Private owners can lose access while an unfinished draft is open.
    if (!watching && !gateway) return;
  } catch {
    if (accessEnded || request !== statusRequest) return;
    help.textContent = tr('서버에 다시 연결하는 중…', 'Reconnecting…');
    ready = false;
  } finally {
    window.clearTimeout(timeout);
    if (request === statusRequest) statusRequest = null;
  }
  poll = window.setTimeout(connect, 1200);
}

render();
connect();
