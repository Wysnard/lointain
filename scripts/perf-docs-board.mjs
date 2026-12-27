#!/usr/bin/env node
// Automated performance & regression gate for Lointain component docs and user paths board.
// Passes on optimized builds; fails with exit code 1 if eager PNG loading, layout thrashing,
// unbounded image retries, finder focus escape, missing static links, slow page switches,
// lost Back scroll position, or full-page docs reloads regress.

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const root = process.cwd();
const outIdx = process.argv.indexOf('--out');
const outFile = outIdx >= 0 && process.argv[outIdx + 1]
  ? path.resolve(process.argv[outIdx + 1])
  : path.join(os.tmpdir(), `lointain-perf-docs-board-${process.pid}.json`);

execFileSync('node', [path.join(root, 'scripts/bench-docs-board.mjs'), '--out', outFile], { stdio: 'inherit' });
const data = JSON.parse(fs.readFileSync(outFile, 'utf8'));

const failures = [];
let passed = 0;
const check = (cond, msg) => {
  if (cond) passed++;
  else failures.push(msg);
};

const b = data.board;
const journeysToml = fs.readFileSync(path.join(root, 'design/journeys.toml'), 'utf8');
const expectedPaths = (journeysToml.match(/^\[\[journey\]\]$/gm) || []).length;
const expectedSteps = (journeysToml.match(/^\[\[journey\.row\.step\]\]$/gm) || []).length;
check(b != null, 'board benchmark missing');
if (b) {
  check(b.cold.step_count === expectedSteps, `board step_count=${b.cold.step_count} (expected ${expectedSteps})`);
  check(b.cold.path_count === expectedPaths, `board path_count=${b.cold.path_count} (expected ${expectedPaths})`);
  check(b.cold.requests <= 5, `board cold requests=${b.cold.requests} (budget <= 5; baseline 128)`);
  check(b.cold.bytes <= 500_000, `board cold bytes=${b.cold.bytes} (budget <= 500,000; baseline 11,056,864)`);
  check(b.step_check.img_complete && b.step_check.img_natural_w === 2640, `board zoomed step not full-res 2640w (got ${b.step_check.img_natural_w})`);
  check(b.step_check.footer_visible && b.step_check.hash === '#5.1', 'board deep link #5.1 broken');
  check(
    b.finder_trap.open_after_tab &&
    b.finder_trap.hash_unchanged_after_arrow &&
    b.finder_trap.focus_in_input &&
    b.finder_trap.input_font_px >= 16 &&
    b.finder_trap.has_combobox &&
    b.finder_trap.has_close_btn &&
    b.finder_trap.closed_on_esc &&
    b.finder_trap.hash_unchanged_after_esc &&
    b.finder_trap.focus_returned_to_opener,
    `board finder modal trap/focus return failed: ${JSON.stringify(b.finder_trap)}`
  );
  check(b.failed_tile_requests <= 10, `board failed tile requests=${b.failed_tile_requests} (budget <= 10; unbounded retry regression)`);
  check(b.recovered_natural_w === 2640, `board failed tile did not recover on revisit (got ${b.recovered_natural_w})`);
  check(b.responsive.max_header_overlap_px <= 0, `board header overlaps zoom nav across 320..1440px (max overlap=${b.responsive.max_header_overlap_px}px)`);
  check(b.responsive.tablet_touch_paths_overlap_px <= 0, `board touch tablet #paths overlaps header by ${b.responsive.tablet_touch_paths_overlap_px}px`);
  check(b.responsive.phone_initial_hash === '#1.1' && b.responsive.phone_show_all_survived_rotate, `board phone initial/#all rotate failed: ${JSON.stringify(b.responsive)}`);
  check(b.responsive.malformed_hash_visible === true, 'board malformed hash #%E0%A4%A hid board or threw error');
  check(b.has_404_page === true, 'board 404.html / assets/404.html missing');
  check(b.after_escape_hash === '', 'board Escape did not return to overview');
  check(
    b.wheel_hold.dx === -80 && b.wheel_hold.dy === -40 && b.wheel_hold.held_cursor === 'grabbing' &&
    b.wheel_hold.stopped_on_release && b.wheel_hold.hash === '#5.1' &&
    b.wheel_hold.tabs_after_drag === 1 && b.wheel_hold.tabs_after_click === 2,
    `board wheel-button drag failed: ${JSON.stringify(b.wheel_hold)}`
  );
  check(b.pan.p95_ms <= 25, `board pan p95_ms=${b.pan.p95_ms} (budget <= 25ms)`);
  check(b.zoom.p95_ms <= 25, `board zoom p95_ms=${b.zoom.p95_ms} (budget <= 25ms)`);
  check(b.pan.layout_ms <= 10, `board pan layout_ms=${b.pan.layout_ms} (budget <= 10ms)`);
  check(b.zoom.layout_ms <= 10, `board zoom layout_ms=${b.zoom.layout_ms} (budget <= 10ms; baseline 37.59ms)`);
  check(b.errors.length === 0 && b.failed.length === 0, `board console/network errors: ${JSON.stringify([b.errors, b.failed])}`);
}

