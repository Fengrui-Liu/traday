import { useContext, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Card, CardHeader } from "@openuidev/react-ui"
import { ChatContext, useResolvedStatus, type PortfolioPlanReview } from "../chatContext"
import { formatSignedPct, type JournalDayReview } from "../../journal"
import { MarkdownText } from "../../../components/MarkdownText"
import { localizeIpcMessage } from "../../../lib/ipc/invoke"

export function ProposalActions({
  onIgnore,
  onPrimary,
  primaryLabel,
  onSecondary,
  secondaryLabel,
  disabled,
}: {
  onIgnore: () => void
  onPrimary: () => void
  primaryLabel: string
  onSecondary?: () => void
  secondaryLabel?: string
  disabled?: boolean
}) {
  const { t } = useTranslation()
  return (
    <div className="actions">
      <Button size="small" variant="tertiary" disabled={disabled} onClick={onIgnore}>
        {t("artifact.ignore")}
      </Button>
      {onSecondary && secondaryLabel && (
        <Button size="small" variant="secondary" disabled={disabled} onClick={onSecondary}>
          {secondaryLabel}
        </Button>
      )}
      <Button size="small" disabled={disabled} onClick={onPrimary}>
        {primaryLabel}
      </Button>
    </div>
  )
}

export function JournalDayProposalResult({ value }: { value: JournalDayReview }) {
  const { t } = useTranslation()
  const { reviewJournalDay } = useContext(ChatContext)
  const [status, finish] = useResolvedStatus(value.key + "-journal-day")
  return (
    <Card width="full" className="journal-suggestion">
      <CardHeader
        title={t("journal.day.title", { date: value.sessionDate })}
        subtitle={status ?? t("common.pending")}
      />
      {value.headline && <p className="prose">{value.headline}</p>}
      {value.marketNote && <p className="secondary">{value.marketNote}</p>}
      {value.sharedEvents.length > 0 && (
        <div className="js-extra">
          {t("artifact.dayEventsCount", { count: value.sharedEvents.length })}:{" "}
          {value.sharedEvents.map((e) => e.title).join(" / ")}
        </div>
      )}
      {value.macroJudgments.length > 0 && (
        <div className="js-extra">
          {t("artifact.dayMacroCount", { count: value.macroJudgments.length })}:{" "}
          {value.macroJudgments.map((m) => `${m.title} (${t(`journal.evidence.${m.evidence}`)})`).join(" / ")}
        </div>
      )}
      {!status && (
        <ProposalActions
          onIgnore={() => finish(t("common.ignored"))}
          secondaryLabel={t("artifact.reviewFields")}
          onSecondary={() =>
            reviewJournalDay(value, (d) => finish(t("artifact.savedVersion", { rev: d.revision })), true)
          }
          primaryLabel={t("artifact.confirmWrite")}
          onPrimary={() =>
            reviewJournalDay(value, (d) => finish(t("artifact.writtenVersion", { rev: d.revision })), false)
          }
        />
      )}
    </Card>
  )
}

const PLAN_ACTION_KEY = {
  new: "artifact.planAction.new",
  exit: "artifact.planAction.exit",
  increase: "artifact.planAction.increase",
  decrease: "artifact.planAction.decrease",
  hold: "artifact.planAction.hold",
} as const

