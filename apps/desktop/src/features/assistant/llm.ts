import { agUIAdapter, type ChatLLM } from "@openuidev/react-headless"
import { startTurn, cancelTurn } from "../../lib/ipc/assistant"
import { clearQueryCache } from "../../lib/ipc"
import { Channel } from "@tauri-apps/api/core"
import type { ContextType } from "react"
import { uid, type Target } from "../boards/board"
import type { Workspace } from "../../lib/workspace"
import { codexRunId } from "./ChatStorage"
import { preview } from "../boards/dashboardPlan"
import { getResolvedLocale, tr } from "../../lib/i18n"
import type { JournalFocus, JournalProposal } from "../journal"
import type { Method, Review, Suggestion } from "../methods/methods"
import type { NewsStory } from "../news/types"
import type { DataContext } from "../boards/Surface"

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
  data: ContextType<typeof DataContext>
}

type StreamEvent = {
  type: string
  toolCallId?: string
  toolCallName?: string
  delta?: string
  item?: string
  messageId?: string
  role?: string
  content?: string
  message?: string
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
        data: { catalog, date, filters },
      } = getRun()
      const lastUser = messages.filter((m) => m.role === "user").at(-1)
      const persistent = provider === "codex" || provider === "claude" || provider === "antigravity"
      const runId = persistent && lastUser?.id ? codexRunId(lastUser.id) : uid()
      const question = lastUser?.content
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
      let shown = "",
        partial = "",
        item: string | undefined
      const cancel = () => cancelTurn(runId).catch(() => {})
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          const finish = () => {
            if (done) return
            done = true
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
            send({ type: "RUN_ERROR", message: String(e) })
            finish()
          }
          if (signal.aborted) {
            finish()
            return
          }
          signal.addEventListener("abort", abort, { once: true })
          events.onmessage = (event) => {
            if (done || signal.aborted) return
            if (event.type === "model_delta") {
              if (item !== event.item) {
                item = event.item
                partial = ""
              }
              partial += event.delta ?? ""
              // All providers stream plain natural-language prose and submit OpenUI via traday_present.
              if (partial.startsWith(shown) && partial.length > shown.length) {
                if (!shown) send({ type: "TEXT_MESSAGE_START", messageId: runId, role: "assistant" })
                send({ type: "TEXT_MESSAGE_CONTENT", messageId: runId, delta: partial.slice(shown.length) })
                shown = partial
              }
              return
            }
            if (event.type === "TEXT_MESSAGE_START" && shown) return
            if (event.type === "TEXT_MESSAGE_CONTENT" && shown) {
              if (!event.delta?.startsWith(shown)) return fail(tr("chat.modelChangedError"))
              event.delta = event.delta.slice(shown.length)
              if (!event.delta) return
            }
            if (event.type === "TOOL_CALL_START") {
              if (event.toolCallName === "render_financials_receipt") clearQueryCache()
              if (shown) send({ type: "TEXT_MESSAGE_END", messageId: runId })
              partial = shown = ""
            }
            if (event.type === "TEXT_MESSAGE_END") shown = ""
            if (event.type === "TOOL_CALL_RESULT" && event.toolCallId === runId + "-method") {
              const method: Suggestion = JSON.parse(event.content!)
              const target =
                reference?.kind === method.kind
                  ? { id: reference.id, revision: reference.revision }
                  : undefined
              event.content = JSON.stringify({ ...method, key: runId, target })
            }
            if (event.type === "TOOL_CALL_RESULT" && event.toolCallId === runId + "-journal") {
              const draft: JournalProposal = JSON.parse(event.content!)
              event.content = JSON.stringify({ ...draft, key: runId })
            }
            if (event.type === "TOOL_CALL_RESULT" && event.toolCallId === runId + "-preview") {
              try {
                const p = preview(
                  JSON.parse(event.content!),
                  workspace,
                  board,
                  catalog.tools.map((t) => t.name),
                  target,
                )
                event.content = JSON.stringify(p)
              } catch (e) {
                fail(tr("chat.previewCheckFailed", { error: String(e) }))
                return
              }
            }
            send(event)
            if (event.type === "RUN_FINISHED" || event.type === "RUN_ERROR") finish()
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
          void cancel()
        },
      })
      return new Response(body, { headers: { "Content-Type": "text/event-stream" } })
    },
  }
}
