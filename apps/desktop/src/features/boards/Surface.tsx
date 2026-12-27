// Adapted from OpenDashboards components/apps/live-dashboard.tsx (MIT).
import {
  useId,
  createContext,
  useContext,
  useMemo,
  useState,
  useRef,
  useEffect,
  useLayoutEffect,
  useCallback,
  type ReactNode,
} from "react"
import { useTranslation } from "react-i18next"
import { useDataSources, useRendererQuery } from "@openuidev/react-lang"
import { Button } from "@openuidev/react-ui"
import { LiveArtifactRenderer as Live } from "@openuidev/react-ui/cloud"
import { ThemeProvider as IntelligentTheme } from "@openuidev/intelligent-ui-library"
import { ThemeProvider as DashboardTheme } from "@openuidev/dashboard-library"
import { describeSource } from "../../openui/opendashboards"
import { checked, filtersFor, applyFilters, type Filters } from "./board"
import type { Catalog, Program } from "../../lib/workspace"
import { contentKey } from "./layout"
import { DashboardGrid } from "./DashboardGrid"
import { libraries, TileSlot, GridSlot } from "../../openui/guide"
import type { RowSet } from "../../lib/ipc"
import { getResolvedLocale } from "../../lib/i18n"
import { dashboardInterpreter } from "../../openui/dataTools"
import { scriptCatalog } from "../../openui/scripts"

export const DataContext = createContext<{
  catalog: Catalog
  date: string
  filters: React.RefObject<Filters>
  mode: "light" | "dark"
}>(null!)
type SurfaceProps = {
  program: Program
  initialState?: Filters
  onProgram?: (program: Program, filters: Filters) => void
  onSave?: (program: Program) => void
}
export function Surface({ program, ...props }: SurfaceProps) {
  const { t } = useTranslation()
  const context = useContext(DataContext)
  const { date } = context
  const catalog = useMemo(
    () => scriptCatalog(context.catalog, program.scripts),
    [context.catalog, program.scripts],
  )
  const slot = useContext(TileSlot)
  const validation = useMemo(() => {
    try {
      return {
        names: checked(program, slot ? undefined : catalog.tools.map((t) => t.name)),
      }
    } catch (e) {
      return {
        error: !catalog.online && String(e).includes("未授权") ? t("surface.publicDataOff") : String(e),
      }
    }
  }, [program, catalog, slot, t])
  if (!validation.names)
    return (
      <div className="notice" role="alert">
        {validation.error}
      </div>
    )
  return (
    <DataContext.Provider value={{ ...context, catalog }}>
      <Content
        key={contentKey(program) + date + catalog.epoch}
        program={program}
        names={validation.names}
        {...props}
      />
    </DataContext.Provider>
  )
}

// Keep unapproved, pending or failed queries from showing fallback values.
// Successful cards render exactly the content supplied by OpenUI.
export function QueryBoundary({
  id,
  title,
  children,
  unavailableActions,
}: {
  id?: string
  title?: string
  children: ReactNode
  unavailableActions?: ReactNode
}) {
  const { t } = useTranslation()
  const { errors: allErrors } = useRendererQuery()
  const { catalog } = useContext(DataContext)
  const sources = useDataSources()
  const required = id && id !== "root" ? sources?.components[id]?.queries : undefined
  const queries = Object.entries(sources?.queries ?? {}).filter(
    ([key]) => !required || required.includes(key),
  )
  const failed = allErrors.some(
    (e) =>
      !required ||
      (e.statementId ? required.includes(e.statementId) : queries.some(([, q]) => q.toolName === e.toolName)),
  )
  const denied = queries.some(([, q]) => q.toolName && !catalog.tools.some((t) => t.name === q.toolName))
  const pending = queries.some(([, q]) => q.loading || !(q.data as RowSet | undefined)?.provider)
  if (!denied && !failed && !pending) {
    const times = queries
      .map(([, q]) => (q.data as RowSet | undefined)?.secCache?.observedAt)
      .filter((time): time is string => typeof time === "string")
    if (!times.length) return children
    return (
      <>
        {children}
        <small className="sec-cache-status" role="status">
          {t("sec.cached", { time: new Date(times.sort()[0]).toLocaleString(getResolvedLocale()) })}
        </small>
      </>
    )
  }

  return (
    <>
      {/* Avoid moving keyboard focus to a transient toolbar during loading. */}
      {(denied || failed) && unavailableActions}
      {title && <strong className="unavailable-title">{title}</strong>}
      {denied && (
        <div className="notice" role="alert">
          {catalog.online ? t("surface.sourceDisabled") : t("surface.publicDataOff")}
        </div>
      )}
    </>
  )
}

