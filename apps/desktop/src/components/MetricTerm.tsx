import type { ReactNode } from "react"
import { useTranslation } from "react-i18next"

export type MetricTermId = "pe" | "forwardPe" | "ewma" | "rsi" | "adv" | "turnover" | "comparability"

export function MetricTerm({
  term,
  children,
  className = "",
}: {
  term: MetricTermId
  children?: ReactNode
  className?: string
}) {
  const { t } = useTranslation()
  const label = children ?? t(`term.${term}.label`)
  const desc = t(`term.${term}.desc`)
  return (
    <span
      className={"metric-term" + (className ? ` ${className}` : "")}
      tabIndex={0}
      aria-label={`${String(label)}: ${desc}`}
    >
      <span className="metric-term-text">{label}</span>
      <span className="metric-term-tip" role="tooltip">
        {desc}
      </span>
    </span>
  )
}
