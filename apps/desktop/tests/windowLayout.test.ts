import { describe, expect, it } from "vitest"
import {
  compactBelow,
  maxAssistantWidth,
  minAssistantWidth,
  minMainWidth,
  minWindowWidth,
  railWidth,
  panelSize,
  readPanelWidth,
  writePanelWidth,
  type WidthStorage,
} from "../src/app/windowLayout"

function memoryStorage(initial: Record<string, string> = {}): WidthStorage {
  const store = new Map(Object.entries(initial))
  return {
    getItem: (key) => store.get(key) ?? null,
    setItem: (key, value) => {
      store.set(key, value)
    },
    removeItem: (key) => {
      store.delete(key)
    },
  }
}

describe("窗口栏位", () => {
  it("常规窗口只给折叠后的左栏留位置，右栏按原版比例分配", () => {
    const { width } = panelSize(1320, "docked")
    expect(1320 - railWidth - width).toBe(929)
    expect(panelSize(1700, "docked").width).toBe(368)
    expect(panelSize(1100, "docked").width).toBe(294)
  })
  it("所有停靠页面统一约束功能区最小宽度与助手栏最大最小宽度", () => {
    const preferred = 470
    expect(compactBelow).toBe(railWidth + minMainWidth + minAssistantWidth)
    expect(panelSize(1100, "docked", preferred).width).toBe(324)
    expect(1100 - railWidth - panelSize(1100, "docked", preferred).width).toBe(minMainWidth)
    expect(panelSize(1320, "docked", preferred).width).toBe(preferred)
    expect(panelSize(compactBelow, "docked").width).toBe(minAssistantWidth)
    expect(compactBelow - railWidth - panelSize(compactBelow, "docked").width).toBe(minMainWidth)
    expect(panelSize(1920, "docked", 999).width).toBe(maxAssistantWidth)
    expect(panelSize(1320, "docked", 0).width).toBe(minAssistantWidth)
    expect(minWindowWidth - railWidth).toBeGreaterThanOrEqual(minMainWidth)
  })
  it("浮层保留可点击的下层区域，并遵守助手栏最小与最大宽度", () => {
    expect(panelSize(minWindowWidth, "floating", 0).width).toBe(minAssistantWidth)
    expect(panelSize(minWindowWidth, "floating").width).toBe(360)
    expect(panelSize(minWindowWidth, "floating", 730).width).toBe(maxAssistantWidth)
    expect(panelSize(580, "floating", 730).width).toBe(548)
  })
  it("停靠宽度统一保存并兼容迁移旧的浏览/编辑宽度", () => {
    const fromBrowsing = memoryStorage({
      "assistant.width.browsing": "410",
      "assistant.width.editing": "320",
    })
    expect(readPanelWidth(fromBrowsing, "docked")).toBe(410)

    const fromEditing = memoryStorage({ "assistant.width.editing": "340" })
    expect(readPanelWidth(fromEditing, "docked")).toBe(340)

    writePanelWidth(fromBrowsing, "docked", 380)
    expect(readPanelWidth(fromBrowsing, "docked")).toBe(380)
    expect(fromBrowsing.getItem("assistant.width.browsing")).toBeNull()
    expect(fromBrowsing.getItem("assistant.width.editing")).toBeNull()

    writePanelWidth(fromBrowsing, "docked")
    expect(readPanelWidth(fromBrowsing, "docked")).toBeUndefined()
  })
})
