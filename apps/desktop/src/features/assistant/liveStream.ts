import { useSyncExternalStore } from "react"
import type { SlashCommandInfo } from "../../lib/ipc/generated"
import { localizeIpcMessage } from "../../lib/ipc/invoke"
import { tr } from "../../lib/i18n"

export type { SlashCommandInfo }

type PlanEntryStatus = "pending" | "in_progress" | "completed"
type PlanEntryPriority = "high" | "medium" | "low"

type PlanEntry = {
  content: string
  status: PlanEntryStatus
  priority: PlanEntryPriority
}

export type LivePlan =
  { id: string; kind: "items"; entries: PlanEntry[] } | { id: string; kind: "markdown"; content: string }

export type UsageSnapshot = {
  used: number
  size: number
  cost?: { amount: number; currency: string }
}

export type StreamEvent = {
  type: string
  toolCallId?: string
  toolCallName?: string
  delta?: string
  item?: string
  messageId?: string
  role?: string
  content?: string
  message?: string
  isError?: boolean
  error?: string
  planId?: string
  kind?: "items" | "markdown"
  entries?: PlanEntry[]
  used?: number
  size?: number
  cost?: { amount: number; currency: string }
  provider?: string
  commands?: SlashCommandInfo[]
  title?: string
}

const MAX_REASONING_CHARS = 16_000
const EMPTY_PLANS: LivePlan[] = []
const EMPTY_COMMANDS: SlashCommandInfo[] = []

const reasoningByThread = new Map<string, string>()
const plansByThread = new Map<string, LivePlan[]>()
const usageByThread = new Map<string, UsageSnapshot>()
const commandsByProvider = new Map<string, SlashCommandInfo[]>()
const listeners = new Set<() => void>()

function notify() {
  for (const listener of listeners) listener()
}

function subscribe(onStoreChange: () => void) {
  listeners.add(onStoreChange)
  return () => {
    listeners.delete(onStoreChange)
  }
}

export function appendLiveReasoning(threadKey: string, delta: string) {
  if (!delta) return
  const prev = reasoningByThread.get(threadKey) ?? ""
  const next =
    prev.length + delta.length > MAX_REASONING_CHARS
      ? (prev + delta).slice(-MAX_REASONING_CHARS)
      : prev + delta
  reasoningByThread.set(threadKey, next)
  notify()
}

export function clearLiveReasoning(threadKey: string) {
  if (!reasoningByThread.has(threadKey)) return
  reasoningByThread.delete(threadKey)
  notify()
}

export function useLiveReasoning(threadKey: string | null | undefined): string {
  const key = threadKey || "__pending__"
  return useSyncExternalStore(
    subscribe,
    () => reasoningByThread.get(key) ?? reasoningByThread.get("__pending__") ?? "",
    () => "",
  )
}

export function upsertLivePlan(threadKey: string, plan: LivePlan) {
  const prev = plansByThread.get(threadKey) ?? EMPTY_PLANS
  const idx = prev.findIndex((p) => p.id === plan.id)
  const next = idx >= 0 ? [...prev.slice(0, idx), plan, ...prev.slice(idx + 1)] : [...prev, plan]
  plansByThread.set(threadKey, next)
  notify()
}

export function removeLivePlan(threadKey: string, planId: string) {
  const prev = plansByThread.get(threadKey)
  if (!prev) return
  const next = prev.filter((p) => p.id !== planId)
  if (next.length === prev.length) return
  if (next.length === 0) plansByThread.delete(threadKey)
  else plansByThread.set(threadKey, next)
  notify()
}

export function clearLivePlans(threadKey: string) {
  if (!plansByThread.has(threadKey)) return
  plansByThread.delete(threadKey)
  notify()
}

export function useLivePlans(threadKey: string | null | undefined): LivePlan[] {
  const key = threadKey || "__pending__"
  return useSyncExternalStore(
    subscribe,
    () => plansByThread.get(key) ?? plansByThread.get("__pending__") ?? EMPTY_PLANS,
    () => EMPTY_PLANS,
  )
}

export function setLiveUsage(threadKey: string, usage: UsageSnapshot) {
  if (usage.size <= 0) return
  const prev = usageByThread.get(threadKey)
  if (
    prev &&
    prev.used === usage.used &&
    prev.size === usage.size &&
    prev.cost?.amount === usage.cost?.amount &&
    prev.cost?.currency === usage.cost?.currency
  ) {
    return
  }
  usageByThread.set(threadKey, usage)
  notify()
}

export function useLiveUsage(threadKey: string | null | undefined): UsageSnapshot | null {
  const key = threadKey || "__pending__"
  return useSyncExternalStore(
    subscribe,
    () => usageByThread.get(key) ?? null,
    () => null,
  )
}

