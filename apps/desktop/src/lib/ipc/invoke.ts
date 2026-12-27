import { invoke as call } from "@tauri-apps/api/core"
import { tr, en, type TranslationKey } from "../i18n"

export async function invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await call<T>(name, args)
  } catch (error) {
    if (typeof error === "string" && Object.hasOwn(en, error)) throw tr(error as TranslationKey)
    throw error
  }
}
