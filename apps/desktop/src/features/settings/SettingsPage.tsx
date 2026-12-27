import { useTranslation } from "react-i18next"
import { Button, Input, SwitchItem } from "@openuidev/react-ui"
import { Database, Monitor, Sparkles, LockKeyhole, SlidersHorizontal } from "lucide-react"
import { AIRuntimePicker } from "./AIRuntimePicker"
import type { LocalePref } from "../../lib/i18n"
import type { PreferencesState, Preferences } from "./preferences"
import type { Catalog } from "../../lib/workspace"

export function SettingsPage({
  settings,
  catalog,
  date,
  setDate,
  access,
  notify,
}: {
  settings: PreferencesState
  catalog: Catalog
  date: string
  setDate: (date: string) => void
  access: () => void
  notify: (message: string) => void
}) {
  const { t } = useTranslation()
  const { prefs, patch } = settings
  const enabled = catalog.available.filter((c) => c.enabled)
  const today = new Date().toISOString().slice(0, 10)
  return (
    <>
      <header className="dashboard-title work-title">
        <div>
          <h1>{t("settings.title")}</h1>
        </div>
      </header>
      <div className="work-scroll">
        <div className="settings-page">
          <h2>
            <Sparkles />
            {t("settings.aiSection")}
          </h2>
          <AIRuntimePicker settings={settings} notify={notify} />

          <h2>
            <SlidersHorizontal />
            {t("settings.assistantSection")}
          </h2>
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

          <h2>
            <Monitor />
            {t("settings.generalSection")}
          </h2>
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

          <h2>
            <Database />
            {t("settings.sourcesSection")}
          </h2>
          <div className="settings-group">
            <div>
              <div>
                {catalog.online
                  ? t("settings.enabledConnections", { count: enabled.length })
                  : t("settings.publicDataOff")}
                <p>
                  {catalog.online && enabled.length
                    ? enabled.map((c) => c.name).join(" / ")
                    : t("settings.sourcesDefaultDesc")}
                </p>
              </div>
              <Button size="small" variant="secondary" onClick={access}>
                {t("settings.manageConnections")}
              </Button>
            </div>
            {(date || catalog.tools.some((tool) => tool.name === "reports")) && (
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
            )}
          </div>
          <div className="privacy-note">
            <LockKeyhole size={15} />
            <span>{t("settings.privacyNote")}</span>
          </div>
        </div>
      </div>
    </>
  )
}
