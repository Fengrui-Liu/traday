import { describe, expect, test } from "vitest"
import { syncAppLocale } from "../src/lib/i18n"
import {
  createStreamReconciler,
  formatCompactTokens,
  formatToolFailureReason,
  hasOpenUILang,
  type LivePlan,
  type SlashCommandInfo,
  type StreamEvent,
  type UsageSnapshot,
} from "../src/features/assistant/liveStream"
import {
  buildSlashReplacement,
  extractSlashQuery,
  filterSlashCommands,
  MAX_IMAGE_BYTES,
  validateImageCandidate,
} from "../src/features/assistant/ComposerTools"

describe("createStreamReconciler", () => {
  test("streams incremental deltas immediately and deduplicates identical final text", () => {
    const emitted: StreamEvent[] = []
    const push = createStreamReconciler({
      runId: "run-1",
      emit: (e) => emitted.push(e),
    })

    push({ type: "model_delta", item: "m1", delta: "今天" })
    push({ type: "model_delta", item: "m1", delta: " NVDA 走势偏强。" })
    push({ type: "TEXT_MESSAGE_START", messageId: "run-1", role: "assistant" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-1", delta: "今天 NVDA 走势偏强。" })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-1" })
    push({ type: "RUN_FINISHED", runId: "run-1" } as StreamEvent)

    expect(emitted).toEqual([
      { type: "TEXT_MESSAGE_START", messageId: "run-1-1", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-1-1", delta: "今天" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-1-1", delta: " NVDA 走势偏强。" },
      { type: "TEXT_MESSAGE_END", messageId: "run-1-1" },
      { type: "RUN_FINISHED", runId: "run-1" },
    ])
  })

  test("handles multi-segment commentary -> tool -> final answer without errors or duplicates", () => {
    const emitted: StreamEvent[] = []
    const thoughts: string[] = []
    const push = createStreamReconciler({
      runId: "run-2",
      emit: (e) => emitted.push(e),
      onReasoning: (d) => thoughts.push(d),
    })

    push({ type: "reasoning_delta", delta: "先拉取 IBKR 持仓" })
    push({ type: "model_delta", item: "seg-1", delta: "我先查询你的持仓…" })
    push({ type: "TOOL_CALL_START", toolCallId: "tc-1", toolCallName: "ibkr · get_positions" })
    push({ type: "TOOL_CALL_ARGS", toolCallId: "tc-1", delta: "{}" })
    push({ type: "TOOL_CALL_END", toolCallId: "tc-1" })
    push({ type: "TOOL_CALL_RESULT", toolCallId: "tc-1", messageId: "tc-1-res", content: "{}" })
    push({ type: "model_delta", item: "seg-2", delta: "同步完成，共 10 只标的。" })
    // Trimmed/whitespace-normalized final answer must not fail or duplicate.
    push({ type: "TEXT_MESSAGE_START", messageId: "run-2", role: "assistant" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-2", delta: " 同步完成，共 10 只标的。 " })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-2" })
    push({ type: "RUN_FINISHED", runId: "run-2" } as StreamEvent)

    expect(thoughts).toEqual(["先拉取 IBKR 持仓"])
    expect(emitted).toEqual([
      { type: "TEXT_MESSAGE_START", messageId: "run-2-1", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-2-1", delta: "我先查询你的持仓…" },
      { type: "TEXT_MESSAGE_END", messageId: "run-2-1" },
      { type: "TOOL_CALL_START", toolCallId: "tc-1", toolCallName: "ibkr · get_positions" },
      { type: "TOOL_CALL_ARGS", toolCallId: "tc-1", delta: "{}" },
      { type: "TOOL_CALL_END", toolCallId: "tc-1" },
      { type: "TOOL_CALL_RESULT", toolCallId: "tc-1", messageId: "tc-1-res", content: "{}" },
      { type: "TEXT_MESSAGE_START", messageId: "run-2-2", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-2-2", delta: "同步完成，共 10 只标的。" },
      { type: "TEXT_MESSAGE_END", messageId: "run-2-2" },
      { type: "RUN_FINISHED", runId: "run-2" },
    ])
  })

  test("appends unseen suffix when final text extends streamed prefix", () => {
    const emitted: StreamEvent[] = []
    const push = createStreamReconciler({
      runId: "run-3",
      emit: (e) => emitted.push(e),
    })

    push({ type: "model_delta", item: "a", delta: "第一句。" })
    push({ type: "TEXT_MESSAGE_START", messageId: "run-3", role: "assistant" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-3", delta: "第一句。补充尾句。" })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-3" })

    expect(emitted).toEqual([
      { type: "TEXT_MESSAGE_START", messageId: "run-3-1", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-3-1", delta: "第一句。" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-3-1", delta: "补充尾句。" },
      { type: "TEXT_MESSAGE_END", messageId: "run-3-1" },
    ])
  })

  test("switches cleanly to a new segment when provider changes item id mid-stream", () => {
    const emitted: StreamEvent[] = []
    const push = createStreamReconciler({
      runId: "run-4",
      emit: (e) => emitted.push(e),
    })

    push({ type: "model_delta", item: "commentary-1", delta: "正在整理图表…" })
    push({ type: "model_delta", item: "final-2", delta: "图表已就绪。" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-4", delta: "图表已就绪。" })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-4" })

    expect(emitted).toEqual([
      { type: "TEXT_MESSAGE_START", messageId: "run-4-1", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-4-1", delta: "正在整理图表…" },
      { type: "TEXT_MESSAGE_END", messageId: "run-4-1" },
      { type: "TEXT_MESSAGE_START", messageId: "run-4-2", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-4-2", delta: "图表已就绪。" },
      { type: "TEXT_MESSAGE_END", messageId: "run-4-2" },
    ])
  })

  test("does not duplicate pre-tool prose when turn finishes with a tool call", () => {
    const emitted: StreamEvent[] = []
    const push = createStreamReconciler({
      runId: "run-5",
      emit: (e) => emitted.push(e),
    })

    push({ type: "model_delta", item: "seg-1", delta: "已为你生成预览。" })
    push({ type: "TOOL_CALL_START", toolCallId: "tp", toolCallName: "traday_present" })
    push({ type: "TOOL_CALL_END", toolCallId: "tp" })
    push({ type: "TOOL_CALL_RESULT", toolCallId: "tp", messageId: "tp-res", content: "{}" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-5", delta: "已为你生成预览。" })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-5" })

    expect(emitted.filter((e) => e.type === "TEXT_MESSAGE_CONTENT")).toHaveLength(1)
  })

  test("localizes RUN_ERROR keys and parameterized payloads in the active locale", () => {
    const httpErr = JSON.stringify({
      key: "error.httpStatus",
      params: { status: "429 Too Many Requests" },
    })

    syncAppLocale("zh-CN")
    const zhEvents: StreamEvent[] = []
    const pushZh = createStreamReconciler({
      runId: "run-err-zh",
      emit: (e) => zhEvents.push(e),
    })
    pushZh({ type: "RUN_ERROR", message: httpErr })
    expect(zhEvents).toEqual([{ type: "RUN_ERROR", message: "兼容接口返回 HTTP 429 Too Many Requests" }])

    syncAppLocale("en")
    const enEvents: StreamEvent[] = []
    const pushEn = createStreamReconciler({
      runId: "run-err-en",
      emit: (e) => enEvents.push(e),
    })
    pushEn({ type: "RUN_ERROR", message: "error.timeout" })
    expect(enEvents).toEqual([
      { type: "RUN_ERROR", message: "The model timed out. Check the service and try again." },
    ])
    syncAppLocale("zh-CN")
  })

  test("supports non-streaming fallback when no model_delta preceded final text", () => {
    const emitted: StreamEvent[] = []
    const push = createStreamReconciler({
      runId: "run-6",
      emit: (e) => emitted.push(e),
    })

    push({ type: "TEXT_MESSAGE_START", messageId: "run-6", role: "assistant" })
    push({ type: "TEXT_MESSAGE_CONTENT", messageId: "run-6", delta: "直接返回正文" })
    push({ type: "TEXT_MESSAGE_END", messageId: "run-6" })

    expect(emitted).toEqual([
      { type: "TEXT_MESSAGE_START", messageId: "run-6-1", role: "assistant" },
      { type: "TEXT_MESSAGE_CONTENT", messageId: "run-6-1", delta: "直接返回正文" },
      { type: "TEXT_MESSAGE_END", messageId: "run-6-1" },
    ])
  })

  test("detects OpenUI Lang syntax accurately", () => {
    expect(hasOpenUILang("普通中文回复")).toBe(false)
    expect(hasOpenUILang("root = Dashboard([])")).toBe(true)
    expect(hasOpenUILang("```openui-lang\nroot = Col([])\n```")).toBe(true)
  })

  test("routes plan, usage, and available_commands without leaking into AG-UI stream", () => {
    const emitted: StreamEvent[] = []
    const plans: LivePlan[] = []
    const removed: string[] = []
    const usages: UsageSnapshot[] = []
    const cmdUpdates: Array<{ provider: string; commands: SlashCommandInfo[] }> = []

    const push = createStreamReconciler({
      runId: "run-7",
      emit: (e) => emitted.push(e),
      onPlanUpdate: (p) => plans.push(p),
      onPlanRemoved: (id) => removed.push(id),
      onUsage: (u) => usages.push(u),
      onAvailableCommands: (provider, commands) => cmdUpdates.push({ provider, commands }),
    })

    push({
      type: "available_commands",
      provider: "antigravity",
      commands: [{ name: "compact", description: "Compact session" }],
    })
    push({
      type: "plan_update",
      planId: "p1",
      kind: "items",
      entries: [{ content: "拉取持仓", status: "in_progress", priority: "high" }],
    })
    push({ type: "plan_update", planId: "p2", kind: "markdown", content: "- step" })
    push({ type: "plan_removed", planId: "p2" })
    push({
      type: "usage_update",
      used: 18_200,
      size: 1_048_576,
      cost: { amount: 0.03, currency: "USD" },
    })
    push({ type: "session_info", title: "IBKR 持仓分析" })
    push({ type: "model_delta", item: "m1", delta: "已完成。" })
    push({ type: "RUN_FINISHED", runId: "run-7" } as StreamEvent)

    expect(plans).toHaveLength(2)
    expect(removed).toEqual(["p2"])
    expect(usages).toEqual([{ used: 18_200, size: 1_048_576, cost: { amount: 0.03, currency: "USD" } }])
    expect(cmdUpdates).toEqual([
      { provider: "antigravity", commands: [{ name: "compact", description: "Compact session" }] },
    ])
    expect(emitted.map((e) => e.type)).toEqual([
      "TEXT_MESSAGE_START",
      "TEXT_MESSAGE_CONTENT",
      "TEXT_MESSAGE_END",
      "RUN_FINISHED",
    ])
  })

  test("formats compact token counts readably", () => {
    expect(formatCompactTokens(0)).toBe("0")
    expect(formatCompactTokens(842)).toBe("842")
    expect(formatCompactTokens(12_400)).toBe("12.4k")
    expect(formatCompactTokens(200_000)).toBe("200k")
    expect(formatCompactTokens(1_048_576)).toBe("1.0M")
  })

  test("extracts and localizes structured tool failure reasons", () => {
    expect(
      formatToolFailureReason("finnhub.missingKey", JSON.stringify({ error: "finnhub.missingKey" })),
    ).toContain("FINNHUB_API_KEY")
    expect(
      formatToolFailureReason(
        "sec.cooldown",
        JSON.stringify({ error: "sec.cooldown", retryAfterSeconds: 420 }),
      ),
    ).toContain("7")
    expect(
      formatToolFailureReason(
        "sec.cooldown",
        JSON.stringify({ error: "sec.cooldown", retryAfterSeconds: 45 }),
      ),
    ).toContain("45")
    expect(formatToolFailureReason(undefined, JSON.stringify({ error: "sec.undeclared" }))).toContain(
      "TRADAY_SEC_USER_AGENT",
    )
    expect(formatToolFailureReason("{}", "{}")).toBeNull()
    expect(formatToolFailureReason(undefined, undefined)).toBeNull()
  })
})

describe("ComposerTools helpers", () => {
  const cmds: SlashCommandInfo[] = [
    { name: "compact", description: "Compact conversation context" },
    { name: "plan", description: "Create step-by-step plan" },
    { name: "usage", description: "Show token quota" },
    { name: "browser", description: "Open browser workflow" },
  ]

  test("extracts slash command query only on first token without newlines", () => {
    expect(extractSlashQuery("/", 1)).toBe("")
    expect(extractSlashQuery("/co", 3)).toBe("co")
    expect(extractSlashQuery("/compact now", 12)).toBeNull()
    expect(extractSlashQuery("/com now", 4)).toBe("com")
    expect(extractSlashQuery("hello /plan", 11)).toBeNull()
    expect(extractSlashQuery("/plan\nline2", 5)).toBeNull()
  })

  test("ranks prefix matches before substring and description matches", () => {
    expect(filterSlashCommands(cmds, "p").map((c) => c.name)).toEqual(["plan", "compact", "browser"])
    expect(filterSlashCommands(cmds, "quota").map((c) => c.name)).toEqual(["usage"])
  })

  test("replaces leading slash token while preserving trailing arguments", () => {
    expect(buildSlashReplacement("/co", "compact")).toEqual({
      nextValue: "/compact ",
      nextCaret: 9,
    })
    expect(buildSlashReplacement("/pl focus NVDA", "plan")).toEqual({
      nextValue: "/plan focus NVDA",
      nextCaret: 6,
    })
  })

  test("validates image type, size, count, and cumulative budget", () => {
    expect(validateImageCandidate({ type: "image/png", size: 1024 }, 0, 0)).toBeNull()
    expect(validateImageCandidate({ type: "image/svg+xml", size: 1024 }, 0, 0)).toBe("type")
    expect(validateImageCandidate({ type: "image/png", size: MAX_IMAGE_BYTES + 1 }, 0, 0)).toBe("size")
    expect(validateImageCandidate({ type: "image/png", size: 1024 }, 4, 4096)).toBe("count")
    expect(validateImageCandidate({ type: "image/png", size: 4 * 1024 * 1024 }, 2, 9 * 1024 * 1024)).toBe(
      "total",
    )
  })
})
