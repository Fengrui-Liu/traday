import { useEffect, useState } from "react"
import { connections, type ProvidersSnapshot } from "../../lib/ipc"
import { syncAppLocale, tr, type LocalePref } from "../../lib/i18n"

export type Page = "boards" | "journal" | "news" | "methods" | "settings"
export type NewsTranslateMode = "off" | "macos" | "ai"
export type Preferences = {
  start: "last" | "boards" | "journal" | "news" | "methods"
  locale: LocalePref
  newsTranslate: NewsTranslateMode
  provider: string
  suggest: boolean
  useMethods: boolean
  trustClientPermissions: boolean
}
const defaults: Preferences = {
  start: "last",
  locale: "system",
  newsTranslate: "ai",
  provider: "",
  suggest: true,
  useMethods: true,
  trustClientPermissions: false,
}
export const workspacePrefs = () => (import.meta.env.MODE === "native" ? sessionStorage : localStorage)
const key = "traday.preferences"
export function parsePreferences(raw: Record<string, unknown> | null | undefined): Preferences {
  if (!raw || typeof raw !== "object") return defaults
  const start = raw.start
  const locale = raw.locale
  const newsTranslate = raw.newsTranslate
  const provider = raw.provider
  return {
    start:
      start === "boards" || start === "journal" || start === "news" || start === "methods" ? start : "last",
    locale: locale === "zh-CN" || locale === "en" ? locale : "system",
    newsTranslate:
      newsTranslate === "off" || newsTranslate === "macos" || newsTranslate === "ai" ? newsTranslate : "ai",
    provider:
      provider === "codex" || provider === "claude" || provider === "antigravity" || provider === "http"
        ? provider
        : "",
    suggest: raw.suggest !== false,
    useMethods: raw.useMethods !== false,
    trustClientPermissions: raw.trustClientPermissions === true,
  }
}
function readPreferences(): Preferences {
  try {
    return parsePreferences(JSON.parse(workspacePrefs().getItem(key) || "{}"))
  } catch {
    return defaults
  }
}
export function modelsFor(providers: ProvidersSnapshot) {
  return [
    ...(providers.codex ? [{ id: "codex", name: tr("model.codex") }] : []),
    ...(providers.claude ? [{ id: "claude", name: tr("model.claude") }] : []),
    ...(providers.antigravity ? [{ id: "antigravity", name: tr("model.antigravity") }] : []),
    ...(providers.http
      ? [{ id: "http", name: providers.http.local ? tr("model.localAi") : tr("model.compatibleApi") }]
      : []),
  ]
}
// Remember the selected provider, even if it was selected by default at first launch.
// Losing that connection must never route a question to another service.
export function providerFor(models: ReturnType<typeof modelsFor>, requested: string) {
  return requested ? (models.find((m) => m.id === requested)?.id ?? "") : (models[0]?.id ?? "")
}

export function usePreferences(initial: ProvidersSnapshot) {
  const [prefs, save] = useState(readPreferences)
  const [providers, setProviders] = useState(initial)
  const models = modelsFor(providers)
  const provider = providerFor(models, prefs.provider)
  useEffect(() => {
    if (provider && !prefs.provider) patch({ provider })
  }, [provider, prefs.provider])
  useEffect(() => {
    syncAppLocale(prefs.locale)
  }, [prefs.locale])
  function patch(changes: Partial<Preferences>) {
    const next = { ...prefs, ...changes }
    workspacePrefs().setItem(key, JSON.stringify(next))
    save(next)
  }
  return {
    prefs,
    patch,
    providers,
    models,
    provider,
    applyProviders: (next: ProvidersSnapshot) => setProviders(next),
    refresh: async () => {
      const next = await connections()
      setProviders(next)
      return next
    },
  }
}
export type PreferencesState = ReturnType<typeof usePreferences>
