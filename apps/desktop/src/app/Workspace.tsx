import { useEffect, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import type { WindowChrome } from "./WindowChrome"
import { Button, Input } from "@openuidev/react-ui"
import {
  BookOpen,
  Compass,
  Hash,
  LayoutDashboard,
  Newspaper,
  NotebookPen,
  Plus,
  Settings,
  SquarePen,
  UserRound,
  ListChecks,
  ChartNoAxesCombined,
} from "lucide-react"
import type { Board } from "../lib/workspace"
import { type JournalEntry } from "../features/journal"
import type { NewsStory } from "../features/news/types"
import { cardsOf } from "../features/boards/layout"
import { kindTitle, matchesMethod, type Kind, type Method, type MethodTab } from "../features/methods/methods"
import { Modal } from "../components/Modal"
import type { Page } from "../features/settings/preferences"

export type Navigation = {
  boards: Board[]
  current: string
  page: Page
  board: (id: string, card?: string) => void
  journal: (entry?: JournalEntry) => void
  journalDue: number
  news: () => void
  methods: (kind?: MethodTab | Kind, id?: string) => void
  settings: () => void
  newChat: () => void
  newBoard: () => void
  search: () => void
  editing: boolean
}
function boardGlyph(board: Board) {
  const first = cardsOf(board.program)[0]
  if (!first) return LayoutDashboard
  return first.strip ? Hash : ChartNoAxesCombined
}

export function WorkspaceNav({ nav, chrome }: { nav: Navigation; chrome: WindowChrome }) {
  const { t } = useTranslation()
  const boards = useRef<HTMLElement>(null)
  useEffect(() => {
    boards.current?.querySelector('[aria-current="page"]')?.scrollIntoView({ block: "nearest" })
  }, [nav.current, nav.page])
  return (
    <aside
      className="nav"
      id="workspace-nav"
      aria-label={t("nav.workspaceNav")}
      inert={chrome.floating}
      data-expanded={chrome.expanded}
      data-inactive={chrome.inactive}
      onPointerEnter={(e) => {
        if (e.pointerType === "mouse") chrome.hover(true)
      }}
      onPointerLeave={(e) => {
        if (e.pointerType === "mouse") chrome.hover(false)
      }}
      onFocus={(e) => {
        if (e.target.matches(":focus-visible")) chrome.sidebar(true)
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget) && !e.currentTarget.matches(":hover"))
          chrome.sidebar(false)
      }}
      onClickCapture={() => chrome.sidebar(false)}
    >
      <div className="brand" aria-hidden="true">
        <div className="traday-lockup">
          <span className="traday-wordmark">Traday</span>
        </div>
      </div>
      <Button
        variant="tertiary"
        size="small"
        className="nav-link nav-create"
        onClick={nav.newBoard}
        aria-label={t("nav.newBoard")}
        aria-keyshortcuts="Alt+Meta+N"
        title={t("nav.newBoardTitle")}
      >
        <span>
          {t("nav.myBoards")}
          {nav.editing && <small>{t("nav.editing")}</small>}
        </span>
        <Plus size={17} />
      </Button>
      <nav className="board-links" aria-label={t("nav.myBoards")} ref={boards}>
        {nav.boards.map((b) => {
          const Glyph = boardGlyph(b)
          return (
            <Button
              size="small"
              variant="tertiary"
              key={b.id}
              className="nav-link"
              aria-current={nav.page === "boards" && nav.current === b.id ? "page" : undefined}
              onClick={() => nav.board(b.id)}
              title={b.title}
              aria-label={b.title}
            >
              <Glyph size={16} />
              <span>{b.title}</span>
            </Button>
          )
        })}
      </nav>
      <nav className="workspace-links" aria-label={t("nav.workspace")}>
        <div className="nav-group" aria-hidden="true">
          <span>{t("nav.workspace")}</span>
        </div>
        <Button
          variant="tertiary"
          size="small"
          className="nav-link"
          aria-label={t("nav.journal")}
          title={t("nav.journalTitle")}
          aria-keyshortcuts="Meta+2"
          aria-current={nav.page === "journal" ? "page" : undefined}
          onClick={() => nav.journal()}
        >
          <NotebookPen size={18} />
          <span>{t("nav.journal")}</span>
          {nav.journalDue > 0 ? <i className="nav-badge">{nav.journalDue}</i> : <kbd>⌘2</kbd>}
        </Button>
        <Button
          variant="tertiary"
          size="small"
          className="nav-link"
          aria-label={t("nav.news")}
          title={t("nav.newsTitle")}
          aria-keyshortcuts="Meta+3"
          aria-current={nav.page === "news" ? "page" : undefined}
          onClick={nav.news}
        >
          <Newspaper size={18} />
          <span>{t("nav.news")}</span>
          <kbd>⌘3</kbd>
        </Button>
        <Button
          variant="tertiary"
          size="small"
          className="nav-link"
          aria-label={t("nav.methods")}
          title={t("nav.methodsTitle")}
          aria-keyshortcuts="Meta+4"
          aria-current={nav.page === "methods" ? "page" : undefined}
          onClick={() => nav.methods()}
        >
          <BookOpen size={18} />
          <span>{t("nav.methods")}</span>
          <kbd>⌘4</kbd>
        </Button>
      </nav>
      <div className="nav-foot">
        <Button
          size="small"
          variant="tertiary"
          className="nav-link"
          aria-label={t("nav.settings")}
          title={t("nav.settingsTitle")}
          aria-current={nav.page === "settings" ? "page" : undefined}
          onClick={nav.settings}
        >
          <Settings size={18} />
          <span>{t("nav.settings")}</span>
          <kbd>⌘,</kbd>
        </Button>
      </div>
    </aside>
  )
}

