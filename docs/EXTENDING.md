# Extending Traday

## Add a data source

If a public HTTPS endpoint already returns rows, try Connections → JSON table. If a trusted service exposes read-only Streamable HTTP tools, try MCP. A built-in source is useful when the app needs custom parsing, sync or provenance.

For a new built-in source, follow [SEC EDGAR](../apps/desktop/src-tauri/src/sources/sec.rs) and [the registry](../apps/desktop/src-tauri/src/sources.rs).

1. Define a stable source ID, a `ConnectionSource` and a typed input with `Deserialize` and `JsonSchema`. Reject unknown arguments. Choose the minimum set of callers. Reserve `SHARED` for tools usable by both a board and the assistant.
2. Keep network access in Rust. Use `net.rs` for user-configured endpoints. Check the active epoch and public-data permission. Use the warehouse download gate for caching, quotas and backoff. Report missing values explicitly.
3. Register the source in `Config::registry` and handle enable/disable in `Sources::set_source`. If exposing stored data to SQL, add the intended view to `Sources::authorized` and check its query bounds. Keep private workspace tables out of the catalog.
4. Return rows with dates, units and useful source identifiers. Add bilingual settings copy and describe coverage in [data sources](DATA_SOURCES.md). Add fixtures that exercise successful parsing, missing values, invalid input, stale permissions and disabled sources.

```sh
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml sources::
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml warehouse::
pnpm --filter traday-desktop exec vitest run tests/dataTools.test.ts
```

## Add a model provider

Start with [the HTTP adapter](../apps/desktop/src-tauri/src/model/http.rs) or [a CLI adapter](../apps/desktop/src-tauri/src/model/claude.rs). Reuse the common tool dispatch, cancellation and event stream. Explicitly define where history lives, which context is sent, how sessions are scoped and what happens when credentials or permissions change.

Update provider detection, `commands/assistant.rs`, `commands/connections.rs`, `src/lib/ipc/` and preferences. The runtime picker and setup modal share [runtime definitions](../apps/desktop/src/features/settings/runtime.ts) and [icons](../apps/desktop/src/features/settings/RuntimeMark.tsx). A missing provider must not reroute questions silently. Add mock tests for cancellation, malformed responses, unavailable credentials, history isolation and proposal confirmation. Keep live tests opt-in. Document transmitted data in [privacy](PRIVACY.md).

## Add a native command

Implement it under `apps/desktop/src-tauri/src/commands/`. Add the module and function name to `COMMANDS` in `build.rs` and an explicit `allow-kebab-case-name` entry in `capabilities/main.json`. Add a typed frontend wrapper and run the [full checks](DEVELOPMENT.md). Leave the generated handler and permission files to the build.
