// Adapted from thesysdev/open-intelligent-ui src/lib/chat-storage.tsx (MIT).
// See src-tauri/THIRD_PARTY_NOTICES.txt. Rich previews are local to this permission scope.

import {
  useThread,
  useThreadList,
  type ChatStorage,
  type Artifact,
  type Message,
  type Thread,
} from "@openuidev/react-headless"
import { useEffect, useRef, useImperativeHandle, useState, type Ref } from "react"
import { useTranslation } from "react-i18next"
import type { remoteHistory, Transcript } from "../../lib/ipc/assistant"
import type { Filters } from "../boards/board"
import type { Preview } from "../boards/dashboardPlan"
import { tr } from "../../lib/i18n"
import type { ImageAttachmentPayload } from "./llm"

const MAX_THREADS = 50

// The reply must have a distinct AG-UI message ID. Codex echoes it on the matching user item.
export const codexRunId = (userId: string) => "traday-" + userId
const titleOf = (message: Message) => {
  const text = typeof message.content === "string" ? message.content : ""
  return text.replace(/\s+/g, " ").trim().slice(0, 60) || tr("nav.newChat")
}

export type SyncContext = {
  refresh?: (id: string) => Promise<Message[]>
  threadId: string | null
  loading: boolean
  isRunning: boolean
}

// Tracks an active transcript sync context so any in-flight background or manual
// refresh is immediately invalidated whenever the thread, provider, loading, or
// running state changes (or the component unmounts).
export function createTranscriptSyncGuard(initial: SyncContext) {
  let seq = 0
  let ctx = initial
  let disposed = false

  return {
    update(next: SyncContext) {
      if (
        next.refresh !== ctx.refresh ||
        next.threadId !== ctx.threadId ||
        next.loading !== ctx.loading ||
        next.isRunning !== ctx.isRunning
      ) {
        seq += 1
      }
      ctx = next
    },
    invalidate() {
      seq += 1
    },
    dispose() {
      disposed = true
      seq += 1
    },
    begin(): (() => boolean) | null {
      if (disposed || !ctx.refresh || !ctx.threadId || ctx.loading || ctx.isRunning) return null
      const token = ++seq
      const { refresh, threadId } = ctx
      return () =>
        !disposed &&
        token === seq &&
        ctx.refresh === refresh &&
        ctx.threadId === threadId &&
        !ctx.loading &&
        !ctx.isRunning
    },
  }
}

// Retain only locally validated previews for matching turns. Never replay a tool from a transcript.
export function extractRetryableTurn(
  messages: Message[],
): { prompt: string; priorMessages: Message[] } | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]
    if (m.role !== "user") continue
    const text = typeof m.content === "string" ? m.content.trim() : ""
    if (!text) return null
    return { prompt: m.content as string, priorMessages: messages.slice(0, i) }
  }
  return null
}

const MAX_RETRY_ATTACHMENT_THREADS = 5

// Preserves image payloads from a failed turn in memory so "Retry turn" can
// re-send them (including repeated retries or image-only turns) without
// mutating newly staged composer attachments or persisting base64 in storage.
export function createRetryAttachmentStore() {
  const saved = new Map<string, { prompt: string; images: ImageAttachmentPayload[] }>()
  let armed: { threadKey: string; prompt: string; images: ImageAttachmentPayload[] } | null = null

  return {
    consumeForSend(
      threadKey: string,
      prompt: string,
      takeStaged: () => ImageAttachmentPayload[],
    ): ImageAttachmentPayload[] {
      if (
        armed &&
        armed.prompt === prompt &&
        (armed.threadKey === threadKey || armed.threadKey === "__pending__")
      ) {
        const images = armed.images
        armed = null
        saved.set(threadKey, { prompt, images })
        return images
      }
      armed = null
      const staged = takeStaged()
      if (staged.length > 0) {
        saved.delete(threadKey)
        saved.set(threadKey, { prompt, images: staged })
        if (saved.size > MAX_RETRY_ATTACHMENT_THREADS) {
          const oldest = saved.keys().next().value
          if (oldest !== undefined && oldest !== threadKey) saved.delete(oldest)
        }
      } else {
        saved.delete(threadKey)
      }
      return staged
    },
    armRetry(threadKey: string, prompt: string): boolean {
      const entry = saved.get(threadKey)
      if (!entry || entry.prompt !== prompt || entry.images.length === 0) {
        armed = null
        return false
      }
      armed = { threadKey, prompt, images: entry.images }
      return true
    },
    clearThread(threadKey: string) {
      saved.delete(threadKey)
      if (armed?.threadKey === threadKey) armed = null
    },
    clearAll() {
      saved.clear()
      armed = null
    },
  }
}

