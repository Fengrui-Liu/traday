import { describe, it, expect } from "vitest"
import { modelsFor, providerFor } from "../src/features/settings/preferences"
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
      label: "已检测到 CLI",
      detail: "/opt/homebrew/bin/codex",
    })
    expect(runtimeStatus(claude, remoteProviders)).toEqual({
      ready: true,
      label: "已检测到 CLI",
      detail: "/opt/homebrew/bin/claude",
    })
    expect(runtimeStatus(agy, remoteProviders)).toEqual({
      ready: false,
      label: "未安装 CLI",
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
