import { invoke } from "./invoke"
import type { CustomFeed, NewsBatch, NewsStatus, NewsStory } from "../../features/news/types"
export const getNewsStatus = () => invoke<NewsStatus>("news_status")
export const fetchNewsBatch = (input: {
  symbols: string[]
  includeMarket: boolean
  days: number
  epoch: number
}) => invoke<NewsBatch>("fetch_news", { input })
export const saveNewsItem = (item: NewsStory, remove = false) =>
  invoke<NewsStory | null>("save_news_item", { item, remove })
export const saveNewsFeeds = (feeds: CustomFeed[]) => invoke<CustomFeed[]>("save_news_feeds", { feeds })
export const setFinnhubKey = (key: string | null) => invoke<void>("set_finnhub_key", { key })
