// Match TodayBoard and WorkspaceSidebarState. The expanded rail never takes canvas space.
export const compactBelow = 930
export const railWidth = 56
export type PanelMode = "floating" | "editing" | "browsing"

export function panelSize(windowWidth: number, mode: PanelMode, board: boolean, preferred?: number) {
  const floating = mode === "floating"
  const min = 272
  const reserved = floating ? 32 : board ? railWidth + 615 + 1 : 580 + 1
  const max = Math.max(min, windowWidth - reserved)
  const ideal = floating ? 360 : Math.min(368, Math.max(294, windowWidth * 0.254))
  const width = Math.round(Math.min(max, Math.max(min, preferred ?? ideal)))
  return { min, max, width }
}
