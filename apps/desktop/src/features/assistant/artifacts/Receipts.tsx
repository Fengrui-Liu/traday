import { useContext, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Card, CardHeader } from "@openuidev/react-ui"
import {
  openExternalUrl,
  undoFinancialsBatch,
  undoPortfolioBatch,
  type PortfolioReceipt,
} from "../../../lib/ipc"
import { BrokerMark } from "../../settings/BrokerMark"
import { brokerDisplayName } from "../../settings/brokerages"
import { ChatContext } from "../chatContext"
import { formatPortfolioMoney, formatPortfolioQty } from "../portfolioSync"

export type FinancialsReceiptItem = {
  symbol: string
  fiscalYear: number
  fiscalPeriod: string
  basis: string
  periodEnd: string
  filedDate: string
  currency: string
  revenue?: number | null
  grossMarginPct?: number | null
  operatingMarginPct?: number | null
  netMarginPct?: number | null
  freeCashFlow?: number | null
  verification: string
  sourceUrl?: string
  accession?: string
}

export type FinancialsReceipt = {
  saved: boolean
  batchId: string
  symbols: string[]
  periods: string[]
  inserted: number
  updated: number
  secMatched: number
  extraMetricsCount: number
  items: FinancialsReceiptItem[]
}

function useUndoableReceipt(batchId: string, suffix: string, undoFn: (id: string) => Promise<unknown>) {
  const { resolved } = useContext(ChatContext)
  const key = `${batchId}-${suffix}`
  const [status, setStatus] = useState(() => resolved.get(key))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const undone = status === "undone"

  async function undo() {
    if (busy || undone) return
    setBusy(true)
    setError("")
    try {
      await undoFn(batchId)
      resolved.set(key, "undone")
      setStatus("undone")
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }

  return { undone, busy, error, undo }
}

export function FinancialsReceiptResult({ value }: { value: FinancialsReceipt }) {
  const { t } = useTranslation()
  const { undone, busy, error, undo } = useUndoableReceipt(value.batchId, "financials", undoFinancialsBatch)

  const subtitle = undone
    ? t("artifact.financialsUndone")
    : t("artifact.financialsSummary", {
        periods: value.items.length,
        matched: value.secMatched,
        extras: value.extraMetricsCount,
      })

  return (
    <Card width="full" className="financials-receipt">
      <CardHeader
        title={t("artifact.financialsTitle", { symbols: value.symbols.join(", ") })}
        subtitle={subtitle}
      />
      <details>
        <summary>{t("artifact.financialsDetails", { count: value.items.length })}</summary>
        <div style={{ display: "grid", gap: "6px", marginTop: "6px", fontSize: "12px" }}>
          {value.items.map((item) => (
            <div
              key={`${item.symbol}-${item.fiscalYear}-${item.fiscalPeriod}-${item.basis}`}
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "8px",
                alignItems: "center",
                justifyContent: "space-between",
                padding: "4px 0",
                borderBottom: "1px solid var(--border-subtle, rgba(128,128,128,0.16))",
              }}
            >
              <span>
                <strong>
                  {item.symbol} FY{item.fiscalYear} {item.fiscalPeriod}
                </strong>{" "}
                ({item.basis} · {item.filedDate})
              </span>
              <span>
                {t("artifact.financialsRev", { value: formatPortfolioMoney(item.revenue, item.currency) })} ·{" "}
                {item.grossMarginPct !== null && item.grossMarginPct !== undefined
                  ? `GM ${item.grossMarginPct.toFixed(1)}%`
                  : "GM —"}{" "}
                ·{" "}
                {t("artifact.financialsFcf", {
                  value: formatPortfolioMoney(item.freeCashFlow, item.currency),
                })}{" "}
                ·{" "}
                {item.verification === "sec_matched"
                  ? t("artifact.financialsSecMatched")
                  : t("artifact.financialsAiExtracted")}
                {item.sourceUrl && (
                  <>
                    {" · "}
                    <button
                      type="button"
                      className="ai-inline-link"
                      onClick={() => void openExternalUrl(item.sourceUrl!)}
                    >
                      {t("artifact.financialsSource")}
                    </button>
                  </>
                )}
              </span>
            </div>
          ))}
        </div>
      </details>
      {error && <p className="secondary">{error}</p>}
      {!undone && (
        <div className="actions">
          <Button size="small" variant="tertiary" disabled={busy} onClick={() => void undo()}>
            {busy ? t("common.loading") : t("artifact.financialsUndo")}
          </Button>
        </div>
      )}
    </Card>
  )
}

