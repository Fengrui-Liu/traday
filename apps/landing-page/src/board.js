import { stocks } from './stocks.js';
import { quoteMarkup, setupWall } from './wall.js';
import {
  formatBoardValueText,
  formatCashReading,
  formatPercentileLabel,
  formatPriceSession,
} from './i18n.js';

export function boardPrompt(t, view, quarters) {
  if (view === 'cash') {
    return [quarters === 4 ? t.promptCashStartShort : t.promptCashStart, t.promptCashText];
  }
  if (view === 'valuation') return [t.promptValuationStart, t.promptValuationText];
  return [t.promptPeersStart, t.promptPeersText];
}

// A negative cash reading extends below the same zero line as positive bars.
export function cashBar(value, low, high) {
  const scale = 130 / (high - low || 1);
  const zero = 138 + low * scale;
  return { zero, top: zero - Math.max(value, 0) * scale, height: Math.abs(value) * scale };
}

// Both plots allocate the same horizontal slot to each quarter. Keep the
// vertical scale of each metric stable when narrowing the date range.
function plot(row, data, full) {
  const metric = row.dataset.plot;
  const isLine = metric === 'margin';
  const values = full.map((d) => d[metric]);
  const min = isLine ? Math.floor(Math.min(...values)) - 1 : Math.min(0, ...values) * 1.1;
  const max = isLine ? Math.ceil(Math.max(...values)) + 1 : Math.max(0, ...values) * 1.1;
  const x = (i) => ((i + 0.5) * 400) / data.length;
  const y = (d) => 138 - ((d[metric] - min) / (max - min)) * 130;

  const baseline = isLine ? 138 : cashBar(0, min, max).zero;
  const grid = [8, 73, baseline].map((h) => `<path class="guide" d="M0 ${h}H400"/>`).join('');
  const line = data.map((d, i) => `${x(i)},${y(d)}`).join(' ');
  const width = data.length === 8 ? 24 : 40;
  const drawing = isLine
    ? `
      <defs>
        <linearGradient id="wash" x1="0" x2="0" y1="0" y2="1">
          <stop stop-color="var(--halo)" stop-opacity=".2"/>
          <stop offset="1" stop-color="var(--halo)" stop-opacity="0"/>
        </linearGradient>
      </defs>
      <polygon fill="url(#wash)" points="${x(0)},138 ${line} ${x(data.length - 1)},138"/>
      <polyline class="trend" points="${line}"/>`
    : '';
  const marks = data
    .map((d, i) => {
      if (isLine)
        return `<g transform="translate(${x(i)} ${y(d)})"><circle class="halo" r="11"/><circle r="4"/></g>`;
      const bar = cashBar(d.cash, min, max);
      return `<g><rect x="${x(i) - width / 2}" y="${bar.top}" width="${width}" height="${bar.height}" rx="3.5"/></g>`;
    })
    .join('');
  const axis = data
    .map(({ period }, i) => {
      const [year, q] = period.split(' ');
      const prefix = i === 0 || q === 'Q1' ? year.slice(-2) + ' ' : '';
      return `<span>${prefix}${q}</span>`;
    })
    .join('');
  const chart = row.querySelector('.chart');
  chart.setAttribute('aria-valuemin', 1);
  chart.setAttribute('aria-valuemax', data.length);
  chart.innerHTML = `
    <svg aria-hidden="true" viewBox="0 0 400 144" preserveAspectRatio="none">
      ${grid}${drawing}${marks}
    </svg>
    <div aria-hidden="true" class="axis">${axis}</div>`;
}

