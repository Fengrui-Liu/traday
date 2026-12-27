import { setupBoard } from './board.js';
import { studyQuarters } from './stocks.js';
import { createClock } from './clock.js';
import { createScene } from './scene.js';
import { createThemeController } from './theme.js';
import {
  createI18n,
  formatCashPhrase,
  formatCashReading,
  formatDateline,
  formatPickDayAria,
  formatStudyAria,
} from './i18n.js';

const $ = (s) => document.querySelector(s),
  all = (s) => [...document.querySelectorAll(s)];
const reduce = matchMedia('(prefers-reduced-motion:reduce)'),
  small = matchMedia(
    '(max-width:700px), (min-height:870px) and (max-width:1024px) and (max-aspect-ratio:19/20)',
  );
const { min, max } = Math;
function tween(el, frames, ms) {
  if (!reduce.matches && el.animate)
    el.animate(frames, { duration: ms, easing: 'cubic-bezier(.26,.66,.15,1)' });
}

const theme = createThemeController();
const i18n = createI18n();
i18n.applyDom();

const board = setupBoard(reduce, i18n);
const timeline = $('#research'),
  pin = $('.pinned'),
  study = $('#study'),
  journal = $('#diary'),
  rail = $('.rail');
const metrics = [$('#margin'), $('#cash')];
let step = 0,
  quarter = 1,
  day = 15,
  manualQuarter = false,
  manualDay = location.hash === '#diary';
const pressed = (selector, val) =>
  all('[' + selector + ']').forEach((b) =>
    b.setAttribute('aria-pressed', String(+b.getAttribute(selector) === val)),
  );

const chapterStops = [0, 1.12, 2.16];
const clock = createClock();
const scene = createScene({ clock, progress, reduce, small, isDark: theme.isDark });

theme.subscribe(() => {
  scene.invalidate();
});

const langToggle = $('#lang-toggle');
const themeToggle = $('#theme-toggle');
if (langToggle) langToggle.onclick = () => i18n.toggle();
if (themeToggle) themeToggle.onclick = () => theme.toggle();

function updateStory(instant = false) {
  const tag = step === 2 ? 'd' + day : step === 1 ? 'cash' : 'trend';
  for (const node of all('[data-copy], [data-label]')) {
    const copy = 'copy' in node.dataset;
    const active = copy ? node.dataset.copy === tag : +node.dataset.label === step;
    node.classList.toggle(copy ? 'active' : 'shown', active);
    node.setAttribute('aria-hidden', String(!active));
  }
  pressed('data-at', step);
  pressed('data-quarter', quarter);
  pressed('data-day', day);
  $('#period').hidden = step === 2;
  $('#dates').hidden = step !== 2;
  const { margin, cash } = studyQuarters[quarter];
  const dayCopy = i18n.t.days[day];
  metrics[0].textContent = margin.toFixed(1);
  metrics[1].textContent = formatCashReading(cash, i18n.lang);
  $('#cash-value').textContent = formatCashPhrase(cash, i18n.lang);
  $('#dateline').textContent = formatDateline(dayCopy.target, dayCopy.version, i18n.lang);
  study.setAttribute(
    'aria-label',
    formatStudyAria({ step, quarter, day, margin, cash, target: dayCopy.target, lang: i18n.lang }),
  );
  scene.pose(step === 2 ? day : step * 2 + quarter, day, instant);
}

// Manual choices are shared across sections and survive navigation.
function setQuarter(q) {
  clock.clearCue();
  manualQuarter = true;
  if (q === quarter) return;
  quarter = q;
  updateStory();
  for (const el of step === 0 ? metrics : [$('#cash-value')])
    tween(
      el,
      [
        { opacity: 0.15, transform: 'translateY(5px)' },
        { opacity: 1, transform: 'translateY(0)' },
      ],
      400,
    );
}
function chooseDay(d) {
  if (step === 2) clock.clearCue();
  manualDay = true;
  if (day === d) return;
  day = d;
  updateJournal(true);
  updateStory();
}
function setStep(s) {
  if (s === step) return;
  clock.clearCue();
  step = s;
  if (!reduce.matches && s === 1 && !manualQuarter) {
    quarter = 0;
    clock.later(() => {
      if (step !== 1 || manualQuarter) return;
      quarter = 1;
      updateStory();
    }, 1520);
  } else if (
    !reduce.matches &&
    s === 2 &&
    !manualDay &&
    timeline.getBoundingClientRect().bottom > innerHeight * 0.8
  ) {
    day = 14;
    updateJournal(false);
    clock.later(() => {
      if (step !== 2 || manualDay) return;
      day = 15;
      updateJournal(true);
      updateStory();
    }, 2430);
  } else if (s === 0 && !manualQuarter) quarter = 1;
  updateStory();
}
for (const b of all('[data-quarter]')) b.onclick = () => setQuarter(+b.dataset.quarter);
for (const b of all('[data-day]')) b.onclick = () => chooseDay(+b.dataset.day);
for (const b of all('[data-go]')) b.onclick = () => chooseDay(+b.dataset.go);
for (let i = 11; i <= 18; i++) {
  const k = document.createElement('button');
  k.textContent = i;
  if (i === 14 || i === 15) {
    k.dataset.pick = i;
    k.setAttribute('aria-label', formatPickDayAria(i, i18n.lang));
    k.onclick = () => chooseDay(i);
  } else {
    k.disabled = true;
    k.setAttribute('aria-hidden', 'true');
  }
  rail.append(k);
}
function centerRail() {
  const count = small.matches ? 5 : 7;
  rail.style.transform = 'translateX(' + (((count - 1) / 2 - (day - 11)) * 100) / count + '%)';
}
function updateJournal(fade) {
  const data = i18n.t.days[day];
  pressed('data-pick', day);
  all('[data-go]').forEach((b) => (b.disabled = +b.dataset.go === day));
  $('#entry-date').textContent = data.dateLabel;
  $('#entry-date').setAttribute('datetime', '2026-12-' + day);
  $('#entry-title').textContent = data.title;
  const rev = $('#entry-rev');
  if (rev) rev.textContent = data.version;
  $('#entry-summary').textContent = data.summary;
  $('#next').textContent = data.next;
  centerRail();
  if (fade)
    tween(
      $('.record'),
      [
        { opacity: 0.18, transform: 'translateY(9px)' },
        { opacity: 1, transform: 'translateY(0)' },
      ],
      500,
    );
}

