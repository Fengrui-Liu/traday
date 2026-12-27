import { createImprint } from './imprint.js';
import { clamp, mix, ease } from './math.js';

// The two featured quarters have $1.23B and $980M in free cash flow.
// Each dot represents $100,000. Preserve its identity all the way to the wordmark.
export const CASH_POINTS = 12300;
export const CURRENT_POINTS = 9800;

export function createField(coords) {
  const { min, max, abs, sin, cos, sqrt, PI, exp, floor, imul } = Math,
    TAU = 2 * PI;
  const N = CASH_POINTS,
    remain = CURRENT_POINTS,
    sheets = N / 2;
  if (coords.byteLength !== N * 4 * 3) throw new Error('Invalid Traday glyph data');
  let state = 0x70998;
  function rand() {
    state = (imul(1664525, state) + 1013904223) >>> 0;
    return state / 4294967296;
  }
  // glyphs.bin contains 14, 15 and Traday in that order. Each point is a
  // little-endian (x, y) pair in tenths of a pixel. The top x bit selects gold.
  function glyph(offset) {
    let x = new Float32Array(N),
      y = new Float32Array(N),
      gold = new Float32Array(N);
    for (let i = 0; i < N; i++) {
      let p = 4 * (N * offset + i),
        q = coords[p + 1];
      x[i] = (coords[p] + ((q & 127) << 8)) * 0.1;
      y[i] = (coords[p + 2] + (coords[p + 3] << 8)) * 0.1;
      gold[i] = q >> 7;
    }
    return { x, y, gold };
  }
  const d14 = glyph(0),
    d15 = glyph(1),
    sign = glyph(2);
  let imprint;
  const seeds = () => Float32Array.from({ length: N }, rand);
  const sa = seeds(),
    sb = seeds(),
    sc = seeds(),
    sd = seeds(),
    se = seeds(),
    sf = seeds();
  const angles = Float32Array.from(sa, (v, i) => ((i * 2.39996323) % TAU) + 0.0035 * (v - 0.5));
  // Interleaved x, y, radius, gold fraction, opacity and blur. Tall screens
  // can show the calendar, the privacy motif and the signature simultaneously.
  const points = new Float32Array((N * 3 + 4) * 6);
  // Stagger 48 groups across six poses. Snapshot the current blend when
  // interrupted, so rapid changes of chapter or quarter do not snap.
  const base = new Float32Array(48 * 6),
    weights = new Float32Array(48 * 6);
  let count = 0,
    k = 1,
    birth = -100,
    duration = 1,
    from = 1;
  function calc(t) {
    let a = clamp((t - birth) / duration);
    for (let j = 0; j < 48; j++) {
      let lag = (0.265 * j) / 47,
        p = ease(lag, 0.735 + lag, a);
      for (let l = 0; l < 6; l++) weights[6 * j + l] = mix(base[6 * j + l], +(k === l), p);
    }
  }
  function pose(target, time, instant = false) {
    // Poses 0/1 are the trend, 2/3 the cash sphere, 14/15 the dates.
    const next = target > 3 ? target - 10 : target;
    if (k === next && !instant) return;
    calc(time);
    base.set(weights);
    from = k;
    k = next;
    duration = k > 3 && from > 3 ? 0.85 : k < 2 && from < 2 ? 0.86 : 1.16;
    birth = instant ? time - 2 : time;
  }
  // Reflection is a property of each existing point. No screen-space flares.
  const gloss = new Float32Array(points.length / 6);
  let W, H, T, phone, px, py, power, rx, ry, touch, ring, reach, live, tilt;
  function put(x, y, r, au, alpha, blur, depth, index, sheen = 0, anchor = false) {
    if (alpha < 0.008 || r < 0.065 || x < -7 || x > W + 7 || y < -7 || y > H + 7) return;
    let light = 0,
      lip = 0,
      specular = 0;
    if (power > 0.003 && !anchor) {
      const dx = x - px,
        dy = y - py,
        ds = dx * dx + dy * dy;
      if (ds < reach * reach) {
        const q = sqrt(ds) / reach,
          fall = power * (1 - q) * (1 - q);
        const amount = fall * (0.61 + 0.31 * depth + 0.37 * sc[index]);
        x += dx * amount - dy * amount * 0.18;
        y += dy * amount + dx * amount * 0.18;
        // A narrow grazing reflection just above the pointer. Let it move
        // through the layers of the surface without changing the displacement.
        const w = (dy + dx * 0.32) / reach + 0.21 - 0.22 * tilt + 0.17 * (depth - 0.5);
        const edge = power * (1 - ease(0.32, 1, q));
        light = edge * (0.32 + 0.72 * (1 - ease(0.015, 0.46, abs(w))));
        lip = edge * ease(0.11, 0.47, w);
      }
    }
    if (touch > 0 && !anchor) {
      const dx = x - rx,
        dy = y - ry,
        d = sqrt(dx * dx + dy * dy);
      const w = 1 - ease(0, phone ? 11 : 14, abs(d - ring));
      if (w > 0) {
        const p = touch * w * (0.57 + 0.43 * sc[index]);
        const shift = (3.6 * p) / max(4, d);
        x += dx * shift;
        y += dy * shift;
        light = max(light, 0.67 * p);
      }
    }
    if (live && !anchor) {
      // Diffuse paper and the reflecting planes share a single ink. Softer
      // light opens the fold, a darker facing edge keeps the contour legible.
      const lit = clamp(sheen),
        shadow = clamp(-sheen);
      const grain = 0.68 + 0.32 * sb[index],
        front = ease(0.09, 0.85, depth);
      const reflection = clamp(lit * (0.58 + 0.42 * front) + light * (1 - 0.56 * lit));
      const edgeShade = 0.27 * shadow + 0.32 * lip;
      const shine = reflection * grain;
      specular = clamp(0.91 * shine + 0.12 * shine * shine);
      alpha *= (1 + edgeShade) * (1 - 0.12 * shine);
      blur = blur * (1 - 0.33 * shadow - 0.28 * lip - 0.26 * shine) + 0.078 * shine;
    }
    gloss[count / 6] = specular;
    points[count++] = x;
    points[count++] = y;
    points[count++] = r;
    points[count++] = au;
    points[count++] = min(0.99, alpha);
    points[count++] = blur;
  }
  function render(s, time, m = {}) {
    const { book, report, study, journal, mask, word, enter, exit, finish, quiet, small } = s;
    W = s.width;
    H = s.height;
    phone = W < 540;
    T = quiet ? 0 : time;
    count = 0;
    live = !quiet;
    px = m.x;
    py = m.y;
    power = quiet ? 0 : clamp(m.power || 0);
    reach = m.touch || phone ? 23 : 32;
    tilt = sin(T * 1.42 + 0.33 * cos(T * 0.72));
    rx = m.rx;
    ry = m.ry;
    const age = (time - (m.tap ?? -5)) / 0.67;
    touch = quiet || age >= 1 || age < 0 ? 0 : (1 - age) ** 2;
    ring = (phone ? 44 : 68) * (1 - (1 - clamp(age)) ** 2);
    const u = quiet ? (enter < 0.25 ? 0 : enter < 0.75 ? 0.5 : 1) : enter;
    const e = quiet ? (exit < 0.5 ? 0 : 1) : exit,
      close = quiet ? (finish < 0.5 ? 0 : 1) : finish;
    const scale = study.w / 660,
      gs = min(1.22, max(0.67, W / 1370));
    const t = 0.72 * T + 0.82 * u + 0.82 * e + 0.46 * close;

    calc(quiet ? 1e9 : time);
    // Part the leaves sideways before dropping to the report line. On the
    // way out, hold at the edges until the page has passed the type.
    const unfold = ease(0.085, 0.365, u);
    const reading = unfold * (1 - ease(0.635, 0.835, u));
    const descend = ease(0.15, 0.421, u) * (1 - ease(0.57, 0.787, u));
    const rowY = report.rowY;
    const sweepY = report.sweepY ?? report.y + report.h * 0.968;
    const margin = report.x;
    // On a phone the report spans the screen. Let the fine lines meet below
    // the last rows instead of squeezing them against the display edges.
    const below = margin < 76;
    const sweepIn = ease(0.393, 0.46, u) * (1 - ease(0.54, 0.67, u));
    const lineWidth = below ? mix(margin, 0.62 * W, sweepIn) : margin;
    const lineInk = below ? 0.41 * sweepIn * (report.sweep ?? 1) : min(1, margin / 230);
    const spineX = book.x + book.w * 0.5;
    const amp = phone ? min(55, W * 0.133) : min(137, W * 0.088);
    const bookY = book.y + (quiet ? 0 : min(0.22 * H, 0.52 * book.h) * ease(0, 0.19, u));
    const top = study.y - 0.29 * H;
    const swirl = sin(0.41 * t),
      heart = sin(t * 0.67);
    const sW = word.w / 1100,
      sH = word.h / 337;
    const px0 = mask.x + mask.w * 0.5,
      py0 = mask.y + mask.h - (small ? 7 : 10),
      rail = mask.w * 0.495;
    const sel = mask.y + 0.5 * mask.h - (small ? 5 : 8),
      dim = s.font / 368;
    const contour = min(126, max(10, (W - mask.w) * 0.27));
    const startGlide = small ? ease(0.44, 0.694, u) * (1 - ease(0.8, 0.99, u)) : 0;
    const scan = 0.5 + 0.62 * sin(0.64 * t - 0.6);
    // The broad reflection stays in the room as the material turns.
    const pitch = sin(0.54 * T + 0.41),
      slope = cos(0.407 * T - 0.62);
    const slant = 0.23 + 0.12 * slope,
      sky = -0.39 + 0.38 * sin(0.68 * T - 0.3);
    const sweep = 0.5 + 0.66 * sin(0.59 * T - 0.68);
    const art = s.privacy;
    const showPrint = art && art.w && art.y < H + 12 && art.y + art.h > -12;
    const journalEnd = art?.y ?? word.y;
    const printScale = showPrint ? art.w / 455 : 0;
    const settle = showPrint && !quiet ? ease(0, 0.41, (H - art.y) / H) : 1;
    const release = showPrint && !quiet ? ease(0, 0.76, -art.y / art.h) : 0;
    if (showPrint) imprint ??= createImprint(N);
    const onlyJournal = e >= 0.9999;
    const plain = u < 0.995,
      clean = e <= 0 && u >= 0.9999;
    const visualSteps = small && (u < 0.94 || e >= 0.5 || (k !== 2 && k !== 3)) ? 2 : 1;
    for (let i = 0; i < N; i += visualSteps) {
      const a = sa[i],
        b = sb[i],
        c = sc[i],
        d = sd[i],
        g = se[i],
        h = sf[i];
      const group = floor((0.66 * a + (0.34 * i) / N) * 47.99) * 6;
      const w0 = weights[group],
        w1 = weights[group + 1],
        w2 = weights[group + 2],
        w3 = weights[group + 3],
        w4 = weights[group + 4],
        w5 = weights[group + 5];
      const wave = plain ? 1 : w0 + w1,
        ball = plain ? 0 : w2 + w3,
        date = plain ? 0 : w4 + w5;
      let x = 0,
        y = 0,
        r = 0,
        au = 0,
        alpha = 0,
        blur = 0,
        z = 0,
        sheen = 0;
      // The graphite and gold leaves share their points with the two trend lines.
      if (wave > 0 && !onlyJournal) {
        const k2 = i >= sheets ? 1 : 0,
          dir = k2 ? -1 : 1,
          j = i % sheets,
          col = floor(j / 30);
        const v = ((j % 30) + 0.5 + (small ? 1.41 * (g - 0.5) : 0)) / 30,
          delta = (v - 0.5) * 2;
        const solid = c > 0.105;
        let a0 = (col + 0.22 * (d - 0.5) + t * (3.8 + v * 0.7)) / 205;
        a0 -= floor(a0);
        const near = 0.5 + 0.5 * cos(PI * (v * 0.95 - 0.09)),
          dark = 0.5 + 0.5 * sin(5.4 * a0 - 1.4 * t + v * 2.45 + k2);
        const theta = a0 * 6.2 + v * 2.28 + k2 * 1.56 - t * 0.84;
        const lift = sin(theta),
          fold = sin(theta * 0.63 + 0.24 * t + delta * 0.51);
        const shiver = sin(11 * a0 + t * 0.96 - v * 4.3 + k2);
        const sideDepth = 0.5 + 0.5 * cos(a0 * 3.4 + delta * 1.8 - t * 0.65 + k2 * 0.63);
        const depth = 0.67 * near + 0.33 * sideDepth;
        const focus = ease(0.06, 0.81, depth);
        // A diffuse source grazes the fold along the grain of the fabric.
        const axis = sin(5.84 * a0 + 1.82 * v + 1.72 * k2 - 0.68 * t + 0.27 * shiver);
        const plane = axis + 0.28 * (v - 0.42) - 0.18 * pitch;
        const silk = 1 - ease(0.01, 0.52, abs(plane - 0.22));
        const rimLight = 1 - ease(0, 0.128, abs(plane - 0.22 + 0.021 * (b - 0.5)));
        const occlusion = 1 - ease(0.08, 0.7, abs(plane + 0.44));
        const weave = 0.77 + 0.23 * sin(16 * v + 4 * a0 - 0.64 * T + k2);
        sheen += wave * ((0.67 * silk + 0.37 * rimLight) * weave - 0.92 * occlusion);
        const fray = solid ? 0.017 * (b - 0.5) : (d - 0.5) * (0.64 + 1.34 * g) * (0.73 + 0.27 * shiver);
        const filaments =
          lift * (0.51 + 0.23 * delta) + 0.48 * delta + 0.28 * fold + 0.1 * shiver + fray;
        const exitEase = ease(0.637 + 0.057 * a0, 0.962 + 0.034 * a0, u);
        let vx = 0,
          vy = 0,
          vr = 0,
          vg = 0,
          va = 0;
        if (u < 1) {
          const edge = k2 ? W : 0;
          const wrapX = edge + dir * W * (0.61 * a0 + 0.019 * fold + 0.014 * delta - 0.019);
          const wrapY =
            top +
            amp * (filaments * 0.68 + 0.21 * sin(9.3 * a0 + t * 0.46 + k2 * 3.1)) -
            (1 - a0) ** 3 * min(105, H * 0.12);

          // Groups of ten filaments form the turning pages. Project their
          // free edges at different angles and keep the fold in register.
          const span = 1 - a0;
          const arch = sin(PI * span);
          const row = j % 30;
          const page = floor(row / 10);
          const across = ((row % 10) + 0.5 + 0.065 * (d - 0.5)) / 10;
          const turn = 0.47 * t + 1.89 * page + k2 * 2.3 - 1.36;
          const breath = sin(turn);
          const lifted = (1 - 0.36 * page) ** 1.22;
          const drift = sin(5.4 * span + (2.16 * (row + 0.5)) / 30 + k2 * 2.34 - 0.53 * t);
          const fan = cos(turn + 0.52 * span + across * 0.54);
          const loose = solid ? 0 : (g - 0.5) * (0.1 + 0.9 * span);
          const edgeRise = (0.26 + 0.123 * k2 + 0.084 * breath) * lifted + 0.108;
          const extent = 0.354 + 0.043 * across - (0.071 + 0.085 * k2 + 0.046 * breath) * lifted;
          const spine = 0.677 + 0.102 * across + 0.005 * page;
          const bend = arch * (0.139 + (0.091 - 0.046 * k2) * lifted + 0.032 * fan);
          const curl = 0.043 * arch * sin(PI * span + 1.82 * across + turn) - 0.07 * lifted * span ** 4;
          const fx =
            spineX -
            dir * book.w * (span * extent + arch * (0.015 * fan - 0.025 * lifted) + 0.17 * loose);
          const fy =
            bookY +
            book.h *
              (spine -
                span * edgeRise -
                bend +
                curl +
                0.025 * arch * drift +
                0.048 * span * across +
                (0.19 + 0.24 * h) * loose +
                0.003 * (b - 0.5));
          vx = u < 0.5 ? fx : wrapX;
          vy = u < 0.5 ? fy : wrapY;
          if (startGlide > 0) {
            const bridge = mix(report.y + report.h, study.y, ease(0.5, 0.86, u));
            vx = mix(vx, edge + dir * max(11, W * 0.038) * (0.92 + filaments * 0.72), startGlide);
            vy = mix(
              vy,
              bridge + (study.y + study.h * 0.72 - bridge) * a0 + amp * 0.59 * filaments,
              startGlide,
            );
          }
          if (reading > 0) {
            // A soft, tapered continuation of the selected line in the margins.
            const x = edge + dir * lineWidth * (1.21 * a0 - 0.19 + 0.016 * fray);
            const curl = sin(3.4 * span + 0.48 * t + k2);
            const y = below
              ? sweepY + 11 * curl + 13 * filaments
              : rowY +
                span *
                  (dir * min(138, 0.53 * margin) * (0.8 + 0.35 * curl) +
                    min(134, margin * 0.66) * (0.85 * delta + 0.42 * filaments));
            vx = mix(vx, x, reading);
            vy = mix(vy, y, descend);
          }
          const end = ease(0.001, 0.033, span) * (1 - ease(0.81 + 0.087 * h, 1, span));
          const tint = k2 ? 0.92 + 0.08 * h : 0.01 + 0.04 * g;
          // Fine parallel lines underneath the floating sheets make up the bound pages.
          if (unfold < 1) {
            const leaf = (row + 0.5) / 30;
            const underX =
              spineX -
              dir * book.w * (span * (0.346 + 0.068 * leaf) + arch * 0.014 * drift + 0.124 * loose);
            const underY =
              bookY +
              book.h *
                (0.73 +
                  0.098 * leaf -
                  span * (0.138 - 0.106 * leaf) -
                  arch * (0.137 - 0.078 * leaf + 0.018 * drift) +
                  0.014 * arch * sin(3.5 * leaf + 0.37 * t + k2) +
                  0.002 * (c - 0.5) +
                  0.215 * loose);
            const ink = (0.13 + 0.43 * leaf + 0.15 * dark) * (0.66 + 0.34 * a) * end;
            put(
              vx + (underX - fx) * (1 - unfold),
              vy + (underY - fy) * (1 - unfold),
              (0.49 + 0.42 * leaf + 0.28 * d) * gs,
              tint,
              ink * (1 - unfold) * (solid ? 1 : 0.36),
              0.16 + 0.56 * (1 - leaf) ** 2,
              leaf,
              i,
              0.61 * silk - 0.66 * occlusion,
            );
          }
          const rim = ease(0.0, 0.09, a0) * (1 - ease(0.84, 1, a0));
          const inkTau = 0.5 + 0.5 * sin(1.6 * delta - 2.7 * a0 + k2 * 2.17 + 0.45 * t);
          vg = mix(tint, ease(0.28, 0.7, k2 ? 0.39 + 0.56 * inkTau : 0.81 * inkTau), unfold);
          vr = (0.45 + 0.43 * focus + 0.26 * a + 0.17 * dark) * gs;
          va =
            (0.135 + 0.44 * focus + 0.21 * dark + 0.08 * h) *
            (solid ? 1 : 0.48) *
            mix(end, 0.92 * rim, unfold);
          // The fold compresses the samples. Reduce their opacity there, and
          // soften the upper sheet where the pages are almost edge-on.
          const openInk =
            (0.88 + 0.22 * k2) * (0.68 + 0.58 * across) * (0.65 + 0.35 * ease(0, 0.17, span));
          va *= mix(openInk, 1, unfold);
          vr *= mix(0.95 + 0.09 * across, 1, unfold);
          if (reading > 0) {
            vg = mix(vg, tint, reading);
            const fade = (1 - ease(0.64, 0.992, a0)) * lineInk;
            va *= mix(1, 0.68 * fade, reading);
            vr *= 1 - 0.13 * reading;
          }
          if (small) va *= 0.94 - 0.51 * startGlide;
          if (small && u > 0.41 && vy < study.y - 17)
            va *=
              1 -
              (1 - ease(0.36, 0.45, abs(vx / W - 0.5))) *
                ease(study.y - 395, study.y - 305, vy) *
                (1 - ease(study.y - 60, study.y - 17, vy));
        }
        if (exitEase > 0) {
          const q = plain ? 1 : w1 / (w0 + w1 || 1),
            crest = ease(0.25, 0.998, a0),
            left = 1 - ease(0.47, 1, a0);
          const fan = sin(a0 * 6.1 - k2 * 2.94 + v * 2.86 + t * 0.76);
          const spread = sin(5.1 * a0 + v * 0.66 - k2 * 0.44 - 0.57 * t);
          const gx = 6 + 461 * a0 + left * ((delta * 21 + 11 * filaments) * spread + fray * 16);
          const gy =
            209 +
            ((k2 ? 104 : 310) - 209) * crest +
            left *
              ((k2 ? -1 : 1) * (43 * spread + 25 * fold) +
                (51 * fan + 24 * lift + 58 * delta + fray * 43) * (0.79 + q * 0.21));
          const fl = exitEase * (1 - exitEase) * 4;
          vx = mix(vx, study.x + gx * scale, exitEase) + fl * (sin(4 * a0 + d * 0.74 + t) * 17 * dir);
          vy = mix(vy, study.y + gy * scale, exitEase) - fl * (small ? 7 : 48) * (1 - a0);
          const ga =
            (0.14 + 0.53 * focus + 0.2 * dark + 0.08 * b) *
            ease(0, 0.22, a0) *
            (1 - ease(0.71, 0.999, a0) * 0.965) *
            (solid ? 1 : 0.36);
          va = mix(va, ga, exitEase);
          vr = mix(
            vr,
            (0.42 + 0.39 * focus + 0.22 * a + 0.12 * dark) * max(scale, 0.625) * (1 - 0.49 * crest),
            exitEase,
          );
          vg = mix(vg, k2, exitEase);
          if (!small && vx < study.x && vy > study.y - 34)
            va *= 1 - ease(study.y - 34, study.y + 48, vy) * 0.983;
        }
        x += vx * wave;
        y += vy * wave;
        r += vr * wave;
        alpha += va * wave;
        au += vg * wave;
        z += depth * wave;
        blur += wave * (0.1 + 0.92 * (1 - focus) ** 2 + (solid ? 0 : g * 0.87));
      }
      // Fibonacci shell with a moving focal plane. Every cash point is worth $100k.
      if (ball > 0 && !onlyJournal) {
        const gold = i >= remain,
          amount = w3 / ball,
          p = (i + 0.5) / N;
        const mx = 2 * p - 1,
          mz = sqrt(1 - mx * mx),
          phi = angles[i] + t * 0.375 + (0.19 * swirl + 0.11) * mx;
        const pc = cos(phi),
          ps = sin(phi);
        let xx = mx,
          yy = mz * pc,
          zz = mz * ps;
        const rot = 0.16 * sin(t * 0.4) - 0.18,
          rot2 = 0.28 * sin(0.28 * t);
        const q = gold ? (i - remain + 0.5) / (N - remain) : (i + 0.5) / remain;
        const kappa = 2 * q - 1,
          circle = sqrt(1 - kappa * kappa);
        if (!gold) {
          xx = mix(xx, kappa, amount);
          yy = mix(yy, circle * pc, amount);
          zz = mix(zz, circle * ps, amount);
        }
        const rho =
          1 +
          0.0095 * sin(yy * 13 + t + 3 * zz) +
          0.011 * cos(zz * 9 - xx * 5 + 0.43 * t) +
          0.032 * (h - 0.5) +
          (d < 0.06 ? 0.14 * (b - 0.5) : 0);
        const tx = xx * cos(rot2) + zz * sin(rot2),
          tz = zz * cos(rot2) - xx * sin(rot2);
        const rad = rho * (179 - (gold ? 0 : 17) * amount) * (1 + 0.0075 * heart + 0.062 * tz);
        let bx =
          288 -
          amount * 24 +
          (tx * cos(rot) - yy * sin(rot)) * rad +
          1.95 * (a - 0.5) +
          sin(t * 0.95 + c * TAU) * 0.84;
        let by =
          202 +
          (yy * cos(rot) + tx * sin(rot)) * rad +
          1.95 * (b - 0.5) +
          cos(t * 0.81 + d * TAU) * 0.72;
        const rim = (1 - abs(tz)) ** 2;
        let dep = 0.5 + 0.5 * tz;
        let fl = exp(-((tz - 0.27 - 0.23 * sin(yy * 2 + t * 0.52)) ** 2) * 2.7);
        let visible =
          (0.135 + 0.49 * fl + 0.15 * rim + 0.1 * b + 0.05 * dep) *
          (0.87 + 0.13 * sin(0.72 * t + 3.12 * tx + 3.6 * yy));
        let br = 0.59 + 0.35 * fl + 0.27 * g + 0.2 * rim;
        if (gold && amount > 0) {
          const distance = 0.95 * q + 0.05 * g;
          const phi2 = phi + 3.45 * q + 1.8 * amount - 0.31 * t;
          const yp = sin(phi2),
            zp = cos(phi2);
          const drift = sin(4.9 * distance - 0.78 * t + zp * 0.67);
          const bx1 = 402 + 221 * distance + (a - 0.5) * (18 + 22 * distance) + 19 * zp;
          const by1 =
            187 -
            44 * distance +
            (91 - 58 * distance) * yp +
            (29 + 44 * distance) * drift +
            (c - 0.5) * (18 + 55 * distance);
          bx = mix(bx, bx1, amount);
          by = mix(by, by1, amount) - sin(PI * amount) * 17;
          dep = mix(dep, 0.5 + 0.5 * zp, amount);
          fl = mix(fl, 0.5 + 0.46 * zp, amount);
          visible = mix(visible, (0.42 + 0.37 * fl + 0.17 * d) * (1 - 0.68 * distance), amount);
          br = mix(br, 0.63 + 0.43 * d + 0.27 * fl, amount);
        }
        // Project the skylight onto the normal, so the reflection rounds
        // the hemisphere and stays continuous as the gold points separate.
        const nx = (bx - 288 + amount * 24) / (179 - 17 * amount);
        const ny = (by - 202) / (179 - 17 * amount);
        const plane = ny + slant * nx + 0.29 * tz - sky;
        const band = 1 - ease(0.015, 0.357, abs(plane));
        const edge = 1 - ease(0.01, 0.11, abs(plane + 0.031 * (c - 0.5)));
        const under = 1 - ease(0.1, 0.64, abs(plane - 0.54));
        const topLight = (0.76 * band + 0.34 * edge) * (0.92 + 0.08 * tz) - 0.94 * under;
        const strand = sin(6 * q - 0.66 * t + 1.61 * (dep - 0.5));
        const side =
          0.87 * (1 - ease(0.01, 0.44, abs(strand - 0.54))) -
          0.52 * (1 - ease(0, 0.58, abs(strand + 0.24)));
        sheen += ball * (gold ? mix(topLight, side, amount) : topLight);
        x += ball * (study.x + bx * scale);
        y += ball * (study.y + by * scale);
        r += ball * br * max(scale, 0.54);
        alpha += ball * visible;
        au += ball * (gold ? 1 : 0);
        z += ball * dep;
        blur += ball * (0.08 + 0.98 * (1 - fl) ** 2) * scale;
      }
      // Morph between the two selected dates.
      if (date > 0 && !onlyJournal) {
        const q = w5 / date,
          dx = mix(d14.x[i], d15.x[i], q),
          dy = mix(d14.y[i], d15.y[i], q);
        const t1 = t * 0.82 + dx * 0.018 + dy * 0.012;
        const depth = 0.5 + 0.31 * sin(t1) + 0.38 * (c - 0.5);
        const loose = d < 0.041 ? 1 : 0;
        const dust = loose ? (1 - h) ** 2 * 23 : 0;
        const flare = exp(-(((dx - 158) / 350 - scan) ** 2) * 44);
        const plane = (dx - 158 + 0.34 * (dy - 201)) / 350 - sweep;
        sheen +=
          date *
          (0.71 * (1 - ease(0.01, 0.16, abs(plane))) - 0.32 * (1 - ease(0.0, 0.21, abs(plane + 0.2))));
        const dx1 = dx + sin(t1 + g * TAU) * (1.42 + dust) + 1.9 * sin(t * 0.79 + dy * 0.013);
        const dy1 = dy + cos(t * 0.59 + TAU * h) * (1.28 + dust) + 1.5 * cos(t1);
        x += (study.x + dx1 * scale) * date;
        y += (study.y + dy1 * scale) * date;
        z += depth * date;
        au += mix(d14.gold[i], d15.gold[i], q) * date;
        r += (0.46 + 0.21 * c + 0.26 * depth + 0.09 * flare) * date * max(0.59, scale);
        alpha += (0.49 + 0.25 * depth + 0.13 * h + 0.19 * flare) * (1 - loose * 0.43) * date;
        blur += (0.05 + 0.5 * (1 - depth) ** 3 + 0.66 * loose) * date;
      }
      if (clean) {
        const inFlight = 1 - (wave * wave + ball * ball + date * date);
        if (inFlight > 0.002) {
          const twist = t + TAU * d;
          x += inFlight * scale * (27 * sin(twist) + 36 * (b - 0.5));
          y += inFlight * scale * (76 * cos(twist) + 39 * (c - 0.5));
          alpha *= 1 - 0.72 * inFlight;
          blur += inFlight * 0.56;
        }
      }
      // Date strands split at the headline, settle into the timeline, then leave by its margins.
      if (e > 0) {
        const j = (i + 0.5) / N,
          axis = j < 0.5 ? -1 : 1,
          dist = abs(2 * j - 1),
          v = b * 2 - 1;
        const glow = 0.5 + 0.5 * sin(dist * 9 + v * 1.12 - t * 0.81);
        const focus = 0.5 + 0.5 * cos(v * 2.2 + dist * 9 + 0.62 * t);
        const outer = W * 0.5 + axis * (W * 0.5 - contour * (0.98 + 0.56 * v + 0.49 * glow));
        const row = journal.y + dist * (py0 - journal.y) + v * 28;
        const calX = px0 + axis * rail * dist + (h - 0.5) * 2.2;
        const calY =
          py0 +
          9 * dist +
          sin(PI * dist) * ((phone ? 4 : 11) * v * sin(dist * 6 + 1.8 * v + 0.57 * t) + 5 * glow) +
          (c - 0.5) * 6;
        const boundary = quiet ? 1 : ease(0.56 + h * 0.109, 0.914 + 0.081 * a, e);
        const spread = quiet ? 1 : ease(0.024 + 0.086 * a, 0.43 + 0.05 * d, e);
        let xc = mix(outer, calX, boundary);
        let yc = mix(
          row,
          calY,
          quiet ? 1 : ease(0.38 + 0.18 * (1 - dist), 0.72 + 0.099 * (1 - dist), e),
        );
        const timeSize = (0.42 + 0.34 * focus + 0.14 * d) * gs;
        const clear = 1 - ease(0.03, 0.39, close);
        let light =
          (0.21 + 0.36 * focus + 0.04 * c) * (1 - 0.75 * boundary) * (1 - ease(0.79, 0.99, dist));
        if (e > 0.77)
          light = mix(
            light,
            (0.055 + 0.19 * focus) * (0.22 + 0.53 * (1 - dist)) * clear,
            ease(0.78, 0.99, e),
          );
        if (abs(xc - px0) < min(W * 0.405, 491) && boundary < 0.98)
          light *= 0.1 + 0.9 * ease(0.8, 0.98, boundary);
        if (b < 0.49 && e > 0.76 && !(i % 5 === 1 && W >= 815)) {
          const cv = ease(0.76, 0.996, e);
          const v1 = b * 4 - 1;
          const reach = 0.98 * dist * ease(0.68, 0.97, e);
          const gap = small ? W * 0.027 : contour;
          const ax =
            px0 +
            axis *
              (rail * 0.44 +
                (W * 0.5 - rail * 0.44 - gap) * ease(0, 0.36, reach) -
                gap * (0.46 * v1 + 0.31 * sin(reach * 9 - t + axis)) * ease(0.25, 0.5, reach));
          const ay =
            py0 +
            7 +
            reach * ease(0.025, 0.59, reach) * max(182, journalEnd - py0) +
            v1 * 14 * sin(6 * reach + t);
          xc = mix(xc, ax, cv);
          yc = mix(yc, ay, cv);
          light = mix(
            light,
            (0.115 + 0.28 * glow) *
              ease(0.0, 0.21, dist) *
              (1 - ease(0.5 + close, 0.84 + close, dist)) *
              (1 - ease(0.34, 0.71, close)),
            cv,
          );
        }
        sheen = mix(sheen, 0.45 * (1 - ease(0.01, 0.27, abs(dist - sweep))), spread);
        x = mix(x, xc, spread);
        y = mix(y, yc, spread);
        alpha = mix(alpha, light, spread);
        if (spread > 0.07 && abs(x - px0) < min(W * 0.415, 477) && boundary < 0.8)
          alpha *= 1 - 0.91 * ease(0.07, 0.23, spread);
        blur = mix(blur, 0.12 + 0.8 * (1 - focus) ** 2, spread);
        r = mix(r, timeSize, spread);
        z = mix(z, focus, spread);
        au = mix(au, axis === 1 ? 1 : 0.07, spread);
        if (W >= 815 && i % 5 === 1 && e > 0.73) {
          const land = ease(0.74 + 0.085 * c, 0.99, e);
          const dateGlyph = s.day === 14 ? d14 : d15;
          x = mix(x, px0 + (dateGlyph.x[i] - 330) * dim, land);
          y = mix(y, sel + (dateGlyph.y[i] - 201) * dim, land);
          r = mix(r, 0.32 + 1.65 * dim, land);
          au = mix(au, dateGlyph.gold[i], land);
          blur = mix(blur, 0.065, land);
          sheen *= 1 - land;
          alpha = mix(alpha, 0.7 + 0.25 * h, ease(0.795, 1, land));
        }
      }
      // Keep the imprint in its own column. Ink settles from the edges
      // and loosens as the reader scrolls past it toward the signature.
      if (showPrint && imprint.density[i] > 0.005) {
        const ix = imprint.x[i],
          iy = imprint.y[i];
        const open = 1 - ease(0.02 + 0.27 * iy + 0.12 * h, 0.82 + 0.15 * h, settle) * (1 - release);
        const depth = 0.5 + 0.5 * sin(10 * ix + 4.7 * iy - 0.6 * T);
        const light = 0.5 + 0.5 * cos(6 * iy - 4.4 * ix + 0.57 * T);
        const scatter = (c < 0.08 ? 5 + 28 * c : 0.84) + 38 * open;
        const spin = T * 0.37 + 11 * ix + 6 * iy;
        const fx = art.x + art.w * ix + printScale * ((b - 0.5) * scatter * 2 + 1.7 * sin(spin));
        const fy = art.y + art.h * iy + printScale * ((a - 0.5) * scatter * 2 + 2.2 * cos(spin * 0.72));
        const size = (0.69 + 0.29 * d + 0.26 * depth) * max(printScale, small ? 0.74 : 0.68);
        const ink = imprint.density[i] * (1 - open) * (0.49 + 0.29 * light + 0.18 * g);
        const shine = 0.55 * exp(-((ix - sweep + 0.23 * (iy - 0.5)) ** 2) * 64) - 0.21 * (1 - light);
        put(
          fx,
          fy,
          size,
          imprint.gold[i],
          ink,
          0.12 + 0.44 * (1 - depth) + 0.75 * open,
          depth,
          i,
          shine,
        );
      }
      // From the margins, gather into the final Traday wordmark.
      if (close > 0) {
        const sx = sign.x[i],
          sy = sign.y[i],
          q = sx / 1100;
        const side = q < 0.5 ? -1 : 1,
          slip = q * TAU * 1.63 - t * 0.96 + c * 1.31;
        const gap = small ? max(7, W * 0.027) : contour;
        if (b >= 0.49 || (W >= 815 && i % 5 === 1)) {
          // While the active calendar day is still visible it follows the page.
          if (py0 >= -12) put(x, y, r, au, alpha, blur, z, i, sheen);
          alpha = 0;
          x = W * 0.5 + side * (W * 0.5 - gap * (0.9 + 0.56 * sin(slip)));
          y = word.y - 0.17 * H + a * 0.36 * H;
        }
        const rise = quiet ? 1 : ease(0.11 + q * 0.084 + a * 0.113, 0.74 + q * 0.095 + h * 0.091, close);
        const reach = quiet ? 1 : ease(0.05, 0.36, close);
        const drift = sin(slip);
        const fx = word.x + sx * sW,
          fy = word.y + sy * sH;
        const intro = sin(PI * rise);
        const laneX = W * q + (g - 0.5) * 48;
        const laneY = word.y + word.h * (0.5 + 0.42 * drift + (h - 0.5) * 0.59);
        const shallow = 0.5 + 0.5 * cos(7.2 * q - t * 0.62 + sy * 0.009);
        const depth = shallow * 0.58 + 0.42 * d;
        const light = exp(-((q - scan) ** 2) * 52);
        const plane = q + 0.102 * (sy / 337 - 0.5) - sweep;
        const reflection =
          0.66 * (1 - ease(0.002, 0.118, abs(plane))) - 0.39 * (1 - ease(0.02, 0.15, abs(plane + 0.16)));
        sheen = mix(sheen, reflection, reach);
        const sharp = ease(0.08, 0.5, depth);
        const diffuse = h < 0.06 ? (1 - b) ** 3 : 0;
        const scaleX = diffuse * 42 + 1.81 + 1.69 * shallow;
        const sway = sin(T * 0.47 + 5.2 * g + sy * 0.016);
        const goalX = fx + sW * (scaleX * sway + 2.1 * shallow);
        const goalY =
          fy + sH * (scaleX * cos(0.67 * T + TAU * b + sx * 0.013) + 2.35 * sin(q * 9 + t * 0.69));
        const path = ease(0.18, 0.57, close);
        let xx = mix(
          mix(W * 0.5 + side * (W * 0.5 - gap * (1 + 0.58 * drift)), laneX, path),
          goalX,
          rise,
        );
        let yy = mix(laneY, goalY, rise);
        xx += intro * 60 * (h - 0.5);
        yy += intro * 84 * (g - 0.5);
        const appear = ease(word.y - 64, word.y, yy);
        const shade = (0.53 + 0.22 * sharp + 0.12 * g + 0.19 * light + 0.07 * a) * (1 - diffuse * 0.68);
        let targetA = mix((0.24 + 0.26 * depth) * appear, shade, rise) * reach;
        const size = (0.66 + 0.28 * sharp + 0.21 * c + 0.22 * light) * max(sW, 0.49);
        x = mix(x, xx, reach);
        y = mix(y, yy, reach);
        r = mix(r, mix((0.45 + 0.47 * c + 0.26 * depth) * gs, size, rise), reach);
        z = mix(z, depth, reach);
        const handoff = quiet ? 1 : ease(0.04, 0.395, close);
        alpha = mix(alpha, targetA, handoff);
        const enteringText =
          ease(gap * 0.88, gap * 1.69, min(x, W - x)) * (1 - ease(word.y - 113, word.y - 28, y));
        alpha *= 1 - enteringText;
        au = mix(au, sign.gold[i], reach);
        blur = mix(blur, 0.055 + 0.75 * (1 - sharp) + diffuse, reach);
      }
      if (visualSteps === 2) {
        r *= e >= 0.5 ? 1.12 : 1.04;
        alpha *= e >= 0.5 ? 0.97 : 1.1;
      }
      put(x, y, r, au, alpha, blur, z, i, sheen);
    }
    // Label pins do not enter the cash sample.
    const trendWeight = weights[0] + weights[1];
    if (trendWeight > 0 && e === 0 && u > 0.79) {
      const focus = ease(0.8, 1, u) * trendWeight;
      for (let l = 0; l <= 1; l++) {
        put(
          study.x + 467 * scale,
          study.y + (l ? 104 : 310) * scale,
          max(2.4, 3.15 * scale),
          l,
          focus,
          0.05,
          1,
          l,
          0,
          true,
        );
      }
    }
    return count / 6;
  }
  return { render, pose, points, N, gloss };
}