export function PortfolioPlanProposalResult({ value }: { value: PortfolioPlanReview }) {
  const { t } = useTranslation()
  const { confirmPortfolioPlan } = useContext(ChatContext)
  const [status, finish] = useResolvedStatus(value.key + "-portfolio-plan")
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")

  async function confirm() {
    if (saving) return
    setSaving(true)
    setError("")
    try {
      await confirmPortfolioPlan(value, (saved) => {
        finish(t("artifact.planSavedVersion", { rev: saved.revision }))
      })
    } catch (e) {
      setError(typeof e === "string" ? localizeIpcMessage(e) : String(e))
    } finally {
      setSaving(false)
    }
  }

  return (
    <Card width="full" className="pp-card">
      <CardHeader
        title={value.title}
        subtitle={`${value.baseAsOf} · ${t(`methods.constraints.mode.${value.policyMode}`)} · ${status ?? t("common.pending")}`}
      />
      <MarkdownText text={value.rationale} className="is-compact" />

      <div className="pp-kpis">
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planCashTarget")}</span>
          <b>{value.cashTargetWeightPct.toFixed(1)}%</b>
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planVol")}</span>
          <b>
            {value.proposedVolatilityPct !== null && value.proposedVolatilityPct !== undefined
              ? `${value.proposedVolatilityPct.toFixed(1)}%`
              : "—"}
            {value.volatilityDeltaPp !== null && value.volatilityDeltaPp !== undefined
              ? ` (${value.volatilityDeltaPp >= 0 ? "+" : ""}${value.volatilityDeltaPp.toFixed(1)}pp)`
              : ""}
          </b>
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planPolicyStatus")}</span>
          <b>{value.policyPassed ? t("artifact.planPolicyPass") : t("artifact.planPolicyWarn")}</b>
        </div>
      </div>

      {value.rows.length > 0 && (
        <table className="pp-table">
          <thead>
            <tr>
              <th>{t("journal.day.colSymbol")}</th>
              <th className="is-num">{t("artifact.planColPrev")}</th>
              <th className="is-num">{t("artifact.planColLive")}</th>
              <th className="is-num">{t("artifact.planColTarget")}</th>
              <th className="is-num">{t("artifact.planColGap")}</th>
            </tr>
          </thead>
          <tbody>
            {value.rows.slice(0, 12).map((row) => (
              <tr key={row.symbol}>
                <td>
                  <b>{row.symbol}</b>{" "}
                  <span className="secondary">
                    {row.action in PLAN_ACTION_KEY
                      ? t(PLAN_ACTION_KEY[row.action as keyof typeof PLAN_ACTION_KEY])
                      : row.action}
                  </span>
                </td>
                <td className="is-num">
                  {row.previousTargetWeightPct !== null && row.previousTargetWeightPct !== undefined
                    ? `${row.previousTargetWeightPct.toFixed(1)}%`
                    : "—"}
                </td>
                <td className="is-num">{row.currentWeightPct.toFixed(1)}%</td>
                <td className="is-num">
                  <b>{row.targetWeightPct.toFixed(1)}%</b>
                </td>
                <td className="is-num">
                  {row.allocationGapPp >= 0 ? "+" : ""}
                  {row.allocationGapPp.toFixed(1)}pp
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <div className="pp-bridge">
        {value.scenarioBridge.comparable &&
        value.scenarioBridge.currentBaseReturnPct !== null &&
        value.scenarioBridge.proposedBaseReturnPct !== null ? (
          <span>
            {t("artifact.planBridgeComparable", {
              curr: formatSignedPct(value.scenarioBridge.currentBaseReturnPct, 1),
              next: formatSignedPct(value.scenarioBridge.proposedBaseReturnPct, 1),
              delta:
                value.scenarioBridge.deltaPp !== null && value.scenarioBridge.deltaPp !== undefined
                  ? `${value.scenarioBridge.deltaPp >= 0 ? "+" : ""}${value.scenarioBridge.deltaPp.toFixed(1)}pp`
                  : "—",
            })}
          </span>
        ) : (
          <span className="secondary">
            {t("artifact.planBridgeIncomparable", {
              missing: value.scenarioBridge.missingSymbols.join(", ") || "—",
            })}
          </span>
        )}
        {value.scenarioBridge.fundingSourceBaseReturnPct !== null &&
          value.scenarioBridge.fundingSourceBaseReturnPct !== undefined &&
          value.scenarioBridge.fundedTargetBaseReturnPct !== null &&
          value.scenarioBridge.fundedTargetBaseReturnPct !== undefined &&
          value.scenarioBridge.fundingSpreadPp !== null &&
          value.scenarioBridge.fundingSpreadPp !== undefined && (
            <div className="pp-funding-spread">
              {t("artifact.planFundingSpread", {
                source: formatSignedPct(value.scenarioBridge.fundingSourceBaseReturnPct, 1),
                target: formatSignedPct(value.scenarioBridge.fundedTargetBaseReturnPct, 1),
                spread: `${value.scenarioBridge.fundingSpreadPp >= 0 ? "+" : ""}${value.scenarioBridge.fundingSpreadPp.toFixed(1)}pp`,
              })}
            </div>
          )}
      </div>

      {value.policyViolations.length > 0 && (
        <div className="pp-violations" role="status">
          {value.policyViolations.map(localizeIpcMessage).join(" · ")}
        </div>
      )}

      {error && (
        <p className="danger" role="alert">
          {error}
        </p>
      )}

      {!status && (
        <ProposalActions
          disabled={saving}
          onIgnore={() => finish(t("common.ignored"))}
          primaryLabel={t("artifact.planConfirmSave")}
          onPrimary={() => void confirm()}
        />
      )}
    </Card>
  )
}
