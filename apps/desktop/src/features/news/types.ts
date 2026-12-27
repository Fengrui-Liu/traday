import { tr } from "../../lib/i18n"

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

export function filterStories(
  stories: NewsStory[],
  saved: NewsStory[],
  scope: string,
  query: string,
): NewsStory[] {
  const base = scope === "__saved__" ? saved : stories
  const q = query.trim().toLowerCase()
  return base.filter((s) => {
    if (scope !== "__all__" && scope !== "__saved__") {
      if (!s.symbols.includes(scope)) return false
    }
    if (!q) return true
    const hay = `${s.title} ${s.summary} ${s.publisher} ${s.symbols.join(" ")}`.toLowerCase()
    return q.split(/\s+/).every((word) => hay.includes(word))
  })
}
