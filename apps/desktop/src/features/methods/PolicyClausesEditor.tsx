import { useTranslation } from "react-i18next"
import { Trash2 } from "lucide-react"
import { Select } from "../../components/Controls"
import type {
  ConstraintMode,
  GroupFilterKey,
  PolicyClause,
  PolicyMetric,
  PolicyScope,
  RequiredClaimKind,
} from "./methods"

export const METRICS_BY_SCOPE: Record<PolicyScope, readonly PolicyMetric[]> = {
  portfolio: ["portfolio.ewma_volatility_pct"],
  group: ["group.weight_pct", "group.count"],
  research: ["research.require_claim"],
}

export const GROUP_FILTER_KEYS: readonly GroupFilterKey[] = ["market", "asset_class", "currency", "symbol"]

export const REQUIRED_CLAIM_KINDS: readonly RequiredClaimKind[] = [
  "condition_invalidation",
  "condition_entry_limit",
  "distribution",
  "distribution_prob_100",
  "argument_bull",
  "argument_bear",
]

function generateUniqueClauseId(existingIds: ReadonlySet<string>): string {
  for (let attempt = 0; attempt < 16; attempt++) {
    const candidate =
      typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
        ? `clause-${crypto.randomUUID().slice(0, 8)}`
        : `clause-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`
    if (!existingIds.has(candidate)) return candidate
  }
  let n = existingIds.size + 1
  while (existingIds.has(`clause-${n}`)) n += 1
  return `clause-${n}`
}

export function normalizeClausesForSave(clauses: readonly PolicyClause[]): PolicyClause[] {
  const usedIds = new Set<string>()
  const out: PolicyClause[] = []
  for (const raw of clauses) {
    const label = raw.label.trim()
    if (!label) continue
    let id = raw.id.trim()
    if (!id || usedIds.has(id)) {
      id = generateUniqueClauseId(usedIds)
    }
    usedIds.add(id)
    out.push({
      ...raw,
      id,
      label,
      threshold: raw.scope === "research" ? null : raw.threshold,
      thresholdMax: raw.scope !== "research" && raw.op === "between" ? raw.thresholdMax : null,
      filterKey: raw.scope === "group" ? raw.filterKey : null,
      filterValue: raw.scope === "group" ? (raw.filterValue?.trim() ?? null) : null,
      requiredClaimKind: raw.scope === "research" ? raw.requiredClaimKind : null,
    })
  }
  return out
}

function formatClauseDetail(c: PolicyClause, t: (key: string) => string): string {
  const filter =
    c.filterKey && c.filterValue ? `${t(`methods.clauses.filter.${c.filterKey}`)}=${c.filterValue}` : ""
  const rule =
    c.op === "require" && c.requiredClaimKind
      ? t(`methods.clauses.claimKind.${c.requiredClaimKind}`)
      : c.threshold !== null && c.threshold !== undefined
        ? c.op === "between"
          ? `${c.threshold}–${c.thresholdMax}`
          : `${c.op === "gte" ? "≥" : "≤"} ${c.threshold}`
        : ""
  return [filter, rule].filter(Boolean).join(" · ")
}

export function PolicyClausesEditor({
  clauses,
  onChange,
  embedded = false,
}: {
  clauses: PolicyClause[]
  onChange: (next: PolicyClause[]) => void
  embedded?: boolean
}) {
  const { t } = useTranslation()
  if (clauses.length === 0) return null

  const updateEnforcement = (idx: number, enforcement: ConstraintMode) =>
    onChange(clauses.map((c, i) => (i === idx ? { ...c, enforcement } : c)))
  const removeClause = (idx: number) => onChange(clauses.filter((_, i) => i !== idx))

  const content = (
    <div className="method-clauses-list">
      <p className="secondary method-clauses-hint">{t("methods.clauses.editorHint")}</p>
      {clauses.map((c, idx) => {
        const detail = formatClauseDetail(c, (k) => t(k as never))
        return (
          <div key={c.id || idx} className="method-clause-row">
            <div className="method-clause-top">
              <div className="method-clause-summary">
                <strong>{c.label}</strong>
                {detail && <span className="secondary">{detail}</span>}
              </div>
              <Select
                size="sm"
                value={c.enforcement}
                onChange={(e) => updateEnforcement(idx, e.target.value as ConstraintMode)}
              >
                <option value="guidance">{t("methods.constraints.mode.guidance")}</option>
                <option value="strict">{t("methods.constraints.mode.strict")}</option>
              </Select>
              <button
                type="button"
                className="jf-del-icon"
                aria-label={t("methods.clauses.remove")}
                onClick={() => removeClause(idx)}
              >
                <Trash2 size={14} />
              </button>
            </div>
          </div>
        )
      })}
    </div>
  )

  if (embedded) {
    return (
      <div className="method-clauses-embedded">
        <div className="method-clauses-embedded-head">
          <span>{t("methods.clauses.heading")}</span>
          <span className="jm-pill is-neutral">{clauses.length}</span>
        </div>
        {content}
      </div>
    )
  }

  return (
    <details className="method-constraints-editor" open>
      <summary>
        <span>{t("methods.clauses.heading")}</span>
        <span className="jm-pill is-neutral">{clauses.length}</span>
      </summary>
      {content}
    </details>
  )
}

export function PolicyClausesStrip({ clauses }: { clauses: PolicyClause[] }) {
  const { t } = useTranslation()
  if (!clauses.length) return null
  return (
    <div className="method-constraints-strip">
      <div className="method-constraints-strip-head">
        <span className="secondary">{t("methods.clauses.heading")}</span>
      </div>
      <div className="method-constraints-pills">
        {clauses.map((c) => {
          const detail = formatClauseDetail(c, (k) => t(k as never))
          return (
            <span key={c.id} className={"jm-pill " + (c.enforcement === "strict" ? "is-bronze" : "is-pine")}>
              {c.label}
              {detail ? ` · ${detail}` : ""}
            </span>
          )
        })}
      </div>
    </div>
  )
}