i18n.subscribe(() => {
  for (const button of all('[data-pick]')) {
    button.setAttribute('aria-label', formatPickDayAria(+button.dataset.pick, i18n.lang));
  }
  board.refreshLocale();
  updateJournal(false);
  updateStory(true);
  scene.invalidate();
});

// Resolve the sticky track from the CSS layout, including the vertical centering on tall screens.
function progress() {
  const r = timeline.getBoundingClientRect();
  const offset = parseFloat(getComputedStyle(pin).top) || 0,
    travel =
      (r.height - pin.offsetHeight) / Number(getComputedStyle(timeline).getPropertyValue('--spans'));
  const start = scrollY + r.top - offset;
  return { start, end: start + r.height - pin.offsetHeight, travel, at: (offset - r.top) / travel };
}
function navigate(s) {
  const { start, travel } = progress();
  window.scrollTo({
    top: start + travel * chapterStops[s],
    behavior: reduce.matches ? 'instant' : 'smooth',
  });
}
all('[data-at]').forEach((b) => (b.onclick = () => navigate(+b.dataset.at)));
let raf = 0;
function sync() {
  raf = 0;
  const { at } = progress();
  const next = at < 0.64 ? 0 : at < 1.65 ? 1 : 2;
  setStep(next);
  const area = timeline.getBoundingClientRect();
  if (!manualDay && step === 2 && day === 14 && area.bottom < innerHeight * 0.55) {
    clock.clearCue();
    day = 15;
    updateJournal(false);
    updateStory();
  }
}
function queueSync() {
  if (!raf) raf = requestAnimationFrame(sync);
}
document.addEventListener('scroll', queueSync, { passive: true });

for (const el of [timeline, journal]) {
  let x = 0,
    y = 0;
  el.addEventListener(
    'touchstart',
    (e) => {
      x = e.touches[0].clientX;
      y = e.touches[0].clientY;
    },
    { passive: true },
  );
  el.addEventListener(
    'touchend',
    (e) => {
      const dx = e.changedTouches[0].clientX - x,
        dy = e.changedTouches[0].clientY - y;
      if (Math.abs(dx) < 55 || Math.abs(dx) < 2 * Math.abs(dy)) return;
      if (el === journal) chooseDay(dx < 0 ? 15 : 14);
      else navigate(min(2, max(0, step + (dx < 0 ? 1 : -1))));
    },
    { passive: true },
  );
  el.addEventListener('keydown', (e) => {
    if (!['ArrowLeft', 'ArrowRight'].includes(e.key)) return;
    const right = e.key === 'ArrowRight';
    e.preventDefault();
    if (el === journal) {
      chooseDay(right ? 15 : 14);
      $('[data-pick="' + day + '"]').focus({ preventScroll: true });
    } else if (e.target.closest('#dates')) {
      chooseDay(right ? 15 : 14);
      $('[data-day="' + day + '"]').focus({ preventScroll: true });
    } else if (e.target.closest('#period')) {
      setQuarter(+right);
      $('[data-quarter="' + quarter + '"]').focus({ preventScroll: true });
    } else {
      const to = min(2, max(0, step + (right ? 1 : -1)));
      navigate(to);
      $('[data-at="' + to + '"]').focus({ preventScroll: true });
    }
  });
}
reduce.addEventListener('change', () => {
  if (!reduce.matches) {
    scene.invalidate();
    return;
  }
  clock.clearCue();
  if (!manualQuarter) quarter = 1;
  if (!manualDay) day = 15;
  updateJournal(false);
  updateStory(true);
});

function resize() {
  centerRail();
  scene.invalidate();
  queueSync();
}
const response = new ResizeObserver(resize);
for (const item of [
  study,
  pin,
  journal,
  $('.board-visual'),
  $('.excerpt'),
  $('.privacy-art'),
  $('#thread'),
  $('#signature'),
  document.body,
])
  response.observe(item);
small.addEventListener('change', resize);
window.addEventListener('pageshow', resize);
updateJournal(false);
updateStory(true);
sync();
