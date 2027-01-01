# Architecture

Traday is organized as a pnpm monorepo. The macOS desktop app lives in [apps/desktop](../apps/desktop/) and the bilingual landing page lives in [apps/landing-page](../apps/landing-page/). Both share brand artwork from [assets/brand](../assets/brand/). Root [scripts](../scripts/) build, validate and package releases.

```mermaid
flowchart TD
  UI["React workspace and OpenUI boards"] --> API["Typed IPC wrappers"]
  API --> ACL["Tauri capabilities and Rust commands"]
  ACL --> Store["Workspace store"]
  ACL --> Agent["Assistant and model adapters"]
  ACL --> Data["Source registry"]
  Agent --> Data
  Agent --> Store
  Store --> Workspace["traday.sqlite"]
  Data --> Warehouse["datasets.sqlite"]
  Data --> Sources["Market data, EDGAR, JSON and approved MCP"]
  Agent --> Providers["CLI clients or HTTP endpoint"]
```

## Find the code

| Task | Entry points |
| --- | --- |
| Mount React and coordinate pages | `apps/desktop/src/main.tsx` starts [App](../apps/desktop/src/app/App.tsx). Page state, window chrome, shortcuts and update checks live in [app/](../apps/desktop/src/app/). Shared UI primitives live in [components/](../apps/desktop/src/components/). |
| Load or save a workspace | [workspaceSession.ts](../apps/desktop/src/app/workspaceSession.ts) initializes the workspace, normalizes board layouts and recovers acknowledged writes. [lib/workspace.ts](../apps/desktop/src/lib/workspace.ts) defines the shared types. |
| Call the native host | [lib/ipc/](../apps/desktop/src/lib/ipc/) wraps Tauri calls. Rust [commands/](../apps/desktop/src-tauri/src/commands/) groups application, assistant, connection, data and workspace operations. |
| Register a command | [build.rs](../apps/desktop/src-tauri/build.rs) generates the manifest and handler from `COMMANDS`. [main.json](../apps/desktop/src-tauri/capabilities/main.json) separately grants access to the main window. The ACL test checks both sets. |
| Change the journal | [features/journal/](../apps/desktop/src/features/journal/) separates data types, matrix, navigation, draft conversion, formatting and presentation. [journal.rs](../apps/desktop/src-tauri/src/journal.rs) handles storage, context and proposals. |
| Add board components | [features/boards/](../apps/desktop/src/features/boards/) holds the dashboard and layout. [openui/](../apps/desktop/src/openui/) implements OpenUI financial components, functions and guides. [build-openui-validator.mjs](../apps/desktop/scripts/build-openui-validator.mjs) generates the QuickJS validator and model guide into `src-tauri/openui/`. Rust validates in `openui.rs`. |
| Trace data and tools | `sources.rs` builds the registry, `tools/` organizes all tool specifications and dispatch by caller, and `warehouse/` manages imports, bounded reads and transport. `sources/sec.rs` handles filings. `net.rs` validates custom public endpoints. |
| Trace an AI turn | `features/assistant/llm.ts` streams events through `commands/assistant.rs`. `model/agent_tools.rs` handles local tools. Adapters in `model/` cover Codex, Claude Code, Antigravity and compatible HTTP services including loopback servers. |
| Edit settings or language | `features/settings/` manages connections, runtime selection and preferences. `lib/i18n/` supplies UI text. `menu.rs` builds the macOS menu and exposes bundled notices. |

## State and permissions

- [sql/schema.sql](../apps/desktop/src-tauri/sql/schema.sql) defines workspace state. `dashboard_revisions` and `board_revisions` track edits and undo. `journal_entry_versions` and `method_versions` retain historical versions. Ticker metadata and daily summaries have their own tables.
- [sql/datasets.sql](../apps/desktop/src-tauri/sql/datasets.sql) defines the separate warehouse. Imports update it through Rust. Assistant and board SQL queries use constrained read-only connections. Source changes advance an epoch, so stale requests can be rejected.
- Model-generated board, journal and method proposals are reviewed in the UI before saving. The data model and context available to a runtime are described in [privacy](PRIVACY.md). [Extending Traday](EXTENDING.md) covers new integrations and tests.
