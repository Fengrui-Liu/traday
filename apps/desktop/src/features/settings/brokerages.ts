import { useCallback, useEffect, useState } from "react"
import { tr, type TranslationKey } from "../../lib/i18n"
import {
  cliBrokerages,
  type BrokerageConnectionType,
  type BrokerageStatus,
  type CliBrokerageReport,
  type CliBrokeragesSnapshot,
  type DetectedBrokerage,
} from "../../lib/ipc"
import type { KnownBrokerId } from "./BrokerMark"
import type { CliRuntimeId } from "./runtime"

export type BrokerProtocolKind = "mcp" | "official_mcp" | "connector" | "opend_mcp"

export type BrokerSyncRequest = {
  cliId: CliRuntimeId
  brokerId: string
  brokerName: string
  serverName: string
  connectionType: BrokerageConnectionType
}

export type BrokerCliSetup = {
  commandLabelKey: TranslationKey
  snippet: string
  noteKey?: TranslationKey
}

export type BrokerSpec = {
  id: KnownBrokerId
  nameKey: TranslationKey
  marketsKey: TranslationKey
  shortMarketKey: TranslationKey
  prereqKey?: TranslationKey
  docsUrl: string
  supportedClis: readonly CliRuntimeId[]
  protocolByCli: Partial<Record<CliRuntimeId, BrokerProtocolKind>>
  setupByCli: Record<CliRuntimeId, BrokerCliSetup>
}

export type ResolvedConfiguredBrokerage = {
  brokerId: string
  spec: BrokerSpec | null
  detected: DetectedBrokerage
  displayName: string
  marketsLabel: string
  shortMarketsLabel: string
  protocolLabel: string
  detailText: string
}

export type ResolvedCliBrokerages = {
  configured: ResolvedConfiguredBrokerage[]
  available: BrokerSpec[]
}

export type CliBrokerageSummary = {
  connected: number
  needsAuth: number
  configuredOnly: number
  error: number
  totalConfigured: number
  available: number
}

const ALL_CLIS: readonly CliRuntimeId[] = ["codex", "claude", "antigravity"]

function defineBroker(opts: {
  id: KnownBrokerId
  docsUrl: string
  command: string
  args: string[]
  protocol?: BrokerProtocolKind
  codexProtocol?: BrokerProtocolKind
  codexSetup?: Partial<BrokerCliSetup>
  supportedClis?: readonly CliRuntimeId[]
}): BrokerSpec {
  const { id, docsUrl, command, args, protocol = "mcp", codexProtocol, codexSetup } = opts
  const cmdLine = [command, ...args].join(" ")
  const agySnippet = JSON.stringify({ mcpServers: { [id]: { command, args } } }, null, 2)
  return {
    id,
    nameKey: `broker.${id}.name` as TranslationKey,
    marketsKey: `broker.${id}.markets` as TranslationKey,
    shortMarketKey: `broker.${id}.shortMarket` as TranslationKey,
    prereqKey: `broker.${id}.prereq` as TranslationKey,
    docsUrl,
    supportedClis: opts.supportedClis ?? ALL_CLIS,
    protocolByCli: {
      codex: codexProtocol ?? protocol,
      claude: protocol,
      antigravity: protocol,
    },
    setupByCli: {
      codex: {
        commandLabelKey: codexSetup?.commandLabelKey ?? "broker.setup.codexCmd",
        snippet: codexSetup?.snippet ?? `codex mcp add ${id} -- ${cmdLine}`,
        ...(codexSetup?.noteKey ? { noteKey: codexSetup.noteKey } : {}),
      },
      claude: {
        commandLabelKey: "broker.setup.claudeCmd",
        snippet: `claude mcp add ${id} -- ${cmdLine}`,
      },
      antigravity: {
        commandLabelKey: "broker.setup.agyConfig",
        snippet: agySnippet,
      },
    },
  }
}

