import {
  getResearchProtocol,
  listMethods,
  saveResearchProtocol,
  type ResearchProtocol,
} from "../../lib/ipc/methods"
import { listEntityLinks } from "../../lib/ipc/journal"
import { localizeIpcMessage } from "../../lib/ipc/invoke"
import { tagsOf } from "../../lib/tags"
import { useEffect, useMemo, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, IconButton, TextArea } from "@openuidev/react-ui"
import { MarkdownText } from "../../components/MarkdownText"
import {
  ArrowUpRight,
  History,
  Link2,
  ListChecks,
  Pencil,
  Plus,
  Quote,
  RotateCcw,
  SlidersHorizontal,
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
import type { EntityLink, JournalEntry } from "../../lib/ipc/generated"
import {
  fresh,
  matchesMethod,
  selectActiveProfile,
  type ConstraintMode,
  type Method,
  type MethodEditorState,
  type MethodLibrary,
  type PolicyClause,
  type PortfolioConstraints,
} from "./methods"
import { normalizeClausesForSave, PolicyClausesEditor, PolicyClausesStrip } from "./PolicyClausesEditor"
import { getStylePresets, type StylePreset } from "./presets"
import { Modal } from "../../components/Modal"

const CORE_CONSTRAINT_FIELDS = [
  ["minCashWeightPct", "methods.constraints.minCash", false, "%"],
  ["maxPositionWeightPct", "methods.constraints.maxWeight", false, "%"],
  ["maxHoldings", "methods.constraints.maxHoldings", true, ""],
] as const

const ADVANCED_CONSTRAINT_FIELDS = [
  ["minPositionWeightPct", "methods.constraints.minWeight", false, "%"],
  ["maxOneWayTurnoverPct", "methods.constraints.maxTurnover", false, "%"],
  ["maxWeightChangePctPoints", "methods.constraints.maxDelta", false, "pp"],
  ["maxNewPositions", "methods.constraints.maxNew", true, ""],
  ["maxAdjustedPositions", "methods.constraints.maxAdjusted", true, ""],
] as const

const CONSTRAINT_FIELDS = [...CORE_CONSTRAINT_FIELDS, ...ADVANCED_CONSTRAINT_FIELDS] as const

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

function parseOptNum(raw: string, integer: boolean): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const n = Number(trimmed)
  return Number.isFinite(n) ? (integer ? Math.trunc(n) : n) : null
}

