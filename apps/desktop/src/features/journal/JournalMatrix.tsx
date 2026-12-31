import { useMemo } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  ArrowUpRight,
  Calendar,
  ChevronRight,
  Eye,
  EyeOff,
  MessageSquareText,
  NotebookPen,
} from "lucide-react"
import { EmptyState, LoadingPanel, PageHeader, SearchInput, Select } from "../../components/Controls"
import {
  cellKey,
  formatDateSlash,
  formatPrice,
  formatRatio,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  hasPendingReview,
  isCarriedJudgment,
  todayIso,
  upsidePct,
  type JournalEntry,
  type JournalQuote,
  type MatrixColumn,
} from "./index"
import type { JournalStore } from "./useJournal"

function Sparkline({ points, positive }: { points: number[]; positive: boolean }) {
  if (points.length < 2) {
    return (
      <div className="jm-spark-empty">
        <span />
      </div>
    )
  }
  const min = Math.min(...points)
  const max = Math.max(...points)
  const span = max - min || 1
  const w = 180
  const h = 28
  const coords = points.map((p, i) => {
    const x = (i / (points.length - 1)) * w
    const y = 3 + (1 - (p - min) / span) * (h - 6)
    return `${x.toFixed(1)} ${y.toFixed(1)}`
  })
  const line = `M ${coords.join(" L ")}`
  const area = `${line} L ${w} ${h} L 0 ${h} Z`
  return (
    <svg
      className={"jm-spark " + (positive ? "is-up" : "is-down")}
      viewBox={`0 0 ${w} ${h}`}
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      <path d={area} className="jm-spark-area" />
      <path d={line} className="jm-spark-line" />
    </svg>
  )
}

function TickerHeader({
  col,
  quote,
  selected,
  hideWeight,
}: {
  col: MatrixColumn
  quote?: JournalQuote
  selected: boolean
  hideWeight: boolean
}) {
  const { t } = useTranslation()
  const price = quote?.close ?? col.latest?.anchorPrice ?? null
  const change = quote?.changePct ?? col.latest?.anchorChangePct ?? null
  const positive = (change ?? 0) >= 0
  const spark = quote?.sparkline ?? []
  const stanceText = t(`journal.stance.${col.stance}`)
  const effectiveWeight = col.holding?.weightPct ?? col.ticker.weightPct
  const stanceTag =
    col.stance === "holding"
      ? effectiveWeight !== null && effectiveWeight !== undefined && !hideWeight
        ? t("journal.matrix.holdingWeight", { pct: effectiveWeight })
        : stanceText
      : col.hasReview
        ? t("journal.matrix.stanceReview", { stance: stanceText })
        : stanceText
  const showSyncedBadge = Boolean(col.holding) && col.stance !== "holding"
  const syncedBadgeText =
    col.holding?.weightPct !== null && col.holding?.weightPct !== undefined && !hideWeight
      ? t("journal.matrix.syncedHoldingBadge", { pct: col.holding.weightPct })
      : t("journal.matrix.syncedHoldingNoWeight")

  return (
    <th className={"jm-th-ticker" + (selected ? " is-selected" : "")} scope="col">
      <div className="jm-th-top">
        <div className="jm-th-ident">
          <div className="jm-th-title-row">
            <span className="jm-th-sym">{col.symbol}</span>
            {col.ticker.companyName && <span className="jm-th-cn">{col.ticker.companyName}</span>}
          </div>
          <div className="jm-th-pills">
            <span className={`jm-pill jm-stance-${col.stance}`}>{stanceTag}</span>
            {showSyncedBadge && <span className="jm-pill is-pine">{syncedBadgeText}</span>}
          </div>
        </div>
        <div className="jm-th-price-col">
          <div className="jm-th-price">{formatPrice(price)}</div>
          <div className={"jm-th-chg " + (change === null ? "is-flat" : positive ? "is-up" : "is-down")}>
            {formatSignedPct(change, 2)}
          </div>
        </div>
      </div>

      <div className="jm-spark-row">
        <Sparkline points={spark} positive={positive} />
        <span className="jm-spark-label">60D</span>
      </div>

      <div className="jm-val-row">
        <div className="jm-val-item">
          <span className="jm-val-k">PE</span>
          <span className="jm-val-v">{formatRatio(col.ticker.pe)}</span>
        </div>
        <div className="jm-val-item">
          <span className="jm-val-k">Fwd PE</span>
          <span className="jm-val-v">{formatRatio(col.ticker.forwardPe)}</span>
        </div>
      </div>

      <div className={"jm-catalyst-line" + (col.ticker.nextCatalyst ? " has-catalyst" : "")}>
        <span className="jm-dot" />
        <span>{col.ticker.nextCatalyst || t("journal.matrix.noCatalyst")}</span>
      </div>
    </th>
  )
}

