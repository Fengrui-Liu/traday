import { useTranslation } from "react-i18next"
import { en, type TranslationKey } from "../../lib/i18n"
import { Button, IconButton, Input, SwitchItem } from "@openuidev/react-ui"
import { useContext, useEffect, useState, type ReactNode } from "react"
import { AlertCircle, CheckCircle2, Database, KeyRound, Plug, Plus, RefreshCw, Trash2 } from "lucide-react"
import { Modal } from "../../components/Modal"
import { Checkbox } from "../../components/Controls"
import { DataContext } from "../boards/Surface"
import {
  authorizeMcp,
  setSource,
  connectTable,
  connectMcp,
  editConnection,
  refreshMcp,
  getDataSourceKeys,
  saveDataSourceKey,
  testDataSourceKey,
  type DataSourceKeysStatus,
  type Provider,
  type TableInput,
} from "../../lib/ipc"
import type { Catalog } from "../../lib/workspace"

type AddMode = null | "table" | "mcp"
type KeyFeedback = { kind: "ok" | "err"; message: string } | null

const SOURCE_DESCRIPTION_KEYS: Record<string, TranslationKey> = {
  sec: "conn.sec",
  yahoo: "conn.yahoo",
  financials: "conn.financials",
  portfolio: "conn.portfolio",
  journal: "conn.journal",
  fred: "conn.fred",
  treasury: "conn.treasury",
  macro_pulse: "conn.macro_pulse",
  finnhub: "conn.finnhub",
  stooq: "conn.stooq",
}

function DataSourceKeyPanel({
  provider,
  keysLoaded,
  configured,
  source,
  statusLabel,
  statusTone,
  initialValue = "",
  clearAfterSave = false,
  secret = false,
  testable = false,
  expandWhenMissing = false,
  summaryLabel,
  label,
  labelIcon,
  placeholder,
  envNote,
  savedMessage,
  clearedMessage,
  localizeError,
  onKeysUpdated,
}: {
  provider: "finnhub" | "sec"
  keysLoaded: boolean
  configured: boolean
  source: string
  statusLabel: string
  statusTone: "ready" | "warn" | "neutral"
  initialValue?: string
  clearAfterSave?: boolean
  secret?: boolean
  testable?: boolean
  expandWhenMissing?: boolean
  summaryLabel: string
  label: string
  labelIcon?: ReactNode
  placeholder: string
  envNote: string
  savedMessage: string
  clearedMessage: string
  localizeError: (e: unknown) => string
  onKeysUpdated: (next: DataSourceKeysStatus) => void
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const [initialized, setInitialized] = useState(false)
  const [draft, setDraft] = useState(initialValue)
  const [busy, setBusy] = useState<"save" | "test" | "clear" | null>(null)
  const [feedback, setFeedback] = useState<KeyFeedback>(null)

  useEffect(() => {
    if (!keysLoaded || initialized) return
    setInitialized(true)
    if (expandWhenMissing && !configured) setOpen(true)
  }, [keysLoaded, initialized, expandWhenMissing, configured])

  useEffect(() => {
    if (!clearAfterSave) setDraft(initialValue)
  }, [initialValue, clearAfterSave])

  async function runAction(kind: "save" | "test" | "clear", work: () => Promise<string>) {
    if (busy) return
    setBusy(kind)
    setFeedback(null)
    try {
      setFeedback({ kind: "ok", message: await work() })
    } catch (e) {
      setFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setBusy(null)
    }
  }

  function handleSave() {
    const trimmed = draft.trim()
    if (!trimmed) return
    void runAction("save", async () => {
      const next = await saveDataSourceKey(provider, trimmed)
      onKeysUpdated(next)
      setDraft(clearAfterSave ? "" : next.sec.value)
      return savedMessage
    })
  }

  function handleTest() {
    void runAction("test", async () => {
      const res = await testDataSourceKey("finnhub", draft)
      return Object.hasOwn(en, res.message) ? t(res.message as TranslationKey) : res.message
    })
  }

  function handleClear() {
    void runAction("clear", async () => {
      const next = await saveDataSourceKey(provider, null)
      onKeysUpdated(next)
      setDraft("")
      return clearedMessage
    })
  }

  const unchanged = !clearAfterSave && draft.trim() === initialValue
  const pillClass = `settings-status-pill is-compact${statusTone === "neutral" ? "" : ` is-${statusTone}`}`

  return (
    <details className="conn-advanced" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className="conn-advanced-summary">
        {labelIcon}
        <span>{summaryLabel}</span>
        {statusLabel && <span className={pillClass}>{statusLabel}</span>}
      </summary>
      <div className="conn-key-panel">
        {source === "env" ? (
          testable ? (
            <div className="conn-key-row">
              <small className="conn-key-env-note">{envNote}</small>
              <Button size="small" variant="secondary" disabled={busy !== null} onClick={handleTest}>
                {busy === "test" ? t("ai.setup.testing") : t("conn.test")}
              </Button>
            </div>
          ) : (
            <small className="conn-key-env-note">{envNote}</small>
          )
        ) : (
          <div className="conn-key-row">
            <Input
              type={secret ? "password" : "text"}
              size="small"
              aria-label={label}
              placeholder={placeholder}
              value={draft}
              onChange={(e) => {
                setDraft(e.target.value)
                setFeedback(null)
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" && busy === null && draft.trim() && !unchanged) {
                  e.preventDefault()
                  handleSave()
                }
              }}
            />
            <Button
              size="small"
              variant="secondary"
              disabled={busy !== null || !draft.trim() || unchanged}
              onClick={handleSave}
            >
              {busy === "save" ? t("ai.setup.saving") : t("common.save")}
            </Button>
            {testable && (
              <Button
                size="small"
                variant="secondary"
                disabled={busy !== null || (!draft.trim() && !configured)}
                onClick={handleTest}
              >
                {busy === "test" ? t("ai.setup.testing") : t("conn.test")}
              </Button>
            )}
            {configured && (
              <Button size="small" variant="tertiary" disabled={busy !== null} onClick={handleClear}>
                {t("common.remove")}
              </Button>
            )}
          </div>
        )}
        {feedback && (
          <div className={`conn-key-feedback is-${feedback.kind}`} role="status">
            {feedback.kind === "ok" ? <CheckCircle2 size={12} /> : <AlertCircle size={12} />}
            <span>{feedback.message}</span>
          </div>
        )}
      </div>
    </details>
  )
}

