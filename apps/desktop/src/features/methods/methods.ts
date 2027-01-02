import { listMethods, changeMethod } from "../../lib/ipc/methods"
import type {
  ConstraintMode,
  GroupFilterKey,
  Kind,
  Method,
  PolicyClause,
  PolicyMetric,
  PolicyOp,
  PolicyScope,
  PortfolioConstraints,
  RequiredClaimKind,
  Suggestion,
} from "../../lib/ipc/generated"
import { useEffect, useState } from "react"
import { tr } from "../../lib/i18n"

export type {
  ConstraintMode,
  GroupFilterKey,
  Kind,
  Method,
  PolicyClause,
  PolicyMetric,
  PolicyOp,
  PolicyScope,
  PortfolioConstraints,
  RequiredClaimKind,
  Suggestion,
}
export type MethodTab = "strategy" | "rule" | "profile"

export const kindTitle: Record<Kind, string> = {
  profile: "投资画像",
  rule: "研究规则",
  experience: "投资经验",
}
export type MethodRef = Pick<Method, "id" | "revision">
export type Review = Suggestion & { key: string; target?: MethodRef }

export function tabForMethodKind(kind: MethodTab | Kind): MethodTab {
  if (kind === "strategy" || kind === "profile") return kind
  return "rule"
}

export function selectActiveProfile(items: Method[], selectedId = "") {
  const profiles = items.filter((m) => m.kind === "profile")
  const active = profiles.find((m) => m.id === selectedId) ?? profiles[0]
  return { profiles, active }
}

export function fresh(kind: Kind): Method {
  return {
    id: crypto.randomUUID(),
    revision: 0,
    updatedAt: "",
    kind,
    title: kind === "profile" ? tr("methods.kind.profile") : "",
    body: "",
    scope: "",
    group: "",
    tags: [],
    quote: "",
    enabled: false,
    constraints: null,
    clauses: [],
  }
}
export function matchesMethod(item: Method, term: string) {
  const text = [kindTitle[item.kind], item.title, item.group, item.scope, ...item.tags, item.body, item.quote]
    .join(" ")
    .toLowerCase()
  return term
    .toLowerCase()
    .trim()
    .split(/\s+/)
    .every((word) => text.includes(word))
}
export function reviewDraft(items: Method[], review: Review) {
  const { key: _key, target, ...draft } = review
  const current = target ? items.find((m) => m.id === target.id) : undefined
  if (target && (!current || current.revision !== target.revision || current.kind !== draft.kind))
    throw Error(tr("methods.changedError"))
  const existing =
    current ??
    items.find((m) => m.kind === draft.kind && (draft.kind === "profile" || m.body === draft.body.trim()))
  const base = existing ?? fresh(draft.kind)
  // An unreferenced addition must not replace the user's current profile.
  const body =
    existing && !current && existing.body !== draft.body
      ? [existing.body, draft.body].join("\n\n")
      : draft.body
  return { original: existing, value: { ...base, ...draft, scope: draft.scope || base.scope, body } }
}
export type MethodEditorState = { original?: Method; value: Method; after?: (item: Method) => void }
export type MethodLibrary = ReturnType<typeof useMethods>
export function useMethods() {
  const [items, setItems] = useState<Method[]>([])
  const [error, setError] = useState("")
  const [loading, setLoading] = useState(true)
  const [tab, setTab] = useState<MethodTab>("strategy")
  const [selected, setSelected] = useState("")
  const [term, search] = useState("")
  const [filter, filterBy] = useState("all")
  const [editor, edit] = useState<MethodEditorState>()
  const [reference, refer] = useState<Method>()
  const [busy, setBusy] = useState(false)
  const kind: Kind = tab === "profile" ? "profile" : "rule"
  async function refresh() {
    setLoading(true)
    try {
      setItems(await listMethods())
      setError("")
    } catch (e) {
      setError(String(e))
    } finally {
      setLoading(false)
    }
  }
  useEffect(() => {
    void refresh()
  }, [])
  function select(section: MethodTab | Kind, id = "") {
    setTab(tabForMethodKind(section))
    setSelected(id)
    search("")
    filterBy("all")
    refer(undefined)
  }
  async function persist(item: Method, remove = false) {
    setBusy(true)
    try {
      const saved = await changeMethod(item, remove)
      setItems((old) => {
        const rest = old.filter((o) => o.id !== item.id)
        return saved ? [saved, ...rest] : rest
      })
      if (reference?.id === item.id) refer(undefined)
      return saved
    } finally {
      setBusy(false)
    }
  }
  return {
    items,
    error,
    loading,
    refresh,
    tab,
    kind,
    selected,
    setSelected,
    select,
    editor,
    edit,
    persist,
    busy,
    term,
    search,
    filter,
    filterBy,
    reference,
    refer,
  }
}
