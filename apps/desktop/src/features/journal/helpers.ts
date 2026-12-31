import type { Method } from "../methods/methods"
import { isPseudoNewsSymbol, type NewsStory } from "../news/types"
import { freshEntry } from "./drafts"
import { todayIso } from "./format"
import type { EntityLink, JournalBundle, JournalEntry, JournalQuote } from "./types"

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

/** Builds a draft journal entry pre-populated with a quoted news story and latest ticker context. */
export function entryFromNewsStory(
  story: NewsStory,
  bundle: JournalBundle,
  quotes: Record<string, JournalQuote>,
  formatSourcePrefix: (publisher: string, link: string) => string,
): JournalEntry {
  const primarySym = story.symbols.find((s) => !isPseudoNewsSymbol(s)) ?? ""
  const dateStr = story.publishedAt ? story.publishedAt.slice(0, 10) : todayIso()
  const prev = primarySym
    ? bundle.entries
        .filter((e) => e.symbol === primarySym)
        .sort((a, b) => b.sessionDate.localeCompare(a.sessionDate))[0]
    : undefined
  const ticker = primarySym ? bundle.tickers.find((t) => t.symbol === primarySym) : undefined
  const live = primarySym ? quotes[primarySym] : undefined
  const draft = freshEntry(primarySym, todayIso(), prev, ticker)
  if (live) {
    draft.anchorPrice = live.close
    draft.anchorChangePct = live.changePct
  }
  draft.summary = story.title.slice(0, 240)
  draft.analysis = [story.title, story.summary, formatSourcePrefix(story.publisher, story.link)]
    .filter(Boolean)
    .join("\n\n")
  draft.catalysts = [
    {
      title: story.title.slice(0, 96),
      date: /^\d{4}-\d{2}-\d{2}$/.test(dateStr) ? dateStr : todayIso(),
      publishedDate: /^\d{4}-\d{2}-\d{2}$/.test(dateStr) ? dateStr : "",
      kind: "past" as const,
      note: story.publisher,
      sourceUrl: /^https:\/\//i.test(story.link) ? story.link : "",
    },
    ...draft.catalysts,
  ].slice(0, 12)
  return draft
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
