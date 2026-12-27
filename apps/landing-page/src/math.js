export const clamp = (x) => Math.min(1, Math.max(0, x));
export const mix = (from, to, amount) => from + (to - from) * amount;

export function ease(start, end, value) {
  const t = clamp((value - start) / (end - start));
  return t * t * (3 - 2 * t);
}