export function setProviderCommands(provider: string, commands: SlashCommandInfo[]) {
  if (!provider) return
  commandsByProvider.set(provider, commands)
  notify()
}

export function useProviderCommands(provider: string): SlashCommandInfo[] {
  return useSyncExternalStore(
    subscribe,
    () => commandsByProvider.get(provider) ?? EMPTY_COMMANDS,
    () => EMPTY_COMMANDS,
  )
}

export function formatCompactTokens(tokens: number): string {
  if (!Number.isFinite(tokens) || tokens < 0) return "0"
  if (tokens >= 1_000_000) {
    const val = tokens / 1_000_000
    return `${val >= 10 || Number.isInteger(val) ? Math.round(val) : val.toFixed(1)}M`
  }
  if (tokens >= 1_000) {
    const val = tokens / 1_000
    return `${val >= 100 || Number.isInteger(val) ? Math.round(val) : val.toFixed(1)}k`
  }
  return String(Math.round(tokens))
}

/** Matches OpenUI's own `hasLangSyntax` check so LiveStream never duplicates GenUI output. */
export function hasOpenUILang(content: string | undefined | null): boolean {
  return Boolean(content && (content.includes("```openui-lang") || /(^|\n)\s*root\s*=/.test(content)))
}

const MAX_TOOL_ERROR_CHARS = 160

function parseToolErrorPayload(raw: string | undefined): { code?: string; retryAfterSeconds?: number } {
  const trimmed = raw?.trim()
  if (!trimmed || !trimmed.startsWith("{")) return {}
  try {
    const parsed: unknown = JSON.parse(trimmed)
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {}
    const obj = parsed as Record<string, unknown>
    const code = typeof obj.error === "string" && obj.error.trim() ? obj.error.trim() : undefined
    const retryAfterSeconds =
      typeof obj.retryAfterSeconds === "number" &&
      Number.isFinite(obj.retryAfterSeconds) &&
      obj.retryAfterSeconds > 0
        ? obj.retryAfterSeconds
        : undefined
    return { code, retryAfterSeconds }
  } catch {
    return {}
  }
}

/**
 * Extracts and localizes a concise, user-facing failure reason from a failed
 * tool activity's `errorText` and/or JSON `result` receipt.
 */
export function formatToolFailureReason(errorText?: string, result?: string): string | null {
  const fromResult = parseToolErrorPayload(result)
  const fromError = parseToolErrorPayload(errorText)
  const retryAfterSeconds = fromResult.retryAfterSeconds ?? fromError.retryAfterSeconds
  const raw = fromResult.code ?? fromError.code ?? (typeof errorText === "string" ? errorText.trim() : "")
  if (!raw || raw === "{}" || raw === "null") return null

  if ((raw === "sec.cooldown" || raw === "sec.rateLimited") && retryAfterSeconds !== undefined) {
    return retryAfterSeconds >= 60
      ? tr("sec.cooldownWaitMinutes", { minutes: Math.ceil(retryAfterSeconds / 60) })
      : tr("sec.cooldownWaitSeconds", { seconds: Math.ceil(retryAfterSeconds) })
  }

  const localized = localizeIpcMessage(raw).replace(/\s+/g, " ").trim()
  if (!localized) return null
  return localized.length > MAX_TOOL_ERROR_CHARS
    ? `${localized.slice(0, MAX_TOOL_ERROR_CHARS - 1).trimEnd()}…`
    : localized
}

type ReconcilerHooks = {
  runId: string
  emit: (event: StreamEvent) => void
  onReasoning?: (delta: string) => void
  onPlanUpdate?: (plan: LivePlan) => void
  onPlanRemoved?: (planId: string) => void
  onUsage?: (usage: UsageSnapshot) => void
  onAvailableCommands?: (provider: string, commands: SlashCommandInfo[]) => void
  onToolCallStart?: (event: StreamEvent) => void
  transformToolResult?: (event: StreamEvent) => StreamEvent | null
  onTerminal?: (event: StreamEvent) => void
}

/**
 * Reconciles incremental `model_delta` / `reasoning_delta` / ACP metadata events from Rust
 * providers with final AG-UI `TEXT_MESSAGE_*`, `TOOL_CALL_*`, and `RUN_*` events:
 * - Every prose delta streams immediately as `TEXT_MESSAGE_CONTENT` (zero buffering).
 * - Item transitions and tool calls open clean new assistant segments so pre-tool
 *   commentary and post-tool answers never collide or drop chunks.
 * - Final text is deduplicated against streamed deltas (including whitespace-trimmed
 *   equivalents) so providers never trigger duplicate text or mid-stream errors.
 */
