import { useMemo } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { ArrowLeft, ChevronLeft, ChevronRight, MessageSquareText, Pencil } from "lucide-react"
import {
  daysUntil,
  formatPrice,
  formatShortMonthDay,
  formatSignedPct,
  freshDay,
  hasPendingReview,
  todayIso,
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
  const today = useMemo(() => todayIso(), [])
  const day = journal.matrix.daysByDate.get(sessionDate) ?? freshDay(sessionDate)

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

  const reviewCount = entries.filter((e) => hasPendingReview(e, today)).length

  return (
    <div className="jd-root">
      <header className="jday-header">
        <div className="jday-top-row">
          <div className="jday-top-left">
            <Button
              size="small"
              variant="secondary"
              iconLeft={<ArrowLeft size={14} />}
              onClick={journal.backToMatrix}
            >
              {t("journal.day.backMatrix")}
            </Button>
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

          <div className="jday-top-right">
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
            <Button
              size="small"
              variant="secondary"
              iconLeft={<Pencil size={13} />}
              onClick={() => journal.setDayEditor({ ...day })}
            >
              {t("journal.day.editLayered")}
            </Button>
            <Button
              size="small"
              className="jm-primary-btn"
              iconLeft={<MessageSquareText size={13} />}
              onClick={askAssistant}
            >
              {t("journal.day.aiReviewToday")}
            </Button>
          </div>
        </div>

        <div className="jday-title-block">
          <h1>{t("journal.day.title", { date: sessionDate })}</h1>
          <p className="secondary">
            {day.marketNote || day.headline || t("journal.day.fallbackNote", { count: entries.length })}
          </p>
        </div>
      </header>

      <div className="jd-scroll">
        {/* Section 1: Shared Upcoming Events */}
        <section className="jday-section">
          <div className="jday-sec-head">
            <h2>{t("journal.day.eventsHeading")}</h2>
            <span className="secondary">
              {t("journal.day.eventsSub", { count: day.sharedEvents.length })}
            </span>
          </div>

          {day.sharedEvents.length === 0 ? (
            <div className="jd-card jday-empty-inline">
              <span className="secondary">{t("journal.day.eventsEmpty")}</span>
              <Button size="small" variant="tertiary" onClick={() => journal.setDayEditor({ ...day })}>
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
            <span className="secondary">
              {t("journal.day.macroSub", { count: day.macroJudgments.length })}
            </span>
          </div>

          {day.macroJudgments.length === 0 ? (
            <div className="jd-card jday-empty-inline">
              <span className="secondary">{t("journal.day.macroEmpty")}</span>
              <Button size="small" variant="tertiary" onClick={() => journal.setDayEditor({ ...day })}>
                {t("journal.day.addMacro")}
              </Button>
            </div>
          ) : (
            <div className="jd-card jday-macro-list">
              {day.macroJudgments.map((item, i) => (
                <article key={`${item.title}-${i}`} className="jday-macro-row">
                  <div className="jday-macro-body">
                    <h3>{item.title}</h3>
                    <p>{item.rationale}</p>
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
                    const price = e.anchorPrice ?? journal.quotes[e.symbol]?.close ?? null
                    const chg = e.anchorChangePct ?? null
                    const pending = hasPendingReview(e, today)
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
    </div>
  )
}