function TableConnectForm({
  proposal,
  provider,
  providerLabel,
  busy,
  onCancel,
  onSubmit,
}: {
  proposal?: TableInput
  provider: string
  providerLabel: string
  busy: boolean
  onCancel: () => void
  onSubmit: (table: TableInput, useAiDesign: boolean) => void
}) {
  const { t } = useTranslation()
  const [design, setDesign] = useState(!!provider)
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        const values = new FormData(e.currentTarget)
        const get = (key: string) => String(values.get(key) ?? "").trim()
        onSubmit({ name: get("name"), url: get("url"), path: get("path") }, design)
      }}
    >
      <label>
        {t("conn.nameLabel")}
        <Input defaultValue={proposal?.name} name="name" maxLength={48} required autoFocus />
      </label>
      <label>
        {t("conn.urlLabel")}
        <Input
          defaultValue={proposal?.url}
          name="url"
          type="url"
          maxLength={1024}
          placeholder={t("conn.urlPlaceholder")}
          required
        />
      </label>
      <label>
        {t("conn.pathLabel")}
        <Input
          defaultValue={proposal?.path}
          name="path"
          maxLength={160}
          placeholder={t("conn.pathPlaceholder")}
        />
      </label>
      {provider && (
        <SwitchItem
          checked={design}
          label={t("conn.designSchemaLabel", { provider: providerLabel })}
          description={t("conn.designSchemaDesc")}
          onChange={setDesign}
        />
      )}
      <p>
        {t("conn.tableNote")}
        {!provider && " " + t("conn.tableNoProvider")}
      </p>
      <div className="actions">
        <Button variant="secondary" size="small" type="button" disabled={busy} onClick={onCancel}>
          {t("common.cancel")}
        </Button>
        <Button size="small" disabled={busy} type="submit">
          {busy ? t("conn.validatingTable") : t("conn.validateTable")}
        </Button>
      </div>
    </form>
  )
}

