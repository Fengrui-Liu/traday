import { describe, expect, it } from "vitest"
import { en, getResolvedLocale, resolveLocale, syncAppLocale, tr, zhCN } from "../src/lib/i18n"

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
})
