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

export type PrefillMode = "if_empty" | "append" | "replace"

/** Returns true when the given assistant composer currently contains a non-empty user draft. */
export function hasAssistantDraft(input: AssistantInput): boolean {
  if (isTextarea(input)) {
    return input.value.trim().length > 0
  }
  return (input.textContent ?? "").trim().length > 0
}

/** Checks whether the assistant composer currently holds a user draft, even when the assistant
 *  drawer is collapsed (`inert`) so conflict detection still works before expanding it. */
export function hasAnyAssistantDraft(root: ParentNode = document): boolean {
  const visible = findVisibleAssistantInput(root)
  if (visible) return hasAssistantDraft(visible)
  const inputs = root.querySelectorAll<HTMLElement>(".agent textarea, .agent [contenteditable=true]")
  return Array.from(inputs).some((el) => hasAssistantDraft(el))
}

/** Focuses the assistant input and prefills `text`. By default (`if_empty`), preserves existing
 *  non-empty user drafts and returns `false`; `append` and `replace` apply explicitly on user choice. */
export function applyAssistantPrefill(
  input: AssistantInput,
  text: string,
  mode: PrefillMode = "if_empty",
): boolean {
  if (isTextarea(input)) {
    const existing = input.value
    if (mode === "if_empty" && existing.trim().length > 0) {
      input.focus({ preventScroll: true })
      return false
    }
    const nextValue =
      mode === "append" && existing.trim().length > 0 ? `${existing.trimEnd()}\n\n${text}` : text
    const setter =
      typeof HTMLTextAreaElement !== "undefined"
        ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set
        : undefined
    if (setter && input instanceof HTMLTextAreaElement) setter.call(input, nextValue)
    else input.value = nextValue
    input.dispatchEvent(new Event("input", { bubbles: true }))
    input.focus({ preventScroll: true })
    input.setSelectionRange?.(nextValue.length, nextValue.length)
    return true
  }
  const existing = input.textContent ?? ""
  if (mode === "if_empty" && existing.trim().length > 0) {
    input.focus({ preventScroll: true })
    return false
  }
  const nextValue =
    mode === "append" && existing.trim().length > 0 ? `${existing.trimEnd()}\n\n${text}` : text
  input.textContent = nextValue
  input.dispatchEvent(new Event("input", { bubbles: true }))
  input.focus({ preventScroll: true })
  return true
}
