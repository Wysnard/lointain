// Real headless-Chromium browser check for the sticky docs nav bar.
// Serves the built docs site (applying the current crates/docs/index.html so mutations are
// exercised live in Chromium) and verifies both static HTML and live WebGPU behaviour.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';

const homePlaywrightPkg = path.join(os.homedir(), '.100x', 'package.json');
const require = createRequire(fs.existsSync(homePlaywrightPkg) ? homePlaywrightPkg : import.meta.url);
const { chromium } = require('playwright');

const cwd = process.cwd();
const indexHtml = fs.readFileSync(path.join(cwd, 'crates/docs/index.html'), 'utf8');

// Locate built docs site without hardcoding any user or worktree path.
const candidateSites = [
  process.env.LOINTAIN_DOCS_SITE,
  path.join(cwd, 'target/docs-web/site'),
].filter(Boolean);
const siteDir = candidateSites.find(d => fs.existsSync(path.join(d, 'button.html')));
assert.ok(siteDir, `built docs site not found in ${candidateSites.join(', ')}; run scripts/docs.sh --web or set LOINTAIN_DOCS_SITE`);

// Splice current crates/docs/index.html styles/scripts onto exported rune static fragments so
// any mutation to crates/docs/index.html is directly tested in the browser.
function applyIndexTemplate(builtHtml) {
  const runeCss = builtHtml.match(/<style data-rune-static>[\s\S]*?<\/style>/)?.[0] || '';
  const runeBody = builtHtml.match(/<div data-rune-static[\s\S]*?(?=<button id="dj-trigger")/)?.[0] || '';
  const themeCss = builtHtml.match(/:root\s*\{[\s\S]*?html\.night\s*\{[\s\S]*?\}/)?.[0] || '';
  const title = builtHtml.match(/<title>(.*?) · Lointain components<\/title>/)?.[1] || 'Button';
  return indexHtml
    .replace('__TITLE__', title)
    .replace('__THEME__', themeCss)
    .replace('<!-- rune:css -->', runeCss)
    .replace('<!-- rune:body -->', runeBody);
}

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.wasm': 'application/wasm',
  '.ttf': 'font/ttf',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
};

const server = http.createServer((req, res) => {
  const urlPath = (req.url || '/').split('?')[0];
  const rel = urlPath === '/' ? 'index.html' : urlPath.replace(/^\/+/, '');
  const full = path.join(siteDir, rel);
  if (!fs.existsSync(full) || fs.statSync(full).isDirectory()) {
    res.writeHead(404);
    res.end('not found');
    return;
  }
  const ext = path.extname(full);
  res.writeHead(200, { 'Content-Type': MIME[ext] || 'application/octet-stream' });
  if (ext === '.html') {
    res.end(applyIndexTemplate(fs.readFileSync(full, 'utf8')));
  } else {
    fs.createReadStream(full).pipe(res);
  }
});

await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const { port } = server.address();
const baseUrl = `http://127.0.0.1:${port}`;

const hasLiveWasm = fs.existsSync(path.join(siteDir, 'app.js'));
const browser = await chromium.launch({
  headless: true,
  args: ['--enable-unsafe-webgpu', '--use-angle=metal'],
});

