import { useTranslation } from "react-i18next"
import { en, getResolvedLocale, type TranslationKey } from "../../lib/i18n"
import { Button, IconButton, Input, SwitchItem } from "@openuidev/react-ui"
import { useContext, useState } from "react"
import { Database, Plug, Plus, RefreshCw, Trash2 } from "lucide-react"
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
  type TableInput,
} from "../../lib/ipc"
import { dashboardInterpreter } from "../../openui/dataTools"
import type { Catalog } from "../../lib/workspace"

type AddMode = null | "table" | "mcp"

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
  const { catalog, date } = useContext(DataContext)
  const { online, epoch } = catalog
  const [design, setDesign] = useState(!!provider)
  const [add, show] = useState<AddMode>(proposal ? "table" : null)
  const [busy, wait] = useState(false)
  const [remove, confirm] = useState("")
  const [message, report] = useState("")
  const [result, display] = useState<Record<string, string>>({})
  async function perform(work: () => Promise<Catalog>, exit = false) {
    if (busy) return
    wait(true)
    report("")
    try {
      const next = await work()
      configure(next)
      display({})
      show(null)
      confirm("")
      if (exit) close()
    } catch (e) {
      report(String(e))
    } finally {
      wait(false)
    }
  }
  async function test({ id, probe }: Catalog["available"][number]) {
    if (!probe) return
    wait(true)
    display({ ...result, [id]: t("common.loading") })
    try {
      const data = await dashboardInterpreter(catalog, "dashboard")(probe.name, probe.arguments, date)
      if (data.secCache) {
        const { reason, observedAt } = data.secCache
        const cause = Object.hasOwn(en, reason) ? t(reason as TranslationKey) : t("sec.unavailable")
        display({
          ...result,
          [id]:
            cause + " " + t("sec.cached", { time: new Date(observedAt).toLocaleString(getResolvedLocale()) }),
        })
        return
      }
      display({
        ...result,
        [id]: t("conn.testSummary", {
          asOf: data.asOf,
          rows: data.rows.length,
          cols: data.columns.join(", "),
        }),
      })
    } catch (e) {
      display({ ...result, [id]: String(e) })
    } finally {
      wait(false)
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
  return (
    <Modal
      title={t("conn.title")}
      close={() => {
        if (!busy) close()
      }}
    >
      <div className="connections">
        <p>{t("conn.intro")}</p>
        {catalog.available.map((c) => {
          const tools = catalog.tools.filter((t) => t.connection === c.id)
          const removable = c.type === "https_json" || c.type === "mcp"
          return (
            <section key={c.id}>
              <div className="connection-row">
                {c.type === "mcp" ? <Plug size={16} /> : <Database />}
                <strong>{c.name}</strong>
                {c.type === "mcp" && (
                  <IconButton
                    aria-label={t("conn.refreshMcpAria", { name: c.name })}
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
                  disabled={busy || !tools.length || !c.probe}
                  onClick={() => void test(c)}
                >
                  {t("conn.test")}
                </Button>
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
                    aria-label={t("conn.removeAria", { name: c.name })}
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
                    : c.type === "mcp"
                      ? t("conn.mcpSource")
                      : c.summary}
                {c.mcp &&
                  ` · ${c.mcp.host} · ${c.mcp.authConfigured ? t("conn.authConfigured") : t("conn.noAuth")}`}
              </small>
              {c.id === "sec" && (
                <small style={{ display: "block" }}>
                  {t("sec.config")}{" "}
                  <button
                    type="button"
                    className="ai-inline-link"
                    onClick={() => void editConnection().catch((error) => report(String(error)))}
                  >
                    {t("ai.setup.openEnv")}
                  </button>
                </small>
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
              {!c.mcp && tools.length > 0 && (
                <details>
                  <summary>{t("conn.sharedTools", { count: tools.length })}</summary>
                  {tools.map((tool) => {
                    const cols = (tool.output as { columns?: string[] } | undefined)?.columns ?? []
                    return (
                      <div key={tool.name}>
                        <code>{tool.name}</code>
                        <p>
                          {t("conn.params", {
                            value:
                              Object.keys((tool.parameters.properties ?? {}) as object)
                                .filter((name) => name !== "connection")
                                .join(", ") || t("common.none"),
                          })}
                        </p>
                        {c.type !== "mcp" && (
                          <small>{t("conn.returnCols", { value: cols.join(", ") })}</small>
                        )}
                      </div>
                    )
                  })}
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
                    <code>{c.id}</code>
                    <p>{c.schema.columns.map((f) => f.name + " " + f.type).join(", ")}</p>
                    <small>
                      {t("conn.primaryKey", {
                        value: c.schema.primaryKey.join(", ") || t("conn.rowIndex"),
                      })}
                    </small>
                    {!!c.schema.indexes.length && (
                      <p>{t("conn.indexes", { value: c.schema.indexes.join(", ") })}</p>
                    )}
                  </div>
                </details>
              )}
              {result[c.id] && <p role="status">{result[c.id]}</p>}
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
              <Button
                variant="secondary"
                size="small"
                type="button"
                disabled={busy}
                onClick={() => show(null)}
              >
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
              <Input
                name="name"
                maxLength={48}
                placeholder={t("conn.mcpNamePlaceholder")}
                required
                autoFocus
              />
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
                onClick={() => void editConnection().catch((error) => report(String(error)))}
              >
                {t("ai.setup.openEnv")}
              </button>
            </p>
            <p>{t("conn.mcpNote")}</p>
            <div className="actions">
              <Button
                variant="secondary"
                size="small"
                type="button"
                disabled={busy}
                onClick={() => show(null)}
              >
                {t("common.cancel")}
              </Button>
              <Button size="small" disabled={busy} type="submit">
                {busy ? t("conn.handshaking") : t("conn.connectMcp")}
              </Button>
            </div>
          </form>
        ) : (
          <div className="actions" style={{ justifyContent: "flex-start" }}>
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
        <div className="actions">
          <Button
            variant="secondary"
            size="small"
            disabled={busy}
            onClick={() => void perform(() => setMarket(!online), true)}
          >
            {online ? t("conn.disablePublicData") : t("conn.enablePublicData")}
          </Button>
          <Button size="small" disabled={busy} onClick={close}>
            {t("common.done")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
