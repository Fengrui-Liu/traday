import { initial, uid } from "../features/boards/board"
import { normalizeDashboard } from "../features/boards/layout"
import { connections, listTools } from "../lib/ipc"
import { applyBoardChange, getChange, loadWorkspace } from "../lib/ipc/workspace"
import type { Snapshot, Workspace } from "../lib/workspace"

function prepare(snapshot: Snapshot) {
  for (const board of snapshot.document.boards) {
    if ("style" in board) delete board.style
    board.program = normalizeDashboard(board.program, undefined, board.autoArrange)
  }
  return snapshot
}

export async function apply(baseRevision: number, document: Workspace | null, boardId?: string) {
  const operationId = uid()
  try {
    const saved = await applyBoardChange({
      baseRevision,
      operationId,
      document,
      ...(boardId ? { boardId } : {}),
    })
    return prepare(saved)
  } catch (error) {
    // The write may have succeeded even if its reply never arrived.
    const receipt = await getChange(operationId).catch(() => null)
    if (receipt) {
      const saved = await loadWorkspace()
      if (saved.document) return prepare(saved)
    }
    throw error
  }
}

export async function boot(createWorkspace = initial) {
  const [saved, catalog, providers] = await Promise.all([loadWorkspace(), listTools(), connections()])
  const snapshot = saved.document ? prepare(saved) : await apply(0, createWorkspace())
  return { snapshot, catalog, providers }
}

export type Setup = Awaited<ReturnType<typeof boot>>
