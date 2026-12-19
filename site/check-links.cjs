// Run after site/build.sh with Playwright on NODE_PATH.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { pathToFileURL } = require('node:url');

(async () => {
  const browser = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] });
  try {
    for (const [width, height] of [[320, 568], [1440, 900], [390, 844], [844, 390], [640, 360], [360, 640]]) {
      const page = await browser.newPage({ viewport: { width, height } });
      await page.addInitScript(() => {
        window.flashes = [];
        function inspect() {
          if (document.body?.classList.contains('tour')) {
            const visible = [...document.querySelectorAll('figure')].filter(el =>
              getComputedStyle(el).visibility === 'visible');
            if (visible.length !== 1 || !visible[0].closest('.home')) flashes.push(performance.now());
          }
          if (performance.now() < 700) requestAnimationFrame(inspect);
        }
        requestAnimationFrame(inspect);
      });
      await page.goto(pathToFileURL('target/site/index.html').href);
      await page.waitForTimeout(720);
      assert.deepEqual(await page.evaluate(() => flashes), []);
      page.setDefaultTimeout(3000);
      for (const index of [4, 3, 2, 1, 0]) {
        const link = page.locator('nav div a').nth(index);
        if (index === 4 && height >= 540) {
          await page.evaluate(() => {
            window.steps = [];
            addEventListener('scroll', () => steps.push(scrollY), { passive: true });
          });
        }
        await link.click();
        await page.waitForFunction(id => Math.abs(document.getElementById(id).getBoundingClientRect().top) < 1,
          (await link.getAttribute('href')).slice(1));
        await page.waitForFunction(i => document.querySelectorAll('nav div a')[i].hasAttribute('aria-current'), index);
        if (index === 4 && height >= 540) {
          assert.ok(await page.evaluate(() => steps.some(y => y > 0 && y < innerHeight * 4)));
        }
        const scene = page.locator('section').nth(index);
        const copy = await scene.locator('.copy').boundingBox();
        const frame = await scene.locator('figure').boundingBox();
        assert.ok(copy.y + copy.height <= frame.y, width + 'px chapter ' + index);
      }
      if (height >= 540) {
        for (let chapter = 0; chapter < 4; chapter++) {
          const samples = await page.evaluate(async index => {
            const rows = [];
            for (const offset of [-1, 0, 1, 0, -1]) {
              scrollTo({ top: innerHeight * (index + .5) + offset, behavior: 'instant' });
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
              rows.push([...document.querySelectorAll('section')].map(section => ({
                top: section.getBoundingClientRect().top,
                x: section.querySelector('figure').getBoundingClientRect().x,
                copy: Number(getComputedStyle(section.querySelector('.copy')).opacity),
                frame: getComputedStyle(section.querySelector('figure')).visibility
              })));
            }
            await new Promise(resolve => setTimeout(resolve, 520));
            const settled = [...document.querySelectorAll('figure')].map(el => el.getBoundingClientRect().x);
            return { rows, settled };
          }, chapter);
          for (const row of samples.rows) {
            assert.ok(row.filter(scene => scene.copy > .1).length <= 1);
            for (const scene of row.slice(chapter, chapter + 2)) {
              assert.equal(scene.top, 0);
              assert.equal(scene.frame, 'visible');
            }
          }
          assert.ok(samples.rows[0][chapter].x > samples.rows[2][chapter].x);
          assert.equal(samples.rows[0][chapter].x, samples.settled[chapter]);
        }
      }
      await page.locator('nav > a').click();
      await page.waitForFunction(() => innerHeight + scrollY >= document.body.scrollHeight - 1);
      const nav = await page.locator('nav > a').boundingBox();
      const title = await page.locator('footer strong').boundingBox();
      assert.ok(nav.y + nav.height < title.y);
      await page.close();
      console.log('PASS', width, height);
    }
  } finally {
    await browser.close();
  }
})();
