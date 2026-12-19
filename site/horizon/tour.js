// Each chapter takes one viewport. Ordinary links keep fragment navigation,
// back/forward and the unenhanced page on the same coordinates.
const chapters = [...document.querySelectorAll('main section')];
const links = [...document.querySelectorAll('nav div a')];
const paintings = [...document.querySelectorAll('.paintings > div')];
const play = document.querySelector('nav button');
const motion = matchMedia('(min-height: 540px) and (prefers-reduced-motion: no-preference)');
let frame;
let selected = -1;
let height;

function render() {
  const progress = Math.min(chapters.length - 1, Math.max(0, scrollY / height));
  const current = Math.min(chapters.length - 1, Math.round(progress));
  if (selected !== current) document.body.classList.toggle('night', current === chapters.length - 1);
  chapters.forEach((scene, index) => {
    const delta = index - progress;
    const active = index === current;
    if (selected !== current) {
      scene.inert = motion.matches && !active;
      if (active) links[index].setAttribute('aria-current', 'step');
      else links[index].removeAttribute('aria-current');
    }
    // Slide opaque pages through one viewport. No animation clock or
    // queued transitions: the same scroll offset always draws the same frame.
    const x = Math.min(1, Math.abs(delta));
    const shift = Math.sign(delta) * x * x * (3 - 2 * x);
    scene.style.setProperty('--slide', shift * 100 + 'vw');
    scene.style.setProperty('--caption', Math.max(0, 1 - x * 2));
    paintings[index].style.setProperty('--sky', 1 - Math.max(0, shift));
    scene.style.visibility = motion.matches && x >= 1 ? 'hidden' : '';
    // The first two chapters share a painting. Move it as one layer.
    const distance = index === 1 ? progress : -delta;
    paintings[index].style.setProperty('--zoom', 1.035 + Math.max(-1, Math.min(1, distance)) * .035);
  });
  selected = current;
}

function pause() {
  cancelAnimationFrame(frame);
  frame = undefined;
  play.textContent = '▶ Play';
}

function configure() {
  pause();
  play.hidden = !motion.matches;
  selected = -1;
  height = chapters[0].offsetHeight;
  render();
  document.body.classList.toggle('tour', motion.matches);
}

play.onclick = () => {
  if (frame !== undefined) return pause();
  const end = document.getElementById('private').offsetTop;
  const start = scrollY >= end - 1 ? 0 : scrollY;
  const then = performance.now();
  function advance(now) {
    const next = Math.min(end, start + (now - then) * height / 5200);
    scrollTo({ top: next, behavior: 'instant' });
    if (next < end) frame = requestAnimationFrame(advance);
    else pause();
  }
  play.textContent = 'Ⅱ Pause';
  frame = requestAnimationFrame(advance);
};

for (const event of ['wheel', 'touchstart', 'keydown', 'hashchange']) {
  addEventListener(event, pause, { passive: true });
}
document.querySelector('main').addEventListener('click', event => {
  if (event.target.closest('a')) pause();
});
addEventListener('scroll', render, { passive: true });
addEventListener('resize', configure);
motion.addEventListener('change', configure);
configure();
