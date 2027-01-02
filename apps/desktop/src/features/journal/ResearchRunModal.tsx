import { useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { Play, Sparkles } from "lucide-react"
import { Checkbox } from "../../components/Controls"
import { Modal } from "../../components/Modal"
import { tr } from "../../lib/i18n"
import { formatSignedPct, type EntryStaleness, type JournalBundle, type StalenessReason } from "./index"

export type ScopedResearchPromptOptions = {
  includeMacro: boolean
  symbols: string[]
  includePortfolio: boolean
  staleBySymbol: ReadonlyMap<string, EntryStaleness>
  dueSymbols: ReadonlySet<string>
  asOfDate: string
}

export function formatStalenessReasonLabel(
  reason: StalenessReason,
  info: EntryStaleness | undefined,
  translate: (key: string, opts?: Record<string, unknown>) => string = (k, o) => tr(k as never, o),
): string {
  if (reason === "price_move" && info?.priceMovePct != null) {
    return translate("journal.stale.reason.price_move_pct", {
      pct: formatSignedPct(info.priceMovePct, 1),
    })
  }
  if (reason === "new_filing" && info?.latestFilingDate) {
    return translate("journal.stale.reason.new_filing_date", { date: info.latestFilingDate })
  }
  return translate(`journal.stale.reason.${reason}`)
}

export function buildScopedResearchPrompt(
  opts: ScopedResearchPromptOptions,
  translate: (key: string, opts?: Record<string, unknown>) => string = (k, o) => tr(k as never, o),
): string {
  const lines: string[] = [translate("journal.run.promptHeader", { date: opts.asOfDate })]
  let step = 1
  if (opts.includeMacro) {
    lines.push(`${step}. ${translate("journal.run.promptMacro")}`)
    step += 1
  }
  if (opts.symbols.length > 0) {
    const detailList = opts.symbols.map((sym) => {
      const tags: string[] = []
      const stale = opts.staleBySymbol.get(sym)
      if (stale) {
        for (const r of stale.reasons) {
          tags.push(formatStalenessReasonLabel(r, stale, translate))
        }
      }
      if (opts.dueSymbols.has(sym)) {
        tags.push(translate("journal.matrix.dueFilter"))
      }
      return tags.length > 0 ? `${sym} (${tags.join("; ")})` : sym
    })
    lines.push(
      `${step}. ${translate("journal.run.promptStocks", {
        symbols: detailList.join(", "),
      })}`,
    )
    step += 1
  }
  if (opts.includePortfolio) {
    lines.push(`${step}. ${translate("journal.run.promptPortfolio")}`)
  }
  return lines.join("\n")
}

export function ResearchRunModal({
  bundle,
  latestDueIds,
  close,
  onLaunch,
}: {
  bundle: JournalBundle
  latestDueIds: ReadonlySet<string>
  close: () => void
  onLaunch: (prompt: string) => void
}) {
  const { t } = useTranslation()

  const { allSymbols, staleBySymbol, dueSymbols, heldSymbols, defaultSelected } = useMemo(() => {
    const latestBySym = new Map<string, (typeof bundle.entries)[number]>()
    for (const e of bundle.entries) {
      const prev = latestBySym.get(e.symbol)
      if (
        !prev ||
        e.sessionDate > prev.sessionDate ||
        (e.sessionDate === prev.sessionDate && e.revision > prev.revision)
      ) {
        latestBySym.set(e.symbol, e)
      }
    }
    const staleMap = new Map<string, EntryStaleness>()
    for (const info of Object.values(bundle.staleEntries ?? {})) {
      staleMap.set(info.symbol, info)
    }
    const dueSet = new Set<string>()
    for (const [sym, e] of latestBySym) {
      if (latestDueIds.has(e.id)) dueSet.add(sym)
    }
    const heldSet = new Set<string>((bundle.holdings ?? []).map((h) => h.symbol))
    const syms = new Set<string>()
    for (const [sym, e] of latestBySym) {
      if (e.stance !== "abandoned" || heldSet.has(sym)) syms.add(sym)
    }
    for (const sym of heldSet) syms.add(sym)

    const sorted = Array.from(syms).sort((a, b) => {
      const score = (s: string) =>
        (staleMap.has(s) ? 4 : 0) + (dueSet.has(s) ? 2 : 0) + (heldSet.has(s) ? 1 : 0)
      const diff = score(b) - score(a)
      return diff !== 0 ? diff : a.localeCompare(b)
    })

    const initial = sorted.filter((s) => staleMap.has(s) || dueSet.has(s))
    return {
      allSymbols: sorted,
      staleBySymbol: staleMap,
      dueSymbols: dueSet,
      heldSymbols: heldSet,
      defaultSelected: initial.length > 0 ? initial : sorted.slice(0, 5),
    }
  }, [bundle, latestDueIds])

  const [includeMacro, setIncludeMacro] = useState(true)
  const [includePortfolio, setIncludePortfolio] = useState(() => (bundle.holdings ?? []).length > 0)
  const [selected, setSelected] = useState<string[]>(defaultSelected)

  const toggleSymbol = (sym: string) => {
    setSelected((prev) => (prev.includes(sym) ? prev.filter((s) => s !== sym) : [...prev, sym]))
  }

  const translate = (key: string, opts?: Record<string, unknown>) => String(t(key as never, opts as never))
  const canLaunch = includeMacro || selected.length > 0 || includePortfolio

  function handleLaunch() {
    if (!canLaunch) return
    const prompt = buildScopedResearchPrompt(
      {
        includeMacro,
        symbols: selected,
        includePortfolio,
        staleBySymbol,
        dueSymbols,
        asOfDate: bundle.asOfDate,
      },
      translate,
    )
    onLaunch(prompt)
    close()
  }

  return (
    <Modal title={t("journal.run.title")} close={close}>
      <div className="jr-modal">
        <p className="secondary">{t("journal.run.desc")}</p>

        <div className="jr-stage">
          <Checkbox checked={includeMacro} onChange={(e) => setIncludeMacro(e.target.checked)}>
            <span>
              <strong>{t("journal.run.stageMacro")}</strong> · {t("journal.run.stageMacroDesc")}
            </span>
          </Checkbox>
        </div>

        <div className="jr-stage">
          <div className="jr-stage-head">
            <strong>
              {t("journal.run.stageStocks")} ({selected.length}/{allSymbols.length})
            </strong>
            <div className="jr-stage-actions">
              <button
                type="button"
                className="jf-chip"
                onClick={() =>
                  setSelected(allSymbols.filter((s) => staleBySymbol.has(s) || dueSymbols.has(s)))
                }
              >
                {t("journal.run.selectAffected")}
              </button>
              <button type="button" className="jf-chip" onClick={() => setSelected(allSymbols)}>
                {t("common.all")}
              </button>
              <button type="button" className="jf-chip" onClick={() => setSelected([])}>
                {t("journal.run.clear")}
              </button>
            </div>
          </div>
          {allSymbols.length === 0 ? (
            <p className="secondary">{t("journal.run.noSymbols")}</p>
          ) : (
            <div className="jr-symbol-list">
              {allSymbols.map((sym) => {
                const stale = staleBySymbol.get(sym)
                const isDue = dueSymbols.has(sym)
                const isHeld = heldSymbols.has(sym)
                const checked = selected.includes(sym)
                return (
                  <label key={sym} className={"jr-symbol-row" + (checked ? " is-checked" : "")}>
                    <Checkbox checked={checked} onChange={() => toggleSymbol(sym)}>
                      <b>{sym}</b>
                    </Checkbox>
                    <div className="jr-symbol-tags">
                      {stale?.reasons.map((r) => (
                        <span key={r} className="jm-pill is-bronze">
                          {formatStalenessReasonLabel(r, stale, translate)}
                        </span>
                      ))}
                      {isDue && <span className="jm-pill is-bronze">{t("journal.matrix.dueFilter")}</span>}
                      {isHeld && <span className="jm-pill is-pine">{t("journal.matrix.heldFilter")}</span>}
                      {!stale && !isDue && (
                        <span className="secondary">{t("journal.run.unchangedLabel")}</span>
                      )}
                    </div>
                  </label>
                )
              })}
            </div>
          )}
        </div>

        <div className="jr-stage">
          <Checkbox checked={includePortfolio} onChange={(e) => setIncludePortfolio(e.target.checked)}>
            <span>
              <strong>{t("journal.run.stagePortfolio")}</strong> · {t("journal.run.stagePortfolioDesc")}
            </span>
          </Checkbox>
        </div>

        <div className="jr-note">
          <Sparkles size={13} />
          <span>{t("journal.run.prefillNote")}</span>
        </div>

        <div className="actions">
          <Button size="small" variant="tertiary" onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button size="small" disabled={!canLaunch} iconLeft={<Play size={12} />} onClick={handleLaunch}>
            {t("journal.run.launchBtn")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
