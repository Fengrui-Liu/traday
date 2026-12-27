import { defineFunction } from "@openuidev/react-lang"
import { z } from "zod/v4"

const numSeries = z.array(z.number().nullable())
const nullableNumSeries = z.array(z.number().nullable())

function round(value: number, digits = 4): number {
  const scale = 10 ** digits
  return Math.round(value * scale) / scale
}

function asFinite(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) ? v : null
}

function asPositive(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null
}

function clampWindow(window: number, min: number, max: number): number {
  const w = Math.trunc(window)
  if (!Number.isFinite(w) || w < min || w > max) {
    throw new Error(`window must be between ${min} and ${max}`)
  }
  return w
}

function quantile(sorted: number[], p: number): number {
  if (!sorted.length) return 0
  if (sorted.length === 1) return sorted[0]
  const pos = (sorted.length - 1) * p
  const lo = Math.floor(pos)
  const hi = Math.ceil(pos)
  const weight = pos - lo
  return sorted[lo] * (1 - weight) + sorted[hi] * weight
}

export const Normalize = defineFunction({
  name: "Normalize",
  description:
    "Rebases a numeric price series so its first positive finite value equals base (default 100). Preserves nulls for missing points.",
  params: z.object({
    values: numSeries,
    base: z.number().optional(),
  }),
  returns: nullableNumSeries,
  fn: ({ values, base = 100 }) => {
    if (!Number.isFinite(base)) throw new Error("base must be finite")
    const first = values.find((v) => asPositive(v) !== null) ?? null
    if (first === null) return values.map(() => null)
    return values.map((v) => {
      const n = asFinite(v)
      return n === null ? null : round((n / first) * base)
    })
  },
})

export const ReturnSeries = defineFunction({
  name: "ReturnSeries",
  description:
    "Cumulative percentage return series from the first positive finite price: (price / first - 1) * 100, e.g. [100, 108, 95] -> [0, 8, -5].",
  params: z.object({ values: numSeries }),
  returns: nullableNumSeries,
  fn: ({ values }) => {
    const first = values.find((v) => asPositive(v) !== null) ?? null
    if (first === null) return values.map(() => null)
    return values.map((v) => {
      const n = asFinite(v)
      return n === null ? null : round((n / first - 1) * 100)
    })
  },
})

export const SMA = defineFunction({
  name: "SMA",
  description:
    "Strict Simple Moving Average over window points (1..252). Returns null until a full window of finite values is available.",
  params: z.object({
    values: numSeries,
    window: z.number(),
  }),
  returns: nullableNumSeries,
  fn: ({ values, window }) => {
    const w = clampWindow(window, 1, 252)
    const out: (number | null)[] = new Array(values.length).fill(null)
    for (let i = w - 1; i < values.length; i++) {
      let sum = 0
      let ok = true
      for (let j = i - w + 1; j <= i; j++) {
        const n = asFinite(values[j])
        if (n === null) {
          ok = false
          break
        }
        sum += n
      }
      if (ok) out[i] = round(sum / w)
    }
    return out
  },
})

export const EMA = defineFunction({
  name: "EMA",
  description:
    "Exponential Moving Average over window points (1..252), seeded by the first contiguous window SMA. Returns null before seed.",
  params: z.object({
    values: numSeries,
    window: z.number(),
  }),
  returns: nullableNumSeries,
  fn: ({ values, window }) => {
    const w = clampWindow(window, 1, 252)
    const k = 2 / (w + 1)
    const out: (number | null)[] = new Array(values.length).fill(null)
    let prev: number | null = null
    let run = 0
    let seedSum = 0
    for (let i = 0; i < values.length; i++) {
      const n = asFinite(values[i])
      if (n === null) {
        if (prev === null) {
          run = 0
          seedSum = 0
        }
        continue
      }
      if (prev === null) {
        seedSum += n
        run += 1
        if (run === w) {
          prev = seedSum / w
          out[i] = round(prev)
        }
      } else {
        prev = n * k + prev * (1 - k)
        out[i] = round(prev)
      }
    }
    return out
  },
})

export const Drawdown = defineFunction({
  name: "Drawdown",
  description:
    "Running peak-to-trough drawdown percentage series: (price / runningPeak - 1) * 100. Always <= 0 (0 at new highs).",
  params: z.object({ values: numSeries }),
  returns: nullableNumSeries,
  fn: ({ values }) => {
    let peak = -Infinity
    return values.map((v) => {
      const n = asPositive(v)
      if (n === null) return null
      if (n > peak) peak = n
      return round((n / peak - 1) * 100)
    })
  },
})

export const RSI = defineFunction({
  name: "RSI",
  description:
    "Wilder's Relative Strength Index (0 to 100) over window periods (default 14, range 2..100). Returns null during warm-up.",
  params: z.object({
    values: numSeries,
    window: z.number().optional(),
  }),
  returns: nullableNumSeries,
  fn: ({ values, window = 14 }) => {
    const w = clampWindow(window, 2, 100)
    const out: (number | null)[] = new Array(values.length).fill(null)
    let prevPrice: number | null = null
    let gainSum = 0
    let lossSum = 0
    let avgGain: number | null = null
    let avgLoss: number | null = null
    let deltas = 0

    for (let i = 0; i < values.length; i++) {
      const n = asFinite(values[i])
      if (n === null) continue
      if (prevPrice === null) {
        prevPrice = n
        continue
      }
      const delta = n - prevPrice
      prevPrice = n
      const gain = delta > 0 ? delta : 0
      const loss = delta < 0 ? -delta : 0
      if (avgGain === null || avgLoss === null) {
        gainSum += gain
        lossSum += loss
        deltas += 1
        if (deltas === w) {
          avgGain = gainSum / w
          avgLoss = lossSum / w
          const rsi = avgLoss === 0 ? (avgGain === 0 ? 50 : 100) : 100 - 100 / (1 + avgGain / avgLoss)
          out[i] = round(rsi, 2)
        }
      } else {
        avgGain = (avgGain * (w - 1) + gain) / w
        avgLoss = (avgLoss * (w - 1) + loss) / w
        const rsi = avgLoss === 0 ? (avgGain === 0 ? 50 : 100) : 100 - 100 / (1 + avgGain / avgLoss)
        out[i] = round(rsi, 2)
      }
    }
    return out
  },
})

