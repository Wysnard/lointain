// Each chapter takes one viewport. Ordinary links keep fragment navigation,
// back/forward and the unenhanced page on the same coordinates.
const chapters = [...document.querySelectorAll('main section')];
const links = [...document.querySelectorAll('nav div a')];
const play = document.querySelector('nav button');
const motion = matchMedia('(min-height: 540px) and (prefers-reduced-motion: no-preference)');
let frame;

function render() {
  const height = chapters[0].offsetHeight;
  const progress = Math.max(0, scrollY / height);
  const current = Math.min(chapters.length - 1, Math.round(progress));
  document.body.classList.toggle('night', current === chapters.length - 1);
  chapters.forEach((scene, index) => {
    const delta = index - progress;
    const active = index === current;
    scene.inert = motion.matches && !active;
    if (active) links[index].setAttribute('aria-current', 'step');
    else links[index].removeAttribute('aria-current');
    // Crossfade the complete browser and painting. Fade the outgoing
    // headline out first so different words never share the same pixels.
    const t = Math.min(1, Math.max(0, (0.8 - delta) / 0.6));
    scene.style.opacity = motion.matches ? t * t * (3 - 2 * t) : '';
    const copy = Math.min(1, Math.max(0, (0.5 - Math.abs(delta)) / 0.18));
    scene.style.setProperty('--copy', motion.matches ? copy : 1);
    // The first two chapters share a painting. Move it as one layer.
    const distance = index === 1 ? progress : -delta;
    scene.style.setProperty('--zoom', motion.matches ? 1.035 + Math.max(-1, Math.min(1, distance)) * .035 : 1);
  });
}

function pause() {
  cancelAnimationFrame(frame);
  frame = undefined;
  play.textContent = '▶ Play';
}

function configure() {
  pause();
  play.hidden = !motion.matches;
  document.body.classList.toggle('tour', motion.matches);
  render();
}

play.onclick = () => {
  if (frame !== undefined) return pause();
  const end = document.getElementById('private').offsetTop;
  const start = scrollY >= end - 1 ? 0 : scrollY;
  const then = performance.now();
  function advance(now) {
    const next = Math.min(end, start + (now - then) * chapters[0].offsetHeight / 5200);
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
