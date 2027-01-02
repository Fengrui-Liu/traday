import { useTranslation } from "react-i18next"
import {
  formatPrice,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  rulerPosition,
  upsidePct,
  type JournalEntry,
  type TargetDeltas,
} from "./index"

function isFiniteNum(v: number | null | undefined): v is number {
  return typeof v === "number" && Number.isFinite(v)
}

export type VisibleTargetSelection = {
  bear: number | null
  base: number | null
  bull: number | null
  clipped: Array<{ key: "bear" | "base" | "bull"; value: number }>
  lowerBound: number
  upperBound: number
}

/**
 * 1.75x viewport clamp protection: prevents extreme Bear/Bull price targets from
 * compressing the historical price curve into a flat line while keeping all exact
 * targets visible in the tier strip below and annotating any clipped guide lines.
 */
export function selectVisibleTargets(
  anchorPrices: number[],
  targets: { bear?: number | null; base?: number | null; bull?: number | null },
): VisibleTargetSelection {
  const prices = anchorPrices.filter(isFiniteNum)
  const bearVal = isFiniteNum(targets.bear) ? targets.bear : null
  const baseVal = isFiniteNum(targets.base) ? targets.base : null
  const bullVal = isFiniteNum(targets.bull) ? targets.bull : null

  if (prices.length === 0) {
    return {
      bear: bearVal,
      base: baseVal,
      bull: bullVal,
      clipped: [],
      lowerBound: -Infinity,
      upperBound: Infinity,
    }
  }

  const pMin = Math.min(...prices)
  const pMax = Math.max(...prices)
  const pMid = (pMin + pMax) / 2
  const trendSpan = Math.max(pMax - pMin, pMid * 0.12, 1)
  const margin = trendSpan * 1.75
  const lowerBound = pMin - margin
  const upperBound = pMax + margin

  const clipped: Array<{ key: "bear" | "base" | "bull"; value: number }> = []
  const keepOrClip = (key: "bear" | "base" | "bull", val: number | null): number | null => {
    if (val === null) return null
    if (val >= lowerBound && val <= upperBound) return val
    clipped.push({ key, value: val })
    return null
  }

  return {
    bear: keepOrClip("bear", bearVal),
    base: keepOrClip("base", baseVal),
    bull: keepOrClip("bull", bullVal),
    clipped,
    lowerBound,
    upperBound,
  }
}

function isoDateMs(iso: string): number | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(iso)) return null
  const ms = Date.parse(`${iso}T00:00:00Z`)
  return Number.isFinite(ms) ? ms : null
}

/**
 * Maps a disclosure/event date onto the exact piecewise-linear X coordinate scale
 * defined by the plotted session points so catalyst markers stay aligned with
 * unevenly spaced journal sessions.
 */
export function interpolateSessionX(
  dateIso: string,
  sessionDates: readonly string[],
  xStart: number,
  xEnd: number,
): number | null {
  if (sessionDates.length < 2) return null
  const targetMs = isoDateMs(dateIso)
  if (targetMs === null) return null

  const anchors: Array<{ ms: number; x: number }> = []
  sessionDates.forEach((rawDate, idx) => {
    const ms = isoDateMs(rawDate)
    if (ms === null) return
    const x = xStart + (idx / (sessionDates.length - 1)) * (xEnd - xStart)
    anchors.push({ ms, x })
  })
  if (anchors.length < 2) return null
  if (targetMs < anchors[0].ms || targetMs > anchors[anchors.length - 1].ms) return null

  for (let i = 0; i < anchors.length - 1; i++) {
    const left = anchors[i]
    const right = anchors[i + 1]
    if (targetMs === left.ms) return left.x
    if (targetMs === right.ms) return right.x
    if (targetMs > left.ms && targetMs < right.ms) {
      const span = right.ms - left.ms
      if (span <= 0) return left.x
      return left.x + ((targetMs - left.ms) / span) * (right.x - left.x)
    }
  }
  return null
}

