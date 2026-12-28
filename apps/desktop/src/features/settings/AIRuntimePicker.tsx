import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import { AlertCircle, CheckCircle2, Loader2, RotateCw } from "lucide-react"
import { testConnection } from "../../lib/ipc"
import { AIRuntimeSetupModal } from "./AIRuntimeSetupModal"
import type { PreferencesState } from "./preferences"
import { RuntimeMark } from "./RuntimeMark"
import {
  RUNTIMES,
  activeRuntimeId,
  runtimeActionLabel,
  runtimeCopy,
  runtimeStatus,
  type InlineFeedback,
  type RuntimeId,
  type RuntimeSpec,
} from "./runtime"

export function AIRuntimePicker({
  settings,
  notify,
}: {
  settings: PreferencesState
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const { provider, providers, patch, refresh, applyProviders } = settings
  const active = activeRuntimeId(provider, providers)
  const [testingId, setTestingId] = useState<RuntimeId | null>(null)
  const [scanning, setScanning] = useState(false)
  const [feedback, setFeedback] = useState<InlineFeedback>(null)
  const [setupRuntime, setSetupRuntime] = useState<RuntimeSpec | null>(null)

  async function handleRefresh() {
    if (scanning || testingId) return
    setScanning(true)
    try {
      await refresh()
      notify(t("ai.refreshedToast"))
    } catch (error) {
      setFeedback({ kind: "err", message: String(error) })
    } finally {
      setScanning(false)
    }
  }

  async function handleSelect(runtime: RuntimeSpec) {
    if (testingId || scanning) return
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

  function renderButton(runtime: RuntimeSpec) {
    const status = runtimeStatus(runtime, providers)
    const copy = runtimeCopy(runtime.id)
    const isDefault = active === runtime.id
    const isTesting = testingId === runtime.id
    const label = runtimeActionLabel(runtime, active, status.ready, isTesting)
    return (
      <button
        type="button"
        className={`ai-pill-btn${isDefault ? " is-default" : ""}`}
        disabled={testingId !== null || scanning}
        title={status.detail ?? copy.notes}
        aria-label={`${copy.title}, ${label}`}
        onClick={() => void handleSelect(runtime)}
      >
        {isTesting && <Loader2 size={13} className="ai-spin" />}
        <span>{label}</span>
      </button>
    )
  }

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
              <div className="ai-picker-cell ai-picker-head" key={runtime.id} role="columnheader">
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
            <div className="ai-picker-cell ai-picker-datum" key={runtime.id} role="cell">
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
                className="ai-picker-cell ai-picker-method"
                key={runtime.id}
                role="cell"
                title={status.detail}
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
          <div className="ai-picker-label" role="rowheader" aria-hidden="true" />
          {RUNTIMES.map((runtime) => (
            <div className="ai-picker-cell ai-picker-action" key={runtime.id} role="cell">
              {renderButton(runtime)}
            </div>
          ))}
        </div>
      </div>

      {/* Compact responsive list (narrow panes < 680px) */}
      <div className="ai-picker-compact" aria-label={t("ai.compactAria")}>
        {RUNTIMES.map((runtime) => {
          const status = runtimeStatus(runtime, providers)
          const copy = runtimeCopy(runtime.id)
          const isDefault = active === runtime.id
          return (
            <div className="ai-compact-row" key={runtime.id}>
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
                </div>
              </div>
              <div className="ai-compact-action">{renderButton(runtime)}</div>
            </div>
          )
        })}
      </div>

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
          onClick={() => void handleRefresh()}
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
