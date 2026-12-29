import { stocks } from './stocks.js';
import { formatStockAria } from './i18n.js';

function sparkline(closes) {
  const low = Math.min(...closes);
  const span = Math.max(...closes) - low || 1;
  const y = (price) => (31 - ((price - low) / span) * 27).toFixed(1);
  const points = closes.map((price, i) => `${((90 * i) / (closes.length - 1)).toFixed(1)},${y(price)}`);
  return `<svg class="spark" aria-hidden="true" viewBox="-1 0 94 36">
    <polyline points="${points.join(' ')}"/>
    <circle cx="90" cy="${y(closes.at(-1))}" r="2.35"/>
  </svg>`;
}

function markMarkup(mark) {
  return `<svg class="mark" aria-hidden="true"><use href="#${mark}"/></svg>`;
}

export function quoteMarkup({ mark, price, change }) {
  const delta = (change < 0 ? '−' : '+') + Math.abs(change).toFixed(2) + '%';
  return `${markMarkup(mark)}
    <span class="quote-price">$${price.toFixed(2)}</span>
    <span class="quote-change">${delta}</span>`;
}

// Move the original buttons across the viewport. Wrap only when a button has
// left the mask, so there are no duplicate focus targets or visible seams.
export function wallOffset(position, length) {
  return position - length * Math.floor(position / length + 0.5);
}

export function setupWall(reduce, onSelect, i18n) {
  const wall = document.querySelector('#stocks');
  const toggle = document.querySelector('#rotation');
  const buttons = stocks.map((stock, index) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'stock';
    button.dataset.index = index;
    button.innerHTML = markMarkup(stock.mark) + sparkline(stock.closes);
    wall.append(button);
    return button;
  });
  let position = 0;

  function refreshLabels() {
    buttons.forEach((button, index) => {
      const { price, change } = stocks[index];
      const label = formatStockAria({ index, price, change, lang: i18n.lang });
      button.setAttribute('aria-label', label);
      button.title = label;
    });
    toggle.setAttribute('aria-label', paused ? i18n.t.playWall : i18n.t.pauseWall);
  }

  function layout() {
    buttons.forEach((button, i) => {
      const x = wallOffset(i + position, buttons.length) - 0.5;
      button.style.transform = 'translate3d(' + (100 * x).toFixed(3) + '%,0,0)';
    });
  }

  let visible = false;
  let paused = reduce.matches;
  let hover = false;
  let drag = null;
  let frame = 0;
  let last = 0;
  function advance(now) {
    const seconds = Math.max(0, Math.min(64, now - last)) / 1000;
    last = now;
    position = wallOffset(position - seconds * 0.11, buttons.length);
    layout();
    frame = requestAnimationFrame(advance);
  }

  function sync() {
    toggle.classList.toggle('paused', paused);
    toggle.setAttribute('aria-label', paused ? i18n.t.playWall : i18n.t.pauseWall);
    const stopped =
      paused || hover || drag || !visible || document.hidden || wall.querySelector(':focus-visible');
    if (stopped) {
      cancelAnimationFrame(frame);
      frame = 0;
    } else if (!frame) {
      last = performance.now();
      frame = requestAnimationFrame(advance);
    }
  }
  toggle.onclick = () => {
    paused = !paused;
    sync();
  };
  reduce.addEventListener('change', () => {
    paused = reduce.matches;
    sync();
  });
  document.addEventListener('visibilitychange', sync);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    sync();
  }).observe(wall);
  wall.addEventListener('pointerenter', (e) => {
    hover = e.pointerType === 'mouse';
    sync();
  });
  wall.addEventListener('pointerleave', () => {
    hover = false;
    sync();
  });
  wall.addEventListener('focusout', () => queueMicrotask(sync));

  function selectIndex(index, center = true) {
    buttons.forEach((button, i) => {
      button.setAttribute('aria-pressed', String(i === index));
      button.tabIndex = i === index ? 0 : -1;
    });
    if (center) {
      position = -index;
      layout();
    }
  }

  function select(button, center) {
    const index = Number(button.dataset.index);
    selectIndex(index, center);
    onSelect(stocks[index]);
  }

  selectIndex(0);
  refreshLabels();
  let moved = false;
  wall.addEventListener('focusin', (e) => {
    if (e.target.matches(':focus-visible')) {
      position = -Number(e.target.dataset.index);
      layout();
    }
    sync();
  });
  wall.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    const step = e.key === 'ArrowLeft' ? -1 : 1;
    e.preventDefault();
    const next = buttons[(buttons.indexOf(e.target) + step + buttons.length) % buttons.length];
    select(next, true);
    next.focus({ preventScroll: true });
  });
  wall.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary || e.button !== 0 || drag) return;
    const button = e.target.closest('button');
    if (!button) return;
    moved = false;
    button.setPointerCapture(e.pointerId);
    drag = {
      id: e.pointerId,
      x: e.clientX,
      position,
      width: button.getBoundingClientRect().width,
    };
    sync();
  });
  wall.addEventListener('pointermove', (e) => {
    if (drag?.id !== e.pointerId) return;
    const dx = e.clientX - drag.x;
    if (!moved && Math.abs(dx) < 6) return;
    moved = true;
    position = drag.position + dx / drag.width;
    layout();
  });
  wall.addEventListener('click', (e) => {
    if (moved && e.detail) return;
    const button = e.target.closest('button');
    // Keep a clicked company under the pointer. Keyboard and peer selections center it.
    if (button) select(button, !e.detail);
  });
  function endDrag(e) {
    if (drag?.id !== e.pointerId) return;
    drag = null;
    sync();
  }
  window.addEventListener('pointerup', endDrag);
  window.addEventListener('pointercancel', endDrag);

  return { refreshLabels, selectIndex };
}
