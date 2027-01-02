import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, TextArea } from "@openuidev/react-ui"
import { Plus, Trash2 } from "lucide-react"
import { getResolvedLocale } from "../../lib/i18n"
import { Modal } from "../../components/Modal"
import { Select } from "../../components/Controls"
import { MarkdownText } from "../../components/MarkdownText"
import { tagsOf } from "../../lib/tags"
import {
  addDaysIso,
  convictionLabel,
  directionLabel,
  evidenceLabel,
  formatSignedPct,
  sameDayQuoteFor,
  stanceLabel,
  upsidePct,
  type CatalystKind,
  type Conviction,
  type EvidenceStatus,
  type HorizonUnit,
  type JournalCatalyst,
  type JournalDay,
  type JournalEntry,
  type MacroJudgment,
  type ResearchDirection,
  type SharedEvent,
  type Stance,
} from "./index"
import type { JournalDayEditorState, JournalEntryEditorState, JournalStore } from "./useJournal"
import { ClaimsEditor, clearDerivedClaimTargetDates } from "./ClaimsEditor"

function numOrNull(raw: string): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const n = Number(trimmed)
  return Number.isFinite(n) ? n : null
}

export function JournalEntryModal({
  state,
  journal,
  notify,
}: {
  state: JournalEntryEditorState
  journal: JournalStore
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [item, setItem] = useState<JournalEntry>(state.value)
  const [priceStr, setPriceStr] = useState(
    state.value.anchorPrice !== null && state.value.anchorPrice !== undefined
      ? String(state.value.anchorPrice)
      : "",
  )
  const [chgStr, setChgStr] = useState(
    state.value.anchorChangePct !== null && state.value.anchorChangePct !== undefined
      ? String(state.value.anchorChangePct)
      : "",
  )
  const [bearStr, setBearStr] = useState(
    state.value.targetBear !== null && state.value.targetBear !== undefined
      ? String(state.value.targetBear)
      : "",
  )
  const [baseStr, setBaseStr] = useState(
    state.value.targetBase !== null && state.value.targetBase !== undefined
      ? String(state.value.targetBase)
      : "",
  )
  const [bullStr, setBullStr] = useState(
    state.value.targetBull !== null && state.value.targetBull !== undefined
      ? String(state.value.targetBull)
      : "",
  )
  const [tagsStr, setTagsStr] = useState(state.value.tags.join(getResolvedLocale() === "en" ? ", " : "、"))
  const [previewAnalysis, setPreviewAnalysis] = useState(false)
  const [error, setError] = useState("")

  const horizonPreset =
    item.targetHorizonDays === 30 ||
    item.targetHorizonDays === 90 ||
    item.targetHorizonDays === 180 ||
    item.targetHorizonDays === 365
      ? String(item.targetHorizonDays)
      : ""

  function onSessionDateChange(nextDate: string) {
    setItem((old) => ({
      ...old,
      sessionDate: nextDate,
      targetDate:
        old.targetHorizonDays && old.targetHorizonUnit === "calendar_days"
          ? addDaysIso(nextDate, old.targetHorizonDays)
          : old.targetHorizonUnit === "us_trading_days" && old.targetHorizonDays
            ? ""
            : old.targetDate,
      claims: clearDerivedClaimTargetDates(old.claims),
    }))
  }

  function onHorizonPresetChange(raw: string) {
    if (!raw) {
      setItem((old) => ({ ...old, targetHorizonDays: null }))
      return
    }
    const days = Number(raw)
    setItem((old) => ({
      ...old,
      targetHorizonDays: days,
      targetDate: old.targetHorizonUnit === "calendar_days" ? addDaysIso(old.sessionDate, days) : "",
    }))
  }

  function onHorizonUnitChange(unit: HorizonUnit) {
    setItem((old) => ({
      ...old,
      targetHorizonUnit: unit,
      targetDate:
        old.targetHorizonDays && unit === "calendar_days"
          ? addDaysIso(old.sessionDate, old.targetHorizonDays)
          : old.targetHorizonDays && unit === "us_trading_days"
            ? ""
            : old.targetDate,
    }))
  }

  function onDirectionChange(raw: string) {
    const direction = (raw || null) as ResearchDirection | null
    setItem((old) => ({
      ...old,
      direction,
      conviction: direction === "no_consensus" ? null : old.conviction,
    }))
  }

  const close = () => {
    if (!journal.busy) journal.setEntryEditor(null)
  }

  const parsedPrice = numOrNull(priceStr)
  const parsedBear = numOrNull(bearStr)
  const parsedBase = numOrNull(baseStr)
  const parsedBull = numOrNull(bullStr)
  const moreFieldsCount =
    (item.companyName.trim() ? 1 : 0) +
    (item.direction ? 1 : 0) +
    (item.conviction ? 1 : 0) +
    (parsedPrice !== null ? 1 : 0) +
    (numOrNull(chgStr) !== null ? 1 : 0) +
    (item.anchorObservedAt.trim() ? 1 : 0) +
    (item.targetHorizonDays !== null && item.targetHorizonDays !== undefined ? 1 : 0) +
    (item.targetDate ? 1 : 0) +
    (item.reviewDate ? 1 : 0) +
    (item.reviewNote.trim() ? 1 : 0) +
    (tagsStr.trim() ? 1 : 0)

  function onSymbolChange(raw: string) {
    const sym = raw.toUpperCase()
    const ticker = journal.bundle.tickers.find((t) => t.symbol === sym)
    const live = sameDayQuoteFor(journal.quotes, sym, item.sessionDate)
    setItem((old) => ({
      ...old,
      symbol: sym,
      companyName: old.companyName || ticker?.companyName || "",
    }))
    if (!priceStr && live) {
      setPriceStr(String(live.close))
      setChgStr(String(live.changePct))
    }
  }

  function addCatalyst() {
    setItem((old) => ({
      ...old,
      catalysts: [
        ...old.catalysts,
        { title: "", date: "", publishedDate: "", kind: "upcoming", note: "", sourceUrl: "" },
      ],
    }))
  }

  function updateCatalyst(idx: number, patch: Partial<JournalCatalyst>) {
    setItem((old) => ({
      ...old,
      catalysts: old.catalysts.map((c, i) => (i === idx ? { ...c, ...patch } : c)),
    }))
  }

  function removeCatalyst(idx: number) {
    setItem((old) => ({
      ...old,
      catalysts: old.catalysts.filter((_, i) => i !== idx),
    }))
  }

  async function submit() {
    setError("")
    const next: JournalEntry = {
      ...item,
      symbol: item.symbol.trim().toUpperCase(),
      anchorPrice: parsedPrice,
      anchorChangePct: numOrNull(chgStr),
      targetBear: parsedBear,
      targetBase: parsedBase,
      targetBull: parsedBull,
      tags: tagsOf(tagsStr),
      catalysts: item.catalysts.filter((c) => c.title.trim().length > 0),
    }
    try {
      const saved = await journal.persistEntry(next, false)
      if (!saved) return
      state.after?.(saved)
      journal.setEntryEditor(null)
      notify(
        state.isNew
          ? t("journal.modal.entryCreated", { symbol: saved.symbol, date: saved.sessionDate })
          : t("journal.modal.entryUpdated", { symbol: saved.symbol, rev: saved.revision }),
      )
    } catch (e) {
      setError(String(e))
    }
  }

  return (
    <Modal
      title={
        state.isNew
          ? t("journal.modal.entryNewTitle")
          : t("journal.modal.entryEditTitle", { symbol: item.symbol, date: item.sessionDate })
      }
      close={close}
      large
    >
      <div className="jf-form">
        {item.sourceQuote && <blockquote>“{item.sourceQuote}”</blockquote>}

        <div className="jf-grid-3">
          <label>
            {t("journal.modal.symbol")}
            <Input
              autoFocus={state.isNew}
              placeholder={t("journal.modal.symbolPlaceholder")}
              maxLength={15}
              value={item.symbol}
              onChange={(e) => onSymbolChange(e.target.value)}
            />
          </label>
          <label>
            {t("journal.modal.sessionDate")}
            <Input
              type="date"
              value={item.sessionDate}
              onChange={(e) => onSessionDateChange(e.target.value)}
            />
          </label>
          <label>
            {t("journal.modal.stance")}
            <Select
              size="md"
              fullWidth
              value={item.stance}
              onChange={(e) => setItem({ ...item, stance: e.target.value as Stance })}
            >
              {(Object.keys(stanceLabel) as Stance[]).map((s) => (
                <option key={s} value={s}>
                  {t(`journal.stance.${s}`)}
                </option>
              ))}
            </Select>
          </label>
        </div>

        <div className="jf-target-box">
          <div className="jf-target-head">
            <span>{t("journal.modal.targetsTitle")}</span>
            {parsedPrice && (
              <span className="secondary">{t("journal.modal.targetsAuto", { price: parsedPrice })}</span>
            )}
          </div>
          <div className="jf-grid-3">
            {(
              [
                ["bear", t("journal.tier.bear"), bearStr, setBearStr, parsedBear],
                ["base", t("journal.tier.base"), baseStr, setBaseStr, parsedBase],
                ["bull", t("journal.tier.bull"), bullStr, setBullStr, parsedBull],
              ] as const
            ).map(([key, label, value, setValue, parsed]) => (
              <label key={key} className={key === "base" ? "is-base" : undefined}>
                {label} ($)
                {parsedPrice && parsed && (
                  <em className="jf-pct-hint">{formatSignedPct(upsidePct(parsed, parsedPrice))}</em>
                )}
                <Input
                  type="number"
                  step="0.01"
                  placeholder={t("journal.modal.optional")}
                  value={value}
                  onChange={(e) => setValue(e.target.value)}
                />
              </label>
            ))}
          </div>
        </div>

        <label>
          {t("journal.modal.summary")}
          <Input
            maxLength={280}
            placeholder={t("journal.modal.summaryPlaceholder")}
            value={item.summary}
            onChange={(e) => setItem({ ...item, summary: e.target.value })}
          />
        </label>

        <div className="jf-analysis-field">
          <div className="jf-analysis-head">
            <span>{t("journal.modal.analysis")}</span>
            <div className="method-md-mode-tabs" role="tablist">
              <button
                type="button"
                role="tab"
                aria-selected={!previewAnalysis}
                className={"method-md-tab" + (!previewAnalysis ? " is-active" : "")}
                onClick={() => setPreviewAnalysis(false)}
              >
                {t("methods.strategy.tabWrite")}
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={previewAnalysis}
                className={"method-md-tab" + (previewAnalysis ? " is-active" : "")}
                onClick={() => setPreviewAnalysis(true)}
              >
                {t("methods.strategy.tabPreview")}
              </button>
            </div>
          </div>
          {previewAnalysis ? (
            <div className="jf-analysis-preview">
              <MarkdownText
                text={item.analysis.trim() || item.summary.trim() || t("journal.modal.analysisPlaceholder")}
                className="is-compact"
              />
            </div>
          ) : (
            <TextArea
              rows={5}
              maxLength={6000}
              placeholder={t("journal.modal.analysisPlaceholder")}
              value={item.analysis}
              onChange={(e) => setItem({ ...item, analysis: e.target.value })}
              aria-label={t("journal.modal.analysis")}
            />
          )}
        </div>

        <label>
          {t("journal.modal.invalidation")}
          <Input
            maxLength={600}
            placeholder={t("journal.modal.invalidationPlaceholder")}
            value={item.invalidation}
            onChange={(e) => setItem({ ...item, invalidation: e.target.value })}
          />
        </label>

        <details className="jf-advanced-box">
          <summary>
            <span>{t("journal.modal.moreFields")}</span>
            {moreFieldsCount > 0 && (
              <span className="jm-pill is-neutral">
                {t("journal.modal.filledCount", { count: moreFieldsCount })}
              </span>
            )}
          </summary>
          <div className="jf-advanced-body">
            <div className="jf-grid-3">
              <label>
                {t("journal.modal.company")}
                <Input
                  placeholder={t("journal.modal.optional")}
                  maxLength={80}
                  value={item.companyName}
                  onChange={(e) => setItem({ ...item, companyName: e.target.value })}
                />
              </label>
              <label>
                {t("journal.modal.direction")}
                <Select
                  size="md"
                  fullWidth
                  value={item.direction ?? ""}
                  onChange={(e) => onDirectionChange(e.target.value)}
                >
                  <option value="">{t("journal.modal.optional")}</option>
                  {(Object.keys(directionLabel) as ResearchDirection[]).map((d) => (
                    <option key={d} value={d}>
                      {t(`journal.direction.${d}`)}
                    </option>
                  ))}
                </Select>
              </label>
              <label>
                {t("journal.modal.conviction")}
                <Select
                  size="md"
                  fullWidth
                  disabled={item.direction === "no_consensus"}
                  value={item.direction === "no_consensus" ? "" : (item.conviction ?? "")}
                  onChange={(e) =>
                    setItem({
                      ...item,
                      conviction: (e.target.value || null) as Conviction | null,
                    })
                  }
                >
                  <option value="">
                    {item.direction === "no_consensus"
                      ? t("journal.modal.noConsensusConvictionDisabled")
                      : t("journal.modal.optional")}
                  </option>
                  {(Object.keys(convictionLabel) as Conviction[]).map((c) => (
                    <option key={c} value={c}>
                      {t(`journal.conviction.${c}`)}
                    </option>
                  ))}
                </Select>
              </label>
            </div>

            <div className="jf-grid-3">
              <label>
                {t("journal.modal.anchorPrice")}
                <Input
                  type="number"
                  step="0.01"
                  placeholder={t("journal.modal.anchorPricePlaceholder")}
                  value={priceStr}
                  onChange={(e) => setPriceStr(e.target.value)}
                />
              </label>
              <label>
                {t("journal.modal.changePct")}
                <Input
                  type="number"
                  step="0.01"
                  placeholder={t("journal.modal.optional")}
                  value={chgStr}
                  onChange={(e) => setChgStr(e.target.value)}
                />
              </label>
              <label>
                {t("journal.modal.anchorObservedAt")}
                <Input
                  maxLength={40}
                  placeholder={t("journal.modal.optional")}
                  value={item.anchorObservedAt}
                  onChange={(e) => setItem({ ...item, anchorObservedAt: e.target.value })}
                />
              </label>
            </div>

            <div className="jf-grid-3">
              <label>
                {t("journal.modal.targetHorizon")}
                <Select
                  size="md"
                  fullWidth
                  value={horizonPreset}
                  onChange={(e) => onHorizonPresetChange(e.target.value)}
                >
                  <option value="">{t("journal.modal.horizonNone")}</option>
                  <option value="30">{t("journal.modal.horizonDays", { days: 30 })}</option>
                  <option value="90">{t("journal.modal.horizonDays", { days: 90 })}</option>
                  <option value="180">{t("journal.modal.horizonDays", { days: 180 })}</option>
                  <option value="365">{t("journal.modal.horizon1Y")}</option>
                </Select>
              </label>
              <label>
                {t("journal.modal.horizonUnit")}
                <Select
                  size="md"
                  fullWidth
                  value={item.targetHorizonUnit}
                  onChange={(e) => onHorizonUnitChange(e.target.value as HorizonUnit)}
                >
                  <option value="calendar_days">{t("journal.horizonUnit.calendar_days")}</option>
                  <option value="us_trading_days">{t("journal.horizonUnit.us_trading_days")}</option>
                </Select>
              </label>
              <label>
                {t("journal.modal.targetDate")}
                <Input
                  type="date"
                  min={item.sessionDate || undefined}
                  placeholder={
                    item.targetHorizonUnit === "us_trading_days" && item.targetHorizonDays
                      ? t("journal.modal.autoTradingDate")
                      : undefined
                  }
                  value={item.targetDate}
                  onChange={(e) => setItem({ ...item, targetDate: e.target.value, targetHorizonDays: null })}
                />
              </label>
            </div>

            <div className="jf-grid-3">
              <label>
                {t("journal.modal.reviewDate")}
                <Input
                  type="date"
                  value={item.reviewDate}
                  onChange={(e) => setItem({ ...item, reviewDate: e.target.value })}
                />
              </label>
              <label>
                {t("journal.modal.reviewNote")}
                <Input
                  maxLength={80}
                  placeholder={t("journal.modal.reviewNotePlaceholder")}
                  value={item.reviewNote}
                  onChange={(e) => setItem({ ...item, reviewNote: e.target.value })}
                />
              </label>
              <label>
                {t("journal.modal.tagsPlaceholder")}
                <Input
                  maxLength={120}
                  placeholder={t("journal.modal.tagsPlaceholder")}
                  value={tagsStr}
                  onChange={(e) => setTagsStr(e.target.value)}
                />
              </label>
            </div>
          </div>
        </details>

        <details className="jf-advanced-box">
          <summary>
            <span>{t("journal.detail.catalystsHeading")}</span>
            <span className="jm-pill is-neutral">{item.catalysts.length}</span>
          </summary>
          <div className="jf-advanced-body">
            {item.catalysts.map((c, idx) => (
              <div key={idx} className="jf-catalyst-row">
                <Select
                  size="md"
                  fullWidth
                  value={c.kind}
                  onChange={(e) => updateCatalyst(idx, { kind: e.target.value as CatalystKind })}
                >
                  <option value="upcoming">{t("journal.modal.upcoming")}</option>
                  <option value="past">{t("journal.detail.occurred")}</option>
                </Select>
                <Input
                  placeholder={t("journal.modal.eventTitle")}
                  value={c.title}
                  onChange={(e) => updateCatalyst(idx, { title: e.target.value })}
                />
                <Input
                  type="date"
                  value={c.date}
                  onChange={(e) => updateCatalyst(idx, { date: e.target.value })}
                />
                <Input
                  placeholder={t("journal.modal.eventNote")}
                  value={c.note}
                  onChange={(e) => updateCatalyst(idx, { note: e.target.value })}
                />
                <button
                  type="button"
                  className="jf-del-icon"
                  aria-label={t("journal.modal.removeEvent")}
                  onClick={() => removeCatalyst(idx)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            ))}
            <div>
              <Button size="small" variant="tertiary" iconLeft={<Plus size={12} />} onClick={addCatalyst}>
                {t("journal.modal.addEvent")}
              </Button>
            </div>
          </div>
        </details>

        <ClaimsEditor
          claims={item.claims}
          onChange={(claims) => setItem((old) => ({ ...old, claims }))}
          defaultOpen={false}
        />

        {error && (
          <p className="danger" role="alert">
            {error}
          </p>
        )}

        <div className="actions">
          <Button size="small" variant="tertiary" onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button
            size="small"
            disabled={journal.busy || !item.symbol.trim() || !item.summary.trim() || !item.sessionDate}
            onClick={() => void submit()}
          >
            {state.isNew
              ? t("journal.modal.saveNewEntry")
              : t("journal.modal.saveRevision", { next: item.revision + 1 })}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function JournalDayModal({
  state,
  journal,
  notify,
}: {
  state: JournalDayEditorState
  journal: JournalStore
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [day, setDay] = useState<JournalDay>(state.value)
  const [error, setError] = useState("")
  const close = () => {
    if (!journal.busy) journal.setDayEditor(null)
  }

  function addEvent() {
    const next: SharedEvent = {
      id: "",
      category: "宏观",
      title: "",
      date: "",
      publishedDate: "",
      impact: "",
      sourceUrl: "",
    }
    setDay((d) => ({ ...d, sharedEvents: [...d.sharedEvents, next] }))
  }

  function addMacro() {
    const next: MacroJudgment = { title: "", rationale: "", evidence: "mixed" }
    setDay((d) => ({ ...d, macroJudgments: [...d.macroJudgments, next] }))
  }

  function updateEvent(idx: number, patch: Partial<SharedEvent>) {
    setDay((d) => ({
      ...d,
      sharedEvents: d.sharedEvents.map((x, i) => (i === idx ? { ...x, ...patch } : x)),
    }))
  }

  function removeEvent(idx: number) {
    setDay((d) => ({ ...d, sharedEvents: d.sharedEvents.filter((_, i) => i !== idx) }))
  }

  function updateMacro(idx: number, patch: Partial<MacroJudgment>) {
    setDay((d) => ({
      ...d,
      macroJudgments: d.macroJudgments.map((x, i) => (i === idx ? { ...x, ...patch } : x)),
    }))
  }

  function removeMacro(idx: number) {
    setDay((d) => ({ ...d, macroJudgments: d.macroJudgments.filter((_, i) => i !== idx) }))
  }

  async function submit() {
    setError("")
    try {
      const saved = await journal.persistDay({
        ...day,
        sharedEvents: day.sharedEvents.filter((e) => e.title.trim().length > 0),
        macroJudgments: day.macroJudgments.filter(
          (m) => m.title.trim().length > 0 && m.rationale.trim().length > 0,
        ),
      })
      state.after?.(saved)
      journal.setDayEditor(null)
      notify(t("journal.modal.daySaved", { date: saved.sessionDate }))
    } catch (e) {
      setError(String(e))
    }
  }

  return (
    <Modal title={t("journal.modal.dayTitle", { date: day.sessionDate })} close={close} large>
      <div className="jf-form">
        <div className="jf-grid-2">
          <label>
            {t("journal.modal.dayDate")}
            <Input
              type="date"
              value={day.sessionDate}
              onChange={(e) => setDay({ ...day, sessionDate: e.target.value })}
            />
          </label>
          <label>
            {t("journal.modal.dayHeadline")}
            <Input
              maxLength={120}
              placeholder={t("journal.modal.dayHeadlinePlaceholder")}
              value={day.headline}
              onChange={(e) => setDay({ ...day, headline: e.target.value })}
            />
          </label>
        </div>

        <label>
          {t("journal.modal.dayMarketNote")}
          <Input
            maxLength={600}
            placeholder={t("journal.modal.dayMarketNotePlaceholder")}
            value={day.marketNote}
            onChange={(e) => setDay({ ...day, marketNote: e.target.value })}
          />
        </label>

        <div className="jf-sublist">
          <div className="jf-sublist-head">
            <span>{t("journal.day.eventsHeading")}</span>
            <Button size="small" variant="tertiary" iconLeft={<Plus size={12} />} onClick={addEvent}>
              {t("journal.modal.addSharedEvent")}
            </Button>
          </div>
          {day.sharedEvents.map((ev, i) => (
            <div key={i} className="jf-macro-edit-card">
              <div className="jf-catalyst-row">
                <Select
                  size="md"
                  fullWidth
                  value={ev.category}
                  onChange={(e) => updateEvent(i, { category: e.target.value })}
                >
                  <option value="宏观">{t("journal.day.catMacro")}</option>
                  <option value="行业">{t("journal.day.catSector")}</option>
                </Select>
                <Input
                  placeholder={t("journal.modal.eventTitle")}
                  value={ev.title}
                  onChange={(e) => updateEvent(i, { title: e.target.value })}
                />
                <Input
                  type="date"
                  aria-label={t("journal.detail.eventDate")}
                  value={ev.date}
                  onChange={(e) => updateEvent(i, { date: e.target.value })}
                />
                <Input
                  placeholder={t("journal.modal.eventImpact")}
                  value={ev.impact}
                  onChange={(e) => updateEvent(i, { impact: e.target.value })}
                />
                <button
                  type="button"
                  className="jf-del-icon"
                  aria-label={t("journal.modal.deleteEvent")}
                  onClick={() => removeEvent(i)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
              <details className="jf-event-extra" open={Boolean(ev.publishedDate || ev.sourceUrl)}>
                <summary>{t("journal.modal.eventSourceExtra")}</summary>
                <div className="jf-grid-2">
                  <label>
                    {t("journal.modal.eventPublishedDate")}
                    <Input
                      type="date"
                      value={ev.publishedDate}
                      onChange={(e) => updateEvent(i, { publishedDate: e.target.value })}
                    />
                  </label>
                  <label>
                    {t("journal.modal.eventSourceUrl")}
                    <Input
                      type="url"
                      placeholder="https://..."
                      value={ev.sourceUrl}
                      onChange={(e) => updateEvent(i, { sourceUrl: e.target.value })}
                    />
                  </label>
                </div>
              </details>
            </div>
          ))}
        </div>

        <div className="jf-sublist">
          <div className="jf-sublist-head">
            <span>{t("journal.day.macroHeading")}</span>
            <Button size="small" variant="tertiary" iconLeft={<Plus size={12} />} onClick={addMacro}>
              {t("journal.modal.addMacroJudgment")}
            </Button>
          </div>
          {day.macroJudgments.map((item, i) => (
            <div key={i} className="jf-macro-edit-card">
              <div className="jf-macro-edit-top">
                <Input
                  placeholder={t("journal.modal.judgmentTitle")}
                  value={item.title}
                  onChange={(e) => updateMacro(i, { title: e.target.value })}
                />
                <Select
                  size="md"
                  fullWidth
                  value={item.evidence}
                  onChange={(e) => updateMacro(i, { evidence: e.target.value as EvidenceStatus })}
                >
                  {(Object.keys(evidenceLabel) as EvidenceStatus[]).map((k) => (
                    <option key={k} value={k}>
                      {t(`journal.evidence.${k}`)}
                    </option>
                  ))}
                </Select>
                <button
                  type="button"
                  className="jf-del-icon"
                  aria-label={t("journal.modal.deleteJudgment")}
                  onClick={() => removeMacro(i)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
              <TextArea
                rows={2}
                placeholder={t("journal.modal.judgmentRationale")}
                value={item.rationale}
                onChange={(e) => updateMacro(i, { rationale: e.target.value })}
              />
            </div>
          ))}
        </div>

        {error && (
          <p className="danger" role="alert">
            {error}
          </p>
        )}

        <div className="actions">
          <Button size="small" variant="tertiary" onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button size="small" disabled={journal.busy || !day.sessionDate} onClick={() => void submit()}>
            {t("journal.modal.saveDay")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
