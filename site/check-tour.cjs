// Run with node site/check-tour.cjs. Exercise the production script against a virtual scroll clock.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const source = fs.readFileSync('site/horizon/tour.js', 'utf8');
for (const matches of [false, true]) {
  const events = {};
  const motion = { matches, addEventListener() {} };
  const chapters = Array.from({ length: 5 }, () => ({
    offsetHeight: 800, style: { setProperty() {} }
  }));
  const context = {
    document: {
      querySelectorAll: () => chapters,
      body: { classList: { toggle() {} } }
    },
    scrollY: 0,
    matchMedia: () => motion,
    addEventListener(name, handler) { events[name] = handler; },
    scrollTo(options, y) { context.scrollY = options?.top ?? y; events.scroll(); }
  };
  vm.runInNewContext(source, context);
  for (let y = 4000; y >= 0; y -= 10) {
    context.scrollTo(0, y);
    const active = Math.min(4, Math.round(y / 800));
    assert.deepEqual(chapters.map(c => c.inert), chapters.map((_, i) => matches && i !== active));
    assert.equal(chapters[active].inert, false);
    if (matches) assert.notEqual(chapters[active].style.visibility, 'hidden');
    else assert.ok(chapters.every(c => !c.inert));
  }
}
