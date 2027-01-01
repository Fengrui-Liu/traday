import type { Method } from "../methods/methods"
import { isPseudoNewsSymbol, type NewsStory } from "../news/types"
import type { EntityLink, JournalBundle, JournalEntry } from "./types"

/** Splits tracked journal tickers into sorted holdings vs watchlist groups (excluding abandoned). */
export function groupJournalTickers(bundle: JournalBundle): { holdings: string[]; watchlist: string[] } {
  const latestBySym = new Map<string, JournalEntry>()
  for (const e of bundle.entries) {
    const prev = latestBySym.get(e.symbol)
    if (
      !prev ||
      e.sessionDate > prev.sessionDate ||
      (e.sessionDate === prev.sessionDate && e.revision > prev.revision)
    ) {
      latestBySym.set(e.symbol, e)
    }
  }
  const tickerBySym = new Map(bundle.tickers.map((tk) => [tk.symbol, tk]))
  const holdingBySym = new Map((bundle.holdings ?? []).map((h) => [h.symbol, h]))
  const allSyms = new Set<string>()
  for (const tk of bundle.tickers) allSyms.add(tk.symbol)
  for (const e of bundle.entries) allSyms.add(e.symbol)
  for (const h of bundle.holdings ?? []) allSyms.add(h.symbol)

  const holdings: string[] = []
  const watchlist: string[] = []
  for (const sym of allSyms) {
    const stance = latestBySym.get(sym)?.stance ?? "watching"
    if (stance === "abandoned" && !holdingBySym.has(sym)) continue
    const syncedHolding = holdingBySym.get(sym)
    const weight = syncedHolding?.weightPct ?? tickerBySym.get(sym)?.weightPct ?? null
    if (syncedHolding || stance === "holding" || (weight !== null && weight > 0)) {
      holdings.push(sym)
    } else {
      watchlist.push(sym)
    }
  }
  holdings.sort()
  watchlist.sort()
  return { holdings, watchlist }
}

const SAFE_TICKER_RE = /^[A-Z0-9][A-Z0-9.-]{0,14}$/

export type NewsJournalPrefillFormat = {
  withSymbols: (symbols: string) => string
  noSymbols: () => string
}

/** Builds a concise assistant composer prefill prompt (never auto-sent) without splicing untrusted
 *  news titles or links into user instructions; structured `news.quoted` carries title, tickers, date, and URL. */
export function buildNewsJournalPrefill(story: NewsStory, format: NewsJournalPrefillFormat): string {
  const seen = new Set<string>()
  const symbols: string[] = []
  for (const raw of story.symbols) {
    const trimmed = raw.trim()
    if (!trimmed || isPseudoNewsSymbol(trimmed)) continue
    const sym = trimmed.toUpperCase()
    if (!SAFE_TICKER_RE.test(sym) || seen.has(sym)) continue
    seen.add(sym)
    symbols.push(sym)
  }
  if (symbols.length > 0) {
    return format.withSymbols(symbols.join(", "))
  }
  return format.noSymbols()
}

export type LinkedMethodLookup = {
  methodId: string
  methodRev: number
  /** Exact method snapshot matching `methodRev` (or latest when `methodRev <= 0`). Never substitutes a newer revision for an older pinned revision. */
  pinned: Method | null
  /** Current live method record (if it still exists) for navigating to the Methods page. */
  current: Method | null
  /** True when the pinned historical revision was queried (or cannot be resolved) and its content is unavailable. */
  unavailable: boolean
}

export function pinnedMethodKey(methodId: string, methodRev: number): string {
  return `${methodId}:${methodRev}`
}

export function resolveLinkedMethod(
  link: EntityLink,
  methodsById: Map<string, Method>,
  pinnedRevisions: Record<string, Method | null>,
): LinkedMethodLookup {
  const methodId = link.toKind === "method" ? link.toId : link.fromId
  const methodRev = link.toKind === "method" ? link.toRev : link.fromRev
  const current = methodsById.get(methodId) ?? null
  if (methodRev <= 0) {
    return { methodId, methodRev, pinned: current, current, unavailable: current === null }
  }
  if (current && current.revision === methodRev) {
    return { methodId, methodRev, pinned: current, current, unavailable: false }
  }
  const key = pinnedMethodKey(methodId, methodRev)
  if (Object.hasOwn(pinnedRevisions, key)) {
    const exact = pinnedRevisions[key] ?? null
    return { methodId, methodRev, pinned: exact, current, unavailable: exact === null }
  }
  return { methodId, methodRev, pinned: null, current, unavailable: false }
}
