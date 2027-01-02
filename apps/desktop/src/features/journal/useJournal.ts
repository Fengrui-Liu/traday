import {
  createEntityLink,
  deleteEntityLink,
  fetchJournalQuotes,
  journalDayHistory,
  journalEntryHistory,
  listJournal,
  saveJournalDay,
  saveJournalEntry,
} from "../../lib/ipc/journal"
import { listPortfolioPlans } from "../../lib/ipc"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import {
  buildMatrixModel,
  DEFAULT_MATRIX_FILTERS,
  loadLocalComparisonPrefs,
  saveLocalComparisonPrefs,
  type CreateEntityLinkInput,
  type JournalBundle,
  type JournalDay,
  type JournalEntry,
  type JournalFocus,
  type JournalQuote,
  type LocalComparisonPrefs,
  type MatrixFilters,
} from "./index"

export type JournalViewState =
  | { mode: "matrix" }
  | { mode: "detail"; symbol: string; sessionDate: string; entryId: string }
  | { mode: "day"; sessionDate: string }
  | { mode: "plans" }
  | { mode: "timeline"; symbol: string }

export type JournalEntryEditorState = {
  value: JournalEntry
  isNew: boolean
  after?: (entry: JournalEntry) => void
}

export type JournalDayEditorState = {
  value: JournalDay
  after?: (day: JournalDay) => void
}

const JOURNAL_LIVE_REFRESH_MS = 5 * 60 * 1000

