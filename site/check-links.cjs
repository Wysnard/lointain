// Run after site/build.sh with Playwright on NODE_PATH.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { pathToFileURL } = require('node:url');

(async () => {
  const browser = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] });
  try {
    for (const [width, height] of [[1440, 900], [390, 844], [640, 360], [360, 640]]) {
      const page = await browser.newPage({ viewport: { width, height } });
      await page.goto(pathToFileURL('target/site/index.html').href);
      page.setDefaultTimeout(3000);
      for (const index of [4, 3, 2, 1, 0]) {
        const link = page.locator('nav div a').nth(index);
        await link.click();
        await page.waitForFunction(i => document.querySelectorAll('nav div a')[i].hasAttribute('aria-current'), index);
        const scene = page.locator('section').nth(index);
        const copy = await scene.locator('.copy').boundingBox();
        const frame = await scene.locator('figure').boundingBox();
        assert.ok(copy.y + copy.height <= frame.y, width + 'px chapter ' + index);
      }
      if (height >= 540) {
        for (const fraction of [.3, .5, .7]) {
          await page.evaluate(f => scrollTo(0, innerHeight * f), fraction);
          await page.waitForTimeout(80);
          assert.equal(await page.locator('.copy:visible').count(), 1);
        }
      }
      await page.locator('nav > a').click();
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
