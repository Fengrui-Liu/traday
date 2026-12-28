import { tr, type AppLocale } from "../../lib/i18n"

export type CustomFeed = {
  id: string
  name: string
  url: string
  enabled: boolean
}

export type NewsStory = {
  id: string
  title: string
  summary: string
  publisher: string
  link: string
  publishedAt: string
  symbols: string[]
  provider: string
  saved: boolean
}

export type NewsStatus = {
  finnhubConfigured: boolean
  finnhubSource: string
  finnhubHint: string
  feeds: CustomFeed[]
  saved: NewsStory[]
}

export type NewsBatch = {
  stories: NewsStory[]
  fetchedAt: string
  sourcesUsed: string[]
  warning?: string | null
}

export type NewsTranslationEntry = {
  id: string
  title: string
  summary: string
}

export type NewsTranslateOutput = {
  locale: string
  engine: string
  translations: NewsTranslationEntry[]
  warning?: string | null
}

export function storyNeedsTranslation(
  story: Pick<NewsStory, "title" | "summary">,
  targetLocale: AppLocale,
): boolean {
  const count = (text: string) => {
    let cjk = 0
    let latin = 0
    for (const ch of text) {
      const code = ch.charCodeAt(0)
      if (
        (code >= 0x3400 && code <= 0x4dbf) ||
        (code >= 0x4e00 && code <= 0x9fff) ||
        (code >= 0xf900 && code <= 0xfaff)
      ) {
        cjk += 1
      } else if ((code >= 65 && code <= 90) || (code >= 97 && code <= 122)) {
        latin += 1
      }
    }
    return { cjk, latin }
  }
  let { cjk, latin } = count(story.title)
  if (cjk === 0 && latin < 4 && story.summary) {
    const extra = count(story.summary)
    cjk += extra.cjk
    latin += extra.latin
  }
  if (targetLocale === "en") return cjk >= 2
  if (latin < 4) return false
  return !(cjk >= 4 && cjk * 4 >= latin)
}

export function parseSymbolsInput(raw: string): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const part of raw.split(/[\s,，、;；]+/)) {
    const sym = part.trim().toUpperCase()
    if (!sym || !/^[A-Z][A-Z0-9-]{0,14}$/.test(sym)) continue
    if (!seen.has(sym)) {
      seen.add(sym)
      out.push(sym)
    }
  }
  return out.slice(0, 16)
}

export function formatNewsTime(iso: string): string {
  if (!iso) return ""
  const ts = Date.parse(iso)
  if (!Number.isFinite(ts)) return ""
  const diffMin = Math.round((Date.now() - ts) / 60_000)
  if (diffMin >= 0 && diffMin < 60) {
    return diffMin <= 1 ? tr("news.time.justNow") : tr("news.time.minsAgo", { count: diffMin })
  }
  if (diffMin >= 60 && diffMin < 24 * 60) {
    return tr("news.time.hoursAgo", { count: Math.floor(diffMin / 60) })
  }
  const d = new Date(ts)
  const mm = String(d.getMonth() + 1).padStart(2, "0")
  const dd = String(d.getDate()).padStart(2, "0")
  const hh = String(d.getHours()).padStart(2, "0")
  const mi = String(d.getMinutes()).padStart(2, "0")
  return `${mm}-${dd} ${hh}:${mi}`
}

export function formatNewsClock(iso: string): string {
  if (!iso) return ""
  const ts = Date.parse(iso)
  if (!Number.isFinite(ts)) return ""
  const d = new Date(ts)
  const hh = String(d.getHours()).padStart(2, "0")
  const mi = String(d.getMinutes()).padStart(2, "0")
  return `${hh}:${mi}`
}

export function formatNewsSource(publisher: string, provider: string): { primary: string; via?: string } {
  const pub = publisher.trim()
  const prov = provider.trim()
  if (!pub) return { primary: prov }
  if (!prov || pub.toLowerCase() === prov.toLowerCase()) return { primary: pub }
  return { primary: pub, via: prov }
}

export type NewsFeedFilter = {
  includeMarket: boolean
  includeHoldings: boolean
  includeWatchlist: boolean
  holdingSymbols: string[]
  watchlistSymbols: string[]
}

export function storyMatchesFeedFilter(story: NewsStory, filter: NewsFeedFilter): boolean {
  if (filter.includeMarket && story.symbols.includes("宏观")) return true
  const matchesTickerSet = (symbols: string[]) => {
    if (symbols.length === 0) return false
    const set = new Set(symbols.map((s) => s.toUpperCase()))
    if (story.symbols.some((sym) => set.has(sym.toUpperCase()))) return true
    if (story.symbols.includes("自定义源")) {
      const text = `${story.title} ${story.summary}`.toUpperCase()
      for (const sym of set) {
        const escaped = sym.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
        if (new RegExp(`(^|[^A-Z0-9])${escaped}([^A-Z0-9]|$)`).test(text)) return true
      }
    }
    return false
  }
  if (filter.includeHoldings && matchesTickerSet(filter.holdingSymbols)) return true
  if (filter.includeWatchlist && matchesTickerSet(filter.watchlistSymbols)) return true
  return false
}

export function filterStories(
  stories: NewsStory[],
  saved: NewsStory[],
  scope: string,
  query: string,
  translations?: Record<string, NewsTranslationEntry>,
  feedFilter?: NewsFeedFilter,
): NewsStory[] {
  const base =
    scope === "__saved__"
      ? saved
      : feedFilter
        ? stories.filter((s) => storyMatchesFeedFilter(s, feedFilter))
        : stories
  const q = query.trim().toLowerCase()
  return base.filter((s) => {
    if (scope !== "__all__" && scope !== "__saved__") {
      if (!s.symbols.includes(scope)) return false
    }
    if (!q) return true
    const translated = translations?.[s.id]
    const hay =
      `${s.title} ${s.summary} ${translated?.title ?? ""} ${translated?.summary ?? ""} ${s.publisher} ${s.symbols.join(" ")}`.toLowerCase()
    return q.split(/\s+/).every((word) => hay.includes(word))
  })
}

export const NEWS_PAGE_SIZE = 15

export type PageToken = number | "ellipsis"

export function buildPageList(current: number, total: number): PageToken[] {
  if (total <= 1) return total === 1 ? [1] : []
  if (total <= 7) {
    return Array.from({ length: total }, (_, i) => i + 1)
  }
  const c = Math.max(1, Math.min(current, total))
  const out: PageToken[] = [1]
  const left = Math.max(2, c - 1)
  const right = Math.min(total - 1, c + 1)
  if (left > 2) out.push("ellipsis")
  for (let p = left; p <= right; p += 1) out.push(p)
  if (right < total - 1) out.push("ellipsis")
  out.push(total)
  return out
}
