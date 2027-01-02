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
import { MarkdownText } from "../../components/MarkdownText"
import { MetricTerm } from "../../components/MetricTerm"
import { getResolvedLocale } from "../../lib/i18n"
import { openExternalUrl } from "../../lib/ipc"
import { listMethods } from "../../lib/ipc/methods"
import { formatPortfolioQty } from "../assistant/portfolioSync"
import { brokerDisplayName } from "../settings/brokerages"
import type { Method } from "../methods/methods"
import {
  addDaysIso,
  canonicalJournalSymbol,
  daysUntil,
  dpadNeighbors,
  formatPrice,
  formatRatio,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  isReviewDateDueForCompletion,
  pinnedMethodKey,
  previousEntryFor,
  resolveLinkedMethod,
  targetDeltasForEntry,
  type JournalEntry,
  type LinkRelation,
  type ReviewVerdict,
} from "./index"
import { JournalClaimsSection } from "./JournalClaimsSection"
import { PriceTargetChart } from "./PriceTargetChart"
import { formatStalenessReasonLabel } from "./ResearchRunModal"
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
  const [deferOpen, setDeferOpen] = useState(false)
  const [deferDate, setDeferDate] = useState("")
  const [deferError, setDeferError] = useState("")
  const [pinnedMethodRevisions, setPinnedMethodRevisions] = useState<Record<string, Method | null>>({})

  const ticker = journal.bundle.tickers.find((t) => t.symbol === entry.symbol)
  const canonicalSym = canonicalJournalSymbol(entry.symbol)
  const holding = (journal.bundle.holdings ?? []).find(
    (h) => canonicalJournalSymbol(h.symbol) === canonicalSym,
  )
  const historicalHolding = journal.bundle.historicalHoldings?.[entry.id]
  const hasSyncedPortfolio = (journal.bundle.holdings ?? []).length > 0 || Boolean(historicalHolding)
  const realization = journal.bundle.realizations?.[entry.id]
  const quote = journal.quotes[entry.symbol] ?? null
  const livePrice = quote?.close ?? null
  const liveAsOf = quote?.asOf ?? ""
  const anchorPrice = entry.anchorPrice ?? null
  const today = journal.matrix.asOfDate

  const neighbors = useMemo(
    () => dpadNeighbors(journal.displayMatrix, entry.symbol, entry.sessionDate),
    [journal.displayMatrix, entry.symbol, entry.sessionDate],
  )

  const prevSession = useMemo(
    () => previousEntryFor(journal.bundle.entries, entry),
    [journal.bundle.entries, entry],
  )
  const targetDeltas = useMemo(
    () =>
      targetDeltasForEntry(entry, prevSession, journal.bundle.realizations, journal.bundle.comparabilityKeys),
    [entry, prevSession, journal.bundle.realizations, journal.bundle.comparabilityKeys],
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

  // Fetch exact historical method revisions when a link pins a non-latest revision so we never
  // mislabel edited method content under an older revision badge.
  useEffect(() => {
    const neededByMethod = new Map<string, Set<number>>()
    for (const link of entryMethodLinks) {
      const methodId = link.toKind === "method" ? link.toId : link.fromId
      const methodRev = link.toKind === "method" ? link.toRev : link.fromRev
      if (methodRev <= 0) continue
      const current = methodsById.get(methodId)
      if (current && current.revision === methodRev) continue
      if (Object.hasOwn(pinnedMethodRevisions, pinnedMethodKey(methodId, methodRev))) continue
      let revs = neededByMethod.get(methodId)
      if (!revs) {
        revs = new Set<number>()
        neededByMethod.set(methodId, revs)
      }
      revs.add(methodRev)
    }
    if (neededByMethod.size === 0) return
    let cancelled = false
    void Promise.all(
      Array.from(neededByMethod.entries()).map(async ([methodId, revs]) => {
        const history = await listMethods(methodId).catch(() => [] as Method[])
        return [methodId, revs, history] as const
      }),
    ).then((results) => {
      if (cancelled) return
      setPinnedMethodRevisions((prev) => {
        const next = { ...prev }
        for (const [methodId, revs, history] of results) {
          for (const rev of revs) {
            next[pinnedMethodKey(methodId, rev)] = history.find((m) => m.revision === rev) ?? null
          }
        }
        return next
      })
    })
    return () => {
      cancelled = true
    }
  }, [entryMethodLinks, methodsById, pinnedMethodRevisions])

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
    setDeferOpen(false)
    setDeferDate("")
    setDeferError("")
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
        journal.backFromDetail()
      }
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [neighbors, journal])

  async function applyVerdict(verdict: ReviewVerdict) {
    if (verdict === "defer") {
      setDeferOpen(true)
      setDeferError("")
      setDeferDate(entry.reviewDate && entry.reviewDate > today ? entry.reviewDate : "")
      return
    }
    const nextReviewDate = isReviewDateDueForCompletion(entry.reviewDate, today) ? "" : entry.reviewDate
    if (verdict === "revise") {
      journal.setEntryEditor({
        value: { ...entry, reviewVerdict: "revise", reviewDate: nextReviewDate },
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
        reviewDate: nextReviewDate,
      })
      notify(t("journal.detail.verdictSaved", { verdict: t(`journal.verdict.${verdict}`) }))
    } catch (e) {
      notify(String(e))
    }
  }

  async function confirmDefer() {
    const trimmed = deferDate.trim()
    if (!trimmed || trimmed <= today) {
      setDeferError(t("journal.detail.deferFutureRequired", { today }))
      return
    }
    setDeferError("")
    try {
      await journal.persistEntry({
        ...entry,
        reviewVerdict: "defer",
        reviewDate: trimmed,
      })
      setDeferOpen(false)
      notify(t("journal.detail.verdictSaved", { verdict: t("journal.verdict.defer") }))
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
    livePrice !== null && livePrice > 0 && entry.targetBase
      ? ((livePrice - entry.targetBase) / entry.targetBase) * 100
      : null
  const isLatestForSymbol = entry.sessionDate === latestDateForSymbol
  const pendingReview = journal.matrix.latestDueIds.has(entry.id)
  const staleInfo = journal.bundle.staleEntries?.[entry.id]
  const returnToTimeline = journal.view.mode === "detail" && journal.view.returnTo?.mode === "timeline"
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
              onClick={journal.backFromDetail}
            >
              {returnToTimeline ? t("journal.detail.backTimeline") : t("journal.detail.backMatrix")}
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
                {isLatestForSymbol && (
                  <span className="jm-pill is-pine">{t("journal.detail.latestRecord")}</span>
                )}
                {pendingReview && (
                  <span className="jm-pill is-bronze">
                    {entry.reviewDate
                      ? t("journal.detail.dueReviewBadge", { date: formatShortMonthDay(entry.reviewDate) })
                      : t("journal.detail.dueReviewBadgeNoDate")}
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
                  {t("journal.detail.anchorPrice")} <b>{formatPrice(anchorPrice)}</b>
                  {entry.anchorChangePct !== null && entry.anchorChangePct !== undefined && (
                    <span className={entry.anchorChangePct >= 0 ? " is-up" : " is-down"}>
                      {" "}
                      ({formatSignedPct(entry.anchorChangePct, 1)})
                    </span>
                  )}
                  {entry.anchorObservedAt && (
                    <span className="secondary">
                      {" "}
                      · {t("journal.detail.anchorObservedAt", { at: entry.anchorObservedAt })}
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
              {(
                [
                  ["up", "Up", ArrowUp],
                  ["left", "Left", ArrowLeft],
                  ["down", "Down", ArrowDown],
                  ["right", "Right", ArrowRight],
                ] as const
              ).map(([dir, cap, Icon]) => {
                const target = neighbors[dir]
                return (
                  <button
                    key={dir}
                    type="button"
                    className={`jd-dpad-btn is-${dir}-btn`}
                    disabled={!target}
                    title={
                      target
                        ? t(`journal.detail.dpad${cap}`, {
                            date: target.sessionDate,
                            symbol: target.symbol,
                          })
                        : t(`journal.detail.dpad${cap}None`)
                    }
                    aria-label={t(`journal.detail.dpad${cap}Aria`)}
                    onClick={() => target && journal.openDetail(target)}
                  >
                    <Icon size={13} />
                  </button>
                )
              })}
            </div>
          </div>
        </header>

        {/* Inner Tabs + Actions (unified .wp-bar.is-section-tabs) */}
        <div className="wp-bar is-section-tabs">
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
              {t("journal.detail.tabMethods")}
              {entryMethodLinks.length + relatedMethods.length > 0 && (
                <span>{entryMethodLinks.length + relatedMethods.length}</span>
              )}
            </button>
          </div>

          <div className="wp-actions">
            <Button
              size="small"
              variant="tertiary"
              iconLeft={<History size={13} />}
              onClick={() => journal.openTimeline(entry.symbol)}
            >
              {t("journal.timeline.openShort")}
            </Button>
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
        {staleInfo && tab === "summary" && (
          <div className="jd-stale-banner" role="status">
            <strong>{t("journal.stale.detailHeading")}</strong>
            <div className="jd-stale-reasons">
              {staleInfo.reasons.map((r) => (
                <span key={r} className="jm-pill is-bronze">
                  {formatStalenessReasonLabel(r, staleInfo, (k, o) => String(t(k as never, o as never)))}
                </span>
              ))}
            </div>
          </div>
        )}
        {tab === "summary" && (
          <>
            {/* Group 1 (Hero): Promoted Flat 2D Target Trajectory & 3-Tier Range */}
            <section className="jd-card jd-hero-card">
              <div className="jd-card-head">
                <div className="jd-review-title">
                  <h2>{t("journal.detail.reviewCardHeading")}</h2>
                  <span className="secondary">
                    <MetricTerm term="pe">PE</MetricTerm> {formatRatio(ticker?.pe)} ·{" "}
                    <MetricTerm term="forwardPe">Fwd PE</MetricTerm> {formatRatio(ticker?.forwardPe)}
                    {symbolHistory.length >= 2 &&
                      ` · ${t("journal.detail.sessionsCount", { count: symbolHistory.length })}`}
                  </span>
                </div>
                {livePrice !== null ? (
                  <span className={"jm-pill " + ((baseGap ?? 0) < 0 ? "is-alert" : "is-pine")}>
                    {liveAsOf
                      ? t("journal.detail.liveClose", { price: formatPrice(livePrice), date: liveAsOf })
                      : t("journal.detail.livePrice", { price: formatPrice(livePrice) })}
                    {baseGap !== null &&
                      ` · ${
                        baseGap < 0
                          ? t("journal.detail.belowBase", { pct: formatSignedPct(baseGap, 1) })
                          : t("journal.detail.aboveBase", { pct: formatSignedPct(baseGap, 1) })
                      }`}
                  </span>
                ) : (
                  <span className="jm-pill is-neutral">{t("journal.detail.livePriceMissing")}</span>
                )}
              </div>

              <PriceTargetChart
                entry={entry}
                history={symbolHistory}
                livePrice={livePrice}
                liveDate={liveAsOf}
                deltas={targetDeltas}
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
                      ) : realization?.status === "pending" && Boolean(realization.targetDate) ? (
                        t("journal.detail.realizationPending", {
                          date: realization.targetDate,
                          days: Math.max(0, realization.daysRemaining ?? 0),
                        })
                      ) : livePrice !== null ? (
                        t("journal.detail.realizationNoHorizon", {
                          price: liveAsOf
                            ? `${formatPrice(livePrice)} (${liveAsOf})`
                            : formatPrice(livePrice),
                        })
                      ) : (
                        t("journal.detail.realizationNoHorizonMissing")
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
                    <span className="jd-real-k">
                      {historicalHolding
                        ? t("journal.detail.realizationPositionHistorical")
                        : t("journal.detail.realizationPosition")}
                    </span>
                    <span className="jd-real-v">
                      {historicalHolding ? (
                        <>
                          {(() => {
                            const histDateLabel =
                              historicalHolding.earliestAsOf &&
                              historicalHolding.earliestAsOf !== historicalHolding.asOf
                                ? `${historicalHolding.earliestAsOf}~${historicalHolding.asOf}`
                                : historicalHolding.asOf
                            return historicalHolding.status === "held"
                              ? journal.hideWeight
                                ? t("journal.detail.positionHistHeldHidden", {
                                    broker: brokerDisplayName(historicalHolding.broker),
                                    date: histDateLabel,
                                  })
                                : t("journal.detail.positionHistHeld", {
                                    qty: formatPortfolioQty(historicalHolding.quantity ?? 0),
                                    weight:
                                      historicalHolding.weightPct !== null &&
                                      historicalHolding.weightPct !== undefined
                                        ? `${historicalHolding.weightPct.toFixed(1)}%`
                                        : "—",
                                    pnl: formatSignedPct(historicalHolding.unrealizedPnlPct, 1),
                                    broker: brokerDisplayName(historicalHolding.broker),
                                    date: histDateLabel,
                                  })
                              : historicalHolding.status === "cleared"
                                ? t("journal.detail.positionHistCleared", {
                                    broker: brokerDisplayName(historicalHolding.broker),
                                    date: histDateLabel,
                                  })
                                : t("journal.detail.positionHistNotHeld", {
                                    broker: brokerDisplayName(historicalHolding.broker),
                                    date: histDateLabel,
                                  })
                          })()}
                          {historicalHolding.coverage === "partial" && (
                            <span className="jd-real-sub">
                              {" · "}
                              {t("journal.detail.positionHistPartial", {
                                covered: historicalHolding.coveredAccounts,
                                total: historicalHolding.totalAccounts,
                              })}
                            </span>
                          )}
                          {holding &&
                            (historicalHolding.status !== "held" ||
                              holding.asOf !== historicalHolding.asOf) && (
                              <span className="jd-real-sub">
                                {" · "}
                                {journal.hideWeight
                                  ? t("journal.detail.positionNowHeldHidden", { date: holding.asOf })
                                  : t("journal.detail.positionNowHeld", {
                                      qty: formatPortfolioQty(holding.quantity),
                                      weight:
                                        holding.weightPct !== null && holding.weightPct !== undefined
                                          ? `${holding.weightPct.toFixed(1)}%`
                                          : "—",
                                      date: holding.asOf,
                                    })}
                              </span>
                            )}
                          {!holding && historicalHolding.status === "held" && (
                            <span className="jd-real-sub"> · {t("journal.detail.positionNowCleared")}</span>
                          )}
                        </>
                      ) : holding ? (
                        journal.hideWeight ? (
                          t("journal.detail.positionSyncedHidden", {
                            broker: brokerDisplayName(holding.broker),
                            date: holding.asOf,
                          })
                        ) : (
                          t("journal.detail.positionSynced", {
                            qty: formatPortfolioQty(holding.quantity),
                            weight:
                              holding.weightPct !== null && holding.weightPct !== undefined
                                ? `${holding.weightPct.toFixed(1)}%`
                                : "—",
                            pnl: formatSignedPct(holding.unrealizedPnlPct, 1),
                            broker: brokerDisplayName(holding.broker),
                            date: holding.asOf,
                          })
                        )
                      ) : hasSyncedPortfolio ? (
                        t("journal.detail.positionZero")
                      ) : (
                        t("journal.detail.positionUnsynced")
                      )}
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

              <MarkdownText text={entry.analysis || entry.summary} />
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
                      {prevSession
                        ? t("journal.detail.historyCompareVs", {
                            date: formatShortMonthDay(prevSession.sessionDate),
                          })
                        : ""}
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
            <JournalClaimsSection claims={entry.claims} realization={realization} anchorPrice={anchorPrice} />

            {/* Group 3 (Catalysts): Clean Flat Hairline List */}
            <section className="jd-card">
              <div className="jd-card-head">
                <h2>
                  <Calendar size={14} className="jd-bronze-ico" /> {t("journal.detail.catalystsHeading")}
                </h2>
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
                    const resolved = resolveLinkedMethod(link, methodsById, pinnedMethodRevisions)
                    return (
                      <div key={link.id} className="jd-method-item is-linked">
                        <div className="jd-method-top">
                          <b onClick={() => resolved.current && openMethods(resolved.current.id)}>
                            {resolved.pinned?.title ?? resolved.methodId}
                            {resolved.methodRev > 0 ? ` (v${resolved.methodRev})` : ""}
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
                        {resolved.pinned && !link.note && <p>{resolved.pinned.body}</p>}
                        {resolved.unavailable && (
                          <p className="secondary">{t("links.revisionUnavailable")}</p>
                        )}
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
          {deferOpen ? (
            <>
              <label className="jd-defer-picker">
                <span className="secondary">{t("journal.detail.deferDateLabel")}</span>
                <input
                  type="date"
                  min={addDaysIso(today, 1)}
                  value={deferDate}
                  onChange={(e) => {
                    setDeferDate(e.target.value)
                    setDeferError("")
                  }}
                />
              </label>
              {deferError && (
                <span className="danger" role="alert">
                  {deferError}
                </span>
              )}
              <div className="jd-verdict-btns">
                <Button
                  size="small"
                  variant="tertiary"
                  disabled={journal.busy}
                  onClick={() => {
                    setDeferOpen(false)
                    setDeferError("")
                  }}
                >
                  {t("common.cancel")}
                </Button>
                <Button size="small" disabled={journal.busy} onClick={() => void confirmDefer()}>
                  {t("journal.detail.deferConfirm")}
                </Button>
              </div>
            </>
          ) : (
            <>
              <span className="secondary">
                {t("journal.detail.verdictNote", { next: entry.revision + 1 })}
              </span>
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
            </>
          )}
        </footer>
      )}
    </div>
  )
}
