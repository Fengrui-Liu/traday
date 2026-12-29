import { Suspense, lazy } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input } from "@openuidev/react-ui"
import { restartApp, type TableInput } from "../lib/ipc"
import type { Board, Catalog, Program } from "../lib/workspace"
import { Editor, Modal } from "../features/boards/Canvas"
import type { JournalEntry } from "../features/journal"
import type { CardInfo } from "../features/boards/layout"
import type { MethodLibrary } from "../features/methods/methods"
import { MethodEditor } from "../features/methods/MethodsPage"
import type { NewsStory } from "../features/news/types"
import type { PreferencesState } from "../features/settings/preferences"
import { Surface } from "../features/boards/Surface"
import { WorkspaceSearch, type Navigation } from "./Workspace"

const Connections = lazy(() =>
  import("../features/settings/Connections").then((m) => ({ default: m.Connections })),
)

export type Overlay = "search" | "new" | "delete" | "market" | "discard" | "restart" | null

export function AppModals({
  overlay,
  close,
  modal,
  closeModal,
  editor,
  closeEditor,
  board,
  boardCount,
  cardCount,
  editing,
  busy,
  text,
  setText,
  create,
  discard,
  removeBoard,
  updateBoard,
  nav,
  methods,
  entries,
  stories,
  settings,
  proposal,
  clearProposal,
  configure,
  notify,
}: {
  overlay: Overlay
  close: () => void
  modal: { title: string; program: Program } | null
  closeModal: () => void
  editor: CardInfo | null
  closeEditor: () => void
  board: Board
  boardCount: number
  cardCount: number
  editing: boolean
  busy: boolean
  text: string
  setText: (value: string) => void
  create: () => void
  discard: () => void
  removeBoard: () => void
  updateBoard: (next: Board) => void
  nav: Navigation
  methods: MethodLibrary
  entries: JournalEntry[]
  stories: NewsStory[]
  settings: PreferencesState
  proposal: TableInput | undefined
  clearProposal: () => void
  configure: (next: Catalog) => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  return (
    <>
      {methods.editor && <MethodEditor library={methods} notify={notify} state={methods.editor} />}
      {modal && (
        <Modal title={modal.title} close={closeModal} large>
          <div className="big-chart">
            <Surface program={modal.program} />
          </div>
        </Modal>
      )}
      {editor && (
        <Editor
          card={editor}
          board={board}
          close={closeEditor}
          done={(b) => {
            updateBoard(b)
            closeEditor()
          }}
        />
      )}
      {overlay === "search" && (
        <WorkspaceSearch nav={nav} items={methods.items} entries={entries} stories={stories} close={close} />
      )}
      {overlay === "new" && (
        <Modal title={t("modals.newBoardTitle")} close={close}>
          <Input
            autoFocus
            maxLength={80}
            placeholder={t("modals.newBoardPlaceholder")}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (!e.nativeEvent.isComposing && e.nativeEvent.keyCode !== 229 && e.key === "Enter") create()
            }}
          />
          <div className="actions">
            <Button size="small" variant="tertiary" onClick={close}>
              {t("common.cancel")}
            </Button>
            <Button size="small" disabled={!text.trim() || busy} onClick={create}>
              {t("modals.create")}
            </Button>
          </div>
        </Modal>
      )}
      {overlay === "discard" && (
        <Modal title={t("modals.discardTitle")} close={close}>
          <p>{t("modals.discardDesc")}</p>
          <div className="actions">
            <Button size="small" variant="tertiary" onClick={close}>
              {t("common.keepEditing")}
            </Button>
            <Button size="small" buttonType="destructive" onClick={discard}>
              {t("common.discardChanges")}
            </Button>
          </div>
        </Modal>
      )}
      {overlay === "market" && (
        <Suspense fallback={null}>
          <Connections
            provider={settings.provider}
            httpId={settings.providers.http?.id}
            proposal={proposal}
            close={() => {
              clearProposal()
              close()
            }}
            configure={configure}
          />
        </Suspense>
      )}
      {overlay === "delete" && (
        <Modal title={t("modals.deleteBoardTitle", { title: board.title })} close={close}>
          <p>{t("modals.deleteBoardDesc", { count: cardCount })}</p>
          <div className="actions">
            <Button size="small" variant="tertiary" onClick={close}>
              {t("common.cancel")}
            </Button>
            <Button
              size="small"
              disabled={busy || boardCount <= 1}
              buttonType="destructive"
              onClick={removeBoard}
            >
              {t("common.confirmDelete")}
            </Button>
          </div>
        </Modal>
      )}
      {overlay === "restart" && (
        <Modal title={t("modals.restartTitle")} close={close}>
          <p>{t("modals.restartDesc")}</p>
          <div className="actions">
            <Button size="small" variant="tertiary" onClick={close}>
              {t("common.later")}
            </Button>
            <Button
              size="small"
              disabled={editing || busy}
              onClick={() => {
                close()
                void restartApp().catch((error) => notify(String(error)))
              }}
            >
              {t("modals.confirmRestart")}
            </Button>
          </div>
        </Modal>
      )}
    </>
  )
}