export const RiskMetrics = defineFunction({
  name: "RiskMetrics",
  description:
    "Computes key risk & return metrics from a positive price series (default 252 trading days/year): {count, start, end, totalReturnPct, maxDrawdownPct, annualizedVolPct, cagrPct, sharpeApprox, peak, trough}.",
  params: z.object({
    values: numSeries,
    periodsPerYear: z.number().optional(),
  }),
  returns: z.object({
    count: z.number(),
    start: z.number().nullable(),
    end: z.number().nullable(),
    totalReturnPct: z.number().nullable(),
    maxDrawdownPct: z.number().nullable(),
    annualizedVolPct: z.number().nullable(),
    cagrPct: z.number().nullable(),
    sharpeApprox: z.number().nullable(),
    peak: z.number().nullable(),
    trough: z.number().nullable(),
  }),
  fn: ({ values, periodsPerYear = 252 }) => {
    const ppy = Number.isFinite(periodsPerYear) && periodsPerYear > 0 ? periodsPerYear : 252
    const clean = values.map(asPositive).filter((v): v is number => v !== null)
    const count = clean.length
    if (count === 0) {
      return {
        count: 0,
        start: null,
        end: null,
        totalReturnPct: null,
        maxDrawdownPct: null,
        annualizedVolPct: null,
        cagrPct: null,
        sharpeApprox: null,
        peak: null,
        trough: null,
      }
    }
    const start = clean[0]
    const end = clean[count - 1]
    let peak = clean[0]
    let trough = clean[0]
    let runningPeak = clean[0]
    let maxDd = 0
    const returns: number[] = []
    for (let i = 0; i < count; i++) {
      const p = clean[i]
      if (p > peak) peak = p
      if (p < trough) trough = p
      if (p > runningPeak) runningPeak = p
      const dd = (p / runningPeak - 1) * 100
      if (dd < maxDd) maxDd = dd
      if (i > 0) returns.push(p / clean[i - 1] - 1)
    }
    const totalReturnPct = count >= 2 ? round((end / start - 1) * 100, 2) : 0
    const cagrPct =
      count >= 2 && end > 0 ? round((Math.pow(end / start, ppy / (count - 1)) - 1) * 100, 2) : null
    let annualizedVolPct: number | null = null
    let sharpeApprox: number | null = null
    if (returns.length >= 2) {
      const mean = returns.reduce((a, b) => a + b, 0) / returns.length
      const variance = returns.reduce((a, r) => a + (r - mean) ** 2, 0) / (returns.length - 1)
      const stdev = Math.sqrt(variance)
      annualizedVolPct = round(stdev * Math.sqrt(ppy) * 100, 2)
      sharpeApprox = stdev > 0 ? round((mean / stdev) * Math.sqrt(ppy), 2) : null
    }
    return {
      count,
      start: round(start),
      end: round(end),
      totalReturnPct,
      maxDrawdownPct: round(maxDd, 2),
      annualizedVolPct,
      cagrPct,
      sharpeApprox,
      peak: round(peak),
      trough: round(trough),
    }
  },
})

export const ValuationPercentile = defineFunction({
  name: "ValuationPercentile",
  description:
    "Historical range and percentile rank (0..100) for a metric series (PE, gross margin, price, yield). Defaults current to the latest finite value.",
  params: z.object({
    values: numSeries,
    current: z.number().nullable().optional(),
  }),
  returns: z.object({
    count: z.number(),
    current: z.number().nullable(),
    min: z.number().nullable(),
    p25: z.number().nullable(),
    median: z.number().nullable(),
    p75: z.number().nullable(),
    max: z.number().nullable(),
    percentile: z.number().nullable(),
  }),
  fn: ({ values, current }) => {
    const clean = values.map(asFinite).filter((v): v is number => v !== null)
    const count = clean.length
    if (count === 0) {
      return {
        count: 0,
        current: null,
        min: null,
        p25: null,
        median: null,
        p75: null,
        max: null,
        percentile: null,
      }
    }
    const target = asFinite(current) ?? clean[count - 1]
    const sorted = [...clean].sort((a, b) => a - b)
    let below = 0
    let equal = 0
    for (const v of sorted) {
      if (v < target) below += 1
      else if (v === target) equal += 1
    }
    const rank =
      count === 1 ? 50 : ((below + 0.5 * Math.max(0, equal - (equal > 0 ? 1 : 0))) / (count - 1)) * 100
    const clamped = Math.max(0, Math.min(100, rank))
    return {
      count,
      current: round(target),
      min: round(sorted[0]),
      p25: round(quantile(sorted, 0.25)),
      median: round(quantile(sorted, 0.5)),
      p75: round(quantile(sorted, 0.75)),
      max: round(sorted[count - 1]),
      percentile: round(clamped, 1),
    }
  },
})

export const financeFunctions = [
  Normalize,
  ReturnSeries,
  SMA,
  EMA,
  Drawdown,
  RSI,
  RiskMetrics,
  ValuationPercentile,
]
