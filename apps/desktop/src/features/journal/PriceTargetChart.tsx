import { useTranslation } from "react-i18next"
import {
  formatPrice,
  formatShortMonthDay,
  formatSignedPct,
  formatTargetPrice,
  rulerPosition,
  upsidePct,
  type JournalEntry,
} from "./index"

function isFiniteNum(v: number | null | undefined): v is number {
  return typeof v === "number" && Number.isFinite(v)
}

export function PriceTargetChart({
  entry,
  history,
  livePrice,
  liveDate,
  onSelectEntry,
}: {
  entry: JournalEntry
  history: JournalEntry[]
  livePrice: number | null
  liveDate?: string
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
            ["bear", t("journal.tier.bear"), entry.targetBear, bearPct],
            ["base", t("journal.tier.baseAnchor"), entry.targetBase, basePct],
            ["bull", t("journal.tier.bull"), entry.targetBull, bullPct],
          ] as const
        ).map(([key, label, price, pct]) => (
          <div key={key} className={"jd-tier-cell" + (key === "base" ? " is-base" : "")}>
            <span className="jd-tier-k">{label}</span>
            <span className="jd-tier-val">
              <strong>{formatTargetPrice(price)}</strong>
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
  const values: number[] = []
  for (const item of points) {
    if (isFiniteNum(item.anchorPrice)) values.push(item.anchorPrice)
    if (isFiniteNum(item.targetBase)) values.push(item.targetBase)
  }
  if (isFiniteNum(entry.targetBear)) values.push(entry.targetBear)
  if (isFiniteNum(entry.targetBase)) values.push(entry.targetBase)
  if (isFiniteNum(entry.targetBull)) values.push(entry.targetBull)
  if (isFiniteNum(livePrice)) values.push(livePrice)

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

  const yBull = isFiniteNum(entry.targetBull) ? yOf(entry.targetBull) : null
  const yBase = isFiniteNum(entry.targetBase) ? yOf(entry.targetBase) : null
  const yBear = isFiniteNum(entry.targetBear) ? yOf(entry.targetBear) : null
  const yLive = isFiniteNum(livePrice) ? yOf(livePrice) : null

  // Build stepped Base target trajectory across sessions.
  const baseSteps: { x: number; y: number }[] = []
  points.forEach((item, idx) => {
    if (isFiniteNum(item.targetBase)) {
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
    </div>
  )
}
