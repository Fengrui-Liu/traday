import { createContext, useContext, useState } from "react"
import { useTranslation } from "react-i18next"
import {
  Button,
  Card,
  CardHeader,
  IconButton,
  MarkDownRenderer,
  defineArtifactRenderer,
} from "@openuidev/react-ui"
import remarkGfm from "remark-gfm"
import { Database, Expand, LayoutDashboard, NotebookPen, Pin, Sparkles, Trash2 } from "lucide-react"
import { openExternalUrl, undoFinancialsBatch, type TableInput } from "../../lib/ipc"
import { checked, targetChanged, uid, withFilters, type Proposal, type Target } from "../boards/board"
import type { Board, Workspace } from "../../lib/workspace"
import type { sessionChatStorage } from "./ChatStorage"
import type { Preview } from "../boards/dashboardPlan"
import { tr } from "../../lib/i18n"
import {
  formatPrice,
  formatSignedPct,
  formatTargetPrice,
  upsidePct,
  type JournalEntry,
  type JournalFocus,
  type JournalReview,
} from "../journal"
import { cardsOf, prefixFor } from "../boards/layout"
import { type Kind, type Method, type Review } from "../methods/methods"
import type { NewsStory } from "../news/types"
import type { PreferencesState } from "../settings/preferences"
import { sameProgram } from "../../openui/scripts"
import { Surface } from "../boards/Surface"
import type { Resolutions } from "./llm"

export type ChatProps = {
  board: Board
  workspace: Workspace
  savedWorkspace: Workspace
  remove: (id: string) => void
  choose: (id: string) => void
  config: PreferencesState
  startThread: React.Ref<() => void>
  newChat: () => void
  reference?: Method
  review: (value: Review, done: (m: Method) => void) => void
  journalFocus?: JournalFocus
  quotedNews?: NewsStory[]
  reviewJournal: (value: JournalReview, done: (e: JournalEntry) => void, editFirst?: boolean) => void
  viewingBoard: boolean
  methodKind?: Kind
  target?: Target
  draft: boolean
  clear: () => void
  pin: (p: Proposal) => void
  settings: () => void
  access: (input: TableInput) => void
}

export const ChatContext = createContext<
  ChatProps & { resolved: Resolutions } & Pick<ReturnType<typeof sessionChatStorage>, "selections">
>(null!)

function JournalProposalResult({ value }: { value: JournalReview }) {
  const { t } = useTranslation()
  const { reviewJournal, resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(value.key + "-journal"))
  function finish(s: string) {
    resolved.set(value.key + "-journal", s)
    setStatus(s)
  }
  const refPrice = value.anchorPrice ?? null
  const hasTargets =
    (value.targetBear !== undefined && value.targetBear !== null) ||
    (value.targetBase !== undefined && value.targetBase !== null) ||
    (value.targetBull !== undefined && value.targetBull !== null)
  const stanceText = t(`journal.stance.${value.stance}`)
  return (
    <Card width="full" className="journal-suggestion">
      <CardHeader
        title={`${value.symbol}${value.companyName ? " · " + value.companyName : ""}`}
        subtitle={`${value.sessionDate} · ${stanceText} · ${status ?? t("common.pending")}`}
      />
      <div className="js-meta">
        <span>{t("artifact.stanceLabel", { stance: stanceText })}</span>
        {refPrice !== null && <b>{t("artifact.anchorLabel", { price: formatPrice(refPrice) })}</b>}
      </div>
      {hasTargets && (
        <div className="js-targets">
          <div className="js-tier">
            <span>{t("journal.tier.bear")}</span>
            <b>{formatTargetPrice(value.targetBear)}</b>
            <span>{formatSignedPct(upsidePct(value.targetBear, refPrice))}</span>
          </div>
          <div className="js-tier is-base">
            <span>{t("journal.tier.base")}</span>
            <b>{formatTargetPrice(value.targetBase)}</b>
            <span>{formatSignedPct(upsidePct(value.targetBase, refPrice))}</span>
          </div>
          <div className="js-tier">
            <span>{t("journal.tier.bull")}</span>
            <b>{formatTargetPrice(value.targetBull)}</b>
            <span>{formatSignedPct(upsidePct(value.targetBull, refPrice))}</span>
          </div>
        </div>
      )}
      <p className="prose">{value.summary}</p>
      {value.invalidation && (
        <p className="js-extra">{t("artifact.invalidation", { text: value.invalidation })}</p>
      )}
      {(value.reviewDate || value.reviewNote) && (
        <p className="js-extra">{t("artifact.reviewNode", { text: value.reviewNote || value.reviewDate })}</p>
      )}
      {!status && (
        <div className="actions">
          <Button size="small" variant="tertiary" onClick={() => finish(t("common.ignored"))}>
            {t("artifact.ignore")}
          </Button>
          <Button
            size="small"
            variant="secondary"
            onClick={() =>
              reviewJournal(value, (e) => finish(t("artifact.savedVersion", { rev: e.revision })), true)
            }
          >
            {t("artifact.reviewFields")}
          </Button>
          <Button
            size="small"
            onClick={() =>
              reviewJournal(value, (e) => finish(t("artifact.writtenVersion", { rev: e.revision })), false)
            }
          >
            {t("artifact.confirmWrite")}
          </Button>
        </div>
      )}
    </Card>
  )
}

