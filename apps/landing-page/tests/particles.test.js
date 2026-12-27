import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { CASH_POINTS, createField } from '../src/particles.js';

const glyphs = readFileSync(new URL('../src/glyphs.bin', import.meta.url));
test('the closing Traday has a gold lowercase y descending below the ink letters', () => {
  const word = glyphs.subarray(2 * CASH_POINTS * 4);
  const bottom = [0, 0];
  for (let i = 0; i < word.length; i += 4) {
    const gold = word.readUInt16LE(i) >> 15;
    bottom[gold] = Math.max(bottom[gold], word.readUInt16LE(i + 2));
  }
  assert.ok(bottom[0] > 0 && bottom[1] > bottom[0] * 1.1);
});

const box = (x, y, w, h) => ({ x, y, w, h });
function layout({ enter = 1, exit = 0, finish = 0, small = false, quiet = false } = {}) {
  const width = small ? 390 : 1440,
    height = small ? 844 : 900;
  const scroll = enter * 1073 + exit * 822 + finish * 924;
  return {
    width,
    height,
    report: small
      ? { ...box(16, 950 - scroll, 358, 272), rowY: 998 - scroll }
      : { ...box(236, 985 - scroll, 968, 375), rowY: 1105 - scroll },
    day: 15,
    small,
    quiet,
    enter,
    exit,
    finish,
    book: small ? box(-27, 375 - scroll, 444, 218) : box(0, 355 - scroll, 1440, 459),
    study: small
      ? box(22, 405 + (1 - enter) * 1073 - exit * 822, 346, 231)
      : box(620, 218 + (1 - enter) * 1073 - exit * 822, 660, 440),
    journal: box(0, 68 + 822 * (1 - exit) - 924 * finish, width, 924),
    mask: box(46, 464 + 822 * (1 - exit) - 924 * finish, width - 92, small ? 69 : 137),
    font: small ? 34 : 88,
    word: box(small ? 27 : 215, 206 + 924 * (1 - finish), small ? 336 : 1010, small ? 103 : 309),
  };
}

test('the open journal keeps its ink and gold pages on opposite sides of the fold', () => {
  const field = createField(glyphs);
  for (const small of [false, true]) {
    const s = layout({ small, enter: 0 });
    for (const t of [0, 3, 6]) {
      const n = field.render(s, t);
      assert.ok(n > 0 && n <= field.gloss.length);
      const points = field.points.subarray(0, n * 6);
      assert.ok(points.every(Number.isFinite));
      let leftInk = 0,
        rightGold = 0;
      for (let j = 0; j < points.length; j += 6) {
        if (points[j] < s.width / 2) leftInk += 1 - points[j + 3];
        else rightGold += points[j + 3];
      }
      assert.ok(leftInk > n * 0.4 && rightGold > n * 0.4);
    }
  }
});

test('particles frame the report without covering the selected company', () => {
  const field = createField(glyphs);
  for (const small of [false, true]) {
    const s = layout({ small, enter: 0.5 });
    const { x, w, rowY } = s.report;
    const n = field.render(s, 2);
    assert.ok(n > 0);
    for (let j = 0; j < n * 6; j += 6) {
      const px = field.points[j],
        py = field.points[j + 1];
      if (small) assert.ok(py > rowY + 24);
      else assert.ok(px < x + 10 || px > x + w - 10);
    }
  }
});

test('both cash views retain the full sample, including 2,500 gold points', () => {
  const field = createField(glyphs);
  for (const small of [false, true]) {
    for (const pose of [2, 3]) {
      field.pose(pose, 0, true);
      const n = field.render(layout({ small }), 1);
      assert.equal(n, 12300);
      let gold = 0;
      for (let i = 0; i < n; i++) gold += field.points[i * 6 + 3];
      assert.equal(gold, 2500);
      assert.equal(n - gold, 9800);
    }
  }
});

test('hover is confined to 32 px on desktop and 23 px on mobile', () => {
  const field = createField(glyphs);
  for (const enter of [0, 1]) {
    field.pose(enter ? 2 : 1, 0, true);
    for (const small of [false, true]) {
      const s = layout({ small, enter }),
        radius = small ? 23 : 32;
      const n = field.render(s, 1);
      const p = field.points.slice(0, 6 * n),
        gloss = field.gloss.slice(0, n);
      const x = p[6 * 3700],
        y = p[6 * 3700 + 1];
      assert.equal(field.render(s, 1, { x, y, power: 1, touch: small }), n);
      let changes = 0;
      for (let i = 0; i < n; i++) {
        const j = i * 6;
        const displacement = Math.hypot(field.points[j] - p[j], field.points[j + 1] - p[j + 1]);
        if (displacement || gloss[i] !== field.gloss[i]) {
          assert.ok(Math.hypot(p[j] - x, p[j + 1] - y) <= radius + 0.001);
          assert.ok(displacement < 6.3);
          if (gloss[i] !== field.gloss[i]) changes++;
        }
      }
      assert.ok(changes > 0);
    }
  }
});

