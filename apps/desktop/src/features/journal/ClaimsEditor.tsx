import { useTranslation } from "react-i18next"
import { Trash2 } from "lucide-react"
import type { ResearchClaim } from "./types"

export function clearDerivedClaimTargetDates(claims: ResearchClaim[]): ResearchClaim[] {
  return claims.map((c) =>
    c.kind === "distribution" && c.horizonDays != null ? { ...c, targetDate: "", calendarVersion: "" } : c,
  )
}

export function ClaimsEditor({
  claims,
  onChange,
  defaultOpen = false,
}: {
  claims: ResearchClaim[]
  onChange: (next: ResearchClaim[]) => void
  defaultOpen?: boolean
}) {
  const { t } = useTranslation()
  if (claims.length === 0) return null

  const removeClaim = (idx: number) => onChange(claims.filter((_, i) => i !== idx))

  return (
    <details className="jf-claims-editor" open={defaultOpen || undefined}>
      <summary className="jf-claims-summary">
        <span>{t("journal.claims.heading")}</span>
        <span className="jm-pill is-neutral">{t("journal.claims.count", { count: claims.length })}</span>
      </summary>

      <div className="jf-claims-items">
        <p className="secondary jf-claims-hint">{t("journal.claims.editorHint")}</p>
        {claims.map((claim, idx) => {
          if (claim.kind === "distribution") {
            const summary = claim.outcomes
              .map((o) =>
                o.probabilityPct != null
                  ? `${o.label} ${o.value} (${o.probabilityPct}%)`
                  : `${o.label} ${o.value}`,
              )
              .join(" · ")
            return (
              <div key={claim.id || idx} className="jf-claim-box">
                <div className="jf-claim-box-head">
                  <span className="jm-pill is-pine">{t("journal.claims.kind.distribution")}</span>
                  <span className="jf-claim-summary-text">{summary}</span>
                  <button
                    type="button"
                    className="jf-del-icon"
                    aria-label={t("journal.claims.removeClaim")}
                    onClick={() => removeClaim(idx)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            )
          }

          if (claim.kind === "condition") {
            const expr =
              claim.metric && claim.op && claim.threshold != null
                ? `${claim.metric} ${claim.op} ${claim.threshold}`
                : ""
            const text = [claim.statement.trim(), expr].filter(Boolean).join(" · ")
            return (
              <div key={claim.id || idx} className="jf-claim-box">
                <div className="jf-claim-box-head">
                  <span className="jm-pill is-bronze">{t(`journal.claims.conditionRole.${claim.role}`)}</span>
                  <span className="jm-pill is-neutral">
                    {t(`journal.claims.conditionStatus.${claim.status}`)}
                  </span>
                  {text && <span className="jf-claim-summary-text">{text}</span>}
                  <button
                    type="button"
                    className="jf-del-icon"
                    aria-label={t("journal.claims.removeClaim")}
                    onClick={() => removeClaim(idx)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            )
          }

          return (
            <div key={claim.id || idx} className="jf-claim-box">
              <div className="jf-claim-box-head">
                <span className="jm-pill is-neutral">{t(`journal.claims.argumentSide.${claim.side}`)}</span>
                {claim.pricedIn && (
                  <span className="jm-pill is-neutral">{t(`journal.claims.pricedIn.${claim.pricedIn}`)}</span>
                )}
                {claim.statement.trim() && (
                  <span className="jf-claim-summary-text">{claim.statement.trim()}</span>
                )}
                <button
                  type="button"
                  className="jf-del-icon"
                  aria-label={t("journal.claims.removeClaim")}
                  onClick={() => removeClaim(idx)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </div>
          )
        })}
      </div>
    </details>
  )
}
