export type AssistantInput = HTMLTextAreaElement | HTMLElement

function isTextarea(input: AssistantInput): input is HTMLTextAreaElement {
  return (
    (typeof HTMLTextAreaElement !== "undefined" && input instanceof HTMLTextAreaElement) ||
    input.tagName?.toUpperCase() === "TEXTAREA"
  )
}

/** Selects the visible, non-inert assistant composer input (matching App.focus), skipping hidden
 *  OpenUI welcome/thread clones with zero layout size. */
export function findVisibleAssistantInput(root: ParentNode = document): AssistantInput | null {
  const inputs = root.querySelectorAll<HTMLElement>(".agent textarea, .agent [contenteditable=true]")
  return (
    Array.from(inputs).find((el) => el.offsetWidth > 0 && el.offsetHeight > 0 && !el.closest("[inert]")) ??
    null
  )
}

/** Focuses the assistant input and prefills `text` ONLY when the current draft is empty.
 *  Preserves existing non-empty user drafts and never auto-submits. */
export function applyAssistantPrefill(input: AssistantInput, text: string): boolean {
  if (isTextarea(input)) {
    if (input.value.trim().length > 0) {
      input.focus({ preventScroll: true })
      return false
    }
    const setter =
      typeof HTMLTextAreaElement !== "undefined"
        ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set
        : undefined
    if (setter && input instanceof HTMLTextAreaElement) setter.call(input, text)
    else input.value = text
    input.dispatchEvent(new Event("input", { bubbles: true }))
    input.focus({ preventScroll: true })
    input.setSelectionRange?.(text.length, text.length)
    return true
  }
  if ((input.textContent ?? "").trim().length > 0) {
    input.focus({ preventScroll: true })
    return false
  }
  input.textContent = text
  input.dispatchEvent(new Event("input", { bubbles: true }))
  input.focus({ preventScroll: true })
  return true
}
