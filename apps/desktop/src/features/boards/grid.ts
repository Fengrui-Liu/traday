import {
  getAllCollisions,
  sortLayoutItemsByRowCol,
  verticalCompactor,
  type Layout,
  type LayoutItem,
} from "react-grid-layout/core"
import type { PanelBox } from "../../openui/guide"

export const columns = 24
export const gap = 12
export const unit = 24
export const limits = { minW: 6, minH: 8, maxH: 96 }
export function gridItem(id: string, { x, y, w, h }: PanelBox): LayoutItem {
  return { i: id, x, y, w, h, ...limits }
}
export function sameBox(a: PanelBox, b: PanelBox) {
  return a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h
}
export function validateBox({ x, y, w, h }: PanelBox) {
  if (
    ![x, y, w, h].every(Number.isSafeInteger) ||
    x < 0 ||
    y < 0 ||
    y > 10000 ||
    w < limits.minW ||
    x + w > columns ||
    h < limits.minH ||
    h > limits.maxH
  )
    throw Error("卡片布局超出范围，请检查位置和宽高")
}
// Use the same built-in compactor as GridLayout for non-pointer edits.
export function arrange(items: Layout, autoArrange: boolean, priority?: ReadonlySet<string>) {
  return autoArrange ? verticalCompactor.compact(items, columns) : settle(items, priority)
}
// Preserve deliberate gaps. Only push colliding rectangles down, never
// redistribute a neighbour's size or compact unrelated panels upward.
function settle(items: Layout, priority: ReadonlySet<string> = new Set()) {
  const ordered = sortLayoutItemsByRowCol(items)
  const placed: LayoutItem[] = []
  for (const item of ordered.sort((a, b) => Number(priority.has(b.i)) - Number(priority.has(a.i)))) {
    const next = { ...item }
    for (;;) {
      const hits = getAllCollisions(placed, next)
      if (!hits.length) break
      next.y = Math.max(...hits.map((other) => other.y + other.h))
    }
    placed.push(next)
  }
  return placed
}
export function place(items: Layout, changed: LayoutItem, autoArrange: boolean) {
  return arrange(
    items.map((item) => (item.i === changed.i ? changed : item)),
    autoArrange,
    new Set([changed.i]),
  )
}
