import { useEffect, useMemo, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input } from "@openuidev/react-ui"
import {
  Bookmark,
  BookmarkCheck,
  ExternalLink,
  MessageSquarePlus,
  Newspaper,
  NotebookPen,
  Plus,
  RefreshCw,
  Search,
  Settings2,
  Trash2,
} from "lucide-react"
import { Modal } from "../../components/Modal"
import { filterStories, formatNewsTime, parseSymbolsInput, type CustomFeed, type NewsStory } from "./types"
import { openExternalUrl } from "../../lib/ipc"
import type { NewsStore } from "./useNews"

function NewsSourcesModal({
  news,
  close,
  notify,
}: {
  news: NewsStore
  close: () => void
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [keyDraft, setKeyDraft] = useState("")
  const [keyBusy, setKeyBusy] = useState(false)
  const [keyErr, setKeyErr] = useState("")

  const [feeds, setFeeds] = useState<CustomFeed[]>(news.status.feeds)
  const [newName, setNewName] = useState("")
  const [newUrl, setNewUrl] = useState("")
  const [feedBusy, setFeedBusy] = useState(false)
  const [feedErr, setFeedErr] = useState("")

  async function saveKey() {
    if (!keyDraft.trim()) return
    setKeyBusy(true)
    setKeyErr("")
    try {
      await news.updateFinnhubKey(keyDraft.trim())
      setKeyDraft("")
      notify(t("news.modal.finnhubSaved"))
    } catch (e) {
      setKeyErr(String(e))
    } finally {
      setKeyBusy(false)
    }
  }

  async function clearKey() {
    setKeyBusy(true)
    setKeyErr("")
    try {
      await news.updateFinnhubKey(null)
      notify(t("news.modal.finnhubCleared"))
    } catch (e) {
      setKeyErr(String(e))
    } finally {
      setKeyBusy(false)
    }
  }

  async function addFeed() {
    if (!newName.trim() || !newUrl.trim()) return
    setFeedBusy(true)
    setFeedErr("")
    try {
      const next = [
        ...feeds,
        { id: crypto.randomUUID(), name: newName.trim(), url: newUrl.trim(), enabled: true },
      ]
      const saved = await news.updateFeeds(next)
      setFeeds(saved)
      setNewName("")
      setNewUrl("")
      notify(t("news.modal.feedAdded"))
    } catch (e) {
      setFeedErr(String(e))
    } finally {
      setFeedBusy(false)
    }
  }

  async function persistFeeds(next: CustomFeed[]) {
    setFeedBusy(true)
    setFeedErr("")
    try {
      const saved = await news.updateFeeds(next)
      setFeeds(saved)
    } catch (e) {
      setFeedErr(String(e))
    } finally {
      setFeedBusy(false)
    }
  }

  return (
    <Modal title={t("news.modal.title")} close={close} large>
      <div className="nf-modal">
        <section className="nf-sec">
          <h3>{t("news.modal.builtinTitle")}</h3>
          <p className="secondary">{t("news.modal.builtinDesc")}</p>
        </section>

        <section className="nf-sec">
          <div className="nf-sec-head">
            <h3>{t("news.modal.finnhubTitle")}</h3>
            <span className={"jm-pill " + (news.status.finnhubConfigured ? "is-pine" : "is-neutral")}>
              {news.status.finnhubConfigured ? news.status.finnhubHint : t("ai.notConfigured")}
            </span>
          </div>
          <p className="secondary">{t("news.modal.finnhubDesc")}</p>
          {news.status.finnhubSource === "env" || news.status.finnhubSource === "file" ? (
            <p className="secondary">{t("news.modal.finnhubAutoLoaded")}</p>
          ) : (
            <div className="nf-key-row">
              <Input
                type="password"
                placeholder={t("news.modal.finnhubPlaceholder")}
                value={keyDraft}
                onChange={(e) => setKeyDraft(e.target.value)}
              />
              <Button size="small" disabled={keyBusy || !keyDraft.trim()} onClick={() => void saveKey()}>
                {keyBusy ? t("news.modal.verifying") : t("news.modal.verifyAndUse")}
              </Button>
              {news.status.finnhubSource === "session" && (
                <Button size="small" variant="tertiary" disabled={keyBusy} onClick={() => void clearKey()}>
                  {t("common.remove")}
                </Button>
              )}
            </div>
          )}
          {keyErr && <p className="danger">{keyErr}</p>}
        </section>

        <section className="nf-sec">
          <h3>{t("news.modal.customRssTitle")}</h3>
          <p className="secondary">{t("news.modal.customRssDesc")}</p>
          <div className="nf-add-row">
            <Input
              placeholder={t("news.modal.feedNamePlaceholder")}
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
            />
            <Input
              placeholder="https://example.com/rss.xml"
              value={newUrl}
              onChange={(e) => setNewUrl(e.target.value)}
            />
            <Button
              size="small"
              iconLeft={<Plus size={13} />}
              disabled={feedBusy || !newName.trim() || !newUrl.trim()}
              onClick={() => void addFeed()}
            >
              {t("common.add")}
            </Button>
          </div>
          {feedErr && <p className="danger">{feedErr}</p>}

          {feeds.length > 0 && (
            <div className="nf-feed-list">
              {feeds.map((f) => (
                <div key={f.id} className="nf-feed-item">
                  <label className="nf-feed-toggle">
                    <input
                      type="checkbox"
                      checked={f.enabled}
                      onChange={() =>
                        void persistFeeds(
                          feeds.map((x) => (x.id === f.id ? { ...x, enabled: !x.enabled } : x)),
                        )
                      }
                    />
                    <b>{f.name}</b>
                  </label>
                  <span className="nf-feed-url">{f.url}</span>
                  <button
                    type="button"
                    className="jf-del-icon"
                    aria-label={t("news.modal.deleteFeedAria", { name: f.name })}
                    onClick={() => void persistFeeds(feeds.filter((x) => x.id !== f.id))}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </section>

        <div className="actions">
          <Button size="small" onClick={close}>
            {t("common.done")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function NewsPage({
  news,
  journalSymbols,
  publicAccess,
  openSettings,
  askWithStory,
  addToJournal,
  notify,
}: {
  news: NewsStore
  journalSymbols: string[]
  publicAccess: boolean
  openSettings: () => void
  askWithStory: (story: NewsStory) => void
  addToJournal: (story: NewsStory) => void
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const autoFetched = useRef(false)
  useEffect(() => {
    if (autoFetched.current || !publicAccess || news.batch || news.loading) return
    autoFetched.current = true
    const initSyms = news.symbolsInput.trim() || journalSymbols.slice(0, 8).join(", ")
    void news.refreshFeed(initSyms)
  }, [publicAccess, news, journalSymbols])

  const stories = news.batch?.stories ?? []
  const saved = news.status.saved
  const visible = useMemo(
    () => filterStories(stories, saved, news.scope, news.query),
    [stories, saved, news.scope, news.query],
  )

  const tagTabs = useMemo(() => {
    const counts = new Map<string, number>()
    for (const s of stories) {
      for (const sym of s.symbols) {
        counts.set(sym, (counts.get(sym) ?? 0) + 1)
      }
    }
    return Array.from(counts.entries()).sort((a, b) => {
      if (a[0] === "宏观") return -1
      if (b[0] === "宏观") return 1
      return b[1] - a[1]
    })
  }, [stories])

  async function handleBookmark(story: NewsStory) {
    try {
      const nowSaved = await news.toggleSave(story)
      notify(nowSaved ? t("news.savedToast") : t("news.unsavedToast"))
    } catch (e) {
      notify(String(e))
    }
  }

  function handleOpenLink(link: string) {
    void openExternalUrl(link).catch((e) => notify(String(e)))
  }

  function displayTag(tag: string) {
    return tag === "宏观" ? t("news.macroTag") : tag
  }

  return (
    <div className="nf-root">
      {/* Header */}
      <header className="nf-header">
        <div className="nf-title-group">
          <h1>{t("news.title")}</h1>
          <span className="secondary">
            {news.batch
              ? t("news.headerUpdated", {
                  sources: news.batch.sourcesUsed.join(" + ") || t("news.publicFeed"),
                  time: formatNewsTime(news.batch.fetchedAt),
                  count: stories.length,
                })
              : news.status.finnhubConfigured
                ? t("news.finnhubReady")
                : t("news.defaultSub")}
          </span>
        </div>

        <div className="nf-header-actions">
          <Button
            size="small"
            variant="secondary"
            iconLeft={<Settings2 size={14} />}
            onClick={() => news.setConfigOpen(true)}
          >
            {t("news.sourcesBtn")}
            {news.status.finnhubConfigured ? " · Finnhub" : ""}
          </Button>
          <Button
            size="small"
            className="jm-primary-btn"
            disabled={news.loading || !publicAccess}
            iconLeft={<RefreshCw size={13} className={news.loading ? "nf-spin" : ""} />}
            onClick={() => void news.refreshFeed()}
          >
            {news.loading ? t("news.refreshing") : t("news.refreshBtn")}
          </Button>
        </div>
      </header>

      {/* Query & Scope Bar */}
      <div className="nf-toolbar">
        <label className="nf-symbols-box" title={t("news.symbolsTitle")}>
          <span className="nf-field-k">{t("news.symbolsLabel")}</span>
          <input
            type="text"
            value={news.symbolsInput}
            onChange={(e) => news.setSymbolsInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void news.refreshFeed()
            }}
            placeholder="NVDA, MU, LITE, TSM…"
          />
          {journalSymbols.length > 0 && (
            <button
              type="button"
              className="nf-sync-btn"
              title={t("news.syncJournalTitle")}
              onClick={() => {
                const next = journalSymbols.slice(0, 10).join(", ")
                news.setSymbolsInput(next)
                void news.refreshFeed(next)
              }}
            >
              {t("news.syncJournal")}
            </button>
          )}
        </label>

        <label className="nf-check">
          <input
            type="checkbox"
            checked={news.includeMarket}
            onChange={(e) => news.setIncludeMarket(e.target.checked)}
          />
          <span>{t("news.macroMarket")}</span>
        </label>

        <select
          className="jm-select"
          aria-label={t("news.rangeAria")}
          value={news.days}
          onChange={(e) => news.setDays(Number(e.target.value))}
        >
          <option value={1}>{t("news.range1d")}</option>
          <option value={3}>{t("news.range3d")}</option>
          <option value={5}>{t("news.range5d")}</option>
        </select>

        <label className="jm-search nf-filter-search">
          <Search size={13} />
          <input
            type="search"
            value={news.query}
            onChange={(e) => news.setQuery(e.target.value)}
            placeholder={t("news.filterPlaceholder")}
          />
        </label>
      </div>

      {/* Category Pills */}
      <div className="nf-pills" role="tablist" aria-label={t("news.scopeAria")}>
        <button
          type="button"
          className={"nf-pill-tab" + (news.scope === "__all__" ? " is-active" : "")}
          onClick={() => news.setScope("__all__")}
        >
          {t("common.all")} <span>{stories.length}</span>
        </button>
        <button
          type="button"
          className={"nf-pill-tab" + (news.scope === "__saved__" ? " is-active" : "")}
          onClick={() => news.setScope("__saved__")}
        >
          {t("news.scopeSaved")} <span>{saved.length}</span>
        </button>
        {tagTabs.map(([tag, count]) => (
          <button
            key={tag}
            type="button"
            className={"nf-pill-tab" + (news.scope === tag ? " is-active" : "")}
            onClick={() => news.setScope(tag)}
          >
            {displayTag(tag)} <span>{count}</span>
          </button>
        ))}
      </div>

      {!publicAccess && (
        <div className="nf-banner">
          <span>{t("news.publicOffBanner")}</span>
          <Button size="small" variant="secondary" onClick={openSettings}>
            {t("news.openSettings")}
          </Button>
        </div>
      )}

      {news.batch?.warning && (
        <div className="nf-banner is-warn">
          <span>{t("news.partialWarn", { warning: news.batch.warning })}</span>
        </div>
      )}

      {news.error && (
        <div className="jm-inline-error" role="alert">
          <span>{news.error}</span>
          <Button size="small" variant="tertiary" onClick={() => void news.refreshFeed()}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {/* Story List */}
      <div className="nf-scroll">
        {news.loading && visible.length === 0 ? (
          <div className="jm-empty-card">
            <Newspaper size={22} className="accent-ico" />
            <p className="secondary">
              {t("news.fetching", {
                symbols: parseSymbolsInput(news.symbolsInput).join(", ") || t("news.macroMarket"),
              })}
            </p>
          </div>
        ) : visible.length === 0 ? (
          <div className="jm-empty-card">
            <div className="jm-empty-icon">
              <Newspaper size={20} />
            </div>
            <h2>{news.scope === "__saved__" ? t("news.emptySavedTitle") : t("news.emptyTitle")}</h2>
            <p>{news.scope === "__saved__" ? t("news.emptySavedDesc") : t("news.emptyDesc")}</p>
            {publicAccess && news.scope !== "__saved__" && (
              <div className="jm-empty-actions">
                <Button className="jm-primary-btn" onClick={() => void news.refreshFeed()}>
                  {t("news.fetchNow")}
                </Button>
              </div>
            )}
          </div>
        ) : (
          <div className="nf-list">
            {visible.map((story) => {
              const isQuoted = news.quoted.some((q) => q.id === story.id)
              return (
                <article key={story.id} className={"nf-card" + (isQuoted ? " is-quoted" : "")}>
                  <div className="nf-card-meta">
                    <div className="nf-card-tags">
                      {story.symbols.map((sym) => (
                        <button
                          key={sym}
                          type="button"
                          className={"jm-pill " + (sym === "宏观" ? "is-bronze" : "is-pine")}
                          onClick={() => news.setScope(sym)}
                        >
                          {displayTag(sym)}
                        </button>
                      ))}
                      <span className="nf-publisher">{story.publisher}</span>
                      <span className="nf-provider">· {story.provider}</span>
                    </div>
                    <time className="nf-time">{formatNewsTime(story.publishedAt)}</time>
                  </div>

                  <h2 className="nf-card-title">
                    <button type="button" onClick={() => handleOpenLink(story.link)}>
                      {story.title}
                    </button>
                  </h2>

                  {story.summary && <p className="nf-card-summary">{story.summary}</p>}

                  <div className="nf-card-actions">
                    <button
                      type="button"
                      className={"nf-act-btn" + (isQuoted ? " is-active" : "")}
                      onClick={() => askWithStory(story)}
                    >
                      <MessageSquarePlus size={13} />
                      <span>{isQuoted ? t("news.quotedBtn") : t("news.quoteBtn")}</span>
                    </button>

                    <button type="button" className="nf-act-btn" onClick={() => addToJournal(story)}>
                      <NotebookPen size={13} />
                      <span>{t("news.addToJournal")}</span>
                    </button>

                    <button
                      type="button"
                      className={"nf-act-btn" + (story.saved ? " is-saved" : "")}
                      onClick={() => void handleBookmark(story)}
                    >
                      {story.saved ? <BookmarkCheck size={13} /> : <Bookmark size={13} />}
                      <span>{story.saved ? t("news.savedBtn") : t("news.saveBtn")}</span>
                    </button>

                    <button
                      type="button"
                      className="nf-act-btn nf-act-right"
                      onClick={() => handleOpenLink(story.link)}
                    >
                      <span>{t("news.sourceLink")}</span>
                      <ExternalLink size={12} />
                    </button>
                  </div>
                </article>
              )
            })}
          </div>
        )}
      </div>

      {news.configOpen && (
        <NewsSourcesModal news={news} close={() => news.setConfigOpen(false)} notify={notify} />
      )}
    </div>
  )
}
