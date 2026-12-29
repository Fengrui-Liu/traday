import type { InputHTMLAttributes, ReactNode, SelectHTMLAttributes } from "react"
import { Check, ChevronDown, Search } from "lucide-react"

export function Select({
  size = "sm",
  fullWidth = false,
  className,
  children,
  ...props
}: Omit<SelectHTMLAttributes<HTMLSelectElement>, "size"> & {
  size?: "sm" | "md"
  fullWidth?: boolean
}) {
  const wrapClass = [
    "wp-select-wrap",
    size === "md" ? "is-md" : "",
    fullWidth ? "is-full" : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ")
  return (
    <span className={wrapClass}>
      <select className="wp-select" {...props}>
        {children}
      </select>
      <ChevronDown size={size === "md" ? 13 : 11} className="wp-select-caret" aria-hidden="true" />
    </span>
  )
}

export function Checkbox({
  children,
  className,
  title,
  ...props
}: Omit<InputHTMLAttributes<HTMLInputElement>, "type"> & {
  children?: ReactNode
}) {
  return (
    <label className={["wp-check", className ?? ""].filter(Boolean).join(" ")} title={title}>
      <input type="checkbox" {...props} />
      <span className="wp-checkbox" aria-hidden="true">
        <Check size={10} strokeWidth={3} />
      </span>
      {children}
    </label>
  )
}

export function PageHeader({
  title,
  subtitle,
  leading,
  actions,
  className,
  titleGroupClassName,
}: {
  title: ReactNode
  subtitle?: ReactNode
  leading?: ReactNode
  actions?: ReactNode
  className?: string
  titleGroupClassName?: string
}) {
  return (
    <header className={["wp-header", className ?? ""].filter(Boolean).join(" ")}>
      <div className={["wp-title-group", titleGroupClassName ?? ""].filter(Boolean).join(" ")}>
        {leading}
        <h1>{title}</h1>
        {subtitle && <span className="wp-subtitle">{subtitle}</span>}
      </div>
      {actions && <div className="wp-actions">{actions}</div>}
    </header>
  )
}

export function SearchInput({ className, ...props }: Omit<InputHTMLAttributes<HTMLInputElement>, "type">) {
  return (
    <label className={["wp-search", className ?? ""].filter(Boolean).join(" ")}>
      <Search size={12.5} aria-hidden="true" />
      <input type="search" {...props} />
    </label>
  )
}

export type SegmentedOption<T extends string> = {
  value: T
  label: ReactNode
  title?: string
  activeTone?: "accent" | "surface"
}

export function SegmentedSwitch<T extends string>({
  value,
  options,
  onChange,
  size = "md",
  className,
  ariaLabel,
}: {
  value: T
  options: readonly SegmentedOption<T>[]
  onChange: (value: T) => void
  size?: "sm" | "md"
  className?: string
  ariaLabel?: string
}) {
  const cls = ["wp-seg", size === "sm" ? "is-mini" : "", className ?? ""].filter(Boolean).join(" ")
  return (
    <div className={cls} role="group" aria-label={ariaLabel}>
      {options.map((opt) => {
        const active = opt.value === value
        const activeClass = active ? (opt.activeTone === "accent" ? " is-active" : " is-surface") : ""
        return (
          <button
            key={opt.value}
            type="button"
            className={"wp-seg-btn" + activeClass}
            title={opt.title}
            onClick={() => onChange(opt.value)}
          >
            {opt.label}
          </button>
        )
      })}
    </div>
  )
}

export function EmptyState({
  icon,
  title,
  description,
  actions,
  className,
  children,
}: {
  icon?: ReactNode
  title?: ReactNode
  description?: ReactNode
  actions?: ReactNode
  className?: string
  children?: ReactNode
}) {
  return (
    <div className={["jm-empty-card", className ?? ""].filter(Boolean).join(" ")}>
      {icon && <div className="jm-empty-icon">{icon}</div>}
      {title && <h2>{title}</h2>}
      {description && <p>{description}</p>}
      {children}
      {actions && <div className="jm-empty-actions">{actions}</div>}
    </div>
  )
}

export function LoadingPanel({
  label,
  grid = false,
  className,
}: {
  label: string
  grid?: boolean
  className?: string
}) {
  return (
    <div
      className={["wp-loading", className ?? ""].filter(Boolean).join(" ")}
      role="status"
      aria-live="polite"
    >
      <div className="wp-loading-bar" aria-hidden="true" />
      <span className="wp-loading-label">{label}</span>
      <div className="wp-skeleton-stack" aria-hidden="true">
        <div className="wp-skeleton-row">
          <div className="wp-skeleton is-short" />
          <div className="wp-skeleton is-wide" />
        </div>
        <div className="wp-skeleton is-med" />
        <div className="wp-skeleton is-wide" />
      </div>
      {grid && (
        <div className="wp-skeleton-grid" aria-hidden="true">
          <div className="wp-skeleton-tile" />
          <div className="wp-skeleton-tile" />
          <div className="wp-skeleton-tile" />
        </div>
      )}
    </div>
  )
}
