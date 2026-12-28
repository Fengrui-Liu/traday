import { invoke } from "./invoke"
import type {
  CustomFeed,
  NewsBatch,
  NewsStatus,
  NewsStory,
  NewsTranslateOutput,
} from "../../features/news/types"
export const getNewsStatus = () => invoke<NewsStatus>("news_status")
export const fetchNewsBatch = (input: {
  symbols: string[]
  includeMarket: boolean
  days?: number
  epoch: number
  force?: boolean
}) => invoke<NewsBatch>("fetch_news", { input })
export const translateNews = (input: {
  locale: string
  engine: "macos" | "ai"
  provider?: string
  httpId?: string
  cachedOnly?: boolean
  stories: { id: string; title: string; summary: string }[]
}) => invoke<NewsTranslateOutput>("translate_news", { input })
export const saveNewsItem = (item: NewsStory, remove = false) =>
  invoke<NewsStory | null>("save_news_item", { item, remove })
export const saveNewsFeeds = (feeds: CustomFeed[]) => invoke<CustomFeed[]>("save_news_feeds", { feeds })
export const setFinnhubKey = (key: string | null) => invoke<void>("set_finnhub_key", { key })
