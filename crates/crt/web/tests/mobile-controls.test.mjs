import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  applyVirtualModifiers,
  buildMobileActionContext,
  createMobileController,
  detectMobileEnvironment,
  DPAD_REPEAT_DELAY_MS,
  DPAD_REPEAT_INTERVAL_MS,
  dpadKeySpec,
  hasNearbyOrBoardedVehicle,
  isDpadSpatialMode,
  isExternalInputFocused,
  isMobileControlsActive,
  nextMobileControlsMode,
  normalizeMobileControls,
  normalizeMobileDock,
  translateMobileInputKeydown,
} from '../mobile.js';
import { renderListModal } from '../panels.js';
import {
  loadPreferences,
  sanitizePreferences,
  savePreferences,
  translateDomKey,
} from '../protocol.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, '..');
const REPO_ROOT = path.resolve(WEB_DIR, '..', '..', '..');

function memoryStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
  };
}

class FakeClassList {
  constructor() {
    this.set = new Set();
  }
  add(name) {
    this.set.add(name);
  }
  remove(name) {
    this.set.delete(name);
  }
  contains(name) {
    return this.set.has(name);
  }
  toggle(name, force) {
    const want = force === undefined ? !this.set.has(name) : Boolean(force);
    if (want) this.set.add(name);
    else this.set.delete(name);
    return want;
  }
}

class FakeEl {
  constructor(tag = 'div', id = '') {
    this.tagName = tag.toUpperCase();
    this.id = id;
    this.className = '';
    this.classList = new FakeClassList();
    this.dataset = {};
    this.attrs = new Map();
    this.children = [];
    this.listeners = new Map();
    this.hidden = false;
    this.value = '';
    this.placeholder = '';
    this._text = '';
    this.blurred = 0;
  }
  set textContent(v) {
    this.children = [];
    this._text = String(v);
  }
  get textContent() {
    return this._text || this.children.map((c) => c.textContent).join('');
  }
  appendChild(child) {
    this.children.push(child);
    return child;
  }
  append(...kids) {
    this.children.push(...kids);
  }
  setAttribute(k, v) {
    this.attrs.set(k, String(v));
  }
  getAttribute(k) {
    return this.attrs.get(k) ?? null;
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }
  emit(type, ev = {}) {
    const event = {
      preventDefault() {
        this.defaultPrevented = true;
      },
      defaultPrevented: false,
      ...ev,
    };
    for (const fn of this.listeners.get(type) ?? []) fn(event);
    return event;
  }
  setPointerCapture() {}
  blur() {
    this.blurred += 1;
  }
  querySelector() {
    return null;
  }
  scrollIntoView() {}
  findById(id) {
    if (this.id === id) return this;
    for (const c of this.children) {
      const found = c.findById?.(id);
      if (found) return found;
    }
    return null;
  }
  findByDigit(digit) {
    if (this.dataset?.digit === String(digit)) return this;
    for (const c of this.children) {
      const found = c.findByDigit?.(digit);
      if (found) return found;
    }
    return null;
  }
}

function makeFakeController({ canRepeat = () => true, coarse = true } = {}) {
  let nextTimerId = 1;
  const timeouts = new Map();
  const intervals = new Map();
  const win = {
    innerWidth: coarse ? 390 : 1280,
    listeners: new Map(),
    matchMedia: (q) => ({
      matches: coarse ? q.includes('coarse') || q.includes('768px') : false,
    }),
    addEventListener(t, fn) {
      if (!this.listeners.has(t)) this.listeners.set(t, []);
      this.listeners.get(t).push(fn);
    },
    emit(t, ev = {}) {
      for (const fn of this.listeners.get(t) ?? []) fn(ev);
    },
    setTimeout(fn, delay) {
      const id = nextTimerId++;
      timeouts.set(id, { fn, delay });
      return id;
    },
    clearTimeout(id) {
      timeouts.delete(id);
    },
    setInterval(fn, delay) {
      const id = nextTimerId++;
      intervals.set(id, { fn, delay });
      return id;
    },
    clearInterval(id) {
      intervals.delete(id);
    },
  };
  const doc = {
    hidden: false,
    documentElement: coarse ? { ontouchstart: null } : {},
    body: new FakeEl('body'),
    activeElement: null,
    listeners: new Map(),
    createElement: (tag) => new FakeEl(tag),
    addEventListener(t, fn) {
      if (!this.listeners.has(t)) this.listeners.set(t, []);
      this.listeners.get(t).push(fn);
    },
    emit(t, ev = {}) {
      for (const fn of this.listeners.get(t) ?? []) fn(ev);
    },
  };
  const els = {
    appShell: new FakeEl('div', 'app'),
    mobileDpad: new FakeEl('div', 'mobile-dpad'),
    mobileDpadMin: new FakeEl('button', 'mobile-dpad-min'),
    mobileDock: new FakeEl('div', 'mobile-dock'),
    mobileActionBar: new FakeEl('div', 'mobile-action-bar'),
    mobileKbBar: new FakeEl('div', 'mobile-kb-bar'),
    mobileKbInput: new FakeEl('input', 'mobile-kb-input'),
    btnMobilePad: new FakeEl('button', 'btn-mobile-pad'),
    btnStripMobilePad: new FakeEl('button', 'btn-strip-mobile-pad'),
  };
  const keys = [];
  const locals = [];
  const prefPatches = [];
  const ctrl = createMobileController({
    win,
    doc,
    els,
    onVirtualKey: (spec) => keys.push(spec),
    onLocalAction: (act) => locals.push(act),
    onPrefsChange: (patch) => prefPatches.push(patch),
    canRepeat,
  });
  return { ctrl, win, doc, els, keys, locals, prefPatches, timeouts, intervals };
}

