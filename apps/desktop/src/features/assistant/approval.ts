import type { ApprovalChoice } from "../../lib/ipc/assistant"

export type ClientApprovalKind = "mcp" | "command" | "file" | "permission" | "elicitation" | "tool"

export type ClientApprovalRequest = {
  approvalId: string
  runId: string
  provider: string
  kind: ClientApprovalKind
  serverName?: string
  toolName?: string
  title: string
  detail?: string
  arguments?: string
  url?: string
  allowSession?: boolean
}

export type ClientApprovalResolution = {
  approvalId?: string
  decision?: ApprovalChoice
  status?: "resolved" | "timeout" | "cancelled"
}

export type ClientApprovalValue = {
  request: ClientApprovalRequest
  resolution: ClientApprovalResolution | null
}

function parseJsonObject(value: unknown): Record<string, unknown> | null {
  if (!value) return null
  if (typeof value === "object" && !Array.isArray(value)) return value as Record<string, unknown>
  if (typeof value !== "string") return null
  try {
    const parsed = JSON.parse(value)
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : null
  } catch {
    return null
  }
}

export function parseClientApproval({
  args,
  response,
}: {
  args?: unknown
  response?: unknown
}): ClientApprovalValue | null {
  const reqObj = parseJsonObject(args)
  if (
    !reqObj ||
    typeof reqObj.approvalId !== "string" ||
    typeof reqObj.runId !== "string" ||
    typeof reqObj.provider !== "string" ||
    typeof reqObj.title !== "string"
  ) {
    return null
  }
  const kind: ClientApprovalKind =
    reqObj.kind === "mcp" ||
    reqObj.kind === "command" ||
    reqObj.kind === "file" ||
    reqObj.kind === "permission" ||
    reqObj.kind === "elicitation"
      ? reqObj.kind
      : "tool"
  const request: ClientApprovalRequest = {
    approvalId: reqObj.approvalId,
    runId: reqObj.runId,
    provider: reqObj.provider,
    kind,
    serverName: typeof reqObj.serverName === "string" ? reqObj.serverName : undefined,
    toolName: typeof reqObj.toolName === "string" ? reqObj.toolName : undefined,
    title: reqObj.title,
    detail: typeof reqObj.detail === "string" ? reqObj.detail : undefined,
    arguments: typeof reqObj.arguments === "string" ? reqObj.arguments : undefined,
    url: typeof reqObj.url === "string" ? reqObj.url : undefined,
    allowSession: reqObj.allowSession === true,
  }
  const resObj = parseJsonObject(response)
  const resolution: ClientApprovalResolution | null = resObj
    ? {
        approvalId: typeof resObj.approvalId === "string" ? resObj.approvalId : undefined,
        decision:
          resObj.decision === "allow_once" ||
          resObj.decision === "allow_session" ||
          resObj.decision === "deny"
            ? resObj.decision
            : undefined,
        status:
          resObj.status === "resolved" || resObj.status === "timeout" || resObj.status === "cancelled"
            ? resObj.status
            : undefined,
      }
    : null
  return { request, resolution }
}
