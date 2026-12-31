import { useTranslation } from "react-i18next"
import { ExternalLink } from "lucide-react"
import { openExternalUrl } from "../../lib/ipc"
import type { JournalRealization, ResearchClaim } from "../../lib/ipc/generated"
import { formatPrice, formatTargetPrice } from "./index"

export function JournalClaimsSection({
  claims,
  realization,
}: {
  claims: ResearchClaim[] | undefined
  realization: JournalRealization | undefined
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
                        {claim.metric.toLowerCase().includes("price") ? formatTargetPrice(o.value) : o.value}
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
                  <span className="jm-pill is-bronze">{t(`journal.claims.conditionRole.${claim.role}`)}</span>
                  <span className="jm-pill is-neutral">
                    {t(`journal.claims.conditionStatus.${claim.status}`)}
                  </span>
                  {claim.metric && claim.op && claim.threshold !== null && claim.threshold !== undefined && (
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
