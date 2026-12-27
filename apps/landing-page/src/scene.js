import { clamp, ease, mix } from './math.js';
import { createPainter } from './painter.js';
import { createField } from './particles.js';
import glyphs from './glyphs.bin';

function rect(element) {
  const { left, top, width, height } = element.getBoundingClientRect();
  return { x: left, y: top, w: width, h: height };
}

export function createScene({ clock, progress, reduce, small, isDark = () => false }) {
  const canvas = document.querySelector('#thread');
  const rail = document.querySelector('.rail');
  const mask = document.querySelector('.date-mask');
  const journal = document.querySelector('#diary');
  const privacy = document.querySelector('.privacy-art');
  const closing = document.querySelector('#closing');
  const word = document.querySelector('#signature');
  const book = document.querySelector('.folio');
  const board = document.querySelector('.board-visual');
  const excerpt = document.querySelector('.excerpt');
  const reportRow = excerpt.querySelector('tbody tr');
  const study = document.querySelector('#study');
  const field = createField(glyphs);
  let frame = 0,
    layout;
  let day = 15;
  const mouse = { x: -1000, y: -1000, power: 0, rx: -1000, ry: -1000, tap: -5, touch: false };
  let last = 0,
    lastInput = -6000,
    overArt = false;

  let present,
    contextLost = false;
  try {
    present = createPainter(canvas, () => {
      contextLost = false;
      document.documentElement.classList.add('with-particles');
      invalidate();
    });
  } catch (error) {
    // A driver rejecting a shader shouldn't break navigation or hide the text.
    console.warn('Traday particles unavailable', error);
  }
  if (!present) return { invalidate() {}, pose() {} };

  // Cache geometry while the dots move. Scroll, resize or a chapter change
  // invalidates it. All coordinates are in CSS pixels, including pointer input.
  function measure() {
    const { start, end } = progress();
    const w = canvas.clientWidth,
      h = canvas.clientHeight;
    const scroll = scrollY,
      entry = rect(journal),
      finish = rect(closing);
    // The leaves frame the charts, travel to the first row, then become the two trends.
    const pages = rect(book);
    const report = rect(excerpt);
    const row = rect(reportRow);
    report.rowY = row.y + row.h / 2;
    const plots = rect(board);
    plots.rowY = plots.y + plots.h * 0.54;
    const boardStop = Math.max(1, plots.rowY + scroll - h * 0.54);
    const reportStop = Math.max(boardStop + 1, report.rowY + scroll - h * 0.54);
    const carry = ease(boardStop, reportStop, scroll);
    // On phones the line passes below the last row in both sections.
    report.sweepY = mix(plots.y + plots.h, report.y + report.h, carry) + 42;
    report.sweep = 1 - ease(0, 0.2, carry) + ease(0.85, 1, carry);
    for (const key of ['x', 'y', 'w', 'h', 'rowY']) report[key] = mix(plots[key], report[key], carry);
    const entering =
      scroll < boardStop
        ? 0.5 * clamp(scroll / boardStop)
        : 0.5 + 0.5 * clamp((scroll - reportStop) / Math.max(1, start - reportStop));
    const exiting = clamp((scroll - end) / Math.max(1, entry.y + scroll - end));
    const finalStart = finish.y + scroll - h;
    const finalStop = finish.y + scroll + finish.h * 0.5 - h * 0.5;
    const maxTravel = document.documentElement.scrollHeight - h;
    return {
      width: w,
      height: h,
      book: pages,
      report,
      study: rect(study),
      journal: entry,
      privacy: rect(privacy),
      mask: rect(mask),
      word: rect(word),
      font: parseFloat(getComputedStyle(rail.firstElementChild).fontSize),
      day,
      enter: entering > 0.997 ? 1 : entering,
      exit: exiting < 0.003 ? 0 : exiting > 0.997 ? 1 : exiting,
      finish: clamp((scroll - finalStart) / Math.max(1, Math.min(finalStop, maxTravel) - finalStart)),
      small: small.matches,
      quiet: reduce.matches,
    };
  }

  function follow(now) {
    const delta = Math.min(64, Math.max(1, now - last || 16));
    if (reduce.matches) {
      mouse.power = 0;
      mouse.tap = -5;
    } else {
      const alive = overArt && (!mouse.touch || now - lastInput < 125);
      mouse.power = mix(alive ? 1 : 0, mouse.power, Math.exp(-delta / (alive ? 44 : 74)));
      if (!alive && mouse.power < 0.003) mouse.power = 0;
    }
    last = now;
  }
  function draw(now) {
    frame = 0;
    if (document.hidden || contextLost) return;
    if (!layout) {
      layout = measure();
      const { width, height, quiet, enter, exit } = layout;
      if (!width || !height) return;
      // Bound the backing store on high-resolution external displays.
      const ratio = Math.min(
        2.5,
        Math.max(1.65, devicePixelRatio || 1),
        Math.sqrt(5900000 / (width * height)),
      );
      layout.ratio = ratio;
      const w = Math.round(width * ratio),
        h = Math.round(height * ratio);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      rail.classList.toggle('on-date', width >= 815 && exit > (quiet ? 0.52 : 0.946));
      const legend = quiet ? 1 : ease(0.835, 0.982, enter) * (1 - ease(0, 0.12, exit));
      study.parentElement.style.opacity = String(legend);
    }
    const t = Math.max(0, clock.time(now) / 1000);
    follow(now);
    const n = field.render(layout, t, mouse);
    present(field.points, n, layout.width, layout.height, layout.ratio, field.gloss, isDark());
    if (!reduce.matches) paint();
  }
  function paint() {
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function invalidate() {
    layout = null;
    paint();
  }
  function leaveField() {
    overArt = false;
    paint();
  }
  function pulse(e) {
    if (reduce.matches) return;
    const touch = e.pointerType === 'touch';
    if (e.target.closest('button,a,.board-visual')) {
      leaveField();
      return;
    }
    if (touch && e.type === 'pointermove') return;
    mouse.x = e.clientX;
    mouse.y = e.clientY;
    mouse.touch = touch;
    overArt = true;
    lastInput = performance.now();
    if (e.type === 'pointerdown') {
      mouse.rx = mouse.x;
      mouse.ry = mouse.y;
      mouse.tap = clock.time() / 1000;
    }
    paint();
  }

  document.addEventListener('pointermove', pulse, { passive: true });
  document.addEventListener('pointerdown', pulse, { passive: true });
  document.addEventListener('pointerleave', leaveField);
  document.addEventListener('pointercancel', () => {
    mouse.tap = -5;
    leaveField();
  });
  window.addEventListener('blur', leaveField);
  window.addEventListener('resize', invalidate);
  document.addEventListener('scroll', invalidate, { passive: true });
  document.addEventListener('visibilitychange', invalidate);
  canvas.addEventListener('webglcontextlost', (event) => {
    event.preventDefault();
    contextLost = true;
    document.documentElement.classList.remove('with-particles');
    cancelAnimationFrame(frame);
    frame = 0;
  });
  document.documentElement.classList.add('with-particles');

  return {
    invalidate,
    pose(next, selectedDay, instant) {
      day = selectedDay;
      field.pose(next, clock.time() / 1000, instant || reduce.matches);
      invalidate();
    },
  };
}
