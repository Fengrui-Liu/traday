import { useEffect, useState, type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, SwitchItem } from "@openuidev/react-ui"
import { Cpu, Database, LockKeyhole, Monitor, Plus, SlidersHorizontal, Trash2 } from "lucide-react"
import { Checkbox, PageHeader, Select } from "../../components/Controls"
import { AIRuntimePicker } from "./AIRuntimePicker"
import type { BrokerSyncRequest } from "./brokerages"
import { ConnectionsPanel } from "./Connections"
import { LocalMcpSection } from "./LocalMcpSection"
import { activeRuntimeId, runtimeCopy } from "./runtime"
import { getNewsStatus, saveNewsFeeds } from "../../lib/ipc/news"
import type { CustomFeed } from "../news/types"
import type { LocalePref, TranslationKey } from "../../lib/i18n"
import type { NewsTranslateMode, Preferences, PreferencesState } from "./preferences"
import type { Catalog } from "../../lib/workspace"

type SectionId = "ai" | "assistant" | "general" | "sources"

const START_LABEL_KEYS: Record<Preferences["start"], TranslationKey> = {
  last: "settings.startLast",
  boards: "settings.startBoards",
  journal: "settings.startJournal",
  news: "settings.startNews",
  methods: "settings.startMethods",
}

const LOCALE_LABEL_KEYS: Record<LocalePref, TranslationKey> = {
  system: "settings.languageSystem",
  "zh-CN": "settings.languageZh",
  en: "settings.languageEn",
}

const NEWS_TRANSLATE_LABEL_KEYS: Record<NewsTranslateMode, TranslationKey> = {
  ai: "settings.newsTranslateAiShort",
  macos: "settings.newsTranslateMacosShort",
  off: "settings.newsTranslateOffShort",
}

function SettingsSection({
  id,
  open,
  onToggle,
  icon,
  title,
  subtitle,
  status,
  children,
}: {
  id: SectionId
  open: boolean
  onToggle: (id: SectionId, nextOpen: boolean) => void
  icon: ReactNode
  title: string
  subtitle: string
  status: ReactNode
  children: ReactNode
}) {
  return (
    <details
      className="settings-card"
      data-settings-section={id}
      open={open}
      onToggle={(event) => onToggle(id, event.currentTarget.open)}
    >
      <summary className="settings-card-summary">
        <span className="settings-card-icon" aria-hidden="true">
          {icon}
        </span>
        <span className="settings-card-meta">
          <span className="settings-card-title">{title}</span>
          <span className="settings-card-desc">{subtitle}</span>
        </span>
        <span className="settings-card-status">{status}</span>
      </summary>
      <div className="settings-card-body">{children}</div>
    </details>
  )
}