export function mergeHistory(history: Transcript, local: Message[]): Message[] {
  const live = new Map<string, Message[]>()
  const groups: Message[][] = []
  let group: Message[] | undefined
  for (const message of local) {
    if (message.role === "user") {
      group = []
      groups.push(group)
      live.set(codexRunId(message.id), group)
    }
    group?.push(message)
  }
  const used = new Set<Message[]>()
  const hasReply = (g: Message[]) =>
    g.some((x) => x.role === "tool" || (x.role === "assistant" && Boolean(x.content)))
  const result: Message[] = []
  let retained: string | undefined
  for (const m of history) {
    if (m.role === "user") {
      retained = undefined
      let messages = m.clientId ? live.get(m.clientId) : undefined
      if (!messages && !m.clientId) {
        messages = groups.find((g) => !used.has(g) && g[0]?.content === m.content && hasReply(g))
      }
      if (messages && !used.has(messages) && messages[0].content === m.content && hasReply(messages)) {
        used.add(messages)
        result.push(...messages)
        retained = m.turnId
        continue
      }
    } else if (retained === m.turnId) continue
    result.push({ role: m.role, id: m.id, content: m.content } as Message)
  }
  return result
}

export function sessionChatStorage(remote?: ReturnType<typeof remoteHistory>) {
  const store = new Map<string, unknown>()
  const read = <T,>(key: string, fallback: T): T => (store.get(key) as T) ?? fallback
  const write = (key: string, value: unknown) => store.set(key, value)
  const THREADS = "threads"
  const pending = new Set<string>()
  const removed = new Set<string>()
  const messagesKey = (id: string) => id
  // The artifact browser indexes the same validated tool results as the thread.
  // A connection request or a destructive confirmation is never an artifact.
  const selections = new Map<string, Filters>()
  function artifacts() {
    const items: Artifact[] = []
    for (const thread of read<Thread[]>(THREADS, [])) {
      for (const message of read<Message[]>(messagesKey(thread.id), [])) {
        if (
          message.role !== "tool" ||
          !message.toolCallId.endsWith("-preview") ||
          typeof message.content !== "string"
        )
          continue
        const content: Preview = JSON.parse(message.content)
        if ("p" in content)
          items.push({
            id: content.p.id,
            title: content.p.title,
            type: "traday",
            threadId: thread.id,
            updatedAt: thread.createdAt,
            isEditable: false,
            content,
          })
      }
    }
    return items
  }
  function forget(id: string) {
    for (const item of artifacts()) if (item.threadId === id) selections.delete(item.id)
    store.delete(messagesKey(id))
  }
  const storage: ChatStorage = {
    artifact: {
      async list(params = {}) {
        const items = artifacts().filter(
          (a) =>
            (!params.name || a.title.toLowerCase().includes(params.name.toLowerCase())) &&
            (!params.type?.length || params.type.includes(a.type)) &&
            !params.pinned &&
            params.isOwner !== true,
        )
        if (params.order === "asc") items.reverse()
        const offset = Number(params.cursor ?? 0)
        const end = offset + (params.limit ?? items.length)
        return {
          artifacts: items.slice(offset, end).map(({ content: _, ...summary }) => summary),
          nextCursor: end < items.length ? String(end) : undefined,
        }
      },
      async get(id) {
        const artifact = artifacts().find((a) => a.id === id)
        if (!artifact) throw Error(tr("chat.previewRemoved"))
        return artifact
      },
      async update() {
        throw Error(tr("chat.editPinnedOnBoard"))
      },
    },
    thread: {
      async listThreads() {
        if (remote) {
          const incoming = (await remote.list()).map((t) => ({
            ...t,
            title: t.title?.trim() || tr("nav.newChat"),
          }))
          const ids = new Set(incoming.map((t) => t.id))
          for (const id of ids) pending.delete(id)
          const created = read<Thread[]>(THREADS, []).filter((t) => pending.has(t.id))
          write(THREADS, [...created, ...incoming.filter((t) => !removed.has(t.id))])
        }
        return { threads: read<Thread[]>(THREADS, []) }
      },
      async createThread(firstMessage) {
        const thread: Thread = {
          id: remote ? await remote.create() : crypto.randomUUID(),
          title: titleOf(firstMessage as Message),
          createdAt: new Date().toISOString(),
        }
        const threads = [thread, ...read<Thread[]>(THREADS, [])]
        if (remote) pending.add(thread.id)
        else for (const old of threads.slice(MAX_THREADS)) forget(old.id)
        write(THREADS, remote ? threads : threads.slice(0, MAX_THREADS))
        write(messagesKey(thread.id), [firstMessage])
        return thread
      },
      async getMessages(threadId) {
        return read<Message[]>(messagesKey(threadId), [])
      },
      async updateThread(thread) {
        await remote?.rename(thread.id, thread.title)
        write(
          THREADS,
          read<Thread[]>(THREADS, []).map((t) =>
            t.id === thread.id ? { ...t, ...thread, isPending: undefined } : t,
          ),
        )
        return thread
      },
      async deleteThread(id) {
        await remote?.forget(id)
        if (remote) removed.add(id)
        pending.delete(id)
        forget(id)
        write(
          THREADS,
          read<Thread[]>(THREADS, []).filter((t) => t.id !== id),
        )
      },
    },
  }
  return {
    storage,
    selections,
    refresh: remote
      ? async (id: string) => {
          const history = await remote.read(id)
          return mergeHistory(history, read<Message[]>(id, []))
        }
      : undefined,
    save: (id: string, m: Message[]) => {
      if (!removed.has(id) && (remote || store.has(id))) write(id, m)
    },
  }
}

