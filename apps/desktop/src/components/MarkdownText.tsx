import { MarkDownRenderer } from "@openuidev/react-ui"
import remarkGfm from "remark-gfm"

export const SAFE_MARKDOWN_OPTIONS = {
  skipHtml: true,
  remarkPlugins: [remarkGfm],
  disallowedElements: ["a", "img", "iframe", "video", "audio"],
  unwrapDisallowed: true,
}

/**
 * Shared thin wrapper around `@openuidev/react-ui`'s `MarkDownRenderer`
 * (`react-markdown` + `remark-gfm`) with uniform security and typography defaults.
 */
export function MarkdownText({ text, className }: { text: string; className?: string }) {
  if (!text) return null
  return (
    <div className={className ? `md-prose ${className}` : "md-prose"}>
      <MarkDownRenderer textMarkdown={text} options={SAFE_MARKDOWN_OPTIONS} />
    </div>
  )
}
