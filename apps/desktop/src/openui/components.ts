import { createElement, useState, type ReactNode } from "react"
import { defineComponent, type ComponentRenderProps } from "@openuidev/react-lang"
import { z } from "zod/v4"

// Keep finance/components.ts dependency-free so build-openui-validator.mjs can load it in raw Node ESM.
const isEn = () => typeof document !== "undefined" && document.documentElement.lang === "en"

const numSeries = z.array(z.number().nullable())

function formatNum(value: number | null | undefined, unit?: string): string {
  if (typeof value !== "number" || !Number.isFinite(value)) return "—"
  const abs = Math.abs(value)
  const text =
    abs >= 1_000_000_000
      ? (value / 1_000_000_000).toFixed(2) + "B"
      : abs >= 1_000_000
        ? (value / 1_000_000).toFixed(2) + "M"
        : abs >= 1000
          ? value.toLocaleString("en-US", { maximumFractionDigits: 2 })
          : value.toFixed(abs >= 100 ? 1 : 2)
  if (!unit) return text
  if (unit === "$" || unit === "¥" || unit === "€") return unit + text
  return text + unit
}

function formatVol(value: number | null | undefined): string {
  if (typeof value !== "number" || !Number.isFinite(value)) return "—"
  if (value >= 1_000_000_000) return (value / 1_000_000_000).toFixed(2) + "B"
  if (value >= 1_000_000) return (value / 1_000_000).toFixed(2) + "M"
  if (value >= 1_000) return (value / 1_000).toFixed(1) + "K"
  return String(Math.round(value))
}

const valuationBandSchema = z.object({
  label: z.string(),
  current: z.number().nullable(),
  min: z.number().nullable(),
  max: z.number().nullable(),
  median: z.number().nullable().optional(),
  p25: z.number().nullable().optional(),
  p75: z.number().nullable().optional(),
  percentile: z.number().nullable().optional(),
  unit: z.string().optional(),
  caption: z.string().optional(),
})

type ValuationBandProps = z.infer<typeof valuationBandSchema>

function ValuationBandView({ props, bindSource }: ComponentRenderProps<ValuationBandProps>) {
  const { label, current, min, max, median, p25, p75, percentile, unit, caption } = props
  const validRange =
    typeof min === "number" &&
    Number.isFinite(min) &&
    typeof max === "number" &&
    Number.isFinite(max) &&
    max > min
  const pctOf = (v: number | null | undefined) => {
    if (!validRange || typeof v !== "number" || !Number.isFinite(v)) return null
    return Math.max(0, Math.min(100, ((v - min) / (max - min)) * 100))
  }
  const currentPos = pctOf(current)
  const medianPos = pctOf(median)
  const p25Pos = pctOf(p25)
  const p75Pos = pctOf(p75)
  const rank =
    typeof percentile === "number" && Number.isFinite(percentile)
      ? Math.max(0, Math.min(100, percentile))
      : currentPos
  const zone = rank === null ? "" : rank <= 30 ? "low" : rank >= 70 ? "high" : "mid"
  const en = isEn()
  const zoneLabel =
    rank === null
      ? ""
      : en
        ? `${rank.toFixed(0)}% pct · ${rank <= 30 ? "Low" : rank >= 70 ? "High" : "Mid"}`
        : `${rank.toFixed(0)}% 分位 · ${rank <= 30 ? "偏低" : rank >= 70 ? "偏高" : "中位"}`

  return createElement(
    "div",
    { className: "fin-band", ...(bindSource?.() ?? {}) },
    createElement(
      "div",
      { className: "fin-band-head" },
      createElement("span", { className: "fin-band-label" }, label),
      createElement(
        "div",
        { className: "fin-band-metrics" },
        createElement(
          "strong",
          { className: "fin-band-current", ...(bindSource?.("current") ?? {}) },
          formatNum(current, unit),
        ),
        zoneLabel &&
          createElement("span", { className: `fin-band-badge fin-band-badge--${zone}` }, zoneLabel),
      ),
    ),
    createElement(
      "div",
      {
        className: "fin-band-track",
        role: "img",
        "aria-label": en ? `${label} historical range` : `${label} 历史区间`,
      },
      p25Pos !== null &&
        p75Pos !== null &&
        p75Pos > p25Pos &&
        createElement("div", {
          className: "fin-band-iqr",
          style: { left: `${p25Pos}%`, width: `${p75Pos - p25Pos}%` },
          title: `P25–P75: ${formatNum(p25, unit)} ~ ${formatNum(p75, unit)}`,
        }),
      medianPos !== null &&
        createElement("div", {
          className: "fin-band-median",
          style: { left: `${medianPos}%` },
          title: `${en ? "Median" : "中位数"}: ${formatNum(median, unit)}`,
        }),
      currentPos !== null &&
        createElement("div", {
          className: `fin-band-marker fin-band-marker--${zone || "mid"}`,
          style: { left: `${currentPos}%` },
          title: `${en ? "Current" : "当前"}: ${formatNum(current, unit)}`,
        }),
    ),
    createElement(
      "div",
      { className: "fin-band-axis" },
      createElement("span", null, `${en ? "Low" : "低"} ${formatNum(min, unit)}`),
      median !== undefined &&
        median !== null &&
        createElement("span", null, `${en ? "Med" : "中位"} ${formatNum(median, unit)}`),
      createElement("span", null, `${en ? "High" : "高"} ${formatNum(max, unit)}`),
    ),
    caption && createElement("div", { className: "fin-band-caption" }, caption),
  )
}

