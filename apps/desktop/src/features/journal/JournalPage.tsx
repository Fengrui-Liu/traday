import type { PrefillMode } from "../assistant/composerInput"
import type { Method } from "../methods/methods"
import { DailyLayeredView } from "./DailyLayeredView"
import { JournalMatrix } from "./JournalMatrix"
import { JournalDayModal, JournalEntryModal } from "./JournalModals"
import { JournalTimelineView } from "./JournalTimelineView"
import { PortfolioPlansView } from "./PortfolioPlansView"
import { StockDetailView } from "./StockDetailView"
import type { JournalStore } from "./useJournal"

export function JournalPage({
  journal,
  methods,
  askAssistant,
  hasAssistantDraft,
  prefillAssistant,
  openMethods,
  notify,
}: {
  journal: JournalStore
  methods: Method[]
  askAssistant: () => void
  hasAssistantDraft?: () => boolean
  prefillAssistant?: (prompt: string, mode?: PrefillMode) => void
  openMethods: (id?: string) => void
  notify: (msg: string) => void
}) {
  const detailView = journal.view.mode === "detail" ? journal.view : undefined
  const detailEntry = detailView
    ? (journal.bundle.entries.find((e) => e.id === detailView.entryId) ??
      journal.bundle.entries.find(
        (e) => e.symbol === detailView.symbol && e.sessionDate === detailView.sessionDate,
      ))
    : undefined

  return (
    <>
      {journal.view.mode === "detail" && detailEntry ? (
        <StockDetailView
          journal={journal}
          entry={detailEntry}
          methods={methods}
          askAssistant={askAssistant}
          openMethods={openMethods}
          notify={notify}
        />
      ) : journal.view.mode === "day" ? (
        <DailyLayeredView
          journal={journal}
          sessionDate={journal.view.sessionDate}
          askAssistant={askAssistant}
        />
      ) : journal.view.mode === "plans" ? (
        <PortfolioPlansView journal={journal} askAssistant={askAssistant} />
      ) : journal.view.mode === "timeline" ? (
        <JournalTimelineView journal={journal} symbol={journal.view.symbol} askAssistant={askAssistant} />
      ) : (
        <JournalMatrix
          journal={journal}
          askAssistant={askAssistant}
          hasAssistantDraft={hasAssistantDraft}
          prefillAssistant={prefillAssistant}
        />
      )}

      {journal.entryEditor && (
        <JournalEntryModal state={journal.entryEditor} journal={journal} notify={notify} />
      )}
      {journal.dayEditor && <JournalDayModal state={journal.dayEditor} journal={journal} notify={notify} />}
    </>
  )
}