export function PriceTargetChart({
  entry,
  history,
  livePrice,
  liveDate,
  deltas,
  onSelectEntry,
}: {
  entry: JournalEntry
  history: JournalEntry[]
  livePrice: number | null
  liveDate?: string
  deltas?: TargetDeltas
  onSelectEntry: (target: JournalEntry) => void
}) {
  const { t } = useTranslation()
  const bearPct = upsidePct(entry.targetBear, livePrice)
  const basePct = upsidePct(entry.targetBase, livePrice)
  const bullPct = upsidePct(entry.targetBull, livePrice)
  const pinPos = rulerPosition(livePrice, entry.targetBear, entry.targetBase, entry.targetBull)
  const pctTone = (pct: number | null) => (pct === null ? "is-flat" : pct >= 0 ? "is-up" : "is-down")

  // Keep up to the 8 most recent chronological sessions that carry price or target numbers.
  const chronological = history
    .filter((item) => isFiniteNum(item.anchorPrice) || isFiniteNum(item.targetBase))
    .slice(-8)

  const canPlotTrajectory = chronological.length >= 2

  const targetHorizonKeys = new Set(
    chronological
      .filter((item) => isFiniteNum(item.targetBase))
      .map((item) =>
        item.targetHorizonDays
          ? `${item.targetHorizonDays}:${item.targetHorizonUnit}`
          : item.targetDate
            ? `fixed:${item.targetDate}`
            : "none",
      ),
  )
  const mixedHorizons = targetHorizonKeys.size > 1

  return (
    <div className="jd-chart-stack">
      {mixedHorizons && (
        <div className="jd-comp-notice" role="status">
          {t("journal.detail.mixedHorizonNotice")}
        </div>
      )}
      {canPlotTrajectory ? (
        <TrajectorySvg
          entry={entry}
          points={chronological}
          livePrice={livePrice}
          liveDate={liveDate}
          onSelectEntry={onSelectEntry}
        />
      ) : (
        <div className="jd-ruler-wrap">
          <div className="jd-ruler-track">
            <div className="jd-ruler-band" />
            <span className="jd-tick" style={{ left: "14%" }} />
            <span className="jd-tick is-base" style={{ left: "50%" }} />
            <span className="jd-tick" style={{ left: "86%" }} />
            {pinPos !== null && livePrice !== null && (
              <div className="jd-ruler-pin" style={{ left: `${pinPos}%` }}>
                <span className="jd-pin-tag">
                  {liveDate
                    ? t("journal.detail.liveClosePin", {
                        price: formatPrice(livePrice),
                        date: formatShortMonthDay(liveDate),
                      })
                    : t("journal.detail.livePricePin", { price: formatPrice(livePrice) })}
                </span>
                <span className="jd-pin-dot" />
              </div>
            )}
          </div>
        </div>
      )}

      {/* Borderless 3-column Bear / Base / Bull strip */}
      <div className="jd-tier-strip" aria-label={t("journal.tier.aria")}>
        {(
          [
            ["bear", t("journal.tier.bear"), entry.targetBear, bearPct, deltas?.bearDeltaPct ?? null],
            ["base", t("journal.tier.baseAnchor"), entry.targetBase, basePct, deltas?.baseDeltaPct ?? null],
            ["bull", t("journal.tier.bull"), entry.targetBull, bullPct, deltas?.bullDeltaPct ?? null],
          ] as const
        ).map(([key, label, price, pct, delta]) => (
          <div key={key} className={"jd-tier-cell" + (key === "base" ? " is-base" : "")}>
            <span className="jd-tier-k">{label}</span>
            <span className="jd-tier-val">
              <strong>{formatTargetPrice(price)}</strong>
              {delta !== null && delta !== 0 && (
                <em
                  className={"jm-delta " + (delta > 0 ? "is-up" : "is-down")}
                  title={t("journal.comparison.deltaTooltip", {
                    pct: formatSignedPct(delta, 1),
                  })}
                >
                  {delta > 0 ? "↑" : "↓"}
                  {Math.abs(delta).toFixed(1)}%
                </em>
              )}
              <em className={pctTone(pct)}>{formatSignedPct(pct, 1)}</em>
            </span>
          </div>
        ))}
      </div>
    </div>
  )
}