export const ValuationBand = defineComponent({
  name: "ValuationBand",
  props: valuationBandSchema,
  description:
    "Horizontal historical valuation or price range band showing min, P25–P75 interquartile band, median tick, and current marker with percentile badge. Works directly with @ValuationPercentile(series).",
  component: ValuationBandView,
})

const overlaySchema = z.object({
  label: z.string(),
  values: numSeries,
  color: z.string().optional(),
})

const candlestickSchema = z.object({
  dates: z.array(z.string()),
  open: numSeries,
  high: numSeries,
  low: numSeries,
  close: numSeries,
  volume: numSeries.optional(),
  overlays: z.array(overlaySchema).optional(),
  unit: z.string().optional(),
  height: z.number().optional(),
})

type CandlestickProps = z.infer<typeof candlestickSchema>

const OVERLAY_COLORS = ["#3b82f6", "#f59e0b", "#a855f7", "#06b6d4"]

function CandlestickView({ props, bindSource }: ComponentRenderProps<CandlestickProps>) {
  const { dates, open, high, low, close, volume, overlays = [], unit = "$", height = 240 } = props
  const [hovered, setHovered] = useState<number | null>(null)
  const count = Math.min(dates.length, open.length, high.length, low.length, close.length)
  const validIndices: number[] = []
  let priceMin = Infinity
  let priceMax = -Infinity
  let maxVol = 0

  for (let i = 0; i < count; i++) {
    const o = open[i],
      h = high[i],
      l = low[i],
      c = close[i]
    if (
      typeof o === "number" &&
      typeof h === "number" &&
      typeof l === "number" &&
      typeof c === "number" &&
      Number.isFinite(o) &&
      Number.isFinite(h) &&
      Number.isFinite(l) &&
      Number.isFinite(c)
    ) {
      validIndices.push(i)
      priceMin = Math.min(priceMin, l, o, c)
      priceMax = Math.max(priceMax, h, o, c)
    }
    const v = volume?.[i]
    if (typeof v === "number" && Number.isFinite(v) && v > maxVol) maxVol = v
  }
  for (const ov of overlays) {
    for (let i = 0; i < count; i++) {
      const v = ov.values[i]
      if (typeof v === "number" && Number.isFinite(v)) {
        priceMin = Math.min(priceMin, v)
        priceMax = Math.max(priceMax, v)
      }
    }
  }

  if (!validIndices.length || !Number.isFinite(priceMin) || !Number.isFinite(priceMax)) {
    return createElement(
      "div",
      { className: "fin-candle-empty", ...(bindSource?.() ?? {}) },
      isEn() ? "No valid OHLC candlestick data available" : "暂无有效的 OHLC K 线数据",
    )
  }

  const hPx = Math.max(160, Math.min(480, Math.round(height)))
  const svgW = 680
  const hasVol = maxVol > 0
  const padL = 52
  const padR = 14
  const padT = 10
  const padB = 22
  const volH = hasVol ? Math.round(hPx * 0.2) : 0
  const gapH = hasVol ? 10 : 0
  const plotW = svgW - padL - padR
  const priceH = Math.max(80, hPx - padT - padB - volH - gapH)
  const span = priceMax > priceMin ? priceMax - priceMin : Math.max(1, Math.abs(priceMax) * 0.05)
  const lo = priceMin - span * 0.06
  const hi = priceMax + span * 0.06
  const yOf = (p: number) => padT + ((hi - p) / (hi - lo)) * priceH
  const step = plotW / Math.max(1, count)
  const xOf = (i: number) => padL + (i + 0.5) * step
  const bodyW = Math.max(2, Math.min(12, step * 0.62))

  const activeIndex = hovered ?? validIndices[validIndices.length - 1]
  const aO = open[activeIndex],
    aH = high[activeIndex],
    aL = low[activeIndex],
    aC = close[activeIndex]
  const aChg = typeof aO === "number" && typeof aC === "number" && aO > 0 ? ((aC - aO) / aO) * 100 : null
  const aUp = typeof aO === "number" && typeof aC === "number" ? aC >= aO : true

  const yTicks = [0, 0.33, 0.67, 1].map((t) => {
    const val = hi - (hi - lo) * t
    return { y: padT + priceH * t, label: formatNum(val, unit) }
  })

  const xTickCount = Math.min(5, count)
  const xTicks: { x: number; label: string }[] = []
  for (let k = 0; k < xTickCount; k++) {
    const idx = xTickCount === 1 ? 0 : Math.round((k / (xTickCount - 1)) * (count - 1))
    const raw = dates[idx] ?? ""
    xTicks.push({ x: xOf(idx), label: raw.length >= 10 ? raw.slice(5, 10) : raw })
  }

  const svgChildren: ReactNode[] = []
  // Horizontal grid + Y labels
  for (let idx = 0; idx < yTicks.length; idx++) {
    const tick = yTicks[idx]
    svgChildren.push(
      createElement("line", {
        key: `gy-${idx}`,
        x1: padL,
        x2: svgW - padR,
        y1: tick.y,
        y2: tick.y,
        className: "fin-candle-grid",
      }),
      createElement(
        "text",
        { key: `gt-${idx}`, x: padL - 6, y: tick.y + 3, textAnchor: "end", className: "fin-candle-tick" },
        tick.label,
      ),
    )
  }

  // Candlesticks & volume bars
  const volBaseY = padT + priceH + gapH + volH
  for (const i of validIndices) {
    const o = open[i]!,
      h = high[i]!,
      l = low[i]!,
      c = close[i]!
    const x = xOf(i)
    const up = c >= o
    const cls = up ? "fin-candle-up" : "fin-candle-down"
    const yTop = yOf(Math.max(o, c))
    const yBot = yOf(Math.min(o, c))
    svgChildren.push(
      createElement("line", {
        key: `w-${i}`,
        x1: x,
        x2: x,
        y1: yOf(h),
        y2: yOf(l),
        className: `${cls} fin-candle-wick`,
      }),
      createElement("rect", {
        key: `b-${i}`,
        x: x - bodyW / 2,
        y: yTop,
        width: bodyW,
        height: Math.max(1.5, yBot - yTop),
        rx: 1,
        className: cls,
      }),
    )
    if (hasVol) {
      const v = volume?.[i]
      if (typeof v === "number" && Number.isFinite(v) && v > 0) {
        const barH = Math.max(1, (v / maxVol) * volH)
        svgChildren.push(
          createElement("rect", {
            key: `v-${i}`,
            x: x - bodyW / 2,
            y: volBaseY - barH,
            width: bodyW,
            height: barH,
            className: `${cls} fin-candle-vol`,
          }),
        )
      }
    }
  }

  // Moving-average / indicator overlays
  overlays.forEach((ov, oi) => {
    const color = ov.color || OVERLAY_COLORS[oi % OVERLAY_COLORS.length]
    const segments: string[] = []
    let currentPath: string[] = []
    for (let i = 0; i < count; i++) {
      const v = ov.values[i]
      if (typeof v === "number" && Number.isFinite(v)) {
        currentPath.push(`${currentPath.length === 0 ? "M" : "L"}${xOf(i).toFixed(1)},${yOf(v).toFixed(1)}`)
      } else if (currentPath.length) {
        segments.push(currentPath.join(" "))
        currentPath = []
      }
    }
    if (currentPath.length) segments.push(currentPath.join(" "))
    segments.forEach((d, si) => {
      svgChildren.push(
        createElement("path", {
          key: `ov-${oi}-${si}`,
          d,
          fill: "none",
          stroke: color,
          strokeWidth: 1.5,
          strokeLinejoin: "round",
        }),
      )
    })
  })

  // Hover crosshair
  if (hovered !== null && validIndices.includes(hovered)) {
    const hx = xOf(hovered)
    svgChildren.push(
      createElement("line", {
        key: "cross-x",
        x1: hx,
        x2: hx,
        y1: padT,
        y2: padT + priceH + (hasVol ? gapH + volH : 0),
        className: "fin-candle-cross",
      }),
    )
  }

  // X-axis date ticks
  xTicks.forEach((t, idx) => {
    svgChildren.push(
      createElement(
        "text",
        {
          key: `xt-${idx}`,
          x: t.x,
          y: hPx - 5,
          textAnchor: idx === 0 ? "start" : idx === xTicks.length - 1 ? "end" : "middle",
          className: "fin-candle-tick",
        },
        t.label,
      ),
    )
  })

  // Invisible hit columns for smooth hover readout
  for (const i of validIndices) {
    svgChildren.push(
      createElement("rect", {
        key: `hit-${i}`,
        x: padL + i * step,
        y: padT,
        width: Math.max(2, step),
        height: priceH + (hasVol ? gapH + volH : 0),
        fill: "transparent",
        onMouseEnter: () => setHovered(i),
      }),
    )
  }

  return createElement(
    "div",
    { className: "fin-candle", ...(bindSource?.() ?? {}) },
    createElement(
      "div",
      { className: "fin-candle-bar" },
      createElement("span", { className: "fin-candle-date" }, dates[activeIndex] ?? ""),
      createElement("span", null, `${isEn() ? "O" : "开"} ${formatNum(aO, unit)}`),
      createElement("span", null, `${isEn() ? "H" : "高"} ${formatNum(aH, unit)}`),
      createElement("span", null, `${isEn() ? "L" : "低"} ${formatNum(aL, unit)}`),
      createElement(
        "strong",
        { className: aUp ? "fin-candle-text-up" : "fin-candle-text-down" },
        `${isEn() ? "C" : "收"} ${formatNum(aC, unit)}`,
      ),
      aChg !== null &&
        createElement(
          "span",
          { className: aUp ? "fin-candle-text-up" : "fin-candle-text-down" },
          `${aChg >= 0 ? "+" : ""}${aChg.toFixed(2)}%`,
        ),
      hasVol && createElement("span", null, `${isEn() ? "Vol" : "量"} ${formatVol(volume?.[activeIndex])}`),
    ),
    overlays.length > 0 &&
      createElement(
        "div",
        { className: "fin-candle-legend" },
        overlays.map((ov, oi) =>
          createElement(
            "span",
            { key: `${ov.label}-${oi}`, className: "fin-candle-legend-item" },
            createElement("i", {
              style: { backgroundColor: ov.color || OVERLAY_COLORS[oi % OVERLAY_COLORS.length] },
            }),
            ov.label,
          ),
        ),
      ),
    createElement(
      "svg",
      {
        className: "fin-candle-svg",
        viewBox: `0 0 ${svgW} ${hPx}`,
        role: "img",
        "aria-label": isEn() ? "OHLC Candlestick Chart" : "OHLC K线图",
        onMouseLeave: () => setHovered(null),
        ...(bindSource?.("close") ?? {}),
      },
      svgChildren,
    ),
  )
}

export const Candlestick = defineComponent({
  name: "Candlestick",
  props: candlestickSchema,
  description:
    "OHLC candlestick chart with optional volume histogram and moving-average overlay lines (e.g. from @SMA or @EMA). Use when OHLC columns are available.",
  component: CandlestickView,
})

export const financeComponents = [ValuationBand, Candlestick]
export const financeComponentNames = new Set(financeComponents.map((c) => c.name))
