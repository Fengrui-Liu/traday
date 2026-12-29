import type { LibraryId } from "../openui/guide"
import type { Tool } from "../openui/opendashboards"
import type { Script } from "../openui/scripts"

export type Program = { libraryId: LibraryId; libraryVersion: string; openUI: string; scripts?: Script[] }
export type Board = {
  id: string
  title: string
  description?: string
  program: Program
  autoArrange?: boolean
}
export type Workspace = { version: 5; boards: Board[] }
export type Snapshot = {
  revision: number
  document: Workspace
  canUndo: boolean
  boardUndo?: Record<string, boolean>
  structuralUndo?: boolean
}
export type Catalog = {
  epoch: number
  online: boolean
  available: {
    id: string
    name: string
    type: string
    external: boolean
    enabled: boolean
    summary: string
    schema?: {
      columns: { name: string; type: string }[]
      primaryKey: string[]
      indexes: string[]
      timeColumn: string
      history: boolean
    }
    mcp?: {
      host: string
      authConfigured: boolean
      tools: {
        name: string
        remoteName: string
        description: string
        approved: boolean
        parameters: Record<string, unknown>
      }[]
    }
    probe?: { name: string; arguments: Record<string, unknown> }
  }[]
  connections: { id: string; name: string; type: string; external: boolean }[]
  tools: (Omit<Tool, "run"> & { connection: string; external: boolean; script?: Script })[]
}
