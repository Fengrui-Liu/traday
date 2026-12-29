import { tr } from "../../lib/i18n"
import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
  type RefObject,
} from "react"
import {
  GridLayout,
  noCompactor,
  verticalCompactor,
  useContainerWidth,
  type Compactor,
  type EventCallback,
  type Layout,
  type ResizeHandleAxis,
} from "react-grid-layout"
import { columns, gap, gridItem, limits, place, sameBox, unit } from "./grid"
import type { PanelView } from "../../openui/guide"

export const GridEditContext = createContext<{
  autoArrange: boolean
  commit: (layout: Layout) => void
  focus: RefObject<string>
  selected: string
  select: (id: string) => void
} | null>(null)

const handles: ResizeHandleAxis[] = ["se", "s", "e", "w", "sw", "n", "nw", "ne"]
function handle(axis: ResizeHandleAxis, ref: Ref<HTMLElement>) {
  const corner = axis === "se"
  const label =
    axis.length === 2
      ? tr("board.resizeBoth")
      : ["e", "w"].includes(axis)
        ? tr("board.resizeWidth")
        : tr("board.resizeHeight")
  return (
    <span
      ref={ref}
      className={"react-resizable-handle react-resizable-handle-" + axis}
      title={corner ? tr("board.resizeHint") : label}
      tabIndex={corner ? 0 : undefined}
      role={corner ? "group" : undefined}
      aria-label={corner ? label : undefined}
      aria-keyshortcuts={corner ? "ArrowLeft ArrowRight ArrowUp ArrowDown" : undefined}
      aria-hidden={!corner}
    />
  )
}

export function DashboardGrid({ items }: { items: PanelView[] }) {
  const edit = useContext(GridEditContext)
  const { containerRef, width, mounted, measureWidth } = useContainerWidth({ debounceTimeout: 1 })
  // The available width can also change when an edit adds a scrollbar.
  const editing = !!edit
  useLayoutEffect(measureWidth, [measureWidth, editing])
  useEffect(() => {
    window.addEventListener("resize", measureWidth)
    return () => window.removeEventListener("resize", measureWidth)
  }, [measureWidth])
  useLayoutEffect(() => {
    if (!edit?.focus.current.endsWith("/corner")) return
    const id = edit.focus.current.slice(0, -7)
    const corner = containerRef.current?.querySelector<HTMLElement>(
      '[data-panel="' + CSS.escape(id) + '"] .react-resizable-handle-se',
    )
    if (corner) {
      edit.focus.current = ""
      corner.focus({ preventScroll: true })
    }
  })
  const gesture = useRef<{ id: string; original: Layout } | null>(null)
  const [active, setActive] = useState("")
  const [generation, reset] = useState(0)
  // Recompute from the gesture's starting layout on each frame so reversing
  // direction restores every displaced card before the mouse is released.
  const freeCompactor = useMemo<Compactor>(
    () => ({
      ...noCompactor,
      allowOverlap: true,
      compact(layout, cols) {
        const drag = gesture.current
        const target = drag && layout.find((item) => item.i === drag.id)
        return drag && target ? place(drag.original, target, false) : noCompactor.compact(layout, cols)
      },
    }),
    [],
  )
  const begin: EventCallback = (layout, item) => {
    if (!edit || !item) return
    gesture.current = { id: item.i, original: layout.map((l) => ({ ...l })) }
    edit.select(item.i)
    setActive(item.i)
  }
  const finish: EventCallback = (layout) => {
    const drag = gesture.current
    gesture.current = null
    setActive("")
    if (!edit || !drag) return
    edit.commit(layout)
  }
  useEffect(() => {
    if (!active) return
    function cancel() {
      gesture.current = null
      setActive("")
      reset((n) => n + 1)
    }
    function escape(e: globalThis.KeyboardEvent) {
      if (e.key !== "Escape") return
      e.preventDefault()
      e.stopPropagation()
      cancel()
    }
    window.addEventListener("keydown", escape, true)
    window.addEventListener("blur", cancel)
    return () => {
      window.removeEventListener("keydown", escape, true)
      window.removeEventListener("blur", cancel)
    }
  }, [active])
  function key(e: KeyboardEvent, item: PanelView) {
    if (!edit || active || e.metaKey || e.altKey || e.ctrlKey) return
    const origin = e.target as Element
    const resize = origin.matches(".react-resizable-handle-se")
    if (!resize && !origin.matches(".grip")) return
    const dx = Number(e.key === "ArrowRight") - Number(e.key === "ArrowLeft")
    const dy = Number(e.key === "ArrowDown") - Number(e.key === "ArrowUp")
    if (!dx && !dy) return
    e.preventDefault()
    e.stopPropagation()
    const { x, y, w, h, id } = item
    const box = resize
      ? {
          x,
          y,
          w: Math.min(columns - x, Math.max(limits.minW, w + dx)),
          h: Math.min(limits.maxH, Math.max(limits.minH, h + dy)),
        }
      : { x: Math.max(0, Math.min(columns - w, x + dx)), y: Math.max(0, y + dy), w, h }
    if (sameBox(box, item)) return
    edit.focus.current = id + (resize ? "/corner" : "/grip")
    edit.select(id)
    edit.commit(place(layout, gridItem(id, box), edit.autoArrange))
  }
  // Narrow read-only previews stack without changing the saved desktop grid.
  const stacked = !edit && width < 600
  const ordered = [...items].sort((a, b) => a.y - b.y || a.x - b.x)
  let bottom = 0
  const layout = ordered.map((item) => {
    const rect = gridItem(item.id, item)
    if (stacked) {
      rect.x = 0
      rect.w = columns
      rect.y = bottom
      bottom += rect.h
    }
    return rect
  })
  return (
    <div
      className="board-grid"
      ref={containerRef}
      data-editing={edit ? true : undefined}
      data-active={active || undefined}
      data-stacked={stacked || undefined}
    >
      {mounted && width > 0 && (
        <GridLayout
          key={generation}
          width={width}
          gridConfig={{ cols: columns, rowHeight: unit - gap, margin: [gap, gap], containerPadding: [0, 0] }}
          dragConfig={{
            enabled: !!edit,
            handle: ".openui-dashboard-card-head,.grip,.unavailable-title,.tile-tools.editing",
            cancel:
              ".openui-dashboard-card-controls,button,input,select,textarea,a,[role=button],[contenteditable=true]",
            allowMobileScroll: true,
          }}
          resizeConfig={{ enabled: !!edit, handles: edit ? handles : [], handleComponent: handle }}
          layout={layout}
          compactor={edit?.autoArrange ? verticalCompactor : freeCompactor}
          onDragStart={begin}
          onResizeStart={begin}
          onDragStop={finish}
          onResizeStop={finish}
        >
          {ordered.map((item) => (
            <div
              key={item.id}
              data-panel={item.id}
              className="grid-panel"
              data-selected={edit?.selected === item.id || undefined}
              onPointerDownCapture={() => edit?.select(item.id)}
              onFocusCapture={() => edit?.select(item.id)}
              onKeyDown={(e) => key(e, item)}
            >
              {item.content}
            </div>
          ))}
        </GridLayout>
      )}
    </div>
  )
}