export function createStreamReconciler(hooks: ReconcilerHooks) {
  let segmentSeq = 0
  let activeMessageId: string | null = null
  let activeItem: string | undefined
  let streamedInSegment = ""
  let lastClosedSegment = ""
  let streamedAny = false

  const closeActiveText = () => {
    if (!activeMessageId) return
    hooks.emit({ type: "TEXT_MESSAGE_END", messageId: activeMessageId })
    if (streamedInSegment) lastClosedSegment = streamedInSegment
    activeMessageId = null
    activeItem = undefined
    streamedInSegment = ""
  }

  const openTextSegment = () => {
    segmentSeq += 1
    activeMessageId = `${hooks.runId}-${segmentSeq}`
    hooks.emit({ type: "TEXT_MESSAGE_START", messageId: activeMessageId, role: "assistant" })
    return activeMessageId
  }

  return function push(event: StreamEvent) {
    if (event.type === "reasoning_delta") {
      if (event.delta) hooks.onReasoning?.(event.delta)
      return
    }

    if (event.type === "plan_update") {
      const id = event.planId || "default"
      if (event.kind === "markdown" && typeof event.content === "string") {
        hooks.onPlanUpdate?.({ id, kind: "markdown", content: event.content })
      } else if (Array.isArray(event.entries)) {
        hooks.onPlanUpdate?.({ id, kind: "items", entries: event.entries })
      }
      return
    }

    if (event.type === "plan_removed") {
      if (event.planId) hooks.onPlanRemoved?.(event.planId)
      return
    }

    if (event.type === "usage_update") {
      if (typeof event.used === "number" && typeof event.size === "number" && event.size > 0) {
        hooks.onUsage?.({ used: event.used, size: event.size, cost: event.cost })
      }
      return
    }

    if (event.type === "available_commands") {
      if (event.provider && Array.isArray(event.commands)) {
        hooks.onAvailableCommands?.(event.provider, event.commands)
      }
      return
    }

    if (event.type === "session_info") {
      return
    }

    if (event.type === "model_delta") {
      const delta = event.delta ?? ""
      if (!delta) return
      if (
        activeMessageId &&
        event.item !== undefined &&
        activeItem !== undefined &&
        event.item !== activeItem
      ) {
        closeActiveText()
      }
      activeItem = event.item
      const messageId = activeMessageId ?? openTextSegment()
      streamedInSegment += delta
      streamedAny = true
      hooks.emit({ type: "TEXT_MESSAGE_CONTENT", messageId, delta })
      return
    }

    if (event.type === "TOOL_CALL_START") {
      hooks.onToolCallStart?.(event)
      closeActiveText()
      hooks.emit(event)
      return
    }

    if (event.type === "TEXT_MESSAGE_START") {
      // Wait for TEXT_MESSAGE_CONTENT before opening a fresh segment so empty shells are avoided.
      return
    }

    if (event.type === "TEXT_MESSAGE_CONTENT") {
      const finalText = event.delta ?? ""
      if (!finalText) return
      if (activeMessageId && streamedInSegment) {
        if (finalText === streamedInSegment || finalText.trim() === streamedInSegment.trim()) {
          return
        }
        if (finalText.startsWith(streamedInSegment)) {
          const tail = finalText.slice(streamedInSegment.length)
          if (tail) {
            streamedInSegment = finalText
            hooks.emit({ type: "TEXT_MESSAGE_CONTENT", messageId: activeMessageId, delta: tail })
          }
          return
        }
        if (streamedInSegment.includes(finalText.trim())) {
          return
        }
        closeActiveText()
      } else if (
        streamedAny &&
        lastClosedSegment &&
        (finalText === lastClosedSegment || finalText.trim() === lastClosedSegment.trim())
      ) {
        return
      }
      const messageId = openTextSegment()
      streamedInSegment = finalText
      streamedAny = true
      hooks.emit({ type: "TEXT_MESSAGE_CONTENT", messageId, delta: finalText })
      return
    }

    if (event.type === "TEXT_MESSAGE_END") {
      closeActiveText()
      return
    }

    if (event.type === "TOOL_CALL_RESULT") {
      const next = hooks.transformToolResult ? hooks.transformToolResult(event) : event
      if (!next) return
      hooks.emit(next)
      return
    }

    if (event.type === "RUN_FINISHED" || event.type === "RUN_ERROR") {
      closeActiveText()
      const next =
        event.type === "RUN_ERROR" && typeof event.message === "string"
          ? { ...event, message: localizeIpcMessage(event.message) }
          : event
      hooks.emit(next)
      hooks.onTerminal?.(next)
      return
    }

    hooks.emit(event)
  }
}