export function PortfolioReceiptResult({ value }: { value: PortfolioReceipt }) {
  const { t } = useTranslation()
  const { undone, busy, error, undo } = useUndoableReceipt(value.batchId, "portfolio", undoPortfolioBatch)

  const brokerLabel = brokerDisplayName(value.broker)
  const cur = value.baseCurrency
  const { summary, diff } = value
  const hasDiffChanges = diff.addedCount > 0 || diff.removedCount > 0 || diff.changedCount > 0
  const navDelta = summary.netLiquidationDelta
  const unrealized = summary.unrealizedPnl

  const diffPreview: string[] = []
  for (const a of diff.added.slice(0, 3)) diffPreview.push(`+${a.symbol}`)
  for (const r of diff.removed.slice(0, 3)) diffPreview.push(`-${r.symbol}`)
  for (const c of diff.changed.slice(0, 3)) {
    diffPreview.push(`~${c.symbol} (${formatPortfolioQty(c.quantityDelta, true)})`)
  }

  return (
    <Card width="full" className={`portfolio-receipt${undone ? " is-undone" : ""}`}>
      <div className="pr-head">
        <BrokerMark id={value.broker} size={28} variant="vivid" />
        <div className="pr-head-copy">
          <div className="pr-title">
            {t("artifact.portfolioTitle", { broker: brokerLabel, account: value.accountName })}
          </div>
          <div className="pr-sub">
            {undone
              ? t("artifact.portfolioUndone")
              : `${value.asOf} · ${t("artifact.portfolioPositionsCount", { count: summary.positionsCount })}`}
          </div>
        </div>
      </div>

      <div className="pr-kpis">
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.portfolioNav")}</span>
          <strong className="pr-kpi-val">{formatPortfolioMoney(summary.netLiquidation, cur)}</strong>
          {navDelta !== null && navDelta !== undefined && navDelta !== 0 && (
            <span className={`pr-kpi-delta ${navDelta > 0 ? "is-pos" : "is-neg"}`}>
              {formatPortfolioMoney(navDelta, cur, true)}
            </span>
          )}
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.portfolioCash")}</span>
          <strong className="pr-kpi-val">{formatPortfolioMoney(summary.totalCash, cur)}</strong>
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.portfolioUnrealized")}</span>
          <strong
            className={`pr-kpi-val${
              unrealized !== null && unrealized !== undefined && unrealized !== 0
                ? unrealized > 0
                  ? " is-pos"
                  : " is-neg"
                : ""
            }`}
          >
            {formatPortfolioMoney(unrealized, cur, true)}
          </strong>
        </div>
      </div>

      <div className="pr-diff-bar">
        {value.isInitialSync ? (
          <span className="pr-diff-pill is-added">
            {t("artifact.portfolioInitialSync", { count: summary.positionsCount })}
          </span>
        ) : !hasDiffChanges ? (
          <span className="pr-diff-pill is-neutral">
            {t("artifact.portfolioNoChanges", { count: diff.unchangedCount })}
          </span>
        ) : (
          <>
            {diff.addedCount > 0 && (
              <span className="pr-diff-pill is-added">
                +{diff.addedCount} {t("artifact.portfolioAdded")}
              </span>
            )}
            {diff.removedCount > 0 && (
              <span className="pr-diff-pill is-removed">
                -{diff.removedCount} {t("artifact.portfolioRemoved")}
              </span>
            )}
            {diff.changedCount > 0 && (
              <span className="pr-diff-pill is-changed">
                ~{diff.changedCount} {t("artifact.portfolioChanged")}
              </span>
            )}
            {diff.unchangedCount > 0 && (
              <span className="pr-diff-pill is-neutral">
                {t("artifact.portfolioUnchanged", { count: diff.unchangedCount })}
              </span>
            )}
          </>
        )}
      </div>

      {!value.isInitialSync && diffPreview.length > 0 && (
        <div className="pr-diff-preview">{diffPreview.join(" · ")}</div>
      )}

      {(value.topHoldings.length > 0 || value.cashBalances.length > 0) && (
        <details className="pr-details">
          <summary>{t("artifact.portfolioDetails", { count: summary.positionsCount })}</summary>
          {value.topHoldings.length > 0 && (
            <div className="pr-holdings">
              {value.topHoldings.map((h) => (
                <div key={`${h.symbol}-${h.assetClass}-${h.quantity}`} className="pr-holding-row">
                  <div className="pr-holding-id">
                    <strong>{h.symbol}</strong>
                    {h.name && <span className="pr-holding-name">{h.name}</span>}
                  </div>
                  <div className="pr-holding-nums">
                    <span>{formatPortfolioQty(h.quantity)}</span>
                    <span>{formatPortfolioMoney(h.marketValue, h.currency)}</span>
                    {h.weightPct !== null && h.weightPct !== undefined && (
                      <span className="pr-holding-weight">{h.weightPct.toFixed(1)}%</span>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
          {value.cashBalances.length > 0 && (
            <div className="pr-cash-strip">
              <span>{t("artifact.portfolioCashBreakdown")}:</span>
              {value.cashBalances.map((c) => (
                <span key={c.currency} className="pr-cash-chip">
                  {formatPortfolioMoney(c.amount, c.currency)}
                </span>
              ))}
            </div>
          )}
        </details>
      )}

      {error && <p className="danger pr-error">{error}</p>}
      {!undone && (
        <div className="actions">
          <Button size="small" variant="tertiary" disabled={busy} onClick={() => void undo()}>
            {busy ? t("common.loading") : t("artifact.portfolioUndo")}
          </Button>
        </div>
      )}
    </Card>
  )
}