function formatTimestamp(raw: string) {
  if (!raw) return ""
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
  const ruleExtrasCount =
    (item.scope.trim() ? 1 : 0) + (item.group.trim() ? 1 : 0) + (tags.trim() ? 1 : 0) + clauses.length
  const invalid = library.busy || !item.title.trim() || !item.body.trim()
  async function submit(enabled: boolean) {
    if (invalid) return
    try {
      const cleanedClauses = supportsClauses ? normalizeClausesForSave(clauses) : []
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
              <MarkdownText text={original.body} className="is-compact" />
            </details>
          )}
          {item.quote && <blockquote>“{item.quote}”</blockquote>}
          {profile && (
            <div className="method-preset-chips">
              <span className="secondary">{t("methods.preset.quickApply")}</span>
              {presets.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  className="method-preset-chip"
                  title={preset.summary}
                  onClick={() => applyPreset(preset)}
                >
                  {preset.title}
                </button>
              ))}
            </div>
          )}
          <label>
            {profile ? t("methods.editor.profileTitleLabel") : t("methods.editor.titleLabel")}
            <Input
              autoFocus={!profile}
              aria-label={t("methods.editor.titleAria")}
              placeholder={profile ? undefined : t("methods.editor.ruleTitlePlaceholder")}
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
              rows={profile ? 5 : 4}
              aria-label={t("methods.editor.bodyAria")}
              placeholder={t(`methods.empty.${item.kind}`)}
              maxLength={6000}
              value={item.body}
              onChange={(e) => set({ ...item, body: e.target.value })}
            />
          </label>
          {profile && (
            <details className="method-advanced-box">
              <summary>
                <span>{t("methods.editor.advancedRisk")}</span>
                {(constraints.mode !== "none" || clauses.length > 0) && (
                  <span className="jm-pill is-neutral">
                    {t("methods.editor.configuredCount", {
                      count:
                        (constraints.mode !== "none"
                          ? CONSTRAINT_FIELDS.filter(([field]) => constraints[field] != null).length
                          : 0) + clauses.length,
                    })}
                  </span>
                )}
              </summary>
              <div className="method-advanced-body">
                <div className="method-core-guardrails-head">
                  <span>{t("methods.constraints.modeLabel")}</span>
                  <Select
                    size="sm"
                    aria-label={t("methods.constraints.modeLabel")}
                    value={constraints.mode}
                    onChange={(e) =>
                      setConstraints({ ...constraints, mode: e.target.value as ConstraintMode })
                    }
                  >
                    <option value="none">{t("methods.constraints.mode.none")}</option>
                    <option value="guidance">{t("methods.constraints.mode.guidance")}</option>
                    <option value="strict">{t("methods.constraints.mode.strict")}</option>
                  </Select>
                </div>
                {constraints.mode !== "none" && (
                  <div className="method-constraints-grid">
                    {CONSTRAINT_FIELDS.map(([field, labelKey, isInt]) => (
                      <label key={field}>
                        {t(labelKey)}
                        <Input
                          type="number"
                          step={isInt ? "1" : "0.5"}
                          min={0}
                          max={isInt ? 500 : 100}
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
                )}
                <PolicyClausesEditor clauses={clauses} onChange={setClauses} embedded />
              </div>
            </details>
          )}
          {!profile && (
            <details className="method-advanced-box" open={Boolean(original && ruleExtrasCount > 0)}>
              <summary>
                <span>{t("methods.editor.moreOptions")}</span>
                {ruleExtrasCount > 0 && (
                  <span className="jm-pill is-neutral">
                    {t("methods.editor.configuredCount", { count: ruleExtrasCount })}
                  </span>
                )}
              </summary>
              <div className="method-advanced-body">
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
                {supportsClauses && <PolicyClausesEditor clauses={clauses} onChange={setClauses} embedded />}
              </div>
            </details>
          )}
          {error && (
            <p role="alert" className="notice">
              {error}
            </p>
          )}
          <div className="method-form-foot">
            <Checkbox
              className="method-enable-check"
              checked={enableOnSave}
              disabled={library.busy}
              onChange={(e) => setEnableOnSave(e.target.checked)}
            >
              <span>{t("methods.editor.enableAfterSave")}</span>
            </Checkbox>
            <div className="actions">
              <Button size="small" variant="tertiary" disabled={library.busy} onClick={cancel}>
                {t("common.cancel")}
              </Button>
              <Button size="small" disabled={invalid} onClick={() => void submit(enableOnSave)}>
                {t("common.save")}
              </Button>
            </div>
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
  journalEntries,
  onOpenEntry,
  onOpenDay,
  onOpenPlans,
  onEditOverride,
}: {
  item: Method
  library: MethodLibrary
  ask: () => void
  notify: (s: string) => void
  journalEntries?: JournalEntry[]
  onOpenEntry?: (entry: JournalEntry) => void
  onOpenDay?: (sessionDate: string) => void
  onOpenPlans?: () => void
  onEditOverride?: () => void
}) {
  const { t } = useTranslation()
  const [history, show] = useState<Method[]>()
  const [links, setLinks] = useState<EntityLink[]>([])
  const [confirm, setConfirm] = useState<"delete" | "enable">()
  const { busy, edit, reference } = library
  const entriesById = useMemo(() => new Map((journalEntries ?? []).map((e) => [e.id, e])), [journalEntries])
  const linkStats = useMemo(() => {
    let support = 0
    let refute = 0
    for (const l of links) {
      if (l.relation === "refutes" || l.relation === "ignores_method") refute += 1
      else support += 1
    }
    return { support, refute }
  }, [links])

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
        {item.kind === "experience" && (
          <span className="jm-pill is-neutral">{t("methods.kind.experience")}</span>
        )}
        <span className="secondary">
          {t("methods.version", { rev: item.revision })} · {formatTimestamp(item.updatedAt)}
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
          onClick={() => (onEditOverride ? onEditOverride() : edit({ value: item, original: item }))}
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
      <MarkdownText text={item.body} />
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
      <PolicyClausesStrip clauses={item.clauses ?? []} />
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
          <div className="method-links-head">
            <h3>
              <Link2 size={12} /> {t("links.methodEvidenceHeading", { count: links.length })}
            </h3>
            <div className="method-link-stats">
              {linkStats.support > 0 && (
                <span className="jm-pill is-pine">
                  {t("links.summarySupport", { count: linkStats.support })}
                </span>
              )}
              {linkStats.refute > 0 && (
                <span className="jm-pill is-bronze">
                  {t("links.summaryRefute", { count: linkStats.refute })}
                </span>
              )}
            </div>
          </div>
          <div className="method-links-list">
            {links.map((l) => {
              const otherKind = l.fromKind === "method" && l.fromId === item.id ? l.toKind : l.fromKind
              const otherId = l.fromKind === "method" && l.fromId === item.id ? l.toId : l.fromId
              const otherRev = l.fromKind === "method" && l.fromId === item.id ? l.toRev : l.fromRev
              const revSuffix = otherRev > 0 ? ` · v${otherRev}` : ""
              const resolvedEntry = otherKind === "journal_entry" ? entriesById.get(otherId) : undefined
              let targetLabel = `${t(`links.kind.${otherKind}`)} · ${otherId.slice(0, 8)}${revSuffix}`
              let onJump: (() => void) | undefined
              if (resolvedEntry) {
                targetLabel = `${resolvedEntry.symbol} · ${resolvedEntry.sessionDate}${revSuffix}`
                if (onOpenEntry) onJump = () => onOpenEntry(resolvedEntry)
              } else if (otherKind === "journal_day") {
                targetLabel = `${otherId} · ${t("links.kind.journal_day")}${revSuffix}`
                if (onOpenDay) onJump = () => onOpenDay(otherId)
              } else if (otherKind === "portfolio_plan") {
                targetLabel = `${t("links.kind.portfolio_plan")}${revSuffix}`
                if (onOpenPlans) onJump = () => onOpenPlans()
              }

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
                  {onJump ? (
                    <button type="button" className="method-link-btn" onClick={onJump}>
                      <span>{targetLabel}</span>
                      <ArrowUpRight size={11} />
                    </button>
                  ) : (
                    <span className="secondary">{targetLabel}</span>
                  )}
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
              <small>{formatTimestamp(m.updatedAt)}</small>
              <h3>{m.title}</h3>
              <MarkdownText text={m.body} className="is-compact" />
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

function StrategyView({
  strategy,
  loading,
  editing,
  draft,
  saving,
  error,
  setDraft,
  onCancelEdit,
  onSave,
  onToggleEnabled,
  onResetDefault,
}: {
  strategy: ResearchProtocol | null
  loading: boolean
  editing: boolean
  draft: string
  saving: boolean
  error: string
  setDraft: (v: string) => void
  onCancelEdit: () => void
  onSave: () => void
  onToggleEnabled: () => void
  onResetDefault: () => void
}) {
  const { t } = useTranslation()
  const [previewDraft, setPreviewDraft] = useState(false)

  useEffect(() => {
    if (!editing) setPreviewDraft(false)
  }, [editing])

  if (loading || !strategy) {
    return <LoadingPanel label={t("common.loading")} />
  }

  const draftMatchesDefault = draft.trim() === strategy.defaultPrompt.trim() || draft.trim() === ""
  const canResetInEditor = strategy.isCustom || !draftMatchesDefault

  return (
    <div className="method-layout single">
      <article className="method-detail method-strategy-sheet">
        <div className="detail-top">
          <span className={"jm-pill " + (strategy.enabled ? "is-pine" : "is-neutral")}>
            {strategy.enabled ? t("common.enabled") : t("common.disabled")}
          </span>
          <span className={"jm-pill " + (strategy.isCustom ? "is-bronze" : "is-neutral")}>
            {strategy.isCustom ? t("methods.strategy.statusCustom") : t("methods.strategy.statusDefault")}
          </span>
          {strategy.updatedAt && <span className="secondary">{formatTimestamp(strategy.updatedAt)}</span>}
          {!editing && strategy.isCustom && (
            <Button
              size="extra-small"
              variant="tertiary"
              disabled={saving}
              iconLeft={<RotateCcw size={12} />}
              onClick={onResetDefault}
            >
              {t("methods.strategy.resetDefault")}
            </Button>
          )}
          {!editing && (
            <Button size="extra-small" variant="secondary" disabled={saving} onClick={onToggleEnabled}>
              {strategy.enabled ? t("common.disable") : t("common.enable")}
            </Button>
          )}
        </div>

        {editing ? (
          <div className="method-strategy-editor">
            <div className="method-strategy-editor-meta">
              <div className="method-md-mode-tabs" role="tablist">
                <button
                  type="button"
                  role="tab"
                  aria-selected={!previewDraft}
                  className={"method-md-tab" + (!previewDraft ? " is-active" : "")}
                  onClick={() => setPreviewDraft(false)}
                >
                  {t("methods.strategy.tabWrite")}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={previewDraft}
                  className={"method-md-tab" + (previewDraft ? " is-active" : "")}
                  onClick={() => setPreviewDraft(true)}
                >
                  {t("methods.strategy.tabPreview")}
                </button>
              </div>
              <span className="secondary">
                {t("methods.strategy.markdownHint")} · {draft.length} / 6000
              </span>
            </div>
            {previewDraft ? (
              <div className="method-md-preview-box">
                <MarkdownText text={draft.trim() || strategy.defaultPrompt} />
              </div>
            ) : (
              <TextArea
                autoFocus
                rows={13}
                maxLength={6000}
                disabled={saving}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                aria-label={t("methods.tab.strategy")}
              />
            )}
            {error && (
              <p role="alert" className="notice">
                {error}
              </p>
            )}
            <div className="method-strategy-editor-foot">
              <Button
                size="small"
                variant="tertiary"
                disabled={saving || !canResetInEditor}
                iconLeft={<RotateCcw size={13} />}
                onClick={() => setDraft(strategy.defaultPrompt)}
              >
                {t("methods.strategy.resetDefault")}
              </Button>
              <div className="actions">
                <Button size="small" variant="tertiary" disabled={saving} onClick={onCancelEdit}>
                  {t("common.cancel")}
                </Button>
                <Button size="small" disabled={saving} onClick={onSave}>
                  {t("methods.strategy.saveAction")}
                </Button>
              </div>
            </div>
          </div>
        ) : !strategy.enabled ? (
          <div className="method-strategy-paused">
            <p className="secondary">{t("methods.strategy.disabledDesc")}</p>
            <Button size="small" variant="secondary" disabled={saving} onClick={onToggleEnabled}>
              {t("methods.strategy.enableNow")}
            </Button>
          </div>
        ) : (
          <MarkdownText text={strategy.effectivePrompt} className="method-strategy-md" />
        )}

        {!editing && error && (
          <p role="alert" className="notice">
            {error}
          </p>
        )}
      </article>
    </div>
  )
}

function ProfileInlineEditor({
  draft,
  setDraft,
  presets,
  saving,
  error,
  onCancel,
  onSave,
}: {
  draft: Method
  setDraft: React.Dispatch<React.SetStateAction<Method | null>>
  presets: StylePreset[]
  saving: boolean
  error: string
  onCancel: () => void
  onSave: () => void
}) {
  const { t } = useTranslation()
  const [preview, setPreview] = useState(false)
  const constraints = draft.constraints ?? EMPTY_CONSTRAINTS
  const clauses = draft.clauses ?? []
  const guardrailsCount =
    (constraints.mode !== "none"
      ? CONSTRAINT_FIELDS.filter(([field]) => constraints[field] != null).length
      : 0) + clauses.length

  function applyPreset(preset: StylePreset) {
    setDraft((old) =>
      old
        ? {
            ...old,
            title: preset.title,
            body: preset.body,
            constraints: { ...preset.constraints },
            clauses: preset.clauses.map((c) => ({ ...c })),
          }
        : old,
    )
  }

  return (
    <article className="method-detail method-strategy-sheet">
      <div className="detail-top">
        <span className="jm-pill is-pine">{t("methods.kind.profile")}</span>
      </div>

      <div className="method-preset-chips method-profile-chips">
        <span className="secondary">{t("methods.preset.quickApply")}</span>
        {presets.map((preset) => (
          <button
            key={preset.id}
            type="button"
            className="method-preset-chip"
            title={preset.summary}
            onClick={() => applyPreset(preset)}
          >
            {preset.title}
          </button>
        ))}
      </div>

      <div className="method-strategy-editor">
        <label className="method-profile-title-field">
          <span>{t("methods.editor.profileTitleLabel")}</span>
          <Input
            aria-label={t("methods.editor.titleAria")}
            maxLength={80}
            disabled={saving}
            value={draft.title}
            onChange={(e) => setDraft((old) => (old ? { ...old, title: e.target.value } : old))}
          />
        </label>

        <div className="method-strategy-editor-meta">
          <div className="method-md-mode-tabs" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={!preview}
              className={"method-md-tab" + (!preview ? " is-active" : "")}
              onClick={() => setPreview(false)}
            >
              {t("methods.strategy.tabWrite")}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={preview}
              className={"method-md-tab" + (preview ? " is-active" : "")}
              onClick={() => setPreview(true)}
            >
              {t("methods.strategy.tabPreview")}
            </button>
          </div>
          <span className="secondary">
            {t("methods.strategy.markdownHint")} · {draft.body.length} / 6000
          </span>
        </div>

        {preview ? (
          <div className="method-md-preview-box">
            <MarkdownText text={draft.body.trim() || t("methods.empty.profile")} />
          </div>
        ) : (
          <TextArea
            autoFocus
            rows={12}
            maxLength={6000}
            disabled={saving}
            placeholder={t("methods.empty.profile")}
            value={draft.body}
            onChange={(e) => setDraft((old) => (old ? { ...old, body: e.target.value } : old))}
            aria-label={t("methods.editor.bodyAria")}
          />
        )}

        <details className="method-advanced-box">
          <summary>
            <span>{t("methods.editor.advancedRisk")}</span>
            {guardrailsCount > 0 && (
              <span className="jm-pill is-neutral">
                {t("methods.editor.configuredCount", { count: guardrailsCount })}
              </span>
            )}
          </summary>
          <div className="method-advanced-body">
            <div className="method-core-guardrails-head">
              <span>{t("methods.constraints.modeLabel")}</span>
              <Select
                size="sm"
                aria-label={t("methods.constraints.modeLabel")}
                value={constraints.mode}
                onChange={(e) =>
                  setDraft((old) =>
                    old
                      ? {
                          ...old,
                          constraints: { ...constraints, mode: e.target.value as ConstraintMode },
                        }
                      : old,
                  )
                }
              >
                <option value="none">{t("methods.constraints.mode.none")}</option>
                <option value="guidance">{t("methods.constraints.mode.guidance")}</option>
                <option value="strict">{t("methods.constraints.mode.strict")}</option>
              </Select>
            </div>
            {constraints.mode !== "none" && (
              <div className="method-constraints-core-grid">
                {CORE_CONSTRAINT_FIELDS.map(([field, labelKey, isInt]) => (
                  <label key={field}>
                    {t(labelKey)}
                    <Input
                      type="number"
                      step={isInt ? "1" : "0.5"}
                      min={0}
                      max={isInt ? 500 : 100}
                      placeholder={t("journal.modal.optional")}
                      value={
                        constraints[field] !== null && constraints[field] !== undefined
                          ? String(constraints[field])
                          : ""
                      }
                      onChange={(e) =>
                        setDraft((old) =>
                          old
                            ? {
                                ...old,
                                constraints: {
                                  ...constraints,
                                  [field]: parseOptNum(e.target.value, isInt),
                                },
                              }
                            : old,
                        )
                      }
                    />
                  </label>
                ))}
              </div>
            )}
            <PolicyClausesEditor
              clauses={clauses}
              onChange={(nextClauses) => setDraft((old) => (old ? { ...old, clauses: nextClauses } : old))}
              embedded
            />
          </div>
        </details>

        {error && (
          <p role="alert" className="notice">
            {error}
          </p>
        )}

        <div className="method-form-foot">
          <Checkbox
            className="method-enable-check"
            checked={draft.enabled}
            disabled={saving}
            onChange={(e) => setDraft((old) => (old ? { ...old, enabled: e.target.checked } : old))}
          >
            <span>{t("methods.editor.enableAfterSave")}</span>
          </Checkbox>
          <div className="actions">
            <Button size="small" variant="tertiary" disabled={saving} onClick={onCancel}>
              {t("common.cancel")}
            </Button>
            <Button
              size="small"
              disabled={saving || !draft.title.trim() || !draft.body.trim()}
              onClick={onSave}
            >
              {t("methods.profile.saveAction")}
            </Button>
          </div>
        </div>
      </div>
    </article>
  )
}

function ProfileOnboarding({
  presets,
  onPickPreset,
}: {
  presets: StylePreset[]
  onPickPreset: (preset: StylePreset) => void
}) {
  const { t } = useTranslation()
  return (
    <section className="method-detail method-profile-onboarding">
      <div className="method-onboarding-head">
        <div className="method-onboarding-intro">
          <span className="method-onboarding-icon" aria-hidden="true">
            <UserRound size={18} strokeWidth={1.7} />
          </span>
          <div>
            <h2>{t("methods.profileEmptyHeading")}</h2>
            <p className="secondary">{t("methods.empty.profile")}</p>
          </div>
        </div>
      </div>

      <div className="method-onboarding-presets">
        <div className="method-presets-head">
          <SlidersHorizontal size={13} />
          <span>{t("methods.preset.heading")}</span>
        </div>
        <div className="method-presets-cards">
          {presets.map((preset) => (
            <button
              key={preset.id}
              type="button"
              className="method-preset-card"
              onClick={() => onPickPreset(preset)}
            >
              <div className="method-preset-card-top">
                <b>{preset.title}</b>
                <span className="jm-pill is-neutral">
                  {t(`methods.constraints.mode.${preset.constraints.mode}`)}
                </span>
              </div>
              <span className="method-preset-card-sum">{preset.summary}</span>
            </button>
          ))}
        </div>
      </div>
    </section>
  )
}

export function MethodsPage({
  library,
  ask,
  canRead,
  settings,
  notify,
  journalEntries,
  onOpenEntry,
  onOpenDay,
  onOpenPlans,
}: {
  library: MethodLibrary
  canRead: boolean
  settings: () => void
  ask: () => void
  notify: (s: string) => void
  journalEntries?: JournalEntry[]
  onOpenEntry?: (entry: JournalEntry) => void
  onOpenDay?: (sessionDate: string) => void
  onOpenPlans?: () => void
}) {
  const { t, i18n } = useTranslation()
  const resolvedLocale = i18n.language ? getResolvedLocale() : "zh-CN"
  const { tab, term, search, filter, filterBy, items, loading, error, refer } = library
  const presets = useMemo(() => getStylePresets(), [])

  const [strategy, setStrategy] = useState<ResearchProtocol | null>(null)
  const [strategyLoading, setStrategyLoading] = useState(true)
  const [editingStrategy, setEditingStrategy] = useState(false)
  const [strategyDraft, setStrategyDraft] = useState("")
  const [strategySaving, setStrategySaving] = useState(false)
  const [strategyError, setStrategyError] = useState("")
  const [profileDraft, setProfileDraft] = useState<Method | null>(null)
  const [profileError, setProfileError] = useState("")

  useEffect(() => {
    let cancelled = false
    setStrategyLoading(true)
    void getResearchProtocol(resolvedLocale)
      .then((res) => {
        if (!cancelled) {
          setStrategy(res)
          setStrategyError("")
        }
      })
      .catch((e) => {
        if (!cancelled) setStrategyError(localizeIpcMessage(String(e)))
      })
      .finally(() => {
        if (!cancelled) setStrategyLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [resolvedLocale])

  useEffect(() => {
    if (tab !== "strategy" && editingStrategy) {
      setEditingStrategy(false)
      setStrategyError("")
    }
    if (tab !== "profile" && profileDraft) {
      setProfileDraft(null)
      setProfileError("")
    }
  }, [tab, editingStrategy, profileDraft])

  useEffect(() => {
    if (profileDraft && library.selected && library.selected !== profileDraft.id) {
      setProfileDraft(null)
      setProfileError("")
    }
  }, [library.selected, profileDraft])

  const ruleItems = useMemo(() => items.filter((m) => m.kind === "rule" || m.kind === "experience"), [items])
  const { profiles: profileItems, active: activeProfile } = useMemo(
    () => selectActiveProfile(items, library.selected),
    [items, library.selected],
  )

  const visibleRules = useMemo(
    () =>
      ruleItems.filter(
        (m) =>
          matchesMethod(m, term) && (filter === "all" || filter === (m.enabled ? "enabled" : "disabled")),
      ),
    [ruleItems, term, filter],
  )
  const activeRule = visibleRules.find((m) => m.id === library.selected) ?? visibleRules[0]
  const index = useRef<HTMLDivElement>(null)
  useEffect(() => {
    index.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: "nearest" })
  }, [activeRule?.id, activeProfile?.id])

  function startEditStrategy() {
    if (!strategy) return
    setStrategyDraft(strategy.isCustom ? strategy.customPrompt : strategy.defaultPrompt)
    setStrategyError("")
    setEditingStrategy(true)
  }

  async function saveStrategy(nextEnabled: boolean, rawText: string) {
    if (!strategy || strategySaving) return
    setStrategySaving(true)
    setStrategyError("")
    try {
      const trimmed = rawText.trim()
      const customToSave = trimmed === "" || trimmed === strategy.defaultPrompt.trim() ? "" : rawText
      const saved = await saveResearchProtocol(nextEnabled, customToSave, resolvedLocale)
      setStrategy(saved)
      setEditingStrategy(false)
      notify(
        !saved.enabled
          ? t("methods.strategy.savedDisabledToast")
          : saved.isCustom
            ? t("methods.strategy.savedCustomToast")
            : t("methods.strategy.savedDefaultToast"),
      )
    } catch (e) {
      setStrategyError(localizeIpcMessage(String(e)))
    } finally {
      setStrategySaving(false)
    }
  }

  function startEditProfile(base?: Method) {
    setProfileError("")
    if (base) {
      setProfileDraft({
        ...base,
        constraints: base.constraints ? { ...base.constraints } : null,
        clauses: (base.clauses ?? []).map((c) => ({ ...c })),
      })
    } else {
      setProfileDraft({ ...fresh("profile"), enabled: true })
    }
  }

  function openPresetProfile(preset: StylePreset) {
    setProfileError("")
    setProfileDraft({
      ...fresh("profile"),
      title: preset.title,
      body: preset.body,
      enabled: true,
      constraints: { ...preset.constraints },
      clauses: preset.clauses.map((c) => ({ ...c })),
    })
  }

  async function saveInlineProfile() {
    if (!profileDraft || library.busy) return
    setProfileError("")
    try {
      const cleanedClauses = normalizeClausesForSave(profileDraft.clauses ?? [])
      const saved = await library.persist({
        ...profileDraft,
        clauses: cleanedClauses,
      })
      if (!saved) return
      setProfileDraft(null)
      library.select("profile", saved.id)
      notify(saved.enabled ? t("methods.toast.savedEnabled") : t("methods.toast.saved"))
    } catch (e) {
      setProfileError(localizeIpcMessage(String(e)))
    }
  }

  const headerAction =
    tab === "strategy" ? (
      !editingStrategy ? (
        <Button
          size="small"
          disabled={strategyLoading || !strategy}
          iconLeft={<Pencil size={13} />}
          onClick={startEditStrategy}
        >
          {t("methods.strategy.editAction")}
        </Button>
      ) : undefined
    ) : tab === "rule" ? (
      <Button
        size="small"
        disabled={loading || !!error}
        onClick={() => library.edit({ value: fresh("rule") })}
        iconLeft={<Plus size={14} />}
      >
        {t("methods.create.rule")}
      </Button>
    ) : profileDraft ? undefined : activeProfile ? (
      <Button
        size="small"
        disabled={loading || !!error}
        onClick={() => startEditProfile(activeProfile)}
        iconLeft={<Pencil size={13} />}
      >
        {t("methods.editProfile")}
      </Button>
    ) : (
      <Button
        size="small"
        disabled={loading || !!error}
        onClick={() => startEditProfile()}
        iconLeft={<Plus size={14} />}
      >
        {t("methods.create.profile")}
      </Button>
    )

  return (
    <div className="wp-page methods-page">
      <PageHeader className="work-title" title={t("methods.title")} actions={headerAction} />

      <div className="wp-bar is-section-tabs">
        <div className="wp-bar-left" role="tablist" aria-label={t("methods.categoryAria")}>
          <button
            type="button"
            role="tab"
            aria-label={t("methods.tab.strategy")}
            aria-selected={tab === "strategy"}
            className={"wp-tab" + (tab === "strategy" ? " is-active" : "")}
            onClick={() => library.select("strategy")}
          >
            {t("methods.tab.strategy")}
            {strategy && !strategy.enabled && <span>{t("common.disabled")}</span>}
          </button>
          <button
            type="button"
            role="tab"
            aria-label={t("methods.kind.rule")}
            aria-selected={tab === "rule"}
            className={"wp-tab" + (tab === "rule" ? " is-active" : "")}
            onClick={() => library.select("rule")}
          >
            {t("methods.kind.rule")}
            {ruleItems.length > 0 && <span>{ruleItems.length}</span>}
          </button>
          <button
            type="button"
            role="tab"
            aria-label={t("methods.kind.profile")}
            aria-selected={tab === "profile"}
            className={"wp-tab" + (tab === "profile" ? " is-active" : "")}
            onClick={() => library.select("profile")}
          >
            {t("methods.kind.profile")}
            {profileItems.length > 1 && <span>{profileItems.length}</span>}
          </button>
        </div>

        {tab === "rule" && ruleItems.length > 0 && (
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
        {tab === "strategy" ? (
          <StrategyView
            strategy={strategy}
            loading={strategyLoading}
            editing={editingStrategy}
            draft={strategyDraft}
            saving={strategySaving}
            error={strategyError}
            setDraft={setStrategyDraft}
            onCancelEdit={() => {
              setEditingStrategy(false)
              setStrategyError("")
            }}
            onSave={() => void saveStrategy(true, strategyDraft)}
            onToggleEnabled={() => strategy && void saveStrategy(!strategy.enabled, strategy.customPrompt)}
            onResetDefault={() => void saveStrategy(true, "")}
          />
        ) : loading ? (
          <LoadingPanel label={t("common.loading")} />
        ) : error ? (
          <div className="notice" role="alert">
            {error}{" "}
            <Button size="small" onClick={() => void library.refresh()}>
              {t("common.retry")}
            </Button>
          </div>
        ) : tab === "profile" ? (
          profileItems.length > 1 ? (
            <div className="method-layout">
              <div className="method-index" ref={index}>
                {profileItems.map((m) => (
                  <Button
                    key={m.id}
                    size="small"
                    variant="tertiary"
                    aria-pressed={activeProfile?.id === m.id}
                    className="method-row"
                    onClick={() => {
                      setProfileDraft(null)
                      setProfileError("")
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
              {profileDraft ? (
                <ProfileInlineEditor
                  draft={profileDraft}
                  setDraft={setProfileDraft}
                  presets={presets}
                  saving={library.busy}
                  error={profileError}
                  onCancel={() => {
                    setProfileDraft(null)
                    setProfileError("")
                  }}
                  onSave={() => void saveInlineProfile()}
                />
              ) : (
                activeProfile && (
                  <Detail
                    key={activeProfile.id + "-" + activeProfile.revision}
                    item={activeProfile}
                    library={library}
                    ask={ask}
                    notify={notify}
                    journalEntries={journalEntries}
                    onOpenEntry={onOpenEntry}
                    onOpenDay={onOpenDay}
                    onOpenPlans={onOpenPlans}
                    onEditOverride={() => startEditProfile(activeProfile)}
                  />
                )
              )}
            </div>
          ) : profileDraft ? (
            <div className="method-layout single">
              <ProfileInlineEditor
                draft={profileDraft}
                setDraft={setProfileDraft}
                presets={presets}
                saving={library.busy}
                error={profileError}
                onCancel={() => {
                  setProfileDraft(null)
                  setProfileError("")
                }}
                onSave={() => void saveInlineProfile()}
              />
            </div>
          ) : activeProfile ? (
            <div className="method-layout single">
              <Detail
                key={activeProfile.id + "-" + activeProfile.revision}
                item={activeProfile}
                library={library}
                ask={ask}
                notify={notify}
                journalEntries={journalEntries}
                onOpenEntry={onOpenEntry}
                onOpenDay={onOpenDay}
                onOpenPlans={onOpenPlans}
                onEditOverride={() => startEditProfile(activeProfile)}
              />
            </div>
          ) : (
            <ProfileOnboarding presets={presets} onPickPreset={openPresetProfile} />
          )
        ) : !ruleItems.length ? (
          <EmptyState
            icon={<ListChecks size={20} strokeWidth={1.7} />}
            title={t("methods.emptyHeading", { kind: t("methods.kind.rule") })}
            description={t("methods.empty.rule")}
          />
        ) : (
          <div className="method-layout">
            <div className="method-index" ref={index}>
              {visibleRules.map((m) => (
                <Button
                  key={m.id}
                  size="small"
                  variant="tertiary"
                  aria-pressed={activeRule?.id === m.id}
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
            {activeRule ? (
              <Detail
                key={activeRule.id + "-" + activeRule.revision}
                item={activeRule}
                library={library}
                ask={ask}
                notify={notify}
                journalEntries={journalEntries}
                onOpenEntry={onOpenEntry}
                onOpenDay={onOpenDay}
                onOpenPlans={onOpenPlans}
              />
            ) : (
              <EmptyState
                description={t("methods.noMatch")}
                actions={
                  <Button size="small" variant="secondary" onClick={() => library.select("rule")}>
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
