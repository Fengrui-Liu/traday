import { createContext, useContext, useState } from "react"
import type { PortfolioPlan, PortfolioPlanProposal, TableInput } from "../../lib/ipc"
import type { Board, Workspace } from "../../lib/workspace"
import type { Proposal, Target } from "../boards/board"
import type { JournalDay, JournalDayReview, JournalEntry, JournalFocus, JournalReview } from "../journal"
import type { Method, MethodTab, Review } from "../methods/methods"
import type { NewsStory } from "../news/types"
import type { PreferencesState } from "../settings/preferences"
import type { sessionChatStorage } from "./ChatStorage"
import type { Resolutions } from "./llm"

export type PortfolioPlanReview = PortfolioPlanProposal & { key: string }

export type ChatProps = {
  board: Board
  workspace: Workspace
  savedWorkspace: Workspace
  remove: (id: string) => void
  choose: (id: string) => void
  config: PreferencesState
  startThread: React.Ref<() => void>
  queuedPrompt?: { id: string; text: string } | null
  consumeQueuedPrompt?: (id: string) => void
  newChat: () => void
  reference?: Method
  review: (value: Review, done: (m: Method) => void) => void
  journalFocus?: JournalFocus
  quotedNews?: NewsStory[]
  reviewJournal: (value: JournalReview, done: (e: JournalEntry) => void, editFirst?: boolean) => void
  reviewJournalDay: (value: JournalDayReview, done: (d: JournalDay) => void, editFirst?: boolean) => void
  confirmPortfolioPlan: (value: PortfolioPlanReview, done: (p: PortfolioPlan) => void) => Promise<void>
  viewingBoard: boolean
  methodKind?: MethodTab
  target?: Target
  draft: boolean
  clear: () => void
  pin: (p: Proposal) => void
  settings: () => void
  access: (input: TableInput) => void
}

export const ChatContext = createContext<
  ChatProps & { resolved: Resolutions } & Pick<ReturnType<typeof sessionChatStorage>, "selections">
>(null!)

export function useResolvedStatus(key: string) {
  const { resolved } = useContext(ChatContext)
  const [status, setStatus] = useState(() => resolved.get(key))
  const finish = (next: string) => {
    resolved.set(key, next)
    setStatus(next)
  }
  return [status, finish] as const
}
