// Each chapter takes one viewport. Ordinary links keep fragment navigation,
// back/forward and the unenhanced page on the same coordinates.
const chapters = [...document.querySelectorAll('main section')];
const paintings = [...document.querySelectorAll('.paintings > div')];
const motion = matchMedia('(min-height: 540px) and (prefers-reduced-motion: no-preference)');
let selected = -1;
let height;

function render() {
  if (!height || height <= 0) return;
  const progress = Math.min(chapters.length - 1, Math.max(0, scrollY / height));
  const current = Math.min(chapters.length - 1, Math.round(progress));
  if (selected !== current) document.body.classList.toggle('night', current === chapters.length - 1);
  chapters.forEach((scene, index) => {
    const delta = index - progress;
    const active = index === current;
    if (selected !== current) {
      scene.inert = motion.matches && !active;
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

function configure() {
  selected = -1;
  height = (chapters[0] && chapters[0].offsetHeight) || innerHeight;
  render();
  document.body.classList.toggle('tour', motion.matches);
}

addEventListener('scroll', render, { passive: true });
addEventListener('resize', configure);
motion.addEventListener('change', configure);
configure();
