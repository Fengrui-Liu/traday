import { describe, it, expect } from "vitest"
import { modelsFor, parsePreferences, providerFor } from "../src/features/settings/preferences"
import { parseClientApproval } from "../src/features/assistant/approval"
import {
  BROKERAGE_CATALOG,
  formatBrokerageDetail,
  resolveCliBrokerages,
  summarizeCliBrokerages,
} from "../src/features/settings/brokerages"
import {
  RUNTIMES,
  activeRuntimeId,
  runtimeActionLabel,
  runtimeStatus,
} from "../src/features/settings/runtime"

const api = {
  id: "active",
  host: "openrouter.ai",
  model: "anthropic/claude-sonnet-4",
  baseUrl: "https://openrouter.ai/api/v1",
  local: false,
  hasKey: true,
}
const localApi = {
  id: "local-1",
  host: "127.0.0.1",
  model: "qwen2.5:14b",
  baseUrl: "http://127.0.0.1:11434/v1",
  local: true,
  hasKey: false,
}

describe("模型连接选择", () => {
  it("首次打开优先使用本机模型，之后遵循用户选择", () => {
    const models = modelsFor({ codex: true, claude: true, antigravity: true, http: api })
    expect(providerFor(models, "")).toBe("codex")
    expect(providerFor(models, "claude")).toBe("claude")
    expect(providerFor(models, "antigravity")).toBe("antigravity")
    expect(providerFor(models, "http")).toBe("http")
    expect(providerFor(modelsFor({ codex: false, claude: true, antigravity: true, http: api }), "")).toBe(
      "claude",
    )
    expect(providerFor(modelsFor({ codex: false, claude: false, antigravity: true, http: api }), "")).toBe(
      "antigravity",
    )
    expect(providerFor([], "")).toBe("")
  })
  it("上次连接不可用时，不切换至另一服务", () => {
    expect(
      providerFor(modelsFor({ codex: false, claude: true, antigravity: true, http: api }), "codex"),
    ).toBe("")
    expect(
      providerFor(modelsFor({ codex: true, claude: false, antigravity: true, http: api }), "claude"),
    ).toBe("")
    expect(
      providerFor(modelsFor({ codex: true, claude: true, antigravity: false, http: api }), "antigravity"),
    ).toBe("")
    expect(providerFor(modelsFor({ codex: true, claude: true, antigravity: true, http: null }), "http")).toBe(
      "",
    )
  })
  it("区分远程兼容 API、本地服务与三款 CLI 状态与按钮文案", () => {
    expect(modelsFor({ codex: false, claude: false, antigravity: false, http: localApi })).toEqual([
      { id: "http", name: "本地 AI" },
    ])
    expect(modelsFor({ codex: false, claude: false, antigravity: false, http: api })).toEqual([
      { id: "http", name: "兼容 API" },
    ])

    const remoteProviders = {
      codex: true,
      codexPath: "/opt/homebrew/bin/codex",
      claude: true,
      claudePath: "/opt/homebrew/bin/claude",
      antigravity: false,
      antigravityPath: null,
      http: api,
    }
    expect(activeRuntimeId("codex", remoteProviders)).toBe("codex")
    expect(activeRuntimeId("claude", remoteProviders)).toBe("claude")
    expect(activeRuntimeId("http", remoteProviders)).toBe("compatible")
    expect(activeRuntimeId("http", { ...remoteProviders, http: localApi })).toBe("local")

    const [codex, claude, agy, compatible, local] = RUNTIMES
    expect(runtimeStatus(codex, remoteProviders)).toEqual({
      ready: true,
      label: "已安装",
      detail: "/opt/homebrew/bin/codex",
    })
    expect(runtimeStatus(claude, remoteProviders)).toEqual({
      ready: true,
      label: "已安装",
      detail: "/opt/homebrew/bin/claude",
    })
    expect(runtimeStatus(agy, remoteProviders)).toEqual({
      ready: false,
      label: "未安装",
    })
    expect(runtimeStatus(compatible, remoteProviders).ready).toBe(true)
    expect(runtimeStatus(local, remoteProviders).ready).toBe(false)

    expect(runtimeActionLabel(codex, "codex", true, false)).toBe("测试连接")
    expect(runtimeActionLabel(claude, "codex", true, false)).toBe("设为默认")
    expect(runtimeActionLabel(claude, "claude", true, false)).toBe("测试连接")
    expect(runtimeActionLabel(agy, "codex", false, false)).toBe("安装指引")
    expect(runtimeActionLabel(compatible, "codex", true, false)).toBe("管理连接")
    expect(runtimeActionLabel(local, "codex", false, false)).toBe("配置")
  })
})

