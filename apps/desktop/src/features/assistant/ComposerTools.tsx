import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { createPortal } from "react-dom"
import { useTranslation } from "react-i18next"
import { useThread } from "@openuidev/react-headless"
import { ImagePlus, Terminal, X } from "lucide-react"
import { assistantCapabilities } from "../../lib/ipc/assistant"
import { setProviderCommands, useProviderCommands, type SlashCommandInfo } from "./liveStream"
import type { ImageAttachmentPayload } from "./llm"

const MAX_ATTACHED_IMAGES = 4
export const MAX_IMAGE_BYTES = 5 * 1024 * 1024
const MAX_TOTAL_IMAGE_BYTES = 12 * 1024 * 1024
const ALLOWED_IMAGE_MIMES = new Set(["image/png", "image/jpeg", "image/webp", "image/gif"])

export type StagedImage = ImageAttachmentPayload & {
  id: string
  bytes: number
  previewUrl: string
}

/**
 * Extracts the active `/command` filter query when the composer text starts with `/`
 * and the cursor sits within the first token (before any whitespace or newline).
 */
export function extractSlashQuery(value: string, caret: number | null): string | null {
  if (!value.startsWith("/") || value.includes("\n")) return null
  const pos = caret ?? value.length
  const firstSpace = value.search(/\s/)
  if (firstSpace !== -1 && pos > firstSpace) return null
  const tokenEnd = firstSpace === -1 ? value.length : firstSpace
  return value.slice(1, Math.min(pos, tokenEnd))
}

/**
 * Ranks discovered slash commands: exact prefix matches first, then name substring matches,
 * then description matches.
 */
export function filterSlashCommands(
  commands: SlashCommandInfo[],
  query: string,
  limit = 12,
): SlashCommandInfo[] {
  const q = query.trim().toLowerCase()
  if (!q) return commands.slice(0, limit)
  const prefix: SlashCommandInfo[] = []
  const nameMatch: SlashCommandInfo[] = []
  const descMatch: SlashCommandInfo[] = []
  for (const cmd of commands) {
    const name = cmd.name.toLowerCase()
    const desc = cmd.description.toLowerCase()
    if (name.startsWith(q)) prefix.push(cmd)
    else if (name.includes(q)) nameMatch.push(cmd)
    else if (desc.includes(q)) descMatch.push(cmd)
  }
  return [...prefix, ...nameMatch, ...descMatch].slice(0, limit)
}

export function buildSlashReplacement(
  currentValue: string,
  commandName: string,
): {
  nextValue: string
  nextCaret: number
} {
  const firstSpace = currentValue.search(/\s/)
  const tail = firstSpace === -1 ? "" : currentValue.slice(firstSpace).trimStart()
  const inserted = `/${commandName} `
  const nextValue = tail ? `${inserted}${tail}` : inserted
  return { nextValue, nextCaret: inserted.length }
}

type ImageValidationError = "type" | "size" | "count" | "total"

