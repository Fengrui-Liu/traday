import { describe, expect, test } from "vitest"
import { checked } from "../src/features/boards/board"
import {
  Drawdown,
  EMA,
  Normalize,
  ReturnSeries,
  RiskMetrics,
  RSI,
  SMA,
  ValuationPercentile,
} from "../src/openui/functions"
import { guide, libraries, versions } from "../src/openui/guide"

describe("finance pure functions", () => {
  test("Normalize and ReturnSeries rebase from first positive finite price and preserve nulls", () => {
    expect(Normalize.fn({ values: [null, 200, 220, null, 180] })).toEqual([null, 100, 110, null, 90])
    expect(Normalize.fn({ values: [50, 75], base: 1 })).toEqual([1, 1.5])
    expect(ReturnSeries.fn({ values: [null, 100, 105, 95] })).toEqual([null, 0, 5, -5])
    expect(Normalize.fn({ values: [null, 0, -5] })).toEqual([null, null, null])
  })

  test("SMA returns null until a full contiguous window is available", () => {
    expect(SMA.fn({ values: [10, 20, 30, 40, 50], window: 3 })).toEqual([null, null, 20, 30, 40])
    expect(SMA.fn({ values: [10, null, 30, 40, 50], window: 3 })).toEqual([null, null, null, null, 40])
    expect(() => SMA.fn({ values: [1, 2], window: 0 })).toThrow()
  })

  test("EMA seeds with first full SMA and applies exponential smoothing", () => {
    const result = EMA.fn({ values: [10, 20, 30, 40], window: 3 })
    // seed = 20, k = 2/(3+1) = 0.5 -> 40*0.5 + 20*0.5 = 30
    expect(result).toEqual([null, null, 20, 30])
  })

  test("Drawdown tracks peak-to-trough percentage <= 0", () => {
    expect(Drawdown.fn({ values: [100, 120, 90, 108, 130, 117] })).toEqual([0, 0, -25, -10, 0, -10])
  })

  test("RSI computes Wilder smoothed RSI and handles monotonic series", () => {
    const up = RSI.fn({ values: [10, 11, 12, 13, 14], window: 3 })
    expect(up).toEqual([null, null, null, 100, 100])
    const down = RSI.fn({ values: [14, 13, 12, 11, 10], window: 3 })
    expect(down).toEqual([null, null, null, 0, 0])
    const mixed = RSI.fn({ values: [100, 102, 101, 103, 102, 104], window: 3 })
    expect(mixed[0]).toBeNull()
    expect(mixed[3]).toBeGreaterThan(50)
    expect(mixed[3]).toBeLessThan(100)
  })

  test("RiskMetrics summarizes return, max drawdown, annualized volatility, CAGR and Sharpe", () => {
    const metrics = RiskMetrics.fn({ values: [100, 110, 99, 120, 126], periodsPerYear: 252 })
    expect(metrics.count).toBe(5)
    expect(metrics.start).toBe(100)
    expect(metrics.end).toBe(126)
    expect(metrics.totalReturnPct).toBe(26)
    expect(metrics.maxDrawdownPct).toBe(-10)
    expect(metrics.peak).toBe(126)
    expect(metrics.trough).toBe(99)
    expect(metrics.annualizedVolPct).toBeGreaterThan(0)
    expect(metrics.sharpeApprox).toBeGreaterThan(0)
    expect(RiskMetrics.fn({ values: [] }).count).toBe(0)
  })

  test("ValuationPercentile computes quartiles and empirical percentile rank", () => {
    const stats = ValuationPercentile.fn({ values: [10, 20, 30, 40, 50], current: 40 })
    expect(stats).toEqual({
      count: 5,
      current: 40,
      min: 10,
      p25: 20,
      median: 30,
      p75: 40,
      max: 50,
      percentile: 75,
    })
    // Defaults current to latest value
    expect(ValuationPercentile.fn({ values: [10, 20, 30] }).percentile).toBe(100)
  })
})

describe("extended OpenUI finance library integration", () => {
  test("dashboard and intelligent-ui expose finance primitives and validate cleanly", () => {
    expect(libraries.dashboard.components.ValuationBand).toBeDefined()
    expect(libraries.dashboard.components.Candlestick).toBeDefined()
    expect(libraries["intelligent-ui"].components.ValuationBand).toBeDefined()
    expect(libraries["intelligent-ui"].components.Candlestick).toBeDefined()
    expect(guide).toContain("@RiskMetrics")
    expect(guide).toContain("ValuationBand")
    expect(guide).toContain("Candlestick")

    const dashboardOpenUI = `root = Dashboard([sec])
sec = Section("技术与估值", [p1, p2])
p1 = Panel(c1, 0, 0, 12, 16)
p2 = Panel(c2, 12, 0, 12, 16)
data = Query("price_history", {connection: "yahoo", symbol: "NVDA", days: "60"}, {rows: []})
ma10 = @SMA(data.rows.close, 10)
ema12 = @EMA(data.rows.close, 12)
dd = @Drawdown(data.rows.close)
rm = @RiskMetrics(data.rows.close)
vp = @ValuationPercentile(data.rows.close)
c1 = Card("估值与风险", [band], "full")
band = ValuationBand("近 60 日价格分位", vp.current, vp.min, vp.max, vp.median, vp.p25, vp.p75, vp.percentile, "$")
c2 = Card("走势与回撤", [ts], "full")
ts = TimeSeries(data.rows.date, [s1, s2, s3], "line")
s1 = Series("收盘", data.rows.close)
s2 = Series("SMA10", ma10)
s3 = Series("EMA12", ema12)`

    expect(
      checked(
        {
          libraryId: "dashboard",
          libraryVersion: versions.dashboard,
          openUI: dashboardOpenUI,
        },
        ["price_history"],
      ),
    ).toEqual(["price_history"])

    const chatCandleOpenUI = `root = Col([candle])
data = Query("mcp_ohlc_bars", {connection: "mcp_ohlc", symbol: "NVDA"}, {rows: []})
ma5 = @SMA(data.rows.close, 5)
candle = Candlestick(data.rows.date, data.rows.open, data.rows.high, data.rows.low, data.rows.close, data.rows.volume, [{label: "MA5", values: ma5}], "$", 260)`

    expect(
      checked(
        {
          libraryId: "intelligent-ui",
          libraryVersion: versions["intelligent-ui"],
          openUI: chatCandleOpenUI,
        },
        ["mcp_ohlc_bars"],
      ),
    ).toEqual(["mcp_ohlc_bars"])
  })
})
