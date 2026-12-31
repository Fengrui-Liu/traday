import { invoke } from "./invoke"
import type {
  CreateEntityLinkInput,
  EntityLink,
  EntityLinkQuery,
  JournalBundle,
  JournalDay,
  JournalEntry,
  JournalQuote,
  JournalTicker,
} from "../../features/journal"

export const listJournal = () => invoke<JournalBundle>("list_journal")
export const journalEntryHistory = (id: string) => invoke<JournalEntry[]>("journal_entry_history", { id })
export const journalDayHistory = (sessionDate: string) =>
  invoke<JournalDay[]>("journal_day_history", { sessionDate })
export const saveJournalEntry = (item: JournalEntry, remove = false) =>
  invoke<JournalEntry | null>("save_journal_entry", { item, remove })
export const saveJournalDay = (day: JournalDay) => invoke<JournalDay>("save_journal_day", { day })
export const saveJournalTicker = (ticker: JournalTicker, remove = false) =>
  invoke<JournalTicker | null>("save_journal_ticker", { ticker, remove })
export const fetchJournalQuotes = (symbols: string[], epoch: number, cachedOnly = false) =>
  invoke<Record<string, JournalQuote>>("journal_quotes", { symbols, epoch, cachedOnly })
export const listEntityLinks = (query: EntityLinkQuery = {}) =>
  invoke<EntityLink[]>("list_entity_links", { query })
export const createEntityLink = (input: CreateEntityLinkInput) =>
  invoke<EntityLink>("create_entity_link", { input })
export const deleteEntityLink = (id: string) => invoke<boolean>("delete_entity_link", { id })
