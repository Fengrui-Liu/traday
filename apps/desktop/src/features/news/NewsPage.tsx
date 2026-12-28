import { useEffect, useMemo, useRef } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  Bookmark,
  BookmarkCheck,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Loader2,
  MessageSquarePlus,
  Newspaper,
  NotebookPen,
  RefreshCw,
  Search,
} from "lucide-react"
import { Checkbox } from "../../components/Controls"
import {
  buildPageList,
  formatNewsClock,
  formatNewsSource,
  formatNewsTime,
  storyNeedsTranslation,
  type NewsStory,
} from "./types"
import { openExternalUrl } from "../../lib/ipc"
import type { NewsTranslateMode } from "../settings/preferences"
import type { NewsStore } from "./useNews"

export function NewsPage({
  news,
  publicAccess,
  translateMode,
  onChangeTranslateMode,
  openSettings,
  askWithStory,
  addToJournal,
  notify,
}: {
  news: NewsStore
  publicAccess: boolean
  translateMode: NewsTranslateMode
  onChangeTranslateMode: (mode: NewsTranslateMode) => void
  openSettings: () => void
  askWithStory: (story: NewsStory) => void
  addToJournal: (story: NewsStory) => void
  notify: (msg: string) => void
}) {
  const { t, i18n } = useTranslation()
  const resolvedLocale = i18n.language === "en" ? "en" : "zh-CN"
  const autoFetched = useRef(false)
  const scrollRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (autoFetched.current || !publicAccess || news.batch || news.loading) return
    autoFetched.current = true
    void news.refreshFeed()
  }, [publicAccess, news])

  const stories = news.filteredStories
  const saved = news.status.saved
  const visible = news.visibleStories
  const paged = news.pagedStories
  const foreignOnPage = useMemo(
    () => paged.filter((s) => storyNeedsTranslation(s, resolvedLocale)),
    [paged, resolvedLocale],
  )
  const untranslatedVisibleCount = useMemo(
    () => foreignOnPage.filter((s) => !news.translations[s.id]).length,
    [foreignOnPage, news.translations],
  )
  const pageTokens = useMemo(() => buildPageList(news.page, news.totalPages), [news.page, news.totalPages])

  function goToPage(next: number) {
    const clamped = Math.max(1, Math.min(next, news.totalPages))
    if (clamped === news.page) return
    news.setPage(clamped)
    scrollRef.current?.scrollTo({ top: 0, behavior: "smooth" })
  }

  const tagTabs = useMemo(() => {
    const allowedHoldings = new Set(news.includeHoldings ? news.holdingSymbols : [])
    const allowedWatchlist = new Set(news.includeWatchlist ? news.watchlistSymbols : [])
    const counts = new Map<string, number>()
    for (const s of stories) {
      for (const sym of s.symbols) {
        if (sym === "宏观") {
          if (!news.includeMarket) continue
        } else if (!allowedHoldings.has(sym) && !allowedWatchlist.has(sym)) {
          continue
        }
        counts.set(sym, (counts.get(sym) ?? 0) + 1)
      }
    }
    return Array.from(counts.entries()).sort((a, b) => {
      if (a[0] === "宏观") return -1
      if (b[0] === "宏观") return 1
      return b[1] - a[1]
    })
  }, [
    stories,
    news.includeMarket,
    news.includeHoldings,
    news.includeWatchlist,
    news.holdingSymbols,
    news.watchlistSymbols,
  ])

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
    <div className="wp-page nf-root">
      {/* Row 1: Title + Translation & Refresh Controls */}
      <header className="wp-header">
        <div className="wp-title-group">
          <h1>{t("news.title")}</h1>
          <span className="wp-subtitle">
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

        <div className="wp-actions">
          <div className="wp-seg" role="group" aria-label={t("settings.newsTranslateLabel")}>
            <button
              type="button"
              className={"wp-seg-btn" + (translateMode !== "off" && !news.allOriginal ? " is-active" : "")}
              title={
                translateMode === "off"
                  ? t("settings.newsTranslateAiOption")
                  : untranslatedVisibleCount > 0
                    ? t("news.translateBtn")
                    : t("settings.newsTranslateLabel")
              }
              onClick={() => {
                if (translateMode === "off") {
                  onChangeTranslateMode("ai")
                  news.showAllOriginal(false)
                } else if (news.allOriginal) {
                  news.showAllOriginal(false)
                  if (untranslatedVisibleCount > 0) news.translateNow()
                } else if (untranslatedVisibleCount > 0 && !news.translating) {
                  news.translateNow()
                }
              }}
            >
              {news.translating && <Loader2 size={11} className="nf-spin" aria-hidden="true" />}
              <span>
                {translateMode === "macos"
                  ? t("news.translateEngineMacosShort")
                  : t("settings.newsTranslateAiShort")}
              </span>
            </button>
            <button
              type="button"
              className={"wp-seg-btn" + (translateMode === "off" || news.allOriginal ? " is-surface" : "")}
              onClick={() => news.showAllOriginal(true)}
            >
              {t("news.origLabel")}
            </button>
          </div>
          <Button
            size="small"
            disabled={news.loading || !publicAccess}
            iconLeft={<RefreshCw size={13} className={news.loading ? "nf-spin" : ""} />}
            onClick={() => void news.refreshFeed({ force: true })}
          >
            {news.loading ? t("news.refreshing") : t("news.refreshBtn")}
          </Button>
        </div>
      </header>

      {/* Row 2: Unified Compact Scope + Dimension Filter + Search Strip */}
      <div className="wp-bar">
        <div className="wp-bar-left" role="tablist" aria-label={t("news.scopeAria")}>
          <button
            type="button"
            className={"wp-tab" + (news.scope === "__all__" ? " is-active" : "")}
            onClick={() => news.setScope("__all__")}
          >
            {t("common.all")} <span>{stories.length}</span>
          </button>
          <button
            type="button"
            className={"wp-tab" + (news.scope === "__saved__" ? " is-active" : "")}
            onClick={() => news.setScope("__saved__")}
          >
            {t("news.scopeSaved")} <span>{saved.length}</span>
          </button>
          {tagTabs.map(([tag, count]) => (
            <button
              key={tag}
              type="button"
              className={"wp-tab" + (news.scope === tag ? " is-active" : "")}
              onClick={() => news.setScope(tag)}
            >
              {displayTag(tag)} <span>{count}</span>
            </button>
          ))}

          <span className="wp-bar-sep" aria-hidden="true" />

          <Checkbox
            className="nf-check-item"
            checked={news.includeMarket}
            onChange={(e) => news.toggleIncludeMarket(e.target.checked, publicAccess)}
          >
            <span>{t("news.macroMarket")}</span>
          </Checkbox>

          <Checkbox
            className="nf-check-item"
            title={
              news.holdingSymbols.length > 0
                ? t("news.holdingsTitle", { symbols: news.holdingSymbols.join(", ") })
                : t("news.holdingsEmptyTitle")
            }
            checked={news.includeHoldings}
            onChange={(e) => news.toggleIncludeHoldings(e.target.checked, publicAccess)}
          >
            <span>
              {t("news.holdingsFilter")}
              {news.holdingSymbols.length > 0 && <small>({news.holdingSymbols.length})</small>}
            </span>
          </Checkbox>

          <Checkbox
            className="nf-check-item"
            title={
              news.watchlistSymbols.length > 0
                ? t("news.watchlistTitle", { symbols: news.watchlistSymbols.join(", ") })
                : t("news.watchlistEmptyTitle")
            }
            checked={news.includeWatchlist}
            onChange={(e) => news.toggleIncludeWatchlist(e.target.checked, publicAccess)}
          >
            <span>
              {t("news.watchlistFilter")}
              {news.watchlistSymbols.length > 0 && <small>({news.watchlistSymbols.length})</small>}
            </span>
          </Checkbox>
        </div>

        <div className="wp-bar-tools">
          <label className="wp-search">
            <Search size={12.5} aria-hidden="true" />
            <input
              type="search"
              value={news.query}
              onChange={(e) => news.setQuery(e.target.value)}
              placeholder={t("news.filterPlaceholder")}
            />
          </label>
        </div>
      </div>

      {!publicAccess && (
        <div className="wp-banner">
          <span>{t("news.publicOffBanner")}</span>
          <Button size="small" variant="secondary" onClick={openSettings}>
            {t("news.openSettings")}
          </Button>
        </div>
      )}

      {news.batch?.warning && (
        <div className="wp-banner is-warn">
          <span>{t("news.partialWarn", { warning: news.batch.warning })}</span>
        </div>
      )}

      {translateMode !== "off" && news.translateWarning && (
        <div className="wp-banner is-warn">
          <span>{news.translateWarning}</span>
          <div className="nf-banner-actions">
            <Button size="small" variant="tertiary" onClick={news.retryTranslate}>
              {t("common.retry")}
            </Button>
            <Button size="small" variant="secondary" onClick={openSettings}>
              {t("news.translateSettingsBtn")}
            </Button>
          </div>
        </div>
      )}

      {news.error && (
        <div className="jm-inline-error" role="alert">
          <span>{news.error}</span>
          <Button size="small" variant="tertiary" onClick={() => void news.refreshFeed({ force: true })}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {/* Full-Width Hairline Editorial Timeline Sheet */}
      <div className="wp-scroll" ref={scrollRef}>
        {news.loading && visible.length === 0 ? (
          <div className="jm-empty-card">
            <Newspaper size={22} className="accent-ico" />
            <p className="secondary">
              {t("news.fetching", {
                symbols:
                  [...news.holdingSymbols, ...news.watchlistSymbols].join(", ") || t("news.macroMarket"),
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
                <Button onClick={() => void news.refreshFeed({ force: true })}>{t("news.fetchNow")}</Button>
              </div>
            )}
          </div>
        ) : (
          <div className="nf-sheet" role="feed" aria-label={t("news.title")}>
            {paged.map((story) => {
              const isQuoted = news.quoted.some((q) => q.id === story.id)
              const translated = translateMode !== "off" ? news.translations[story.id] : undefined
              const showingOriginal = !translated || (news.showOriginalIds[story.id] ?? news.allOriginal)
              const displayTitle = showingOriginal ? story.title : translated.title
              const displaySummary = showingOriginal ? story.summary : translated.summary
              const src = formatNewsSource(story.publisher, story.provider)
              const relTime = formatNewsTime(story.publishedAt)
              const clock = formatNewsClock(story.publishedAt)
              const tags = story.symbols.filter((sym) => sym !== "自定义源")

              return (
                <article key={story.id} className={"nf-row" + (isQuoted ? " is-quoted" : "")}>
                  {/* Left Rail: Time + Macro/Stock Tags Below */}
                  <div className="nf-row-rail">
                    <div className="nf-rail-times">
                      <time className="nf-rail-rel">{relTime || "—"}</time>
                      {clock && <span className="nf-rail-clock">{clock}</span>}
                    </div>
                    {tags.length > 0 && (
                      <div className="nf-rail-tags">
                        {tags.map((sym) => (
                          <button
                            key={sym}
                            type="button"
                            className={"jm-pill " + (sym === "宏观" ? "is-bronze" : "is-pine")}
                            onClick={() => news.setScope(sym)}
                          >
                            {displayTag(sym)}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>

                  {/* Right Content: D1 Editorial Row Style */}
                  <div className="nf-row-main">
                    <div className="nf-row-head">
                      <div className="nf-row-source">
                        <span className="nf-publisher">{src.primary}</span>
                        {src.via && <span className="nf-provider">· {src.via}</span>}
                      </div>

                      <div className="nf-row-actions">
                        <button
                          type="button"
                          className={"nf-ghost-act" + (isQuoted ? " is-active" : "")}
                          onClick={() => askWithStory(story)}
                        >
                          <MessageSquarePlus size={12.5} aria-hidden="true" />
                          <span>{isQuoted ? t("news.quotedBtn") : t("news.quoteBtn")}</span>
                        </button>

                        <button type="button" className="nf-ghost-act" onClick={() => addToJournal(story)}>
                          <NotebookPen size={12.5} aria-hidden="true" />
                          <span>{t("news.addToJournal")}</span>
                        </button>

                        <button
                          type="button"
                          className={"nf-ghost-act" + (story.saved ? " is-saved" : "")}
                          onClick={() => void handleBookmark(story)}
                        >
                          {story.saved ? (
                            <BookmarkCheck size={12.5} aria-hidden="true" />
                          ) : (
                            <Bookmark size={12.5} aria-hidden="true" />
                          )}
                          <span>{story.saved ? t("news.savedBtn") : t("news.saveBtn")}</span>
                        </button>

                        {translated && (
                          <div
                            className="wp-seg is-mini nf-row-seg"
                            role="group"
                            aria-label={t("news.showOriginalBtn")}
                          >
                            <button
                              type="button"
                              className={"wp-seg-btn" + (!showingOriginal ? " is-active" : "")}
                              onClick={() => news.setStoryOriginal(story.id, false)}
                            >
                              {t("news.showTranslatedBtn")}
                            </button>
                            <button
                              type="button"
                              className={"wp-seg-btn" + (showingOriginal ? " is-surface" : "")}
                              onClick={() => news.setStoryOriginal(story.id, true)}
                            >
                              {t("news.origLabel")}
                            </button>
                          </div>
                        )}

                        <button
                          type="button"
                          className="nf-ghost-act nf-ghost-link"
                          title={t("news.openLink")}
                          aria-label={t("news.openLink")}
                          onClick={() => handleOpenLink(story.link)}
                        >
                          <ExternalLink size={12.5} aria-hidden="true" />
                        </button>
                      </div>
                    </div>

                    <h2 className="nf-row-title">
                      <button type="button" onClick={() => handleOpenLink(story.link)}>
                        {displayTitle}
                      </button>
                    </h2>

                    {displaySummary && <p className="nf-row-summary">{displaySummary}</p>}
                  </div>
                </article>
              )
            })}
            {news.totalPages > 1 && (
              <nav className="nf-pager" aria-label={t("news.pagerAria")}>
                <span className="nf-pager-info">
                  {t("news.pagerSummary", {
                    start: (news.page - 1) * news.pageSize + 1,
                    end: Math.min(news.page * news.pageSize, visible.length),
                    total: visible.length,
                  })}
                </span>
                <div className="nf-pager-controls">
                  <button
                    type="button"
                    className="nf-pager-btn"
                    disabled={news.page <= 1}
                    onClick={() => goToPage(news.page - 1)}
                  >
                    <ChevronLeft size={13} aria-hidden="true" />
                    <span>{t("news.pagerPrev")}</span>
                  </button>
                  {pageTokens.map((tok, idx) =>
                    tok === "ellipsis" ? (
                      <span key={`e-${idx}`} className="nf-pager-ellipsis" aria-hidden="true">
                        …
                      </span>
                    ) : (
                      <button
                        key={tok}
                        type="button"
                        className={"nf-pager-num" + (tok === news.page ? " is-active" : "")}
                        aria-label={t("news.pagerPageAria", { page: tok })}
                        aria-current={tok === news.page ? "page" : undefined}
                        onClick={() => goToPage(tok)}
                      >
                        {tok}
                      </button>
                    ),
                  )}
                  <button
                    type="button"
                    className="nf-pager-btn"
                    disabled={news.page >= news.totalPages}
                    onClick={() => goToPage(news.page + 1)}
                  >
                    <span>{t("news.pagerNext")}</span>
                    <ChevronRight size={13} aria-hidden="true" />
                  </button>
                </div>
              </nav>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
