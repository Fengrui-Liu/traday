import { getNewsStatus, fetchNewsBatch, translateNews, saveNewsItem } from "../../lib/ipc/news"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import type { AppLocale } from "../../lib/i18n"
import type { NewsTranslateMode } from "../settings/preferences"
import {
  NEWS_PAGE_SIZE,
  filterStories,
  storyMatchesFeedFilter,
  storyNeedsTranslation,
  type NewsBatch,
  type NewsFeedFilter,
  type NewsStatus,
  type NewsStory,
  type NewsTranslationEntry,
} from "./types"

export type NewsTranslationConfig = {
  active: boolean
  mode: NewsTranslateMode
  locale: AppLocale
  provider: string
  httpId?: string
}

export type NewsTickerGroups = {
  holdings: string[]
  watchlist: string[]
}

export function useNews(epoch: number, groups: NewsTickerGroups, translation: NewsTranslationConfig) {
  const [status, setStatus] = useState<NewsStatus>({
    finnhubConfigured: false,
    finnhubSource: "",
    finnhubHint: "",
    feeds: [],
    saved: [],
  })
  const [batch, setBatch] = useState<NewsBatch | null>(null)
  const [includeMarket, setIncludeMarket] = useState(true)
  const [includeHoldings, setIncludeHoldings] = useState(true)
  const [includeWatchlist, setIncludeWatchlist] = useState(true)
  const [scope, setScope] = useState("__all__")
  const [query, setQuery] = useState("")
  const [page, setPage] = useState(1)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState("")
  const [quoted, setQuoted] = useState<NewsStory[]>([])
  const [translations, setTranslations] = useState<Record<string, NewsTranslationEntry>>({})
  const [translating, setTranslating] = useState(false)
  const [translateWarning, setTranslateWarning] = useState("")
  const [allOriginal, setAllOriginal] = useState(false)
  const [showOriginalIds, setShowOriginalIds] = useState<Record<string, boolean>>({})
  const [translateTick, setTranslateTick] = useState(0)

  const sessionIdRef = useRef(0)
  const activeWorkersRef = useRef(0)
  const translationsRef = useRef<Record<string, NewsTranslationEntry>>({})
  const inFlightRef = useRef<Set<string>>(new Set())
  const failedRef = useRef<Set<string>>(new Set())
  const contextKeyRef = useRef("")
  const lastFetchedRef = useRef<{ includeMarket: boolean; symbols: Set<string> } | null>(null)

  const refreshStatus = useCallback(async () => {
    try {
      const next = await getNewsStatus()
      setStatus(next)
    } catch {
      // keep existing status
    }
  }, [])

  useEffect(() => {
    void refreshStatus()
  }, [refreshStatus])

  const holdingSymbols = useMemo(() => {
    const out: string[] = []
    const seen = new Set<string>()
    for (const raw of groups.holdings) {
      const sym = raw.trim().toUpperCase()
      if (sym && !seen.has(sym)) {
        seen.add(sym)
        out.push(sym)
      }
    }
    return out
  }, [groups.holdings])

  const watchlistSymbols = useMemo(() => {
    const holdingSet = new Set(holdingSymbols)
    const out: string[] = []
    const seen = new Set<string>()
    for (const raw of groups.watchlist) {
      const sym = raw.trim().toUpperCase()
      if (sym && !holdingSet.has(sym) && !seen.has(sym)) {
        seen.add(sym)
        out.push(sym)
      }
    }
    return out
  }, [groups.watchlist, holdingSymbols])

  const feedFilter = useMemo<NewsFeedFilter>(
    () => ({
      includeMarket,
      includeHoldings,
      includeWatchlist,
      holdingSymbols,
      watchlistSymbols,
    }),
    [includeMarket, includeHoldings, includeWatchlist, holdingSymbols, watchlistSymbols],
  )

  const filteredStories = useMemo(
    () => (batch?.stories ?? []).filter((s) => storyMatchesFeedFilter(s, feedFilter)),
    [batch, feedFilter],
  )

  const activeTranslations = translation.mode === "off" ? undefined : translations
  const visibleStories = useMemo(
    () => filterStories(filteredStories, status.saved, scope, query, activeTranslations),
    [filteredStories, status.saved, scope, query, activeTranslations],
  )
  const totalPages = Math.max(1, Math.ceil(visibleStories.length / NEWS_PAGE_SIZE))
  const currentPage = Math.max(1, Math.min(page, totalPages))
  const pagedStories = useMemo(() => {
    const start = (currentPage - 1) * NEWS_PAGE_SIZE
    return visibleStories.slice(start, start + NEWS_PAGE_SIZE)
  }, [visibleStories, currentPage])

  // Reset pagination to page 1 when filters, search, or batch change.
  useEffect(() => {
    setPage(1)
  }, [scope, query, includeMarket, includeHoldings, includeWatchlist, batch?.fetchedAt])

  // Reset scope back to "__all__" if the selected tag was filtered out.
  useEffect(() => {
    if (scope === "__all__" || scope === "__saved__") return
    if (filteredStories.length > 0 && !filteredStories.some((s) => s.symbols.includes(scope))) {
      setScope("__all__")
    }
  }, [filteredStories, scope])

  // Reset translation state ONLY when target language, engine, or active provider changes.
  const contextKey = `${translation.locale}|${translation.mode}|${translation.mode === "ai" ? `${translation.provider}|${translation.httpId ?? ""}` : ""}`
  useEffect(() => {
    if (contextKeyRef.current === contextKey) return
    contextKeyRef.current = contextKey
    sessionIdRef.current += 1
    activeWorkersRef.current = 0
    translationsRef.current = {}
    inFlightRef.current.clear()
    failedRef.current.clear()
    setTranslations({})
    setAllOriginal(false)
    setShowOriginalIds({})
    setTranslateWarning("")
    setTranslating(false)
  }, [contextKey])

  // Hydrate cached translations from SQLite immediately, then translate ONLY the active page's foreign stories.
  // Stories excluded by feedFilter or sitting on unvisited pages are never translated until viewed.
  useEffect(() => {
    if (!translation.active || translation.mode === "off") return
    const mode = translation.mode
    const locale = translation.locale
    const candidates = pagedStories
      .filter((s) => storyNeedsTranslation(s, locale))
      .filter(
        (s) =>
          !translationsRef.current[s.id] && !inFlightRef.current.has(s.id) && !failedRef.current.has(s.id),
      )

    if (candidates.length === 0) return

    const sessionId = sessionIdRef.current
    const isCurrent = () => sessionIdRef.current === sessionId
    for (const s of candidates) inFlightRef.current.add(s.id)
    activeWorkersRef.current += 1
    setTranslating(true)

    void (async () => {
      try {
        // 1. Instant SQLite cache hydration (<5ms).
        const cachedRes = await translateNews({
          locale,
          engine: mode,
          cachedOnly: true,
          stories: candidates.map((s) => ({ id: s.id, title: s.title, summary: s.summary })),
        })
        if (!isCurrent()) return
        const hitIds = new Set<string>()
        if (cachedRes.translations.length > 0) {
          const nextMap = { ...translationsRef.current }
          for (const item of cachedRes.translations) {
            nextMap[item.id] = item
            hitIds.add(item.id)
          }
          translationsRef.current = nextMap
          setTranslations(nextMap)
        }

        const misses = candidates.filter((s) => !hitIds.has(s.id))
        if (misses.length === 0) {
          setTranslateWarning("")
          return
        }

        setTranslateWarning("")
        const chunkSize = mode === "macos" ? 40 : 12
        for (let i = 0; i < misses.length; i += chunkSize) {
          if (!isCurrent()) return
          const chunk = misses.slice(i, i + chunkSize)
          const res = await translateNews({
            locale,
            engine: mode,
            provider: mode === "ai" ? translation.provider || undefined : undefined,
            httpId: mode === "ai" && translation.provider === "http" ? translation.httpId : undefined,
            stories: chunk.map((s) => ({ id: s.id, title: s.title, summary: s.summary })),
          })
          if (!isCurrent()) return
          const returnedIds = new Set<string>()
          if (res.translations.length > 0) {
            const nextMap = { ...translationsRef.current }
            for (const item of res.translations) {
              nextMap[item.id] = item
              returnedIds.add(item.id)
            }
            translationsRef.current = nextMap
            setTranslations(nextMap)
          }
          for (const s of chunk) {
            if (!returnedIds.has(s.id)) failedRef.current.add(s.id)
          }
          if (res.warning) {
            setTranslateWarning(res.warning)
            if (res.translations.length === 0) {
              for (const rest of misses.slice(i + chunkSize)) failedRef.current.add(rest.id)
              break
            }
          }
        }
      } catch (e) {
        if (isCurrent()) {
          for (const s of candidates) {
            if (!translationsRef.current[s.id]) failedRef.current.add(s.id)
          }
          setTranslateWarning(String(e))
        }
      } finally {
        for (const s of candidates) inFlightRef.current.delete(s.id)
        if (isCurrent()) {
          activeWorkersRef.current = Math.max(0, activeWorkersRef.current - 1)
          setTranslating(activeWorkersRef.current > 0)
        }
      }
    })()
  }, [
    translation.active,
    translation.mode,
    translation.locale,
    translation.provider,
    translation.httpId,
    pagedStories,
    translateTick,
  ])

  const translateNow = useCallback(() => {
    failedRef.current.clear()
    setTranslateWarning("")
    setAllOriginal(false)
    setTranslateTick((n) => n + 1)
  }, [])

  const showAllOriginal = useCallback((next: boolean) => {
    setAllOriginal(next)
    setShowOriginalIds({})
  }, [])

  const toggleAllOriginal = useCallback(() => {
    setAllOriginal((prev) => !prev)
    setShowOriginalIds({})
  }, [])

  const setStoryOriginal = useCallback((storyId: string, original: boolean) => {
    setShowOriginalIds((prev) => ({ ...prev, [storyId]: original }))
  }, [])

  const toggleOriginal = useCallback(
    (storyId: string) => {
      setShowOriginalIds((prev) => {
        const currentShowingOriginal = prev[storyId] ?? allOriginal
        return { ...prev, [storyId]: !currentShowingOriginal }
      })
    },
    [allOriginal],
  )

  const refreshFeed = useCallback(
    async (overrides?: {
      includeMarket?: boolean
      includeHoldings?: boolean
      includeWatchlist?: boolean
      force?: boolean
    }) => {
      const marketOn = overrides?.includeMarket ?? includeMarket
      const holdingsOn = overrides?.includeHoldings ?? includeHoldings
      const watchlistOn = overrides?.includeWatchlist ?? includeWatchlist

      const syms: string[] = []
      const seen = new Set<string>()
      const addAll = (list: string[]) => {
        for (const sym of list) {
          if (!seen.has(sym) && syms.length < 16) {
            seen.add(sym)
            syms.push(sym)
          }
        }
      }
      if (holdingsOn) addAll(holdingSymbols)
      if (watchlistOn) addAll(watchlistSymbols)

      if (!marketOn && syms.length === 0) {
        setBatch({
          stories: [],
          fetchedAt: new Date().toISOString(),
          sourcesUsed: [],
          warning: null,
        })
        lastFetchedRef.current = { includeMarket: false, symbols: new Set() }
        setError("")
        return
      }

      setLoading(true)
      setError("")
      failedRef.current.clear()
      try {
        const res = await fetchNewsBatch({
          symbols: syms,
          includeMarket: marketOn,
          epoch,
          force: overrides?.force ?? false,
        })
        lastFetchedRef.current = { includeMarket: marketOn, symbols: new Set(syms) }
        setBatch(res)
      } catch (e) {
        setError(String(e))
      } finally {
        setLoading(false)
      }
    },
    [includeMarket, includeHoldings, includeWatchlist, holdingSymbols, watchlistSymbols, epoch],
  )

  const toggleIncludeMarket = useCallback(
    (next: boolean, canFetch: boolean) => {
      setIncludeMarket(next)
      if (next && canFetch && batch && !lastFetchedRef.current?.includeMarket) {
        void refreshFeed({ includeMarket: true })
      }
    },
    [batch, refreshFeed],
  )

  const toggleIncludeHoldings = useCallback(
    (next: boolean, canFetch: boolean) => {
      setIncludeHoldings(next)
      if (
        next &&
        canFetch &&
        batch &&
        holdingSymbols.some((sym) => !lastFetchedRef.current?.symbols.has(sym))
      ) {
        void refreshFeed({ includeHoldings: true })
      }
    },
    [batch, holdingSymbols, refreshFeed],
  )

  const toggleIncludeWatchlist = useCallback(
    (next: boolean, canFetch: boolean) => {
      setIncludeWatchlist(next)
      if (
        next &&
        canFetch &&
        batch &&
        watchlistSymbols.some((sym) => !lastFetchedRef.current?.symbols.has(sym))
      ) {
        void refreshFeed({ includeWatchlist: true })
      }
    },
    [batch, watchlistSymbols, refreshFeed],
  )

  async function toggleSave(story: NewsStory) {
    const removing = story.saved
    const saved = await saveNewsItem(story, removing)
    setStatus((old) => ({
      ...old,
      saved: saved
        ? [saved, ...old.saved.filter((s) => s.id !== story.id)]
        : old.saved.filter((s) => s.id !== story.id),
    }))
    setBatch((old) =>
      old
        ? {
            ...old,
            stories: old.stories.map((s) => (s.id === story.id ? { ...s, saved: !removing } : s)),
          }
        : old,
    )
    return !removing
  }

  function quoteStory(story: NewsStory) {
    setQuoted((old) => (old.some((s) => s.id === story.id) ? old : [story, ...old].slice(0, 3)))
  }

  function clearQuoted() {
    setQuoted([])
  }

  return {
    status,
    batch,
    filteredStories,
    visibleStories,
    pagedStories,
    page: currentPage,
    totalPages,
    pageSize: NEWS_PAGE_SIZE,
    setPage,
    feedFilter,
    holdingSymbols,
    watchlistSymbols,
    includeMarket,
    setIncludeMarket,
    includeHoldings,
    setIncludeHoldings,
    includeWatchlist,
    setIncludeWatchlist,
    toggleIncludeMarket,
    toggleIncludeHoldings,
    toggleIncludeWatchlist,
    scope,
    setScope,
    query,
    setQuery,
    loading,
    error,
    quoted,
    quoteStory,
    clearQuoted,
    translations,
    translating,
    translateWarning,
    allOriginal,
    showOriginalIds,
    setStoryOriginal,
    toggleOriginal,
    showAllOriginal,
    toggleAllOriginal,
    translateNow,
    retryTranslate: translateNow,
    refreshStatus,
    refreshFeed,
    toggleSave,
  }
}

export type NewsStore = ReturnType<typeof useNews>