/**
 * Saves the open thread's messages whenever they change and no answer is
 * streaming. Render it inside AgentInterface (it needs the chat store).
 */
export function SaveMessages({
  save,
  refresh,
  clear,
  startThread,
  queuedPrompt,
  consumeQueuedPrompt,
  prepareRetryAttachments,
  clearRetryAttachments,
}: {
  save: ReturnType<typeof sessionChatStorage>["save"]
  refresh?: ReturnType<typeof sessionChatStorage>["refresh"]
  clear: () => void
  startThread: Ref<() => void>
  queuedPrompt?: { id: string; text: string } | null
  consumeQueuedPrompt?: (id: string) => void
  prepareRetryAttachments?: (threadKey: string, prompt: string) => void
  clearRetryAttachments?: (threadKey: string) => void
}) {
  const { t } = useTranslation()
  const messages = useThread((s) => s.messages)
  const isRunning = useThread((s) => s.isRunning)
  const processMessage = useThread((s) => s.processMessage)
  const newThread = useThreadList((s) => s.switchToNewThread)
  useImperativeHandle(startThread, () => newThread, [newThread])
  const threadId = useThreadList((s) => s.selectedThreadId)
  const loading = useThread((s) => s.isLoadingMessages)
  const cancel = useThread((s) => s.cancelMessage)
  const previous = useRef(threadId)
  const setMessages = useThread((s) => s.setMessages)
  const loadThreads = useThreadList((s) => s.loadThreads)
  const threadError = useThread((s) => s.threadError)
  const listError = useThreadList((s) => s.threadListError)
  const [syncError, setSyncError] = useState("")
  const [syncing, setSyncing] = useState(false)
  const [syncNotice, setSyncNotice] = useState("")
  const [retry, setRetry] = useState(0)
  const syncGuard = useRef<ReturnType<typeof createTranscriptSyncGuard> | null>(null)
  if (!syncGuard.current) {
    syncGuard.current = createTranscriptSyncGuard({ refresh, threadId, loading, isRunning })
  }
  syncGuard.current.update({ refresh, threadId, loading, isRunning })
  useEffect(() => () => cancel(), [cancel])
  useEffect(() => {
    const guard = syncGuard.current
    return () => {
      guard?.dispose()
    }
  }, [])
  useEffect(() => {
    if (!queuedPrompt || isRunning || loading) return
    syncGuard.current?.invalidate()
    setSyncing(false)
    consumeQueuedPrompt?.(queuedPrompt.id)
    newThread()
    void processMessage({ role: "user", content: queuedPrompt.text })
  }, [queuedPrompt, isRunning, loading, consumeQueuedPrompt, newThread, processMessage])
  useEffect(() => {
    if (previous.current && previous.current !== threadId) clear()
    previous.current = threadId
  }, [threadId, clear])
  // Written at once: a debounce would lose the last change when the user
  // switches threads right after it.
  useEffect(() => {
    if (threadId && !isRunning && !loading && messages.length > 0) save(threadId, messages)
  }, [threadId, isRunning, loading, messages, save])
  useEffect(() => {
    const guard = syncGuard.current
    guard?.invalidate()
    setSyncing(false)
    setSyncError("")
    setSyncNotice("")
    if (!refresh || loading || isRunning) {
      return () => {
        guard?.invalidate()
      }
    }
    // OpenUI's async getMessages has no check for a later selection. Fetch here
    // so a late CLI reply can never replace a different chat or a new turn.
    let current = true
    function sync() {
      if (!threadId || !refresh || !guard) return
      const targetThread = threadId
      const targetRefresh = refresh
      const isCurrent = guard.begin()
      if (!isCurrent) return
      targetRefresh(targetThread)
        .then((next) => {
          if (current && isCurrent()) {
            setSyncError("")
            if (next.length) setMessages(next)
          }
        })
        .catch((e) => {
          if (current && isCurrent() && !threadError) setSyncError(String(e))
        })
    }
    function focus() {
      loadThreads()
      sync()
    }
    if (!threadError) sync()
    window.addEventListener("focus", focus)
    return () => {
      current = false
      guard?.invalidate()
      window.removeEventListener("focus", focus)
    }
  }, [refresh, threadId, loading, isRunning, setMessages, loadThreads, threadError, retry])

  const retryTurn = !isRunning && !loading && threadError ? extractRetryableTurn(messages) : null

  async function syncFromRemote() {
    const guard = syncGuard.current
    if (!guard || !refresh || !threadId || syncing || loading || isRunning) return
    const targetRefresh = refresh
    const targetThread = threadId
    const isCurrent = guard.begin()
    if (!isCurrent) return
    setSyncing(true)
    setSyncNotice("")
    setSyncError("")
    loadThreads()
    try {
      const next = await targetRefresh(targetThread)
      if (!isCurrent()) return
      if (next.length) {
        clearRetryAttachments?.(targetThread)
        setMessages(next)
      } else setSyncNotice(t("chat.syncSessionEmpty"))
    } catch (e) {
      if (isCurrent()) setSyncNotice(String(e))
    } finally {
      if (isCurrent()) setSyncing(false)
    }
  }

  function retryLastTurn() {
    if (!retryTurn || isRunning || loading) return
    syncGuard.current?.invalidate()
    setSyncing(false)
    setSyncNotice("")
    prepareRetryAttachments?.(threadId || "__pending__", retryTurn.prompt)
    setMessages(retryTurn.priorMessages)
    void processMessage({ role: "user", content: retryTurn.prompt })
  }

  const showSyncError = Boolean(refresh && (syncError || listError))
  const showRecovery = Boolean(!isRunning && !loading && threadError && (retryTurn || (refresh && threadId)))
  if (!showSyncError && !showRecovery) return null
  return (
    <>
      {showSyncError && (
        <div className="codex-sync-error" role="status">
          <span>{syncError || t("chat.loadChatsFailed", { error: String(listError) })}</span>
          <button
            type="button"
            onClick={() => {
              loadThreads()
              setRetry((x) => x + 1)
            }}
          >
            {t("common.retry")}
          </button>
        </div>
      )}
      {showRecovery && (
        <div className="chat-recovery-bar" role="status">
          <span>{syncNotice || t("chat.recoveryHint")}</span>
          <div className="chat-recovery-actions">
            {retryTurn && (
              <button type="button" onClick={retryLastTurn}>
                {t("chat.retryTurn")}
              </button>
            )}
            {refresh && threadId && (
              <button type="button" disabled={syncing} onClick={() => void syncFromRemote()}>
                {syncing ? t("chat.syncingSession") : t("chat.syncSession")}
              </button>
            )}
          </div>
        </div>
      )}
    </>
  )
}
