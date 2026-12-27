import { getNewsStatus, fetchNewsBatch, saveNewsItem, saveNewsFeeds, setFinnhubKey } from "../../lib/ipc/news"
import { useCallback, useEffect, useRef, useState } from "react"
import { parseSymbolsInput, type CustomFeed, type NewsBatch, type NewsStatus, type NewsStory } from "./types"

export function useNews(epoch: number, defaultSymbols: string[]) {
  const [status, setStatus] = useState<NewsStatus>({
    finnhubConfigured: false,
    finnhubSource: "",
    finnhubHint: "",
    feeds: [],
    saved: [],
  })
  const [batch, setBatch] = useState<NewsBatch | null>(null)
  const [symbolsInput, setSymbolsInput] = useState("")
  const [includeMarket, setIncludeMarket] = useState(true)
  const [days, setDays] = useState(3)
  const [scope, setScope] = useState("__all__")
  const [query, setQuery] = useState("")
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState("")
  const [quoted, setQuoted] = useState<NewsStory[]>([])
  const [configOpen, setConfigOpen] = useState(false)
  const seededSymbols = useRef(false)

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

  // Seed default symbols once from Journal tracked tickers when user hasn't typed custom symbols yet.
  useEffect(() => {
    if (seededSymbols.current || symbolsInput.trim()) return
    if (defaultSymbols.length > 0) {
      seededSymbols.current = true
      setSymbolsInput(defaultSymbols.slice(0, 8).join(", "))
    }
  }, [defaultSymbols, symbolsInput])

  const refreshFeed = useCallback(
    async (overrideSymbols?: string) => {
      const syms = parseSymbolsInput(overrideSymbols ?? symbolsInput)
      setLoading(true)
      setError("")
      try {
        const res = await fetchNewsBatch({
          symbols: syms,
          includeMarket,
          days,
          epoch,
        })
        setBatch(res)
      } catch (e) {
        setError(String(e))
      } finally {
        setLoading(false)
      }
    },
    [symbolsInput, includeMarket, days, epoch],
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

  async function updateFeeds(feeds: CustomFeed[]) {
    const saved = await saveNewsFeeds(feeds)
    setStatus((old) => ({ ...old, feeds: saved }))
    return saved
  }

  async function updateFinnhubKey(key: string | null) {
    await setFinnhubKey(key)
    await refreshStatus()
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
    symbolsInput,
    setSymbolsInput,
    includeMarket,
    setIncludeMarket,
    days,
    setDays,
    scope,
    setScope,
    query,
    setQuery,
    loading,
    error,
    quoted,
    quoteStory,
    clearQuoted,
    configOpen,
    setConfigOpen,
    refreshStatus,
    refreshFeed,
    toggleSave,
    updateFeeds,
    updateFinnhubKey,
  }
}

export type NewsStore = ReturnType<typeof useNews>
