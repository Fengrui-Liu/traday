import { invoke } from "./invoke"
import type { Thread } from "@openuidev/react-headless"
import type {
  ApprovalChoice,
  AssistantCapabilities,
  Provider,
  RemoteScope,
  SlashCommandInfo,
} from "./generated"
export type {
  ApprovalChoice,
  AssistantCapabilities,
  Provider,
  RemoteScope,
  SlashCommandInfo,
} from "./generated"

export const startTurn = (args: Record<string, unknown>) => invoke<void>("start_turn", args)
export const cancelTurn = (runId: string) => invoke<void>("cancel_turn", { runId })
export const resolveApproval = (runId: string, approvalId: string, decision: ApprovalChoice) =>
  invoke<boolean>("resolve_approval", { runId, approvalId, decision })

export const assistantCapabilities = (provider: Provider) =>
  invoke<AssistantCapabilities>("assistant_capabilities", { provider })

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
