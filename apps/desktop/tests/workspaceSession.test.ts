import { beforeEach, expect, test, vi } from "vitest"
import { apply, boot } from "../src/app/workspaceSession"
import { initial } from "../src/features/boards/board"
import { invoke } from "../src/lib/ipc/invoke"

vi.mock("../src/lib/ipc/invoke", () => ({ invoke: vi.fn() }))
const host = vi.mocked(invoke)
const catalog = { epoch: 1, online: false, tools: [], available: [], connections: [] }
const providers = { codex: false, antigravity: false, http: null }

beforeEach(() => {
  host.mockReset()
})

test("boot creates a workspace only when the store is empty", async () => {
  const document = initial()
  const saved = { revision: 1, document, canUndo: false }
  host
    .mockResolvedValueOnce({ revision: 0, document: null, canUndo: false })
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(providers)
    .mockResolvedValueOnce(saved)
  expect(await boot(() => document)).toEqual({ snapshot: saved, catalog, providers })
  expect(host).toHaveBeenCalledWith("apply_board_change", {
    change: { baseRevision: 0, document, operationId: expect.any(String) },
  })
})

test("boot normalizes saved boards without writing over the existing workspace", async () => {
  const document = initial()
  const original = document.boards[0].program
  Object.assign(document.boards[0], { style: "legacy", program: { ...original, libraryVersion: "old" } })
  host
    .mockResolvedValueOnce({ revision: 7, document, canUndo: true })
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(providers)
  const create = vi.fn(initial)
  const { snapshot } = await boot(create)
  expect(create).not.toHaveBeenCalled()
  expect(host).toHaveBeenCalledTimes(3)
  expect(snapshot.document.boards[0]).not.toHaveProperty("style")
  expect(snapshot.document.boards[0].program).toEqual(original)
})

test("an acknowledged undo with a lost reply reloads once without repeating the write", async () => {
  const saved = { revision: 9, document: initial(), canUndo: false }
  host.mockRejectedValueOnce(Error("lost reply")).mockResolvedValueOnce(9).mockResolvedValueOnce(saved)
  expect(await apply(8, null, "board")).toEqual(saved)
  const operationId = host.mock.calls[1][1]?.operationId
  expect(operationId).toEqual(expect.any(String))
  expect(host.mock.calls).toEqual([
    ["apply_board_change", { change: { baseRevision: 8, document: null, boardId: "board", operationId } }],
    ["get_change", { operationId }],
    ["load_workspace"],
  ])
})

test("a failed receipt check preserves the original write error", async () => {
  const error = Error("stale revision")
  host.mockRejectedValueOnce(error).mockRejectedValueOnce(Error("offline"))
  await expect(apply(7, initial())).rejects.toBe(error)
  expect(host).toHaveBeenCalledTimes(2)
})
