import { describe, expect, it } from "vitest"
import { filterStories, formatNewsTime, parseSymbolsInput, type NewsStory } from "../src/features/news/types"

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

  it("filters by scope, saved tab, and search query", () => {
    expect(filterStories(sample, [sample[0]], "__all__", "").length).toBe(2)
    expect(filterStories(sample, [sample[0]], "__saved__", "").map((s) => s.id)).toEqual([sample[0].id])
    expect(filterStories(sample, [sample[0]], "TSM", "").map((s) => s.id)).toEqual([sample[0].id])
    expect(filterStories(sample, [sample[0]], "__all__", "cpi bloomberg").map((s) => s.id)).toEqual([
      sample[1].id,
    ])
  })

  it("formats ISO timestamps safely", () => {
    expect(formatNewsTime("")).toBe("")
    expect(formatNewsTime("invalid")).toBe("")
    expect(formatNewsTime("2026-12-23T14:00:00Z")).toMatch(/\d{2}-\d{2} \d{2}:\d{2}/)
  })
})
