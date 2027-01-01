import { agUIAdapter, type ChatLLM } from "@openuidev/react-headless"
import { startTurn, cancelTurn } from "../../lib/ipc/assistant"
import { clearQueryCache } from "../../lib/ipc"
import { localizeIpcMessage } from "../../lib/ipc/invoke"
import { Channel } from "@tauri-apps/api/core"
import type { ContextType } from "react"
import { uid, type Target } from "../boards/board"
import type { Workspace } from "../../lib/workspace"
import { codexRunId } from "./ChatStorage"
import { preview } from "../boards/dashboardPlan"
import { getResolvedLocale, tr } from "../../lib/i18n"
import type { JournalDayProposal, JournalFocus, JournalProposal } from "../journal"
import type { PortfolioPlanProposal } from "../../lib/ipc"
import type { Method, Review, Suggestion } from "../methods/methods"
import type { NewsStory } from "../news/types"
import type { DataContext } from "../boards/Surface"
import {
  appendLiveReasoning,
  clearLivePlans,
  clearLiveReasoning,
  createStreamReconciler,
  removeLivePlan,
  setLiveUsage,
  setProviderCommands,
  upsertLivePlan,
  type StreamEvent,
} from "./liveStream"

export type ImageAttachmentPayload = {
  mimeType: string
  data: string
  name?: string
}

export type Resolutions = Map<string, string>

export type Run = {
  board: string
  workspace: Workspace
  savedWorkspace: Workspace
  draft: boolean
  target?: Target
  provider: string
  httpId?: string
  reference?: Method
  suggest: boolean
  enabled: boolean
  trustClientPermissions: boolean
  resolved: Resolutions
  viewingBoard: boolean
  journalFocus?: JournalFocus
  quotedNews?: NewsStory[]
  consumeAttachments?: (threadKey: string, prompt: string) => ImageAttachmentPayload[]
  onTurnFinished?: (threadKey: string) => void
  data: ContextType<typeof DataContext>
}

// Normal browse turns omit workspace completely so Rust reads the authoritative
// document directly from SQLite. During draft editing, send only the modified
// active board when board membership hasn't changed.
function draftPayload(draft: boolean, saved: Workspace, current: Workspace, boardId: string) {
  if (!draft) return {}
  const sameShape =
    saved.boards.length === current.boards.length &&
    saved.boards.every((b, i) => b.id === current.boards[i].id)
  if (sameShape) {
    const othersUnchanged = saved.boards.every(
      (b, i) => b.id === boardId || JSON.stringify(b) === JSON.stringify(current.boards[i]),
    )
    if (othersUnchanged) {
      const active = current.boards.find((b) => b.id === boardId)
      if (active) return { draftBoard: active }
    }
  }
  return { workspace: current }
}

