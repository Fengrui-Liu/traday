import { tr } from "../../lib/i18n"
import type { BrokerageConnectionType, PortfolioReceipt } from "../../lib/ipc"

type BrokerSyncPromptInput = {
  brokerId: string
  brokerName: string
  serverName: string
  connectionType: BrokerageConnectionType
}

export function buildBrokerSyncPrompt(input: BrokerSyncPromptInput): string {
  const brokerId = input.brokerId.startsWith("custom:") ? "other" : input.brokerId
  return tr("broker.syncPrompt", {
    broker: input.brokerName,
    brokerId,
    server: input.serverName,
  })
}

export function parsePortfolioReceipt(raw: unknown): PortfolioReceipt | null {
  if (!raw) return null
  try {
    const value = typeof raw === "string" ? JSON.parse(raw) : raw
    if (
      !value ||
      typeof value !== "object" ||
      typeof (value as PortfolioReceipt).batchId !== "string" ||
      typeof (value as PortfolioReceipt).broker !== "string" ||
      !(value as PortfolioReceipt).summary ||
      !(value as PortfolioReceipt).diff
    ) {
      return null
    }
    return value as PortfolioReceipt
  } catch {
    return null
  }
}

export function formatPortfolioMoney(
  value: number | null | undefined,
  currency: string,
  signed = false,
): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "—"
  const sign = value < 0 ? "-" : signed && value > 0 ? "+" : ""
  const abs = Math.abs(value)
  const prefix =
    currency === "USD" ? "$" : currency === "EUR" ? "€" : currency === "GBP" ? "£" : `${currency} `
  if (abs >= 1e9) return `${sign}${prefix}${(abs / 1e9).toFixed(2)}B`
  if (abs >= 1e6) return `${sign}${prefix}${(abs / 1e6).toFixed(2)}M`
  if (abs >= 1e4) return `${sign}${prefix}${(abs / 1e3).toFixed(1)}K`
  return `${sign}${prefix}${abs.toLocaleString("en-US", {
    minimumFractionDigits: abs < 100 && abs % 1 !== 0 ? 2 : 0,
    maximumFractionDigits: 2,
  })}`
}

export function formatPortfolioQty(qty: number, signed = false): string {
  if (!Number.isFinite(qty)) return "—"
  const sign = qty < 0 ? "-" : signed && qty > 0 ? "+" : ""
  const abs = Math.abs(qty)
  const maximumFractionDigits = abs > 0 && abs < 1e-8 ? 9 : 8
  return `${sign}${abs.toLocaleString("en-US", { maximumFractionDigits })}`
}
