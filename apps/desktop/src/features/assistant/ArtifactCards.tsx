import { useContext, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { useThread } from "@openuidev/react-headless"
import {
  Button,
  Card,
  CardHeader,
  IconButton,
  MarkDownRenderer,
  defineArtifactRenderer,
} from "@openuidev/react-ui"
import remarkGfm from "remark-gfm"
import {
  BookOpen,
  Briefcase,
  CalendarDays,
  Database,
  Expand,
  ExternalLink,
  LayoutDashboard,
  NotebookPen,
  Pin,
  Scale,
  ShieldCheck,
  Trash2,
} from "lucide-react"
import { openExternalUrl, type PortfolioReceipt } from "../../lib/ipc"
import { localizeIpcMessage } from "../../lib/ipc/invoke"
import { resolveApproval, type ApprovalChoice } from "../../lib/ipc/assistant"
import { parseClientApproval, type ClientApprovalValue } from "./approval"
import { parsePortfolioReceipt } from "./portfolioSync"
import { ChatContext, type ChatProps, type PortfolioPlanReview } from "./chatContext"
import { FinancialsReceiptResult, PortfolioReceiptResult, type FinancialsReceipt } from "./artifacts/Receipts"
import { checked, targetChanged, uid, withFilters, type Proposal } from "../boards/board"
import type { Preview } from "../boards/dashboardPlan"
import { tr } from "../../lib/i18n"
import {
  formatPrice,
  formatSignedPct,
  formatTargetPrice,
  upsidePct,
  type JournalDayReview,
  type JournalReview,
} from "../journal"
import { cardsOf, patchPreview, prefixFor } from "../boards/layout"
import type { Review } from "../methods/methods"
import { sameProgram } from "../../openui/scripts"
import { Surface } from "../boards/Surface"

export { ChatContext, type ChatProps }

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
        {value.direction && (
          <span className="jm-pill is-neutral">{t(`journal.direction.${value.direction}`)}</span>
        )}
        {value.conviction && (
          <span className="jm-pill is-neutral">{t(`journal.conviction.${value.conviction}`)}</span>
        )}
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
      {value.targetDate && <p className="js-extra">{t("artifact.targetDate", { date: value.targetDate })}</p>}
      {(value.reviewDate || value.reviewNote) && (
        <p className="js-extra">{t("artifact.reviewNode", { text: value.reviewNote || value.reviewDate })}</p>
      )}
      {(value.claims?.length ?? 0) > 0 && (
        <p className="js-extra">{t("artifact.claimsSummary", { count: value.claims.length })}</p>
      )}
      {(value.methodLinks?.length ?? 0) > 0 && (
        <p className="js-extra">{t("artifact.methodLinksSummary", { count: value.methodLinks.length })}</p>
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

function JournalDayProposalResult({ value }: { value: JournalDayReview }) {
  const { t } = useTranslation()
  const { reviewJournalDay, resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(value.key + "-journal-day"))
  function finish(s: string) {
    resolved.set(value.key + "-journal-day", s)
    setStatus(s)
  }
  return (
    <Card width="full" className="journal-suggestion">
      <CardHeader
        title={t("journal.day.title", { date: value.sessionDate })}
        subtitle={status ?? t("common.pending")}
      />
      {value.headline && <p className="prose">{value.headline}</p>}
      {value.marketNote && <p className="secondary">{value.marketNote}</p>}
      {value.sharedEvents.length > 0 && (
        <div className="js-extra">
          {t("artifact.dayEventsCount", { count: value.sharedEvents.length })}:{" "}
          {value.sharedEvents.map((e) => e.title).join(" / ")}
        </div>
      )}
      {value.macroJudgments.length > 0 && (
        <div className="js-extra">
          {t("artifact.dayMacroCount", { count: value.macroJudgments.length })}:{" "}
          {value.macroJudgments.map((m) => `${m.title} (${t(`journal.evidence.${m.evidence}`)})`).join(" / ")}
        </div>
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
              reviewJournalDay(value, (d) => finish(t("artifact.savedVersion", { rev: d.revision })), true)
            }
          >
            {t("artifact.reviewFields")}
          </Button>
          <Button
            size="small"
            onClick={() =>
              reviewJournalDay(value, (d) => finish(t("artifact.writtenVersion", { rev: d.revision })), false)
            }
          >
            {t("artifact.confirmWrite")}
          </Button>
        </div>
      )}
    </Card>
  )
}

const PLAN_ACTION_KEY = {
  new: "artifact.planAction.new",
  exit: "artifact.planAction.exit",
  increase: "artifact.planAction.increase",
  decrease: "artifact.planAction.decrease",
  hold: "artifact.planAction.hold",
} as const

function PortfolioPlanProposalResult({ value }: { value: PortfolioPlanReview }) {
  const { t } = useTranslation()
  const { confirmPortfolioPlan, resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(value.key + "-portfolio-plan"))
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")

  function finish(s: string) {
    resolved.set(value.key + "-portfolio-plan", s)
    setStatus(s)
  }

  async function confirm() {
    if (saving) return
    setSaving(true)
    setError("")
    try {
      await confirmPortfolioPlan(value, (saved) => {
        finish(t("artifact.planSavedVersion", { rev: saved.revision }))
      })
    } catch (e) {
      setError(String(e))
    } finally {
      setSaving(false)
    }
  }

  return (
    <Card width="full" className="pp-card">
      <CardHeader
        title={value.title}
        subtitle={`${value.baseAsOf} · ${t(`methods.constraints.mode.${value.policyMode}`)} · ${status ?? t("common.pending")}`}
      />
      <p className="prose">{value.rationale}</p>

      <div className="pp-kpis">
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planCashTarget")}</span>
          <b>{value.cashTargetWeightPct.toFixed(1)}%</b>
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planVol")}</span>
          <b>
            {value.proposedVolatilityPct !== null && value.proposedVolatilityPct !== undefined
              ? `${value.proposedVolatilityPct.toFixed(1)}%`
              : "—"}
            {value.volatilityDeltaPp !== null && value.volatilityDeltaPp !== undefined
              ? ` (${value.volatilityDeltaPp >= 0 ? "+" : ""}${value.volatilityDeltaPp.toFixed(1)}pp)`
              : ""}
          </b>
        </div>
        <div className="pr-kpi">
          <span className="pr-kpi-label">{t("artifact.planPolicyStatus")}</span>
          <b>{value.policyPassed ? t("artifact.planPolicyPass") : t("artifact.planPolicyWarn")}</b>
        </div>
      </div>

      {value.rows.length > 0 && (
        <table className="pp-table">
          <thead>
            <tr>
              <th>{t("journal.day.colSymbol")}</th>
              <th className="is-num">{t("artifact.planColPrev")}</th>
              <th className="is-num">{t("artifact.planColLive")}</th>
              <th className="is-num">{t("artifact.planColTarget")}</th>
              <th className="is-num">{t("artifact.planColGap")}</th>
            </tr>
          </thead>
          <tbody>
            {value.rows.slice(0, 12).map((row) => (
              <tr key={row.symbol}>
                <td>
                  <b>{row.symbol}</b>{" "}
                  <span className="secondary">
                    {row.action in PLAN_ACTION_KEY
                      ? t(PLAN_ACTION_KEY[row.action as keyof typeof PLAN_ACTION_KEY])
                      : row.action}
                  </span>
                </td>
                <td className="is-num">
                  {row.previousTargetWeightPct !== null && row.previousTargetWeightPct !== undefined
                    ? `${row.previousTargetWeightPct.toFixed(1)}%`
                    : "—"}
                </td>
                <td className="is-num">{row.currentWeightPct.toFixed(1)}%</td>
                <td className="is-num">
                  <b>{row.targetWeightPct.toFixed(1)}%</b>
                </td>
                <td className="is-num">
                  {row.allocationGapPp >= 0 ? "+" : ""}
                  {row.allocationGapPp.toFixed(1)}pp
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <div className="pp-bridge">
        {value.scenarioBridge.comparable &&
        value.scenarioBridge.currentBaseReturnPct !== null &&
        value.scenarioBridge.proposedBaseReturnPct !== null ? (
          <span>
            {t("artifact.planBridgeComparable", {
              curr: formatSignedPct(value.scenarioBridge.currentBaseReturnPct, 1),
              next: formatSignedPct(value.scenarioBridge.proposedBaseReturnPct, 1),
              delta:
                value.scenarioBridge.deltaPp !== null && value.scenarioBridge.deltaPp !== undefined
                  ? `${value.scenarioBridge.deltaPp >= 0 ? "+" : ""}${value.scenarioBridge.deltaPp.toFixed(1)}pp`
                  : "—",
            })}
          </span>
        ) : (
          <span className="secondary">
            {t("artifact.planBridgeIncomparable", {
              missing: value.scenarioBridge.missingSymbols.join(", ") || "—",
            })}
          </span>
        )}
      </div>

      {value.policyViolations.length > 0 && (
        <div className="pp-violations" role="status">
          {value.policyViolations.join(" · ")}
        </div>
      )}

      {error && (
        <p className="danger" role="alert">
          {error}
        </p>
      )}

      {!status && (
        <div className="actions">
          <Button
            size="small"
            variant="tertiary"
            disabled={saving}
            onClick={() => finish(t("common.ignored"))}
          >
            {t("artifact.ignore")}
          </Button>
          <Button size="small" disabled={saving} onClick={() => void confirm()}>
            {t("artifact.planConfirmSave")}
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
  const [showFullBoard, setShowFullBoard] = useState(false)
  const patchView = useMemo(
    () => (p.target ? patchPreview(p.target.program, p.program) : null),
    [p.target, p.program],
  )
  const focused = Boolean(openDetail && patchView?.isolated && !showFullBoard)
  const surfaceProgram = focused ? patchView!.program : p.program
  const targetTitle = workspace.boards.find((b) => b.id === p.board)?.title ?? t("artifact.targetBoard")
  const scopeNotice =
    openDetail && patchView?.isolated
      ? patchView.added > 0 && patchView.modified > 0
        ? t("artifact.previewAddedAndUpdated", {
            title: targetTitle,
            added: patchView.added,
            modified: patchView.modified,
          })
        : patchView.added > 0
          ? t("artifact.previewAdded", { title: targetTitle, count: patchView.added })
          : t("artifact.previewUpdated", { title: targetTitle, count: patchView.modified })
      : null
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
            title: targetTitle,
            cards: p.removed.join(", "),
          })}
        </p>
      )}
      {scopeNotice && (
        <div className="proposal-scope">
          <span>{scopeNotice}</span>
          <button
            type="button"
            className="proposal-scope__toggle"
            onClick={() => setShowFullBoard((prev) => !prev)}
          >
            {focused ? t("artifact.showFullBoard") : t("artifact.showChangesOnly")}
          </button>
        </div>
      )}
      {empty ? (
        <p>{t("artifact.emptyAfterRemove")}</p>
      ) : (
        <Surface
          program={surfaceProgram}
          initialState={initialState}
          onProgram={(_next, state) => {
            selections.set(p.id, state)
            setProgram((old) => {
              const updated = withFilters(p.program, state, checked(p.program))
              return old.openUI === updated.openUI ? old : updated
            })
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

function ClientApprovalCard({ value }: { value: ClientApprovalValue }) {
  const { t } = useTranslation()
  const { resolved } = useContext(ChatContext)
  const isRunning = useThread((s) => s.isRunning)
  const { request, resolution } = value
  const cacheKey = `${request.approvalId}-approval`
  const [localDecision, setLocalDecision] = useState<ApprovalChoice | undefined>(
    () => resolved.get(cacheKey) as ApprovalChoice | undefined,
  )
  const [submitting, setSubmitting] = useState<ApprovalChoice | null>(null)
  const [error, setError] = useState("")

  const providerLabel =
    request.provider === "codex"
      ? t("model.codex")
      : request.provider === "claude"
        ? t("model.claude")
        : request.provider === "antigravity"
          ? t("model.antigravity")
          : request.provider
  const kindLabel = t(`artifact.approval.kind.${request.kind}`)

  const finalDecision = resolution?.decision ?? localDecision
  const resolvedState = resolution?.status
    ? resolution.status === "timeout"
      ? t("artifact.approval.statusTimeout")
      : resolution.status === "cancelled"
        ? t("artifact.approval.statusCancelled")
        : finalDecision === "allow_session"
          ? t("artifact.approval.statusAllowedSession")
          : finalDecision === "allow_once"
            ? t("artifact.approval.statusAllowedOnce")
            : t("artifact.approval.statusDenied")
    : localDecision
      ? localDecision === "allow_session"
        ? t("artifact.approval.statusAllowedSession")
        : localDecision === "allow_once"
          ? t("artifact.approval.statusAllowedOnce")
          : t("artifact.approval.statusDenied")
      : isRunning
        ? null
        : t("artifact.approval.statusCancelled")

  const pending = resolvedState === null
  const isAllowed =
    resolution?.status !== "timeout" &&
    resolution?.status !== "cancelled" &&
    (finalDecision === "allow_once" || finalDecision === "allow_session")

  async function decide(choice: ApprovalChoice) {
    if (!pending || submitting) return
    setSubmitting(choice)
    setError("")
    try {
      const matched = await resolveApproval(request.runId, request.approvalId, choice)
      if (matched) {
        resolved.set(cacheKey, choice)
        setLocalDecision(choice)
      } else {
        setError(t("artifact.approval.expired"))
      }
    } catch (e) {
      setError(String(e))
    } finally {
      setSubmitting(null)
    }
  }

  return (
    <Card
      width="full"
      className={`client-approval${pending ? " is-pending" : isAllowed ? " is-allowed" : " is-denied"}`}
    >
      <CardHeader
        title={localizeIpcMessage(request.title)}
        subtitle={`${providerLabel} · ${kindLabel} · ${resolvedState ?? t("artifact.approval.pending")}`}
      />
      {request.detail && <p className="prose client-approval-detail">{request.detail}</p>}
      {request.url && (
        <div className="client-approval-link">
          <Button
            size="small"
            variant="secondary"
            iconRight={<ExternalLink size={14} />}
            onClick={() => void openExternalUrl(request.url!)}
          >
            {t("artifact.approval.openLink")}
          </Button>
          <span className="secondary client-approval-url" title={request.url}>
            {request.url}
          </span>
        </div>
      )}
      {request.arguments && (
        <details>
          <summary>{t("artifact.approval.viewArgs")}</summary>
          <pre>{request.arguments}</pre>
        </details>
      )}
      {error && <p className="danger">{error}</p>}
      {pending && (
        <div className="actions">
          <Button
            size="small"
            variant="tertiary"
            disabled={submitting !== null}
            onClick={() => void decide("deny")}
          >
            {t("artifact.approval.deny")}
          </Button>
          {request.allowSession && (
            <Button
              size="small"
              variant="secondary"
              disabled={submitting !== null}
              onClick={() => void decide("allow_session")}
            >
              {t("artifact.approval.allowSession")}
            </Button>
          )}
          <Button size="small" disabled={submitting !== null} onClick={() => void decide("allow_once")}>
            {request.url ? t("artifact.approval.confirmContinue") : t("artifact.approval.allowOnce")}
          </Button>
        </div>
      )}
    </Card>
  )
}

export const artifactRenderers = [
  defineArtifactRenderer<ClientApprovalValue>({
    type: "client-approval",
    toolName: "client_approval",
    label: tr("artifact.approval.label"),
    icon: <ShieldCheck size={16} />,
    parser: ({ args, response }) => {
      const props = parseClientApproval({ args, response })
      return props ? { props, meta: null } : null
    },
    preview: (value) => <ClientApprovalCard value={value} />,
    actual: (value) => <ClientApprovalCard value={value} />,
  }),
  defineArtifactRenderer<PortfolioReceipt>({
    type: "portfolio-receipt",
    toolName: "render_portfolio_receipt",
    label: tr("artifact.portfolioLabel"),
    icon: <Briefcase size={16} />,
    parser: ({ response }) => {
      const props = parsePortfolioReceipt(response)
      return props ? { props, meta: null } : null
    },
    preview: (value) => <PortfolioReceiptResult value={value} />,
    actual: (value) => <PortfolioReceiptResult value={value} />,
  }),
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
  defineArtifactRenderer<JournalDayReview>({
    type: "journal-day",
    toolName: "render_journal_day",
    label: tr("artifact.journalDayLabel"),
    icon: <CalendarDays size={16} />,
    parser: ({ response }) =>
      response
        ? {
            props: (typeof response === "string" ? JSON.parse(response) : response) as JournalDayReview,
            meta: null,
          }
        : null,
    preview: (value) => <JournalDayProposalResult value={value} />,
    actual: (value) => <JournalDayProposalResult value={value} />,
  }),
  defineArtifactRenderer<PortfolioPlanReview>({
    type: "portfolio-plan",
    toolName: "render_portfolio_plan",
    label: tr("artifact.portfolioPlanLabel"),
    icon: <Scale size={16} />,
    parser: ({ response }) =>
      response
        ? {
            props: (typeof response === "string" ? JSON.parse(response) : response) as PortfolioPlanReview,
            meta: null,
          }
        : null,
    preview: (value) => <PortfolioPlanProposalResult value={value} />,
    actual: (value) => <PortfolioPlanProposalResult value={value} />,
  }),
  defineArtifactRenderer<Review>({
    type: "research-method",
    toolName: "render_method",
    label: tr("nav.methods"),
    icon: <BookOpen size={16} />,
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