let checks = 0;
try {
  // ---- A. Static HTML checks (app.js blocked) ----
  for (const [label, width, height] of [['phone-390', 390, 844], ['full-1280', 1280, 900]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    await page.route('**/app.js', r => r.abort());
    await page.goto(`${baseUrl}/button.html`, { waitUntil: 'networkidle' });

    await page.evaluate(() => window.scrollTo(0, 1200));
    await page.waitForTimeout(80);
    const s = await page.evaluate(() => {
      const top = document.getElementById('top');
      const r = top?.getBoundingClientRect();
      const cs = top && getComputedStyle(top);
      const firstGroup = document.querySelector('#components p')?.getBoundingClientRect();
      const onThisPage = document.querySelector('#contents p')?.getBoundingClientRect();
      return {
        scrolledClass: document.documentElement.classList.contains('header-scrolled'),
        display: cs?.display,
        zIndex: Number(cs?.zIndex || 0),
        top: r && Math.round(r.top),
        height: r && Math.round(r.height),
        firstGroupTop: firstGroup && Math.round(firstGroup.top),
        onThisPageTop: onThisPage && Math.round(onThisPage.top),
      };
    });
    assert.equal(s.scrolledClass, true, `${label}: header-scrolled must be set at scrollY=1200`);
    assert.notEqual(s.display, 'none', `${label}: static #top must be visible`);
    assert.ok(s.zIndex > 0, `${label}: static #top zIndex (${s.zIndex}) must be > 0`);
    assert.ok(Math.abs(s.top) <= 1 && Math.abs(s.height - 57) <= 1, `${label}: static #top rect ${JSON.stringify(s)}`);
    if (width >= 900) {
      assert.ok(s.firstGroupTop >= 57, `${label}: #components overlaps header (${s.firstGroupTop})`);
      assert.ok(s.onThisPageTop >= 57, `${label}: #contents overlaps header (${s.onThisPageTop})`);
    }
    checks += 2;

    if (label === 'full-1280') {
      // Tab inside sticky header must not jump scrollY
      await page.focus('#wordmark');
      await page.keyboard.press('Tab');
      await page.waitForTimeout(80);
      const afterTabY = await page.evaluate(() => window.scrollY);
      assert.ok(Math.abs(afterTabY - 1200) <= 2, `static Tab jumped scroll to ${afterTabY}`);
      checks++;

      // Hash jump #examples clears 57px header
      await page.click('#contents a[href="#examples"]');
      await page.waitForTimeout(100);
      const exTop = await page.evaluate(() => Math.round(document.getElementById('examples').getBoundingClientRect().top));
      assert.ok(exTop >= 57 && exTop <= 110, `static #examples landed at ${exTop}`);
      checks++;

      // Clicking #wordmark returns to top and clears hash
      await page.click('#wordmark');
      await page.waitForFunction(() => window.scrollY === 0, { timeout: 3000 });
      const hashAfter = await page.evaluate(() => location.hash);
      assert.equal(hashAfter, '', `static #wordmark left hash ${hashAfter}`);
      checks++;
    }
    await page.close();
  }

  // ---- B. Live WebGPU checks ----
  if (hasLiveWasm) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.goto(`${baseUrl}/button.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-rune-a11y] button[aria-label^="Theme,"]', { timeout: 15000 });
    await page.waitForTimeout(200);

    // Scroll to 1200: live #top pinned, visible, zIndex > 0, height 57, bottom hairline 1px, and its
    // words drawn where they were. Measured on the pixels: at the top the canvas draws them and the
    // DOM's copy, spaced otherwise, is not seen; scrolled, the copy is what shows.
    const words = ['[data-rune-a11y] #top > p', '[data-rune-a11y] #top a:not(#wordmark) span'];
    const boxes = [];
    for (const sel of words) boxes.push(await page.locator(sel).boundingBox());
    // The first and last column with ink, around a word's box.
    const inkSpan = async ({ x, y, width, height }) => {
      const shot = await page.screenshot({ clip: { x: x - 8, y, width: width + 22, height } });
      return page.evaluate(async b64 => {
        const img = await createImageBitmap(await (await fetch(`data:image/png;base64,${b64}`)).blob());
        const ctx = new OffscreenCanvas(img.width, img.height).getContext('2d');
        ctx.drawImage(img, 0, 0);
        const { data } = ctx.getImageData(0, 0, img.width, img.height);
        const light = i => data[i] * 0.3 + data[i + 1] * 0.59 + data[i + 2] * 0.11;
        const inked = [...Array(img.width).keys()].filter(c => [...Array(img.height).keys()].some(r => Math.abs(light((r * img.width + c) * 4) - light(0)) > 60));
        return [inked[0], inked.at(-1)];
      }, shot.toString('base64'));
    };
    const atTop = [];
    for (const box of boxes) atTop.push(await inkSpan(box));
    await page.evaluate(() => window.scrollTo(0, 1200));
    await page.waitForTimeout(150);
    const liveTop = await page.evaluate(`(() => {
      const top = document.querySelector('[data-rune-a11y] #top');
      const r = top?.getBoundingClientRect();
      const cs = top && getComputedStyle(top);
      return {
        top: r && Math.round(r.top),
        height: r && Math.round(r.height),
        zIndex: Number(cs?.zIndex || 0),
        borderBottomWidth: cs?.borderBottomWidth,
      };
    })()`);
    assert.ok(liveTop.top === 0 && liveTop.height === 57 && liveTop.zIndex > 0, `live #top invalid: ${JSON.stringify(liveTop)}`);
    assert.equal(liveTop.borderBottomWidth, '1px', `F1: live #top must keep 1px bottom hairline, got ${liveTop.borderBottomWidth}`);
    for (const [i, sel] of words.entries()) {
      const [before, after] = [atTop[i], await inkSpan(boxes[i])];
      assert.ok(before[1] > before[0] && Math.abs(before[0] - after[0]) <= 2 && Math.abs(before[1] - after[1]) <= 2, `F3: ${sel} is drawn at ${before} at the top and ${after} scrolled`);
    }
    checks += 3;

    // Open Theme at scrollY=1200: opens below 57px header, right-aligned under Theme button
    await page.click('[data-rune-a11y] button[aria-label^="Theme,"]');
    await page.waitForTimeout(200);
    const pop = await page.evaluate(() => {
      const dlg = document.querySelector('[data-rune-a11y] [role=dialog][aria-label="Theme"]')?.getBoundingClientRect();
      const btn = document.querySelector('[data-rune-a11y] button[aria-label^="Theme,"]')?.getBoundingClientRect();
      return {
        open: !!dlg,
        top: dlg && Math.round(dlg.top),
        right: dlg && Math.round(dlg.right),
        btnRight: btn && Math.round(btn.right),
      };
    });
    assert.ok(pop.open && pop.top >= 57 && Math.abs(pop.right - pop.btnRight) <= 2, `Theme popover invalid: ${JSON.stringify(pop)}`);
    checks++;

    // R3 F1 check: single large 120px scroll immediately after opening closes Theme popover!
    await page.evaluate(() => window.scrollTo(0, 1320));
    await page.waitForTimeout(200);
    const stillOpenAfterScroll = await page.evaluate(() => !!document.querySelector('[data-rune-a11y] [role=dialog][aria-label="Theme"]'));
    assert.equal(stillOpenAfterScroll, false, 'R3 F1: single 120px scroll straight after opening must close Theme popover');
    checks++;

    // R3 F2 check: Tab into Theme popover, then Shift+Tab returns to Theme button without losing scrollY
    await page.focus('[data-rune-a11y] button[aria-label^="Theme,"]');
    await page.keyboard.press('Enter');
    await page.waitForTimeout(200);
    await page.keyboard.press('Tab');
    await page.waitForTimeout(100);
    await page.keyboard.press('Shift+Tab');
    await page.waitForTimeout(100);
    const kbBack = await page.evaluate(() => ({
      scrollY: window.scrollY,
      onTheme: !!document.activeElement?.matches?.('button[aria-label^="Theme,"]'),
    }));
    assert.ok(kbBack.onTheme && Math.abs(kbBack.scrollY - 1320) <= 2, `R3 F2: Shift+Tab in Theme broke: ${JSON.stringify(kbBack)}`);
    await page.keyboard.press('Escape');
    await page.waitForTimeout(150);
    checks++;

    // F4 regression check: a press on a #contents link while Theme is open closes the popover, and
    // does not follow the link under it
    await page.click('[data-rune-a11y] button[aria-label^="Theme,"]');
    await page.waitForTimeout(200);
    const link = await page.locator('[data-rune-a11y] #contents a').last().boundingBox();
    const where = () => page.evaluate(() => `${location.href} at ${Math.round(scrollY)}`);
    const beforeSideClick = await where();
    await page.mouse.click(link.x + link.width / 2, link.y + link.height / 2);
    await page.waitForTimeout(200);
    const stillOpenAfterSideClick = await page.evaluate(() => !!document.querySelector('[data-rune-a11y] [role=dialog][aria-label="Theme"]'));
    assert.equal(stillOpenAfterSideClick, false, 'F4: clicking #contents must close Theme popover');
    assert.equal(await where(), beforeSideClick, 'F4: the press on #contents must not follow the link under the popover');
    checks++;

    // F1 regression check: clicking a preview text field on text-field.html while scrolled must NOT jump to scrollY=0
    await page.goto(`${baseUrl}/text-field.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-rune-a11y] button[aria-label^="Theme,"]', { timeout: 15000 });
    await page.evaluate(() => window.scrollTo(0, 500));
    await page.waitForTimeout(150);
    const fieldBox = await page.locator('[data-rune-a11y] main [role="textbox"]').first().boundingBox();
    if (fieldBox) {
      await page.mouse.click(fieldBox.x + 20, fieldBox.y + fieldBox.height / 2);
      await page.waitForTimeout(150);
      const afterFieldClickY = await page.evaluate(() => window.scrollY);
      assert.ok(afterFieldClickY >= 200, `F1: clicking preview text field jumped scrollY to ${afterFieldClickY}`);
      checks++;
    }

    await page.close();
  }
} finally {
  await browser.close();
  server.close();
}

console.log(`PASS docs-sticky-header: ${checks} real browser checks passed (static HTML + live WebGPU)`);