function plotPriceTrend(chart, closes, activeDay) {
  const low = Math.min(...closes);
  const high = Math.max(...closes);
  const pad = Math.max((high - low) * 0.14, 0.5);
  const min = low - pad;
  const max = high + pad;
  const x = (i) => (i * 392) / (closes.length - 1) + 4;
  const y = (price) => 136 - ((price - min) / (max - min || 1)) * 124;
  const line = closes.map((p, i) => `${x(i).toFixed(1)},${y(p).toFixed(1)}`).join(' ');
  const grid = [12, 74, 136].map((h) => `<path class="guide" d="M0 ${h}H400"/>`).join('');
  const cx = x(activeDay).toFixed(1);
  const cy = y(closes[activeDay]).toFixed(1);
  chart.setAttribute('aria-valuemin', 1);
  chart.setAttribute('aria-valuemax', closes.length);
  chart.innerHTML = `
    <svg aria-hidden="true" viewBox="0 0 400 144" preserveAspectRatio="none">
      <defs>
        <linearGradient id="price-wash" x1="0" x2="0" y1="0" y2="1">
          <stop stop-color="var(--halo)" stop-opacity=".22"/>
          <stop offset="1" stop-color="var(--halo)" stop-opacity="0"/>
        </linearGradient>
      </defs>
      ${grid}
      <polygon fill="url(#price-wash)" points="${x(0).toFixed(1)},136 ${line} ${x(closes.length - 1).toFixed(1)},136"/>
      <polyline class="trend" points="${line}"/>
      <g class="current" transform="translate(${cx} ${cy})">
        <circle class="halo" r="11"/>
        <circle r="4.2"/>
      </g>
    </svg>
    <div aria-hidden="true" class="axis price-axis">
      <span>$${low.toFixed(0)}</span>
      <span>$${((low + high) / 2).toFixed(0)}</span>
      <span class="current">$${high.toFixed(0)}</span>
    </div>`;
}

function renderValuationBand(container, stock, t) {
  const { min, p25, median, p75, max } = stock.peBand;
  const pos = (v) => (((v - min) / (max - min || 1)) * 100).toFixed(2);
  const p25Left = pos(p25);
  const p75Width = (((p75 - p25) / (max - min || 1)) * 100).toFixed(2);
  const medianLeft = pos(median);
  const currentLeft = Math.max(0, Math.min(100, Number(pos(stock.pe)))).toFixed(2);
  container.innerHTML = `
    <div class="band-rail" aria-hidden="true">
      <div class="band-iqr" style="left:${p25Left}%;width:${p75Width}%"></div>
      <div class="band-median" style="left:${medianLeft}%"></div>
      <div class="band-marker" style="left:${currentLeft}%"></div>
    </div>
    <div class="band-ticks">
      <span><b>${t.valuationLow}</b> ${min.toFixed(1)}×</span>
      <span><b>${t.valuationMedian}</b> ${median.toFixed(1)}×</span>
      <span><b>${t.valuationHigh}</b> ${max.toFixed(1)}×</span>
    </div>
    <p class="band-range-note">${t.valuationRangeLabel} · P25 ${p25.toFixed(1)}× – P75 ${p75.toFixed(1)}×</p>`;
}

