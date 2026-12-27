import type { TableInput } from "../../lib/ipc"
import { z } from "zod"
import { propose, uid, type Proposal, type Target } from "./board"
import type { Workspace } from "../../lib/workspace"
const id = z.string().min(1)
const label = z.string().trim().min(1).max(80)
const planSchema = z
  .discriminatedUnion("op", [
    z.object({
      op: z.literal("connect"),
      input: z.object({ name: label, url: z.string().url(), path: z.string() }),
    }),
    z.object({ op: z.literal("delete"), dashboard: id, title: label }),
    z.object({ op: z.literal("create"), title: label, description: z.string().max(240) }),
    z.object({ op: z.literal("edit"), dashboard: id }),
  ])
  .nullish()

export type Preview =
  | { connect: TableInput }
  | { p: Proposal }
  | { remove: { id: string; title: string; snapshot: string } }

// Resolve identifiers against the turn's original snapshot, not the current
// selection. The Rust adapter overwrites "plan" with the actual tool result.
export function preview(
  raw: unknown,
  workspace: Workspace,
  current: string,
  names: string[],
  target?: Target,
): Preview {
  const { plan, action } = z.object({ plan: planSchema, action: z.string() }).parse(raw)
  if (!plan) {
    if (action === "patch") throw Error("请先通过看板工具读取并修改看板")
    return { p: propose(raw, current, names) }
  }
  if (plan.op === "connect") return { connect: plan.input }
  if (plan.op === "create") {
    const board = uid()
    const p = propose(raw, board, names)
    if (p.program.libraryId !== "dashboard") throw Error("请使用 Dashboard 创建看板")
    return { p: { ...p, create: { title: plan.title, description: plan.description } } }
  }
  const board = workspace.boards.find((b) => b.id === plan.dashboard)
  if (!board) throw Error("目标看板不存在")
  if (plan.op === "delete") {
    if (action !== "delete" || workspace.boards.length < 2) throw Error("无法删除此看板")
    return { remove: { id: board.id, title: board.title, snapshot: JSON.stringify(board) } }
  }
  if (action !== "patch") throw Error("请返回看板增量修改")
  return {
    p: propose(raw, board.id, names, {
      board: board.id,
      program: board.program,
      autoArrange: board.autoArrange,
      card: target?.board === board.id ? target.card : undefined,
    }),
  }
}
