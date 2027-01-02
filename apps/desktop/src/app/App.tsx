import { useUpdateCheck } from "./useUpdateCheck"
import { workspaceNavigation, useWorkspacePage } from "./navigation"
import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react"
import { useTranslation } from "react-i18next"
import { MessageCircle } from "lucide-react"
import { Button, ThemeProvider, useSystemThemeMode } from "@openuidev/react-ui"
import { tradayDarkTheme, tradayLightTheme } from "../styles/theme"
import { savePortfolioPlan, type TableInput } from "../lib/ipc"
import { getResolvedLocale } from "../lib/i18n"
import type { Setup } from "./workspaceSession"
import { useBoardSession } from "./useBoardSession"
import { AppModals, type Overlay } from "./AppModals"
import { uid, type Filters } from "../features/boards/board"
import type { Program } from "../lib/workspace"
import { BoardView } from "../features/boards/BoardView"
import { Chat } from "../features/assistant/Chat"
import {
  applyAssistantPrefill,
  findVisibleAssistantInput,
  hasAnyAssistantDraft,
  type PrefillMode,
} from "../features/assistant/composerInput"
import { Modal } from "../components/Modal"
import { buildBrokerSyncPrompt } from "../features/assistant/portfolioSync"
import { runtimeCopy } from "../features/settings/runtime"
import type { BrokerSyncRequest } from "../features/settings/brokerages"
import { cardsOf, type CardInfo } from "../features/boards/layout"
import { JournalPage } from "../features/journal/JournalPage"
import {
  buildNewsJournalPrefill,
  dayProposalToDay,
  groupJournalTickers,
  proposalToEntry,
} from "../features/journal"
import { useJournal } from "../features/journal/useJournal"
import { useMethods, reviewDraft } from "../features/methods/methods"
import { MethodsPage } from "../features/methods/MethodsPage"
import { NewsPage } from "../features/news/NewsPage"
import type { NewsStory } from "../features/news/types"
import { useNews } from "../features/news/useNews"
import { usePreferences, type Page } from "../features/settings/preferences"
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
  const journalGroups = useMemo(() => groupJournalTickers(journal.bundle), [journal.bundle])
  const resolvedLocale = i18n.language ? getResolvedLocale() : "zh-CN"
  const news = useNews(catalog.epoch, journalGroups, {
    active: page === "news",
    mode: settings.prefs.newsTranslate,
    locale: resolvedLocale,
    provider: settings.provider,
    httpId: settings.providers.http?.id,
  })
  const startThread = useRef<() => void>(null)
  const [queuedPrompt, setQueuedPrompt] = useState<{ id: string; text: string } | null>(null)
  const consumeQueuedPrompt = useCallback((id: string) => {
    setQueuedPrompt((prev) => (prev?.id === id ? null : prev))
  }, [])
  const pendingPrefill = useRef<{ text: string; mode: PrefillMode } | null>(null)
  const onBoard = page === "boards"
  const chrome = useWindowChrome()
  const [overlay, open] = useState<Overlay>(null)
  const [modal, expand] = useState<{ title: string; program: Program } | null>(null)
  const [editor, edit] = useState<CardInfo | null>(null)
  const [targetId, refer] = useState("")
  const [renaming, rename] = useState(false)
  const [text, type] = useState("")
  const [proposal, suggest] = useState<TableInput>()
  const [date, setDate] = useState("")
  const updated = useUpdateCheck()
  const [message, notify] = useState("")
  const mode = useSystemThemeMode()
  const boardScroller = useRef<HTMLDivElement>(null)
  function navigate(next: Page) {
    chrome.dismiss()
    if (next !== "methods") methods.refer(undefined)
    if (next !== "boards") refer("")
    rename(false)
    open(null)
    setPage(next)
  }
  const session = useBoardSession(setup.snapshot, {
    notify,
    onEndEditing: () => rename(false),
    onOpenDiscard: () => open("discard"),
    onCloseOverlay: () => open(null),
    onClearTarget: () => refer(""),
    onSelectTarget: refer,
    onChooseBoard: choose,
    boardScroller,
  })
  const {
    snapshot,
    drafts,
    editing,
    doc,
    board,
    busy,
    canBoardUndo,
    select,
    start,
    discard,
    cancel,
    commit,
    update,
    undo,
    copy,
    removeBoard,
    pin,
  } = session
  function choose(id: string) {
    navigate("boards")
    select(id)
    refer("")
  }
  const cards = cardsOf(board.program)
  const filters = useMemo(() => ({ current: {} as Filters }), [board.id, board.program, date, catalog])
  const target = onBoard ? cards.find((b) => b.id === targetId) : undefined
  const connection = settings.provider === "http" ? settings.providers.http?.id : settings.provider
  useEffect(() => {
    refer("")
    methods.refer(undefined)
  }, [connection, settings.prefs.useMethods])
  useEffect(() => {
    if (message) {
      const t = setTimeout(() => notify(""), 4600)
      return () => clearTimeout(t)
    }
  }, [message])
  const [focusRequest, requestFocus] = useReducer((n: number) => n + 1, 0)
  const [draftConflictPrompt, setDraftConflictPrompt] = useState<string | null>(null)
  function focus() {
    pendingPrefill.current = null
    setDraftConflictPrompt(null)
    chrome.assistant(true)
    requestFocus()
  }
  // Wait for React to remove inert and OpenUI to mount the visible composer.
  // OpenUI can mount both hidden welcome (width 0) and active thread composers.
  useLayoutEffect(() => {
    if (!focusRequest) return
    const apply = () => {
      const input = findVisibleAssistantInput()
      if (!input) return false
      const draft = pendingPrefill.current
      if (draft) {
        const applied = applyAssistantPrefill(input, draft.text, draft.mode)
        pendingPrefill.current = null
        if (!applied) {
          // Existing draft was detected after expanding the assistant; keep the draft intact and
          // prompt the user to append or replace so the research prompt is never silently dropped.
          setDraftConflictPrompt(draft.text)
        }
      } else {
        input.focus({ preventScroll: true })
      }
      return true
    }
    if (apply()) return
    const root =
      document.querySelector(".assistant-slot") ?? document.querySelector(".agent") ?? document.body
    if (!root) return
    let done = false
    let raf = 0
    const finish = () => {
      if (done) return
      done = true
      observer.disconnect()
      resizeObserver?.disconnect()
      window.clearTimeout(timer)
      if (raf) window.cancelAnimationFrame(raf)
    }
    const tryLater = () => {
      if (done) return
      if (apply()) finish()
    }
    const observer = new MutationObserver(tryLater)
    observer.observe(root, { childList: true, subtree: true, attributes: true })
    const resizeObserver = typeof ResizeObserver !== "undefined" ? new ResizeObserver(tryLater) : null
    resizeObserver?.observe(root)
    raf = window.requestAnimationFrame(tryLater)
    const timer = window.setTimeout(finish, 2500)
    return finish
  }, [focusRequest])
  function create() {
    session.create(text)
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
  function handleSyncBrokerage(req: BrokerSyncRequest) {
    const cliTitle = runtimeCopy(req.cliId).title
    if (settings.provider !== req.cliId) {
      settings.patch({ provider: req.cliId })
      notify(t("broker.syncSwitchedToast", { cli: cliTitle, broker: req.brokerName }))
    } else {
      notify(t("broker.syncStartedToast", { broker: req.brokerName }))
    }
    chrome.assistant(true)
    setQueuedPrompt({ id: uid(), text: buildBrokerSyncPrompt(req) })
  }
  function openQuickJournal() {
    navigate("journal")
    focus()
  }
  function addStoryToJournal(story: NewsStory) {
    news.quoteStory(story)
    pendingPrefill.current = {
      text: buildNewsJournalPrefill(story, {
        withSymbols: (symbols) => t("news.journalPrefillWithSymbols", { symbols }),
        noSymbols: () => t("news.journalPrefillNoSymbols"),
      }),
      mode: "if_empty",
    }
    chrome.assistant(true)
    requestFocus()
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
                  hasAssistantDraft={() => hasAnyAssistantDraft()}
                  prefillAssistant={(prompt, mode = "if_empty") => {
                    pendingPrefill.current = { text: prompt, mode }
                    chrome.assistant(true)
                    requestFocus()
                  }}
                  openMethods={(id) => nav.methods("rule", id)}
                  notify={notify}
                />
              ) : page === "news" ? (
                <NewsPage
                  news={news}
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
                  journalEntries={journal.bundle.entries}
                  onOpenEntry={(entry) => nav.journal(entry)}
                  onOpenDay={(sessionDate) => {
                    navigate("journal")
                    journal.openDay(sessionDate)
                  }}
                  onOpenPlans={() => {
                    navigate("journal")
                    journal.openPlans()
                  }}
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
                    onSyncBrokerage={handleSyncBrokerage}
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
                  const attachLinks = async (saved: { id: string; revision: number }) => {
                    for (const link of value.methodLinks ?? []) {
                      try {
                        await journal.linkEntity({
                          fromKind: "journal_entry",
                          fromId: saved.id,
                          fromRev: saved.revision,
                          toKind: "method",
                          toId: link.methodId,
                          toRev: link.methodRevision,
                          relation: link.relation,
                          note: link.note ?? "",
                        })
                      } catch {
                        // Keep saved journal entry intact even if a referenced method changed.
                      }
                    }
                  }
                  if (editFirst) {
                    navigate("journal")
                    journal.setEntryEditor({
                      value: draft,
                      isNew,
                      after: (saved) => {
                        void attachLinks(saved)
                        done(saved)
                        journal.openDetail(saved)
                      },
                    })
                    return
                  }
                  void journal
                    .persistEntry(draft, false)
                    .then(async (saved) => {
                      if (!saved) return
                      await attachLinks(saved)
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
                reviewJournalDay={(value, done, editFirst) => {
                  const draft = dayProposalToDay(value, journal.bundle)
                  if (editFirst) {
                    navigate("journal")
                    journal.setDayEditor({
                      value: draft,
                      after: (saved) => {
                        done(saved)
                        journal.openDay(saved.sessionDate)
                      },
                    })
                    return
                  }
                  void journal
                    .persistDay(draft)
                    .then((saved) => {
                      done(saved)
                      notify(t("journal.modal.daySaved", { date: saved.sessionDate }))
                    })
                    .catch((e) => notify(String(e)))
                }}
                confirmPortfolioPlan={async (value, done) => {
                  const { key: _key, ...proposal } = value
                  const saved = await savePortfolioPlan(proposal)
                  void journal.refreshPlansCount()
                  done(saved)
                  notify(t("modals.portfolioPlanSaved", { title: saved.title, rev: saved.revision }))
                }}
                methodKind={page === "methods" ? methods.tab : undefined}
                startThread={startThread}
                queuedPrompt={queuedPrompt}
                consumeQueuedPrompt={consumeQueuedPrompt}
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
          {draftConflictPrompt && (
            <Modal title={t("journal.run.title")} close={() => setDraftConflictPrompt(null)}>
              <div className="jr-modal">
                <p className="secondary">{t("journal.run.draftConflictDesc")}</p>
                <div className="actions">
                  <Button size="small" variant="tertiary" onClick={() => setDraftConflictPrompt(null)}>
                    {t("common.cancel")}
                  </Button>
                  <Button
                    size="small"
                    variant="secondary"
                    onClick={() => {
                      const prompt = draftConflictPrompt
                      setDraftConflictPrompt(null)
                      pendingPrefill.current = { text: prompt, mode: "append" }
                      chrome.assistant(true)
                      requestFocus()
                    }}
                  >
                    {t("journal.run.appendDraft")}
                  </Button>
                  <Button
                    size="small"
                    onClick={() => {
                      const prompt = draftConflictPrompt
                      setDraftConflictPrompt(null)
                      pendingPrefill.current = { text: prompt, mode: "replace" }
                      chrome.assistant(true)
                      requestFocus()
                    }}
                  >
                    {t("journal.run.replaceDraft")}
                  </Button>
                </div>
              </div>
            </Modal>
          )}
        </div>
      </ThemeProvider>
    </DataContext.Provider>
  )
}