const d = data.docs;
check(d != null, 'docs benchmark missing');
if (d) {
  check(d.headers_safe === true, `docs _headers caches unhashed files dangerously: ${JSON.stringify(d.unsafe_cache_rules)}`);
  check(d.night_blocked_opacity === 1, `docs Private Night stayed blank when WASM blocked (opacity=${d.night_blocked_opacity})`);
  check(Math.abs(d.reload_scroll_y - 900) <= 30, `docs reload lost scroll position (expected ~900, got ${d.reload_scroll_y})`);
  check(d.static_fallback.links === 28, `docs static links=${d.static_fallback.links} (expected 28; baseline 0)`);
  check(d.static_fallback.icons_svg_count >= 40, `docs static icons_svg_count=${d.static_fallback.icons_svg_count} (expected >= 40 inline SVGs)`);
  check(
    d.static_fallback.dropdown_svg_count >= 1 &&
    d.static_fallback.dropdown_has_chevron_down &&
    !d.static_fallback.dropdown_has_wrong_double_chevron &&
    !d.static_fallback.dropdown_dead_show_all,
    `docs static dropdown icons/code check failed: ${JSON.stringify(d.static_fallback)}`
  );
  check(d.static_fallback.bytes <= 500_000, `docs static bytes=${d.static_fallback.bytes} (budget <= 500,000; baseline 896,684)`);
  check(d.static_fallback.errors.length === 0, `docs static errors: ${JSON.stringify(d.static_fallback.errors)}`);
  check(d.live.has_canvas === true, 'docs live WebGPU canvas did not mount');
  check(d.live.sidebar_shift_px <= 1, `docs sidebar shifted ${d.live.sidebar_shift_px}px on live hydration (budget <= 1px)`);
  check(d.live.jump_shortcut.path === '/dropdown.html' && d.live.jump_shortcut.reloaded === false, `docs / quick-jump failed: ${JSON.stringify(d.live.jump_shortcut)}`);
  check(d.live.touch_jump.path === '/switch.html' && d.live.touch_jump.reloaded === false, `docs touch Jump button failed: ${JSON.stringify(d.live.touch_jump)}`);
  check(d.live.nav_full_reloads === 0, `docs live nav_full_reloads=${d.live.nav_full_reloads} (budget 0; baseline 5)`);
  check(d.live.nav_extra_bytes === 0, `docs live nav_extra_bytes=${d.live.nav_extra_bytes} (budget 0; baseline 31,909,020)`);
  check(d.live.nav_avg_ms <= 250, `docs live nav_avg_ms=${d.live.nav_avg_ms} (budget <= 250ms; baseline 917.9ms)`);
  check(d.live.font_bytes <= 450_000, `docs live font_bytes=${d.live.font_bytes} (budget <= 450,000; baseline 889,149)`);
  check(
    d.live.back.reloaded === false &&
    d.live.back.path === '/icons.html' &&
    Math.abs(d.live.back.scroll_after - d.live.back.scroll_before) <= 20,
    `docs Back scroll restore failed: ${JSON.stringify(d.live.back)}`
  );
  check(
    d.live.hash_back.path === '/button.html' &&
    d.live.hash_back.hash === '#options' &&
    d.live.hash_back.scroll_before > 500 &&
    Math.abs(d.live.hash_back.scrollY - d.live.hash_back.scroll_before) <= 20,
    `docs #options Back scroll restore failed: ${JSON.stringify(d.live.hash_back)}`
  );
  check(d.live.errors.length === 0, `docs live errors: ${JSON.stringify(d.live.errors)}`);
}

if (outIdx < 0) fs.rmSync(outFile, { force: true });

if (failures.length) {
  for (const f of failures) console.error('FAIL', f);
  process.exit(1);
}
console.log(
  `PASS perf-docs-board: all ${passed} checks passed ` +
  `(board cold=${b.cold.bytes}B/${b.cold.requests}req, pan p95=${b.pan.p95_ms}ms/${b.pan.layout_ms}ms layout, ` +
  `zoom p95=${b.zoom.p95_ms}ms/${b.zoom.layout_ms}ms layout, failed-tile-reqs=${b.failed_tile_requests}; ` +
  `docs nav avg=${d.live.nav_avg_ms}ms reloads=${d.live.nav_full_reloads}/${d.live.navs.length} extra=${d.live.nav_extra_bytes}B, ` +
  `back scroll=${d.live.back.scroll_after}/${d.live.back.scroll_before}, static links=${d.static_fallback.links})`
);
