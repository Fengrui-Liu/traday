import { useMemo } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { ArrowLeft, ArrowUpRight, Filter, MessageSquareText, Plus } from "lucide-react"
import { EmptyState, PageHeader } from "../../components/Controls"
import { MetricTerm } from "../../components/MetricTerm"
import { formatPortfolioQty } from "../assistant/portfolioSync"
import { brokerDisplayName } from "../settings/brokerages"
import {
  canonicalJournalSymbol,
  formatPrice,
  formatRatio,
  formatSignedPct,
  formatTargetPrice,
  freshEntry,
  isEntryChangedFromPrev,
  targetDeltasForEntry,
  todayIso,
} from "./index"
import { PriceTargetChart } from "./PriceTargetChart"
import type { JournalStore } from "./useJournal"

export function JournalTimelineView({
  journal,
  symbol,
  askAssistant,
}: {
  journal: JournalStore
  symbol: string
  askAssistant: () => void
}) {
  const { t } = useTranslation()
  const onlyChanged = journal.timelineOnlyChanged
  const setOnlyChanged = journal.setTimelineOnlyChanged
  const sym = symbol.trim().toUpperCase()
  const canonicalSym = canonicalJournalSymbol(sym)

  const chronological = useMemo(
    () =>
      journal.bundle.entries
        .filter((e) => e.symbol === sym)
        .sort((a, b) => a.sessionDate.localeCompare(b.sessionDate) || a.revision - b.revision),
    [journal.bundle.entries, sym],
  )

  const ticker = journal.bundle.tickers.find((tk) => tk.symbol === sym)
  const holding = (journal.bundle.holdings ?? []).find(
    (h) => canonicalJournalSymbol(h.symbol) === canonicalSym,
  )
  const quote = journal.quotes[sym] ?? null
  const latest = chronological[chronological.length - 1]

  const rows = useMemo(() => {
    const items = chronological.map((entry, idx) => {
      const prev = idx > 0 ? chronological[idx - 1] : null
      const changed = isEntryChangedFromPrev(entry, prev)
      const deltas = targetDeltasForEntry(
        entry,
        prev,
        journal.bundle.realizations,
        journal.bundle.comparabilityKeys,
      )
      return { entry, prev, changed, deltas }
    })
    items.reverse() // newest first
    return onlyChanged ? items.filter((r) => r.changed) : items
  }, [chronological, journal.bundle.realizations, journal.bundle.comparabilityKeys, onlyChanged])

  const changedCount = useMemo(
    () =>
      chronological.filter((e, idx) => isEntryChangedFromPrev(e, idx > 0 ? chronological[idx - 1] : null))
        .length,
    [chronological],
  )

  function openNewEntry() {
    journal.setEntryEditor({
      value: freshEntry(sym, journal.bundle.asOfDate || todayIso(), latest, ticker),
      isNew: true,
    })
  }

  return (
    <div className="wp-page jt-root">
      <PageHeader
        title={`${sym}${ticker?.companyName ? ` · ${ticker.companyName}` : ""}`}
        subtitle={
          <span className="jt-sub-inline">
            <span>{t("journal.timeline.sessionsTotal", { count: chronological.length })}</span>
            {quote && (
              <>
                <span>·</span>
                <span>
                  {formatPrice(quote.close)}{" "}
                  <em className={quote.changePct >= 0 ? "is-up" : "is-down"}>
                    {formatSignedPct(quote.changePct, 2)}
                  </em>
                </span>
              </>
            )}
            <span>·</span>
            <span>
              <MetricTerm term="pe">PE</MetricTerm> {formatRatio(ticker?.pe)} /{" "}
              <MetricTerm term="forwardPe">Fwd PE</MetricTerm> {formatRatio(ticker?.forwardPe)}
            </span>
            {holding && (
              <>
                <span>·</span>
                <span className="jm-pill is-pine">
                  {journal.hideWeight || holding.weightPct === null || holding.weightPct === undefined
                    ? t("journal.matrix.syncedHoldingNoWeight")
                    : t("journal.matrix.syncedHoldingBadge", {
                        pct: holding.weightPct,
                      })}
                </span>
              </>
            )}
          </span>
        }
        actions={
          <>
            <Button
              size="small"
              variant="secondary"
              iconLeft={<ArrowLeft size={13} />}
              onClick={journal.backToMatrix}
            >
              {t("journal.detail.backMatrix")}
            </Button>
            <Button size="small" variant="secondary" iconLeft={<Plus size={13} />} onClick={openNewEntry}>
              {t("journal.timeline.addSession")}
            </Button>
            <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
              {t("journal.detail.askBear")}
            </Button>
          </>
        }
      />

      <div className="wp-bar">
        <div className="wp-bar-left" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={!onlyChanged}
            className={"wp-tab" + (!onlyChanged ? " is-active" : "")}
            onClick={() => setOnlyChanged(false)}
          >
            {t("journal.timeline.allSessions")} <span>{chronological.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={onlyChanged}
            className={"wp-tab" + (onlyChanged ? " is-active" : "")}
            onClick={() => setOnlyChanged(true)}
          >
            <Filter size={11.5} /> {t("journal.timeline.changedOnly")} <span>{changedCount}</span>
          </button>
        </div>
      </div>

      <div className="wp-scroll jt-scroll">
        {!latest ? (
          <EmptyState
            title={t("journal.timeline.emptyTitle", { symbol: sym })}
            description={t("journal.timeline.emptyDesc")}
            actions={
              <Button size="small" onClick={openNewEntry}>
                {t("journal.timeline.addSession")}
              </Button>
            }
          />
        ) : (
          <div className="jt-content">
            <section className="jd-card jd-hero-card">
              <div className="jd-card-head">
                <h2>{t("journal.timeline.chartHeading")}</h2>
                <span className="secondary">
                  {t("journal.detail.sessionsCount", { count: chronological.length })}
                </span>
              </div>
              <PriceTargetChart
                entry={latest}
                history={chronological}
                livePrice={quote?.close ?? null}
                liveDate={quote?.asOf}
                onSelectEntry={(target) => journal.openDetail(target, { mode: "timeline", symbol: sym })}
              />
            </section>

            <ol className="jt-list">
              {rows.map(({ entry, changed, deltas }) => {
                const realization = journal.bundle.realizations?.[entry.id]
                const histHolding = journal.bundle.historicalHoldings?.[entry.id]
                const claimsCount = entry.claims?.length ?? 0
                return (
                  <li
                    key={entry.id}
                    className={"jt-item" + (changed ? " is-changed" : "")}
                    onClick={() => journal.openDetail(entry, { mode: "timeline", symbol: sym })}
                    role="button"
                    tabIndex={0}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault()
                        journal.openDetail(entry, { mode: "timeline", symbol: sym })
                      }
                    }}
                  >
                    <div className="jt-rail" aria-hidden="true">
                      <span className={"jt-dot" + (changed ? " is-changed" : "")} />
                    </div>
                    <div className="jt-card">
                      <div className="jt-card-top">
                        <div className="jt-card-left">
                          <strong className="jt-date">{entry.sessionDate}</strong>
                          <span className={`jm-pill jm-stance-${entry.stance}`}>
                            {entry.previousStance && entry.previousStance !== entry.stance
                              ? `${t(`journal.stance.${entry.previousStance}`)} → ${t(`journal.stance.${entry.stance}`)}`
                              : t(`journal.stance.${entry.stance}`)}
                          </span>
                          {entry.direction && (
                            <span
                              className={
                                "jm-pill " +
                                (entry.direction === "no_consensus"
                                  ? "is-bronze"
                                  : entry.direction === "bullish"
                                    ? "is-pine"
                                    : "is-neutral")
                              }
                            >
                              {t(`journal.direction.${entry.direction}`)}
                            </span>
                          )}
                          {changed && (
                            <span className="jm-pill is-pine">{t("journal.timeline.shiftBadge")}</span>
                          )}
                          {realization?.status === "matured" && realization.nearestTier && (
                            <span className="jm-pill is-pine">
                              {t("journal.matrix.maturedBadge", {
                                tier: t(`journal.tier.${realization.nearestTier}`),
                              })}
                            </span>
                          )}
                        </div>
                        <div className="jt-card-right">
                          <span className="jt-anchor">
                            {formatPrice(entry.anchorPrice)}
                            {entry.anchorChangePct !== null && entry.anchorChangePct !== undefined && (
                              <em className={entry.anchorChangePct >= 0 ? "is-up" : "is-down"}>
                                {" "}
                                {formatSignedPct(entry.anchorChangePct, 1)}
                              </em>
                            )}
                          </span>
                          <ArrowUpRight size={14} className="jt-open-ico" />
                        </div>
                      </div>

                      {(entry.targetBear != null || entry.targetBase != null || entry.targetBull != null) && (
                        <div className="jt-targets-row">
                          <span>
                            {t("journal.tier.bear")} <b>{formatTargetPrice(entry.targetBear)}</b>
                            <DeltaTag value={deltas.bearDeltaPct} />
                          </span>
                          <span className="is-base">
                            {t("journal.tier.base")} <b>{formatTargetPrice(entry.targetBase)}</b>
                            <DeltaTag value={deltas.baseDeltaPct} />
                          </span>
                          <span>
                            {t("journal.tier.bull")} <b>{formatTargetPrice(entry.targetBull)}</b>
                            <DeltaTag value={deltas.bullDeltaPct} />
                          </span>
                          {entry.targetDate && (
                            <span className="secondary">
                              {t("journal.detail.verifyOnDate", { date: entry.targetDate })}
                            </span>
                          )}
                        </div>
                      )}

                      <p className="jt-summary">{entry.summary || entry.analysis}</p>

                      <div className="jt-meta-foot">
                        {entry.invalidation && (
                          <span className="secondary">
                            {t("journal.matrix.invalidationPrefix", { text: entry.invalidation })}
                          </span>
                        )}
                        {claimsCount > 0 && (
                          <span className="jm-pill is-neutral">
                            {t("journal.timeline.claimsCount", { count: claimsCount })}
                          </span>
                        )}
                        {histHolding && (
                          <span className="secondary">
                            {(() => {
                              const dateLabel =
                                histHolding.earliestAsOf && histHolding.earliestAsOf !== histHolding.asOf
                                  ? `${histHolding.earliestAsOf}~${histHolding.asOf}`
                                  : histHolding.asOf
                              const main =
                                histHolding.status === "held"
                                  ? journal.hideWeight
                                    ? t("journal.detail.positionHistHeldHidden", {
                                        broker: brokerDisplayName(histHolding.broker),
                                        date: dateLabel,
                                      })
                                    : t("journal.detail.positionHistHeld", {
                                        qty: formatPortfolioQty(histHolding.quantity ?? 0),
                                        weight:
                                          histHolding.weightPct != null
                                            ? `${histHolding.weightPct.toFixed(1)}%`
                                            : "—",
                                        pnl: formatSignedPct(histHolding.unrealizedPnlPct, 1),
                                        broker: brokerDisplayName(histHolding.broker),
                                        date: dateLabel,
                                      })
                                  : histHolding.status === "cleared"
                                    ? t("journal.detail.positionHistCleared", {
                                        broker: brokerDisplayName(histHolding.broker),
                                        date: dateLabel,
                                      })
                                    : t("journal.detail.positionHistNotHeld", {
                                        broker: brokerDisplayName(histHolding.broker),
                                        date: dateLabel,
                                      })
                              return histHolding.coverage === "partial"
                                ? `${main} · ${t("journal.detail.positionHistPartial", {
                                    covered: histHolding.coveredAccounts,
                                    total: histHolding.totalAccounts,
                                  })}`
                                : main
                            })()}
                          </span>
                        )}
                      </div>
                    </div>
                  </li>
                )
              })}
            </ol>
          </div>
        )}
      </div>
    </div>
  )
}

function DeltaTag({ value }: { value: number | null }) {
  if (value === null || value === 0) return null
  const up = value > 0
  return (
    <span className={"jm-delta " + (up ? "is-up" : "is-down")}>
      {up ? "↑" : "↓"}
      {Math.abs(value).toFixed(1)}%
    </span>
  )
}