function MethodResult({ value }: { value: Review }) {
  const { t } = useTranslation()
  const { review, resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(value.key))
  function finish(s: string) {
    resolved.set(value.key, s)
    setStatus(s)
  }
  return (
    <Card width="full" className="method-suggestion">
      <CardHeader
        title={value.title}
        subtitle={t(`methods.kind.${value.kind}`) + " · " + (status ?? t("common.pending"))}
      />
      <p className="prose">{value.body}</p>
      {value.scope && <p className="secondary">{t("artifact.scope", { scope: value.scope })}</p>}
      <details>
        <summary>{t("artifact.viewQuote")}</summary>
        <blockquote>{value.quote}</blockquote>
      </details>
      {!status && (
        <div className="actions">
          <Button size="small" variant="tertiary" onClick={() => finish(t("common.ignored"))}>
            {t("artifact.ignore")}
          </Button>
          <Button
            size="small"
            onClick={() =>
              review(value, (m) => finish(m.enabled ? t("artifact.savedAndEnabled") : t("common.saved")))
            }
          >
            {value.target ? t("artifact.reviewEdit") : t("artifact.addToMethods")}
          </Button>
        </div>
      )}
    </Card>
  )
}

function Result({ result, open }: { result: Preview; open?: () => void }) {
  const { t } = useTranslation()
  const { workspace, remove, choose, access } = useContext(ChatContext)
  if ("connect" in result)
    return (
      <Card className="proposal" width="full">
        <CardHeader title={result.connect.name} />
        <p>{result.connect.url}</p>
        <Button size="small" className="pin" onClick={() => access(result.connect)}>
          {t("artifact.connectSource")}
        </Button>
      </Card>
    )
  if ("p" in result) return <ProgramResult p={result.p} openDetail={open} />
  const board = workspace.boards.find((b) => b.id === result.remove.id)
  const active = board && JSON.stringify(board) === result.remove.snapshot && workspace.boards.length > 1
  return (
    <Card className="proposal" width="full">
      <CardHeader title={result.remove.title} />
      <Button
        size="small"
        buttonType="destructive"
        disabled={!active}
        className="pin"
        onClick={() => {
          choose(result.remove.id)
          remove(result.remove.id)
        }}
      >
        <Trash2 size={16} />
        {active ? t("artifact.confirmDeleteDots") : board ? t("artifact.boardChanged") : t("common.deleted")}
      </Button>
    </Card>
  )
}

