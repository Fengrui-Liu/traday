import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { createPortal } from "react-dom"
import { useTranslation } from "react-i18next"
import { useThread, useThreadList, type AssistantMessage } from "@openuidev/react-headless"
import {
  toolLabel,
  useToolLabels,
  type TimelineStep,
  type ToolActivity,
  type ToolCallTimelineComponent,
} from "@openuidev/react-ui"
import {
  AlertCircle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Circle,
  ListTodo,
  Loader2,
  Sparkles,
} from "lucide-react"
import { assistantComponents } from "./ArtifactCards"
import {
  formatCompactTokens,
  formatToolFailureReason,
  hasOpenUILang,
  useLivePlans,
  useLiveReasoning,
  useLiveUsage,
  type LivePlan,
} from "./liveStream"

function isActivityRunning(status: ToolActivity["status"]) {
  return status === "streaming" || status === "executing"
}

function LivePlanCard({ plan }: { plan: LivePlan }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(true)
  const completed = plan.kind === "items" ? plan.entries.filter((e) => e.status === "completed").length : 0
  const total = plan.kind === "items" ? plan.entries.length : 0

  if (plan.kind === "items" && total === 0) return null
  if (plan.kind === "markdown" && !plan.content.trim()) return null

  return (
    <div className={`traday-live-plan${open ? " is-open" : ""}`}>
      <button
        type="button"
        className="traday-live-plan__toggle"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="traday-live-plan__lead">
          <ListTodo size={13} className="traday-live-plan__icon" />
          <span>{t("chat.planTitle")}</span>
          {plan.kind === "items" && (
            <span className="traday-live-plan__count">
              {t("chat.planProgress", { done: completed, total })}
            </span>
          )}
        </span>
        {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </button>
      {open &&
        (plan.kind === "items" ? (
          <ul className="traday-live-plan__list">
            {plan.entries.map((entry, idx) => (
              <li
                key={`${idx}-${entry.content}`}
                className={`traday-live-plan__item is-${entry.status}${entry.priority === "high" ? " is-high" : ""}`}
              >
                <span className="traday-live-plan__status" aria-hidden="true">
                  {entry.status === "completed" ? (
                    <CheckCircle2 size={13} className="traday-steps__ok-icon" />
                  ) : entry.status === "in_progress" ? (
                    <Loader2 size={13} className="traday-steps__spinner" />
                  ) : (
                    <Circle size={12} />
                  )}
                </span>
                <span className="traday-live-plan__text">{entry.content}</span>
              </li>
            ))}
          </ul>
        ) : (
          <div className="traday-live-plan__markdown">
            <assistantComponents.AssistantMessage message={{ content: plan.content }} />
          </div>
        ))}
    </div>
  )
}

/**
 * Compact context-window usage pill rendered in the ThreadHeader once the provider
 * reports live `usage_update` metrics (`used` / `size`, optional `cost`).
 */
export function ThreadUsageBadge() {
  const { t } = useTranslation()
  const threadId = useThreadList((s) => s.selectedThreadId)
  const usage = useLiveUsage(threadId)

  if (!usage || usage.size <= 0) return null
  const pct = Math.min(100, Math.round((usage.used / usage.size) * 100))
  const level = pct >= 90 ? " is-high" : pct >= 75 ? " is-warn" : ""
  const usedLabel = formatCompactTokens(usage.used)
  const sizeLabel = formatCompactTokens(usage.size)
  const costText =
    usage.cost && Number.isFinite(usage.cost.amount)
      ? ` · ${usage.cost.currency === "USD" ? "$" : `${usage.cost.currency} `}${usage.cost.amount.toFixed(usage.cost.amount < 0.01 ? 4 : 2)}`
      : ""
  const tooltip = t("chat.contextUsageTitle", {
    used: usage.used.toLocaleString(),
    size: usage.size.toLocaleString(),
    pct,
    cost: costText,
  })

  return (
    <span className={`traday-usage-pill${level}`} title={tooltip} aria-label={tooltip}>
      <span className="traday-usage-pill__bar" aria-hidden="true">
        <span
          className="traday-usage-pill__fill"
          style={{ width: `${Math.max(pct, usage.used > 0 ? 4 : 0)}%` }}
        />
      </span>
      <span className="traday-usage-pill__text">
        {usedLabel} / {sizeLabel}
      </span>
    </span>
  )
}

/**
 * Renders live streaming reasoning, execution plans, and assistant Markdown directly
 * inside `.openui-agent-thread-messages` while a turn is running.
 *
 * OpenUI's `InterleavedTurn` withholds plain-text assistant replies (`answer = null`)
 * until `RUN_FINISHED` when the message doesn't contain OpenUI Lang syntax. Mounting
 * this portal during `isRunning` streams every token immediately with zero duplication
 * and hands off seamlessly to the settled `AssistantMessage` when the turn ends.
 */
export function LiveStreamPortal() {
  const { t } = useTranslation()
  const messages = useThread((s) => s.messages)
  const isRunning = useThread((s) => s.isRunning)
  const threadId = useThreadList((s) => s.selectedThreadId)
  const reasoning = useLiveReasoning(threadId)
  const plans = useLivePlans(threadId)

  const anchor = useRef<HTMLSpanElement>(null)
  const [container, setContainer] = useState<HTMLElement | null>(null)
  const [thoughtOpen, setThoughtOpen] = useState(true)
  const thoughtBoxRef = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    const panel = anchor.current?.closest(".openui-agent-thread-chat-panel")
    setContainer(panel?.querySelector<HTMLElement>(".openui-agent-thread-messages") ?? null)
  }, [isRunning, threadId, messages.length])

  const liveTrailing = useMemo(() => {
    if (!isRunning || messages.length === 0) return null
    let lastUserIdx = -1
    for (let i = messages.length - 1; i >= 0; i--) {
      if (messages[i].role === "user") {
        lastUserIdx = i
        break
      }
    }
    const turnAssistants = messages
      .slice(lastUserIdx + 1)
      .filter((m): m is AssistantMessage => m.role === "assistant")
      .filter(
        (m) => (typeof m.content === "string" && m.content.length > 0) || (m.toolCalls?.length ?? 0) > 0,
      )
    const last = turnAssistants.at(-1)
    if (!last) return null
    const hasTools = (last.toolCalls?.length ?? 0) > 0
    const content = typeof last.content === "string" ? last.content : ""
    if (hasTools || !content || hasOpenUILang(content)) return null
    return { ...last, content, toolCalls: [] }
  }, [isRunning, messages])

  const hasLiveProse = Boolean(liveTrailing)
  const hasReasoning = Boolean(isRunning && reasoning.trim())
  const hasPlans = isRunning && plans.length > 0

  // Keep reasoning expanded while thinking before prose begins; collapse once answer flows.
  useEffect(() => {
    if (!isRunning) {
      setThoughtOpen(true)
    } else if (hasLiveProse) {
      setThoughtOpen(false)
    }
  }, [isRunning, hasLiveProse])

  useLayoutEffect(() => {
    if (!thoughtOpen || !thoughtBoxRef.current) return
    thoughtBoxRef.current.scrollTop = thoughtBoxRef.current.scrollHeight
  }, [reasoning, thoughtOpen])

  if (!isRunning || (!hasLiveProse && !hasReasoning && !hasPlans)) {
    return <span hidden ref={anchor} />
  }

  const content = (
    <>
      {hasReasoning && (
        <div className={`traday-live-thought${thoughtOpen ? " is-open" : ""}`}>
          <button
            type="button"
            className="traday-live-thought__toggle"
            aria-expanded={thoughtOpen}
            onClick={() => setThoughtOpen((open) => !open)}
          >
            <Sparkles size={13} className="traday-live-thought__icon" />
            <span>{hasLiveProse ? t("chat.thinkingDone") : t("chat.thinking")}</span>
            {thoughtOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          </button>
          {thoughtOpen && (
            <div ref={thoughtBoxRef} className="traday-live-thought__body">
              {reasoning}
            </div>
          )}
        </div>
      )}
      {hasPlans && plans.map((plan) => <LivePlanCard key={plan.id} plan={plan} />)}
      {liveTrailing && (
        <div className="openui-agent-thread-message-assistant traday-live-stream" aria-live="polite">
          <div className="openui-agent-thread-message-assistant__content">
            <assistantComponents.AssistantMessage message={liveTrailing} />
            <span className="traday-live-cursor" aria-hidden="true" />
          </div>
        </div>
      )}
    </>
  )

  return (
    <>
      <span hidden ref={anchor} />
      {container ? createPortal(content, container) : null}
    </>
  )
}

