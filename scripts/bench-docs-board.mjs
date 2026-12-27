#!/usr/bin/env node
// Reproducible headless Playwright benchmark and correctness check for Lointain's
// component docs (target/docs-web/site) and user paths board (target/board/site).
// Resolves Playwright from standard Node resolution / NODE_PATH (with optional
// fallback to $HOME/.100x/package.json), mutes audio, and prints a JSON summary.

import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { createRequire } from 'node:module';

function loadPlaywright() {
  const candidates = [import.meta.url];
  if (process.env.PLAYWRIGHT_PACKAGE_JSON) candidates.push(process.env.PLAYWRIGHT_PACKAGE_JSON);
  const home100x = path.join(os.homedir(), '.100x', 'package.json');
  if (fs.existsSync(home100x)) candidates.push(home100x);
  for (const base of candidates) {
    try {
      const req = createRequire(base);
      return req('playwright');
    } catch {
      // try next resolution base
    }
  }
  throw new Error('Could not resolve "playwright". Install playwright or set NODE_PATH / PLAYWRIGHT_PACKAGE_JSON.');
}

const { chromium } = loadPlaywright();

const ROOT = process.cwd();
const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.avif': 'image/avif',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.svg': 'image/svg+xml',
  '.ttf': 'font/ttf',
  '.woff2': 'font/woff2',
  '.json': 'application/json; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
};

function startServer(dir) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const urlPath = decodeURIComponent((req.url || '/').split('?')[0]);
      let filePath = path.join(dir, urlPath === '/' ? 'index.html' : urlPath);
      if (!filePath.startsWith(path.resolve(dir))) {
        res.writeHead(403);
        res.end();
        return;
      }
      if (!fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
        if (fs.existsSync(filePath + '.html')) filePath += '.html';
        else {
          res.writeHead(404);
          res.end('not found');
          return;
        }
      }
      const ext = path.extname(filePath);
      const mime = MIME[ext] || 'application/octet-stream';
      const raw = fs.readFileSync(filePath);
      const accept = req.headers['accept-encoding'] || '';
      const compressible = ['.html', '.js', '.mjs', '.css', '.wasm', '.svg', '.json', '.txt'].includes(ext);
      if (compressible && accept.includes('gzip')) {
        const gz = zlib.gzipSync(raw, { level: 6 });
        res.writeHead(200, { 'Content-Type': mime, 'Content-Encoding': 'gzip', 'Content-Length': gz.length });
        res.end(gz);
      } else {
        res.writeHead(200, { 'Content-Type': mime, 'Content-Length': raw.length });
        res.end(raw);
      }
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, url: `http://127.0.0.1:${addr.port}` });
    });
  });
}

function metricMap(metrics) {
  const m = {};
  for (const { name, value } of metrics) m[name] = value;
  return m;
}

// Holding the wheel pans, even from a step, and opens nothing; a wheel click still opens the step in a tab.
async function wheelHold(browser, url) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  await page.goto(url + '/#5.1', { waitUntil: 'load' });
  await page.waitForTimeout(800);
  const at = () => page.evaluate(() => {
    const step = document.getElementById('s5.1');
    const { x, y } = step.getBoundingClientRect();
    return { x, y, cursor: getComputedStyle(step).cursor };
  });
  const before = await at();
  await page.mouse.move(720, 450);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(640, 410, { steps: 4 });
  const held = await at();
  await page.mouse.up({ button: 'middle' });
  await page.mouse.move(500, 300);
  await page.waitForTimeout(300);
  const after = await at();
  const tabsAfterDrag = context.pages().length;
  const hash = await page.evaluate(() => location.hash);
  await page.mouse.click(640, 410, { button: 'middle' });
  await page.waitForTimeout(500);
  const tabsAfterClick = context.pages().length;
  await context.close();
  return {
    dx: Math.round(held.x - before.x),
    dy: Math.round(held.y - before.y),
    held_cursor: held.cursor,
    stopped_on_release: after.x === held.x && after.y === held.y && after.cursor === 'pointer',
    tabs_after_drag: tabsAfterDrag,
    tabs_after_click: tabsAfterClick,
    hash,
  };
}

