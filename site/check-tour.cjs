// Run with node site/check-tour.cjs. Exercise the production script against a virtual scroll clock.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const source = fs.readFileSync('site/horizon/tour.js', 'utf8');
for (const matches of [false, true]) {
  const events = {};
  const classes = {};
  const motion = { matches, addEventListener(name, handler) { events['motion ' + name] = handler; } };
  const chapters = Array.from({ length: 5 }, () => ({
    offsetHeight: 800, style: { setProperty() {} }
  }));
  const context = {
    document: {
      querySelectorAll: () => chapters,
      body: { classList: { toggle(name, on) { classes[name] = on; } } }
    },
    scrollY: 0,
    matchMedia: () => motion,
    addEventListener(name, handler) { events[name] = handler; },
    scrollTo(options, y) { context.scrollY = options?.top ?? y; events.scroll(); }
  };
  vm.runInNewContext(source, context);
  assert.equal(classes.tour, matches, 'the page slides only when motion is welcome');
  for (let y = 4000; y >= 0; y -= 10) {
    context.scrollTo(0, y);
    const active = Math.min(4, Math.round(y / 800));
    assert.deepEqual(chapters.map(c => c.inert), chapters.map((_, i) => matches && i !== active));
    assert.equal(chapters[active].inert, false);
    // Only while the chapters slide does a chapter off screen hide; without motion all are on the page.
    chapters.forEach((c, i) => assert.equal(c.style.visibility, matches && Math.abs(i - Math.min(4, y / 800)) >= 1 ? 'hidden' : ''));
    if (matches) assert.notEqual(chapters[active].style.visibility, 'hidden');
    else assert.ok(chapters.every(c => !c.inert));
  }
  // The setting changed while the page is open, and a window made taller.
  motion.matches = !matches;
  events['motion change']();
  assert.equal(classes.tour, !matches);
  assert.equal(chapters.some(c => c.inert), !matches);
  chapters.forEach(c => { c.offsetHeight = 1000; });
  events.resize();
  context.scrollTo(0, 2000);
  assert.deepEqual(chapters.map(c => c.inert), chapters.map((_, i) => !matches && i !== 2));
}
