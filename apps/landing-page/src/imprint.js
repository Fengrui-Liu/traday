import { ease } from './math.js';

// A drawn motif, generated entirely from curves. No image or device input.
// A spiral with evenly spaced samples bends around an off-centre loop.
export function createImprint(count) {
  const x = new Float32Array(count);
  const y = new Float32Array(count);
  const density = new Float32Array(count);
  const gold = new Float32Array(count);
  const { sqrt, PI, cos, sin, exp, hypot, abs } = Math;
  for (let i = 0; i < count; i++) {
    const r = sqrt((i + 0.5) / count);
    const theta = r * 22 * 2 * PI;
    const u = r * cos(theta);
    const v = r * sin(theta);
    // Pull the lower ridges into an opening, then incline the print.
    const tail = exp(-((u - 0.04) ** 2) * 12) * ease(0, 0.68, v);
    const py = v * (1.04 + 0.68 * (1 - r)) + tail * 0.52 + 0.046 * sin(5 * u + 0.8) - 0.05;
    const px = u * 0.86 + 0.083 * sin(4.7 * py - 0.72) - 0.045 * py;
    x[i] = 0.5 + 0.448 * (0.945 * px - 0.327 * py);
    y[i] = 0.5 + 0.448 * (0.327 * px + 0.945 * py);
    const edge = hypot(px / 0.91, py);
    const breaks = abs(sin(1.54 * theta + 1.41 * cos(0.37 * theta) + 1.4 * py));
    density[i] = (1 - ease(0.79, 1.054, edge)) * (0.06 + 0.94 * ease(0.025, 0.22, breaks));
    gold[i] = ease(-0.18, 0.23, px - 0.27 * py + 0.15 * sin(6 * py + 1.1) - 0.12);
  }
  return { x, y, density, gold };
}
