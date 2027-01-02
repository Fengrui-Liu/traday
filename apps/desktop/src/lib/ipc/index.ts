import { invoke } from "./invoke"
import { createQueryCache } from "./queryCache"
import { tr } from "../i18n"
import type { InterpreterRequest } from "@openuidev/server"
import type { QueryResult } from "../../openui/opendashboards"
import type { Script } from "../../openui/scripts"
import type { Catalog } from "../workspace"
import type {
  CliBrokeragesSnapshot,
  HttpConnectionInput,
  LocalMcpStatus,
  McpInput,
  PortfolioPlan,
  PortfolioPlanComparison,
  PortfolioPlanProposal,
  Provider,
  TableInput,
} from "./generated"
export type {
  Broker,
  BrokerageConnectionType,
  BrokerageDetailKind,
  BrokerageStatus,
  CliBrokerageReport,
  CliBrokeragesSnapshot,
  DetectedBrokerage,
  HttpConnectionInput,
  LocalMcpStatus,
  McpInput,
  PlanAllocation,
  PlanDiffRow,
  PortfolioCashSummary,
  PortfolioDiff,
  PortfolioDiffAdded,
  PortfolioDiffChanged,
  PortfolioDiffRemoved,
  PortfolioHoldingSummary,
  PortfolioPlan,
  PortfolioPlanComparison,
  PortfolioPlanProposal,
  PortfolioReceipt,
  PortfolioSummary,
  Provider,
  ScenarioBridge,
  TableInput,
} from "./generated"

const dataQueryCache = createQueryCache<RowSet>()
export const clearQueryCache = () => dataQueryCache.clear()
const mutate = <T>(cmd: string, args?: Record<string, unknown>) =>
  invoke<T>(cmd, args).finally(clearQueryCache)

export const appUpdated = () => invoke<boolean>("app_updated")
export const restartApp = () => invoke<void>("restart_app")
export const listTools = () => invoke<Catalog>("list_tools")
export const setSource = (epoch: number, id: string, enabled: boolean | null) =>
  mutate<Catalog>("set_source", { epoch, id, enabled })
export const connectTable = (epoch: number, input: TableInput, provider?: Provider, httpId?: string) =>
  mutate<Catalog>("connect_table", {
    epoch,
    input,
    model: provider ? { provider, httpId: provider === "http" ? httpId : null } : null,
  })
export const connectMcp = (epoch: number, input: McpInput) => mutate<Catalog>("connect_mcp", { epoch, input })
export const authorizeMcp = (epoch: number, id: string, names: string[]) =>
  mutate<Catalog>("authorize_mcp", { epoch, id, names })
export const refreshMcp = (epoch: number, id: string) => mutate<Catalog>("refresh_mcp", { epoch, id })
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
export type ConnectionTestResult = {
  ok: boolean
  message: string
  path?: string
  version?: string
}
export const connections = () => invoke<ProvidersSnapshot>("connections")
export const cliBrokerages = () => invoke<CliBrokeragesSnapshot>("cli_brokerages")
export const saveHttpConnection = (input: HttpConnectionInput) =>
  invoke<ProvidersSnapshot>("save_http_connection", { input })
export const testConnection = (provider: Provider, input?: HttpConnectionInput) =>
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
export const saveDataSourceKey = (source: "finnhub" | "sec", value: string | null) =>
  mutate<DataSourceKeysStatus>("save_data_source_key", { source, value })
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
export const undoFinancialsBatch = (batchId: string) =>
  mutate<{ undone: boolean; batchId: string; removedRows: number; restoredRows: number }>(
    "undo_financials_batch",
    { batchId },
  )

export const undoPortfolioBatch = (batchId: string) =>
  mutate<{
    undone: boolean
    batchId: string
    accountKey: string
    broker: string
    restoredHoldings: number
    restoredCash: number
    restoredSnapshot: boolean
  }>("undo_portfolio_batch", { batchId })

export const savePortfolioPlan = (proposal: PortfolioPlanProposal) =>
  mutate<PortfolioPlan>("save_portfolio_plan", { proposal })

export const listPortfolioPlans = (accountScope?: string) =>
  invoke<PortfolioPlan[]>("list_portfolio_plans", { accountScope: accountScope ?? null })

export const comparePortfolioPlan = (planId: string, revision: number) =>
  invoke<PortfolioPlanComparison>("compare_portfolio_plan", { planId, revision })

export type LocalMcpClientKind = "claude" | "codex" | "cursor" | "http"
export const localMcpStatus = () => invoke<LocalMcpStatus>("local_mcp_status")
export const startLocalMcp = (port?: number) =>
  invoke<LocalMcpStatus>("start_local_mcp", { port: port ?? null })
export const stopLocalMcp = () => invoke<LocalMcpStatus>("stop_local_mcp")
export const localMcpClientConfig = (client: LocalMcpClientKind) =>
  invoke<string>("local_mcp_client_config", { client })