describe("偏好解析与本机客户端权限信任开关", () => {
  it("默认关闭信任本机客户端权限设置，仅显式布尔 true 才启用", () => {
    expect(parsePreferences(undefined).trustClientPermissions).toBe(false)
    expect(parsePreferences({}).trustClientPermissions).toBe(false)
    expect(parsePreferences({ trustClientPermissions: "true" }).trustClientPermissions).toBe(false)
    expect(parsePreferences({ trustClientPermissions: 1 }).trustClientPermissions).toBe(false)
    expect(parsePreferences({ trustClientPermissions: true }).trustClientPermissions).toBe(true)
  })
})

describe("内联客户端授权卡片解析", () => {
  it("忽略未完成的流式 JSON，并在完整参数到达后即刻渲染待确认状态", () => {
    expect(parseClientApproval({ args: '{"approvalId":"a1"', response: null })).toBeNull()
    expect(parseClientApproval({ args: "{}", response: null })).toBeNull()

    const pending = parseClientApproval({
      args: JSON.stringify({
        approvalId: "run-1-approval-1",
        runId: "run-1",
        provider: "claude",
        kind: "mcp",
        serverName: "ibkr",
        toolName: "get_positions",
        title: "ibkr · get_positions",
        arguments: '{"account":"U12345"}',
        allowSession: true,
      }),
      response: null,
    })
    expect(pending).toEqual({
      request: {
        approvalId: "run-1-approval-1",
        runId: "run-1",
        provider: "claude",
        kind: "mcp",
        serverName: "ibkr",
        toolName: "get_positions",
        title: "ibkr · get_positions",
        detail: undefined,
        arguments: '{"account":"U12345"}',
        url: undefined,
        allowSession: true,
      },
      resolution: null,
    })

    const resolved = parseClientApproval({
      args: JSON.stringify({
        approvalId: "run-1-approval-2",
        runId: "run-1",
        provider: "codex",
        kind: "unknown_kind",
        title: "Custom Action",
      }),
      response: JSON.stringify({
        approvalId: "run-1-approval-2",
        decision: "allow_session",
        status: "resolved",
      }),
    })
    expect(resolved?.request.kind).toBe("tool")
    expect(resolved?.request.allowSession).toBe(false)
    expect(resolved?.resolution).toEqual({
      approvalId: "run-1-approval-2",
      decision: "allow_session",
      status: "resolved",
    })
  })
})

describe("CLI 券商连接解析与状态汇总", () => {
  it("区分已配置与可配置券商，按状态排序并兼容自定义券商 MCP", () => {
    const report = {
      installed: true,
      source: "rpc+config",
      items: [
        {
          brokerId: "robinhood",
          serverName: "Robinhood",
          connectionType: "connector" as const,
          status: "needs_auth" as const,
          detailKind: "oauth_required" as const,
          authUrl: "https://chatgpt.com/apps/robinhood",
        },
        {
          brokerId: "ibkr",
          serverName: "ibkr",
          connectionType: "mcp" as const,
          status: "connected" as const,
          toolCount: 4,
          detailKind: "ready_tools" as const,
        },
        {
          brokerId: "custom:webull",
          serverName: "webull-mcp",
          connectionType: "mcp" as const,
          status: "error" as const,
          detailKind: "loopback_offline" as const,
          port: 8787,
        },
      ],
    }

    const resolved = resolveCliBrokerages("codex", report)
    expect(resolved.configured.map((c) => c.brokerId)).toEqual(["ibkr", "robinhood", "custom:webull"])
    expect(resolved.configured[0].protocolLabel).toBe("MCP")
    expect(resolved.configured[0].detailText).toBe("已就绪（4 个工具）")
    expect(resolved.configured[1].protocolLabel).toBe("Connector")
    expect(resolved.configured[2].displayName).toBe("webull-mcp")
    expect(resolved.configured[2].detailText).toContain("8787")

    // Configured catalog brokers must be removed from available chips
    const availableIds = resolved.available.map((b) => b.id)
    expect(availableIds).not.toContain("ibkr")
    expect(availableIds).not.toContain("robinhood")
    expect(availableIds.length).toBe(BROKERAGE_CATALOG.length - 2)

    const summary = summarizeCliBrokerages("codex", report)
    expect(summary).toEqual({
      connected: 1,
      needsAuth: 1,
      configuredOnly: 0,
      error: 1,
      totalConfigured: 3,
      available: BROKERAGE_CATALOG.length - 2,
    })
  })

  it("未检测到任何配置时全部展示为可配置，并正确格式化配置提示", () => {
    const resolved = resolveCliBrokerages("antigravity", {
      installed: true,
      source: "config",
      items: [],
    })
    expect(resolved.configured).toEqual([])
    expect(resolved.available.length).toBe(BROKERAGE_CATALOG.length)

    expect(
      formatBrokerageDetail({
        brokerId: "futu",
        serverName: "futu",
        connectionType: "mcp",
        status: "configured",
        detailKind: "config_unverified",
        transportHint: "uvx futu-mcp-server",
      }),
    ).toBe("uvx futu-mcp-server · 调用时核验")
  })
})
