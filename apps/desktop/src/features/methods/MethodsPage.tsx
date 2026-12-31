import { listMethods } from "../../lib/ipc/methods"
import { listEntityLinks } from "../../lib/ipc/journal"
import { tagsOf } from "../../lib/tags"
import { useEffect, useMemo, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, IconButton, TextArea } from "@openuidev/react-ui"
import {
  BookOpen,
  History,
  Link2,
  ListChecks,
  MessageSquareText,
  Pencil,
  Plus,
  Quote,
  Sparkles,
  Trash2,
  UserRound,
} from "lucide-react"
import {
  Checkbox,
  EmptyState,
  LoadingPanel,
  PageHeader,
  SearchInput,
  Select,
} from "../../components/Controls"
import { getResolvedLocale } from "../../lib/i18n"
import type { EntityLink } from "../../lib/ipc/generated"
import {
  fresh,
  matchesMethod,
  type ConstraintMode,
  type Method,
  type MethodLibrary,
  type MethodEditorState,
  type PolicyClause,
  type PolicyOp,
  type PolicyScope,
  type PortfolioConstraints,
} from "./methods"
import { getStylePresets, type StylePreset } from "./presets"
import { Modal } from "../../components/Modal"

const CONSTRAINT_FIELDS = [
  ["minCashWeightPct", "methods.constraints.minCash", false, "%"],
  ["minPositionWeightPct", "methods.constraints.minWeight", false, "%"],
  ["maxPositionWeightPct", "methods.constraints.maxWeight", false, "%"],
  ["maxHoldings", "methods.constraints.maxHoldings", true, ""],
  ["maxNewPositions", "methods.constraints.maxNew", true, ""],
  ["maxAdjustedPositions", "methods.constraints.maxAdjusted", true, ""],
  ["maxOneWayTurnoverPct", "methods.constraints.maxTurnover", false, "%"],
  ["maxWeightChangePctPoints", "methods.constraints.maxDelta", false, "pp"],
] as const

const EMPTY_CONSTRAINTS: PortfolioConstraints = {
  mode: "none",
  minCashWeightPct: null,
  minPositionWeightPct: null,
  maxPositionWeightPct: null,
  maxHoldings: null,
  maxNewPositions: null,
  maxAdjustedPositions: null,
  maxOneWayTurnoverPct: null,
  maxWeightChangePctPoints: null,
}

const METRICS_BY_SCOPE = {
  position: ["position.weight_pct", "position.weight_delta_pp"],
  group: ["group.weight_pct", "group.count"],
  portfolio: [
    "portfolio.cash_weight_pct",
    "portfolio.holdings_count",
    "portfolio.new_positions_count",
    "portfolio.adjusted_positions_count",
    "portfolio.one_way_turnover_pct",
    "portfolio.ewma_volatility_pct",
  ],
  research: ["research.require_claim"],
} as const

const CLAIM_KIND_KEY = {
  distribution: "journal.claims.kind.distribution",
  condition: "journal.claims.kind.condition",
  argument: "journal.claims.kind.argument",
} as const

