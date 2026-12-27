import { useEffect, useRef } from "react"
import { listen } from "@tauri-apps/api/event"
import type { Page } from "../features/settings/preferences"
import type { WindowChrome } from "./WindowChrome"

export type AppShortcutHandlers = {
  page: Page
  onBoard: boolean
  editing: boolean
  renaming: boolean
  busy: boolean
  blocked: boolean
  chrome: WindowChrome
  navigate: (next: Page) => void
  openSettings: () => void
  focusAssistant: () => void
  newChat: () => void
  newBoard: () => void
  openSearch: () => void
  openQuickJournal: () => void
  refreshNews: () => void
  saveBoard: () => void
  startEditing: () => void
  cancelEditing: () => void
  undoBoard: () => void
}

export function useAppShortcuts(handlers: AppShortcutHandlers) {
  const ref = useRef(handlers)
  ref.current = handlers

  useEffect(() => {
    let active = true
    let unlisten: (() => void) | undefined
    void listen<string>("traday://menu", (event) => {
      if (!active) return
      const h = ref.current
      if (h.busy) return
      switch (event.payload) {
        case "menu-settings":
          h.openSettings()
          break
        case "menu-focus-assistant":
          h.focusAssistant()
          break
        case "menu-new-chat":
          h.newChat()
          break
        case "menu-new-board":
          h.newBoard()
          break
        case "menu-new-journal":
          h.openQuickJournal()
          break
        case "menu-save-board":
          if (h.onBoard && h.editing && !h.renaming) h.saveBoard()
          break
        case "menu-toggle-sidebar":
          h.chrome.toggleSidebar()
          break
        case "menu-toggle-assistant":
          h.chrome.assistant(!h.chrome.open)
          break
        case "menu-edit-board":
          if (h.onBoard) h.startEditing()
          break
        case "menu-refresh-news":
          h.navigate("news")
          h.refreshNews()
          break
        case "menu-search":
          h.openSearch()
          break
        case "menu-page-boards":
          h.navigate("boards")
          break
        case "menu-page-journal":
          h.navigate("journal")
          break
        case "menu-page-news":
          h.navigate("news")
          break
        case "menu-page-methods":
          h.navigate("methods")
          break
      }
    })
      .then((fn) => {
        if (active) unlisten = fn
        else fn()
      })
      .catch(() => {})
    return () => {
      active = false
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const h = ref.current
      if (
        e.isComposing ||
        e.keyCode === 229 ||
        h.blocked ||
        h.busy ||
        document.querySelector('[role="dialog"]')
      )
        return
      const target = e.target instanceof Element ? e.target : null
      const active = target?.closest("input,textarea,[contenteditable=true],select")
      const k = e.key.toLowerCase()
      if (e.key === "Escape") {
        if (document.querySelector(".board-grid[data-active]")) return
        if (
          document.querySelector(
            '[role="menu"],[role="listbox"],[data-openui-sources-menu],[data-openui-sources-popover]',
          )
        )
          return
        if (h.chrome.expanded || h.chrome.floating) {
          e.preventDefault()
          h.chrome.dismiss()
        } else if (h.onBoard && h.editing && !active && !h.renaming && !target?.closest(".chat")) {
          h.cancelEditing()
        }
        return
      }
      if (!e.metaKey && !e.ctrlKey) return
      // macOS Option changes the typed character. Match the physical shortcut first.
      if (e.altKey) {
        if (e.code === "KeyS" || k === "s") h.chrome.toggleSidebar()
        else if (e.code === "KeyI" || k === "i") h.chrome.assistant(!h.chrome.open)
        else if (e.code === "KeyN" || k === "n") h.newBoard()
        else return
      } else if (k === "1" && !e.shiftKey) h.navigate("boards")
      else if (k === "2" && !e.shiftKey) h.navigate("journal")
      else if (k === "3" && !e.shiftKey) h.navigate("news")
      else if (k === "4" && !e.shiftKey) h.navigate("methods")
      else if (k === "j" && !e.shiftKey) h.openQuickJournal()
      else if (k === "r" && !e.shiftKey && h.page === "news") h.refreshNews()
      else if (k === "k") h.openSearch()
      else if (k === ",") h.openSettings()
      else if (k === "n" && e.shiftKey) h.newChat()
      else if (k === "n") h.focusAssistant()
      else if (!h.onBoard) return
      else if (k === "s" && h.editing && !h.renaming) h.saveBoard()
      else if (k === "l" && e.shiftKey) h.startEditing()
      else if (k === "z" && !e.shiftKey && !active) h.undoBoard()
      else return
      e.preventDefault()
    }
    window.addEventListener("keydown", key, true)
    return () => window.removeEventListener("keydown", key, true)
  }, [])
}
