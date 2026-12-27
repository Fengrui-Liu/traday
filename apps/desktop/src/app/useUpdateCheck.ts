import { useState, useEffect } from "react"
import { appUpdated } from "../lib/ipc"
export function useUpdateCheck() {
  const [updated, setUpdated] = useState(false)
  useEffect(() => {
    const check = () => {
      if (!document.hidden)
        void appUpdated()
          .then(setUpdated)
          .catch(() => {})
    }
    check()
    window.addEventListener("focus", check)
    const timer = window.setInterval(check, 30_000)
    return () => {
      window.removeEventListener("focus", check)
      window.clearInterval(timer)
    }
  }, [])
  return updated
}
