import { useUpdateCheck } from "./useUpdateCheck"
import { workspaceNavigation, useWorkspacePage } from "./navigation"
import { Suspense, lazy, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { MessageCircle } from "lucide-react"
import { ThemeProvider, useSystemThemeMode } from "@openuidev/react-ui"
import { tradayDarkTheme, tradayLightTheme } from "../styles/theme"
import type { TableInput } from "../lib/ipc"
import { apply, type Setup } from "./workspaceSession"
import { AppModals, type Overlay } from "./AppModals"
import { add, duplicate, uid, type Proposal, type Filters } from "../features/boards/board"
import type { Board, Workspace, Program } from "../lib/workspace"
import { BoardView } from "../features/boards/BoardView"
import { Chat } from "../features/assistant/Chat"
import { asBoard, cardsOf, prefixFor, type CardInfo } from "../features/boards/layout"
import { JournalPage } from "../features/journal/JournalPage"
import { freshEntry, proposalToEntry, todayIso, type JournalEntry } from "../features/journal"
import { useJournal } from "../features/journal/useJournal"
import { useMethods, reviewDraft } from "../features/methods/methods"
import { MethodsPage } from "../features/methods/MethodsPage"
import { NewsPage } from "../features/news/NewsPage"
import type { NewsStory } from "../features/news/types"
import { useNews } from "../features/news/useNews"
import { usePreferences, workspacePrefs, type Page } from "../features/settings/preferences"
import { DataContext } from "../features/boards/Surface"
import { useAppShortcuts } from "./useAppShortcuts"
import { AssistantPane, WindowToolbar, useWindowChrome } from "./WindowChrome"
import { railWidth } from "./windowLayout"
import { WorkspaceNav } from "./Workspace"

const SettingsPage = lazy(() =>
  import("../features/settings/SettingsPage").then((m) => ({ default: m.SettingsPage })),
)

export function App({ setup }: { setup: Setup }) {
  const { t, i18n } = useTranslation()
  const settings = usePreferences(setup.providers)
  const methods = useMethods()
  const [catalog, configure] = useState(setup.catalog)
  const [page, setPage] = useWorkspacePage(settings.prefs.start)
  const journal = useJournal(catalog.epoch, page === "journal")
  const journalGroups = useMemo(() => {
    const latestBySym = new Map<string, JournalEntry>()
    for (const e of journal.bundle.entries) {
      const prev = latestBySym.get(e.symbol)
      if (
        !prev ||
        e.sessionDate > prev.sessionDate ||
        (e.sessionDate === prev.sessionDate && e.revision > prev.revision)
      ) {
        latestBySym.set(e.symbol, e)
      }
    }
    const tickerBySym = new Map(journal.bundle.tickers.map((tk) => [tk.symbol, tk]))
    const allSyms = new Set<string>()
    for (const tk of journal.bundle.tickers) allSyms.add(tk.symbol)
    for (const e of journal.bundle.entries) allSyms.add(e.symbol)

    const holdings: string[] = []
    const watchlist: string[] = []
    for (const sym of allSyms) {
      const stance = latestBySym.get(sym)?.stance ?? "watching"
      if (stance === "abandoned") continue
      const weight = tickerBySym.get(sym)?.weightPct ?? null
      if (stance === "holding" || (weight !== null && weight > 0)) {
        holdings.push(sym)
      } else {
        watchlist.push(sym)
      }
    }
    holdings.sort()
    watchlist.sort()
    return { holdings, watchlist }
  }, [journal.bundle])
  const resolvedLocale = i18n.language === "en" ? "en" : "zh-CN"
  const news = useNews(catalog.epoch, journalGroups, {
    active: page === "news",
    mode: settings.prefs.newsTranslate,
    locale: resolvedLocale,
    provider: settings.provider,
    httpId: settings.providers.http?.id,
  })
  const startThread = useRef<() => void>(null)
  const onBoard = page === "boards"
  const [snapshot, save] = useState(setup.snapshot)
  const [drafts, setDrafts] = useState<Workspace[]>([])
  const editing = drafts.length > 0
  const doc = drafts.at(-1) ?? snapshot.document
  const [selected, select] = useState(() => workspacePrefs().getItem("board") || doc.boards[0].id)
  const board = doc.boards.find((b) => b.id === selected) ?? doc.boards[0]
  const chrome = useWindowChrome()
  const [overlay, open] = useState<Overlay>(null)
  const [modal, expand] = useState<{ title: string; program: Program } | null>(null)
  const [editor, edit] = useState<CardInfo | null>(null)
  const [targetId, refer] = useState("")
  const [renaming, rename] = useState(false)
  const [text, type] = useState("")
  const [proposal, suggest] = useState<TableInput>()
  const [date, setDate] = useState("")
  const [busy, setBusy] = useState(false)
  const updated = useUpdateCheck()
  const [message, notify] = useState("")
  const mode = useSystemThemeMode()
  const lock = useRef(false)
  const boardScroller = useRef<HTMLDivElement>(null)
  const cards = cardsOf(board.program)
  const filters = useMemo(() => ({ current: {} as Filters }), [board.id, board.program, date, catalog])
  const target = onBoard ? cards.find((b) => b.id === targetId) : undefined
  const connection = settings.provider === "http" ? settings.providers.http?.id : settings.provider
  useEffect(() => {
    refer("")
    methods.refer(undefined)
  }, [connection, settings.prefs.useMethods])
  useEffect(() => {
    workspacePrefs().setItem("board", board.id)
  }, [board.id])
  useEffect(() => {
    if (message) {
      const t = setTimeout(() => notify(""), 4600)
      return () => clearTimeout(t)
    }
  }, [message])
  function start() {
    if (!editing) setDrafts([doc])
    open(null)
  }
  const [focusRequest, requestFocus] = useReducer((n: number) => n + 1, 0)
  function focus() {
    chrome.assistant(true)
    requestFocus()
  }
  // Wait for React to remove inert. OpenUI can mount both the welcome and thread composers.
  useLayoutEffect(() => {
    if (!focusRequest) return
    const inputs = document.querySelectorAll<HTMLElement>(".agent textarea, .agent [contenteditable=true]")
    const input = Array.from(inputs).find((el) => el.offsetWidth && el.offsetHeight && !el.closest("[inert]"))
    input?.focus({ preventScroll: true })
  }, [focusRequest])
  function endEditing() {
    rename(false)
    setDrafts([])
  }
  function discard() {
    endEditing()
    open(null)
    refer("")
  }
  function cancel() {
    if (drafts.length > 1) open("discard")
    else discard()
  }
  async function commit(next: Workspace | null, after?: () => void, boardId?: string) {
    if (lock.current) return
    lock.current = true
    setBusy(true)
    try {
      const result = await apply(snapshot.revision, next, boardId)
      save(result)
      endEditing()
      notify(next ? t("common.saved") : t("common.undone"))
      after?.()
    } catch (e) {
      notify(String(e))
    } finally {
      lock.current = false
      setBusy(false)
    }
  }
  function update(b: Board, after?: () => void) {
    if (b === board || lock.current) return
    const next = { ...doc, boards: doc.boards.map((item) => (item.id === b.id ? b : item)) }
    if (editing) {
      setDrafts([...drafts, next])
      after?.()
    } else void commit(next, after)
  }
  const canBoardUndo = !snapshot.structuralUndo && Boolean(snapshot.boardUndo?.[board.id])
  function undo() {
    if (editing) {
      if (drafts.length > 1) setDrafts(drafts.slice(0, -1))
    } else if (canBoardUndo) {
      void commit(null, undefined, board.id)
    } else if (snapshot.canUndo) {
      void commit(null)
    }
  }
  function pin(p: Proposal) {
    try {
      if (p.create) {
        if (doc.boards.some((b) => b.id === p.board)) {
          choose(p.board)
          return
        }
        const created = add({ id: p.board, ...p.create, program: asBoard() }, p)
        changeBoards([...doc.boards, created], created.id)
        return
      }
      const next = add(board, p)
      const scroller = boardScroller.current
      update(next, () => {
        refer(
          p.target?.card?.id ?? cardsOf(next.program).find((c) => c.id.startsWith(prefixFor(p.id)))?.id ?? "",
        )
        if (!p.target && scroller)
          requestAnimationFrame(() => {
            // Saving may complete after the user changed boards or opened settings.
            if (boardScroller.current === scroller) scroller.scrollTop = scroller.scrollHeight
          })
      })
    } catch (e) {
      notify(String(e))
    }
  }
  function navigate(next: Page) {
    chrome.dismiss()
    if (next !== "methods") methods.refer(undefined)
    if (next !== "boards") refer("")
    rename(false)
    open(null)
    setPage(next)
  }
  function choose(id: string) {
    navigate("boards")
    select(id)
    refer("")
  }
  function changeBoards(boards: Board[], id: string) {
    if (busy) return
    if (boards.length > 32) {
      notify(t("modals.maxBoards"))
      return
    }
    const next = { ...doc, boards }
    if (editing) {
      setDrafts([...drafts, next])
      choose(id)
    } else void commit(next, () => choose(id))
  }
  function create() {
    if (!text.trim()) return
    const id = uid()
    changeBoards([...doc.boards, { id, title: text.trim(), program: asBoard() }], id)
  }
  function copy() {
    const next = duplicate(board)
    changeBoards([...doc.boards, next], next.id)
  }
  function removeBoard() {
    const next = doc.boards.filter((b) => b.id !== board.id)
    if (next.length) changeBoards(next, next[0].id)
  }
  function dialog(name: Overlay) {
    chrome.dismiss()
    type("")
    open(name)
  }
  const nav = workspaceNavigation({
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
  })
  function openQuickJournal() {
    navigate("journal")
    journal.backToMatrix()
    journal.setEntryEditor({
      value: freshEntry(journal.selectedCell?.symbol ?? "", todayIso()),
      isNew: true,
    })
  }
  function addStoryToJournal(story: NewsStory) {
    const primarySym = story.symbols.find((s) => s !== "宏观" && s !== "自定义源") ?? ""
    const dateStr = story.publishedAt ? story.publishedAt.slice(0, 10) : todayIso()
    const prev = primarySym
      ? journal.bundle.entries
          .filter((e) => e.symbol === primarySym)
          .sort((a, b) => b.sessionDate.localeCompare(a.sessionDate))[0]
      : undefined
    const ticker = primarySym ? journal.bundle.tickers.find((t) => t.symbol === primarySym) : undefined
    const live = primarySym ? journal.quotes[primarySym] : undefined
    const draft = freshEntry(primarySym, todayIso(), prev, ticker)
    if (live) {
      draft.anchorPrice = live.close
      draft.anchorChangePct = live.changePct
    }
    draft.summary = story.title.slice(0, 240)
    draft.analysis = [
      story.title,
      story.summary,
      t("news.sourcePrefix", { publisher: story.publisher, link: story.link }),
    ]
      .filter(Boolean)
      .join("\n\n")
    draft.catalysts = [
      {
        title: story.title.slice(0, 96),
        date: /^\d{4}-\d{2}-\d{2}$/.test(dateStr) ? dateStr : todayIso(),
        kind: "past" as const,
        note: story.publisher,
      },
      ...draft.catalysts,
    ].slice(0, 12)
    navigate("journal")
    journal.setEntryEditor({ value: draft, isNew: true })
  }
  useAppShortcuts({
    page,
    onBoard,
    editing,
    renaming,
    busy,
    blocked: Boolean(editor || modal || overlay),
    chrome,
    navigate,
    openSettings: nav.settings,
    focusAssistant: focus,
    newChat: nav.newChat,
    newBoard: nav.newBoard,
    openSearch: nav.search,
    openQuickJournal,
    refreshNews: () => void news.refreshFeed({ force: true }),
    saveBoard: () => void commit(doc),
    startEditing: start,
    cancelEditing: cancel,
    undoBoard: undo,
  })
  const close = () => open(null)
  const undoDisabled = editing ? drafts.length <= 1 : !(canBoardUndo || snapshot.canUndo)
  return (
    <DataContext.Provider value={{ mode, date, catalog, filters }}>
      <ThemeProvider mode={mode} lightTheme={tradayLightTheme} darkTheme={tradayDarkTheme}>
        <div className={"app " + mode}>
          <WindowToolbar
            chrome={chrome}
            search={nav.search}
            update={
              updated
                ? {
                    label: t("nav.restartApp"),
                    title: editing ? t("nav.updateEditingBanner") : t("nav.updateReadyBanner"),
                    disabled: editing || busy,
                    onClick: () => open("restart"),
                  }
                : undefined
            }
          />
          <div className="work-area" style={{ "--rail-width": railWidth + "px" } as React.CSSProperties}>
            <WorkspaceNav nav={nav} chrome={chrome} />
            <main
              className={onBoard ? "board-page" : "work-page"}
              inert={chrome.floating}
              onPointerDownCapture={() => chrome.sidebar(false)}
            >
              {page === "journal" ? (
                <JournalPage
                  journal={journal}
                  methods={methods.items}
                  askAssistant={focus}
                  openMethods={(id) => nav.methods("rule", id)}
                  notify={notify}
                />
              ) : page === "news" ? (
                <NewsPage
                  news={news}
                  publicAccess={catalog.online}
                  translateMode={settings.prefs.newsTranslate}
                  onChangeTranslateMode={(newsTranslate) => settings.patch({ newsTranslate })}
                  openSettings={nav.settings}
                  askWithStory={(story) => {
                    news.quoteStory(story)
                    focus()
                  }}
                  addToJournal={addStoryToJournal}
                  notify={notify}
                />
              ) : page === "methods" ? (
                <MethodsPage
                  library={methods}
                  ask={focus}
                  canRead={settings.prefs.useMethods}
                  settings={nav.settings}
                  notify={notify}
                />
              ) : page === "settings" ? (
                <Suspense fallback={null}>
                  <SettingsPage
                    settings={settings}
                    catalog={catalog}
                    date={date}
                    setDate={setDate}
                    configure={configure}
                    onKeysChanged={() => void news.refreshStatus()}
                    notify={notify}
                  />
                </Suspense>
              ) : (
                <BoardView
                  board={board}
                  boardCount={doc.boards.length}
                  cards={cards}
                  editing={editing}
                  renaming={renaming}
                  busy={busy}
                  undoDisabled={undoDisabled}
                  boardScroller={boardScroller}
                  rename={rename}
                  update={update}
                  undo={undo}
                  cancel={cancel}
                  save={() => void commit(doc)}
                  start={start}
                  copy={copy}
                  remove={() => open("delete")}
                  focus={focus}
                  ask={(b) => {
                    refer(b.id)
                    focus()
                  }}
                  edit={edit}
                  expand={expand}
                />
              )}
              {chrome.compact && (
                <button className="assistant-launch" onClick={focus} title={t("nav.launchAssistantTitle")}>
                  <MessageCircle size={16} />
                  <span>{methods.reference?.title || target?.title || t("nav.assistant")}</span>
                  <kbd>⌘N</kbd>
                </button>
              )}
              {message && (
                <div className="toast" role="status">
                  {message}
                </div>
              )}
            </main>
            <AssistantPane chrome={chrome}>
              <Chat
                workspace={doc}
                savedWorkspace={snapshot.document}
                choose={choose}
                remove={() => open("delete")}
                board={board}
                config={settings}
                settings={nav.settings}
                viewingBoard={onBoard}
                journalFocus={page === "journal" ? journal.focus : undefined}
                quotedNews={news.quoted}
                reviewJournal={(value, done, editFirst) => {
                  const draft = proposalToEntry(value, journal.bundle, journal.quotes)
                  const isNew = draft.revision === 0
                  if (editFirst) {
                    navigate("journal")
                    journal.setEntryEditor({
                      value: draft,
                      isNew,
                      after: (saved) => {
                        done(saved)
                        journal.openDetail(saved)
                      },
                    })
                    return
                  }
                  void journal
                    .persistEntry(draft, false)
                    .then((saved) => {
                      if (!saved) return
                      done(saved)
                      notify(
                        t("modals.journalWritten", {
                          symbol: saved.symbol,
                          date: saved.sessionDate,
                        }),
                      )
                    })
                    .catch((e) => notify(String(e)))
                }}
                methodKind={page === "methods" ? methods.kind : undefined}
                startThread={startThread}
                newChat={nav.newChat}
                reference={methods.reference}
                review={(value, after) => {
                  if (methods.loading || methods.error) {
                    notify(t("modals.loadMethodsFirst"))
                    return
                  }
                  try {
                    methods.edit({ ...reviewDraft(methods.items, value), after })
                  } catch (e) {
                    notify(String(e))
                  }
                }}
                access={(input) => {
                  suggest(input)
                  open("market")
                }}
                draft={editing}
                target={
                  target
                    ? {
                        board: board.id,
                        program: board.program,
                        card: target,
                        autoArrange: board.autoArrange,
                      }
                    : undefined
                }
                clear={() => {
                  refer("")
                  methods.refer(undefined)
                  news.clearQuoted()
                }}
                pin={pin}
              />
            </AssistantPane>
          </div>
          <AppModals
            overlay={overlay}
            close={close}
            modal={modal}
            closeModal={() => expand(null)}
            editor={editor}
            closeEditor={() => edit(null)}
            board={board}
            boardCount={doc.boards.length}
            cardCount={cards.length}
            editing={editing}
            busy={busy}
            text={text}
            setText={type}
            create={create}
            discard={discard}
            removeBoard={removeBoard}
            updateBoard={update}
            nav={nav}
            methods={methods}
            entries={journal.bundle.entries}
            stories={news.batch ? news.filteredStories : news.status.saved}
            settings={settings}
            proposal={proposal}
            clearProposal={() => suggest(undefined)}
            configure={configure}
            notify={notify}
          />
        </div>
      </ThemeProvider>
    </DataContext.Provider>
  )
}
