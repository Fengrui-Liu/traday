// Adapted from thesysdev/opendashboards at fb4d405ea49bd89138c652e19acebb38f8f1249e.
// lib/sources/types.ts, lib/tools/index.ts and lib/dashboards/index.ts.
// MIT, Copyright (c) 2026 Thesys Inc. See src-tauri/THIRD_PARTY_NOTICES.txt.
// The desktop gets the tool list from the current Rust session instead of Next.js.
import { ToolExecutionError, type DataTool, type ExecutionContext } from "@openuidev/server"
import { tr } from "../lib/i18n"

export type ToolContext = ExecutionContext & { date: string; epoch: number; onSignInLost?: () => void }

export type QueryResult = {
  columns: string[]
  rows: Record<string, unknown>[]
  /** More rows matched than were returned. */
  truncated: boolean
}

export type ToolCaller = "agent" | "dashboard"

export type Tool = {
  name: string
  description: string
  /** JSON Schema of the arguments, `connection` included where the tool takes one. */
  parameters: Record<string, unknown>
  /** An example result, for dashboard generation. */
  output?: unknown
  callers: readonly ToolCaller[]
  run(
    args: unknown,
    context: ToolContext,
    options: { signal: AbortSignal; caller: ToolCaller },
  ): Promise<unknown>
}

/** A failure the caller should see (the agent reads it and can try again). */
export class ToolError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message)
    this.name = "ToolError"
  }
}

export function toolsFor(tools: Tool[], caller: ToolCaller): Tool[] {
  return tools.filter((tool) => tool.callers.includes(caller))
}

export function dataTools(tools: Tool[]): Record<string, DataTool<ToolContext>> {
  return Object.fromEntries(toolsFor(tools, "dashboard").map((tool) => [tool.name, asDataTool(tool)]))
}

/** One tool as the interpreter runs it. Exported for tests. */
export function asDataTool(tool: Tool): DataTool<ToolContext> {
  return {
    description: tool.description,
    parameters: tool.parameters,
    output: tool.output,
    async execute(args, context, { signal }) {
      try {
        return await tool.run(args, context, { signal, caller: "dashboard" })
      } catch (error) {
        if (error instanceof ToolError) {
          // Reported even when the dashboard's own script catches the error and carries on.
          if (error.code === "reauth_required") context.onSignInLost?.()
          throw new ToolExecutionError(error.message, error.code, 400)
        }
        throw error
      }
    },
  }
}

// lib/dashboards/describe-source.ts, using the authorized connection catalog.
export function describeSource(catalog: import("../lib/workspace").Catalog, toolName: string, args: unknown) {
  const tool = catalog.tools.find((t) => t.name === toolName)
  const source = catalog.connections.find((c) => c.id === tool?.connection)
  if (!source) return undefined
  const { connection: _connection, ...rest } =
    args && typeof args === "object" && !Array.isArray(args) ? (args as Record<string, unknown>) : {}
  if (tool?.script) {
    const paramsLine = Object.keys(rest).length ? `// args: ${JSON.stringify(rest)}\n` : ""
    return {
      kind: `${source.name} · 本地计算`,
      table: tool.name,
      codeLabel: "Script",
      code: paramsLine + tool.script.code,
    }
  }
  if (toolName === "sqlite_query") {
    const sql = typeof rest.sql === "string" ? rest.sql.trim() : ""
    const extras: string[] = []
    if (Array.isArray(rest.params) && rest.params.length)
      extras.push(`params = ${JSON.stringify(rest.params)}`)
    if (Array.isArray(rest.symbols) && rest.symbols.length)
      extras.push(`symbols = ${JSON.stringify(rest.symbols)}`)
    return {
      kind: source.name,
      table: "SQLite Warehouse",
      codeLabel: "SQL",
      code: extras.length ? `${sql}\n-- ${extras.join(" · ")}` : sql || JSON.stringify(rest, null, 2),
    }
  }
  if (source.type === "mcp") {
    const entry = catalog.available.find((c) => c.id === source.id)
    const remoteName = entry?.mcp?.tools.find((t) => t.name === toolName)?.remoteName
    return {
      kind: `${source.name} · MCP`,
      table: remoteName ?? toolName,
      codeLabel: "MCP Args",
      code: JSON.stringify(rest, null, 2),
    }
  }
  const tables: Record<string, string> = {
    price_history: "日线行情 OHLCV",
    market: "多股对比",
    reports: "SEC 季报",
    sec_filings_list: "SEC 申报清单",
    sec_company_facts: "SEC 财报原始事实",
    sec_insider_trades: "SEC Form 4 内部人交易",
    company_financials: "公司财报库",
    portfolio_holdings: "持仓明细",
    portfolio_snapshots: "持仓净值快照",
    portfolio_risk: tr("provenance.table.portfolio_risk"),
    portfolio_rebalance_check: tr("provenance.table.portfolio_rebalance_check"),
    journal_entries: tr("provenance.table.journal_entries"),
    macro_series: "FRED 宏观序列",
    macro_snapshot: "FRED 宏观快照",
    treasury_data: "美国财政部数据",
    macro_sentiment: tr("chat.tool.macro_sentiment"),
    macro_inflation_labor: tr("chat.tool.macro_inflation_labor"),
    finnhub_metrics: "Finnhub 估值与盈利比率",
    earnings_calendar: "Finnhub 财报日历",
    analyst_ratings: "Finnhub 分析师评级",
  }
  return {
    kind: source.name,
    table: tables[toolName] ?? tool?.name,
    codeLabel: "Query",
    code: JSON.stringify(rest, null, 2),
  }
}
