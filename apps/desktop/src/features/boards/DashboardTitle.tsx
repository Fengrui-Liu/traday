// Adapted from OpenDashboards components/apps/dashboard-title.tsx and
// components/shell/dashboard-menu.tsx (MIT). See THIRD_PARTY_NOTICES.txt.
import type { ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { IconButton } from "@openuidev/react-ui"
import * as Menu from "@radix-ui/react-dropdown-menu"
import { Ellipsis, Pencil, Trash2 } from "lucide-react"
import type { Board } from "../../lib/workspace"
import { InlineRename } from "./InlineRename"

export function DashboardTitle({
  dashboard,
  editing,
  renaming,
  rename,
  save,
  actions,
}: {
  dashboard: Board
  editing: boolean
  renaming: boolean
  rename: (renaming: boolean) => void
  save: (next: Board) => void
  actions: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <header className="dashboard-title">
      <div>
        <h1>
          {!editing ? (
            <span>{dashboard.title}</span>
          ) : renaming ? (
            <InlineRename
              value={dashboard.title}
              label={t("board.renameBoard")}
              maxLength={80}
              onSave={(title) => save({ ...dashboard, title })}
              onDone={() => rename(false)}
              className="board-name"
            />
          ) : (
            <button type="button" title={t("board.renameBoard")} onClick={() => rename(true)}>
              {dashboard.title}
            </button>
          )}
        </h1>
        {actions}
      </div>
    </header>
  )
}

export function DashboardMenu({
  remove,
  disabled,
  start,
  children,
}: {
  remove: () => void
  disabled: boolean
  start: () => void
  children: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <IconButton
          title={t("common.more")}
          aria-label={t("common.more")}
          variant="tertiary"
          size="small"
          icon={<Ellipsis size={17} />}
        />
      </Menu.Trigger>
      <Menu.Content align="end" sideOffset={5} className="menu">
        <Menu.Item onSelect={start}>
          <Pencil />
          {t("board.editBoard")}
          <kbd>⇧⌘L</kbd>
        </Menu.Item>
        {children}
        <Menu.Separator />
        <Menu.Item disabled={disabled} className="danger" onSelect={remove}>
          <Trash2 />
          {t("board.deleteBoard")}
        </Menu.Item>
      </Menu.Content>
    </Menu.Root>
  )
}
