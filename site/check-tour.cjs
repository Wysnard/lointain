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
  const links = chapters.map(() => ({
    setAttribute() { this.active = true; },
    removeAttribute() { this.active = false; }
  }));
  const play = {};
  let pending;
  const context = {
    document: {
      querySelectorAll: selector => selector === 'nav div a' ? links : chapters,
      querySelector: selector => selector === 'nav button' ? play : { addEventListener() {} },
      getElementById: id => { assert.equal(id, 'private'); return { offsetTop: 3200 }; },
      body: { classList: { toggle() {} } }
    },
    scrollY: 0,
    performance: { now: () => 0 },
    requestAnimationFrame(fn) { pending = fn; return 1; },
    cancelAnimationFrame() { pending = undefined; },
    matchMedia: () => motion,
    addEventListener(name, handler) { events[name] = handler; },
    scrollTo(options, y) { context.scrollY = options?.top ?? y; events.scroll(); }
  };
  vm.runInNewContext(source, context);
  assert.equal(play.hidden, !matches);
  for (let y = 4000; y >= 0; y -= 10) {
    context.scrollTo(0, y);
    const active = Math.min(4, Math.round(y / 800));
    assert.deepEqual(links.map(link => link.active), links.map((_, i) => i === active));
    assert.equal(chapters[active].inert, false);
    if (matches) assert.notEqual(chapters[active].style.visibility, 'hidden');
    else assert.ok(chapters.every(c => !c.inert));
  }
  if (matches) {
    play.onclick();
    pending(5200);
    assert.equal(context.scrollY, 800);
    events.wheel();
    assert.equal(pending, undefined);
    play.onclick();
    pending(30000);
    assert.equal(context.scrollY, 3200);
    assert.equal(pending, undefined);
  }
}
