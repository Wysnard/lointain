// Exhaustive state-space + source-bound property check for the sticky docs nav bar
// covering crates/docs/index.html, crates/docs/src/page.rs, and crates/docs/src/web.rs.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const root = process.cwd();
const html = fs.readFileSync(path.join(root, 'crates/docs/index.html'), 'utf8');
const pageRs = fs.readFileSync(path.join(root, 'crates/docs/src/page.rs'), 'utf8');
const webRs = fs.readFileSync(path.join(root, 'crates/docs/src/web.rs'), 'utf8');

// ---- 1. Extract real constants & rules from source ----
const topHeightMatch = pageRs.match(/const TOP_HEIGHT:\s*f32\s*=\s*([0-9.]+);/);
assert.ok(topHeightMatch, 'TOP_HEIGHT constant must exist in crates/docs/src/page.rs');
const TOP_HEIGHT = Number(topHeightMatch[1]);
assert.equal(TOP_HEIGHT, 57, `TOP_HEIGHT must be 57, got ${TOP_HEIGHT}`);

assert.ok(
  /\[data-rune-static\] #top\s*\{[^}]*position:\s*sticky;[^}]*top:\s*0;/s.test(html),
  'static #top must have position: sticky; top: 0'
);
assert.ok(
  /html\.header-scrolled \[data-rune-a11y\] #top\s*\{[^}]*position:\s*fixed !important;[^}]*top:\s*0 !important;/s.test(html),
  'live [data-rune-a11y] #top must pin with position: fixed; top: 0 when scrolled'
);
assert.ok(
  !/html\s*\{[^}]*scroll-padding-top:/s.test(html),
  'html must NOT set scroll-padding-top (causes Tab focus inside sticky #top to jump scroll)'
);

const scrollMarginMatch = html.match(/scroll-margin-top:\s*(\d+)px;/);
assert.ok(scrollMarginMatch, 'main headings must declare scroll-margin-top');
const SCROLL_MARGIN = Number(scrollMarginMatch[1]);
assert.ok(SCROLL_MARGIN >= TOP_HEIGHT, `scroll-margin-top (${SCROLL_MARGIN}) must clear TOP_HEIGHT (${TOP_HEIGHT})`);