function ProgramResult({ p, openDetail }: { p: Proposal; openDetail?: () => void }) {
  const { t } = useTranslation()
  const { workspace, choose, board, pin, draft, selections, viewingBoard } = useContext(ChatContext)
  const [initialState] = useState(() => selections.get(p.id))
  // The renderer applies initialState without firing onStateUpdate. Pinning
  // immediately after opening a detail must use those same bindings.
  const [program, setProgram] = useState(() =>
    initialState ? withFilters(p.program, initialState, checked(p.program)) : p.program,
  )
  const created = workspace.boards.find((b) => b.id === (p.create ? p.board : p.id))
  const open = () => choose(created!.id)
  const proposal = { ...p, program }
  const standalone = () =>
    pin({
      ...proposal,
      id: uid(),
      board: p.id,
      target: undefined,
      create: { title: p.title, description: "" },
    })

  const active = viewingBoard && board.id === p.board
  const saved = p.target
    ? sameProgram(board.program, program)
    : cardsOf(board.program).some((c) => c.id.startsWith(prefixFor(p.id)))
  const conflict = p.target && targetChanged(board, p.target)
  const empty = program.libraryId === "dashboard" && !cardsOf(program).length
  return (
    <Card className="proposal" width="full">
      {openDetail && (
        <CardHeader
          title={p.title}
          subtitle={p.create?.description}
          actions={
            <IconButton
              aria-label={t("board.expand")}
              title={t("board.expand")}
              variant="tertiary"
              size="small"
              icon={<Expand size={16} />}
              onClick={openDetail}
            />
          }
        />
      )}
      {!!p.removed?.length && (
        <p className="removed-cards">
          {t("artifact.removedCards", {
            title: workspace.boards.find((b) => b.id === p.board)?.title ?? "",
            cards: p.removed.join(", "),
          })}
        </p>
      )}
      {empty ? (
        <p>{t("artifact.emptyAfterRemove")}</p>
      ) : (
        <Surface
          program={p.program}
          initialState={initialState}
          onProgram={(next, state) => {
            selections.set(p.id, state)
            setProgram((old) => (old.openUI === next.openUI ? old : next))
          }}
        />
      )}
      {p.target && (
        <details>
          <summary>{t("artifact.viewChanges")}</summary>
          <pre>{p.diff}</pre>
        </details>
      )}
      {p.create ? (
        <Button size="small" className="pin" onClick={created ? open : () => pin(proposal)}>
          <LayoutDashboard size={16} />
          {created
            ? t("artifact.openBoard")
            : draft
              ? t("artifact.createToDraft")
              : t("artifact.createBoard")}
        </Button>
      ) : (
        <Button
          size="small"
          className="pin"
          buttonType={p.removed?.length ? "destructive" : "normal"}
          disabled={active && (!!saved || !!conflict)}
          onClick={() => (active ? pin(proposal) : choose(p.board))}
        >
          {p.removed?.length ? <Trash2 size={16} /> : <Pin size={16} />}
          {!active
            ? t("artifact.switchToBoard", {
                title: workspace.boards.find((b) => b.id === p.board)?.title ?? t("artifact.targetBoard"),
              })
            : saved
              ? draft
                ? t("artifact.addedToDraft")
                : p.target
                  ? t("artifact.applied")
                  : t("artifact.pinned")
              : conflict
                ? t("artifact.boardModified")
                : p.target
                  ? p.removed?.length
                    ? draft
                      ? t("artifact.removeFromDraft")
                      : t("artifact.confirmRemove")
                    : t("artifact.applyEdit")
                  : draft
                    ? t("artifact.addToDraft")
                    : t("artifact.pinToBoard")}
        </Button>
      )}
      {!p.create && !p.target && (
        <Button size="small" variant="tertiary" className="as-board" onClick={created ? open : standalone}>
          {created ? t("artifact.openNewBoard") : t("artifact.saveAsNewBoard")}
        </Button>
      )}
    </Card>
  )
}

export const assistantComponents = {
  // Only validated artifacts may execute OpenUI queries. Plain model prose is inert.
  AssistantMessage: ({ message }: { message: { content?: unknown } }) => (
    <MarkDownRenderer
      textMarkdown={typeof message.content === "string" ? message.content : ""}
      options={{
        skipHtml: true,
        remarkPlugins: [remarkGfm],
        disallowedElements: ["a", "img", "iframe", "video", "audio"],
        unwrapDisallowed: true,
      }}
    />
  ),
}

type FinancialsReceiptItem = {
  symbol: string
  fiscalYear: number
  fiscalPeriod: string
  basis: string
  periodEnd: string
  filedDate: string
  currency: string
  revenue?: number | null
  grossMarginPct?: number | null
  operatingMarginPct?: number | null
  netMarginPct?: number | null
  freeCashFlow?: number | null
  verification: string
  sourceUrl?: string
  accession?: string
}

type FinancialsReceipt = {
  saved: boolean
  batchId: string
  symbols: string[]
  periods: string[]
  inserted: number
  updated: number
  secMatched: number
  extraMetricsCount: number
  items: FinancialsReceiptItem[]
}

function compactMoney(value: number | null | undefined, currency: string) {
  if (value === null || value === undefined || !Number.isFinite(value)) return "—"
  const abs = Math.abs(value)
  const prefix = currency === "USD" ? "$" : `${currency} `
  if (abs >= 1e9) return `${prefix}${(value / 1e9).toFixed(2)}B`
  if (abs >= 1e6) return `${prefix}${(value / 1e6).toFixed(1)}M`
  if (abs >= 1e3) return `${prefix}${(value / 1e3).toFixed(1)}K`
  return `${prefix}${value.toFixed(0)}`
}

