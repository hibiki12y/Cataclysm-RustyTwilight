import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { renderScreenModal } from '../panels.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, '..');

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

function parseActiveRules(css, env, offset = 0) {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const rules = [];
  let order = offset;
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
        walk(body, active && matchesMedia(prelude.slice('@media'.length).trim(), env));
      } else if (prelude.startsWith('@')) {
        continue;
      } else if (active) {
        const decls = {};
        for (const stmt of body.split(';')) {
          const colon = stmt.indexOf(':');
          if (colon === -1) continue;
          const prop = stmt.slice(0, colon).trim();
          const val = stmt.slice(colon + 1).trim();
          if (prop && val) decls[prop] = val;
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

function specificity(sel) {
  let ids = 0;
  let cls = 0;
  let tags = 0;
  const reduced = sel.replace(/:(?:is|has|not)\(([^()]*)\)/g, (full, inner) => {
    let best = [0, 0, 0];
    for (const arg of splitTopLevel(inner, ',')) {
      const sp = specificity(arg);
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
    if (/^[a-zA-Z][a-zA-Z0-9-]*/.test(withoutAttrs)) tags += 1;
  }
  return [ids, cls, tags];
}

function resolveProps(allRules, matchingSelectors) {
  const allowed = new Set(matchingSelectors);
  const matched = allRules
    .filter((r) => allowed.has(r.selector))
    .map((r) => ({ ...r, spec: specificity(r.selector) }))
    .sort((a, b) => (a.spec[0] - b.spec[0]) || (a.spec[1] - b.spec[1]) || (a.spec[2] - b.spec[2]) || (a.order - b.order));
  const out = {};
  for (const r of matched) Object.assign(out, r.decls);
  return out;
}

function px(val, fallback = 0) {
  const m = String(val ?? '').match(/(-?\d+(?:\.\d+)?)px/);
  return m ? Number(m[1]) : fallback;
}

/// Overmap zoom controls (`.om-controls`) and note/action buttons
/// (`.om-note-tools`) must stay inside the visible `.overmap-legend` above the
/// `.scenario-controls` footer on short landscape (`568x300`, `568x320`,
/// `640x360`) and narrow portrait (`320x568`) viewports without altering
/// desktop (`1280x800`) or search-results layout.
test('overmap controls and note tools fit above scenario-controls footer on compact viewports', (t) => {
  const styleCss = fs.readFileSync(path.join(WEB_DIR, 'style.css'), 'utf8');
  const mobileCss = fs.readFileSync(path.join(WEB_DIR, 'mobile.css'), 'utf8');

  // Verify production renderScreenModal emits all 15 .om-controls buttons,
  // .om-note-tools buttons (incl. / Search, E Explored, P Path, c Waypoint),
  // and the .scenario-controls footer inside #screen-modal.
  const prevDoc = globalThis.document;
  const makeNode = (tag = 'div') => ({
    tagName: tag.toUpperCase(),
    className: '',
    children: [],
    dataset: {},
    attributes: {},
    hidden: false,
    disabled: false,
    _text: '',
    get childElementCount() { return this.children.length; },
    get textContent() { return this._text || this.children.map((c) => c.textContent).join(''); },
    set textContent(v) { this.children = []; this._text = String(v); },
    appendChild(c) { this.children.push(c); return c; },
    setAttribute(k, v) { this.attributes[k] = String(v); },
    addEventListener() {},
    querySelector() { return null; },
  });
  globalThis.document = {
    createElement: makeNode,
    createDocumentFragment: () => makeNode('fragment'),
  };
  t.after(() => {
    if (prevDoc === undefined) delete globalThis.document;
    else globalThis.document = prevDoc;
  });
  const findAll = (root, cls) => {
    const out = [];
    const walk = (n) => {
      if (String(n.className).split(/\s+/).includes(cls)) out.push(n);
      for (const c of n.children ?? []) walk(c);
    };
    walk(root);
    return out;
  };
  const modal = makeNode('div');
  const grid = Array.from({ length: 29 }, () => ({ line: [{ text: '#'.repeat(63), fg: 8 }] }));
  grid[0] = { selected: true, line: [{ text: '>' + '#'.repeat(62), fg: 15 }, { text: '   ' }, { text: '>', fg: 15 }, { text: ' Evac shelter' }] };
  grid[14] = { line: [{ text: '#'.repeat(31), fg: 8 }, { text: '#', fg: 15, bg: 4 }, { text: '#'.repeat(31), fg: 8 }] };
  renderScreenModal(
    modal,
    {
      mode: 'overmap',
      map: false,
      overmap_mini: { kind: 'scenario', width: 9, height: 9 },
      hud: { place: { label: 'Evac shelter', zone: 'bn/start', x: 10, y: 12, z: 0 }, env: { weather: 'Clear' } },
      screen: {
        title: [{ text: ' CATACLYSM  RUSTY TWILIGHT' }],
        body: [
          { line: [{ text: 'OVERMAP  (10,12) Z0  Evac shelter', fg: 221 }] },
          ...grid,
          { line: [{ text: 'm / Esc close  Arrows pan  0 center  f fast  < > floor' }] },
        ],
      },
      map_notes: { center: [10, 12, 0], player: [10, 12, 0], entries: [], explored: [], path: [], waypoint: null },
      navigation: [{ key: 'm', label: 'Close', pick: { cmd: 'key', key: 'm' } }],
    },
    'player',
    'en',
    { keymap: 'bn', onCommand() {}, onBack() {} },
  );
  const [controls] = findAll(modal, 'om-controls');
  const [tools] = findAll(modal, 'om-note-tools');
  assert.ok(controls && tools && findAll(modal, 'scenario-controls').length === 1);
  assert.equal(controls.children.length, 15);
  assert.deepEqual(controls.children.slice(-3).map((b) => b.textContent), ['−', 'Z0', '+']);
  assert.deepEqual(tools.children.slice(-4).map((b) => b.textContent), ['/ Search', 'E Explored', 'P Path', 'c Waypoint']);

  // Check computed overmap legend layout geometry across compact viewports.
  for (const vp of [
    { width: 568, height: 300, coarse: false, dockH: 76 },
    { width: 568, height: 300, coarse: true, dockH: 76 },
    { width: 568, height: 320, coarse: true, dockH: 76 },
    { width: 640, height: 360, coarse: true, dockH: 76 },
    { width: 320, height: 568, coarse: true, dockH: 84 },
  ]) {
    const s1 = parseActiveRules(styleCss, vp, 0);
    const s2 = parseActiveRules(mobileCss, vp, s1.nextOrder);
    const all = [...s1.rules, ...s2.rules];

    const legend = resolveProps(all, ['.overmap-legend', '.scenario-chart .overmap-legend']);
    assert.equal(legend.display, 'grid', `${vp.width}x${vp.height} legend must use compact 2-column grid`);

    const footerCtrl = resolveProps(all, [
      '.scenario-controls',
      '.viewport-modal:has(> .scenario-chart) .scenario-controls',
    ]);
    assert.equal(
      footerCtrl['flex-wrap'],
      'nowrap',
      `${vp.width}x${vp.height} overmap footer must stay on one scrollable row`,
    );

    const footerBtn = resolveProps(all, [
      '.viewport-modal .modal-footer button',
      '.viewport-modal:has(> .scenario-chart) .modal-footer button',
    ]);
    const footerBtnH = px(footerBtn['min-height'], 24);
    assert.ok(footerBtnH <= 28, `${vp.width}x${vp.height} overmap footer button height ${footerBtnH} too tall`);

    const loc = resolveProps(all, [
      '.scenario-chart .om-location',
      '.scenario-chart .overmap-legend:has(.om-controls) .om-location',
    ]);
    assert.equal(
      loc['grid-column'],
      '1 / -1',
      `${vp.width}x${vp.height} .om-location must span full legend width above controls and tools`,
    );
    assert.equal(loc.display, 'flex', `${vp.width}x${vp.height} .om-location must flex-wrap compactly`);

    const ctrlBtn = resolveProps(all, ['.om-control', '.scenario-chart .om-control']);
    const toolBtn = resolveProps(all, ['.om-note-tools .control-btn', '.scenario-chart .om-note-tools .control-btn']);
    const ctrlBtnH = px(ctrlBtn['min-height'], 28);
    const toolBtnH = px(toolBtn['min-height'], 26);

    const modalH = vp.height - vp.dockH;
    const modalChrome = vp.height <= 460 ? 9 : 16;
    const headerH = vp.height <= 460 ? 20 : 23;
    const footerH = footerBtnH + 6;
    const splitH = modalH - modalChrome - headerH - footerH - 4;
    const legendH = vp.width <= 500 ? Math.min(Math.floor(splitH * 0.45), 240) : splitH;
    const locationH = 30;
    const controlsH = 5 * ctrlBtnH + 4 * 2;
    const toolsH = 4 * toolBtnH + 3 * 2;

    assert.ok(
      locationH + 2 + controlsH <= legendH,
      `${vp.width}x${vp.height}: .om-controls (${locationH + 2 + controlsH}px) overflows legend (${legendH}px)`,
    );
    assert.ok(
      locationH + 2 + toolsH <= legendH,
      `${vp.width}x${vp.height}: .om-note-tools (${locationH + 2 + toolsH}px) overflows legend (${legendH}px)`,
    );
  }

  // Desktop 1280x800 must stay untouched (flex column legend, wrapped footer).
  const desk = { width: 1280, height: 800, coarse: false };
  const d1 = parseActiveRules(styleCss, desk, 0);
  const d2 = parseActiveRules(mobileCss, desk, d1.nextOrder);
  const deskAll = [...d1.rules, ...d2.rules];
  const deskLegend = resolveProps(deskAll, ['.overmap-legend', '.scenario-chart .overmap-legend']);
  assert.equal(deskLegend.display, 'flex');

  // Preserve search-results grid placement and bn-inventory portrait legend rule.
  assert.match(styleCss, /\.scenario-chart \.overmap-legend:has\(\.om-search-results\) \.om-location \{ grid-column: 1; \}/);
  assert.match(styleCss, /\.scenario-chart \.om-note-tools:has\(\.om-search-results\) \{ grid-area: 1 \/ 2; \}/);
});
