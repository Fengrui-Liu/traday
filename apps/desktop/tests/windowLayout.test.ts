import { describe, expect, it } from "vitest"
import { compactBelow, railWidth, panelSize } from "../src/app/windowLayout"

describe("窗口栏位", () => {
  it("常规窗口只给折叠后的左栏留位置，右栏按原版比例分配", () => {
    const { width } = panelSize(1320, "browsing", true)
    expect(1320 - railWidth - width).toBe(929)
    expect(panelSize(1700, "browsing", true).width).toBe(368)
    expect(panelSize(1100, "browsing", true).width).toBe(294)
  })
  it("收窄时限制面板宽度，恢复窗口后继续使用用户选择", () => {
    const preferred = 470
    expect(panelSize(1000, "editing", true, preferred).width).toBe(328)
    expect(panelSize(1320, "editing", true, preferred).width).toBe(preferred)
    expect(panelSize(compactBelow, "browsing", true).width).toBe(272)
    expect(panelSize(1100, "browsing", false, 999).width).toBe(519)
  })
  it("浮层保留可点击的下层区域，过小时保护对话输入", () => {
    expect(panelSize(580, "floating", true, 0).width).toBe(272)
    expect(panelSize(580, "floating", true).width).toBe(360)
    expect(panelSize(580, "floating", true, 730).width).toBe(548)
  })
})
