import { describe, expect, test, vi } from "vitest"
import { ToolExecutionError } from "@openuidev/server"
import { createDashboardInterpreter, dashboardInterpreter } from "../src/openui/dataTools"
import { dataTools, describeSource, type Tool } from "../src/openui/opendashboards"
import { syncAppLocale } from "../src/lib/i18n"
import type { Catalog } from "../src/lib/workspace"
import type { RowSet } from "../src/lib/ipc"

const connection = { id: "sample", name: "本地样本", type: "preview", external: false }
const result: RowSet = {
  connection: connection.id,
  provider: connection.name,
  source: "series",
  asOf: "2026-09-30",
  columns: ["x"],
  rows: [{ x: 0 }],
  truncated: false,
}
const tool: Catalog["tools"][number] = {
  name: "series",
  description: "sample",
  parameters: { type: "object" },
  output: result,
  connection: "sample",
  external: false,
  callers: ["agent", "dashboard"],
}
const catalog: Catalog = {
  online: false,
  epoch: 9,
  available: [{ ...connection, enabled: true, summary: "", probe: { name: "series", arguments: {} } }],
  connections: [connection],
  tools: [tool, { ...tool, name: "list_connections", callers: ["agent"] }],
}

describe("OpenDashboards adapter and OpenUI interpreter", () => {
  test("shares only the interpreter for one catalog and library", () => {
    const first = dashboardInterpreter(catalog, "dashboard")
    expect(dashboardInterpreter(catalog, "dashboard")).toBe(first)
    expect(dashboardInterpreter(catalog, "intelligent-ui")).not.toBe(first)
    expect(dashboardInterpreter({ ...catalog, epoch: 10 }, "dashboard")).not.toBe(first)
  })
  test("carries the official descriptor and assigns dashboard at execution", async () => {
    const run = vi.fn<Tool["run"]>().mockResolvedValue(result)
    const registered = dataTools(catalog.tools.map((t) => ({ ...t, run })))
    expect(Object.keys(registered)).toEqual(["series"])
    expect(registered.series).toMatchObject({
      description: tool.description,
      parameters: tool.parameters,
      output: tool.output,
    })
    const context = { userId: "local", date: result.asOf, epoch: 9 }
    const signal = new AbortController().signal
    await registered.series.execute({}, context, { signal })
    expect(run).toHaveBeenCalledWith({}, context, { signal, caller: "dashboard" })
  })
  test.each(["intelligent-ui", "dashboard"] as const)(
    "executes typed local requests for %s without a Cloud call",
    async (library) => {
      const send = vi.fn().mockResolvedValue(result)
      const execute = createDashboardInterpreter(catalog, library, send)
      const args = { n: 4, values: [null, false, 0], filter: { active: true } }
      expect(await execute("series", args, result.asOf)).toBe(result)
      expect(send).toHaveBeenCalledWith(
        { name: "series", arguments: { connection: "sample", ...args } },
        result.asOf,
        9,
      )
      await expect(execute("list_connections", {}, result.asOf)).rejects.toMatchObject({
        code: "tool_not_found",
      })
      await expect(execute("toString", {}, result.asOf)).rejects.toMatchObject({ code: "tool_not_found" })
      expect(send).toHaveBeenCalledTimes(1)
    },
  )
  test("does not silently replace a denied connection, maps a host error to ToolExecutionError", async () => {
    const send = vi.fn().mockRejectedValue("连接不匹配")
    const execute = createDashboardInterpreter(catalog, "dashboard", send)
    await expect(execute("series", { connection: "wrong" }, result.asOf)).rejects.toBeInstanceOf(
      ToolExecutionError,
    )
    expect(send).toHaveBeenCalledWith({ name: "series", arguments: { connection: "wrong" } }, result.asOf, 9)
  })
  test("an aborted renderer cannot use a late answer", async () => {
    const stop = new AbortController()
    const execute = createDashboardInterpreter(catalog, "intelligent-ui", async () => {
      stop.abort()
      return result
    })
    await expect(execute("series", {}, result.asOf, stop.signal)).rejects.toMatchObject({
      name: "AbortError",
    })
  })
  test("describeSource surfaces SQL, local script code, and semantic table labels for provenance", () => {
    const richCatalog: Catalog = {
      ...catalog,
      connections: [
        ...catalog.connections,
        { id: "warehouse", name: "本地数据仓库", type: "sqlite", external: false },
        { id: "yahoo", name: "Yahoo Finance", type: "market", external: true },
      ],
      tools: [
        ...catalog.tools,
        {
          ...tool,
          name: "sqlite_query",
          connection: "warehouse",
        },
        {
          ...tool,
          name: "price_history",
          connection: "yahoo",
        },
        {
          ...tool,
          name: "calc_ma5",
          connection: "yahoo",
          script: {
            name: "calc_ma5",
            tools: ["price_history"],
            code: "return { rows: [] }",
          },
        },
      ],
    }
    const sqlDesc = describeSource(richCatalog, "sqlite_query", {
      connection: "warehouse",
      sql: "SELECT date, close FROM stock_daily WHERE symbol = ?",
      params: ["NVDA"],
    })
    expect(sqlDesc).toMatchObject({
      kind: "本地数据仓库",
      table: "SQLite Warehouse",
      codeLabel: "SQL",
    })
    expect(sqlDesc?.code).toContain("SELECT date, close")
    expect(sqlDesc?.code).toContain("NVDA")

    const scriptDesc = describeSource(richCatalog, "calc_ma5", { symbol: "NFLX" })
    expect(scriptDesc).toMatchObject({
      kind: "Yahoo Finance · 本地计算",
      table: "calc_ma5",
      codeLabel: "Script",
    })
    expect(scriptDesc?.code).toContain("return { rows: [] }")

    const marketDesc = describeSource(richCatalog, "price_history", {
      connection: "yahoo",
      symbol: "NFLX",
      days: "60",
    })
    expect(marketDesc).toMatchObject({
      kind: "Yahoo Finance",
      table: "日线行情 OHLCV",
      codeLabel: "Query",
    })

    const expandedCatalog: Catalog = {
      ...richCatalog,
      connections: [
        ...richCatalog.connections,
        { id: "fred", name: "FRED 宏观数据", type: "macro", external: true },
        { id: "treasury", name: "美国财政部", type: "macro", external: true },
        { id: "finnhub", name: "Finnhub", type: "finnhub", external: true },
        { id: "financials", name: "财报与指引库", type: "financials", external: true },
        { id: "portfolio", name: "持仓组合", type: "portfolio", external: true },
        { id: "journal", name: "投资日记", type: "journal", external: true },
        { id: "sec", name: "SEC EDGAR", type: "filings", external: true },
      ],
      tools: [
        ...richCatalog.tools,
        { ...tool, name: "macro_series", connection: "fred" },
        { ...tool, name: "treasury_data", connection: "treasury" },
        { ...tool, name: "finnhub_metrics", connection: "finnhub" },
        { ...tool, name: "company_financials", connection: "financials" },
        { ...tool, name: "portfolio_holdings", connection: "portfolio" },
        { ...tool, name: "portfolio_snapshots", connection: "portfolio" },
        { ...tool, name: "portfolio_risk", connection: "portfolio" },
        { ...tool, name: "portfolio_rebalance_check", connection: "portfolio" },
        { ...tool, name: "journal_entries", connection: "journal" },
        { ...tool, name: "sec_insider_trades", connection: "sec" },
      ],
    }
    expect(describeSource(expandedCatalog, "macro_series", { series: "DGS10" })?.table).toBe("FRED 宏观序列")
    expect(describeSource(expandedCatalog, "treasury_data", { dataset: "tga_cash_balance" })?.table).toBe(
      "美国财政部数据",
    )
    expect(describeSource(expandedCatalog, "finnhub_metrics", { symbols: ["AAPL"] })?.table).toBe(
      "Finnhub 估值与盈利比率",
    )
    expect(describeSource(expandedCatalog, "company_financials", { symbols: ["NVDA"] })?.table).toBe(
      "公司财报库",
    )
    expect(describeSource(expandedCatalog, "portfolio_holdings", { broker: "ibkr" })?.table).toBe("持仓明细")
    expect(describeSource(expandedCatalog, "portfolio_snapshots", { broker: "ibkr" })?.table).toBe(
      "持仓净值快照",
    )
    expect(describeSource(expandedCatalog, "portfolio_risk", {})?.table).toBe("组合 EWMA 风险")
    expect(describeSource(expandedCatalog, "portfolio_rebalance_check", {})?.table).toBe("调仓与约束核验")
    expect(describeSource(expandedCatalog, "journal_entries", {})?.table).toBe("投资日记追踪")
    try {
      syncAppLocale("en")
      expect(describeSource(expandedCatalog, "portfolio_risk", {})?.table).toBe("Portfolio EWMA Risk")
      expect(describeSource(expandedCatalog, "portfolio_rebalance_check", {})?.table).toBe(
        "Rebalance & Constraints Check",
      )
      expect(describeSource(expandedCatalog, "journal_entries", {})?.table).toBe(
        "Investment Journal Tracking",
      )
    } finally {
      syncAppLocale("zh-CN")
    }
    expect(describeSource(expandedCatalog, "sec_insider_trades", { symbol: "NVDA" })?.table).toBe(
      "SEC Form 4 内部人交易",
    )

    const mcpCatalog: Catalog = {
      ...richCatalog,
      available: [
        ...richCatalog.available,
        {
          id: "mcp_a1b2c3d4",
          name: "本地行情 MCP",
          type: "mcp",
          external: false,
          enabled: true,
          summary: "本机 MCP 只读数据源 · Streamable HTTP",
          mcp: {
            host: "127.0.0.1:8787",
            authConfigured: true,
            tools: [
              {
                name: "mcp_a1b2c3d4_get_ohlc",
                remoteName: "get_ohlc",
                description: "OHLC",
                approved: true,
                parameters: {},
              },
            ],
          },
        },
      ],
      connections: [
        ...richCatalog.connections,
        { id: "mcp_a1b2c3d4", name: "本地行情 MCP", type: "mcp", external: false },
      ],
      tools: [
        ...richCatalog.tools,
        {
          ...tool,
          name: "mcp_a1b2c3d4_get_ohlc",
          connection: "mcp_a1b2c3d4",
        },
      ],
    }
    const mcpDesc = describeSource(mcpCatalog, "mcp_a1b2c3d4_get_ohlc", {
      connection: "mcp_a1b2c3d4",
      symbol: "NVDA",
    })
    expect(mcpDesc).toMatchObject({
      kind: "本地行情 MCP · MCP",
      table: "get_ohlc",
      codeLabel: "MCP Args",
    })
    expect(mcpDesc?.code).toContain("NVDA")
  })
})