function TrajectorySvg({
  entry,
  points,
  livePrice,
  liveDate,
  onSelectEntry,
}: {
  entry: JournalEntry
  points: JournalEntry[]
  livePrice: number | null
  liveDate?: string
  onSelectEntry: (target: JournalEntry) => void
}) {
  const { t } = useTranslation()
  const priceSeries: number[] = []
  for (const item of points) {
    if (isFiniteNum(item.anchorPrice)) priceSeries.push(item.anchorPrice)
  }
  if (isFiniteNum(livePrice)) priceSeries.push(livePrice)

  const selected = selectVisibleTargets(priceSeries, {
    bear: entry.targetBear,
    base: entry.targetBase,
    bull: entry.targetBull,
  })

  const values: number[] = [...priceSeries]
  for (const item of points) {
    if (
      isFiniteNum(item.targetBase) &&
      item.targetBase >= selected.lowerBound &&
      item.targetBase <= selected.upperBound
    ) {
      values.push(item.targetBase)
    }
  }
  if (selected.bear !== null) values.push(selected.bear)
  if (selected.base !== null) values.push(selected.base)
  if (selected.bull !== null) values.push(selected.bull)
  if (values.length === 0) {
    if (isFiniteNum(entry.targetBear)) values.push(entry.targetBear)
    if (isFiniteNum(entry.targetBase)) values.push(entry.targetBase)
    if (isFiniteNum(entry.targetBull)) values.push(entry.targetBull)
  }

  const rawMin = Math.min(...values)
  const rawMax = Math.max(...values)
  const pad = Math.max((rawMax - rawMin) * 0.14, rawMax * 0.02, 1)
  const minVal = rawMin - pad
  const maxVal = rawMax + pad
  const span = maxVal - minVal || 1

  const W = 920
  const H = 124
  const xStart = 54
  const xEnd = 714
  const xRightEdge = 824
  const yTop = 12
  const yBottom = 90
  const yOf = (v: number) => yTop + (1 - (v - minVal) / span) * (yBottom - yTop)
  const xOf = (idx: number) =>
    points.length === 1 ? xEnd : xStart + (idx / (points.length - 1)) * (xEnd - xStart)

  const yBull = selected.bull !== null ? yOf(selected.bull) : null
  const yBase = selected.base !== null ? yOf(selected.base) : null
  const yBear = selected.bear !== null ? yOf(selected.bear) : null
  const yLive = isFiniteNum(livePrice) ? yOf(livePrice) : null

  // Build stepped Base target trajectory across sessions (only targets inside the viewport band).
  const baseSteps: { x: number; y: number }[] = []
  points.forEach((item, idx) => {
    if (
      isFiniteNum(item.targetBase) &&
      item.targetBase >= selected.lowerBound &&
      item.targetBase <= selected.upperBound
    ) {
      baseSteps.push({ x: xOf(idx), y: yOf(item.targetBase) })
    }
  })
  let basePath = ""
  if (baseSteps.length >= 1) {
    const segs = [`M ${baseSteps[0].x.toFixed(1)} ${baseSteps[0].y.toFixed(1)}`]
    for (let i = 1; i < baseSteps.length; i++) {
      segs.push(`H ${baseSteps[i].x.toFixed(1)}`)
      segs.push(`V ${baseSteps[i].y.toFixed(1)}`)
    }
    segs.push(`H ${xRightEdge.toFixed(1)}`)
    basePath = segs.join(" ")
  }

  // Map catalyst disclosure markers (publishedDate || date) onto the plotted session coordinates.
  const sessionDates = points.map((item) => item.sessionDate)
  const catalystMarkers: Array<{
    key: string
    x: number
    title: string
    publishedDate: string
    eventDate: string
  }> = []
  if (points.length >= 2) {
    const seen = new Set<string>()
    for (const c of entry.catalysts) {
      const plotDate = c.publishedDate || c.date
      const x = interpolateSessionX(plotDate, sessionDates, xStart, xEnd)
      if (x === null) continue
      const dedup = `${plotDate}|${c.title}`
      if (seen.has(dedup)) continue
      seen.add(dedup)
      catalystMarkers.push({
        key: dedup,
        x,
        title: c.title,
        publishedDate: c.publishedDate,
        eventDate: c.date,
      })
    }
  }

  // Build chronological anchor price line.
  const priceCoords = points
    .map((item, idx) =>
      isFiniteNum(item.anchorPrice) ? { item, idx, x: xOf(idx), y: yOf(item.anchorPrice) } : null,
    )
    .filter((p): p is { item: JournalEntry; idx: number; x: number; y: number } => p !== null)

  const pricePath =
    priceCoords.length >= 2
      ? `M ${priceCoords.map((p) => `${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(" L ")}`
      : ""

  const bandTop = yBull ?? yBase
  const bandBottom = yBear ?? yBase
  const hasBand = bandTop !== null && bandBottom !== null && bandBottom > bandTop + 4

  return (
    <div className="jd-traj-wrap">
      <svg
        className="jd-traj-svg"
        viewBox={`0 0 ${W} ${H}`}
        role="img"
        aria-label={t("journal.detail.trajectoryAria", { symbol: entry.symbol })}
      >
        {hasBand && (
          <rect
            x={Math.max(xStart, xEnd - 86)}
            y={bandTop}
            width={xRightEdge - Math.max(xStart, xEnd - 86)}
            height={bandBottom - bandTop}
            rx={4}
            className="jd-traj-band"
          />
        )}

        {yBull !== null && (
          <>
            <line x1={28} y1={yBull} x2={xRightEdge} y2={yBull} className="jd-traj-rule" />
            <text x={xRightEdge + 8} y={yBull + 3.5} className="jd-traj-axis">
              {t("journal.tier.bull")} {formatTargetPrice(entry.targetBull)}
            </text>
          </>
        )}
        {yBase !== null && (
          <>
            <line x1={28} y1={yBase} x2={xRightEdge} y2={yBase} className="jd-traj-rule is-base" />
            <text x={xRightEdge + 8} y={yBase + 3.5} className="jd-traj-axis is-base">
              {t("journal.tier.base")} {formatTargetPrice(entry.targetBase)}
            </text>
          </>
        )}
        {yBear !== null && (
          <>
            <line x1={28} y1={yBear} x2={xRightEdge} y2={yBear} className="jd-traj-rule" />
            <text x={xRightEdge + 8} y={yBear + 3.5} className="jd-traj-axis">
              {t("journal.tier.bear")} {formatTargetPrice(entry.targetBear)}
            </text>
          </>
        )}

        {basePath && <path d={basePath} className="jd-traj-base-line" />}
        {pricePath && <path d={pricePath} className="jd-traj-price-line" />}

        {priceCoords.length > 0 && yLive !== null && (
          <line
            x1={priceCoords[priceCoords.length - 1].x}
            y1={priceCoords[priceCoords.length - 1].y}
            x2={xRightEdge - 8}
            y2={yLive}
            className="jd-traj-live-link"
          />
        )}

        {priceCoords.map(({ item, x, y }) => {
          const isActive = item.id === entry.id
          return (
            <g
              key={item.id}
              className={"jd-traj-node" + (isActive ? " is-active" : "")}
              role="button"
              tabIndex={0}
              aria-label={`${item.sessionDate} ${formatPrice(item.anchorPrice)}`}
              onClick={() => onSelectEntry(item)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault()
                  onSelectEntry(item)
                }
              }}
            >
              <title>
                {item.sessionDate} · {formatPrice(item.anchorPrice)}
                {isFiniteNum(item.targetBase) ? ` / ${formatTargetPrice(item.targetBase)}` : ""}
              </title>
              {isActive && <circle cx={x} cy={y} r={8.5} className="jd-traj-halo" />}
              <circle cx={x} cy={y} r={isActive ? 4.2 : 3.6} className="jd-traj-dot" />
            </g>
          )
        })}

        {yLive !== null && livePrice !== null && (
          <g className="jd-traj-live-pill">
            {liveDate && (
              <title>
                {t("journal.detail.liveClose", { price: formatPrice(livePrice), date: liveDate })}
              </title>
            )}
            <rect
              x={xEnd + 16}
              y={Math.max(4, Math.min(yBottom - 16, yLive - 10))}
              width={90}
              height={20}
              rx={4}
              className="jd-traj-pill-bg"
            />
            <text
              x={xEnd + 61}
              y={Math.max(4, Math.min(yBottom - 16, yLive - 10)) + 13.5}
              textAnchor="middle"
              className="jd-traj-pill-txt"
            >
              {formatPrice(livePrice)}
            </text>
          </g>
        )}

        {catalystMarkers.map((m) => (
          <g key={m.key} className="jd-traj-event">
            <title>
              {m.title}
              {m.publishedDate ? ` · ${t("journal.detail.publishDate")} ${m.publishedDate}` : ""}
              {m.eventDate && m.eventDate !== m.publishedDate
                ? ` · ${t("journal.detail.eventDate")} ${m.eventDate}`
                : ""}
            </title>
            <line x1={m.x} y1={yBottom - 10} x2={m.x} y2={yBottom + 4} className="jd-traj-event-stem" />
            <circle cx={m.x} cy={yBottom + 4} r={3} className="jd-traj-event-dot" />
          </g>
        ))}

        {points.map((item, idx) => {
          const isActive = item.id === entry.id
          const x = xOf(idx)
          const label = `${formatShortMonthDay(item.sessionDate)}${
            isActive
              ? ` (${t("journal.detail.currentBadge")})`
              : isFiniteNum(item.anchorPrice)
                ? ` · ${formatPrice(item.anchorPrice)}`
                : ""
          }`
          return (
            <text
              key={`${item.id}-tick`}
              x={x}
              y={114}
              textAnchor="middle"
              className={"jd-traj-tick" + (isActive ? " is-active" : "")}
            >
              {label}
            </text>
          )
        })}
      </svg>
      {selected.clipped.length > 0 && (
        <div className="jd-clipped-note secondary">
          {t("journal.detail.clippedTargetsNote", {
            targets: selected.clipped
              .map((c) => `${t(`journal.tier.${c.key}`)} ${formatTargetPrice(c.value)}`)
              .join(" · "),
          })}
        </div>
      )}
    </div>
  )
}
