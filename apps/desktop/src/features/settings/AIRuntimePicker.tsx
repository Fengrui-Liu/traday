import { useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { AlertCircle, CheckCircle2, Loader2, RotateCw } from "lucide-react"
import { testConnection } from "../../lib/ipc"
import { AIRuntimeSetupModal } from "./AIRuntimeSetupModal"
import { BrokerageStrip } from "./BrokerageStrip"
import {
  formatBrokerCaption,
  summarizeCliBrokerages,
  useCliBrokerages,
  type BrokerSyncRequest,
} from "./brokerages"
import type { PreferencesState } from "./preferences"
import { RuntimeMark } from "./RuntimeMark"
import {
  RUNTIMES,
  activeRuntimeId,
  runtimeActionLabel,
  runtimeCopy,
  runtimeStatus,
  type CliRuntimeId,
  type InlineFeedback,
  type RuntimeId,
  type RuntimeSpec,
} from "./runtime"

function isCliRuntime(id: RuntimeId | null): id is CliRuntimeId {
  return id === "codex" || id === "claude" || id === "antigravity"
}

export function AIRuntimePicker({
  settings,
  onSyncBrokerage,
  notify,
  visible = true,
}: {
  settings: PreferencesState
  onSyncBrokerage?: (req: BrokerSyncRequest) => void
  notify: (message: string) => void
  visible?: boolean
}) {
  const { t } = useTranslation()
  const { provider, providers, patch, refresh, applyProviders } = settings
  const active = activeRuntimeId(provider, providers)
  const [testingId, setTestingId] = useState<RuntimeId | null>(null)
  const [scanning, setScanning] = useState(false)
  const [feedback, setFeedback] = useState<InlineFeedback>(null)
  const [setupRuntime, setSetupRuntime] = useState<RuntimeSpec | null>(null)
  const [hoveredUnconfigured, setHoveredUnconfigured] = useState<RuntimeId | null>(null)
  const [inspectedCli, setInspectedCli] = useState<CliRuntimeId>(() =>
    isCliRuntime(active) ? active : "codex",
  )

  const brokerages = useCliBrokerages(visible)

  useEffect(() => {
    if (isCliRuntime(active)) setInspectedCli(active)
  }, [active])

  async function handleRefreshAll() {
    if (scanning || testingId) return
    setScanning(true)
    try {
      await Promise.all([refresh(), brokerages.reload(true)])
      notify(t("ai.refreshedToast"))
    } catch (error) {
      setFeedback({ kind: "err", message: String(error) })
    } finally {
      setScanning(false)
    }
  }

  async function handleRefreshBrokerages() {
    if (brokerages.loading) return
    const snap = await brokerages.reload(true)
    if (snap) notify(t("broker.refreshedToast"))
  }

  async function handleSelect(runtime: RuntimeSpec) {
    if (testingId || scanning) return
    if (runtime.isCLI) setInspectedCli(runtime.id as CliRuntimeId)
    const status = runtimeStatus(runtime, providers)
    if (!runtime.isCLI || !status.ready) {
      setSetupRuntime(runtime)
      return
    }
    const copy = runtimeCopy(runtime.id)
    setTestingId(runtime.id)
    setFeedback(null)
    try {
      const result = await testConnection(runtime.providerId)
      if (active !== runtime.id) {
        patch({ provider: runtime.providerId })
        setFeedback({
          kind: "ok",
          message: t("ai.setDefaultOk", { title: copy.title, message: result.message }),
        })
      } else {
        setFeedback({
          kind: "ok",
          message: t("ai.connectedOk", { title: copy.title, message: result.message }),
        })
      }
    } catch (error) {
      setFeedback({
        kind: "err",
        message: t("ai.connectFailed", { title: copy.title, error: String(error) }),
      })
      void refresh().catch(() => {})
    } finally {
      setTestingId(null)
    }
  }

  function renderCliBrokerCaption(runtime: RuntimeSpec) {
    if (!runtime.isCLI) return <span className="ai-broker-caption is-na">—</span>
    const cliId = runtime.id as CliRuntimeId
    const isLinked = inspectedCli === cliId
    const report = brokerages.snapshot?.[cliId]
    const summary = report ? summarizeCliBrokerages(cliId, report) : null
    const text = summary
      ? formatBrokerCaption(summary)
      : brokerages.loading
        ? t("broker.scanningShort")
        : t("broker.noneShort")

    return (
      <button
        type="button"
        className={`ai-broker-caption${isLinked ? " is-linked" : ""}${summary && summary.totalConfigured > 0 ? " has-items" : ""}`}
        aria-pressed={isLinked}
        onClick={(e) => {
          e.stopPropagation()
          setInspectedCli(cliId)
        }}
      >
        {summary && summary.connected > 0 && (
          <span className="broker-mini-dot is-connected" aria-hidden="true" />
        )}
        {summary && summary.connected === 0 && summary.needsAuth > 0 && (
          <span className="broker-mini-dot is-needs_auth" aria-hidden="true" />
        )}
        <span>{text}</span>
      </button>
    )
  }

  function renderButton(runtime: RuntimeSpec) {
    const status = runtimeStatus(runtime, providers)
    const copy = runtimeCopy(runtime.id)
    const isDefault = active === runtime.id
    const isTesting = testingId === runtime.id
    const label = runtimeActionLabel(runtime, active, status.ready, isTesting)
    return (
      <button
        type="button"
        className={`ai-pill-btn${isDefault ? " is-default" : ""}${!status.ready ? " is-unconfigured" : ""}`}
        disabled={testingId !== null || scanning}
        title={status.detail ?? copy.notes}
        aria-label={`${copy.title}, ${label}`}
        onClick={(e) => {
          e.stopPropagation()
          void handleSelect(runtime)
        }}
      >
        {isTesting && <Loader2 size={13} className="ai-spin" />}
        <span>{label}</span>
      </button>
    )
  }

  function columnProps(runtime: RuntimeSpec, extra: string, edge?: "top" | "bottom") {
    const ready = runtimeStatus(runtime, providers).ready
    const isLinked = runtime.isCLI && inspectedCli === runtime.id
    const isWake = !ready && hoveredUnconfigured === runtime.id
    const className = [
      "ai-picker-cell",
      extra,
      runtime.isCLI ? "is-cli-col" : "",
      isLinked ? "is-linked" : "",
      isLinked && edge === "top" ? "is-linked-top" : "",
      isLinked && edge === "bottom" ? "is-linked-bottom" : "",
      !ready ? "is-unconfigured" : "",
      isWake ? "is-wake" : "",
    ]
      .filter(Boolean)
      .join(" ")
    return {
      className,
      onClick: runtime.isCLI ? () => setInspectedCli(runtime.id as CliRuntimeId) : undefined,
      onMouseEnter: ready ? undefined : () => setHoveredUnconfigured(runtime.id),
      onMouseLeave: ready
        ? undefined
        : () => setHoveredUnconfigured((prev) => (prev === runtime.id ? null : prev)),
    }
  }

  const inspectedSpec = RUNTIMES.find((r) => r.id === inspectedCli) ?? RUNTIMES[0]
  const inspectedReady = runtimeStatus(inspectedSpec, providers).ready

  return (
    <section className="ai-picker-card" aria-label={t("ai.pickerAria")}>
      {/* Desktop horizontal comparison table */}
      <div className="ai-picker-table" role="table" aria-label={t("ai.compareAria")}>
        <div className="ai-picker-row ai-picker-row--head" role="row">
          <div className="ai-picker-label" role="columnheader" aria-hidden="true" />
          {RUNTIMES.map((runtime) => {
            const isDefault = active === runtime.id
            const copy = runtimeCopy(runtime.id)
            return (
              <div key={runtime.id} role="columnheader" {...columnProps(runtime, "ai-picker-head", "top")}>
                <RuntimeMark id={runtime.id} size={46} />
                <div className="ai-picker-title">{copy.title}</div>
                <div className="ai-picker-badge-slot">
                  {isDefault && <span className="ai-default-pill">{t("ai.currentDefault")}</span>}
                </div>
              </div>
            )
          })}
        </div>

        <div className="ai-picker-row" role="row">
          <div className="ai-picker-label" role="rowheader">
            {t("ai.subscriptionCol")}
          </div>
          {RUNTIMES.map((runtime) => (
            <div key={runtime.id} role="cell" {...columnProps(runtime, "ai-picker-datum")}>
              {runtimeCopy(runtime.id).subscription}
            </div>
          ))}
        </div>

        <div className="ai-picker-row" role="row">
          <div className="ai-picker-label" role="rowheader">
            {t("ai.methodCol")}
          </div>
          {RUNTIMES.map((runtime) => {
            const status = runtimeStatus(runtime, providers)
            const copy = runtimeCopy(runtime.id)
            return (
              <div
                key={runtime.id}
                role="cell"
                title={status.detail}
                {...columnProps(runtime, "ai-picker-method")}
              >
                <div className="ai-method-name">{copy.method}</div>
                <div className="ai-method-status">
                  <span className={`ai-dot${status.ready ? " is-ready" : ""}`} />
                  <span className="ai-status-text">{status.label}</span>
                </div>
              </div>
            )
          })}
        </div>

        <div className="ai-picker-row ai-picker-row--actions" role="row">
          <div className="ai-picker-label ai-picker-label--broker" role="rowheader">
            <span className="ai-broker-row-label">{t("broker.rowLabel")}</span>
          </div>
          {RUNTIMES.map((runtime) => (
            <div key={runtime.id} role="cell" {...columnProps(runtime, "ai-picker-action", "bottom")}>
              {renderButton(runtime)}
              {renderCliBrokerCaption(runtime)}
            </div>
          ))}
        </div>
      </div>

      {/* Compact responsive list (narrow panes < 780px) */}
      <div className="ai-picker-compact" aria-label={t("ai.compactAria")}>
        {RUNTIMES.map((runtime) => {
          const status = runtimeStatus(runtime, providers)
          const copy = runtimeCopy(runtime.id)
          const isDefault = active === runtime.id
          const isLinked = runtime.isCLI && inspectedCli === runtime.id
          return (
            <div
              className={`ai-compact-row${runtime.isCLI ? " is-cli-col" : ""}${isLinked ? " is-linked" : ""}${!status.ready ? " is-unconfigured" : ""}`}
              key={runtime.id}
              onClick={runtime.isCLI ? () => setInspectedCli(runtime.id as CliRuntimeId) : undefined}
            >
              <RuntimeMark id={runtime.id} size={36} />
              <div className="ai-compact-info">
                <div className="ai-compact-head">
                  <strong>{copy.title}</strong>
                  {isDefault && <span className="ai-default-pill">{t("ai.currentDefault")}</span>}
                </div>
                <div className="ai-compact-sub">
                  {copy.subscription} · {copy.method}
                </div>
                <div className="ai-method-status" title={status.detail}>
                  <span className={`ai-dot${status.ready ? " is-ready" : ""}`} />
                  <span className="ai-status-text">{status.label}</span>
                  {runtime.isCLI && (
                    <>
                      <span aria-hidden="true">·</span>
                      {renderCliBrokerCaption(runtime)}
                    </>
                  )}
                </div>
              </div>
              <div className="ai-compact-action">{renderButton(runtime)}</div>
            </div>
          )
        })}
      </div>

      <BrokerageStrip
        cliId={inspectedCli}
        cliInstalled={inspectedReady}
        report={brokerages.snapshot?.[inspectedCli] ?? null}
        loading={brokerages.loading}
        hasSnapshot={brokerages.snapshot !== null}
        error={brokerages.error}
        onRefresh={handleRefreshBrokerages}
        onOpenCliInstall={() => setSetupRuntime(inspectedSpec)}
        onSyncBrokerage={onSyncBrokerage}
        notify={notify}
      />

      {!provider && settings.models.length > 0 && (
        <div className="ai-feedback ai-feedback--err" role="status">
          <AlertCircle size={15} />
          <span>{t("ai.unavailableBanner")}</span>
        </div>
      )}

      {feedback && (
        <div className={`ai-feedback ai-feedback--${feedback.kind}`} role="status" aria-live="polite">
          {feedback.kind === "ok" ? <CheckCircle2 size={15} /> : <AlertCircle size={15} />}
          <span>{feedback.message}</span>
        </div>
      )}

      <div className="ai-picker-footer">
        <span className="ai-footer-note">{t("ai.footerNote")}</span>
        <Button
          size="small"
          variant="tertiary"
          aria-label={t("ai.recheckAria")}
          disabled={scanning || testingId !== null}
          iconLeft={<RotateCw size={13} className={scanning ? "ai-spin" : undefined} />}
          onClick={() => void handleRefreshAll()}
        >
          {t("ai.recheckLabel")}
        </Button>
      </div>

      {setupRuntime && (
        <AIRuntimeSetupModal
          runtime={setupRuntime}
          providers={providers}
          isDefault={active === setupRuntime.id}
          onClose={() => setSetupRuntime(null)}
          onSaved={(next, makeDefault) => {
            applyProviders(next)
            const title = runtimeCopy(setupRuntime.id).title
            if (makeDefault) {
              patch({ provider: setupRuntime.providerId })
              setFeedback({ kind: "ok", message: t("ai.savedDefault", { title }) })
            } else {
              setFeedback({ kind: "ok", message: t("ai.savedConfig", { title }) })
            }
            setSetupRuntime(null)
          }}
          onRefresh={refresh}
          onSetDefaultCli={(providerId, title) => {
            patch({ provider: providerId })
            setFeedback({ kind: "ok", message: t("ai.setDefaultSimple", { title }) })
            setSetupRuntime(null)
          }}
          notify={notify}
        />
      )}
    </section>
  )
}