/**
 * Localized, live-visible tool and pre-tool commentary timeline.
 * While a turn is running, shows active tools & intermediate commentary inline
 * (excluding the trailing answer text already streamed by `LiveStreamPortal`).
 * Once settled, collapses into a compact expandable summary.
 */
export const TradayToolCallTimeline: ToolCallTimelineComponent = ({ activities, steps, isLast = false }) => {
  const { t } = useTranslation()
  const isThreadRunning = useThread((s) => s.isRunning)
  const labels = useToolLabels()
  const live = isLast && isThreadRunning

  const rawSteps: TimelineStep[] = useMemo(
    () => steps ?? activities.map((activity) => ({ type: "activity" as const, activity })),
    [steps, activities],
  )

  // When live, the very last trailing prose step (after all tools) is already streamed
  // directly by `LiveStreamPortal`, so keep only pre-tool commentary + tool calls here.
  const visibleSteps = useMemo(() => {
    if (!live || rawSteps.length === 0) return rawSteps
    const tail = rawSteps[rawSteps.length - 1]
    return tail?.type === "text" ? rawSteps.slice(0, -1) : rawSteps
  }, [rawSteps, live])

  const [expanded, setExpanded] = useState(live)
  const prevLive = useRef(live)
  useEffect(() => {
    if (live && !prevLive.current) setExpanded(true)
    else if (!live && prevLive.current) setExpanded(false)
    prevLive.current = live
  }, [live])

  if (activities.length === 0 || visibleSteps.length === 0) return null

  const runningActivity = activities.find((a) => isActivityRunning(a.status))
  const failedCount = activities.filter((a) => a.status === "error").length
  const totalTools = activities.length

  const summaryLabel = live
    ? runningActivity
      ? (runningActivity.statusMessage ?? toolLabel(runningActivity.status, runningActivity.toolName, labels))
      : t("chat.stepsWorking", { count: totalTools })
    : failedCount > 0
      ? t("chat.stepsFailed", { count: totalTools, failed: failedCount })
      : t("chat.stepsDone", { count: totalTools })

  return (
    <div
      className={`traday-steps openui-behind-the-scenes${
        live ? " is-live openui-behind-the-scenes--working" : " is-settled openui-behind-the-scenes--settled"
      }`}
    >
      <button
        type="button"
        className="traday-steps__toggle openui-behind-the-scenes__toggle"
        aria-expanded={expanded}
        onClick={() => setExpanded((open) => !open)}
      >
        <span className="traday-steps__lead">
          {live ? (
            <Loader2 size={13} className="traday-steps__spinner" />
          ) : failedCount > 0 ? (
            <AlertCircle size={13} className="traday-steps__err-icon" />
          ) : (
            <Check size={13} className="traday-steps__ok-icon" />
          )}
          <span className="traday-steps__summary">{summaryLabel}</span>
        </span>
        {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </button>
      {expanded && (
        <div className="traday-steps__list openui-behind-the-scenes__items">
          {visibleSteps.map((step) => {
            if (step.type === "text") {
              return (
                <div key={step.id} className="traday-steps__note">
                  <assistantComponents.AssistantMessage message={{ content: step.text }} />
                </div>
              )
            }
            const failureReason =
              step.activity.status === "error"
                ? formatToolFailureReason(step.activity.errorText, step.activity.result)
                : null
            return (
              <div key={step.activity.id} className={`traday-steps__item is-${step.activity.status}`}>
                <span className="traday-steps__dot" aria-hidden="true">
                  {isActivityRunning(step.activity.status) ? (
                    <Loader2 size={12} className="traday-steps__spinner" />
                  ) : step.activity.status === "error" ? (
                    <AlertCircle size={12} className="traday-steps__err-icon" />
                  ) : (
                    <Check size={12} className="traday-steps__ok-icon" />
                  )}
                </span>
                <span className="traday-steps__body">
                  <span className="traday-steps__label openui-tool-call__name">
                    {step.activity.statusMessage ??
                      toolLabel(step.activity.status, step.activity.toolName, labels)}
                  </span>
                  {failureReason && (
                    <span className="traday-steps__reason" title={failureReason}>
                      {failureReason}
                    </span>
                  )}
                </span>
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
