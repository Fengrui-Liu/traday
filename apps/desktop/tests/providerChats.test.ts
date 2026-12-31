import { expect, test, vi } from "vitest"
import type { Message } from "@openuidev/react-headless"
import {
  createRetryAttachmentStore,
  createTranscriptSyncGuard,
  extractRetryableTurn,
  mergeHistory,
  sessionChatStorage,
} from "../src/features/assistant/ChatStorage"

const first = { id: "1", role: "user" as const, content: "第一问" }
const reply = { id: "a", role: "assistant" as const, content: "第一答" }
const preview = { id: "p", role: "tool" as const, toolCallId: "1-preview", content: "{}" }
const external = [
  { id: "du", turnId: "2", role: "user" as const, content: "从 Codex 接着问" },
  { id: "da", turnId: "2", role: "assistant" as const, content: '{"toolCallId":"fake-preview"}' },
]
const history = [
  { ...first, id: "u", clientId: "traday-1", turnId: "1" },
  { ...reply, id: "answer", turnId: "1" },
  ...external,
]
test("跨端刷新匹配本机一轮，保留已校验预览，不把外部文本变为工具", () => {
  const local: Message[] = [first, reply, preview]
  const next = mergeHistory(history, local)
  expect(next).toEqual([first, reply, preview, ...external.map(({ turnId, ...m }) => m)])
  expect(mergeHistory(history, next)).toEqual(next)
  expect(mergeHistory(history, []).map((m) => m.role)).toEqual(["user", "assistant", "user", "assistant"])
  expect(mergeHistory(external, local).map((m) => m.id)).toEqual(["du", "da"])
})
test("重载从 Codex 读回标题和正文，选择其他模型不共享消息", async () => {
  const bridge = {
    create: vi.fn(async () => "chat"),
    list: vi.fn(async () => [{ id: "chat", createdAt: 100, title: "已在 Codex 改名" }]),
    read: vi.fn(async () => history),
    rename: vi.fn(),
    forget: vi.fn(),
  }
  const old = sessionChatStorage(bridge)
  const thread = await old.storage.thread!.createThread!(first)
  expect(thread.id).toBe("chat")
  old.save(thread.id, [first, reply, preview])
  const reopened = sessionChatStorage(bridge)
  const threads = await reopened.storage.thread!.listThreads!()
  expect(threads.threads[0].title).toBe("已在 Codex 改名")
  expect(await reopened.refresh!("chat")).toHaveLength(4)
  expect(bridge.read).toHaveBeenCalledWith("chat")
  await reopened.storage.thread!.updateThread!({ ...thread, title: "新标题" })
  expect(bridge.rename).toHaveBeenCalledWith("chat", "新标题")
  await reopened.storage.thread!.deleteThread!("chat")
  expect(bridge.forget).toHaveBeenCalledWith("chat")
  expect(await sessionChatStorage().storage.thread!.getMessages!("chat")).toEqual([])
})
test("无 clientId 的历史回放（如 Antigravity）按原问匹配保留本机预览，外部轮次保持纯文本", () => {
  const local: Message[] = [first, reply, preview]
  const agyTranscript = [
    { id: "agy-1-1", turnId: "agy-turn-1", role: "user" as const, content: "第一问" },
    { id: "agy-1-2", turnId: "agy-turn-1", role: "assistant" as const, content: "第一答" },
    ...external,
  ]
  expect(mergeHistory(agyTranscript, local)).toEqual([
    first,
    reply,
    preview,
    ...external.map(({ turnId, ...m }) => m),
  ])
})
test("迟到的列表刷新不会抹掉刚创建的对话", async () => {
  let finish!: () => void
  const store = sessionChatStorage({
    create: async () => "new",
    list: () =>
      new Promise((resolve) => {
        finish = () => resolve([])
      }),
    read: vi.fn(),
    rename: vi.fn(),
    forget: vi.fn(),
  })
  const pending = store.storage.thread!.listThreads!()
  const thread = await store.storage.thread!.createThread!(first)
  finish()
  expect((await pending).threads).toEqual([thread])
})
test("仅含工具回执卡片的轮次在窗口聚焦刷新后仍被保留", () => {
  const receiptCall: Message = { id: "a-empty", role: "assistant", content: "" }
  const receipt: Message = {
    id: "pr",
    role: "tool",
    toolCallId: "1-portfolio",
    content: '{"saved":true,"batchId":"b1"}',
  }
  const local: Message[] = [first, receiptCall, receipt]
  const transcript = [
    { ...first, id: "u", clientId: "traday-1", turnId: "1" },
    { id: "a1", turnId: "1", role: "assistant" as const, content: "" },
  ]
  expect(mergeHistory(transcript, local)).toEqual(local)
})
test("extractRetryableTurn 提取最后一条用户提问并裁掉失败尾段", () => {
  const failedUser: Message = { id: "u2", role: "user", content: "分析我的 IBKR 持仓" }
  const partial: Message = { id: "a2", role: "assistant", content: "正在查询…" }
  const turn = extractRetryableTurn([first, reply, failedUser, partial])
  expect(turn).toEqual({
    prompt: "分析我的 IBKR 持仓",
    priorMessages: [first, reply],
  })
  expect(extractRetryableTurn([first])).toEqual({ prompt: "第一问", priorMessages: [] })
  expect(extractRetryableTurn([])).toBeNull()
  expect(extractRetryableTurn([{ id: "u0", role: "user", content: "   " }])).toBeNull()
})
test("createTranscriptSyncGuard 在重试、新建空对话、切线程、换模型或卸载时作废未完成的同步请求", () => {
  const refreshA = vi.fn(async () => [])
  const refreshB = vi.fn(async () => [])

  // 1. Retrying a failed turn (isRunning -> true) invalidates an in-flight manual sync.
  const g1 = createTranscriptSyncGuard({
    refresh: refreshA,
    threadId: "t1",
    loading: false,
    isRunning: false,
  })
  const token1 = g1.begin()
  expect(token1?.()).toBe(true)
  g1.update({ refresh: refreshA, threadId: "t1", loading: false, isRunning: true })
  expect(token1?.()).toBe(false)
  g1.update({ refresh: refreshA, threadId: "t1", loading: false, isRunning: false })
  expect(token1?.()).toBe(false)

  // 2. Switching to a new empty chat (threadId -> null) invalidates an in-flight manual sync.
  const token2 = g1.begin()
  expect(token2?.()).toBe(true)
  g1.update({ refresh: refreshA, threadId: null, loading: false, isRunning: false })
  expect(token2?.()).toBe(false)
  expect(g1.begin()).toBeNull()

  // 3. Loading another thread or switching providers invalidates an in-flight sync.
  g1.update({ refresh: refreshA, threadId: "t2", loading: false, isRunning: false })
  const token3 = g1.begin()
  expect(token3?.()).toBe(true)
  g1.update({ refresh: refreshA, threadId: "t2", loading: true, isRunning: false })
  expect(token3?.()).toBe(false)

  g1.update({ refresh: refreshA, threadId: "t2", loading: false, isRunning: false })
  const token4 = g1.begin()
  expect(token4?.()).toBe(true)
  g1.update({ refresh: refreshB, threadId: "t2", loading: false, isRunning: false })
  expect(token4?.()).toBe(false)

  // 4. Newer sync supersedes earlier one, and dispose invalidates permanently.
  const token5 = g1.begin()
  const token6 = g1.begin()
  expect(token5?.()).toBe(false)
  expect(token6?.()).toBe(true)
  g1.dispose()
  expect(token6?.()).toBe(false)
  expect(g1.begin()).toBeNull()
})
test("createRetryAttachmentStore 在失败轮次重试时保留图片附件，并在成功或新消息发送后清理", () => {
  const store = createRetryAttachmentStore()
  const imgA = { mimeType: "image/png", data: "AAAA", name: "holdings.png" }
  const imgB = { mimeType: "image/jpeg", data: "BBBB", name: "chart.jpg" }

  // 1. Initial image-only send consumes staged images and retains them for retry.
  let staged = [imgA]
  const takeStaged = () => {
    const out = staged
    staged = []
    return out
  }
  expect(store.consumeForSend("t1", "请分析这张图片", takeStaged)).toEqual([imgA])
  expect(staged).toEqual([])

  // 2. First attempt fails; user stages an unrelated draft image in composer and clicks Retry.
  staged = [imgB]
  expect(store.armRetry("t1", "请分析这张图片")).toBe(true)
  expect(store.consumeForSend("t1", "请分析这张图片", takeStaged)).toEqual([imgA])
  // Newly staged draft image stays untouched in composer during retry.
  expect(staged).toEqual([imgB])

  // 3. Second attempt also fails; switching to another thread and sending text doesn't wipe t1.
  expect(store.consumeForSend("t2", "看看大盘", () => [])).toEqual([])
  expect(store.armRetry("t1", "请分析这张图片")).toBe(true)
  expect(store.consumeForSend("t1", "请分析这张图片", takeStaged)).toEqual([imgA])

  // 4. Once the retried turn succeeds, stored payloads are released.
  store.clearThread("t1")
  expect(store.armRetry("t1", "请分析这张图片")).toBe(false)

  // 5. Sending a new text-only message without arming retry clears stale failed images.
  expect(store.consumeForSend("t1", "分析截图", () => [imgA])).toEqual([imgA])
  expect(store.consumeForSend("t1", "换成纯文字问法", () => [])).toEqual([])
  expect(store.armRetry("t1", "分析截图")).toBe(false)
})
