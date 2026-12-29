import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { PanelLeft, PanelRight, RotateCw, Search } from "lucide-react"
import { IconButton } from "@openuidev/react-ui"
import { workspacePrefs } from "../features/settings/preferences"
import { compactBelow, panelSize, readPanelWidth, writePanelWidth, type PanelMode } from "./windowLayout"

export type WindowChrome = ReturnType<typeof useWindowChrome>
export function useWindowChrome() {
  const [expanded, expand] = useState(false)
  const [compact, setCompact] = useState(() => window.innerWidth < compactBelow)
  const [docked, dock] = useState(true)
  const [drawer, float] = useState(false)
  const [inactive, setInactive] = useState(false)
  const [fullscreen, setFullscreen] = useState(false)
  const pending = useRef<number>(0)
  const open = compact ? drawer : docked
  const setOpen = compact ? float : dock

  function sidebar(show: boolean) {
    clearTimeout(pending.current)
    expand(show)
  }
  function hover(inside: boolean) {
    clearTimeout(pending.current)
    if (expanded === inside) return
    pending.current = window.setTimeout(
      () => {
        if (inside && document.querySelector('[role="dialog"],[role="menu"],[role="listbox"]')) return
        expand(inside)
      },
      inside ? 160 : 140,
    )
  }
  function dismiss() {
    sidebar(false)
    float(false)
  }
  useEffect(() => {
    const media = matchMedia("(width < " + compactBelow + "px)")
    const resize = () => {
      setCompact(media.matches)
      float(false)
    }
    const onBlur = () => {
      sidebar(false)
      setInactive(true)
    }
    const onFocus = () => setInactive(false)
    media.addEventListener("change", resize)
    window.addEventListener("blur", onBlur)
    window.addEventListener("focus", onFocus)
    return () => {
      media.removeEventListener("change", resize)
      window.removeEventListener("blur", onBlur)
      window.removeEventListener("focus", onFocus)
      clearTimeout(pending.current)
    }
  }, [])
  useEffect(() => {
    if (!navigator.platform.startsWith("Mac") || !("__TAURI_INTERNALS__" in window)) return
    let active = true
    let unlisten: (() => void) | undefined
    void import("@tauri-apps/api/window")
      .then(async ({ getCurrentWindow }) => {
        const win = getCurrentWindow()
        const sync = async () => {
          try {
            const fs = await win.isFullscreen()
            if (active) setFullscreen(fs)
          } catch {
            /* ignore outside Tauri runtime */
          }
        }
        await sync()
        unlisten = await win.onResized(() => {
          void sync()
        })
      })
      .catch(() => {
        /* ignore outside Tauri runtime */
      })
    return () => {
      active = false
      unlisten?.()
    }
  }, [])
  return {
    compact,
    expanded,
    open,
    inactive,
    fullscreen,
    sidebar,
    hover,
    dismiss,
    floating: compact && open,
    toggleSidebar: () => {
      float(false)
      sidebar(!expanded)
    },
    assistant: (show: boolean) => {
      sidebar(false)
      setOpen(show)
    },
  }
}

export type ToolbarUpdate = {
  label: string
  title: string
  disabled: boolean
  onClick: () => void
}

export function WindowToolbar({
  chrome,
  search,
  update,
}: {
  chrome: WindowChrome
  search: () => void
  update?: ToolbarUpdate
}) {
  const { t } = useTranslation()
  const sidebar = chrome.expanded ? t("nav.closeSidebar") : t("nav.openSidebar")
  const assistant = chrome.open ? t("nav.closeAssistant") : t("nav.openAssistant")
  return (
    <header
      className="window-toolbar"
      role="toolbar"
      aria-label={t("nav.toolbarAria")}
      data-mac={navigator.platform.startsWith("Mac")}
      data-fullscreen={chrome.fullscreen}
      data-inactive={chrome.inactive}
      data-tauri-drag-region=""
    >
      <IconButton
        variant="tertiary"
        size="small"
        className="chrome-toggle"
        icon={<PanelLeft size={17} />}
        aria-label={sidebar}
        aria-controls="workspace-nav"
        aria-expanded={chrome.expanded}
        aria-keyshortcuts="Alt+Meta+S"
        title={sidebar + "　⌥⌘S"}
        onClick={chrome.toggleSidebar}
      />
      <button
        className="workspace-finder"
        aria-label={t("nav.searchGo")}
        aria-keyshortcuts="Meta+K"
        title={t("nav.searchButtonTitle")}
        onClick={search}
      >
        <Search size={14} />
        <span>{t("nav.search")}</span>
        <kbd>⌘K</kbd>
      </button>
      <div className="window-toolbar-end">
        {update && (
          <button
            type="button"
            className="chrome-update-btn"
            disabled={update.disabled}
            title={update.title}
            aria-label={update.label}
            onClick={update.onClick}
          >
            <RotateCw size={13} aria-hidden="true" />
            <span>{update.label}</span>
          </button>
        )}
        <IconButton
          variant="tertiary"
          size="small"
          className="chrome-toggle"
          icon={<PanelRight size={17} />}
          aria-label={assistant}
          aria-controls="research-assistant"
          aria-expanded={chrome.open}
          aria-keyshortcuts="Alt+Meta+I"
          title={assistant + "　⌥⌘I"}
          onClick={() => chrome.assistant(!chrome.open)}
        />
      </div>
    </header>
  )
}