function CustomRssSection({
  onChanged,
  notify,
}: {
  onChanged?: () => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const [feeds, setFeeds] = useState<CustomFeed[]>([])
  const [newName, setNewName] = useState("")
  const [newUrl, setNewUrl] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    let active = true
    void getNewsStatus()
      .then((res) => {
        if (active) setFeeds(res.feeds)
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [])

  const enabledCount = feeds.filter((f) => f.enabled).length

  async function persist(next: CustomFeed[], toast?: string) {
    setBusy(true)
    setError("")
    try {
      const saved = await saveNewsFeeds(next)
      setFeeds(saved)
      onChanged?.()
      if (toast) notify(toast)
      return true
    } catch (e) {
      setError(String(e))
      return false
    } finally {
      setBusy(false)
    }
  }

  async function addFeed() {
    if (!newName.trim() || !newUrl.trim()) return
    const ok = await persist(
      [...feeds, { id: crypto.randomUUID(), name: newName.trim(), url: newUrl.trim(), enabled: true }],
      t("news.modal.feedAdded"),
    )
    if (ok) {
      setNewName("")
      setNewUrl("")
    }
  }

  return (
    <details
      className="settings-advanced-details"
      open={open}
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary className="settings-advanced-summary">
        <span>{t("news.modal.customRssTitle")}</span>
        {enabledCount > 0 && (
          <span className="settings-status-pill is-ready">
            {t("settings.rssEnabledCount", { count: enabledCount })}
          </span>
        )}
      </summary>
      <div className="settings-rss-body">
        <p className="secondary">{t("news.modal.customRssDesc")}</p>
        <div className="settings-rss-add">
          <Input
            size="small"
            placeholder={t("news.modal.feedNamePlaceholder")}
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
          />
          <Input
            size="small"
            placeholder="https://example.com/rss.xml"
            value={newUrl}
            onChange={(e) => setNewUrl(e.target.value)}
          />
          <Button
            size="small"
            iconLeft={<Plus size={13} />}
            disabled={busy || !newName.trim() || !newUrl.trim()}
            onClick={() => void addFeed()}
          >
            {t("common.add")}
          </Button>
        </div>
        {error && <p className="danger">{error}</p>}
        {feeds.length > 0 && (
          <div className="settings-rss-list">
            {feeds.map((f) => (
              <div key={f.id} className="settings-rss-item">
                <Checkbox
                  className="settings-rss-toggle"
                  checked={f.enabled}
                  disabled={busy}
                  onChange={() =>
                    void persist(feeds.map((x) => (x.id === f.id ? { ...x, enabled: !x.enabled } : x)))
                  }
                >
                  <b>{f.name}</b>
                </Checkbox>
                <span className="settings-rss-url">{f.url}</span>
                <button
                  type="button"
                  className="jf-del-icon"
                  disabled={busy}
                  aria-label={t("news.modal.deleteFeedAria", { name: f.name })}
                  onClick={() => void persist(feeds.filter((x) => x.id !== f.id))}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </details>
  )
}

export function SettingsPage({
  settings,
  catalog,
  date,
  setDate,
  configure,
  onKeysChanged,
  onSyncBrokerage,
  notify,
}: {
  settings: PreferencesState
  catalog: Catalog
  date: string
  setDate: (date: string) => void
  configure: (next: Catalog) => void
  onKeysChanged?: () => void
  onSyncBrokerage?: (req: BrokerSyncRequest) => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const { prefs, patch, provider, providers } = settings
  const [openSections, setOpenSections] = useState<Record<SectionId, boolean>>({
    ai: false,
    assistant: false,
    general: false,
    sources: false,
  })
  const [sourcesAdvancedOpen, setSourcesAdvancedOpen] = useState(false)

  function handleToggle(id: SectionId, nextOpen: boolean) {
    setOpenSections((prev) => (prev[id] === nextOpen ? prev : { ...prev, [id]: nextOpen }))
  }

  const enabled = catalog.available.filter((c) => c.enabled)
  const today = new Date().toISOString().slice(0, 10)
  const activeRuntime = activeRuntimeId(provider, providers)
  const activeRuntimeLabel = activeRuntime
    ? activeRuntime === "compatible" || activeRuntime === "local"
      ? providers.http?.model
        ? `${runtimeCopy(activeRuntime).title} · ${providers.http.model}`
        : runtimeCopy(activeRuntime).title
      : runtimeCopy(activeRuntime).title
    : null
  const assistantEnabledCount =
    Number(prefs.suggest) + Number(prefs.useMethods) + Number(prefs.trustClientPermissions)
  const startLabel = t(START_LABEL_KEYS[prefs.start])
  const localeLabel = t(LOCALE_LABEL_KEYS[prefs.locale])
  const newsTranslateLabel = t(NEWS_TRANSLATE_LABEL_KEYS[prefs.newsTranslate])

  return (
    <div className="wp-page settings-root">
      <PageHeader className="work-title settings-header-row" title={t("settings.title")} />
      <div className="wp-scroll">
        <div className="settings-page">
          <div className="settings-accordion" aria-label={t("settings.title")}>
            <SettingsSection
              id="ai"
              open={openSections.ai}
              onToggle={handleToggle}
              icon={<Cpu size={16} />}
              title={t("settings.aiSection")}
              subtitle={t("settings.aiSubtitle")}
              status={
                activeRuntimeLabel ? (
                  <span className="settings-status-pill is-ready">
                    <span className="ai-dot is-ready" aria-hidden="true" />
                    <span>{activeRuntimeLabel}</span>
                  </span>
                ) : (
                  <span className="settings-status-pill is-warn">{t("settings.aiNotConfigured")}</span>
                )
              }
            >
              <AIRuntimePicker
                settings={settings}
                onSyncBrokerage={onSyncBrokerage}
                notify={notify}
                visible={openSections.ai}
              />
            </SettingsSection>

            <SettingsSection
              id="assistant"
              open={openSections.assistant}
              onToggle={handleToggle}
              icon={<SlidersHorizontal size={16} />}
              title={t("settings.assistantSection")}
              subtitle={t("settings.assistantSubtitle")}
              status={
                <span className={`settings-status-pill${assistantEnabledCount > 0 ? " is-ready" : ""}`}>
                  {assistantEnabledCount > 0
                    ? t("settings.assistantCount", { enabled: assistantEnabledCount, total: 3 })
                    : t("settings.assistantAllOff")}
                </span>
              }
            >
              <div className="settings-group">
                <div>
                  <SwitchItem
                    checked={prefs.suggest}
                    label={t("settings.suggestLabel")}
                    description={t("settings.suggestDesc")}
                    onChange={(suggest) => patch({ suggest })}
                  />
                </div>
                <div>
                  <SwitchItem
                    checked={prefs.useMethods}
                    label={t("settings.useMethodsLabel")}
                    description={t("settings.useMethodsDesc")}
                    onChange={(useMethods) => patch({ useMethods })}
                  />
                </div>
                <div>
                  <SwitchItem
                    checked={prefs.trustClientPermissions}
                    label={t("settings.trustClientPermissionsLabel")}
                    description={t("settings.trustClientPermissionsDesc")}
                    onChange={(trustClientPermissions) => patch({ trustClientPermissions })}
                  />
                </div>
              </div>
            </SettingsSection>

            <SettingsSection
              id="general"
              open={openSections.general}
              onToggle={handleToggle}
              icon={<Monitor size={16} />}
              title={t("settings.generalSection")}
              subtitle={t("settings.generalSubtitle")}
              status={
                <span className="settings-status-pill">
                  {startLabel} · {localeLabel} · {newsTranslateLabel}
                </span>
              }
            >
              <div className="settings-group">
                <label>
                  {t("settings.startPageLabel")}
                  <Select
                    size="md"
                    aria-label={t("settings.startPageLabel")}
                    value={prefs.start}
                    onChange={(e) => patch({ start: e.target.value as Preferences["start"] })}
                  >
                    <option value="last">{t("settings.startLast")}</option>
                    <option value="boards">{t("settings.startBoards")}</option>
                    <option value="journal">{t("settings.startJournal")}</option>
                    <option value="news">{t("settings.startNews")}</option>
                    <option value="methods">{t("settings.startMethods")}</option>
                  </Select>
                </label>
                <label>
                  {t("settings.languageLabel")}
                  <Select
                    size="md"
                    aria-label={t("settings.languageLabel")}
                    value={prefs.locale}
                    onChange={(e) => patch({ locale: e.target.value as LocalePref })}
                  >
                    <option value="system">{t("settings.languageSystem")}</option>
                    <option value="zh-CN">{t("settings.languageZh")}</option>
                    <option value="en">{t("settings.languageEn")}</option>
                  </Select>
                </label>
                <div>
                  <div>
                    <label htmlFor="news-translate-mode">{t("settings.newsTranslateLabel")}</label>
                    <p>
                      {prefs.newsTranslate === "ai"
                        ? t("settings.newsTranslateAiHint")
                        : prefs.newsTranslate === "macos"
                          ? t("settings.newsTranslateMacosHint")
                          : t("settings.newsTranslateOffHint")}
                    </p>
                  </div>
                  <Select
                    size="md"
                    id="news-translate-mode"
                    aria-label={t("settings.newsTranslateLabel")}
                    value={prefs.newsTranslate}
                    onChange={(e) => patch({ newsTranslate: e.target.value as NewsTranslateMode })}
                  >
                    <option value="ai">{t("settings.newsTranslateAiOption")}</option>
                    <option value="macos">{t("settings.newsTranslateMacosOption")}</option>
                    <option value="off">{t("settings.newsTranslateOffOption")}</option>
                  </Select>
                </div>
              </div>
            </SettingsSection>

            <SettingsSection
              id="sources"
              open={openSections.sources}
              onToggle={handleToggle}
              icon={<Database size={16} />}
              title={t("settings.sourcesSection")}
              subtitle={t("settings.sourcesSubtitle")}
              status={
                <>
                  {date && (
                    <span className="settings-status-pill is-warn">
                      {t("settings.filingsCutoffBadge", { date })}
                    </span>
                  )}
                  <span className={`settings-status-pill${enabled.length ? " is-ready" : ""}`}>
                    {enabled.length > 0 && <span className="ai-dot is-ready" aria-hidden="true" />}
                    <span>{t("settings.enabledConnections", { count: enabled.length })}</span>
                  </span>
                </>
              }
            >
              <div className="settings-sources-body">
                <ConnectionsPanel
                  inline
                  configure={configure}
                  provider={provider}
                  httpId={providers.http?.id}
                  onKeysChanged={onKeysChanged}
                  footerSlot={
                    <>
                      <CustomRssSection onChanged={onKeysChanged} notify={notify} />
                      <LocalMcpSection epoch={catalog.epoch} notify={notify} />
                      {(date || catalog.tools.some((tool) => tool.name === "reports")) && (
                        <details
                          className="settings-advanced-details"
                          open={sourcesAdvancedOpen || Boolean(date)}
                          onToggle={(event) => setSourcesAdvancedOpen(event.currentTarget.open)}
                        >
                          <summary className="settings-advanced-summary">
                            <span>{t("settings.sourcesAdvanced")}</span>
                            {date && (
                              <span className="settings-status-pill is-warn">
                                {t("settings.filingsCutoffBadge", { date })}
                              </span>
                            )}
                          </summary>
                          <div className="settings-group settings-filings-bar">
                            <div>
                              <div>
                                <label htmlFor="filings-date">{t("settings.filingsDateLabel")}</label>
                                <p>{t("settings.filingsDateDesc")}</p>
                              </div>
                              <div className="filings-date">
                                <Input
                                  id="filings-date"
                                  size="small"
                                  type="date"
                                  max={today}
                                  value={date || today}
                                  onChange={(event) => setDate(event.target.value)}
                                />
                                {date && (
                                  <Button size="small" variant="tertiary" onClick={() => setDate("")}>
                                    {t("common.latest")}
                                  </Button>
                                )}
                              </div>
                            </div>
                          </div>
                        </details>
                      )}
                    </>
                  }
                />
              </div>
            </SettingsSection>
          </div>

          <details className="settings-privacy">
            <summary className="settings-privacy-summary">
              <LockKeyhole size={14} aria-hidden="true" />
              <span className="settings-privacy-title">{t("settings.privacyTitle")}</span>
              <span className="settings-privacy-short">{t("settings.privacyShort")}</span>
            </summary>
            <p className="settings-privacy-body">{t("settings.privacyNote")}</p>
          </details>
        </div>
      </div>
    </div>
  )
}
