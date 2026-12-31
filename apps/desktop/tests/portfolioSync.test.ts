import { describe, expect, it } from "vitest"
import {
  buildBrokerSyncPrompt,
  formatPortfolioMoney,
  formatPortfolioQty,
  parsePortfolioReceipt,
} from "../src/features/assistant/portfolioSync"

describe("portfolioSync helpers", () => {
  it("builds a read-only sync prompt naming broker, server, and sync_portfolio", () => {
    const prompt = buildBrokerSyncPrompt({
      brokerId: "ibkr",
      brokerName: "Interactive Brokers",
      serverName: "interactive_brokers_ibkr",
      connectionType: "connector",
    })
    expect(prompt).toContain("Interactive Brokers")
    expect(prompt).toContain("interactive_brokers_ibkr")
    expect(prompt).toContain("sync_portfolio")
  })

  it("parses valid portfolio receipts and rejects malformed payloads", () => {
    const payload = {
      saved: true,
      batchId: "batch-1",
      accountKey: "ibkr:U***1234",
      broker: "ibkr",
      accountId: "U***1234",
      accountName: "IBKR Margin",
      accountType: "margin",
      baseCurrency: "USD",
      asOf: "2026-03-15",
      observedAt: "2026-03-15T12:00:00Z",
      isInitialSync: true,
      summary: { positionsCount: 2, netLiquidation: 120000, totalCash: -5492.95 },
      diff: {
        addedCount: 2,
        removedCount: 0,
        changedCount: 0,
        unchangedCount: 0,
        added: [],
        removed: [],
        changed: [],
      },
      cashBalances: [{ currency: "USD", amount: -5492.95, baseEquivalent: -5492.95 }],
      topHoldings: [],
    }
    expect(parsePortfolioReceipt(JSON.stringify(payload))?.batchId).toBe("batch-1")
    expect(parsePortfolioReceipt(payload)?.broker).toBe("ibkr")
    expect(parsePortfolioReceipt(payload)?.summary.totalCash).toBe(-5492.95)
    expect(parsePortfolioReceipt("not-json")).toBeNull()
    expect(parsePortfolioReceipt(null)).toBeNull()
    expect(parsePortfolioReceipt({ saved: true })).toBeNull()
  })

  it("formats currency, margin debits, non-finite values, and quantities cleanly", () => {
    expect(formatPortfolioMoney(152400, "USD")).toBe("$152.4K")
    expect(formatPortfolioMoney(2450, "USD", true)).toBe("+$2,450")
    expect(formatPortfolioMoney(-5492.95, "USD")).toBe("-$5,492.95")
    expect(formatPortfolioMoney(-1500, "USD", true)).toBe("-$1,500")
    expect(formatPortfolioMoney(1_250_000, "HKD")).toBe("HKD 1.25M")
    expect(formatPortfolioMoney(4500, "EUR")).toBe("€4,500")
    expect(formatPortfolioMoney(880, "GBP")).toBe("£880")
    expect(formatPortfolioMoney(null, "USD")).toBe("—")
    expect(formatPortfolioMoney(Number.NaN, "USD")).toBe("—")
    expect(formatPortfolioMoney(Number.POSITIVE_INFINITY, "USD")).toBe("—")
    expect(formatPortfolioQty(20, true)).toBe("+20")
    expect(formatPortfolioQty(-15.5, true)).toBe("-15.5")
    expect(formatPortfolioQty(0.00001)).toBe("0.00001")
    expect(formatPortfolioQty(0.000015, true)).toBe("+0.000015")
    expect(formatPortfolioQty(0.00000001)).toBe("0.00000001")
    expect(formatPortfolioQty(100.3 - 100.1, true)).toBe("+0.2")
    expect(formatPortfolioQty(Number.NaN)).toBe("—")
  })
})
