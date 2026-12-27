import type { Snapshot, Workspace } from "../workspace"
import { invoke } from "./invoke"

// A new store has no document until its first board change.
type StoredSnapshot = Snapshot | (Omit<Snapshot, "document"> & { document: null })

export const loadWorkspace = () => invoke<StoredSnapshot>("load_workspace")
export const applyBoardChange = (change: {
  baseRevision: number
  operationId: string
  document: Workspace | null
  boardId?: string
}) => invoke<Snapshot>("apply_board_change", { change })
export const getChange = (operationId: string) => invoke<number | null>("get_change", { operationId })