export function setupBoard(reduce, i18n) {
  const board = document.querySelector('.board-visual');
  const cashPanel = board.querySelector('[data-view-panel="cash"]');
  const valuationPanel = board.querySelector('[data-view-panel="valuation"]');
  const peersPanel = board.querySelector('[data-view-panel="peers"]');
  const rows = [...cashPanel.querySelectorAll('.plot')];
  const periodEl = board.querySelector('#board-period');
  const source = board.querySelector('#board-source');
  const rangeGroup = board.querySelector('.range');
  const buttons = board.querySelectorAll('[data-range]');
  const viewButtons = board.querySelectorAll('[data-view]');
  const dialogue = board.querySelector('.prompt-dialogue');
  const promptStart = board.querySelector('#prompt-start');
  const promptText = board.querySelector('#prompt-text');
  const heading = board.querySelector('.selected-stock');
  const priceChart = board.querySelector('#price-chart');
  const priceReading = board.querySelector('#price-reading');
  const peReading = board.querySelector('#pe-reading');
  const valuationPill = board.querySelector('#valuation-pill');
  const valuationBand = board.querySelector('#valuation-band');
  const peersList = board.querySelector('#peers-list');
  const targetBear = board.querySelector('#target-bear');
  const targetBase = board.querySelector('#target-base');
  const targetBull = board.querySelector('#target-bull');
  const targetRev = board.querySelector('#target-rev');

  let selected = stocks[0],
    view = 'cash',
    count = 8,
    index = count - 1,
    priceDay = selected.closes.length - 1;
  let activeChart = null;
  let data;

  function selectCashQuarter(position) {
    index = Math.max(0, Math.min(count - 1, position));
    const { period, margin, cash } = data[index];
    if (view === 'cash') periodEl.textContent = period;
    for (const row of rows) {
      const metric = row.dataset.plot;
      const value = data[index][metric];
      row.querySelector('strong').textContent =
        metric === 'cash' ? formatCashReading(value, i18n.lang) : value.toFixed(1);
      const chart = row.querySelector('.chart');
      chart.setAttribute('aria-valuenow', index + 1);
      chart.setAttribute(
        'aria-valuetext',
        formatBoardValueText({
          period,
          margin,
          cash,
          source: chart.dataset.source,
          lang: i18n.lang,
        }),
      );
      for (const selector of ['g', '.axis span']) {
        chart
          .querySelectorAll(selector)
          .forEach((node, i) => node.classList.toggle('current', i === index));
      }
    }
  }

  function selectPriceDay(dayIndex) {
    const closes = selected.closes;
    priceDay = Math.max(0, Math.min(closes.length - 1, dayIndex));
    const close = closes[priceDay];
    priceReading.textContent = '$' + close.toFixed(2);
    plotPriceTrend(priceChart, closes, priceDay);
    const label = formatPriceSession({
      session: priceDay + 1,
      total: closes.length,
      price: close,
      lang: i18n.lang,
    });
    priceChart.setAttribute('aria-valuenow', priceDay + 1);
    priceChart.setAttribute('aria-valuetext', label);
    if (view === 'valuation') {
      periodEl.textContent = label;
      source.textContent = ' · ' + i18n.t.priceSource + ' / ' + i18n.t.valuationBandSource;
    }
  }

  function renderPeers() {
    const featured = stocks.slice(0, 6);
    if (!featured.includes(selected)) featured[featured.length - 1] = selected;
    const sorted = [...featured].sort(
      (a, b) => b.quarters.at(-1).margin - a.quarters.at(-1).margin,
    );
    peersList.innerHTML = '';
    for (const stock of sorted) {
      const latestMargin = stock.quarters.at(-1).margin;
      const isSelected = stock === selected;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'peer-row';
      btn.setAttribute('aria-pressed', String(isSelected));
      const delta = (stock.change < 0 ? '−' : '+') + Math.abs(stock.change).toFixed(2) + '%';
      btn.innerHTML = `
        <span class="peer-id">
          <svg class="mark" aria-hidden="true"><use href="#${stock.mark}"/></svg>
          <span class="peer-price">$${stock.price.toFixed(2)}<em>${delta}</em></span>
        </span>
        <span class="peer-bar-cell">
          <span class="peer-track" aria-hidden="true"><span class="peer-fill" style="width:${Math.min(100, (latestMargin / 82) * 100).toFixed(1)}%"></span></span>
          <strong>${latestMargin.toFixed(1)}%</strong>
        </span>
        <span class="peer-pe">${stock.pe.toFixed(1)}×</span>
        <span class="peer-pct">P${stock.pePercentile}</span>`;
      btn.onclick = () => {
        if (stock === selected) return;
        selected = stock;
        priceDay = selected.closes.length - 1;
        wall.selectIndex(stocks.indexOf(stock));
        draw();
      };
      peersList.append(btn);
    }
    if (view === 'peers') {
      periodEl.textContent = selected.quarters.at(-1).period;
      source.textContent = ' · ' + i18n.t.peersSource;
    }
  }

  function draw() {
    source.textContent = '';
    activeChart = null;
    heading.innerHTML = quoteMarkup(selected);
    const full = selected.quarters;
    data = full.slice(-count);
    for (const button of buttons) {
      const active = +button.dataset.range === count;
      button.setAttribute('aria-pressed', String(active));
    }
    for (const button of viewButtons) {
      button.setAttribute('aria-pressed', String(button.dataset.view === view));
    }
    const [start, followUp] = boardPrompt(i18n.t, view, count);
    // Changing companies keeps the same questions. Avoid repeating the live announcement.
    if (promptStart.textContent !== start) promptStart.textContent = start;
    if (promptText.textContent !== followUp) promptText.textContent = followUp;
    if (selected.targets) {
      if (targetBear) targetBear.textContent = '$' + selected.targets.bear;
      if (targetBase) targetBase.textContent = '$' + selected.targets.base;
      if (targetBull) targetBull.textContent = '$' + selected.targets.bull;
      if (targetRev) targetRev.textContent = selected.targets.rev;
    }
    rangeGroup.hidden = view !== 'cash';
    cashPanel.hidden = view !== 'cash';
    valuationPanel.hidden = view !== 'valuation';
    peersPanel.hidden = view !== 'peers';

    if (view === 'cash') {
      for (const row of rows) plot(row, data, full);
      selectCashQuarter(index);
    } else if (view === 'valuation') {
      peReading.textContent = selected.pe.toFixed(1) + '×';
      valuationPill.textContent = formatPercentileLabel(selected.pePercentile, i18n.lang);
      renderValuationBand(valuationBand, selected, i18n.t);
      selectPriceDay(priceDay);
    } else {
      renderPeers();
    }
  }

  const wall = setupWall(
    reduce,
    (stock) => {
      if (stock === selected) return;
      selected = stock;
      priceDay = selected.closes.length - 1;
      draw();
    },
    i18n,
  );

  for (const button of viewButtons) {
    button.onclick = () => {
      const next = button.dataset.view;
      if (next === view) return;
      view = next;
      draw();
      if (!reduce.matches && dialogue.animate) {
        dialogue.animate(
          [
            { opacity: 0.25, transform: 'translateY(3px)' },
            { opacity: 1, transform: 'none' },
          ],
          { duration: 320, easing: 'cubic-bezier(.23,.72,.18,1)' },
        );
      }
    };
  }

  for (const button of buttons) {
    button.onclick = () => {
      if (button.getAttribute('aria-pressed') === 'true') return;
      index += +button.dataset.range - count;
      count = +button.dataset.range;
      draw();
    };
  }

  for (const chart of cashPanel.querySelectorAll('.chart')) {
    const cite = () => {
      activeChart = chart;
      source.textContent = ' · ' + chart.dataset.source;
    };
    chart.addEventListener('focus', cite);
    chart.addEventListener('pointerenter', (e) => {
      if (e.pointerType !== 'touch') cite();
    });
    const inspect = (e) => {
      const { left, width } = chart.getBoundingClientRect();
      const position = Math.floor(((e.clientX - left) / width) * count);
      if (position !== index) selectCashQuarter(position);
    };
    let origin;
    chart.addEventListener('pointerdown', (e) => {
      if (e.pointerType === 'touch') origin = e.clientX;
      else inspect(e);
    });
    chart.addEventListener('pointermove', (e) => {
      if (e.pointerType !== 'touch' || Math.abs(e.clientX - origin) > 8) inspect(e);
    });
    chart.addEventListener('pointerup', (e) => {
      if (e.pointerType === 'touch') {
        cite();
        inspect(e);
      }
    });
    chart.addEventListener('keydown', (e) => {
      const keys = {
        ArrowLeft: index - 1,
        ArrowDown: index - 1,
        ArrowRight: index + 1,
        ArrowUp: index + 1,
        Home: 0,
        End: count - 1,
      };
      if (!Object.hasOwn(keys, e.key)) return;
      e.preventDefault();
      selectCashQuarter(keys[e.key]);
    });
  }

  // Interactive scrub & keyboard navigation on 40-day price chart
  if (priceChart) {
    const inspectPrice = (e) => {
      const { left, width } = priceChart.getBoundingClientRect();
      const pos = Math.round(((e.clientX - left) / width) * (selected.closes.length - 1));
      if (pos !== priceDay) selectPriceDay(pos);
    };
    let origin;
    priceChart.addEventListener('pointerdown', (e) => {
      if (e.pointerType === 'touch') origin = e.clientX;
      else inspectPrice(e);
    });
    priceChart.addEventListener('pointermove', (e) => {
      if (e.pointerType !== 'touch' || Math.abs(e.clientX - origin) > 8) inspectPrice(e);
    });
    priceChart.addEventListener('pointerup', (e) => {
      if (e.pointerType === 'touch') inspectPrice(e);
    });
    priceChart.addEventListener('keydown', (e) => {
      const maxDay = selected.closes.length - 1;
      const keys = {
        ArrowLeft: priceDay - 1,
        ArrowDown: priceDay - 1,
        ArrowRight: priceDay + 1,
        ArrowUp: priceDay + 1,
        Home: 0,
        End: maxDay,
      };
      if (!Object.hasOwn(keys, e.key)) return;
      e.preventDefault();
      selectPriceDay(keys[e.key]);
    });
  }

  draw();

  return {
    refreshLocale() {
      wall.refreshLabels();
      draw();
      if (view === 'cash' && activeChart) source.textContent = ' · ' + activeChart.dataset.source;
    },
  };
}
