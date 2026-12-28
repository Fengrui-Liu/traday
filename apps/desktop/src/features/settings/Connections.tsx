import { useTranslation } from "react-i18next"
import { en, type TranslationKey } from "../../lib/i18n"
import { Button, IconButton, Input, SwitchItem } from "@openuidev/react-ui"
import { useContext, useEffect, useState, type ReactNode } from "react"
import { AlertCircle, CheckCircle2, Database, KeyRound, Plug, Plus, RefreshCw, Trash2 } from "lucide-react"
import { Modal } from "../../components/Modal"
import { DataContext } from "../boards/Surface"
import {
  authorizeMcp,
  setSource,
  setMarket,
  connectTable,
  connectMcp,
  editConnection,
  refreshMcp,
  getDataSourceKeys,
  saveDataSourceKey,
  testDataSourceKey,
  type DataSourceKeysStatus,
  type TableInput,
} from "../../lib/ipc"
import type { Catalog } from "../../lib/workspace"

type AddMode = null | "table" | "mcp"
type KeyFeedback = { kind: "ok" | "err"; message: string } | null

export function ConnectionsPanel({
  configure,
  proposal,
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
  proposal?: TableInput
  inline?: boolean
  footerSlot?: ReactNode
  onKeysChanged?: () => void
  onClose?: () => void
}) {
  const { t } = useTranslation()
  const { catalog } = useContext(DataContext)
  const { online, epoch } = catalog
  const [design, setDesign] = useState(!!provider)
  const [add, show] = useState<AddMode>(proposal ? "table" : null)
  const [busy, wait] = useState(false)
  const [remove, confirm] = useState("")
  const [message, report] = useState("")

  const [keys, setKeys] = useState<DataSourceKeysStatus | null>(null)
  const [finnhubDraft, setFinnhubDraft] = useState("")
  const [finnhubBusy, setFinnhubBusy] = useState<"save" | "test" | "clear" | null>(null)
  const [finnhubFeedback, setFinnhubFeedback] = useState<KeyFeedback>(null)

  const [secDraft, setSecDraft] = useState("")
  const [secBusy, setSecBusy] = useState<"save" | "clear" | null>(null)
  const [secFeedback, setSecFeedback] = useState<KeyFeedback>(null)

  useEffect(() => {
    let active = true
    void getDataSourceKeys()
      .then((status) => {
        if (!active) return
        setKeys(status)
        setSecDraft(status.sec.value)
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

  async function handleSaveFinnhub() {
    const trimmed = finnhubDraft.trim()
    if (!trimmed || finnhubBusy) return
    setFinnhubBusy("save")
    setFinnhubFeedback(null)
    try {
      const next = await saveDataSourceKey("finnhub", trimmed)
      setKeys(next)
      setFinnhubDraft("")
      setFinnhubFeedback({ kind: "ok", message: t("finnhub.keySaved") })
      onKeysChanged?.()
    } catch (e) {
      setFinnhubFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setFinnhubBusy(null)
    }
  }

  async function handleTestFinnhub() {
    if (finnhubBusy) return
    setFinnhubBusy("test")
    setFinnhubFeedback(null)
    try {
      const res = await testDataSourceKey("finnhub", finnhubDraft)
      const msg = Object.hasOwn(en, res.message) ? t(res.message as TranslationKey) : res.message
      setFinnhubFeedback({ kind: "ok", message: msg })
    } catch (e) {
      setFinnhubFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setFinnhubBusy(null)
    }
  }

  async function handleClearFinnhub() {
    if (finnhubBusy) return
    setFinnhubBusy("clear")
    setFinnhubFeedback(null)
    try {
      const next = await saveDataSourceKey("finnhub", null)
      setKeys(next)
      setFinnhubDraft("")
      setFinnhubFeedback({ kind: "ok", message: t("finnhub.keyCleared") })
      onKeysChanged?.()
    } catch (e) {
      setFinnhubFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setFinnhubBusy(null)
    }
  }

  async function handleSaveSec() {
    const trimmed = secDraft.trim()
    if (!trimmed || secBusy) return
    setSecBusy("save")
    setSecFeedback(null)
    try {
      const next = await saveDataSourceKey("sec", trimmed)
      setKeys(next)
      setSecDraft(next.sec.value)
      setSecFeedback({ kind: "ok", message: t("sec.contactSaved") })
    } catch (e) {
      setSecFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setSecBusy(null)
    }
  }

  async function handleClearSec() {
    if (secBusy) return
    setSecBusy("clear")
    setSecFeedback(null)
    try {
      const next = await saveDataSourceKey("sec", null)
      setKeys(next)
      setSecDraft("")
      setSecFeedback({ kind: "ok", message: t("sec.contactCleared") })
    } catch (e) {
      setSecFeedback({ kind: "err", message: localizeError(e) })
    } finally {
      setSecBusy(null)
    }
  }

  const providerLabel =
    provider === "codex"
      ? t("model.codex")
      : provider === "claude"
        ? t("model.claude")
        : provider === "antigravity"
          ? t("model.antigravity")
          : t("model.compatibleApi")

  const finnhubConfigured = keys?.finnhub.configured ?? false
  const finnhubSource = keys?.finnhub.source ?? ""
  const secConfigured = keys?.sec.configured ?? false
  const secSource = keys?.sec.source ?? ""

  return (
    <div className={inline ? "connections is-inline" : "connections"}>
      {inline ? (
        <div className="connections-public-toggle">
          <SwitchItem
            checked={online}
            disabled={busy}
            label={t("settings.publicDataLabel")}
            description={t("conn.intro")}
            onChange={(next) => void perform(() => setMarket(next))}
          />
        </div>
      ) : (
        <p>{t("conn.intro")}</p>
      )}
      {add === "table" && online ? (
        <form
          onSubmit={(e) => {
            e.preventDefault()
            const values = new FormData(e.currentTarget)
            const get = (key: string) => String(values.get(key) ?? "").trim()
            void perform(() =>
              connectTable(
                epoch,
                { name: get("name"), url: get("url"), path: get("path") },
                design ? provider : undefined,
                httpId,
              ),
            )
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
            <Button variant="secondary" size="small" type="button" disabled={busy} onClick={() => show(null)}>
              {t("common.cancel")}
            </Button>
            <Button size="small" disabled={busy} type="submit">
              {busy ? t("conn.validatingTable") : t("conn.validateTable")}
            </Button>
          </div>
        </form>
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
              placeholder={online ? t("conn.mcpUrlOnlinePlaceholder") : "http://127.0.0.1:8787/mcp"}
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
          {online && (
            <Button variant="secondary" size="small" disabled={busy} onClick={() => show("table")}>
              <Plus size={16} />
              {t("conn.addJsonTable")}
            </Button>
          )}
          <Button variant="secondary" size="small" disabled={busy} onClick={() => show("mcp")}>
            <Plug size={15} />
            {online ? t("conn.addMcp") : t("conn.addLocalMcp")}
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
        const active = c.enabled && (!c.external || online) && (c.id !== "finnhub" || finnhubConfigured)
        const displayName = c.id === "financials" ? t("conn.name.financials") : c.name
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
                  disabled={busy || (c.external && !online)}
                  onClick={() => void perform(() => refreshMcp(epoch, c.id))}
                />
              )}
              <Button
                variant="secondary"
                size="small"
                disabled={busy || (c.external && !online)}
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
              {c.id === "sec"
                ? t("conn.sec")
                : c.id === "yahoo"
                  ? t("conn.yahoo")
                  : c.id === "financials"
                    ? t("conn.financials")
                    : c.id === "fred"
                      ? t("conn.fred")
                      : c.id === "treasury"
                        ? t("conn.treasury")
                        : c.id === "finnhub"
                          ? t("conn.finnhub")
                          : c.id === "stooq"
                            ? t("conn.stooq")
                            : c.type === "mcp"
                              ? t("conn.mcpSource")
                              : c.type === "https_json"
                                ? t("conn.jsonTableSource")
                                : c.summary}
              {c.mcp &&
                ` · ${c.mcp.host} · ${c.mcp.authConfigured ? t("conn.authConfigured") : t("conn.noAuth")}`}
            </small>

            {c.id === "finnhub" && (
              <div className="conn-key-panel">
                <div className="conn-key-head">
                  <span className="conn-key-label">
                    <KeyRound size={12} aria-hidden="true" />
                    <span>{t("finnhub.keyLabel")}</span>
                  </span>
                  <span className={`settings-status-pill${finnhubConfigured ? " is-ready" : " is-warn"}`}>
                    {finnhubConfigured ? keys?.finnhub.hint : t("settings.aiNotConfigured")}
                  </span>
                </div>
                {finnhubSource === "env" ? (
                  <div className="conn-key-row">
                    <small className="conn-key-env-note">{t("finnhub.envManaged")}</small>
                    <Button
                      size="small"
                      variant="secondary"
                      disabled={finnhubBusy !== null || !online}
                      onClick={() => void handleTestFinnhub()}
                    >
                      {finnhubBusy === "test" ? t("ai.setup.testing") : t("conn.test")}
                    </Button>
                  </div>
                ) : (
                  <div className="conn-key-row">
                    <Input
                      type="password"
                      size="small"
                      aria-label={t("finnhub.keyLabel")}
                      placeholder={
                        finnhubConfigured ? t("finnhub.replacePlaceholder") : t("finnhub.placeholder")
                      }
                      value={finnhubDraft}
                      onChange={(e) => {
                        setFinnhubDraft(e.target.value)
                        setFinnhubFeedback(null)
                      }}
                    />
                    <Button
                      size="small"
                      variant="secondary"
                      disabled={finnhubBusy !== null || !finnhubDraft.trim()}
                      onClick={() => void handleSaveFinnhub()}
                    >
                      {finnhubBusy === "save" ? t("ai.setup.saving") : t("common.save")}
                    </Button>
                    <Button
                      size="small"
                      variant="secondary"
                      disabled={
                        finnhubBusy !== null || !online || (!finnhubDraft.trim() && !finnhubConfigured)
                      }
                      onClick={() => void handleTestFinnhub()}
                    >
                      {finnhubBusy === "test" ? t("ai.setup.testing") : t("conn.test")}
                    </Button>
                    {finnhubConfigured && (
                      <Button
                        size="small"
                        variant="tertiary"
                        disabled={finnhubBusy !== null}
                        onClick={() => void handleClearFinnhub()}
                      >
                        {t("common.remove")}
                      </Button>
                    )}
                  </div>
                )}
                {finnhubFeedback && (
                  <div className={`conn-key-feedback is-${finnhubFeedback.kind}`} role="status">
                    {finnhubFeedback.kind === "ok" ? <CheckCircle2 size={13} /> : <AlertCircle size={13} />}
                    <span>{finnhubFeedback.message}</span>
                  </div>
                )}
              </div>
            )}

            {c.id === "sec" && (
              <details className="conn-advanced">
                <summary className="conn-advanced-summary">
                  <span>{t("sec.advancedContact")}</span>
                  {secConfigured && <span className="settings-status-pill is-ready">{keys?.sec.value}</span>}
                </summary>
                <div className="conn-key-panel">
                  <div className="conn-key-head">
                    <span className="conn-key-label">{t("sec.contactLabel")}</span>
                    <span className={`settings-status-pill${secConfigured ? " is-ready" : ""}`}>
                      {secConfigured ? keys?.sec.value : t("sec.contactDefault")}
                    </span>
                  </div>
                  {secSource === "env" ? (
                    <small className="conn-key-env-note">{t("sec.envManaged")}</small>
                  ) : (
                    <div className="conn-key-row">
                      <Input
                        type="text"
                        size="small"
                        aria-label={t("sec.contactLabel")}
                        placeholder={t("sec.contactPlaceholder")}
                        value={secDraft}
                        onChange={(e) => {
                          setSecDraft(e.target.value)
                          setSecFeedback(null)
                        }}
                      />
                      <Button
                        size="small"
                        variant="secondary"
                        disabled={secBusy !== null || !secDraft.trim() || secDraft.trim() === keys?.sec.value}
                        onClick={() => void handleSaveSec()}
                      >
                        {secBusy === "save" ? t("ai.setup.saving") : t("common.save")}
                      </Button>
                      {secConfigured && (
                        <Button
                          size="small"
                          variant="tertiary"
                          disabled={secBusy !== null}
                          onClick={() => void handleClearSec()}
                        >
                          {t("common.remove")}
                        </Button>
                      )}
                    </div>
                  )}
                  {secFeedback && (
                    <div className={`conn-key-feedback is-${secFeedback.kind}`} role="status">
                      {secFeedback.kind === "ok" ? <CheckCircle2 size={13} /> : <AlertCircle size={13} />}
                      <span>{secFeedback.message}</span>
                    </div>
                  )}
                </div>
              </details>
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
                    <label key={tool.name}>
                      <span>
                        <input
                          type="checkbox"
                          name="tool"
                          value={tool.name}
                          disabled={busy}
                          defaultChecked={tool.approved}
                        />{" "}
                        <code>{tool.remoteName}</code>
                      </span>
                      <small>{tool.description}</small>
                      <small>
                        {t("conn.params", {
                          value:
                            Object.keys((tool.parameters.properties ?? {}) as object).join(", ") ||
                            t("common.none"),
                        })}
                      </small>
                    </label>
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
          <Button
            variant="secondary"
            size="small"
            disabled={busy}
            onClick={() => void perform(() => setMarket(!online), true)}
          >
            {online ? t("conn.disablePublicData") : t("conn.enablePublicData")}
          </Button>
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
  return (
    <Modal title={t("conn.title")} close={close}>
      <ConnectionsPanel
        configure={configure}
        proposal={proposal}
        provider={provider}
        httpId={httpId}
        onClose={close}
      />
    </Modal>
  )
}