test('mobile preferences sanitize strictly and round-trip via load/savePreferences', () => {
  const storage = memoryStorage();
  const base = loadPreferences(storage, 'player');
  assert.equal(base.mobile_controls, undefined);
  assert.equal(base.mobile_dock, undefined);
  assert.equal(base.mobile_minimized, undefined);

  savePreferences(storage, {
    ...base,
    mobile_controls: 'on',
    mobile_dock: 'left',
    mobile_minimized: true,
  });
  const loaded = loadPreferences(storage, 'player');
  assert.equal(loaded.mobile_controls, 'on');
  assert.equal(loaded.mobile_dock, 'left');
  assert.equal(loaded.mobile_minimized, true);

  savePreferences(storage, { ...base, mobile_controls: 'off' });
  assert.equal(loadPreferences(storage, 'player').mobile_controls, 'off');

  const bogus = sanitizePreferences({
    mobile_controls: 'always',
    mobile_dock: 'top',
    mobile_minimized: 'yes',
  });
  assert.equal(bogus.mobile_controls, undefined);
  assert.equal(bogus.mobile_dock, undefined);
  assert.equal(bogus.mobile_minimized, undefined);
  assert.equal(normalizeMobileControls('bogus'), 'auto');
  assert.equal(normalizeMobileDock('center'), 'right');
});

test('isMobileControlsActive respects auto-detect, manual override, and spectator/frame guards', () => {
  const desktopWin = { innerWidth: 1280, matchMedia: () => ({ matches: false }) };
  const phoneWin = { innerWidth: 390, matchMedia: (q) => ({ matches: q.includes('max-width') }) };
  const touchWin = { innerWidth: 1000, matchMedia: () => ({ matches: false }) };
  const touchDoc = { documentElement: { ontouchstart: null } };

  assert.equal(detectMobileEnvironment(desktopWin, { documentElement: {} }), false);
  assert.equal(detectMobileEnvironment(phoneWin, { documentElement: {} }), true);
  assert.equal(detectMobileEnvironment(touchWin, touchDoc), true);
  assert.equal(detectMobileEnvironment(desktopWin, touchDoc), false);

  assert.equal(isMobileControlsActive({}, 'player', { envIsMobile: false }), false);
  assert.equal(isMobileControlsActive({}, 'player', { envIsMobile: true }), true);
  assert.equal(isMobileControlsActive({ mobile_controls: 'on' }, 'player', { envIsMobile: false }), true);
  assert.equal(isMobileControlsActive({ mobile_controls: 'off' }, 'player', { envIsMobile: true }), false);

  // Spectators, framed windows, and ended sessions never see mobile controls.
  assert.equal(isMobileControlsActive({ mobile_controls: 'on' }, 'watch', { envIsMobile: true }), false);
  assert.equal(isMobileControlsActive({ mobile_controls: 'on' }, 'player', { envIsMobile: true, framed: true }), false);
  assert.equal(isMobileControlsActive({ mobile_controls: 'on' }, 'player', { envIsMobile: true, accessEnded: true }), false);

  assert.equal(nextMobileControlsMode('auto', false), 'on');
  assert.equal(nextMobileControlsMode('on', false), 'off');
  assert.equal(nextMobileControlsMode('off', false), 'on');
  assert.equal(nextMobileControlsMode('auto', true), 'off');
  assert.equal(nextMobileControlsMode('off', true), 'on');
});