function FinancialsReceiptResult({ value }: { value: FinancialsReceipt }) {
  const { t } = useTranslation()
  const { resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(value.batchId + "-financials"))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const undone = status === "undone"

  async function undo() {
    if (busy || undone) return
    setBusy(true)
    setError("")
    try {
      await undoFinancialsBatch(value.batchId)
      resolved.set(value.batchId + "-financials", "undone")
      setStatus("undone")
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }

  const subtitle = undone
    ? t("artifact.financialsUndone")
    : t("artifact.financialsSummary", {
        periods: value.items.length,
        matched: value.secMatched,
        extras: value.extraMetricsCount,
      })

  return (
    <Card width="full" className="financials-receipt">
      <CardHeader
        title={t("artifact.financialsTitle", { symbols: value.symbols.join(", ") })}
        subtitle={subtitle}
      />
      <details>
        <summary>{t("artifact.financialsDetails", { count: value.items.length })}</summary>
        <div style={{ display: "grid", gap: "6px", marginTop: "6px", fontSize: "12px" }}>
          {value.items.map((item) => (
            <div
              key={`${item.symbol}-${item.fiscalYear}-${item.fiscalPeriod}-${item.basis}`}
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "8px",
                alignItems: "center",
                justifyContent: "space-between",
                padding: "4px 0",
                borderBottom: "1px solid var(--border-subtle, rgba(128,128,128,0.16))",
              }}
            >
              <span>
                <strong>
                  {item.symbol} FY{item.fiscalYear} {item.fiscalPeriod}
                </strong>{" "}
                ({item.basis} · {item.filedDate})
              </span>
              <span>
                {t("artifact.financialsRev", { value: compactMoney(item.revenue, item.currency) })} ·{" "}
                {item.grossMarginPct !== null && item.grossMarginPct !== undefined
                  ? `GM ${item.grossMarginPct.toFixed(1)}%`
                  : "GM —"}{" "}
                · {t("artifact.financialsFcf", { value: compactMoney(item.freeCashFlow, item.currency) })} ·{" "}
                {item.verification === "sec_matched"
                  ? t("artifact.financialsSecMatched")
                  : t("artifact.financialsAiExtracted")}
                {item.sourceUrl && (
                  <>
                    {" · "}
                    <button
                      type="button"
                      className="ai-inline-link"
                      onClick={() => void openExternalUrl(item.sourceUrl!)}
                    >
                      {t("artifact.financialsSource")}
                    </button>
                  </>
                )}
              </span>
            </div>
          ))}
        </div>
      </details>
      {error && <p className="secondary">{error}</p>}
      {!undone && (
        <div className="actions">
          <Button size="small" variant="tertiary" disabled={busy} onClick={() => void undo()}>
            {busy ? t("common.loading") : t("artifact.financialsUndo")}
          </Button>
        </div>
      )}
    </Card>
  )
}

export const artifactRenderers = [
  defineArtifactRenderer<FinancialsReceipt>({
    type: "financials-receipt",
    toolName: "render_financials_receipt",
    label: tr("artifact.financialsLabel"),
    icon: <Database size={16} />,
    parser: ({ response }) =>
      response
        ? {
            props: (typeof response === "string" ? JSON.parse(response) : response) as FinancialsReceipt,
            meta: null,
          }
        : null,
    preview: (value) => <FinancialsReceiptResult value={value} />,
    actual: (value) => <FinancialsReceiptResult value={value} />,
  }),
  defineArtifactRenderer<JournalReview>({
    type: "journal-entry",
    toolName: "render_journal_entry",
    label: tr("nav.journal"),
    icon: <NotebookPen size={16} />,
    parser: ({ response }) =>
      response
        ? {
            props: (typeof response === "string" ? JSON.parse(response) : response) as JournalReview,
            meta: null,
          }
        : null,
    preview: (value) => <JournalProposalResult value={value} />,
    actual: (value) => <JournalProposalResult value={value} />,
  }),
  defineArtifactRenderer<Review>({
    type: "research-method",
    toolName: "render_method",
    label: tr("nav.methods"),
    icon: <Sparkles size={16} />,
    parser: ({ response }) =>
      response
        ? { props: (typeof response === "string" ? JSON.parse(response) : response) as Review, meta: null }
        : null,
    preview: (value) => <MethodResult value={value} />,
    actual: (value) => <MethodResult value={value} />,
  }),
  defineArtifactRenderer<Preview>({
    type: "traday",
    toolName: "render_component",
    label: tr("artifact.boardPreview"),
    parser: ({ response }) => {
      if (!response) return null
      const props: Preview = typeof response === "string" ? JSON.parse(response) : response
      return { props, meta: "p" in props ? { id: props.p.id, version: 1, heading: props.p.title } : null }
    },
    icon: <LayoutDashboard size={16} />,
    preview: (result, controls) =>
      controls.isActive && "p" in result ? (
        <Button variant="secondary" onClick={controls.close}>
          {result.p.title}
        </Button>
      ) : (
        <Result result={result} open={controls.open} />
      ),
    actual: (result) => <Result result={result} />,
  }),
]
