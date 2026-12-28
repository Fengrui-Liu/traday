import { useState, type ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { Button, Input, SwitchItem } from "@openuidev/react-ui"
import { Database, LockKeyhole, Monitor, SlidersHorizontal, Sparkles } from "lucide-react"
import { AIRuntimePicker } from "./AIRuntimePicker"
import { ConnectionsPanel } from "./Connections"
import { activeRuntimeId, runtimeCopy } from "./runtime"
import type { LocalePref, TranslationKey } from "../../lib/i18n"
import type { Preferences, PreferencesState } from "./preferences"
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

export function SettingsPage({
  settings,
  catalog,
  date,
  setDate,
  configure,
  onKeysChanged,
  notify,
}: {
  settings: PreferencesState
  catalog: Catalog
  date: string
  setDate: (date: string) => void
  configure: (next: Catalog) => void
  onKeysChanged?: () => void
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
  const assistantEnabledCount = Number(prefs.suggest) + Number(prefs.useMethods)
  const startLabel = t(START_LABEL_KEYS[prefs.start])
  const localeLabel = t(LOCALE_LABEL_KEYS[prefs.locale])

  return (
    <>
      <header className="dashboard-title work-title">
        <h1>{t("settings.title")}</h1>
      </header>
      <div className="work-scroll">
        <div className="settings-page">
          <div className="settings-accordion" aria-label={t("settings.title")}>
            <SettingsSection
              id="ai"
              open={openSections.ai}
              onToggle={handleToggle}
              icon={<Sparkles size={16} />}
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
              <AIRuntimePicker settings={settings} notify={notify} />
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
                    ? t("settings.assistantCount", { enabled: assistantEnabledCount, total: 2 })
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
                  {startLabel} · {localeLabel}
                </span>
              }
            >
              <div className="settings-group">
                <label>
                  {t("settings.startPageLabel")}
                  <select
                    aria-label={t("settings.startPageLabel")}
                    value={prefs.start}
                    onChange={(e) => patch({ start: e.target.value as Preferences["start"] })}
                  >
                    <option value="last">{t("settings.startLast")}</option>
                    <option value="boards">{t("settings.startBoards")}</option>
                    <option value="journal">{t("settings.startJournal")}</option>
                    <option value="news">{t("settings.startNews")}</option>
                    <option value="methods">{t("settings.startMethods")}</option>
                  </select>
                </label>
                <label>
                  {t("settings.languageLabel")}
                  <select
                    aria-label={t("settings.languageLabel")}
                    value={prefs.locale}
                    onChange={(e) => patch({ locale: e.target.value as LocalePref })}
                  >
                    <option value="system">{t("settings.languageSystem")}</option>
                    <option value="zh-CN">{t("settings.languageZh")}</option>
                    <option value="en">{t("settings.languageEn")}</option>
                  </select>
                </label>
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
                  <span
                    className={`settings-status-pill${catalog.online && enabled.length ? " is-ready" : ""}`}
                  >
                    {catalog.online && enabled.length > 0 && (
                      <span className="ai-dot is-ready" aria-hidden="true" />
                    )}
                    <span>
                      {catalog.online
                        ? t("settings.enabledConnections", { count: enabled.length })
                        : t("settings.publicDataOff")}
                    </span>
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
                    (date || catalog.tools.some((tool) => tool.name === "reports")) && (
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
                    )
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
    </>
  )
}