export const BROKERAGE_CATALOG: readonly BrokerSpec[] = [
  defineBroker({
    id: "ibkr",
    docsUrl: "https://www.interactivebrokers.com/en/trading/ib-api.php",
    command: "uvx",
    args: ["ibkr-mcp-server"],
    codexSetup: { noteKey: "broker.ibkr.codexNote" },
  }),
  defineBroker({
    id: "futu",
    docsUrl: "https://openapi.futunn.com/futu-api-doc/en/",
    command: "uvx",
    args: ["futu-mcp-server"],
    protocol: "opend_mcp",
  }),
  defineBroker({
    id: "robinhood",
    docsUrl: "https://robinhood.com/us/en/support/",
    command: "uvx",
    args: ["robinhood-mcp-server"],
    codexProtocol: "connector",
    codexSetup: {
      commandLabelKey: "broker.setup.codexConnector",
      snippet: "codex login  # Enable Robinhood Connector in ChatGPT Settings → Apps",
      noteKey: "broker.robinhood.codexNote",
    },
  }),
  defineBroker({
    id: "longbridge",
    docsUrl: "https://open.longportapp.com/en/",
    command: "uvx",
    args: ["longport-mcp"],
  }),
  defineBroker({
    id: "alpaca",
    docsUrl: "https://docs.alpaca.markets/docs/alpaca-mcp-server",
    command: "uvx",
    args: ["alpaca-mcp-server", "serve"],
    protocol: "official_mcp",
  }),
  defineBroker({
    id: "schwab",
    docsUrl: "https://developer.schwab.com/",
    command: "uvx",
    args: ["schwab-mcp"],
  }),
  defineBroker({
    id: "tiger",
    docsUrl: "https://quant.itigerup.com/openapi/en/python/overview/introduction.html",
    command: "uvx",
    args: ["tiger-mcp-server"],
  }),
  defineBroker({
    id: "public",
    docsUrl: "https://public.com/api",
    command: "npx",
    args: ["-y", "@publicdotcom/mcp-server"],
    protocol: "official_mcp",
  }),
] as const

const CATALOG_BY_ID = new Map<string, BrokerSpec>(BROKERAGE_CATALOG.map((spec) => [spec.id, spec]))

export function brokerSpecById(id: string): BrokerSpec | null {
  return CATALOG_BY_ID.get(id) ?? null
}

export function brokerDisplayName(brokerId: string, serverName?: string): string {
  const spec = brokerSpecById(brokerId)
  if (spec) return tr(spec.nameKey)
  return serverName || brokerId.replace(/^custom:/, "")
}

export function brokerMarketsLabel(brokerId: string, short = false): string {
  const spec = brokerSpecById(brokerId)
  if (!spec) return tr("broker.customMarkets")
  return tr(short ? spec.shortMarketKey : spec.marketsKey)
}

export function brokerStatusLabel(status: BrokerageStatus): string {
  if (status === "connected") return tr("broker.status.connected")
  if (status === "needs_auth") return tr("broker.status.needsAuth")
  if (status === "error") return tr("broker.status.error")
  return tr("broker.status.configured")
}

export function protocolLabelFor(
  cliId: CliRuntimeId,
  spec: BrokerSpec | null,
  detectedType?: BrokerageConnectionType,
): string {
  if (detectedType === "connector") return tr("broker.protocol.connector")
  if (detectedType === "plugin") return tr("broker.protocol.plugin")
  const kind = spec?.protocolByCli[cliId]
  if (kind === "connector") return tr("broker.protocol.connector")
  if (kind === "official_mcp") return tr("broker.protocol.officialMcp")
  if (kind === "opend_mcp") return tr("broker.protocol.opendMcp")
  return tr("broker.protocol.mcp")
}

export function formatBrokerageDetail(item: DetectedBrokerage): string {
  switch (item.detailKind) {
    case "ready_tools":
      return tr("broker.detail.readyTools", { count: item.toolCount ?? 0 })
    case "connector_authorized":
      return tr("broker.detail.connectorAuthorized")
    case "claude_connected":
      return tr("broker.detail.claudeConnected")
    case "oauth_required":
      return tr("broker.detail.oauthRequired")
    case "claude_auth_required":
      return tr("broker.detail.claudeAuthRequired")
    case "claude_failed":
      return tr("broker.detail.claudeFailed")
    case "loopback_online":
      return tr("broker.detail.loopbackOnline", { port: item.port ?? 0 })
    case "loopback_offline":
      return tr("broker.detail.loopbackOffline", { port: item.port ?? 0 })
    case "upstream_error":
      return item.detail?.trim() || tr("broker.detail.genericError")
    case "config_unverified":
      return item.transportHint
        ? tr("broker.detail.configWithHint", { hint: item.transportHint })
        : tr("broker.detail.configUnverified")
    default:
      if (item.status === "connected") return tr("broker.detail.readyGeneric")
      if (item.status === "needs_auth") return tr("broker.detail.oauthRequired")
      if (item.status === "error") return item.detail?.trim() || tr("broker.detail.genericError")
      return tr("broker.detail.configUnverified")
  }
}

