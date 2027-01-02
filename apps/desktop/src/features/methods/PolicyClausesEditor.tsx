import { useTranslation } from "react-i18next"
import { Button, Input } from "@openuidev/react-ui"
import { Plus, Trash2 } from "lucide-react"
import { Select } from "../../components/Controls"
import type {
  ConstraintMode,
  GroupFilterKey,
  PolicyClause,
  PolicyMetric,
  PolicyOp,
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

export function createEmptyClause(existing: readonly PolicyClause[]): PolicyClause {
  const existingIds = new Set(existing.map((c) => c.id.trim()).filter(Boolean))
  return {
    id: generateUniqueClauseId(existingIds),
    label: "",
    enforcement: "guidance",
    scope: "portfolio",
    metric: "portfolio.ewma_volatility_pct",
    op: "lte",
    threshold: 22,
    thresholdMax: null,
    filterKey: null,
    filterValue: null,
    requiredClaimKind: null,
  }
}

export function patchPolicyClause(c: PolicyClause, patch: Partial<PolicyClause>): PolicyClause {
  const next: PolicyClause = { ...c, ...patch }
  if (patch.scope && patch.scope !== c.scope) {
    next.metric = METRICS_BY_SCOPE[patch.scope][0]
    if (patch.scope === "research") {
      next.op = "require"
      next.threshold = null
      next.thresholdMax = null
      next.filterKey = null
      next.filterValue = null
      next.requiredClaimKind = next.requiredClaimKind ?? "condition_invalidation"
    } else {
      if (next.op === "require") next.op = "lte"
      next.requiredClaimKind = null
      if (patch.scope === "group") {
        next.filterKey = next.filterKey ?? "market"
        next.filterValue = next.filterValue ?? "US"
      } else {
        next.filterKey = null
        next.filterValue = null
      }
    }
  }
  if (next.op !== "between") {
    next.thresholdMax = null
  }
  return next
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

function parseOptNum(raw: string): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const n = Number(trimmed)
  return Number.isFinite(n) ? n : null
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

  function updateClause(idx: number, patch: Partial<PolicyClause>) {
    onChange(clauses.map((c, i) => (i === idx ? patchPolicyClause(c, patch) : c)))
  }

  function addQuickClause(preset: "vol" | "group" | "claim") {
    const base = createEmptyClause(clauses)
    if (preset === "vol") {
      onChange([
        ...clauses,
        {
          ...base,
          label: t("methods.clauses.quickVolLabel"),
          enforcement: "guidance",
          scope: "portfolio",
          metric: "portfolio.ewma_volatility_pct",
          op: "lte",
          threshold: 22,
        },
      ])
    } else if (preset === "group") {
      onChange([
        ...clauses,
        patchPolicyClause(base, {
          label: t("methods.clauses.quickGroupLabel"),
          enforcement: "guidance",
          scope: "group",
          metric: "group.weight_pct",
          op: "lte",
          threshold: 30,
          filterKey: "market",
          filterValue: "HK",
        }),
      ])
    } else {
      onChange([
        ...clauses,
        patchPolicyClause(base, {
          label: t("methods.clauses.quickClaimLabel"),
          enforcement: "guidance",
          scope: "research",
          requiredClaimKind: "condition_invalidation",
        }),
      ])
    }
  }

  const content = (
    <div className="method-clauses-list">
      <div className="method-clause-quick">
        <Button
          size="extra-small"
          variant="secondary"
          disabled={clauses.length >= 16}
          iconLeft={<Plus size={11} />}
          onClick={() => addQuickClause("vol")}
        >
          {t("methods.clauses.quickVol")}
        </Button>
        <Button
          size="extra-small"
          variant="secondary"
          disabled={clauses.length >= 16}
          iconLeft={<Plus size={11} />}
          onClick={() => addQuickClause("group")}
        >
          {t("methods.clauses.quickGroup")}
        </Button>
        <Button
          size="extra-small"
          variant="secondary"
          disabled={clauses.length >= 16}
          iconLeft={<Plus size={11} />}
          onClick={() => addQuickClause("claim")}
        >
          {t("methods.clauses.quickClaim")}
        </Button>
      </div>
      {clauses.map((c, idx) => (
        <div key={c.id} className="method-clause-row">
          <div className="method-clause-top">
            <Input
              placeholder={t("methods.clauses.labelPlaceholder")}
              value={c.label}
              onChange={(e) => updateClause(idx, { label: e.target.value })}
            />
            <Select
              size="md"
              value={c.enforcement}
              onChange={(e) => updateClause(idx, { enforcement: e.target.value as ConstraintMode })}
            >
              <option value="guidance">{t("methods.constraints.mode.guidance")}</option>
              <option value="strict">{t("methods.constraints.mode.strict")}</option>
            </Select>
            <button
              type="button"
              className="jf-del-icon"
              aria-label={t("methods.clauses.remove")}
              onClick={() => onChange(clauses.filter((_, i) => i !== idx))}
            >
              <Trash2 size={14} />
            </button>
          </div>
          <div className="method-clause-fields">
            <Select
              size="md"
              value={c.scope}
              onChange={(e) => updateClause(idx, { scope: e.target.value as PolicyScope })}
            >
              <option value="portfolio">{t("methods.clauses.scope.portfolio")}</option>
              <option value="group">{t("methods.clauses.scope.group")}</option>
              <option value="research">{t("methods.clauses.scope.research")}</option>
            </Select>
            <Select
              size="md"
              value={c.metric}
              onChange={(e) => updateClause(idx, { metric: e.target.value as PolicyMetric })}
            >
              {METRICS_BY_SCOPE[c.scope].map((m) => (
                <option key={m} value={m}>
                  {t(`methods.clauses.metric.${m}`)}
                </option>
              ))}
            </Select>
            {c.scope === "research" ? (
              <Select
                size="md"
                value={c.requiredClaimKind ?? "condition_invalidation"}
                onChange={(e) =>
                  updateClause(idx, { requiredClaimKind: e.target.value as RequiredClaimKind })
                }
              >
                {REQUIRED_CLAIM_KINDS.map((kind) => (
                  <option key={kind} value={kind}>
                    {t(`methods.clauses.claimKind.${kind}`)}
                  </option>
                ))}
              </Select>
            ) : (
              <>
                <Select
                  size="md"
                  value={c.op}
                  onChange={(e) => updateClause(idx, { op: e.target.value as PolicyOp })}
                >
                  <option value="lte">≤</option>
                  <option value="gte">≥</option>
                  <option value="between">{t("methods.clauses.opBetween")}</option>
                </Select>
                <Input
                  type="number"
                  step={c.metric === "group.count" ? "1" : "0.5"}
                  placeholder={t("methods.clauses.threshold")}
                  value={c.threshold !== null && c.threshold !== undefined ? String(c.threshold) : ""}
                  onChange={(e) => updateClause(idx, { threshold: parseOptNum(e.target.value) })}
                />
                {c.op === "between" && (
                  <Input
                    type="number"
                    step={c.metric === "group.count" ? "1" : "0.5"}
                    placeholder={t("methods.clauses.thresholdMax")}
                    value={
                      c.thresholdMax !== null && c.thresholdMax !== undefined ? String(c.thresholdMax) : ""
                    }
                    onChange={(e) => updateClause(idx, { thresholdMax: parseOptNum(e.target.value) })}
                  />
                )}
              </>
            )}
          </div>
          {c.scope === "group" && (
            <div className="method-clause-fields">
              <Select
                size="md"
                value={c.filterKey ?? "market"}
                onChange={(e) => updateClause(idx, { filterKey: e.target.value as GroupFilterKey })}
              >
                {GROUP_FILTER_KEYS.map((fk) => (
                  <option key={fk} value={fk}>
                    {t(`methods.clauses.filter.${fk}`)}
                  </option>
                ))}
              </Select>
              <Input
                placeholder={t("methods.clauses.filterValuePlaceholder")}
                value={c.filterValue ?? ""}
                onChange={(e) => updateClause(idx, { filterValue: e.target.value })}
              />
            </div>
          )}
        </div>
      ))}
    </div>
  )

  if (embedded) {
    return (
      <div className="method-clauses-embedded">
        <div className="method-clauses-embedded-head">
          <span>{t("methods.clauses.heading")}</span>
          {clauses.length > 0 && <span className="jm-pill is-neutral">{clauses.length}</span>}
        </div>
        {content}
      </div>
    )
  }

  return (
    <details className="method-constraints-editor" open={clauses.length > 0}>
      <summary>
        <span>{t("methods.clauses.heading")}</span>
        <span className="jm-pill is-neutral">{clauses.length}</span>
      </summary>
      <p className="secondary">{t("methods.clauses.desc")}</p>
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
        {clauses.map((c) => (
          <span key={c.id} className={"jm-pill " + (c.enforcement === "strict" ? "is-bronze" : "is-pine")}>
            {c.label}
            {c.filterKey && c.filterValue ? ` [${c.filterKey}=${c.filterValue}]` : ""}
            {c.op === "require" && c.requiredClaimKind
              ? ` · ${t(`methods.clauses.claimKind.${c.requiredClaimKind}`)}`
              : c.threshold !== null && c.threshold !== undefined
                ? ` · ${c.op === "between" ? `${c.threshold}–${c.thresholdMax}` : `${c.op === "gte" ? "≥" : "≤"} ${c.threshold}`}`
                : ""}
          </span>
        ))}
      </div>
    </div>
  )
}
