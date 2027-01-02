import { remoteHistory } from "../../lib/ipc/assistant"
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react"
import { useTranslation } from "react-i18next"
import { createPortal } from "react-dom"
import { AgentInterface, Button, IconButton, ToolLabelsProvider, useLayoutContext } from "@openuidev/react-ui"
import {
  ArrowUpRight,
  BookOpen,
  ChartSpline,
  Clock,
  Columns3,
  LayoutDashboard,
  Newspaper,
  NotebookPen,
  Pin,
  ShieldAlert,
  SquarePen,
  X,
} from "lucide-react"
import brandMark from "../../../../../assets/brand/brand-mark-small.svg"
import { ChatContext, artifactRenderers, assistantComponents, type ChatProps } from "./ArtifactCards"
import { ComposerTools, type StagedImage } from "./ComposerTools"
import { LiveStreamPortal, ThreadUsageBadge, TradayToolCallTimeline } from "./LiveStreamView"
import { createChatLLM, type Run } from "./llm"
import { SaveMessages, createRetryAttachmentStore, sessionChatStorage } from "./ChatStorage"
import { DataContext } from "../boards/Surface"

const markStyle = { "--assistant-mark": `url("${brandMark}")` } as CSSProperties
const assistantMark = <span className="assistant-mark" aria-hidden="true" />

function ModelLabel({ name }: { name: string }) {
  const { layout } = useLayoutContext()
  const anchor = useRef<HTMLSpanElement>(null)
  const [title, setTitle] = useState<HTMLElement | null>(null)
  // Replacing MobileHeader also replaces OpenUI's workspace toggle and artifact navigation.
  useLayoutEffect(() => {
    const panel = anchor.current?.closest(".openui-agent-thread-chat-panel")
    setTitle(
      layout === "mobile"
        ? (panel?.querySelector<HTMLElement>(".openui-agent-mobile-header-logo-container") ?? null)
        : null,
    )
  }, [layout])
  const label = (
    <span className="assistant-model" title={name}>
      {name}
    </span>
  )
  return (
    <>
      <span hidden ref={anchor} />
      {title ? createPortal(label, title) : label}
    </>
  )
}

function NewChatAction({ onClick }: { onClick: () => void }) {
  const { t } = useTranslation()
  const { layout } = useLayoutContext()
  const anchor = useRef<HTMLSpanElement>(null)
  const [actions, setActions] = useState<HTMLElement | null>(null)
  useLayoutEffect(() => {
    const panel = anchor.current?.closest(".openui-agent-thread-chat-panel")
    setActions(
      layout === "mobile"
        ? (panel?.querySelector<HTMLElement>(".openui-agent-mobile-header-actions") ?? null)
        : null,
    )
  }, [layout])
  const button = (
    <IconButton
      size="small"
      variant="tertiary"
      className="assistant-new-chat"
      icon={<SquarePen size={16} />}
      aria-label={t("nav.newChat")}
      aria-keyshortcuts="Shift+Meta+N"
      title={t("nav.newChatTitle")}
      onClick={onClick}
    />
  )
  return (
    <>
      <span hidden ref={anchor} />
      {actions ? createPortal(button, actions) : button}
    </>
  )
}

