// Match TodayBoard and WorkspaceSidebarState. The expanded rail never takes canvas space.
export const railWidth = 56
export const minMainWidth = 720
export const maxBoardContentWidth = 1440
export const minAssistantWidth = 280
export const maxAssistantWidth = 600
export const minWindowWidth = 800
// Switch the assistant to a floating drawer once docked mode can no longer keep
// both the main workspace (>= minMainWidth) and assistant (>= minAssistantWidth).
export const compactBelow = railWidth + minMainWidth + minAssistantWidth
export type PanelMode = "floating" | "docked"

export type WidthStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">

const legacyDockedWidthKeys = ["assistant.width.browsing", "assistant.width.editing"] as const

function parseWidth(storage: Pick<Storage, "getItem">, key: string) {
  const value = Number(storage.getItem(key))
  return Number.isFinite(value) && value > 0 ? value : undefined
}

export function readPanelWidth(storage: Pick<Storage, "getItem">, mode: PanelMode) {
  const current = parseWidth(storage, "assistant.width." + mode)
  if (current !== undefined || mode !== "docked") return current
  for (const key of legacyDockedWidthKeys) {
    const legacy = parseWidth(storage, key)
    if (legacy !== undefined) return legacy
  }
  return undefined
}

export function writePanelWidth(storage: WidthStorage, mode: PanelMode, width?: number) {
  const key = "assistant.width." + mode
  if (width === undefined) storage.removeItem(key)
  else storage.setItem(key, String(width))
  if (mode === "docked") {
    for (const legacyKey of legacyDockedWidthKeys) storage.removeItem(legacyKey)
  }
}

export function panelSize(windowWidth: number, mode: PanelMode, preferred?: number) {
  const floating = mode === "floating"
  const min = minAssistantWidth
  const reserved = floating ? 32 : railWidth + minMainWidth
  const max = Math.min(maxAssistantWidth, Math.max(min, windowWidth - reserved))
  const ideal = floating ? 360 : Math.min(368, Math.max(294, windowWidth * 0.254))
  const width = Math.round(Math.min(max, Math.max(min, preferred ?? ideal)))
  return { min, max, width }
}