export function createChatLLM(getRun: () => Run): ChatLLM {
  return {
    streamProtocol: agUIAdapter(),
    async send({ threadId, messages, signal }) {
      const {
        board,
        workspace,
        savedWorkspace,
        draft,
        target,
        provider,
        httpId,
        reference,
        suggest,
        enabled,
        trustClientPermissions,
        resolved,
        viewingBoard,
        journalFocus,
        quotedNews,
        consumeAttachments,
        onTurnFinished,
        data: { catalog, date, filters },
      } = getRun()
      const lastUser = messages.filter((m) => m.role === "user").at(-1)
      const persistent = provider === "codex" || provider === "claude" || provider === "antigravity"
      const runId = persistent && lastUser?.id ? codexRunId(lastUser.id) : uid()
      const question = lastUser?.content
      const reasoningKey = threadId || "__pending__"
      const images = consumeAttachments
        ? consumeAttachments(reasoningKey, typeof question === "string" ? question : "")
        : []
      const history = messages
        .filter((m) => m.role === "user" || m.role === "assistant")
        .slice(-7, -1)
        .map((m) => ({ role: m.role, text: typeof m.content === "string" ? m.content.slice(0, 1000) : "" }))
      const prior = messages
        .slice(0, -1)
        .reverse()
        .find((m) => m.role === "user" || (m.role === "tool" && m.toolCallId.endsWith("-method")))
      const previous: Review | undefined =
        prior?.role === "tool" && typeof prior.content === "string" ? JSON.parse(prior.content) : undefined
      const previousDraft =
        previous && suggest && !resolved.has(previous.key) && !reference ? previous : undefined
      const request = {
        research: {
          suggest,
          enabled,
          reference: reference && { id: reference.id, revision: reference.revision },
          draft: previousDraft && {
            kind: previousDraft.kind,
            title: previousDraft.title,
            body: previousDraft.body,
            scope: previousDraft.scope,
            quote: previousDraft.quote,
          },
        },
        journal: journalFocus ? { focus: journalFocus } : {},
        news: quotedNews && quotedNews.length > 0 ? { quoted: quotedNews } : {},
        runId,
        ...draftPayload(draft, savedWorkspace, workspace, board),
        current: viewingBoard ? board : "",
        provider,
        question,
        ...(images.length > 0 ? { images } : {}),
        history: persistent ? "" : JSON.stringify(history),
        target:
          viewingBoard && (target?.card || Object.keys(filters.current).length)
            ? {
                dashboard: board,
                statement: target?.card?.id,
                title: target?.card?.title,
                filters: filters.current,
              }
            : null,
        epoch: catalog.epoch,
        date,
        locale: getResolvedLocale(),
        trustClientPermissions,
      }
      const events = new Channel<StreamEvent>()
      const encoder = new TextEncoder()
      let done = false
      const cancel = () => cancelTurn(runId).catch(() => {})
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          const finish = () => {
            if (done) return
            done = true
            clearLiveReasoning(reasoningKey)
            clearLivePlans(reasoningKey)
            signal.removeEventListener("abort", abort)
            controller.close()
          }
          const abort = () => {
            void cancel()
            finish()
          }
          const send = (event: StreamEvent) =>
            controller.enqueue(encoder.encode("data: " + JSON.stringify(event) + "\n\n"))
          const fail = (e: unknown) => {
            if (done) return
            send({ type: "RUN_ERROR", message: localizeIpcMessage(String(e)) })
            finish()
          }
          if (signal.aborted) {
            finish()
            return
          }
          clearLiveReasoning(reasoningKey)
          clearLivePlans(reasoningKey)
          signal.addEventListener("abort", abort, { once: true })
          const push = createStreamReconciler({
            runId,
            emit: send,
            onReasoning: (delta) => appendLiveReasoning(reasoningKey, delta),
            onPlanUpdate: (plan) => upsertLivePlan(reasoningKey, plan),
            onPlanRemoved: (planId) => removeLivePlan(reasoningKey, planId),
            onUsage: (usage) => setLiveUsage(reasoningKey, usage),
            onAvailableCommands: (prov, cmds) => setProviderCommands(prov, cmds),
            onToolCallStart: (event) => {
              if (
                event.toolCallName === "render_financials_receipt" ||
                event.toolCallName === "render_portfolio_receipt"
              )
                clearQueryCache()
            },
            transformToolResult: (event) => {
              if (event.toolCallId === runId + "-method") {
                const method: Suggestion = JSON.parse(event.content!)
                const methodTarget =
                  reference?.kind === method.kind
                    ? { id: reference.id, revision: reference.revision }
                    : undefined
                return { ...event, content: JSON.stringify({ ...method, key: runId, target: methodTarget }) }
              }
              if (event.toolCallId === runId + "-journal") {
                const journalDraft: JournalProposal = JSON.parse(event.content!)
                return { ...event, content: JSON.stringify({ ...journalDraft, key: runId }) }
              }
              if (event.toolCallId === runId + "-journal-day") {
                const dayDraft: JournalDayProposal = JSON.parse(event.content!)
                return { ...event, content: JSON.stringify({ ...dayDraft, key: runId }) }
              }
              if (event.toolCallId === runId + "-portfolio-plan") {
                const planDraft: PortfolioPlanProposal = JSON.parse(event.content!)
                return { ...event, content: JSON.stringify({ ...planDraft, key: runId }) }
              }
              if (event.toolCallId === runId + "-preview") {
                try {
                  const p = preview(
                    JSON.parse(event.content!),
                    workspace,
                    board,
                    catalog.tools.map((t) => t.name),
                    target,
                  )
                  return { ...event, content: JSON.stringify(p) }
                } catch (e) {
                  fail(tr("chat.previewCheckFailed", { error: String(e) }))
                  return null
                }
              }
              return event
            },
            onTerminal: (event) => {
              if (event.type === "RUN_FINISHED") onTurnFinished?.(reasoningKey)
              finish()
            },
          })
          events.onmessage = (event) => {
            if (done || signal.aborted) return
            push(event)
          }
          startTurn({
            request,
            events,
            httpId,
            chatId: persistent ? threadId : undefined,
          })
            .then(() => {
              if (signal.aborted) void cancel()
            })
            .catch(fail)
        },
        cancel() {
          done = true
          clearLiveReasoning(reasoningKey)
          clearLivePlans(reasoningKey)
          void cancel()
        },
      })
      return new Response(body, { headers: { "Content-Type": "text/event-stream" } })
    },
  }
}
