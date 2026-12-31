import { useEffect, useRef, useState, type RefObject } from "react"
import { useTranslation } from "react-i18next"
import { add, duplicate, uid, type Proposal } from "../features/boards/board"
import { asBoard, cardsOf, prefixFor } from "../features/boards/layout"
import { workspacePrefs } from "../features/settings/preferences"
import type { Board, Snapshot, Workspace } from "../lib/workspace"
import { apply } from "./workspaceSession"

export type BoardSessionCallbacks = {
  notify: (msg: string) => void
  onEndEditing: () => void
  onOpenDiscard: () => void
  onCloseOverlay: () => void
  onClearTarget: () => void
  onSelectTarget: (cardId: string) => void
  onChooseBoard: (id: string) => void
  boardScroller: RefObject<HTMLDivElement | null>
}

export function useBoardSession(initialSnapshot: Snapshot, cb: BoardSessionCallbacks) {
  const { t } = useTranslation()
  const [snapshot, save] = useState(initialSnapshot)
  const [drafts, setDrafts] = useState<Workspace[]>([])
  const editing = drafts.length > 0
  const doc = drafts.at(-1) ?? snapshot.document
  const [selected, select] = useState(() => workspacePrefs().getItem("board") || doc.boards[0].id)
  const board = doc.boards.find((b) => b.id === selected) ?? doc.boards[0]
  const [busy, setBusy] = useState(false)
  const lock = useRef(false)

  useEffect(() => {
    workspacePrefs().setItem("board", board.id)
  }, [board.id])

  function start() {
    if (!editing) setDrafts([doc])
    cb.onCloseOverlay()
  }

  function endEditing() {
    cb.onEndEditing()
    setDrafts([])
  }

  function discard() {
    endEditing()
    cb.onCloseOverlay()
    cb.onClearTarget()
  }

  function cancel() {
    if (drafts.length > 1) cb.onOpenDiscard()
    else discard()
  }

  async function commit(next: Workspace | null, after?: () => void, boardId?: string) {
    if (lock.current) return
    lock.current = true
    setBusy(true)
    try {
      const result = await apply(snapshot.revision, next, boardId)
      save(result)
      endEditing()
      cb.notify(next ? t("common.saved") : t("common.undone"))
      after?.()
    } catch (e) {
      cb.notify(String(e))
    } finally {
      lock.current = false
      setBusy(false)
    }
  }

  function update(b: Board, after?: () => void) {
    if (b === board || lock.current) return
    const next = { ...doc, boards: doc.boards.map((item) => (item.id === b.id ? b : item)) }
    if (editing) {
      setDrafts([...drafts, next])
      after?.()
    } else void commit(next, after)
  }

  const canBoardUndo = !snapshot.structuralUndo && Boolean(snapshot.boardUndo?.[board.id])

  function undo() {
    if (editing) {
      if (drafts.length > 1) setDrafts(drafts.slice(0, -1))
    } else if (canBoardUndo) {
      void commit(null, undefined, board.id)
    } else if (snapshot.canUndo) {
      void commit(null)
    }
  }

  function changeBoards(boards: Board[], id: string) {
    if (busy) return
    if (boards.length > 32) {
      cb.notify(t("modals.maxBoards"))
      return
    }
    const next = { ...doc, boards }
    if (editing) {
      setDrafts([...drafts, next])
      cb.onChooseBoard(id)
    } else void commit(next, () => cb.onChooseBoard(id))
  }

  function pin(p: Proposal) {
    try {
      if (p.create) {
        if (doc.boards.some((b) => b.id === p.board)) {
          cb.onChooseBoard(p.board)
          return
        }
        const created = add({ id: p.board, ...p.create, program: asBoard() }, p)
        changeBoards([...doc.boards, created], created.id)
        return
      }
      const next = add(board, p)
      const scroller = cb.boardScroller.current
      update(next, () => {
        cb.onSelectTarget(
          p.target?.card?.id ?? cardsOf(next.program).find((c) => c.id.startsWith(prefixFor(p.id)))?.id ?? "",
        )
        if (!p.target && scroller)
          requestAnimationFrame(() => {
            // Saving may complete after the user changed boards or opened settings.
            if (cb.boardScroller.current === scroller) scroller.scrollTop = scroller.scrollHeight
          })
      })
    } catch (e) {
      cb.notify(String(e))
    }
  }

  function create(title: string) {
    if (!title.trim()) return
    const id = uid()
    changeBoards([...doc.boards, { id, title: title.trim(), program: asBoard() }], id)
  }

  function copy() {
    const next = duplicate(board)
    changeBoards([...doc.boards, next], next.id)
  }

  function removeBoard() {
    const next = doc.boards.filter((b) => b.id !== board.id)
    if (next.length) changeBoards(next, next[0].id)
  }

  return {
    snapshot,
    drafts,
    editing,
    doc,
    board,
    busy,
    canBoardUndo,
    select,
    start,
    endEditing,
    discard,
    cancel,
    commit,
    update,
    undo,
    changeBoards,
    create,
    copy,
    removeBoard,
    pin,
  }
}