async function benchBoard(browser, boardDir) {
  const { server, url } = await startServer(boardDir);
  try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    const cdp = await context.newCDPSession(page);
    await cdp.send('Performance.enable');
    await cdp.send('Network.enable');

    const errors = [];
    const failed = [];
    const reqs = new Map();
    page.on('console', msg => { if (msg.type() === 'error') errors.push(msg.text()); });
    page.on('pageerror', err => errors.push(String(err)));
    cdp.on('Network.responseReceived', ev => {
      reqs.set(ev.requestId, { url: ev.response.url, status: ev.response.status, type: ev.type, encoded: 0 });
    });
    cdp.on('Network.loadingFinished', ev => {
      const r = reqs.get(ev.requestId);
      if (r) r.encoded = ev.encodedDataLength;
    });
    cdp.on('Network.loadingFailed', ev => failed.push(ev.errorText));

    await page.addInitScript(() => {
      window.__lcp = 0;
      window.__fcp = 0;
      new PerformanceObserver(list => {
        for (const e of list.getEntries()) window.__lcp = Math.max(window.__lcp, e.startTime);
      }).observe({ type: 'largest-contentful-paint', buffered: true });
      new PerformanceObserver(list => {
        for (const e of list.getEntries()) {
          if (e.name === 'first-contentful-paint') window.__fcp = e.startTime;
        }
      }).observe({ type: 'paint', buffered: true });
    });

    const t0 = performance.now();
    await page.goto(url + '/', { waitUntil: 'load' });
    await page.waitForTimeout(800);
    const wallLoadMs = performance.now() - t0;

    const coldList = [...reqs.values()];
    const coldBytes = coldList.reduce((a, r) => a + r.encoded, 0);
    const coldImgList = coldList.filter(r => r.type === 'Image');
    const coldImgBytes = coldImgList.reduce((a, r) => a + r.encoded, 0);

    const timings = await page.evaluate(() => {
      const nav = performance.getEntriesByType('navigation')[0];
      return {
        dcl_ms: Math.round(nav.domContentLoadedEventEnd),
        load_ms: Math.round(nav.loadEventEnd),
        fcp_ms: Math.round(window.__fcp),
        lcp_ms: Math.round(window.__lcp),
        step_count: document.querySelectorAll('.step').length,
        path_count: document.querySelectorAll('#paths a').length,
      };
    });

    // Click into path #5, then step #5.1 (zoom in)
    await page.click('#paths a[href="#5"]');
    await page.waitForTimeout(600);
    await page.click('#s5\\.1');
    await page.waitForTimeout(800);

    const stepCheck = await page.evaluate(() => {
      const s = document.getElementById('s5.1');
      const img = s?.querySelector('img');
      const foot = document.querySelector('footer');
      return {
        hash: location.hash,
        footer_visible: foot ? !foot.hidden : false,
        title: document.getElementById('name')?.textContent || '',
        img_complete: Boolean(img?.complete),
        img_natural_w: img?.naturalWidth || 0,
        img_src: img?.getAttribute('src') || '',
      };
    });

    // Finder modal keyboard trap + focus return check (open from #find-btn, Tab/ArrowRight/Escape).
    await page.focus('#find-btn');
    await page.keyboard.press('Enter');
    await page.waitForTimeout(100);
    await page.keyboard.press('Tab');
    await page.keyboard.press('ArrowRight');
    const finderMid = await page.evaluate(() => ({
      open: !document.getElementById('finder')?.hidden,
      hash: location.hash,
      activeId: document.activeElement?.id || '',
      inputFontPx: parseFloat(getComputedStyle(document.getElementById('finder-input')).fontSize) || 0,
      hasCombobox: document.getElementById('finder-input')?.getAttribute('role') === 'combobox',
      hasCloseBtn: Boolean(document.getElementById('finder-close')),
    }));
    await page.keyboard.press('Escape');
    await page.waitForTimeout(100);
    const finderAfterEsc = await page.evaluate(() => ({
      open: !document.getElementById('finder')?.hidden,
      hash: location.hash,
      activeId: document.activeElement?.id || '',
    }));

    // Stress test 1: continuous panning (30 wheel pan ticks while zoomed in)
    const beforePan = metricMap((await cdp.send('Performance.getMetrics')).metrics);
    const panFrames = await page.evaluate(async () => {
      const view = document.getElementById('view');
      const deltas = [];
      let prev = performance.now();
      for (let i = 0; i < 30; i++) {
        view.dispatchEvent(new WheelEvent('wheel', { deltaX: 40, deltaY: 18, clientX: 720, clientY: 450, bubbles: true, cancelable: true }));
        view.dispatchEvent(new WheelEvent('wheel', { deltaX: 35, deltaY: 12, clientX: 720, clientY: 450, bubbles: true, cancelable: true }));
        await new Promise(r => requestAnimationFrame(r));
        const now = performance.now();
        deltas.push(now - prev);
        prev = now;
      }
      deltas.sort((a, b) => a - b);
      return {
        avg_ms: +(deltas.reduce((a, b) => a + b, 0) / deltas.length).toFixed(2),
        p95_ms: +deltas[Math.floor(deltas.length * 0.95)].toFixed(2),
        max_ms: +deltas[deltas.length - 1].toFixed(2),
        gt20: deltas.filter(d => d > 20).length,
      };
    });
    const afterPan = metricMap((await cdp.send('Performance.getMetrics')).metrics);

    // Stress test 2: continuous zooming (30 ctrl+wheel zoom ticks)
    const beforeZoom = metricMap((await cdp.send('Performance.getMetrics')).metrics);
    const zoomFrames = await page.evaluate(async () => {
      const view = document.getElementById('view');
      const deltas = [];
      let prev = performance.now();
      for (let i = 0; i < 30; i++) {
        const dy = i < 15 ? -14 : 14;
        view.dispatchEvent(new WheelEvent('wheel', { deltaY: dy, ctrlKey: true, clientX: 720, clientY: 450, bubbles: true, cancelable: true }));
        await new Promise(r => requestAnimationFrame(r));
        const now = performance.now();
        deltas.push(now - prev);
        prev = now;
      }
      deltas.sort((a, b) => a - b);
      return {
        avg_ms: +(deltas.reduce((a, b) => a + b, 0) / deltas.length).toFixed(2),
        p95_ms: +deltas[Math.floor(deltas.length * 0.95)].toFixed(2),
        max_ms: +deltas[deltas.length - 1].toFixed(2),
        gt20: deltas.filter(d => d > 20).length,
      };
    });
    const afterZoom = metricMap((await cdp.send('Performance.getMetrics')).metrics);

    // Verify Escape returns to overview when finder is closed
    await page.keyboard.press('Escape');
    await page.waitForTimeout(500);
    const afterEscHash = await page.evaluate(() => location.hash);

    const totalReqs = [...reqs.values()];
    await context.close();
    const wheel = await wheelHold(browser, url);

    // Failed-image retry cap + recovery check: 404 and SPA-fallback 200 HTML must stay bounded,
    // and revisiting the step once the network recovers must load the crisp 2640w picture.
    const faultCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const faultPage = await faultCtx.newPage();
    let failedTile404Reqs = 0;
    let failTiles = true;
    await faultPage.route('**/assets/**', route => {
      const reqUrl = route.request().url();
      if (reqUrl.includes('thumbs.') || !failTiles) return route.continue();
      failedTile404Reqs++;
      return route.fulfill({ status: 404, contentType: 'text/plain', body: 'missing' });
    });
    await faultPage.goto(url + '/#5.1', { waitUntil: 'load' });
    await faultPage.waitForTimeout(1200);
    failTiles = false;
    await faultPage.keyboard.press('0');
    await faultPage.waitForTimeout(250);
    await faultPage.click('#s5\\.1');
    await faultPage.waitForTimeout(800);
    const recoveredNaturalW = await faultPage.evaluate(() => document.querySelector('#s5\\.1 img')?.naturalWidth || 0);
    await faultCtx.close();

    const htmlFaultCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const htmlFaultPage = await htmlFaultCtx.newPage();
    let failedTileHtmlReqs = 0;
    await htmlFaultPage.route('**/assets/**', route => {
      const reqUrl = route.request().url();
      if (reqUrl.includes('thumbs.')) return route.continue();
      failedTileHtmlReqs++;
      return route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><html><body>fallback</body></html>' });
    });
    await htmlFaultPage.goto(url + '/#5.1', { waitUntil: 'load' });
    await htmlFaultPage.waitForTimeout(1200);
    await htmlFaultCtx.close();

    const failedTileReqs = Math.max(failedTile404Reqs, failedTileHtmlReqs);

    // Responsive header/nav clearance sweep across 320..1440px (especially 561..790px tablets)
    // plus phone Show-all persistence across viewport rotation.
    const respCtx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
    const respPage = await respCtx.newPage();
    await respPage.goto(url + '/', { waitUntil: 'load' });
    await respPage.waitForTimeout(300);
    const phoneInitialHash = await respPage.evaluate(() => location.hash);
    await respPage.click('#all');
    await respPage.waitForTimeout(200);
    await respPage.setViewportSize({ width: 844, height: 390 });
    await respPage.waitForTimeout(150);
    await respPage.setViewportSize({ width: 390, height: 844 });
    await respPage.waitForTimeout(150);
    const phoneShowAllSurvived = await respPage.evaluate(() => location.hash === '' && document.querySelector('footer')?.hidden === true);
    let maxHeaderOverlapPx = -999;
    for (const w of [320, 390, 568, 640, 700, 768, 820, 1440]) {
      await respPage.setViewportSize({ width: w, height: 900 });
      await respPage.waitForTimeout(50);
      const ov = await respPage.evaluate(() => {
        const h = document.querySelector('header').getBoundingClientRect();
        const n = document.querySelector('nav[aria-label="Zoom"]').getBoundingClientRect();
        return Math.round(h.right - n.left);
      });
      if (ov > maxHeaderOverlapPx) maxHeaderOverlapPx = ov;
    }
    // Check malformed hash (#%E0%A4%A) does not throw or leave #world hidden
    const badHashErrors = [];
    respPage.on('pageerror', err => badHashErrors.push(String(err)));
    await respPage.goto(url + '/#%E0%A4%A', { waitUntil: 'load' });
    await respPage.waitForTimeout(150);
    const badHashVisible = await respPage.evaluate(() => getComputedStyle(document.getElementById('world')).visibility === 'visible');
    await respCtx.close();

    // Wide touch tablet check (1180x820, pointer: coarse via hasTouch): #paths must sit cleanly below header
    const tabCtx = await browser.newContext({ viewport: { width: 1180, height: 820 }, hasTouch: true, isMobile: false });
    const tabPage = await tabCtx.newPage();
    await tabPage.goto(url + '/', { waitUntil: 'load' });
    await tabPage.waitForTimeout(200);
    const tabletPathsOverlapPx = await tabPage.evaluate(() => {
      const h = document.querySelector('header').getBoundingClientRect();
      const p = document.getElementById('paths').getBoundingClientRect();
      return Math.round(h.bottom - p.top);
    });
    await tabCtx.close();

    return {
      cold: {
        wall_ms: Math.round(wallLoadMs),
        ...timings,
        requests: coldList.length,
        bytes: coldBytes,
        image_requests: coldImgList.length,
        image_bytes: coldImgBytes,
      },
      step_check: stepCheck,
      finder_trap: {
        open_after_tab: finderMid.open,
        hash_unchanged_after_arrow: finderMid.hash === '#5.1',
        focus_in_input: finderMid.activeId === 'finder-input',
        input_font_px: finderMid.inputFontPx,
        has_combobox: finderMid.hasCombobox,
        has_close_btn: finderMid.hasCloseBtn,
        closed_on_esc: !finderAfterEsc.open,
        hash_unchanged_after_esc: finderAfterEsc.hash === '#5.1',
        focus_returned_to_opener: finderAfterEsc.activeId === 'find-btn',
      },
      responsive: {
        max_header_overlap_px: maxHeaderOverlapPx,
        tablet_touch_paths_overlap_px: tabletPathsOverlapPx,
        phone_initial_hash: phoneInitialHash,
        phone_show_all_survived_rotate: phoneShowAllSurvived,
        malformed_hash_visible: badHashVisible && badHashErrors.length === 0,
      },
      has_404_page: fs.existsSync(path.join(boardDir, '404.html')) && fs.existsSync(path.join(boardDir, 'assets', '404.html')),
      failed_tile_requests: failedTileReqs,
      recovered_natural_w: recoveredNaturalW,
      after_escape_hash: afterEscHash,
      wheel_hold: wheel,
      pan: {
        ...panFrames,
        layout_count: Math.round((afterPan.LayoutCount || 0) - (beforePan.LayoutCount || 0)),
        recalc_style_count: Math.round((afterPan.RecalcStyleCount || 0) - (beforePan.RecalcStyleCount || 0)),
        layout_ms: +(((afterPan.LayoutDuration || 0) - (beforePan.LayoutDuration || 0)) * 1000).toFixed(2),
        script_ms: +(((afterPan.ScriptDuration || 0) - (beforePan.ScriptDuration || 0)) * 1000).toFixed(2),
      },
      zoom: {
        ...zoomFrames,
        layout_count: Math.round((afterZoom.LayoutCount || 0) - (beforeZoom.LayoutCount || 0)),
        recalc_style_count: Math.round((afterZoom.RecalcStyleCount || 0) - (beforeZoom.RecalcStyleCount || 0)),
        layout_ms: +(((afterZoom.LayoutDuration || 0) - (beforeZoom.LayoutDuration || 0)) * 1000).toFixed(2),
        script_ms: +(((afterZoom.ScriptDuration || 0) - (beforeZoom.ScriptDuration || 0)) * 1000).toFixed(2),
      },
      total_after_interact: {
        requests: totalReqs.length,
        bytes: totalReqs.reduce((a, r) => a + r.encoded, 0),
      },
      errors,
      failed,
    };
  } finally {
    server.close();
  }
}

