import { useCallback, useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { ArrowLeft, Layers, MessageSquareText, RefreshCw, ShieldCheck, ShieldAlert } from "lucide-react"
import { EmptyState, LoadingPanel, PageHeader } from "../../components/Controls"
import { MarkdownText } from "../../components/MarkdownText"
import { MetricTerm } from "../../components/MetricTerm"
import { getResolvedLocale } from "../../lib/i18n"
import {
  comparePortfolioPlan,
  listPortfolioPlans,
  type PortfolioPlan,
  type PortfolioPlanComparison,
} from "../../lib/ipc"
import { localizeIpcMessage } from "../../lib/ipc/invoke"
import { formatSignedPct, type JournalEntry } from "./index"
import type { JournalStore } from "./useJournal"

const PLAN_ACTION_KEY = {
  new: "artifact.planAction.new",
  exit: "artifact.planAction.exit",
  increase: "artifact.planAction.increase",
  decrease: "artifact.planAction.decrease",
  hold: "artifact.planAction.hold",
} as const

function formatTimestamp(raw: string): string {
  const ts = Date.parse(raw)
  if (!Number.isFinite(ts)) return raw
  return new Date(ts).toLocaleString(getResolvedLocale() === "en" ? "en-US" : "zh-CN", {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  })
}

export function PortfolioPlansView({
  journal,
  askAssistant,
}: {
  journal: JournalStore
  askAssistant: () => void
}) {
  const { t } = useTranslation()
  const [plans, setPlans] = useState<PortfolioPlan[]>([])
  const [selectedKey, setSelectedKey] = useState<string>("")
  const [comparison, setComparison] = useState<PortfolioPlanComparison | null>(null)
  const [loading, setLoading] = useState(true)
  const [loadingDiff, setLoadingDiff] = useState(false)
  const [error, setError] = useState("")

  const loadPlans = useCallback(async () => {
    setLoading(true)
    setError("")
    try {
      const rows = await listPortfolioPlans()
      setPlans(rows)
      if (rows.length > 0) {
        const firstKey = `${rows[0].id}::${rows[0].revision}`
        setSelectedKey((prev) =>
          prev && rows.some((p) => `${p.id}::${p.revision}` === prev) ? prev : firstKey,
        )
      } else {
        setSelectedKey("")
        setComparison(null)
      }
    } catch (e) {
      setError(localizeIpcMessage(String(e)))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void loadPlans()
  }, [loadPlans])

  const selectedPlan = plans.find((p) => `${p.id}::${p.revision}` === selectedKey) ?? plans[0] ?? null

  useEffect(() => {
    if (!selectedPlan) {
      setComparison(null)
      return
    }
    let cancelled = false
    setLoadingDiff(true)
    void comparePortfolioPlan(selectedPlan.id, selectedPlan.revision)
      .then((res) => {
        if (!cancelled) {
          setComparison(res)
          setError("")
        }
      })
      .catch((e) => {
        if (!cancelled) setError(localizeIpcMessage(String(e)))
      })
      .finally(() => {
        if (!cancelled) setLoadingDiff(false)
      })
    return () => {
      cancelled = true
    }
  }, [selectedPlan])

  function openSymbolEntry(symbol: string, entryId?: string | null) {
    let target: JournalEntry | undefined
    if (entryId) {
      target = journal.bundle.entries.find((e) => e.id === entryId)
    }
    if (!target) {
      target = journal.bundle.entries
        .filter((e) => e.symbol === symbol)
        .sort((a, b) => b.sessionDate.localeCompare(a.sessionDate) || b.revision - a.revision)[0]
    }
    if (target) journal.openDetail(target)
  }

  return (
    <div className="wp-page jd-root">
      <PageHeader
        titleGroupClassName="jday-title-group"
        leading={
          <Button
            size="small"
            variant="secondary"
            iconLeft={<ArrowLeft size={14} />}
            onClick={journal.backToMatrix}
          >
            {t("journal.day.backMatrix")}
          </Button>
        }
        title={t("journal.plans.title")}
        actions={
          plans.length > 0 ? (
            <>
              <Button
                size="small"
                variant="secondary"
                disabled={loading || loadingDiff}
                iconLeft={<RefreshCw size={13} />}
                onClick={() => void loadPlans()}
              >
                {t("journal.plans.refresh")}
              </Button>
              <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
                {t("journal.plans.askUpdate")}
              </Button>
            </>
          ) : undefined
        }
      />

      {error && (
        <div className="jm-inline-error" role="alert">
          <span>{error}</span>
          <Button size="small" variant="tertiary" onClick={() => void loadPlans()}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      <div className="jd-scroll jplan-scroll">
        {loading ? (
          <LoadingPanel label={t("journal.plans.loading")} />
        ) : plans.length === 0 ? (
          <EmptyState
            icon={<Layers size={20} strokeWidth={1.7} />}
            title={t("journal.plans.emptyTitle")}
            description={t("journal.plans.emptyDesc")}
            actions={
              <Button iconLeft={<MessageSquareText size={14} />} onClick={askAssistant}>
                {t("journal.plans.askDraft")}
              </Button>
            }
          />
        ) : (
          <div className="jplan-layout">
            <aside className="jplan-list" aria-label={t("journal.plans.listAria")}>
              {plans.map((p) => {
                const key = `${p.id}::${p.revision}`
                const active = selectedPlan && `${selectedPlan.id}::${selectedPlan.revision}` === key
                return (
                  <button
                    key={key}
                    type="button"
                    className={"jplan-item" + (active ? " is-active" : "")}
                    aria-pressed={Boolean(active)}
                    onClick={() => setSelectedKey(key)}
                  >
                    <div className="jplan-item-top">
                      <b>{p.title}</b>
                      <span className="jm-pill is-neutral">v{p.revision}</span>
                    </div>
                    <div className="jplan-item-meta">
                      <span>{p.baseAsOf}</span>
                      <span>·</span>
                      <span>{p.accountScope}</span>
                      <span>·</span>
                      <span>
                        {t("artifact.planCashTarget")} {p.cashTargetWeightPct.toFixed(1)}%
                      </span>
                    </div>
                    <div className="jplan-item-foot">
                      <span className={"jm-pill " + (p.policyPassed ? "is-pine" : "is-bronze")}>
                        {t(`methods.constraints.mode.${p.policyMode}`)} ·{" "}
                        {p.policyPassed ? t("artifact.planPolicyPass") : t("artifact.planPolicyWarn")}
                      </span>
                      <span className="secondary">{formatTimestamp(p.createdAt)}</span>
                    </div>
                  </button>
                )
              })}
            </aside>

            {selectedPlan && (
              <div className="jplan-detail">
                <section className="jd-card">
                  <div className="jd-card-head">
                    <div className="jd-review-title">
                      <h2>
                        {selectedPlan.title} · v{selectedPlan.revision}
                      </h2>
                      <span className="secondary">
                        {selectedPlan.accountScope} ·{" "}
                        {t("journal.plans.baseAsOf", { date: selectedPlan.baseAsOf })}
                        {comparison?.asOf && comparison.asOf !== selectedPlan.baseAsOf
                          ? ` · ${t("journal.plans.liveAsOf", { date: comparison.asOf })}`
                          : ""}
                      </span>
                    </div>
                    <span className={"jm-pill " + (selectedPlan.policyPassed ? "is-pine" : "is-bronze")}>
                      {selectedPlan.policyPassed ? <ShieldCheck size={12} /> : <ShieldAlert size={12} />}{" "}
                      {t(`methods.constraints.mode.${selectedPlan.policyMode}`)} ·{" "}
                      {selectedPlan.policyPassed
                        ? t("artifact.planPolicyPass")
                        : t("artifact.planPolicyWarn")}
                    </span>
                  </div>

                  <MarkdownText text={selectedPlan.rationale} />

                  <div className="jplan-kpis">
                    <div className="jplan-kpi">
                      <span>{t("artifact.planCashTarget")}</span>
                      <strong>{selectedPlan.cashTargetWeightPct.toFixed(1)}%</strong>
                    </div>
                    <div className="jplan-kpi">
                      <span>
                        {t("journal.plans.volCompare")} (<MetricTerm term="ewma" />)
                      </span>
                      <strong>
                        {selectedPlan.currentVolatilityPct !== null &&
                        selectedPlan.currentVolatilityPct !== undefined
                          ? `${selectedPlan.currentVolatilityPct.toFixed(1)}% → `
                          : ""}
                        {selectedPlan.proposedVolatilityPct !== null &&
                        selectedPlan.proposedVolatilityPct !== undefined
                          ? `${selectedPlan.proposedVolatilityPct.toFixed(1)}%`
                          : "—"}
                        {selectedPlan.volatilityDeltaPp !== null &&
                        selectedPlan.volatilityDeltaPp !== undefined
                          ? ` (${selectedPlan.volatilityDeltaPp >= 0 ? "+" : ""}${selectedPlan.volatilityDeltaPp.toFixed(1)}pp)`
                          : ""}
                      </strong>
                    </div>
                    <div className="jplan-kpi">
                      <span>{t("journal.plans.positionsCount")}</span>
                      <strong>{selectedPlan.allocations.filter((a) => a.targetWeightPct > 0).length}</strong>
                    </div>
                    <div className="jplan-kpi">
                      <span>{t("journal.plans.savedAt")}</span>
                      <strong>{formatTimestamp(selectedPlan.createdAt)}</strong>
                    </div>
                  </div>

                  {selectedPlan.policyViolations.length > 0 && (
                    <div className="jplan-violations" role="status">
                      {selectedPlan.policyViolations.map(localizeIpcMessage).join(" · ")}
                    </div>
                  )}
                </section>

                <section className="jd-card jday-table-wrap">
                  <div className="jplan-table-head">
                    <h3>{t("journal.plans.tableHeading")}</h3>
                    {comparison?.previousPlanRevision ? (
                      <span className="secondary">
                        {t("journal.plans.prevRevision", { rev: comparison.previousPlanRevision })}
                      </span>
                    ) : (
                      <span className="secondary">{t("journal.plans.firstRevision")}</span>
                    )}
                  </div>

                  {loadingDiff ? (
                    <div className="jplan-loading-pad">
                      <LoadingPanel label={t("common.loading")} />
                    </div>
                  ) : comparison && comparison.rows.length > 0 ? (
                    <table className="jday-table">
                      <thead>
                        <tr>
                          <th>{t("journal.day.colSymbol")}</th>
                          <th className="is-right">{t("artifact.planColPrev")}</th>
                          <th className="is-right">{t("artifact.planColLive")}</th>
                          <th className="is-right">{t("artifact.planColTarget")}</th>
                          <th className="is-right">{t("journal.plans.colTargetDelta")}</th>
                          <th className="is-right">{t("artifact.planColGap")}</th>
                          <th className="is-right">{t("journal.plans.colBaseRet")}</th>
                          <th>{t("journal.plans.colRationale")}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {comparison.rows.map((row) => {
                          const alloc = selectedPlan.allocations.find((a) => a.symbol === row.symbol)
                          const hasEntry =
                            Boolean(alloc?.entryId) ||
                            journal.bundle.entries.some((e) => e.symbol === row.symbol)
                          return (
                            <tr
                              key={row.symbol}
                              className={hasEntry ? "" : "is-static"}
                              onClick={() => hasEntry && openSymbolEntry(row.symbol, alloc?.entryId)}
                            >
                              <td>
                                <b>{row.symbol}</b>{" "}
                                <span className="jm-pill is-neutral">
                                  {row.action in PLAN_ACTION_KEY
                                    ? t(PLAN_ACTION_KEY[row.action as keyof typeof PLAN_ACTION_KEY])
                                    : row.action}
                                </span>
                              </td>
                              <td className="is-right is-nowrap">
                                {row.previousTargetWeightPct !== null &&
                                row.previousTargetWeightPct !== undefined
                                  ? `${row.previousTargetWeightPct.toFixed(1)}%`
                                  : "—"}
                              </td>
                              <td className="is-right is-nowrap">{row.currentWeightPct.toFixed(1)}%</td>
                              <td className="is-right is-nowrap">
                                <b>{row.targetWeightPct.toFixed(1)}%</b>
                              </td>
                              <td className="is-right is-nowrap">
                                {row.targetDeltaPp !== null && row.targetDeltaPp !== undefined
                                  ? `${row.targetDeltaPp >= 0 ? "+" : ""}${row.targetDeltaPp.toFixed(1)}pp`
                                  : "—"}
                              </td>
                              <td
                                className={
                                  "is-right is-nowrap " +
                                  (row.allocationGapPp > 0.05
                                    ? "is-up"
                                    : row.allocationGapPp < -0.05
                                      ? "is-down"
                                      : "")
                                }
                              >
                                {row.allocationGapPp >= 0 ? "+" : ""}
                                {row.allocationGapPp.toFixed(1)}pp
                              </td>
                              <td className="is-right is-nowrap">
                                {row.baseScenarioReturnPct !== null && row.baseScenarioReturnPct !== undefined
                                  ? formatSignedPct(row.baseScenarioReturnPct, 1)
                                  : "—"}
                              </td>
                              <td className="jday-summary-td">{row.rationale || "—"}</td>
                            </tr>
                          )
                        })}
                      </tbody>
                    </table>
                  ) : (
                    <div className="jday-empty-inline">
                      <span className="secondary">{t("journal.plans.noRows")}</span>
                    </div>
                  )}

                  {comparison && (
                    <div className="jplan-bridge-foot">
                      {comparison.scenarioBridge.comparable &&
                      comparison.scenarioBridge.currentBaseReturnPct !== null &&
                      comparison.scenarioBridge.proposedBaseReturnPct !== null ? (
                        <div>
                          {t("artifact.planBridgeComparable", {
                            curr: formatSignedPct(comparison.scenarioBridge.currentBaseReturnPct, 1),
                            next: formatSignedPct(comparison.scenarioBridge.proposedBaseReturnPct, 1),
                            delta:
                              comparison.scenarioBridge.deltaPp !== null &&
                              comparison.scenarioBridge.deltaPp !== undefined
                                ? `${comparison.scenarioBridge.deltaPp >= 0 ? "+" : ""}${comparison.scenarioBridge.deltaPp.toFixed(1)}pp`
                                : "—",
                          })}
                        </div>
                      ) : (
                        <div className="secondary">
                          {t("artifact.planBridgeIncomparable", {
                            missing: comparison.scenarioBridge.missingSymbols.join(", ") || "—",
                          })}
                        </div>
                      )}
                      {comparison.scenarioBridge.fundingSourceBaseReturnPct !== null &&
                        comparison.scenarioBridge.fundingSourceBaseReturnPct !== undefined &&
                        comparison.scenarioBridge.fundedTargetBaseReturnPct !== null &&
                        comparison.scenarioBridge.fundedTargetBaseReturnPct !== undefined &&
                        comparison.scenarioBridge.fundingSpreadPp !== null &&
                        comparison.scenarioBridge.fundingSpreadPp !== undefined && (
                          <div className="jplan-funding-spread">
                            {t("artifact.planFundingSpread", {
                              source: formatSignedPct(
                                comparison.scenarioBridge.fundingSourceBaseReturnPct,
                                1,
                              ),
                              target: formatSignedPct(comparison.scenarioBridge.fundedTargetBaseReturnPct, 1),
                              spread: `${comparison.scenarioBridge.fundingSpreadPp >= 0 ? "+" : ""}${comparison.scenarioBridge.fundingSpreadPp.toFixed(1)}pp`,
                            })}
                          </div>
                        )}
                    </div>
                  )}
                </section>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
