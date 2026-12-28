import { invoke as call } from "@tauri-apps/api/core"
import { tr, en, type TranslationKey } from "../i18n"

export function localizeIpcError(error: unknown): unknown {
  if (typeof error !== "string") return error
  if (Object.hasOwn(en, error)) return tr(error as TranslationKey)
  if (error.startsWith("{")) {
    try {
      const parsed = JSON.parse(error) as { key?: unknown; params?: unknown }
      if (typeof parsed?.key === "string" && Object.hasOwn(en, parsed.key)) {
        const params =
          parsed.params && typeof parsed.params === "object" && !Array.isArray(parsed.params)
            ? (parsed.params as Record<string, unknown>)
            : undefined
        return tr(parsed.key as TranslationKey, params)
      }
    } catch {
      // Non-JSON or unrecognized error string passes through verbatim.
    }
  }
  return error
}

export async function invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await call<T>(name, args)
  } catch (error) {
    throw localizeIpcError(error)
  }
}
