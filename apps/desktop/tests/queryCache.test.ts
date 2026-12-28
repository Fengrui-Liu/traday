import { describe, expect, test, vi } from "vitest"
import { createQueryCache } from "../src/lib/ipc/queryCache"
import { scriptCatalog, type Script } from "../src/openui/scripts"
import { dashboardInterpreter } from "../src/openui/dataTools"
import type { Catalog } from "../src/lib/workspace"

describe("frontend query cache and deduplication", () => {
  test("deduplicates concurrent identical queries regardless of argument key order and caches within TTL", async () => {
    let clock = 1_000
    const cache = createQueryCache<{ n: number }>({ ttlMs: 60_000, now: () => clock })
    let calls = 0
    let resolveFirst!: (v: { n: number }) => void
    const fetcher = vi.fn(
      () =>
        new Promise<{ n: number }>((resolve) => {
          calls += 1
          resolveFirst = resolve
        }),
    )

    const p1 = cache.run({ name: "price_history", arguments: { symbol: "NVDA", days: 60 } }, "", 1, fetcher)
    const p2 = cache.run({ name: "price_history", arguments: { days: 60, symbol: "NVDA" } }, "", 1, fetcher)
    expect(calls).toBe(1)
    resolveFirst({ n: 42 })
    expect(await Promise.all([p1, p2])).toEqual([{ n: 42 }, { n: 42 }])

    // Second call within TTL hits cache without calling fetcher.
    clock += 30_000
    const hit = await cache.run(
      { name: "price_history", arguments: { symbol: "NVDA", days: 60 } },
      "",
      1,
      fetcher,
    )
    expect(hit).toEqual({ n: 42 })
    expect(calls).toBe(1)

    // After TTL expires, fetcher runs again.
    clock += 40_000
    const p3 = cache.run({ name: "price_history", arguments: { symbol: "NVDA", days: 60 } }, "", 1, fetcher)
    expect(calls).toBe(2)
    resolveFirst({ n: 99 })
    expect(await p3).toEqual({ n: 99 })
  })

  test("invalidates immediately on epoch change, respects PIT date, and never caches failures", async () => {
    const cache = createQueryCache<string>({ ttlMs: 60_000 })
    const fetcher = vi
      .fn<() => Promise<string>>()
      .mockRejectedValueOnce(new Error("transient"))
      .mockResolvedValueOnce("v1")
      .mockResolvedValueOnce("v1-pit")
      .mockResolvedValueOnce("v2")

    await expect(
      cache.run({ name: "reports", arguments: { symbols: ["MU"] } }, "", 1, fetcher),
    ).rejects.toThrow("transient")
    expect(await cache.run({ name: "reports", arguments: { symbols: ["MU"] } }, "", 1, fetcher)).toBe("v1")
    // Different PIT date uses a separate cache entry.
    expect(
      await cache.run({ name: "reports", arguments: { symbols: ["MU"] } }, "2026-06-30", 1, fetcher),
    ).toBe("v1-pit")
    // Epoch bump clears prior entries.
    expect(await cache.run({ name: "reports", arguments: { symbols: ["MU"] } }, "", 2, fetcher)).toBe("v2")
    expect(fetcher).toHaveBeenCalledTimes(4)
  })

  test("shared in-flight query survives one waiter aborting and cancels only when all waiters abort", async () => {
    const cache = createQueryCache<string>({ ttlMs: 60_000 })
    let sharedSignal!: AbortSignal
    let resolveFetch!: (v: string) => void
    const fetcher = (signal: AbortSignal) => {
      sharedSignal = signal
      return new Promise<string>((resolve) => {
        resolveFetch = resolve
      })
    }

    const c1 = new AbortController()
    const c2 = new AbortController()
    const p1 = cache.run({ name: "calc_a", arguments: {} }, "", 1, fetcher, undefined, c1.signal)
    const p2 = cache.run({ name: "calc_a", arguments: {} }, "", 1, fetcher, undefined, c2.signal)

    c1.abort()
    await expect(p1).rejects.toThrow()
    expect(sharedSignal.aborted).toBe(false)

    resolveFetch("ok")
    expect(await p2).toBe("ok")

    // Sole waiter aborting cancels underlying signal.
    const c3 = new AbortController()
    const p3 = cache.run({ name: "calc_b", arguments: {} }, "", 1, fetcher, undefined, c3.signal)
    c3.abort()
    await expect(p3).rejects.toThrow()
    expect(sharedSignal.aborted).toBe(true)
  })

  test("scriptCatalog memoizes by base catalog and scripts so dashboardInterpreter reuses compiled prompts", () => {
    const base: Catalog = {
      online: true,
      epoch: 1,
      available: [],
      connections: [{ id: "yahoo", name: "Yahoo Finance", type: "yahoo_finance", external: true }],
      tools: [
        {
          name: "price_history",
          description: "bars",
          parameters: { type: "object" },
          connection: "yahoo",
          external: true,
          callers: ["agent", "dashboard"],
        },
      ],
    }
    const scriptsA: Script[] = [{ name: "calc_x", code: "return {rows:[]}", tools: ["price_history"] }]
    const scriptsB: Script[] = [{ name: "calc_x", code: "return {rows:[]}", tools: ["price_history"] }]
    const cat1 = scriptCatalog(base, scriptsA)
    const cat2 = scriptCatalog(base, scriptsB)
    expect(cat1).toBe(cat2)
    expect(dashboardInterpreter(cat1, "dashboard")).toBe(dashboardInterpreter(cat2, "dashboard"))
  })
})