export function validateImageCandidate(
  file: { type: string; size: number },
  existingCount: number,
  existingTotalBytes: number,
): ImageValidationError | null {
  if (!ALLOWED_IMAGE_MIMES.has(file.type)) return "type"
  if (existingCount >= MAX_ATTACHED_IMAGES) return "count"
  if (file.size <= 0 || file.size > MAX_IMAGE_BYTES) return "size"
  if (existingTotalBytes + file.size > MAX_TOTAL_IMAGE_BYTES) return "total"
  return null
}

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      if (typeof reader.result === "string") resolve(reader.result)
      else reject(new Error("read failed"))
    }
    reader.onerror = () => reject(reader.error ?? new Error("read failed"))
    reader.readAsDataURL(file)
  })
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${Math.max(1, Math.round(bytes / 1024))} KB`
}

function setNativeTextareaValue(textarea: HTMLTextAreaElement, value: string, caret: number) {
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set
  setter?.call(textarea, value)
  textarea.dispatchEvent(new Event("input", { bubbles: true }))
  textarea.focus()
  textarea.setSelectionRange(caret, caret)
}

function defaultSupportsImages(provider: string): boolean {
  return provider === "antigravity" || provider === "codex" || provider === "http"
}

type ComposerNodes = {
  composer: HTMLElement
  textarea: HTMLTextAreaElement
  actionBar: HTMLElement
  submitBtn: HTMLButtonElement | null
}

export function ComposerTools({
  provider,
  attachments,
  onAddAttachments,
  onRemoveAttachment,
}: {
  provider: string
  attachments: StagedImage[]
  onAddAttachments: (items: StagedImage[]) => void
  onRemoveAttachment: (id: string) => void
}) {
  const { t } = useTranslation()
  const isRunning = useThread((s) => s.isRunning)
  const isLoadingMessages = useThread((s) => s.isLoadingMessages)
  const processMessage = useThread((s) => s.processMessage)
  const commands = useProviderCommands(provider)

  const anchor = useRef<HTMLSpanElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [nodes, setNodes] = useState<ComposerNodes | null>(null)
  const [topHost, setTopHost] = useState<HTMLDivElement | null>(null)
  const [popoverHost, setPopoverHost] = useState<HTMLDivElement | null>(null)

  const [supportsImages, setSupportsImages] = useState(() => defaultSupportsImages(provider))
  const [slashQuery, setSlashQuery] = useState<string | null>(null)
  const [dismissed, setDismissed] = useState(false)
  const [activeIndex, setActiveIndex] = useState(0)
  const [notice, setNotice] = useState("")

  const attachmentsRef = useRef(attachments)
  attachmentsRef.current = attachments
  const supportsImagesRef = useRef(supportsImages)
  supportsImagesRef.current = supportsImages

  useEffect(() => {
    let active = true
    setSupportsImages(defaultSupportsImages(provider))
    setNotice("")
    if (!provider) return
    assistantCapabilities(provider as "codex" | "claude" | "antigravity" | "http")
      .then((caps) => {
        if (!active || !caps) return
        setSupportsImages(Boolean(caps.supportsImages))
        if (Array.isArray(caps.slashCommands) && caps.slashCommands.length > 0) {
          setProviderCommands(provider, caps.slashCommands)
        }
      })
      .catch(() => {
        // Keep defaults when outside Tauri or when CLI is unavailable.
      })
    return () => {
      active = false
    }
  }, [provider])

  useEffect(() => {
    if (!notice) return
    const timer = window.setTimeout(() => setNotice(""), 4500)
    return () => window.clearTimeout(timer)
  }, [notice])

  // Discover OpenUI's composer DOM nodes and attach clean portal hosts without altering OpenUI props.
  useLayoutEffect(() => {
    const panel = anchor.current?.closest(".openui-agent-thread-chat-panel")
    if (!panel) return

    let currentComposer: HTMLElement | null = null
    let mountedTop: HTMLDivElement | null = null
    let mountedPopover: HTMLDivElement | null = null

    const sync = () => {
      const composer = panel.querySelector<HTMLElement>(".openui-agent-thread-composer")
      const textarea = composer?.querySelector<HTMLTextAreaElement>(".openui-agent-thread-composer__input")
      const actionBar = composer?.querySelector<HTMLElement>(".openui-agent-thread-composer__action-bar")
      const submitBtn =
        actionBar?.querySelector<HTMLButtonElement>(".openui-agent-thread-composer__submit-button") ?? null

      if (!composer || !textarea || !actionBar) {
        if (currentComposer) {
          mountedTop?.remove()
          mountedPopover?.remove()
          mountedTop = null
          mountedPopover = null
          currentComposer = null
          setTopHost(null)
          setPopoverHost(null)
          setNodes(null)
        }
        return
      }
      if (composer !== currentComposer) {
        mountedTop?.remove()
        mountedPopover?.remove()
        const top = document.createElement("div")
        top.className = "traday-composer-top-host"
        composer.prepend(top)
        const pop = document.createElement("div")
        pop.className = "traday-composer-popover-host"
        composer.prepend(pop)
        currentComposer = composer
        mountedTop = top
        mountedPopover = pop
        setTopHost(top)
        setPopoverHost(pop)
      }
      setNodes((prev) =>
        prev &&
        prev.composer === composer &&
        prev.textarea === textarea &&
        prev.actionBar === actionBar &&
        prev.submitBtn === submitBtn
          ? prev
          : { composer, textarea, actionBar, submitBtn },
      )
    }

    sync()
    const observer = new MutationObserver(sync)
    observer.observe(panel, { childList: true, subtree: true })
    return () => {
      observer.disconnect()
      mountedTop?.remove()
      mountedPopover?.remove()
    }
  }, [provider])

  const matches = useMemo(
    () => (slashQuery === null ? [] : filterSlashCommands(commands, slashQuery)),
    [commands, slashQuery],
  )
  const menuOpen = slashQuery !== null && !dismissed && matches.length > 0 && !isRunning

  useEffect(() => {
    setActiveIndex(0)
  }, [slashQuery, commands])

  const menuStateRef = useRef({ menuOpen, matches, activeIndex, isRunning, isLoadingMessages })
  menuStateRef.current = { menuOpen, matches, activeIndex, isRunning, isLoadingMessages }

  const applyCommand = useCallback(
    (cmd: SlashCommandInfo) => {
      const textarea = nodes?.textarea
      if (!textarea) return
      const { nextValue, nextCaret } = buildSlashReplacement(textarea.value, cmd.name)
      setNativeTextareaValue(textarea, nextValue, nextCaret)
      setSlashQuery(null)
      setDismissed(false)
    },
    [nodes],
  )

  const ingestFiles = useCallback(
    async (files: File[]) => {
      if (files.length === 0) return
      if (!supportsImagesRef.current) {
        setNotice(t("chat.imageUnsupportedProvider"))
        return
      }
      const added: StagedImage[] = []
      let count = attachmentsRef.current.length
      let totalBytes = attachmentsRef.current.reduce((sum, img) => sum + img.bytes, 0)
      let firstErr: ImageValidationError | null = null

      for (const file of files) {
        const err = validateImageCandidate(file, count, totalBytes)
        if (err) {
          firstErr ??= err
          continue
        }
        try {
          const dataUrl = await readFileAsDataUrl(file)
          const comma = dataUrl.indexOf(",")
          if (comma === -1) continue
          const base64 = dataUrl.slice(comma + 1)
          if (!base64) continue
          added.push({
            id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
            name: file.name || `image.${file.type.split("/")[1] || "png"}`,
            mimeType: file.type,
            data: base64,
            bytes: file.size,
            previewUrl: dataUrl,
          })
          count += 1
          totalBytes += file.size
        } catch {
          firstErr ??= "type"
        }
      }

      if (added.length > 0) {
        onAddAttachments(added)
        setNotice("")
      }
      if (firstErr) {
        const msgKey =
          firstErr === "count"
            ? "chat.imageTooMany"
            : firstErr === "size"
              ? "chat.imageTooLarge"
              : firstErr === "total"
                ? "chat.imageTotalTooLarge"
                : "chat.imageInvalidType"
        setNotice(t(msgKey, { max: MAX_ATTACHED_IMAGES }))
      }
    },
    [onAddAttachments, t],
  )

  const submitImageOnly = useCallback(() => {
    const { isRunning: running, isLoadingMessages: loading } = menuStateRef.current
    if (running || loading || attachmentsRef.current.length === 0) return
    processMessage({
      role: "user",
      content: t("chat.imageOnlyPrompt"),
    })
  }, [processMessage, t])

  // Bind slash autocomplete, keyboard navigation, clipboard paste, drag-drop, and image-only submit.
  useEffect(() => {
    if (!nodes) return
    const { composer, textarea, submitBtn } = nodes

    const syncSlash = (resetDismiss = false) => {
      const q = extractSlashQuery(textarea.value, textarea.selectionStart)
      setSlashQuery(q)
      if (resetDismiss || q === null) setDismissed(false)
    }

    const onInput = () => syncSlash(true)
    const onCaret = () => syncSlash(false)
    const onBlur = () => {
      window.setTimeout(() => {
        if (!composer.contains(document.activeElement)) {
          setDismissed(true)
        }
      }, 0)
    }

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return
      const state = menuStateRef.current
      if (state.menuOpen) {
        if (e.key === "ArrowDown") {
          e.preventDefault()
          e.stopImmediatePropagation()
          setActiveIndex((idx) => (idx + 1) % state.matches.length)
          return
        }
        if (e.key === "ArrowUp") {
          e.preventDefault()
          e.stopImmediatePropagation()
          setActiveIndex((idx) => (idx - 1 + state.matches.length) % state.matches.length)
          return
        }
        if (e.key === "Escape") {
          e.preventDefault()
          e.stopImmediatePropagation()
          setDismissed(true)
          return
        }
        if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
          const picked = state.matches[state.activeIndex] ?? state.matches[0]
          if (picked) {
            e.preventDefault()
            e.stopImmediatePropagation()
            applyCommand(picked)
            return
          }
        }
      }
      if (
        e.key === "Enter" &&
        !e.shiftKey &&
        !state.isRunning &&
        !state.isLoadingMessages &&
        !textarea.value.trim() &&
        attachmentsRef.current.length > 0
      ) {
        e.preventDefault()
        e.stopImmediatePropagation()
        submitImageOnly()
      }
    }

    const onSubmitClick = (e: MouseEvent) => {
      const state = menuStateRef.current
      if (
        !state.isRunning &&
        !state.isLoadingMessages &&
        !textarea.value.trim() &&
        attachmentsRef.current.length > 0
      ) {
        e.preventDefault()
        e.stopImmediatePropagation()
        submitImageOnly()
      }
    }

    const onPaste = (e: ClipboardEvent) => {
      const items = e.clipboardData?.items
      if (!items) return
      const imageFiles: File[] = []
      for (const item of Array.from(items)) {
        if (item.kind === "file" && item.type.startsWith("image/")) {
          const file = item.getAsFile()
          if (file) imageFiles.push(file)
        }
      }
      if (imageFiles.length > 0) {
        const hasPlainText = Boolean(e.clipboardData?.getData("text/plain"))
        if (!hasPlainText) e.preventDefault()
        void ingestFiles(imageFiles)
      }
    }

    let dragDepth = 0
    const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files")

    const onDragEnter = (e: DragEvent) => {
      if (!hasFiles(e)) return
      dragDepth += 1
      composer.classList.add("traday-dragover")
    }
    const onDragOver = (e: DragEvent) => {
      if (!hasFiles(e)) return
      e.preventDefault()
    }
    const onDragLeave = (e: DragEvent) => {
      if (!hasFiles(e)) return
      dragDepth = Math.max(0, dragDepth - 1)
      if (dragDepth === 0) composer.classList.remove("traday-dragover")
    }
    const onDrop = (e: DragEvent) => {
      dragDepth = 0
      composer.classList.remove("traday-dragover")
      const files = Array.from(e.dataTransfer?.files ?? []).filter((f) => f.type.startsWith("image/"))
      if (files.length === 0) return
      e.preventDefault()
      void ingestFiles(files)
    }

    textarea.addEventListener("input", onInput)
    textarea.addEventListener("keyup", onCaret)
    textarea.addEventListener("click", onCaret)
    textarea.addEventListener("focus", onCaret)
    textarea.addEventListener("blur", onBlur)
    textarea.addEventListener("keydown", onKeyDown, true)
    composer.addEventListener("paste", onPaste)
    composer.addEventListener("dragenter", onDragEnter)
    composer.addEventListener("dragover", onDragOver)
    composer.addEventListener("dragleave", onDragLeave)
    composer.addEventListener("drop", onDrop)
    submitBtn?.addEventListener("click", onSubmitClick, true)

    return () => {
      textarea.removeEventListener("input", onInput)
      textarea.removeEventListener("keyup", onCaret)
      textarea.removeEventListener("click", onCaret)
      textarea.removeEventListener("focus", onCaret)
      textarea.removeEventListener("blur", onBlur)
      textarea.removeEventListener("keydown", onKeyDown, true)
      composer.removeEventListener("paste", onPaste)
      composer.removeEventListener("dragenter", onDragEnter)
      composer.removeEventListener("dragover", onDragOver)
      composer.removeEventListener("dragleave", onDragLeave)
      composer.removeEventListener("drop", onDrop)
      composer.classList.remove("traday-dragover")
      submitBtn?.removeEventListener("click", onSubmitClick, true)
    }
  }, [nodes, applyCommand, ingestFiles, submitImageOnly])

  const attachButton = nodes?.actionBar
    ? createPortal(
        <>
          <input
            ref={fileInputRef}
            type="file"
            accept="image/png,image/jpeg,image/webp,image/gif"
            multiple
            hidden
            onChange={(e) => {
              const files = Array.from(e.target.files ?? [])
              e.target.value = ""
              void ingestFiles(files)
            }}
          />
          <button
            type="button"
            className="traday-attach-btn"
            disabled={!supportsImages || isRunning || attachments.length >= MAX_ATTACHED_IMAGES}
            aria-label={t("chat.attachImage")}
            title={supportsImages ? t("chat.attachImageTitle") : t("chat.imageUnsupportedProvider")}
            onClick={() => fileInputRef.current?.click()}
          >
            <ImagePlus size={16} />
          </button>
        </>,
        nodes.actionBar,
      )
    : null

  const topTray =
    topHost && (attachments.length > 0 || notice)
      ? createPortal(
          <div className="traday-composer-top">
            {notice && (
              <div className="traday-composer-notice" role="status">
                <span>{notice}</span>
                <button
                  type="button"
                  className="traday-composer-notice__close"
                  aria-label={t("common.close")}
                  onClick={() => setNotice("")}
                >
                  <X size={12} />
                </button>
              </div>
            )}
            {attachments.length > 0 && (
              <div className="traday-attachments" aria-label={t("chat.attachImage")}>
                {attachments.map((img) => (
                  <div key={img.id} className="traday-attachment-chip">
                    <img
                      src={img.previewUrl}
                      alt={img.name ?? "image"}
                      className="traday-attachment-chip__thumb"
                    />
                    <div className="traday-attachment-chip__meta">
                      <span className="traday-attachment-chip__name" title={img.name}>
                        {img.name}
                      </span>
                      <span className="traday-attachment-chip__size">{formatBytes(img.bytes)}</span>
                    </div>
                    <button
                      type="button"
                      className="traday-attachment-chip__remove"
                      aria-label={t("chat.removeImage")}
                      onClick={() => onRemoveAttachment(img.id)}
                    >
                      <X size={12} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>,
          topHost,
        )
      : null

  const slashMenu =
    popoverHost && menuOpen
      ? createPortal(
          <div className="traday-slash-menu" role="listbox" aria-label={t("chat.slashCommandsLabel")}>
            <div className="traday-slash-menu__head">
              <Terminal size={12} />
              <span>{t("chat.slashCommandsLabel")}</span>
              <span className="traday-slash-menu__hint">{t("chat.slashHint")}</span>
            </div>
            <div className="traday-slash-menu__list">
              {matches.map((cmd, idx) => (
                <button
                  key={cmd.name}
                  type="button"
                  role="option"
                  aria-selected={idx === activeIndex}
                  className={`traday-slash-menu__item${idx === activeIndex ? " is-active" : ""}`}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onMouseDown={(e) => {
                    e.preventDefault()
                    applyCommand(cmd)
                  }}
                >
                  <span className="traday-slash-menu__row">
                    <span className="traday-slash-menu__name">/{cmd.name}</span>
                    {cmd.inputHint && <span className="traday-slash-menu__arg">{cmd.inputHint}</span>}
                  </span>
                  {cmd.description && <span className="traday-slash-menu__desc">{cmd.description}</span>}
                </button>
              ))}
            </div>
          </div>,
          popoverHost,
        )
      : null

  return (
    <>
      <span hidden ref={anchor} />
      {attachButton}
      {topTray}
      {slashMenu}
    </>
  )
}
