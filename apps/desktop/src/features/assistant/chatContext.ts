import { createContext } from "react"
import type { TableInput } from "../../lib/ipc"
import type { Board, Workspace } from "../../lib/workspace"
import type { Proposal, Target } from "../boards/board"
import type { JournalEntry, JournalFocus, JournalReview } from "../journal"
import type { Kind, Method, Review } from "../methods/methods"
import type { NewsStory } from "../news/types"
import type { PreferencesState } from "../settings/preferences"
import type { sessionChatStorage } from "./ChatStorage"
import type { Resolutions } from "./llm"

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
  viewingBoard: boolean
  methodKind?: Kind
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