type Drag = { id: number; start: number; width: number; mode: PanelMode }

export function AssistantPane({ chrome, children }: { chrome: WindowChrome; children: ReactNode }) {
  const { t } = useTranslation()
  const { compact, open } = chrome
  const mode: PanelMode = compact ? "floating" : "docked"
  const [viewport, resize] = useState(window.innerWidth)
  const [widths, setWidths] = useState(() => ({
    floating: readPanelWidth(workspacePrefs(), "floating"),
    docked: readPanelWidth(workspacePrefs(), "docked"),
  }))
  const drag = useRef<Drag | undefined>(undefined)
  const [proposed, propose] = useState<number>()
  const { min, max, width } = panelSize(viewport, mode, proposed ?? widths[mode])
  useEffect(() => {
    const update = () => resize(window.innerWidth)
    window.addEventListener("resize", update)
    return () => window.removeEventListener("resize", update)
  }, [])
  function cancel() {
    drag.current = undefined
    propose(undefined)
  }
  useEffect(cancel, [mode, open])
  function save(next?: number) {
    const value = next === undefined ? undefined : panelSize(viewport, mode, next).width
    writePanelWidth(workspacePrefs(), mode, value)
    setWidths((old) => ({ ...old, [mode]: value }))
  }
  return (
    <>
      {chrome.floating && (
        <button
          className="assistant-shade"
          aria-label={t("nav.closeFloatingAssistant")}
          tabIndex={-1}
          onClick={chrome.dismiss}
        />
      )}
      <div
        className="assistant-slot"
        data-compact={compact}
        data-open={open}
        style={{ "--assistant-width": width + "px" } as CSSProperties}
        aria-hidden={!open}
        inert={!open}
      >
        <aside id="research-assistant" className="chat" aria-label={t("nav.assistant")}>
          <div
            className="assistant-divider"
            role="separator"
            aria-label={t("nav.dividerLabel")}
            tabIndex={0}
            aria-controls="research-assistant"
            aria-orientation="vertical"
            aria-valuemin={min}
            aria-valuemax={max}
            aria-valuenow={width}
            aria-valuetext={t("nav.dividerValue", { width })}
            data-resizing={proposed !== undefined}
            title={t("nav.dividerTitle")}
            onPointerDown={(e) => {
              if (e.button !== 0 || !e.isPrimary) return
              // Avoid starting WebKit's native text selection when dragging across the page.
              e.preventDefault()
              e.currentTarget.setPointerCapture(e.pointerId)
              drag.current = { id: e.pointerId, start: e.clientX, width, mode }
            }}
            onPointerMove={(e) => {
              const start = drag.current
              if (start?.id === e.pointerId && start.mode === mode)
                propose(start.width + start.start - e.clientX)
            }}
            onPointerUp={(e) => {
              const start = drag.current
              if (start?.id !== e.pointerId) return
              if (start.mode === mode && start.start !== e.clientX)
                save(start.width + start.start - e.clientX)
              cancel()
            }}
            onPointerCancel={cancel}
            onLostPointerCapture={cancel}
            onDoubleClick={() => save()}
            onKeyDown={(e) => {
              if (e.key === "ArrowLeft") save(width + 20)
              else if (e.key === "ArrowRight") save(width - 20)
              else if (e.key === "Home") save(min)
              else if (e.key === "End") save(max)
              else if (e.key === "Enter") save()
              else return
              e.preventDefault()
            }}
          />
          {children}
        </aside>
      </div>
    </>
  )
}
