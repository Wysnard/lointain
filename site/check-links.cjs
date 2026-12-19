// Run after site/build.sh with Playwright on NODE_PATH.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { pathToFileURL } = require('node:url');

(async () => {
  const browser = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] });
  try {
    for (const [width, height] of [[320, 568], [1440, 900], [390, 844], [640, 360], [360, 640]]) {
      const page = await browser.newPage({ viewport: { width, height } });
      await page.goto(pathToFileURL('target/site/index.html').href);
      page.setDefaultTimeout(3000);
      for (const index of [4, 3, 2, 1, 0]) {
        const link = page.locator('nav div a').nth(index);
        await link.click();
        await page.waitForFunction(id => Math.abs(document.getElementById(id).getBoundingClientRect().top) < 1,
          (await link.getAttribute('href')).slice(1));
        await page.waitForFunction(i => document.querySelectorAll('nav div a')[i].hasAttribute('aria-current'), index);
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
                alpha: Number(getComputedStyle(section).opacity),
                copy: Number(getComputedStyle(section.querySelector('.copy')).opacity),
                frame: getComputedStyle(section.querySelector('figure')).visibility
              })));
            }
            await new Promise(resolve => setTimeout(resolve, 520));
            const settled = [...document.querySelectorAll('section')].map(section =>
              Number(getComputedStyle(section).opacity));
            return { rows, settled };
          }, chapter);
          for (const row of samples.rows) {
            assert.ok(row.filter(scene => scene.copy > .1).length <= 1);
            for (const scene of row.slice(chapter, chapter + 2)) {
              assert.equal(scene.top, 0);
              assert.equal(scene.frame, 'visible');
            }
          }
          assert.equal(samples.settled[chapter], 1);
          assert.equal(samples.settled[chapter + 1], 0);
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