function TargetStrip({ entry, refPrice }: { entry: JournalEntry; refPrice: number | null }) {
  const { t } = useTranslation()
  const hasAny =
    (entry.targetBear !== null && entry.targetBear !== undefined) ||
    (entry.targetBase !== null && entry.targetBase !== undefined) ||
    (entry.targetBull !== null && entry.targetBull !== undefined)
  if (!hasAny) return null

  const tiers = [
    { key: "bear", label: t("journal.tier.bear"), value: entry.targetBear, highlight: false },
    { key: "base", label: t("journal.tier.base"), value: entry.targetBase, highlight: true },
    { key: "bull", label: t("journal.tier.bull"), value: entry.targetBull, highlight: false },
  ] as const

  return (
    <div className="jm-targets" aria-label={t("journal.tier.aria")}>
      {tiers.map((tier) => {
        const pct = upsidePct(tier.value, refPrice)
        const tone = pct === null ? "is-flat" : pct > 0 ? "is-up" : pct < 0 ? "is-down" : "is-flat"
        return (
          <div key={tier.key} className={"jm-tier" + (tier.highlight ? " is-base" : "")}>
            <span className="jm-tier-label">{tier.label}</span>
            <span className="jm-tier-price">{formatTargetPrice(tier.value)}</span>
            <span className={"jm-tier-pct " + tone}>{formatSignedPct(pct, 1)}</span>
          </div>
        )
      })}
    </div>
  )
}

