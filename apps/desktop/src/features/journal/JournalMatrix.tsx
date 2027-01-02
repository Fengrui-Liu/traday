import { useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  ArrowUpRight,
  Calendar,
  ChevronRight,
  Eye,
  EyeOff,
  Layers,
  ListCollapse,
  MessageSquareText,
  NotebookPen,
  Play,
} from "lucide-react"
import { EmptyState, LoadingPanel, PageHeader, SearchInput, Select } from "../../components/Controls"
import { MetricTerm } from "../../components/MetricTerm"
import { formatStalenessReasonLabel, ResearchRunModal } from "./ResearchRunModal"
import {
  cellKey,
  clampDownsidePenalty,
  computeLocalComparisonScore,
  DEFAULT_MATRIX_FILTERS,
  formatDateSlash,
  formatPrice,
  formatRatio,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  isCarriedJudgment,
  targetDeltasForEntry,
  upsidePct,
  type ComparisonMode,
  type JournalEntry,
  type JournalQuote,
  type LocalComparisonScore,
  type MatrixColumn,
  type MatrixScope,
  type TargetDeltas,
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
  localScore,
  onOpenTimeline,
}: {
  col: MatrixColumn
  quote?: JournalQuote
  selected: boolean
  hideWeight: boolean
  localScore?: LocalComparisonScore | null
  onOpenTimeline: (symbol: string) => void
}) {
  const { t } = useTranslation()
  const price = quote?.close ?? null
  const change = quote?.changePct ?? null
  const quoteAsOf = quote?.asOf ?? ""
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
            <button
              type="button"
              className="jm-th-sym-btn"
              title={t("journal.timeline.openTitle", { symbol: col.symbol })}
              onClick={() => onOpenTimeline(col.symbol)}
            >
              <span className="jm-th-sym">{col.symbol}</span>
              <ArrowUpRight size={11} className="jm-th-sym-ico" />
            </button>
            {col.ticker.companyName && <span className="jm-th-cn">{col.ticker.companyName}</span>}
          </div>
          <div className="jm-th-pills">
            <span className={`jm-pill jm-stance-${col.stance}`}>{stanceTag}</span>
            {showSyncedBadge && <span className="jm-pill is-pine">{syncedBadgeText}</span>}
            {localScore && (
              <span
                className={"jm-pill " + (localScore.score >= 0 ? "is-pine" : "is-bronze")}
                title={t("journal.comparison.scoreTooltip", {
                  ev: formatSignedPct(localScore.expectedReturnPct, 1),
                  down: `${localScore.downsidePct.toFixed(1)}%`,
                })}
              >
                {t("journal.comparison.scorePill", {
                  score: formatSignedPct(localScore.score, 1),
                })}
              </span>
            )}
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
        <span className="jm-spark-label">
          {quoteAsOf ? `${formatShortMonthDay(quoteAsOf)} · 60D` : "60D"}
        </span>
      </div>

      <div className="jm-val-row">
        <div className="jm-val-item">
          <span className="jm-val-k">
            <MetricTerm term="pe">PE</MetricTerm>
          </span>
          <span className="jm-val-v">{formatRatio(col.ticker.pe)}</span>
        </div>
        <div className="jm-val-item">
          <span className="jm-val-k">
            <MetricTerm term="forwardPe">Fwd PE</MetricTerm>
          </span>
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

function TargetStrip({
  entry,
  refPrice,
  deltas,
}: {
  entry: JournalEntry
  refPrice: number | null
  deltas?: TargetDeltas
}) {
  const { t } = useTranslation()
  const hasAny =
    (entry.targetBear !== null && entry.targetBear !== undefined) ||
    (entry.targetBase !== null && entry.targetBase !== undefined) ||
    (entry.targetBull !== null && entry.targetBull !== undefined)
  if (!hasAny) return null

  const tiers = [
    {
      key: "bear",
      label: t("journal.tier.bear"),
      value: entry.targetBear,
      delta: deltas?.bearDeltaPct ?? null,
      highlight: false,
    },
    {
      key: "base",
      label: t("journal.tier.base"),
      value: entry.targetBase,
      delta: deltas?.baseDeltaPct ?? null,
      highlight: true,
    },
    {
      key: "bull",
      label: t("journal.tier.bull"),
      value: entry.targetBull,
      delta: deltas?.bullDeltaPct ?? null,
      highlight: false,
    },
  ] as const

  return (
    <div className="jm-targets" aria-label={t("journal.tier.aria")}>
      {tiers.map((tier) => {
        const pct = upsidePct(tier.value, refPrice)
        const tone = pct === null ? "is-flat" : pct > 0 ? "is-up" : pct < 0 ? "is-down" : "is-flat"
        return (
          <div key={tier.key} className={"jm-tier" + (tier.highlight ? " is-base" : "")}>
            <span className="jm-tier-label">{tier.label}</span>
            <span className="jm-tier-price">
              {formatTargetPrice(tier.value)}
              {tier.delta !== null && tier.delta !== 0 && (
                <em
                  className={"jm-delta " + (tier.delta > 0 ? "is-up" : "is-down")}
                  title={t("journal.comparison.deltaTooltip", {
                    pct: formatSignedPct(tier.delta, 1),
                  })}
                >
                  {tier.delta > 0 ? "↑" : "↓"}
                </em>
              )}
            </span>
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
  prefillAssistant,
}: {
  journal: JournalStore
  askAssistant: () => void
  prefillAssistant?: (prompt: string) => void
}) {
  const { t } = useTranslation()
  const [runModalOpen, setRunModalOpen] = useState(false)
  const {
    matrix,
    quotes,
    filters,
    setFilters,
    hideWeight,
    setHideWeight,
    comparisonPrefs,
    setComparisonPrefs,
    selectedCell,
    setSelectedCell,
  } = journal
  const isEmpty = journal.bundle.entries.length === 0 && journal.bundle.tickers.length === 0
  const isFiltered =
    matrix.dates.length !== matrix.totalDates || matrix.columns.length !== matrix.totalSymbols
  const hasWeights = useMemo(
    () => matrix.columns.some((col) => (col.holding?.weightPct ?? col.ticker.weightPct) != null),
    [matrix.columns],
  )
  const prevEntryById = useMemo(() => {
    const bySym = new Map<string, JournalEntry[]>()
    for (const e of journal.bundle.entries) {
      const list = bySym.get(e.symbol) ?? []
      list.push(e)
      bySym.set(e.symbol, list)
    }
    const prevMap = new Map<string, JournalEntry>()
    for (const list of bySym.values()) {
      list.sort((a, b) => a.sessionDate.localeCompare(b.sessionDate) || a.revision - b.revision)
      for (let i = 1; i < list.length; i++) {
        prevMap.set(list[i].id, list[i - 1])
      }
    }
    return prevMap
  }, [journal.bundle.entries])

  const localScoresBySym = useMemo(() => {
    const map = new Map<string, LocalComparisonScore>()
    if (comparisonPrefs.mode === "none") return map
    for (const col of matrix.columns) {
      const refPrice = quotes[col.symbol]?.close ?? col.latest?.anchorPrice ?? null
      const scored = computeLocalComparisonScore(col.latest, refPrice, comparisonPrefs)
      if (scored) map.set(col.symbol, scored)
    }
    return map
  }, [matrix.columns, quotes, comparisonPrefs])

  const displayColumns = useMemo(() => {
    if (comparisonPrefs.mode === "none") return matrix.columns
    return [...matrix.columns].sort((a, b) => {
      const sa = localScoresBySym.get(a.symbol)?.score
      const sb = localScoresBySym.get(b.symbol)?.score
      if (sa === undefined && sb === undefined) return 0
      if (sa === undefined) return 1
      if (sb === undefined) return -1
      return sb - sa
    })
  }, [matrix.columns, comparisonPrefs.mode, localScoresBySym])

  const scopeTabs: { id: MatrixScope; label: string; count: number; alwaysShow?: boolean }[] = [
    { id: "all", label: t("common.all"), count: journal.bundle.entries.length, alwaysShow: true },
    { id: "review", label: t("journal.matrix.dueFilter"), count: matrix.dueCount, alwaysShow: true },
    { id: "stale", label: t("journal.stale.filterTab"), count: matrix.staleCount },
    { id: "held", label: t("journal.matrix.heldFilter"), count: matrix.heldCount },
    { id: "exited", label: t("journal.matrix.exitedFilter"), count: matrix.exitedCount },
    { id: "abandoned", label: t("journal.matrix.abandonedFilter"), count: matrix.abandonedCount },
  ]

  return (
    <div className="wp-page jm-root">
      {/* Row 1: Unified Workspace Title & Primary Actions */}
      <PageHeader
        title={t("nav.journal")}
        subtitle={
          !isEmpty && isFiltered ? (
            <>
              {t("journal.matrix.countsDate")} {matrix.dates.length}/{matrix.totalDates} ·{" "}
              {t("journal.matrix.countsSymbol")} {matrix.columns.length}/{matrix.totalSymbols}
            </>
          ) : undefined
        }
        actions={
          !isEmpty || journal.plansCount > 0 ? (
            <>
              <Button
                size="small"
                variant="secondary"
                iconLeft={<Layers size={13} />}
                onClick={journal.openPlans}
              >
                {journal.plansCount > 0
                  ? `${t("journal.matrix.portfolioPlans")} (${journal.plansCount})`
                  : t("journal.matrix.portfolioPlans")}
              </Button>
              {!isEmpty && (
                <>
                  <Button
                    size="small"
                    variant="secondary"
                    iconLeft={<Play size={12} />}
                    onClick={() => setRunModalOpen(true)}
                  >
                    {t("journal.run.openBtn")}
                  </Button>
                  <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
                    {t("journal.matrix.askAssistant")}
                  </Button>
                </>
              )}
            </>
          ) : undefined
        }
      />

      {/* Row 2: Unified Flush Scope, Date Range, Sort & Search Bar (hidden when journal is empty) */}
      {!isEmpty && (
        <div className="wp-bar" aria-label={t("journal.matrix.toolbarAria")}>
          <div className="wp-bar-left">
            <div className="wp-bar-left" role="tablist" aria-label={t("journal.matrix.toolbarAria")}>
              {scopeTabs
                .filter((tab) => tab.alwaysShow || tab.count > 0)
                .map((tab) => {
                  const active = filters.scope === tab.id
                  return (
                    <button
                      key={tab.id}
                      type="button"
                      role="tab"
                      aria-selected={active}
                      className={"wp-tab" + (active ? " is-active" : "")}
                      onClick={() => setFilters((f) => ({ ...f, scope: tab.id }))}
                    >
                      {tab.label} <span>{tab.count}</span>
                    </button>
                  )
                })}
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
            <button
              type="button"
              className={"jm-icon-btn" + (comparisonPrefs.compactDensity ? " is-active" : "")}
              title={
                comparisonPrefs.compactDensity
                  ? t("journal.matrix.densityDetailed")
                  : t("journal.matrix.densityCompact")
              }
              aria-label={t("journal.matrix.densityAria")}
              aria-pressed={comparisonPrefs.compactDensity}
              onClick={() => setComparisonPrefs((p) => ({ ...p, compactDensity: !p.compactDensity }))}
            >
              <ListCollapse size={13} />
            </button>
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
            <div className="jm-comp-picker" title={t("journal.comparison.disclaimer")}>
              <Select
                aria-label={t("journal.comparison.modeAria")}
                value={comparisonPrefs.mode}
                onChange={(e) =>
                  setComparisonPrefs((p) => ({ ...p, mode: e.target.value as ComparisonMode }))
                }
              >
                <option value="none">{t("journal.comparison.mode.none")}</option>
                <option value="expected_return">{t("journal.comparison.mode.expected_return")}</option>
                <option value="downside_adjusted">{t("journal.comparison.mode.downside_adjusted")}</option>
              </Select>
              {comparisonPrefs.mode === "downside_adjusted" && (
                <label className="jm-penalty-wrap">
                  <span>λ</span>
                  <input
                    type="number"
                    min={0}
                    max={5}
                    step={0.5}
                    aria-label={t("journal.comparison.penaltyAria")}
                    value={comparisonPrefs.downsidePenalty}
                    onChange={(e) =>
                      setComparisonPrefs((p) => ({
                        ...p,
                        downsidePenalty: clampDownsidePenalty(Number(e.target.value)),
                      }))
                    }
                  />
                </label>
              )}
            </div>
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
      )}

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
            <Button variant="secondary" onClick={() => setFilters(DEFAULT_MATRIX_FILTERS)}>
              {t("journal.matrix.resetFilters")}
            </Button>
          }
        />
      ) : (
        <div className={"jm-matrix-shell" + (comparisonPrefs.compactDensity ? " is-compact" : "")}>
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
                  {displayColumns.map((col) => (
                    <TickerHeader
                      key={col.symbol}
                      col={col}
                      quote={quotes[col.symbol]}
                      selected={selectedCell?.symbol === col.symbol}
                      hideWeight={hideWeight}
                      localScore={localScoresBySym.get(col.symbol)}
                      onOpenTimeline={journal.openTimeline}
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
                  const reviewCount = rowEntries.filter((e) => matrix.latestDueIds.has(e.id)).length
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

                      {displayColumns.map((col) => {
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

                        const anchorPrice = entry.anchorPrice ?? null
                        const chg = entry.anchorChangePct ?? null
                        const isCarried = isCarriedJudgment(entry)
                        const pendingRev = matrix.latestDueIds.has(entry.id)
                        const staleInfo = journal.bundle.staleEntries?.[entry.id]
                        const deltas = targetDeltasForEntry(
                          entry,
                          prevEntryById.get(entry.id),
                          journal.bundle.realizations,
                        )
                        const realization = journal.bundle.realizations?.[entry.id]
                        const condEvals = realization?.conditionEvaluations ?? []
                        const triggeredCond = condEvals.find((c) => c.status === "triggered")
                        const expiredCond = !triggeredCond
                          ? condEvals.find((c) => c.status === "expired")
                          : undefined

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
                                  {staleInfo && (
                                    <span
                                      className="jm-pill is-bronze"
                                      title={staleInfo.reasons
                                        .map((r) =>
                                          formatStalenessReasonLabel(r, staleInfo, (k, o) =>
                                            String(t(k as never, o as never)),
                                          ),
                                        )
                                        .join(" · ")}
                                    >
                                      {t("journal.stale.badge")}
                                    </span>
                                  )}
                                  <span className="jm-detail-hint">
                                    {t("journal.matrix.detailHint")} <ArrowUpRight size={11} />
                                  </span>
                                </div>
                                <div className="jm-cell-price">
                                  <b>{formatPrice(anchorPrice)}</b>
                                  {chg !== null && (
                                    <span className={chg >= 0 ? "is-up" : "is-down"}>
                                      {formatSignedPct(chg, 2)}
                                    </span>
                                  )}
                                </div>
                              </div>

                              <TargetStrip entry={entry} refPrice={anchorPrice} deltas={deltas} />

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

                                {triggeredCond ? (
                                  <span
                                    className={
                                      "jm-foot-badge " +
                                      (triggeredCond.role === "invalidation" ? "is-alert" : "is-pine")
                                    }
                                    title={triggeredCond.statement}
                                  >
                                    {t("journal.matrix.condTriggeredBadge", {
                                      role: t(`journal.claims.conditionRole.${triggeredCond.role}`),
                                    })}
                                  </span>
                                ) : realization?.status === "matured" && realization.nearestTier ? (
                                  <span className="jm-foot-badge is-pine">
                                    {t("journal.matrix.maturedBadge", {
                                      tier: t(`journal.tier.${realization.nearestTier}`),
                                    })}
                                  </span>
                                ) : realization?.status === "missing_price" ? (
                                  <span className="jm-foot-badge is-bronze">
                                    {t("journal.matrix.maturedMissingBadge")}
                                  </span>
                                ) : expiredCond ? (
                                  <span className="jm-foot-badge is-bronze" title={expiredCond.statement}>
                                    {t("journal.matrix.condExpiredBadge", {
                                      role: t(`journal.claims.conditionRole.${expiredCond.role}`),
                                    })}
                                  </span>
                                ) : pendingRev && entry.reviewDate ? (
                                  <span className="jm-foot-badge is-bronze">
                                    {t("journal.matrix.reviewDateBadge", {
                                      date: formatShortMonthDay(entry.reviewDate),
                                    })}
                                  </span>
                                ) : realization?.status === "pending" &&
                                  Boolean(realization.targetDate) &&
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
      {runModalOpen && (
        <ResearchRunModal
          bundle={journal.bundle}
          latestDueIds={matrix.latestDueIds}
          close={() => setRunModalOpen(false)}
          onLaunch={(prompt) => {
            if (prefillAssistant) prefillAssistant(prompt)
            else askAssistant()
          }}
        />
      )}
    </div>
  )
}
