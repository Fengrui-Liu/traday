import { createContext, useContext, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { Expand, GripVertical, MessageSquarePlus, Pencil, Trash2 } from "lucide-react"
import { Button, IconButton, Input, TextArea } from "@openuidev/react-ui"
import { createParser, mergeStatements } from "@openuidev/lang-core"
import { checked } from "./board"
import type { Board, Program } from "../../lib/workspace"
import { libraries, TileSlot } from "../../openui/guide"
import {
  adjustCard,
  applyLayout,
  cardsOf,
  isolate,
  normalizeDashboard,
  removeCard,
  type CardInfo,
} from "./layout"
import { Surface, QueryBoundary, DataContext } from "./Surface"
import { createPortal } from "react-dom"
import { GridEditContext } from "./DashboardGrid"
import { Modal } from "../../components/Modal"
export { Modal } from "../../components/Modal"

export function Editor({
  card,
  board,
  done,
  close,
}: {
  card: CardInfo
  board: Board
  done: (board: Board) => void
  close: () => void
}) {
  const { t } = useTranslation()
  const [source, update] = useState(board.program.openUI)
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const { catalog } = useContext(DataContext)
  const result = useMemo(() => {
    try {
      const raw = { ...board.program, openUI: source }
      const names = [...catalog.tools.map((t) => t.name), ...checked(board.program)]
      checked(raw, names)
      const program = normalizeDashboard(raw, board.program, board.autoArrange)
      checked(program, names)
      const selected = cardsOf(program).find((c) => c.id === card.id)
      if (!selected) throw Error(t("board.keepCurrentCardError"))
      const lib = libraries.dashboard
      const preview = isolate(program, card.id)
      const fields = createParser(lib.toJSONSchema(), lib.root).parse(preview.openUI).stateDeclarations ?? {}
      return { program, selected, fields, preview }
    } catch (error) {
      return { error: String(error) }
    }
  }, [source, board, card, catalog, t])
  return (
    <Modal large title={t("board.editCard")} close={close}>
      <div className="editor">
        <section>
          <label>
            {card.strip ? t("board.sectionTitle") : t("board.cardTitle")}
            <Input
              disabled={!result.program}
              value={result.selected?.title ?? ""}
              maxLength={80}
              onChange={(e) => {
                if (result.program)
                  update(
                    adjustCard(result.program, card.id, { title: e.target.value }, board.autoArrange).openUI,
                  )
              }}
            />
          </label>
          <details
            className="editor-advanced"
            open={advancedOpen || Boolean(result.error)}
            onToggle={(e) => setAdvancedOpen(e.currentTarget.open)}
          >
            <summary>{t("board.advancedEdit")}</summary>
            <div className="editor-advanced-body">
              {Object.entries(result.fields ?? {}).map(([k, v]) => (
                <label key={k}>
                  {t("board.initialValue", { key: k })}
                  <Input
                    defaultValue={JSON.stringify(v)}
                    key={JSON.stringify(v)}
                    onBlur={(e) => {
                      try {
                        const value = JSON.parse(e.target.value)
                        if (typeof value !== typeof v) throw Error()
                        update(mergeStatements(source, k + " = " + JSON.stringify(value)))
                      } catch {
                        e.target.value = JSON.stringify(v)
                      }
                    }}
                  />
                </label>
              ))}
              <label>
                {t("board.wholeBoardOpenUI")}
                <TextArea value={source} spellCheck={false} onChange={(e) => update(e.target.value)} />
              </label>
            </div>
          </details>
        </section>
        <section className="preview">
          {result.preview ? (
            <Surface program={result.preview} />
          ) : (
            <div className="notice">{result.error}</div>
          )}
        </section>
      </div>
      <div className="actions">
        <Button variant="secondary" onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button
          disabled={!result.program || !result.selected?.title.trim()}
          onClick={() => result.program && done({ ...board, program: result.program })}
        >
          {t("board.applyToDraft")}
        </Button>
      </div>
    </Modal>
  )
}
type Props = {
  board: Board
  editing: boolean
  change: (b: Board) => void
  ask: (b: CardInfo) => void
  edit: (b: CardInfo) => void
  expand: (view: { title: string; program: Program }) => void
}
const BoardContext = createContext<
  Props & {
    live: React.RefObject<Program>
  }
>(null!)

function HeaderTools({ children }: { children: ReactNode }) {
  const marker = useRef<HTMLSpanElement>(null)
  const [header, setHeader] = useState<HTMLElement | null>(null)
  useLayoutEffect(() => {
    setHeader(
      marker.current!.previousElementSibling?.querySelector<HTMLElement>(".openui-dashboard-card-head") ??
        null,
    )
  }, [])
  return (
    <>
      <span hidden ref={marker} />
      {header ? createPortal(children, header) : children}
    </>
  )
}

function Tile({ id, children }: { id: string; children: ReactNode }) {
  const { t } = useTranslation()
  const { board, editing, change, ask, edit, expand, live } = useContext(BoardContext)
  const grid = useContext(GridEditContext)
  const { program } = board
  const c = cardsOf(program).find((card) => card.id === id)
  if (!c) return <>{children}</>
  const controls = (
    <div
      className={"tile-tools" + (editing ? " editing" : "")}
      role="group"
      aria-label={t("board.cardActions", { title: c.title })}
    >
      {editing ? (
        <>
          <span
            tabIndex={0}
            ref={(node) => {
              if (node && grid?.focus.current === id + "/grip") {
                grid.focus.current = ""
                node.focus({ preventScroll: true })
              }
            }}
            className="grip"
            role="group"
            aria-label={t("board.moveCard")}
            aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown"
            title={t("board.moveCardTitle")}
          >
            <GripVertical />
          </span>
          <div className="tile-actions">
            <IconButton
              title={t("board.editCard")}
              aria-label={t("board.editCard")}
              onClick={() => edit(c)}
              size="extra-small"
              variant="tertiary"
              icon={<Pencil size={15} />}
            />
            <IconButton
              title={t("common.remove")}
              aria-label={t("common.remove")}
              onClick={() => change({ ...board, program: removeCard(program, id, board.autoArrange) })}
              size="extra-small"
              variant="tertiary"
              appearance="destructive"
              icon={<Trash2 size={15} />}
            />
          </div>
        </>
      ) : (
        <>
          <IconButton
            title={t("board.quoteAndAsk")}
            aria-label={t("board.quoteAndAsk")}
            onClick={() => ask(c)}
            size="extra-small"
            variant="tertiary"
            icon={<MessageSquarePlus size={15} />}
          />
          <IconButton
            title={t("board.expand")}
            aria-label={t("board.expand")}
            onClick={() => expand({ title: c.title, program: isolate(live.current, id) })}
            size="extra-small"
            variant="tertiary"
            icon={<Expand size={15} />}
          />
        </>
      )}
    </div>
  )
  return (
    <div
      className="tile"
      data-card={id}
      data-editing={editing || undefined}
      tabIndex={-1}
      aria-label={c.title}
    >
      {(!editing || c.strip) && controls}
      <QueryBoundary id={id} title={c.title} unavailableActions={editing && !c.strip ? controls : undefined}>
        {children}
        {editing && !c.strip && <HeaderTools>{controls}</HeaderTools>}
      </QueryBoundary>
    </div>
  )
}
export function CanvasGrid(props: Props) {
  const { board, change, editing } = props
  const { filters } = useContext(DataContext)
  const live = useMemo(() => ({ current: board.program }), [board.program, filters])
  const focus = useRef("")
  const [selected, select] = useState("")
  return (
    <BoardContext.Provider value={{ ...props, live }}>
      <GridEditContext.Provider
        value={
          editing
            ? {
                focus,
                selected,
                select,
                autoArrange: board.autoArrange ?? true,
                commit: (layout) => {
                  const program = applyLayout(board.program, layout)
                  if (program !== board.program) change({ ...board, program })
                },
              }
            : null
        }
      >
        <TileSlot.Provider value={Tile}>
          <Surface
            program={board.program}
            onProgram={(p, state) => {
              live.current = p
              filters.current = state
            }}
            onSave={editing ? (p) => change({ ...board, program: p }) : undefined}
          />
        </TileSlot.Provider>
      </GridEditContext.Provider>
    </BoardContext.Provider>
  )
}
