import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input } from "@openuidev/react-ui"
import { AlertCircle, CheckCircle2, ExternalLink, Terminal } from "lucide-react"
import {
  editConnection,
  openExternalUrl,
  saveHttpConnection,
  testConnection,
  type HttpConnectionInput,
  type ProvidersSnapshot,
} from "../../lib/ipc"
import { Modal } from "../../components/Modal"
import {
  cliDetection,
  runtimeCopy,
  type CliRuntimeId,
  type InlineFeedback,
  type RuntimeSpec,
} from "./runtime"
import { RuntimeMark } from "./RuntimeMark"

const LOCAL_PRESETS = [
  {
    id: "ollama",
    label: "Ollama",
    endpoint: "http://127.0.0.1:11434/v1",
    modelPlaceholderKey: "ai.setup.ollamaPlaceholder",
    guideUrl: "https://docs.ollama.com/api/openai-compatibility",
  },
  {
    id: "lmstudio",
    label: "LM Studio",
    endpoint: "http://127.0.0.1:1234/v1",
    modelPlaceholderKey: "ai.setup.lmstudioPlaceholder",
    guideUrl: "https://lmstudio.ai/docs/developer/openai-compat",
  },
] as const

export function AIRuntimeSetupModal({
  runtime,
  providers,
  isDefault,
  onClose,
  onSaved,
  onRefresh,
  onSetDefaultCli,
  notify,
}: {
  runtime: RuntimeSpec
  providers: ProvidersSnapshot
  isDefault: boolean
  onClose: () => void
  onSaved: (next: ProvidersSnapshot, makeDefault: boolean) => void
  onRefresh: () => Promise<ProvidersSnapshot>
  onSetDefaultCli: (providerId: CliRuntimeId, title: string) => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const copy = runtimeCopy(runtime.id)
  const existingHttp = providers.http
  const isLocal = runtime.id === "local"
  const matchingHttp = existingHttp && Boolean(existingHttp.local) === isLocal ? existingHttp : null

  const initialPreset = matchingHttp?.baseUrl?.includes(":1234") ? "lmstudio" : "ollama"
  const [localService, setLocalService] = useState<"ollama" | "lmstudio">(initialPreset)
  const [baseUrl, setBaseUrl] = useState(
    matchingHttp?.baseUrl ?? (isLocal ? LOCAL_PRESETS[0].endpoint : "https://openrouter.ai/api/v1"),
  )
  const [model, setModel] = useState(matchingHttp?.model ?? "")
  const [busy, setBusy] = useState<"test" | "save" | "scan" | null>(null)
  const [result, setResult] = useState<InlineFeedback>(null)

  const currentPreset = LOCAL_PRESETS.find((p) => p.id === localService) ?? LOCAL_PRESETS[0]
  const keyConfigured = matchingHttp?.hasKey && matchingHttp.baseUrl === baseUrl.trim().replace(/\/+$/, "")

  function buildInput(): HttpConnectionInput {
    return {
      baseUrl: baseUrl.trim(),
      model: model.trim(),
      localOnly: isLocal,
    }
  }

  async function handleTestHttp() {
    setBusy("test")
    setResult(null)
    try {
      const res = await testConnection("http", buildInput())
      setResult({ kind: "ok", message: res.message })
    } catch (error) {
      setResult({ kind: "err", message: String(error) })
    } finally {
      setBusy(null)
    }
  }

  async function handleSaveHttp(makeDefault: boolean) {
    setBusy("save")
    setResult(null)
    try {
      const next = await saveHttpConnection(buildInput())
      onSaved(next, makeDefault)
    } catch (error) {
      setResult({ kind: "err", message: String(error) })
      setBusy(null)
    }
  }

  async function handleScanCli() {
    if (!runtime.isCLI) return
    setBusy("scan")
    setResult(null)
    try {
      const next = await onRefresh()
      const detected = cliDetection(runtime.id as CliRuntimeId, next)
      if (detected.ready) {
        setResult({
          kind: "ok",
          message: t("ai.setup.cliFound", {
            title: copy.title,
            path: detected.path ? ` (${detected.path})` : "",
          }),
        })
      } else {
        setResult({
          kind: "err",
          message: t("ai.setup.cliNotFound", { method: copy.method.replace(/^调用\s*/, "") }),
        })
      }
    } catch (error) {
      setResult({ kind: "err", message: String(error) })
    } finally {
      setBusy(null)
    }
  }

  if (runtime.isCLI) {
    const cliId = runtime.id as CliRuntimeId
    const cliReady = cliDetection(cliId, providers).ready
    return (
      <Modal title={t("ai.setup.cliModalTitle", { title: copy.title })} close={onClose}>
        <div className="ai-setup-body">
          <div className="ai-setup-head">
            <RuntimeMark id={runtime.id} size={36} />
            <div>
              <div className="ai-setup-title">{copy.title}</div>
              <div className="ai-setup-sub">
                {copy.method} · {copy.subscription}
              </div>
            </div>
          </div>

          <p className="ai-setup-desc">{copy.notes}</p>

          <div className="ai-cli-box">
            <div className="ai-cli-box-label">
              <Terminal size={13} />
              <span>{t("ai.setup.terminalInstall")}</span>
            </div>
            <code>{copy.installHint}</code>
            <p className="ai-cli-hint">{t("ai.setup.cliPathHint")}</p>
          </div>

          {result && (
            <div className={`ai-feedback ai-feedback--${result.kind}`} role="status">
              {result.kind === "ok" ? <CheckCircle2 size={15} /> : <AlertCircle size={15} />}
              <span>{result.message}</span>
            </div>
          )}

          <div className="ai-setup-links">
            <button
              type="button"
              className="ai-inline-link"
              onClick={() => void openExternalUrl(runtime.guideUrl).catch((e) => notify(String(e)))}
            >
              {t("ai.setup.openDocs")}
            </button>
          </div>

          <div className="ai-setup-actions">
            <Button size="small" variant="tertiary" onClick={onClose}>
              {t("common.close")}
            </Button>
            <div className="ai-setup-right">
              <Button
                size="small"
                variant="secondary"
                disabled={busy !== null}
                onClick={() => void handleScanCli()}
              >
                {busy === "scan" ? t("ai.setup.scanning") : t("ai.setup.recheck")}
              </Button>
              {cliReady && (
                <button
                  type="button"
                  className="ai-primary-btn"
                  onClick={() => onSetDefaultCli(cliId, copy.title)}
                >
                  {t("ai.setDefault")}
                </button>
              )}
            </div>
          </div>
        </div>
      </Modal>
    )
  }

  return (
    <Modal title={t("ai.setup.httpModalTitle", { title: copy.title })} close={onClose}>
      <div className="ai-setup-body">
        <div className="ai-setup-head">
          <RuntimeMark id={runtime.id} size={36} />
          <div>
            <div className="ai-setup-title">{copy.title}</div>
            <div className="ai-setup-sub">
              {copy.method} · {copy.subscription}
            </div>
          </div>
        </div>

        {isLocal && (
          <div className="ai-preset-row" role="group" aria-label={t("ai.setup.localServiceGroup")}>
            {LOCAL_PRESETS.map((preset) => (
              <button
                type="button"
                key={preset.id}
                className={`ai-preset-btn${localService === preset.id ? " is-active" : ""}`}
                onClick={() => {
                  setLocalService(preset.id)
                  setBaseUrl(preset.endpoint)
                  setResult(null)
                }}
              >
                {preset.label}
              </button>
            ))}
          </div>
        )}

        <div className="ai-setup-fields">
          <label className="ai-field">
            <span>{t("ai.setup.endpointLabel")}</span>
            <Input
              aria-label={t("ai.setup.endpointLabel")}
              placeholder={isLocal ? currentPreset.endpoint : "https://openrouter.ai/api/v1"}
              value={baseUrl}
              onChange={(e) => {
                setBaseUrl(e.target.value)
                setResult(null)
              }}
            />
          </label>
          <label className="ai-field">
            <span>{t("ai.setup.modelIdLabel")}</span>
            <Input
              aria-label={t("ai.setup.modelIdLabel")}
              placeholder={
                isLocal ? t(currentPreset.modelPlaceholderKey) : t("ai.setup.modelPlaceholderRemote")
              }
              value={model}
              onChange={(e) => {
                setModel(e.target.value)
                setResult(null)
              }}
            />
          </label>
        </div>

        <p className="ai-setup-note">
          {!isLocal && `${keyConfigured ? t("ai.setup.keyConfigured") : t("ai.setup.envNote")} `}
          {t("ai.setup.testNote")}
        </p>

        <div className="ai-setup-links">
          {!isLocal && (
            <>
              <button
                type="button"
                className="ai-inline-link"
                onClick={() => void editConnection().catch((e) => notify(String(e)))}
              >
                <ExternalLink size={12} />
                <span>{t("ai.setup.openEnv")}</span>
              </button>
              <span className="ai-link-sep" aria-hidden="true">
                ·
              </span>
            </>
          )}
          <button
            type="button"
            className="ai-inline-link"
            onClick={() =>
              void openExternalUrl(isLocal ? currentPreset.guideUrl : runtime.guideUrl).catch((e) =>
                notify(String(e)),
              )
            }
          >
            <span>
              {isLocal
                ? t("ai.setup.openPresetDocs", { label: currentPreset.label })
                : t("ai.setup.openRouterDocs")}
            </span>
          </button>
        </div>

        {result && (
          <div className={`ai-feedback ai-feedback--${result.kind}`} role="status">
            {result.kind === "ok" ? <CheckCircle2 size={15} /> : <AlertCircle size={15} />}
            <span>{result.message}</span>
          </div>
        )}

        <div className="ai-setup-actions">
          <Button size="small" variant="tertiary" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <div className="ai-setup-right">
            <Button
              size="small"
              variant="secondary"
              disabled={busy !== null || !baseUrl.trim() || !model.trim()}
              onClick={() => void handleTestHttp()}
            >
              {busy === "test" ? t("ai.setup.testing") : t("ai.testConnection")}
            </Button>
            {!isDefault && (
              <Button
                size="small"
                variant="secondary"
                disabled={busy !== null || !baseUrl.trim() || !model.trim()}
                onClick={() => void handleSaveHttp(false)}
              >
                {t("common.save")}
              </Button>
            )}
            <button
              type="button"
              className="ai-primary-btn"
              disabled={busy !== null || !baseUrl.trim() || !model.trim()}
              onClick={() => void handleSaveHttp(true)}
            >
              {busy === "save"
                ? t("ai.setup.saving")
                : isDefault
                  ? t("ai.setup.saveConfig")
                  : t("ai.setup.saveAndDefault")}
            </button>
          </div>
        </div>
      </div>
    </Modal>
  )
}
