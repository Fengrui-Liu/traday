import { invoke } from "./invoke"
import type { Method } from "../../features/methods/methods"
export const listMethods = (history?: string) => invoke<Method[]>("list_methods", { history })
export const changeMethod = (item: Method, remove = false) =>
  invoke<Method | null>("change_method", { item, remove })
