import { useEffect, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  BookOpen,
  Calendar,
  ExternalLink,
  History,
  Link2,
  MessageSquareText,
  Pencil,
  RefreshCw,
  ShieldAlert,
  Trash2,
  Unlink,
} from "lucide-react"
import { LoadingPanel } from "../../components/Controls"
import { getResolvedLocale } from "../../lib/i18n"
import { openExternalUrl } from "../../lib/ipc"
import { formatPortfolioQty } from "../assistant/portfolioSync"
import { brokerDisplayName } from "../settings/brokerages"
import type { Method } from "../methods/methods"
import {
  daysUntil,
  dpadNeighbors,
  formatPrice,
  formatRatio,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  hasPendingReview,
  previousEntryFor,
  todayIso,
  type JournalEntry,
  type LinkRelation,
  type ReviewVerdict,
} from "./index"
import { PriceTargetChart } from "./PriceTargetChart"
import type { JournalStore } from "./useJournal"

type DetailTab = "summary" | "history" | "methods"

export function StockDetailView({
  journal,
  entry,
  methods,
  askAssistant,
  openMethods,
  notify,
}: {
  journal: JournalStore
  entry: JournalEntry
  methods: Method[]
  askAssistant: () => void
  openMethods: (id?: string) => void
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [tab, setTab] = useState<DetailTab>("summary")
  const [versions, setVersions] = useState<JournalEntry[]>([])
  const [loadingHistory, setLoadingHistory] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  const ticker = journal.bundle.tickers.find((t) => t.symbol === entry.symbol)
  const holding = (journal.bundle.holdings ?? []).find((h) => h.symbol === entry.symbol)
  const hasSyncedPortfolio = (journal.bundle.holdings ?? []).length > 0
  const realization = journal.bundle.realizations?.[entry.id]
  const quote = journal.quotes[entry.symbol]
  const livePrice = quote?.close ?? entry.anchorPrice ?? null
  const today = useMemo(() => todayIso(), [])

  const neighbors = useMemo(
    () => dpadNeighbors(journal.matrix, entry.symbol, entry.sessionDate),
    [journal.matrix, entry.symbol, entry.sessionDate],
  )

  const prevSession = useMemo(
    () => previousEntryFor(journal.bundle.entries, entry),
    [journal.bundle.entries, entry],
  )

  const symbolHistory = useMemo(
    () =>
      journal.bundle.entries
        .filter((e) => e.symbol === entry.symbol)
        .sort((a, b) => a.sessionDate.localeCompare(b.sessionDate)),
    [journal.bundle.entries, entry.symbol],
  )

  const latestDateForSymbol = symbolHistory[symbolHistory.length - 1]?.sessionDate

  const entryMethodLinks = useMemo(
    () =>
      (journal.bundle.links ?? []).filter(
        (l) =>
          (l.fromKind === "journal_entry" && l.fromId === entry.id && l.toKind === "method") ||
          (l.toKind === "journal_entry" && l.toId === entry.id && l.fromKind === "method"),
      ),
    [journal.bundle.links, entry.id],
  )

  const methodsById = useMemo(() => new Map(methods.map((m) => [m.id, m])), [methods])

  const linkedMethodIds = useMemo(
    () => new Set(entryMethodLinks.map((l) => (l.toKind === "method" ? l.toId : l.fromId))),
    [entryMethodLinks],
  )

  const relatedMethods = useMemo(() => {
    const enabled = methods.filter((m) => m.enabled && !linkedMethodIds.has(m.id))
    const symLower = entry.symbol.toLowerCase()
    const tagSet = new Set(entry.tags.map((t) => t.toLowerCase()))
    return enabled.filter((m) => {
      if (!m.scope.trim() && m.tags.length === 0) return true
      const hay = `${m.scope} ${m.title} ${m.tags.join(" ")}`.toLowerCase()
      if (hay.includes(symLower)) return true
      for (const t of tagSet) {
        if (hay.includes(t)) return true
      }
      return m.kind === "rule"
    })
  }, [methods, linkedMethodIds, entry.symbol, entry.tags])

  async function bindMethod(m: Method, relation: LinkRelation) {
    try {
      await journal.linkEntity({
        fromKind: "journal_entry",
        fromId: entry.id,
        fromRev: entry.revision,
        toKind: "method",
        toId: m.id,
        toRev: m.revision,
        relation,
        note: "",
      })
      notify(t("links.toastLinked", { title: m.title, relation: t(`links.relation.${relation}`) }))
    } catch (e) {
      notify(String(e))
    }
  }

  async function unbindLink(linkId: string) {
    try {
      await journal.unlinkEntity(linkId)
      notify(t("links.toastUnlinked"))
    } catch (e) {
      notify(String(e))
    }
  }

  useEffect(() => {
    setConfirmDelete(false)
    let cancelled = false
    setLoadingHistory(true)
    void journal
      .journalEntryHistory(entry.id)
      .then((rows) => {
        if (!cancelled) setVersions(rows)
      })
      .catch(() => {
        if (!cancelled) setVersions([entry])
      })
      .finally(() => {
        if (!cancelled) setLoadingHistory(false)
      })
    return () => {
      cancelled = true
    }
  }, [entry.id, entry.revision])

  // Keyboard 4-way matrix D-Pad navigation + Escape back to matrix.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.isComposing ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        journal.entryEditor ||
        journal.dayEditor ||
        document.querySelector('[role="dialog"]')
      ) {
        return
      }
      const target = e.target instanceof Element ? e.target : null
      if (target?.closest("input,textarea,[contenteditable=true],select,.chat")) return

      if (e.key === "ArrowUp" && neighbors.up) {
        e.preventDefault()
        journal.openDetail(neighbors.up)
      } else if (e.key === "ArrowDown" && neighbors.down) {
        e.preventDefault()
        journal.openDetail(neighbors.down)
      } else if (e.key === "ArrowLeft" && neighbors.left) {
        e.preventDefault()
        journal.openDetail(neighbors.left)
      } else if (e.key === "ArrowRight" && neighbors.right) {
        e.preventDefault()
        journal.openDetail(neighbors.right)
      } else if (e.key === "Escape") {
        e.preventDefault()
        journal.backToMatrix()
      }
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [neighbors, journal])

  async function applyVerdict(verdict: ReviewVerdict) {
    if (verdict === "revise") {
      journal.setEntryEditor({
        value: { ...entry, reviewVerdict: "revise" },
        isNew: false,
      })
      return
    }
    const nextStance = verdict === "reopen" ? "watching" : entry.stance
    try {
      await journal.persistEntry({
        ...entry,
        stance: nextStance,
        reviewVerdict: verdict,
      })
      notify(t("journal.detail.verdictSaved", { verdict: t(`journal.verdict.${verdict}`) }))
    } catch (e) {
      notify(String(e))
    }
  }

  async function removeEntry() {
    try {
      await journal.persistEntry(entry, true)
      notify(t("journal.detail.deletedToast", { symbol: entry.symbol, date: entry.sessionDate }))
    } catch (e) {
      notify(String(e))
    }
  }

  const baseGap =
    livePrice && entry.targetBase ? ((livePrice - entry.targetBase) / entry.targetBase) * 100 : null
  const pendingReview = hasPendingReview(entry, today)
  const dateLocale = getResolvedLocale() === "en" ? "en-US" : "zh-CN"

  return (
    <div className="jd-root jd-detail-root">
      <div className="jd-top-chrome">
        {/* Header + Streamlined Inline 4-Way Matrix D-Pad */}
        <header className="jd-header">
          <div className="jd-id-block">
            <Button
              size="small"
              variant="secondary"
              iconLeft={<ArrowLeft size={14} />}
              onClick={journal.backToMatrix}
            >
              {t("journal.detail.backMatrix")}
            </Button>
            <div className="jd-title-meta">
              <div className="jd-title-row">
                <h1>
                  {entry.symbol}
                  {entry.companyName
                    ? ` · ${entry.companyName}`
                    : ticker?.companyName
                      ? ` · ${ticker.companyName}`
                      : ""}
                </h1>
                {entry.sessionDate === latestDateForSymbol && (
                  <span className="jm-pill is-pine">{t("journal.detail.latestRecord")}</span>
                )}
                {pendingReview && (
                  <span className="jm-pill is-bronze">
                    {t("journal.detail.dueReviewBadge", { date: formatShortMonthDay(entry.reviewDate) })}
                  </span>
                )}
                {entry.reviewVerdict && (
                  <span className="jm-pill is-neutral">{t(`journal.verdict.${entry.reviewVerdict}`)}</span>
                )}
              </div>
              <div className="jd-sub-row">
                <span>{t("journal.detail.sessionDate", { date: entry.sessionDate })}</span>
                <span>·</span>
                <span>
                  {t("journal.detail.anchorPrice")} <b>{formatPrice(entry.anchorPrice ?? livePrice)}</b>
                  {entry.anchorChangePct !== null && entry.anchorChangePct !== undefined && (
                    <span className={entry.anchorChangePct >= 0 ? " is-up" : " is-down"}>
                      {" "}
                      ({formatSignedPct(entry.anchorChangePct, 1)})
                    </span>
                  )}
                </span>
                <span>·</span>
                <span>
                  {entry.previousStance ? `${t(`journal.stance.${entry.previousStance}`)} → ` : ""}
                  <b className={`jm-stance-txt-${entry.stance}`}>{t(`journal.stance.${entry.stance}`)}</b>
                </span>
              </div>
            </div>
          </div>

          {/* Signature 4-Way Matrix D-Pad (inline, zero bulky card frame) */}
          <div className="jd-dpad-box">
            <div className="jd-dpad-hints">
              <div>
                {t("journal.detail.dpadVertical", { symbol: entry.symbol })}
                {(neighbors.up || neighbors.down) && (
                  <span>
                    {" "}
                    ({neighbors.up ? formatShortMonthDay(neighbors.up.sessionDate) : "—"} /{" "}
                    {neighbors.down ? formatShortMonthDay(neighbors.down.sessionDate) : "—"})
                  </span>
                )}
              </div>
              <div>
                {t("journal.detail.dpadHorizontal")}
                {(neighbors.left || neighbors.right) && (
                  <span>
                    {" "}
                    ({neighbors.left?.symbol ?? "—"} / {neighbors.right?.symbol ?? "—"})
                  </span>
                )}
              </div>
            </div>
            <div className="jd-dpad" role="group" aria-label={t("journal.detail.dpadAria")}>
              <button
                type="button"
                className="jd-dpad-btn is-up-btn"
                disabled={!neighbors.up}
                title={
                  neighbors.up
                    ? t("journal.detail.dpadUp", { date: neighbors.up.sessionDate })
                    : t("journal.detail.dpadUpNone")
                }
                aria-label={t("journal.detail.dpadUpAria")}
                onClick={() => neighbors.up && journal.openDetail(neighbors.up)}
              >
                <ArrowUp size={13} />
              </button>
              <button
                type="button"
                className="jd-dpad-btn is-left-btn"
                disabled={!neighbors.left}
                title={
                  neighbors.left
                    ? t("journal.detail.dpadLeft", { symbol: neighbors.left.symbol })
                    : t("journal.detail.dpadLeftNone")
                }
                aria-label={t("journal.detail.dpadLeftAria")}
                onClick={() => neighbors.left && journal.openDetail(neighbors.left)}
              >
                <ArrowLeft size={13} />
              </button>
              <button
                type="button"
                className="jd-dpad-btn is-down-btn"
                disabled={!neighbors.down}
                title={
                  neighbors.down
                    ? t("journal.detail.dpadDown", { date: neighbors.down.sessionDate })
                    : t("journal.detail.dpadDownNone")
                }
                aria-label={t("journal.detail.dpadDownAria")}
                onClick={() => neighbors.down && journal.openDetail(neighbors.down)}
              >
                <ArrowDown size={13} />
              </button>
              <button
                type="button"
                className="jd-dpad-btn is-right-btn"
                disabled={!neighbors.right}
                title={
                  neighbors.right
                    ? t("journal.detail.dpadRight", { symbol: neighbors.right.symbol })
                    : t("journal.detail.dpadRightNone")
                }
                aria-label={t("journal.detail.dpadRightAria")}
                onClick={() => neighbors.right && journal.openDetail(neighbors.right)}
              >
                <ArrowRight size={13} />
              </button>
            </div>
          </div>
        </header>

        {/* Inner Tabs + Actions (unified .wp-bar + .wp-tab) */}
        <div className="wp-bar">
          <div className="wp-bar-left" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "summary"}
              className={"wp-tab" + (tab === "summary" ? " is-active" : "")}
              onClick={() => setTab("summary")}
            >
              {t("journal.detail.tabSummary")}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "history"}
              className={"wp-tab" + (tab === "history" ? " is-active" : "")}
              onClick={() => setTab("history")}
            >
              {t("journal.detail.tabHistory")} <span>{versions.length || entry.revision}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "methods"}
              className={"wp-tab" + (tab === "methods" ? " is-active" : "")}
              onClick={() => setTab("methods")}
            >
              {t("journal.detail.tabMethods")} <span>{entryMethodLinks.length + relatedMethods.length}</span>
            </button>
          </div>

          <div className="wp-actions">
            <Button
              size="small"
              variant="secondary"
              iconLeft={<Pencil size={13} />}
              onClick={() => journal.setEntryEditor({ value: { ...entry }, isNew: false })}
            >
              {t("journal.detail.editFields")}
            </Button>
            <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
              {t("journal.detail.askBear")}
            </Button>
          </div>
        </div>
      </div>

      {/* Scrollable Detail Content ordered by Apple HIG visual hierarchy */}
      <div className="jd-scroll">
        {tab === "summary" && (
          <>
            {/* Group 1 (Hero): Promoted Flat 2D Target Trajectory & 3-Tier Range */}
            <section className="jd-card jd-hero-card">
              <div className="jd-card-head">
                <div className="jd-review-title">
                  <h2>{t("journal.detail.reviewCardHeading")}</h2>
                  <span className="secondary">
                    PE {formatRatio(ticker?.pe)} · Fwd PE {formatRatio(ticker?.forwardPe)}
                    {symbolHistory.length >= 2 &&
                      ` · ${t("journal.detail.sessionsCount", { count: symbolHistory.length })}`}
                  </span>
                </div>
                {livePrice !== null && (
                  <span className={"jm-pill " + ((baseGap ?? 0) < 0 ? "is-alert" : "is-pine")}>
                    {t("journal.detail.livePrice", { price: formatPrice(livePrice) })}
                    {baseGap !== null &&
                      ` · ${baseGap < 0 ? t("journal.detail.belowBase") : t("journal.detail.aboveBase")} BASE ${formatSignedPct(baseGap, 1)}`}
                  </span>
                )}
              </div>

              <PriceTargetChart
                entry={entry}
                history={symbolHistory}
                livePrice={livePrice}
                onSelectEntry={journal.openDetail}
              />

              {(realization || holding || hasSyncedPortfolio) && (
                <div className="jd-realization-strip">
                  <div className="jd-real-col">
                    <span className="jd-real-k">{t("journal.detail.realizationPrice")}</span>
                    <span className="jd-real-v">
                      {realization?.status === "matured" && realization.realizedDate ? (
                        realization.realizedReturnPct !== null &&
                        realization.realizedReturnPct !== undefined ? (
                          t("journal.detail.realizationMatured", {
                            date: realization.realizedDate,
                            price: formatPrice(realization.realizedPrice),
                            ret: formatSignedPct(realization.realizedReturnPct, 1),
                            tier: realization.nearestTier
                              ? t(`journal.tier.${realization.nearestTier}`)
                              : "—",
                          })
                        ) : (
                          t("journal.detail.realizationMaturedNoRet", {
                            date: realization.realizedDate,
                            price: formatPrice(realization.realizedPrice),
                            tier: realization.nearestTier
                              ? t(`journal.tier.${realization.nearestTier}`)
                              : "—",
                          })
                        )
                      ) : realization?.status === "missing_price" ? (
                        <span className="jd-real-missing-inline">
                          <span>
                            {t("journal.detail.realizationMissing", { date: realization.targetDate })}
                          </span>
                          <Button
                            size="extra-small"
                            variant="secondary"
                            disabled={journal.busy}
                            iconLeft={<RefreshCw size={11} />}
                            onClick={() => void journal.refreshQuotesNow([entry.symbol])}
                          >
                            {t("journal.detail.refreshQuotes")}
                          </Button>
                        </span>
                      ) : realization?.status === "pending" ? (
                        t("journal.detail.realizationPending", {
                          date: realization.targetDate,
                          days: Math.max(0, realization.daysRemaining ?? 0),
                        })
                      ) : (
                        t("journal.detail.realizationNoHorizon", { price: formatPrice(livePrice) })
                      )}
                    </span>
                  </div>

                  <div className="jd-real-col">
                    <span className="jd-real-k">{t("journal.detail.realizationPremise")}</span>
                    <span className="jd-real-v">
                      {entry.reviewVerdict
                        ? t(`journal.verdict.${entry.reviewVerdict}`)
                        : t("journal.detail.premisePending")}
                      {entry.invalidation ? ` · ${entry.invalidation}` : ""}
                    </span>
                  </div>

                  <div className="jd-real-col">
                    <span className="jd-real-k">{t("journal.detail.realizationPosition")}</span>
                    <span className="jd-real-v">
                      {holding
                        ? journal.hideWeight
                          ? t("journal.detail.positionSyncedHidden", {
                              broker: brokerDisplayName(holding.broker),
                              date: holding.asOf,
                            })
                          : t("journal.detail.positionSynced", {
                              qty: formatPortfolioQty(holding.quantity),
                              weight:
                                holding.weightPct !== null && holding.weightPct !== undefined
                                  ? `${holding.weightPct.toFixed(1)}%`
                                  : "—",
                              pnl: formatSignedPct(holding.unrealizedPnlPct, 1),
                              broker: brokerDisplayName(holding.broker),
                              date: holding.asOf,
                            })
                        : hasSyncedPortfolio
                          ? t("journal.detail.positionZero")
                          : t("journal.detail.positionUnsynced")}
                    </span>
                  </div>
                </div>
              )}
            </section>

            {/* Group 2 (Core Reading Sheet): Thesis + Borderless History/Invalidation Split */}
            <section className="jd-card">
              <div className="jd-card-head">
                <h2>{t("journal.detail.thesisHeading")}</h2>
                <div className="jd-head-pills">
                  <span className={`jm-pill jm-stance-${entry.stance}`}>
                    {t(`journal.stance.${entry.stance}`)}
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
                  {entry.conviction && (
                    <span className="jm-pill is-neutral">{t(`journal.conviction.${entry.conviction}`)}</span>
                  )}
                </div>
              </div>

              <p className="jd-prose">{entry.analysis || entry.summary}</p>
              {entry.analysis && entry.summary && entry.analysis !== entry.summary && (
                <div className="jd-summary-quote">
                  {t("journal.detail.coreConclusion", { text: entry.summary })}
                </div>
              )}

              <div className="jd-context-grid">
                <div className="jd-ctx-col">
                  <div className="jd-sub-head">
                    <span>
                      <History size={13} /> {t("journal.detail.historyCompare")}
                      {prevSession ? ` (vs ${formatShortMonthDay(prevSession.sessionDate)})` : ""}
                    </span>
                  </div>
                  <p>
                    {prevSession
                      ? t("journal.detail.historyCompareText", {
                          date: prevSession.sessionDate,
                          price: formatPrice(prevSession.anchorPrice),
                          stance: t(`journal.stance.${prevSession.stance}`),
                          summary: prevSession.summary,
                        })
                      : t("journal.detail.firstRecord")}
                  </p>
                </div>

                <div className="jd-ctx-col is-alert">
                  <div className="jd-sub-head">
                    <span>
                      <ShieldAlert size={13} /> {t("journal.detail.invalidationHeading")}
                    </span>
                    {entry.reviewDate && (
                      <span className="jm-pill is-bronze">
                        {t("journal.detail.verifyOnDate", { date: formatShortMonthDay(entry.reviewDate) })}
                      </span>
                    )}
                  </div>
                  <p>{entry.invalidation || entry.reviewNote || t("journal.detail.invalidationEmpty")}</p>
                </div>
              </div>
            </section>

            {/* Group 2.5 (Structured Claims): Distribution Scenarios, Conditions & Arguments */}
            {(entry.claims?.length ?? 0) > 0 && (
              <section className="jd-card">
                <div className="jd-card-head">
                  <div className="jd-review-title">
                    <h2>{t("journal.claims.heading")}</h2>
                    <span className="secondary">
                      {t("journal.claims.count", { count: entry.claims.length })}
                    </span>
                  </div>
                </div>
                <div className="jd-claims-list">
                  {entry.claims.map((claim) => {
                    if (claim.kind === "distribution") {
                      const cReal = realization?.claimRealizations?.find((r) => r.claimId === claim.id)
                      return (
                        <article key={claim.id} className="jd-claim-card">
                          <div className="jd-claim-head">
                            <span className="jm-pill is-pine">{t("journal.claims.kind.distribution")}</span>
                            <b>{claim.metric}</b>
                            {claim.role && <span className="secondary">· {claim.role}</span>}
                            {claim.targetDate && (
                              <span className="secondary">
                                · {claim.targetDate} ({t(`journal.horizonUnit.${claim.horizonUnit}`)})
                              </span>
                            )}
                            {cReal?.status === "matured" && cReal.nearestOutcome && (
                              <span className="jm-pill is-pine">
                                {t("journal.claims.realizedOutcome", {
                                  outcome: cReal.nearestOutcome,
                                  price: formatPrice(cReal.realizedValue),
                                })}
                              </span>
                            )}
                          </div>
                          <div className="jd-claim-outcomes">
                            {claim.outcomes.map((o) => (
                              <div key={o.label} className="jd-outcome-pill">
                                <span>{o.label}</span>
                                <b>
                                  {claim.metric.toLowerCase().includes("price")
                                    ? formatTargetPrice(o.value)
                                    : o.value}
                                </b>
                                {o.probabilityPct !== null && o.probabilityPct !== undefined && (
                                  <em>{o.probabilityPct}%</em>
                                )}
                                {o.assumptions.length > 0 && (
                                  <small className="secondary">{o.assumptions.join(" / ")}</small>
                                )}
                              </div>
                            ))}
                          </div>
                        </article>
                      )
                    }
                    if (claim.kind === "condition") {
                      return (
                        <article key={claim.id} className="jd-claim-card">
                          <div className="jd-claim-head">
                            <span className="jm-pill is-bronze">
                              {t(`journal.claims.conditionRole.${claim.role}`)}
                            </span>
                            <span className="jm-pill is-neutral">
                              {t(`journal.claims.conditionStatus.${claim.status}`)}
                            </span>
                            {claim.metric &&
                              claim.op &&
                              claim.threshold !== null &&
                              claim.threshold !== undefined && (
                                <code>
                                  {claim.metric} {claim.op} {claim.threshold}
                                </code>
                              )}
                            {claim.validUntil && (
                              <span className="secondary">
                                {t("journal.claims.validUntil", { date: claim.validUntil })}
                              </span>
                            )}
                            {claim.fillProbabilityPct !== null && claim.fillProbabilityPct !== undefined && (
                              <span className="secondary">
                                {t("journal.claims.fillProb", { pct: claim.fillProbabilityPct })}
                              </span>
                            )}
                          </div>
                          <p className="jd-claim-body">{claim.statement}</p>
                        </article>
                      )
                    }
                    return (
                      <article key={claim.id} className="jd-claim-card">
                        <div className="jd-claim-head">
                          <span
                            className={
                              "jm-pill " +
                              (claim.side === "bull"
                                ? "is-pine"
                                : claim.side === "bear" || claim.side === "dissent"
                                  ? "is-bronze"
                                  : "is-neutral")
                            }
                          >
                            {t(`journal.claims.argumentSide.${claim.side}`)}
                          </span>
                          <span className="secondary">{t(`journal.claims.author.${claim.author}`)}</span>
                          {claim.pricedIn && (
                            <span className="jm-pill is-neutral">
                              {t(`journal.claims.pricedIn.${claim.pricedIn}`)}
                            </span>
                          )}
                          {claim.sourceUrl && (
                            <button
                              type="button"
                              className="jd-link-url"
                              onClick={() => void openExternalUrl(claim.sourceUrl)}
                            >
                              <ExternalLink size={11} /> {t("artifact.financialsSource")}
                            </button>
                          )}
                        </div>
                        <p className="jd-claim-body">{claim.statement}</p>
                      </article>
                    )
                  })}
                </div>
              </section>
            )}

            {/* Group 3 (Catalysts): Clean Flat Hairline List */}
            <section className="jd-card">
              <div className="jd-card-head">
                <div className="jd-review-title">
                  <h2>
                    <Calendar size={14} className="jd-bronze-ico" /> {t("journal.detail.catalystsHeading")}
                  </h2>
                  <span className="secondary">{t("journal.detail.catalystsSub")}</span>
                </div>
                <Button
                  size="small"
                  variant="tertiary"
                  onClick={() => journal.setEntryEditor({ value: { ...entry }, isNew: false })}
                >
                  {t("journal.detail.addCatalyst")}
                </Button>
              </div>

              {entry.catalysts.length === 0 ? (
                <p className="secondary">{t("journal.detail.catalystsEmpty")}</p>
              ) : (
                <div className="jd-catalyst-list">
                  {entry.catalysts.map((c, idx) => {
                    const diff = c.date ? daysUntil(c.date, today) : null
                    const isUpcoming = c.kind === "upcoming"
                    return (
                      <div key={`${c.title}-${idx}`} className="jd-catalyst-row">
                        <div className="jd-catalyst-left">
                          <span
                            className={"jd-catalyst-dot" + (isUpcoming ? "" : " is-past")}
                            aria-hidden="true"
                          />
                          <div className="jd-catalyst-main">
                            <span className="jd-catalyst-title">{c.title}</span>
                            <span className="jd-catalyst-meta">
                              {c.publishedDate && (
                                <span>
                                  {t("journal.detail.publishDate")} {c.publishedDate}
                                </span>
                              )}
                              {c.publishedDate && c.date && <span>·</span>}
                              {c.date && (
                                <span>
                                  {isUpcoming
                                    ? t("journal.detail.eventDate")
                                    : t("journal.detail.publishDate")}{" "}
                                  {c.date}
                                </span>
                              )}
                              {(c.date || c.publishedDate) && c.note && <span>·</span>}
                              {c.note && <span>{c.note}</span>}
                              {c.sourceUrl && (
                                <>
                                  <span>·</span>
                                  <button
                                    type="button"
                                    className="jd-link-url"
                                    onClick={() => void openExternalUrl(c.sourceUrl)}
                                  >
                                    <ExternalLink size={11} /> {t("artifact.financialsSource")}
                                  </button>
                                </>
                              )}
                            </span>
                          </div>
                        </div>
                        <span className={"jm-pill " + (isUpcoming ? "is-bronze" : "is-neutral")}>
                          {isUpcoming
                            ? diff !== null && diff > 0
                              ? t("journal.detail.daysLater", { days: diff })
                              : diff === 0
                                ? t("journal.detail.today")
                                : t("journal.detail.tbd")
                            : t("journal.detail.occurred")}
                        </span>
                      </div>
                    )
                  })}
                </div>
              )}
            </section>
          </>
        )}

        {tab === "history" && (
          <section className="jd-card">
            <div className="jd-card-head">
              <h2>{t("journal.detail.historyHeading")}</h2>
              {confirmDelete ? (
                <div className="jd-head-pills">
                  <Button size="small" variant="tertiary" onClick={() => setConfirmDelete(false)}>
                    {t("common.cancel")}
                  </Button>
                  <Button
                    size="small"
                    buttonType="destructive"
                    disabled={journal.busy}
                    onClick={() => void removeEntry()}
                  >
                    {t("journal.detail.confirmDeleteRecord")}
                  </Button>
                </div>
              ) : (
                <Button
                  size="small"
                  variant="tertiary"
                  iconLeft={<Trash2 size={13} />}
                  onClick={() => setConfirmDelete(true)}
                >
                  {t("journal.detail.deleteRecord")}
                </Button>
              )}
            </div>

            {loadingHistory ? (
              <LoadingPanel label={t("journal.detail.loadingHistory")} />
            ) : (
              <div className="jd-history-list">
                {versions.map((v) => (
                  <article key={v.revision} className="jd-history-item">
                    <div className="jd-history-head">
                      <span className="jm-pill is-pine">v{v.revision}</span>
                      <span className={`jm-pill jm-stance-${v.stance}`}>
                        {t(`journal.stance.${v.stance}`)}
                      </span>
                      {v.reviewVerdict && (
                        <span className="jm-pill is-neutral">{t(`journal.verdict.${v.reviewVerdict}`)}</span>
                      )}
                      <span className="secondary">
                        {v.targetBear || v.targetBase || v.targetBull
                          ? t("journal.detail.targetsSummary", {
                              bear: formatTargetPrice(v.targetBear),
                              base: formatTargetPrice(v.targetBase),
                              bull: formatTargetPrice(v.targetBull),
                            })
                          : t("journal.detail.noTargets")}
                      </span>
                      <span className="jd-history-time">
                        {v.updatedAt ? new Date(v.updatedAt).toLocaleString(dateLocale) : ""}
                      </span>
                    </div>
                    <p className="jd-prose">{v.summary}</p>
                    {v.analysis && v.analysis !== v.summary && <p className="secondary">{v.analysis}</p>}
                    {v.invalidation && (
                      <p className="jd-history-inv">{t("artifact.invalidation", { text: v.invalidation })}</p>
                    )}
                  </article>
                ))}
              </div>
            )}
          </section>
        )}

        {tab === "methods" && (
          <section className="jd-card">
            <div className="jd-card-head">
              <h2>
                <BookOpen size={14} /> {t("journal.detail.methodsHeading")}
              </h2>
              <Button size="small" variant="secondary" onClick={() => openMethods()}>
                {t("journal.detail.manageMethods")}
              </Button>
            </div>

            {entryMethodLinks.length > 0 && (
              <div className="jd-linked-block">
                <h3 className="jd-sub-heading">
                  <Link2 size={13} /> {t("links.pinnedMethodsHeading", { count: entryMethodLinks.length })}
                </h3>
                <div className="jd-methods-list">
                  {entryMethodLinks.map((link) => {
                    const methodId = link.toKind === "method" ? link.toId : link.fromId
                    const methodRev = link.toKind === "method" ? link.toRev : link.fromRev
                    const method = methodsById.get(methodId)
                    return (
                      <div key={link.id} className="jd-method-item is-linked">
                        <div className="jd-method-top">
                          <b onClick={() => method && openMethods(method.id)}>
                            {method?.title ?? methodId}
                            {methodRev > 0 ? ` (v${methodRev})` : ""}
                          </b>
                          <div className="jd-head-pills">
                            <span
                              className={
                                "jm-pill " +
                                (link.relation === "refutes" || link.relation === "ignores_method"
                                  ? "is-bronze"
                                  : "is-pine")
                              }
                            >
                              {t(`links.relation.${link.relation}`)}
                            </span>
                            <Button
                              size="extra-small"
                              variant="tertiary"
                              disabled={journal.busy}
                              iconLeft={<Unlink size={11} />}
                              onClick={() => void unbindLink(link.id)}
                            >
                              {t("links.unlink")}
                            </Button>
                          </div>
                        </div>
                        {link.note && <p>{link.note}</p>}
                        {method && !link.note && <p>{method.body}</p>}
                      </div>
                    )
                  })}
                </div>
              </div>
            )}

            {relatedMethods.length === 0 && entryMethodLinks.length === 0 ? (
              <p className="secondary">{t("journal.detail.methodsEmpty")}</p>
            ) : (
              relatedMethods.length > 0 && (
                <div className="jd-linked-block">
                  {entryMethodLinks.length > 0 && (
                    <h3 className="jd-sub-heading">{t("links.suggestedMethodsHeading")}</h3>
                  )}
                  <div className="jd-methods-list">
                    {relatedMethods.map((m) => (
                      <div key={m.id} className="jd-method-item">
                        <div className="jd-method-top">
                          <b onClick={() => openMethods(m.id)}>{m.title}</b>
                          <div className="jd-head-pills">
                            <span className="jm-pill is-neutral">{t(`methods.kind.${m.kind}`)}</span>
                            <Button
                              size="extra-small"
                              variant="secondary"
                              disabled={journal.busy}
                              onClick={() => void bindMethod(m, "applies_method")}
                            >
                              {t("links.relation.applies_method")}
                            </Button>
                            <Button
                              size="extra-small"
                              variant="tertiary"
                              disabled={journal.busy}
                              onClick={() => void bindMethod(m, "refutes")}
                            >
                              {t("links.relation.refutes")}
                            </Button>
                          </div>
                        </div>
                        <p onClick={() => openMethods(m.id)}>{m.body}</p>
                        {m.scope && (
                          <span className="secondary">{t("artifact.scope", { scope: m.scope })}</span>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              )
            )}
          </section>
        )}
      </div>

      {/* Pinned Non-Clipping Review Verdict Footer */}
      {tab === "summary" && (
        <footer className="jd-verdict-footer">
          <span className="secondary">{t("journal.detail.verdictNote", { next: entry.revision + 1 })}</span>
          <div className="jd-verdict-btns">
            <Button
              size="small"
              variant="secondary"
              disabled={journal.busy}
              onClick={() => void applyVerdict("defer")}
            >
              {t("journal.verdict.defer")}
            </Button>
            {entry.stance === "abandoned" && (
              <Button
                size="small"
                variant="secondary"
                disabled={journal.busy}
                onClick={() => void applyVerdict("reopen")}
              >
                {t("journal.verdict.reopen")}
              </Button>
            )}
            <Button
              size="small"
              variant="secondary"
              disabled={journal.busy}
              onClick={() => void applyVerdict("revise")}
            >
              {t("journal.verdict.revise")}
            </Button>
            <Button size="small" disabled={journal.busy} onClick={() => void applyVerdict("keep")}>
              {t("journal.detail.keepStance", { stance: t(`journal.stance.${entry.stance}`) })}
            </Button>
          </div>
        </footer>
      )}
    </div>
  )
}
