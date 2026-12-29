import { OpenUIClient, type InterpreterRequest } from "@openuidev/server"
import { query, type RowSet } from "../lib/ipc"
import type { Catalog } from "../lib/workspace"
import { libraries, type LibraryId } from "./guide"
import { dataTools, ToolError, type Tool, type ToolContext } from "./opendashboards"

// Only run registered handlers. Do not send an artifact id, fetch cloud scripts,
// inherit a Cloud key or put a provider credential into the WebView.
const local = new OpenUIClient({
  apiKey: "",
  fetch: async () => {
    throw Error("本机工具禁止访问 OpenUI Cloud")
  },
})

export function createDashboardInterpreter(catalog: Catalog, libraryId: LibraryId, dispatch = query) {
  const tools: Tool[] = catalog.tools.map((tool) => ({
    ...tool,
    async run(args, { date, epoch }, { signal }) {
      signal.throwIfAborted()
      if (!args || typeof args !== "object" || Array.isArray(args))
        throw new ToolError("bad_args", "工具参数必须为对象")
      // Each tool has a single local connection, so its id can be inferred.
      // An explicit mismatch must reach the host unchanged and be rejected.
      const request: InterpreterRequest = {
        name: tool.name,
        arguments: tool.script ? (args as Record<string, unknown>) : { connection: tool.connection, ...args },
      }
      try {
        const result = tool.script
          ? await dispatch(request, date, epoch, tool.script, signal)
          : await dispatch(request, date, epoch)
        signal.throwIfAborted()
        return result
      } catch (error) {
        signal.throwIfAborted()
        throw new ToolError("query_failed", String(error))
      }
    },
  }))
  const { interpreter } = local.defineDashboard<ToolContext>({
    library: libraries[libraryId].toSpec(),
    // Required by defineDashboard. Only the local interpreter is exposed.
    model: "local/traday",
    tools: dataTools(tools),
  })
  return (name: string, args: Record<string, unknown>, date: string, signal?: AbortSignal) =>
    interpreter.execute(
      { name, arguments: args },
      { userId: "local", date, epoch: catalog.epoch },
      { signal },
    ) as Promise<RowSet>
}

// Defining a dashboard compiles a full component-library prompt. Do that once
// per library and authorized catalog, never per card or query. No rows live here.
const interpreters = new WeakMap<
  Catalog,
  Partial<Record<LibraryId, ReturnType<typeof createDashboardInterpreter>>>
>()
export function dashboardInterpreter(catalog: Catalog, libraryId: LibraryId) {
  let byLibrary = interpreters.get(catalog)
  if (!byLibrary) {
    byLibrary = {}
    interpreters.set(catalog, byLibrary)
  }
  return (byLibrary[libraryId] ??= createDashboardInterpreter(catalog, libraryId))
}