export function WorkspaceSearch({
  nav,
  items,
  entries,
  stories,
  close,
}: {
  nav: Navigation
  items: Method[]
  entries: JournalEntry[]
  stories: NewsStory[]
  close: () => void
}) {
  const { t } = useTranslation()
  const [term, search] = useState("")
  const [highlight, setHighlight] = useState(0)
  const list = useRef<HTMLDivElement>(null)
  const q = term.trim().toLowerCase()
  const pages = [
    {
      title: t("nav.journal"),
      subtitle: t("nav.pageJournalSub"),
      icon: NotebookPen,
      go: () => nav.journal(),
      keywords: "投资日记 日记 复盘 目标价 journal thesis target review",
    },
    {
      title: t("nav.news"),
      subtitle: t("nav.pageNewsSub"),
      icon: Newspaper,
      go: nav.news,
      keywords: "资讯流 新闻 资讯 快讯 news feed rss finnhub",
    },
    {
      title: t("nav.methods"),
      subtitle: t("nav.pageMethodsSub"),
      icon: BookOpen,
      go: () => nav.methods(),
      keywords: "研究方法 研究策略 策略 规则 画像 methods strategy rules profile",
    },
    {
      title: t("nav.settings"),
      subtitle: t("nav.pageSettingsSub"),
      icon: Settings,
      go: nav.settings,
      keywords: "基础设置 设置 语言 翻译 模型 settings language translate ai model",
    },
    {
      title: t("nav.newChat"),
      subtitle: t("nav.pageNewChatSub"),
      icon: SquarePen,
      go: nav.newChat,
      keywords: "新对话 助手 new chat assistant",
    },
  ]
  const results = [
    ...pages.filter((p) => (p.title + " " + (p.keywords ?? p.subtitle)).toLowerCase().includes(q)),
    ...(q
      ? (["strategy", "rule", "profile"] as const)
          .filter((k) => {
            const label = k === "strategy" ? t("methods.tab.strategy") : t(`methods.kind.${k}`)
            const fallback = k === "strategy" ? "研究策略 strategy" : kindTitle[k]
            return label.toLowerCase().includes(q) || fallback.toLowerCase().includes(q)
          })
          .map((k) => ({
            title: k === "strategy" ? t("methods.tab.strategy") : t(`methods.kind.${k}`),
            subtitle: t("nav.methods"),
            icon: k === "strategy" ? Compass : k === "profile" ? UserRound : ListChecks,
            go: () => nav.methods(k),
          }))
      : []),
    ...nav.boards.flatMap((b) => {
      const cards = cardsOf(b.program)
      const top = (b.title + " " + (b.description ?? "")).toLowerCase().includes(q)
        ? [
            {
              title: b.title,
              subtitle: t("nav.componentsCount", { count: cards.length }),
              icon: boardGlyph(b),
              go: () => nav.board(b.id),
            },
          ]
        : []
      return top.concat(
        q
          ? cards
              .filter((c) => c.title.toLowerCase().includes(q))
              .map((c) => ({
                title: c.title,
                subtitle: b.title,
                icon: ChartNoAxesCombined,
                go: () => nav.board(b.id, c.id),
              }))
          : [],
      )
    }),
    ...(q
      ? entries
          .filter((e) =>
            `${e.symbol} ${e.companyName} ${e.sessionDate} ${t(`journal.stance.${e.stance}`)} ${e.summary}`
              .toLowerCase()
              .includes(q),
          )
          .slice(0, 12)
          .map((e) => ({
            title: `${e.symbol} · ${e.sessionDate} (${t(`journal.stance.${e.stance}`)})`,
            subtitle: e.summary,
            icon: NotebookPen,
            go: () => nav.journal(e),
          }))
      : []),
    ...(q
      ? stories
          .filter((s) => `${s.title} ${s.publisher} ${s.symbols.join(" ")}`.toLowerCase().includes(q))
          .slice(0, 8)
          .map((s) => ({
            title: s.title,
            subtitle: t("nav.newsSearchSub", { source: s.symbols.join(" / ") || s.publisher }),
            icon: Newspaper,
            go: nav.news,
          }))
      : []),
    ...items
      .filter((m) => matchesMethod(m, q))
      .map((m) => ({
        title: m.title,
        subtitle: t(`methods.kind.${m.kind}`),
        icon: m.kind === "profile" ? UserRound : m.kind === "rule" ? ListChecks : BookOpen,
        go: () => nav.methods(m.kind, m.id),
      })),
  ]
  const active = Math.min(highlight, results.length - 1)
  return (
    <Modal title={t("nav.searchModalTitle")} close={close}>
      <Input
        autoFocus
        aria-label={t("nav.searchModalTitle")}
        maxLength={100}
        placeholder={t("nav.searchPlaceholder")}
        value={term}
        role="combobox"
        aria-expanded="true"
        aria-controls="workspace-results"
        aria-autocomplete="list"
        aria-activedescendant={active >= 0 ? "workspace-result-" + active : undefined}
        onChange={(e) => {
          search(e.target.value)
          setHighlight(0)
          list.current?.scrollTo(0, 0)
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || !results.length) return
          if (e.key === "Enter") {
            e.preventDefault()
            results[active].go()
          } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault()
            const next = (active + (e.key === "ArrowDown" ? 1 : -1) + results.length) % results.length
            setHighlight(next)
            list.current?.children[next]?.scrollIntoView({ block: "nearest" })
          }
        }}
      />
      <div
        className="search-results"
        ref={list}
        id="workspace-results"
        role="listbox"
        aria-label={t("nav.searchResults")}
      >
        {results.map(({ icon: Icon, title, subtitle, go }, i) => (
          <Button
            size="small"
            variant="tertiary"
            className="search-item"
            key={i}
            id={"workspace-result-" + i}
            role="option"
            aria-selected={i === active}
            tabIndex={-1}
            onMouseMove={() => setHighlight(i)}
            onClick={go}
          >
            <Icon size={16} />
            <span>{title}</span>
            <small>{subtitle}</small>
          </Button>
        ))}
        {!results.length && <p>{t("nav.noMatches")}</p>}
      </div>
    </Modal>
  )
}
