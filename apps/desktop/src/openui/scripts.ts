import { parseExpression, split, tokenize, walkAST, type ASTNode } from "@openuidev/lang-core"
import { z } from "zod"
import type { Catalog, Program } from "../lib/workspace"

// Only a successful trial in the host can supply this metadata. A Query
// contains the name and live arguments, never the body or a saved result.
export const scriptsSchema = z
  .array(
    z.object({
      name: z.string().regex(/^calc_[a-zA-Z0-9_]{1,56}$/),
      code: z.string().min(1).max(32768),
      tools: z.array(z.string().min(1)).min(1).max(8),
    }),
  )
  .max(16)
export type Script = z.infer<typeof scriptsSchema>[number]

export function bindScripts(program: Program, scripts: Script[] = []): Program {
  if (!scripts.length) return program
  const referenced = new Set<string>()
  for (const s of split(tokenize(program.openUI))) {
    const node = parseExpression(s.tokens)
    if (node.k === "Comp" && node.name === "Query" && node.args[0]?.k === "Str")
      referenced.add(node.args[0].v)
  }
  const used = scripts.filter((s) => referenced.has(s.name))
  if (!used.length) return program
  return { ...program, scripts: used.length === scripts.length ? scripts : used }
}

// SQLite snapshots round-trip through serde_json, which may reorder object keys.
export function scriptKey(scripts: Script[] = []) {
  return JSON.stringify(scripts.map(({ name, code, tools }) => [name, code, tools]))
}

export function sameProgram(a: Program, b: Program) {
  return a.openUI === b.openUI && scriptKey(a.scripts) === scriptKey(b.scripts)
}

// Register named calculations in the same OpenUI interpreter as ordinary
// tools. Scope them to this renderer, never another board or conversation.
// Memoize per base catalog + script signature so switching boards reuses
// dashboardInterpreter's WeakMap entry instead of recompiling library prompts.
const catalogCache = new WeakMap<Catalog, Map<string, Catalog>>()
export function scriptCatalog(catalog: Catalog, scripts?: Script[]): Catalog {
  if (!scripts?.length) return catalog
  const key = scriptKey(scripts)
  let byScripts = catalogCache.get(catalog)
  const hit = byScripts?.get(key)
  if (hit) return hit
  const tools = [...catalog.tools]
  const connections = [...catalog.connections]
  for (const script of scripts) {
    const inputs = script.tools.map((name) => catalog.tools.find((t) => t.name === name))
    if (inputs.some((t) => !t?.callers.includes("dashboard") || !t.callers.includes("agent"))) continue
    const providers = new Set(
      inputs.map((t) => catalog.connections.find((c) => c.id === t?.connection)?.name ?? t?.connection),
    )
    const connection = "local/" + script.name
    const external = inputs.some((input) => input?.external)
    connections.push({ id: connection, name: [...providers].join(" · "), type: "quickjs", external })
    tools.push({
      name: script.name,
      connection,
      script,
      external,
      callers: ["dashboard"],
      description: "本地计算",
      parameters: { type: "object" },
    })
  }
  const built: Catalog = { ...catalog, tools, connections }
  if (!byScripts) {
    byScripts = new Map()
    catalogCache.set(catalog, byScripts)
  }
  if (byScripts.size >= 32) {
    const oldest = byScripts.keys().next().value
    if (oldest !== undefined) byScripts.delete(oldest)
  }
  byScripts.set(key, built)
  return built
}

// OpenUI substitutes an Each template for every row. Check named expressions
// as well as inline nesting before expanded formulas reach the React renderer.
export function checkIterations(expressions: Map<string, ASTNode>) {
  const iterations = new Set<string>()
  for (const [id, expr] of expressions)
    walkAST(expr, (n) => {
      if (n.k === "Comp" && n.name === "Each") iterations.add(id)
    })
  if (!iterations.size) return
  const seen = new Set<string>()
  const inspect = (node: ASTNode) => {
    walkAST(node, (child) => {
      if (child.k === "Comp" && child.name === "Each")
        throw Error("多层逐行计算请交给研究助手使用本地计算脚本")
      if (child.k === "Ref" && !seen.has(child.n)) {
        seen.add(child.n)
        const next = expressions.get(child.n)
        if (next) inspect(next)
      }
    })
  }
  for (const id of iterations)
    walkAST(expressions.get(id)!, (n) => {
      if (n.k === "Comp" && n.name === "Each") n.args.forEach(inspect)
    })
}
