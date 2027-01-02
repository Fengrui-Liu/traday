import { useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  History,
  MessageSquareText,
  Pencil,
} from "lucide-react"
import { PageHeader } from "../../components/Controls"
import { MarkdownText } from "../../components/MarkdownText"
import { Modal } from "../../components/Modal"
import { getResolvedLocale } from "../../lib/i18n"
import { openExternalUrl } from "../../lib/ipc"
import {
  daysUntil,
  formatPrice,
  formatShortMonthDay,
  formatSignedPct,
  freshDay,
  type JournalDay,
  type JournalEntry,
} from "./index"
import type { JournalStore } from "./useJournal"

export function DailyLayeredView({
  journal,
  sessionDate,
  askAssistant,
}: {
  journal: JournalStore
  sessionDate: string
  askAssistant: () => void
}) {
  const { t } = useTranslation()
  const today = journal.matrix.asOfDate
  const day = journal.matrix.daysByDate.get(sessionDate) ?? freshDay(sessionDate)
  const [dayHistory, setDayHistory] = useState<JournalDay[] | null>(null)
  const [loadingHistory, setLoadingHistory] = useState(false)
  const dateLocale = getResolvedLocale() === "en" ? "en-US" : "zh-CN"

  async function openHistory() {
    setLoadingHistory(true)
    try {
      const rows = await journal.journalDayHistory(sessionDate)
      setDayHistory(rows.length > 0 ? rows : [day])
    } catch {
      setDayHistory([day])
    } finally {
      setLoadingHistory(false)
    }
  }

  const allDates = journal.matrix.dates
  const idx = allDates.indexOf(sessionDate)
  const newerDate = idx > 0 ? allDates[idx - 1] : null
  const olderDate = idx >= 0 && idx < allDates.length - 1 ? allDates[idx + 1] : null

  const entries: JournalEntry[] = useMemo(
    () =>
      journal.bundle.entries
        .filter((e) => e.sessionDate === sessionDate)
        .sort((a, b) => a.symbol.localeCompare(b.symbol)),
    [journal.bundle.entries, sessionDate],
  )

  const reviewCount = entries.filter((e) => journal.matrix.latestDueIds.has(e.id)).length

  return (
    <div className="wp-page jd-root">
      <PageHeader
        titleGroupClassName="jday-title-group"
        leading={
          <Button
            size="small"
            variant="secondary"
            iconLeft={<ArrowLeft size={14} />}
            onClick={journal.backToMatrix}
          >
            {t("journal.day.backMatrix")}
          </Button>
        }
        title={t("journal.day.title", { date: sessionDate })}
        actions={
          <>
            <Button
              size="small"
              variant="secondary"
              disabled={!olderDate}
              iconLeft={<ChevronLeft size={13} />}
              onClick={() => olderDate && journal.openDay(olderDate)}
            >
              {olderDate ? formatShortMonthDay(olderDate) : t("journal.day.older")}
            </Button>
            <Button
              size="small"
              variant="secondary"
              disabled={!newerDate}
              iconRight={<ChevronRight size={13} />}
              onClick={() => newerDate && journal.openDay(newerDate)}
            >
              {newerDate ? formatShortMonthDay(newerDate) : t("common.latest")}
            </Button>
            {day.revision > 0 && (
              <Button
                size="small"
                variant="secondary"
                disabled={loadingHistory}
                iconLeft={<History size={13} />}
                onClick={() => void openHistory()}
              >
                {t("journal.day.historyBtn", { rev: day.revision })}
              </Button>
            )}
            <Button
              size="small"
              variant="secondary"
              iconLeft={<Pencil size={13} />}
              onClick={() => journal.setDayEditor({ value: { ...day } })}
            >
              {t("journal.day.editLayered")}
            </Button>
            <Button size="small" iconLeft={<MessageSquareText size={13} />} onClick={askAssistant}>
              {t("journal.day.aiReviewToday")}
            </Button>
          </>
        }
      />

      <div className="wp-bar">
        {(day.marketNote || day.headline) && (
          <p className="jday-note secondary">{day.marketNote || day.headline}</p>
        )}
        <div className="jday-counters">
          <span>
            {t("journal.day.cntEvents")} <b>{day.sharedEvents.length}</b>
          </span>
          <span>
            {t("journal.day.cntMacro")} <b>{day.macroJudgments.length}</b>
          </span>
          <span>
            {t("journal.day.cntChanges")} <b>{entries.length}</b>
          </span>
          <span>
            {t("journal.day.cntReview")} <b className="jday-bronze">{reviewCount}</b>
          </span>
        </div>
      </div>

      <div className="jd-scroll">
        {/* Section 1: Shared Upcoming Events */}
        <section className="jday-section">
          <div className="jday-sec-head">
            <h2>{t("journal.day.eventsHeading")}</h2>
          </div>

          {day.sharedEvents.length === 0 ? (
            <div className="jd-card jday-empty-inline">
              <span className="secondary">{t("journal.day.eventsEmpty")}</span>
              <Button
                size="small"
                variant="tertiary"
                onClick={() => journal.setDayEditor({ value: { ...day } })}
              >
                {t("journal.day.addEvent")}
              </Button>
            </div>
          ) : (
            <div className="jday-events-grid">
              {day.sharedEvents.map((ev, i) => {
                const diff = ev.date ? daysUntil(ev.date, today) : null
                const isMacro = ev.category.includes("宏观") || ev.category.toLowerCase().includes("macro")
                return (
                  <article key={`${ev.title}-${i}`} className="jd-card jday-event-card">
                    <div className="jday-event-top">
                      <span className={"jm-pill " + (isMacro ? "is-bronze" : "is-pine")}>
                        {isMacro
                          ? t("journal.day.catMacro")
                          : ev.category === "行业"
                            ? t("journal.day.catSector")
                            : ev.category || t("journal.day.catMacro")}
                      </span>
                      {ev.date && (
                        <span className="secondary">
                          {ev.date}
                          {diff !== null && diff > 0
                            ? ` · ${t("journal.detail.daysLater", { days: diff })}`
                            : ""}
                        </span>
                      )}
                    </div>
                    <h3>{ev.title}</h3>
                    {ev.impact && <p className="secondary">{ev.impact}</p>}
                    {(ev.publishedDate || ev.sourceUrl) && (
                      <div className="jday-event-meta secondary">
                        {ev.publishedDate && (
                          <span>{t("journal.day.publishedDate", { date: ev.publishedDate })}</span>
                        )}
                        {ev.sourceUrl && (
                          <button
                            type="button"
                            className="jd-link-url"
                            onClick={() => void openExternalUrl(ev.sourceUrl)}
                          >
                            <ExternalLink size={11} /> {t("journal.day.sourceLink")}
                          </button>
                        )}
                      </div>
                    )}
                  </article>
                )
              })}
            </div>
          )}
        </section>

        {/* Section 2: Macro & Sector Transmission Judgments */}
        <section className="jday-section">
          <div className="jday-sec-head">
            <h2>{t("journal.day.macroHeading")}</h2>
          </div>

          {day.macroJudgments.length === 0 ? (
            <div className="jd-card jday-empty-inline">
              <span className="secondary">{t("journal.day.macroEmpty")}</span>
              <Button
                size="small"
                variant="tertiary"
                onClick={() => journal.setDayEditor({ value: { ...day } })}
              >
                {t("journal.day.addMacro")}
              </Button>
            </div>
          ) : (
            <div className="jd-card jday-macro-list">
              {day.macroJudgments.map((item, i) => (
                <article key={`${item.title}-${i}`} className="jday-macro-row">
                  <div className="jday-macro-body">
                    <h3>{item.title}</h3>
                    <MarkdownText text={item.rationale} className="is-compact" />
                  </div>
                  <span className={`jday-evidence is-${item.evidence}`}>
                    {t(`journal.evidence.${item.evidence}`)}
                  </span>
                </article>
              ))}
            </div>
          )}
        </section>

        {/* Section 3: Daily Stock Changes Summary Table */}
        <section className="jday-section">
          <div className="jday-sec-head">
            <h2>{t("journal.day.changesHeading")}</h2>
            <span className="secondary">
              {t("journal.day.changesSub", { total: entries.length, due: reviewCount })}
            </span>
          </div>

          <div className="jd-card jday-table-wrap">
            {entries.length === 0 ? (
              <div className="jday-empty-inline">
                <span className="secondary">{t("journal.day.changesEmpty")}</span>
              </div>
            ) : (
              <table className="jday-table">
                <thead>
                  <tr>
                    <th>{t("journal.day.colSymbol")}</th>
                    <th>{t("journal.day.colStance")}</th>
                    <th>{t("journal.day.colAnchor")}</th>
                    <th>{t("journal.day.colSummary")}</th>
                    <th className="is-right">{t("journal.day.colReview")}</th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((e) => {
                    const price = e.anchorPrice ?? null
                    const chg = e.anchorChangePct ?? null
                    const pending = journal.matrix.latestDueIds.has(e.id)
                    return (
                      <tr key={e.id} onClick={() => journal.openDetail(e)}>
                        <td>
                          <b>{e.symbol}</b>{" "}
                          {e.companyName && <span className="secondary">{e.companyName}</span>}
                        </td>
                        <td>
                          {e.previousStance ? (
                            <span>
                              {t(`journal.stance.${e.previousStance}`)} →{" "}
                              <b className={`jm-stance-txt-${e.stance}`}>{t(`journal.stance.${e.stance}`)}</b>
                            </span>
                          ) : (
                            <b className={`jm-stance-txt-${e.stance}`}>{t(`journal.stance.${e.stance}`)}</b>
                          )}
                        </td>
                        <td className="is-nowrap">
                          <b>{formatPrice(price)}</b>{" "}
                          {chg !== null && (
                            <span className={chg >= 0 ? "is-up" : "is-down"}>{formatSignedPct(chg, 2)}</span>
                          )}
                        </td>
                        <td className="jday-summary-td">{e.summary}</td>
                        <td className="is-right">
                          {e.reviewDate || e.reviewNote ? (
                            <span className={"jm-pill " + (pending ? "is-bronze" : "is-neutral")}>
                              {e.reviewNote || formatShortMonthDay(e.reviewDate)}
                            </span>
                          ) : (
                            <span className="secondary">—</span>
                          )}
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            )}
          </div>
        </section>
      </div>

      {dayHistory && (
        <Modal
          title={t("journal.day.historyTitle", { date: sessionDate })}
          close={() => setDayHistory(null)}
          large
        >
          <div className="jd-history-list">
            {dayHistory.map((ver) => (
              <article key={ver.revision} className="jd-history-row">
                <div className="jd-history-head">
                  <strong>{t("journal.day.versionLabel", { rev: ver.revision })}</strong>
                  <span className="secondary">
                    {ver.updatedAt ? new Date(ver.updatedAt).toLocaleString(dateLocale) : ""}
                  </span>
                </div>
                {ver.headline && <p className="jd-prose">{ver.headline}</p>}
                {ver.marketNote && <p className="secondary">{ver.marketNote}</p>}
                {ver.sharedEvents.length > 0 && (
                  <p className="secondary">
                    {t("journal.day.eventsHeading")}: {ver.sharedEvents.map((e) => e.title).join(" / ")}
                  </p>
                )}
                {ver.macroJudgments.length > 0 && (
                  <p className="secondary">
                    {t("journal.day.macroHeading")}:{" "}
                    {ver.macroJudgments
                      .map((m) => `${m.title} (${t(`journal.evidence.${m.evidence}`)})`)
                      .join(" / ")}
                  </p>
                )}
              </article>
            ))}
          </div>
        </Modal>
      )}
    </div>
  )
}