function MixedTheme({ mode, children }: { mode: "light" | "dark"; children: ReactNode }) {
  return (
    <IntelligentTheme mode={mode}>
      <DashboardTheme mode={mode}>{children}</DashboardTheme>
    </IntelligentTheme>
  )
}

function Content({ program, names, initialState, onSave, onProgram }: SurfaceProps & { names: string[] }) {
  const { t } = useTranslation()
  const { catalog, date, mode } = useContext(DataContext)
  const slot = useContext(TileSlot)
  const id = useId()
  const [live, setLive] = useState(program)
  const latestFilters = useRef<Filters>({})
  const [issue, setIssue] = useState("")
  const notify = useRef(onProgram)
  notify.current = onProgram
  const active = useMemo(() => new AbortController(), [])
  useEffect(() => () => active.abort(), [active])
  const interpreter = useMemo(() => {
    const execute = dashboardInterpreter(catalog, program.libraryId)
    return async ({ name, arguments: args }: { name: string; arguments: Record<string, unknown> }) => {
      if (!names.includes(name) || !catalog.tools.some((t) => t.name === name))
        throw Error(t("surface.sourceUnauthorized"))
      return execute(name, args, date, active.signal)
    }
  }, [active, catalog, date, names, program.libraryId, t])
  const update = useCallback(
    (state: Record<string, unknown>) => {
      try {
        const filters = filtersFor(program, state)
        if (JSON.stringify(latestFilters.current) === JSON.stringify(filters) && !issue) return
        const next = applyFilters(program, filters, names)
        latestFilters.current = filters
        setIssue("")
        setLive((old) => (old.openUI === next.openUI ? old : next))
        notify.current?.(next, filters)
      } catch (error) {
        setIssue(String(error))
      }
    },
    [program, names, issue],
  )
  useLayoutEffect(() => {
    if (!slot) return
    const filters = latestFilters.current
    const next = applyFilters(program, filters, names)
    setLive((old) => (old.openUI === next.openUI ? old : next))
    notify.current?.(next, filters)
  }, [slot, program, names])
  const Theme = program.libraryId === "dashboard" ? MixedTheme : IntelligentTheme
  const saveFilters = onSave && live.openUI !== program.openUI && !issue && (
    <Button size="small" variant="secondary" onClick={() => onSave(live)}>
      {t("surface.saveFilters")}
    </Button>
  )
  return (
    <div className={"surface " + program.libraryId}>
      <Theme mode={mode}>
        <TileSlot.Provider value={slot ?? QueryBoundary}>
          <GridSlot.Provider value={DashboardGrid}>
            <Live
              id={id}
              content={program.openUI}
              preview={false}
              library={libraries[program.libraryId]}
              interpreter={interpreter}
              pollInterval={false}
              enableProvenance
              publishObservability={false}
              initialState={initialState}
              onStateUpdate={update}
            >
              <Live.Chrome>
                {(!slot || saveFilters) && (
                  <div className="surface-heading">
                    {saveFilters}
                    {!slot && <Live.ProvenanceToggle label={t("surface.provenance")} />}
                  </div>
                )}
                {issue && <small role="alert">{issue}</small>}
                <Live.Content>
                  <Live.Pending />
                  <Live.Loading />
                  <Live.Error title={t("surface.loadFailed")} />
                  <Live.Provenance describeSource={(name, args) => describeSource(catalog, name, args)} />
                </Live.Content>
              </Live.Chrome>
            </Live>
          </GridSlot.Provider>
        </TileSlot.Provider>
      </Theme>
    </div>
  )
}