export function JournalMatrix({
  journal,
  askAssistant,
}: {
  journal: JournalStore
  askAssistant: () => void
}) {
  const { t } = useTranslation()
  const { matrix, quotes, filters, setFilters, hideWeight, setHideWeight, selectedCell, setSelectedCell } =
    journal
  const today = useMemo(() => todayIso(), [])
  const isEmpty = journal.bundle.entries.length === 0 && journal.bundle.tickers.length === 0
  const hasWeights = useMemo(
    () => matrix.columns.some((col) => (col.holding?.weightPct ?? col.ticker.weightPct) != null),
    [matrix.columns],
  )

  return (
    <div className="wp-page jm-root">
      {/* Row 1: Unified Workspace Title & Primary Actions */}
      <PageHeader
        title={t("nav.journal")}
        subtitle={
          !isEmpty ? (
            <>
              {t("journal.matrix.countsDate")} {matrix.dates.length}/{matrix.totalDates} ·{" "}
              {t("journal.matrix.countsSymbol")} {matrix.columns.length}/{matrix.totalSymbols}
            </>
          ) : undefined
        }
        actions={
          !isEmpty ? (
            <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
              {t("journal.matrix.askAssistant")}
            </Button>
          ) : undefined
        }
      />

      {/* Row 2: Unified Flush Scope, Date Range, Sort & Search Bar */}
      <div className="wp-bar" aria-label={t("journal.matrix.toolbarAria")}>
        <div className="wp-bar-left">
          <div className="wp-bar-left" role="tablist" aria-label={t("journal.matrix.toolbarAria")}>
            <button
              type="button"
              role="tab"
              aria-selected={
                !filters.onlyReview && !filters.onlyHeld && !filters.onlyAbandoned && !filters.onlyExited
              }
              className={
                "wp-tab" +
                (!filters.onlyReview && !filters.onlyHeld && !filters.onlyAbandoned && !filters.onlyExited
                  ? " is-active"
                  : "")
              }
              onClick={() =>
                setFilters((f) => ({
                  ...f,
                  onlyReview: false,
                  onlyHeld: false,
                  onlyAbandoned: false,
                  onlyExited: false,
                }))
              }
            >
              {t("common.all")} <span>{journal.bundle.entries.length}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={filters.onlyReview}
              className={"wp-tab" + (filters.onlyReview ? " is-active" : "")}
              onClick={() =>
                setFilters((f) => ({
                  ...f,
                  onlyReview: true,
                  onlyHeld: false,
                  onlyAbandoned: false,
                  onlyExited: false,
                }))
              }
            >
              {t("journal.matrix.dueFilter")} <span>{matrix.dueCount}</span>
            </button>
            {matrix.heldCount > 0 && (
              <button
                type="button"
                role="tab"
                aria-selected={Boolean(filters.onlyHeld)}
                className={"wp-tab" + (filters.onlyHeld ? " is-active" : "")}
                onClick={() =>
                  setFilters((f) => ({
                    ...f,
                    onlyReview: false,
                    onlyHeld: true,
                    onlyAbandoned: false,
                    onlyExited: false,
                  }))
                }
              >
                {t("journal.matrix.heldFilter")} <span>{matrix.heldCount}</span>
              </button>
            )}
            {matrix.exitedCount > 0 && (
              <button
                type="button"
                role="tab"
                aria-selected={Boolean(filters.onlyExited)}
                className={"wp-tab" + (filters.onlyExited ? " is-active" : "")}
                onClick={() =>
                  setFilters((f) => ({
                    ...f,
                    onlyReview: false,
                    onlyHeld: false,
                    onlyAbandoned: false,
                    onlyExited: true,
                  }))
                }
              >
                {t("journal.matrix.exitedFilter")} <span>{matrix.exitedCount}</span>
              </button>
            )}
            {matrix.abandonedCount > 0 && (
              <button
                type="button"
                role="tab"
                aria-selected={Boolean(filters.onlyAbandoned)}
                className={"wp-tab" + (filters.onlyAbandoned ? " is-active" : "")}
                onClick={() =>
                  setFilters((f) => ({
                    ...f,
                    onlyReview: false,
                    onlyHeld: false,
                    onlyAbandoned: true,
                    onlyExited: false,
                  }))
                }
              >
                {t("journal.matrix.abandonedFilter")} <span>{matrix.abandonedCount}</span>
              </button>
            )}
          </div>

          <span className="wp-bar-sep" aria-hidden="true" />

          <div className="jm-date-range" title={t("journal.matrix.dateRangeTitle")}>
            <Calendar size={12.5} aria-hidden="true" />
            <input
              type="date"
              aria-label={t("journal.matrix.fromDate")}
              value={filters.fromDate}
              onChange={(e) => setFilters((f) => ({ ...f, fromDate: e.target.value }))}
            />
            <span className="jm-range-sep">~</span>
            <input
              type="date"
              aria-label={t("journal.matrix.toDate")}
              value={filters.toDate}
              onChange={(e) => setFilters((f) => ({ ...f, toDate: e.target.value }))}
            />
          </div>
        </div>

        <div className="wp-bar-tools">
          {hasWeights && (
            <button
              type="button"
              className={"jm-icon-btn" + (hideWeight ? " is-active" : "")}
              title={hideWeight ? t("journal.matrix.weightHidden") : t("journal.matrix.hideWeightTitle")}
              aria-label={hideWeight ? t("journal.matrix.weightHidden") : t("journal.matrix.hideWeight")}
              aria-pressed={hideWeight}
              onClick={() => setHideWeight(!hideWeight)}
            >
              {hideWeight ? <EyeOff size={13} /> : <Eye size={13} />}
            </button>
          )}
          <Select
            aria-label={t("journal.matrix.sortAria")}
            value={filters.sort}
            onChange={(e) => setFilters((f) => ({ ...f, sort: e.target.value as typeof f.sort }))}
          >
            <option value="stance">{t("journal.matrix.sortStance")}</option>
            <option value="recent">{t("journal.matrix.sortRecent")}</option>
            <option value="symbol">{t("journal.matrix.sortSymbol")}</option>
          </Select>

          <SearchInput
            value={filters.query}
            onChange={(e) => setFilters((f) => ({ ...f, query: e.target.value }))}
            placeholder={t("journal.matrix.searchPlaceholder")}
            aria-label={t("journal.matrix.searchAria")}
          />
        </div>
      </div>

      {journal.error && (
        <div className="jm-inline-error" role="alert">
          <span>{journal.error}</span>
          <Button size="small" variant="tertiary" onClick={() => void journal.refresh()}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {journal.loading ? (
        <LoadingPanel label={t("journal.matrix.loading")} grid />
      ) : isEmpty ? (
        <EmptyState
          icon={<NotebookPen size={20} strokeWidth={1.7} />}
          title={t("journal.matrix.emptyTitle")}
          description={t("journal.matrix.emptyDesc")}
          actions={
            <Button iconLeft={<MessageSquareText size={15} />} onClick={askAssistant}>
              {t("journal.matrix.firstEntry")}
            </Button>
          }
        />
      ) : matrix.columns.length === 0 || matrix.dates.length === 0 ? (
        <EmptyState
          title={t("journal.matrix.filteredEmptyTitle")}
          description={t("journal.matrix.filteredEmptyDesc")}
          actions={
            <Button
              variant="secondary"
              onClick={() =>
                setFilters({
                  query: "",
                  fromDate: "",
                  toDate: "",
                  sort: "stance",
                  onlyReview: false,
                  onlyHeld: false,
                  onlyAbandoned: false,
                  onlyExited: false,
                })
              }
            >
              {t("journal.matrix.resetFilters")}
            </Button>
          }
        />
      ) : (
        <div className="jm-matrix-shell">
          <div className="jm-matrix-scroll">
            <table className="jm-table">
              <thead>
                <tr>
                  <th className="jm-th-corner" scope="col">
                    <div className="jm-corner-top">
                      <span className="jm-corner-title">{t("journal.matrix.cornerTitle")}</span>
                      <span className="jm-corner-sub">{t("journal.matrix.cornerSub")}</span>
                    </div>
                    <div className="jm-corner-foot">
                      <span className="jm-live-dot" />
                      <span>{t("journal.matrix.cornerFoot")}</span>
                    </div>
                  </th>
                  {matrix.columns.map((col) => (
                    <TickerHeader
                      key={col.symbol}
                      col={col}
                      quote={quotes[col.symbol]}
                      selected={selectedCell?.symbol === col.symbol}
                      hideWeight={hideWeight}
                    />
                  ))}
                </tr>
              </thead>
              <tbody>
                {matrix.dates.map((sessionDate, rowIdx) => {
                  const day = matrix.daysByDate.get(sessionDate)
                  const rowEntries = matrix.columns
                    .map((c) => matrix.cells.get(cellKey(c.symbol, sessionDate)))
                    .filter((e): e is JournalEntry => Boolean(e))
                  const reviewCount = rowEntries.filter((e) => hasPendingReview(e, today)).length
                  const macroCount = day?.macroJudgments.length ?? 0
                  const eventCount = day?.sharedEvents.length ?? 0
                  const upcomingMacro = day?.sharedEvents[0]

                  const isRowSelected = selectedCell?.sessionDate === sessionDate

                  return (
                    <tr key={sessionDate} className="jm-row">
                      <th scope="row" className={"jm-td-date" + (isRowSelected ? " is-selected" : "")}>
                        <button
                          type="button"
                          className="jm-date-card"
                          onClick={() => journal.openDay(sessionDate)}
                          title={t("journal.matrix.openDayTitle", { date: sessionDate })}
                        >
                          <div className="jm-date-top">
                            <span className="jm-date-str">{formatDateSlash(sessionDate)}</span>
                            <span className="jm-date-right">
                              {rowIdx === 0 && <span className="jm-pill is-pine">{t("common.latest")}</span>}
                              <ChevronRight size={14} className="jm-chev" />
                            </span>
                          </div>

                          {day?.headline && <div className="jm-date-headline">{day.headline}</div>}

                          <div className="jm-date-counts">
                            {macroCount > 0 && (
                              <span className="jm-cnt">
                                {t("journal.matrix.cntMacro", { count: macroCount })}
                              </span>
                            )}
                            {eventCount > 0 && (
                              <span className="jm-cnt">
                                {t("journal.matrix.cntEvent", { count: eventCount })}
                              </span>
                            )}
                            <span className="jm-cnt">
                              {t("journal.matrix.cntSymbol", { count: rowEntries.length })}
                            </span>
                            {reviewCount > 0 && (
                              <span className="jm-cnt is-bronze">
                                {t("journal.matrix.cntReview", { count: reviewCount })}
                              </span>
                            )}
                          </div>

                          {upcomingMacro ? (
                            <div className="jm-date-macro">
                              <span>
                                {upcomingMacro.date ? `${formatShortMonthDay(upcomingMacro.date)} ` : ""}
                                {upcomingMacro.title}
                              </span>
                              <span>→</span>
                            </div>
                          ) : (
                            <div className="jm-date-macro is-muted">
                              <span>{t("journal.matrix.addDayMacro")}</span>
                              <span>+</span>
                            </div>
                          )}
                        </button>
                      </th>

                      {matrix.columns.map((col) => {
                        const entry = matrix.cells.get(cellKey(col.symbol, sessionDate))
                        const isSelected =
                          selectedCell?.symbol === col.symbol && selectedCell?.sessionDate === sessionDate
                        if (!entry) {
                          return (
                            <td key={col.symbol} className="jm-td-cell is-empty">
                              <div className="jm-empty-cell" aria-hidden="true">
                                —
                              </div>
                            </td>
                          )
                        }

                        const refPrice = entry.anchorPrice ?? quotes[col.symbol]?.close ?? null
                        const chg = entry.anchorChangePct ?? null
                        const isCarried = isCarriedJudgment(entry)
                        const pendingRev = hasPendingReview(entry, today)
                        const realization = journal.bundle.realizations?.[entry.id]

                        return (
                          <td
                            key={col.symbol}
                            className={"jm-td-cell" + (isSelected ? " is-selected" : "")}
                            onClick={() => {
                              setSelectedCell({ symbol: entry.symbol, sessionDate: entry.sessionDate })
                              journal.openDetail(entry)
                            }}
                          >
                            <div className="jm-cell">
                              <div className="jm-cell-head">
                                <div className="jm-stance-flow">
                                  {entry.previousStance ? (
                                    <>
                                      <span className="jm-flow-prev">
                                        {t(`journal.stance.${entry.previousStance}`)}
                                      </span>
                                      <span className="jm-flow-arrow">→</span>
                                      <span className={`jm-flow-curr jm-stance-txt-${entry.stance}`}>
                                        {t(`journal.stance.${entry.stance}`)}
                                      </span>
                                    </>
                                  ) : (
                                    <span className={`jm-flow-curr jm-stance-txt-${entry.stance}`}>
                                      {t(`journal.stance.${entry.stance}`)}
                                    </span>
                                  )}
                                  {entry.direction === "no_consensus" && (
                                    <span className="jm-pill is-bronze">
                                      {t("journal.direction.no_consensus")}
                                    </span>
                                  )}
                                  <span className="jm-detail-hint">
                                    {t("journal.matrix.detailHint")} <ArrowUpRight size={11} />
                                  </span>
                                </div>
                                <div className="jm-cell-price">
                                  <b>{formatPrice(refPrice)}</b>
                                  {chg !== null && (
                                    <span className={chg >= 0 ? "is-up" : "is-down"}>
                                      {formatSignedPct(chg, 2)}
                                    </span>
                                  )}
                                </div>
                              </div>

                              <TargetStrip entry={entry} refPrice={refPrice} />

                              <p className={"jm-cell-summary" + (isCarried ? " is-carried" : "")}>
                                {entry.summary}
                              </p>

                              <div className="jm-cell-foot">
                                {entry.invalidation && entry.stance === "abandoned" ? (
                                  <span className="jm-foot-alert" title={entry.invalidation}>
                                    {t("journal.matrix.invalidationPrefix", { text: entry.invalidation })}
                                  </span>
                                ) : entry.reviewNote || entry.reviewDate ? (
                                  <span className="jm-foot-note">
                                    {t("journal.matrix.reviewPrefix", {
                                      text: entry.reviewNote || formatShortMonthDay(entry.reviewDate),
                                    })}
                                  </span>
                                ) : (
                                  <span className="jm-foot-note">
                                    {entry.invalidation
                                      ? t("journal.matrix.watchPrefix", { text: entry.invalidation })
                                      : t("journal.matrix.routineTrack")}
                                  </span>
                                )}

                                {realization?.status === "matured" && realization.nearestTier ? (
                                  <span className="jm-foot-badge is-pine">
                                    {t("journal.matrix.maturedBadge", {
                                      tier: t(`journal.tier.${realization.nearestTier}`),
                                    })}
                                  </span>
                                ) : realization?.status === "missing_price" ? (
                                  <span className="jm-foot-badge is-bronze">
                                    {t("journal.matrix.maturedMissingBadge")}
                                  </span>
                                ) : pendingRev && entry.reviewDate ? (
                                  <span className="jm-foot-badge is-bronze">
                                    {t("journal.matrix.reviewDateBadge", {
                                      date: formatShortMonthDay(entry.reviewDate),
                                    })}
                                  </span>
                                ) : realization?.status === "pending" &&
                                  realization.daysRemaining !== null &&
                                  realization.daysRemaining !== undefined &&
                                  realization.daysRemaining <= 14 ? (
                                  <span className="jm-foot-badge is-bronze">
                                    {t("journal.matrix.targetDueBadge", {
                                      date: formatShortMonthDay(realization.targetDate),
                                    })}
                                  </span>
                                ) : (
                                  <span className="jm-foot-tag">
                                    {entry.stance === "holding"
                                      ? t("journal.matrix.tagHolding")
                                      : entry.stance === "focused"
                                        ? t("journal.matrix.tagFocused")
                                        : entry.stance === "abandoned"
                                          ? t("journal.matrix.tagAbandoned")
                                          : t("journal.matrix.tagWatching")}
                                  </span>
                                )}
                              </div>
                            </div>
                          </td>
                        )
                      })}
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  )
}