function providerDisplayLabel(provider: string, t: (key: TranslationKey) => string) {
  return provider === "codex"
    ? t("model.codex")
    : provider === "claude"
      ? t("model.claude")
      : provider === "antigravity"
        ? t("model.antigravity")
        : t("model.compatibleApi")
}

export function ConnectionsPanel({
  configure,
  provider,
  httpId,
  inline = false,
  footerSlot,
  onKeysChanged,
  onClose,
}: {
  configure: (next: Catalog) => void
  provider: string
  httpId?: string
  inline?: boolean
  footerSlot?: ReactNode
  onKeysChanged?: () => void
  onClose?: () => void
}) {
  const { t } = useTranslation()
  const { catalog } = useContext(DataContext)
  const { epoch } = catalog
  const [add, show] = useState<AddMode>(null)
  const [busy, wait] = useState(false)
  const [remove, confirm] = useState("")
  const [message, report] = useState("")

  const [keys, setKeys] = useState<DataSourceKeysStatus | null>(null)

  useEffect(() => {
    let active = true
    void getDataSourceKeys()
      .then((status) => {
        if (active) setKeys(status)
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [epoch])

  function localizeError(e: unknown) {
    const msg = String(e)
    return Object.hasOwn(en, msg) ? t(msg as TranslationKey) : msg
  }

  async function perform(work: () => Promise<Catalog>, exit = false) {
    if (busy) return
    wait(true)
    report("")
    try {
      const next = await work()
      configure(next)
      show(null)
      confirm("")
      if (exit) onClose?.()
    } catch (e) {
      report(localizeError(e))
    } finally {
      wait(false)
    }
  }

  const providerLabel = providerDisplayLabel(provider, t)

  const finnhubConfigured = keys?.finnhub.configured ?? false
  const finnhubSource = keys?.finnhub.source ?? ""
  const secConfigured = keys?.sec.configured ?? false
  const secSource = keys?.sec.source ?? ""

  return (
    <div className={inline ? "connections is-inline" : "connections"}>
      <p className={inline ? "connections-intro" : undefined}>{t("conn.intro")}</p>
      {add === "table" ? (
        <TableConnectForm
          provider={provider}
          providerLabel={providerLabel}
          busy={busy}
          onCancel={() => show(null)}
          onSubmit={(table, useAiDesign) =>
            void perform(() =>
              connectTable(
                epoch,
                table,
                useAiDesign && provider ? (provider as Provider) : undefined,
                httpId,
              ),
            )
          }
        />
      ) : add === "mcp" ? (
        <form
          onSubmit={(e) => {
            e.preventDefault()
            const values = new FormData(e.currentTarget)
            const get = (key: string) => String(values.get(key) ?? "").trim()
            void perform(() =>
              connectMcp(epoch, {
                name: get("name"),
                url: get("url"),
                authHeader: get("authHeader"),
              }),
            )
          }}
        >
          <label>
            {t("conn.nameLabel")}
            <Input name="name" maxLength={48} placeholder={t("conn.mcpNamePlaceholder")} required autoFocus />
          </label>
          <label>
            {t("conn.mcpUrlLabel")}
            <Input
              name="url"
              type="url"
              maxLength={1024}
              placeholder={t("conn.mcpUrlOnlinePlaceholder")}
              required
            />
          </label>
          <label>
            {t("conn.authHeaderLabel")}
            <Input name="authHeader" maxLength={64} placeholder={t("conn.authHeaderPlaceholder")} />
          </label>
          <p>
            {t("conn.mcpEnvNote")}{" "}
            <button
              className="ai-inline-link"
              type="button"
              onClick={() => void editConnection().catch((error) => report(localizeError(error)))}
            >
              {t("ai.setup.openEnv")}
            </button>
          </p>
          <p>{t("conn.mcpNote")}</p>
          <div className="actions">
            <Button variant="secondary" size="small" type="button" disabled={busy} onClick={() => show(null)}>
              {t("common.cancel")}
            </Button>
            <Button size="small" disabled={busy} type="submit">
              {busy ? t("conn.handshaking") : t("conn.connectMcp")}
            </Button>
          </div>
        </form>
      ) : (
        <div className="actions connections-add-actions">
          <Button variant="secondary" size="small" disabled={busy} onClick={() => show("table")}>
            <Plus size={16} />
            {t("conn.addJsonTable")}
          </Button>
          <Button variant="secondary" size="small" disabled={busy} onClick={() => show("mcp")}>
            <Plug size={15} />
            {t("conn.addMcp")}
          </Button>
        </div>
      )}
      {message && (
        <div className="notice" role="alert">
          {message}
        </div>
      )}
      {catalog.available.map((c) => {
        const removable = c.type === "https_json" || c.type === "mcp"
        const active = c.enabled && (c.id !== "finnhub" || finnhubConfigured)
        const displayName =
          c.id === "financials"
            ? t("conn.name.financials")
            : c.id === "portfolio"
              ? t("conn.name.portfolio")
              : c.id === "journal"
                ? t("conn.name.journal")
                : c.name
        return (
          <section key={c.id}>
            <div className="connection-row">
              {c.type === "mcp" ? <Plug size={16} /> : <Database />}
              <span className={`ai-dot${active ? " is-ready" : ""}`} aria-hidden="true" />
              <strong>{displayName}</strong>
              {c.type === "mcp" && (
                <IconButton
                  aria-label={t("conn.refreshMcpAria", { name: displayName })}
                  title={t("conn.refreshMcpTitle")}
                  icon={<RefreshCw size={15} />}
                  size="small"
                  variant="tertiary"
                  disabled={busy}
                  onClick={() => void perform(() => refreshMcp(epoch, c.id))}
                />
              )}
              <Button
                variant="secondary"
                size="small"
                disabled={busy}
                onClick={() => void perform(() => setSource(epoch, c.id, !c.enabled))}
              >
                {c.enabled ? t("common.disable") : t("common.enable")}
              </Button>
              {removable && (
                <IconButton
                  aria-label={t("conn.removeAria", { name: displayName })}
                  icon={<Trash2 size={16} />}
                  size="small"
                  variant="tertiary"
                  appearance="destructive"
                  disabled={busy}
                  onClick={() => confirm(c.id)}
                />
              )}
            </div>
            <small>
              {SOURCE_DESCRIPTION_KEYS[c.id]
                ? t(SOURCE_DESCRIPTION_KEYS[c.id])
                : c.type === "mcp"
                  ? t("conn.mcpSource")
                  : c.type === "https_json"
                    ? t("conn.jsonTableSource")
                    : c.summary}
              {c.mcp &&
                ` · ${c.mcp.host} · ${c.mcp.authConfigured ? t("conn.authConfigured") : t("conn.noAuth")}`}
            </small>

            {c.id === "finnhub" && (
              <DataSourceKeyPanel
                provider="finnhub"
                keysLoaded={keys !== null}
                configured={finnhubConfigured}
                source={finnhubSource}
                statusLabel={finnhubConfigured ? (keys?.finnhub.hint ?? "") : t("settings.aiNotConfigured")}
                statusTone={finnhubConfigured ? "ready" : "warn"}
                clearAfterSave
                secret
                testable
                expandWhenMissing
                summaryLabel={t("finnhub.keyLabel")}
                label={t("finnhub.keyLabel")}
                labelIcon={<KeyRound size={12} aria-hidden="true" />}
                placeholder={finnhubConfigured ? t("finnhub.replacePlaceholder") : t("finnhub.placeholder")}
                envNote={t("finnhub.envManaged")}
                savedMessage={t("finnhub.keySaved")}
                clearedMessage={t("finnhub.keyCleared")}
                localizeError={localizeError}
                onKeysUpdated={(next) => {
                  setKeys(next)
                  onKeysChanged?.()
                }}
              />
            )}

            {c.id === "sec" && (
              <DataSourceKeyPanel
                provider="sec"
                keysLoaded={keys !== null}
                configured={secConfigured}
                source={secSource}
                statusLabel={secConfigured ? (keys?.sec.value ?? "") : t("sec.contactDefault")}
                statusTone={secConfigured ? "ready" : "neutral"}
                initialValue={keys?.sec.value ?? ""}
                summaryLabel={t("sec.advancedContact")}
                label={t("sec.contactLabel")}
                placeholder={t("sec.contactPlaceholder")}
                envNote={t("sec.envManaged")}
                savedMessage={t("sec.contactSaved")}
                clearedMessage={t("sec.contactCleared")}
                localizeError={localizeError}
                onKeysUpdated={setKeys}
              />
            )}

            {c.mcp && (
              <details key={epoch} open={!c.mcp.tools.some((tool) => tool.approved)}>
                <summary>{t("conn.manageTools")}</summary>
                <form
                  onSubmit={(e) => {
                    e.preventDefault()
                    const names = new FormData(e.currentTarget).getAll("tool").map(String)
                    void perform(() => authorizeMcp(epoch, c.id, names))
                  }}
                >
                  <p>{t("conn.approvalHint")}</p>
                  {c.mcp.tools.map((tool) => (
                    <div key={tool.name} className="conn-tool-item">
                      <Checkbox name="tool" value={tool.name} disabled={busy} defaultChecked={tool.approved}>
                        <code>{tool.remoteName}</code>
                      </Checkbox>
                      <small>{tool.description}</small>
                      <small>
                        {t("conn.params", {
                          value:
                            Object.keys((tool.parameters.properties ?? {}) as object).join(", ") ||
                            t("common.none"),
                        })}
                      </small>
                    </div>
                  ))}
                  <Button size="small" type="submit" disabled={busy}>
                    {t("conn.applyTools")}
                  </Button>
                </form>
              </details>
            )}
            {c.schema && (
              <details>
                <summary>
                  {t("conn.tableSchema", {
                    mode: c.schema.history ? t("conn.keepHistory") : t("conn.latestSnapshot"),
                  })}
                </summary>
                <div>
                  <p>{c.schema.columns.map((f) => f.name).join(", ")}</p>
                </div>
              </details>
            )}
            {remove === c.id && (
              <>
                <p>{c.type === "mcp" ? t("conn.removeMcpWarn") : t("conn.removeTableWarn")}</p>
                <div className="actions">
                  <Button variant="secondary" size="small" onClick={() => confirm("")}>
                    {t("common.cancel")}
                  </Button>
                  <Button
                    variant="secondary"
                    size="small"
                    disabled={busy}
                    buttonType="destructive"
                    onClick={() => void perform(() => setSource(epoch, c.id, null))}
                  >
                    {t("conn.confirmRemove")}
                  </Button>
                </div>
              </>
            )}
          </section>
        )
      })}
      {footerSlot}
      {!inline && (
        <div className="actions">
          <Button size="small" disabled={busy} onClick={onClose}>
            {t("common.done")}
          </Button>
        </div>
      )}
    </div>
  )
}

export function Connections({
  close,
  configure,
  proposal,
  provider,
  httpId,
}: {
  close: () => void
  configure: (next: Catalog) => void
  provider: string
  httpId?: string
  proposal?: TableInput
}) {
  const { t } = useTranslation()
  const { catalog } = useContext(DataContext)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")

  if (proposal) {
    return (
      <Modal title={t("conn.addJsonTable")} close={() => !busy && close()}>
        <div className="connections">
          <TableConnectForm
            proposal={proposal}
            provider={provider}
            providerLabel={providerDisplayLabel(provider, t)}
            busy={busy}
            onCancel={close}
            onSubmit={(table, useAiDesign) => {
              if (busy) return
              setBusy(true)
              setMessage("")
              void connectTable(
                catalog.epoch,
                table,
                useAiDesign && provider ? (provider as Provider) : undefined,
                httpId,
              )
                .then((next) => {
                  configure(next)
                  close()
                })
                .catch((e) => {
                  const msg = String(e)
                  setMessage(Object.hasOwn(en, msg) ? t(msg as TranslationKey) : msg)
                })
                .finally(() => setBusy(false))
            }}
          />
          {message && (
            <div className="notice" role="alert">
              {message}
            </div>
          )}
        </div>
      </Modal>
    )
  }

  return (
    <Modal title={t("conn.title")} close={close}>
      <ConnectionsPanel configure={configure} provider={provider} httpId={httpId} onClose={close} />
    </Modal>
  )
}