test('mobile keyboard bar translates Backspace/Delete to Escape, preserves case, and respects sticky modifiers', () => {
  assert.deepEqual(translateMobileInputKeydown({ key: 'Backspace' }), { key: 'Escape', code: 'Escape' });
  assert.deepEqual(translateMobileInputKeydown({ key: 'Delete' }), { key: 'Escape', code: 'Escape' });
  assert.deepEqual(translateMobileInputKeydown({ key: 'Enter' }), { key: 'Enter', code: 'Enter' });
  assert.deepEqual(translateMobileInputKeydown({ key: 'ArrowUp' }), { key: 'ArrowUp', code: 'ArrowUp' });
  assert.deepEqual(translateMobileInputKeydown({ key: 'Tab', shiftKey: true }), {
    key: 'Tab',
    code: 'Tab',
    shiftKey: true,
  });
  assert.equal(translateMobileInputKeydown({ key: 'Process', isComposing: true }), null);
  assert.equal(translateMobileInputKeydown({ key: 'a', keyCode: 229 }), null);
  assert.equal(translateMobileInputKeydown({ key: 'v' }), null);

  assert.deepEqual(applyVirtualModifiers('V'), { key: 'V', code: 'KeyV', shiftKey: true, ctrlKey: false });
  assert.deepEqual(applyVirtualModifiers('v'), { key: 'v', code: 'KeyV', shiftKey: false, ctrlKey: false });
  assert.deepEqual(applyVirtualModifiers('c', { shift: true }), {
    key: 'C',
    code: 'KeyC',
    shiftKey: true,
    ctrlKey: false,
  });
  assert.deepEqual(applyVirtualModifiers('p', { ctrl: true }), {
    key: 'p',
    code: 'KeyP',
    shiftKey: false,
    ctrlKey: true,
  });
  assert.deepEqual(applyVirtualModifiers('<'), { key: '<', code: 'Comma', shiftKey: true, ctrlKey: false });
  assert.deepEqual(applyVirtualModifiers('^'), { key: '^', code: 'Digit6', shiftKey: true, ctrlKey: false });

  const h = makeFakeController();
  h.ctrl.update({ prefs: {}, role: 'player', lang: 'ko', snapshot: { map: true, mode: 'move' } });
  const input = h.els.mobileKbInput;
  const shiftBtn = h.els.mobileKbBar.findById('mobile-mod-shift');
  const ctrlBtn = h.els.mobileKbBar.findById('mobile-mod-ctrl');

  // Typing clears value and dispatches exact key case.
  input.value = 'V';
  input.emit('input', { isComposing: false });
  assert.equal(input.value, '');
  assert.deepEqual(h.keys.at(-1), { key: 'V', code: 'KeyV', shiftKey: true, ctrlKey: false, repeat: false });

  // Sticky Shift applies once and clears itself.
  shiftBtn.emit('click');
  assert.equal(shiftBtn.getAttribute('aria-pressed'), 'true');
  input.value = 'c';
  input.emit('input', { isComposing: false });
  assert.equal(shiftBtn.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(h.keys.at(-1), { key: 'C', code: 'KeyC', shiftKey: true, ctrlKey: false, repeat: false });

  // Sticky Ctrl applies once and clears itself.
  ctrlBtn.emit('click');
  assert.equal(ctrlBtn.getAttribute('aria-pressed'), 'true');
  input.value = 'm';
  input.emit('input', { isComposing: false });
  assert.equal(ctrlBtn.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(h.keys.at(-1), { key: 'm', code: 'KeyM', shiftKey: false, ctrlKey: true, repeat: false });

  // IME composition does not double-fire during input.
  input.emit('compositionstart');
  input.value = 'i';
  input.emit('input', { isComposing: true });
  assert.equal(h.keys.length, 3);
  input.emit('compositionend', { data: 'i' });
  assert.equal(h.keys.length, 4);
  assert.equal(h.keys.at(-1).key, 'i');

  // Backspace translates to Escape.
  const ev = input.emit('keydown', { key: 'Backspace' });
  assert.equal(ev.defaultPrevented, true);
  assert.equal(h.keys.at(-1).key, 'Escape');

  // Tap-again-to-blur closes keyboard when already focused.
  h.doc.activeElement = input;
  input.emit('pointerdown');
  input.emit('click');
  assert.equal(input.blurred, 1);
  assert.equal(isExternalInputFocused({ activeElement: input, body: h.doc.body }, input), false);
  assert.equal(
    isExternalInputFocused({ activeElement: new FakeEl('input'), body: h.doc.body }, input),
    true,
  );
});

test('buildMobileActionContext adapts to question, modal, vehicle, aim, look, and survival states', () => {
  const stairScene = {
    ids: ['t_stairs_up', 't_stairs_down', 't_floor'],
    player: { at: { x: 5, y: 5 } },
    cells: [
      { seen: 'shown', at: { x: 5, y: 5 }, terrain: { id: 0, glyph: '<' }, vehicle: { part: 0 } },
      { seen: 'shown', at: { x: 6, y: 5 }, terrain: { id: 2, glyph: '.' }, vehicle: { part: 0 } },
    ],
  };

  // Survival with stairs up + adjacent vehicle shows dynamic highlighted chips.
  const survival = buildMobileActionContext({ map: true, mode: 'move', scene: stairScene }, { lang: 'ko' });
  assert.equal(survival.context, 'survival');
  assert.equal(survival.actions[0].spec.key, '<');
  assert.equal(survival.actions[0].highlight, true);
  assert.equal(survival.actions[1].spec.key, '^');
  assert.equal(survival.actions[1].highlight, true);
  assert.equal(survival.actions.at(-1).localAction, 'toggle_action_menu');
  assert.equal(hasNearbyOrBoardedVehicle({ scene: stairScene }), true);

  // Vehicle driving with vehicle_stairs includes brake/coast/ctrl/exam/map/up/Esc.
  const vehStairScene = {
    ids: ['vehicle_stairs'],
    player: { at: { x: 2, y: 2 } },
    cells: [{ seen: 'shown', at: { x: 2, y: 2 }, vehicle: { part: 0 } }],
  };
  const driving = buildMobileActionContext(
    {
      map: true,
      mode: 'move',
      hud: { pace: { by: 'driving' }, vehicle_hud: { speed: 25 } },
      scene: vehStairScene,
    },
    { lang: 'ko' },
  );
  assert.equal(driving.context, 'vehicle');
  assert.deepEqual(
    driving.actions.map((a) => a.spec.key),
    [' ', '.', '^', 'e', 'm', '<', 'Escape'],
  );
  assert.equal(driving.actions[0].highlight, true);

  // Vehicle-controls modal also surfaces vehicle context with confirm.
  const vehMenu = buildMobileActionContext(
    { map: false, mode: 'panel', list: { id: 'vehicle-controls' } },
    { lang: 'en' },
  );
  assert.equal(vehMenu.context, 'vehicle');
  assert.equal(vehMenu.actions[0].spec.key, 'Enter');

  // Legacy CRT Vehicle console modal (mode === 'vehicle') surfaces board/engine/lights/coast/brake/Esc.
  const vehConsole = buildMobileActionContext(
    { map: false, mode: 'vehicle' },
    { lang: 'ko' },
  );
  assert.equal(vehConsole.context, 'vehicle');
  assert.deepEqual(
    vehConsole.actions.map((a) => a.spec.key),
    ['b', 'e', 'l', '.', '5', 'Escape'],
  );

  // Aiming context.
  const aim = buildMobileActionContext({ map: true, mode: 'aim', aim: { active: true } }, { lang: 'ko' });
  assert.equal(aim.context, 'aim');
  assert.deepEqual(
    aim.actions.map((a) => a.spec.key),
    ['f', 'a', 'c', 'p', 'Tab', 's', 'Escape'],
  );

  // Look context uses V (shiftKey: true) to match protocol.js detail binding.
  const look = buildMobileActionContext({ map: true, mode: 'panel', list: { id: 'look' } }, { lang: 'ko' });
  assert.equal(look.context, 'look');
  assert.deepEqual(
    look.actions.map((a) => a.spec.key),
    [';', 'e', 'V', '<', '>', 'Escape'],
  );

  // Local overlay / modal context.
  const modal = buildMobileActionContext({ map: false, mode: 'carried' }, { lang: 'ko' });
  assert.equal(modal.context, 'modal');
  assert.deepEqual(
    modal.actions.map((a) => a.spec.key),
    ['Enter', 'Escape', 'Tab', '[', ']', '/', ' '],
  );

  // Question prompt context.
  const q = buildMobileActionContext(
    { map: true, mode: 'move', question: { title: 'Quit?' } },
    { lang: 'ko' },
  );
  assert.equal(q.context, 'question');
  assert.deepEqual(
    q.actions.map((a) => a.spec.key),
    ['y', 'n', 'Escape'],
  );
});

test('dpad dispatches numpad in spatial modes, arrows/Enter in modals, and honors hold-to-repeat + dock/minimize', () => {
  const mapSnap = { map: true, mode: 'move', overmap_mini: { kind: 'scenario' } };
  const listSnap = { map: false, mode: 'carried', list: { id: 'inventory' } };

  assert.equal(isDpadSpatialMode(mapSnap, false), true);
  assert.equal(isDpadSpatialMode(mapSnap, true), false);
  assert.equal(isDpadSpatialMode(listSnap, false), false);
  assert.equal(isDpadSpatialMode({ map: true, mode: 'aim' }, false), true);
  assert.equal(isDpadSpatialMode({ map: true, mode: 'panel', list: { id: 'look' } }, false), true);

  assert.deepEqual(dpadKeySpec(9, mapSnap, false), { key: '9', code: 'Numpad9', location: 3 });
  assert.deepEqual(dpadKeySpec(8, listSnap, false), { key: 'ArrowUp', code: 'ArrowUp' });
  assert.deepEqual(dpadKeySpec(5, listSnap, false), { key: 'Enter', code: 'Enter' });

  // Verify diagonal numpad 9 integrates cleanly with translateDomKey on scenario maps.
  const translated = translateDomKey(dpadKeySpec(9, mapSnap, false), mapSnap, { keymap: 'bn' });
  assert.deepEqual(translated, { kind: 'command', command: { cmd: 'press', key: { char: '9' } } });

  let repeatAllowed = true;
  const h = makeFakeController({ canRepeat: () => repeatAllowed });
  h.ctrl.update({ prefs: {}, role: 'player', lang: 'ko', snapshot: mapSnap });

  const neBtn = h.els.mobileDpad.findByDigit('9');
  neBtn.emit('pointerdown', { pointerId: 1, pointerType: 'touch', button: 0 });
  assert.equal(h.keys.length, 1);
  assert.deepEqual(h.keys[0], { key: '9', code: 'Numpad9', location: 3, repeat: false });
  assert.equal(h.timeouts.size, 1);
  const [[delayId, delayJob]] = [...h.timeouts.entries()];
  assert.equal(delayJob.delay, DPAD_REPEAT_DELAY_MS);
  h.timeouts.delete(delayId);
  delayJob.fn();
  assert.equal(h.intervals.size, 1);
  const repeatJob = [...h.intervals.values()][0];
  assert.equal(repeatJob.delay, DPAD_REPEAT_INTERVAL_MS);
  repeatJob.fn();
  assert.equal(h.keys.length, 2);
  assert.equal(h.keys[1].repeat, true);

  // Respect unanswered cap gate while held.
  repeatAllowed = false;
  repeatJob.fn();
  assert.equal(h.keys.length, 2);

  // Stopping on blur / pointerup clears repeat timers immediately.
  h.win.emit('blur');
  assert.equal(h.intervals.size, 0);
  assert.equal(h.timeouts.size, 0);

  // Dock swap and minimize persist through onPrefsChange.
  h.els.mobileDpad.findById('mobile-dpad-dock').emit('click');
  assert.deepEqual(h.prefPatches.at(-1), { mobile_dock: 'left' });
  h.els.mobileDpad.findById('mobile-dpad-min-btn').emit('click');
  assert.deepEqual(h.prefPatches.at(-1), { mobile_minimized: true });
  h.els.mobileDpadMin.emit('click');
  assert.deepEqual(h.prefPatches.at(-1), { mobile_minimized: false });

  // Spectator hides everything including toggle buttons.
  h.ctrl.update({ prefs: { mobile_controls: 'on' }, role: 'watch', lang: 'ko', snapshot: mapSnap });
  assert.equal(h.els.mobileDock.hidden, true);
  assert.equal(h.els.mobileDpad.hidden, true);
  assert.equal(h.els.btnMobilePad.hidden, true);
  assert.equal(h.els.btnStripMobilePad.hidden, true);
});

test('mobile assets satisfy security rules and are wired into Dockerfile and vehicle layout test', () => {
  const html = fs.readFileSync(path.join(WEB_DIR, 'index.html'), 'utf8');
  assert.match(html, /<link\s+rel="stylesheet"\s+href="mobile\.css"\s*\/>/);
  assert.match(html, /id="mobile-dpad"/);
  assert.match(html, /id="mobile-action-bar"/);
  assert.match(html, /id="mobile-kb-input"/);
  assert.match(html, /id="btn-mobile-pad"/);
  assert.doesNotMatch(html, /<form\b/i);
  assert.doesNotMatch(html, /<style\b/i);
  const scripts = [...html.matchAll(/<script\b([^>]*)>/gi)];
  assert.equal(scripts.length, 1);

  const mobileSrc = fs.readFileSync(path.join(WEB_DIR, 'mobile.js'), 'utf8');
  assert.doesNotMatch(
    mobileSrc,
    /\.(?:innerHTML|outerHTML)\b|insertAdjacentHTML\s*\(|document\.write\s*\(|\beval\s*\(|new\s+Function\s*\(|localStorage|createElement\s*\(\s*['"]form['"]\s*\)/,
  );

  const dockerfile = fs.readFileSync(path.join(REPO_ROOT, 'Dockerfile'), 'utf8');
  assert.match(dockerfile, /crates\/crt\/web\/mobile\.css\s*\\/);
  assert.match(dockerfile, /crates\/crt\/web\/mobile\.js\s*\\/);

  const layoutScript = fs.readFileSync(path.join(REPO_ROOT, 'crates/scripts/web-bn-vehicle-layout.mjs'), 'utf8');
  assert.match(layoutScript, /'mobile\.css'/);
  assert.match(layoutScript, /'mobile\.js'/);
});


// The floating pad would cover the price column on a phone. Keep the
// cursor keys in the dock and put the pad back as soon as the trade closes.
test('a trade keeps both columns clear of the direction pad', () => {
  const h = makeFakeController();
  const update = snapshot => h.ctrl.update({ prefs: {}, role: 'player', lang: 'en', snapshot });
  const trade = { mode: 'community', map: false, trade: {} };
  update(trade);
  assert.equal(h.els.mobileDpad.hidden, true);
  assert.equal(h.els.mobileDpadMin.hidden, true);
  const keys = sheet => buildMobileActionContext({ ...trade, trade: sheet }).actions.map(a => a.spec.key);
  assert.deepEqual(keys({}), ['ArrowUp', 'ArrowDown', 'e', '=', ';', '/']);
  assert.deepEqual(keys({ category: true }), ['ArrowUp', 'ArrowDown', '=', ';', '/']);
  assert.deepEqual(keys({ info: {} }), ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown']);
  update({ mode: 'move', map: true });
  assert.equal(h.els.mobileDpad.hidden, false);
});

/// Keep the floating mobile D-pad and its minimized restore button below
/// viewport modals and overlay dialogs, hide them behind every overlay
/// backdrop, and constrain dialog cards clear of `--mobile-dock-h`.
test('mobile D-pad and dialog cards stay clear of modals and the dock', () => {
  const styleCss = fs.readFileSync(path.join(WEB_DIR, 'style.css'), 'utf8');
  const mobileCss = fs.readFileSync(path.join(WEB_DIR, 'mobile.css'), 'utf8');
  const zOf = (css, selector) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const block = css.match(new RegExp(`^${escaped}\\s*\\{[^}]*\\}`, 'm'));
    assert.ok(block, `missing rule for ${selector}`);
    const z = block[0].match(/z-index:\s*(\d+)/);
    assert.ok(z, `missing z-index in ${selector}`);
    return Number(z[1]);
  };
  const viewportModalZ = zOf(styleCss, '.viewport-modal');
  const slotOverlayZ = zOf(styleCss, '.overlay-backdrop');
  const questionOverlayZ = zOf(styleCss, '.overlay-top');
  const dpadZ = zOf(mobileCss, '.mobile-dpad');
  const dpadMinZ = zOf(mobileCss, '.mobile-dpad-min');
  const dockZ = zOf(mobileCss, '.mobile-dock');
  assert.ok(dpadZ < viewportModalZ, `dpad z=${dpadZ} must be < viewport-modal z=${viewportModalZ}`);
  assert.ok(dpadMinZ < viewportModalZ, `dpad-min z=${dpadMinZ} must be < viewport-modal z=${viewportModalZ}`);
  assert.ok(viewportModalZ < slotOverlayZ && slotOverlayZ < questionOverlayZ && questionOverlayZ < dockZ);
  assert.match(mobileCss, /\.app-shell:has\(~\s*\.overlay-backdrop:not\(\[hidden\]\)\)\s*:is\(\.mobile-dpad,\s*\.mobile-dpad-min\)/);
  assert.match(mobileCss, /\.app-shell\.has-mobile-controls\s*~\s*\.overlay-backdrop\s*>\s*\.dialog-card\s*\{[^}]*max-height:\s*calc\(100dvh\s*-\s*var\(--mobile-dock-h\)/);
});

// Evaluate top-level comma/paren-balanced CSS rules and media queries from
// style.css + mobile.css so landscape/portrait/desktop geometry regressions
// fail in pure Node without needing a browser.
function splitTopLevel(str, sep) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < str.length; i += 1) {
    const ch = str[i];
    if (ch === '(' || ch === '[') depth += 1;
    else if (ch === ')' || ch === ']') depth -= 1;
    else if (ch === sep && depth === 0) {
      parts.push(str.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(str.slice(start).trim());
  return parts.filter(Boolean);
}

function matchesMedia(query, { width, height, coarse }) {
  return splitTopLevel(query, ',').some((branch) => {
    const checks = [...branch.matchAll(/\(([^()]+)\)/g)].map((m) => m[1].trim());
    if (!checks.length) return true;
    return checks.every((feat) => {
      const [rawKey, rawVal] = feat.split(':').map((s) => s.trim());
      if (rawKey === 'max-width') return width <= Number.parseFloat(rawVal);
      if (rawKey === 'min-width') return width >= Number.parseFloat(rawVal);
      if (rawKey === 'max-height') return height <= Number.parseFloat(rawVal);
      if (rawKey === 'min-height') return height >= Number.parseFloat(rawVal);
      if (rawKey === 'orientation') return rawVal === 'landscape' ? width > height : height >= width;
      if (rawKey === 'pointer') return rawVal === 'coarse' ? coarse : !coarse;
      if (rawKey === 'hover') return rawVal === 'hover' ? !coarse : coarse;
      return false;
    });
  });
}

function parseCssRules(css, env, sourceOffset = 0) {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const rules = [];
  let order = sourceOffset;
  function walk(text, active) {
    let i = 0;
    while (i < text.length) {
      while (i < text.length && /\s/.test(text[i])) i += 1;
      if (i >= text.length) break;
      const start = i;
      while (i < text.length && text[i] !== '{' && text[i] !== ';') i += 1;
      if (i >= text.length || text[i] === ';') {
        i += 1;
        continue;
      }
      const prelude = text.slice(start, i).trim();
      let depth = 1;
      const bodyStart = i + 1;
      i += 1;
      while (i < text.length && depth > 0) {
        if (text[i] === '{') depth += 1;
        else if (text[i] === '}') depth -= 1;
        i += 1;
      }
      const body = text.slice(bodyStart, i - 1);
      if (prelude.startsWith('@media')) {
        const cond = prelude.slice('@media'.length).trim();
        walk(body, active && matchesMedia(cond, env));
      } else if (prelude.startsWith('@')) {
        continue;
      } else if (active) {
        const decls = {};
        for (const stmt of body.split(';')) {
          const colon = stmt.indexOf(':');
          if (colon === -1) continue;
          const prop = stmt.slice(0, colon).trim();
          const val = stmt.slice(colon + 1).trim();
          if (!prop || !val) continue;
          if (prop === 'inset') {
            const toks = splitTopLevel(val, ' ').filter(Boolean);
            const [t, r = t, b = t, l = r] = toks;
            decls.top = t;
            decls.right = r;
            decls.bottom = b;
            decls.left = l;
          } else {
            decls[prop] = val;
          }
        }
        for (const sel of splitTopLevel(prelude, ',')) {
          rules.push({ selector: sel, decls, order: order++ });
        }
      }
    }
  }
  walk(clean, true);
  return { rules, nextOrder: order };
}

function selectorSpecificity(sel) {
  let ids = 0;
  let cls = 0;
  let tags = 0;
  const reduced = sel.replace(/:is\(([^()]*)\)/g, (_, inner) => {
    let best = [0, 0, 0];
    for (const arg of splitTopLevel(inner, ',')) {
      const sp = selectorSpecificity(arg);
      if (sp[0] > best[0] || (sp[0] === best[0] && (sp[1] > best[1] || (sp[1] === best[1] && sp[2] > best[2])))) {
        best = sp;
      }
    }
    ids += best[0];
    cls += best[1];
    tags += best[2];
    return '';
  });
  for (const part of reduced.replace(/[>~+]/g, ' ').split(/\s+/).filter(Boolean)) {
    const withoutAttrs = part.replace(/\[[^\]]+\]/g, () => {
      cls += 1;
      return '';
    });
    ids += (withoutAttrs.match(/#[a-zA-Z0-9_-]+/g) ?? []).length;
    cls += (withoutAttrs.match(/\.[a-zA-Z0-9_-]+/g) ?? []).length;
    const tag = withoutAttrs.match(/^[a-zA-Z][a-zA-Z0-9-]*/);
    if (tag) tags += 1;
  }
  return [ids, cls, tags];
}

function cmpSpec(a, b) {
  for (let i = 0; i < 3; i += 1) {
    if (a[i] !== b[i]) return a[i] - b[i];
  }
  return 0;
}

function matchesCenteredModalSelector(sel, { panel, uilist, hasMobileControls }) {
  if (/:has\(|:not\(|data-frame=|data-nearby=/.test(sel)) return false;
  const parts = splitTopLevel(sel, ' ').filter(Boolean);
  const subject = parts.at(-1);
  if (!subject || !subject.startsWith('.viewport-modal')) return false;
  const ancestors = parts.slice(0, -1);
  for (const anc of ancestors) {
    if (anc === '.app-shell') continue;
    if (anc === '.app-shell.has-mobile-controls' || anc === '.has-mobile-controls') {
      if (!hasMobileControls) return false;
      continue;
    }
    return false;
  }
  let rest = subject.slice('.viewport-modal'.length);
  const isMatch = rest.match(/:is\(([^()]+)\)/);
  if (isMatch) {
    const opts = splitTopLevel(isMatch[1], ',');
    const matched = opts.some((opt) => opt === `[data-panel="${panel}"]`);
    if (!matched) return false;
    rest = rest.replace(isMatch[0], '');
  }
  for (const attr of [...rest.matchAll(/\[([^=\]]+)="([^"]+)"\]/g)]) {
    if (attr[1] === 'data-panel' && attr[2] !== panel) return false;
    if (attr[1] === 'data-uilist' && attr[2] !== String(uilist)) return false;
    if (attr[1] !== 'data-panel' && attr[1] !== 'data-uilist') return false;
    rest = rest.replace(attr[0], '');
  }
  return rest.trim() === '';
}

function evalCssLength(expr, { pctBase, dvhPx, dockH }) {
  if (expr === 'auto' || expr === 'none') return expr;
  const substituted = expr
    .replace(/env\([^,]+,\s*([^)]+)\)/g, '$1')
    .replace(/var\(--mobile-dock-h(?:,\s*[^)]+)?\)/g, `${dockH}px`)
    .replace(/calc\(/g, '(')
    .replace(/(-?\d+(?:\.\d+)?)dvh\b/g, (_, n) => String((Number(n) / 100) * dvhPx))
    .replace(/(-?\d+(?:\.\d+)?)vh\b/g, (_, n) => String((Number(n) / 100) * dvhPx))
    .replace(/(-?\d+(?:\.\d+)?)%/g, (_, n) => String((Number(n) / 100) * pctBase))
    .replace(/(-?\d+(?:\.\d+)?)px\b/g, '$1');
  if (!/^[\d.+\-*/()\s]+$/.test(substituted)) {
    throw new Error(`Unsupported CSS length expression: ${expr} -> ${substituted}`);
  }
  const tokens = substituted.match(/\d+(?:\.\d+)?|[+\-*/()]/g);
  let pos = 0;
  function parseExpr() {
    let val = parseTerm();
    while (tokens[pos] === '+' || tokens[pos] === '-') {
      const op = tokens[pos++];
      const rhs = parseTerm();
      val = op === '+' ? val + rhs : val - rhs;
    }
    return val;
  }
  function parseTerm() {
    let val = parseFactor();
    while (tokens[pos] === '*' || tokens[pos] === '/') {
      const op = tokens[pos++];
      const rhs = parseFactor();
      val = op === '*' ? val * rhs : val / rhs;
    }
    return val;
  }
  function parseFactor() {
    if (tokens[pos] === '(') {
      pos += 1;
      const val = parseExpr();
      assert.equal(tokens[pos++], ')');
      return val;
    }
    if (tokens[pos] === '-') {
      pos += 1;
      return -parseFactor();
    }
    return Number(tokens[pos++]);
  }
  const out = parseExpr();
  assert.equal(pos, tokens.length);
  return out;
}

function resolveModalGeometry(styleCss, mobileCss, { width, height, coarse, hasMobileControls, panel, uilist = true }) {
  const env = { width, height, coarse };
  const s1 = parseCssRules(styleCss, env, 0);
  const s2 = parseCssRules(mobileCss, env, s1.nextOrder);
  const allRules = [...s1.rules, ...s2.rules];

  let dockHExpr = '0px';
  for (const r of allRules) {
    if (r.decls['--mobile-dock-h'] === undefined) continue;
    if (r.selector === 'body') dockHExpr = r.decls['--mobile-dock-h'];
    if (r.selector === 'body:has(> .app-shell.has-mobile-controls)' && hasMobileControls) {
      dockHExpr = r.decls['--mobile-dock-h'];
    }
  }
  const dockH = evalCssLength(dockHExpr, { pctBase: height, dvhPx: height, dockH: 0 });

  const matched = allRules
    .filter((r) => matchesCenteredModalSelector(r.selector, { panel, uilist, hasMobileControls }))
    .map((r) => ({ ...r, spec: selectorSpecificity(r.selector) }))
    .sort((a, b) => cmpSpec(a.spec, b.spec) || a.order - b.order);

  const computed = {};
  for (const r of matched) Object.assign(computed, r.decls);

  const pctBase = computed.position === 'fixed' ? height : height - (hasMobileControls ? dockH : 0);
  const topPx = evalCssLength(computed.top, { pctBase, dvhPx: height, dockH });
  const maxHeightPx = evalCssLength(computed['max-height'], { pctBase, dvhPx: height, dockH });
  const bottomVal = evalCssLength(computed.bottom, { pctBase, dvhPx: height, dockH });
  return { computed, dockH, dockTop: hasMobileControls ? height - dockH : height, topPx, maxHeightPx, bottomVal };
}

/// Wait (`|` -> `w`), Set Alarm (`|` -> `a`), sleep, sleep-question, and
/// interrupted modals render in `#list-modal` and become `position: fixed`
/// below 680px. Cap and center them inside the usable height above
/// `#mobile-dock` on landscape/portrait mobile viewports while preserving
/// desktop layout and PR #607's mobile-dock layering.
test('wait and alarm modals keep footer and bottom rows above #mobile-dock on landscape viewports', (t) => {
  const styleCss = fs.readFileSync(path.join(WEB_DIR, 'style.css'), 'utf8');
  const mobileCss = fs.readFileSync(path.join(WEB_DIR, 'mobile.css'), 'utf8');

  // Verify both Wait a while and Set alarm render #list-modal[data-panel="wait"]
  // with a scrollable .list-scroll-wrap and a pinned .modal-footer.
  const prevDoc = globalThis.document;
  globalThis.document = {
    createElement: (tag) => new FakeEl(tag),
    createDocumentFragment: () => new FakeEl('fragment'),
    activeElement: null,
  };
  t.after(() => {
    if (prevDoc === undefined) delete globalThis.document;
    else globalThis.document = prevDoc;
  });
  const findByClass = (root, cls) => {
    const out = [];
    const walk = (n) => {
      if (String(n.className).split(/\s+/).includes(cls)) out.push(n);
      for (const c of n.children ?? []) walk(c);
    };
    walk(root);
    return out;
  };
  for (const [label, rows] of [
    ['wait', ['1', '2', '3', '4', '5', '6', 'c', 'd', 'n', 'k', 'm', 'W']],
    ['alarm', ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'd', 'n', 'k', 'm']],
  ]) {
    const listModal = new FakeEl('div', 'list-modal');
    const cursorBanner = new FakeEl('div', 'cursor-banner');
    renderListModal(
      listModal,
      cursorBanner,
      {
        mode: 'panel',
        map: false,
        overmap_mini: { kind: 'scenario' },
        list: {
          id: 'wait',
          title: label === 'wait' ? 'Wait' : 'Set alarm',
          rows: rows.map((k, i) => ({
            id: i + 1,
            enabled: true,
            selected: i === 0,
            cells: [k, `${label} ${k}`],
            command: { cmd: 'choose', panel: 'wait', row: i + 1, action: '.' },
          })),
        },
      },
      'player',
      'en',
      { keymap: 'bn', onCommand() {}, onBack() {}, onEditSubmit() {} },
    );
    assert.equal(listModal.dataset.panel, 'wait', `${label} modal must set data-panel="wait"`);
    assert.equal(findByClass(listModal, 'list-scroll-wrap').length, 1);
    assert.equal(findByClass(listModal, 'list-row').length, rows.length);
    assert.equal(findByClass(listModal, 'modal-footer').length, 1);
  }

  // Confirm flex shrink/scroll rules keep .modal-footer pinned and .list-scroll-wrap scrollable.
  assert.match(styleCss, /\.list-split-body\s*\{[^}]*min-height:\s*0;[^}]*overflow:\s*hidden;/);
  assert.match(styleCss, /\.list-scroll-wrap\s*\{[^}]*overflow-y:\s*auto;\s*min-height:\s*0;/);
  assert.match(styleCss, /\.modal-footer,\s*\.bn-legend-bar\s*\{[^}]*flex-shrink:\s*0;/);

  // Landscape viewports with mobile controls active: Wait (12 rows, ~430px),
  // Alarm (14 rows, ~486px), short Wait (2 rows, ~150px), and interrupted/sleep
  // prompts (~274px) must all stay cleanly above #mobile-dock with bottom: auto.
  for (const vp of [
    { width: 568, height: 320, coarse: true },
    { width: 568, height: 320, coarse: false },
    { width: 640, height: 360, coarse: true },
    { width: 568, height: 300, coarse: true },
  ]) {
    for (const panel of ['wait', 'sleep', 'sleep-question', 'interrupted']) {
      const geo = resolveModalGeometry(styleCss, mobileCss, { ...vp, hasMobileControls: true, panel });
      assert.equal(geo.computed.position, 'fixed');
      assert.equal(geo.dockH, 76, `expected compact landscape dock height at ${vp.width}x${vp.height}`);
      assert.ok(
        geo.maxHeightPx <= geo.dockTop,
        `${panel} max-height ${geo.maxHeightPx} exceeds dock top ${geo.dockTop} at ${vp.width}x${vp.height}`,
      );
      for (const intrinsicH of [150, 274, 430, 486]) {
        const renderedH = Math.min(intrinsicH, geo.maxHeightPx);
        const modalTop = geo.topPx - renderedH / 2;
        const modalBottom = geo.topPx + renderedH / 2;
        assert.ok(modalTop >= 0, `${panel} (h=${intrinsicH}) clips above top (${modalTop}) at ${vp.width}x${vp.height}`);
        assert.ok(
          modalBottom <= geo.dockTop,
          `${panel} (h=${intrinsicH}) bottom ${modalBottom} overlaps #mobile-dock top ${geo.dockTop} at ${vp.width}x${vp.height}`,
        );
      }
      assert.equal(geo.bottomVal, 'auto', `${panel} at ${vp.width}x${vp.height} must clear mobile.css bottom`);
    }
  }

  // Portrait phone (320x568): a 430px wait list must stay above the 84px dock (484px).
  const portrait = resolveModalGeometry(styleCss, mobileCss, {
    width: 320,
    height: 568,
    coarse: true,
    hasMobileControls: true,
    panel: 'wait',
  });
  assert.equal(portrait.dockH, 84);
  assert.equal(portrait.bottomVal, 'auto');
  assert.ok(portrait.topPx + Math.min(430, portrait.maxHeightPx) / 2 <= portrait.dockTop);

  // Wider landscape phone (>680px, e.g. 844x390): stays position: absolute inside
  // .viewport-pane (which already subtracts --mobile-dock-h) without double subtraction.
  const wideLandscape = resolveModalGeometry(styleCss, mobileCss, {
    width: 844,
    height: 390,
    coarse: true,
    hasMobileControls: true,
    panel: 'wait',
  });
  assert.equal(wideLandscape.computed.position, 'absolute');
  assert.equal(wideLandscape.maxHeightPx, 390 - 76);

  // Spectator / dock hidden at 568x320 still uses the full 320px viewport.
  const watchLandscape = resolveModalGeometry(styleCss, mobileCss, {
    width: 568,
    height: 320,
    coarse: true,
    hasMobileControls: false,
    panel: 'wait',
  });
  assert.equal(watchLandscape.dockH, 0);
  assert.equal(watchLandscape.maxHeightPx, 320);

  // Desktop 1280x800 layout stays untouched: position: absolute inside #viewport-pane.
  const desktop = resolveModalGeometry(styleCss, mobileCss, {
    width: 1280,
    height: 800,
    coarse: false,
    hasMobileControls: false,
    panel: 'wait',
    uilist: true,
  });
  assert.equal(desktop.computed.position, 'absolute');
  assert.equal(desktop.topPx, 400);
  assert.equal(desktop.maxHeightPx, 800 - 32);
});
