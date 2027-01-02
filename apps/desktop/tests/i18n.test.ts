import { describe, expect, it } from "vitest"
import { en, getResolvedLocale, resolveLocale, syncAppLocale, tr, zhCN } from "../src/lib/i18n"
import { localizeIpcError, localizeIpcMessage } from "../src/lib/ipc/invoke"

function placeholders(text: string): string[] {
  return Array.from(text.matchAll(/\{\{(\w+)\}\}/g), (m) => m[1]).sort()
}

describe("bilingual i18n dictionary and locale switching", () => {
  it("keeps 100% key parity and non-empty strings between zh-CN and en", () => {
    const zhKeys = Object.keys(zhCN).sort()
    const enKeys = Object.keys(en).sort()
    expect(enKeys).toEqual(zhKeys)

    for (const key of zhKeys as (keyof typeof zhCN)[]) {
      expect(zhCN[key].trim().length, `zh-CN empty for ${key}`).toBeGreaterThan(0)
      expect(en[key].trim().length, `en empty for ${key}`).toBeGreaterThan(0)
    }
  })

  it("preserves identical {{placeholder}} variables across zh-CN and en", () => {
    for (const key of Object.keys(zhCN) as (keyof typeof zhCN)[]) {
      expect(placeholders(en[key]), `placeholder mismatch for ${key}`).toEqual(placeholders(zhCN[key]))
    }
  })

  it("resolves explicit locales and switches live translation cleanly", () => {
    expect(resolveLocale("en")).toBe("en")
    expect(resolveLocale("zh-CN")).toBe("zh-CN")

    syncAppLocale("en")
    expect(getResolvedLocale()).toBe("en")
    expect(tr("settings.title")).toBe("Settings")
    expect(tr("conn.name.financials")).toBe("Company Financials")
    expect(tr("nav.componentsCount", { count: 4 })).toBe("4 cards")

    syncAppLocale("zh-CN")
    expect(getResolvedLocale()).toBe("zh-CN")
    expect(tr("settings.title")).toBe("基础设置")
    expect(tr("conn.name.financials")).toBe("公司财报库")
    expect(tr("nav.componentsCount", { count: 4 })).toBe("4 个组件")
  })

  it("localizes both plain IPC error keys and structured JSON payloads", () => {
    const rowPayload = JSON.stringify({
      key: "error.financialsRowOverwritten",
      params: { symbol: "NVDA", year: 2027, period: "Q2", basis: "GAAP" },
    })

    syncAppLocale("en")
    expect(localizeIpcError("error.financialsBatchAlreadyUndone")).toBe(
      "This financials batch has already been undone.",
    )
    expect(localizeIpcError(rowPayload)).toBe(
      "NVDA FY2027 Q2 (GAAP) was overwritten by a newer batch and cannot be undone out of order; undo the newer batch first.",
    )
    expect(localizeIpcError("unmapped raw error")).toBe("unmapped raw error")

    syncAppLocale("zh-CN")
    expect(localizeIpcError("error.financialsBatchAlreadyUndone")).toBe("该批次已撤销，无需重复操作")
    expect(localizeIpcError(rowPayload)).toBe(
      "NVDA FY2027 Q2 (GAAP) 已被更新的批次覆盖，无法乱序撤销；请先撤销更新的批次",
    )

    const httpStatusPayload = JSON.stringify({
      key: "error.httpStatus",
      params: { status: "502 Bad Gateway" },
    })
    const controlCharsPayload = JSON.stringify({
      key: "error.envControlChars",
      params: { field: "ai.setup.modelIdLabel" },
    })
    const stalePortfolioPayload = JSON.stringify({
      key: "error.portfolioStaleSnapshot",
      params: { account: "ibkr:U***5555", asOf: "2026-03-29", latest: "2026-03-30" },
    })
    const invalidDatePayload = JSON.stringify({
      key: "error.portfolioInvalidDate",
      params: { field: "asOf", value: "2026-02-30" },
    })
    const cliLoginPayload = JSON.stringify({
      key: "error.cliLoginHint",
      params: { cmd: "agy login" },
    })
    const cliRpcDetailPayload = JSON.stringify({
      key: "error.cliRpcTimeoutDetail",
      params: { cli: "Codex", method: "thread/start", detail: "sqlite lock timeout" },
    })
    syncAppLocale("en")
    expect(localizeIpcMessage(httpStatusPayload)).toBe("Compatible endpoint returned HTTP 502 Bad Gateway.")
    expect(localizeIpcMessage(controlCharsPayload)).toBe(
      "Model ID cannot contain newlines or control characters.",
    )
    expect(localizeIpcMessage(stalePortfolioPayload)).toBe(
      "Account ibkr:U***5555 already has a newer portfolio snapshot (2026-03-30); older snapshot 2026-03-29 cannot overwrite current holdings. Undo the newer sync batch first to roll back.",
    )
    expect(localizeIpcMessage(invalidDatePayload)).toBe(
      "asOf must use YYYY-MM-DD format (received: 2026-02-30).",
    )
    expect(localizeIpcMessage(cliLoginPayload)).toBe(
      "Run `agy login` in a terminal to sign in, then retry in Traday.",
    )
    expect(localizeIpcMessage(cliRpcDetailPayload)).toBe(
      "Codex RPC timed out (thread/start: sqlite lock timeout).",
    )
    expect(localizeIpcError("error.chatBusy")).toBe("This conversation is already generating a reply.")
    syncAppLocale("zh-CN")
    expect(localizeIpcMessage(httpStatusPayload)).toBe("兼容接口返回 HTTP 502 Bad Gateway")
    expect(localizeIpcMessage(controlCharsPayload)).toBe("模型 ID 不能包含换行或控制字符")
    expect(localizeIpcMessage(stalePortfolioPayload)).toBe(
      "账户 ibkr:U***5555 已有更新的持仓快照（2026-03-30），不能用更早的 2026-03-29 覆盖当前持仓；如需回退请先撤销更新的同步批次",
    )
    expect(localizeIpcMessage(invalidDatePayload)).toBe("asOf 日期格式应为 YYYY-MM-DD（收到：2026-02-30）")
    expect(localizeIpcMessage(cliLoginPayload)).toBe(
      "请先在终端运行 `agy login` 完成登录，再回到 Traday 重试",
    )
    expect(localizeIpcMessage(cliRpcDetailPayload)).toBe(
      "Codex 请求超时（thread/start：sqlite lock timeout）",
    )
    expect(localizeIpcError("error.chatBusy")).toBe("这条对话正在生成回复")

    const multiWarn = JSON.stringify([
      "news.warn.finnhubRateLimited",
      { key: "news.warn.yahooMarketUnavailable", params: { detail: "news.warn.feedTooLarge" } },
    ])
    const toolValidationPayload = JSON.stringify({
      key: "error.toolArgsInvalid",
      params: {
        detail: [
          { key: "error.toolValidation.required", params: { field: "positions" } },
          {
            key: "error.toolValidation.enum",
            params: { path: "/positions/0/market" },
          },
          {
            key: "error.toolValidation.type",
            params: { path: "error.toolValidation.root" },
          },
        ],
      },
    })
    const presentValidationPayload = JSON.stringify({
      key: "error.presentValidationFailed",
      params: { detail: "Unknown component HtmlView" },
    })
    const fileActionApprovalPayload = JSON.stringify({
      key: "artifact.approval.fallback.fileAction",
      params: { action: "Edit" },
    })
    syncAppLocale("en")
    expect(localizeIpcMessage(multiWarn)).toBe(
      "Finnhub rate limit reached; kept already-fetched items; Yahoo macro news feed is temporarily unavailable (feed response exceeds the 2 MB limit)",
    )
    expect(localizeIpcMessage(toolValidationPayload)).toBe(
      "Invalid tool arguments: missing required field positions; /positions/0/market is not an allowed value; arguments has an invalid type",
    )
    expect(localizeIpcMessage("error.toolResultTooLarge")).toBe("Result too large; narrow the query scope.")
    expect(localizeIpcMessage("error.toolPendingAction")).toBe(
      "Another pending action is already awaiting confirmation in this turn.",
    )
    expect(localizeIpcMessage(presentValidationPayload)).toBe(
      "OpenUI validation failed: Unknown component HtmlView",
    )
    expect(localizeIpcMessage("artifact.approval.fallback.permissions")).toBe(
      "Request additional permissions",
    )
    expect(localizeIpcMessage("artifact.approval.fallback.mcp")).toBe("MCP service confirmation")
    expect(localizeIpcMessage(fileActionApprovalPayload)).toBe("File action · Edit")
    expect(localizeIpcMessage("Allow reading ~/.config/traday")).toBe("Allow reading ~/.config/traday")
    syncAppLocale("zh-CN")
    expect(localizeIpcMessage(multiWarn)).toBe(
      "Finnhub 触发限流，已保留已获取部分；Yahoo 宏观资讯源暂不可用（资讯源响应超过 2 MB 限制）",
    )
    expect(localizeIpcMessage(toolValidationPayload)).toBe(
      "工具参数校验失败：缺少必填字段 positions；/positions/0/market 不在允许的枚举值范围内；请求参数 字段类型无效",
    )
    expect(localizeIpcMessage("error.toolResultTooLarge")).toBe("返回结果过大，请缩小查询范围")
    expect(localizeIpcMessage("error.toolPendingAction")).toBe("本轮已有待确认的操作，请先完成确认后再继续")
    expect(localizeIpcMessage(presentValidationPayload)).toBe("OpenUI 校验失败：Unknown component HtmlView")
    expect(localizeIpcMessage("artifact.approval.fallback.permissions")).toBe("请求额外权限")
    expect(localizeIpcMessage("artifact.approval.fallback.mcp")).toBe("MCP 服务确认")
    expect(localizeIpcMessage(fileActionApprovalPayload)).toBe("文件操作 · Edit")
    expect(localizeIpcMessage("Allow reading ~/.config/traday")).toBe("Allow reading ~/.config/traday")

    const strictPolicyPayload = JSON.stringify({
      key: "error.portfolioStrictPolicyViolation",
      params: {
        violations: [
          { key: "error.policyViolation.minCash", params: { actual: "10.00", min: "15.00" } },
          {
            key: "error.policyViolation.groupWeight",
            params: {
              label: "HK cap",
              filterKey: "methods.clauses.filter.market",
              filterValue: "HK",
              actual: "35.00",
              bound: "≤ 30.00%",
            },
          },
          {
            key: "error.policyViolation.groupMetadataMissing",
            params: {
              label: "ETF cap",
              filterKey: "methods.clauses.filter.asset_class",
              filterValue: "etf",
              symbols: "QQQ",
            },
          },
          {
            key: "error.policyViolation.researchClaimMissing",
            params: {
              label: "Invalidation",
              symbol: "0700.HK",
              claimKind: "methods.clauses.claimKind.condition_invalidation",
            },
          },
        ],
      },
    })
    syncAppLocale("en")
    expect(localizeIpcMessage(strictPolicyPayload)).toBe(
      "Strict policy violation(s) cannot be waived: Target cash weight 10.00% is below minimum 15.00%; [HK cap] Market=HK weight 35.00% violates ≤ 30.00%; [ETF cap] cannot verify Asset Class=etf because Asset Class metadata is unavailable for: QQQ; [Invalidation] 0700.HK is missing required thesis item (Invalidation Condition).",
    )
    syncAppLocale("zh-CN")
    expect(localizeIpcMessage(strictPolicyPayload)).toBe(
      "触发了严格限制策略，无法自动豁免或保存：目标现金仓位 10.00% 低于下限 15.00%；[HK cap] 市场=HK 合计仓位 35.00% 违反约束 ≤ 30.00%；[ETF cap] 无法校验 资产类别=etf，以下标的缺少资产类别属性：QQQ；[Invalidation] 0700.HK 缺少必备研究要点（证伪条件）。",
    )

    syncAppLocale("en")
    expect(localizeIpcError("error.journalDeleteBlockedByLinks")).toContain("referenced")
    expect(localizeIpcError("error.methodDeleteBlockedByLinks")).toContain("referenced")
    expect(localizeIpcError("error.linkImmutablePlanEdge")).toContain("immutable")
    expect(localizeIpcError("error.portfolioPlanNotFound")).toContain("not found")
    expect(localizeIpcError("error.researchProtocolControlChars")).toContain("control")
    syncAppLocale("zh-CN")
    expect(localizeIpcError("error.journalDeleteBlockedByLinks")).toContain("引用")
    expect(localizeIpcError("error.methodDeleteBlockedByLinks")).toContain("引用")
    expect(localizeIpcError("error.linkImmutablePlanEdge")).toContain("不可变")
    expect(localizeIpcError("error.portfolioPlanNotFound")).toContain("未找到")
    expect(localizeIpcError("error.researchProtocolControlChars")).toContain("控制字符")
  })
})
