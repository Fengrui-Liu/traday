import type { InputHTMLAttributes, ReactNode, SelectHTMLAttributes } from "react"
import { Check, ChevronDown } from "lucide-react"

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
