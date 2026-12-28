import { describe, expect, it } from "vitest"
import {
  buildPageList,
  filterStories,
  formatNewsClock,
  formatNewsSource,
  formatNewsTime,
  parseSymbolsInput,
  storyMatchesFeedFilter,
  storyNeedsTranslation,
  type NewsStory,
} from "../src/features/news/types"

const sample: NewsStory[] = [
  {
    id: "https://finance.yahoo.com/news/nvda-1.html",
    title: "NVIDIA Blackwell ramp beats supply estimates",
    summary: "Rack yields improved ahead of Q4 guidance.",
    publisher: "Reuters",
    link: "https://finance.yahoo.com/news/nvda-1.html",
    publishedAt: "2026-12-23T14:00:00Z",
    symbols: ["NVDA", "TSM"],
    provider: "Yahoo Finance",
    saved: true,
  },
  {
    id: "https://finance.yahoo.com/news/cpi-2.html",
    title: "US CPI preview: bond yields watch services inflation",
    summary: "10Y Treasury yields hover near 4.35%.",
    publisher: "Bloomberg",
    link: "https://finance.yahoo.com/news/cpi-2.html",
    publishedAt: "2026-12-23T10:00:00Z",
    symbols: ["宏观"],
    provider: "Finnhub",
    saved: false,
  },
]

describe("news feed helpers", () => {
  it("parses and deduplicates ticker symbols cleanly", () => {
    expect(parseSymbolsInput("nvda, mu、LITE; brk-b invalid! nvda")).toEqual(["NVDA", "MU", "LITE", "BRK-B"])
  })

  it("filters by scope, saved tab, and search query including translated copy", () => {
    expect(filterStories(sample, [sample[0]], "__all__", "").length).toBe(2)
    expect(filterStories(sample, [sample[0]], "__saved__", "").map((s) => s.id)).toEqual([sample[0].id])
    expect(filterStories(sample, [sample[0]], "TSM", "").map((s) => s.id)).toEqual([sample[0].id])
    expect(filterStories(sample, [sample[0]], "__all__", "cpi bloomberg").map((s) => s.id)).toEqual([
      sample[1].id,
    ])
    const translations = {
      [sample[0].id]: {
        id: sample[0].id,
        title: "英伟达 Blackwell 产能爬坡超预期",
        summary: "四季度指引前机柜良率改善。",
      },
    }
    expect(filterStories(sample, [sample[0]], "__all__", "机柜良率", translations).map((s) => s.id)).toEqual([
      sample[0].id,
    ])
  })

  it("detects when stories need translation for the active app locale", () => {
    expect(storyNeedsTranslation(sample[0], "zh-CN")).toBe(true)
    expect(storyNeedsTranslation(sample[0], "en")).toBe(false)
    expect(storyNeedsTranslation({ title: "NVIDIA Blackwell 芯片出货量超预期", summary: "" }, "zh-CN")).toBe(
      false,
    )
    expect(storyNeedsTranslation({ title: "NVIDIA Blackwell 芯片出货量超预期", summary: "" }, "en")).toBe(
      true,
    )
    expect(storyNeedsTranslation({ title: "12345", summary: "" }, "zh-CN")).toBe(false)
  })

  it("filters stories strictly by macro, holdings, and watchlist checkboxes", () => {
    const unrelated: NewsStory = {
      id: "https://example.com/other",
      title: "Retail chain opens new stores in Midwest",
      summary: "Unrelated local retail expansion.",
      publisher: "Custom Feed",
      link: "https://example.com/other",
      publishedAt: "2026-12-23T09:00:00Z",
      symbols: ["自定义源"],
      provider: "Custom",
      saved: false,
    }
    const customMatch: NewsStory = {
      ...unrelated,
      id: "https://example.com/nvda-custom",
      title: "Supply chain check: NVDA rack shipments accelerate",
    }
    const all = [...sample, unrelated, customMatch]

    // Macro off, holdings=[NVDA], watchlist=[MU]: keeps NVDA stories (including custom mention), drops macro & unrelated
    const filter = {
      includeMarket: false,
      includeHoldings: true,
      includeWatchlist: true,
      holdingSymbols: ["NVDA"],
      watchlistSymbols: ["MU"],
    }
    expect(storyMatchesFeedFilter(unrelated, filter)).toBe(false)
    expect(storyMatchesFeedFilter(customMatch, filter)).toBe(true)
    expect(filterStories(all, [], "__all__", "", undefined, filter).map((s) => s.id)).toEqual([
      sample[0].id,
      customMatch.id,
    ])

    // Macro only: keeps only CPI macro story
    const macroOnly = { ...filter, includeMarket: true, includeHoldings: false, includeWatchlist: false }
    expect(filterStories(all, [], "__all__", "", undefined, macroOnly).map((s) => s.id)).toEqual([
      sample[1].id,
    ])

    // All off: displays nothing
    const none = { ...filter, includeMarket: false, includeHoldings: false, includeWatchlist: false }
    expect(filterStories(all, [], "__all__", "", undefined, none)).toEqual([])
  })

  it("formats ISO timestamps and deduplicates sources safely", () => {
    expect(formatNewsTime("")).toBe("")
    expect(formatNewsTime("invalid")).toBe("")
    expect(formatNewsTime("2026-12-23T14:00:00Z")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/)
    expect(formatNewsClock("2026-12-23T14:05:00Z")).toMatch(/\d{2}:\d{2}/)
    expect(formatNewsClock("invalid")).toBe("")
    expect(formatNewsSource("Yahoo Finance", "Yahoo Finance")).toEqual({ primary: "Yahoo Finance" })
    expect(formatNewsSource("Reuters", "Yahoo Finance")).toEqual({
      primary: "Reuters",
      via: "Yahoo Finance",
    })
  })

  it("builds compact page token lists with ellipsis for wide ranges", () => {
    expect(buildPageList(1, 1)).toEqual([1])
    expect(buildPageList(2, 5)).toEqual([1, 2, 3, 4, 5])
    expect(buildPageList(1, 10)).toEqual([1, 2, "ellipsis", 10])
    expect(buildPageList(5, 10)).toEqual([1, "ellipsis", 4, 5, 6, "ellipsis", 10])
    expect(buildPageList(10, 10)).toEqual([1, "ellipsis", 9, 10])
  })
})
