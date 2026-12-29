import { invoke } from "./invoke"
import { createQueryCache } from "./queryCache"
import { tr } from "../i18n"
import type { InterpreterRequest } from "@openuidev/server"
import type { QueryResult } from "../../openui/opendashboards"
import type { Script } from "../../openui/scripts"
import type { Catalog } from "../workspace"

const dataQueryCache = createQueryCache<RowSet>()
export const clearQueryCache = () => dataQueryCache.clear()

export const appUpdated = () => invoke<boolean>("app_updated")
export const restartApp = () => invoke<void>("restart_app")
export const listTools = () => invoke<Catalog>("list_tools")
export const setSource = (epoch: number, id: string, enabled: boolean | null) => {
  clearQueryCache()
  return invoke<Catalog>("set_source", { epoch, id, enabled })
}
export type TableInput = { name: string; url: string; path: string }
export const connectTable = (epoch: number, input: TableInput, provider?: string, httpId?: string) => {
  clearQueryCache()
  return invoke<Catalog>("connect_table", {
    epoch,
    input,
    model: provider ? { provider, httpId: provider === "http" ? httpId : null } : null,
  })
}
export type McpInput = { name: string; url: string; authHeader: string }
export const connectMcp = (epoch: number, input: McpInput) => {
  clearQueryCache()
  return invoke<Catalog>("connect_mcp", { epoch, input })
}
export const authorizeMcp = (epoch: number, id: string, names: string[]) => {
  clearQueryCache()
  return invoke<Catalog>("authorize_mcp", { epoch, id, names })
}
export const refreshMcp = (epoch: number, id: string) => {
  clearQueryCache()
  return invoke<Catalog>("refresh_mcp", { epoch, id })
}
export type HttpEndpointInfo = {
  id: string
  model: string
  host: string
  baseUrl?: string
  local?: boolean
  hasKey?: boolean
}
export type ProvidersSnapshot = {
  codex: boolean
  codexPath?: string | null
  claude?: boolean
  claudePath?: string | null
  antigravity: boolean
  antigravityPath?: string | null
  http: HttpEndpointInfo | null
}
export type HttpConnectionInput = {
  baseUrl: string
  model: string
  localOnly?: boolean
}
export type ConnectionTestResult = {
  ok: boolean
  message: string
  path?: string
  version?: string
}
export type BrokerageStatus = "connected" | "needs_auth" | "configured" | "error"
export type BrokerageConnectionType = "mcp" | "connector" | "plugin"
export type BrokerageDetailKind =
  | "ready_tools"
  | "connector_authorized"
  | "claude_connected"
  | "oauth_required"
  | "claude_auth_required"
  | "claude_failed"
  | "loopback_online"
  | "loopback_offline"
  | "config_unverified"
  | "upstream_error"
export type DetectedBrokerage = {
  brokerId: string
  serverName: string
  connectionType: BrokerageConnectionType
  status: BrokerageStatus
  toolCount?: number
  detailKind?: BrokerageDetailKind
  port?: number
  transportHint?: string
  detail?: string
  authUrl?: string
  loginCommand?: string
}
export type CliBrokerageReport = {
  installed: boolean
  source: string
  items: DetectedBrokerage[]
}
export type CliBrokeragesSnapshot = {
  checkedAt: number
  codex: CliBrokerageReport
  claude: CliBrokerageReport
  antigravity: CliBrokerageReport
}
export const connections = () => invoke<ProvidersSnapshot>("connections")
export const cliBrokerages = () => invoke<CliBrokeragesSnapshot>("cli_brokerages")
export const saveHttpConnection = (input: HttpConnectionInput) =>
  invoke<ProvidersSnapshot>("save_http_connection", { input })
export const testConnection = (
  provider: "codex" | "claude" | "antigravity" | "http",
  input?: HttpConnectionInput,
) =>
  invoke<ConnectionTestResult>("test_connection", { provider, input: input ?? null }).then((result) => ({
    ...result,
    message: result.ok ? tr("ai.testOk", { detail: result.message }) : result.message,
  }))
export const openExternalUrl = (url: string) => invoke<void>("open_external_url", { url })
export type DataSourceKeysStatus = {
  finnhub: { configured: boolean; source: string; hint: string }
  sec: { configured: boolean; source: string; value: string }
}
export const getDataSourceKeys = () => invoke<DataSourceKeysStatus>("data_source_keys")
export const saveDataSourceKey = (source: "finnhub" | "sec", value: string | null) => {
  clearQueryCache()
  return invoke<DataSourceKeysStatus>("save_data_source_key", { source, value })
}
export const testDataSourceKey = (source: "finnhub", draft?: string) =>
  invoke<ConnectionTestResult>("test_data_source_key", {
    source,
    draft: draft?.trim() ? draft.trim() : null,
  })
export type Quote = {
  symbol: string
  currency: string
  close: number
  from: string
  changePct: number
  count: number
  requested: number | null
}
export type RowSet = QueryResult & {
  connection: string
  provider: string
  source: string
  secCache?: { observedAt: string; reason: string }
  filings?: Record<string, unknown>[]
  periodEnds?: Record<string, string>
  asOf: string
  quote?: Quote
}
export function query(
  request: Pick<InterpreterRequest, "name" | "arguments">,
  date: string,
  epoch: number,
  script?: Script,
  signal?: AbortSignal,
) {
  return dataQueryCache.run(
    request,
    date,
    epoch,
    (sharedSignal) => {
      if (!script) return invoke<RowSet>("query_data", { request, date, epoch })
      sharedSignal.throwIfAborted()
      const queryId = crypto.randomUUID()
      const cancel = () => void invoke("cancel_query", { queryId }).catch(() => {})
      sharedSignal.addEventListener("abort", cancel, { once: true })
      return invoke<RowSet>("query_data", { request, date, epoch, script, queryId }).finally(() =>
        sharedSignal.removeEventListener("abort", cancel),
      )
    },
    script,
    signal,
  )
}

export const editConnection = () => invoke<void>("edit_connection")
export const undoFinancialsBatch = (batchId: string) => {
  clearQueryCache()
  return invoke<{ undone: boolean; batchId: string; removedRows: number; restoredRows: number }>(
    "undo_financials_batch",
    { batchId },
  )
}
