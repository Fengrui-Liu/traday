import { useState, type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { AlertCircle, Copy, ExternalLink, RefreshCw, RotateCw } from "lucide-react"
import { openExternalUrl, type BrokerageStatus, type CliBrokerageReport } from "../../lib/ipc"
import { BrokerMark } from "./BrokerMark"
import { BrokerageSetupModal } from "./BrokerageSetupModal"
import {
  brokerSpecById,
  brokerStatusLabel,
  formatBrokerSummary,
  protocolLabelFor,
  resolveCliBrokerages,
  summarizeCliBrokerages,
  type BrokerSyncRequest,
  type ResolvedConfiguredBrokerage,
} from "./brokerages"
import { RuntimeMark } from "./RuntimeMark"
import { runtimeCopy, type CliRuntimeId } from "./runtime"

function BrokerGalleryItem({
  brokerId,
  variant,
  status,
  name,
  meta,
  fullTitle,
  detail,
  detailTone,
  onInspect,
  action,
}: {
  brokerId: string
  variant: "vivid" | "muted"
  status?: BrokerageStatus
  name: string
  meta: string
  fullTitle: string
  detail: string
  detailTone: string
  onInspect: () => void
  action: ReactNode
}) {
  return (
    <div className={`broker-gallery-item${variant === "muted" ? " is-available" : ""}`} role="listitem">
      <button type="button" className="broker-gallery-identity" title={fullTitle} onClick={onInspect}>
        <BrokerMark id={brokerId} size={46} variant={variant} status={status} />
        <span className="broker-gallery-name">{name}</span>
        <span className="broker-gallery-meta">{meta}</span>
        <span className={`broker-gallery-detail is-${detailTone}`} title={detail}>
          {detail}
        </span>
      </button>
      <div className="broker-gallery-action">{action}</div>
    </div>
  )
}

export function BrokerageStrip({
  cliId,
  cliInstalled,
  report,
  loading,
  hasSnapshot,
  error,
  onRefresh,
  onOpenCliInstall,
  onSyncBrokerage,
  notify,
}: {
  cliId: CliRuntimeId
  cliInstalled: boolean
  report: CliBrokerageReport | null
  loading: boolean
  hasSnapshot: boolean
  error: string | null
  onRefresh: () => Promise<void>
  onOpenCliInstall: () => void
  onSyncBrokerage?: (req: BrokerSyncRequest) => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const [modalTarget, setModalTarget] = useState<{ brokerId: string; serverName?: string } | null>(null)

  const cliTitle = runtimeCopy(cliId).title
  const resolved = resolveCliBrokerages(cliId, report)
  const summary = summarizeCliBrokerages(cliId, report)

  function openDetail(brokerId: string, serverName?: string) {
    setModalTarget({ brokerId, serverName })
  }

  function renderConfiguredAction(item: ResolvedConfiguredBrokerage) {
    const { detected } = item
    const open = () => openDetail(item.brokerId, detected.serverName)

    if (detected.status === "needs_auth") {
      if (detected.authUrl) {
        return (
          <button
            type="button"
            className="broker-cta-btn"
            onClick={() => void openExternalUrl(detected.authUrl!).catch((e) => notify(String(e)))}
          >
            <span>{t("broker.action.authorize")}</span>
            <ExternalLink size={11} />
          </button>
        )
      }
      if (detected.loginCommand) {
        return (
          <button
            type="button"
            className="broker-cta-btn"
            onClick={() =>
              void navigator.clipboard
                .writeText(detected.loginCommand!)
                .then(() => notify(t("broker.copiedLoginCmd")))
                .catch((e) => notify(String(e)))
            }
          >
            <Copy size={11} />
            <span>{t("broker.action.copyLogin")}</span>
          </button>
        )
      }
      return (
        <button type="button" className="broker-cta-btn" onClick={open}>
          <span>{t("broker.action.viewAuth")}</span>
        </button>
      )
    }

    if (
      cliInstalled &&
      onSyncBrokerage &&
      (detected.status === "connected" || detected.status === "configured")
    ) {
      return (
        <button
          type="button"
          className={`broker-pill is-sync is-${detected.status}`}
          title={t("broker.action.syncPortfolioTitle", { broker: item.displayName, cli: cliTitle })}
          onClick={() =>
            onSyncBrokerage({
              cliId,
              brokerId: item.brokerId,
              brokerName: item.displayName,
              serverName: detected.serverName,
              connectionType: detected.connectionType,
            })
          }
        >
          <RefreshCw size={11} aria-hidden="true" />
          <span>{t("broker.action.syncPortfolio")}</span>
        </button>
      )
    }

    const label =
      detected.status === "error" ? t("broker.action.troubleshoot") : brokerStatusLabel(detected.status)
    return (
      <button type="button" className={`broker-pill is-${detected.status}`} onClick={open}>
        <span className="broker-pill-dot" aria-hidden="true" />
        <span>{label}</span>
      </button>
    )
  }

  const activeModalSpec = modalTarget ? brokerSpecById(modalTarget.brokerId) : null
  const activeModalDetected = modalTarget
    ? (report?.items.find(
        (i) =>
          i.brokerId === modalTarget.brokerId &&
          (!modalTarget.serverName || i.serverName === modalTarget.serverName),
      ) ?? null)
    : null

  return (
    <div className="broker-section" aria-label={t("broker.sectionAria", { cli: cliTitle })}>
      <div className="broker-head">
        <div className="broker-head-left">
          <RuntimeMark id={cliId} size={22} />
          <h3 className="broker-head-title">{t("broker.sectionTitle", { cli: cliTitle })}</h3>
          <span className="broker-head-summary">
            {!cliInstalled
              ? t("broker.cliNotInstalledHint")
              : loading && !hasSnapshot
                ? t("broker.scanning")
                : formatBrokerSummary(summary)}
          </span>
          {!cliInstalled && (
            <button type="button" className="ai-inline-link" onClick={onOpenCliInstall}>
              {t("ai.installGuide")}
            </button>
          )}
        </div>
        <div className="broker-head-right">
          <span className="broker-head-note">{t("broker.readOnlyNote")}</span>
          <button
            type="button"
            className="broker-refresh-btn"
            disabled={loading}
            onClick={() => void onRefresh()}
          >
            <RotateCw size={12} className={loading ? "ai-spin" : undefined} />
            <span>{loading ? t("broker.scanningShort") : t("broker.refreshStatus")}</span>
          </button>
        </div>
      </div>

      {error && (
        <div className="ai-feedback ai-feedback--err" role="status">
          <AlertCircle size={14} />
          <span>{error}</span>
        </div>
      )}

      <div className="broker-gallery" role="list">
        {resolved.configured.map((item) => (
          <BrokerGalleryItem
            key={`${item.brokerId}:${item.detected.serverName}`}
            brokerId={item.brokerId}
            variant="vivid"
            status={item.detected.status}
            name={item.displayName}
            meta={`${item.protocolLabel} · ${item.shortMarketsLabel}`}
            fullTitle={`${item.displayName} · ${item.protocolLabel} · ${item.marketsLabel}`}
            detail={item.detailText}
            detailTone={item.detected.status}
            onInspect={() => openDetail(item.brokerId, item.detected.serverName)}
            action={renderConfiguredAction(item)}
          />
        ))}

        {resolved.available.map((spec) => {
          const name = t(spec.nameKey)
          const protocol = protocolLabelFor(cliId, spec)
          return (
            <BrokerGalleryItem
              key={spec.id}
              brokerId={spec.id}
              variant="muted"
              name={name}
              meta={`${protocol} · ${t(spec.shortMarketKey)}`}
              fullTitle={`${name} · ${protocol} · ${t(spec.marketsKey)}`}
              detail={t("ai.notConfigured")}
              detailTone="unconfigured"
              onInspect={() => openDetail(spec.id)}
              action={
                <button type="button" className="broker-pill is-setup" onClick={() => openDetail(spec.id)}>
                  <span>+ {t("broker.setupAction")}</span>
                </button>
              }
            />
          )
        })}
      </div>

      {modalTarget && (
        <BrokerageSetupModal
          cliId={cliId}
          spec={activeModalSpec}
          detected={activeModalDetected}
          cliInstalled={cliInstalled}
          onClose={() => setModalTarget(null)}
          onRefresh={onRefresh}
          onSyncBrokerage={onSyncBrokerage}
          notify={notify}
        />
      )}
    </div>
  )
}
