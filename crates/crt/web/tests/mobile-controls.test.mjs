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