async function benchDocs(browser, docsDir) {
  const { server, url } = await startServer(docsDir);
  try {
    // 1) Static HTML fallback (no WebGPU)
    const staticCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const staticPage = await staticCtx.newPage();
    await staticPage.addInitScript(() => {
      Object.defineProperty(navigator, 'gpu', { value: undefined, configurable: true });
      window.__fcp = 0;
      new PerformanceObserver(list => {
        for (const e of list.getEntries()) if (e.name === 'first-contentful-paint') window.__fcp = e.startTime;
      }).observe({ type: 'paint', buffered: true });
    });
    const staticCdp = await staticCtx.newCDPSession(staticPage);
    await staticCdp.send('Network.enable');
    const staticReqs = new Map();
    staticCdp.on('Network.responseReceived', ev => staticReqs.set(ev.requestId, { url: ev.response.url, type: ev.type, encoded: 0 }));
    staticCdp.on('Network.loadingFinished', ev => { const r = staticReqs.get(ev.requestId); if (r) r.encoded = ev.encodedDataLength; });
    const staticErrors = [];
    staticPage.on('pageerror', e => staticErrors.push(String(e)));

    await staticPage.goto(url + '/', { waitUntil: 'load' });
    await staticPage.waitForTimeout(300);
    const staticMetrics = await staticPage.evaluate(() => {
      const nav = performance.getEntriesByType('navigation')[0];
      return {
        fcp_ms: Math.round(window.__fcp),
        load_ms: Math.round(nav.loadEventEnd),
        has_canvas: Boolean(document.querySelector('canvas')),
        h1: document.querySelector('h1')?.textContent?.trim() || '',
        links: document.querySelectorAll('a[href$=".html"]').length,
        dropdown_y: Math.round(document.querySelector('a[href="dropdown.html"]')?.getBoundingClientRect().top || 0),
      };
    });
    const staticBytes = [...staticReqs.values()].reduce((a, r) => a + r.encoded, 0);
    const staticCount = staticReqs.size;
    await staticPage.goto(url + '/icons.html', { waitUntil: 'load' });
    const staticIconsSvgCount = await staticPage.evaluate(() => document.querySelectorAll('svg').length);
    await staticPage.goto(url + '/dropdown.html', { waitUntil: 'load' });
    const staticDropdownCheck = await staticPage.evaluate(() => {
      const html = document.body.innerHTML;
      return {
        svg_count: document.querySelectorAll('svg').length,
        has_chevron_down: html.includes('M6 9l6 6 6-6'),
        has_wrong_double_chevron: html.includes('M8 9.5l4-3.5'),
        dead_show_all: document.body.innerText.includes('Show all '),
      };
    });
    await staticCtx.close();

    // 2) Live WebGPU/WASM mode (with GPU if available in headless Chromium)
    const liveCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const livePage = await liveCtx.newPage();
    const liveCdp = await liveCtx.newCDPSession(livePage);
    await liveCdp.send('Network.enable');
    const liveReqs = new Map();
    liveCdp.on('Network.responseReceived', ev => liveReqs.set(ev.requestId, { url: ev.response.url, type: ev.type, encoded: 0 }));
    liveCdp.on('Network.loadingFinished', ev => { const r = liveReqs.get(ev.requestId); if (r) r.encoded = ev.encodedDataLength; });
    const liveErrors = [];
    livePage.on('console', m => { if (m.type() === 'error') liveErrors.push(m.text()); });
    livePage.on('pageerror', e => liveErrors.push(String(e)));

    await livePage.addInitScript(() => {
      window.__fcp = 0;
      window.__bootId = Math.random().toString(36).slice(2);
      new PerformanceObserver(list => {
        for (const e of list.getEntries()) if (e.name === 'first-contentful-paint') window.__fcp = e.startTime;
      }).observe({ type: 'paint', buffered: true });
    });

    const t0 = performance.now();
    await livePage.goto(url + '/', { waitUntil: 'load' });
    const hasCanvas = await livePage.waitForSelector('canvas', { timeout: 4000 }).then(() => true).catch(() => false);
    if (hasCanvas) await livePage.waitForTimeout(500);
    const liveBootMs = Math.round(performance.now() - t0);
    const liveDropdownY = await livePage.evaluate(() => Math.round(document.querySelector('[data-rune-a11y] a[href="dropdown.html"]')?.getBoundingClientRect().top || 0));
    const liveColdReqs = [...liveReqs.values()];
    const liveColdBytes = liveColdReqs.reduce((a, r) => a + r.encoded, 0);

    // Navigate across 5 pages and measure latency, reloads, and extra network bytes
    const targets = ['switch.html', 'dropdown.html', 'text-field.html', 'dialog.html', 'icons.html'];
    const navResults = [];
    let fullReloads = 0;
    for (const target of targets) {
      const bytesBefore = [...liveReqs.values()].reduce((a, r) => a + r.encoded, 0);
      const reqsBefore = liveReqs.size;
      const prevBootId = await livePage.evaluate(() => window.__bootId);
      const prevTitle = await livePage.title();
      const navStart = performance.now();
      const selector = hasCanvas
        ? `[data-rune-a11y] a[href="${target}"]`
        : `a[href="${target}"]`;
      await livePage.locator(selector).first().click();
      await livePage.waitForFunction(
        ([t, oldTitle]) => location.pathname.endsWith('/' + t) && document.title !== oldTitle,
        [target, prevTitle],
        { timeout: 5000 }
      );
      const dt = +(performance.now() - navStart).toFixed(1);
      const nextBootId = await livePage.evaluate(() => window.__bootId);
      const reloaded = nextBootId !== prevBootId;
      if (reloaded) fullReloads++;
      const bytesAfter = [...liveReqs.values()].reduce((a, r) => a + r.encoded, 0);
      navResults.push({
        to: target,
        ms: dt,
        reloaded,
        extra_requests: liveReqs.size - reqsBefore,
        extra_bytes: bytesAfter - bytesBefore,
        title: await livePage.title(),
      });
    }

    // Scroll restoration on Back: scroll Icons to 700, navigate to Switch via sticky sidebar (without
    // Playwright scrolling the offscreen a11y clone back to top), press Back -> expect ~700.
    await livePage.waitForTimeout(200);
    await livePage.evaluate(() => window.scrollTo(0, 700));
    await livePage.waitForTimeout(100);
    const iconsScrollBefore = await livePage.evaluate(() => Math.round(window.scrollY));
    const linkSel = hasCanvas ? `[data-rune-a11y] a[href="switch.html"]` : `a[href="switch.html"]`;
    await livePage.evaluate(sel => document.querySelector(sel)?.click(), linkSel);
    await livePage.waitForFunction(() => location.pathname.endsWith('/switch.html'), null, { timeout: 5000 });
    await livePage.waitForTimeout(150);

    const bootBeforeBack = await livePage.evaluate(() => window.__bootId);
    await livePage.goBack();
    await livePage.waitForTimeout(300);
    const backPath = await livePage.evaluate(() => location.pathname);
    const backTitle = await livePage.title();
    const backScrollY = await livePage.evaluate(() => Math.round(window.scrollY));
    const backReloaded = (await livePage.evaluate(() => window.__bootId)) !== bootBeforeBack;

    // Hash Back scroll check: load button.html#options, click menu.html, go Back -> expect restored scroll > 500.
    await livePage.goto(url + '/button.html#options', { waitUntil: 'load' });
    if (hasCanvas) await livePage.waitForSelector('canvas', { timeout: 4000 }).catch(() => {});
    await livePage.waitForTimeout(450);
    const hashScrollBefore = await livePage.evaluate(() => Math.round(window.scrollY));
    const menuSel = hasCanvas ? `[data-rune-a11y] a[href="menu.html"]` : `a[href="menu.html"]`;
    await livePage.evaluate(sel => document.querySelector(sel)?.click(), menuSel);
    await livePage.waitForFunction(() => location.pathname.endsWith('/menu.html'), null, { timeout: 5000 });
    await livePage.waitForTimeout(150);
    await livePage.goBack();
    await livePage.waitForTimeout(300);
    const hashBack = await livePage.evaluate(() => ({
      path: location.pathname,
      hash: location.hash,
      scrollY: Math.round(window.scrollY),
    }));

    // Quick-jump shortcut check from deep down a scrolled page (`/` -> type "drop" -> Enter -> dropdown.html without reload)
    const bootBeforeJump = await livePage.evaluate(() => window.__bootId);
    await livePage.keyboard.press('/');
    await livePage.waitForTimeout(80);
    await livePage.keyboard.type('drop');
    await livePage.keyboard.press('Enter');
    await livePage.waitForFunction(() => location.pathname.endsWith('/dropdown.html'), null, { timeout: 5000 });
    const jumpCheck = await livePage.evaluate(prevBoot => ({
      path: location.pathname,
      reloaded: window.__bootId !== prevBoot,
    }), bootBeforeJump);

    // Mobile touch Jump button check: at 390x844 scrolled down button.html, click #dj-trigger -> jump to switch.html
    await livePage.setViewportSize({ width: 390, height: 844 });
    await livePage.evaluate(() => window.scrollTo(0, 1200));
    await livePage.waitForTimeout(100);
    const bootBeforeBtnJump = await livePage.evaluate(() => window.__bootId);
    await livePage.click('#dj-trigger');
    await livePage.waitForTimeout(80);
    await livePage.fill('#dj-input', 'switch');
    await livePage.click('#dj-list .dj-row');
    await livePage.waitForFunction(() => location.pathname.endsWith('/switch.html'), null, { timeout: 5000 });
    const touchJumpCheck = await livePage.evaluate(prevBoot => ({
      path: location.pathname,
      reloaded: window.__bootId !== prevBoot,
    }), bootBeforeBtnJump);

    // Check Private Night with blocked WASM never stays blank past 400ms
    const nightCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
    const nightPage = await nightCtx.newPage();
    await nightPage.addInitScript(() => { try { localStorage.setItem('look', 'night'); } catch {} });
    await nightPage.route('**/app_bg.wasm', route => route.abort());
    await nightPage.goto(url + '/button.html', { waitUntil: 'load' });
    await nightPage.waitForTimeout(400);
    const nightBlockedOpacity = await nightPage.evaluate(() => parseFloat(getComputedStyle(document.querySelector('[data-rune-static]')).opacity || '0'));
    await nightCtx.close();

    // Reload scroll persistence check on Icons: scroll to 900, reload -> stays near 900
    await livePage.setViewportSize({ width: 1440, height: 900 });
    await livePage.goto(url + '/icons.html', { waitUntil: 'load' });
    if (hasCanvas) await livePage.waitForSelector('canvas', { timeout: 4000 }).catch(() => {});
    await livePage.waitForTimeout(350);
    await livePage.evaluate(() => window.scrollTo(0, 900));
    await livePage.waitForTimeout(200);
    await livePage.reload({ waitUntil: 'load' });
    if (hasCanvas) await livePage.waitForSelector('canvas', { timeout: 4000 }).catch(() => {});
    await livePage.waitForTimeout(450);
    const reloadScrollY = await livePage.evaluate(() => Math.round(window.scrollY));

    // Check _headers never sets immutable/long cache on unhashed snippets, app.js, or app_bg.wasm
    const headersText = fs.existsSync(path.join(docsDir, '_headers')) ? fs.readFileSync(path.join(docsDir, '_headers'), 'utf8') : '';
    const unsafeCacheRules = ['/snippets/', '/app.js', '/app_bg.wasm'].filter(p => headersText.includes(p));

    await liveCtx.close();
    return {
      headers_safe: unsafeCacheRules.length === 0,
      unsafe_cache_rules: unsafeCacheRules,
      night_blocked_opacity: nightBlockedOpacity,
      reload_scroll_y: reloadScrollY,
      static_fallback: {
        ...staticMetrics,
        icons_svg_count: staticIconsSvgCount,
        dropdown_svg_count: staticDropdownCheck.svg_count,
        dropdown_has_chevron_down: staticDropdownCheck.has_chevron_down,
        dropdown_has_wrong_double_chevron: staticDropdownCheck.has_wrong_double_chevron,
        dropdown_dead_show_all: staticDropdownCheck.dead_show_all,
        requests: staticCount,
        bytes: staticBytes,
        errors: staticErrors,
      },
      live: {
        has_canvas: hasCanvas,
        boot_ms: liveBootMs,
        dropdown_y: liveDropdownY,
        sidebar_shift_px: Math.abs(liveDropdownY - staticMetrics.dropdown_y),
        cold_requests: liveColdReqs.length,
        cold_bytes: liveColdBytes,
        wasm_bytes: liveColdReqs.filter(r => r.url.endsWith('.wasm')).reduce((a, r) => a + r.encoded, 0),
        font_bytes: liveColdReqs.filter(r => r.url.endsWith('.ttf') || r.url.endsWith('.woff2')).reduce((a, r) => a + r.encoded, 0),
        nav_avg_ms: +(navResults.reduce((a, n) => a + n.ms, 0) / navResults.length).toFixed(1),
        nav_full_reloads: fullReloads,
        nav_extra_bytes: navResults.reduce((a, n) => a + n.extra_bytes, 0),
        navs: navResults,
        back: {
          path: backPath,
          title: backTitle,
          reloaded: backReloaded,
          scroll_before: iconsScrollBefore,
          scroll_after: backScrollY,
        },
        hash_back: {
          scroll_before: hashScrollBefore,
          ...hashBack,
        },
        jump_shortcut: jumpCheck,
        touch_jump: touchJumpCheck,
        errors: liveErrors,
      },
    };
  } finally {
    server.close();
  }
}

async function main() {
  const args = process.argv.slice(2);
  const outIdx = args.indexOf('--out');
  const outPath = outIdx >= 0 ? args[outIdx + 1] : null;
  const onlyIdx = args.indexOf('--only');
  const only = onlyIdx >= 0 ? args[onlyIdx + 1] : null;
  const boardDir = path.join(ROOT, 'target/board/site');
  const docsDir = path.join(ROOT, 'target/docs-web/site');

  const browser = await chromium.launch({
    headless: true,
    args: ['--mute-audio', '--enable-unsafe-webgpu', '--use-angle=metal'],
  });
  try {
    const result = {
      timestamp: new Date().toISOString(),
      board: (!only || only === 'board') && fs.existsSync(path.join(boardDir, 'index.html')) ? await benchBoard(browser, boardDir) : null,
      docs: (!only || only === 'docs') && fs.existsSync(path.join(docsDir, 'index.html')) ? await benchDocs(browser, docsDir) : null,
    };
    const json = JSON.stringify(result, null, 2);
    if (outPath) fs.writeFileSync(outPath, json + '\n');
    console.log(json);
  } finally {
    await browser.close();
  }
}

main().catch(err => {
  console.error(err);
  process.exit(1);
});