export function formatBrokerCaption(summary: CliBrokerageSummary): string {
  if (summary.connected > 0 && summary.needsAuth > 0) {
    return tr("broker.captionConnectedAndAuth", {
      connected: summary.connected,
      auth: summary.needsAuth,
    })
  }
  if (summary.connected > 0) return tr("broker.captionConnected", { count: summary.connected })
  if (summary.needsAuth > 0) return tr("broker.captionNeedsAuth", { count: summary.needsAuth })
  if (summary.error > 0) return tr("broker.captionError", { count: summary.error })
  if (summary.configuredOnly > 0) return tr("broker.captionConfigured", { count: summary.configuredOnly })
  return tr("broker.noneShort")
}

export function formatBrokerSummary(summary: CliBrokerageSummary): string {
  const parts: string[] = []
  if (summary.connected > 0) parts.push(tr("broker.summaryConnected", { count: summary.connected }))
  if (summary.needsAuth > 0) parts.push(tr("broker.summaryNeedsAuth", { count: summary.needsAuth }))
  if (summary.configuredOnly > 0) {
    parts.push(tr("broker.summaryConfigured", { count: summary.configuredOnly }))
  }
  if (summary.error > 0) parts.push(tr("broker.summaryError", { count: summary.error }))
  parts.push(tr("broker.summaryAvailable", { count: summary.available }))
  return parts.join(" · ")
}

const STATUS_RANK: Record<BrokerageStatus, number> = {
  connected: 0,
  needs_auth: 1,
  configured: 2,
  error: 3,
}

export function resolveCliBrokerages(
  cliId: CliRuntimeId,
  report: CliBrokerageReport | null | undefined,
): ResolvedCliBrokerages {
  const detectedItems = report?.items ?? []
  const configuredIds = new Set<string>()
  const configured: ResolvedConfiguredBrokerage[] = detectedItems
    .map((detected) => {
      const spec = brokerSpecById(detected.brokerId)
      configuredIds.add(detected.brokerId)
      return {
        brokerId: detected.brokerId,
        spec,
        detected,
        displayName: brokerDisplayName(detected.brokerId, detected.serverName),
        marketsLabel: brokerMarketsLabel(detected.brokerId, false),
        shortMarketsLabel: brokerMarketsLabel(detected.brokerId, true),
        protocolLabel: protocolLabelFor(cliId, spec, detected.connectionType),
        detailText: formatBrokerageDetail(detected),
      }
    })
    .sort((a, b) => STATUS_RANK[a.detected.status] - STATUS_RANK[b.detected.status])

  const available = BROKERAGE_CATALOG.filter(
    (spec) => spec.supportedClis.includes(cliId) && !configuredIds.has(spec.id),
  )

  return { configured, available }
}

export function summarizeCliBrokerages(
  cliId: CliRuntimeId,
  report: CliBrokerageReport | null | undefined,
): CliBrokerageSummary {
  const { configured, available } = resolveCliBrokerages(cliId, report)
  let connected = 0
  let needsAuth = 0
  let configuredOnly = 0
  let error = 0
  for (const item of configured) {
    if (item.detected.status === "connected") connected += 1
    else if (item.detected.status === "needs_auth") needsAuth += 1
    else if (item.detected.status === "error") error += 1
    else configuredOnly += 1
  }
  return {
    connected,
    needsAuth,
    configuredOnly,
    error,
    totalConfigured: configured.length,
    available: available.length,
  }
}

let cachedBrokerages: CliBrokeragesSnapshot | null = null

export function useCliBrokerages(visible: boolean) {
  const [snapshot, setSnapshot] = useState<CliBrokeragesSnapshot | null>(() => cachedBrokerages)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const load = useCallback(async (force = false) => {
    if (!force && cachedBrokerages) {
      setSnapshot(cachedBrokerages)
      return cachedBrokerages
    }
    setLoading(true)
    setError(null)
    try {
      const snap = await cliBrokerages()
      cachedBrokerages = snap
      setSnapshot(snap)
      return snap
    } catch (err) {
      setError(String(err))
      return null
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (!visible) return
    if (cachedBrokerages) {
      setSnapshot(cachedBrokerages)
      return
    }
    void load(false)
  }, [visible, load])

  return { snapshot, loading, error, reload: load }
}
