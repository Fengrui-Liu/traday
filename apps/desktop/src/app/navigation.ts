import { useEffect, useState, type RefObject } from "react"
import { workspacePrefs, type Page, type Preferences } from "../features/settings/preferences"
import type { Navigation } from "./Workspace"
import type { Board, Workspace } from "../lib/workspace"
import type { MethodLibrary } from "../features/methods/methods"
import type { JournalStore } from "../features/journal/useJournal"
import type { NewsStore } from "../features/news/useNews"
import type { Overlay } from "./AppModals"
export function useWorkspacePage(start: Preferences["start"]) {
  const [page, setPage] = useState<Page>(() => {
    if (start !== "last") return start
    const last = workspacePrefs().getItem("workspace.page")
    return last === "methods" || last === "journal" || last === "news" ? last : "boards"
  })
  useEffect(() => {
    if (page !== "settings") workspacePrefs().setItem("workspace.page", page)
  }, [page])
  return [page, setPage] as const
}
type Actions = {
  doc: Workspace
  board: Board
  page: Page
  editing: boolean
  choose: (id: string) => void
  navigate: (page: Page) => void
  journal: JournalStore
  methods: MethodLibrary
  news: NewsStore
  refer: (id: string) => void
  open: (name: Overlay) => void
  startThread: RefObject<(() => void) | null>
  focus: () => void
  dialog: (name: Overlay) => void
}
export function workspaceNavigation({
  doc,
  board,
  page,
  editing,
  choose,
  navigate,
  journal,
  methods,
  news,
  refer,
  open,
  startThread,
  focus,
  dialog,
}: Actions): Navigation {
  return {
    boards: doc.boards,
    current: board.id,
    page,
    editing,
    board: (id, card) => {
      choose(id)
      if (card)
        requestAnimationFrame(() => {
          const element = document.querySelector<HTMLElement>(
            ".scroller [data-card='" + CSS.escape(card) + "']",
          )
          element?.scrollIntoView({ block: "center" })
          element?.focus({ preventScroll: true })
        })
    },
    journal: (entry) => {
      navigate("journal")
      if (entry) journal.openDetail(entry)
    },
    journalDue: journal.matrix.dueCount,
    news: () => navigate("news"),
    methods: (kind, id) => {
      navigate("methods")
      if (kind) methods.select(kind, id)
    },
    settings: () => navigate("settings"),
    newChat: () => {
      refer("")
      methods.refer(undefined)
      news.clearQuoted()
      open(null)
      startThread.current?.()
      focus()
    },
    newBoard: () => dialog("new"),
    search: () => dialog("search"),
  }
}
