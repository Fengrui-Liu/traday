import { useTranslation } from "react-i18next"
import { Button, Input, TextArea } from "@openuidev/react-ui"
import { Plus, Trash2 } from "lucide-react"
import { Select } from "../../components/Controls"
import type {
  ArgumentSide,
  ClaimAuthor,
  ConditionRole,
  ConditionStatus,
  HorizonUnit,
  PredicateOp,
  PricedInStatus,
  ResearchClaim,
  ScenarioOutcome,
} from "./types"

function parseNum(raw: string): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const n = Number(trimmed)
  return Number.isFinite(n) ? n : null
}

export function updateDistributionHorizon(
  claim: Extract<ResearchClaim, { kind: "distribution" }>,
  patch: { horizonDays?: number | null; horizonUnit?: HorizonUnit },
): Extract<ResearchClaim, { kind: "distribution" }> {
  return {
    ...claim,
    ...patch,
    targetDate: "",
    calendarVersion: "",
  }
}

export function clearDerivedClaimTargetDates(claims: ResearchClaim[]): ResearchClaim[] {
  return claims.map((c) =>
    c.kind === "distribution" && c.horizonDays != null ? { ...c, targetDate: "", calendarVersion: "" } : c,
  )
}

function nextId(prefix: string, existing: ResearchClaim[]): string {
  let n = existing.length + 1
  const used = new Set(existing.map((c) => c.id))
  while (used.has(`${prefix}-${n}`)) n += 1
  return `${prefix}-${n}`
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

  function addDistribution() {
    const item: ResearchClaim = {
      kind: "distribution",
      id: nextId("dist", claims),
      metric: "price",
      role: "valuation",
      horizonDays: 90,
      horizonUnit: "calendar_days",
      targetDate: "",
      calendarVersion: "",
      outcomes: [
        { label: t("journal.tier.bear"), value: 80, probabilityPct: 25, assumptions: [] },
        { label: t("journal.tier.base"), value: 100, probabilityPct: 50, assumptions: [] },
        { label: t("journal.tier.bull"), value: 125, probabilityPct: 25, assumptions: [] },
      ],
      comparabilityKey: "",
    }
    onChange([...claims, item])
  }

  function addCondition() {
    const item: ResearchClaim = {
      kind: "condition",
      id: nextId("cond", claims),
      role: "invalidation",
      statement: "",
      metric: null,
      op: null,
      threshold: null,
      validUntil: "",
      fillProbabilityPct: null,
      status: "pending",
    }
    onChange([...claims, item])
  }

  function addArgument() {
    const item: ResearchClaim = {
      kind: "argument",
      id: nextId("arg", claims),
      side: "bear",
      author: "user",
      pricedIn: null,
      statement: "",
      sourceUrl: "",
    }
    onChange([...claims, item])
  }

  function updateClaim(idx: number, nextItem: ResearchClaim) {
    onChange(claims.map((c, i) => (i === idx ? nextItem : c)))
  }

  function removeClaim(idx: number) {
    onChange(claims.filter((_, i) => i !== idx))
  }

  return (
    <details className="jf-claims-editor" open={defaultOpen || undefined}>
      <summary className="jf-claims-summary">
        <span>{t("journal.claims.heading")}</span>
        <span className="jm-pill is-neutral">{t("journal.claims.count", { count: claims.length })}</span>
      </summary>

      <div className="jf-claims-toolbar">
        <Button
          size="extra-small"
          variant="secondary"
          iconLeft={<Plus size={12} />}
          onClick={addDistribution}
        >
          {t("journal.claims.addDistribution")}
        </Button>
        <Button size="extra-small" variant="secondary" iconLeft={<Plus size={12} />} onClick={addCondition}>
          {t("journal.claims.addCondition")}
        </Button>
        <Button size="extra-small" variant="secondary" iconLeft={<Plus size={12} />} onClick={addArgument}>
          {t("journal.claims.addArgument")}
        </Button>
      </div>

      {claims.length > 0 && (
        <div className="jf-claims-items">
          {claims.map((claim, idx) => {
            if (claim.kind === "distribution") {
              const probCount = claim.outcomes.filter(
                (o) => o.probabilityPct !== null && o.probabilityPct !== undefined,
              ).length
              const probSum = claim.outcomes.reduce((s, o) => s + (o.probabilityPct ?? 0), 0)
              const probWarning =
                probCount > 0 && (probCount !== claim.outcomes.length || Math.abs(probSum - 100) > 0.05)

              const updateOutcome = (oIdx: number, patch: Partial<ScenarioOutcome>) => {
                updateClaim(idx, {
                  ...claim,
                  outcomes: claim.outcomes.map((o, i) => (i === oIdx ? { ...o, ...patch } : o)),
                })
              }
              return (
                <div key={claim.id || idx} className="jf-claim-box">
                  <div className="jf-claim-box-head">
                    <span className="jm-pill is-pine">{t("journal.claims.kind.distribution")}</span>
                    {probCount > 0 && (
                      <span className={"jf-prob-hint" + (probWarning ? " is-warn" : "")}>
                        {t("journal.claims.probSumHint", { sum: Number(probSum.toFixed(1)) })}
                      </span>
                    )}
                    <button
                      type="button"
                      className="jf-del-icon"
                      aria-label={t("journal.claims.removeClaim")}
                      onClick={() => removeClaim(idx)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                  <div className="jf-grid-4">
                    <label>
                      {t("journal.claims.fieldMetric")}
                      <Input
                        value={claim.metric}
                        onChange={(e) => updateClaim(idx, { ...claim, metric: e.target.value })}
                      />
                    </label>
                    <label>
                      {t("journal.claims.fieldRole")}
                      <Input
                        value={claim.role}
                        onChange={(e) => updateClaim(idx, { ...claim, role: e.target.value })}
                      />
                    </label>
                    <label>
                      {t("journal.modal.targetHorizon")}
                      <Input
                        type="number"
                        min={1}
                        max={1095}
                        value={claim.horizonDays ?? ""}
                        onChange={(e) =>
                          updateClaim(
                            idx,
                            updateDistributionHorizon(claim, { horizonDays: parseNum(e.target.value) }),
                          )
                        }
                      />
                    </label>
                    <label>
                      {t("journal.modal.horizonUnit")}
                      <Select
                        size="md"
                        fullWidth
                        value={claim.horizonUnit}
                        onChange={(e) =>
                          updateClaim(
                            idx,
                            updateDistributionHorizon(claim, {
                              horizonUnit: e.target.value as HorizonUnit,
                            }),
                          )
                        }
                      >
                        <option value="calendar_days">{t("journal.horizonUnit.calendar_days")}</option>
                        <option value="us_trading_days">{t("journal.horizonUnit.us_trading_days")}</option>
                      </Select>
                    </label>
                  </div>

                  <div className="jf-outcomes-list">
                    {claim.outcomes.map((o, oIdx) => (
                      <div key={oIdx} className="jf-outcome-row">
                        <Input
                          placeholder={t("journal.claims.outcomeLabel")}
                          value={o.label}
                          onChange={(e) => updateOutcome(oIdx, { label: e.target.value })}
                        />
                        <Input
                          type="number"
                          step="any"
                          placeholder={t("journal.claims.outcomeValue")}
                          value={Number.isFinite(o.value) ? o.value : ""}
                          onChange={(e) => {
                            const v = parseNum(e.target.value)
                            updateOutcome(oIdx, { value: v ?? 0 })
                          }}
                        />
                        <Input
                          type="number"
                          step="any"
                          min={0}
                          max={100}
                          placeholder={t("journal.claims.outcomeProb")}
                          value={o.probabilityPct ?? ""}
                          onChange={(e) => updateOutcome(oIdx, { probabilityPct: parseNum(e.target.value) })}
                        />
                        <button
                          type="button"
                          className="jf-del-icon"
                          disabled={claim.outcomes.length <= 1}
                          aria-label={t("journal.claims.removeOutcome")}
                          onClick={() =>
                            updateClaim(idx, {
                              ...claim,
                              outcomes: claim.outcomes.filter((_, i) => i !== oIdx),
                            })
                          }
                        >
                          <Trash2 size={13} />
                        </button>
                      </div>
                    ))}
                    {claim.outcomes.length < 5 && (
                      <Button
                        size="extra-small"
                        variant="tertiary"
                        iconLeft={<Plus size={11} />}
                        onClick={() => {
                          const lastVal = claim.outcomes[claim.outcomes.length - 1]?.value ?? 100
                          updateClaim(idx, {
                            ...claim,
                            outcomes: [
                              ...claim.outcomes,
                              {
                                label: t("journal.claims.outcomeDefault", {
                                  index: claim.outcomes.length + 1,
                                }),
                                value: Math.round((lastVal + 10) * 100) / 100,
                                probabilityPct: null,
                                assumptions: [],
                              },
                            ],
                          })
                        }}
                      >
                        {t("journal.claims.addOutcome")}
                      </Button>
                    )}
                  </div>
                </div>
              )
            }

            if (claim.kind === "condition") {
              return (
                <div key={claim.id || idx} className="jf-claim-box">
                  <div className="jf-claim-box-head">
                    <span className="jm-pill is-bronze">{t("journal.claims.kind.condition")}</span>
                    <button
                      type="button"
                      className="jf-del-icon"
                      aria-label={t("journal.claims.removeClaim")}
                      onClick={() => removeClaim(idx)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                  <div className="jf-grid-4">
                    <label>
                      {t("journal.claims.fieldRole")}
                      <Select
                        size="md"
                        fullWidth
                        value={claim.role}
                        onChange={(e) =>
                          updateClaim(idx, { ...claim, role: e.target.value as ConditionRole })
                        }
                      >
                        {(
                          [
                            "invalidation",
                            "entry_limit",
                            "breakout_trigger",
                            "review_trigger",
                            "premise",
                          ] as ConditionRole[]
                        ).map((r) => (
                          <option key={r} value={r}>
                            {t(`journal.claims.conditionRole.${r}`)}
                          </option>
                        ))}
                      </Select>
                    </label>
                    <label>
                      {t("journal.claims.fieldStatus")}
                      <Select
                        size="md"
                        fullWidth
                        value={claim.status}
                        onChange={(e) =>
                          updateClaim(idx, { ...claim, status: e.target.value as ConditionStatus })
                        }
                      >
                        {(
                          ["pending", "triggered", "expired", "confirmed", "refuted"] as ConditionStatus[]
                        ).map((st) => (
                          <option key={st} value={st}>
                            {t(`journal.claims.conditionStatus.${st}`)}
                          </option>
                        ))}
                      </Select>
                    </label>
                    <label>
                      {t("journal.claims.fieldValidUntil")}
                      <Input
                        type="date"
                        value={claim.validUntil}
                        onChange={(e) => updateClaim(idx, { ...claim, validUntil: e.target.value })}
                      />
                    </label>
                    <label>
                      {t("journal.claims.fieldFillProb")}
                      <Input
                        type="number"
                        min={0}
                        max={100}
                        step="any"
                        placeholder={t("journal.modal.optional")}
                        value={claim.fillProbabilityPct ?? ""}
                        onChange={(e) =>
                          updateClaim(idx, { ...claim, fillProbabilityPct: parseNum(e.target.value) })
                        }
                      />
                    </label>
                  </div>
                  <div className="jf-grid-3">
                    <label>
                      {t("journal.claims.fieldMetric")}
                      <Input
                        placeholder="price"
                        value={claim.metric ?? ""}
                        onChange={(e) => {
                          const v = e.target.value.trim()
                          updateClaim(idx, {
                            ...claim,
                            metric: v || null,
                            op: v ? (claim.op ?? "lte") : null,
                            threshold: v ? claim.threshold : null,
                          })
                        }}
                      />
                    </label>
                    <label>
                      {t("journal.claims.fieldOp")}
                      <Select
                        size="md"
                        fullWidth
                        value={claim.op ?? ""}
                        onChange={(e) =>
                          updateClaim(idx, {
                            ...claim,
                            op: (e.target.value || null) as PredicateOp | null,
                          })
                        }
                      >
                        <option value="">—</option>
                        <option value="lte">≤</option>
                        <option value="lt">&lt;</option>
                        <option value="gte">≥</option>
                        <option value="gt">&gt;</option>
                      </Select>
                    </label>
                    <label>
                      {t("journal.claims.fieldThreshold")}
                      <Input
                        type="number"
                        step="any"
                        placeholder={t("journal.modal.optional")}
                        value={claim.threshold ?? ""}
                        onChange={(e) => updateClaim(idx, { ...claim, threshold: parseNum(e.target.value) })}
                      />
                    </label>
                  </div>
                  <label>
                    {t("journal.claims.fieldStatement")}
                    <TextArea
                      rows={2}
                      maxLength={600}
                      value={claim.statement}
                      onChange={(e) => updateClaim(idx, { ...claim, statement: e.target.value })}
                    />
                  </label>
                </div>
              )
            }

            return (
              <div key={claim.id || idx} className="jf-claim-box">
                <div className="jf-claim-box-head">
                  <span className="jm-pill is-neutral">{t("journal.claims.kind.argument")}</span>
                  <button
                    type="button"
                    className="jf-del-icon"
                    aria-label={t("journal.claims.removeClaim")}
                    onClick={() => removeClaim(idx)}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
                <div className="jf-grid-3">
                  <label>
                    {t("journal.claims.fieldSide")}
                    <Select
                      size="md"
                      fullWidth
                      value={claim.side}
                      onChange={(e) => updateClaim(idx, { ...claim, side: e.target.value as ArgumentSide })}
                    >
                      {(["bull", "bear", "dissent", "alternative"] as ArgumentSide[]).map((s) => (
                        <option key={s} value={s}>
                          {t(`journal.claims.argumentSide.${s}`)}
                        </option>
                      ))}
                    </Select>
                  </label>
                  <label>
                    {t("journal.claims.fieldAuthor")}
                    <Select
                      size="md"
                      fullWidth
                      value={claim.author}
                      onChange={(e) => updateClaim(idx, { ...claim, author: e.target.value as ClaimAuthor })}
                    >
                      {(["user", "agent", "external"] as ClaimAuthor[]).map((a) => (
                        <option key={a} value={a}>
                          {t(`journal.claims.author.${a}`)}
                        </option>
                      ))}
                    </Select>
                  </label>
                  <label>
                    {t("journal.claims.fieldPricedIn")}
                    <Select
                      size="md"
                      fullWidth
                      value={claim.pricedIn ?? ""}
                      onChange={(e) =>
                        updateClaim(idx, {
                          ...claim,
                          pricedIn: (e.target.value || null) as PricedInStatus | null,
                        })
                      }
                    >
                      <option value="">—</option>
                      {(
                        [
                          "not_priced",
                          "partial",
                          "mostly_priced",
                          "overpriced",
                          "unclear",
                        ] as PricedInStatus[]
                      ).map((p) => (
                        <option key={p} value={p}>
                          {t(`journal.claims.pricedIn.${p}`)}
                        </option>
                      ))}
                    </Select>
                  </label>
                </div>
                <label>
                  {t("journal.claims.fieldStatement")}
                  <TextArea
                    rows={2}
                    maxLength={1200}
                    value={claim.statement}
                    onChange={(e) => updateClaim(idx, { ...claim, statement: e.target.value })}
                  />
                </label>
                <label>
                  {t("journal.claims.fieldSourceUrl")}
                  <Input
                    type="url"
                    placeholder="https://..."
                    value={claim.sourceUrl}
                    onChange={(e) => updateClaim(idx, { ...claim, sourceUrl: e.target.value })}
                  />
                </label>
              </div>
            )
          })}
        </div>
      )}
    </details>
  )
}
