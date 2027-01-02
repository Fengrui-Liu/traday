import { useTranslation } from "react-i18next"
import { ExternalLink } from "lucide-react"
import { openExternalUrl } from "../../lib/ipc"
import type { JournalRealization, ResearchClaim } from "../../lib/ipc/generated"
import { formatPrice, formatSignedPct, formatTargetPrice } from "./index"

const PREDICATE_OP_SYMBOL: Record<string, string> = {
  lte: "≤",
  lt: "<",
  gte: "≥",
  gt: ">",
}

export function JournalClaimsSection({
  claims,
  realization,
  anchorPrice,
}: {
  claims: ResearchClaim[] | undefined
  realization: JournalRealization | undefined
  anchorPrice?: number | null
}) {
  const { t } = useTranslation()
  if (!claims?.length) return null

  return (
    <section className="jd-card">
      <div className="jd-card-head">
        <div className="jd-review-title">
          <h2>{t("journal.claims.heading")}</h2>
          <span className="secondary">{t("journal.claims.count", { count: claims.length })}</span>
        </div>
      </div>
      <div className="jd-claims-list">
        {claims.map((claim) => {
          if (claim.kind === "distribution") {
            const cReal = realization?.claimRealizations?.find((r) => r.claimId === claim.id)
            const hasFullProbs =
              claim.outcomes.length > 0 &&
              claim.outcomes.every((o) => o.probabilityPct !== null && o.probabilityPct !== undefined)
            const probSum = hasFullProbs
              ? claim.outcomes.reduce((acc, o) => acc + (o.probabilityPct ?? 0), 0)
              : 0
            const validProbBar = hasFullProbs && Math.abs(probSum - 100) <= 0.15
            const isPriceMetric = claim.metric.toLowerCase().includes("price")
            const expectedVal = validProbBar
              ? claim.outcomes.reduce((acc, o) => acc + o.value * ((o.probabilityPct ?? 0) / 100), 0)
              : null
            const expectedRetPct =
              isPriceMetric &&
              expectedVal !== null &&
              anchorPrice !== null &&
              anchorPrice !== undefined &&
              anchorPrice > 0
                ? ((expectedVal - anchorPrice) / anchorPrice) * 100
                : null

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
                  {expectedVal !== null && expectedRetPct !== null && (
                    <span className="jm-pill is-neutral">
                      {t("journal.claims.expectedReturn", {
                        price: formatTargetPrice(expectedVal),
                        ret: formatSignedPct(expectedRetPct, 1),
                      })}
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
                {validProbBar && (
                  <div className="jd-prob-bar" aria-hidden="true">
                    {claim.outcomes.map((o, idx) => (
                      <div
                        key={o.label}
                        className={`jd-prob-seg is-idx-${idx % 4}`}
                        style={{ width: `${Math.max(0, o.probabilityPct ?? 0)}%` }}
                        title={`${o.label} ${o.probabilityPct}%`}
                      />
                    ))}
                  </div>
                )}
                <div className="jd-claim-outcomes">
                  {claim.outcomes.map((o) => (
                    <div key={o.label} className="jd-outcome-pill">
                      <span>{o.label}</span>
                      <b>{isPriceMetric ? formatTargetPrice(o.value) : o.value}</b>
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
            const evalItem = realization?.conditionEvaluations?.find((e) => e.claimId === claim.id)
            const effStatus = evalItem?.status ?? claim.status
            const statusTone =
              effStatus === "triggered"
                ? claim.role === "invalidation"
                  ? "is-alert"
                  : "is-pine"
                : effStatus === "confirmed"
                  ? "is-pine"
                  : effStatus === "expired" || effStatus === "missing_price" || effStatus === "refuted"
                    ? "is-bronze"
                    : "is-neutral"
            return (
              <article key={claim.id} className="jd-claim-card">
                <div className="jd-claim-head">
                  <span className="jm-pill is-bronze">{t(`journal.claims.conditionRole.${claim.role}`)}</span>
                  <span className={`jm-pill ${statusTone}`}>
                    {t(`journal.claims.conditionStatus.${effStatus}`)}
                  </span>
                  {claim.metric && claim.op && claim.threshold !== null && claim.threshold !== undefined && (
                    <code>
                      {claim.metric} {PREDICATE_OP_SYMBOL[claim.op] ?? claim.op} {claim.threshold}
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
                {evalItem?.status === "triggered" &&
                  evalItem.triggerDate &&
                  evalItem.triggerValue !== null &&
                  evalItem.triggerValue !== undefined && (
                    <p className="jd-cond-eval-note secondary">
                      {t("journal.claims.triggeredDetail", {
                        date: evalItem.triggerDate,
                        value: formatPrice(evalItem.triggerValue),
                        basis:
                          evalItem.priceBasis === "daily_low" ||
                          evalItem.priceBasis === "daily_high" ||
                          evalItem.priceBasis === "daily_close"
                            ? t(`journal.claims.priceBasis.${evalItem.priceBasis}`)
                            : (evalItem.priceBasis ?? ""),
                      })}
                    </p>
                  )}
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
                  <span className="jm-pill is-neutral">{t(`journal.claims.pricedIn.${claim.pricedIn}`)}</span>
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
  )
}
