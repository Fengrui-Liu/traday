import { tr } from "../../lib/i18n"
import type { ProvidersSnapshot } from "../../lib/ipc"

export type CliRuntimeId = "codex" | "claude" | "antigravity"
export type RuntimeId = CliRuntimeId | "compatible" | "local"
export type InlineFeedback = { kind: "ok" | "err"; message: string } | null

export type RuntimeSpec = {
  id: RuntimeId
  providerId: CliRuntimeId | "http"
  isCLI: boolean
  guideUrl: string
}

export const RUNTIMES: RuntimeSpec[] = [
  {
    id: "codex",
    providerId: "codex",
    isCLI: true,
    guideUrl: "https://learn.chatgpt.com/docs/cli",
  },
  {
    id: "claude",
    providerId: "claude",
    isCLI: true,
    guideUrl: "https://code.claude.com/docs/en/setup",
  },
  {
    id: "antigravity",
    providerId: "antigravity",
    isCLI: true,
    guideUrl: "https://antigravity.google/docs/install/?tab=cli",
  },
  {
    id: "compatible",
    providerId: "http",
    isCLI: false,
    guideUrl: "https://openrouter.ai/docs/quickstart",
  },
  {
    id: "local",
    providerId: "http",
    isCLI: false,
    guideUrl: "https://docs.ollama.com/api/openai-compatibility",
  },
]

export function cliDetection(
  id: CliRuntimeId,
  providers: ProvidersSnapshot,
): { ready: boolean; path?: string } {
  if (id === "codex") return { ready: Boolean(providers.codex), path: providers.codexPath ?? undefined }
  if (id === "claude") return { ready: Boolean(providers.claude), path: providers.claudePath ?? undefined }
  return { ready: Boolean(providers.antigravity), path: providers.antigravityPath ?? undefined }
}

export function activeRuntimeId(provider: string, providers: ProvidersSnapshot): RuntimeId | null {
  if (provider === "codex" || provider === "claude" || provider === "antigravity") {
    return cliDetection(provider, providers).ready ? provider : null
  }
  if (provider === "http" && providers.http) {
    return providers.http.local ? "local" : "compatible"
  }
  return null
}

export function runtimeStatus(
  runtime: RuntimeSpec,
  providers: ProvidersSnapshot,
): { ready: boolean; label: string; detail?: string } {
  if (runtime.isCLI) {
    const { ready, path } = cliDetection(runtime.id as CliRuntimeId, providers)
    return ready
      ? { ready: true, label: tr("ai.cliDetected"), detail: path }
      : { ready: false, label: tr("ai.cliNotInstalled") }
  }
  const http = providers.http
  const wantLocal = runtime.id === "local"
  if (http && Boolean(http.local) === wantLocal) {
    return { ready: true, label: http.model, detail: `${http.model} · ${http.host}` }
  }
  return { ready: false, label: tr("ai.notConfigured") }
}

export function runtimeActionLabel(
  runtime: RuntimeSpec,
  active: RuntimeId | null,
  ready: boolean,
  testing: boolean,
): string {
  if (testing) return tr("ai.checking")
  if (runtime.isCLI) {
    if (!ready) return tr("ai.installGuide")
    return active === runtime.id ? tr("ai.testConnection") : tr("ai.setDefault")
  }
  return ready ? tr("ai.manageConnection") : tr("ai.configure")
}

export function runtimeCopy(id: RuntimeId) {
  return {
    title: tr(`ai.${id}.title`),
    subscription: tr(`ai.${id}.subscription`),
    method: tr(`ai.${id}.method`),
    notes: tr(`ai.${id}.notes`),
    installHint:
      id === "codex" || id === "claude" || id === "antigravity" ? tr(`ai.${id}.installHint`) : undefined,
  }
}
