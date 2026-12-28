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
}
const defaults: Preferences = {
  start: "last",
  locale: "system",
  newsTranslate: "ai",
  provider: "",
  suggest: true,
  useMethods: true,
}
export const workspacePrefs = () => (import.meta.env.MODE === "native" ? sessionStorage : localStorage)
const key = "traday.preferences"
function readPreferences(): Preferences {
  try {
    const raw = JSON.parse(workspacePrefs().getItem(key) || "{}")
    return {
      start: ["boards", "journal", "news", "methods"].includes(raw.start) ? raw.start : "last",
      locale: raw.locale === "zh-CN" || raw.locale === "en" ? raw.locale : "system",
      newsTranslate:
        raw.newsTranslate === "off" || raw.newsTranslate === "macos" || raw.newsTranslate === "ai"
          ? raw.newsTranslate
          : "ai",
      provider:
        raw.provider === "codex" ||
        raw.provider === "claude" ||
        raw.provider === "antigravity" ||
        raw.provider === "http"
          ? raw.provider
          : "",
      suggest: raw.suggest !== false,
      useMethods: raw.useMethods !== false,
    }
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
