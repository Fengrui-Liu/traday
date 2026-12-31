import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@openuidev/react-ui"
import {
  AlertCircle,
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  RefreshCw,
  RotateCw,
  ShieldCheck,
  Terminal,
} from "lucide-react"
import { openExternalUrl, type DetectedBrokerage } from "../../lib/ipc"
import { Modal } from "../../components/Modal"
import { BrokerMark } from "./BrokerMark"
import {
  brokerDisplayName,
  brokerMarketsLabel,
  brokerStatusLabel,
  formatBrokerageDetail,
  protocolLabelFor,
  type BrokerSpec,
  type BrokerSyncRequest,
} from "./brokerages"
import { runtimeCopy, type CliRuntimeId } from "./runtime"

export function BrokerageSetupModal({
  cliId,
  spec,
  detected,
  cliInstalled,
  onClose,
  onRefresh,
  onSyncBrokerage,
  notify,
}: {
  cliId: CliRuntimeId
  spec: BrokerSpec | null
  detected: DetectedBrokerage | null
  cliInstalled: boolean
  onClose: () => void
  onRefresh: () => Promise<void>
  onSyncBrokerage?: (req: BrokerSyncRequest) => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const [copiedKey, setCopiedKey] = useState<"setup" | "login" | null>(null)
  const [scanning, setScanning] = useState(false)

  const cliTitle = runtimeCopy(cliId).title
  const brokerId = spec?.id ?? detected?.brokerId ?? "custom:broker"
  const brokerName = brokerDisplayName(brokerId, detected?.serverName)
  const markets = brokerMarketsLabel(brokerId, false)
  const protocol = protocolLabelFor(cliId, spec, detected?.connectionType)
  const setup = spec?.setupByCli[cliId] ?? null

  async function copyText(text: string, which: "setup" | "login") {
    try {
      await navigator.clipboard.writeText(text)
      setCopiedKey(which)
      notify(which === "login" ? t("broker.copiedLoginCmd") : t("broker.copiedSetupCmd"))
      window.setTimeout(() => {
        setCopiedKey((prev) => (prev === which ? null : prev))
      }, 1800)
    } catch (error) {
      notify(String(error))
    }
  }

  async function handleRecheck() {
    if (scanning) return
    setScanning(true)
    try {
      await onRefresh()
      notify(t("broker.refreshedToast"))
    } catch (error) {
      notify(String(error))
    } finally {
      setScanning(false)
    }
  }

  return (
    <Modal title={t("broker.modal.title", { broker: brokerName, cli: cliTitle })} close={onClose}>
      <div className="ai-setup-body broker-modal-body">
        <div className="ai-setup-head">
          <BrokerMark id={brokerId} size={42} variant="vivid" status={detected?.status} />
          <div className="broker-modal-head-text">
            <div className="ai-setup-title">{brokerName}</div>
            <div className="ai-setup-sub">
              {cliTitle} · {protocol} · {markets}
            </div>
          </div>
        </div>

        {detected && (
          <div className={`broker-modal-status is-${detected.status}`} role="status">
            {detected.status === "connected" || detected.status === "configured" ? (
              <CheckCircle2 size={15} />
            ) : (
              <AlertCircle size={15} />
            )}
            <div className="broker-modal-status-copy">
              <strong>
                {brokerStatusLabel(detected.status)}
                {" · "}
                <code>{detected.serverName}</code>
              </strong>
              <span>{formatBrokerageDetail(detected)}</span>
            </div>
            {detected.status === "needs_auth" && detected.authUrl && (
              <Button
                size="small"
                iconRight={<ExternalLink size={12} />}
                onClick={() => void openExternalUrl(detected.authUrl!).catch((e) => notify(String(e)))}
              >
                {t("broker.action.authorize")}
              </Button>
            )}
            {detected.status === "needs_auth" && !detected.authUrl && detected.loginCommand && (
              <Button
                size="small"
                iconLeft={copiedKey === "login" ? <Check size={12} /> : <Copy size={12} />}
                onClick={() => void copyText(detected.loginCommand!, "login")}
              >
                {copiedKey === "login" ? t("broker.copiedShort") : t("broker.action.copyLogin")}
              </Button>
            )}
          </div>
        )}

        {!cliInstalled && (
          <div className="ai-feedback ai-feedback--err" role="status">
            <AlertCircle size={15} />
            <span>{t("broker.modal.cliMissing", { cli: cliTitle })}</span>
          </div>
        )}

        <div className="broker-safety-note">
          <ShieldCheck size={14} aria-hidden="true" />
          <span>{t("broker.modal.safetyNote")}</span>
        </div>

        {setup && (
          <div className="ai-cli-box">
            <div className="broker-cli-box-head">
              <div className="ai-cli-box-label">
                <Terminal size={13} />
                <span>{t(setup.commandLabelKey)}</span>
              </div>
              <button
                type="button"
                className="broker-copy-btn"
                onClick={() => void copyText(setup.snippet, "setup")}
              >
                {copiedKey === "setup" ? <Check size={12} /> : <Copy size={12} />}
                <span>{copiedKey === "setup" ? t("broker.copiedShort") : t("broker.copy")}</span>
              </button>
            </div>
            <pre className="broker-snippet">
              <code>{setup.snippet}</code>
            </pre>
            {setup.noteKey && <p className="ai-cli-hint">{t(setup.noteKey)}</p>}
            {spec?.prereqKey && <p className="ai-cli-hint">{t(spec.prereqKey)}</p>}
            {cliId === "antigravity" && <p className="ai-cli-hint">{t("broker.setup.agyPathHint")}</p>}
          </div>
        )}

        {!setup && detected && (
          <p className="ai-setup-desc">
            {t("broker.modal.customDetectedDesc", { cli: cliTitle, name: detected.serverName })}
          </p>
        )}

        <div className="ai-setup-actions">
          <div className="ai-setup-links">
            {spec && (
              <button
                type="button"
                className="ai-inline-link"
                onClick={() => void openExternalUrl(spec.docsUrl).catch((e) => notify(String(e)))}
              >
                <ExternalLink size={12} />
                <span>{t("broker.modal.openDocs")}</span>
              </button>
            )}
          </div>
          <div className="ai-setup-right">
            <Button size="small" variant="tertiary" onClick={onClose}>
              {t("common.close")}
            </Button>
            <Button
              size="small"
              variant="secondary"
              disabled={scanning}
              iconLeft={<RotateCw size={12} className={scanning ? "ai-spin" : undefined} />}
              onClick={() => void handleRecheck()}
            >
              {scanning ? t("ai.setup.scanning") : t("ai.setup.recheck")}
            </Button>
            {cliInstalled &&
              onSyncBrokerage &&
              detected &&
              (detected.status === "connected" || detected.status === "configured") && (
                <Button
                  size="small"
                  iconLeft={<RefreshCw size={12} />}
                  onClick={() => {
                    onClose()
                    onSyncBrokerage({
                      cliId,
                      brokerId,
                      brokerName,
                      serverName: detected.serverName,
                      connectionType: detected.connectionType,
                    })
                  }}
                >
                  {t("broker.action.syncNow")}
                </Button>
              )}
          </div>
        </div>
      </div>
    </Modal>
  )
}
