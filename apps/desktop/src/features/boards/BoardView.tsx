import { useTranslation } from "react-i18next"
import * as Menu from "@radix-ui/react-dropdown-menu"
import { Button, IconButton, SwitchItem } from "@openuidev/react-ui"
import { Columns2, Copy, LayoutDashboard, MessageCircle, Plus, Undo2 } from "lucide-react"
import type { RefObject } from "react"
import { setAutoArrange } from "./board"
import type { Board, Program } from "../../lib/workspace"
import { CanvasGrid } from "./Canvas"
import { DashboardMenu, DashboardTitle } from "./DashboardTitle"
import type { CardInfo } from "./layout"

export function BoardView({
  board,
  boardCount,
  cards,
  editing,
  renaming,
  busy,
  undoDisabled,
  boardScroller,
  rename,
  update,
  undo,
  cancel,
  save,
  start,
  copy,
  remove,
  newBoard,
  settings,
  focus,
  ask,
  edit,
  expand,
}: {
  board: Board
  boardCount: number
  cards: CardInfo[]
  editing: boolean
  renaming: boolean
  busy: boolean
  undoDisabled: boolean
  boardScroller: RefObject<HTMLDivElement | null>
  rename: (v: boolean) => void
  update: (b: Board) => void
  undo: () => void
  cancel: () => void
  save: () => void
  start: () => void
  copy: () => void
  remove: () => void
  newBoard: () => void
  settings: () => void
  focus: () => void
  ask: (card: CardInfo) => void
  edit: (card: CardInfo) => void
  expand: (view: { title: string; program: Program }) => void
}) {
  const { t } = useTranslation()
  return (
    <>
      <DashboardTitle
        dashboard={board}
        save={update}
        editing={editing}
        renaming={renaming}
        rename={rename}
        actions={
          editing ? (
            <>
              <div className="auto-arrange" title={t("board.autoArrangeTitle")}>
                <SwitchItem
                  label={t("board.autoArrange")}
                  checked={board.autoArrange ?? true}
                  disabled={busy}
                  onChange={(enabled) => update(setAutoArrange(board, enabled))}
                />
              </div>
              <IconButton
                variant="tertiary"
                size="small"
                disabled={undoDisabled}
                onClick={undo}
                aria-label={t("board.undo")}
                icon={<Undo2 size={16} />}
              />
              <Button variant="tertiary" size="small" onClick={cancel}>
                {t("common.cancel")}
              </Button>
              <Button size="small" disabled={busy || renaming} onClick={save}>
                {t("common.save")}
              </Button>
            </>
          ) : (
            <DashboardMenu remove={remove} disabled={busy || boardCount <= 1} start={start}>
              <Menu.Item onSelect={copy} disabled={busy || boardCount >= 32}>
                <Copy />
                {t("board.copyBoard")}
              </Menu.Item>
              <Menu.Separator />
              <Menu.Item disabled={undoDisabled} onSelect={undo}>
                <Undo2 />
                {t("board.undoLast")}
                <kbd>⌘Z</kbd>
              </Menu.Item>
              <Menu.Item onSelect={newBoard}>
                <Plus />
                {t("nav.newBoard")}
              </Menu.Item>
              <Menu.Item onSelect={settings}>
                <Columns2 />
                {t("nav.settings")}
              </Menu.Item>
            </DashboardMenu>
          )
        }
      />
      <div className="scroller" ref={boardScroller} key={board.id}>
        {cards.length === 0 ? (
          <div className="empty">
            <LayoutDashboard size={16} />
            <h2>{t("board.emptyTitle")}</h2>
            <p>{t("board.emptyDesc")}</p>
            <Button size="small" onClick={focus} iconLeft={<MessageCircle size={16} />}>
              {t("board.openAssistant")}
            </Button>
          </div>
        ) : (
          <CanvasGrid board={board} editing={editing} change={update} ask={ask} edit={edit} expand={expand} />
        )}
      </div>
    </>
  )
}
