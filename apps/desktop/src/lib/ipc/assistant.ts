import { invoke } from "./invoke"
import type { Thread } from "@openuidev/react-headless"
export const startTurn = (args: Record<string, unknown>) => invoke<void>("start_turn", args)
export const cancelTurn = (runId: string) => invoke<void>("cancel_turn", { runId })
export type ApprovalChoice = "allow_once" | "allow_session" | "deny"
export const resolveApproval = (runId: string, approvalId: string, decision: ApprovalChoice) =>
  invoke<boolean>("resolve_approval", { runId, approvalId, decision })
export type RemoteScope = { epoch: number; date: string; useMethods: boolean }
export type Transcript = {
  role: "user" | "assistant"
  id: string
  clientId?: string
  turnId: string
  content: string
}[]
export function remoteHistory(provider: "codex" | "claude" | "antigravity", scope: RemoteScope) {
  const call = <T>(action: string, id?: string, title?: string) =>
    invoke<T>("provider_chats", { provider, scope, action, id, title })
  return {
    list: () => call<Thread[]>("list"),
    create: () => call<string>("create"),
    read: (id: string) => call<Transcript>("read", id),
    rename: (id: string, title: string) => call<void>("rename", id, title),
    forget: (id: string) => call<void>("forget", id),
  }
}