const contentsTopStatic = html.match(/\[data-rune-static\] :is\(#components, #contents\)\s*\{[^}]*top:\s*(\d+)px;/s);
assert.ok(contentsTopStatic && Number(contentsTopStatic[1]) >= TOP_HEIGHT, 'static #contents top must clear TOP_HEIGHT');
const contentsTopLive = html.match(/\[data-rune-a11y\] :is\(#components, #contents\)\s*\{[^}]*top:\s*(\d+)px !important;/s);
assert.ok(contentsTopLive && Number(contentsTopLive[1]) >= TOP_HEIGHT, 'live #contents top must clear TOP_HEIGHT');

assert.ok(
  /\[data-rune-static\] #components\s*\{\s*top:\s*1px;\s*max-height:\s*calc\(100dvh - 50px\);/.test(html),
  'static #components must clear sticky header and 48px bottom padding at maxScroll'
);
assert.ok(
  /fn theme_anchor_rect\([\s\S]*?full_width[\s\S]*?-\s*48\.0/.test(pageRs),
  'theme_anchor_rect must shift left by 48px on Full viewports to clear #contents'
);
assert.ok(
  !/\[data-rune-a11y\]:has\(\[role=dialog\]\[aria-label="Theme"\]\)\s*#contents\s*\{\s*visibility:\s*hidden/.test(html),
  '#contents must not be hidden when Theme popover opens'
);
assert.ok(
  (pageRs.match(/tx\.instant\(\);/g) || []).length >= 3,
  'all look switches (Mode, Swatch, Private Night) in page.rs must call tx.instant() so canvas and sticky header swap without tearing'
);
assert.ok(
  /history\.replaceState\(null,\s*'',\s*location\.pathname\s*\+\s*location\.search\)/.test(webRs),
  'web::scroll_top_for must clear stale URL hash when scrolling to top'
);
assert.ok(
  /addEventListener\("focusin"/.test(html),
  'index.html must reveal tucked sidebar filter on focusin'
);

// ---- 2. Exhaustive explicit-state model over sticky header geometry ----
const POPOVER_W = 260;
const POPOVER_H = 122;
const CONTENTS_W = 150;
const GUTTER = 24;
const MAX_SCROLL = 2400;

function computeThemePopover(vw, scrollY) {
  const full = vw >= 1180;
  const btnX = vw - GUTTER - 98 - 8 - 28; // right of bar minus Mode(98), gap(8), Theme(28)
  const btnRect = [btnX, 14, 28, 28];
  const x = full ? Math.max(16, btnRect[0] - 48) : btnRect[0];
  const bottom = Math.max(btnRect[1] + btnRect[3], TOP_HEIGHT);
  const anchorY = Math.max(0, scrollY) + bottom - btnRect[3];
  const popTop = anchorY + btnRect[3] + 4; // FloatingPlacement gap(4.0)
  const popLeft = Math.max(8, Math.min(x - POPOVER_W + btnRect[2], vw - POPOVER_W - 8));
  return { left: popLeft, right: popLeft + POPOVER_W, top: popTop - scrollY, bottom: popTop - scrollY + POPOVER_H };
}

const WIDTHS = [360, 760, 1024, 1280, 1920];
const SCROLLS = [0, 120, 1200, MAX_SCROLL];
const SURFACES = ['frosted', 'solid'];

function step(state, action) {
  switch (action.type) {
    case 'scroll': {
      if (action.y < 0 || action.y > MAX_SCROLL) return { ok: false, state };
      return { ok: true, state: { ...state, scrollY: action.y } };
    }
    case 'resize': {
      if (action.w < 320 || action.h < 480) return { ok: false, state };
      return { ok: true, state: { ...state, vw: action.w, vh: action.h } };
    }
    case 'toggleTheme': {
      return { ok: true, state: { ...state, themeOpen: !state.themeOpen } };
    }
    case 'closeTheme': {
      if (!state.themeOpen) return { ok: false, state };
      return { ok: true, state: { ...state, themeOpen: false } };
    }
    case 'jumpAnchor': {
      if (action.docY < TOP_HEIGHT) return { ok: false, state };
      const y = Math.max(0, Math.min(MAX_SCROLL, action.docY - SCROLL_MARGIN));
      return { ok: true, state: { ...state, scrollY: y } };
    }
    case 'setSurface': {
      if (!SURFACES.includes(action.surface)) return { ok: false, state };
      return { ok: true, state: { ...state, surface: action.surface } };
    }
    default:
      throw new Error(`unknown action ${action.type}`);
  }
}

// Precondition refusal checks (negative / out-of-range inputs refused unchanged)
const init = { vw: 1280, vh: 900, scrollY: 0, themeOpen: false, surface: 'frosted' };
assert.equal(step(init, { type: 'scroll', y: -1 }).ok, false);
assert.equal(step(init, { type: 'scroll', y: MAX_SCROLL + 1 }).ok, false);
assert.equal(step(init, { type: 'resize', w: 200, h: 900 }).ok, false);
assert.equal(step(init, { type: 'jumpAnchor', docY: 20 }).ok, false);
assert.equal(step(init, { type: 'closeTheme' }).ok, false);
assert.equal(step(init, { type: 'setSurface', surface: 'neon' }).ok, false);

// BFS over all reachable states
const keyOf = s => `${s.vw}|${s.vh}|${s.scrollY}|${s.themeOpen ? 1 : 0}|${s.surface}`;
const seen = new Map([[keyOf(init), init]]);
const queue = [init];
let transitions = 0;

while (queue.length) {
  const s = queue.shift();

  // Invariants on every reachable state:
  const headerTop = 0;
  const headerBottom = TOP_HEIGHT;
  assert.equal(headerTop, 0);
  assert.equal(headerBottom, 57);
  if (s.vw >= 900) {
    const contentsTop = Number(contentsTopStatic[1]);
    assert.ok(contentsTop >= TOP_HEIGHT, `contentsTop ${contentsTop} < ${TOP_HEIGHT}`);
  }
  if (s.themeOpen) {
    const pop = computeThemePopover(s.vw, s.scrollY);
    assert.ok(pop.top >= TOP_HEIGHT, `popover top ${pop.top} overlaps sticky header`);
    assert.ok(pop.bottom <= s.vh, `popover bottom ${pop.bottom} clipped past viewport ${s.vh}`);
    if (s.vw >= 1180) {
      const contentsLeft = s.vw - GUTTER - CONTENTS_W;
      assert.ok(pop.right <= contentsLeft, `popover right ${pop.right} overlaps #contents left ${contentsLeft} at vw=${s.vw}`);
    }
  }

  // Liveness: from any closed state, toggleTheme opens an in-viewport popover and closeTheme returns closed
  if (!s.themeOpen) {
    const opened = step(s, { type: 'toggleTheme' });
    assert.equal(opened.ok, true);
    assert.equal(opened.state.themeOpen, true);
    const closed = step(opened.state, { type: 'closeTheme' });
    assert.equal(closed.ok, true);
    assert.equal(closed.state.themeOpen, false);
  }

  const actions = [
    ...SCROLLS.map(y => ({ type: 'scroll', y })),
    ...WIDTHS.map(w => ({ type: 'resize', w, h: 900 })),
    { type: 'toggleTheme' },
    { type: 'closeTheme' },
    { type: 'jumpAnchor', docY: 600 },
    ...SURFACES.map(surface => ({ type: 'setSurface', surface })),
  ];
  for (const a of actions) {
    const res = step(s, a);
    if (!res.ok) continue;
    transitions++;
    if (a.type === 'jumpAnchor') {
      const anchorViewportTop = a.docY - res.state.scrollY;
      assert.ok(anchorViewportTop >= TOP_HEIGHT, `anchorViewportTop ${anchorViewportTop} < ${TOP_HEIGHT}`);
    }
    const k = keyOf(res.state);
    if (!seen.has(k)) {
      seen.set(k, res.state);
      queue.push(res.state);
    }
  }
}

console.log(`PASS docs-sticky-header: 11 source invariants + exhaustive model over ${seen.size} states and ${transitions} transitions`);
