import { invoke as call } from "@tauri-apps/api/core"
import { tr, en, type TranslationKey } from "../i18n"

function localizeParam(value: unknown): unknown {
  if (typeof value === "string") {
    return Object.hasOwn(en, value) ? tr(value as TranslationKey) : value
  }
  if (Array.isArray(value)) {
    const parts = value.map((item) => localizeEntry(item) ?? (typeof item === "string" ? item : null))
    if (parts.length > 0 && parts.every((p): p is string => p !== null)) {
      return parts.join(tr("news.warnSep"))
    }
    return value
  }
  if (value && typeof value === "object") {
    return localizeEntry(value) ?? value
  }
  return value
}

function localizeEntry(entry: unknown): string | null {
  if (typeof entry === "string") {
    return Object.hasOwn(en, entry) ? tr(entry as TranslationKey) : null
  }
  if (entry && typeof entry === "object" && !Array.isArray(entry)) {
    const { key, params } = entry as { key?: unknown; params?: unknown }
    if (typeof key === "string" && Object.hasOwn(en, key)) {
      let resolvedParams: Record<string, unknown> | undefined
      if (params && typeof params === "object" && !Array.isArray(params)) {
        resolvedParams = {}
        for (const [k, v] of Object.entries(params as Record<string, unknown>)) {
          resolvedParams[k] = localizeParam(v)
        }
      }
      return tr(key as TranslationKey, resolvedParams)
    }
  }
  return null
}

export function localizeIpcMessage(message: string): string {
  const direct = localizeEntry(message)
  if (direct !== null) return direct
  if (message.startsWith("{") || message.startsWith("[")) {
    try {
      const parsed: unknown = JSON.parse(message)
      if (Array.isArray(parsed)) {
        const parts = parsed.map((item) => localizeEntry(item) ?? (typeof item === "string" ? item : null))
        if (parts.length > 0 && parts.every((p): p is string => p !== null)) {
          return parts.join(tr("news.warnSep"))
        }
      } else {
        const resolved = localizeEntry(parsed)
        if (resolved !== null) return resolved
      }
    } catch {
      // Non-JSON or unrecognized message passes through verbatim.
    }
  }
  return message
}

export function localizeIpcError(error: unknown): unknown {
  if (typeof error !== "string") return error
  return localizeIpcMessage(error)
}

export async function invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await call<T>(name, args)
  } catch (error) {
    throw localizeIpcError(error)
  }
}
