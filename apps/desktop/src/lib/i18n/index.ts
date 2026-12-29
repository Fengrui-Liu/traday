import i18n from "i18next"
import { initReactI18next } from "react-i18next"
import { invoke } from "@tauri-apps/api/core"
import { zhCN } from "./zh-CN"
import { en } from "./en"

export type LocalePref = "system" | "zh-CN" | "en"
export type AppLocale = "zh-CN" | "en"
export type TranslationDict = typeof zhCN
export type TranslationKey = keyof TranslationDict

export function resolveLocale(pref: LocalePref, systemLang?: string): AppLocale {
  if (pref === "zh-CN" || pref === "en") return pref
  if (import.meta.env.MODE === "native" || import.meta.env.VITEST) return "zh-CN"
  const raw = systemLang ?? (typeof navigator !== "undefined" ? navigator.language : "zh-CN")
  return /^zh\b/i.test(raw) ? "zh-CN" : "en"
}

function readInitialLocalePref(): LocalePref {
  try {
    const storage =
      import.meta.env.MODE === "native"
        ? typeof sessionStorage !== "undefined"
          ? sessionStorage
          : undefined
        : typeof localStorage !== "undefined"
          ? localStorage
          : undefined
    const raw = JSON.parse(storage?.getItem("traday.preferences") || "{}")
    if (raw.locale === "zh-CN" || raw.locale === "en" || raw.locale === "system") {
      return raw.locale
    }
  } catch {
    // Ignore storage access errors in non-browser tests.
  }
  return "system"
}

const initialLocale = resolveLocale(readInitialLocalePref())

if (!i18n.isInitialized) {
  void i18n.use(initReactI18next).init({
    resources: {
      "zh-CN": { translation: zhCN },
      en: { translation: en },
    },
    lng: initialLocale,
    fallbackLng: "zh-CN",
    interpolation: { escapeValue: false },
    returnNull: false,
  })
}

if (typeof document !== "undefined") {
  document.documentElement.lang = initialLocale
}

export function getResolvedLocale(): AppLocale {
  return i18n.language === "en" ? "en" : "zh-CN"
}

export function syncAppLocale(pref: LocalePref): AppLocale {
  const next = resolveLocale(pref)
  if (i18n.language !== next) {
    void i18n.changeLanguage(next)
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = next
  }
  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
    void invoke("set_locale", { locale: next }).catch(() => {})
  }
  return next
}

export function tr(key: TranslationKey, options?: Record<string, unknown>): string {
  return (options ? i18n.t(key, options) : i18n.t(key)) as string
}

export { i18n, zhCN, en }
