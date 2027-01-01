<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/brand-mark-dark.svg" />
    <img src="assets/brand/brand-mark.png" alt="Traday" width="84" />
  </picture>
</p>

<h1 align="center">Traday</h1>

<p align="center">
  <strong>A research journal for macOS. Record a thesis today and see how it holds up.</strong>
</p>

<p align="center">
  English | <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-2d6a4f.svg" alt="Apache-2.0 License" /></a>
  <img src="https://img.shields.io/badge/platform-macOS-black.svg" alt="macOS" />
  <img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20React%2019%20%2B%20Rust-555.svg" alt="Tauri 2 + React 19 + Rust" />
</p>

**Traday** keeps research boards, investment notes, news and research methods together on your Mac. Connect a local CLI or compatible AI model to draft and challenge theses through conversation, review and confirm before saving, and browse, edit, or revisit your local history anytime.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/journal-en-dark.png" />
  <img src="assets/screenshots/journal-en.png" alt="Journal entries for four tickers across two dates" />
</picture>

## Try it on macOS 15 or later

If [Releases](https://github.com/Fengrui-Liu/traday/releases) has a universal DMG, [verify the checksum](docs/RELEASE.md#install-a-release), open the DMG and drag `Traday.app` onto the Applications folder. Eject the disk image and launch Traday from Applications. The app has no Developer ID signature or Apple notarization, so [macOS may block the first launch](https://support.apple.com/en-us/102445). You can also run from source.

Use Xcode Command Line Tools, stable Rust, Node.js 24.16+ and pnpm 11.20.0. Development builds use a separate workspace.

```sh
git clone https://github.com/Fengrui-Liu/traday.git
cd traday
pnpm install --frozen-lockfile
pnpm dev
```

1. Open **Settings** (`⌘,`) to connect Codex CLI, Claude Code, Antigravity CLI, or a compatible/local HTTP model (such as Ollama or LM Studio).
2. Press **⌘2** to open the journal or **⌘J** to focus the assistant, describe your ticker and thesis in chat, then review/edit the drafted fields and confirm to save.
3. Open any saved entry to edit, record a review verdict, or navigate with ↑↓ across dates and ←→ across companies on a given date.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/detail-en-dark.png" />
  <img src="assets/screenshots/detail-en.png" alt="One fictional entry with its prior thesis, review conditions and price scenarios" />
</picture>

## Research workflow

- **Boards** use OpenUI for charts and tables. Compose a view or review a suggested change before saving it.
- **Journal** links each ticker to a date, three price scenarios, evidence, review notes and a version history.
- **News** brings together Yahoo Finance RSS, optional Finnhub and custom feeds. Quote a story when asking a question.
- **Methods** keeps versions of your profile, rules and lessons. Choose which methods the assistant can consult.

The assistant works with Codex CLI, Claude Code, Antigravity CLI, an OpenAI-compatible endpoint or a local server such as Ollama or LM Studio. See [data sources and limitations](docs/DATA_SOURCES.md) before relying on any quote or filing.

## What stays on your Mac?

For a compatible model, set `TRADAY_BASE_URL`, `TRADAY_MODEL` and optionally `TRADAY_API_KEY`. Authenticated MCP servers use matching URL and token variables. Set them in the process environment or open the plaintext `connection.env` file from Settings. See [the template](.env.example).

For SEC filings, you can set `TRADAY_SEC_USER_AGENT` to a contact email. SEC receives this email with requests. See [access limits and cached filings](docs/DATA_SOURCES.md#sec-access-and-cached-filings).

Workspace records and cached datasets live in local SQLite files. When you use AI, the selected runtime can receive conversation context, journal records and news. A local command-line client can use a remote service. Review [data flows and credentials](docs/PRIVACY.md) before connecting a provider or MCP server.

Traday is a research aid. It supports read-only brokerage portfolio snapshots via local CLI MCP/Connector integrations, never stores brokerage credentials, and provides no order execution, modification, or cancellation. Screenshots use fictional records. Neither these records nor model output constitutes investment advice.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `⌘K` | Search workspace (boards, cards, journal, news, methods) |
| `⌘1` / `⌘2` / `⌘3` / `⌘4` | Switch between Boards, Journal, News Feed, and Methods |
| `⌘J` | Open Investment Journal and focus Research Assistant to draft an entry |
| `⌘N` / `⇧⌘N` | Focus Research Assistant / Start new chat |
| `⌥⌘S` / `⌥⌘I` | Toggle left sidebar / Toggle right assistant pane |
| `⌥⌘N` | Create a new board |
| `⇧⌘L` / `⌘S` / `⌘Z` | Edit board / Save board / Undo board change |
| `⌘R` | Refresh News Feed (when on News page) |
| `↑ ↓ ← →` | 4-way D-Pad navigation inside Journal Detail view |
| `⌘,` | Open Settings |

## Contribute

Start with [development and tests](docs/DEVELOPMENT.md), the [architecture map](docs/ARCHITECTURE.md) or a [starter task](ROADMAP.md#starter-tasks). See [contributing](CONTRIBUTING.md), [extending a provider](docs/EXTENDING.md), [release notes](CHANGELOG.md) and [private security reporting](SECURITY.md).

[Apache-2.0](LICENSE) · [Third-party notices](apps/desktop/src-tauri/THIRD_PARTY_NOTICES.txt) · [Landing page](https://traday.cloud.run/) ([source](apps/landing-page/README.md))
