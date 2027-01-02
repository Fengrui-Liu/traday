import { invoke } from "./invoke"
import type { ResearchProtocol } from "./generated"
import type { Method } from "../../features/methods/methods"
export type { ResearchProtocol }
export const listMethods = (history?: string) => invoke<Method[]>("list_methods", { history })
export const changeMethod = (item: Method, remove = false) =>
  invoke<Method | null>("change_method", { item, remove })
export const getResearchProtocol = (locale?: string) =>
  invoke<ResearchProtocol>("get_research_protocol", { locale })
export const saveResearchProtocol = (enabled: boolean, customPrompt: string, locale?: string) =>
  invoke<ResearchProtocol>("save_research_protocol", { enabled, customPrompt, locale })
