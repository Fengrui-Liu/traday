import { type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import * as Dialog from "@radix-ui/react-dialog"
import { IconButton } from "@openuidev/react-ui"
import { X } from "lucide-react"

export function Modal({
  title,
  children,
  close,
  large = false,
}: {
  title: string
  children: ReactNode
  close: () => void
  large?: boolean
}) {
  const { t } = useTranslation()
  // Live's source inspector is portaled to document.body. It must stay
  // interactive above expanded charts and the OpenUI program editor.
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
      modal={!large}
    >
      {large ? <div className="dialog-backdrop" /> : <Dialog.Overlay className="dialog-backdrop" />}
      <Dialog.Content
        className={large ? "host-dialog wide" : "host-dialog"}
        aria-describedby={undefined}
        onInteractOutside={(event) => {
          if (large && !(event.target as Element).closest(".dialog-backdrop")) event.preventDefault()
        }}
        onEscapeKeyDown={(event) => {
          if (document.querySelector("[data-openui-sources-menu],[data-openui-sources-popover]"))
            event.preventDefault()
        }}
      >
        <div className="dialog-title">
          <Dialog.Title>{title}</Dialog.Title>
          <IconButton
            size="small"
            variant="tertiary"
            aria-label={t("common.close")}
            onClick={close}
            icon={<X size={16} />}
          />
        </div>
        {children}
      </Dialog.Content>
    </Dialog.Root>
  )
}
