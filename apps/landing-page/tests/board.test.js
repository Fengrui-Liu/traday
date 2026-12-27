import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { boardPrompt, cashBar } from '../src/board.js';
import { messages } from '../src/i18n.js';
import { stocks, studyQuarters, valuationPercentile } from '../src/stocks.js';
import { wallOffset } from '../src/wall.js';

const page = readFileSync(new URL('../src/index.html', import.meta.url), 'utf8');

test('each board pairs a request and follow-up in the active language and quarter range', () => {
  for (const t of Object.values(messages)) {
    assert.deepEqual(boardPrompt(t, 'cash', 8), [t.promptCashStart, t.promptCashText]);
    assert.deepEqual(boardPrompt(t, 'cash', 4), [t.promptCashStartShort, t.promptCashText]);
    assert.deepEqual(boardPrompt(t, 'valuation', 4), [t.promptValuationStart, t.promptValuationText]);
    assert.deepEqual(boardPrompt(t, 'peers', 8), [t.promptPeersStart, t.promptPeersText]);
  }
  assert.match(boardPrompt(messages.en, 'cash', 4)[0], /four quarters/);
  assert.match(boardPrompt(messages['zh-Hans'], 'cash', 8)[0], /八个季度/);
  for (const line of boardPrompt(messages['zh-Hans'], 'cash', 8)) assert.ok(page.includes(line));
});

test('all anonymous stocks have a distinct mark, consistent price history and eight quarters', () => {
  assert.equal(stocks.length, 12);
  assert.equal(new Set(stocks.map((s) => s.mark)).size, stocks.length);
  for (const { mark, price, closes, change, quarters: data } of stocks) {
    assert.ok(page.includes('id="' + mark + '"'));
    assert.equal(closes.at(-1), price);
    assert.equal(change, (price / closes.at(-2) - 1) * 100);
    assert.ok(closes.every((v) => Number.isFinite(v) && v > 0));
    assert.deepEqual(
      data.map((point) => point.period),
      ['2024 Q4', '2025 Q1', '2025 Q2', '2025 Q3', '2025 Q4', '2026 Q1', '2026 Q2', '2026 Q3'],
    );
    assert.ok(data.every(({ margin, cash }) => Number.isFinite(margin) && Number.isFinite(cash)));
  }
});

test('the single company strip wraps in either direction with one button per stock', () => {
  const slots = stocks.length;
  for (const offset of [-101.8, -6.001, -6, -5.999, 0, 5.999, 6, 6.001, 20.4]) {
    const positions = Array.from({ length: slots }, (_, i) => wallOffset(offset + i, slots)).sort(
      (a, b) => a - b,
    );
    assert.ok(positions[0] >= -slots / 2 && positions.at(-1) < slots / 2);
    for (let i = 1; i < positions.length; i++) {
      assert.ok(Math.abs(positions[i] - positions[i - 1] - 1) < 1e-8);
    }
  }
});

test('cash bars use the same zero across positive and negative quarters', () => {
  for (const { quarters } of stocks) {
    const values = quarters.map((q) => q.cash);
    const low = Math.min(...values, 0) * 1.1,
      high = Math.max(...values, 0) * 1.1;
    for (const v of values) {
      const { zero, top, height } = cashBar(v, low, high);
      assert.ok(height >= 0 && top >= 0 && top + height <= 138.001);
      if (v < 0) assert.equal(top, zero);
      else assert.ok(Math.abs(top + height - zero) < 1e-8);
    }
  }
});

test('the featured margin rises five quarters in a row and cash turns down on the fifth', () => {
  const quarters = stocks[0].quarters.slice(-6);
  for (let i = 1; i < quarters.length; i++) {
    const current = quarters[i];
    const previous = quarters[i - 1];
    assert.ok(current.margin > previous.margin, current.period);
    if (i < 5) assert.ok(current.cash > previous.cash, current.period);
    else assert.ok(current.cash < previous.cash, current.period);
  }
});

test('the two study readings agree with the first stock and cash field', () => {
  assert.deepEqual(studyQuarters, [
    { period: '2026 Q2', margin: 39.2, cash: 12.3 },
    { period: '2026 Q3', margin: 40.6, cash: 9.8 },
  ]);
  assert.equal((studyQuarters[0].cash - studyQuarters[1].cash) * 1000, 2500);
  assert.equal(stocks[1].quarters.at(-1).cash, 231);
  assert.equal(stocks[2].quarters.at(-1).cash, 202);
});

test('the charts cite the example materials in place and the personal quote stays outside the changing record', () => {
  const board = page.match(/<figure class="board-visual">[\s\S]*?<\/figure>/)?.[0];
  assert.match(board, /data-source="财务指标附表"/);
  assert.match(board, /data-source="现金流量表"/);
  assert.match(board, /data-view="cash"/);
  assert.match(board, /data-view="valuation"/);
  assert.match(board, /data-view="peers"/);
  assert.match(board, /data-range="4"/);
  assert.match(board, /data-range="8"/);
  assert.doesNotMatch(board, /<(iframe|a|form)\b/);
  assert.match(
    page,
    /<div class="original">[\s\S]*?<blockquote\b[^>]*>.*?<\/blockquote>[\s\S]*?<\/div>\s*<div class="record" aria-live="polite"/,
  );
  assert.doesNotMatch(page, /钱还没到账/);
});

test('all stocks expose ordered valuation bands and valid percentiles', () => {
  for (const stock of stocks) {
    const { min, p25, median, p75, max } = stock.peBand;
    assert.ok(min < p25 && p25 < median && median < p75 && p75 < max, stock.mark);
    assert.ok(stock.pe >= min && stock.pe <= max, stock.mark);
    assert.ok(stock.pePercentile >= 0 && stock.pePercentile <= 100, stock.mark);
    assert.ok(stock.targets.bear < stock.targets.base && stock.targets.base < stock.targets.bull, stock.mark);
  }
  assert.equal(valuationPercentile(10, [10, 20, 30, 40, 50]), 0);
  assert.equal(valuationPercentile(30, [10, 20, 30, 40, 50]), 50);
  assert.equal(valuationPercentile(50, [10, 20, 30, 40, 50]), 100);
});

test('the board presents the dialogue before the company selector, plots and targets', () => {
  const board = page.match(/<figure class="board-visual">[\s\S]*?<\/figure>/)?.[0];
  assert.ok(board);
  const order = [
    'id="prompt-start"',
    'id="prompt-text"',
    'id="stocks"',
    'data-view-panel="cash"',
    'id="board-targets"',
  ];
  const positions = order.map((key) => board.indexOf(key));
  assert.ok(positions.every((pos, i) => pos >= 0 && (i === 0 || pos > positions[i - 1])));
  assert.match(board, /id="rotation"[^>]*aria-controls="stocks"/);
});
