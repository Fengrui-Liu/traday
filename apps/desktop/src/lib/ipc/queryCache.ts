import type { InterpreterRequest } from "@openuidev/server"
import type { Script } from "../../openui/scripts"

const DEFAULT_TTL_MS = 120_000
const MAX_ENTRIES = 128

function canonicalize(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonicalize)
  if (value && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) =>
      a < b ? -1 : a > b ? 1 : 0,
    )
    return Object.fromEntries(entries.map(([k, v]) => [k, canonicalize(v)]))
  }
  return value
}

export function buildQueryCacheKey(
  request: Pick<InterpreterRequest, "name" | "arguments">,
  date: string,
  epoch: number,
  script?: Script,
) {
  return JSON.stringify([
    epoch,
    date,
    request.name,
    canonicalize(request.arguments ?? {}),
    script ? [script.name, script.code, [...script.tools].sort()] : null,
  ])
}

type CacheEntry<T> = {
  value: T
  expiresAt: number
}

type InFlightEntry<T> = {
  promise: Promise<T>
  waiters: number
  abort: AbortController
}

export function createQueryCache<T>(options?: { ttlMs?: number; maxEntries?: number; now?: () => number }) {
  const ttlMs = options?.ttlMs ?? DEFAULT_TTL_MS
  const maxEntries = options?.maxEntries ?? MAX_ENTRIES
  const now = options?.now ?? (() => Date.now())

  let activeEpoch: number | null = null
  const results = new Map<string, CacheEntry<T>>()
  const inFlight = new Map<string, InFlightEntry<T>>()

  function clear() {
    results.clear()
    for (const entry of inFlight.values()) entry.abort.abort()
    inFlight.clear()
  }

  function syncEpoch(epoch: number) {
    if (activeEpoch !== null && activeEpoch !== epoch) clear()
    activeEpoch = epoch
  }

  function evictExpired(current: number) {
    for (const [k, entry] of results) {
      if (entry.expiresAt <= current) results.delete(k)
    }
    while (results.size > maxEntries) {
      const oldest = results.keys().next().value
      if (oldest === undefined) break
      results.delete(oldest)
    }
  }

  function run(
    request: Pick<InterpreterRequest, "name" | "arguments">,
    date: string,
    epoch: number,
    fetcher: (signal: AbortSignal) => Promise<T>,
    script?: Script,
    signal?: AbortSignal,
  ): Promise<T> {
    signal?.throwIfAborted()
    syncEpoch(epoch)

    const current = now()
    evictExpired(current)
    const key = buildQueryCacheKey(request, date, epoch, script)

    const hit = results.get(key)
    if (hit && hit.expiresAt > current) {
      // Refresh LRU position
      results.delete(key)
      results.set(key, hit)
      return Promise.resolve(hit.value)
    }

    let flight = inFlight.get(key)
    if (!flight) {
      const abort = new AbortController()
      const promise = fetcher(abort.signal).then(
        (value) => {
          if (inFlight.get(key)?.promise === promise) inFlight.delete(key)
          if (activeEpoch === epoch && !abort.signal.aborted) {
            const ts = now()
            results.delete(key)
            results.set(key, { value, expiresAt: ts + ttlMs })
            evictExpired(ts)
          }
          return value
        },
        (error) => {
          if (inFlight.get(key)?.promise === promise) inFlight.delete(key)
          throw error
        },
      )
      flight = { promise, waiters: 0, abort }
      inFlight.set(key, flight)
    }

    const active = flight
    active.waiters += 1

    if (!signal) {
      return active.promise.finally(() => {
        active.waiters = Math.max(0, active.waiters - 1)
      })
    }

    return new Promise<T>((resolve, reject) => {
      let settled = false
      const release = () => {
        if (settled) return false
        settled = true
        signal.removeEventListener("abort", onAbort)
        active.waiters = Math.max(0, active.waiters - 1)
        return true
      }
      const onAbort = () => {
        if (!release()) return
        if (active.waiters === 0) {
          if (inFlight.get(key) === active) inFlight.delete(key)
          active.abort.abort(signal.reason)
        }
        reject(signal.reason ?? new DOMException("Aborted", "AbortError"))
      }
      if (signal.aborted) {
        onAbort()
        return
      }
      signal.addEventListener("abort", onAbort, { once: true })
      active.promise.then(
        (value) => {
          if (release()) resolve(value)
        },
        (error) => {
          if (release()) reject(error)
        },
      )
    })
  }

  return { run, clear }
}
