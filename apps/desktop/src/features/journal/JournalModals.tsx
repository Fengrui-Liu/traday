import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, TextArea } from "@openuidev/react-ui"
import { Plus, Trash2 } from "lucide-react"
import { getResolvedLocale } from "../../lib/i18n"
import { Modal } from "../../components/Modal"
import { Select } from "../../components/Controls"
import { tagsOf } from "../../lib/tags"
import {
  convictionLabel,
  evidenceLabel,
  formatSignedPct,
  stanceLabel,
  upsidePct,
  type CatalystKind,
  type Conviction,
  type EvidenceStatus,
  type JournalCatalyst,
  type JournalDay,
  type JournalEntry,
  type JournalTicker,
  type MacroJudgment,
  type SharedEvent,
  type Stance,
} from "./index"
import type { JournalEntryEditorState, JournalStore } from "./useJournal"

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
  const [error, setError] = useState("")

  const close = () => {
    if (!journal.busy) journal.setEntryEditor(null)
  }

  const parsedPrice = numOrNull(priceStr)
  const parsedBear = numOrNull(bearStr)
  const parsedBase = numOrNull(baseStr)
  const parsedBull = numOrNull(bullStr)

  function onSymbolChange(raw: string) {
    const sym = raw.toUpperCase()
    const ticker = journal.bundle.tickers.find((t) => t.symbol === sym)
    const live = journal.quotes[sym]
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
      catalysts: [...old.catalysts, { title: "", date: "", kind: "upcoming", note: "" }],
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

        <div className="jf-grid-4">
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
            {t("journal.modal.company")}
            <Input
              placeholder={t("journal.modal.optional")}
              maxLength={80}
              value={item.companyName}
              onChange={(e) => setItem({ ...item, companyName: e.target.value })}
            />
          </label>
          <label>
            {t("journal.modal.sessionDate")}
            <Input
              type="date"
              value={item.sessionDate}
              onChange={(e) => setItem({ ...item, sessionDate: e.target.value })}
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

        <div className="jf-grid-4">
          <label>
            {t("journal.modal.conviction")}
            <Select
              size="md"
              fullWidth
              value={item.conviction}
              onChange={(e) => setItem({ ...item, conviction: e.target.value as Conviction })}
            >
              {(Object.keys(convictionLabel) as Conviction[]).map((c) => (
                <option key={c} value={c}>
                  {t(`journal.conviction.${c}`)}
                </option>
              ))}
            </Select>
          </label>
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
            {t("journal.modal.reviewDate")}
            <Input
              type="date"
              value={item.reviewDate}
              onChange={(e) => setItem({ ...item, reviewDate: e.target.value })}
            />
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
            <label>
              {t("journal.tier.bear")} ($)
              {parsedPrice && parsedBear && (
                <em className="jf-pct-hint">{formatSignedPct(upsidePct(parsedBear, parsedPrice))}</em>
              )}
              <Input
                type="number"
                step="0.01"
                placeholder={t("journal.modal.optional")}
                value={bearStr}
                onChange={(e) => setBearStr(e.target.value)}
              />
            </label>
            <label className="is-base">
              {t("journal.tier.base")} ($)
              {parsedPrice && parsedBase && (
                <em className="jf-pct-hint">{formatSignedPct(upsidePct(parsedBase, parsedPrice))}</em>
              )}
              <Input
                type="number"
                step="0.01"
                placeholder={t("journal.modal.optional")}
                value={baseStr}
                onChange={(e) => setBaseStr(e.target.value)}
              />
            </label>
            <label>
              {t("journal.tier.bull")} ($)
              {parsedPrice && parsedBull && (
                <em className="jf-pct-hint">{formatSignedPct(upsidePct(parsedBull, parsedPrice))}</em>
              )}
              <Input
                type="number"
                step="0.01"
                placeholder={t("journal.modal.optional")}
                value={bullStr}
                onChange={(e) => setBullStr(e.target.value)}
              />
            </label>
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

        <label>
          {t("journal.modal.analysis")}
          <TextArea
            rows={4}
            maxLength={6000}
            placeholder={t("journal.modal.analysisPlaceholder")}
            value={item.analysis}
            onChange={(e) => setItem({ ...item, analysis: e.target.value })}
          />
        </label>

        <div className="jf-grid-2">
          <label>
            {t("journal.modal.invalidation")}
            <Input
              maxLength={600}
              placeholder={t("journal.modal.invalidationPlaceholder")}
              value={item.invalidation}
              onChange={(e) => setItem({ ...item, invalidation: e.target.value })}
            />
          </label>
          <label>
            {t("journal.modal.reviewNoteTags")}
            <div className="jf-grid-2-tight">
              <Input
                maxLength={80}
                placeholder={t("journal.modal.reviewNotePlaceholder")}
                value={item.reviewNote}
                onChange={(e) => setItem({ ...item, reviewNote: e.target.value })}
              />
              <Input
                maxLength={120}
                placeholder={t("journal.modal.tagsPlaceholder")}
                value={tagsStr}
                onChange={(e) => setTagsStr(e.target.value)}
              />
            </div>
          </label>
        </div>

        <div className="jf-sublist">
          <div className="jf-sublist-head">
            <span>{t("journal.detail.catalystsHeading")}</span>
            <Button size="small" variant="tertiary" iconLeft={<Plus size={12} />} onClick={addCatalyst}>
              {t("journal.modal.addEvent")}
            </Button>
          </div>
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

export function JournalTickerModal({
  state,
  journal,
  notify,
}: {
  state: { value: JournalTicker; isNew: boolean }
  journal: JournalStore
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [ticker, setTicker] = useState(state.value)
  const [peStr, setPeStr] = useState(
    state.value.pe !== null && state.value.pe !== undefined ? String(state.value.pe) : "",
  )
  const [fwdStr, setFwdStr] = useState(
    state.value.forwardPe !== null && state.value.forwardPe !== undefined
      ? String(state.value.forwardPe)
      : "",
  )
  const [weightStr, setWeightStr] = useState(
    state.value.weightPct !== null && state.value.weightPct !== undefined
      ? String(state.value.weightPct)
      : "",
  )
  const [error, setError] = useState("")

  const close = () => {
    if (!journal.busy) journal.setTickerEditor(null)
  }

  async function submit() {
    setError("")
    try {
      const saved = await journal.persistTicker(
        {
          ...ticker,
          symbol: ticker.symbol.trim().toUpperCase(),
          pe: numOrNull(peStr),
          forwardPe: numOrNull(fwdStr),
          weightPct: numOrNull(weightStr),
        },
        false,
      )
      if (!saved) return
      journal.setTickerEditor(null)
      notify(t("journal.modal.tickerSaved", { symbol: saved.symbol }))
    } catch (e) {
      setError(String(e))
    }
  }

  return (
    <Modal
      title={
        state.isNew
          ? t("journal.modal.tickerNewTitle")
          : t("journal.modal.tickerEditTitle", { symbol: ticker.symbol })
      }
      close={close}
    >
      <div className="jf-form">
        <div className="jf-grid-2">
          <label>
            {t("journal.modal.symbol")}
            <Input
              autoFocus={state.isNew}
              disabled={!state.isNew}
              placeholder={t("journal.modal.symbolPlaceholder")}
              maxLength={15}
              value={ticker.symbol}
              onChange={(e) => setTicker({ ...ticker, symbol: e.target.value.toUpperCase() })}
            />
          </label>
          <label>
            {t("journal.modal.company")}
            <Input
              placeholder={t("journal.modal.optional")}
              maxLength={80}
              value={ticker.companyName}
              onChange={(e) => setTicker({ ...ticker, companyName: e.target.value })}
            />
          </label>
        </div>

        <div className="jf-grid-3">
          <label>
            PE (TTM)
            <Input
              type="number"
              step="0.1"
              placeholder={t("journal.modal.optional")}
              value={peStr}
              onChange={(e) => setPeStr(e.target.value)}
            />
          </label>
          <label>
            Fwd PE
            <Input
              type="number"
              step="0.1"
              placeholder={t("journal.modal.optional")}
              value={fwdStr}
              onChange={(e) => setFwdStr(e.target.value)}
            />
          </label>
          <label>
            {t("journal.modal.weightLabel")}
            <Input
              type="number"
              step="0.5"
              placeholder={t("journal.modal.optional")}
              value={weightStr}
              onChange={(e) => setWeightStr(e.target.value)}
            />
          </label>
        </div>

        <label>
          {t("journal.modal.nextCatalyst")}
          <Input
            maxLength={100}
            placeholder={t("journal.modal.nextCatalystPlaceholder")}
            value={ticker.nextCatalyst}
            onChange={(e) => setTicker({ ...ticker, nextCatalyst: e.target.value })}
          />
        </label>

        {error && (
          <p className="danger" role="alert">
            {error}
          </p>
        )}

        <div className="actions">
          <Button size="small" variant="tertiary" onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button size="small" disabled={journal.busy || !ticker.symbol.trim()} onClick={() => void submit()}>
            {t("common.save")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function JournalDayModal({
  initial,
  journal,
  notify,
}: {
  initial: JournalDay
  journal: JournalStore
  notify: (msg: string) => void
}) {
  const { t } = useTranslation()
  const [day, setDay] = useState<JournalDay>(initial)
  const [error, setError] = useState("")
  const close = () => {
    if (!journal.busy) journal.setDayEditor(null)
  }

  function addEvent() {
    const next: SharedEvent = { category: "宏观", title: "", date: "", impact: "" }
    setDay((d) => ({ ...d, sharedEvents: [...d.sharedEvents, next] }))
  }

  function addMacro() {
    const next: MacroJudgment = { title: "", rationale: "", evidence: "mixed" }
    setDay((d) => ({ ...d, macroJudgments: [...d.macroJudgments, next] }))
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
            <div key={i} className="jf-catalyst-row">
              <Select
                size="md"
                fullWidth
                value={ev.category}
                onChange={(e) =>
                  setDay((d) => ({
                    ...d,
                    sharedEvents: d.sharedEvents.map((x, idx) =>
                      idx === i ? { ...x, category: e.target.value } : x,
                    ),
                  }))
                }
              >
                <option value="宏观">{t("journal.day.catMacro")}</option>
                <option value="行业">{t("journal.day.catSector")}</option>
              </Select>
              <Input
                placeholder={t("journal.modal.eventTitle")}
                value={ev.title}
                onChange={(e) =>
                  setDay((d) => ({
                    ...d,
                    sharedEvents: d.sharedEvents.map((x, idx) =>
                      idx === i ? { ...x, title: e.target.value } : x,
                    ),
                  }))
                }
              />
              <Input
                type="date"
                value={ev.date}
                onChange={(e) =>
                  setDay((d) => ({
                    ...d,
                    sharedEvents: d.sharedEvents.map((x, idx) =>
                      idx === i ? { ...x, date: e.target.value } : x,
                    ),
                  }))
                }
              />
              <Input
                placeholder={t("journal.modal.eventImpact")}
                value={ev.impact}
                onChange={(e) =>
                  setDay((d) => ({
                    ...d,
                    sharedEvents: d.sharedEvents.map((x, idx) =>
                      idx === i ? { ...x, impact: e.target.value } : x,
                    ),
                  }))
                }
              />
              <button
                type="button"
                className="jf-del-icon"
                aria-label={t("journal.modal.deleteEvent")}
                onClick={() =>
                  setDay((d) => ({ ...d, sharedEvents: d.sharedEvents.filter((_, idx) => idx !== i) }))
                }
              >
                <Trash2 size={14} />
              </button>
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
                  onChange={(e) =>
                    setDay((d) => ({
                      ...d,
                      macroJudgments: d.macroJudgments.map((x, idx) =>
                        idx === i ? { ...x, title: e.target.value } : x,
                      ),
                    }))
                  }
                />
                <Select
                  size="md"
                  fullWidth
                  value={item.evidence}
                  onChange={(e) =>
                    setDay((d) => ({
                      ...d,
                      macroJudgments: d.macroJudgments.map((x, idx) =>
                        idx === i ? { ...x, evidence: e.target.value as EvidenceStatus } : x,
                      ),
                    }))
                  }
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
                  onClick={() =>
                    setDay((d) => ({ ...d, macroJudgments: d.macroJudgments.filter((_, idx) => idx !== i) }))
                  }
                >
                  <Trash2 size={14} />
                </button>
              </div>
              <TextArea
                rows={2}
                placeholder={t("journal.modal.judgmentRationale")}
                value={item.rationale}
                onChange={(e) =>
                  setDay((d) => ({
                    ...d,
                    macroJudgments: d.macroJudgments.map((x, idx) =>
                      idx === i ? { ...x, rationale: e.target.value } : x,
                    ),
                  }))
                }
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