export function Chat(props: ChatProps) {
  const { t, i18n } = useTranslation()
  const data = useContext(DataContext)
  const { models, provider, prefs } = props.config
  const model = models.find((m) => m.id === provider)
  const httpId = provider === "http" ? props.config.providers.http?.id : undefined
  const scope = [provider, httpId, data.catalog.epoch, data.date, prefs.useMethods].join("-")
  const resolved = useMemo(() => new Map<string, string>(), [scope])
  const retryAttachments = useMemo(() => createRetryAttachmentStore(), [scope])
  const [attachments, setAttachments] = useState<StagedImage[]>([])
  const attachmentsRef = useRef<StagedImage[]>(attachments)
  attachmentsRef.current = attachments
  useEffect(() => {
    setAttachments([])
  }, [scope])
  const handleAddAttachments = useCallback((items: StagedImage[]) => {
    setAttachments((prev) => [...prev, ...items])
  }, [])
  const handleRemoveAttachment = useCallback((id: string) => {
    setAttachments((prev) => prev.filter((item) => item.id !== id))
  }, [])
  const consumeAttachments = useCallback(
    (threadKey: string, prompt: string) =>
      retryAttachments.consumeForSend(threadKey, prompt, () => {
        const currentImages = attachmentsRef.current
        if (currentImages.length === 0) return []
        attachmentsRef.current = []
        setAttachments([])
        return currentImages.map(({ mimeType, data: payload, name }) => ({
          mimeType,
          data: payload,
          name,
        }))
      }),
    [retryAttachments],
  )
  const onTurnFinished = useCallback(
    (threadKey: string) => {
      retryAttachments.clearThread(threadKey)
    },
    [retryAttachments],
  )
  const prepareRetryAttachments = useCallback(
    (threadKey: string, prompt: string) => {
      retryAttachments.armRetry(threadKey, prompt)
    },
    [retryAttachments],
  )
  const store = useMemo(
    () =>
      sessionChatStorage(
        provider === "codex" || provider === "claude" || provider === "antigravity"
          ? remoteHistory(provider, {
              epoch: data.catalog.epoch,
              date: data.date,
              useMethods: prefs.useMethods,
            })
          : undefined,
      ),
    [scope],
  )
  const available = (name: string) => data.catalog.tools.some((t) => t.name === name)
  const starters = props.quotedNews?.length
    ? [
        {
          displayText: t("chat.starter.newsAnalyze"),
          prompt: t("chat.starter.newsAnalyzePrompt"),
          icon: <Newspaper size={16} />,
        },
        {
          displayText: t("chat.starter.newsDraft"),
          prompt: t("chat.starter.newsDraftPrompt"),
          icon: <NotebookPen size={16} />,
        },
      ]
    : props.reference
      ? [
          {
            displayText: t("chat.starter.methodReview"),
            prompt: t("chat.starter.methodReviewPrompt"),
            icon: <BookOpen size={16} />,
          },
        ]
      : props.journalFocus
        ? props.journalFocus.view === "detail" && props.journalFocus.symbol
          ? [
              {
                displayText: t("chat.starter.journalBearCase", { symbol: props.journalFocus.symbol }),
                prompt: t("chat.starter.journalBearCasePrompt", { symbol: props.journalFocus.symbol }),
                icon: <ShieldAlert size={16} />,
              },
              {
                displayText: t("chat.starter.journalHistory", { symbol: props.journalFocus.symbol }),
                prompt: t("chat.starter.journalHistoryPrompt", { symbol: props.journalFocus.symbol }),
                icon: <NotebookPen size={16} />,
              },
              {
                displayText: t("chat.starter.journalTargets"),
                prompt: t("chat.starter.journalTargetsPrompt", { symbol: props.journalFocus.symbol }),
                icon: <ChartSpline />,
              },
            ]
          : props.journalFocus.view === "day" && props.journalFocus.sessionDate
            ? [
                {
                  displayText: t("chat.starter.dayReview", { date: props.journalFocus.sessionDate }),
                  prompt: t("chat.starter.dayReviewPrompt", { date: props.journalFocus.sessionDate }),
                  icon: <Clock size={16} />,
                },
                {
                  displayText: t("chat.starter.dayMacro"),
                  prompt: t("chat.starter.dayMacroPrompt", { date: props.journalFocus.sessionDate }),
                  icon: <NotebookPen size={16} />,
                },
              ]
            : [
                {
                  displayText: t("chat.starter.journalQuick"),
                  prompt: t("chat.starter.journalQuickPrompt"),
                  icon: <NotebookPen size={16} />,
                },
                {
                  displayText: t("chat.starter.journalDue"),
                  prompt: t("chat.starter.journalDuePrompt"),
                  icon: <Clock size={16} />,
                },
              ]
        : props.methodKind && prefs.suggest
          ? [
              {
                displayText: t(`chat.starter.method.${props.methodKind}`),
                prompt:
                  props.methodKind === "strategy"
                    ? t("chat.starter.strategyPrompt")
                    : t("chat.starter.methodPrompt", { kind: t(`methods.kind.${props.methodKind}`) }),
                icon: <BookOpen size={16} />,
              },
            ]
          : props.target
            ? [
                {
                  displayText: t("chat.starter.cardAnalyze"),
                  prompt: t("chat.starter.cardAnalyzePrompt"),
                  icon: <ChartSpline />,
                },
              ]
            : [
                ...(available("price_history")
                  ? [
                      {
                        displayText: t("chat.starter.nflxPrice"),
                        prompt: t("chat.starter.nflxPricePrompt"),
                        icon: <ChartSpline />,
                      },
                    ]
                  : []),
                ...(available("reports")
                  ? [
                      {
                        displayText: t("chat.starter.marginCompare"),
                        prompt: t("chat.starter.marginComparePrompt"),
                        icon: <Columns3 />,
                      },
                    ]
                  : []),
                ...(available("market")
                  ? [
                      {
                        displayText: t("chat.starter.nflxSpyBoard"),
                        prompt: t("chat.starter.nflxSpyBoardPrompt"),
                        icon: <LayoutDashboard size={16} />,
                      },
                    ]
                  : []),
                ...data.catalog.connections
                  .filter((c) => c.type === "https_json" || c.type === "mcp")
                  .map((c) => ({
                    displayText: t("chat.starter.exploreSource", { name: c.name }),
                    prompt:
                      c.type === "mcp"
                        ? t("chat.starter.exploreMcpPrompt", { name: c.name, id: c.id })
                        : t("chat.starter.exploreTablePrompt", { name: c.name, id: c.id }),
                    icon: <Columns3 />,
                  })),
              ]
  const labels = useMemo(() => {
    const toolKeys = [
      "web_search",
      "read_research_methods",
      "propose_method",
      "render_method",
      "read_journal",
      "journal_entries",
      "entity_links",
      "propose_journal_entry",
      "render_journal_entry",
      "propose_journal_day",
      "render_journal_day",
      "read_news",
      "sqlite_tables",
      "sqlite_query",
      "price_history",
      "stock_indicators",
      "market",
      "reports",
      "sec_filings_list",
      "sec_company_facts",
      "sec_insider_trades",
      "company_financials",
      "save_company_financials",
      "render_financials_receipt",
      "portfolio_holdings",
      "portfolio_snapshots",
      "portfolio_risk",
      "portfolio_rebalance_check",
      "portfolio_plan_diff",
      "propose_portfolio_plan",
      "render_portfolio_plan",
      "sync_portfolio",
      "render_portfolio_receipt",
      "macro_series",
      "macro_snapshot",
      "treasury_data",
      "macro_sentiment",
      "macro_inflation_labor",
      "finnhub_metrics",
      "earnings_calendar",
      "analyst_ratings",
      "request_connection",
      "openui_create_script",
      "traday_present",
      "submit_table_schema",
      "list_connections",
      "list_dashboards",
      "read_dashboard",
      "edit_dashboard",
      "create_dashboard",
      "delete_dashboard",
      "render_component",
      "client_approval",
      "shell_command",
      "file_change",
      "external_mcp",
    ] as const
    const titles: Record<string, string> = {}
    for (const key of toolKeys) titles[key] = t(`chat.tool.${key}`)
    for (const tool of data.catalog.tools)
      titles[tool.name] ??= data.catalog.connections.find((c) => c.id === tool.connection)?.name ?? tool.name
    return Object.fromEntries(
      Object.entries(titles).map(([key, title]) => [
        key,
        {
          running: t("chat.toolRunning", { title }),
          done: title,
          failed: t("chat.toolFailed", { title }),
        },
      ]),
    )
  }, [data.catalog, t, i18n.language])
  const run: Run = {
    provider,
    httpId,
    reference: props.reference,
    suggest: prefs.suggest,
    enabled: prefs.useMethods,
    trustClientPermissions: prefs.trustClientPermissions,
    resolved,
    viewingBoard: props.viewingBoard,
    journalFocus: props.journalFocus,
    quotedNews: props.quotedNews,
    consumeAttachments,
    onTurnFinished,
    workspace: props.workspace,
    savedWorkspace: props.savedWorkspace,
    draft: props.draft,
    board: props.board.id,
    target: props.target,
    data,
  }
  // A slow createThread must never redirect a pending question to a newly selected provider.
  const current = useMemo(() => ({ current: run }), [scope])
  current.current = run
  const adapter = useMemo(() => createChatLLM(() => current.current), [current])
  const chatComponents = useMemo(
    () => ({ ...assistantComponents, ToolCallTimeline: TradayToolCallTimeline }),
    [],
  )
  return (
    <ChatContext.Provider value={{ ...props, resolved, selections: store.selections }}>
      {(props.reference || props.target || Boolean(props.quotedNews?.length)) && (
        <div className="reference">
          <Pin size={16} />
          <span>
            {t("chat.quotePrefix")}
            {props.quotedNews?.length
              ? props.quotedNews.length === 1
                ? t("chat.quoteNewsSingle", { title: props.quotedNews[0].title })
                : t("chat.quoteNewsMulti", {
                    count: props.quotedNews.length,
                    title: props.quotedNews[0].title,
                  })
              : (props.reference?.title ?? props.target?.card?.title)}
          </span>
          <IconButton
            icon={<X />}
            size="extra-small"
            variant="tertiary"
            aria-label={t("chat.removeQuote")}
            onClick={props.clear}
          />
        </div>
      )}
      <div className="agent" style={markStyle}>
        {!provider ? (
          <div className="starters">
            {assistantMark}
            <h3>{t("chat.connectTitle")}</h3>
            <p>{models.length ? t("chat.connectUnavailable") : t("chat.connectEmpty")}</p>
            <Button onClick={props.settings} iconRight={<ArrowUpRight size={16} />}>
              {t("chat.openSettings")}
            </Button>
          </div>
        ) : (
          <ToolLabelsProvider labels={labels}>
            <AgentInterface
              key={scope}
              storage={store.storage}
              llm={adapter}
              components={chatComponents}
              disableThemeProvider
              artifactRenderers={artifactRenderers}
              artifactAutoOpen={false}
              labels={{
                defaultCategory: t("chat.defaultCategory"),
                workspaceToggle: t("chat.workspaceToggle"),
                tabs: {
                  all: t("chat.tabAll"),
                  artifacts: t("chat.tabArtifacts"),
                  apps: t("chat.tabApps"),
                },
              }}
              agentName={t("chat.agentName")}
              starters={starters}
            >
              <AgentInterface.ThreadHeader
                showChatTitle={false}
                start={
                  <span className="assistant-header-start">
                    {model && <ModelLabel name={model.name} />}
                    <ThreadUsageBadge />
                  </span>
                }
                end={<NewChatAction onClick={props.newChat} />}
              />
              <AgentInterface.Welcome
                title={t("chat.welcomeTitle")}
                image={assistantMark}
                description={starters.length ? undefined : t("chat.welcomeNoSources")}
                starterVariant="card"
                glowAnimation
              />
              <LiveStreamPortal />
              <ComposerTools
                provider={provider}
                attachments={attachments}
                onAddAttachments={handleAddAttachments}
                onRemoveAttachment={handleRemoveAttachment}
              />
              <SaveMessages
                save={store.save}
                refresh={store.refresh}
                clear={props.clear}
                startThread={props.startThread}
                queuedPrompt={props.queuedPrompt}
                consumeQueuedPrompt={props.consumeQueuedPrompt}
                prepareRetryAttachments={prepareRetryAttachments}
                clearRetryAttachments={onTurnFinished}
              />
              <AgentInterface.Composer
                placeholder={
                  props.journalFocus
                    ? t("chat.composerJournal")
                    : props.methodKind && prefs.suggest
                      ? t("chat.composerMethod", {
                          kind:
                            props.methodKind === "strategy"
                              ? t("methods.tab.strategy")
                              : t(`methods.kind.${props.methodKind}`),
                        })
                      : t("chat.composerDefault")
                }
              />
            </AgentInterface>
          </ToolLabelsProvider>
        )}
      </div>
    </ChatContext.Provider>
  )
}
