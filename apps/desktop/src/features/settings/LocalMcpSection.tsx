import { useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input } from "@openuidev/react-ui"
import { Check, Copy, Play, ShieldCheck, Square } from "lucide-react"
import {
  localMcpClientConfig,
  localMcpStatus,
  startLocalMcp,
  stopLocalMcp,
  type LocalMcpClientKind,
  type LocalMcpStatus,
} from "../../lib/ipc"
import { localizeIpcMessage } from "../../lib/ipc/invoke"

const CLIENTS: ReadonlyArray<{ id: LocalMcpClientKind; labelKey: string }> = [
  { id: "claude", labelKey: "settings.localMcp.clientClaude" },
  { id: "codex", labelKey: "settings.localMcp.clientCodex" },
  { id: "cursor", labelKey: "settings.localMcp.clientCursor" },
  { id: "http", labelKey: "settings.localMcp.clientHttp" },
]

export function LocalMcpSection({ epoch, notify }: { epoch?: number; notify: (message: string) => void }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const [status, setStatus] = useState<LocalMcpStatus>({
    running: false,
    url: null,
    port: null,
    readOnly: true,
    toolCount: 0,
    toolNames: [],
  })
  const [portInput, setPortInput] = useState("")
  const [busy, setBusy] = useState(false)
  const [copiedClient, setCopiedClient] = useState<LocalMcpClientKind | null>(null)
  const [error, setError] = useState("")

  useEffect(() => {
    let active = true
    const refresh = () => {
      void localMcpStatus()
        .then((res) => {
          if (active) setStatus(res)
        })
        .catch(() => {})
    }
    refresh()
    window.addEventListener("focus", refresh)
    return () => {
      active = false
      window.removeEventListener("focus", refresh)
    }
  }, [epoch])

  async function handleStart() {
    setError("")
    const trimmed = portInput.trim()
    let parsedPort: number | undefined
    if (trimmed) {
      const n = Number(trimmed)
      if (!Number.isInteger(n) || n < 1024 || n > 65535) {
        setError(t("settings.localMcp.portInvalid"))
        return
      }
      parsedPort = n
    }
    setBusy(true)
    try {
      const next = await startLocalMcp(parsedPort)
      setStatus(next)
      notify(t("settings.localMcp.startedToast", { port: next.port ?? 0 }))
    } catch (e) {
      setError(typeof e === "string" ? localizeIpcMessage(e) : String(e))
    } finally {
      setBusy(false)
    }
  }

  async function handleStop() {
    setError("")
    setBusy(true)
    try {
      const next = await stopLocalMcp()
      setStatus(next)
      setCopiedClient(null)
      notify(t("settings.localMcp.stoppedToast"))
    } catch (e) {
      setError(typeof e === "string" ? localizeIpcMessage(e) : String(e))
    } finally {
      setBusy(false)
    }
  }

  async function copyConfig(client: LocalMcpClientKind) {
    setError("")
    try {
      // Rust copies the config directly to the macOS clipboard so the ephemeral
      // Bearer token never crosses IPC into WebView JS state or DOM.
      await localMcpClientConfig(client)
      setCopiedClient(client)
      notify(t("settings.localMcp.copiedToast", { client: t(`settings.localMcp.client.${client}` as never) }))
      setTimeout(() => {
        setCopiedClient((prev) => (prev === client ? null : prev))
      }, 2200)
    } catch (e) {
      setError(typeof e === "string" ? localizeIpcMessage(e) : String(e))
    }
  }

  return (
    <details
      className="settings-sub-card local-mcp-card"
      open={open || status.running}
      onToggle={(e) => setOpen(e.currentTarget.open)}
    >
      <summary className="settings-sub-summary">
        <span className="local-mcp-head-title">
          <strong>{t("settings.localMcp.title")}</strong>
          <span className="jm-pill is-pine">
            <ShieldCheck size={11} /> {t("settings.localMcp.readOnlyBadge")}
          </span>
        </span>
        <span className={`settings-status-pill${status.running ? " is-ready" : ""}`}>
          {status.running && <span className="ai-dot is-ready" aria-hidden="true" />}
          <span>
            {status.running && status.port
              ? t("settings.localMcp.runningStatus", { port: status.port })
              : t("settings.localMcp.stoppedStatus")}
          </span>
        </span>
      </summary>

      <div className="local-mcp-body">
        <p className="secondary">{t("settings.localMcp.desc")}</p>

        <div className="local-mcp-controls">
          <Input
            type="number"
            min={1024}
            max={65535}
            step={1}
            disabled={busy || status.running}
            aria-label={t("settings.localMcp.portLabel")}
            placeholder={t("settings.localMcp.portPlaceholder")}
            value={portInput}
            onChange={(e) => setPortInput(e.target.value)}
          />
          {status.running ? (
            <Button
              size="small"
              variant="secondary"
              disabled={busy}
              iconLeft={<Square size={12} />}
              onClick={() => void handleStop()}
            >
              {t("settings.localMcp.stopBtn")}
            </Button>
          ) : (
            <Button
              size="small"
              disabled={busy}
              iconLeft={<Play size={12} />}
              onClick={() => void handleStart()}
            >
              {t("settings.localMcp.startBtn")}
            </Button>
          )}
        </div>

        {status.running && status.url && (
          <div className="local-mcp-live">
            <div className="local-mcp-endpoint">
              <code>{status.url}</code>
              <span className="secondary">
                Authorization: Bearer •••••••• ·{" "}
                {t("settings.localMcp.toolCount", { count: status.toolCount })}
              </span>
            </div>
            <div className="local-mcp-copy-row">
              {CLIENTS.map((c) => (
                <Button
                  key={c.id}
                  size="small"
                  variant="secondary"
                  iconLeft={copiedClient === c.id ? <Check size={12} /> : <Copy size={12} />}
                  onClick={() => void copyConfig(c.id)}
                >
                  {t(c.labelKey as never)}
                </Button>
              ))}
            </div>
          </div>
        )}

        <p className="local-mcp-security">{t("settings.localMcp.securityNote")}</p>

        {error && (
          <p className="notice" role="alert">
            {error}
          </p>
        )}
      </div>
    </details>
  )
}