test('reduced motion keeps each scene still even on pointer down', () => {
  const field = createField(glyphs);
  for (const [pose, options] of [
    [1, { enter: 0 }],
    [1, { enter: 0.5 }],
    [0, {}],
    [2, {}],
    [3, {}],
    [14, {}],
    [15, { exit: 1 }],
    [15, { exit: 1, finish: 1 }],
  ]) {
    const s = layout({ ...options, quiet: true });
    field.pose(pose, 0, true);
    const n = field.render(s, 0);
    assert.ok(n > 0);
    const before = field.points.slice(0, n * 6);
    const pen = { x: before[0], y: before[1], rx: before[0], ry: before[1], power: 1, tap: 3.93 };
    assert.equal(field.render(s, 4, pen), n);
    assert.deepEqual(field.points.subarray(0, n * 6), before);
    assert.ok(field.gloss.subarray(0, n).every((v) => v === 0));
  }
});

test('interrupted transitions and scrolling keep finite coordinates and bounded reflections', () => {
  const field = createField(glyphs);
  for (const small of [false, true]) {
    let time = 0;
    field.pose(1, 0, true);
    for (const [pose, opts] of [
      [1, { enter: 0.21 }],
      [1, { enter: 0.45 }],
      [1, { enter: 0.72 }],
      [1, { enter: 0.93 }],
      [2, {}],
      [3, {}],
      [14, {}],
      [15, {}],
      [15, { exit: 0.4 }],
      [15, { exit: 0.96 }],
      [15, { exit: 1, finish: 0.44 }],
      [15, { exit: 1, finish: 1 }],
    ]) {
      field.pose(pose, time);
      time += 0.38;
      const n = field.render(layout({ ...opts, small }), time);
      assert.ok(n > 0 && n <= field.gloss.length);
      assert.ok(field.points.subarray(0, n * 6).every(Number.isFinite));
      assert.ok(field.gloss.subarray(0, n).every((v) => v >= 0 && v <= 1));
    }
  }
});

test('the mobile board sweep clears the chart caption and fades between board and report', () => {
  const field = createField(glyphs);
  const s = layout({ small: true, enter: 0.5 });
  const bottom = 705;
  s.report = { ...box(21, 235, 348, 470), rowY: 490, sweepY: bottom + 42, sweep: 1 };
  for (const t of [0, 2, 4]) {
    const n = field.render(s, t);
    assert.ok(n > 0);
    for (let p = 0; p < n * 6; p += 6) {
      const x = field.points[p];
      if (x > 26 && x < 364 && field.points[p + 4] > 0.02) assert.ok(field.points[p + 1] > bottom);
    }
  }
  s.report.sweep = 0;
  const n = field.render(s, 2);
  for (let p = 0; p < n * 6; p += 6) assert.ok(field.points[p + 4] < 0.01);
});

test('the privacy artwork stays inside its column with both ink and gold, including reduced motion', () => {
  const field = createField(glyphs);
  for (const small of [false, true]) {
    const s = layout({ small, exit: 1, quiet: true });
    s.privacy = small ? box(65, 219, 260, 260) : box(154, 174, 494, 494);
    // The calendar and signature are outside the visible spread.
    s.mask.y = -1250;
    s.journal.y = -1610;
    s.word.y = 1250;
    const n = field.render(s, 0);
    const points = field.points.slice(0, 6 * n);
    assert.ok(n > (small ? 3600 : 7200));
    let ink = 0,
      gold = 0;
    const { x, y, w, h } = s.privacy;
    for (let i = 0; i < points.length; i += 6) {
      if (points[i] < x || points[i] > x + w) continue;
      assert.ok(points[i + 1] > y && points[i + 1] < y + h);
      ink += 1 - points[i + 3];
      gold += points[i + 3];
    }
    assert.ok(ink > n * 0.35 && gold > n * 0.2);
    assert.equal(field.render(s, 3.5, { x: x + w / 2, y: y + h / 2, power: 1 }), n);
    assert.deepEqual(field.points.subarray(0, 6 * n), points);
  }
});