function emptyClause(index: number): PolicyClause {
  return {
    id: `clause-${index + 1}`,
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

function parseOptNum(raw: string, integer: boolean): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const n = Number(trimmed)
  if (!Number.isFinite(n)) return null
  return integer ? Math.trunc(n) : n
}

const icons = { profile: UserRound, rule: ListChecks, experience: BookOpen }
const formatDate = (record: Method) =>
  new Date(record.updatedAt).toLocaleString(getResolvedLocale() === "en" ? "en-US" : "zh-CN", {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  })

export function MethodEditor({
  state,
  library,
  notify,
}: {
  state: MethodEditorState
  library: MethodLibrary
  notify: (s: string) => void
}) {
  const { t } = useTranslation()
  const { original } = state
  const [item, set] = useState(state.value)
  const [constraints, setConstraints] = useState<PortfolioConstraints>(
    () => state.value.constraints ?? EMPTY_CONSTRAINTS,
  )
  const [clauses, setClauses] = useState<PolicyClause[]>(() => state.value.clauses ?? [])
  const presets = useMemo(() => getStylePresets(), [])
  const sep = getResolvedLocale() === "en" ? ", " : "、"
  const [tags, tag] = useState(item.tags.join(sep))
  const [enableOnSave, setEnableOnSave] = useState(() => (original ? original.enabled : true))
  const [error, report] = useState("")
  const [discard, confirmDiscard] = useState(false)
  const profile = item.kind === "profile"
  const supportsClauses = item.kind === "profile" || item.kind === "rule"
  const kindLabel = t(`methods.kind.${item.kind}`)
  const close = () => {
    if (!library.busy) library.edit(undefined)
  }
  const constraintsDirty =
    profile && JSON.stringify(constraints) !== JSON.stringify(state.value.constraints ?? EMPTY_CONSTRAINTS)
  const clausesDirty =
    supportsClauses && JSON.stringify(clauses) !== JSON.stringify(state.value.clauses ?? [])
  function cancel() {
    if (library.busy) return
    if (item !== state.value || tags !== state.value.tags.join(sep) || constraintsDirty || clausesDirty)
      confirmDiscard(true)
    else close()
  }
  function applyPreset(preset: StylePreset) {
    set((old) => ({
      ...old,
      title: !old.title.trim() || old.title.trim() === t("methods.kind.profile") ? preset.title : old.title,
      body: old.body.trim() ? old.body : preset.body,
    }))
    setConstraints({ ...preset.constraints })
    setClauses(preset.clauses.map((c) => ({ ...c })))
    notify(t("methods.preset.appliedToast", { name: preset.title }))
  }
  function updateClause(idx: number, patch: Partial<PolicyClause>) {
    setClauses((prev) =>
      prev.map((c, i) => {
        if (i !== idx) return c
        const next = { ...c, ...patch }
        if (patch.scope && patch.scope !== c.scope) {
          const allowed = METRICS_BY_SCOPE[patch.scope]
          next.metric = allowed[0]
          if (patch.scope === "research") {
            next.op = "require"
            next.threshold = null
            next.thresholdMax = null
            next.filterKey = null
            next.filterValue = null
            next.requiredClaimKind = next.requiredClaimKind ?? "condition"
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
        return next
      }),
    )
  }
  const invalid = library.busy || !item.title.trim() || !item.body.trim()
  async function submit(enabled: boolean) {
    if (invalid) return
    try {
      const cleanedClauses = supportsClauses
        ? clauses
            .filter((c) => c.label.trim().length > 0)
            .map((c, idx) => ({
              ...c,
              id: c.id.trim() || `clause-${idx + 1}`,
              label: c.label.trim(),
            }))
        : []
      const saved = await library.persist({
        ...item,
        tags: tagsOf(tags),
        enabled,
        constraints: profile ? constraints : null,
        clauses: cleanedClauses,
      })
      if (!saved) return
      library.select(saved.kind, saved.id)
      state.after?.(saved)
      library.edit(undefined)
      notify(enabled ? t("methods.toast.savedEnabled") : t("methods.toast.saved"))
    } catch (e) {
      report(String(e))
    }
  }
  return (
    <Modal
      title={
        discard
          ? t("methods.editor.discardTitle")
          : state.after
            ? t("methods.editor.reviewTitle", { kind: kindLabel })
            : original
              ? t("methods.editor.editTitle", { kind: kindLabel })
              : t("methods.editor.newTitle", { kind: kindLabel })
      }
      close={discard ? () => confirmDiscard(false) : cancel}
    >
      {discard ? (
        <div className="actions">
          <Button variant="tertiary" size="small" onClick={() => confirmDiscard(false)}>
            {t("common.keepEditing")}
          </Button>
          <Button buttonType="destructive" size="small" onClick={close}>
            {t("methods.editor.discardConfirm")}
          </Button>
        </div>
      ) : (
        <div className="method-form">
          {state.after && original && (
            <details open>
              <summary>{t("methods.editor.originalContent", { rev: original.revision })}</summary>
              <p className="prose">{original.body}</p>
            </details>
          )}
          {item.quote && <blockquote>“{item.quote}”</blockquote>}
          {profile && (
            <div className="method-presets-bar">
              <div className="method-presets-head">
                <Sparkles size={13} />
                <span>{t("methods.preset.heading")}</span>
              </div>
              <div className="method-presets-grid">
                {presets.map((preset) => (
                  <button
                    key={preset.id}
                    type="button"
                    className="method-preset-btn"
                    onClick={() => applyPreset(preset)}
                  >
                    <b>{preset.title}</b>
                    <span>{preset.summary}</span>
                  </button>
                ))}
              </div>
            </div>
          )}
          <label>
            {profile ? t("methods.editor.profileTitleLabel") : t("methods.editor.titleLabel")}
            <Input
              autoFocus={!profile}
              aria-label={t("methods.editor.titleAria")}
              maxLength={80}
              value={item.title}
              onChange={(e) => set({ ...item, title: e.target.value })}
            />
          </label>
          <label>
            {profile
              ? t("methods.editor.bodyProfile")
              : item.kind === "rule"
                ? t("methods.editor.bodyRule")
                : t("methods.editor.bodyExp")}
            <TextArea
              autoFocus={profile}
              rows={profile ? 7 : 5}
              aria-label={t("methods.editor.bodyAria")}
              placeholder={t(`methods.empty.${item.kind}`)}
              maxLength={6000}
              value={item.body}
              onChange={(e) => set({ ...item, body: e.target.value })}
            />
          </label>
          {profile && (
            <details className="method-constraints-editor" open={constraints.mode !== "none"}>
              <summary>
                <span>{t("methods.constraints.heading")}</span>
                {constraints.mode !== "none" && (
                  <span className="jm-pill is-pine">{t(`methods.constraints.mode.${constraints.mode}`)}</span>
                )}
              </summary>
              <p className="secondary">{t("methods.constraints.desc")}</p>
              <div className="method-constraints-grid">
                <label>
                  {t("methods.constraints.modeLabel")}
                  <Select
                    size="md"
                    fullWidth
                    value={constraints.mode}
                    onChange={(e) =>
                      setConstraints({ ...constraints, mode: e.target.value as ConstraintMode })
                    }
                  >
                    <option value="none">{t("methods.constraints.mode.none")}</option>
                    <option value="guidance">{t("methods.constraints.mode.guidance")}</option>
                    <option value="strict">{t("methods.constraints.mode.strict")}</option>
                  </Select>
                </label>
                {CONSTRAINT_FIELDS.map(([field, labelKey, isInt]) => (
                  <label key={field}>
                    {t(labelKey)}
                    <Input
                      type="number"
                      step={isInt ? "1" : "0.5"}
                      min={0}
                      max={isInt ? 500 : 100}
                      disabled={constraints.mode === "none"}
                      placeholder={t("journal.modal.optional")}
                      value={
                        constraints[field] !== null && constraints[field] !== undefined
                          ? String(constraints[field])
                          : ""
                      }
                      onChange={(e) =>
                        setConstraints({
                          ...constraints,
                          [field]: parseOptNum(e.target.value, isInt),
                        })
                      }
                    />
                  </label>
                ))}
              </div>
            </details>
          )}
          {supportsClauses && (
            <details className="method-constraints-editor" open={clauses.length > 0}>
              <summary>
                <span>{t("methods.clauses.heading")}</span>
                <span className="jm-pill is-neutral">{clauses.length}</span>
              </summary>
              <p className="secondary">{t("methods.clauses.desc")}</p>
              <div className="method-clauses-list">
                {clauses.map((c, idx) => (
                  <div key={`${c.id}-${idx}`} className="method-clause-row">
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
                        onClick={() => setClauses((prev) => prev.filter((_, i) => i !== idx))}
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
                        <option value="position">{t("methods.clauses.scope.position")}</option>
                        <option value="research">{t("methods.clauses.scope.research")}</option>
                      </Select>
                      <Select
                        size="md"
                        value={c.metric}
                        onChange={(e) => updateClause(idx, { metric: e.target.value })}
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
                          value={c.requiredClaimKind ?? "condition"}
                          onChange={(e) => updateClause(idx, { requiredClaimKind: e.target.value })}
                        >
                          <option value="distribution">{t("journal.claims.kind.distribution")}</option>
                          <option value="condition">{t("journal.claims.kind.condition")}</option>
                          <option value="argument">{t("journal.claims.kind.argument")}</option>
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
                            step="0.5"
                            placeholder={t("methods.clauses.threshold")}
                            value={
                              c.threshold !== null && c.threshold !== undefined ? String(c.threshold) : ""
                            }
                            onChange={(e) =>
                              updateClause(idx, { threshold: parseOptNum(e.target.value, false) })
                            }
                          />
                          {c.op === "between" && (
                            <Input
                              type="number"
                              step="0.5"
                              placeholder={t("methods.clauses.thresholdMax")}
                              value={
                                c.thresholdMax !== null && c.thresholdMax !== undefined
                                  ? String(c.thresholdMax)
                                  : ""
                              }
                              onChange={(e) =>
                                updateClause(idx, { thresholdMax: parseOptNum(e.target.value, false) })
                              }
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
                          onChange={(e) => updateClause(idx, { filterKey: e.target.value })}
                        >
                          <option value="market">{t("methods.clauses.filter.market")}</option>
                          <option value="asset_class">{t("methods.clauses.filter.asset_class")}</option>
                          <option value="currency">{t("methods.clauses.filter.currency")}</option>
                          <option value="symbol">{t("methods.clauses.filter.symbol")}</option>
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
                <Button
                  size="small"
                  variant="tertiary"
                  disabled={clauses.length >= 16}
                  iconLeft={<Plus size={12} />}
                  onClick={() => setClauses((prev) => [...prev, emptyClause(prev.length)])}
                >
                  {t("methods.clauses.add")}
                </Button>
              </div>
            </details>
          )}
          {!profile && (
            <>
              <label>
                {t("methods.scopeHeading")}
                <Input
                  aria-label={t("methods.scopeHeading")}
                  placeholder={t("methods.editor.scopePlaceholder")}
                  maxLength={180}
                  value={item.scope}
                  onChange={(e) => set({ ...item, scope: e.target.value })}
                />
              </label>
              <div className="form-pair">
                <label>
                  {t("methods.editor.groupLabel")}
                  <Input
                    placeholder={t("methods.editor.groupPlaceholder")}
                    list="method-groups"
                    aria-label={t("methods.editor.groupLabel")}
                    maxLength={40}
                    value={item.group}
                    onChange={(e) => set({ ...item, group: e.target.value })}
                  />
                </label>
                <datalist id="method-groups">
                  {[...new Set(library.items.map((m) => m.group).filter(Boolean))].map((g) => (
                    <option key={g} value={g} />
                  ))}
                </datalist>
                <label>
                  {t("methods.editor.tagsLabel")}
                  <Input
                    aria-label={t("methods.editor.tagsLabel")}
                    placeholder={t("methods.editor.tagsPlaceholder")}
                    value={tags}
                    onChange={(e) => tag(e.target.value)}
                  />
                </label>
              </div>
            </>
          )}
          <Checkbox
            className="method-enable-check"
            checked={enableOnSave}
            disabled={library.busy}
            onChange={(e) => setEnableOnSave(e.target.checked)}
          >
            <span>{t("methods.editor.enableAfterSave")}</span>
          </Checkbox>
          <p className="secondary">{t("methods.editor.enabledNote")}</p>
          {error && (
            <p role="alert" className="notice">
              {error}
            </p>
          )}
          <div className="actions">
            <Button size="small" variant="tertiary" disabled={library.busy} onClick={cancel}>
              {t("common.cancel")}
            </Button>
            <Button size="small" disabled={invalid} onClick={() => void submit(enableOnSave)}>
              {t("common.save")}
            </Button>
          </div>
        </div>
      )}
    </Modal>
  )
}

function Detail({
  item,
  library,
  ask,
  notify,
}: {
  item: Method
  library: MethodLibrary
  ask: () => void
  notify: (s: string) => void
}) {
  const { t } = useTranslation()
  const [history, show] = useState<Method[]>()
  const [links, setLinks] = useState<EntityLink[]>([])
  const [confirm, setConfirm] = useState<"delete" | "enable">()
  const { busy, edit, reference } = library

  useEffect(() => {
    let cancelled = false
    void listEntityLinks({ kind: "method", id: item.id, limit: 40 })
      .then((rows) => {
        if (!cancelled) setLinks(rows)
      })
      .catch(() => {
        if (!cancelled) setLinks([])
      })
    return () => {
      cancelled = true
    }
  }, [item.id, item.revision])

  async function change(remove = false) {
    try {
      const saved = await library.persist({ ...item, enabled: !item.enabled }, remove)
      library.filterBy("all")
      setConfirm(undefined)
      notify(
        !saved
          ? t("common.deleted")
          : saved.enabled
            ? t("methods.toast.enabled")
            : t("methods.toast.disabled"),
      )
    } catch (e) {
      setConfirm(undefined)
      notify(String(e))
    }
  }
  const citing = reference?.id === item.id
  return (
    <article className="method-detail">
      <div className="detail-top">
        <span className={"jm-pill " + (item.enabled ? "is-pine" : "is-neutral")}>
          {item.enabled ? t("common.enabled") : t("common.disabled")}
        </span>
        <span className="secondary">
          {t("methods.version", { rev: item.revision })} · {formatDate(item)}
        </span>
        <IconButton
          aria-label={t("methods.history")}
          title={t("methods.history")}
          icon={<History size={16} />}
          size="small"
          variant="tertiary"
          onClick={() =>
            void listMethods(item.id)
              .then(show)
              .catch((e) => notify(String(e)))
          }
        />
        <IconButton
          aria-label={t("methods.editMethod")}
          title={t("common.edit")}
          icon={<Pencil size={15} />}
          size="small"
          variant="tertiary"
          onClick={() => edit({ value: item, original: item })}
        />
        <IconButton
          aria-label={t("methods.deleteMethod")}
          title={t("common.delete")}
          icon={<Trash2 size={15} />}
          size="small"
          variant="tertiary"
          onClick={() => setConfirm("delete")}
        />
      </div>
      <h2>{item.title}</h2>
      {(item.group || item.tags.length > 0) && (
        <div className="method-tags">
          {item.group && <strong>{item.group}</strong>}
          {item.tags.map((tg) => (
            <span key={tg} className="jm-pill is-neutral">
              {tg}
            </span>
          ))}
        </div>
      )}
      <p className="prose">{item.body}</p>
      {item.kind === "profile" && item.constraints && item.constraints.mode !== "none" && (
        <div className="method-constraints-strip">
          <div className="method-constraints-strip-head">
            <span className={"jm-pill " + (item.constraints.mode === "strict" ? "is-bronze" : "is-pine")}>
              {t("methods.constraints.summaryBadge", {
                mode: t(`methods.constraints.mode.${item.constraints.mode}`),
              })}
            </span>
          </div>
          <div className="method-constraints-pills">
            {CONSTRAINT_FIELDS.flatMap(([field, labelKey, , suffix]) => {
              const val = item.constraints?.[field]
              return val !== null && val !== undefined
                ? [
                    <span key={field} className="jm-pill is-neutral">
                      {t(labelKey)}: {val}
                      {suffix}
                    </span>,
                  ]
                : []
            })}
          </div>
        </div>
      )}
      {(item.clauses?.length ?? 0) > 0 && (
        <div className="method-constraints-strip">
          <div className="method-constraints-strip-head">
            <span className="secondary">{t("methods.clauses.heading")}</span>
          </div>
          <div className="method-constraints-pills">
            {item.clauses.map((c) => (
              <span
                key={c.id}
                className={"jm-pill " + (c.enforcement === "strict" ? "is-bronze" : "is-pine")}
              >
                {c.label}
                {c.filterKey && c.filterValue ? ` [${c.filterKey}=${c.filterValue}]` : ""}
                {c.op === "require" && c.requiredClaimKind
                  ? ` · ${
                      c.requiredClaimKind in CLAIM_KIND_KEY
                        ? t(CLAIM_KIND_KEY[c.requiredClaimKind as keyof typeof CLAIM_KIND_KEY])
                        : c.requiredClaimKind
                    }`
                  : c.threshold !== null && c.threshold !== undefined
                    ? ` · ${c.op === "between" ? `${c.threshold}–${c.thresholdMax}` : `${c.op === "gte" ? "≥" : "≤"} ${c.threshold}`}`
                    : ""}
              </span>
            ))}
          </div>
        </div>
      )}
      {item.scope && (
        <>
          <h3>{t("methods.scopeHeading")}</h3>
          <p className="prose">{item.scope}</p>
        </>
      )}
      {item.quote && (
        <>
          <h3>{t("methods.quoteHeading")}</h3>
          <blockquote>{item.quote}</blockquote>
        </>
      )}
      {links.length > 0 && (
        <div className="method-links-panel">
          <h3>
            <Link2 size={12} /> {t("links.methodEvidenceHeading", { count: links.length })}
          </h3>
          <div className="method-links-list">
            {links.map((l) => {
              const otherKind = l.fromKind === "method" && l.fromId === item.id ? l.toKind : l.fromKind
              const otherId = l.fromKind === "method" && l.fromId === item.id ? l.toId : l.fromId
              const otherRev = l.fromKind === "method" && l.fromId === item.id ? l.toRev : l.fromRev
              return (
                <div key={l.id} className="method-link-row">
                  <span
                    className={
                      "jm-pill " +
                      (l.relation === "refutes" || l.relation === "ignores_method" ? "is-bronze" : "is-pine")
                    }
                  >
                    {t(`links.relation.${l.relation}`)}
                  </span>
                  <span className="secondary">
                    {t(`links.kind.${otherKind}`)} · {otherId.slice(0, 8)}
                    {otherRev > 0 ? ` v${otherRev}` : ""}
                  </span>
                  {l.note && <span className="method-link-note">{l.note}</span>}
                </div>
              )
            })}
          </div>
        </div>
      )}
      <div className="actions">
        <Button
          size="small"
          disabled={busy}
          variant="secondary"
          onClick={() => (item.enabled ? void change() : setConfirm("enable"))}
        >
          {item.enabled ? t("common.disable") : t("common.enable")}
        </Button>
        <Button
          size="small"
          variant={citing ? "secondary" : "primary"}
          onClick={() => {
            library.refer(citing ? undefined : item)
            if (!citing) ask()
          }}
          iconLeft={<Quote size={14} />}
        >
          {citing ? t("methods.cancelCite") : t("methods.citeInChat")}
        </Button>
      </div>
      {confirm && (
        <Modal
          close={() => !busy && setConfirm(undefined)}
          title={
            confirm === "delete"
              ? t("methods.deleteConfirmTitle", { title: item.title })
              : t("methods.enableConfirmTitle", { title: item.title })
          }
        >
          <p>{confirm === "delete" ? t("methods.deleteConfirmDesc") : t("methods.enableConfirmDesc")}</p>
          <div className="actions">
            <Button size="small" variant="tertiary" onClick={() => setConfirm(undefined)} disabled={busy}>
              {t("common.cancel")}
            </Button>
            <Button
              size="small"
              disabled={busy}
              buttonType={confirm === "delete" ? "destructive" : undefined}
              onClick={() => void change(confirm === "delete")}
            >
              {confirm === "delete" ? t("common.confirmDelete") : t("methods.confirmEnable")}
            </Button>
          </div>
        </Modal>
      )}
      {history && (
        <Modal title={t("methods.history")} close={() => show(undefined)}>
          {history.map((m) => (
            <section className="method-version" key={m.revision}>
              <strong>
                {t("methods.version", { rev: m.revision })} ·{" "}
                {m.enabled ? t("common.enabled") : t("common.disabled")}
              </strong>{" "}
              <small>{formatDate(m)}</small>
              <h3>{m.title}</h3>
              <p className="prose">{m.body}</p>
              {[m.group, ...m.tags, m.scope].filter(Boolean).join(" · ")}
              {m.quote && <blockquote>{m.quote}</blockquote>}
              {item.revision !== m.revision && (
                <Button
                  size="small"
                  variant="secondary"
                  onClick={() => {
                    show(undefined)
                    edit({ original: item, value: { ...m, revision: item.revision, enabled: item.enabled } })
                  }}
                >
                  {t("methods.useThisVersion")}
                </Button>
              )}
            </section>
          ))}
        </Modal>
      )}
    </article>
  )
}

export function MethodsPage({
  library,
  ask,
  canRead,
  settings,
  notify,
}: {
  library: MethodLibrary
  canRead: boolean
  settings: () => void
  ask: () => void
  notify: (s: string) => void
}) {
  const { t } = useTranslation()
  const { kind, term, search, filter, filterBy, items, loading, error, refer } = library
  const group = items.filter((m) => m.kind === kind)
  const profile = kind === "profile"
  const singleProfile = profile && group.length <= 1
  const visible = group.filter(
    (m) => matchesMethod(m, term) && (filter === "all" || filter === (m.enabled ? "enabled" : "disabled")),
  )
  const active = visible.find((m) => m.id === library.selected) ?? visible[0]
  const index = useRef<HTMLDivElement>(null)
  useEffect(() => {
    index.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: "nearest" })
  }, [active?.id])
  const Icon = icons[kind]
  const kindLabel = t(`methods.kind.${kind}`)
  const enabledCount = group.filter((m) => m.enabled).length
  const countsByKind = {
    experience: items.filter((m) => m.kind === "experience").length,
    rule: items.filter((m) => m.kind === "rule").length,
    profile: items.filter((m) => m.kind === "profile").length,
  }
  const subtitle =
    profile && group.length === 0
      ? t("methods.profileEmptyHeading")
      : t("methods.enabledRatio", { enabled: enabledCount, total: group.length })

  return (
    <div className="wp-page methods-page">
      {/* Row 1: Unified Workspace Title & Primary CTA */}
      <PageHeader
        className="work-title"
        title={t("methods.title")}
        subtitle={subtitle}
        actions={
          <Button
            size="small"
            disabled={loading || !!error}
            onClick={() => library.edit({ value: fresh(kind) })}
            iconLeft={<Plus size={14} />}
          >
            {t(`methods.create.${kind}`)}
          </Button>
        }
      />

      {/* Row 2: Unified Flush Category Tabs, Status Filter & Search Bar */}
      <div className="wp-bar">
        <div className="wp-bar-left" role="tablist" aria-label={t("methods.categoryAria")}>
          {(["experience", "rule", "profile"] as const).map((k) => (
            <button
              key={k}
              type="button"
              role="tab"
              aria-label={t(`methods.kind.${k}`)}
              aria-selected={kind === k}
              className={"wp-tab" + (kind === k ? " is-active" : "")}
              onClick={() => library.select(k)}
            >
              {t(`methods.kind.${k}`)}
              <span>{countsByKind[k]}</span>
            </button>
          ))}
        </div>

        {!singleProfile && (
          <div className="wp-bar-tools">
            <Select
              aria-label={t("methods.filterAria")}
              value={filter}
              onChange={(e) => {
                filterBy(e.target.value)
                refer(undefined)
              }}
            >
              <option value="all">{t("common.all")}</option>
              <option value="enabled">{t("common.enabled")}</option>
              <option value="disabled">{t("common.disabled")}</option>
            </Select>

            <SearchInput
              aria-label={t("methods.searchAria")}
              placeholder={t("methods.searchPlaceholder")}
              value={term}
              onChange={(e) => {
                search(e.target.value)
                refer(undefined)
              }}
            />
          </div>
        )}
      </div>

      {!canRead && (
        <div className="wp-banner">
          <span>{t("methods.autoReadOff")}</span>
          <Button size="small" variant="secondary" onClick={settings}>
            {t("nav.settings")}
          </Button>
        </div>
      )}

      <div className="wp-scroll methods-scroll">
        {loading ? (
          <LoadingPanel label={t("common.loading")} />
        ) : error ? (
          <div className="notice" role="alert">
            {error}{" "}
            <Button size="small" onClick={() => void library.refresh()}>
              {t("common.retry")}
            </Button>
          </div>
        ) : !group.length ? (
          <EmptyState
            icon={<Icon size={20} strokeWidth={1.7} />}
            title={
              profile ? t("methods.profileEmptyHeading") : t("methods.emptyHeading", { kind: kindLabel })
            }
            description={t(`methods.empty.${kind}`)}
            actions={
              <Button
                size="small"
                variant="secondary"
                onClick={ask}
                iconLeft={<MessageSquareText size={14} />}
              >
                {t("methods.chatWithAssistant")}
              </Button>
            }
          />
        ) : (
          <div className={"method-layout" + (singleProfile ? " single" : "")}>
            {!singleProfile && (
              <div className="method-index" ref={index}>
                {visible.map((m) => (
                  <Button
                    key={m.id}
                    size="small"
                    variant="tertiary"
                    aria-pressed={active?.id === m.id}
                    className="method-row"
                    onClick={() => {
                      library.setSelected(m.id)
                      refer(undefined)
                    }}
                  >
                    <span className="method-row-title">
                      {m.enabled && <i />}
                      {m.title}
                    </span>
                    <small>{[m.group, ...m.tags].filter(Boolean).join(" · ") || m.scope || m.body}</small>
                  </Button>
                ))}
              </div>
            )}
            {active ? (
              <Detail
                key={active.id + "-" + active.revision}
                item={active}
                library={library}
                ask={ask}
                notify={notify}
              />
            ) : (
              <EmptyState
                description={t("methods.noMatch")}
                actions={
                  <Button size="small" variant="secondary" onClick={() => library.select(kind)}>
                    {t("methods.clearFilter")}
                  </Button>
                }
              />
            )}
          </div>
        )}
      </div>
    </div>
  )
}
