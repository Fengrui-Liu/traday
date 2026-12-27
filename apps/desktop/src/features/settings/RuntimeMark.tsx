import { CodeXml, Globe, Laptop, Orbit, Terminal } from "lucide-react"
import type { RuntimeId } from "./runtime"

export function RuntimeMark({ id, size = 46 }: { id: RuntimeId; size?: number }) {
  const iconPx = Math.round(size * 0.54)
  return (
    <span className={`ai-mark ai-mark--${id}`} style={{ width: size, height: size }} aria-hidden="true">
      {id === "codex" && <Terminal size={iconPx} strokeWidth={1.75} />}
      {id === "claude" && <CodeXml size={iconPx} strokeWidth={1.75} />}
      {id === "antigravity" && <Orbit size={iconPx} strokeWidth={1.75} />}
      {id === "compatible" && <Globe size={Math.round(size * 0.48)} strokeWidth={1.75} />}
      {id === "local" && <Laptop size={Math.round(size * 0.48)} strokeWidth={1.75} />}
    </span>
  )
}
