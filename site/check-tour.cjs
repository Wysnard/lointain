// Run with node site/check-tour.cjs. Exercise the production script against a virtual scroll clock.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const source = fs.readFileSync('site/horizon/tour.js', 'utf8');
for (const matches of [false, true]) {
  const events = {};
  const classes = {};
  const motion = { matches, addEventListener(name, handler) { events['motion ' + name] = handler; } };
  const mkProps = () => {
    const props = {};
    return {
      props,
      style: {
        visibility: '',
        setProperty(k, v) { props[k] = String(v); }
      }
    };
  };
  const chapters = Array.from({ length: 6 }, () => ({ offsetHeight: 800, ...mkProps() }));
  const paintings = Array.from({ length: 6 }, () => mkProps());
  const context = {
    document: {
      querySelectorAll: (sel) => (sel === '.paintings > div' ? paintings : chapters),
      body: { classList: { toggle(name, on) { classes[name] = Boolean(on); } } }
    },
    scrollY: 0,
    innerHeight: 800,
    matchMedia: () => motion,
    addEventListener(name, handler) { events[name] = handler; },
    scrollTo(options, y) { context.scrollY = options?.top ?? y; events.scroll(); }
  };
  vm.runInNewContext(source, context);
  assert.equal(classes.tour, matches, 'the page slides only when motion is welcome');
  assert.equal(classes.night, false, 'first chapter is not night');
  for (let y = 5000; y >= 0; y -= 10) {
    context.scrollTo(0, y);
    const active = Math.min(5, Math.round(y / 800));
    assert.equal(classes.night, active === 5, 'night class toggles exclusively on the final chapter');
    assert.deepEqual(chapters.map(c => c.inert), chapters.map((_, i) => matches && i !== active));
    assert.equal(chapters[active].inert, false);
    // CSS custom properties are written and never NaN.
    chapters.forEach((c, i) => {
      assert.ok(c.props['--slide'] && !c.props['--slide'].includes('NaN'), `chapter ${i} --slide valid`);
      assert.ok(c.props['--caption'] !== undefined && !c.props['--caption'].includes('NaN'), `chapter ${i} --caption valid`);
      assert.ok(paintings[i].props['--sky'] !== undefined && !paintings[i].props['--sky'].includes('NaN'), `painting ${i} --sky valid`);
      assert.ok(paintings[i].props['--zoom'] !== undefined && !paintings[i].props['--zoom'].includes('NaN'), `painting ${i} --zoom valid`);
      assert.equal(c.style.visibility, matches && Math.abs(i - Math.min(5, y / 800)) >= 1 ? 'hidden' : '');
    });
    if (matches) assert.notEqual(chapters[active].style.visibility, 'hidden');
    else assert.ok(chapters.every(c => !c.inert));
  }
  // Zero height must guard cleanly against division by zero / NaN.
  chapters.forEach(c => { c.offsetHeight = 0; });
  context.innerHeight = 0;
  events.resize();
  context.scrollTo(0, 400);
  chapters.forEach((c, i) => {
    assert.ok(!c.props['--slide'].includes('NaN'), `zero-height chapter ${i} --slide must not be NaN`);
    assert.ok(!paintings[i].props['--zoom'].includes('NaN'), `zero-height painting ${i} --zoom must not be NaN`);
  });
  chapters.forEach(c => { c.offsetHeight = 800; });
  context.innerHeight = 800;
  events.resize();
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