export function useJournal(epoch: number, active = true) {
  const [bundle, setBundle] = useState<JournalBundle>({
    asOfDate: "",
    entries: [],
    days: [],
    tickers: [],
    holdings: [],
    historicalHoldings: {},
    everHeldSymbols: [],
    realizations: {},
    staleEntries: {},
    reviewDueIds: [],
    links: [],
  })
  const [quotes, setQuotes] = useState<Record<string, JournalQuote>>({})
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [view, setView] = useState<JournalViewState>({ mode: "matrix" })
  const [selectedCell, setSelectedCell] = useState<{ symbol: string; sessionDate: string } | null>(null)
  const [hideWeight, setHideWeight] = useState(false)
  const [comparisonPrefs, setComparisonPrefsState] = useState<LocalComparisonPrefs>(() =>
    loadLocalComparisonPrefs(),
  )
  const setComparisonPrefs = useCallback(
    (next: LocalComparisonPrefs | ((prev: LocalComparisonPrefs) => LocalComparisonPrefs)) => {
      setComparisonPrefsState((prev) => {
        const resolved = typeof next === "function" ? next(prev) : next
        saveLocalComparisonPrefs(resolved)
        return resolved
      })
    },
    [],
  )
  const [filters, setFilters] = useState<MatrixFilters>(DEFAULT_MATRIX_FILTERS)
  const [entryEditor, setEntryEditor] = useState<JournalEntryEditorState | null>(null)
  const [dayEditor, setDayEditor] = useState<JournalDayEditorState | null>(null)
  const [plansCount, setPlansCount] = useState(0)
  const quoteRun = useRef(0)
  const lastLiveFetch = useRef<{ key: string; at: number } | null>(null)
  const mounted = useRef(false)

  const refreshPlansCount = useCallback(async () => {
    try {
      const plans = await listPortfolioPlans()
      setPlansCount(plans.length)
    } catch {
      // Portfolio warehouse may be disabled; keep count at 0 silently.
    }
  }, [])

  const refresh = useCallback(
    async (silent = false) => {
      if (!silent) setLoading(true)
      try {
        const next = await listJournal()
        setBundle(next)
        setError("")
        void refreshPlansCount()
      } catch (e) {
        setError(String(e))
      } finally {
        if (!silent) setLoading(false)
      }
    },
    [refreshPlansCount],
  )

  useEffect(() => {
    void refresh()
  }, [refresh])

  useEffect(() => {
    if (!mounted.current) {
      mounted.current = true
      return
    }
    if (active) void refresh(true)
  }, [active, refresh])

  const symbolsKey = useMemo(() => {
    const syms = new Set<string>()
    for (const t of bundle.tickers) syms.add(t.symbol)
    for (const e of bundle.entries) syms.add(e.symbol)
    return Array.from(syms).sort().join(",")
  }, [bundle])

  useEffect(() => {
    if (!symbolsKey) return
    const symbols = symbolsKey.split(",").filter(Boolean)
    const liveKey = `${epoch}:${symbolsKey}`
    // Avoid competing with dashboard queries on app startup: hydrate local cached
    // bars immediately when Journal is inactive, and only sync over the network
    // when the user opens Journal (throttled to at most once every 5 minutes).
    const shouldFetchLive =
      active &&
      (!lastLiveFetch.current ||
        lastLiveFetch.current.key !== liveKey ||
        Date.now() - lastLiveFetch.current.at >= JOURNAL_LIVE_REFRESH_MS)
    const run = ++quoteRun.current
    if (shouldFetchLive) lastLiveFetch.current = { key: liveKey, at: Date.now() }
    void fetchJournalQuotes(symbols, epoch, !shouldFetchLive)
      .then((next) => {
        if (quoteRun.current !== run) return
        setQuotes(next)
        if (shouldFetchLive && Object.keys(next).length > 0) void refresh(true)
      })
      .catch(() => {
        if (shouldFetchLive && lastLiveFetch.current?.key === liveKey) lastLiveFetch.current = null
      })
  }, [symbolsKey, epoch, active, refresh])

  const refreshQuotesNow = useCallback(
    async (targetSymbols?: string[]) => {
      const symbols =
        targetSymbols && targetSymbols.length > 0 ? targetSymbols : symbolsKey.split(",").filter(Boolean)
      if (!symbols.length) return
      setBusy(true)
      try {
        const next = await fetchJournalQuotes(symbols, epoch, false)
        setQuotes((old) => ({ ...old, ...next }))
        lastLiveFetch.current = { key: `${epoch}:${symbolsKey}`, at: Date.now() }
        await refresh(true)
      } finally {
        setBusy(false)
      }
    },
    [epoch, symbolsKey, refresh],
  )

  const matrix = useMemo(() => buildMatrixModel(bundle, filters), [bundle, filters])

  const focus: JournalFocus = useMemo(() => {
    if (view.mode === "detail") {
      return {
        view: "detail",
        symbol: view.symbol,
        sessionDate: view.sessionDate,
        entryId: view.entryId,
      }
    }
    if (view.mode === "day") {
      return {
        view: "day",
        sessionDate: view.sessionDate,
      }
    }
    if (view.mode === "plans") {
      return { view: "plans" }
    }
    if (view.mode === "timeline") {
      return { view: "timeline", symbol: view.symbol }
    }
    if (selectedCell) {
      const cell = bundle.entries.find(
        (e) => e.symbol === selectedCell.symbol && e.sessionDate === selectedCell.sessionDate,
      )
      return {
        view: "matrix",
        symbol: selectedCell.symbol,
        sessionDate: selectedCell.sessionDate,
        entryId: cell?.id,
      }
    }
    return { view: "matrix" }
  }, [view, selectedCell, bundle.entries])

  async function persistEntry(item: JournalEntry, remove = false) {
    setBusy(true)
    try {
      const saved = await saveJournalEntry(item, remove)
      const next = await listJournal()
      setBundle(next)
      if (saved) {
        setSelectedCell({ symbol: saved.symbol, sessionDate: saved.sessionDate })
        if (view.mode === "detail" && view.entryId === item.id) {
          setView({
            mode: "detail",
            symbol: saved.symbol,
            sessionDate: saved.sessionDate,
            entryId: saved.id,
          })
        }
      } else if (remove && view.mode === "detail" && view.entryId === item.id) {
        setView({ mode: "matrix" })
      }
      return saved
    } finally {
      setBusy(false)
    }
  }

  async function persistDay(day: JournalDay) {
    setBusy(true)
    try {
      const saved = await saveJournalDay(day)
      setBundle((old) => ({
        ...old,
        days: [saved, ...old.days.filter((d) => d.sessionDate !== saved.sessionDate)].sort((a, b) =>
          b.sessionDate.localeCompare(a.sessionDate),
        ),
      }))
      return saved
    } finally {
      setBusy(false)
    }
  }

  async function linkEntity(input: CreateEntityLinkInput) {
    setBusy(true)
    try {
      const saved = await createEntityLink(input)
      setBundle((old) => ({
        ...old,
        links: [saved, ...old.links.filter((l) => l.id !== saved.id)],
      }))
      return saved
    } finally {
      setBusy(false)
    }
  }

  async function unlinkEntity(id: string) {
    setBusy(true)
    try {
      await deleteEntityLink(id)
      setBundle((old) => ({
        ...old,
        links: old.links.filter((l) => l.id !== id),
      }))
    } finally {
      setBusy(false)
    }
  }

  function openDetail(entry: JournalEntry) {
    setSelectedCell({ symbol: entry.symbol, sessionDate: entry.sessionDate })
    setView({
      mode: "detail",
      symbol: entry.symbol,
      sessionDate: entry.sessionDate,
      entryId: entry.id,
    })
  }

  function openDay(sessionDate: string) {
    setView({ mode: "day", sessionDate })
  }

  function openPlans() {
    setView({ mode: "plans" })
  }

  function openTimeline(symbol: string) {
    setView({ mode: "timeline", symbol })
  }

  function backToMatrix() {
    setView({ mode: "matrix" })
  }

  return {
    bundle,
    quotes,
    loading,
    error,
    busy,
    plansCount,
    refresh,
    refreshPlansCount,
    refreshQuotesNow,
    matrix,
    view,
    focus,
    selectedCell,
    setSelectedCell,
    hideWeight,
    setHideWeight,
    comparisonPrefs,
    setComparisonPrefs,
    filters,
    setFilters,
    entryEditor,
    setEntryEditor,
    dayEditor,
    setDayEditor,
    persistEntry,
    persistDay,
    linkEntity,
    unlinkEntity,
    journalEntryHistory,
    journalDayHistory,
    openDetail,
    openDay,
    openPlans,
    openTimeline,
    backToMatrix,
  }
}

export type JournalStore = ReturnType<typeof useJournal>
